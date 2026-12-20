//! Details part of the Summary page: income, debit and transfers per category or per tracked
//! account (the Category | Account toggle) for the chosen month, its year to
//! date and all time (with a tiered pie per section), and month by month
//! across its year.

use txn_core::budgets::{BudgetBook, BudgetProgress, LineBudget};
use txn_core::details::{Compare, Details, Flow, Line, LineKind, Pie, RING_KEY, Section, Totals};
use txn_core::empty;
use txn_core::{MONTH_NAMES, Money, Month, SummarySection, UserSettings, messages};
use web_sys::wasm_bindgen::JsCast;
use yew::prelude::*;

use super::Ctx;
use super::input_checked;
use super::widgets::{empty_note, fold_heading, section_id};
use crate::state::details::{
    BudgetPeriod, DetailsAction, DetailsState, Rect, TipPlace, budget_tip, shade_style, tip_place,
};
use crate::state::format::{slice_color, text_class};
use crate::state::pie;
use crate::state::settings::SettingsEdit;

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
    /// The user's settings: which of the Month and Year sections are folded.
    pub settings: UserSettings,
    /// Saves a fold toggle.
    pub on_edit: Callback<SettingsEdit>,
}

/// The Details part of the Summary page, for the page's month.
#[component]
pub fn DetailsSection(props: &DetailsProps) -> Html {
    let limit = usize::try_from(props.pie_slices).unwrap_or(usize::MAX);
    let ctx = &props.ctx;
    let state = &props.state;
    let on_action = &props.on_action;
    let details = state.details(&ctx.data, ctx.today, props.month);
    let month_folded = props.settings.is_folded(SummarySection::Month);
    let year_folded = props.settings.is_folded(SummarySection::Year);
    let tip = use_state(|| None::<Tip>);
    let show_tip = {
        let tip = tip.clone();
        Callback::from(move |event: PointerEvent| {
            let next = tip_at(&event);
            if *tip != next {
                tip.set(next);
            }
        })
    };
    // A finger lifting off also "leaves"; keep a tapped cell's tooltip until
    // the next tap.
    let hide_tip = {
        let tip = tip.clone();
        Callback::from(move |event: PointerEvent| {
            if event.pointer_type() != "touch" {
                tip.set(None);
            }
        })
    };

    html! {
        <div class="details" onpointerover={show_tip.clone()} onpointerdown={show_tip}
            onpointerleave={hide_tip}>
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
            <section class={classes!("panel", "month-to-date", month_folded.then_some("folded"))}
                id={section_id(SummarySection::Month)}>
                { fold_heading(SummarySection::Month, month_folded,
                    &format!("Month to Date · {}", details.month), html! {}, &props.on_edit) }
                if !month_folded {
                    { for details.sections().into_iter().map(|section| {
                        let rows = state.rows(&details, section, &ctx.data);
                        html! {
                            <div class="month-block">
                                { section_line(&details, section, ctx.data.budget_book()) }
                                <div class="table-scroll"><table class="sheet">
                                    { month_section(&details, section, &rows, ctx.data.budget_book(), on_action) }
                                </table></div>
                                { pie_view(&details, section, limit) }
                            </div>
                        }
                    }) }
                }
            </section>
            <section class={classes!("panel", year_folded.then_some("folded"))}
                id={section_id(SummarySection::Year)}>
                { fold_heading(SummarySection::Year, year_folded,
                    &format!("Year to Date · {}", details.month.year()), html! {}, &props.on_edit) }
                if !year_folded {
                    <div class="year-grid">
                        <div class="table-scroll"><table class="sheet">
                            { for details.sections().into_iter().map(|section| {
                                year_section(
                                    &details,
                                    section,
                                    &state.rows(&details, section, &ctx.data),
                                    ctx.data.budget_book(),
                                    on_action,
                                )
                            }) }
                        </table></div>
                    </div>
                }
            </section>
            if details.income.lines.is_empty() && details.debit.lines.is_empty() {
                <p class="empty-chart">{ empty_note(ctx, empty::details(&ctx.data)) }</p>
            }
            if let Some(tip) = &*tip {
                <div class={classes!("cell-tip", tip.place.below.then_some("below"))} role="tooltip"
                    style={format!("left: {:.0}px; top: {:.0}px", tip.place.left, tip.place.top)}>
                    { tip.text.clone() }
                </div>
            }
        </div>
    }
}

/// The line above a section's month table: total, change and budget, the
/// last two coloured as text like the table's cells.
fn section_line(details: &Details, section: &Section, budgets: BudgetBook<'_>) -> Html {
    let line = details.section_line(section, budgets);
    let pieces = line.pieces();
    html! {
        <p class="section-line">
            { for pieces.into_iter().enumerate().map(|(i, (text, role))| html! {
                <>
                    if i > 0 { { messages::SECTION_LINE_SEPARATOR } }
                    <span class={classes!(text_class(role))}>{ text.to_owned() }</span>
                </>
            }) }
        </p>
    }
}

