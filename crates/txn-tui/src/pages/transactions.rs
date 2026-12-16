//! Transactions page: filter bar, sortable table, edit and delete.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::bulk::{self, AmountRule, BulkEdit, BulkScope, DescriptionRename};
use txn_core::{
    AccountId, CategoryId, Snapshot, SortColumn, Transaction, TransactionView, messages,
};

use crate::command::Command;
use crate::editor::{EntryEditor, FormEditor};
use crate::pages::move_selection;
use crate::pages::rename::{RenameDialog, RenameKey};
use crate::reaction::{Confirm, Reaction};
use crate::text::{edit_text, is_plain, parse_date};

/// The focused part of the Transactions page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TxnFocus {
    /// The table.
    #[default]
    Table,
    /// Free-text filter.
    Text,
    /// Category filter selector.
    Category,
    /// Account filter selector.
    Account,
    /// Earliest date filter.
    DateFrom,
    /// Latest date filter.
    DateTo,
}

impl TxnFocus {
    /// Filter fields in Tab order.
    pub const FILTERS: [Self; 5] = [
        Self::Text,
        Self::Category,
        Self::Account,
        Self::DateFrom,
        Self::DateTo,
    ];

    /// Label shown in the filter bar.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Table => "Table",
            Self::Text => "Search",
            Self::Category => "Category",
            Self::Account => "Account",
            Self::DateFrom => "From date",
            Self::DateTo => "To date",
        }
    }
}

/// State of the Transactions page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransactionsPage {
    /// Sort and filter.
    pub view: TransactionView,
    /// Focused part of the page.
    pub focus: TxnFocus,
    /// Highlighted row.
    pub selected: usize,
    /// Index into [`SortColumn::ALL`] of the header chosen with ←/→.
    pub sort_cursor: usize,
    /// Typed "from date" filter text.
    pub date_from: String,
    /// Typed "to date" filter text.
    pub date_to: String,
    /// Open edit dialog.
    pub editor: Option<EntryEditor>,
    /// Whether saving the edit also copies it to transactions with the same
    /// description (Ctrl+B in the edit dialog).
    pub apply_to_matching: bool,
    /// Whether the bulk edit is limited to matches dated on or after the
    /// edited transaction (Ctrl+L; only while `apply_to_matching` is on).
    pub only_this_and_later: bool,
    /// Open description rename dialog.
    pub rename: Option<RenameDialog>,
    /// Which descriptions only match another with the same amount (the
    /// user's setting; `App` keeps it current).
    pub amount_rule: AmountRule,
}

