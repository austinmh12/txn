//! The app shell: the sign-in page, then navigation, status line, data
//! loading and syncing.
//!
//! [`App`] shows the sign-in page until the user signs in (which also loads
//! their settings), then mounts [`SignedInApp`]; nothing else is loaded and
//! the sync timer doesn't run before that. Signing out, or any request
//! answered 401, unmounts it again.
//!
//! The settings (theme, colours, start page, sync interval) come from the
//! server; every change on the Settings page is saved back with
//! `PUT /api/settings`.
//!
//! Every load of the `Snapshot` (startup, after a save, the Sync button and
//! the automatic sync timer) goes through one `sync` callback. Pages keep
//! their own state in their components, which stay mounted while the
//! snapshot changes, so a sync never resets a form, filter or open edit.

use std::cell::Cell;
use std::rc::Rc;

use chrono::Local;
use gloo_timers::callback::Timeout;
use txn_core::Snapshot;
use txn_core::settings::UserSettings;
use txn_core::sync::interval;
use wasm_bindgen_futures::spawn_local;
use yew::prelude::*;

use super::Ctx;
use super::accounts::AccountsPage;
use super::categories::CategoriesPage;
use super::details::DetailsPage;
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
use crate::state::pages::Page;
use crate::state::settings::{SettingsEdit, edited, save_message};
use crate::state::signin::Screen;
use crate::state::status::Status;
use crate::state::sync::{SyncKind, SyncSetting, SyncTracker, sync_status};
use crate::state::theme::{Theme, series_palette_css};

