//! Decision logs for training data (mtg-hillengine fork).
//!
//! One JSON object per line. The same lines are written by the game server
//! for games between teammates (server-core `decision_log`, which owns the
//! file sink and the exporter) and by the browser engine for games against the
//! bot (engine-wasm, which buffers them for the client to upload). Both go
//! through [`begin`] and [`record`] here, so a log replays the same way
//! whichever side wrote it.
//!
//! - `{"t":"start", ...}` the header, first line of every log: format version,
//!   engine and build, where the game ran (`host`), and per seat who decided
//!   (`human` or `bot` with the bot's settings) and its stops at the start;
//!   the match's help mode, decklists, match type, fixed stops, and the
//!   SHA-256 of the card data the game was played with.
//! - `{"t":"snap", ...}` the full authoritative state (`PersistedGameState`,
//!   with its random stream position), written before an action whenever the
//!   state moved since the last recorded action without being recorded.
//! - `{"t":"act", ...}` one accepted action: who, what, the game/turn/phase,
//!   think time (`ms`), how many engine revisions it advanced (`revs`) and a
//!   public fingerprint of the result (`fp`), which replay checks. `ms` runs
//!   from when the game began waiting on the actor, less any time the host
//!   held the answer back. It is absent when that moment is not known (the
//!   first action after a snapshot) and on an action from a seat the game was
//!   not waiting on (a setting changed during the other player's turn).
//! - markers: `takeback`, `concede`; `end` when the match is over;
//!   `unfinished` when a log is closed without a result.

pub mod record;

use std::collections::BTreeMap;

use engine::types::actions::GameAction;
use engine::types::game_state::{GameState, PersistedGameState};
use engine::types::match_config::{Decklists, MatchType};
use engine::types::player::PlayerId;
use engine::types::replay::RecordedActionKind;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Format of the lines. Bump on an incompatible change.
/// 2: header names who decided each seat, the match settings, the card data
/// hash and the host; act lines may carry `VerifiedAiPriorityPass`; logs
/// closed without a result end with an `unfinished` line.
pub const DECISION_LOG_VERSION: u32 = 2;

/// Where the game ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Host {
    /// The game server (games between teammates).
    Server,
    /// The player's browser (games against the bot).
    Browser,
}

/// Who made a seat's decisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decider", rename_all = "lowercase")]
pub enum Decider {
    Human,
    /// The engine's AI. `settings` is its difficulty label as the client ran
    /// it (for example `VeryHard+read=standard`).
    Bot {
        settings: String,
    },
}

impl Decider {
    pub fn is_human(&self) -> bool {
        matches!(self, Decider::Human)
    }
}

/// What the header needs besides the game state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogInfo {
    /// The game's id on its host (server game code, or the browser's game id).
    pub game: String,
    /// The build that played the game (`PHASE_BUILD`, a git commit in team
    /// images): replay with the same engine and card data.
    pub build: Option<String>,
    pub host: Host,
    /// One per seat, in seat order.
    pub seats: Vec<Decider>,
    /// SHA-256 (lowercase hex) of the card data the game was played with.
    pub card_data_sha256: Option<String>,
}

/// The header line.
pub fn start_line(state: &GameState, info: &LogInfo, ts: &str) -> Value {
    let seats: Vec<Value> = info
        .seats
        .iter()
        .enumerate()
        .map(|(seat, decider)| {
            let mut entry = serde_json::to_value(decider).unwrap_or_else(|_| json!({}));
            entry["seat"] = json!(seat);
            let stops = state.phase_stops.get(&PlayerId(seat as u8));
            entry["stops"] = serde_json::to_value(stops).unwrap_or(Value::Null);
            entry
        })
        .collect();
    let config = &state.match_config;
    json!({
        "t": "start",
        "v": DECISION_LOG_VERSION,
        "engine": { "name": "phase-rs", "version": env!("CARGO_PKG_VERSION") },
        "build": info.build,
        "host": info.host,
        "game": info.game,
        "ts": ts,
        "seats": seats,
        "format": record::workspace_format(state.format_config.format),
        "assist": config.assist.workspace_name(),
        "decklists": match config.decklists {
            Decklists::Closed => "closed",
            Decklists::Open => "open",
        },
        "match": match config.match_type {
            MatchType::Bo1 => "bo1",
            MatchType::Bo3 => "bo3",
        },
        "fixedStops": state.format_config.fixed_stops,
        "cardData": info.card_data_sha256.as_ref().map(|sha256| json!({ "sha256": sha256 })),
    })
}

