//! Behaviour shared by the form fields of the Entry, Bills and
//! Transactions pages: the category selector and account autocomplete.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use txn_core::{Account, Category, CategoryId, OTHER_CATEGORY, completions};

use crate::text::{edit_text, is_plain};

/// Maximum number of account suggestions listed under a field.
pub const SUGGESTION_LIMIT: usize = 5;

/// The choices of a category selector: `None` (shown as "Other") followed by
/// every editable category.
pub fn category_options(categories: &[Category]) -> Vec<Option<CategoryId>> {
    std::iter::once(None)
        .chain(
            categories
                .iter()
                .filter(|c| !c.is_protected)
                .map(|c| Some(c.id)),
        )
        .collect()
}

/// Display name of a selected category; `None` and unknown ids show "Other".
pub fn category_label(selected: Option<CategoryId>, categories: &[Category]) -> &str {
    selected
        .and_then(|id| categories.iter().find(|c| c.id == id))
        .map_or(OTHER_CATEGORY, |c| c.name.as_str())
}

/// The next (`forward`) or previous option after `current`, wrapping around.
pub fn cycle_category(
    current: Option<CategoryId>,
    categories: &[Category],
    forward: bool,
) -> Option<CategoryId> {
    let options = category_options(categories);
    let len = options.len();
    let index = option_index(&options, current);
    let next = if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    };
    options[next]
}

/// The next option after `current` whose label starts with `letter`
/// (ignoring case), wrapping around; `current` if none does.
pub fn jump_to_category(
    current: Option<CategoryId>,
    categories: &[Category],
    letter: char,
) -> Option<CategoryId> {
    let options = category_options(categories);
    let start = option_index(&options, current);
    let letter = letter.to_lowercase().to_string();
    (1..=options.len())
        .map(|offset| options[(start + offset) % options.len()])
        .find(|option| {
            category_label(*option, categories)
                .to_lowercase()
                .starts_with(&letter)
        })
        .unwrap_or(current)
}

/// Handles a key in a category selector: Left/Up and Right/Down cycle, a
/// letter jumps, Backspace/Delete resets to "Other". Returns `true` if consumed.
pub fn handle_category_key(
    selected: &mut Option<CategoryId>,
    categories: &[Category],
    key: &KeyEvent,
) -> bool {
    if !is_plain(key) {
        return false;
    }
    *selected = match key.code {
        KeyCode::Left | KeyCode::Up => cycle_category(*selected, categories, false),
        KeyCode::Right | KeyCode::Down => cycle_category(*selected, categories, true),
        KeyCode::Backspace | KeyCode::Delete => None,
        KeyCode::Char(c) if c.is_alphanumeric() => jump_to_category(*selected, categories, c),
        _ => return false,
    };
    true
}

/// Account names suggested for `text`, leaving out an exact match of what
/// is typed. Empty while the text is blank so Enter moves on instead of
/// filling in the first account.
pub fn account_suggestions<'a>(accounts: &'a [Account], text: &str) -> Vec<&'a Account> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    completions(accounts, text, SUGGESTION_LIMIT)
}

