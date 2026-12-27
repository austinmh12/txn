//! Server operations requested by the UI and their execution.
//!
//! Key handling is pure: it returns a [`Command`] describing what to do. The
//! event loop runs it against the server with [`execute`] and hands the
//! [`Completion`] (or the [`ClientError`]'s text) back to
//! [`App::complete`](crate::app::App::complete). A
//! [`ClientError::Unauthorized`] instead sends the user back to the sign-in
//! screen.

use chrono::NaiveDate;
use txn_client::{Client, ClientError};
use txn_core::accounts::{self, AccountMerge, AccountsRenamed, RenameAccounts, TrackAll};
use txn_core::api::{
    AccountUpdate, BudgetChange, CategoryGroupChange, DataReset, LowBalanceChange, PasswordChange,
    ReconcileRequest, RecoveryCodes, SettingsResponse, SignedInDevice, TwoFactorSetup,
    TwoFactorStatus,
};
use txn_core::auto_backup::AutoBackup;
use txn_core::bulk::{self, BulkEdit, BulkScope, DescriptionRename};
use txn_core::import::ImportBatch;
use txn_core::import_profiles::{ImportProfile, ImportProfileDraft, ProfileSaved};
use txn_core::undo::{UndoPoint, UndoSummary};
use txn_core::{
    Account, AccountId, Backup, BackupCounts, Category, CategoryGroup, DeviceId, Money, Repeat,
    RepeatDraft, RepeatId, RepeatSuggestion, Snapshot, Transaction, TransactionDraft,
    TransactionId, UserSettings, messages, sync,
};

use crate::app::Page;
use crate::pages::backup::Password;

/// Which setting a [`Command::SaveSettings`] changes, for the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingChange {
    /// The startup tab became this page.
    StartPage(Page),
    /// Details pies now show this many lines.
    PieSlices(u32),
    /// Descriptions with these words now need the same amount to match.
    AmountWords(Vec<String>),
    /// A Summary section was folded or unfolded (no status message).
    Folding,
    /// The first-run checklist was hidden for good (no status message).
    ChecklistHidden,
    /// Upcoming Transactions now looks this many days ahead (`None`: no
    /// limit).
    UpcomingDays(Option<u32>),
    /// New accounts now start tracked (`true`) or untracked.
    TrackNewAccounts(bool),
}

/// An action for the event loop.
///
/// Deletes and renames carry the item as it was before the change so the
/// status message can describe it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Leave the application.
    Quit,
    /// End the session and go back to the sign-in screen.
    SignOut,
    /// Reload all data without a status message: at launch and when a poll
    /// finds the data changed.
    Reload,
    /// Reload all data and the settings because the user asked to sync,
    /// reporting [`txn_core::sync::SYNCED`].
    Sync,
    /// Save a new transaction.
    CreateTransaction(TransactionDraft),
    /// Save a repeat; the server generates its transactions.
    CreateRepeat(RepeatDraft),
    /// Replace a repeat; its upcoming transactions are generated again.
    UpdateRepeat(RepeatId, RepeatDraft),
    /// Delete a repeat and its upcoming transactions.
    DeleteRepeat(Repeat),
    /// Make a suggested repeat a repeat, attaching its past transactions.
    AcceptSuggestion(RepeatSuggestion),
    /// Dismiss a suggested repeat so it isn't suggested again.
    DismissSuggestion(RepeatSuggestion),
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
        /// Which matches it is copied to.
        scope: BulkScope,
    },
    /// Delete a transaction.
    DeleteTransaction(Transaction),
    /// Add a category.
    CreateCategory(String),
    /// Rename a category to the given name.
    RenameCategory(Category, String),
    /// Delete a category, moving its transactions to "Other".
    DeleteCategory(Category),
    /// Set (or remove) a budget entry of a category.
    SetBudget {
        /// The category, for the status message.
        category: Category,
        /// The entry to set or remove.
        change: BudgetChange,
    },
    /// Set (or remove) a budget entry of a category group.
    SetGroupBudget {
        /// The group, for the status message.
        group: CategoryGroup,
        /// The entry to set or remove.
        change: BudgetChange,
    },
    /// Move a category into a group (by name, created when new) or out of one.
    SetCategoryGroup {
        /// The category, for the status message.
        category: Category,
        /// The group it moves into.
        change: CategoryGroupChange,
    },
    /// Rename a category group.
    RenameGroup(CategoryGroup, String),
    /// Delete a category group (its categories stay, ungrouped).
    DeleteGroup(CategoryGroup),
    /// Save an import profile (replacing one of the same name).
    SaveImportProfile(ImportProfileDraft),
    /// Delete an import profile.
    DeleteImportProfile(ImportProfile),
    /// Set (or remove) an account's low-balance limit.
    SetLowBalanceLimit {
        /// The account, for the status message.
        account: Account,
        /// The limit to save.
        change: LowBalanceChange,
    },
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
    /// Mark the ticked transactions cleared on an account and record the
    /// statement they match.
    Reconcile {
        /// The reconciled account, for the status message.
        account: Account,
        /// The statement and the ticked transactions.
        request: ReconcileRequest,
    },
    /// Save the transactions of a CSV import; `duplicates` rows were left
    /// out because they already exist.
    ImportTransactions {
        /// What to save.
        batch: ImportBatch,
        /// Rows left out as duplicates, for the status message.
        duplicates: usize,
    },
    /// Delete every transaction, account and user category, after the
    /// server checks the password.
    ResetAll {
        /// The user's password (`Debug` hides it).
        password: Password,
    },
    /// Fetch a backup of all the user's data and write it to `path`.
    BackUp {
        /// The file to write, as typed.
        path: String,
    },
    /// Replace all the user's data and settings with a backup, after the
    /// server checks the password.
    Restore {
        /// The user's password (`Debug` hides it).
        password: Password,
        /// The backup read from the chosen file.
        backup: Box<Backup>,
        /// The day it was made in the user's time zone, for the status.
        created_on: NaiveDate,
    },
    /// Save the user's settings on the server (all of them, so the theme
    /// and colours the terminal doesn't show are kept).
    SaveSettings {
        /// The settings to client.
        settings: UserSettings,
        /// What changed, for the status message.
        change: SettingChange,
    },
    /// Change the signed-in user's password (`Debug` hides both).
    ChangePassword(PasswordChange),
    /// Fetch the restore points for the Undo… list.
    LoadUndo,
    /// Fetch the list of automatic backups.
    LoadAutoBackups,
    /// Fetch an automatic backup and write it to `path`.
    DownloadAutoBackup {
        /// The backup, as listed.
        backup: AutoBackup,
        /// The file to write, as typed.
        path: String,
    },
    /// Fetch an automatic backup to restore it (the Restore password
    /// dialog then opens with it).
    FetchAutoBackup(AutoBackup),
    /// Fetch the two-factor status and remembered devices.
    LoadTwoFactor,
    /// Fetch the signed-in devices (the user's sessions).
    LoadDevices,
    /// Sign out every other device, then fetch the list again.
    SignOutOtherDevices,
    /// Start setting up two-factor sign-in: asks for a new (pending) key
    /// after the server checks the password.
    StartTwoFactorSetup {
        /// The user's password (`Debug` hides it).
        password: Password,
    },
    /// Turn two-factor sign-in on with the code from the authenticator app
    /// (a 6-digit code); the server answers with the recovery codes.
    EnableTwoFactor {
        /// The 6 digits.
        code: String,
    },
    /// Turn two-factor sign-in off after the server checks the password.
    DisableTwoFactor {
        /// The user's password (`Debug` hides it).
        password: Password,
    },
    /// Replace the recovery codes after the server checks the password.
    NewRecoveryCodes {
        /// The user's password (`Debug` hides it).
        password: Password,
    },
    /// Forget one remembered device.
    ForgetDevice {
        /// The device.
        id: DeviceId,
        /// Its label, for the status message.
        label: String,
        /// Whether it is the device this app runs on (its local token goes
        /// too).
        current: bool,
    },
    /// Forget every remembered device.
    ForgetAllDevices,
    /// Write the recovery codes to `path` (done by the app, no request).
    SaveRecoveryCodes {
        /// The file to write, as typed.
        path: String,
        /// The codes (`Debug` shows only how many).
        codes: RecoveryCodes,
    },
    /// Put the data back to how it was before this restore point (and undo
    /// every change made after it).
    Undo(UndoPoint),
}

