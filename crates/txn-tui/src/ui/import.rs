//! Import page: file path, default account, the current missing-account
//! question, the Import button, any problems, and a preview of the rows.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState, Wrap};
use txn_core::format_date;
use txn_core::import::{Filled, ImportSession, Side};
use txn_core::messages::plural;

use crate::app::App;
use crate::fields::name_suggestions;
use crate::pages::import::{ImportFocus, ImportPage, RowEditor, RowField};
use crate::ui::{RenameKind, SELECTED, header_row, panel, popup, render_rename};

/// Columns taken by the focus marker and a field label.
const LABEL_WIDTH: u16 = 14;
/// Most problem lines shown before "…and N more".
const PROBLEM_LIMIT: usize = 6;

/// Draws the Import page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.import;
    let problem_rows = if page.problems.is_empty() {
        0
    } else {
        u16::try_from(page.problems.len().min(PROBLEM_LIMIT + 1)).unwrap_or(0) + 1
    };
    let [form_area, problem_area, preview_area] = Layout::vertical([
        Constraint::Length(11),
        Constraint::Length(problem_rows),
        Constraint::Fill(1),
    ])
    .areas(area);

    render_form(app, frame, form_area);
    render_problems(page, frame, problem_area);
    if let Some(session) = &page.session {
        render_preview(page, session, frame, preview_area);
    }
    if let Some(editor) = &page.row_editor {
        render_row_editor(app, editor, frame, area);
    }
    if let (Some(dialog), Some(session)) = (&page.rename, &page.session) {
        let preview = (!dialog.rename.pattern.trim().is_empty()).then(|| {
            session
                .rename_preview(&dialog.rename)
                .map(|preview| preview.note_for("row"))
                .map_err(|error| txn_core::messages::capitalise(&error.to_string()))
        });
        render_rename(frame, area, RenameKind::Descriptions, dialog, preview);
    }
}

/// Columns taken by the focus marker and a label in the row editor.
const ROW_LABEL: usize = 15;

/// The dialog editing one row before import.
fn render_row_editor(app: &App, editor: &RowEditor, frame: &mut Frame, area: Rect) {
    let line = app
        .import
        .session
        .as_ref()
        .and_then(|s| s.rows().get(editor.index))
        .map_or(0, |row| row.line);
    let dialog = popup(area, 64, 16);
    frame.render_widget(ratatui::widgets::Clear, dialog);
    let block = panel(&format!("Edit Row {line}"), true);
    let inner = block.inner(dialog);
    frame.render_widget(block, dialog);

    let mut lines = Vec::new();
    let mut cursor = None;
    for field in RowField::ALL {
        let value = editor.value(field);
        let focused = editor.focus == field;
        if focused {
            cursor = Some((ROW_LABEL + Span::raw(value).width(), lines.len()));
        }
        let style = if focused {
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(Color::Gray)
        };
        let marker = if focused { "▸ " } else { "  " };
        lines.push(Line::from(vec![
            Span::styled(format!("{marker}{:<13}", field.label()), style),
            Span::raw(value.to_owned()),
        ]));
        if focused {
            let suggestions = match field {
                RowField::Category => name_suggestions(&app.data.categories, value),
                RowField::From | RowField::To => name_suggestions(&app.data.accounts, value),
                _ => Vec::new(),
            };
            for (i, name) in suggestions.iter().enumerate() {
                let style = if i == editor.suggestion {
                    Style::new().add_modifier(Modifier::REVERSED)
                } else {
                    Style::new().fg(Color::Cyan)
                };
                lines.push(Line::from(vec![
                    Span::raw(" ".repeat(ROW_LABEL)),
                    Span::styled(format!("› {name}"), style),
                ]));
            }
        }
    }
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        "  Negative amounts leave the default account. Blank accounts are asked again.",
        Style::new().fg(Color::DarkGray),
    )));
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

fn render_form(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.import;
    let block = panel("Import CSV", true);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines = Vec::new();
    let mut cursor = None;
    let mut field = |lines: &mut Vec<Line<'static>>,
                     focus: ImportFocus,
                     label: &str,
                     value: &str,
                     placeholder: &str| {
        let focused = page.focus == focus;
        if focused {
            cursor = Some((
                inner.x + LABEL_WIDTH + u16::try_from(Span::raw(value).width()).unwrap_or(0),
                inner.y + u16::try_from(lines.len()).unwrap_or(0),
            ));
        }
        let (marker, label_style) = if focused {
            (
                "▸ ",
                Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            )
        } else {
            ("  ", Style::new().add_modifier(Modifier::BOLD))
        };
        let value = if value.is_empty() {
            Span::styled(placeholder.to_owned(), Style::new().fg(Color::DarkGray))
        } else {
            Span::raw(value.to_owned())
        };
        lines.push(Line::from(vec![
            Span::raw(marker),
            Span::styled(format!("{label:<12}"), label_style),
            value,
        ]));
    };

    field(
        &mut lines,
        ImportFocus::Path,
        "CSV file",
        &page.path,
        "type the path of a .csv file and press Enter",
    );
    let Some(session) = &page.session else {
        frame.render_widget(Paragraph::new(lines), inner);
        set_cursor(frame, cursor);
        return;
    };
    field(
        &mut lines,
        ImportFocus::Default,
        "Default",
        &page.default_account,
        "none: fills From on negative amounts, To on positive",
    );
    lines.push(suggestion_line(
        app,
        ImportFocus::Default,
        &page.default_account,
    ));
    if let Some((index, side)) = session.next_question() {
        lines.push(Line::from(Span::styled(
            format!("  {}", session.question(index, side)),
            Style::new().fg(Color::Yellow),
        )));
        field(
            &mut lines,
            ImportFocus::Answer,
            "Account",
            &page.answer,
            "type an account, or Ctrl+K to use the description",
        );
        lines.push(suggestion_line(app, ImportFocus::Answer, &page.answer));
    } else {
        lines.push(Line::from(Span::styled(
            "  Every row has both accounts.",
            Style::new().fg(Color::Green),
        )));
        lines.push(Line::default());
        lines.push(Line::default());
    }
    lines.push(Line::default());
    lines.push(import_button(page, session));

    frame.render_widget(Paragraph::new(lines), inner);
    set_cursor(frame, cursor);
}

