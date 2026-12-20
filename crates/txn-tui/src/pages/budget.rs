//! The Categories page's Budget dialog: Amount, From month, Save and the
//! category's (or group's) budget history with a Remove per entry.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::budgets::{BudgetForm, BudgetHistoryLine, BudgetTarget};
use txn_core::{Category, CategoryGroup, Snapshot, messages};

use crate::command::Command;
use crate::reaction::Reaction;
use crate::text::{edit_text, is_plain};

/// What has the focus in the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetFocus {
    /// The Amount text box.
    Amount,
    /// The From month picker.
    Month,
    /// The Save button.
    Save,
    /// The Remove button of this history line (0 is the oldest).
    Entry(usize),
}

/// What the dialog budgets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Budgeted {
    /// A category.
    Category(Category),
    /// A category group.
    Group(CategoryGroup),
}

/// State of the Budget dialog of one category or group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetDialog {
    /// The category or group being budgeted.
    pub budgeted: Budgeted,
    /// Amount and From month as typed.
    pub form: BudgetForm,
    /// The focused control.
    pub focus: BudgetFocus,
}

impl BudgetDialog {
    /// Opens the dialog on this month's budget of `category`.
    pub fn new(category: Category, data: &Snapshot, today: NaiveDate) -> Self {
        let form = BudgetForm::new(category.id, &data.budgets, today);
        Self {
            budgeted: Budgeted::Category(category),
            form,
            focus: BudgetFocus::Amount,
        }
    }

    /// Opens the dialog on this month's budget of `group`.
    pub fn for_group(group: CategoryGroup, data: &Snapshot, today: NaiveDate) -> Self {
        let form = BudgetForm::for_group(group.id, &data.group_budgets, today);
        Self {
            budgeted: Budgeted::Group(group),
            form,
            focus: BudgetFocus::Amount,
        }
    }

    /// The dialog's title.
    pub fn title(&self) -> String {
        match &self.budgeted {
            Budgeted::Category(category) => messages::budget_title(&category.name),
            Budgeted::Group(group) => messages::group_budget_title(&group.name),
        }
    }

    /// The history lines, oldest first.
    pub fn history(&self, data: &Snapshot) -> Vec<BudgetHistoryLine> {
        self.form.history(data.budget_book())
    }

    /// The controls in Tab order for a history of `entries` lines.
    fn order(entries: usize) -> Vec<BudgetFocus> {
        [BudgetFocus::Amount, BudgetFocus::Month, BudgetFocus::Save]
            .into_iter()
            .chain((0..entries).map(BudgetFocus::Entry))
            .collect()
    }

    /// Keeps a focused history line in range after the data changed.
    pub fn clamp(&mut self, data: &Snapshot) {
        let entries = self.history(data).len();
        if let BudgetFocus::Entry(i) = self.focus {
            self.focus = match entries {
                0 => BudgetFocus::Save,
                n => BudgetFocus::Entry(i.min(n - 1)),
            };
        }
    }

    fn step(&mut self, data: &Snapshot, forward: bool) {
        let order = Self::order(self.history(data).len());
        let at = order.iter().position(|f| *f == self.focus).unwrap_or(0);
        let next = if forward {
            (at + 1) % order.len()
        } else {
            (at + order.len() - 1) % order.len()
        };
        self.focus = order[next];
    }

