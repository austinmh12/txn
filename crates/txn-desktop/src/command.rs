//! Mutations the pages ask the app to perform, and what the server saved.
//!
//! Status lines are worded by [`txn_core::messages`] from the saved entity, so
//! every interface reports changes identically.

use chrono::NaiveDate;
use txn_client::{Client, ClientError};
use txn_core::accounts::{self, AccountMerge, AccountsRenamed, RenameAccounts, TrackAll};
use txn_core::api::{
    AccountUpdate, BudgetChange, CategoryGroupChange, DataReset, LowBalanceChange, ReconcileRequest,
};
use txn_core::bulk::{self, BulkEdit, BulkScope, DescriptionRename};
use txn_core::import::ImportBatch;
use txn_core::import_profiles::{ImportProfile, ImportProfileDraft, ProfileSaved};
use txn_core::messages::{self, with_undo_hint};
use txn_core::{
    Account, AccountId, Category, CategoryGroup, CategoryGroupId, CategoryId, Money, Repeat,
    RepeatDraft, RepeatId, RepeatSuggestion, Transaction, TransactionDraft, TransactionId,
};

/// A change to the database requested by a page.
///
/// Deletes carry the entity from the snapshot and renames carry the old name,
/// so the status message can describe what changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Save a new transaction.
    CreateTransaction(TransactionDraft),
    /// Save a repeat; the server generates its transactions.
    CreateRepeat(RepeatDraft),
    /// Replace a repeat; its upcoming transactions are generated again.
    UpdateRepeat(RepeatId, RepeatDraft),
    /// Delete a repeat and its upcoming transactions.
    DeleteRepeat(Repeat),
    /// Make a repeat suggestion a repeat, attaching its past transactions
    /// (boxed to keep commands small).
    AcceptSuggestion(Box<RepeatSuggestion>),
    /// Stop suggesting a repeat (boxed to keep commands small).
    DismissSuggestion(Box<RepeatSuggestion>),
    /// Give every transaction matching a pattern a new description.
    RenameDescriptions {
        /// The pattern and new description, for the status message.
        rename: DescriptionRename,
        /// The transactions to change (boxed to keep commands small).
        bulk: Box<BulkEdit>,
    },
    /// Replace an existing transaction.
    UpdateTransaction(TransactionId, TransactionDraft),
    /// Replace a transaction and copy the edit to transactions with the same
    /// description.
    UpdateTransactionWithMatching {
        /// The edited transaction.
        id: TransactionId,
        /// Its new values.
        draft: TransactionDraft,
        /// What to copy to the matches (boxed to keep commands small).
        bulk: Box<BulkEdit>,
        /// Which matches `bulk` covers (all, or only this and later ones).
        scope: BulkScope,
    },
    /// Delete a transaction.
    DeleteTransaction(Transaction),
    /// Add a category.
    CreateCategory(String),
    /// Rename a category.
    RenameCategory {
        /// Category to rename.
        id: CategoryId,
        /// Its current name, for the status message.
        old_name: String,
        /// New name.
        name: String,
    },
    /// Delete a category, moving its transactions to "Other".
    DeleteCategory(Category),
    /// Set, zero or remove one entry of a category's monthly budget.
    SetBudget {
        /// The category (its name is used for the status message).
        category: Category,
        /// The change to send.
        change: BudgetChange,
    },
    /// Set, zero or remove one entry of a category group's monthly budget.
    SetGroupBudget {
        /// The group (its name is used for the status message).
        group: CategoryGroup,
        /// The change to send.
        change: BudgetChange,
    },
    /// Move a category into a group by name (made when new) or out of one.
    SetCategoryGroup {
        /// The category (its name is used for the status message).
        category: Category,
        /// The group to move it into.
        change: CategoryGroupChange,
    },
    /// Rename a category group.
    RenameGroup {
        /// Group to rename.
        id: CategoryGroupId,
        /// Its current name, for the status message.
        old_name: String,
        /// New name.
        name: String,
    },
    /// Delete a category group (its categories stay, ungrouped).
    DeleteGroup(CategoryGroup),
    /// Save an import profile (replacing one of the same name).
    SaveImportProfile(ImportProfileDraft),
    /// Delete an import profile.
    DeleteImportProfile(ImportProfile),
    /// Set or remove an account's low-balance limit.
    SetLowBalanceLimit {
        /// The account.
        id: AccountId,
        /// Its name, for the status message.
        name: String,
        /// The change to send.
        change: LowBalanceChange,
    },
    /// Include or exclude an account from balance totals.
    SetAccountTracked {
        /// Account to change.
        id: AccountId,
        /// New tracked state.
        tracked: bool,
    },
    /// Rename an account everywhere it is used.
    RenameAccount {
        /// Account to rename.
        id: AccountId,
        /// Its current name, for the status message.
        old_name: String,
        /// New name.
        name: String,
    },
    /// Merge account `from` into `into` (a rename to an existing name).
    MergeAccounts {
        /// The account that disappears.
        from: Account,
        /// The account that remains.
        into: Account,
    },
    /// Track or untrack several accounts at once.
    SetAccountsTracked(TrackAll),
    /// Rename the accounts matching a pattern, merging them into one.
    RenameAccounts(RenameAccounts),
    /// Save the transactions of a CSV import.
    ImportTransactions {
        /// What to save.
        batch: ImportBatch,
        /// Rows left out because they already exist, for the status message.
        duplicates: usize,
    },
    /// Mark the ticked transactions cleared and save the reconciliation.
    Reconcile {
        /// The account being reconciled (its name is used for the status message).
        account: Account,
        /// Statement date, balance and the ticked transactions.
        request: ReconcileRequest,
    },
}

