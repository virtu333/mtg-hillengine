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
//! A seat's own view shows what that seat was shown live: while the other
//! seat was putting a spell or ability on the stack under fixed stops, the
//! board from before the play, and none of its steps (see
//! [`crate::cast_hold`]). The play's lines come with the step that made it; a
//! play its maker backed out of has no step at all. The both-hands view shows
//! every step.
//!
//! Boards go out as patches: the first is the whole board, each later one
//! only what changed since the last board sent (see [`diff`]). A step replay
//! could not reproduce has no board (`null`), and the next board is patched
//! from the last one sent.

use std::sync::Arc;

use engine::database::CardDatabase;
use engine::game::concealment::{conceal_hidden_identities, concealed_json};
use engine::game::derived_views::derive_filtered_views;
use engine::game::match_flow::{apply_trusted_match_forfeit, game_on_board};
use engine::game::{filter_state_for_viewer, filter_state_for_viewer_showing_hands};
use engine::types::actions::GameAction;
use engine::types::game_state::{ActionResult, GameState};
use engine::types::identifiers::ObjectId;
use engine::types::log::GameLogEntry;
use engine::types::match_config::MatchForfeitCause;
use engine::types::player::PlayerId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cast_hold::{CastHold, CastView, Transition};
use crate::review::{
    action_label, read_lines, render_naming, replay, taken_back, timeline, visible, waiting_kind,
    Act, Visitor,
};

/// Bumped whenever the payload's shape changes.
pub const REPLAY_VERSION: u32 = 4;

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
    /// A priority pass that moved nothing worth a log line. Other decisions
    /// without a log line (a keep, a choice, a land tapped for mana) are not
    /// quiet: they are decisions the viewer may want to stop on.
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
        hold: SeatHold::new(view.seat),
        held_at_concede: None,
        lost_in_hidden_play: false,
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
    /// Plays the other seat made under fixed stops, tracked as the live
    /// server tracks them (seat views only).
    hold: SeatHold,
    /// The board a play under way by the other seat hid, when a match
    /// concession came (`before_concede`).
    held_at_concede: Option<GameState>,
    /// Replay lost track while the other seat may have had a play under way
    /// that this viewer was not shown: until replay is back on track, the
    /// other seat's actions are not named.
    lost_in_hidden_play: bool,
}

/// What one applied action shows this viewer.
pub(crate) enum Shown {
    /// The action as it happened. `withheld` holds the lines of the other
    /// seat's play that this action made (they come with the step that made
    /// it).
    Real { withheld: Vec<GameLogEntry> },
    /// The board from before the other seat's play under way, with the lines
    /// this action made there (a setting, a concession).
    Held {
        base: Arc<GameState>,
        lines: Vec<GameLogEntry>,
    },
    /// Part of the other seat's play, which this viewer was not shown: no step.
    Hidden,
}

/// The live server's cast hold run over a recorded game, for one seat: what
/// each replayed action showed that seat. The seat's replay and blind review
/// of the seat's decisions both read the game through it, so neither shows
/// more of the other seat's play than the table did.
pub(crate) struct SeatHold {
    seat: PlayerId,
    hold: CastHold,
    /// The current action and the state `CastHold::before_action` kept for
    /// it, between `before` and `shown`.
    pending: Option<(GameAction, Option<GameState>)>,
    /// A takeback was approved: the next position is the restored one.
    after_takeback: bool,
}

impl SeatHold {
    pub(crate) fn new(seat: PlayerId) -> Self {
        Self {
            seat,
            hold: CastHold::default(),
            pending: None,
            after_takeback: false,
        }
    }

    /// Replay is about to apply `act` to `state`.
    pub(crate) fn before(&mut self, act: &Act, state: &GameState) {
        if std::mem::take(&mut self.after_takeback) {
            // As live: a play the restored position is still in the middle
            // of stays held from the same board.
            self.hold.after_rollback(state);
            self.hold.take_transition();
        }
        self.pending = serde_json::from_value::<GameAction>(act.entry["action"].clone())
            .ok()
            .map(|action| {
                let kept = self.hold.before_action(state, act.actor, Some(&action));
                (action, kept)
            });
    }

