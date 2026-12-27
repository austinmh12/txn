//! The window's root view: tab navigation, the ten pages and the status bar.
//! It runs the pages' commands on the server and reloads afterwards.
//!
//! It also syncs: the Sync button at the right of the tab bar reloads
//! everything straight away, and every [`POLL_INTERVAL`] the app asks the
//! server for the user's change counters and reloads the snapshot and/or the
//! settings only when [`SyncTracker`] says they changed (or the date rolled
//! over), so changes saved by the terminal or web app show up. A poll's
//! reload is silent; a failing poll shows one error per streak. Pages keep
//! their in-progress state across a reload; only their data is replaced.
//! The bookkeeping lives in [`crate::sync_state`].
//!
//! Settings → Sign out stops the timer, ends the session and emits
//! [`SignedOut`] so the window goes back to the sign-in page. Any call the
//! server answers with "not signed in" ([`ClientError::Unauthorized`]) does
//! the same, showing [`NOT_SIGNED_IN`].
//!
//! Settings page changes are saved on the server one at a time
//! ([`SaveQueue`]); each saved change is announced with [`SettingsSaved`].

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Task, Window, div,
};
use txn_client::ClientError;
use txn_core::api::{PasswordChange, Versions};
use txn_core::auto_backup::AutoBackup;
use txn_core::messages::{self, NOT_SIGNED_IN, PASSWORD_CHANGED, SIGNED_OUT, undone};
use txn_core::sync::{POLL_INTERVAL, SyncTracker};
use txn_core::undo::UndoPoint;
use txn_core::{Backup, Snapshot, StartPage, UserSettings};

use crate::auto_backup_flow;
use crate::backend::Backend;
use crate::backup_flow::{
    ProtectedAction, Rejection, classify, restored_message, start_directory, write_backup,
};
use crate::command::{Command, Outcome};
use crate::dates::today;
use crate::import_draft::DraftStore;
use crate::save_queue::SaveQueue;
use crate::sync_state::{Reason, Report, SyncState, Ticket};
use crate::ui::PageEvent;
use crate::ui::accounts_page::AccountsPage;
use crate::ui::auto_backups_dialog::AutoBackupsEvent;
use crate::ui::categories_page::CategoriesPage;
use crate::ui::countdown::repeat_every;
use crate::ui::entry_page::EntryPage;
use crate::ui::fold::FoldToggled;
use crate::ui::import_page::ImportPage;
use crate::ui::lookahead_page::{LookaheadDaysChanged, LookaheadPage};
use crate::ui::repeats_page::RepeatsPage;
use crate::ui::settings_page::{
    AutoBackupRequested, AutoBackupsRequested, BackUpRequested, ChangePasswordRequested,
    LocalDeviceForgotten, ProtectedRequested, SessionEnded, SettingsChanged, SettingsPage,
    SignOutRequested, UndoListRequested, UndoRequested,
};
use crate::ui::style::success_color;
use crate::ui::summary_page::{GoToPage, HideChecklist, SummaryPage};
use crate::ui::transactions_page::TransactionsPage;

/// The pages, in tab order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    /// Start and end balances of a chosen month; the default start page.
    #[default]
    Summary,
    /// New transaction form, balances, today's and upcoming transactions.
    Entry,
    /// Tracked accounts' balances for today and the next few days.
    Lookahead,
    /// Repeating transactions.
    Repeats,
    /// Category management.
    Categories,
    /// Per-day account balances and account settings.
    Accounts,
    /// The full, filterable transactions table.
    Transactions,
    /// CSV import.
    Import,
    /// Theme, start page and colour choices, and deleting all data.
    Settings,
}

impl Page {
    /// Every page in tab order.
    pub const ALL: [Self; 9] = [
        Self::Summary,
        Self::Entry,
        Self::Lookahead,
        Self::Repeats,
        Self::Categories,
        Self::Accounts,
        Self::Transactions,
        Self::Import,
        Self::Settings,
    ];

    /// Tab label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Summary => "Summary",
            Self::Entry => "Entry",
            Self::Lookahead => "Lookahead",
            Self::Repeats => "Repeats",
            Self::Categories => "Categories",
            Self::Accounts => "Accounts",
            Self::Transactions => "Transactions",
            Self::Import => "Import",
            Self::Settings => "Settings",
        }
    }
}

impl From<StartPage> for Page {
    fn from(page: StartPage) -> Self {
        match page {
            StartPage::Summary => Self::Summary,
            StartPage::Entry => Self::Entry,
            StartPage::Lookahead => Self::Lookahead,
            StartPage::Repeats => Self::Repeats,
            StartPage::Categories => Self::Categories,
            StartPage::Accounts => Self::Accounts,
            StartPage::Transactions => Self::Transactions,
            StartPage::Import => Self::Import,
            StartPage::Settings => Self::Settings,
        }
    }
}

