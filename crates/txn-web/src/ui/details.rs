//! Details page: income and debit per category for the chosen month, its
//! year to date and all time (with share bars), and month by month across
//! its year.

use txn_core::details::{Section, Totals};
use txn_core::{MONTH_NAMES, Money, Month};
use yew::prelude::*;

use super::PageProps;
use super::month_picker::MonthPicker;
use crate::state::details::{bar_style, shade_style};
use crate::state::month::MonthAction;

/// The Details page.
#[component]
pub fn DetailsPage(props: &PageProps) -> Html {
    let ctx = &props.ctx;
    let month = use_state(|| Month::containing(ctx.today));
    let on_action = {
        let month = month.clone();
        Callback::from(move |action: MonthAction| month.set(action.apply(*month)))
    };
    let details = ctx.data.details(*month, ctx.today);

    html! {
        <div class="details">
            <MonthPicker month={*month} today={ctx.today} {on_action} />
            <section class="panel month-to-date">
                <h2>{ format!("Month to Date · {}", details.month) }</h2>
                <table class="sheet">
                    { for details.sections().into_iter().map(month_section) }
                </table>
            </section>
            <section class="panel">
                <h2>{ format!("Year to Date · {}", details.month.year()) }</h2>
                <div class="year-grid">
                    <table class="sheet">
                        { for details.sections().into_iter().map(year_section) }
                    </table>
                </div>
            </section>
            if details.income.lines.is_empty() && details.debit.lines.is_empty() {
                <p class="empty-chart">{ "No transactions yet." }</p>
            }
        </div>
    }
}

/// A section's rows of the month table: header, categories, total.
fn month_section(section: &Section) -> Html {
    html! {
        <>
            <tr class="section">
                <th>{ section.flow.label() }</th>
                <th class="money">{ "Month" }</th>
                <th class="money">{ "YTD" }</th>
                <th class="money">{ "All Time" }</th>
                <th class="bar-cell">{ "Share of month" }</th>
            </tr>
            { for section.lines.iter().map(|line| {
                let share = line.totals.share_of(section.total.month);
                html! {
                    <tr>
                        <td>{ line.category.name.clone() }</td>
                        { period_cells(&line.totals) }
                        <td class="bar-cell" title={format!("{:.0}% of {} this month", share * 100.0, section.flow.label())}>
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

/// A section's rows of the year grid: header, categories, total.
fn year_section(section: &Section) -> Html {
    html! {
        <>
            <tr class="section">
                <th>{ section.flow.label() }</th>
                { for MONTH_NAMES.iter().map(|name| html! { <th class="money">{ *name }</th> }) }
                <th class="money">{ "Total" }</th>
            </tr>
            { for section.lines.iter().map(|line| html! {
                <tr>
                    <td>{ line.category.name.clone() }</td>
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
