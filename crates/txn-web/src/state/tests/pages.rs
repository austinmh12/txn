use super::*;

#[test]
fn navigation_order_matches_shared_layout() {
    let labels: Vec<&str> = Page::ALL.iter().map(|page| page.label()).collect();
    assert_eq!(
        labels,
        [
            "Summary",
            "Details",
            "Entry",
            "Bills",
            "Categories",
            "Accounts",
            "Transactions",
            "Import",
            "Settings"
        ]
    );
}

#[test]
fn default_page_is_summary() {
    assert_eq!(Page::default(), Page::Summary);
}
