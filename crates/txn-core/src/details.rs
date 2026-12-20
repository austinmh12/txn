//! The Details part of the Summary page: money moved per category (or per
//! tracked account), split into income, debit and transfers, for a month,
//! its year to date, all time, and each month of its year, with the change
//! against the previous month and the same month last year ([`Compare`]).

use chrono::{Datelike, NaiveDate};

use thiserror::Error;

use crate::budgets::BudgetBook;
use crate::chart::MAX_SERIES;
use crate::colors::ColorRole;
use crate::messages;
use crate::model::{Account, Category, CategoryGroup, CategoryGroupId, Transaction};
use crate::money::Money;
use crate::summary::Month;

/// Bar colour of the Income section (`0xRRGGBB`), as in the sheet.
pub const INCOME_COLOR: u32 = 0x0057_bb8a;
/// Bar colour of the Debit section (`0xRRGGBB`), as in the sheet.
pub const DEBIT_COLOR: u32 = 0x00e0_6666;
/// Bar colour of the Transfers section (`0xRRGGBB`).
pub const TRANSFER_COLOR: u32 = 0x006d_9eeb;

/// Jan–Dec grid shading of the Income section in light themes (`0xRRGGBB`):
/// teal. Grid shades are never red, which means "bad" only.
pub const INCOME_SHADE_LIGHT: u32 = 0x0026_a69a;
/// Jan–Dec grid shading of the Income section in dark themes (`0xRRGGBB`).
pub const INCOME_SHADE_DARK: u32 = 0x004d_b6ac;
/// Jan–Dec grid shading of the Debit section in light themes (`0xRRGGBB`): a
/// muted blue-grey.
pub const DEBIT_SHADE_LIGHT: u32 = 0x0078_909c;
/// Jan–Dec grid shading of the Debit section in dark themes (`0xRRGGBB`).
pub const DEBIT_SHADE_DARK: u32 = 0x0090_a4ae;
/// Jan–Dec grid shading of the Transfers section in light themes
/// (`0xRRGGBB`): blue.
pub const TRANSFER_SHADE_LIGHT: u32 = 0x0042_85f4;
/// Jan–Dec grid shading of the Transfers section in dark themes (`0xRRGGBB`).
pub const TRANSFER_SHADE_DARK: u32 = 0x008a_b4f8;

/// Smallest change (either way) a comparison cell colours: smaller ones are
/// plain text ([`Compare::significant`]).
pub const MIN_CHANGE: Money = Money::from_cents(2_500);
/// Smallest change, in percent of the compared month, a comparison cell
/// colours (unless the compared month was zero; [`Compare::significant`]).
pub const MIN_CHANGE_SHARE: i64 = 10;

/// Fewest categories or accounts a pie may show.
pub const MIN_PIE_SLICES: u32 = 1;
/// Most categories or accounts a pie may show: one per chart colour
/// ([`MAX_SERIES`]), so shown lines always have distinct colours.
pub const MAX_PIE_SLICES: u32 = 8;
/// Categories or accounts a pie shows when nothing else is saved.
pub const DEFAULT_PIE_SLICES: u32 = 5;

const _: () = assert!(MAX_PIE_SLICES as usize == MAX_SERIES);

/// Name of the combined slice holding every line a pie does not show.
pub const REST_NAME: &str = "Everything else";
/// Colour of the combined "Everything else" slice in light themes (`0xRRGGBB`), a neutral
/// grey outside the series colours.
pub const REST_COLOR_LIGHT: u32 = 0x009a_a0a6;
/// Colour of the combined "Everything else" slice in dark themes (`0xRRGGBB`).
pub const REST_COLOR_DARK: u32 = 0x005f_6368;

/// Why the typed number of pie slices was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "Pie charts must show a whole number of categories or accounts from {MIN_PIE_SLICES} to {MAX_PIE_SLICES}"
)]
pub struct PieSlicesError;

/// Parses the "Pie chart shows top … " input: a whole number from
/// [`MIN_PIE_SLICES`] to [`MAX_PIE_SLICES`], ignoring surrounding spaces.
///
/// # Errors
///
/// [`PieSlicesError`] for blank, non-numeric or out-of-range input.
pub fn parse_pie_slices(text: &str) -> Result<u32, PieSlicesError> {
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (MIN_PIE_SLICES..=MAX_PIE_SLICES).contains(n))
        .ok_or(PieSlicesError)
}

/// `n` brought into [`MIN_PIE_SLICES`] to [`MAX_PIE_SLICES`].
#[must_use]
pub fn clamp_pie_slices(n: u32) -> u32 {
    n.clamp(MIN_PIE_SLICES, MAX_PIE_SLICES)
}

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

    /// Bar and pie colour (`0xRRGGBB`).
    #[must_use]
    pub const fn color(self) -> u32 {
        match self {
            Self::Income => INCOME_COLOR,
            Self::Debit => DEBIT_COLOR,
            Self::Transfer => TRANSFER_COLOR,
        }
    }

    /// Colour (`0xRRGGBB`) the Jan–Dec grid shades this section's cells with
    /// in light themes (deeper for bigger months, see
    /// [`Section::intensity`]): never red.
    #[must_use]
    pub const fn shade_color(self) -> u32 {
        match self {
            Self::Income => INCOME_SHADE_LIGHT,
            Self::Debit => DEBIT_SHADE_LIGHT,
            Self::Transfer => TRANSFER_SHADE_LIGHT,
        }
    }

    /// [`Flow::shade_color`] for dark themes.
    #[must_use]
    pub const fn shade_color_dark(self) -> u32 {
        match self {
            Self::Income => INCOME_SHADE_DARK,
            Self::Debit => DEBIT_SHADE_DARK,
            Self::Transfer => TRANSFER_SHADE_DARK,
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
    /// In the selected month (future-dated ones included).
    pub month: Money,
    /// In the month before the selected one (future-dated ones included),
    /// which for January is December of the year before.
    pub previous_month: Money,
    /// In the selected month one year earlier (future-dated ones included).
    pub same_month_last_year: Money,
    /// From January 1 of the selected year to the end of the selected month
    /// or today, whichever is earlier (future-dated ones are left out).
    pub year_to_date: Money,
    /// In every transaction up to and including today (future-dated ones
    /// are left out).
    pub all_time: Money,
    /// In each month of the selected year, January first.
    pub by_month: [Money; 12],
    /// Like `by_month`, but only transactions up to and including today
    /// (the year-to-date rule), for the budgets' year-to-date comparison.
    to_date_by_month: [Money; 12],
}

impl Totals {
    /// Each month of the selected year, January first, counting only
    /// transactions up to and including today.
    pub(crate) const fn by_month_to_date(&self) -> [Money; 12] {
        self.to_date_by_month
    }

    /// Sum of [`Totals::by_month`]: the whole selected year.
    #[must_use]
    pub fn year(&self) -> Money {
        self.by_month.iter().copied().sum()
    }

    /// Adds every figure of `other` (a group row's totals are its members'
    /// sums).
    pub(crate) fn merge(&mut self, other: &Self) {
        self.month += other.month;
        self.previous_month += other.previous_month;
        self.same_month_last_year += other.same_month_last_year;
        self.year_to_date += other.year_to_date;
        self.all_time += other.all_time;
        for i in 0..12 {
            self.by_month[i] += other.by_month[i];
            self.to_date_by_month[i] += other.to_date_by_month[i];
        }
    }

    fn add(&mut self, txn: &Transaction, month: Month, today: NaiveDate) {
        if txn.date <= today {
            self.all_time += txn.amount;
        }
        if Compare::PreviousMonth.compared(month).contains(txn.date) {
            self.previous_month += txn.amount;
        }
        if Compare::LastYear.compared(month).contains(txn.date) {
            self.same_month_last_year += txn.amount;
        }
        if txn.date.year() != month.year() {
            return;
        }
        self.by_month[txn.date.month0() as usize] += txn.amount;
        if txn.date <= today {
            self.to_date_by_month[txn.date.month0() as usize] += txn.amount;
        }
        if txn.date <= month.last_day() && txn.date <= today {
            self.year_to_date += txn.amount;
        }
        if month.contains(txn.date) {
            self.month += txn.amount;
        }
    }
}

/// A change column of the month table: the selected month against the
/// previous month, or against the same month last year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Compare {
    /// Against the month before (December of the year before, for January).
    PreviousMonth,
    /// Against the same month one year earlier.
    LastYear,
}

