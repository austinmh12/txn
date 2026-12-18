//! Accounts page: per-day balance grid, tracked toggle and rename.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::accounts::{AccountRename, MergePreview, TrackAll, confirm_merge, merge_target};
use txn_core::messages::capitalise;
use txn_core::{Account, BalanceSheet, Snapshot, filter_by_name};

use crate::command::Command;
use crate::pages::low_balance::LowBalanceDialog;
use crate::pages::reconcile::ReconcileDialog;
use crate::pages::rename::{RenameDialog, RenameKey};
use crate::pages::{ListFilter, move_selection};
use crate::prompt::{NamePrompt, PromptKey};
use crate::reaction::{Confirm, Reaction};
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
    /// The grid, rebuilt whenever data, the filter or the untracked toggle
    /// changes.
    pub sheet: BalanceSheet,
    /// Account name filter (`/`).
    pub filter: ListFilter,
    /// Open rename-by-pattern dialog (`R`).
    pub rename: Option<RenameDialog>,
    /// Open Reconcile dialog (`c`).
    pub reconcile: Option<ReconcileDialog>,
    /// Open Low balance dialog (`l`).
    pub low_balance: Option<LowBalanceDialog>,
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
            filter: ListFilter::default(),
            rename: None,
            reconcile: None,
            low_balance: None,
        }
    }
}

impl AccountsPage {
    /// Recomputes the grid through `today` and keeps the cursor in range.
    pub fn rebuild(&mut self, data: &Snapshot, today: NaiveDate) {
        let accounts: Vec<Account> = self.accounts(data).into_iter().cloned().collect();
        self.sheet = BalanceSheet::build(&accounts, &data.transactions, today, self.show_untracked);
        self.column = self.column.min(self.sheet.accounts.len().saturating_sub(1));
        self.row = self.row.min(self.sheet.rows.len().saturating_sub(1));
    }

    /// Keeps an open Reconcile dialog in step with synced `data`.
    pub fn refresh_reconcile(&mut self, data: &Snapshot) {
        if let Some(dialog) = &mut self.reconcile {
            dialog.refresh(data);
        }
    }

