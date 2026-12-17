//! User-facing status lines and confirmation prompts, worded identically in
//! every interface.

use std::fmt::Write as _;

use chrono::{DateTime, FixedOffset, NaiveDate};

use crate::api::{BudgetChange, DataReset};
use crate::backup::BackupCounts;
use crate::dates::format_date;
use crate::model::{
    Account, Budget, Category, OTHER_CATEGORY, Reconciliation, Repeat, START_CATEGORY, Transaction,
    TransactionId,
};
use crate::money::Money;
use crate::schedule::{Schedule, ScheduleError};
use crate::settings::{StartPage, SummarySection};
use crate::snapshot::{CategoryUsage, Snapshot};
use crate::summary::Month;
use crate::undo::UndoPoint;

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

/// `"1 transaction"`, `"3 transactions"`, `"1,234 transactions"`.
#[must_use]
pub fn plural(count: usize, noun: &str) -> String {
    let suffix = if count == 1 { "" } else { "s" };
    format!("{} {noun}{suffix}", group_digits(count))
}

/// `count` with thousands separators: `"1,234"`.
fn group_digits(count: usize) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// `"1 category"`, `"3 categories"` (`plural` would give "categorys").
fn categories(count: usize) -> String {
    if count == 1 {
        "1 category".to_owned()
    } else {
        format!("{} categories", group_digits(count))
    }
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
/// all data: 12 transactions, 3 accounts and 2 categories"`.
#[must_use]
pub fn data_reset(reset: &DataReset) -> String {
    let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    format!(
        "Deleted all data: {}, {} and {}",
        plural(count(reset.transactions), "transaction"),
        plural(count(reset.accounts), "account"),
        categories(count(reset.categories)),
    )
}

// ---- backup and restore ---------------------------------------------------

/// Settings button that saves a backup file.
pub const BACK_UP_BUTTON: &str = "Back up…";

/// Settings button that restores a backup file.
pub const RESTORE_BUTTON: &str = "Restore…";

/// Title and confirm button of the restore dialog.
pub const RESTORE: &str = "Restore";

/// Action in the Delete all data dialog that backs up before deleting.
pub const BACK_UP_FIRST: &str = "Back up first";

/// Label of the password field in the restore and Delete all data dialogs.
pub const PASSWORD_LABEL: &str = "Password";

/// Error in the restore or Delete all data dialog when the password is
/// wrong (the server answered [`BAD_LOGIN`]; the user stays signed in).
pub const WRONG_PASSWORD: &str = "Wrong password";

/// Error when a backup file isn't one (another JSON file, or no `format`).
pub const NOT_A_BACKUP: &str = "This file isn't a backup made by this app";

/// `"1,234 transactions, 3 repeats, 12 accounts and 20 categories"`, with
/// `", 20 categories and 6 budgets"` at the end when there are budgets.
fn backup_contents(counts: &BackupCounts) -> String {
    list_and(&[
        plural(counts.transactions, "transaction"),
        plural(counts.repeats, "repeat"),
        plural(counts.accounts, "account"),
        categories(counts.categories),
        if counts.budgets > 0 {
            plural(counts.budgets, "budget")
        } else {
            String::new()
        },
    ])
}

/// `"a, b and c"`, skipping empty parts.
fn list_and(parts: &[String]) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .map(String::as_str)
        .filter(|p| !p.is_empty())
        .collect();
    match parts.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// Status after backing up: `Backed up 1,234 transactions, 3 repeats, 12
/// accounts and 20 categories to "txn-backup-2026-12-14.json"`.
#[must_use]
pub fn backed_up(counts: &BackupCounts, file_name: &str) -> String {
    format!("Backed up {} to \"{file_name}\"", backup_contents(counts))
}

/// The restore confirmation: what the backup made on `created_on` holds
/// and what the user has now (`current`, e.g.
/// [`BackupCounts::of_snapshot`](crate::backup::BackupCounts::of_snapshot)),
/// all of which is deleted.
#[must_use]
pub fn confirm_restore(
    created_on: NaiveDate,
    backup: &BackupCounts,
    current: &BackupCounts,
) -> String {
    format!(
        "Replace all your data with the backup from {}? It has {}. Everything you have now \
         ({}) will be deleted, and your settings replaced.",
        format_date(created_on),
        backup_contents(backup),
        backup_contents(current),
    )
}

/// Status after restoring: `Restored the backup from 12/14/2026: 1,234
/// transactions, 3 repeats, 12 accounts and 20 categories`.
#[must_use]
pub fn restored(created_on: NaiveDate, counts: &BackupCounts) -> String {
    format!(
        "Restored the backup from {}: {}",
        format_date(created_on),
        backup_contents(counts)
    )
}

/// The Delete all data confirmation, with what will go, asking for the
/// password. The built-in categories are kept, so they aren't counted.
#[must_use]
pub fn confirm_delete_all_data(data: &Snapshot) -> String {
    let user_categories = data.categories.iter().filter(|c| !c.is_protected).count();
    let what = list_and(&[
        plural(data.transactions.len(), "transaction"),
        plural(data.repeats.len(), "repeat"),
        plural(data.accounts.len(), "account"),
        categories(user_categories),
        if data.budgets.is_empty() {
            String::new()
        } else {
            plural(data.budgets.len(), "budget")
        },
    ]);
    format!(
        "Permanently delete all data? This removes {what}, and cannot be undone. \
         The built-in \"{OTHER_CATEGORY}\" and \"{START_CATEGORY}\" categories are kept. \
         Enter your password to confirm."
    )
}

/// Error for a backup from a newer app: `This backup was made by a newer
/// version of the app (backup version 2). Update the app to restore it.`
#[must_use]
pub fn backup_too_new(version: u32) -> String {
    format!(
        "This backup was made by a newer version of the app (backup version {version}). \
         Update the app to restore it."
    )
}

/// Error for a file that isn't valid backup JSON; `detail` is serde's
/// message with its line and column.
#[must_use]
pub fn backup_unreadable(detail: &str) -> String {
    format!("Could not read the backup: {detail}")
}

/// Error for a blank name: `Account 3 in the backup has no name`.
#[must_use]
pub fn backup_blank_name(item: &str, index: usize) -> String {
    format!("{item} {index} in the backup has no name")
}

/// Error for a name listed twice (ignoring case): `The backup lists the
/// account "Checking" more than once`.
#[must_use]
pub fn backup_duplicate_name(kind: &str, name: &str) -> String {
    format!("The backup lists the {kind} \"{name}\" more than once")
}

/// Error for a reference to a name that isn't listed: `Transaction 12
/// refers to account "Chekcing", which isn't in the backup`.
#[must_use]
pub fn backup_missing_name(item: &str, index: usize, kind: &str, name: &str) -> String {
    format!("{item} {index} refers to {kind} \"{name}\", which isn't in the backup")
}

/// Error for a transaction whose repeat isn't listed: `Transaction 12
/// refers to repeat 7, which isn't in the backup`.
#[must_use]
pub fn backup_missing_repeat(index: usize, id: u64) -> String {
    format!("Transaction {index} refers to repeat {id}, which isn't in the backup")
}

/// Error for two repeats with the same id: `The backup lists repeat 3 more
/// than once`.
#[must_use]
pub fn backup_duplicate_repeat(id: u64) -> String {
    format!("The backup lists repeat {id} more than once")
}

/// Error for an amount of zero or less: `Transaction 12 in the backup has
/// an amount of zero or less`.
#[must_use]
pub fn backup_bad_amount(item: &str, index: usize) -> String {
    format!("{item} {index} in the backup has an amount of zero or less")
}

/// Error for the same From and To account: `Transaction 12 in the backup
/// moves money from an account to itself`.
#[must_use]
pub fn backup_same_account(item: &str, index: usize) -> String {
    format!("{item} {index} in the backup moves money from an account to itself")
}

/// Error for a repeat whose schedule can't be used: `Repeat 2 in the
/// backup: the end date … is before …`.
#[must_use]
pub fn backup_bad_schedule(index: usize, error: &ScheduleError) -> String {
    format!("Repeat {index} in the backup: {error}")
}

/// Error for a budget of the "Start" category: `Budget 2 in the backup is
/// for "Start", which can't have a budget`.
#[must_use]
pub fn backup_start_budget(index: usize) -> String {
    format!("Budget {index} in the backup is for \"{START_CATEGORY}\", which can't have a budget")
}

/// Error for a budget whose month doesn't start on the 1st: `Budget 2 in
/// the backup doesn't start on the 1st of a month`.
#[must_use]
pub fn backup_budget_month(index: usize) -> String {
    format!("Budget {index} in the backup doesn't start on the 1st of a month")
}

/// Error for a budget below zero: `Budget 2 in the backup has a negative
/// amount`.
#[must_use]
pub fn backup_negative_budget(index: usize) -> String {
    format!("Budget {index} in the backup has a negative amount")
}

/// Error for two budgets of a category from the same month: `The backup
/// lists the budget for "Groceries" from June 2026 more than once`.
#[must_use]
pub fn backup_duplicate_budget(category: &str, month: Month) -> String {
    format!("The backup lists the budget for \"{category}\" from {month} more than once")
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

// ---- reconcile ------------------------------------------------------------

/// Title of the Reconcile dialog.
pub const RECONCILE_TITLE: &str = "Reconcile";

/// Label of the Accounts page button that opens the Reconcile dialog.
pub const RECONCILE_BUTTON: &str = "Reconcile…";

/// Label of the Reconcile dialog's account input.
pub const RECONCILE_ACCOUNT_LABEL: &str = "Account";

/// Label of the Reconcile dialog's statement date input.
pub const STATEMENT_DATE_LABEL: &str = "Statement date";

/// Label of the Reconcile dialog's statement balance input.
pub const STATEMENT_BALANCE_LABEL: &str = "Statement balance";

/// Hint under the statement balance input.
pub const RECONCILE_SIGN_HINT: &str =
    "Enter the balance as the app shows it; a credit card you owe is negative";

/// Button that ticks every listed transaction.
pub const TICK_ALL: &str = "Tick all";

/// Button that unticks every listed transaction.
pub const UNTICK_ALL: &str = "Untick all";

/// Button that saves the reconciliation.
pub const RECONCILE_FINISH: &str = "Finish";

/// Hint next to the disabled Finish button while the difference isn't zero.
pub const RECONCILE_FINISH_HINT: &str = "Tick transactions until the difference is $0.00";

/// Shown in place of the last-reconciled line for a never reconciled account.
pub const NEVER_RECONCILED: &str = "Not reconciled yet";

/// Error when Reconcile is started without an account.
pub const RECONCILE_NO_ACCOUNT: &str = "Choose an account to reconcile";

/// Error when the statement date can't be read.
pub const RECONCILE_BAD_DATE: &str = "Enter the statement date as M/D/YYYY";

/// Error when the statement balance can't be read.
pub const RECONCILE_BAD_BALANCE: &str = "Enter the statement balance, e.g. 1234.56 or -250.00";

/// Error when the Reconcile dialog's account name matches no account:
/// `No account called "Chequing"`.
#[must_use]
pub fn no_such_account(name: &str) -> String {
    format!("No account called \"{}\"", name.trim())
}

/// The Reconcile dialog's live footer: `Statement $1,234.56 · Cleared
/// $1,200.00 · Difference $34.56`.
#[must_use]
pub fn reconcile_footer(statement: Money, cleared: Money, difference: Money) -> String {
    format!("Statement {statement} · Cleared {cleared} · Difference {difference}")
}

/// Shown when the account has no uncleared transactions up to the
/// statement date: `No uncleared transactions on or before 11/30/2026`.
#[must_use]
pub fn nothing_to_reconcile(statement_date: NaiveDate) -> String {
    format!(
        "No uncleared transactions on or before {}",
        format_date(statement_date)
    )
}

/// Status after finishing: `Reconciled Checking to 11/30/2026: 23
/// transactions cleared`.
#[must_use]
pub fn reconciled(account: &str, statement_date: NaiveDate, count: usize) -> String {
    format!(
        "Reconciled {account} to {}: {} cleared",
        format_date(statement_date),
        plural(count, "transaction")
    )
}

/// The account's last reconciliation: `Last reconciled 10/31/2026 at
/// $1,234.56`.
#[must_use]
pub fn last_reconciled(reconciliation: &Reconciliation) -> String {
    format!(
        "Last reconciled {} at {}",
        format_date(reconciliation.statement_date),
        reconciliation.balance
    )
}

/// Label of a transaction edit dialog's checkbox: `Cleared on Checking`.
#[must_use]
pub fn cleared_on(account: &str) -> String {
    format!("Cleared on {}", account.trim())
}

/// Why the server refused a reconciliation whose cleared balance doesn't
/// match: `The cleared balance $1,200.00 doesn't match the statement balance
/// $1,234.56 (difference $34.56)`.
#[must_use]
pub fn reconcile_mismatch(statement: Money, cleared: Money) -> String {
    format!(
        "The cleared balance {cleared} doesn't match the statement balance {statement} \
         (difference {})",
        statement - cleared
    )
}

/// Why the server refused to clear a transaction that isn't on the
/// account being reconciled (or isn't the user's): `Transaction 12 isn't on
/// this account`.
#[must_use]
pub fn not_on_account(id: TransactionId) -> String {
    format!("Transaction {id} isn't on this account")
}

// ---- end reconcile --------------------------------------------------------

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

/// Error when sign-in (or the current password in Change password) is paused
/// after too many wrong passwords: `"Too many sign-in attempts. Try again in
/// 2 minutes."`. Under a minute it counts seconds; otherwise whole minutes,
/// rounded up.
#[must_use]
pub fn too_many_sign_ins(retry_after_secs: u64) -> String {
    let wait = if retry_after_secs < 60 {
        plural(
            usize::try_from(retry_after_secs).unwrap_or(usize::MAX),
            "second",
        )
    } else {
        plural(
            usize::try_from(retry_after_secs.div_ceil(60)).unwrap_or(usize::MAX),
            "minute",
        )
    };
    format!("Too many sign-in attempts. Try again in {wait}.")
}

/// Status after changing the password in Settings.
pub const PASSWORD_CHANGED: &str = "Password changed";

/// Status after the Settings page's changes are saved on the server.
pub const SETTINGS_SAVED: &str = "Settings saved";

/// Status when the automatic check for changes on other devices fails, e.g.
/// `"Could not check for changes: connection refused"`. Shown once per run
/// of failures.
#[must_use]
pub fn sync_check_failed(detail: &str) -> String {
    format!("Could not check for changes: {detail}")
}

/// Status when settings changed on another device can't be loaded, e.g.
/// `"Could not load settings: timed out"`.
#[must_use]
pub fn settings_load_failed(detail: &str) -> String {
    format!("Could not load settings: {detail}")
}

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

// ---- undo -----------------------------------------------------------------

/// Settings → Your data item that lists the restore points.
pub const UNDO_BUTTON: &str = "Undo…";

/// Title of the undo list and its confirm button.
pub const UNDO: &str = "Undo";

/// The undo list when there are no restore points.
pub const NO_UNDO: &str = "Nothing to undo";

/// Where to reverse a bulk change; [`with_undo_hint`] appends it to the
/// change's status line.
pub const UNDO_HINT: &str = "Settings → Undo to reverse";

/// `status` after an undoable bulk change, with [`UNDO_HINT`]:
/// `Merged "Ally 2" into "Ally" (Settings → Undo to reverse)`.
#[must_use]
pub fn with_undo_hint(status: &str) -> String {
    format!("{status} ({UNDO_HINT})")
}

/// When a restore point was taken, in the user's time zone (`now`'s
/// offset): `3:42 PM` today, `12/12/2026 3:42 PM` on another day.
#[must_use]
pub fn undo_time(point: &UndoPoint, now: DateTime<FixedOffset>) -> String {
    let local = point.created_at.with_timezone(now.offset());
    let time = local.format("%-I:%M %p").to_string();
    if local.date_naive() == now.date_naive() {
        time
    } else {
        format!("{} {time}", format_date(local.date_naive()))
    }
}

/// `3 changes since` for an undo list row; `None` when nothing changed
/// after the point.
#[must_use]
pub fn changes_since(point: &UndoPoint) -> Option<String> {
    (point.changes_since > 0).then(|| {
        let count = usize::try_from(point.changes_since).unwrap_or(usize::MAX);
        format!("{} since", plural(count, "change"))
    })
}

/// The undo confirmation: `Undo "Merged "Ally 2" into "Ally"" from 3:42 PM?
/// Your data goes back to how it was before it. 3 changes made since will
/// also be undone.` (the last sentence only when there were any). `now`
/// gives the user's time zone, as for [`undo_time`].
#[must_use]
pub fn confirm_undo(point: &UndoPoint, now: DateTime<FixedOffset>) -> String {
    let mut text = format!(
        "Undo \"{}\" from {}? Your data goes back to how it was before it.",
        point.label,
        undo_time(point, now)
    );
    if point.changes_since > 0 {
        let count = usize::try_from(point.changes_since).unwrap_or(usize::MAX);
        let _ = write!(
            text,
            " {} made since will also be undone.",
            plural(count, "change")
        );
    }
    text
}

/// Status after undoing: `Undid "Merged "Ally 2" into "Ally""`.
#[must_use]
pub fn undone(point: &UndoPoint) -> String {
    format!("Undid \"{}\"", point.label)
}

/// Restore point label of a merge: `Merged "Ally 2" into "Ally"`.
#[must_use]
pub fn undo_label_merge(from: &str, into: &str) -> String {
    format!("Merged \"{}\" into \"{}\"", from.trim(), into.trim())
}

/// Restore point label of Rename accounts: `Renamed 3 accounts to "Amazon"`.
#[must_use]
pub fn undo_label_rename_accounts(count: usize, name: &str) -> String {
    format!(
        "Renamed {} to \"{}\"",
        plural(count, "account"),
        name.trim()
    )
}

/// Restore point label of Rename descriptions: `Renamed 14 descriptions to
/// "Spotify"`.
#[must_use]
pub fn undo_label_rename_descriptions(count: usize, description: &str) -> String {
    format!(
        "Renamed {} to \"{}\"",
        plural(count, "description"),
        description.trim()
    )
}

/// Restore point label of a bulk edit that doesn't change descriptions:
/// `Changed 12 transactions`.
#[must_use]
pub fn undo_label_bulk_edit(count: usize) -> String {
    format!("Changed {}", plural(count, "transaction"))
}

/// Restore point label of an edit applied to matching transactions:
/// `Changed 12 transactions like "RENT"` (`count` includes the edited one).
#[must_use]
pub fn undo_label_edit_matching(count: usize, memo: &str) -> String {
    format!(
        "Changed {} like \"{}\"",
        plural(count, "transaction"),
        memo.trim()
    )
}

/// Restore point label of deleting a category: `Deleted category "Gas"`.
#[must_use]
pub fn undo_label_delete_category(name: &str) -> String {
    format!("Deleted category \"{}\"", name.trim())
}

/// Restore point label of editing a repeat: `Edited repeat "Rent"`.
#[must_use]
pub fn undo_label_edit_repeat(memo: &str) -> String {
    format!("Edited repeat \"{}\"", memo.trim())
}

/// Restore point label of deleting a repeat: `Deleted repeat "Rent"`.
#[must_use]
pub fn undo_label_delete_repeat(memo: &str) -> String {
    format!("Deleted repeat \"{}\"", memo.trim())
}

/// Restore point label of an import: `Imported 120 transactions from
/// "bank.csv"` (only the file name of a path), or `Imported 120
/// transactions` without a file name.
#[must_use]
pub fn undo_label_import(count: usize, file_name: Option<&str>) -> String {
    let imported = format!("Imported {}", plural(count, "transaction"));
    let name = file_name
        .map(|path| path.rsplit(['/', '\\']).next().unwrap_or(path).trim())
        .filter(|name| !name.is_empty());
    match name {
        Some(name) => format!("{imported} from \"{name}\""),
        None => imported,
    }
}

// ---- budgets --------------------------------------------------------------

/// Heading of the Budget column (Categories page; Details Debit tables).
pub const BUDGET_COLUMN: &str = "Budget";

/// Heading of the Left column (Details Debit tables): budget − spent,
/// negative (red) when over.
pub const LEFT_COLUMN: &str = "Left";

/// Heading of the year-to-date Budget column (Summary page's Debit month
/// table): the budgets of the months so far that have one.
pub const YTD_BUDGET_COLUMN: &str = "YTD Budget";

/// Heading of the year-to-date Left column (Summary page's Debit month
/// table): YTD Budget − spending in those same months.
pub const YTD_LEFT_COLUMN: &str = "YTD Left";

/// Title of the Summary page's Budgets panel.
pub const BUDGETS_TITLE: &str = "Budgets";

/// Categories page action that opens the Budget dialog (not for "Start").
pub const BUDGET_BUTTON: &str = "Budget…";

/// Label of the Budget dialog's amount field.
pub const BUDGET_AMOUNT_LABEL: &str = "Amount";

/// Label of the Budget dialog's month picker.
pub const BUDGET_FROM_LABEL: &str = "From month";

/// Hint beside the Budget dialog's amount field.
pub const BUDGET_AMOUNT_HINT: &str = "blank = no budget from this month";

/// Heading of the Budget dialog's list of entries.
pub const BUDGET_HISTORY_LABEL: &str = "History";

/// Button beside each entry of the Budget dialog's history.
pub const BUDGET_REMOVE: &str = "Remove";

/// The Budget dialog's history when the category has no entries.
pub const NO_BUDGET_HISTORY: &str = "No budget yet";

/// Error for a budget of the built-in "Start" category.
pub const START_NO_BUDGET: &str = "The \"Start\" category can't have a budget";

/// Error for a budget below zero.
pub const BUDGET_NEGATIVE: &str = "A budget can't be negative";

/// Error for a budget amount that isn't a number.
pub const BUDGET_BAD_AMOUNT: &str = "Enter the budget as an amount, e.g. 600 or 600.00";

/// `"Jun 2026"`: a month as the Budget dialog's history shows it.
fn short_month(month: Month) -> String {
    format!(
        "{} {}",
        month.name().get(..3).unwrap_or_default(),
        month.year()
    )
}

/// Title of the Budget dialog: `Budget for "Groceries"`.
#[must_use]
pub fn budget_title(category: &str) -> String {
    format!("Budget for \"{category}\"")
}

/// One line of the Budget dialog's history: `$600.00 from Jun 2026`, or
/// `No budget from Oct 2026` for a zero entry.
#[must_use]
pub fn budget_entry(entry: &Budget) -> String {
    let month = short_month(Month::containing(entry.start_month));
    if entry.amount.is_positive() {
        format!("{} from {month}", entry.amount)
    } else {
        format!("No budget from {month}")
    }
}

/// Status after a budget change of `category` was saved: `Budget for
/// "Groceries" set to $600.00 from June 2026`, `No budget for "Groceries"
/// from June 2026` (amount 0), or `Budget for "Groceries" removed from June
/// 2026` (the entry deleted).
#[must_use]
pub fn budget_saved(category: &str, change: &BudgetChange) -> String {
    let month = Month::containing(change.from_month);
    match change.amount {
        Some(amount) if amount.is_positive() => {
            format!("Budget for \"{category}\" set to {amount} from {month}")
        }
        Some(_) => format!("No budget for \"{category}\" from {month}"),
        None => format!("Budget for \"{category}\" removed from {month}"),
    }
}

/// A Summary bar's label: `$123.45 / $600.00` (spent / budget).
#[must_use]
pub fn budget_amounts(spent: Money, budget: Money) -> String {
    format!("{spent} / {budget}")
}

/// The Summary Budgets panel's total line: `Spent $1,234.56 of $2,000.00 ·
/// $765.44 left`, or `… · $120.00 over`.
#[must_use]
pub fn budget_total(spent: Money, budget: Money) -> String {
    format!(
        "Spent {spent} of {budget} · {}",
        left_or_over(budget - spent)
    )
}

/// `"$304.83 left"`, or `"$45.00 over"` when `left` is negative.
fn left_or_over(left: Money) -> String {
    if left.is_negative() {
        format!("{} over", -left)
    } else {
        format!("{left} left")
    }
}

/// A Left or YTD Left cell of the Summary month table: `"✓ $304.83"` within
/// the budget (exactly 0 left included), `"✗ -$45.00"` over it.
#[must_use]
pub fn budget_left(left: Money) -> String {
    let mark = if left.is_negative() { '✗' } else { '✓' };
    format!("{mark} {left}")
}

/// Explanation of a month's Budget and Left cells: `"Budget $331.82 for Dec
/// 2026 · spent $26.99 · $304.83 left"` (or `"… · $45.00 over"`).
#[must_use]
pub fn budget_month_explain(month: Month, budget: Money, spent: Money) -> String {
    format!(
        "Budget {budget} for {} · spent {spent} · {}",
        short_month(month),
        left_or_over(budget - spent)
    )
}

/// The months marked in `months` (January first) as a short list with runs
/// collapsed and the year at the end: `"Jan–Mar, May and Jul–Dec 2026"`,
/// `"Jan and Mar 2026"`, `"Nov–Dec 2026"`. Empty when none is marked.
#[must_use]
pub fn month_list(year: i32, months: &[bool; 12]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, _) in months.iter().enumerate().filter(|(_, marked)| **marked) {
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == i => *end = i,
            _ => runs.push((i, i)),
        }
    }
    let items: Vec<String> = runs
        .into_iter()
        .map(|(start, end)| {
            if start == end {
                short_month_name(start).to_owned()
            } else {
                format!("{}–{}", short_month_name(start), short_month_name(end))
            }
        })
        .collect();
    match items.split_last() {
        None => String::new(),
        Some((last, [])) => format!("{last} {year}"),
        Some((last, rest)) => format!("{} and {last} {year}", rest.join(", ")),
    }
}