impl Compare {
    /// Both columns, in table order (right after Month).
    pub const ALL: [Self; 2] = [Self::PreviousMonth, Self::LastYear];

    /// The month compared with the selected `month`.
    #[must_use]
    pub fn compared(self, month: Month) -> Month {
        match self {
            Self::PreviousMonth => month.previous(),
            Self::LastYear => month.add_years(-1),
        }
    }

    /// Column heading for the selected `month`: `"vs Oct"` for the previous
    /// month, with the year when it is in another year (`"vs Dec 2025"` in
    /// January); last year always has the year (`"vs Nov 2025"`).
    #[must_use]
    pub fn heading(self, month: Month) -> String {
        let compared = self.compared(month);
        let name = compared.name().get(..3).unwrap_or_default();
        if compared.year() == month.year() {
            format!("vs {name}")
        } else {
            format!("vs {name} {}", compared.year())
        }
    }

    /// The compared month's amount in `totals`.
    #[must_use]
    pub const fn amount(self, totals: &Totals) -> Money {
        match self {
            Self::PreviousMonth => totals.previous_month,
            Self::LastYear => totals.same_month_last_year,
        }
    }

    /// The selected month minus the compared one (negative when it fell).
    #[must_use]
    pub fn change(self, totals: &Totals) -> Money {
        totals.month - self.amount(totals)
    }

    /// Cell text: `"▲ $120.00"` for a rise, `"▼ $45.00"` for a fall, `"$0.00"`
    /// when both months moved the same non-zero amount, and `"—"` when both
    /// are zero (like the empty cells of Show all). The arrow shows whether or
    /// not the change is [significant](Self::significant).
    #[must_use]
    pub fn text(self, totals: &Totals) -> String {
        messages::change_text(totals.month, self.amount(totals))
    }

    /// Whether the change is big enough to colour: at least [`MIN_CHANGE`]
    /// either way, and at least [`MIN_CHANGE_SHARE`] percent of the compared
    /// month (any size when the compared month was zero).
    #[must_use]
    pub fn significant(self, totals: &Totals) -> bool {
        let change = i128::from(self.change(totals).cents()).abs();
        let compared = i128::from(self.amount(totals).cents()).abs();
        change >= i128::from(MIN_CHANGE.cents())
            && change * 100 >= i128::from(MIN_CHANGE_SHARE) * compared
    }

    /// Colour of the cell's **text** in a `flow` section: more spending is
    /// [`ColorRole::Bad`] and less [`ColorRole::Good`]; more income is good and
    /// less bad; transfers, no change and changes that aren't
    /// [significant](Self::significant) are [`ColorRole::Neutral`] (plain
    /// text).
    #[must_use]
    pub fn role(self, flow: Flow, totals: &Totals) -> ColorRole {
        if !self.significant(totals) {
            return ColorRole::Neutral;
        }
        match (flow, self.change(totals).cents().signum()) {
            (Flow::Debit, 1) | (Flow::Income, -1) => ColorRole::Bad,
            (Flow::Debit, -1) | (Flow::Income, 1) => ColorRole::Good,
            _ => ColorRole::Neutral,
        }
    }

    /// The cell's explanation (tooltip, terminal line) for the selected
    /// `month`: `"Nov 2026 $2,526.99 → Dec 2026 $26.99 (−99%)"`, `"Nov 2026
    /// nothing → Dec 2026 $26.99"` when the compared month is zero, `"Nothing
    /// in Nov 2026 or Dec 2026"` when both are ([`messages::compare_explain`]).
    #[must_use]
    pub fn explain(self, month: Month, totals: &Totals) -> String {
        messages::compare_explain(
            self.compared(month),
            self.amount(totals),
            month,
            totals.month,
        )
    }
}

/// What a row of a section stands for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineKind {
    /// A category or tracked account on its own (the default).
    #[default]
    Plain,
    /// A category group (Category view, [`Details::grouped_rows`]): its
    /// totals are its categories' sums. `open` when its members are listed
    /// right after it.
    Group {
        /// The group.
        id: CategoryGroupId,
        /// Whether its categories follow it.
        open: bool,
    },
    /// A category listed under its (open) group.
    Member,
}

/// One row of a section: a category or a tracked account, by view, or a
/// category group ([`Details::grouped_rows`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Category, account or group name.
    pub name: String,
    /// Its amounts.
    pub totals: Totals,
    /// Whether it is a group, a group's member or a plain row.
    pub kind: LineKind,
    /// Category or account id, which groups the row (the group id for a
    /// group row).
    id: i64,
}

impl Line {
    /// The id that groups the row: a category id in the Category view, an
    /// account id in the Account view, a group id for a group row.
    pub(crate) const fn id(&self) -> i64 {
        self.id
    }

    /// The row's first cell: the name, `▾ Food` / `▸ Food` for a group
    /// ([`messages::group_line_label`]) and the name after
    /// [`messages::MEMBER_INDENT`] for a group's member.
    #[must_use]
    pub fn label(&self) -> String {
        match self.kind {
            LineKind::Plain => self.name.clone(),
            LineKind::Group { open, .. } => messages::group_line_label(&self.name, open),
            LineKind::Member => messages::member_label(&self.name),
        }
    }

