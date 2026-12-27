//! Application state and global key routing.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use txn_core::api::RecoveryCodes;
use txn_core::api::{SettingsResponse, Versions};
use txn_core::auto_backup::AutoBackup;
use txn_core::sync::{SyncNeeds, SyncTracker};
use txn_core::{BalanceSheet, Remembered, ServerUrl, Snapshot, StartPage, UserSettings, messages};

use crate::command::{Command, Completion, Outcome, SettingChange};
use crate::draft::DraftStore;
use crate::editor::{EntryEditor, FormEditor};
use crate::help::{self, HelpOverlay};
use crate::pages::accounts::AccountsPage;
use crate::pages::categories::CategoriesPage;
use crate::pages::import::ImportPage;
use crate::pages::lookahead::LookaheadPage;
use crate::pages::repeats::RepeatsPage;
use crate::pages::settings::{SettingsItem, SettingsPage};
use crate::pages::summary::SummaryPage;
use crate::pages::transactions::TransactionsPage;
use crate::reaction::{Confirm, Reaction};
use crate::text;

/// A page of the top navigation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    /// A chosen month's balances, budgets, income and debit per category and year; shown on
    /// launch by default.
    #[default]
    Summary,
    /// New transaction form, balances and today's/upcoming transactions.
    Entry,
    /// Tracked accounts' end-of-day balances for today and the days ahead.
    Lookahead,
    /// Recurring transaction templates.
    Repeats,
    /// Category list.
    Categories,
    /// Per-day account balance grid.
    Accounts,
    /// Filterable, sortable transaction table.
    Transactions,
    /// CSV import.
    Import,
    /// Startup tab, sync interval, password, deleting all data, sign out.
    Settings,
}

impl Page {
    /// Every page in navigation order.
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

    /// Navigation title.
    pub const fn title(self) -> &'static str {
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

    /// Position in [`Page::ALL`].
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }

    /// The next page in navigation order (`forward`) or the previous one,
    /// wrapping around at either end.
    #[must_use]
    pub fn cycled(self, forward: bool) -> Self {
        let len = Self::ALL.len();
        let step = if forward { 1 } else { len - 1 };
        Self::ALL[(self.index() + step) % len]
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

/// The status line message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Message text.
    pub text: String,
    /// Shown in red when `true`, green otherwise.
    pub is_error: bool,
}

impl Status {
    /// A success message.
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
        }
    }

    /// An error message.
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }
}

/// Whole-application state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Visible page.
    pub page: Page,
    /// The current day.
    pub today: NaiveDate,
    /// Data loaded from the store.
    pub data: Snapshot,
    /// Last success or error message.
    pub status: Option<Status>,
    /// Pending yes/no question.
    pub confirm: Option<Confirm>,
    /// The `?` help overlay, while open.
    pub help: Option<HelpOverlay>,
    /// Summary page.
    pub summary: SummaryPage,
    /// Entry page form.
    pub entry: EntryEditor,
    /// Tracked-account balances at the end of today, for the Entry page.
    pub balances: BalanceSheet,
    /// Lookahead page.
    pub lookahead: LookaheadPage,
    /// Repeats page.
    pub repeats: RepeatsPage,
    /// Categories page.
    pub categories: CategoriesPage,
    /// Accounts page.
    pub accounts: AccountsPage,
    /// Transactions page.
    pub transactions: TransactionsPage,
    /// Import page.
    pub import: ImportPage,
    /// Settings page.
    pub settings: SettingsPage,
    /// The user's settings as last loaded from or saved on the server.
    pub preferences: UserSettings,
    /// Server address and username signed in with (shown on the Settings
    /// page); `None` before [`App::with_session`].
    pub session: Option<Remembered>,
    /// The data and settings versions held, and the state of the polling.
    pub sync: SyncTracker,
    /// The error text a failed poll put in the status line, so the next
    /// successful poll can clear it (only if it is still showing).
    poll_error: Option<String>,
    /// Data has been loaded at least once.
    data_loaded: bool,
    /// The Transactions table has already scrolled to today once this
    /// session.
    launch_scrolled: bool,
}

impl App {
    /// An empty app on the Summary page with default settings (see
    /// [`App::with_settings`]); call [`App::complete`] with a
    /// [`Command::Reload`] result to load data.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            page: Page::Summary,
            today,
            data: Snapshot::default(),
            status: None,
            confirm: None,
            help: None,
            summary: SummaryPage::new(today),
            entry: EntryEditor::new(today),
            balances: Snapshot::default().balances_on(today),
            lookahead: LookaheadPage::default(),
            repeats: RepeatsPage::default(),
            categories: CategoriesPage::default(),
            accounts: AccountsPage::default(),
            transactions: TransactionsPage::default(),
            import: ImportPage::default(),
            settings: SettingsPage::default(),
            preferences: UserSettings::default(),
            session: None,
            sync: SyncTracker::new(),
            poll_error: None,
            data_loaded: false,
            launch_scrolled: false,
        }
    }

    /// Records the sign-in as `username` on `server` and says so in the
    /// status line, unless something (such as a restored import or a failed
    /// settings load) already reported there.
    #[must_use]
    pub fn with_session(mut self, server: &ServerUrl, username: &str) -> Self {
        self.session = Some(Remembered {
            server: server.to_string(),
            username: username.to_owned(),
        });
        if self.status.is_none() {
            self.status = Some(Status::info(messages::signed_in(username)));
        }
        self
    }

    /// Applies the user's settings from the server, opening on their
    /// startup tab.
    #[must_use]
    pub fn with_settings(mut self, preferences: UserSettings) -> Self {
        self.page = preferences.start_page.into();
        self.settings.show_pie_slices(preferences.pie_slices);
        self.settings.show_amount_words(&preferences.amount_words);
        self.settings.show_upcoming_days(preferences.upcoming_days);
        self.set_preferences(preferences);
        self
    }

    /// Records that settings at `version` are the ones held (from the first
    /// load), so the first poll doesn't reload them.
    #[must_use]
    pub fn with_settings_version(mut self, version: u64) -> Self {
        self.sync.loaded_settings(version);
        self
    }

    /// Keeps the unfinished import in `store` (`None`: nowhere), restoring
    /// the one saved there and reporting the outcome in the status line.
    #[must_use]
    pub fn with_import_drafts(mut self, store: Option<DraftStore>) -> Self {
        let Some(store) = store else {
            return self;
        };
        match self.import.attach_drafts(store) {
            Ok(None) => {}
            Ok(Some(message)) => self.status = Some(Status::info(message)),
            Err(message) => self.status = Some(Status::error(message)),
        }
        self
    }

    /// Replaces the data and recomputes everything derived from it.
    pub fn set_data(&mut self, data: Snapshot) {
        self.sync.loaded_snapshot(data.data_version, self.today);
        self.data = data;
        self.import.set_profiles(&self.data.import_profiles);
        if let Some(filled) = self.import.set_history(&self.data.transactions) {
            // First data after restoring a draft: add to its status.
            let restored = self.status.take().map(|status| status.text);
            self.status = Some(Status::info(match restored {
                Some(text) => format!("{text}. {filled}"),
                None => filled,
            }));
        }
        self.balances = self.data.balances_on(self.today);
        self.accounts.rebuild(&self.data, self.today);
        self.accounts.refresh_reconcile(&self.data);
        self.summary.clamp(&self.data);
        self.repeats.clamp(self.data.repeats.len());
        self.repeats
            .clamp_suggestions(self.data.repeat_suggestions(self.today).len());
        self.categories.clamp(&self.data);
        if let Some(dialog) = &mut self.categories.budget {
            dialog.clamp(&self.data);
        }
        self.transactions.clamp(&self.data);
        let columns = self.data.accounts.iter().filter(|a| a.tracked).count();
        self.lookahead.column = self.lookahead.column.min(columns.saturating_sub(1));
        self.data_loaded = true;
        self.scroll_to_today_once();
    }

    /// Handles a successful poll of the server's `versions` on `today`
    /// (the local date): ends a failure streak (clearing its error if the
    /// status line still shows it) and says what to reload. A new day moves
    /// [`App::today`] on first, so the reload that follows is for it.
    pub fn poll_succeeded(&mut self, versions: &Versions, today: NaiveDate) -> SyncNeeds {
        if self.sync.poll_succeeded()
            && let Some(error) = self.poll_error.take()
            && self.status.as_ref().is_some_and(|s| s.text == error)
        {
            self.status = None;
        }
        let needs = self.sync.check(versions, today);
        if needs.snapshot {
            self.today = today;
        }
        needs
    }

    /// Handles a failed poll: its error goes to the status line only for the
    /// first failure of a streak.
    pub fn poll_failed(&mut self, message: String) {
        if self.sync.poll_failed() {
            self.status = Some(Status::error(message.clone()));
            self.poll_error = Some(message);
        }
    }

    /// Applies settings loaded from the server (a poll found them changed,
    /// or a manual sync): they become the saved ones and the pie box shows
    /// them, unless the user is on that box (it keeps what they are typing).
    /// Records their version.
    pub fn apply_settings(&mut self, response: SettingsResponse) {
        self.sync.loaded_settings(response.settings_version);
        let on_settings = self.page == Page::Settings;
        if !(on_settings && self.settings.selected == SettingsItem::PieSlices) {
            self.settings.show_pie_slices(response.settings.pie_slices);
        }
        if !(on_settings && self.settings.selected == SettingsItem::AmountWords) {
            self.settings
                .show_amount_words(&response.settings.amount_words);
        }
        if !(on_settings && self.settings.selected == SettingsItem::UpcomingDays) {
            self.settings
                .show_upcoming_days(response.settings.upcoming_days);
        }
        self.set_preferences(response.settings);
    }

    /// Makes `preferences` the saved settings and gives the amount rule they
    /// define to every page that matches descriptions.
    fn set_preferences(&mut self, preferences: UserSettings) {
        let rule = preferences.amount_rule();
        self.transactions.amount_rule.clone_from(&rule);
        self.import.set_amount_rule(&rule);
        self.preferences = preferences;
    }

    /// The first time the Transactions table is shown with loaded data,
    /// selects the row for today (see [`txn_core::launch_row`]). Later shows,
    /// syncs and edits keep the user's position.
    fn scroll_to_today_once(&mut self) {
        if self.launch_scrolled || !self.data_loaded || self.page != Page::Transactions {
            return;
        }
        self.launch_scrolled = true;
        let rows = self.transactions.rows(&self.data);
        if let Some(row) = txn_core::launch_row(&rows, self.today) {
            self.transactions.selected = row;
        }
    }

    /// Handles a key press and returns a command for the event loop, if any.
    ///
    /// Ctrl+C always quits; F12 syncs with the database from anywhere (even
    /// with a question or dialog open, which the sync leaves open); F1–F9 /
    /// Alt+1–9 switch pages; Ctrl+L clears the Entry page form; `q`
    /// quits when the key is not used by the page (e.g. not typing in a
    /// field).
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Command> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(Command::Quit);
        }
        if key.code == SYNC_KEY {
            return Some(Command::Sync);
        }
        if self.confirm.is_some() {
            return self.answer_confirmation(&key);
        }
        if let Some(page) = page_shortcut(&key) {
            self.help = None;
            self.page = page;
            self.scroll_to_today_once();
            return None;
        }
        if self.help.is_some() {
            self.handle_help_key(&key);
            return None;
        }
        if key.code == KeyCode::Char('?') && text::is_plain(&key) && help::can_open(self) {
            self.help = Some(HelpOverlay::default());
            return None;
        }
        let reaction = match self.page {
            Page::Summary => {
                self.summary
                    .handle_key(&key, &self.data, self.today, &self.preferences)
            }
            Page::Entry if is_clear_key(&key) => {
                self.entry.clear(self.today);
                Reaction::Handled
            }
            Page::Entry => match self.entry.handle_key(&key, &self.data) {
                // There is nothing to close on the Entry page.
                Reaction::Cancel => Reaction::Handled,
                other => other,
            },
            Page::Lookahead => {
                let columns = self.data.accounts.iter().filter(|a| a.tracked).count();
                self.lookahead.handle_key(&key, columns)
            }
            Page::Repeats => self.repeats.handle_key(&key, &self.data, self.today),
            Page::Categories => self.categories.handle_key(&key, &self.data, self.today),
            Page::Accounts => self.accounts.handle_key(&key, &self.data, self.today),
            Page::Transactions => self.transactions.handle_key(&key, &self.data),
            Page::Import => self.import.handle_key(&key, &self.data),
            Page::Settings => {
                self.settings
                    .handle_key(&key, &self.preferences, &self.data, self.today)
            }
        };
        match reaction {
            Reaction::Ignored if key.code == KeyCode::Char('q') && key.modifiers.is_empty() => {
                Some(Command::Quit)
            }
            Reaction::Ignored | Reaction::Handled | Reaction::Cancel => None,
            Reaction::Run(command) => Some(command),
            Reaction::Confirm(confirm) => {
                self.confirm = Some(confirm);
                None
            }
            Reaction::Error(message) => {
                self.status = Some(Status::error(message));
                None
            }
            Reaction::Notice(message) => {
                self.status = Some(Status::info(message));
                None
            }
            Reaction::SetStartPage(page) => Some(Command::SaveSettings {
                settings: UserSettings {
                    start_page: page.into(),
                    ..self.preferences.clone()
                },
                change: SettingChange::StartPage(page),
            }),
            Reaction::SetPieSlices(slices) => Some(Command::SaveSettings {
                settings: UserSettings {
                    pie_slices: slices,
                    ..self.preferences.clone()
                },
                change: SettingChange::PieSlices(slices),
            }),
            Reaction::SetAmountWords(words) => Some(Command::SaveSettings {
                settings: UserSettings {
                    amount_words: words.clone(),
                    ..self.preferences.clone()
                },
                change: SettingChange::AmountWords(words),
            }),
            Reaction::SetUpcomingDays(days) => Some(Command::SaveSettings {
                settings: UserSettings {
                    upcoming_days: days,
                    ..self.preferences.clone()
                },
                change: SettingChange::UpcomingDays(days),
            }),
        }
    }

    /// Keys while the help is open: Esc or `?` close it, the arrows scroll
    /// it and every other key is ignored.
    fn handle_help_key(&mut self, key: &KeyEvent) {
        let Some(help) = &mut self.help else {
            return;
        };
        match key.code {
            KeyCode::Esc | KeyCode::Char('?') => self.help = None,
            KeyCode::Up => help.scroll_by(1, true),
            KeyCode::Down => help.scroll_by(1, false),
            KeyCode::PageUp => help.scroll_by(help::PAGE_ROWS, true),
            KeyCode::PageDown => help.scroll_by(help::PAGE_ROWS, false),
            KeyCode::Home => help.scroll_to(false),
            KeyCode::End => help.scroll_to(true),
            _ => {}
        }
    }

    fn answer_confirmation(&mut self, key: &KeyEvent) -> Option<Command> {
        match key.code {
            KeyCode::Char('y' | 'Y') | KeyCode::Enter => self.confirm.take().map(|c| c.command),
            KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                self.confirm = None;
                None
            }
            _ => None,
        }
    }

    /// Applies the result of running `command`: new data (if any) and a
    /// status message on success (closing the form that issued it), or the
    /// error. Saved settings take effect here, once the server has them.
    pub fn complete(&mut self, command: &Command, result: Result<Completion, String>) {
        let completion = match result {
            Ok(completion) => completion,
            Err(message) => {
                self.status = Some(Status::error(message));
                return;
            }
        };
        if let Some(data) = completion.data {
            self.set_data(data);
        }
        if let Some(message) = completion.outcome.message() {
            self.status = Some(Status::info(message));
        }
        match command {
            Command::CreateTransaction(_) | Command::CreateRepeat(_) => {
                self.entry.reset_after_save();
            }
            Command::RenameDescriptions { .. } => self.transactions.rename = None,
            Command::UpdateTransaction(..) | Command::UpdateTransactionWithMatching { .. } => {
                self.transactions.editor = None;
            }
            Command::UpdateRepeat(..) => self.repeats.editor = None,
            Command::CreateCategory(_)
            | Command::RenameCategory(..)
            | Command::SetBudget { .. }
            | Command::SetGroupBudget { .. }
            | Command::SetCategoryGroup { .. }
            | Command::RenameGroup(..) => self.categories.saved(command),
            Command::RenameAccount(..) | Command::MergeAccounts(..) => self.accounts.prompt = None,
            Command::RenameAccounts(_) => self.accounts.rename = None,
            Command::Reconcile { .. } => self.accounts.reconcile = None,
            Command::SetLowBalanceLimit { .. } => self.accounts.low_balance = None,
            Command::ImportTransactions { .. } => {
                if let Err(message) = self.import.imported() {
                    self.status = Some(Status::error(message));
                }
            }
            Command::SaveImportProfile(_) => self.import.profile_saved(&completion.outcome),
            Command::ResetAll { .. } => self.settings.reset_done(),
            Command::BackUp { path } => self.finish_backup(path, &completion.outcome),
            Command::Restore { .. } => self.finish_restore(&completion.outcome),
            Command::LoadUndo => {
                if let Outcome::UndoPoints(points) = completion.outcome {
                    self.settings
                        .open_undo(points, chrono::Local::now().fixed_offset());
                }
            }
            Command::Undo(_) => self.settings.undo_done(),
            Command::LoadAutoBackups => {
                if let Outcome::AutoBackups(backups) = completion.outcome {
                    self.settings.auto_backups_loaded(backups);
                }
            }
            Command::DownloadAutoBackup { backup, path } => {
                self.finish_download(backup, path, &completion.outcome);
            }
            Command::FetchAutoBackup(_) => {
                if let Outcome::AutoBackupFetched(backup) = completion.outcome {
                    self.settings.auto_backup_fetched(*backup, &self.data);
                }
            }
            Command::LoadDevices | Command::SignOutOtherDevices => match completion.outcome {
                Outcome::Devices(devices) | Outcome::OtherDevicesSignedOut { devices, .. } => {
                    self.settings.devices_loaded(devices);
                }
                _ => {}
            },
            Command::LoadTwoFactor
            | Command::StartTwoFactorSetup { .. }
            | Command::EnableTwoFactor { .. }
            | Command::DisableTwoFactor { .. }
            | Command::NewRecoveryCodes { .. }
            | Command::ForgetAllDevices => self.finish_two_factor(completion.outcome),
            Command::ForgetDevice { id, .. } => self.settings.device_forgotten(*id),
            Command::SaveRecoveryCodes { path, codes } => self.finish_saving_codes(path, codes),
            Command::SaveSettings { settings, .. } => {
                self.set_preferences(settings.clone());
                if let Outcome::SettingsSaved(_, Some(version)) = completion.outcome {
                    self.sync.saved_settings(version);
                }
            }
            Command::Sync => {
                if let Outcome::Synced(response) = completion.outcome {
                    self.apply_settings(response);
                }
            }
            Command::ChangePassword(_) => self.settings.password_changed(),
            Command::Quit
            | Command::SignOut
            | Command::Reload
            | Command::DeleteTransaction(_)
            | Command::DeleteRepeat(_)
            | Command::AcceptSuggestion(_)
            | Command::DismissSuggestion(_)
            | Command::DeleteCategory(_)
            | Command::DeleteGroup(_)
            | Command::DeleteImportProfile(_)
            | Command::SetAccountTracked(..)
            | Command::SetAccountsTracked(_) => {}
        }
    }

    /// Applies the answer of a two-factor command to the Settings page.
    fn finish_two_factor(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::TwoFactor(status) => self.settings.two_factor_loaded(status),
            Outcome::TwoFactorSetup(setup) => self.settings.two_factor_setup_started(&setup),
            Outcome::TwoFactorEnabled(codes) => self.settings.two_factor_enabled(codes),
            Outcome::RecoveryCodesReplaced(codes) => self.settings.recovery_codes_replaced(codes),
            Outcome::TwoFactorDisabled => self.settings.two_factor_disabled(),
            Outcome::AllDevicesForgotten => self.settings.all_devices_forgotten(),
            _ => {}
        }
    }

    /// Writes the recovery `codes` to `path` (relative to the current
    /// folder); the prompt closes only when the file was written.
    fn finish_saving_codes(&mut self, path: &str, codes: &RecoveryCodes) {
        let username = self.session.as_ref().map_or("", |s| s.username.as_str());
        let text = messages::recovery_codes_file(username, &codes.recovery_codes);
        if let Err(error) = std::fs::write(path, text) {
            self.status = Some(Status::error(format!("Could not save \"{path}\": {error}")));
            return;
        }
        let name = std::path::Path::new(path)
            .file_name()
            .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned());
        self.settings.recovery_codes_saved();
        self.status = Some(Status::info(txn_core::messages::recovery_codes_saved(
            &name,
        )));
    }

    /// Writes the fetched backup to `path` (relative to the current
    /// folder) and reports it; the Back up… prompt closes only when the
    /// file was written.
    fn finish_backup(&mut self, path: &str, outcome: &Outcome) {
        let Outcome::BackedUp(backup) = outcome else {
            return;
        };
        if let Err(error) = std::fs::write(path, backup.to_json_pretty()) {
            self.status = Some(Status::error(format!("Could not save \"{path}\": {error}")));
            return;
        }
        let name = std::path::Path::new(path)
            .file_name()
            .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned());
        self.settings.backup_done();
        self.status = Some(Status::info(messages::backed_up(&backup.counts(), &name)));
    }

    /// Writes the fetched automatic backup to `path` like
    /// [`finish_backup`](Self::finish_backup), reporting
    /// [`messages::auto_backup_saved`].
    fn finish_download(&mut self, listed: &AutoBackup, path: &str, outcome: &Outcome) {
        let Outcome::BackedUp(backup) = outcome else {
            return;
        };
        if let Err(error) = std::fs::write(path, backup.to_json_pretty()) {
            self.status = Some(Status::error(format!("Could not save \"{path}\": {error}")));
            return;
        }
        let name = std::path::Path::new(path)
            .file_name()
            .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned());
        self.settings.backup_done();
        let taken_on = crate::pages::auto_backups::local_date(listed.created_at);
        self.status = Some(Status::info(messages::auto_backup_saved(taken_on, &name)));
    }

    /// Applies a restore: the restored settings take effect and the dialog
    /// closes.
    fn finish_restore(&mut self, outcome: &Outcome) {
        let Outcome::Restored { settings, .. } = outcome else {
            return;
        };
        self.sync.loaded_settings(settings.settings_version);
        self.set_preferences(settings.settings.clone());
        self.settings.show_pie_slices(settings.settings.pie_slices);
        self.settings
            .show_amount_words(&settings.settings.amount_words);
        self.settings
            .show_upcoming_days(settings.settings.upcoming_days);
        self.settings.restore_done();
    }
}

