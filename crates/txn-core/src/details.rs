//! Details page: money moved per category (or per tracked account), split
//! into income, debit and transfers, for a month, its year to date, all
//! time, and each month of its year.

use chrono::{Datelike, NaiveDate};

use crate::chart::MAX_SERIES;
use crate::model::{Account, Category, Transaction};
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

/// Which rows the Details tables (month and year) list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RowScope {
    /// Only categories (or tracked accounts) with money moved in the selected month.
    /// The default.
    #[default]
    Active,
    /// Every category except the built-in "Start" (Category view), or every tracked
    /// account (Account view), in every section, with zero totals where nothing moved.
    All,
}

impl RowScope {
    /// The other scope.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Active => Self::All,
            Self::All => Self::Active,
        }
    }

    /// Label of the checkbox (checked = `All`): "Show all categories" in the Category
    /// view, "Show all accounts" in the Account view.
    #[must_use]
    pub const fn toggle_label(view: DetailsView) -> &'static str {
        match view {
            DetailsView::Category => "Show all categories",
            DetailsView::Account => "Show all accounts",
        }
    }
}

impl Details {
    /// The rows of `section` to list under `scope`, alphabetical ignoring case (same
    /// order as `Section::lines`). `Active`: the lines whose `totals.month` is non-zero.
    /// `All`: every line of the section plus a zero-totals `Line` for each category
    /// (Category view; never "Start") or tracked account (Account view) in
    /// `categories`/`accounts` that has no line yet, matched by id. Section totals
    /// (`section.total`) are unchanged by the scope.
    #[must_use]
    pub fn rows(
        &self,
        section: &Section,
        scope: RowScope,
        categories: &[Category],
        accounts: &[Account],
    ) -> Vec<Line> {
        match scope {
            RowScope::Active => section
                .lines
                .iter()
                .filter(|l| l.totals.month != Money::ZERO)
                .cloned()
                .collect(),
            RowScope::All => {
                let mut rows = section.lines.clone();
                let known: Vec<(i64, &str)> = match self.view {
                    DetailsView::Category => categories
                        .iter()
                        .filter(|c| !c.is_start())
                        .map(|c| (c.id.0, c.name.as_str()))
                        .collect(),
                    DetailsView::Account => accounts
                        .iter()
                        .filter(|a| a.tracked)
                        .map(|a| (a.id.0, a.name.as_str()))
                        .collect(),
                };
                for (id, name) in known {
                    if !section.lines.iter().any(|l| l.id == id) {
                        rows.push(Line {
                            name: name.to_owned(),
                            totals: Totals::default(),
                            id,
                        });
                    }
                }
                rows.sort_by_cached_key(|l| l.name.to_lowercase());
                rows
            }
        }
    }
}

/// A ring of the Details pie, outermost first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    /// The selected month.
    Month,
    /// The year to date.
    YearToDate,
    /// All time.
    AllTime,
}

impl Period {
    /// Every ring, outermost first.
    pub const ALL: [Self; 3] = [Self::Month, Self::YearToDate, Self::AllTime];

    /// "Month", "Year to date", "All time".
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Month => "Month",
            Self::YearToDate => "Year to date",
            Self::AllTime => "All time",
        }
    }

    /// The short name used in legends: "M", "YTD", "All".
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Month => "M",
            Self::YearToDate => "YTD",
            Self::AllTime => "All",
        }
    }

    /// The amount of `totals` for this period.
    #[must_use]
    pub const fn amount(self, totals: &Totals) -> Money {
        match self {
            Self::Month => totals.month,
            Self::YearToDate => totals.year_to_date,
            Self::AllTime => totals.all_time,
        }
    }

    /// Inner and outer radius of this ring as fractions of the pie's radius (0..=1).
    /// The innermost ring is a full disc; the gaps separate the rings.
    #[must_use]
    pub const fn radii(self) -> (f64, f64) {
        match self {
            Self::Month => (0.68, 1.0),
            Self::YearToDate => (0.36, 0.64),
            Self::AllTime => (0.0, 0.32),
        }
    }
}

