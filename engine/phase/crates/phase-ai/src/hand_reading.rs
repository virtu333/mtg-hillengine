//! Fork: hand reading — a belief over an opponent's hidden hand built from
//! public observations only.
//!
//! Upstream Phase searches with perfect information (`determinization_samples`
//! is 0 in every preset), so its AI reads the human's real hand and library.
//! With [`HandReading`] set on an `AiConfig`, the AI instead decides inside a
//! *sampled world*: the real state with every card the AI cannot know replaced
//! by a draw from the opponent's known decklist (`determinize`), weighted by
//! what the opponent's play so far says about their hand.
//!
//! What is read, and only this (all public, CR 400.2 / CR 402.1 / CR 401.3):
//! the active player's step, hand and library sizes, land drops, which lands
//! they control and whether those are tapped, and what is in public zones.
//! The log never stores an identity from a hidden zone.
//!
//! Evidence, per completed turn of an opponent seen through its end step:
//!
//! * **No land drop.** A player who skipped a land drop probably holds no land.
//! * **Unspent mana.** Mana left untapped at end of turn, with a sorcery-speed
//!   card in the deck it could have cast (cost and colours fit), is evidence the
//!   player does not hold that card. "Mono-Green played a Forest and passed"
//!   lowers the chance they hold a one-drop elf. Instants and flash cards give
//!   no evidence here: holding mana up for them is normal.
//! * **Tapped land drop.** Playing a land that enters tapped on a turn where an
//!   untapped land would have let a one-mana-more play happen is weaker
//!   evidence against those plays, and against instants they would have wanted
//!   mana open for.
//! * **Keep.** The opponent's kept opening hand probably had a playable land
//!   count; applied for the first few turns only.
//!
//! Each piece of evidence applies only to the hand cards that were already in
//! hand at that time: hand size now minus cards that have left the library
//! since (a conservative count, so evidence fades as the hand turns over). The
//! hand is exchangeable from the observer's view, so the evidence is applied to
//! the oldest slots of a sampled hand, which gives the right distribution over
//! hand contents.
//!
//! [`HandReading::strength`] scales every likelihood: 0 samples hands from the
//! decklist alone, 1 applies the full model. Likelihoods are never zero, since
//! players misplay and hold cards for reasons the model cannot see.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use rand::Rng;
use rand_chacha::ChaCha20Rng;

use engine::game::deck_loading::DeckEntry;
use engine::types::ability::{
    AbilityKind, CardPlayMode, ControllerRef, Effect, TargetFilter, TypeFilter,
};
use engine::types::card::CardFace;
use engine::types::card_type::CoreType;
use engine::types::game_state::GameState;
use engine::types::game_state::StackEntryKind;
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::mana::{ManaCost, ManaCostShard, ManaType};
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::statics::StaticMode;
use engine::types::zones::Zone;

use crate::ability_chain::collect_chain_effects;
use crate::mana_colors::land_produced_color_types;
use crate::policies::land_sequencing::{fast_land_threshold, object_enters_tapped_unconditionally};

/// How strongly the AI reads its opponents' hands. Set on `AiConfig` to turn
/// perfect-information play off. Named levels: [`HandReading::COUNTS`] (deck
/// and card counts only), [`HandReading::STANDARD`] (behaviour at a
/// square-root discount), [`HandReading::FULL`].
#[derive(Debug, Clone, PartialEq)]
pub struct HandReading {
    /// 0.0 (decklist only, no inference) to 1.0 (full model).
    pub strength: f32,
    /// What the AI knows about its opponents' decklists.
    pub decklists: DecklistKnowledge,
}

/// Open or closed decklists (tournament setting). Either way the AI never sees
/// an opponent's sideboarding choices.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum DecklistKnowledge {
    /// Open decklists: the opponent's registered main deck is known (game 1's
    /// list; cards seen later that are not in it are allowed for).
    #[default]
    Open,
    /// Closed decklists: the opponent is on one of these lists, weighted by
    /// each list's prior and by how well it explains the cards seen so far.
    Closed(Arc<Vec<CandidateList>>),
}

/// One possible opponent list under closed decklists (a gauntlet or meta deck).
#[derive(Debug, Clone, PartialEq)]
pub struct CandidateList {
    pub name: String,
    pub main: Vec<DeckEntry>,
    /// Prior weight (for example metagame share). Need not sum to one.
    pub weight: f64,
}

impl HandReading {
    pub const COUNTS: f32 = 0.0;
    pub const STANDARD: f32 = 0.5;
    pub const FULL: f32 = 1.0;

    pub fn new(strength: f32) -> Self {
        Self {
            strength: if strength.is_finite() {
                strength.clamp(0.0, 1.0)
            } else {
                0.0
            },
            decklists: DecklistKnowledge::Open,
        }
    }

    pub fn with_decklists(mut self, decklists: DecklistKnowledge) -> Self {
        self.decklists = decklists;
        self
    }
}

/// Fork: hand-reading options carried on an AI difficulty label, so every
/// transport that passes the label (the WASM bridge and its scoring workers)
/// carries them too. Format: `Medium+read=0.5+k=2+lists=closed`.
/// `read` is the strength (`counts`, `standard`, `full` or a number), `k` the
/// sampled worlds the search averages over, `lists` open or closed decklists.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LabelOptions {
    pub strength: Option<f32>,
    pub samples: u32,
    pub closed_lists: bool,
    /// Policies named by `off=A,B` (measurement only; unknown names are
    /// reported by [`LabelOptions::unknown_policies`]).
    pub policies_off: crate::policies::registry::PolicyMask,
    /// Measurement overrides of the preset (`crate::label_overrides`).
    pub overrides: crate::label_overrides::Overrides,
}

impl LabelOptions {
    /// Names in a label's `off=` list that no registered policy has.
    pub fn unknown_policies(label: &str) -> Vec<String> {
        let registry = crate::policies::registry::PolicyRegistry::shared();
        label
            .split('+')
            .skip(1)
            .filter_map(|part| part.split_once('='))
            .filter(|(key, _)| key.trim() == "off")
            .flat_map(|(_, value)| value.split(','))
            .filter(|name| !name.trim().is_empty() && registry.policy_named(name).is_none())
            .map(|name| name.trim().to_string())
            .collect()
    }

    pub fn parse(label: &str) -> Self {
        let mut options = Self::default();
        for part in label.split('+').skip(1) {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            match key.trim() {
                "read" => {
                    options.strength = match value.trim() {
                        "counts" => Some(HandReading::COUNTS),
                        "standard" => Some(HandReading::STANDARD),
                        "full" => Some(HandReading::FULL),
                        other => other.parse().ok(),
                    }
                }
                "k" => options.samples = value.trim().parse().unwrap_or(0),
                "lists" => options.closed_lists = value.trim() == "closed",
                "off" => {
                    let registry = crate::policies::registry::PolicyRegistry::shared();
                    for id in value.split(',').filter_map(|n| registry.policy_named(n)) {
                        options.policies_off = options.policies_off.with(id);
                    }
                }
                other => options.overrides.set(other, value.trim()),
            }
        }
        options
    }

    /// Apply to `config`; `closed` supplies the candidate lists when the label
    /// asks for closed decklists (none known: the AI falls back to open).
    pub fn apply(
        self,
        config: crate::config::AiConfig,
        closed: Option<Arc<Vec<CandidateList>>>,
    ) -> crate::config::AiConfig {
        let mut config = config;
        config.policies_off = self.policies_off;
        self.overrides.apply(&mut config);
        let Some(strength) = self.strength else {
            return config;
        };
        let mut config = config.with_hand_reading(strength, self.samples);
        if let (true, Some(lists), Some(reading)) =
            (self.closed_lists, closed, config.hand_reading.as_mut())
        {
            reading.decklists = DecklistKnowledge::Closed(lists);
        }
        config
    }
}

/// Smallest likelihood any one piece of evidence can assign to a card.
const LIKELIHOOD_FLOOR: f64 = 0.03;
/// Chance a player holding a land makes their land drop.
const LAND_DROP_RATE: f64 = 0.92;
/// Chance a player casts a castable sorcery-speed permanent rather than pass.
const PERMANENT_PLAY_RATE: f64 = 0.8;
/// The same for a sorcery, which often waits for a target or a better turn.
const SORCERY_PLAY_RATE: f64 = 0.4;
/// Discount for evidence read off a tapped land drop (two cards are involved:
/// the play and the untapped land that would have enabled it).
const TAPPED_LAND_DISCOUNT: f64 = 0.5;
/// Chance an instant the player wanted mana open for would have changed a
/// tapped land drop.
const TAPPED_LAND_INSTANT_RATE: f64 = 0.25;
/// Chance a player casts a sorcery-speed card that would have used more of the
/// turn's mana than what they cast instead (CR 601.2), relative to their play
/// rate: sequencing and holding cards make this weaker than unspent mana.
const CURVE_DISCOUNT: f64 = 0.6;
/// Chance a player with a fast land that would enter untapped now plays it
/// over another land (CR 614.12: it enters tapped later).
const FAST_LAND_RATE: f64 = 0.6;
/// Chance a player holding a castable counterspell uses it on an opposing
/// spell rather than letting it resolve (CR 701.6a).
const COUNTER_RATE: f64 = 0.7;
/// Chance a player casts a card they may cast from the top of their library
/// (CR 401.5) with the mana they left untapped, and with the turn's mana.
const TOP_CAST_RATE: f64 = 0.75;
const TOP_CAST_TOTAL_RATE: f64 = 0.4;
/// P(flash in a creature it could pay for | the player held it through
/// another player's whole turn with that mana open). CR 702.8a.
const FLASH_HELD_RATE: f64 = 0.4;
/// P(use instant-speed removal it could pay for on another player's turn,
/// while that player had a creature | held it). Low: removal is often saved.
const REMOVAL_HELD_RATE: f64 = 0.15;
/// Keep evidence is read only through this turn.
const KEEP_EVIDENCE_LAST_TURN: u32 = 5;
/// Candidate hands drawn per sample when the keep check reweights them.
const KEEP_RESAMPLE_CANDIDATES: usize = 8;

/// Colours as a bit set (W U B R G, and C for colourless mana).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Colors(u8);

impl Colors {
    const ALL: Colors = Colors(0b11_1111);

