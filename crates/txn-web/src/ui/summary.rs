//! Summary page: one month picker, each tracked account's start and end balance
//! for that month, a chart of the charted accounts' daily balances, the
//! Budgets panel, then the Details part ([`DetailsSection`]) for the same month.

use txn_core::budgets::BudgetsPanel;
use txn_core::chart::{Axis, ChartSeries};
use txn_core::{MonthSummary, Movement, messages};
use yew::prelude::*;

use super::Ctx;
use super::details::DetailsSection;
use super::month_picker::MonthPicker;
use crate::state::budgets::bar_style;
use crate::state::chart::{BOTTOM, ChartGeometry, HEIGHT, LEFT, RIGHT, TOP, WIDTH};
use crate::state::format::{change_class, role_class, series_color};
use crate::state::status::Status;
use crate::state::summary::{SummaryAction, SummaryState};

/// Props of the Summary page.
#[derive(Properties, Clone, PartialEq)]
pub struct SummaryProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// How many categories or accounts each Details pie shows (the user's setting).
    pub pie_slices: u32,
}

/// The Summary page.
#[component]
pub fn SummaryPage(props: &SummaryProps) -> Html {
    let ctx = &props.ctx;
    let state = use_state(|| SummaryState::new(ctx.today));
    let send = {
        let state = state.clone();
        let data = ctx.data.clone();
        let notify = ctx.notify.clone();
        Callback::from(move |action: SummaryAction| {
            let mut next = (*state).clone();
            if let Err(full) = next.apply(action, &data) {
                notify.emit(Status::error(&full));
            }
            state.set(next);
        })
    };
    let click = |action: SummaryAction| send.reform(move |_: MouseEvent| action.clone());

    let summary = ctx.data.month_summary(state.month);
    let series = state.chart.series(&summary);
    let rows = summary.lines.iter().enumerate().map(|(i, line)| {
        let slot = series.iter().find(|s| s.line == i).map(|s| s.slot);
        let label = if slot.is_some() {
            format!("Hide {} from chart", line.account.name)
        } else {
            format!("Show {} on chart", line.account.name)
        };
        let swatch = slot.map_or_else(
            || "border-color: var(--muted)".to_owned(),
            |slot| format!("background: {0}; border-color: {0}", series_color(slot)),
        );
        html! {
            <tr>
                <td class="chart-toggle">
                    <button class="swatch-toggle" title={label.clone()} aria-label={label}
                        aria-pressed={slot.is_some().to_string()}
                        onclick={click(SummaryAction::ToggleChart(line.account.id))}>
                        <span class="swatch" style={swatch}></span>
                    </button>
                </td>
                { movement_cells(&line.account.name, line.movement) }
            </tr>
        }
    });

    html! {
        <div class="summary">
            <MonthPicker month={state.month} today={ctx.today}
                on_action={send.reform(SummaryAction::Month)} />
            <div class="summary-grid">
                <section class="panel">
                    <h2>{ format!("Accounts · {}", summary.month) }</h2>
                    <div class="table-scroll"><table class="sheet">
                        <tr>
                            <th title="Shown on chart">{ "Chart" }</th>
                            <th>{ "Account" }</th>
                            <th class="money">{ "Start" }</th>
                            <th class="money">{ "End" }</th>
                        </tr>
                        <tr class="total"><td></td>{ movement_cells("Total", summary.total) }</tr>
                        { for rows }
                        if summary.lines.is_empty() {
                            <tr><td colspan="4" class="empty">{ "No tracked accounts" }</td></tr>
                        }
                    </table></div>
                </section>
                <section class="panel chart-panel">
                    <h2>
                        { format!("Balances · {}", summary.month) }
                        if !state.chart.is_automatic() {
                            <button class="link" onclick={click(SummaryAction::ResetChart)}>
                                { "Largest accounts" }
                            </button>
                        }
                    </h2>
                    <BalanceChart summary={summary.clone()} series={owned(&series)} />
                </section>
            </div>
            { for ctx.data.budgets_panel(state.month, ctx.today).map(|panel| budgets_panel(&panel)) }
            <DetailsSection ctx={ctx.clone()} pie_slices={props.pie_slices} month={state.month}
                state={state.details} on_action={send.reform(SummaryAction::Details)} />
        </div>
    }
}

/// The Budgets panel: a bar per budgeted category and the total line. The
/// bars are plain CSS, so they shrink to a phone's width.
fn budgets_panel(panel: &BudgetsPanel) -> Html {
    html! {
        <section class="panel budgets-panel">
            <h2>{ format!("{} · {}", messages::BUDGETS_TITLE, panel.month) }</h2>
            <ul class="budget-bars">
                { for panel.bars.iter().map(|bar| html! {
                    <li>
                        <div class="budget-line">
                            <span class="budget-name">{ bar.name.clone() }</span>
                            <span class="budget-amounts">{ bar.progress.amounts() }</span>
                        </div>
                        <div class="budget-track" role="img"
                            aria-label={format!("{}: {}", bar.name, bar.progress.amounts())}>
                            <div class={classes!("budget-fill", role_class(bar.progress.role()))}
                                style={bar_style(&bar.progress)}></div>
                        </div>
                    </li>
                }) }
            </ul>
            <p class="budget-total">{ panel.total_line() }</p>
        </section>
    }
}

