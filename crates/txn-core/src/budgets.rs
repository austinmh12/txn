//! Monthly budgets per category: spending limits compared with the
//! category's **Debit** total (the Details page's Debit section; never
//! income or transfers).
//!
//! A category's budget is a list of [`Budget`] entries, each an amount a
//! month from its `start_month` on, until the next entry. An entry of zero
//! means "no budget from this month on". There is no rollover: each month
//! starts fresh. The built-in "Start" category can't have a budget.
//!
//! What each page draws comes from here, so the UIs do no budget maths:
//!
//! - Categories page: [`current`] (this month's amount for the Budget
//!   column), [`can_budget`] (Start has no Budget… action), [`BudgetForm`]
//!   (the dialog) and [`history`] (its list, each line
//!   [`messages::budget_entry`]).
//! - Details page, Debit section in the Category view:
//!   [`Details::shows_budgets`] (whether to add the Budget and Left
//!   columns), [`Details::line_budget`] for a row and
//!   [`Details::total_budget`] for the section total. Each gives a
//!   [`LineBudget`]: month, year to date and Jan–Dec [`BudgetProgress`].
//! - Summary page: [`BudgetsPanel::build`] (or
//!   [`Snapshot::budgets_panel`](crate::Snapshot::budgets_panel)).
//!
//! "Spent" is the Details Debit figure of the same period: the month and
//! Jan–Dec totals count every transaction dated in the month (future-dated
//! ones too, as the Month column does). The year to date stops at today
//! and covers only the months that have a budget, so spending in an
//! unbudgeted month never makes the year "over".

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::api::BudgetChange;
use crate::colors::ColorRole;
use crate::details::{Details, DetailsView, Flow, Line, LineKind, Section, Totals};
use crate::groups::group_of;
use crate::messages;
use crate::model::{
    Budget, Category, CategoryGroup, CategoryGroupId, CategoryId, GroupBudget, Transaction,
};
use crate::money::Money;
use crate::summary::Month;

/// Why a budget change was refused by the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, Serialize, Deserialize)]
pub enum BudgetError {
    /// The built-in "Start" category can't have a budget.
    #[error("{}", messages::START_NO_BUDGET)]
    StartCategory,
    /// A budget amount below zero.
    #[error("{}", messages::BUDGET_NEGATIVE)]
    Negative,
}

/// What a budget limits: one category or a category group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BudgetTarget {
    /// A category's budget (`PUT /categories/{id}/budget`).
    Category(CategoryId),
    /// A group's budget (`PUT /category-groups/{id}/budget`): its
    /// categories' Debit spending together.
    Group(CategoryGroupId),
}

/// Every budget entry with the groups they need: what the Details budget
/// columns, section lines and the Budgets panel read
/// ([`Snapshot::budget_book`](crate::Snapshot::budget_book)). A plain
/// `&[Budget]` converts into a book without groups.
///
/// When a group has a budget in a month, its categories' own budgets of
/// that month still show on their rows but are left out of every total
/// (section line, Total row, Budgets panel), so nothing counts twice.
#[derive(Debug, Clone, Copy, Default)]
pub struct BudgetBook<'a> {
    /// Category budget entries.
    pub budgets: &'a [Budget],
    /// The user's groups (for membership).
    pub groups: &'a [CategoryGroup],
    /// Group budget entries.
    pub group_budgets: &'a [GroupBudget],
}

impl<'a> From<&'a [Budget]> for BudgetBook<'a> {
    fn from(budgets: &'a [Budget]) -> Self {
        Self {
            budgets,
            ..Self::default()
        }
    }
}

impl<'a, const N: usize> From<&'a [Budget; N]> for BudgetBook<'a> {
    fn from(budgets: &'a [Budget; N]) -> Self {
        budgets.as_slice().into()
    }
}

impl<'a> From<&'a Vec<Budget>> for BudgetBook<'a> {
    fn from(budgets: &'a Vec<Budget>) -> Self {
        budgets.as_slice().into()
    }
}

impl BudgetBook<'_> {
    /// The target's budget for `month` (as [`budget_for`]).
    #[must_use]
    pub fn budget_for(&self, target: BudgetTarget, month: Month) -> Option<Money> {
        match target {
            BudgetTarget::Category(id) => budget_for(self.budgets, id, month),
            BudgetTarget::Group(id) => group_budget_for(self.group_budgets, id, month),
        }
    }

    /// The target's budget for each month of `year`, January first.
    fn year_amounts(&self, target: BudgetTarget, year: i32) -> [Option<Money>; 12] {
        std::array::from_fn(|i| {
            let number = u32::try_from(i + 1).unwrap_or(1);
            Month::new(year, number).and_then(|month| self.budget_for(target, month))
        })
    }

    /// A category's amounts for `year` with the months its group is
    /// budgeted blanked: what the totals count for it.
    fn uncovered_amounts(&self, category: CategoryId, year: i32) -> [Option<Money>; 12] {
        let mut amounts = self.year_amounts(BudgetTarget::Category(category), year);
        if let Some(group) = group_of(self.groups, category) {
            let covered = self.year_amounts(BudgetTarget::Group(group.id), year);
            for (amount, covered) in amounts.iter_mut().zip(covered) {
                if covered.is_some() {
                    *amount = None;
                }
            }
        }
        amounts
    }

    /// Each group with at least one entry, once, in `groups` order.
    fn budgeted_groups(&self) -> impl Iterator<Item = &CategoryGroup> {
        self.groups
            .iter()
            .filter(|g| self.group_budgets.iter().any(|b| b.group == g.id))
    }
}

/// The group's budget for `month`: its entry with the latest `start_month`
/// on or before the month. `None` when there is none or it is zero.
#[must_use]
pub fn group_budget_for(
    budgets: &[GroupBudget],
    group: CategoryGroupId,
    month: Month,
) -> Option<Money> {
    budgets
        .iter()
        .filter(|b| b.group == group && b.start_month <= month.first_day())
        .max_by_key(|b| b.start_month)
        .map(|b| b.amount)
        .filter(|amount| amount.is_positive())
}

/// The group's budget for the month containing `today` (the Categories
/// page's Budget column on a group row).
#[must_use]
pub fn group_current(
    budgets: &[GroupBudget],
    group: CategoryGroupId,
    today: NaiveDate,
) -> Option<Money> {
    group_budget_for(budgets, group, Month::containing(today))
}