    fn bit(mana: ManaType) -> u8 {
        match mana {
            ManaType::White => 1,
            ManaType::Blue => 2,
            ManaType::Black => 4,
            ManaType::Red => 8,
            ManaType::Green => 16,
            ManaType::Colorless => 32,
        }
    }

    fn insert(&mut self, mana: ManaType) {
        self.0 |= Self::bit(mana);
    }
}

/// Mana sources as the table sees them: how many lands make each set of
/// colours (CR 106.1). A Plains and an Island are two sources, one of each
/// colour, not two sources of either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sources([u8; 64]);

impl Default for Sources {
    fn default() -> Self {
        Sources([0; 64])
    }
}

impl Sources {
    fn add(&mut self, colors: Colors) {
        let slot = &mut self.0[usize::from(colors.0 & 63)];
        *slot = slot.saturating_add(1);
    }

    fn with(mut self, colors: Colors) -> Sources {
        self.add(colors);
        self
    }

    fn total(&self) -> u32 {
        self.0.iter().map(|&n| u32::from(n)).sum()
    }
}

/// The latest public snapshot of one player's own turn.
#[derive(Debug, Clone)]
struct TurnSnapshot {
    phase: Phase,
    hand_size: usize,
    library_size: usize,
    lands_played: u8,
    untapped_lands: u32,
    untapped_colors: Sources,
    tapped_land_drop: bool,
    /// Every land the player controls, tapped or not, and their colours.
    total_lands: u32,
    all_colors: Sources,
    /// Mana value of the spells the player cast this turn (CR 202.3).
    spent: u32,
    /// Lands the player controlled before this turn's land drop, when the land
    /// played was not a fast land that would still enter untapped.
    land_choice: Option<u32>,
    /// What the player may cast from the top of their library (CR 401.5).
    top_cast: Option<TopCast>,
}

/// A permission to cast (or play) cards from the top of one's own library.
#[derive(Debug, Clone, PartialEq)]
struct TopCast {
    /// Card types it allows; empty means any spell.
    types: Vec<CoreType>,
    lands: bool,
}

/// A player's state when an opposing spell was put on the stack, kept until
/// the spell leaves it.
#[derive(Debug, Clone, Copy)]
struct PassSnapshot {
    turn: u32,
    hand_size: usize,
    library_size: usize,
    mana: u32,
    colors: Sources,
}

#[derive(Debug, Clone)]
struct StackWatch {
    spell: ObjectId,
    turn: u32,
    /// Each other player: their snapshot and how many spells they had cast.
    others: Vec<(PlayerId, PassSnapshot, usize)>,
}

/// One player's lands as the table sees them (CR 400.2).
#[derive(Debug, Clone, Copy, Default)]
struct LandSummary {
    untapped: u32,
    untapped_colors: Sources,
    total: u32,
    all_colors: Sources,
    tapped_land_drop: bool,
    entered_this_turn: u32,
    /// A land that entered this turn is a fast land that entered untapped.
    fast_land_drop: bool,
}

fn land_summary(state: &GameState, player: PlayerId) -> LandSummary {
    let turn = state.turn_number;
    let mut summary = LandSummary::default();
    for id in state.battlefield.iter() {
        let Some(obj) = state.objects.get(id) else {
            continue;
        };
        if obj.controller != player
            || obj.face_down
            || !obj.card_types.core_types.contains(&CoreType::Land)
        {
            continue;
        }
        let mut colors = Colors::default();
        for mana in land_produced_color_types(&obj.card_types.subtypes, &obj.abilities) {
            colors.insert(mana);
        }
        summary.total += 1;
        summary.all_colors.add(colors);
        let entered_now = obj.entered_battlefield_turn == Some(turn) && !obj.is_token;
        if entered_now {
            summary.entered_this_turn += 1;
            if fast_land_threshold(obj.replacement_definitions.as_slice()).is_some() && !obj.tapped
            {
                summary.fast_land_drop = true;
            }
        }
        if obj.tapped {
            // CR 305.1 + CR 614.12: this turn's land drop entered tapped.
            if entered_now && object_enters_tapped_unconditionally(obj) {
                summary.tapped_land_drop = true;
            }
            continue;
        }
        summary.untapped += 1;
        summary.untapped_colors.add(colors);
    }
    summary
}

/// CR 103.5 + CR 103.6: the pregame procedure (companion reveal, mulligans,
/// bottoming, beginning-of-game abilities) is still running, so hands are not
/// final yet. Mirrors the engine's own `mulligan::pregame_in_progress`.
fn pregame_in_progress(state: &GameState) -> bool {
    use engine::types::game_state::WaitingFor;
    state.resolving_begin_game_abilities
        || matches!(
            state.waiting_for,
            WaitingFor::CompanionReveal { .. }
                | WaitingFor::SecretAgendaChoice { .. }
                | WaitingFor::MulliganDecision { .. }
                | WaitingFor::OpeningHandBottomCards { .. }
        )
}

fn spells_cast_this_turn(state: &GameState, player: PlayerId) -> (usize, u32) {
    state
        .spells_cast_this_turn_by_player
        .get(&player)
        .map_or((0, 0), |casts| {
            (casts.len(), casts.iter().map(|c| c.mana_value).sum())
        })
}