impl Command {
    /// Whether this command, once it worked, makes the remembered-device
    /// token kept on this device useless (it forgets this device, every
    /// device, or turns two-factor sign-in off), so the loop removes it.
    pub const fn forgets_this_device(&self) -> bool {
        matches!(
            self,
            Self::ForgetDevice { current: true, .. }
                | Self::ForgetAllDevices
                | Self::DisableTwoFactor { .. }
        )
    }
}

/// What a successfully executed [`Command`] did, used for the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Data was reloaded; nothing to report.
    Reloaded,
    /// The user synced with the database; the settings were reloaded too.
    Synced(SettingsResponse),
    /// A transaction was created.
    TransactionCreated(Transaction),
    /// A repeat was saved with `created` transactions.
    RepeatCreated {
        /// The repeat as saved.
        repeat: Repeat,
        /// Transactions generated for it.
        created: usize,
    },
    /// A repeat was edited and `created` transactions generated for it.
    RepeatUpdated {
        /// The repeat as saved.
        repeat: Repeat,
        /// Transactions generated for it.
        created: usize,
    },
    /// A repeat was deleted along with `removed` upcoming transactions.
    RepeatDeleted {
        /// The deleted repeat.
        repeat: Repeat,
        /// Upcoming transactions removed with it.
        removed: usize,
    },
    /// A suggestion became a repeat.
    SuggestionAccepted {
        /// The repeat as saved.
        repeat: Repeat,
        /// Past transactions attached to it.
        attached: usize,
        /// Transactions generated for it.
        created: usize,
    },
    /// A suggestion was dismissed.
    SuggestionDismissed(RepeatSuggestion),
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
    /// An account's low-balance limit was set or removed.
    LowBalanceSaved {
        /// Name of the account.
        account: String,
        /// The limit now, if any.
        limit: Option<Money>,
    },
    /// A budget entry of `category` was set or removed.
    BudgetSaved {
        /// Name of the category.
        category: String,
        /// What was saved.
        change: BudgetChange,
    },
    /// A category group change finished; the status text says what happened.
    GroupChanged(String),
    /// An import profile was saved.
    ImportProfileSaved(ProfileSaved),
    /// An import profile was deleted.
    ImportProfileDeleted(ImportProfile),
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
    /// An account was reconciled: `cleared` transactions were marked.
    Reconciled {
        /// Name of the account.
        account: String,
        /// The statement's date.
        date: NaiveDate,
        /// Transactions marked cleared.
        cleared: usize,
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
    /// A backup was fetched; it still has to be written to its file.
    BackedUp(Box<Backup>),
    /// A backup was restored: what it held, and the user's settings (with
    /// their version) as the server now has them.
    Restored {
        /// The day the backup was made.
        created_on: NaiveDate,
        /// What was restored.
        counts: BackupCounts,
        /// The restored settings and their version.
        settings: SettingsResponse,
    },
    /// The settings were saved on the server; the second field is their
    /// version as the server now has it (`None` if it couldn't be read, so
    /// the next poll reloads them).
    SettingsSaved(SettingChange, Option<u64>),
    /// The password was changed.
    PasswordChanged,
    /// The restore points, newest first.
    UndoPoints(Vec<UndoPoint>),
    /// The automatic backups, newest first.
    AutoBackups(Vec<AutoBackup>),
    /// An automatic backup was fetched to restore.
    AutoBackupFetched(Box<Backup>),
    /// A restore point was undone.
    Undone(UndoSummary),
    /// The two-factor status and devices.
    TwoFactor(TwoFactorStatus),
    /// The signed-in devices, this one first.
    Devices(Vec<SignedInDevice>),
    /// Other devices were signed out: how many, and the list afterwards.
    OtherDevicesSignedOut {
        /// How many sessions ended.
        ended: u64,
        /// The signed-in devices now.
        devices: Vec<SignedInDevice>,
    },
    /// A new pending key to confirm.
    TwoFactorSetup(TwoFactorSetup),
    /// Two-factor sign-in was turned on; these are the recovery codes.
    TwoFactorEnabled(RecoveryCodes),
    /// Two-factor sign-in was turned off.
    TwoFactorDisabled,
    /// New recovery codes replaced the old ones.
    RecoveryCodesReplaced(RecoveryCodes),
    /// A remembered device was forgotten (its label).
    DeviceForgotten(String),
    /// Every remembered device was forgotten.
    AllDevicesForgotten,
    /// The recovery codes are ready to be written to their file.
    RecoveryCodesToSave,
}

