//! The pages of the app, in navigation order, and the page the app opens
//! on.

/// Browser storage key holding the start page's [`Page::key`].
pub const START_PAGE_STORAGE_KEY: &str = "txn-web.start-page";

/// A top-level page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// Start and end balances of a chosen month; shown on load unless
    /// another start page is chosen.
    #[default]
    Summary,
    /// Income and debit per category for a month, its year and all time.
    Details,
    /// New-transaction form with balances and today's/upcoming transactions.
    Entry,
    /// Tracked accounts' end-of-day balances for today and the days ahead.
    Lookahead,
    /// Recurring bill templates.
    Bills,
    /// Category management.
    Categories,
    /// Per-day account balance grid.
    Accounts,
    /// Filterable, sortable list of every transaction.
    Transactions,
    /// CSV import.
    Import,
    /// Theme, start page, colours and deleting all data.
    Settings,
}

impl Page {
    /// Every page in navigation order.
    pub const ALL: [Self; 10] = [
        Self::Summary,
        Self::Details,
        Self::Entry,
        Self::Lookahead,
        Self::Bills,
        Self::Categories,
        Self::Accounts,
        Self::Transactions,
        Self::Import,
        Self::Settings,
    ];

    /// Navigation label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Summary => "Summary",
            Self::Details => "Details",
            Self::Entry => "Entry",
            Self::Lookahead => "Lookahead",
            Self::Bills => "Bills",
            Self::Categories => "Categories",
            Self::Accounts => "Accounts",
            Self::Transactions => "Transactions",
            Self::Import => "Import",
            Self::Settings => "Settings",
        }
    }
}

impl Page {
    /// Stable lower-case key, stored as the start page.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Details => "details",
            Self::Entry => "entry",
            Self::Lookahead => "lookahead",
            Self::Bills => "bills",
            Self::Categories => "categories",
            Self::Accounts => "accounts",
            Self::Transactions => "transactions",
            Self::Import => "import",
            Self::Settings => "settings",
        }
    }

    /// The page stored as `key`; [`Page::Summary`] when nothing (or
    /// something unrecognised) is stored.
    pub fn from_key(key: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|page| Some(page.key()) == key)
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "tests/pages.rs"]
mod tests;
