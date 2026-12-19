//! gpui views. Pages hold their state in plain structs from `txn-core` and
//! this crate, and ask the app root to change data by emitting [`PageEvent`]s.

pub mod accounts_page;
pub mod app;
pub mod auto_backups_dialog;
pub mod budget_dialog;
pub mod categories_page;
pub mod choice;
pub mod countdown;
pub mod details_page;
pub mod entry_page;
pub mod fold;
pub mod import_page;
pub mod lookahead_page;
pub mod month_picker;
pub mod name_input;
pub mod palette;
pub mod password_dialog;
pub mod reconcile_dialog;
pub mod repeat_editor;
pub mod repeats_page;
pub mod sessions_panel;
pub mod settings_page;
pub mod shell;
pub mod sign_in;
pub mod style;
pub mod summary_page;
pub mod table;
pub mod transaction_form;
pub mod transactions_page;
pub mod two_factor_panel;
pub mod undo_dialog;

use std::fmt::Display;

use gpui_kit::SharedString;

use txn_core::StartPage;

use crate::command::Command;

/// A unique element id for a per-row control, e.g. `edit-repeat-7`.
pub fn row_id(prefix: &str, id: impl Display) -> SharedString {
    SharedString::from(format!("{prefix}-{id}"))
}

/// What a page asks of the app root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageEvent {
    /// Run a database change, then reload.
    Run(Command),
    /// Show an error in the status bar without touching the database.
    Error(String),
    /// Show a success message in the status bar without touching the database.
    Notice(String),
    /// Show this page (an empty table's "Go to ..." button).
    GoToPage(StartPage),
}
