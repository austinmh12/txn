use txn_core::{AccountId, CategoryId, SortColumn, TransactionView};

use super::*;
use crate::state::tests::fixtures::date;

fn filtered(actions: Vec<FilterAction>) -> TransactionView {
    let mut view = TransactionView::default();
    for action in actions {
        apply_filter(&mut view, action);
    }
    view
}

mod apply_filter {
    use super::*;

    #[test]
    fn text_sets_search_text() {
        let view = filtered(vec![FilterAction::Text("grid".into())]);
        assert_eq!(view.filter.text, "grid");
    }

    #[test]
    fn category_selects_id() {
        let view = filtered(vec![FilterAction::Category("5".into())]);
        assert_eq!(view.filter.category_id, Some(CategoryId(5)));
    }

    #[test]
    fn empty_category_clears_it() {
        let view = filtered(vec![
            FilterAction::Category("5".into()),
            FilterAction::Category(String::new()),
        ]);
        assert_eq!(view.filter.category_id, None);
    }

    #[test]
    fn account_selects_id() {
        let view = filtered(vec![FilterAction::Account("3".into())]);
        assert_eq!(view.filter.account_id, Some(AccountId(3)));
    }

    #[test]
    fn date_from_parses_input() {
        let view = filtered(vec![FilterAction::DateFrom("2026-11-01".into())]);
        assert_eq!(view.filter.date_from, Some(date(2026, 11, 1)));
    }

    #[test]
    fn blank_date_to_clears_it() {
        let view = filtered(vec![
            FilterAction::DateTo("2026-11-30".into()),
            FilterAction::DateTo(String::new()),
        ]);
        assert_eq!(view.filter.date_to, None);
    }

    #[test]
    fn sort_toggles_column() {
        let view = filtered(vec![FilterAction::Sort(SortColumn::Amount)]);
        assert_eq!(view.sort, SortColumn::Amount);
    }

    #[test]
    fn clear_resets_filter_but_keeps_sort() {
        let view = filtered(vec![
            FilterAction::Sort(SortColumn::Amount),
            FilterAction::Text("grid".into()),
            FilterAction::Clear,
        ]);
        assert_eq!(
            (view.sort, view.filter.text.as_str()),
            (SortColumn::Amount, "")
        );
    }
}

mod header_label {
    use super::*;

    #[test]
    fn sorted_column_shows_indicator() {
        assert_eq!(
            header_label(&TransactionView::default(), SortColumn::Date),
            "Date ▼"
        );
    }

    #[test]
    fn other_columns_show_plain_label() {
        assert_eq!(
            header_label(&TransactionView::default(), SortColumn::Memo),
            "Description"
        );
    }

    #[test]
    fn indicator_flips_after_toggle() {
        let view = filtered(vec![FilterAction::Sort(SortColumn::Date)]);
        assert_eq!(header_label(&view, SortColumn::Date), "Date ▲");
    }
}
