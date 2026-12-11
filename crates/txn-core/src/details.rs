//! Details page: money moved per category (or per tracked account), split
//! into income, debit and transfers, for a month, its year to date, all
//! time, and each month of its year.

use chrono::{Datelike, NaiveDate};

use crate::model::Transaction;
use crate::money::Money;
use crate::summary::Month;

/// Bar and shading colour of the Income section (`0xRRGGBB`), as in the sheet.
pub const INCOME_COLOR: u32 = 0x0057_bb8a;
/// Bar and shading colour of the Debit section (`0xRRGGBB`), as in the sheet.
pub const DEBIT_COLOR: u32 = 0x00e0_6666;
/// Bar and shading colour of the Transfers section (`0xRRGGBB`).
pub const TRANSFER_COLOR: u32 = 0x006d_9eeb;

/// Which section a transaction counts toward.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flow {
    /// Money arriving in a tracked account from an untracked one (paychecks,
    /// interest, dividends).
    Income,
    /// Money leaving to an untracked account (spending).
    Debit,
    /// Money moving between two tracked accounts (loan and credit card
    /// payments, savings, investments).
    Transfer,
}

impl Flow {
    /// The section of `txn`.
    #[must_use]
    pub fn of(txn: &Transaction) -> Self {
        match (txn.from.tracked, txn.to.tracked) {
            (false, true) => Self::Income,
            (true, true) => Self::Transfer,
            _ => Self::Debit,
        }
    }

    /// Section heading.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Income => "Income",
            Self::Debit => "Debit",
            Self::Transfer => "Transfers",
        }
    }

    /// Bar and shading colour (`0xRRGGBB`).
    #[must_use]
    pub const fn color(self) -> u32 {
        match self {
            Self::Income => INCOME_COLOR,
            Self::Debit => DEBIT_COLOR,
            Self::Transfer => TRANSFER_COLOR,
        }
    }
}

/// What the Details page's rows are: categories, or tracked accounts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum DetailsView {
    /// One row per category (the default).
    #[default]
    Category,
    /// One row per tracked account: income under the account it arrived in,
    /// debit and transfers under the account the money left.
    Account,
}

impl DetailsView {
    /// Both views, in toggle order.
    pub const ALL: [Self; 2] = [Self::Category, Self::Account];

    /// Toggle text and heading of the first column.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Category => "Category",
            Self::Account => "Account",
        }
    }

    /// The other view.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Category => Self::Account,
            Self::Account => Self::Category,
        }
    }

    /// The row a transaction of `flow` counts toward, as `(id, name)`, or
    /// `None` when no row in this view owns it (spending between two
    /// untracked accounts, in the account view).
    fn row_of(self, txn: &Transaction, flow: Flow) -> Option<(i64, &str)> {
        match self {
            Self::Category => Some((txn.category.id.0, txn.category.name.as_str())),
            Self::Account => {
                let account = if flow == Flow::Income {
                    &txn.to
                } else {
                    &txn.from
                };
                account
                    .tracked
                    .then_some((account.id.0, account.name.as_str()))
            }
        }
    }
}

/// Amounts moved over the periods the Details page shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    /// In the selected month.
    pub month: Money,
    /// From January 1 of the selected year to the end of the selected month
    /// or today, whichever is earlier (future-dated ones are left out).
    pub year_to_date: Money,
    /// In every transaction up to and including today (future-dated ones
    /// are left out).
    pub all_time: Money,
    /// In each month of the selected year, January first.
    pub by_month: [Money; 12],
}

impl Totals {
    /// Sum of [`Totals::by_month`]: the whole selected year.
    #[must_use]
    pub fn year(&self) -> Money {
        self.by_month.iter().copied().sum()
    }

    /// This month's amount as a fraction of `total` (0.0 to 1.0), for the
    /// inline bar. Zero when `total` is zero.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "a bar length does not need cent precision"
    )]
    pub fn share_of(&self, total: Money) -> f64 {
        if total.cents() == 0 {
            return 0.0;
        }
        (self.month.cents() as f64 / total.cents() as f64).clamp(0.0, 1.0)
    }

    fn add(&mut self, txn: &Transaction, month: Month, today: NaiveDate) {
        if txn.date <= today {
            self.all_time += txn.amount;
        }
        if txn.date.year() != month.year() {
            return;
        }
        self.by_month[txn.date.month0() as usize] += txn.amount;
        if txn.date <= month.last_day() && txn.date <= today {
            self.year_to_date += txn.amount;
        }
        if txn.date >= month.first_day() && txn.date <= month.last_day() {
            self.month += txn.amount;
        }
    }
}