/// The key that syncs with the database from every page. F11 is left alone
/// because many terminals use it for full screen.
pub const SYNC_KEY: KeyCode = KeyCode::F(12);

/// Ctrl+L, which clears the Entry page form.
fn is_clear_key(key: &KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('l')
}

/// The page selected by F1–F9 or Alt+1–9.
fn page_shortcut(key: &KeyEvent) -> Option<Page> {
    let index = match key.code {
        KeyCode::F(n) => usize::from(n).checked_sub(1)?,
        KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::ALT) => {
            usize::try_from(c.to_digit(10)?.checked_sub(1)?).ok()?
        }
        _ => return None,
    };
    Page::ALL.get(index).copied()
}

#[cfg(test)]
mod tests {
    use txn_core::Money;

    use super::*;
    use crate::command::Outcome;
    use crate::editor::Field;
    use crate::prompt::NamePrompt;
    use crate::test_support::{alt, category, ch, ctrl, data, key, today};

    /// Loaded data, on the Entry page where most key tests start.
    fn loaded() -> App {
        let mut app = App::new(today());
        app.set_data(data());
        app.page = Page::Entry;
        app
    }

    fn completion() -> Completion {
        Completion {
            data: Some(data()),
            outcome: Outcome::Reloaded,
        }
    }

    mod navigation {
        use super::*;

        #[test]
        fn starts_on_summary_page() {
            assert_eq!(App::new(today()).page, Page::Summary);
        }

        #[test]
        fn summary_is_the_first_page() {
            assert_eq!(Page::ALL[0], Page::Summary);
        }

        #[test]
        fn f1_opens_summary() {
            let mut app = loaded();
            app.handle_key(key(KeyCode::F(1)));
            assert_eq!(app.page, Page::Summary);
        }

        #[test]
        fn f2_opens_entry() {
            let mut app = loaded();
            app.page = Page::Summary;
            app.handle_key(key(KeyCode::F(2)));
            assert_eq!(app.page, Page::Entry);
        }

        #[test]
        fn f3_opens_lookahead() {
            let mut app = loaded();
            app.handle_key(key(KeyCode::F(3)));
            assert_eq!(app.page, Page::Lookahead);
        }

        #[test]
        fn alt_3_opens_lookahead() {
            let mut app = loaded();
            app.handle_key(alt('3'));
            assert_eq!(app.page, Page::Lookahead);
        }

        #[test]
        fn f4_opens_repeats() {
            let mut app = loaded();
            app.handle_key(key(KeyCode::F(4)));
            assert_eq!(app.page, Page::Repeats);
        }

        #[test]
        fn alt_7_opens_transactions() {
            let mut app = loaded();
            app.handle_key(alt('7'));
            assert_eq!(app.page, Page::Transactions);
        }

        #[test]
        fn f8_opens_import() {
            let mut app = loaded();
            app.handle_key(key(KeyCode::F(8)));
            assert_eq!(app.page, Page::Import);
        }

        #[test]
        fn f9_opens_settings() {
            let mut app = loaded();
            app.handle_key(key(KeyCode::F(9)));
            assert_eq!(app.page, Page::Settings);
        }

        #[test]
        fn alt_9_opens_settings() {
            let mut app = loaded();
            app.handle_key(alt('9'));
            assert_eq!(app.page, Page::Settings);
        }

        #[test]
        fn alt_0_does_nothing() {
            let mut app = loaded();
            app.handle_key(alt('0'));
            assert_eq!(app.page, Page::Entry);
        }

        #[test]
        fn f10_does_nothing() {
            let mut app = loaded();
            app.handle_key(key(KeyCode::F(10)));
            assert_eq!(app.page, Page::Entry);
        }

        #[test]
        fn settings_is_the_last_page() {
            assert_eq!(Page::ALL.last(), Some(&Page::Settings));
        }

        #[test]
        fn lookahead_comes_between_entry_and_repeats() {
            let at = Page::Lookahead.index();
            assert_eq!(
                (Page::ALL[at - 1], Page::ALL[at + 1]),
                (Page::Entry, Page::Repeats)
            );
        }

        #[test]
        fn f11_does_nothing() {
            let mut app = loaded();
            app.handle_key(key(KeyCode::F(11)));
            assert_eq!(app.page, Page::Entry);
        }

        #[test]
        fn q_on_import_page_is_typed_into_the_path() {
            let mut app = loaded();
            app.page = Page::Import;
            app.handle_key(ch('q'));
            assert_eq!(app.import.path, "q");
        }

        #[test]
        fn arrows_on_summary_change_month() {
            let mut app = loaded();
            app.page = Page::Summary;
            app.handle_key(key(KeyCode::Left));
            assert_eq!(app.summary.picker.month.number(), 10);
        }

        #[test]
        fn month_keys_in_a_table_part_change_the_one_month() {
            let mut app = loaded();
            app.page = Page::Summary;
            app.handle_key(key(KeyCode::Tab));
            app.handle_key(key(KeyCode::Left));
            assert_eq!(app.summary.picker.month.number(), 10);
        }

        #[test]
        fn q_quits_from_a_table_part() {
            let mut app = loaded();
            app.page = Page::Summary;
            app.handle_key(key(KeyCode::Tab));
            assert_eq!(app.handle_key(ch('q')), Some(Command::Quit));
        }

        #[test]
        fn bad_typed_month_is_shown_in_status() {
            let mut app = loaded();
            app.page = Page::Summary;
            app.handle_key(ch('g'));
            app.handle_key(ch('x'));
            app.handle_key(key(KeyCode::Enter));
            assert!(app.status.is_some_and(|s| s.is_error));
        }

