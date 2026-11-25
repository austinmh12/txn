//! Mutations the pages ask the app to perform, and what the store saved.
//!
//! Status lines are worded by [`txn_core::messages`] from the saved entity, so
//! every interface reports changes identically.

use txn_core::api::AccountUpdate;
use txn_core::import::ImportBatch;
use txn_core::messages;
use txn_core::{
    Account, AccountId, Bill, BillDraft, BillId, Category, CategoryId, Store, StoreError,
    Transaction, TransactionDraft, TransactionId,
};

/// A change to the database requested by a page.
///
/// Deletes carry the entity from the snapshot and renames carry the old name,
/// so the status message can describe what changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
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
    /// Rename a category.
    RenameCategory {
        /// Category to rename.
        id: CategoryId,
        /// Its current name, for the status message.
        old_name: String,
        /// New name.
        name: String,
    },
    /// Delete a category, moving its transactions and bills to "Other".
    DeleteCategory(Category),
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
    /// Save the transactions of a CSV import.
    ImportTransactions {
        /// What to save.
        batch: ImportBatch,
        /// Rows left out because they already exist, for the status message.
        duplicates: usize,
    },
}

/// What a successful [`Command`] saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A transaction was created.
    TransactionCreated(Transaction),
    /// A transaction was updated.
    TransactionUpdated(Transaction),
    /// A transaction was deleted.
    TransactionDeleted(Transaction),
    /// A bill was created.
    BillCreated(Bill),
    /// A bill was updated.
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
    /// An account's tracked flag changed.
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
    /// The status-bar message.
    pub fn message(&self) -> String {
        match self {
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
        }
    }
}

impl Command {
    /// Runs the command against the database.
    ///
    /// # Errors
    ///
    /// Whatever [`StoreError`] the store reports; its message is shown to the user.
    pub async fn execute(self, store: &Store) -> Result<Outcome, StoreError> {
        Ok(match self {
            Self::CreateTransaction(draft) => {
                Outcome::TransactionCreated(store.create_transaction(&draft).await?)
            }
            Self::UpdateTransaction(id, draft) => {
                Outcome::TransactionUpdated(store.update_transaction(id, &draft).await?)
            }
            Self::DeleteTransaction(txn) => {
                store.delete_transaction(txn.id).await?;
                Outcome::TransactionDeleted(txn)
            }
            Self::CreateBill(draft) => Outcome::BillCreated(store.create_bill(&draft).await?),
            Self::UpdateBill(id, draft) => {
                Outcome::BillUpdated(store.update_bill(id, &draft).await?)
            }
            Self::DeleteBill(bill) => {
                store.delete_bill(bill.id).await?;
                Outcome::BillDeleted(bill)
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
            Self::SetAccountTracked { id, tracked } => {
                let update = AccountUpdate {
                    tracked: Some(tracked),
                    ..AccountUpdate::default()
                };
                Outcome::AccountTrackingChanged(store.update_account(id, &update).await?)
            }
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
            Self::ImportTransactions { batch, duplicates } => Outcome::Imported {
                imported: store.import_transactions(&batch).await?,
                duplicates,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{account, category, date, spotify_bill, txn};

    #[test]
    fn import_message_counts_saved_and_skipped_rows() {
        let outcome = Outcome::Imported {
            imported: 3,
            duplicates: 1,
        };
        assert_eq!(
            outcome.message(),
            "Imported 3 transactions, skipped 1 duplicate"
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
        fn bill_deleted_names_memo() {
            assert_eq!(
                Outcome::BillDeleted(spotify_bill()).message(),
                "Deleted bill \"Spotify\""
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
                "Deleted category \"Gas\"; 3 transactions moved to \"Other\""
            );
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
        fn account_tracking_changed_reports_new_state() {
            assert_eq!(
                Outcome::AccountTrackingChanged(account(1, "Chase", false)).message(),
                "\"Chase\" is no longer counted in totals"
            );
        }
    }
}
