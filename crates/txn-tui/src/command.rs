//! Store operations requested by the UI and their execution.
//!
//! Key handling is pure: it returns a [`Command`] describing what to do. The
//! event loop runs it with [`execute`] and hands the [`Completion`] back to
//! [`App::complete`](crate::app::App::complete).

use txn_core::api::AccountUpdate;
use txn_core::import::ImportBatch;
use txn_core::{
    Account, AccountId, Bill, BillDraft, BillId, Category, Snapshot, Store, StoreError,
    Transaction, TransactionDraft, TransactionId, messages,
};

/// An action for the event loop.
///
/// Deletes and renames carry the item as it was before the change so the
/// status message can describe it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Leave the application.
    Quit,
    /// Reload all data.
    Reload,
    /// Save a new transaction.
    CreateTransaction(TransactionDraft),
    /// Replace an existing transaction.
    UpdateTransaction(TransactionId, TransactionDraft),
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
    /// Save the transactions of a CSV import; `duplicates` rows were left
    /// out because they already exist.
    ImportTransactions {
        /// What to save.
        batch: ImportBatch,
        /// Rows left out as duplicates, for the status message.
        duplicates: usize,
    },
}

/// What a successfully executed [`Command`] did, used for the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Data was reloaded; nothing to report.
    Reloaded,
    /// A transaction was created.
    TransactionCreated(Transaction),
    /// A transaction was edited.
    TransactionUpdated(Transaction),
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
    /// A CSV import saved `imported` transactions and left out `duplicates`.
    Imported {
        /// Transactions saved.
        imported: usize,
        /// Rows left out as duplicates.
        duplicates: usize,
    },
}

impl Outcome {
    /// Status text for the outcome, worded by [`txn_core::messages`].
    pub fn message(&self) -> Option<String> {
        let text = match self {
            Self::Reloaded => return None,
            Self::TransactionCreated(txn) => messages::transaction_created(txn),
            Self::TransactionUpdated(txn) => messages::transaction_updated(txn),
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
            Self::Imported {
                imported,
                duplicates,
            } => messages::import_finished(*imported, *duplicates),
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
/// [`Command::Quit`] is a no-op here; the event loop handles it.
///
/// # Errors
///
/// The [`StoreError`] of the failed operation or reload.
pub async fn execute(store: &Store, command: &Command) -> Result<Completion, StoreError> {
    let outcome = match command {
        Command::Quit | Command::Reload => Outcome::Reloaded,
        Command::CreateTransaction(draft) => {
            Outcome::TransactionCreated(store.create_transaction(draft).await?)
        }
        Command::UpdateTransaction(id, draft) => {
            Outcome::TransactionUpdated(store.update_transaction(*id, draft).await?)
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
        Command::ImportTransactions { batch, duplicates } => Outcome::Imported {
            imported: store.import_transactions(batch).await?,
            duplicates: *duplicates,
        },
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
}