/// What a successful [`Command`] saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A transaction was created.
    TransactionCreated(Transaction),
    /// A repeat was saved with `created` transactions.
    RepeatCreated {
        /// The repeat as saved.
        repeat: Repeat,
        /// Transactions generated for it.
        created: usize,
    },
    /// A repeat was replaced and `created` upcoming transactions saved.
    RepeatUpdated {
        /// The repeat as saved.
        repeat: Repeat,
        /// Upcoming transactions generated for it.
        created: usize,
    },
    /// A repeat was deleted along with `removed` upcoming transactions.
    RepeatDeleted {
        /// The deleted repeat.
        repeat: Repeat,
        /// Upcoming transactions deleted with it.
        removed: usize,
    },
    /// `changed` transactions got `description`.
    DescriptionsRenamed {
        /// Transactions changed.
        changed: u64,
        /// Their new description.
        description: String,
    },
    /// A transaction was updated.
    TransactionUpdated(Transaction),
    /// A transaction was updated and the edit copied to `matching` others.
    TransactionsUpdated {
        /// The edited transaction.
        transaction: Transaction,
        /// How many matching transactions changed.
        matching: u64,
    },
    /// A transaction was deleted.
    TransactionDeleted(Transaction),
    /// A category was added.
    CategoryCreated(Category),
    /// A category was renamed from `old_name`.
    CategoryRenamed {
        /// Name before the rename.
        old_name: String,
        /// The renamed category.
        category: Category,
    },
    /// A category was deleted and `moved` transactions went to "Other".
    CategoryDeleted {
        /// The deleted category.
        category: Category,
        /// Transactions moved to "Other".
        moved: u64,
    },
    /// A budget entry of a category was saved or removed.
    BudgetSaved {
        /// Name of the category.
        category: String,
        /// What was sent.
        change: BudgetChange,
    },
    /// A category group change finished; the text says what happened.
    GroupChanged(String),
    /// A repeat suggestion became a repeat.
    SuggestionAccepted {
        /// The new repeat.
        repeat: Repeat,
        /// Past transactions attached to it.
        attached: usize,
        /// Upcoming transactions saved for it.
        created: usize,
    },
    /// A repeat suggestion was dismissed.
    SuggestionDismissed(Box<RepeatSuggestion>),
    /// An import profile was saved.
    ImportProfileSaved(ProfileSaved),
    /// An import profile was deleted.
    ImportProfileDeleted(ImportProfile),
    /// An account's low-balance limit was saved or removed.
    LowBalanceSaved {
        /// Name of the account.
        name: String,
        /// The limit now in place.
        limit: Option<Money>,
    },
    /// An account was renamed from `old_name`.
    AccountRenamed {
        /// Name before the rename.
        old_name: String,
        /// The renamed account.
        account: Account,
    },
    /// An account's tracked flag changed.
    AccountTrackingChanged(Account),
    /// `changed` accounts were marked `tracked`.
    AccountsTracked {
        /// Accounts changed.
        changed: u64,
        /// Their new flag.
        tracked: bool,
    },
    /// Accounts were renamed by pattern.
    AccountsRenamed(AccountsRenamed),
    /// The account called `old_name` was merged into another.
    AccountsMerged {
        /// Name of the merged (deleted) account.
        old_name: String,
        /// What the merge did.
        merge: AccountMerge,
    },
    /// A CSV import saved `imported` transactions and left out `duplicates`.
    Imported {
        /// Transactions saved.
        imported: usize,
        /// Rows left out as duplicates.
        duplicates: usize,
    },
    /// An account was reconciled to a statement.
    Reconciled {
        /// Name of the reconciled account.
        account: String,
        /// The statement date.
        statement_date: NaiveDate,
        /// Transactions cleared.
        cleared: usize,
    },
    /// All data was deleted; how many rows of each kind went.
    DataReset(DataReset),
}