impl Outcome {
    /// Status text for the outcome, worded by [`txn_core::messages`].
    #[expect(clippy::too_many_lines, reason = "one arm per outcome")]
    pub fn message(&self) -> Option<String> {
        let text = match self {
            // Written to its file (and reported) by `App::complete`.
            Self::Reloaded
            | Self::BackedUp(_)
            | Self::UndoPoints(_)
            | Self::AutoBackups(_)
            | Self::AutoBackupFetched(_)
            | Self::TwoFactor(_)
            | Self::Devices(_)
            | Self::TwoFactorSetup(_)
            | Self::RecoveryCodesToSave => return None,
            Self::TwoFactorEnabled(_) => messages::TWO_FACTOR_ENABLED.to_owned(),
            Self::TwoFactorDisabled => messages::TWO_FACTOR_DISABLED.to_owned(),
            Self::RecoveryCodesReplaced(_) => messages::RECOVERY_CODES_REPLACED.to_owned(),
            Self::DeviceForgotten(label) => messages::device_forgotten(label),
            Self::AllDevicesForgotten => messages::ALL_DEVICES_FORGOTTEN.to_owned(),
            Self::OtherDevicesSignedOut { ended, .. } => messages::signed_out_others(*ended),
            Self::Synced(_) => sync::SYNCED.to_owned(),
            Self::TransactionCreated(txn) => messages::transaction_created(txn),
            Self::RepeatCreated { repeat, created } => messages::repeat_created(repeat, *created),
            Self::RepeatUpdated { repeat, created } => {
                messages::with_undo_hint(&messages::repeat_updated(repeat, *created))
            }
            Self::RepeatDeleted { repeat, removed } => {
                messages::with_undo_hint(&messages::repeat_deleted(repeat, *removed))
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
            } => messages::with_undo_hint(&bulk::descriptions_renamed(*changed, description)),
            Self::TransactionUpdated(txn) => messages::transaction_updated(txn),
            Self::TransactionsUpdated {
                transaction,
                matching,
            } => {
                let status = messages::transactions_updated(transaction, *matching);
                if *matching > 0 {
                    messages::with_undo_hint(&status)
                } else {
                    status
                }
            }
            Self::TransactionDeleted(txn) => messages::transaction_deleted(txn),
            Self::CategoryCreated(category) => messages::category_created(category),
            Self::CategoryRenamed { old_name, category } => {
                messages::category_renamed(old_name, category)
            }
            Self::CategoryDeleted { category, moved } => {
                messages::with_undo_hint(&messages::category_deleted(category, *moved))
            }
            Self::BudgetSaved { category, change } => messages::budget_saved(category, change),
            Self::GroupChanged(status) => status.clone(),
            Self::ImportProfileSaved(saved) => saved.message(),
            Self::ImportProfileDeleted(profile) => messages::profile_deleted(&profile.name),
            Self::LowBalanceSaved { account, limit } => {
                messages::low_balance_saved(account, *limit)
            }
            Self::AccountRenamed { old_name, account } => {
                messages::account_renamed(old_name, account)
            }
            Self::AccountTrackingChanged(account) => messages::account_tracking_changed(account),
            Self::AccountsTracked { changed, tracked } => accounts::tracking_changed(
                usize::try_from(*changed).unwrap_or(usize::MAX),
                *tracked,
            ),
            Self::AccountsMerged { old_name, merge } => {
                messages::with_undo_hint(&accounts::merged(old_name, merge))
            }
            Self::AccountsRenamed(result) => {
                messages::with_undo_hint(&accounts::accounts_renamed(result))
            }
            Self::Reconciled {
                account,
                date,
                cleared,
            } => messages::reconciled(account, *date, *cleared),
            Self::Imported {
                imported,
                duplicates,
            } => {
                let status = messages::import_finished(*imported, *duplicates);
                if *imported > 0 {
                    messages::with_undo_hint(&status)
                } else {
                    status
                }
            }
            Self::DataReset(reset) => messages::data_reset(reset),
            Self::Restored {
                created_on, counts, ..
            } => messages::restored(*created_on, counts),
            Self::SettingsSaved(change, _) => return settings_message(change),
            Self::PasswordChanged => messages::PASSWORD_CHANGED.to_owned(),
            Self::Undone(summary) => messages::undone(&summary.point),
        };
        Some(text)
    }
}

