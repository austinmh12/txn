//! Lookahead page: each tracked account's end-of-day balance for today and
//! the next few days.

use txn_core::empty;
use txn_core::format_date;
use txn_core::lookahead::MAX_DAYS;
use yew::prelude::*;

use super::widgets::{empty_row, money_cell};
use super::{PageProps, input_value};
use crate::state::lookahead::LookaheadState;

/// The Lookahead page.
#[component]
pub fn LookaheadPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let state = use_state(LookaheadState::default);
    let on_days = {
        let state = state.clone();
        Callback::from(move |event: InputEvent| {
            let mut next = (*state).clone();
            next.set_text(input_value(&event));
            state.set(next);
        })
    };

    let table = state.table(&ctx.data, ctx.today);
    let error = state.error_text();
    let columns = table.accounts.len() + 1;
    html! {
        <section class="panel scroll lookahead">
            <h2>{ "Lookahead" }</h2>
            <div class="list-tools">
                <label class="days">
                    { "Days " }
                    <input type="number" min="1" max={MAX_DAYS.to_string()} step="1"
                        class={classes!(error.is_some().then_some("invalid"))}
                        aria-invalid={error.is_some().to_string()}
                        value={state.text.clone()} oninput={on_days} />
                </label>
            </div>
            if let Some(error) = error {
                <p class="note error">{ error }</p>
            }
            <table class="sheet grid">
                <thead>
                    <tr>
                        <th>{ "Date" }</th>
                        { for table.accounts.iter().map(|a| html! { <th>{ a.name.clone() }</th> }) }
                    </tr>
                </thead>
                <tbody>
                    { for table.rows.iter().map(|row| html! {
                        <tr class={classes!((row.date == ctx.today).then_some("today"))}>
                            <td>{ format_date(row.date) }</td>
                            { for row.balances.iter().map(|b| money_cell(*b)) }
                        </tr>
                    }) }
                    if table.accounts.is_empty() {
                        { empty_row(ctx, columns, empty::tracked_accounts(&ctx.data)) }
                    }
                </tbody>
            </table>
        </section>
    }
}
