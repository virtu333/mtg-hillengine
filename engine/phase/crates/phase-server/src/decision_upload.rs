//! Decision logs for training data (mtg-hillengine).
//!
//! `PHASE_DECISIONS_DIR` turns recording on (see `server_core::decision_log`).
//! When a match between people ends, its log is closed, gzipped to
//! `{dir}/{recordId}.jsonl.gz`, and, when `PHASE_WORKSPACE_URL` is set, sent to
//! `POST {PHASE_WORKSPACE_URL}/api/ingest/decisions?recordId=…` with the same
//! bearer token as match reports, so the workspace can pair it with the match
//! record and the team's notes. The gzipped file stays on this server's disk
//! either way.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::json;
use server_core::decision_log::DecisionLog;
use server_core::session::GameSession;
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::workspace_ingest::match_record;

const DIR_ENV: &str = "PHASE_DECISIONS_DIR";
const URL_ENV: &str = "PHASE_WORKSPACE_URL";
const TOKEN_ENV: &str = "PHASE_WORKSPACE_TOKEN";
const ATTEMPTS: u32 = 4;

static QUEUE: OnceLock<mpsc::UnboundedSender<(String, PathBuf)>> = OnceLock::new();

/// The decision sink from `PHASE_DECISIONS_DIR`, or a disabled one. Call once,
/// from inside the runtime, at startup.
pub fn start_from_env() -> Arc<DecisionLog> {
    let Some(dir) = std::env::var(DIR_ENV)
        .ok()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
    else {
        info!("decision logging off (set {DIR_ENV} to enable)");
        return Arc::default();
    };
    let Some(log) = DecisionLog::new(PathBuf::from(&dir)) else {
        warn!(%dir, "decision logging off: could not create the directory");
        return Arc::default();
    };
    info!(%dir, "decision logging on");

    if let Some(base) = std::env::var(URL_ENV)
        .ok()
        .map(|u| u.trim().trim_end_matches('/').to_string())
        .filter(|u| !u.is_empty())
    {
        let token = std::env::var(TOKEN_ENV)
            .ok()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        let (tx, rx) = mpsc::unbounded_channel();
        if QUEUE.set(tx).is_ok() {
            tokio::spawn(upload_loop(
                format!("{base}/api/ingest/decisions"),
                token,
                rx,
            ));
        }
    }
    Arc::new(log)
}

/// Close the decision log of a match that has just ended and queue it for the
/// workspace. A no-op when recording is off or nothing was recorded.
pub fn finish_match(session: &GameSession) {
    if !session.records_decisions() {
        return;
    }
    let ai_seat = |seat| session.ai_seats.contains(&seat);
    let Some(record) = match_record(
        &session.state,
        &session.game_code,
        session.full_runtime.as_ref().map(|r| r.key.generation),
        &session.display_names,
        ai_seat,
    ) else {
        // Abandoned before a result: set the file aside, unsent.
        session.decisions.close_unfinished(&session.game_code);
        return;
    };
    let Some(record_id) = record["recordId"].as_str().map(str::to_string) else {
        session.decisions.close_unfinished(&session.game_code);
        return;
    };
    let end = json!({
        "t": "end",
        "recordId": record_id,
        "seats": record["seats"],
        "games": record["games"],
        "sandbox": session.state.debug_mode,
        "ts": server_core::game_log::format_timestamp(),
    });
    let Some(path) = session
        .decisions
        .finish(&session.game_code, &record_id, end)
    else {
        return;
    };
    // Compress off the game's thread: this runs while the match is being closed.
    tokio::task::spawn_blocking(move || {
        let gz = match gzip_in_place(&path) {
            Ok(gz) => gz,
            Err(error) => {
                warn!(record = %record_id, %error, "could not compress decision log");
                return;
            }
        };
        info!(record = %record_id, path = %gz.display(), "decision log closed");
        if let Some(queue) = QUEUE.get() {
            let _ = queue.send((record_id, gz));
        }
    });
}

/// Compress `path` to `path.gz` and remove the original.
fn gzip_in_place(path: &Path) -> std::io::Result<PathBuf> {
    let raw = std::fs::read(path)?;
    let gz_path = PathBuf::from(format!("{}.gz", path.display()));
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw)?;
    std::fs::write(&gz_path, encoder.finish()?)?;
    std::fs::remove_file(path)?;
    Ok(gz_path)
}

async fn upload_loop(
    endpoint: String,
    token: Option<String>,
    mut rx: mpsc::UnboundedReceiver<(String, PathBuf)>,
) {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            warn!(%error, "decision upload: could not build HTTP client");
            return;
        }
    };
    while let Some((record_id, path)) = rx.recv().await {
        let body = match tokio::fs::read(&path).await {
            Ok(body) => body,
            Err(error) => {
                warn!(record = %record_id, %error, "decision upload: could not read log");
                continue;
            }
        };
        for attempt in 1..=ATTEMPTS {
            let mut request = client
                .post(&endpoint)
                .query(&[("recordId", record_id.as_str())])
                .header(reqwest::header::CONTENT_TYPE, "application/gzip")
                .body(body.clone());
            if let Some(token) = &token {
                request = request.bearer_auth(token);
            }
            match request.send().await {
                Ok(response) if response.status().is_success() => {
                    info!(record = %record_id, "decision log sent to workspace");
                    break;
                }
                Ok(response) if response.status().is_client_error() => {
                    let status = response.status();
                    let text = response.text().await.unwrap_or_default();
                    warn!(record = %record_id, %status, body = %text, "workspace refused decision log");
                    break;
                }
                Ok(response) => {
                    warn!(record = %record_id, status = %response.status(), attempt, "decision upload failed");
                }
                Err(error) => {
                    warn!(record = %record_id, %error, attempt, "decision upload failed");
                }
            }
            if attempt < ATTEMPTS {
                tokio::time::sleep(Duration::from_secs(2u64.pow(attempt))).await;
            }
        }
    }
}