/// Where a log stands. Runtime only: after a restart or a reload the next
/// action finds no revision and writes a snapshot.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Cursor {
    /// Engine `state_revision` after the last recorded action.
    last_revision: Option<u64>,
    /// When (ms, caller's clock) each seat the game is waiting on was asked
    /// what it is being asked now, as far as this log knows. Per seat: when
    /// both players answer at once (keeping a hand, sideboarding), the second
    /// answer's time runs from when both were asked, not from the first answer.
    asked_ms: BTreeMap<u8, u64>,
    /// How long the host itself kept the next answer back before applying it
    /// (ms). Taken off that answer's think time.
    held_ms: u64,
}

impl Cursor {
    /// The state is about to change outside the recorded stream (a takeback,
    /// a restore): the next action writes a snapshot.
    pub fn invalidate(&mut self) {
        self.last_revision = None;
    }

    /// The host kept the answer it is about to apply back for `ms` (the game
    /// server's pass hold). The player had answered that long before the
    /// action reaches [`begin`], so it is not think time.
    pub fn answer_was_held(&mut self, ms: u64) {
        self.held_ms = ms;
    }
}

/// What [`begin`] captures before an action is applied.
#[derive(Debug, Clone)]
pub struct Pending {
    /// When each waiting seat was asked, and when this answer came in.
    asked_ms: BTreeMap<u8, u64>,
    answered_ms: u64,
    /// The seats the game was waiting on before the action.
    waiting: Vec<u8>,
    revision_before: u64,
    game_number: u8,
    turn: u32,
    phase: Value,
    in_priority_window: bool,
}

impl Pending {
    /// How a submitted action is replayed. Same rule as the engine's replay
    /// recorder (engine-wasm `record_owned_action`): only a pass inside a
    /// priority window answered through an interaction is an owned pass.
    pub fn interaction_kind(
        &self,
        semantic_owner: Option<PlayerId>,
        action: &GameAction,
    ) -> RecordedActionKind {
        match semantic_owner {
            Some(owner) if self.in_priority_window && *action == GameAction::PassPriority => {
                RecordedActionKind::OwnedPriorityPass {
                    semantic_owner: owner,
                }
            }
            _ => RecordedActionKind::Submitted,
        }
    }
}

/// Before applying an action: the snapshot line to write first if the state
/// moved since the last recorded action, and the decision's context.
pub fn begin(
    cursor: &mut Cursor,
    state: &GameState,
    now_ms: u64,
    ts: &str,
) -> (Pending, Option<Value>) {
    let mut snapshot = None;
    if cursor.last_revision != Some(state.state_revision) {
        snapshot = Some(snapshot_line(state, ts));
        // Written once per position, even if this action is then rejected.
        cursor.last_revision = Some(state.state_revision);
        // We don't know when an unrecorded change happened; don't guess.
        cursor.asked_ms.clear();
    }
    let pending = Pending {
        asked_ms: cursor.asked_ms.clone(),
        answered_ms: now_ms.saturating_sub(std::mem::take(&mut cursor.held_ms)),
        waiting: waiting_seats(state),
        revision_before: state.state_revision,
        game_number: state.game_number,
        turn: state.turn_number,
        phase: serde_json::to_value(state.phase).unwrap_or(Value::Null),
        in_priority_window: engine::game::engine::priority_window_holder(state).is_some(),
    };
    (pending, snapshot)
}

/// The seats the game is waiting on (both, when both answer at once).
fn waiting_seats(state: &GameState) -> Vec<u8> {
    state
        .waiting_for
        .acting_players()
        .into_iter()
        .map(|player| player.0)
        .collect()
}

/// One accepted action.
pub struct Accepted<'a> {
    pub actor: PlayerId,
    pub action: &'a GameAction,
    pub kind: RecordedActionKind,
    pub state_after: &'a GameState,
}

/// After the action was accepted: its line. Advances the cursor.
pub fn record(
    cursor: &mut Cursor,
    pending: Pending,
    accepted: Accepted<'_>,
    now_ms: u64,
    ts: &str,
) -> Value {
    let Accepted {
        actor,
        action,
        kind,
        state_after,
    } = accepted;
    let mut line = json!({
        "t": "act",
        "ts": ts,
        "actor": actor.0,
        "g": pending.game_number,
        "turn": pending.turn,
        "phase": pending.phase,
        "action": action,
        // How far the engine's revision moved; replay must move it the same.
        "revs": state_after.state_revision.wrapping_sub(pending.revision_before),
        "fp": fingerprint(state_after),
    });
    if let Some(asked) = pending.asked_ms.get(&actor.0) {
        line["ms"] = json!(pending.answered_ms.saturating_sub(*asked));
    }
    if kind != RecordedActionKind::Submitted {
        line["kind"] = serde_json::to_value(kind).unwrap_or(Value::Null);
    }
    cursor.last_revision = Some(state_after.state_revision);
    // The actor is asked afresh if the game still waits on them. A seat that
    // was already being asked and still is keeps its time; if that time is not
    // known (the log picked the game up mid-question: a restart, a takeback),
    // it stays unknown and that seat's answer carries no `ms`.
    let waiting = waiting_seats(state_after);
    cursor
        .asked_ms
        .retain(|seat, _| *seat != actor.0 && waiting.contains(seat));
    for seat in waiting {
        if seat == actor.0 || !pending.waiting.contains(&seat) {
            cursor.asked_ms.entry(seat).or_insert(now_ms);
        }
    }
    line
}

