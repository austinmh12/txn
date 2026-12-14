//! User-facing status lines and confirmation prompts, worded identically in
//! every interface.

use chrono::NaiveDate;

use crate::api::DataReset;
use crate::dates::format_date;
use crate::model::{Account, Bill, Category, OTHER_CATEGORY, Repeat, Transaction};
use crate::schedule::Schedule;
use crate::snapshot::CategoryUsage;

/// Label beside an import account or category that was filled in from the
/// user's earlier transactions rather than the file.
pub const FROM_HISTORY: &str = "from history";

/// Status after loading an import: `Filled 12 accounts from earlier
/// transactions`. `None` when `count` is zero, so there is nothing to say.
#[must_use]
pub fn filled_from_history(count: usize) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "Filled {} from earlier transactions",
            plural(count, "account")
        )
    })
}

/// `"1 transaction"`, `"3 transactions"`.
#[must_use]
pub fn plural(count: usize, noun: &str) -> String {
    let suffix = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{suffix}")
}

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

/// `text` with its first letter in upper case, for showing an error
/// message on its own.
#[must_use]
pub fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Short description: `"Spotify" ($21.99)`, or `"Checking → Grid" ($5.00)`
/// when the memo is blank.
#[must_use]
pub fn describe_transaction(txn: &Transaction) -> String {
    let memo = txn.memo.trim();
    if memo.is_empty() {
        format!("\"{} → {}\" ({})", txn.from.name, txn.to.name, txn.amount)
    } else {
        format!("\"{memo}\" ({})", txn.amount)
    }
}

/// Status after an import: `"Imported 42 transactions"`, plus
/// `", skipped 3 duplicates"` when rows matched existing transactions.
#[must_use]
pub fn import_finished(imported: usize, duplicates: usize) -> String {
    let imported = format!("Imported {}", plural(imported, "transaction"));
    if duplicates == 0 {
        imported
    } else {
        format!("{imported}, skipped {}", plural(duplicates, "duplicate"))
    }
}

/// Status after creating a transaction.
#[must_use]
pub fn transaction_created(txn: &Transaction) -> String {
    format!("Saved transaction {}", describe_transaction(txn))
}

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

/// Status after editing a transaction.
#[must_use]
pub fn transaction_updated(txn: &Transaction) -> String {
    format!("Updated transaction {}", describe_transaction(txn))
}

/// Status after editing a transaction and copying the edit to `matching`
/// others: `Updated transaction "Nat Grid" ($200.82) and 3 matching
/// transactions`.
#[must_use]
pub fn transactions_updated(txn: &Transaction, matching: u64) -> String {
    let updated = transaction_updated(txn);
    if matching == 0 {
        return updated;
    }
    let count = usize::try_from(matching).unwrap_or(usize::MAX);
    format!("{updated} and {}", plural(count, "matching transaction"))
}

/// Status after deleting a transaction.
#[must_use]
pub fn transaction_deleted(txn: &Transaction) -> String {
    format!("Deleted transaction {}", describe_transaction(txn))
}

/// Confirmation before deleting a transaction.
#[must_use]
pub fn confirm_delete_transaction(txn: &Transaction) -> String {
    format!(
        "Delete transaction {} on {}?",
        describe_transaction(txn),
        format_date(txn.date)
    )
}

/// Status after creating a bill.
#[must_use]
pub fn bill_created(bill: &Bill) -> String {
    format!("Saved bill \"{}\"", bill.memo)
}

/// Status after editing a bill.
#[must_use]
pub fn bill_updated(bill: &Bill) -> String {
    format!("Updated bill \"{}\"", bill.memo)
}

/// Status after deleting a bill.
#[must_use]
pub fn bill_deleted(bill: &Bill) -> String {
    format!("Deleted bill \"{}\"", bill.memo)
}

/// Confirmation before deleting a bill.
#[must_use]
pub fn confirm_delete_bill(bill: &Bill) -> String {
    format!("Delete bill \"{}\"?", bill.memo)
}

/// Status after adding a category.
#[must_use]
pub fn category_created(category: &Category) -> String {
    format!("Added category \"{}\"", category.name)
}

/// Status after renaming a category.
#[must_use]
pub fn category_renamed(old_name: &str, category: &Category) -> String {
    format!("Renamed category \"{old_name}\" to \"{}\"", category.name)
}

/// Status after deleting a category whose `moved` transactions went to "Other".
#[must_use]
pub fn category_deleted(category: &Category, moved: u64) -> String {
    let deleted = format!("Deleted category \"{}\"", category.name);
    if moved == 0 {
        return deleted;
    }
    let moved = usize::try_from(moved).unwrap_or(usize::MAX);
    format!(
        "{deleted}; {} moved to \"{OTHER_CATEGORY}\"",
        plural(moved, "transaction")
    )
}

