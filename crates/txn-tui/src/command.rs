//! Store operations requested by the UI and their execution.
//!
//! Key handling is pure: it returns a [`Command`] describing what to do. The
//! event loop runs it with [`execute`] and hands the [`Completion`] back to
//! [`App::complete`](crate::app::App::complete).

use txn_core::accounts::{self, AccountMerge, AccountsRenamed, RenameAccounts, TrackAll};
use txn_core::api::{AccountUpdate, DataReset};
use txn_core::bulk::{self, BulkEdit, DescriptionRename};
use txn_core::import::ImportBatch;
use txn_core::{
    Account, AccountId, Bill, BillDraft, BillId, Category, Snapshot, Store, StoreError,
    Transaction, TransactionDraft, TransactionId, messages, sync,
};

/// An action for the event loop.
///
/// Deletes and renames carry the item as it was before the change so the
/// status message can describe it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Leave the application.
    Quit,
    /// Close the connection and go back to the sign-in screen.
    SignOut,
    /// Reload all data without a status message: at launch and for the
    /// automatic sync.
    Reload,
    /// Reload all data because the user asked to sync, reporting
    /// [`txn_core::sync::SYNCED`].
    Sync,
    /// Save a new transaction.
    CreateTransaction(TransactionDraft),
    /// Save a repeating transaction: one draft per date.
    CreateTransactions(Vec<TransactionDraft>),
    /// Give every transaction matching a pattern a new description.
    RenameDescriptions {
        /// The pattern and new description, for the status message.
        rename: DescriptionRename,
        /// The transactions to change.
        bulk: BulkEdit,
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
        /// What to copy to the matches.
        bulk: BulkEdit,
    },
    /// Delete a transaction.
    DeleteTransaction(Transaction),
    /// Save a new bill.
    CreateBill(BillDraft),
    /// Replace an existing bill.
    UpdateBill(BillId, BillDraft),
    /// Delete a bill.
    DeleteBill(Bill),
    /// Add a category.
    CreateCategory(String),
    /// Rename a category to the given name.
    RenameCategory(Category, String),
    /// Delete a category, moving its transactions and bills to "Other".
    DeleteCategory(Category),
    /// Mark an account tracked (`true`) or untracked.
    SetAccountTracked(AccountId, bool),
    /// Rename an account to the given name.
    RenameAccount(Account, String),
    /// Merge the first account into the second (a rename to an existing name).
    MergeAccounts(Account, Account),
    /// Track or untrack several accounts at once.
    SetAccountsTracked(TrackAll),
    /// Rename the accounts matching a pattern, merging them into one.
    RenameAccounts(RenameAccounts),
    /// Save the transactions of a CSV import; `duplicates` rows were left
    /// out because they already exist.
    ImportTransactions {
        /// What to save.
        batch: ImportBatch,
        /// Rows left out as duplicates, for the status message.
        duplicates: usize,
    },
    /// Delete every transaction, bill, account and user category.
    ResetAll,
}

/// What a successfully executed [`Command`] did, used for the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Data was reloaded; nothing to report.
    Reloaded,
    /// The user synced with the database.
    Synced,
    /// A transaction was created.
    TransactionCreated(Transaction),
    /// A repeating transaction was saved as these drafts.
    TransactionsCreated(Vec<TransactionDraft>),
    /// `changed` transactions got `description`.
    DescriptionsRenamed {
        /// Transactions changed.
        changed: u64,
        /// Their new description.
        description: String,
    },
    /// A transaction was edited.
    TransactionUpdated(Transaction),
    /// A transaction was edited and the edit copied to `matching` others.
    TransactionsUpdated {
        /// The edited transaction.
        transaction: Transaction,
        /// How many matching transactions changed.
        matching: u64,
    },
    /// A transaction was deleted.
    TransactionDeleted(Transaction),
    /// A bill was created.
    BillCreated(Bill),
    /// A bill was edited.
    BillUpdated(Bill),
    /// A bill was deleted.
    BillDeleted(Bill),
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
    /// An account was renamed from `old_name`.
    AccountRenamed {
        /// Name before the rename.
        old_name: String,
        /// The renamed account.
        account: Account,
    },
    /// An account was marked tracked or untracked.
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
    /// All data was deleted; the counts say how much.
    DataReset(DataReset),
}

