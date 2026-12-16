//! Repeats page: a table of repeats with the repeat edit form.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState, Wrap};
use txn_core::{RepeatColumn, empty};

use crate::app::App;
use crate::pages::repeats::RepeatsPage;
use crate::ui::form::render_form;
use crate::ui::{SELECTED, money_cell, panel, render_empty};

/// Draws the Repeats page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [table_area, form_area] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(46)]).areas(area);
    let page = &app.repeats;
    let active = page.editor.is_none();
    render_table(app, frame, table_area, active);

    if let Some(editor) = &page.editor {
        render_form(frame, form_area, editor, &app.data, app.today, true);
    } else {
        let help = Paragraph::new(vec![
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
    }
}

/// The Repeats table: Memo, Amount, Category, From, To, Every, Next, Until.
fn render_table(app: &App, frame: &mut Frame, area: Rect, active: bool) {
    let page = &app.repeats;
    let repeats = page.rows(&app.data, app.today);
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
    .header(header(page, active))
    .row_highlight_style(if active { SELECTED } else { Style::new() })
    .block(panel(
        &format!("Repeats ({})", app.data.repeats.len()),
        active,
    ));
    let mut state = TableState::default()
        .with_selected((!app.data.repeats.is_empty()).then_some(page.selected));
    frame.render_stateful_widget(table, area, &mut state);
    if app.data.repeats.is_empty() {
        render_empty(frame, area.inner(Margin::new(2, 2)), empty::repeats(), None);
    }
}

/// Column headers with the sort arrow; the column under the ←/→ cursor is
/// underlined.
fn header(page: &RepeatsPage, active: bool) -> Row<'static> {
    let cursor = page.cursor_column();
    Row::new(RepeatColumn::ALL.map(|column| {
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
        if column == RepeatColumn::Amount {
            line.right_aligned()
        } else {
            line
        }
    }))
}
