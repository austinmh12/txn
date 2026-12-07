use super::*;

#[test]
fn prompt_warns_it_is_permanent() {
    assert!(reset_prompt().contains("cannot be undone"));
}

#[test]
fn prompt_names_what_is_deleted() {
    assert!(reset_prompt().contains("all transactions, bills, categories and accounts"));
}

#[test]
fn prompt_says_built_in_categories_are_kept() {
    assert!(reset_prompt().contains("\"Other\" and \"Start\" categories are kept"));
}
