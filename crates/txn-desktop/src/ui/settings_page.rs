//! Settings page: pick the light, dark or system theme (saved between runs)
//! and delete all data.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, Context, EventEmitter, FontWeight, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Window, div, px,
};
use txn_core::messages::plural;
use txn_core::{OTHER_CATEGORY, START_CATEGORY, Snapshot};

use crate::command::Command;
use crate::settings::{Settings, ThemeChoice};
use crate::ui::style::panel;
use crate::ui::{PageEvent, row_id};

/// The Settings page view.
pub struct SettingsPage {
    data: Rc<Snapshot>,
    settings: Settings,
    /// Where settings are saved; `None` keeps them for this run only.
    path: Option<PathBuf>,
    _appearance: Subscription,
}

impl EventEmitter<PageEvent> for SettingsPage {}

impl SettingsPage {
    /// Creates the page and applies the saved theme to the app.
    pub fn new(
        settings: Settings,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        apply_theme(settings.theme, window, cx);
        // Re-apply when the OS switches light/dark, for the "System" choice.
        let appearance = cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
            if this.settings.theme == ThemeChoice::System {
                apply_theme(ThemeChoice::System, window, cx);
            }
        });
        Self {
            data: Rc::default(),
            settings,
            path,
            _appearance: appearance,
        }
    }

    /// Shows freshly loaded data (used for the delete confirmation).
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.data = data;
        cx.notify();
    }

    /// Switches to `theme`, applies it and saves it for the next run.
    pub fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme = theme;
        apply_theme(theme, window, cx);
        let event = match self.path.as_deref().map(|path| self.settings.save(path)) {
            Some(Err(error)) => PageEvent::Error(format!("Could not save settings: {error}")),
            Some(Ok(())) | None => PageEvent::Notice(format!("Theme set to {theme}")),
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
        panel("Appearance", cx).w(px(560.)).child(
            v_flex()
                .gap_2()
                .p_2()
                .child(div().text_sm().font_weight(FontWeight::BOLD).child("Theme"))
                .child(h_flex().gap_2().children(buttons))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("System follows your operating system's light or dark mode."),
                ),
        )
    }

    fn render_danger(cx: &mut Context<Self>) -> impl IntoElement {
        panel("Danger zone", cx).w(px(560.)).child(
            h_flex()
                .gap_3()
                .p_2()
                .justify_between()
                .child(div().flex_1().text_sm().child(format!(
                    "Permanently delete every transaction, bill, category and \
                             account. The built-in \"{OTHER_CATEGORY}\" and \
                             \"{START_CATEGORY}\" categories are kept."
                )))
                .child(
                    Button::new("delete-all-data")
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
        v_flex()
            .size_full()
            .p_3()
            .gap_3()
            .items_start()
            .child(self.render_theme(cx))
            .child(Self::render_danger(cx))
    }
}

/// Shows `choice` now: a fixed light/dark mode, or the window's current
/// appearance for [`ThemeChoice::System`].
fn apply_theme(choice: ThemeChoice, window: &mut Window, cx: &mut App) {
    let mode = choice.mode(ThemeMode::from(window.appearance()));
    if cx.theme().mode != mode {
        Theme::change(mode, Some(window), cx);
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

    use super::*;
    use crate::fixtures::{account, category, date, spotify_bill, txn};
    use crate::settings::tests::temp_settings_path;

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