/// One coloured piece of a ring.
#[derive(Debug, Clone, PartialEq)]
pub struct Slice {
    /// Category or account name.
    pub name: String,
    /// Colour slot: the line's index in `Section::lines` modulo `chart::MAX_SERIES`, so a
    /// category has the same colour in all three rings. UIs map it with
    /// `chart::SERIES_COLORS_LIGHT/DARK`.
    pub slot: usize,
    /// The line's amount in the ring's period.
    pub amount: Money,
    /// Share of the ring's total, 0..=1.
    pub fraction: f64,
    /// Where the slice starts, as a fraction of a full turn (0..=1), clockwise from
    /// 12 o'clock.
    pub start: f64,
    /// Where the slice ends (same units). Consecutive slices touch; the last ends at 1.0.
    pub end: f64,
}

/// One ring of the pie.
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    /// The period this ring shows.
    pub period: Period,
    /// Sum of the ring's slices.
    pub total: Money,
    /// Non-zero lines only, in `Section::lines` order. Empty when nothing moved in the
    /// period.
    pub slices: Vec<Slice>,
}

/// One legend row: a line of the section with its share in each ring.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendEntry {
    /// Category or account name.
    pub name: String,
    /// Colour slot (as in [`Slice::slot`]).
    pub slot: usize,
    /// Share in Month, `YearToDate`, `AllTime` (`Period::ALL` order); `None` where the
    /// line has no money in that period.
    pub shares: [Option<f64>; 3],
}

impl Slice {
    /// What hovering (or tapping) the slice shows, e.g.
    /// "Groceries · Month · 40% · $123.45". `period` is the ring it is in.
    #[must_use]
    pub fn tooltip(&self, period: Period) -> String {
        format!(
            "{} · {} · {} · {}",
            self.name,
            period.label(),
            format_share(self.fraction),
            self.amount
        )
    }
}