    /// Runs the hold tracker over the action `before` saw, and says what the
    /// action shows this seat.
    pub(crate) fn shown(&mut self, act: &Act, state: &GameState, result: &ActionResult) -> Shown {
        let real = || Shown::Real {
            withheld: Vec::new(),
        };
        let Some((action, kept)) = self.pending.take() else {
            return real();
        };
        self.hold.after_action(
            kept,
            Transition {
                actor: act.actor,
                action: &action,
                state,
                events: &result.events,
                log_entries: &result.log_entries,
                rolled_back: false,
            },
        );
        let Some(view) = self.hold.take_transition() else {
            return real();
        };
        if view.caster() == self.seat {
            return real();
        }
        match view.as_ref() {
            // The maker's own step in a play under way. Their concession is
            // shown on the board from before the play, as it is live.
            CastView::Held {
                caster, decisions, ..
            } if act.actor == *caster
                && !*decisions
                && !matches!(action, GameAction::Concede { .. }) =>
            {
                Shown::Hidden
            }
            CastView::Held {
                base, log_entries, ..
            } => Shown::Held {
                base: Arc::clone(base),
                lines: log_entries.clone(),
            },
            CastView::Released { log_entries, .. } => Shown::Real {
                withheld: log_entries.clone(),
            },
            CastView::Withdrawn { .. } => Shown::Hidden,
        }
    }

    /// The board this seat was shown at `state`: the one from before the
    /// other seat's play while one is under way, else `None` (the real one).
    pub(crate) fn board_for<'a>(&'a self, state: &GameState) -> Option<&'a GameState> {
        self.hold.board_for(state, self.seat)
    }

    /// Whether replay losing track at `act` may hide a play of the other
    /// seat's from this seat: one was under way, or `act` may have begun one.
    pub(crate) fn may_hide_play_at(&self, act: &Act) -> bool {
        let starts_play = act.actor != self.seat && matches!(self.pending, Some((_, Some(_))));
        starts_play || self.hold.may_hide_from(self.seat)
    }

    /// A takeback was approved: the hold is settled against the restored
    /// position, which the next snapshot brings (`before`).
    pub(crate) fn takeback(&mut self) {
        self.pending = None;
        self.after_takeback = true;
    }

    /// Forget any play under way: replay lost track.
    pub(crate) fn reset(&mut self) {
        *self = Self::new(self.seat);
    }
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

    /// The step for an action that showed `board` (the real position, or the
    /// one from before the other seat's play) with `lines`. `real` is the
    /// position replay is at.
    fn push_act(&mut self, act: &Act, real: &GameState, board: &GameState, lines: &[GameLogEntry]) {
        // A card is named only where this viewer's board showed it under
        // that name, before or after the action (as blind review does).
        let after_view = self.projection(board);
        let before_view = self.before_view.take();
        let named = |id: ObjectId, name: &str| {
            let shows = |view: &GameState| {
                view.objects
                    .get(&id)
                    .is_some_and(|o| visible(o) && o.name == name)
            };
            shows(&after_view) || before_view.as_ref().is_some_and(shows)
        };
        let text: Vec<String> = lines
            .iter()
            .filter(|e| timeline(e))
            .map(|e| render_naming(e, &named))
            .filter(|t| !t.is_empty())
            .collect();
        // Only a pass with nothing to show is folded away; another decision
        // without a line (a keep, a choice, mana) is still a decision.
        let quiet = text.is_empty() && act.entry["action"]["type"] == "PassPriority";
        let label = if text.is_empty() {
            format!(
                "P{} {}",
                act.actor.0 + 1,
                action_label(&act.entry["action"]).to_lowercase()
            )
        } else {
            text.join(" · ")
        };
        self.shown_revision = Some(real.state_revision);
        // The action that ends a game belongs to that game, not the next.
        let game = game_on_board(board);
        self.shown_game = Some(game);
        let step = ReplayStep {
            kind: StepKind::Act,
            ordinal: Some(act.ordinal),
            line: Some(act.line),
            actor: Some(act.actor.0),
            game,
            turn: board.turn_number,
            active: Some(board.active_player.0),
            prompt: self.prompt.take(),
            label,
            quiet,
            verified: true,
            taken_back: false,
            ms: act.entry["ms"].as_u64(),
            life: life_of(board),
        };
        self.push(step, Some(board));
    }
}

fn life_of(state: &GameState) -> Vec<i32> {
    state.players.iter().map(|p| p.life).collect()
}

