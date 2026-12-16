//! Blind decision review: turn one recorded decision into a prompt that holds
//! only what the deciding seat could see, and keep the answer apart.
//!
//! Input is a finished decision log (see [`crate::decision_log`]). A decision is
//! anchored by its **ordinal**: how many `act` lines come before it in the log
//! file. That count comes from the immutable source file, so it does not move
//! when replay skips a segment (the exporter's row index does). The `act`
//! line's line number is returned beside it as a cross-check.
//!
//! The prompt ([`SeatView`] plus history) is built from an explicit allowlist:
//! names only for objects the seat's own projection
//! ([`crate::filter::filter_state_for_player`]) shows face up, counts for hidden
//! zones, and object references renumbered in the order they appear, so
//! engine ids (which follow library order) never reach the reviewer. No seed,
//! raw action, result, or other seat's private data goes into it. The reveal
//! (what was played, what followed, who won) is returned separately so the
//! caller can hold it until the reviewer commits.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use engine::database::CardDatabase;
use engine::game::engine::{apply, apply_interaction};
use engine::game::game_object::{AttachTarget, GameObject};
use engine::game::match_flow::apply_trusted_match_forfeit;
use engine::game::visibility::HIDDEN_CARD_NAME;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::card_type::CoreType;
use engine::types::game_state::{ActionResult, GameState, StackEntryKind};
use engine::types::identifiers::ObjectId;
use engine::types::log::{GameLogEntry, LogBoundary, LogImportance, LogSegment, LogVisibility};
use engine::types::mana::ManaType;
use engine::types::match_config::MatchForfeitCause;
use engine::types::player::PlayerId;
use engine::types::replay::RecordedActionKind;
use engine::types::zones::Zone;
use serde::Serialize;
use serde_json::{json, Value};

use crate::decision_log::{fingerprint, mark_taken_back, restore_snapshot};
use crate::filter::filter_state_for_player;

/// Bumped whenever the prompt's shape changes, so stored prompts can be told apart.
pub const PROJECTION_VERSION: u32 = 1;

/// How much history the prompt carries, counted in log lines.
const HISTORY_LINES: usize = 40;
/// How many of the actor's own consecutive actions make up "the play".
const PLAY_ACTIONS: usize = 12;
/// How many log lines of what happened next the reveal carries.
const CONTINUATION_LINES: usize = 40;

// ---------------------------------------------------------------------------
// Reading a log
// ---------------------------------------------------------------------------

/// One `act` line with its place in the file.
#[derive(Debug, Clone)]
pub(crate) struct Act {
    pub(crate) ordinal: usize,
    /// 1-based line number in the decompressed log.
    pub(crate) line: usize,
    pub(crate) actor: PlayerId,
    pub(crate) game: u8,
    pub(crate) turn: u32,
    pub(crate) phase: String,
    pub(crate) entry: Value,
}

pub(crate) enum Line {
    Snap(Value),
    Act(Act),
    Takeback(Value),
    /// A match concession, by the seat that conceded (absent in old logs).
    Concede(Option<PlayerId>),
    End(Value),
}

pub(crate) fn read_lines(text: &str) -> Result<Vec<Line>, String> {
    let mut out = Vec::new();
    let mut ordinal = 0usize;
    for (index, raw) in text.lines().enumerate() {
        if raw.trim().is_empty() {
            continue;
        }
        let entry: Value =
            serde_json::from_str(raw).map_err(|e| format!("line {}: not JSON: {e}", index + 1))?;
        match entry["t"].as_str() {
            Some("snap") => out.push(Line::Snap(entry["state"].clone())),
            Some("act") => {
                out.push(Line::Act(Act {
                    ordinal,
                    line: index + 1,
                    actor: PlayerId(entry["actor"].as_u64().unwrap_or(0) as u8),
                    game: entry["g"].as_u64().unwrap_or(1) as u8,
                    turn: entry["turn"].as_u64().unwrap_or(0) as u32,
                    phase: phase_name(&entry["phase"]),
                    entry,
                }));
                ordinal += 1;
            }
            Some("takeback") => out.push(Line::Takeback(entry)),
            Some("concede") => out.push(Line::Concede(
                entry["actor"]
                    .as_u64()
                    .and_then(|a| u8::try_from(a).ok())
                    .map(PlayerId),
            )),
            Some("end") => out.push(Line::End(entry)),
            _ => {}
        }
    }
    Ok(out)
}

