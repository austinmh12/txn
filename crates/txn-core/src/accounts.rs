//! Accounts page actions: Track/Untrack All and merging an account into
//! another when it is renamed to an existing name.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::bulk::{DescriptionRename, RenameError};
use crate::messages::plural;
use crate::model::{Account, AccountId, Bill, Repeat, Transaction, names_match};

/// What the Track All / Untrack All button does for the listed accounts:
/// track every untracked one, or untrack them all once all are tracked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackAll {
    /// Accounts to change.
    pub ids: Vec<AccountId>,
    /// The tracked flag they get.
    pub tracked: bool,
}

impl TrackAll {
    /// The button's action for `accounts`; `None` when the list is empty.
    #[must_use]
    pub fn for_accounts(accounts: &[&Account]) -> Option<Self> {
        if accounts.is_empty() {
            return None;
        }
        let untracked: Vec<AccountId> = accounts
            .iter()
            .filter(|a| !a.tracked)
            .map(|a| a.id)
            .collect();
        Some(if untracked.is_empty() {
            Self {
                ids: accounts.iter().map(|a| a.id).collect(),
                tracked: false,
            }
        } else {
            Self {
                ids: untracked,
                tracked: true,
            }
        })
    }

    /// Button text: `"Track all"` or `"Untrack all"`.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        if self.tracked {
            "Track all"
        } else {
            "Untrack all"
        }
    }
}

/// The other account already called `new_name` (ignoring case), which
/// renaming account `id` to `new_name` would merge into.
#[must_use]
pub fn merge_target<'a>(
    accounts: &'a [Account],
    id: AccountId,
    new_name: &str,
) -> Option<&'a Account> {
    accounts
        .iter()
        .find(|a| a.id != id && names_match(&a.name, new_name))
}

/// What merging one account into another changes, for the confirmation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MergePreview {
    /// Transactions that move to the remaining account.
    pub moved: usize,
    /// Transactions between the two accounts, deleted because they would
    /// go from the remaining account to itself.
    pub deleted: usize,
    /// Bills that refer to the merged account.
    pub bills: usize,
    /// Repeats that move to the remaining account.
    pub repeats: usize,
    /// Repeats between the two accounts, deleted with their transactions.
    pub deleted_repeats: usize,
}

/// `"a"`, `"a and b"`, `"a, b and c"`.
fn join_list(parts: &[String]) -> String {
    match parts.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// `"1 transaction"`, `"2 transactions and 1 repeat"`, or empty when both
/// are zero.
fn deleted_between(transactions: usize, repeats: usize) -> String {
    let parts: Vec<String> = [(transactions, "transaction"), (repeats, "repeat")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, noun)| plural(count, noun))
        .collect();
    join_list(&parts)
}

impl MergePreview {
    /// Counts what merging `from` into `into` changes.
    #[must_use]
    pub fn new(
        transactions: &[Transaction],
        bills: &[Bill],
        repeats: &[Repeat],
        from: AccountId,
        into: AccountId,
    ) -> Self {
        let repeat_touches = |r: &&Repeat| r.from.id == from || r.to.id == from;
        let repeat_between = |r: &&Repeat| {
            (r.from.id == from && r.to.id == into) || (r.from.id == into && r.to.id == from)
        };
        let deleted_repeats = repeats.iter().filter(repeat_between).count();
        let touches = |t: &&Transaction| t.from.id == from || t.to.id == from;
        let between = |t: &&Transaction| {
            (t.from.id == from && t.to.id == into) || (t.from.id == into && t.to.id == from)
        };
        let deleted = transactions.iter().filter(between).count();
        Self {
            moved: transactions.iter().filter(touches).count() - deleted,
            deleted,
            bills: bills
                .iter()
                .filter(|b| {
                    b.from.as_ref().is_some_and(|a| a.id == from)
                        || b.to.as_ref().is_some_and(|a| a.id == from)
                })
                .count(),
            repeats: repeats.iter().filter(repeat_touches).count() - deleted_repeats,
            deleted_repeats,
        }
    }
}

/// Result of merging one account into another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountMerge {
    /// The remaining account.
    pub account: Account,
    /// Transactions moved to it.
    pub moved: u64,
    /// Transactions between the two accounts that were deleted.
    pub deleted: u64,
}

