//! The pages of the app, in navigation order.

/// A top-level page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// Start and end balances of a chosen month; shown on load.
    #[default]
    Summary,
    /// Income and debit per category for a month, its year and all time.
    Details,
    /// New-transaction form with balances and today's/upcoming transactions.
    Entry,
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
    /// Theme choice and deleting all data.
    Settings,
}

impl Page {
    /// Every page in navigation order.
    pub const ALL: [Self; 9] = [
        Self::Summary,
        Self::Details,
        Self::Entry,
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
            Self::Bills => "Bills",
            Self::Categories => "Categories",
            Self::Accounts => "Accounts",
            Self::Transactions => "Transactions",
            Self::Import => "Import",
            Self::Settings => "Settings",
        }
    }
}

#[cfg(test)]
#[path = "tests/pages.rs"]
mod tests;
