//! The app shell: navigation, status line, data loading and syncing.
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
use super::summary::SummaryPage;
use super::transactions::TransactionsPage;
use crate::http;
use crate::state::pages::Page;
use crate::state::status::Status;
use crate::state::sync::{SyncKind, SyncTracker, sync_status};
use crate::state::theme::{Theme, series_palette_css};

/// Root component.
#[component]
pub fn App() -> Html {
    // An unfinished import from an earlier visit, restored as it was. The
    // app still opens on the user's startup tab (like desktop and terminal);
    // the status line says an import was restored.
    let restored = use_memo((), |()| load_draft());
    let import = use_state(|| restored.0.clone());
    let page = use_state(load_start_page);
    let start_page = use_state(load_start_page);
    let data = use_state(|| Rc::new(Snapshot::default()));
    let status = use_state(|| restored.1.clone());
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
    let sync = {
        let data = data.clone();
        let notify = notify.clone();
        let tracked = tracked.clone();
        Callback::from(move |kind: SyncKind| {
            let Some(ticket) = tracker.borrow_mut().begin(kind) else {
                return;
            };
            tracked.set(*tracker.borrow());
            let (data, notify, tracker, tracked) = (
                data.clone(),
                notify.clone(),
                tracker.clone(),
                tracked.clone(),
            );
            spawn_local(async move {
                let loaded = http::load_snapshot().await;
                let newest = tracker.borrow_mut().finish(ticket);
                tracked.set(*tracker.borrow());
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
        Page::Import => html! { <ImportPage ctx={ctx} state={import} /> },
        Page::Settings => html! {
            <SettingsPage ctx={ctx} theme={*theme} {on_theme} {dark}
                start_page={*start_page} {on_start_page} sync={(*sync_setting).clone()}
                {on_sync_minutes} palette={*colors} {on_color} />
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
