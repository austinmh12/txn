//! Settings page: the startup tab, the sync interval, the pie size, changing the password,
//! what is stored, the delete-all dialog and signing out.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use txn_core::details::{MAX_PIE_SLICES, MIN_PIE_SLICES};
use txn_core::messages::{self, plural, signed_in};
use txn_core::signin::MIN_PASSWORD_LENGTH;
use txn_core::sync::{MAX_MINUTES, MIN_MINUTES};

use crate::app::{App, Page};
use crate::pages::backup::{Password, PathPrompt};
use crate::pages::settings::{PasswordDialog, PasswordField, SettingsItem};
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
        item_line(
            selected == SettingsItem::SyncMinutes,
            format!("Sync every [{}] minutes", app.settings.sync_input),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled(sync_note(app), dim)),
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
        item_line(
            selected == SettingsItem::ChangePassword,
            "Change password".to_owned(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled("    press p (or Enter) to start", dim)),
        Line::default(),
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
    ];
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
    frame.render_widget(Paragraph::new(lines).block(block), area);

    render_dialogs(app, frame, area);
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

/// The line under the sync item: the allowed range, or that typed minutes
/// still need Enter.
fn sync_note(app: &App) -> String {
    if app.settings.is_sync_pending(app.preferences.sync_minutes) {
        format!(
            "    Enter to apply (now every {} minutes)",
            app.preferences.sync_minutes
        )
    } else {
        format!(
            "    F12 syncs now; synced automatically, {MIN_MINUTES} to {MAX_MINUTES} minutes apart"
        )
    }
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

/// A selectable item's title: marked with `▸` and highlighted when
/// `selected`.
fn item_line(selected: bool, title: String, style: Style) -> Line<'static> {
    let (marker, style) = if selected {
        ("▸ ", style.patch(SELECTED))
    } else {
        ("  ", style)
    };
    Line::from(vec![Span::raw(marker), Span::styled(title, style)])
}

/// A confirmation that asks for the password: `message` wrapped, a masked
/// Password box with the cursor, and a `hint` line.
fn render_password_confirm(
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
fn render_path_prompt(frame: &mut Frame, area: Rect, title: &str, prompt: &PathPrompt, hint: &str) {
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