impl TransactionsPage {
    /// The filtered, sorted rows.
    pub fn rows<'a>(&self, data: &'a Snapshot) -> Vec<&'a Transaction> {
        self.view.apply(&data.transactions)
    }

    /// The column under the header cursor.
    pub fn cursor_column(&self) -> SortColumn {
        SortColumn::ALL[self.sort_cursor % SortColumn::ALL.len()]
    }

    /// Which matches the open edit dialog's bulk edit copies to.
    pub const fn scope(&self) -> BulkScope {
        if self.only_this_and_later {
            BulkScope::ThisAndLater
        } else {
            BulkScope::All
        }
    }

    /// The "Also apply to N other transactions…" label for the open edit
    /// dialog, following the form as typed and the "Only this and later
    /// ones" box; `None` when no other transaction matches.
    pub fn apply_label(&self, data: &Snapshot) -> Option<String> {
        let editor = self.editor.as_ref()?;
        let txn = data
            .transactions
            .iter()
            .find(|t| Some(t.id) == editor.editing)?;
        match editor.form.to_draft() {
            Ok(draft) => bulk::apply_label_for(
                &data.transactions,
                txn,
                &draft,
                self.scope(),
                &self.amount_rule,
            ),
            // A half-typed form can't be counted yet: count every match.
            Err(_) => bulk::apply_label(&data.transactions, txn, &self.amount_rule),
        }
    }

    /// Keeps the selection inside the table.
    pub fn clamp(&mut self, data: &Snapshot) {
        let len = self.rows(data).len();
        self.selected = self.selected.min(len.saturating_sub(1));
    }

    /// Handles a key. In the table: arrows move, ←/→ pick a header, `s`
    /// toggles its sort, `/` focuses the filters, `e`/Enter edits, `d`/Delete
    /// deletes, `R` renames descriptions by pattern. In the filters:
    /// Tab/Shift-Tab move, Esc/Enter return to the table.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        if let Some(dialog) = &mut self.rename {
            return match dialog.handle_key(key) {
                RenameKey::Handled => Reaction::Handled,
                RenameKey::Ignored => Reaction::Ignored,
                RenameKey::Cancel => {
                    self.rename = None;
                    Reaction::Handled
                }
                RenameKey::Submit => confirm_rename(&dialog.rename, data),
            };
        }
        if let Some(editor) = &mut self.editor {
            let original = editor
                .editing
                .and_then(|id| data.transactions.iter().find(|t| t.id == id));
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('b') {
                if original.is_some_and(|txn| {
                    !bulk::matching(&data.transactions, txn, &self.amount_rule).is_empty()
                }) {
                    self.apply_to_matching = !self.apply_to_matching;
                }
                return Reaction::Handled;
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('l') {
                if self.apply_to_matching {
                    self.only_this_and_later = !self.only_this_and_later;
                }
                return Reaction::Handled;
            }
            let scope = if self.only_this_and_later {
                BulkScope::ThisAndLater
            } else {
                BulkScope::All
            };
            let reaction = editor.handle_key(key, data);
            if reaction == Reaction::Cancel {
                self.editor = None;
                return Reaction::Handled;
            }
            if let (true, Some(original), Reaction::Run(Command::UpdateTransaction(id, draft))) =
                (self.apply_to_matching, original, &reaction)
                && let Some(bulk) = BulkEdit::plan_in(
                    original,
                    draft,
                    &data.transactions,
                    scope,
                    &self.amount_rule,
                )
            {
                return Reaction::Run(Command::UpdateTransactionWithMatching {
                    id: *id,
                    draft: draft.clone(),
                    bulk,
                    scope,
                });
            }
            return reaction;
        }
        if self.focus == TxnFocus::Table {
            self.handle_table_key(key, data)
        } else {
            self.handle_filter_key(key, data)
        }
    }

    fn handle_table_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        let rows = self.rows(data);
        if move_selection(&mut self.selected, rows.len(), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        let columns = SortColumn::ALL.len();
        let selected = rows.get(self.selected).copied();
        match key.code {
            KeyCode::Left => self.sort_cursor = (self.sort_cursor + columns - 1) % columns,
            KeyCode::Right => self.sort_cursor = (self.sort_cursor + 1) % columns,
            KeyCode::Char('s') => {
                let column = self.cursor_column();
                self.view.toggle_sort(column);
            }
            KeyCode::Char('/') | KeyCode::Tab => self.focus = TxnFocus::Text,
            KeyCode::Char('R') => self.rename = Some(RenameDialog::default()),
            KeyCode::BackTab => self.focus = TxnFocus::DateTo,
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some(txn) = selected {
                    self.editor = Some(EntryEditor::edit(txn).part_of_repeat(data.repeat_of(txn)));
                    self.apply_to_matching = false;
                    self.only_this_and_later = false;
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(txn) = selected {
                    return Reaction::Confirm(Confirm {
                        message: messages::confirm_delete_transaction(txn),
                        command: Command::DeleteTransaction(txn.clone()),
                    });
                }
            }
            _ => return Reaction::Ignored,
        }
        Reaction::Handled
    }

    fn handle_filter_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        match key.code {
            KeyCode::Tab => {
                self.focus = step_filter(self.focus, true);
                return Reaction::Handled;
            }
            KeyCode::BackTab => {
                self.focus = step_filter(self.focus, false);
                return Reaction::Handled;
            }
            KeyCode::Esc | KeyCode::Enter => {
                self.focus = TxnFocus::Table;
                return Reaction::Handled;
            }
            _ => {}
        }
        let filter = &mut self.view.filter;
        let consumed = match self.focus {
            TxnFocus::Table => false,
            TxnFocus::Text => edit_text(&mut filter.text, key),
            TxnFocus::Category => {
                let options: Vec<Option<CategoryId>> = std::iter::once(None)
                    .chain(data.categories.iter().map(|c| Some(c.id)))
                    .collect();
                cycle_option(&options, &mut filter.category_id, key)
            }
            TxnFocus::Account => {
                let options: Vec<Option<AccountId>> = std::iter::once(None)
                    .chain(data.accounts.iter().map(|a| Some(a.id)))
                    .collect();
                cycle_option(&options, &mut filter.account_id, key)
            }
            TxnFocus::DateFrom => {
                let consumed = edit_text(&mut self.date_from, key);
                filter.date_from = parse_date(&self.date_from);
                consumed
            }
            TxnFocus::DateTo => {
                let consumed = edit_text(&mut self.date_to, key);
                filter.date_to = parse_date(&self.date_to);
                consumed
            }
        };
        if consumed {
            self.clamp(data);
        }
        Reaction::handled_if(consumed)
    }
}

