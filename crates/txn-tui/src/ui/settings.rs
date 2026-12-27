//! Settings page: the startup tab, the pie size, changing the password,
//! what is stored, the delete-all dialog and signing out.

use ratatui::Frame;
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap};
use std::cell::Cell;
use txn_core::SummarySection;
use txn_core::details::{MAX_PIE_SLICES, MIN_PIE_SLICES};
use txn_core::messages::{self, plural, signed_in};
use txn_core::sessions;
use txn_core::signin::MIN_PASSWORD_LENGTH;

use crate::app::{App, Page};
use crate::pages::auto_backups::AutoBackupsDialog;
use crate::pages::backup::{Password, PathPrompt};
use crate::pages::devices::DevicesDialog;
use crate::pages::settings::{PasswordDialog, PasswordField, SettingsItem};
use crate::pages::undo::UndoDialog;
use crate::ui::{SELECTED, panel, popup};

/// Inner width of the delete-all dialog: the longest warning line fits.
const DIALOG_WIDTH: u16 = 76;
/// Inner width of the Change password dialog.
const PASSWORD_DIALOG_WIDTH: u16 = 50;
/// Width of the password dialog's labels, so the boxes line up.
const PASSWORD_LABEL_WIDTH: usize = 10;
/// The character shown for each typed password character.
const MASK: char = '•';

/// Draws the Settings page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let data = &app.data;
    let user_categories = data.categories.iter().filter(|c| !c.is_protected).count();
    let dim = Style::new().fg(Color::DarkGray);
    let selected = app.settings.selected;
    let start_page = Page::from(app.preferences.start_page);
    let mut lines = vec![
        item_line(
            selected == SettingsItem::StartPage,
            format!("Startup tab: {}", start_page.title()),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            "    ←→ choose the page shown when the app starts",
            dim,
        )),
        Line::default(),
        Line::from(Span::styled(
            "Changes from other devices appear within about 30 seconds; F12 syncs now",
            dim,
        )),
        Line::default(),
        item_line(
            selected == SettingsItem::PieSlices,
            format!(
                "Pie charts show the top [{}] categories or accounts",
                app.settings.pie_input
            ),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(pie_note(app), dim)),
        Line::default(),
    ];
    lines.extend(amount_words_lines(app));
    lines.extend(folded_sections_lines(app));
    lines.extend(upcoming_days_lines(app));
    lines.extend(track_new_accounts_lines(app));
    lines.extend([
        item_line(
            selected == SettingsItem::ChangePassword,
            "Change password".to_owned(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled("    press p (or Enter) to start", dim)),
        Line::default(),
    ]);
    lines.extend(two_factor_lines(app));
    lines.extend(devices_lines(app.settings.selected));
    lines.extend(data_item_lines(selected));
    lines.extend([
        item_line(
            selected == SettingsItem::DeleteAll,
            "Delete all data".to_owned(),
            Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            "    press d (or Enter) to start; it asks for your password",
            dim,
        )),
        Line::default(),
        Line::from(format!(
            "    Currently stored: {}, {} and {}",
            plural(data.transactions.len(), "transaction"),
            plural(data.accounts.len(), "account"),
            if user_categories == 1 {
                "1 category".to_owned()
            } else {
                format!("{user_categories} categories")
            },
        )),
        Line::default(),
        item_line(
            selected == SettingsItem::SignOut,
            "Sign out".to_owned(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
    ]);
    if let Some(session) = &app.session {
        lines.push(Line::from(Span::styled(
            format!("    {} on {}", signed_in(&session.username), session.server),
            dim,
        )));
    }
    lines.push(Line::from(Span::styled(
        "    press s (or Enter) to end the session and sign in again",
        dim,
    )));
    let block = panel("Settings", !app.settings.dialog_open());
    let visible = usize::from(block.inner(area).height);
    let total = lines.len();
    let offset = keep_in_view(&app.settings.scroll, focus_rows(&lines), total, visible);
    frame.render_widget(Paragraph::new(lines).block(block).scroll((offset, 0)), area);
    if total > visible {
        let mut state = ScrollbarState::new(total - visible).position(usize::from(offset));
        let bar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(Some("▲"))
            .end_symbol(Some("▼"));
        let track = area.inner(Margin::new(0, 1));
        frame.render_stateful_widget(bar, track, &mut state);
    }

    render_dialogs(app, frame, area);
}

/// The two-factor item (title with its status once loaded, the key hint)
/// and a blank line.
fn two_factor_lines(app: &App) -> Vec<Line<'static>> {
    let status = app.settings.two_factor.as_ref().map_or_else(
        || "press t to check".to_owned(),
        |status| messages::two_factor_status(status.enabled, status.recovery_codes_left),
    );
    vec![
        item_line(
            app.settings.selected == SettingsItem::TwoFactor,
            format!("{}: {status}", messages::TWO_FACTOR_TITLE),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            "    press t (or Enter) to set up, turn off or forget remembered devices",
            Style::new().fg(Color::DarkGray),
        )),
        Line::default(),
    ]
}