/// `"Jan"` for index 0.
fn short_month_name(index: usize) -> &'static str {
    crate::summary::MONTH_NAMES
        .get(index)
        .and_then(|name| name.get(..3))
        .unwrap_or_default()
}

/// Explanation of the YTD Budget and YTD Left cells for `month`: the
/// budgets of the months marked in `budgeted` from January to `month`
/// (later ones are ignored) against what was spent in those months.
///
/// `"Budgets of Jan and Mar–Dec 2026 (the months with one): $3,521.82 ·
/// spent in those months $27.00 · $3,494.82 left"`; when every month so far
/// has one, `"Budgets of Jan–Mar 2026: $300.00 · spent $400.00 · $100.00
/// over"`; a single month says `"Budget of Jan 2026: …"` (or `"Budget of
/// Mar 2026 (the only month with one): … · spent in that month …"`).
#[must_use]
pub fn budget_ytd_explain(
    month: Month,
    budgeted: &[bool; 12],
    budget: Money,
    spent: Money,
) -> String {
    let through = usize::try_from(month.number()).unwrap_or(12).min(12);
    let mut months = [false; 12];
    months[..through].copy_from_slice(&budgeted[..through]);
    let count = months.iter().filter(|m| **m).count();
    let every = count == through;
    let noun = if count == 1 { "Budget" } else { "Budgets" };
    let (note, spent_in) = match (every, count) {
        (true, _) => ("", "spent"),
        (false, 1) => (" (the only month with one)", "spent in that month"),
        (false, _) => (" (the months with one)", "spent in those months"),
    };
    format!(
        "{noun} of {}{note}: {budget} · {spent_in} {spent} · {}",
        month_list(month.year(), &months),
        left_or_over(budget - spent)
    )
}

