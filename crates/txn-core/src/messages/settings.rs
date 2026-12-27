//! Messages and labels for the Settings page.

/// Status line after the user saves the number of pie slices, e.g.
/// "Pie charts show the top 5 categories or accounts" (n = 1: "Pie charts show the top
/// category or account").
#[must_use]
pub fn pie_slices_set(n: u32) -> String {
    if n == 1 {
        "Pie charts show the top category or account".to_owned()
    } else {
        format!("Pie charts show the top {n} categories or accounts")
    }
}

/// Settings label of the "match the amount too" words (a text box of
/// comma-separated words follows it).
pub const AMOUNT_WORDS_LABEL: &str = "Match the amount too for descriptions containing";

/// Hint under (or placeholder of) the "match the amount too" text box.
pub const AMOUNT_WORDS_HINT: &str = "Words separated by commas, e.g. PayPal, Venmo; blank for none";

/// Status line after the user saves the "match the amount too" words, e.g.
/// `Descriptions containing PayPal, Venmo or Square match only the same
/// amount`; `No descriptions need the same amount` for none.
#[must_use]
pub fn amount_words_set(words: &[String]) -> String {
    match words {
        [] => "No descriptions need the same amount".to_owned(),
        [word] => format!("Descriptions containing {word} match only the same amount"),
        [rest @ .., last] => format!(
            "Descriptions containing {} or {last} match only the same amount",
            rest.join(", ")
        ),
    }
}

/// Error when the "match the amount too" text has too many words.
#[must_use]
pub fn too_many_amount_words() -> String {
    format!(
        "List at most {} words to match the amount for",
        crate::bulk::MAX_AMOUNT_WORDS
    )
}

/// Error when one "match the amount too" word is too long.
#[must_use]
pub fn amount_word_too_long(word: &str) -> String {
    format!(
        "\"{word}\" is too long: words can have at most {} characters",
        crate::bulk::MAX_AMOUNT_WORD_CHARS
    )
}

/// Settings label of the "Track new accounts" checkbox.
pub const TRACK_NEW_ACCOUNTS_LABEL: &str = "Track new accounts";

/// Hint next to the "Track new accounts" checkbox.
pub const TRACK_NEW_ACCOUNTS_HINT: &str = "Accounts made from new names in Entry, Repeats and Import start tracked; turn off if most are payees";

/// Status line after the user changes "Track new accounts".
#[must_use]
pub fn track_new_accounts_set(on: bool) -> String {
    if on {
        "New accounts start tracked".to_owned()
    } else {
        "New accounts start untracked".to_owned()
    }
}

/// Status after the Settings page's changes are saved on the server.
pub const SETTINGS_SAVED: &str = "Settings saved";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amount_words_set_lists_the_words() {
        assert_eq!(
            amount_words_set(&["PayPal".into(), "Venmo".into(), "Square".into()]),
            "Descriptions containing PayPal, Venmo or Square match only the same amount"
        );
    }

    #[test]
    fn amount_words_set_with_two_words() {
        assert_eq!(
            amount_words_set(&["PayPal".into(), "Venmo".into()]),
            "Descriptions containing PayPal or Venmo match only the same amount"
        );
    }

    #[test]
    fn amount_words_set_with_one_word() {
        assert_eq!(
            amount_words_set(&["PayPal".into()]),
            "Descriptions containing PayPal match only the same amount"
        );
    }

    #[test]
    fn amount_words_set_with_none() {
        assert_eq!(
            amount_words_set(&[]),
            "No descriptions need the same amount"
        );
    }

    #[test]
    fn amount_word_errors_name_the_limits() {
        assert_eq!(
            (too_many_amount_words(), amount_word_too_long("Venmo")),
            (
                "List at most 20 words to match the amount for".to_owned(),
                "\"Venmo\" is too long: words can have at most 40 characters".to_owned()
            )
        );
    }

    #[test]
    fn track_new_accounts_set_when_on() {
        assert_eq!(track_new_accounts_set(true), "New accounts start tracked");
    }

    #[test]
    fn track_new_accounts_set_when_off() {
        assert_eq!(
            track_new_accounts_set(false),
            "New accounts start untracked"
        );
    }

    #[test]
    fn pie_slices_set_names_the_count() {
        assert_eq!(
            pie_slices_set(5),
            "Pie charts show the top 5 categories or accounts"
        );
    }

    #[test]
    fn pie_slices_set_uses_the_singular_for_one() {
        assert_eq!(
            pie_slices_set(1),
            "Pie charts show the top category or account"
        );
    }
}
