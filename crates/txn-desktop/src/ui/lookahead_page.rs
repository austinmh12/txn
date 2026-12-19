//! Lookahead page: each tracked account's end-of-day balance for today and
//! the next few days, with a "Days" box choosing how far ahead to look.
//!
//! The page is read-only. The days value is parsed by
//! [`txn_core::lookahead::parse_days`] and the table built by
//! [`Lookahead::build`]; this view only mirrors them into an input and a table.
//! Above the table, a Low balance panel lists [`Lookahead::warnings`] for
//! the user's limits, and cells below a limit are drawn in the Bad colour.
//! Each accepted "Days" value is announced with [`LookaheadDaysChanged`] so
//! the Summary page warns over the same window.

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div, px,
};
use txn_core::Snapshot;
use txn_core::empty;
use txn_core::lookahead::{DEFAULT_DAYS, Lookahead, parse_days};

use crate::dates::today;
use crate::grid::lookahead_grid;
use crate::ui::PageEvent;
use crate::ui::style::{empty_state, field, low_balance_panel, panel};
use crate::ui::table::GridDelegate;

/// The Lookahead page view.
pub struct LookaheadPage {
    data: Rc<Snapshot>,
    /// Days ahead the table shows (the last accepted "Days" value).
    days: u32,
    days_input: Entity<InputState>,
    /// The "Days" text last applied or rejected, so Enter followed by the
    /// box losing focus acts (and reports an error) only once.
    committed: String,
    table: Entity<TableState<GridDelegate>>,
    /// Low-balance warning lines for the current table.
    warnings: Vec<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for LookaheadPage {}

/// The user applied a new "Days" value; the Summary page's warnings use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookaheadDaysChanged(pub u32);

impl EventEmitter<LookaheadDaysChanged> for LookaheadPage {}

impl LookaheadPage {
    /// Creates the page looking [`DEFAULT_DAYS`] ahead.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let table = cx.new(|cx| {
            TableState::new(GridDelegate::new(), window, cx)
                .sortable(false)
                .col_movable(false)
                .col_selectable(false)
                .row_header(false)
        });
        let committed = DEFAULT_DAYS.to_string();
        let initial = committed.clone();
        let days_input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let subscriptions =
            vec![
                cx.subscribe_in(&days_input, window, |this, _, event: &InputEvent, _, cx| {
                    match event {
                        InputEvent::PressEnter { .. } | InputEvent::Blur => this.apply_days(cx),
                        InputEvent::Change | InputEvent::Focus => {}
                    }
                }),
            ];
        Self {
            data: Rc::default(),
            days: DEFAULT_DAYS,
            days_input,
            committed,
            table,
            warnings: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.data = data;
        self.refresh_grid(cx);
    }

    /// Days ahead the table currently shows.
    #[cfg(test)]
    fn days(&self) -> u32 {
        self.days
    }

    /// The low-balance warning lines shown above the table.
    #[cfg(test)]
    fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Applies the typed "Days" value: rebuilds the table, or keeps the
    /// current one and reports why the value was refused.
    pub fn apply_days(&mut self, cx: &mut Context<Self>) {
        let text = self.days_input.read(cx).value().to_string();
        if text == self.committed {
            return;
        }
        self.committed.clone_from(&text);
        match parse_days(&text) {
            Ok(days) => {
                self.days = days;
                self.refresh_grid(cx);
                cx.emit(LookaheadDaysChanged(days));
            }
            Err(error) => cx.emit(PageEvent::Error(error.to_string())),
        }
    }

    fn refresh_grid(&mut self, cx: &mut Context<Self>) {
        let today = today();
        let lookahead = Lookahead::build(
            &self.data.accounts,
            &self.data.transactions,
            today,
            self.days,
        );
        let limits = &self.data.low_balance_limits;
        self.warnings = lookahead
            .warnings(limits)
            .iter()
            .map(|w| w.text(today))
            .collect();
        let grid = lookahead_grid(&lookahead, limits);
        self.table.update(cx, |table, cx| {
            table.delegate_mut().grid = grid;
            table.refresh(cx);
            cx.notify();
        });
        cx.notify();
    }

    /// The table's column headers and the text of each row.
    #[cfg(test)]
    fn table_text(&self, cx: &gpui_kit::App) -> (Vec<String>, Vec<Vec<String>>) {
        let grid = &self.table.read(cx).delegate().grid;
        (
            grid.columns.iter().map(|c| c.name.clone()).collect(),
            grid.rows
                .iter()
                .map(|r| r.cells.iter().map(|c| c.text.clone()).collect())
                .collect(),
        )
    }
}

