//! The Accounts page's Low balance dialog: one "Warn below" box over
//! [`LowBalanceForm`].

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::Account;
use txn_core::lookahead::LowBalanceForm;

use crate::command::Command;
use crate::reaction::Reaction;
use crate::text::edit_text;

/// State of the Low balance dialog of one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowBalanceDialog {
    /// The account whose limit is being set.
    pub account: Account,
    /// The limit as typed.
    pub form: LowBalanceForm,
}

impl LowBalanceDialog {
    /// Opens the dialog prefilled with the account's current limit.
    pub fn new(account: Account, limits: &[txn_core::LowBalanceLimit]) -> Self {
        let form = LowBalanceForm::new(account.id, limits);
        Self { account, form }
    }

    /// Handles a key: typing edits the amount, Enter or Ctrl+S saves (an
    /// unreadable amount is an error status), Esc closes
    /// ([`Reaction::Cancel`]). Every key is swallowed.
    pub fn handle_key(&mut self, key: &KeyEvent) -> Reaction {
        let save = key.code == KeyCode::Enter
            || (key.code == KeyCode::Char('s') && key.modifiers.contains(KeyModifiers::CONTROL));
        if key.code == KeyCode::Esc {
            return Reaction::Cancel;
        }
        if save {
            return match self.form.to_change() {
                Ok(change) => Reaction::Run(Command::SetLowBalanceLimit {
                    account: self.account.clone(),
                    change,
                }),
                Err(error) => Reaction::Error(error.to_string()),
            };
        }
        edit_text(&mut self.form.limit, key);
        Reaction::Handled
    }
}

#[cfg(test)]
mod tests {
    use txn_core::api::LowBalanceChange;
    use txn_core::messages::LOW_BALANCE_BAD_AMOUNT;
    use txn_core::{LowBalanceLimit, Money};

    use super::*;
    use crate::test_support::{account, ch, ctrl, key};

    fn dialog() -> LowBalanceDialog {
        LowBalanceDialog::new(account(1, "Empower Checking", true), &[])
    }

    fn typed(text: &str) -> LowBalanceDialog {
        let mut dialog = dialog();
        for c in text.chars() {
            dialog.handle_key(&ch(c));
        }
        dialog
    }

    #[test]
    fn prefills_the_current_limit() {
        let limits = [LowBalanceLimit {
            account: txn_core::AccountId(1),
            limit: Money::from_cents(10_000),
        }];
        let dialog = LowBalanceDialog::new(account(1, "Empower Checking", true), &limits);
        assert_eq!(dialog.form.limit, "100.00");
    }

    #[test]
    fn typing_edits_the_amount() {
        assert_eq!(typed("25").form.limit, "25");
    }

    #[test]
    fn enter_saves_the_limit() {
        let reaction = typed("25").handle_key(&key(KeyCode::Enter));
        assert_eq!(
            reaction,
            Reaction::Run(Command::SetLowBalanceLimit {
                account: account(1, "Empower Checking", true),
                change: LowBalanceChange {
                    limit: Some(Money::from_cents(2_500)),
                },
            })
        );
    }

    #[test]
    fn ctrl_s_saves_blank_as_no_limit() {
        let reaction = dialog().handle_key(&ctrl('s'));
        assert_eq!(
            reaction,
            Reaction::Run(Command::SetLowBalanceLimit {
                account: account(1, "Empower Checking", true),
                change: LowBalanceChange { limit: None },
            })
        );
    }

    #[test]
    fn bad_amount_is_an_error() {
        let reaction = typed("abc").handle_key(&key(KeyCode::Enter));
        assert_eq!(reaction, Reaction::Error(LOW_BALANCE_BAD_AMOUNT.to_owned()));
    }

    #[test]
    fn esc_cancels() {
        assert_eq!(dialog().handle_key(&key(KeyCode::Esc)), Reaction::Cancel);
    }
}