// ---- summary comparisons --------------------------------------------------

/// A comparison cell of the Summary month table, from the selected month's
/// `amount` and the `compared` month's: `"▲ $120.00"` for a rise, `"▼
/// $45.00"` for a fall, `"$0.00"` when both are the same non-zero amount and
/// `"—"` when both are zero.
#[must_use]
pub fn change_text(amount: Money, compared: Money) -> String {
    let change = amount - compared;
    if change.is_positive() {
        format!("▲ {change}")
    } else if change.is_negative() {
        format!("▼ {}", -change)
    } else if amount == Money::ZERO {
        "—".to_owned()
    } else {
        change.to_string()
    }
}

/// `change` as a whole percentage of `base` (rounded half away from zero):
/// `"+12%"`, `"−99%"` (a real minus sign), `"0%"` for no change, `"+0%"` for
/// a rise too small to round up. Empty when `base` is zero.
#[must_use]
pub fn percent_change(change: Money, base: Money) -> String {
    let base = i128::from(base.cents()).abs();
    if base == 0 {
        return String::new();
    }
    let size = i128::from(change.cents()).abs();
    let percent = (size * 200 + base) / (base * 2);
    let sign = match change.cents().signum() {
        1 => "+",
        -1 => "−",
        _ => "",
    };
    format!("{sign}{percent}%")
}

