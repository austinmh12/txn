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

mod filter_and_tools {
    use txn_core::accounts::TrackAll;

    use super::*;
    use crate::state::tests::fixtures::data;

    fn filtered(text: &str) -> AccountsState {
        AccountsState {
            filter: text.into(),
            ..AccountsState::default()
        }
    }

    #[test]
    fn filter_keeps_matching_accounts() {
        let data = data();
        let names: Vec<&str> = filtered("chec")
            .filtered(&data.accounts)
            .iter()
            .map(|a| a.name.as_str())
            .collect();
        assert_eq!(names, ["Empower Checking"]);
    }

    #[test]
    fn track_all_tracks_the_filtered_untracked_accounts() {
        assert_eq!(
            filtered("").track_all(&data().accounts),
            Some(TrackAll {
                ids: vec![AccountId(3)],
                tracked: true
            })
        );
    }

    #[test]
    fn rename_to_a_new_name_renames() {
        let mut state = AccountsState::default();
        state.start_rename(&checking());
        state.set_rename_text("Empower".into());
        assert!(matches!(
            state.rename_plan(&data()),
            Some(RenamePlan::Rename(Ok(request))) if request.path == "/api/accounts/1"
        ));
    }

    #[test]
    fn rename_to_an_existing_name_merges() {
        let mut state = AccountsState::default();
        state.start_rename(&checking());
        state.set_rename_text("nat grid".into());
        let Some(RenamePlan::Merge {
            request: Ok(request),
            question,
            old_name,
        }) = state.rename_plan(&data())
        else {
            panic!("not a merge");
        };
        assert_eq!(
            (
                request.path.as_str(),
                old_name.as_str(),
                question.starts_with("\"Nat Grid\" is already an account")
            ),
            ("/api/accounts/1/merge", "Empower Checking", true)
        );
    }
}

mod rename_by_pattern {
    use super::*;
    use crate::state::tests::fixtures::data;

    fn typed(pattern: &str, name: &str) -> AccountsState {
        let mut state = AccountsState::default();
        state.apply_pattern(PatternAction::Toggle);
        state.apply_pattern(PatternAction::Pattern(pattern.into()));
        state.apply_pattern(PatternAction::Name(name.into()));
        state
    }

    #[test]
    fn note_lists_matching_accounts() {
        assert_eq!(
            typed("chase.*|nat.*", "Other").pattern_note(&data()),
            Some(Ok(
                "Matches 2 accounts: \"Chase Credit Card\", \"Nat Grid\"; they become one account"
                    .into()
            ))
        );
    }

    #[test]
    fn request_posts_the_matches_and_asks_first() {
        let (request, question) = typed("chase.*|nat.*", "Other")
            .pattern_request(&data())
            .unwrap();
        let request = request.unwrap();
        assert_eq!(
            (
                request.path.as_str(),
                body_json(request.body.as_deref()),
                question.starts_with("Rename 2 accounts matching")
            ),
            (
                "/api/accounts/rename",
                json!({ "ids": [2, 3], "name": "Other" }),
                true
            )
        );
    }

    #[test]
    fn no_match_is_refused() {
        assert_eq!(
            typed("zzz", "x").pattern_request(&data()).map(|(_, q)| q),
            Err("No account name matches the pattern".into())
        );
    }

    #[test]
    fn toggle_closes_the_panel() {
        let mut state = typed("a", "b");
        state.apply_pattern(PatternAction::Toggle);
        assert_eq!(state.pattern_rename, None);
    }
}
