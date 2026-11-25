//! `txn-server`: serves the JSON API (and optionally the built web app).
//!
//! Environment (a `.env` file is read if present):
//!
//! - `DATABASE_URL` (required): Postgres connection string.
//! - `TXN_SERVER_ADDR`: bind address, default `127.0.0.1:3000`.
//! - `TXN_WEB_DIST`: directory of the built web app, default
//!   `crates/txn-web/dist`; served only if it exists.
//! - `TXN_CORS_ORIGINS`: comma-separated origins allowed to call the API
//!   cross-origin (not needed with `trunk serve`, which proxies `/api`).
//! - `RUST_LOG`: log filter, default `info`.

use std::env;
use std::path::PathBuf;

use anyhow::Context;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;
use txn_core::Store;

const DEFAULT_ADDR: &str = "127.0.0.1:3000";
const DEFAULT_WEB_DIST: &str = "crates/txn-web/dist";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // A missing .env is fine; the variables may come from the environment.
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let database_url = env::var("DATABASE_URL").context("DATABASE_URL is not set")?;
    let store = Store::connect(&database_url)
        .await
        .context("could not connect to the database")?;

    let mut app = txn_server::router(store);
    let dist =
        env::var("TXN_WEB_DIST").map_or_else(|_| PathBuf::from(DEFAULT_WEB_DIST), PathBuf::from);
    if dist.join("index.html").is_file() {
        tracing::info!(dist = %dist.display(), "serving web app");
        app = txn_server::with_web_app(app, &dist);
    } else {
        tracing::info!(dist = %dist.display(), "web app not built; serving API only");
    }
    let origins = txn_server::parse_origins(&env::var("TXN_CORS_ORIGINS").unwrap_or_default());
    let app = txn_server::with_cors(app, origins).layer(TraceLayer::new_for_http());

    let addr = env::var("TXN_SERVER_ADDR").unwrap_or_else(|_| DEFAULT_ADDR.to_owned());
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("could not bind {addr}"))?;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")
}

/// Resolves on Ctrl+C so in-flight requests can finish.
async fn shutdown_signal() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::error!(%error, "could not listen for Ctrl+C");
        std::future::pending::<()>().await;
    }
}
