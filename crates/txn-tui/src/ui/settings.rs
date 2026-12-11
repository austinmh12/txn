//! Settings page: the startup tab, the sync interval, what is stored, the
//! delete-all dialog and signing out.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use txn_core::Credentials;
use txn_core::messages::{plural, signed_in};
use txn_core::sync::{MAX_MINUTES, MIN_MINUTES};

use crate::app::App;
use crate::pages::settings::{CONFIRM_WORD, RESET_WARNING, SettingsItem};
use crate::ui::{SELECTED, panel, popup};

/// Inner width of the delete-all dialog: the longest warning line fits.
const DIALOG_WIDTH: u16 = 76;

/// Draws the Settings page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let data = &app.data;
    let user_categories = data.categories.iter().filter(|c| !c.is_protected).count();
    let dim = Style::new().fg(Color::DarkGray);
    let selected = app.settings.selected;
    let start_page = app.preferences.start_page;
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
        let credentials = Credentials {
            host: session.host.clone(),
            username: session.username.clone(),
            password: String::new(),
        };
        lines.push(Line::from(Span::styled(
            format!("    {}", signed_in(&credentials)),
            dim,
        )));
    }
    lines.push(Line::from(Span::styled(
        "    press s (or Enter) to close the connection and sign in again",
        dim,
    )));
    let block = panel("Settings", app.settings.confirm.is_none());
    frame.render_widget(Paragraph::new(lines).block(block), area);

    if let Some(text) = &app.settings.confirm {
        render_dialog(frame, area, text);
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