fn phase_name(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// What replay reports for each recorded action.
pub(crate) trait Visitor {
    /// Replay reached this action; `state` is the position before it.
    fn before(&mut self, _act: &Act, _state: &GameState) {}
    /// The action replayed and matched the recording.
    fn applied(&mut self, _act: &Act, _state: &GameState, _result: &ActionResult) {}
    /// Replay could not reach or reproduce this action.
    fn unverified(&mut self, _act: &Act, _reason: &'static str) {}
    fn takeback(&mut self, _marker: &Value) {}
    /// A seat conceded the match. `state` is the position with the
    /// concession applied, when replay was on track; replay picks up again
    /// from the next snapshot.
    fn match_conceded(&mut self, _actor: Option<PlayerId>, _state: Option<&GameState>) {}
    fn end(&mut self, _entry: &Value) {}
}

pub(crate) fn replay(
    lines: &[Line],
    db: &Arc<CardDatabase>,
    visitor: &mut impl Visitor,
) -> Result<(), String> {
    let mut state: Option<GameState> = None;
    for line in lines {
        match line {
            Line::Snap(snapshot) => state = Some(restore_snapshot(snapshot.clone(), db)?),
            Line::Takeback(marker) => {
                visitor.takeback(marker);
                state = None;
            }
            Line::Concede(actor) => {
                // The server applies a match concession outside the action
                // stream (it is not a `GameAction`); apply it the same way so
                // the match's last position can be shown.
                let conceded = match (state.as_mut(), actor) {
                    (Some(current), Some(actor)) => apply_trusted_match_forfeit(
                        current,
                        *actor,
                        MatchForfeitCause::MatchConcede,
                    )
                    .is_ok()
                    .then_some(&*current),
                    _ => None,
                };
                visitor.match_conceded(*actor, conceded);
                state = None;
            }
            Line::End(entry) => visitor.end(entry),
            Line::Act(act) => {
                let Some(current) = state.as_mut() else {
                    visitor.unverified(
                        act,
                        "no snapshot since the position last changed outside play",
                    );
                    continue;
                };
                let action: GameAction = match serde_json::from_value(act.entry["action"].clone()) {
                    Ok(action) => action,
                    Err(_) => {
                        visitor.unverified(act, "the recorded action does not decode");
                        state = None;
                        continue;
                    }
                };
                let kind: RecordedActionKind = act
                    .entry
                    .get("kind")
                    .and_then(|k| serde_json::from_value(k.clone()).ok())
                    .unwrap_or_default();
                visitor.before(act, current);
                let revision_before = current.state_revision;
                let applied = match kind {
                    RecordedActionKind::OwnedPriorityPass { semantic_owner } => {
                        apply_interaction(current, act.actor, semantic_owner, action)
                    }
                    _ => apply(current, act.actor, action),
                };
                let replayed_steps = current.state_revision.wrapping_sub(revision_before);
                match applied {
                    Ok(result)
                        if act.entry["revs"].as_u64() == Some(replayed_steps)
                            && act.entry["fp"].as_str() == Some(fingerprint(current).as_str()) =>
                    {
                        visitor.applied(act, current, &result);
                    }
                    _ => {
                        visitor.unverified(act, "replay did not reproduce the recorded game");
                        state = None;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Takeback flags for every action, by ordinal (same rule as the exporter).
pub(crate) fn taken_back(lines: &[Line]) -> Vec<bool> {
    let mut rows: Vec<Value> = Vec::new();
    for line in lines {
        match line {
            Line::Act(act) => rows.push(json!({
                "g": act.game,
                "turn": act.turn,
                "actor": act.actor.0,
                "action": act.entry["action"],
            })),
            Line::Takeback(marker) => mark_taken_back(&mut rows, marker),
            _ => {}
        }
    }
    rows.iter().map(|r| r["takenBack"] == json!(true)).collect()
}

// ---------------------------------------------------------------------------
// Index: every decision in a log, for the curator
// ---------------------------------------------------------------------------

/// One recorded decision, as the curator picks from them. The curator sees
/// the whole game, so `label` is the public log text of the action.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct IndexEntry {
    pub ordinal: usize,
    pub line: usize,
    pub actor: u8,
    pub game: u8,
    pub turn: u32,
    pub phase: String,
    /// What the actor was being asked (`Priority`, `DeclareBlockers`, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    pub label: String,
    pub verified: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub taken_back: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogIndex {
    pub build: Value,
    pub decisions: Vec<IndexEntry>,
}

struct IndexVisitor {
    entries: Vec<IndexEntry>,
    prompt: Option<String>,
}

impl IndexVisitor {
    fn push(&mut self, act: &Act, label: String, verified: bool) {
        self.entries.push(IndexEntry {
            ordinal: act.ordinal,
            line: act.line,
            actor: act.actor.0,
            game: act.game,
            turn: act.turn,
            phase: act.phase.clone(),
            prompt: self.prompt.take(),
            label,
            verified,
            taken_back: false,
            ms: act.entry["ms"].as_u64(),
        });
    }
}

impl Visitor for IndexVisitor {
    fn before(&mut self, _act: &Act, state: &GameState) {
        self.prompt = Some(waiting_kind(state));
    }
    fn applied(&mut self, act: &Act, state: &GameState, result: &ActionResult) {
        let mut text: Vec<String> = result
            .log_entries
            .iter()
            .filter(|e| timeline(e))
            .map(|e| render_plain(e, state))
            .filter(|t| !t.is_empty())
            .collect();
        if text.is_empty() {
            text.push(action_label(&act.entry["action"]));
        }
        self.push(act, text.join(" · "), true);
    }
    fn unverified(&mut self, act: &Act, _reason: &'static str) {
        self.push(act, action_label(&act.entry["action"]), false);
    }
}

/// List every decision in a log. Replays the whole log once.
pub fn index_log(text: &str, db: &Arc<CardDatabase>) -> Result<LogIndex, String> {
    let lines = read_lines(text)?;
    let mut visitor = IndexVisitor {
        entries: Vec::new(),
        prompt: None,
    };
    replay(&lines, db, &mut visitor)?;
    let flags = taken_back(&lines);
    for entry in &mut visitor.entries {
        entry.taken_back = flags.get(entry.ordinal).copied().unwrap_or(false);
    }
    Ok(LogIndex {
        build: build_of(text),
        decisions: visitor.entries,
    })
}

fn build_of(text: &str) -> Value {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["t"] == "start")
        .map(|v| v["build"].clone())
        .unwrap_or(Value::Null)
}

/// The lines a player reads in the game's timeline: public, and essential or
/// context (casts, attacks, damage, deaths, activations), without the
/// step-by-step markers, priority passes and zone bookkeeping.
pub(crate) fn timeline(entry: &GameLogEntry) -> bool {
    entry.presentation.visibility == LogVisibility::Public
        && matches!(
            entry.presentation.importance,
            LogImportance::Essential | LogImportance::Context
        )
        && entry.presentation.boundary != LogBoundary::Phase
}

/// Curator-side text: names as the engine logged them (the curator sees all).
pub(crate) fn render_plain(entry: &GameLogEntry, _state: &GameState) -> String {
    render_naming(entry, &|_, _| true)
}

/// [`render_plain`], naming a card only where `named` says the reader saw
/// that object under that name; elsewhere it is "a card".
pub(crate) fn render_naming(
    entry: &GameLogEntry,
    named: &impl Fn(ObjectId, &str) -> bool,
) -> String {
    let mut out = String::new();
    for segment in &entry.segments {
        match segment {
            LogSegment::Text(t) => out.push_str(t),
            LogSegment::CardName { name, object_id } => {
                if name != HIDDEN_CARD_NAME && named(*object_id, name) {
                    out.push_str(name);
                } else {
                    out.push_str("a card");
                }
            }
            LogSegment::PlayerName { player_id, .. } => {
                out.push_str(&format!("P{}", player_id.0 + 1))
            }
            LogSegment::Number(n) => out.push_str(&n.to_string()),
            LogSegment::Mana(m) => out.push_str(m),
            LogSegment::Zone(z) => out.push_str(&zone_name(*z)),
            LogSegment::Keyword(k) => out.push_str(k),
        }
    }
    out.trim().to_string()
}

// ---------------------------------------------------------------------------
// One position, from one seat
// ---------------------------------------------------------------------------

/// A card the seat can see. `name` is absent when the seat sees only a back.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CardView {
    pub r: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PermanentView {
    pub r: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Card types, lowercase (`creature`, `land`, ...).
    pub types: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tapped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toughness: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loyalty: Option<u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub counters: BTreeMap<String, u32>,
    #[serde(skip_serializing_if = "is_zero")]
    pub damage: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attached_to: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub token: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub face_down: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sick: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub attacking: bool,
    /// The attackers this creature blocks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocking: Vec<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SideView {
    pub life: i32,
    #[serde(skip_serializing_if = "is_zero")]
    pub poison: u32,
    pub library: usize,
    pub hand_count: usize,
    /// Every card for the seat's own hand; for the opponent, only cards the
    /// seat has been shown.
    pub hand: Vec<CardView>,
    pub graveyard: Vec<CardView>,
    pub exile: Vec<CardView>,
    pub battlefield: Vec<PermanentView>,
    /// Floating mana by color letter (W, U, B, R, G, C).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub mana: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StackView {
    pub r: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `spell`, `ability` or `trigger`.
    pub kind: String,
    pub yours: bool,
    /// Targets as refs, or `you` / `opponent`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
}

/// The board from one seat, top of the stack first.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SeatView {
    pub game: u8,
    pub turn: u32,
    pub phase: String,
    pub your_turn: bool,
    /// What the seat is being asked, e.g. `Priority`, `DeclareBlockers`.
    pub decision: String,
    pub you: SideView,
    pub opponent: SideView,
    pub stack: Vec<StackView>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HistoryLine {
    pub turn: u32,
    pub phase: String,
    pub text: String,
}

/// What a reviewer may see before answering.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReviewPrompt {
    pub v: u32,
    pub board: SeatView,
    pub history: Vec<HistoryLine>,
    /// History may be missing lines: part of this game could not be replayed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub history_partial: bool,
}

/// What a reviewer sees after answering, in two steps.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReviewReveal {
    /// The play: this decision and the actor's next actions before anyone
    /// else acted, as that seat's log showed them.
    pub played: Vec<HistoryLine>,
    pub continuation: Vec<HistoryLine>,
    /// `won`, `lost`, `draw`, or absent when the log has no result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_result: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReviewPosition {
    pub ordinal: usize,
    pub line: usize,
    pub seat: u8,
    pub prompt: ReviewPrompt,
    pub reveal: ReviewReveal,
}

/// Why a position can't be served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionError {
    /// The log is unreadable or the card data does not load it.
    Bad(String),
    /// The log is fine but this decision can't be shown.
    Unavailable(String),
}

struct PositionVisitor {
    target: usize,
    seat: PlayerId,
    game: u8,
    turn: u32,
    prompt: Option<(SeatView, Vec<HistoryLine>)>,
    history: Vec<(usize, HistoryLine)>,
    history_partial: bool,
    played: Vec<(usize, HistoryLine)>,
    playing: bool,
    played_count: usize,
    continuation: Vec<(usize, HistoryLine)>,
    before_view: Option<GameState>,
    unavailable: Option<&'static str>,
    winner: Option<Option<u8>>,
    match_winner: Option<u8>,
}

impl Visitor for PositionVisitor {
    fn before(&mut self, act: &Act, state: &GameState) {
        if act.game != self.game {
            self.before_view = None;
            return;
        }
        let view = filter_state_for_player(state, self.seat);
        if act.ordinal == self.target {
            let board = seat_view(&view, self.seat);
            self.prompt = Some((board, Vec::new()));
        }
        self.before_view = Some(view);
    }

    fn applied(&mut self, act: &Act, state: &GameState, result: &ActionResult) {
        if act.game == self.game {
            let after = filter_state_for_player(state, self.seat);
            let lines = seat_lines(
                &result.log_entries,
                self.seat,
                self.before_view.as_ref(),
                &after,
                act,
            );
            if act.ordinal < self.target {
                self.history
                    .extend(lines.into_iter().map(|l| (act.ordinal, l)));
            } else {
                if act.ordinal == self.target {
                    self.playing = true;
                }
                // The play runs on while the same seat keeps acting.
                if self.playing && act.actor == self.seat && self.played_count < PLAY_ACTIONS {
                    let is_pass = act.entry["action"]["type"] == "PassPriority";
                    if act.ordinal == self.target || !is_pass {
                        self.played_count += 1;
                        let mut lines = lines;
                        // A pass logs only what happened next (a new step); say it was a pass.
                        if act.ordinal == self.target && (is_pass || lines.is_empty()) {
                            lines.clear();
                            lines.push(HistoryLine {
                                turn: act.turn,
                                phase: act.phase.clone(),
                                text: own_action_label(&act.entry["action"]),
                            });
                        }
                        self.played
                            .extend(lines.into_iter().map(|l| (act.ordinal, l)));
                        return;
                    }
                }
                self.playing = false;
                // What followed, through the end of the next turn.
                if self.continuation.len() < CONTINUATION_LINES && act.turn <= self.turn + 1 {
                    self.continuation
                        .extend(lines.into_iter().map(|l| (act.ordinal, l)));
                }
            }
        }
        if let Some(result) = state
            .match_games
            .as_deref()
            .and_then(|games| games.iter().find(|g| g.game_number == self.game))
        {
            if self.winner.is_none() {
                self.winner = Some(result.winner.map(|w| w.0));
            }
        }
    }

    fn unverified(&mut self, act: &Act, _reason: &'static str) {
        if act.ordinal == self.target {
            self.unavailable = Some("Replay could not reach this decision.");
        } else if act.game == self.game && act.ordinal < self.target {
            self.history_partial = true;
        }
        if act.ordinal > self.target {
            self.playing = false;
        }
        self.before_view = None;
    }

    fn end(&mut self, entry: &Value) {
        if let Some(games) = entry["games"].as_array() {
            for game in games {
                if game["number"].as_u64() == Some(self.game as u64) && self.winner.is_none() {
                    self.winner = Some(game["winner"].as_u64().map(|w| w as u8));
                }
            }
        }
        if let Some(w) = entry["matchWinner"].as_u64() {
            self.match_winner = Some(w as u8);
        }
    }
}

/// Build the review prompt and the held-back reveal for one decision. The
/// seat is the one that made the decision. `line`, when given, must be the
/// decision's line in the log: a guard against a log that changed.
pub fn review_position(
    text: &str,
    db: &Arc<CardDatabase>,
    ordinal: usize,
    line: Option<usize>,
) -> Result<ReviewPosition, PositionError> {
    let lines = read_lines(text).map_err(PositionError::Bad)?;
    let act = lines
        .iter()
        .find_map(|l| match l {
            Line::Act(a) if a.ordinal == ordinal => Some(a.clone()),
            _ => None,
        })
        .ok_or_else(|| PositionError::Unavailable("The log has no such decision.".into()))?;
    if line.is_some_and(|l| l != act.line) {
        return Err(PositionError::Unavailable(
            "The log changed since this decision was picked.".into(),
        ));
    }
    let flags = taken_back(&lines);
    if flags.get(ordinal).copied().unwrap_or(false) {
        return Err(PositionError::Unavailable(
            "This decision was taken back.".into(),
        ));
    }
    let mut visitor = PositionVisitor {
        target: ordinal,
        seat: act.actor,
        game: act.game,
        turn: act.turn,
        prompt: None,
        history: Vec::new(),
        history_partial: false,
        played: Vec::new(),
        playing: false,
        played_count: 0,
        continuation: Vec::new(),
        before_view: None,
        unavailable: None,
        winner: None,
        match_winner: None,
    };
    replay(&lines, db, &mut visitor).map_err(PositionError::Bad)?;
    if let Some(reason) = visitor.unavailable {
        return Err(PositionError::Unavailable(reason.into()));
    }
    let Some((board, _)) = visitor.prompt.take() else {
        return Err(PositionError::Unavailable(
            "Replay could not reach this decision.".into(),
        ));
    };
    // A takeback's undone actions are not part of the line that was played.
    let kept = |items: Vec<(usize, HistoryLine)>| -> Vec<HistoryLine> {
        items
            .into_iter()
            .filter(|(o, _)| !flags.get(*o).copied().unwrap_or(false))
            .map(|(_, l)| l)
            .collect()
    };
    let mut history = kept(std::mem::take(&mut visitor.history));
    if history.len() > HISTORY_LINES {
        history.drain(..history.len() - HISTORY_LINES);
    }
    let seat = act.actor.0;
    let game_result = visitor.winner.map(|w| match w {
        Some(w) if w == seat => "won".to_string(),
        Some(_) => "lost".to_string(),
        None => "draw".to_string(),
    });
    let match_result = visitor
        .match_winner
        .map(|w| if w == seat { "won" } else { "lost" }.to_string());
    Ok(ReviewPosition {
        ordinal,
        line: act.line,
        seat,
        prompt: ReviewPrompt {
            v: PROJECTION_VERSION,
            board,
            history,
            history_partial: visitor.history_partial,
        },
        reveal: ReviewReveal {
            played: kept(std::mem::take(&mut visitor.played)),
            continuation: kept(std::mem::take(&mut visitor.continuation)),
            game_result,
            match_result,
        },
    })
}

// ---------------------------------------------------------------------------
// The allowlisted projection
// ---------------------------------------------------------------------------

/// Hands out refs (`o1`, `o2`, ...) in the order objects are first shown.
#[derive(Default)]
struct Refs {
    map: HashMap<ObjectId, String>,
}

impl Refs {
    fn of(&mut self, id: ObjectId) -> String {
        let next = self.map.len() + 1;
        self.map
            .entry(id)
            .or_insert_with(|| format!("o{next}"))
            .clone()
    }
}

pub(crate) fn visible(object: &GameObject) -> bool {
    object.display_visible_to_viewer && object.name != HIDDEN_CARD_NAME && !object.name.is_empty()
}

fn visible_name(view: &GameState, id: ObjectId) -> Option<String> {
    view.objects
        .get(&id)
        .filter(|o| visible(o))
        .map(|o| o.name.clone())
}

/// The seat's projection of a position. `view` must already be
/// [`filter_state_for_player`] for `seat`; this keeps only the fields listed in
/// [`SeatView`].
fn seat_view(view: &GameState, seat: PlayerId) -> SeatView {
    let mut refs = Refs::default();
    let opponent = view
        .players
        .iter()
        .map(|p| p.id)
        .find(|id| *id != seat)
        .unwrap_or(PlayerId(1 - seat.0.min(1)));

    // Combat first, so attackers and blockers can point at each other.
    let mut attacking: Vec<ObjectId> = Vec::new();
    let mut blocks: HashMap<ObjectId, Vec<ObjectId>> = HashMap::new();
    if let Some(combat) = &view.combat {
        for attacker in &combat.attackers {
            attacking.push(attacker.object_id);
        }
        let mut pairs: Vec<(ObjectId, ObjectId)> = Vec::new();
        for (attacker, blockers) in &combat.blocker_assignments {
            for blocker in blockers {
                pairs.push((*blocker, *attacker));
            }
        }
        // Map iteration order is not stable; order by the battlefield instead.
        let position = |id: &ObjectId| {
            view.battlefield
                .iter()
                .position(|b| b == id)
                .unwrap_or(usize::MAX)
        };
        pairs.sort_by_key(|(b, a)| (position(b), position(a)));
        for (blocker, attacker) in pairs {
            blocks.entry(blocker).or_default().push(attacker);
        }
    }

    let side = |refs: &mut Refs, player: PlayerId| -> SideView {
        let p = view.players.iter().find(|p| p.id == player);
        let mut s = SideView {
            life: p.map(|p| p.life).unwrap_or(0),
            poison: p.map(|p| p.poison_counters).unwrap_or(0),
            library: p.map(|p| p.library.len()).unwrap_or(0),
            hand_count: p.map(|p| p.hand.len()).unwrap_or(0),
            hand: Vec::new(),
            graveyard: Vec::new(),
            exile: Vec::new(),
            battlefield: Vec::new(),
            mana: BTreeMap::new(),
        };
        let Some(p) = p else { return s };
        for id in p.hand.iter() {
            // An opponent's hand is listed only as far as the seat was shown it.
            if let Some(name) = visible_name(view, *id) {
                s.hand.push(CardView {
                    r: refs.of(*id),
                    name: Some(name),
                });
            }
        }
        for id in p.graveyard.iter() {
            s.graveyard.push(CardView {
                r: refs.of(*id),
                name: visible_name(view, *id),
            });
        }
        if player == seat {
            for (letter, kind) in [
                ("W", ManaType::White),
                ("U", ManaType::Blue),
                ("B", ManaType::Black),
                ("R", ManaType::Red),
                ("G", ManaType::Green),
                ("C", ManaType::Colorless),
            ] {
                let n = p.mana_pool.count_color(kind);
                if n > 0 {
                    s.mana.insert(letter.to_string(), n);
                }
            }
        }
        s
    };
    let mut you = side(&mut refs, seat);
    let mut them = side(&mut refs, opponent);

    for id in view.exile.iter() {
        let Some(object) = view.objects.get(id) else {
            continue;
        };
        let card = CardView {
            r: refs.of(*id),
            name: visible_name(view, *id),
        };
        if object.owner == seat {
            you.exile.push(card);
        } else {
            them.exile.push(card);
        }
    }

    for id in view.battlefield.iter() {
        let Some(object) = view.objects.get(id) else {
            continue;
        };
        let r = refs.of(*id);
        let shown = visible(object);
        let mut counters: BTreeMap<String, u32> = BTreeMap::new();
        for (kind, n) in &object.counters {
            if *n > 0 {
                counters.insert(kind.as_str().into_owned(), *n);
            }
        }
        let is_creature = object.card_types.core_types.contains(&CoreType::Creature);
        let permanent = PermanentView {
            r,
            name: shown.then(|| object.name.clone()),
            types: if shown {
                object
                    .card_types
                    .core_types
                    .iter()
                    .map(|t| format!("{t:?}").to_lowercase())
                    .collect()
            } else {
                Vec::new()
            },
            tapped: object.tapped,
            power: if is_creature { object.power } else { None },
            toughness: if is_creature { object.toughness } else { None },
            loyalty: object.loyalty,
            counters,
            damage: object.damage_marked,
            attached_to: None,
            token: object.is_token,
            face_down: object.face_down,
            sick: is_creature && object.summoning_sick,
            attacking: attacking.contains(id),
            blocking: Vec::new(),
        };
        if object.controller == seat {
            you.battlefield.push(permanent);
        } else {
            them.battlefield.push(permanent);
        }
    }
    // Attachments and blocks name refs that all exist now.
    for id in view.battlefield.iter() {
        let Some(object) = view.objects.get(id) else {
            continue;
        };
        let r = refs.of(*id);
        let attached = match object.attached_to {
            Some(AttachTarget::Object(host)) => Some(refs.of(host)),
            Some(AttachTarget::Player(p)) if p == seat => Some("you".to_string()),
            Some(AttachTarget::Player(_)) => Some("opponent".to_string()),
            None => None,
        };
        let blocking: Vec<String> = blocks
            .get(id)
            .map(|a| a.iter().map(|a| refs.of(*a)).collect())
            .unwrap_or_default();
        for p in you
            .battlefield
            .iter_mut()
            .chain(them.battlefield.iter_mut())
        {
            if p.r == r {
                p.attached_to = attached.clone();
                p.blocking = blocking.clone();
            }
        }
    }

    let mut stack = Vec::new();
    for entry in view.stack.iter().rev() {
        let (kind, name_from, targets) = match &entry.kind {
            StackEntryKind::Spell { ability, .. } => (
                "spell",
                entry.id,
                ability
                    .as_ref()
                    .map(|a| a.targets.clone())
                    .unwrap_or_default(),
            ),
            StackEntryKind::ActivatedAbility { source_id, ability } => {
                ("ability", *source_id, ability.targets.clone())
            }
            StackEntryKind::TriggeredAbility {
                source_id, ability, ..
            } => ("trigger", *source_id, ability.targets.clone()),
            #[allow(unreachable_patterns)]
            _ => ("ability", entry.source_id, Vec::new()),
        };
        let r = refs.of(entry.id);
        let targets = targets
            .iter()
            .map(|t| match t {
                TargetRef::Object(id) => refs.of(*id),
                TargetRef::Player(p) if *p == seat => "you".to_string(),
                TargetRef::Player(_) => "opponent".to_string(),
            })
            .collect();
        stack.push(StackView {
            r,
            name: visible_name(view, name_from),
            kind: kind.to_string(),
            yours: entry.controller == seat,
            targets,
        });
    }

    SeatView {
        game: engine::game::match_flow::game_on_board(view),
        turn: view.turn_number,
        phase: format!("{:?}", view.phase),
        your_turn: view.active_player == seat,
        decision: waiting_kind(view),
        you,
        opponent: them,
        stack,
    }
}

pub(crate) fn waiting_kind(state: &GameState) -> String {
    serde_json::to_value(&state.waiting_for)
        .ok()
        .and_then(|v| v["type"].as_str().map(str::to_string))
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Log lines from one seat
// ---------------------------------------------------------------------------

/// The engine's public log lines for one action, as the seat may read them: a
/// card is named only if the seat's view showed it under that name just
/// before or just after the action; otherwise it reads "a card".
fn seat_lines(
    entries: &[GameLogEntry],
    seat: PlayerId,
    before: Option<&GameState>,
    after: &GameState,
    act: &Act,
) -> Vec<HistoryLine> {
    let named = |id: ObjectId, name: &str| -> bool {
        let shows = |view: &GameState| {
            view.objects
                .get(&id)
                .is_some_and(|o| visible(o) && o.name == name)
        };
        shows(after) || before.is_some_and(shows)
    };
    entries
        .iter()
        .filter(|e| timeline(e))
        .filter_map(|e| {
            let text = render_for_seat(e, seat, &named);
            (!text.is_empty()).then(|| HistoryLine {
                turn: if e.turn > 0 { e.turn } else { act.turn },
                phase: format!("{:?}", e.phase),
                text,
            })
        })
        .collect()
}

fn render_for_seat(
    entry: &GameLogEntry,
    seat: PlayerId,
    named: &impl Fn(ObjectId, &str) -> bool,
) -> String {
    let mut out = String::new();
    let mut after_you = false;
    for segment in &entry.segments {
        let was_you = after_you;
        after_you = false;
        match segment {
            LogSegment::Text(t) => {
                if was_you {
                    out.push_str(&second_person(t));
                } else {
                    out.push_str(t);
                }
            }
            LogSegment::CardName { name, object_id } => {
                if name != HIDDEN_CARD_NAME && named(*object_id, name) {
                    out.push_str(name);
                } else {
                    out.push_str("a card");
                }
            }
            LogSegment::PlayerName { player_id, .. } => {
                if *player_id == seat {
                    out.push_str(if out.trim().is_empty() { "You" } else { "you" });
                    after_you = true;
                } else {
                    out.push_str(if out.trim().is_empty() {
                        "Opponent"
                    } else {
                        "opponent"
                    });
                }
            }
            LogSegment::Number(n) => out.push_str(&n.to_string()),
            LogSegment::Mana(m) => out.push_str(m),
            LogSegment::Zone(z) => out.push_str(&zone_name(*z)),
            LogSegment::Keyword(k) => out.push_str(k),
        }
    }
    out.trim().to_string()
}

/// "You casts" -> "You cast": fix the verb right after "You".
fn second_person(text: &str) -> String {
    let trimmed = text.trim_start();
    let lead = &text[..text.len() - trimmed.len()];
    let (word, rest) = match trimmed.find(|c: char| !c.is_alphabetic()) {
        Some(i) => (&trimmed[..i], &trimmed[i..]),
        None => (trimmed, ""),
    };
    if lead.is_empty() {
        return text.to_string();
    }
    let fixed = match word {
        w if w.len() < 3 && !matches!(w, "is") => w.to_string(),
        "has" => "have".to_string(),
        "is" => "are".to_string(),
        "was" => "were".to_string(),
        w if w.ends_with("ies") => format!("{}y", &w[..w.len() - 3]),
        w if w.ends_with("sses")
            || w.ends_with("shes")
            || w.ends_with("ches")
            || w.ends_with("xes") =>
        {
            w[..w.len() - 2].to_string()
        }
        w if w.ends_with('s') && !w.ends_with("ss") => w[..w.len() - 1].to_string(),
        w => w.to_string(),
    };
    format!("{lead}{fixed}{rest}")
}

fn zone_name(zone: Zone) -> String {
    let raw = format!("{zone:?}");
    let mut out = String::new();
    for (i, c) in raw.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// "DeclareBlockers" -> "Declare blockers".
fn humanize(kind: &str) -> String {
    let mut out = String::new();
    for (i, c) in kind.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

pub(crate) fn action_label(action: &Value) -> String {
    let kind = action["type"].as_str().unwrap_or("Action");
    if kind == "PassPriority" {
        return "Pass".to_string();
    }
    humanize(kind)
}

/// The seat's own action when the log has no line for it.
fn own_action_label(action: &Value) -> String {
    match action["type"].as_str() {
        Some("PassPriority") => "You pass".to_string(),
        Some(kind) => format!("You: {}", humanize(kind).to_lowercase()),
        None => "You act".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::game::zones::create_object;
    use engine::types::identifiers::CardId;

    /// Seat 0's board with the same public facts but different hidden cards:
    /// the opponent's hand and the library order differ, and objects are
    /// created in a different order so engine ids differ too.
    fn board(variant: u8) -> GameState {
        let mut state = GameState::new_two_player(7);
        let p0 = PlayerId(0);
        let p1 = PlayerId(1);
        let mut card = 0u64;
        let mut add = |state: &mut GameState, owner: PlayerId, name: &str, zone: Zone| {
            card += 1;
            create_object(state, CardId(card), owner, name.to_string(), zone)
        };
        if variant == 1 {
            // Extra hidden objects first, so every later id shifts.
            add(&mut state, p1, "Island", Zone::Library);
            add(&mut state, p1, "Swamp", Zone::Library);
        }
        add(&mut state, p0, "Lightning Bolt", Zone::Hand);
        add(&mut state, p0, "Forest", Zone::Hand);
        add(&mut state, p0, "Mountain", Zone::Battlefield);
        add(&mut state, p0, "Forest", Zone::Library);
        add(&mut state, p0, "Plains", Zone::Library);
        match variant {
            0 => {
                add(&mut state, p1, "Counterspell", Zone::Hand);
                add(&mut state, p1, "Island", Zone::Hand);
                add(&mut state, p1, "Grizzly Bears", Zone::Battlefield);
                add(&mut state, p1, "Island", Zone::Library);
                add(&mut state, p1, "Swamp", Zone::Library);
                add(&mut state, p1, "Shock", Zone::Graveyard);
            }
            _ => {
                add(&mut state, p1, "Grizzly Bears", Zone::Battlefield);
                add(&mut state, p1, "Duress", Zone::Hand);
                add(&mut state, p1, "Llanowar Elves", Zone::Hand);
                add(&mut state, p1, "Shock", Zone::Graveyard);
            }
        }
        state
    }

    fn prompt_json(state: &GameState, seat: PlayerId) -> Value {
        serde_json::to_value(seat_view(&filter_state_for_player(state, seat), seat)).unwrap()
    }

    #[test]
    fn hidden_cards_do_not_change_the_prompt() {
        let a = board(0);
        let b = board(1);
        // The two boards really do differ underneath.
        assert_ne!(
            serde_json::to_value(&a.objects).unwrap(),
            serde_json::to_value(&b.objects).unwrap()
        );
        let seat = PlayerId(0);
        let pa = prompt_json(&a, seat);
        let pb = prompt_json(&b, seat);
        assert_eq!(pa, pb, "hidden information changed the prompt");
        let text = pa.to_string();
        for hidden in [
            "Counterspell",
            "Duress",
            "Llanowar Elves",
            "Island",
            "Swamp",
            "Plains",
        ] {
            assert!(!text.contains(hidden), "{hidden} leaked: {text}");
        }
        // Public cards and counts are all there.
        assert_eq!(pa["opponent"]["hand_count"], 2);
        assert_eq!(pa["opponent"]["library"], 2);
        assert_eq!(pa["opponent"]["graveyard"][0]["name"], "Shock");
        assert_eq!(pa["opponent"]["battlefield"][0]["name"], "Grizzly Bears");
        assert_eq!(pa["you"]["hand"].as_array().unwrap().len(), 2);
        assert_eq!(pa["you"]["library"], 2);
    }

    #[test]
    fn a_card_the_seat_was_shown_appears_and_changes_the_prompt() {
        let a = board(0);
        let mut b = board(1);
        let shown = b.players[1].hand[0];
        b.revealed_cards.insert(shown);
        let pa = prompt_json(&a, PlayerId(0));
        let pb = prompt_json(&b, PlayerId(0));
        assert_ne!(pa, pb);
        assert_eq!(pb["opponent"]["hand"][0]["name"], "Duress");
        assert_eq!(pb["opponent"]["hand_count"], 2);
        assert!(!pb.to_string().contains("Llanowar Elves"));
    }

    #[test]
    fn the_other_seat_sees_its_own_hand_only() {
        let a = board(0);
        let p = prompt_json(&a, PlayerId(1));
        let names: Vec<&str> = p["you"]["hand"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["name"].as_str())
            .collect();
        assert_eq!(names, ["Counterspell", "Island"]);
        assert!(!p.to_string().contains("Lightning Bolt"));
    }

    #[test]
    fn verbs_agree_with_you() {
        assert_eq!(second_person(" casts "), " cast ");
        assert_eq!(second_person(" draws a card"), " draw a card");
        assert_eq!(
            second_person(" searches your library"),
            " search your library"
        );
        assert_eq!(second_person(" scries 1"), " scry 1");
        assert_eq!(second_person(" has priority"), " have priority");
        assert_eq!(second_person(" is targeted by "), " are targeted by ");
        assert_eq!(second_person(" go"), " go");
        assert_eq!(second_person(" passes"), " pass");
        assert_eq!(second_person("'s turn"), "'s turn");
    }

    #[test]
    fn ordinals_count_act_lines_in_the_file() {
        let text = [
            r#"{"t":"start","build":"abc"}"#,
            r#"{"t":"snap","state":{}}"#,
            r#"{"t":"act","actor":0,"g":1,"turn":1,"phase":"Upkeep","action":{"type":"PassPriority"}}"#,
            "",
            r#"{"t":"takeback","requester":1}"#,
            r#"{"t":"act","actor":1,"g":1,"turn":1,"phase":"Upkeep","action":{"type":"PassPriority"}}"#,
        ]
        .join("\n");
        let lines = read_lines(&text).unwrap();
        let acts: Vec<(usize, usize)> = lines
            .iter()
            .filter_map(|l| match l {
                Line::Act(a) => Some((a.ordinal, a.line)),
                _ => None,
            })
            .collect();
        assert_eq!(acts, vec![(0, 3), (1, 6)]);
        assert_eq!(build_of(&text), json!("abc"));
    }
}
