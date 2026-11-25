//! State of the Accounts page: untracked toggle and in-place rename.

use txn_core::api::AccountUpdate;
use txn_core::{Account, AccountId};

use super::api::ApiRequest;
use super::error::UiError;
use super::rename::Rename;

/// Accounts page options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountsState {
    /// Whether untracked accounts (payees) get grid columns.
    pub show_untracked: bool,
    /// Account being renamed, if any.
    pub renaming: Option<Rename<AccountId>>,
}

impl AccountsState {
    /// Starts renaming `account`.
    pub fn start_rename(&mut self, account: &Account) {
        self.renaming = Some(Rename::new(account.id, &account.name));
    }

    /// Updates the pending name of the account being renamed.
    pub fn set_rename_text(&mut self, text: String) {
        if let Some(rename) = &mut self.renaming {
            rename.text = text;
        }
    }

    /// Request applying the pending rename; `None` when not renaming.
    pub fn rename_request(&self) -> Option<Result<ApiRequest, UiError>> {
        self.renaming.as_ref().map(|rename| {
            let update = AccountUpdate {
                name: Some(rename.trimmed_text().to_owned()),
                ..AccountUpdate::default()
            };
            ApiRequest::update_account(rename.id, &update).map_err(UiError::from)
        })
    }

    /// Abandons the rename.
    pub fn cancel_rename(&mut self) {
        self.renaming = None;
    }
}

/// Request flipping whether `account` is tracked.
///
/// # Errors
///
/// [`UiError::Api`] if the request cannot be encoded.
pub fn toggle_tracked_request(account: &Account) -> Result<ApiRequest, UiError> {
    let update = AccountUpdate {
        tracked: Some(!account.tracked),
        ..AccountUpdate::default()
    };
    Ok(ApiRequest::update_account(account.id, &update)?)
}

#[cfg(test)]
#[path = "tests/accounts.rs"]
mod tests;
