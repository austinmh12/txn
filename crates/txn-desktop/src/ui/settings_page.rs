//! Settings page: the light, dark or system theme, the page shown at
//! launch, the minutes between automatic syncs, the accent/good/neutral/bad
//! colours (all saved between runs), signing out and deleting all data.
//!
//! "Sync every" applies like the Lookahead page's Days box: on Enter or when
//! the box loses focus, checked by [`txn_core::sync::parse_minutes`].

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, Theme, ThemeMode, WindowExt as _,
    h_flex, v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use txn_core::colors::{ColorRole, Rgb};
use txn_core::messages::plural;
use txn_core::sync::{interval_set, parse_minutes};
use txn_core::{OTHER_CATEGORY, START_CATEGORY, Snapshot};

use crate::command::Command;
use crate::settings::{Settings, ThemeChoice};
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
    settings: Settings,
    /// Where settings are saved; `None` keeps them for this run only.
    path: Option<PathBuf>,
    start_page: Entity<PageSelect>,
    /// One picker per [`ColorRole::ALL`], in that order.
    pickers: Vec<(ColorRole, Entity<ColorPickerState>)>,
    /// The "Sync every … minutes" box.
    sync_input: Entity<InputState>,
    /// The "Sync every" text last applied or rejected, so Enter followed by
    /// the box losing focus acts (and reports an error) only once.
    sync_committed: String,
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

impl SettingsPage {
    /// Creates the page and applies the saved theme and colours to the app.
    pub fn new(
        settings: Settings,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        set_active_palette(settings.colors, cx);
        apply_appearance(&settings, false, window, cx);
        // Re-apply when the OS switches light/dark, for the "System" choice.
        let appearance = cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
            if this.settings.theme == ThemeChoice::System {
                apply_appearance(&this.settings, false, window, cx);
                this.sync_picker(ColorRole::Accent, window, cx);
            }
        });
        let selected = Page::ALL.iter().position(|p| *p == settings.start_page);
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
            let shown = shown_color(&settings, role, cx);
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
        let initial = sync_committed.clone();
        let sync_input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        subscriptions.push(cx.subscribe_in(
            &sync_input,
            window,
            |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => this.apply_sync_minutes(cx),
                InputEvent::Change | InputEvent::Focus => {}
            },
        ));
        Self {
            data: Rc::default(),
            settings,
            path,
            sync_input,
            sync_committed,
            start_page,
            pickers,
            _subscriptions: subscriptions,
        }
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

    /// The settings as last chosen (and saved).
    pub fn settings(&self) -> &Settings {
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
    /// it for the next run.
    pub fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme = theme;
        apply_appearance(&self.settings, false, window, cx);
        self.sync_picker(ColorRole::Accent, window, cx);
        self.save_and_report(format!("Theme set to {theme}"), cx);
    }

    /// Opens on `page` from the next launch, and saves that.
    pub fn set_start_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.start_page = page;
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
            apply_appearance(&self.settings, color.is_none(), window, cx);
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
        let shown = shown_color(&self.settings, role, cx);
        if let Some((_, picker)) = self.pickers.iter().find(|(r, _)| *r == role) {
            picker.update(cx, |picker, cx| picker.set_value(shown, window, cx));
        }
    }

    /// Saves the settings, then reports `notice` (or the save error).
    fn save_and_report(&self, notice: String, cx: &mut Context<Self>) {
        let event = match self.path.as_deref().map(|path| self.settings.save(path)) {
            Some(Err(error)) => PageEvent::Error(format!("Could not save settings: {error}")),
            Some(Ok(())) | None => PageEvent::Notice(notice),
        };
        cx.emit(event);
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
        let buttons = ThemeChoice::ALL.into_iter().map(|choice| {
            let button = Button::new(row_id("theme", choice.label()))
                .label(choice.label())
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
                .child(note("The tab shown when the app starts.", cx)),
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
                        .child("Close the database connection and go back to the sign-in page."),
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
                    .child(self.render_colors(cx))
                    .child(Self::render_account(cx))
                    .child(Self::render_danger(cx)),
            )
            .overflow_y_scrollbar()
    }
}