/// One row of a section: a category or a tracked account, by view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Category or account name.
    pub name: String,
    /// Its amounts.
    pub totals: Totals,
    /// Category or account id, which groups the row.
    id: i64,
}

/// The Income, Debit or Transfers part of the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Which section this is.
    pub flow: Flow,
    /// Every category (or tracked account) with at least one transaction of
    /// this flow, by name. Transactions in the built-in "Start" category are
    /// never counted.
    pub lines: Vec<Line>,
    /// Sum of all lines.
    pub total: Totals,
}

impl Section {
    /// How strongly to shade a year-grid cell: `amount` relative to the
    /// largest single month of any category in the section (0.0 to 1.0).
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "a shade does not need cent precision"
    )]
    pub fn intensity(&self, amount: Money) -> f64 {
        let largest = self
            .lines
            .iter()
            .flat_map(|l| l.totals.by_month)
            .max()
            .unwrap_or_default();
        if largest.cents() <= 0 {
            return 0.0;
        }
        (amount.cents() as f64 / largest.cents() as f64).clamp(0.0, 1.0)
    }

    fn build(
        flow: Flow,
        view: DetailsView,
        transactions: &[Transaction],
        month: Month,
        today: NaiveDate,
    ) -> Self {
        let mut lines: Vec<Line> = Vec::new();
        let mut total = Totals::default();
        // Starting balances are not income, spending or transfers.
        let counted = transactions
            .iter()
            .filter(|t| !t.category.is_start() && Flow::of(t) == flow);
        for txn in counted {
            let Some((id, name)) = view.row_of(txn, flow) else {
                continue;
            };
            let i = if let Some(i) = lines.iter().position(|l| l.id == id) {
                i
            } else {
                lines.push(Line {
                    name: name.to_owned(),
                    totals: Totals::default(),
                    id,
                });
                lines.len() - 1
            };
            lines[i].totals.add(txn, month, today);
            total.add(txn, month, today);
        }
        lines.sort_by_cached_key(|l| l.name.to_lowercase());
        Self { flow, lines, total }
    }
}

/// Everything the Details page shows for one month.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    /// The selected month; its year is the one broken down by month.
    pub month: Month,
    /// Whether rows are categories or tracked accounts.
    pub view: DetailsView,
    /// Money coming in.
    pub income: Section,
    /// Money going out.
    pub debit: Section,
    /// Money moving between tracked accounts.
    pub transfers: Section,
}

impl Details {
    /// Totals every transaction by flow and by category or tracked account
    /// (`view`) for `month`; year to date and all time stop at `today`.
    #[must_use]
    pub fn build(
        transactions: &[Transaction],
        month: Month,
        today: NaiveDate,
        view: DetailsView,
    ) -> Self {
        let section = |flow| Section::build(flow, view, transactions, month, today);
        Self {
            month,
            view,
            income: section(Flow::Income),
            debit: section(Flow::Debit),
            transfers: section(Flow::Transfer),
        }
    }

    /// The Income, Debit and Transfers sections, in page order.
    #[must_use]
    pub fn sections(&self) -> [&Section; 3] {
        [&self.income, &self.debit, &self.transfers]
    }

