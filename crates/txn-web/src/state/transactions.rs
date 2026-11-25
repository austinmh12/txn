//! Filter bar and sortable headers of the Transactions page.

use txn_core::{AccountId, CategoryId, SortColumn, TransactionFilter, TransactionView, parse_date};

use super::format::parse_id;

/// A change from the filter bar or a header click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterAction {
    /// New search text.
    Text(String),
    /// New category `<select>` value (empty for any).
    Category(String),
    /// New account `<select>` value (empty for any).
    Account(String),
    /// New "from date" input value (empty for no limit).
    DateFrom(String),
    /// New "to date" input value (empty for no limit).
    DateTo(String),
    /// A column header was clicked.
    Sort(SortColumn),
    /// Reset every filter (sort is kept).
    Clear,
}

/// Applies a filter bar change or header click to `view`.
pub fn apply_filter(view: &mut TransactionView, action: FilterAction) {
    let filter = &mut view.filter;
    match action {
        FilterAction::Text(text) => filter.text = text,
        FilterAction::Category(value) => filter.category_id = parse_id(&value).map(CategoryId),
        FilterAction::Account(value) => filter.account_id = parse_id(&value).map(AccountId),
        FilterAction::DateFrom(value) => filter.date_from = parse_date(&value),
        FilterAction::DateTo(value) => filter.date_to = parse_date(&value),
        FilterAction::Sort(column) => view.toggle_sort(column),
        FilterAction::Clear => *filter = TransactionFilter::default(),
    }
}

/// Header text for `column`, with ▲/▼ on the sorted column.
pub fn header_label(view: &TransactionView, column: SortColumn) -> String {
    if view.sort == column {
        format!("{} {}", column.label(), view.direction.indicator())
    } else {
        column.label().to_owned()
    }
}

#[cfg(test)]
#[path = "tests/transactions.rs"]
mod tests;
