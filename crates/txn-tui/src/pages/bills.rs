//! Bills page: a table of bills with a create/edit form, and a table of
//! repeats (Tab moves between them) with an edit form and delete.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::{Bill, BillColumn, BillView, Repeat, RepeatColumn, RepeatView, Snapshot, messages};

use crate::command::Command;
use crate::editor::{BillEditor, FormEditor, RepeatEditor};
use crate::pages::move_selection;
use crate::reaction::{Confirm, Reaction};
use crate::text::is_plain;

/// Which table of the Bills page has the keyboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BillsFocus {
    /// The bills table.
    #[default]
    Bills,
    /// The repeats table.
    Repeats,
}

/// State of the Bills page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BillsPage {
    /// Highlighted row of the bills table.
    pub selected: usize,
    /// Open create/edit form, if any.
    pub editor: Option<BillEditor>,
    /// Sort order; memo ascending by default.
    pub view: BillView,
    /// Index into [`BillColumn::ALL`] of the header chosen with ←/→.
    pub sort_cursor: usize,
    /// The table that has the keyboard (Tab switches).
    pub focus: BillsFocus,
    /// Highlighted row of the repeats table.
    pub repeat_selected: usize,
    /// Open repeat edit form, if any.
    pub repeat_editor: Option<RepeatEditor>,
    /// Repeats sort order; memo ascending by default.
    pub repeat_view: RepeatView,
    /// Index into [`RepeatColumn::ALL`] of the header chosen with ←/→.
    pub repeat_cursor: usize,
}