/// Sends the whole `settings` to the server, reporting the outcome in the
/// status line (or returning to sign-in if the session ended).
fn save_settings(
    settings: &UserSettings,
    saved: String,
    notify: Callback<Status>,
    session_lost: Callback<()>,
) {
    let request = match ApiRequest::save_settings(settings) {
        Ok(request) => request,
        Err(error) => return notify.emit(Status::error(&error)),
    };
    spawn_local(async move {
        match http::execute(&request).await {
            Ok(()) => notify.emit(Status::success(saved)),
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
    use_effect_with((), |()| forget_legacy_storage());

    match &*screen {
        Screen::SignIn { notice } => {
            let on_signed_in = {
                let screen = screen.clone();
                Callback::from(move |(username, settings): (String, UserSettings)| {
                    let (restored, message) = load_draft(&draft_storage_key(&username));
                    import.set(restored);
                    screen.set(Screen::signed_in(&username, settings, message));
                })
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
                    settings={*settings} import={(*import).clone()}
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
    let page = use_state(|| Page::from(props.settings.start_page));
    let draft_key = use_memo(props.username.clone(), |username| {
        AttrValue::from(draft_storage_key(username))
    });
    let data = use_state(|| Rc::new(Snapshot::default()));
    let status = use_state(|| Some(props.status.clone()));
    let today = *use_state(|| Local::now().date_naive());
    // Whether the Transactions table already scrolled to today; per sign-in.
    let launch_scrolled = use_memo((), |()| Cell::new(false));
    let palette = use_memo((), |()| series_palette_css());
    // `current` is the source of truth for edits (read synchronously, so
    // two quick changes both land); `settings` is its copy for rendering.
    let current = use_mut_ref(|| props.settings);
    let settings = use_state(|| props.settings);

    let notify = {
        let status = status.clone();
        Callback::from(move |message: Status| status.set(Some(message)))
    };
    // The tracker is the source of truth for loads in flight (read
    // synchronously, so a double click can't start two syncs); `tracked` is
    // its copy for rendering and for restarting the sync timer.
    let tracker = use_mut_ref(SyncTracker::default);
    let tracked = use_state(SyncTracker::default);
    let sync_setting = use_state(|| SyncSetting::new(props.settings.sync_minutes));
    let session_lost = props.on_session_lost.clone();
    let sync = {
        let data = data.clone();
        let notify = notify.clone();
        let tracked = tracked.clone();
        let session_lost = session_lost.clone();
        Callback::from(move |kind: SyncKind| {
            let Some(ticket) = tracker.borrow_mut().begin(kind) else {
                return;
            };
            tracked.set(*tracker.borrow());
            let (data, notify, tracker, tracked, session_lost) = (
                data.clone(),
                notify.clone(),
                tracker.clone(),
                tracked.clone(),
                session_lost.clone(),
            );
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
        // The first load is silent on success, like an automatic sync.
        let sync = sync.clone();
        use_effect_with((), move |()| sync.emit(SyncKind::Auto));
    }
    {
        // Restarts the countdown whenever a load finishes (from any cause)
        // or the interval changes; dropping the timeout cancels it.
        let sync = sync.clone();
        use_effect_with(
            (sync_setting.minutes, tracked.completed()),
            move |&(minutes, _)| {
                let millis = u32::try_from(interval(minutes).as_millis()).unwrap_or(u32::MAX);
                let timeout = Timeout::new(millis, move || sync.emit(SyncKind::Auto));
                move || drop(timeout)
            },
        );
    }
    // History fills the import's blank accounts and is not kept in the
    // draft, so a restored import gets it with the first real load and
    // every later load refreshes it. The restored import says how many
    // accounts it filled, once.
    let announce_history = use_mut_ref(|| props.import.session.is_some());
    {
        let import = import.clone();
        let notify = notify.clone();
        use_effect_with((*data).clone(), move |data| {
            let mut next = (*import).clone();
            let message = next.refresh_history(&data.transactions);
            if next.session.is_some() {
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
    let on_sync_minutes = {
        let sync_setting = sync_setting.clone();
        Callback::from(move |text: String| {
            let mut next = (*sync_setting).clone();
            next.set_text(text);
            sync_setting.set(next);
        })
    };
    // After a restore replaced the settings on the server: load and apply them.
    let on_restored = {
        let (current, settings, sync_setting) =
            (current.clone(), settings.clone(), sync_setting.clone());
        let (notify, session_lost) = (notify.clone(), session_lost.clone());
        Callback::from(move |()| {
            let (current, settings, sync_setting) =
                (current.clone(), settings.clone(), sync_setting.clone());
            let (notify, session_lost) = (notify.clone(), session_lost.clone());
            spawn_local(async move {
                match http::fetch_json::<UserSettings>(&ApiRequest::settings()).await {
                    Ok(loaded) => {
                        *current.borrow_mut() = loaded;
                        sync_setting.set(SyncSetting::new(loaded.sync_minutes));
                        settings.set(loaded);
                    }
                    Err(error) if error.is_unauthorized() => session_lost.emit(()),
                    Err(error) => notify.emit(Status::error(&error)),
                }
            });
        })
    };
    // Applies a change for this page; `save` also sends it to the server.
    let change = {
        let settings = settings.clone();
        let notify = notify.clone();
        let session_lost = session_lost.clone();
        move |save: bool| {
            let (current, settings, notify, session_lost) = (
                current.clone(),
                settings.clone(),
                notify.clone(),
                session_lost.clone(),
            );
            Callback::from(move |edit: SettingsEdit| {
                let next = edited(*current.borrow(), edit);
                *current.borrow_mut() = next;
                settings.set(next);
                if save {
                    save_settings(
                        &next,
                        save_message(edit),
                        notify.clone(),
                        session_lost.clone(),
                    );
                }
            })
        }
    };
    let on_edit = change(true);
    let on_preview = change(false);
    // index.html applied the cached theme and colours before first paint;
    // this applies the user's own and refreshes that cache.
    use_effect_with(*settings, |settings| {
        apply_theme(Theme::from(settings.theme));
        apply_palette(&settings.colors);
        cache_appearance(settings);
    });
    // Read on every render so a theme change shows the right defaults.
    let dark = Theme::from(settings.theme).is_dark(prefers_dark());

    let ctx = Ctx {
        data: (*data).clone(),
        today,
        notify,
        reload,
        session_lost,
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
        Page::Summary => html! { <SummaryPage ctx={ctx} /> },
        Page::Details => html! { <DetailsPage ctx={ctx} pie_slices={settings.pie_slices} /> },
        Page::Entry => html! { <EntryPage ctx={ctx} /> },
        Page::Lookahead => html! { <LookaheadPage ctx={ctx} /> },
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
            <SettingsPage ctx={ctx} username={props.username.clone()} settings={*settings}
                {on_edit} {on_preview} {dark} sync={(*sync_setting).clone()}
                {on_sync_minutes} {on_sign_out} {on_restored} />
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
