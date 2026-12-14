//! Bills page: tables of bills and repeats, with the bill and repeat forms.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState, Wrap};
use txn_core::{BillColumn, RepeatColumn};

use crate::app::App;
use crate::pages::bills::{BillsFocus, BillsPage};
use crate::ui::form::render_form;
use crate::ui::{SELECTED, money_cell, panel};

/// Draws the Bills page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [left, form_area] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(46)]).areas(area);
    let [table_area, repeats_area] =
        Layout::vertical([Constraint::Fill(1), Constraint::Fill(1)]).areas(left);
    let page = &app.bills;
    let forms_closed = page.editor.is_none() && page.repeat_editor.is_none();

    let bills = page.rows(&app.data);
    let rows = bills.iter().map(|bill| {
        let name = |account: Option<&txn_core::Account>| {
            account.map(|a| a.name.clone()).unwrap_or_default()
        };
        Row::new([
            Cell::from(bill.memo.as_str()),
            money_cell(bill.amount),
            Cell::from(bill.category.name.as_str()),
            Cell::from(name(bill.from.as_ref())),
            Cell::from(name(bill.to.as_ref())),
        ])
    });
    let active = forms_closed && page.focus == BillsFocus::Bills;
    let table = Table::new(
        rows,
        [
            Constraint::Fill(2),
            Constraint::Length(12),
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Fill(1),
        ],
    )
    .header(header(page, active))
    .row_highlight_style(if active { SELECTED } else { Style::new() })
    .block(panel(&format!("Bills ({})", app.data.bills.len()), active));
    let mut state =
        TableState::default().with_selected((!app.data.bills.is_empty()).then_some(page.selected));
    frame.render_stateful_widget(table, table_area, &mut state);

    render_repeats(
        app,
        frame,
        repeats_area,
        forms_closed && page.focus == BillsFocus::Repeats,
    );

    if let Some(editor) = &page.editor {
        render_form(frame, form_area, editor, &app.data, app.today, true);
    } else if let Some(editor) = &page.repeat_editor {
        render_form(frame, form_area, editor, &app.data, app.today, true);
    } else if page.focus == BillsFocus::Repeats {
        let help = Paragraph::new(vec![
            Line::from("Tab    back to the bills"),
            Line::from("←/→ s  sort by a column"),
            Line::from("e      edit selected repeat"),
            Line::from("d      delete selected repeat"),
            Line::default(),
            Line::from("Editing replaces the repeat's upcoming"),
            Line::from("transactions; past ones and ones you"),
            Line::from("edited on their own stay. Deleting"),
            Line::from("removes the upcoming ones."),
            Line::default(),
            Line::from("New repeats are made on the Entry page."),
        ])
        .wrap(Wrap { trim: false })
        .block(panel("Repeat", false));
        frame.render_widget(help, form_area);
    } else {
        let help = Paragraph::new(vec![
            Line::from("Tab    go to the repeats"),
            Line::from("←/→ s  sort by a column"),
            Line::from("n      new bill"),
            Line::from("e      edit selected bill"),
            Line::from("d      delete selected bill"),
            Line::default(),
            Line::from("Typing a bill's memo on the Entry page"),
            Line::from("fills in its amount, category and accounts."),
        ])
        .block(panel("Bill", false));
        frame.render_widget(help, form_area);
    }
}

/// The Repeats table: Memo, Amount, Category, From, To, Every, Next, Until.
fn render_repeats(app: &App, frame: &mut Frame, area: Rect, active: bool) {
    let page = &app.bills;
    let repeats = page.repeat_rows(&app.data, app.today);
    let rows = repeats.iter().map(|repeat| {
        Row::new(RepeatColumn::ALL.map(|column| {
            if column == RepeatColumn::Amount {
                money_cell(repeat.amount)
            } else {
                Cell::from(column.cell(repeat, app.today))
            }
        }))
    });
    let table = Table::new(
        rows,
        [
            Constraint::Fill(2),
            Constraint::Length(12),
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Length(14),
            Constraint::Length(10),
            Constraint::Length(10),
        ],
    )
    .header(repeat_header(page, active))
    .row_highlight_style(if active { SELECTED } else { Style::new() })
    .block(panel(
        &format!("Repeats ({})", app.data.repeats.len()),
        active,
    ));
    let mut state = TableState::default()
        .with_selected((!app.data.repeats.is_empty()).then_some(page.repeat_selected));
    frame.render_stateful_widget(table, area, &mut state);
}

/// Repeats column headers with the sort arrow; the column under the ←/→
/// cursor is underlined.
fn repeat_header(page: &BillsPage, active: bool) -> Row<'static> {
    let cursor = page.repeat_cursor_column();
    Row::new(RepeatColumn::ALL.map(|column| {
        let mut label = column.label().to_owned();
        if column == page.repeat_view.sort {
            label.push(' ');
            label.push_str(page.repeat_view.direction.indicator());
        }
        let mut style = Style::new().add_modifier(Modifier::BOLD);
        if column == cursor {
            style = style.add_modifier(Modifier::UNDERLINED);
            if active {
                style = style.fg(Color::Yellow);
            }
        }
        let line = Line::from(Span::styled(label, style));
        if column == RepeatColumn::Amount {
            line.right_aligned()
        } else {
            line
        }
    }))
}

/// Column headers with the sort arrow; the column under the ←/→ cursor is
/// underlined.
fn header(page: &BillsPage, active: bool) -> Row<'static> {
    let cursor = page.cursor_column();
    Row::new(BillColumn::ALL.map(|column| {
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
        if column == BillColumn::Amount {
            line.right_aligned()
        } else {
            line
        }
    }))
}
