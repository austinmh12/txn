//! The window's root view: tab navigation, the ten pages and the status bar.
//! It runs the pages' commands against the database and reloads afterwards.
//!
//! It also syncs: the Sync button at the right of the tab bar reloads
//! everything straight away, and a timer reloads every few minutes (the
//! "Sync every" setting) so changes saved by the terminal or web app show up.
//! Pages keep their in-progress state across a reload; only their data is
//! replaced. The bookkeeping lives in [`crate::sync_state`].
//!
//! Settings → Sign out stops the timer, closes the connection and emits
//! [`SignedOut`] so the window goes back to the sign-in page.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Task, Window, div,
};
use txn_core::{Snapshot, StoreError};

use crate::backend::Backend;
use crate::command::Command;
use crate::import_draft::DraftStore;
use crate::settings::Settings;
use crate::sync_state::{Reason, Report, SyncState, Ticket};
use crate::ui::PageEvent;
use crate::ui::accounts_page::AccountsPage;
use crate::ui::bills_page::BillsPage;
use crate::ui::categories_page::CategoriesPage;
use crate::ui::countdown::repeat_every;
use crate::ui::details_page::DetailsPage;
use crate::ui::entry_page::EntryPage;
use crate::ui::import_page::ImportPage;
use crate::ui::lookahead_page::LookaheadPage;
use crate::ui::settings_page::{SettingsPage, SignOutRequested, SyncIntervalChanged};
use crate::ui::style::success_color;
use crate::ui::summary_page::SummaryPage;
use crate::ui::transactions_page::TransactionsPage;

/// The pages, in tab order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    /// Start and end balances of a chosen month; the default start page.
    #[default]
    Summary,
    /// Income and debit per category for a month, its year and all time.
    Details,
    /// New transaction form, balances, today's and upcoming transactions.
    Entry,
    /// Tracked accounts' balances for today and the next few days.
    Lookahead,
    /// Recurring bill templates.
    Bills,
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
    pub const ALL: [Self; 10] = [
        Self::Summary,
        Self::Details,
        Self::Entry,
        Self::Lookahead,
        Self::Bills,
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
            Self::Details => "Details",
            Self::Entry => "Entry",
            Self::Lookahead => "Lookahead",
            Self::Bills => "Bills",
            Self::Categories => "Categories",
            Self::Accounts => "Accounts",
            Self::Transactions => "Transactions",
            Self::Import => "Import",
            Self::Settings => "Settings",
        }
    }

    /// Stable lower-case key for the settings file (`start_page = "entry"`).
    pub const fn key(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Details => "details",
            Self::Entry => "entry",
            Self::Lookahead => "lookahead",
            Self::Bills => "bills",
            Self::Categories => "categories",
            Self::Accounts => "accounts",
            Self::Transactions => "transactions",
            Self::Import => "import",
            Self::Settings => "settings",
        }
    }

    /// The page stored under `key` (ignoring case and surrounding spaces);
    /// `None` if unknown.
    pub fn from_key(key: &str) -> Option<Self> {
        let key = key.trim();
        Self::ALL
            .into_iter()
            .find(|page| page.key().eq_ignore_ascii_case(key))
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

/// The user signed out; the connection is closing. Carries the settings as
/// last chosen so the sign-in page keeps the theme and remembered values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedOut(pub Settings);

/// Root view of the signed-in app.
pub struct TxnApp {
    backend: Backend,
    page: Page,
    status: Status,
    summary: Entity<SummaryPage>,
    details: Entity<DetailsPage>,
    entry: Entity<EntryPage>,
    lookahead: Entity<LookaheadPage>,
    bills: Entity<BillsPage>,
    categories: Entity<CategoriesPage>,
    accounts: Entity<AccountsPage>,
    transactions: Entity<TransactionsPage>,
    import: Entity<ImportPage>,
    settings: Entity<SettingsPage>,
    /// Sync interval, whether a Sync is loading, and reload ordering.
    sync: SyncState,
    /// The automatic sync timer; replacing it restarts the countdown.
    auto_sync: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl TxnApp {
    /// Creates the pages, applies the saved `settings` (kept in the file at
    /// `settings_path`), resumes an unfinished import kept at `draft_path`
    /// and starts loading data. `status` is shown in the status bar until
    /// something newer replaces it.
    pub fn new(
        backend: Backend,
        settings: Settings,
        settings_path: Option<PathBuf>,
        draft_path: Option<PathBuf>,
        status: Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let start_page = settings.start_page;
        let sync = SyncState::new(settings.sync_minutes);
        let settings = cx.new(|cx| SettingsPage::new(settings, settings_path, window, cx));
        let summary = cx.new(|cx| SummaryPage::new(window, cx));
        let details = cx.new(|cx| DetailsPage::new(window, cx));
        let entry = cx.new(|cx| EntryPage::new(window, cx));
        let lookahead = cx.new(|cx| LookaheadPage::new(window, cx));
        let bills = cx.new(|cx| BillsPage::new(window, cx));
        let categories = cx.new(|cx| CategoriesPage::new(window, cx));
        let accounts = cx.new(|cx| AccountsPage::new(window, cx));
        let transactions = cx.new(|cx| TransactionsPage::new(window, cx));
        let import = cx.new(|cx| ImportPage::with_drafts(DraftStore::new(draft_path), window, cx));
        let restored = import.update(cx, |page, cx| page.restore_draft(window, cx));
        let subscriptions = vec![
            subscribe_page(&summary, window, cx),
            subscribe_page(&entry, window, cx),
            subscribe_page(&lookahead, window, cx),
            subscribe_page(&bills, window, cx),
            subscribe_page(&categories, window, cx),
            subscribe_page(&accounts, window, cx),
            subscribe_page(&transactions, window, cx),
            subscribe_page(&import, window, cx),
            subscribe_page(&settings, window, cx),
            cx.subscribe_in(
                &settings,
                window,
                |this, _, event: &SyncIntervalChanged, window, cx| {
                    this.sync.set_minutes(event.0);
                    this.restart_auto_sync(window, cx);
                },
            ),
            cx.subscribe_in(&settings, window, |this, _, _: &SignOutRequested, _, cx| {
                this.sign_out(cx);
            }),
        ];
        let mut this = Self {
            backend,
            page: start_page,
            status,
            summary,
            details,
            entry,
            lookahead,
            bills,
            categories,
            accounts,
            transactions,
            import,
            settings,
            sync,
            auto_sync: Task::ready(()),
            _subscriptions: subscriptions,
        };
        // Shown instead of the sign-in status.
        if let Some(event) = restored {
            this.on_page_event(&event, window, cx);
        }
        this.reload(Reason::Startup, window, cx);
        this.restart_auto_sync(window, cx);
        this
    }

    /// Syncs now, unless a Sync is already loading (the Sync button).
    pub fn sync_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload(Reason::Manual, window, cx);
    }

    /// Stops the automatic sync, closes the connection and tells the window
    /// to show the sign-in page.
    fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.auto_sync = Task::ready(());
        // Dropping the handle leaves the close running on tokio.
        drop(self.backend.close());
        let settings = self.settings.read(cx).settings().clone();
        cx.emit(SignedOut(settings));
    }

    /// Starts the countdown to the next automatic sync afresh.
    fn restart_auto_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.auto_sync = repeat_every(self.sync.interval(), window, cx, |this, window, cx| {
            this.reload(Reason::Auto, window, cx);
        });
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
            let _ = this.update_in(cx, |this, window, cx| {
                this.reloaded(ticket, result, window, cx);
            });
        })
        .detach();
        // Shows the Sync button as busy.
        cx.notify();
    }

    /// Shows a finished reload: its data (unless newer data is already
    /// shown), its status message, and restarts the sync countdown.
    fn reloaded(
        &mut self,
        ticket: Ticket,
        result: Result<Snapshot, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let finished = self.sync.finish(ticket, result);
        match finished.report {
            Report::Keep => {
                if finished.data.is_some() && matches!(self.status, Status::Info(_)) {
                    self.status = Status::Success("Connected".to_owned());
                }
            }
            Report::Success(message) => self.status = Status::Success(message),
            Report::Error(message) => self.status = Status::Error(message),
        }
        if finished.restart_countdown {
            self.restart_auto_sync(window, cx);
        }
        if let Some(data) = finished.data {
            self.set_data(Rc::new(data), window, cx);
        }
        cx.notify();
    }

    fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        self.summary
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.details
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.entry
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.lookahead
            .update(cx, |page, cx| page.set_data(Rc::clone(&data), window, cx));
        self.bills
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
                    Err(message) => this.status = Status::Error(message),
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
        self.bills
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
            Page::Details => self.details.clone().into_any_element(),
            Page::Entry => self.entry.clone().into_any_element(),
            Page::Lookahead => self.lookahead.clone().into_any_element(),
            Page::Bills => self.bills.clone().into_any_element(),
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
                .tooltip("Reload everything from the database")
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

