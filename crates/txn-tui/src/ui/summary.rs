//! Summary page: a month picker, then the focused part: each tracked
//! account's start and end balance for that month with a chart of the
//! charted accounts' daily balances and the Budgets panel, or one of the
//! details tables (see [`details`]).

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Axis, Cell, Chart, Dataset, GraphType, Paragraph, Row, Table, TableState, Wrap,
};
use txn_core::budgets::{BudgetBar, BudgetProgress, BudgetsPanel};
use txn_core::chart::{self, ChartSeries};
use txn_core::checklist::{Checklist, Step};
use txn_core::colors::ColorRole;
use txn_core::empty::{self, EmptyState};
use txn_core::{Money, MonthSummary, Movement, SummarySection, messages};

use crate::app::App;
use crate::pages::month_picker;
use crate::pages::summary::SummaryPart;
use crate::ui::{
    SELECTED, change_style, details, go_hints as go_page_hints, header_row, lookahead, panel,
    render_empty, render_prompt, series_color,
};

const SWATCH_WIDTH: u16 = 1;
const NAME_WIDTH: u16 = 22;
const MONEY_WIDTH: u16 = 14;
/// Characters in a Budgets bar.
const BAR_WIDTH: usize = 10;
/// Characters of a category name in the Budgets panel; longer ones are cut.
const BAR_NAME_WIDTH: usize = 14;
/// Rows the panel needs besides its bars: two borders and the total line.
const PANEL_CHROME: u16 = 3;
/// Rows the balances part gets above a focused table.
const BALANCES_HEIGHT: u16 = 12;
/// Body rows (below the month line and controls) from which the balances
/// show above a focused table: [`BALANCES_HEIGHT`] plus 24 for the table
/// (14 rows) and its pies below (10); a terminal of 41 rows or more.
const BALANCES_ABOVE_HEIGHT: u16 = 36;
/// Chart area rows from which the balances and Net worth charts are stacked
/// rather than drawn side by side.
const STACKED_CHARTS_HEIGHT: u16 = 20;
/// Rows of the accounts table when it has no accounts: borders, header,
/// Total row and room for the note.
const EMPTY_TABLE_HEIGHT: u16 = 9;
/// The parts in Tab order, with their labels in the parts line.
const PARTS: [(SummaryPart, &str); 3] = [
    (SummaryPart::Balances, "Balances"),
    (SummaryPart::Month, "Month"),
    (SummaryPart::Year, "Year"),
];

/// Terminals shorter than this get the compact checklist (titles only).
const COMPACT_CHECKLIST_BELOW: u16 = 30;
/// Terminals shorter than this don't get the checklist at all, so the page
/// itself keeps its room.
const NO_CHECKLIST_BELOW: u16 = 14;

