//! Bills page: table of bills and the bill form.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};
use txn_core::BillColumn;

use crate::app::App;
use crate::pages::bills::BillsPage;
use crate::ui::form::render_form;
use crate::ui::{SELECTED, money_cell, panel};

/// Draws the Bills page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [table_area, form_area] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(46)]).areas(area);
    let page = &app.bills;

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
    .header(header(page, active))
    .row_highlight_style(if active { SELECTED } else { Style::new() })
    .block(panel(&format!("Bills ({})", app.data.bills.len()), active));
    let mut state =
        TableState::default().with_selected((!app.data.bills.is_empty()).then_some(page.selected));
    frame.render_stateful_widget(table, table_area, &mut state);

    if let Some(editor) = &page.editor {
        render_form(frame, form_area, editor, &app.data, true);
    } else {
        let help = Paragraph::new(vec![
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
