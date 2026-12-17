//! Messages for the getting-started checklist and page links.

use crate::settings::StartPage;

// ---- first-run checklist --------------------------------------------------

/// Title of the Summary page's first-run checklist.
pub const CHECKLIST_TITLE: &str = "Getting started";

/// Button (terminal: key hint) that hides the checklist for good.
pub const HIDE_CHECKLIST: &str = "Hide this";

/// Step 1's title.
pub const CHECKLIST_ACCOUNT_TITLE: &str = "Add an account you track";

/// Step 1's help.
pub const CHECKLIST_ACCOUNT_HELP: &str = "An account such as \"Checking\" is made the first time \
     a transaction on the Entry page names it (the starting balance below does that). Keep the \
     accounts whose balance you follow tracked on the Accounts page; payees and \
     \"Opening Balance\" can be untracked.";

/// Step 2's title.
pub const CHECKLIST_START_TITLE: &str = "Set its starting balance";

/// Step 2's help.
pub const CHECKLIST_START_HELP: &str = "On the Entry page, enter the balance as one transaction \
     from an untracked account such as \"Opening Balance\" to your account, in the category \
     Start.";

/// Step 3's title.
pub const CHECKLIST_TRANSACTIONS_TITLE: &str = "Enter or import transactions";

/// Step 3's help.
pub const CHECKLIST_TRANSACTIONS_HELP: &str =
    "Type them on the Entry page, or import a CSV file from your bank on the Import page.";

/// The checklist's progress: `"1 of 3 done"`.
#[must_use]
pub fn checklist_progress(done: usize, total: usize) -> String {
    format!("{done} of {total} done")
}

// ---- page links -----------------------------------------------------------

/// A button to a page (checklist steps, empty states): `"Go to Accounts"`.
#[must_use]
pub fn go_to_page(page: StartPage) -> String {
    format!("Go to {}", page.label())
}

/// A page link in the terminal, with the key that opens it: `"Go to
/// Accounts (F6)"`.
#[must_use]
pub fn go_to_page_key(page: StartPage, key: &str) -> String {
    format!("Go to {} ({key})", page.label())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_names_the_page() {
        assert_eq!(go_to_page(StartPage::Accounts), "Go to Accounts");
    }

    #[test]
    fn a_terminal_link_adds_the_key() {
        assert_eq!(go_to_page_key(StartPage::Import, "F8"), "Go to Import (F8)");
    }
}
