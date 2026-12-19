//! Repeats page: a table of repeats with the repeat edit form, and the
//! suggested repeats under the table while there are some.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, List, ListState, Paragraph, Row, Table, TableState, Wrap};
use txn_core::{RepeatColumn, RepeatSuggestion, empty, messages};

use crate::app::App;
use crate::pages::repeats::RepeatsPage;
use crate::ui::form::{render_form, wrap_words};
use crate::ui::{SELECTED, money_cell, panel, render_empty};

/// Draws the Repeats page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [table_area, form_area] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(46)]).areas(area);
    let page = &app.repeats;
    let suggestions = app.data.repeat_suggestions(app.today);
    let on_suggestions = page.suggestions_focused(&app.data, app.today);
    let active = page.editor.is_none();
    if suggestions.is_empty() {
        render_table(app, frame, table_area, active);
    } else {
        let height = suggestions_height(&suggestions, table_area);
        let [table_area, suggestions_area] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(height)]).areas(table_area);
        render_table(app, frame, table_area, active && !on_suggestions);
        render_suggestions(
            frame,
            suggestions_area,
            page,
            &suggestions,
            active && on_suggestions,
        );
    }

    if let Some(editor) = &page.editor {
        render_form(frame, form_area, editor, &app.data, app.today, true);
    } else {
        let mut lines = vec![
            Line::from("←/→ s  sort by a column"),
            Line::from("e      edit selected repeat"),
            Line::from("d      delete selected repeat"),
        ];
        if !suggestions.is_empty() {
            lines.push(Line::from("Tab    suggested repeats"));
        }
        lines.extend([
            Line::default(),
            Line::from("Editing replaces the repeat's upcoming"),
            Line::from("transactions; past ones and ones you"),
            Line::from("edited on their own stay. Deleting"),
            Line::from("removes the upcoming ones."),
            Line::default(),
            Line::from("New repeats are made on the Entry page."),
        ]);
        let help = Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(panel("Repeat", false));
        frame.render_widget(help, form_area);
    }
}

/// Rows of the suggestions panel in a column of `area`: borders, the
/// wrapped hint, the key line and one row per suggestion, at most half the
/// column (but at least 6 rows, so a suggestion always shows).
fn suggestions_height(suggestions: &[RepeatSuggestion], area: Rect) -> u16 {
    let hint = wrap_words(
        messages::SUGGESTIONS_HINT,
        usize::from(area.width.saturating_sub(2)),
    );
    let wanted = 2 + hint.len() + 1 + suggestions.len();
    let most = usize::from(area.height / 2).max(6);
    u16::try_from(wanted.min(most)).unwrap_or(u16::MAX)
}

/// The "Suggested repeats" panel: the hint, the keys for the selected
/// suggestion and one [`messages::describe_suggestion`] line each.
fn render_suggestions(
    frame: &mut Frame,
    area: Rect,
    page: &RepeatsPage,
    suggestions: &[RepeatSuggestion],
    active: bool,
) {
    let block = panel(
        &format!("{} ({})", messages::SUGGESTIONS_TITLE, suggestions.len()),
        active,
    );
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let dim = Style::new().fg(Color::DarkGray);
    let hint: Vec<Line> = wrap_words(messages::SUGGESTIONS_HINT, usize::from(inner.width))
        .into_iter()
        .map(|row| Line::from(Span::styled(row, dim)))
        .collect();
    let hint_rows = u16::try_from(hint.len()).unwrap_or(u16::MAX);
    let [hint_area, keys_area, list_area] = Layout::vertical([
        Constraint::Length(hint_rows),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(inner);
    frame.render_widget(Paragraph::new(hint), hint_area);
    let keys = format!(
        "m {} · x {}",
        messages::MAKE_REPEAT_BUTTON,
        messages::DISMISS_SUGGESTION_BUTTON
    );
    frame.render_widget(Paragraph::new(Span::styled(keys, dim)), keys_area);
    let list = List::new(suggestions.iter().map(messages::describe_suggestion))
        .highlight_style(if active { SELECTED } else { Style::new() });
    let mut state = ListState::default().with_selected(Some(page.suggestion));
    frame.render_stateful_widget(list, list_area, &mut state);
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
