//! The app shell: navigation, status line and data loading.

use std::rc::Rc;

use chrono::Local;
use txn_core::Snapshot;
use wasm_bindgen_futures::spawn_local;
use yew::prelude::*;

use super::Ctx;
use super::accounts::AccountsPage;
use super::bills::BillsPage;
use super::categories::CategoriesPage;
use super::details::DetailsPage;
use super::entry::EntryPage;
use super::import::ImportPage;
use super::settings::{SettingsPage, apply_theme, load_theme, store_theme};
use super::summary::SummaryPage;
use super::transactions::TransactionsPage;
use crate::http;
use crate::state::pages::Page;
use crate::state::status::Status;
use crate::state::theme::{Theme, series_palette_css};

/// Root component.
#[component]
pub fn App() -> Html {
    let page = use_state(Page::default);
    let data = use_state(|| Rc::new(Snapshot::default()));
    let status = use_state(|| None::<Status>);
    let today = *use_state(|| Local::now().date_naive());
    let theme = use_state(load_theme);
    let palette = use_memo((), |()| series_palette_css());

    let notify = {
        let status = status.clone();
        Callback::from(move |message: Status| status.set(Some(message)))
    };
    let reload = {
        let data = data.clone();
        let notify = notify.clone();
        Callback::from(move |()| {
            let data = data.clone();
            let notify = notify.clone();
            spawn_local(async move {
                match http::load_snapshot().await {
                    Ok(loaded) => data.set(Rc::new(loaded)),
                    Err(error) => notify.emit(Status::error(&error)),
                }
            });
        })
    };
    {
        let reload = reload.clone();
        use_effect_with((), move |()| reload.emit(()));
    }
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
        Page::Bills => html! { <BillsPage ctx={ctx} /> },
        Page::Categories => html! { <CategoriesPage ctx={ctx} /> },
        Page::Accounts => html! { <AccountsPage ctx={ctx} /> },
        Page::Transactions => html! { <TransactionsPage ctx={ctx} /> },
        Page::Import => html! { <ImportPage ctx={ctx} /> },
        Page::Settings => html! { <SettingsPage ctx={ctx} theme={*theme} {on_theme} /> },
    };
    html! {
        <>
            <style>{ (*palette).clone() }</style>
            <nav>{ for nav }</nav>
            { status_line }
            <main>{ body }</main>
        </>
    }
}
