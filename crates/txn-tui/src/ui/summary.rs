//! Summary page: a month picker and each tracked account's start and end
//! balance for that month.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};
use txn_core::{Money, Movement};

use crate::app::App;
use crate::ui::{change_style, header_row, panel, render_prompt};

const NAME_WIDTH: u16 = 24;
const MONEY_WIDTH: u16 = 15;

/// Draws the Summary page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.summary;
    let summary = app.data.month_summary(page.month);
    let width = NAME_WIDTH + 2 * MONEY_WIDTH + 4;
    let height = u16::try_from(summary.lines.len())
        .unwrap_or(u16::MAX)
        .saturating_add(5);
    let [picker_area, table_area] =
        Layout::vertical([Constraint::Length(2), Constraint::Length(height)]).areas(area);
    let [table_area] = Layout::horizontal([Constraint::Length(width)]).areas(table_area);

    let picker = Line::from(vec![
        Span::raw(" "),
        Span::styled(
            format!("◀ {} ▶", page.month),
            Style::new().add_modifier(Modifier::BOLD),
        ),
    ]);
    frame.render_widget(Paragraph::new(picker), picker_area);

    let total = movement_row(Cell::from("Total"), summary.total)
        .style(Style::new().add_modifier(Modifier::BOLD));
    let lines = summary
        .lines
        .iter()
        .map(|line| movement_row(Cell::from(line.account.name.as_str()), line.movement));
    let table = Table::new(
        std::iter::once(total).chain(lines),
        [
            Constraint::Length(NAME_WIDTH),
            Constraint::Length(MONEY_WIDTH),
            Constraint::Length(MONEY_WIDTH),
        ],
    )
    .header(header_row(["Account", "Start", "End"]))
    .block(panel("Accounts", page.prompt.is_none()));
    frame.render_widget(table, table_area);

    if let Some(prompt) = &page.prompt {
        render_prompt(frame, area, "Go to Month (M/YYYY)", &prompt.text);
    }
}

/// Name | Start | End, the end coloured by how the balance moved.
fn movement_row(name: Cell<'_>, movement: Movement) -> Row<'_> {
    Row::new([
        name,
        right(movement.start, Style::new()),
        right(movement.end, change_style(movement.tone())),
    ])
}

fn right(amount: Money, style: Style) -> Cell<'static> {
    Cell::from(Line::from(Span::styled(amount.to_string(), style)).right_aligned())
}
