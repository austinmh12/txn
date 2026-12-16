use serde_json::json;
use txn_core::Money;
use txn_core::budgets::BudgetProgress;

use super::*;
use crate::state::api::Method;
use crate::state::tests::fixtures::{body_json, budget, category, data, date};

fn food() -> Category {
    category(5, "Food")
}

fn with_budgets() -> Snapshot {
    let mut data = data();
    data.budgets = vec![
        budget(1, &food(), date(2026, 1, 1), 50_000),
        budget(2, &food(), date(2026, 6, 1), 60_000),
    ];
    data
}

fn open() -> BudgetDialog {
    BudgetDialog::open(&food(), &with_budgets(), date(2026, 11, 20)).unwrap()
}

mod open {
    use super::*;

    #[test]
    fn start_category_has_no_dialog() {
        assert_eq!(
            BudgetDialog::open(&category(2, "Start"), &data(), date(2026, 11, 20)),
            None
        );
    }

    #[test]
    fn amount_is_this_months_budget() {
        assert_eq!(open().form.amount, "600.00");
    }

    #[test]
    fn title_names_the_category() {
        assert_eq!(open().title(), "Budget for \"Food\"");
    }
}

mod save {
    use super::*;

    #[test]
    fn puts_amount_from_chosen_month() {
        let mut dialog = open();
        dialog.set_amount("650".into());
        dialog.pick_month(MonthAction::Pick("2026-12".into()));
        let call = dialog.save().unwrap();
        assert_eq!(
            (
                call.request.method,
                call.request.path.as_str(),
                body_json(call.request.body.as_deref())
            ),
            (
                Method::Put,
                "/api/categories/5/budget",
                json!({ "from_month": "2026-12-01", "amount": 65_000 })
            )
        );
    }

    #[test]
    fn status_names_amount_and_month() {
        let mut dialog = open();
        dialog.set_amount("650".into());
        assert_eq!(
            dialog.save().unwrap().message,
            "Budget for \"Food\" set to $650.00 from November 2026"
        );
    }

    #[test]
    fn bad_amount_is_refused() {
        let mut dialog = open();
        dialog.set_amount("lots".into());
        assert_eq!(
            dialog.save().unwrap_err(),
            BudgetDialogError::Form(BudgetFormError::BadAmount)
        );
    }

    #[test]
    fn refusal_is_kept_until_next_edit() {
        let mut dialog = open();
        dialog.set_amount("-5".into());
        let error = dialog.save().unwrap_err();
        dialog.refuse(&error);
        let shown = dialog.error.clone();
        dialog.set_amount("5".into());
        assert_eq!(
            (shown, dialog.error),
            (Some(messages::BUDGET_NEGATIVE.to_owned()), None)
        );
    }
}

mod history {
    use super::*;

    #[test]
    fn lists_entries_oldest_first() {
        let labels: Vec<_> = open()
            .history(&with_budgets())
            .into_iter()
            .map(|row| row.label)
            .collect();
        assert_eq!(labels, ["$500.00 from Jan 2026", "$600.00 from Jun 2026"]);
    }

    #[test]
    fn remove_sends_no_amount_for_that_month() {
        let rows = open().history(&with_budgets());
        let call = open().call(rows[1].removal).unwrap();
        assert_eq!(
            body_json(call.request.body.as_deref()),
            json!({ "from_month": "2026-06-01", "amount": null })
        );
    }
}

mod bar {
    use super::*;

    fn progress(budget: i64, spent: i64) -> BudgetProgress {
        BudgetProgress::new(Money::from_cents(budget), Money::from_cents(spent))
    }

    #[test]
    fn width_follows_fraction() {
        assert_eq!(bar_style(&progress(60_000, 15_000)), "width: 25.0%");
    }

    #[test]
    fn width_stops_at_full() {
        assert_eq!(bar_style(&progress(10_000, 25_000)), "width: 100.0%");
    }
}
