//! Categories page: list, add, rename and delete categories.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::{Category, Snapshot, StoreError, messages};

use crate::command::Command;
use crate::pages::move_selection;
use crate::prompt::{NamePrompt, PromptKey};
use crate::reaction::{Confirm, Reaction};
use crate::text::is_plain;

/// State of the Categories page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CategoriesPage {
    /// Highlighted row.
    pub selected: usize,
    /// Open add/rename prompt.
    pub prompt: Option<NamePrompt<Category>>,
}

impl CategoriesPage {
    /// Handles a key: arrows move, `n` adds, `r`/Enter renames, `d`/Delete
    /// deletes. "Other" cannot be renamed or deleted.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        if let Some(prompt) = &mut self.prompt {
            return match prompt.handle_key(key) {
                PromptKey::Edited => Reaction::Handled,
                PromptKey::Ignored => Reaction::Ignored,
                PromptKey::Cancel => {
                    self.prompt = None;
                    Reaction::Handled
                }
                PromptKey::Submit => match prompt.name() {
                    Ok(name) => Reaction::Run(match &prompt.target {
                        Some(old) => Command::RenameCategory(old.clone(), name.to_owned()),
                        None => Command::CreateCategory(name.to_owned()),
                    }),
                    Err(message) => Reaction::Error(message),
                },
            };
        }
        if move_selection(&mut self.selected, data.categories.len(), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        let selected = data.categories.get(self.selected);
        match key.code {
            KeyCode::Char('n' | 'a') => self.prompt = Some(NamePrompt::add()),
            KeyCode::Char('r' | 'e') | KeyCode::Enter => match selected {
                Some(category) if category.is_protected => {
                    return Reaction::Error(protected_message());
                }
                Some(category) => {
                    self.prompt = Some(NamePrompt::rename(category.clone(), &category.name));
                }
                None => {}
            },
            KeyCode::Char('d') | KeyCode::Delete => match selected {
                Some(category) if category.is_protected => {
                    return Reaction::Error(protected_message());
                }
                Some(category) => {
                    let usage = data.category_usage(category.id);
                    return Reaction::Confirm(Confirm {
                        message: messages::confirm_delete_category(category, usage),
                        command: Command::DeleteCategory(category.clone()),
                    });
                }
                None => {}
            },
            _ => return Reaction::Ignored,
        }
        Reaction::Handled
    }

    /// Keeps the selection inside a list of `len` rows.
    pub fn clamp(&mut self, len: usize) {
        self.selected = self.selected.min(len.saturating_sub(1));
    }
}

/// Status text explaining that "Other" is locked (same as the store's error).
fn protected_message() -> String {
    StoreError::ProtectedCategory.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{category, ch, data, key};

    /// Page with "Other" (row 1) selected.
    fn on_other() -> CategoriesPage {
        CategoriesPage {
            selected: 1,
            prompt: None,
        }
    }

    #[test]
    fn n_opens_empty_prompt() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data());
        assert_eq!(page.prompt, Some(NamePrompt::add()));
    }

    #[test]
    fn enter_in_add_prompt_creates_category() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data());
        page.handle_key(&ch('G'), &data());
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter), &data()),
            Reaction::Run(Command::CreateCategory("G".into()))
        );
    }

    #[test]
    fn enter_in_blank_prompt_reports_error() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data());
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter), &data()),
            Reaction::Error("Name is required".into())
        );
    }

    #[test]
    fn r_opens_prompt_with_current_name() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('r'), &data());
        assert_eq!(
            page.prompt,
            Some(NamePrompt::rename(category(2, "Groceries"), "Groceries"))
        );
    }

    #[test]
    fn enter_in_rename_prompt_renames_category() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('r'), &data());
        page.handle_key(&ch('!'), &data());
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter), &data()),
            Reaction::Run(Command::RenameCategory(
                category(2, "Groceries"),
                "Groceries!".into()
            ))
        );
    }

    #[test]
    fn esc_closes_prompt() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data());
        page.handle_key(&key(KeyCode::Esc), &data());
        assert_eq!(page.prompt, None);
    }

    #[test]
    fn q_in_prompt_is_typed() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data());
        assert_eq!(page.handle_key(&ch('q'), &data()), Reaction::Handled);
    }

    #[test]
    fn q_in_list_is_ignored() {
        let mut page = CategoriesPage::default();
        assert_eq!(page.handle_key(&ch('q'), &data()), Reaction::Ignored);
    }

    #[test]
    fn down_selects_next_category() {
        let mut page = CategoriesPage::default();
        page.handle_key(&key(KeyCode::Down), &data());
        assert_eq!(page.selected, 1);
    }

    #[test]
    fn rename_other_is_refused() {
        let mut page = on_other();
        assert_eq!(
            page.handle_key(&ch('r'), &data()),
            Reaction::Error(protected_message())
        );
    }

    #[test]
    fn delete_other_is_refused() {
        let mut page = on_other();
        assert_eq!(
            page.handle_key(&ch('d'), &data()),
            Reaction::Error(protected_message())
        );
    }

    #[test]
    fn d_asks_to_confirm_moving_to_other() {
        let mut page = CategoriesPage::default();
        assert_eq!(
            page.handle_key(&ch('d'), &data()),
            Reaction::Confirm(Confirm {
                message: "Delete category \"Groceries\"? 3 transactions will move to \"Other\"."
                    .into(),
                command: Command::DeleteCategory(category(2, "Groceries")),
            })
        );
    }
}
