//! Lookahead page: tracked accounts' end-of-day balances for the days ahead,
//! drawn like the Accounts balance grid but without the total column.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};
use txn_core::lookahead::{Lookahead, LowBalanceWarning, MAX_DAYS};
use txn_core::{empty, format_date, messages};

use crate::app::App;
use crate::ui::accounts::{DATE_WIDTH, MONEY_WIDTH, truncate};
use crate::ui::{SELECTED, money_cell, panel, render_empty};

/// Style of a balance below its account's low-balance limit, and of the
/// warning lines.
pub const LOW_BALANCE: Style = Style::new().fg(Color::Red).add_modifier(Modifier::BOLD);

/// The "Low balance" lines (title plus one per warning), or nothing.
pub fn warning_lines(warnings: &[LowBalanceWarning], app: &App) -> Vec<Line<'static>> {
    if warnings.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![Line::from(Span::styled(
        format!(" ⚠ {}", messages::LOW_BALANCE_TITLE),
        LOW_BALANCE,
    ))];
    lines.extend(warnings.iter().map(|w| {
        Line::from(Span::styled(
            format!("   {}", w.text(app.today)),
            Style::new().fg(Color::Red),
        ))
    }));
    lines
}

/// Draws the Lookahead page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.lookahead;
    // At most MAX_DAYS + 1 rows, so building on each draw is cheap and always
    // reflects the latest data, date and applied days.
    let table = Lookahead::build(
        &app.data.accounts,
        &app.data.transactions,
        app.today,
        page.days,
    );
    let limits = &app.data.low_balance_limits;
    let warnings = warning_lines(&table.warnings(limits), app);
    let warnings_height = u16::try_from(warnings.len()).unwrap_or(u16::MAX);
    let [top_area, warnings_area, grid_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(warnings_height),
        Constraint::Fill(1),
    ])
    .areas(area);
    render_days_input(app, frame, top_area);
    frame.render_widget(Paragraph::new(warnings), warnings_area);

    // Show as many account columns as fit, starting at the scrolled-to one.
    let spare = grid_area.width.saturating_sub(2 + DATE_WIDTH + 1);
    let fit = usize::from((spare / (MONEY_WIDTH + 1)).max(1));
    let first = page.column.min(table.accounts.len().saturating_sub(1));
    let last = (first + fit).min(table.accounts.len());
    let shown = first..last;

    let mut header = vec![Cell::from("Date")];
    header.extend(table.accounts[shown.clone()].iter().map(|account| {
        let name = truncate(&account.name, usize::from(MONEY_WIDTH));
        Cell::from(Line::from(name).right_aligned())
    }));

    let rows = table.rows.iter().enumerate().map(|(r, row)| {
        let mut cells = vec![Cell::from(format_date(row.date))];
        cells.extend(shown.clone().map(|c| {
            let balance = row.balances[c];
            if table.is_low(r, c, limits) {
                Cell::from(
                    Line::from(Span::styled(balance.to_string(), LOW_BALANCE)).right_aligned(),
                )
            } else {
                money_cell(balance)
            }
        }));
        Row::new(cells)
    });

    let mut widths = vec![Constraint::Length(DATE_WIDTH)];
    widths.extend((first..last).map(|_| Constraint::Length(MONEY_WIDTH)));

    let mut title = format!(
        "Balances for the next {} days ({} accounts)",
        page.days,
        table.accounts.len()
    );
    if first > 0 {
        title.push_str(" ◀");
    }
    if last < table.accounts.len() {
        title.push_str(" ▶");
    }
    let widget = Table::new(rows, widths)
        .header(Row::new(header).style(Style::new().add_modifier(Modifier::BOLD)))
        .row_highlight_style(SELECTED)
        .block(panel(&title, true));
    let selected = page.row.min(table.rows.len().saturating_sub(1));
    let mut state =
        TableState::default().with_selected((!table.rows.is_empty()).then_some(selected));
    frame.render_stateful_widget(widget, grid_area, &mut state);

    if table.accounts.is_empty() {
        let inner = grid_area.inner(ratatui::layout::Margin::new(2, 2));
        render_empty(frame, inner, empty::tracked_accounts(&app.data), None);
    }
}

/// The "Days" input, with the cursor at its end, and a key hint.
fn render_days_input(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.lookahead;
    let label = Span::styled(
        " Days: ",
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
    );
    let value = Span::styled(
        page.input.as_str(),
        Style::new().add_modifier(Modifier::UNDERLINED),
    );
    let cursor_x = label.width() + value.width();
    let mut spans = vec![label, value];
    if page.is_pending() {
        spans.push(Span::styled(
            format!("  (showing {}; Enter to apply)", page.days),
            Style::new().fg(Color::DarkGray),
        ));
    }
    spans.push(Span::styled(
        format!("   1-{MAX_DAYS} · type digits · Enter apply · Esc undo · ←→ accounts"),
        Style::new().fg(Color::DarkGray),
    ));
    if let Ok(x) = u16::try_from(cursor_x) {
        frame.set_cursor_position((area.x + x, area.y));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}