    /// The group of a group row (click or Enter toggles it).
    #[must_use]
    pub const fn group(&self) -> Option<CategoryGroupId> {
        match self.kind {
            LineKind::Group { id, .. } => Some(id),
            _ => None,
        }
    }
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
                    kind: LineKind::Plain,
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

/// A piece of text and the user colour to draw it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// The text.
    pub text: String,
    /// Its colour ([`ColorRole::Neutral`] = plain text).
    pub role: ColorRole,
}

/// The summary line above a section's month table, in pieces so a UI can
/// colour each: `"Debit $748.46 · ▼ $5,250.95 vs Nov · $2,324.83 left of
/// $2,351.82"` ([`Details::section_line`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionLine {
    /// The heading and the month's total: `"Debit $748.46"`,
    /// `"Transfers out $400.00"` (plain text).
    pub total: String,
    /// The change against the previous month, coloured like the "vs" cell
    /// of the total row ([`Compare::role`]): `"▼ $5,250.95 vs Nov"`, `"no
    /// change vs Nov"`. `None` when both months had nothing.
    pub change: Option<Piece>,
    /// The month's budget (Debit, Category view, when some category has a
    /// budget that month), coloured like the Left cell
    /// ([`BudgetProgress::role`](crate::budgets::BudgetProgress::role)):
    /// `"$2,324.83 left of $2,351.82"` or `"$45.00 over $2,351.82"`.
    pub budget: Option<Piece>,
}

impl SectionLine {
    /// Every piece in order, the total first (in [`ColorRole::Neutral`]).
    /// Join them with [`messages::SECTION_LINE_SEPARATOR`].
    #[must_use]
    pub fn pieces(&self) -> Vec<(&str, ColorRole)> {
        std::iter::once((self.total.as_str(), ColorRole::Neutral))
            .chain(
                [&self.change, &self.budget]
                    .into_iter()
                    .flatten()
                    .map(|p| (p.text.as_str(), p.role)),
            )
            .collect()
    }

    /// The whole line as plain text, pieces joined with `" · "`.
    #[must_use]
    pub fn full_text(&self) -> String {
        self.pieces()
            .into_iter()
            .map(|(text, _)| text)
            .collect::<Vec<_>>()
            .join(messages::SECTION_LINE_SEPARATOR)
    }
}

