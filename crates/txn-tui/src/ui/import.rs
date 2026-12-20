//! Import page: the File panel (path, header, skip rows, column mapping,
//! Load rows), the Accounts panel (default account, the current
//! missing-account question, the Import button), any problems, then the
//! rows that can't be read and a preview of the rows (or of the file before
//! its rows are loaded). Dialogs: row editor, rename, y/N confirmation,
//! the close prompt and Export transactions.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Clear, Paragraph, Row, Table, TableState, Wrap};
use txn_core::import::{BadRow, Field, Filled, ImportSession, Side, TransferOffer};
use txn_core::messages::{self, plural};
use txn_core::{empty, format_date};

use crate::app::App;
use crate::fields::name_suggestions;
use crate::pages::export::{ExportDialog, ExportFocus};
use crate::pages::import::{
    ClosePrompt, ImportFocus, ImportPage, PREVIEW_ROWS, RowEditor, RowTarget, SourceFile,
};
use crate::ui::{RenameKind, SELECTED, header_row, panel, popup, render_empty, render_rename};

/// Columns taken by the focus marker and a field label.
const LABEL_WIDTH: u16 = 14;
/// Most problem lines shown before "…and N more".
const PROBLEM_LIMIT: usize = 6;
/// Most bad rows shown at once.
const BAD_ROW_LIMIT: usize = 5;
/// Most possible transfers shown at once.
const TRANSFER_LIMIT: usize = 4;

/// How the page works, shown before a file is loaded.
const HELP: [&str; 8] = [
    "1. Type the path of a .csv file and press Enter (a profile picked before reads it at once).",
    "2. Say whether the first row is a header (Space) and how many rows after it to skip.",
    "3. Pick the column for each field with ↑↓ and ←→ (* = required), then Load rows (Enter or Ctrl+L).",
    "4. Fix or remove the rows that can't be read, choose a default account and answer for",
    "   missing accounts (Ctrl+K uses the description, Ctrl+A for all), then Import (Ctrl+S).",
    "The unfinished import is kept automatically and restored next time.",
    "Esc saves a copy of it as CSV (s) or discards it (d).",
    "Ctrl+E exports transactions to a CSV file, optionally between two dates.",
];

fn focus_style(focused: bool) -> Style {
    if focused {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::new().add_modifier(Modifier::BOLD)
    }
}

fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}

/// `▸ Label       ` before a value, highlighted when focused.
fn label(focused: bool, text: &str) -> Vec<Span<'static>> {
    let marker = if focused { "▸ " } else { "  " };
    vec![
        Span::raw(marker),
        Span::styled(format!("{text:<12}"), focus_style(focused)),
    ]
}

/// The cursor position after `value` on line `row` of `inner`.
fn cursor_after(inner: Rect, row: usize, value: &str) -> (u16, u16) {
    (
        inner.x + LABEL_WIDTH + u16::try_from(Span::raw(value).width()).unwrap_or(0),
        inner.y + u16::try_from(row).unwrap_or(0),
    )
}

/// A text value, or the placeholder in grey when blank.
fn value_span(value: &str, placeholder: &str) -> Span<'static> {
    if value.is_empty() {
        Span::styled(placeholder.to_owned(), dim())
    } else {
        Span::raw(value.to_owned())
    }
}

/// Draws the Import page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.import;
    let problem_rows = if page.problems.is_empty() {
        0
    } else {
        u16::try_from(page.problems.len().min(PROBLEM_LIMIT + 1)).unwrap_or(0) + 1
    };
    let [top, problem_area, bottom] = Layout::vertical([
        Constraint::Length(13),
        Constraint::Length(problem_rows),
        Constraint::Fill(1),
    ])
    .areas(area);
    let [file_area, accounts_area] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(top);

    render_file(page, frame, file_area);
    render_accounts(app, frame, accounts_area);
    render_problems(page, frame, problem_area);
    match (&page.session, &page.file) {
        (Some(session), _) => render_rows(page, session, frame, bottom),
        (None, Some(file)) => render_file_preview(file, frame, bottom),
        (None, None) => render_help(frame, bottom),
    }
    render_dialogs(app, frame, area);
}

fn render_dialogs(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.import;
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
    if let Some(close) = &page.close {
        render_close(page, close, frame, area);
    }
    if let Some(name) = &page.save_profile {
        render_save_profile(name, frame, area);
    }
    if let Some(export) = &page.export {
        render_export(export, frame, area);
    }
    if let Some(message) = page.confirm_message() {
        render_confirm(frame, area, &message);
    }
}

