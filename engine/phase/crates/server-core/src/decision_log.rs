//! Per-match decision log for training data (mtg-hillengine).
//!
//! Off unless the transport wires in a real sink (`phase-server` does, from
//! `PHASE_DECISIONS_DIR`). When on, every action a human seat submits in a game
//! with no AI seat is appended to `{dir}/{game_code}.jsonl`, one JSON object
//! per line:
//!
//! - `{"t":"snap", ...}` the full authoritative state (`PersistedGameState`),
//!   written before an action whenever the state moved since the last recorded
//!   action without being recorded: the first action of a match, after a
//!   takeback, after a server restart, after a sandbox edit. Replay always
//!   starts from the latest snapshot, so the file stays replayable whatever
//!   happened in between.
//! - `{"t":"act", ...}` one accepted human action: who, what, the
//!   game/turn/phase it was taken in, how long the player had been looking at
//!   the position (`ms`), and how many engine state revisions it advanced
//!   (`revs`), which replay checks to catch a desync.
//! - `{"t":"takeback"}`, `{"t":"concede"}` markers, and `{"t":"end"}` when the
//!   match finishes and the file is closed.
//!
//! Snapshots hold hidden information (both hands, library order). That is what
//! makes exact replay possible; [`export_decisions`] turns a file into one row
//! per decision that carries only what the acting player could see.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use engine::database::CardDatabase;
use engine::game::engine::{apply, apply_interaction, priority_window_holder};
use engine::game::{rehydrate_game_from_card_db_with_finalization, CardDbRehydrationFinalization};
use engine::types::actions::GameAction;
use engine::types::game_state::{GameState, PersistedGameState, PersistedRestoreFinalization};
use engine::types::player::PlayerId;
use engine::types::replay::RecordedActionKind;
use serde_json::{json, Value};

use crate::game_log::format_timestamp;

/// Format of the lines this module writes. Bump on an incompatible change.
pub const DECISION_LOG_VERSION: u32 = 1;

/// Shared sink: one append-only file per live game.
#[derive(Default)]
pub struct DecisionLog {
    dir: Option<PathBuf>,
    files: Mutex<HashMap<String, BufWriter<File>>>,
}

