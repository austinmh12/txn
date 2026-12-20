//! Summary page: one month picker, each tracked account's start and end balance
//! for that month, a chart of the charted accounts' daily balances, the
//! Net worth chart (tracked total month by month), the Budgets panel, then the Details part ([`DetailsSection`]) for the same month.

use txn_core::budgets::BudgetsPanel;
use txn_core::chart::{Axis, ChartSeries};
use txn_core::checklist::Checklist;
use txn_core::empty;
use txn_core::net_worth::NET_WORTH_LABELS;
use txn_core::{Month, MonthSummary, Movement, SummarySection, UserSettings, messages};
use web_sys::{ScrollIntoViewOptions, ScrollLogicalPosition};
use yew::prelude::*;

use super::Ctx;
use super::details::DetailsSection;
use super::lookahead::low_balance_list;
use super::month_picker::MonthPicker;
use super::widgets::{empty_note, empty_row, fold_heading, section_id};
use crate::state::budgets::bar_style;
use crate::state::chart::{BOTTOM, ChartGeometry, HEIGHT, LEFT, RIGHT, TOP, WIDTH};
use crate::state::format::{change_class, role_class, series_color};
use crate::state::low_balance::warning_lines;
use crate::state::pages::Page;
use crate::state::settings::SettingsEdit;
use crate::state::status::Status;
use crate::state::summary::{SummaryAction, SummaryState};

/// Props of the Summary page.
#[derive(Properties, Clone, PartialEq)]
pub struct SummaryProps {
    /// Shared app context.
    pub ctx: Ctx,
    /// How many categories or accounts each Details pie shows (the user's setting).
    pub pie_slices: u32,
    /// The user's settings: folded sections and the hidden checklist.
    pub settings: UserSettings,
    /// Saves a settings change (folding, hiding the checklist).
    pub on_edit: Callback<SettingsEdit>,
    /// The Lookahead page's Days: the window low-balance warnings cover.
    pub lookahead_days: u32,
}

/// The Summary page.
#[component]
pub fn SummaryPage(props: &SummaryProps) -> Html {
    let ctx = &props.ctx;
    let settings = &props.settings;
    let on_edit = &props.on_edit;
    let folded = |section: SummarySection| settings.is_folded(section);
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
    let warnings = warning_lines(&ctx.data, ctx.today, props.lookahead_days);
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

    let balances_folded = folded(SummarySection::Balances);
    let chart_folded = folded(SummarySection::Chart);
    let reset_chart = (!state.chart.is_automatic() && !chart_folded).then(|| {
        html! {
            <button class="link" onclick={click(SummaryAction::ResetChart)}>
                { "Largest accounts" }
            </button>
        }
    });

    html! {
        <div class="summary">
            if Checklist::visible(&ctx.data, settings) {
                { checklist_panel(&ctx.data, &ctx.on_go, on_edit) }
            }
            <MonthPicker month={state.month} today={ctx.today}
                on_action={send.reform(SummaryAction::Month)} />
            { jump_bar(settings, on_edit) }
            if !warnings.is_empty() {
                <section class="panel low-balance-panel">{ low_balance_list(&warnings) }</section>
            }
            <div class="summary-grid">
                <section class={classes!("panel", balances_folded.then_some("folded"))}
                    id={section_id(SummarySection::Balances)}>
                    { fold_heading(SummarySection::Balances, balances_folded,
                        &format!("Accounts · {}", summary.month), html! {}, on_edit) }
                    if !balances_folded {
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
                                { empty_row(ctx, 4, empty::tracked_accounts(&ctx.data)) }
                            }
                        </table></div>
                    }
                </section>
                <section class={classes!("panel", "chart-panel", chart_folded.then_some("folded"))}
                    id={section_id(SummarySection::Chart)}>
                    { fold_heading(SummarySection::Chart, chart_folded,
                        &format!("Balances · {}", summary.month),
                        reset_chart.unwrap_or_default(), on_edit) }
                    if !chart_folded {
                        <BalanceChart ctx={ctx.clone()} summary={summary.clone()}
                            series={owned(&series)} />
                    }
                </section>
            </div>
            { net_worth_section(ctx, folded(SummarySection::NetWorth), on_edit) }
            { budgets_section(ctx, state.month, folded(SummarySection::Budgets), on_edit) }
            <DetailsSection ctx={ctx.clone()} pie_slices={props.pie_slices} month={state.month}
                state={state.details.clone()} on_action={send.reform(SummaryAction::Details)}
                settings={settings.clone()} on_edit={on_edit.clone()} />
        </div>
    }
}

