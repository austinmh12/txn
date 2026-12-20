//! Core of the transaction budgeting app.
//!
//! Everything the terminal, desktop and web interfaces share lives here so
//! they behave identically:
//!
//! - [`model`]: transactions, repeats, categories and accounts.
//! - [`Money`]: exact cents with two-decimal rounding of user input.
//! - [`forms`]: entry and repeat form state, Save-button rules and the Entry
//!   page's balance check.
//! - [`schedule`]: repeats (every N days, weeks, months or years), generated
//!   12 months ahead.
//! - [`sessions`]: Settings' signed-in devices list and "Sign out other
//!   devices".
//! - [`matching`]: case-insensitive lookup, autocomplete and list filters.
//! - [`table`]: sorting and (regex) filtering of the transactions and repeats
//!   tables.
//! - [`accounts`]: Track/Untrack All and merging renamed accounts.
//! - [`balances`]: running per-day account balances.
//! - [`lookahead`]: tracked accounts' balances for today and the next N days,
//!   and low-balance warnings.
//! - [`summary`]: start/end and daily balances of a month (Summary page) and [`Month`].
//! - [`chart`]: the Summary chart's plotted accounts, colours and y axis.
//! - [`checklist`]: the Summary page's first-run "Getting started" checklist.
//! - [`details`]: income and debit per category by month, year and all time, with changes
//!   against the previous month and last year (the Details part of the Summary page).
//! - [`budgets`]: monthly spending budgets per category (Categories, Details and
//!   Summary pages).
//! - [`reconcile`]: the Reconcile dialog: ticking an account's uncleared
//!   transactions until they match a statement.
//! - [`suggest`]: repeat suggestions: monthly payments found in the history.
//! - [`snapshot`]: all loaded data plus Entry-page views (today, upcoming, totals).
//! - [`auto_backup`]: the server's daily automatic backups listed in Settings.
//! - [`messages`]: status lines and confirmation prompts.
//! - [`signin`]: the sign-in form, server address and password rules.
//! - [`two_factor`]: two-factor sign-in's shared parts (code input, QR code,
//!   key display, remembered device tokens).
//! - [`settings`]: per-user settings stored on the server.
//! - [`sync`]: the Sync action's message, the 30-second poll interval and
//!   [`SyncTracker`](sync::SyncTracker), which decides what a poll reloads.
//! - [`dates`]: date parsing and display.
//! - [`import`]: reading CSV exports and filling in their missing accounts.
//! - [`import_profiles`]: a bank's saved import settings, picked when
//!   loading a file.
//! - [`export`]: writing transactions in a date range to CSV.
//! - [`bulk`]: matching transactions by description, copying one edit to all
//!   of them, and regex description renames.
//! - [`backup`]: the backup file (Settings → Back up… / Restore…).
//! - [`undo`]: restore points taken before bulk changes (Settings → Undo…).
//! - [`api`]: JSON bodies and request builders shared by the API server and
//!   its clients.
//! - `store` (feature `db`): Postgres persistence via sqlx.
//! - `testing` (feature `testing`): throwaway test databases on the local
//!   `transactionsTest` server.
//!
//! Without the `db` feature the crate has no native dependencies and compiles
//! to `wasm32-unknown-unknown` for the web UI.

pub mod accounts;
pub mod api;
pub mod auto_backup;
pub mod backup;
pub mod balances;
pub mod budgets;
pub mod bulk;
pub mod chart;
pub mod checklist;
pub mod colors;
pub mod dates;
pub mod details;
pub mod empty;
pub mod export;
pub mod forms;
pub mod groups;
pub mod import;
pub mod import_profiles;
pub mod lookahead;
pub mod matching;
pub mod messages;
pub mod model;
pub mod money;
pub mod net_worth;
pub mod reconcile;
pub mod schedule;
pub mod sessions;
pub mod settings;
pub mod signin;
pub mod snapshot;
#[cfg(feature = "db")]
pub mod store;
pub mod suggest;
pub mod summary;
pub mod sync;
pub mod table;
#[cfg(feature = "testing")]
pub mod testing;
pub mod two_factor;
pub mod undo;

pub use backup::{Backup, BackupCounts, BackupError};
pub use balances::{BalanceRow, BalanceSheet};
pub use dates::{format_date, parse_date};
pub use forms::{
    BalanceCheck, BalanceComparison, EntryForm, EntrySave, FormError, FormField, RepeatForm,
};
pub use matching::{Named, complete, completions, filter_by_name, find_by_name, suggest};
pub use model::{
    Account, AccountId, Budget, BudgetId, Category, CategoryGroup, CategoryGroupId, CategoryId,
    DeviceId, GroupBudget, GroupBudgetId, ImportProfileId, LowBalanceLimit, OTHER_CATEGORY,
    Reconciliation, ReconciliationId, Repeat, RepeatDraft, RepeatId, START_CATEGORY, Transaction,
    TransactionDraft, TransactionId, UndoId, User, UserId, ValidationError, names_match,
    require_name,
};
pub use money::{Money, ParseMoneyError, Tone};
pub use reconcile::{Reconcile, ReconcileForm, ReconcileFormError, ReconcileRow};
pub use settings::{StartPage, SummarySection, Theme, UserSettings};
pub use signin::{
    Credentials, PasswordError, Remembered, ServerUrl, SignInError, SignInField, SignInFocus,
    SignInForm, validate_new_password,
};
pub use snapshot::{CategoryUsage, Snapshot, total};
#[cfg(feature = "db")]
pub use store::{
    AutoBackupRun, SESSION_IDLE_DAYS, SecretKey, SecretKeyError, SessionToken, Store, StoreError,
    UserStore, Verified,
};
pub use suggest::{AcceptSuggestion, RepeatSuggestion, SuggestionKey};
pub use summary::{MONTH_NAMES, Month, MonthSummary, Movement, SummaryLine, picker_years};
pub use table::{
    RepeatColumn, RepeatView, SortColumn, SortDirection, TextSearch, TransactionFilter,
    TransactionView, account_cell, launch_row,
};