/// Path, header, skip rows, the column mapping and the Load rows button.
fn render_file(page: &ImportPage, frame: &mut Frame, area: Rect) {
    let block = panel("File", true);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut cursor = None;
    let mut lines = Vec::new();
    let focused = page.focus == ImportFocus::Path;
    if focused {
        cursor = Some(cursor_after(inner, lines.len(), &page.path));
    }
    let mut path = label(focused, "CSV file");
    path.push(value_span(&page.path, "type a path and press Enter"));
    lines.push(Line::from(path));

    let Some(file) = &page.file else {
        frame.render_widget(Paragraph::new(lines), inner);
        set_cursor(frame, cursor);
        return;
    };

    lines.push(profile_line(page));

    let focused = page.focus == ImportFocus::Header;
    let mut header = label(focused, "Header");
    let check = if file.options.has_header {
        "[x]"
    } else {
        "[ ]"
    };
    header.push(Span::raw(format!("{check} First row is a header")));
    lines.push(Line::from(header));

    let focused = page.focus == ImportFocus::Skip;
    if focused {
        cursor = Some(cursor_after(inner, lines.len(), &page.skip_text));
    }
    let mut skip = label(focused, "Skip rows");
    skip.push(value_span(&page.skip_text, "0"));
    if page.session.is_some() && page.pending_skip().is_some() {
        skip.push(Span::styled(
            "  Enter to apply",
            Style::new().fg(Color::Yellow),
        ));
    }
    lines.push(Line::from(skip));

    lines.extend(mapping_lines(page, file));
    lines.push(load_button(page, file));

    frame.render_widget(Paragraph::new(lines), inner);
    set_cursor(frame, cursor);
}

/// `Profile     ‹ Chase checking ›`: the picker's highlighted entry, marked
/// "in use" when it is the profile reading the file.
fn profile_line(page: &ImportPage) -> Line<'static> {
    let focused = page.focus == ImportFocus::Profile;
    let mut spans = label(focused, messages::PROFILE_LABEL);
    let shown = page
        .highlighted_profile()
        .map_or(messages::NO_PROFILE, |p| p.name.as_str());
    if page.profiles().is_empty() {
        spans.push(Span::styled(
            format!("{} · Ctrl+P saves one", messages::NO_PROFILE),
            dim(),
        ));
        return Line::from(spans);
    }
    let text = if focused {
        format!("‹ {shown} ›")
    } else {
        shown.to_owned()
    };
    spans.push(Span::raw(text));
    let in_use = page
        .highlighted_profile()
        .zip(page.picked.as_deref())
        .is_some_and(|(p, name)| txn_core::names_match(&p.name, name));
    if in_use {
        spans.push(Span::styled("  in use", Style::new().fg(Color::Cyan)));
    } else if focused {
        spans.push(Span::styled(
            "  Enter to use",
            Style::new().fg(Color::Yellow),
        ));
    }
    Line::from(spans)
}

/// One line per field: `Date *      ‹ Posted Date ›`.
fn mapping_lines(page: &ImportPage, file: &SourceFile) -> Vec<Line<'static>> {
    let names = file.column_names();
    let focused = page.focus == ImportFocus::Columns;
    Field::ALL
        .into_iter()
        .map(|field| {
            let picked = focused && page.column_field() == field;
            let star = if field.is_required() { " *" } else { "" };
            let title = if field == Field::Date { "Columns" } else { "" };
            let mut spans = label(field == Field::Date && focused, title);
            spans.push(Span::styled(
                format!("{:<14}", format!("{}{star}", field.label())),
                if picked {
                    Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
                } else {
                    Style::new()
                },
            ));
            let column = file.columns.get(field);
            let name = column.map_or_else(
                || "(none)".to_owned(),
                |c| {
                    names
                        .get(c)
                        .cloned()
                        .unwrap_or_else(|| format!("Column {}", c + 1))
                },
            );
            let style = match column {
                None if field.is_required() => Style::new().fg(Color::Red),
                None => dim(),
                Some(_) => Style::new().fg(Color::Cyan),
            };
            if picked {
                spans.push(Span::styled(
                    format!("‹ {name} ›"),
                    style.add_modifier(Modifier::REVERSED),
                ));
            } else {
                spans.push(Span::styled(format!("  {name}"), style));
            }
            Line::from(spans)
        })
        .collect()
}