impl From<Page> for StartPage {
    fn from(page: Page) -> Self {
        match page {
            Page::Summary => Self::Summary,
            Page::Entry => Self::Entry,
            Page::Lookahead => Self::Lookahead,
            Page::Repeats => Self::Repeats,
            Page::Categories => Self::Categories,
            Page::Accounts => Self::Accounts,
            Page::Transactions => Self::Transactions,
            Page::Import => Self::Import,
            Page::Settings => Self::Settings,
        }
    }
}

impl std::fmt::Display for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// The last message shown in the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Something is in progress.
    Info(String),
    /// The last action succeeded.
    Success(String),
    /// The last action failed.
    Error(String),
}

/// The session is over: the user signed out ([`SIGNED_OUT`]) or the server
/// no longer knows the session ([`NOT_SIGNED_IN`]). Carries the message for
/// the sign-in page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedOut(pub Status);

/// The user's settings were saved on the server (the window keeps a copy of
/// the theme and colours for the sign-in page).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsSaved(pub UserSettings);

/// This computer's remembered-device token no longer works (the device was
/// forgotten, or two-factor sign-in was turned off): the window forgets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceForgotten;

/// Why a background call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
    /// The session is gone; go back to the sign-in page.
    SessionEnded,
    /// Anything else, as the message to show.
    Message(String),
}

/// Root view of the signed-in app.
pub struct TxnApp {
    backend: Backend,
    page: Page,
    status: Status,
    summary: Entity<SummaryPage>,
    entry: Entity<EntryPage>,
    lookahead: Entity<LookaheadPage>,
    repeats: Entity<RepeatsPage>,
    categories: Entity<CategoriesPage>,
    accounts: Entity<AccountsPage>,
    transactions: Entity<TransactionsPage>,
    import: Entity<ImportPage>,
    settings: Entity<SettingsPage>,
    /// Whether a Sync or poll is running, and reload ordering.
    sync: SyncState,
    /// The versions this app holds, and the state of its polling.
    tracker: SyncTracker,
    /// The error a failing poll put in the status bar, so the next good
    /// poll can clear it (only while it is still showing).
    poll_error: Option<String>,
    /// The 30-second poll of the server's change counters.
    poll_timer: Task<()>,
    /// Settings saves, one at a time.
    saves: SaveQueue<SettingsChanged>,
    /// [`SignedOut`] was emitted; later failures are ignored.
    ended: bool,
    _subscriptions: Vec<Subscription>,
}