impl Outcome {
    /// Status text for the outcome, worded by [`txn_core::messages`].
    pub fn message(&self) -> Option<String> {
        let text = match self {
            Self::Reloaded => return None,
            Self::Synced => sync::SYNCED.to_owned(),
            Self::TransactionCreated(txn) => messages::transaction_created(txn),
            Self::TransactionsCreated(drafts) => messages::transactions_created(drafts),
            Self::DescriptionsRenamed {
                changed,
                description,
            } => bulk::descriptions_renamed(*changed, description),
            Self::TransactionUpdated(txn) => messages::transaction_updated(txn),
            Self::TransactionsUpdated {
                transaction,
                matching,
            } => messages::transactions_updated(transaction, *matching),
            Self::TransactionDeleted(txn) => messages::transaction_deleted(txn),
            Self::BillCreated(bill) => messages::bill_created(bill),
            Self::BillUpdated(bill) => messages::bill_updated(bill),
            Self::BillDeleted(bill) => messages::bill_deleted(bill),
            Self::CategoryCreated(category) => messages::category_created(category),
            Self::CategoryRenamed { old_name, category } => {
                messages::category_renamed(old_name, category)
            }
            Self::CategoryDeleted { category, moved } => {
                messages::category_deleted(category, *moved)
            }
            Self::AccountRenamed { old_name, account } => {
                messages::account_renamed(old_name, account)
            }
            Self::AccountTrackingChanged(account) => messages::account_tracking_changed(account),
            Self::AccountsTracked { changed, tracked } => accounts::tracking_changed(
                usize::try_from(*changed).unwrap_or(usize::MAX),
                *tracked,
            ),
            Self::AccountsMerged { old_name, merge } => accounts::merged(old_name, merge),
            Self::AccountsRenamed(result) => accounts::accounts_renamed(result),
            Self::Imported {
                imported,
                duplicates,
            } => messages::import_finished(*imported, *duplicates),
            Self::DataReset(reset) => messages::data_reset(reset),
        };
        Some(text)
    }
}

/// Result of a successfully executed [`Command`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// Fresh data reloaded after the command.
    pub data: Snapshot,
    /// What the command did.
    pub outcome: Outcome,
}

