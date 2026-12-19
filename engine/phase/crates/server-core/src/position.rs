//! Positions for the simulator: points of a recorded game written as boards
//! that name cards by their Oracle names and nothing of this engine's own.
//!
//! Input is a finished decision log (see [`crate::decision_log`]), replayed the
//! way blind review replays it ([`crate::review`]). A position is taken at a
//! **clean point**: the stack is empty, no mana floats, no attack is under way,
//! and a player has priority or is about to declare attackers. Other points
//! cannot be set up by a board description alone, so they are reached instead
//! by what a position carries beside its board: `window`, every play either
//! seat made from that point to the end of the turn, in order. A reader that
//! wants the decision a player faced with a spell on the stack starts from the
//! clean point before it and replays the other seat's plays from `window`.
//!
//! Positions are taken at the first clean point of every turn and at every
//! clean point where the player to act began a play. Mulligan decisions are
//! positions of their own kind.
//!
//! This is the `full` projection: both hands and the true library order. It
//! is for admins and offline tools, like the raw log it is made from.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use engine::ai_support::legal_actions_for_viewer;
use engine::database::CardDatabase;
use engine::game::ability_utils::flatten_targets_in_chain;
use engine::game::combat::AttackTarget;
use engine::game::game_object::AttachTarget;
use engine::types::ability::{ChosenAttribute, TargetRef};
use engine::types::actions::{GameAction, MulliganChoice};
use engine::types::card_type::CoreType;
use engine::types::events::{ActivatedAbilityKind, GameEvent};
use engine::types::game_state::{
    ActionResult, CastingVariant, GameState, StackEntryKind, WaitingFor,
};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use serde::Serialize;
use serde_json::Value;

use crate::filter::filter_state_for_player;
use crate::review::{priority_play, read_lines, replay, taken_back, visible, Act as LogAct, Line};

/// Bumped on any change a reader of positions must know about.
pub const POSITION_SCHEMA: u32 = 1;

/// A seat as positions name it: `A` is seat 0 of the log, `B` seat 1.
fn seat(player: PlayerId) -> &'static str {
    if player.0 == 0 {
        "A"
    } else {
        "B"
    }
}

/// A step as the simulator's scenario syntax names it.
fn step_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Untap => "untap",
        Phase::Upkeep => "upkeep",
        Phase::Draw => "draw",
        Phase::PreCombatMain => "precombat_main",
        Phase::BeginCombat => "begin_combat",
        Phase::DeclareAttackers => "declare_attackers",
        Phase::DeclareBlockers => "declare_blockers",
        Phase::CombatDamage => "combat_damage",
        Phase::EndCombat => "end_combat",
        Phase::PostCombatMain => "postcombat_main",
        Phase::End => "end",
        Phase::Cleanup => "cleanup",
    }
}

/// Where a position comes from: the log, and the decision it stands before.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_id: Option<String>,
    /// How many `act` lines come before the decision in the log.
    pub ordinal: usize,
    /// The decision's line in the decompressed log.
    pub line: usize,
    pub build: Value,
}

/// One play: a spell cast, a land played, an ability activated, an attacker
/// or a blocker declared, a hand kept or sent back.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Play {
    pub seat: &'static str,
    /// `cast`, `play`, `activate`, `attack`, `block`, `keep` or `mulligan`;
    /// `other` for a play this export does not describe (crewing, equipping
    /// by its own action, turning a card face up and the like).
    pub verb: &'static str,
    /// The spell, the land, the source of the ability, the attacker (for a
    /// block too, whose blocker is the one target). Empty for a hand kept. For
    /// `other`, the name of the log's action.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub card: String,
    /// Card names, or `player A` / `player B`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
    pub step: &'static str,
    /// What was already on the stack when this went onto it, top first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub on_stack: Vec<String>,
    /// The decision that finished the play.
    pub ordinal: usize,
    /// Which ability of its source, as the log's action numbers it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ability: Option<usize>,
    /// The X of a spell or ability with X in its cost.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<u32>,
    /// How a spell was cast where not in the usual way: the engine's name for
    /// it (`Warp`, `Adventure`, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AttachedTo {
    /// The seat whose battlefield list holds the permanent, or the player
    /// when `index` is absent (an Aura on a player).
    pub seat: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub card: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Permanent {
    pub card: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tapped: bool,
    /// Counters by the name printed on cards (`+1/+1`, `loyalty`, `oil`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub counters: BTreeMap<String, u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attached_to: Option<AttachedTo>,
    /// Its controller has not controlled it since their own latest turn
    /// began: a creature like this can't attack or pay a tap cost. Said of the
    /// other player's permanents too, which came on their turn.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sick: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub damage: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub token: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub face_down: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub transformed: bool,
    /// The owner, when another player controls the permanent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<&'static str>,
    /// What was chosen as the permanent entered ("As this land enters,
    /// choose a basic land type").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chosen: Vec<Chosen>,
    /// Card types, lowercase, as this engine computes them now.
    pub types: Vec<String>,
    /// Power, toughness and loyalty as this engine computes them now, for a
    /// reader to check its own against.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toughness: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loyalty: Option<u32>,
}