/// One line of the Budget dialog's history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetHistoryLine {
    /// `$600.00 from Jun 2026` ([`messages::budget_entry_text`]).
    pub text: String,
    /// What its Remove sends.
    pub removal: BudgetChange,
}

/// Whether `category` may have a budget: every category except the
/// built-in "Start".
#[must_use]
pub fn can_budget(category: &Category) -> bool {
    !category.is_start()
}

/// The category's budget for `month`: the amount of its entry with the
/// latest `start_month` on or before the month. `None` when it has no such
/// entry or that entry is zero.
#[must_use]
pub fn budget_for(budgets: &[Budget], category: CategoryId, month: Month) -> Option<Money> {
    budgets
        .iter()
        .filter(|b| b.category.id == category && b.start_month <= month.first_day())
        .max_by_key(|b| b.start_month)
        .map(|b| b.amount)
        .filter(|amount| amount.is_positive())
}

/// The category's budget for the month containing `today` (the Categories
/// page's Budget column; blank when `None`).
#[must_use]
pub fn current(budgets: &[Budget], category: CategoryId, today: NaiveDate) -> Option<Money> {
    budget_for(budgets, category, Month::containing(today))
}

/// The category's budget for each month of `year`, January first.
#[must_use]
pub fn year_budgets(budgets: &[Budget], category: CategoryId, year: i32) -> [Option<Money>; 12] {
    std::array::from_fn(|i| {
        let number = u32::try_from(i + 1).unwrap_or(1);
        Month::new(year, number).and_then(|month| budget_for(budgets, category, month))
    })
}

/// Sum of [`budget_for`] over January to `month` of its year. `None` when
/// none of those months has a budget.
#[must_use]
pub fn budget_ytd(budgets: &[Budget], category: CategoryId, month: Month) -> Option<Money> {
    let months = usize::try_from(month.number()).unwrap_or(12);
    sum_some(
        year_budgets(budgets, category, month.year())[..months]
            .iter()
            .copied(),
    )
}

/// The category's entries, oldest month first (the Budget dialog's
/// history; show each with [`messages::budget_entry`]).
#[must_use]
pub fn history(budgets: &[Budget], category: CategoryId) -> Vec<&Budget> {
    let mut entries: Vec<&Budget> = budgets
        .iter()
        .filter(|b| b.category.id == category)
        .collect();
    entries.sort_by_key(|b| b.start_month);
    entries
}

/// Sum of the `Some` amounts, `None` when there are none.
fn sum_some(amounts: impl Iterator<Item = Option<Money>>) -> Option<Money> {
    amounts.fold(None, |sum, amount| match (sum, amount) {
        (Some(sum), Some(amount)) => Some(sum + amount),
        (sum, amount) => sum.or(amount),
    })
}

/// A budget compared with what was spent over one period.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BudgetProgress {
    /// The budget.
    pub budget: Money,
    /// Debit total over the same period.
    pub spent: Money,
    /// `budget − spent`: negative when over.
    pub left: Money,
    /// Whether more was spent than budgeted (`left` < 0).
    pub over: bool,
    /// `spent / budget` (1.0 = exactly on budget; above 1.0 when over).
    pub fraction: f64,
}

impl BudgetProgress {
    /// Compares `spent` with `budget`.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "a bar length does not need cent precision"
    )]
    pub fn new(budget: Money, spent: Money) -> Self {
        let left = budget - spent;
        let fraction = if budget.is_positive() {
            spent.cents() as f64 / budget.cents() as f64
        } else if spent.is_positive() {
            1.0
        } else {
            0.0
        };
        Self {
            budget,
            spent,
            left,
            over: left.is_negative(),
            fraction,
        }
    }

    /// How much of a bar to fill: [`fraction`](Self::fraction) clamped to
    /// 0..=1 (colour it with [`role`](Self::role) to show "over").
    #[must_use]
    pub fn fill(&self) -> f64 {
        self.fraction.clamp(0.0, 1.0)
    }

    /// The user colour for the Left cell, a Jan–Dec cell or a bar:
    /// [`ColorRole::Good`] within the budget, [`ColorRole::Bad`] over it.
    #[must_use]
    pub const fn role(&self) -> ColorRole {
        if self.over {
            ColorRole::Bad
        } else {
            ColorRole::Good
        }
    }

    /// A Left or YTD Left cell: `"✓ $304.83"` within the budget (exactly 0
    /// left included), `"✗ -$45.00"` over it. Colour the text with
    /// [`role`](Self::role).
    #[must_use]
    pub fn left_text(&self) -> String {
        messages::budget_left(self.left)
    }

    /// `"$123.45 / $600.00"`: spent and budget, as a Summary bar shows them.
    #[must_use]
    pub fn amounts(&self) -> String {
        messages::budget_amounts(self.spent, self.budget)
    }
}

/// Sums progress records: budgets and spending of the `Some` ones. `None`
/// when there are none.
fn combine(parts: impl Iterator<Item = Option<BudgetProgress>>) -> Option<BudgetProgress> {
    let (mut budget, mut spent, mut any) = (Money::ZERO, Money::ZERO, false);
    for part in parts.flatten() {
        budget += part.budget;
        spent += part.spent;
        any = true;
    }
    any.then(|| BudgetProgress::new(budget, spent))
}

/// The budget figures of one Details row (or the section total).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineBudget {
    /// The selected month: the Budget and Left cells of the month table.
    /// `None` (blank cells) when the month has no budget.
    pub month: Option<BudgetProgress>,
    /// The year-to-date table's Budget and Left, over the **budgeted**
    /// months of January to the selected month only: their budgets
    /// ([`budget_ytd`]) against the Debit spending in those same months up
    /// to today. Unbudgeted months (none or 0) add neither, so Left can
    /// differ from the YTD column minus the budget.
    pub year_to_date: Option<BudgetProgress>,
    /// Each month of the selected year, January first: a `Some` cell of the
    /// Jan–Dec grid is coloured with [`BudgetProgress::role`] instead of the
    /// section shading.
    pub by_month: [Option<BudgetProgress>; 12],
}