/// Status text after saving a setting (none for folding or hiding the
/// checklist).
fn settings_message(change: &SettingChange) -> Option<String> {
    match change {
        SettingChange::StartPage(page) => Some(format!("Startup tab set to {}", page.title())),
        SettingChange::PieSlices(slices) => Some(messages::pie_slices_set(*slices)),
        SettingChange::AmountWords(words) => Some(messages::amount_words_set(words)),
        SettingChange::UpcomingDays(days) => Some(messages::upcoming_days_set(*days)),
        SettingChange::TrackNewAccounts(on) => Some(messages::track_new_accounts_set(*on)),
        SettingChange::Folding | SettingChange::ChecklistHidden => None,
    }
}

/// Result of a successfully executed [`Command`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// Fresh data reloaded after the command; `None` for commands that
    /// don't change any (settings, password).
    pub data: Option<Snapshot>,
    /// What the command did.
    pub outcome: Outcome,
}

impl Completion {
    /// A completion that changed no data, such as saving settings.
    const fn without_data(outcome: Outcome) -> Self {
        Self {
            data: None,
            outcome,
        }
    }
}

/// Runs `command` on the server and reloads all data (except after saving
/// settings or changing the password, which change none).
///
/// [`Command::Quit`] and [`Command::SignOut`] are no-ops here (only a
/// reload); the event loop handles them.
///
/// # Errors
///
/// The [`ClientError`] of the failed operation or reload.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per command; the helpers below hold the groups"
)]
pub async fn execute(client: &Client, command: &Command) -> Result<Completion, ClientError> {
    if let Some(outcome) = execute_account(client, command).await? {
        return Ok(Completion::without_data(outcome));
    }
    let outcome = match command {
        Command::SaveSettings { .. }
        | Command::ChangePassword(_)
        | Command::Quit
        | Command::SignOut
        | Command::BackUp { .. }
        | Command::LoadUndo
        | Command::LoadAutoBackups
        | Command::DownloadAutoBackup { .. }
        | Command::FetchAutoBackup(_)
        | Command::LoadTwoFactor
        | Command::LoadDevices
        | Command::SignOutOtherDevices
        | Command::StartTwoFactorSetup { .. }
        | Command::EnableTwoFactor { .. }
        | Command::DisableTwoFactor { .. }
        | Command::NewRecoveryCodes { .. }
        | Command::ForgetDevice { .. }
        | Command::ForgetAllDevices
        | Command::SaveRecoveryCodes { .. }
        | Command::Reload => Outcome::Reloaded,
        Command::Sync => Outcome::Synced(client.settings().await?),
        Command::CreateTransaction(draft) => {
            Outcome::TransactionCreated(client.create_transaction(draft).await?)
        }
        Command::CreateRepeat(_)
        | Command::UpdateRepeat(..)
        | Command::DeleteRepeat(_)
        | Command::AcceptSuggestion(_)
        | Command::DismissSuggestion(_) => execute_repeat(client, command).await?,
        Command::Reconcile { .. } | Command::RenameAccounts(_) | Command::SetAccountsTracked(_) => {
            execute_bulk_accounts(client, command).await?
        }
        Command::RenameDescriptions { rename, bulk } => Outcome::DescriptionsRenamed {
            changed: client.bulk_edit(bulk).await?,
            description: rename.description.trim().to_owned(),
        },
        Command::UpdateTransaction(id, draft) => {
            Outcome::TransactionUpdated(client.update_transaction(*id, draft).await?)
        }
        Command::UpdateTransactionWithMatching {
            id,
            draft,
            bulk,
            scope,
        } => {
            let (transaction, matching) = client
                .update_transaction_with_matching(*id, draft, bulk, *scope)
                .await?;
            Outcome::TransactionsUpdated {
                transaction,
                matching,
            }
        }
        Command::DeleteTransaction(txn) => {
            client.delete_transaction(txn.id).await?;
            Outcome::TransactionDeleted(txn.clone())
        }
        Command::CreateCategory(name) => {
            Outcome::CategoryCreated(client.create_category(name).await?)
        }
        Command::RenameCategory(old, name) => Outcome::CategoryRenamed {
            old_name: old.name.clone(),
            category: client.rename_category(old.id, name).await?,
        },
        Command::DeleteCategory(category) => Outcome::CategoryDeleted {
            moved: client.delete_category(category.id).await?,
            category: category.clone(),
        },
        Command::SetBudget { category, change } => {
            client.set_budget(category.id, change).await?;
            Outcome::BudgetSaved {
                category: category.name.clone(),
                change: *change,
            }
        }
        Command::SetGroupBudget { group, change } => {
            client.set_group_budget(group.id, change).await?;
            Outcome::GroupChanged(messages::group_budget_saved(&group.name, change))
        }
        Command::SetCategoryGroup { category, change } => {
            let group = client.set_category_group(category.id, change).await?;
            Outcome::GroupChanged(messages::category_grouped(
                &category.name,
                group.as_ref().map(|g| g.name.as_str()),
            ))
        }
        Command::RenameGroup(old, name) => {
            let group = client.rename_category_group(old.id, name).await?;
            Outcome::GroupChanged(messages::group_renamed(&old.name, &group.name))
        }
        Command::DeleteGroup(group) => {
            client.delete_category_group(group.id).await?;
            Outcome::GroupChanged(messages::group_deleted(&group.name))
        }
        Command::SaveImportProfile(draft) => {
            Outcome::ImportProfileSaved(client.save_import_profile(draft).await?)
        }
        Command::DeleteImportProfile(profile) => {
            Outcome::ImportProfileDeleted(client.delete_import_profile(profile.id).await?)
        }
        Command::SetLowBalanceLimit { account, change } => {
            client.set_low_balance_limit(account.id, change).await?;
            Outcome::LowBalanceSaved {
                account: account.name.clone(),
                limit: change.limit,
            }
        }
        Command::SetAccountTracked(id, tracked) => {
            let update = AccountUpdate {
                name: None,
                tracked: Some(*tracked),
            };
            Outcome::AccountTrackingChanged(client.update_account(*id, &update).await?)
        }
        Command::RenameAccount(old, name) => {
            let update = AccountUpdate {
                name: Some(name.clone()),
                tracked: None,
            };
            Outcome::AccountRenamed {
                old_name: old.name.clone(),
                account: client.update_account(old.id, &update).await?,
            }
        }
        Command::MergeAccounts(from, into) => Outcome::AccountsMerged {
            old_name: from.name.clone(),
            merge: client.merge_accounts(from.id, into.id).await?,
        },
        Command::ImportTransactions { batch, duplicates } => Outcome::Imported {
            imported: client.import_transactions(batch).await?,
            duplicates: *duplicates,
        },
        Command::ResetAll { .. } | Command::Restore { .. } | Command::Undo(_) => {
            execute_data_change(client, command).await?
        }
    };
    Ok(Completion {
        data: Some(client.snapshot().await?),
        outcome,
    })
}