/// Explanation of a comparison cell: `"Nov 2026 $2,526.99 → Dec 2026 $26.99
/// (−99%)"`; `"Nov 2026 nothing → Dec 2026 $26.99"` when the compared month
/// is zero (and `"… → Dec 2026 nothing (−100%)"` the other way round);
/// `"Nothing in Nov 2026 or Dec 2026"` when both are.
#[must_use]
pub fn compare_explain(
    compared: Month,
    compared_amount: Money,
    month: Month,
    amount: Money,
) -> String {
    let (from, to) = (short_month(compared), short_month(month));
    let figure = |m: Money| {
        if m == Money::ZERO {
            "nothing".to_owned()
        } else {
            m.to_string()
        }
    };
    match (compared_amount == Money::ZERO, amount == Money::ZERO) {
        (true, true) => format!("Nothing in {from} or {to}"),
        (true, false) => format!("{from} nothing → {to} {amount}"),
        (false, _) => format!(
            "{from} {compared_amount} → {to} {} ({})",
            figure(amount),
            percent_change(amount - compared_amount, compared_amount)
        ),
    }
}

// ---- summary section lines ------------------------------------------------

/// Joins the pieces of a section line: `" · "`.
pub const SECTION_LINE_SEPARATOR: &str = " · ";

/// A section line's first piece: the section `heading` and the month's
/// total, e.g. `"Debit $748.46"`, `"Transfers out $400.00"`.
#[must_use]
pub fn section_total(heading: &str, amount: Money) -> String {
    format!("{heading} {amount}")
}

/// A section line's change against the compared month, whose column
/// heading is `vs` (`"vs Nov"`, [`Compare::heading`](crate::details::Compare::heading)):
/// `"▼ $5,250.95 vs Nov"`, `"▲ $200.00 vs Dec 2025"`, `"no change vs Nov"`
/// when both months moved the same non-zero amount. `None` when both are
/// zero.
#[must_use]
pub fn section_change(vs: &str, amount: Money, compared: Money) -> Option<String> {
    if amount == compared {
        return (amount != Money::ZERO).then(|| format!("no change {vs}"));
    }
    Some(format!("{} {vs}", change_text(amount, compared)))
}

/// A section line's budget piece: `"$2,324.83 left of $2,351.82"`, or
/// `"$45.00 over $2,351.82"` when more was spent than budgeted.
#[must_use]
pub fn section_budget(budget: Money, spent: Money) -> String {
    let left = budget - spent;
    if left.is_negative() {
        format!("{} over {budget}", -left)
    } else {
        format!("{left} left of {budget}")
    }
}

// ---- summary folding ------------------------------------------------------

/// Tooltip / accessible label of a Summary section heading's ▾/▸ toggle:
/// `"Fold this section"` when it is open, `"Unfold this section"` when
/// folded.
#[must_use]
pub const fn fold_toggle(folded: bool) -> &'static str {
    if folded {
        "Unfold this section"
    } else {
        "Fold this section"
    }
}

/// The ▾ mark of an open section heading.
pub const UNFOLDED_MARK: &str = "▾";

/// The ▸ mark of a folded section heading.
pub const FOLDED_MARK: &str = "▸";

/// Label before the Summary jump bar (Balances · Chart · Budgets · Month ·
/// Year, from [`SummarySection::label`]).
pub const JUMP_TO: &str = "Jump to";

/// Terminal Summary key hint for folding: `"f fold · u unfold all"`.
pub const FOLD_KEYS: &str = "f fold · u unfold all";

/// Terminal Summary page when every part (Balances, Month and Year) is
/// folded.
pub const ALL_PARTS_FOLDED: &str =
    "Every part of this page is folded. Press u to unfold them all (f folds the part in focus).";

/// Settings item listing the Summary sections to fold or unfold.
pub const FOLDED_SECTIONS_LABEL: &str = "Folded Summary sections";

/// Hint under the Settings item (terminal).
pub const FOLDED_SECTIONS_HINT: &str = "Space folds or unfolds the selected section";