        #[test]
        fn key_release_is_ignored() {
            let mut app = loaded();
            app.handle_key(KeyEvent::new_with_kind(
                KeyCode::F(3),
                KeyModifiers::NONE,
                KeyEventKind::Release,
            ));
            assert_eq!(app.page, Page::Entry);
        }
    }

    mod page_order {
        use super::*;

        #[test]
        fn cycling_forward_from_entry_reaches_lookahead() {
            assert_eq!(Page::Entry.cycled(true), Page::Lookahead);
        }

        #[test]
        fn cycling_forward_moves_to_the_next_page() {
            assert_eq!(Page::Summary.cycled(true), Page::Entry);
        }

        #[test]
        fn cycling_forward_wraps_to_the_first_page() {
            assert_eq!(Page::Settings.cycled(true), Page::Summary);
        }

        #[test]
        fn cycling_back_wraps_to_the_last_page() {
            assert_eq!(Page::Summary.cycled(false), Page::Settings);
        }
    }

    mod session {
        use txn_core::{Remembered, messages};

        use super::*;

        fn server() -> ServerUrl {
            ServerUrl::parse("localhost:3000").unwrap()
        }

        #[test]
        fn signing_in_reports_who() {
            let app = App::new(today()).with_session(&server(), "me");
            assert_eq!(app.status, Some(Status::info(messages::signed_in("me"))));
        }

        #[test]
        fn signing_in_keeps_an_earlier_message() {
            let mut app = App::new(today());
            app.status = Some(Status::error("Could not restore the import"));
            let app = app.with_session(&server(), "me");
            assert_eq!(
                app.status,
                Some(Status::error("Could not restore the import"))
            );
        }

        #[test]
        fn session_keeps_server_and_username() {
            let app = App::new(today()).with_session(&server(), "me");
            assert_eq!(
                app.session,
                Some(Remembered {
                    server: "http://localhost:3000".into(),
                    username: "me".into()
                })
            );
        }

        #[test]
        fn s_on_settings_signs_out() {
            let mut app = loaded();
            app.page = Page::Settings;
            assert_eq!(app.handle_key(ch('s')), Some(Command::SignOut));
        }

        #[test]
        fn s_on_entry_is_typed_not_signing_out() {
            let mut app = loaded();
            assert_eq!(app.handle_key(ch('s')), None);
        }
    }

    mod launch_scroll {
        use super::*;
        use crate::test_support::{account, date, transaction};

        fn loaded_on(page: Page) -> App {
            let mut app = App::new(today());
            app.page = page;
            app.set_data(data());
            app
        }

        fn expected_row() -> usize {
            let snapshot = data();
            let app = App::new(today());
            let rows = app.transactions.rows(&snapshot);
            txn_core::launch_row(&rows, today()).unwrap()
        }

        #[test]
        fn fixture_has_today_below_the_top() {
            assert_ne!(expected_row(), 0);
        }

        #[test]
        fn opening_the_page_the_first_time_selects_today() {
            let mut app = loaded_on(Page::Summary);
            app.handle_key(key(KeyCode::F(7)));
            assert_eq!(app.page, Page::Transactions);
            assert_eq!(app.transactions.selected, expected_row());
        }

        #[test]
        fn starting_on_transactions_selects_today_once_data_arrives() {
            assert_eq!(
                loaded_on(Page::Transactions).transactions.selected,
                expected_row()
            );
        }

        #[test]
        fn data_arriving_elsewhere_does_not_use_up_the_scroll() {
            let mut app = App::new(today());
            app.page = Page::Transactions;
            assert_eq!(app.transactions.selected, 0);
            app.set_data(data());
            assert_eq!(app.transactions.selected, expected_row());
        }

        #[test]
        fn a_later_show_keeps_the_position() {
            let mut app = loaded_on(Page::Summary);
            app.handle_key(key(KeyCode::F(7)));
            app.handle_key(key(KeyCode::Up));
            app.handle_key(key(KeyCode::F(1)));
            app.handle_key(key(KeyCode::F(7)));
            assert_eq!(app.transactions.selected, expected_row() - 1);
        }

        #[test]
        fn a_sync_keeps_the_position() {
            let mut app = loaded_on(Page::Transactions);
            app.handle_key(key(KeyCode::Up));
            app.set_data(data());
            assert_eq!(app.transactions.selected, expected_row() - 1);
        }

        #[test]
        fn all_future_rows_stay_at_the_top() {
            let checking = account(1, "Empower Checking", true);
            let grid = account(3, "Nat Grid", false);
            let mut future = data();
            future.transactions = vec![
                transaction(1, date(2026, 12, 1), "Rent", 50_000, &checking, &grid),
                transaction(2, date(2026, 12, 2), "Gas", 5_000, &checking, &grid),
            ];
            let mut app = App::new(today());
            app.page = Page::Transactions;
            app.set_data(future);
            assert_eq!(app.transactions.selected, 0);
        }
    }

    mod startup_tab {
        use super::*;
        use crate::command::{Outcome, SettingChange};

        fn saved(start_page: Page) -> UserSettings {
            UserSettings {
                start_page: start_page.into(),
                ..UserSettings::default()
            }
        }

        /// Settings page with the default settings.
        fn on_settings() -> App {
            let mut app = App::new(today()).with_settings(UserSettings::default());
            app.set_data(data());
            app.page = Page::Settings;
            app
        }

        /// What the server answers to saving settings.
        fn saved_ok(change: SettingChange) -> Completion {
            Completion {
                data: None,
                outcome: Outcome::SettingsSaved(change, None),
            }
        }

        #[test]
        fn every_start_page_maps_to_a_page_and_back() {
            for start in StartPage::ALL {
                assert_eq!(StartPage::from(Page::from(start)), start);
            }
        }

        #[test]
        fn pages_and_start_pages_share_an_order() {
            assert!(
                Page::ALL
                    .iter()
                    .zip(StartPage::ALL)
                    .all(|(&page, start)| StartPage::from(page) == start)
            );
        }

        #[test]
        fn opens_on_the_saved_page() {
            let app = App::new(today()).with_settings(saved(Page::Entry));
            assert_eq!(app.page, Page::Entry);
        }

        #[test]
        fn remembers_the_saved_settings() {
            let app = App::new(today()).with_settings(saved(Page::Repeats));
            assert_eq!(app.preferences, saved(Page::Repeats));
        }

        #[test]
        fn right_arrow_saves_the_next_page() {
            let mut app = on_settings();
            assert_eq!(
                app.handle_key(key(KeyCode::Right)),
                Some(Command::SaveSettings {
                    settings: saved(Page::Entry),
                    change: SettingChange::StartPage(Page::Entry),
                })
            );
        }

        #[test]
        fn left_arrow_wraps_to_the_last_page() {
            let mut app = on_settings();
            assert!(matches!(
                app.handle_key(key(KeyCode::Left)),
                Some(Command::SaveSettings {
                    change: SettingChange::StartPage(Page::Settings),
                    ..
                })
            ));
        }

        #[test]
        fn saving_keeps_theme_and_colours() {
            let mut app = on_settings();
            app.preferences.theme = txn_core::Theme::Dark;
            let Some(Command::SaveSettings { settings, .. }) = app.handle_key(key(KeyCode::Right))
            else {
                panic!("no save");
            };
            assert_eq!(settings.theme, txn_core::Theme::Dark);
        }

        #[test]
        fn change_waits_for_the_server() {
            let mut app = on_settings();
            app.handle_key(key(KeyCode::Right));
            assert_eq!(app.preferences.start_page, StartPage::Summary);
        }

        #[test]
        fn saved_change_takes_effect() {
            let mut app = on_settings();
            let command = app.handle_key(key(KeyCode::Right)).unwrap();
            app.complete(
                &command,
                Ok(saved_ok(SettingChange::StartPage(Page::Entry))),
            );
            assert_eq!(app.preferences.start_page, StartPage::Entry);
        }

        #[test]
        fn saved_change_is_reported_in_status() {
            let mut app = on_settings();
            let command = app.handle_key(key(KeyCode::Right)).unwrap();
            app.complete(
                &command,
                Ok(saved_ok(SettingChange::StartPage(Page::Entry))),
            );
            assert_eq!(app.status, Some(Status::info("Startup tab set to Entry")));
        }

        #[test]
        fn saving_keeps_the_data() {
            let mut app = on_settings();
            let command = app.handle_key(key(KeyCode::Right)).unwrap();
            app.complete(
                &command,
                Ok(saved_ok(SettingChange::StartPage(Page::Entry))),
            );
            assert_eq!(app.data, data());
        }

        #[test]
        fn failed_save_shows_the_error() {
            let mut app = on_settings();
            let command = app.handle_key(key(KeyCode::Right)).unwrap();
            app.complete(&command, Err("Server down".into()));
            assert_eq!(app.status, Some(Status::error("Server down")));
        }

        #[test]
        fn failed_save_keeps_the_old_setting() {
            let mut app = on_settings();
            let command = app.handle_key(key(KeyCode::Right)).unwrap();
            app.complete(&command, Err("Server down".into()));
            assert_eq!(app.preferences.start_page, StartPage::Summary);
        }

        #[test]
        fn change_does_not_leave_the_page() {
            let mut app = on_settings();
            app.handle_key(key(KeyCode::Right));
            assert_eq!(app.page, Page::Settings);
        }
    }

    mod change_password {
        use txn_core::api::PasswordChange;

        use super::*;
        use crate::command::Outcome;

        /// Settings page with the password dialog filled in and submitted.
        fn submitted() -> (App, Command) {
            let mut app = loaded();
            app.page = Page::Settings;
            app.handle_key(ch('p'));
            for (text, tab) in [
                ("old pass", true),
                ("new password", true),
                ("new password", false),
            ] {
                for c in text.chars() {
                    app.handle_key(ch(c));
                }
                if tab {
                    app.handle_key(key(KeyCode::Tab));
                }
            }
            let command = app.handle_key(key(KeyCode::Enter)).unwrap();
            (app, command)
        }

        #[test]
        fn enter_sends_the_change() {
            assert_eq!(
                submitted().1,
                Command::ChangePassword(PasswordChange {
                    current: "old pass".into(),
                    new: "new password".into(),
                })
            );
        }

        #[test]
        fn success_says_so_and_closes_the_dialog() {
            let (mut app, command) = submitted();
            app.complete(
                &command,
                Ok(Completion {
                    data: None,
                    outcome: Outcome::PasswordChanged,
                }),
            );
            assert_eq!(
                (app.status, app.settings.password),
                (Some(Status::info(messages::PASSWORD_CHANGED)), None)
            );
        }

        #[test]
        fn wrong_current_password_keeps_the_dialog_open() {
            let (mut app, command) = submitted();
            app.complete(&command, Err(messages::BAD_LOGIN.into()));
            assert!(app.settings.password.is_some());
        }

        #[test]
        fn q_in_the_dialog_is_typed() {
            let mut app = loaded();
            app.page = Page::Settings;
            app.handle_key(ch('p'));
            assert_eq!(app.handle_key(ch('q')), None);
        }
    }

    mod syncing {
        use txn_core::sync::SYNCED;

        use super::*;
        use crate::reaction::Confirm;

        fn f12() -> KeyEvent {
            key(KeyCode::F(12))
        }

        /// The Entry page with "Gro" typed into the description.
        fn typing_on_entry() -> App {
            let mut app = loaded();
            for c in "Gro".chars() {
                app.handle_key(ch(c));
            }
            app
        }

        #[test]
        fn f12_syncs_from_every_page() {
            for page in Page::ALL {
                let mut app = loaded();
                app.page = page;
                assert_eq!(app.handle_key(f12()), Some(Command::Sync), "{page:?}");
            }
        }

        #[test]
        fn f12_stays_on_the_page() {
            let mut app = loaded();
            app.page = Page::Repeats;
            app.handle_key(f12());
            assert_eq!(app.page, Page::Repeats);
        }

        #[test]
        fn f12_syncs_while_typing_in_a_field() {
            assert_eq!(typing_on_entry().handle_key(f12()), Some(Command::Sync));
        }

        #[test]
        fn f12_is_not_typed_into_the_field() {
            let mut app = typing_on_entry();
            app.handle_key(f12());
            assert_eq!(app.entry.form.memo, "Gro");
        }

        #[test]
        fn f12_syncs_while_typing_lookahead_days() {
            let mut app = loaded();
            app.page = Page::Lookahead;
            app.handle_key(ch('4'));
            assert_eq!(app.handle_key(f12()), Some(Command::Sync));
        }

        #[test]
        fn f12_keeps_the_typed_lookahead_days() {
            let mut app = loaded();
            app.page = Page::Lookahead;
            app.handle_key(ctrl('u'));
            app.handle_key(ch('4'));
            app.handle_key(f12());
            assert_eq!(app.lookahead.input, "4");
        }

        #[test]
        fn f12_syncs_while_typing_the_import_path() {
            let mut app = loaded();
            app.page = Page::Import;
            app.handle_key(ch('b'));
            assert_eq!(app.handle_key(f12()), Some(Command::Sync));
        }

        #[test]
        fn f12_keeps_the_import_path() {
            let mut app = loaded();
            app.page = Page::Import;
            app.handle_key(ch('b'));
            app.handle_key(f12());
            assert_eq!(app.import.path, "b");
        }

        #[test]
        fn f12_syncs_while_confirming() {
            let mut app = loaded();
            app.page = Page::Repeats;
            app.handle_key(ch('d'));
            assert_eq!(app.handle_key(f12()), Some(Command::Sync));
        }

        #[test]
        fn f12_keeps_the_confirmation_open() {
            let mut app = loaded();
            app.page = Page::Repeats;
            app.handle_key(ch('d'));
            app.handle_key(f12());
            assert!(app.confirm.is_some());
        }

        #[test]
        fn f12_syncs_in_the_delete_all_dialog() {
            let mut app = loaded();
            app.page = Page::Settings;
            app.handle_key(ch('d'));
            assert_eq!(app.handle_key(f12()), Some(Command::Sync));
        }

        #[test]
        fn f12_release_is_ignored() {
            let mut app = loaded();
            let release =
                KeyEvent::new_with_kind(KeyCode::F(12), KeyModifiers::NONE, KeyEventKind::Release);
            assert_eq!(app.handle_key(release), None);
        }