impl Outcome {
    /// The status-bar message.
    pub fn message(&self) -> String {
        match self {
            Self::TransactionCreated(txn) => messages::transaction_created(txn),
            Self::RepeatCreated { repeat, created } => messages::repeat_created(repeat, *created),
            Self::RepeatUpdated { repeat, created } => {
                with_undo_hint(&messages::repeat_updated(repeat, *created))
            }
            Self::RepeatDeleted { repeat, removed } => {
                with_undo_hint(&messages::repeat_deleted(repeat, *removed))
            }
            Self::SuggestionAccepted {
                repeat,
                attached,
                created,
            } => messages::suggestion_accepted(repeat, *attached, *created),
            Self::SuggestionDismissed(suggestion) => messages::suggestion_dismissed(suggestion),
            Self::DescriptionsRenamed {
                changed,
                description,
            } => undoable_if(
                *changed > 0,
                bulk::descriptions_renamed(*changed, description),
            ),
            Self::TransactionUpdated(txn) => messages::transaction_updated(txn),
            Self::TransactionsUpdated {
                transaction,
                matching,
            } => undoable_if(
                *matching > 0,
                messages::transactions_updated(transaction, *matching),
            ),
            Self::TransactionDeleted(txn) => messages::transaction_deleted(txn),
            Self::CategoryCreated(category) => messages::category_created(category),
            Self::CategoryRenamed { old_name, category } => {
                messages::category_renamed(old_name, category)
            }
            Self::CategoryDeleted { category, moved } => {
                with_undo_hint(&messages::category_deleted(category, *moved))
            }
            Self::BudgetSaved { category, change } => messages::budget_saved(category, change),
            Self::GroupChanged(text) => text.clone(),
            Self::ImportProfileSaved(saved) => saved.message(),
            Self::ImportProfileDeleted(profile) => messages::profile_deleted(&profile.name),
            Self::LowBalanceSaved { name, limit } => messages::low_balance_saved(name, *limit),
            Self::AccountRenamed { old_name, account } => {
                messages::account_renamed(old_name, account)
            }
            Self::AccountTrackingChanged(account) => messages::account_tracking_changed(account),
            Self::AccountsTracked { changed, tracked } => accounts::tracking_changed(
                usize::try_from(*changed).unwrap_or(usize::MAX),
                *tracked,
            ),
            Self::AccountsMerged { old_name, merge } => {
                with_undo_hint(&accounts::merged(old_name, merge))
            }
            Self::AccountsRenamed(result) => with_undo_hint(&accounts::accounts_renamed(result)),
            Self::Imported {
                imported,
                duplicates,
            } => undoable_if(
                *imported > 0,
                messages::import_finished(*imported, *duplicates),
            ),
            Self::Reconciled {
                account,
                statement_date,
                cleared,
            } => messages::reconciled(account, *statement_date, *cleared),
            Self::DataReset(reset) => messages::data_reset(reset),
        }
    }
}