/// What `player` may cast from the top of their own library, from the
/// permanents they control (CR 401.5 + CR 601.2a).
fn top_cast_permission(state: &GameState, player: PlayerId) -> Option<TopCast> {
    for id in state.battlefield.iter() {
        let Some(obj) = state.objects.get(id) else {
            continue;
        };
        if obj.controller != player {
            continue;
        }
        for def in engine::game::functioning_abilities::active_static_definitions(state, obj) {
            let StaticMode::TopOfLibraryCastPermission {
                library, play_mode, ..
            } = &def.mode
            else {
                continue;
            };
            if *library != ControllerRef::You {
                continue;
            }
            let types = match &def.affected {
                Some(TargetFilter::Typed(filter)) => filter
                    .type_filters
                    .iter()
                    .filter_map(|t| match t {
                        TypeFilter::Creature => Some(CoreType::Creature),
                        TypeFilter::Artifact => Some(CoreType::Artifact),
                        TypeFilter::Enchantment => Some(CoreType::Enchantment),
                        TypeFilter::Instant => Some(CoreType::Instant),
                        TypeFilter::Sorcery => Some(CoreType::Sorcery),
                        TypeFilter::Planeswalker => Some(CoreType::Planeswalker),
                        TypeFilter::Battle => Some(CoreType::Battle),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            return Some(TopCast {
                types,
                lands: *play_mode == CardPlayMode::Play,
            });
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
struct Opening {
    kept: usize,
    library_size: usize,
}

#[derive(Debug, Clone, Default)]
struct PlayerLog {
    turns: BTreeMap<u32, TurnSnapshot>,
    opening: Option<Opening>,
    /// Times the player let an opposing spell resolve without casting anything.
    passes: Vec<PassSnapshot>,
    /// The player's state at the end of each other player's turn.
    held: BTreeMap<u32, HeldSnapshot>,
}

/// A player at the end of another player's turn (CR 500.1: their last chance
/// to act in it).
#[derive(Debug, Clone, Copy)]
struct HeldSnapshot {
    pass: PassSnapshot,
    /// Spells the player cast during the turn.
    cast: usize,
    /// The turn's active player controlled a creature.
    threat: bool,
}

/// Public observations of every player's turns, kept on the `AiSession` and
/// updated at each decision of a hand-reading AI.
#[derive(Debug, Clone, Default)]
pub struct ObservationLog {
    game: Option<(u8, u64)>,
    /// A worker's reseeded generator seed and the game seed it stands for
    /// (see `alias_seed`).
    alias: Option<(u64, u64)>,
    players: HashMap<PlayerId, PlayerLog>,
    watching: Vec<StackWatch>,
}

impl ObservationLog {
    /// A parallel scoring worker reseeds its copy of the state before it
    /// scores (engine-wasm `scored_candidates_inner`). Without this the log
    /// would take each reseed for a new game and forget everything it saw.
    pub fn alias_seed(&mut self, worker_seed: u64, game_seed: u64) {
        self.alias = Some((worker_seed, game_seed));
    }

    /// Record what `state` shows publicly. Snapshots of the active player's
    /// current turn are replaced by later ones; a takeback (the turn number
    /// going back) or a new game drops what no longer happened.
    pub fn observe(&mut self, state: &GameState) {
        let seed = match self.alias {
            Some((worker, game)) if worker == state.rng_seed => game,
            _ => state.rng_seed,
        };
        let game = (state.game_number, seed);
        if self.game != Some(game) {
            self.game = Some(game);
            self.players.clear();
            self.watching.clear();
        }
        let turn = state.turn_number;
        for log in self.players.values_mut() {
            log.turns.retain(|&t, _| t <= turn);
            log.passes.retain(|p| p.turn <= turn);
            log.held.retain(|&t, _| t <= turn);
        }
        self.watching.retain(|w| w.turn <= turn);
        self.observe_stack(state);

        // CR 103.5: the kept hand size, read on turn 1 from public counts: every
        // card a player owns outside the library and hand came from the opening
        // hand or this turn's draw.
        if turn == 1 && !pregame_in_progress(state) {
            for player in &state.players {
                let log = self.players.entry(player.id).or_default();
                if log.opening.is_none() {
                    let left_hand = public_cards_owned(state, player.id);
                    let kept = (player.hand.len() + left_hand)
                        .saturating_sub(player.cards_drawn_this_turn as usize);
                    // Nothing dealt yet (the starting player is still being
                    // chosen): wait for the hands.
                    if kept == 0 {
                        continue;
                    }
                    log.opening = Some(Opening {
                        kept,
                        library_size: state.library_of(player.id).len()
                            + player.cards_drawn_this_turn as usize,
                    });
                }
            }
        }

        let active = state.active_player;
        let Some(player) = state.players.iter().find(|p| p.id == active) else {
            return;
        };
        let lands = land_summary(state, active);
        let (_, spent) = spells_cast_this_turn(state, active);
        let land_choice = (player.lands_played_this_turn > 0 && !lands.fast_land_drop)
            .then(|| lands.total.saturating_sub(lands.entered_this_turn));
        let snapshot = TurnSnapshot {
            phase: state.phase,
            hand_size: player.hand.len(),
            library_size: state.library_of(active).len(),
            lands_played: player.lands_played_this_turn,
            untapped_lands: lands.untapped,
            untapped_colors: lands.untapped_colors,
            tapped_land_drop: lands.tapped_land_drop,
            total_lands: lands.total,
            all_colors: lands.all_colors,
            spent,
            land_choice,
            top_cast: top_cast_permission(state, active),
        };
        self.players
            .entry(active)
            .or_default()
            .turns
            .insert(turn, snapshot);

        if matches!(state.phase, Phase::End | Phase::Cleanup) {
            let threat = state.battlefield.iter().any(|id| {
                state.objects.get(id).is_some_and(|obj| {
                    obj.controller == active
                        && obj.card_types.core_types.contains(&CoreType::Creature)
                })
            });
            for other in state.players.iter().filter(|p| p.id != active) {
                let lands = land_summary(state, other.id);
                let held = HeldSnapshot {
                    pass: PassSnapshot {
                        turn,
                        hand_size: other.hand.len(),
                        library_size: state.library_of(other.id).len(),
                        mana: lands.untapped,
                        colors: lands.untapped_colors,
                    },
                    cast: spells_cast_this_turn(state, other.id).0,
                    threat,
                };
                self.players
                    .entry(other.id)
                    .or_default()
                    .held
                    .insert(turn, held);
            }
        }
    }

    /// CR 117.3d + CR 608.1: an opposing spell that left the stack while a
    /// player cast nothing was let resolve (or was answered by someone else).
    /// Spells on the stack are watched with each other player's untapped mana.
    fn observe_stack(&mut self, state: &GameState) {
        let on_stack = |id: ObjectId| state.stack.iter().any(|e| e.id == id);
        let turn = state.turn_number;
        let (done, still): (Vec<StackWatch>, Vec<StackWatch>) = std::mem::take(&mut self.watching)
            .into_iter()
            .partition(|w| !on_stack(w.spell));
        self.watching = still;
        for watch in done {
            if watch.turn != turn {
                continue;
            }
            for (player, snapshot, casts) in watch.others {
                if spells_cast_this_turn(state, player).0 == casts && snapshot.mana > 0 {
                    self.players
                        .entry(player)
                        .or_default()
                        .passes
                        .push(snapshot);
                }
            }
        }
        for entry in state.stack.iter() {
            if !matches!(entry.kind, StackEntryKind::Spell { .. })
                || self.watching.iter().any(|w| w.spell == entry.id)
            {
                continue;
            }
            let others = state
                .players
                .iter()
                .filter(|p| p.id != entry.controller)
                .map(|p| {
                    let lands = land_summary(state, p.id);
                    let snapshot = PassSnapshot {
                        turn,
                        hand_size: p.hand.len(),
                        library_size: state.library_of(p.id).len(),
                        mana: lands.untapped,
                        colors: lands.untapped_colors,
                    };
                    (p.id, snapshot, spells_cast_this_turn(state, p.id).0)
                })
                .collect();
            self.watching.push(StackWatch {
                spell: entry.id,
                turn,
                others,
            });
        }
    }

    /// The evidence this log holds about `player`'s current hand, as seen from
    /// `state` (which must be the state the log was last updated with).
    pub fn evidence_for(&self, state: &GameState, player: PlayerId) -> PlayerEvidence {
        let mut evidence = PlayerEvidence::default();
        let Some(log) = self.players.get(&player) else {
            return evidence;
        };
        let Some(seat) = state.players.iter().find(|p| p.id == player) else {
            return evidence;
        };
        let hand_now = seat.hand.len();
        let library_now = state.library_of(player).len();
        // Cards in hand now that were already in hand when the library held
        // `library_then`: a lower bound, since every card that left the library
        // since may have gone to the hand.
        let old_slots = |hand_then: usize, library_then: usize| {
            hand_now
                .saturating_sub(library_then.saturating_sub(library_now))
                .min(hand_then)
        };

        for (&turn, snap) in &log.turns {
            // Only completed turns seen through the end step: a snapshot taken
            // earlier cannot tell a non-play from a play still to come.
            if turn >= state.turn_number || !matches!(snap.phase, Phase::End | Phase::Cleanup) {
                continue;
            }
            let slots = old_slots(snap.hand_size, snap.library_size);
            if slots == 0 {
                continue;
            }
            if snap.lands_played == 0 {
                evidence.items.push(Evidence {
                    turn,
                    old_slots: slots,
                    kind: EvidenceKind::NoLandDrop,
                });
            }
            evidence.items.push(Evidence {
                turn,
                old_slots: slots,
                kind: EvidenceKind::UnspentMana {
                    mana: snap.untapped_lands,
                    colors: snap.untapped_colors,
                },
            });
            if snap.tapped_land_drop {
                evidence.items.push(Evidence {
                    turn,
                    old_slots: slots,
                    kind: EvidenceKind::TappedLandDrop {
                        mana: snap.untapped_lands + 1,
                        colors: snap.untapped_colors,
                    },
                });
            }
            if snap.spent > 0 && snap.total_lands > snap.untapped_lands {
                evidence.items.push(Evidence {
                    turn,
                    old_slots: slots,
                    kind: EvidenceKind::Curve {
                        total: snap.total_lands,
                        colors: snap.all_colors,
                        left: snap.untapped_lands,
                        left_colors: snap.untapped_colors,
                        spent: snap.spent,
                    },
                });
            }
            if let Some(lands_before) = snap.land_choice {
                evidence.items.push(Evidence {
                    turn,
                    old_slots: slots,
                    kind: EvidenceKind::LandChoice { lands_before },
                });
            }
        }

        // CR 401.5: the top card is unchanged while the library is.
        if let Some((&turn, snap)) = log.turns.iter().next_back() {
            if let Some(top) = &snap.top_cast {
                let turn_over = turn < state.turn_number
                    || (turn == state.turn_number
                        && matches!(snap.phase, Phase::End | Phase::Cleanup));
                if turn_over && snap.library_size == library_now && library_now > 0 {
                    evidence.top.push(TopEvidence {
                        turn,
                        mana: snap.untapped_lands,
                        colors: snap.untapped_colors,
                        total: snap.total_lands,
                        all_colors: snap.all_colors,
                        types: top.types.clone(),
                        lands: top.lands && snap.lands_played == 0,
                    });
                }
            }
        }

        for pass in &log.passes {
            let slots = old_slots(pass.hand_size, pass.library_size);
            if slots > 0 {
                evidence.items.push(Evidence {
                    turn: pass.turn,
                    old_slots: slots,
                    kind: EvidenceKind::PassedOnSpell {
                        mana: pass.mana,
                        colors: pass.colors,
                    },
                });
            }
        }

        // Held everything through another player's finished turn.
        for (&turn, held) in &log.held {
            if turn >= state.turn_number || held.cast > 0 || held.pass.mana == 0 {
                continue;
            }
            let slots = old_slots(held.pass.hand_size, held.pass.library_size);
            if slots > 0 {
                evidence.items.push(Evidence {
                    turn,
                    old_slots: slots,
                    kind: EvidenceKind::HeldThroughTurn {
                        mana: held.pass.mana,
                        colors: held.pass.colors,
                        threat: held.threat,
                    },
                });
            }
        }

        if state.turn_number <= KEEP_EVIDENCE_LAST_TURN {
            if let Some(opening) = log.opening {
                let slots = old_slots(opening.kept, opening.library_size);
                if slots > 0 && opening.kept > 0 {
                    evidence.keep = Some(KeepEvidence {
                        old_slots: slots,
                        kept: opening.kept,
                        lands_played: lands_owned_in_play(state, player),
                    });
                }
            }
        }
        evidence
    }
}

/// Non-token cards `player` owns on the battlefield, in graveyards, in exile
/// or on the stack (CR 400.2: all public zones).
fn public_cards_owned(state: &GameState, player: PlayerId) -> usize {
    state
        .objects
        .values()
        .filter(|obj| {
            obj.owner == player
                && !obj.is_token
                && matches!(
                    obj.zone,
                    Zone::Battlefield | Zone::Graveyard | Zone::Exile | Zone::Stack
                )
        })
        .count()
}

fn lands_owned_in_play(state: &GameState, player: PlayerId) -> usize {
    state
        .battlefield
        .iter()
        .filter_map(|id| state.objects.get(id))
        .filter(|obj| {
            obj.owner == player
                && !obj.is_token
                && !obj.face_down
                && obj.card_types.core_types.contains(&CoreType::Land)
        })
        .count()
}

#[derive(Debug, Clone)]
enum EvidenceKind {
    NoLandDrop,
    UnspentMana {
        mana: u32,
        colors: Sources,
    },
    TappedLandDrop {
        mana: u32,
        colors: Sources,
    },
    /// Cast `spent` mana value of spells with `total` lands, leaving `left`.
    Curve {
        total: u32,
        colors: Sources,
        left: u32,
        left_colors: Sources,
        spent: u32,
    },
    /// Played a land other than a fast land while holding `lands_before` lands.
    LandChoice {
        lands_before: u32,
    },
    /// Let an opposing spell resolve with `mana` untapped.
    PassedOnSpell {
        mana: u32,
        colors: Sources,
    },
    /// Cast nothing during another player's turn, with `mana` open at its end.
    HeldThroughTurn {
        mana: u32,
        colors: Sources,
        threat: bool,
    },
}

/// A turn on which the player could have cast the top card of their library
/// and did not.
#[derive(Debug, Clone)]
struct TopEvidence {
    turn: u32,
    mana: u32,
    colors: Sources,
    total: u32,
    all_colors: Sources,
    types: Vec<CoreType>,
    lands: bool,
}

#[derive(Debug, Clone)]
struct Evidence {
    /// The turn it was seen on.
    turn: u32,
    /// How many of the oldest hand slots were in hand when this was seen.
    old_slots: usize,
    kind: EvidenceKind,
}

#[derive(Debug, Clone, Copy)]
struct KeepEvidence {
    old_slots: usize,
    kept: usize,
    lands_played: usize,
}

/// Everything read about one opponent's hand, ready for sampling.
#[derive(Debug, Clone, Default)]
pub struct PlayerEvidence {
    items: Vec<Evidence>,
    keep: Option<KeepEvidence>,
    /// About the top card of the library, not the hand.
    top: Vec<TopEvidence>,
}

impl PlayerEvidence {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.keep.is_none()
    }

    pub fn len(&self) -> usize {
        self.items.len() + usize::from(self.keep.is_some())
    }

    /// The evidence in a form to show a player, oldest first.
    pub fn notes(&self) -> Vec<EvidenceNote> {
        let mut notes: Vec<EvidenceNote> = Vec::new();
        if let Some(keep) = self.keep {
            notes.push(EvidenceNote::Kept {
                cards: keep.kept,
                lands_in_play: keep.lands_played,
            });
        }
        for item in &self.items {
            let note = match item.kind {
                EvidenceKind::NoLandDrop => EvidenceNote::NoLandDrop { turn: item.turn },
                EvidenceKind::UnspentMana { mana: 0, .. } => continue,
                EvidenceKind::UnspentMana { mana, .. } => EvidenceNote::UnspentMana {
                    turn: item.turn,
                    mana,
                },
                EvidenceKind::TappedLandDrop { .. } => {
                    EvidenceNote::TappedLandDrop { turn: item.turn }
                }
                EvidenceKind::Curve { spent, total, .. } => EvidenceNote::Curve {
                    turn: item.turn,
                    spent,
                    mana: total,
                },
                EvidenceKind::LandChoice { .. } => EvidenceNote::LandChoice { turn: item.turn },
                EvidenceKind::PassedOnSpell { mana, .. } => EvidenceNote::PassedOnSpell {
                    turn: item.turn,
                    mana,
                },
                EvidenceKind::HeldThroughTurn { mana, .. } => EvidenceNote::HeldThroughTurn {
                    turn: item.turn,
                    mana,
                },
            };
            notes.push(note);
        }
        for top in &self.top {
            notes.push(EvidenceNote::TopUnplayed { turn: top.turn });
        }
        notes.sort_by_key(EvidenceNote::turn);
        notes
    }

    /// The evidence as it applies to the unknown slots once `known` of the
    /// oldest hand cards are known exactly.
    fn minus_known(&self, known: usize) -> PlayerEvidence {
        let items = self
            .items
            .iter()
            .filter(|item| item.old_slots > known)
            .map(|item| Evidence {
                turn: item.turn,
                old_slots: item.old_slots - known,
                kind: item.kind.clone(),
            })
            .collect();
        let keep = self
            .keep
            .filter(|keep| keep.old_slots > known)
            .map(|keep| KeepEvidence {
                old_slots: keep.old_slots - known,
                ..keep
            });
        PlayerEvidence {
            items,
            keep,
            top: self.top.clone(),
        }
    }
}

/// The belief the AI decides under: evidence per opponent and the strength it
/// is read at.
#[derive(Debug, Clone, Default)]
pub struct Belief {
    pub strength: f64,
    players: HashMap<PlayerId, PlayerEvidence>,
    /// Closed decklists: posterior over candidate lists per opponent.
    decks: HashMap<PlayerId, Vec<(Arc<CandidateList>, f64)>>,
}

/// Chance a card seen in play is a flex or sideboard card the candidate list
/// does not contain, per copy beyond the list's count.
const OFF_LIST_COPY_RATE: f64 = 0.02;

/// ln C(n, k).
fn ln_choose(n: u32, k: u32) -> f64 {
    (0..k)
        .map(|i| f64::from(n - i).ln() - f64::from(i + 1).ln())
        .sum()
}

/// Posterior over `candidates` given the card names seen from the opponent's
/// deck: prior × multivariate hypergeometric chance of the seen cards, with a
/// small rate for copies a list does not contain.
fn deck_posterior(candidates: &[CandidateList], seen: &[String]) -> Vec<(Arc<CandidateList>, f64)> {
    let mut seen_counts: HashMap<&str, u32> = HashMap::new();
    for name in seen {
        *seen_counts.entry(name.as_str()).or_default() += 1;
    }
    let total_seen: u32 = seen_counts.values().sum();
    let logs: Vec<f64> = candidates
        .iter()
        .map(|list| {
            let size: u32 = list.main.iter().map(|e| e.count).sum();
            let mut ln = list.weight.max(1e-9).ln();
            for (name, &k) in &seen_counts {
                let n: u32 = list
                    .main
                    .iter()
                    .filter(|e| e.card.name == *name)
                    .map(|e| e.count)
                    .sum();
                let fits = k.min(n);
                ln += ln_choose(n, fits);
                ln += f64::from(k - fits) * OFF_LIST_COPY_RATE.ln();
            }
            ln - ln_choose(size.max(total_seen), total_seen)
        })
        .collect();
    let max = logs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let weights: Vec<f64> = logs.iter().map(|l| (l - max).exp()).collect();
    let sum: f64 = weights.iter().sum();
    candidates
        .iter()
        .zip(weights)
        .map(|(list, w)| {
            (
                Arc::new(list.clone()),
                if sum > 0.0 { w / sum } else { 0.0 },
            )
        })
        .collect()
}

impl Belief {
    /// Build the belief for `observer` from the session's log.
    pub fn build(
        log: &ObservationLog,
        state: &GameState,
        observer: PlayerId,
        reading: &HandReading,
    ) -> Self {
        let opponents: Vec<PlayerId> = state
            .players
            .iter()
            .map(|p| p.id)
            .filter(|&p| p != observer)
            .collect();
        let players = opponents
            .iter()
            .map(|&p| (p, log.evidence_for(state, p)))
            .collect();
        let decks = match &reading.decklists {
            DecklistKnowledge::Open => HashMap::new(),
            DecklistKnowledge::Closed(candidates) if candidates.is_empty() => HashMap::new(),
            DecklistKnowledge::Closed(candidates) => {
                let known = crate::determinize::known_ids_for(state, observer);
                opponents
                    .iter()
                    .map(|&p| {
                        let seen = crate::deck_knowledge::public_card_names(state, p, &known);
                        (p, deck_posterior(candidates, &seen))
                    })
                    .collect()
            }
        };
        Self {
            strength: f64::from(reading.strength),
            players,
            decks,
        }
    }

    /// The posterior over candidate lists for `player` under closed
    /// decklists, most likely first; empty under open decklists.
    pub fn deck_posterior(&self, player: PlayerId) -> Vec<(&str, f64)> {
        let mut out: Vec<(&str, f64)> = self
            .decks
            .get(&player)
            .map(|d| d.iter().map(|(l, w)| (l.name.as_str(), *w)).collect())
            .unwrap_or_default();
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }

    /// The decklist to build `player`'s unknown cards from in one sampled
    /// world: a draw from the closed-list posterior, or `None` to use the
    /// registered list (open decklists).
    pub fn sample_decklist(
        &self,
        player: PlayerId,
        rng: &mut ChaCha20Rng,
    ) -> Option<Arc<CandidateList>> {
        let decks = self.decks.get(&player).filter(|d| !d.is_empty())?;
        let mut target = rng.random::<f64>();
        for (list, weight) in decks {
            if target < *weight {
                return Some(Arc::clone(list));
            }
            target -= weight;
        }
        decks.last().map(|(list, _)| Arc::clone(list))
    }

    /// Choose the card for `player`'s unknown top library card out of `pool`,
    /// removing it, when there is evidence about it (CR 401.5: they could have
    /// cast it and didn't). `None` leaves the top to the uniform shuffle.
    pub fn sample_top(
        &self,
        player: PlayerId,
        pool: &mut Vec<CardFace>,
        rng: &mut ChaCha20Rng,
    ) -> Option<CardFace> {
        let top = &self.players.get(&player)?.top;
        if top.is_empty() || self.strength <= 0.0 || pool.is_empty() {
            return None;
        }
        let weights: Vec<f64> = pool
            .iter()
            .map(|face| {
                top.iter()
                    .map(|t| top_likelihood(face, t, self.strength))
                    .product()
            })
            .collect();
        let total: f64 = weights.iter().sum();
        let mut target = rng.random::<f64>() * total;
        let mut pick = weights.len() - 1;
        for (i, w) in weights.iter().enumerate() {
            if target < *w {
                pick = i;
                break;
            }
            target -= w;
        }
        Some(pool.remove(pick))
    }

    pub fn evidence(&self, player: PlayerId) -> Option<&PlayerEvidence> {
        self.players.get(&player)
    }

    /// Choose `hand_slots` cards out of `pool` for an opponent's unknown hand
    /// slots (oldest slot first), removing them from `pool`. Without evidence
    /// (or at strength 0) this is a uniform draw, as plain determinization.
    /// `known_in_hand` counts the opponent's hand cards the AI already knows
    /// (revealed by Thoughtseize, Duress and the like; CR 701.20a). Those are
    /// kept exactly and are the oldest cards in hand, so each piece of evidence
    /// covers that many fewer unknown slots: a read made before a reveal never
    /// lands on a card drawn after it.
    pub fn sample_hand(
        &self,
        player: PlayerId,
        pool: &mut Vec<CardFace>,
        hand_slots: usize,
        known_in_hand: usize,
        rng: &mut ChaCha20Rng,
    ) -> Vec<CardFace> {
        let hand_slots = hand_slots.min(pool.len());
        let evidence = self
            .players
            .get(&player)
            .map(|e| e.minus_known(known_in_hand));
        let Some(evidence) = evidence.filter(|e| !e.is_empty() && self.strength > 0.0) else {
            return draw_uniform(pool, hand_slots, rng);
        };
        // Per-card likelihood under each piece of evidence, computed once.
        let likelihoods: Vec<Vec<f64>> = evidence
            .items
            .iter()
            .map(|item| {
                pool.iter()
                    .map(|face| likelihood(face, &item.kind, self.strength))
                    .collect()
            })
            .collect();

        let Some(keep) = evidence.keep else {
            return draw_weighted(pool, hand_slots, &evidence.items, &likelihoods, rng);
        };
        // Sampling-importance-resampling for the keep check, which depends on
        // the hand's land count as a whole rather than on single cards.
        let mut best: Option<(Vec<usize>, f64)> = None;
        let mut total = 0.0;
        for _ in 0..KEEP_RESAMPLE_CANDIDATES {
            let picks = pick_weighted(pool.len(), hand_slots, &evidence.items, &likelihoods, rng);
            let lands = picks
                .iter()
                .take(keep.old_slots)
                .filter(|&&i| is_land(&pool[i]))
                .count();
            let weight = keep_weight(lands + keep.lands_played, keep.kept, self.strength);
            total += weight;
            if best.is_none() || rng.random::<f64>() * total < weight {
                best = Some((picks, weight));
            }
        }
        let picks = best.map(|(picks, _)| picks).unwrap_or_default();
        take_picks(pool, picks)
    }
}

fn draw_uniform(pool: &mut Vec<CardFace>, n: usize, rng: &mut ChaCha20Rng) -> Vec<CardFace> {
    let mut picks = Vec::with_capacity(n);
    let mut remaining: Vec<usize> = (0..pool.len()).collect();
    for _ in 0..n {
        let at = rng.random_range(0..remaining.len());
        picks.push(remaining.swap_remove(at));
    }
    take_picks(pool, picks)
}

fn draw_weighted(
    pool: &mut Vec<CardFace>,
    n: usize,
    items: &[Evidence],
    likelihoods: &[Vec<f64>],
    rng: &mut ChaCha20Rng,
) -> Vec<CardFace> {
    let picks = pick_weighted(pool.len(), n, items, likelihoods, rng);
    take_picks(pool, picks)
}

/// Sequential weighted draw without replacement: slot `j` weighs each card by
/// the evidence seen while slot `j` was in hand.
fn pick_weighted(
    pool_len: usize,
    n: usize,
    items: &[Evidence],
    likelihoods: &[Vec<f64>],
    rng: &mut ChaCha20Rng,
) -> Vec<usize> {
    let mut taken = vec![false; pool_len];
    let mut picks = Vec::with_capacity(n);
    let mut weights = vec![0.0; pool_len];
    for slot in 0..n {
        let mut total = 0.0;
        for (i, weight) in weights.iter_mut().enumerate() {
            *weight = if taken[i] {
                0.0
            } else {
                items
                    .iter()
                    .zip(likelihoods)
                    .filter(|(item, _)| slot < item.old_slots)
                    .map(|(_, lik)| lik[i])
                    .product()
            };
            total += *weight;
        }
        if total <= 0.0 {
            break;
        }
        let mut target = rng.random::<f64>() * total;
        let mut chosen = None;
        for (i, &weight) in weights.iter().enumerate() {
            if weight <= 0.0 {
                continue;
            }
            chosen = Some(i);
            if target < weight {
                break;
            }
            target -= weight;
        }
        let Some(chosen) = chosen else { break };
        taken[chosen] = true;
        picks.push(chosen);
    }
    picks
}

/// Remove `picks` from `pool`, returning those faces in pick order.
fn take_picks(pool: &mut Vec<CardFace>, picks: Vec<usize>) -> Vec<CardFace> {
    let mut slots: Vec<Option<CardFace>> = std::mem::take(pool).into_iter().map(Some).collect();
    let hand = picks.iter().filter_map(|&i| slots[i].take()).collect();
    *pool = slots.into_iter().flatten().collect();
    hand
}

fn is_land(face: &CardFace) -> bool {
    face.card_type.core_types.contains(&CoreType::Land)
}

/// CR 307.1 + CR 702.8a: cast only at sorcery speed (main phase, empty stack).
fn is_sorcery_speed(face: &CardFace) -> bool {
    !face.card_type.core_types.contains(&CoreType::Instant)
        && !face.keywords.iter().any(|k| matches!(k, Keyword::Flash))
}

fn is_permanent_spell(face: &CardFace) -> bool {
    face.card_type.core_types.iter().any(|t| {
        matches!(
            t,
            CoreType::Creature
                | CoreType::Artifact
                | CoreType::Enchantment
                | CoreType::Planeswalker
                | CoreType::Battle
        )
    })
}

/// Whether `cost` could be paid from `mana` sources, of which `sources` are
/// the ones whose colours are known (the rest make only colourless mana), CR
/// 202.1 + CR 107.4. Each coloured symbol needs its own source of that colour;
/// hybrid symbols need either colour, two-generic hybrids a source of the
/// colour or two of any, Phyrexian symbols can be paid with life, and X
/// counts as zero.
fn castable_with(cost: &ManaCost, mana: u32, sources: Sources) -> bool {
    let ManaCost::Cost { shards, generic } = cost else {
        // No printed cost (or a cost defined elsewhere): not a normal cast.
        return false;
    };
    use ManaCostShard as S;
    const W: u8 = 1;
    const U: u8 = 2;
    const B: u8 = 4;
    const R: u8 = 8;
    const G: u8 = 16;
    const C: u8 = 32;
    // (colours that pay it, generic mana that can pay it instead)
    let mut needs: Vec<(u8, u32)> = Vec::new();
    let mut generic_needed = *generic;
    for shard in shards {
        let need = match shard {
            S::White => (W, 0),
            S::Blue => (U, 0),
            S::Black => (B, 0),
            S::Red => (R, 0),
            S::Green => (G, 0),
            S::Colorless => (C, 0),
            S::WhiteBlue => (W | U, 0),
            S::WhiteBlack => (W | B, 0),
            S::BlueBlack => (U | B, 0),
            S::BlueRed => (U | R, 0),
            S::BlackRed => (B | R, 0),
            S::BlackGreen => (B | G, 0),
            S::RedWhite => (R | W, 0),
            S::RedGreen => (R | G, 0),
            S::GreenWhite => (G | W, 0),
            S::GreenBlue => (G | U, 0),
            S::ColorlessWhite => (C | W, 0),
            S::ColorlessBlue => (C | U, 0),
            S::ColorlessBlack => (C | B, 0),
            S::ColorlessRed => (C | R, 0),
            S::ColorlessGreen => (C | G, 0),
            S::TwoWhite => (W, 2),
            S::TwoBlue => (U, 2),
            S::TwoBlack => (B, 2),
            S::TwoRed => (R, 2),
            S::TwoGreen => (G, 2),
            S::X => continue,
            // Phyrexian symbols: life.
            S::PhyrexianWhite
            | S::PhyrexianBlue
            | S::PhyrexianBlack
            | S::PhyrexianRed
            | S::PhyrexianGreen
            | S::PhyrexianWhiteBlue
            | S::PhyrexianWhiteBlack
            | S::PhyrexianBlueBlack
            | S::PhyrexianBlueRed
            | S::PhyrexianBlackRed
            | S::PhyrexianBlackGreen
            | S::PhyrexianRedWhite
            | S::PhyrexianRedGreen
            | S::PhyrexianGreenWhite
            | S::PhyrexianGreenBlue => continue,
            // Snow and "two or more colours" sources are not modelled: any
            // source.
            S::Snow | S::TwoOrMoreColorSource => {
                generic_needed += 1;
                continue;
            }
        };
        needs.push(need);
    }
    let mut counts = sources.0;
    let unknown = mana.saturating_sub(sources.total());
    // Lands beyond the known ones make colourless mana only.
    counts[usize::from(C)] =
        counts[usize::from(C)].saturating_add(u8::try_from(unknown).unwrap_or(u8::MAX));
    let pool = mana.max(sources.total());
    // Coloured symbols with a generic alternative go last, so the search tries
    // coloured payment for the strict ones first.
    needs.sort_by_key(|&(_, alt)| alt);
    pay_symbols(&needs, &mut counts, generic_needed, pool)
}

/// Whether the coloured symbols `needs` can each take a distinct source
/// from `counts`, leaving enough sources for `generic` more mana.
fn pay_symbols(needs: &[(u8, u32)], counts: &mut [u8; 64], generic: u32, pool: u32) -> bool {
    let Some((&(colors, alt), rest)) = needs.split_first() else {
        return generic <= pool;
    };
    for mask in 0..64usize {
        if counts[mask] == 0 || (mask as u8) & colors == 0 {
            continue;
        }
        counts[mask] -= 1;
        let ok = pay_symbols(rest, counts, generic, pool.saturating_sub(1));
        counts[mask] += 1;
        if ok {
            return true;
        }
    }
    // Two generic instead of the coloured mana (CR 107.4e).
    alt > 0 && pay_symbols(rest, counts, generic + alt, pool)
}

fn has_x(cost: &ManaCost) -> bool {
    matches!(cost, ManaCost::Cost { shards, .. } if shards.contains(&ManaCostShard::X))
}

/// P(observation | the player held `face` then), scaled by `strength`.
fn likelihood(face: &CardFace, kind: &EvidenceKind, strength: f64) -> f64 {
    let rate = match kind {
        EvidenceKind::NoLandDrop => {
            if is_land(face) {
                LAND_DROP_RATE
            } else {
                0.0
            }
        }
        EvidenceKind::UnspentMana { mana, colors } => {
            if is_land(face)
                || !is_sorcery_speed(face)
                || !castable_with(&face.mana_cost, *mana, *colors)
            {
                0.0
            } else {
                spell_play_rate(face)
            }
        }
        EvidenceKind::TappedLandDrop { mana, colors } => {
            // Only plays the extra (untapped) land would have enabled; the
            // unspent-mana evidence already covers cheaper ones. The missing
            // land could have made any colour the deck plays.
            let widened = colors.with(Colors::ALL);
            if is_land(face) || !castable_with(&face.mana_cost, *mana, widened) {
                0.0
            } else if !is_sorcery_speed(face) {
                TAPPED_LAND_INSTANT_RATE
            } else if face.mana_cost.mana_value() == *mana {
                spell_play_rate(face) * TAPPED_LAND_DISCOUNT
            } else {
                0.0
            }
        }
        EvidenceKind::Curve {
            total,
            colors,
            left,
            left_colors,
            spent,
        } => {
            // Only plays bigger than what was cast that the leftover mana could
            // not pay for (unspent mana covers those): "a two-drop instead of
            // the three-drop".
            if is_land(face)
                || !is_sorcery_speed(face)
                || face.mana_cost.mana_value() <= *spent
                || castable_with(&face.mana_cost, *left, *left_colors)
                || !castable_with(&face.mana_cost, *total, *colors)
            {
                0.0
            } else {
                spell_play_rate(face) * CURVE_DISCOUNT
            }
        }
        EvidenceKind::LandChoice { lands_before } => {
            if is_land(face)
                && fast_land_threshold(&face.replacements).is_some_and(|n| *lands_before <= n)
            {
                FAST_LAND_RATE
            } else {
                0.0
            }
        }
        EvidenceKind::PassedOnSpell { mana, colors } => {
            if is_counterspell(face) && castable_with(&face.mana_cost, *mana, *colors) {
                COUNTER_RATE
            } else {
                0.0
            }
        }
        EvidenceKind::HeldThroughTurn {
            mana,
            colors,
            threat,
        } => {
            if is_sorcery_speed(face) || !castable_with(&face.mana_cost, *mana, *colors) {
                0.0
            } else if face.card_type.core_types.contains(&CoreType::Creature) {
                FLASH_HELD_RATE
            } else if *threat && is_instant_removal(face) {
                REMOVAL_HELD_RATE
            } else {
                0.0
            }
        }
    };
    // Behavioural evidence is tempered by raising it to `strength` (β): 0
    // ignores it, 0.5 is a square-root discount, 1 applies it in full.
    (1.0 - rate).max(LIKELIHOOD_FLOOR).powf(strength)
}

/// P(the top card was not cast | it was `face`), scaled by `strength`.
fn top_likelihood(face: &CardFace, top: &TopEvidence, strength: f64) -> f64 {
    let rate = if is_land(face) {
        if top.lands {
            LAND_DROP_RATE
        } else {
            0.0
        }
    } else if !top.types.is_empty()
        && !face
            .card_type
            .core_types
            .iter()
            .any(|t| top.types.contains(t))
    {
        0.0
    } else if castable_with(&face.mana_cost, top.mana, top.colors) {
        TOP_CAST_RATE
    } else if is_sorcery_speed(face) && castable_with(&face.mana_cost, top.total, top.all_colors) {
        TOP_CAST_TOTAL_RATE
    } else {
        0.0
    };
    (1.0 - rate).max(LIKELIHOOD_FLOOR).powf(strength)
}

/// CR 701.6a: an instant-speed card whose spell ability counters a spell.
fn is_counterspell(face: &CardFace) -> bool {
    !is_sorcery_speed(face)
        && face
            .abilities
            .iter()
            .filter(|a| a.kind == AbilityKind::Spell)
            .any(|a| {
                collect_chain_effects(a)
                    .iter()
                    .any(|e| matches!(e, Effect::Counter { .. }))
            })
}

/// An instant-speed spell that destroys, damages, exiles or bounces.
fn is_instant_removal(face: &CardFace) -> bool {
    !is_sorcery_speed(face)
        && face
            .abilities
            .iter()
            .filter(|a| a.kind == AbilityKind::Spell)
            .any(|a| {
                collect_chain_effects(a).iter().any(|e| {
                    matches!(
                        e,
                        Effect::Destroy { .. }
                            | Effect::DealDamage { .. }
                            | Effect::Bounce { .. }
                            | Effect::ChangeZone {
                                destination: Zone::Exile,
                                ..
                            }
                    )
                })
            })
}

fn spell_play_rate(face: &CardFace) -> f64 {
    let base = if is_permanent_spell(face) {
        PERMANENT_PLAY_RATE
    } else {
        SORCERY_PLAY_RATE
    };
    if has_x(&face.mana_cost) {
        base * 0.5
    } else {
        base
    }
}

/// P(keep | the kept hand had `lands` lands of `kept` cards), scaled by
/// `strength`. Players keep two to four lands in seven, and a little wider
/// after a mulligan (CR 103.5).
fn keep_weight(lands: usize, kept: usize, strength: f64) -> f64 {
    let lands = lands.min(kept);
    let raw = match (kept >= 7, lands) {
        (_, 2..=4) => 1.0,
        (true, 1) | (true, 5) => 0.35,
        (false, 1) | (false, 5) => 0.6,
        (_, 0) => 0.05,
        _ => 0.12,
    };
    f64::powf(raw, strength)
}

/// One piece of evidence about an opponent's hand, for showing a player what a
/// read rests on (fork: the hand-reading practice panel).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EvidenceNote {
    /// Kept `cards` cards (CR 103.5) and has `lands_in_play` lands out now.
    Kept { cards: usize, lands_in_play: usize },
    /// Made no land drop on `turn`.
    NoLandDrop { turn: u32 },
    /// Ended `turn` with `mana` untapped lands.
    UnspentMana { turn: u32, mana: u32 },
    /// Played a land that enters tapped on `turn`.
    TappedLandDrop { turn: u32 },
    /// Cast `spent` mana value of spells on `turn` with `mana` lands.
    Curve { turn: u32, spent: u32, mana: u32 },
    /// Played another land on `turn` over a fast land that would have entered
    /// untapped.
    LandChoice { turn: u32 },
    /// Let an opposing spell resolve with `mana` lands untapped on `turn`.
    PassedOnSpell { turn: u32, mana: u32 },
    /// Cast nothing during another player's `turn`, with `mana` lands
    /// untapped at its end.
    HeldThroughTurn { turn: u32, mana: u32 },
    /// Could cast the top card of their library at the end of `turn` and
    /// didn't (about the library's top card, not the hand).
    TopUnplayed { turn: u32 },
}

impl EvidenceNote {
    /// The turn it was seen on (0 for the keep).
    pub fn turn(&self) -> u32 {
        match *self {
            EvidenceNote::Kept { .. } => 0,
            EvidenceNote::NoLandDrop { turn }
            | EvidenceNote::UnspentMana { turn, .. }
            | EvidenceNote::TappedLandDrop { turn }
            | EvidenceNote::Curve { turn, .. }
            | EvidenceNote::LandChoice { turn }
            | EvidenceNote::PassedOnSpell { turn, .. }
            | EvidenceNote::HeldThroughTurn { turn, .. }
            | EvidenceNote::TopUnplayed { turn } => turn,
        }
    }
}

/// The chance that at least one copy of a card is in the opponent's hand.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CardChance {
    pub name: String,
    pub chance: f64,
}

/// What a reader thinks one opponent holds.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct HandRead {
    pub hand_size: usize,
    /// Most likely first. Cards the reader knows (revealed) have chance 1;
    /// "Unknown card" stands for cards outside the assumed list.
    pub cards: Vec<CardChance>,
    pub evidence: Vec<EvidenceNote>,
    /// Closed decklists: chance of each candidate list, most likely first.
    pub lists: Vec<(String, f64)>,
}

/// What `observer`, reading at `reading`, thinks `opponent` holds: the share
/// of `samples` sampled worlds that put each card name in the hand. `log` must
/// have observed the game's states up to `state` (as a hand-reading AI's
/// session does at each decision). Reads only what `observer` may see, so it
/// works for any seat, including a human player's.
pub fn read_hand(
    log: &ObservationLog,
    state: &GameState,
    observer: PlayerId,
    opponent: PlayerId,
    reading: &HandReading,
    samples: u32,
    seed: u64,
) -> HandRead {
    use rand::SeedableRng;

    let belief = Belief::build(log, state, observer, reading);
    let hand_size = state
        .players
        .iter()
        .find(|p| p.id == opponent)
        .map_or(0, |p| p.hand.len());
    let samples = samples.max(1);
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for i in 0..samples {
        let mut rng = ChaCha20Rng::seed_from_u64(crate::determinize::splitmix64(
            seed ^ u64::from(i).wrapping_mul(0x9E37_79B9_7F4A_7C15),
        ));
        let world = crate::determinize::determinize_opponents_with_belief(
            state,
            observer,
            &mut rng,
            Some(&belief),
        );
        let Some(seat) = world.players.iter().find(|p| p.id == opponent) else {
            continue;
        };
        let mut names: Vec<&str> = seat
            .hand
            .iter()
            .filter_map(|id| world.objects.get(id))
            .map(|obj| obj.name.as_str())
            .collect();
        names.sort_unstable();
        names.dedup();
        for name in names {
            *counts.entry(name.to_string()).or_default() += 1;
        }
    }
    let mut cards: Vec<CardChance> = counts
        .into_iter()
        .map(|(name, n)| CardChance {
            name,
            chance: f64::from(n) / f64::from(samples),
        })
        .collect();
    cards.sort_by(|a, b| {
        b.chance
            .total_cmp(&a.chance)
            .then_with(|| a.name.cmp(&b.name))
    });
    HandRead {
        hand_size,
        cards,
        evidence: belief
            .evidence(opponent)
            .map(PlayerEvidence::notes)
            .unwrap_or_default(),
        lists: belief
            .deck_posterior(opponent)
            .into_iter()
            .map(|(name, w)| (name.to_string(), w))
            .collect(),
    }
}

/// Why the AI's read was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadReason {
    /// The opponent's turn reached its end step.
    EndOfTurn,
    /// The AI saw more of the opponent's hand (CR 701.20a).
    Reveal,
}

/// The AI's read of one opponent at one checkpoint.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ReadRecord {
    pub game: u8,
    pub turn: u32,
    pub opponent: u8,
    pub reason: ReadReason,
    pub read: HandRead,
}

