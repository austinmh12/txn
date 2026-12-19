//! `txn-server`: serves the JSON API (and optionally the built web app).
//!
//! It connects to the database at startup and refuses to start when the
//! schema isn't up to date (the admin runs `txn-admin migrate`; the server
//! never migrates).
//!
//! Environment (read from the process environment only; no `.env` file):
//!
//! - `DATABASE_URL` (required): the database, as the limited app role.
//! - `TXN_SERVER_ADDR`: bind address, default `127.0.0.1:3000`.
//! - `TXN_WEB_DIST`: directory of the built web app, default
//!   `crates/txn-web/dist`; served only if it exists.
//! - `TXN_CORS_ORIGINS`: comma-separated origins allowed to call the API
//!   cross-origin (not needed with `trunk serve`, which proxies `/api`).
//! - `TXN_SECURE_COOKIES`: `true` marks the session cookie `Secure` (set it
//!   behind HTTPS).
//! - `TXN_TRUST_PROXY`: `true` takes the client address (for the sign-in
//!   limits) from the last `X-Forwarded-For` entry instead of the connection's
//!   peer. Set it only behind a reverse proxy that appends that header;
//!   otherwise anyone could pick their own address. Default `false`.
//! - `TXN_SECRET_KEY`: 32 bytes in base64 (`txn-admin gen-key` prints a new
//!   one) that encrypts users' two-factor keys at rest (AES-256-GCM). Keep it
//!   secret and keep it: without it nobody can set up two-factor sign-in or
//!   enter a code (remembered devices still sign in), and a different key
//!   can't read the stored ones. A value that isn't a valid key stops the
//!   server.
//! - `RUST_LOG`: log filter, default `info`.
//!
//! It also takes every user's daily automatic backup in the background
//! ([`txn_server::auto_backups`]): at startup and then every hour.

use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;
use txn_core::messages::schema_out_of_date;
use txn_core::{SecretKey, Store, StoreError};
use txn_server::AppState;

const DEFAULT_ADDR: &str = "127.0.0.1:3000";
const DEFAULT_WEB_DIST: &str = "crates/txn-web/dist";

#[tokio::main]
async fn main() -> anyhow::Result<ExitCode> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let database_url = env::var("DATABASE_URL").context("DATABASE_URL is not set")?;
    let store = Store::connect(&database_url)
        .await
        .context("could not connect to the database")?;
    match store.check_migrations().await {
        Ok(()) => {}
        Err(StoreError::SchemaOutOfDate) => {
            eprintln!("{}", schema_out_of_date());
            return Ok(ExitCode::FAILURE);
        }
        Err(error) => return Err(error).context("could not check the database schema"),
    }

    let secret_key = match env::var("TXN_SECRET_KEY") {
        Ok(text) if !text.trim().is_empty() => Some(SecretKey::from_base64(&text)?),
        _ => {
            tracing::warn!(
                "TXN_SECRET_KEY is not set: two-factor sign-in can't be set up or used (run `txn-admin gen-key`)"
            );
            None
        }
    };
    let _backups = txn_server::auto_backups::spawn(store.clone());

    let secure = env::var("TXN_SECURE_COOKIES").is_ok_and(|value| txn_server::parse_flag(&value));
    let trust_proxy = env::var("TXN_TRUST_PROXY").is_ok_and(|value| txn_server::parse_flag(&value));
    let mut app = txn_server::router_with(
        AppState::new(store)
            .with_secure_cookies(secure)
            .with_trust_proxy(trust_proxy)
            .with_secret_key(secret_key),
    );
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
    tracing::info!(
        secure_cookies = secure,
        trust_proxy,
        "listening on http://{}",
        listener.local_addr()?
    );
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("server error")?;
    Ok(ExitCode::SUCCESS)
}

/// Resolves on Ctrl+C so in-flight requests can finish.
async fn shutdown_signal() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::error!(%error, "could not listen for Ctrl+C");
        std::future::pending::<()>().await;
    }
}