/// Handles a key in an account field with autocomplete.
///
/// Typing edits the text and resets the highlighted suggestion, Up/Down move
/// the highlight and Enter accepts it. Returns `true` if consumed; Enter with
/// no suggestions is not consumed so the form can move on.
pub fn handle_account_key(
    text: &mut String,
    highlighted: &mut usize,
    accounts: &[Account],
    key: &KeyEvent,
) -> bool {
    let suggestions = account_suggestions(accounts, text);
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
                text.clone_from(&accepted.name);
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

/// Position of `current` among `options`; unknown ids count as "Other".
fn option_index(options: &[Option<CategoryId>], current: Option<CategoryId>) -> usize {
    options.iter().position(|o| *o == current).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{accounts, categories, ch, key};

    const GROCERIES: Option<CategoryId> = Some(CategoryId(2));
    const SUBSCRIPTION: Option<CategoryId> = Some(CategoryId(3));

    mod category_options {
        use super::*;

        #[test]
        fn lists_other_first_then_editable_categories() {
            assert_eq!(
                category_options(&categories()),
                vec![None, GROCERIES, SUBSCRIPTION]
            );
        }
    }

    mod category_label {
        use super::*;

        #[test]
        fn none_is_other() {
            assert_eq!(category_label(None, &categories()), "Other");
        }

        #[test]
        fn names_selected_category() {
            assert_eq!(category_label(SUBSCRIPTION, &categories()), "Subscription");
        }

        #[test]
        fn unknown_id_is_other() {
            assert_eq!(category_label(Some(CategoryId(99)), &categories()), "Other");
        }
    }

    mod cycle_category {
        use super::*;

        #[test]
        fn forward_from_other_selects_first_category() {
            assert_eq!(cycle_category(None, &categories(), true), GROCERIES);
        }

        #[test]
        fn forward_from_last_wraps_to_other() {
            assert_eq!(cycle_category(SUBSCRIPTION, &categories(), true), None);
        }

        #[test]
        fn backward_from_other_wraps_to_last() {
            assert_eq!(cycle_category(None, &categories(), false), SUBSCRIPTION);
        }

        #[test]
        fn treats_explicit_other_id_as_other() {
            assert_eq!(
                cycle_category(Some(CategoryId(1)), &categories(), true),
                GROCERIES
            );
        }
    }

    mod jump_to_category {
        use super::*;

        #[test]
        fn selects_category_starting_with_letter() {
            assert_eq!(jump_to_category(None, &categories(), 's'), SUBSCRIPTION);
        }

        #[test]
        fn ignores_case() {
            assert_eq!(jump_to_category(None, &categories(), 'G'), GROCERIES);
        }

        #[test]
        fn letter_o_selects_other() {
            assert_eq!(jump_to_category(GROCERIES, &categories(), 'o'), None);
        }

        #[test]
        fn keeps_current_when_nothing_matches() {
            assert_eq!(jump_to_category(GROCERIES, &categories(), 'z'), GROCERIES);
        }
    }

    mod handle_category_key {
        use super::*;

        #[test]
        fn right_cycles_forward() {
            let mut selected = None;
            handle_category_key(&mut selected, &categories(), &key(KeyCode::Right));
            assert_eq!(selected, GROCERIES);
        }

        #[test]
        fn backspace_resets_to_other() {
            let mut selected = GROCERIES;
            handle_category_key(&mut selected, &categories(), &key(KeyCode::Backspace));
            assert_eq!(selected, None);
        }

        #[test]
        fn tab_is_not_consumed() {
            let mut selected = None;
            assert!(!handle_category_key(
                &mut selected,
                &categories(),
                &key(KeyCode::Tab)
            ));
        }
    }

    mod account_suggestions {
        use super::*;

        fn names(text: &str) -> Vec<String> {
            account_suggestions(&accounts(), text)
                .into_iter()
                .map(|a| a.name.clone())
                .collect()
        }

        #[test]
        fn blank_text_suggests_nothing() {
            assert_eq!(names(" "), Vec::<String>::new());
        }

        #[test]
        fn suggests_matching_accounts() {
            assert_eq!(names("a"), vec!["Ally Savings", "Nat Grid"]);
        }

        #[test]
        fn hides_suggestion_already_typed_exactly() {
            assert_eq!(names("ally savings"), Vec::<String>::new());
        }
    }

    mod handle_account_key {
        use super::*;

        fn typed(input: &str, keys: &[KeyEvent]) -> String {
            let mut text = input.to_owned();
            let mut highlighted = 0;
            for k in keys {
                handle_account_key(&mut text, &mut highlighted, &accounts(), k);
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
            assert!(!handle_account_key(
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
            handle_account_key(
                &mut text,
                &mut highlighted,
                &accounts(),
                &key(KeyCode::Down),
            );
            handle_account_key(&mut text, &mut highlighted, &accounts(), &ch('l'));
            assert_eq!(highlighted, 0);
        }
    }
}