fn load_button(page: &ImportPage, file: &SourceFile) -> Line<'static> {
    let focused = page.focus == ImportFocus::LoadRows;
    let text = if page.session.is_some() {
        "[ Reload rows ]"
    } else {
        "[ Load rows ]"
    };
    let missing = file.columns.missing_required();
    let mut style = if missing.is_empty() {
        Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)
    } else {
        dim()
    };
    if focused {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let mut spans = label(false, "");
    spans.push(Span::styled(text, style));
    if missing.is_empty() {
        spans.push(Span::styled("  Enter or Ctrl+L", dim()));
    } else {
        spans.push(Span::styled(
            format!("  needs a column for {}", missing.join(", ")),
            Style::new().fg(Color::Red),
        ));
    }
    Line::from(spans)
}

/// Default account, the current question and the Import button; a note
/// before rows are loaded.
fn render_accounts(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.import;
    let block = panel("Accounts", page.session.is_some());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let Some(session) = &page.session else {
        let note = Paragraph::new(Line::from(Span::styled(
            "  Load the rows to choose a default account and answer for missing accounts.",
            dim(),
        )))
        .wrap(Wrap { trim: false });
        frame.render_widget(note, inner);
        return;
    };

    let mut lines = Vec::new();
    let mut cursor = None;
    let focused = page.focus == ImportFocus::Default;
    if focused {
        cursor = Some(cursor_after(inner, lines.len(), &page.default_account));
    }
    let mut default = label(focused, "Default");
    default.push(value_span(
        &page.default_account,
        "none: fills From on negative amounts, To on positive",
    ));
    lines.push(Line::from(default));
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
        let focused = page.focus == ImportFocus::Answer;
        if focused {
            cursor = Some(cursor_after(inner, lines.len(), &page.answer));
        }
        let mut answer = label(focused, "Account");
        answer.push(value_span(
            &page.answer,
            "type an account, or Ctrl+K to use the description",
        ));
        lines.push(Line::from(answer));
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

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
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
            dim()
        };
        let marker = if i == page.suggestion { "› " } else { "  " };
        spans.push(Span::styled(format!("{marker}{name}  "), style));
    }
    Line::from(spans)
}

