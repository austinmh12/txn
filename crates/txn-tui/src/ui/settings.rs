//! Settings page: the startup tab, the sync interval, the pie size, changing the password,
//! what is stored, the delete-all dialog and signing out.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use txn_core::details::{MAX_PIE_SLICES, MIN_PIE_SLICES};
use txn_core::messages::{plural, signed_in};
use txn_core::signin::MIN_PASSWORD_LENGTH;
use txn_core::sync::{MAX_MINUTES, MIN_MINUTES};

use crate::app::{App, Page};
use crate::pages::settings::{
    CONFIRM_WORD, PasswordDialog, PasswordField, RESET_WARNING, SettingsItem,
};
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
            selected == SettingsItem::DeleteAll,
            "Delete all data".to_owned(),
            Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
        Line::from(Span::styled("    press d (or Enter) to start", dim)),
        Line::default(),
        Line::from("    Currently stored:"),
        Line::from(format!(
            "      {}",
            plural(data.transactions.len(), "transaction")
        )),
        Line::from(format!("      {}", plural(data.bills.len(), "bill"))),
        Line::from(format!("      {}", plural(data.accounts.len(), "account"))),
        Line::from(format!(
            "      {user_categories} {}",
            if user_categories == 1 {
                "category"
            } else {
                "categories"
            }
        )),
        Line::default(),
        Line::from(Span::styled(
            "    The built-in \"Other\" and \"Start\" categories are always kept.",
            dim,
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
    let dialog_open = app.settings.confirm.is_some() || app.settings.password.is_some();
    let block = panel("Settings", !dialog_open);
    frame.render_widget(Paragraph::new(lines).block(block), area);

    if let Some(text) = &app.settings.confirm {
        render_dialog(frame, area, text);
    }
    if let Some(dialog) = &app.settings.password {
        render_password_dialog(frame, area, dialog);
    }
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

/// The "type DELETE to confirm" dialog with the cursor after `text`.
fn render_dialog(frame: &mut Frame, area: Rect, text: &str) {
    let warning_rows = RESET_WARNING.len();
    // Warning, blank, instruction, input, blank, hint and the borders.
    let height = u16::try_from(warning_rows + 7).unwrap_or(u16::MAX);
    let dialog = popup(area, DIALOG_WIDTH + 2, height);
    frame.render_widget(Clear, dialog);
    let block = panel("Delete All Data", true).border_style(Style::new().fg(Color::Red));
    let inner = block.inner(dialog);
    let mut lines: Vec<Line> = RESET_WARNING.iter().map(|&l| Line::from(l)).collect();
    lines.extend([
        Line::default(),
        Line::from(format!("Type {CONFIRM_WORD} to confirm:")),
        Line::from(Span::styled(
            text,
            Style::new().add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from(Span::styled(
            "Enter delete everything · Esc cancel",
            Style::new().fg(Color::DarkGray),
        )),
    ]);
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        dialog,
    );
    // The input sits below the warning, a blank and the instruction.
    let row = u16::try_from(warning_rows + 2).unwrap_or(u16::MAX);
    let column = u16::try_from(Span::raw(text).width()).unwrap_or(u16::MAX);
    if row < inner.height && column < inner.width {
        frame.set_cursor_position((inner.x + column, inner.y + row));
    }
}