impl BillsPage {
    /// The bills in display order.
    pub fn rows<'a>(&self, data: &'a Snapshot) -> Vec<&'a Bill> {
        self.view.apply(&data.bills)
    }

    /// The repeats in display order on `today`.
    pub fn repeat_rows<'a>(&self, data: &'a Snapshot, today: NaiveDate) -> Vec<&'a Repeat> {
        self.repeat_view.apply(&data.repeats, today)
    }

    /// The column under the bills header cursor.
    pub fn cursor_column(&self) -> BillColumn {
        BillColumn::ALL[self.sort_cursor % BillColumn::ALL.len()]
    }

    /// The column under the repeats header cursor.
    pub fn repeat_cursor_column(&self) -> RepeatColumn {
        RepeatColumn::ALL[self.repeat_cursor % RepeatColumn::ALL.len()]
    }

    /// Handles a key. Tab/Shift-Tab switch between the Bills and Repeats
    /// tables; in either, arrows move, ←/→ pick a header and `s` sorts by it,
    /// `e`/Enter edits and `d`/Delete deletes. `n` adds a bill (repeats are
    /// made on the Entry page). While a form is open keys go to the form.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(editor) = &mut self.editor {
            let reaction = editor.handle_key(key, data);
            if reaction == Reaction::Cancel {
                self.editor = None;
                return Reaction::Handled;
            }
            return reaction;
        }
        if let Some(editor) = &mut self.repeat_editor {
            let reaction = editor.handle_key(key, data);
            if reaction == Reaction::Cancel {
                self.repeat_editor = None;
                return Reaction::Handled;
            }
            return reaction;
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab if is_plain(key) => {
                self.focus = match self.focus {
                    BillsFocus::Bills => BillsFocus::Repeats,
                    BillsFocus::Repeats => BillsFocus::Bills,
                };
                return Reaction::Handled;
            }
            _ => {}
        }
        match self.focus {
            BillsFocus::Bills => self.bills_key(key, data),
            BillsFocus::Repeats => self.repeats_key(key, data, today),
        }
    }

    fn bills_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        if move_selection(&mut self.selected, data.bills.len(), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        let rows = self.rows(data);
        let selected = rows.get(self.selected).copied();
        let columns = BillColumn::ALL.len();
        match key.code {
            KeyCode::Left => self.sort_cursor = (self.sort_cursor + columns - 1) % columns,
            KeyCode::Right => self.sort_cursor = (self.sort_cursor + 1) % columns,
            KeyCode::Char('s') => {
                let column = self.cursor_column();
                self.view.toggle_sort(column);
            }
            KeyCode::Char('n') => self.editor = Some(BillEditor::new()),
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some(bill) = selected {
                    self.editor = Some(BillEditor::edit(bill));
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(bill) = selected {
                    return Reaction::Confirm(Confirm {
                        message: messages::confirm_delete_bill(bill),
                        command: Command::DeleteBill(bill.clone()),
                    });
                }
            }
            _ => return Reaction::Ignored,
        }
        Reaction::Handled
    }

    fn repeats_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if move_selection(&mut self.repeat_selected, data.repeats.len(), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        let rows = self.repeat_rows(data, today);
        let selected = rows.get(self.repeat_selected).copied();
        let columns = RepeatColumn::ALL.len();
        match key.code {
            KeyCode::Left => self.repeat_cursor = (self.repeat_cursor + columns - 1) % columns,
            KeyCode::Right => self.repeat_cursor = (self.repeat_cursor + 1) % columns,
            KeyCode::Char('s') => {
                let column = self.repeat_cursor_column();
                self.repeat_view.toggle_sort(column);
            }
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some(repeat) = selected {
                    self.repeat_editor = Some(RepeatEditor::edit(repeat));
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(repeat) = selected {
                    let upcoming = data.repeat_upcoming(repeat.id, today);
                    return Reaction::Confirm(Confirm {
                        message: messages::confirm_delete_repeat(repeat, upcoming),
                        command: Command::DeleteRepeat(repeat.clone()),
                    });
                }
            }
            _ => return Reaction::Ignored,
        }
        Reaction::Handled
    }

    /// Keeps the selections inside tables of `bills` and `repeats` rows.
    pub fn clamp(&mut self, bills: usize, repeats: usize) {
        self.selected = self.selected.min(bills.saturating_sub(1));
        self.repeat_selected = self.repeat_selected.min(repeats.saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use txn_core::BillId;

    use super::*;
    use crate::test_support::{ch, ctrl, data, key, rent_repeat, spotify, today};

    mod repeats {
        use txn_core::{Money, RepeatId, SortDirection};

        use super::*;

        fn with_repeats() -> Snapshot {
            let mut data = data();
            let mut gym = rent_repeat();
            gym.id = RepeatId(5);
            gym.memo = "Gym".into();
            gym.amount = Money::from_cents(99_999);
            data.repeats = vec![rent_repeat(), gym];
            data
        }

        fn on_repeats() -> BillsPage {
            BillsPage {
                focus: BillsFocus::Repeats,
                ..BillsPage::default()
            }
        }

        fn memos(page: &BillsPage, data: &Snapshot) -> Vec<String> {
            page.repeat_rows(data, today())
                .iter()
                .map(|r| r.memo.clone())
                .collect()
        }

        #[test]
        fn tab_moves_to_the_repeats() {
            let mut page = BillsPage::default();
            page.handle_key(&key(KeyCode::Tab), &with_repeats(), today());
            assert_eq!(page.focus, BillsFocus::Repeats);
        }

        #[test]
        fn tab_again_returns_to_the_bills() {
            let mut page = on_repeats();
            page.handle_key(&key(KeyCode::Tab), &with_repeats(), today());
            assert_eq!(page.focus, BillsFocus::Bills);
        }

        #[test]
        fn shift_tab_also_switches() {
            let mut page = BillsPage::default();
            page.handle_key(&key(KeyCode::BackTab), &with_repeats(), today());
            assert_eq!(page.focus, BillsFocus::Repeats);
        }

        #[test]
        fn tab_inside_a_form_moves_between_its_fields() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('n'), &data(), today());
            page.handle_key(&key(KeyCode::Tab), &data(), today());
            assert_eq!(page.focus, BillsFocus::Bills);
        }

        #[test]
        fn rows_default_to_memo_ascending() {
            assert_eq!(
                memos(&BillsPage::default(), &with_repeats()),
                ["Gym", "Rent"]
            );
        }

        #[test]
        fn s_on_memo_flips_to_descending() {
            let mut page = on_repeats();
            page.handle_key(&ch('s'), &with_repeats(), today());
            assert_eq!(page.repeat_view.direction, SortDirection::Descending);
        }

        #[test]
        fn right_then_s_sorts_by_amount() {
            let data = with_repeats();
            let mut page = on_repeats();
            page.handle_key(&key(KeyCode::Right), &data, today());
            page.handle_key(&ch('s'), &data, today());
            assert_eq!(memos(&page, &data), ["Rent", "Gym"]);
        }

        #[test]
        fn down_moves_the_repeat_selection_only() {
            let mut page = on_repeats();
            page.handle_key(&key(KeyCode::Down), &with_repeats(), today());
            assert_eq!((page.repeat_selected, page.selected), (1, 0));
        }

        #[test]
        fn e_edits_the_sorted_row() {
            let mut page = on_repeats();
            page.handle_key(&ch('e'), &with_repeats(), today());
            assert_eq!(page.repeat_editor.map(|e| e.editing), Some(RepeatId(5)));
        }

        #[test]
        fn enter_edits_too() {
            let mut page = on_repeats();
            page.handle_key(&key(KeyCode::Enter), &with_repeats(), today());
            assert!(page.repeat_editor.is_some());
        }

        #[test]
        fn n_does_nothing_here() {
            let mut page = on_repeats();
            let reaction = page.handle_key(&ch('n'), &with_repeats(), today());
            assert_eq!(
                (reaction, page.editor, page.repeat_editor),
                (Reaction::Ignored, None, None)
            );
        }

        #[test]
        fn d_asks_with_the_upcoming_count() {
            let mut data = with_repeats();
            let mut next = crate::test_support::transaction(
                60,
                crate::test_support::date(2026, 12, 1),
                "Gym",
                1,
                &crate::test_support::account(1, "Empower Checking", true),
                &crate::test_support::account(3, "Nat Grid", false),
            );
            next.repeat = Some(RepeatId(5));
            data.transactions.push(next);
            let gym = data.repeats[1].clone();
            let mut page = on_repeats();
            assert_eq!(
                page.handle_key(&ch('d'), &data, today()),
                Reaction::Confirm(Confirm {
                    message: messages::confirm_delete_repeat(&gym, 1),
                    command: Command::DeleteRepeat(gym),
                })
            );
        }

        #[test]
        fn d_with_no_repeats_is_handled_without_confirm() {
            let mut page = on_repeats();
            assert_eq!(
                page.handle_key(&ch('d'), &data(), today()),
                Reaction::Handled
            );
        }

        #[test]
        fn keys_go_to_the_open_form() {
            let mut page = on_repeats();
            page.handle_key(&ch('e'), &with_repeats(), today());
            page.handle_key(&ch('x'), &with_repeats(), today());
            assert_eq!(page.repeat_editor.map(|e| e.form.memo), Some("Gymx".into()));
        }

        #[test]
        fn esc_closes_the_form() {
            let mut page = on_repeats();
            page.handle_key(&ch('e'), &with_repeats(), today());
            page.handle_key(&key(KeyCode::Esc), &with_repeats(), today());
            assert_eq!(page.repeat_editor, None);
        }

        #[test]
        fn ctrl_s_saves_the_edit() {
            let mut page = on_repeats();
            page.handle_key(&ch('e'), &with_repeats(), today());
            assert!(matches!(
                page.handle_key(&ctrl('s'), &with_repeats(), today()),
                Reaction::Run(Command::UpdateRepeat(RepeatId(5), _))
            ));
        }

        #[test]
        fn clamp_keeps_both_selections_in_range() {
            let mut page = BillsPage {
                selected: 4,
                repeat_selected: 4,
                ..BillsPage::default()
            };
            page.clamp(2, 0);
            assert_eq!((page.selected, page.repeat_selected), (1, 0));
        }
    }

    mod sorting {
        use txn_core::{Money, SortDirection};

        use super::*;

        /// The fixture's Spotify bill plus an "Amazon" bill.
        fn two_bills() -> Snapshot {
            let mut data = data();
            let mut amazon = spotify();
            amazon.id = BillId(8);
            amazon.memo = "Amazon".into();
            amazon.amount = Money::from_cents(99_999);
            data.bills.push(amazon);
            data
        }

        fn memos(page: &BillsPage, data: &Snapshot) -> Vec<String> {
            page.rows(data).iter().map(|b| b.memo.clone()).collect()
        }

        #[test]
        fn rows_default_to_memo_ascending() {
            let data = two_bills();
            assert_eq!(memos(&BillsPage::default(), &data), ["Amazon", "Spotify"]);
        }

        #[test]
        fn s_on_memo_flips_to_descending() {
            let data = two_bills();
            let mut page = BillsPage::default();
            page.handle_key(&ch('s'), &data, today());
            assert_eq!(page.view.direction, SortDirection::Descending);
        }

        #[test]
        fn right_then_s_sorts_by_amount() {
            let data = two_bills();
            let mut page = BillsPage::default();
            page.handle_key(&key(KeyCode::Right), &data, today());
            page.handle_key(&ch('s'), &data, today());
            assert_eq!(memos(&page, &data), ["Spotify", "Amazon"]);
        }

        #[test]
        fn edit_uses_the_sorted_row() {
            let data = two_bills();
            let mut page = BillsPage::default();
            page.handle_key(&ch('e'), &data, today());
            assert_eq!(page.editor.and_then(|e| e.editing), Some(BillId(8)));
        }
    }

    mod handle_key {
        use super::*;

        #[test]
        fn n_opens_blank_form() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('n'), &data(), today());
            assert_eq!(page.editor, Some(BillEditor::new()));
        }

        #[test]
        fn e_edits_selected_bill() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('e'), &data(), today());
            assert_eq!(page.editor.and_then(|e| e.editing), Some(BillId(7)));
        }

        #[test]
        fn enter_edits_selected_bill() {
            let mut page = BillsPage::default();
            page.handle_key(&key(KeyCode::Enter), &data(), today());
            assert!(page.editor.is_some());
        }

        #[test]
        fn d_asks_to_confirm_delete() {
            let mut page = BillsPage::default();
            assert_eq!(
                page.handle_key(&ch('d'), &data(), today()),
                Reaction::Confirm(Confirm {
                    message: "Delete bill \"Spotify\"?".into(),
                    command: Command::DeleteBill(spotify()),
                })
            );
        }

        #[test]
        fn d_with_no_bills_is_handled_without_confirm() {
            let mut page = BillsPage::default();
            assert_eq!(
                page.handle_key(&ch('d'), &Snapshot::default(), today()),
                Reaction::Handled
            );
        }

        #[test]
        fn q_without_form_is_ignored() {
            let mut page = BillsPage::default();
            assert_eq!(
                page.handle_key(&ch('q'), &data(), today()),
                Reaction::Ignored
            );
        }

        #[test]
        fn keys_go_to_open_form() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('n'), &data(), today());
            page.handle_key(&ch('q'), &data(), today());
            assert_eq!(page.editor.map(|e| e.form.memo), Some("q".into()));
        }

        #[test]
        fn esc_closes_form() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('n'), &data(), today());
            page.handle_key(&key(KeyCode::Esc), &data(), today());
            assert_eq!(page.editor, None);
        }

        #[test]
        fn ctrl_s_in_form_saves() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('e'), &data(), today());
            assert!(matches!(
                page.handle_key(&ctrl('s'), &data(), today()),
                Reaction::Run(Command::UpdateBill(..))
            ));
        }
    }
}
