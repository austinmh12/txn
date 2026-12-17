//! Drawing the Settings page's Two-factor sign-in dialog. Nothing here
//! changes state.

use chrono::Local;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use txn_core::api::TwoFactorStatus;
use txn_core::messages;

use crate::pages::two_factor::{Codes, Setup, Step, TwoFactorDialog};
use crate::ui::settings::{item_line, render_password_confirm, render_path_prompt};
use crate::ui::{panel, popup};

/// Inner width of the dialog's panels.
const WIDTH: u16 = 76;
/// Rows of the setup step around the QR code: the hint (2), a blank, a blank,
/// the key, a blank, the code box with its hint, a blank and the key hint.
const SETUP_ROWS_AROUND_QR: usize = 11;
/// Label of the setup step's code box.
const CODE_LABEL_WIDTH: usize = 21;

/// Footer key hints for the dialog's step.
pub fn hint(dialog: &TwoFactorDialog) -> &'static str {
    match &dialog.step {
        Step::List => {
            "↑↓ device · s set up · o turn off · n new recovery codes · f forget · F forget all · Esc close"
        }
        Step::Password { .. } => "Type your password · Enter continue · Esc back",
        Step::Setup(_) => "Type the code from your app · Enter turn on · Esc cancel",
        Step::Codes(Codes { save: Some(_), .. }) => {
            "Type a file path · Enter or Ctrl+S save · Esc cancel"
        }
        Step::Codes(_) => "s save to file · Enter I've saved them",
    }
}

/// Draws the dialog for its current step.
pub fn render(
    frame: &mut Frame,
    area: Rect,
    dialog: &TwoFactorDialog,
    status: Option<&TwoFactorStatus>,
) {
    match &dialog.step {
        Step::List => render_list(frame, area, dialog, status),
        Step::Password { purpose, password } => render_password_confirm(
            frame,
            area,
            messages::TWO_FACTOR_TITLE,
            Color::Yellow,
            purpose.message(),
            password,
            "Enter continue · Esc back",
        ),
        Step::Setup(setup) => render_setup(frame, area, setup),
        Step::Codes(codes) => render_codes(frame, area, codes),
    }
}

/// The status, the remembered devices and the keys.
fn render_list(
    frame: &mut Frame,
    area: Rect,
    dialog: &TwoFactorDialog,
    status: Option<&TwoFactorStatus>,
) {
    let dim = Style::new().fg(Color::DarkGray);
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let mut lines = vec![
        Line::from(status.map_or_else(
            || "Loading…".to_owned(),
            |status| {
                format!(
                    "Status: {}",
                    messages::two_factor_status(status.enabled, status.recovery_codes_left)
                )
            },
        )),
        Line::default(),
        Line::from(Span::styled(messages::REMEMBERED_DEVICES_TITLE, bold)),
    ];
    match status {
        Some(status) if !status.devices.is_empty() => {
            for (index, device) in status.devices.iter().enumerate() {
                let text = messages::device_line(
                    &device.label,
                    device.last_used_at.with_timezone(&Local).date_naive(),
                    device.expires_at.with_timezone(&Local).date_naive(),
                    device.current,
                );
                lines.push(item_line(index == dialog.selected, text, Style::new()));
            }
        }
        Some(_) => lines.push(Line::from(Span::styled(
            format!("  {}", messages::NO_REMEMBERED_DEVICES),
            dim,
        ))),
        None => {}
    }
    let keys = format!(
        "s {} · o {} · n {} · f {} · F {} · Esc close",
        messages::SET_UP_TWO_FACTOR_BUTTON,
        messages::TURN_OFF_TWO_FACTOR_BUTTON,
        messages::NEW_RECOVERY_CODES_BUTTON,
        messages::FORGET_DEVICE_BUTTON,
        messages::FORGET_ALL_DEVICES_BUTTON,
    );
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(keys, dim)));
    // The rows, the keys' second row if they wrap, and the borders.
    let height = u16::try_from(lines.len() + 3).unwrap_or(u16::MAX);
    let rect = popup(area, WIDTH + 2, height);
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(panel(messages::TWO_FACTOR_TITLE, true)),
        rect,
    );
}

/// How wide a QR code is in terminal columns.
fn qr_columns(lines: &[String]) -> usize {
    lines.first().map_or(0, |line| line.chars().count())
}

/// The QR code that fits `area` (the one with the wide border, else the
/// tighter one), if any.
fn qr_that_fits(area: Rect, setup: &Setup) -> Option<&[String]> {
    [&setup.qr_wide, &setup.qr_tight]
        .into_iter()
        .map(Vec::as_slice)
        .find(|lines| {
            !lines.is_empty()
                && usize::from(area.height) >= lines.len() + SETUP_ROWS_AROUND_QR + 2
                && usize::from(area.width) >= qr_columns(lines) + 4
        })
}