fn set_cursor(frame: &mut Frame, cursor: Option<(u16, u16)>) {
    if let Some(position) = cursor {
        frame.set_cursor_position(position);
    }
}

/// Autocomplete suggestions under the focused account box; blank otherwise.
fn suggestion_line(app: &App, focus: ImportFocus, text: &str) -> Line<'static> {
    let page = &app.import;
    if page.focus != focus {
        return Line::default();
    }
    let suggestions = name_suggestions(&app.data.accounts, text);
    let mut spans = vec![Span::raw(" ".repeat(usize::from(LABEL_WIDTH)))];
    for (i, name) in suggestions.iter().enumerate() {
        let style = if i == page.suggestion.min(suggestions.len() - 1) {
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(Color::DarkGray)
        };
        let marker = if i == page.suggestion { "› " } else { "  " };
        spans.push(Span::styled(format!("{marker}{name}  "), style));
    }
    Line::from(spans)
}

fn import_button(page: &ImportPage, session: &ImportSession) -> Line<'static> {
    let missing = session.missing_count();
    let focused = page.focus == ImportFocus::Import;
    let label = format!("[ Import {} ]", plural(session.rows().len(), "transaction"));
    let mut style = if missing == 0 {
        Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::DarkGray)
    };
    if focused {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let mut spans = vec![Span::raw("  "), Span::styled(label, style)];
    if missing > 0 {
        spans.push(Span::styled(
            format!("  {} still needed", plural(missing, "account")),
            Style::new().fg(Color::DarkGray),
        ));
    }
    Line::from(spans)
}

fn render_problems(page: &ImportPage, frame: &mut Frame, area: Rect) {
    if page.problems.is_empty() {
        return;
    }
    let red = Style::new().fg(Color::Red);
    let mut lines: Vec<Line> = page
        .problems
        .iter()
        .take(PROBLEM_LIMIT)
        .map(|problem| Line::from(Span::styled(format!(" {problem}"), red)))
        .collect();
    if page.problems.len() > PROBLEM_LIMIT {
        lines.push(Line::from(Span::styled(
            format!(" …and {} more", page.problems.len() - PROBLEM_LIMIT),
            red,
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

/// Line | Date | Description | Amount | Category | From | To, with "?" for
/// missing accounts and descriptions used as accounts in italics.
fn render_preview(page: &ImportPage, session: &ImportSession, frame: &mut Frame, area: Rect) {
    let question = session.next_question();
    let rows = session.rows().iter().enumerate().map(|(index, row)| {
        let account = |side: Side| match session.account(index, side) {
            Filled::Missing => {
                let mut style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
                if question == Some((index, side)) {
                    style = style.add_modifier(Modifier::REVERSED);
                }
                Cell::from(Span::styled("?", style))
            }
            Filled::Memo(name) => Cell::from(Span::styled(
                name,
                Style::new()
                    .add_modifier(Modifier::ITALIC)
                    .fg(Color::DarkGray),
            )),
            Filled::Default(name) => Cell::from(Span::styled(name, Style::new().fg(Color::Cyan))),
            Filled::File(name) | Filled::Typed(name) => Cell::from(name),
        };
        Row::new([
            Cell::from(row.line.to_string()),
            Cell::from(format_date(row.date)),
            Cell::from(row.memo.clone()),
            Cell::from(Line::from(row.amount.to_string()).right_aligned()),
            Cell::from(row.category.clone()),
            account(Side::From),
            account(Side::To),
        ])
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(5),
            Constraint::Length(10),
            Constraint::Fill(2),
            Constraint::Length(12),
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Fill(1),
        ],
    )
    .header(header_row([
        "Line",
        "Date",
        "Description",
        "Amount",
        "Category",
        "From",
        "To",
    ]))
    .row_highlight_style(SELECTED)
    .block(panel(
        &format!(
            "Preview · {} · Tab here, ↑↓ pick, Enter edit",
            plural(session.rows().len(), "row")
        ),
        page.focus == ImportFocus::Rows,
    ));
    if page.focus == ImportFocus::Rows {
        let mut state = TableState::default()
            .with_offset(page.scroll.min(page.selected))
            .with_selected(Some(page.selected));
        frame.render_stateful_widget(table, area, &mut state);
        return;
    }
    // Keep the row being asked about in view.
    let offset = question.map_or(page.scroll, |(index, _)| {
        let visible = usize::from(area.height.saturating_sub(3)).max(1);
        if index < page.scroll || index >= page.scroll + visible {
            index.saturating_sub(visible / 2)
        } else {
            page.scroll
        }
    });
    let mut state = TableState::default().with_offset(offset);
    frame.render_stateful_widget(table, area, &mut state);
}
