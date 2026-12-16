//! Details part of the Summary page: income, debit and transfers per category or per tracked
//! account (the Category | Account toggle) for the chosen month, its year to
//! date and all time (with a tiered pie per section), and month by month
//! across its year.

use txn_core::budgets::{BudgetProgress, LineBudget};
use txn_core::details::{Compare, Details, Flow, Line, Pie, RING_KEY, Section, Totals};
use txn_core::{Budget, MONTH_NAMES, Money, Month, messages};
use yew::prelude::*;

use super::Ctx;
use super::input_checked;
use crate::state::details::{DetailsAction, DetailsState, shade_style};
use crate::state::format::{role_class, slice_color};
use crate::state::pie;

/// Props of the Details part.
#[derive(Properties, Clone, PartialEq)]
pub struct DetailsProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// How many categories or accounts each pie shows (the user's setting).
    pub pie_slices: u32,
    /// The month shown (the Summary page's one month picker).
    pub month: Month,
    /// The toggle and scope, held by the Summary page so a sync keeps them.
    pub state: DetailsState,
    /// Receives the toggle and checkbox actions.
    pub on_action: Callback<DetailsAction>,
}

/// The Details part of the Summary page, for the page's month.
#[component]
pub fn DetailsSection(props: &DetailsProps) -> Html {
    let limit = usize::try_from(props.pie_slices).unwrap_or(usize::MAX);
    let ctx = &props.ctx;
    let state = props.state;
    let on_action = &props.on_action;
    let details = state.details(&ctx.data, ctx.today, props.month);

    html! {
        <div class="details">
            <div class="details-controls">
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
                                { month_section(&details, section, &rows, &ctx.data.budgets) }
                            </table></div>
                            { pie_view(&details, section, limit) }
                        </div>
                    }
                }) }
            </section>
            <section class="panel">
                <h2>{ format!("Year to Date · {}", details.month.year()) }</h2>
                <div class="year-grid">
                    <div class="table-scroll"><table class="sheet">
                        { for details.sections().into_iter().map(|section| {
                            year_section(
                                &details,
                                section,
                                &state.rows(&details, section, &ctx.data),
                                &ctx.data.budgets,
                            )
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

/// A section's rows of the month table: header, rows, total. After Month come
/// the two comparison columns; a Debit section with budgets also gets Budget,
/// Left, YTD Budget and YTD Left at the end.
fn month_section(details: &Details, section: &Section, rows: &[Line], budgets: &[Budget]) -> Html {
    let show = details.shows_budgets(section, budgets);
    let budget_headings = show.then(|| {
        html! {
            <>
                <th class="money">{ messages::BUDGET_COLUMN }</th>
                <th class="money">{ messages::LEFT_COLUMN }</th>
                <th class="money">{ messages::YTD_BUDGET_COLUMN }</th>
                <th class="money">{ messages::YTD_LEFT_COLUMN }</th>
            </>
        }
    });
    let cells = |totals: &Totals, budget: Option<LineBudget>| {
        html! {
            <>
                { amount(totals.month) }
                { for Compare::ALL.map(|compare| compare_cell(compare, section.flow, totals)) }
                { amount(totals.year_to_date) }
                { amount(totals.all_time) }
                { for show.then(|| budget_cells(budget.and_then(|b| b.month))) }
                { for show.then(|| budget_cells(budget.and_then(|b| b.year_to_date))) }
            </>
        }
    };
    html! {
        <>
            <tr class="section">
                <th>{ details.first_column_heading(section) }</th>
                <th class="money">{ "Month" }</th>
                { for Compare::ALL.map(|compare| html! {
                    <th class="money">{ compare.heading(details.month) }</th>
                }) }
                <th class="money">{ "YTD" }</th>
                <th class="money">{ "All Time" }</th>
                { for budget_headings }
            </tr>
            { for rows.iter().map(|line| html! {
                <tr>
                    <td>{ line.name.clone() }</td>
                    { cells(&line.totals, details.line_budget(section, line, budgets)) }
                </tr>
            }) }
            <tr class="total">
                <td>{ "Total" }</td>
                { cells(&section.total, details.total_budget(section, budgets)) }
            </tr>
        </>
    }
}

/// A change cell: the signed difference to the compared month, coloured like
/// a budget's Left (more spending is bad, less income is bad).
fn compare_cell(compare: Compare, flow: Flow, totals: &Totals) -> Html {
    html! {
        <td class={classes!("money", role_class(compare.role(flow, totals)))}>
            { compare.text(totals) }
        </td>
    }
}

/// Budget and Left cells: blank without a budget; Left coloured by whether
/// the spending is within it.
fn budget_cells(progress: Option<BudgetProgress>) -> Html {
    let Some(p) = progress else {
        return html! { <><td></td><td></td></> };
    };
    html! {
        <>
            <td class="money">{ p.budget.to_string() }</td>
            <td class={classes!("money", role_class(p.role()))}>{ p.left.to_string() }</td>
        </>
    }
}

/// The section's tiered pie with its legend; nothing when no money moved.
fn pie_view(details: &Details, section: &Section, limit: usize) -> Html {
    let pie = section.pie(limit);
    if pie.is_empty() {
        return html! {};
    }
    let label = pie::aria_label(details.heading(section), details.view.label());
    html! { <PieFigure {pie} {label} /> }
}

/// Props of [`PieFigure`].
#[derive(Properties, PartialEq)]
struct PieFigureProps {
    pie: Pie,
    label: AttrValue,
}

/// The slice under the pointer: its tooltip text and where to show it, in
/// CSS pixels from the chart's top-left corner.
#[derive(Clone, PartialEq)]
struct Hover {
    text: String,
    left: f64,
    top: f64,
}

/// A tiered pie, its legend and ring key. Moving the pointer over a slice
/// (or tapping it on a touch screen) shows the slice's `Slice::tooltip`;
/// tapping a gap or outside the rings hides it.
#[component]
fn PieFigure(props: &PieFigureProps) -> Html {
    let hover = use_state(|| None::<Hover>);
    // yew delegates events to the app root, so the event's current target is
    // not the svg: measure the svg through its own reference.
    let svg_ref = use_node_ref();
    let track = {
        let (hover, pie, svg_ref) = (hover.clone(), props.pie.clone(), svg_ref.clone());
        Callback::from(move |event: PointerEvent| {
            let Some(svg) = svg_ref.cast::<web_sys::Element>() else {
                return;
            };
            let rect = svg.get_bounding_client_rect();
            let left = f64::from(event.client_x()) - rect.left();
            let top = f64::from(event.client_y()) - rect.top();
            let (x, y) = pie::pie_point(left, top, rect.width(), rect.height());
            let next = pie.slice_at(x, y).map(|(period, slice)| Hover {
                text: slice.tooltip(period),
                left,
                top,
            });
            if *hover != next {
                hover.set(next);
            }
        })
    };
    // A finger lifting off also "leaves" the svg; keep the tapped slice's
    // tooltip until the next tap.
    let onpointerleave = {
        let hover = hover.clone();
        Callback::from(move |event: PointerEvent| {
            if event.pointer_type() != "touch" {
                hover.set(None);
            }
        })
    };
    let rings = props.pie.rings.iter().flat_map(|ring| {
        let radii = ring.period.radii();
        ring.slices.iter().map(move |slice| {
            html! {
                <path d={pie::slice_path(slice.start, slice.end, radii)} fill-rule="evenodd"
                    fill={slice_color(slice.slot, slice.rest)} />
            }
        })
    });
    let size = pie::SIZE;
    html! {
        <figure class="pie">
            <div class="pie-chart">
                <svg ref={svg_ref} viewBox={format!("0 0 {size} {size}")} role="img"
                    aria-label={props.label.clone()} onpointermove={track.clone()} onpointerdown={track} {onpointerleave}>
                    { for rings }
                </svg>
                if let Some(hover) = &*hover {
                    <div class="pie-tooltip" role="tooltip"
                        style={format!("left: {:.0}px; top: {:.0}px", hover.left, hover.top)}>
                        { hover.text.clone() }
                    </div>
                }
            </div>
            <ul class="pie-legend">
                { for props.pie.legend().into_iter().map(|entry| html! {
                    <li>
                        <span class="swatch" style={format!("background: {}", slice_color(entry.slot, entry.rest))}></span>
                        <span class="pie-name">{ entry.name.clone() }</span>
                        <span class="pie-shares">{ entry.shares_text() }</span>
                    </li>
                }) }
            </ul>
            <figcaption>{ RING_KEY }</figcaption>
        </figure>
    }
}

/// A section's rows of the year grid: header, rows, total. A month with a
/// budget is coloured by whether spending was within it, instead of shaded.
fn year_section(details: &Details, section: &Section, rows: &[Line], budgets: &[Budget]) -> Html {
    let cell = |value: Money, progress: Option<BudgetProgress>| match progress {
        Some(p) => html! {
            <td class={classes!("money", role_class(p.role()))}>{ text(value) }</td>
        },
        None => html! {
            <td class="money" style={shade_style(section, value)}>{ text(value) }</td>
        },
    };
    let total = details.total_budget(section, budgets);
    html! {
        <>
            <tr class="section">
                <th>{ details.first_column_heading(section) }</th>
                { for MONTH_NAMES.iter().map(|name| html! { <th class="money">{ *name }</th> }) }
                <th class="money">{ "Total" }</th>
            </tr>
            { for rows.iter().map(|line| {
                let budget = details.line_budget(section, line, budgets);
                html! {
                    <tr>
                        <td>{ line.name.clone() }</td>
                        { for line.totals.by_month.iter().enumerate().map(|(i, value)| {
                            cell(*value, budget.and_then(|b| b.by_month[i]))
                        }) }
                        <td class="money year-total">{ text(line.totals.year()) }</td>
                    </tr>
                }
            }) }
            <tr class="total">
                <td>{ "Total" }</td>
                { for section.total.by_month.iter().enumerate().map(|(i, value)| {
                    match total.and_then(|b| b.by_month[i]) {
                        Some(p) => cell(*value, Some(p)),
                        None => amount(*value),
                    }
                }) }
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