/// Draws the Summary page: the "Getting started" checklist while it shows,
/// the month and the parts line, then the focused part. With room
/// (`BALANCES_ABOVE_HEIGHT` rows) a focused table has the balances above it
/// (unless folded); otherwise only the focused part shows. Folded parts are
/// marked in the parts line and left out; with every part folded one line
/// says so.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.summary;
    let settings = &app.preferences;
    let focus = page.focused(settings);
    let checklist = checklist_lines(app, area);
    let checklist_height = checklist.as_ref().map_or(0, |lines| {
        u16::try_from(lines.len() + 2).unwrap_or(u16::MAX)
    });
    // Low-balance warnings for the Lookahead page's window, above the month.
    let warnings = lookahead::warning_lines(
        &app.data.low_balance_warnings(app.today, app.lookahead.days),
        app,
    );
    let warnings_height = u16::try_from(warnings.len()).unwrap_or(u16::MAX);
    let [checklist_area, warnings_area, head, body] = Layout::vertical([
        Constraint::Length(checklist_height),
        Constraint::Length(warnings_height),
        Constraint::Length(2),
        Constraint::Fill(1),
    ])
    .areas(area);
    frame.render_widget(Paragraph::new(warnings), warnings_area);
    if let Some(lines) = checklist {
        let block = panel(
            &format!(
                "{} · {}",
                messages::CHECKLIST_TITLE,
                Checklist::build(&app.data).progress()
            ),
            false,
        );
        frame.render_widget(Paragraph::new(lines).block(block), checklist_area);
    }
    let hint = Style::new().fg(Color::DarkGray);
    let mut first = vec![
        Span::raw(" "),
        Span::styled(
            format!("◀ {} ▶", page.picker.month),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Span::raw("    "),
    ];
    for (i, (part, label)) in PARTS.into_iter().enumerate() {
        if i > 0 {
            first.push(Span::styled(" | ", hint));
        }
        if part.is_folded(settings) {
            first.push(Span::styled(
                format!("{} {label}", messages::FOLDED_MARK),
                hint,
            ));
            continue;
        }
        let style = if Some(part) == focus {
            Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            hint
        };
        first.push(Span::styled(label, style));
    }
    first.push(Span::styled(" (Tab)", hint));
    let second = match focus {
        Some(part) if part.is_table() => details::controls(app),
        _ => Line::default(),
    };
    frame.render_widget(Paragraph::new(vec![Line::from(first), second]), head);

    match focus {
        None => frame.render_widget(
            Paragraph::new(messages::ALL_PARTS_FOLDED)
                .wrap(Wrap { trim: true })
                .style(hint),
            body.inner(Margin::new(1, 0)),
        ),
        Some(SummaryPart::Balances) => render_balances(app, frame, body, true),
        Some(part) => {
            if body.height >= BALANCES_ABOVE_HEIGHT && !SummaryPart::Balances.is_folded(settings) {
                let [top, table] =
                    Layout::vertical([Constraint::Length(BALANCES_HEIGHT), Constraint::Fill(1)])
                        .areas(body);
                render_balances(app, frame, top, false);
                details::render(app, frame, table, part);
            } else {
                details::render(app, frame, body, part);
            }
        }
    }

    if let Some(prompt) = &page.picker.prompt {
        render_prompt(frame, area, month_picker::PROMPT_TITLE, &prompt.text);
    }
}

/// The first-run checklist's lines, or `None` when it is hidden, finished or
/// the terminal is too short for it. Tall terminals show each unfinished
/// step's help and where to go; short ones just the steps. The last line is
/// the key that hides it.
fn checklist_lines(app: &App, area: Rect) -> Option<Vec<Line<'static>>> {
    if area.height < NO_CHECKLIST_BELOW || !Checklist::visible(&app.data, &app.preferences) {
        return None;
    }
    let compact = area.height < COMPACT_CHECKLIST_BELOW;
    let dim = Style::new().fg(Color::DarkGray);
    let width = usize::from(area.width.saturating_sub(6)).max(10);
    let mut lines = Vec::new();
    for step in Checklist::build(&app.data).steps() {
        let (mark, style) = if step.done {
            ("✓", Style::new().fg(Color::Green))
        } else {
            ("☐", Style::new().add_modifier(Modifier::BOLD))
        };
        lines.push(Line::from(vec![
            Span::raw(" "),
            Span::styled(format!("{mark} {}", step.title), style),
        ]));
        if step.done || compact {
            continue;
        }
        lines.extend(
            wrap_words(step.help, width)
                .into_iter()
                .map(|row| Line::from(Span::styled(format!("     {row}"), dim))),
        );
        lines.push(Line::from(Span::styled(
            format!("     {}", go_hints(&step)),
            Style::new().fg(Color::Cyan),
        )));
    }
    lines.push(Line::from(Span::styled(
        format!(" h {}", messages::HIDE_CHECKLIST),
        dim,
    )));
    Some(lines)
}

/// "Go to Entry (F2) · Go to Accounts (F6)": where a step is done, with the
/// app's page keys.
fn go_hints(step: &Step) -> String {
    go_page_hints(step.pages())
}

/// `text` broken at spaces into rows of at most `width` characters (a longer
/// word gets its own row).
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match rows.last_mut() {
            Some(row) if row.chars().count() + 1 + word.chars().count() <= width => {
                row.push(' ');
                row.push_str(word);
            }
            _ => rows.push(word.to_owned()),
        }
    }
    rows
}

