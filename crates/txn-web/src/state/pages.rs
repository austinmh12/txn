//! The pages of the app, in navigation order.

/// A top-level page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// New-transaction form with balances and today's/upcoming transactions.
    #[default]
    Entry,
    /// Recurring bill templates.
    Bills,
    /// Category management.
    Categories,
    /// Per-day account balance grid.
    Accounts,
    /// Filterable, sortable list of every transaction.
    Transactions,
}

impl Page {
    /// Every page in navigation order.
    pub const ALL: [Self; 5] = [
        Self::Entry,
        Self::Bills,
        Self::Categories,
        Self::Accounts,
        Self::Transactions,
    ];

    /// Navigation label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Entry => "Entry",
            Self::Bills => "Bills",
            Self::Categories => "Categories",
            Self::Accounts => "Accounts",
            Self::Transactions => "Transactions",
        }
    }
}

#[cfg(test)]
#[path = "tests/pages.rs"]
mod tests;