/// The signed-in devices item (title, key hint) and a blank line.
fn devices_lines(selected: SettingsItem) -> Vec<Line<'static>> {
    vec![
        item_line(
            selected == SettingsItem::Devices,
            messages::SIGNED_IN_DEVICES_TITLE.to_owned(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            "    press v (or Enter) to see them or sign out the others",
            Style::new().fg(Color::DarkGray),
        )),
        Line::default(),
    ]
}

/// The Signed-in devices dialog: the hint, one line per device (this one
/// first), or the confirmation for signing out the others.
fn render_devices_dialog(frame: &mut Frame, area: Rect, dialog: &DevicesDialog) {
    let dim = Style::new().fg(Color::DarkGray);
    let (mut lines, hint) = if let Some(text) = dialog.confirm_text() {
        (
            vec![Line::from(text)],
            "y sign them out · n or Esc back to the list",
        )
    } else if dialog.devices.is_none() {
        (vec![Line::from(Span::styled("Loading…", dim))], "Esc close")
    } else {
        let mut rows = vec![
            Line::from(Span::styled(messages::SIGNED_IN_DEVICES_HINT, dim)),
            Line::default(),
        ];
        rows.extend(dialog.lines().into_iter().map(Line::from));
        if dialog
            .devices
            .as_deref()
            .is_some_and(|devices| sessions::other_count(devices) == 0)
        {
            rows.push(Line::from(Span::styled(messages::NO_OTHER_DEVICES, dim)));
        }
        let hint = "o sign out other devices · Esc close";
        (rows, hint)
    };
    // The rows (the hint and a confirmation may wrap), a blank, the key
    // hint and the borders.
    let content_rows = lines.len() + 2;
    let height = u16::try_from(content_rows + 4).unwrap_or(u16::MAX);
    let rect = popup(area, DIALOG_WIDTH + 2, height);
    frame.render_widget(Clear, rect);
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(hint, dim)));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(panel(messages::SIGNED_IN_DEVICES_TITLE, true)),
        rect,
    );
}

/// The Automatic backups… dialog: the hint, one line per backup (the
/// selected one marked), "Loading…" or the empty note.
fn render_auto_backups_dialog(frame: &mut Frame, area: Rect, dialog: &AutoBackupsDialog) {
    let dim = Style::new().fg(Color::DarkGray);
    let mut lines = vec![
        Line::from(Span::styled(messages::AUTO_BACKUPS_HINT, dim)),
        Line::default(),
    ];
    let hint = if dialog.backups.is_none() {
        lines.push(Line::from(Span::styled("Loading…", dim)));
        "Esc close"
    } else if let Some(note) = dialog.empty_note() {
        lines.push(Line::from(note));
        "Esc close"
    } else {
        lines.extend(
            dialog
                .lines()
                .into_iter()
                .enumerate()
                .map(|(index, line)| item_line(index == dialog.selected, line, Style::new())),
        );
        AUTO_BACKUPS_KEYS
    };
    // The rows (the hint wraps), a blank, the key hint and the borders.
    let content_rows = lines.len() + 2;
    let height = u16::try_from(content_rows + 4).unwrap_or(u16::MAX);
    let rect = popup(area, DIALOG_WIDTH + 2, height);
    frame.render_widget(Clear, rect);
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(hint, dim)));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(panel(messages::AUTO_BACKUPS_TITLE, true)),
        rect,
    );
}

/// Keys of the Automatic backups… list (dialog and footer).
pub const AUTO_BACKUPS_KEYS: &str = "↑↓ choose · Enter/s download · r restore · Esc close";