/// Small muted explanatory text.
fn note(text: &'static str, cx: &App) -> gpui_kit::Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// Shows `settings`' theme now (a fixed light/dark mode, or the window's
/// current appearance for [`ThemeChoice::System`]) with its accent colour on
/// top. `reload` reloads the theme's own colours even if the mode is
/// unchanged, which clearing the accent needs.
pub fn apply_appearance(settings: &Settings, reload: bool, window: &mut Window, cx: &mut App) {
    let mode = settings.theme.mode(ThemeMode::from(window.appearance()));
    if reload || cx.theme().mode != mode {
        Theme::change(mode, Some(window), cx);
    }
    apply_accent(settings.colors.accent, cx);
}

/// The colour a picker shows for `role`: the user's colour, else the
/// default (the theme's primary colour for the accent).
fn shown_color(settings: &Settings, role: ColorRole, cx: &App) -> Hsla {
    match (settings.colors.get(role), role) {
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

    use txn_core::colors::Palette;

    use super::*;
    use crate::fixtures::{account, category, date, spotify_bill, txn};
    use crate::settings::tests::temp_settings_path;
    use crate::ui::palette::active_palette;

    fn mount(
        cx: &mut TestAppContext,
        settings: Settings,
        path: Option<PathBuf>,
    ) -> (
        Entity<SettingsPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (page, cx) =
            cx.add_window_view(move |window, cx| SettingsPage::new(settings, path, window, cx));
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

    fn is_dark(cx: &mut VisualTestContext) -> bool {
        cx.update(|_, cx| cx.theme().is_dark())
    }

    fn dark() -> Settings {
        Settings {
            theme: ThemeChoice::Dark,
            ..Settings::default()
        }
    }

    #[gpui_kit::test]
    fn saved_dark_theme_is_applied_on_open(cx: &mut TestAppContext) {
        let (_, _, cx) = mount(cx, dark(), None);
        assert!(is_dark(cx));
    }

    #[gpui_kit::test]
    fn choosing_light_switches_back(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, dark(), None);
        page.update_in(cx, |page, window, cx| {
            page.set_theme(ThemeChoice::Light, window, cx);
        });
        assert!(!is_dark(cx));
    }

    #[gpui_kit::test]
    fn choosing_dark_is_saved(cx: &mut TestAppContext) {
        let (_dir, path) = temp_settings_path();
        let (page, _, cx) = mount(cx, Settings::default(), Some(path.clone()));
        page.update_in(cx, |page, window, cx| {
            page.set_theme(ThemeChoice::Dark, window, cx);
        });
        assert_eq!(Settings::load(&path).unwrap(), dark());
    }

    #[gpui_kit::test]
    fn system_follows_window_appearance(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, dark(), None);
        page.update_in(cx, |page, window, cx| {
            page.set_theme(ThemeChoice::System, window, cx);
        });
        let (mode, expected) =
            cx.update(|window, cx| (cx.theme().mode, ThemeMode::from(window.appearance())));
        assert_eq!(mode, expected);
    }

    #[gpui_kit::test]
    fn choosing_a_theme_reports_it(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx, Settings::default(), None);
        page.update_in(cx, |page, window, cx| {
            page.set_theme(ThemeChoice::Dark, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Notice("Theme set to Dark".into())]
        );
    }

    #[gpui_kit::test]
    fn save_failure_is_reported(cx: &mut TestAppContext) {
        let (_dir, blocker) = temp_settings_path();
        Settings::default().save(&blocker).unwrap();
        let (page, events, cx) = mount(cx, Settings::default(), Some(blocker.join("x.toml")));
        page.update_in(cx, |page, window, cx| {
            page.set_theme(ThemeChoice::Dark, window, cx);
        });
        cx.run_until_parked();
        assert!(matches!(
            events.borrow().as_slice(),
            [PageEvent::Error(message)] if message.starts_with("Could not save settings")
        ));
    }

    #[gpui_kit::test]
    fn confirm_reset_emits_reset_all(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx, Settings::default(), None);
        page.update_in(cx, |_, _, cx| SettingsPage::confirm_reset(cx));
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::ResetAll)]
        );
    }

    #[gpui_kit::test]
    fn sign_out_asks_the_app(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, Settings::default(), None);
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

    fn with_accent(theme: ThemeChoice) -> Settings {
        Settings {
            theme,
            colors: Palette {
                accent: Some(MAROON),
                ..Palette::default()
            },
            ..Settings::default()
        }
    }

    #[gpui_kit::test]
    fn choosing_start_page_is_saved(cx: &mut TestAppContext) {
        let (_dir, path) = temp_settings_path();
        let (page, _, cx) = mount(cx, Settings::default(), Some(path.clone()));
        page.update_in(cx, |page, window, cx| {
            page.set_start_page(Page::Entry, window, cx);
        });
        assert_eq!(Settings::load(&path).unwrap().start_page, Page::Entry);
    }

    #[gpui_kit::test]
    fn choosing_start_page_reports_it(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx, Settings::default(), None);
        page.update_in(cx, |page, window, cx| {
            page.set_start_page(Page::Bills, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Notice("Start page set to Bills".into())]
        );
    }

    #[gpui_kit::test]
    fn choosing_colour_is_saved(cx: &mut TestAppContext) {
        let (_dir, path) = temp_settings_path();
        let (page, _, cx) = mount(cx, Settings::default(), Some(path.clone()));
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Good, Some(MAROON), window, cx);
        });
        assert_eq!(Settings::load(&path).unwrap().colors.good, Some(MAROON));
    }

    #[gpui_kit::test]
    fn choosing_colour_updates_active_palette(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, Settings::default(), None);
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Bad, Some(MAROON), window, cx);
        });
        assert_eq!(cx.update(|_, cx| active_palette(cx).bad), Some(MAROON));
    }

    #[gpui_kit::test]
    fn saved_palette_is_active_on_open(cx: &mut TestAppContext) {
        let (_, _, cx) = mount(cx, with_accent(ThemeChoice::Light), None);
        assert_eq!(cx.update(|_, cx| active_palette(cx).accent), Some(MAROON));
    }

    #[gpui_kit::test]
    fn saved_accent_is_applied_on_open(cx: &mut TestAppContext) {
        let (_, _, cx) = mount(cx, with_accent(ThemeChoice::Dark), None);
        assert_eq!(primary(cx), to_hsla(MAROON));
    }

    #[gpui_kit::test]
    fn choosing_accent_applies_it_live(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, Settings::default(), None);
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Accent, Some(MAROON), window, cx);
        });
        assert_eq!(primary(cx), to_hsla(MAROON));
    }

    #[gpui_kit::test]
    fn accent_survives_theme_switch(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx, with_accent(ThemeChoice::Light), None);
        page.update_in(cx, |page, window, cx| {
            page.set_theme(ThemeChoice::Dark, window, cx);
        });
        assert_eq!(primary(cx), to_hsla(MAROON));
    }

    #[gpui_kit::test]
    fn resetting_accent_restores_theme_primary(cx: &mut TestAppContext) {
        let (_, _, plain) = mount(cx, dark(), None);
        let expected = primary(plain);
        let mut accented = with_accent(ThemeChoice::Dark);
        accented.theme = ThemeChoice::Dark;
        let (page, _, cx) = mount(cx, accented, None);
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Accent, None, window, cx);
        });
        assert_eq!(primary(cx), expected);
    }

    #[gpui_kit::test]
    fn resetting_colour_is_saved(cx: &mut TestAppContext) {
        let (_dir, path) = temp_settings_path();
        let (page, _, cx) = mount(cx, with_accent(ThemeChoice::Light), Some(path.clone()));
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Accent, None, window, cx);
        });
        assert!(Settings::load(&path).unwrap().colors.is_default());
    }

    #[gpui_kit::test]
    fn choosing_colour_reports_it(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx, Settings::default(), None);
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Neutral, Some(MAROON), window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Notice("Neutral colour set to #6e2b2b".into())]
        );
    }

    #[gpui_kit::test]
    fn resetting_colour_reports_it(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx, with_accent(ThemeChoice::Light), None);
        page.update_in(cx, |page, window, cx| {
            page.set_color(ColorRole::Accent, None, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Notice("Accent colour reset to default".into())]
        );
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

        fn every(minutes: u32) -> Settings {
            Settings {
                sync_minutes: minutes,
                ..Settings::default()
            }
        }

        #[gpui_kit::test]
        fn shows_the_saved_minutes(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, every(15), None);
            assert_eq!(input_text(&page, cx), "15");
        }

        #[gpui_kit::test]
        fn typing_does_not_apply_until_enter(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, Settings::default(), None);
            let seen = intervals(&page, cx);
            type_minutes(&page, cx, "5");
            assert!(seen.borrow().is_empty());
        }

        #[gpui_kit::test]
        fn enter_tells_the_app_at_once(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, Settings::default(), None);
            let seen = intervals(&page, cx);
            type_minutes(&page, cx, "5");
            press_enter(cx);
            assert_eq!(seen.borrow().as_slice(), [5]);
        }

        #[gpui_kit::test]
        fn enter_saves_the_minutes(cx: &mut TestAppContext) {
            let (_dir, path) = temp_settings_path();
            let (page, _, cx) = mount(cx, Settings::default(), Some(path.clone()));
            type_minutes(&page, cx, "15");
            press_enter(cx);
            assert_eq!(Settings::load(&path).unwrap().sync_minutes, 15);
        }

        #[gpui_kit::test]
        fn enter_reports_the_change(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, Settings::default(), None);
            type_minutes(&page, cx, "15");
            press_enter(cx);
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Notice(
                    "Syncing with the database every 15 minutes".into()
                )]
            );
        }

        #[gpui_kit::test]
        fn one_minute_is_singular(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, Settings::default(), None);
            type_minutes(&page, cx, "1");
            press_enter(cx);
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Notice(
                    "Syncing with the database every 1 minute".into()
                )]
            );
        }

        #[gpui_kit::test]
        fn blur_applies_too(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, Settings::default(), None);
            let seen = intervals(&page, cx);
            type_minutes(&page, cx, "30");
            page.update_in(cx, |page, _, cx| page.apply_sync_minutes(cx));
            assert_eq!(seen.borrow().as_slice(), [30]);
        }

        #[gpui_kit::test]
        fn invalid_minutes_are_reported(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, Settings::default(), None);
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
            let (_dir, path) = temp_settings_path();
            let (page, _, cx) = mount(cx, every(20), Some(path.clone()));
            let seen = intervals(&page, cx);
            type_minutes(&page, cx, "0");
            press_enter(cx);
            let kept = page.read_with(cx, |page, _| page.settings.sync_minutes);
            assert_eq!((kept, seen.borrow().len(), path.exists()), (20, 0, false));
        }

        #[gpui_kit::test]
        fn enter_then_blur_reports_once(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx, Settings::default(), None);
            type_minutes(&page, cx, "abc");
            press_enter(cx);
            page.update_in(cx, |page, _, cx| page.apply_sync_minutes(cx));
            assert_eq!(events.borrow().len(), 1);
        }

        #[gpui_kit::test]
        fn reload_keeps_half_typed_minutes(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx, Settings::default(), None);
            type_minutes(&page, cx, "4");
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::default(), window, cx);
            });
            assert_eq!(input_text(&page, cx), "4");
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
