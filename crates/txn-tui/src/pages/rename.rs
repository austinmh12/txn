//! The regex description rename dialog, shared by the Transactions page
//! (renames saved transactions) and the Import page (renames rows before
//! importing).

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::bulk::DescriptionRename;

use crate::text::edit_text;

/// A field of the rename dialog.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RenameField {
    /// The regular expression descriptions must match.
    #[default]
    Pattern,
    /// The new description.
    Description,
}

/// What a key did to a [`RenameDialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameKey {
    /// The key was used.
    Handled,
    /// The key meant nothing here.
    Ignored,
    /// Enter on the description, or Ctrl+S: run the rename.
    Submit,
    /// Esc: close the dialog.
    Cancel,
}

/// Pattern and new description being typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenameDialog {
    /// Pattern and new description typed so far.
    pub rename: DescriptionRename,
    /// Focused field.
    pub focus: RenameField,
}

impl RenameDialog {
    /// Handles a key: typing edits the focused field, Tab/↑↓ switch fields,
    /// Enter moves from the pattern to the description and then submits,
    /// Ctrl+S submits, Esc cancels.
    pub fn handle_key(&mut self, key: &KeyEvent) -> RenameKey {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
            return RenameKey::Submit;
        }
        match key.code {
            KeyCode::Esc => return RenameKey::Cancel,
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                self.focus = match self.focus {
                    RenameField::Pattern => RenameField::Description,
                    RenameField::Description => RenameField::Pattern,
                };
                return RenameKey::Handled;
            }
            KeyCode::Enter if self.focus == RenameField::Pattern => {
                self.focus = RenameField::Description;
                return RenameKey::Handled;
            }
            KeyCode::Enter => return RenameKey::Submit,
            _ => {}
        }
        let text = match self.focus {
            RenameField::Pattern => &mut self.rename.pattern,
            RenameField::Description => &mut self.rename.description,
        };
        if edit_text(text, key) {
            RenameKey::Handled
        } else {
            RenameKey::Ignored
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, ctrl, key};

    #[test]
    fn typing_fills_the_pattern() {
        let mut dialog = RenameDialog::default();
        dialog.handle_key(&ch('a'));
        assert_eq!(dialog.rename.pattern, "a");
    }

    #[test]
    fn enter_on_the_pattern_moves_to_the_description() {
        let mut dialog = RenameDialog::default();
        dialog.handle_key(&key(KeyCode::Enter));
        assert_eq!(dialog.focus, RenameField::Description);
    }

    #[test]
    fn enter_on_the_description_submits() {
        let mut dialog = RenameDialog {
            focus: RenameField::Description,
            ..RenameDialog::default()
        };
        assert_eq!(dialog.handle_key(&key(KeyCode::Enter)), RenameKey::Submit);
    }

    #[test]
    fn ctrl_s_submits() {
        assert_eq!(
            RenameDialog::default().handle_key(&ctrl('s')),
            RenameKey::Submit
        );
    }

    #[test]
    fn esc_cancels() {
        assert_eq!(
            RenameDialog::default().handle_key(&key(KeyCode::Esc)),
            RenameKey::Cancel
        );
    }
}