/// Confirmation before merging `from` into `into`, e.g. `"Ally" is already
/// an account. Merge "Ally 2" into it? 3 transactions and 1 bill will move
/// to "Ally" and "Ally 2" will be deleted.`
#[must_use]
pub fn confirm_merge(from: &Account, into: &Account, preview: MergePreview) -> String {
    let question = format!(
        "\"{}\" is already an account. Merge \"{}\" into it?",
        into.name, from.name
    );
    let parts: Vec<String> = [
        (preview.moved, "transaction"),
        (preview.bills, "bill"),
        (preview.repeats, "repeat"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, noun)| plural(count, noun))
    .collect();
    let mut text = if parts.is_empty() {
        format!("{question} \"{}\" will be deleted.", from.name)
    } else {
        format!(
            "{question} {} will move to \"{}\" and \"{}\" will be deleted.",
            join_list(&parts),
            into.name,
            from.name
        )
    };
    let between = deleted_between(preview.deleted, preview.deleted_repeats);
    if !between.is_empty() {
        let _ = write!(text, " {between} between them will be deleted.");
    }
    text
}

/// Status after a merge: `Merged "Ally 2" into "Ally"; 3 transactions
/// moved`.
#[must_use]
pub fn merged(old_name: &str, merge: &AccountMerge) -> String {
    let text = format!("Merged \"{old_name}\" into \"{}\"", merge.account.name);
    let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    let mut parts = Vec::new();
    if merge.moved > 0 {
        parts.push(format!(
            "{} moved",
            plural(count(merge.moved), "transaction")
        ));
    }
    if merge.deleted > 0 {
        parts.push(format!(
            "{} deleted",
            plural(count(merge.deleted), "transaction")
        ));
    }
    if parts.is_empty() {
        text
    } else {
        format!("{text}; {}", parts.join(", "))
    }
}

/// Renames every account whose whole name matches a regular expression,
/// ignoring case. Names are unique, so the matches become one account: they
/// merge into the account already called the new name, or else into the
/// first match, which takes the new name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountRename {
    /// Regular expression the whole name must match.
    pub pattern: String,
    /// The new name.
    pub name: String,
}

/// Body of `POST /api/accounts/rename`: the matching accounts and their new
/// name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameAccounts {
    /// The accounts to rename (and merge).
    pub ids: Vec<AccountId>,
    /// Their new name.
    pub name: String,
}

/// Result of [`RenameAccounts`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountsRenamed {
    /// The one remaining account, with its new name.
    pub account: Account,
    /// Accounts merged into it and deleted.
    pub merged: u64,
    /// Transactions moved to it.
    pub moved: u64,
    /// Transactions between the merged accounts that were deleted.
    pub deleted: u64,
}

/// What an [`AccountRename`] would do, shown before running it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRenamePreview {
    /// Names of the matching accounts, in list order.
    pub matches: Vec<String>,
    /// The account that remains: an existing account with the new name, or
    /// the first match.
    pub target: Account,
    /// Accounts merged into the target and deleted.
    pub merged: Vec<Account>,
    /// What the merges move and delete.
    pub merge: MergePreview,
}

impl AccountRenamePreview {
    /// e.g. `Matches 3 accounts: "AMAZON MKTP", "Amazon.com", "AMZN";
    /// they become one account`.
    #[must_use]
    pub fn note(&self) -> String {
        let names: Vec<String> = self
            .matches
            .iter()
            .take(crate::bulk::RENAME_EXAMPLES)
            .map(|n| format!("\"{n}\""))
            .collect();
        let more = if self.matches.len() > crate::bulk::RENAME_EXAMPLES {
            "…"
        } else {
            ""
        };
        let mut note = format!(
            "Matches {}: {}{more}",
            plural(self.matches.len(), "account"),
            names.join(", ")
        );
        if !self.merged.is_empty() {
            let _ = write!(note, "; they become one account");
        }
        note
    }
}

impl AccountRename {
    fn regex_rename(&self) -> DescriptionRename {
        DescriptionRename {
            pattern: self.pattern.clone(),
            description: self.name.clone(),
        }
    }

