//! Settings page: the light, dark or system theme, the page shown after
//! signing in and the accent/good/neutral/bad colours (the user's
//! [`UserSettings`], saved on the server), changing the password, signing
//! out, backing up, restoring and deleting all data.
//!
//! Each change applies at once and emits [`SettingsChanged`] with the whole
//! settings; the app saves them on the server and reports the result.
//!
//! The "Pie charts show the top" box applies like the Lookahead page's Days
//! box: on Enter or when the box loses focus, checked by
//! [`txn_core::details::parse_pie_slices`]. Settings arriving from another
//! device ([`SettingsPage::apply_settings`]) leave it alone while it has focus.
//!
//! Back up… only asks the app to fetch and save a backup. Restore… reads
//! and checks a backup file here, then (like Delete all data) opens a
//! [`PasswordDialog`]; the typed password goes to the app as a
//! [`ProtectedRequested`] and the app answers with
//! [`SettingsPage::protected_finished`].
//!
//! The "Two-factor sign-in" panel is its own view ([`TwoFactorPanel`]) that
//! talks to the server itself once [`SettingsPage::set_backend`] gave it the
//! backend; its status-bar texts become [`PageEvent`]s and a lost session or
//! forgotten device token are re-emitted as [`SessionEnded`] and
//! [`LocalDeviceForgotten`].
//!
//! The "Signed-in devices" panel ([`SessionsPanel`]) works the same way: it
//! lists the user's sessions and signs out the others after a confirmation.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, Theme as GpuiTheme, ThemeMode,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable as _, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    Styled as _, Subscription, Window, div, px,
};
use txn_core::api::PasswordChange;
use txn_core::auto_backup::AutoBackup;
use txn_core::bulk::{format_amount_words, parse_amount_words};
use txn_core::colors::{ColorRole, Palette, Rgb};
use txn_core::details::parse_pie_slices;
use txn_core::messages::RESTORE;
use txn_core::messages::pie_slices_set;
use txn_core::messages::{
    AMOUNT_WORDS_HINT, AMOUNT_WORDS_LABEL, TRACK_NEW_ACCOUNTS_HINT, TRACK_NEW_ACCOUNTS_LABEL,
    amount_words_set, track_new_accounts_set,
};
use txn_core::messages::{
    AUTO_BACKUPS_BUTTON, AUTO_BACKUPS_HINT, AUTO_BACKUPS_TITLE, BACK_UP_BUTTON, RESTORE_BUTTON,
    UNDO, UNDO_BUTTON, confirm_delete_all_data,
};
use txn_core::messages::{
    UPCOMING_DAYS_HINT, UPCOMING_DAYS_LABEL, UPCOMING_DAYS_UNIT, upcoming_days_set,
};
use txn_core::settings::{format_upcoming_days, parse_upcoming_days};
use txn_core::undo::UndoPoint;
use txn_core::{
    Backup, OTHER_CATEGORY, START_CATEGORY, Snapshot, SummarySection, Theme, UserSettings,
    validate_new_password,
};

use crate::backend::Backend;
use crate::backup_flow::{ProtectedAction, read_backup, restore_prompt};
use crate::settings::{THEMES, theme_label, theme_mode};
use crate::ui::app::Page;
use crate::ui::auto_backups_dialog::{AutoBackupsDialog, AutoBackupsEvent};
use crate::ui::choice::{Choice, page_choices};
use crate::ui::palette::{apply_accent, from_hsla, set_active_palette, to_hsla};
use crate::ui::password_dialog::{PasswordDialog, PasswordEvent, PasswordPrompt};
use crate::ui::sessions_panel::{SessionsEvent, SessionsPanel};
use crate::ui::style::panel;
use crate::ui::two_factor_panel::{TwoFactorEvent, TwoFactorPanel};
use crate::ui::undo_dialog::{UndoDialog, UndoEvent};
use crate::ui::{PageEvent, row_id};

/// Width of each settings panel.
const PANEL_WIDTH: f32 = 560.;

/// The open password dialog and what it will do.
struct OpenPrompt {
    dialog: Entity<PasswordDialog>,
    action: ProtectedAction,
    _subscription: Subscription,
}

/// The open undo dialog.
struct OpenUndo {
    dialog: Entity<UndoDialog>,
    _subscription: Subscription,
}

/// The open automatic backups dialog.
struct OpenAutoBackups {
    dialog: Entity<AutoBackupsDialog>,
    _subscription: Subscription,
}

/// The start-page dropdown.
type PageSelect = SelectState<Vec<Choice<Page>>>;

/// The Settings page view.
pub struct SettingsPage {
    data: Rc<Snapshot>,
    settings: UserSettings,
    start_page: Entity<PageSelect>,
    /// One picker per [`ColorRole::ALL`], in that order.
    pickers: Vec<(ColorRole, Entity<ColorPickerState>)>,
    /// The "Pie charts show the top … categories or accounts" box.
    pie_input: Entity<InputState>,
    /// The pie box text last applied or rejected, so Enter followed by the
    /// box losing focus acts (and reports an error) only once.
    pie_committed: String,
    /// The "Match the amount too for descriptions containing" box.
    amount_words_input: Entity<InputState>,
    /// The amount-words text last applied or rejected (as `pie_committed`).
    amount_committed: String,
    /// The "Upcoming Transactions shows the next … days" box (blank: no
    /// limit).
    upcoming_input: Entity<InputState>,
    /// The upcoming days text last applied or rejected (as `pie_committed`).
    upcoming_committed: String,
    /// Change password: the current password, the new one and its
    /// confirmation (all masked).
    current_password: Entity<InputState>,
    new_password: Entity<InputState>,
    confirm_password: Entity<InputState>,
    /// A password change is on its way to the server.
    changing_password: bool,
    /// The password dialog, while one is open.
    prompt: Option<OpenPrompt>,
    /// "Back up first" was pressed: reopen Delete all data once the backup
    /// attempt is over.
    return_to_delete: bool,
    /// The undo dialog, while one is open.
    undo: Option<OpenUndo>,
    /// The automatic backups dialog, while one is open.
    auto_backups: Option<OpenAutoBackups>,
    /// The "Two-factor sign-in" panel.
    two_factor: Entity<TwoFactorPanel>,
    /// The "Signed-in devices" panel.
    sessions: Entity<SessionsPanel>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for SettingsPage {}

/// The user pressed Sign out; the app closes the connection and goes back
/// to the sign-in page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignOutRequested;

impl EventEmitter<SignOutRequested> for SettingsPage {}

/// The user changed a setting: the app saves `settings` on the server and
/// shows `notice` once that worked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsChanged {
    /// Every setting, as now chosen.
    pub settings: UserSettings,
    /// What changed, for the status bar.
    pub notice: String,
}

impl EventEmitter<SettingsChanged> for SettingsPage {}

/// The user asked to change their password (already checked with
/// [`validate_new_password`]). The app answers with
/// [`SettingsPage::password_change_finished`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangePasswordRequested(pub PasswordChange);

impl EventEmitter<ChangePasswordRequested> for SettingsPage {}

/// The user pressed Back up…; the app fetches the backup and asks where to
/// save it, then answers with [`SettingsPage::back_up_finished`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackUpRequested;

impl EventEmitter<BackUpRequested> for SettingsPage {}

/// The user confirmed a password dialog. The app runs the action and
/// answers with [`SettingsPage::protected_finished`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedRequested {
    /// What to do.
    pub action: ProtectedAction,
    /// The password the user typed.
    pub password: String,
}

impl EventEmitter<ProtectedRequested> for SettingsPage {}

/// Undo… was pressed: the app fetches the restore points and answers with
/// [`SettingsPage::show_undo`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UndoListRequested;

impl EventEmitter<UndoListRequested> for SettingsPage {}

/// The user confirmed undoing this restore point; the app answers with
/// [`SettingsPage::undo_finished`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoRequested(pub UndoPoint);

impl EventEmitter<UndoRequested> for SettingsPage {}

/// Automatic backups… was pressed: the app fetches the list and answers
/// with [`SettingsPage::show_auto_backups`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoBackupsRequested;

impl EventEmitter<AutoBackupsRequested> for SettingsPage {}

/// Download or Restore was pressed on an automatic backup: the app fetches
/// it, then saves it or calls [`SettingsPage::request_restore`], and
/// answers with [`SettingsPage::auto_backup_finished`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoBackupRequested(pub AutoBackupsEvent);

impl EventEmitter<AutoBackupRequested> for SettingsPage {}

/// The server no longer knows the session (found by the two-factor panel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionEnded;

impl EventEmitter<SessionEnded> for SettingsPage {}

/// This computer's remembered-device token was forgotten on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDeviceForgotten;

impl EventEmitter<LocalDeviceForgotten> for SettingsPage {}

