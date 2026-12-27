//! The app shell: the sign-in page, then navigation, status line, data
//! loading and syncing.
//!
//! [`App`] shows the sign-in page until the user signs in (which also loads
//! their settings), then mounts [`SignedInApp`]; nothing else is loaded and
//! the version poll doesn't run before that. Signing out, or any request
//! answered 401, unmounts it again.
//!
//! The settings (theme, colours, start page, pie count) come from the
//! server; every change on the Settings page is saved back with
//! `PUT /api/settings`.
//!
//! Every load of the `Snapshot` (startup, after a save, the Sync button and
//! a poll that found a change) goes through one `sync` callback. Every 30
//! seconds, while the tab is visible, `GET /api/version` says whether the
//! data or the settings changed elsewhere; the poll pauses while the tab is
//! hidden and runs at once when it is shown again. Pages keep
//! their own state in their components, which stay mounted while the
//! snapshot changes, so a sync never resets a form, filter or open edit.

use std::cell::Cell;
use std::rc::Rc;

use chrono::Local;
use gloo_events::EventListener;
use gloo_timers::callback::Interval;
use txn_core::api::{SettingsResponse, Versions};
use txn_core::bulk::AmountRule;
use txn_core::settings::UserSettings;
use txn_core::sync::POLL_INTERVAL;
use txn_core::{Snapshot, messages};
use wasm_bindgen_futures::spawn_local;
use yew::prelude::*;

use super::Ctx;
use super::accounts::AccountsPage;
use super::categories::CategoriesPage;
use super::entry::EntryPage;
use super::import::{ImportPage, load_draft};
use super::lookahead::LookaheadPage;
use super::repeats::RepeatsPage;
use super::settings::{
    SettingsPage, apply_palette, apply_theme, cache_appearance, forget_legacy_storage, prefers_dark,
};
use super::signin::SignInPage;
use super::summary::SummaryPage;
use super::transactions::TransactionsPage;
use crate::http;
use crate::state::api::{ApiError, ApiRequest};
use crate::state::export::ExportState;
use crate::state::import::{ImportState, draft_storage_key};
use crate::state::lookahead::LookaheadState;
use crate::state::pages::Page;
use crate::state::settings::{SettingsEdit, edited, save_message, saves_quietly};
use crate::state::signin::Screen;
use crate::state::status::Status;
use crate::state::sync::{LoadTracker, SyncKind, VersionTracker, poll_outcome, sync_status};
use crate::state::theme::{Theme, series_palette_css};

/// Sends the whole `settings` to the server, reporting the outcome in the
/// status line (or returning to sign-in if the session ended).
fn save_settings(
    settings: &UserSettings,
    saved: Option<String>,
    notify: Callback<Status>,
    session_lost: Callback<()>,
    on_saved: Callback<()>,
) {
    let request = match ApiRequest::save_settings(settings) {
        Ok(request) => request,
        Err(error) => return notify.emit(Status::error(&error)),
    };
    spawn_local(async move {
        match http::execute(&request).await {
            Ok(()) => {
                if let Some(saved) = saved {
                    notify.emit(Status::success(saved));
                }
                on_saved.emit(());
            }
            Err(error) if error.is_unauthorized() => session_lost.emit(()),
            Err(error) => notify.emit(Status::error(&error)),
        }
    });
}

/// Root component: the sign-in page or the signed-in app.
#[component]
pub fn App() -> Html {
    let screen = use_state(Screen::default);
    // An unfinished import from an earlier visit, read when signing in and
    // restored as it was. The app still opens on the user's startup tab
    // (like desktop and terminal); the status line says it was restored.
    let import = use_state(ImportState::default);
    // The version of the settings loaded when signing in.
    let settings_version = use_state(|| 0_u64);
    use_effect_with((), |()| forget_legacy_storage());

    match &*screen {
        Screen::SignIn { notice } => {
            let on_signed_in = {
                let screen = screen.clone();
                Callback::from(
                    move |(username, loaded, left): (String, SettingsResponse, Option<u32>)| {
                        let (restored, message) = load_draft(&draft_storage_key(&username));
                        import.set(restored);
                        settings_version.set(loaded.settings_version);
                        screen.set(Screen::signed_in(&username, loaded.settings, message, left));
                    },
                )
            };
            html! { <SignInPage notice={notice.clone()} {on_signed_in} /> }
        }
        Screen::App {
            status,
            username,
            settings,
        } => {
            let on_session_lost = {
                let screen = screen.clone();
                Callback::from(move |()| screen.set(Screen::session_lost()))
            };
            let on_signed_out = {
                let screen = screen.clone();
                Callback::from(move |next: Screen| screen.set(next))
            };
            html! {
                <SignedInApp status={status.clone()} username={username.clone()}
                    settings={(*settings).clone()} settings_version={*settings_version}
                    import={(*import).clone()}
                    {on_session_lost} {on_signed_out} />
            }
        }
    }
}

