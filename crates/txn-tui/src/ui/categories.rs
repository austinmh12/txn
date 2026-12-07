//! Categories page: category list and the add/rename prompt.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};

use crate::app::App;
use crate::ui::{SELECTED, panel, render_filter, render_prompt};

/// Draws the Categories page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [list_area, help_area] =
        Layout::horizontal([Constraint::Length(48), Constraint::Fill(1)]).areas(area);
    let page = &app.categories;
    let categories = page.rows(&app.data);
    let [filter_area, list_area] =
        Layout::vertical([Constraint::Length(3), Constraint::Fill(1)]).areas(list_area);
    render_filter(frame, filter_area, &page.filter);

    let rows = categories.iter().map(|category| {
        let mut spans = vec![Span::raw(category.name.as_str())];
        if category.is_protected {
            spans.push(Span::styled(" [locked]", Style::new().fg(Color::DarkGray)));
        }
        Row::new([Cell::from(Line::from(spans))])
    });
    let table = Table::new(rows, [Constraint::Fill(1)])
        .row_highlight_style(SELECTED)
        .block(panel(
            &format!("Categories ({})", categories.len()),
            !page.filter.editing,
        ));
    let mut state =
        TableState::default().with_selected((!categories.is_empty()).then_some(page.selected));
    frame.render_stateful_widget(table, list_area, &mut state);

    let help = Paragraph::new(vec![
        Line::from("/      filter by name (Enter/Esc to stop)"),
        Line::from("n      add a category"),
        Line::from("r      rename selected category"),
        Line::from("d      delete selected category"),
        Line::default(),
        Line::from("Deleting a category moves its transactions"),
        Line::from("and bills to \"Other\". \"Other\" and \"Start\""),
        Line::from("are locked; \"Start\" is for starting balances"),
        Line::from("and is left off the Details page."),
    ])
    .block(panel("Help", false));
    frame.render_widget(help, help_area);

    if let Some(prompt) = &page.prompt {
        let title = if prompt.target.is_some() {
            "Rename Category"
        } else {
            "New Category"
        };
        render_prompt(frame, area, title, &prompt.text);
    }
}
