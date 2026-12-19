//! Repeats page: a table of repeats with an edit form and delete, and the
//! suggested repeats found in the history (make one a repeat or dismiss it).

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::{Repeat, RepeatColumn, RepeatSuggestion, RepeatView, Snapshot, messages};

use crate::command::Command;
use crate::editor::{FormEditor, RepeatEditor};
use crate::pages::move_selection;
use crate::reaction::{Confirm, Reaction};
use crate::text::is_plain;

/// Which list of the Repeats page takes the keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RepeatsFocus {
    /// The Repeats table.
    #[default]
    Table,
    /// The suggested repeats under it (only while there are some).
    Suggestions,
}

/// State of the Repeats page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepeatsPage {
    /// Highlighted row of the table.
    pub selected: usize,
    /// Open repeat edit form, if any.
    pub editor: Option<RepeatEditor>,
    /// Sort order; memo ascending by default.
    pub view: RepeatView,
    /// Index into [`RepeatColumn::ALL`] of the header chosen with ←/→.
    pub cursor: usize,
    /// Which list takes the keys; Tab switches while there are suggestions.
    pub focus: RepeatsFocus,
    /// Highlighted suggestion.
    pub suggestion: usize,
}

impl RepeatsPage {
    /// The repeats in display order on `today`.
    pub fn rows<'a>(&self, data: &'a Snapshot, today: NaiveDate) -> Vec<&'a Repeat> {
        self.view.apply(&data.repeats, today)
    }

    /// The column under the header cursor.
    pub fn cursor_column(&self) -> RepeatColumn {
        RepeatColumn::ALL[self.cursor % RepeatColumn::ALL.len()]
    }

    /// Whether the suggestions take the keys: they are focused and there
    /// are some on `today`.
    pub fn suggestions_focused(&self, data: &Snapshot, today: NaiveDate) -> bool {
        self.focus == RepeatsFocus::Suggestions && !data.repeat_suggestions(today).is_empty()
    }

    /// Handles a key: arrows move, ←/→ pick a header and `s` sorts by it,
    /// `e`/Enter edits and `d`/Delete deletes (with confirmation). New repeats
    /// are made on the Entry page. While there are suggestions Tab/Shift-Tab
    /// switch to them (see [`Self::handle_suggestion_key`]). While the form is
    /// open keys go to the form.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot, today: NaiveDate) -> Reaction {
        if let Some(editor) = &mut self.editor {
            let reaction = editor.handle_key(key, data);
            if reaction == Reaction::Cancel {
                self.editor = None;
                return Reaction::Handled;
            }
            return reaction;
        }
        let suggestions = data.repeat_suggestions(today);
        if !suggestions.is_empty() {
            if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) && is_plain(key) {
                self.focus = match self.focus {
                    RepeatsFocus::Table => RepeatsFocus::Suggestions,
                    RepeatsFocus::Suggestions => RepeatsFocus::Table,
                };
                return Reaction::Handled;
            }
            if self.focus == RepeatsFocus::Suggestions {
                return self.handle_suggestion_key(key, &suggestions);
            }
        }
        if move_selection(&mut self.selected, data.repeats.len(), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        let rows = self.rows(data, today);
        let selected = rows.get(self.selected).copied();
        let columns = RepeatColumn::ALL.len();
        match key.code {
            KeyCode::Left => self.cursor = (self.cursor + columns - 1) % columns,
            KeyCode::Right => self.cursor = (self.cursor + 1) % columns,
            KeyCode::Char('s') => {
                let column = self.cursor_column();
                self.view.toggle_sort(column);
            }
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some(repeat) = selected {
                    self.editor = Some(RepeatEditor::edit(repeat));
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

    /// Keys while the suggestions are focused: arrows move, `m`/Enter makes
    /// the selected one a repeat and `x` dismisses it.
    fn handle_suggestion_key(
        &mut self,
        key: &KeyEvent,
        suggestions: &[RepeatSuggestion],
    ) -> Reaction {
        if move_selection(&mut self.suggestion, suggestions.len(), key) {
            return Reaction::Handled;
        }
        if !is_plain(key) {
            return Reaction::Ignored;
        }
        let Some(selected) = suggestions.get(self.suggestion) else {
            return Reaction::Ignored;
        };
        match key.code {
            KeyCode::Char('m') | KeyCode::Enter => {
                Reaction::Run(Command::AcceptSuggestion(selected.clone()))
            }
            KeyCode::Char('x') => Reaction::Run(Command::DismissSuggestion(selected.clone())),
            _ => Reaction::Ignored,
        }
    }

    /// Keeps the suggestion selection inside a list of `suggestions`; with
    /// none left the table takes the keys again.
    pub fn clamp_suggestions(&mut self, suggestions: usize) {
        self.suggestion = self.suggestion.min(suggestions.saturating_sub(1));
        if suggestions == 0 {
            self.focus = RepeatsFocus::Table;
        }
    }

    /// Keeps the selection inside a table of `repeats` rows.
    pub fn clamp(&mut self, repeats: usize) {
        self.selected = self.selected.min(repeats.saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use txn_core::{Money, RepeatId, SortDirection};

    use super::*;
    use crate::test_support::{ch, ctrl, data, key, rent_repeat, today};

    fn with_repeats() -> Snapshot {
        let mut data = data();
        let mut gym = rent_repeat();
        gym.id = RepeatId(5);
        gym.memo = "Gym".into();
        gym.amount = Money::from_cents(99_999);
        data.repeats = vec![rent_repeat(), gym];
        data
    }

    fn memos(page: &RepeatsPage, data: &Snapshot) -> Vec<String> {
        page.rows(data, today())
            .iter()
            .map(|r| r.memo.clone())
            .collect()
    }

    #[test]
    fn tab_does_nothing() {
        let mut page = RepeatsPage::default();
        let reaction = page.handle_key(&key(KeyCode::Tab), &with_repeats(), today());
        assert_eq!(reaction, Reaction::Ignored);
    }

    #[test]
    fn rows_default_to_memo_ascending() {
        assert_eq!(
            memos(&RepeatsPage::default(), &with_repeats()),
            ["Gym", "Rent"]
        );
    }

    #[test]
    fn s_on_memo_flips_to_descending() {
        let mut page = RepeatsPage::default();
        page.handle_key(&ch('s'), &with_repeats(), today());
        assert_eq!(page.view.direction, SortDirection::Descending);
    }

    #[test]
    fn right_then_s_sorts_by_amount() {
        let data = with_repeats();
        let mut page = RepeatsPage::default();
        page.handle_key(&key(KeyCode::Right), &data, today());
        page.handle_key(&ch('s'), &data, today());
        assert_eq!(memos(&page, &data), ["Rent", "Gym"]);
    }

    #[test]
    fn down_moves_the_selection() {
        let mut page = RepeatsPage::default();
        page.handle_key(&key(KeyCode::Down), &with_repeats(), today());
        assert_eq!(page.selected, 1);
    }

    #[test]
    fn e_edits_the_sorted_row() {
        let mut page = RepeatsPage::default();
        page.handle_key(&ch('e'), &with_repeats(), today());
        assert_eq!(page.editor.map(|e| e.editing), Some(RepeatId(5)));
    }

    #[test]
    fn enter_edits_too() {
        let mut page = RepeatsPage::default();
        page.handle_key(&key(KeyCode::Enter), &with_repeats(), today());
        assert!(page.editor.is_some());
    }

    #[test]
    fn n_does_nothing_here() {
        let mut page = RepeatsPage::default();
        let reaction = page.handle_key(&ch('n'), &with_repeats(), today());
        assert_eq!((reaction, page.editor), (Reaction::Ignored, None));
    }

    #[test]
    fn q_without_form_is_ignored() {
        let mut page = RepeatsPage::default();
        assert_eq!(
            page.handle_key(&ch('q'), &with_repeats(), today()),
            Reaction::Ignored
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
        let mut page = RepeatsPage::default();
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
        let mut page = RepeatsPage::default();
        assert_eq!(
            page.handle_key(&ch('d'), &Snapshot::default(), today()),
            Reaction::Handled
        );
    }

    #[test]
    fn keys_go_to_the_open_form() {
        let mut page = RepeatsPage::default();
        page.handle_key(&ch('e'), &with_repeats(), today());
        page.handle_key(&ch('x'), &with_repeats(), today());
        assert_eq!(page.editor.map(|e| e.form.memo), Some("Gymx".into()));
    }

    #[test]
    fn esc_closes_the_form() {
        let mut page = RepeatsPage::default();
        page.handle_key(&ch('e'), &with_repeats(), today());
        page.handle_key(&key(KeyCode::Esc), &with_repeats(), today());
        assert_eq!(page.editor, None);
    }

    #[test]
    fn ctrl_s_saves_the_edit() {
        let mut page = RepeatsPage::default();
        page.handle_key(&ch('e'), &with_repeats(), today());
        assert!(matches!(
            page.handle_key(&ctrl('s'), &with_repeats(), today()),
            Reaction::Run(Command::UpdateRepeat(RepeatId(5), _))
        ));
    }

    #[test]
    fn clamp_keeps_the_selection_in_range() {
        let mut page = RepeatsPage {
            selected: 4,
            ..RepeatsPage::default()
        };
        page.clamp(2);
        assert_eq!(page.selected, 1);
    }

    mod suggestions {
        use super::*;
        use crate::test_support::{with_suggestion, with_suggestions};

        fn focused(data: &Snapshot) -> RepeatsPage {
            let mut page = RepeatsPage::default();
            page.handle_key(&key(KeyCode::Tab), data, today());
            page
        }

        fn first(data: &Snapshot) -> RepeatSuggestion {
            data.repeat_suggestions(today()).remove(0)
        }

        #[test]
        fn tab_focuses_the_suggestions_when_there_are_some() {
            assert_eq!(focused(&with_suggestion()).focus, RepeatsFocus::Suggestions);
        }

        #[test]
        fn tab_again_goes_back_to_the_table() {
            let data = with_suggestion();
            let mut page = focused(&data);
            page.handle_key(&key(KeyCode::Tab), &data, today());
            assert_eq!(page.focus, RepeatsFocus::Table);
        }

        #[test]
        fn shift_tab_switches_too() {
            let mut page = RepeatsPage::default();
            page.handle_key(&key(KeyCode::BackTab), &with_suggestion(), today());
            assert_eq!(page.focus, RepeatsFocus::Suggestions);
        }

        #[test]
        fn m_makes_the_selected_suggestion_a_repeat() {
            let data = with_suggestion();
            let mut page = focused(&data);
            assert_eq!(
                page.handle_key(&ch('m'), &data, today()),
                Reaction::Run(Command::AcceptSuggestion(first(&data)))
            );
        }

        #[test]
        fn enter_makes_it_a_repeat_too() {
            let data = with_suggestion();
            let mut page = focused(&data);
            assert_eq!(
                page.handle_key(&key(KeyCode::Enter), &data, today()),
                Reaction::Run(Command::AcceptSuggestion(first(&data)))
            );
        }

        #[test]
        fn x_dismisses_the_selected_suggestion() {
            let data = with_suggestion();
            let mut page = focused(&data);
            assert_eq!(
                page.handle_key(&ch('x'), &data, today()),
                Reaction::Run(Command::DismissSuggestion(first(&data)))
            );
        }

        #[test]
        fn down_selects_the_next_suggestion() {
            let data = with_suggestions();
            let mut page = focused(&data);
            page.handle_key(&key(KeyCode::Down), &data, today());
            let netflix = data.repeat_suggestions(today()).remove(1);
            assert_eq!(
                page.handle_key(&ch('m'), &data, today()),
                Reaction::Run(Command::AcceptSuggestion(netflix))
            );
        }

        #[test]
        fn down_in_the_suggestions_leaves_the_table_selection() {
            let data = with_suggestions();
            let mut page = focused(&data);
            page.handle_key(&key(KeyCode::Down), &data, today());
            assert_eq!((page.selected, page.suggestion), (0, 1));
        }

        #[test]
        fn d_in_the_suggestions_deletes_nothing() {
            let data = with_suggestion();
            let mut page = focused(&data);
            assert_eq!(page.handle_key(&ch('d'), &data, today()), Reaction::Ignored);
        }

        #[test]
        fn m_on_the_table_does_nothing() {
            let mut page = RepeatsPage::default();
            assert_eq!(
                page.handle_key(&ch('m'), &with_suggestion(), today()),
                Reaction::Ignored
            );
        }

        #[test]
        fn suggestion_keys_without_suggestions_go_to_the_table() {
            let mut page = RepeatsPage {
                focus: RepeatsFocus::Suggestions,
                ..RepeatsPage::default()
            };
            page.handle_key(&ch('e'), &with_repeats(), today());
            assert!(page.editor.is_some());
        }

        #[test]
        fn clamp_suggestions_keeps_the_selection_in_range() {
            let mut page = RepeatsPage {
                focus: RepeatsFocus::Suggestions,
                suggestion: 3,
                ..RepeatsPage::default()
            };
            page.clamp_suggestions(2);
            assert_eq!(
                (page.focus, page.suggestion),
                (RepeatsFocus::Suggestions, 1)
            );
        }

        #[test]
        fn clamp_suggestions_returns_to_the_table_when_none_are_left() {
            let mut page = RepeatsPage {
                focus: RepeatsFocus::Suggestions,
                ..RepeatsPage::default()
            };
            page.clamp_suggestions(0);
            assert_eq!(page.focus, RepeatsFocus::Table);
        }

        #[test]
        fn suggestions_focused_only_with_suggestions() {
            let page = RepeatsPage {
                focus: RepeatsFocus::Suggestions,
                ..RepeatsPage::default()
            };
            assert_eq!(
                (
                    page.suggestions_focused(&with_suggestion(), today()),
                    page.suggestions_focused(&with_repeats(), today())
                ),
                (true, false)
            );
        }
    }
}
