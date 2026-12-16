//! The Summary page's first-run checklist ("Getting started"): three steps
//! that tick themselves from the user's data. It shows while any step is
//! unfinished, until the user hides it for good
//! ([`UserSettings::checklist_hidden`]). Pure and wasm-safe.

use crate::messages;
use crate::settings::{StartPage, UserSettings};
use crate::snapshot::Snapshot;

/// One step of the checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepKind {
    /// "Add an account you track": done when any tracked account exists.
    Account,
    /// "Set its starting balance": done when any transaction is in the
    /// built-in "Start" category.
    StartingBalance,
    /// "Enter or import transactions": done when any transaction is in
    /// another category.
    Transactions,
}

impl StepKind {
    /// Every step, in checklist order.
    pub const ALL: [Self; 3] = [Self::Account, Self::StartingBalance, Self::Transactions];

    /// The step's title, e.g. `"Add an account you track"`.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Account => messages::CHECKLIST_ACCOUNT_TITLE,
            Self::StartingBalance => messages::CHECKLIST_START_TITLE,
            Self::Transactions => messages::CHECKLIST_TRANSACTIONS_TITLE,
        }
    }

    /// The sentence under the title explaining how to do it.
    #[must_use]
    pub const fn help(self) -> &'static str {
        match self {
            Self::Account => messages::CHECKLIST_ACCOUNT_HELP,
            Self::StartingBalance => messages::CHECKLIST_START_HELP,
            Self::Transactions => messages::CHECKLIST_TRANSACTIONS_HELP,
        }
    }

    /// The pages the step's buttons (terminal: page keys) lead to: Accounts;
    /// Entry; Entry and Import.
    #[must_use]
    pub const fn pages(self) -> &'static [StartPage] {
        match self {
            Self::Account => &[StartPage::Entry, StartPage::Accounts],
            Self::StartingBalance => &[StartPage::Entry],
            Self::Transactions => &[StartPage::Entry, StartPage::Import],
        }
    }

    /// Whether `snapshot`'s data finishes this step.
    fn is_done(self, snapshot: &Snapshot) -> bool {
        match self {
            Self::Account => snapshot.accounts.iter().any(|a| a.tracked),
            Self::StartingBalance => snapshot.transactions.iter().any(|t| t.category.is_start()),
            Self::Transactions => snapshot.transactions.iter().any(|t| !t.category.is_start()),
        }
    }
}

/// A step with its state and texts, ready to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// Which step.
    pub kind: StepKind,
    /// Whether the data already finishes it (draw it ticked).
    pub done: bool,
    /// [`StepKind::title`].
    pub title: &'static str,
    /// [`StepKind::help`].
    pub help: &'static str,
}

impl Step {
    /// [`StepKind::pages`].
    #[must_use]
    pub const fn pages(&self) -> &'static [StartPage] {
        self.kind.pages()
    }
}

/// The checklist's steps for some data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checklist {
    steps: [Step; 3],
}

impl Checklist {
    /// Ticks each step from `snapshot`.
    #[must_use]
    pub fn build(snapshot: &Snapshot) -> Self {
        Self {
            steps: StepKind::ALL.map(|kind| Step {
                kind,
                done: kind.is_done(snapshot),
                title: kind.title(),
                help: kind.help(),
            }),
        }
    }

    /// The steps, in order.
    #[must_use]
    pub const fn steps(&self) -> [Step; 3] {
        self.steps
    }

    /// Whether every step is done.
    #[must_use]
    pub fn all_done(&self) -> bool {
        self.steps.iter().all(|s| s.done)
    }

    /// How many steps are done.
    #[must_use]
    pub fn done_count(&self) -> usize {
        self.steps.iter().filter(|s| s.done).count()
    }

    /// `"1 of 3 done"` ([`messages::checklist_progress`]).
    #[must_use]
    pub fn progress(&self) -> String {
        messages::checklist_progress(self.done_count(), self.steps.len())
    }

    /// Whether the Summary page shows the checklist: some step is unfinished
    /// and the user hasn't hidden it.
    #[must_use]
    pub fn visible(snapshot: &Snapshot, settings: &UserSettings) -> bool {
        !settings.checklist_hidden && !Self::build(snapshot).all_done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, category, date, transaction};
    use crate::model::{Account, START_CATEGORY, Transaction};

    fn untracked(id: i64, name: &str) -> Account {
        Account {
            tracked: false,
            ..account(id, name)
        }
    }

