//! The app shell: the sign-in page, then navigation, status line, data
//! loading and syncing.
//!
//! [`App`] shows the sign-in page until the user signs in, then mounts
//! [`SignedInApp`]; nothing is loaded and the sync timer doesn't run before
//! that. Signing out, or any request answered 401, unmounts it again.
//!
//! Every load of the `Snapshot` (startup, after a save, the Sync button and
//! the automatic sync timer) goes through one `sync` callback. Pages keep
//! their own state in their components, which stay mounted while the
//! snapshot changes, so a sync never resets a form, filter or open edit.

use std::rc::Rc;

use chrono::Local;
use gloo_timers::callback::Timeout;
use txn_core::Snapshot;
use txn_core::colors::{ColorRole, Rgb};
use txn_core::sync::interval;
use wasm_bindgen_futures::spawn_local;
use yew::prelude::*;

use super::Ctx;
use super::accounts::AccountsPage;
use super::bills::BillsPage;
use super::categories::CategoriesPage;
use super::details::DetailsPage;
use super::entry::EntryPage;
use super::import::{ImportPage, load_draft};
use super::lookahead::LookaheadPage;
use super::settings::{
    SettingsPage, apply_palette, apply_theme, load_palette, load_start_page, load_sync_setting,
    load_theme, prefers_dark, store_palette, store_start_page, store_sync_minutes, store_theme,
};
use super::signin::SignInPage;
use super::summary::SummaryPage;
use super::transactions::TransactionsPage;
use crate::http;
use crate::state::api::{ApiError, ApiRequest};
use crate::state::export::ExportState;
use crate::state::import::ImportState;
use crate::state::pages::Page;
use crate::state::signin::Screen;
use crate::state::status::Status;
use crate::state::sync::{SyncKind, SyncTracker, sync_status};
use crate::state::theme::{Theme, series_palette_css};

/// Root component: the sign-in page or the signed-in app.
#[component]
pub fn App() -> Html {
    let screen = use_state(Screen::default);
    // An unfinished import from an earlier visit, read when signing in and
    // restored as it was. The app still opens on the user's startup tab
    // (like desktop and terminal); the status line says it was restored.
    let import = use_state(ImportState::default);

    match &*screen {
        Screen::SignIn { notice } => {
            let on_signed_in = {
                let screen = screen.clone();
                Callback::from(move |credentials| {
                    let (restored, message) = load_draft();
                    import.set(restored);
                    screen.set(Screen::signed_in(&credentials, message));
                })
            };
            html! { <SignInPage notice={notice.clone()} {on_signed_in} /> }
        }
        Screen::App { status } => {
            let on_session_lost = {
                let screen = screen.clone();
                Callback::from(move |()| screen.set(Screen::session_lost()))
            };
            let on_signed_out = {
                let screen = screen.clone();
                Callback::from(move |next: Screen| screen.set(next))
            };
            html! {
                <SignedInApp status={status.clone()} import={(*import).clone()}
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
    let page = use_state(load_start_page);
    let start_page = use_state(load_start_page);
    let data = use_state(|| Rc::new(Snapshot::default()));
    let status = use_state(|| Some(props.status.clone()));
    let today = *use_state(|| Local::now().date_naive());
    let theme = use_state(load_theme);
    let palette = use_memo((), |()| series_palette_css());
    let colors = use_state(load_palette);

    let notify = {
        let status = status.clone();
        Callback::from(move |message: Status| status.set(Some(message)))
    };
    // The tracker is the source of truth for loads in flight (read
    // synchronously, so a double click can't start two syncs); `tracked` is
    // its copy for rendering and for restarting the sync timer.
    let tracker = use_mut_ref(SyncTracker::default);
    let tracked = use_state(SyncTracker::default);
    let sync_setting = use_state(load_sync_setting);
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
    let on_sync_minutes = {
        let sync_setting = sync_setting.clone();
        Callback::from(move |text: String| {
            let mut next = (*sync_setting).clone();
            if let Some(minutes) = next.set_text(text) {
                store_sync_minutes(minutes);
            }
            sync_setting.set(next);
        })
    };
    // index.html applies the stored theme before first paint; this keeps
    // `data-theme` in step with the state afterwards.
    use_effect_with(*theme, |theme| apply_theme(*theme));
    let on_theme = {
        let theme = theme.clone();
        Callback::from(move |chosen: Theme| {
            store_theme(chosen);
            theme.set(chosen);
        })
    };

    let on_start_page = {
        let start_page = start_page.clone();
        Callback::from(move |chosen: Page| {
            store_start_page(chosen);
            start_page.set(chosen);
        })
    };
    // index.html applies the stored colours before first paint too.
    use_effect_with(*colors, apply_palette);
    let on_color = {
        let colors = colors.clone();
        Callback::from(move |(role, color): (ColorRole, Option<Rgb>)| {
            let mut chosen = *colors;
            chosen.set(role, color);
            store_palette(&chosen);
            colors.set(chosen);
        })
    };
    // Read on every render so a theme change shows the right defaults.
    let dark = theme.is_dark(prefers_dark());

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
            title="Reload everything from the database"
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
        Page::Details => html! { <DetailsPage ctx={ctx} /> },
        Page::Entry => html! { <EntryPage ctx={ctx} /> },
        Page::Lookahead => html! { <LookaheadPage ctx={ctx} /> },
        Page::Bills => html! { <BillsPage ctx={ctx} /> },
        Page::Categories => html! { <CategoriesPage ctx={ctx} /> },
        Page::Accounts => html! { <AccountsPage ctx={ctx} /> },
        Page::Transactions => html! { <TransactionsPage ctx={ctx} /> },
        Page::Import => html! { <ImportPage ctx={ctx} state={import} {export} /> },
        Page::Settings => html! {
            <SettingsPage ctx={ctx} theme={*theme} {on_theme} {dark}
                start_page={*start_page} {on_start_page} sync={(*sync_setting).clone()}
                {on_sync_minutes} palette={*colors} {on_color} {on_sign_out} />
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
