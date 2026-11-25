//! The ◀ / Month / Year / ▶ / "This month" picker shared by the Summary and
//! Details pages.

use std::ops::RangeInclusive;

use gpui_kit::component::button::Button;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, px,
};
use txn_core::{Month, Snapshot, picker_years};

use crate::dates::today;
use crate::ui::choice::{Choice, month_choices, year_choices};

type MonthSelect = SelectState<Vec<Choice<u32>>>;
type YearSelect = SelectState<Vec<Choice<i32>>>;

/// Emitted when the user picks a different month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonthChanged(pub Month);

/// A month and year picker.
pub struct MonthPicker {
    month: Month,
    /// Years with data plus today's; the dropdown also includes `month`'s.
    data_years: RangeInclusive<i32>,
    month_select: Entity<MonthSelect>,
    year_select: Entity<YearSelect>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<MonthChanged> for MonthPicker {}

impl MonthPicker {
    /// A picker showing the current month.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let month_select = cx.new(|cx| SelectState::new(month_choices(), None, window, cx));
        let year_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(
                &month_select,
                window,
                |this, _, event: &SelectEvent<Vec<Choice<u32>>>, window, cx| {
                    let SelectEvent::Confirm(Some(number)) = event else {
                        return;
                    };
                    if let Some(month) = Month::new(this.month.year(), *number) {
                        this.choose(month, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &year_select,
                window,
                |this, _, event: &SelectEvent<Vec<Choice<i32>>>, window, cx| {
                    let SelectEvent::Confirm(Some(year)) = event else {
                        return;
                    };
                    if let Some(month) = Month::new(*year, this.month.number()) {
                        this.choose(month, window, cx);
                    }
                },
            ),
        ];
        let month = Month::containing(today());
        let mut this = Self {
            month,
            data_years: month.year()..=month.year(),
            month_select,
            year_select,
            _subscriptions: subscriptions,
        };
        this.sync(window, cx);
        this
    }

    /// The month shown.
    pub fn month(&self) -> Month {
        self.month
    }

    /// Offers the years `data` has transactions in.
    pub fn set_data(&mut self, data: &Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        self.data_years = picker_years(&data.transactions, today());
        self.sync(window, cx);
    }

    /// Shows `month` without emitting [`MonthChanged`].
    pub fn show(&mut self, month: Month, window: &mut Window, cx: &mut Context<Self>) {
        self.month = month;
        self.sync(window, cx);
        cx.notify();
    }

    /// Shows `month` and tells subscribers, as a user's pick does.
    pub fn choose(&mut self, month: Month, window: &mut Window, cx: &mut Context<Self>) {
        self.show(month, window, cx);
        cx.emit(MonthChanged(month));
    }

    /// Years offered in the year dropdown.
    pub fn years(&self) -> RangeInclusive<i32> {
        let year = self.month.year();
        (*self.data_years.start()).min(year)..=(*self.data_years.end()).max(year)
    }

    /// Selects the shown month in both dropdowns.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (number, year) = (self.month.number(), self.month.year());
        let years = year_choices(self.years());
        self.year_select.update(cx, |select, cx| {
            select.set_items(years, window, cx);
            select.set_selected_value(&year, window, cx);
        });
        self.month_select.update(cx, |select, cx| {
            select.set_selected_value(&number, window, cx);
        });
    }
}

impl Render for MonthPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .items_center()
            .child(
                Button::new("previous-month")
                    .label("◀")
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose(this.month.previous(), window, cx);
                    })),
            )
            .child(Select::new(&self.month_select).w(px(140.)).small())
            .child(Select::new(&self.year_select).w(px(100.)).small())
            .child(
                Button::new("next-month")
                    .label("▶")
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose(this.month.next(), window, cx);
                    })),
            )
            .child(
                Button::new("this-month")
                    .label("This month")
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose(Month::containing(today()), window, cx);
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::fixtures::{account, date, txn};

    fn month(year: i32, number: u32) -> Month {
        Month::new(year, number).unwrap()
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<MonthPicker>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (picker, cx) = cx.add_window_view(MonthPicker::new);
        let (a, b) = (account(1, "A", true), account(2, "B", false));
        let data = Snapshot {
            transactions: vec![txn(1, date(2020, 3, 5), 100, &b, &a)],
            ..Snapshot::default()
        };
        picker.update_in(cx, |picker, window, cx| picker.set_data(&data, window, cx));
        (picker, cx)
    }

    #[gpui_kit::test]
    fn starts_on_this_month(cx: &mut TestAppContext) {
        let (picker, cx) = mount(cx);
        let shown = picker.read_with(cx, |picker, _| picker.month());
        assert_eq!(shown, Month::containing(today()));
    }

    #[gpui_kit::test]
    fn year_dropdown_spans_data_through_this_year(cx: &mut TestAppContext) {
        let (picker, cx) = mount(cx);
        let years = picker.read_with(cx, |picker, _| picker.years());
        assert_eq!(years, 2020..=Month::containing(today()).year());
    }

    #[gpui_kit::test]
    fn dropdowns_follow_the_shown_month(cx: &mut TestAppContext) {
        let (picker, cx) = mount(cx);
        picker.update_in(cx, |picker, window, cx| {
            picker.show(month(2020, 4), window, cx);
        });
        let selected = picker.read_with(cx, |picker, cx| {
            (
                picker.month_select.read(cx).selected_value().copied(),
                picker.year_select.read(cx).selected_value().copied(),
            )
        });
        assert_eq!(selected, (Some(4), Some(2020)));
    }

    #[gpui_kit::test]
    fn year_dropdown_grows_to_include_a_far_future_month(cx: &mut TestAppContext) {
        let (picker, cx) = mount(cx);
        picker.update_in(cx, |picker, window, cx| {
            picker.show(month(2099, 1), window, cx);
        });
        let years = picker.read_with(cx, |picker, _| picker.years());
        assert_eq!(*years.end(), 2099);
    }

    #[gpui_kit::test]
    fn choosing_tells_subscribers(cx: &mut TestAppContext) {
        let (picker, cx) = mount(cx);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        cx.update(|_, cx| {
            cx.subscribe(&picker, move |_, event: &MonthChanged, _| {
                sink.borrow_mut().push(*event);
            })
            .detach();
        });
        picker.update_in(cx, |picker, window, cx| {
            picker.choose(month(2021, 6), window, cx);
        });
        cx.run_until_parked();
        assert_eq!(seen.borrow().as_slice(), [MonthChanged(month(2021, 6))]);
    }
}