/// Asks to confirm renaming every matching description, or says why it can't run.
fn confirm_rename(rename: &DescriptionRename, data: &Snapshot) -> Reaction {
    match rename.plan(&data.transactions) {
        Ok(bulk) => Reaction::Confirm(Confirm {
            message: rename.confirm(&bulk),
            command: Command::RenameDescriptions {
                rename: rename.clone(),
                bulk,
            },
        }),
        Err(error) => Reaction::Error(messages::capitalise(&error.to_string())),
    }
}

/// The filter after (or before) `current`; past either end returns to the table.
fn step_filter(current: TxnFocus, forward: bool) -> TxnFocus {
    let filters = TxnFocus::FILTERS;
    let index = filters.iter().position(|f| *f == current);
    let next = match (index, forward) {
        (None, true) => Some(0),
        (None, false) => filters.len().checked_sub(1),
        (Some(i), true) => Some(i + 1),
        (Some(i), false) => i.checked_sub(1),
    };
    next.and_then(|i| filters.get(i).copied())
        .unwrap_or(TxnFocus::Table)
}

/// Left/Right (or Up/Down) cycle `selected` through `options`, wrapping;
/// Backspace/Delete reset it to `None`. Returns `true` if consumed.
fn cycle_option<T: Copy + PartialEq>(
    options: &[Option<T>],
    selected: &mut Option<T>,
    key: &KeyEvent,
) -> bool {
    let len = options.len();
    let index = options.iter().position(|o| o == selected).unwrap_or(0);
    let next = match key.code {
        KeyCode::Right | KeyCode::Down => (index + 1) % len,
        KeyCode::Left | KeyCode::Up => (index + len - 1) % len,
        KeyCode::Backspace | KeyCode::Delete => 0,
        _ => return false,
    };
    *selected = options.get(next).copied().flatten();
    true
}

#[cfg(test)]
mod tests {
    use txn_core::{SortDirection, TransactionId};

    use super::*;
    use crate::test_support::{ch, data, key, today};

    fn press(page: &mut TransactionsPage, key_event: &KeyEvent) -> Reaction {
        page.handle_key(key_event, &data())
    }

    fn row_ids(page: &TransactionsPage) -> Vec<i64> {
        page.rows(&data()).iter().map(|t| t.id.0).collect()
    }

    mod table {
        use super::*;

        #[test]
        fn rows_default_to_newest_first() {
            assert_eq!(row_ids(&TransactionsPage::default()), vec![3, 2, 1]);
        }

        #[test]
        fn s_on_date_header_flips_to_ascending() {
            let mut page = TransactionsPage::default();
            press(&mut page, &ch('s'));
            assert_eq!(page.view.direction, SortDirection::Ascending);
        }

        #[test]
        fn right_then_s_sorts_by_description() {
            let mut page = TransactionsPage::default();
            press(&mut page, &key(KeyCode::Right));
            press(&mut page, &ch('s'));
            assert_eq!(page.view.sort, SortColumn::Memo);
        }

        #[test]
        fn sorting_by_description_reorders_rows() {
            let mut page = TransactionsPage::default();
            press(&mut page, &key(KeyCode::Right));
            press(&mut page, &ch('s'));
            assert_eq!(row_ids(&page), vec![2, 1, 3]);
        }