/// Confirmation before deleting a category, saying what moves to "Other".
#[must_use]
pub fn confirm_delete_category(category: &Category, usage: CategoryUsage) -> String {
    let question = format!("Delete category \"{}\"?", category.name);
    let parts: Vec<String> = [
        (usage.transactions, "transaction"),
        (usage.bills, "bill"),
        (usage.repeats, "repeat"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, noun)| plural(count, noun))
    .collect();
    match parts.split_last() {
        None => format!("{question} Nothing uses it."),
        Some((last, [])) => format!("{question} {last} will move to \"{OTHER_CATEGORY}\"."),
        Some((last, rest)) => format!(
            "{question} {} and {last} will move to \"{OTHER_CATEGORY}\".",
            rest.join(", ")
        ),
    }
}

/// Status after renaming an account.
#[must_use]
pub fn account_renamed(old_name: &str, account: &Account) -> String {
    format!("Renamed account \"{old_name}\" to \"{}\"", account.name)
}

/// Status after marking an account tracked or untracked.
#[must_use]
pub fn account_tracking_changed(account: &Account) -> String {
    if account.tracked {
        format!("\"{}\" is now counted in totals", account.name)
    } else {
        format!("\"{}\" is no longer counted in totals", account.name)
    }
}

/// Status after deleting all data (Settings → Delete all data): `"Deleted
/// all data: 12 transactions, 1 bill, 3 accounts and 2 categories"`.
#[must_use]
pub fn data_reset(reset: &DataReset) -> String {
    let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    // `plural` would give "categorys".
    let categories = match reset.categories {
        1 => "1 category".to_owned(),
        n => format!("{n} categories"),
    };
    format!(
        "Deleted all data: {}, {}, {} and {categories}",
        plural(count(reset.transactions), "transaction"),
        plural(count(reset.bills), "bill"),
        plural(count(reset.accounts), "account"),
    )
}

/// Status after exporting transactions: `Exported 42 transactions to
/// "transactions.csv"`.
#[must_use]
pub fn transactions_exported(count: usize, file_name: &str) -> String {
    format!(
        "Exported {} to \"{file_name}\"",
        plural(count, "transaction")
    )
}

/// Error when trying to rename or delete a built-in category.
pub const PROTECTED_CATEGORY: &str =
    "the \"Other\" and \"Start\" categories cannot be changed or deleted";

/// Error when Change password is submitted without the current password.
pub const MISSING_CURRENT_PASSWORD: &str = "Enter your current password";

/// Shown on the sign-in page while connecting.
pub const SIGNING_IN: &str = "Signing in…";

/// Status after signing out (Settings → Sign out).
pub const SIGNED_OUT: &str = "Signed out";

/// Error when the web API is used without signing in (or after the server
/// restarted and forgot the session).
pub const NOT_SIGNED_IN: &str = "Not signed in. Sign in again.";

/// Status after signing in: `"Signed in as alice"`.
#[must_use]
pub fn signed_in(username: &str) -> String {
    format!("Signed in as {username}")
}

/// Error for a wrong username or password (sign-in, or the current password
/// when changing it).
pub const BAD_LOGIN: &str = "Wrong username or password";

/// Status after changing the password in Settings.
pub const PASSWORD_CHANGED: &str = "Password changed";

/// Status after the Settings page's changes are saved on the server.
pub const SETTINGS_SAVED: &str = "Settings saved";

/// Error when nothing answers at the server address, e.g.
/// `"Could not reach the server at https://budget.example.com"`.
#[must_use]
pub fn server_unreachable(server: &str) -> String {
    format!("Could not reach the server at {server}")
}

