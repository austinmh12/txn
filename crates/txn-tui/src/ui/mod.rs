//! Drawing the [`App`] with ratatui. Nothing here changes state.

mod accounts;
mod categories;
pub(crate) mod details;
mod entry;
mod form;
mod import;
mod lookahead;
mod repeats;
mod settings;
pub mod signin;
mod summary;
mod transactions;
mod two_factor;

use std::borrow::Cow;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Clear, Paragraph, Row, Table, Tabs, Wrap};
use txn_core::chart::SERIES_COLORS_DARK;
use txn_core::empty::EmptyState;
use txn_core::{Money, StartPage, Tone, Transaction, account_cell, format_date, messages};

use crate::app::{App, Page};
use crate::editor::Field;
use crate::help;
use crate::pages::accounts::AccountsPage;
use crate::pages::import::{ClosePrompt, ImportFocus, ImportPage, RowTarget};
use crate::pages::rename::{RenameDialog, RenameField};
use crate::pages::settings::SettingsItem;
use crate::pages::transactions::TxnFocus;
use crate::pages::{ListFilter, month_picker};

/// Highlight of the selected table row.
pub const SELECTED: Style = Style::new().add_modifier(Modifier::REVERSED);

/// Draws the whole screen.
pub fn render(app: &App, frame: &mut Frame) {
    let [nav, body, status, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    let titles = Page::ALL
        .iter()
        .enumerate()
        .map(|(i, page)| format!("F{} {}", i + 1, page.title()));
    let tabs = Tabs::new(titles).select(app.page.index()).highlight_style(
        Style::new()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD | Modifier::REVERSED),
    );
    frame.render_widget(tabs, nav);

    match app.page {
        Page::Summary => summary::render(app, frame, body),
        Page::Entry => entry::render(app, frame, body),
        Page::Lookahead => lookahead::render(app, frame, body),
        Page::Repeats => repeats::render(app, frame, body),
        Page::Categories => categories::render(app, frame, body),
        Page::Accounts => accounts::render(app, frame, body),
        Page::Transactions => transactions::render(app, frame, body),
        Page::Import => import::render(app, frame, body),
        Page::Settings => settings::render(app, frame, body),
    }

    let status_line = match &app.status {
        Some(status) => {
            let color = if status.is_error {
                Color::Red
            } else {
                Color::Green
            };
            Line::from(Span::styled(status.text.as_str(), Style::new().fg(color)))
        }
        None => Line::from(Span::styled("Ready", Style::new().fg(Color::DarkGray))),
    };
    frame.render_widget(Paragraph::new(status_line), status);

    let hints = format!("F1-F9/Alt+1-9 pages · F12 sync · {}", hints(app));
    frame.render_widget(
        Paragraph::new(Span::styled(hints, Style::new().fg(Color::DarkGray))),
        footer,
    );

    if let Some(confirm) = &app.confirm {
        render_confirm(frame, body, &confirm.message);
    }
    if let Some(overlay) = &app.help {
        render_help(app, overlay, frame, body);
    }
}

/// Columns of the help overlay's key column.
const HELP_KEY_WIDTH: usize = 26;

/// The `?` help: the page's keys, then the ones that work everywhere,
/// scrolled by `overlay`.
fn render_help(app: &App, overlay: &help::HelpOverlay, frame: &mut Frame, area: Rect) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    for (title, keys) in help::sections(app) {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.push(Line::from(Span::styled(
            title,
            Style::new().add_modifier(Modifier::BOLD),
        )));
        lines.extend(keys.into_iter().map(|key| {
            Line::from(vec![
                Span::styled(
                    format!("  {:<width$}", key.keys, width = HELP_KEY_WIDTH),
                    Style::new().fg(Color::Yellow),
                ),
                Span::raw(key.does),
            ])
        }));
    }
    let total = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let dialog = popup(area, 86, total.saturating_add(2));
    frame.render_widget(Clear, dialog);
    let block = panel(&format!("Keys · {}", help::OVERLAY_HINT), true);
    let inner = block.inner(dialog);
    overlay.max_scroll.set(total.saturating_sub(inner.height));
    let scroll = overlay.scroll.min(overlay.max_scroll.get());
    frame.render_widget(block, dialog);
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)), inner);
}

/// Context-sensitive key hints for the footer: the keys of the page's
/// [`help`] list plus `? help` where `?` opens the help, else the hint of the
/// open dialog, question or focused box.
fn hints(app: &App) -> Cow<'static, str> {
    if app.help.is_some() {
        return help::OVERLAY_HINT.into();
    }
    if help::can_open(app) {
        return match help::page_keys(app) {
            Some(keys) => help::footer(&keys).into(),
            None => format!("{} · {}", dialog_hint(app), help::HELP_HINT).into(),
        };
    }
    dialog_hint(app).into()
}

/// The hint of the open dialog, question or focused box, or of the focused
/// field or item on the pages without a key list for the footer.
fn dialog_hint(app: &App) -> &'static str {
    const FORM: &str = "Tab/Shift-Tab field · Enter accept/next · Ctrl+S save · Esc cancel";
    const FORM_WITH_MATCHING: &str = "Tab/Shift-Tab field · Enter accept/next · Ctrl+S save · Ctrl+B apply to matching · Ctrl+L only this and later · Esc cancel";
    const PROMPT: &str = "Enter save · Esc cancel";
    const FILTERING: &str = "Type to filter by name · Enter/Esc done";
    if app.confirm.is_some() {
        return "y/Enter yes · n/Esc no";
    }
    match app.page {
        Page::Summary if app.summary.picker.prompt.is_some() => month_picker::PROMPT_HINT,
        Page::Entry => entry_hint(app.entry.focus),
        Page::Repeats if app.repeats.editor.is_some() => FORM,
        Page::Categories if app.categories.budget.is_some() => {
            "Tab/Shift-Tab field · ←→ [ ] month · Enter/Ctrl+S save · Esc close"
        }
        Page::Categories if app.categories.prompt.is_some() => PROMPT,
        Page::Categories if app.categories.filter.editing => FILTERING,
        Page::Accounts if app.accounts.prompt.is_some() => PROMPT,
        Page::Accounts if app.accounts.filter.editing => FILTERING,
        Page::Accounts if app.accounts.reconcile.is_some() => reconcile_hint(&app.accounts),
        Page::Accounts if app.accounts.rename.is_some() => {
            "Tab switch field · Enter next/rename · Esc cancel"
        }
        Page::Transactions if app.transactions.rename.is_some() => {
            "Tab switch field · Enter next/confirm · Esc cancel"
        }
        Page::Transactions
            if app
                .transactions
                .editor
                .as_ref()
                .is_some_and(|e| matches!(e.focus, Field::ClearedFrom | Field::ClearedTo)) =>
        {
            "Space tick/untick · Tab/Shift-Tab field · Enter next · Ctrl+S save · Esc cancel"
        }
        Page::Transactions
            if app.transactions.editor.is_some()
                && app.transactions.apply_label(&app.data).is_some() =>
        {
            FORM_WITH_MATCHING
        }
        Page::Transactions if app.transactions.editor.is_some() => FORM,
        Page::Transactions if app.transactions.focus != TxnFocus::Table => {
            "Tab/Shift-Tab filter · ←→ choose · type to filter · Esc/Enter back to table"
        }
        Page::Settings if app.settings.two_factor_dialog.is_some() => app
            .settings
            .two_factor_dialog
            .as_ref()
            .map_or("", two_factor::hint),
        Page::Settings if app.settings.devices.as_ref().is_some_and(|d| d.confirming) => {
            "y sign them out · n/Esc back to the list"
        }
        Page::Settings if app.settings.devices.is_some() => "o sign out other devices · Esc close",
        Page::Settings if app.settings.password.is_some() => {
            "Type passwords · Tab/Shift-Tab or ↑↓ box · Enter change password · Esc cancel"
        }
        Page::Settings if app.settings.backup.is_some() => {
            "Type a file path · Enter or Ctrl+S back up · Esc cancel"
        }
        Page::Settings if app.settings.undo.as_ref().is_some_and(|u| u.confirming) => {
            "y undo · n/Esc back to the list"
        }
        Page::Settings if app.settings.undo.is_some() => "↑↓ choose · Enter undo… · Esc close",
        Page::Settings if app.settings.auto_backups.is_some() => settings::AUTO_BACKUPS_KEYS,
        Page::Settings if app.settings.restore_path.is_some() => {
            "Type the backup file path · Enter choose · Esc cancel"
        }
        Page::Settings if app.settings.restore.is_some() => {
            "Type your password · Enter restore · Esc cancel"
        }
        Page::Settings if app.settings.delete.is_some() => {
            "Type your password · Enter delete everything · Ctrl+B back up first · Esc cancel"
        }
        Page::Settings => settings_hint(app.settings.selected),
        Page::Import => import_hint(&app.import),
        // Their normal footer is built from the page's key list.
        Page::Summary
        | Page::Lookahead
        | Page::Repeats
        | Page::Categories
        | Page::Accounts
        | Page::Transactions => "",
    }
}

/// Footer hint of the Settings page for the highlighted item.
fn settings_hint(selected: SettingsItem) -> &'static str {
    match selected {
        SettingsItem::StartPage => {
            "↑↓ select · ←→ change startup tab · p password · b back up · r restore · u undo · d delete all data · s sign out"
        }
        SettingsItem::PieSlices => {
            "Type a number (1-8) · Enter apply · Esc undo typing · ↑↓ select · s sign out · q quit"
        }
        SettingsItem::AmountWords => {
            "Type words separated by commas (blank for none) · Enter apply · Esc undo typing · ↑↓ select · Ctrl+C quit"
        }
        SettingsItem::FoldedSections => {
            "←→ pick a section · Space/Enter fold or unfold · ↑↓ select · p password · s sign out · q quit"
        }
        SettingsItem::UpcomingDays => {
            "Type days (1-365, blank for all) · Enter apply · Esc undo typing · ↑↓ select · s sign out · q quit"
        }
        SettingsItem::TrackNewAccounts => {
            "Space/Enter turn on or off · ↑↓ select · p password · s sign out · q quit"
        }
        SettingsItem::ChangePassword => {
            "↑↓ select · Enter/p change password · d delete all data · s sign out · q quit"
        }
        SettingsItem::TwoFactor => {
            "↑↓ select · Enter/t two-factor sign-in · p password · b back up · s sign out · q quit"
        }
        SettingsItem::Devices => {
            "↑↓ select · Enter/v signed-in devices · p password · t two-factor · s sign out · q quit"
        }
        SettingsItem::BackUp => {
            "↑↓ select · Enter/b back up all data · r restore · d delete all data · q quit"
        }
        SettingsItem::Restore => {
            "↑↓ select · Enter/r restore from a backup · b back up · d delete all data · q quit"
        }
        SettingsItem::Undo => {
            "↑↓ select · Enter/u undo a recent bulk change · b back up · d delete all data · q quit"
        }
        SettingsItem::AutoBackups => {
            "↑↓ select · Enter/a automatic backups · b back up · u undo · q quit"
        }
        SettingsItem::DeleteAll => {
            "↑↓ select · Enter/d delete all data · b back up · s sign out · q quit"
        }
        SettingsItem::SignOut => "↑↓ select · Enter/s sign out · d delete all data · q quit",
    }
}

/// Footer hint of the Entry page for the focused field.
fn entry_hint(focus: Field) -> &'static str {
    match focus {
        Field::Date => {
            "Tab/Shift-Tab field · +/- or ↑↓ step day · type M/D/YYYY · Ctrl+S save · Ctrl+L clear"
        }
        Field::Category | Field::From | Field::To | Field::CheckAccount => {
            "Tab/Shift-Tab field · ↑↓ suggestion · Enter accept · Ctrl+S save · Ctrl+L clear"
        }
        Field::Repeat => {
            "←→/Space Never · Day · Week · Month · Year · Tab next · Ctrl+S save · Ctrl+L clear"
        }
        Field::Until => {
            "Last date M/D/YYYY, blank = no end · Tab next · Ctrl+S save · Ctrl+L clear"
        }
        Field::Save => "Tab/Shift-Tab field · Enter save · Ctrl+L clear · q quit",
        Field::Memo
        | Field::Amount
        | Field::Every
        | Field::CheckAmount
        | Field::ClearedFrom
        | Field::ClearedTo => "Tab/Shift-Tab field · Enter next · Ctrl+S save · Ctrl+L clear",
    }
}

/// Footer hint of the Accounts page's Reconcile dialog.
fn reconcile_hint(page: &AccountsPage) -> &'static str {
    match page.reconcile.as_ref().and_then(|d| d.list.as_ref()) {
        None => {
            "Tab/Shift-Tab input · ↑↓ suggestion · Enter accept/next/continue · Ctrl+S continue · Esc cancel"
        }
        Some(list) if list.on_finish => {
            "Enter/Space finish · Tab/↑ back to the list · Ctrl+S finish · Esc back"
        }
        Some(_) => {
            "↑↓ PgUp/PgDn move · Space tick · a tick all · A untick all · Enter/Tab to Finish · Ctrl+S finish · Esc back"
        }
    }
}

/// Footer hint of the Import page.
fn import_hint(page: &ImportPage) -> &'static str {
    if page.confirm.is_some() {
        return "y yes · n/Esc no";
    }
    match &page.close {
        Some(ClosePrompt::Choose) => return "s save a copy · d discard · Esc keep working",
        Some(ClosePrompt::SaveAs(_)) => return "Type the copy's path · Enter save · Esc back",
        None => {}
    }
    if page.export.is_some() {
        return "Type From/Until dates (blank = no limit) and the file · Tab/↑↓ box · Enter next/export · Ctrl+S export · Esc cancel";
    }
    if page.rename.is_some() {
        return "Tab switch field · Enter next/rename · Esc cancel";
    }
    if let Some(editor) = &page.row_editor {
        return match editor.target {
            RowTarget::Row(_) => {
                "Tab/Shift-Tab field · ↑↓ suggestion · Enter next · Ctrl+S save row · Esc cancel"
            }
            RowTarget::Bad(_) => {
                "Fix the fields in red · Tab/Shift-Tab field · Enter next · Ctrl+S save fix · Esc cancel"
            }
        };
    }
    if page.file.is_none() {
        return "Type a file path · Enter load · Ctrl+E export transactions · Ctrl+C quit";
    }
    match page.focus {
        ImportFocus::Path => {
            "Type a file path · Enter load another file · Tab next · Ctrl+L load rows · Ctrl+E export transactions · Esc close import (save a copy/discard)"
        }
        ImportFocus::Profile => {
            "←→ pick a profile · Enter read the file with it · d delete it · Ctrl+P save as profile · Tab next · Esc close import"
        }
        ImportFocus::Header => {
            "Space/Enter toggle header · Tab next · Ctrl+L load rows · Esc close import (save a copy/discard)"
        }
        ImportFocus::Skip => {
            "Type rows to skip after the header · Enter apply · Tab next · Ctrl+L load rows · Esc close import (save a copy/discard)"
        }
        ImportFocus::Columns => {
            "↑↓ field · ←→ column · Enter/Ctrl+L load rows · Tab next · Esc close import (save a copy/discard)"
        }
        ImportFocus::LoadRows => {
            "Enter/Ctrl+L load rows · Tab next · Esc close import (save a copy/discard)"
        }
        ImportFocus::BadRows => {
            "↑↓ pick a row · Enter/e fix it · d remove it · Tab next · Esc close import (save a copy/discard)"
        }
        ImportFocus::Default => {
            "Default account · ↑↓ suggestion · Enter accept · Tab next · Ctrl+R rename descriptions · Esc close import"
        }
        ImportFocus::Answer => {
            "Enter use account · Ctrl+K skip (use description) · Ctrl+A skip all · Tab next · Esc close import"
        }
        ImportFocus::Transfers => {
            "↑↓ pick · Enter/k keep one transfer · b keep both · a keep one for all · Tab next · Esc close import"
        }
        ImportFocus::Rows => "↑↓ pick a row · Enter/e edit it · Tab next · Esc close import",
        ImportFocus::Import => {
            "Enter/Ctrl+S import · Ctrl+R rename descriptions · Ctrl+E export transactions · ↑↓ scroll preview · Tab back · Esc close import"
        }
    }
}

/// "Go to Entry (F2) · Go to Import (F8)": where an empty list's next step
/// is done, with the app's page keys.
pub fn go_hints(pages: &[StartPage]) -> String {
    pages
        .iter()
        .map(|&start| {
            let page = Page::from(start);
            messages::go_to_page_key(start, &format!("F{}", page.index() + 1))
        })
        .collect::<Vec<_>>()
        .join(messages::SECTION_LINE_SEPARATOR)
}

