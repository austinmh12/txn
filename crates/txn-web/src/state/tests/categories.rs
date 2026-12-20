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
            editor.budgeting.map(|dialog| dialog.form.target),
            Some(txn_core::budgets::BudgetTarget::Category(CategoryId(4)))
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

mod groups {
    use super::*;
    use txn_core::{CategoryGroup, CategoryGroupId};

    fn food() -> CategoryGroup {
        CategoryGroup {
            id: CategoryGroupId(3),
            name: "Food".into(),
            categories: vec![CategoryId(5)],
        }
    }

    fn with_food() -> Snapshot {
        let mut data = data();
        data.category_groups = vec![food()];
        data
    }

    #[test]
    fn group_dialog_prefills_and_puts_the_typed_name() {
        let mut editor = CategoryEditor::default();
        editor.start_group(&category(5, "Subscription"), &with_food());
        let prefilled = editor.grouping.as_ref().map(|d| d.form.name.clone());
        editor.set_group_text(" Bills ".into());
        let request = editor.grouping.as_ref().unwrap().request().unwrap();
        assert_eq!(
            (
                prefilled,
                request.method,
                request.path.as_str(),
                body_json(request.body.as_deref())
            ),
            (
                Some("Food".into()),
                Method::Put,
                "/api/categories/5/group",
                json!({ "group": "Bills" })
            )
        );
    }

    #[test]
    fn blank_group_sends_null() {
        let mut editor = CategoryEditor::default();
        editor.start_group(&category(5, "Subscription"), &data());
        let request = editor.grouping.as_ref().unwrap().request().unwrap();
        assert_eq!(body_json(request.body.as_deref()), json!({ "group": null }));
    }

    #[test]
    fn group_rename_puts_the_trimmed_name() {
        let mut editor = CategoryEditor::default();
        editor.start_group_rename(&food());
        editor.set_group_rename_text(" Eating ".into());
        let request = editor.group_rename_request().unwrap().unwrap();
        assert_eq!(
            (request.path.as_str(), body_json(request.body.as_deref())),
            ("/api/category-groups/3", json!({ "name": "Eating" }))
        );
    }

    #[test]
    fn group_budget_dialog_targets_the_group() {
        let mut editor = CategoryEditor::default();
        editor.start_group_budget(&food(), &with_food(), date(2026, 12, 1));
        let dialog = editor.budgeting.unwrap();
        dialog_set_and_check(dialog);
    }

    fn dialog_set_and_check(mut dialog: BudgetDialog) {
        dialog.set_amount("50".into());
        let call = dialog.save().unwrap();
        assert_eq!(
            (dialog.title(), call.request.path.as_str(), call.message),
            (
                "Budget for group \"Food\"".to_owned(),
                "/api/category-groups/3/budget",
                "Budget for group \"Food\" set to $50.00 from December 2026".to_owned()
            )
        );
    }

    #[test]
    fn delete_prompt_says_the_categories_stay() {
        assert_eq!(
            group_delete_prompt(&with_food(), &food()),
            "Delete group \"Food\"? Its 1 category will stay, in no group."
        );
    }
}
