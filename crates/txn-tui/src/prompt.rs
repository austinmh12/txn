//! A one-line "enter a name" prompt used to add or rename categories and
//! rename accounts.

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::text::edit_text;

/// What a key did to a [`NamePrompt`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKey {
    /// The text was edited.
    Edited,
    /// Enter: the user wants to save the text.
    Submit,
    /// Esc: the user closed the prompt.
    Cancel,
    /// Not a prompt key.
    Ignored,
}

/// Name being typed for a new item (`target` is `None`) or a rename.
///
/// A rename keeps the item as it was so the status message can name its
/// old name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamePrompt<T> {
    /// Item being renamed, or `None` when adding.
    pub target: Option<T>,
    /// Name typed so far.
    pub text: String,
}

impl<T> NamePrompt<T> {
    /// An empty prompt for a new item.
    pub fn add() -> Self {
        Self {
            target: None,
            text: String::new(),
        }
    }

    /// A prompt to rename `target`, pre-filled with its current name.
    pub fn rename(target: T, current: &str) -> Self {
        Self {
            target: Some(target),
            text: current.to_owned(),
        }
    }

    /// Handles a key.
    pub fn handle_key(&mut self, key: &KeyEvent) -> PromptKey {
        match key.code {
            KeyCode::Enter => PromptKey::Submit,
            KeyCode::Esc => PromptKey::Cancel,
            _ if edit_text(&mut self.text, key) => PromptKey::Edited,
            _ => PromptKey::Ignored,
        }
    }

    /// The trimmed name, or an error message when it is blank.
    ///
    /// # Errors
    ///
    /// `"Name is required"` when only whitespace was typed.
    pub fn name(&self) -> Result<&str, String> {
        let name = self.text.trim();
        if name.is_empty() {
            Err("Name is required".into())
        } else {
            Ok(name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, key};

    #[test]
    fn typing_edits_text() {
        let mut prompt = NamePrompt::<i64>::add();
        prompt.handle_key(&ch('G'));
        assert_eq!(prompt.text, "G");
    }

    #[test]
    fn enter_submits() {
        let mut prompt = NamePrompt::<i64>::add();
        assert_eq!(prompt.handle_key(&key(KeyCode::Enter)), PromptKey::Submit);
    }

    #[test]
    fn esc_cancels() {
        let mut prompt = NamePrompt::<i64>::add();
        assert_eq!(prompt.handle_key(&key(KeyCode::Esc)), PromptKey::Cancel);
    }

    #[test]
    fn rename_prefills_current_name() {
        assert_eq!(NamePrompt::rename(1, "Gas").text, "Gas");
    }

    #[test]
    fn blank_name_is_rejected() {
        let prompt = NamePrompt::<i64>::rename(1, "  ");
        assert_eq!(prompt.name(), Err("Name is required".into()));
    }

    #[test]
    fn name_is_trimmed() {
        let prompt = NamePrompt::<i64>::rename(1, " Gas ");
        assert_eq!(prompt.name(), Ok("Gas"));
    }
}