        #[test]
        fn manual_sync_reports_synced() {
            let mut app = loaded();
            app.complete(
                &Command::Sync,
                Ok(Completion {
                    data: Some(data()),
                    outcome: Outcome::Synced(SettingsResponse::default()),
                }),
            );
            assert_eq!(app.status, Some(Status::info(SYNCED)));
        }

        #[test]
        fn automatic_sync_keeps_the_status_line() {
            let mut app = loaded();
            app.status = Some(Status::info("Saved repeat"));
            app.complete(&Command::Reload, Ok(completion()));
            assert_eq!(app.status, Some(Status::info("Saved repeat")));
        }

        #[test]
        fn failed_automatic_sync_shows_the_error() {
            let mut app = loaded();
            app.complete(&Command::Reload, Err("connection refused".into()));
            assert_eq!(app.status, Some(Status::error("connection refused")));
        }

        #[test]
        fn failed_manual_sync_shows_the_error() {
            let mut app = loaded();
            app.complete(&Command::Sync, Err("connection refused".into()));
            assert_eq!(app.status, Some(Status::error("connection refused")));
        }

        #[test]
        fn sync_completion_keeps_a_pending_confirmation() {
            let mut app = loaded();
            app.confirm = Some(Confirm {
                message: "Delete?".into(),
                command: Command::CreateCategory("x".into()),
            });
            app.complete(&Command::Sync, Ok(completion()));
            assert!(app.confirm.is_some());
        }
    }

    /// A sync (automatic [`Command::Reload`] or manual [`Command::Sync`])
    /// in the middle of some work must leave that work alone.
    mod sync_keeps_work {
        use super::*;
        use crate::reaction::Confirm;

        /// `app` after an automatic sync bringing back `fresh` data.
        fn synced_with(mut app: App, fresh: Snapshot) -> App {
            app.complete(
                &Command::Reload,
                Ok(Completion {
                    data: Some(fresh),
                    outcome: Outcome::Reloaded,
                }),
            );
            app
        }

        /// `app` after a manual sync bringing back the same data.
        fn synced(mut app: App) -> App {
            app.complete(
                &Command::Sync,
                Ok(Completion {
                    data: Some(data()),
                    outcome: Outcome::Synced(SettingsResponse::default()),
                }),
            );
            app
        }

        /// The data plus one transaction added by another app.
        fn with_new_transaction() -> Snapshot {
            let mut fresh = data();
            let mut added = fresh.transactions[0].clone();
            added.id = txn_core::TransactionId(99);
            added.memo = "From the web".into();
            fresh.transactions.push(added);
            fresh
        }

        /// An app with work in progress on every page.
        fn busy() -> App {
            let mut app = loaded();
            for c in "Gro".chars() {
                app.handle_key(ch(c));
            }
            app.page = Page::Summary;
            app.handle_key(key(KeyCode::Left));
            app.handle_key(key(KeyCode::Tab));
            app.handle_key(ch('a'));
            app.handle_key(ch('s'));
            app.handle_key(key(KeyCode::Down));
            app.page = Page::Lookahead;
            app.handle_key(ctrl('u'));
            app.handle_key(ch('4'));
            app.page = Page::Categories;
            app.handle_key(ch('n'));
            app.handle_key(ch('G'));
            app.page = Page::Repeats;
            app.handle_key(ch('e'));
            app.handle_key(ch('x'));
            app.page = Page::Transactions;
            app.handle_key(key(KeyCode::Down));
            app.handle_key(ch('e'));
            app.page = Page::Import;
            app.import.load_text(
                "bank.csv",
                "Date,Description,Amount
11/3/2026,A,-1
",
            );
            app.import.load_rows();
            app.page = Page::Settings;
            app.handle_key(key(KeyCode::Down));
            app.handle_key(ctrl('u'));
            app.handle_key(ch('9'));
            app.confirm = Some(Confirm {
                message: "Delete?".into(),
                command: Command::CreateCategory("x".into()),
            });
            app.status = Some(Status::info("Working"));
            app
        }

        #[test]
        fn manual_sync_mid_work_reports_synced() {
            assert_eq!(
                synced(busy()).status,
                Some(Status::info(txn_core::sync::SYNCED))
            );
        }

        #[test]
        fn automatic_sync_with_the_same_data_changes_nothing() {
            let app = busy();
            assert_eq!(synced_with(app.clone(), data()), app);
        }

        #[test]
        fn manual_sync_keeps_everything_but_the_status() {
            let app = busy();
            let mut after = synced(app.clone());
            after.status = app.status.clone();
            after.sync = app.sync;
            assert_eq!(after, app);
        }

        #[test]
        fn new_data_shows_up() {
            let app = synced_with(busy(), with_new_transaction());
            assert!(
                app.data
                    .transactions
                    .iter()
                    .any(|t| t.memo == "From the web")
            );
        }

        #[test]
        fn keeps_the_entry_form() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert_eq!(after.entry, before.entry);
        }

