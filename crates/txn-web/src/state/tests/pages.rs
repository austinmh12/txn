use super::*;

#[test]
fn navigation_order_matches_shared_layout() {
    let labels: Vec<&str> = Page::ALL.iter().map(|page| page.label()).collect();
    assert_eq!(
        labels,
        ["Entry", "Bills", "Categories", "Accounts", "Transactions"]
    );
}

#[test]
fn default_page_is_entry() {
    assert_eq!(Page::default(), Page::Entry);
}
