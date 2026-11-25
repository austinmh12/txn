//! Behaviour shared by the form fields of the Entry, Bills and
//! Transactions pages: name autocomplete for the category and account fields.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::{Named, completions};

use crate::text::{edit_text, is_plain};

/// Maximum number of suggestions listed under a field.
pub const SUGGESTION_LIMIT: usize = 5;

/// Names of `items` suggested for `text`, leaving out an exact match of what
/// is typed. Empty while the text is blank so Enter moves on instead of
/// filling in the first item.
pub fn name_suggestions<'a, T: Named>(items: &'a [T], text: &str) -> Vec<&'a str> {
    completions(items, text, SUGGESTION_LIMIT)
        .into_iter()
        .map(Named::name)
        .collect()
}

/// Handles a key in a free-text field with autocomplete over `items`
/// (accounts or categories).
///
/// Typing edits the text and resets the highlighted suggestion, Up/Down move
/// the highlight and Enter accepts it. Returns `true` if consumed; Enter with
/// no suggestions is not consumed so the form can move on.
pub fn handle_autocomplete_key<T: Named>(
    text: &mut String,
    highlighted: &mut usize,
    items: &[T],
    key: &KeyEvent,
) -> bool {
    let suggestions = name_suggestions(items, text);
    if is_plain(key) && !suggestions.is_empty() {
        match key.code {
            KeyCode::Up => {
                *highlighted = highlighted.saturating_sub(1);
                return true;
            }
            KeyCode::Down => {
                *highlighted = (*highlighted + 1).min(suggestions.len() - 1);
                return true;
            }
            KeyCode::Enter => {
                let accepted = suggestions[(*highlighted).min(suggestions.len() - 1)];
                *text = accepted.to_owned();
                *highlighted = 0;
                return true;
            }
            _ => {}
        }
    }
    let consumed = edit_text(text, key);
    if consumed {
        *highlighted = 0;
    }
    consumed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{accounts, categories, ch, key};

    mod name_suggestions {
        use super::*;

        #[test]
        fn blank_text_suggests_nothing() {
            assert_eq!(name_suggestions(&accounts(), " "), Vec::<&str>::new());
        }

        #[test]
        fn suggests_matching_accounts() {
            assert_eq!(
                name_suggestions(&accounts(), "a"),
                vec!["Ally Savings", "Nat Grid"]
            );
        }

        #[test]
        fn hides_suggestion_already_typed_exactly() {
            assert_eq!(
                name_suggestions(&accounts(), "ally savings"),
                Vec::<&str>::new()
            );
        }

        #[test]
        fn suggests_matching_categories() {
            assert_eq!(name_suggestions(&categories(), "sub"), vec!["Subscription"]);
        }

        #[test]
        fn unknown_category_suggests_nothing() {
            assert_eq!(
                name_suggestions(&categories(), "Brand New"),
                Vec::<&str>::new()
            );
        }
    }

    mod handle_autocomplete_key {
        use super::*;

        fn typed(input: &str, keys: &[KeyEvent]) -> String {
            let mut text = input.to_owned();
            let mut highlighted = 0;
            for k in keys {
                handle_autocomplete_key(&mut text, &mut highlighted, &accounts(), k);
            }
            text
        }

        #[test]
        fn typing_appends() {
            assert_eq!(typed("Al", &[ch('l')]), "All");
        }

        #[test]
        fn enter_accepts_first_suggestion() {
            assert_eq!(typed("a", &[key(KeyCode::Enter)]), "Ally Savings");
        }

        #[test]
        fn down_then_enter_accepts_second_suggestion() {
            assert_eq!(
                typed("a", &[key(KeyCode::Down), key(KeyCode::Enter)]),
                "Nat Grid"
            );
        }

        #[test]
        fn down_stops_at_last_suggestion() {
            assert_eq!(
                typed(
                    "a",
                    &[key(KeyCode::Down), key(KeyCode::Down), key(KeyCode::Enter)]
                ),
                "Nat Grid"
            );
        }

        #[test]
        fn enter_without_suggestions_is_not_consumed() {
            let mut text = "Zzz".to_owned();
            let mut highlighted = 0;
            assert!(!handle_autocomplete_key(
                &mut text,
                &mut highlighted,
                &accounts(),
                &key(KeyCode::Enter)
            ));
        }

        #[test]
        fn typing_resets_highlight() {
            let mut text = "a".to_owned();
            let mut highlighted = 0;
            handle_autocomplete_key(
                &mut text,
                &mut highlighted,
                &accounts(),
                &key(KeyCode::Down),
            );
            handle_autocomplete_key(&mut text, &mut highlighted, &accounts(), &ch('l'));
            assert_eq!(highlighted, 0);
        }

        #[test]
        fn enter_accepts_category_suggestion() {
            let mut text = "gro".to_owned();
            let mut highlighted = 0;
            handle_autocomplete_key(
                &mut text,
                &mut highlighted,
                &categories(),
                &key(KeyCode::Enter),
            );
            assert_eq!(text, "Groceries");
        }
    }
}
