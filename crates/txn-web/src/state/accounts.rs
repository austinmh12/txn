//! State of the Accounts page: untracked toggle and in-place rename.

use txn_core::accounts::{AccountRename, MergePreview, TrackAll, confirm_merge, merge_target};
use txn_core::api::AccountUpdate;
use txn_core::messages::capitalise;
use txn_core::{Account, AccountId, Snapshot, filter_by_name};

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
    /// Account name filter.
    pub filter: String,
    /// The open rename-by-pattern panel's pattern and new name.
    pub pattern_rename: Option<AccountRename>,
}

/// A change to the rename-by-pattern panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternAction {
    /// Show or hide the panel.
    Toggle,
    /// New pattern text.
    Pattern(String),
    /// New name text.
    Name(String),
}

/// What saving a rename does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenamePlan {
    /// Rename the account.
    Rename(Result<ApiRequest, UiError>),
    /// Another account already has the name: merge into it once confirmed.
    Merge {
        /// The merge request.
        request: Result<ApiRequest, UiError>,
        /// The confirmation question.
        question: String,
        /// Name of the account that disappears, for the status message.
        old_name: String,
    },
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

    /// What saving the pending rename does: a rename, or a merge when
    /// another account in `data` already has the new name. `None` when not
    /// renaming.
    pub fn rename_plan(&self, data: &Snapshot) -> Option<RenamePlan> {
        let rename = self.renaming.as_ref()?;
        let account = data.accounts.iter().find(|a| a.id == rename.id)?;
        let Some(into) = merge_target(&data.accounts, rename.id, rename.trimmed_text()) else {
            return self.rename_request().map(RenamePlan::Rename);
        };
        let preview = MergePreview::new(
            &data.transactions,
            &data.bills,
            &data.repeats,
            account.id,
            into.id,
        );
        Some(RenamePlan::Merge {
            request: ApiRequest::merge_account(account.id, into.id).map_err(UiError::from),
            question: confirm_merge(account, into, preview),
            old_name: account.name.clone(),
        })
    }

    /// Applies a rename-by-pattern panel change.
    pub fn apply_pattern(&mut self, action: PatternAction) {
        match action {
            PatternAction::Toggle => {
                self.pattern_rename = match self.pattern_rename {
                    Some(_) => None,
                    None => Some(AccountRename::default()),
                };
            }
            PatternAction::Pattern(text) => {
                if let Some(rename) = &mut self.pattern_rename {
                    rename.pattern = text;
                }
            }
            PatternAction::Name(text) => {
                if let Some(rename) = &mut self.pattern_rename {
                    rename.name = text;
                }
            }
        }
    }

    /// What the panel's pattern matches (`Ok`) or why it can't run (`Err`);
    /// `None` until a pattern is typed.
    pub fn pattern_note(&self, data: &Snapshot) -> Option<Result<String, String>> {
        let rename = self.pattern_rename.as_ref()?;
        if rename.pattern.trim().is_empty() {
            return None;
        }
        Some(
            rename
                .preview(
                    &data.accounts,
                    &data.transactions,
                    &data.bills,
                    &data.repeats,
                )
                .map(|preview| preview.note())
                .map_err(|error| capitalise(&error.to_string())),
        )
    }

    /// The request renaming the matching accounts, with the confirmation
    /// question to ask first.
    ///
    /// # Errors
    ///
    /// Why the rename can't run, for the status line.
    pub fn pattern_request(
        &self,
        data: &Snapshot,
    ) -> Result<(Result<ApiRequest, UiError>, String), String> {
        let Some(rename) = &self.pattern_rename else {
            return Err("Open the rename panel first".to_owned());
        };
        let body = rename
            .plan(&data.accounts)
            .map_err(|error| capitalise(&error.to_string()))?;
        let preview = rename
            .preview(
                &data.accounts,
                &data.transactions,
                &data.bills,
                &data.repeats,
            )
            .map_err(|error| capitalise(&error.to_string()))?;
        Ok((
            ApiRequest::rename_accounts(&body).map_err(UiError::from),
            rename.confirm(&preview),
        ))
    }

    /// The accounts the filter lets through.
    pub fn filtered<'a>(&self, accounts: &'a [Account]) -> Vec<&'a Account> {
        filter_by_name(accounts, &self.filter)
    }

    /// What the Track all / Untrack all button does to the filtered accounts.
    pub fn track_all(&self, accounts: &[Account]) -> Option<TrackAll> {
        TrackAll::for_accounts(&self.filtered(accounts))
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