/// A row's first cell: the name, or for a group a button (`▸ Food`) that
/// shows or hides its categories.
fn name_cell(line: &Line, on_action: &Callback<DetailsAction>) -> Html {
    match line.group() {
        Some(group) => {
            let open = matches!(line.kind, LineKind::Group { open: true, .. });
            html! {
                <td>
                    <button type="button" class="group-toggle" aria-expanded={open.to_string()}
                        aria-label={messages::GROUP_TOGGLE_HINT}
                        onclick={on_action.reform(move |_: MouseEvent| DetailsAction::ToggleGroup(group))}>
                        { line.label() }
                    </button>
                </td>
            }
        }
        None => html! { <td class="name">{ line.label() }</td> },
    }
}

/// The tooltip shown for a cell: its text and where it goes.
#[derive(Clone, PartialEq)]
struct Tip {
    text: String,
    place: TipPlace,
}

/// The tooltip of the cell under a pointer event, read from the nearest
/// `data-tip` ancestor of its target (one handler on the whole part, because
/// yew delegates events to the app root); `None` over anything else.
fn tip_at(event: &PointerEvent) -> Option<Tip> {
    let cell = event
        .target()?
        .dyn_into::<web_sys::Element>()
        .ok()?
        .closest("[data-tip]")
        .ok()??;
    let text = cell.get_attribute("data-tip")?;
    let rect = cell.get_bounding_client_rect();
    let width = web_sys::window()?.inner_width().ok()?.as_f64()?;
    let place = tip_place(
        Rect::new(rect.left(), rect.top(), rect.width(), rect.height()),
        width,
    );
    Some(Tip { text, place })
}

/// A right-aligned cell. With `tip` it carries the tooltip text (shown on
/// hover and tap by [`DetailsSection`]) and `aria-description` for screen readers.
fn money_cell(class: Classes, tip: Option<String>, text: String) -> Html {
    html! {
        <td class={classes!("money", class)} data-tip={tip.clone()} aria-description={tip}>
            { text }
        </td>
    }
}

/// A section's rows of the month table: header, rows, total. After Month come
/// the two comparison columns; a Debit section with budgets also gets Budget,
/// Left, YTD Budget and YTD Left at the end.
fn month_section(
    details: &Details,
    section: &Section,
    rows: &[Line],
    budgets: BudgetBook<'_>,
    on_action: &Callback<DetailsAction>,
) -> Html {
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
                { for Compare::ALL.map(|compare| compare_cell(compare, section.flow, totals, details.month)) }
                { amount(totals.year_to_date) }
                { amount(totals.all_time) }
                { for show.then(|| budget_cells(budget.as_ref(), BudgetPeriod::Month, details.month)) }
                { for show.then(|| budget_cells(budget.as_ref(), BudgetPeriod::YearToDate, details.month)) }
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
                <tr class={classes!(line.group().map(|_| "group"))}>
                    { name_cell(line, on_action) }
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

/// A change cell: the arrow and difference to the compared month, as text
/// coloured only for a significant change (more spending is bad, less income
/// is bad), with the two months' figures as its tooltip.
fn compare_cell(compare: Compare, flow: Flow, totals: &Totals, month: Month) -> Html {
    money_cell(
        classes!(text_class(compare.role(flow, totals))),
        Some(compare.explain(month, totals)),
        compare.text(totals),
    )
}

/// Budget and Left cells of one period: blank without a budget; Left shows
/// ✓/✗ coloured by whether the spending is within it. Both explain the
/// budget in their tooltip.
fn budget_cells(budget: Option<&LineBudget>, period: BudgetPeriod, month: Month) -> Html {
    let progress = budget.and_then(|b| match period {
        BudgetPeriod::Month => b.month,
        BudgetPeriod::YearToDate => b.year_to_date,
    });
    let Some(p) = progress else {
        return html! { <><td></td><td></td></> };
    };
    let tip = budget_tip(budget, period, month);
    html! {
        <>
            { money_cell(classes!(), tip.clone(), p.budget.to_string()) }
            { money_cell(classes!(text_class(p.role())), tip, p.left_text()) }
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
/// budget has green or red text (no fill) by whether spending was within it,
/// instead of shading.
fn year_section(
    details: &Details,
    section: &Section,
    rows: &[Line],
    budgets: BudgetBook<'_>,
    on_action: &Callback<DetailsAction>,
) -> Html {
    let cell = |value: Money, progress: Option<BudgetProgress>| {
        if let Some(p) = progress {
            return html! {
                <td class={classes!("money", text_class(p.role()))}>{ text(value) }</td>
            };
        }
        let style = shade_style(section, value);
        let shaded = style.is_some().then_some("shaded");
        html! { <td class={classes!("money", shaded)} {style}>{ text(value) }</td> }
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
                    <tr class={classes!(line.group().map(|_| "group"))}>
                        { name_cell(line, on_action) }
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