        #[test]
        fn left_from_first_header_wraps_to_last() {
            let mut page = TransactionsPage::default();
            press(&mut page, &key(KeyCode::Left));
            assert_eq!(page.cursor_column(), SortColumn::To);
        }

        #[test]
        fn down_selects_next_row() {
            let mut page = TransactionsPage::default();
            press(&mut page, &key(KeyCode::Down));
            assert_eq!(page.selected, 1);
        }

        #[test]
        fn e_edits_selected_transaction() {
            let mut page = TransactionsPage::default();
            press(&mut page, &key(KeyCode::Down));
            press(&mut page, &ch('e'));
            assert_eq!(page.editor.and_then(|e| e.editing), Some(TransactionId(2)));
        }

        #[test]
        fn edit_form_is_prefilled() {
            let mut page = TransactionsPage::default();
            press(&mut page, &key(KeyCode::Enter));
            assert_eq!(page.editor.map(|e| e.form.memo), Some("Rent".into()));
        }

        #[test]
        fn d_asks_to_confirm_delete() {
            let mut page = TransactionsPage::default();
            assert_eq!(
                press(&mut page, &ch('d')),
                Reaction::Confirm(Confirm {
                    message: "Delete transaction \"Rent\" ($500.00) on 12/1/2026?".into(),
                    command: Command::DeleteTransaction(data().transactions[0].clone()),
                })
            );
        }

        #[test]
        fn q_is_ignored() {
            let mut page = TransactionsPage::default();
            assert_eq!(press(&mut page, &ch('q')), Reaction::Ignored);
        }
    }

    mod editor {
        use super::*;

        #[test]
        fn esc_closes_editor() {
            let mut page = TransactionsPage::default();
            press(&mut page, &ch('e'));
            press(&mut page, &key(KeyCode::Esc));
            assert_eq!(page.editor, None);
        }

        #[test]
        fn keys_go_to_editor() {
            let mut page = TransactionsPage::default();
            press(&mut page, &ch('e'));
            press(&mut page, &ch('!'));
            assert_eq!(page.editor.map(|e| e.form.memo), Some("Rent!".into()));
        }
    }

    mod repeat_occurrence {
        use txn_core::{RepeatId, messages};

        use super::*;
        use crate::test_support::rent_repeat;

        fn with_repeat() -> Snapshot {
            let mut data = data();
            data.repeats = vec![rent_repeat()];
            // The "Rent" row (id 3) is an occurrence of the repeat.
            data.transactions[0].repeat = Some(RepeatId(4));
            data
        }

        fn editing(data: &Snapshot) -> TransactionsPage {
            let mut page = TransactionsPage::default();
            page.handle_key(&ch('e'), data);
            page
        }

        #[test]
        fn editing_an_occurrence_shows_the_repeat_note() {
            let data = with_repeat();
            assert_eq!(
                editing(&data).editor.and_then(|e| e.part_of),
                Some(messages::part_of_repeat(&rent_repeat()))
            );
        }

        #[test]
        fn editing_a_plain_transaction_shows_none() {
            assert_eq!(editing(&data()).editor.and_then(|e| e.part_of), None);
        }
    }

    mod apply_to_matching {
        use txn_core::Money;
        use txn_core::bulk::BulkEdit;

        use super::*;
        use crate::test_support::{account, ctrl, date, transaction};

        /// The fixture data plus a second "Rent" paid on 11/1.
        fn twin_data() -> Snapshot {
            let mut data = data();
            data.transactions.push(transaction(
                4,
                date(2026, 11, 1),
                "Rent",
                50_000,
                &account(1, "Empower Checking", true),
                &account(3, "Nat Grid", false),
            ));
            data
        }

        fn press_twin(page: &mut TransactionsPage, key_event: &KeyEvent) -> Reaction {
            page.handle_key(key_event, &twin_data())
        }

        /// Editing the 12/1 "Rent" with its To account changed to "Landlord".
        fn editing_rent() -> TransactionsPage {
            let mut page = TransactionsPage::default();
            press_twin(&mut page, &ch('e'));
            if let Some(editor) = &mut page.editor {
                editor.form.to_account = "Landlord".into();
            }
            page
        }

