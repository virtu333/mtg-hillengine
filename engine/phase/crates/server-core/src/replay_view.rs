//! Replay of a finished decision log for the team's replay viewer
//! (mtg-hillengine).
//!
//! [`replay_frames`] replays a log once (the same replay blind review uses,
//! [`crate::review`]) and returns one step per recorded action plus a step for
//! each position replay starts from (a game's first position, the position a
//! takeback went back to). Each step carries the board as one viewer saw it:
//! a seat's own projection, or that seat's projection with both hands face up
//! for after the match. Hidden piles stay hidden either way, and hidden cards
//! go out by pile slot, as on the live wire.
//!
//! Boards go out as patches: the first is the whole board, each later one
//! only what changed since the last board sent (see [`diff`]). A step replay
//! could not reproduce has no board (`null`), and the next board is patched
//! from the last one sent.

use std::sync::Arc;

use engine::database::CardDatabase;
use engine::game::concealment::{conceal_hidden_identities, concealed_json};
use engine::game::derived_views::derive_filtered_views;
use engine::game::match_flow::game_on_board;
use engine::game::{filter_state_for_viewer, filter_state_for_viewer_showing_hands};
use engine::types::game_state::{ActionResult, GameState};
use engine::types::identifiers::ObjectId;
use engine::types::player::PlayerId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::review::{
    action_label, read_lines, render_naming, replay, taken_back, timeline, visible, waiting_kind,
    Act, Visitor,
};

/// Bumped whenever the payload's shape changes.
pub const REPLAY_VERSION: u32 = 2;

/// Whose hands a replay shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplayHands {
    /// Only what the seat saw during the game.
    Seat,
    /// Both hands face up (after the match only). Libraries stay hidden.
    Both,
}

/// One viewer of a replay: the seat drawn at the bottom of the table, and
/// whose hands are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayView {
    pub seat: PlayerId,
    pub hands: ReplayHands,
}

/// What a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    /// A position replay starts from: a game's first position, or where a
    /// takeback or a gap left the game.
    Start,
    /// One recorded action.
    Act,
}

/// One step of the replay.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayStep {
    pub kind: StepKind,
    /// The action's ordinal in the log (the blind review anchor); absent on
    /// a start step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ordinal: Option<usize>,
    /// The action's line in the log; absent on a start step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// Who acted; absent on a start step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<u8>,
    pub game: u8,
    pub turn: u32,
    /// Whose turn it is on this step's board.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<u8>,
    /// What the actor was being asked (`Priority`, `DeclareBlockers`, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The public log text of what happened. Seats are written `P1`, `P2`.
    pub label: String,
    /// Nothing public happened: a pass that moved nothing worth a log line.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
    /// Replay reproduced the recorded game here (false: no board).
    pub verified: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub taken_back: bool,
    /// How long the actor looked at the position, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// Life totals by seat on this step's board.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub life: Vec<i32>,
}

/// A replay for one viewer.
#[derive(Debug, Clone, Serialize)]
pub struct ReplayFrames {
    pub v: u32,
    /// The build that recorded the game (`start` line), when known.
    pub build: Value,
    pub seat: u8,
    pub hands: ReplayHands,
    pub steps: Vec<ReplayStep>,
    /// One per step: `null` (no board), or a patch from the last board sent.
    pub frames: Vec<Value>,
}

/// How boards go out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameEncoding {
    /// Each board as a patch from the last board sent (what the viewer gets).
    Patch,
    /// Each board whole, as a one-operation patch (for checking patches).
    Whole,
}

/// Replay a finished log for one viewer.
pub fn replay_frames(
    text: &str,
    db: &Arc<CardDatabase>,
    view: ReplayView,
) -> Result<ReplayFrames, String> {
    replay_frames_encoded(text, db, view, FrameEncoding::Patch)
}

/// [`replay_frames`] with a choice of how boards are encoded.
pub fn replay_frames_encoded(
    text: &str,
    db: &Arc<CardDatabase>,
    view: ReplayView,
    encoding: FrameEncoding,
) -> Result<ReplayFrames, String> {
    let lines = read_lines(text)?;
    let mut visitor = FrameVisitor {
        view,
        encoding,
        steps: Vec::new(),
        frames: Vec::new(),
        last_board: None,
        shown_revision: None,
        shown_game: None,
        prompt: None,
        before_view: None,
    };
    replay(&lines, db, &mut visitor)?;
    let flags = taken_back(&lines);
    for step in &mut visitor.steps {
        if let Some(ordinal) = step.ordinal {
            step.taken_back = flags.get(ordinal).copied().unwrap_or(false);
        }
    }
    Ok(ReplayFrames {
        v: REPLAY_VERSION,
        build: build_of(text),
        seat: view.seat.0,
        hands: view.hands,
        steps: visitor.steps,
        frames: visitor.frames,
    })
}

