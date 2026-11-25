//! Core of the transaction budgeting app.
//!
//! Everything the terminal, desktop and web interfaces share lives here so
//! they behave identically:
//!
//! - [`model`]: transactions, bills, categories and accounts.
//! - [`Money`]: exact cents with two-decimal rounding of user input.
//! - [`forms`]: entry/bill form state, Save-button rules and bill auto-fill.
//! - [`matching`]: case-insensitive lookup and autocomplete.
//! - [`table`]: sorting and filtering of the transactions table.
//! - [`balances`]: running per-day account balances.
//! - [`summary`]: start/end and daily balances of a month (Summary page) and [`Month`].
//! - [`chart`]: the Summary chart's plotted accounts, colours and y axis.
//! - [`details`]: income and debit per category by month, year and all time (Details page).
//! - [`snapshot`]: all loaded data plus Entry-page views (today, upcoming, totals).
//! - [`messages`]: status lines and confirmation prompts.
//! - [`dates`]: date parsing and display.
//! - [`import`]: reading CSV exports and filling in their missing accounts.
//! - [`api`]: JSON bodies shared by the API server and web client.
//! - `store` (feature `db`): Postgres persistence via sqlx.
//! - `testing` (feature `testing`): throwaway databases on `DATABASE_TEST_URL`.
//!
//! Without the `db` feature the crate has no native dependencies and compiles
//! to `wasm32-unknown-unknown` for the web UI.

pub mod api;
pub mod balances;
pub mod chart;
pub mod dates;
pub mod details;
pub mod forms;
pub mod import;
pub mod matching;
pub mod messages;
pub mod model;
pub mod money;
pub mod snapshot;
#[cfg(feature = "db")]
pub mod store;
pub mod summary;
pub mod table;
#[cfg(feature = "testing")]
pub mod testing;

pub use balances::{BalanceRow, BalanceSheet};
pub use dates::{format_date, parse_date};
pub use forms::{BillForm, EntryForm, FormError, FormField};
pub use matching::{Named, complete, completions, find_by_name, suggest};
pub use model::{
    Account, AccountId, Bill, BillDraft, BillId, Category, CategoryId, OTHER_CATEGORY, Transaction,
    TransactionDraft, TransactionId, ValidationError, names_match, require_name,
};
pub use money::{Money, ParseMoneyError, Tone};
pub use snapshot::{CategoryUsage, Snapshot, total};
#[cfg(feature = "db")]
pub use store::{Store, StoreError};
pub use summary::{MONTH_NAMES, Month, MonthSummary, Movement, SummaryLine, picker_years};
pub use table::{SortColumn, SortDirection, TransactionFilter, TransactionView};