        /// The fixture data plus a "Rent" of a different amount.
        fn other_amount_data() -> Snapshot {
            let mut data = data();
            data.transactions.push(transaction(
                4,
                date(2026, 11, 1),
                "Rent",
                40_000,
                &account(1, "Empower Checking", true),
                &account(3, "Nat Grid", false),
            ));
            data
        }

        #[test]
        fn a_different_amount_matches_by_default() {
            let mut page = TransactionsPage::default();
            page.handle_key(&ch('e'), &other_amount_data());
            page.handle_key(&ctrl('b'), &other_amount_data());
            assert!(page.apply_to_matching);
        }

        #[test]
        fn a_word_in_the_rule_needs_the_same_amount() {
            let mut page = TransactionsPage {
                amount_rule: AmountRule::new(&["rent".to_owned()]),
                ..TransactionsPage::default()
            };
            page.handle_key(&ch('e'), &other_amount_data());
            page.handle_key(&ctrl('b'), &other_amount_data());
            assert!(!page.apply_to_matching);
        }

        #[test]
        fn label_follows_the_rule() {
            let mut page = TransactionsPage {
                amount_rule: AmountRule::new(&["rent".to_owned()]),
                ..TransactionsPage::default()
            };
            page.handle_key(&ch('e'), &other_amount_data());
            assert_eq!(page.apply_label(&other_amount_data()), None);
        }

        #[test]
        fn starts_unticked() {
            assert!(!editing_rent().apply_to_matching);
        }

        #[test]
        fn ctrl_b_ticks_it() {
            let mut page = editing_rent();
            press_twin(&mut page, &ctrl('b'));
            assert!(page.apply_to_matching);
        }

        #[test]
        fn ctrl_l_does_nothing_until_apply_is_ticked() {
            let mut page = editing_rent();
            press_twin(&mut page, &ctrl('l'));
            assert!(!page.only_this_and_later);
        }

        #[test]
        fn ctrl_l_toggles_only_this_and_later_once_ticked() {
            let mut page = editing_rent();
            press_twin(&mut page, &ctrl('b'));
            press_twin(&mut page, &ctrl('l'));
            assert!(page.only_this_and_later);
        }

        #[test]
        fn reopening_the_dialog_clears_only_this_and_later() {
            let mut page = editing_rent();
            press_twin(&mut page, &ctrl('b'));
            press_twin(&mut page, &ctrl('l'));
            press_twin(&mut page, &key(KeyCode::Esc));
            press_twin(&mut page, &ch('e'));
            assert!(!page.only_this_and_later);
        }

        #[test]
        fn all_scope_is_sent_by_default() {
            let mut page = editing_rent();
            press_twin(&mut page, &ctrl('b'));
            let Reaction::Run(Command::UpdateTransactionWithMatching { scope, .. }) =
                press_twin(&mut page, &ctrl('s'))
            else {
                panic!("not a bulk update");
            };
            assert_eq!(scope, BulkScope::All);
        }

        #[test]
        fn only_later_skips_earlier_matches() {
            // The twin is dated 11/1, before the edited 12/1 row.
            let mut page = editing_rent();
            press_twin(&mut page, &ctrl('b'));
            press_twin(&mut page, &ctrl('l'));
            assert!(matches!(
                press_twin(&mut page, &ctrl('s')),
                Reaction::Run(Command::UpdateTransaction(..))
            ));
        }

        #[test]
        fn only_later_copies_the_amount_to_later_matches() {
            let mut page = editing_rent();
            if let Some(editor) = &mut page.editor {
                editor.form.date = date(2026, 10, 1);
                editor.form.amount = "450".into();
            }
            press_twin(&mut page, &ctrl('b'));
            press_twin(&mut page, &ctrl('l'));
            let Reaction::Run(Command::UpdateTransactionWithMatching { bulk, scope, .. }) =
                press_twin(&mut page, &ctrl('s'))
            else {
                panic!("not a bulk update");
            };
            assert_eq!(
                (bulk.ids, bulk.amount, scope),
                (
                    vec![TransactionId(4)],
                    Some(Money::from_cents(45_000)),
                    BulkScope::ThisAndLater
                )
            );
        }