    /// What renaming would do to `accounts`; `transactions`, `bills` and
    /// `repeats` are counted for the merges.
    ///
    /// # Errors
    ///
    /// [`RenameError::BlankPattern`], [`RenameError::Pattern`] or
    /// [`RenameError::NoAccounts`].
    pub fn preview(
        &self,
        accounts: &[Account],
        transactions: &[Transaction],
        bills: &[Bill],
        repeats: &[Repeat],
    ) -> Result<AccountRenamePreview, RenameError> {
        let names: Vec<&str> = accounts.iter().map(|a| a.name.as_str()).collect();
        let found: Vec<&Account> = self
            .regex_rename()
            .matching_memos(&names)?
            .into_iter()
            .map(|i| &accounts[i])
            .collect();
        let Some(first) = found.first() else {
            return Err(RenameError::NoAccounts);
        };
        let existing = (!self.name.trim().is_empty())
            .then(|| accounts.iter().find(|a| names_match(&a.name, &self.name)))
            .flatten();
        let target = existing.unwrap_or(first);
        let merged: Vec<Account> = found
            .iter()
            .filter(|a| a.id != target.id)
            .map(|a| (*a).clone())
            .collect();
        let group = |id: AccountId| id == target.id || merged.iter().any(|a| a.id == id);
        let from = |id: AccountId| merged.iter().any(|a| a.id == id);
        let deleted = transactions
            .iter()
            .filter(|t| group(t.from.id) && group(t.to.id) && (from(t.from.id) || from(t.to.id)))
            .count();
        let touched = transactions
            .iter()
            .filter(|t| from(t.from.id) || from(t.to.id))
            .count();
        let bills = bills
            .iter()
            .filter(|b| {
                b.from.as_ref().is_some_and(|a| from(a.id))
                    || b.to.as_ref().is_some_and(|a| from(a.id))
            })
            .count();
        let deleted_repeats = repeats
            .iter()
            .filter(|r| group(r.from.id) && group(r.to.id) && (from(r.from.id) || from(r.to.id)))
            .count();
        let touched_repeats = repeats
            .iter()
            .filter(|r| from(r.from.id) || from(r.to.id))
            .count();
        Ok(AccountRenamePreview {
            matches: found.iter().map(|a| a.name.clone()).collect(),
            target: target.clone(),
            merged,
            merge: MergePreview {
                moved: touched - deleted,
                deleted,
                bills,
                repeats: touched_repeats - deleted_repeats,
                deleted_repeats,
            },
        })
    }

    /// The request body renaming the matching accounts in `accounts`.
    ///
    /// # Errors
    ///
    /// As [`AccountRename::preview`], plus [`RenameError::BlankName`] and
    /// [`RenameError::NameUnchanged`] when the only match already has the
    /// new name.
    pub fn plan(&self, accounts: &[Account]) -> Result<RenameAccounts, RenameError> {
        let preview = self.preview(accounts, &[], &[], &[])?;
        let name = self.name.trim();
        if name.is_empty() {
            return Err(RenameError::BlankName);
        }
        if preview.merged.is_empty() && preview.target.name == name {
            return Err(RenameError::NameUnchanged);
        }
        let mut ids: Vec<AccountId> = preview.merged.iter().map(|a| a.id).collect();
        ids.insert(0, preview.target.id);
        Ok(RenameAccounts {
            ids,
            name: name.to_owned(),
        })
    }

