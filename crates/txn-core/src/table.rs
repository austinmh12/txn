//! Sorting and filtering for the transactions, bills and repeats tables.

use std::cmp::Ordering;

use chrono::NaiveDate;
use regex::{Regex, RegexBuilder};

use crate::model::{Account, AccountId, Bill, CategoryId, Repeat, Transaction};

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

/// Search text compiled once for filtering many rows.
///
/// The text is a regular expression matched anywhere in a field, ignoring
/// case (`^amazon` finds descriptions starting with "Amazon"). Text that is
/// not a valid expression, such as `(`, is searched for literally.
#[derive(Debug, Clone)]
pub struct TextSearch(Option<Regex>);

impl TextSearch {
    /// Compiles `text`; blank text matches everything.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let text = text.trim();
        if text.is_empty() {
            return Self(None);
        }
        let regex = case_insensitive(text).or_else(|_| case_insensitive(&regex::escape(text)));
        Self(regex.ok())
    }

    /// Whether `text` is read as a regular expression (rather than
    /// literally because it is not a valid one).
    #[must_use]
    pub fn is_pattern(text: &str) -> bool {
        text.trim().is_empty() || case_insensitive(text.trim()).is_ok()
    }

    /// Whether `field` contains a match.
    #[must_use]
    pub fn is_match(&self, field: &str) -> bool {
        self.0.as_ref().is_none_or(|regex| regex.is_match(field))
    }
}

fn case_insensitive(pattern: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(pattern).case_insensitive(true).build()
}

impl TransactionFilter {
    /// Whether `txn` passes every set criterion. Compiles the search text on
    /// every call; [`TransactionView::apply`] compiles it once.
    #[must_use]
    pub fn matches(&self, txn: &Transaction) -> bool {
        self.matches_with(&TextSearch::new(&self.text), txn)
    }

    /// Whether the search text is used as a regular expression; `false`
    /// when it is not a valid one and is searched for literally.
    #[must_use]
    pub fn text_is_pattern(&self) -> bool {
        TextSearch::is_pattern(&self.text)
    }

    fn matches_with(&self, search: &TextSearch, txn: &Transaction) -> bool {
        self.category_id.is_none_or(|id| txn.category.id == id)
            && self
                .account_id
                .is_none_or(|id| txn.from.id == id || txn.to.id == id)
            && self.date_from.is_none_or(|from| txn.date >= from)
            && self.date_to.is_none_or(|to| txn.date <= to)
            && Self::matches_text(search, txn)
    }

    fn matches_text(search: &TextSearch, txn: &Transaction) -> bool {
        let amount = txn.amount.to_input_string();
        [
            txn.memo.as_str(),
            txn.category.name.as_str(),
            txn.from.name.as_str(),
            txn.to.name.as_str(),
            amount.as_str(),
        ]
        .iter()
        .any(|field| search.is_match(field))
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
        let search = TextSearch::new(&self.filter.text);
        let mut rows: Vec<&Transaction> = transactions
            .iter()
            .filter(|txn| self.filter.matches_with(&search, txn))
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

/// A sortable column of the bills table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BillColumn {
    /// Memo that triggers the bill.
    Memo,
    /// Amount.
    Amount,
    /// Category name.
    Category,
    /// Source account name; bills without one sort first.
    From,
    /// Destination account name; bills without one sort first.
    To,
}

impl BillColumn {
    /// Every column in display order.
    pub const ALL: [Self; 5] = [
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
            Self::Memo => "Memo",
            Self::Amount => "Amount",
            Self::Category => "Category",
            Self::From => "From",
            Self::To => "To",
        }
    }
}

/// Sort state of the bills table; defaults to memo ascending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BillView {
    /// Column the rows are ordered by.
    pub sort: BillColumn,
    /// Order direction.
    pub direction: SortDirection,
}

impl Default for BillView {
    fn default() -> Self {
        Self {
            sort: BillColumn::Memo,
            direction: SortDirection::Ascending,
        }
    }
}

impl BillView {
    /// Handles a click on a column header: the current column flips
    /// direction, a new column starts ascending.
    pub fn toggle_sort(&mut self, column: BillColumn) {
        if self.sort == column {
            self.direction = self.direction.flipped();
        } else {
            self.sort = column;
            self.direction = SortDirection::Ascending;
        }
    }

