//! Lookahead page: each tracked account's end-of-day balance for today and
//! the next few days.

use txn_core::lookahead::MAX_DAYS;
use txn_core::{Money, empty, format_date, messages};
use yew::prelude::*;

use super::widgets::empty_row;
use super::{Ctx, input_value};
use crate::state::format::money_class;
use crate::state::lookahead::LookaheadState;
use crate::state::low_balance::{cell_class, table_warning_lines};

/// Props of the Lookahead page.
#[derive(Properties, Clone, PartialEq)]
pub struct LookaheadProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// The page state, kept by the app shell so Summary warns for the same
    /// window.
    pub state: UseStateHandle<LookaheadState>,
}

/// The Lookahead page.
#[component]
pub fn LookaheadPage(props: &LookaheadProps) -> Html {
    let ctx = &props.ctx;
    let state = props.state.clone();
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
    let warnings = table_warning_lines(&table, &ctx.data, ctx.today);
    let cell = |row: usize, column: usize, amount: Money| {
        html! {
            <td class={classes!("money", money_class(amount), cell_class(&table, row, column, &ctx.data))}>
                { amount.to_string() }
            </td>
        }
    };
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
            { low_balance_list(&warnings) }
            <table class="sheet grid">
                <thead>
                    <tr>
                        <th>{ "Date" }</th>
                        { for table.accounts.iter().map(|a| html! { <th>{ a.name.clone() }</th> }) }
                    </tr>
                </thead>
                <tbody>
                    { for table.rows.iter().enumerate().map(|(r, row)| html! {
                        <tr class={classes!((row.date == ctx.today).then_some("today"))}>
                            <td>{ format_date(row.date) }</td>
                            { for row.balances.iter().enumerate().map(|(c, b)| cell(r, c, *b)) }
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

/// The "Low balance" list (Lookahead and Summary); nothing when empty.
pub fn low_balance_list(lines: &[String]) -> Html {
    if lines.is_empty() {
        return Html::default();
    }
    html! {
        <div class="low-balance" role="alert">
            <h3>{ messages::LOW_BALANCE_TITLE }</h3>
            <ul>
                { for lines.iter().map(|line| html! { <li class="text-bad">{ line.clone() }</li> }) }
            </ul>
        </div>
    }
}