/// The balances part: accounts table, Budgets panel, chart and Net worth
/// chart (each of the last three only unless folded). `focused` is whether it has the focus.
fn render_balances(app: &App, frame: &mut Frame, body: Rect, focused: bool) {
    let page = &app.summary;
    let summary = app.data.month_summary(page.picker.month);
    let series = page.chart.series(&summary);
    let table_width = SWATCH_WIDTH + NAME_WIDTH + 2 * MONEY_WIDTH + 5;
    let [table_area, chart_area] =
        Layout::horizontal([Constraint::Length(table_width), Constraint::Fill(1)])
            .spacing(1)
            .areas(body);
    // An empty table keeps room for its note under the Total row.
    let height = if summary.lines.is_empty() {
        EMPTY_TABLE_HEIGHT
    } else {
        u16::try_from(summary.lines.len())
            .unwrap_or(u16::MAX)
            .saturating_add(4)
    };
    let [table_area, budgets_area] =
        Layout::vertical([Constraint::Max(height), Constraint::Fill(1)]).areas(table_area);

    render_table(app, &summary, &series, frame, table_area, focused);
    if !app.preferences.is_folded(SummarySection::Budgets) {
        if let Some(panel) = app.data.budgets_panel(summary.month, app.today) {
            render_budgets(&panel, frame, budgets_area);
        } else if let Some(state) = empty::budgets(&app.data) {
            render_no_budgets(state, frame, budgets_area);
        }
    }
    let chart_open = !app.preferences.is_folded(SummarySection::Chart);
    let net_worth_open = !app.preferences.is_folded(SummarySection::NetWorth);
    match (chart_open, net_worth_open) {
        (true, true) => {
            // Stacked when there is room for two charts, else side by side.
            let [first, second] = if chart_area.height >= STACKED_CHARTS_HEIGHT {
                Layout::vertical([Constraint::Fill(1); 2]).areas(chart_area)
            } else {
                Layout::horizontal([Constraint::Fill(1); 2])
                    .spacing(1)
                    .areas(chart_area)
            };
            render_chart(app, &summary, &series, frame, first);
            render_net_worth(app, frame, second);
        }
        (true, false) => render_chart(app, &summary, &series, frame, chart_area),
        (false, true) => render_net_worth(app, frame, chart_area),
        (false, false) => {}
    }
}

/// The Net worth chart: the tracked accounts' total at each month end (today
/// for this month), with the core line (now and the change since the first
/// month) at the bottom of the panel; the empty state when there is nothing
/// to chart.
fn render_net_worth(app: &App, frame: &mut Frame, area: Rect) {
    let worth = app.data.net_worth(app.today);
    let mut block = panel(&worth.title(), false);
    if let Some(line) = worth.line() {
        block = block.title_bottom(format!(" {line} "));
    }
    if worth.is_empty() {
        let inner = block.inner(area).inner(Margin::new(1, 1));
        frame.render_widget(block, area);
        render_empty(frame, inner, empty::net_worth(&app.data), None);
        return;
    }
    let axis = worth.axis();
    let points: Vec<(f64, f64)> = (0_u32..)
        .zip(&worth.points)
        .map(|(i, point)| (f64::from(i), dollars(point.total)))
        .collect();
    let dataset = Dataset::default()
        .marker(Marker::Braille)
        .graph_type(GraphType::Line)
        .style(Style::new().fg(series_color(0)))
        .data(&points);
    let last = u32::try_from(worth.points.len().saturating_sub(1))
        .unwrap_or(u32::MAX)
        .max(1);
    // ratatui spreads labels evenly, so only the two ends are labelled.
    let x_labels: Vec<Span<'_>> = [0, worth.points.len() - 1]
        .into_iter()
        .filter_map(|i| worth.label(i))
        .map(Span::raw)
        .collect();
    let y_labels: Vec<Span<'_>> = axis
        .ticks()
        .into_iter()
        .map(|tick| Span::raw(chart::compact_dollars(tick)))
        .collect();
    let muted = Style::new().fg(Color::DarkGray);
    let chart = Chart::new(vec![dataset])
        .block(block)
        .x_axis(
            Axis::default()
                .style(muted)
                .bounds([0.0, f64::from(last)])
                .labels(x_labels),
        )
        .y_axis(
            Axis::default()
                .style(muted)
                .bounds([dollars(axis.min), dollars(axis.max)])
                .labels(y_labels),
        );
    frame.render_widget(chart, area);
}