impl LegendEntry {
    /// Its share in each ring, as legends show it: "M 40% · YTD 35% · All 20%",
    /// with "—" for a ring where the line has no money.
    #[must_use]
    pub fn shares_text(&self) -> String {
        Period::ALL
            .iter()
            .zip(self.shares)
            .map(|(period, share)| {
                let share = share.map_or_else(|| "—".to_owned(), format_share);
                format!("{} {share}", period.short_label())
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// Which ring of a Details pie is which, shown under each pie.
pub const RING_KEY: &str = "Outer: Month · Middle: Year to date · Inner: All time";

/// The three-ring pie of a section.
#[derive(Debug, Clone, PartialEq)]
pub struct Pie {
    /// Month, year to date, all time (outermost first).
    pub rings: [Ring; 3],
}

impl Ring {
    fn build(period: Period, lines: &[Line]) -> Self {
        let positive: Vec<(usize, &Line, Money)> = lines
            .iter()
            .enumerate()
            .map(|(i, l)| (i, l, period.amount(&l.totals)))
            .filter(|(_, _, a)| a.cents() > 0)
            .collect();
        let total: Money = positive.iter().map(|(_, _, a)| *a).sum();
        let count = positive.len();
        let mut running = 0_i64;
        let slices = positive
            .into_iter()
            .enumerate()
            .map(|(n, (i, line, amount))| {
                let start = cents_fraction(running, total);
                running += amount.cents();
                let end = if n + 1 == count {
                    1.0
                } else {
                    cents_fraction(running, total)
                };
                Slice {
                    name: line.name.clone(),
                    slot: i % MAX_SERIES,
                    amount,
                    fraction: cents_fraction(amount.cents(), total),
                    start,
                    end,
                }
            })
            .collect();
        Self {
            period,
            total,
            slices,
        }
    }
}

/// `cents` as a fraction of `total` (positive).
#[expect(
    clippy::cast_precision_loss,
    reason = "a pie angle does not need cent precision"
)]
fn cents_fraction(cents: i64, total: Money) -> f64 {
    cents as f64 / total.cents() as f64
}

impl Pie {
    /// True when every ring is empty (the UI then shows no pie).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rings.iter().all(|r| r.slices.is_empty())
    }

    /// Every line that appears in at least one ring, in `Section::lines` order
    /// (alphabetical ignoring case).
    #[must_use]
    pub fn legend(&self) -> Vec<LegendEntry> {
        let mut entries: Vec<LegendEntry> = Vec::new();
        for (ring_index, ring) in self.rings.iter().enumerate() {
            for slice in &ring.slices {
                let pos = entries
                    .iter()
                    .position(|e| e.name == slice.name)
                    .unwrap_or_else(|| {
                        entries.push(LegendEntry {
                            name: slice.name.clone(),
                            slot: slice.slot,
                            shares: [None; 3],
                        });
                        entries.len() - 1
                    });
                entries[pos].shares[ring_index] = Some(slice.fraction);
            }
        }
        entries.sort_by_cached_key(|e| e.name.to_lowercase());
        entries
    }

    /// The ring and slice under a point given in pie coordinates: centre (0, 0),
    /// radius 1, x to the right, y DOWN (screen convention). `None` outside the pie, in
    /// a gap between rings, or over an empty ring. Angles are clockwise from 12 o'clock
    /// (the point (0,-1) is angle 0, (1,0) is 0.25).
    #[must_use]
    pub fn slice_at(&self, x: f64, y: f64) -> Option<(Period, &Slice)> {
        let radius = x.hypot(y);
        let ring = self.rings.iter().find(|r| {
            let (inner, outer) = r.period.radii();
            radius >= inner && radius <= outer
        })?;
        let turn = (x.atan2(-y) / std::f64::consts::TAU).rem_euclid(1.0);
        let slice = ring
            .slices
            .iter()
            .find(|s| turn >= s.start && turn < s.end)
            .or_else(|| ring.slices.last().filter(|s| turn >= s.start))?;
        Some((ring.period, slice))
    }
}

impl Section {
    /// The section's tiered pie: month, year to date and all time, outermost first,
    /// using every line (ignoring [`RowScope`]).
    #[must_use]
    pub fn pie(&self) -> Pie {
        Pie {
            rings: Period::ALL.map(|p| Ring::build(p, &self.lines)),
        }
    }
}

/// A share as shown in legends and tooltips: whole percent ("12%"), "<1%" for a
/// non-zero share under 0.5%, "100%" for 1.0.
#[must_use]
pub fn format_share(fraction: f64) -> String {
    let percent = fraction * 100.0;
    if percent > 0.0 && percent < 0.5 {
        return "<1%".to_owned();
    }
    format!("{percent:.0}%")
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

    mod intensity {
        use super::*;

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

    mod row_scope {
        use super::*;

        fn cats() -> Vec<Category> {
            vec![
                category(10, "Paycheck"),
                category(11, "Groceries"),
                category(13, "Fees"),
                category(14, "Gas"),
                category(15, "Zoo"),
                category(16, "alpha"),
                category(2, crate::model::START_CATEGORY),
            ]
        }

        fn accounts() -> Vec<Account> {
            vec![
                account(1, "Checking"),
                account(2, "Car Loan"),
                account(9, "Brokerage"),
                untracked(3, "Employer"),
                untracked(4, "Shop"),
            ]
        }

        fn row_names(rows: &[Line]) -> Vec<&str> {
            rows.iter().map(|l| l.name.as_str()).collect()
        }

        #[test]
        fn default_scope_is_active() {
            assert_eq!(RowScope::default(), RowScope::Active);
        }

        #[test]
        fn toggles_between_the_two() {
            assert_eq!(
                (RowScope::Active.toggled(), RowScope::All.toggled()),
                (RowScope::All, RowScope::Active)
            );
        }

        #[test]
        fn labels_follow_the_view() {
            assert_eq!(
                DetailsView::ALL.map(RowScope::toggle_label),
                ["Show all categories", "Show all accounts"]
            );
        }

        #[test]
        fn active_lists_only_lines_with_money_this_month() {
            let d = november();
            let rows = d.rows(&d.debit, RowScope::Active, &cats(), &accounts());
            assert_eq!(row_names(&rows), ["Gas", "Groceries"]);
        }

        #[test]
        fn all_adds_every_category_but_start_sorted_ignoring_case() {
            let d = november();
            let rows = d.rows(&d.debit, RowScope::All, &cats(), &accounts());
            assert_eq!(
                row_names(&rows),
                ["alpha", "Fees", "Gas", "Groceries", "Paycheck", "Zoo"]
            );
        }

        #[test]
        fn all_gives_added_rows_zero_totals() {
            let d = november();
            let rows = d.rows(&d.debit, RowScope::All, &cats(), &accounts());
            let zoo = rows.iter().find(|l| l.name == "Zoo").unwrap();
            assert_eq!(zoo.totals, Totals::default());
        }

        #[test]
        fn all_keeps_real_totals_of_existing_lines() {
            let d = november();
            let rows = d.rows(&d.debit, RowScope::All, &cats(), &accounts());
            let gas = rows.iter().find(|l| l.name == "Gas").unwrap();
            assert_eq!(cents(gas.totals.month), 2_000);
        }

        #[test]
        fn all_matches_by_id_not_name() {
            let d = november();
            // Same id as the Gas line, different name: not added again.
            let mut cs = cats();
            cs.push(category(14, "Renamed"));
            let rows = d.rows(&d.debit, RowScope::All, &cs, &accounts());
            assert!(!rows.iter().any(|l| l.name == "Renamed"));
        }

        #[test]
        fn all_does_not_change_section_totals() {
            let d = november();
            let before = d.debit.total;
            let _ = d.rows(&d.debit, RowScope::All, &cats(), &accounts());
            assert_eq!(d.debit.total, before);
        }

        #[test]
        fn account_view_all_lists_tracked_accounts_only() {
            let d = by_account();
            let rows = d.rows(&d.debit, RowScope::All, &cats(), &accounts());
            assert_eq!(row_names(&rows), ["Brokerage", "Car Loan", "Checking"]);
        }

        #[test]
        fn account_view_active_lists_accounts_with_money() {
            let d = by_account();
            let rows = d.rows(&d.debit, RowScope::Active, &cats(), &accounts());
            assert_eq!(row_names(&rows), ["Checking"]);
        }
    }

    mod pie {
        use super::*;

        fn pie() -> Pie {
            november().debit.pie()
        }

        #[test]
        fn period_labels() {
            assert_eq!(
                Period::ALL.map(Period::label),
                ["Month", "Year to date", "All time"]
            );
        }

        #[test]
        fn period_amounts_pick_the_matching_total() {
            let t = november().debit.total;
            assert_eq!(
                Period::ALL.map(|p| cents(p.amount(&t))),
                [10_000, 7_000, 8_500]
            );
        }

        #[test]
        fn rings_are_month_year_all_time() {
            assert_eq!(pie().rings.map(|r| r.period), Period::ALL);
        }

        #[test]
        fn ring_total_is_the_sum_of_its_slices() {
            assert_eq!(cents(pie().rings[0].total), 10_000);
        }

        #[test]
        fn zero_lines_are_not_slices() {
            let p = pie();
            let names: Vec<&str> = p.rings[0].slices.iter().map(|s| s.name.as_str()).collect();
            assert_eq!(names, ["Gas", "Groceries"]);
        }

        #[test]
        fn slot_is_stable_across_rings() {
            let p = pie();
            let slot = |ring: usize| {
                p.rings[ring]
                    .slices
                    .iter()
                    .find(|s| s.name == "Groceries")
                    .unwrap()
                    .slot
            };
            assert_eq!((slot(0), slot(1), slot(2)), (2, 2, 2));
        }

        #[test]
        fn slot_wraps_at_max_series() {
            let shop = untracked(4, "Shop");
            let checking = account(1, "Checking");
            let txns: Vec<Transaction> = (0..9)
                .map(|i| {
                    let mut t = transaction(i, date(2026, 11, 2), "x", 100, &checking, &shop);
                    t.category = category(100 + i, &format!("Cat{i}"));
                    t
                })
                .collect();
            let d = Details::build(
                &txns,
                Month::new(2026, 11).unwrap(),
                today(),
                DetailsView::Category,
            );
            let pie = d.debit.pie();
            assert_eq!(pie.rings[0].slices[8].slot, 0);
        }

        #[test]
        fn fractions_sum_to_one_in_each_non_empty_ring() {
            for ring in pie().rings {
                let sum: f64 = ring.slices.iter().map(|s| s.fraction).sum();
                assert!((sum - 1.0).abs() < 1e-9, "{:?}", ring.period);
            }
        }

        #[test]
        fn slices_are_contiguous_and_end_at_one() {
            for ring in pie().rings {
                assert!(ring.slices[0].start.abs() < f64::EPSILON);
                for pair in ring.slices.windows(2) {
                    assert!((pair[0].end - pair[1].start).abs() < 1e-12);
                }
                assert!((ring.slices.last().unwrap().end - 1.0).abs() < f64::EPSILON);
            }
        }

        #[test]
        fn ring_with_no_money_has_no_slices() {
            let d = november();
            // Transfers: only a car loan payment in November; nothing is a slice
            // in an empty section.
            let p = empty().income.pie();
            assert!(p.rings.iter().all(|r| r.slices.is_empty()));
            assert!(p.is_empty());
            assert!(!d.debit.pie().is_empty());
        }

        #[test]
        fn legend_lists_every_line_with_shares_or_none() {
            let legend = pie().legend();
            let names: Vec<&str> = legend.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, ["Fees", "Gas", "Groceries"]);
            let fees = &legend[0];
            assert_eq!(fees.shares[0], None);
            assert_eq!(fees.shares[1], None);
            assert!((fees.shares[2].unwrap() - 1_500.0 / 8_500.0).abs() < 1e-9);
        }

        #[test]
        fn legend_carries_slots() {
            let legend = pie().legend();
            assert_eq!(legend.iter().map(|e| e.slot).collect::<Vec<_>>(), [0, 1, 2]);
        }

        #[test]
        fn centre_is_the_all_time_ring() {
            let p = pie();
            let (period, slice) = p.slice_at(0.0, 0.0).unwrap();
            assert_eq!(
                (period, slice.name.as_str()),
                (Period::AllTime, "Groceries")
            );
        }

        #[test]
        fn gap_between_rings_is_none() {
            assert!(pie().slice_at(0.0, -0.66).is_none());
        }

        #[test]
        fn outside_the_pie_is_none() {
            assert!(pie().slice_at(0.0, -1.1).is_none());
        }

        #[test]
        fn empty_ring_is_none() {
            let p = empty().income.pie();
            assert!(p.slice_at(0.0, 0.0).is_none());
        }

        #[test]
        fn top_right_quadrant_picks_slice_at_angle_one_eighth() {
            let r = 0.8_f64;
            let a = std::f64::consts::FRAC_PI_4;
            let p = pie();
            let (period, slice) = p.slice_at(r * a.sin(), -r * a.cos()).unwrap();
            // Month ring: Gas covers 0..0.2.
            assert_eq!((period, slice.name.as_str()), (Period::Month, "Gas"));
        }

        #[test]
        fn angle_zero_is_straight_up_and_a_quarter_turn_is_right() {
            let p = pie();
            let up = p.slice_at(0.0, -0.8).unwrap().1.name.clone();
            let right = p.slice_at(0.8, 0.0).unwrap().1.name.clone();
            assert_eq!((up.as_str(), right.as_str()), ("Gas", "Groceries"));
        }

        #[test]
        fn left_of_centre_is_the_last_slice() {
            let p = pie();
            let (_, slice) = p.slice_at(-0.8, 0.0).unwrap();
            assert_eq!(slice.name, "Groceries");
        }
    }

    mod share_format {
        use super::*;

        #[test]
        fn whole_percent() {
            assert_eq!(format_share(0.123), "12%");
        }

        #[test]
        fn rounds_to_nearest() {
            assert_eq!(format_share(0.126), "13%");
        }

        #[test]
        fn tiny_non_zero_share() {
            assert_eq!(format_share(0.003), "<1%");
        }

        #[test]
        fn half_a_percent_rounds_up_to_one() {
            assert_eq!(format_share(0.0051), "1%");
        }

        #[test]
        fn full_share() {
            assert_eq!(format_share(1.0), "100%");
        }

        #[test]
        fn zero_share() {
            assert_eq!(format_share(0.0), "0%");
        }
    }

    mod legend_text {
        use super::*;

        fn entry(shares: [Option<f64>; 3]) -> LegendEntry {
            LegendEntry {
                name: "Groceries".to_owned(),
                slot: 0,
                shares,
            }
        }

        #[test]
        fn short_labels_name_the_rings() {
            assert_eq!(Period::ALL.map(Period::short_label), ["M", "YTD", "All"]);
        }

        #[test]
        fn shares_text_lists_every_ring() {
            assert_eq!(
                entry([Some(0.4), Some(0.35), Some(0.2)]).shares_text(),
                "M 40% · YTD 35% · All 20%"
            );
        }

        #[test]
        fn shares_text_dashes_a_ring_without_money() {
            assert_eq!(
                entry([None, Some(0.02), Some(0.03)]).shares_text(),
                "M — · YTD 2% · All 3%"
            );
        }

        #[test]
        fn slice_tooltip_names_the_slice_period_share_and_amount() {
            let slice = Slice {
                name: "Groceries".to_owned(),
                slot: 0,
                amount: Money::from_cents(12_345),
                fraction: 0.4,
                start: 0.0,
                end: 0.4,
            };
            assert_eq!(
                slice.tooltip(Period::Month),
                "Groceries · Month · 40% · $123.45"
            );
        }

        #[test]
        fn ring_key_names_the_rings_outermost_first() {
            assert_eq!(
                RING_KEY,
                "Outer: Month · Middle: Year to date · Inner: All time"
            );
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
