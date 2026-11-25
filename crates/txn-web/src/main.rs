//! Browser interface for the transaction budgeting app.
//!
//! Built with `trunk` for `wasm32-unknown-unknown`; talks to `txn-server`'s
//! JSON API under `/api`. Logic lives in [`state`] (tested on the host with
//! `cargo test -p txn-web`); [`ui`] holds thin yew components.

mod http;
mod state;
mod ui;

fn main() {
    yew::Renderer::<ui::app::App>::new().render();
}
