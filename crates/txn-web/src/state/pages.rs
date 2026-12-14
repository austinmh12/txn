//! The pages of the app, in navigation order, and the page the app opens
//! on (the user's [`StartPage`] setting, kept on the server).

use txn_core::settings::StartPage;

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
    /// Repeating transactions.
    Repeats,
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
        Self::Repeats,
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
            Self::Repeats => "Repeats",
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
            Self::Repeats => "repeats",
            Self::Categories => "categories",
            Self::Accounts => "accounts",
            Self::Transactions => "transactions",
            Self::Import => "import",
            Self::Settings => "settings",
        }
    }

    /// The page whose [`Page::key`] is `key`; [`Page::Summary`] when there
    /// is none (or it is unrecognised).
    pub fn from_key(key: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|page| Some(page.key()) == key)
            .unwrap_or_default()
    }
}

impl From<StartPage> for Page {
    fn from(start: StartPage) -> Self {
        match start {
            StartPage::Summary => Self::Summary,
            StartPage::Details => Self::Details,
            StartPage::Entry => Self::Entry,
            StartPage::Lookahead => Self::Lookahead,
            StartPage::Repeats => Self::Repeats,
            StartPage::Categories => Self::Categories,
            StartPage::Accounts => Self::Accounts,
            StartPage::Transactions => Self::Transactions,
            StartPage::Import => Self::Import,
            StartPage::Settings => Self::Settings,
        }
    }
}

impl From<Page> for StartPage {
    fn from(page: Page) -> Self {
        match page {
            Page::Summary => Self::Summary,
            Page::Details => Self::Details,
            Page::Entry => Self::Entry,
            Page::Lookahead => Self::Lookahead,
            Page::Repeats => Self::Repeats,
            Page::Categories => Self::Categories,
            Page::Accounts => Self::Accounts,
            Page::Transactions => Self::Transactions,
            Page::Import => Self::Import,
            Page::Settings => Self::Settings,
        }
    }
}

#[cfg(test)]
#[path = "tests/pages.rs"]
mod tests;