fn build_of(text: &str) -> Value {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["t"] == "start")
        .map(|v| v["build"].clone())
        .unwrap_or(Value::Null)
}

struct FrameVisitor {
    view: ReplayView,
    encoding: FrameEncoding,
    steps: Vec<ReplayStep>,
    frames: Vec<Value>,
    /// The last board sent, which the next patch is taken against.
    last_board: Option<Value>,
    /// The engine revision of the board on the last step, while replay is on
    /// track: a `before` position at another revision starts a new step.
    shown_revision: Option<u64>,
    shown_game: Option<u8>,
    prompt: Option<String>,
    /// The viewer's projection of the position before the current action,
    /// for naming cards in its log text.
    before_view: Option<GameState>,
}

impl FrameVisitor {
    /// The position as this viewer sees it, before hidden cards are relabelled.
    fn projection(&self, state: &GameState) -> GameState {
        let ReplayView { seat, hands } = self.view;
        match hands {
            ReplayHands::Seat => filter_state_for_viewer(state, seat),
            ReplayHands::Both => filter_state_for_viewer_showing_hands(state, seat),
        }
    }

    fn board(&self, state: &GameState) -> Value {
        let seat = self.view.seat;
        let mut projection = self.projection(state);
        // The table reads the engine's presentation views (stack rows, the
        // turn, storm) from `derived`, as on the live wire: computed beside
        // the authoritative state, then relabelled like the board.
        let mut derived = derive_filtered_views(state, &projection, Some(seat));
        let concealment = conceal_hidden_identities(state, &mut projection, Some(seat));
        concealment.relabel_derived(&mut derived);
        let mut board = concealed_json(&projection).unwrap_or(Value::Null);
        if let Value::Object(fields) = &mut board {
            let derived = concealment
                .while_serializing(|| serde_json::to_value(&derived))
                .unwrap_or(Value::Null);
            fields.insert("derived".to_string(), derived);
        }
        board
    }

    fn push(&mut self, step: ReplayStep, state: Option<&GameState>) {
        let frame = match state {
            Some(state) => {
                let board = self.board(state);
                let mut ops = Vec::new();
                match (&self.last_board, self.encoding) {
                    (Some(last), FrameEncoding::Patch) => {
                        diff(last, &board, &mut Vec::new(), &mut ops)
                    }
                    _ => ops.push(json!([[], board])),
                }
                self.last_board = Some(board);
                Value::Array(ops)
            }
            None => Value::Null,
        };
        self.steps.push(step);
        self.frames.push(frame);
    }
}

fn life_of(state: &GameState) -> Vec<i32> {
    state.players.iter().map(|p| p.life).collect()
}

impl Visitor for FrameVisitor {
    fn before(&mut self, _act: &Act, state: &GameState) {
        self.prompt = Some(waiting_kind(state));
        self.before_view = Some(self.projection(state));
        if self.shown_revision == Some(state.state_revision) {
            return;
        }
        // A position replay starts from: the game's first, or one a takeback
        // or a gap left. Shown as its own step so the board never jumps.
        // The game the board holds: between games that is still the one that
        // just ended (sideboarding and the play/draw choice happen on it).
        let game = game_on_board(state);
        let label = if self.shown_game != Some(game) {
            format!("Game {game} begins")
        } else {
            "The game goes on from here".to_string()
        };
        self.shown_game = Some(game);
        self.shown_revision = Some(state.state_revision);
        self.push(
            ReplayStep {
                kind: StepKind::Start,
                ordinal: None,
                line: None,
                actor: None,
                game,
                turn: state.turn_number,
                active: Some(state.active_player.0),
                prompt: None,
                label,
                quiet: false,
                verified: true,
                taken_back: false,
                ms: None,
                life: life_of(state),
            },
            Some(state),
        );
    }