fn import_button(page: &ImportPage, session: &ImportSession) -> Line<'static> {
    let missing = session.missing_count();
    let bad = session.bad_rows().len();
    let focused = page.focus == ImportFocus::Import;
    let label = format!("[ Import {} ]", plural(session.rows().len(), "transaction"));
    let mut style = if missing == 0 && bad == 0 {
        Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)
    } else {
        dim()
    };
    if focused {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let mut spans = vec![Span::raw("  "), Span::styled(label, style)];
    if bad > 0 {
        let verb = if bad == 1 { "needs" } else { "need" };
        spans.push(Span::styled(
            format!("  {} {verb} fixing", plural(bad, "row")),
            Style::new().fg(Color::Red),
        ));
    }
    if missing > 0 {
        spans.push(Span::styled(
            format!("  {} still needed", plural(missing, "account")),
            dim(),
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

fn render_help(frame: &mut Frame, area: Rect) {
    let lines: Vec<Line> = HELP
        .iter()
        .map(|line| Line::from(Span::styled(format!(" {line}"), dim())))
        .collect();
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(panel("How to import", false)),
        area,
    );
}

/// The first records of the file under their column names, each mapped
/// column titled with its field.
fn render_file_preview(file: &SourceFile, frame: &mut Frame, area: Rect) {
    let Some(table) = &file.table else {
        return;
    };
    let names = file.column_names();
    let header = std::iter::once(Cell::from("Line")).chain(names.iter().enumerate().map(
        |(column, name)| match file.columns.field_of(column) {
            Some(field) => Cell::from(Span::styled(
                format!("{name} → {}", field.label()),
                Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
            )),
            None => Cell::from(Span::styled(name.clone(), dim())),
        },
    ));
    let rows = table.preview(PREVIEW_ROWS).iter().map(|record| {
        Row::new(
            std::iter::once(Cell::from(record.line.to_string()))
                .chain((0..names.len()).map(|c| Cell::from(record.cell(c).to_owned()))),
        )
    });
    let widths = std::iter::once(Constraint::Length(5))
        .chain(std::iter::repeat_n(Constraint::Fill(1), names.len()));
    let shown = table.preview(PREVIEW_ROWS).len();
    let title = format!(
        "File preview · first {shown} of {}",
        plural(table.records().len(), "record")
    );
    let widget = Table::new(rows, widths)
        .header(Row::new(header).style(Style::new().add_modifier(Modifier::BOLD)))
        .block(panel(&title, false));
    frame.render_widget(widget, area);
}

/// The bad rows and the possible transfers (if any) above the preview of
/// the readable rows.
fn render_rows(page: &ImportPage, session: &ImportSession, frame: &mut Frame, area: Rect) {
    let bad = session.bad_rows();
    let offers = session.transfer_offers();
    let bad_height = if bad.is_empty() {
        0
    } else {
        u16::try_from(bad.len().min(BAD_ROW_LIMIT)).unwrap_or(0) + 3
    };
    let transfer_height = if offers.is_empty() {
        0
    } else {
        u16::try_from(offers.len().min(TRANSFER_LIMIT)).unwrap_or(0) + 3
    };
    let [bad_area, transfer_area, preview_area] = Layout::vertical([
        Constraint::Length(bad_height),
        Constraint::Length(transfer_height),
        Constraint::Fill(1),
    ])
    .areas(area);
    if !bad.is_empty() {
        render_bad_rows(page, bad, frame, bad_area);
    }
    if !offers.is_empty() {
        render_transfers(page, &offers, frame, transfer_area);
    }
    render_preview(page, session, frame, preview_area);
}

/// The possible transfers: the hint, then one offer per line, kept ones
/// marked [`messages::TRANSFER_KEPT`].
fn render_transfers(page: &ImportPage, offers: &[TransferOffer], frame: &mut Frame, area: Rect) {
    let focused = page.focus == ImportFocus::Transfers;
    let rows = offers.iter().map(|offer| {
        let state = if offer.keep_one {
            Span::styled(messages::TRANSFER_KEPT, Style::new().fg(Color::Green))
        } else {
            Span::styled(
                "?",
                Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            )
        };
        Row::new([Cell::from(state), Cell::from(offer.text())])
    });
    let title = format!(
        "{} · {} · Enter keep one transfer, b keep both, a all",
        messages::TRANSFERS_TITLE,
        plural(offers.len(), "offer")
    );
    let table = Table::new(rows, [Constraint::Length(21), Constraint::Fill(1)])
        .header(Row::new([Cell::from(""), Cell::from(messages::TRANSFERS_HINT)]).style(dim()))
        .row_highlight_style(SELECTED)
        .block(panel(&title, focused));
    let mut state = TableState::default();
    if focused {
        state = state.with_selected(Some(page.transfer_selected));
    }
    frame.render_stateful_widget(table, area, &mut state);
}

/// Line | Problem | the row as typed, problem cells in red.
fn render_bad_rows(page: &ImportPage, bad: &[BadRow], frame: &mut Frame, area: Rect) {
    let red = Style::new().fg(Color::Red);
    let rows = bad.iter().map(|row| {
        let problems: Vec<&str> = row.problems.iter().map(|p| p.message.as_str()).collect();
        let cell = |field: Field, text: &str| {
            let style = if row.has_problem(field) {
                red.add_modifier(Modifier::BOLD)
            } else {
                Style::new()
            };
            Cell::from(Span::styled(text.to_owned(), style))
        };
        Row::new([
            Cell::from(row.line.to_string()),
            Cell::from(Span::styled(problems.join("; "), red)),
            cell(Field::Date, &row.form.date),
            cell(Field::Description, &row.form.memo),
            cell(Field::Amount, &row.form.amount),
        ])
    });
    let focused = page.focus == ImportFocus::BadRows;
    let title = format!(
        "Rows to fix · {} · ↑↓ pick, Enter fix, d remove · import waits until none are left",
        plural(bad.len(), "row")
    );
    let table = Table::new(
        rows,
        [
            Constraint::Length(5),
            Constraint::Fill(2),
            Constraint::Length(12),
            Constraint::Fill(2),
            Constraint::Length(12),
        ],
    )
    .header(header_row([
        "Line",
        "Problem",
        "Date",
        "Description",
        "Amount",
    ]))
    .row_highlight_style(SELECTED)
    .block(
        panel(&title, focused).border_style(Style::new().fg(if focused {
            Color::Cyan
        } else {
            Color::Red
        })),
    );
    let mut state = TableState::default();
    if focused {
        state = state.with_selected(Some(page.bad_selected));
    }
    frame.render_stateful_widget(table, area, &mut state);
}

/// Line | Date | Description | Amount | Category | From | To, with "?" for
/// missing accounts and descriptions used as accounts in italics.
fn render_preview(page: &ImportPage, session: &ImportSession, frame: &mut Frame, area: Rect) {
    if session.rows().is_empty() {
        let block = panel("Preview · 0 rows", page.focus == ImportFocus::Rows);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        render_empty(
            frame,
            inner.inner(Margin::new(1, 0)),
            empty::import_no_rows(),
            None,
        );
        return;
    }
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
            Filled::History(name) => from_history_cell(name),
            Filled::File(name) | Filled::Typed(name) => Cell::from(name),
        };
        let category = session.category(index);
        let category_cell = if category.from_history() {
            from_history_cell(category.name().to_owned())
        } else {
            Cell::from(category.name().to_owned())
        };
        Row::new([
            Cell::from(row.line.to_string()),
            Cell::from(format_date(row.date)),
            Cell::from(row.memo.clone()),
            Cell::from(Line::from(row.amount.to_string()).right_aligned()),
            category_cell,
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

/// A name filled in from earlier transactions: coloured like the default
/// account, followed by the grey `from history` label.
fn from_history_cell(name: String) -> Cell<'static> {
    Cell::from(Line::from(vec![
        Span::styled(name, Style::new().fg(Color::Cyan)),
        Span::styled(
            format!(" {}", messages::FROM_HISTORY),
            Style::new().fg(Color::DarkGray),
        ),
    ]))
}

/// Columns taken by the focus marker and a label in the row editor.
const ROW_LABEL: usize = 15;

/// The dialog editing one row before import, or fixing a bad row: problem
/// fields in red, with the problems listed below.
fn render_row_editor(app: &App, editor: &RowEditor, frame: &mut Frame, area: Rect) {
    let session = app.import.session.as_ref();
    let (title, line, bad) = match editor.target {
        RowTarget::Row(index) => (
            "Edit Row",
            session.and_then(|s| s.rows().get(index)).map(|r| r.line),
            None,
        ),
        RowTarget::Bad(index) => {
            let bad = session.and_then(|s| s.bad_rows().get(index));
            ("Fix Row", bad.map(|b| b.line), bad)
        }
    };
    let problem_lines = bad.map_or(0, |b| b.problems.len() + 1);
    let height = u16::try_from(16 + problem_lines).unwrap_or(u16::MAX);
    let dialog = popup(area, 72, height);
    frame.render_widget(Clear, dialog);
    let block = panel(&format!("{title} {}", line.unwrap_or_default()), true);
    let inner = block.inner(dialog);
    frame.render_widget(block, dialog);

    let red = Style::new().fg(Color::Red);
    let mut lines = Vec::new();
    let mut cursor = None;
    for field in Field::ALL {
        let value = editor.value(field);
        let focused = editor.focus == field;
        let wrong = bad.is_some_and(|b| b.has_problem(field));
        if focused {
            cursor = Some((ROW_LABEL + Span::raw(value).width(), lines.len()));
        }
        let style = match (focused, wrong) {
            (_, true) => red.add_modifier(Modifier::BOLD),
            (true, false) => Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            (false, false) => Style::new().fg(Color::Gray),
        };
        let marker = if focused { "▸ " } else { "  " };
        lines.push(Line::from(vec![
            Span::styled(format!("{marker}{:<13}", field.label()), style),
            Span::styled(value.to_owned(), if wrong { red } else { Style::new() }),
        ]));
        if focused {
            let suggestions = match field {
                Field::Category => name_suggestions(&app.data.categories, value),
                Field::From | Field::To => name_suggestions(&app.data.accounts, value),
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
    if let Some(bad) = bad {
        lines.push(Line::default());
        for problem in &bad.problems {
            lines.push(Line::from(Span::styled(
                format!("  {}: {}", problem.field.label(), problem.message),
                red,
            )));
        }
    }
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        "  Negative amounts leave the default account. Blank accounts are asked again.",
        dim(),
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

/// The page's own y/N question; anything but `y` answers no.
fn render_confirm(frame: &mut Frame, area: Rect, message: &str) {
    let wrapped = Span::raw(message).width() / 66 + 1;
    let dialog = popup(area, 70, u16::try_from(wrapped + 4).unwrap_or(u16::MAX));
    frame.render_widget(Clear, dialog);
    let lines = vec![
        Line::from(message.to_owned()),
        Line::default(),
        Line::from(Span::styled("y = yes · n/Esc/Enter = no", dim())),
    ];
    let block = panel("Confirm", true).border_style(Style::new().fg(Color::Yellow));
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        dialog,
    );
}

/// The Esc prompt: save a copy, discard or cancel; or the copy's path.
fn render_close(page: &ImportPage, close: &ClosePrompt, frame: &mut Frame, area: Rect) {
    let dialog = popup(area, 70, 8);
    frame.render_widget(Clear, dialog);
    let block = panel("Close Import", true).border_style(Style::new().fg(Color::Yellow));
    let inner = block.inner(dialog);
    let name = page.file.as_ref().map_or("", |f| f.name.as_str());
    let key = Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD);
    let lines = match close {
        ClosePrompt::Choose => vec![
            Line::from(format!("Close the import of \"{name}\"?")),
            Line::default(),
            Line::from(vec![
                Span::styled("s    ", key),
                Span::raw("save a copy as CSV to finish later"),
            ]),
            Line::from(vec![Span::styled("d    ", key), Span::raw("discard it")]),
            Line::from(vec![Span::styled("Esc  ", key), Span::raw("keep working")]),
        ],
        ClosePrompt::SaveAs(text) => vec![
            Line::from("Save a copy of the unfinished import as:"),
            Line::from(text.clone()),
            Line::default(),
            Line::from(Span::styled("Enter save · Esc back", dim())),
        ],
    };
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        dialog,
    );
    if let ClosePrompt::SaveAs(text) = close {
        let x = u16::try_from(Span::raw(text.as_str()).width()).unwrap_or(u16::MAX);
        if x < inner.width {
            frame.set_cursor_position((inner.x + x, inner.y + 1));
        }
    }
}

/// The Save as profile dialog (Ctrl+P): the name box.
fn render_save_profile(name: &str, frame: &mut Frame, area: Rect) {
    let dialog = popup(area, 70, 7);
    frame.render_widget(Clear, dialog);
    let block =
        panel(messages::SAVE_PROFILE_TITLE, true).border_style(Style::new().fg(Color::Yellow));
    let inner = block.inner(dialog);
    let prefix = format!("{}: ", messages::PROFILE_NAME_LABEL);
    let lines = vec![
        Line::from(vec![
            Span::styled(prefix.clone(), focus_style(true)),
            Span::raw(name.to_owned()),
        ]),
        Line::default(),
        Line::from(Span::styled(messages::PROFILE_HINT, dim())),
        Line::from(Span::styled("Enter save · Esc cancel", dim())),
    ];
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        dialog,
    );
    let x = u16::try_from(Span::raw(format!("{prefix}{name}")).width()).unwrap_or(u16::MAX);
    if x < inner.width {
        frame.set_cursor_position((inner.x + x, inner.y));
    }
}

/// The Export transactions dialog: From, Until and the file to write.
fn render_export(dialog: &ExportDialog, frame: &mut Frame, area: Rect) {
    let popup_area = popup(area, 72, 9);
    frame.render_widget(Clear, popup_area);
    let block = panel("Export Transactions", true);
    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);
    let red = Style::new().fg(Color::Red);
    let boxes = [
        (ExportFocus::From, "From", "blank = no limit"),
        (ExportFocus::Until, "Until", "blank = no limit"),
        (ExportFocus::Path, "File", "path of the .csv to write"),
    ];
    let mut lines = Vec::new();
    let mut cursor = None;
    for (row, (focus, name, placeholder)) in boxes.into_iter().enumerate() {
        let value = dialog.text(focus);
        let focused = dialog.focus == focus;
        let wrong = dialog.invalid == Some(focus);
        if focused {
            cursor = Some(cursor_after(inner, row, value));
        }
        let mut spans = label(focused, name);
        if wrong {
            spans[1] = spans[1].clone().style(red.add_modifier(Modifier::BOLD));
            spans.push(Span::styled(value.to_owned(), red));
        } else {
            spans.push(value_span(value, placeholder));
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        "  Dates as M/D/YYYY or YYYY-MM-DD. A relative file goes in the current folder.",
        dim(),
    )));
    lines.push(Line::from(Span::styled(
        "  Tab/↑↓ box · Enter next/export · Ctrl+S export · Esc cancel",
        dim(),
    )));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    if let Some((x, y)) = cursor
        && x < inner.x + inner.width
    {
        frame.set_cursor_position((x, y));
    }
}
