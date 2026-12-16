use serde_json::json;
use txn_core::CategoryId;

use super::*;
use crate::state::api::Method;
use crate::state::rename::Rename;
use crate::state::tests::fixtures::{body_json, category, data, date};

mod create {
    use super::*;

    #[test]
    fn blank_name_cannot_be_created() {
        let editor = CategoryEditor {
            new_name: "  ".into(),
            ..CategoryEditor::default()
        };
        assert!(!editor.can_create());
    }

    #[test]
    fn named_category_can_be_created() {
        let editor = CategoryEditor {
            new_name: "Gas".into(),
            ..CategoryEditor::default()
        };
        assert!(editor.can_create());
    }

    #[test]
    fn request_posts_trimmed_name() {
        let editor = CategoryEditor {
            new_name: " Gas ".into(),
            ..CategoryEditor::default()
        };
        let request = editor.create_request().unwrap();
        assert_eq!(
            (request.method, body_json(request.body.as_deref())),
            (Method::Post, json!({ "name": "Gas" }))
        );
    }
}

mod rename {
    use super::*;

    #[test]
    fn start_rename_copies_current_name() {
        let mut editor = CategoryEditor::default();
        editor.start_rename(&category(4, "Food"));
        assert_eq!(editor.renaming, Some(Rename::new(CategoryId(4), "Food")));
    }

    #[test]
    fn start_rename_ignores_protected_category() {
        let mut editor = CategoryEditor::default();
        editor.start_rename(&category(1, "Other"));
        assert_eq!(editor.renaming, None);
    }

    #[test]
    fn set_rename_text_updates_pending_name() {
        let mut editor = CategoryEditor::default();
        editor.start_rename(&category(4, "Food"));
        editor.set_rename_text("Groceries".into());
        assert_eq!(
            editor.renaming.map(|rename| rename.text),
            Some("Groceries".to_owned())
        );
    }

    #[test]
    fn request_puts_new_name() {
        let mut editor = CategoryEditor::default();
        editor.start_rename(&category(4, "Food"));
        editor.set_rename_text("Groceries".into());
        let request = editor.rename_request().unwrap().unwrap();
        assert_eq!(
            (
                request.method,
                request.path.as_str(),
                body_json(request.body.as_deref())
            ),
            (
                Method::Put,
                "/api/categories/4",
                json!({ "name": "Groceries" })
            )
        );
    }

    #[test]
    fn request_is_none_when_not_renaming() {
        assert!(CategoryEditor::default().rename_request().is_none());
    }

    #[test]
    fn cancel_stops_renaming() {
        let mut editor = CategoryEditor::default();
        editor.start_rename(&category(4, "Food"));
        editor.cancel_rename();
        assert_eq!(editor.renaming, None);
    }
}

mod delete_prompt {
    use super::*;

    #[test]
    fn counts_transactions_that_will_move() {
        let mut data = data();
        data.transactions[0].category = category(5, "Subscription");
        assert_eq!(
            delete_prompt(&data, &category(5, "Subscription")),
            "Delete category \"Subscription\"? 1 transaction will move to \"Other\"."
        );
    }

    #[test]
    fn says_when_nothing_uses_category() {
        assert_eq!(
            delete_prompt(&data(), &category(9, "Gifts")),
            "Delete category \"Gifts\"? Nothing uses it."
        );
    }
}

mod budget {
    use super::*;

    #[test]
    fn start_budget_opens_dialog_for_category() {
        let mut editor = CategoryEditor::default();
        editor.start_budget(&category(4, "Food"), &data(), date(2026, 11, 20));
        assert_eq!(
            editor.budgeting.map(|dialog| dialog.form.category),
            Some(CategoryId(4))
        );
    }

    #[test]
    fn start_category_gets_no_dialog() {
        let mut editor = CategoryEditor::default();
        editor.start_budget(&category(2, "Start"), &data(), date(2026, 11, 20));
        assert_eq!(editor.budgeting, None);
    }

    #[test]
    fn close_budget_closes_dialog() {
        let mut editor = CategoryEditor::default();
        editor.start_budget(&category(4, "Food"), &data(), date(2026, 11, 20));
        editor.close_budget();
        assert_eq!(editor.budgeting, None);
    }
}
