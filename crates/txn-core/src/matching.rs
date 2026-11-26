//! Case-insensitive lookup and autocomplete for accounts, categories and bills.

use crate::model::{Account, Bill, Category, names_match};

/// Something with a display name that users type to select it.
pub trait Named {
    /// The name matched against user input.
    fn name(&self) -> &str;
}

impl Named for Account {
    fn name(&self) -> &str {
        &self.name
    }
}

impl Named for Category {
    fn name(&self) -> &str {
        &self.name
    }
}

impl Named for Bill {
    fn name(&self) -> &str {
        &self.memo
    }
}

/// Finds the item whose name equals `input`, ignoring case and surrounding
/// whitespace.
///
/// ```
/// # use txn_core::{Account, AccountId, find_by_name};
/// let accounts = [Account { id: AccountId(1), name: "Ally Savings".into(), tracked: true }];
/// assert!(find_by_name(&accounts, " ally savings").is_some());
/// ```
#[must_use]
pub fn find_by_name<'a, T: Named>(items: &'a [T], input: &str) -> Option<&'a T> {
    items.iter().find(|item| names_match(item.name(), input))
}

/// The items whose name contains `text`, ignoring case, in their original
/// order; blank text keeps everything. Used by list filter boxes.
///
/// ```
/// # use txn_core::{Account, AccountId, filter_by_name};
/// let account = |id, name: &str| Account { id: AccountId(id), name: name.into(), tracked: true };
/// let accounts = [account(1, "Chase Card"), account(2, "Ally Savings")];
/// assert_eq!(filter_by_name(&accounts, "card").len(), 1);
/// ```
#[must_use]
pub fn filter_by_name<'a, T: Named>(items: &'a [T], text: &str) -> Vec<&'a T> {
    let needle = text.trim().to_lowercase();
    items
        .iter()
        .filter(|item| item.name().to_lowercase().contains(&needle))
        .collect()
}

/// Returns up to `limit` items matching `input` for an autocomplete list.
///
/// Names starting with `input` come first, then names containing it
/// elsewhere; each group is sorted alphabetically (ignoring case). Blank input
/// lists everything alphabetically.
#[must_use]
pub fn suggest<'a, T: Named>(items: &'a [T], input: &str, limit: usize) -> Vec<&'a T> {
    let needle = input.trim().to_lowercase();
    let mut ranked: Vec<(bool, String, &T)> = items
        .iter()
        .filter_map(|item| {
            let name = item.name().to_lowercase();
            let position = name.find(&needle)?;
            Some((position != 0, name, item))
        })
        .collect();
    ranked.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, _, item)| item)
        .collect()
}

/// Like [`suggest`] but leaves out an item whose name already equals the
/// input, so a dropdown doesn't offer what has been typed. Blank input
/// suggests nothing, so an empty field doesn't pop up every name.
#[must_use]
pub fn completions<'a, T: Named>(items: &'a [T], input: &str, limit: usize) -> Vec<&'a T> {
    if input.trim().is_empty() {
        return Vec::new();
    }
    suggest(items, input, usize::MAX)
        .into_iter()
        .filter(|item| !names_match(item.name(), input))
        .take(limit)
        .collect()
}

/// Returns the best completion for `input`: an exact match if there is one,
/// otherwise the first [`suggest`]ion. Blank input completes to nothing.
#[must_use]
pub fn complete<'a, T: Named>(items: &'a [T], input: &str) -> Option<&'a T> {
    if input.trim().is_empty() {
        return None;
    }
    find_by_name(items, input).or_else(|| suggest(items, input, 1).into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::account;

    fn accounts() -> Vec<Account> {
        [
            "Empower Checking",
            "Chase Credit Card",
            "Chase Checking",
            "Capital One Checking",
            "Ally Savings",
        ]
        .iter()
        .zip(1..)
        .map(|(name, id)| account(id, name))
        .collect()
    }

    fn names(found: &[&Account]) -> Vec<String> {
        found.iter().map(|a| a.name.clone()).collect()
    }

    mod find_by_name {
        use super::*;

        #[test]
        fn matches_ignoring_case_and_whitespace() {
            let accounts = accounts();
            let found = find_by_name(&accounts, "  chase checking ");
            assert_eq!(found.map(|a| a.id.0), Some(3));
        }

        #[test]
        fn does_not_match_prefix() {
            let accounts = accounts();
            assert_eq!(find_by_name(&accounts, "Chase"), None);
        }
    }

    mod suggest {
        use super::*;

        #[test]
        fn lists_prefix_matches_before_substring_matches() {
            let accounts = accounts();
            let found = suggest(&accounts, "ch", 10);
            assert_eq!(
                names(&found),
                [
                    "Chase Checking",
                    "Chase Credit Card",
                    "Capital One Checking",
                    "Empower Checking"
                ]
            );
        }

        #[test]
        fn respects_limit() {
            let accounts = accounts();
            assert_eq!(suggest(&accounts, "ch", 2).len(), 2);
        }

        #[test]
        fn blank_input_lists_everything_alphabetically() {
            let accounts = accounts();
            let found = suggest(&accounts, " ", 10);
            assert_eq!(
                names(&found),
                [
                    "Ally Savings",
                    "Capital One Checking",
                    "Chase Checking",
                    "Chase Credit Card",
                    "Empower Checking"
                ]
            );
        }

        #[test]
        fn returns_nothing_when_no_name_contains_input() {
            let accounts = accounts();
            assert_eq!(suggest(&accounts, "fidelity", 10).len(), 0);
        }
    }

    mod filter_by_name {
        use super::*;

        #[test]
        fn keeps_names_containing_the_text_in_order() {
            let accounts = accounts();
            assert_eq!(
                names(&filter_by_name(&accounts, " CHECKING ")),
                ["Empower Checking", "Chase Checking", "Capital One Checking"]
            );
        }

        #[test]
        fn blank_text_keeps_everything() {
            let accounts = accounts();
            assert_eq!(filter_by_name(&accounts, "").len(), 5);
        }
    }

    mod completions {
        use super::*;

        #[test]
        fn blank_input_suggests_nothing() {
            let accounts = accounts();
            assert_eq!(completions(&accounts, "  ", 10).len(), 0);
        }

        #[test]
        fn excludes_exact_match() {
            let accounts = vec![account(1, "Gas"), account(2, "Gas Station")];
            let found = completions(&accounts, "gas", 10);
            assert_eq!(names(&found), ["Gas Station"]);
        }

        #[test]
        fn returns_nothing_when_only_exact_match_contains_input() {
            let accounts = accounts();
            assert_eq!(completions(&accounts, "Chase Checking", 1).len(), 0);
        }
    }

    mod complete {
        use super::*;

        #[test]
        fn prefers_exact_match() {
            let accounts = vec![account(1, "Gas Station"), account(2, "Gas")];
            assert_eq!(complete(&accounts, "gas").map(|a| a.id.0), Some(2));
        }

        #[test]
        fn falls_back_to_first_suggestion() {
            let accounts = accounts();
            let found = complete(&accounts, "ally");
            assert_eq!(found.map(|a| a.name.as_str()), Some("Ally Savings"));
        }

        #[test]
        fn blank_input_completes_to_nothing() {
            let accounts = accounts();
            assert_eq!(complete(&accounts, ""), None);
        }
    }
}