        #[test]
        fn label_counts_follow_the_scope() {
            let mut page = editing_rent();
            press_twin(&mut page, &ctrl('b'));
            let all = page.apply_label(&twin_data());
            press_twin(&mut page, &ctrl('l'));
            let later = page.apply_label(&twin_data());
            assert_eq!(
                (
                    all.is_some_and(|l| l.contains("1 other transaction")),
                    later.is_some_and(|l| l.contains("0 other transactions")),
                ),
                (true, true)
            );
        }

        #[test]
        fn ctrl_b_does_nothing_without_matches() {
            let mut page = TransactionsPage::default();
            press(&mut page, &ch('e'));
            press(&mut page, &ctrl('b'));
            assert!(!page.apply_to_matching);
        }

        #[test]
        fn unticked_save_updates_one_transaction() {
            let mut page = editing_rent();
            assert!(matches!(
                press_twin(&mut page, &ctrl('s')),
                Reaction::Run(Command::UpdateTransaction(..))
            ));
        }

        #[test]
        fn ticked_save_copies_the_change_to_matches() {
            let mut page = editing_rent();
            press_twin(&mut page, &ctrl('b'));
            let Reaction::Run(Command::UpdateTransactionWithMatching { id, bulk, .. }) =
                press_twin(&mut page, &ctrl('s'))
            else {
                panic!("not a bulk update");
            };
            assert_eq!(
                (id, bulk),
                (
                    TransactionId(3),
                    BulkEdit {
                        ids: vec![TransactionId(4)],
                        to_account: Some("Landlord".into()),
                        ..BulkEdit::default()
                    }
                )
            );
        }

        #[test]
        fn ticked_save_with_only_a_date_change_updates_one_transaction() {
            let mut page = TransactionsPage::default();
            press_twin(&mut page, &ch('e'));
            if let Some(editor) = &mut page.editor {
                editor.form.amount = "450".into();
            }
            press_twin(&mut page, &ctrl('b'));
            assert!(matches!(
                press_twin(&mut page, &ctrl('s')),
                Reaction::Run(Command::UpdateTransaction(..))
            ));
        }

        #[test]
        fn opening_another_edit_unticks_it() {
            let mut page = editing_rent();
            press_twin(&mut page, &ctrl('b'));
            press_twin(&mut page, &key(KeyCode::Esc));
            press_twin(&mut page, &ch('e'));
            assert!(!page.apply_to_matching);
        }
    }

    mod rename_descriptions {
        use super::*;
        use crate::test_support::ctrl;

        fn typed(page: &mut TransactionsPage, text: &str) {
            for c in text.chars() {
                press(page, &ch(c));
            }
        }

        /// The dialog with pattern "nat.*" and new description "National Grid".
        fn filled() -> TransactionsPage {
            let mut page = TransactionsPage::default();
            press(&mut page, &ch('R'));
            typed(&mut page, "nat.*");
            press(&mut page, &key(KeyCode::Enter));
            typed(&mut page, "National Grid");
            page
        }

        #[test]
        fn shift_r_opens_the_dialog() {
            let mut page = TransactionsPage::default();
            press(&mut page, &ch('R'));
            assert_eq!(page.rename, Some(RenameDialog::default()));
        }

        #[test]
        fn typing_fills_pattern_then_description() {
            let page = filled();
            assert_eq!(
                page.rename
                    .map(|d| (d.rename.pattern, d.rename.description)),
                Some(("nat.*".into(), "National Grid".into()))
            );
        }

        #[test]
        fn enter_on_description_asks_to_confirm() {
            let mut page = filled();
            let Reaction::Confirm(confirm) = press(&mut page, &key(KeyCode::Enter)) else {
                panic!("no confirmation");
            };
            assert_eq!(
                confirm.message,
                "Change the description of 1 transaction matching \"nat.*\" to \"National Grid\"?"
            );
        }

        #[test]
        fn confirmed_command_lists_the_matches() {
            let mut page = filled();
            let Reaction::Confirm(confirm) = press(&mut page, &ctrl('s')) else {
                panic!("no confirmation");
            };
            assert!(matches!(
                confirm.command,
                Command::RenameDescriptions { bulk, .. } if bulk.ids == [TransactionId(2)]
            ));
        }