impl LineBudget {
    /// Explanation of the Budget and Left cells for the selected `month`:
    /// `"Budget $331.82 for Dec 2026 · spent $26.99 · $304.83 left"` (or
    /// `"… · $45.00 over"`). `None` when the month has no budget (blank
    /// cells).
    #[must_use]
    pub fn explain_month(&self, month: Month) -> Option<String> {
        self.month
            .map(|p| messages::budget_month_explain(month, p.budget, p.spent))
    }

    /// Explanation of the YTD Budget and YTD Left cells for the selected
    /// `month`, naming the budgeted months of January to `month`:
    /// `"Budgets of Jan and Mar–Dec 2026 (the months with one): $3,521.82 ·
    /// spent in those months $27.00 · $3,494.82 left"`, or `"Budgets of
    /// Jan–Mar 2026: …"` when every month so far has one
    /// ([`messages::budget_ytd_explain`]). For the section total a month
    /// counts when any category is budgeted in it. `None` when no month so
    /// far has a budget (blank cells).
    #[must_use]
    pub fn explain_year_to_date(&self, month: Month) -> Option<String> {
        let budgeted = self.by_month.map(|p| p.is_some());
        self.year_to_date
            .map(|p| messages::budget_ytd_explain(month, &budgeted, p.budget, p.spent))
    }

    /// The figures of a row with `totals` and the budget `amounts` of
    /// `month`'s year; `None` when no month has a budget.
    fn of(amounts: [Option<Money>; 12], totals: &Totals, month: Month) -> Option<Self> {
        if amounts.iter().all(Option::is_none) {
            return None;
        }
        let by_month: [Option<BudgetProgress>; 12] = std::array::from_fn(|i| {
            amounts[i].map(|budget| BudgetProgress::new(budget, totals.by_month[i]))
        });
        let index = usize::try_from(month.number() - 1).unwrap_or_default();
        Some(Self {
            month: amounts[index].map(|budget| BudgetProgress::new(budget, totals.month)),
            year_to_date: year_to_date(&amounts, totals, month),
            by_month,
        })
    }
}

/// The year-to-date comparison over the budgeted months of January to
/// `month` only: their budgets against the spending in those same months up
/// to today. Months without a budget (none or 0) add neither. `None` when
/// none of the months is budgeted.
fn year_to_date(
    amounts: &[Option<Money>; 12],
    totals: &Totals,
    month: Month,
) -> Option<BudgetProgress> {
    let months = usize::try_from(month.number()).unwrap_or(12);
    let spent_to_date = totals.by_month_to_date();
    let (mut budget, mut spent, mut any) = (Money::ZERO, Money::ZERO, false);
    for (amount, spent_in) in amounts.iter().zip(spent_to_date).take(months) {
        if let Some(amount) = amount {
            budget += *amount;
            spent += spent_in;
            any = true;
        }
    }
    any.then(|| BudgetProgress::new(budget, spent))
}

impl Details {
    /// Whether `section` can carry budgets at all: the Debit section of the
    /// Category view.
    #[must_use]
    pub fn budgets_apply(&self, section: &Section) -> bool {
        self.view == DetailsView::Category && section.flow == Flow::Debit
    }

    /// Whether the tables of `section` get the Budget and Left columns:
    /// it [carries budgets](Self::budgets_apply) and some category or group
    /// has a budget in a month of the selected year.
    #[must_use]
    pub fn shows_budgets<'b>(&self, section: &Section, budgets: impl Into<BudgetBook<'b>>) -> bool {
        self.total_budget(section, budgets).is_some()
    }

    /// The budget figures of `line` (a row of `section`, e.g. from
    /// [`Details::rows`] or [`Details::grouped_rows`]: a group row reads its
    /// group's budget). `None` (blank cells, normal shading) unless budgets
    /// [apply](Self::budgets_apply) and the row has a budget in some month of
    /// the selected year.
    #[must_use]
    pub fn line_budget<'b>(
        &self,
        section: &Section,
        line: &Line,
        budgets: impl Into<BudgetBook<'b>>,
    ) -> Option<LineBudget> {
        if !self.budgets_apply(section) {
            return None;
        }
        let book = budgets.into();
        let target = match line.kind {
            LineKind::Group { id, .. } => BudgetTarget::Group(id),
            LineKind::Plain | LineKind::Member => BudgetTarget::Category(CategoryId(line.id())),
        };
        LineBudget::of(
            book.year_amounts(target, self.month.year()),
            &line.totals,
            self.month,
        )
    }

    /// The section total row's budget figures: for each period, the budgets
    /// of the groups and categories budgeted in it, against their spending
    /// only (whether or not their rows are listed). A category's budget is
    /// left out of a month its group is budgeted in. `None` when nothing in
    /// the section is budgeted that year.
    #[must_use]
    pub fn total_budget<'b>(
        &self,
        section: &Section,
        budgets: impl Into<BudgetBook<'b>>,
    ) -> Option<LineBudget> {
        if !self.budgets_apply(section) {
            return None;
        }
        let book = budgets.into();
        let year = self.month.year();
        let line_totals = |id: i64| {
            section
                .lines
                .iter()
                .find(|l| l.id() == id)
                .map(|l| l.totals)
                .unwrap_or_default()
        };
        let mut parts: Vec<LineBudget> = book
            .budgeted_groups()
            .filter_map(|group| {
                let totals = group_totals(section, group);
                LineBudget::of(
                    book.year_amounts(BudgetTarget::Group(group.id), year),
                    &totals,
                    self.month,
                )
            })
            .collect();
        parts.extend(
            budgeted_categories(book.budgets)
                .into_iter()
                .filter_map(|category| {
                    LineBudget::of(
                        book.uncovered_amounts(category.id, year),
                        &line_totals(category.id.0),
                        self.month,
                    )
                }),
        );
        if parts.is_empty() {
            return None;
        }
        Some(LineBudget {
            month: combine(parts.iter().map(|p| p.month)),
            year_to_date: combine(parts.iter().map(|p| p.year_to_date)),
            by_month: std::array::from_fn(|i| combine(parts.iter().map(|p| p.by_month[i]))),
        })
    }
}

/// The sums of `group`'s categories in `section`.
fn group_totals(section: &Section, group: &CategoryGroup) -> Totals {
    let mut totals = Totals::default();
    for line in section
        .lines
        .iter()
        .filter(|l| group.categories.iter().any(|c| c.0 == l.id()))
    {
        totals.merge(&line.totals);
    }
    totals
}