/// `status` with the undo hint when something was actually changed.
fn undoable_if(changed: bool, status: String) -> String {
    if changed {
        with_undo_hint(&status)
    } else {
        status
    }
}

/// Runs a budget or category group command.
async fn run_group_command(store: &Client, command: Command) -> Result<Outcome, ClientError> {
    Ok(match command {
        Command::SetBudget { category, change } => {
            store.set_budget(category.id, &change).await?;
            Outcome::BudgetSaved {
                category: category.name,
                change,
            }
        }
        Command::SetGroupBudget { group, change } => {
            store.set_group_budget(group.id, &change).await?;
            Outcome::GroupChanged(messages::group_budget_saved(&group.name, &change))
        }
        Command::SetCategoryGroup { category, change } => {
            let group = store.set_category_group(category.id, &change).await?;
            Outcome::GroupChanged(messages::category_grouped(
                &category.name,
                group.as_ref().map(|g| g.name.as_str()),
            ))
        }
        Command::RenameGroup { id, old_name, name } => {
            let group = store.rename_category_group(id, &name).await?;
            Outcome::GroupChanged(messages::group_renamed(&old_name, &group.name))
        }
        Command::DeleteGroup(group) => {
            store.delete_category_group(group.id).await?;
            Outcome::GroupChanged(messages::group_deleted(&group.name))
        }
        _ => Outcome::GroupChanged(String::new()),
    })
}

/// Saves an import profile and describes it.
async fn save_profile(store: &Client, draft: &ImportProfileDraft) -> Result<Outcome, ClientError> {
    Ok(Outcome::ImportProfileSaved(
        store.save_import_profile(draft).await?,
    ))
}

/// Deletes an import profile and describes it.
async fn delete_profile(store: &Client, profile: &ImportProfile) -> Result<Outcome, ClientError> {
    Ok(Outcome::ImportProfileDeleted(
        store.delete_import_profile(profile.id).await?,
    ))
}

/// Saves a reconciliation and describes it.
async fn reconcile(
    store: &Client,
    account: Account,
    request: &ReconcileRequest,
) -> Result<Outcome, ClientError> {
    let (reconciliation, cleared) = store.reconcile(account.id, request).await?;
    Ok(Outcome::Reconciled {
        account: account.name,
        statement_date: reconciliation.statement_date,
        cleared,
    })
}

