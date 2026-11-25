//! Summary page: month picker and each tracked account's start and end
//! balance for that month.

use txn_core::Movement;
use yew::prelude::*;

use super::{PageProps, input_value};
use crate::state::format::change_class;
use crate::state::summary::{SummaryAction, SummaryState};

/// The Summary page.
#[component]
pub fn SummaryPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let state = use_state(|| SummaryState::new(ctx.today));
    let send = {
        let state = state.clone();
        Callback::from(move |action: SummaryAction| {
            let mut next = *state;
            next.apply(action);
            state.set(next);
        })
    };
    let click = |action: SummaryAction| send.reform(move |_: MouseEvent| action.clone());

    let summary = ctx.data.month_summary(state.month);
    html! {
        <div class="summary">
            <div class="month-picker">
                <button title="Previous month" onclick={click(SummaryAction::Previous)}>{ "◀" }</button>
                <input type="month" aria-label="Month" placeholder="YYYY-MM"
                    value={state.month.input_value()}
                    onchange={send.reform(|event: Event| SummaryAction::Pick(input_value(&event)))} />
                <button title="Next month" onclick={click(SummaryAction::Next)}>{ "▶" }</button>
                <button onclick={click(SummaryAction::ThisMonth(ctx.today))}>{ "This month" }</button>
            </div>
            <section class="panel">
                <h2>{ format!("Accounts · {}", summary.month) }</h2>
                <table class="sheet">
                    <tr><th>{ "Account" }</th><th class="money">{ "Start" }</th><th class="money">{ "End" }</th></tr>
                    <tr class="total">{ movement_cells("Total", summary.total) }</tr>
                    { for summary.lines.iter().map(|line| html! {
                        <tr>{ movement_cells(&line.account.name, line.movement) }</tr>
                    }) }
                    if summary.lines.is_empty() {
                        <tr><td colspan="3" class="empty">{ "No tracked accounts" }</td></tr>
                    }
                </table>
            </section>
        </div>
    }
}

/// Name | Start | End cells, the end coloured by how the balance moved.
fn movement_cells(name: &str, movement: Movement) -> Html {
    html! {
        <>
            <td>{ name.to_owned() }</td>
            <td class="money">{ movement.start.to_string() }</td>
            <td class={classes!("money", change_class(movement.tone()))}>{ movement.end.to_string() }</td>
        </>
    }
}
