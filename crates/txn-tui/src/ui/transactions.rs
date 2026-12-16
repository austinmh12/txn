//! Transactions page: filter bar, sortable table and edit dialog.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Row, TableState, Wrap};
use txn_core::{SortColumn, empty, messages, total};

use crate::app::App;
use crate::fields::SUGGESTION_LIMIT;
use crate::pages::transactions::{TransactionsPage, TxnFocus};
use crate::text::parse_date;
use crate::ui::form::{SAVE_HINT_ROWS, render_form};
use crate::ui::{RenameKind, panel, popup, render_empty, render_rename, transaction_table};

/// Draws the Transactions page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.transactions;
    let [filter_area, table_area] =
        Layout::vertical([Constraint::Length(3), Constraint::Fill(1)]).areas(area);
    render_filters(app, frame, filter_area);

    let rows = page.rows(&app.data);
    let table_active = page.focus == TxnFocus::Table && page.editor.is_none();
    let title = format!("Transactions · {} shown · {}", rows.len(), total(&rows));
    let table = transaction_table(
        &rows,
        Some(header(page, table_active)),
        &title,
        table_active,
    );
    let mut state =
        TableState::default().with_selected((!rows.is_empty()).then_some(page.selected));
    frame.render_stateful_widget(table, table_area, &mut state);
    if rows.is_empty() {
        let clear = (!app.data.transactions.is_empty()).then_some(CLEAR_FILTER);
        render_empty(
            frame,
            table_area.inner(Margin::new(2, 2)),
            empty::transactions(&app.data),
            clear,
        );
    }

    if let Some(editor) = &page.editor {
        let label = page.apply_label(&app.data);
        let extra = if label.is_some() { BULK_ROWS } else { 0 };
        // The note that the transaction is part of a repeat may wrap.
        let note = if editor.part_of.is_some() {
            NOTE_ROWS
        } else {
            0
        };
        let height =
            u16::try_from(editor_height(SUGGESTION_LIMIT)).unwrap_or(u16::MAX) + extra + note;
        let dialog = popup(area, 64, height);
        frame.render_widget(Clear, dialog);
        let [form_area, bulk_area] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(extra)]).areas(dialog);
        render_form(frame, form_area, editor, &app.data, app.today, true);
        if let Some(label) = label {
            render_apply_to_matching(page, &label, frame, bulk_area);
        }
    }
    if let Some(dialog) = &page.rename {
        let preview = (!dialog.rename.pattern.trim().is_empty()).then(|| {
            dialog
                .rename
                .preview(&app.data.transactions)
                .map(|preview| preview.note())
                .map_err(|error| txn_core::messages::capitalise(&error.to_string()))
        });
        render_rename(frame, area, RenameKind::Descriptions, dialog, preview);
    }
}

/// How to clear a filter that hides every transaction.
const CLEAR_FILTER: &str = "Press / for the filters (Ctrl+U clears a box).";

/// Rows under the edit dialog for the "apply to matching" option.
const BULK_ROWS: u16 = 6;

/// Rows the "part of a repeat" note takes in the edit dialog.
const NOTE_ROWS: u16 = 2;

/// `[x] Also apply to N other transactions…` with what it copies, and the
/// "Only this and later ones" box under it (dimmed until the first is ticked).
fn render_apply_to_matching(page: &TransactionsPage, label: &str, frame: &mut Frame, area: Rect) {
    let ticked = page.apply_to_matching;
    let check = |on: bool| if on { "[x]" } else { "[ ]" };
    let style = if ticked {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::new()
    };
    let later_style = if !ticked {
        Style::new().fg(Color::DarkGray)
    } else if page.only_this_and_later {
        style
    } else {
        Style::new()
    };
    let lines = vec![
        Line::from(Span::styled(format!("{} {label}", check(ticked)), style)),
        Line::from(Span::styled(
            "    Ctrl+B · copies description, category and account changes",
            Style::new().fg(Color::DarkGray),
        )),
        Line::from(Span::styled(
            format!(
                "    {} {}  (Ctrl+L)",
                check(page.only_this_and_later),
                messages::ONLY_THIS_AND_LATER
            ),
            later_style,
        )),
    ];
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().border_style(Style::new().fg(Color::Cyan))),
        area,
    );
}

/// Rows needed by the edit dialog: 7 fields, a spacer, the save hint,
/// borders and room for the suggestion list.
fn editor_height(suggestions: usize) -> usize {
    7 + 1 + SAVE_HINT_ROWS + 2 + suggestions
}

/// Column headers with the sort arrow; the column under the ←/→ cursor is
/// underlined.
fn header(page: &TransactionsPage, active: bool) -> Row<'static> {
    let cursor = page.cursor_column();
    let cells = SortColumn::ALL.map(|column| {
        let mut label = column.label().to_owned();
        if column == page.view.sort {
            label.push(' ');
            label.push_str(page.view.direction.indicator());
        }
        let mut style = Style::new().add_modifier(Modifier::BOLD);
        if column == cursor {
            style = style.add_modifier(Modifier::UNDERLINED);
            if active {
                style = style.fg(Color::Yellow);
            }
        }
        let line = Line::from(Span::styled(label, style));
        if column == SortColumn::Amount {
            line.right_aligned()
        } else {
            line
        }
    });
    Row::new(cells)
}

fn render_filters(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.transactions;
    let filter = &page.view.filter;
    let category = filter
        .category_id
        .and_then(|id| app.data.categories.iter().find(|c| c.id == id))
        .map_or("All", |c| c.name.as_str());
    let account = filter
        .account_id
        .and_then(|id| app.data.accounts.iter().find(|a| a.id == id))
        .map_or("All", |a| a.name.as_str());

    let mut spans = Vec::new();
    let mut cursor_x = None;
    for focus in TxnFocus::FILTERS {
        let (value, valid) = match focus {
            TxnFocus::Text | TxnFocus::Table => (filter.text.as_str(), filter.text_is_pattern()),
            TxnFocus::Category => (category, true),
            TxnFocus::Account => (account, true),
            TxnFocus::DateFrom => (page.date_from.as_str(), date_ok(&page.date_from)),
            TxnFocus::DateTo => (page.date_to.as_str(), date_ok(&page.date_to)),
        };
        let focused = page.focus == focus && page.editor.is_none() && page.rename.is_none();
        let label_style = if focused {
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(Color::Gray)
        };
        let mut value_style = Style::new().add_modifier(Modifier::UNDERLINED);
        if !valid {
            value_style = value_style.fg(Color::Red);
        }
        let shown = match focus {
            TxnFocus::Category | TxnFocus::Account if focused => format!("◀ {value} ▶"),
            _ if value.is_empty() => " ".repeat(8),
            _ => value.to_owned(),
        };
        spans.push(Span::styled(format!("{}: ", focus.label()), label_style));
        if focused
            && matches!(
                focus,
                TxnFocus::Text | TxnFocus::DateFrom | TxnFocus::DateTo
            )
        {
            let before: usize = spans.iter().map(Span::width).sum();
            cursor_x = Some(before + Span::raw(value).width());
        }
        spans.push(Span::styled(shown, value_style));
        spans.push(Span::raw("   "));
    }
    let block = panel("Filter (/)", page.focus != TxnFocus::Table);
    let inner = block.inner(area);
    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
    if let Some(x) = cursor_x {
        let x = u16::try_from(x).unwrap_or(u16::MAX);
        if x < inner.width {
            frame.set_cursor_position((inner.x + x, inner.y));
        }
    }
}

/// Blank or a parseable date.
fn date_ok(text: &str) -> bool {
    text.trim().is_empty() || parse_date(text).is_some()
}