/// Runs `command` against the store and reloads all data.
///
/// [`Command::Quit`] and [`Command::SignOut`] are no-ops here (only a
/// reload); the event loop handles them.
///
/// # Errors
///
/// The [`StoreError`] of the failed operation or reload.
pub async fn execute(store: &Store, command: &Command) -> Result<Completion, StoreError> {
    let outcome = match command {
        Command::Quit | Command::SignOut | Command::Reload => Outcome::Reloaded,
        Command::Sync => Outcome::Synced,
        Command::CreateTransaction(draft) => {
            Outcome::TransactionCreated(store.create_transaction(draft).await?)
        }
        Command::CreateTransactions(drafts) => {
            store.create_transactions(drafts).await?;
            Outcome::TransactionsCreated(drafts.clone())
        }
        Command::RenameDescriptions { rename, bulk } => Outcome::DescriptionsRenamed {
            changed: store.bulk_edit(bulk).await?,
            description: rename.description.trim().to_owned(),
        },
        Command::UpdateTransaction(id, draft) => {
            Outcome::TransactionUpdated(store.update_transaction(*id, draft).await?)
        }
        Command::UpdateTransactionWithMatching { id, draft, bulk } => {
            let (transaction, matching) = store
                .update_transaction_with_matching(*id, draft, bulk)
                .await?;
            Outcome::TransactionsUpdated {
                transaction,
                matching,
            }
        }
        Command::DeleteTransaction(txn) => {
            store.delete_transaction(txn.id).await?;
            Outcome::TransactionDeleted(txn.clone())
        }
        Command::CreateBill(draft) => Outcome::BillCreated(store.create_bill(draft).await?),
        Command::UpdateBill(id, draft) => {
            Outcome::BillUpdated(store.update_bill(*id, draft).await?)
        }
        Command::DeleteBill(bill) => {
            store.delete_bill(bill.id).await?;
            Outcome::BillDeleted(bill.clone())
        }
        Command::CreateCategory(name) => {
            Outcome::CategoryCreated(store.create_category(name).await?)
        }
        Command::RenameCategory(old, name) => Outcome::CategoryRenamed {
            old_name: old.name.clone(),
            category: store.rename_category(old.id, name).await?,
        },
        Command::DeleteCategory(category) => Outcome::CategoryDeleted {
            moved: store.delete_category(category.id).await?,
            category: category.clone(),
        },
        Command::SetAccountTracked(id, tracked) => {
            let update = AccountUpdate {
                name: None,
                tracked: Some(*tracked),
            };
            Outcome::AccountTrackingChanged(store.update_account(*id, &update).await?)
        }
        Command::RenameAccount(old, name) => {
            let update = AccountUpdate {
                name: Some(name.clone()),
                tracked: None,
            };
            Outcome::AccountRenamed {
                old_name: old.name.clone(),
                account: store.update_account(old.id, &update).await?,
            }
        }
        Command::MergeAccounts(from, into) => Outcome::AccountsMerged {
            old_name: from.name.clone(),
            merge: store.merge_accounts(from.id, into.id).await?,
        },
        Command::RenameAccounts(body) => {
            Outcome::AccountsRenamed(store.rename_accounts(&body.ids, &body.name).await?)
        }
        Command::SetAccountsTracked(change) => Outcome::AccountsTracked {
            changed: store
                .set_accounts_tracked(&change.ids, change.tracked)
                .await?,
            tracked: change.tracked,
        },
        Command::ImportTransactions { batch, duplicates } => Outcome::Imported {
            imported: store.import_transactions(batch).await?,
            duplicates: *duplicates,
        },
        Command::ResetAll => Outcome::DataReset(store.reset_all().await?),
    };
    Ok(Completion {
        data: store.snapshot().await?,
        outcome,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{account, category, data};

    #[test]
    fn reload_has_no_message() {
        assert_eq!(Outcome::Reloaded.message(), None);
    }

    #[test]
    fn sync_says_synced() {
        assert_eq!(
            Outcome::Synced.message(),
            Some(txn_core::sync::SYNCED.into())
        );
    }

    #[test]
    fn created_transaction_is_described() {
        let txn = data().transactions[1].clone();
        assert_eq!(
            Outcome::TransactionCreated(txn).message(),
            Some("Saved transaction \"Nat Grid\" ($200.82)".into())
        );
    }

    #[test]
    fn deleted_category_reports_moved_transactions() {
        let outcome = Outcome::CategoryDeleted {
            category: category(2, "Groceries"),
            moved: 3,
        };
        assert_eq!(
            outcome.message(),
            Some("Deleted category \"Groceries\"; 3 transactions moved to \"Other\"".into())
        );
    }

    #[test]
    fn renamed_account_names_old_and_new() {
        let outcome = Outcome::AccountRenamed {
            old_name: "Ally".into(),
            account: account(2, "Ally Savings", true),
        };
        assert_eq!(
            outcome.message(),
            Some("Renamed account \"Ally\" to \"Ally Savings\"".into())
        );
    }

    #[test]
    fn data_reset_reports_every_count() {
        let outcome = Outcome::DataReset(DataReset {
            transactions: 12,
            bills: 1,
            accounts: 4,
            categories: 0,
        });
        assert_eq!(
            outcome.message(),
            Some("Deleted all data: 12 transactions, 1 bill, 4 accounts and 0 categories".into())
        );
    }
}
