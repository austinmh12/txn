//! Sorting and filtering for the transactions table.

use std::cmp::Ordering;

use chrono::NaiveDate;

use crate::model::{AccountId, CategoryId, Transaction};

/// A sortable column of the transactions table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortColumn {
    /// Transaction date.
    Date,
    /// Memo text.
    Memo,
    /// Amount.
    Amount,
    /// Category name.
    Category,
    /// Source account name.
    From,
    /// Destination account name.
    To,
}

impl SortColumn {
    /// Every column in display order.
    pub const ALL: [Self; 6] = [
        Self::Date,
        Self::Memo,
        Self::Amount,
        Self::Category,
        Self::From,
        Self::To,
    ];

    /// Column header text.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Date => "Date",
            Self::Memo => "Description",
            Self::Amount => "Amount",
            Self::Category => "Category",
            Self::From => "From",
            Self::To => "To",
        }
    }

    /// Direction used when the user first sorts by this column: newest
    /// dates first, everything else ascending.
    #[must_use]
    pub const fn default_direction(self) -> SortDirection {
        match self {
            Self::Date => SortDirection::Descending,
            _ => SortDirection::Ascending,
        }
    }
}

/// Sort order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortDirection {
    /// Smallest first.
    Ascending,
    /// Largest first.
    Descending,
}

impl SortDirection {
    /// The opposite direction.
    #[must_use]
    pub const fn flipped(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }

    /// Arrow shown next to the sorted column header.
    #[must_use]
    pub const fn indicator(self) -> &'static str {
        match self {
            Self::Ascending => "▲",
            Self::Descending => "▼",
        }
    }
}

/// Which transactions the table shows. Empty/`None` fields match everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransactionFilter {
    /// Case-insensitive text searched in memo, category, account names and amount.
    pub text: String,
    /// Only this category.
    pub category_id: Option<CategoryId>,
    /// Only transactions where this account is the source or destination.
    pub account_id: Option<AccountId>,
    /// Earliest date, inclusive.
    pub date_from: Option<NaiveDate>,
    /// Latest date, inclusive.
    pub date_to: Option<NaiveDate>,
}

impl TransactionFilter {
    /// Whether `txn` passes every set criterion.
    #[must_use]
    pub fn matches(&self, txn: &Transaction) -> bool {
        self.category_id.is_none_or(|id| txn.category.id == id)
            && self
                .account_id
                .is_none_or(|id| txn.from.id == id || txn.to.id == id)
            && self.date_from.is_none_or(|from| txn.date >= from)
            && self.date_to.is_none_or(|to| txn.date <= to)
            && self.matches_text(txn)
    }

    fn matches_text(&self, txn: &Transaction) -> bool {
        let needle = self.text.trim().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        let amount = txn.amount.to_input_string();
        [
            txn.memo.as_str(),
            txn.category.name.as_str(),
            txn.from.name.as_str(),
            txn.to.name.as_str(),
            amount.as_str(),
        ]
        .iter()
        .any(|field| field.to_lowercase().contains(&needle))
    }
}

/// Sort and filter state of the transactions table.
///
/// Defaults to date descending with no filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionView {
    /// Column the rows are ordered by.
    pub sort: SortColumn,
    /// Order direction.
    pub direction: SortDirection,
    /// Row filter.
    pub filter: TransactionFilter,
}

impl Default for TransactionView {
    fn default() -> Self {
        Self {
            sort: SortColumn::Date,
            direction: SortDirection::Descending,
            filter: TransactionFilter::default(),
        }
    }
}

impl TransactionView {
    /// Handles a click on a column header: the current column flips direction,
    /// a new column starts at its [`SortColumn::default_direction`].
    pub fn toggle_sort(&mut self, column: SortColumn) {
        if self.sort == column {
            self.direction = self.direction.flipped();
        } else {
            self.sort = column;
            self.direction = column.default_direction();
        }
    }

    /// Returns the matching transactions in display order.
    ///
    /// Ties are broken by newest id first so the order is stable.
    #[must_use]
    pub fn apply<'a>(&self, transactions: &'a [Transaction]) -> Vec<&'a Transaction> {
        let mut rows: Vec<&Transaction> = transactions
            .iter()
            .filter(|txn| self.filter.matches(txn))
            .collect();
        rows.sort_by(|a, b| {
            let primary = self.compare(a, b);
            let primary = match self.direction {
                SortDirection::Ascending => primary,
                SortDirection::Descending => primary.reverse(),
            };
            primary.then_with(|| b.id.cmp(&a.id))
        });
        rows
    }

    fn compare(&self, a: &Transaction, b: &Transaction) -> Ordering {
        match self.sort {
            SortColumn::Date => a.date.cmp(&b.date),
            SortColumn::Memo => compare_text(&a.memo, &b.memo),
            SortColumn::Amount => a.amount.cmp(&b.amount),
            SortColumn::Category => compare_text(&a.category.name, &b.category.name),
            SortColumn::From => compare_text(&a.from.name, &b.from.name),
            SortColumn::To => compare_text(&a.to.name, &b.to.name),
        }
    }
}

