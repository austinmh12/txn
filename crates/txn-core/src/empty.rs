//! What an empty table, list or panel says, and where to go next. Pure and
//! wasm-safe, so all three interfaces read the same.
//!
//! Two kinds of empty everywhere:
//! - **Nothing at all**: the text says what to do and [`EmptyState::pages`]
//!   lists the pages to do it on (desktop and web: one
//!   [`messages::go_to_page`] button each; terminal:
//!   [`messages::go_to_page_key`] with the page's key).
//! - **A filter hides everything**: `"No … match the filter"` and no pages;
//!   the interface shows its own clear-filter key or button beside it.
//!
//! Call a function only when the list you draw is empty; it looks at the
//! data to tell the two kinds apart.

use crate::messages;
use crate::settings::StartPage;
use crate::snapshot::Snapshot;

/// The text and next-step pages of an empty table, list or panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyState {
    /// What to show in place of the rows.
    pub text: &'static str,
    /// Pages that fix it, in button order; empty when there is nothing to
    /// go and do (a filter hides the rows, or the note is only a fact).
    pub pages: &'static [StartPage],
}

impl EmptyState {
    /// A note with links to `pages`.
    #[must_use]
    pub const fn new(text: &'static str, pages: &'static [StartPage]) -> Self {
        Self { text, pages }
    }

    /// A note with no page links.
    #[must_use]
    pub const fn note(text: &'static str) -> Self {
        Self { text, pages: &[] }
    }
}

/// No transactions at all → Entry and Import.
const TRANSACTIONS_YET: EmptyState = EmptyState::new(
    messages::NO_TRANSACTIONS_YET,
    &[StartPage::Entry, StartPage::Import],
);

/// No accounts at all → Entry (an account is made by naming it there).
const ACCOUNTS_YET: EmptyState = EmptyState::new(messages::NO_ACCOUNTS_YET, &[StartPage::Entry]);

/// Transactions page with no rows shown: no transactions at all (→ Entry,
/// Import), or the filter hides them all (no pages).
#[must_use]
pub fn transactions(snapshot: &Snapshot) -> EmptyState {
    if snapshot.transactions.is_empty() {
        TRANSACTIONS_YET
    } else {
        EmptyState::note(messages::NO_TRANSACTIONS_MATCH)
    }
}

/// Accounts page's account list with no rows shown: no accounts at all (→
/// Entry), or the filter (or hiding untracked ones) hides them all.
#[must_use]
pub fn accounts(snapshot: &Snapshot) -> EmptyState {
    if snapshot.accounts.is_empty() {
        ACCOUNTS_YET
    } else {
        EmptyState::note(messages::NO_ACCOUNTS_MATCH)
    }
}

/// A balances table with no account rows: Entry's Balances panel,
/// Lookahead, the Summary page's Balances table. No accounts at all (→
/// Entry), or none tracked (→ Accounts).
#[must_use]
pub fn tracked_accounts(snapshot: &Snapshot) -> EmptyState {
    if snapshot.accounts.is_empty() {
        ACCOUNTS_YET
    } else {
        EmptyState::new(messages::NO_TRACKED_ACCOUNTS, &[StartPage::Accounts])
    }
}

/// Accounts page's Balances by Day grid with no rows: no transactions (→
/// Entry, Import), otherwise as [`tracked_accounts`].
#[must_use]
pub fn balances_by_day(snapshot: &Snapshot) -> EmptyState {
    if snapshot.transactions.is_empty() {
        TRANSACTIONS_YET
    } else {
        tracked_accounts(snapshot)
    }
}

/// Summary page's per-category (or per-account) tables with no lines: no
/// transactions (→ Entry, Import), or nothing in them to show (no pages).
#[must_use]
pub fn details(snapshot: &Snapshot) -> EmptyState {
    if snapshot.transactions.is_empty() {
        TRANSACTIONS_YET
    } else {
        EmptyState::note(messages::NOTHING_TO_DETAIL)
    }
}

/// Summary page's chart with no accounts plotted: no accounts or none
/// tracked as [`tracked_accounts`], otherwise `not_charted`, the
/// interface's own how-to-plot note ([`messages::NOT_CHARTED_KEYS`],
/// [`messages::NOT_CHARTED_TICK`] or [`messages::NOT_CHARTED_SWATCHES`]).
#[must_use]
pub fn chart(snapshot: &Snapshot, not_charted: &'static str) -> EmptyState {
    if snapshot.accounts.iter().any(|a| a.tracked) {
        EmptyState::note(not_charted)
    } else {
        tracked_accounts(snapshot)
    }
}