impl SettingsPage {
    /// Creates the page and applies the user's theme and colours to the app.
    pub fn new(settings: UserSettings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        set_active_palette(settings.colors, cx);
        apply_appearance(settings.theme, &settings.colors, false, window, cx);
        // Re-apply when the OS switches light/dark, for the "System" choice.
        let appearance = cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
            if this.settings.theme == Theme::System {
                apply_appearance(
                    this.settings.theme,
                    &this.settings.colors,
                    false,
                    window,
                    cx,
                );
                this.sync_picker(ColorRole::Accent, window, cx);
            }
        });
        let start = Page::from(settings.start_page);
        let choices = page_choices();
        let selected = choices.iter().position(|c| c.value == start);
        let start_page =
            cx.new(|cx| SelectState::new(choices, selected.map(IndexPath::new), window, cx));
        let mut subscriptions = vec![
            appearance,
            cx.subscribe_in(
                &start_page,
                window,
                |this, _, event: &SelectEvent<Vec<Choice<Page>>>, window, cx| {
                    let SelectEvent::Confirm(Some(page)) = event else {
                        return;
                    };
                    this.set_start_page(*page, window, cx);
                },
            ),
        ];
        let pickers = color_pickers(&settings.colors, &mut subscriptions, window, cx);
        let pie_committed = settings.pie_slices.to_string();
        let pie_input = applying_box(
            &pie_committed,
            Self::apply_pie_slices,
            &mut subscriptions,
            window,
            cx,
        );
        let amount_committed = format_amount_words(&settings.amount_words);
        let amount_words_input = applying_box(
            &amount_committed,
            Self::apply_amount_words,
            &mut subscriptions,
            window,
            cx,
        );
        let upcoming_committed = format_upcoming_days(settings.upcoming_days);
        let upcoming_input = applying_box(
            &upcoming_committed,
            Self::apply_upcoming_days,
            &mut subscriptions,
            window,
            cx,
        );
        let masked = |cx: &mut Context<Self>, window: &mut Window| {
            cx.new(|cx| InputState::new(window, cx).masked(true))
        };
        let current_password = masked(cx, window);
        let new_password = masked(cx, window);
        let confirm_password = masked(cx, window);
        for input in [&current_password, &new_password, &confirm_password] {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.change_password(window, cx);
                    }
                },
            ));
        }
        Self {
            data: Rc::default(),
            settings,
            pie_input,
            pie_committed,
            amount_words_input,
            amount_committed,
            upcoming_input,
            upcoming_committed,
            start_page,
            pickers,
            current_password,
            new_password,
            confirm_password,
            changing_password: false,
            prompt: None,
            return_to_delete: false,
            undo: None,
            auto_backups: None,
            two_factor: two_factor_panel(&mut subscriptions, cx),
            sessions: sessions_panel(&mut subscriptions, cx),
            _subscriptions: subscriptions,
        }
    }

    /// Connects the Two-factor sign-in and Signed-in devices panels to the
    /// server.
    pub fn set_backend(&mut self, backend: Backend, window: &mut Window, cx: &mut Context<Self>) {
        self.sessions.update(cx, |panel, cx| {
            panel.set_backend(backend.clone(), window, cx);
        });
        self.two_factor
            .update(cx, |panel, cx| panel.set_backend(backend, window, cx));
    }

    /// Checks the Change password boxes with [`validate_new_password`]: a
    /// problem goes to the status bar, otherwise the app is asked to change
    /// the password. Does nothing while a change is on its way.
    pub fn change_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.changing_password {
            return;
        }
        let read = |input: &Entity<InputState>, cx: &App| input.read(cx).value().to_string();
        let current = read(&self.current_password, cx);
        let new = read(&self.new_password, cx);
        let confirm = read(&self.confirm_password, cx);
        if let Err(error) = validate_new_password(&new, &confirm) {
            cx.emit(PageEvent::Error(error.to_string()));
            let input = &self.new_password;
            input.update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        self.changing_password = true;
        cx.emit(ChangePasswordRequested(PasswordChange { current, new }));
        cx.notify();
    }

    /// The app finished changing the password. On success the boxes are
    /// cleared; on failure they are kept so the user can correct them.
    pub fn password_change_finished(
        &mut self,
        succeeded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.changing_password = false;
        if succeeded {
            for input in [
                &self.current_password,
                &self.new_password,
                &self.confirm_password,
            ] {
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        cx.notify();
    }

    /// Applies the typed number of pie lines: saves it, or keeps the old
    /// value and reports why the text was refused. Does nothing when the
    /// text is as last applied or rejected.
    pub fn apply_pie_slices(&mut self, cx: &mut Context<Self>) {
        let text = self.pie_input.read(cx).value().to_string();
        if text == self.pie_committed {
            return;
        }
        self.pie_committed.clone_from(&text);
        match parse_pie_slices(&text) {
            Ok(slices) => {
                self.settings.pie_slices = slices;
                self.save_and_report(pie_slices_set(slices), cx);
            }
            Err(error) => cx.emit(PageEvent::Error(error.to_string())),
        }
    }

    /// Applies the typed amount words: saves them, or keeps the old words
    /// and reports why the text was refused. Does nothing when the text is
    /// as last applied or rejected.
    pub fn apply_amount_words(&mut self, cx: &mut Context<Self>) {
        let text = self.amount_words_input.read(cx).value().to_string();
        if text == self.amount_committed {
            return;
        }
        self.amount_committed.clone_from(&text);
        match parse_amount_words(&text) {
            Ok(words) => {
                let notice = amount_words_set(&words);
                self.settings.amount_words = words;
                self.save_and_report(notice, cx);
            }
            Err(error) => cx.emit(PageEvent::Error(error.to_string())),
        }
    }

    /// Applies the typed upcoming days (blank = no limit): saves them, or
    /// keeps the old value and reports why the text was refused. Does nothing
    /// when the text is as last applied or rejected.
    pub fn apply_upcoming_days(&mut self, cx: &mut Context<Self>) {
        let text = self.upcoming_input.read(cx).value().to_string();
        if text == self.upcoming_committed {
            return;
        }
        self.upcoming_committed.clone_from(&text);
        match parse_upcoming_days(&text) {
            Ok(days) => {
                self.settings.upcoming_days = days;
                self.save_and_report(upcoming_days_set(days), cx);
            }
            Err(error) => cx.emit(PageEvent::Error(error.to_string())),
        }
    }

    /// The settings as last chosen or applied.
    pub fn settings(&self) -> &UserSettings {
        &self.settings
    }

    /// Asks the app to sign out.
    pub fn sign_out(cx: &mut Context<Self>) {
        cx.emit(SignOutRequested);
    }

    /// Shows freshly loaded data (used for the delete confirmation).
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.data = data;
        cx.notify();
    }

    /// Switches to `theme`, applies it (keeping the accent colour) and saves
    /// it.
    pub fn set_theme(&mut self, theme: Theme, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme = theme;
        apply_appearance(theme, &self.settings.colors, false, window, cx);
        self.sync_picker(ColorRole::Accent, window, cx);
        self.save_and_report(format!("Theme set to {}", theme_label(theme)), cx);
    }

    /// Opens on `page` after the next sign-in, and saves that.
    pub fn set_start_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.start_page = page.into();
        self.start_page.update(cx, |select, cx| {
            select.set_selected_value(&page, window, cx);
        });
        self.save_and_report(format!("Start page set to {page}"), cx);
    }

    /// Sets the colour of `role` (`None` resets it to the theme default),
    /// applies it everywhere and saves it.
    pub fn set_color(
        &mut self,
        role: ColorRole,
        color: Option<Rgb>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.colors.set(role, color);
        set_active_palette(self.settings.colors, cx);
        if role == ColorRole::Accent {
            // Clearing the accent needs the theme's own colours reloaded.
            apply_appearance(
                self.settings.theme,
                &self.settings.colors,
                color.is_none(),
                window,
                cx,
            );
        }
        if color.is_none() {
            self.sync_picker(role, window, cx);
        }
        let notice = match color {
            Some(color) => format!("{} colour set to {color}", role.label()),
            None => format!("{} colour reset to default", role.label()),
        };
        self.save_and_report(notice, cx);
    }

    /// Shows the colour in use for `role` in its picker, without reporting
    /// a change.
    fn sync_picker(&self, role: ColorRole, window: &mut Window, cx: &mut Context<Self>) {
        let shown = shown_color(&self.settings.colors, role, cx);
        if let Some((_, picker)) = self.pickers.iter().find(|(r, _)| *r == role) {
            picker.update(cx, |picker, cx| picker.set_value(shown, window, cx));
        }
    }

    /// Folds `section` of the Summary page, or unfolds it if folded, and
    /// saves that (no status text: the change is visible).
    pub fn toggle_summary_section(&mut self, section: SummarySection, cx: &mut Context<Self>) {
        self.settings.toggle_folded(section);
        self.save_and_report(String::new(), cx);
    }

    /// Sets whether accounts made from new names start tracked, and saves
    /// that.
    pub fn set_track_new_accounts(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.track_new_accounts = on;
        self.save_and_report(track_new_accounts_set(on), cx);
    }

    /// Hides the Summary page's "Getting started" checklist for good and
    /// saves that.
    pub fn hide_checklist(&mut self, cx: &mut Context<Self>) {
        self.settings.checklist_hidden = true;
        self.save_and_report(String::new(), cx);
    }

    /// Asks the app to save the settings and then report `notice`.
    fn save_and_report(&self, notice: String, cx: &mut Context<Self>) {
        cx.emit(SettingsChanged {
            settings: self.settings.clone(),
            notice,
        });
        cx.notify();
    }

    /// Applies settings the server now holds (after a restore, or saved by
    /// another device): theme, colours, start page and the pie box (unless
    /// the user is typing in it), without saving anything.
    pub fn apply_settings(
        &mut self,
        settings: UserSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings = settings;
        let settings = &self.settings;
        set_active_palette(settings.colors, cx);
        apply_appearance(settings.theme, &settings.colors, true, window, cx);
        let page = Page::from(settings.start_page);
        for role in ColorRole::ALL {
            self.sync_picker(role, window, cx);
        }
        self.start_page.update(cx, |select, cx| {
            select.set_selected_value(&page, window, cx);
        });
        // A box the user is typing in keeps its text; it applies (and is
        // saved) when they finish.
        if !self.pie_input.focus_handle(cx).is_focused(window) {
            self.pie_committed = self.settings.pie_slices.to_string();
            let pie = self.pie_committed.clone();
            self.pie_input
                .update(cx, |input, cx| input.set_value(pie, window, cx));
        }
        if !self.amount_words_input.focus_handle(cx).is_focused(window) {
            self.amount_committed = format_amount_words(&self.settings.amount_words);
            let words = self.amount_committed.clone();
            self.amount_words_input
                .update(cx, |input, cx| input.set_value(words, window, cx));
        }
        if !self.upcoming_input.focus_handle(cx).is_focused(window) {
            self.upcoming_committed = format_upcoming_days(self.settings.upcoming_days);
            let days = self.upcoming_committed.clone();
            self.upcoming_input
                .update(cx, |input, cx| input.set_value(days, window, cx));
        }
        cx.notify();
    }

    /// Asks the app to fetch a backup and save it to a file.
    pub fn back_up(cx: &mut Context<Self>) {
        cx.emit(BackUpRequested);
    }

    /// The app finished Back up… (saved, cancelled or failed). If it was
    /// started from Delete all data, that dialog opens again.
    pub fn back_up_finished(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.return_to_delete) {
            self.request_reset(window, cx);
        }
    }

    /// Asks for a backup file to restore, reads and checks it, then asks
    /// for confirmation. A file that cannot be used is reported and nothing
    /// is sent to the server.
    pub fn choose_restore_file(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(RESTORE_BUTTON.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let backup = read_backup(&path);
            // The update only fails if the window has closed.
            let _ = this.update_in(cx, |this, window, cx| match backup {
                Ok(backup) => this.request_restore(backup, window, cx),
                Err(message) => cx.emit(PageEvent::Error(message)),
            });
        })
        .detach();
    }

    /// Asks for confirmation and the password before replacing all data
    /// with `backup`.
    pub fn request_restore(&mut self, backup: Backup, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = PasswordPrompt {
            text: restore_prompt(&backup, &self.data),
            confirm: RESTORE,
            danger: true,
            back_up_first: false,
        };
        self.open_prompt(
            prompt,
            ProtectedAction::Restore(Box::new(backup)),
            window,
            cx,
        );
    }

    /// Asks the app for the restore points; the list opens when they arrive.
    pub fn request_undo_list(cx: &mut Context<Self>) {
        cx.emit(UndoListRequested);
    }

    /// Opens the undo dialog listing `points` (newest first).
    pub fn show_undo(
        &mut self,
        points: Vec<UndoPoint>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_undo(window, cx);
        let dialog = cx.new(|_| UndoDialog::new(points));
        let subscription = cx.subscribe(&dialog, |_, _, event: &UndoEvent, cx| match event {
            UndoEvent::Confirm(point) => cx.emit(UndoRequested(point.clone())),
        });
        self.undo = Some(OpenUndo {
            dialog: dialog.clone(),
            _subscription: subscription,
        });
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog_box, _, _| {
            let page = page.clone();
            dialog_box
                .title(UNDO)
                .w(px(480.))
                .child(dialog.clone())
                .on_close(move |_, _, cx| {
                    let _ = page.update(cx, |page, _| page.undo = None);
                })
        });
    }

    /// Closes the undo dialog, if open.
    fn close_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.undo.take().is_some() {
            window.close_dialog(cx);
        }
    }

    /// The app finished the undo the dialog asked for: on success the dialog
    /// closes; otherwise it stays open showing `message`.
    pub fn undo_finished(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => self.close_undo(window, cx),
            Err(message) => {
                if let Some(open) = &self.undo {
                    open.dialog
                        .update(cx, |dialog, cx| dialog.rejected(message, cx));
                }
            }
        }
    }

    /// The open undo dialog.
    #[cfg(test)]
    pub fn undo_dialog(&self) -> Option<Entity<UndoDialog>> {
        self.undo.as_ref().map(|open| open.dialog.clone())
    }

    /// Asks the app for the automatic backups; the list opens when they
    /// arrive.
    pub fn request_auto_backups(cx: &mut Context<Self>) {
        cx.emit(AutoBackupsRequested);
    }

    /// Opens the automatic backups dialog listing `backups` (newest first).
    pub fn show_auto_backups(
        &mut self,
        backups: Vec<AutoBackup>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_auto_backups(window, cx);
        let dialog = cx.new(|_| AutoBackupsDialog::new(backups));
        let subscription = cx.subscribe(&dialog, |_, _, event: &AutoBackupsEvent, cx| {
            cx.emit(AutoBackupRequested(*event));
        });
        self.auto_backups = Some(OpenAutoBackups {
            dialog: dialog.clone(),
            _subscription: subscription,
        });
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog_box, _, _| {
            let page = page.clone();
            dialog_box
                .title(AUTO_BACKUPS_TITLE)
                .w(px(560.))
                .child(dialog.clone())
                .on_close(move |_, _, cx| {
                    let _ = page.update(cx, |page, _| page.auto_backups = None);
                })
        });
    }

    /// Closes the automatic backups dialog, if open.
    pub fn close_auto_backups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auto_backups.take().is_some() {
            window.close_dialog(cx);
        }
    }

    /// The app is done with a Download or Restore the dialog asked for:
    /// the buttons work again and `error` (if any) shows.
    pub fn auto_backup_finished(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        if let Some(open) = &self.auto_backups {
            open.dialog
                .update(cx, |dialog, cx| dialog.finished(error, cx));
        }
    }

    /// The open automatic backups dialog.
    #[cfg(test)]
    pub fn auto_backups_dialog(&self) -> Option<Entity<AutoBackupsDialog>> {
        self.auto_backups.as_ref().map(|open| open.dialog.clone())
    }

    /// Asks for confirmation and the password before deleting all data.
    pub fn request_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = PasswordPrompt {
            text: confirm_delete_all_data(&self.data),
            confirm: "Delete everything",
            danger: true,
            back_up_first: true,
        };
        self.open_prompt(prompt, ProtectedAction::DeleteAll, window, cx);
    }

    /// Opens the password dialog for `action`.
    fn open_prompt(
        &mut self,
        prompt: PasswordPrompt,
        action: ProtectedAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = match action {
            ProtectedAction::Restore(_) => RESTORE,
            ProtectedAction::DeleteAll => "Delete all data",
        };
        let dialog = cx.new(|cx| PasswordDialog::new(prompt, window, cx));
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &PasswordEvent, window, cx| match event {
                PasswordEvent::Submit(password) => {
                    if let Some(open) = &this.prompt {
                        cx.emit(ProtectedRequested {
                            action: open.action.clone(),
                            password: password.clone(),
                        });
                    }
                }
                PasswordEvent::BackUpFirst => {
                    this.return_to_delete = true;
                    this.close_prompt(window, cx);
                    Self::back_up(cx);
                }
            },
        );
        self.prompt = Some(OpenPrompt {
            dialog: dialog.clone(),
            action,
            _subscription: subscription,
        });
        dialog.update(cx, |dialog, cx| dialog.focus(window, cx));
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog_box, _, _| {
            let page = page.clone();
            dialog_box
                .title(title)
                .w(px(480.))
                .child(dialog.clone())
                .on_close(move |_, _, cx| {
                    let _ = page.update(cx, |page, _| page.prompt = None);
                })
        });
    }

    /// Closes the password dialog, if open.
    fn close_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompt.take().is_some() {
            window.close_dialog(cx);
        }
    }

    /// The app finished the action the password dialog asked for: on
    /// success the dialog closes; otherwise it stays open showing
    /// `message` (wrong password, too many attempts …).
    pub fn protected_finished(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => self.close_prompt(window, cx),
            Err(message) => {
                if let Some(open) = &self.prompt {
                    open.dialog
                        .update(cx, |dialog, cx| dialog.rejected(message, cx));
                }
            }
        }
    }

    /// The open password dialog.
    #[cfg(test)]
    pub fn prompt_dialog(&self) -> Option<Entity<PasswordDialog>> {
        self.prompt.as_ref().map(|open| open.dialog.clone())
    }

    fn render_theme(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let buttons = THEMES.into_iter().map(|choice| {
            let button = Button::new(row_id("theme", theme_label(choice)))
                .label(theme_label(choice))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_theme(choice, window, cx);
                }));
            if choice == self.settings.theme {
                button.primary()
            } else {
                button
            }
        });
        panel("Appearance", cx).w(px(PANEL_WIDTH)).child(
            v_flex()
                .gap_2()
                .p_2()
                .child(div().text_sm().font_weight(FontWeight::BOLD).child("Theme"))
                .child(h_flex().gap_2().children(buttons))
                .child(note(
                    "System follows your operating system's light or dark mode.",
                    cx,
                )),
        )
    }

    fn render_startup(&self, cx: &mut Context<Self>) -> impl IntoElement {
        panel("Startup", cx).w(px(PANEL_WIDTH)).child(
            v_flex()
                .gap_2()
                .p_2()
                .child(
                    h_flex()
                        .gap_3()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .child("Open on"),
                        )
                        .child(Select::new(&self.start_page).w(px(180.)).small()),
                )
                .child(note(
                    "The tab shown after signing in, in every app you use.",
                    cx,
                )),
        )
    }

    fn render_pies(&self, cx: &mut Context<Self>) -> impl IntoElement {
        panel("Details pie charts", cx).w(px(PANEL_WIDTH)).child(
            v_flex()
                .gap_2()
                .p_2()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .child("Pie charts show the top"),
                        )
                        .child(div().w(px(70.)).child(Input::new(&self.pie_input).small()))
                        .child(div().text_sm().child("categories or accounts")),
                )
                .child(note(
                    "1 to 8; the rest are combined into \"Everything else\". Applies on Enter or \
                     when the box loses focus.",
                    cx,
                )),
        )
    }

    fn render_amount_words(&self, cx: &mut Context<Self>) -> impl IntoElement {
        panel("Matching descriptions", cx).w(px(PANEL_WIDTH)).child(
            v_flex()
                .gap_2()
                .p_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .child(AMOUNT_WORDS_LABEL),
                )
                .child(Input::new(&self.amount_words_input).small())
                .child(note(AMOUNT_WORDS_HINT, cx)),
        )
    }

    fn render_upcoming_days(&self, cx: &mut Context<Self>) -> impl IntoElement {
        panel("Upcoming Transactions", cx).w(px(PANEL_WIDTH)).child(
            v_flex()
                .gap_2()
                .p_2()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .child(UPCOMING_DAYS_LABEL),
                        )
                        .child(
                            div()
                                .w(px(70.))
                                .child(Input::new(&self.upcoming_input).small()),
                        )
                        .child(div().text_sm().child(UPCOMING_DAYS_UNIT)),
                )
                .child(note(UPCOMING_DAYS_HINT, cx))
                .child(note("Applies on Enter or when the box loses focus.", cx)),
        )
    }

    fn render_new_accounts(&self, cx: &mut Context<Self>) -> impl IntoElement {
        panel("New accounts", cx).w(px(PANEL_WIDTH)).child(
            v_flex()
                .gap_2()
                .p_2()
                .child(
                    Checkbox::new("track-new-accounts")
                        .label(TRACK_NEW_ACCOUNTS_LABEL)
                        .checked(self.settings.track_new_accounts)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.set_track_new_accounts(*checked, cx);
                        })),
                )
                .child(note(TRACK_NEW_ACCOUNTS_HINT, cx)),
        )
    }

    fn render_colors(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.pickers.iter().map(|(role, picker)| {
            let role = *role;
            let custom = self.settings.colors.get(role).is_some();
            h_flex()
                .gap_3()
                .child(
                    v_flex()
                        .flex_1()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .child(role.label()),
                        )
                        .child(note(role.description(), cx)),
                )
                .child(
                    ColorSelect::new(picker)
                        .accessibility_label(format!("{} colour", role.label()))
                        .w(px(150.))
                        .small(),
                )
                .child(
                    Button::new(row_id("reset-color", role.key()))
                        .label("Reset")
                        .small()
                        .disabled(!custom)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_color(role, None, window, cx);
                        })),
                )
        });
        panel("Colours", cx)
            .w(px(PANEL_WIDTH))
            .child(v_flex().gap_3().p_2().children(rows).child(note(
                "Reset goes back to the theme's colour. Amounts and balances \
                     pick dark or light text to stay readable.",
                cx,
            )))
    }

    fn render_password(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.changing_password;
        let row = |label: &'static str, input: &Entity<InputState>| {
            h_flex()
                .gap_3()
                .child(
                    div()
                        .w(px(150.))
                        .flex_shrink_0()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(input).mask_toggle().small().disabled(busy)),
                )
        };
        panel("Change password", cx).w(px(PANEL_WIDTH)).child(
            v_flex()
                .gap_2()
                .p_2()
                .child(row("Current password", &self.current_password))
                .child(row("New password", &self.new_password))
                .child(row("Confirm new password", &self.confirm_password))
                .child(
                    h_flex()
                        .gap_3()
                        .justify_between()
                        .child(div().flex_1().min_w_0().child(note(
                            "At least 8 characters. Your other devices are signed out; \
                             this one stays signed in.",
                            cx,
                        )))
                        .child(
                            Button::new("change-password")
                                .flex_shrink_0()
                                .label(if busy {
                                    "Changing…"
                                } else {
                                    "Change password"
                                })
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.change_password(window, cx);
                                })),
                        ),
                ),
        )
    }

    fn render_account(cx: &mut Context<Self>) -> impl IntoElement {
        panel("Account", cx).w(px(PANEL_WIDTH)).child(
            h_flex()
                .gap_3()
                .p_2()
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child("End this session and go back to the sign-in page."),
                )
                .child(
                    Button::new("sign-out")
                        .flex_shrink_0()
                        .label("Sign out")
                        .on_click(cx.listener(|_, _, _, cx| Self::sign_out(cx))),
                ),
        )
    }

    fn render_danger(cx: &mut Context<Self>) -> impl IntoElement {
        let row = |text: String, buttons: Vec<Button>| {
            h_flex()
                .gap_3()
                .p_2()
                .justify_between()
                // min_w_0 lets the text wrap instead of pushing the buttons
                // out of the panel; the buttons keep their full width.
                .child(div().flex_1().min_w_0().text_sm().child(text))
                .child(h_flex().gap_2().flex_shrink_0().children(buttons))
        };
        panel("Your data", cx).w(px(PANEL_WIDTH)).child(
            v_flex()
                .child(row(
                    "Save everything (settings too) to a file, replace everything \
                         with a backup file (asks for your password), or undo a recent \
                         bulk change."
                        .to_owned(),
                    vec![
                        Button::new("back-up")
                            .label(BACK_UP_BUTTON)
                            .on_click(cx.listener(|_, _, _, cx| Self::back_up(cx))),
                        Button::new("restore")
                            .label(RESTORE_BUTTON)
                            .on_click(cx.listener(|_, _, window, cx| {
                                Self::choose_restore_file(window, cx);
                            })),
                        Button::new("undo")
                            .label(UNDO_BUTTON)
                            .on_click(cx.listener(|_, _, _, cx| Self::request_undo_list(cx))),
                    ],
                ))
                .child(row(
                    AUTO_BACKUPS_HINT.to_owned(),
                    vec![
                        Button::new("auto-backups")
                            .label(AUTO_BACKUPS_BUTTON)
                            .on_click(cx.listener(|_, _, _, cx| Self::request_auto_backups(cx))),
                    ],
                ))
                .child(row(
                    format!(
                        "Permanently delete every transaction, category and \
                             account. The built-in \"{OTHER_CATEGORY}\" and \
                             \"{START_CATEGORY}\" categories are kept. Asks for your password."
                    ),
                    vec![
                        Button::new("delete-all-data")
                            .label("Delete all data")
                            .danger()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.request_reset(window, cx);
                            })),
                    ],
                )),
        )
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("settings-page")
            .size_full()
            .child(
                v_flex()
                    .p_3()
                    .gap_3()
                    .items_start()
                    .child(self.render_theme(cx))
                    .child(self.render_startup(cx))
                    .child(self.render_pies(cx))
                    .child(self.render_amount_words(cx))
                    .child(self.render_upcoming_days(cx))
                    .child(self.render_new_accounts(cx))
                    .child(self.render_colors(cx))
                    .child(self.render_password(cx))
                    .child(self.two_factor.clone())
                    .child(self.sessions.clone())
                    .child(Self::render_account(cx))
                    .child(Self::render_danger(cx)),
            )
            .overflow_y_scrollbar()
    }
}