    fn applied(&mut self, act: &Act, state: &GameState, result: &ActionResult) {
        // A card is named only where this viewer's board showed it under
        // that name, before or after the action (as blind review does).
        let after_view = self.projection(state);
        let before_view = self.before_view.take();
        let named = |id: ObjectId, name: &str| {
            let shows = |view: &GameState| {
                view.objects
                    .get(&id)
                    .is_some_and(|o| visible(o) && o.name == name)
            };
            shows(&after_view) || before_view.as_ref().is_some_and(shows)
        };
        let text: Vec<String> = result
            .log_entries
            .iter()
            .filter(|e| timeline(e))
            .map(|e| render_naming(e, &named))
            .filter(|t| !t.is_empty())
            .collect();
        let quiet = text.is_empty();
        let label = if quiet {
            format!(
                "P{} {}",
                act.actor.0 + 1,
                action_label(&act.entry["action"]).to_lowercase()
            )
        } else {
            text.join(" · ")
        };
        self.shown_revision = Some(state.state_revision);
        // The action that ends a game belongs to that game, not the next.
        let game = game_on_board(state);
        self.shown_game = Some(game);
        let step = ReplayStep {
            kind: StepKind::Act,
            ordinal: Some(act.ordinal),
            line: Some(act.line),
            actor: Some(act.actor.0),
            game,
            turn: state.turn_number,
            active: Some(state.active_player.0),
            prompt: self.prompt.take(),
            label,
            quiet,
            verified: true,
            taken_back: false,
            ms: act.entry["ms"].as_u64(),
            life: life_of(state),
        };
        self.push(step, Some(state));
    }

    fn unverified(&mut self, act: &Act, _reason: &'static str) {
        self.shown_revision = None;
        let step = ReplayStep {
            kind: StepKind::Act,
            ordinal: Some(act.ordinal),
            line: Some(act.line),
            actor: Some(act.actor.0),
            game: act.game,
            turn: act.turn,
            active: None,
            prompt: self.prompt.take(),
            label: format!(
                "P{} {}",
                act.actor.0 + 1,
                action_label(&act.entry["action"]).to_lowercase()
            ),
            quiet: false,
            verified: false,
            taken_back: false,
            ms: act.entry["ms"].as_u64(),
            life: Vec::new(),
        };
        self.push(step, None);
    }

    fn takeback(&mut self, _marker: &Value) {
        self.shown_revision = None;
    }
}

/// Append to `out` the operations that turn `before` into `after`: `[path,
/// value]` sets the value at `path` (a list of object keys and array
/// indexes; `[]` is the whole document), `[path]` removes the key at `path`.
/// Arrays of the same length are patched item by item; an array whose length
/// changed is sent whole.
pub fn diff(before: &Value, after: &Value, path: &mut Vec<Value>, out: &mut Vec<Value>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(a), Value::Object(b)) => {
            for (key, value) in b {
                path.push(Value::String(key.clone()));
                match a.get(key) {
                    Some(old) => diff(old, value, path, out),
                    None => out.push(json!([path.clone(), value])),
                }
                path.pop();
            }
            for key in a.keys().filter(|k| !b.contains_key(*k)) {
                path.push(Value::String(key.clone()));
                out.push(json!([path.clone()]));
                path.pop();
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (index, (old, new)) in a.iter().zip(b).enumerate() {
                path.push(json!(index));
                diff(old, new, path, out);
                path.pop();
            }
        }
        _ => out.push(json!([path.clone(), after])),
    }
}

/// Apply [`diff`]'s operations (used by tests; the client has its own copy).
pub fn patch(doc: &mut Value, ops: &[Value]) {
    for op in ops {
        let Some(parts) = op.as_array() else { continue };
        let Some(path) = parts.first().and_then(Value::as_array) else {
            continue;
        };
        let value = parts.get(1);
        if path.is_empty() {
            if let Some(v) = value {
                *doc = v.clone();
            }
            continue;
        }
        let (last, parents) = path.split_last().expect("non-empty path");
        let mut target = &mut *doc;
        for key in parents {
            target = match key {
                Value::String(k) => &mut target[k.as_str()],
                Value::Number(n) => &mut target[n.as_u64().unwrap_or(0) as usize],
                _ => break,
            };
        }
        match (last, value) {
            (Value::String(k), Some(v)) => {
                target[k.as_str()] = v.clone();
            }
            (Value::String(k), None) => {
                if let Some(map) = target.as_object_mut() {
                    map.remove(k);
                }
            }
            (Value::Number(n), Some(v)) => {
                target[n.as_u64().unwrap_or(0) as usize] = v.clone();
            }
            _ => {}
        }
    }
}
