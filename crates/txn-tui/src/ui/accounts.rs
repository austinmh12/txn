//! Accounts page: per-day balance grid.

use std::borrow::Cow;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Clear, Paragraph, Row, Table, TableState, Wrap};

use txn_core::{empty, format_date, messages};

use crate::app::App;
use crate::fields::name_suggestions;
use crate::pages::low_balance::LowBalanceDialog;
use crate::pages::reconcile::{ReconcileDialog, ReconcileField, ReconcileList};
use crate::ui::{
    RenameKind, SELECTED, money_cell, panel, popup, render_empty, render_prompt, render_rename,
};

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
        render_empty(frame, inner, empty::balances_by_day(&app.data), None);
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
                    &app.data.repeats,
                )
                .map(|preview| preview.note())
                .map_err(|error| txn_core::messages::capitalise(&error.to_string()))
        });
        render_rename(frame, area, RenameKind::Accounts, dialog, preview);
    }
    if let Some(dialog) = &page.reconcile {
        render_reconcile(app, frame, area, dialog);
    }
    if let Some(dialog) = &page.low_balance {
        render_low_balance(frame, area, dialog);
    }
}

/// The Low balance dialog: the "Warn below" box, its hint and, for an
/// untracked account, why it never warns.
fn render_low_balance(frame: &mut Frame, area: Rect, dialog: &LowBalanceDialog) {
    const LABEL: usize = 12;
    let rect = popup(area, 64, 9);
    frame.render_widget(Clear, rect);
    let block = panel(&messages::low_balance_title(&dialog.account.name), true);
    let inner = block.inner(rect);
    let hint = Style::new().fg(Color::DarkGray);
    let mut lines = vec![
        Line::from(vec![
            Span::raw(format!("{:<LABEL$}", messages::LOW_BALANCE_LIMIT_LABEL)),
            Span::styled(
                format!("{:<12}", dialog.form.limit),
                Style::new().add_modifier(Modifier::UNDERLINED),
            ),
        ]),
        Line::from(Span::styled(messages::LOW_BALANCE_LIMIT_HINT, hint)),
    ];
    if !dialog.account.tracked {
        lines.push(Line::from(Span::styled(
            messages::LOW_BALANCE_UNTRACKED,
            Style::new().fg(Color::Yellow),
        )));
    }
    lines.push(Line::from(Span::styled(
        "Enter/Ctrl+S save · blank = no warning · Esc close",
        hint,
    )));
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        rect,
    );
    let x = u16::try_from(dialog.form.limit.chars().count() + LABEL).unwrap_or(u16::MAX);
    if x < inner.width {
        frame.set_cursor_position((inner.x + x, inner.y));
    }
}

/// Columns taken by the focus marker and a label in the Reconcile dialog's
/// first step.
const RECONCILE_LABEL: usize = 20;

/// The Reconcile dialog (step 1 inputs, or step 2's list with the live
/// footer and Finish).
fn render_reconcile(app: &App, frame: &mut Frame, area: Rect, dialog: &ReconcileDialog) {
    match &dialog.list {
        None => render_reconcile_form(app, frame, area, dialog),
        Some(list) => render_reconcile_list(frame, area, list),
    }
}

