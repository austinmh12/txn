//! The ◀ / month input / ▶ / "This month" picker shared by the Summary and
//! Details pages.

use chrono::NaiveDate;
use txn_core::Month;
use yew::prelude::*;

use super::input_value;
use crate::state::month::MonthAction;

/// Props of [`MonthPicker`].
#[derive(Properties, Clone, PartialEq)]
pub struct MonthPickerProps {
    /// The month shown.
    pub month: Month,
    /// The browser's current date, for "This month".
    pub today: NaiveDate,
    /// Receives each user action.
    pub on_action: Callback<MonthAction>,
}

/// A month picker.
#[component]
pub fn MonthPicker(props: &MonthPickerProps) -> Html {
    let click = |action: MonthAction| props.on_action.reform(move |_: MouseEvent| action.clone());
    html! {
        <div class="month-picker">
            <button title="Previous month" onclick={click(MonthAction::Previous)}>{ "◀" }</button>
            <input type="month" aria-label="Month" placeholder="YYYY-MM"
                value={props.month.input_value()}
                onchange={props.on_action.reform(|event: Event| MonthAction::Pick(input_value(&event)))} />
            <button title="Next month" onclick={click(MonthAction::Next)}>{ "▶" }</button>
            <button onclick={click(MonthAction::ThisMonth(props.today))}>{ "This month" }</button>
        </div>
    }
}
