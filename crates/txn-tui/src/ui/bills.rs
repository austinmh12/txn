//! Bills page: table of bills and the bill form.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};

use crate::app::App;
use crate::ui::form::render_form;
use crate::ui::{SELECTED, header_row, money_cell, panel};

/// Draws the Bills page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [table_area, form_area] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(46)]).areas(area);
    let page = &app.bills;

    let rows = app.data.bills.iter().map(|bill| {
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
    let active = page.editor.is_none();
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
    .header(header_row(["Memo", "Amount", "Category", "From", "To"]))
    .row_highlight_style(if active { SELECTED } else { Style::new() })
    .block(panel(&format!("Bills ({})", app.data.bills.len()), active));
    let mut state =
        TableState::default().with_selected((!app.data.bills.is_empty()).then_some(page.selected));
    frame.render_stateful_widget(table, table_area, &mut state);

    if let Some(editor) = &page.editor {
        render_form(frame, form_area, editor, &app.data, true);
    } else {
        let help = Paragraph::new(vec![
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
