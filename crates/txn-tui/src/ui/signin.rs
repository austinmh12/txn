//! Drawing the sign-in screen. Nothing here changes state.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use txn_core::{SignInFocus, messages};

use crate::signin::{CodeFocus, SignInScreen, SignInStep};
use crate::ui::{SELECTED, panel, popup};

/// Inner width of the sign-in box.
const WIDTH: u16 = 64;
/// Width of the field labels, so the inputs line up.
const LABEL_WIDTH: usize = 10;
/// The character shown for each typed password character.
const MASK: char = '•';
/// Width of the code step's label ("Authentication code" and a gap).
const CODE_LABEL_WIDTH: usize = 21;
/// Footer key hints of the code step.
pub const CODE_HINT: &str =
    "Enter sign in · Tab/↑↓ code or tick box · Space tick · Esc back · Ctrl+C quit";
/// Footer key hints.
pub const HINT: &str = "Enter sign in · Tab/Shift-Tab or ↑↓ field · Space tick · Esc quit";

/// Draws the sign-in screen with the cursor in the focused text field.
pub fn render(screen: &SignInScreen, frame: &mut Frame) {
    if screen.step == SignInStep::Code {
        render_code(screen, frame);
        return;
    }
    let [body, footer] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(frame.area());
    let dialog = popup(body, WIDTH + 2, 13);
    frame.render_widget(Clear, dialog);
    let block = panel("Sign In", true);
    let inner = block.inner(dialog);

    let form = &screen.form;
    let password: String = form.password.chars().map(|_| MASK).collect();
    let check = if form.remember { "[x]" } else { "[ ]" };
    let dim = Style::new().fg(Color::DarkGray);
    let mut lines = vec![
        Line::from(Span::styled(
            "Server: e.g. https://budget.example.com or localhost:3000",
            dim,
        )),
        Line::default(),
        field_line(screen, SignInFocus::Server, "Server", &form.server),
        field_line(screen, SignInFocus::Username, "Username", &form.username),
        field_line(screen, SignInFocus::Password, "Password", &password),
        Line::default(),
        Line::from(vec![
            Span::raw(" ".repeat(LABEL_WIDTH)),
            Span::styled(
                format!("{check} Remember me"),
                label_style(screen, SignInFocus::Remember),
            ),
        ]),
        Line::from(Span::styled(
            format!(
                "{}remembers the server and username, never the password",
                " ".repeat(LABEL_WIDTH)
            ),
            dim,
        )),
        Line::default(),
    ];
    if let Some(status) = &screen.status {
        let color = if status.is_error {
            Color::Red
        } else {
            Color::Green
        };
        lines.push(Line::from(Span::styled(
            status.text.as_str(),
            Style::new().fg(color),
        )));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        dialog,
    );
    frame.render_widget(Paragraph::new(Line::from(Span::styled(HINT, dim))), footer);

    if let Some((row, text)) = match screen.focus {
        SignInFocus::Server => Some((2, form.server.as_str())),
        SignInFocus::Username => Some((3, form.username.as_str())),
        SignInFocus::Password => Some((4, password.as_str())),
        SignInFocus::Remember => None,
    } {
        set_cursor(frame, inner, row, text);
    }
}

/// The code step: the authentication code box and "Remember this device".
fn render_code(screen: &SignInScreen, frame: &mut Frame) {
    let [body, footer] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(frame.area());
    let dialog = popup(body, WIDTH + 2, 10);
    frame.render_widget(Clear, dialog);
    let block = panel(messages::TWO_FACTOR_TITLE, true);
    let inner = block.inner(dialog);
    let dim = Style::new().fg(Color::DarkGray);
    let mut label = Style::new();
    if screen.code_focus == CodeFocus::Code {
        label = label.patch(SELECTED);
    }
    let mut tick = Style::new();
    if screen.code_focus == CodeFocus::Remember {
        tick = tick.patch(SELECTED);
    }
    let check = if screen.code.remember { "[x]" } else { "[ ]" };
    let mut lines = vec![
        Line::from(Span::styled(messages::CODE_HINT, dim)),
        Line::default(),
        Line::from(vec![
            Span::styled(
                format!("{:<CODE_LABEL_WIDTH$}", messages::CODE_LABEL),
                label,
            ),
            Span::styled(
                screen.code.code.clone(),
                Style::new().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::default(),
        Line::from(vec![
            Span::raw(" ".repeat(CODE_LABEL_WIDTH)),
            Span::styled(format!("{check} {}", messages::REMEMBER_DEVICE_LABEL), tick),
        ]),
        Line::default(),
    ];
    if let Some(status) = &screen.status {
        let color = if status.is_error {
            Color::Red
        } else {
            Color::Green
        };
        lines.push(Line::from(Span::styled(
            status.text.as_str(),
            Style::new().fg(color),
        )));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        dialog,
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(CODE_HINT, dim))),
        footer,
    );
    if screen.code_focus == CodeFocus::Code {
        let column = u16::try_from(CODE_LABEL_WIDTH + Span::raw(screen.code.code.as_str()).width())
            .unwrap_or(u16::MAX);
        if 2 < inner.height && column < inner.width {
            frame.set_cursor_position((inner.x + column, inner.y + 2));
        }
    }
}

/// `Label     value`, the label highlighted when focused and red when the
/// field needs fixing.
fn field_line(
    screen: &SignInScreen,
    field: SignInFocus,
    label: &str,
    value: &str,
) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<LABEL_WIDTH$}"), label_style(screen, field)),
        Span::styled(value.to_owned(), Style::new().add_modifier(Modifier::BOLD)),
    ])
}

