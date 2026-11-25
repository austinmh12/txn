//! Summary page: a month picker, each tracked account's start and end
//! balance for that month, and a chart of the charted accounts' daily
//! balances.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Cell, Chart, Dataset, GraphType, Paragraph, Row, Table, TableState};
use txn_core::chart::{self, ChartSeries};
use txn_core::{Money, MonthSummary, Movement};

use crate::app::App;
use crate::pages::month_picker;
use crate::ui::{SELECTED, change_style, header_row, panel, render_prompt, series_color};

const SWATCH_WIDTH: u16 = 1;
const NAME_WIDTH: u16 = 22;
const MONEY_WIDTH: u16 = 14;

/// Draws the Summary page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.summary;
    let summary = app.data.month_summary(page.picker.month);
    let series = page.chart.series(&summary);

    let [picker_area, body] =
        Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(area);
    let picker = Line::from(vec![
        Span::raw(" "),
        Span::styled(
            format!("◀ {} ▶", page.picker.month),
            Style::new().add_modifier(Modifier::BOLD),
        ),
    ]);
    frame.render_widget(Paragraph::new(picker), picker_area);

    let table_width = SWATCH_WIDTH + NAME_WIDTH + 2 * MONEY_WIDTH + 5;
    let [table_area, chart_area] =
        Layout::horizontal([Constraint::Length(table_width), Constraint::Fill(1)])
            .spacing(1)
            .areas(body);
    let height = u16::try_from(summary.lines.len())
        .unwrap_or(u16::MAX)
        .saturating_add(4);
    let [table_area] = Layout::vertical([Constraint::Max(height)]).areas(table_area);

    render_table(app, &summary, &series, frame, table_area);
    render_chart(&summary, &series, frame, chart_area);

    if let Some(prompt) = &page.picker.prompt {
        render_prompt(frame, area, month_picker::PROMPT_TITLE, &prompt.text);
    }
}

fn render_table(
    app: &App,
    summary: &MonthSummary,
    series: &[ChartSeries<'_>],
    frame: &mut Frame,
    area: Rect,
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
    .block(panel("Accounts", page.picker.prompt.is_none()));
    // Row 0 is Total; the highlighted account is one below its line index.
    let selected = (!summary.lines.is_empty()).then_some(page.row + 1);
    let mut state = TableState::default().with_selected(selected);
    frame.render_stateful_widget(table, area, &mut state);
}

fn render_chart(summary: &MonthSummary, series: &[ChartSeries<'_>], frame: &mut Frame, area: Rect) {
    let block = panel(&format!("Balances · {}", summary.month), false);
    if series.is_empty() {
        let inner = block.inner(area).inner(Margin::new(1, 1));
        frame.render_widget(block, area);
        frame.render_widget(
            Paragraph::new("No accounts charted. Highlight one and press Space."),
            inner,
        );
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
