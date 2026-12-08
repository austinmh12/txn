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
            "Lookahead",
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

mod start_page {
    use super::*;

    #[test]
    fn storage_key_is_namespaced() {
        assert_eq!(START_PAGE_STORAGE_KEY, "txn-web.start-page");
    }

    #[test]
    fn keys_are_lower_case_labels() {
        let keys: Vec<&str> = Page::ALL.iter().map(|page| page.key()).collect();
        assert_eq!(
            keys,
            [
                "summary",
                "details",
                "entry",
                "lookahead",
                "bills",
                "categories",
                "accounts",
                "transactions",
                "import",
                "settings"
            ]
        );
    }

    #[test]
    fn from_key_round_trips_every_page() {
        let parsed: Vec<Page> = Page::ALL
            .iter()
            .map(|page| Page::from_key(Some(page.key())))
            .collect();
        assert_eq!(parsed, Page::ALL);
    }

    #[test]
    fn lookahead_is_stored_as_lookahead() {
        assert_eq!(Page::Lookahead.key(), "lookahead");
    }

    #[test]
    fn from_key_reads_lookahead() {
        assert_eq!(Page::from_key(Some("lookahead")), Page::Lookahead);
    }

    #[test]
    fn from_key_still_reads_existing_values() {
        let stored = ["summary", "entry", "bills", "settings"];
        let parsed: Vec<Page> = stored.iter().map(|key| Page::from_key(Some(key))).collect();
        assert_eq!(
            parsed,
            [Page::Summary, Page::Entry, Page::Bills, Page::Settings]
        );
    }

    #[test]
    fn from_key_of_nothing_is_summary() {
        assert_eq!(Page::from_key(None), Page::Summary);
    }

    #[test]
    fn from_key_of_unknown_value_is_summary() {
        assert_eq!(Page::from_key(Some("reports")), Page::Summary);
    }

    #[test]
    fn from_key_is_exact() {
        assert_eq!(Page::from_key(Some("Bills")), Page::Summary);
    }
}
