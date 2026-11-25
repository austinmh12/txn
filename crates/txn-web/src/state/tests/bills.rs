use serde_json::json;
use txn_core::{BillForm, CategoryId};

use super::*;
use crate::state::api::Method;
use crate::state::tests::fixtures::{body_json, spotify};

const OTHER: CategoryId = CategoryId(1);

fn filled() -> BillEditor {
    let mut editor = BillEditor::default();
    editor.apply(BillAction::Memo("Netflix".into()));
    editor.apply(BillAction::Amount("15.499".into()));
    editor
}

mod bill_editor {
    use super::*;

    #[test]
    fn default_is_titled_new_bill() {
        assert_eq!(BillEditor::default().title(), "New Bill");
    }

    #[test]
    fn edit_is_titled_edit_bill() {
        assert_eq!(BillEditor::edit(&spotify()).title(), "Edit Bill");
    }

    #[test]
    fn edit_prefills_form() {
        assert_eq!(
            BillEditor::edit(&spotify()).form,
            BillForm::from_bill(&spotify())
        );
    }
}

mod apply {
    use super::*;

    #[test]
    fn round_amount_rounds() {
        let mut editor = filled();
        editor.apply(BillAction::RoundAmount);
        assert_eq!(editor.form.amount, "15.50");
    }

    #[test]
    fn category_selects_id() {
        let mut editor = filled();
        editor.apply(BillAction::Category("5".into()));
        assert_eq!(editor.form.category_id, Some(CategoryId(5)));
    }

    #[test]
    fn from_and_to_set_account_text() {
        let mut editor = filled();
        editor.apply(BillAction::From("Empower Checking".into()));
        editor.apply(BillAction::To("Netflix".into()));
        assert_eq!(
            (
                editor.form.from_account.as_str(),
                editor.form.to_account.as_str()
            ),
            ("Empower Checking", "Netflix")
        );
    }
}

mod save_request {
    use super::*;

    #[test]
    fn new_bill_posts_draft() {
        let request = filled().save_request(OTHER).unwrap();
        assert_eq!(
            (
                request.method,
                request.path.as_str(),
                body_json(request.body.as_deref())
            ),
            (
                Method::Post,
                "/api/bills",
                json!({
                    "memo": "Netflix",
                    "amount": 1550,
                    "category_id": 1,
                    "from_account": null,
                    "to_account": null,
                })
            )
        );
    }

    #[test]
    fn edited_bill_puts_to_bill() {
        let request = BillEditor::edit(&spotify()).save_request(OTHER).unwrap();
        assert_eq!(
            (request.method, request.path.as_str()),
            (Method::Put, "/api/bills/7")
        );
    }

    #[test]
    fn blank_memo_is_error() {
        let mut editor = filled();
        editor.apply(BillAction::Memo(" ".into()));
        assert!(editor.save_request(OTHER).is_err());
    }
}

mod saved_message {
    use super::*;

    #[test]
    fn new_bill_says_saved() {
        assert_eq!(
            BillEditor::default().saved_message(&spotify()),
            "Saved bill \"Spotify\""
        );
    }

    #[test]
    fn edited_bill_says_updated() {
        assert_eq!(
            BillEditor::edit(&spotify()).saved_message(&spotify()),
            "Updated bill \"Spotify\""
        );
    }
}