/// A marker line (`takeback`, `concede`). The next action writes a snapshot,
/// because these change the state outside the recorded action stream.
pub fn mark(cursor: &mut Cursor, mut line: Value, ts: &str) -> Value {
    line["ts"] = json!(ts);
    cursor.invalidate();
    line
}

/// The closing line of a finished match: the workspace match record's id,
/// seats and games, so the exporter can label each decision with who won.
pub fn end_line(match_record: &Value, sandbox: bool, ts: &str) -> Value {
    json!({
        "t": "end",
        "recordId": match_record["recordId"],
        "seats": match_record["seats"],
        "games": match_record["games"],
        "sandbox": sandbox,
        "ts": ts,
    })
}

/// The closing line of a log that will never get a result (abandoned, or the
/// game left its host).
pub fn unfinished_line(reason: &str, ts: &str) -> Value {
    json!({ "t": "unfinished", "reason": reason, "ts": ts })
}

/// RFC 3339 UTC timestamp with milliseconds for `epoch_ms` (milliseconds
/// since the Unix epoch), the form every log line's `ts` takes.
pub fn timestamp(epoch_ms: u64) -> String {
    let secs = epoch_ms / 1000;
    let millis = epoch_ms % 1000;
    let days = secs / 86400;
    let time_of_day = secs % 86400;
    let hours = time_of_day / 3600;
    let minutes = (time_of_day % 3600) / 60;
    let seconds = time_of_day % 60;

    // Civil date from day count (algorithm from Howard Hinnant).
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };

    format!("{y:04}-{m:02}-{d:02}T{hours:02}:{minutes:02}:{seconds:02}.{millis:03}Z")
}