/// The Two-factor sign-in panel; its events become this page's.
fn two_factor_panel(
    subscriptions: &mut Vec<Subscription>,
    cx: &mut Context<SettingsPage>,
) -> Entity<TwoFactorPanel> {
    let panel = cx.new(|_| TwoFactorPanel::new());
    subscriptions.push(
        cx.subscribe(&panel, |_, _, event: &TwoFactorEvent, cx| match event {
            TwoFactorEvent::Notice(text) => cx.emit(PageEvent::Notice(text.clone())),
            TwoFactorEvent::Error(text) => cx.emit(PageEvent::Error(text.clone())),
            TwoFactorEvent::SessionEnded => cx.emit(SessionEnded),
            TwoFactorEvent::DeviceForgotten => cx.emit(LocalDeviceForgotten),
        }),
    );
    panel
}

/// One colour picker per role, showing `colors`; picking a colour calls
/// [`SettingsPage::set_color`]. Their subscriptions go into `subscriptions`.
fn color_pickers(
    colors: &Palette,
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<(ColorRole, Entity<ColorPickerState>)> {
    let mut pickers = Vec::with_capacity(ColorRole::ALL.len());
    for role in ColorRole::ALL {
        let shown = shown_color(colors, role, cx);
        let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(shown));
        subscriptions.push(cx.subscribe_in(
            &picker,
            window,
            move |this, _, event: &ColorPickerEvent, window, cx| {
                let ColorPickerEvent::Change(Some(color)) = event else {
                    return;
                };
                this.set_color(role, Some(from_hsla(*color)), window, cx);
            },
        ));
        pickers.push((role, picker));
    }
    pickers
}

