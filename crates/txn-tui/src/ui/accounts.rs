//! Accounts page: per-day balance grid.

use std::borrow::Cow;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};

use txn_core::format_date;

use crate::app::App;
use crate::ui::{RenameKind, SELECTED, money_cell, panel, render_prompt, render_rename};

/// Width of the date column.
pub(super) const DATE_WIDTH: u16 = 10;
/// Width of each balance column.
pub(super) const MONEY_WIDTH: u16 = 14;

/// Draws the Accounts page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [top_area, grid_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area);
    let page = &app.accounts;
    let sheet = &page.sheet;
    render_top_line(app, frame, top_area);

    // Show as many account columns as fit, scrolled so the selected one is visible.
    let spare = grid_area
        .width
        .saturating_sub(2 + DATE_WIDTH + MONEY_WIDTH + 2);
    let fit = usize::from((spare / (MONEY_WIDTH + 1)).max(1));
    let first = page.column.saturating_sub(fit - 1);
    let last = (first + fit).min(sheet.accounts.len());
    let shown = first..last;

    let mut header = vec![Cell::from("Date")];
    header.extend(
        sheet.accounts[shown.clone()]
            .iter()
            .enumerate()
            .map(|(i, account)| {
                let mut style = Style::new().add_modifier(Modifier::BOLD);
                if !account.tracked {
                    style = style.fg(Color::DarkGray).add_modifier(Modifier::ITALIC);
                }
                if first + i == page.column {
                    style = style.add_modifier(Modifier::REVERSED);
                }
                let name = truncate(&account.name, usize::from(MONEY_WIDTH));
                Cell::from(Line::from(name).right_aligned()).style(style)
            }),
    );
    header.push(Cell::from(Line::from("Total").right_aligned()));

    let rows = sheet.rows.iter().map(|row| {
        let mut cells = vec![Cell::from(format_date(row.date))];
        cells.extend(row.balances[shown.clone()].iter().map(|b| money_cell(*b)));
        cells.push(money_cell(row.total).style(Style::new().add_modifier(Modifier::BOLD)));
        Row::new(cells)
    });

    let mut widths = vec![Constraint::Length(DATE_WIDTH)];
    widths.extend(shown.clone().map(|_| Constraint::Length(MONEY_WIDTH)));
    widths.push(Constraint::Length(MONEY_WIDTH));

    let mut title = format!("Balances by day ({} accounts)", sheet.accounts.len());
    if first > 0 {
        title.push_str(" ◀");
    }
    if last < sheet.accounts.len() {
        title.push_str(" ▶");
    }
    let table = Table::new(rows, widths)
        .header(Row::new(header).style(Style::new().add_modifier(Modifier::BOLD)))
        .row_highlight_style(SELECTED)
        .block(panel(&title, page.prompt.is_none()));
    let mut state =
        TableState::default().with_selected((!sheet.rows.is_empty()).then_some(page.row));
    frame.render_stateful_widget(table, grid_area, &mut state);

    if sheet.rows.is_empty() {
        let inner = grid_area.inner(ratatui::layout::Margin::new(2, 2));
        frame.render_widget(Paragraph::new("No transactions yet."), inner);
    }

    if let Some(prompt) = &page.prompt {
        render_prompt(frame, area, "Rename Account", &prompt.text);
    }
    if let (Some(dialog), Some(rename)) = (&page.rename, page.account_rename()) {
        let preview = (!rename.pattern.trim().is_empty()).then(|| {
            rename
                .preview(
                    &app.data.accounts,
                    &app.data.transactions,
                    &app.data.bills,
                    &app.data.repeats,
                )
                .map(|preview| preview.note())
                .map_err(|error| txn_core::messages::capitalise(&error.to_string()))
        });
        render_rename(frame, area, RenameKind::Accounts, dialog, preview);
    }
}

/// The untracked toggle, name filter, Track all hint and selected account.
fn render_top_line(app: &App, frame: &mut Frame, top_area: Rect) {
    let page = &app.accounts;
    let check = if page.show_untracked { "[x]" } else { "[ ]" };
    let mut top = vec![Span::raw(format!(" {check} Show untracked (u)   "))];
    let filter_style = if page.filter.editing {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::Gray)
    };
    top.push(Span::styled("Filter (/): ", filter_style));
    top.push(Span::styled(
        if page.filter.text.is_empty() {
            "        ".to_owned()
        } else {
            page.filter.text.clone()
        },
        Style::new().add_modifier(Modifier::UNDERLINED),
    ));
    if page.filter.editing {
        let x: usize = top.iter().map(Span::width).sum::<usize>()
            - if page.filter.text.is_empty() { 8 } else { 0 };
        if let Ok(x) = u16::try_from(x) {
            frame.set_cursor_position((top_area.x + x, top_area.y));
        }
    }
    if let Some(change) = page.track_all(&app.data) {
        top.push(Span::raw(format!(
            "   T: {} ({})",
            change.label(),
            change.ids.len()
        )));
    }
    if let Some(account) = page.selected_account() {
        let state = if account.tracked {
            "tracked"
        } else {
            "untracked"
        };
        top.push(Span::raw("    Selected: "));
        top.push(Span::styled(
            account.name.as_str(),
            Style::new().add_modifier(Modifier::BOLD),
        ));
        top.push(Span::raw(format!(" ({state})")));
    }
    frame.render_widget(Paragraph::new(Line::from(top)), top_area);
}

/// `name` cut to `width` characters, ending in "…" when shortened.
pub(super) fn truncate(name: &str, width: usize) -> Cow<'_, str> {
    if name.chars().count() <= width {
        return Cow::Borrowed(name);
    }
    let mut short: String = name.chars().take(width.saturating_sub(1)).collect();
    short.push('…');
    Cow::Owned(short)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_keeps_short_name() {
        assert_eq!(truncate("Ally Savings", 14), "Ally Savings");
    }

    #[test]
    fn truncate_shortens_long_name_with_ellipsis() {
        assert_eq!(truncate("Empower Checking", 14), "Empower Check…");
    }
}
