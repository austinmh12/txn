//! Details page: income and debit per category (or per tracked account,
//! with the Category | Account toggle) for the chosen month, its year to
//! date and all time (with share bars), and month by month across its year.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonGroup};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px, relative, rgb,
};
use txn_core::details::{Details, DetailsView, Section};
use txn_core::{MONTH_NAMES, Money, Month, Snapshot};

use crate::dates::today;
use crate::grid::Align;
use crate::ui::month_picker::{MonthChanged, MonthPicker};
use crate::ui::row_id;
use crate::ui::style::{SHEET_TEXT, header_cell, panel, sheet_row, text_cell, tint};

const CATEGORY_WIDTH: f32 = 170.;
const MONEY_WIDTH: f32 = 115.;
const YEAR_CATEGORY_WIDTH: f32 = 150.;
const YEAR_MONEY_WIDTH: f32 = 92.;

/// The Details page view.
pub struct DetailsPage {
    data: Rc<Snapshot>,
    month: Month,
    /// Category or Account rows; kept through month changes and syncs.
    view: DetailsView,
    picker: Entity<MonthPicker>,
    _subscriptions: Vec<Subscription>,
}

impl DetailsPage {
    /// Creates the page showing the current month.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| MonthPicker::new(window, cx));
        let subscriptions = vec![cx.subscribe(&picker, |this, _, event: &MonthChanged, cx| {
            this.month = event.0;
            cx.notify();
        })];
        Self {
            data: Rc::default(),
            month: picker.read(cx).month(),
            view: DetailsView::default(),
            picker,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        self.picker
            .update(cx, |picker, cx| picker.set_data(&data, window, cx));
        self.data = data;
        cx.notify();
    }

    /// Shows `month`, updating the picker to match.
    #[cfg(test)]
    pub fn set_month(&mut self, month: Month, window: &mut Window, cx: &mut Context<Self>) {
        self.month = month;
        self.picker
            .update(cx, |picker, cx| picker.show(month, window, cx));
        cx.notify();
    }

    /// Shows rows of `view` (the Category | Account toggle).
    pub fn choose_view(&mut self, view: DetailsView, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }

    /// The totals shown for the selected month and view.
    pub fn details(&self) -> Details {
        self.data.details(self.month, today(), self.view)
    }

    /// The Category | Account toggle.
    fn view_toggle(&self, cx: &mut Context<Self>) -> ButtonGroup {
        ButtonGroup::new("details-view")
            .small()
            .children(DetailsView::ALL.into_iter().map(|view| {
                Button::new(row_id("details-view", view.label()))
                    .label(view.label())
                    .selected(view == self.view)
            }))
            .on_click(cx.listener(|this, clicked: &Vec<usize>, _, cx| {
                if let Some(view) = clicked.first().and_then(|ix| DetailsView::ALL.get(*ix)) {
                    this.choose_view(*view, cx);
                }
            }))
    }
}

/// An amount cell; "-" for zero as in the sheet.
fn amount_cell(amount: Money, width: Option<f32>) -> Div {
    let text = if amount == Money::ZERO {
        "-".to_owned()
    } else {
        amount.to_string()
    };
    text_cell(text, width, Align::Right)
}

/// A section's colour at `alpha` opacity over white (opaque, so the dark
/// sheet text stays readable in dark mode too).
fn section_color(section: &Section, alpha: f32) -> Hsla {
    tint(section.flow.color(), alpha)
}

/// A bar `share` of the cell wide, in the section's colour.
fn share_bar(section: &Section, share: f64) -> Div {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a fraction between 0 and 1"
    )]
    let share = share as f32;
    h_flex().flex_1().min_w(px(80.)).h(px(28.)).px_2().child(
        div()
            .h(px(14.))
            .w(relative(share))
            .when(share > 0.0, |bar| bar.min_w(px(2.)))
            .bg(section_color(section, 1.0)),
    )
}

/// Category | Month | YTD | All Time | share bar, for each section.
fn month_table(details: &Details, cx: &App) -> Div {
    let mut table = v_flex();
    for section in details.sections() {
        table = table.child(
            sheet_row(cx)
                .child(header_cell(
                    details.first_column_heading(section),
                    Some(CATEGORY_WIDTH),
                    Align::Left,
                    cx,
                ))
                .child(header_cell("Month", Some(MONEY_WIDTH), Align::Right, cx))
                .child(header_cell("YTD", Some(MONEY_WIDTH), Align::Right, cx))
                .child(header_cell("All Time", Some(MONEY_WIDTH), Align::Right, cx))
                .child(header_cell("Share of month", None, Align::Left, cx)),
        );
        for line in &section.lines {
            let totals = &line.totals;
            table = table.child(
                sheet_row(cx)
                    .child(text_cell(
                        line.name.clone(),
                        Some(CATEGORY_WIDTH),
                        Align::Left,
                    ))
                    .child(amount_cell(totals.month, Some(MONEY_WIDTH)))
                    .child(amount_cell(totals.year_to_date, Some(MONEY_WIDTH)))
                    .child(amount_cell(totals.all_time, Some(MONEY_WIDTH)))
                    .child(share_bar(section, totals.share_of(section.total.month))),
            );
        }
        let total = &section.total;
        table = table.child(
            sheet_row(cx)
                .font_weight(FontWeight::BOLD)
                .child(text_cell("Total", Some(CATEGORY_WIDTH), Align::Left))
                .child(amount_cell(total.month, Some(MONEY_WIDTH)))
                .child(amount_cell(total.year_to_date, Some(MONEY_WIDTH)))
                .child(amount_cell(total.all_time, Some(MONEY_WIDTH)))
                .child(div().flex_1()),
        );
    }
    table
}