/// Summary page's Net worth chart with nothing to plot: no tracked account
/// (as [`tracked_accounts`]), otherwise no transactions (→ Entry, Import).
#[must_use]
pub fn net_worth(snapshot: &Snapshot) -> EmptyState {
    if snapshot.accounts.iter().any(|a| a.tracked) {
        TRANSACTIONS_YET
    } else {
        tracked_accounts(snapshot)
    }
}

/// Categories page's list with no rows shown. The built-in categories
/// always exist, so only a filter can empty it.
#[must_use]
pub const fn categories() -> EmptyState {
    EmptyState::note(messages::NO_CATEGORIES_MATCH)
}

/// Categories page's note under the list when the user has only the
/// built-in "Other" and "Start" (→ Entry, where typing a new category name
/// makes one); `None` once there is another.
#[must_use]
pub fn own_categories(snapshot: &Snapshot) -> Option<EmptyState> {
    snapshot
        .categories
        .iter()
        .all(|c| c.is_other() || c.is_start())
        .then_some(EmptyState::new(
            messages::NO_CATEGORIES_YET,
            &[StartPage::Entry],
        ))
}

/// Repeats page with no repeats (→ Entry).
#[must_use]
pub const fn repeats() -> EmptyState {
    EmptyState::new(messages::NO_REPEATS_YET, &[StartPage::Entry])
}

/// Summary page's Budgets panel when the user has no budgets at all (no
/// entry with an amount above zero): show the panel (foldable like the
/// rest) with this text (→ Categories). `None` when budgets exist: then
/// the panel is [`Snapshot::budgets_panel`], hidden in a month none
/// applies to.
#[must_use]
pub fn budgets(snapshot: &Snapshot) -> Option<EmptyState> {
    (!snapshot.budgets.iter().any(|b| b.amount.is_positive())).then_some(EmptyState::new(
        messages::NO_BUDGETS_YET,
        &[StartPage::Categories],
    ))
}

/// Entry page's list of the form date's transactions when empty.
#[must_use]
pub const fn on_date() -> EmptyState {
    EmptyState::note(messages::NOTHING_ON_DATE)
}

/// Entry page's Upcoming list when empty.
#[must_use]
pub const fn upcoming() -> EmptyState {
    EmptyState::note(messages::NOTHING_UPCOMING)
}

/// Import page's preview before a file's rows are loaded.
#[must_use]
pub const fn import_not_loaded() -> EmptyState {
    EmptyState::note(messages::IMPORT_NOT_LOADED)
}