    /// Every account the filter lets through, tracked or not.
    pub fn accounts<'a>(&self, data: &'a Snapshot) -> Vec<&'a Account> {
        filter_by_name(&data.accounts, &self.filter.text)
    }

    /// What `T` (Track all / Untrack all) does to the filtered accounts.
    pub fn track_all(&self, data: &Snapshot) -> Option<TrackAll> {
        TrackAll::for_accounts(&self.accounts(data))
    }

    /// The rename dialog's pattern and new name as an account rename.
    pub fn account_rename(&self) -> Option<AccountRename> {
        self.rename.as_ref().map(|dialog| AccountRename {
            pattern: dialog.rename.pattern.clone(),
            name: dialog.rename.description.clone(),
        })
    }

    /// Asks to confirm renaming the matching accounts, or says why it can't.
    fn confirm_rename(&self, data: &Snapshot) -> Reaction {
        let Some(rename) = self.account_rename() else {
            return Reaction::Handled;
        };
        let checked = rename.plan(&data.accounts).and_then(|body| {
            rename
                .preview(&data.accounts, &data.transactions, &data.repeats)
                .map(|preview| (body, preview))
        });
        match checked {
            Ok((body, preview)) => Reaction::Confirm(Confirm {
                message: rename.confirm(&preview),
                command: Command::RenameAccounts(body),
            }),
            Err(error) => Reaction::Error(capitalise(&error.to_string())),
        }
    }

    /// Hands the key to an open Low balance or Reconcile dialog (closing
    /// it on [`Reaction::Cancel`]); `None` when neither is open.
    fn handle_dialog_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Option<Reaction> {
        let (reaction, close) = if let Some(dialog) = &mut self.low_balance {
            let reaction = dialog.handle_key(key);
            let close = reaction == Reaction::Cancel;
            if close {
                self.low_balance = None;
            }
            (reaction, close)
        } else if let Some(dialog) = &mut self.reconcile {
            let reaction = dialog.handle_key(key, data);
            let close = reaction == Reaction::Cancel;
            if close {
                self.reconcile = None;
            }
            (reaction, close)
        } else {
            return None;
        };
        Some(if close { Reaction::Handled } else { reaction })
    }

    /// The account of the highlighted column.
    pub fn selected_account(&self) -> Option<&Account> {
        self.sheet.accounts.get(self.column)
    }

    /// Handles a key: arrows move, `/` filters accounts by name, `u` toggles
    /// untracked columns, `t` toggles whether the highlighted account is
    /// tracked, `T` tracks (or untracks) every filtered account, `r` renames
    /// the highlighted account; renaming to another account's name asks to
    /// merge into it, `c` opens the Reconcile dialog, `l` the Low balance
    /// dialog of the highlighted account.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(reaction) = self.handle_dialog_key(key, data) {
            return reaction;
        }
        if let Some(dialog) = &mut self.rename {
            return match dialog.handle_key(key) {
                RenameKey::Handled => Reaction::Handled,
                RenameKey::Ignored => Reaction::Ignored,
                RenameKey::Cancel => {
                    self.rename = None;
                    Reaction::Handled
                }
                RenameKey::Submit => self.confirm_rename(data),
            };
        }
        if let Some(prompt) = &mut self.prompt {
            return match prompt.handle_key(key) {
                PromptKey::Edited => Reaction::Handled,
                PromptKey::Ignored => Reaction::Ignored,
                PromptKey::Cancel => {
                    self.prompt = None;
                    Reaction::Handled
                }
                PromptKey::Submit => match (&prompt.target, prompt.name()) {
                    (Some(old), Ok(name)) => match merge_target(&data.accounts, old.id, name) {
                        Some(into) => Reaction::Confirm(Confirm {
                            message: confirm_merge(
                                old,
                                into,
                                MergePreview::new(
                                    &data.transactions,
                                    &data.repeats,
                                    old.id,
                                    into.id,
                                ),
                            ),
                            command: Command::MergeAccounts(old.clone(), into.clone()),
                        }),
                        None => Reaction::Run(Command::RenameAccount(old.clone(), name.to_owned())),
                    },
                    (_, Err(message)) => Reaction::Error(message),
                    (None, Ok(_)) => Reaction::Handled,
                },
            };
        }
        if self.filter.handle_key(key) {
            self.rebuild(data, today);
            return Reaction::Handled;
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
            KeyCode::Char('R') => self.rename = Some(RenameDialog::default()),
            KeyCode::Char('c') => self.reconcile = Some(ReconcileDialog::new(today)),
            KeyCode::Char('l') => {
                if let Some(account) = self.selected_account() {
                    self.low_balance = Some(LowBalanceDialog::new(
                        account.clone(),
                        &data.low_balance_limits,
                    ));
                }
            }
            KeyCode::Char('T') => {
                if let Some(change) = self.track_all(data) {
                    return Reaction::Run(Command::SetAccountsTracked(change));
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
    use crate::test_support::{account, ch, ctrl, data, key, today};

    fn page() -> AccountsPage {
        let mut page = AccountsPage::default();
        page.rebuild(&data(), today());
        page
    }

    fn press(page: &mut AccountsPage, key_event: &KeyEvent) -> Reaction {
        page.handle_key(key_event, &data(), today())
    }

    #[test]
    fn l_opens_the_low_balance_dialog_for_the_selected_account() {
        let mut page = page();
        press(&mut page, &key(KeyCode::Right));
        press(&mut page, &ch('l'));
        assert_eq!(
            page.low_balance.map(|d| d.account.name),
            Some("Empower Checking".to_owned())
        );
    }

    #[test]
    fn keys_in_the_low_balance_dialog_are_typed_not_shortcuts() {
        let mut page = page();
        press(&mut page, &ch('l'));
        press(&mut page, &ch('t'));
        assert_eq!(page.low_balance.map(|d| d.form.limit), Some("t".to_owned()));
    }

    #[test]
    fn esc_closes_the_low_balance_dialog() {
        let mut page = page();
        press(&mut page, &ch('l'));
        press(&mut page, &key(KeyCode::Esc));
        assert_eq!(page.low_balance, None);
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

    mod rename_by_pattern {
        use txn_core::accounts::RenameAccounts;

        use super::*;

        fn typed(pattern: &str, name: &str) -> (AccountsPage, Reaction) {
            let mut page = page();
            press(&mut page, &ch('R'));
            for c in pattern.chars() {
                press(&mut page, &ch(c));
            }
            press(&mut page, &key(KeyCode::Enter));
            for c in name.chars() {
                press(&mut page, &ch(c));
            }
            let reaction = press(&mut page, &key(KeyCode::Enter));
            (page, reaction)
        }

        #[test]
        fn shift_r_opens_the_dialog() {
            let mut page = page();
            press(&mut page, &ch('R'));
            assert!(page.rename.is_some());
        }

        #[test]
        fn submit_asks_to_merge_matches() {
            let (_, reaction) = typed(".*(savings|checking)", "Bank");
            let Reaction::Confirm(confirm) = reaction else {
                panic!("no confirmation: {reaction:?}");
            };
            assert_eq!(
                confirm.command,
                Command::RenameAccounts(RenameAccounts {
                    ids: vec![AccountId(2), AccountId(1)],
                    name: "Bank".into()
                })
            );
        }

        #[test]
        fn no_match_is_an_error() {
            let (page, reaction) = typed("zzz", "x");
            assert_eq!(
                (reaction, page.rename.is_some()),
                (
                    Reaction::Error("No account name matches the pattern".into()),
                    true
                )
            );
        }

        #[test]
        fn q_in_the_dialog_is_typed() {
            let mut page = page();
            press(&mut page, &ch('R'));
            press(&mut page, &ch('q'));
            assert_eq!(page.rename.map(|d| d.rename.pattern), Some("q".into()));
        }
    }

    mod filter_and_tools {
        use super::*;

        fn filtered(text: &str) -> AccountsPage {
            let mut page = page();
            press(&mut page, &ch('/'));
            for c in text.chars() {
                press(&mut page, &ch(c));
            }
            page
        }

        #[test]
        fn filter_limits_the_grid_columns() {
            let names: Vec<String> = filtered("ally")
                .sheet
                .accounts
                .into_iter()
                .map(|a| a.name)
                .collect();
            assert_eq!(names, ["Ally Savings"]);
        }

        #[test]
        fn shift_t_untracks_filtered_accounts_when_all_are_tracked() {
            let mut page = filtered("ally");
            press(&mut page, &key(KeyCode::Esc));
            assert_eq!(
                press(&mut page, &ch('T')),
                Reaction::Run(Command::SetAccountsTracked(TrackAll {
                    ids: vec![AccountId(2)],
                    tracked: false
                }))
            );
        }

        #[test]
        fn shift_t_tracks_the_untracked_ones() {
            let mut page = page();
            assert_eq!(
                press(&mut page, &ch('T')),
                Reaction::Run(Command::SetAccountsTracked(TrackAll {
                    ids: vec![AccountId(3)],
                    tracked: true
                }))
            );
        }

        #[test]
        fn renaming_to_an_existing_name_asks_to_merge() {
            let mut page = page();
            press(&mut page, &ch('r'));
            press(&mut page, &ctrl('u'));
            for c in "empower checking".chars() {
                press(&mut page, &ch(c));
            }
            let Reaction::Confirm(confirm) = press(&mut page, &key(KeyCode::Enter)) else {
                panic!("no merge confirmation");
            };
            assert_eq!(
                confirm.command,
                Command::MergeAccounts(
                    account(2, "Ally Savings", true),
                    account(1, "Empower Checking", true)
                )
            );
        }

        #[test]
        fn merge_confirmation_counts_what_moves() {
            let mut page = page();
            press(&mut page, &ch('r'));
            press(&mut page, &ctrl('u'));
            for c in "Nat Grid".chars() {
                press(&mut page, &ch(c));
            }
            let Reaction::Confirm(confirm) = press(&mut page, &key(KeyCode::Enter)) else {
                panic!("no merge confirmation");
            };
            assert_eq!(
                confirm.message,
                "\"Nat Grid\" is already an account. Merge \"Ally Savings\" into it? \
                 1 transaction will move to \"Nat Grid\" and \"Ally Savings\" will be deleted."
            );
        }
    }

    mod reconcile {
        use super::*;

        #[test]
        fn c_opens_the_dialog() {
            let mut page = page();
            press(&mut page, &ch('c'));
            assert!(page.reconcile.is_some());
        }

        #[test]
        fn esc_closes_it_without_a_command() {
            let mut page = page();
            press(&mut page, &ch('c'));
            let reaction = press(&mut page, &key(KeyCode::Esc));
            assert_eq!((reaction, page.reconcile), (Reaction::Handled, None));
        }

        #[test]
        fn page_keys_do_not_leak_into_the_dialog() {
            let mut page = page();
            press(&mut page, &ch('c'));
            press(&mut page, &ch('u'));
            assert!(!page.show_untracked);
        }

        #[test]
        fn a_sync_keeps_the_open_dialog_and_its_ticks() {
            let mut page = page();
            press(&mut page, &ch('c'));
            for c in "empower checking".chars() {
                press(&mut page, &ch(c));
            }
            press(&mut page, &key(KeyCode::Tab));
            press(&mut page, &key(KeyCode::Tab));
            press(&mut page, &ch('1'));
            press(&mut page, &key(KeyCode::Enter));
            press(&mut page, &ch(' '));
            let before = page.reconcile.clone();
            page.refresh_reconcile(&data());
            assert_eq!(page.reconcile, before);
        }
    }

    #[test]
    fn q_is_ignored() {
        let mut page = page();
        assert_eq!(press(&mut page, &ch('q')), Reaction::Ignored);
    }
}
