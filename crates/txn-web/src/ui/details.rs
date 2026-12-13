//! Details page: income, debit and transfers per category or per tracked
//! account (the Category | Account toggle) for the chosen month, its year to
//! date and all time (with a tiered pie per section), and month by month
//! across its year.

use txn_core::details::{Details, Line, Pie, RING_KEY, Section, Totals};
use txn_core::{MONTH_NAMES, Money};
use yew::prelude::*;

use super::Ctx;
use super::input_checked;
use super::month_picker::MonthPicker;
use crate::state::details::{DetailsAction, DetailsState, shade_style};
use crate::state::format::slice_color;
use crate::state::pie;

/// Props of the Details page.
#[derive(Properties, Clone, PartialEq)]
pub struct DetailsProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// How many categories or accounts each pie shows (the user's setting).
    pub pie_slices: u32,
}

/// The Details page.
#[component]
pub fn DetailsPage(props: &DetailsProps) -> Html {
    let limit = usize::try_from(props.pie_slices).unwrap_or(usize::MAX);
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