/// Shown (by the server at startup, and to the admin) when the database is
/// missing migrations this build needs.
#[must_use]
pub const fn schema_out_of_date() -> &'static str {
    "The database schema is out of date. Ask the admin to run `txn-admin migrate` \
     with the database owner's credentials, then start the server again."
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, category, date, repeat, transaction};
    use crate::schedule::Interval;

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

    #[test]
    fn transactions_exported_counts_and_names_the_file() {
        assert_eq!(
            transactions_exported(1, "t.csv"),
            "Exported 1 transaction to \"t.csv\""
        );
    }

    #[test]
    fn signed_in_names_the_user() {
        assert_eq!(signed_in("alice"), "Signed in as alice");
    }

    #[test]
    fn server_unreachable_names_the_server() {
        assert_eq!(
            server_unreachable("https://budget.example.com"),
            "Could not reach the server at https://budget.example.com"
        );
    }

    #[test]
    fn schema_out_of_date_names_the_admin_command() {
        assert!(schema_out_of_date().contains("txn-admin migrate"));
    }

    #[test]
    fn transactions_updated_counts_matches() {
        assert_eq!(
            transactions_updated(&txn("Spotify"), 3),
            "Updated transaction \"Spotify\" ($21.99) and 3 matching transactions"
        );
    }

    #[test]
    fn transactions_updated_without_matches_is_a_plain_update() {
        assert_eq!(
            transactions_updated(&txn("Spotify"), 0),
            transaction_updated(&txn("Spotify"))
        );
    }

    #[test]
    fn capitalise_upper_cases_the_first_letter() {
        assert_eq!(capitalise("the end"), "The end");
    }

    #[test]
    fn import_finished_counts_transactions() {
        assert_eq!(import_finished(1, 0), "Imported 1 transaction");
    }

    #[test]
    fn import_finished_mentions_skipped_duplicates() {
        assert_eq!(
            import_finished(42, 3),
            "Imported 42 transactions, skipped 3 duplicates"
        );
    }

    fn txn(memo: &str) -> Transaction {
        transaction(
            1,
            date(2026, 11, 27),
            memo,
            2199,
            &account(1, "Checking"),
            &account(2, "Spotify"),
        )
    }

    #[test]
    fn filled_from_history_counts_accounts() {
        assert_eq!(
            filled_from_history(12).as_deref(),
            Some("Filled 12 accounts from earlier transactions")
        );
    }

    #[test]
    fn filled_from_history_singular() {
        assert_eq!(
            filled_from_history(1).as_deref(),
            Some("Filled 1 account from earlier transactions")
        );
    }

    #[test]
    fn filled_from_history_is_silent_for_none() {
        assert_eq!(filled_from_history(0), None);
    }

    #[test]
    fn plural_singular() {
        assert_eq!(plural(1, "transaction"), "1 transaction");
    }

    #[test]
    fn plural_many() {
        assert_eq!(plural(3, "bill"), "3 bills");
    }

    #[test]
    fn plural_zero() {
        assert_eq!(plural(0, "bill"), "0 bills");
    }

    #[test]
    fn describe_uses_memo_and_amount() {
        assert_eq!(
            describe_transaction(&txn("Spotify")),
            "\"Spotify\" ($21.99)"
        );
    }

    #[test]
    fn describe_falls_back_to_accounts_for_blank_memo() {
        assert_eq!(
            describe_transaction(&txn(" ")),
            "\"Checking → Spotify\" ($21.99)"
        );
    }

    #[test]
    fn transaction_created_message() {
        assert_eq!(
            transaction_created(&txn("Spotify")),
            "Saved transaction \"Spotify\" ($21.99)"
        );
    }

    #[test]
    fn confirm_delete_transaction_includes_date() {
        assert_eq!(
            confirm_delete_transaction(&txn("Spotify")),
            "Delete transaction \"Spotify\" ($21.99) on 11/27/2026?"
        );
    }

    #[test]
    fn category_deleted_reports_moved_count() {
        assert_eq!(
            category_deleted(&category(2, "Gas"), 3),
            "Deleted category \"Gas\"; 3 transactions moved to \"Other\""
        );
    }

    #[test]
    fn category_deleted_without_moves() {
        assert_eq!(
            category_deleted(&category(2, "Gas"), 0),
            "Deleted category \"Gas\""
        );
    }

    #[test]
    fn confirm_delete_category_lists_what_moves() {
        let usage = CategoryUsage {
            transactions: 1,
            bills: 2,
            repeats: 0,
        };
        assert_eq!(
            confirm_delete_category(&category(2, "Gas"), usage),
            "Delete category \"Gas\"? 1 transaction and 2 bills will move to \"Other\"."
        );
    }

    #[test]
    fn confirm_delete_unused_category() {
        assert_eq!(
            confirm_delete_category(&category(2, "Gas"), CategoryUsage::default()),
            "Delete category \"Gas\"? Nothing uses it."
        );
    }

    #[test]
    fn account_untracked_message() {
        let mut wegmans = account(4, "Wegmans");
        wegmans.tracked = false;
        assert_eq!(
            account_tracking_changed(&wegmans),
            "\"Wegmans\" is no longer counted in totals"
        );
    }

    #[test]
    fn account_tracked_message() {
        assert_eq!(
            account_tracking_changed(&account(4, "Wegmans")),
            "\"Wegmans\" is now counted in totals"
        );
    }

    #[test]
    fn other_category_constant_is_used_in_messages() {
        assert!(
            category_deleted(&category(2, "Gas"), 1).ends_with(&format!("\"{OTHER_CATEGORY}\""))
        );
    }

    #[test]
    fn data_reset_counts_everything_removed() {
        let reset = DataReset {
            transactions: 12,
            bills: 1,
            accounts: 3,
            categories: 2,
        };
        assert_eq!(
            data_reset(&reset),
            "Deleted all data: 12 transactions, 1 bill, 3 accounts and 2 categories"
        );
    }

    #[test]
    fn data_reset_uses_singular_category() {
        let reset = DataReset {
            categories: 1,
            ..DataReset::default()
        };
        assert_eq!(
            data_reset(&reset),
            "Deleted all data: 0 transactions, 0 bills, 0 accounts and 1 category"
        );
    }

    mod repeats {
        use super::*;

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
                bills: 1,
                repeats: 2,
            };
            assert_eq!(
                confirm_delete_category(&category(2, "Rent"), usage),
                "Delete category \"Rent\"? 3 transactions, 1 bill and 2 repeats will move to \"Other\"."
            );
        }
    }
}
