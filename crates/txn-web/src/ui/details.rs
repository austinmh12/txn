//! Details page: income, debit and transfers per category or per tracked
//! account (the Category | Account toggle) for the chosen month, its year to
//! date and all time (with share bars), and month by month across its year.

use txn_core::details::{Details, Section, Totals};
use txn_core::{MONTH_NAMES, Money};
use yew::prelude::*;

use super::PageProps;
use super::month_picker::MonthPicker;
use crate::state::details::{DetailsAction, DetailsState, bar_style, shade_style};

/// The Details page.
#[component]
pub fn DetailsPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let state = use_state(|| DetailsState::new(ctx.today));
    let on_action = {
        let state = state.clone();
        Callback::from(move |action: DetailsAction| {
            let mut next = *state;
            next.apply(action);
            state.set(next);
        })
    };
    let details = state.details(&ctx.data, ctx.today);

    html! {
        <div class="details">
            <div class="details-controls">
                <MonthPicker month={state.month} today={ctx.today}
                    on_action={on_action.reform(DetailsAction::Month)} />
                <div class="segmented" role="group" aria-label="Rows">
                    { for state.view_buttons().into_iter().map(|(label, view, pressed)| html! {
                        <button aria-pressed={pressed.to_string()}
                            onclick={on_action.reform(move |_: MouseEvent| DetailsAction::View(view))}>
                            { label }
                        </button>
                    }) }
                </div>
            </div>
            <section class="panel month-to-date">
                <h2>{ format!("Month to Date · {}", details.month) }</h2>
                <div class="table-scroll"><table class="sheet">
                    { for details.sections().into_iter().map(|section| month_section(&details, section)) }
                </table></div>
            </section>
            <section class="panel">
                <h2>{ format!("Year to Date · {}", details.month.year()) }</h2>
                <div class="year-grid">
                    <div class="table-scroll"><table class="sheet">
                        { for details.sections().into_iter().map(|section| year_section(&details, section)) }
                    </table></div>
                </div>
            </section>
            if details.income.lines.is_empty() && details.debit.lines.is_empty() {
                <p class="empty-chart">{ "No transactions yet." }</p>
            }
        </div>
    }
}

/// A section's rows of the month table: header, rows, total.
fn month_section(details: &Details, section: &Section) -> Html {
    let heading = details.heading(section);
    html! {
        <>
            <tr class="section">
                <th>{ details.first_column_heading(section) }</th>
                <th class="money">{ "Month" }</th>
                <th class="money">{ "YTD" }</th>
                <th class="money">{ "All Time" }</th>
                <th class="bar-cell">{ "Share of month" }</th>
            </tr>
            { for section.lines.iter().map(|line| {
                let share = line.totals.share_of(section.total.month);
                html! {
                    <tr>
                        <td>{ line.name.clone() }</td>
                        { period_cells(&line.totals) }
                        <td class="bar-cell" title={format!("{:.0}% of {heading} this month", share * 100.0)}>
                            <span class="bar" style={bar_style(section, share)}></span>
                        </td>
                    </tr>
                }
            }) }
            <tr class="total">
                <td>{ "Total" }</td>
                { period_cells(&section.total) }
                <td></td>
            </tr>
        </>
    }
}

fn period_cells(totals: &Totals) -> Html {
    html! {
        <>
            { amount(totals.month) }
            { amount(totals.year_to_date) }
            { amount(totals.all_time) }
        </>
    }
}

/// A section's rows of the year grid: header, rows, total.
fn year_section(details: &Details, section: &Section) -> Html {
    html! {
        <>
            <tr class="section">
                <th>{ details.first_column_heading(section) }</th>
                { for MONTH_NAMES.iter().map(|name| html! { <th class="money">{ *name }</th> }) }
                <th class="money">{ "Total" }</th>
            </tr>
            { for section.lines.iter().map(|line| html! {
                <tr>
                    <td>{ line.name.clone() }</td>
                    { for line.totals.by_month.iter().map(|value| {
                        html! {
                            <td class="money" style={shade_style(section, *value)}>{ text(*value) }</td>
                        }
                    }) }
                    <td class="money year-total">{ text(line.totals.year()) }</td>
                </tr>
            }) }
            <tr class="total">
                <td>{ "Total" }</td>
                { for section.total.by_month.iter().map(|value| amount(*value)) }
                <td class="money year-total">{ text(section.total.year()) }</td>
            </tr>
        </>
    }
}

/// A right-aligned amount cell.
fn amount(value: Money) -> Html {
    html! { <td class="money">{ text(value) }</td> }
}

/// An amount, or "-" for zero as in the sheet.
fn text(value: Money) -> String {
    if value == Money::ZERO {
        "-".to_owned()
    } else {
        value.to_string()
    }
}
