//! The Settings page's Undo… dialog: the recent bulk changes (restore
//! points), newest first. Enter on one asks to confirm, `y` undoes it, `n`
//! or Esc goes back to the list.

use chrono::{DateTime, FixedOffset};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::messages;
use txn_core::undo::UndoPoint;

/// What a key did to the [`UndoDialog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoKey {
    /// Used (or ignored); the dialog stays open.
    Handled,
    /// Esc on the list: close the dialog.
    Close,
    /// `y` on the confirmation: undo this point.
    Submit(UndoPoint),
}

/// The open Undo… dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoDialog {
    /// The restore points, newest first.
    pub points: Vec<UndoPoint>,
    /// The highlighted point.
    pub selected: usize,
    /// Whether the selected point's confirmation is showing.
    pub confirming: bool,
    /// When the dialog was opened, in the user's time zone (for the times
    /// and the confirmation text).
    pub now: DateTime<FixedOffset>,
}

impl UndoDialog {
    /// A dialog listing `points` (newest first), opened at `now`.
    pub const fn new(points: Vec<UndoPoint>, now: DateTime<FixedOffset>) -> Self {
        Self {
            points,
            selected: 0,
            confirming: false,
            now,
        }
    }

    /// The highlighted point; `None` when the list is empty.
    pub fn current(&self) -> Option<&UndoPoint> {
        self.points.get(self.selected)
    }

    /// The row for `point`: `label · 3:42 PM · 2 changes since`.
    pub fn row_text(&self, point: &UndoPoint) -> String {
        let mut text = format!("{} · {}", point.label, messages::undo_time(point, self.now));
        if let Some(since) = messages::changes_since(point) {
            text.push_str(" · ");
            text.push_str(&since);
        }
        text
    }

    /// The confirmation for the highlighted point while confirming.
    pub fn confirm_text(&self) -> Option<String> {
        self.confirming
            .then(|| self.current())
            .flatten()
            .map(|point| messages::confirm_undo(point, self.now))
    }

    /// Handles a key: on the list ↑↓/Home/End choose, Enter asks to
    /// confirm, Esc closes; on the confirmation `y` undoes, `n`/Esc goes
    /// back. Every other key is swallowed.
    pub fn handle_key(&mut self, key: &KeyEvent) -> UndoKey {
        if self.confirming {
            return self.handle_confirm_key(key);
        }
        let last = self.points.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => return UndoKey::Close,
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = last,
            KeyCode::Enter => self.confirming = !self.points.is_empty(),
            _ => {}
        }
        UndoKey::Handled
    }

    fn handle_confirm_key(&mut self, key: &KeyEvent) -> UndoKey {
        match key.code {
            KeyCode::Char('y' | 'Y') => {
                if let Some(point) = self.current() {
                    return UndoKey::Submit(point.clone());
                }
            }
            KeyCode::Char('n' | 'N') | KeyCode::Esc => self.confirming = false,
            _ => {}
        }
        UndoKey::Handled
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use txn_core::undo::{UndoId, UndoKind};

    use super::*;
    use crate::test_support::{ch, key};

    fn now() -> DateTime<FixedOffset> {
        FixedOffset::east_opt(0)
            .and_then(|zone| zone.with_ymd_and_hms(2026, 12, 14, 15, 0, 0).single())
            .expect("valid time")
    }

    fn point(id: i64, label: &str, changes_since: u64) -> UndoPoint {
        UndoPoint {
            id: UndoId(id),
            kind: UndoKind::MergeAccounts,
            label: label.to_owned(),
            created_at: now().to_utc(),
            changes_since,
        }
    }

    fn dialog() -> UndoDialog {
        UndoDialog::new(vec![point(2, "Newer", 0), point(1, "Older", 3)], now())
    }

    #[test]
    fn down_selects_the_older_point() {
        let mut dialog = dialog();
        dialog.handle_key(&key(KeyCode::Down));
        assert_eq!(dialog.current().map(|p| p.id), Some(UndoId(1)));
    }

    #[test]
    fn down_stops_at_the_last_point() {
        let mut dialog = dialog();
        for _ in 0..5 {
            dialog.handle_key(&key(KeyCode::Down));
        }
        assert_eq!(dialog.selected, 1);
    }

    #[test]
    fn up_stops_at_the_first_point() {
        let mut dialog = dialog();
        dialog.handle_key(&key(KeyCode::Up));
        assert_eq!(dialog.selected, 0);
    }

    #[test]
    fn enter_asks_to_confirm() {
        let mut dialog = dialog();
        dialog.handle_key(&key(KeyCode::Enter));
        assert!(dialog.confirming);
    }

    #[test]
    fn enter_on_an_empty_list_does_nothing() {
        let mut dialog = UndoDialog::new(vec![], now());
        dialog.handle_key(&key(KeyCode::Enter));
        assert!(!dialog.confirming);
    }

    #[test]
    fn confirmation_uses_the_core_text() {
        let mut dialog = dialog();
        dialog.handle_key(&key(KeyCode::Enter));
        assert_eq!(
            dialog.confirm_text(),
            Some(messages::confirm_undo(&point(2, "Newer", 0), now()))
        );
    }

    #[test]
    fn y_undoes_the_selected_point() {
        let mut dialog = dialog();
        dialog.handle_key(&key(KeyCode::Down));
        dialog.handle_key(&key(KeyCode::Enter));
        assert_eq!(
            dialog.handle_key(&ch('y')),
            UndoKey::Submit(point(1, "Older", 3))
        );
    }

    #[test]
    fn enter_on_the_confirmation_does_not_undo() {
        let mut dialog = dialog();
        dialog.handle_key(&key(KeyCode::Enter));
        assert_eq!(dialog.handle_key(&key(KeyCode::Enter)), UndoKey::Handled);
    }

    #[test]
    fn n_goes_back_to_the_list() {
        let mut dialog = dialog();
        dialog.handle_key(&key(KeyCode::Enter));
        dialog.handle_key(&ch('n'));
        assert!(!dialog.confirming);
    }

    #[test]
    fn esc_on_the_confirmation_keeps_the_dialog_open() {
        let mut dialog = dialog();
        dialog.handle_key(&key(KeyCode::Enter));
        assert_eq!(dialog.handle_key(&key(KeyCode::Esc)), UndoKey::Handled);
    }

    #[test]
    fn esc_on_the_list_closes() {
        assert_eq!(dialog().handle_key(&key(KeyCode::Esc)), UndoKey::Close);
    }

    #[test]
    fn q_is_swallowed() {
        assert_eq!(dialog().handle_key(&ch('q')), UndoKey::Handled);
    }

    #[test]
    fn rows_show_the_time_and_changes_since() {
        let dialog = dialog();
        assert_eq!(
            dialog.row_text(&dialog.points[1]),
            "Older · 3:00 PM · 3 changes since"
        );
    }

    #[test]
    fn rows_without_later_changes_leave_that_out() {
        let dialog = dialog();
        assert_eq!(dialog.row_text(&dialog.points[0]), "Newer · 3:00 PM");
    }
}