    /// Heading of `section` in this view: the flow's label, except that the
    /// account view's Transfers read "Transfers out" (they are listed under
    /// the account the money left).
    #[must_use]
    pub fn heading(&self, section: &Section) -> &'static str {
        match (self.view, section.flow) {
            (DetailsView::Account, Flow::Transfer) => "Transfers out",
            (_, flow) => flow.label(),
        }
    }

    /// Text of a section's header cell, which sits over the first column:
    /// the [heading](Details::heading) and what the rows are, e.g.
    /// `"Debit · Category"` or `"Transfers out · Account"`.
    #[must_use]
    pub fn first_column_heading(&self, section: &Section) -> String {
        format!("{} · {}", self.heading(section), self.view.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Account;
    use crate::model::fixtures::{account, category, date, transaction};

    fn untracked(id: i64, name: &str) -> Account {
        let mut a = account(id, name);
        a.tracked = false;
        a
    }

    /// A transaction in category `cat`; each category name gets its own id.
    fn txn(
        id: i64,
        day: (i32, u32, u32),
        cents: i64,
        from: &Account,
        to: &Account,
        cat: &str,
    ) -> Transaction {
        let names = ["Paycheck", "Groceries", "Car Loan", "Fees", "Gas"];
        let category_id = (10..).zip(names).find(|(_, n)| *n == cat).unwrap().0;
        let mut t = transaction(id, date(day.0, day.1, day.2), "x", cents, from, to);
        t.category = category(category_id, cat);
        t
    }

    /// "Today" in these tests: Nov 30 2026 and Dec 1 2026 are still ahead.
    fn today() -> NaiveDate {
        date(2026, 11, 25)
    }

    /// Income: paycheck (Nov 2026, Mar 2026, Dec 2025). Debit: groceries
    /// (Nov 2 2026, future Nov 30 2026 and Dec 1 2026), gas (Nov 2026) and
    /// a 2025 "Fees" charge. Transfers: a car loan payment (Nov 2026).
    fn transactions() -> Vec<Transaction> {
        let checking = account(1, "Checking");
        let loan = account(2, "Car Loan");
        let employer = untracked(3, "Employer");
        let shop = untracked(4, "Shop");
        vec![
            txn(1, (2026, 11, 14), 400_000, &employer, &checking, "Paycheck"),
            txn(2, (2026, 3, 1), 300_000, &employer, &checking, "Paycheck"),
            txn(3, (2025, 12, 31), 100_000, &employer, &checking, "Paycheck"),
            txn(4, (2026, 11, 2), 5_000, &checking, &shop, "Groceries"),
            txn(5, (2026, 11, 30), 3_000, &checking, &shop, "Groceries"),
            txn(6, (2026, 12, 1), 7_000, &checking, &shop, "Groceries"),
            txn(7, (2026, 11, 5), 40_000, &checking, &loan, "Car Loan"),
            txn(8, (2025, 6, 1), 1_500, &checking, &shop, "Fees"),
            txn(9, (2026, 11, 10), 2_000, &checking, &shop, "Gas"),
        ]
    }

    fn november() -> Details {
        Details::build(
            &transactions(),
            Month::new(2026, 11).unwrap(),
            today(),
            DetailsView::Category,
        )
    }

    fn empty() -> Details {
        Details::build(
            &[],
            Month::new(2026, 1).unwrap(),
            today(),
            DetailsView::Category,
        )
    }

    fn by_account() -> Details {
        Details::build(
            &transactions(),
            Month::new(2026, 11).unwrap(),
            today(),
            DetailsView::Account,
        )
    }

    fn names(section: &Section) -> Vec<&str> {
        section.lines.iter().map(|l| l.name.as_str()).collect()
    }

    fn line<'a>(section: &'a Section, name: &str) -> &'a Totals {
        &section
            .lines
            .iter()
            .find(|l| l.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .totals
    }

    fn cents(m: Money) -> i64 {
        m.cents()
    }

    mod flow {
        use super::*;

        #[test]
        fn untracked_to_tracked_is_income() {
            assert_eq!(Flow::of(&transactions()[0]), Flow::Income);
        }

        #[test]
        fn tracked_to_untracked_is_debit() {
            assert_eq!(Flow::of(&transactions()[3]), Flow::Debit);
        }

        #[test]
        fn tracked_to_tracked_is_a_transfer() {
            assert_eq!(Flow::of(&transactions()[6]), Flow::Transfer);
        }

        #[test]
        fn untracked_to_untracked_is_debit() {
            let (a, b) = (untracked(5, "A"), untracked(6, "B"));
            assert_eq!(
                Flow::of(&txn(1, (2026, 1, 1), 1, &a, &b, "Fees")),
                Flow::Debit
            );
        }
    }

    mod sections {
        use super::*;

        #[test]
        fn income_lists_only_income_categories() {
            assert_eq!(names(&november().income), ["Paycheck"]);
        }

        #[test]
        fn debit_lists_spending_alphabetically_including_quiet_ones() {
            assert_eq!(names(&november().debit), ["Fees", "Gas", "Groceries"]);
        }

        #[test]
        fn transfers_list_movements_between_tracked_accounts() {
            assert_eq!(names(&november().transfers), ["Car Loan"]);
        }

        #[test]
        fn month_sums_only_the_selected_month() {
            assert_eq!(cents(line(&november().debit, "Groceries").month), 8_000);
        }

        #[test]
        fn year_to_date_runs_from_january_through_selected_month() {
            assert_eq!(
                cents(line(&november().income, "Paycheck").year_to_date),
                700_000
            );
        }

        #[test]
        fn year_to_date_excludes_later_months() {
            let details = Details::build(
                &transactions(),
                Month::new(2026, 11).unwrap(),
                date(2026, 12, 31),
                DetailsView::Category,
            );
            assert_eq!(cents(line(&details.debit, "Groceries").year_to_date), 8_000);
        }

        #[test]
        fn year_to_date_stops_at_today() {
            assert_eq!(
                cents(line(&november().debit, "Groceries").year_to_date),
                5_000
            );
        }

        #[test]
        fn year_to_date_of_a_past_month_ignores_today() {
            let details = Details::build(
                &transactions(),
                Month::new(2026, 3).unwrap(),
                today(),
                DetailsView::Category,
            );
            assert_eq!(
                cents(line(&details.income, "Paycheck").year_to_date),
                300_000
            );
        }

        #[test]
        fn all_time_counts_every_past_year() {
            assert_eq!(
                cents(line(&november().income, "Paycheck").all_time),
                800_000
            );
        }

        #[test]
        fn all_time_stops_at_today() {
            assert_eq!(cents(line(&november().debit, "Groceries").all_time), 5_000);
        }

        #[test]
        fn all_time_includes_today() {
            let details = Details::build(
                &transactions(),
                Month::new(2026, 11).unwrap(),
                date(2026, 11, 30),
                DetailsView::Category,
            );
            assert_eq!(cents(line(&details.debit, "Groceries").all_time), 8_000);
        }

        #[test]
        fn quiet_category_has_zero_month_but_keeps_all_time() {
            let details = november();
            let fees = line(&details.debit, "Fees");
            assert_eq!((cents(fees.month), cents(fees.all_time)), (0, 1_500));
        }

        #[test]
        fn by_month_covers_the_whole_selected_year() {
            let by_month: Vec<i64> = line(&november().debit, "Groceries")
                .by_month
                .iter()
                .map(|m| m.cents())
                .collect();
            assert_eq!(by_month, [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8_000, 7_000]);
        }

        #[test]
        fn year_sums_all_twelve_months() {
            assert_eq!(cents(line(&november().debit, "Groceries").year()), 15_000);
        }

        #[test]
        fn section_total_sums_its_lines() {
            let total = november().debit.total;
            assert_eq!(
                (
                    cents(total.month),
                    cents(total.year_to_date),
                    cents(total.all_time)
                ),
                (10_000, 7_000, 8_500)
            );
        }

        #[test]
        fn transfers_total_their_own_section() {
            assert_eq!(cents(november().transfers.total.month), 40_000);
        }

        #[test]
        fn start_transactions_are_left_out_of_every_section() {
            let opening = untracked(5, "Opening Balance");
            let mut start = transaction(
                20,
                date(2026, 11, 1),
                "x",
                100_000,
                &opening,
                &account(1, "Checking"),
            );
            start.category = category(2, crate::model::START_CATEGORY);
            for view in DetailsView::ALL {
                let details = Details::build(
                    &[start.clone()],
                    Month::new(2026, 11).unwrap(),
                    today(),
                    view,
                );
                assert!(
                    details.sections().iter().all(|s| s.lines.is_empty()),
                    "{view:?}"
                );
            }
        }

        #[test]
        fn no_transactions_means_empty_sections() {
            assert!(empty().sections().iter().all(|s| s.lines.is_empty()));
        }

        #[test]
        fn sections_are_income_debit_then_transfers() {
            let flows = november().sections().map(|s| s.flow);
            assert_eq!(flows, [Flow::Income, Flow::Debit, Flow::Transfer]);
        }
    }

    mod share_and_intensity {
        use super::*;

        #[test]
        fn share_is_month_over_section_month_total() {
            let details = november();
            let share = line(&details.debit, "Groceries").share_of(details.debit.total.month);
            assert!((share - 0.8).abs() < 1e-9);
        }

        #[test]
        fn share_of_zero_total_is_zero() {
            assert!(Totals::default().share_of(Money::ZERO).abs() < f64::EPSILON);
        }

        #[test]
        fn largest_cell_has_full_intensity() {
            let details = november();
            assert!((details.debit.intensity(Money::from_cents(8_000)) - 1.0).abs() < 1e-9);
        }

        #[test]
        fn smaller_cells_scale_down() {
            let details = november();
            assert!((details.debit.intensity(Money::from_cents(7_000)) - 0.875).abs() < 1e-9);
        }

        #[test]
        fn empty_section_has_no_intensity() {
            assert!(empty().income.intensity(Money::from_cents(5)).abs() < f64::EPSILON);
        }
    }

    mod view {
        use super::*;

        #[test]
        fn defaults_to_category() {
            assert_eq!(DetailsView::default(), DetailsView::Category);
        }

        #[test]
        fn toggles_between_the_two() {
            assert_eq!(
                (
                    DetailsView::Category.toggled(),
                    DetailsView::Account.toggled()
                ),
                (DetailsView::Account, DetailsView::Category)
            );
        }

        #[test]
        fn labels_name_the_first_column() {
            assert_eq!(
                DetailsView::ALL.map(DetailsView::label),
                ["Category", "Account"]
            );
        }

        #[test]
        fn category_view_keeps_the_plain_headings() {
            let details = november();
            assert_eq!(
                details.sections().map(|s| details.heading(s)),
                ["Income", "Debit", "Transfers"]
            );
        }

        #[test]
        fn account_view_says_transfers_are_out_of_the_account() {
            let details = by_account();
            assert_eq!(
                details.sections().map(|s| details.heading(s)),
                ["Income", "Debit", "Transfers out"]
            );
        }

        #[test]
        fn first_column_heading_names_section_and_view() {
            let (category, account) = (november(), by_account());
            assert_eq!(
                (
                    category.first_column_heading(&category.debit),
                    account.first_column_heading(&account.transfers),
                ),
                (
                    "Debit · Category".to_owned(),
                    "Transfers out · Account".to_owned()
                )
            );
        }

        #[test]
        fn details_remember_their_view() {
            assert_eq!(by_account().view, DetailsView::Account);
        }
    }

    mod by_account {
        use super::*;

        /// The shared transactions plus a credit card: one purchase on it
        /// and one untracked-to-untracked row no tracked account owns.
        fn with_card() -> Vec<Transaction> {
            let card = account(7, "Credit Card");
            let (shop, other) = (untracked(4, "Shop"), untracked(8, "Elsewhere"));
            let mut all = transactions();
            all.push(txn(10, (2026, 11, 3), 2_500, &card, &shop, "Gas"));
            all.push(txn(11, (2026, 11, 4), 900, &shop, &other, "Fees"));
            all
        }

        fn details() -> Details {
            Details::build(
                &with_card(),
                Month::new(2026, 11).unwrap(),
                today(),
                DetailsView::Account,
            )
        }

        #[test]
        fn debit_lists_the_tracked_accounts_money_left_alphabetically() {
            assert_eq!(names(&details().debit), ["Checking", "Credit Card"]);
        }

        #[test]
        fn debit_sums_every_category_spent_from_the_account() {
            // Groceries 5,000 + 3,000 and gas 2,000 in November.
            assert_eq!(cents(line(&details().debit, "Checking").month), 10_000);
        }

        #[test]
        fn each_account_counts_only_its_own_spending() {
            assert_eq!(cents(line(&details().debit, "Credit Card").month), 2_500);
        }

        #[test]
        fn spending_between_untracked_accounts_belongs_to_no_account() {
            let total = details().debit.total;
            assert_eq!(cents(total.month), 12_500);
        }

        #[test]
        fn income_is_credited_to_the_account_it_arrived_in() {
            assert_eq!(names(&details().income), ["Checking"]);
        }

        #[test]
        fn transfers_are_credited_to_the_account_money_left() {
            assert_eq!(names(&details().transfers), ["Checking"]);
        }

        #[test]
        fn transfer_amounts_follow_the_source_account() {
            assert_eq!(cents(line(&details().transfers, "Checking").month), 40_000);
        }

        #[test]
        fn periods_work_as_in_the_category_view() {
            let checking = details();
            let income = line(&checking.income, "Checking");
            assert_eq!(
                (cents(income.year_to_date), cents(income.all_time)),
                (700_000, 800_000)
            );
        }
    }
}
