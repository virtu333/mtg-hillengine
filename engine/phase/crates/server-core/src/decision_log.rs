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
//!   match finishes and the file is closed (`{"t":"unfinished"}` when it is set
//!   aside without a result).
//!
//! The line format lives in the `decision-record` crate, shared with the
//! browser engine, which records games against the bot in the same format; the
//! header (`{"t":"start"}`) says where a log was written and who decided each
//! seat. This module is the server's file sink and the exporter.
//!
//! Snapshots hold hidden information (both hands, library order). That is what
//! makes exact replay possible; [`export_decisions`] turns a file into one row
//! per decision that carries only what the acting player could see.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use decision_record::{Accepted, Decider, Host, LogInfo};
use engine::database::CardDatabase;
use engine::game::replay::apply_recorded_action;
use engine::game::{rehydrate_game_from_card_db_with_finalization, CardDbRehydrationFinalization};
use engine::types::actions::GameAction;
use engine::types::game_state::{GameState, PersistedGameState, PersistedRestoreFinalization};
use engine::types::player::PlayerId;
use engine::types::replay::RecordedActionKind;
use serde_json::{json, Value};

use crate::game_log::format_timestamp;

pub use decision_record::{fingerprint, Cursor as DecisionCursor, DECISION_LOG_VERSION};

/// SHA-256 of the card data this server plays with, for the log header.
static CARD_DATA_SHA256: OnceLock<String> = OnceLock::new();

/// Name the card data this server loaded (lowercase hex SHA-256). Set once at
/// startup; later calls are ignored.
pub fn set_card_data_sha256(sha256: String) {
    let _ = CARD_DATA_SHA256.set(sha256);
}

/// Whether the file's last byte is a newline (an empty or unreadable file counts as ending one).
fn ends_with_newline(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return true;
    };
    let mut last = [0u8; 1];
    match file.seek(SeekFrom::End(-1)) {
        Ok(_) => file.read_exact(&mut last).is_err() || last[0] == b'\n',
        // Seeking before the start: the file is empty.
        Err(_) => true,
    }
}