/// Props of [`SignedInApp`].
#[derive(Properties, Clone, PartialEq)]
pub struct SignedInProps {
    /// The first status line message.
    pub status: Status,
    /// The signed-in user's name.
    pub username: AttrValue,
    /// The user's settings as loaded when signing in.
    pub settings: UserSettings,
    /// The version of those settings, for change detection.
    pub settings_version: u64,
    /// The unfinished import restored when signing in.
    pub import: ImportState,
    /// Goes back to the sign-in page saying the session was lost.
    pub on_session_lost: Callback<()>,
    /// Shows the screen after signing out.
    pub on_signed_out: Callback<Screen>,
}

/// The app after signing in.
#[component]
pub fn SignedInApp(props: &SignedInProps) -> Html {
    let import = use_state(|| props.import.clone());
    // Export transactions' From and Until, kept here like the import.
    let export = use_state(ExportState::default);
    // The Lookahead page's Days, kept here so Summary warns for the same window.
    let lookahead = use_state(LookaheadState::default);
    let page = use_state(|| Page::from(props.settings.start_page));
    let draft_key = use_memo(props.username.clone(), |username| {
        AttrValue::from(draft_storage_key(username))
    });
    let data = use_state(|| Rc::new(Snapshot::default()));
    let status = use_state(|| Some(props.status.clone()));
    // Moves on whenever a snapshot loads, so a poll after midnight sees a new day.
    let today_state = use_state(|| Local::now().date_naive());
    let today = *today_state;
    // Whether the Transactions table already scrolled to today; per sign-in.
    let launch_scrolled = use_memo((), |()| Cell::new(false));
    let palette = use_memo((), |()| series_palette_css());
    // `current` is the source of truth for edits (read synchronously, so
    // two quick changes both land); `settings` is its copy for rendering.
    let current = use_mut_ref(|| props.settings.clone());
    let settings = use_state(|| props.settings.clone());
    // The "match the amount too" rule; rebuilt only when the user's words change.
    let rule = use_memo(settings.amount_words.clone(), |words| {
        Rc::new(AmountRule::new(words))
    });

    // What the status line shows, readable synchronously: a poll clears its
    // own error only if nothing else has replaced it.
    let shown = use_mut_ref(|| Some(props.status.clone()));
    let notify = {
        let (status, shown) = (status.clone(), shown.clone());
        Callback::from(move |message: Status| {
            *shown.borrow_mut() = Some(message.clone());
            status.set(Some(message));
        })
    };
    // The load tracker is the source of truth for loads in flight (read
    // synchronously, so a double click can't start two syncs); `tracked` is
    // its copy for rendering.
    let tracker = use_mut_ref(LoadTracker::default);
    let tracked = use_state(LoadTracker::default);
    // The data and settings versions held, for the poll.
    let versions = use_mut_ref(|| {
        let mut held = VersionTracker::new();
        held.loaded_settings(props.settings_version);
        held
    });
    let session_lost = props.on_session_lost.clone();
    // Loads the settings. `apply` shows them (another device changed them,
    // or a restore); otherwise only the version is recorded, after this
    // app's own save, so that save isn't mistaken for another device's.
    let fetch_settings = {
        let (current, settings, versions) = (current.clone(), settings.clone(), versions.clone());
        let (notify, session_lost) = (notify.clone(), session_lost.clone());
        Callback::from(move |apply: bool| {
            let (current, settings, versions) =
                (current.clone(), settings.clone(), versions.clone());
            let (notify, session_lost) = (notify.clone(), session_lost.clone());
            spawn_local(async move {
                match http::fetch_json::<SettingsResponse>(&ApiRequest::settings()).await {
                    Ok(loaded) => {
                        if apply {
                            versions
                                .borrow_mut()
                                .loaded_settings(loaded.settings_version);
                            *current.borrow_mut() = loaded.settings.clone();
                            settings.set(loaded.settings);
                        } else {
                            versions
                                .borrow_mut()
                                .saved_settings(loaded.settings_version);
                        }
                    }
                    Err(error) if error.is_unauthorized() => session_lost.emit(()),
                    Err(error) => notify.emit(Status::error(&messages::settings_load_failed(
                        &error.to_string(),
                    ))),
                }
            });
        })
    };
    let sync = {
        let data = data.clone();
        let notify = notify.clone();
        let tracked = tracked.clone();
        let session_lost = session_lost.clone();
        let versions = versions.clone();
        let fetch_settings = fetch_settings.clone();
        Callback::from(move |kind: SyncKind| {
            let Some(ticket) = tracker.borrow_mut().begin(kind) else {
                return;
            };
            tracked.set(*tracker.borrow());
            // The Sync button reloads the settings too.
            if kind == SyncKind::Manual {
                fetch_settings.emit(true);
            }
            let (data, notify, tracker, tracked, session_lost) = (
                data.clone(),
                notify.clone(),
                tracker.clone(),
                tracked.clone(),
                session_lost.clone(),
            );
            let (versions, today_state) = (versions.clone(), today_state.clone());
            spawn_local(async move {
                let loaded = http::load_snapshot().await;
                let newest = tracker.borrow_mut().finish(ticket);
                tracked.set(*tracker.borrow());
                if loaded.as_ref().is_err_and(ApiError::is_unauthorized) {
                    session_lost.emit(());
                    return;
                }
                let result = loaded.map(|snapshot| {
                    // A slower, older load must not replace newer data.
                    if newest {
                        let today = Local::now().date_naive();
                        versions
                            .borrow_mut()
                            .loaded_snapshot(snapshot.data_version, today);
                        today_state.set(today);
                        data.set(Rc::new(snapshot));
                    }
                });
                if let Some(message) = sync_status(kind, result.as_ref().copied()) {
                    notify.emit(message);
                }
            });
        })
    };
    let reload = sync.reform(|()| SyncKind::AfterSave);
    let on_sign_out = {
        let notify = notify.clone();
        let on_signed_out = props.on_signed_out.clone();
        Callback::from(move |()| {
            let (notify, on_signed_out) = (notify.clone(), on_signed_out.clone());
            spawn_local(async move {
                let result = http::execute(&ApiRequest::sign_out()).await;
                match Screen::after_sign_out(result.as_ref().copied()) {
                    Ok(next) => on_signed_out.emit(next),
                    Err(message) => notify.emit(message),
                }
            });
        })
    };
    {
        // The first load is silent on success, like a poll's reload.
        let sync = sync.clone();
        use_effect_with((), move |()| sync.emit(SyncKind::Auto));
    }
    // Asks the server which versions it holds and reloads what changed.
    let poll = {
        let (sync, fetch_settings) = (sync.clone(), fetch_settings.clone());
        let (notify, session_lost) = (notify.clone(), session_lost.clone());
        let status = status.clone();
        let poll_error = use_mut_ref(|| None::<Status>);
        let in_flight = use_mut_ref(|| false);
        Callback::from(move |()| {
            if in_flight.replace(true) {
                return;
            }
            let (sync, fetch_settings) = (sync.clone(), fetch_settings.clone());
            let (notify, session_lost, versions) =
                (notify.clone(), session_lost.clone(), versions.clone());
            let (status, shown) = (status.clone(), shown.clone());
            let (poll_error, in_flight) = (poll_error.clone(), in_flight.clone());
            spawn_local(async move {
                let result = http::fetch_json::<Versions>(&ApiRequest::versions()).await;
                let today = Local::now().date_naive();
                let outcome = poll_outcome(&mut versions.borrow_mut(), result.as_ref(), today);
                in_flight.replace(false);
                if outcome.session_lost {
                    session_lost.emit(());
                    return;
                }
                if outcome.clear_error {
                    let ours = poll_error.borrow_mut().take();
                    if ours.is_some() && *shown.borrow() == ours {
                        *shown.borrow_mut() = None;
                        status.set(None);
                    }
                }
                if let Some(message) = outcome.show {
                    *poll_error.borrow_mut() = Some(message.clone());
                    notify.emit(message);
                }
                if outcome.needs.snapshot {
                    sync.emit(SyncKind::Auto);
                }
                if outcome.needs.settings {
                    fetch_settings.emit(true);
                }
            });
        })
    };
    // Whether the tab is showing; polling pauses while it is hidden.
    let visible = use_state(tab_visible);
    {
        let visible = visible.clone();
        use_effect_with((), move |()| {
            let listener = web_sys::window()
                .and_then(|window| window.document())
                .map(|document| {
                    EventListener::new(&document, "visibilitychange", move |_| {
                        visible.set(tab_visible());
                    })
                });
            move || drop(listener)
        });
    }
    {
        // Polls every POLL_INTERVAL while visible, and at once when the tab
        // comes back (not on the first mount: the first load is running).
        let first = use_mut_ref(|| true);
        use_effect_with(*visible, move |&visible| {
            let interval = visible.then(|| {
                if !first.replace(false) {
                    poll.emit(());
                }
                let millis = u32::try_from(POLL_INTERVAL.as_millis()).unwrap_or(u32::MAX);
                Interval::new(millis, move || poll.emit(()))
            });
            first.replace(false);
            move || drop(interval)
        });
    }
    // History fills the import's blank accounts and is not kept in the
    // draft, so a restored import gets it with the first real load and
    // every later load refreshes it. The restored import says how many
    // accounts it filled, once.
    let announce_history = use_mut_ref(|| props.import.session.is_some());
    {
        let import = import.clone();
        let notify = notify.clone();
        use_effect_with(((*data).clone(), (*rule).clone()), move |(data, rule)| {
            let mut next = (*import).clone();
            let profiles_changed = next.profiles != data.import_profiles;
            next.set_profiles(&data.import_profiles);
            let message = next.refresh_history(&data.transactions, rule);
            if next.session.is_some() || profiles_changed {
                import.set(next);
            }
            if !data.transactions.is_empty()
                && announce_history.replace(false)
                && let Some(message) = message
            {
                notify.emit(Status::success(message));
            }
        });
    }
    // After a restore replaced the settings on the server: load and apply them.
    let on_restored = fetch_settings.reform(|()| true);
    // Applies a change for this page; `save` also sends it to the server.
    let change = {
        let settings = settings.clone();
        let notify = notify.clone();
        let session_lost = session_lost.clone();
        let record_saved = fetch_settings.reform(|()| false);
        move |save: bool| {
            let (current, settings, notify, session_lost, record_saved) = (
                current.clone(),
                settings.clone(),
                notify.clone(),
                session_lost.clone(),
                record_saved.clone(),
            );
            Callback::from(move |edit: SettingsEdit| {
                let message = (!saves_quietly(&edit)).then(|| save_message(&edit));
                let next = edited(current.borrow().clone(), edit);
                *current.borrow_mut() = next.clone();
                settings.set(next.clone());
                if save {
                    save_settings(
                        &next,
                        message,
                        notify.clone(),
                        session_lost.clone(),
                        record_saved.clone(),
                    );
                }
            })
        }
    };
    let on_edit = change(true);
    let on_preview = change(false);
    // index.html applied the cached theme and colours before first paint;
    // this applies the user's own and refreshes that cache.
    use_effect_with((*settings).clone(), |settings| {
        apply_theme(Theme::from(settings.theme));
        apply_palette(&settings.colors);
        cache_appearance(settings);
    });
    // Read on every render so a theme change shows the right defaults.
    let dark = Theme::from(settings.theme).is_dark(prefers_dark());

    let ctx = Ctx {
        data: (*data).clone(),
        rule: (*rule).clone(),
        today,
        notify,
        reload,
        session_lost,
        on_go: {
            let page = page.clone();
            Callback::from(move |target: Page| page.set(target))
        },
    };
    let nav = Page::ALL.iter().map(|&target| {
        let page = page.clone();
        let class = classes!((*page == target).then_some("active"));
        let onclick = Callback::from(move |_: MouseEvent| page.set(target));
        html! { <button {class} {onclick}>{ target.label() }</button> }
    });
    let syncing = tracked.is_syncing();
    let sync_button = html! {
        <button class="sync" disabled={syncing} aria-busy={syncing.to_string()}
            title="Reload everything from the server"
            onclick={sync.reform(|_: MouseEvent| SyncKind::Manual)}>
            { if syncing { "Syncing\u{2026}" } else { "Sync" } }
        </button>
    };
    let status_line = match &*status {
        Some(message) => {
            html! { <div class={message.kind.css_class()}>{ message.text.clone() }</div> }
        }
        None => html! { <div class="status">{ "\u{a0}" }</div> },
    };
    let body = match *page {
        Page::Summary => {
            html! {
                <SummaryPage ctx={ctx} pie_slices={settings.pie_slices} lookahead_days={lookahead.days}
                    settings={(*settings).clone()} {on_edit} />
            }
        }
        Page::Entry => html! { <EntryPage ctx={ctx} upcoming_days={settings.upcoming_days} /> },
        Page::Lookahead => html! { <LookaheadPage ctx={ctx} state={lookahead} /> },
        Page::Repeats => html! { <RepeatsPage ctx={ctx} /> },
        Page::Categories => html! { <CategoriesPage ctx={ctx} /> },
        Page::Accounts => html! { <AccountsPage ctx={ctx} /> },
        Page::Transactions => {
            html! { <TransactionsPage ctx={ctx} scrolled={launch_scrolled} /> }
        }
        Page::Import => html! {
            <ImportPage ctx={ctx} state={import} {export} draft_key={(*draft_key).clone()} />
        },
        Page::Settings => html! {
            <SettingsPage ctx={ctx} username={props.username.clone()} settings={(*settings).clone()}
                {on_edit} {on_preview} {dark}
                {on_sign_out} {on_restored} />
        },
    };
    html! {
        <>
            <style>{ (*palette).clone() }</style>
            <nav>{ for nav }{ sync_button }</nav>
            { status_line }
            <main>{ body }</main>
        </>
    }
}

/// Whether the browser tab is showing (`document.hidden` is false).
fn tab_visible() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .is_none_or(|document| !document.hidden())
}