    /// The bills in display order; ties are broken by memo, then id.
    #[must_use]
    pub fn apply<'a>(&self, bills: &'a [Bill]) -> Vec<&'a Bill> {
        let mut rows: Vec<&Bill> = bills.iter().collect();
        rows.sort_by(|a, b| {
            let primary = self.compare(a, b);
            let primary = match self.direction {
                SortDirection::Ascending => primary,
                SortDirection::Descending => primary.reverse(),
            };
            primary
                .then_with(|| compare_text(&a.memo, &b.memo))
                .then_with(|| a.id.cmp(&b.id))
        });
        rows
    }

    fn compare(self, a: &Bill, b: &Bill) -> Ordering {
        fn name(account: Option<&Account>) -> &str {
            account.map_or("", |a| a.name.as_str())
        }
        match self.sort {
            BillColumn::Memo => compare_text(&a.memo, &b.memo),
            BillColumn::Amount => a.amount.cmp(&b.amount),
            BillColumn::Category => compare_text(&a.category.name, &b.category.name),
            BillColumn::From => compare_text(name(a.from.as_ref()), name(b.from.as_ref())),
            BillColumn::To => compare_text(name(a.to.as_ref()), name(b.to.as_ref())),
        }
    }
}

/// A sortable column of the repeats table (Bills page).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepeatColumn {
    /// Memo.
    Memo,
    /// Amount.
    Amount,
    /// Category name.
    Category,
    /// Source account name.
    From,
    /// Destination account name.
    To,
    /// How often, e.g. `every month`; sorted by the length of the period.
    Every,
    /// Next occurrence on or after today; ended repeats sort last.
    Next,
    /// End date; `No end` sorts last.
    Until,
}

impl RepeatColumn {
    /// Every column in display order.
    pub const ALL: [Self; 8] = [
        Self::Memo,
        Self::Amount,
        Self::Category,
        Self::From,
        Self::To,
        Self::Every,
        Self::Next,
        Self::Until,
    ];

    /// Column header text.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Memo => "Memo",
            Self::Amount => "Amount",
            Self::Category => "Category",
            Self::From => "From",
            Self::To => "To",
            Self::Every => "Every",
            Self::Next => "Next",
            Self::Until => "Until",
        }
    }

    /// The cell text of `repeat` in this column on `today`: the Every
    /// column reads `every month` / `every 2 weeks`, Next is blank once the
    /// repeat has ended, and Until reads [`NO_END`] when there is none.
    #[must_use]
    pub fn cell(self, repeat: &Repeat, today: NaiveDate) -> String {
        match self {
            Self::Memo => repeat.memo.clone(),
            Self::Amount => repeat.amount.to_string(),
            Self::Category => repeat.category.name.clone(),
            Self::From => repeat.from.name.clone(),
            Self::To => repeat.to.name.clone(),
            Self::Every => repeat.rule.every_text(),
            Self::Next => repeat
                .next_date(today)
                .map(crate::dates::format_date)
                .unwrap_or_default(),
            Self::Until => repeat
                .rule
                .until
                .map_or_else(|| NO_END.to_owned(), crate::dates::format_date),
        }
    }
}

/// The repeats table's Until cell for a repeat with no end.
pub const NO_END: &str = "No end";

/// Sort state of the repeats table; defaults to memo ascending, like bills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepeatView {
    /// Column the rows are ordered by.
    pub sort: RepeatColumn,
    /// Order direction.
    pub direction: SortDirection,
}

impl Default for RepeatView {
    fn default() -> Self {
        Self {
            sort: RepeatColumn::Memo,
            direction: SortDirection::Ascending,
        }
    }
}

impl RepeatView {
    /// Handles a click on a column header: the current column flips
    /// direction, a new column starts ascending.
    pub fn toggle_sort(&mut self, column: RepeatColumn) {
        if self.sort == column {
            self.direction = self.direction.flipped();
        } else {
            self.sort = column;
            self.direction = SortDirection::Ascending;
        }
    }