/// The rows of the selected item: its title and the note under it.
fn focus_rows(lines: &[Line<'_>]) -> std::ops::Range<usize> {
    let start = lines
        .iter()
        .position(|line| line.spans.first().is_some_and(|s| s.content == "▸ "))
        .unwrap_or(0);
    start..(start + 2).min(lines.len())
}

/// Moves the stored scroll offset the least that shows `focus` in a window
/// of `visible` rows over `total`, and returns it.
fn keep_in_view(
    scroll: &Cell<u16>,
    focus: std::ops::Range<usize>,
    total: usize,
    visible: usize,
) -> u16 {
    let max = total.saturating_sub(visible);
    let mut offset = usize::from(scroll.get()).min(max);
    if focus.start < offset {
        offset = focus.start;
    } else if focus.end > offset + visible {
        offset = focus.end - visible;
    }
    let offset = u16::try_from(offset.min(max)).unwrap_or(u16::MAX);
    scroll.set(offset);
    offset
}

/// The Back up…, Restore… and Undo… items, each followed by a blank line.
fn data_item_lines(selected: SettingsItem) -> Vec<Line<'static>> {
    let dim = Style::new().fg(Color::DarkGray);
    vec![
        item_line(
            selected == SettingsItem::BackUp,
            messages::BACK_UP_BUTTON.to_owned(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            "    press b (or Enter) to save all your data and settings to a file",
            dim,
        )),
        Line::default(),
        item_line(
            selected == SettingsItem::Restore,
            messages::RESTORE_BUTTON.to_owned(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            "    press r (or Enter) to replace everything with a backup file",
            dim,
        )),
        Line::default(),
        item_line(
            selected == SettingsItem::Undo,
            messages::UNDO_BUTTON.to_owned(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            "    press u (or Enter) to reverse a recent bulk change",
            dim,
        )),
        Line::default(),
        item_line(
            selected == SettingsItem::AutoBackups,
            messages::AUTO_BACKUPS_BUTTON.to_owned(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            "    press a (or Enter) to download or restore one of the server's daily backups",
            dim,
        )),
        Line::default(),
    ]
}

/// The Change password dialog: three masked boxes, the cursor in the
/// focused one.
fn render_password_dialog(frame: &mut Frame, area: Rect, dialog: &PasswordDialog) {
    const FIELDS: [(PasswordField, &str); 3] = [
        (PasswordField::Current, "Current"),
        (PasswordField::New, "New"),
        (PasswordField::Confirm, "Confirm"),
    ];
    // Three boxes, a blank, the rule, a blank, the hint and the borders.
    let rect = popup(area, PASSWORD_DIALOG_WIDTH + 2, 9);
    frame.render_widget(Clear, rect);
    let block = panel("Change Password", true);
    let inner = block.inner(rect);
    let dim = Style::new().fg(Color::DarkGray);
    let masked = |field| -> String { dialog.text(field).chars().map(|_| MASK).collect() };
    let mut lines: Vec<Line> = FIELDS
        .iter()
        .map(|&(field, label)| {
            let label_style = if dialog.focus == field {
                SELECTED
            } else {
                Style::new()
            };
            Line::from(vec![
                Span::styled(format!("{label:<PASSWORD_LABEL_WIDTH$}"), label_style),
                Span::styled(masked(field), Style::new().add_modifier(Modifier::BOLD)),
            ])
        })
        .collect();
    lines.extend([
        Line::default(),
        Line::from(Span::styled(
            format!("New passwords need at least {MIN_PASSWORD_LENGTH} characters."),
            dim,
        )),
        Line::default(),
        Line::from(Span::styled("Enter change · Esc cancel", dim)),
    ]);
    frame.render_widget(Paragraph::new(lines).block(block), rect);
    let row = FIELDS
        .iter()
        .position(|&(field, _)| field == dialog.focus)
        .unwrap_or(0);
    let row = u16::try_from(row).unwrap_or(u16::MAX);
    let column = u16::try_from(PASSWORD_LABEL_WIDTH + masked(dialog.focus).chars().count())
        .unwrap_or(u16::MAX);
    if row < inner.height && column < inner.width {
        frame.set_cursor_position((inner.x + column, inner.y + row));
    }
}

/// The folded sections item: the summary, a row of check boxes (`[x]` =
/// folded, the pointed one highlighted while the item is selected) and the
/// hint, then a blank line.
fn folded_sections_lines(app: &App) -> Vec<Line<'static>> {
    let selected = app.settings.selected == SettingsItem::FoldedSections;
    let mut boxes = vec![Span::raw("    ")];
    for (index, section) in SummarySection::ALL.into_iter().enumerate() {
        let mark = if app.preferences.is_folded(section) {
            "[x]"
        } else {
            "[ ]"
        };
        let style = if selected && index == app.settings.fold_cursor {
            SELECTED
        } else {
            Style::new()
        };
        boxes.push(Span::styled(format!("{mark} {}", section.label()), style));
        boxes.push(Span::raw("  "));
    }
    vec![
        item_line(
            selected,
            format!(
                "{}: {}",
                messages::FOLDED_SECTIONS_LABEL,
                messages::folded_sections(&app.preferences.folded)
            ),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(boxes),
        Line::from(Span::styled(
            format!("    ←→ pick one · {}", messages::FOLDED_SECTIONS_HINT),
            Style::new().fg(Color::DarkGray),
        )),
        Line::default(),
    ]
}