/// Runs the commands that replace all the user's data (delete all, restore,
/// undo); any other command is a no-op reload.
async fn execute_data_change(client: &Client, command: &Command) -> Result<Outcome, ClientError> {
    Ok(match command {
        Command::ResetAll { password } => {
            Outcome::DataReset(client.reset_all(password.as_str()).await?)
        }
        Command::Undo(point) => Outcome::Undone(client.undo(point.id).await?),
        Command::Restore {
            password,
            backup,
            created_on,
        } => Outcome::Restored {
            created_on: *created_on,
            counts: client.restore(password.as_str(), backup).await?.restored,
            settings: client.settings().await?,
        },
        _ => Outcome::Reloaded,
    })
}

/// Runs the repeat and repeat suggestion commands; any other command is a
/// no-op reload.
async fn execute_repeat(client: &Client, command: &Command) -> Result<Outcome, ClientError> {
    Ok(match command {
        Command::CreateRepeat(draft) => {
            let (repeat, created) = client.create_repeat(draft).await?;
            Outcome::RepeatCreated { repeat, created }
        }
        Command::UpdateRepeat(id, draft) => {
            let (repeat, created) = client.update_repeat(*id, draft).await?;
            Outcome::RepeatUpdated { repeat, created }
        }
        Command::DeleteRepeat(repeat) => Outcome::RepeatDeleted {
            removed: client.delete_repeat(repeat.id).await?,
            repeat: repeat.clone(),
        },
        Command::AcceptSuggestion(suggestion) => {
            let (repeat, attached, created) =
                client.accept_suggestion(&suggestion.accept()).await?;
            Outcome::SuggestionAccepted {
                repeat,
                attached,
                created,
            }
        }
        Command::DismissSuggestion(suggestion) => {
            client.dismiss_suggestion(&suggestion.key()).await?;
            Outcome::SuggestionDismissed(suggestion.clone())
        }
        _ => Outcome::Reloaded,
    })
}

/// Runs the account commands that touch many rows (reconcile, rename by
/// pattern, track all); any other command is a no-op reload.
async fn execute_bulk_accounts(client: &Client, command: &Command) -> Result<Outcome, ClientError> {
    Ok(match command {
        Command::RenameAccounts(body) => {
            Outcome::AccountsRenamed(client.rename_accounts(&body.ids, &body.name).await?)
        }
        Command::SetAccountsTracked(change) => Outcome::AccountsTracked {
            changed: client
                .set_accounts_tracked(&change.ids, change.tracked)
                .await?,
            tracked: change.tracked,
        },
        Command::Reconcile { account, request } => Outcome::Reconciled {
            account: account.name.clone(),
            date: request.statement_date,
            cleared: client.reconcile(account.id, request).await?.1,
        },
        _ => Outcome::Reloaded,
    })
}