/// Milliseconds since the Unix epoch: the clock think times are measured on.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The header of a server game's log: every seat is a person (the server
/// records no game with an AI seat, see `GameSession::records_decisions`).
fn start_line(game_code: &str, state: &GameState) -> Value {
    let info = LogInfo {
        game: game_code.to_string(),
        // The image that played the game (`PHASE_BUILD`, the git commit in
        // team images): replay with the same engine and card data.
        build: std::env::var("PHASE_BUILD").ok(),
        host: Host::Server,
        seats: vec![Decider::Human; state.players.len()],
        card_data_sha256: CARD_DATA_SHA256.get().cloned(),
    };
    decision_record::start_line(state, &info, &format_timestamp())
}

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

    /// Append one line, after the header `start` builds when the file is new.
    /// Errors are swallowed: logging never blocks a game.
    pub fn write(&self, game_code: &str, line: &Value, start: impl FnOnce() -> Value) {
        let Some(dir) = &self.dir else { return };
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        if !files.contains_key(game_code) {
            let path = Self::live_path(dir, game_code);
            let fresh = !path.exists();
            // A file left by a server that was stopped mid-write ends without
            // a newline: start on a new line, so only the cut-off line is lost.
            let cut_off = !fresh && !ends_with_newline(&path);
            let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) else {
                return;
            };
            let mut writer = BufWriter::new(file);
            if fresh {
                let _ = writeln!(writer, "{}", start());
            } else if cut_off {
                let _ = writeln!(writer);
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
        // The file exists, so no header is written.
        self.write(game_code, &end, || Value::Null);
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
    /// same code starts a file of its own. Its last line says so
    /// (`{"t":"unfinished"}`). Kept on disk, never uploaded.
    pub fn close_unfinished(&self, game_code: &str, reason: &str) -> Option<PathBuf> {
        let dir = self.dir.as_ref()?;
        let live = Self::live_path(dir, game_code);
        if !live.exists() {
            self.files
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(game_code);
            return None;
        }
        // The file exists, so no header is written.
        self.write(
            game_code,
            &decision_record::unfinished_line(reason, &format_timestamp()),
            || Value::Null,
        );
        self.files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(game_code);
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

/// What [`begin`] captures before an action is applied.
pub type PendingDecision = decision_record::Pending;

/// Before applying a human action: write a snapshot if the state moved since
/// the last recorded action, and capture the decision's context.
pub fn begin(
    log: &DecisionLog,
    cursor: &mut DecisionCursor,
    game_code: &str,
    state: &GameState,
) -> PendingDecision {
    let (pending, snapshot) = decision_record::begin(cursor, state, now_ms(), &format_timestamp());
    if let Some(snapshot) = snapshot {
        log.write(game_code, &snapshot, || start_line(game_code, state));
    }
    pending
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
    let kind = pending.interaction_kind(semantic_owner, action);
    let line = decision_record::record(
        cursor,
        pending,
        Accepted {
            actor,
            action,
            kind,
            state_after,
        },
        now_ms(),
        &format_timestamp(),
    );
    log.write(game_code, &line, || start_line(game_code, state_after));
}

/// A marker line (`takeback`, `concede`). The next action will snapshot,
/// because these change the state outside the recorded action stream.
pub fn mark(
    log: &DecisionLog,
    cursor: &mut DecisionCursor,
    game_code: &str,
    state: &GameState,
    line: Value,
) {
    let line = decision_record::mark(cursor, line, &format_timestamp());
    log.write(game_code, &line, || start_line(game_code, state));
}

#[cfg(test)]
pub(crate) fn snapshot_line(state: &GameState) -> Value {
    decision_record::snapshot_line(state, &format_timestamp())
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
    /// Lines that did not read (the server was stopped while writing one).
    /// Rows resume at the next snapshot.
    pub unreadable: usize,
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
        // A line cut off mid-write (possibly mid-character) is lost, and the
        // position with it until the next snapshot. The rest of the log is good.
        let entry: Option<Value> = match line {
            Ok(line) if line.trim().is_empty() => continue,
            Ok(line) => serde_json::from_str(&line).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => None,
            Err(e) => return Err(e.to_string()),
        };
        let Some(entry) = entry else {
            summary.unreadable += 1;
            state = None;
            continue;
        };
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
                    rows.push(dropped_row(&entry));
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
                    // Who made this decision: a person, or the bot (logs of
                    // games against the bot, and logs from before the header
                    // named deciders, which were all people).
                    "by": decider_of(&header, actor),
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
                let applied = apply_recorded_action(current, actor, kind, action);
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
                    rows.push(dropped_row(&entry));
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
    for row in rows.drain(..).filter(|row| !is_dropped(row)) {
        writeln!(out, "{row}").map_err(|e| e.to_string())?;
    }
    Ok(summary)
}

/// `human` or `bot` for a seat, from the log header. Version 1 headers named
/// no deciders; those logs only came from games between people.
fn decider_of(header: &Value, seat: PlayerId) -> Value {
    header["seats"][seat.0 as usize]
        .get("decider")
        .cloned()
        .unwrap_or_else(|| json!("human"))
}

/// A recorded action that could not be replayed. It is held among the rows
/// (and never written out) so a takeback marker that counts the recorded
/// actions it undid (`undone`) counts the same rows the server did.
fn dropped_row(entry: &Value) -> Value {
    json!({ "g": entry["g"], "turn": entry["turn"], "dropped": true })
}

fn is_dropped(row: &Value) -> bool {
    row["dropped"] == true
}

/// Flag the rows a takeback undid. An undo in a game against the bot names how
/// many recorded actions it took back (`undone`): the last that many rows not
/// already taken back. To a turn's start: every row of the game in progress
/// from that turn on. Otherwise (the default, and the only kind a shared
/// server offers): the requester's last action that changed the game, and
/// everything after it.
pub(crate) fn mark_taken_back(rows: &mut [Value], marker: &Value) {
    let Some(current_game) = rows.last().map(|r| r["g"].clone()) else {
        return;
    };
    let from = if let Some(undone) = marker["undone"].as_u64() {
        // An undo in a game against the bot says how many recorded actions
        // it took back: the last `undone` rows not already taken back.
        if undone == 0 {
            return;
        }
        let mut left = undone;
        Some(
            rows.iter()
                .rposition(|r| {
                    if r["takenBack"] == true {
                        return false;
                    }
                    left -= 1;
                    left == 0
                })
                .unwrap_or(0),
        )
    } else if let Some(turn) = marker["toTurn"].as_u64() {
        rows.iter()
            .position(|r| r["g"] == current_game && r["turn"].as_u64() >= Some(turn))
    } else if let Some(requester) = marker["requester"].as_u64() {
        // A row an earlier takeback already undid is not the requester's
        // last action: a second takeback in a row reaches the one before it.
        rows.iter().rposition(|r| {
            r["actor"].as_u64() == Some(requester)
                && r["takenBack"] != true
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
    for mut row in done.into_iter().filter(|row| !is_dropped(row)) {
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

    /// Two takebacks in a row by the same seat: the second undoes the play
    /// before the first one's, whether the marker counts the rows or names
    /// only the requester (an older log, or a server restarted in between).
    #[test]
    fn a_second_takeback_in_a_row_flags_the_play_before_the_first() {
        let rows = || {
            vec![
                row(0, 3, GameAction::PassPriority),
                row(1, 3, GameAction::PassPriority),
                row(1, 3, GameAction::PassPriority),
            ]
        };
        for (first, second) in [
            (
                json!({ "t": "takeback", "requester": 1, "undone": 1 }),
                json!({ "t": "takeback", "requester": 1, "undone": 1 }),
            ),
            (
                json!({ "t": "takeback", "requester": 1 }),
                json!({ "t": "takeback", "requester": 1 }),
            ),
        ] {
            let mut rows = rows();
            mark_taken_back(&mut rows, &first);
            let flagged: Vec<bool> = rows.iter().map(|r| r["takenBack"] == true).collect();
            assert_eq!(flagged, [false, false, true], "{first}");
            mark_taken_back(&mut rows, &second);
            let flagged: Vec<bool> = rows.iter().map(|r| r["takenBack"] == true).collect();
            assert_eq!(flagged, [false, true, true], "{second}");
        }
    }

    #[test]
    fn an_unfinished_log_is_set_aside_flagged_and_the_code_starts_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let log = DecisionLog::new(dir.path().to_path_buf()).unwrap();
        let start = || json!({ "t": "start" });
        log.write("ABCD", &json!({ "t": "act" }), start);
        let aside = log
            .close_unfinished("ABCD", "abandoned")
            .expect("the live file is set aside");
        assert!(aside.to_string_lossy().ends_with(".unfinished.jsonl"));
        let closed = std::fs::read_to_string(&aside).unwrap();
        let last: Value = serde_json::from_str(closed.lines().last().unwrap()).unwrap();
        assert_eq!(last["t"], "unfinished", "the file says it has no result");
        assert_eq!(last["reason"], "abandoned");
        assert!(log.files.lock().unwrap().is_empty());
        log.write("ABCD", &json!({ "t": "act" }), start);
        let fresh = std::fs::read_to_string(dir.path().join("ABCD.jsonl")).unwrap();
        assert!(
            fresh.lines().next().unwrap().contains("\"t\":\"start\""),
            "a reused code gets its own header"
        );
        assert!(log.close_unfinished("NOPE", "abandoned").is_none());
    }

    /// A server stopped while writing a line leaves the live file ending
    /// mid-line. The next server to write to it (the game came back from the
    /// database) starts on a new line, so only the cut-off line is lost.
    #[test]
    fn a_log_left_cut_off_mid_line_is_continued_on_a_new_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ABCD.jsonl");
        std::fs::write(&path, "{\"t\":\"start\"}\n{\"t\":\"act\",\"act").unwrap();
        let log = DecisionLog::new(dir.path().to_path_buf()).unwrap();
        log.write("ABCD", &json!({ "t": "snap" }), || json!({ "t": "start" }));
        log.write("ABCD", &json!({ "t": "act" }), || json!({ "t": "start" }));
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            [
                "{\"t\":\"start\"}",
                "{\"t\":\"act\",\"act",
                "{\"t\":\"snap\"}",
                "{\"t\":\"act\"}"
            ]
        );

        // A file that ends cleanly gets no blank line.
        let clean = dir.path().join("EFGH.jsonl");
        std::fs::write(&clean, "{\"t\":\"start\"}\n").unwrap();
        log.write("EFGH", &json!({ "t": "act" }), || json!({ "t": "start" }));
        assert_eq!(
            std::fs::read_to_string(&clean).unwrap(),
            "{\"t\":\"start\"}\n{\"t\":\"act\"}\n"
        );
    }
}
