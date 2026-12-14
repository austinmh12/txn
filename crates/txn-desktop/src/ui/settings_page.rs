//! Settings page: the light, dark or system theme, the page shown after
//! signing in, the minutes between automatic syncs and the
//! accent/good/neutral/bad colours (the user's [`UserSettings`], saved on the
//! server), changing the password, signing out and deleting all data.
//!
//! Each change applies at once and emits [`SettingsChanged`] with the whole
//! settings; the app saves them on the server and reports the result.
//!
//! "Sync every" applies like the Lookahead page's Days box: on Enter or when
//! the box loses focus, checked by [`txn_core::sync::parse_minutes`]. The
//! "Pie charts show the top" box works the same with
//! [`txn_core::details::parse_pie_slices`].

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, Theme as GpuiTheme, ThemeMode,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use txn_core::api::PasswordChange;
use txn_core::colors::{ColorRole, Palette, Rgb};
use txn_core::details::parse_pie_slices;
use txn_core::messages::{pie_slices_set, plural};
use txn_core::sync::{interval_set, parse_minutes};
use txn_core::{
    OTHER_CATEGORY, START_CATEGORY, Snapshot, Theme, UserSettings, validate_new_password,
};

use crate::command::Command;
use crate::settings::{THEMES, theme_label, theme_mode};
use crate::ui::app::Page;
use crate::ui::choice::{Choice, page_choices};
use crate::ui::palette::{apply_accent, from_hsla, set_active_palette, to_hsla};
use crate::ui::style::panel;
use crate::ui::{PageEvent, row_id};

/// Width of each settings panel.
const PANEL_WIDTH: f32 = 560.;

/// The start-page dropdown.
type PageSelect = SelectState<Vec<Choice<Page>>>;

/// The Settings page view.
pub struct SettingsPage {
    data: Rc<Snapshot>,
    settings: UserSettings,
    start_page: Entity<PageSelect>,
    /// One picker per [`ColorRole::ALL`], in that order.
    pickers: Vec<(ColorRole, Entity<ColorPickerState>)>,
    /// The "Sync every … minutes" box.
    sync_input: Entity<InputState>,
    /// The "Sync every" text last applied or rejected, so Enter followed by
    /// the box losing focus acts (and reports an error) only once.
    sync_committed: String,
    /// The "Pie charts show the top … categories or accounts" box.
    pie_input: Entity<InputState>,
    /// The pie box text last applied or rejected (like `sync_committed`).
    pie_committed: String,
    /// Change password: the current password, the new one and its
    /// confirmation (all masked).
    current_password: Entity<InputState>,
    new_password: Entity<InputState>,
    confirm_password: Entity<InputState>,
    /// A password change is on its way to the server.
    changing_password: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for SettingsPage {}

/// The user set a new number of minutes between automatic syncs; the app
/// reschedules its timer straight away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncIntervalChanged(pub u32);

impl EventEmitter<SyncIntervalChanged> for SettingsPage {}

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
        let selected = Page::ALL.iter().position(|p| *p == start);
        let start_page =
            cx.new(|cx| SelectState::new(page_choices(), selected.map(IndexPath::new), window, cx));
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
        let mut pickers = Vec::with_capacity(ColorRole::ALL.len());
        for role in ColorRole::ALL {
            let shown = shown_color(&settings.colors, role, cx);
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
        let sync_committed = settings.sync_minutes.to_string();
        let sync_input = applying_box(
            &sync_committed,
            Self::apply_sync_minutes,
            &mut subscriptions,
            window,
            cx,
        );
        let pie_committed = settings.pie_slices.to_string();
        let pie_input = applying_box(
            &pie_committed,
            Self::apply_pie_slices,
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
            sync_input,
            sync_committed,
            pie_input,
            pie_committed,
            start_page,
            pickers,
            current_password,
            new_password,
            confirm_password,
            changing_password: false,
            _subscriptions: subscriptions,
        }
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

    /// Applies the typed "Sync every" minutes: saves them and tells the app
    /// to reschedule, or keeps the old value and reports why the text was
    /// refused.
    pub fn apply_sync_minutes(&mut self, cx: &mut Context<Self>) {
        let text = self.sync_input.read(cx).value().to_string();
        if text == self.sync_committed {
            return;
        }
        self.sync_committed.clone_from(&text);
        match parse_minutes(&text) {
            Ok(minutes) => {
                self.settings.sync_minutes = minutes;
                cx.emit(SyncIntervalChanged(minutes));
                self.save_and_report(interval_set(minutes), cx);
            }
            Err(error) => cx.emit(PageEvent::Error(error.to_string())),
        }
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

    /// The settings as last chosen.
    #[cfg(test)]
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
            let settings = self.settings;
            apply_appearance(
                settings.theme,
                &settings.colors,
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

    /// Asks the app to save the settings and then report `notice`.
    fn save_and_report(&self, notice: String, cx: &mut Context<Self>) {
        cx.emit(SettingsChanged {
            settings: self.settings,
            notice,
        });
        cx.notify();
    }

    /// Asks for confirmation before deleting all data.
    pub fn request_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = confirm_reset(&self.data);
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let page = page.clone();
            alert
                .title("Delete all data")
                .description(prompt.clone())
                .show_cancel(true)
                .ok_text("Delete everything")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| page.update(cx, |_, cx| Self::confirm_reset(cx)).is_ok())
        });
    }

    /// Asks the app to delete all data (after the user confirmed).
    pub fn confirm_reset(cx: &mut Context<Self>) {
        cx.emit(PageEvent::Run(Command::ResetAll));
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

    fn render_sync(&self, cx: &mut Context<Self>) -> impl IntoElement {
        panel("Sync", cx).w(px(PANEL_WIDTH)).child(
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
                                .child("Sync every"),
                        )
                        .child(div().w(px(70.)).child(Input::new(&self.sync_input).small()))
                        .child(div().text_sm().child("minutes")),
                )
                .child(note(
                    "Reloads data saved by the other apps (1 to 60 minutes). Applies on Enter or when \
                     the box loses focus. The Sync button reloads straight away.",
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
        panel("Danger zone", cx).w(px(PANEL_WIDTH)).child(
            h_flex()
                .gap_3()
                .p_2()
                .justify_between()
                // min_w_0 lets the text wrap instead of pushing the button
                // out of the panel; the button keeps its full width.
                .child(div().flex_1().min_w_0().text_sm().child(format!(
                    "Permanently delete every transaction, bill, category and \
                             account. The built-in \"{OTHER_CATEGORY}\" and \
                             \"{START_CATEGORY}\" categories are kept."
                )))
                .child(
                    Button::new("delete-all-data")
                        .flex_shrink_0()
                        .label("Delete all data")
                        .danger()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.request_reset(window, cx);
                        })),
                ),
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
                    .child(self.render_sync(cx))
                    .child(self.render_pies(cx))
                    .child(self.render_colors(cx))
                    .child(self.render_password(cx))
                    .child(Self::render_account(cx))
                    .child(Self::render_danger(cx)),
            )
            .overflow_y_scrollbar()
    }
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