/// What the AI thought each opponent held, over a match: one record at the end
/// of each of their turns and one after each reveal (fork: the hand-reading
/// panel's after-match compare).
#[derive(Debug, Clone, Default)]
pub struct ReadHistory {
    records: Vec<ReadRecord>,
    game: Option<u8>,
    known: HashMap<PlayerId, usize>,
}

impl ReadHistory {
    pub fn records(&self) -> &[ReadRecord] {
        &self.records
    }

    /// Record a read for each opponent of `observer` that reached a checkpoint
    /// in `state`. `log` must be up to date with `state`.
    pub fn update(
        &mut self,
        log: &ObservationLog,
        state: &GameState,
        observer: PlayerId,
        reading: &HandReading,
        samples: u32,
        seed: u64,
    ) {
        let game = state.game_number;
        if self.game != Some(game) {
            self.game = Some(game);
            self.known.clear();
        }
        let turn = state.turn_number;
        // A takeback drops reads of turns that no longer happened.
        self.records.retain(|r| r.game != game || r.turn <= turn);
        let known_ids = crate::determinize::known_ids_for(state, observer);
        for player in state.players.iter().filter(|p| p.id != observer) {
            let known = player
                .hand
                .iter()
                .filter(|id| known_ids.contains(id))
                .count();
            let before = self.known.insert(player.id, known).unwrap_or(0);
            let end_of_turn = state.active_player == player.id
                && matches!(state.phase, Phase::End | Phase::Cleanup)
                && !self.records.iter().any(|r| {
                    r.game == game
                        && r.turn == turn
                        && r.opponent == player.id.0
                        && r.reason == ReadReason::EndOfTurn
                });
            let reason = if known > before {
                ReadReason::Reveal
            } else if end_of_turn {
                ReadReason::EndOfTurn
            } else {
                continue;
            };
            let read = read_hand(log, state, observer, player.id, reading, samples, seed);
            self.records.push(ReadRecord {
                game,
                turn,
                opponent: player.id.0,
                reason,
                read,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    fn face(name: &str, types: &[CoreType], shards: Vec<ManaCostShard>, generic: u32) -> CardFace {
        CardFace {
            name: name.to_string(),
            mana_cost: ManaCost::Cost { shards, generic },
            card_type: engine::types::card_type::CardType {
                core_types: types.to_vec(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn forest() -> CardFace {
        let mut f = face("Forest", &[CoreType::Land], vec![], 0);
        f.mana_cost = ManaCost::NoCost;
        f.card_type.subtypes = vec!["Forest".to_string()];
        f
    }

    fn elf() -> CardFace {
        face("Elf", &[CoreType::Creature], vec![ManaCostShard::Green], 0)
    }

    fn bear() -> CardFace {
        face("Bear", &[CoreType::Creature], vec![ManaCostShard::Green], 1)
    }

    /// `n` lands that each make one colour.
    fn lands_of(mana: ManaType, n: u32) -> Sources {
        let mut c = Colors::default();
        c.insert(mana);
        (0..n).fold(Sources::default(), |sources, _| sources.with(c))
    }

    fn green(n: u32) -> Sources {
        lands_of(ManaType::Green, n)
    }

    fn blue(n: u32) -> Sources {
        lands_of(ManaType::Blue, n)
    }

    fn fast_land() -> CardFace {
        use engine::types::ability::{
            AbilityDefinition, EffectScope, ReplacementCondition, ReplacementDefinition,
            TapStateChange, TypedFilter,
        };
        use engine::types::replacements::ReplacementEvent;
        let mut land = forest();
        land.name = "Fast Land".to_string();
        land.replacements.push(
            ReplacementDefinition::new(ReplacementEvent::Moved)
                .valid_card(TargetFilter::SelfRef)
                .destination_zone(Zone::Battlefield)
                .execute(AbilityDefinition::new(
                    AbilityKind::Spell,
                    Effect::SetTapState {
                        target: TargetFilter::SelfRef,
                        scope: EffectScope::Single,
                        state: TapStateChange::Tap,
                    },
                ))
                .condition(ReplacementCondition::UnlessControlsOtherLeq {
                    count: 2,
                    filter: TypedFilter::new(TypeFilter::Land),
                }),
        );
        land
    }

    fn counterspell() -> CardFace {
        let mut card = face(
            "Counter",
            &[CoreType::Instant],
            vec![ManaCostShard::Blue, ManaCostShard::Blue],
            0,
        );
        card.abilities
            .push(engine::types::ability::AbilityDefinition::new(
                AbilityKind::Spell,
                Effect::Counter {
                    target: TargetFilter::Any,
                    source_rider: None,
                    countered_spell_zone: None,
                },
            ));
        card
    }

    #[test]
    fn curve_marks_down_only_bigger_plays_the_leftover_could_not_pay() {
        // Three Forests, cast a two-drop, one left: a three-drop was skipped.
        let curve = EvidenceKind::Curve {
            total: 3,
            colors: green(3),
            left: 1,
            left_colors: green(1),
            spent: 2,
        };
        let three = face(
            "Three",
            &[CoreType::Creature],
            vec![ManaCostShard::Green],
            2,
        );
        assert!(likelihood(&three, &curve, 1.0) < 0.6);
        assert_eq!(likelihood(&bear(), &curve, 1.0), 1.0);
        assert_eq!(likelihood(&elf(), &curve, 1.0), 1.0);
        let four = face("Four", &[CoreType::Creature], vec![ManaCostShard::Green], 3);
        assert_eq!(likelihood(&four, &curve, 1.0), 1.0);
    }

    #[test]
    fn land_choice_marks_down_fast_lands_while_they_enter_untapped() {
        let early = EvidenceKind::LandChoice { lands_before: 1 };
        let late = EvidenceKind::LandChoice { lands_before: 3 };
        assert!(likelihood(&fast_land(), &early, 1.0) < 0.5);
        assert_eq!(likelihood(&fast_land(), &late, 1.0), 1.0);
        assert_eq!(likelihood(&forest(), &early, 1.0), 1.0);
    }

    #[test]
    fn passing_on_a_spell_marks_down_castable_counterspells() {
        let open = EvidenceKind::PassedOnSpell {
            mana: 2,
            colors: blue(2),
        };
        let short = EvidenceKind::PassedOnSpell {
            mana: 1,
            colors: blue(1),
        };
        assert!(likelihood(&counterspell(), &open, 1.0) < 0.5);
        assert_eq!(likelihood(&counterspell(), &short, 1.0), 1.0);
        let instant = face("Shock", &[CoreType::Instant], vec![ManaCostShard::Blue], 0);
        assert_eq!(likelihood(&instant, &open, 1.0), 1.0);
    }

    #[test]
    fn top_card_read_avoids_castable_creatures() {
        let mut belief = Belief {
            strength: 1.0,
            ..Belief::default()
        };
        belief.players.insert(
            PlayerId(1),
            PlayerEvidence {
                top: vec![TopEvidence {
                    turn: 3,
                    mana: 2,
                    colors: green(2),
                    total: 3,
                    all_colors: green(3),
                    types: vec![CoreType::Creature],
                    lands: false,
                }],
                ..PlayerEvidence::default()
            },
        );
        let mut rng = ChaCha20Rng::seed_from_u64(5);
        let mut bears = 0;
        for _ in 0..2000 {
            let mut pool: Vec<CardFace> = (0..10)
                .map(|_| bear())
                .chain((0..10).map(|_| forest()))
                .collect();
            let top = belief.sample_top(PlayerId(1), &mut pool, &mut rng).unwrap();
            assert_eq!(pool.len(), 19);
            if top.name == "Bear" {
                bears += 1;
            }
        }
        // Weight 0.25 against 1: about a fifth of tops are bears, not half.
        assert!((250..550).contains(&bears), "{bears}");
        assert!(Belief::default()
            .sample_top(PlayerId(1), &mut vec![bear()], &mut rng)
            .is_none());
    }

    #[test]
    fn letting_a_spell_resolve_with_mana_up_is_recorded() {
        use engine::game::zones::create_object;
        use engine::types::game_state::StackEntry;
        use engine::types::identifiers::CardId;

        fn add(state: &mut GameState, owner: PlayerId, name: &str, zone: Zone) -> ObjectId {
            let card = CardId(state.next_object_id);
            create_object(state, card, owner, name.to_string(), zone)
        }

        let mut state = GameState::new_two_player(3);
        state.turn_number = 4;
        for name in ["A", "B"] {
            add(&mut state, PlayerId(1), name, Zone::Hand);
        }
        for _ in 0..2 {
            let id = add(&mut state, PlayerId(1), "Island", Zone::Battlefield);
            let obj = state.objects.get_mut(&id).unwrap();
            obj.card_types.core_types = vec![CoreType::Land];
            obj.card_types.subtypes = vec!["Island".to_string()];
            obj.controller = PlayerId(1);
        }
        let spell = add(&mut state, PlayerId(0), "Bear", Zone::Stack);
        state.stack.push_back(StackEntry {
            id: spell,
            source_id: spell,
            controller: PlayerId(0),
            kind: StackEntryKind::Spell {
                card_id: CardId(spell.0),
                ability: None,
                casting_variant: Default::default(),
                actual_mana_spent: 0,
            },
        });
        let mut log = ObservationLog::default();
        log.observe(&state);
        assert!(log.evidence_for(&state, PlayerId(1)).items.is_empty());
        state.stack.clear();
        log.observe(&state);
        let evidence = log.evidence_for(&state, PlayerId(1));
        assert!(evidence
            .items
            .iter()
            .any(|e| matches!(e.kind, EvidenceKind::PassedOnSpell { mana: 2, .. })));
        assert!(evidence
            .notes()
            .contains(&EvidenceNote::PassedOnSpell { turn: 4, mana: 2 }));
        // The spell's controller learned nothing about itself.
        assert!(log.evidence_for(&state, PlayerId(0)).items.is_empty());
    }

    #[test]
    fn unspent_mana_marks_down_only_castable_sorcery_speed_cards() {
        let kind = EvidenceKind::UnspentMana {
            mana: 1,
            colors: green(1),
        };
        assert!(likelihood(&elf(), &kind, 1.0) < 0.25);
        assert_eq!(likelihood(&bear(), &kind, 1.0), 1.0);
        assert_eq!(likelihood(&forest(), &kind, 1.0), 1.0);
        let mut flash_elf = elf();
        flash_elf.keywords.push(Keyword::Flash);
        assert_eq!(likelihood(&flash_elf, &kind, 1.0), 1.0);
        // Strength 0 reads nothing.
        assert_eq!(likelihood(&elf(), &kind, 0.0), 1.0);
        // A colour the lands cannot make blocks the inference.
        let blue = face(
            "Sprite",
            &[CoreType::Creature],
            vec![ManaCostShard::Blue],
            0,
        );
        assert_eq!(likelihood(&blue, &kind, 1.0), 1.0);
    }

    #[test]
    fn no_land_drop_marks_down_lands() {
        let kind = EvidenceKind::NoLandDrop;
        assert!(likelihood(&forest(), &kind, 1.0) < 0.1);
        assert_eq!(likelihood(&elf(), &kind, 1.0), 1.0);
    }

    #[test]
    fn evidence_shifts_sampled_hands_away_from_unplayed_one_drops() {
        // 4 elves, 4 bears, 12 forests; the opponent kept 1 card through a turn
        // where it left a Forest untapped.
        let mut base = Vec::new();
        for _ in 0..4 {
            base.push(elf());
            base.push(bear());
        }
        for _ in 0..12 {
            base.push(forest());
        }
        let mut belief = Belief {
            strength: 1.0,
            ..Belief::default()
        };
        belief.players.insert(
            PlayerId(1),
            PlayerEvidence {
                items: vec![Evidence {
                    turn: 1,
                    old_slots: 1,
                    kind: EvidenceKind::UnspentMana {
                        mana: 1,
                        colors: green(1),
                    },
                }],
                keep: None,
                top: Vec::new(),
            },
        );
        let mut rng = ChaCha20Rng::seed_from_u64(9);
        let (mut elves_read, mut elves_uniform) = (0, 0);
        for _ in 0..2000 {
            let mut pool = base.clone();
            let hand = belief.sample_hand(PlayerId(1), &mut pool, 1, 0, &mut rng);
            assert_eq!(pool.len(), base.len() - 1);
            elves_read += usize::from(hand[0].name == "Elf");
            let mut pool = base.clone();
            let hand = draw_uniform(&mut pool, 1, &mut rng);
            elves_uniform += usize::from(hand[0].name == "Elf");
        }
        // Uniform: 4/20 = 20%. Read: 4*0.2 / (4*0.2 + 16) ~ 4.8%.
        assert!(elves_uniform > 300, "{elves_uniform}");
        assert!(elves_read < 160, "{elves_read}");
    }

    #[test]
    fn evidence_applies_only_to_old_slots() {
        let mut base = vec![elf(); 10];
        base.extend(vec![forest(); 10]);
        let mut belief = Belief {
            strength: 1.0,
            ..Belief::default()
        };
        belief.players.insert(
            PlayerId(1),
            PlayerEvidence {
                items: vec![Evidence {
                    turn: 1,
                    old_slots: 1,
                    kind: EvidenceKind::NoLandDrop,
                }],
                keep: None,
                top: Vec::new(),
            },
        );
        let mut rng = ChaCha20Rng::seed_from_u64(3);
        let (mut old_lands, mut new_lands) = (0, 0);
        for _ in 0..1000 {
            let mut pool = base.clone();
            let hand = belief.sample_hand(PlayerId(1), &mut pool, 2, 0, &mut rng);
            old_lands += usize::from(is_land(&hand[0]));
            new_lands += usize::from(is_land(&hand[1]));
        }
        assert!(old_lands < 150, "{old_lands}");
        assert!(new_lands > 400, "{new_lands}");
    }

    #[test]
    fn label_options_parse() {
        let o = LabelOptions::parse("Medium+read=standard+k=2+lists=closed");
        assert_eq!(o.strength, Some(0.5));
        assert_eq!(o.samples, 2);
        assert!(o.closed_lists);
        assert_eq!(LabelOptions::parse("Medium").strength, None);
        assert_eq!(
            crate::config::AiDifficulty::from_label("Hard+read=full"),
            crate::config::AiDifficulty::Hard
        );
    }

    #[test]
    fn closed_list_posterior_follows_seen_cards() {
        let list = |name: &str, cards: &[(&str, u32)]| CandidateList {
            name: name.to_string(),
            main: cards
                .iter()
                .map(|(n, c)| DeckEntry {
                    card: face(n, &[CoreType::Creature], vec![], 1),
                    count: *c,
                })
                .collect(),
            weight: 1.0,
        };
        let lists = vec![
            list("Prowess", &[("Otter", 4), ("Island", 20), ("Bolt", 4)]),
            list("Green", &[("Elf", 4), ("Forest", 24)]),
        ];
        let post = deck_posterior(&lists, &["Otter".to_string()]);
        assert!(post[0].1 > 0.95, "{post:?}");
        let none = deck_posterior(&lists, &[]);
        assert!((none[0].1 - 0.5).abs() < 1e-9);
    }

    #[test]
    fn revealed_cards_absorb_old_evidence() {
        // The opponent's whole 2-card hand was revealed after a no-land-drop
        // turn, then they drew one card: the read must not touch the new card.
        let evidence = PlayerEvidence {
            items: vec![Evidence {
                turn: 1,
                old_slots: 2,
                kind: EvidenceKind::NoLandDrop,
            }],
            keep: None,
            top: Vec::new(),
        };
        assert!(evidence.minus_known(2).is_empty());
        assert_eq!(evidence.minus_known(1).items[0].old_slots, 1);
    }

    #[test]
    fn keep_weight_prefers_playable_land_counts() {
        assert_eq!(keep_weight(3, 7, 1.0), 1.0);
        assert!(keep_weight(0, 7, 1.0) < 0.1);
        assert_eq!(keep_weight(0, 7, 0.0), 1.0);
    }

    #[test]
    fn castable_with_handles_hybrid_and_phyrexian() {
        let hybrid = ManaCost::Cost {
            shards: vec![ManaCostShard::RedGreen],
            generic: 0,
        };
        assert!(castable_with(&hybrid, 1, green(1)));
        let phyrexian = ManaCost::Cost {
            shards: vec![ManaCostShard::PhyrexianBlue],
            generic: 1,
        };
        assert!(castable_with(&phyrexian, 1, green(1)));
        assert!(!castable_with(
            &ManaCost::NoCost,
            5,
            Sources::default().with(Colors::ALL)
        ));
    }

    #[test]
    fn castable_with_needs_a_source_per_coloured_symbol() {
        let uu = ManaCost::Cost {
            shards: vec![ManaCostShard::Blue, ManaCostShard::Blue],
            generic: 0,
        };
        let ub = ManaCost::Cost {
            shards: vec![ManaCostShard::Blue, ManaCostShard::Black],
            generic: 0,
        };
        let mut black = Colors::default();
        black.insert(ManaType::Black);
        let mut dual = Colors::default();
        dual.insert(ManaType::Blue);
        dual.insert(ManaType::Black);
        // One Island and one Swamp: {U}{B} yes, {U}{U} no (the old colour
        // union said yes to both).
        let island_swamp = blue(1).with(black);
        assert!(castable_with(&ub, 2, island_swamp));
        assert!(!castable_with(&uu, 2, island_swamp));
        // A dual land can pay either symbol.
        assert!(castable_with(&uu, 2, blue(1).with(dual)));
        // Lands of unknown colours make only colourless mana.
        assert!(!castable_with(&uu, 2, blue(1)));
        // {2/U}: a blue source, or two of anything.
        let two_blue = ManaCost::Cost {
            shards: vec![ManaCostShard::TwoBlue],
            generic: 0,
        };
        assert!(castable_with(&two_blue, 1, blue(1)));
        assert!(!castable_with(&two_blue, 1, green(1)));
        assert!(castable_with(&two_blue, 2, green(2)));
        // {C/W} takes colourless or white mana, not blue.
        let c_w = ManaCost::Cost {
            shards: vec![ManaCostShard::ColorlessWhite],
            generic: 0,
        };
        assert!(!castable_with(&c_w, 1, blue(1)));
        assert!(castable_with(&c_w, 1, Sources::default()));
    }

    #[test]
    fn opening_hand_is_read_only_after_mulligans_finish() {
        use engine::game::zones::create_object;
        use engine::types::game_state::{MulliganDecisionEntry, WaitingFor};
        use engine::types::identifiers::CardId;
        use engine::types::zones::Zone;
        let mut state = GameState::new_two_player(42);
        state.turn_number = 1;
        for _ in 0..7 {
            let id = state.next_object_id;
            create_object(
                &mut state,
                CardId(id),
                PlayerId(1),
                "Card".into(),
                Zone::Hand,
            );
        }
        state.waiting_for = WaitingFor::MulliganDecision {
            pending: vec![MulliganDecisionEntry {
                player: PlayerId(1),
                mulligan_count: 0,
                free_reveals_taken: 0,
                phase: Default::default(),
            }],
            free_first_mulligan: false,
            declared: Vec::new(),
        };
        let mut log = ObservationLog::default();
        log.observe(&state);
        assert!(log.players.values().all(|p| p.opening.is_none()));
        // A mulligan to six: one card goes to the bottom, then play starts.
        let bottom = state.players[1].hand[0];
        state.players[1].hand.retain(|&id| id != bottom);
        state.players[1].library.push_back(bottom);
        state.objects.get_mut(&bottom).unwrap().zone = Zone::Library;
        state.waiting_for = WaitingFor::Priority {
            player: PlayerId(0),
        };
        log.observe(&state);
        assert_eq!(log.players[&PlayerId(1)].opening.map(|o| o.kept), Some(6));
    }

    #[test]
    fn a_worker_reseed_is_not_a_new_game() {
        let mut state = GameState::new_two_player(42);
        state.turn_number = 3;
        let mut log = ObservationLog::default();
        log.observe(&state);
        log.players.entry(PlayerId(1)).or_default().opening = Some(Opening {
            kept: 7,
            library_size: 53,
        });
        let game_seed = state.rng_seed;
        state.rng_seed = 99;
        log.alias_seed(99, game_seed);
        log.observe(&state);
        assert!(log.players[&PlayerId(1)].opening.is_some());
        // A real new game still clears the log.
        state.rng_seed = 100;
        log.observe(&state);
        assert!(log
            .players
            .get(&PlayerId(1))
            .is_none_or(|p| p.opening.is_none()));
    }

    #[test]
    fn holding_through_a_turn_marks_down_flash_creatures_and_removal() {
        let flash = {
            let mut f = face(
                "Flash Bear",
                &[CoreType::Creature],
                vec![ManaCostShard::Blue],
                1,
            );
            f.keywords.push(Keyword::Flash);
            f
        };
        let held = |threat| EvidenceKind::HeldThroughTurn {
            mana: 2,
            colors: blue(2),
            threat,
        };
        assert!(likelihood(&flash, &held(false), 1.0) < 0.7);
        // Not castable with the open mana: nothing to read.
        let short = EvidenceKind::HeldThroughTurn {
            mana: 1,
            colors: blue(1),
            threat: true,
        };
        assert_eq!(likelihood(&flash, &short, 1.0), 1.0);
        // Sorcery-speed cards and counterspells are untouched.
        assert_eq!(likelihood(&bear(), &held(true), 1.0), 1.0);
        assert_eq!(likelihood(&counterspell(), &held(true), 1.0), 1.0);
    }
}
