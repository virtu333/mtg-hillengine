//! Blind decision review for the team workspace (mtg-hillengine).
//!
//! The workspace keeps the gzipped decision logs and sends one back here with
//! a request; this server replays it with its engine and card data and
//! answers (see `server_core::review`). Nothing is stored, and the game
//! sessions are not touched: replay runs on a blocking thread, one at a time.
//!
//! - `POST /review/index`: every decision in the log, for the curator.
//! - `POST /review/position?ordinal=N&line=L`: one decision's seat-only prompt
//!   and the reveal, which the workspace holds back until the reviewer answers.
//!
//! Both need `Authorization: Bearer $PHASE_WORKSPACE_TOKEN` and are mounted only
//! when that variable is set.

use std::io::Read;
use std::sync::{Arc, OnceLock};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query, Request, State};
use axum::middleware::{from_fn, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::json;
use server_core::review::{index_log, review_position, PositionError};
use tokio::sync::Semaphore;

use crate::AppState;

const TOKEN_ENV: &str = "PHASE_WORKSPACE_TOKEN";
/// Same cap the workspace puts on an uploaded log.
const MAX_LOG: usize = 64 * 1024 * 1024;
/// A decompressed log bigger than this is refused rather than replayed.
const MAX_TEXT: u64 = 256 * 1024 * 1024;

fn one_at_a_time() -> &'static Semaphore {
    static GATE: OnceLock<Semaphore> = OnceLock::new();
    GATE.get_or_init(|| Semaphore::new(1))
}

/// The token from the environment, if review is on.
pub fn token_from_env() -> Option<String> {
    std::env::var(TOKEN_ENV)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

pub fn mount(app: Router<AppState>, token: &str) -> Router<AppState> {
    let expected: Arc<str> = Arc::from(token);
    let auth = from_fn(move |request: Request, next: Next| {
        let expected = expected.clone();
        async move {
            let header = request
                .headers()
                .get(http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok());
            if crate::admin_request_authorized(header, &expected) {
                next.run(request).await
            } else {
                (http::StatusCode::UNAUTHORIZED, "Unauthorized").into_response()
            }
        }
    });
    let routes: Router<AppState> = Router::new()
        .route("/review/index", post(index))
        .route("/review/position", post(position))
        .layer(DefaultBodyLimit::max(MAX_LOG))
        .route_layer(auth);
    app.merge(routes)
}

fn error(status: http::StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

/// The log as text: gzipped (as the workspace stores it) or plain.
fn log_text(body: &[u8]) -> Result<String, String> {
    let mut text = String::new();
    if body.starts_with(&[0x1f, 0x8b]) {
        GzDecoder::new(body)
            .take(MAX_TEXT)
            .read_to_string(&mut text)
            .map_err(|e| format!("the log does not decompress: {e}"))?;
    } else {
        text = String::from_utf8(body.to_vec()).map_err(|_| "the log is not text".to_string())?;
    }
    Ok(text)
}

async fn run<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let _permit = one_at_a_time().acquire().await.ok()?;
    tokio::task::spawn_blocking(job).await.ok()
}

async fn index(State(state): State<AppState>, body: Bytes) -> Response {
    let text = match log_text(&body) {
        Ok(text) => text,
        Err(e) => return error(http::StatusCode::BAD_REQUEST, e),
    };
    let db = state.db.clone();
    match run(move || index_log(&text, &db)).await {
        Some(Ok(index)) => Json(index).into_response(),
        Some(Err(e)) => error(http::StatusCode::BAD_REQUEST, e),
        None => error(http::StatusCode::INTERNAL_SERVER_ERROR, "replay stopped"),
    }
}

#[derive(Deserialize)]
struct PositionQuery {
    ordinal: usize,
    line: Option<usize>,
}

async fn position(
    State(state): State<AppState>,
    Query(query): Query<PositionQuery>,
    body: Bytes,
) -> Response {
    let text = match log_text(&body) {
        Ok(text) => text,
        Err(e) => return error(http::StatusCode::BAD_REQUEST, e),
    };
    let db = state.db.clone();
    match run(move || review_position(&text, &db, query.ordinal, query.line)).await {
        Some(Ok(position)) => Json(position).into_response(),
        Some(Err(PositionError::Unavailable(reason))) => (
            http::StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": "Position unavailable", "reason": reason })),
        )
            .into_response(),
        Some(Err(PositionError::Bad(e))) => error(http::StatusCode::BAD_REQUEST, e),
        None => error(http::StatusCode::INTERNAL_SERVER_ERROR, "replay stopped"),
    }
}
