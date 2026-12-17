//! Messages for repeating transactions.

use super::plural;

use chrono::NaiveDate;

use crate::dates::format_date;
use crate::model::Repeat;
use crate::schedule::Schedule;

/// Short name of a repeat: `"Rent"`, or `"Checking → Landlord"` when the
/// memo is blank.
#[must_use]
pub fn repeat_name(repeat: &Repeat) -> String {
    let memo = repeat.memo.trim();
    if memo.is_empty() {
        format!("\"{} → {}\"", repeat.from.name, repeat.to.name)
    } else {
        format!("\"{memo}\"")
    }
}

/// Short description: `"Rent" ($1,200.00)`, or `"Checking → Landlord"
/// ($1,200.00)` when the memo is blank.
#[must_use]
pub fn describe_repeat(repeat: &Repeat) -> String {
    format!("{} ({})", repeat_name(repeat), repeat.amount)
}

/// Note under the Entry page's repeat options (and the repeat editor),
/// describing what saving does. `dates` are the occurrences saved now (up
/// to the [`horizon`](crate::schedule::horizon)); `more_later` is `true`
/// when the repeat goes on past them, so more are added as time passes.
///
/// - `Repeats every month from 12/10/2026, no end: saves 13 transactions
///   through 12/10/2027 now and adds more as time passes`
/// - `Repeats every month from 12/10/2026 until 3/10/2027: saves 4
///   transactions`
#[must_use]
pub fn repeat_note(
    rule: &Schedule,
    start: NaiveDate,
    dates: &[NaiveDate],
    more_later: bool,
) -> String {
    let span = match rule.until {
        Some(until) => format!(
            "{} from {} until {}",
            rule.every_text(),
            format_date(start),
            format_date(until)
        ),
        None => format!("{} from {}, no end", rule.every_text(), format_date(start)),
    };
    let saves = plural(dates.len(), "transaction");
    match (more_later, dates.last()) {
        (true, Some(last)) => format!(
            "Repeats {span}: saves {saves} through {} now and adds more as time passes",
            format_date(*last)
        ),
        (true, None) => format!("Repeats {span}: saves transactions as their dates come near"),
        (false, _) => format!("Repeats {span}: saves {saves}"),
    }
}

/// Hint next to the repeat's Until input.
pub const REPEAT_UNTIL_HINT: &str = "blank = no end";

/// Status after saving a new repeat: `Saved repeat "Rent" ($1,200.00) with
/// 13 transactions`.
#[must_use]
pub fn repeat_created(repeat: &Repeat, created: usize) -> String {
    format!(
        "Saved repeat {} with {}",
        describe_repeat(repeat),
        plural(created, "transaction")
    )
}

/// Status after editing a repeat, whose upcoming transactions were
/// replaced by `created` new ones: `Updated repeat "Rent" ($1,200.00); 12
/// upcoming transactions saved`.
#[must_use]
pub fn repeat_updated(repeat: &Repeat, created: usize) -> String {
    format!(
        "Updated repeat {}; {} saved",
        describe_repeat(repeat),
        plural(created, "upcoming transaction")
    )
}

/// Status after deleting a repeat and `removed` of its upcoming
/// transactions: `Deleted repeat "Rent" ($1,200.00) and 12 upcoming
/// transactions`.
#[must_use]
pub fn repeat_deleted(repeat: &Repeat, removed: usize) -> String {
    let deleted = format!("Deleted repeat {}", describe_repeat(repeat));
    if removed == 0 {
        deleted
    } else {
        format!("{deleted} and {}", plural(removed, "upcoming transaction"))
    }
}

/// Confirmation before deleting a repeat with `upcoming` transactions after
/// today that weren't edited on their own (see
/// [`Snapshot::repeat_upcoming`](crate::Snapshot::repeat_upcoming)): `Delete
/// repeat "Rent" ($1,200.00)? Its 12 upcoming transactions will be deleted;
/// past and edited ones stay.`
#[must_use]
pub fn confirm_delete_repeat(repeat: &Repeat, upcoming: usize) -> String {
    let question = format!("Delete repeat {}?", describe_repeat(repeat));
    match upcoming {
        0 => format!("{question} No upcoming transactions will be deleted; past ones stay."),
        1 => format!(
            "{question} Its 1 upcoming transaction will be deleted; past and edited ones stay."
        ),
        n => format!(
            "{question} Its {n} upcoming transactions will be deleted; past and edited ones stay."
        ),
    }
}