/// The text of an empty list: the core text, then the page keys of its next
/// step, then `clear_filter` (the page's clear-filter key) when a filter
/// hides everything.
pub fn empty_text(state: EmptyState, clear_filter: Option<&str>) -> String {
    let mut text = state.text.to_owned();
    if !state.pages.is_empty() {
        text.push(' ');
        text.push_str(&go_hints(state.pages));
    }
    if let Some(hint) = clear_filter {
        text.push(' ');
        text.push_str(hint);
    }
    text
}

/// Draws an empty list's note (see [`empty_text`]) wrapped, dim, in `area`.
pub fn render_empty(frame: &mut Frame, area: Rect, state: EmptyState, clear_filter: Option<&str>) {
    frame.render_widget(
        Paragraph::new(empty_text(state, clear_filter))
            .wrap(Wrap { trim: true })
            .style(Style::new().fg(Color::DarkGray)),
        area,
    );
}

/// A bordered panel; the active one has a cyan border.
pub fn panel(title: &str, active: bool) -> Block<'static> {
    let border = if active { Color::Cyan } else { Color::DarkGray };
    Block::bordered()
        .title(format!(" {title} "))
        .border_style(Style::new().fg(border))
}

/// Colour of an amount by its [`Tone`]: red negative, green positive,
/// default zero.
pub fn money_style(amount: Money) -> Style {
    match amount.tone() {
        Tone::Negative => Style::new().fg(Color::Red),
        Tone::Positive => Style::new().fg(Color::Green),
        Tone::Zero => Style::new(),
    }
}

/// Highlight of a month-end balance by how it moved, as in the spreadsheet:
/// green up, red down, yellow unchanged.
pub fn change_style(tone: Tone) -> Style {
    let bg = match tone {
        Tone::Positive => Color::Green,
        Tone::Negative => Color::Red,
        Tone::Zero => Color::Yellow,
    };
    Style::new().bg(bg).fg(Color::Black)
}

/// The `[r, g, b]` bytes of a `0xRRGGBB` colour.
pub const fn rgb_bytes(hex: u32) -> [u8; 3] {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b]
}

/// Colour of chart series `slot`: the palette stepped for dark terminals.
pub fn series_color(slot: usize) -> Color {
    let [r, g, b] = rgb_bytes(SERIES_COLORS_DARK[slot % SERIES_COLORS_DARK.len()]);
    Color::Rgb(r, g, b)
}

/// A right-aligned, coloured amount cell.
pub fn money_cell(amount: Money) -> Cell<'static> {
    Cell::from(Line::from(Span::styled(amount.to_string(), money_style(amount))).right_aligned())
}

/// A bold header row.
pub fn header_row<'a>(labels: impl IntoIterator<Item = &'a str>) -> Row<'a> {
    Row::new(labels).style(Style::new().add_modifier(Modifier::BOLD))
}

/// Date | Description | Amount | Category | From | To table.
pub fn transaction_table<'a>(
    rows: &[&'a Transaction],
    header: Option<Row<'static>>,
    title: &str,
    active: bool,
) -> Table<'a> {
    let header = header
        .unwrap_or_else(|| header_row(["Date", "Description", "Amount", "Category", "From", "To"]));
    let rows = rows.iter().map(|txn| {
        Row::new([
            Cell::from(format_date(txn.date)),
            Cell::from(txn.memo.as_str()),
            Cell::from(Line::from(txn.amount.to_string()).right_aligned()),
            Cell::from(txn.category.name.as_str()),
            Cell::from(account_cell(&txn.from.name, txn.from_cleared)),
            Cell::from(account_cell(&txn.to.name, txn.to_cleared)),
        ])
    });
    Table::new(
        rows,
        [
            Constraint::Length(10),
            Constraint::Fill(2),
            Constraint::Length(12),
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Fill(1),
        ],
    )
    .header(header)
    .row_highlight_style(if active { SELECTED } else { Style::new() })
    .block(panel(title, active))
}

/// A centred rectangle of at most `width` x `height` inside `area`.
pub fn popup(area: Rect, width: u16, height: u16) -> Rect {
    area.centered(
        Constraint::Length(width.min(area.width)),
        Constraint::Length(height.min(area.height)),
    )
}

/// A one-line name prompt dialog with the cursor at the end of `text`.
pub fn render_prompt(frame: &mut Frame, area: Rect, title: &str, text: &str) {
    let dialog = popup(area, 50, 5);
    frame.render_widget(Clear, dialog);
    let block = panel(title, true);
    let inner = block.inner(dialog);
    let lines = vec![
        Line::from(text),
        Line::from(Span::styled(
            "Enter save · Esc cancel",
            Style::new().fg(Color::DarkGray),
        )),
    ];
    frame.render_widget(Paragraph::new(lines).block(block), dialog);
    let x = u16::try_from(Span::raw(text).width()).unwrap_or(u16::MAX);
    if x < inner.width {
        frame.set_cursor_position((inner.x + x, inner.y));
    }
}

/// Columns taken by the focus marker and a label in the rename dialog.
const RENAME_LABEL: usize = 18;

/// What a rename dialog renames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameKind {
    /// Transaction or import-row descriptions.
    Descriptions,
    /// Account names.
    Accounts,
}

impl RenameKind {
    const fn title(self) -> &'static str {
        match self {
            Self::Descriptions => "Rename Descriptions",
            Self::Accounts => "Rename Accounts",
        }
    }

    const fn new_label(self) -> &'static str {
        match self {
            Self::Descriptions => "New description",
            Self::Accounts => "New name",
        }
    }

    const fn hint(self) -> &'static str {
        match self {
            Self::Descriptions => {
                "  The whole description must match the regular expression (ignoring case)."
            }
            Self::Accounts => {
                "  The whole name must match (ignoring case); matches merge into one account."
            }
        }
    }
}