/// The Budgets panel under the accounts table: a bar per budgeted category
/// and the total line. Hidden when `area` can't hold the borders, one bar
/// and the total; bars that don't fit are left off (the total stays).
fn render_budgets(panel_data: &BudgetsPanel, frame: &mut Frame, area: Rect) {
    if area.height < PANEL_CHROME + 1 || area.width < 20 {
        return;
    }
    let room = usize::from(area.height - PANEL_CHROME);
    let block = panel(
        &format!("{} · {}", messages::BUDGETS_TITLE, panel_data.month),
        false,
    );
    let inner = block.inner(area);
    let mut lines: Vec<Line<'static>> = panel_data
        .bars
        .iter()
        .take(room)
        .map(|bar| bar_line(bar, usize::from(inner.width)))
        .collect();
    lines.push(Line::from(Span::styled(
        panel_data.total_line(),
        Style::new().add_modifier(Modifier::BOLD),
    )));
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// The Budgets panel of a user with no budgets: the core note and where to
/// set one. Left off when `area` can't hold the borders and a line.
fn render_no_budgets(state: EmptyState, frame: &mut Frame, area: Rect) {
    if area.height < PANEL_CHROME || area.width < 20 {
        return;
    }
    let block = panel(messages::BUDGETS_TITLE, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    render_empty(frame, inner, state, None);
}

/// The text colour of a bar: green within the budget, red over.
fn role_color(role: ColorRole) -> Color {
    match role {
        ColorRole::Bad => Color::Red,
        ColorRole::Good => Color::Green,
        ColorRole::Accent | ColorRole::Neutral => Color::Reset,
    }
}

/// `█` for the filled part of a bar of `width` characters, `░` for the rest.
fn bar_text(progress: &BudgetProgress, width: usize) -> String {
    let filled = filled_cells(progress.fill(), width);
    "█".repeat(filled) + &"░".repeat(width - filled)
}

/// How many of `width` cells a `fill` (0..=1) covers, rounded.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "fill is clamped to 0..=1 and width is a few dozen"
)]
fn filled_cells(fill: f64, width: usize) -> usize {
    ((fill.clamp(0.0, 1.0) * width as f64).round() as usize).min(width)
}

/// `name  ████░░░░░░  $123.45 / $600.00` for a panel `width` characters
/// wide: the name is cut to fit and the bar shrinks on a narrow panel.
fn bar_line(bar: &BudgetBar, width: usize) -> Line<'static> {
    let amounts = bar.progress.amounts();
    let name_width = BAR_NAME_WIDTH.min(width.saturating_sub(amounts.chars().count() + 2) / 2);
    let name: String = bar.name.chars().take(name_width).collect();
    let used = name_width + amounts.chars().count() + 2;
    let bar_width = width.saturating_sub(used + 1).min(BAR_WIDTH);
    let color = role_color(bar.progress.role());
    Line::from(vec![
        Span::raw(format!("{name:<name_width$} ")),
        Span::styled(bar_text(&bar.progress, bar_width), Style::new().fg(color)),
        Span::raw(format!(" {amounts}")),
    ])
}