/// Each category with at least one entry, once, in `budgets` order.
fn budgeted_categories(budgets: &[Budget]) -> Vec<&Category> {
    let mut categories: Vec<&Category> = Vec::new();
    for budget in budgets {
        if !categories.iter().any(|c| c.id == budget.category.id) {
            categories.push(&budget.category);
        }
    }
    categories
}

/// One bar of the Summary page's Budgets panel.
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetBar {
    /// The category or group.
    pub target: BudgetTarget,
    /// Its name; a group's is [`messages::group_bar_name`] (`Food (group)`).
    pub name: String,
    /// The month's budget against its Debit total. Label it with
    /// [`BudgetProgress::amounts`], fill it to [`BudgetProgress::fill`] and
    /// colour it with [`BudgetProgress::role`] (red past 100%).
    pub progress: BudgetProgress,
}

/// The Summary page's Budgets panel for one month (title
/// [`messages::BUDGETS_TITLE`]).
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetsPanel {
    /// The month shown.
    pub month: Month,
    /// One bar per category with a budget that month, by name ignoring case.
    pub bars: Vec<BudgetBar>,
    /// All the bars' budgets against all their spending.
    pub total: BudgetProgress,
}

impl BudgetsPanel {
    /// The panel for `month`, spending as the Details page counts it
    /// (`today` only matters for the year to date, unused here, so a
    /// future-dated transaction in the month counts): one bar per group and
    /// per category with a budget that month. `None` when nothing has a
    /// budget that month: the panel is hidden. The total leaves out the
    /// categories whose group is budgeted that month (their bars still show).
    #[must_use]
    pub fn build<'b>(
        budgets: impl Into<BudgetBook<'b>>,
        transactions: &[Transaction],
        month: Month,
        today: NaiveDate,
    ) -> Option<Self> {
        let book = budgets.into();
        let details = Details::build(transactions, month, today, DetailsView::Category);
        let spent_on = |category: CategoryId| {
            details
                .debit
                .lines
                .iter()
                .find(|l| l.id() == category.0)
                .map_or(Money::ZERO, |l| l.totals.month)
        };
        // (sort key, bar, counted in the total)
        let mut bars: Vec<(String, BudgetBar, bool)> = book
            .budgeted_groups()
            .filter_map(|group| {
                let budget = book.budget_for(BudgetTarget::Group(group.id), month)?;
                let spent = group_totals(&details.debit, group).month;
                Some((
                    group.name.to_lowercase(),
                    BudgetBar {
                        target: BudgetTarget::Group(group.id),
                        name: messages::group_bar_name(&group.name),
                        progress: BudgetProgress::new(budget, spent),
                    },
                    true,
                ))
            })
            .collect();
        bars.extend(
            budgeted_categories(book.budgets)
                .into_iter()
                .filter_map(|category| {
                    let budget = budget_for(book.budgets, category.id, month)?;
                    let covered = group_of(book.groups, category.id).is_some_and(|g| {
                        book.budget_for(BudgetTarget::Group(g.id), month).is_some()
                    });
                    Some((
                        category.name.to_lowercase(),
                        BudgetBar {
                            target: BudgetTarget::Category(category.id),
                            name: category.name.clone(),
                            progress: BudgetProgress::new(budget, spent_on(category.id)),
                        },
                        !covered,
                    ))
                }),
        );
        bars.sort_by(|a, b| a.0.cmp(&b.0));
        let total = combine(
            bars.iter()
                .filter(|(_, _, counted)| *counted)
                .map(|(_, bar, _)| Some(bar.progress)),
        )?;
        let bars = bars.into_iter().map(|(_, bar, _)| bar).collect();
        Some(Self { month, bars, total })
    }

    /// `Spent $1,234.56 of $2,000.00 · $765.44 left` (or `· $120.00 over`).
    #[must_use]
    pub fn total_line(&self) -> String {
        messages::budget_total(self.total.spent, self.total.budget)
    }
}

/// Why the Budget dialog's Save was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BudgetFormError {
    /// The amount isn't a number.
    #[error("{}", messages::BUDGET_BAD_AMOUNT)]
    BadAmount,
    /// The amount is below zero.
    #[error("{}", messages::BUDGET_NEGATIVE)]
    Negative,
}

/// The Budget dialog of one category or group: Amount and From month.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetForm {
    /// The category or group whose budget is being set.
    pub target: BudgetTarget,
    /// Amount text; blank saves 0, i.e. no budget from `month` on.
    pub amount: String,
    /// The month the amount starts.
    pub month: Month,
}

impl BudgetForm {
    /// A dialog for `category`: From month is the month of `today`, Amount
    /// that month's budget (blank when none).
    #[must_use]
    pub fn new(category: CategoryId, budgets: &[Budget], today: NaiveDate) -> Self {
        let month = Month::containing(today);
        Self {
            target: BudgetTarget::Category(category),
            amount: budget_for(budgets, category, month)
                .map(Money::to_input_string)
                .unwrap_or_default(),
            month,
        }
    }

    /// A dialog for `group`, like [`BudgetForm::new`].
    #[must_use]
    pub fn for_group(group: CategoryGroupId, budgets: &[GroupBudget], today: NaiveDate) -> Self {
        let month = Month::containing(today);
        Self {
            target: BudgetTarget::Group(group),
            amount: group_budget_for(budgets, group, month)
                .map(Money::to_input_string)
                .unwrap_or_default(),
            month,
        }
    }