impl Render for LookaheadPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_accounts = self.table.read(cx).delegate().grid.columns.len() > 1;
        v_flex()
            .size_full()
            .gap_2()
            .p_3()
            .child(
                h_flex().child(
                    div()
                        .w(px(120.))
                        .child(field("Days", Input::new(&self.days_input).small())),
                ),
            )
            .children(low_balance_panel(&self.warnings, cx))
            .child(
                panel("Balances Ahead", cx)
                    .flex_1()
                    .min_h_0()
                    .child(if has_accounts {
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(DataTable::new(&self.table).stripe(true).bordered(false))
                    } else {
                        div().child(empty_state(
                            empty::tracked_accounts(&self.data),
                            "empty-lookahead",
                            cx,
                        ))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{Focusable as _, TestAppContext, VisualTestContext};
    use txn_core::format_date;

    use super::*;
    use crate::fixtures::{account, txn};

    struct Harness<'a> {
        page: Entity<LookaheadPage>,
        events: Rc<RefCell<Vec<PageEvent>>>,
        cx: &'a mut VisualTestContext,
    }

    impl Harness<'_> {
        fn draw(&mut self) {
            self.cx.run_until_parked();
            self.cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            self.cx.run_until_parked();
        }

        /// Focuses the "Days" box, selects its text and types `text` over it.
        fn type_days(&mut self, text: &str) {
            let input = self
                .page
                .read_with(self.cx, |page, _| page.days_input.clone());
            // Focus and blur events are derived from a drawn frame.
            self.draw();
            self.cx
                .update(|window, cx| input.focus_handle(cx).focus(window, cx));
            self.draw();
            self.cx.simulate_keystrokes("ctrl-a backspace");
            self.cx.simulate_input(text);
            self.draw();
        }

        fn press_enter(&mut self) {
            self.cx.simulate_keystrokes("enter");
            self.draw();
        }

        fn days(&mut self) -> u32 {
            self.page.read_with(self.cx, |page, _| page.days())
        }

        fn rows(&mut self) -> Vec<Vec<String>> {
            self.page
                .read_with(self.cx, |page, cx| page.table_text(cx).1)
        }

        fn columns(&mut self) -> Vec<String> {
            self.page
                .read_with(self.cx, |page, cx| page.table_text(cx).0)
        }

        fn input_text(&mut self) -> String {
            let input = self
                .page
                .read_with(self.cx, |page, _| page.days_input.clone());
            input.read_with(self.cx, |input, _| input.value().to_string())
        }
    }

    fn mount(cx: &mut TestAppContext) -> Harness<'_> {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(LookaheadPage::new);
        let checking = account(1, "Checking", true);
        let employer = account(2, "Employer", false);
        let data = Rc::new(Snapshot {
            transactions: vec![txn(1, today(), 10_000, &employer, &checking)],
            accounts: vec![checking, employer],
            ..Snapshot::default()
        });
        page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
        cx.update(|window, _| window.activate_window());
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &PageEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        Harness { page, events, cx }
    }

    #[gpui_kit::test]
    fn starts_fourteen_days_ahead(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        assert_eq!(h.input_text(), "14");
        assert_eq!(h.rows().len(), 15);
    }

    #[gpui_kit::test]
    fn shows_tracked_account_columns_only(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        assert_eq!(h.columns(), ["Date", "Checking"]);
    }

    #[gpui_kit::test]
    fn first_row_is_today(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        assert_eq!(h.rows()[0], [format_date(today()), "$100.00".to_owned()]);
    }

    #[gpui_kit::test]
    fn typing_does_not_apply_until_enter(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        h.type_days("3");
        assert_eq!(h.days(), 14);
        h.press_enter();
        assert_eq!((h.days(), h.rows().len()), (3, 4));
    }

    #[gpui_kit::test]
    fn invalid_days_keep_the_table_and_report(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        h.type_days("0");
        h.press_enter();
        assert_eq!((h.days(), h.rows().len()), (14, 15));
        assert_eq!(
            h.events.borrow().as_slice(),
            [PageEvent::Error(
                "Days must be a whole number from 1 to 365".into()
            )]
        );
    }

    #[gpui_kit::test]
    fn enter_then_blur_reports_once(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        h.type_days("abc");
        h.press_enter();
        h.page.update_in(h.cx, |page, _, cx| page.apply_days(cx));
        assert_eq!(h.events.borrow().len(), 1);
    }

    fn with_limit(h: &mut Harness<'_>, cents: i64) {
        let checking = account(1, "Checking", true);
        let employer = account(2, "Employer", false);
        let data = Rc::new(Snapshot {
            transactions: vec![txn(1, today(), 10_000, &employer, &checking)],
            accounts: vec![checking, employer],
            low_balance_limits: vec![txn_core::LowBalanceLimit {
                account: txn_core::AccountId(1),
                limit: txn_core::Money::from_cents(cents),
            }],
            ..Snapshot::default()
        });
        h.page
            .update_in(h.cx, |page, window, cx| page.set_data(data, window, cx));
    }

    #[gpui_kit::test]
    fn warns_when_a_balance_drops_below_its_limit(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        with_limit(&mut h, 20_000);
        let warnings = h.page.read_with(h.cx, |page, _| page.warnings().to_vec());
        assert_eq!(
            warnings,
            ["Checking is $100.00 today, below its $200.00 limit"]
        );
    }

    #[gpui_kit::test]
    fn no_warnings_above_the_limit(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        with_limit(&mut h, 5_000);
        assert_eq!(h.page.read_with(h.cx, |page, _| page.warnings().len()), 0);
    }

    #[gpui_kit::test]
    fn applying_days_announces_them(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        h.cx.update(|_, cx| {
            cx.subscribe(&h.page, move |_, event: &LookaheadDaysChanged, _| {
                sink.borrow_mut().push(event.0);
            })
            .detach();
        });
        h.type_days("5");
        h.press_enter();
        assert_eq!(seen.borrow().as_slice(), [5]);
    }

    #[gpui_kit::test]
    fn reload_keeps_the_chosen_days(cx: &mut TestAppContext) {
        let mut h = mount(cx);
        h.type_days("2");
        h.press_enter();
        h.page.update_in(h.cx, |page, window, cx| {
            page.set_data(Rc::default(), window, cx);
        });
        assert_eq!(h.days(), 2);
    }
}