fn compare_text(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TransactionId;
    use crate::model::fixtures::{account, category, date, transaction};

    fn sample() -> Vec<Transaction> {
        let checking = account(1, "Empower Checking");
        let card = account(2, "Chase Credit Card");
        let grid = account(3, "Nat Grid");
        let wegmans = account(4, "Wegmans");
        let employer = account(5, "Employer");
        let mut grid_txn = transaction(1, date(2026, 11, 24), "Nat Grid", 20_082, &checking, &grid);
        grid_txn.category = category(2, "Utilities");
        let mut food = transaction(2, date(2026, 11, 28), "wegmans", 15_000, &card, &wegmans);
        food.category = category(3, "Groceries");
        let mut pay = transaction(
            3,
            date(2026, 11, 26),
            "Paycheck",
            140_000,
            &employer,
            &checking,
        );
        pay.category = category(4, "Paycheck");
        let same_day = transaction(4, date(2026, 11, 24), "ExpressVPN", 1295, &checking, &grid);
        vec![grid_txn, food, pay, same_day]
    }

    fn ids(rows: &[&Transaction]) -> Vec<i64> {
        rows.iter().map(|t| t.id.0).collect()
    }

    fn sorted(column: SortColumn, direction: SortDirection) -> Vec<i64> {
        let txns = sample();
        let view = TransactionView {
            sort: column,
            direction,
            ..TransactionView::default()
        };
        ids(&view.apply(&txns))
    }

    fn filtered(filter: TransactionFilter) -> Vec<i64> {
        let txns = sample();
        let view = TransactionView {
            filter,
            ..TransactionView::default()
        };
        ids(&view.apply(&txns))
    }

    mod apply_sorting {
        use super::*;

        #[test]
        fn default_is_date_descending_with_newest_id_breaking_ties() {
            assert_eq!(
                sorted(SortColumn::Date, SortDirection::Descending),
                [2, 3, 4, 1]
            );
        }

        #[test]
        fn date_ascending_still_breaks_ties_newest_first() {
            assert_eq!(
                sorted(SortColumn::Date, SortDirection::Ascending),
                [4, 1, 3, 2]
            );
        }

        #[test]
        fn memo_ignores_case() {
            assert_eq!(
                sorted(SortColumn::Memo, SortDirection::Ascending),
                [4, 1, 3, 2]
            );
        }

        #[test]
        fn amount_descending() {
            assert_eq!(
                sorted(SortColumn::Amount, SortDirection::Descending),
                [3, 1, 2, 4]
            );
        }

        #[test]
        fn category_ascending() {
            assert_eq!(
                sorted(SortColumn::Category, SortDirection::Ascending),
                [2, 4, 3, 1]
            );
        }

        #[test]
        fn from_ascending() {
            assert_eq!(
                sorted(SortColumn::From, SortDirection::Ascending),
                [2, 3, 4, 1]
            );
        }

        #[test]
        fn to_ascending() {
            assert_eq!(
                sorted(SortColumn::To, SortDirection::Ascending),
                [3, 4, 1, 2]
            );
        }
    }

    mod apply_filtering {
        use super::*;

        #[test]
        fn text_matches_memo_ignoring_case() {
            let filter = TransactionFilter {
                text: "WEG".into(),
                ..Default::default()
            };
            assert_eq!(filtered(filter), [2]);
        }

        #[test]
        fn text_matches_category_name() {
            let filter = TransactionFilter {
                text: "utilit".into(),
                ..Default::default()
            };
            assert_eq!(filtered(filter), [1]);
        }

        #[test]
        fn text_matches_account_name() {
            let filter = TransactionFilter {
                text: "chase".into(),
                ..Default::default()
            };
            assert_eq!(filtered(filter), [2]);
        }

        #[test]
        fn text_matches_amount() {
            let filter = TransactionFilter {
                text: "12.95".into(),
                ..Default::default()
            };
            assert_eq!(filtered(filter), [4]);
        }

        #[test]
        fn blank_text_matches_everything() {
            let filter = TransactionFilter {
                text: "  ".into(),
                ..Default::default()
            };
            assert_eq!(filtered(filter).len(), 4);
        }

        #[test]
        fn category_id() {
            let filter = TransactionFilter {
                category_id: Some(CategoryId(4)),
                ..Default::default()
            };
            assert_eq!(filtered(filter), [3]);
        }

        #[test]
        fn account_matches_either_side() {
            let filter = TransactionFilter {
                account_id: Some(AccountId(1)),
                ..Default::default()
            };
            assert_eq!(filtered(filter), [3, 4, 1]);
        }

        #[test]
        fn inclusive_date_range() {
            let filter = TransactionFilter {
                date_from: Some(date(2026, 11, 25)),
                date_to: Some(date(2026, 11, 26)),
                ..Default::default()
            };
            assert_eq!(filtered(filter), [3]);
        }

        #[test]
        fn criteria_combine_with_and() {
            let filter = TransactionFilter {
                text: "grid".into(),
                date_from: Some(date(2026, 11, 24)),
                account_id: Some(AccountId(1)),
                category_id: Some(CategoryId(2)),
                ..Default::default()
            };
            assert_eq!(filtered(filter), [1]);
        }
    }

    mod toggle_sort {
        use super::*;

        #[test]
        fn same_column_flips_direction() {
            let mut view = TransactionView::default();
            view.toggle_sort(SortColumn::Date);
            assert_eq!(view.direction, SortDirection::Ascending);
        }

        #[test]
        fn new_column_uses_its_default_direction() {
            let mut view = TransactionView::default();
            view.toggle_sort(SortColumn::Memo);
            assert_eq!(
                (view.sort, view.direction),
                (SortColumn::Memo, SortDirection::Ascending)
            );
        }
    }

    #[test]
    fn apply_borrows_without_cloning() {
        let txns = sample();
        let rows = TransactionView::default().apply(&txns);
        assert!(
            std::ptr::eq(rows[3], &raw const txns[0]),
            "row {:?}",
            rows[3].id
        );
    }

    #[test]
    fn transaction_id_is_displayable() {
        assert_eq!(TransactionId(5).to_string(), "5");
    }
}
