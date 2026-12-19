//! UI state and request building, free of browser APIs so it runs in host
//! tests (`cargo test -p txn-web`).

pub mod accounts;
pub mod api;
pub mod auto_backups;
pub mod backup;
pub mod budgets;
pub mod categories;
pub mod chart;
pub mod colors;
pub mod details;
pub mod entry;
pub mod error;
pub mod export;
pub mod format;
pub mod import;
pub mod lookahead;
pub mod low_balance;
pub mod month;
pub mod pages;
pub mod pie;
pub mod reconcile;
pub mod rename;
pub mod repeats;
pub mod sessions;
pub mod settings;
pub mod signin;
pub mod status;
pub mod suggest;
pub mod summary;
pub mod sync;
pub mod theme;
pub mod transactions;
pub mod two_factor;
pub mod undo;

#[cfg(test)]
mod tests {
    pub mod fixtures;
}