fn render_reconcile_form(app: &App, frame: &mut Frame, area: Rect, dialog: &ReconcileDialog) {
    let popup_area = popup(area, 80, 14);
    frame.render_widget(Clear, popup_area);
    let block = panel(messages::RECONCILE_TITLE, true);
    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let grey = Style::new().fg(Color::DarkGray);
    let tracked: Vec<_> = app
        .data
        .accounts
        .iter()
        .filter(|a| a.tracked)
        .cloned()
        .collect();
    let mut lines: Vec<Line> = Vec::new();
    let mut cursor = None;
    let inputs = [
        (
            ReconcileField::Account,
            messages::RECONCILE_ACCOUNT_LABEL,
            dialog.form.account.as_str(),
        ),
        (
            ReconcileField::Date,
            messages::STATEMENT_DATE_LABEL,
            dialog.date_input.text(),
        ),
        (
            ReconcileField::Balance,
            messages::STATEMENT_BALANCE_LABEL,
            dialog.form.statement_balance.as_str(),
        ),
    ];
    for (field, label, value) in inputs {
        let focused = dialog.focus == field;
        if focused {
            cursor = Some((RECONCILE_LABEL + Span::raw(value).width(), lines.len()));
        }
        let (marker, style) = if focused {
            (
                "▸ ",
                Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            )
        } else {
            ("  ", Style::new().fg(Color::Gray))
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{marker}{label:<18}"), style),
            Span::raw(value),
        ]));
        if focused && field == ReconcileField::Account {
            lines.extend(
                name_suggestions(&tracked, value)
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let style = if i == dialog.highlighted {
                            Style::new().add_modifier(Modifier::REVERSED)
                        } else {
                            Style::new().fg(Color::Cyan)
                        };
                        Line::from(vec![
                            Span::raw(" ".repeat(RECONCILE_LABEL)),
                            Span::styled(format!("› {name}"), style),
                        ])
                    }),
            );
        }
    }
    lines.push(Line::from(Span::styled(
        format!("  {}", messages::RECONCILE_SIGN_HINT),
        grey,
    )));
    if let Some(last) = dialog.form.last_reconciled(&app.data) {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(format!("  {last}"), grey)));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    if let Some((x, y)) = cursor {
        let (x, y) = (
            u16::try_from(x).unwrap_or(u16::MAX),
            u16::try_from(y).unwrap_or(u16::MAX),
        );
        if x < inner.width && y < inner.height {
            frame.set_cursor_position((inner.x + x, inner.y + y));
        }
    }
}

fn render_reconcile_list(frame: &mut Frame, area: Rect, list: &ReconcileList) {
    let reconcile = &list.reconcile;
    let popup_area = popup(area, 100, area.height);
    frame.render_widget(Clear, popup_area);
    let title = format!(
        "{} {} to {}",
        messages::RECONCILE_TITLE,
        reconcile.account().name,
        format_date(reconcile.statement_date())
    );
    let block = panel(&title, true);
    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);
    let [table_area, footer_area, buttons_area, hint_area] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inner);

    if let Some(note) = reconcile.empty_note() {
        frame.render_widget(Paragraph::new(note), table_area);
    } else {
        let rows = reconcile.rows().iter().map(|row| {
            let mark = if reconcile.is_ticked(row.id) {
                "[x]"
            } else {
                "[ ]"
            };
            Row::new([
                Cell::from(mark),
                Cell::from(format_date(row.date)),
                Cell::from(row.memo.as_str()),
                Cell::from(row.other_account.as_str()),
                money_cell(row.amount),
            ])
        });
        let table = Table::new(
            rows,
            [
                Constraint::Length(3),
                Constraint::Length(DATE_WIDTH),
                Constraint::Fill(2),
                Constraint::Fill(1),
                Constraint::Length(MONEY_WIDTH),
            ],
        )
        .header(
            Row::new(["", "Date", "Description", "Other account", ""])
                .style(Style::new().add_modifier(Modifier::BOLD)),
        )
        .row_highlight_style(SELECTED);
        let mut state =
            TableState::default().with_selected((!list.on_finish).then_some(list.selected));
        frame.render_stateful_widget(table, table_area, &mut state);
    }

    let footer_style = if reconcile.can_finish() {
        Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)
    } else {
        Style::new().add_modifier(Modifier::BOLD)
    };
    frame.render_widget(
        Paragraph::new(Span::styled(reconcile.footer(), footer_style)),
        footer_area,
    );

    let grey = Style::new().fg(Color::DarkGray);
    let finish_style = if reconcile.can_finish() {
        Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)
    } else {
        grey
    };
    let finish_style = if list.on_finish {
        finish_style.add_modifier(Modifier::REVERSED)
    } else {
        finish_style
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                format!("[ a {} ]", messages::TICK_ALL),
                Style::new().fg(Color::Gray),
            ),
            Span::raw("  "),
            Span::styled(
                format!("[ A {} ]", messages::UNTICK_ALL),
                Style::new().fg(Color::Gray),
            ),
            Span::raw("  "),
            Span::styled(format!("[ {} ]", messages::RECONCILE_FINISH), finish_style),
        ])),
        buttons_area,
    );
    if let Some(hint) = reconcile.finish_hint() {
        frame.render_widget(Paragraph::new(Span::styled(hint, grey)), hint_area);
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
    top.push(Span::raw(format!("   c: {}", messages::RECONCILE_BUTTON)));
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