/// A charted account, owned so it can be passed as a prop.
#[derive(Clone, PartialEq)]
pub struct Line {
    name: String,
    slot: usize,
    points: Vec<txn_core::Money>,
}

fn owned(series: &[ChartSeries<'_>]) -> Vec<Line> {
    series
        .iter()
        .map(|s| Line {
            name: s.account.name.clone(),
            slot: s.slot,
            points: s.points.clone(),
        })
        .collect()
}

/// Props of [`BalanceChart`].
#[derive(Properties, Clone, PartialEq)]
pub struct ChartProps {
    /// The month charted (for its days).
    pub summary: MonthSummary,
    /// The lines to draw.
    pub series: Vec<Line>,
}

/// Daily balances of the charted accounts on one shared dollar axis, with a
/// legend and a hover crosshair and tooltip.
#[component]
pub fn BalanceChart(props: &ChartProps) -> Html {
    let hovered = use_state(|| None::<usize>);
    let series = &props.series;
    if series.is_empty() {
        return html! {
            <p class="empty-chart">{ "No accounts charted. Use the swatches in the table to add some." }</p>
        };
    }
    let axis = Axis::fit(series.iter().flat_map(|s| s.points.iter().copied()));
    let days = props.summary.days.len();
    let geometry = ChartGeometry::new(axis, days);
    let first = props.summary.month.first_day();

    let grid = geometry.y_ticks().into_iter().map(|(y, label)| {
        html! {
            <g class="tick">
                <line x1={LEFT.to_string()} x2={(WIDTH - RIGHT).to_string()}
                    y1={y.to_string()} y2={y.to_string()} />
                <text x={(LEFT - 6.0).to_string()} y={y.to_string()} text-anchor="end"
                    dominant-baseline="middle">{ label }</text>
            </g>
        }
    });
    let x_labels = geometry.x_ticks(first).into_iter().map(|(x, label)| {
        html! {
            <text class="tick" x={x.to_string()} y={(HEIGHT - BOTTOM + 16.0).to_string()}
                text-anchor="middle">{ label }</text>
        }
    });
    let lines = series.iter().map(|s| {
        html! {
            <path d={geometry.path(&s.points)} fill="none" style={format!("stroke: {}", series_color(s.slot))}
                stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
        }
    });
    let hover_layer = (0..days).map(|day| {
        let (x, width) = geometry.column(day);
        let hovered = hovered.clone();
        html! {
            <rect class="hit" x={x.to_string()} y={TOP.to_string()} width={width.to_string()}
                height={(HEIGHT - TOP - BOTTOM).to_string()}
                onmouseenter={Callback::from(move |_: MouseEvent| hovered.set(Some(day)))} />
        }
    });
    let crosshair = hovered.filter(|day| *day < days).map(|day| {
        let x = geometry.x(day).to_string();
        let dots = series.iter().filter_map(|s| {
            let value = s.points.get(day)?;
            Some(html! {
                <circle class="dot" cx={x.clone()} cy={geometry.y(*value).to_string()} r="4"
                    style={format!("fill: {}", series_color(s.slot))} />
            })
        });
        html! {
            <g class="crosshair">
                <line x1={x.clone()} x2={x.clone()} y1={TOP.to_string()}
                    y2={(HEIGHT - BOTTOM).to_string()} />
                { for dots }
            </g>
        }
    });
    let tooltip = hovered.filter(|day| *day < days).map(|day| {
        let percent = geometry.percent_x(day);
        // Keep the tooltip inside the chart: right of the crosshair on the
        // left half, left of it on the right half.
        let style = if percent < 50.0 {
            format!("left: calc({percent:.2}% + 12px)")
        } else {
            format!("right: calc({:.2}% + 12px)", 100.0 - percent)
        };
        let date = props.summary.days[day].date.format("%a, %b %-d, %Y").to_string();
        html! {
            <div class="chart-tooltip" {style}>
                <div class="title">{ date }</div>
                { for series.iter().map(|s| html! {
                    <div class="row">
                        <span class="swatch" style={format!("background: {0}; border-color: {0}", series_color(s.slot))}></span>
                        <span class="name">{ s.name.clone() }</span>
                        <span class="value">{ s.points.get(day).map(ToString::to_string).unwrap_or_default() }</span>
                    </div>
                }) }
            </div>
        }
    });
    let legend = series.iter().map(|s| {
        html! {
            <li>
                <span class="swatch" style={format!("background: {0}; border-color: {0}", series_color(s.slot))}></span>
                { s.name.clone() }
            </li>
        }
    });
    let onmouseleave = {
        let hovered = hovered.clone();
        Callback::from(move |_: MouseEvent| hovered.set(None))
    };

    html! {
        <div class="balance-chart">
            <ul class="legend">{ for legend }</ul>
            <div class="plot" {onmouseleave}>
                <svg viewBox={format!("0 0 {WIDTH} {HEIGHT}")} role="img"
                    aria-label={format!("Daily balances of {} accounts", series.len())}>
                    { for grid }
                    { for x_labels }
                    { for lines }
                    { for crosshair }
                    { for hover_layer }
                </svg>
                { for tooltip }
            </div>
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