    /// The repeats in display order on `today` (the Next column depends on
    /// it); ties are broken by memo, then id.
    #[must_use]
    pub fn apply<'a>(&self, repeats: &'a [Repeat], today: NaiveDate) -> Vec<&'a Repeat> {
        let mut rows: Vec<&Repeat> = repeats.iter().collect();
        rows.sort_by(|a, b| {
            let primary = self.compare(a, b, today);
            let primary = match self.direction {
                SortDirection::Ascending => primary,
                SortDirection::Descending => primary.reverse(),
            };
            primary
                .then_with(|| compare_text(&a.memo, &b.memo))
                .then_with(|| a.id.cmp(&b.id))
        });
        rows
    }

    fn compare(self, a: &Repeat, b: &Repeat, today: NaiveDate) -> Ordering {
        // `None` (ended, or no end) sorts after every date.
        fn later_none(a: Option<NaiveDate>, b: Option<NaiveDate>) -> Ordering {
            match (a, b) {
                (Some(a), Some(b)) => a.cmp(&b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
        }
        fn period_days(repeat: &Repeat) -> u64 {
            let unit = match repeat.rule.interval {
                crate::schedule::Interval::Day => 1,
                crate::schedule::Interval::Week => 7,
                crate::schedule::Interval::Month => 30,
                crate::schedule::Interval::Year => 365,
            };
            u64::from(repeat.rule.every) * unit
        }
        match self.sort {
            RepeatColumn::Memo => compare_text(&a.memo, &b.memo),
            RepeatColumn::Amount => a.amount.cmp(&b.amount),
            RepeatColumn::Category => compare_text(&a.category.name, &b.category.name),
            RepeatColumn::From => compare_text(&a.from.name, &b.from.name),
            RepeatColumn::To => compare_text(&a.to.name, &b.to.name),
            RepeatColumn::Every => period_days(a).cmp(&period_days(b)),
            RepeatColumn::Next => later_none(a.next_date(today), b.next_date(today)),
            RepeatColumn::Until => later_none(a.rule.until, b.rule.until),
        }
    }
}

/// Mark after an account name in the Transactions table when that side of
/// the transaction is cleared.
pub const CLEARED_MARK: &str = "✓";

/// Text of a From or To cell in the Transactions table: the account name,
/// plus ` ✓` when that side is cleared (`Checking ✓`). Use
/// [`Transaction::from_cleared`] / [`Transaction::to_cleared`] for
/// `cleared`. Filtering still matches the plain name.
#[must_use]
pub fn account_cell(name: &str, cleared: bool) -> String {
    if cleared {
        format!("{name} {CLEARED_MARK}")
    } else {
        name.to_owned()
    }
}

/// Index in `rows` (display order, as from `TransactionView::apply`) of the row the
/// Transactions table scrolls to when first shown after the app starts: the first row
/// dated `today`; if no row has that date, the first row with the latest date before
/// `today`. `None` when every row is dated after `today` (or there are no rows).
/// Works for any sort column and direction.
#[must_use]
pub fn launch_row(rows: &[&Transaction], today: NaiveDate) -> Option<usize> {
    if let Some(i) = rows.iter().position(|t| t.date == today) {
        return Some(i);
    }
    let latest = rows.iter().map(|t| t.date).filter(|d| *d < today).max()?;
    rows.iter().position(|t| t.date == latest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TransactionId;
    use crate::model::fixtures::{account, category, date, transaction};

    mod account_cell {
        use super::*;

        #[test]
        fn cleared_side_gets_the_mark() {
            assert_eq!(account_cell("Checking", true), "Checking ✓");
        }

        #[test]
        fn uncleared_side_is_just_the_name() {
            assert_eq!(account_cell("Checking", false), "Checking");
        }

        #[test]
        fn filter_still_matches_a_cleared_account_by_name() {
            let mut txn = transaction(
                1,
                date(2026, 11, 1),
                "x",
                100,
                &account(1, "Checking"),
                &account(2, "Shop"),
            );
            txn.from_cleared = true;
            let filter = TransactionFilter {
                text: "^checking$".into(),
                ..TransactionFilter::default()
            };
            assert!(filter.matches(&txn));
        }
    }

    mod launch_row {
        use super::*;

        fn on(id: i64, d: (i32, u32, u32)) -> Transaction {
            transaction(
                id,
                date(d.0, d.1, d.2),
                "x",
                100,
                &account(1, "A"),
                &account(2, "B"),
            )
        }

        fn pick(txns: &[Transaction], today: (i32, u32, u32)) -> Option<usize> {
            let rows: Vec<&Transaction> = txns.iter().collect();
            launch_row(&rows, date(today.0, today.1, today.2))
        }

        #[test]
        fn first_row_dated_today_in_descending_order() {
            let t = [
                on(1, (2026, 12, 20)),
                on(2, (2026, 12, 13)),
                on(3, (2026, 12, 13)),
                on(4, (2026, 12, 1)),
            ];
            assert_eq!(pick(&t, (2026, 12, 13)), Some(1));
        }

        #[test]
        fn first_row_dated_today_in_ascending_order() {
            let t = [
                on(1, (2026, 12, 1)),
                on(2, (2026, 12, 13)),
                on(3, (2026, 12, 13)),
                on(4, (2026, 12, 20)),
            ];
            assert_eq!(pick(&t, (2026, 12, 13)), Some(1));
        }

        #[test]
        fn nearest_earlier_date_when_none_is_today() {
            let t = [
                on(1, (2026, 12, 20)),
                on(2, (2026, 12, 10)),
                on(3, (2026, 12, 10)),
                on(4, (2026, 12, 1)),
            ];
            assert_eq!(pick(&t, (2026, 12, 13)), Some(1));
        }

        #[test]
        fn only_earlier_dates_pick_the_latest() {
            let t = [
                on(1, (2026, 1, 1)),
                on(2, (2026, 3, 1)),
                on(3, (2026, 2, 1)),
            ];
            assert_eq!(pick(&t, (2026, 12, 13)), Some(1));
        }

        #[test]
        fn all_future_is_none() {
            let t = [on(1, (2027, 1, 1)), on(2, (2027, 2, 1))];
            assert_eq!(pick(&t, (2026, 12, 13)), None);
        }

        #[test]
        fn no_rows_is_none() {
            assert_eq!(pick(&[], (2026, 12, 13)), None);
        }

        #[test]
        fn unsorted_by_date_still_finds_the_row() {
            let t = [
                on(1, (2026, 12, 1)),
                on(2, (2027, 1, 1)),
                on(3, (2026, 12, 10)),
                on(4, (2026, 11, 1)),
            ];
            assert_eq!(pick(&t, (2026, 12, 13)), Some(2));
        }
    }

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

    mod regex_search {
        use super::*;

        fn searched(text: &str) -> Vec<i64> {
            filtered(TransactionFilter {
                text: text.into(),
                ..Default::default()
            })
        }

        #[test]
        fn anchored_pattern_matches_the_start_of_a_field() {
            // Both pay "Nat Grid"; "ExpressVPN" only matches by its To account.
            assert_eq!(searched("^nat"), [4, 1]);
        }

        #[test]
        fn anchored_pattern_does_not_match_mid_field() {
            assert_eq!(searched("^grid"), Vec::<i64>::new());
        }

        #[test]
        fn alternation_matches_either() {
            assert_eq!(searched("wegmans|paycheck"), [2, 3]);
        }

        #[test]
        fn wildcard_spans_words() {
            assert_eq!(searched("chase.*card"), [2]);
        }

        #[test]
        fn invalid_pattern_is_searched_literally() {
            assert_eq!(searched("grid("), Vec::<i64>::new());
        }

        #[test]
        fn invalid_pattern_is_reported() {
            let filter = TransactionFilter {
                text: "grid(".into(),
                ..Default::default()
            };
            assert!(!filter.text_is_pattern());
        }

        #[test]
        fn plain_text_is_a_pattern() {
            let filter = TransactionFilter {
                text: "grid".into(),
                ..Default::default()
            };
            assert!(filter.text_is_pattern());
        }

        #[test]
        fn single_matches_agrees_with_apply() {
            let txns = sample();
            let filter = TransactionFilter {
                text: "^EXPRESS".into(),
                ..Default::default()
            };
            assert!(filter.matches(&txns[3]));
        }
    }

    mod bills {
        use super::*;
        use crate::model::BillId;
        use crate::money::Money;

        fn bill(id: i64, memo: &str, cents: i64, to: Option<&str>) -> Bill {
            Bill {
                id: BillId(id),
                memo: memo.into(),
                amount: Money::from_cents(cents),
                category: category(1, "Other"),
                from: None,
                to: to.map(|name| account(id + 10, name)),
            }
        }

        fn bills() -> Vec<Bill> {
            vec![
                bill(1, "spotify", 2_199, Some("Spotify")),
                bill(2, "Nat Grid", 20_000, None),
                bill(3, "Amazon", 1_499, Some("Amazon")),
            ]
        }

        fn sorted(view: BillView) -> Vec<i64> {
            let bills = bills();
            view.apply(&bills).iter().map(|b| b.id.0).collect()
        }

        #[test]
        fn default_is_memo_ascending_ignoring_case() {
            assert_eq!(sorted(BillView::default()), [3, 2, 1]);
        }

        #[test]
        fn toggling_memo_flips_to_descending() {
            let mut view = BillView::default();
            view.toggle_sort(BillColumn::Memo);
            assert_eq!(sorted(view), [1, 2, 3]);
        }

        #[test]
        fn new_column_starts_ascending() {
            let mut view = BillView::default();
            view.toggle_sort(BillColumn::Memo);
            view.toggle_sort(BillColumn::Amount);
            assert_eq!(sorted(view), [3, 1, 2]);
        }

        #[test]
        fn bills_without_an_account_sort_first() {
            let view = BillView {
                sort: BillColumn::To,
                direction: SortDirection::Ascending,
            };
            assert_eq!(sorted(view), [2, 3, 1]);
        }
    }

    mod repeats {
        use super::*;
        use crate::model::fixtures::repeat;
        use crate::schedule::Interval;

        fn today() -> NaiveDate {
            date(2026, 12, 14)
        }

        fn repeats() -> Vec<Repeat> {
            let mut rent = repeat(1, "rent", 120_000, date(2026, 1, 1));
            rent.rule.until = Some(date(2027, 6, 1));
            let mut gym = repeat(2, "Gym", 3_000, date(2026, 12, 20));
            gym.rule.interval = Interval::Week;
            let mut old = repeat(3, "Alarm", 2_000, date(2025, 1, 1));
            old.rule.until = Some(date(2025, 6, 1));
            vec![rent, gym, old]
        }

        fn sorted(sort: RepeatColumn) -> Vec<i64> {
            let repeats = repeats();
            RepeatView {
                sort,
                direction: SortDirection::Ascending,
            }
            .apply(&repeats, today())
            .iter()
            .map(|r| r.id.0)
            .collect()
        }

        #[test]
        fn default_is_memo_ascending_ignoring_case() {
            let repeats = repeats();
            let ids: Vec<i64> = RepeatView::default()
                .apply(&repeats, today())
                .iter()
                .map(|r| r.id.0)
                .collect();
            assert_eq!(ids, [3, 2, 1]);
        }

        #[test]
        fn next_sorts_ended_repeats_last() {
            assert_eq!(sorted(RepeatColumn::Next), [2, 1, 3]);
        }

        #[test]
        fn until_sorts_no_end_last() {
            assert_eq!(sorted(RepeatColumn::Until), [3, 1, 2]);
        }

        #[test]
        fn every_sorts_by_period_length() {
            assert_eq!(sorted(RepeatColumn::Every), [2, 3, 1]);
        }

        #[test]
        fn toggling_memo_flips_to_descending() {
            let mut view = RepeatView::default();
            view.toggle_sort(RepeatColumn::Memo);
            assert_eq!(view.direction, SortDirection::Descending);
        }

        #[test]
        fn every_cell_reads_every_n_units() {
            let mut gym = repeats()[1].clone();
            gym.rule.every = 2;
            assert_eq!(RepeatColumn::Every.cell(&gym, today()), "every 2 weeks");
        }

        #[test]
        fn until_cell_without_end_reads_no_end() {
            assert_eq!(RepeatColumn::Until.cell(&repeats()[1], today()), NO_END);
        }

        #[test]
        fn next_cell_is_the_next_date() {
            assert_eq!(RepeatColumn::Next.cell(&repeats()[0], today()), "1/1/2027");
        }

        #[test]
        fn next_cell_is_blank_once_ended() {
            assert_eq!(RepeatColumn::Next.cell(&repeats()[2], today()), "");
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
