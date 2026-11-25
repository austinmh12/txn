//! Bills page: list of bills with a create/edit form.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::{Snapshot, messages};

use crate::command::Command;
use crate::editor::{BillEditor, FormEditor};
use crate::pages::move_selection;
use crate::reaction::{Confirm, Reaction};
use crate::text::is_plain;

/// State of the Bills page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BillsPage {
    /// Highlighted row of the table.
    pub selected: usize,
    /// Open create/edit form, if any.
    pub editor: Option<BillEditor>,
}

impl BillsPage {
    /// Handles a key: arrows move, `n` adds, `e`/Enter edits, `d`/Delete
    /// deletes; while the form is open keys go to the form.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        if let Some(editor) = &mut self.editor {
            let reaction = editor.handle_key(key, data);
            if reaction == Reaction::Cancel {
                self.editor = None;
                return Reaction::Handled;
            }
            return reaction;
        }
        if move_selection(&mut self.selected, data.bills.len(), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        let selected = data.bills.get(self.selected);
        match key.code {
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

    /// Keeps the selection inside a table of `len` rows.
    pub fn clamp(&mut self, len: usize) {
        self.selected = self.selected.min(len.saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use txn_core::BillId;

    use super::*;
    use crate::test_support::{ch, ctrl, data, key, spotify};

    mod handle_key {
        use super::*;

        #[test]
        fn n_opens_blank_form() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('n'), &data());
            assert_eq!(page.editor, Some(BillEditor::new()));
        }

        #[test]
        fn e_edits_selected_bill() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('e'), &data());
            assert_eq!(page.editor.and_then(|e| e.editing), Some(BillId(7)));
        }

        #[test]
        fn enter_edits_selected_bill() {
            let mut page = BillsPage::default();
            page.handle_key(&key(KeyCode::Enter), &data());
            assert!(page.editor.is_some());
        }

        #[test]
        fn d_asks_to_confirm_delete() {
            let mut page = BillsPage::default();
            assert_eq!(
                page.handle_key(&ch('d'), &data()),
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
                page.handle_key(&ch('d'), &Snapshot::default()),
                Reaction::Handled
            );
        }

        #[test]
        fn q_without_form_is_ignored() {
            let mut page = BillsPage::default();
            assert_eq!(page.handle_key(&ch('q'), &data()), Reaction::Ignored);
        }

        #[test]
        fn keys_go_to_open_form() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('n'), &data());
            page.handle_key(&ch('q'), &data());
            assert_eq!(page.editor.map(|e| e.form.memo), Some("q".into()));
        }

        #[test]
        fn esc_closes_form() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('n'), &data());
            page.handle_key(&key(KeyCode::Esc), &data());
            assert_eq!(page.editor, None);
        }

        #[test]
        fn ctrl_s_in_form_saves() {
            let mut page = BillsPage::default();
            page.handle_key(&ch('e'), &data());
            assert!(matches!(
                page.handle_key(&ctrl('s'), &data()),
                Reaction::Run(Command::UpdateBill(..))
            ));
        }
    }
}
