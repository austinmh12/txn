//! Messages for repeat suggestions (the Repeats page's "Suggested repeats"
//! list; see [`suggest`](crate::suggest)).

use super::{describe_repeat, plural};

use crate::dates::format_date;
use crate::model::Repeat;
use crate::suggest::RepeatSuggestion;

/// Heading of the suggestion list on the Repeats page.
pub const SUGGESTIONS_TITLE: &str = "Suggested repeats";

/// Note under the heading.
pub const SUGGESTIONS_HINT: &str = "The same description and amount paid in recent months \
in a row. Make one a repeat to see it ahead of time, or dismiss it so it isn't suggested again.";

/// Button that turns a suggestion into a repeat.
pub const MAKE_REPEAT_BUTTON: &str = "Make repeat";

/// Button that dismisses a suggestion for good.
pub const DISMISS_SUGGESTION_BUTTON: &str = "Dismiss";

/// Short name of a suggestion: `"Rent" ($1,200.00)`.
#[must_use]
pub fn suggestion_name(suggestion: &RepeatSuggestion) -> String {
    format!("\"{}\" ({})", suggestion.memo, suggestion.amount)
}

/// One suggestion in the list: `"Rent" ($1,200.00), Checking → Landlord,
/// monthly for 3 months since 10/1/2026`.
#[must_use]
pub fn describe_suggestion(suggestion: &RepeatSuggestion) -> String {
    format!(
        "{}, {} → {}, monthly for {} since {}",
        suggestion_name(suggestion),
        suggestion.from,
        suggestion.to,
        plural(suggestion.months(), "month"),
        format_date(suggestion.start)
    )
}

/// Status after making a suggestion a repeat: `Saved repeat "Rent"
/// ($1,200.00) with its 3 past transactions and 12 new ones`.
#[must_use]
pub fn suggestion_accepted(repeat: &Repeat, attached: usize, created: usize) -> String {
    let past = plural(attached, "past transaction");
    let new = match created {
        0 => "no new ones".to_owned(),
        1 => "1 new one".to_owned(),
        n => format!("{} new ones", super::group_digits(n)),
    };
    format!(
        "Saved repeat {} with its {past} and {new}",
        describe_repeat(repeat)
    )
}

/// Status after dismissing a suggestion: `"Rent" ($1,200.00) won't be
/// suggested again`.
#[must_use]
pub fn suggestion_dismissed(suggestion: &RepeatSuggestion) -> String {
    format!("{} won't be suggested again", suggestion_name(suggestion))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TransactionId;
    use crate::model::fixtures::{date, repeat};
    use crate::money::Money;

    fn rent() -> RepeatSuggestion {
        RepeatSuggestion {
            memo: "Rent".into(),
            amount: Money::from_cents(120_000),
            category: "Housing".into(),
            from: "Checking".into(),
            to: "Landlord".into(),
            start: date(2026, 10, 1),
            last: date(2026, 12, 1),
            transactions: vec![TransactionId(1), TransactionId(2), TransactionId(3)],
        }
    }

    #[test]
    fn describes_a_suggestion() {
        assert_eq!(
            describe_suggestion(&rent()),
            "\"Rent\" ($1,200.00), Checking → Landlord, monthly for 3 months since 10/1/2026"
        );
    }

    #[test]
    fn accepted() {
        let saved = repeat(1, "Rent", 120_000, date(2026, 10, 1));
        assert_eq!(
            suggestion_accepted(&saved, 3, 12),
            "Saved repeat \"Rent\" ($1,200.00) with its 3 past transactions and 12 new ones"
        );
        assert_eq!(
            suggestion_accepted(&saved, 3, 1),
            "Saved repeat \"Rent\" ($1,200.00) with its 3 past transactions and 1 new one"
        );
    }

    #[test]
    fn dismissed() {
        assert_eq!(
            suggestion_dismissed(&rent()),
            "\"Rent\" ($1,200.00) won't be suggested again"
        );
    }
}
