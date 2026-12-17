//! Messages for accounts.

use crate::model::Account;

/// Status after renaming an account.
#[must_use]
pub fn account_renamed(old_name: &str, account: &Account) -> String {
    format!("Renamed account \"{old_name}\" to \"{}\"", account.name)
}

/// Status after marking an account tracked or untracked.
#[must_use]
pub fn account_tracking_changed(account: &Account) -> String {
    if account.tracked {
        format!("\"{}\" is now counted in totals", account.name)
    } else {
        format!("\"{}\" is no longer counted in totals", account.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::account;

    #[test]
    fn account_untracked_message() {
        let mut wegmans = account(4, "Wegmans");
        wegmans.tracked = false;
        assert_eq!(
            account_tracking_changed(&wegmans),
            "\"Wegmans\" is no longer counted in totals"
        );
    }

    #[test]
    fn account_tracked_message() {
        assert_eq!(
            account_tracking_changed(&account(4, "Wegmans")),
            "\"Wegmans\" is now counted in totals"
        );
    }
}