impl Visitor for FrameVisitor {
    fn before(&mut self, act: &Act, state: &GameState) {
        // Back on track (a snapshot was restored).
        self.lost_in_hidden_play = false;
        if self.view.hands == ReplayHands::Seat {
            self.hold.before(act, state);
        }
        // What this viewer was shown before the action: the board from before
        // the other seat's play while one is under way, with that board's
        // prompt (the real one would say a play is under way).
        let held = self.hold.board_for(state).cloned();
        let shown = held.as_ref().unwrap_or(state);
        self.prompt = Some(waiting_kind(shown));
        self.before_view = Some(self.projection(shown));
        if self.shown_revision == Some(state.state_revision) {
            return;
        }
        // A position replay starts from: the game's first, or one a takeback
        // or a gap left. Shown as its own step so the board never jumps.
        // The game the board holds: between games that is still the one that
        // just ended (sideboarding and the play/draw choice happen on it).
        let game = game_on_board(shown);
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
                turn: shown.turn_number,
                active: Some(shown.active_player.0),
                prompt: None,
                label,
                quiet: false,
                verified: true,
                taken_back: false,
                ms: None,
                life: life_of(shown),
            },
            Some(shown),
        );
    }

    fn applied(&mut self, act: &Act, state: &GameState, result: &ActionResult) {
        match self.hold.shown(act, state, result) {
            Shown::Hidden => {
                // The board this viewer was shown stays, and the next action
                // does not start from a new position.
                self.shown_revision = Some(state.state_revision);
                self.prompt = None;
                self.before_view = None;
            }
            Shown::Held { base, lines } => self.push_act(act, state, &base, &lines),
            Shown::Real { mut withheld } => {
                withheld.extend(result.log_entries.iter().cloned());
                self.push_act(act, state, state, &withheld);
            }
        }
    }

    fn unverified(&mut self, act: &Act, _reason: &'static str) {
        // While the other seat had a play under way this viewer was not shown
        // (or this action may have begun one), the action's name would say
        // what that play was. That holds until replay is back on track.
        self.lost_in_hidden_play |= self.hold.may_hide_play_at(act);
        let hidden = act.actor != self.view.seat && self.lost_in_hidden_play;
        self.hold.reset();
        self.shown_revision = None;
        let label = if hidden {
            format!("P{} acts", act.actor.0 + 1)
        } else {
            format!(
                "P{} {}",
                act.actor.0 + 1,
                action_label(&act.entry["action"]).to_lowercase()
            )
        };
        let step = ReplayStep {
            kind: StepKind::Act,
            ordinal: Some(act.ordinal),
            line: Some(act.line),
            actor: Some(act.actor.0),
            game: act.game,
            turn: act.turn,
            active: None,
            prompt: self.prompt.take(),
            label,
            quiet: false,
            verified: false,
            taken_back: false,
            ms: act.entry["ms"].as_u64(),
            life: Vec::new(),
        };
        self.push(step, None);
    }

    fn lost(&mut self) {
        // As live: the restarted server held nothing.
        self.hold.reset();
        self.shown_revision = None;
    }

    fn takeback(&mut self, _marker: &Value) {
        self.hold.takeback();
        self.shown_revision = None;
    }

    fn before_concede(&mut self, state: &GameState) {
        // A play the other seat had under way is still hidden from this
        // viewer: the concession is shown on the board from before it.
        self.held_at_concede = self.hold.board_for(state).cloned();
    }

    /// The match's last step: who conceded it, on the board it ended on (for
    /// a viewer the other seat's unfinished play was hidden from, the board
    /// from before that play, with the concession applied).
    fn match_conceded(&mut self, actor: Option<PlayerId>, state: Option<&GameState>) {
        let hiding = self.held_at_concede.is_some();
        let held = self.held_at_concede.take().and_then(|mut base| {
            let actor = actor?;
            apply_trusted_match_forfeit(&mut base, actor, MatchForfeitCause::MatchConcede)
                .ok()
                .map(|_| base)
        });
        // A board the other seat's play was hidden on is never swapped for
        // the real one: without it the step has no board.
        let state = match (hiding, state) {
            (true, Some(_)) => held.as_ref(),
            (false, state) => state,
            (true, None) => None,
        };
        self.hold.reset();
        self.shown_revision = None;
        let label = match actor {
            Some(actor) => format!("P{} concedes the match", actor.0 + 1),
            None => "The match is conceded".to_string(),
        };
        let game = state.map(game_on_board).or(self.shown_game).unwrap_or(1);
        let step = ReplayStep {
            kind: StepKind::Act,
            ordinal: None,
            line: None,
            actor: actor.map(|a| a.0),
            game,
            turn: state
                .map(|s| s.turn_number)
                .or_else(|| self.steps.last().map(|s| s.turn))
                .unwrap_or(0),
            active: state.map(|s| s.active_player.0),
            prompt: None,
            label,
            quiet: false,
            verified: state.is_some(),
            taken_back: false,
            ms: None,
            life: state.map(life_of).unwrap_or_default(),
        };
        self.push(step, state);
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