/// Runs the commands about the user's account (settings, password), which
/// change no data; `None` for every other command, which [`execute`] runs
/// (where the account commands are then no-ops).
async fn execute_account(
    client: &Client,
    command: &Command,
) -> Result<Option<Outcome>, ClientError> {
    Ok(Some(match command {
        Command::SaveSettings { settings, change } => {
            client.save_settings(settings).await?;
            // Read back so this app's own save isn't mistaken for another
            // device's change by the next poll.
            let version = client.settings().await.ok().map(|r| r.settings_version);
            Outcome::SettingsSaved(change.clone(), version)
        }
        Command::ChangePassword(change) => {
            client.change_password(&change.current, &change.new).await?;
            Outcome::PasswordChanged
        }
        Command::BackUp { .. } => Outcome::BackedUp(Box::new(client.backup().await?)),
        Command::LoadUndo => Outcome::UndoPoints(client.undo_points().await?),
        Command::LoadAutoBackups => Outcome::AutoBackups(client.automatic_backups().await?),
        Command::DownloadAutoBackup { backup, .. } => {
            Outcome::BackedUp(Box::new(client.automatic_backup(backup.id).await?))
        }
        Command::FetchAutoBackup(backup) => {
            Outcome::AutoBackupFetched(Box::new(client.automatic_backup(backup.id).await?))
        }
        Command::LoadTwoFactor => Outcome::TwoFactor(client.two_factor().await?),
        Command::LoadDevices => Outcome::Devices(client.signed_in_devices().await?),
        Command::SignOutOtherDevices => {
            let ended = client.sign_out_other_devices().await?;
            Outcome::OtherDevicesSignedOut {
                ended,
                devices: client.signed_in_devices().await?,
            }
        }
        Command::StartTwoFactorSetup { password } => {
            Outcome::TwoFactorSetup(client.start_two_factor_setup(password.as_str()).await?)
        }
        Command::EnableTwoFactor { code } => Outcome::TwoFactorEnabled(RecoveryCodes {
            recovery_codes: client.enable_two_factor(code).await?,
        }),
        Command::DisableTwoFactor { password } => {
            client.disable_two_factor(password.as_str()).await?;
            Outcome::TwoFactorDisabled
        }
        Command::NewRecoveryCodes { password } => Outcome::RecoveryCodesReplaced(RecoveryCodes {
            recovery_codes: client.new_recovery_codes(password.as_str()).await?,
        }),
        Command::ForgetDevice { id, label, .. } => {
            client.forget_device(*id).await?;
            Outcome::DeviceForgotten(label.clone())
        }
        Command::ForgetAllDevices => {
            client.forget_all_devices().await?;
            Outcome::AllDevicesForgotten
        }
        Command::SaveRecoveryCodes { .. } => Outcome::RecoveryCodesToSave,
        _ => return Ok(None),
    }))
}

