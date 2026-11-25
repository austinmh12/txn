use txn_core::CategoryId;

use super::*;

#[test]
fn new_starts_with_original_name_as_text() {
    let rename = Rename::new(CategoryId(4), "Food");
    assert_eq!(rename.text, "Food");
}

#[test]
fn set_text_keeps_original_name() {
    let mut rename = Rename::new(CategoryId(4), "Food");
    rename.text = "Groceries".into();
    assert_eq!(rename.original, "Food");
}

#[test]
fn trimmed_text_drops_surrounding_whitespace() {
    let mut rename = Rename::new(CategoryId(4), "Food");
    rename.text = " Groceries ".into();
    assert_eq!(rename.trimmed_text(), "Groceries");
}
