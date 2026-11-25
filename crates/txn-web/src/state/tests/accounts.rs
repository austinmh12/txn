use serde_json::json;
use txn_core::AccountId;

use super::*;
use crate::state::api::Method;
use crate::state::rename::Rename;
use crate::state::tests::fixtures::{body_json, checking, grid};

mod toggle_tracked {
    use super::*;

    #[test]
    fn tracked_account_becomes_untracked() {
        let request = toggle_tracked_request(&checking()).unwrap();
        assert_eq!(
            (
                request.method,
                request.path.as_str(),
                body_json(request.body.as_deref())
            ),
            (
                Method::Patch,
                "/api/accounts/1",
                json!({ "tracked": false })
            )
        );
    }

    #[test]
    fn untracked_account_becomes_tracked() {
        let request = toggle_tracked_request(&grid()).unwrap();
        assert_eq!(
            body_json(request.body.as_deref()),
            json!({ "tracked": true })
        );
    }
}

mod rename {
    use super::*;

    #[test]
    fn start_copies_name() {
        let mut state = AccountsState::default();
        state.start_rename(&checking());
        assert_eq!(
            state.renaming,
            Some(Rename::new(AccountId(1), "Empower Checking"))
        );
    }

    #[test]
    fn request_patches_trimmed_name() {
        let mut state = AccountsState::default();
        state.start_rename(&checking());
        state.set_rename_text(" Empower ".into());
        let request = state.rename_request().unwrap().unwrap();
        assert_eq!(
            (request.path.as_str(), body_json(request.body.as_deref())),
            ("/api/accounts/1", json!({ "name": "Empower" }))
        );
    }

    #[test]
    fn request_is_none_when_not_renaming() {
        assert!(AccountsState::default().rename_request().is_none());
    }

    #[test]
    fn cancel_stops_renaming() {
        let mut state = AccountsState::default();
        state.start_rename(&checking());
        state.cancel_rename();
        assert_eq!(state.renaming, None);
    }
}

#[test]
fn untracked_accounts_hidden_by_default() {
    assert!(!AccountsState::default().show_untracked);
}