impl TxnApp {
    /// Creates the pages, applies the user's `settings` (loaded from the
    /// server, at `settings_version`), resumes an unfinished import kept at `draft_path` and starts
    /// loading data. `status` is shown in the status bar until something
    /// newer replaces it.
    #[expect(
        clippy::too_many_lines,
        reason = "builds every page and its subscriptions"
    )]
    pub fn new(
        backend: Backend,
        settings: UserSettings,
        settings_version: u64,
        draft_path: Option<PathBuf>,
        status: Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let start_page = Page::from(settings.start_page);
        let mut tracker = SyncTracker::new();
        tracker.loaded_settings(settings_version);
        let pie_slices = settings.pie_slices;
        let amount_rule = settings.amount_rule();
        let summary = cx.new(|cx| {
            let mut page = SummaryPage::new(window, cx);
            page.set_pie_slices(pie_slices, cx);
            page.set_settings(&settings, cx);
            page
        });
        let settings = cx.new(|cx| SettingsPage::new(settings, window, cx));
        let entry = cx.new(|cx| EntryPage::new(window, cx));
        let lookahead = cx.new(|cx| LookaheadPage::new(window, cx));
        let repeats = cx.new(|cx| RepeatsPage::new(window, cx));
        let categories = cx.new(|cx| CategoriesPage::new(window, cx));
        let accounts = cx.new(|cx| AccountsPage::new(window, cx));
        let transactions = cx.new(|cx| {
            let mut page = TransactionsPage::new(window, cx);
            page.set_amount_rule(amount_rule.clone(), cx);
            page
        });
        let import = cx.new(|cx| {
            let mut page = ImportPage::with_drafts(DraftStore::new(draft_path), window, cx);
            // Before the draft is resumed, so its rows use the user's rule.
            page.set_amount_rule(amount_rule, cx);
            page
        });
        let restored = import.update(cx, |page, cx| page.restore_draft(window, cx));
        let mut subscriptions = vec![
            subscribe_page(&summary, window, cx),
            subscribe_page(&entry, window, cx),
            subscribe_page(&lookahead, window, cx),
            subscribe_page(&repeats, window, cx),
            subscribe_page(&categories, window, cx),
            subscribe_page(&accounts, window, cx),
            subscribe_page(&transactions, window, cx),
            subscribe_page(&import, window, cx),
            subscribe_page(&settings, window, cx),
            cx.subscribe_in(&settings, window, |this, _, _: &SignOutRequested, _, cx| {
                this.sign_out(cx);
            }),
            cx.subscribe_in(
                &settings,
                window,
                |this, _, event: &SettingsChanged, window, cx| {
                    this.apply_derived_settings(&event.settings, cx);
                    this.save_settings(event.clone(), window, cx);
                },
            ),
            cx.subscribe_in(
                &settings,
                window,
                |this, _, event: &ChangePasswordRequested, window, cx| {
                    this.change_password(event.0.clone(), window, cx);
                },
            ),
            cx.subscribe_in(
                &settings,
                window,
                |this, _, _: &BackUpRequested, window, cx| {
                    this.back_up(window, cx);
                },
            ),
            cx.subscribe_in(
                &settings,
                window,
                |this, _, event: &ProtectedRequested, window, cx| {
                    this.protected(event.clone(), window, cx);
                },
            ),
        ];
        subscriptions.extend(Self::subscribe_two_factor(&settings, cx));
        subscriptions.extend(Self::subscribe_undo(&settings, window, cx));
        subscriptions.extend(Self::subscribe_auto_backups(&settings, window, cx));
        subscriptions.extend(Self::subscribe_summary(&summary, &settings, cx));
        let days_target = summary.clone();
        subscriptions.push(cx.subscribe(
            &lookahead,
            move |_, _, event: &LookaheadDaysChanged, cx| {
                days_target.update(cx, |page, cx| page.set_lookahead_days(event.0, cx));
            },
        ));
        settings.update(cx, |page, cx| page.set_backend(backend.clone(), window, cx));
        let mut this = Self {
            backend,
            page: start_page,
            status,
            summary,
            entry,
            lookahead,
            repeats,
            categories,
            accounts,
            transactions,
            import,
            settings,
            sync: SyncState::new(),
            tracker,
            poll_error: None,
            poll_timer: Task::ready(()),
            saves: SaveQueue::default(),
            ended: false,
            _subscriptions: subscriptions,
        };
        // Shown instead of the sign-in status.
        if let Some(event) = restored {
            this.on_page_event(&event, window, cx);
        }
        this.reload(Reason::Startup, window, cx);
        this.start_polling(window, cx);
        this
    }

    /// Syncs now (data and settings), unless a Sync is already loading (the
    /// Sync button).
    pub fn sync_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync.is_syncing() {
            return;
        }
        self.reload(Reason::Manual, window, cx);
        self.reload_settings(window, cx);
    }

    /// Stops the automatic sync, ends the session on the server and tells
    /// the window to show the sign-in page.
    fn sign_out(&mut self, cx: &mut Context<Self>) {
        // Dropping the handle leaves the sign-out running on tokio.
        drop(self.backend.sign_out());
        self.end(Status::Success(SIGNED_OUT.to_owned()), cx);
    }

    /// The server no longer knows the session: back to the sign-in page
    /// with [`NOT_SIGNED_IN`].
    fn session_ended(&mut self, cx: &mut Context<Self>) {
        self.end(Status::Error(NOT_SIGNED_IN.to_owned()), cx);
    }

    /// Stops polling and emits [`SignedOut`] (once).
    fn end(&mut self, status: Status, cx: &mut Context<Self>) {
        if self.ended {
            return;
        }
        self.ended = true;
        self.poll_timer = Task::ready(());
        cx.emit(SignedOut(status));
    }

    /// Saves a settings change on the server, after any save still running.
    fn save_settings(
        &mut self,
        change: SettingsChanged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(change) = self.saves.push(change) {
            self.send_settings(change, window, cx);
        }
    }

    /// Sends one settings save; reports it, then sends the next waiting one.
    fn send_settings(
        &mut self,
        change: SettingsChanged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = self.backend.save_settings(change.settings.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            // The update only fails if the window has closed; nothing to do then.
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        if !change.notice.is_empty() {
                            this.status = Status::Success(change.notice);
                        }
                        cx.emit(SettingsSaved(change.settings.clone()));
                    }
                    Err(Failure::SessionEnded) => return this.session_ended(cx),
                    Err(Failure::Message(message)) => {
                        this.status = Status::Error(format!("Settings not saved: {message}"));
                    }
                }
                if let Some(next) = this.saves.finished() {
                    this.send_settings(next, window, cx);
                } else {
                    // The saves moved the settings version; note it so the
                    // next poll doesn't reload what this app just wrote.
                    this.record_settings_version(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Changes the password on the server and tells the Settings page how
    /// it went. A wrong current password is only an error; the session
    /// stays.
    fn change_password(
        &mut self,
        change: PasswordChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = self.backend.change_password(change);
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            let _ = this.update_in(cx, |this, window, cx| {
                let succeeded = match result {
                    Ok(()) => {
                        this.status = Status::Success(PASSWORD_CHANGED.to_owned());
                        true
                    }
                    Err(Failure::SessionEnded) => return this.session_ended(cx),
                    Err(Failure::Message(message)) => {
                        this.status = Status::Error(message);
                        false
                    }
                };
                this.settings.update(cx, |page, cx| {
                    page.password_change_finished(succeeded, window, cx);
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Fetches a backup, asks where to save it and writes it. The Settings
    /// page hears when the attempt is over, however it ended.
    fn back_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.backend.backup();
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(backup) => Self::choose_backup_path(backup, window, cx),
                Err(Failure::SessionEnded) => this.session_ended(cx),
                Err(Failure::Message(message)) => {
                    this.status = Status::Error(message);
                    this.back_up_finished(window, cx);
                }
            });
        })
        .detach();
    }

    /// Asks where to save `backup` and writes it there.
    fn choose_backup_path(backup: Backup, window: &mut Window, cx: &mut Context<Self>) {
        let name = txn_core::backup::suggested_file_name(today());
        let chosen = cx.prompt_for_new_path(&start_directory(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(path))) => Some(path),
                _ => None,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(path) = path {
                    this.status = match write_backup(&path, &backup) {
                        Ok(message) => Status::Success(message),
                        Err(message) => Status::Error(message),
                    };
                }
                this.back_up_finished(window, cx);
            });
        })
        .detach();
    }

    fn back_up_finished(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings
            .update(cx, |page, cx| page.back_up_finished(window, cx));
        cx.notify();
    }

    /// Runs a password-protected action. The Settings page's dialog closes
    /// on success and shows the reason (wrong password, too many attempts)
    /// otherwise; a wrong password never ends the session.
    fn protected(
        &mut self,
        request: ProtectedRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ProtectedRequested { action, password } = request;
        match action {
            ProtectedAction::DeleteAll => {
                let task = self.backend.reset_all(password);
                cx.spawn_in(window, async move |this, cx| {
                    let result = classify(task.await);
                    let _ = this.update_in(cx, |this, window, cx| {
                        let result = result.map(|reset| Outcome::DataReset(reset).message());
                        this.protected_done(result, None, window, cx);
                    });
                })
                .detach();
            }
            ProtectedAction::Restore(backup) => {
                let task = self.backend.restore(password, (*backup).clone());
                cx.spawn_in(window, async move |this, cx| {
                    let result = classify(task.await);
                    let _ = this.update_in(cx, |this, window, cx| {
                        let result = result.map(|_| restored_message(&backup));
                        this.protected_done(result, Some(backup.settings), window, cx);
                    });
                })
                .detach();
            }
        }
    }

    /// A protected action finished: report it, reload, and for a restore
    /// apply the restored settings.
    fn protected_done(
        &mut self,
        result: Result<String, Rejection>,
        restored: Option<UserSettings>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let finished = match result {
            Ok(message) => {
                self.status = Status::Success(message);
                Ok(())
            }
            Err(Rejection::SessionEnded) => return self.session_ended(cx),
            Err(Rejection::Dialog(message)) => Err(message),
        };
        let succeeded = finished.is_ok();
        self.settings
            .update(cx, |page, cx| page.protected_finished(finished, window, cx));
        if succeeded {
            if let Some(settings) = restored {
                self.apply_server_settings(settings, window, cx);
                self.record_settings_version(window, cx);
            }
            self.reload(Reason::Command, window, cx);
        }
        cx.notify();
    }

    /// Listens for the Summary page's fold, hide-checklist and go-to-page requests; the
    /// first two change the settings through the Settings page, which saves them.
    fn subscribe_summary(
        summary: &Entity<SummaryPage>,
        settings: &Entity<SettingsPage>,
        cx: &mut Context<Self>,
    ) -> [Subscription; 3] {
        let fold_target = settings.clone();
        let hide_target = settings.clone();
        [
            cx.subscribe(summary, move |_, _, event: &FoldToggled, cx| {
                fold_target.update(cx, |page, cx| page.toggle_summary_section(event.0, cx));
            }),
            cx.subscribe(summary, move |_, _, _: &HideChecklist, cx| {
                hide_target.update(cx, SettingsPage::hide_checklist);
            }),
            cx.subscribe(summary, |this, _, event: &GoToPage, cx| {
                this.page = Page::from(event.0);
                cx.notify();
            }),
        ]
    }

    /// Listens for the Two-factor panel's lost session and forgotten device
    /// token (the window forgets the stored token).
    fn subscribe_two_factor(
        settings: &Entity<SettingsPage>,
        cx: &mut Context<Self>,
    ) -> [Subscription; 2] {
        [
            cx.subscribe(settings, |this, _, _: &SessionEnded, cx| {
                this.session_ended(cx);
            }),
            cx.subscribe(settings, |_, _, _: &LocalDeviceForgotten, cx| {
                cx.emit(DeviceForgotten);
            }),
        ]
    }

    /// Listens for the Settings page's Undo… requests.
    fn subscribe_undo(
        settings: &Entity<SettingsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 2] {
        [
            cx.subscribe_in(
                settings,
                window,
                |this, _, _: &UndoListRequested, window, cx| {
                    this.show_undo_list(window, cx);
                },
            ),
            cx.subscribe_in(
                settings,
                window,
                |this, _, event: &UndoRequested, window, cx| {
                    this.undo(event.0.clone(), window, cx);
                },
            ),
        ]
    }

    /// Listens for the Settings page's Automatic backups… requests.
    fn subscribe_auto_backups(
        settings: &Entity<SettingsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 2] {
        [
            cx.subscribe_in(
                settings,
                window,
                |this, _, _: &AutoBackupsRequested, window, cx| {
                    this.show_auto_backups(window, cx);
                },
            ),
            cx.subscribe_in(
                settings,
                window,
                |this, _, event: &AutoBackupRequested, window, cx| {
                    this.fetch_auto_backup(event.0, window, cx);
                },
            ),
        ]
    }

    /// Fetches the automatic backups and opens their dialog on the Settings
    /// page (fresh every time).
    fn show_auto_backups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.backend.automatic_backups();
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(backups) => this
                    .settings
                    .update(cx, |page, cx| page.show_auto_backups(backups, window, cx)),
                Err(Failure::SessionEnded) => this.session_ended(cx),
                Err(Failure::Message(message)) => {
                    this.status = Status::Error(message);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Fetches the automatic backup `event` names, then asks where to save
    /// it (Download) or closes the list and opens the Restore password
    /// dialog with it (Restore). A failure shows in the list.
    fn fetch_auto_backup(
        &mut self,
        event: AutoBackupsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (AutoBackupsEvent::Download(listed) | AutoBackupsEvent::Restore(listed)) = event;
        let task = self.backend.automatic_backup(listed.id);
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(backup) => match event {
                    AutoBackupsEvent::Download(_) => {
                        Self::choose_download_path(listed, backup, window, cx);
                    }
                    AutoBackupsEvent::Restore(_) => this.settings.update(cx, |page, cx| {
                        page.close_auto_backups(window, cx);
                        page.request_restore(backup, window, cx);
                    }),
                },
                Err(Failure::SessionEnded) => this.session_ended(cx),
                Err(Failure::Message(message)) => this
                    .settings
                    .update(cx, |page, cx| page.auto_backup_finished(Some(message), cx)),
            });
        })
        .detach();
    }

    /// Asks where to save the downloaded automatic `backup` and writes it.
    fn choose_download_path(
        listed: AutoBackup,
        backup: Backup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = auto_backup_flow::file_name(&listed);
        let chosen = cx.prompt_for_new_path(&start_directory(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(path))) => Some(path),
                _ => None,
            };
            let _ = this.update_in(cx, |this, _, cx| {
                let mut error = None;
                if let Some(path) = path {
                    this.status = match auto_backup_flow::write_download(&path, &listed, &backup) {
                        Ok(message) => Status::Success(message),
                        Err(message) => {
                            error = Some(message.clone());
                            Status::Error(message)
                        }
                    };
                }
                this.settings
                    .update(cx, |page, cx| page.auto_backup_finished(error, cx));
                cx.notify();
            });
        })
        .detach();
    }

    /// Fetches the restore points and opens the Undo dialog on the Settings
    /// page (fresh every time).
    fn show_undo_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.backend.undo_points();
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(points) => this
                    .settings
                    .update(cx, |page, cx| page.show_undo(points, window, cx)),
                Err(Failure::SessionEnded) => this.session_ended(cx),
                Err(Failure::Message(message)) => {
                    this.status = Status::Error(message);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Undoes `point` (and the changes since). The dialog closes on success
    /// and shows the reason otherwise; settings are not touched by an undo.
    fn undo(&mut self, point: UndoPoint, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.backend.undo(point.id);
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            let _ = this.update_in(cx, |this, window, cx| {
                let finished = match result {
                    Ok(_) => {
                        this.status = Status::Success(undone(&point));
                        Ok(())
                    }
                    Err(Failure::SessionEnded) => return this.session_ended(cx),
                    Err(Failure::Message(message)) => Err(message),
                };
                let succeeded = finished.is_ok();
                this.settings
                    .update(cx, |page, cx| page.undo_finished(finished, window, cx));
                if succeeded {
                    this.reload(Reason::Command, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Applies settings the server holds (a restore, or another device's
    /// change) everywhere they show. A settings box being typed in keeps its
    /// text.
    fn apply_server_settings(
        &mut self,
        settings: UserSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_derived_settings(&settings, cx);
        self.settings.update(cx, |page, cx| {
            page.apply_settings(settings.clone(), window, cx);
        });
        cx.emit(SettingsSaved(settings));
    }

    /// Gives the pages that use them the pie count and the amount words.
    fn apply_derived_settings(&mut self, settings: &UserSettings, cx: &mut Context<Self>) {
        self.summary
            .update(cx, |page, cx| page.set_pie_slices(settings.pie_slices, cx));
        self.summary
            .update(cx, |page, cx| page.set_settings(settings, cx));
        self.entry.update(cx, |page, cx| {
            page.set_upcoming_days(settings.upcoming_days, cx);
        });
        let rule = settings.amount_rule();
        self.transactions
            .update(cx, |page, cx| page.set_amount_rule(rule.clone(), cx));
        self.import
            .update(cx, |page, cx| page.set_amount_rule(rule, cx));
    }

    /// Starts the poll timer: every [`POLL_INTERVAL`] the server is asked
    /// for the change counters.
    fn start_polling(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.poll_timer = repeat_every(POLL_INTERVAL, window, cx, |this, window, cx| {
            this.poll(window, cx);
        });
    }

    /// Asks the server for the change counters (unless a poll or a Sync is
    /// still running) and reloads what changed.
    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ended || !self.sync.begin_poll() {
            return;
        }
        let task = self.backend.versions();
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            let _ = this.update_in(cx, |this, window, cx| {
                this.sync.end_poll();
                this.polled(result, window, cx);
            });
        })
        .detach();
    }

    /// Handles a poll's answer: reload what changed, or report a failure
    /// once per streak.
    fn polled(
        &mut self,
        result: Result<Versions, Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(versions) => {
                if self.tracker.poll_succeeded() {
                    self.clear_poll_error();
                }
                let needs = self.tracker.check(&versions, today());
                if needs.snapshot {
                    self.reload(Reason::Auto, window, cx);
                }
                if needs.settings {
                    self.reload_settings(window, cx);
                }
                cx.notify();
            }
            Err(Failure::SessionEnded) => self.session_ended(cx),
            Err(Failure::Message(message)) => {
                self.poll_failed(messages::sync_check_failed(&message), cx);
            }
        }
    }

    /// Shows a background failure in the status bar for the first failure of
    /// a streak only.
    fn poll_failed(&mut self, message: String, cx: &mut Context<Self>) {
        if self.tracker.poll_failed() {
            self.status = Status::Error(message.clone());
            self.poll_error = Some(message);
            cx.notify();
        }
    }

    /// Clears the status bar if it still shows the poll's error.
    fn clear_poll_error(&mut self) {
        if let Some(message) = self.poll_error.take()
            && self.status == Status::Error(message)
        {
            self.status = Status::Info(String::new());
        }
    }

    /// Reloads the settings and applies them (silently), unless the user's
    /// own change is still being saved: then the next poll tries again.
    fn reload_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.backend.load_settings();
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(loaded) => {
                    if this.saves.is_busy() {
                        return;
                    }
                    let differs = this.settings.read(cx).settings() != &loaded.settings;
                    if differs {
                        this.apply_server_settings(loaded.settings, window, cx);
                    }
                    this.tracker.loaded_settings(loaded.settings_version);
                }
                Err(Failure::SessionEnded) => this.session_ended(cx),
                Err(Failure::Message(message)) => {
                    this.poll_failed(messages::settings_load_failed(&message), cx);
                }
            });
        })
        .detach();
    }

    /// Notes the settings version after this app saved (or restored)
    /// settings, without applying what comes back.
    fn record_settings_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.backend.load_settings();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(loaded)) = task.await {
                let _ = this.update(cx, |this, _| {
                    this.tracker.saved_settings(loaded.settings_version);
                });
            }
        })
        .detach();
    }

    /// Loads fresh data in the background and hands it to every page. A
    /// Sync is skipped while another Sync is still loading.
    fn reload(&mut self, reason: Reason, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ticket) = self.sync.begin(reason) else {
            return;
        };
        let load = self.backend.load();
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(load.await);
            // The update only fails if the window has closed; nothing to do then.
            let _ = this.update_in(cx, |this, window, cx| match result {
                Err(Failure::SessionEnded) => this.session_ended(cx),
                Err(Failure::Message(message)) => this.reloaded(ticket, Err(message), window, cx),
                Ok(data) => this.reloaded(ticket, Ok(data), window, cx),
            });
        })
        .detach();
        // Shows the Sync button as busy.
        cx.notify();
    }

    /// Shows a finished reload: its data (unless newer data is already
    /// shown), its status message, and records the data version it holds.
    fn reloaded(
        &mut self,
        ticket: Ticket,
        result: Result<Snapshot, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let finished = self.sync.finish(ticket, result);
        let report = match finished.report {
            // A poll's failed reload speaks once per streak, like the poll.
            Report::Error(message) if ticket.reason() == Reason::Auto => {
                self.poll_failed(message, cx);
                Report::Keep
            }
            report => report,
        };
        match report {
            Report::Keep => {
                if finished.data.is_some() && matches!(self.status, Status::Info(_)) {
                    self.status = Status::Success("Connected".to_owned());
                }
            }
            Report::Success(message) => self.status = Status::Success(message),
            Report::Error(message) => self.status = Status::Error(message),
        }
        if let Some(data) = finished.data {
            self.tracker.loaded_snapshot(data.data_version, today());
            self.set_data(Rc::new(data), window, cx);
        }
        cx.notify();
    }

    fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        self.summary
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.entry
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.lookahead
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.repeats
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.categories
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.accounts
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.transactions
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.import
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.settings
            .update(cx, |page, cx| page.set_data(data, window, cx));
        cx.notify();
    }

    fn on_page_event(&mut self, event: &PageEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PageEvent::Run(command) => self.run(command.clone(), window, cx),
            PageEvent::Error(message) => {
                self.status = Status::Error(message.clone());
                cx.notify();
            }
            PageEvent::Notice(message) => {
                self.status = Status::Success(message.clone());
                cx.notify();
            }
            PageEvent::GoToPage(page) => {
                self.page = Page::from(*page);
                cx.notify();
            }
        }
    }

    /// Runs a command, reports the result and reloads.
    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.backend.run(command.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = flatten(task.await);
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(outcome) => {
                        this.status = Status::Success(outcome.message());
                        this.command_succeeded(&command, window, cx);
                    }
                    Err(Failure::SessionEnded) => return this.session_ended(cx),
                    Err(Failure::Message(message)) => this.status = Status::Error(message),
                }
                this.reload(Reason::Command, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn command_succeeded(
        &mut self,
        command: &Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.entry
            .update(cx, |page, cx| page.command_succeeded(command, window, cx));
        self.repeats
            .update(cx, |page, cx| page.command_succeeded(command, window, cx));
        self.categories
            .update(cx, |page, cx| page.command_succeeded(command, window, cx));
        self.accounts
            .update(cx, |page, cx| page.command_succeeded(command, window, cx));
        self.transactions
            .update(cx, |page, cx| page.command_succeeded(command, window, cx));
        self.import
            .update(cx, |page, cx| page.command_succeeded(command, window, cx));
    }

    fn active_page(&self) -> AnyElement {
        match self.page {
            Page::Summary => self.summary.clone().into_any_element(),
            Page::Entry => self.entry.clone().into_any_element(),
            Page::Lookahead => self.lookahead.clone().into_any_element(),
            Page::Repeats => self.repeats.clone().into_any_element(),
            Page::Categories => self.categories.clone().into_any_element(),
            Page::Accounts => self.accounts.clone().into_any_element(),
            Page::Transactions => self.transactions.clone().into_any_element(),
            Page::Import => self.import.clone().into_any_element(),
            Page::Settings => self.settings.clone().into_any_element(),
        }
    }

    /// The Sync button, busy while a Sync is loading.
    fn render_sync_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let syncing = self.sync.is_syncing();
        h_flex().h_full().px_2().child(
            Button::new("sync")
                .label(if syncing { "Syncing…" } else { "Sync" })
                .small()
                .outline()
                .disabled(syncing)
                .tooltip("Reload everything from the server")
                .on_click(cx.listener(|this, _, window, cx| this.sync_now(window, cx))),
        )
    }

    fn render_status(&self, cx: &Context<Self>) -> impl IntoElement {
        let (text, color) = match &self.status {
            Status::Info(text) => (text.as_str(), cx.theme().muted_foreground),
            Status::Success(text) => (text.as_str(), success_color(cx)),
            Status::Error(text) => (text.as_str(), cx.theme().danger),
        };
        h_flex()
            .w_full()
            .px_3()
            .py_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().status_bar)
            .text_sm()
            .child(div().text_color(color).child(text.to_owned()))
    }
}