/// Import page's preview when the file has no rows after the header and
/// skipped rows.
#[must_use]
pub const fn import_no_rows() -> EmptyState {
    EmptyState::note(messages::IMPORT_NO_ROWS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, budget, category, date, transaction};
    use crate::model::{Account, OTHER_CATEGORY, START_CATEGORY};

    fn untracked(id: i64, name: &str) -> Account {
        Account {
            tracked: false,
            ..account(id, name)
        }
    }

    fn with_accounts(accounts: Vec<Account>) -> Snapshot {
        Snapshot {
            accounts,
            ..Snapshot::default()
        }
    }

    fn with_transaction() -> Snapshot {
        let checking = account(1, "Checking");
        let shop = untracked(2, "Shop");
        Snapshot {
            transactions: vec![transaction(
                1,
                date(2026, 1, 2),
                "Groceries",
                5_000,
                &checking,
                &shop,
            )],
            accounts: vec![checking, shop],
            ..Snapshot::default()
        }
    }

    fn builtins() -> Vec<crate::model::Category> {
        vec![category(1, OTHER_CATEGORY), category(2, START_CATEGORY)]
    }

    mod net_worth {
        use super::*;

        #[test]
        fn no_accounts_leads_to_entry() {
            assert_eq!(net_worth(&Snapshot::default()), ACCOUNTS_YET);
        }

        #[test]
        fn none_tracked_leads_to_accounts() {
            assert_eq!(
                net_worth(&with_accounts(vec![untracked(1, "Shop")])).pages,
                [StartPage::Accounts]
            );
        }

        #[test]
        fn tracked_without_transactions_leads_to_entry_and_import() {
            assert_eq!(
                net_worth(&with_accounts(vec![account(1, "Checking")])),
                TRANSACTIONS_YET
            );
        }
    }

    mod transactions {
        use super::*;

        #[test]
        fn none_at_all_leads_to_entry_and_import() {
            assert_eq!(
                transactions(&Snapshot::default()),
                EmptyState::new(
                    messages::NO_TRANSACTIONS_YET,
                    &[StartPage::Entry, StartPage::Import]
                )
            );
        }

        #[test]
        fn a_filter_hiding_them_has_no_pages() {
            assert_eq!(
                transactions(&with_transaction()),
                EmptyState::note(messages::NO_TRANSACTIONS_MATCH)
            );
        }
    }

    mod accounts {
        use super::*;

        #[test]
        fn none_at_all_leads_to_entry() {
            assert_eq!(
                accounts(&Snapshot::default()),
                EmptyState::new(messages::NO_ACCOUNTS_YET, &[StartPage::Entry])
            );
        }

        #[test]
        fn a_filter_hiding_them_has_no_pages() {
            assert_eq!(
                accounts(&with_accounts(vec![untracked(1, "Shop")])),
                EmptyState::note(messages::NO_ACCOUNTS_MATCH)
            );
        }
    }

    mod tracked_accounts {
        use super::*;

        #[test]
        fn no_accounts_leads_to_entry() {
            assert_eq!(
                tracked_accounts(&Snapshot::default()).pages,
                &[StartPage::Entry]
            );
        }

        #[test]
        fn only_untracked_ones_lead_to_accounts() {
            assert_eq!(
                tracked_accounts(&with_accounts(vec![untracked(1, "Shop")])),
                EmptyState::new(messages::NO_TRACKED_ACCOUNTS, &[StartPage::Accounts])
            );
        }
    }

    mod balances_by_day {
        use super::*;

        #[test]
        fn no_transactions_leads_to_entry_and_import() {
            assert_eq!(
                balances_by_day(&with_accounts(vec![account(1, "Checking")])),
                transactions(&Snapshot::default())
            );
        }

        #[test]
        fn transactions_without_tracked_accounts_lead_to_accounts() {
            let mut snapshot = with_transaction();
            snapshot.accounts.iter_mut().for_each(|a| a.tracked = false);
            assert_eq!(balances_by_day(&snapshot).pages, &[StartPage::Accounts]);
        }
    }

    mod details {
        use super::*;

        #[test]
        fn no_transactions_leads_to_entry_and_import() {
            assert_eq!(
                details(&Snapshot::default()).pages,
                &[StartPage::Entry, StartPage::Import]
            );
        }

        #[test]
        fn nothing_to_show_has_no_pages() {
            assert_eq!(
                details(&with_transaction()),
                EmptyState::note(messages::NOTHING_TO_DETAIL)
            );
        }
    }

    mod chart {
        use super::*;

        #[test]
        fn a_tracked_account_gives_the_interfaces_note() {
            assert_eq!(
                chart(&with_transaction(), messages::NOT_CHARTED_KEYS),
                EmptyState::note(messages::NOT_CHARTED_KEYS)
            );
        }

        #[test]
        fn no_tracked_account_leads_to_accounts() {
            assert_eq!(
                chart(
                    &with_accounts(vec![untracked(1, "Shop")]),
                    messages::NOT_CHARTED_TICK
                ),
                EmptyState::new(messages::NO_TRACKED_ACCOUNTS, &[StartPage::Accounts])
            );
        }
    }

    mod categories {
        use super::*;

        #[test]
        fn an_empty_list_is_a_filter() {
            assert_eq!(
                categories(),
                EmptyState::note(messages::NO_CATEGORIES_MATCH)
            );
        }

        #[test]
        fn only_the_built_ins_lead_to_entry() {
            let snapshot = Snapshot {
                categories: builtins(),
                ..Snapshot::default()
            };
            assert_eq!(
                own_categories(&snapshot),
                Some(EmptyState::new(
                    messages::NO_CATEGORIES_YET,
                    &[StartPage::Entry]
                ))
            );
        }

        #[test]
        fn an_own_category_needs_no_note() {
            let mut categories = builtins();
            categories.push(category(3, "Food"));
            let snapshot = Snapshot {
                categories,
                ..Snapshot::default()
            };
            assert_eq!(own_categories(&snapshot), None);
        }
    }

    mod budgets {
        use super::*;

        fn with_budget(cents: i64) -> Snapshot {
            Snapshot {
                budgets: vec![budget(1, &category(3, "Food"), date(2026, 1, 1), cents)],
                ..Snapshot::default()
            }
        }

        #[test]
        fn none_at_all_leads_to_categories() {
            assert_eq!(
                budgets(&Snapshot::default()),
                Some(EmptyState::new(
                    messages::NO_BUDGETS_YET,
                    &[StartPage::Categories]
                ))
            );
        }

        #[test]
        fn only_removed_ones_count_as_none() {
            assert!(budgets(&with_budget(0)).is_some());
        }

        #[test]
        fn a_budget_hides_the_note() {
            assert_eq!(budgets(&with_budget(20_000)), None);
        }
    }

    mod notes {
        use super::*;

        #[test]
        fn repeats_lead_to_entry() {
            assert_eq!(repeats().pages, &[StartPage::Entry]);
        }

        #[test]
        fn entry_lists_and_import_have_no_pages() {
            assert!(
                [on_date(), upcoming(), import_not_loaded(), import_no_rows()]
                    .iter()
                    .all(|state| state.pages.is_empty())
            );
        }
    }
}
