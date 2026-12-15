//! Decision logs for training data (mtg-hillengine).
//!
//! `PHASE_DECISIONS_DIR` turns recording on (see `server_core::decision_log`).
//! When a match between people ends, its log is closed, gzipped to
//! `{dir}/{recordId}.jsonl.gz`, and, when `PHASE_WORKSPACE_URL` is set, sent to
//! `POST {PHASE_WORKSPACE_URL}/api/ingest/decisions?recordId=…` with the same
//! bearer token as match reports, so the workspace can pair it with the match
//! record and the team's notes. Sending goes through the workspace outbox
//! (`workspace_outbox`), which keeps the log queued on disk until the workspace
//! takes it. The gzipped file stays on this server's disk either way.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;
use server_core::decision_log::DecisionLog;
use server_core::session::GameSession;
use tracing::{info, warn};

use crate::workspace_ingest::match_record;
use crate::workspace_outbox::{self, gzip_in_place};

const DIR_ENV: &str = "PHASE_DECISIONS_DIR";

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

    // Starts sending (and queues logs a restart left behind) when
    // PHASE_WORKSPACE_URL is set.
    workspace_outbox::get();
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
    if let Some(outbox) = workspace_outbox::get() {
        // The outbox compresses it when it sends it.
        outbox.add_decisions(&record_id, &path);
        return;
    }
    // Compress off the game's thread: this runs while the match is being closed.
    tokio::task::spawn_blocking(move || match gzip_in_place(&path) {
        Ok(gz) => info!(record = %record_id, path = %gz.display(), "decision log closed"),
        Err(error) => warn!(record = %record_id, %error, "could not compress decision log"),
    });
}