/// The upcoming days item ("… shows the next [30] days"), its note and a
/// blank line.
fn upcoming_days_lines(app: &App) -> Vec<Line<'static>> {
    let note = if app
        .settings
        .is_upcoming_pending(app.preferences.upcoming_days)
    {
        "    Enter to apply".to_owned()
    } else {
        format!("    {}", messages::UPCOMING_DAYS_HINT)
    };
    vec![
        item_line(
            app.settings.selected == SettingsItem::UpcomingDays,
            format!(
                "{} [{}] {}",
                messages::UPCOMING_DAYS_LABEL,
                app.settings.upcoming_input,
                messages::UPCOMING_DAYS_UNIT
            ),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(note, Style::new().fg(Color::DarkGray))),
        Line::default(),
    ]
}

/// The "Track new accounts" item (`[x]` when on), its hint and a blank
/// line.
fn track_new_accounts_lines(app: &App) -> Vec<Line<'static>> {
    let mark = if app.preferences.track_new_accounts {
        "[x]"
    } else {
        "[ ]"
    };
    vec![
        item_line(
            app.settings.selected == SettingsItem::TrackNewAccounts,
            format!("{mark} {}", messages::TRACK_NEW_ACCOUNTS_LABEL),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            format!("    {}", messages::TRACK_NEW_ACCOUNTS_HINT),
            Style::new().fg(Color::DarkGray),
        )),
        Line::default(),
    ]
}

/// The line under the pie item: the allowed range, or that typed digits
/// still need Enter.
fn pie_note(app: &App) -> String {
    if app.settings.is_pie_pending(app.preferences.pie_slices) {
        format!(
            "    Enter to apply (now the top {})",
            app.preferences.pie_slices
        )
    } else {
        format!(
            "    The rest are combined as \"Everything else\"; {MIN_PIE_SLICES} to {MAX_PIE_SLICES}"
        )
    }
}

/// The amount words item, its note and a blank line.
fn amount_words_lines(app: &App) -> Vec<Line<'static>> {
    vec![
        item_line(
            app.settings.selected == SettingsItem::AmountWords,
            format!(
                "{} [{}]",
                messages::AMOUNT_WORDS_LABEL,
                app.settings.amount_words_input
            ),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(
            amount_words_note(app),
            Style::new().fg(Color::DarkGray),
        )),
        Line::default(),
    ]
}

/// The line under the amount words item: the hint, or that typed text still
/// needs Enter.
fn amount_words_note(app: &App) -> String {
    if app
        .settings
        .is_amount_words_pending(&app.preferences.amount_words)
    {
        "    Enter to apply".to_owned()
    } else {
        format!("    {}", messages::AMOUNT_WORDS_HINT)
    }
}

/// A selectable item's title: marked with `▸` and highlighted when
/// `selected`.
pub(super) fn item_line(selected: bool, title: String, style: Style) -> Line<'static> {
    let (marker, style) = if selected {
        ("▸ ", style.patch(SELECTED))
    } else {
        ("  ", style)
    };
    Line::from(vec![Span::raw(marker), Span::styled(title, style)])
}

/// A confirmation that asks for the password: `message` wrapped, a masked
/// Password box with the cursor, and a `hint` line.
pub(super) fn render_password_confirm(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    border: Color,
    message: &str,
    password: &Password,
    hint: &str,
) {
    let width = usize::from(DIALOG_WIDTH);
    let message_rows = message.chars().count() / width + 1;
    // Message, blank, password, blank, hint and the borders.
    let height = u16::try_from(message_rows + 6).unwrap_or(u16::MAX);
    let dialog = popup(area, DIALOG_WIDTH + 2, height);
    frame.render_widget(Clear, dialog);
    let block = panel(title, true).border_style(Style::new().fg(border));
    let inner = block.inner(dialog);
    let label = format!("{}: ", messages::PASSWORD_LABEL);
    let masked = password.masked(MASK);
    let lines = vec![
        Line::from(message.to_owned()),
        Line::default(),
        Line::from(vec![
            Span::raw(label.clone()),
            Span::styled(masked.clone(), Style::new().add_modifier(Modifier::BOLD)),
        ]),
        Line::default(),
        Line::from(Span::styled(
            hint.to_owned(),
            Style::new().fg(Color::DarkGray),
        )),
    ];
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        dialog,
    );
    let row = u16::try_from(message_rows + 1).unwrap_or(u16::MAX);
    let column = u16::try_from(label.chars().count() + masked.chars().count()).unwrap_or(u16::MAX);
    if row < inner.height && column < inner.width {
        frame.set_cursor_position((inner.x + column, inner.y + row));
    }
}

