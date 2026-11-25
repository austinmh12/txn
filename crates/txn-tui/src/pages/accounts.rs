//! Accounts page: per-day balance grid, tracked toggle and rename.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::{Account, BalanceSheet, Snapshot};

use crate::command::Command;
use crate::pages::move_selection;
use crate::prompt::{NamePrompt, PromptKey};
use crate::reaction::Reaction;
use crate::text::is_plain;

/// State of the Accounts page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountsPage {
    /// Whether untracked accounts (payees) get a column.
    pub show_untracked: bool,
    /// Highlighted day (row of [`AccountsPage::sheet`]).
    pub row: usize,
    /// Highlighted account (column of [`AccountsPage::sheet`]).
    pub column: usize,
    /// Open rename prompt.
    pub prompt: Option<NamePrompt<Account>>,
    /// The grid, rebuilt whenever data or the untracked toggle changes.
    pub sheet: BalanceSheet,
}

impl Default for AccountsPage {
    fn default() -> Self {
        Self {
            show_untracked: false,
            row: 0,
            column: 0,
            prompt: None,
            sheet: BalanceSheet {
                accounts: Vec::new(),
                rows: Vec::new(),
            },
        }
    }
}

impl AccountsPage {
    /// Recomputes the grid through `today` and keeps the cursor in range.
    pub fn rebuild(&mut self, data: &Snapshot, today: NaiveDate) {
        self.sheet = BalanceSheet::build(
            &data.accounts,
            &data.transactions,
            today,
            self.show_untracked,
        );
        self.column = self.column.min(self.sheet.accounts.len().saturating_sub(1));
        self.row = self.row.min(self.sheet.rows.len().saturating_sub(1));
    }

    /// The account of the highlighted column.
    pub fn selected_account(&self) -> Option<&Account> {
        self.sheet.accounts.get(self.column)
    }

    /// Handles a key: arrows move, `u` toggles untracked columns, `t` toggles
    /// whether the highlighted account is tracked, `r` renames it.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(prompt) = &mut self.prompt {
            return match prompt.handle_key(key) {
                PromptKey::Edited => Reaction::Handled,
                PromptKey::Ignored => Reaction::Ignored,
                PromptKey::Cancel => {
                    self.prompt = None;
                    Reaction::Handled
                }
                PromptKey::Submit => match (&prompt.target, prompt.name()) {
                    (Some(old), Ok(name)) => {
                        Reaction::Run(Command::RenameAccount(old.clone(), name.to_owned()))
                    }
                    (_, Err(message)) => Reaction::Error(message),
                    (None, Ok(_)) => Reaction::Handled,
                },
            };
        }
        if move_selection(&mut self.row, self.sheet.rows.len(), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        let last_column = self.sheet.accounts.len().saturating_sub(1);
        match key.code {
            KeyCode::Left => self.column = self.column.saturating_sub(1),
            KeyCode::Right => self.column = (self.column + 1).min(last_column),
            KeyCode::Char('u') => {
                self.show_untracked = !self.show_untracked;
                self.rebuild(data, today);
            }
            KeyCode::Char('t') => {
                if let Some(account) = self.selected_account() {
                    return Reaction::Run(Command::SetAccountTracked(account.id, !account.tracked));
                }
            }
            KeyCode::Char('r') | KeyCode::Enter => {
                if let Some(account) = self.selected_account() {
                    self.prompt = Some(NamePrompt::rename(account.clone(), &account.name));
                }
            }
            _ => return Reaction::Ignored,
        }
        Reaction::Handled
    }
}

#[cfg(test)]
mod tests {
    use txn_core::AccountId;

    use super::*;
    use crate::test_support::{account, ch, data, key, today};

    fn page() -> AccountsPage {
        let mut page = AccountsPage::default();
        page.rebuild(&data(), today());
        page
    }

    fn press(page: &mut AccountsPage, key_event: &KeyEvent) -> Reaction {
        page.handle_key(key_event, &data(), today())
    }

    #[test]
    fn hides_untracked_accounts_by_default() {
        assert_eq!(page().sheet.accounts.len(), 2);
    }

    #[test]
    fn u_shows_untracked_accounts() {
        let mut page = page();
        press(&mut page, &ch('u'));
        assert_eq!(page.sheet.accounts.len(), 3);
    }

    #[test]
    fn u_twice_hides_them_again() {
        let mut page = page();
        press(&mut page, &ch('u'));
        press(&mut page, &ch('u'));
        assert_eq!(page.sheet.accounts.len(), 2);
    }

    #[test]
    fn right_selects_next_account() {
        let mut page = page();
        press(&mut page, &key(KeyCode::Right));
        assert_eq!(
            page.selected_account().map(|a| a.name.as_str()),
            Some("Empower Checking")
        );
    }

    #[test]
    fn right_stops_at_last_account() {
        let mut page = page();
        for _ in 0..5 {
            press(&mut page, &key(KeyCode::Right));
        }
        assert_eq!(page.column, 1);
    }

    #[test]
    fn down_selects_older_day() {
        let mut page = page();
        press(&mut page, &key(KeyCode::Down));
        assert_eq!(page.row, 1);
    }

    #[test]
    fn hiding_untracked_keeps_column_in_range() {
        let mut page = page();
        press(&mut page, &ch('u'));
        page.column = 2;
        press(&mut page, &ch('u'));
        assert_eq!(page.column, 1);
    }

    #[test]
    fn t_marks_tracked_account_untracked() {
        let mut page = page();
        assert_eq!(
            press(&mut page, &ch('t')),
            Reaction::Run(Command::SetAccountTracked(AccountId(2), false))
        );
    }

    #[test]
    fn t_marks_untracked_account_tracked() {
        let mut page = page();
        press(&mut page, &ch('u'));
        page.column = 2;
        assert_eq!(
            press(&mut page, &ch('t')),
            Reaction::Run(Command::SetAccountTracked(AccountId(3), true))
        );
    }

    #[test]
    fn r_opens_rename_prompt() {
        let mut page = page();
        press(&mut page, &ch('r'));
        assert_eq!(
            page.prompt,
            Some(NamePrompt::rename(
                account(2, "Ally Savings", true),
                "Ally Savings"
            ))
        );
    }

    #[test]
    fn enter_in_prompt_renames_account() {
        let mut page = page();
        press(&mut page, &ch('r'));
        press(&mut page, &ch('!'));
        assert_eq!(
            press(&mut page, &key(KeyCode::Enter)),
            Reaction::Run(Command::RenameAccount(
                account(2, "Ally Savings", true),
                "Ally Savings!".into()
            ))
        );
    }

    #[test]
    fn esc_closes_prompt() {
        let mut page = page();
        press(&mut page, &ch('r'));
        press(&mut page, &key(KeyCode::Esc));
        assert_eq!(page.prompt, None);
    }

    #[test]
    fn q_is_ignored() {
        let mut page = page();
        assert_eq!(press(&mut page, &ch('q')), Reaction::Ignored);
    }
}