/// Summary of the folded sections, in page order: `"None"`, `"Chart"`,
/// `"Chart and Year"`, `"Balances, Chart and Year"`.
#[must_use]
pub fn folded_sections(folded: &[SummarySection]) -> String {
    let labels: Vec<&str> = SummarySection::ALL
        .into_iter()
        .filter(|s| folded.contains(s))
        .map(SummarySection::label)
        .collect();
    match labels.split_last() {
        None => "None".to_owned(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

// ---- first-run checklist --------------------------------------------------

/// Title of the Summary page's first-run checklist.
pub const CHECKLIST_TITLE: &str = "Getting started";

/// Button (terminal: key hint) that hides the checklist for good.
pub const HIDE_CHECKLIST: &str = "Hide this";

/// Step 1's title.
pub const CHECKLIST_ACCOUNT_TITLE: &str = "Add an account you track";

/// Step 1's help.
pub const CHECKLIST_ACCOUNT_HELP: &str = "An account such as \"Checking\" is made the first time \
     a transaction on the Entry page names it (the starting balance below does that). Keep the \
     accounts whose balance you follow tracked on the Accounts page; payees and \
     \"Opening Balance\" can be untracked.";

/// Step 2's title.
pub const CHECKLIST_START_TITLE: &str = "Set its starting balance";

/// Step 2's help.
pub const CHECKLIST_START_HELP: &str = "On the Entry page, enter the balance as one transaction \
     from an untracked account such as \"Opening Balance\" to your account, in the category \
     Start.";

/// Step 3's title.
pub const CHECKLIST_TRANSACTIONS_TITLE: &str = "Enter or import transactions";

/// Step 3's help.
pub const CHECKLIST_TRANSACTIONS_HELP: &str =
    "Type them on the Entry page, or import a CSV file from your bank on the Import page.";

/// The checklist's progress: `"1 of 3 done"`.
#[must_use]
pub fn checklist_progress(done: usize, total: usize) -> String {
    format!("{done} of {total} done")
}

// ---- page links -----------------------------------------------------------

/// A button to a page (checklist steps, empty states): `"Go to Accounts"`.
#[must_use]
pub fn go_to_page(page: StartPage) -> String {
    format!("Go to {}", page.label())
}

/// A page link in the terminal, with the key that opens it: `"Go to
/// Accounts (F6)"`.
#[must_use]
pub fn go_to_page_key(page: StartPage, key: &str) -> String {
    format!("Go to {} ({key})", page.label())
}

// ---- empty states (crate::empty) ------------------------------------------

/// No transactions at all (Transactions, Balances by Day, Summary tables).
pub const NO_TRANSACTIONS_YET: &str =
    "No transactions yet. Type them on the Entry page or import a CSV file.";

/// The Transactions page's filter hides every transaction.
pub const NO_TRANSACTIONS_MATCH: &str = "No transactions match the filter";

/// No accounts at all.
pub const NO_ACCOUNTS_YET: &str =
    "No accounts yet. An account is made the first time a transaction names it.";

/// The Accounts page's filter hides every account.
pub const NO_ACCOUNTS_MATCH: &str = "No accounts match the filter";

/// Accounts exist but none is tracked (balance tables, chart).
pub const NO_TRACKED_ACCOUNTS: &str = "No tracked accounts. Mark the accounts whose balance \
     you follow as tracked on the Accounts page.";

/// Only the built-in categories exist (note under the Categories list).
pub const NO_CATEGORIES_YET: &str = "No categories of your own yet. Add one here, or type a \
     new name in Category when entering a transaction on the Entry page.";

/// The Categories page's filter hides every category.
pub const NO_CATEGORIES_MATCH: &str = "No categories match the filter";

/// The Repeats page with no repeats.
pub const NO_REPEATS_YET: &str =
    "No repeats yet. On the Entry page, set Repeat when saving a transaction.";

/// The Summary page's Budgets panel when the user has no budgets at all.
pub const NO_BUDGETS_YET: &str =
    "No budgets yet. Set a monthly limit on the Categories page with Budget\u{2026}";

/// The Summary page's per-category (or per-account) tables with
/// transactions but nothing to list.
pub const NOTHING_TO_DETAIL: &str = "No income or spending to show";

/// The Entry page's list for the form's date when empty.
pub const NOTHING_ON_DATE: &str = "No transactions on this date";

/// The Entry page's Upcoming list when empty.
pub const NOTHING_UPCOMING: &str = "No upcoming transactions";

/// Summary chart with nothing plotted, terminal.
pub const NOT_CHARTED_KEYS: &str = "No accounts charted. Highlight one and press Space.";

/// Summary chart with nothing plotted, desktop.
pub const NOT_CHARTED_TICK: &str = "No accounts charted. Tick accounts in the table to plot them.";

/// Summary chart with nothing plotted, web.
pub const NOT_CHARTED_SWATCHES: &str =
    "No accounts charted. Use the swatches in the table to add some.";

/// The Import page's preview before a file's rows are loaded.
pub const IMPORT_NOT_LOADED: &str =
    "Choose a CSV file, check its columns, then load its rows to preview them here.";

/// The Import page's preview when nothing follows the header and skipped
/// rows.
pub const IMPORT_NO_ROWS: &str = "No rows after the header and skipped rows.";

// ---- bulk edit ------------------------------------------------------------

/// Checkbox under "Also apply to N other transactions": apply only to
/// matches dated on or after the edited transaction (amount included).
pub const ONLY_THIS_AND_LATER: &str = "Only this and later ones";

/// The "Also apply" option: `Also apply to 4 other transactions with this
/// description`, `… with this description and amount` when the description
/// only matches with the same amount, and `…, amount included` when a
/// changed amount is copied too.
#[must_use]
pub fn also_apply(count: usize, same_amount: bool, amount_included: bool) -> String {
    let what = if same_amount {
        "this description and amount"
    } else {
        "this description"
    };
    let amount = if amount_included {
        ", amount included"
    } else {
        ""
    };
    format!(
        "Also apply to {} with {what}{amount}",
        plural(count, "other transaction")
    )
}

// ---- two-factor sign-in ---------------------------------------------------

/// Heading of the sign-in page's second step and of the Settings section.
pub const TWO_FACTOR_TITLE: &str = "Two-factor sign-in";

/// Label of the code box on the sign-in page's second step (and of the
/// setup's confirmation code).
pub const CODE_LABEL: &str = "Authentication code";

/// Hint under [`CODE_LABEL`] on the sign-in page.
pub const CODE_HINT: &str = "The 6 digits from your authenticator app, or a recovery code";

/// Hint under [`CODE_LABEL`] while setting up.
pub const SETUP_CODE_HINT: &str = "The 6 digits your authenticator app shows for Transactions";

/// Tick box on the sign-in page's second step.
pub const REMEMBER_DEVICE_LABEL: &str = "Remember this device for 30 days";

/// Button that leaves the code step for the password step.
pub const BACK_BUTTON: &str = "Back";

/// Error when the code box is empty.
pub const CODE_MISSING: &str = "Enter the code from your authenticator app";

/// Error when the code is neither 6 digits nor a recovery code.
pub const CODE_INVALID: &str = "Enter the 6 digits from your authenticator app or a recovery code";

/// Error for a wrong (or already used) code on the sign-in page.
pub const WRONG_CODE: &str = "Wrong authentication code";

/// Error when the code step ran out (5 minutes or 5 wrong codes): the app
/// goes back to the password step.
pub const SIGN_IN_AGAIN: &str =
    "That sign-in took too long or had too many wrong codes. Sign in again.";

/// Error when the server has no `TXN_SECRET_KEY`, so it can't check or set up
/// codes.
pub const MISSING_SECRET_KEY: &str = "The server is missing TXN_SECRET_KEY; ask the admin";

/// Error when the setup's code doesn't match the new key.
pub const WRONG_SETUP_CODE: &str =
    "That code doesn't match. Check the key in your authenticator app and try the newest code.";

/// Error when turning two-factor sign-in on without starting the setup.
pub const NO_PENDING_SETUP: &str = "Start the setup again: there is no new key to confirm";

/// Error when asking for new recovery codes while two-factor sign-in is off.
pub const TWO_FACTOR_NOT_ENABLED: &str = "Two-factor sign-in is off";

/// Error when a QR code can't be made (the text is too long).
pub const QR_TOO_LONG: &str = "The QR code can't be drawn; type the key instead";

/// Temporary sign-in error in apps that can't ask for a code yet.
pub const TWO_FACTOR_NOT_SUPPORTED: &str =
    "This account uses two-factor sign-in, which this app can't do yet";

/// Settings status line: `"On · 8 recovery codes left"` or `"Off"`.
#[must_use]
pub fn two_factor_status(enabled: bool, recovery_codes_left: u32) -> String {
    if enabled {
        format!("On · {}", recovery_codes_left_text(recovery_codes_left))
    } else {
        "Off".to_owned()
    }
}

/// `"8 recovery codes left"`, `"1 recovery code left"`, or
/// `"No recovery codes left"`.
#[must_use]
pub fn recovery_codes_left_text(left: u32) -> String {
    match left {
        0 => "No recovery codes left".to_owned(),
        n => format!(
            "{} left",
            plural(usize::try_from(n).unwrap_or(usize::MAX), "recovery code")
        ),
    }
}

/// Status after signing in with a recovery code: `"Signed in as alice with
/// a recovery code. 9 recovery codes left."`, with a nudge to make new ones
/// when few are left.
#[must_use]
pub fn recovery_codes_left(username: &str, left: u32) -> String {
    let text = format!(
        "Signed in as {username} with a recovery code. {}.",
        recovery_codes_left_text(left)
    );
    if left <= 2 {
        format!("{text} Make new ones in Settings → {TWO_FACTOR_TITLE}.")
    } else {
        text
    }
}

/// Settings button that starts the setup.
pub const SET_UP_TWO_FACTOR_BUTTON: &str = "Set up…";
/// Settings button that turns two-factor sign-in off (asks for the password).
pub const TURN_OFF_TWO_FACTOR_BUTTON: &str = "Turn off…";
/// Settings button that replaces the recovery codes (asks for the password).
pub const NEW_RECOVERY_CODES_BUTTON: &str = "New recovery codes…";

/// Button that confirms the code during set-up and turns two-factor on.
pub const TURN_ON_TWO_FACTOR_BUTTON: &str = "Turn on";

/// Prompt of the New recovery codes… dialog (asks for the password).
pub const NEW_RECOVERY_CODES_PROMPT: &str =
    "Enter your password to make 10 new recovery codes. The old ones stop working.";

/// Button that makes the new recovery codes.
pub const MAKE_RECOVERY_CODES_BUTTON: &str = "Make new codes";

/// Status after Copy put the recovery codes on the clipboard.
pub const RECOVERY_CODES_COPIED: &str = "Copied the recovery codes";

/// Status after the recovery codes were saved to a file: `Saved the recovery
/// codes to "codes.txt"`.
#[must_use]
pub fn recovery_codes_saved(file: &str) -> String {
    format!("Saved the recovery codes to \"{file}\"")
}
/// Button that forgets one remembered device.
pub const FORGET_DEVICE_BUTTON: &str = "Forget";
/// Button that forgets every remembered device.
pub const FORGET_ALL_DEVICES_BUTTON: &str = "Forget all";
/// Mark beside the device the app is running on.
pub const THIS_DEVICE: &str = "this device";
/// Heading of the remembered devices list.
pub const REMEMBERED_DEVICES_TITLE: &str = "Remembered devices";
/// Shown instead of an empty remembered devices list.
pub const NO_REMEMBERED_DEVICES: &str = "No remembered devices";
/// Setup step 1: asks for the password before showing a new key.
pub const SETUP_PASSWORD_HINT: &str = "Enter your password to set up two-factor sign-in";
/// Setup step 2: under the QR code.
pub const SCAN_QR_HINT: &str = "Scan this QR code with your authenticator app, or type in the key below, then enter the code it shows";
/// Label of the key typed in by hand.
pub const SECRET_KEY_LABEL: &str = "Key";
/// Heading of the recovery codes shown once.
pub const RECOVERY_CODES_TITLE: &str = "Recovery codes";
/// Under the recovery codes.
pub const RECOVERY_CODES_HINT: &str = "Each code works once instead of a code from your app. Keep them somewhere safe: they won't be shown again.";
/// Button that copies the recovery codes.
pub const COPY_CODES_BUTTON: &str = "Copy";
/// Button that saves the recovery codes to a file.
pub const SAVE_CODES_BUTTON: &str = "Save to file…";
/// Button that closes the recovery codes.
pub const SAVED_CODES_BUTTON: &str = "I've saved them";
/// Suggested file name for saved recovery codes.
pub const RECOVERY_CODES_FILE_NAME: &str = "transactions-recovery-codes.txt";
/// Status after turning two-factor sign-in on.
pub const TWO_FACTOR_ENABLED: &str = "Two-factor sign-in is on";
/// Status after turning it off.
pub const TWO_FACTOR_DISABLED: &str =
    "Two-factor sign-in is off. Remembered devices and recovery codes were removed.";
/// Status after making new recovery codes.
pub const RECOVERY_CODES_REPLACED: &str = "New recovery codes made; the old ones no longer work";
/// Status after forgetting every remembered device.
pub const ALL_DEVICES_FORGOTTEN: &str = "Every remembered device was forgotten";
/// Asks before turning two-factor sign-in off.
pub const CONFIRM_TURN_OFF_TWO_FACTOR: &str =
    "Turn off two-factor sign-in? Your recovery codes and remembered devices are removed too.";

/// Status after forgetting one device: `"Forgot Firefox on Windows"`.
#[must_use]
pub fn device_forgotten(label: &str) -> String {
    format!("Forgot {label}")
}

/// One remembered device's details: `"Firefox on Windows · last used
/// 12/16/2026 · until 1/15/2027"`, with `" (this device)"` after the label
/// for the current one.
#[must_use]
pub fn device_line(label: &str, last_used: NaiveDate, expires: NaiveDate, current: bool) -> String {
    let this = if current {
        format!(" ({THIS_DEVICE})")
    } else {
        String::new()
    };
    format!(
        "{label}{this} · last used {} · until {}",
        format_date(last_used),
        format_date(expires)
    )
}

/// What "Save to file…" writes: a heading, the codes one per line and the
/// hint.
#[must_use]
pub fn recovery_codes_file(username: &str, codes: &[String]) -> String {
    let mut text = format!("Transactions recovery codes for {username}\n\n");
    for code in codes {
        text.push_str(code);
        text.push('\n');
    }
    text.push('\n');
    text.push_str(RECOVERY_CODES_HINT);
    text.push('\n');
    text
}

// ---- end two-factor sign-in -------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, category, date, repeat, transaction};
    use crate::schedule::Interval;

    mod reconcile {
        use super::*;
        use crate::model::{AccountId, ReconciliationId};

        #[test]
        fn footer_lists_statement_cleared_and_difference() {
            assert_eq!(
                reconcile_footer(
                    Money::from_cents(123_456),
                    Money::from_cents(120_000),
                    Money::from_cents(3_456)
                ),
                "Statement $1,234.56 · Cleared $1,200.00 · Difference $34.56"
            );
        }

        #[test]
        fn reconciled_names_account_date_and_count() {
            assert_eq!(
                reconciled("Checking", date(2026, 11, 30), 23),
                "Reconciled Checking to 11/30/2026: 23 transactions cleared"
            );
        }

        #[test]
        fn reconciled_uses_the_singular_for_one() {
            assert_eq!(
                reconciled("Checking", date(2026, 11, 30), 1),
                "Reconciled Checking to 11/30/2026: 1 transaction cleared"
            );
        }

        #[test]
        fn last_reconciled_gives_date_and_balance() {
            let last = Reconciliation {
                id: ReconciliationId(1),
                account: AccountId(1),
                statement_date: date(2026, 10, 31),
                balance: Money::from_cents(123_456),
            };
            assert_eq!(
                last_reconciled(&last),
                "Last reconciled 10/31/2026 at $1,234.56"
            );
        }

        #[test]
        fn cleared_on_names_the_account() {
            assert_eq!(cleared_on("Checking"), "Cleared on Checking");
        }

        #[test]
        fn mismatch_gives_the_difference() {
            assert_eq!(
                reconcile_mismatch(Money::from_cents(-50_000), Money::from_cents(-45_000)),
                "The cleared balance -$450.00 doesn't match the statement balance -$500.00 \
                 (difference -$50.00)"
            );
        }

        #[test]
        fn nothing_to_reconcile_names_the_date() {
            assert_eq!(
                nothing_to_reconcile(date(2026, 11, 30)),
                "No uncleared transactions on or before 11/30/2026"
            );
        }

        #[test]
        fn not_on_account_names_the_transaction() {
            assert_eq!(
                not_on_account(TransactionId(12)),
                "Transaction 12 isn't on this account"
            );
        }

        #[test]
        fn no_such_account_quotes_the_trimmed_name() {
            assert_eq!(
                no_such_account(" Chequing "),
                "No account called \"Chequing\""
            );
        }
    }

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
    fn too_many_sign_ins_counts_seconds_under_a_minute() {
        assert_eq!(
            too_many_sign_ins(30),
            "Too many sign-in attempts. Try again in 30 seconds."
        );
    }

    #[test]
    fn too_many_sign_ins_uses_the_singular_for_one_minute() {
        assert_eq!(
            too_many_sign_ins(60),
            "Too many sign-in attempts. Try again in 1 minute."
        );
    }

    #[test]
    fn too_many_sign_ins_rounds_minutes_up() {
        assert_eq!(
            too_many_sign_ins(61),
            "Too many sign-in attempts. Try again in 2 minutes."
        );
    }

    #[test]
    fn sync_check_failed_gives_the_reason() {
        assert_eq!(
            sync_check_failed("connection refused"),
            "Could not check for changes: connection refused"
        );
    }

    #[test]
    fn settings_load_failed_gives_the_reason() {
        assert_eq!(
            settings_load_failed("timed out"),
            "Could not load settings: timed out"
        );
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
        assert_eq!(plural(3, "repeat"), "3 repeats");
    }

    #[test]
    fn plural_zero() {
        assert_eq!(plural(0, "repeat"), "0 repeats");
    }

    #[test]
    fn plural_groups_thousands() {
        assert_eq!(plural(1_234_567, "row"), "1,234,567 rows");
    }

    #[test]
    fn plural_leaves_hundreds_alone() {
        assert_eq!(plural(999, "row"), "999 rows");
    }

    mod backup {
        use super::*;
        use crate::backup::BackupCounts;
        use crate::model::fixtures::account;

        fn counts() -> BackupCounts {
            BackupCounts {
                transactions: 1_234,
                repeats: 3,
                accounts: 12,
                categories: 20,
                reconciliations: 4,
                budgets: 0,
            }
        }

        #[test]
        fn backed_up_lists_counts_and_file() {
            assert_eq!(
                backed_up(&counts(), "txn-backup-2026-12-14.json"),
                "Backed up 1,234 transactions, 3 repeats, 12 accounts and 20 categories to \
                 \"txn-backup-2026-12-14.json\""
            );
        }

        #[test]
        fn backed_up_uses_singulars() {
            let one = BackupCounts {
                transactions: 1,
                repeats: 1,
                accounts: 1,
                categories: 1,
                reconciliations: 1,
                budgets: 0,
            };
            assert_eq!(
                backed_up(&one, "b.json"),
                "Backed up 1 transaction, 1 repeat, 1 account and 1 category to \"b.json\""
            );
        }

        #[test]
        fn confirm_restore_compares_backup_with_current_data() {
            let current = BackupCounts {
                transactions: 5,
                repeats: 0,
                accounts: 2,
                categories: 3,
                reconciliations: 0,
                budgets: 0,
            };
            assert_eq!(
                confirm_restore(date(2026, 12, 14), &counts(), &current),
                "Replace all your data with the backup from 12/14/2026? It has 1,234 \
                 transactions, 3 repeats, 12 accounts and 20 categories. Everything you have \
                 now (5 transactions, 0 repeats, 2 accounts and 3 categories) will be deleted, \
                 and your settings replaced."
            );
        }

        #[test]
        fn restored_names_date_and_counts() {
            assert_eq!(
                restored(date(2026, 12, 14), &counts()),
                "Restored the backup from 12/14/2026: 1,234 transactions, 3 repeats, \
                 12 accounts and 20 categories"
            );
        }

        #[test]
        fn confirm_delete_all_data_counts_what_goes_and_asks_for_the_password() {
            let checking = account(1, "Checking");
            let shop = account(2, "Shop");
            let data = Snapshot {
                categories: vec![
                    category(1, OTHER_CATEGORY),
                    category(2, START_CATEGORY),
                    category(3, "Food"),
                ],
                accounts: vec![checking.clone(), shop.clone()],
                transactions: vec![
                    transaction(1, date(2026, 1, 1), "a", 100, &checking, &shop),
                    transaction(2, date(2026, 1, 2), "b", 100, &checking, &shop),
                ],
                repeats: vec![repeat(1, "Rent", 100, date(2026, 1, 1))],
                reconciliations: Vec::new(),
                budgets: Vec::new(),
                data_version: 0,
            };
            assert_eq!(
                confirm_delete_all_data(&data),
                "Permanently delete all data? This removes 2 transactions, 1 repeat, \
                 2 accounts and 1 category, and cannot be undone. The built-in \"Other\" and \
                 \"Start\" categories are kept. Enter your password to confirm."
            );
        }

        #[test]
        fn not_a_backup_names_the_app() {
            assert_eq!(NOT_A_BACKUP, "This file isn't a backup made by this app");
        }

        #[test]
        fn newer_backup_asks_to_update() {
            assert_eq!(
                backup_too_new(2),
                "This backup was made by a newer version of the app (backup version 2). \
                 Update the app to restore it."
            );
        }

        #[test]
        fn unreadable_backup_includes_the_detail() {
            assert_eq!(
                backup_unreadable("expected `,` at line 3 column 5"),
                "Could not read the backup: expected `,` at line 3 column 5"
            );
        }

        #[test]
        fn missing_reference_names_row_and_name() {
            assert_eq!(
                backup_missing_name("Transaction", 12, "account", "Chekcing"),
                "Transaction 12 refers to account \"Chekcing\", which isn't in the backup"
            );
        }

        #[test]
        fn missing_repeat_names_row_and_id() {
            assert_eq!(
                backup_missing_repeat(12, 7),
                "Transaction 12 refers to repeat 7, which isn't in the backup"
            );
        }

        #[test]
        fn duplicate_name_names_kind_and_name() {
            assert_eq!(
                backup_duplicate_name("account", "Checking"),
                "The backup lists the account \"Checking\" more than once"
            );
        }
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
            transactions: 2,
            repeats: 0,
        };
        assert_eq!(
            confirm_delete_category(&category(2, "Gas"), usage),
            "Delete category \"Gas\"? 2 transactions will move to \"Other\"."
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
            accounts: 3,
            categories: 2,
        };
        assert_eq!(
            data_reset(&reset),
            "Deleted all data: 12 transactions, 3 accounts and 2 categories"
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
            "Deleted all data: 0 transactions, 0 accounts and 1 category"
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
                repeats: 2,
            };
            assert_eq!(
                confirm_delete_category(&category(2, "Rent"), usage),
                "Delete category \"Rent\"? 3 transactions and 2 repeats will move to \"Other\"."
            );
        }
    }

    mod undo {
        use super::*;
        use crate::undo::{UndoId, UndoKind};
        use chrono::{TimeZone, Utc};

        /// 3:42 PM on 12/14/2026 in UTC-5.
        fn now() -> DateTime<FixedOffset> {
            FixedOffset::west_opt(5 * 3600)
                .unwrap()
                .with_ymd_and_hms(2026, 12, 14, 18, 0, 0)
                .unwrap()
        }

        fn point(changes_since: u64) -> UndoPoint {
            UndoPoint {
                id: UndoId(1),
                kind: UndoKind::MergeAccounts,
                label: undo_label_merge("Ally 2", "Ally"),
                // 3:42 PM in UTC-5.
                created_at: Utc.with_ymd_and_hms(2026, 12, 14, 20, 42, 0).unwrap(),
                changes_since,
            }
        }

        #[test]
        fn time_today_is_only_the_time() {
            assert_eq!(undo_time(&point(0), now()), "3:42 PM");
        }

        #[test]
        fn time_on_another_day_has_the_date() {
            let mut point = point(0);
            point.created_at = Utc.with_ymd_and_hms(2026, 12, 12, 14, 5, 0).unwrap();
            assert_eq!(undo_time(&point, now()), "12/12/2026 9:05 AM");
        }

        #[test]
        fn confirm_without_later_changes() {
            assert_eq!(
                confirm_undo(&point(0), now()),
                "Undo \"Merged \"Ally 2\" into \"Ally\"\" from 3:42 PM? Your data goes back to \
                 how it was before it."
            );
        }

        #[test]
        fn confirm_counts_later_changes() {
            assert_eq!(
                confirm_undo(&point(3), now()),
                "Undo \"Merged \"Ally 2\" into \"Ally\"\" from 3:42 PM? Your data goes back to \
                 how it was before it. 3 changes made since will also be undone."
            );
        }

        #[test]
        fn confirm_one_later_change_is_singular() {
            assert!(
                confirm_undo(&point(1), now())
                    .ends_with(" 1 change made since will also be undone.")
            );
        }

        #[test]
        fn changes_since_row_text() {
            assert_eq!(changes_since(&point(0)), None);
            assert_eq!(changes_since(&point(2)).as_deref(), Some("2 changes since"));
        }

        #[test]
        fn undone_names_the_label() {
            assert_eq!(
                undone(&point(0)),
                "Undid \"Merged \"Ally 2\" into \"Ally\"\""
            );
        }

        #[test]
        fn hint_is_appended() {
            assert_eq!(
                with_undo_hint("Merged \"Ally 2\" into \"Ally\""),
                "Merged \"Ally 2\" into \"Ally\" (Settings → Undo to reverse)"
            );
        }

        #[test]
        fn labels() {
            assert_eq!(
                undo_label_rename_accounts(3, "Amazon"),
                "Renamed 3 accounts to \"Amazon\""
            );
            assert_eq!(
                undo_label_rename_descriptions(14, "Spotify"),
                "Renamed 14 descriptions to \"Spotify\""
            );
            assert_eq!(
                undo_label_edit_matching(12, "RENT"),
                "Changed 12 transactions like \"RENT\""
            );
            assert_eq!(undo_label_bulk_edit(2), "Changed 2 transactions");
            assert_eq!(
                undo_label_delete_category("Gas"),
                "Deleted category \"Gas\""
            );
            assert_eq!(undo_label_edit_repeat("Rent"), "Edited repeat \"Rent\"");
            assert_eq!(undo_label_delete_repeat("Rent"), "Deleted repeat \"Rent\"");
        }

        #[test]
        fn import_label_uses_the_file_name_of_a_path() {
            assert_eq!(
                undo_label_import(120, Some("C:\\Users\\me\\bank.csv")),
                "Imported 120 transactions from \"bank.csv\""
            );
        }

        #[test]
        fn import_label_without_a_file_name() {
            assert_eq!(undo_label_import(1, None), "Imported 1 transaction");
            assert_eq!(undo_label_import(2, Some(" ")), "Imported 2 transactions");
        }
    }

    mod also_apply {
        use super::*;

        #[test]
        fn mentions_an_included_amount() {
            assert_eq!(
                also_apply(4, false, true),
                "Also apply to 4 other transactions with this description, amount included"
            );
        }

        #[test]
        fn same_amount_wording() {
            assert_eq!(
                also_apply(1, true, false),
                "Also apply to 1 other transaction with this description and amount"
            );
        }
    }

    mod comparisons {
        use super::*;

        fn m(c: i64) -> Money {
            Money::from_cents(c)
        }

        fn month(y: i32, n: u32) -> Month {
            Month::new(y, n).unwrap()
        }

        #[test]
        fn change_up_has_an_up_arrow() {
            assert_eq!(change_text(m(20_000), m(8_000)), "▲ $120.00");
        }

        #[test]
        fn change_down_has_a_down_arrow_and_no_sign() {
            assert_eq!(change_text(m(5_500), m(10_000)), "▼ $45.00");
        }

        #[test]
        fn change_groups_thousands() {
            assert_eq!(change_text(m(150_000), m(0)), "▲ $1,500.00");
        }

        #[test]
        fn change_is_zero_when_equal_and_not_zero() {
            assert_eq!(change_text(m(500), m(500)), "$0.00");
        }

        #[test]
        fn change_is_a_dash_when_both_are_zero() {
            assert_eq!(change_text(m(0), m(0)), "—");
        }

        #[test]
        fn change_to_zero_is_down() {
            assert_eq!(change_text(m(0), m(4_500)), "▼ $45.00");
        }

        #[test]
        fn percent_of_a_rise() {
            assert_eq!(percent_change(m(1_200), m(10_000)), "+12%");
        }

        #[test]
        fn percent_of_a_fall_uses_a_minus_sign() {
            assert_eq!(percent_change(m(-250_000), m(252_699)), "−99%");
        }

        #[test]
        fn percent_rounds_half_up() {
            assert_eq!(percent_change(m(125), m(1_000)), "+13%");
        }

        #[test]
        fn percent_rounds_down_below_half() {
            assert_eq!(percent_change(m(-124), m(1_000)), "−12%");
        }

        #[test]
        fn percent_of_no_change_is_zero() {
            assert_eq!(percent_change(m(0), m(1_000)), "0%");
        }

        #[test]
        fn percent_of_a_tiny_change_keeps_its_sign() {
            assert_eq!(percent_change(m(1), m(1_000_000)), "+0%");
        }

        #[test]
        fn percent_can_pass_a_hundred() {
            assert_eq!(percent_change(m(30_000), m(10_000)), "+300%");
        }

        #[test]
        fn percent_without_a_base_is_empty() {
            assert_eq!(percent_change(m(100), m(0)), "");
        }

        #[test]
        fn explain_both_months() {
            assert_eq!(
                compare_explain(month(2026, 11), m(252_699), month(2026, 12), m(2_699)),
                "Nov 2026 $2,526.99 → Dec 2026 $26.99 (−99%)"
            );
        }

        #[test]
        fn explain_a_rise() {
            assert_eq!(
                compare_explain(month(2025, 12), m(10_000), month(2026, 12), m(11_200)),
                "Dec 2025 $100.00 → Dec 2026 $112.00 (+12%)"
            );
        }

        #[test]
        fn explain_when_the_compared_month_is_zero() {
            assert_eq!(
                compare_explain(month(2026, 11), m(0), month(2026, 12), m(2_699)),
                "Nov 2026 nothing → Dec 2026 $26.99"
            );
        }

        #[test]
        fn explain_when_the_month_is_zero() {
            assert_eq!(
                compare_explain(month(2026, 11), m(5_000), month(2026, 12), m(0)),
                "Nov 2026 $50.00 → Dec 2026 nothing (−100%)"
            );
        }

        #[test]
        fn explain_when_both_are_zero() {
            assert_eq!(
                compare_explain(month(2026, 11), m(0), month(2026, 12), m(0)),
                "Nothing in Nov 2026 or Dec 2026"
            );
        }

        #[test]
        fn explain_january_against_december() {
            assert_eq!(
                compare_explain(month(2025, 12), m(1_000), month(2026, 1), m(1_000)),
                "Dec 2025 $10.00 → Jan 2026 $10.00 (0%)"
            );
        }
    }

    mod budget_explanations {
        use super::*;

        fn m(c: i64) -> Money {
            Money::from_cents(c)
        }

        fn month(y: i32, n: u32) -> Month {
            Month::new(y, n).unwrap()
        }

        /// Budgeted months from their numbers (1 = January).
        fn mask(numbers: &[usize]) -> [bool; 12] {
            std::array::from_fn(|i| numbers.contains(&(i + 1)))
        }

        #[test]
        fn left_within_budget_is_ticked() {
            assert_eq!(budget_left(m(30_483)), "✓ $304.83");
        }

        #[test]
        fn left_of_exactly_zero_is_ticked() {
            assert_eq!(budget_left(m(0)), "✓ $0.00");
        }

        #[test]
        fn left_over_budget_is_crossed() {
            assert_eq!(budget_left(m(-4_500)), "✗ -$45.00");
        }

        #[test]
        fn month_left() {
            assert_eq!(
                budget_month_explain(month(2026, 12), m(33_182), m(2_699)),
                "Budget $331.82 for Dec 2026 · spent $26.99 · $304.83 left"
            );
        }

        #[test]
        fn month_over() {
            assert_eq!(
                budget_month_explain(month(2026, 12), m(10_000), m(14_500)),
                "Budget $100.00 for Dec 2026 · spent $145.00 · $45.00 over"
            );
        }

        #[test]
        fn month_list_single() {
            assert_eq!(month_list(2026, &mask(&[5])), "May 2026");
        }

        #[test]
        fn month_list_two_singles() {
            assert_eq!(month_list(2026, &mask(&[1, 3])), "Jan and Mar 2026");
        }

        #[test]
        fn month_list_collapses_runs() {
            assert_eq!(
                month_list(2026, &mask(&[1, 2, 3, 5, 7, 8, 9, 10, 11, 12])),
                "Jan–Mar, May and Jul–Dec 2026"
            );
        }

        #[test]
        fn month_list_single_then_run() {
            assert_eq!(
                month_list(2026, &mask(&[1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12])),
                "Jan and Mar–Dec 2026"
            );
        }

        #[test]
        fn month_list_run_of_two() {
            assert_eq!(month_list(2026, &mask(&[11, 12])), "Nov–Dec 2026");
        }

        #[test]
        fn month_list_whole_year() {
            assert_eq!(month_list(2026, &[true; 12]), "Jan–Dec 2026");
        }

        #[test]
        fn month_list_empty() {
            assert_eq!(month_list(2026, &[false; 12]), "");
        }

        #[test]
        fn year_to_date_with_gaps() {
            let budgeted = mask(&[1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
            assert_eq!(
                budget_ytd_explain(month(2026, 12), &budgeted, m(352_182), m(2_700)),
                "Budgets of Jan and Mar–Dec 2026 (the months with one): $3,521.82 · \
                 spent in those months $27.00 · $3,494.82 left"
            );
        }

        #[test]
        fn year_to_date_every_month() {
            assert_eq!(
                budget_ytd_explain(month(2026, 3), &[true; 12], m(30_000), m(40_000)),
                "Budgets of Jan–Mar 2026: $300.00 · spent $400.00 · $100.00 over"
            );
        }

        #[test]
        fn year_to_date_in_january() {
            assert_eq!(
                budget_ytd_explain(month(2026, 1), &[true; 12], m(10_000), m(2_500)),
                "Budget of Jan 2026: $100.00 · spent $25.00 · $75.00 left"
            );
        }

        #[test]
        fn year_to_date_with_one_budgeted_month_of_several() {
            assert_eq!(
                budget_ytd_explain(month(2026, 4), &mask(&[3]), m(10_000), m(2_500)),
                "Budget of Mar 2026 (the only month with one): $100.00 · \
                 spent in that month $25.00 · $75.00 left"
            );
        }

        #[test]
        fn year_to_date_ignores_months_after_the_selected_one() {
            assert_eq!(
                budget_ytd_explain(month(2026, 2), &mask(&[1, 2, 5]), m(20_000), m(0)),
                "Budgets of Jan–Feb 2026: $200.00 · spent $0.00 · $200.00 left"
            );
        }

        #[test]
        fn year_to_date_with_zero_budget_is_within() {
            assert_eq!(
                budget_ytd_explain(month(2026, 1), &mask(&[1]), m(0), m(0)),
                "Budget of Jan 2026: $0.00 · spent $0.00 · $0.00 left"
            );
        }
    }

    mod budgets {
        use super::*;
        use crate::backup::BackupCounts;
        use crate::model::fixtures::budget;

        fn change(cents: Option<i64>) -> BudgetChange {
            BudgetChange {
                from_month: date(2026, 6, 1),
                amount: cents.map(Money::from_cents),
            }
        }

        #[test]
        fn saved_with_an_amount() {
            assert_eq!(
                budget_saved("Groceries", &change(Some(60_000))),
                "Budget for \"Groceries\" set to $600.00 from June 2026"
            );
        }

        #[test]
        fn saved_with_zero() {
            assert_eq!(
                budget_saved("Groceries", &change(Some(0))),
                "No budget for \"Groceries\" from June 2026"
            );
        }

        #[test]
        fn removed() {
            assert_eq!(
                budget_saved("Groceries", &change(None)),
                "Budget for \"Groceries\" removed from June 2026"
            );
        }

        #[test]
        fn entry_with_an_amount() {
            let entry = budget(1, &category(3, "Food"), date(2026, 1, 1), 50_000);
            assert_eq!(budget_entry(&entry), "$500.00 from Jan 2026");
        }

        #[test]
        fn entry_of_zero() {
            let entry = budget(1, &category(3, "Food"), date(2026, 6, 1), 0);
            assert_eq!(budget_entry(&entry), "No budget from Jun 2026");
        }

        #[test]
        fn title_quotes_the_category() {
            assert_eq!(budget_title("Food"), "Budget for \"Food\"");
        }

        #[test]
        fn total_left() {
            assert_eq!(
                budget_total(Money::from_cents(123_456), Money::from_cents(200_000)),
                "Spent $1,234.56 of $2,000.00 · $765.44 left"
            );
        }

        #[test]
        fn total_over() {
            assert_eq!(
                budget_total(Money::from_cents(212_000), Money::from_cents(200_000)),
                "Spent $2,120.00 of $2,000.00 · $120.00 over"
            );
        }

        #[test]
        fn backup_counts_list_budgets_when_there_are_some() {
            let counts = BackupCounts {
                transactions: 2,
                repeats: 1,
                accounts: 3,
                categories: 4,
                reconciliations: 0,
                budgets: 6,
            };
            assert_eq!(
                backed_up(&counts, "b.json"),
                "Backed up 2 transactions, 1 repeat, 3 accounts, 4 categories and 6 budgets \
                 to \"b.json\""
            );
        }

        #[test]
        fn delete_all_data_lists_budgets_when_there_are_some() {
            let food = category(3, "Food");
            let data = Snapshot {
                categories: vec![food.clone()],
                budgets: vec![budget(1, &food, date(2026, 1, 1), 100)],
                ..Snapshot::default()
            };
            assert_eq!(
                confirm_delete_all_data(&data),
                "Permanently delete all data? This removes 0 transactions, 0 repeats, \
                 0 accounts, 1 category and 1 budget, and cannot be undone. The built-in \
                 \"Other\" and \"Start\" categories are kept. Enter your password to confirm."
            );
        }
    }

    mod summary_readability {
        use super::*;

        #[test]
        fn section_budget_exactly_spent_is_zero_left() {
            assert_eq!(
                section_budget(Money::from_cents(5_000), Money::from_cents(5_000)),
                "$0.00 left of $50.00"
            );
        }

        #[test]
        fn section_change_falls() {
            assert_eq!(
                section_change("vs Nov", Money::from_cents(100), Money::from_cents(600)),
                Some("▼ $5.00 vs Nov".to_owned())
            );
        }

        #[test]
        fn fold_toggle_names_what_a_click_does() {
            assert_eq!(
                (fold_toggle(false), fold_toggle(true)),
                ("Fold this section", "Unfold this section")
            );
        }

        #[test]
        fn folded_sections_lists_in_page_order() {
            assert_eq!(
                folded_sections(&[
                    SummarySection::Year,
                    SummarySection::Balances,
                    SummarySection::Chart
                ]),
                "Balances, Chart and Year"
            );
        }

        #[test]
        fn folded_sections_two_and_none() {
            assert_eq!(
                (
                    folded_sections(&[SummarySection::Month, SummarySection::Chart]),
                    folded_sections(&[])
                ),
                ("Chart and Month".to_owned(), "None".to_owned())
            );
        }

        #[test]
        fn all_parts_folded_names_the_keys() {
            assert!(ALL_PARTS_FOLDED.contains("Press u") && ALL_PARTS_FOLDED.contains("f folds"));
        }
    }

    mod page_links {
        use super::*;

        #[test]
        fn a_button_names_the_page() {
            assert_eq!(go_to_page(StartPage::Accounts), "Go to Accounts");
        }

        #[test]
        fn a_terminal_link_adds_the_key() {
            assert_eq!(go_to_page_key(StartPage::Import, "F8"), "Go to Import (F8)");
        }
    }

    mod empty_states {
        use super::*;

        #[test]
        fn nothing_yet_texts_name_where_to_go() {
            assert!(
                NO_TRANSACTIONS_YET.contains("Entry page")
                    && NO_TRANSACTIONS_YET.contains("import")
                    && NO_REPEATS_YET.contains("Entry page")
                    && NO_TRACKED_ACCOUNTS.contains("Accounts page")
                    && NO_BUDGETS_YET.contains("Categories page"),
            );
        }

        #[test]
        fn filtered_texts_mention_the_filter() {
            assert!(
                [
                    NO_TRANSACTIONS_MATCH,
                    NO_ACCOUNTS_MATCH,
                    NO_CATEGORIES_MATCH
                ]
                .iter()
                .all(|text| text.ends_with("match the filter"))
            );
        }
    }
}