impl Command {
    /// Runs the command on the server.
    ///
    /// # Errors
    ///
    /// Whatever [`ClientError`] the client reports; its message is shown to the
    /// user, and [`ClientError::Unauthorized`] sends the app back to sign-in.
    pub async fn execute(self, store: &Client) -> Result<Outcome, ClientError> {
        Ok(match self {
            Self::CreateTransaction(draft) => {
                Outcome::TransactionCreated(store.create_transaction(&draft).await?)
            }
            Self::UpdateTransaction(id, draft) => {
                Outcome::TransactionUpdated(store.update_transaction(id, &draft).await?)
            }
            Self::CreateRepeat(draft) => {
                let (repeat, created) = store.create_repeat(&draft).await?;
                Outcome::RepeatCreated { repeat, created }
            }
            Self::UpdateRepeat(id, draft) => {
                let (repeat, created) = store.update_repeat(id, &draft).await?;
                Outcome::RepeatUpdated { repeat, created }
            }
            Self::DeleteRepeat(repeat) => Outcome::RepeatDeleted {
                removed: store.delete_repeat(repeat.id).await?,
                repeat,
            },
            Self::AcceptSuggestion(suggestion) => accept_suggestion(store, &suggestion).await?,
            Self::DismissSuggestion(suggestion) => dismiss_suggestion(store, suggestion).await?,
            Self::RenameDescriptions { rename, bulk } => Outcome::DescriptionsRenamed {
                changed: store.bulk_edit(&bulk).await?,
                description: rename.description.trim().to_owned(),
            },
            Self::UpdateTransactionWithMatching {
                id,
                draft,
                bulk,
                scope,
            } => {
                let (transaction, matching) = store
                    .update_transaction_with_matching(id, &draft, &bulk, scope)
                    .await?;
                Outcome::TransactionsUpdated {
                    transaction,
                    matching,
                }
            }
            Self::DeleteTransaction(txn) => {
                store.delete_transaction(txn.id).await?;
                Outcome::TransactionDeleted(txn)
            }
            Self::CreateCategory(name) => {
                Outcome::CategoryCreated(store.create_category(&name).await?)
            }
            Self::RenameCategory { id, old_name, name } => Outcome::CategoryRenamed {
                category: store.rename_category(id, &name).await?,
                old_name,
            },
            Self::DeleteCategory(category) => Outcome::CategoryDeleted {
                moved: store.delete_category(category.id).await?,
                category,
            },
            command @ (Self::SetBudget { .. }
            | Self::SetGroupBudget { .. }
            | Self::SetCategoryGroup { .. }
            | Self::RenameGroup { .. }
            | Self::DeleteGroup(_)) => run_group_command(store, command).await?,
            Self::SaveImportProfile(draft) => save_profile(store, &draft).await?,
            Self::DeleteImportProfile(profile) => delete_profile(store, &profile).await?,
            Self::SetLowBalanceLimit { id, name, change } => {
                set_low_balance_limit(store, id, name, change).await?
            }
            Self::SetAccountTracked { id, tracked } => set_tracked(store, id, tracked).await?,
            Self::RenameAccount { id, old_name, name } => {
                let update = AccountUpdate {
                    name: Some(name),
                    ..AccountUpdate::default()
                };
                Outcome::AccountRenamed {
                    account: store.update_account(id, &update).await?,
                    old_name,
                }
            }
            Self::MergeAccounts { from, into } => Outcome::AccountsMerged {
                merge: store.merge_accounts(from.id, into.id).await?,
                old_name: from.name,
            },
            Self::RenameAccounts(body) => {
                Outcome::AccountsRenamed(store.rename_accounts(&body.ids, &body.name).await?)
            }
            Self::SetAccountsTracked(change) => Outcome::AccountsTracked {
                changed: store
                    .set_accounts_tracked(&change.ids, change.tracked)
                    .await?,
                tracked: change.tracked,
            },
            Self::ImportTransactions { batch, duplicates } => Outcome::Imported {
                imported: store.import_transactions(&batch).await?,
                duplicates,
            },
            Self::Reconcile { account, request } => reconcile(store, account, &request).await?,
        })
    }
}

/// Runs [`Command::SetAccountTracked`].
async fn set_tracked(store: &Client, id: AccountId, tracked: bool) -> Result<Outcome, ClientError> {
    let update = AccountUpdate {
        tracked: Some(tracked),
        ..AccountUpdate::default()
    };
    Ok(Outcome::AccountTrackingChanged(
        store.update_account(id, &update).await?,
    ))
}

/// Runs [`Command::AcceptSuggestion`].
async fn accept_suggestion(
    store: &Client,
    suggestion: &RepeatSuggestion,
) -> Result<Outcome, ClientError> {
    let (repeat, attached, created) = store.accept_suggestion(&suggestion.accept()).await?;
    Ok(Outcome::SuggestionAccepted {
        repeat,
        attached,
        created,
    })
}

/// Runs [`Command::DismissSuggestion`].
async fn dismiss_suggestion(
    store: &Client,
    suggestion: Box<RepeatSuggestion>,
) -> Result<Outcome, ClientError> {
    store.dismiss_suggestion(&suggestion.key()).await?;
    Ok(Outcome::SuggestionDismissed(suggestion))
}

