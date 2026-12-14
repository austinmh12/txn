//! The Reconcile dialog of the Accounts page (`c`): step 1 asks for the
//! account and the statement, step 2 lists the account's uncleared
//! transactions to tick until the difference is zero. The state and rules
//! are `txn_core::reconcile`; this is key handling only.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::reconcile::{Reconcile, ReconcileForm};
use txn_core::{Account, Snapshot};

use crate::command::Command;
use crate::fields::handle_autocomplete_key;
use crate::pages::move_selection;
use crate::reaction::Reaction;
use crate::text::{DateInput, edit_text, is_plain};

/// An input of step 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileField {
    /// The account to reconcile (autocompletes tracked accounts).
    Account,
    /// The statement date.
    Date,
    /// The statement balance.
    Balance,
}

impl ReconcileField {
    /// The next (`forward`) or previous input, wrapping around.
    fn step(self, forward: bool) -> Self {
        const ORDER: [ReconcileField; 3] = [
            ReconcileField::Account,
            ReconcileField::Date,
            ReconcileField::Balance,
        ];
        let at = ORDER.iter().position(|f| *f == self).unwrap_or(0);
        let next = if forward {
            at + 1
        } else {
            at + ORDER.len() - 1
        };
        ORDER[next % ORDER.len()]
    }
}

/// Step 2: the rows to tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileList {
    /// The shared state: rows, ticks and the difference.
    pub reconcile: Reconcile,
    /// Highlighted row.
    pub selected: usize,
    /// Whether the Finish control has focus instead of the list.
    pub on_finish: bool,
}

/// The open dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileDialog {
    /// Step 1's text (the date is read from [`ReconcileDialog::date_input`]).
    pub form: ReconcileForm,
    /// Editable text of the statement date.
    pub date_input: DateInput,
    /// The date behind the input, stepped by Up/Down.
    date: NaiveDate,
    /// Focused input of step 1.
    pub focus: ReconcileField,
    /// Highlighted account suggestion.
    pub highlighted: usize,
    /// Step 2, once step 1 was accepted.
    pub list: Option<ReconcileList>,
}

impl ReconcileDialog {
    /// A blank step 1 dated `today`, on the account input.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            form: ReconcileForm::new(today),
            date_input: DateInput::new(today),
            date: today,
            focus: ReconcileField::Account,
            highlighted: 0,
            list: None,
        }
    }

    /// Keeps the list in step with synced data: ticks of rows still listed
    /// stay, the highlight stays in range.
    pub fn refresh(&mut self, data: &Snapshot) {
        if let Some(list) = &mut self.list {
            list.reconcile.refresh(data);
            list.selected = list
                .selected
                .min(list.reconcile.rows().len().saturating_sub(1));
        }
    }

    /// Handles a key. [`Reaction::Cancel`] means close the dialog; every key
    /// is consumed so none leaks to the page (a `q` never quits from here).
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        if self.list.is_some() {
            self.handle_list_key(key)
        } else {
            self.handle_form_key(key, data)
        }
    }

    fn handle_form_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
            return self.start(data);
        }
        match key.code {
            KeyCode::Esc => return Reaction::Cancel,
            KeyCode::Tab => return self.move_focus(true),
            KeyCode::BackTab => return self.move_focus(false),
            _ => {}
        }
        let tracked: Vec<Account> = data
            .accounts
            .iter()
            .filter(|a| a.tracked)
            .cloned()
            .collect();
        let consumed = match self.focus {
            ReconcileField::Account => handle_autocomplete_key(
                &mut self.form.account,
                &mut self.highlighted,
                &tracked,
                key,
            ),
            ReconcileField::Date => self.date_input.handle_key(&mut self.date, key),
            ReconcileField::Balance => edit_text(&mut self.form.statement_balance, key),
        };
        if consumed || key.code != KeyCode::Enter {
            return Reaction::Handled;
        }
        if self.focus == ReconcileField::Balance {
            self.start(data)
        } else {
            self.move_focus(true)
        }
    }

    fn move_focus(&mut self, forward: bool) -> Reaction {
        self.focus = self.focus.step(forward);
        self.highlighted = 0;
        Reaction::Handled
    }

    /// Accepts step 1: shows the rows, or says what is wrong.
    fn start(&mut self, data: &Snapshot) -> Reaction {
        self.form.statement_date = self.date_input.text().to_owned();
        match self.form.start(data) {
            Ok(reconcile) => {
                self.list = Some(ReconcileList {
                    reconcile,
                    selected: 0,
                    on_finish: false,
                });
                Reaction::Handled
            }
            Err(error) => Reaction::Error(error.to_string()),
        }
    }

    fn handle_list_key(&mut self, key: &KeyEvent) -> Reaction {
        let Some(list) = &mut self.list else {
            return Reaction::Handled;
        };
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return if key.code == KeyCode::Char('s') {
                list.finish()
            } else {
                Reaction::Handled
            };
        }
        match key.code {
            KeyCode::Esc => {
                self.list = None;
                return Reaction::Handled;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                list.on_finish = !list.on_finish;
                return Reaction::Handled;
            }
            _ => {}
        }
        if list.on_finish {
            return match key.code {
                KeyCode::Enter | KeyCode::Char(' ') => list.finish(),
                KeyCode::Up => {
                    list.on_finish = false;
                    Reaction::Handled
                }
                _ => Reaction::Handled,
            };
        }
        let rows = list.reconcile.rows().len();
        if move_selection(&mut list.selected, rows, key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Handled;
        }
        match key.code {
            KeyCode::Char(' ') => {
                if let Some(row) = list.reconcile.rows().get(list.selected) {
                    let id = row.id;
                    list.reconcile.toggle(id);
                }
            }
            KeyCode::Char('a') => list.reconcile.tick_all(),
            KeyCode::Char('A') => list.reconcile.untick_all(),
            KeyCode::Enter => list.on_finish = true,
            _ => {}
        }
        Reaction::Handled
    }
}

