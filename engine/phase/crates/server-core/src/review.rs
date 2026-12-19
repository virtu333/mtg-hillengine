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
use engine::game::combat::AttackTarget;
use engine::game::game_object::{AttachTarget, GameObject};
use engine::game::match_flow::apply_trusted_match_forfeit;
use engine::game::replay::apply_recorded_action;
use engine::game::visibility::HIDDEN_CARD_NAME;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::card_type::CoreType;
use engine::types::game_state::{ActionResult, GameState, StackEntryKind, WaitingFor};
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
use crate::replay_view::{SeatHold, Shown};

/// Bumped whenever the prompt's shape changes, so stored prompts can be told apart.
pub const PROJECTION_VERSION: u32 = 2;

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
    /// A snapshot, and the server's state revision when it was taken (absent
    /// in old logs).
    Snap {
        state: Value,
        rev: Option<u64>,
    },
    Act(Act),
    Takeback(Value),
    /// A match concession, by the seat that conceded (absent in old logs).
    Concede(Option<PlayerId>),
    End(Value),
    /// A line that does not read (the server was stopped while writing it).
    /// What it held is lost, so the position is unknown until the next
    /// snapshot; the rest of the log is still good.
    Lost,
}

pub(crate) fn read_lines(text: &str) -> Result<Vec<Line>, String> {
    let mut out = Vec::new();
    let mut ordinal = 0usize;
    let mut readable = 0usize;
    let mut first_unreadable: Option<String> = None;
    for (index, raw) in text.lines().enumerate() {
        if raw.trim().is_empty() {
            continue;
        }
        let entry: Value = match serde_json::from_str(raw) {
            Ok(entry) => entry,
            Err(e) => {
                first_unreadable
                    .get_or_insert_with(|| format!("line {}: not JSON: {e}", index + 1));
                out.push(Line::Lost);
                continue;
            }
        };
        readable += 1;
        match entry["t"].as_str() {
            Some("snap") => out.push(Line::Snap {
                state: entry["state"].clone(),
                rev: entry["rev"].as_u64(),
            }),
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
    // One cut-off line is a server stopped mid-write. Nothing readable at all
    // is not a decision log.
    match first_unreadable {
        Some(reason) if readable == 0 => Err(reason),
        _ => Ok(out),
    }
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
    /// Play went on that the log does not hold: a line did not read (the
    /// server stopped while writing it, and what it knew of plays under way
    /// went with it), or a snapshot shows a position replay did not reach.
    fn lost(&mut self) {}
    fn takeback(&mut self, _marker: &Value) {}
    /// Replay reached a match concession; `state` is the position before it.
    fn before_concede(&mut self, _state: &GameState) {}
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
    // The server's state revision replay stands at, while it is known: the
    // last snapshot's, plus the steps replayed since.
    let mut revision: Option<u64> = None;
    for line in lines {
        match line {
            Line::Snap {
                state: snapshot,
                rev,
            } => {
                let restored = restore_snapshot(snapshot.clone(), db)?;
                // A snapshot that is not where replay stood: the game moved
                // without a recorded action (one applied but never written).
                // The server snapshots when its revision moved past the last
                // recorded action, or after a restart (which does not keep
                // the revision); only a different position is a lost play.
                if let Some(current) = state.as_ref() {
                    let same_revision =
                        matches!((revision, rev), (Some(at), Some(rev)) if at == *rev);
                    if !same_revision
                        && decision_record::snapshot_line(current, "")["state"] != *snapshot
                    {
                        visitor.lost();
                    }
                }
                state = Some(restored);
                revision = *rev;
            }
            Line::Lost => {
                visitor.lost();
                state = None;
            }
            Line::Takeback(marker) => {
                visitor.takeback(marker);
                state = None;
            }
            Line::Concede(actor) => {
                // The server applies a match concession outside the action
                // stream (it is not a `GameAction`); apply it the same way so
                // the match's last position can be shown.
                if let Some(current) = state.as_ref() {
                    visitor.before_concede(current);
                }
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
                let applied = apply_recorded_action(current, act.actor, kind, action);
                let replayed_steps = current.state_revision.wrapping_sub(revision_before);
                match applied {
                    Ok(result)
                        if act.entry["revs"].as_u64() == Some(replayed_steps)
                            && act.entry["fp"].as_str() == Some(fingerprint(current).as_str()) =>
                    {
                        revision = revision.map(|r| r.wrapping_add(replayed_steps));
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
    /// The plays the seat could make, for an answer that can be counted.
    /// Absent for decisions that are not a priority, attack or block choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<ReviewChoices>,
}

/// What a reviewer picks from, built from what the engine offered the seat.
/// Two answers are the same play when their keys are equal; the key of the
/// play actually made is in the reveal ([`ReviewReveal::play`]).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewChoices {
    /// The seat has priority: cast a spell, play a land, activate an ability,
    /// or pass. Copies of a card are one play.
    Plays { plays: Vec<PlayOption> },
    /// Declaring attackers: any subset of these creatures (board refs, in
    /// board order), each attacking one of its targets (CR 508.1b). The key is
    /// `attack:` and `attacker>target` pairs in this order, joined by commas;
    /// a target is `opponent` or the ref of a planeswalker or battle.
    Attack {
        attackers: Vec<AttackOption>,
        /// See [`ReviewChoices::Block::declarations`].
        #[serde(skip_serializing_if = "Option::is_none")]
        declarations: Option<Vec<String>>,
    },
    /// Declaring blockers: each blocker (a board ref) may block the listed
    /// attackers. The key is `block:` and `blocker>attacker` pairs in this
    /// order, joined by commas.
    Block {
        blockers: Vec<BlockOption>,
        /// The keys of every legal whole declaration, when some pairings that
        /// are each allowed are not allowed together (CR 509.1b + CR 702.111b:
        /// a creature with menace can't be blocked by just one creature).
        /// Absent when every combination of the listed pairs is legal.
        #[serde(skip_serializing_if = "Option::is_none")]
        declarations: Option<Vec<String>>,
    },
}

/// The most whole declarations checked one by one for a combat prompt.
const MAX_DECLARATIONS: usize = 4096;

/// One creature of a combat prompt: its id, its ref, and what it may be paired
/// with (an attack target or an attacker), each with its ref.
type CombatRow<T> = (ObjectId, String, Vec<(T, String)>);

/// The legal whole declarations over `rows` (each creature unpaired or paired
/// with one of its options), as checked by `legal`, the engine's own
/// validator for a whole declaration. `Some(None)`: every combination is
/// legal. `Some(Some(keys))`: the keys of the legal ones, pairs in row order as
/// [`play_key`] writes them. `None`: they can't be listed, so the prompt gets
/// no picker.
///
/// Past [`MAX_DECLARATIONS`] combinations a big board keeps its picker when
/// nothing ties creatures together: `grouped` (the engine reported a group
/// restriction or requirement) is false, and no creature alone, all of them
/// together, and nobody are each refused.
fn legal_declarations<T: Copy>(
    kind: &str,
    rows: &[CombatRow<T>],
    grouped: bool,
    legal: impl Fn(&[(ObjectId, T)]) -> bool,
) -> Option<Option<Vec<String>>> {
    let total = rows.iter().try_fold(1usize, |n, (_, _, options)| {
        n.checked_mul(options.len() + 1)
            .filter(|n| *n <= MAX_DECLARATIONS)
    });
    let Some(total) = total else {
        if grouped {
            return None;
        }
        let pick = |rows: &[&CombatRow<T>]| -> Vec<(ObjectId, T)> {
            rows.iter()
                .filter_map(|(id, _, options)| Some((*id, options.first()?.0)))
                .collect()
        };
        let all: Vec<&CombatRow<T>> = rows.iter().collect();
        let plain = legal(&[]) && legal(&pick(&all)) && rows.iter().all(|row| legal(&pick(&[row])));
        return plain.then_some(None);
    };
    let mut keys = Vec::new();
    // Mixed-radix counter: picks[i] == 0 leaves row i out, k pairs it with option k-1.
    let mut picks = vec![0usize; rows.len()];
    for _ in 0..total {
        let pairs: Vec<(ObjectId, T)> = rows
            .iter()
            .zip(&picks)
            .filter(|(_, pick)| **pick > 0)
            .map(|((id, _, options), pick)| (*id, options[pick - 1].0))
            .collect();
        if legal(&pairs) {
            let refs: Vec<String> = rows
                .iter()
                .zip(&picks)
                .filter(|(_, pick)| **pick > 0)
                .map(|((_, r, options), pick)| format!("{r}>{}", options[pick - 1].1))
                .collect();
            keys.push(format!("{kind}:{}", refs.join(",")));
        }
        for (pick, (_, _, options)) in picks.iter_mut().zip(rows) {
            *pick += 1;
            if *pick <= options.len() {
                break;
            }
            *pick = 0;
        }
    }
    Some((keys.len() < total).then_some(keys))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PlayOption {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AttackOption {
    pub r: String,
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BlockOption {
    pub r: String,
    pub attackers: Vec<String>,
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
    /// The key of the play that was made, in the terms of
    /// [`ReviewPrompt::choices`]. Absent when it was none of those plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<String>,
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
    choices: Option<ReviewChoices>,
    play: Option<String>,
    history: Vec<(usize, HistoryLine)>,
    history_partial: bool,
    played: Vec<(usize, HistoryLine)>,
    playing: bool,
    played_count: usize,
    /// The play opens with a stand-in line ("You: cast spell"): the reviewed
    /// action logged nothing yet. Its Pay press brings the line that names
    /// the spell, which replaces the stand-in. A cast backed out of keeps it.
    played_stand_in: bool,
    /// The seat is paying for a spell or ability by hand: its next pass is
    /// the Pay press, which is part of the play and not a pass.
    paying: bool,
    continuation: Vec<(usize, HistoryLine)>,
    /// What the live server's cast hold showed this seat of the other seat's
    /// plays: one still being paid for, or backed out of, was never shown.
    hold: SeatHold,
    before_view: Option<GameState>,
    unavailable: Option<&'static str>,
    winner: Option<Option<u8>>,
    match_winner: Option<u8>,
}

impl Visitor for PositionVisitor {
    fn before(&mut self, act: &Act, state: &GameState) {
        self.hold.before(act, state);
        if act.game != self.game {
            self.before_view = None;
            return;
        }
        self.paying =
            act.actor == self.seat && matches!(state.waiting_for, WaitingFor::ManaPayment { .. });
        // The board this seat was shown: while the other seat has a play
        // under way, the one from before it.
        let held = self.hold.board_for(state).cloned();
        let state = held.as_ref().unwrap_or(state);
        let view = filter_state_for_player(state, self.seat);
        if act.ordinal == self.target {
            let (board, refs) = seat_view_with_refs(&view, self.seat);
            let choices = review_choices(state, &view, self.seat, &refs);
            self.play = choices
                .as_ref()
                .and_then(|c| play_key(c, &act.entry["action"], &view, self.seat, &refs));
            self.choices = choices;
            self.prompt = Some((board, Vec::new()));
        }
        self.before_view = Some(view);
    }

    fn applied(&mut self, act: &Act, state: &GameState, result: &ActionResult) {
        // The lines this action showed the seat, and the board they were
        // shown on. A step of the other seat's play under way showed nothing;
        // its lines come with the action that finishes the play, or never if
        // the play is backed out of.
        let (shown_lines, held) = match self.hold.shown(act, state, result) {
            Shown::Hidden => (Vec::new(), None),
            Shown::Held { base, lines } => (lines, Some(base)),
            Shown::Real { mut withheld } => {
                withheld.extend(result.log_entries.iter().cloned());
                (withheld, None)
            }
        };
        if act.game == self.game {
            let after = filter_state_for_player(held.as_deref().unwrap_or(state), self.seat);
            let lines = seat_lines(
                &shown_lines,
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
                    // Pay, pressed for a spell paid by hand, reaches the
                    // server as a pass. It finishes the play (the "casts"
                    // line comes with it); it does not pass priority.
                    let pay = act.entry["action"]["type"] == "PassPriority" && self.paying;
                    let is_pass = act.entry["action"]["type"] == "PassPriority" && !pay;
                    if act.ordinal == self.target || !is_pass {
                        self.played_count += 1;
                        let mut lines = lines;
                        // A pass logs only what happened next (a new step); say it was a pass.
                        if act.ordinal == self.target && (is_pass || lines.is_empty()) {
                            lines.clear();
                            lines.push(HistoryLine {
                                turn: act.turn,
                                phase: act.phase.clone(),
                                text: if pay {
                                    "You pay".to_string()
                                } else {
                                    own_action_label(&act.entry["action"])
                                },
                            });
                            // "You: cast spell" stands for the play until Pay names it.
                            self.played_stand_in = !is_pass && !pay;
                        } else if act.entry["action"]["type"] == "CancelCast" {
                            // Backed out of: the stand-in is all there is to say.
                            self.played_stand_in = false;
                        } else if pay && !lines.is_empty() && self.played_stand_in {
                            // The stand-in is the play's first line: the play now has its own.
                            self.played.remove(0);
                            self.played_stand_in = false;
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
        self.hold.reset();
        self.before_view = None;
    }

    fn lost(&mut self) {
        // As live: the restarted server held nothing.
        self.hold.reset();
    }

    fn takeback(&mut self, _marker: &Value) {
        self.hold.takeback();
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
        choices: None,
        play: None,
        history: Vec::new(),
        history_partial: false,
        played: Vec::new(),
        playing: false,
        played_count: 0,
        played_stand_in: false,
        paying: false,
        continuation: Vec::new(),
        hold: SeatHold::new(act.actor),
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
            choices: visitor.choices.take(),
        },
        reveal: ReviewReveal {
            played: kept(std::mem::take(&mut visitor.played)),
            continuation: kept(std::mem::take(&mut visitor.continuation)),
            game_result,
            match_result,
            play: visitor.play.take(),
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

    /// The ref an object was already shown under, without handing out a new one.
    fn get(&self, id: ObjectId) -> Option<String> {
        self.map.get(&id).cloned()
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
#[cfg(test)]
fn seat_view(view: &GameState, seat: PlayerId) -> SeatView {
    seat_view_with_refs(view, seat).0
}

/// The seat's board, and the refs it gave each object shown.
fn seat_view_with_refs(view: &GameState, seat: PlayerId) -> (SeatView, Refs) {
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

    let board = SeatView {
        game: engine::game::match_flow::game_on_board(view),
        turn: view.turn_number,
        phase: format!("{:?}", view.phase),
        your_turn: view.active_player == seat,
        decision: waiting_kind(view),
        you,
        opponent: them,
        stack,
    };
    (board, refs)
}

// ---------------------------------------------------------------------------
// Choices: the decision as a set of plays that answers can be counted against
// ---------------------------------------------------------------------------

/// The plays the seat could make at this decision. `state` is the full state
/// (the engine's legal actions need it); every name and ref shown comes from
/// the seat's own `view` and board `refs`, so nothing hidden leaks.
fn review_choices(
    state: &GameState,
    view: &GameState,
    seat: PlayerId,
    refs: &Refs,
) -> Option<ReviewChoices> {
    match &state.waiting_for {
        WaitingFor::Priority { player } if *player == seat => {
            let (actions, _, _) = engine::ai_support::legal_actions_for_viewer(state, seat);
            let mut plays: Vec<PlayOption> = Vec::new();
            for action in &actions {
                if let Some(play) = priority_play(action, view) {
                    if !plays.iter().any(|p| p.key == play.key) {
                        plays.push(play);
                    }
                }
            }
            // Two different abilities of permanents with one name read the same.
            let labels: Vec<String> = plays.iter().map(|p| p.label.clone()).collect();
            for play in plays.iter_mut() {
                if labels.iter().filter(|l| **l == play.label).count() > 1 {
                    if let Some(index) = play.key.rsplit(':').next() {
                        let n = index.parse::<usize>().map_or(0, |i| i + 1);
                        play.label = format!("{} (ability {n})", play.label);
                    }
                }
            }
            // Pass last, after the things to do.
            plays.sort_by_key(|p| p.key == "pass");
            (!plays.is_empty()).then_some(ReviewChoices::Plays { plays })
        }
        WaitingFor::DeclareAttackers {
            player,
            valid_attacker_ids,
            valid_attack_targets,
            valid_attack_targets_by_attacker,
            attacker_constraints,
        } if *player == seat => {
            let rows: Vec<CombatRow<AttackTarget>> =
                in_board_order(view, valid_attacker_ids.iter().copied(), refs)
                    .into_iter()
                    .map(|(id, r)| {
                        // CR 508.1b: what each creature may attack; the aggregate list for
                        // prompts saved before the per-attacker map existed.
                        let targets = match valid_attack_targets_by_attacker {
                            Some(map) => map.get(&id).cloned().unwrap_or_default(),
                            None => valid_attack_targets.clone(),
                        };
                        let targets = targets
                            .into_iter()
                            .filter_map(|t| Some((t, attack_target_ref(&t, seat, refs)?)))
                            .collect();
                        (id, r, targets)
                    })
                    .collect();
            // CR 508.1c-d: limits and requirements apply to the declaration as a whole.
            let grouped = !attacker_constraints.is_empty();
            let declarations = legal_declarations("attack", &rows, grouped, |attacks| {
                engine::game::combat::validate_attack_declaration(state, attacks, &[]).is_ok()
            })?;
            let attackers = rows
                .into_iter()
                .map(|(_, r, targets)| AttackOption {
                    r,
                    targets: targets.into_iter().map(|(_, t)| t).collect(),
                })
                .collect();
            Some(ReviewChoices::Attack {
                attackers,
                declarations,
            })
        }
        WaitingFor::DeclareBlockers {
            player,
            valid_blocker_ids,
            valid_block_targets,
            block_requirements,
            blocker_constraints,
            must_be_blocked_targets,
            block_capacities,
        } if *player == seat => {
            let rows: Vec<CombatRow<ObjectId>> =
                in_board_order(view, valid_blocker_ids.iter().copied(), refs)
                    .into_iter()
                    .map(|(id, r)| {
                        let attackers = in_board_order(
                            view,
                            valid_block_targets.get(&id).into_iter().flatten().copied(),
                            refs,
                        );
                        (id, r, attackers)
                    })
                    .collect();
            // CR 509.1b-c: restrictions such as menace (CR 702.111b) and block
            // requirements apply to the declaration as a whole, so each one is
            // checked by the engine's validator.
            // CR 509.1a: a creature that may block more than one attacker can make a
            // block the picker (one attacker per blocker) can't show.
            if rows.iter().any(|(id, _, attackers)| {
                attackers.len() > 1 && block_capacities.get(id).is_some_and(|c| *c != Some(1))
            }) {
                return None;
            }
            let grouped = !block_requirements.is_empty()
                || !blocker_constraints.is_empty()
                || !must_be_blocked_targets.is_empty();
            let declarations = legal_declarations("block", &rows, grouped, |assignments| {
                engine::game::combat::validate_blockers_for_player(state, seat, assignments).is_ok()
            })?;
            let blockers = rows
                .into_iter()
                .map(|(_, r, attackers)| BlockOption {
                    r,
                    attackers: attackers.into_iter().map(|(_, a)| a).collect(),
                })
                .collect();
            Some(ReviewChoices::Block {
                blockers,
                declarations,
            })
        }
        _ => None,
    }
}

/// What a creature attacks, as the seat's board names it.
fn attack_target_ref(target: &AttackTarget, seat: PlayerId, refs: &Refs) -> Option<String> {
    match target {
        AttackTarget::Player(p) if *p != seat => Some("opponent".to_string()),
        AttackTarget::Player(_) => None,
        AttackTarget::Planeswalker(id) | AttackTarget::Battle(id) => refs.get(*id),
    }
}

/// Objects shown on the board, with their refs, in battlefield order (the
/// order the board lists them), so every reviewer's key reads the same.
fn in_board_order(
    view: &GameState,
    ids: impl IntoIterator<Item = ObjectId>,
    refs: &Refs,
) -> Vec<(ObjectId, String)> {
    let mut out: Vec<(usize, ObjectId, String)> = ids
        .into_iter()
        .filter_map(|id| {
            let position = view.battlefield.iter().position(|b| *b == id)?;
            Some((position, id, refs.get(id)?))
        })
        .collect();
    out.sort_by_key(|(position, _, _)| *position);
    out.dedup_by_key(|(_, id, _)| *id);
    out.into_iter().map(|(_, id, r)| (id, r)).collect()
}

/// A priority action as a play. Copies of one card are the same play, and so
/// are the same ability of permanents sharing a name. Kinds other than cast,
/// land, activate and pass are left out: the reviewer describes those in text.
pub(crate) fn priority_play(action: &GameAction, view: &GameState) -> Option<PlayOption> {
    match action {
        GameAction::PassPriority => Some(PlayOption {
            key: "pass".into(),
            label: "Pass".into(),
        }),
        GameAction::PlayLand { object_id, .. } => {
            let name = visible_name(view, *object_id)?;
            Some(PlayOption {
                key: format!("land:{name}"),
                label: format!("Play {name}"),
            })
        }
        GameAction::CastSpell { object_id, .. } => {
            let name = visible_name(view, *object_id)?;
            Some(PlayOption {
                key: format!("cast:{name}"),
                label: format!("Cast {name}"),
            })
        }
        GameAction::ActivateAbility {
            source_id,
            ability_index,
            ..
        } => {
            let name = visible_name(view, *source_id)?;
            Some(PlayOption {
                key: format!("activate:{name}:{ability_index}"),
                label: format!("Activate {name}"),
            })
        }
        _ => None,
    }
}

/// The key of the play recorded in the log, in the terms of `choices`.
fn play_key(
    choices: &ReviewChoices,
    action: &Value,
    view: &GameState,
    seat: PlayerId,
    refs: &Refs,
) -> Option<String> {
    let action: GameAction = serde_json::from_value(action.clone()).ok()?;
    match (choices, &action) {
        (ReviewChoices::Plays { .. }, _) => priority_play(&action, view).map(|p| p.key),
        (ReviewChoices::Attack { attackers, .. }, GameAction::DeclareAttackers { attacks, .. }) => {
            let chosen: Vec<(String, String)> = attacks
                .iter()
                .filter_map(|(id, target)| {
                    Some((refs.get(*id)?, attack_target_ref(target, seat, refs)?))
                })
                .collect();
            let mut pairs: Vec<String> = Vec::new();
            for attacker in attackers {
                for target in &attacker.targets {
                    if chosen.contains(&(attacker.r.clone(), target.clone())) {
                        pairs.push(format!("{}>{}", attacker.r, target));
                    }
                }
            }
            Some(format!("attack:{}", pairs.join(",")))
        }
        (ReviewChoices::Block { blockers, .. }, GameAction::DeclareBlockers { assignments }) => {
            let chosen: Vec<(String, String)> = assignments
                .iter()
                .filter_map(|(b, a)| Some((refs.get(*b)?, refs.get(*a)?)))
                .collect();
            let mut pairs: Vec<String> = Vec::new();
            for blocker in blockers {
                for attacker in &blocker.attackers {
                    if chosen.contains(&(blocker.r.clone(), attacker.clone())) {
                        pairs.push(format!("{}>{}", blocker.r, attacker));
                    }
                }
            }
            Some(format!("block:{}", pairs.join(",")))
        }
        _ => None,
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

    /// Thirteen creatures that may each attack the opponent: too many
    /// combinations to check one by one. With nothing tying them together the
    /// picker stays (any subset is legal); a group rule or a refused lone
    /// attacker drops it rather than count picks it can't check.
    #[test]
    fn a_big_combat_keeps_its_picker_only_when_nothing_ties_creatures_together() {
        let rows: Vec<CombatRow<u8>> = (0..13)
            .map(|i| {
                (
                    ObjectId(i),
                    format!("o{i}"),
                    vec![(0u8, "opponent".to_string())],
                )
            })
            .collect();
        assert_eq!(
            legal_declarations("attack", &rows, false, |_| true),
            Some(None)
        );
        assert_eq!(legal_declarations("attack", &rows, true, |_| true), None);
        // "Can't attack alone": a lone attacker is refused.
        assert_eq!(
            legal_declarations("attack", &rows, false, |pairs| pairs.len() != 1),
            None
        );
        // Small boards are listed whole: two attackers, only both together.
        let both = legal_declarations("attack", &rows[..2], false, |pairs| {
            pairs.is_empty() || pairs.len() == 2
        });
        assert_eq!(
            both,
            Some(Some(vec![
                "attack:".to_string(),
                "attack:o0>opponent,o1>opponent".to_string()
            ]))
        );
    }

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
