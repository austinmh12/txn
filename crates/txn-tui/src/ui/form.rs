//! Rendering of the transaction and repeat forms.

use chrono::NaiveDate;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use txn_core::{OTHER_CATEGORY, Snapshot};

use crate::editor::{Field, FormEditor};
use crate::ui::panel;

/// Columns taken by the focus marker and the field label.
const LABEL_WIDTH: usize = 14;

/// Columns the Save button and its hint are indented by.
const BUTTON_INDENT: u16 = 2;

/// Columns a field's note is indented by.
const NOTE_INDENT: usize = 4;

/// The Clear item beside Save; not focusable, it names its key instead.
const CLEAR_BUTTON: &str = "[ Ctrl+L Clear ]";

/// Rows reserved under the Save button for its (wrapped) hint.
pub const SAVE_HINT_ROWS: usize = 2;

/// Draws `editor` in a bordered panel; `today` dates the repeat note.
/// `active` panels show focus and cursor. Checkbox fields (the edit
/// dialog's "Cleared on …") draw as `[x] label`.
pub fn render_form(
    frame: &mut Frame,
    area: Rect,
    editor: &impl FormEditor,
    data: &Snapshot,
    today: NaiveDate,
    active: bool,
) {
    let block = panel(editor.title(), active);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let suggestions = editor.suggestions(data);
    let hint = editor.save_hint();
    let mut lines: Vec<Line> = Vec::new();
    let mut cursor = None;
    for &field in editor.fields() {
        let focused = active && field == editor.focus();
        if field == Field::Save {
            lines.push(Line::default());
            let mut buttons = save_button(hint.is_none(), focused);
            if editor.can_clear() {
                buttons.push_span(Span::raw("  "));
                buttons.push_span(Span::styled(CLEAR_BUTTON, Style::new().fg(Color::Gray)));
            }
            lines.push(buttons);
            continue;
        }
        if let Some((label, ticked)) = editor.checkbox(field) {
            lines.push(checkbox_line(&label, ticked, focused));
            continue;
        }
        let value = editor.value(field);
        if focused && field.is_text() {
            cursor = Some((LABEL_WIDTH + Span::raw(value).width(), lines.len()));
        }
        // A blank category saves as "Other", so show that as a placeholder.
        let placeholder = if field == Field::Category {
            Some(OTHER_CATEGORY.to_owned())
        } else {
            editor.placeholder(field)
        };
        let grey = Style::new().fg(Color::DarkGray);
        let value = match placeholder {
            Some(text) if value.trim().is_empty() => Span::styled(text, grey),
            _ => Span::raw(value),
        };
        let (marker, label_style) = if focused {
            (
                "▸ ",
                Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            )
        } else {
            ("  ", Style::new().fg(Color::Gray))
        };
        let mut spans = vec![
            Span::styled(format!("{marker}{:<12}", field.label()), label_style),
            value,
        ];
        if let Some(suffix) = editor.suffix(field) {
            spans.push(Span::styled(suffix, grey));
        }
        lines.push(Line::from(spans));
        if let Some((note, problem)) = editor.note_after(field, today) {
            let style = if problem {
                Style::new().fg(Color::Red)
            } else {
                Style::new().fg(Color::DarkGray)
            };
            let width = usize::from(inner.width).saturating_sub(NOTE_INDENT).max(10);
            lines.extend(wrap_words(&note, width).into_iter().map(|part| {
                Line::from(vec![
                    Span::raw(" ".repeat(NOTE_INDENT)),
                    Span::styled(part, style),
                ])
            }));
        }
        if focused {
            lines.extend(suggestions.iter().enumerate().map(|(i, name)| {
                let style = if i == editor.highlighted() {
                    Style::new().add_modifier(Modifier::REVERSED)
                } else {
                    Style::new().fg(Color::Cyan)
                };
                Line::from(vec![
                    Span::raw(" ".repeat(LABEL_WIDTH)),
                    Span::styled(format!("› {name}"), style),
                ])
            }));
        }
    }
    let used = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    frame.render_widget(Paragraph::new(lines), inner);

    if let Some(hint) = hint {
        render_save_hint(frame, inner, used, hint);
    }

    if let Some((x, y)) = cursor
        && inner.width > 0
    {
        let x = u16::try_from(x).unwrap_or(u16::MAX).min(inner.width - 1);
        let y = u16::try_from(y).unwrap_or(u16::MAX);
        if y < inner.height {
            frame.set_cursor_position((inner.x + x, inner.y + y));
        }
    }
}

/// The grey, wrapped reason Save is disabled, `used` rows down `inner`.
fn render_save_hint(frame: &mut Frame, inner: Rect, used: u16, hint: String) {
    let below = Rect::new(
        inner.x.saturating_add(BUTTON_INDENT),
        inner.y.saturating_add(used),
        inner.width.saturating_sub(BUTTON_INDENT),
        u16::try_from(SAVE_HINT_ROWS).unwrap_or(u16::MAX),
    )
    .intersection(inner);
    let hint = Paragraph::new(Span::styled(hint, Style::new().fg(Color::DarkGray)))
        .wrap(Wrap { trim: true });
    frame.render_widget(hint, below);
}

/// A checkbox row: `[x] label`, highlighted when focused.
fn checkbox_line(label: &str, ticked: bool, focused: bool) -> Line<'static> {
    let (marker, style) = if focused {
        (
            "▸ ",
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        )
    } else {
        ("  ", Style::new().fg(Color::Gray))
    };
    let mark = if ticked { "[x]" } else { "[ ]" };
    Line::from(Span::styled(format!("{marker}{mark} {label}"), style))
}

/// The Save button: green when enabled, grey when the form is incomplete
/// (the hint under it says what is missing).
fn save_button(enabled: bool, focused: bool) -> Line<'static> {
    let mut style = if enabled {
        Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::DarkGray)
    };
    if focused {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let indent = " ".repeat(usize::from(BUTTON_INDENT));
    Line::from(vec![Span::raw(indent), Span::styled("[ Save ]", style)])
}

/// `text` split into lines of at most `width` columns at spaces (a longer
/// word gets a line of its own).
pub fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_words_breaks_at_spaces() {
        assert_eq!(
            wrap_words("Saves 4 transactions: 12/10/2026 to 12/31/2026", 24),
            ["Saves 4 transactions:", "12/10/2026 to 12/31/2026"]
        );
    }

    #[test]
    fn wrap_words_keeps_a_long_word_whole() {
        assert_eq!(wrap_words("abcdef gh", 3), ["abcdef", "gh"]);
    }
}
