//! Categories page: category list and the add/rename prompt.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Clear, Paragraph, Row, Table, TableState};
use txn_core::groups::CategoryRow;
use txn_core::messages;
use txn_core::{budgets, empty};

use crate::app::App;
use crate::pages::budget::{BudgetDialog, BudgetFocus};
use crate::ui::{SELECTED, header_row, panel, popup, render_empty, render_filter, render_prompt};

/// How to clear a filter that hides every category.
const CLEAR_FILTER: &str = "Press / then Ctrl+U to clear the filter.";

/// Width of the Budget column.
const BUDGET_WIDTH: u16 = 12;

/// Draws the Categories page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [list_area, help_area] =
        Layout::horizontal([Constraint::Length(48), Constraint::Fill(1)]).areas(area);
    let page = &app.categories;
    let categories = page.rows(&app.data);
    let [filter_area, list_area] =
        Layout::vertical([Constraint::Length(3), Constraint::Fill(1)]).areas(list_area);
    render_filter(frame, filter_area, &page.filter);

    let rows = categories.iter().map(|row| {
        let (mut spans, budget) = match row {
            CategoryRow::Group(group) => (
                vec![Span::styled(
                    row.label(),
                    Style::new().add_modifier(Modifier::BOLD),
                )],
                budgets::group_current(&app.data.group_budgets, group.id, app.today),
            ),
            CategoryRow::Category { category, .. } => (
                vec![Span::raw(row.label())],
                budgets::current(&app.data.budgets, category.id, app.today),
            ),
        };
        if row.category().is_some_and(|c| c.is_protected) {
            spans.push(Span::styled(" [locked]", Style::new().fg(Color::DarkGray)));
        }
        let budget = budget.map(|amount| amount.to_string()).unwrap_or_default();
        Row::new([
            Cell::from(Line::from(spans)),
            Cell::from(Line::from(budget).right_aligned()),
        ])
    });
    let table = Table::new(
        rows,
        [Constraint::Fill(1), Constraint::Length(BUDGET_WIDTH)],
    )
    .header(header_row(["Name", messages::BUDGET_COLUMN]))
    .row_highlight_style(SELECTED)
    .block(panel(
        &format!("Categories ({})", categories.len()),
        !page.filter.editing,
    ));
    let mut state =
        TableState::default().with_selected((!categories.is_empty()).then_some(page.selected));
    frame.render_stateful_widget(table, list_area, &mut state);
    if categories.is_empty() {
        render_empty(
            frame,
            list_area.inner(Margin::new(2, 2)),
            empty::categories(),
            Some(CLEAR_FILTER),
        );
    } else if let Some(note) = empty::own_categories(&app.data) {
        // Under the rows, if the list leaves room for it.
        let top = list_area.y + 3 + u16::try_from(categories.len()).unwrap_or(u16::MAX);
        if top < list_area.bottom().saturating_sub(1) {
            let note_area = Rect::new(
                list_area.x + 2,
                top,
                list_area.width.saturating_sub(4),
                list_area.bottom() - 1 - top,
            );
            render_empty(frame, note_area, note, None);
        }
    }

    let help = Paragraph::new(vec![
        Line::from("/      filter by name (Enter/Esc to stop)"),
        Line::from("n      add a category"),
        Line::from("r      rename selected category"),
        Line::from("b      set the budget of the selected category"),
        Line::from("d      delete selected category"),
        Line::from("g      put the selected category in a group"),
        Line::from("       (a new name makes a group; blank = none)"),
        Line::from("On a group row: r rename, b budget, d delete"),
        Line::default(),
        Line::from("Deleting a category moves its transactions"),
        Line::from("to \"Other\". \"Other\" and \"Start\""),
        Line::from("are locked; \"Start\" is for starting balances"),
        Line::from("and is left off the Summary tables."),
    ])
    .block(panel("Help", false));
    frame.render_widget(help, help_area);

    render_prompts(page, frame, area);
    if let Some(dialog) = &page.budget {
        render_budget(app, dialog, frame, area);
    }
}

/// The add/rename, Group and group rename prompts, whichever is open.
fn render_prompts(page: &crate::pages::categories::CategoriesPage, frame: &mut Frame, area: Rect) {
    if let Some(prompt) = &page.prompt {
        let title = if prompt.target.is_some() {
            "Rename Category"
        } else {
            "New Category"
        };
        render_prompt(frame, area, title, &prompt.text);
    }
    if let Some(prompt) = &page.group {
        let name = prompt
            .target
            .as_ref()
            .map(|c| c.name.as_str())
            .unwrap_or_default();
        render_prompt(frame, area, &messages::group_title(name), &prompt.text);
    }
    if let Some(prompt) = &page.group_rename {
        render_prompt(frame, area, messages::RENAME_GROUP_BUTTON, &prompt.text);
    }
}

/// Marker and style of a dialog control: reversed when focused.
fn control(text: String, focused: bool) -> Span<'static> {
    if focused {
        Span::styled(text, SELECTED)
    } else {
        Span::raw(text)
    }
}

/// The Budget dialog: Amount, From month, Save and the history below.
fn render_budget(app: &App, dialog: &BudgetDialog, frame: &mut Frame, area: Rect) {
    let history = dialog.history(&app.data);
    let height = u16::try_from(history.len().max(1) + 8).unwrap_or(u16::MAX);
    let rect = popup(area, 56, height);
    frame.render_widget(Clear, rect);
    let block = panel(&dialog.title(), true);
    let inner = block.inner(rect);
    let hint = Style::new().fg(Color::DarkGray);
    let label = |text: &str| format!("{text:<12}");
    let mut lines = vec![
        Line::from(vec![
            Span::raw(label(messages::BUDGET_AMOUNT_LABEL)),
            control(
                format!("{:<12}", dialog.form.amount),
                dialog.focus == BudgetFocus::Amount,
            ),
        ]),
        Line::from(Span::styled(
            format!("{}{}", label(""), messages::BUDGET_AMOUNT_HINT),
            hint,
        )),
        Line::from(vec![
            Span::raw(label(messages::BUDGET_FROM_LABEL)),
            control(
                format!("◀ {} ▶", dialog.form.month),
                dialog.focus == BudgetFocus::Month,
            ),
        ]),
        Line::from(vec![
            Span::raw(label("")),
            control("[ Save ]".to_owned(), dialog.focus == BudgetFocus::Save),
        ]),
        Line::default(),
        Line::from(Span::styled(
            messages::BUDGET_HISTORY_LABEL,
            Style::new().add_modifier(Modifier::BOLD),
        )),
    ];
    if history.is_empty() {
        lines.push(Line::from(Span::styled(messages::NO_BUDGET_HISTORY, hint)));
    }
    for (i, entry) in history.iter().enumerate() {
        lines.push(Line::from(vec![
            Span::raw(format!("{:<34}", entry.text)),
            control(
                format!("[ {} ]", messages::BUDGET_REMOVE),
                dialog.focus == BudgetFocus::Entry(i),
            ),
        ]));
    }
    lines.push(Line::from(Span::styled(
        "Tab field · ←→ [ ] month · Enter/Ctrl+S save · Esc close",
        hint,
    )));
    frame.render_widget(Paragraph::new(lines).block(block), rect);
    if dialog.focus == BudgetFocus::Amount {
        let x = u16::try_from(dialog.form.amount.chars().count() + 12).unwrap_or(u16::MAX);
        if x < inner.width {
            frame.set_cursor_position((inner.x + x, inner.y));
        }
    }
}