/// Highlighted when `field` has the cursor, red when it needs fixing.
fn label_style(screen: &SignInScreen, field: SignInFocus) -> Style {
    let mut style = Style::new();
    if screen.is_invalid(field) {
        style = style.fg(Color::Red);
    }
    if screen.focus == field {
        style = style.patch(SELECTED);
    }
    style
}

/// Puts the cursor after `text` on `row` of the box.
fn set_cursor(frame: &mut Frame, inner: Rect, row: u16, text: &str) {
    let column = u16::try_from(LABEL_WIDTH + Span::raw(text).width()).unwrap_or(u16::MAX);
    if row < inner.height && column < inner.width {
        frame.set_cursor_position((inner.x + column, inner.y + row));
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::crossterm::event::KeyCode;
    use txn_client::ClientError;
    use txn_core::{Remembered, SignInField};

    use super::*;
    use crate::test_support::{ch, key};

    fn draw(screen: &SignInScreen) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        terminal.draw(|frame| render(screen, frame)).unwrap();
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

    fn screen_text(screen: &SignInScreen) -> String {
        lines(&draw(screen)).join("\n")
    }

    /// Foreground colour of the first cell of `needle`.
    fn fg_of(screen: &SignInScreen, needle: &str) -> Color {
        let buffer = draw(screen);
        let (x, y) = lines(&buffer)
            .iter()
            .enumerate()
            .find_map(|(y, line)| {
                let byte = line.find(needle)?;
                Some((line[..byte].chars().count(), y))
            })
            .unwrap_or_else(|| panic!("`{needle}` not on screen"));
        buffer[(u16::try_from(x).unwrap(), u16::try_from(y).unwrap())].fg
    }

    fn remembered() -> SignInScreen {
        SignInScreen::new(Some(Remembered {
            server: "https://db.local".into(),
            username: "alice".into(),
        }))
    }

    #[test]
    fn shows_every_field() {
        let text = screen_text(&SignInScreen::new(None));
        assert!(
            ["Server", "Username", "Password", "[ ] Remember me"]
                .iter()
                .all(|label| text.contains(label)),
            "{text}"
        );
    }

    #[test]
    fn gives_an_example_server_address() {
        assert!(
            screen_text(&SignInScreen::new(None))
                .contains("e.g. https://budget.example.com or localhost:3000")
        );
    }

    #[test]
    fn shows_remembered_values_and_ticked_box() {
        let text = screen_text(&remembered());
        assert!(
            text.contains("https://db.local") && text.contains("alice") && text.contains("[x]"),
            "{text}"
        );
    }

    #[test]
    fn masks_the_password() {
        let mut screen = remembered();
        for c in "hunter2".chars() {
            screen.handle_key(&ch(c));
        }
        let text = screen_text(&screen);
        assert!(
            text.contains("•••••••") && !text.contains("hunter2"),
            "{text}"
        );
    }

    #[test]
    fn shows_signing_in() {
        let mut screen = remembered();
        screen.handle_key(&ch('x'));
        screen.handle_key(&key(KeyCode::Enter));
        assert!(screen_text(&screen).contains(txn_core::messages::SIGNING_IN));
    }

    #[test]
    fn sign_in_error_is_red() {
        let mut screen = remembered();
        screen.failed(&ClientError::BadLogin);
        assert_eq!(fg_of(&screen, "Wrong username"), Color::Red);
    }

    #[test]
    fn invalid_field_label_is_red() {
        let mut screen = remembered();
        screen.invalid = Some(SignInField::Username);
        assert_eq!(fg_of(&screen, "Username"), Color::Red);
    }

    #[test]
    fn footer_explains_the_keys() {
        assert!(screen_text(&SignInScreen::new(None)).contains("Enter sign in"));
    }

    #[test]
    fn ended_session_is_shown() {
        assert!(
            screen_text(&SignInScreen::session_ended(None))
                .contains(txn_core::messages::NOT_SIGNED_IN)
        );
    }

    #[test]
    fn signed_out_is_shown() {
        assert!(
            screen_text(&SignInScreen::signed_out(None)).contains(txn_core::messages::SIGNED_OUT)
        );
    }

    mod code_step {
        use super::*;

        fn asking() -> SignInScreen {
            let mut screen = remembered();
            screen.asks_for_code();
            screen
        }

        #[test]
        fn shows_the_title_label_hint_and_tick_box() {
            let text = screen_text(&asking());
            assert!(
                [
                    messages::TWO_FACTOR_TITLE,
                    messages::CODE_LABEL,
                    messages::CODE_HINT,
                    "[ ] Remember this device for 30 days"
                ]
                .iter()
                .all(|part| text.contains(part)),
                "{text}"
            );
        }

        #[test]
        fn hides_the_password_fields() {
            assert!(!screen_text(&asking()).contains("Server"));
        }

        #[test]
        fn shows_the_typed_code() {
            let mut screen = asking();
            for c in "123456".chars() {
                screen.handle_key(&ch(c));
            }
            assert!(screen_text(&screen).contains("123456"));
        }

        #[test]
        fn shows_a_ticked_box() {
            let mut screen = asking();
            screen.code.remember = true;
            assert!(screen_text(&screen).contains("[x] Remember this device"));
        }

        #[test]
        fn wrong_code_is_red() {
            let mut screen = asking();
            screen.failed(&ClientError::WrongCode);
            assert_eq!(
                fg_of(&screen, &ClientError::WrongCode.to_string()),
                Color::Red
            );
        }

        #[test]
        fn footer_names_esc_back() {
            assert!(screen_text(&asking()).contains("Esc back"));
        }

        #[test]
        fn verifying_shows_signing_in() {
            let mut screen = asking();
            for c in "123456".chars() {
                screen.handle_key(&ch(c));
            }
            screen.handle_key(&key(KeyCode::Enter));
            assert!(screen_text(&screen).contains(messages::SIGNING_IN));
        }
    }
}