/// The setup step: the QR code (or why it isn't drawn), the key and the
/// confirmation code box.
fn render_setup(frame: &mut Frame, area: Rect, setup: &Setup) {
    let dim = Style::new().fg(Color::DarkGray);
    let qr = qr_that_fits(area, setup);
    let width = qr.map_or(WIDTH, |lines| {
        WIDTH.max(u16::try_from(qr_columns(lines)).unwrap_or(u16::MAX))
    });
    let hint_rows = messages::SCAN_QR_HINT.chars().count() / usize::from(width) + 1;
    let mut lines = vec![Line::from(messages::SCAN_QR_HINT), Line::default()];
    match qr {
        Some(qr_lines) => {
            let style = Style::new().fg(Color::Black).bg(Color::White);
            lines.extend(
                qr_lines
                    .iter()
                    .map(|line| Line::from(Span::styled(line.clone(), style)).centered()),
            );
        }
        None => lines.push(Line::from(Span::styled(
            no_qr_text(setup),
            Style::new().fg(Color::Yellow),
        ))),
    }
    let qr_rows = lines.len() - 2;
    lines.extend([
        Line::default(),
        Line::from(vec![
            Span::raw(format!("{}: ", messages::SECRET_KEY_LABEL)),
            Span::styled(setup.key.clone(), Style::new().add_modifier(Modifier::BOLD)),
        ]),
        Line::default(),
        Line::from(vec![
            Span::styled(
                format!("{:<CODE_LABEL_WIDTH$}", messages::CODE_LABEL),
                crate::ui::SELECTED,
            ),
            Span::styled(
                setup.code.clone(),
                Style::new().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(messages::SETUP_CODE_HINT, dim)),
        Line::default(),
        Line::from(Span::styled("Enter turn on · Esc cancel", dim)),
    ]);
    let height = u16::try_from(lines.len() + hint_rows + 2).unwrap_or(u16::MAX);
    let rect = popup(area, width + 2, height);
    frame.render_widget(Clear, rect);
    let block = panel(messages::TWO_FACTOR_TITLE, true);
    let inner = block.inner(rect);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        rect,
    );
    // The code box: after the hint, the blank, the QR rows, a blank, the key and a blank.
    let row = u16::try_from(hint_rows + 1 + qr_rows + 3).unwrap_or(u16::MAX);
    let column = u16::try_from(CODE_LABEL_WIDTH + setup.code.chars().count()).unwrap_or(u16::MAX);
    if row < inner.height && column < inner.width {
        frame.set_cursor_position((inner.x + column, inner.y + row));
    }
}

/// Why no QR code is drawn: the core text when it can't be made, else how
/// big a terminal it needs.
fn no_qr_text(setup: &Setup) -> String {
    if let Some(error) = &setup.qr_error {
        return error.clone();
    }
    let rows = setup.qr_tight.len() + SETUP_ROWS_AROUND_QR + 2;
    let columns = qr_columns(&setup.qr_tight) + 4;
    format!(
        "The terminal is too small for the QR code (it needs {columns} columns by {rows} rows). Type in the key instead."
    )
}

/// The new recovery codes in two columns, with the save prompt on top.
fn render_codes(frame: &mut Frame, area: Rect, codes: &Codes) {
    let dim = Style::new().fg(Color::DarkGray);
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let mut lines = vec![
        Line::from(Span::styled(messages::RECOVERY_CODES_TITLE, bold)),
        Line::default(),
    ];
    let half = codes.codes.len().div_ceil(2);
    for row in 0..half {
        let left = codes.codes.get(row).map_or("", String::as_str);
        let right = codes.codes.get(row + half).map_or("", String::as_str);
        lines.push(Line::from(Span::styled(
            format!("  {left:<20}{right}"),
            bold,
        )));
    }
    lines.extend([
        Line::default(),
        Line::from(messages::RECOVERY_CODES_HINT),
        Line::default(),
        Line::from(Span::styled(
            format!(
                "s {} · Enter {} (select text with the mouse to copy it)",
                messages::SAVE_CODES_BUTTON,
                messages::SAVED_CODES_BUTTON
            ),
            dim,
        )),
    ]);
    // The lines, the wrapped extra rows of the hints and the borders.
    let height = u16::try_from(lines.len() + 4).unwrap_or(u16::MAX);
    let rect = popup(area, WIDTH + 2, height);
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(panel(messages::TWO_FACTOR_TITLE, true)),
        rect,
    );
    if let Some(prompt) = &codes.save {
        render_path_prompt(
            frame,
            area,
            "Save Recovery Codes",
            prompt,
            "Enter or Ctrl+S save · Esc cancel",
        );
    }
}