impl ReconcileList {
    /// Saves the reconciliation, or says why Finish is not allowed yet.
    fn finish(&self) -> Reaction {
        match self.reconcile.finish_hint() {
            Some(hint) => Reaction::Error(hint.to_owned()),
            None => Reaction::Run(Command::Reconcile {
                account: self.reconcile.account().clone(),
                request: self.reconcile.to_request(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use txn_core::TransactionId;
    use txn_core::messages;

    use super::*;
    use crate::test_support::{ch, ctrl, data, key, today};

    fn press(dialog: &mut ReconcileDialog, event: &KeyEvent) -> Reaction {
        dialog.handle_key(event, &data())
    }

    fn type_text(dialog: &mut ReconcileDialog, text: &str) {
        for c in text.chars() {
            press(dialog, &ch(c));
        }
    }

    /// Step 1 filled for Empower Checking, dated today, balance `balance`.
    fn filled(balance: &str) -> ReconcileDialog {
        let mut dialog = ReconcileDialog::new(today());
        type_text(&mut dialog, "empower checking");
        press(&mut dialog, &key(KeyCode::Tab));
        press(&mut dialog, &key(KeyCode::Tab));
        type_text(&mut dialog, balance);
        dialog
    }

    /// Step 2 for Empower Checking at a statement balance of $799.18, which
    /// is what ticking both of today's rows gives.
    fn listing() -> ReconcileDialog {
        let mut dialog = filled("799.18");
        press(&mut dialog, &key(KeyCode::Enter));
        dialog
    }

    fn list(dialog: &ReconcileDialog) -> &ReconcileList {
        dialog.list.as_ref().expect("step 2")
    }

    mod step_one {
        use super::*;

        #[test]
        fn starts_on_the_account_with_todays_date() {
            let dialog = ReconcileDialog::new(today());
            assert_eq!(
                (dialog.focus, dialog.date_input.text()),
                (ReconcileField::Account, "11/24/2026")
            );
        }

        #[test]
        fn typing_fills_the_account() {
            let mut dialog = ReconcileDialog::new(today());
            type_text(&mut dialog, "emp");
            assert_eq!(dialog.form.account, "emp");
        }

        #[test]
        fn enter_accepts_the_suggested_account() {
            let mut dialog = ReconcileDialog::new(today());
            type_text(&mut dialog, "emp");
            press(&mut dialog, &key(KeyCode::Enter));
            assert_eq!(
                (dialog.form.account.as_str(), dialog.focus),
                ("Empower Checking", ReconcileField::Account)
            );
        }

        #[test]
        fn untracked_accounts_are_not_suggested() {
            let mut dialog = ReconcileDialog::new(today());
            type_text(&mut dialog, "nat");
            press(&mut dialog, &key(KeyCode::Enter));
            assert_eq!(dialog.focus, ReconcileField::Date);
        }

        #[test]
        fn tab_moves_through_the_inputs() {
            let mut dialog = ReconcileDialog::new(today());
            press(&mut dialog, &key(KeyCode::Tab));
            press(&mut dialog, &key(KeyCode::Tab));
            assert_eq!(dialog.focus, ReconcileField::Balance);
        }

        #[test]
        fn shift_tab_wraps_back_to_the_balance() {
            let mut dialog = ReconcileDialog::new(today());
            press(&mut dialog, &key(KeyCode::BackTab));
            assert_eq!(dialog.focus, ReconcileField::Balance);
        }

        #[test]
        fn typing_a_date_replaces_the_text() {
            let mut dialog = ReconcileDialog::new(today());
            press(&mut dialog, &key(KeyCode::Tab));
            type_text(&mut dialog, "11/1/2026");
            assert_eq!(dialog.date_input.text(), "11/1/2026");
        }

        #[test]
        fn typing_a_balance_with_a_minus_sign_is_kept() {
            let mut dialog = ReconcileDialog::new(today());
            press(&mut dialog, &key(KeyCode::BackTab));
            type_text(&mut dialog, "-12.50");
            assert_eq!(dialog.form.statement_balance, "-12.50");
        }

        #[test]
        fn enter_on_the_balance_shows_the_rows() {
            assert!(listing().list.is_some());
        }

        #[test]
        fn ctrl_s_also_continues() {
            let mut dialog = filled("799.18");
            press(&mut dialog, &ctrl('s'));
            assert!(dialog.list.is_some());
        }

        #[test]
        fn a_missing_account_is_an_error_and_stays_on_step_one() {
            let mut dialog = ReconcileDialog::new(today());
            press(&mut dialog, &key(KeyCode::Tab));
            press(&mut dialog, &key(KeyCode::Tab));
            type_text(&mut dialog, "1");
            assert_eq!(
                (press(&mut dialog, &key(KeyCode::Enter)), dialog.list),
                (Reaction::Error(messages::RECONCILE_NO_ACCOUNT.into()), None)
            );
        }

        #[test]
        fn a_bad_balance_is_an_error() {
            let mut dialog = filled("lots");
            assert_eq!(
                press(&mut dialog, &key(KeyCode::Enter)),
                Reaction::Error(messages::RECONCILE_BAD_BALANCE.into())
            );
        }

        #[test]
        fn a_bad_date_is_an_error() {
            let mut dialog = ReconcileDialog::new(today());
            type_text(&mut dialog, "empower checking");
            press(&mut dialog, &key(KeyCode::Tab));
            type_text(&mut dialog, "soon");
            press(&mut dialog, &key(KeyCode::Tab));
            type_text(&mut dialog, "1");
            assert_eq!(
                press(&mut dialog, &key(KeyCode::Enter)),
                Reaction::Error(messages::RECONCILE_BAD_DATE.into())
            );
        }

        #[test]
        fn esc_closes_the_dialog() {
            let mut dialog = ReconcileDialog::new(today());
            assert_eq!(press(&mut dialog, &key(KeyCode::Esc)), Reaction::Cancel);
        }

        #[test]
        fn q_is_typed_not_quitting() {
            let mut dialog = ReconcileDialog::new(today());
            assert_eq!(press(&mut dialog, &ch('q')), Reaction::Handled);
        }
    }

    mod step_two {
        use super::*;

        fn ids(dialog: &ReconcileDialog) -> Vec<i64> {
            list(dialog)
                .reconcile
                .rows()
                .iter()
                .map(|row| row.id.0)
                .collect()
        }

        #[test]
        fn lists_the_accounts_uncleared_rows_oldest_first() {
            assert_eq!(ids(&listing()), [1, 2]);
        }

        #[test]
        fn space_ticks_the_highlighted_row() {
            let mut dialog = listing();
            press(&mut dialog, &ch(' '));
            assert!(list(&dialog).reconcile.is_ticked(TransactionId(1)));
        }

        #[test]
        fn space_twice_unticks() {
            let mut dialog = listing();
            press(&mut dialog, &ch(' '));
            press(&mut dialog, &ch(' '));
            assert_eq!(list(&dialog).reconcile.ticked_count(), 0);
        }

        #[test]
        fn down_moves_to_the_next_row() {
            let mut dialog = listing();
            press(&mut dialog, &key(KeyCode::Down));
            press(&mut dialog, &ch(' '));
            assert!(list(&dialog).reconcile.is_ticked(TransactionId(2)));
        }

        #[test]
        fn down_stops_at_the_last_row() {
            let mut dialog = listing();
            press(&mut dialog, &key(KeyCode::Down));
            press(&mut dialog, &key(KeyCode::Down));
            assert_eq!(list(&dialog).selected, 1);
        }

        #[test]
        fn a_ticks_everything() {
            let mut dialog = listing();
            press(&mut dialog, &ch('a'));
            assert_eq!(list(&dialog).reconcile.ticked_count(), 2);
        }

        #[test]
        fn shift_a_unticks_everything() {
            let mut dialog = listing();
            press(&mut dialog, &ch('a'));
            press(&mut dialog, &ch('A'));
            assert_eq!(list(&dialog).reconcile.ticked_count(), 0);
        }

        #[test]
        fn q_does_not_quit() {
            let mut dialog = listing();
            assert_eq!(press(&mut dialog, &ch('q')), Reaction::Handled);
        }

        #[test]
        fn esc_goes_back_to_step_one_keeping_the_text() {
            let mut dialog = listing();
            let reaction = press(&mut dialog, &key(KeyCode::Esc));
            assert_eq!(
                (
                    reaction,
                    dialog.list.is_none(),
                    dialog.form.statement_balance
                ),
                (Reaction::Handled, true, "799.18".into())
            );
        }

        #[test]
        fn ctrl_s_before_balancing_says_what_is_left() {
            let mut dialog = listing();
            assert_eq!(
                press(&mut dialog, &ctrl('s')),
                Reaction::Error(messages::RECONCILE_FINISH_HINT.into())
            );
        }

        #[test]
        fn ctrl_s_when_balanced_sends_the_ticked_rows() {
            let mut dialog = listing();
            press(&mut dialog, &ch('a'));
            let Reaction::Run(Command::Reconcile { account, request }) =
                press(&mut dialog, &ctrl('s'))
            else {
                panic!("did not finish");
            };
            assert_eq!(
                (account.name, request.transactions),
                (
                    "Empower Checking".into(),
                    vec![TransactionId(1), TransactionId(2)]
                )
            );
        }

        #[test]
        fn enter_moves_to_finish_and_enter_again_finishes() {
            let mut dialog = listing();
            press(&mut dialog, &ch('a'));
            press(&mut dialog, &key(KeyCode::Enter));
            assert!(matches!(
                press(&mut dialog, &key(KeyCode::Enter)),
                Reaction::Run(Command::Reconcile { .. })
            ));
        }

        #[test]
        fn finish_is_refused_while_the_difference_remains() {
            let mut dialog = listing();
            press(&mut dialog, &key(KeyCode::Tab));
            assert_eq!(
                press(&mut dialog, &key(KeyCode::Enter)),
                Reaction::Error(messages::RECONCILE_FINISH_HINT.into())
            );
        }

        #[test]
        fn up_from_finish_returns_to_the_list() {
            let mut dialog = listing();
            press(&mut dialog, &key(KeyCode::Tab));
            press(&mut dialog, &key(KeyCode::Up));
            assert!(!list(&dialog).on_finish);
        }

        #[test]
        fn refresh_keeps_ticks_of_rows_still_listed() {
            let mut dialog = listing();
            press(&mut dialog, &ch(' '));
            dialog.refresh(&data());
            assert!(list(&dialog).reconcile.is_ticked(TransactionId(1)));
        }

        #[test]
        fn refresh_drops_rows_that_disappeared_and_clamps_the_highlight() {
            let mut dialog = listing();
            press(&mut dialog, &key(KeyCode::Down));
            let mut fewer = data();
            fewer.transactions.retain(|t| t.id != TransactionId(2));
            dialog.refresh(&fewer);
            assert_eq!((ids(&dialog), list(&dialog).selected), (vec![1], 0));
        }
    }
}
