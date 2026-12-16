//! Categories page: list, add, rename and delete categories.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::budgets::can_budget;
use txn_core::{Category, Snapshot, filter_by_name, messages};

use crate::command::Command;
use crate::pages::budget::BudgetDialog;
use crate::pages::{ListFilter, move_selection};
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
    /// Name filter (`/`).
    pub filter: ListFilter,
    /// Open Budget dialog (`b`).
    pub budget: Option<BudgetDialog>,
}

impl CategoriesPage {
    /// The categories the filter lets through, alphabetical.
    pub fn rows<'a>(&self, data: &'a Snapshot) -> Vec<&'a Category> {
        filter_by_name(&data.categories, &self.filter.text)
    }

    /// Handles a key: arrows move, `/` filters, `n` adds, `r`/Enter renames,
    /// `d`/Delete deletes, `b` opens the Budget dialog ("Start" has none).
    /// "Other" cannot be renamed or deleted.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(dialog) = &mut self.budget {
            let reaction = dialog.handle_key(key, data);
            if reaction == Reaction::Cancel {
                self.budget = None;
                return Reaction::Handled;
            }
            return reaction;
        }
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
        if self.filter.handle_key(key) {
            self.clamp(data);
            return Reaction::Handled;
        }
        let rows = self.rows(data);
        if move_selection(&mut self.selected, rows.len(), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        let selected = rows.get(self.selected).copied();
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
            KeyCode::Char('b') => match selected {
                Some(category) if !can_budget(category) => {
                    return Reaction::Error(messages::START_NO_BUDGET.to_owned());
                }
                Some(category) => {
                    self.budget = Some(BudgetDialog::new(category.clone(), data, today));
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

    /// Keeps the selection inside the filtered list.
    pub fn clamp(&mut self, data: &Snapshot) {
        let len = self.rows(data).len();
        self.selected = self.selected.min(len.saturating_sub(1));
    }
}

/// Status text explaining that "Other" and "Start" are locked.
fn protected_message() -> String {
    txn_core::messages::PROTECTED_CATEGORY.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{category, ch, data, key, today};

    /// Page with "Other" (row 1) selected.
    fn on_other() -> CategoriesPage {
        CategoriesPage {
            selected: 1,
            ..CategoriesPage::default()
        }
    }

    mod filtering {
        use super::*;

        fn filtered(text: &str) -> CategoriesPage {
            let mut page = CategoriesPage::default();
            page.handle_key(&ch('/'), &data(), today());
            for c in text.chars() {
                page.handle_key(&ch(c), &data(), today());
            }
            page
        }

        fn names(page: &CategoriesPage) -> Vec<String> {
            page.rows(&data()).iter().map(|c| c.name.clone()).collect()
        }

        #[test]
        fn typing_filters_the_list() {
            assert_eq!(names(&filtered("sub")), ["Subscription"]);
        }

        #[test]
        fn q_while_filtering_is_typed() {
            assert_eq!(filtered("q").filter.text, "q");
        }

        #[test]
        fn rename_uses_the_filtered_row() {
            let mut page = filtered("sub");
            page.handle_key(&key(KeyCode::Enter), &data(), today());
            page.handle_key(&ch('r'), &data(), today());
            assert_eq!(
                page.prompt.and_then(|p| p.target).map(|c| c.name),
                Some("Subscription".into())
            );
        }

        #[test]
        fn filtering_keeps_the_selection_in_range() {
            let mut page = CategoriesPage {
                selected: 2,
                ..CategoriesPage::default()
            };
            page.handle_key(&ch('/'), &data(), today());
            page.handle_key(&ch('s'), &data(), today());
            page.handle_key(&ch('u'), &data(), today());
            assert_eq!(page.selected, 0);
        }
    }

    #[test]
    fn n_opens_empty_prompt() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data(), today());
        assert_eq!(page.prompt, Some(NamePrompt::add()));
    }

    #[test]
    fn enter_in_add_prompt_creates_category() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data(), today());
        page.handle_key(&ch('G'), &data(), today());
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter), &data(), today()),
            Reaction::Run(Command::CreateCategory("G".into()))
        );
    }

    #[test]
    fn enter_in_blank_prompt_reports_error() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data(), today());
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter), &data(), today()),
            Reaction::Error("Name is required".into())
        );
    }

    #[test]
    fn r_opens_prompt_with_current_name() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('r'), &data(), today());
        assert_eq!(
            page.prompt,
            Some(NamePrompt::rename(category(2, "Groceries"), "Groceries"))
        );
    }

    #[test]
    fn enter_in_rename_prompt_renames_category() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('r'), &data(), today());
        page.handle_key(&ch('!'), &data(), today());
        assert_eq!(
            page.handle_key(&key(KeyCode::Enter), &data(), today()),
            Reaction::Run(Command::RenameCategory(
                category(2, "Groceries"),
                "Groceries!".into()
            ))
        );
    }

    #[test]
    fn esc_closes_prompt() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data(), today());
        page.handle_key(&key(KeyCode::Esc), &data(), today());
        assert_eq!(page.prompt, None);
    }

    #[test]
    fn q_in_prompt_is_typed() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('n'), &data(), today());
        assert_eq!(
            page.handle_key(&ch('q'), &data(), today()),
            Reaction::Handled
        );
    }

    #[test]
    fn q_in_list_is_ignored() {
        let mut page = CategoriesPage::default();
        assert_eq!(
            page.handle_key(&ch('q'), &data(), today()),
            Reaction::Ignored
        );
    }

    #[test]
    fn down_selects_next_category() {
        let mut page = CategoriesPage::default();
        page.handle_key(&key(KeyCode::Down), &data(), today());
        assert_eq!(page.selected, 1);
    }

    #[test]
    fn rename_other_is_refused() {
        let mut page = on_other();
        assert_eq!(
            page.handle_key(&ch('r'), &data(), today()),
            Reaction::Error(protected_message())
        );
    }

    #[test]
    fn delete_other_is_refused() {
        let mut page = on_other();
        assert_eq!(
            page.handle_key(&ch('d'), &data(), today()),
            Reaction::Error(protected_message())
        );
    }

    #[test]
    fn d_asks_to_confirm_moving_to_other() {
        let mut page = CategoriesPage::default();
        assert_eq!(
            page.handle_key(&ch('d'), &data(), today()),
            Reaction::Confirm(Confirm {
                message: "Delete category \"Groceries\"? 3 transactions will move to \"Other\"."
                    .into(),
                command: Command::DeleteCategory(category(2, "Groceries")),
            })
        );
    }

    #[test]
    fn b_opens_the_budget_dialog_for_the_selected_category() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('b'), &data(), today());
        assert_eq!(
            page.budget.map(|d| d.category),
            Some(category(2, "Groceries"))
        );
    }

    #[test]
    fn b_on_start_is_refused() {
        let mut snap = data();
        snap.categories = vec![category(9, txn_core::START_CATEGORY)];
        let mut page = CategoriesPage::default();
        assert_eq!(
            page.handle_key(&ch('b'), &snap, today()),
            Reaction::Error(messages::START_NO_BUDGET.into())
        );
    }

    #[test]
    fn esc_closes_the_budget_dialog() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('b'), &data(), today());
        page.handle_key(&key(KeyCode::Esc), &data(), today());
        assert_eq!(page.budget, None);
    }

    #[test]
    fn keys_in_the_budget_dialog_do_not_start_a_rename() {
        let mut page = CategoriesPage::default();
        page.handle_key(&ch('b'), &data(), today());
        page.handle_key(&ch('r'), &data(), today());
        assert_eq!(page.prompt, None);
    }
}
