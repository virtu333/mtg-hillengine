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
//! - `POST /review/replay?seat=S&hands=seat|both`: every step of a finished
//!   match as seat `S` saw it, or with both hands face up, for the replay
//!   viewer (see `server_core::replay_view`). The workspace decides who may
//!   ask for which view.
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
use server_core::replay_view::{replay_frames, ReplayHands, ReplayView};
use server_core::review::{index_log, review_position, PositionError};
use tokio::sync::Semaphore;

use crate::AppState;

const TOKEN_ENV: &str = "PHASE_WORKSPACE_TOKEN";
/// Same cap the workspace puts on an uploaded log.
const MAX_LOG: usize = 64 * 1024 * 1024;
/// A log that decompresses to more than this is refused (413), not replayed.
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
        .route("/review/replay", post(replay))
        .layer(DefaultBodyLimit::max(MAX_LOG))
        .route_layer(auth);
    app.merge(routes)
}

fn error(status: http::StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

/// Why a request's log can't be read.
#[derive(Debug, PartialEq)]
enum LogError {
    /// Decompresses past the cap: refused rather than replayed.
    TooBig,
    Bad(String),
}

impl LogError {
    fn response(self) -> Response {
        match self {
            LogError::TooBig => error(
                http::StatusCode::PAYLOAD_TOO_LARGE,
                format!("the log decompresses to more than {MAX_TEXT} bytes"),
            ),
            LogError::Bad(e) => error(http::StatusCode::BAD_REQUEST, e),
        }
    }
}

/// The log as text: gzipped (as the workspace stores it) or plain. Runs on
/// the blocking replay thread: decompressing can take a while.
fn log_text(body: &[u8]) -> Result<String, LogError> {
    log_text_capped(body, MAX_TEXT)
}

fn log_text_capped(body: &[u8], cap: u64) -> Result<String, LogError> {
    let bytes = if body.starts_with(&[0x1f, 0x8b]) {
        let mut bytes = Vec::new();
        // One byte past the cap tells a log at the cap from a bigger one.
        GzDecoder::new(body)
            .take(cap + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| LogError::Bad(format!("the log does not decompress: {e}")))?;
        if bytes.len() as u64 > cap {
            return Err(LogError::TooBig);
        }
        bytes
    } else {
        body.to_vec()
    };
    // A line cut off in the middle of a character (the server was stopped
    // while writing it) must not cost the whole log: that line fails to parse
    // on its own and the reader skips it.
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn run<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let _permit = one_at_a_time().acquire().await.ok()?;
    tokio::task::spawn_blocking(job).await.ok()
}

async fn index(State(state): State<AppState>, body: Bytes) -> Response {
    let db = state.db.clone();
    match run(move || log_text(&body).map(|text| index_log(&text, &db))).await {
        Some(Ok(Ok(index))) => Json(index).into_response(),
        Some(Ok(Err(e))) => error(http::StatusCode::BAD_REQUEST, e),
        Some(Err(e)) => e.response(),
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
    let db = state.db.clone();
    let job =
        move || log_text(&body).map(|text| review_position(&text, &db, query.ordinal, query.line));
    match run(job).await {
        Some(Ok(Ok(position))) => Json(position).into_response(),
        Some(Ok(Err(PositionError::Unavailable(reason)))) => (
            http::StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": "Position unavailable", "reason": reason })),
        )
            .into_response(),
        Some(Ok(Err(PositionError::Bad(e)))) => error(http::StatusCode::BAD_REQUEST, e),
        Some(Err(e)) => e.response(),
        None => error(http::StatusCode::INTERNAL_SERVER_ERROR, "replay stopped"),
    }
}

#[derive(Deserialize)]
struct ReplayQuery {
    seat: u8,
    hands: ReplayHands,
}

async fn replay(
    State(state): State<AppState>,
    Query(query): Query<ReplayQuery>,
    body: Bytes,
) -> Response {
    if query.seat > 1 {
        return error(http::StatusCode::BAD_REQUEST, "seat is 0 or 1");
    }
    let db = state.db.clone();
    let view = ReplayView {
        seat: engine::types::player::PlayerId(query.seat),
        hands: query.hands,
    };
    match run(move || log_text(&body).map(|text| replay_frames(&text, &db, view))).await {
        Some(Ok(Ok(frames))) => Json(frames).into_response(),
        Some(Ok(Err(e))) => error(http::StatusCode::BAD_REQUEST, e),
        Some(Err(e)) => e.response(),
        None => error(http::StatusCode::INTERNAL_SERVER_ERROR, "replay stopped"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn a_log_that_decompresses_past_the_cap_is_refused_not_cut() {
        let log = "x".repeat(101);
        assert_eq!(
            log_text_capped(&gzip(log.as_bytes()), 100),
            Err(LogError::TooBig)
        );
        let log = "x".repeat(100);
        assert_eq!(log_text_capped(&gzip(log.as_bytes()), 100), Ok(log));
    }

    #[test]
    fn plain_and_broken_logs() {
        assert_eq!(
            log_text_capped(b"{\"t\":\"start\"}", 100).unwrap(),
            "{\"t\":\"start\"}"
        );
        assert!(matches!(
            log_text_capped(&[0x1f, 0x8b, 0, 1], 100),
            Err(LogError::Bad(_))
        ));
        // Bytes that are not text stay out of the lines that parse: a line cut
        // off mid-character costs that line, and the log readers refuse a log
        // with no readable line at all.
        assert_eq!(
            log_text_capped(&[0xff, 0xfe], 100).unwrap(),
            "\u{fffd}\u{fffd}"
        );
    }
}