/// The jump bar under the month picker: a button per section that unfolds it
/// if folded and scrolls to it (below the sticky tab bar, see `scroll-padding-top`).
fn jump_bar(settings: &UserSettings, on_edit: &Callback<SettingsEdit>) -> Html {
    html! {
        <div class="jump-bar" role="group" aria-label={messages::JUMP_TO}>
            <span class="jump-label">{ messages::JUMP_TO }</span>
            { for SummarySection::ALL.into_iter().map(|section| {
                let was_folded = settings.is_folded(section);
                let on_edit = on_edit.clone();
                let onclick = Callback::from(move |_: MouseEvent| {
                    if was_folded {
                        on_edit.emit(SettingsEdit::Fold(section, false));
                    }
                    scroll_to(section);
                });
                html! { <button class="link" {onclick}>{ section.label() }</button> }
            }) }
        </div>
    }
}

/// Scrolls a section's panel to the top of the page, if it is drawn.
fn scroll_to(section: SummarySection) {
    let target = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id(&section_id(section)));
    if let Some(target) = target {
        let options = ScrollIntoViewOptions::new();
        options.set_block(ScrollLogicalPosition::Start);
        target.scroll_into_view_with_scroll_into_view_options(&options);
    }
}

/// The "Getting started" panel: the steps ticked from the data, each with
/// buttons to the pages it needs, and Hide this.
fn checklist_panel(
    data: &txn_core::Snapshot,
    on_go: &Callback<Page>,
    on_edit: &Callback<SettingsEdit>,
) -> Html {
    let checklist = Checklist::build(data);
    let hide = on_edit.reform(|_: MouseEvent| SettingsEdit::ChecklistHidden(true));
    html! {
        <section class="panel checklist">
            <h2>
                <span>{ messages::CHECKLIST_TITLE }</span>
                <span class="checklist-progress">{ checklist.progress() }</span>
            </h2>
            <ul class="checklist-steps">
                { for checklist.steps().into_iter().map(|step| {
                    let (mark, label) = if step.done { ("\u{2713}", "Done") } else { ("\u{2610}", "Not done yet") };
                    html! {
                        <li class={classes!(step.done.then_some("done"))}>
                            <span class="check" role="img" aria-label={label}>{ mark }</span>
                            <div class="step-text">
                                <strong>{ step.title }</strong>
                                <p>{ step.help }</p>
                                <div class="step-pages">
                                    { for step.pages().iter().map(|&start| {
                                        let page = Page::from(start);
                                        html! {
                                            <button onclick={on_go.reform(move |_: MouseEvent| page)}>
                                                { messages::go_to_page(start) }
                                            </button>
                                        }
                                    }) }
                                </div>
                            </div>
                        </li>
                    }
                }) }
            </ul>
            <button class="link" onclick={hide}>{ messages::HIDE_CHECKLIST }</button>
        </section>
    }
}

/// The Budgets panel: a bar per budgeted category and the total line. The
/// bars are plain CSS, so they shrink to a phone's width.
fn budgets_section(
    ctx: &Ctx,
    month: Month,
    folded: bool,
    on_edit: &Callback<SettingsEdit>,
) -> Html {
    if let Some(nothing) = empty::budgets(&ctx.data) {
        let heading = fold_heading(
            SummarySection::Budgets,
            folded,
            &format!("{} \u{b7} {month}", messages::BUDGETS_TITLE),
            html! {},
            on_edit,
        );
        return html! {
            <section class={classes!("panel", "budgets-panel", folded.then_some("folded"))}
                id={section_id(SummarySection::Budgets)}>
                { heading }
                if !folded {
                    <p class="empty-chart">{ empty_note(ctx, nothing) }</p>
                }
            </section>
        };
    }
    ctx.data
        .budgets_panel(month, ctx.today)
        .map_or_else(Html::default, |panel| {
            budgets_panel(&panel, folded, on_edit)
        })
}