/// The status text for `error` from running `command`: a wrong password in
/// Restore or Delete all data is [`messages::WRONG_PASSWORD`] (the session
/// is fine), anything else the error's own text.
pub fn error_text(command: &Command, error: &ClientError) -> String {
    match (command, error) {
        (
            Command::ResetAll { .. }
            | Command::Restore { .. }
            | Command::StartTwoFactorSetup { .. }
            | Command::DisableTwoFactor { .. }
            | Command::NewRecoveryCodes { .. },
            ClientError::BadLogin,
        ) => messages::WRONG_PASSWORD.to_owned(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{account, category, data};

    fn point(label: &str, changes_since: u64) -> UndoPoint {
        UndoPoint {
            id: txn_core::undo::UndoId(7),
            kind: txn_core::undo::UndoKind::MergeAccounts,
            label: label.to_owned(),
            created_at: chrono::Utc::now(),
            changes_since,
        }
    }

    #[test]
    fn merged_accounts_carry_the_undo_hint() {
        let outcome = Outcome::AccountsMerged {
            old_name: "Ally 2".into(),
            merge: AccountMerge {
                account: account(2, "Ally", true),
                moved: 3,
                deleted: 0,
            },
        };
        assert!(
            outcome
                .message()
                .is_some_and(|m| m.ends_with(&format!("({})", messages::UNDO_HINT)))
        );
    }

    #[test]
    fn deleted_category_carries_the_undo_hint() {
        let outcome = Outcome::CategoryDeleted {
            category: category(2, "Groceries"),
            moved: 3,
        };
        assert!(
            outcome
                .message()
                .is_some_and(|m| m.contains(messages::UNDO_HINT))
        );
    }

    #[test]
    fn edit_without_matches_has_no_undo_hint() {
        let outcome = Outcome::TransactionsUpdated {
            transaction: data().transactions[1].clone(),
            matching: 0,
        };
        assert!(
            outcome
                .message()
                .is_some_and(|m| !m.contains(messages::UNDO_HINT))
        );
    }

    #[test]
    fn edit_with_matches_carries_the_undo_hint() {
        let outcome = Outcome::TransactionsUpdated {
            transaction: data().transactions[1].clone(),
            matching: 2,
        };
        assert!(
            outcome
                .message()
                .is_some_and(|m| m.contains(messages::UNDO_HINT))
        );
    }

    #[test]
    fn empty_import_has_no_undo_hint() {
        let outcome = Outcome::Imported {
            imported: 0,
            duplicates: 4,
        };
        assert!(
            outcome
                .message()
                .is_some_and(|m| !m.contains(messages::UNDO_HINT))
        );
    }

    #[test]
    fn import_carries_the_undo_hint() {
        let outcome = Outcome::Imported {
            imported: 5,
            duplicates: 0,
        };
        assert!(
            outcome
                .message()
                .is_some_and(|m| m.contains(messages::UNDO_HINT))
        );
    }

    #[test]
    fn undone_says_what_was_undone() {
        let p = point("Merged \"A\" into \"B\"", 0);
        let outcome = Outcome::Undone(UndoSummary {
            point: p.clone(),
            restored: BackupCounts::default(),
        });
        assert_eq!(outcome.message(), Some(messages::undone(&p)));
    }

    #[test]
    fn undo_list_has_no_message() {
        assert_eq!(Outcome::UndoPoints(vec![]).message(), None);
    }

    #[test]
    fn reload_has_no_message() {
        assert_eq!(Outcome::Reloaded.message(), None);
    }

    #[test]
    fn sync_says_synced() {
        assert_eq!(
            Outcome::Synced(SettingsResponse::default()).message(),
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
    fn updated_repeat_reports_the_new_transactions() {
        let repeat = crate::test_support::rent_repeat();
        let outcome = Outcome::RepeatUpdated {
            repeat: repeat.clone(),
            created: 12,
        };
        assert_eq!(
            outcome.message(),
            Some(messages::with_undo_hint(&messages::repeat_updated(
                &repeat, 12
            )))
        );
    }

    #[test]
    fn deleted_repeat_reports_the_removed_transactions() {
        let repeat = crate::test_support::rent_repeat();
        let outcome = Outcome::RepeatDeleted {
            repeat: repeat.clone(),
            removed: 12,
        };
        assert_eq!(
            outcome.message(),
            Some(messages::with_undo_hint(&messages::repeat_deleted(
                &repeat, 12
            )))
        );
    }

    #[test]
    fn accepted_suggestion_reports_the_attached_and_new_transactions() {
        let repeat = crate::test_support::rent_repeat();
        let outcome = Outcome::SuggestionAccepted {
            repeat: repeat.clone(),
            attached: 3,
            created: 12,
        };
        assert_eq!(
            outcome.message(),
            Some(messages::suggestion_accepted(&repeat, 3, 12))
        );
    }

    #[test]
    fn dismissed_suggestion_names_it() {
        let suggestion = crate::test_support::with_suggestion()
            .repeat_suggestions(crate::test_support::today())
            .remove(0);
        assert_eq!(
            Outcome::SuggestionDismissed(suggestion.clone()).message(),
            Some(messages::suggestion_dismissed(&suggestion))
        );
    }

    #[test]
    fn reconciled_names_the_account_date_and_count() {
        let outcome = Outcome::Reconciled {
            account: "Checking".into(),
            date: crate::test_support::date(2026, 11, 30),
            cleared: 23,
        };
        assert_eq!(
            outcome.message(),
            Some("Reconciled Checking to 11/30/2026: 23 transactions cleared".into())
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
            Some(messages::with_undo_hint(
                "Deleted category \"Groceries\"; 3 transactions moved to \"Other\""
            ))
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
    fn start_page_change_names_the_page() {
        assert_eq!(
            Outcome::SettingsSaved(SettingChange::StartPage(Page::Repeats), None).message(),
            Some("Startup tab set to Repeats".into())
        );
    }

    #[test]
    fn pie_change_names_the_count() {
        assert_eq!(
            Outcome::SettingsSaved(SettingChange::PieSlices(3), None).message(),
            Some(messages::pie_slices_set(3))
        );
    }

    #[test]
    fn track_new_accounts_change_says_how_they_start() {
        assert_eq!(
            Outcome::SettingsSaved(SettingChange::TrackNewAccounts(false), None).message(),
            Some(messages::track_new_accounts_set(false))
        );
    }

    #[test]
    fn password_change_says_so() {
        assert_eq!(
            Outcome::PasswordChanged.message(),
            Some(messages::PASSWORD_CHANGED.into())
        );
    }

    #[test]
    fn change_password_debug_hides_the_passwords() {
        let command = Command::ChangePassword(PasswordChange {
            current: "hunter22".into(),
            new: "swordfish".into(),
        });
        let text = format!("{command:?}");
        assert!(
            !text.contains("hunter22") && !text.contains("swordfish"),
            "{text}"
        );
    }

    #[test]
    fn wrong_password_on_delete_all_says_so() {
        let command = Command::ResetAll {
            password: Password::new("x"),
        };
        assert_eq!(
            error_text(&command, &ClientError::BadLogin),
            messages::WRONG_PASSWORD
        );
    }

    #[test]
    fn too_many_attempts_keeps_the_server_text() {
        let command = Command::ResetAll {
            password: Password::new("x"),
        };
        let error = ClientError::Server {
            status: 429,
            message: "Too many attempts".into(),
        };
        assert_eq!(error_text(&command, &error), "Too many attempts");
    }

    #[test]
    fn bad_login_elsewhere_keeps_its_text() {
        assert_eq!(
            error_text(&Command::Reload, &ClientError::BadLogin),
            ClientError::BadLogin.to_string()
        );
    }

    #[test]
    fn restored_reports_the_backup() {
        let counts = BackupCounts {
            transactions: 1234,
            ..BackupCounts::default()
        };
        let created_on = crate::test_support::date(2026, 12, 14);
        let outcome = Outcome::Restored {
            created_on,
            counts,
            settings: SettingsResponse::default(),
        };
        assert_eq!(
            outcome.message(),
            Some(messages::restored(created_on, &counts))
        );
    }

    #[test]
    fn restore_debug_hides_the_password() {
        let command = Command::Restore {
            password: Password::new("hunter22"),
            backup: Box::new(Backup::new(chrono::Utc::now(), UserSettings::default())),
            created_on: crate::test_support::today(),
        };
        assert!(!format!("{command:?}").contains("hunter22"));
    }

    #[test]
    fn data_reset_reports_every_count() {
        let outcome = Outcome::DataReset(DataReset {
            transactions: 12,
            accounts: 4,
            categories: 0,
        });
        assert_eq!(
            outcome.message(),
            Some("Deleted all data: 12 transactions, 4 accounts and 0 categories".into())
        );
    }

    mod devices {
        use super::*;

        #[test]
        fn loading_the_list_says_nothing() {
            assert_eq!(Outcome::Devices(vec![]).message(), None);
        }

        #[test]
        fn signing_out_the_others_counts_them() {
            let outcome = Outcome::OtherDevicesSignedOut {
                ended: 2,
                devices: vec![],
            };
            assert_eq!(outcome.message(), Some(messages::signed_out_others(2)));
        }
    }

    mod two_factor {
        use super::*;

        fn pw() -> Password {
            Password::new("hunter22")
        }

        fn codes() -> RecoveryCodes {
            RecoveryCodes {
                recovery_codes: vec!["abcd-efgh-jk".into()],
            }
        }

        #[test]
        fn loading_the_status_and_the_setup_say_nothing() {
            assert_eq!(
                (
                    Outcome::TwoFactor(TwoFactorStatus::default()).message(),
                    Outcome::TwoFactorSetup(TwoFactorSetup {
                        secret: "S".into(),
                        uri: "U".into()
                    })
                    .message(),
                    Outcome::RecoveryCodesToSave.message()
                ),
                (None, None, None)
            );
        }

        #[test]
        fn turning_on_off_and_new_codes_use_the_core_texts() {
            assert_eq!(
                (
                    Outcome::TwoFactorEnabled(codes()).message(),
                    Outcome::TwoFactorDisabled.message(),
                    Outcome::RecoveryCodesReplaced(codes()).message()
                ),
                (
                    Some(messages::TWO_FACTOR_ENABLED.to_owned()),
                    Some(messages::TWO_FACTOR_DISABLED.to_owned()),
                    Some(messages::RECOVERY_CODES_REPLACED.to_owned())
                )
            );
        }

        #[test]
        fn forgetting_devices_uses_the_core_texts() {
            assert_eq!(
                (
                    Outcome::DeviceForgotten("Firefox".into()).message(),
                    Outcome::AllDevicesForgotten.message()
                ),
                (
                    Some(messages::device_forgotten("Firefox")),
                    Some(messages::ALL_DEVICES_FORGOTTEN.to_owned())
                )
            );
        }

        #[test]
        fn a_wrong_password_is_the_core_text_for_every_password_command() {
            let commands = [
                Command::StartTwoFactorSetup { password: pw() },
                Command::DisableTwoFactor { password: pw() },
                Command::NewRecoveryCodes { password: pw() },
            ];
            assert!(commands.iter().all(|command| {
                error_text(command, &ClientError::BadLogin) == messages::WRONG_PASSWORD
            }));
        }

        #[test]
        fn a_wrong_setup_code_keeps_the_servers_text() {
            let error = ClientError::Server {
                status: 422,
                message: messages::WRONG_SETUP_CODE.to_owned(),
            };
            let command = Command::EnableTwoFactor {
                code: "123456".into(),
            };
            assert_eq!(error_text(&command, &error), messages::WRONG_SETUP_CODE);
        }

        #[test]
        fn forgetting_this_device_or_all_or_turning_off_drops_the_local_token() {
            let id = DeviceId(1);
            let drops = |command: Command| command.forgets_this_device();
            assert_eq!(
                (
                    drops(Command::ForgetDevice {
                        id,
                        label: "x".into(),
                        current: true
                    }),
                    drops(Command::ForgetAllDevices),
                    drops(Command::DisableTwoFactor { password: pw() })
                ),
                (true, true, true)
            );
        }

        #[test]
        fn forgetting_another_device_keeps_the_local_token() {
            assert!(
                !Command::ForgetDevice {
                    id: DeviceId(2),
                    label: "x".into(),
                    current: false
                }
                .forgets_this_device()
            );
        }

        #[test]
        fn other_two_factor_commands_keep_the_local_token() {
            assert!(
                !Command::NewRecoveryCodes { password: pw() }.forgets_this_device()
                    && !Command::LoadTwoFactor.forgets_this_device()
            );
        }

        #[test]
        fn debug_hides_passwords_and_codes() {
            let commands = [
                Command::StartTwoFactorSetup { password: pw() },
                Command::DisableTwoFactor { password: pw() },
                Command::NewRecoveryCodes { password: pw() },
                Command::SaveRecoveryCodes {
                    path: "x".into(),
                    codes: codes(),
                },
            ];
            let text = format!("{commands:?}");
            assert!(
                !text.contains("hunter22") && !text.contains("abcd-efgh"),
                "{text}"
            );
        }
    }
}