    /// The dialog's history: the target's entries, oldest month first, each
    /// with its text and what its Remove sends.
    #[must_use]
    pub fn history<'b>(&self, budgets: impl Into<BudgetBook<'b>>) -> Vec<BudgetHistoryLine> {
        let book = budgets.into();
        let mut entries: Vec<(NaiveDate, Money)> = match self.target {
            BudgetTarget::Category(id) => book
                .budgets
                .iter()
                .filter(|b| b.category.id == id)
                .map(|b| (b.start_month, b.amount))
                .collect(),
            BudgetTarget::Group(id) => book
                .group_budgets
                .iter()
                .filter(|b| b.group == id)
                .map(|b| (b.start_month, b.amount))
                .collect(),
        };
        entries.sort_by_key(|(start, _)| *start);
        entries
            .into_iter()
            .map(|(start_month, amount)| BudgetHistoryLine {
                text: messages::budget_entry_text(start_month, amount),
                removal: BudgetChange {
                    from_month: start_month,
                    amount: None,
                },
            })
            .collect()
    }

    /// What Save sends (`PUT /categories/{id}/budget`).
    ///
    /// # Errors
    ///
    /// [`BudgetFormError::BadAmount`] for text that isn't an amount,
    /// [`BudgetFormError::Negative`] below zero.
    pub fn to_change(&self) -> Result<BudgetChange, BudgetFormError> {
        let amount = if self.amount.trim().is_empty() {
            Money::ZERO
        } else {
            Money::parse(&self.amount).map_err(|_| BudgetFormError::BadAmount)?
        };
        if amount.is_negative() {
            return Err(BudgetFormError::Negative);
        }
        Ok(BudgetChange {
            from_month: self.month.first_day(),
            amount: Some(amount),
        })
    }

    /// What a history line's Remove sends: delete exactly that entry.
    #[must_use]
    pub const fn removal(entry: &Budget) -> BudgetChange {
        BudgetChange {
            from_month: entry.start_month,
            amount: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Account;
    use crate::model::fixtures::{account, budget, category, date, transaction};

    fn groceries() -> Category {
        category(10, "Groceries")
    }

    fn fuel() -> Category {
        category(11, "Fuel")
    }

    fn month(y: i32, m: u32) -> Month {
        Month::new(y, m).unwrap()
    }

    fn cents(c: i64) -> Money {
        Money::from_cents(c)
    }

    /// Groceries: $500 from Jan 2026, $600 from Jun 2026, nothing from
    /// Oct 2026. Fuel: $100 from Mar 2026.
    fn budgets() -> Vec<Budget> {
        vec![
            budget(1, &groceries(), date(2026, 6, 1), 60_000),
            budget(2, &groceries(), date(2026, 1, 1), 50_000),
            budget(3, &groceries(), date(2026, 10, 1), 0),
            budget(4, &fuel(), date(2026, 3, 1), 10_000),
        ]
    }

    fn untracked(id: i64, name: &str) -> Account {
        Account {
            tracked: false,
            ..account(id, name)
        }
    }

    fn spend(id: i64, day: NaiveDate, c: i64, cat: &Category) -> Transaction {
        let mut t = transaction(
            id,
            day,
            "x",
            c,
            &account(1, "Checking"),
            &untracked(2, "Shop"),
        );
        t.category = cat.clone();
        t
    }

    /// Groceries: $550 in Jun 2026, $700 in Jul 2026 (over), $20 future-dated
    /// in Jul. Fuel: $40 in Jul. Income in Jul (never counted).
    fn transactions() -> Vec<Transaction> {
        let mut pay = transaction(
            9,
            date(2026, 7, 1),
            "pay",
            900_000,
            &untracked(3, "Employer"),
            &account(1, "Checking"),
        );
        pay.category = groceries();
        vec![
            spend(1, date(2026, 6, 10), 55_000, &groceries()),
            spend(2, date(2026, 7, 10), 70_000, &groceries()),
            spend(3, date(2026, 7, 30), 2_000, &groceries()),
            spend(4, date(2026, 7, 5), 4_000, &fuel()),
            pay,
        ]
    }

    fn today() -> NaiveDate {
        date(2026, 7, 20)
    }

    fn july() -> Details {
        Details::build(
            &transactions(),
            month(2026, 7),
            today(),
            DetailsView::Category,
        )
    }

    fn row<'a>(details: &'a Details, name: &str) -> &'a Line {
        details.debit.lines.iter().find(|l| l.name == name).unwrap()
    }

    mod budget_for {
        use super::*;

        #[test]
        fn none_before_the_first_entry() {
            assert_eq!(
                budget_for(&budgets(), groceries().id, month(2025, 12)),
                None
            );
        }

        #[test]
        fn first_entry_applies_from_its_month() {
            assert_eq!(
                budget_for(&budgets(), groceries().id, month(2026, 5)),
                Some(cents(50_000))
            );
        }

        #[test]
        fn later_entry_replaces_it_from_its_month() {
            assert_eq!(
                budget_for(&budgets(), groceries().id, month(2026, 6)),
                Some(cents(60_000))
            );
        }

        #[test]
        fn zero_entry_means_no_budget() {
            assert_eq!(budget_for(&budgets(), groceries().id, month(2027, 2)), None);
        }

        #[test]
        fn other_categories_have_none() {
            assert_eq!(budget_for(&budgets(), CategoryId(99), month(2026, 6)), None);
        }

        #[test]
        fn current_uses_the_month_of_today() {
            assert_eq!(
                current(&budgets(), fuel().id, date(2026, 3, 31)),
                Some(cents(10_000))
            );
        }
    }

    mod ytd {
        use super::*;

        #[test]
        fn sums_each_months_budget_through_the_month() {
            // Jan–May $500, Jun–Jul $600.
            assert_eq!(
                budget_ytd(&budgets(), groceries().id, month(2026, 7)),
                Some(cents(5 * 50_000 + 2 * 60_000))
            );
        }

        #[test]
        fn skips_months_without_a_budget() {
            assert_eq!(
                budget_ytd(&budgets(), fuel().id, month(2026, 4)),
                Some(cents(20_000))
            );
        }

        #[test]
        fn is_none_when_no_month_has_one() {
            assert_eq!(budget_ytd(&budgets(), fuel().id, month(2026, 2)), None);
        }
    }

    #[test]
    fn history_is_oldest_first_for_the_category() {
        let months: Vec<NaiveDate> = history(&budgets(), groceries().id)
            .iter()
            .map(|b| b.start_month)
            .collect();
        assert_eq!(
            months,
            [date(2026, 1, 1), date(2026, 6, 1), date(2026, 10, 1)]
        );
    }

    #[test]
    fn start_cannot_have_a_budget() {
        assert!(!can_budget(&category(2, crate::model::START_CATEGORY)));
    }

    #[test]
    fn other_can_have_a_budget() {
        assert!(can_budget(&category(1, crate::model::OTHER_CATEGORY)));
    }

    mod progress {
        use super::*;

        #[test]
        fn within_budget() {
            let p = BudgetProgress::new(cents(60_000), cents(15_000));
            assert_eq!(
                (p.left, p.over, p.fraction, p.role()),
                (cents(45_000), false, 0.25, ColorRole::Good)
            );
        }

        #[test]
        fn over_budget() {
            let p = BudgetProgress::new(cents(10_000), cents(15_000));
            assert_eq!(
                (p.left, p.over, p.fraction, p.fill(), p.role()),
                (cents(-5_000), true, 1.5, 1.0, ColorRole::Bad)
            );
        }

        #[test]
        fn exactly_on_budget_is_not_over() {
            assert!(!BudgetProgress::new(cents(100), cents(100)).over);
        }

        #[test]
        fn left_text_within_budget_is_ticked() {
            assert_eq!(
                BudgetProgress::new(cents(33_182), cents(2_699)).left_text(),
                "✓ $304.83"
            );
        }

        #[test]
        fn left_text_exactly_on_budget_is_ticked() {
            assert_eq!(
                BudgetProgress::new(cents(100), cents(100)).left_text(),
                "✓ $0.00"
            );
        }

        #[test]
        fn left_text_over_budget_is_crossed() {
            assert_eq!(
                BudgetProgress::new(cents(10_000), cents(14_500)).left_text(),
                "✗ -$45.00"
            );
        }

        #[test]
        fn amounts_text() {
            assert_eq!(
                BudgetProgress::new(cents(60_000), cents(12_345)).amounts(),
                "$123.45 / $600.00"
            );
        }
    }

    mod details {
        use super::*;

        #[test]
        fn month_compares_the_months_debit_including_future_dated() {
            let d = july();
            let b = d
                .line_budget(&d.debit, row(&d, "Groceries"), &budgets())
                .unwrap();
            assert_eq!(
                b.month,
                Some(BudgetProgress::new(cents(60_000), cents(72_000)))
            );
        }

        #[test]
        fn year_to_date_compares_with_budget_ytd_up_to_today() {
            let d = july();
            let b = d
                .line_budget(&d.debit, row(&d, "Groceries"), &budgets())
                .unwrap();
            assert_eq!(
                b.year_to_date,
                Some(BudgetProgress::new(cents(370_000), cents(125_000)))
            );
        }

        /// "Gifts": $100 a month from Jun 2026 only, $5,000 spent in each of
        /// Jan–May, $50 in Jun, $80 in Jul (plus $900 future-dated in Jul).
        fn gifts() -> (Vec<Budget>, Details) {
            let gifts = category(12, "Gifts");
            let budgets = vec![budget(9, &gifts, date(2026, 6, 1), 10_000)];
            let mut txns: Vec<Transaction> = (1..=5)
                .map(|m| spend(30 + i64::from(m), date(2026, m, 15), 500_000, &gifts))
                .collect();
            txns.push(spend(40, date(2026, 6, 15), 5_000, &gifts));
            txns.push(spend(41, date(2026, 7, 15), 8_000, &gifts));
            txns.push(spend(42, date(2026, 7, 25), 90_000, &gifts));
            let d = Details::build(&txns, month(2026, 7), today(), DetailsView::Category);
            (budgets, d)
        }

        #[test]
        fn year_to_date_counts_only_budgeted_months() {
            let (budgets, d) = gifts();
            let b = d.line_budget(&d.debit, row(&d, "Gifts"), &budgets).unwrap();
            assert_eq!(
                b.year_to_date,
                Some(BudgetProgress::new(cents(20_000), cents(13_000)))
            );
        }

        #[test]
        fn year_to_date_is_not_over_because_of_unbudgeted_months() {
            let (budgets, d) = gifts();
            let b = d.line_budget(&d.debit, row(&d, "Gifts"), &budgets).unwrap();
            assert!(!b.year_to_date.unwrap().over);
        }

        #[test]
        fn year_to_date_skips_zero_months() {
            let gifts = category(12, "Gifts");
            let budgets = vec![
                budget(9, &gifts, date(2026, 1, 1), 10_000),
                budget(10, &gifts, date(2026, 3, 1), 0),
                budget(11, &gifts, date(2026, 7, 1), 10_000),
            ];
            let txns: Vec<Transaction> = (1..=7)
                .map(|m| spend(30 + i64::from(m), date(2026, m, 2), 1_000, &gifts))
                .collect();
            let d = Details::build(&txns, month(2026, 7), today(), DetailsView::Category);
            let b = d.line_budget(&d.debit, row(&d, "Gifts"), &budgets).unwrap();
            // Jan, Feb and Jul are budgeted.
            assert_eq!(
                b.year_to_date,
                Some(BudgetProgress::new(cents(30_000), cents(3_000)))
            );
        }

        #[test]
        fn total_year_to_date_counts_only_budgeted_months() {
            let (budgets, d) = gifts();
            let total = d.total_budget(&d.debit, &budgets).unwrap();
            assert_eq!(
                total.year_to_date,
                Some(BudgetProgress::new(cents(20_000), cents(13_000)))
            );
        }

        #[test]
        fn grid_has_a_cell_per_budgeted_month() {
            let d = july();
            let b = d
                .line_budget(&d.debit, row(&d, "Fuel"), &budgets())
                .unwrap();
            let budgeted: Vec<bool> = b.by_month.iter().map(Option::is_some).collect();
            assert_eq!(
                budgeted,
                [
                    false, false, true, true, true, true, true, true, true, true, true, true
                ]
            );
        }

        #[test]
        fn grid_cell_is_over_when_the_month_is() {
            let d = july();
            let b = d
                .line_budget(&d.debit, row(&d, "Groceries"), &budgets())
                .unwrap();
            assert_eq!(
                (b.by_month[5].unwrap().over, b.by_month[6].unwrap().over),
                (false, true)
            );
        }

        #[test]
        fn unbudgeted_category_has_none() {
            let mut txns = transactions();
            txns.push(spend(20, date(2026, 7, 2), 500, &category(12, "Gifts")));
            let d = Details::build(&txns, month(2026, 7), today(), DetailsView::Category);
            assert_eq!(d.line_budget(&d.debit, row(&d, "Gifts"), &budgets()), None);
        }

        #[test]
        fn income_section_has_none() {
            let d = july();
            let line = &d.income.lines[0];
            assert_eq!(d.line_budget(&d.income, line, &budgets()), None);
        }

        #[test]
        fn account_view_has_none() {
            let d = Details::build(
                &transactions(),
                month(2026, 7),
                today(),
                DetailsView::Account,
            );
            assert!(!d.shows_budgets(&d.debit, &budgets()));
        }

        #[test]
        fn debit_shows_budgets_when_any_month_of_the_year_has_one() {
            let d = july();
            assert!(d.shows_budgets(&d.debit, &budgets()));
        }

        #[test]
        fn no_budgets_no_columns() {
            let d = july();
            assert!(!d.shows_budgets(&d.debit, &[]));
        }

        #[test]
        fn total_sums_budgeted_categories_only() {
            let mut txns = transactions();
            txns.push(spend(20, date(2026, 7, 2), 99_900, &category(12, "Gifts")));
            let d = Details::build(&txns, month(2026, 7), today(), DetailsView::Category);
            let total = d.total_budget(&d.debit, &budgets()).unwrap();
            assert_eq!(
                total.month,
                Some(BudgetProgress::new(cents(70_000), cents(76_000)))
            );
        }

        #[test]
        fn total_counts_budgeted_categories_without_spending() {
            let d = Details::build(&[], month(2026, 7), today(), DetailsView::Category);
            let total = d.total_budget(&d.debit, &budgets()).unwrap();
            assert_eq!(
                total.month,
                Some(BudgetProgress::new(cents(70_000), Money::ZERO))
            );
        }
    }

    mod explain {
        use super::*;

        fn groceries_in(d: &Details) -> LineBudget {
            d.line_budget(&d.debit, row(d, "Groceries"), &budgets())
                .unwrap()
        }

        fn in_month(m: Month) -> Details {
            Details::build(&transactions(), m, today(), DetailsView::Category)
        }

        #[test]
        fn month_over() {
            assert_eq!(
                groceries_in(&july()).explain_month(month(2026, 7)).unwrap(),
                "Budget $600.00 for Jul 2026 · spent $720.00 · $120.00 over"
            );
        }

        #[test]
        fn month_left() {
            let m = month(2026, 6);
            assert_eq!(
                groceries_in(&in_month(m)).explain_month(m).unwrap(),
                "Budget $600.00 for Jun 2026 · spent $550.00 · $50.00 left"
            );
        }

        #[test]
        fn month_without_a_budget_has_none() {
            let m = month(2026, 1);
            let d = in_month(m);
            let fuel = d.line_budget(&d.debit, row(&d, "Fuel"), &budgets());
            // Fuel has budgets from March, so the row has figures but January none.
            assert_eq!(fuel.map(|b| b.explain_month(m)), Some(None));
        }

        #[test]
        fn month_with_a_zero_budget_has_none() {
            let m = month(2026, 10);
            assert_eq!(groceries_in(&in_month(m)).explain_month(m), None);
        }

        #[test]
        fn year_to_date_when_every_month_has_one() {
            assert_eq!(
                groceries_in(&july())
                    .explain_year_to_date(month(2026, 7))
                    .unwrap(),
                "Budgets of Jan–Jul 2026: $3,700.00 · spent $1,250.00 · $2,450.00 left"
            );
        }

        #[test]
        fn year_to_date_in_january() {
            let m = month(2026, 1);
            assert_eq!(
                groceries_in(&in_month(m)).explain_year_to_date(m).unwrap(),
                "Budget of Jan 2026: $500.00 · spent $0.00 · $500.00 left"
            );
        }

        #[test]
        fn year_to_date_without_budgeted_months_has_none() {
            let m = month(2026, 2);
            let d = in_month(m);
            let fuel = d.line_budget(&d.debit, row(&d, "Fuel"), &budgets());
            assert_eq!(fuel.map(|b| b.explain_year_to_date(m)), Some(None));
        }

        #[test]
        fn year_to_date_names_only_budgeted_months() {
            let gifts = category(12, "Gifts");
            let budgets = vec![
                budget(9, &gifts, date(2026, 1, 1), 10_000),
                budget(10, &gifts, date(2026, 3, 1), 0),
                budget(11, &gifts, date(2026, 7, 1), 10_000),
            ];
            let txns: Vec<Transaction> = (1..=7)
                .map(|m| spend(30 + i64::from(m), date(2026, m, 2), 1_000, &gifts))
                .collect();
            let d = Details::build(&txns, month(2026, 7), today(), DetailsView::Category);
            let b = d.line_budget(&d.debit, row(&d, "Gifts"), &budgets).unwrap();
            assert_eq!(
                b.explain_year_to_date(month(2026, 7)).unwrap(),
                "Budgets of Jan–Feb and Jul 2026 (the months with one): $300.00 · \
                 spent in those months $30.00 · $270.00 left"
            );
        }

        #[test]
        fn total_row_explains_too() {
            let d = july();
            let total = d.total_budget(&d.debit, &budgets()).unwrap();
            assert_eq!(
                (
                    total.explain_month(month(2026, 7)).unwrap(),
                    total.explain_year_to_date(month(2026, 7)).unwrap()
                ),
                (
                    "Budget $700.00 for Jul 2026 · spent $760.00 · $60.00 over".to_owned(),
                    "Budgets of Jan–Jul 2026: $4,200.00 · spent $1,290.00 · $2,910.00 left"
                        .to_owned()
                )
            );
        }
    }

    mod panel {
        use super::*;

        fn panel(m: Month) -> Option<BudgetsPanel> {
            BudgetsPanel::build(&budgets(), &transactions(), m, today())
        }

        #[test]
        fn has_a_bar_per_budgeted_category_by_name() {
            let names: Vec<String> = panel(month(2026, 7))
                .unwrap()
                .bars
                .into_iter()
                .map(|b| b.name)
                .collect();
            assert_eq!(names, ["Fuel", "Groceries"]);
        }

        #[test]
        fn bar_compares_the_months_debit() {
            let bar = &panel(month(2026, 7)).unwrap().bars[1];
            assert_eq!(
                bar.progress,
                BudgetProgress::new(cents(60_000), cents(72_000))
            );
        }

        #[test]
        fn total_line_says_what_is_left_or_over() {
            assert_eq!(
                panel(month(2026, 7)).unwrap().total_line(),
                "Spent $760.00 of $700.00 · $60.00 over"
            );
        }

        #[test]
        fn leaves_out_categories_without_a_budget_that_month() {
            let names: Vec<String> = panel(month(2026, 2))
                .unwrap()
                .bars
                .into_iter()
                .map(|b| b.name)
                .collect();
            assert_eq!(names, ["Groceries"]);
        }

        #[test]
        fn hidden_when_nothing_is_budgeted_that_month() {
            assert_eq!(panel(month(2025, 12)), None);
        }
    }

    mod form {
        use super::*;

        #[test]
        fn new_starts_this_month_with_its_budget() {
            let form = BudgetForm::new(groceries().id, &budgets(), today());
            assert_eq!(
                (form.amount.as_str(), form.month),
                ("600.00", month(2026, 7))
            );
        }

        #[test]
        fn new_is_blank_without_a_budget() {
            assert_eq!(
                BudgetForm::new(CategoryId(99), &budgets(), today()).amount,
                ""
            );
        }

        #[test]
        fn saves_the_amount_from_the_first_of_the_month() {
            let form = BudgetForm {
                target: BudgetTarget::Category(groceries().id),
                amount: "650".into(),
                month: month(2026, 8),
            };
            assert_eq!(
                form.to_change(),
                Ok(BudgetChange {
                    from_month: date(2026, 8, 1),
                    amount: Some(cents(65_000)),
                })
            );
        }

        #[test]
        fn blank_amount_saves_zero() {
            let form = BudgetForm {
                target: BudgetTarget::Category(groceries().id),
                amount: "  ".into(),
                month: month(2026, 8),
            };
            assert_eq!(form.to_change().map(|c| c.amount), Ok(Some(Money::ZERO)));
        }

        #[test]
        fn refuses_text() {
            let form = BudgetForm {
                target: BudgetTarget::Category(groceries().id),
                amount: "lots".into(),
                month: month(2026, 8),
            };
            assert_eq!(form.to_change(), Err(BudgetFormError::BadAmount));
        }

        #[test]
        fn refuses_negative() {
            let form = BudgetForm {
                target: BudgetTarget::Category(groceries().id),
                amount: "-5".into(),
                month: month(2026, 8),
            };
            assert_eq!(form.to_change(), Err(BudgetFormError::Negative));
        }

        #[test]
        fn removal_deletes_exactly_that_entry() {
            assert_eq!(
                BudgetForm::removal(&budgets()[0]),
                BudgetChange {
                    from_month: date(2026, 6, 1),
                    amount: None,
                }
            );
        }
    }

    mod groups {
        use super::*;
        use crate::details::RowScope;
        use crate::model::fixtures::{group, group_budget};

        fn food() -> CategoryGroup {
            group(20, "Food", &[&groceries(), &fuel()])
        }

        /// Food: $800 a month from `start`.
        fn food_budgets(start: NaiveDate) -> Vec<GroupBudget> {
            vec![group_budget(1, &food(), start, 80_000)]
        }

        fn group_line(details: &Details, open: bool) -> Line {
            let opened = if open { vec![food().id] } else { Vec::new() };
            details
                .grouped_rows(
                    &details.debit,
                    RowScope::Active,
                    &[],
                    &[],
                    &[food()],
                    &opened,
                )
                .into_iter()
                .find(|l| l.group().is_some())
                .unwrap()
        }

        #[test]
        fn a_group_row_sums_its_categories() {
            assert_eq!(group_line(&july(), false).totals.month, cents(76_000));
        }

        #[test]
        fn a_group_row_reads_the_group_budget() {
            let budgets = budgets();
            let groups = [food()];
            let group_budgets = food_budgets(date(2026, 1, 1));
            let book = BudgetBook {
                budgets: &budgets,
                groups: &groups,
                group_budgets: &group_budgets,
            };
            let d = july();
            let progress = d
                .line_budget(&d.debit, &group_line(&d, false), book)
                .and_then(|b| b.month)
                .unwrap();
            assert_eq!(
                (progress.budget, progress.spent),
                (cents(80_000), cents(76_000))
            );
        }

        #[test]
        fn the_total_counts_a_budgeted_group_instead_of_its_categories() {
            let budgets = budgets();
            let groups = [food()];
            let group_budgets = food_budgets(date(2026, 1, 1));
            let book = BudgetBook {
                budgets: &budgets,
                groups: &groups,
                group_budgets: &group_budgets,
            };
            let d = july();
            let month = d
                .total_budget(&d.debit, book)
                .and_then(|b| b.month)
                .unwrap();
            assert_eq!((month.budget, month.spent), (cents(80_000), cents(76_000)));
        }

        #[test]
        fn categories_count_in_months_their_group_has_no_budget() {
            let budgets = budgets();
            let groups = [food()];
            let group_budgets = food_budgets(date(2026, 8, 1));
            let book = BudgetBook {
                budgets: &budgets,
                groups: &groups,
                group_budgets: &group_budgets,
            };
            let d = july();
            let month = d
                .total_budget(&d.debit, book)
                .and_then(|b| b.month)
                .unwrap();
            assert_eq!(month.budget, cents(70_000));
        }

        #[test]
        fn the_panel_shows_the_group_bar_and_counts_it_once() {
            let budgets = budgets();
            let groups = [food()];
            let group_budgets = food_budgets(date(2026, 1, 1));
            let book = BudgetBook {
                budgets: &budgets,
                groups: &groups,
                group_budgets: &group_budgets,
            };
            let panel =
                BudgetsPanel::build(book, &transactions(), month(2026, 7), today()).unwrap();
            assert_eq!(
                (
                    panel
                        .bars
                        .iter()
                        .map(|b| b.name.as_str())
                        .collect::<Vec<_>>(),
                    panel.total.budget
                ),
                (vec!["Food (group)", "Fuel", "Groceries"], cents(80_000))
            );
        }

        #[test]
        fn group_form_prefills_and_lists_its_history() {
            let group_budgets = food_budgets(date(2026, 1, 1));
            let form = BudgetForm::for_group(food().id, &group_budgets, today());
            let book = BudgetBook {
                group_budgets: &group_budgets,
                ..BudgetBook::default()
            };
            assert_eq!(
                (
                    form.amount.as_str(),
                    form.history(book)
                        .into_iter()
                        .map(|l| l.text)
                        .collect::<Vec<_>>()
                ),
                ("800.00", vec!["$800.00 from Jan 2026".to_owned()])
            );
        }

        #[test]
        fn category_form_history_matches_the_entries() {
            let budgets = budgets();
            let form = BudgetForm::new(groceries().id, &budgets, today());
            assert_eq!(form.history(&budgets).len(), 3);
        }
    }
}