/// A choice a permanent remembers, in words a reader of another engine
/// can set up: a color (`red`), a creature type (`Human`) or a basic land
/// type (`Island`). Any other choice is `other`, with no value: the reader
/// knows the permanent carries something the position does not say.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Chosen {
    /// `color`, `creatureType`, `landType` or `other`.
    pub kind: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
}

fn chosen(attribute: &ChosenAttribute) -> Chosen {
    let said = |kind: &'static str, value: String| Chosen { kind, value };
    match attribute {
        ChosenAttribute::Color(color) => said("color", format!("{color:?}").to_lowercase()),
        ChosenAttribute::CreatureType(name) => said("creatureType", name.clone()),
        ChosenAttribute::BasicLandType(land) => said("landType", format!("{land:?}")),
        ChosenAttribute::CardType(_)
        | ChosenAttribute::OddOrEven(_)
        | ChosenAttribute::CardName(_)
        | ChosenAttribute::Number(_)
        | ChosenAttribute::RevealedNumber(_)
        | ChosenAttribute::Player(_)
        | ChosenAttribute::TwoColors(_)
        | ChosenAttribute::TributeOutcome(_)
        | ChosenAttribute::Keyword(_)
        | ChosenAttribute::Label(_)
        | ChosenAttribute::Card(_)
        | ChosenAttribute::Counter(_)
        | ChosenAttribute::Direction(_)
        | ChosenAttribute::CopiableSnapshot(_)
        | ChosenAttribute::NotedManaSpent(_) => said("other", String::new()),
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub life: i32,
    #[serde(skip_serializing_if = "is_zero")]
    pub poison: u32,
    #[serde(skip_serializing_if = "is_zero")]
    pub energy: u32,
    /// Lands this player has played this turn.
    #[serde(skip_serializing_if = "is_zero")]
    pub lands_played: u32,
    /// Mulligans this player has taken (mulligan positions).
    #[serde(skip_serializing_if = "is_zero")]
    pub mulligans: u32,
    pub battlefield: Vec<Permanent>,
    pub hand: Vec<String>,
    /// Oldest first, as the graveyard lies.
    pub graveyard: Vec<String>,
    /// Cards this player owns in exile.
    pub exile: Vec<String>,
    /// The true order, top card first.
    pub library: Vec<String>,
    /// Cards of the other player's hand this player has been shown.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub knows_of_other_hand: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Sides {
    #[serde(rename = "A")]
    pub a: Side,
    #[serde(rename = "B")]
    pub b: Side,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DecisionPoint {
    pub seat: &'static str,
    /// `priority`, `attack` or `mulligan`.
    pub kind: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub schema: u32,
    pub projection: &'static str,
    pub source: Source,
    pub game: u8,
    pub turn: u32,
    pub active: &'static str,
    pub step: &'static str,
    pub decision: DecisionPoint,
    /// The first clean point of its turn, with nothing played in the turn yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub turn_start: bool,
    pub players: Sides,
    /// The plays this engine offers the deciding seat here (`cast:Name`,
    /// `land:Name`, `activate:Name:index`, `pass`), for a reader to check its
    /// own offers against.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub legal: Vec<String>,
    /// Plays already made this turn, before this point.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<Play>,
    /// Plays made from this point to the end of the turn, by either seat.
    pub window: Vec<Play>,
    /// False when `earlier` and `window` may not be all the turn's plays: a
    /// decision of the turn could not be replayed, one in the rest of the turn
    /// was taken back (`window` then holds only the line that stood), a
    /// player gave up the game before the turn ended, or the log stops in it.
    pub window_complete: bool,
    /// Who won the game, once it ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub winner: Option<&'static str>,
}

/// What an export found, for the caller to print.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PositionSummary {
    pub decisions: usize,
    /// Decisions replay could not reach or reproduce.
    pub unverified: usize,
    pub taken_back: usize,
    /// Decisions standing at a clean point.
    pub clean: usize,
    pub positions: usize,
    pub turn_starts: usize,
    pub mulligans: usize,
    pub plays: usize,
}

pub struct PositionExport {
    /// The log's own account of itself: build, seats' lists, results.
    pub header: Value,
    pub positions: Vec<Position>,
    pub summary: PositionSummary,
}

// ---------------------------------------------------------------------------
// Reading the board
// ---------------------------------------------------------------------------

fn name_of(state: &GameState, id: ObjectId) -> String {
    state
        .objects
        .get(&id)
        .map(|o| o.name.clone())
        .unwrap_or_default()
}

/// A clean point: a board description alone sets it up. A player has priority
/// with an empty stack, or the attack is not yet declared.
fn clean(state: &GameState) -> Option<DecisionPoint> {
    let decision = match &state.waiting_for {
        WaitingFor::Priority { player } => DecisionPoint {
            seat: seat(*player),
            kind: "priority",
        },
        WaitingFor::DeclareAttackers { player, .. } => DecisionPoint {
            seat: seat(*player),
            kind: "attack",
        },
        _ => return None,
    };
    let attack_under_way = state
        .combat
        .as_ref()
        .is_some_and(|combat| !combat.attackers.is_empty());
    let mana_floats = state.players.iter().any(|p| !p.mana_pool.is_empty());
    (state.stack.is_empty() && !attack_under_way && !mana_floats && state.players.len() == 2)
        .then_some(decision)
}

fn side(state: &GameState, player: PlayerId, mulligans: u32) -> Side {
    let other = PlayerId(1 - player.0.min(1));
    let names = |ids: &mut dyn Iterator<Item = &ObjectId>| -> Vec<String> {
        ids.map(|id| name_of(state, *id)).collect()
    };
    let Some(p) = state.players.iter().find(|p| p.id == player) else {
        return Side {
            life: 0,
            poison: 0,
            energy: 0,
            lands_played: 0,
            mulligans,
            battlefield: Vec::new(),
            hand: Vec::new(),
            graveyard: Vec::new(),
            exile: Vec::new(),
            library: Vec::new(),
            knows_of_other_hand: Vec::new(),
        };
    };
    // What this player has been shown of the other hand is what their own
    // projection of the state names there.
    let view = filter_state_for_player(state, player);
    let knows_of_other_hand = view
        .players
        .iter()
        .find(|q| q.id == other)
        .map(|q| {
            q.hand
                .iter()
                .filter_map(|id| view.objects.get(id))
                .filter(|o| visible(o))
                .map(|o| o.name.clone())
                .collect()
        })
        .unwrap_or_default();
    Side {
        life: p.life,
        poison: p.poison_counters,
        energy: p.energy,
        lands_played: u32::from(p.lands_played_this_turn),
        mulligans,
        battlefield: battlefield(state, player),
        hand: names(&mut p.hand.iter()),
        graveyard: names(&mut p.graveyard.iter()),
        exile: names(
            &mut state
                .exile
                .iter()
                .filter(|id| state.objects.get(*id).is_some_and(|o| o.owner == player)),
        ),
        library: names(&mut p.library.iter()),
        knows_of_other_hand,
    }
}

/// The permanents a player controls, in the order they came to the battlefield.
fn battlefield(state: &GameState, player: PlayerId) -> Vec<Permanent> {
    let controlled = |who: PlayerId| -> Vec<ObjectId> {
        state
            .battlefield
            .iter()
            .copied()
            .filter(|id| state.objects.get(id).is_some_and(|o| o.controller == who))
            .collect()
    };
    let lists = [controlled(PlayerId(0)), controlled(PlayerId(1))];
    let place = |id: ObjectId| -> Option<AttachedTo> {
        lists.iter().enumerate().find_map(|(s, list)| {
            list.iter().position(|x| *x == id).map(|index| AttachedTo {
                seat: seat(PlayerId(s as u8)),
                index: Some(index),
                card: name_of(state, id),
            })
        })
    };
    lists[usize::from(player.0.min(1))]
        .iter()
        .filter_map(|id| state.objects.get(id))
        .map(|object| {
            let is_creature = object.card_types.core_types.contains(&CoreType::Creature);
            Permanent {
                card: object.name.clone(),
                tapped: object.tapped,
                counters: object
                    .counters
                    .iter()
                    .filter(|(_, n)| **n > 0)
                    .map(|(kind, n)| (kind.display_phrase().into_owned(), *n))
                    .collect(),
                attached_to: match object.attached_to {
                    Some(AttachTarget::Object(host)) => place(host),
                    Some(AttachTarget::Player(p)) => Some(AttachedTo {
                        seat: seat(p),
                        index: None,
                        card: String::new(),
                    }),
                    None => None,
                },
                // Kept for every permanent: a Vehicle or a land that becomes
                // a creature later in the turn is asked the same.
                sick: object.summoning_sick,
                damage: object.damage_marked,
                token: object.is_token,
                face_down: object.face_down,
                transformed: object.transformed,
                owner: (object.owner != object.controller).then(|| seat(object.owner)),
                chosen: object.chosen_attributes.iter().map(chosen).collect(),
                types: object
                    .card_types
                    .core_types
                    .iter()
                    .map(|t| format!("{t:?}").to_lowercase())
                    .collect(),
                power: if is_creature { object.power } else { None },
                toughness: if is_creature { object.toughness } else { None },
                loyalty: object.loyalty,
            }
        })
        .collect()
}

/// The plays this engine offers `player` at a priority decision.
fn legal(state: &GameState, player: PlayerId) -> Vec<String> {
    let view = filter_state_for_player(state, player);
    let (actions, _, _) = legal_actions_for_viewer(state, player);
    let mut keys: Vec<String> = actions
        .iter()
        .filter_map(|action| priority_play(action, &view))
        .map(|play| play.key)
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

// ---------------------------------------------------------------------------
// Reading the plays
// ---------------------------------------------------------------------------

/// The plays an applied action finished, read from the engine's own events.
/// `state` is the position after the action; `step` the step it was made in.
/// `before` names the objects of the position before the action: a token
/// sacrificed to pay for an ability is no object of `state` any more.
fn plays_of(
    result: &ActionResult,
    state: &GameState,
    before: &HashMap<ObjectId, String>,
    activating: &HashMap<ObjectId, usize>,
    step: Phase,
    ordinal: usize,
) -> Vec<Play> {
    let step = step_name(step);
    let name_of = |state: &GameState, id: ObjectId| -> String {
        match state.objects.get(&id) {
            Some(object) => object.name.clone(),
            None => before.get(&id).cloned().unwrap_or_default(),
        }
    };
    let target_name = |state: &GameState, target: &TargetRef| -> String {
        match target {
            TargetRef::Object(id) => name_of(state, *id),
            TargetRef::Player(p) => format!("player {}", seat(*p)),
        }
    };
    // The names of what lies on the stack under the entry `above`, top first.
    let under = |above: usize| -> Vec<String> {
        state
            .stack
            .iter()
            .take(above)
            .rev()
            .map(|entry| match &entry.kind {
                StackEntryKind::Spell { .. } => name_of(state, entry.id),
                _ => name_of(state, entry.source_id),
            })
            .collect()
    };
    let mut plays = Vec::new();
    for event in &result.events {
        match event {
            // The spell became cast.
            GameEvent::SpellCast {
                controller,
                object_id,
                ..
            } => {
                let at = state.stack.iter().position(|e| e.id == *object_id);
                let spell = at.and_then(|i| match &state.stack[i].kind {
                    StackEntryKind::Spell {
                        ability,
                        casting_variant,
                        ..
                    } => Some((ability.as_deref(), *casting_variant)),
                    _ => None,
                });
                let ability = spell.and_then(|(ability, _)| ability);
                // Every target of the spell, those of its later instructions
                // too.
                let targets = ability
                    .map(|ability| {
                        flatten_targets_in_chain(ability)
                            .iter()
                            .map(|t| target_name(state, t))
                            .collect()
                    })
                    .unwrap_or_default();
                let x = state
                    .objects
                    .get(object_id)
                    .and_then(|object| object.cost_x_paid)
                    .or(ability.and_then(|ability| ability.chosen_x));
                plays.push(Play {
                    seat: seat(*controller),
                    verb: "cast",
                    card: name_of(state, *object_id),
                    targets,
                    step,
                    on_stack: at.map(under).unwrap_or_default(),
                    ordinal,
                    ability: None,
                    x,
                    variant: spell
                        .map(|(_, variant)| variant)
                        .filter(|variant| *variant != CastingVariant::Normal)
                        .map(|variant| format!("{variant:?}")),
                });
            }
            // A land was played.
            GameEvent::LandPlayed {
                object_id,
                player_id,
                ..
            } => plays.push(Play {
                seat: seat(*player_id),
                verb: "play",
                card: name_of(state, *object_id),
                targets: Vec::new(),
                step,
                on_stack: Vec::new(),
                ordinal,
                ability: None,
                x: None,
                variant: None,
            }),
            // An activated ability. A mana ability is part of paying for
            // something else and is no play of its own.
            GameEvent::AbilityActivated {
                player_id,
                source_id,
                kind,
                ..
            } if *kind != ActivatedAbilityKind::Mana => {
                let at = state.stack.iter().rposition(|e| {
                    matches!(&e.kind, StackEntryKind::ActivatedAbility { source_id: s, .. } if s == source_id)
                });
                let ability = at.and_then(|i| match &state.stack[i].kind {
                    StackEntryKind::ActivatedAbility { ability, .. } => Some(ability.as_ref()),
                    _ => None,
                });
                let targets = ability
                    .map(|ability| {
                        flatten_targets_in_chain(ability)
                            .iter()
                            .map(|t| target_name(state, t))
                            .collect()
                    })
                    .unwrap_or_default();
                plays.push(Play {
                    seat: seat(*player_id),
                    verb: "activate",
                    card: name_of(state, *source_id),
                    targets,
                    step,
                    on_stack: at.map(under).unwrap_or_default(),
                    ordinal,
                    ability: activating.get(source_id).copied(),
                    x: ability.and_then(|ability| ability.chosen_x),
                    variant: None,
                });
            }
            // The declared attackers, each with what it attacks.
            GameEvent::AttackersDeclared { attacks, .. } => {
                for (attacker, target) in attacks {
                    let controller = state
                        .objects
                        .get(attacker)
                        .map(|o| o.controller)
                        .unwrap_or(state.active_player);
                    plays.push(Play {
                        seat: seat(controller),
                        verb: "attack",
                        card: name_of(state, *attacker),
                        targets: vec![match target {
                            AttackTarget::Player(p) => format!("player {}", seat(*p)),
                            AttackTarget::Planeswalker(id) | AttackTarget::Battle(id) => {
                                name_of(state, *id)
                            }
                        }],
                        step: step_name(Phase::DeclareAttackers),
                        on_stack: Vec::new(),
                        ordinal,
                        ability: None,
                        x: None,
                        variant: None,
                    });
                }
            }
            // The declared blockers, each with the attacker it blocks.
            GameEvent::BlockersDeclared { assignments, .. } => {
                for (blocker, attacker) in assignments {
                    let controller = state
                        .objects
                        .get(blocker)
                        .map(|o| o.controller)
                        .unwrap_or(PlayerId(1 - state.active_player.0.min(1)));
                    plays.push(Play {
                        seat: seat(controller),
                        verb: "block",
                        card: name_of(state, *attacker),
                        targets: vec![name_of(state, *blocker)],
                        step: step_name(Phase::DeclareBlockers),
                        on_stack: Vec::new(),
                        ordinal,
                        ability: None,
                        x: None,
                        variant: None,
                    });
                }
            }
            _ => {}
        }
    }
    plays
}

// ---------------------------------------------------------------------------
// Replay
// ---------------------------------------------------------------------------

/// One recorded decision as replay saw it.
struct Seen {
    ordinal: usize,
    line: usize,
    game: u8,
    /// The turn the board was in when the decision was made.
    turn: u32,
    verified: bool,
    /// The board before the decision, when it stood at a clean point.
    board: Option<(GameState, DecisionPoint)>,
    /// The player to act began a play with this decision.
    begins_play: bool,
    /// A hand kept or sent back, with the board it was decided on.
    mulligan: Option<(GameState, PlayerId, &'static str)>,
    plays: Vec<Play>,
}

#[derive(Default)]
struct Collector {
    seen: Vec<Seen>,
    /// Decision counts at which the game went on outside play (a takeback, a
    /// concession): a turn's plays do not run across one.
    breaks: Vec<usize>,
    /// Decision counts at which the log lost a play (a cut-off line, a
    /// change it never recorded): no turn around one is known whole.
    gaps: Vec<usize>,
    draft: Option<Seen>,
    step: Phase,
    /// The objects of the position before the decision being replayed.
    names: HashMap<ObjectId, String>,
    /// The ability each source was last asked to activate: the event that
    /// says it was activated comes decisions later and names only the source.
    activating: HashMap<ObjectId, usize>,
    /// The action being replayed, where it starts a play of a kind the
    /// events do not describe.
    other: Option<String>,
    winners: BTreeMap<u8, Option<u8>>,
}

/// What a recorded action is to a position when it is taken with priority.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    /// Passing, or changing a setting: no play.
    Nothing,
    /// The start of a play that `plays_of` reads from the events.
    Play,
    /// The start of a play the events here do not describe.
    Other,
}

fn start_of(action: &Value) -> Start {
    match action["type"].as_str() {
        Some(
            "PassPriority"
            | "ReorderHand"
            | "UntapLandForMana"
            | "SpendPoolMana"
            | "UnspendPoolMana"
            | "SetAutoPass"
            | "CancelAutoPass"
            | "SetPhaseStops"
            | "SetPriorityPassingMode"
            | "SetPriorityYield"
            | "SetMayTriggerAutoChoice"
            | "SetTriggerOrderTemplate"
            | "SetReplacementAutoChoice"
            | "UnAction"
            | "Debug"
            | "GrantDebugPermission"
            | "RevokeDebugPermission"
            | "Concede"
            | "RespondToShortcut"
            | "DeclineShortcut",
        )
        | None => Start::Nothing,
        Some(
            "CastSpell" | "PlayLand" | "ActivateAbility" | "DeclareAttackers" | "TapLandForMana"
            | "ActivateManaSource",
        ) => Start::Play,
        Some(_) => Start::Other,
    }
}

impl crate::review::Visitor for Collector {
    fn before(&mut self, act: &LogAct, state: &GameState) {
        self.step = state.phase;
        self.names = state
            .objects
            .iter()
            .map(|(id, object)| (*id, object.name.clone()))
            .collect();
        let mulligan = match (
            &state.waiting_for,
            serde_json::from_value::<GameAction>(act.entry["action"].clone()),
        ) {
            (WaitingFor::MulliganDecision { .. }, Ok(GameAction::MulliganDecision { choice })) => {
                match choice {
                    MulliganChoice::Keep => Some((state.clone(), act.actor, "keep")),
                    MulliganChoice::Mulligan => Some((state.clone(), act.actor, "mulligan")),
                    _ => None,
                }
            }
            _ => None,
        };
        let action = &act.entry["action"];
        let with_priority = matches!(state.waiting_for, WaitingFor::Priority { .. });
        let start =
            if with_priority || matches!(state.waiting_for, WaitingFor::DeclareAttackers { .. }) {
                start_of(action)
            } else {
                Start::Nothing
            };
        if let Ok(GameAction::ActivateAbility {
            source_id,
            ability_index,
            ..
        }) = serde_json::from_value::<GameAction>(action.clone())
        {
            self.activating.insert(source_id, ability_index);
        }
        self.other = (with_priority && start == Start::Other)
            .then(|| action["type"].as_str().unwrap_or_default().to_string());
        // A player who gives up the game cuts the turn short.
        if action["type"] == "Concede" {
            self.breaks.push(self.seen.len() + 1);
        }
        self.draft = Some(Seen {
            ordinal: act.ordinal,
            line: act.line,
            game: act.game,
            turn: state.turn_number,
            verified: true,
            board: clean(state).map(|decision| (state.clone(), decision)),
            begins_play: start != Start::Nothing,
            mulligan,
            plays: Vec::new(),
        });
    }

    fn applied(&mut self, act: &LogAct, state: &GameState, result: &ActionResult) {
        if let Some(mut seen) = self.draft.take() {
            seen.plays = plays_of(
                result,
                state,
                &self.names,
                &self.activating,
                self.step,
                act.ordinal,
            );
            // Said even so, so that a reader does not take the turn's plays
            // for the whole of what was done.
            if let Some(action) = self.other.take() {
                if seen.plays.is_empty() {
                    seen.plays.push(Play {
                        seat: seat(act.actor),
                        verb: "other",
                        card: action,
                        targets: Vec::new(),
                        step: step_name(self.step),
                        on_stack: Vec::new(),
                        ordinal: act.ordinal,
                        ability: None,
                        x: None,
                        variant: None,
                    });
                }
            }
            self.seen.push(seen);
        }
        if let Some(games) = state.match_games.as_deref() {
            for game in games {
                self.winners
                    .entry(game.game_number)
                    .or_insert(game.winner.map(|w| w.0));
            }
        }
    }

    fn unverified(&mut self, act: &LogAct, _reason: &'static str) {
        self.draft = None;
        self.other = None;
        self.seen.push(Seen {
            ordinal: act.ordinal,
            line: act.line,
            game: act.game,
            turn: act.turn,
            verified: false,
            board: None,
            begins_play: false,
            mulligan: None,
            plays: Vec::new(),
        });
    }

    fn takeback(&mut self, _marker: &Value) {
        self.breaks.push(self.seen.len());
    }

    fn lost(&mut self) {
        self.gaps.push(self.seen.len());
    }

    fn match_conceded(&mut self, _actor: Option<PlayerId>, _state: Option<&GameState>) {
        self.breaks.push(self.seen.len());
    }

    fn end(&mut self, entry: &Value) {
        if let Some(games) = entry["games"].as_array() {
            for game in games {
                if let Some(number) = game["number"].as_u64() {
                    self.winners
                        .entry(number as u8)
                        .or_insert(game["winner"].as_u64().map(|w| w as u8));
                }
            }
        }
    }
}

/// Every position of a log. Replays the whole log once.
pub fn export_positions(
    text: &str,
    db: &Arc<CardDatabase>,
    record_id: Option<&str>,
) -> Result<PositionExport, String> {
    let lines = read_lines(text)?;
    let mut collector = Collector::default();
    replay(&lines, db, &mut collector)?;
    let undone = taken_back(&lines);
    let undone = |s: &Seen| undone.get(s.ordinal).copied().unwrap_or(false);

    let start = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["t"] == "start")
        .unwrap_or(Value::Null);
    let end = lines
        .iter()
        .find_map(|l| match l {
            Line::End(entry) => Some(entry.clone()),
            _ => None,
        })
        .unwrap_or(Value::Null);
    let record_id = end["recordId"].as_str().or(record_id).map(str::to_string);
    let source = |s: &Seen| Source {
        kind: "phase-log",
        record_id: record_id.clone(),
        ordinal: s.ordinal,
        line: s.line,
        build: start["build"].clone(),
    };
    let winner = |game: u8| -> Option<&'static str> {
        collector
            .winners
            .get(&game)
            .copied()
            .flatten()
            .map(|w| seat(PlayerId(w)))
    };

    let seen = &collector.seen;
    let mut summary = PositionSummary {
        decisions: seen.len(),
        unverified: seen.iter().filter(|s| !s.verified).count(),
        taken_back: seen.iter().filter(|s| undone(s)).count(),
        clean: seen.iter().filter(|s| s.board.is_some()).count(),
        ..PositionSummary::default()
    };
    let mut positions = Vec::new();
    // Hands sent back so far, by game and seat.
    let mut sent_back: HashMap<(u8, u8), u32> = HashMap::new();
    // Decisions of one turn of one game lie together in the log, but for a
    // takeback that goes back into the turn before: that turn then has a
    // second run.
    let mut from = 0;
    while from < seen.len() {
        let (game, turn) = (seen[from].game, seen[from].turn);
        let mut to = from;
        while to < seen.len() && seen[to].game == game && seen[to].turn == turn {
            to += 1;
        }
        let stood = |s: &Seen| s.verified && !undone(s);
        let mut first_clean = true;
        for at in from..to {
            let s = &seen[at];
            if !stood(s) {
                continue;
            }
            if let Some((state, player, verb)) = &s.mulligan {
                let taken = |p: PlayerId| sent_back.get(&(game, p.0)).copied().unwrap_or(0);
                let (taken_a, taken_b) = (taken(PlayerId(0)), taken(PlayerId(1)));
                if *verb == "mulligan" {
                    *sent_back.entry((game, player.0)).or_default() += 1;
                }
                summary.mulligans += 1;
                summary.plays += 1;
                positions.push(Position {
                    schema: POSITION_SCHEMA,
                    projection: "full",
                    source: source(s),
                    game,
                    turn: state.turn_number.max(1),
                    active: seat(state.active_player),
                    step: step_name(state.phase),
                    decision: DecisionPoint {
                        seat: seat(*player),
                        kind: "mulligan",
                    },
                    turn_start: false,
                    players: Sides {
                        a: side(state, PlayerId(0), taken_a),
                        b: side(state, PlayerId(1), taken_b),
                    },
                    legal: Vec::new(),
                    earlier: Vec::new(),
                    window: vec![Play {
                        seat: seat(*player),
                        verb,
                        card: String::new(),
                        targets: Vec::new(),
                        step: step_name(state.phase),
                        on_stack: Vec::new(),
                        ordinal: s.ordinal,
                        ability: None,
                        x: None,
                        variant: None,
                    }],
                    window_complete: true,
                    winner: winner(game),
                });
                continue;
            }
            let Some((state, decision)) = &s.board else {
                continue;
            };
            // The turn's decisions before this one, an earlier run included.
            let before = || {
                seen[..at]
                    .iter()
                    .filter(move |x| x.game == game && x.turn == turn && !undone(x))
            };
            let earlier: Vec<Play> = before().flat_map(|x| x.plays.iter().cloned()).collect();
            let first = std::mem::replace(&mut first_clean, false);
            if !first && !s.begins_play {
                continue;
            }
            // The rest of the turn, a later run of it included.
            let after = || {
                seen[at..]
                    .iter()
                    .filter(move |x| x.game == game && x.turn == turn)
            };
            let turn_end = at
                + seen[at..]
                    .iter()
                    .rposition(|x| x.game == game && x.turn == turn)
                    .map_or(1, |last| last + 1);
            let window: Vec<Play> = after()
                .filter(|x| stood(x))
                .flat_map(|x| x.plays.iter().cloned())
                .collect();
            // Whole: every decision of the turn is known, those before this
            // one too, nothing was taken back inside the rest of it, nobody
            // gave up before its end, and the log did not stop in it.
            // The lost play may be this turn's anywhere from just before its
            // first decision to just after its last.
            let turn_first = seen[..at]
                .iter()
                .position(|x| x.game == game && x.turn == turn)
                .unwrap_or(at);
            let window_complete = after().all(stood)
                && before().all(|x| x.verified)
                && !collector.breaks.iter().any(|b| *b > at && *b <= turn_end)
                && !collector
                    .gaps
                    .iter()
                    .any(|g| *g >= turn_first && *g <= turn_end)
                && !(turn_end == seen.len() && end.is_null());
            // Not where the turn starts if a takeback came back into it: an
            // earlier run of the log then holds a point of this same turn.
            // (Decisions between two games carry the turn number the game
            // before ended on, and are at no point of any turn.)
            let came_back = seen[..from]
                .iter()
                .any(|x| x.game == game && x.turn == turn && !undone(x) && x.board.is_some());
            let turn_start = first && earlier.is_empty() && !came_back;
            let deciding = if decision.seat == "A" {
                PlayerId(0)
            } else {
                PlayerId(1)
            };
            summary.turn_starts += usize::from(turn_start);
            positions.push(Position {
                schema: POSITION_SCHEMA,
                projection: "full",
                source: source(s),
                game,
                turn: state.turn_number,
                active: seat(state.active_player),
                step: step_name(state.phase),
                decision: decision.clone(),
                turn_start,
                players: Sides {
                    a: side(state, PlayerId(0), 0),
                    b: side(state, PlayerId(1), 0),
                },
                legal: if decision.kind == "priority" {
                    legal(state, deciding)
                } else {
                    Vec::new()
                },
                earlier,
                window,
                window_complete,
                winner: winner(game),
            });
        }
        summary.plays += seen[from..to]
            .iter()
            .filter(|x| stood(x))
            .map(|x| x.plays.len())
            .sum::<usize>();
        from = to;
    }
    summary.positions = positions.len();

    let header = serde_json::json!({
        "t": "header",
        "schema": POSITION_SCHEMA,
        "projection": "full",
        "recordId": record_id,
        "build": start["build"],
        "engine": start["engine"],
        // The lists only: who sat where stays with the log.
        "seats": end["seats"].as_array().map(|seats| {
            seats
                .iter()
                .map(|s| serde_json::json!({ "deck": s["deck"] }))
                .collect::<Vec<Value>>()
        }),
        "games": end["games"],
    });
    Ok(PositionExport {
        header,
        positions,
        summary,
    })
}