/// The Budgets panel with its bars.
fn budgets_panel(panel: &BudgetsPanel, folded: bool, on_edit: &Callback<SettingsEdit>) -> Html {
    let heading = fold_heading(
        SummarySection::Budgets,
        folded,
        &format!("{} · {}", messages::BUDGETS_TITLE, panel.month),
        html! {},
        on_edit,
    );
    let id = section_id(SummarySection::Budgets);
    if folded {
        return html! { <section class="panel budgets-panel folded" {id}>{ heading }</section> };
    }
    html! {
        <section class="panel budgets-panel" {id}>
            { heading }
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
    /// Shared app context (empty-state buttons).
    pub ctx: Ctx,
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
            <p class="empty-chart">{ empty_note(&props.ctx, empty::chart(&props.ctx.data,
                messages::NOT_CHARTED_SWATCHES)) }</p>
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

/// The Net worth section: the tracked accounts' total month by month, with
/// core's line (now and the change since the first month) under the heading.
fn net_worth_section(ctx: &Ctx, folded: bool, on_edit: &Callback<SettingsEdit>) -> Html {
    let worth = ctx.data.net_worth(ctx.today);
    html! {
        <section class={classes!("panel", "chart-panel", "net-worth", folded.then_some("folded"))}
            id={section_id(SummarySection::NetWorth)}>
            { fold_heading(SummarySection::NetWorth, folded, &worth.title(), html! {}, on_edit) }
            if !folded {
                if let Some(line) = worth.line() {
                    <p class="net-worth-line" title={messages::NET_WORTH_HINT}>{ line }</p>
                }
                <NetWorthChart ctx={ctx.clone()} />
            }
        </section>
    }
}

/// Props of [`NetWorthChart`].
#[derive(Properties, Clone, PartialEq)]
pub struct NetWorthProps {
    /// Shared app context (data, today, empty-state buttons).
    pub ctx: Ctx,
}

/// One line through the month-end totals with a hover crosshair and core's
/// hover text; the empty state when there is nothing to chart.
#[component]
pub fn NetWorthChart(props: &NetWorthProps) -> Html {
    let hovered = use_state(|| None::<usize>);
    let worth = props.ctx.data.net_worth(props.ctx.today);
    if worth.is_empty() {
        return html! {
            <p class="empty-chart">{ empty_note(&props.ctx, empty::net_worth(&props.ctx.data)) }</p>
        };
    }
    let totals = worth.totals();
    let count = totals.len();
    let geometry = ChartGeometry::new(worth.axis(), count);
    let color = series_color(0);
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
    let x_labels = geometry
        .index_ticks(worth.x_labels(NET_WORTH_LABELS))
        .into_iter()
        .map(|(x, label)| {
            html! {
                <text class="tick" x={x.to_string()} y={(HEIGHT - BOTTOM + 16.0).to_string()}
                    text-anchor="middle">{ label }</text>
            }
        });
    let hover_layer = (0..count).map(|index| {
        let (x, width) = geometry.column(index);
        let hovered = hovered.clone();
        html! {
            <rect class="hit" x={x.to_string()} y={TOP.to_string()} width={width.to_string()}
                height={(HEIGHT - TOP - BOTTOM).to_string()}
                onmouseenter={Callback::from(move |_: MouseEvent| hovered.set(Some(index)))} />
        }
    });
    let shown = hovered.filter(|index| *index < count);
    let crosshair = shown.map(|index| {
        let x = geometry.x(index).to_string();
        html! {
            <g class="crosshair">
                <line x1={x.clone()} x2={x.clone()} y1={TOP.to_string()}
                    y2={(HEIGHT - BOTTOM).to_string()} />
                <circle class="dot" cx={x} cy={geometry.y(totals[index]).to_string()} r="4"
                    style={format!("fill: {color}")} />
            </g>
        }
    });
    let tooltip = shown.and_then(|index| {
        let text = worth.hover(index)?;
        let percent = geometry.percent_x(index);
        let style = if percent < 50.0 {
            format!("left: calc({percent:.2}% + 12px)")
        } else {
            format!("right: calc({:.2}% + 12px)", 100.0 - percent)
        };
        Some(html! { <div class="chart-tooltip" {style}><div class="row">{ text }</div></div> })
    });
    let onmouseleave = {
        let hovered = hovered.clone();
        Callback::from(move |_: MouseEvent| hovered.set(None))
    };
    html! {
        <div class="balance-chart">
            <div class="plot" {onmouseleave}>
                <svg viewBox={format!("0 0 {WIDTH} {HEIGHT}")} role="img"
                    aria-label={worth.line().unwrap_or_else(|| worth.title())}>
                    { for grid }
                    { for x_labels }
                    <path d={geometry.path(&totals)} fill="none" style={format!("stroke: {color}")}
                        stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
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