/// A short public summary of a position (game, turn, step, life, zone sizes),
/// recorded live and recomputed on replay to catch a replay that went
/// somewhere else.
pub fn fingerprint(state: &GameState) -> String {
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

/// The full state, with its random stream position, so replay draws the same
/// cards and shuffles the same way.
pub fn snapshot_line(state: &GameState, ts: &str) -> Value {
    let mut copy = state.clone();
    // `rng` itself is not serialized; its position is.
    copy.capture_rng_word_pos();
    json!({
        "t": "snap",
        "ts": ts,
        "rev": state.state_revision,
        "state": PersistedGameState::capture(copy),
    })
}

/// A log kept in memory, for a host with no file sink (the browser engine).
/// The caller drains finished lines with [`Recorder::drain`] and stores them.
#[derive(Debug, Clone)]
pub struct Recorder {
    info: LogInfo,
    /// Display names for the end line's seats, in seat order.
    names: Vec<String>,
    cursor: Cursor,
    pending: Option<Pending>,
    lines: Vec<String>,
    /// Actions written by this recorder and not taken back.
    acts: usize,
    /// Saved undo positions (the caller's key for each) and how many actions
    /// had been written when each was saved, newest last.
    checkpoints: Vec<(u64, usize)>,
    /// The header has been written (in this recorder or, on resume, before).
    started: bool,
    ended: bool,
    /// The game was changed by hand (debug tools) at some point.
    edited: bool,
}

impl Recorder {
    /// A new log. `resumed` continues one whose header and earlier lines were
    /// already drained (a reload): no header is written, and the first action
    /// writes a snapshot.
    pub fn new(info: LogInfo, names: Vec<String>, resumed: bool) -> Self {
        Self {
            info,
            names,
            cursor: Cursor::default(),
            pending: None,
            lines: Vec::new(),
            acts: 0,
            checkpoints: Vec::new(),
            started: resumed,
            ended: false,
            edited: false,
        }
    }

    pub fn info(&self) -> &LogInfo {
        &self.info
    }

    pub fn is_ended(&self) -> bool {
        self.ended
    }

    fn push(&mut self, line: &Value) {
        self.lines.push(line.to_string());
    }

    fn ensure_started(&mut self, state: &GameState, ts: &str) {
        if !self.started {
            let header = start_line(state, &self.info, ts);
            self.push(&header);
            self.started = true;
        }
    }

    /// Before an action is applied. A no-op once the match has ended.
    pub fn begin(&mut self, state: &GameState, now_ms: u64) {
        if self.ended {
            return;
        }
        let ts = &timestamp(now_ms);
        self.ensure_started(state, ts);
        let (pending, snapshot) = begin(&mut self.cursor, state, now_ms, ts);
        if let Some(snapshot) = snapshot {
            self.push(&snapshot);
        }
        self.pending = Some(pending);
    }

    /// The action [`Recorder::begin`] was called for was accepted. Without a
    /// matching `begin` there is nothing to record.
    pub fn record(&mut self, accepted: Accepted<'_>, now_ms: u64) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let line = record(
            &mut self.cursor,
            pending,
            accepted,
            now_ms,
            &timestamp(now_ms),
        );
        self.push(&line);
        self.acts += 1;
    }

    /// How the pending action is replayed when it came through the
    /// interaction path (see [`Pending::interaction_kind`]).
    pub fn interaction_kind(
        &self,
        semantic_owner: Option<PlayerId>,
        action: &GameAction,
    ) -> RecordedActionKind {
        self.pending
            .as_ref()
            .map_or(RecordedActionKind::Submitted, |p| {
                p.interaction_kind(semantic_owner, action)
            })
    }

    fn mark_line(&mut self, line: Value, now_ms: u64) {
        let line = mark(&mut self.cursor, line, &timestamp(now_ms));
        self.push(&line);
    }

    /// An undo position was saved, under the caller's `key` (any stable
    /// identity of the saved position, such as a hash of its bytes).
    pub fn checkpoint(&mut self, key: u64) {
        const KEPT: usize = 256;
        self.checkpoints.retain(|(saved, _)| *saved != key);
        self.checkpoints.push((key, self.acts));
        if self.checkpoints.len() > KEPT {
            self.checkpoints.remove(0);
        }
    }

    /// The game went back to the position saved under `key`: every action
    /// written after it was taken back. The `takeback` line says how many
    /// (`undone`), so the exporter flags exactly those, however far back the
    /// undo went. A position saved before this recorder started (a reload)
    /// is unknown: the line has no count and the exporter falls back to the
    /// requester's last action.
    pub fn undo_to(&mut self, key: u64, requester: Option<usize>, now_ms: u64) {
        self.pending = None;
        if self.ended || !self.started {
            self.cursor.invalidate();
            return;
        }
        let saved = self
            .checkpoints
            .iter()
            .rev()
            .find(|(saved, _)| *saved == key)
            .map(|(_, acts)| *acts);
        let mut line = serde_json::json!({ "t": "takeback" });
        if let Some(saved) = saved {
            line["undone"] = serde_json::json!(self.acts.saturating_sub(saved));
            self.acts = saved.min(self.acts);
            // Positions saved after this one were taken back with it.
            self.checkpoints.retain(|(_, acts)| *acts <= saved);
        }
        if let Some(seat) = requester {
            line["requester"] = serde_json::json!(seat);
        }
        self.mark_line(line, now_ms);
    }

    /// A concession, and the `end` line when it finished the match.
    pub fn concede(&mut self, state: &GameState, actor: PlayerId, now_ms: u64) {
        if self.ended {
            return;
        }
        self.pending = None;
        self.ensure_started(state, &timestamp(now_ms));
        self.mark_line(
            serde_json::json!({ "t": "concede", "actor": actor.0 }),
            now_ms,
        );
        self.finish_if_over(state, now_ms);
    }

    /// Whether the game was changed by hand at any point this recorder knows of.
    pub fn is_edited(&self) -> bool {
        self.edited
    }

    /// A resumed log whose earlier part was edited: its end line still says so.
    pub fn carry_edit(&mut self) {
        self.edited = true;
    }

    /// The game was changed by hand (debug tools): an `edit` marker, the next
    /// action writes a snapshot, and the end line says the game was edited.
    pub fn note_edit(&mut self, now_ms: u64) {
        self.pending = None;
        self.edited = true;
        if self.ended || !self.started {
            self.cursor.invalidate();
            return;
        }
        self.mark_line(serde_json::json!({ "t": "edit" }), now_ms);
    }

    /// The state changed outside the recorded stream without anything to mark
    /// (a restore): the next action writes a snapshot.
    pub fn invalidate(&mut self) {
        self.cursor.invalidate();
        self.pending = None;
    }

    /// Write the `end` line once the match is over; its `recordId` names the
    /// log to whoever stores it, and `sandbox` says whether the game was
    /// edited by hand. Returns whether the log ended now.
    pub fn finish_if_over(&mut self, state: &GameState, now_ms: u64) -> bool {
        if self.ended {
            return false;
        }
        let record_id = record::record_id(&self.info.game, None, state.rng_seed);
        let Some(match_record) = record::match_record(state, &record_id, &self.names) else {
            return false;
        };
        let ts = timestamp(now_ms);
        self.ensure_started(state, &ts);
        let line = end_line(&match_record, self.edited, &ts);
        self.push(&line);
        self.ended = true;
        true
    }

    /// The lines written since the last drain.
    pub fn drain(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }
}