/// Collapses a tokio join result and a store result into one message.
fn flatten<T>(result: Result<Result<T, StoreError>, tokio::task::JoinError>) -> Result<T, String> {
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error.to_string()),
        Err(error) => Err(format!("background task failed: {error}")),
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
                    "Details",
                    "Entry",
                    "Lookahead",
                    "Bills",
                    "Categories",
                    "Accounts",
                    "Transactions",
                    "Import",
                    "Settings"
                ]
            );
        }

        #[test]
        fn keys_are_stable_lower_case_names() {
            let keys: Vec<&str> = Page::ALL.iter().map(|p| p.key()).collect();
            assert_eq!(
                keys,
                [
                    "summary",
                    "details",
                    "entry",
                    "lookahead",
                    "bills",
                    "categories",
                    "accounts",
                    "transactions",
                    "import",
                    "settings"
                ]
            );
        }

        #[test]
        fn from_key_round_trips() {
            assert!(
                Page::ALL
                    .into_iter()
                    .all(|page| Page::from_key(page.key()) == Some(page))
            );
        }

        #[test]
        fn from_key_ignores_case_and_spaces() {
            assert_eq!(Page::from_key(" Bills "), Some(Page::Bills));
        }

        #[test]
        fn lookahead_sits_between_entry_and_bills() {
            let at = |page| Page::ALL.iter().position(|p| *p == page);
            assert_eq!(at(Page::Lookahead), at(Page::Entry).map(|i| i + 1));
            assert_eq!(at(Page::Bills), at(Page::Lookahead).map(|i| i + 1));
        }

        #[test]
        fn from_key_reads_lookahead() {
            assert_eq!(Page::from_key("lookahead"), Some(Page::Lookahead));
        }

        #[test]
        fn from_key_rejects_unknown() {
            assert_eq!(Page::from_key("home"), None);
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
        fn reports_store_error_message() {
            let error = StoreError::ProtectedCategory;
            assert_eq!(
                flatten::<u8>(Ok(Err(error))),
                Err(
                    "the \"Other\" and \"Start\" categories cannot be changed or deleted"
                        .to_owned()
                )
            );
        }
    }
}
