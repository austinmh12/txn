//! Categories page: list, add, rename and delete categories; put them in
//! groups and rename, delete or budget the groups.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::budgets::can_budget;
use txn_core::groups::{CategoryRow, GroupForm, category_rows};
use txn_core::{Category, CategoryGroup, Snapshot, messages};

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
    /// Open Group prompt of a category (`g`): the group's name.
    pub group: Option<NamePrompt<Category>>,
    /// Open rename prompt of a group (`r` on a group row).
    pub group_rename: Option<NamePrompt<CategoryGroup>>,
}

impl CategoriesPage {
    /// The rows the filter lets through: groups with their categories
    /// under them and the ungrouped categories, alphabetical.
    pub fn rows<'a>(&self, data: &'a Snapshot) -> Vec<CategoryRow<'a>> {
        category_rows(&data.categories, &data.category_groups, &self.filter.text)
    }

    /// Keys of the Group prompt: Enter saves (blank = no group).
    fn group_key(&mut self, key: &KeyEvent) -> Option<Reaction> {
        let prompt = self.group.as_mut()?;
        Some(match prompt.handle_key(key) {
            PromptKey::Edited => Reaction::Handled,
            PromptKey::Ignored => Reaction::Ignored,
            PromptKey::Cancel => {
                self.group = None;
                Reaction::Handled
            }
            PromptKey::Submit => match &prompt.target {
                Some(category) => Reaction::Run(Command::SetCategoryGroup {
                    category: category.clone(),
                    change: GroupForm {
                        category: category.id,
                        name: prompt.text.clone(),
                    }
                    .to_change(),
                }),
                None => Reaction::Handled,
            },
        })
    }

    /// Keys of the group rename prompt.
    fn group_rename_key(&mut self, key: &KeyEvent) -> Option<Reaction> {
        let prompt = self.group_rename.as_mut()?;
        Some(match prompt.handle_key(key) {
            PromptKey::Edited => Reaction::Handled,
            PromptKey::Ignored => Reaction::Ignored,
            PromptKey::Cancel => {
                self.group_rename = None;
                Reaction::Handled
            }
            PromptKey::Submit => match (prompt.name(), &prompt.target) {
                (Ok(name), Some(group)) => {
                    Reaction::Run(Command::RenameGroup(group.clone(), name.to_owned()))
                }
                (Err(message), _) => Reaction::Error(message),
                (Ok(_), None) => Reaction::Handled,
            },
        })
    }

    /// Keys on a group row: `r`/Enter rename, `b` budget, `d`/Delete delete.
    fn group_row_key(
        &mut self,
        key: &KeyEvent,
        group: &CategoryGroup,
        data: &Snapshot,
        today: NaiveDate,
    ) -> Reaction {
        match key.code {
            KeyCode::Char('n' | 'a') => self.prompt = Some(NamePrompt::add()),
            KeyCode::Char('r' | 'e') | KeyCode::Enter => {
                self.group_rename = Some(NamePrompt::rename(group.clone(), &group.name));
            }
            KeyCode::Char('b') => {
                self.budget = Some(BudgetDialog::for_group(group.clone(), data, today));
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                let has_budget = data.group_budgets.iter().any(|b| b.group == group.id);
                return Reaction::Confirm(Confirm {
                    message: messages::confirm_delete_group(group, has_budget),
                    command: Command::DeleteGroup(group.clone()),
                });
            }
            _ => return Reaction::Ignored,
        }
        Reaction::Handled
    }

    /// Handles a key: arrows move, `/` filters, `n` adds, `r`/Enter renames,
    /// `d`/Delete deletes, `b` opens the Budget dialog ("Start" has none),
    /// `g` the Group prompt. "Other" cannot be renamed or deleted. On a
    /// group row `r`/Enter, `d` and `b` act on the group.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(dialog) = &mut self.budget {
            let reaction = dialog.handle_key(key, data);
            if reaction == Reaction::Cancel {
                self.budget = None;
                return Reaction::Handled;
            }
            return reaction;
        }
        if let Some(reaction) = self.group_key(key) {
            return reaction;
        }
        if let Some(reaction) = self.group_rename_key(key) {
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
        let selected = match rows.get(self.selected).copied() {
            Some(CategoryRow::Group(group)) => {
                return self.group_row_key(key, group, data, today);
            }
            Some(CategoryRow::Category { category, .. }) => Some(category),
            None => None,
        };
        match key.code {
            KeyCode::Char('g') => {
                if let Some(category) = selected {
                    let form = GroupForm::new(category.id, &data.category_groups);
                    self.group = Some(NamePrompt::rename(category.clone(), &form.name));
                }
            }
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

    /// Closes the prompt or dialog whose `command` succeeded. A budget
    /// removal keeps the dialog open to show the shorter history.
    pub fn saved(&mut self, command: &Command) {
        match command {
            Command::CreateCategory(_) | Command::RenameCategory(..) => self.prompt = None,
            Command::SetBudget { change, .. } | Command::SetGroupBudget { change, .. }
                if change.amount.is_some() =>
            {
                self.budget = None;
            }
            Command::SetCategoryGroup { .. } => self.group = None,
            Command::RenameGroup(..) => self.group_rename = None,
            _ => {}
        }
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
    use crate::pages::budget::Budgeted;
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
            page.rows(&data()).iter().map(CategoryRow::label).collect()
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

    mod groups {
        use super::*;
        use crate::test_support::with_food_group;

        #[test]
        fn rows_list_the_group_over_its_category() {
            let page = CategoriesPage::default();
            let labels: Vec<String> = page
                .rows(&with_food_group())
                .iter()
                .map(CategoryRow::label)
                .collect();
            assert_eq!(
                labels,
                [
                    "Food (1 category)",
                    "\u{a0}\u{a0}\u{a0}Groceries",
                    "Other",
                    "Subscription"
                ]
            );
        }

        #[test]
        fn g_then_enter_moves_the_category_into_the_typed_group() {
            let mut page = CategoriesPage::default();
            page.handle_key(&ch('g'), &data(), today());
            for c in "Food".chars() {
                page.handle_key(&ch(c), &data(), today());
            }
            assert_eq!(
                page.handle_key(&key(KeyCode::Enter), &data(), today()),
                Reaction::Run(Command::SetCategoryGroup {
                    category: category(2, "Groceries"),
                    change: txn_core::api::CategoryGroupChange {
                        group: Some("Food".into())
                    },
                })
            );
        }

        #[test]
        fn g_prefills_the_current_group() {
            let mut page = CategoriesPage {
                selected: 1,
                ..CategoriesPage::default()
            };
            page.handle_key(&ch('g'), &with_food_group(), today());
            assert_eq!(page.group.map(|p| p.text), Some("Food".into()));
        }

        #[test]
        fn d_on_a_group_row_asks_before_deleting_it() {
            let mut page = CategoriesPage::default();
            let reaction = page.handle_key(&ch('d'), &with_food_group(), today());
            assert!(matches!(
                reaction,
                Reaction::Confirm(Confirm {
                    command: Command::DeleteGroup(_),
                    ..
                })
            ));
        }

        #[test]
        fn b_on_a_group_row_opens_its_budget() {
            let mut page = CategoriesPage::default();
            page.handle_key(&ch('b'), &with_food_group(), today());
            assert_eq!(
                page.budget.map(|d| d.title()),
                Some("Budget for group \"Food\"".into())
            );
        }

        #[test]
        fn r_on_a_group_row_renames_it() {
            let data = with_food_group();
            let mut page = CategoriesPage::default();
            page.handle_key(&ch('r'), &data, today());
            page.handle_key(&ch('s'), &data, today());
            assert!(matches!(
                page.handle_key(&key(KeyCode::Enter), &data, today()),
                Reaction::Run(Command::RenameGroup(_, name)) if name == "Foods"
            ));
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
            page.budget.map(|d| d.budgeted),
            Some(Budgeted::Category(category(2, "Groceries")))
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