        #[test]
        fn no_match_is_an_error() {
            let mut page = TransactionsPage::default();
            press(&mut page, &ch('R'));
            typed(&mut page, "zzz");
            press(&mut page, &key(KeyCode::Enter));
            typed(&mut page, "x");
            assert_eq!(
                press(&mut page, &key(KeyCode::Enter)),
                Reaction::Error("No description matches the pattern".into())
            );
        }

        #[test]
        fn esc_closes_the_dialog() {
            let mut page = filled();
            press(&mut page, &key(KeyCode::Esc));
            assert_eq!(page.rename, None);
        }

        #[test]
        fn q_in_the_dialog_is_typed() {
            let mut page = TransactionsPage::default();
            press(&mut page, &ch('R'));
            press(&mut page, &ch('q'));
            assert_eq!(page.rename.map(|d| d.rename.pattern), Some("q".into()));
        }
    }

    mod filters {
        use super::*;

        fn in_filter() -> TransactionsPage {
            let mut page = TransactionsPage::default();
            press(&mut page, &ch('/'));
            page
        }

        #[test]
        fn slash_focuses_search() {
            assert_eq!(in_filter().focus, TxnFocus::Text);
        }

        #[test]
        fn typing_search_filters_rows() {
            let mut page = in_filter();
            for c in "rent".chars() {
                press(&mut page, &ch(c));
            }
            assert_eq!(row_ids(&page), vec![3]);
        }

        #[test]
        fn q_in_search_is_typed() {
            let mut page = in_filter();
            press(&mut page, &ch('q'));
            assert_eq!(page.view.filter.text, "q");
        }

        #[test]
        fn esc_returns_to_table() {
            let mut page = in_filter();
            press(&mut page, &key(KeyCode::Esc));
            assert_eq!(page.focus, TxnFocus::Table);
        }

        #[test]
        fn tab_moves_to_category_filter() {
            let mut page = in_filter();
            press(&mut page, &key(KeyCode::Tab));
            assert_eq!(page.focus, TxnFocus::Category);
        }

        #[test]
        fn tab_from_last_filter_returns_to_table() {
            let mut page = in_filter();
            page.focus = TxnFocus::DateTo;
            press(&mut page, &key(KeyCode::Tab));
            assert_eq!(page.focus, TxnFocus::Table);
        }

        #[test]
        fn right_on_category_filter_selects_first_category() {
            let mut page = in_filter();
            page.focus = TxnFocus::Category;
            press(&mut page, &key(KeyCode::Right));
            assert_eq!(page.view.filter.category_id, Some(CategoryId(2)));
        }

        #[test]
        fn left_on_category_filter_wraps_to_last_category() {
            let mut page = in_filter();
            page.focus = TxnFocus::Category;
            press(&mut page, &key(KeyCode::Left));
            assert_eq!(page.view.filter.category_id, Some(CategoryId(3)));
        }

        #[test]
        fn right_on_account_filter_selects_first_account() {
            let mut page = in_filter();
            page.focus = TxnFocus::Account;
            press(&mut page, &key(KeyCode::Right));
            assert_eq!(page.view.filter.account_id, Some(AccountId(2)));
        }

        #[test]
        fn backspace_on_account_filter_clears_it() {
            let mut page = in_filter();
            page.focus = TxnFocus::Account;
            press(&mut page, &key(KeyCode::Right));
            press(&mut page, &key(KeyCode::Backspace));
            assert_eq!(page.view.filter.account_id, None);
        }

        #[test]
        fn typed_from_date_sets_filter() {
            let mut page = in_filter();
            page.focus = TxnFocus::DateFrom;
            for c in "2026-11-24".chars() {
                press(&mut page, &ch(c));
            }
            assert_eq!(page.view.filter.date_from, Some(today()));
        }

        #[test]
        fn typed_to_date_limits_rows() {
            let mut page = in_filter();
            page.focus = TxnFocus::DateTo;
            for c in "11/24/2026".chars() {
                press(&mut page, &ch(c));
            }
            assert_eq!(row_ids(&page), vec![2, 1]);
        }

        #[test]
        fn partial_date_leaves_filter_unset() {
            let mut page = in_filter();
            page.focus = TxnFocus::DateFrom;
            press(&mut page, &ch('2'));
            assert_eq!(page.view.filter.date_from, None);
        }
    }
}