impl DecisionLog {
    /// A sink writing under `dir`, created if missing. `None` if it can't be.
    pub fn new(dir: PathBuf) -> Option<Self> {
        std::fs::create_dir_all(&dir).ok()?;
        Some(Self {
            dir: Some(dir),
            files: Mutex::default(),
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.dir.is_some()
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    fn live_path(dir: &Path, game_code: &str) -> PathBuf {
        dir.join(format!("{}.jsonl", safe_name(game_code)))
    }

    /// Append one line. Errors are swallowed: logging never blocks a game.
    pub fn write(&self, game_code: &str, line: &Value) {
        let Some(dir) = &self.dir else { return };
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        if !files.contains_key(game_code) {
            let path = Self::live_path(dir, game_code);
            let fresh = !path.exists();
            let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) else {
                return;
            };
            let mut writer = BufWriter::new(file);
            if fresh {
                let header = json!({
                    "t": "start",
                    "v": DECISION_LOG_VERSION,
                    "engine": { "name": "phase-rs", "version": env!("CARGO_PKG_VERSION") },
                    // The image that played the game (`PHASE_BUILD`, the git commit
                    // in team images): replay with the same engine and card data.
                    "build": std::env::var("PHASE_BUILD").ok(),
                    "game": game_code,
                    "ts": format_timestamp(),
                });
                let _ = writeln!(writer, "{header}");
            }
            files.insert(game_code.to_string(), writer);
        }
        if let Some(writer) = files.get_mut(game_code) {
            let _ = writeln!(writer, "{line}");
            let _ = writer.flush();
        }
    }

    /// Close a finished match's file: append the `end` line and rename it to
    /// `{record_id}.jsonl`. Returns the closed file, or `None` when nothing was
    /// recorded for this game.
    pub fn finish(&self, game_code: &str, record_id: &str, end: Value) -> Option<PathBuf> {
        let dir = self.dir.as_ref()?;
        let live = Self::live_path(dir, game_code);
        if !live.exists() {
            return None;
        }
        self.write(game_code, &end);
        self.files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(game_code);
        let done = dir.join(format!("{}.jsonl", safe_name(record_id)));
        std::fs::rename(&live, &done).ok()?;
        Some(done)
    }
}

impl DecisionLog {
    /// Close a game's log that will never get a match record (abandoned, or
    /// the game left this server): drop its handle and set the file aside as
    /// `{game_code}-{unix seconds}.unfinished.jsonl`, so a later game with the
    /// same code starts a file of its own. Kept on disk, never uploaded.
    pub fn close_unfinished(&self, game_code: &str) -> Option<PathBuf> {
        let dir = self.dir.as_ref()?;
        self.files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(game_code);
        let live = Self::live_path(dir, game_code);
        if !live.exists() {
            return None;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let aside = dir.join(format!("{}-{secs}.unfinished.jsonl", safe_name(game_code)));
        std::fs::rename(&live, &aside).ok()?;
        Some(aside)
    }
}

/// File-name-safe form of an id.
pub fn safe_name(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Per-session bookkeeping. Not persisted: after a restart the first action
/// finds no cursor and writes a snapshot.
#[derive(Debug, Default, Clone)]
pub struct DecisionCursor {
    /// Engine `state_revision` after the last recorded action.
    last_revision: Option<u64>,
    /// When the state last changed as far as this log knows.
    last_change: Option<Instant>,
}

/// What [`begin`] captures before an action is applied.
#[derive(Debug, Clone)]
pub struct PendingDecision {
    think_ms: Option<u128>,
    revision_before: u64,
    game_number: u8,
    turn: u32,
    phase: Value,
    in_priority_window: bool,
}

/// Before applying a human action: write a snapshot if the state moved since
/// the last recorded action, and capture the decision's context.
pub fn begin(
    log: &DecisionLog,
    cursor: &mut DecisionCursor,
    game_code: &str,
    state: &GameState,
) -> PendingDecision {
    let now = Instant::now();
    if cursor.last_revision != Some(state.state_revision) {
        log.write(game_code, &snapshot_line(state));
        // Written once per position, even if this action is then rejected.
        cursor.last_revision = Some(state.state_revision);
        // We don't know when an unrecorded change happened; don't guess.
        cursor.last_change = None;
    }
    let think_ms = cursor
        .last_change
        .map(|at| now.duration_since(at).as_millis());
    PendingDecision {
        think_ms,
        revision_before: state.state_revision,
        game_number: state.game_number,
        turn: state.turn_number,
        phase: serde_json::to_value(state.phase).unwrap_or(Value::Null),
        in_priority_window: priority_window_holder(state).is_some(),
    }
}

/// One accepted action, ready to append.
pub struct AcceptedDecision<'a> {
    pub pending: PendingDecision,
    pub actor: PlayerId,
    pub action: &'a GameAction,
    /// The seat an interaction answered for, when the action came through the
    /// interaction path.
    pub semantic_owner: Option<PlayerId>,
    pub state_after: &'a GameState,
}

/// After the action was accepted: append it and advance the cursor.
pub fn record(
    log: &DecisionLog,
    cursor: &mut DecisionCursor,
    game_code: &str,
    decision: AcceptedDecision<'_>,
) {
    let AcceptedDecision {
        pending,
        actor,
        action,
        semantic_owner,
        state_after,
    } = decision;
    // Same rule as the engine's replay recorder (engine-wasm
    // `record_owned_action`): only a pass inside a priority window answered
    // through an interaction is an owned pass.
    let kind = match semantic_owner {
        Some(owner) if pending.in_priority_window && *action == GameAction::PassPriority => {
            RecordedActionKind::OwnedPriorityPass {
                semantic_owner: owner,
            }
        }
        _ => RecordedActionKind::Submitted,
    };
    let mut line = json!({
        "t": "act",
        "ts": format_timestamp(),
        "actor": actor.0,
        "g": pending.game_number,
        "turn": pending.turn,
        "phase": pending.phase,
        "action": action,
        // How far the engine's revision moved; replay must move it the same.
        "revs": state_after.state_revision.wrapping_sub(pending.revision_before),
        "fp": fingerprint(state_after),
    });
    if let Some(ms) = pending.think_ms {
        line["ms"] = json!(ms as u64);
    }
    if kind != RecordedActionKind::Submitted {
        line["kind"] = serde_json::to_value(kind).unwrap_or(Value::Null);
    }
    log.write(game_code, &line);
    cursor.last_revision = Some(state_after.state_revision);
    cursor.last_change = Some(Instant::now());
}

/// A marker line (`takeback`, `concede`). The next action will snapshot,
/// because these change the state outside the recorded action stream.
pub fn mark(log: &DecisionLog, cursor: &mut DecisionCursor, game_code: &str, mut line: Value) {
    line["ts"] = json!(format_timestamp());
    log.write(game_code, &line);
    cursor.last_revision = None;
}

/// A short public summary of a position (game, turn, step, life, zone sizes),
/// recorded live and recomputed on replay to catch a replay that went
/// somewhere else.
pub(crate) fn fingerprint(state: &GameState) -> String {
    let mut fp = format!(
        "{}/{}/{:?}/{}/{}/{}",
        state.game_number,
        state.turn_number,
        state.phase,
        state.battlefield.len(),
        state.stack.len(),
        state.exile.len()
    );
    for player in &state.players {
        fp.push_str(&format!(
            "|{},{},{},{}",
            player.life,
            player.hand.len(),
            player.library.len(),
            player.graveyard.len()
        ));
    }
    fp
}

pub(crate) fn snapshot_line(state: &GameState) -> Value {
    let mut copy = state.clone();
    // `rng` itself is not serialized; its position is. Capture it so replay
    // draws the same cards and shuffles the same way.
    copy.capture_rng_word_pos();
    json!({
        "t": "snap",
        "ts": format_timestamp(),
        "rev": state.state_revision,
        "state": PersistedGameState::capture(copy),
    })
}

// ---------------------------------------------------------------------------
// Export: replay a decision file into one training row per decision.
// ---------------------------------------------------------------------------

/// Restore a snapshot's state, keeping its random stream.
pub fn restore_snapshot(state: Value, db: &Arc<CardDatabase>) -> Result<GameState, String> {
    let persisted: PersistedGameState =
        serde_json::from_value(state).map_err(|e| format!("snapshot does not decode: {e}"))?;
    persisted
        .prepare_for_restore(PersistedRestoreFinalization::DeferUntilRehydrated)
        .map_err(|e| e.to_string())?
        .finalize_after_rehydration(|state| {
            state.all_card_names = db.card_names();
            rehydrate_game_from_card_db_with_finalization(
                state,
                db,
                CardDbRehydrationFinalization::Defer,
            );
            engine::game::install_card_db(state, Arc::clone(db));
            state.rehydrate_rng();
            Ok(())
        })
        .map_err(|e| e.to_string())
}

/// What to put in each exported row.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExportOptions {
    /// Leave out the acting player's view of the state (much smaller rows).
    pub no_view: bool,
    /// Leave out the list of legal actions.
    pub no_legal: bool,
}

/// Summary of one exported file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    pub decisions: usize,
    pub snapshots: usize,
    /// Actions skipped because replay disagreed with the recording.
    pub desynced: usize,
}

/// Replay a decision log and write one JSON row per recorded decision to `out`.
///
/// Each row holds what the acting player could see right before deciding
/// (`view`: the engine's own per-player filter, the same one the server sends
/// that player), the engine's legal actions at that point, the action taken,
/// think time, and once known, who won that game. Rows of a decision a player
/// later took back carry `takenBack: true`.
pub fn export_decisions(
    input: impl BufRead,
    db: &Arc<CardDatabase>,
    options: ExportOptions,
    out: &mut impl Write,
) -> Result<ExportSummary, String> {
    let mut summary = ExportSummary::default();
    let mut header = Value::Null;
    let mut state: Option<GameState> = None;
    // Rows are held until the game they belong to ends, so each can carry the result.
    let mut rows: Vec<Value> = Vec::new();
    let mut index = 0usize;

    for (line_no, line) in input.lines().enumerate() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let entry: Value = serde_json::from_str(&line)
            .map_err(|e| format!("line {}: not JSON: {e}", line_no + 1))?;
        match entry["t"].as_str() {
            Some("start") => header = entry,
            Some("snap") => {
                summary.snapshots += 1;
                state = Some(restore_snapshot(entry["state"].clone(), db)?);
            }
            Some("takeback") => {
                mark_taken_back(&mut rows, &entry);
                state = None;
            }
            Some("concede") => state = None,
            Some("act") => {
                let Some(current) = state.as_mut() else {
                    // No snapshot since the last unrecorded change: can't replay.
                    summary.desynced += 1;
                    continue;
                };
                let actor = PlayerId(entry["actor"].as_u64().unwrap_or(0) as u8);
                let action: GameAction = serde_json::from_value(entry["action"].clone())
                    .map_err(|e| format!("line {}: action does not decode: {e}", line_no + 1))?;
                let kind: RecordedActionKind = entry
                    .get("kind")
                    .map(|k| serde_json::from_value(k.clone()))
                    .transpose()
                    .map_err(|e| format!("line {}: kind does not decode: {e}", line_no + 1))?
                    .unwrap_or_default();

                let mut row = json!({
                    "game": header["game"],
                    "i": index,
                    "actor": actor.0,
                    "g": entry["g"],
                    "turn": entry["turn"],
                    "phase": entry["phase"],
                    "ts": entry["ts"],
                    "action": entry["action"],
                });
                if let Some(ms) = entry.get("ms") {
                    row["ms"] = ms.clone();
                }
                if !options.no_legal {
                    // The actor's own options, as the server offered them (CR 103.5
                    // simultaneous decisions included).
                    let (legal, _, _) =
                        engine::ai_support::legal_actions_for_viewer(current, actor);
                    row["chosenListed"] = json!(legal.contains(&action));
                    row["legal"] = serde_json::to_value(&legal).unwrap_or(Value::Null);
                }
                if !options.no_view {
                    // The actor's view as the server sent it: hidden cards the
                    // actor can't identify go out by pile slot, so a row never
                    // ties a card in a hidden zone to where it was seen.
                    let mut view = crate::filter::filter_state_for_player(current, actor);
                    engine::game::concealment::conceal_hidden_identities(
                        current,
                        &mut view,
                        Some(actor),
                    );
                    row["view"] =
                        engine::game::concealment::concealed_json(&view).unwrap_or(Value::Null);
                }

                let game_before = current.game_number;
                let revision_before = current.state_revision;
                let applied = match kind {
                    RecordedActionKind::OwnedPriorityPass { semantic_owner } => {
                        apply_interaction(current, actor, semantic_owner, action)
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    }
                    _ => apply(current, actor, action)
                        .map(|_| ())
                        .map_err(|e| e.to_string()),
                };
                let recorded_steps = entry["revs"].as_u64();
                let replayed_steps = current.state_revision.wrapping_sub(revision_before);
                let in_step = applied.is_ok()
                    && recorded_steps == Some(replayed_steps)
                    && entry["fp"].as_str() == Some(fingerprint(current).as_str());
                if !in_step {
                    // Replay disagrees with the live game. Drop this row and stop
                    // replaying until the next snapshot rather than emit wrong views.
                    summary.desynced += 1;
                    state = None;
                    continue;
                }
                index += 1;
                summary.decisions += 1;
                rows.push(row);
                // A game ended (the next one started, or the match is over).
                let finished_game = current
                    .match_games
                    .as_deref()
                    .and_then(|games| games.iter().find(|g| g.game_number == game_before))
                    .cloned();
                if let Some(result) = finished_game {
                    flush_rows(&mut rows, game_before, result.winner, out)?;
                }
            }
            Some("end") => {
                if let Some(games) = entry["games"].as_array() {
                    for game in games {
                        let number = game["number"].as_u64().unwrap_or(0) as u8;
                        let winner = game["winner"].as_u64().map(|w| PlayerId(w as u8));
                        flush_rows(&mut rows, number, winner, out)?;
                    }
                }
            }
            _ => {}
        }
    }
    // Whatever is left belongs to a game with no recorded result.
    for row in rows.drain(..) {
        writeln!(out, "{row}").map_err(|e| e.to_string())?;
    }
    Ok(summary)
}