    /// Confirmation before renaming, e.g. `Rename 3 accounts matching
    /// "Amazon.*" to "Amazon"? They become one account: 14 transactions and 1
    /// bill move to it and 2 accounts are deleted.`
    #[must_use]
    pub fn confirm(&self, preview: &AccountRenamePreview) -> String {
        let name = self.name.trim();
        if preview.merged.is_empty() {
            return format!("Rename account \"{}\" to \"{name}\"?", preview.target.name);
        }
        let parts: Vec<String> = [
            (preview.merge.moved, "transaction"),
            (preview.merge.bills, "bill"),
            (preview.merge.repeats, "repeat"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, noun)| plural(n, noun))
        .collect();
        let single = parts.len() == 1
            && preview.merge.moved + preview.merge.bills + preview.merge.repeats == 1;
        let moves = match (parts.is_empty(), single) {
            (true, _) => String::new(),
            (false, true) => format!("{} moves to it and ", parts[0]),
            (false, false) => format!("{} move to it and ", join_list(&parts)),
        };
        let deleted = match preview.merged.len() {
            1 => "1 account is deleted.".to_owned(),
            n => format!("{n} accounts are deleted."),
        };
        let into = if preview.matches.contains(&preview.target.name) {
            "They become one account".to_owned()
        } else {
            format!("They merge into the existing \"{}\"", preview.target.name)
        };
        let mut text = format!(
            "Rename {} matching \"{}\" to \"{name}\"? {into}: {moves}{deleted}",
            plural(preview.matches.len(), "account"),
            self.pattern.trim(),
        );
        let between = deleted_between(preview.merge.deleted, preview.merge.deleted_repeats);
        if !between.is_empty() {
            let _ = write!(text, " {between} between them will be deleted.");
        }
        text
    }
}

/// Status after renaming accounts by pattern, e.g. `Renamed 3 accounts to
/// "Amazon"; 14 transactions moved`.
#[must_use]
pub fn accounts_renamed(result: &AccountsRenamed) -> String {
    let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    let mut text = format!(
        "Renamed {} to \"{}\"",
        plural(count(result.merged) + 1, "account"),
        result.account.name
    );
    let mut parts = Vec::new();
    if result.moved > 0 {
        parts.push(format!(
            "{} moved",
            plural(count(result.moved), "transaction")
        ));
    }
    if result.deleted > 0 {
        parts.push(format!(
            "{} deleted",
            plural(count(result.deleted), "transaction")
        ));
    }
    if !parts.is_empty() {
        let _ = write!(text, "; {}", parts.join(", "));
    }
    text
}

