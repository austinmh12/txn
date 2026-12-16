//! Filter bar, sortable headers and "apply to matching" edits of the
//! Transactions page.

use chrono::NaiveDate;
use txn_core::bulk::{
    self, AmountRule, BulkEdit, BulkScope, DescriptionRename, UpdateWithMatching,
};
use txn_core::messages::capitalise;
use txn_core::{
    AccountId, CategoryId, Snapshot, SortColumn, SortDirection, Transaction, TransactionFilter,
    TransactionView, parse_date,
};

use super::api::ApiRequest;
use super::entry::EntryState;
use super::error::UiError;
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
    /// The phone "Sort by" select picked this value (see [`sort_value`]).
    SortBy(String),
    /// The phone sort-direction button was pressed.
    FlipSort,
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
        FilterAction::SortBy(value) => {
            if let Some(column) = parse_sort(&value)
                && column != view.sort
            {
                view.toggle_sort(column);
            }
        }
        FilterAction::FlipSort => view.direction = view.direction.flipped(),
        FilterAction::Clear => *filter = TransactionFilter::default(),
    }
}

/// The `<option value>` of `column` in the phone "Sort by" select.
pub fn sort_value(column: SortColumn) -> String {
    column.label().to_owned()
}

/// The column a "Sort by" option value names.
pub fn parse_sort(value: &str) -> Option<SortColumn> {
    SortColumn::ALL
        .into_iter()
        .find(|column| column.label() == value)
}

/// Text of the phone sort-direction button: the current order with its
/// arrow (dates read "Newest first" / "Oldest first").
pub fn direction_label(view: &TransactionView) -> String {
    let words = match (view.sort, view.direction) {
        (SortColumn::Date, SortDirection::Descending) => "Newest first",
        (SortColumn::Date, SortDirection::Ascending) => "Oldest first",
        (_, SortDirection::Ascending) => "Ascending",
        (_, SortDirection::Descending) => "Descending",
    };
    format!("{words} {}", view.direction.indicator())
}

/// Header text for `column`, with ▲/▼ on the sorted column.
pub fn header_label(view: &TransactionView, column: SortColumn) -> String {
    if view.sort == column {
        format!("{} {}", column.label(), view.direction.indicator())
    } else {
        column.label().to_owned()
    }
}

/// The "Also apply to N other transactions…" label while editing; `None`
/// when no other transaction matches the one being edited.
///
/// Follows the dialog's current values and `scope` (core's
/// `apply_label_for`), so call it again whenever either changes. While the
/// form can't be read as a draft, it counts every match.
pub fn apply_label(
    state: &EntryState,
    data: &Snapshot,
    scope: BulkScope,
    rule: &AmountRule,
) -> Option<String> {
    let original = editing_transaction(state, data)?;
    match state.form.to_draft() {
        Ok(draft) => bulk::apply_label_for(&data.transactions, original, &draft, scope, rule),
        Err(_) => bulk::apply_label(&data.transactions, original, rule),
    }
}

/// The request saving the edit and copying its changed description,
/// category and accounts (and amount under `ThisAndLater`) to matching
/// transactions in `scope`. `None` when not editing, nothing in scope
/// matches or no copyable field changed (then save normally).
pub fn save_with_matching_request(
    state: &EntryState,
    data: &Snapshot,
    scope: BulkScope,
    rule: &AmountRule,
) -> Option<Result<ApiRequest, UiError>> {
    let original = editing_transaction(state, data)?;
    let draft = match state.form.to_draft() {
        Ok(draft) => draft,
        Err(error) => return Some(Err(error.into())),
    };
    let bulk = BulkEdit::plan_in(original, &draft, &data.transactions, scope, rule)?;
    let body = UpdateWithMatching { draft, bulk, scope };
    Some(ApiRequest::update_transaction_with_matching(original.id, &body).map_err(UiError::from))
}

/// A change to the description rename panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameAction {
    /// New pattern text.
    Pattern(String),
    /// New description text.
    Description(String),
}

/// Applies a rename panel change.
pub fn apply_rename(rename: &mut DescriptionRename, action: RenameAction) {
    match action {
        RenameAction::Pattern(text) => rename.pattern = text,
        RenameAction::Description(text) => rename.description = text,
    }
}

/// The preview under the rename panel: what matches (`Ok`) or why the
/// rename can't run (`Err`); `None` until a pattern is typed.
pub fn rename_note(rename: &DescriptionRename, data: &Snapshot) -> Option<Result<String, String>> {
    if rename.pattern.trim().is_empty() {
        return None;
    }
    Some(
        rename
            .preview(&data.transactions)
            .map(|preview| preview.note())
            .map_err(|error| capitalise(&error.to_string())),
    )
}

/// The request renaming every matching description, with the confirmation
/// question to ask first.
///
/// # Errors
///
/// Why the rename can't run, for the status line.
pub fn rename_request(
    rename: &DescriptionRename,
    data: &Snapshot,
) -> Result<(Result<ApiRequest, UiError>, String), String> {
    let plan = rename
        .plan(&data.transactions)
        .map_err(|error| capitalise(&error.to_string()))?;
    let question = rename.confirm(&plan);
    Ok((
        ApiRequest::bulk_edit(&plan).map_err(UiError::from),
        question,
    ))
}

fn editing_transaction<'a>(state: &EntryState, data: &'a Snapshot) -> Option<&'a Transaction> {
    let id = state.editing?;
    data.transactions.iter().find(|t| t.id == id)
}

/// The "Part of the repeat ..." note for the transaction `state` is editing,
/// when it belongs to a repeat that is still in `data`.
pub fn repeat_note(state: &EntryState, data: &Snapshot) -> Option<String> {
    let repeat = data.repeat_of(editing_transaction(state, data)?)?;
    Some(txn_core::messages::part_of_repeat(repeat))
}

/// The displayed row to scroll into view when the Transactions table is
/// shown, or `None`. `done` is whether the app already scrolled this session.
///
/// The scroll fires at the first show that has a `launch_row` (so an empty
/// table while the first load is in flight does not use it up); the caller
/// then sets its flag so syncs, edits and reopening the page never scroll.
pub fn launch_scroll(done: bool, rows: &[&Transaction], today: NaiveDate) -> Option<usize> {
    if done {
        return None;
    }
    txn_core::launch_row(rows, today)
}

#[cfg(test)]
#[path = "tests/transactions.rs"]
mod tests;