    fn opening_balance() -> Transaction {
        let mut t = transaction(
            1,
            date(2026, 1, 1),
            "Opening",
            100_000,
            &untracked(9, "Opening Balance"),
            &account(1, "Checking"),
        );
        t.category = category(2, START_CATEGORY);
        t
    }

    fn groceries() -> Transaction {
        transaction(
            2,
            date(2026, 1, 2),
            "Groceries",
            5_000,
            &account(1, "Checking"),
            &untracked(8, "Shop"),
        )
    }

    fn done(snapshot: &Snapshot) -> [bool; 3] {
        Checklist::build(snapshot).steps().map(|s| s.done)
    }

    fn full() -> Snapshot {
        Snapshot {
            accounts: vec![account(1, "Checking"), untracked(9, "Opening Balance")],
            transactions: vec![groceries(), opening_balance()],
            ..Snapshot::default()
        }
    }

    mod steps {
        use super::*;

        #[test]
        fn none_are_done_without_data() {
            assert_eq!(done(&Snapshot::default()), [false; 3]);
        }

        #[test]
        fn an_untracked_account_does_not_count() {
            let snapshot = Snapshot {
                accounts: vec![untracked(9, "Opening Balance")],
                ..Snapshot::default()
            };
            assert_eq!(done(&snapshot), [false; 3]);
        }

        #[test]
        fn a_tracked_account_finishes_the_first() {
            let snapshot = Snapshot {
                accounts: vec![account(1, "Checking")],
                ..Snapshot::default()
            };
            assert_eq!(done(&snapshot), [true, false, false]);
        }

        #[test]
        fn a_start_transaction_finishes_the_second_only() {
            let snapshot = Snapshot {
                accounts: vec![account(1, "Checking"), untracked(9, "Opening Balance")],
                transactions: vec![opening_balance()],
                ..Snapshot::default()
            };
            assert_eq!(done(&snapshot), [true, true, false]);
        }

        #[test]
        fn another_transaction_finishes_the_third() {
            let snapshot = Snapshot {
                accounts: vec![account(1, "Checking")],
                transactions: vec![groceries()],
                ..Snapshot::default()
            };
            assert_eq!(done(&snapshot), [true, false, true]);
        }

        #[test]
        fn every_step_is_done_with_full_data() {
            assert!(Checklist::build(&full()).all_done());
        }

        #[test]
        fn are_in_order_with_their_texts() {
            assert_eq!(
                Checklist::build(&Snapshot::default())
                    .steps()
                    .map(|s| (s.kind, s.title)),
                [
                    (StepKind::Account, "Add an account you track"),
                    (StepKind::StartingBalance, "Set its starting balance"),
                    (StepKind::Transactions, "Enter or import transactions"),
                ]
            );
        }

        #[test]
        fn starting_balance_help_names_start_and_an_untracked_account() {
            let help = StepKind::StartingBalance.help();
            assert!(
                help.contains("\"Opening Balance\"") && help.contains("Start"),
                "{help}"
            );
        }

        #[test]
        fn lead_to_their_pages() {
            assert_eq!(
                StepKind::ALL.map(StepKind::pages),
                [
                    &[StartPage::Entry, StartPage::Accounts][..],
                    &[StartPage::Entry][..],
                    &[StartPage::Entry, StartPage::Import][..],
                ]
            );
        }

        #[test]
        fn progress_counts_the_done_ones() {
            let snapshot = Snapshot {
                accounts: vec![account(1, "Checking")],
                ..Snapshot::default()
            };
            assert_eq!(Checklist::build(&snapshot).progress(), "1 of 3 done");
        }
    }

    mod visible {
        use super::*;

        #[test]
        fn for_a_new_user() {
            assert!(Checklist::visible(
                &Snapshot::default(),
                &UserSettings::default()
            ));
        }

        #[test]
        fn not_once_hidden() {
            let hidden = UserSettings {
                checklist_hidden: true,
                ..UserSettings::default()
            };
            assert!(!Checklist::visible(&Snapshot::default(), &hidden));
        }

        #[test]
        fn while_a_step_is_unfinished() {
            let snapshot = Snapshot {
                accounts: vec![account(1, "Checking")],
                transactions: vec![groceries()],
                ..Snapshot::default()
            };
            assert!(Checklist::visible(&snapshot, &UserSettings::default()));
        }

        #[test]
        fn not_when_every_step_is_done() {
            assert!(!Checklist::visible(&full(), &UserSettings::default()));
        }
    }
}