/// The Signed-in devices panel; its events become this page's.
fn sessions_panel(
    subscriptions: &mut Vec<Subscription>,
    cx: &mut Context<SettingsPage>,
) -> Entity<SessionsPanel> {
    let panel = cx.new(|_| SessionsPanel::new());
    subscriptions.push(
        cx.subscribe(&panel, |_, _, event: &SessionsEvent, cx| match event {
            SessionsEvent::Notice(text) => cx.emit(PageEvent::Notice(text.clone())),
            SessionsEvent::Error(text) => cx.emit(PageEvent::Error(text.clone())),
            SessionsEvent::SessionEnded => cx.emit(SessionEnded),
        }),
    );
    panel
}

/// A number box showing `initial` that calls `apply` on Enter and when it
/// loses focus; its subscription goes into `subscriptions`.
fn applying_box(
    initial: &str,
    apply: fn(&mut SettingsPage, &mut Context<SettingsPage>),
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Entity<InputState> {
    let initial = initial.to_owned();
    let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
    subscriptions.push(cx.subscribe_in(
        &input,
        window,
        move |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::PressEnter { .. } | InputEvent::Blur => apply(this, cx),
            InputEvent::Change | InputEvent::Focus => {}
        },
    ));
    input
}

/// Small muted explanatory text.
fn note(text: &'static str, cx: &App) -> gpui_kit::Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// Shows `theme` now (a fixed light/dark mode, or the window's current
/// appearance for [`Theme::System`]) with the accent colour of `colors` on
/// top. `reload` reloads the theme's own colours even if the mode is
/// unchanged, which clearing the accent needs.
pub fn apply_appearance(
    theme: Theme,
    colors: &Palette,
    reload: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let mode = theme_mode(theme, ThemeMode::from(window.appearance()));
    if reload || cx.theme().mode != mode {
        GpuiTheme::change(mode, Some(window), cx);
    }
    apply_accent(colors.accent, cx);
}

/// The colour a picker shows for `role`: the user's colour, else the
/// default (the theme's primary colour for the accent).
fn shown_color(colors: &Palette, role: ColorRole, cx: &App) -> Hsla {
    match (colors.get(role), role) {
        (Some(color), _) => to_hsla(color),
        (None, ColorRole::Accent) => cx.theme().primary,
        (None, _) => to_hsla(role.light_default()),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{Entity, TestAppContext, VisualTestContext};

    use txn_core::StartPage;

    use super::*;
    use crate::ui::palette::active_palette;

    fn mount(
        cx: &mut TestAppContext,
        settings: UserSettings,
    ) -> (
        Entity<SettingsPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (page, cx) =
            cx.add_window_view(move |window, cx| SettingsPage::new(settings, window, cx));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &PageEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        (page, events, cx)
    }

    /// Listens for the page's [`SettingsChanged`] events.
    fn changes(
        page: &Entity<SettingsPage>,
        cx: &mut VisualTestContext,
    ) -> Rc<RefCell<Vec<SettingsChanged>>> {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        cx.update(|_, cx| {
            cx.subscribe(page, move |_, event: &SettingsChanged, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        seen
    }

    /// The settings sent by the last [`SettingsChanged`].
    fn last_saved(seen: &Rc<RefCell<Vec<SettingsChanged>>>) -> Option<UserSettings> {
        seen.borrow().last().map(|change| change.settings.clone())
    }

    /// The notices of every [`SettingsChanged`].
    fn notices(seen: &Rc<RefCell<Vec<SettingsChanged>>>) -> Vec<String> {
        seen.borrow()
            .iter()
            .map(|change| change.notice.clone())
            .collect()
    }

    fn is_dark(cx: &mut VisualTestContext) -> bool {
        cx.update(|_, cx| cx.theme().is_dark())
    }

    fn dark() -> UserSettings {
        UserSettings {
            theme: Theme::Dark,
            ..UserSettings::default()
        }
    }

    #[gpui_kit::test]
    fn saved_dark_theme_is_applied_on_open(cx: &mut TestAppContext) {
        let (_, _, cx) = mount(cx, dark());
        assert!(is_dark(cx));
    }

    #[gpui_kit::test]
    fn turning_off_track_new_accounts_saves_it(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, dark());
        let seen = changes(&page, cx);
        page.update(cx, |page, cx| page.set_track_new_accounts(false, cx));
        assert_eq!(
            last_saved(&seen),
            Some(UserSettings {
                track_new_accounts: false,
                ..dark()
            })
        );
    }

    #[gpui_kit::test]
    fn turning_off_track_new_accounts_says_how_they_start(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = changes(&page, cx);
        page.update(cx, |page, cx| page.set_track_new_accounts(false, cx));
        assert_eq!(notices(&seen), [track_new_accounts_set(false)]);
    }

    #[gpui_kit::test]
    fn track_new_accounts_from_another_device_is_shown(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        page.update_in(cx, |page, window, cx| {
            page.apply_settings(
                UserSettings {
                    track_new_accounts: false,
                    ..UserSettings::default()
                },
                window,
                cx,
            );
        });
        assert!(!page.read_with(cx, |page, _| page.settings().track_new_accounts));
    }

    #[gpui_kit::test]
    fn choosing_light_switches_back(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, dark());
        page.update_in(cx, |page, window, cx| {
            page.set_theme(Theme::Light, window, cx);
        });
        assert!(!is_dark(cx));
    }

    #[gpui_kit::test]
    fn choosing_dark_is_saved(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = changes(&page, cx);
        page.update_in(cx, |page, window, cx| {
            page.set_theme(Theme::Dark, window, cx);
        });
        assert_eq!(last_saved(&seen), Some(dark()));
    }

    #[gpui_kit::test]
    fn system_follows_window_appearance(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, dark());
        page.update_in(cx, |page, window, cx| {
            page.set_theme(Theme::System, window, cx);
        });
        let (mode, expected) =
            cx.update(|window, cx| (cx.theme().mode, ThemeMode::from(window.appearance())));
        assert_eq!(mode, expected);
    }

    #[gpui_kit::test]
    fn choosing_a_theme_reports_it(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = changes(&page, cx);
        page.update_in(cx, |page, window, cx| {
            page.set_theme(Theme::Dark, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(notices(&seen), ["Theme set to Dark"]);
    }

    #[gpui_kit::test]
    fn choosing_a_theme_leaves_the_status_to_the_app(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx, UserSettings::default());
        page.update_in(cx, |page, window, cx| {
            page.set_theme(Theme::Dark, window, cx);
        });
        cx.run_until_parked();
        assert!(events.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn sign_out_asks_the_app(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = Rc::new(RefCell::new(0));
        let sink = seen.clone();
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, _: &SignOutRequested, _| {
                *sink.borrow_mut() += 1;
            })
            .detach();
        });
        page.update_in(cx, |_, _, cx| SettingsPage::sign_out(cx));
        cx.run_until_parked();
        assert_eq!(*seen.borrow(), 1);
    }

    const MAROON: Rgb = Rgb::from_u32(0x006e_2b2b);

    fn primary(cx: &mut VisualTestContext) -> Hsla {
        cx.update(|_, cx| cx.theme().primary)
    }

    fn with_accent(theme: Theme) -> UserSettings {
        UserSettings {
            theme,
            colors: Palette {
                accent: Some(MAROON),
                ..Palette::default()
            },
            ..UserSettings::default()
        }
    }

    #[gpui_kit::test]
    fn choosing_start_page_is_saved(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = changes(&page, cx);
        page.update_in(cx, |page, window, cx| {
            page.set_start_page(Page::Entry, window, cx);
        });
        assert_eq!(
            last_saved(&seen).map(|settings| settings.start_page),
            Some(StartPage::Entry)
        );
    }

    #[gpui_kit::test]
    fn choosing_start_page_reports_it(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = changes(&page, cx);
        page.update_in(cx, |page, window, cx| {
            page.set_start_page(Page::Repeats, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(notices(&seen), ["Start page set to Repeats"]);
    }

    #[gpui_kit::test]
    fn saved_start_page_is_selected(cx: &mut TestAppContext) {
        let settings = UserSettings {
            start_page: StartPage::Lookahead,
            ..UserSettings::default()
        };
        let (page, _, cx) = mount(cx, settings);
        let select = page.read_with(cx, |page, _| page.start_page.clone());
        assert_eq!(
            select.read_with(cx, |select, _| select.selected_value().copied()),
            Some(Page::Lookahead)
        );
    }

    #[gpui_kit::test]
    fn choosing_colour_is_saved(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = changes(&page, cx);
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Good, Some(MAROON), window, cx);
        });
        assert_eq!(
            last_saved(&seen).and_then(|settings| settings.colors.good),
            Some(MAROON)
        );
    }

    #[gpui_kit::test]
    fn choosing_colour_updates_active_palette(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Bad, Some(MAROON), window, cx);
        });
        assert_eq!(cx.update(|_, cx| active_palette(cx).bad), Some(MAROON));
    }

    #[gpui_kit::test]
    fn saved_palette_is_active_on_open(cx: &mut TestAppContext) {
        let (_, _, cx) = mount(cx, with_accent(Theme::Light));
        assert_eq!(cx.update(|_, cx| active_palette(cx).accent), Some(MAROON));
    }

    #[gpui_kit::test]
    fn saved_accent_is_applied_on_open(cx: &mut TestAppContext) {
        let (_, _, cx) = mount(cx, with_accent(Theme::Dark));
        assert_eq!(primary(cx), to_hsla(MAROON));
    }

    #[gpui_kit::test]
    fn choosing_accent_applies_it_live(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Accent, Some(MAROON), window, cx);
        });
        assert_eq!(primary(cx), to_hsla(MAROON));
    }

    #[gpui_kit::test]
    fn accent_survives_theme_switch(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, with_accent(Theme::Light));
        page.update_in(cx, |page, window, cx| {
            page.set_theme(Theme::Dark, window, cx);
        });
        assert_eq!(primary(cx), to_hsla(MAROON));
    }

    #[gpui_kit::test]
    fn resetting_accent_restores_theme_primary(cx: &mut TestAppContext) {
        let (_, _, plain) = mount(cx, dark());
        let expected = primary(plain);
        let (page, _, cx) = mount(cx, with_accent(Theme::Dark));
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Accent, None, window, cx);
        });
        assert_eq!(primary(cx), expected);
    }

    #[gpui_kit::test]
    fn resetting_colour_is_saved(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, with_accent(Theme::Light));
        let seen = changes(&page, cx);
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Accent, None, window, cx);
        });
        assert!(last_saved(&seen).is_some_and(|settings| settings.colors.is_default()));
    }

    #[gpui_kit::test]
    fn choosing_colour_reports_it(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = changes(&page, cx);
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Neutral, Some(MAROON), window, cx);
        });
        cx.run_until_parked();
        assert_eq!(notices(&seen), ["Neutral colour set to #6e2b2b"]);
    }

    #[gpui_kit::test]
    fn resetting_colour_reports_it(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, with_accent(Theme::Light));
        let seen = changes(&page, cx);
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Accent, None, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(notices(&seen), ["Accent colour reset to default"]);
    }

    mod upcoming_days {
        use txn_core::messages::upcoming_days_set;
        use txn_core::settings::UpcomingDaysError;

        use super::*;

        /// Types `text` into the upcoming days box and applies it.
        fn apply(page: &Entity<SettingsPage>, cx: &mut VisualTestContext, text: &str) {
            let input = page.read_with(cx, |page, _| page.upcoming_input.clone());
            input.update_in(cx, |input, window, cx| input.set_value(text, window, cx));
            page.update_in(cx, |page, _, cx| page.apply_upcoming_days(cx));
        }

        fn limited(days: u32) -> UserSettings {
            UserSettings {
                upcoming_days: Some(days),
                ..UserSettings::default()
            }
        }

        fn shown(page: &Entity<SettingsPage>, cx: &mut VisualTestContext) -> String {
            let input = page.read_with(cx, |page, _| page.upcoming_input.clone());
            input.read_with(cx, |i, _| i.value().to_string())
        }

        #[gpui_kit::test]
        fn shows_the_saved_days(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, limited(30));
            assert_eq!(shown(&page, cx), "30");
        }

        #[gpui_kit::test]
        fn shows_a_blank_box_without_a_limit(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            assert_eq!(shown(&page, cx), "");
        }

        #[gpui_kit::test]
        fn valid_days_are_saved_and_reported(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            apply(&page, cx, "30");
            assert_eq!(
                (last_saved(&seen), notices(&seen)),
                (Some(limited(30)), vec![upcoming_days_set(Some(30))])
            );
        }

        #[gpui_kit::test]
        fn a_blank_box_saves_no_limit(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, limited(30));
            let seen = changes(&page, cx);
            apply(&page, cx, "");
            assert_eq!(last_saved(&seen), Some(UserSettings::default()));
        }

        #[gpui_kit::test]
        fn invalid_days_are_reported_and_not_saved(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, limited(30));
            let seen = changes(&page, cx);
            apply(&page, cx, "400");
            assert_eq!(
                (events.borrow().as_slice(), seen.borrow().len()),
                (
                    [PageEvent::Error(UpcomingDaysError.to_string())].as_slice(),
                    0
                )
            );
        }

        #[gpui_kit::test]
        fn settings_from_another_device_update_the_box(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            page.update_in(cx, |page, window, cx| {
                page.apply_settings(limited(14), window, cx);
            });
            assert_eq!(shown(&page, cx), "14");
        }
    }

    mod pie_slices {
        use super::*;

        /// Types `text` into the pie box and applies it (as blur would).
        fn apply(page: &Entity<SettingsPage>, cx: &mut VisualTestContext, text: &str) {
            let input = page.read_with(cx, |page, _| page.pie_input.clone());
            input.update_in(cx, |input, window, cx| input.set_value(text, window, cx));
            page.update_in(cx, |page, _, cx| page.apply_pie_slices(cx));
        }

        fn with(n: u32) -> UserSettings {
            UserSettings {
                pie_slices: n,
                ..UserSettings::default()
            }
        }

        #[gpui_kit::test]
        fn shows_the_saved_count(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, with(3));
            let input = page.read_with(cx, |page, _| page.pie_input.clone());
            assert_eq!(input.read_with(cx, |i, _| i.value().to_string()), "3");
        }

        #[gpui_kit::test]
        fn a_valid_count_is_saved(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            apply(&page, cx, "7");
            assert_eq!(
                last_saved(&seen).map(|settings| settings.pie_slices),
                Some(7)
            );
        }

        #[gpui_kit::test]
        fn a_valid_count_is_reported(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            apply(&page, cx, "7");
            assert_eq!(notices(&seen), [pie_slices_set(7)]);
        }

        #[gpui_kit::test]
        fn an_invalid_count_is_reported_and_not_saved(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, with(4));
            let seen = changes(&page, cx);
            apply(&page, cx, "9");
            let kept = page.read_with(cx, |page, _| page.settings().pie_slices);
            assert_eq!(
                (events.borrow().as_slice(), seen.borrow().len(), kept),
                (
                    [PageEvent::Error(
                        parse_pie_slices("9").unwrap_err().to_string()
                    )]
                    .as_slice(),
                    0,
                    4
                )
            );
        }

        #[gpui_kit::test]
        fn an_unchanged_count_does_nothing(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, with(4));
            let seen = changes(&page, cx);
            page.update_in(cx, |page, _, cx| page.apply_pie_slices(cx));
            assert_eq!((events.borrow().len(), seen.borrow().len()), (0, 0));
        }

        /// Focuses the pie box and types `text` into it.
        fn type_into(page: &Entity<SettingsPage>, cx: &mut VisualTestContext, text: &str) {
            use gpui_kit::Focusable as _;

            let input = page.read_with(cx, |page, _| page.pie_input.clone());
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
                cx.run_until_parked();
            };
            cx.update(|window, _| window.activate_window());
            draw(cx);
            cx.update(|window, cx| input.focus_handle(cx).focus(window, cx));
            draw(cx);
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.simulate_input(text);
            draw(cx);
        }

        fn box_text(page: &Entity<SettingsPage>, cx: &mut VisualTestContext) -> String {
            let input = page.read_with(cx, |page, _| page.pie_input.clone());
            input.read_with(cx, |input, _| input.value().to_string())
        }

        #[gpui_kit::test]
        fn settings_from_another_device_keep_a_box_being_typed_in(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, with(3));
            type_into(&page, cx, "6");
            page.update_in(cx, |page, window, cx| {
                page.apply_settings(with(2), window, cx);
            });
            assert_eq!(box_text(&page, cx), "6");
        }

        #[gpui_kit::test]
        fn settings_from_another_device_fill_the_box_when_not_typing(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, with(3));
            page.update_in(cx, |page, window, cx| {
                page.apply_settings(with(2), window, cx);
            });
            assert_eq!(box_text(&page, cx), "2");
        }

        #[gpui_kit::test]
        fn reload_keeps_a_half_typed_count(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let input = page.read_with(cx, |page, _| page.pie_input.clone());
            input.update_in(cx, |input, window, cx| input.set_value("6", window, cx));
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::default(), window, cx);
            });
            assert_eq!(input.read_with(cx, |i, _| i.value().to_string()), "6");
        }
    }

    mod amount_words {
        use txn_core::bulk::{format_amount_words, parse_amount_words};
        use txn_core::messages::amount_words_set;

        use super::*;

        fn with(words: &[&str]) -> UserSettings {
            UserSettings {
                amount_words: words.iter().map(|w| (*w).to_owned()).collect(),
                ..UserSettings::default()
            }
        }

        fn box_of(page: &Entity<SettingsPage>, cx: &mut VisualTestContext) -> Entity<InputState> {
            page.read_with(cx, |page, _| page.amount_words_input.clone())
        }

        fn apply(page: &Entity<SettingsPage>, cx: &mut VisualTestContext, text: &str) {
            let input = box_of(page, cx);
            input.update_in(cx, |input, window, cx| input.set_value(text, window, cx));
            page.update_in(cx, |page, _, cx| page.apply_amount_words(cx));
        }

        fn text(page: &Entity<SettingsPage>, cx: &mut VisualTestContext) -> String {
            box_of(page, cx).read_with(cx, |i, _| i.value().to_string())
        }

        #[gpui_kit::test]
        fn shows_the_saved_words(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, with(&["PayPal", "Venmo"]));
            assert_eq!(text(&page, cx), "PayPal, Venmo");
        }

        #[gpui_kit::test]
        fn valid_words_are_saved_and_reported(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            apply(&page, cx, "PayPal, Venmo");
            let words = parse_amount_words("PayPal, Venmo").unwrap();
            assert_eq!(
                (
                    last_saved(&seen).map(|settings| settings.amount_words),
                    notices(&seen)
                ),
                (Some(words.clone()), vec![amount_words_set(&words)])
            );
        }

        #[gpui_kit::test]
        fn blank_text_saves_no_words(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            apply(&page, cx, "");
            assert_eq!(
                last_saved(&seen).map(|settings| settings.amount_words),
                Some(Vec::new())
            );
        }

        #[gpui_kit::test]
        fn too_many_words_are_reported_and_not_saved(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            let long = "x".repeat(41);
            apply(&page, cx, &long);
            let error = parse_amount_words(&long).unwrap_err().to_string();
            assert_eq!(
                (
                    events.borrow().as_slice(),
                    seen.borrow().len(),
                    text(&page, cx)
                ),
                ([PageEvent::Error(error)].as_slice(), 0, long)
            );
        }

        #[gpui_kit::test]
        fn unchanged_text_does_nothing(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            page.update_in(cx, |page, _, cx| page.apply_amount_words(cx));
            assert_eq!((events.borrow().len(), seen.borrow().len()), (0, 0));
        }

        #[gpui_kit::test]
        fn settings_from_another_device_fill_the_box_when_not_typing(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let other = with(&["Square"]);
            page.update_in(cx, |page, window, cx| {
                page.apply_settings(other, window, cx);
            });
            assert_eq!(text(&page, cx), format_amount_words(&["Square".to_owned()]));
        }

        #[gpui_kit::test]
        fn reload_keeps_half_typed_words(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let input = box_of(&page, cx);
            input.update_in(cx, |input, window, cx| input.set_value("Ven", window, cx));
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::default(), window, cx);
            });
            assert_eq!(text(&page, cx), "Ven");
        }
    }

    mod change_password {
        use super::*;

        fn fill(page: &Entity<SettingsPage>, cx: &mut VisualTestContext, texts: [&str; 3]) {
            let inputs = page.read_with(cx, |page, _| {
                [
                    page.current_password.clone(),
                    page.new_password.clone(),
                    page.confirm_password.clone(),
                ]
            });
            for (input, text) in inputs.into_iter().zip(texts) {
                input.update_in(cx, |input, window, cx| input.set_value(text, window, cx));
            }
        }

        fn requests(
            page: &Entity<SettingsPage>,
            cx: &mut VisualTestContext,
        ) -> Rc<RefCell<Vec<ChangePasswordRequested>>> {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(page, move |_, event: &ChangePasswordRequested, _| {
                    sink.borrow_mut().push(event.clone());
                })
                .detach();
            });
            seen
        }

        fn submit(page: &Entity<SettingsPage>, cx: &mut VisualTestContext) {
            page.update_in(cx, SettingsPage::change_password);
            cx.run_until_parked();
        }

        fn values(page: &Entity<SettingsPage>, cx: &mut VisualTestContext) -> [String; 3] {
            let inputs = page.read_with(cx, |page, _| {
                [
                    page.current_password.clone(),
                    page.new_password.clone(),
                    page.confirm_password.clone(),
                ]
            });
            inputs.map(|input| input.read_with(cx, |input, _| input.value().to_string()))
        }

        #[gpui_kit::test]
        fn boxes_are_masked(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let input = page.read_with(cx, |page, _| page.new_password.clone());
            assert!(input.read_with(cx, |input, _| input.presentation().is_masked()));
        }

        #[gpui_kit::test]
        fn valid_change_is_requested(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = requests(&page, cx);
            fill(&page, cx, ["old-password", "new-password", "new-password"]);
            submit(&page, cx);
            assert_eq!(
                seen.borrow().as_slice(),
                [ChangePasswordRequested(PasswordChange {
                    current: "old-password".into(),
                    new: "new-password".into(),
                })]
            );
        }

        #[gpui_kit::test]
        fn short_password_is_reported(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, UserSettings::default());
            fill(&page, cx, ["old-password", "short", "short"]);
            submit(&page, cx);
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Error(
                    txn_core::PasswordError::TooShort.to_string()
                )]
            );
        }

        #[gpui_kit::test]
        fn mismatch_is_reported_and_not_requested(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, UserSettings::default());
            let seen = requests(&page, cx);
            fill(&page, cx, ["old-password", "new-password", "new-passwort"]);
            submit(&page, cx);
            assert_eq!(
                (events.borrow().clone(), seen.borrow().len()),
                (
                    vec![PageEvent::Error(
                        txn_core::PasswordError::Mismatch.to_string()
                    )],
                    0
                )
            );
        }

        #[gpui_kit::test]
        fn second_submit_waits_for_the_first(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = requests(&page, cx);
            fill(&page, cx, ["old-password", "new-password", "new-password"]);
            submit(&page, cx);
            submit(&page, cx);
            assert_eq!(seen.borrow().len(), 1);
        }

        #[gpui_kit::test]
        fn success_clears_the_boxes(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            fill(&page, cx, ["old-password", "new-password", "new-password"]);
            submit(&page, cx);
            page.update_in(cx, |page, window, cx| {
                page.password_change_finished(true, window, cx);
            });
            assert_eq!(
                values(&page, cx),
                [String::new(), String::new(), String::new()]
            );
        }

        #[gpui_kit::test]
        fn failure_keeps_the_boxes_and_allows_a_retry(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = requests(&page, cx);
            fill(
                &page,
                cx,
                ["wrong-password", "new-password", "new-password"],
            );
            submit(&page, cx);
            page.update_in(cx, |page, window, cx| {
                page.password_change_finished(false, window, cx);
            });
            submit(&page, cx);
            assert_eq!(
                (values(&page, cx)[0].clone(), seen.borrow().len()),
                ("wrong-password".to_owned(), 2)
            );
        }
    }

    mod backup_restore {
        use gpui_kit::WindowOptions;

        use super::*;
        use crate::fixtures::sample_backup;

        /// The page in a window with a Root (dialogs need one).
        fn mount_root(
            cx: &mut TestAppContext,
        ) -> (
            Entity<SettingsPage>,
            Rc<RefCell<Vec<PageEvent>>>,
            &mut VisualTestContext,
        ) {
            cx.update(gpui_kit::init);
            let (window, page) = cx.update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| SettingsPage::new(UserSettings::default(), window, cx))
                })
                .unwrap()
            });
            let cx = VisualTestContext::from_window(window, cx).into_mut();
            let events = Rc::new(RefCell::new(Vec::new()));
            let sink = events.clone();
            cx.update(|_, cx| {
                cx.subscribe(&page, move |_, event: &PageEvent, _| {
                    sink.borrow_mut().push(event.clone());
                })
                .detach();
            });
            (page, events, cx)
        }

        fn protected(
            page: &Entity<SettingsPage>,
            cx: &mut VisualTestContext,
        ) -> Rc<RefCell<Vec<ProtectedRequested>>> {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(page, move |_, event: &ProtectedRequested, _| {
                    sink.borrow_mut().push(event.clone());
                })
                .detach();
            });
            seen
        }

        fn back_ups(page: &Entity<SettingsPage>, cx: &mut VisualTestContext) -> Rc<RefCell<u32>> {
            let seen = Rc::new(RefCell::new(0));
            let sink = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(page, move |_, _: &BackUpRequested, _| {
                    *sink.borrow_mut() += 1;
                })
                .detach();
            });
            seen
        }

        fn dialog(
            page: &Entity<SettingsPage>,
            cx: &mut VisualTestContext,
        ) -> Entity<PasswordDialog> {
            page.read_with(cx, |page, _| page.prompt_dialog().unwrap())
        }

        fn type_password(page: &Entity<SettingsPage>, cx: &mut VisualTestContext, text: &str) {
            let dialog = dialog(page, cx);
            let input = dialog.read_with(cx, |dialog, _| dialog.input_for_test());
            input.update_in(cx, |input, window, cx| input.set_value(text, window, cx));
            cx.run_until_parked();
        }

        fn open_reset(page: &Entity<SettingsPage>, cx: &mut VisualTestContext) {
            page.update_in(cx, SettingsPage::request_reset);
        }

        fn has_dialog(cx: &mut VisualTestContext) -> bool {
            cx.update(gpui_kit::component::WindowExt::has_active_dialog)
        }

        #[gpui_kit::test]
        fn back_up_asks_the_app(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = back_ups(&page, cx);
            page.update_in(cx, |_, _, cx| SettingsPage::back_up(cx));
            cx.run_until_parked();
            assert_eq!(*seen.borrow(), 1);
        }

        #[gpui_kit::test]
        fn delete_all_opens_a_dialog(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            open_reset(&page, cx);
            assert!(has_dialog(cx));
        }

        #[gpui_kit::test]
        fn delete_all_sends_the_password(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = protected(&page, cx);
            open_reset(&page, cx);
            type_password(&page, cx, "secret");
            dialog(&page, cx).update(cx, PasswordDialog::submit);
            cx.run_until_parked();
            assert_eq!(
                seen.borrow().as_slice(),
                [ProtectedRequested {
                    action: ProtectedAction::DeleteAll,
                    password: "secret".into(),
                }]
            );
        }

        #[gpui_kit::test]
        fn delete_all_without_a_password_sends_nothing(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = protected(&page, cx);
            open_reset(&page, cx);
            dialog(&page, cx).update(cx, PasswordDialog::submit);
            cx.run_until_parked();
            assert!(seen.borrow().is_empty());
        }

        #[gpui_kit::test]
        fn back_up_first_asks_for_a_backup_and_closes_the_dialog(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = back_ups(&page, cx);
            open_reset(&page, cx);
            dialog(&page, cx).update(cx, |_, cx| cx.emit(PasswordEvent::BackUpFirst));
            cx.run_until_parked();
            assert_eq!((*seen.borrow(), has_dialog(cx)), (1, false));
        }

        #[gpui_kit::test]
        fn finishing_the_backup_reopens_delete_all(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            open_reset(&page, cx);
            dialog(&page, cx).update(cx, |_, cx| cx.emit(PasswordEvent::BackUpFirst));
            cx.run_until_parked();
            page.update_in(cx, SettingsPage::back_up_finished);
            assert!(has_dialog(cx));
        }

        #[gpui_kit::test]
        fn a_plain_backup_does_not_open_delete_all(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            page.update_in(cx, SettingsPage::back_up_finished);
            assert!(!has_dialog(cx));
        }

        #[gpui_kit::test]
        fn wrong_password_keeps_the_dialog_open_with_the_message(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            open_reset(&page, cx);
            page.update_in(cx, |page, window, cx| {
                page.protected_finished(Err("Wrong password".into()), window, cx);
            });
            let error = dialog(&page, cx).read_with(cx, |d, _| d.error().map(str::to_owned));
            assert_eq!(
                (has_dialog(cx), error.as_deref()),
                (true, Some("Wrong password"))
            );
        }

        #[gpui_kit::test]
        fn success_closes_the_dialog(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            open_reset(&page, cx);
            page.update_in(cx, |page, window, cx| {
                page.protected_finished(Ok(()), window, cx);
            });
            assert!(!has_dialog(cx));
        }

        fn undo_point() -> UndoPoint {
            use chrono::TimeZone as _;
            UndoPoint {
                id: txn_core::undo::UndoId(4),
                kind: txn_core::undo::UndoKind::MergeAccounts,
                label: "Merged \"A\" into \"B\"".into(),
                created_at: chrono::Utc.with_ymd_and_hms(2026, 12, 12, 9, 0, 0).unwrap(),
                changes_since: 0,
            }
        }

        fn undo_requests(
            page: &Entity<SettingsPage>,
            cx: &mut VisualTestContext,
        ) -> Rc<RefCell<Vec<UndoRequested>>> {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(page, move |_, event: &UndoRequested, _| {
                    sink.borrow_mut().push(event.clone());
                })
                .detach();
            });
            seen
        }

        #[gpui_kit::test]
        fn undo_asks_the_app_for_the_list(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = Rc::new(RefCell::new(0));
            let sink = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(&page, move |_, _: &UndoListRequested, _| {
                    *sink.borrow_mut() += 1;
                })
                .detach();
            });
            page.update_in(cx, |_, _, cx| SettingsPage::request_undo_list(cx));
            cx.run_until_parked();
            assert_eq!(*seen.borrow(), 1);
        }

        #[gpui_kit::test]
        fn showing_the_list_opens_the_undo_dialog(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            page.update_in(cx, |page, window, cx| {
                page.show_undo(vec![undo_point()], window, cx);
            });
            assert!(has_dialog(cx));
        }

        #[gpui_kit::test]
        fn confirming_an_undo_asks_the_app(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = undo_requests(&page, cx);
            page.update_in(cx, |page, window, cx| {
                page.show_undo(vec![undo_point()], window, cx);
            });
            let dialog = page.read_with(cx, |page, _| page.undo_dialog().unwrap());
            dialog.update(cx, |dialog, cx| {
                dialog.choose(undo_point().id, cx);
                dialog.confirm(cx);
            });
            assert_eq!(seen.borrow().as_slice(), [UndoRequested(undo_point())]);
        }

        #[gpui_kit::test]
        fn a_failed_undo_keeps_the_dialog_with_the_message(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            page.update_in(cx, |page, window, cx| {
                page.show_undo(vec![undo_point()], window, cx);
                page.undo_finished(Err("Not found".into()), window, cx);
            });
            let dialog = page.read_with(cx, |page, _| page.undo_dialog().unwrap());
            let error = dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned));
            assert_eq!(
                (has_dialog(cx), error.as_deref()),
                (true, Some("Not found"))
            );
        }

        #[gpui_kit::test]
        fn a_finished_undo_closes_the_dialog(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            page.update_in(cx, |page, window, cx| {
                page.show_undo(vec![undo_point()], window, cx);
                page.undo_finished(Ok(()), window, cx);
            });
            assert!(!has_dialog(cx));
        }

        fn auto_backup() -> AutoBackup {
            AutoBackup {
                id: txn_core::auto_backup::AutoBackupId(3),
                created_at: chrono::DateTime::UNIX_EPOCH,
                counts: txn_core::BackupCounts::default(),
            }
        }

        #[gpui_kit::test]
        fn automatic_backups_asks_the_app_for_the_list(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = Rc::new(RefCell::new(0));
            let sink = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(&page, move |_, _: &AutoBackupsRequested, _| {
                    *sink.borrow_mut() += 1;
                })
                .detach();
            });
            page.update_in(cx, |_, _, cx| SettingsPage::request_auto_backups(cx));
            cx.run_until_parked();
            assert_eq!(*seen.borrow(), 1);
        }

        #[gpui_kit::test]
        fn showing_automatic_backups_opens_their_dialog(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            page.update_in(cx, |page, window, cx| {
                page.show_auto_backups(vec![auto_backup()], window, cx);
            });
            assert!(has_dialog(cx));
        }

        #[gpui_kit::test]
        fn restore_in_the_list_asks_the_app(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(&page, move |_, event: &AutoBackupRequested, _| {
                    sink.borrow_mut().push(*event);
                })
                .detach();
            });
            page.update_in(cx, |page, window, cx| {
                page.show_auto_backups(vec![auto_backup()], window, cx);
            });
            let dialog = page.read_with(cx, |page, _| page.auto_backups_dialog().unwrap());
            dialog.update(cx, |dialog, cx| dialog.restore(auto_backup().id, cx));
            assert_eq!(
                seen.borrow().as_slice(),
                [AutoBackupRequested(
                    AutoBackupsEvent::Restore(auto_backup())
                )]
            );
        }

        #[gpui_kit::test]
        fn a_failed_fetch_shows_in_the_list(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            page.update_in(cx, |page, window, cx| {
                page.show_auto_backups(vec![auto_backup()], window, cx);
                page.auto_backup_finished(Some("Not found".into()), cx);
            });
            let dialog = page.read_with(cx, |page, _| page.auto_backups_dialog().unwrap());
            let error = dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned));
            assert_eq!(
                (has_dialog(cx), error.as_deref()),
                (true, Some("Not found"))
            );
        }

        #[gpui_kit::test]
        fn restoring_one_swaps_the_list_for_the_password_dialog(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = protected(&page, cx);
            page.update_in(cx, |page, window, cx| {
                page.show_auto_backups(vec![auto_backup()], window, cx);
                page.close_auto_backups(window, cx);
                page.request_restore(sample_backup(), window, cx);
            });
            type_password(&page, cx, "secret");
            dialog(&page, cx).update(cx, PasswordDialog::submit);
            cx.run_until_parked();
            assert_eq!(
                (
                    page.read_with(cx, |page, _| page.auto_backups_dialog().is_none()),
                    seen.borrow().len()
                ),
                (true, 1)
            );
        }

        #[gpui_kit::test]
        fn restore_confirmation_sends_the_backup_and_password(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = protected(&page, cx);
            page.update_in(cx, |page, window, cx| {
                page.request_restore(sample_backup(), window, cx);
            });
            type_password(&page, cx, "secret");
            dialog(&page, cx).update(cx, PasswordDialog::submit);
            cx.run_until_parked();
            assert_eq!(
                seen.borrow().as_slice(),
                [ProtectedRequested {
                    action: ProtectedAction::Restore(Box::new(sample_backup())),
                    password: "secret".into(),
                }]
            );
        }

        #[gpui_kit::test]
        fn restored_settings_are_applied(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let restored = UserSettings {
                theme: Theme::Dark,
                pie_slices: 3,
                start_page: StartPage::Entry,
                ..UserSettings::default()
            };
            page.update_in(cx, |page, window, cx| {
                page.apply_settings(restored.clone(), window, cx);
            });
            let (settings, dark) = (
                page.read_with(cx, |page, _| page.settings().clone()),
                cx.update(|_, cx| cx.theme().is_dark()),
            );
            assert_eq!((settings, dark), (restored, true));
        }

        #[gpui_kit::test]
        fn restored_settings_fill_the_pie_box(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let restored = UserSettings {
                pie_slices: 3,
                ..UserSettings::default()
            };
            page.update_in(cx, |page, window, cx| {
                page.apply_settings(restored, window, cx);
            });
            let pie = page.read_with(cx, |page, _| page.pie_input.clone());
            assert_eq!(pie.read_with(cx, |input, _| input.value().to_string()), "3");
        }

        #[gpui_kit::test]
        fn applying_settings_saves_nothing(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_root(cx);
            let seen = changes(&page, cx);
            page.update_in(cx, |page, window, cx| {
                page.apply_settings(dark(), window, cx);
            });
            cx.run_until_parked();
            assert!(seen.borrow().is_empty());
        }
    }

    #[gpui_kit::test]
    fn folding_a_summary_section_saves_without_a_notice(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = changes(&page, cx);
        page.update(cx, |page, cx| {
            page.toggle_summary_section(SummarySection::Chart, cx);
        });
        let saved = last_saved(&seen).expect("a save");
        assert_eq!(
            (saved.folded, notices(&seen)),
            (vec![SummarySection::Chart], vec![String::new()])
        );
    }

    #[gpui_kit::test]
    fn toggling_again_unfolds_and_keeps_the_other_settings(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, dark());
        let seen = changes(&page, cx);
        page.update(cx, |page, cx| {
            page.toggle_summary_section(SummarySection::Year, cx);
            page.toggle_summary_section(SummarySection::Year, cx);
        });
        let saved = last_saved(&seen).expect("a save");
        assert_eq!((saved.folded.len(), saved.theme), (0, dark().theme));
    }

    #[gpui_kit::test]
    fn hiding_the_checklist_saves_it(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, UserSettings::default());
        let seen = changes(&page, cx);
        page.update(cx, SettingsPage::hide_checklist);
        assert!(last_saved(&seen).is_some_and(|s| s.checklist_hidden));
    }
}