/// The confirmation shown before deleting all data, with what will go.
fn confirm_reset(data: &Snapshot) -> String {
    let categories = data.categories.iter().filter(|c| !c.is_protected).count();
    let categories = if categories == 1 {
        "1 category".to_owned()
    } else {
        format!("{categories} categories")
    };
    format!(
        "Permanently delete all data? This removes {}, {}, {} and {categories}, and cannot be \
         undone. The built-in \"{OTHER_CATEGORY}\" and \"{START_CATEGORY}\" categories are kept.",
        plural(data.transactions.len(), "transaction"),
        plural(data.bills.len(), "bill"),
        plural(data.accounts.len(), "account"),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{Entity, TestAppContext, VisualTestContext};

    use txn_core::StartPage;

    use super::*;
    use crate::fixtures::{account, category, date, spotify_bill, txn};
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
        seen.borrow().last().map(|change| change.settings)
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
    fn confirm_reset_emits_reset_all(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx, UserSettings::default());
        page.update_in(cx, |_, _, cx| SettingsPage::confirm_reset(cx));
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::ResetAll)]
        );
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
            page.set_start_page(Page::Bills, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(notices(&seen), ["Start page set to Bills"]);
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

    mod sync_every {
        use gpui_kit::Focusable as _;

        use super::*;

        /// Listens for the page's sync interval changes.
        fn intervals(
            page: &Entity<SettingsPage>,
            cx: &mut VisualTestContext,
        ) -> Rc<RefCell<Vec<u32>>> {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            cx.update(|_, cx| {
                cx.subscribe(page, move |_, event: &SyncIntervalChanged, _| {
                    sink.borrow_mut().push(event.0);
                })
                .detach();
            });
            seen
        }

        fn draw(cx: &mut VisualTestContext) {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }

        /// Focuses the "Sync every" box, replaces its text with `text`.
        fn type_minutes(page: &Entity<SettingsPage>, cx: &mut VisualTestContext, text: &str) {
            let input = page.read_with(cx, |page, _| page.sync_input.clone());
            cx.update(|window, _| window.activate_window());
            // Focus and blur events are derived from a drawn frame.
            draw(cx);
            cx.update(|window, cx| input.focus_handle(cx).focus(window, cx));
            draw(cx);
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.simulate_input(text);
            draw(cx);
        }

        fn press_enter(cx: &mut VisualTestContext) {
            cx.simulate_keystrokes("enter");
            draw(cx);
        }

        fn input_text(page: &Entity<SettingsPage>, cx: &mut VisualTestContext) -> String {
            let input = page.read_with(cx, |page, _| page.sync_input.clone());
            input.read_with(cx, |input, _| input.value().to_string())
        }

        fn every(minutes: u32) -> UserSettings {
            UserSettings {
                sync_minutes: minutes,
                ..UserSettings::default()
            }
        }

        #[gpui_kit::test]
        fn shows_the_saved_minutes(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, every(15));
            assert_eq!(input_text(&page, cx), "15");
        }

        #[gpui_kit::test]
        fn typing_does_not_apply_until_enter(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = intervals(&page, cx);
            type_minutes(&page, cx, "5");
            assert!(seen.borrow().is_empty());
        }

        #[gpui_kit::test]
        fn enter_tells_the_app_at_once(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = intervals(&page, cx);
            type_minutes(&page, cx, "5");
            press_enter(cx);
            assert_eq!(seen.borrow().as_slice(), [5]);
        }

        #[gpui_kit::test]
        fn enter_saves_the_minutes(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            type_minutes(&page, cx, "15");
            press_enter(cx);
            assert_eq!(
                last_saved(&seen).map(|settings| settings.sync_minutes),
                Some(15)
            );
        }

        #[gpui_kit::test]
        fn enter_reports_the_change(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            type_minutes(&page, cx, "15");
            press_enter(cx);
            assert_eq!(
                notices(&seen),
                ["Syncing with the database every 15 minutes"]
            );
        }

        #[gpui_kit::test]
        fn one_minute_is_singular(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = changes(&page, cx);
            type_minutes(&page, cx, "1");
            press_enter(cx);
            assert_eq!(notices(&seen), ["Syncing with the database every 1 minute"]);
        }

        #[gpui_kit::test]
        fn blur_applies_too(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            let seen = intervals(&page, cx);
            type_minutes(&page, cx, "30");
            page.update_in(cx, |page, _, cx| page.apply_sync_minutes(cx));
            assert_eq!(seen.borrow().as_slice(), [30]);
        }

        #[gpui_kit::test]
        fn invalid_minutes_are_reported(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, UserSettings::default());
            type_minutes(&page, cx, "61");
            press_enter(cx);
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Error(
                    "Sync every must be a whole number of minutes from 1 to 60".into()
                )]
            );
        }

        #[gpui_kit::test]
        fn invalid_minutes_keep_the_old_value(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, every(20));
            let seen = intervals(&page, cx);
            let saved = changes(&page, cx);
            type_minutes(&page, cx, "0");
            press_enter(cx);
            let kept = page.read_with(cx, |page, _| page.settings().sync_minutes);
            assert_eq!(
                (kept, seen.borrow().len(), saved.borrow().len()),
                (20, 0, 0)
            );
        }

        #[gpui_kit::test]
        fn enter_then_blur_reports_once(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, UserSettings::default());
            type_minutes(&page, cx, "abc");
            press_enter(cx);
            page.update_in(cx, |page, _, cx| page.apply_sync_minutes(cx));
            assert_eq!(events.borrow().len(), 1);
        }

        #[gpui_kit::test]
        fn reload_keeps_half_typed_minutes(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, UserSettings::default());
            type_minutes(&page, cx, "4");
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::default(), window, cx);
            });
            assert_eq!(input_text(&page, cx), "4");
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

    mod confirm_reset {
        use super::*;

        #[test]
        fn counts_what_will_be_deleted_except_builtin_categories() {
            let checking = account(1, "Checking", true);
            let shop = account(2, "Shop", false);
            let data = Snapshot {
                categories: vec![
                    category(1, OTHER_CATEGORY),
                    category(2, START_CATEGORY),
                    category(3, "Gas"),
                ],
                accounts: vec![checking.clone(), shop.clone()],
                bills: vec![spotify_bill()],
                transactions: vec![
                    txn(1, date(2026, 1, 1), 100, &checking, &shop),
                    txn(2, date(2026, 1, 2), 200, &checking, &shop),
                ],
                repeats: Vec::new(),
                reconciliations: Vec::new(),
            };
            assert_eq!(
                confirm_reset(&data),
                "Permanently delete all data? This removes 2 transactions, 1 bill, 2 accounts \
                 and 1 category, and cannot be undone. The built-in \"Other\" and \"Start\" \
                 categories are kept."
            );
        }
    }
}