/// Status after Track All / Untrack All changed `count` accounts.
#[must_use]
pub fn tracking_changed(count: usize, tracked: bool) -> String {
    let verb = if count == 1 { "is" } else { "are" };
    if tracked {
        format!("{} {verb} now counted in totals", plural(count, "account"))
    } else {
        format!(
            "{} {verb} no longer counted in totals",
            plural(count, "account")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BillId;
    use crate::model::fixtures::{account, category, date, repeat, transaction};
    use crate::money::Money;

    fn untracked(id: i64, name: &str) -> Account {
        Account {
            tracked: false,
            ..account(id, name)
        }
    }

    mod track_all {
        use super::*;

        #[test]
        fn tracks_the_untracked_ones_when_any_are_untracked() {
            let (a, b, c) = (account(1, "A"), untracked(2, "B"), untracked(3, "C"));
            assert_eq!(
                TrackAll::for_accounts(&[&a, &b, &c]),
                Some(TrackAll {
                    ids: vec![AccountId(2), AccountId(3)],
                    tracked: true
                })
            );
        }

        #[test]
        fn untracks_all_when_all_are_tracked() {
            let (a, b) = (account(1, "A"), account(2, "B"));
            assert_eq!(
                TrackAll::for_accounts(&[&a, &b]),
                Some(TrackAll {
                    ids: vec![AccountId(1), AccountId(2)],
                    tracked: false
                })
            );
        }

        #[test]
        fn nothing_for_an_empty_list() {
            assert_eq!(TrackAll::for_accounts(&[]), None);
        }

        #[test]
        fn labels() {
            let a = account(1, "A");
            let b = untracked(2, "B");
            let labels =
                [&[&a][..], &[&b][..]].map(|list| TrackAll::for_accounts(list).map(|t| t.label()));
            assert_eq!(labels, [Some("Untrack all"), Some("Track all")]);
        }

        #[test]
        fn message_for_many() {
            assert_eq!(
                tracking_changed(3, true),
                "3 accounts are now counted in totals"
            );
        }

        #[test]
        fn message_for_one() {
            assert_eq!(
                tracking_changed(1, false),
                "1 account is no longer counted in totals"
            );
        }
    }

    mod rename_by_pattern {
        use super::*;

        fn rename(pattern: &str, name: &str) -> AccountRename {
            AccountRename {
                pattern: pattern.into(),
                name: name.into(),
            }
        }

        fn accounts() -> Vec<Account> {
            vec![
                account(1, "AMAZON MKTP"),
                account(2, "Amazon.com"),
                account(3, "Checking"),
                account(4, "Paid Amazon"),
            ]
        }

        fn transactions() -> Vec<Transaction> {
            let a = accounts();
            let t = |id, from: &Account, to: &Account| {
                transaction(id, date(2026, 11, 1), "x", 100, from, to)
            };
            vec![t(1, &a[2], &a[0]), t(2, &a[2], &a[1]), t(3, &a[0], &a[1])]
        }

        #[test]
        fn whole_name_must_match_and_matches_merge_into_the_first() {
            let preview = rename("amazon.*", "Amazon")
                .preview(&accounts(), &transactions(), &[], &[])
                .unwrap();
            assert_eq!(
                (
                    preview.target.id,
                    preview.merged.iter().map(|a| a.id).collect::<Vec<_>>(),
                    preview.merge
                ),
                (
                    AccountId(1),
                    vec![AccountId(2)],
                    MergePreview {
                        moved: 1,
                        deleted: 1,
                        ..MergePreview::default()
                    }
                )
            );
        }

        #[test]
        fn existing_account_with_the_new_name_is_kept() {
            let preview = rename("amazon.*", "checking")
                .preview(&accounts(), &transactions(), &[], &[])
                .unwrap();
            assert_eq!(
                (
                    preview.target.id,
                    preview.merged.iter().map(|a| a.id).collect::<Vec<_>>()
                ),
                (AccountId(3), vec![AccountId(1), AccountId(2)])
            );
        }

        #[test]
        fn repeats_of_merged_accounts_are_counted() {
            let a = accounts();
            let mut moving = repeat(1, "Rent", 100, date(2026, 1, 1));
            moving.from = a[2].clone();
            moving.to = a[1].clone();
            let mut between = repeat(2, "Save", 100, date(2026, 1, 1));
            between.from = a[0].clone();
            between.to = a[1].clone();
            let preview = rename("amazon.*", "Amazon")
                .preview(&a, &[], &[], &[moving, between])
                .unwrap();
            assert_eq!(
                (preview.merge.repeats, preview.merge.deleted_repeats),
                (1, 1)
            );
        }

        #[test]
        fn plan_lists_the_target_first() {
            assert_eq!(
                rename("amazon.*", " Amazon ").plan(&accounts()),
                Ok(RenameAccounts {
                    ids: vec![AccountId(1), AccountId(2)],
                    name: "Amazon".into()
                })
            );
        }

        #[test]
        fn single_match_is_a_plain_rename() {
            assert_eq!(
                rename("checking", "Main Checking").plan(&accounts()),
                Ok(RenameAccounts {
                    ids: vec![AccountId(3)],
                    name: "Main Checking".into()
                })
            );
        }

        #[test]
        fn unchanged_name_is_refused() {
            assert_eq!(
                rename("checking", "Checking").plan(&accounts()),
                Err(RenameError::NameUnchanged)
            );
        }

        #[test]
        fn no_match_is_refused() {
            assert_eq!(
                rename("netflix", "x").plan(&accounts()),
                Err(RenameError::NoAccounts)
            );
        }

        #[test]
        fn blank_name_is_refused() {
            assert_eq!(
                rename("amazon.*", " ").plan(&accounts()),
                Err(RenameError::BlankName)
            );
        }

        #[test]
        fn note_names_matches_and_says_they_merge() {
            let preview = rename("amazon.*", "Amazon")
                .preview(&accounts(), &[], &[], &[])
                .unwrap();
            assert_eq!(
                preview.note(),
                "Matches 2 accounts: \"AMAZON MKTP\", \"Amazon.com\"; they become one account"
            );
        }

        #[test]
        fn confirmation_for_a_merge() {
            let rename = rename("amazon.*", "Amazon");
            let preview = rename
                .preview(&accounts(), &transactions(), &[], &[])
                .unwrap();
            assert_eq!(
                rename.confirm(&preview),
                "Rename 2 accounts matching \"amazon.*\" to \"Amazon\"? They become one account: \
                 1 transaction moves to it and 1 account is deleted. \
                 1 transaction between them will be deleted."
            );
        }

        #[test]
        fn confirmation_for_a_single_rename() {
            let rename = rename("checking", "Main");
            let preview = rename.preview(&accounts(), &[], &[], &[]).unwrap();
            assert_eq!(
                rename.confirm(&preview),
                "Rename account \"Checking\" to \"Main\"?"
            );
        }

        #[test]
        fn status_counts_renamed_accounts() {
            let result = AccountsRenamed {
                account: account(1, "Amazon"),
                merged: 2,
                moved: 5,
                deleted: 0,
            };
            assert_eq!(
                accounts_renamed(&result),
                "Renamed 3 accounts to \"Amazon\"; 5 transactions moved"
            );
        }
    }

    mod merging {
        use super::*;

        fn accounts() -> Vec<Account> {
            vec![account(1, "Ally"), account(2, "Ally 2"), account(3, "Grid")]
        }

        #[test]
        fn target_is_another_account_with_the_name() {
            let accounts = accounts();
            assert_eq!(
                merge_target(&accounts, AccountId(2), " ally ").map(|a| a.id),
                Some(AccountId(1))
            );
        }

        #[test]
        fn renaming_to_its_own_name_is_not_a_merge() {
            let accounts = accounts();
            assert_eq!(merge_target(&accounts, AccountId(1), "ALLY"), None);
        }

        #[test]
        fn new_name_is_not_a_merge() {
            let accounts = accounts();
            assert_eq!(merge_target(&accounts, AccountId(2), "Savings"), None);
        }

        fn preview() -> MergePreview {
            let [ally, ally2, grid] =
                [account(1, "Ally"), account(2, "Ally 2"), account(3, "Grid")];
            let t = |id, from: &Account, to: &Account| {
                transaction(id, date(2026, 11, 1), "x", 100, from, to)
            };
            let transactions = vec![
                t(1, &ally2, &grid),
                t(2, &grid, &ally2),
                t(3, &ally, &ally2),
                t(4, &ally, &grid),
            ];
            let bills = vec![Bill {
                id: BillId(1),
                memo: "Grid".into(),
                amount: Money::from_cents(1),
                category: category(1, "Other"),
                from: Some(ally2),
                to: None,
            }];
            let mut moving = repeat(1, "Rent", 100, date(2026, 1, 1));
            moving.from = account(2, "Ally 2");
            moving.to = account(3, "Grid");
            let mut between = repeat(2, "Save", 100, date(2026, 1, 1));
            between.from = account(1, "Ally");
            between.to = account(2, "Ally 2");
            let mut other = repeat(3, "Gas", 100, date(2026, 1, 1));
            other.from = account(1, "Ally");
            other.to = account(3, "Grid");
            MergePreview::new(
                &transactions,
                &bills,
                &[moving, between, other],
                AccountId(2),
                AccountId(1),
            )
        }

        #[test]
        fn preview_counts_moved_deleted_and_bills() {
            assert_eq!(
                preview(),
                MergePreview {
                    moved: 2,
                    deleted: 1,
                    bills: 1,
                    repeats: 1,
                    deleted_repeats: 1
                }
            );
        }

        #[test]
        fn confirmation_lists_everything() {
            assert_eq!(
                confirm_merge(&account(2, "Ally 2"), &account(1, "Ally"), preview()),
                "\"Ally\" is already an account. Merge \"Ally 2\" into it? \
                 2 transactions, 1 bill and 1 repeat will move to \"Ally\" and \"Ally 2\" \
                 will be deleted. 1 transaction and 1 repeat between them will be deleted."
            );
        }

        #[test]
        fn confirmation_for_an_unused_account() {
            assert_eq!(
                confirm_merge(
                    &account(2, "Ally 2"),
                    &account(1, "Ally"),
                    MergePreview::default()
                ),
                "\"Ally\" is already an account. Merge \"Ally 2\" into it? \
                 \"Ally 2\" will be deleted."
            );
        }

        #[test]
        fn status_after_merge() {
            let merge = AccountMerge {
                account: account(1, "Ally"),
                moved: 3,
                deleted: 1,
            };
            assert_eq!(
                merged("Ally 2", &merge),
                "Merged \"Ally 2\" into \"Ally\"; 3 transactions moved, 1 transaction deleted"
            );
        }
    }
}
