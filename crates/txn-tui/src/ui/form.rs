//! Rendering of the transaction and bill forms.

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

/// Rows reserved under the Save button for its (wrapped) hint.
pub const SAVE_HINT_ROWS: usize = 2;

/// Draws `editor` in a bordered panel. `active` panels show focus and cursor.
pub fn render_form(
    frame: &mut Frame,
    area: Rect,
    editor: &impl FormEditor,
    data: &Snapshot,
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
            lines.push(save_button(hint.is_none(), focused));
            continue;
        }
        let value = editor.value(field);
        if focused && field.is_text() {
            cursor = Some((LABEL_WIDTH + Span::raw(value).width(), lines.len()));
        }
        // A blank category saves as "Other", so show that as a placeholder.
        let value = if field == Field::Category && value.trim().is_empty() {
            Span::styled(OTHER_CATEGORY, Style::new().fg(Color::DarkGray))
        } else {
            Span::raw(value)
        };
        let (marker, label_style) = if focused {
            (
                "▸ ",
                Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            )
        } else {
            ("  ", Style::new().fg(Color::Gray))
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{marker}{:<12}", field.label()), label_style),
            value,
        ]));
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