/// Category | January … December | Total, for each section; month cells
/// shaded by size relative to the section's largest month.
fn year_table(details: &Details, cx: &App) -> Div {
    let mut table = v_flex()
        .w_full()
        .min_w(px(YEAR_CATEGORY_WIDTH + 13. * YEAR_MONEY_WIDTH));
    for section in details.sections() {
        table = table.child(
            sheet_row(cx)
                .child(header_cell(
                    details.first_column_heading(section),
                    Some(YEAR_CATEGORY_WIDTH),
                    Align::Left,
                    cx,
                ))
                .children(
                    MONTH_NAMES
                        .iter()
                        .map(|name| header_cell(*name, Some(YEAR_MONEY_WIDTH), Align::Right, cx)),
                )
                .child(header_cell("Total", None, Align::Right, cx)),
        );
        for line in &section.lines {
            table = table.child(
                sheet_row(cx)
                    .child(text_cell(
                        line.name.clone(),
                        Some(YEAR_CATEGORY_WIDTH),
                        Align::Left,
                    ))
                    .children(line.totals.by_month.iter().map(|amount| {
                        let shade = section.intensity(*amount);
                        #[expect(
                            clippy::cast_possible_truncation,
                            reason = "a fraction between 0 and 1"
                        )]
                        let alpha = 0.12 + 0.68 * shade as f32;
                        amount_cell(*amount, Some(YEAR_MONEY_WIDTH)).when(
                            amount.is_positive(),
                            |cell| {
                                cell.bg(section_color(section, alpha))
                                    .text_color(rgb(SHEET_TEXT))
                            },
                        )
                    }))
                    .child(amount_cell(line.totals.year(), None).font_weight(FontWeight::BOLD)),
            );
        }
        let total = &section.total;
        table = table.child(
            sheet_row(cx)
                .font_weight(FontWeight::BOLD)
                .child(text_cell("Total", Some(YEAR_CATEGORY_WIDTH), Align::Left))
                .children(
                    total
                        .by_month
                        .iter()
                        .map(|amount| amount_cell(*amount, Some(YEAR_MONEY_WIDTH))),
                )
                .child(amount_cell(total.year(), None)),
        );
    }
    table
}