fn render_table(
    app: &App,
    summary: &MonthSummary,
    series: &[ChartSeries<'_>],
    frame: &mut Frame,
    area: Rect,
    focused: bool,
) {
    let page = &app.summary;
    let total = movement_row(Cell::from(""), Cell::from("Total"), summary.total)
        .style(Style::new().add_modifier(Modifier::BOLD));
    let lines = summary.lines.iter().enumerate().map(|(i, line)| {
        let swatch = match series.iter().find(|s| s.line == i) {
            Some(s) => Cell::from(Span::styled("●", Style::new().fg(series_color(s.slot)))),
            None => Cell::from(Span::styled("○", Style::new().fg(Color::DarkGray))),
        };
        movement_row(
            swatch,
            Cell::from(line.account.name.as_str()),
            line.movement,
        )
    });
    let table = Table::new(
        std::iter::once(total).chain(lines),
        [
            Constraint::Length(SWATCH_WIDTH),
            Constraint::Length(NAME_WIDTH),
            Constraint::Length(MONEY_WIDTH),
            Constraint::Length(MONEY_WIDTH),
        ],
    )
    .header(header_row(["", "Account", "Start", "End"]))
    .row_highlight_style(SELECTED)
    .block(panel("Accounts", focused && page.picker.prompt.is_none()));
    // Row 0 is Total; the highlighted account is one below its line index.
    let selected = (!summary.lines.is_empty()).then_some(page.row + 1);
    let mut state = TableState::default().with_selected(selected);
    frame.render_stateful_widget(table, area, &mut state);
    if summary.lines.is_empty() {
        let note = Rect::new(
            area.x + 2,
            area.y + 4,
            area.width.saturating_sub(4),
            area.height.saturating_sub(5),
        );
        render_empty(frame, note, empty::tracked_accounts(&app.data), None);
    }
}

fn render_chart(
    app: &App,
    summary: &MonthSummary,
    series: &[ChartSeries<'_>],
    frame: &mut Frame,
    area: Rect,
) {
    let block = panel(&format!("Balances · {}", summary.month), false);
    if series.is_empty() {
        let inner = block.inner(area).inner(Margin::new(1, 1));
        frame.render_widget(block, area);
        let state = empty::chart(&app.data, messages::NOT_CHARTED_KEYS);
        render_empty(frame, inner, state, None);
        return;
    }

    let axis = chart::Axis::fit(series.iter().flat_map(|s| s.points.iter().copied()));
    let points: Vec<Vec<(f64, f64)>> = series
        .iter()
        .map(|s| {
            (1_u32..)
                .zip(&s.points)
                .map(|(day, balance)| (f64::from(day), dollars(*balance)))
                .collect()
        })
        .collect();
    let datasets = series
        .iter()
        .zip(&points)
        .map(|(s, data)| {
            Dataset::default()
                .name(s.account.name.as_str())
                .marker(Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::new().fg(series_color(s.slot)))
                .data(data)
        })
        .collect();

    let first = summary.month.first_day();
    let last = summary.month.last_day();
    let x_labels = [first, last].map(|d| Span::raw(d.format("%b %-d").to_string()));
    let y_labels: Vec<Span<'_>> = axis
        .ticks()
        .into_iter()
        .map(|tick| Span::raw(chart::compact_dollars(tick)))
        .collect();
    let muted = Style::new().fg(Color::DarkGray);
    let days = summary.days.len().max(2);
    let chart = Chart::new(datasets)
        .block(block)
        .x_axis(
            Axis::default()
                .style(muted)
                .bounds([1.0, f64::from(u32::try_from(days).unwrap_or(31))])
                .labels(x_labels),
        )
        .y_axis(
            Axis::default()
                .style(muted)
                .bounds([dollars(axis.min), dollars(axis.max)])
                .labels(y_labels),
        )
        .hidden_legend_constraints((Constraint::Percentage(60), Constraint::Percentage(80)));
    frame.render_widget(chart, area);
}

/// Swatch | Name | Start | End, the end coloured by how the balance moved.
fn movement_row<'a>(swatch: Cell<'a>, name: Cell<'a>, movement: Movement) -> Row<'a> {
    Row::new([
        swatch,
        name,
        right(movement.start, Style::new()),
        right(movement.end, change_style(movement.tone())),
    ])
}

fn right(amount: Money, style: Style) -> Cell<'static> {
    Cell::from(Line::from(Span::styled(amount.to_string(), style)).right_aligned())
}

/// Dollars as a float, for chart coordinates.
#[expect(
    clippy::cast_precision_loss,
    reason = "chart positions do not need cent precision"
)]
fn dollars(amount: Money) -> f64 {
    amount.cents() as f64 / 100.0
}