impl Details {
    /// The line above `section`'s month table: its [heading](Self::heading)
    /// and month total, the change against the previous month, and (Debit,
    /// Category view) the month's budget of the budgeted categories, from
    /// [`Details::total_budget`].
    #[must_use]
    pub fn section_line<'b>(
        &self,
        section: &Section,
        budgets: impl Into<BudgetBook<'b>>,
    ) -> SectionLine {
        let budgets = budgets.into();
        let totals = &section.total;
        let compare = Compare::PreviousMonth;
        let change = messages::section_change(
            &compare.heading(self.month),
            totals.month,
            compare.amount(totals),
        )
        .map(|text| Piece {
            text,
            role: compare.role(section.flow, totals),
        });
        let budget = self
            .total_budget(section, budgets)
            .and_then(|b| b.month)
            .map(|progress| Piece {
                text: messages::section_budget(progress.budget, progress.spent),
                role: progress.role(),
            });
        SectionLine {
            total: messages::section_total(self.heading(section), totals.month),
            change,
            budget,
        }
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
                            kind: LineKind::Plain,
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

impl Details {
    /// [`Details::rows`] with category groups (Category view only; the
    /// Account view gives `rows` unchanged): each group with a listed member
    /// becomes one [`LineKind::Group`] row whose totals are the sums of its
    /// categories in the section, followed by those members
    /// ([`LineKind::Member`]) when its id is in `open`. Groups and ungrouped
    /// rows are mixed alphabetically ignoring case; members stay
    /// alphabetical. `Active` lists a group when its month total is
    /// non-zero (members follow the `Active` rule); `All` lists every group,
    /// empty ones with zero totals.
    #[must_use]
    pub fn grouped_rows(
        &self,
        section: &Section,
        scope: RowScope,
        categories: &[Category],
        accounts: &[Account],
        groups: &[CategoryGroup],
        open: &[CategoryGroupId],
    ) -> Vec<Line> {
        let rows = self.rows(section, scope, categories, accounts);
        if self.view != DetailsView::Category || groups.is_empty() {
            return rows;
        }
        let group_index = |id: i64| {
            groups
                .iter()
                .position(|g| g.categories.iter().any(|c| c.0 == id))
        };
        let mut tops: Vec<Vec<Line>> = Vec::new();
        let mut members: Vec<Vec<Line>> = vec![Vec::new(); groups.len()];
        for row in rows {
            match group_index(row.id) {
                Some(i) => members[i].push(Line {
                    kind: LineKind::Member,
                    ..row
                }),
                None => tops.push(vec![row]),
            }
        }
        for (group, members) in groups.iter().zip(members) {
            let mut totals = Totals::default();
            for line in section
                .lines
                .iter()
                .filter(|l| group.categories.iter().any(|c| c.0 == l.id))
            {
                totals.merge(&line.totals);
            }
            let listed = match scope {
                RowScope::Active => totals.month != Money::ZERO,
                RowScope::All => true,
            };
            if !listed {
                continue;
            }
            let is_open = open.contains(&group.id);
            let mut rows = vec![Line {
                name: group.name.clone(),
                totals,
                kind: LineKind::Group {
                    id: group.id,
                    open: is_open,
                },
                id: group.id.0,
            }];
            if is_open {
                rows.extend(members);
            }
            tops.push(rows);
        }
        tops.sort_by_cached_key(|rows| rows.first().map(|l| l.name.to_lowercase()));
        tops.into_iter().flatten().collect()
    }
}

/// Opens `group` when closed and closes it when open: the toggle a Summary
/// group row's click (or Enter) makes on the page's open-group list.
pub fn toggle_group(open: &mut Vec<CategoryGroupId>, group: CategoryGroupId) {
    if let Some(i) = open.iter().position(|g| *g == group) {
        open.remove(i);
    } else {
        open.push(group);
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
    /// Colour slot: the line's position among the pie's shown lines (in `Section::lines`
    /// order), so a line has the same colour in all three rings and at most
    /// `chart::MAX_SERIES` slots are used. UIs map it with
    /// `chart::SERIES_COLORS_LIGHT/DARK`. Always 0 for the rest slice, which is
    /// coloured with [`REST_COLOR_LIGHT`]/[`REST_COLOR_DARK`] instead.
    pub slot: usize,
    /// True only for the combined "Everything else" slice ([`REST_NAME`]).
    pub rest: bool,
    /// The line's amount in the ring's period (the rest slice: the sum of the lines
    /// that are not shown).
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
    /// The shown lines with money, in `Section::lines` order, then the rest slice if
    /// non-zero. Empty when nothing moved in the period.
    pub slices: Vec<Slice>,
}

/// One legend row: a line of the section with its share in each ring.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendEntry {
    /// Category or account name.
    pub name: String,
    /// Colour slot (as in [`Slice::slot`]).
    pub slot: usize,
    /// True for the "Everything else" entry (colour it as the rest slice).
    pub rest: bool,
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
    /// `shown[i]` is the colour slot of line `i` when it is shown, `None` when it is
    /// folded into the rest slice.
    fn build(period: Period, lines: &[Line], shown: &[Option<usize>]) -> Self {
        let amounts: Vec<Money> = lines
            .iter()
            .map(|l| period.amount(&l.totals))
            .map(|a| if a.cents() > 0 { a } else { Money::ZERO })
            .collect();
        let total: Money = amounts.iter().copied().sum();
        let mut parts: Vec<(&str, usize, bool, Money)> = lines
            .iter()
            .zip(&amounts)
            .zip(shown)
            .filter_map(|((line, amount), slot)| {
                slot.filter(|_| amount.cents() > 0)
                    .map(|slot| (line.name.as_str(), slot, false, *amount))
            })
            .collect();
        let rest: Money = amounts
            .iter()
            .zip(shown)
            .filter(|(_, slot)| slot.is_none())
            .map(|(a, _)| *a)
            .sum();
        if rest.cents() > 0 {
            parts.push((REST_NAME, 0, true, rest));
        }
        let count = parts.len();
        let mut running = 0_i64;
        let slices = parts
            .into_iter()
            .enumerate()
            .map(|(n, (name, slot, is_rest, amount))| {
                let start = cents_fraction(running, total);
                running += amount.cents();
                let end = if n + 1 == count {
                    1.0
                } else {
                    cents_fraction(running, total)
                };
                Slice {
                    name: name.to_owned(),
                    slot,
                    rest: is_rest,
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

    /// The shown lines that appear in at least one ring, in `Section::lines` order
    /// (alphabetical ignoring case), then one "Everything else" entry if any ring has
    /// a rest slice.
    #[must_use]
    pub fn legend(&self) -> Vec<LegendEntry> {
        let mut entries: Vec<LegendEntry> = Vec::new();
        for (ring_index, ring) in self.rings.iter().enumerate() {
            for slice in &ring.slices {
                let pos = entries
                    .iter()
                    .position(|e| e.rest == slice.rest && e.name == slice.name)
                    .unwrap_or_else(|| {
                        entries.push(LegendEntry {
                            name: slice.name.clone(),
                            slot: slice.slot,
                            rest: slice.rest,
                            shares: [None; 3],
                        });
                        entries.len() - 1
                    });
                entries[pos].shares[ring_index] = Some(slice.fraction);
            }
        }
        entries.sort_by_cached_key(|e| (e.rest, e.name.to_lowercase()));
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
    /// using every line (ignoring [`RowScope`]) but showing only the top `limit` of
    /// them (at least 1); the rest are combined into one [`REST_NAME`] slice per ring.
    ///
    /// Lines with money in any period are ranked by month, then year to date, then
    /// all time, largest first (ties keep `Section::lines` order). The same lines are
    /// shown in all three rings.
    #[must_use]
    pub fn pie(&self, limit: usize) -> Pie {
        let limit = limit.max(1);
        let mut ranked: Vec<usize> = (0..self.lines.len())
            .filter(|&i| {
                let t = &self.lines[i].totals;
                [t.month, t.year_to_date, t.all_time]
                    .iter()
                    .any(|a| a.cents() > 0)
            })
            .collect();
        // Stable, so ties keep `Section::lines` order.
        ranked.sort_by_key(|&i| {
            let t = &self.lines[i].totals;
            std::cmp::Reverse((t.month, t.year_to_date, t.all_time))
        });
        ranked.truncate(limit);
        ranked.sort_unstable();
        let mut shown = vec![None; self.lines.len()];
        for (slot, &i) in ranked.iter().enumerate() {
            shown[i] = Some(slot);
        }
        Pie {
            rings: Period::ALL.map(|p| Ring::build(p, &self.lines, &shown)),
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
            november().debit.pie(5)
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
            let p = empty().income.pie(5);
            assert!(p.rings.iter().all(|r| r.slices.is_empty()));
            assert!(p.is_empty());
            assert!(!d.debit.pie(5).is_empty());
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
            let p = empty().income.pie(5);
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

    mod top_n {
        use super::*;

        /// Debit section with one category per `(name, month, ytd, all)` row, amounts in
        /// cents. Month is November 2026; "today" is Nov 25 2026. A row's money is
        /// placed so each period gets exactly the wanted amount.
        fn section(rows: &[(&str, i64, i64, i64)]) -> Section {
            let checking = account(1, "Checking");
            let shop = untracked(4, "Shop");
            let mut txns = Vec::new();
            let mut id = 0;
            for (name, month, ytd, all) in rows {
                let id_cat = 100 + id;
                for (day, cents) in [
                    ((2026, 11, 2), *month),
                    ((2026, 3, 2), ytd - month),
                    ((2025, 3, 2), all - ytd),
                ] {
                    if cents > 0 {
                        id += 1;
                        let mut t = transaction(
                            id,
                            date(day.0, day.1, day.2),
                            "x",
                            cents,
                            &checking,
                            &shop,
                        );
                        t.category = category(id_cat, name);
                        txns.push(t);
                    }
                }
                id += 1;
            }
            Details::build(
                &txns,
                Month::new(2026, 11).unwrap(),
                today(),
                DetailsView::Category,
            )
            .debit
        }

        fn four() -> Section {
            // Alphabetical: A, B, C, D.
            section(&[
                ("A", 100, 100, 100),
                ("B", 400, 400, 400),
                ("C", 300, 300, 300),
                ("D", 200, 200, 200),
            ])
        }

        fn slice_names(ring: &Ring) -> Vec<&str> {
            ring.slices.iter().map(|s| s.name.as_str()).collect()
        }

        #[test]
        fn limit_above_line_count_has_no_rest_slice() {
            let pie = four().pie(8);
            assert!(pie.rings.iter().all(|r| r.slices.iter().all(|s| !s.rest)));
            assert_eq!(slice_names(&pie.rings[0]), ["A", "B", "C", "D"]);
        }

        #[test]
        fn limit_two_shows_top_two_and_one_rest_slice_last() {
            let pie = four().pie(2);
            for ring in &pie.rings {
                assert_eq!(slice_names(ring), ["B", "C", "Everything else"]);
                assert!(ring.slices[2].rest);
                assert!(!ring.slices[0].rest);
            }
        }

        #[test]
        fn rest_amount_sums_the_hidden_lines() {
            let pie = four().pie(2);
            assert_eq!(cents(pie.rings[0].slices[2].amount), 300);
        }

        #[test]
        fn fractions_of_the_full_total_sum_to_one_with_a_rest_slice() {
            let pie = four().pie(2);
            for ring in &pie.rings {
                let sum: f64 = ring.slices.iter().map(|s| s.fraction).sum();
                assert!((sum - 1.0).abs() < 1e-9);
                assert!((ring.slices[2].end - 1.0).abs() < f64::EPSILON);
                assert_eq!(cents(ring.total), 1_000);
            }
        }

        #[test]
        fn rest_slice_uses_slot_zero_and_the_rest_name() {
            let slice = four().pie(2).rings[0].slices[2].clone();
            assert_eq!((slice.slot, slice.name.as_str()), (0, REST_NAME));
        }

        #[test]
        fn shown_slots_follow_alphabetical_position_among_shown() {
            let pie = four().pie(2);
            let slots: Vec<usize> = pie.rings[0].slices.iter().take(2).map(|s| s.slot).collect();
            assert_eq!(slots, [0, 1]);
        }

        #[test]
        fn month_ranks_before_year_to_date() {
            // X leads the month; Y leads year to date and all time.
            let s = section(&[("X", 50, 60, 60), ("Y", 10, 900, 900)]);
            assert_eq!(slice_names(&s.pie(1).rings[0]), ["X", "Everything else"]);
        }

        #[test]
        fn year_to_date_breaks_a_month_tie() {
            let s = section(&[("X", 50, 60, 900), ("Y", 50, 70, 70)]);
            assert_eq!(slice_names(&s.pie(1).rings[0]), ["Y", "Everything else"]);
        }

        #[test]
        fn all_time_breaks_a_year_to_date_tie() {
            let s = section(&[("X", 50, 60, 70), ("Y", 50, 60, 80)]);
            assert_eq!(slice_names(&s.pie(1).rings[0]), ["Y", "Everything else"]);
        }

        #[test]
        fn full_ties_keep_alphabetical_order() {
            let s = section(&[("X", 50, 60, 70), ("Y", 50, 60, 70)]);
            assert_eq!(slice_names(&s.pie(1).rings[0]), ["X", "Everything else"]);
        }

        #[test]
        fn same_lines_are_shown_in_every_ring_even_with_no_money_in_one() {
            // Q has only all-time money but still ranks top of its own; with limit 2,
            // the month ring shows P and the rest, and Q has no slice in it.
            let s = section(&[("P", 500, 500, 500), ("Q", 0, 0, 400), ("R", 0, 0, 100)]);
            let pie = s.pie(2);
            assert_eq!(slice_names(&pie.rings[0]), ["P"]);
            assert_eq!(slice_names(&pie.rings[2]), ["P", "Q", "Everything else"]);
        }

        #[test]
        fn legend_lists_shown_lines_then_the_rest_entry() {
            let legend = four().pie(2).legend();
            let names: Vec<&str> = legend.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, ["B", "C", "Everything else"]);
            assert_eq!(
                legend.iter().map(|e| e.rest).collect::<Vec<_>>(),
                [false, false, true]
            );
            assert!((legend[2].shares[0].unwrap() - 0.3).abs() < 1e-9);
        }

        #[test]
        fn legend_rest_entry_has_none_where_a_ring_has_no_rest() {
            let s = section(&[("P", 500, 500, 500), ("Q", 0, 0, 400), ("R", 0, 0, 100)]);
            let legend = s.pie(2).legend();
            assert_eq!(legend[2].shares[0], None);
            assert!(legend[2].shares[2].is_some());
        }

        #[test]
        fn legend_has_no_rest_entry_without_a_rest_slice() {
            assert!(four().pie(8).legend().iter().all(|e| !e.rest));
        }

        #[test]
        fn limit_zero_behaves_as_one() {
            assert_eq!(four().pie(0), four().pie(1));
        }

        #[test]
        fn rest_tooltip_reads_like_any_slice() {
            let pie = four().pie(2);
            assert_eq!(
                pie.rings[0].slices[2].tooltip(Period::Month),
                "Everything else · Month · 30% · $3.00"
            );
        }

        #[test]
        fn max_pie_slices_matches_the_series_colours() {
            assert_eq!(MAX_PIE_SLICES as usize, MAX_SERIES);
        }

        #[test]
        fn parse_pie_slices_accepts_range_and_spaces() {
            assert_eq!(
                [
                    parse_pie_slices("1"),
                    parse_pie_slices(" 5 "),
                    parse_pie_slices("8")
                ],
                [Ok(1), Ok(5), Ok(8)]
            );
        }

        #[test]
        fn parse_pie_slices_refuses_bad_input() {
            for text in ["0", "9", "", "x", "-1", "2.5"] {
                assert_eq!(parse_pie_slices(text), Err(PieSlicesError), "{text:?}");
            }
        }

        #[test]
        fn pie_slices_error_names_the_range() {
            assert_eq!(
                PieSlicesError.to_string(),
                "Pie charts must show a whole number of categories or accounts from 1 to 8"
            );
        }

        #[test]
        fn clamp_pie_slices_brings_values_into_range() {
            assert_eq!(
                [
                    clamp_pie_slices(0),
                    clamp_pie_slices(5),
                    clamp_pie_slices(99)
                ],
                [1, 5, 8]
            );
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
                rest: false,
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
                rest: false,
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

    mod compare {
        use super::*;
        use crate::colors::ColorRole;

        /// Groceries: Nov 2025 60.00, Oct 2026 90.00, Nov 2 2026 50.00 and a
        /// future Nov 30 2026 30.00. Gas: Dec 2025 20.00, Jan 2025 5.00,
        /// Jan 2026 7.00. Paycheck: Oct 2026 and Nov 2026. A "Start" row in
        /// Oct 2026. Today is Nov 25 2026.
        fn rows() -> Vec<Transaction> {
            let checking = account(1, "Checking");
            let card = account(7, "Credit Card");
            let employer = untracked(3, "Employer");
            let shop = untracked(4, "Shop");
            let mut start = transaction(
                30,
                date(2026, 10, 1),
                "x",
                100_000,
                &untracked(5, "Opening Balance"),
                &checking,
            );
            start.category = category(2, crate::model::START_CATEGORY);
            vec![
                txn(1, (2025, 11, 10), 6_000, &checking, &shop, "Groceries"),
                txn(2, (2026, 10, 15), 9_000, &checking, &shop, "Groceries"),
                txn(3, (2026, 11, 2), 5_000, &checking, &shop, "Groceries"),
                txn(4, (2026, 11, 30), 3_000, &checking, &shop, "Groceries"),
                txn(5, (2025, 12, 20), 2_000, &card, &shop, "Gas"),
                txn(6, (2025, 1, 20), 500, &checking, &shop, "Gas"),
                txn(7, (2026, 1, 20), 700, &checking, &shop, "Gas"),
                txn(8, (2026, 10, 14), 400_000, &employer, &checking, "Paycheck"),
                txn(9, (2026, 11, 14), 450_000, &employer, &checking, "Paycheck"),
                start,
            ]
        }

        fn build(year: i32, month: u32, view: DetailsView) -> Details {
            Details::build(&rows(), Month::new(year, month).unwrap(), today(), view)
        }

        fn nov() -> Details {
            build(2026, 11, DetailsView::Category)
        }

        fn jan() -> Details {
            build(2026, 1, DetailsView::Category)
        }

        fn totals(month: i64, previous: i64, last_year: i64) -> Totals {
            Totals {
                month: Money::from_cents(month),
                previous_month: Money::from_cents(previous),
                same_month_last_year: Money::from_cents(last_year),
                ..Totals::default()
            }
        }

        #[test]
        fn previous_month_sums_the_month_before() {
            assert_eq!(cents(line(&nov().debit, "Groceries").previous_month), 9_000);
        }

        #[test]
        fn same_month_last_year_sums_that_month_a_year_earlier() {
            assert_eq!(
                cents(line(&nov().debit, "Groceries").same_month_last_year),
                6_000
            );
        }

        #[test]
        fn previous_month_counts_future_dated_rows() {
            let december = build(2026, 12, DetailsView::Category);
            assert_eq!(
                cents(line(&december.debit, "Groceries").previous_month),
                8_000
            );
        }

        #[test]
        fn same_month_last_year_counts_future_dated_rows() {
            let next_november = build(2027, 11, DetailsView::Category);
            assert_eq!(
                cents(line(&next_november.debit, "Groceries").same_month_last_year),
                8_000
            );
        }

        #[test]
        fn january_compares_with_december_of_the_year_before() {
            assert_eq!(cents(line(&jan().debit, "Gas").previous_month), 2_000);
        }

        #[test]
        fn january_compares_with_january_of_the_year_before() {
            assert_eq!(cents(line(&jan().debit, "Gas").same_month_last_year), 500);
        }

        #[test]
        fn rows_of_earlier_years_do_not_count_toward_this_years_figures() {
            let gas = *line(&jan().debit, "Gas");
            assert_eq!(
                (cents(gas.month), cents(gas.year()), cents(gas.all_time)),
                (700, 700, 3_200)
            );
        }

        #[test]
        fn start_rows_are_left_out() {
            assert!(nov().sections().iter().all(|s| {
                s.lines
                    .iter()
                    .all(|l| l.name != crate::model::START_CATEGORY)
            }));
            assert_eq!(cents(nov().income.total.previous_month), 400_000);
        }

        #[test]
        fn section_totals_carry_both_comparisons() {
            let total = nov().debit.total;
            assert_eq!(
                (
                    cents(total.previous_month),
                    cents(total.same_month_last_year)
                ),
                (9_000, 6_000)
            );
        }

        #[test]
        fn account_view_compares_per_account() {
            let d = build(2026, 1, DetailsView::Account);
            let card = line(&d.debit, "Credit Card");
            assert_eq!((cents(card.month), cents(card.previous_month)), (0, 2_000));
        }

        #[test]
        fn account_view_section_totals_match_the_category_view() {
            let (category, account) = (nov(), build(2026, 11, DetailsView::Account));
            assert_eq!(account.debit.total, category.debit.total);
        }

        #[test]
        fn all_is_previous_month_then_last_year() {
            assert_eq!(Compare::ALL, [Compare::PreviousMonth, Compare::LastYear]);
        }

        #[test]
        fn headings_in_november() {
            let month = Month::new(2026, 11).unwrap();
            assert_eq!(
                Compare::ALL.map(|c| c.heading(month)),
                ["vs Oct".to_owned(), "vs Nov 2025".to_owned()]
            );
        }

        #[test]
        fn headings_in_january_name_the_year() {
            let month = Month::new(2026, 1).unwrap();
            assert_eq!(
                Compare::ALL.map(|c| c.heading(month)),
                ["vs Dec 2025".to_owned(), "vs Jan 2025".to_owned()]
            );
        }

        #[test]
        fn compared_month_of_each() {
            let month = Month::new(2026, 1).unwrap();
            assert_eq!(
                Compare::ALL.map(|c| c.compared(month)),
                [Month::new(2025, 12).unwrap(), Month::new(2025, 1).unwrap()]
            );
        }

        #[test]
        fn amount_picks_the_compared_total() {
            let t = totals(100, 200, 300);
            assert_eq!(Compare::ALL.map(|c| cents(c.amount(&t))), [200, 300]);
        }

        #[test]
        fn change_is_month_minus_compared() {
            let groceries = *line(&nov().debit, "Groceries");
            assert_eq!(
                Compare::ALL.map(|c| cents(c.change(&groceries))),
                [-1_000, 2_000]
            );
        }

        #[test]
        fn text_has_an_up_arrow_for_a_rise() {
            assert_eq!(Compare::LastYear.text(&totals(8_000, 0, 6_000)), "▲ $20.00");
        }

        #[test]
        fn text_has_a_down_arrow_for_a_fall() {
            assert_eq!(
                Compare::PreviousMonth.text(&totals(8_000, 9_000, 0)),
                "▼ $10.00"
            );
        }

        #[test]
        fn text_groups_thousands() {
            assert_eq!(
                Compare::PreviousMonth.text(&totals(150_000, 0, 0)),
                "▲ $1,500.00"
            );
        }

        #[test]
        fn text_is_zero_when_equal_and_not_zero() {
            assert_eq!(Compare::PreviousMonth.text(&totals(500, 500, 0)), "$0.00");
        }

        #[test]
        fn text_is_a_dash_when_both_months_are_zero() {
            assert_eq!(Compare::PreviousMonth.text(&totals(0, 0, 900)), "—");
        }

        #[test]
        fn text_of_a_zero_row_is_a_dash() {
            assert_eq!(
                Compare::ALL.map(|c| c.text(&Totals::default())),
                ["—".to_owned(), "—".to_owned()]
            );
        }

        #[test]
        fn significant_when_both_thresholds_are_met() {
            assert!(Compare::PreviousMonth.significant(&totals(27_500, 25_000, 0)));
        }

        #[test]
        fn not_significant_below_the_minimum_change() {
            assert!(!Compare::PreviousMonth.significant(&totals(2_499, 0, 0)));
        }

        #[test]
        fn significant_at_exactly_the_minimum_change() {
            assert!(Compare::PreviousMonth.significant(&totals(2_500, 0, 0)));
        }

        #[test]
        fn significant_from_a_zero_month_once_big_enough() {
            assert!(Compare::LastYear.significant(&totals(0, 0, 2_500)));
        }

        #[test]
        fn not_significant_below_the_minimum_share() {
            // $99 more on $1,000: 9.9%.
            assert!(!Compare::PreviousMonth.significant(&totals(109_900, 100_000, 0)));
        }

        #[test]
        fn significant_at_exactly_the_minimum_share() {
            assert!(Compare::PreviousMonth.significant(&totals(110_000, 100_000, 0)));
        }

        #[test]
        fn falls_are_significant_by_the_same_rules() {
            assert_eq!(
                (
                    Compare::PreviousMonth.significant(&totals(90_000, 100_000, 0)),
                    Compare::PreviousMonth.significant(&totals(90_100, 100_000, 0)),
                    Compare::PreviousMonth.significant(&totals(0, 2_499, 0)),
                ),
                (true, false, false)
            );
        }

        #[test]
        fn no_change_is_not_significant() {
            assert!(!Compare::PreviousMonth.significant(&totals(0, 0, 0)));
        }

        #[test]
        fn thresholds() {
            assert_eq!(
                (MIN_CHANGE, MIN_CHANGE_SHARE),
                (Money::from_cents(2_500), 10)
            );
        }

        #[test]
        fn more_spending_is_bad_and_less_is_good() {
            let compare = Compare::PreviousMonth;
            assert_eq!(
                (
                    compare.role(Flow::Debit, &totals(20_000, 10_000, 0)),
                    compare.role(Flow::Debit, &totals(10_000, 20_000, 0)),
                ),
                (ColorRole::Bad, ColorRole::Good)
            );
        }

        #[test]
        fn more_income_is_good_and_less_is_bad() {
            let compare = Compare::LastYear;
            assert_eq!(
                (
                    compare.role(Flow::Income, &totals(20_000, 0, 10_000)),
                    compare.role(Flow::Income, &totals(10_000, 0, 20_000)),
                ),
                (ColorRole::Good, ColorRole::Bad)
            );
        }

        #[test]
        fn small_changes_are_neutral() {
            let compare = Compare::PreviousMonth;
            assert_eq!(
                [Flow::Income, Flow::Debit].map(|flow| (
                    compare.role(flow, &totals(2_499, 0, 0)),
                    compare.role(flow, &totals(109_900, 100_000, 0)),
                )),
                [(ColorRole::Neutral, ColorRole::Neutral); 2]
            );
        }

        #[test]
        fn transfers_are_neutral() {
            let compare = Compare::PreviousMonth;
            assert_eq!(
                (
                    compare.role(Flow::Transfer, &totals(20_000, 10_000, 0)),
                    compare.role(Flow::Transfer, &totals(10_000, 20_000, 0)),
                ),
                (ColorRole::Neutral, ColorRole::Neutral)
            );
        }

        #[test]
        fn no_change_is_neutral() {
            assert_eq!(
                [Flow::Income, Flow::Debit]
                    .map(|flow| Compare::PreviousMonth.role(flow, &totals(10_000, 10_000, 0))),
                [ColorRole::Neutral, ColorRole::Neutral]
            );
        }

        #[test]
        fn explain_against_the_previous_month() {
            let month = Month::new(2026, 12).unwrap();
            assert_eq!(
                Compare::PreviousMonth.explain(month, &totals(2_699, 252_699, 0)),
                "Nov 2026 $2,526.99 → Dec 2026 $26.99 (−99%)"
            );
        }

        #[test]
        fn explain_against_last_year() {
            let month = Month::new(2026, 12).unwrap();
            assert_eq!(
                Compare::LastYear.explain(month, &totals(11_200, 0, 10_000)),
                "Dec 2025 $100.00 → Dec 2026 $112.00 (+12%)"
            );
        }

        #[test]
        fn explain_in_january_names_december_of_the_year_before() {
            let month = Month::new(2026, 1).unwrap();
            assert_eq!(
                Compare::PreviousMonth.explain(month, &totals(2_699, 0, 0)),
                "Dec 2025 nothing → Jan 2026 $26.99"
            );
        }

        #[test]
        fn explain_when_both_months_are_zero() {
            let month = Month::new(2026, 12).unwrap();
            assert_eq!(
                Compare::PreviousMonth.explain(month, &Totals::default()),
                "Nothing in Nov 2026 or Dec 2026"
            );
        }
    }

    mod section_line {
        use super::*;
        use crate::model::Budget;
        use crate::model::fixtures::budget;

        /// Groceries (id 11) budgeted `cents` a month from `start` (2026).
        fn groceries_budget(start_month: u32, cents: i64) -> Vec<Budget> {
            vec![budget(
                1,
                &category(11, "Groceries"),
                date(2026, start_month, 1),
                cents,
            )]
        }

        #[test]
        fn income_has_total_and_change() {
            let details = november();
            assert_eq!(
                details.section_line(&details.income, &[]).full_text(),
                "Income $4,000.00 · ▲ $4,000.00 vs Oct"
            );
        }

        #[test]
        fn change_is_coloured_like_the_change_cell() {
            let details = november();
            let line = details.section_line(&details.debit, &[]);
            assert_eq!(
                line.change.map(|p| p.role),
                Some(Compare::PreviousMonth.role(Flow::Debit, &details.debit.total))
            );
        }

        #[test]
        fn more_spending_is_bad() {
            let details = november();
            let line = details.section_line(&details.debit, &[]);
            assert_eq!(line.change.map(|p| p.role), Some(ColorRole::Bad));
        }

        #[test]
        fn transfers_are_neutral() {
            let details = november();
            let line = details.section_line(&details.transfers, &[]);
            assert_eq!(
                (line.full_text(), line.change.map(|p| p.role)),
                (
                    "Transfers $400.00 · ▲ $400.00 vs Oct".to_owned(),
                    Some(ColorRole::Neutral)
                )
            );
        }

        #[test]
        fn debit_without_budgets_has_no_budget_part() {
            let details = november();
            assert_eq!(details.section_line(&details.debit, &[]).budget, None);
        }

        #[test]
        fn debit_with_budgets_shows_what_is_left() {
            let details = november();
            let line = details.section_line(&details.debit, &groceries_budget(1, 20_000));
            assert_eq!(
                (line.full_text(), line.budget.map(|p| p.role)),
                (
                    "Debit $100.00 · ▲ $100.00 vs Oct · $120.00 left of $200.00".to_owned(),
                    Some(ColorRole::Good)
                )
            );
        }

        #[test]
        fn over_budget_says_over() {
            let details = november();
            let line = details.section_line(&details.debit, &groceries_budget(1, 5_000));
            assert_eq!(
                line.budget,
                Some(Piece {
                    text: "$30.00 over $50.00".to_owned(),
                    role: ColorRole::Bad
                })
            );
        }

        #[test]
        fn no_budget_part_when_the_month_has_none() {
            let details = november();
            let line = details.section_line(&details.debit, &groceries_budget(12, 5_000));
            assert_eq!(line.budget, None);
        }

        #[test]
        fn income_never_has_a_budget_part() {
            let details = november();
            let line = details.section_line(&details.income, &groceries_budget(1, 5_000));
            assert_eq!(line.budget, None);
        }

        #[test]
        fn account_view_uses_its_headings_and_no_budget() {
            let details = by_account();
            let line = details.section_line(&details.transfers, &groceries_budget(1, 5_000));
            assert_eq!(
                (line.total, line.budget),
                ("Transfers out $400.00".to_owned(), None)
            );
        }

        #[test]
        fn nothing_in_either_month_has_no_change_part() {
            let details = empty();
            let line = details.section_line(&details.income, &[]);
            assert_eq!(
                (line.full_text(), line.change),
                ("Income $0.00".to_owned(), None)
            );
        }

        #[test]
        fn the_same_amount_reads_no_change() {
            let (employer, checking) = (untracked(3, "Employer"), account(1, "Checking"));
            let txns = [
                txn(1, (2026, 10, 1), 10_000, &employer, &checking, "Paycheck"),
                txn(2, (2026, 11, 1), 10_000, &employer, &checking, "Paycheck"),
            ];
            let details = Details::build(
                &txns,
                Month::new(2026, 11).unwrap(),
                today(),
                DetailsView::Category,
            );
            let line = details.section_line(&details.income, &[]);
            assert_eq!(
                line.change,
                Some(Piece {
                    text: "no change vs Oct".to_owned(),
                    role: ColorRole::Neutral
                })
            );
        }

        #[test]
        fn january_names_the_year_of_december() {
            let details = Details::build(
                &transactions(),
                Month::new(2026, 1).unwrap(),
                today(),
                DetailsView::Category,
            );
            assert_eq!(
                details.section_line(&details.income, &[]).full_text(),
                "Income $0.00 · ▼ $1,000.00 vs Dec 2025"
            );
        }

        #[test]
        fn pieces_put_the_total_first_in_neutral() {
            let details = november();
            let line = details.section_line(&details.debit, &groceries_budget(1, 20_000));
            assert_eq!(
                line.pieces(),
                [
                    ("Debit $100.00", ColorRole::Neutral),
                    ("▲ $100.00 vs Oct", ColorRole::Bad),
                    ("$120.00 left of $200.00", ColorRole::Good),
                ]
            );
        }
    }

    mod shade {
        use super::*;

        #[test]
        fn no_section_shades_in_red() {
            for color in [Flow::Income, Flow::Debit, Flow::Transfer]
                .into_iter()
                .flat_map(|f| [f.shade_color(), f.shade_color_dark()])
            {
                let [_, r, g, b] = color.to_be_bytes();
                assert!(r <= g.max(b), "{color:06x} leans red");
            }
        }

        #[test]
        fn sections_shade_differently() {
            let light = [Flow::Income, Flow::Debit, Flow::Transfer].map(Flow::shade_color);
            let dark = [Flow::Income, Flow::Debit, Flow::Transfer].map(Flow::shade_color_dark);
            assert!(
                light[0] != light[1] && light[1] != light[2] && light[0] != light[2],
                "{light:?}"
            );
            assert!(
                dark[0] != dark[1] && dark[1] != dark[2] && dark[0] != dark[2],
                "{dark:?}"
            );
        }

        #[test]
        fn pie_colours_are_unchanged() {
            assert_eq!(Flow::Debit.color(), DEBIT_COLOR);
        }
    }

    mod grouped_rows {
        use super::*;
        use crate::model::fixtures::{account, category, date, group, transaction};

        fn spend(id: i64, cents: i64, cat: &Category) -> Transaction {
            let shop = Account {
                tracked: false,
                ..account(2, "Shop")
            };
            let mut t = transaction(
                id,
                date(2026, 7, 3),
                "x",
                cents,
                &account(1, "Checking"),
                &shop,
            );
            t.category = cat.clone();
            t
        }

        fn details() -> Details {
            let txns = [
                spend(1, 1_000, &category(3, "Groceries")),
                spend(2, 2_000, &category(4, "Dining")),
                spend(3, 4_000, &category(5, "Fuel")),
            ];
            Details::build(
                &txns,
                Month::new(2026, 7).unwrap(),
                date(2026, 7, 20),
                DetailsView::Category,
            )
        }

        fn food() -> CategoryGroup {
            group(
                9,
                "Food",
                &[&category(3, "Groceries"), &category(4, "Dining")],
            )
        }

        fn labels(open: &[CategoryGroupId]) -> Vec<String> {
            let d = details();
            d.grouped_rows(&d.debit, RowScope::Active, &[], &[], &[food()], open)
                .iter()
                .map(Line::label)
                .collect()
        }

        #[test]
        fn a_closed_group_hides_its_categories() {
            assert_eq!(labels(&[]), ["▸ Food", "Fuel"]);
        }

        #[test]
        fn an_open_group_lists_its_categories_under_it() {
            assert_eq!(
                labels(&[food().id]),
                [
                    "▾ Food",
                    "\u{a0}\u{a0}\u{a0}Dining",
                    "\u{a0}\u{a0}\u{a0}Groceries",
                    "Fuel"
                ]
            );
        }

        #[test]
        fn the_account_view_has_no_groups() {
            let d = Details::build(
                &[spend(1, 1_000, &category(3, "Groceries"))],
                Month::new(2026, 7).unwrap(),
                date(2026, 7, 20),
                DetailsView::Account,
            );
            let rows = d.grouped_rows(&d.debit, RowScope::Active, &[], &[], &[food()], &[]);
            assert!(rows.iter().all(|l| l.kind == LineKind::Plain));
        }

        #[test]
        fn show_all_lists_an_unused_group() {
            let d = details();
            let travel = group(10, "Travel", &[]);
            let rows = d.grouped_rows(&d.debit, RowScope::All, &[], &[], &[travel], &[]);
            assert!(rows.iter().any(|l| l.label() == "▸ Travel"));
        }

        #[test]
        fn toggle_group_opens_then_closes() {
            let mut open = Vec::new();
            toggle_group(&mut open, CategoryGroupId(9));
            let opened = open.clone();
            toggle_group(&mut open, CategoryGroupId(9));
            assert_eq!((opened, open), (vec![CategoryGroupId(9)], Vec::new()));
        }
    }
}