impl Render for DetailsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let details = self.details();
        div()
            .id("details-page")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .gap_3()
                    .p_3()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .flex_wrap()
                            .child(self.picker.clone())
                            .child(
                                div()
                                    .debug_selector(|| "details-view-toggle".into())
                                    .child(self.view_toggle(cx)),
                            ),
                    )
                    .child(
                        panel(format!("Month to Date · {}", details.month), cx)
                            .max_w(px(CATEGORY_WIDTH + 3. * MONEY_WIDTH + 320.))
                            .child(month_table(&details, cx)),
                    )
                    .child(
                        panel(format!("Year to Date · {}", details.month.year()), cx).child(
                            div()
                                .id("year-grid")
                                .w_full()
                                .overflow_x_scrollbar()
                                .child(year_table(&details, cx)),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, VisualTestContext};
    use txn_core::details::Flow;

    use super::*;
    use crate::fixtures::{account, date, txn};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<DetailsPage>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(DetailsPage::new);
        let checking = account(1, "Checking", true);
        let employer = account(2, "Employer", false);
        let shop = account(3, "Shop", false);
        let savings = account(4, "Savings", true);
        let data = Rc::new(Snapshot {
            transactions: vec![
                txn(1, date(2020, 3, 5), 10_000, &employer, &checking),
                txn(2, date(2020, 4, 9), 2_500, &checking, &shop),
                txn(3, date(2020, 4, 20), 3_000, &checking, &savings),
            ],
            accounts: vec![checking, employer, shop, savings],
            ..Snapshot::default()
        });
        page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
        (page, cx)
    }

    #[gpui_kit::test]
    fn starts_on_this_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let shown = page.read_with(cx, |page, _| page.details().month);
        assert_eq!(shown, Month::containing(today()));
    }

    #[gpui_kit::test]
    fn splits_income_debit_and_transfers_for_the_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_month(month(2020, 4), window, cx);
        });
        let totals = page.read_with(cx, |page, _| {
            let details = page.details();
            (
                details.income.total.month.cents(),
                details.income.total.year_to_date.cents(),
                details.debit.total.month.cents(),
                details.transfers.total.month.cents(),
            )
        });
        assert_eq!(totals, (0, 10_000, 2_500, 3_000));
    }

    #[gpui_kit::test]
    fn picking_a_month_in_the_picker_shows_it(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let picker = page.read_with(cx, |page, _| page.picker.clone());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2020, 3), window, cx);
        });
        cx.run_until_parked();
        let income = page.read_with(cx, |page, _| page.details().income.total.month.cents());
        assert_eq!(income, 10_000);
    }

    #[gpui_kit::test]
    fn sections_are_income_debit_then_transfers(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let flows = page.read_with(cx, |page, _| page.details().sections().map(|s| s.flow));
        assert_eq!(flows, [Flow::Income, Flow::Debit, Flow::Transfer]);
    }

    fn debit_rows(page: &Entity<DetailsPage>, cx: &mut VisualTestContext) -> Vec<String> {
        page.read_with(cx, |page, _| {
            let details = page.details();
            details
                .debit
                .lines
                .iter()
                .map(|line| line.name.clone())
                .collect()
        })
    }

    #[gpui_kit::test]
    fn starts_on_the_category_view(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let view = page.read_with(cx, |page, _| page.details().view);
        assert_eq!(view, DetailsView::Category);
    }

    #[gpui_kit::test]
    fn account_toggle_switches_rows_to_accounts(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_month(month(2020, 4), window, cx);
            page.choose_view(DetailsView::Account, cx);
        });
        assert_eq!(debit_rows(&page, cx), ["Checking"]);
    }

    #[gpui_kit::test]
    fn clicking_account_in_the_toggle_shows_accounts(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        cx.run_until_parked();
        let toggle = cx.debug_bounds("details-view-toggle").unwrap();
        let account_button =
            gpui_kit::point(toggle.right() - toggle.size.width / 4., toggle.center().y);
        cx.simulate_click(account_button, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        let view = page.read_with(cx, |page, _| page.details().view);
        assert_eq!(view, DetailsView::Account);
    }

    #[gpui_kit::test]
    fn category_toggle_switches_rows_back(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.set_month(month(2020, 4), window, cx);
            page.choose_view(DetailsView::Account, cx);
            page.choose_view(DetailsView::Category, cx);
        });
        assert_eq!(debit_rows(&page, cx), [txn_core::OTHER_CATEGORY]);
    }

    #[gpui_kit::test]
    fn changing_month_keeps_the_view(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.choose_view(DetailsView::Account, cx));
        let picker = page.read_with(cx, |page, _| page.picker.clone());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2020, 3), window, cx);
        });
        cx.run_until_parked();
        let view = page.read_with(cx, |page, _| page.details().view);
        assert_eq!(view, DetailsView::Account);
    }

    #[gpui_kit::test]
    fn sync_keeps_the_view(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.choose_view(DetailsView::Account, cx));
        let fresh = page.read_with(cx, |page, _| (*page.data).clone());
        page.update_in(cx, |page, window, cx| {
            page.set_data(Rc::new(fresh), window, cx);
        });
        cx.run_until_parked();
        let view = page.read_with(cx, |page, _| page.details().view);
        assert_eq!(view, DetailsView::Account);
    }

    #[gpui_kit::test]
    fn account_view_names_the_first_column_and_transfers_out(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        page.update_in(cx, |page, _, cx| page.choose_view(DetailsView::Account, cx));
        let headings = page.read_with(cx, |page, _| {
            let details = page.details();
            details
                .sections()
                .map(|section| details.first_column_heading(section))
        });
        assert_eq!(
            headings,
            [
                "Income · Account",
                "Debit · Account",
                "Transfers out · Account"
            ]
        );
    }

    #[gpui_kit::test]
    fn sync_keeps_the_picked_month(cx: &mut TestAppContext) {
        let (page, cx) = mount(cx);
        let picker = page.read_with(cx, |page, _| page.picker.clone());
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2020, 3), window, cx);
        });
        cx.run_until_parked();
        let fresh = page.read_with(cx, |page, _| (*page.data).clone());
        page.update_in(cx, |page, window, cx| {
            page.set_data(Rc::new(fresh), window, cx);
        });
        cx.run_until_parked();
        let state = (
            page.read_with(cx, |page, _| page.details().month),
            picker.read_with(cx, |picker, _| picker.month()),
        );
        assert_eq!(state, (month(2020, 3), month(2020, 3)));
    }
}