impl EventEmitter<SignedOut> for TxnApp {}

impl EventEmitter<SettingsSaved> for TxnApp {}

impl EventEmitter<DeviceForgotten> for TxnApp {}

/// Collapses a tokio join result and a client result: a lost session
/// becomes [`Failure::SessionEnded`], anything else its message.
fn flatten<T>(
    result: Result<Result<T, ClientError>, tokio::task::JoinError>,
) -> Result<T, Failure> {
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) if error.is_unauthorized() => Err(Failure::SessionEnded),
        Ok(Err(error)) => Err(Failure::Message(error.to_string())),
        Err(error) => Err(Failure::Message(format!("background task failed: {error}"))),
    }
}

/// Forwards a page's [`PageEvent`]s to the root.
fn subscribe_page<P: EventEmitter<PageEvent>>(
    page: &Entity<P>,
    window: &mut Window,
    cx: &mut Context<TxnApp>,
) -> Subscription {
    cx.subscribe_in(page, window, |this, _, event: &PageEvent, window, cx| {
        this.on_page_event(event, window, cx);
    })
}

impl Render for TxnApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                TabBar::new("pages")
                    .selected_index(selected)
                    .children(Page::ALL.iter().map(|page| Tab::new().label(page.label())))
                    .on_click(cx.listener(|this, index: &usize, _, cx| {
                        if let Some(&page) = Page::ALL.get(*index) {
                            this.page = page;
                            cx.notify();
                        }
                    }))
                    .suffix(self.render_sync_button(cx)),
            )
            .child(div().flex_1().min_h_0().child(self.active_page()))
            .child(self.render_status(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod page_labels {
        use super::*;

        #[test]
        fn follow_the_shared_tab_order() {
            let labels: Vec<&str> = Page::ALL.iter().map(|p| p.label()).collect();
            assert_eq!(
                labels,
                [
                    "Summary",
                    "Entry",
                    "Lookahead",
                    "Repeats",
                    "Categories",
                    "Accounts",
                    "Transactions",
                    "Import",
                    "Settings"
                ]
            );
        }

        #[test]
        fn lookahead_sits_between_entry_and_repeats() {
            let at = |page| Page::ALL.iter().position(|p| *p == page);
            assert_eq!(at(Page::Lookahead), at(Page::Entry).map(|i| i + 1));
            assert_eq!(at(Page::Repeats), at(Page::Lookahead).map(|i| i + 1));
        }

        #[test]
        fn start_pages_round_trip() {
            assert!(
                StartPage::ALL
                    .into_iter()
                    .all(|start| StartPage::from(Page::from(start)) == start)
            );
        }

        #[test]
        fn start_pages_follow_the_shared_order() {
            let pages: Vec<Page> = StartPage::ALL.into_iter().map(Page::from).collect();
            assert_eq!(pages, Page::ALL);
        }

        #[test]
        fn labels_match_the_shared_start_page_labels() {
            assert!(
                StartPage::ALL
                    .into_iter()
                    .all(|start| Page::from(start).label() == start.label())
            );
        }

        #[test]
        fn window_opens_on_summary() {
            assert_eq!(Page::default(), Page::Summary);
        }
    }

    mod flatten {
        use super::*;

        #[test]
        fn passes_value_through() {
            assert_eq!(flatten::<u8>(Ok(Ok(3))), Ok(3));
        }

        #[test]
        fn reports_the_client_error_message() {
            let error = ClientError::Server {
                status: 409,
                message: "A category called \"Gas\" already exists".into(),
            };
            assert_eq!(
                flatten::<u8>(Ok(Err(error))),
                Err(Failure::Message(
                    "A category called \"Gas\" already exists".to_owned()
                ))
            );
        }

        #[test]
        fn unauthorized_ends_the_session() {
            assert_eq!(
                flatten::<u8>(Ok(Err(ClientError::Unauthorized))),
                Err(Failure::SessionEnded)
            );
        }

        #[test]
        fn bad_login_is_only_an_error() {
            assert_eq!(
                flatten::<u8>(Ok(Err(ClientError::BadLogin))),
                Err(Failure::Message(txn_core::messages::BAD_LOGIN.to_owned()))
            );
        }
    }
}