/// Flag the rows a takeback undid. To a turn's start: every row of the game in
/// progress from that turn on. Otherwise (the default, and the only kind a
/// shared server offers): the requester's last action that changed the game,
/// and everything after it.
pub(crate) fn mark_taken_back(rows: &mut [Value], marker: &Value) {
    let Some(current_game) = rows.last().map(|r| r["g"].clone()) else {
        return;
    };
    let from = if let Some(turn) = marker["toTurn"].as_u64() {
        rows.iter()
            .position(|r| r["g"] == current_game && r["turn"].as_u64() >= Some(turn))
    } else if let Some(requester) = marker["requester"].as_u64() {
        rows.iter().rposition(|r| {
            r["actor"].as_u64() == Some(requester)
                && !serde_json::from_value::<GameAction>(r["action"].clone())
                    .is_ok_and(|a| a.is_actor_scoped_preference())
        })
    } else {
        None
    };
    if let Some(from) = from {
        for row in &mut rows[from..] {
            row["takenBack"] = json!(true);
        }
    }
}

fn flush_rows(
    rows: &mut Vec<Value>,
    game_number: u8,
    winner: Option<PlayerId>,
    out: &mut impl Write,
) -> Result<(), String> {
    let (done, rest): (Vec<Value>, Vec<Value>) = rows
        .drain(..)
        .partition(|r| r["g"].as_u64() == Some(game_number as u64));
    *rows = rest;
    for mut row in done {
        row["winner"] = json!(winner.map(|w| w.0));
        if let Some(w) = winner {
            row["won"] = json!(row["actor"].as_u64() == Some(w.0 as u64));
        }
        writeln!(out, "{row}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(actor: u8, turn: u32, action: GameAction) -> Value {
        json!({ "g": 1, "actor": actor, "turn": turn, "action": action })
    }

    #[test]
    fn a_takeback_flags_the_undone_action_and_everything_after_it() {
        let preference = GameAction::CancelAutoPass;
        assert!(preference.is_actor_scoped_preference());
        let mut rows = vec![
            row(0, 3, GameAction::PassPriority),
            row(1, 3, GameAction::PassPriority),
            row(0, 4, GameAction::PassPriority),
            row(1, 4, GameAction::PassPriority),
            row(0, 4, preference),
        ];
        mark_taken_back(&mut rows, &json!({ "t": "takeback", "requester": 0 }));
        let flagged: Vec<bool> = rows.iter().map(|r| r["takenBack"] == true).collect();
        // Seat 0's last game action is row 2; the preference after it doesn't count
        // as the undone action, but is after it.
        assert_eq!(flagged, [false, false, true, true, true]);

        let mut rows: Vec<Value> = (1..=5)
            .map(|t| row(t as u8 % 2, t, GameAction::PassPriority))
            .collect();
        mark_taken_back(
            &mut rows,
            &json!({ "t": "takeback", "requester": 1, "toTurn": 4 }),
        );
        let flagged: Vec<bool> = rows.iter().map(|r| r["takenBack"] == true).collect();
        assert_eq!(flagged, [false, false, false, true, true]);
    }

    #[test]
    fn an_unfinished_log_is_set_aside_and_the_code_starts_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let log = DecisionLog::new(dir.path().to_path_buf()).unwrap();
        log.write("ABCD", &json!({ "t": "act" }));
        let aside = log
            .close_unfinished("ABCD")
            .expect("the live file is set aside");
        assert!(aside.to_string_lossy().ends_with(".unfinished.jsonl"));
        assert!(log.files.lock().unwrap().is_empty());
        log.write("ABCD", &json!({ "t": "act" }));
        let fresh = std::fs::read_to_string(dir.path().join("ABCD.jsonl")).unwrap();
        assert!(
            fresh.lines().next().unwrap().contains("\"t\":\"start\""),
            "a reused code gets its own header"
        );
        assert!(log.close_unfinished("NOPE").is_none());
    }
}