/// The Back up… / Restore… file prompt with the cursor after the path.
pub(super) fn render_path_prompt(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    prompt: &PathPrompt,
    hint: &str,
) {
    let dialog = popup(area, DIALOG_WIDTH + 2, 6);
    frame.render_widget(Clear, dialog);
    let block = panel(title, true);
    let inner = block.inner(dialog);
    let dim = Style::new().fg(Color::DarkGray);
    let lines = vec![
        Line::from("File (a relative path is in the current folder):"),
        Line::from(Span::styled(
            prompt.path.clone(),
            Style::new().add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from(Span::styled(hint.to_owned(), dim)),
    ];
    frame.render_widget(Paragraph::new(lines).block(block), dialog);
    let column = u16::try_from(Span::raw(prompt.path.as_str()).width()).unwrap_or(u16::MAX);
    if column < inner.width {
        frame.set_cursor_position((inner.x + column, inner.y + 1));
    }
}

/// The open dialogs, the topmost last: Delete all data, Change password,
/// the restore confirmation and the file prompts (Back up… on top, even of
/// Delete all data).
fn render_dialogs(app: &App, frame: &mut Frame, area: Rect) {
    let settings = &app.settings;
    if let Some(dialog) = &settings.delete {
        render_password_confirm(
            frame,
            area,
            "Delete All Data",
            Color::Red,
            &messages::confirm_delete_all_data(&app.data),
            &dialog.password,
            "Enter delete everything · Ctrl+B back up first · Esc cancel",
        );
    }
    if let Some(dialog) = &settings.password {
        render_password_dialog(frame, area, dialog);
    }
    if let Some(dialog) = &settings.restore {
        render_password_confirm(
            frame,
            area,
            messages::RESTORE,
            Color::Yellow,
            &dialog.message,
            &dialog.password,
            "Enter restore · Esc cancel",
        );
    }
    if let Some(dialog) = &settings.undo {
        render_undo_dialog(frame, area, dialog);
    }
    if let Some(dialog) = &settings.devices {
        render_devices_dialog(frame, area, dialog);
    }
    if let Some(dialog) = &settings.auto_backups {
        render_auto_backups_dialog(frame, area, dialog);
    }
    if let Some(dialog) = &settings.two_factor_dialog {
        crate::ui::two_factor::render(frame, area, dialog, settings.two_factor.as_ref());
    }
    if let Some(prompt) = &settings.restore_path {
        render_path_prompt(
            frame,
            area,
            "Restore From File",
            prompt,
            "Enter choose · Esc cancel",
        );
    }
    if let Some(prompt) = &settings.backup {
        render_path_prompt(
            frame,
            area,
            "Back Up To File",
            prompt,
            "Enter or Ctrl+S save · Esc cancel",
        );
    }
}

/// The Undo… dialog: the restore points with the selected one marked, or
/// the confirmation for it, or "Nothing to undo".
fn render_undo_dialog(frame: &mut Frame, area: Rect, dialog: &UndoDialog) {
    let dim = Style::new().fg(Color::DarkGray);
    let (mut lines, hint) = if let Some(text) = dialog.confirm_text() {
        (vec![Line::from(text)], "y undo · n or Esc back to the list")
    } else if dialog.points.is_empty() {
        (vec![Line::from(messages::NO_UNDO)], "Esc close")
    } else {
        let rows = dialog
            .points
            .iter()
            .enumerate()
            .map(|(index, point)| {
                item_line(
                    index == dialog.selected,
                    dialog.row_text(point),
                    Style::new(),
                )
            })
            .collect();
        (rows, "↑↓ choose · Enter undo… · Esc close")
    };
    let content_rows = lines.len().max(if dialog.confirming { 3 } else { 1 });
    // The rows (a confirmation may wrap), a blank, the hint and the borders.
    let height = u16::try_from(content_rows + 4).unwrap_or(u16::MAX);
    let rect = popup(area, DIALOG_WIDTH + 2, height);
    frame.render_widget(Clear, rect);
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(hint, dim)));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(panel(messages::UNDO, true)),
        rect,
    );
}