/// Note in the transaction edit dialog for an occurrence of a repeat:
/// `Part of the repeat "Rent"; saving changes only this one`.
#[must_use]
pub fn part_of_repeat(repeat: &Repeat) -> String {
    format!(
        "Part of the repeat {}; saving changes only this one",
        repeat_name(repeat)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::confirm_delete_category;
    use crate::model::fixtures::{category, date, repeat};
    use crate::schedule::Interval;
    use crate::snapshot::CategoryUsage;

    fn rent() -> Repeat {
        repeat(1, "Rent", 120_000, date(2026, 12, 10))
    }

    fn monthly(until: Option<NaiveDate>) -> Schedule {
        Schedule {
            every: 1,
            interval: Interval::Month,
            until,
        }
    }

    #[test]
    fn note_without_end() {
        let dates: Vec<NaiveDate> = (0..13)
            .map(|n| {
                date(2026, 12, 10)
                    .checked_add_months(chrono::Months::new(n))
                    .unwrap()
            })
            .collect();
        assert_eq!(
            repeat_note(&monthly(None), date(2026, 12, 10), &dates, true),
            "Repeats every month from 12/10/2026, no end: saves 13 transactions \
             through 12/10/2027 now and adds more as time passes"
        );
    }

    #[test]
    fn note_with_end() {
        let dates = [
            date(2026, 12, 10),
            date(2027, 1, 10),
            date(2027, 2, 10),
            date(2027, 3, 10),
        ];
        assert_eq!(
            repeat_note(
                &monthly(Some(date(2027, 3, 10))),
                date(2026, 12, 10),
                &dates,
                false
            ),
            "Repeats every month from 12/10/2026 until 3/10/2027: saves 4 transactions"
        );
    }

    #[test]
    fn note_with_a_far_end_adds_more_later() {
        let rule = Schedule {
            every: 2,
            interval: Interval::Year,
            until: Some(date(2040, 1, 1)),
        };
        assert_eq!(
            repeat_note(&rule, date(2026, 12, 10), &[date(2026, 12, 10)], true),
            "Repeats every 2 years from 12/10/2026 until 1/1/2040: saves 1 transaction \
             through 12/10/2026 now and adds more as time passes"
        );
    }

    #[test]
    fn created_counts_transactions() {
        assert_eq!(
            repeat_created(&rent(), 13),
            "Saved repeat \"Rent\" ($1,200.00) with 13 transactions"
        );
    }

    #[test]
    fn updated_counts_new_transactions() {
        assert_eq!(
            repeat_updated(&rent(), 12),
            "Updated repeat \"Rent\" ($1,200.00); 12 upcoming transactions saved"
        );
    }

    #[test]
    fn deleted_counts_removed_transactions() {
        assert_eq!(
            repeat_deleted(&rent(), 12),
            "Deleted repeat \"Rent\" ($1,200.00) and 12 upcoming transactions"
        );
    }

    #[test]
    fn deleted_without_removals() {
        assert_eq!(
            repeat_deleted(&rent(), 0),
            "Deleted repeat \"Rent\" ($1,200.00)"
        );
    }

    #[test]
    fn confirm_delete_counts_upcoming() {
        assert_eq!(
            confirm_delete_repeat(&rent(), 12),
            "Delete repeat \"Rent\" ($1,200.00)? Its 12 upcoming transactions will be \
             deleted; past and edited ones stay."
        );
    }

    #[test]
    fn confirm_delete_with_one_upcoming() {
        assert_eq!(
            confirm_delete_repeat(&rent(), 1),
            "Delete repeat \"Rent\" ($1,200.00)? Its 1 upcoming transaction will be \
             deleted; past and edited ones stay."
        );
    }

    #[test]
    fn part_of_repeat_names_it() {
        assert_eq!(
            part_of_repeat(&rent()),
            "Part of the repeat \"Rent\"; saving changes only this one"
        );
    }

    #[test]
    fn blank_memo_uses_the_accounts() {
        let mut blank = rent();
        blank.memo = " ".into();
        assert_eq!(repeat_name(&blank), "\"Checking → Landlord\"");
    }

    #[test]
    fn confirm_delete_category_lists_repeats() {
        let usage = CategoryUsage {
            transactions: 3,
            repeats: 2,
        };
        assert_eq!(
            confirm_delete_category(&category(2, "Rent"), usage),
            "Delete category \"Rent\"? 3 transactions and 2 repeats will move to \"Other\"."
        );
    }
}