    /// Handles a key. Tab/Shift-Tab and ↑↓ move between controls; typing
    /// goes to Amount; ←→ change the month and `[`/`]` the year on From
    /// month; Enter or Ctrl+S saves (Enter or Delete on a history line
    /// removes it);
    /// Esc closes ([`Reaction::Cancel`]). Every key is swallowed.
    pub fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        self.clamp(data);
        if key.code == KeyCode::Esc {
            return Reaction::Cancel;
        }
        if key.code == KeyCode::Char('s') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return self.save();
        }
        if let (BudgetFocus::Entry(i), KeyCode::Delete) = (self.focus, key.code) {
            return self.remove(data, i);
        }
        match key.code {
            KeyCode::Tab | KeyCode::Down => self.step(data, true),
            KeyCode::BackTab | KeyCode::Up => self.step(data, false),
            KeyCode::Enter => return self.enter(data),
            _ => self.edit(key),
        }
        Reaction::Handled
    }

    fn enter(&self, data: &Snapshot) -> Reaction {
        match self.focus {
            BudgetFocus::Entry(i) => self.remove(data, i),
            _ => self.save(),
        }
    }

    /// Edits the focused control with a non-navigation key.
    fn edit(&mut self, key: &KeyEvent) {
        match self.focus {
            BudgetFocus::Amount => {
                edit_text(&mut self.form.amount, key);
            }
            BudgetFocus::Month if is_plain(key) => match key.code {
                KeyCode::Left => self.form.month = self.form.month.previous(),
                KeyCode::Right => self.form.month = self.form.month.next(),
                KeyCode::Char(']') => self.form.month = self.form.month.add_years(1),
                KeyCode::Char('[') => self.form.month = self.form.month.add_years(-1),
                _ => {}
            },
            _ => {}
        }
    }

    /// The command that saves `change` for the budgeted category or group.
    fn command(&self, change: txn_core::api::BudgetChange) -> Command {
        debug_assert!(matches!(
            (&self.budgeted, self.form.target),
            (Budgeted::Category(_), BudgetTarget::Category(_))
                | (Budgeted::Group(_), BudgetTarget::Group(_))
        ));
        match &self.budgeted {
            Budgeted::Category(category) => Command::SetBudget {
                category: category.clone(),
                change,
            },
            Budgeted::Group(group) => Command::SetGroupBudget {
                group: group.clone(),
                change,
            },
        }
    }

    fn save(&self) -> Reaction {
        match self.form.to_change() {
            Ok(change) => Reaction::Run(self.command(change)),
            Err(error) => Reaction::Error(error.to_string()),
        }
    }

    fn remove(&self, data: &Snapshot, index: usize) -> Reaction {
        match self.history(data).into_iter().nth(index) {
            Some(entry) => Reaction::Run(self.command(entry.removal)),
            None => Reaction::Handled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{budget, category, ch, ctrl, data, key, today};
    use txn_core::Money;

    fn groceries_data() -> Snapshot {
        let mut snap = data();
        let g = category(2, "Groceries");
        snap.budgets = vec![
            budget(1, &g, 2026, 1, 50_000),
            budget(2, &g, 2026, 6, 60_000),
        ];
        snap
    }

    fn dialog(snap: &Snapshot) -> BudgetDialog {
        BudgetDialog::new(category(2, "Groceries"), snap, today())
    }

    #[test]
    fn opens_with_this_months_budget() {
        assert_eq!(dialog(&groceries_data()).form.amount, "600.00");
    }

    #[test]
    fn typing_goes_to_the_amount() {
        let snap = groceries_data();
        let mut d = dialog(&snap);
        d.handle_key(&ctrl('u'), &snap);
        d.handle_key(&ch('7'), &snap);
        assert_eq!(d.form.amount, "7");
    }

    #[test]
    fn enter_saves_the_amount_from_the_month() {
        let snap = groceries_data();
        let mut d = dialog(&snap);
        d.handle_key(&ctrl('u'), &snap);
        d.handle_key(&ch('7'), &snap);
        let Reaction::Run(Command::SetBudget { change, .. }) =
            d.handle_key(&key(KeyCode::Enter), &snap)
        else {
            panic!("expected SetBudget");
        };
        assert_eq!(
            (change.amount, change.from_month),
            (
                Some(Money::from_cents(700)),
                crate::test_support::date(2026, 11, 1)
            )
        );
    }

    #[test]
    fn blank_amount_saves_zero() {
        let snap = groceries_data();
        let mut d = dialog(&snap);
        d.handle_key(&ctrl('u'), &snap);
        let Reaction::Run(Command::SetBudget { change, .. }) = d.handle_key(&ctrl('s'), &snap)
        else {
            panic!("expected SetBudget");
        };
        assert_eq!(change.amount, Some(Money::ZERO));
    }

    #[test]
    fn bad_amount_is_an_error() {
        let snap = groceries_data();
        let mut d = dialog(&snap);
        d.handle_key(&ch('x'), &snap);
        assert_eq!(
            d.handle_key(&key(KeyCode::Enter), &snap),
            Reaction::Error(txn_core::messages::BUDGET_BAD_AMOUNT.into())
        );
    }

    #[test]
    fn arrows_on_the_month_change_it() {
        let snap = groceries_data();
        let mut d = dialog(&snap);
        d.handle_key(&key(KeyCode::Tab), &snap);
        d.handle_key(&key(KeyCode::Left), &snap);
        d.handle_key(&ch(']'), &snap);
        assert_eq!(d.form.month, txn_core::Month::new(2027, 10).unwrap());
    }

    #[test]
    fn q_is_typed_not_quit() {
        let snap = groceries_data();
        let mut d = dialog(&snap);
        assert_eq!(d.handle_key(&ch('q'), &snap), Reaction::Handled);
    }

    #[test]
    fn esc_cancels() {
        let snap = groceries_data();
        assert_eq!(
            dialog(&snap).handle_key(&key(KeyCode::Esc), &snap),
            Reaction::Cancel
        );
    }

    #[test]
    fn enter_on_a_history_line_removes_that_entry() {
        let snap = groceries_data();
        let mut d = dialog(&snap);
        for _ in 0..4 {
            d.handle_key(&key(KeyCode::Tab), &snap);
        }
        let Reaction::Run(Command::SetBudget { change, .. }) =
            d.handle_key(&key(KeyCode::Enter), &snap)
        else {
            panic!("expected SetBudget");
        };
        assert_eq!(
            (change.amount, change.from_month),
            (None, crate::test_support::date(2026, 6, 1))
        );
    }

    #[test]
    fn tab_wraps_back_to_the_amount() {
        let snap = groceries_data();
        let mut d = dialog(&snap);
        for _ in 0..5 {
            d.handle_key(&key(KeyCode::Tab), &snap);
        }
        assert_eq!(d.focus, BudgetFocus::Amount);
    }

    #[test]
    fn focus_leaves_a_removed_history_line() {
        let snap = groceries_data();
        let mut d = dialog(&snap);
        d.focus = BudgetFocus::Entry(1);
        d.clamp(&data());
        assert_eq!(d.focus, BudgetFocus::Save);
    }
}