/// Runs [`Command::SetLowBalanceLimit`].
async fn set_low_balance_limit(
    store: &Client,
    id: AccountId,
    name: String,
    change: LowBalanceChange,
) -> Result<Outcome, ClientError> {
    store.set_low_balance_limit(id, &change).await?;
    Ok(Outcome::LowBalanceSaved {
        name,
        limit: change.limit,
    })
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::fixtures::{account, category, date, rent_repeat, txn};

    #[test]
    fn import_message_counts_saved_and_skipped_rows() {
        let outcome = Outcome::Imported {
            imported: 3,
            duplicates: 1,
        };
        assert_eq!(
            outcome.message(),
            "Imported 3 transactions, skipped 1 duplicate (Settings → Undo to reverse)"
        );
    }

    fn nat_grid() -> Transaction {
        let mut saved = txn(
            1,
            date(2026, 11, 24),
            20_082,
            &account(1, "Empower Checking", true),
            &account(2, "Nat Grid", false),
        );
        saved.memo = "Nat Grid".into();
        saved
    }

    mod message {
        use super::*;

        #[test]
        fn transaction_created_describes_saved_transaction() {
            assert_eq!(
                Outcome::TransactionCreated(nat_grid()).message(),
                "Saved transaction \"Nat Grid\" ($200.82)"
            );
        }

        #[test]
        fn transaction_updated_describes_saved_transaction() {
            assert_eq!(
                Outcome::TransactionUpdated(nat_grid()).message(),
                "Updated transaction \"Nat Grid\" ($200.82)"
            );
        }

        #[test]
        fn transaction_deleted_describes_deleted_transaction() {
            assert_eq!(
                Outcome::TransactionDeleted(nat_grid()).message(),
                "Deleted transaction \"Nat Grid\" ($200.82)"
            );
        }

        #[test]
        fn repeat_updated_counts_upcoming_transactions() {
            let outcome = Outcome::RepeatUpdated {
                repeat: rent_repeat(),
                created: 12,
            };
            assert_eq!(
                outcome.message(),
                "Updated repeat \"Rent\" ($1,200.00); 12 upcoming transactions saved (Settings → Undo to reverse)"
            );
        }

        #[test]
        fn repeat_deleted_counts_removed_transactions() {
            let outcome = Outcome::RepeatDeleted {
                repeat: rent_repeat(),
                removed: 12,
            };
            assert_eq!(
                outcome.message(),
                "Deleted repeat \"Rent\" ($1,200.00) and 12 upcoming transactions (Settings → Undo to reverse)"
            );
        }

        #[test]
        fn category_renamed_names_old_and_new() {
            let outcome = Outcome::CategoryRenamed {
                old_name: "Gas".into(),
                category: category(4, "Fuel"),
            };
            assert_eq!(outcome.message(), "Renamed category \"Gas\" to \"Fuel\"");
        }

        #[test]
        fn category_deleted_reports_moved_transactions() {
            let outcome = Outcome::CategoryDeleted {
                category: category(4, "Gas"),
                moved: 3,
            };
            assert_eq!(
                outcome.message(),
                "Deleted category \"Gas\"; 3 transactions moved to \"Other\" (Settings → Undo to reverse)"
            );
        }

        #[test]
        fn budget_saved_uses_the_core_wording() {
            let change = BudgetChange {
                from_month: date(2026, 6, 1),
                amount: Some(Money::from_cents(60_000)),
            };
            let outcome = Outcome::BudgetSaved {
                category: "Groceries".into(),
                change,
            };
            assert_eq!(
                outcome.message(),
                messages::budget_saved("Groceries", &change)
            );
        }

        #[test]
        fn import_profile_saved_says_whether_it_replaced_one() {
            let outcome = Outcome::ImportProfileSaved(ProfileSaved {
                profile: ImportProfile {
                    id: txn_core::ImportProfileId(1),
                    name: "Chase".into(),
                    options: txn_core::import::CsvOptions::default(),
                    columns: txn_core::import::ColumnMap::default(),
                    default_account: String::new(),
                },
                replaced: true,
            });
            assert_eq!(outcome.message(), messages::profile_saved("Chase", true));
        }

        fn rent_suggestion() -> RepeatSuggestion {
            RepeatSuggestion {
                memo: "Rent".into(),
                amount: Money::from_cents(120_000),
                category: "Housing".into(),
                from: "Empower Checking".into(),
                to: "Landlord".into(),
                start: date(2026, 10, 1),
                last: date(2026, 12, 1),
                transactions: vec![TransactionId(1), TransactionId(2), TransactionId(3)],
            }
        }

        #[test]
        fn suggestion_accepted_counts_past_and_new_transactions() {
            let outcome = Outcome::SuggestionAccepted {
                repeat: rent_repeat(),
                attached: 3,
                created: 12,
            };
            assert_eq!(
                outcome.message(),
                messages::suggestion_accepted(&rent_repeat(), 3, 12)
            );
        }

        #[test]
        fn suggestion_dismissed_names_the_suggestion() {
            let outcome = Outcome::SuggestionDismissed(Box::new(rent_suggestion()));
            assert_eq!(
                outcome.message(),
                "\"Rent\" ($1,200.00) won't be suggested again"
            );
        }

        #[test]
        fn low_balance_saved_uses_the_core_wording() {
            let outcome = Outcome::LowBalanceSaved {
                name: "Checking".into(),
                limit: Some(Money::from_cents(10_000)),
            };
            assert_eq!(
                outcome.message(),
                messages::low_balance_saved("Checking", Some(Money::from_cents(10_000)))
            );
        }

        #[test]
        fn budget_removed_says_removed() {
            let outcome = Outcome::BudgetSaved {
                category: "Groceries".into(),
                change: BudgetChange {
                    from_month: date(2026, 6, 1),
                    amount: None,
                },
            };
            assert!(outcome.message().contains("removed"));
        }

        #[test]
        fn account_renamed_names_old_and_new() {
            let outcome = Outcome::AccountRenamed {
                old_name: "Chase".into(),
                account: account(1, "Chase Card", true),
            };
            assert_eq!(
                outcome.message(),
                "Renamed account \"Chase\" to \"Chase Card\""
            );
        }

        #[test]
        fn accounts_merged_names_both() {
            let outcome = Outcome::AccountsMerged {
                old_name: "Ally 2".into(),
                merge: AccountMerge {
                    account: account(1, "Ally", true),
                    moved: 2,
                    deleted: 0,
                },
            };
            assert_eq!(
                outcome.message(),
                "Merged \"Ally 2\" into \"Ally\"; 2 transactions moved (Settings → Undo to reverse)"
            );
        }

        #[test]
        fn descriptions_renamed_counts_them() {
            let outcome = Outcome::DescriptionsRenamed {
                changed: 3,
                description: "Amazon".into(),
            };
            assert_eq!(
                outcome.message(),
                "Changed the description of 3 transactions to \"Amazon\" (Settings → Undo to reverse)"
            );
        }

        #[test]
        fn bulk_edit_with_matches_gets_the_undo_hint() {
            let outcome = Outcome::TransactionsUpdated {
                transaction: nat_grid(),
                matching: 2,
            };
            assert!(outcome.message().ends_with("(Settings → Undo to reverse)"));
        }

        #[test]
        fn edit_without_matches_gets_no_undo_hint() {
            let outcome = Outcome::TransactionsUpdated {
                transaction: nat_grid(),
                matching: 0,
            };
            assert!(!outcome.message().contains("Undo"));
        }

        #[test]
        fn empty_import_gets_no_undo_hint() {
            let outcome = Outcome::Imported {
                imported: 0,
                duplicates: 4,
            };
            assert!(!outcome.message().contains("Undo"));
        }

        #[test]
        fn reconciled_names_account_date_and_count() {
            let outcome = Outcome::Reconciled {
                account: "Checking".into(),
                statement_date: date(2026, 11, 30),
                cleared: 23,
            };
            assert_eq!(
                outcome.message(),
                "Reconciled Checking to 11/30/2026: 23 transactions cleared"
            );
        }

        #[test]
        fn data_reset_counts_everything_removed() {
            let outcome = Outcome::DataReset(DataReset {
                transactions: 12,
                accounts: 3,
                categories: 2,
            });
            assert_eq!(
                outcome.message(),
                "Deleted all data: 12 transactions, 3 accounts and 2 categories"
            );
        }

        #[test]
        fn data_reset_uses_singular_category() {
            let outcome = Outcome::DataReset(DataReset {
                categories: 1,
                ..DataReset::default()
            });
            assert_eq!(
                outcome.message(),
                "Deleted all data: 0 transactions, 0 accounts and 1 category"
            );
        }

        #[test]
        fn account_tracking_changed_reports_new_state() {
            assert_eq!(
                Outcome::AccountTrackingChanged(account(1, "Chase", false)).message(),
                "\"Chase\" is no longer counted in totals"
            );
        }
    }
}
