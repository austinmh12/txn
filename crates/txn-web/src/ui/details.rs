//! Details page: income, debit and transfers per category or per tracked
//! account (the Category | Account toggle) for the chosen month, its year to
//! date and all time (with a tiered pie per section), and month by month
//! across its year.

use txn_core::details::{Details, Line, RING_KEY, Section, Totals};
use txn_core::{MONTH_NAMES, Money};
use yew::prelude::*;

use super::PageProps;
use super::input_checked;
use super::month_picker::MonthPicker;
use crate::state::details::{DetailsAction, DetailsState, shade_style};
use crate::state::format::series_color;
use crate::state::pie;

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
                <label class="show-all">
                    <input type="checkbox" checked={state.show_all()}
                        onchange={on_action.reform(|event: Event| DetailsAction::ShowAll(input_checked(&event)))} />
                    { state.scope_label() }
                </label>
            </div>
            <section class="panel month-to-date">
                <h2>{ format!("Month to Date · {}", details.month) }</h2>
                { for details.sections().into_iter().map(|section| {
                    let rows = state.rows(&details, section, &ctx.data);
                    html! {
                        <div class="month-block">
                            <div class="table-scroll"><table class="sheet">
                                { month_section(&details, section, &rows) }
                            </table></div>
                            { pie_view(&details, section) }
                        </div>
                    }
                }) }
            </section>
            <section class="panel">
                <h2>{ format!("Year to Date · {}", details.month.year()) }</h2>
                <div class="year-grid">
                    <div class="table-scroll"><table class="sheet">
                        { for details.sections().into_iter().map(|section| {
                            year_section(&details, section, &state.rows(&details, section, &ctx.data))
                        }) }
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
fn month_section(details: &Details, section: &Section, rows: &[Line]) -> Html {
    html! {
        <>
            <tr class="section">
                <th>{ details.first_column_heading(section) }</th>
                <th class="money">{ "Month" }</th>
                <th class="money">{ "YTD" }</th>
                <th class="money">{ "All Time" }</th>
            </tr>
            { for rows.iter().map(|line| html! {
                <tr>
                    <td>{ line.name.clone() }</td>
                    { period_cells(&line.totals) }
                </tr>
            }) }
            <tr class="total">
                <td>{ "Total" }</td>
                { period_cells(&section.total) }
            </tr>
        </>
    }
}

/// The section's tiered pie with its legend; nothing when no money moved.
fn pie_view(details: &Details, section: &Section) -> Html {
    let pie = section.pie();
    if pie.is_empty() {
        return html! {};
    }
    let label = pie::aria_label(details.heading(section), details.view.label());
    let rings = pie.rings.iter().flat_map(|ring| {
        let radii = ring.period.radii();
        ring.slices.iter().map(move |slice| {
            html! {
                <path d={pie::slice_path(slice.start, slice.end, radii)} fill-rule="evenodd"
                    fill={series_color(slice.slot)}>
                    <title>{ pie::slice_title(ring.period, slice) }</title>
                </path>
            }
        })
    });
    let size = pie::SIZE;
    html! {
        <figure class="pie">
            <svg viewBox={format!("0 0 {size} {size}")} role="img" aria-label={label}>
                { for rings }
            </svg>
            <ul class="pie-legend">
                { for pie.legend().into_iter().map(|entry| html! {
                    <li>
                        <span class="swatch" style={format!("background: {}", series_color(entry.slot))}></span>
                        <span class="pie-name">{ entry.name.clone() }</span>
                        <span class="pie-shares">{ entry.shares_text() }</span>
                    </li>
                }) }
            </ul>
            <figcaption>{ RING_KEY }</figcaption>
        </figure>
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
fn year_section(details: &Details, section: &Section, rows: &[Line]) -> Html {
    html! {
        <>
            <tr class="section">
                <th>{ details.first_column_heading(section) }</th>
                { for MONTH_NAMES.iter().map(|name| html! { <th class="money">{ *name }</th> }) }
                <th class="money">{ "Total" }</th>
            </tr>
            { for rows.iter().map(|line| html! {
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
