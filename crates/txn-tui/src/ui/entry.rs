//! Entry page: form, balances, today's and upcoming transactions.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};
use txn_core::{Money, empty, format_date, messages, total};

use crate::app::App;
use crate::editor::{Field, FormEditor};
use crate::ui::form::{render_form, wrap_words};
use crate::ui::{money_cell, money_style, panel, render_empty, transaction_table};

/// Rows of the balance check panel.
const CHECK_ROWS: u16 = 13;

/// Columns taken by the focus marker and a label in the check panel.
const CHECK_LABEL: usize = 11;

/// Draws the Entry page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [form_area, balances_area, lists_area] = Layout::horizontal([
        Constraint::Length(44),
        Constraint::Length(32),
        Constraint::Fill(1),
    ])
    .areas(area);
    render_form(frame, form_area, &app.entry, &app.data, app.today, true);
    let [balances_area, check_area] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(CHECK_ROWS)])
            .areas(balances_area);
    render_balances(app, frame, balances_area);
    render_check(app, frame, check_area);

    let [day_area, upcoming_area] =
        Layout::vertical([Constraint::Fill(1), Constraint::Fill(1)]).areas(lists_area);
    let date = app.entry.form.date;
    let on_day = app.data.transactions_on(date);
    let heading = if date == app.today {
        "Today's Transactions".to_owned()
    } else {
        format!("Transactions on {}", format_date(date))
    };
    let title = format!("{heading} · {}", total(&on_day));
    frame.render_widget(transaction_table(&on_day, None, &title, false), day_area);
    if on_day.is_empty() {
        render_empty(
            frame,
            day_area.inner(Margin::new(2, 2)),
            empty::on_date(),
            None,
        );
    }

    let days = app.preferences.upcoming_days;
    let later = app.data.upcoming(app.today, days);
    let title = format!("{} · {}", messages::upcoming_heading(days), total(&later));
    frame.render_widget(
        transaction_table(&later, None, &title, false),
        upcoming_area,
    );
    if later.is_empty() {
        render_empty(
            frame,
            upcoming_area.inner(Margin::new(2, 2)),
            empty::upcoming(),
            None,
        );
    }
}

/// The balance check: an account and expected amount, compared with the
/// account's balance at the end of the form's date.
fn render_check(app: &App, frame: &mut Frame, area: Rect) {
    let editor = &app.entry;
    let focused = matches!(editor.focus, Field::CheckAccount | Field::CheckAmount);
    let block = panel("Check Balance", focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line> = Vec::new();
    let mut cursor = None;
    for field in [Field::CheckAccount, Field::CheckAmount] {
        let value = editor.value(field);
        let is_focused = editor.focus == field;
        if is_focused {
            cursor = Some((CHECK_LABEL + Span::raw(value).width(), lines.len()));
        }
        let (marker, style) = if is_focused {
            (
                "▸ ",
                Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            )
        } else {
            ("  ", Style::new().fg(Color::Gray))
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{marker}{:<9}", field.label()), style),
            Span::raw(value.to_owned()),
        ]));
        if is_focused {
            for (i, name) in editor.suggestions(&app.data).iter().enumerate() {
                let style = if i == editor.highlighted {
                    Style::new().add_modifier(Modifier::REVERSED)
                } else {
                    Style::new().fg(Color::Cyan)
                };
                lines.push(Line::from(vec![
                    Span::raw(" ".repeat(CHECK_LABEL)),
                    Span::styled(format!("› {name}"), style),
                ]));
            }
        }
    }
    lines.push(Line::default());
    let date = editor.form.date;
    if let Some(found) = editor
        .check
        .compare(&app.data.accounts, &app.data.transactions, date)
    {
        lines.push(Line::from(vec![
            Span::styled(format!("  {:<9}", "Balance"), Style::new().fg(Color::Gray)),
            Span::styled(found.balance.to_string(), money_style(found.balance)),
        ]));
        let style = if found.difference == Money::ZERO {
            Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        };
        lines.push(Line::from(vec![
            Span::styled(format!("  {:<9}", "Diff"), Style::new().fg(Color::Gray)),
            Span::styled(signed(found.difference), style),
        ]));
        let width = usize::from(inner.width).saturating_sub(2).max(10);
        lines.extend(wrap_words(&found.note(), width).into_iter().map(|part| {
            Line::from(Span::styled(
                format!("  {part}"),
                Style::new().fg(Color::DarkGray),
            ))
        }));
    } else {
        let text = format!(
            "Pick an account and type its balance to compare with {}",
            format_date(date)
        );
        let width = usize::from(inner.width).saturating_sub(2).max(10);
        lines.extend(wrap_words(&text, width).into_iter().map(|part| {
            Line::from(Span::styled(
                format!("  {part}"),
                Style::new().fg(Color::DarkGray),
            ))
        }));
    }
    frame.render_widget(Paragraph::new(lines), inner);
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

/// `+$5.00`, `-$5.00` or `$0.00`.
fn signed(amount: Money) -> String {
    if amount.is_positive() {
        format!("+{amount}")
    } else {
        amount.to_string()
    }
}

/// Tracked-account balances at the end of today, then their total.
fn render_balances(app: &App, frame: &mut Frame, area: Rect) {
    let sheet = &app.balances;
    let Some(today) = sheet.rows.first().filter(|_| !sheet.accounts.is_empty()) else {
        frame.render_widget(panel("Balances", false), area);
        render_empty(
            frame,
            area.inner(Margin::new(2, 1)),
            empty::tracked_accounts(&app.data),
            None,
        );
        return;
    };
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let rows = sheet
        .accounts
        .iter()
        .zip(&today.balances)
        .map(|(account, balance)| {
            Row::new([Cell::from(account.name.as_str()), money_cell(*balance)])
        })
        .chain(std::iter::once(
            Row::new([Cell::from("Total"), money_cell(today.total)])
                .style(bold)
                .top_margin(1),
        ));
    let table = Table::new(rows, [Constraint::Fill(1), Constraint::Length(14)])
        .block(panel("Balances", false));
    frame.render_widget(table, area);
}