        #[test]
        fn keeps_the_transactions_edit_dialog() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert!(
                after.transactions.editor.is_some()
                    && after.transactions.editor == before.transactions.editor
            );
        }

        #[test]
        fn keeps_the_transactions_selection() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert_eq!(after.transactions.selected, before.transactions.selected);
        }

        #[test]
        fn keeps_the_repeat_form() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert!(
                after.repeats.editor.is_some() && after.repeats.editor == before.repeats.editor
            );
        }

        #[test]
        fn keeps_the_category_prompt() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert!(
                after.categories.prompt.is_some()
                    && after.categories.prompt == before.categories.prompt
            );
        }

        #[test]
        fn keeps_the_lookahead_days() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert_eq!(after.lookahead, before.lookahead);
        }

        #[test]
        fn keeps_the_summary_month() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert_eq!(after.summary.picker.month, before.summary.picker.month);
        }

        #[test]
        fn keeps_the_summary_part() {
            // `busy` pressed Tab on the Summary page.
            let after = synced_with(busy(), with_new_transaction());
            assert_eq!(
                after.summary.part,
                crate::pages::summary::SummaryPart::Month
            );
        }

        #[test]
        fn keeps_the_details_view() {
            let after = synced_with(busy(), with_new_transaction());
            assert_eq!(after.summary.view, txn_core::details::DetailsView::Account);
        }

        #[test]
        fn keeps_the_details_row_scope() {
            let after = synced_with(busy(), with_new_transaction());
            assert_eq!(after.summary.scope, txn_core::details::RowScope::All);
        }

        #[test]
        fn keeps_the_table_scroll() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert_eq!(after.summary.scroll, before.summary.scroll);
        }

        #[test]
        fn keeps_the_chart_selection() {
            let mut before = busy();
            before.summary.part = crate::pages::summary::SummaryPart::Balances;
            before.handle_key(ch(' '));
            let after = synced_with(before.clone(), with_new_transaction());
            assert_eq!(after.summary.chart, before.summary.chart);
        }

        #[test]
        fn keeps_the_import_session() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert!(
                after.import.session.is_some()
                    && after.import.session == before.import.session
                    && after.import.file == before.import.file
            );
        }

        #[test]
        fn keeps_the_settings_page() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert_eq!(after.settings, before.settings);
        }

        #[test]
        fn keeps_the_confirmation() {
            let before = busy();
            let after = synced_with(before.clone(), with_new_transaction());
            assert_eq!(after.confirm, before.confirm);
        }

        #[test]
        fn keeps_the_page() {
            let after = synced_with(busy(), with_new_transaction());
            assert_eq!(after.page, Page::Settings);
        }

        #[test]
        fn keeps_the_category_filter() {
            let mut app = loaded();
            app.page = Page::Categories;
            app.handle_key(ch('/'));
            app.handle_key(ch('g'));
            let filter = app.categories.filter.clone();
            assert_eq!(synced_with(app, data()).categories.filter, filter);
        }

        #[test]
        fn clamps_the_transactions_selection_when_rows_disappear() {
            let mut app = loaded();
            app.transactions.selected = 2;
            let mut fewer = data();
            fewer.transactions.truncate(1);
            assert_eq!(synced_with(app, fewer).transactions.selected, 0);
        }

        #[test]
        fn clamps_the_repeats_selection_when_repeats_disappear() {
            let mut app = loaded();
            app.repeats.selected = 1;
            let mut fewer = data();
            fewer.repeats.clear();
            assert_eq!(synced_with(app, fewer).repeats.selected, 0);
        }

        #[test]
        fn clamps_the_lookahead_column_when_accounts_are_untracked() {
            let mut app = loaded();
            app.lookahead.column = 1;
            let mut fewer = data();
            for account in &mut fewer.accounts {
                account.tracked = false;
            }
            assert_eq!(synced_with(app, fewer).lookahead.column, 0);
        }
    }

    mod polling {
        use txn_core::api::{SettingsResponse, Versions};

        use super::*;
        use crate::command::{Outcome, SettingChange};

        fn versions(data: u64, settings: u64) -> Versions {
            Versions { data, settings }
        }

        fn response(pie_slices: u32, version: u64) -> SettingsResponse {
            SettingsResponse {
                settings: UserSettings {
                    pie_slices,
                    ..UserSettings::default()
                },
                settings_version: version,
            }
        }

        /// An app that loaded data version 4 and settings version 2.
        fn loaded_app() -> App {
            let mut app = App::new(today()).with_settings_version(2);
            app.set_data(Snapshot {
                data_version: 4,
                ..data()
            });
            app
        }

        #[test]
        fn same_versions_reload_nothing() {
            let mut app = loaded_app();
            assert_eq!(
                app.poll_succeeded(&versions(4, 2), today()),
                SyncNeeds::default()
            );
        }

        #[test]
        fn new_data_version_asks_for_the_snapshot() {
            let mut app = loaded_app();
            assert_eq!(
                app.poll_succeeded(&versions(5, 2), today()),
                SyncNeeds {
                    snapshot: true,
                    settings: false
                }
            );
        }

        #[test]
        fn new_settings_version_asks_for_the_settings() {
            let mut app = loaded_app();
            assert_eq!(
                app.poll_succeeded(&versions(4, 3), today()),
                SyncNeeds {
                    snapshot: false,
                    settings: true
                }
            );
        }

        #[test]
        fn new_day_asks_for_the_snapshot_and_moves_today() {
            let mut app = loaded_app();
            let tomorrow = today().succ_opt().unwrap();
            let needs = app.poll_succeeded(&versions(4, 2), tomorrow);
            assert_eq!((needs.snapshot, app.today), (true, tomorrow));
        }

        #[test]
        fn reload_records_its_version() {
            let mut app = loaded_app();
            app.complete(
                &Command::Reload,
                Ok(Completion {
                    data: Some(Snapshot {
                        data_version: 5,
                        ..data()
                    }),
                    outcome: Outcome::Reloaded,
                }),
            );
            assert!(!app.poll_succeeded(&versions(5, 2), today()).any());
        }

        #[test]
        fn own_saved_settings_are_not_reloaded() {
            let mut app = loaded_app();
            let command = Command::SaveSettings {
                settings: UserSettings::default(),
                change: SettingChange::PieSlices(5),
            };
            app.complete(
                &command,
                Ok(Completion {
                    data: None,
                    outcome: Outcome::SettingsSaved(SettingChange::PieSlices(5), Some(3)),
                }),
            );
            assert!(!app.poll_succeeded(&versions(4, 3), today()).any());
        }

        #[test]
        fn manual_sync_applies_and_records_the_settings() {
            let mut app = loaded_app();
            app.complete(
                &Command::Sync,
                Ok(Completion {
                    data: Some(data()),
                    outcome: Outcome::Synced(response(3, 9)),
                }),
            );
            assert_eq!(
                (app.preferences.pie_slices, app.settings.pie_input.as_str()),
                (3, "3")
            );
        }

        #[test]
        fn applying_settings_records_their_version() {
            let mut app = loaded_app();
            app.apply_settings(response(3, 9));
            assert!(!app.poll_succeeded(&versions(4, 9), today()).settings);
        }

        #[test]
        fn applied_settings_show_in_the_pie_box() {
            let mut app = loaded_app();
            app.apply_settings(response(3, 9));
            assert_eq!(app.settings.pie_input, "3");
        }

        #[test]
        fn applied_settings_leave_the_pie_box_alone_while_it_is_selected() {
            let mut app = loaded_app();
            app.page = Page::Settings;
            app.handle_key(key(KeyCode::Down));
            app.handle_key(ch('7'));
            app.apply_settings(response(3, 9));
            assert_eq!(
                (app.settings.pie_input.as_str(), app.preferences.pie_slices),
                ("57", 3)
            );
        }

        #[test]
        fn first_failure_shows_its_error() {
            let mut app = loaded_app();
            app.poll_failed("connection refused".into());
            assert_eq!(app.status, Some(Status::error("connection refused")));
        }

        #[test]
        fn later_failures_in_the_streak_stay_quiet() {
            let mut app = loaded_app();
            app.poll_failed("connection refused".into());
            app.status = None;
            app.poll_failed("connection refused".into());
            assert_eq!(app.status, None);
        }

        #[test]
        fn success_clears_the_poll_error() {
            let mut app = loaded_app();
            app.poll_failed("connection refused".into());
            app.poll_succeeded(&versions(4, 2), today());
            assert_eq!(app.status, None);
        }

        #[test]
        fn success_keeps_a_newer_status() {
            let mut app = loaded_app();
            app.poll_failed("connection refused".into());
            app.status = Some(Status::info("Saved"));
            app.poll_succeeded(&versions(4, 2), today());
            assert_eq!(app.status, Some(Status::info("Saved")));
        }

        #[test]
        fn a_new_streak_shows_its_error_again() {
            let mut app = loaded_app();
            app.poll_failed("down".into());
            app.poll_succeeded(&versions(4, 2), today());
            app.poll_failed("down again".into());
            assert_eq!(app.status, Some(Status::error("down again")));
        }
    }

    mod upcoming_days_setting {
        use txn_core::settings::UpcomingDaysError;

        use super::*;
        use crate::command::{Outcome, SettingChange};

        /// "Upcoming Transactions shows the next … days" with `saved`
        /// settings.
        fn on_upcoming_item(saved: UserSettings) -> App {
            let mut app = App::new(today()).with_settings(saved);
            app.set_data(data());
            app.page = Page::Settings;
            app.settings.selected = SettingsItem::UpcomingDays;
            app
        }

        /// Types `text` over the input and presses Enter.
        fn enter(app: &mut App, text: &str) -> Option<Command> {
            app.handle_key(ctrl('u'));
            for c in text.chars() {
                app.handle_key(ch(c));
            }
            app.handle_key(key(KeyCode::Enter))
        }

        fn limited(days: u32) -> UserSettings {
            UserSettings {
                upcoming_days: Some(days),
                ..UserSettings::default()
            }
        }

        #[test]
        fn saved_days_are_shown() {
            let app = App::new(today()).with_settings(limited(30));
            assert_eq!(app.settings.upcoming_input, "30");
        }

        #[test]
        fn no_limit_shows_a_blank_box() {
            let app = App::new(today()).with_settings(UserSettings::default());
            assert_eq!(app.settings.upcoming_input, "");
        }

        #[test]
        fn enter_saves_the_days() {
            let mut app = on_upcoming_item(UserSettings::default());
            assert_eq!(
                enter(&mut app, "30"),
                Some(Command::SaveSettings {
                    settings: limited(30),
                    change: SettingChange::UpcomingDays(Some(30)),
                })
            );
        }

        #[test]
        fn a_blank_box_saves_no_limit() {
            let mut app = on_upcoming_item(limited(30));
            assert_eq!(
                enter(&mut app, ""),
                Some(Command::SaveSettings {
                    settings: UserSettings::default(),
                    change: SettingChange::UpcomingDays(None),
                })
            );
        }

        #[test]
        fn unchanged_value_is_not_saved() {
            let mut app = on_upcoming_item(limited(30));
            assert_eq!(enter(&mut app, "30"), None);
        }

        #[test]
        fn invalid_value_shows_the_error() {
            let mut app = on_upcoming_item(UserSettings::default());
            enter(&mut app, "400");
            assert_eq!(
                app.status,
                Some(Status::error(UpcomingDaysError.to_string()))
            );
        }

        #[test]
        fn esc_puts_back_the_saved_days() {
            let mut app = on_upcoming_item(limited(30));
            app.handle_key(ch('5'));
            app.handle_key(key(KeyCode::Esc));
            assert_eq!(app.settings.upcoming_input, "30");
        }

        #[test]
        fn letters_are_not_typed() {
            let mut app = on_upcoming_item(UserSettings::default());
            app.handle_key(ch('x'));
            assert_eq!(app.settings.upcoming_input, "");
        }

        #[test]
        fn saved_days_take_effect_and_are_reported() {
            let mut app = on_upcoming_item(UserSettings::default());
            let command = enter(&mut app, "7").unwrap();
            app.complete(
                &command,
                Ok(Completion {
                    data: None,
                    outcome: Outcome::SettingsSaved(SettingChange::UpcomingDays(Some(7)), None),
                }),
            );
            assert_eq!(
                (app.preferences.upcoming_days, app.status),
                (
                    Some(7),
                    Some(Status::info(txn_core::messages::upcoming_days_set(Some(7))))
                )
            );
        }

        #[test]
        fn settings_from_another_device_update_the_box() {
            let mut app = App::new(today()).with_settings(UserSettings::default());
            app.apply_settings(SettingsResponse {
                settings: limited(14),
                settings_version: 1,
            });
            assert_eq!(app.settings.upcoming_input, "14");
        }

        #[test]
        fn settings_from_another_device_leave_the_box_being_typed_in() {
            let mut app = on_upcoming_item(UserSettings::default());
            app.handle_key(ch('9'));
            app.apply_settings(SettingsResponse {
                settings: limited(14),
                settings_version: 1,
            });
            assert_eq!(app.settings.upcoming_input, "9");
        }
    }

    mod pie_setting {
        use txn_core::details::PieSlicesError;

        use super::*;
        use crate::command::{Outcome, SettingChange};

        /// Pie item of the Settings page with `saved` settings.
        fn on_pie_item(saved: UserSettings) -> App {
            let mut app = App::new(today()).with_settings(saved);
            app.set_data(data());
            app.page = Page::Settings;
            app.handle_key(key(KeyCode::Down));
            app
        }

        /// Types `text` over the pie input and presses Enter.
        fn enter(app: &mut App, text: &str) -> Option<Command> {
            app.handle_key(ctrl('u'));
            for c in text.chars() {
                app.handle_key(ch(c));
            }
            app.handle_key(key(KeyCode::Enter))
        }

        fn showing(slices: u32) -> UserSettings {
            UserSettings {
                pie_slices: slices,
                ..UserSettings::default()
            }
        }

        #[test]
        fn saved_count_is_shown() {
            let app = App::new(today()).with_settings(showing(3));
            assert_eq!(app.settings.pie_input, "3");
        }

        #[test]
        fn enter_saves_the_whole_settings_with_the_count() {
            let saved = UserSettings {
                start_page: StartPage::Repeats,
                ..UserSettings::default()
            };
            let mut app = on_pie_item(saved.clone());
            assert_eq!(
                enter(&mut app, "3"),
                Some(Command::SaveSettings {
                    settings: UserSettings {
                        pie_slices: 3,
                        ..saved
                    },
                    change: SettingChange::PieSlices(3),
                })
            );
        }

        #[test]
        fn unchanged_value_is_not_saved() {
            let mut app = on_pie_item(UserSettings::default());
            assert_eq!(enter(&mut app, "5"), None);
        }

        #[test]
        fn invalid_value_shows_the_error() {
            let mut app = on_pie_item(UserSettings::default());
            enter(&mut app, "9");
            assert_eq!(app.status, Some(Status::error(PieSlicesError.to_string())));
        }

        #[test]
        fn invalid_value_is_not_saved() {
            let mut app = on_pie_item(UserSettings::default());
            assert_eq!(enter(&mut app, "0"), None);
        }

        #[test]
        fn saved_count_takes_effect_and_is_reported() {
            let mut app = on_pie_item(UserSettings::default());
            let command = enter(&mut app, "3").unwrap();
            app.complete(
                &command,
                Ok(Completion {
                    data: None,
                    outcome: Outcome::SettingsSaved(SettingChange::PieSlices(3), None),
                }),
            );
            assert_eq!(
                (app.preferences.pie_slices, app.status),
                (3, Some(Status::info(txn_core::messages::pie_slices_set(3))))
            );
        }

        #[test]
        fn failed_save_keeps_the_old_count() {
            let mut app = on_pie_item(UserSettings::default());
            let command = enter(&mut app, "3").unwrap();
            app.complete(&command, Err("Server down".into()));
            assert_eq!(app.preferences.pie_slices, 5);
        }
    }

    mod amount_words_setting {
        use txn_core::bulk::AmountRule;

        use super::*;
        use crate::command::{Outcome, SettingChange};

        fn words(list: &[&str]) -> Vec<String> {
            list.iter().map(|w| (*w).to_owned()).collect()
        }

        fn with_words(list: &[&str]) -> UserSettings {
            UserSettings {
                amount_words: words(list),
                ..UserSettings::default()
            }
        }

        /// Amount words item of the Settings page with `saved` settings.
        fn on_item(saved: UserSettings) -> App {
            let mut app = App::new(today()).with_settings(saved);
            app.set_data(data());
            app.page = Page::Settings;
            app.handle_key(key(KeyCode::Down));
            app.handle_key(key(KeyCode::Down));
            app
        }

        /// Types `text` over the input and presses Enter.
        fn enter(app: &mut App, text: &str) -> Option<Command> {
            app.handle_key(ctrl('u'));
            for c in text.chars() {
                app.handle_key(ch(c));
            }
            app.handle_key(key(KeyCode::Enter))
        }

        fn saved_ok(change: SettingChange) -> Completion {
            Completion {
                data: None,
                outcome: Outcome::SettingsSaved(change, None),
            }
        }

        #[test]
        fn saved_words_are_shown() {
            let app = App::new(today()).with_settings(with_words(&["Venmo", "Square"]));
            assert_eq!(app.settings.amount_words_input, "Venmo, Square");
        }

        #[test]
        fn enter_saves_the_whole_settings_with_the_words() {
            let saved = UserSettings {
                pie_slices: 3,
                ..UserSettings::default()
            };
            let mut app = on_item(saved.clone());
            assert_eq!(
                enter(&mut app, "PayPal, Venmo"),
                Some(Command::SaveSettings {
                    settings: UserSettings {
                        amount_words: words(&["PayPal", "Venmo"]),
                        ..saved
                    },
                    change: SettingChange::AmountWords(words(&["PayPal", "Venmo"])),
                })
            );
        }

        #[test]
        fn invalid_words_show_the_error_and_save_nothing() {
            let mut app = on_item(UserSettings::default());
            let long = "x".repeat(41);
            let error = txn_core::bulk::parse_amount_words(&long).unwrap_err();
            assert_eq!(
                (enter(&mut app, &long), app.status),
                (None, Some(Status::error(error.to_string())))
            );
        }

        #[test]
        fn saved_words_take_effect_and_are_reported() {
            let mut app = on_item(UserSettings::default());
            let command = enter(&mut app, "Venmo").unwrap();
            app.complete(
                &command,
                Ok(saved_ok(SettingChange::AmountWords(words(&["Venmo"])))),
            );
            assert_eq!(
                (app.preferences.amount_words, app.status),
                (
                    words(&["Venmo"]),
                    Some(Status::info(txn_core::messages::amount_words_set(&words(
                        &["Venmo"]
                    ))))
                )
            );
        }

        #[test]
        fn failed_save_keeps_the_old_words() {
            let mut app = on_item(UserSettings::default());
            let command = enter(&mut app, "Venmo").unwrap();
            app.complete(&command, Err("Server down".into()));
            assert_eq!(app.preferences.amount_words, words(&["PayPal"]));
        }

        #[test]
        fn saved_words_reach_the_transactions_page_and_import() {
            let mut app = on_item(UserSettings::default());
            let command = enter(&mut app, "Venmo").unwrap();
            app.complete(
                &command,
                Ok(saved_ok(SettingChange::AmountWords(words(&["Venmo"])))),
            );
            let rule = AmountRule::new(&words(&["Venmo"]));
            assert_eq!(
                (&app.transactions.amount_rule, app.import.amount_rule()),
                (&rule, &rule)
            );
        }

        #[test]
        fn launch_settings_reach_the_pages() {
            let app = App::new(today()).with_settings(with_words(&["Square"]));
            let rule = AmountRule::new(&words(&["Square"]));
            assert_eq!(
                (&app.transactions.amount_rule, app.import.amount_rule()),
                (&rule, &rule)
            );
        }

        #[test]
        fn settings_from_another_device_reach_the_pages() {
            let mut app = App::new(today());
            app.apply_settings(SettingsResponse {
                settings: with_words(&["Square"]),
                settings_version: 9,
            });
            assert_eq!(
                app.transactions.amount_rule,
                AmountRule::new(&words(&["Square"]))
            );
        }

        #[test]
        fn settings_from_another_device_leave_the_box_alone_while_it_is_selected() {
            let mut app = on_item(UserSettings::default());
            app.handle_key(ch('x'));
            app.apply_settings(SettingsResponse {
                settings: with_words(&["Square"]),
                settings_version: 9,
            });
            assert_eq!(
                (
                    app.settings.amount_words_input.as_str(),
                    app.preferences.amount_words
                ),
                ("PayPalx", words(&["Square"]))
            );
        }

        #[test]
        fn settings_from_another_device_show_in_the_box_otherwise() {
            let mut app = App::new(today());
            app.apply_settings(SettingsResponse {
                settings: with_words(&["Square"]),
                settings_version: 9,
            });
            assert_eq!(app.settings.amount_words_input, "Square");
        }
    }

    mod quitting {
        use super::*;

        #[test]
        fn ctrl_c_quits_while_typing() {
            assert_eq!(loaded().handle_key(ctrl('c')), Some(Command::Quit));
        }

        #[test]
        fn q_quits_from_summary_page() {
            let mut app = loaded();
            app.page = Page::Summary;
            assert_eq!(app.handle_key(ch('q')), Some(Command::Quit));
        }

        #[test]
        fn q_quits_from_accounts_page() {
            let mut app = loaded();
            app.page = Page::Accounts;
            assert_eq!(app.handle_key(ch('q')), Some(Command::Quit));
        }

        #[test]
        fn q_in_entry_description_is_typed() {
            let mut app = loaded();
            app.handle_key(ch('q'));
            assert_eq!(app.entry.form.memo, "q");
        }

        #[test]
        fn q_in_entry_description_does_not_quit() {
            assert_eq!(loaded().handle_key(ch('q')), None);
        }
    }

    mod page_reactions {
        use super::*;

        #[test]
        fn page_error_is_shown_in_status() {
            let mut app = loaded();
            app.handle_key(ctrl('s'));
            assert!(app.status.is_some_and(|s| s.is_error));
        }

        #[test]
        fn complete_entry_form_returns_save_command() {
            let mut app = loaded();
            app.entry.form.amount = "5".into();
            app.entry.form.from_account = "Empower Checking".into();
            app.entry.form.to_account = "Nat Grid".into();
            assert!(matches!(
                app.handle_key(ctrl('s')),
                Some(Command::CreateTransaction(_))
            ));
        }

        #[test]
        fn esc_on_entry_page_keeps_form() {
            let mut app = loaded();
            app.handle_key(ch('x'));
            app.handle_key(key(KeyCode::Esc));
            assert_eq!(app.entry.form.memo, "x");
        }
    }

    mod confirmation {
        use super::*;

        fn confirming() -> App {
            let mut app = loaded();
            app.page = Page::Repeats;
            app.handle_key(ch('d'));
            app
        }

        #[test]
        fn delete_waits_for_confirmation() {
            let mut app = loaded();
            app.page = Page::Repeats;
            assert_eq!(app.handle_key(ch('d')), None);
        }

        #[test]
        fn delete_opens_confirmation() {
            assert!(confirming().confirm.is_some());
        }

        #[test]
        fn y_runs_confirmed_command() {
            assert_eq!(
                confirming().handle_key(ch('y')),
                Some(Command::DeleteRepeat(crate::test_support::rent_repeat()))
            );
        }

        #[test]
        fn enter_runs_confirmed_command() {
            assert!(confirming().handle_key(key(KeyCode::Enter)).is_some());
        }

        #[test]
        fn answering_closes_confirmation() {
            let mut app = confirming();
            app.handle_key(ch('y'));
            assert_eq!(app.confirm, None);
        }

        #[test]
        fn esc_dismisses_confirmation() {
            let mut app = confirming();
            app.handle_key(key(KeyCode::Esc));
            assert_eq!(app.confirm, None);
        }

        #[test]
        fn n_dismisses_without_command() {
            assert_eq!(confirming().handle_key(ch('n')), None);
        }

        #[test]
        fn q_does_not_quit_while_confirming() {
            assert_eq!(confirming().handle_key(ch('q')), None);
        }

        #[test]
        fn page_keys_are_blocked_while_confirming() {
            let mut app = confirming();
            app.handle_key(key(KeyCode::F(1)));
            assert_eq!(app.page, Page::Repeats);
        }
    }

    mod two_factor {
        use chrono::{TimeZone, Utc};
        use txn_core::DeviceId;
        use txn_core::api::{RememberedDevice, TwoFactorSetup, TwoFactorStatus};
        use txn_core::two_factor::format_secret;

        use super::*;
        use crate::pages::backup::Password;
        use crate::pages::two_factor::Step;

        fn device(id: i64, label: &str, current: bool) -> RememberedDevice {
            let at = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
            RememberedDevice {
                id: DeviceId(id),
                label: label.to_owned(),
                created_at: at,
                last_used_at: at,
                expires_at: at + chrono::Duration::days(30),
                current,
            }
        }

        fn status_on() -> TwoFactorStatus {
            TwoFactorStatus {
                enabled: true,
                recovery_codes_left: 8,
                devices: vec![
                    device(1, "Terminal (txn-tui)", true),
                    device(2, "Firefox", false),
                ],
            }
        }

        #[expect(clippy::unnecessary_wraps, reason = "the shape `App::complete` takes")]
        fn done(outcome: Outcome) -> Result<Completion, String> {
            Ok(Completion {
                data: None,
                outcome,
            })
        }

        fn codes() -> RecoveryCodes {
            RecoveryCodes {
                recovery_codes: vec!["abcd-efgh-jk".into(), "mnpq-rstv-wx".into()],
            }
        }

        /// Settings with the dialog open and `status` loaded.
        fn opened(status: TwoFactorStatus) -> App {
            let mut app = loaded();
            app.page = Page::Settings;
            assert_eq!(app.handle_key(ch('t')), Some(Command::LoadTwoFactor));
            app.complete(&Command::LoadTwoFactor, done(Outcome::TwoFactor(status)));
            app
        }

        fn type_password(app: &mut App, text: &str) {
            for c in text.chars() {
                app.handle_key(ch(c));
            }
        }

        fn setup() -> TwoFactorSetup {
            TwoFactorSetup {
                secret: "JBSWY3DPEHPK3PXP".into(),
                uri: "otpauth://totp/Transactions:me?secret=JBSWY3DPEHPK3PXP&issuer=Transactions"
                    .into(),
            }
        }

        #[test]
        fn t_opens_the_dialog_and_fetches_the_status() {
            let mut app = loaded();
            app.page = Page::Settings;
            app.handle_key(ch('t'));
            assert!(app.settings.two_factor_dialog.is_some());
        }

        #[test]
        fn enter_on_the_item_opens_it_too() {
            let mut app = loaded();
            app.page = Page::Settings;
            app.settings.selected = SettingsItem::TwoFactor;
            assert_eq!(
                app.handle_key(key(KeyCode::Enter)),
                Some(Command::LoadTwoFactor)
            );
        }

        #[test]
        fn the_loaded_status_is_kept() {
            assert_eq!(opened(status_on()).settings.two_factor, Some(status_on()));
        }

        #[test]
        fn q_does_not_quit_from_the_dialog() {
            let mut app = opened(status_on());
            assert_eq!(app.handle_key(ch('q')), None);
        }

        #[test]
        fn esc_closes_the_dialog() {
            let mut app = opened(status_on());
            app.handle_key(key(KeyCode::Esc));
            assert!(app.settings.two_factor_dialog.is_none());
        }

        #[test]
        fn a_failed_load_shows_the_error_and_keeps_the_dialog() {
            let mut app = loaded();
            app.page = Page::Settings;
            app.handle_key(ch('t'));
            app.complete(&Command::LoadTwoFactor, Err("down".into()));
            assert_eq!(
                (app.status, app.settings.two_factor_dialog.is_some()),
                (Some(Status::error("down")), true)
            );
        }

        #[test]
        fn s_then_the_password_starts_the_setup() {
            let mut app = opened(TwoFactorStatus::default());
            app.handle_key(ch('s'));
            type_password(&mut app, "pw");
            assert_eq!(
                app.handle_key(key(KeyCode::Enter)),
                Some(Command::StartTwoFactorSetup {
                    password: Password::new("pw")
                })
            );
        }

        #[test]
        fn the_key_arrives_as_the_setup_step() {
            let mut app = opened(TwoFactorStatus::default());
            app.complete(
                &Command::StartTwoFactorSetup {
                    password: Password::new("pw"),
                },
                done(Outcome::TwoFactorSetup(setup())),
            );
            let Some(Step::Setup(step)) = app.settings.two_factor_dialog.map(|d| d.step) else {
                panic!("not the setup step");
            };
            assert_eq!(step.key, format_secret("JBSWY3DPEHPK3PXP"));
        }

        #[test]
        fn a_wrong_password_keeps_the_password_step() {
            let mut app = opened(status_on());
            app.handle_key(ch('o'));
            type_password(&mut app, "bad");
            app.complete(
                &Command::DisableTwoFactor {
                    password: Password::new("bad"),
                },
                Err(messages::WRONG_PASSWORD.to_owned()),
            );
            assert!(matches!(
                app.settings.two_factor_dialog.map(|d| d.step),
                Some(Step::Password { .. })
            ));
        }

        #[test]
        fn turning_on_shows_the_codes_and_says_so() {
            let mut app = opened(TwoFactorStatus::default());
            app.complete(
                &Command::EnableTwoFactor {
                    code: "123456".into(),
                },
                done(Outcome::TwoFactorEnabled(codes())),
            );
            assert_eq!(
                (
                    app.settings
                        .two_factor_dialog
                        .is_some_and(|d| matches!(d.step, Step::Codes(_))),
                    app.status,
                    app.settings
                        .two_factor
                        .map(|s| (s.enabled, s.recovery_codes_left)),
                ),
                (
                    true,
                    Some(Status::info(messages::TWO_FACTOR_ENABLED)),
                    Some((true, 2))
                )
            );
        }

        #[test]
        fn new_codes_replace_the_old_and_say_so() {
            let mut app = opened(status_on());
            app.complete(
                &Command::NewRecoveryCodes {
                    password: Password::new("pw"),
                },
                done(Outcome::RecoveryCodesReplaced(codes())),
            );
            assert_eq!(
                (
                    app.status,
                    app.settings.two_factor.map(|s| s.recovery_codes_left)
                ),
                (
                    Some(Status::info(messages::RECOVERY_CODES_REPLACED)),
                    Some(2)
                )
            );
        }

        #[test]
        fn turning_off_clears_the_status_and_returns_to_the_list() {
            let mut app = opened(status_on());
            app.complete(
                &Command::DisableTwoFactor {
                    password: Password::new("pw"),
                },
                done(Outcome::TwoFactorDisabled),
            );
            assert_eq!(
                (
                    app.settings.two_factor,
                    app.settings.two_factor_dialog.map(|d| d.step),
                    app.status
                ),
                (
                    Some(TwoFactorStatus::default()),
                    Some(Step::List),
                    Some(Status::info(messages::TWO_FACTOR_DISABLED))
                )
            );
        }

        #[test]
        fn forgetting_a_device_removes_it_and_names_it() {
            let mut app = opened(status_on());
            let command = Command::ForgetDevice {
                id: DeviceId(2),
                label: "Firefox".into(),
                current: false,
            };
            app.complete(&command, done(Outcome::DeviceForgotten("Firefox".into())));
            assert_eq!(
                (app.settings.two_factor.map(|s| s.devices.len()), app.status),
                (
                    Some(1),
                    Some(Status::info(messages::device_forgotten("Firefox")))
                )
            );
        }

        #[test]
        fn forgetting_all_empties_the_list() {
            let mut app = opened(status_on());
            app.complete(
                &Command::ForgetAllDevices,
                done(Outcome::AllDevicesForgotten),
            );
            assert_eq!(
                (app.settings.two_factor.map(|s| s.devices.len()), app.status),
                (Some(0), Some(Status::info(messages::ALL_DEVICES_FORGOTTEN)))
            );
        }

        #[test]
        fn saving_the_codes_writes_the_file_with_the_username() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("codes.txt").to_string_lossy().into_owned();
            let mut app = opened(status_on())
                .with_session(&txn_core::ServerUrl::parse("db.local").unwrap(), "me");
            app.complete(
                &Command::EnableTwoFactor {
                    code: "123456".into(),
                },
                done(Outcome::TwoFactorEnabled(codes())),
            );
            app.complete(
                &Command::SaveRecoveryCodes {
                    path: path.clone(),
                    codes: codes(),
                },
                done(Outcome::RecoveryCodesToSave),
            );
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                messages::recovery_codes_file("me", &codes().recovery_codes)
            );
        }

        #[test]
        fn saving_closes_the_prompt() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("codes.txt").to_string_lossy().into_owned();
            let mut app = opened(status_on());
            app.complete(
                &Command::EnableTwoFactor {
                    code: "123456".into(),
                },
                done(Outcome::TwoFactorEnabled(codes())),
            );
            app.handle_key(ch('s'));
            app.complete(
                &Command::SaveRecoveryCodes {
                    path,
                    codes: codes(),
                },
                done(Outcome::RecoveryCodesToSave),
            );
            assert!(matches!(
                app.settings.two_factor_dialog.map(|d| d.step),
                Some(Step::Codes(crate::pages::two_factor::Codes {
                    save: None,
                    ..
                }))
            ));
        }

        #[test]
        fn an_unwritable_path_reports_an_error_and_keeps_the_prompt() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir
                .path()
                .join("missing")
                .join("codes.txt")
                .to_string_lossy()
                .into_owned();
            let mut app = opened(status_on());
            app.complete(
                &Command::EnableTwoFactor {
                    code: "123456".into(),
                },
                done(Outcome::TwoFactorEnabled(codes())),
            );
            app.handle_key(ch('s'));
            app.complete(
                &Command::SaveRecoveryCodes {
                    path,
                    codes: codes(),
                },
                done(Outcome::RecoveryCodesToSave),
            );
            assert!(
                app.status
                    .is_some_and(|s| s.is_error && s.text.starts_with("Could not save"))
                    && app
                        .settings
                        .two_factor_dialog
                        .is_some_and(|d| matches!(d.step, Step::Codes(c) if c.save.is_some()))
            );
        }
    }

    mod devices {
        use txn_core::api::SignedInDevice;

        use super::*;

        fn device(label: &str, current: bool) -> SignedInDevice {
            SignedInDevice {
                label: label.into(),
                created_at: chrono::DateTime::UNIX_EPOCH,
                last_used_at: chrono::DateTime::UNIX_EPOCH,
                current,
            }
        }

        fn opened() -> App {
            let mut app = loaded();
            app.page = Page::Settings;
            assert_eq!(app.handle_key(ch('v')), Some(Command::LoadDevices));
            app.complete(
                &Command::LoadDevices,
                Ok(Completion {
                    data: None,
                    outcome: Outcome::Devices(vec![device("Here", true), device("There", false)]),
                }),
            );
            app
        }

        #[test]
        fn the_list_fills_the_dialog() {
            let app = opened();
            assert_eq!(
                app.settings
                    .devices
                    .and_then(|d| d.devices)
                    .map(|d| d.len()),
                Some(2)
            );
        }

        #[test]
        fn o_then_y_signs_out_the_others() {
            let mut app = opened();
            app.handle_key(ch('o'));
            assert_eq!(app.handle_key(ch('y')), Some(Command::SignOutOtherDevices));
        }

        #[test]
        fn signing_out_reports_and_shows_the_new_list() {
            let mut app = opened();
            app.complete(
                &Command::SignOutOtherDevices,
                Ok(Completion {
                    data: None,
                    outcome: Outcome::OtherDevicesSignedOut {
                        ended: 1,
                        devices: vec![device("Here", true)],
                    },
                }),
            );
            assert_eq!(
                (
                    app.status,
                    app.settings
                        .devices
                        .and_then(|d| d.devices)
                        .map(|d| d.len())
                ),
                (Some(Status::info(messages::signed_out_others(1))), Some(1))
            );
        }
    }

    mod undo {
        use txn_core::BackupCounts;
        use txn_core::undo::{UndoId, UndoKind, UndoPoint, UndoSummary};

        use super::*;

        fn point() -> UndoPoint {
            UndoPoint {
                id: UndoId(4),
                kind: UndoKind::DeleteCategory,
                label: "Deleted category \"Gas\"".into(),
                created_at: chrono::DateTime::UNIX_EPOCH,
                changes_since: 1,
            }
        }

        fn on_settings() -> App {
            let mut app = loaded();
            app.page = Page::Settings;
            app
        }

        fn listed(points: Vec<UndoPoint>) -> App {
            let mut app = on_settings();
            app.complete(
                &Command::LoadUndo,
                Ok(Completion {
                    data: None,
                    outcome: Outcome::UndoPoints(points),
                }),
            );
            app
        }

        #[test]
        fn u_on_settings_fetches_the_points() {
            assert_eq!(on_settings().handle_key(ch('u')), Some(Command::LoadUndo));
        }

        #[test]
        fn the_list_opens_when_the_points_arrive() {
            assert!(listed(vec![point()]).settings.undo.is_some());
        }

        #[test]
        fn q_does_not_quit_from_the_list() {
            assert_eq!(listed(vec![point()]).handle_key(ch('q')), None);
        }

        #[test]
        fn enter_then_y_runs_the_undo() {
            let mut app = listed(vec![point()]);
            app.handle_key(key(KeyCode::Enter));
            assert_eq!(app.handle_key(ch('y')), Some(Command::Undo(point())));
        }

        #[test]
        fn success_reloads_closes_and_reports() {
            let mut app = listed(vec![point()]);
            app.complete(
                &Command::Undo(point()),
                Ok(Completion {
                    data: Some(data()),
                    outcome: Outcome::Undone(UndoSummary {
                        point: point(),
                        restored: BackupCounts::default(),
                    }),
                }),
            );
            assert_eq!(
                (app.settings.undo, app.status),
                (
                    None,
                    Some(Status::info(txn_core::messages::undone(&point())))
                )
            );
        }

        #[test]
        fn failure_keeps_the_list_open() {
            let mut app = listed(vec![point()]);
            app.complete(&Command::Undo(point()), Err("gone".into()));
            assert_eq!(
                (app.settings.undo.is_some(), app.status),
                (true, Some(Status::error("gone")))
            );
        }
    }

    mod automatic_backups {
        use chrono::Utc;
        use txn_core::auto_backup::{AutoBackup, AutoBackupId};
        use txn_core::{Backup, BackupCounts, UserSettings};

        use super::*;

        fn listed_backup() -> AutoBackup {
            AutoBackup {
                id: AutoBackupId(7),
                created_at: chrono::DateTime::UNIX_EPOCH,
                counts: BackupCounts::default(),
            }
        }

        fn on_settings() -> App {
            let mut app = loaded();
            app.page = Page::Settings;
            app
        }

        /// Settings with the list open and loaded with one backup.
        fn listed() -> App {
            let mut app = on_settings();
            app.handle_key(ch('a'));
            app.complete(
                &Command::LoadAutoBackups,
                Ok(Completion {
                    data: None,
                    outcome: Outcome::AutoBackups(vec![listed_backup()]),
                }),
            );
            app
        }

        fn fetched() -> Outcome {
            Outcome::BackedUp(Box::new(Backup::new(Utc::now(), UserSettings::default())))
        }

        #[test]
        fn a_opens_the_list_and_fetches_it() {
            let mut app = on_settings();
            let command = app.handle_key(ch('a'));
            assert_eq!(
                (command, app.settings.auto_backups.is_some()),
                (Some(Command::LoadAutoBackups), true)
            );
        }

        #[test]
        fn the_list_shows_what_arrived() {
            let app = listed();
            assert_eq!(
                app.settings.auto_backups.and_then(|d| d.backups),
                Some(vec![listed_backup()])
            );
        }

        #[test]
        fn q_does_not_quit_from_the_list() {
            assert_eq!(listed().handle_key(ch('q')), None);
        }

        #[test]
        fn enter_then_enter_downloads_to_the_suggested_file() {
            let mut app = listed();
            app.handle_key(key(KeyCode::Enter));
            let path = txn_core::auto_backup::file_name(
                &listed_backup(),
                crate::pages::auto_backups::local_date,
            );
            assert_eq!(
                app.handle_key(key(KeyCode::Enter)),
                Some(Command::DownloadAutoBackup {
                    backup: listed_backup(),
                    path
                })
            );
        }

        #[test]
        fn the_download_is_written_reported_and_the_prompt_closed() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("a.json").display().to_string();
            let mut app = listed();
            app.handle_key(key(KeyCode::Enter));
            app.complete(
                &Command::DownloadAutoBackup {
                    backup: listed_backup(),
                    path: path.clone(),
                },
                Ok(Completion {
                    data: None,
                    outcome: fetched(),
                }),
            );
            let taken_on = crate::pages::auto_backups::local_date(listed_backup().created_at);
            assert_eq!(
                (
                    std::fs::read_to_string(&path).is_ok(),
                    app.settings.backup.is_none(),
                    app.settings.download,
                    app.status
                ),
                (
                    true,
                    true,
                    None,
                    Some(Status::info(messages::auto_backup_saved(
                        taken_on, "a.json"
                    )))
                )
            );
        }

        #[test]
        fn esc_on_the_prompt_goes_back_to_the_list() {
            let mut app = listed();
            app.handle_key(key(KeyCode::Enter));
            app.handle_key(key(KeyCode::Esc));
            assert_eq!(
                (
                    app.settings.backup.is_none(),
                    app.settings.download,
                    app.settings.auto_backups.is_some()
                ),
                (true, None, true)
            );
        }

        #[test]
        fn r_fetches_it_to_restore() {
            assert_eq!(
                listed().handle_key(ch('r')),
                Some(Command::FetchAutoBackup(listed_backup()))
            );
        }

        #[test]
        fn the_fetched_backup_opens_the_restore_password_dialog() {
            let mut app = listed();
            app.handle_key(ch('r'));
            let backup = Backup::new(Utc::now(), UserSettings::default());
            app.complete(
                &Command::FetchAutoBackup(listed_backup()),
                Ok(Completion {
                    data: None,
                    outcome: Outcome::AutoBackupFetched(Box::new(backup.clone())),
                }),
            );
            for c in "secret".chars() {
                app.handle_key(ch(c));
            }
            let command = app.handle_key(key(KeyCode::Enter));
            assert!(app.settings.auto_backups.is_none());
            assert!(matches!(
                command,
                Some(Command::Restore { backup: sent, .. }) if *sent == backup
            ));
        }

        #[test]
        fn a_failed_fetch_keeps_the_list() {
            let mut app = listed();
            app.complete(
                &Command::FetchAutoBackup(listed_backup()),
                Err("gone".into()),
            );
            assert_eq!(
                (app.settings.auto_backups.is_some(), app.status),
                (true, Some(Status::error("gone")))
            );
        }
    }

    mod reset_all {
        use txn_core::api::DataReset;

        use super::*;
        use crate::pages::backup::Password;

        fn on_settings() -> App {
            let mut app = loaded();
            app.page = Page::Settings;
            app
        }

        /// Settings page with the dialog open and `text` typed as the password.
        fn typed(text: &str) -> App {
            let mut app = on_settings();
            app.handle_key(ch('d'));
            for c in text.chars() {
                app.handle_key(ch(c));
            }
            app
        }

        fn reset_command() -> Command {
            Command::ResetAll {
                password: Password::new("pw"),
            }
        }

        fn reset() -> DataReset {
            DataReset {
                transactions: 3,
                accounts: 3,
                categories: 2,
            }
        }

        /// Only the built-in categories are left.
        fn emptied() -> Snapshot {
            Snapshot {
                categories: vec![category(1, txn_core::OTHER_CATEGORY)],
                ..Snapshot::default()
            }
        }

        fn completed() -> App {
            let mut app = typed("pw");
            app.complete(
                &reset_command(),
                Ok(Completion {
                    data: Some(emptied()),
                    outcome: Outcome::DataReset(reset()),
                }),
            );
            app
        }

        #[test]
        fn q_quits_from_settings_page() {
            assert_eq!(on_settings().handle_key(ch('q')), Some(Command::Quit));
        }

        #[test]
        fn q_in_the_dialog_does_not_quit() {
            assert_eq!(typed("").handle_key(ch('q')), None);
        }

        #[test]
        fn password_and_enter_runs_reset() {
            assert_eq!(
                typed("pw").handle_key(key(KeyCode::Enter)),
                Some(reset_command())
            );
        }

        #[test]
        fn enter_without_a_password_shows_an_error() {
            let mut app = typed("");
            app.handle_key(key(KeyCode::Enter));
            assert!(app.status.is_some_and(|s| s.is_error));
        }

        #[test]
        fn enter_without_a_password_runs_nothing() {
            assert_eq!(typed("").handle_key(key(KeyCode::Enter)), None);
        }

        #[test]
        fn success_empties_every_page() {
            let app = completed();
            assert_eq!(
                (
                    app.data.transactions.len(),
                    app.data.accounts.len(),
                    app.balances.accounts.len(),
                    app.accounts.sheet.accounts.len(),
                ),
                (0, 0, 0, 0)
            );
        }

        #[test]
        fn success_closes_the_dialog() {
            assert_eq!(completed().settings.delete, None);
        }

        #[test]
        fn success_reports_the_counts() {
            assert_eq!(
                completed().status,
                Some(Status::info(
                    "Deleted all data: 3 transactions, 3 accounts and 2 categories"
                ))
            );
        }

        #[test]
        fn wrong_password_shows_the_error_and_keeps_the_dialog() {
            let mut app = typed("pw");
            app.complete(
                &reset_command(),
                Err(txn_core::messages::WRONG_PASSWORD.into()),
            );
            assert_eq!(
                (app.status, app.settings.delete.is_some()),
                (
                    Some(Status::error(txn_core::messages::WRONG_PASSWORD)),
                    true
                )
            );
        }

        #[test]
        fn failure_keeps_the_data() {
            let mut app = typed("pw");
            app.complete(&reset_command(), Err("boom".into()));
            assert_eq!(app.data.transactions.len(), 3);
        }
    }

    mod backup_and_restore {
        use chrono::Utc;
        use txn_core::{Backup, BackupCounts, UserSettings};

        use super::*;
        use crate::pages::backup::Password;

        fn on_settings() -> App {
            let mut app = loaded();
            app.page = Page::Settings;
            app
        }

        /// A backup holding `settings`.
        fn backup(settings: UserSettings) -> Backup {
            Backup::new(Utc::now(), settings)
        }

        /// Backing up to `path` completed with an (empty) backup.
        fn backed_up(app: &mut App, path: &str) {
            app.complete(
                &Command::BackUp { path: path.into() },
                Ok(Completion {
                    data: None,
                    outcome: Outcome::BackedUp(Box::new(backup(UserSettings::default()))),
                }),
            );
        }

        #[test]
        fn b_then_enter_asks_to_back_up_to_the_suggested_file() {
            let mut app = on_settings();
            app.handle_key(ch('b'));
            assert_eq!(
                app.handle_key(key(KeyCode::Enter)),
                Some(Command::BackUp {
                    path: txn_core::backup::suggested_file_name(today())
                })
            );
        }

        #[test]
        fn the_backup_is_written_reported_and_the_prompt_closed() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("b.json").display().to_string();
            let mut app = on_settings();
            app.handle_key(ch('b'));
            backed_up(&mut app, &path);
            let written = std::fs::read_to_string(&path).unwrap();
            assert_eq!(
                (
                    Backup::from_json(&written).is_ok(),
                    app.settings.backup,
                    app.status
                ),
                (
                    true,
                    None,
                    Some(Status::info(txn_core::messages::backed_up(
                        &BackupCounts::default(),
                        "b.json"
                    )))
                )
            );
        }

        #[test]
        fn an_unwritable_path_reports_an_error_and_keeps_the_prompt() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir
                .path()
                .join("missing")
                .join("b.json")
                .display()
                .to_string();
            let mut app = on_settings();
            app.handle_key(ch('b'));
            backed_up(&mut app, &path);
            assert_eq!(
                (
                    app.status.is_some_and(|s| s.is_error),
                    app.settings.backup.is_some()
                ),
                (true, true)
            );
        }

        #[test]
        fn a_failed_fetch_keeps_the_prompt() {
            let mut app = on_settings();
            app.handle_key(ch('b'));
            app.complete(&Command::BackUp { path: "x".into() }, Err("down".into()));
            assert!(app.settings.backup.is_some());
        }

        #[test]
        fn backing_up_first_returns_to_the_delete_dialog() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("b.json").display().to_string();
            let mut app = on_settings();
            app.handle_key(ch('d'));
            app.handle_key(ch('p'));
            app.handle_key(ctrl('b'));
            backed_up(&mut app, &path);
            assert_eq!(
                (
                    app.settings.backup.is_none(),
                    app.settings.delete.map(|d| d.password)
                ),
                (true, Some(Password::new("p")))
            );
        }

        fn restore_command(password: &str) -> Command {
            Command::Restore {
                password: Password::new(password),
                backup: Box::new(backup(UserSettings::default())),
                created_on: today(),
            }
        }

        fn restored(settings: UserSettings) -> Completion {
            let settings = SettingsResponse {
                settings,
                settings_version: 6,
            };
            Completion {
                data: Some(Snapshot::default()),
                outcome: Outcome::Restored {
                    created_on: today(),
                    counts: BackupCounts::default(),
                    settings,
                },
            }
        }

        /// The restore confirmation open for a backup file, `pw` typed.
        fn confirming() -> (tempfile::TempDir, App) {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("b.json");
            std::fs::write(&path, backup(UserSettings::default()).to_json_pretty()).unwrap();
            let mut app = on_settings();
            app.handle_key(ch('r'));
            for c in path.display().to_string().chars() {
                app.handle_key(ch(c));
            }
            app.handle_key(key(KeyCode::Enter));
            app.handle_key(ch('p'));
            (dir, app)
        }

        #[test]
        fn a_chosen_backup_waits_for_the_password() {
            let (_dir, app) = confirming();
            assert!(app.settings.restore.is_some());
        }

        #[test]
        fn enter_sends_the_restore_with_the_password() {
            let (_dir, mut app) = confirming();
            let Some(Command::Restore { password, .. }) = app.handle_key(key(KeyCode::Enter))
            else {
                panic!("expected a restore");
            };
            assert_eq!(password, Password::new("p"));
        }

        #[test]
        fn a_wrong_password_keeps_the_dialog_with_the_message() {
            let (_dir, mut app) = confirming();
            app.complete(
                &restore_command("p"),
                Err(txn_core::messages::WRONG_PASSWORD.into()),
            );
            assert_eq!(
                (app.status, app.settings.restore.is_some()),
                (
                    Some(Status::error(txn_core::messages::WRONG_PASSWORD)),
                    true
                )
            );
        }

        #[test]
        fn success_reports_and_closes_the_dialog() {
            let (_dir, mut app) = confirming();
            app.complete(&restore_command("p"), Ok(restored(UserSettings::default())));
            assert_eq!(
                (app.status, app.settings.restore),
                (
                    Some(Status::info(txn_core::messages::restored(
                        today(),
                        &BackupCounts::default()
                    ))),
                    None
                )
            );
        }

        #[test]
        fn success_applies_the_restored_settings() {
            let (_dir, mut app) = confirming();
            let settings = UserSettings {
                pie_slices: 3,
                ..UserSettings::default()
            };
            app.complete(&restore_command("p"), Ok(restored(settings.clone())));
            assert_eq!(
                (app.preferences, app.settings.pie_input.as_str()),
                (settings, "3")
            );
        }

        #[test]
        fn a_file_that_is_not_a_backup_sends_nothing() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("x.json");
            std::fs::write(&path, "[]").unwrap();
            let mut app = on_settings();
            app.handle_key(ch('r'));
            for c in path.display().to_string().chars() {
                app.handle_key(ch(c));
            }
            assert_eq!(
                (
                    app.handle_key(key(KeyCode::Enter)),
                    app.status.is_some_and(|s| s.is_error)
                ),
                (None, true)
            );
        }
    }

    mod entry_clear {
        use super::*;

        /// The Entry page after typing a description and moving on.
        fn typed_entry() -> App {
            let mut app = loaded();
            for c in "Groceries".chars() {
                app.handle_key(ch(c));
            }
            app.handle_key(key(KeyCode::Tab));
            app
        }

        #[test]
        fn ctrl_l_resets_the_entry_form() {
            let mut app = typed_entry();
            app.handle_key(ctrl('l'));
            assert_eq!(app.entry, EntryEditor::new(today()));
        }

        #[test]
        fn ctrl_l_runs_no_command() {
            assert_eq!(typed_entry().handle_key(ctrl('l')), None);
        }

        #[test]
        fn ctrl_l_resets_the_date_to_today() {
            let mut app = loaded();
            app.entry.focus = Field::Date;
            app.handle_key(ch('+'));
            app.handle_key(ctrl('l'));
            assert_eq!(app.entry.form.date, today());
        }

        #[test]
        fn ctrl_l_does_not_clear_the_transactions_edit_dialog() {
            let mut app = loaded();
            app.page = Page::Transactions;
            app.handle_key(ch('e'));
            let Some(before) = app.transactions.editor.clone() else {
                panic!("e should open the edit dialog");
            };
            let before = Some(before);
            app.handle_key(ctrl('l'));
            assert_eq!(app.transactions.editor, before);
        }
    }

    mod complete {
        use super::*;

        fn draft_command() -> Command {
            let mut app = loaded();
            app.entry.form.amount = "5".into();
            app.entry.form.from_account = "Empower Checking".into();
            app.entry.form.to_account = "Nat Grid".into();
            app.handle_key(ctrl('s')).unwrap()
        }

        #[test]
        fn reload_loads_data_without_message() {
            let mut app = App::new(today());
            app.complete(&Command::Reload, Ok(completion()));
            assert_eq!((app.data.transactions.len(), app.status), (3, None));
        }

        #[test]
        fn rebuilds_accounts_grid() {
            let mut app = App::new(today());
            app.complete(&Command::Reload, Ok(completion()));
            assert_eq!(app.accounts.sheet.accounts.len(), 2);
        }

        #[test]
        fn rebuilds_entry_balances() {
            let mut app = App::new(today());
            app.complete(&Command::Reload, Ok(completion()));
            assert_eq!(app.balances.accounts.len(), 2);
        }

        #[test]
        fn entry_balances_are_as_of_today() {
            let mut app = App::new(today());
            app.complete(&Command::Reload, Ok(completion()));
            assert_eq!(
                app.balances.rows.first().map(|r| r.total),
                Some(Money::from_cents(-20_082))
            );
        }

        #[test]
        fn saved_transaction_clears_entry_form() {
            let mut app = loaded();
            app.entry.form.amount = "5".into();
            app.entry.focus = Field::Save;
            app.complete(&draft_command(), Ok(completion()));
            assert_eq!(app.entry.form.amount, "");
        }

        #[test]
        fn saved_transaction_shows_outcome_message() {
            let mut app = loaded();
            let saved = data().transactions[1].clone();
            app.complete(
                &draft_command(),
                Ok(Completion {
                    data: Some(data()),
                    outcome: Outcome::TransactionCreated(saved),
                }),
            );
            assert_eq!(
                app.status,
                Some(Status::info("Saved transaction \"Nat Grid\" ($200.82)"))
            );
        }

        #[test]
        fn failure_shows_error() {
            let mut app = loaded();
            app.complete(&draft_command(), Err("database error: boom".into()));
            assert_eq!(app.status, Some(Status::error("database error: boom")));
        }

        #[test]
        fn failure_keeps_entry_form() {
            let mut app = loaded();
            app.entry.form.amount = "5".into();
            app.complete(&draft_command(), Err("boom".into()));
            assert_eq!(app.entry.form.amount, "5");
        }

        #[test]
        fn updated_transaction_closes_editor() {
            let mut app = loaded();
            app.page = Page::Transactions;
            app.handle_key(ch('e'));
            let command = app.handle_key(ctrl('s')).unwrap();
            app.complete(&command, Ok(completion()));
            assert_eq!(app.transactions.editor, None);
        }

        #[test]
        fn finished_import_clears_the_file_and_reports_counts() {
            let mut app = loaded();
            app.page = Page::Import;
            app.import.load_text(
                "bank.csv",
                "Date,Description,Amount
11/3/2026,A,-1
",
            );
            app.import.load_rows();
            let command = Command::ImportTransactions {
                batch: txn_core::import::ImportBatch::default(),
                duplicates: 2,
            };
            app.complete(
                &command,
                Ok(Completion {
                    data: Some(data()),
                    outcome: Outcome::Imported {
                        imported: 5,
                        duplicates: 2,
                    },
                }),
            );
            assert_eq!(
                (app.import.session.is_none(), app.status.map(|s| s.text)),
                (
                    true,
                    Some(txn_core::messages::with_undo_hint(
                        "Imported 5 transactions, skipped 2 duplicates"
                    ))
                )
            );
        }

        #[test]
        fn launch_restores_the_unfinished_import() {
            let dir = tempfile::tempdir().unwrap();
            let mut first =
                loaded().with_import_drafts(Some(DraftStore::new(dir.path().to_path_buf())));
            first.page = Page::Import;
            first.import.load_text(
                "bank.csv",
                "Date,Description,Amount
11/3/2026,A,-1
",
            );
            first.handle_key(ctrl('l'));
            let app = loaded().with_import_drafts(Some(DraftStore::new(dir.path().to_path_buf())));
            assert_eq!(
                (app.import.session.is_some(), app.status),
                (
                    true,
                    Some(Status::info(
                        "Restored unfinished import of \"bank.csv\" (1 row)"
                    ))
                )
            );
        }

        #[test]
        fn data_arriving_after_a_restore_adds_what_history_filled() {
            let dir = tempfile::tempdir().unwrap();
            let mut first =
                loaded().with_import_drafts(Some(DraftStore::new(dir.path().to_path_buf())));
            first.page = Page::Import;
            first.import.load_text(
                "bank.csv",
                "Date,Description,Amount
11/3/2026,Rent,-500
",
            );
            first.handle_key(ctrl('l'));
            let mut app = App::new(today())
                .with_import_drafts(Some(DraftStore::new(dir.path().to_path_buf())));
            app.set_data(data());
            assert_eq!(
                app.status.map(|s| s.text),
                Some(
                    "Restored unfinished import of \"bank.csv\" (1 row). \
                     Filled 2 accounts from earlier transactions"
                        .into()
                )
            );
        }

        /// Loaded with one suggestion, on Repeats with the suggestions
        /// focused.
        fn on_suggestions() -> App {
            let mut app = loaded();
            app.set_data(crate::test_support::with_suggestion());
            app.page = Page::Repeats;
            app.handle_key(key(KeyCode::Tab));
            app
        }

        fn suggestion() -> txn_core::RepeatSuggestion {
            crate::test_support::with_suggestion()
                .repeat_suggestions(today())
                .remove(0)
        }

        #[test]
        fn m_on_a_suggestion_sends_accept() {
            assert_eq!(
                on_suggestions().handle_key(ch('m')),
                Some(Command::AcceptSuggestion(suggestion()))
            );
        }

        #[test]
        fn x_on_a_suggestion_sends_dismiss() {
            assert_eq!(
                on_suggestions().handle_key(ch('x')),
                Some(Command::DismissSuggestion(suggestion()))
            );
        }

        #[test]
        fn accepted_suggestion_reloads_and_says_so() {
            let mut app = on_suggestions();
            let command = app.handle_key(ch('m')).unwrap();
            let repeat = crate::test_support::rent_repeat();
            app.complete(
                &command,
                Ok(Completion {
                    data: Some(data()),
                    outcome: Outcome::SuggestionAccepted {
                        repeat: repeat.clone(),
                        attached: 3,
                        created: 12,
                    },
                }),
            );
            assert_eq!(
                (app.repeats.focus, app.status.map(|s| s.text)),
                (
                    crate::pages::repeats::RepeatsFocus::Table,
                    Some(txn_core::messages::suggestion_accepted(&repeat, 3, 12))
                )
            );
        }

        #[test]
        fn dismissed_suggestion_says_so() {
            let mut app = on_suggestions();
            let command = app.handle_key(ch('x')).unwrap();
            app.complete(
                &command,
                Ok(Completion {
                    data: Some(data()),
                    outcome: Outcome::SuggestionDismissed(suggestion()),
                }),
            );
            assert_eq!(
                app.status.map(|s| s.text),
                Some(txn_core::messages::suggestion_dismissed(&suggestion()))
            );
        }

        #[test]
        fn failed_accept_shows_the_error_and_keeps_the_list() {
            let mut app = on_suggestions();
            let command = app.handle_key(ch('m')).unwrap();
            app.complete(&command, Err("Not found".into()));
            assert_eq!(
                (app.repeats.focus, app.status.map(|s| (s.text, s.is_error))),
                (
                    crate::pages::repeats::RepeatsFocus::Suggestions,
                    Some(("Not found".into(), true))
                )
            );
        }

        #[test]
        fn updated_repeat_closes_its_form() {
            let mut app = loaded();
            let mut snapshot = data();
            snapshot.repeats = vec![crate::test_support::rent_repeat()];
            app.set_data(snapshot);
            app.page = Page::Repeats;
            app.handle_key(ch('e'));
            let command = app.handle_key(ctrl('s')).unwrap();
            let repeat = crate::test_support::rent_repeat();
            app.complete(
                &command,
                Ok(Completion {
                    data: None,
                    outcome: Outcome::RepeatUpdated {
                        repeat: repeat.clone(),
                        created: 3,
                    },
                }),
            );
            assert_eq!(
                (app.repeats.editor, app.status.map(|s| s.text)),
                (
                    None,
                    Some(txn_core::messages::with_undo_hint(
                        &txn_core::messages::repeat_updated(&repeat, 3)
                    ))
                )
            );
        }

        #[test]
        fn damaged_draft_is_an_error_at_launch() {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(DraftStore::new(dir.path().to_path_buf()).path(), "{").unwrap();
            let app = loaded().with_import_drafts(Some(DraftStore::new(dir.path().to_path_buf())));
            assert!(app.status.is_some_and(|s| s.is_error));
        }

        #[test]
        fn finished_import_deletes_the_draft() {
            let dir = tempfile::tempdir().unwrap();
            let mut app =
                loaded().with_import_drafts(Some(DraftStore::new(dir.path().to_path_buf())));
            app.page = Page::Import;
            app.import.load_text(
                "bank.csv",
                "Date,Description,Amount
11/3/2026,A,-1
",
            );
            app.handle_key(ctrl('l'));
            let command = Command::ImportTransactions {
                batch: txn_core::import::ImportBatch::default(),
                duplicates: 0,
            };
            app.complete(&command, Ok(completion()));
            assert!(!DraftStore::new(dir.path().to_path_buf()).path().exists());
        }

        #[test]
        fn failed_import_keeps_the_file() {
            let mut app = loaded();
            app.import.load_text(
                "bank.csv",
                "Date,Description,Amount
11/3/2026,A,-1
",
            );
            app.import.load_rows();
            let command = Command::ImportTransactions {
                batch: txn_core::import::ImportBatch::default(),
                duplicates: 0,
            };
            app.complete(&command, Err("boom".into()));
            assert!(app.import.session.is_some());
        }

        #[test]
        fn saved_transaction_refreshes_categories() {
            let mut app = loaded();
            let mut fresh = data();
            fresh.categories.push(category(4, "Brand New"));
            app.complete(
                &draft_command(),
                Ok(Completion {
                    data: Some(fresh),
                    outcome: Outcome::Reloaded,
                }),
            );
            assert!(app.data.categories.iter().any(|c| c.name == "Brand New"));
        }

        #[test]
        fn added_category_closes_prompt() {
            let mut app = loaded();
            app.categories.prompt = Some(NamePrompt::add());
            app.complete(&Command::CreateCategory("Gas".into()), Ok(completion()));
            assert_eq!(app.categories.prompt, None);
        }

        #[test]
        fn failed_category_keeps_prompt() {
            let mut app = loaded();
            app.categories.prompt = Some(NamePrompt::add());
            app.complete(&Command::CreateCategory("Gas".into()), Err("dup".into()));
            assert!(app.categories.prompt.is_some());
        }

        #[test]
        fn deleted_category_reports_moved_transactions() {
            let mut app = loaded();
            let groceries = category(2, "Groceries");
            app.complete(
                &Command::DeleteCategory(groceries.clone()),
                Ok(Completion {
                    data: Some(data()),
                    outcome: Outcome::CategoryDeleted {
                        category: groceries,
                        moved: 2,
                    },
                }),
            );
            assert_eq!(
                app.status.map(|s| s.text),
                Some(txn_core::messages::with_undo_hint(
                    "Deleted category \"Groceries\"; 2 transactions moved to \"Other\""
                ))
            );
        }

        #[test]
        fn deletion_keeps_selection_in_range() {
            let mut app = loaded();
            app.transactions.selected = 2;
            let mut fewer = data();
            let deleted = fewer.transactions.remove(1);
            fewer.transactions.truncate(1);
            app.complete(
                &Command::DeleteTransaction(deleted.clone()),
                Ok(Completion {
                    data: Some(fewer),
                    outcome: Outcome::TransactionDeleted(deleted),
                }),
            );
            assert_eq!(app.transactions.selected, 0);
        }
    }
}
