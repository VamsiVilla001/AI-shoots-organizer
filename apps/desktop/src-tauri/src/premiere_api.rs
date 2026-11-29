//! Localhost-only HTTP bridge for the Premiere Pro panel.
//!
//! The panel always talks to this bridge on its own PC. What answers behind
//! it depends on the installation:
//!
//! * **Library:** this PC holds the library, and the bridge asks it directly.
//! * **Client:** this PC is a client of a SKWAD server. The bridge asks the
//!   server, as the person signed in on this PC (the webview reports their
//!   session, see `client::set_bridge_session`), over the same pinned
//!   connection as everything else (`relay.rs`). So an editor's panel works
//!   on their own PC, and sees their own projects and sends.
//!
//! An external process — the Premiere Pro UXP panel — cannot reach the
//! webview's `skwadmedia://` protocol or Tauri's IPC, so it needs an ordinary
//! HTTP endpoint instead. This server exists for exactly that: it binds
//! loopback-only on a fixed port and exposes read-only Collection data so the
//! panel can build a Premiere bin that references the original files —
//! nothing is copied or written here.
//!
//! Auth is a fixed shared token baked into both this file and the panel's
//! `main.js`, not a per-install secret. That's a deliberate choice, not an
//! oversight: this only ever listens on loopback (unreachable from outside
//! the machine), the "who am I" question is answered by the already
//! signed-in desktop session (`current_project_identity`), not by the token —
//! so the token's only job is telling the bridge apart from an unrelated
//! local process, which a fixed constant does exactly as well as a random
//! per-install one would. In exchange, the panel never needs a setup step:
//! no discovery file to read, nothing to paste.

use std::sync::Arc;

use axum::extract::{Path as RoutePath, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::get;
use axum::Router;
use skwad_app_core::api::ErrorKind;
use tower_http::cors::CorsLayer;

use crate::relay::ServerLink;
use crate::state::AppState;

/// Fixed rather than OS-assigned: the UXP panel's manifest must allow-list an
/// exact `domain:port` (its network sandbox doesn't reliably support a
/// wildcard port), so the port has to be known ahead of time. If this port is
/// already taken — most likely another instance of this app still shutting
/// down — the bridge simply doesn't start; nothing else in the app depends on
/// it.
const BRIDGE_PORT: u16 = 51823;

/// Must match `BRIDGE_TOKEN` in apps/premiere-panel/main.js exactly.
const BRIDGE_TOKEN: &str = "skwad-premiere-bridge-v1";

/// Who answers the panel's questions.
#[derive(Clone)]
pub enum Backend {
    /// This PC holds the library.
    Library(Arc<AppState>),
    /// This PC is a client; the server holds the library.
    Server(Arc<ServerLink>),
}

impl Backend {
    /// Runs one of the panel's three questions, wherever the library is.
    async fn ask(
        &self,
        command: &'static str,
        args: serde_json::Value,
    ) -> Result<serde_json::Value, (StatusCode, String)> {
        match self {
            Backend::Server(link) => link.invoke(command, args).await,
            Backend::Library(state) => {
                let ctx = crate::commands::headless_ctx(Arc::clone(state));
                skwad_app_core::api::dispatch(&ctx, command, args).map_err(|error| {
                    let status = match error.kind {
                        ErrorKind::NotFound => StatusCode::NOT_FOUND,
                        ErrorKind::Unauthorized => StatusCode::UNAUTHORIZED,
                        ErrorKind::Forbidden => StatusCode::FORBIDDEN,
                        ErrorKind::BadRequest => StatusCode::BAD_REQUEST,
                        ErrorKind::TooManyRequests => StatusCode::TOO_MANY_REQUESTS,
                        ErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
                    };
                    (status, error.message)
                })
            }
        }
    }
}

/// Starts the bridge on a background thread with its own single-threaded
/// tokio runtime — the rest of the app has no async runtime today, and one
/// listener doesn't warrant giving the whole desktop process one.
pub fn start(backend: Backend) {
    std::thread::Builder::new()
        .name("skwad-premiere-bridge".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(e) => {
                    tracing::error!(error = %e, "could not start the Premiere bridge runtime");
                    return;
                }
            };
            runtime.block_on(serve(backend));
        })
        .expect("failed to spawn the Premiere bridge thread");
}

async fn serve(backend: Backend) {
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", BRIDGE_PORT)).await {
        Ok(listener) => listener,
        Err(e) => {
            tracing::error!(error = %e, port = BRIDGE_PORT, "could not bind the Premiere bridge port");
            return;
        }
    };
    tracing::info!(port = BRIDGE_PORT, "Premiere bridge listening");
    if let Err(e) = axum::serve(listener, router(backend)).await {
        tracing::error!(error = %e, "Premiere bridge stopped");
    }
}

fn router(backend: Backend) -> Router {
    let protected = Router::new()
        .route("/projects", get(list_projects))
        .route("/collections/{id}/media", get(collection_media))
        .route("/pending", get(pending_jobs))
        .route_layer(middleware::from_fn(require_token));

    // Permissive on purpose: this only ever listens on loopback, and the
    // bearer token — not the browser's origin check — is what actually
    // gates access. Restricting origins here would just break testing the
    // bridge from a plain browser page (see test-bridge.html) for no real
    // security gain.
    Router::new()
        .route("/health", get(health))
        .merge(protected)
        .layer(CorsLayer::permissive())
        .with_state(backend)
}

async fn health() -> &'static str {
    "ok"
}

async fn require_token(request: Request, next: Next) -> Response {
    let provided = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    if provided != Some(BRIDGE_TOKEN) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(request).await
}

fn answer(outcome: Result<serde_json::Value, (StatusCode, String)>) -> Response {
    match outcome {
        Ok(value) => Json(value).into_response(),
        Err((status, message)) => (status, message).into_response(),
    }
}

/// Every project the signed-in person can reach, each with its whole
/// collection tree (`premiere_projects`).
async fn list_projects(State(backend): State<Backend>) -> Response {
    answer(backend.ask("premiere_projects", serde_json::json!({})).await)
}

/// The files one collection resolves to, for the panel to hand straight to
/// Premiere's `importFiles` (`premiere_collection_media`).
async fn collection_media(State(backend): State<Backend>, RoutePath(collection_id): RoutePath<String>) -> Response {
    answer(
        backend
            .ask(
                "premiere_collection_media",
                serde_json::json!({ "collectionId": collection_id }),
            )
            .await,
    )
}

/// This person's "Send to Premiere" jobs since the panel's last poll
/// (`take_premiere_jobs`).
async fn pending_jobs(State(backend): State<Backend>) -> Response {
    answer(backend.ask("take_premiere_jobs", serde_json::json!({})).await)
}