/// A rename dialog: pattern, new text and `preview` (what matches, or why
/// the rename can't run; `None` before a pattern).
pub fn render_rename(
    frame: &mut Frame,
    area: Rect,
    kind: RenameKind,
    dialog: &RenameDialog,
    preview: Option<Result<String, String>>,
) {
    let popup_area = popup(area, 80, 10);
    frame.render_widget(Clear, popup_area);
    let block = panel(kind.title(), true);
    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let mut lines = Vec::new();
    let mut cursor = None;
    for (field, label, value) in [
        (RenameField::Pattern, "Pattern", &dialog.rename.pattern),
        (
            RenameField::Description,
            kind.new_label(),
            &dialog.rename.description,
        ),
    ] {
        let focused = dialog.focus == field;
        if focused {
            cursor = Some((
                RENAME_LABEL + Span::raw(value.as_str()).width(),
                lines.len(),
            ));
        }
        let style = if focused {
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(Color::Gray)
        };
        let marker = if focused { "▸ " } else { "  " };
        lines.push(Line::from(vec![
            Span::styled(format!("{marker}{label:<16}"), style),
            Span::raw(value.clone()),
        ]));
    }
    lines.push(Line::from(Span::styled(
        kind.hint(),
        Style::new().fg(Color::DarkGray),
    )));
    lines.push(Line::default());
    lines.push(Line::from(match preview {
        None => Span::styled(
            "  e.g. Amazon.* matches every description starting with Amazon",
            Style::new().fg(Color::DarkGray),
        ),
        Some(Ok(note)) => Span::styled(format!("  {note}"), Style::new().fg(Color::Green)),
        Some(Err(problem)) => Span::styled(format!("  {problem}"), Style::new().fg(Color::Red)),
    }));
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

/// A list's name filter box; shows the cursor while typing.
pub fn render_filter(frame: &mut Frame, area: Rect, filter: &ListFilter) {
    let block = panel("Filter (/)", filter.editing);
    let inner = block.inner(area);
    let text = if filter.text.is_empty() && !filter.editing {
        Span::styled(
            "press / to filter by name",
            Style::new().fg(Color::DarkGray),
        )
    } else {
        Span::raw(filter.text.as_str())
    };
    frame.render_widget(Paragraph::new(Line::from(text)).block(block), area);
    let x = u16::try_from(Span::raw(filter.text.as_str()).width()).unwrap_or(u16::MAX);
    if filter.editing && x < inner.width {
        frame.set_cursor_position((inner.x + x, inner.y));
    }
}

fn render_confirm(frame: &mut Frame, area: Rect, message: &str) {
    // Room for the message wrapped at the dialog's inner width, a blank
    // line, the hint and the borders.
    let wrapped = Span::raw(message).width() / 66 + 1;
    let dialog = popup(area, 70, u16::try_from(wrapped + 4).unwrap_or(u16::MAX));
    frame.render_widget(Clear, dialog);
    let lines = vec![
        Line::from(message),
        Line::default(),
        Line::from(Span::styled(
            "y/Enter = yes · n/Esc = no",
            Style::new().fg(Color::DarkGray),
        )),
    ];
    let block = panel("Confirm", true).border_style(Style::new().fg(Color::Yellow));
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        dialog,
    );
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::style::{Color, Modifier};

    use super::*;
    use crate::app::{Page, Status};
    use crate::test_support::{ch, ctrl, data, key, today};
    use ratatui::crossterm::event::KeyCode;

    /// Loaded data, on the Entry page where most render tests start.
    fn loaded() -> App {
        let mut app = App::new(today());
        app.set_data(data());
        app.page = Page::Entry;
        app
    }

    fn draw(app: &App) -> Buffer {
        draw_sized(app, 160, 32)
    }

    fn draw_sized(app: &App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(app, frame)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn lines(buffer: &Buffer) -> Vec<String> {
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect()
            })
            .collect()
    }

    fn screen(buffer: &Buffer) -> String {
        lines(buffer).join("\n")
    }

    /// Cell position of the first occurrence of `needle`.
    fn find(buffer: &Buffer, needle: &str) -> (u16, u16) {
        lines(buffer)
            .iter()
            .enumerate()
            .find_map(|(y, line)| {
                let byte = line.find(needle)?;
                let x = line[..byte].chars().count();
                Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
            })
            .unwrap_or_else(|| panic!("`{needle}` not on screen:\n{}", screen(buffer)))
    }

    fn fg_at(buffer: &Buffer, needle: &str) -> Option<Color> {
        buffer[find(buffer, needle)].fg.into()
    }

    mod low_balance {
        use super::*;
        use txn_core::{AccountId, LowBalanceLimit, Money};

        const WARNING: &str =
            "Empower Checking drops to $299.18 on 12/1/2026 (in 7 days), below its $300.00 limit";

        /// Loaded data with a $300 limit on Empower Checking, which drops to
        /// $299.18 on 12/1 (in 7 days), on `page`.
        fn limited(page: Page) -> App {
            let mut data = data();
            data.low_balance_limits = vec![LowBalanceLimit {
                account: AccountId(1),
                limit: Money::from_cents(30_000),
            }];
            let mut app = App::new(today());
            app.set_data(data);
            app.preferences.checklist_hidden = true;
            app.page = page;
            app
        }

        #[test]
        fn summary_shows_the_warning() {
            let text = screen(&draw(&limited(Page::Summary)));
            assert!(text.contains(WARNING), "{text}");
        }

        #[test]
        fn summary_follows_the_lookahead_days() {
            let mut app = limited(Page::Summary);
            app.lookahead.days = 3;
            let text = screen(&draw(&app));
            assert!(!text.contains("Low balance"), "{text}");
        }

        #[test]
        fn summary_has_no_warning_without_limits() {
            let mut app = limited(Page::Summary);
            app.data.low_balance_limits.clear();
            let text = screen(&draw(&app));
            assert!(!text.contains("Low balance"), "{text}");
        }

        #[test]
        fn lookahead_shows_the_warning() {
            let text = screen(&draw(&limited(Page::Lookahead)));
            assert!(text.contains(WARNING), "{text}");
        }

        #[test]
        fn lookahead_colours_low_cells_red() {
            let buffer = draw(&limited(Page::Lookahead));
            let (_, warning_row) = find(&buffer, WARNING);
            let low = lines(&buffer)
                .iter()
                .enumerate()
                .skip(usize::from(warning_row) + 1)
                .find_map(|(y, line)| {
                    let byte = line.find("$299.18")?;
                    let x = line[..byte].chars().count();
                    Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
                })
                .unwrap();
            assert_eq!(buffer[low].fg, Color::Red);
        }

        #[test]
        fn l_opens_the_dialog_on_accounts() {
            let mut app = limited(Page::Accounts);
            app.handle_key(key(KeyCode::Right));
            app.handle_key(ch('l'));
            let text = screen(&draw(&app));
            assert!(
                text.contains("Low balance: Empower Checking") && text.contains("300.00"),
                "{text}"
            );
        }
    }

    mod empty_states {
        use super::*;
        use crate::test_support::category;
        use txn_core::messages::{
            IMPORT_NO_ROWS, NO_ACCOUNTS_YET, NO_BUDGETS_YET, NO_CATEGORIES_MATCH,
            NO_CATEGORIES_YET, NO_REPEATS_YET, NO_TRACKED_ACCOUNTS, NO_TRANSACTIONS_MATCH,
            NO_TRANSACTIONS_YET, NOT_CHARTED_KEYS, NOTHING_ON_DATE, NOTHING_UPCOMING,
        };

        /// An app with no data at all, on `page`, with the checklist hidden.
        fn blank(page: Page) -> App {
            let mut app = App::new(today());
            app.page = page;
            app.preferences.checklist_hidden = true;
            app
        }

        /// The screen with line breaks and runs of spaces collapsed, so a
        /// wrapped sentence can be searched for.
        fn flat(app: &App) -> String {
            screen(&draw_sized(app, 160, 40))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        }

        /// Whether the screen shows the start of `text` (a narrow panel
        /// wraps the rest onto lines shared with its neighbour).
        fn shows(app: &App, text: &str) -> bool {
            let start: String = text.chars().take(18).collect();
            let words = start.split_whitespace().collect::<Vec<_>>().join(" ");
            flat(app).contains(&words)
        }

        #[test]
        fn accounts_grid_says_to_type_or_import_transactions() {
            let app = blank(Page::Accounts);
            assert!(
                shows(&app, NO_TRANSACTIONS_YET)
                    && shows(&app, "Go to Entry (F2) · Go to Import (F8)"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn lookahead_without_accounts_says_to_add_one() {
            let app = blank(Page::Lookahead);
            assert!(
                shows(&app, NO_ACCOUNTS_YET) && shows(&app, "Go to Entry (F2)"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn lookahead_without_tracked_accounts_points_at_accounts() {
            let mut app = loaded();
            app.page = Page::Lookahead;
            let mut data = app.data.clone();
            for account in &mut data.accounts {
                account.tracked = false;
            }
            app.set_data(data);
            assert!(
                shows(&app, NO_TRACKED_ACCOUNTS) && shows(&app, "Go to Accounts (F6)"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn entry_lists_say_why_they_are_empty() {
            let app = blank(Page::Entry);
            assert!(
                shows(&app, NO_ACCOUNTS_YET)
                    && shows(&app, NOTHING_ON_DATE)
                    && shows(&app, NOTHING_UPCOMING),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn repeats_without_any_point_at_entry() {
            let app = blank(Page::Repeats);
            assert!(
                shows(&app, NO_REPEATS_YET) && shows(&app, "Go to Entry (F2)"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn transactions_without_any_point_at_entry_and_import() {
            let app = blank(Page::Transactions);
            assert!(
                shows(&app, NO_TRANSACTIONS_YET)
                    && shows(&app, "Go to Entry (F2) · Go to Import (F8)"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn a_filter_hiding_every_transaction_names_the_clear_key() {
            let mut app = loaded();
            app.page = Page::Transactions;
            app.transactions.view.filter.text = "zzzz".into();
            assert!(
                shows(&app, NO_TRANSACTIONS_MATCH)
                    && shows(&app, "Ctrl+U clears a box")
                    && !shows(&app, "Go to"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn a_filter_hiding_every_category_names_the_clear_key() {
            let mut app = loaded();
            app.page = Page::Categories;
            app.categories.filter.text = "zzzz".into();
            assert!(
                shows(&app, NO_CATEGORIES_MATCH) && shows(&app, "Ctrl+U to clear the filter"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn only_the_built_in_categories_point_at_entry() {
            let mut app = loaded();
            app.page = Page::Categories;
            let mut data = app.data.clone();
            data.categories = vec![category(1, "Other"), category(2, "Start")];
            app.set_data(data);
            assert!(
                shows(&app, NO_CATEGORIES_YET) && shows(&app, "Go to Entry"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn own_categories_leave_no_note() {
            let mut app = loaded();
            app.page = Page::Categories;
            assert!(!shows(&app, NO_CATEGORIES_YET), "{}", flat(&app));
        }

        #[test]
        fn summary_balances_and_budgets_say_what_to_do() {
            let app = blank(Page::Summary);
            assert!(
                shows(&app, NO_ACCOUNTS_YET)
                    && shows(&app, NO_BUDGETS_YET)
                    && shows(&app, "Go to Categories"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn summary_chart_says_which_key_plots_an_account() {
            let mut app = loaded();
            app.page = Page::Summary;
            app.preferences.checklist_hidden = true;
            // Take both tracked accounts off the chart.
            app.handle_key(ch(' '));
            app.handle_key(key(KeyCode::Down));
            app.handle_key(ch(' '));
            assert!(shows(&app, NOT_CHARTED_KEYS), "{}", flat(&app));
        }

        #[test]
        fn a_folded_empty_budgets_panel_is_not_drawn() {
            let mut app = blank(Page::Summary);
            app.preferences
                .set_folded(txn_core::SummarySection::Budgets, true);
            assert!(!shows(&app, NO_BUDGETS_YET), "{}", flat(&app));
        }

        #[test]
        fn existing_budgets_replace_the_empty_note() {
            let mut app = loaded();
            app.page = Page::Summary;
            app.preferences.checklist_hidden = true;
            app.data.budgets = vec![crate::test_support::budget(
                1,
                &category(2, "Groceries"),
                2026,
                1,
                30_000,
            )];
            assert!(!shows(&app, NO_BUDGETS_YET), "{}", flat(&app));
        }

        #[test]
        fn month_table_without_transactions_points_at_entry_and_import() {
            let mut app = blank(Page::Summary);
            app.handle_key(key(KeyCode::Tab));
            assert!(
                shows(&app, NO_TRANSACTIONS_YET)
                    && shows(&app, "Go to Entry (F2) · Go to Import (F8)"),
                "{}",
                flat(&app)
            );
        }

        #[test]
        fn an_import_with_no_rows_says_so() {
            let mut app = loaded();
            app.page = Page::Import;
            app.import
                .load_text("bad.csv", "Date,Description,Amount\nnotadate,Foo,5\n");
            app.import.load_rows();
            assert!(shows(&app, IMPORT_NO_ROWS), "{}", flat(&app));
        }
    }

    mod help_overlay {
        use super::*;

        fn on_page(page: Page) -> App {
            let mut app = loaded();
            app.page = page;
            app.preferences.checklist_hidden = true;
            app
        }

        #[test]
        fn every_page_footer_mentions_the_help_key() {
            for page in Page::ALL {
                let mut app = on_page(page);
                // The Entry form opens on a text box; Save is not one.
                app.entry.focus = crate::editor::Field::Save;
                let text = screen(&draw(&app));
                assert!(text.contains("? help"), "{page:?}\n{text}");
            }
        }

        #[test]
        fn the_summary_footer_shows_help_at_a_hundred_columns() {
            let mut app = on_page(Page::Summary);
            for _ in 0..3 {
                let footer = lines(&draw_sized(&app, 100, 30)).pop().unwrap();
                assert!(footer.trim_end().ends_with("? help"), "{footer}");
                app.handle_key(key(KeyCode::Tab));
            }
        }

        #[test]
        fn the_overlay_lists_the_pages_keys_and_the_global_keys() {
            let mut app = on_page(Page::Repeats);
            app.handle_key(ch('?'));
            let text = screen(&draw_sized(&app, 120, 40));
            assert!(
                text.contains("Select a repeat")
                    && text.contains("Everywhere")
                    && text.contains("Sync with the server now"),
                "{text}"
            );
        }

        #[test]
        fn the_overlay_footer_says_how_to_close_it() {
            let mut app = on_page(Page::Repeats);
            app.handle_key(ch('?'));
            assert!(screen(&draw(&app)).contains("Esc or ? close"));
        }

        #[test]
        fn summary_help_lists_the_focused_parts_keys() {
            let mut app = on_page(Page::Summary);
            app.handle_key(ch('?'));
            let balances = screen(&draw_sized(&app, 120, 40));
            app.handle_key(ch('?'));
            app.handle_key(key(KeyCode::Tab));
            app.handle_key(ch('?'));
            let month = screen(&draw_sized(&app, 120, 40));
            assert!(
                balances.contains("Show or hide it on the chart")
                    && month.contains("Select a row")
                    && !month.contains("Show or hide it on the chart"),
                "{balances}\n{month}"
            );
        }

        #[test]
        fn a_short_terminal_scrolls_the_overlay() {
            let mut app = on_page(Page::Accounts);
            app.handle_key(ch('?'));
            let before = screen(&draw_sized(&app, 100, 14));
            for _ in 0..40 {
                app.handle_key(key(KeyCode::Down));
                draw_sized(&app, 100, 14);
            }
            let after = screen(&draw_sized(&app, 100, 14));
            assert!(
                !before.contains("Quit from anywhere") && after.contains("Quit from anywhere"),
                "{before}\n{after}"
            );
        }

        #[test]
        fn home_returns_to_the_top() {
            let mut app = on_page(Page::Accounts);
            app.handle_key(ch('?'));
            draw_sized(&app, 100, 14);
            app.handle_key(key(KeyCode::End));
            app.handle_key(key(KeyCode::Home));
            assert_eq!(app.help.as_ref().unwrap().scroll, 0);
        }
    }

    mod chrome {
        use super::*;

        #[test]
        fn navigation_lists_pages_in_order() {
            let first_line = lines(&draw(&loaded()))[0].clone();
            let positions: Vec<usize> = Page::ALL
                .iter()
                .map(|p| first_line.find(p.title()).unwrap())
                .collect();
            assert!(positions.is_sorted(), "{first_line}");
        }

        #[test]
        fn footer_shows_page_shortcuts() {
            assert!(screen(&draw(&loaded())).contains("F1-F9/Alt+1-9"));
        }

        #[test]
        fn footer_shows_the_sync_key() {
            assert!(screen(&draw(&loaded())).contains("F12 sync"));
        }

        #[test]
        fn footer_shows_the_sync_key_while_confirming() {
            let mut app = loaded();
            app.page = Page::Repeats;
            app.handle_key(ch('d'));
            assert!(screen(&draw(&app)).contains("F12 sync"));
        }

        #[test]
        fn error_status_is_red() {
            let mut app = loaded();
            app.status = Some(Status::error("boom happened"));
            assert_eq!(fg_at(&draw(&app), "boom happened"), Some(Color::Red));
        }

        #[test]
        fn success_status_is_green() {
            let mut app = loaded();
            app.status = Some(Status::info("Saved it"));
            assert_eq!(fg_at(&draw(&app), "Saved it"), Some(Color::Green));
        }

        #[test]
        fn confirmation_dialog_shows_question() {
            let mut app = loaded();
            app.page = Page::Repeats;
            app.handle_key(ch('d'));
            assert!(screen(&draw(&app)).contains("Delete repeat \"Rent\""));
        }
    }

    mod budgets {
        use super::*;
        use crate::test_support::{budget, category};

        /// Groceries budgeted $300 from January: November's $200.82 is
        /// within it.
        fn budgeted(cents: i64) -> App {
            let mut app = loaded();
            app.data.budgets = vec![budget(1, &category(2, "Groceries"), 2026, 1, cents)];
            app
        }

        fn on(app: &mut App, page: Page) {
            app.page = page;
        }

        /// The Summary page focused on its month table.
        fn on_details(app: &mut App) {
            app.page = Page::Summary;
            app.handle_key(key(KeyCode::Tab));
        }

        #[test]
        fn categories_show_this_months_budget() {
            let mut app = budgeted(30_000);
            on(&mut app, Page::Categories);
            assert!(screen(&draw(&app)).contains("$300.00"));
        }

        #[test]
        fn categories_without_a_budget_have_a_budget_heading_only() {
            let mut app = loaded();
            on(&mut app, Page::Categories);
            let text = screen(&draw(&app));
            assert!(text.contains("Budget") && !text.contains("$300.00"));
        }

        #[test]
        fn budget_dialog_shows_title_and_history() {
            let mut app = budgeted(30_000);
            on(&mut app, Page::Categories);
            app.handle_key(ch('b'));
            let text = screen(&draw(&app));
            assert!(
                text.contains("Budget for \"Groceries\"") && text.contains("$300.00 from Jan 2026")
            );
        }

        #[test]
        fn details_month_table_has_budget_and_left_columns() {
            let mut app = budgeted(30_000);
            on_details(&mut app);
            let text = screen(&draw(&app));
            assert!(text.contains("Left") && text.contains("$99.18"), "{text}");
        }

        #[test]
        fn left_is_green_within_the_budget() {
            let mut app = budgeted(30_000);
            on_details(&mut app);
            assert_eq!(fg_at(&draw(&app), "$99.18"), Some(Color::Green));
        }

        #[test]
        fn left_is_red_over_the_budget() {
            let mut app = budgeted(10_000);
            on_details(&mut app);
            assert_eq!(fg_at(&draw(&app), "-$100.82"), Some(Color::Red));
        }

        #[test]
        fn no_budgets_means_no_left_column() {
            let mut app = loaded();
            on_details(&mut app);
            assert!(!screen(&draw(&app)).contains("Left"));
        }

        #[test]
        fn a_narrow_terminal_drops_the_budget_columns() {
            let mut app = budgeted(30_000);
            on_details(&mut app);
            assert!(!screen(&draw_sized(&app, 90, 32)).contains("Left"));
        }

        #[test]
        fn year_cells_are_coloured_by_the_budget() {
            let mut app = budgeted(10_000);
            on_details(&mut app);
            app.handle_key(key(KeyCode::Tab));
            assert_eq!(fg_at(&draw(&app), "200.82"), Some(Color::Red));
        }

        #[test]
        fn summary_shows_the_budgets_panel() {
            let mut app = budgeted(30_000);
            on(&mut app, Page::Summary);
            let text = screen(&draw(&app));
            assert!(
                text.contains("Budgets")
                    && text.contains("$200.82 / $300.00")
                    && text.contains("█"),
                "{text}"
            );
        }

        #[test]
        fn summary_panel_total_line_is_shown() {
            let mut app = budgeted(30_000);
            on(&mut app, Page::Summary);
            assert!(screen(&draw(&app)).contains("Spent $200.82 of $300.00"));
        }

        #[test]
        fn summary_without_budgets_says_how_to_set_one() {
            let mut app = loaded();
            on(&mut app, Page::Summary);
            let text = screen(&draw(&app));
            assert!(
                text.contains("Budgets") && text.contains("No budgets yet"),
                "{text}"
            );
        }

        #[test]
        fn summary_panel_is_left_off_when_there_is_no_room() {
            let mut app = budgeted(30_000);
            on(&mut app, Page::Summary);
            assert!(!screen(&draw_sized(&app, 100, 12)).contains("Budgets"));
        }

        #[test]
        fn over_budget_bar_is_red() {
            let mut app = budgeted(10_000);
            on(&mut app, Page::Summary);
            assert_eq!(fg_at(&draw(&app), "█"), Some(Color::Red));
        }
    }

    mod summary {
        use txn_core::chart::SERIES_COLORS_DARK;

        use super::*;

        fn on_page() -> App {
            let mut app = loaded();
            app.page = Page::Summary;
            app
        }

        fn bg_at(buffer: &Buffer, needle: &str) -> Option<Color> {
            buffer[find(buffer, needle)].bg.into()
        }

        #[test]
        fn is_shown_on_launch() {
            let mut app = App::new(today());
            app.set_data(data());
            assert!(screen(&draw(&app)).contains("◀ November 2026 ▶"));
        }

        #[test]
        fn has_account_start_and_end_columns() {
            let screen = screen(&draw(&on_page()));
            assert!(
                screen.contains("Account") && screen.contains("Start") && screen.contains("End")
            );
        }

        #[test]
        fn lists_tracked_accounts_only() {
            let screen = screen(&draw(&on_page()));
            assert!(screen.contains("Ally Savings") && !screen.contains("Nat Grid"));
        }

        #[test]
        fn rising_end_balance_is_green() {
            assert_eq!(bg_at(&draw(&on_page()), "$799.18"), Some(Color::Green));
        }

        #[test]
        fn falling_end_balance_is_red() {
            assert_eq!(bg_at(&draw(&on_page()), "-$1,000.00"), Some(Color::Red));
        }

        #[test]
        fn unchanged_end_balance_is_yellow() {
            assert_eq!(change_style(Tone::Zero).bg, Some(Color::Yellow));
        }

        #[test]
        fn total_row_sums_end_balances() {
            assert!(screen(&draw(&on_page())).contains("-$200.82"));
        }

        #[test]
        fn right_arrow_shows_next_month() {
            let mut app = on_page();
            app.handle_key(key(KeyCode::Right));
            assert!(screen(&draw(&app)).contains("December 2026"));
        }

        #[test]
        fn go_to_month_prompt_is_shown() {
            let mut app = on_page();
            app.handle_key(ch('g'));
            assert!(screen(&draw(&app)).contains("Go to Month"));
        }

        #[test]
        fn footer_explains_month_keys() {
            assert!(screen(&draw(&on_page())).contains("←→ month · Tab part"));
        }

        #[test]
        fn footer_explains_chart_keys() {
            assert!(screen(&draw(&on_page())).contains("Space chart"));
        }

        #[test]
        fn chart_is_titled_with_month() {
            assert!(screen(&draw(&on_page())).contains("Balances · November 2026"));
        }

        #[test]
        fn chart_legend_names_plotted_accounts() {
            let screen = screen(&draw(&on_page()));
            assert_eq!(screen.matches("Empower Checking").count(), 2, "{screen}");
        }

        #[test]
        fn charted_account_swatch_uses_its_series_colour() {
            let [r, g, b] = rgb_bytes(SERIES_COLORS_DARK[0]);
            assert_eq!(fg_at(&draw(&on_page()), "●"), Some(Color::Rgb(r, g, b)));
        }

        #[test]
        fn hidden_account_shows_hollow_swatch() {
            let mut app = on_page();
            app.handle_key(ch(' '));
            let screen = screen(&draw(&app));
            assert!(screen.contains("○ Ally Savings"), "{screen}");
        }

        #[test]
        fn empty_chart_explains_how_to_add_accounts() {
            let mut app = on_page();
            app.handle_key(ch(' '));
            app.handle_key(key(KeyCode::Down));
            app.handle_key(ch(' '));
            assert!(screen(&draw(&app)).contains("No accounts charted"));
        }
    }

    mod summary_parts {
        use txn_core::details::Compare;

        use super::*;

        fn on_part(tabs: usize) -> App {
            let mut app = loaded();
            app.page = Page::Summary;
            // The fixture has no starting balance, so the first-run
            // checklist would show; it has its own tests below.
            app.preferences.checklist_hidden = true;
            for _ in 0..tabs {
                app.handle_key(key(KeyCode::Tab));
            }
            app
        }

        fn budgeted() -> App {
            let mut app = on_part(1);
            app.data.budgets = vec![crate::test_support::budget(
                1,
                &crate::test_support::category(2, "Groceries"),
                2026,
                1,
                30_000,
            )];
            app
        }

        fn month() -> txn_core::Month {
            txn_core::Month::new(2026, 11).unwrap()
        }

        /// The month table's column heading line.
        fn header_line(text: &str) -> &str {
            text.lines()
                .find(|l| l.contains("Category") && l.contains("Month"))
                .unwrap_or("")
        }

        fn all_folded(app: &mut App) {
            for section in txn_core::SummarySection::ALL {
                app.preferences.set_folded(section, true);
            }
        }

        fn folded(sections: &[txn_core::SummarySection]) -> App {
            let mut app = on_part(0);
            for section in sections {
                app.preferences.set_folded(*section, true);
            }
            app
        }

        /// The first-run checklist shows: the fixture has no starting balance.
        fn with_checklist() -> App {
            let mut app = on_part(0);
            app.preferences.checklist_hidden = false;
            app
        }

        #[test]
        fn the_section_line_heads_each_section() {
            let text = screen(&draw(&on_part(1)));
            assert!(text.contains("Debit $200.82 · ▲ $200.82 vs Oct"), "{text}");
        }

        #[test]
        fn the_section_line_has_the_budget_piece() {
            let text = screen(&draw_sized(&budgeted(), 160, 24));
            assert!(text.contains("$99.18 left of $300.00"), "{text}");
        }

        #[test]
        fn the_change_piece_is_coloured_like_the_change_cells() {
            let buffer = draw_sized(&budgeted(), 160, 24);
            assert_eq!(fg_at(&buffer, "▲ $200.82 vs Oct"), Some(Color::Red));
        }

        #[test]
        fn the_budget_piece_is_coloured_like_the_left_cell() {
            let buffer = draw_sized(&budgeted(), 160, 24);
            assert_eq!(fg_at(&buffer, "$99.18 left"), Some(Color::Green));
        }

        #[test]
        fn the_total_piece_is_plain() {
            let buffer = draw_sized(&budgeted(), 160, 24);
            assert_eq!(fg_at(&buffer, "Debit $200.82"), Some(Color::White));
        }

        #[test]
        fn the_section_line_stays_with_its_section_when_the_table_scrolls() {
            let mut app = on_part(1);
            app.summary.selected = 4;
            let text = screen(&draw_sized(&app, 160, 12));
            assert!(text.contains("Transfers $1,000.00"), "{text}");
        }

        #[test]
        fn a_folded_part_is_marked_in_the_parts_line() {
            let app = folded(&[txn_core::SummarySection::Month]);
            let text = screen(&draw(&app));
            assert!(text.contains("Balances | ▸ Month | Year (Tab)"), "{text}");
        }

        #[test]
        fn tab_skips_a_folded_part() {
            let mut app = folded(&[txn_core::SummarySection::Month]);
            app.handle_key(key(KeyCode::Tab));
            let text = screen(&draw(&app));
            assert!(
                text.contains("Year to Date") && !text.contains("Month to Date"),
                "{text}"
            );
        }

        #[test]
        fn a_folded_focused_part_is_not_drawn() {
            let app = folded(&[txn_core::SummarySection::Balances]);
            let text = screen(&draw(&app));
            assert!(
                !text.contains("┌ Accounts") && text.contains("Month to Date"),
                "{text}"
            );
        }

        #[test]
        fn the_tall_layout_leaves_out_a_folded_balances_part() {
            let mut app = on_part(1);
            app.preferences
                .set_folded(txn_core::SummarySection::Balances, true);
            let text = screen(&draw_sized(&app, 160, 41));
            assert!(
                !text.contains("┌ Accounts") && text.contains("Month to Date"),
                "{text}"
            );
        }

        #[test]
        fn a_folded_chart_is_not_drawn() {
            let app = folded(&[txn_core::SummarySection::Chart]);
            let text = screen(&draw(&app));
            assert!(
                text.contains("┌ Accounts") && !text.contains("Balances · November"),
                "{text}"
            );
        }

        #[test]
        fn the_chart_shows_when_not_folded() {
            let text = screen(&draw(&on_part(0)));
            assert!(text.contains("Balances · November"), "{text}");
        }

        #[test]
        fn the_net_worth_chart_shows_when_not_folded() {
            let text = screen(&draw(&on_part(0)));
            assert!(text.contains("┌ Net worth · "), "{text}");
        }

        #[test]
        fn the_net_worth_chart_says_where_it_ends_up() {
            let app = on_part(0);
            let line = app.data.net_worth(app.today).line().unwrap();
            let text = screen(&draw(&app));
            assert!(text.contains(&line), "{text}");
        }

        #[test]
        fn a_folded_net_worth_chart_is_not_drawn() {
            let app = folded(&[txn_core::SummarySection::NetWorth]);
            let text = screen(&draw(&app));
            assert!(
                text.contains("Balances · November") && !text.contains("┌ Net worth"),
                "{text}"
            );
        }

        #[test]
        fn the_net_worth_chart_fills_the_space_of_a_folded_chart() {
            let app = folded(&[txn_core::SummarySection::Chart]);
            let text = screen(&draw(&app));
            assert!(text.contains("┌ Net worth · "), "{text}");
        }

        #[test]
        fn the_tall_layout_draws_the_net_worth_chart_beside_the_chart() {
            let text = screen(&draw_sized(&on_part(1), 160, 41));
            assert!(
                text.contains("Balances · November") && text.contains("┌ Net worth · "),
                "{text}"
            );
        }

        #[test]
        fn a_folded_budgets_panel_is_not_drawn() {
            let mut app = budgeted();
            app.page = Page::Summary;
            app.summary.part = crate::pages::summary::SummaryPart::Balances;
            let shown = screen(&draw(&app));
            app.preferences
                .set_folded(txn_core::SummarySection::Budgets, true);
            let hidden = screen(&draw(&app));
            assert!(
                shown.contains(txn_core::messages::BUDGETS_TITLE)
                    && !hidden.contains(txn_core::messages::BUDGETS_TITLE),
                "{shown}"
            );
        }

        #[test]
        fn every_part_folded_shows_one_line() {
            let mut app = on_part(0);
            all_folded(&mut app);
            let text = screen(&draw_sized(&app, 160, 24));
            assert!(
                text.contains(txn_core::messages::ALL_PARTS_FOLDED),
                "{text}"
            );
        }

        #[test]
        fn every_part_folded_draws_no_table() {
            let mut app = on_part(0);
            all_folded(&mut app);
            let text = screen(&draw_sized(&app, 160, 24));
            assert!(
                !text.contains("┌ Accounts") && !text.contains("Month to Date"),
                "{text}"
            );
        }

        #[test]
        fn the_help_lists_the_fold_keys() {
            let mut app = on_part(0);
            app.handle_key(ch('?'));
            let text = screen(&draw_sized(&app, 160, 40));
            assert!(
                text.contains("Fold the focused part away")
                    && text.contains("Unfold every folded part"),
                "{text}"
            );
        }

        #[test]
        fn the_footer_names_u_when_every_part_is_folded() {
            let mut app = on_part(0);
            all_folded(&mut app);
            assert!(screen(&draw(&app)).contains("u unfold all"));
        }

        #[test]
        fn folding_from_another_device_changes_the_page() {
            let mut app = on_part(0);
            app.apply_settings(txn_core::api::SettingsResponse {
                settings: txn_core::UserSettings {
                    folded: vec![txn_core::SummarySection::Balances],
                    ..txn_core::UserSettings::default()
                },
                settings_version: 2,
            });
            let text = screen(&draw(&app));
            assert!(
                !text.contains("┌ Accounts") && text.contains("Month to Date"),
                "{text}"
            );
        }

        #[test]
        fn the_checklist_shows_the_title_and_progress() {
            let text = screen(&draw_sized(&with_checklist(), 160, 40));
            assert!(text.contains("Getting started · 2 of 3 done"), "{text}");
        }

        #[test]
        fn the_checklist_marks_done_and_open_steps() {
            let text = screen(&draw_sized(&with_checklist(), 160, 40));
            assert!(
                text.contains("✓ Add an account you track")
                    && text.contains("☐ Set its starting balance"),
                "{text}"
            );
        }

        #[test]
        fn the_checklist_wraps_the_help_of_an_open_step() {
            let text = screen(&draw_sized(&with_checklist(), 60, 40));
            assert!(text.contains("category Start."), "{text}");
        }

        #[test]
        fn the_checklist_names_the_page_keys() {
            let text = screen(&draw_sized(&with_checklist(), 160, 40));
            assert!(text.contains("Go to Entry (F2)"), "{text}");
        }

        #[test]
        fn the_checklist_names_the_hide_key() {
            let text = screen(&draw_sized(&with_checklist(), 160, 40));
            assert!(
                text.contains(&format!("h {}", txn_core::messages::HIDE_CHECKLIST)),
                "{text}"
            );
        }

        #[test]
        fn a_short_terminal_gets_only_the_step_titles() {
            let text = screen(&draw_sized(&with_checklist(), 160, 26));
            assert!(
                text.contains("☐ Set its starting balance") && !text.contains("Go to Entry"),
                "{text}"
            );
        }

        #[test]
        fn a_very_short_terminal_has_no_checklist() {
            let text = screen(&draw_sized(&with_checklist(), 160, 12));
            assert!(!text.contains("Getting started"), "{text}");
        }

        #[test]
        fn the_checklist_shows_above_every_part() {
            let mut app = with_checklist();
            app.handle_key(key(KeyCode::Tab));
            assert!(screen(&draw_sized(&app, 160, 40)).contains("Getting started"));
        }

        #[test]
        fn a_hidden_checklist_is_gone() {
            let mut app = with_checklist();
            app.preferences.checklist_hidden = true;
            assert!(!screen(&draw_sized(&app, 160, 40)).contains("Getting started"));
        }

        #[test]
        fn h_hides_it_through_a_settings_save() {
            let mut app = with_checklist();
            let command = app.handle_key(ch('h'));
            assert!(matches!(
                command,
                Some(crate::command::Command::SaveSettings { ref settings, .. }) if settings.checklist_hidden
            ));
        }

        #[test]
        fn it_is_gone_after_the_save_completes() {
            let mut app = with_checklist();
            let command = app.handle_key(ch('h')).unwrap();
            app.complete(
                &command,
                Ok(crate::command::Completion {
                    data: None,
                    outcome: crate::command::Outcome::SettingsSaved(
                        crate::command::SettingChange::ChecklistHidden,
                        Some(2),
                    ),
                }),
            );
            assert!(!screen(&draw_sized(&app, 160, 40)).contains("Getting started"));
        }

        #[test]
        fn folding_saves_without_a_status_message() {
            let mut app = on_part(0);
            let command = app.handle_key(ch('f')).unwrap();
            app.complete(
                &command,
                Ok(crate::command::Completion {
                    data: None,
                    outcome: crate::command::Outcome::SettingsSaved(
                        crate::command::SettingChange::Folding,
                        Some(2),
                    ),
                }),
            );
            assert!(
                app.status.is_none()
                    && app
                        .preferences
                        .is_folded(txn_core::SummarySection::Balances)
            );
        }

        #[test]
        fn there_is_no_details_tab() {
            assert!(!lines(&draw(&loaded()))[0].contains("Details"));
        }

        #[test]
        fn a_small_terminal_shows_only_the_balances() {
            let text = screen(&draw_sized(&on_part(0), 80, 24));
            assert!(
                text.contains("┌ Accounts") && !text.contains("Month to Date"),
                "{text}"
            );
        }

        #[test]
        fn a_small_terminal_shows_only_the_focused_table() {
            let text = screen(&draw_sized(&on_part(1), 80, 24));
            assert!(
                !text.contains("┌ Accounts") && text.contains("Month to Date"),
                "{text}"
            );
        }

        #[test]
        fn a_tall_terminal_shows_the_balances_above_the_month_table() {
            let buffer = draw_sized(&on_part(1), 160, 41);
            assert!(find(&buffer, "┌ Accounts").1 < find(&buffer, "Month to Date").1);
        }

        #[test]
        fn a_tall_terminal_shows_the_balances_above_the_year_table() {
            let buffer = draw_sized(&on_part(2), 160, 41);
            assert!(find(&buffer, "┌ Accounts").1 < find(&buffer, "Year to Date").1);
        }

        #[test]
        fn one_row_short_of_tall_shows_only_the_table() {
            let text = screen(&draw_sized(&on_part(1), 160, 40));
            assert!(!text.contains("┌ Accounts"), "{text}");
        }

        #[test]
        fn the_balances_have_a_highlighted_border_when_focused() {
            let buffer = draw_sized(&on_part(0), 160, 41);
            assert_eq!(fg_at(&buffer, "┌ Accounts"), Some(Color::Cyan));
        }

        #[test]
        fn the_balances_border_is_dim_when_a_table_is_focused() {
            let buffer = draw_sized(&on_part(1), 160, 41);
            assert_eq!(fg_at(&buffer, "┌ Accounts"), Some(Color::DarkGray));
        }

        #[test]
        fn the_focused_table_border_is_highlighted() {
            let buffer = draw_sized(&on_part(1), 160, 41);
            assert_eq!(fg_at(&buffer, "┌ Month to Date"), Some(Color::Cyan));
        }

        #[test]
        fn the_parts_line_names_the_parts() {
            let text = screen(&draw(&on_part(0)));
            assert!(text.contains("Balances | Month | Year (Tab)"), "{text}");
        }

        #[test]
        fn the_balances_footer_lists_chart_keys_and_tab() {
            let text = screen(&draw(&on_part(0)));
            assert!(text.contains("Space chart") && text.contains("Tab part"));
        }

        #[test]
        fn the_table_footer_lists_table_keys_not_chart_keys() {
            let text = screen(&draw(&on_part(1)));
            assert!(text.contains("s rows") && !text.contains("Space chart"));
        }

        #[test]
        fn the_controls_show_only_above_a_table() {
            assert!(!screen(&draw(&on_part(0))).contains("Show all"));
        }

        #[test]
        fn month_table_has_the_comparison_headings_after_month() {
            let text = screen(&draw(&on_part(1)));
            let heading = |c: Compare| text.find(&c.heading(month())).unwrap();
            let all = Compare::ALL.map(heading);
            assert!(
                text.find("Month ").unwrap() < all[0] && all[0] < all[1],
                "{text}"
            );
        }

        #[test]
        fn comparison_cells_use_the_core_text_and_colour() {
            let mut app = on_part(1);
            // November's $200.82 of groceries against nothing before.
            let details = app.data.details(month(), app.today, app.summary.view);
            let totals = &details.debit.total;
            let compare = Compare::PreviousMonth;
            let (text, role) = (
                compare.text(totals),
                compare.role(details.debit.flow, totals),
            );
            let expected = match role {
                txn_core::colors::ColorRole::Bad => Some(Color::Red),
                txn_core::colors::ColorRole::Good => Some(Color::Green),
                _ => Some(Color::Reset),
            };
            app.summary.part = crate::pages::summary::SummaryPart::Month;
            let buffer = draw(&app);
            assert_eq!(fg_at(&buffer, &text), expected, "{text}");
        }

        #[test]
        fn more_spending_than_the_month_before_is_red() {
            let app = on_part(1);
            let buffer = draw(&app);
            assert_eq!(fg_at(&buffer, "▲ $200.82"), Some(Color::Red));
        }

        #[test]
        fn the_line_and_total_rows_have_comparison_cells() {
            let text = screen(&draw(&on_part(1)));
            // Two cells on the line and two on the total, and the section line.
            assert_eq!(text.matches("▲ $200.82").count(), 5, "{text}");
        }

        #[test]
        fn the_month_footer_says_arrows_select_a_row() {
            assert!(screen(&draw(&on_part(1))).contains("↑↓ row"));
        }

        #[test]
        fn the_year_footer_says_arrows_scroll() {
            let text = screen(&draw(&on_part(2)));
            assert!(text.contains("↑↓ scroll") && !text.contains("select row"));
        }

        /// Whether the cell right of `needle` (a border, then a row's first
        /// cell; first on screen) is highlighted.
        fn row_selected(buffer: &Buffer, needle: &str) -> bool {
            let (x, y) = find(buffer, needle);
            buffer[(x + 1, y)].modifier.contains(Modifier::REVERSED)
        }

        #[test]
        fn the_first_row_is_selected_at_first() {
            // Income has no lines in the fixture, so its Total is first.
            let buffer = draw(&on_part(1));
            assert!(row_selected(&buffer, "Total"));
        }

        #[test]
        fn down_moves_the_highlight_to_the_next_row() {
            let mut app = on_part(1);
            app.handle_key(key(KeyCode::Down));
            let buffer = draw(&app);
            assert!(row_selected(&buffer, "│Groceries") && !row_selected(&buffer, "│Total"));
        }

        #[test]
        fn the_selected_row_is_explained_under_the_table() {
            let mut app = on_part(1);
            app.handle_key(key(KeyCode::Down));
            let details = app.data.details(month(), app.today, app.summary.view);
            let line = &details.debit.lines[0];
            let expected = Compare::PreviousMonth.explain(month(), &line.totals);
            let text = screen(&draw(&app));
            assert!(text.contains(&expected), "{expected}\n{text}");
        }

        #[test]
        fn both_comparisons_are_explained() {
            let mut app = on_part(1);
            app.handle_key(key(KeyCode::Down));
            let details = app.data.details(month(), app.today, app.summary.view);
            let totals = &details.debit.lines[0].totals;
            let text = screen(&draw(&app));
            assert!(
                text.contains(&Compare::LastYear.explain(month(), totals)),
                "{text}"
            );
        }

        #[test]
        fn a_total_row_is_selectable_and_explained() {
            let mut app = on_part(1);
            for _ in 0..2 {
                app.handle_key(key(KeyCode::Down));
            }
            let details = app.data.details(month(), app.today, app.summary.view);
            let expected = Compare::PreviousMonth.explain(month(), &details.debit.total);
            assert!(screen(&draw(&app)).contains(&expected));
        }

        #[test]
        fn a_budgeted_debit_row_explains_its_budget() {
            let mut app = budgeted();
            app.handle_key(key(KeyCode::Down));
            let text = screen(&draw(&app));
            assert!(text.contains("Budget $300.00 for Nov 2026"), "{text}");
        }

        #[test]
        fn a_budgeted_row_explains_the_year_to_date_budget() {
            let mut app = budgeted();
            app.handle_key(key(KeyCode::Down));
            let text = screen(&draw(&app));
            assert!(text.contains("Budgets of Jan–Nov 2026"), "{text}");
        }

        #[test]
        fn a_row_without_a_budget_has_no_budget_line() {
            // The first row is the Income Total, which is not budgeted.
            let app = budgeted();
            assert!(!screen(&draw(&app)).contains("Budget $300.00 for"));
        }

        #[test]
        fn the_table_scrolls_to_keep_the_selected_row_in_view() {
            let mut app = on_part(1);
            app.handle_key(ch('s'));
            app.handle_key(key(KeyCode::End));
            let buffer = draw_sized(&app, 100, 20);
            let (x, y) = find(&buffer, "Transfers");
            assert!(x < 100 && y < 20);
            let total_rows: Vec<(u16, u16)> = lines(&buffer)
                .iter()
                .enumerate()
                .filter(|(_, l)| l.contains("Total"))
                .map(|(y, _)| (0, u16::try_from(y).unwrap()))
                .collect();
            assert!(
                total_rows
                    .iter()
                    .any(|&(_, y)| buffer[(3, y)].modifier.contains(Modifier::REVERSED)),
                "{}",
                screen(&buffer)
            );
        }

        #[test]
        fn the_selection_survives_a_sync() {
            let mut app = on_part(1);
            app.handle_key(key(KeyCode::Down));
            let data = app.data.clone();
            app.set_data(data);
            assert_eq!(app.summary.selected, 1);
        }

        #[test]
        fn left_cells_show_the_tick_text() {
            let mut app = budgeted();
            app.handle_key(key(KeyCode::Down));
            assert!(screen(&draw(&app)).contains("✓ $99.18"));
        }

        #[test]
        fn year_cells_use_the_flows_shade_colour_never_red() {
            let mut app = on_part(2);
            app.handle_key(key(KeyCode::Down));
            let [r, g, b] = rgb_bytes(txn_core::details::Flow::Debit.shade_color());
            assert_eq!(fg_at(&draw(&app), "200.82"), Some(Color::Rgb(r, g, b)));
        }

        #[test]
        fn comparison_columns_are_dropped_on_a_narrow_terminal() {
            let text = screen(&draw_sized(&on_part(1), 80, 24));
            assert!(
                !header_line(&text).contains("vs Nov 2025") && text.contains("YTD"),
                "{text}"
            );
        }

        #[test]
        fn comparison_columns_fit_from_87_columns() {
            let text = screen(&draw_sized(&on_part(1), 87, 24));
            assert!(text.contains("vs Oct"), "{text}");
        }

        #[test]
        fn budget_columns_fit_from_111_columns() {
            let text = screen(&draw_sized(&budgeted(), 111, 24));
            assert!(
                text.contains("YTD Left") && !header_line(&text).contains("vs Nov 2025"),
                "{text}"
            );
        }

        #[test]
        fn budget_columns_are_dropped_below_111_columns() {
            let text = screen(&draw_sized(&budgeted(), 110, 24));
            assert!(!text.contains("YTD Left"), "{text}");
        }

        #[test]
        fn comparison_columns_go_before_the_budget_columns() {
            let text = screen(&draw_sized(&budgeted(), 111, 24));
            assert!(
                text.contains("Left") && !header_line(&text).contains("vs Nov 2025"),
                "{text}"
            );
        }

        #[test]
        fn wide_terminals_show_comparisons_and_budgets_together() {
            let text = screen(&draw_sized(&budgeted(), 160, 32));
            assert!(text.contains("Left") && text.contains("vs Oct"), "{text}");
        }

        #[test]
        fn headings_run_ytd_all_time_then_the_budget_pairs() {
            let text = screen(&draw_sized(&budgeted(), 160, 32));
            let header = text
                .lines()
                .find(|line| line.contains("All Time"))
                .unwrap_or_default();
            let at = |heading: &str| header.find(heading).unwrap_or(usize::MAX);
            let order = [
                "Month",
                "vs Oct",
                "YTD  ",
                "All Time",
                "Budget",
                "Left",
                "YTD Budget",
                "YTD Left",
            ]
            .map(at);
            assert!(order.windows(2).all(|w| w[0] < w[1]), "{header}");
        }

        #[test]
        fn the_year_table_has_no_comparison_columns() {
            assert!(!screen(&draw(&on_part(2))).contains("vs Oct"));
        }

        #[test]
        fn the_month_stays_the_same_in_every_part() {
            let mut app = on_part(0);
            app.handle_key(key(KeyCode::Right));
            app.handle_key(key(KeyCode::Tab));
            let text = screen(&draw(&app));
            assert!(
                text.contains("◀ December 2026 ▶")
                    && text.contains("Month to Date · December 2026")
            );
        }
    }

    mod details {
        use txn_core::chart::SERIES_COLORS_DARK;

        use super::*;

        fn on_page() -> App {
            let mut app = loaded();
            app.page = Page::Summary;
            app.handle_key(key(KeyCode::Tab));
            app
        }

        #[test]
        fn month_view_is_titled_with_month() {
            assert!(screen(&draw(&on_page())).contains("Month to Date · November 2026"));
        }

        #[test]
        fn month_view_has_period_columns() {
            let screen = screen(&draw(&on_page()));
            assert!(
                screen.contains("YTD") && screen.contains("All Time"),
                "{screen}"
            );
        }

        #[test]
        fn month_view_lists_category_amounts() {
            let screen = screen(&draw(&on_page()));
            assert!(
                screen.contains("Groceries")
                    && screen.contains("$200.82")
                    && screen.contains("$1,000.00"),
                "{screen}"
            );
        }

        #[test]
        fn all_time_leaves_out_future_transactions() {
            // The $500 rent on 12/1 is after "today" (11/24).
            assert!(!screen(&draw(&on_page())).contains("$700.82"));
        }

        #[test]
        fn month_view_has_no_share_bar_column() {
            assert!(!screen(&draw(&on_page())).contains("Share of month"));
        }

        #[test]
        fn pie_legend_shows_shares_of_each_ring() {
            let screen = screen(&draw(&on_page()));
            assert!(
                screen.contains("Groceries  M 100% · YTD 100% · All 100%"),
                "{screen}"
            );
        }

        #[test]
        fn pie_legend_swatch_uses_series_colour() {
            let [r, g, b] = rgb_bytes(SERIES_COLORS_DARK[0]);
            let buffer = draw(&on_page());
            assert_eq!(buffer[find(&buffer, "● Groceries")].fg, Color::Rgb(r, g, b));
        }

        #[test]
        fn pie_is_drawn_in_braille_dots() {
            assert!(
                screen(&draw(&on_page()))
                    .chars()
                    .any(|c| ('\u{2801}'..='\u{28ff}').contains(&c))
            );
        }

        #[test]
        fn pie_key_names_the_rings() {
            assert!(
                screen(&draw(&on_page()))
                    .contains("Outer: Month · Middle: Year to date · Inner: All time")
            );
        }

        #[test]
        fn year_view_has_no_pie() {
            let mut app = on_page();
            app.handle_key(key(KeyCode::Tab));
            assert!(!screen(&draw(&app)).contains("Outer: Month"));
        }

        #[test]
        fn no_data_has_no_pie() {
            let mut app = App::new(today());
            app.handle_key(key(KeyCode::Tab));
            assert!(!screen(&draw(&app)).contains("Outer: Month"));
        }

        #[test]
        fn pies_sit_below_the_table_on_a_narrow_tall_terminal() {
            let buffer = draw_sized(&on_page(), 100, 60);
            let screen = screen(&buffer);
            assert!(
                screen.contains("Outer: Month") && find(&buffer, "Outer: Month").0 < 50,
                "{screen}"
            );
            assert!(find(&buffer, "Outer: Month").1 > find(&buffer, "Month to Date").1 + 14);
        }

        #[test]
        fn small_terminal_does_not_panic_and_keeps_the_table() {
            let screen = screen(&draw_sized(&on_page(), 80, 24));
            assert!(screen.contains("Groceries"), "{screen}");
        }

        #[test]
        fn tiny_terminal_does_not_panic() {
            draw_sized(&on_page(), 20, 6);
            draw_sized(&on_page(), 120, 8);
        }

        #[test]
        fn wide_terminal_draws_pies_beside_the_table() {
            let buffer = draw_sized(&on_page(), 160, 48);
            assert!(find(&buffer, "Outer: Month").0 >= 60);
        }

        #[test]
        fn header_shows_the_row_scope_toggle_unchecked() {
            assert!(screen(&draw(&on_page())).contains("s: Show all categories [ ]"));
        }

        #[test]
        fn s_checks_the_toggle_and_lists_every_category() {
            let mut app = on_page();
            app.handle_key(ch('s'));
            let screen = screen(&draw(&app));
            assert!(
                screen.contains("s: Show all categories [x]") && screen.contains("Subscription"),
                "{screen}"
            );
        }

        #[test]
        fn account_view_toggle_names_accounts() {
            let mut app = on_page();
            app.handle_key(ch('a'));
            assert!(screen(&draw(&app)).contains("s: Show all accounts [ ]"));
        }

        #[test]
        fn active_rows_leave_out_idle_categories() {
            assert!(!screen(&draw(&on_page())).contains("Subscription"));
        }

        #[test]
        fn footer_explains_the_row_scope_key() {
            assert!(screen(&draw(&on_page())).contains("s rows"));
        }

        #[test]
        fn shows_all_three_sections() {
            let screen = screen(&draw(&on_page()));
            assert!(
                screen.contains("Income")
                    && screen.contains("Debit")
                    && screen.contains("Transfers"),
                "{screen}"
            );
        }

        #[test]
        fn tab_shows_year_view() {
            let mut app = on_page();
            app.handle_key(key(KeyCode::Tab));
            let screen = screen(&draw(&app));
            assert!(
                screen.contains("Year to Date · 2026")
                    && screen.contains("Jan")
                    && screen.contains("Dec"),
                "{screen}"
            );
        }

        #[test]
        fn year_view_shows_month_amounts_without_dollar_signs() {
            let mut app = on_page();
            app.handle_key(key(KeyCode::Tab));
            assert!(screen(&draw(&app)).contains(" 1,000.00"));
        }

        #[test]
        fn footer_explains_view_switch() {
            assert!(screen(&draw(&on_page())).contains("Tab part"));
        }

        #[test]
        fn footer_shows_every_page_shortcut() {
            assert!(screen(&draw(&on_page())).contains("F1-F9"));
        }

        #[test]
        fn footer_explains_category_account_toggle() {
            assert!(screen(&draw(&on_page())).contains("a view"));
        }

        #[test]
        fn shows_category_account_indicator() {
            assert!(screen(&draw(&on_page())).contains("Category | Account"));
        }

        fn highlighted(buffer: &Buffer, needle: &str) -> bool {
            buffer[find(buffer, needle)]
                .modifier
                .contains(Modifier::REVERSED)
        }

        #[test]
        fn indicator_highlights_category_at_first() {
            let buffer = draw(&on_page());
            assert_eq!(
                (
                    highlighted(&buffer, "Category |"),
                    highlighted(&buffer, "Account (a)")
                ),
                (true, false)
            );
        }

        #[test]
        fn indicator_highlights_account_after_a() {
            let mut app = on_page();
            app.handle_key(ch('a'));
            let buffer = draw(&app);
            assert_eq!(
                (
                    highlighted(&buffer, "Category |"),
                    highlighted(&buffer, "Account (a)")
                ),
                (false, true)
            );
        }

        #[test]
        fn first_column_is_headed_category() {
            assert!(screen(&draw(&on_page())).contains("Category     "));
        }

        #[test]
        fn account_view_heads_first_column_account() {
            let mut app = on_page();
            app.handle_key(ch('a'));
            assert!(screen(&draw(&app)).contains("Account      "));
        }

        #[test]
        fn account_view_lists_tracked_accounts() {
            let mut app = on_page();
            app.handle_key(ch('a'));
            let screen = screen(&draw(&app));
            assert!(
                screen.contains("Empower Checking") && !screen.contains("Groceries"),
                "{screen}"
            );
        }

        #[test]
        fn account_view_heads_transfers_as_transfers_out() {
            let mut app = on_page();
            app.handle_key(ch('a'));
            assert!(screen(&draw(&app)).contains("Transfers out"));
        }

        #[test]
        fn year_view_keeps_account_rows() {
            let mut app = on_page();
            app.handle_key(ch('a'));
            app.handle_key(key(KeyCode::Tab));
            // The year view's first column is 14 cells wide.
            assert!(screen(&draw(&app)).contains("Empower Checki"));
        }
    }

    mod lookahead {
        use super::*;

        fn on_page() -> App {
            let mut app = loaded();
            app.page = Page::Lookahead;
            app
        }

        #[test]
        fn tab_bar_names_the_page() {
            assert!(lines(&draw(&loaded()))[0].contains("F3 Lookahead"));
        }

        #[test]
        fn shows_the_days_input() {
            assert!(screen(&draw(&on_page())).contains("Days: 14"));
        }

        #[test]
        fn shows_tracked_account_columns() {
            assert!(screen(&draw(&on_page())).contains("Ally Savings"));
        }

        #[test]
        fn leaves_out_untracked_accounts() {
            assert!(!screen(&draw(&on_page())).contains("Nat Grid"));
        }

        #[test]
        fn has_no_total_column() {
            assert!(!screen(&draw(&on_page())).contains("Total"));
        }

        #[test]
        fn first_row_is_today() {
            assert!(screen(&draw(&on_page())).contains("11/24/2026"));
        }

        #[test]
        fn last_row_is_today_plus_days() {
            assert!(screen(&draw(&on_page())).contains("12/8/2026"));
        }

        #[test]
        fn shows_upcoming_balance() {
            assert!(screen(&draw(&on_page())).contains("299.18"));
        }

        #[test]
        fn negative_balance_is_red() {
            assert_eq!(fg_at(&draw(&on_page()), "1,000.00"), Some(Color::Red));
        }

        #[test]
        fn applied_days_change_the_rows() {
            let mut app = on_page();
            app.handle_key(key(KeyCode::Backspace));
            app.handle_key(key(KeyCode::Enter));
            assert!(!screen(&draw(&app)).contains("11/26/2026"));
        }

        #[test]
        fn footer_explains_the_days_input() {
            assert!(screen(&draw(&on_page())).contains("Enter apply"));
        }
    }

    mod account_rename {
        use super::*;

        #[test]
        fn dialog_previews_matching_accounts() {
            let mut app = loaded();
            app.page = Page::Accounts;
            app.handle_key(ch('R'));
            for c in ".*a.*".chars() {
                app.handle_key(ch(c));
            }
            let text = screen(&draw(&app));
            assert!(
                text.contains("Rename Accounts") && text.contains("they become one account"),
                "{text}"
            );
        }
    }

    mod import_rename {
        use super::*;

        #[test]
        fn dialog_previews_matching_rows() {
            let mut app = loaded();
            app.page = Page::Import;
            app.import.load_text(
                "bank.csv",
                "Date,Description,Amount
11/3/2026,AMAZON MKTP,-5
11/4/2026,Coffee,-1
",
            );
            app.import.load_rows();
            app.handle_key(ctrl('r'));
            for c in "amazon.*".chars() {
                app.handle_key(ch(c));
            }
            let text = screen(&draw(&app));
            assert!(
                text.contains("Rename Descriptions")
                    && text.contains("Matches 1 row: \"AMAZON MKTP\""),
                "{text}"
            );
        }
    }

    mod import_row_editor {
        use super::*;

        #[test]
        fn edit_dialog_shows_the_row() {
            let mut app = loaded();
            app.page = Page::Import;
            app.import.load_text(
                "bank.csv",
                "Date,Description,Amount\n11/3/2026,STARBUCKS,-5.40\n",
            );
            app.import.load_rows();
            app.import.focus = crate::pages::import::ImportFocus::Rows;
            app.handle_key(key(KeyCode::Enter));
            let text = screen(&draw(&app));
            assert!(
                text.contains("Edit Row 2") && text.contains("-5.40"),
                "{text}"
            );
        }
    }

    mod import {
        use super::*;

        const BANK: &str = "Date,Description,Amount
11/3/2026,STARBUCKS,-5.40
11/4/2026,PAYROLL,1500
";

        fn on_page() -> App {
            let mut app = loaded();
            app.page = Page::Import;
            app
        }

        fn with_file() -> App {
            let mut app = on_page();
            app.import.load_text("bank.csv", BANK);
            app.import.load_rows();
            app
        }

        #[test]
        fn shows_the_profile_in_use() {
            let mut app = on_page();
            let mut columns = txn_core::import::ColumnMap::default();
            columns.set(txn_core::import::Field::Date, Some(0));
            columns.set(txn_core::import::Field::Description, Some(1));
            columns.set(txn_core::import::Field::Amount, Some(2));
            app.import
                .set_profiles(&[txn_core::import_profiles::ImportProfile {
                    id: txn_core::ImportProfileId(1),
                    name: "Chase checking".into(),
                    options: txn_core::import::CsvOptions::default(),
                    columns,
                    default_account: String::new(),
                }]);
            app.import.picked = Some("Chase checking".into());
            app.import.load_text("bank.csv", BANK);
            let text = screen(&draw(&app));
            assert!(
                text.contains("Profile     Chase checking  in use"),
                "{text}"
            );
        }

        #[test]
        fn ctrl_p_opens_the_save_profile_dialog() {
            let mut app = with_file();
            app.handle_key(ctrl('p'));
            let text = screen(&draw(&app));
            assert!(
                text.contains(txn_core::messages::SAVE_PROFILE_TITLE),
                "{text}"
            );
        }

        #[test]
        fn asks_for_a_file_path() {
            let mut app = on_page();
            app.handle_key(ch('x'));
            assert!(
                screen(&draw(&app)).contains("CSV file    x"),
                "{}",
                screen(&draw(&app))
            );
        }

        #[test]
        fn problems_are_shown_in_red() {
            let mut app = on_page();
            app.import.load_text(
                "bank.csv",
                "Date,Amount
11/3/2026,1
",
            );
            app.import.load_rows();
            assert_eq!(fg_at(&draw(&app), "The file is missing"), Some(Color::Red));
        }

        #[test]
        fn preview_lists_rows_with_missing_accounts_marked() {
            let screen = screen(&draw(&with_file()));
            assert!(
                screen.contains("STARBUCKS") && screen.contains(" ? "),
                "{screen}"
            );
        }

        #[test]
        fn history_filled_accounts_carry_the_label() {
            let mut app = on_page();
            app.set_data(txn_core::Snapshot {
                transactions: vec![crate::test_support::transaction(
                    50,
                    crate::test_support::date(2026, 10, 1),
                    "STARBUCKS",
                    540,
                    &crate::test_support::account(1, "Empower Checking", true),
                    &crate::test_support::account(9, "Starbucks", false),
                )],
                ..data()
            });
            app.import.load_text(
                "bank.csv",
                "Date,Description,Amount
11/3/2026,STARBUCKS,-5.40
",
            );
            app.import.load_rows();
            let screen = screen(&draw(&app));
            assert!(screen.contains("Starbucks from history"), "{screen}");
        }

        #[test]
        fn history_filled_category_carries_the_label() {
            let mut app = on_page();
            app.set_data(txn_core::Snapshot {
                transactions: vec![crate::test_support::transaction(
                    50,
                    crate::test_support::date(2026, 10, 1),
                    "STARBUCKS",
                    540,
                    &crate::test_support::account(1, "Empower Checking", true),
                    &crate::test_support::account(9, "Starbucks", false),
                )],
                ..data()
            });
            app.import.load_text(
                "bank.csv",
                "Date,Description,Amount
11/3/2026,STARBUCKS,-5.40
",
            );
            app.import.load_rows();
            let screen = screen(&draw(&app));
            assert!(screen.contains("Groceries from history"), "{screen}");
        }

        #[test]
        fn shows_the_current_question() {
            assert!(
                screen(&draw(&with_file()))
                    .contains("Row 2 (11/3/2026 · STARBUCKS · -$5.40) has no From account")
            );
        }

        #[test]
        fn counts_accounts_still_needed() {
            assert!(screen(&draw(&with_file())).contains("4 accounts still needed"));
        }

        #[test]
        fn import_button_appears_once_everything_is_answered() {
            let mut app = with_file();
            app.handle_key(ctrl('a'));
            assert!(screen(&draw(&app)).contains("[ Import 2 transactions ]"));
        }

        #[test]
        fn ctrl_e_shows_the_export_dialog_with_the_suggested_file() {
            let mut app = on_page();
            app.handle_key(ctrl('e'));
            let text = screen(&draw(&app));
            assert!(
                text.contains("Export Transactions") && text.contains("transactions.csv"),
                "{text}"
            );
        }

        #[test]
        fn export_bad_date_is_shown_in_red() {
            let mut app = on_page();
            app.handle_key(ctrl('e'));
            for c in "soon".chars() {
                app.handle_key(ch(c));
            }
            app.handle_key(ctrl('s'));
            assert_eq!(fg_at(&draw(&app), "soon"), Some(Color::Red));
        }

        #[test]
        fn footer_mentions_export_before_a_file_is_loaded() {
            assert!(screen(&draw(&on_page())).contains("Ctrl+E export transactions"));
        }

        #[test]
        fn footer_explains_skip_keys() {
            let mut app = with_file();
            app.import.focus = crate::pages::import::ImportFocus::Answer;
            assert!(screen(&draw(&app)).contains("Ctrl+K skip"));
        }

        #[test]
        fn footer_shows_every_page_shortcut() {
            assert!(screen(&draw(&on_page())).contains("F1-F9"));
        }

        const ONE_BAD: &str = "Date,Description,Amount
11/3/2026,STARBUCKS,-5.40
soon,PAYROLL,1500
";

        fn mapping() -> App {
            let mut app = on_page();
            app.import.load_text("bank.csv", BANK);
            app
        }

        fn with_bad_row() -> App {
            let mut app = on_page();
            app.import.load_text("bank.csv", ONE_BAD);
            app.import.load_rows();
            app
        }

        #[test]
        fn explains_the_steps_before_a_file_is_loaded() {
            assert!(screen(&draw(&on_page())).contains("Type the path of a .csv file"));
        }

        #[test]
        fn shows_the_header_option() {
            assert!(screen(&draw(&mapping())).contains("[x] First row is a header"));
        }

        #[test]
        fn shows_each_field_with_its_column() {
            let text = screen(&draw(&mapping()));
            assert!(
                text.contains("Date *") && text.contains("Category") && text.contains("(none)"),
                "{text}"
            );
        }

        #[test]
        fn file_preview_titles_mapped_columns() {
            let text = screen(&draw(&mapping()));
            assert!(
                text.contains("Description → Description") && text.contains("STARBUCKS"),
                "{text}"
            );
        }

        #[test]
        fn names_required_fields_without_a_column() {
            let mut app = on_page();
            app.import.load_text(
                "bank.csv", "A,B
1,2
",
            );
            assert!(screen(&draw(&app)).contains("needs a column for Date, Description, Amount"));
        }

        #[test]
        fn lists_rows_to_fix() {
            let text = screen(&draw(&with_bad_row()));
            assert!(
                text.contains("Rows to fix") && text.contains("\"soon\" is not a date"),
                "{text}"
            );
        }

        #[test]
        fn import_button_counts_rows_to_fix() {
            assert!(screen(&draw(&with_bad_row())).contains("1 row needs fixing"));
        }

        #[test]
        fn fix_dialog_lists_the_problems() {
            let mut app = with_bad_row();
            app.handle_key(key(KeyCode::Enter));
            let text = screen(&draw(&app));
            assert!(
                text.contains("Fix Row 3") && text.contains("Date: \"soon\" is not a date"),
                "{text}"
            );
        }

        #[test]
        fn fix_dialog_shows_problem_fields_in_red() {
            let mut app = with_bad_row();
            app.handle_key(key(KeyCode::Enter));
            assert_eq!(fg_at(&draw(&app), "▸ Date"), Some(Color::Red));
        }

        #[test]
        fn footer_explains_bad_row_keys() {
            assert!(screen(&draw(&with_bad_row())).contains("d remove it"));
        }

        #[test]
        fn removing_a_bad_row_asks_first() {
            let mut app = with_bad_row();
            app.handle_key(ch('d'));
            assert!(screen(&draw(&app)).contains("Remove row 3 from the import?"));
        }

        #[test]
        fn esc_shows_the_close_prompt() {
            let mut app = with_file();
            app.handle_key(key(KeyCode::Esc));
            let text = screen(&draw(&app));
            assert!(
                text.contains("save a copy as CSV") && text.contains("discard it"),
                "{text}"
            );
        }
    }

    mod new_entry_parts {
        use super::*;
        use txn_core::schedule::Interval;

        #[test]
        fn form_has_a_repeat_field() {
            assert!(screen(&draw(&loaded())).contains("Repeat      Never"));
        }

        #[test]
        fn repeating_form_shows_every_until_and_the_note() {
            let mut app = loaded();
            app.entry.form.repeat = Some(Interval::Week);
            let text = screen(&draw(&app));
            assert!(
                text.contains("1 week")
                    && text.contains(txn_core::messages::REPEAT_UNTIL_HINT)
                    && text.contains("Repeats every week from"),
                "{text}"
            );
        }

        #[test]
        fn check_panel_asks_for_an_account() {
            assert!(screen(&draw(&loaded())).contains("Check Balance"));
        }

        #[test]
        fn check_panel_shows_the_difference() {
            let mut app = loaded();
            app.entry.check.account = "Empower Checking".into();
            app.entry.check.amount = "800".into();
            let text = screen(&draw(&app));
            assert!(text.contains("Diff     +$0.82"), "{text}");
        }
    }

    mod rename_dialog {
        use super::*;

        #[test]
        fn shows_the_preview_of_matches() {
            let mut app = loaded();
            app.page = Page::Transactions;
            app.handle_key(ch('R'));
            for c in "nat.*".chars() {
                app.handle_key(ch(c));
            }
            let text = screen(&draw(&app));
            assert!(
                text.contains("Rename Descriptions")
                    && text.contains("Matches 1 transaction: \"Nat Grid\""),
                "{text}"
            );
        }

        #[test]
        fn shows_a_bad_pattern() {
            let mut app = loaded();
            app.page = Page::Transactions;
            app.handle_key(ch('R'));
            app.handle_key(ch('('));
            let text = screen(&draw(&app));
            assert!(text.contains("The pattern is not valid"), "{text}");
        }
    }

    mod entry {
        use super::*;

        #[test]
        fn shows_new_transaction_form() {
            assert!(screen(&draw(&loaded())).contains("New Transaction"));
        }

        #[test]
        fn save_button_is_greyed_out_when_form_incomplete() {
            assert_eq!(fg_at(&draw(&loaded()), "[ Save ]"), Some(Color::DarkGray));
        }

        #[test]
        fn save_button_is_green_when_form_complete() {
            let mut app = loaded();
            app.entry.form.amount = "5".into();
            app.entry.form.from_account = "Empower Checking".into();
            app.entry.form.to_account = "Nat Grid".into();
            assert_eq!(fg_at(&draw(&app), "[ Save ]"), Some(Color::Green));
        }

        #[test]
        fn negative_balance_is_red() {
            assert_eq!(fg_at(&draw(&loaded()), "-$1,000.00"), Some(Color::Red));
        }

        #[test]
        fn positive_balance_is_green() {
            assert_eq!(fg_at(&draw(&loaded()), "$799.18"), Some(Color::Green));
        }

        #[test]
        fn zero_amount_has_no_colour() {
            assert_eq!(money_style(Money::ZERO), Style::new());
        }

        #[test]
        fn balances_include_total() {
            assert!(screen(&draw(&loaded())).contains("-$200.82"));
        }

        #[test]
        fn todays_panel_shows_sum_in_title() {
            assert!(screen(&draw(&loaded())).contains("Today's Transactions · $200.82"));
        }

        #[test]
        fn upcoming_panel_lists_future_transaction() {
            assert!(screen(&draw(&loaded())).contains("Upcoming Transactions · $500.00"));
        }

        #[test]
        fn upcoming_panel_names_its_window() {
            let mut app = loaded();
            app.preferences.upcoming_days = Some(30);
            assert!(screen(&draw(&app)).contains("Upcoming Transactions (next 30 days) · $500.00"));
        }

        #[test]
        fn upcoming_panel_leaves_out_later_transactions() {
            let mut app = loaded();
            app.preferences.upcoming_days = Some(3);
            assert!(screen(&draw(&app)).contains("Upcoming Transactions (next 3 days) · $0.00"));
        }

        #[test]
        fn todays_panel_shows_formatted_date() {
            assert!(screen(&draw(&loaded())).contains("11/24/2026"));
        }

        #[test]
        fn other_day_heading_shows_formatted_date() {
            let mut app = loaded();
            app.entry.form.date = crate::test_support::date(2026, 12, 1);
            assert!(screen(&draw(&app)).contains("Transactions on 12/1/2026"));
        }

        #[test]
        fn incomplete_form_shows_save_hint() {
            assert!(screen(&draw(&loaded())).contains("Fill in amount, from account"));
        }

        #[test]
        fn complete_form_shows_no_save_hint() {
            let mut app = loaded();
            app.entry.form.amount = "5".into();
            app.entry.form.from_account = "Empower Checking".into();
            app.entry.form.to_account = "Nat Grid".into();
            assert!(!screen(&draw(&app)).contains("Fill in"));
        }

        #[test]
        fn account_suggestions_are_listed_under_field() {
            let mut app = loaded();
            app.entry.focus = crate::editor::Field::To;
            app.handle_key(ch('g'));
            assert!(screen(&draw(&app)).contains("› Nat Grid"));
        }

        #[test]
        fn category_suggestions_are_listed_under_field() {
            let mut app = loaded();
            app.entry.focus = crate::editor::Field::Category;
            app.handle_key(ch('g'));
            assert!(screen(&draw(&app)).contains("› Groceries"));
        }

        #[test]
        fn blank_category_shows_other_placeholder() {
            assert!(screen(&draw(&loaded())).contains("Category    Other"));
        }

        #[test]
        fn typed_category_replaces_placeholder() {
            let mut app = loaded();
            app.entry.focus = crate::editor::Field::Category;
            for c in "Gas".chars() {
                app.handle_key(ch(c));
            }
            assert!(screen(&draw(&app)).contains("Category    Gas"));
        }

        #[test]
        fn footer_hint_mentions_clear_in_description() {
            assert!(screen(&draw(&loaded())).contains("Ctrl+L clear"));
        }

        #[test]
        fn every_entry_field_hint_mentions_clear() {
            let missing: Vec<Field> = crate::editor::REPEAT_ENTRY_FIELDS
                .into_iter()
                .chain(crate::editor::CHECK_FIELDS)
                .filter(|field| {
                    let mut app = loaded();
                    app.entry.focus = *field;
                    !hints(&app).contains("Ctrl+L clear")
                })
                .collect();
            assert_eq!(missing, []);
        }

        #[test]
        fn form_shows_clear_button_next_to_save() {
            assert!(screen(&draw(&loaded())).contains("[ Save ]  [ Ctrl+L Clear ]"));
        }

        #[test]
        fn category_hint_mentions_suggestions() {
            let mut app = loaded();
            app.entry.focus = crate::editor::Field::Category;
            assert!(screen(&draw(&app)).contains("↑↓ suggestion"));
        }
    }

    mod repeats {
        use super::*;

        fn with_repeat() -> App {
            let mut app = loaded();
            let mut snapshot = data();
            snapshot.repeats = vec![crate::test_support::rent_repeat()];
            app.set_data(snapshot);
            app.page = Page::Repeats;
            app
        }

        #[test]
        fn lists_repeats_with_every_next_and_until() {
            let screen = screen(&draw(&with_repeat()));
            assert!(
                screen.contains("Repeats (1)")
                    && screen.contains("every month")
                    && screen.contains("12/1/2026")
                    && screen.contains("No end"),
                "{screen}"
            );
        }

        fn with_suggestions() -> App {
            let mut app = loaded();
            app.set_data(crate::test_support::with_suggestions());
            app.page = Page::Repeats;
            app
        }

        #[test]
        fn shows_the_suggestions_with_title_and_hint() {
            let app = with_suggestions();
            let text = screen(&draw_sized(&app, 160, 40));
            let lines: Vec<String> = app
                .data
                .repeat_suggestions(today())
                .iter()
                .map(txn_core::messages::describe_suggestion)
                .collect();
            assert!(
                text.contains(txn_core::messages::SUGGESTIONS_TITLE)
                    && text.contains("The same description and amount")
                    && lines.iter().all(|line| text.contains(line.as_str())),
                "{text}"
            );
        }

        #[test]
        fn suggestions_name_their_keys() {
            let text = screen(&draw_sized(&with_suggestions(), 160, 40));
            assert!(
                text.contains(&format!("m {}", txn_core::messages::MAKE_REPEAT_BUTTON))
                    && text.contains(&format!(
                        "x {}",
                        txn_core::messages::DISMISS_SUGGESTION_BUTTON
                    )),
                "{text}"
            );
        }

        #[test]
        fn no_suggestions_no_list() {
            let text = screen(&draw_sized(&with_repeat(), 160, 40));
            assert!(
                !text.contains(txn_core::messages::SUGGESTIONS_TITLE),
                "{text}"
            );
        }

        #[test]
        fn focused_suggestion_is_highlighted() {
            let mut app = with_suggestions();
            app.handle_key(key(KeyCode::Tab));
            let buffer = draw_sized(&app, 160, 40);
            let line =
                txn_core::messages::describe_suggestion(&app.data.repeat_suggestions(today())[0]);
            let at = find(&buffer, &line);
            assert!(buffer[at].modifier.contains(Modifier::REVERSED));
        }

        #[test]
        fn suggestions_footer_while_focused() {
            let mut app = with_suggestions();
            app.handle_key(key(KeyCode::Tab));
            assert!(screen(&draw(&app)).contains("m make repeat · x dismiss"));
        }

        #[test]
        fn repeats_footer_names_the_keys() {
            let app = with_repeat();
            assert!(screen(&draw(&app)).contains("e edit · d delete"));
        }

        #[test]
        fn editing_a_repeat_opens_its_form() {
            let mut app = with_repeat();
            app.handle_key(ch('e'));
            let screen = screen(&draw(&app));
            assert!(
                screen.contains("Edit Repeat") && screen.contains("Repeats every month"),
                "{screen}"
            );
        }

        #[test]
        fn deleting_a_repeat_asks_first() {
            let mut app = with_repeat();
            app.handle_key(ch('d'));
            assert!(screen(&draw(&app)).contains("Delete repeat \"Rent\""));
        }

        #[test]
        fn editing_an_occurrence_shows_the_repeat_note() {
            let mut app = with_repeat();
            app.data.transactions[0].repeat = Some(txn_core::RepeatId(4));
            app.page = Page::Transactions;
            app.handle_key(ch('e'));
            assert!(screen(&draw(&app)).contains("Part of the repeat \"Rent\""));
        }
    }

    mod settings {
        use super::*;

        fn on_page() -> App {
            let mut app = loaded();
            app.page = Page::Settings;
            app
        }

        /// Settings page with the dialog open and `text` typed.
        fn typed(text: &str) -> App {
            let mut app = on_page();
            app.handle_key(ch('d'));
            for c in text.chars() {
                app.handle_key(ch(c));
            }
            app
        }

        #[test]
        fn tab_bar_names_the_page() {
            assert!(lines(&draw(&loaded()))[0].contains("F9 Settings"));
        }

        #[test]
        fn delete_all_action_is_listed() {
            assert!(screen(&draw_sized(&on_page(), 160, 48)).contains("Delete all data"));
        }

        #[test]
        fn page_shows_what_would_be_deleted() {
            let text = screen(&draw_sized(&on_page(), 160, 60));
            assert!(text.contains("3 transactions"), "{text}");
        }

        #[test]
        fn footer_explains_the_action() {
            assert!(screen(&draw(&on_page())).contains("d delete all data"));
        }

        /// Settings page with the pie size item selected.
        fn on_pie() -> App {
            let mut app = on_page();
            app.handle_key(key(KeyCode::Down));
            app
        }

        /// Settings page with "Match the amount too …" selected.
        fn on_amount_words() -> App {
            let mut app = on_pie();
            app.handle_key(key(KeyCode::Down));
            app
        }

        /// Settings page with "Change password" selected.
        fn on_change_password() -> App {
            let mut app = on_track_new_accounts();
            app.handle_key(key(KeyCode::Down));
            app
        }

        /// Settings page with the upcoming days item selected.
        fn on_upcoming_days() -> App {
            let mut app = on_folded_sections();
            app.handle_key(key(KeyCode::Down));
            app
        }

        /// Settings page with "Track new accounts" selected.
        fn on_track_new_accounts() -> App {
            let mut app = on_upcoming_days();
            app.handle_key(key(KeyCode::Down));
            app
        }

        #[test]
        fn upcoming_days_box_is_blank_without_a_limit() {
            assert!(
                row_with(&on_upcoming_days(), messages::UPCOMING_DAYS_LABEL)
                    .contains("Upcoming Transactions shows the next [] days")
            );
        }

        #[test]
        fn track_new_accounts_is_ticked_by_default() {
            assert!(
                row_with(&on_track_new_accounts(), messages::TRACK_NEW_ACCOUNTS_LABEL)
                    .contains("[x] Track new accounts")
            );
        }

        #[test]
        fn typed_upcoming_days_wait_for_enter() {
            let mut app = on_upcoming_days();
            app.handle_key(ch('3'));
            assert!(screen(&draw_sized(&app, 160, 60)).contains("Enter to apply"));
        }

        #[test]
        fn footer_explains_the_upcoming_days() {
            let footer = lines(&draw_sized(&on_upcoming_days(), 160, 50))
                .pop()
                .unwrap();
            assert!(
                footer.contains("Type days (1-365, blank for all)"),
                "{footer}"
            );
        }

        #[test]
        fn track_new_accounts_is_unticked_when_off() {
            let mut app = on_track_new_accounts();
            app.preferences.track_new_accounts = false;
            assert!(
                row_with(&app, messages::TRACK_NEW_ACCOUNTS_LABEL)
                    .contains("[ ] Track new accounts")
            );
        }

        #[test]
        fn footer_explains_track_new_accounts() {
            let footer = lines(&draw_sized(&on_track_new_accounts(), 160, 50))
                .pop()
                .unwrap();
            assert!(footer.contains("Space/Enter turn on or off"), "{footer}");
        }

        /// Settings page with the folded sections item selected.
        fn on_folded_sections() -> App {
            let mut app = on_amount_words();
            app.handle_key(key(KeyCode::Down));
            app
        }

        #[test]
        fn amount_words_item_shows_its_input() {
            assert!(
                screen(&draw(&on_page()))
                    .contains("Match the amount too for descriptions containing [PayPal]")
            );
        }

        #[test]
        fn amount_words_item_is_marked_when_selected() {
            assert!(row_with(&on_amount_words(), "Match the amount too").contains('▸'));
        }

        #[test]
        fn amount_words_item_shows_the_hint() {
            assert!(screen(&draw(&on_page())).contains(txn_core::messages::AMOUNT_WORDS_HINT));
        }

        #[test]
        fn amount_words_item_says_typed_text_needs_enter() {
            let mut app = on_amount_words();
            app.handle_key(ch('x'));
            let text = screen(&draw(&app));
            assert!(
                text.contains("[PayPalx]") && text.contains("Enter to apply"),
                "{text}"
            );
        }

        #[test]
        fn footer_explains_the_amount_words_item() {
            assert!(screen(&draw(&on_amount_words())).contains("separated by commas"));
        }

        #[test]
        fn pie_item_shows_its_input() {
            assert!(
                screen(&draw(&on_page()))
                    .contains("Pie charts show the top [5] categories or accounts")
            );
        }

        #[test]
        fn pie_item_is_marked_when_selected() {
            assert!(row_with(&on_pie(), "Pie charts").contains('▸'));
        }

        #[test]
        fn footer_explains_the_pie_item() {
            assert!(screen(&draw(&on_pie())).contains("Type a number (1-8)"));
        }

        /// Settings page with "Delete all data" selected.
        fn on_delete_all() -> App {
            let mut app = on_change_password();
            // Two-factor sign-in, Signed-in devices, Back up, Restore, Undo,
            // Automatic backups, Delete all data.
            for _ in 0..7 {
                app.handle_key(key(KeyCode::Down));
            }
            app
        }

        /// Settings page with the Change password dialog open and `current`
        /// typed in its first box.
        fn password_typed(current: &str) -> App {
            let mut app = on_page();
            app.handle_key(ch('p'));
            for c in current.chars() {
                app.handle_key(ch(c));
            }
            app
        }

        #[test]
        fn change_password_is_listed() {
            assert!(screen(&draw(&on_page())).contains("Change password"));
        }

        #[test]
        fn change_password_is_marked_when_selected() {
            assert!(row_with(&on_change_password(), "Change password").contains('▸'));
        }

        #[test]
        fn footer_explains_enter_on_change_password() {
            assert!(screen(&draw(&on_change_password())).contains("Enter/p change password"));
        }

        #[test]
        fn password_dialog_shows_every_box() {
            let text = screen(&draw(&password_typed("")));
            assert!(
                ["Current", "New", "Confirm"]
                    .iter()
                    .all(|label| text.contains(label)),
                "{text}"
            );
        }

        #[test]
        fn password_dialog_masks_what_is_typed() {
            let text = screen(&draw(&password_typed("hunter22")));
            assert!(
                text.contains("••••••••") && !text.contains("hunter22"),
                "{text}"
            );
        }

        #[test]
        fn password_dialog_names_the_minimum_length() {
            assert!(screen(&draw(&password_typed(""))).contains("at least 8 characters"));
        }

        #[test]
        fn footer_explains_the_password_dialog() {
            assert!(
                screen(&draw(&password_typed(""))).contains("Enter change password · Esc cancel")
            );
        }

        #[test]
        fn sync_interval_field_is_gone() {
            assert!(!screen(&draw(&on_page())).contains("Sync every"));
        }

        #[test]
        fn page_says_changes_arrive_by_themselves() {
            assert!(screen(&draw(&on_page())).contains("within about 30 seconds; F12 syncs now"));
        }

        /// The screen row containing `needle`.
        fn row_with(app: &App, needle: &str) -> String {
            lines(&draw_sized(app, 160, 60))
                .into_iter()
                .find(|line| line.contains(needle))
                .unwrap_or_else(|| panic!("`{needle}` not on screen"))
        }

        #[test]
        fn startup_tab_is_listed() {
            assert!(screen(&draw(&on_page())).contains("Startup tab: Summary"));
        }

        #[test]
        fn startup_tab_shows_the_saved_page() {
            let mut app = on_page();
            app.preferences.start_page = Page::Transactions.into();
            assert!(screen(&draw(&app)).contains("Startup tab: Transactions"));
        }

        #[test]
        fn startup_tab_is_marked_when_selected() {
            assert!(row_with(&on_page(), "Startup tab").contains('▸'));
        }

        #[test]
        fn delete_all_is_not_marked_when_startup_tab_selected() {
            assert!(!row_with(&on_page(), "Delete all data").contains('▸'));
        }

        #[test]
        fn automatic_backups_dialog_lists_them_with_the_keys() {
            let mut app = on_page();
            app.handle_key(ch('a'));
            app.settings
                .auto_backups_loaded(vec![txn_core::auto_backup::AutoBackup {
                    id: txn_core::auto_backup::AutoBackupId(1),
                    created_at: chrono::DateTime::UNIX_EPOCH,
                    counts: txn_core::BackupCounts::default(),
                }]);
            let text = screen(&draw(&app));
            assert!(
                text.contains("0 transactions") && text.contains("r restore"),
                "{text}"
            );
        }

        #[test]
        fn automatic_backups_dialog_says_when_there_are_none() {
            let mut app = on_page();
            app.handle_key(ch('a'));
            app.settings.auto_backups_loaded(vec![]);
            assert!(screen(&draw(&app)).contains("No automatic backups yet"));
        }

        #[test]
        fn delete_all_is_marked_when_selected() {
            assert!(row_with(&on_delete_all(), "Delete all data").contains('▸'));
        }

        #[test]
        fn startup_tab_is_not_marked_when_delete_all_selected() {
            assert!(!row_with(&on_delete_all(), "Startup tab").contains('▸'));
        }

        #[test]
        fn footer_explains_the_startup_tab_keys() {
            assert!(
                screen(&draw(&on_page()))
                    .contains("↑↓ select · ←→ change startup tab · p password")
            );
        }

        #[test]
        fn footer_explains_enter_on_delete_all() {
            assert!(
                screen(&draw(&on_delete_all())).contains("↑↓ select · Enter/d delete all data")
            );
        }

        /// Settings page with "Sign out" selected.
        fn on_sign_out() -> App {
            let mut app = on_delete_all();
            app.handle_key(key(KeyCode::Down));
            app
        }

        #[test]
        fn sign_out_is_listed() {
            assert!(screen(&draw_sized(&on_page(), 160, 60)).contains("Sign out"));
        }

        #[test]
        fn sign_out_is_marked_when_selected() {
            assert!(row_with(&on_sign_out(), "Sign out").contains('▸'));
        }

        #[test]
        fn sign_out_names_the_signed_in_server_and_user() {
            let app = on_sign_out().with_session(
                &txn_core::ServerUrl::parse("budget.example.com").unwrap(),
                "me",
            );
            // 32 rows is too short for the whole page; selecting Sign out scrolls to it.
            assert!(screen(&draw(&app)).contains("Signed in as me on https://budget.example.com"));
        }

        fn two_factor_status() -> txn_core::api::TwoFactorStatus {
            use chrono::TimeZone;
            let at = chrono::Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
            txn_core::api::TwoFactorStatus {
                enabled: true,
                recovery_codes_left: 8,
                devices: vec![
                    txn_core::api::RememberedDevice {
                        id: txn_core::DeviceId(1),
                        label: "Terminal (txn-tui)".into(),
                        created_at: at,
                        last_used_at: at,
                        expires_at: at + chrono::Duration::days(30),
                        current: true,
                    },
                    txn_core::api::RememberedDevice {
                        id: txn_core::DeviceId(2),
                        label: "Firefox on Windows".into(),
                        created_at: at,
                        last_used_at: at,
                        expires_at: at + chrono::Duration::days(30),
                        current: false,
                    },
                ],
            }
        }

        /// Settings page with the Two-factor dialog open and the status loaded.
        fn two_factor_open() -> App {
            let mut app = on_page();
            app.handle_key(ch('t'));
            app.settings.two_factor_loaded(two_factor_status());
            app
        }

        /// The dialog on its setup step for a real-looking key.
        fn two_factor_setup() -> App {
            let mut app = two_factor_open();
            app.settings
                .two_factor_setup_started(&txn_core::api::TwoFactorSetup {
                    secret: "JBSWY3DPEHPK3PXP".into(),
                    uri:
                        "otpauth://totp/Transactions:me?secret=JBSWY3DPEHPK3PXP&issuer=Transactions"
                            .into(),
                });
            app
        }

        #[test]
        fn two_factor_item_is_listed_with_its_key() {
            let text = screen(&draw_sized(&on_page(), 160, 60));
            assert!(
                text.contains("Two-factor sign-in") && text.contains("press t (or Enter)"),
                "{text}"
            );
        }

        #[test]
        fn two_factor_item_shows_the_status_once_loaded() {
            let mut app = on_page();
            app.settings.two_factor_loaded(two_factor_status());
            let text = screen(&draw_sized(&app, 160, 60));
            assert!(
                text.contains("Two-factor sign-in: On · 8 recovery codes left"),
                "{text}"
            );
        }

        #[test]
        fn two_factor_dialog_lists_the_devices_marking_this_one() {
            let text = screen(&draw(&two_factor_open()));
            assert!(
                text.contains("Terminal (txn-tui)")
                    && text.contains(messages::THIS_DEVICE)
                    && text.contains("Firefox on Windows"),
                "{text}"
            );
        }

        #[test]
        fn two_factor_dialog_marks_the_selected_device() {
            let mut app = two_factor_open();
            app.handle_key(key(KeyCode::Down));
            let buffer = draw(&app);
            let row = lines(&buffer)
                .into_iter()
                .find(|line| line.contains("Firefox on Windows"))
                .unwrap();
            assert!(row.contains('▸'), "{row}");
        }

        #[test]
        fn two_factor_dialog_says_when_there_are_no_devices() {
            let mut app = two_factor_open();
            app.settings
                .two_factor_loaded(txn_core::api::TwoFactorStatus::default());
            assert!(screen(&draw(&app)).contains(messages::NO_REMEMBERED_DEVICES));
        }

        #[test]
        fn two_factor_dialog_says_off() {
            let mut app = two_factor_open();
            app.settings
                .two_factor_loaded(txn_core::api::TwoFactorStatus::default());
            assert!(screen(&draw(&app)).contains("Status: Off"));
        }

        #[test]
        fn two_factor_dialog_lists_its_keys_in_the_footer() {
            assert!(screen(&draw(&two_factor_open())).contains("F forget all"));
        }

        #[test]
        fn two_factor_password_step_names_the_purpose() {
            let mut app = two_factor_open();
            app.handle_key(ch('o'));
            assert!(screen(&draw(&app)).contains("Turn off two-factor sign-in?"));
        }

        #[test]
        fn two_factor_password_step_masks_what_is_typed() {
            let mut app = two_factor_open();
            app.handle_key(ch('s'));
            for c in "hunter2".chars() {
                app.handle_key(ch(c));
            }
            let text = screen(&draw(&app));
            assert!(
                text.contains("•••••••") && !text.contains("hunter2"),
                "{text}"
            );
        }

        #[test]
        fn two_factor_setup_draws_the_qr_code_and_the_key() {
            let text = screen(&draw_sized(&two_factor_setup(), 100, 60));
            assert!(
                text.contains('█') && text.contains("Key: JBSW Y3DP EHPK 3PXP"),
                "{text}"
            );
        }

        #[test]
        fn two_factor_setup_draws_the_qr_code_dark_on_light() {
            let buffer = draw_sized(&two_factor_setup(), 100, 60);
            let (x, y) = find(&buffer, "█");
            let cell = &buffer[(x, y)];
            assert_eq!((cell.fg, cell.bg), (Color::Black, Color::White));
        }

        #[test]
        fn two_factor_setup_in_a_small_terminal_says_so_and_still_shows_the_key() {
            let text = screen(&draw_sized(&two_factor_setup(), 100, 24));
            assert!(
                text.contains("too small for the QR code") && text.contains("Key: JBSW Y3DP"),
                "{text}"
            );
        }

        #[test]
        fn two_factor_setup_in_a_small_terminal_draws_no_blocks() {
            let text = screen(&draw_sized(&two_factor_setup(), 100, 24));
            // (The scrollbar behind the dialog draws full blocks.)
            assert!(!text.contains('▀') && !text.contains('▄'), "{text}");
        }

        #[test]
        fn two_factor_setup_shows_the_code_box() {
            let mut app = two_factor_setup();
            for c in "123456".chars() {
                app.handle_key(ch(c));
            }
            let text = screen(&draw_sized(&app, 100, 60));
            assert!(
                text.contains(messages::CODE_LABEL) && text.contains("123456"),
                "{text}"
            );
        }

        #[test]
        fn two_factor_codes_are_shown_with_the_save_keys() {
            let mut app = two_factor_open();
            app.settings
                .two_factor_enabled(txn_core::api::RecoveryCodes {
                    recovery_codes: vec!["abcd-efgh-jk".into(), "mnpq-rstv-wx".into()],
                });
            let text = screen(&draw(&app));
            assert!(
                text.contains("abcd-efgh-jk")
                    && text.contains("mnpq-rstv-wx")
                    && text.contains(messages::SAVED_CODES_BUTTON)
                    && text.contains(messages::SAVE_CODES_BUTTON),
                "{text}"
            );
        }

        #[test]
        fn two_factor_codes_save_prompt_suggests_the_file_name() {
            let mut app = two_factor_open();
            app.settings
                .two_factor_enabled(txn_core::api::RecoveryCodes {
                    recovery_codes: vec!["abcd-efgh-jk".into()],
                });
            app.handle_key(ch('s'));
            assert!(screen(&draw(&app)).contains(messages::RECOVERY_CODES_FILE_NAME));
        }

        #[test]
        fn two_factor_item_footer_names_t() {
            let mut app = on_page();
            app.settings.selected = SettingsItem::TwoFactor;
            assert!(screen(&draw(&app)).contains("Enter/t two-factor sign-in"));
        }

        #[test]
        fn short_terminal_shows_the_top_when_the_first_item_is_selected() {
            let text = screen(&draw_sized(&on_page(), 160, 20));
            assert!(text.contains("Startup tab"), "{text}");
        }

        #[test]
        fn short_terminal_scrolls_to_the_last_item_when_it_is_selected() {
            let text = screen(&draw_sized(&on_sign_out(), 160, 20));
            assert!(text.contains("press s (or Enter)"), "{text}");
        }

        #[test]
        fn short_terminal_shows_a_scrollbar_only_when_clipped() {
            let clipped = screen(&draw_sized(&on_page(), 160, 20));
            let fits = screen(&draw_sized(&on_page(), 160, 60));
            assert!(clipped.contains('▼') && !fits.contains('▼'), "{clipped}");
        }

        #[test]
        fn short_terminal_scrolls_only_as_far_as_needed() {
            let mut app = on_sign_out();
            draw_sized(&app, 160, 20);
            app.handle_key(key(KeyCode::Up));
            let text = screen(&draw_sized(&app, 160, 20));
            assert!(
                text.contains("Undo…") && text.contains("press s (or Enter)"),
                "{text}"
            );
        }

        #[test]
        fn signed_in_devices_are_listed() {
            let text = screen(&draw_sized(&on_page(), 160, 45));
            assert!(text.contains(messages::SIGNED_IN_DEVICES_TITLE), "{text}");
        }

        #[test]
        fn devices_dialog_lists_this_device_and_the_key() {
            let mut app = on_page();
            app.handle_key(ch('v'));
            let now = chrono::Utc::now();
            app.settings
                .devices_loaded(vec![txn_core::api::SignedInDevice {
                    label: "Terminal (txn-tui)".into(),
                    created_at: now,
                    last_used_at: now,
                    current: true,
                }]);
            let text = screen(&draw(&app));
            assert!(
                text.contains("Terminal (txn-tui) (this device)")
                    && text.contains(messages::NO_OTHER_DEVICES)
                    && text.contains("o sign out other devices"),
                "{text}"
            );
        }

        #[test]
        fn footer_explains_sign_out() {
            assert!(screen(&draw(&on_sign_out())).contains("Enter/s sign out"));
        }

        #[test]
        fn dialog_says_what_is_deleted() {
            let text = screen(&draw(&typed("")));
            assert!(
                text.contains("Permanently delete all data? This removes 3 transactions"),
                "{text}"
            );
        }

        #[test]
        fn back_up_and_restore_are_listed() {
            let text = screen(&draw_sized(&on_page(), 160, 45));
            assert!(
                text.contains("Back up…") && text.contains("Restore…"),
                "{text}"
            );
        }

        #[test]
        fn back_up_prompt_shows_the_suggested_file() {
            let mut app = on_page();
            app.handle_key(ch('b'));
            let text = screen(&draw(&app));
            assert!(text.contains("txn-backup-"), "{text}");
        }

        #[test]
        fn delete_dialog_offers_backing_up_first() {
            assert!(screen(&draw(&typed(""))).contains("Ctrl+B back up first"));
        }

        #[test]
        fn dialog_says_built_ins_are_kept() {
            let text = screen(&draw(&typed("")));
            assert!(
                text.contains("built-in") && text.contains("Start"),
                "{text}"
            );
        }

        #[test]
        fn dialog_asks_for_the_password() {
            assert!(screen(&draw(&typed(""))).contains("Password:"));
        }

        #[test]
        fn dialog_masks_the_typed_password() {
            let text = screen(&draw(&typed("hunter22")));
            assert!(
                text.contains("••••••••") && !text.contains("hunter22"),
                "{text}"
            );
        }

        #[test]
        fn footer_explains_the_dialog() {
            assert!(screen(&draw(&typed(""))).contains(
                "Type your password · Enter delete everything · Ctrl+B back up first · Esc cancel"
            ));
        }
    }

    mod categories {
        use super::*;

        #[test]
        fn filter_box_is_shown() {
            let mut app = loaded();
            app.page = Page::Categories;
            assert!(screen(&draw(&app)).contains("press / to filter by name"));
        }

        #[test]
        fn filtering_hides_other_categories() {
            let mut app = loaded();
            app.page = Page::Categories;
            for c in "/sub".chars() {
                app.handle_key(ch(c));
            }
            let text = screen(&draw(&app));
            assert!(
                text.contains("Categories (1)") && !text.contains("Groceries"),
                "{text}"
            );
        }

        #[test]
        fn other_is_marked_locked() {
            let mut app = loaded();
            app.page = Page::Categories;
            assert!(screen(&draw(&app)).contains("Other [locked]"));
        }

        #[test]
        fn add_prompt_is_shown() {
            let mut app = loaded();
            app.page = Page::Categories;
            app.handle_key(ch('n'));
            assert!(screen(&draw(&app)).contains("New Category"));
        }
    }

    mod accounts {
        use super::*;

        #[test]
        fn grid_has_total_column() {
            let mut app = loaded();
            app.page = Page::Accounts;
            assert!(screen(&draw(&app)).contains("Total"));
        }

        #[test]
        fn grid_has_row_per_day() {
            let mut app = loaded();
            app.page = Page::Accounts;
            assert!(screen(&draw(&app)).contains("11/27/2026"));
        }

        #[test]
        fn untracked_toggle_is_shown_off() {
            let mut app = loaded();
            app.page = Page::Accounts;
            assert!(screen(&draw(&app)).contains("[ ] Show untracked"));
        }

        #[test]
        fn untracked_toggle_is_shown_on_after_u() {
            let mut app = loaded();
            app.page = Page::Accounts;
            app.handle_key(ch('u'));
            assert!(screen(&draw(&app)).contains("[x] Show untracked"));
        }

        #[test]
        fn track_all_hint_counts_accounts() {
            let mut app = loaded();
            app.page = Page::Accounts;
            assert!(
                screen(&draw(&app)).contains("T: Track all (1)"),
                "{}",
                screen(&draw(&app))
            );
        }

        #[test]
        fn filter_text_is_shown() {
            let mut app = loaded();
            app.page = Page::Accounts;
            for c in "/ally".chars() {
                app.handle_key(ch(c));
            }
            assert!(screen(&draw(&app)).contains("Filter (/): ally"));
        }

        #[test]
        fn negative_grid_balance_is_red() {
            let mut app = loaded();
            app.page = Page::Accounts;
            assert_eq!(fg_at(&draw(&app), "-$1,000.00"), Some(Color::Red));
        }
    }

    mod reconcile {
        use super::*;

        fn on_page() -> App {
            let mut app = loaded();
            app.page = Page::Accounts;
            app
        }

        fn type_text(app: &mut App, text: &str) {
            for c in text.chars() {
                app.handle_key(ch(c));
            }
        }

        /// The dialog on its list for Empower Checking (balance $799.18).
        fn listing() -> App {
            let mut app = on_page();
            app.handle_key(ch('c'));
            type_text(&mut app, "empower checking");
            app.handle_key(key(KeyCode::Tab));
            app.handle_key(key(KeyCode::Tab));
            type_text(&mut app, "799.18");
            app.handle_key(key(KeyCode::Enter));
            app
        }

        #[test]
        fn top_line_names_the_key() {
            assert!(screen(&draw(&on_page())).contains("c: Reconcile…"));
        }

        #[test]
        fn step_one_shows_inputs_and_the_sign_hint() {
            let mut app = on_page();
            app.handle_key(ch('c'));
            let screen = screen(&draw(&app));
            assert!(
                screen.contains("Statement balance") && screen.contains("a credit card you owe"),
                "{screen}"
            );
        }

        #[test]
        fn step_one_shows_the_last_reconciled_line_once_an_account_is_typed() {
            let mut app = on_page();
            app.handle_key(ch('c'));
            type_text(&mut app, "empower checking");
            assert!(screen(&draw(&app)).contains("Not reconciled yet"));
        }

        #[test]
        fn step_one_lists_tracked_suggestions_only() {
            let mut app = on_page();
            app.handle_key(ch('c'));
            type_text(&mut app, "a");
            let screen = screen(&draw(&app));
            assert!(screen.contains("› Ally Savings") && !screen.contains("› Nat Grid"));
        }

        #[test]
        fn step_two_lists_rows_with_ticks_and_the_footer() {
            let mut app = listing();
            app.handle_key(ch(' '));
            let screen = screen(&draw(&app));
            assert!(
                screen.contains("[x]")
                    && screen.contains("Paycheck")
                    && screen
                        .contains("Statement $799.18 · Cleared $1,000.00 · Difference -$200.82"),
                "{screen}"
            );
        }

        #[test]
        fn finish_hint_shows_until_balanced() {
            assert!(screen(&draw(&listing())).contains(txn_core::messages::RECONCILE_FINISH_HINT));
        }

        #[test]
        fn finish_hint_goes_away_when_balanced() {
            let mut app = listing();
            app.handle_key(ch('a'));
            assert!(!screen(&draw(&app)).contains(txn_core::messages::RECONCILE_FINISH_HINT));
        }

        #[test]
        fn footer_names_the_dialog_keys() {
            assert!(screen(&draw(&listing())).contains("a tick all"));
        }
    }

    mod cleared_marks {
        use super::*;

        fn with_marks() -> App {
            let mut snapshot = data();
            for txn in &mut snapshot.transactions {
                txn.from_cleared = true;
            }
            let mut app = App::new(today());
            app.set_data(snapshot);
            app.page = Page::Transactions;
            app
        }

        #[test]
        fn table_marks_a_cleared_side() {
            assert!(screen(&draw(&with_marks())).contains("Empower Checking ✓"));
        }

        #[test]
        fn table_leaves_an_uncleared_side_plain() {
            assert!(!screen(&draw(&with_marks())).contains("Nat Grid ✓"));
        }

        #[test]
        fn edit_form_shows_the_checkboxes() {
            let mut app = with_marks();
            app.handle_key(ch('e'));
            let screen = screen(&draw(&app));
            assert!(
                screen.contains("[x] Cleared on Empower Checking")
                    && screen.contains("[ ] Cleared on Nat Grid"),
                "{screen}"
            );
        }
    }

    mod transactions {
        use super::*;

        fn on_page() -> App {
            let mut app = loaded();
            app.page = Page::Transactions;
            app
        }

        #[test]
        fn date_header_shows_descending_arrow_by_default() {
            assert!(screen(&draw(&on_page())).contains("Date ▼"));
        }

        #[test]
        fn toggled_sort_shows_ascending_arrow() {
            let mut app = on_page();
            app.handle_key(ch('s'));
            assert!(screen(&draw(&app)).contains("Date ▲"));
        }

        #[test]
        fn header_under_cursor_is_underlined() {
            let mut app = on_page();
            app.handle_key(key(KeyCode::Right));
            let buffer = draw(&app);
            let cell = &buffer[find(&buffer, "Description")];
            assert!(cell.modifier.contains(Modifier::UNDERLINED));
        }

        #[test]
        fn shows_filter_bar() {
            assert!(screen(&draw(&on_page())).contains("Search"));
        }

        #[test]
        fn edit_opens_transaction_form() {
            let mut app = on_page();
            app.handle_key(ch('e'));
            assert!(screen(&draw(&app)).contains("Edit Transaction"));
        }

        #[test]
        fn edit_form_save_button_reflects_form() {
            let mut app = on_page();
            app.handle_key(ch('e'));
            app.handle_key(key(KeyCode::Tab));
            for _ in 0..10 {
                app.handle_key(key(KeyCode::Backspace));
            }
            assert_eq!(fg_at(&draw(&app), "[ Save ]"), Some(Color::DarkGray));
        }

        #[test]
        fn edit_form_shows_save_hint() {
            let mut app = on_page();
            app.handle_key(ch('e'));
            app.handle_key(key(KeyCode::Tab));
            for _ in 0..10 {
                app.handle_key(key(KeyCode::Backspace));
            }
            assert!(screen(&draw(&app)).contains("Fill in amount to save"));
        }

        /// On the Transactions page with a second "Rent", editing the first.
        fn editing_twin_rent() -> App {
            let mut data = data();
            data.transactions.push(crate::test_support::transaction(
                4,
                crate::test_support::date(2026, 11, 1),
                "Rent",
                50_000,
                &crate::test_support::account(1, "Empower Checking", true),
                &crate::test_support::account(3, "Nat Grid", false),
            ));
            let mut app = App::new(today());
            app.set_data(data);
            app.page = Page::Transactions;
            app.handle_key(ch('e'));
            app
        }

        #[test]
        fn edit_dialog_offers_to_apply_to_matching() {
            assert!(
                screen(&draw(&editing_twin_rent()))
                    .contains("[ ] Also apply to 1 other transaction with this description")
            );
        }

        #[test]
        fn ctrl_b_ticks_apply_to_matching() {
            let mut app = editing_twin_rent();
            app.handle_key(ctrl('b'));
            assert!(screen(&draw(&app)).contains("[x] Also apply to 1 other transaction"));
        }

        #[test]
        fn no_offer_without_matching_transactions() {
            let mut app = on_page();
            app.handle_key(ch('e'));
            assert!(!screen(&draw(&app)).contains("Also apply"));
        }

        #[test]
        fn footer_explains_ctrl_b_when_matches_exist() {
            assert!(screen(&draw(&editing_twin_rent())).contains("Ctrl+B apply to matching"));
        }

        #[test]
        fn table_shows_formatted_dates() {
            assert!(screen(&draw(&on_page())).contains("12/1/2026"));
        }
    }
}
