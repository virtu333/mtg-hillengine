//! The engine: a resumable step function over `GameState` (design §4.6–4.7).
//! `Engine::new` runs until the first decision; `Engine::step` applies a
//! choice and runs until the next one or the end of the game.

mod ability_mana;
mod cast_way;
mod casting;
mod combat;
mod control;
mod designations;
mod mutate;
mod objects;
mod replace;
mod sba;
mod triggers;

use combat::{block_assignments, block_choices, subsets};

use std::sync::Arc;

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use slotmap::SlotMap;
use thiserror::Error;

use crate::card::{CardPool, CardRef, Keyword, SacCost, TargetSpec};
use crate::decision::{Choice, ChoiceId, Decision, DecisionKind, StepResult};
use crate::event::Event;
use crate::ids::{ObjId, PlayerId};
use crate::state::ObjKind;
use crate::state::{
    CombatState, DamageAssignment, Duration, Flow, GameResult, GameState, PlayerState, Target, Zone,
};
use crate::turn::Step;

/// Above this many enumerated options, attacker and blocker declarations
/// fall back to incremental mode (design §4.7, open question 2).
pub const MAX_SET_OPTIONS: usize = 1024;
/// Above this many combat damage divisions, only canonical divisions are
/// offered.
pub const MAX_DIVISION_OPTIONS: usize = 512;
const MAX_MULLIGANS: u8 = 7;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GameConfig {
    /// One deck per player, as card references into the pool.
    pub decks: Vec<Vec<CardRef>>,
    pub starting_life: i32,
    pub seed: u64,
    /// Record events in `GameState::log`.
    pub logging: bool,
    /// Who plays first. `None` decides by the seed's coin flip. In a
    /// match the player who chose (CR 103.1, MTR 2.4) is set here; the
    /// coin is flipped either way, so the rest of the game's random
    /// stream does not depend on this field.
    #[serde(default)]
    pub starting_player: Option<PlayerId>,
    /// Each player's cards outside the game (CR 400.11a: the sideboard),
    /// for wishes and "a card you own from outside the game". Empty when
    /// not given.
    #[serde(default)]
    pub sideboards: Vec<Vec<CardRef>>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EngineError {
    #[error("game is over")]
    GameOver,
    #[error("choice {choice} out of range (decision has {options} options)")]
    BadChoice { choice: ChoiceId, options: usize },
}

/// A prepared game position for scenario tests. See `Engine::from_setup`.
#[derive(Clone, Debug)]
pub struct Setup {
    pub players: Vec<PlayerSetup>,
    pub turn_number: u32,
    /// The active player; also treated as the starting player.
    pub active_player: PlayerId,
    /// Play begins with this step's turn-based actions.
    pub step: Step,
    pub seed: u64,
    pub logging: bool,
    /// Ask about "If this card is in your opening hand, ..." cards in the
    /// hands set up before play begins (CR 103.6a).
    pub opening_hand: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PlayerSetup {
    pub life: i32,
    /// Starting poison counters (scenarios).
    pub poison: u32,
    /// Starting energy counters (scenarios).
    pub energy: u32,
    /// Starting speed (scenarios; CR 702.179).
    pub speed: u8,
    /// Lands already played this turn (scenarios; CR 305.2).
    pub lands_played: u32,
    /// Bottom first; the last card is on top. Not shuffled.
    pub library: Vec<CardRef>,
    pub hand: Vec<CardRef>,
    pub battlefield: Vec<SetupPermanent>,
    pub graveyard: Vec<CardRef>,
    pub exile: Vec<CardRef>,
    /// Cards outside the game (CR 400.11a), for "a card you own from
    /// outside the game" (scenarios: `sideboard A: ...`).
    pub sideboard: Vec<CardRef>,
}

#[derive(Clone, Debug)]
pub struct SetupPermanent {
    pub def: CardRef,
    pub tapped: bool,
    /// For Auras: the name of a permanent (either player's) to attach to.
    /// Resolved after every permanent is placed; the first match wins.
    pub attached_to: Option<String>,
    /// Counters already on the permanent.
    pub counters: Vec<(crate::card::CounterKind, u32)>,
    /// Its controller has not controlled it continuously since the turn
    /// began (CR 302.6): it came under their control this turn.
    pub sick: bool,
    /// Damage already marked on it this turn (CR 120.6).
    pub damage: u32,
    /// What was chosen as it entered ("As this land enters, choose a
    /// basic land type").
    pub chosen: crate::state::Chosen,
}

impl SetupPermanent {
    pub fn new(def: CardRef) -> Self {
        SetupPermanent {
            def,
            tapped: false,
            attached_to: None,
            counters: Vec::new(),
            sick: false,
            damage: 0,
            chosen: crate::state::Chosen::None,
        }
    }
}

/// An action that met a decision in the middle of an event (CR 616.1),
/// kept so it can be replayed with the answer. The state before the
/// action is the engine's own while the question is open (`advance`
/// restores it, and nothing changes it until `step`), so the replay
/// starts from that: no second copy is kept.
#[derive(Clone)]
struct Snapshot {
    action: Option<(PlayerId, Choice)>,
    answers: Vec<ChoiceId>,
}

#[derive(Clone)]
pub struct Engine {
    state: GameState,
    current: StepResult,
    history: Vec<ChoiceId>,
    /// The action being answered mid-event, if any.
    snapshot: Option<Box<Snapshot>>,
    /// The player whose decision `current` is when another player makes
    /// it for them (CR 723.5: `current` names the controlling player).
    controlled: Option<PlayerId>,
}

impl Engine {
    /// Start a game and run until the first decision.
    pub fn new(pool: Arc<CardPool>, config: &GameConfig) -> Engine {
        assert_eq!(config.decks.len(), 2, "M1 supports exactly two players");
        let mut rng = ChaCha8Rng::seed_from_u64(config.seed);
        let flipped = PlayerId(u8::from(rand::Rng::random_bool(&mut rng, 0.5)));
        let starting_player = config.starting_player.unwrap_or(flipped);
        let mut state = GameState::blank(
            pool,
            starting_player,
            &[config.starting_life; 2],
            rng,
            config.logging,
        );
        state.starting_life = config.starting_life;
        state.flow = Flow::Mulligan {
            kept: [false; 2],
            mulled: [false; 2],
            decided: [false; 2],
            current: starting_player,
        };
        // Sized up front: the decks, and a few tokens.
        state
            .objects
            .reserve(config.decks.iter().map(Vec::len).sum::<usize>() + 16);
        for (i, deck) in config.decks.iter().enumerate() {
            let p = PlayerId(u8::try_from(i).unwrap_or(0));
            state.player_mut(p).library.reserve(deck.len());
            for def in deck {
                let id = state.new_object(*def, p, Zone::Library);
                state.player_mut(p).library.push(id);
            }
            state.shuffle_library(p);
        }
        // CR 400.11a: cards outside the game, placed as `from_setup` does.
        // No random draws, so a sideboard leaves the game's stream alone.
        for (i, side) in config.sideboards.iter().enumerate().take(2) {
            let p = PlayerId(u8::try_from(i).unwrap_or(0));
            state.player_mut(p).sideboard.clone_from(side);
            if state.pool.outside_play {
                for def in side {
                    let id = state.new_object(*def, p, Zone::Command);
                    state.player_mut(p).outside.push(id);
                }
            }
        }
        state.emit(Event::GameStart { starting_player });
        for p in [PlayerId(0), PlayerId(1)] {
            for _ in 0..7 {
                state.draw(p);
            }
        }
        let mut engine = Engine {
            state,
            current: StepResult::Over(GameResult::Draw),
            // A game takes a few hundred decisions.
            history: Vec::with_capacity(512),
            snapshot: None,
            controlled: None,
        };
        engine.advance(None, Vec::new());
        engine
    }

    /// Start from a prepared position (design §7.1): objects are placed
    /// directly in their zones, there are no mulligans, and play begins with
    /// the turn-based actions of `setup.step`. Permanents placed on the
    /// battlefield count as controlled since the turn began.
    #[allow(clippy::too_many_lines)] // one line per setup field
    pub fn from_setup(pool: Arc<CardPool>, setup: &Setup) -> Engine {
        assert_eq!(setup.players.len(), 2, "M1 supports exactly two players");
        let lives: Vec<i32> = setup.players.iter().map(|p| p.life).collect();
        let rng = ChaCha8Rng::seed_from_u64(setup.seed);
        let mut state = GameState::blank(pool, setup.active_player, &lives, rng, setup.logging);
        for (i, p) in setup.players.iter().enumerate() {
            state.players[i].poison = p.poison;
            state.players[i].energy = p.energy;
            state.players[i].lands_played_this_turn = p.lands_played;
            if p.speed > 0 {
                state.desig.speed[i.min(3)] = p.speed.min(4);
                state.desig.live = true;
            }
        }
        let mut attachments: Vec<(ObjId, String)> = Vec::new();
        for (i, ps) in setup.players.iter().enumerate() {
            let p = PlayerId(u8::try_from(i).unwrap_or(0));
            for def in &ps.library {
                let id = state.new_object(*def, p, Zone::Library);
                state.player_mut(p).library.push(id);
            }
            for def in &ps.hand {
                let id = state.new_object(*def, p, Zone::Hand);
                state.player_mut(p).hand.push(id);
            }
            for def in &ps.graveyard {
                let id = state.new_object(*def, p, Zone::Graveyard);
                state.player_mut(p).graveyard.push(id);
            }
            for def in &ps.exile {
                let id = state.new_object(*def, p, Zone::Exile);
                state.player_mut(p).exile.push(id);
            }
            state.player_mut(p).sideboard.clone_from(&ps.sideboard);
            // CR 400.11a: cards outside the game a permission may play
            // (The Holodeck) as objects, judged as any other card.
            if state.pool.outside_play {
                for def in &ps.sideboard {
                    let id = state.new_object(*def, p, Zone::Command);
                    state.player_mut(p).outside.push(id);
                }
            }
            for perm in &ps.battlefield {
                // A Room set up by its full name has neither door unlocked,
                // as one put onto the battlefield by an effect (CR 709.5d).
                let placed = match state.pool.get(perm.def).doors.as_deref() {
                    Some(d) if d.root == perm.def => d.none,
                    _ => perm.def,
                };
                let id = state.new_object(placed, p, Zone::Battlefield);
                // A Room set up by a half's name is that card with the
                // half's door unlocked (CR 709.5).
                if let Some(d) = state.pool.get(placed).doors.as_deref() {
                    let root = d.root;
                    state.objects[id].card = root;
                }
                let printed_loyalty = {
                    let d = state.pool.get(placed);
                    d.types
                        .contains(crate::card::CardType::Planeswalker)
                        .then_some(d.loyalty)
                };
                // A token definition set up on the battlefield is a token
                // (CR 111.1), not a card.
                let token = state.pool.get(placed).token;
                let o = &mut state.objects[id];
                if token {
                    o.kind = crate::state::ObjKind::Token;
                }
                o.tapped = perm.tapped;
                o.controlled_since_turn_start = !perm.sick;
                o.damage = perm.damage;
                o.chosen = perm.chosen;
                for (kind, n) in &perm.counters {
                    o.add_counters(*kind, *n);
                    state.shield_counters |= *kind == crate::card::CounterKind::Shield;
                    state.trigger_counters |= kind.triggers();
                }
                // CR 306.5b: a planeswalker set up on the battlefield has its
                // printed loyalty unless the scenario gives it loyalty.
                if let Some(l) = printed_loyalty
                    && !perm
                        .counters
                        .iter()
                        .any(|(k, _)| *k == crate::card::CounterKind::Loyalty)
                {
                    o.add_counters(crate::card::CounterKind::Loyalty, l);
                }
                // CR 310.4b: a battle likewise has its printed defense.
                let printed_defense = state.pool.get(placed).defense;
                let o = &mut state.objects[id];
                if printed_defense > 0
                    && !perm
                        .counters
                        .iter()
                        .any(|(k, _)| *k == crate::card::CounterKind::Defense)
                {
                    o.add_counters(crate::card::CounterKind::Defense, printed_defense);
                }
                state.battlefield.push(id);
                let def = state.pool.get(placed);
                state.trigger_sources += u32::from(def.has_triggers());
                state.replacement_sources += u32::from(def.has_replacements());
                state.control_sources += u32::from(def.has_control_static());
                state.legendary_count += u32::from(def.is_legendary());
                state.activated_sources += u32::from(def.has_activated());
                state.life_cda_sources += u32::from(def.flags().has_life_cda());
                state.tap_static_sources += u32::from(def.flags().has_tap_static());
                state.cost_change_sources += u32::from(def.flags().has_cost_change());
                state.restricted_mana_sources += u32::from(def.flags().has_restricted_mana());
                state.mana_trigger_sources += u32::from(def.flags().has_mana_trigger());
                state.turn_static_sources += u32::from(def.flags().has_turn_static());
                state.attack_rule_sources += u32::from(def.flags().has_attack_rule());
                state.grant_sources += u32::from(def.flags().grants_abilities());
                state.trigger_grant_sources += u32::from(def.flags().grants_triggers());
                state.spent_watchers += u32::from(def.flags().watches_spent());
                state.valiant_watchers += u32::from(def.flags().has_valiant());
                state.object_first_watchers += u32::from(def.flags().has_object_firsts());
                state.player_target_watchers += u32::from(def.flags().watches_player_targets());
                state.counter_deniers += u32::from(def.flags().denies_counters());
                state.state_trigger_sources += u32::from(def.flags().has_state_trigger());
                state.mark_sources += u32::from(def.flags().has_marks());
                state.banding_sources += u32::from(def.flags().has_banding());
                state.room_count += u32::from(def.flags().has_room());
                state.saga_count += u32::from(def.flags().has_saga());
                state.player_static_sources += u32::from(def.flags().has_player_static());
                state.top_play_sources += u32::from(def.flags().has_top_play());
                state.top_static_sources += u32::from(def.flags().has_top_static());
                state.zone_type_sources += u32::from(def.flags().has_zone_types());
                state.type_static_sources += u32::from(def.flags().has_type_statics());
                state.exile_static_sources += u32::from(def.flags().has_exile_static());
                state.library_static_sources += u32::from(def.flags().has_library_static());
                state.counter_play_sources += u32::from(def.flags().has_counter_play());
                if def.flags().has_counter_play() {
                    state.exile_casts.get_or_insert_with(Box::default).riders = true;
                }
                state.foreign_activated_sources += u32::from(def.flags().has_foreign_activated());
                state.mana_from_watchers += u32::from(def.flags().watches_mana_from());
                state.granted_once_sources += u32::from(def.flags().has_granted_once());
                state.renamed |= def.flags().has_renames();
                state.token_copy_sources += u32::from(def.flags().has_token_copies());
                state.cant_sac_sources += u32::from(def.flags().has_cant_sac());
                if let Some(name) = &perm.attached_to {
                    attachments.push((id, name.clone()));
                }
            }
        }
        for (aura, name) in attachments {
            let target = state
                .battlefield
                .iter()
                .copied()
                // The card's own name: a name an effect gives would read
                // characteristics before the attachments are made.
                .find(|id| *id != aura && state.obj_name(&state.objects[*id]) == name)
                .unwrap_or_else(|| panic!("setup: no \"{name}\" on the battlefield to attach to"));
            state.objects[aura].attached_to = Some(target);
        }
        state.cbump();
        state.turn_number = setup.turn_number;
        state.step = setup.step;
        // The turns each player has begun, taking turns in order with the
        // active player's being this one ("your first, second, or third
        // turn of the game").
        let n = state.players.len();
        let mut p = setup.active_player;
        for k in 0..n {
            let k32 = u32::try_from(k).unwrap_or(u32::MAX);
            let n32 = u32::try_from(n).unwrap_or(u32::MAX);
            state.player_mut(p).turns_begun = if setup.turn_number > k32 {
                (setup.turn_number - 1 - k32) / n32 + 1
            } else {
                0
            };
            p = PlayerId(u8::try_from((p.index() + n - 1) % n).unwrap_or(0));
        }
        // Permanents set up count as controlled since the turn began, so
        // they did not enter this turn either (power-up, CR 702.193a).
        state.turn_started_at = state.next_timestamp;
        state.emit(Event::GameStart {
            starting_player: setup.active_player,
        });
        state.emit(Event::TurnBegin {
            turn: setup.turn_number,
            player: setup.active_player,
        });
        state.flow = if setup.opening_hand {
            Flow::OpeningHand { asked: Vec::new() }
        } else {
            Flow::BeginStep
        };
        let mut engine = Engine {
            state,
            current: StepResult::Over(GameResult::Draw),
            history: Vec::new(),
            snapshot: None,
            controlled: None,
        };
        engine.advance(None, Vec::new());
        engine
    }

    pub fn current(&self) -> &StepResult {
        &self.current
    }

    pub fn state(&self) -> &GameState {
        &self.state
    }

    /// Whether the current decision was met in the middle of an event (its
    /// answer replays the event; a search should not determinize here).
    pub fn mid_decision(&self) -> bool {
        self.snapshot.is_some()
    }

    /// When another player makes the current decision for its player (CR
    /// 723.5: `Decision::player` is the controlling player), whose decision
    /// it is.
    pub fn controlled_player(&self) -> Option<PlayerId> {
        self.controlled
    }

    pub fn history(&self) -> &[ChoiceId] {
        &self.history
    }

    pub fn is_over(&self) -> bool {
        self.current.is_over()
    }

    /// Resample the information hidden from `viewer` (design §4.8) and
    /// re-enumerate the current decision. Meant for search at a point
    /// where `viewer` is to act; a pending mid-event snapshot is dropped.
    pub fn determinize(&mut self, viewer: PlayerId, seed: u64) {
        self.snapshot = None;
        self.state.determinize(viewer, seed);
        if self.state.mid.pending.is_none() {
            self.current = self.state.run();
            self.redirect();
        }
    }

    /// CR 723.5: a decision of a player another player controls is put to
    /// the controlling player (`Decision::player`); `controlled` keeps
    /// whose it is.
    fn redirect(&mut self) {
        self.controlled = None;
        if self.state.player_control.is_empty() {
            return;
        }
        if let StepResult::Decision(d) = &mut self.current {
            let by = self.state.decider(d.player);
            if by != d.player {
                self.controlled = Some(d.player);
                d.player = by;
            }
        }
    }

    /// Apply the chosen option of the current decision and run to the next.
    pub fn step(&mut self, choice: ChoiceId) -> Result<&StepResult, EngineError> {
        let options = match &self.current {
            StepResult::Decision(d) => d.options.len(),
            StepResult::Over(_) => return Err(EngineError::GameOver),
        };
        if choice as usize >= options {
            return Err(EngineError::BadChoice { choice, options });
        }
        // The decision is taken, not its option cloned: `advance` always
        // sets `current` anew.
        let StepResult::Decision(decision) =
            std::mem::replace(&mut self.current, StepResult::Over(GameResult::Draw))
        else {
            unreachable!("checked above");
        };
        let player = self.controlled.take().unwrap_or(decision.player);
        let mut options = decision.options;
        let option = options.swap_remove(choice as usize);
        // The emptied list is kept for the next priority listing (one
        // allocation fewer per decision); a very long one is let go.
        options.clear();
        if options.capacity() <= 64 {
            self.state.spare_options = options;
        }
        self.history.push(choice);
        if let Some(snap) = self.snapshot.take() {
            // Answering a question met in the middle of an event: replay the
            // action that raised it from the state before it (the current
            // one), with the answer appended.
            let snap = *snap;
            let mut answers = snap.answers;
            answers.push(choice);
            self.advance(snap.action, answers);
        } else {
            self.advance(Some((player, option)), Vec::new());
        }
        Ok(&self.current)
    }

    /// Apply `action` (if any) and run to the next decision. If a decision
    /// is needed in the middle of an event (CR 616.1) the state is rolled
    /// back to before the action and that decision is returned; `step`
    /// replays the action once it is answered. The snapshot this needs is
    /// taken only when such a decision is possible.
    fn advance(&mut self, action: Option<(PlayerId, Choice)>, answers: Vec<ChoiceId>) {
        self.advance_raw(action, answers);
        self.redirect();
    }

    fn advance_raw(&mut self, action: Option<(PlayerId, Choice)>, answers: Vec<ChoiceId>) {
        // The common case: no replacement effects in play, nothing to
        // snapshot or record.
        if !self
            .state
            .may_need_mid_decision(action.as_ref().map(|(_, c)| c))
            && answers.is_empty()
        {
            if let Some((p, c)) = action {
                self.state.apply_choice(p, c);
            }
            self.current = self.state.run();
            debug_assert!(
                self.state.mid.pending.is_none(),
                "mid-event decision without a snapshot: {:?}",
                self.state.mid.pending
            );
            return;
        }
        let (snapshot, log_len) = self.snapshot();
        let saved_action = action.clone();
        self.state.mid = crate::state::MidDecision {
            answers,
            next: 0,
            pending: None,
        };
        if let Some((p, c)) = action {
            self.state.apply_choice(p, c);
        }
        let result = self.state.run();
        if let Some(pending) = self.state.mid.pending.take() {
            let answers = std::mem::take(&mut self.state.mid.answers);
            self.restore(snapshot, log_len);
            self.snapshot = Some(Box::new(Snapshot {
                action: saved_action,
                answers,
            }));
            self.current = StepResult::Decision(pending);
            return;
        }
        debug_assert_eq!(
            self.state.mid.next,
            self.state.mid.answers.len(),
            "recorded answers were not all consumed on replay"
        );
        self.state.mid = crate::state::MidDecision::default();
        self.current = result;
    }

    /// The state without its event log (restored separately).
    fn snapshot(&mut self) -> (GameState, usize) {
        let log = std::mem::take(&mut self.state.log);
        let copy = self.state.clone();
        let log_len = log.len();
        self.state.log = log;
        (copy, log_len)
    }

    fn restore(&mut self, state: GameState, log_len: usize) {
        let mut log = std::mem::take(&mut self.state.log);
        log.truncate(log_len);
        self.state = state;
        self.state.log = log;
    }
}

impl GameState {
    /// An empty game: players with the given life totals, no objects, turn 0
    /// at the untap step, flow unset (`BeginStep`).
    #[allow(clippy::too_many_lines)] // one line per state field
    fn blank(
        pool: Arc<CardPool>,
        starting_player: PlayerId,
        lives: &[i32],
        rng: ChaCha8Rng,
        logging: bool,
    ) -> GameState {
        GameState {
            pool,
            version: 0,
            cversion: 0,
            sba_dirty: true,
            stray_tokens: Vec::new(),
            emblems: Vec::new(),
            loyalty_activated: Vec::new(),
            replacing_draw: Vec::new(),
            activated_once: Vec::new(),
            grave_types_used: Vec::new(),
            top_counter_spells: Vec::new(),
            resolved_this_turn: Vec::new(),
            copy_counters: Vec::new(),
            trigger_again_links: Vec::new(),
            resolution_number: 0,
            limited_this_turn: Vec::new(),
            doing_once: None,
            token_pt: None,
            activated_ever: Vec::new(),
            modes_chosen: Vec::new(),
            attackers_this_turn: Vec::new(),
            battle_attackers_this_turn: Vec::new(),
            attacked_last_turn: Vec::new(),
            blockers_this_turn: Vec::new(),
            dealt_damage_this_turn: Vec::new(),
            damaged_players_this_turn: Vec::new(),
            combat_damaged_players_this_turn: Vec::new(),
            counters_put_this_turn: Vec::new(),
            lore_put_this_turn: Vec::new(),
            remembered_exiles: Vec::new(),
            dealt_damage_ever: Vec::new(),
            noncombat_last_turn: 0,
            lost_life_last_turn: 0,
            creature_entered_last_turn: 0,
            entered_this_turn: Vec::new(),
            damaged_by_this_turn: Vec::new(),
            combat_damaged_creature_this_turn: Vec::new(),
            damage_to_players_this_turn: Vec::new(),
            saddled: Vec::new(),
            crewed: Vec::new(),
            phased_out: Vec::new(),
            last_phased: Vec::new(),
            copy_eot_pending: Vec::new(),
            encoded: Vec::new(),
            turn_started_at: 0,
            last_turn_ended_at: Vec::new(),
            x_values: Vec::new(),
            trigger_others: Vec::new(),
            entered_x: Vec::new(),
            reflexive_x: Vec::new(),
            reflexive_moved: Vec::new(),
            batch_kept: Vec::new(),
            stack_batches: Vec::new(),
            pending_granters: Vec::new(),
            granters: Vec::new(),
            ninjutsu: Vec::new(),
            harmonized: Vec::new(),
            hand_exile_picks: Vec::new(),
            phyrexian_life: Vec::new(),
            bargains: Vec::new(),
            divisions: Vec::new(),
            pairs: Vec::new(),
            splices: Vec::new(),
            goads: Vec::new(),
            turn_number: 0,
            resolutions_this_turn: 0,
            next_spell_less: [0; 4],
            next_spell_free: Vec::new(),
            outside_plays: Vec::new(),
            next_uncounterable: 0,
            spell_gains: Vec::new(),
            spell_counters: Vec::new(),
            spell_bloodthirst: Vec::new(),
            turn_spell_changes: Vec::new(),
            mana_spent_this_turn: [0; 4],
            mana_spent_before_cast: [0; 4],
            block_demands: Vec::new(),
            block_bans: Vec::new(),
            no_regen: Vec::new(),
            no_combat_damage: Vec::new(),
            died_this_turn: Vec::new(),
            sacrificed_this_turn: Vec::new(),
            prowl_damage: Vec::new(),
            enter_notes: Vec::new(),
            mayhem_discarded: Vec::new(),
            granted_flashback: Vec::new(),
            granted_flashback_free: Vec::new(),
            granted_graveyard_cast: Vec::new(),
            granted_harmonize: Vec::new(),
            granted_embalm: Vec::new(),
            cast_this_turn: smallvec::SmallVec::new(),
            cast_this_game: Vec::new(),
            cast_as: Vec::new(),
            turn_log: crate::state::TurnLog::default(),
            desig: crate::state::Designations::default(),
            exile_casts: None,
            suspended_count: 0,
            graveyard_trigger_cards: 0,
            graveyard_static_cards: 0,
            exile_works_cards: 0,
            dredge_cards: 0,
            pick_cost_cards: 0,
            enters_choice_cards: 0,
            own_graveyard_replacers: 0,
            shield_counters: false,
            trigger_counters: false,
            prepared_ever: 0,
            spells_last_turn: [0; 4],
            active_player: starting_player,
            starting_player,
            step: Step::Untap,
            priority: starting_player,
            consecutive_passes: 0,
            players: lives
                .iter()
                .map(|life| PlayerState {
                    life: *life,
                    sideboard: Vec::new(),
                    outside: Vec::new(),
                    library: Vec::new(),
                    hand: Vec::new(),
                    graveyard: Vec::new(),
                    exile: Vec::new(),
                    mana_pool: crate::mana::ManaPool::default(),
                    poison: 0,
                    energy: 0,
                    adventures_in_exile: 0,
                    exile_cast_cards: 0,
                    lands_played_this_turn: 0,
                    turns_begun: 0,
                    began_extra_turn: false,
                    extra_land_plays: 0,
                    flashback_in_graveyard: 0,
                    max_hand_size: 7,
                    no_max_hand_until: 0,
                    first_spell: None,
                    drew_from_empty_library: false,
                    lost: None,
                    mulligans_taken: 0,
                    skip_draw: 0,
                    skip_combat: 0,
                    skip_creature_untap: 0,
                    skip_untap: 0,
                    skip_turns: 0,
                    skip_combat_this_turn: 0,
                    combat_mana: 0,
                    turn_mana: crate::mana::ManaPool::default(),
                    keep_red_turn: false,
                })
                .collect(),
            objects: SlotMap::with_key(),
            battlefield: Vec::new(),
            stack: Vec::new(),
            combat: None,
            effects: Vec::new(),
            replacements: Vec::new(),
            rules: Vec::new(),
            player_rules: Vec::new(),
            cast_bans: Vec::new(),
            cast_caps: Vec::new(),
            name_rules: Vec::new(),
            player_control: Vec::new(),
            hand_only_casts: Vec::new(),
            attacked_this_turn: Vec::new(),
            attack_bans: Vec::new(),
            untargetable: Vec::new(),
            player_grants: Vec::new(),
            loyalty_any_time: Vec::new(),
            loyalty_twice: Vec::new(),
            loyalty_again: Vec::new(),
            replacement_sources: 0,
            drawn_before_draw_step: 0,
            control_sources: 0,
            control_effects: 0,
            entered_under: Vec::new(),
            spell_colors: Vec::new(),
            control_dirty: false,
            legendary_count: 0,
            renamed: false,
            token_copy_sources: 0,
            cant_sac_sources: 0,
            activated_sources: 0,
            life_cda_sources: 0,
            tap_static_sources: 0,
            cost_change_sources: 0,
            restricted_mana_sources: 0,
            restricted_pool: Vec::new(),
            spent_riders: Vec::new(),
            spent_uncounterable: false,
            uncounterable_spells: Vec::new(),
            mana_trigger_sources: 0,
            eot_mana_triggers: 0,
            tapped_produced: crate::mana::ManaPool::default(),
            turn_static_sources: 0,
            state_trigger_sources: 0,
            mark_sources: 0,
            banding_sources: 0,
            attack_rule_sources: 0,
            grant_sources: 0,
            trigger_grant_sources: 0,
            eot_grants: 0,
            lasting_grants: 0,
            lasting: None,
            linked_durations: 0,
            combat_durations: 0,
            undone_cast: None,
            exile_abilities: Vec::new(),
            face_down_count: 0,
            turned_face_down: Vec::new(),
            room_count: 0,
            top_play_sources: 0,
            top_static_sources: 0,
            zone_type_sources: 0,
            type_static_sources: 0,
            exile_static_sources: 0,
            library_static_sources: 0,
            counter_play_sources: 0,
            exile_on_resolve: Vec::new(),
            top_grants: Vec::new(),
            grave_turn_grants: Vec::new(),
            grave_cast_spells: Vec::new(),
            starting_life: 20,
            foreign_activated_sources: 0,
            mana_from_watchers: 0,
            granted_once_sources: 0,
            cast_sources: Vec::new(),
            spell_grants: Vec::new(),
            saga_count: 0,
            player_static_sources: 0,
            granted_player_statics: 0,
            granted_state_triggers: 0,
            mid: crate::state::MidDecision::default(),
            lki: std::collections::HashMap::default(),
            this_way: None,
            paid_costs: Vec::new(),
            craft_exiled: Vec::new(),
            exile_cast_costs: Vec::new(),
            linked_exiles: Vec::new(),
            delve_exiled: Vec::new(),
            melded: Vec::new(),
            merged: Vec::new(),
            temp_copies: Vec::new(),
            linking: None,
            spent_mana: Vec::new(),
            convoked: Vec::new(),
            cost_moved_source: Vec::new(),
            spending: None,
            spent_watchers: 0,
            valiant_watchers: 0,
            object_first_watchers: 0,
            player_target_watchers: 0,
            counter_deniers: 0,
            entering_chosen: None,
            unattached_from: Vec::new(),
            watch_chosen: None,
            object_events: Vec::new(),
            targeted_by_controller: Vec::new(),
            pending_triggers: Vec::new(),
            delayed_triggers: Vec::new(),
            chosen_links: Vec::new(),
            paradigms: Vec::new(),
            epics: Vec::new(),
            trigger_sources: 0,
            lookback: None,
            rng,
            next_timestamp: 1,
            batch_from: 0,
            failed_batches: Vec::new(),
            flow: Flow::BeginStep,
            cleanup_repeat: false,
            end_turn: false,
            extra_turns: Vec::new(),
            no_powerup_extra: Vec::new(),
            no_powerup_turn: false,
            extra_turn_now: false,
            effect_controller: None,
            resume_player: None,
            extra_phases: Vec::new(),
            pending_combat_attackers: None,
            combat_attackers: None,
            resume_step: None,
            combats_this_turn: 0,
            end_steps_this_turn: 0,
            upkeeps_this_turn: 0,
            declaring_attackers: false,
            first_block_event: false,
            coins_heads: 0,
            extra_steps: Vec::new(),
            upkeep_phase: false,
            result: None,
            log: Vec::new(),
            logging,
            cache: crate::state::DerivedCache::default(),
            mana_cache: std::cell::RefCell::new(Default::default()),
            tap_epoch: [0; 2],
            spare_options: Vec::new(),
        }
    }

    // ----- the main loop -------------------------------------------------------

    /// A copy of `flow` to match on. The common steps carry no data and
    /// are made in place; the rest go through the derived `clone` (an
    /// out-of-line match over every variant, 2% of a game when it took
    /// them all).
    #[inline]
    fn flow_now(&self) -> Flow {
        match self.flow {
            Flow::Priority => Flow::Priority,
            Flow::BeginStep => Flow::BeginStep,
            Flow::EndStep => Flow::EndStep,
            _ => self.flow.clone(),
        }
    }

    /// Advance until a decision is needed or the game ends.
    #[allow(clippy::too_many_lines)] // one arm per `Flow` variant
    fn run(&mut self) -> StepResult {
        loop {
            // A decision was needed in the middle of an event: stop here;
            // the `Engine` rolls back and asks (see `Engine::advance`).
            if self.mid.pending.is_some() {
                return StepResult::Decision(self.mid.pending.clone().expect("checked"));
            }
            if let Some(result) = self.check_game_over() {
                return StepResult::Over(result);
            }
            match self.flow_now() {
                Flow::GameOver => {
                    return StepResult::Over(self.result.unwrap_or(GameResult::Draw));
                }
                Flow::Mulligan { current, .. } => {
                    let mut options = vec![Choice::Keep];
                    if self.player(current).mulligans_taken < MAX_MULLIGANS {
                        options.push(Choice::Mulligan);
                    }
                    return StepResult::Decision(Decision {
                        player: current,
                        kind: DecisionKind::Mulligan,
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::Bottoming { current, remaining } => {
                    if remaining == 0 || self.player(current).hand.is_empty() {
                        let bottomed = self.player(current).mulligans_taken;
                        self.emit(Event::HandKept {
                            player: current,
                            bottomed,
                        });
                        let next = self.next_player(current);
                        if next == self.starting_player {
                            self.flow = Flow::OpeningHand { asked: Vec::new() };
                        } else {
                            self.flow = Flow::Bottoming {
                                current: next,
                                remaining: self.player(next).mulligans_taken,
                            };
                        }
                        continue;
                    }
                    let options = self
                        .player(current)
                        .hand
                        .iter()
                        .map(|id| Choice::Bottom(*id))
                        .collect();
                    return StepResult::Decision(Decision {
                        player: current,
                        kind: DecisionKind::Bottom,
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::OpeningHand { asked } => {
                    // CR 103.6a: after mulligans, starting with the starting
                    // player, each player may put cards with such an
                    // ability from their opening hand onto the battlefield.
                    if let Some((player, card)) = self.next_opening_hand_card(&asked) {
                        return StepResult::Decision(Decision {
                            player,
                            kind: DecisionKind::YouMay {
                                def: self.objects[card].def,
                            },
                            options: vec![Choice::Accept, Choice::Decline],
                            labels: Vec::new(),
                        });
                    }
                    if self.turn_number == 0 {
                        self.begin_game();
                    } else {
                        // A set-up position: play begins at its step.
                        self.flow = Flow::BeginStep;
                    }
                }
                Flow::ChoosingUntap { asked, keep } => {
                    let active = self.active_player;
                    if let Some(id) = self.next_may_not_untap(active, &asked, &keep) {
                        // "Unscripted" (the first option) untaps it.
                        return StepResult::Decision(Decision {
                            player: active,
                            kind: DecisionKind::YouMay {
                                def: self.objects[id].def,
                            },
                            options: vec![Choice::Decline, Choice::Accept],
                            labels: Vec::new(),
                        });
                    }
                    self.finish_untap(active, &asked, &keep);
                }
                Flow::BeginStep => self.begin_step(),
                Flow::Priority => {
                    // Spells cast while an effect resolved ("you may cast
                    // it without paying its mana cost") are cast now,
                    // before anything else happens.
                    if let Some((p, card, alt)) =
                        self.exile_casts.as_mut().and_then(|e| e.pending.pop())
                    {
                        // From exile, the hand (Mad Wizard's Lair), a
                        // graveyard (The Dawning Archaic), or the top of a
                        // library looked at (Planetarium of Wan Shi Tong).
                        if self.objects.get(card).is_some_and(|o| {
                            matches!(
                                o.zone,
                                Zone::Exile | Zone::Hand | Zone::Graveyard | Zone::Library
                            )
                        }) && !self.cast_forbidden(p)
                        {
                            // CR 712.11a: cast transformed, back face up.
                            let face = self.exile_casts.as_mut().and_then(|e| {
                                let i = e.transformed.iter().position(|(c, _)| *c == card)?;
                                Some(e.transformed.swap_remove(i).1)
                            });
                            // Several paid for at once ("You may cast any
                            // number of the copies.", The Tale of Tamiyo):
                            // one cast first may have spent the mana the
                            // next needed; that one can't be cast now.
                            // Not cast, a copy of a card ceases to exist
                            // (CR 707.12).
                            let def = face.unwrap_or(self.objects[card].def);
                            // Targets are judged again as it is cast: a
                            // free spell from discover could target the
                            // triggered ability still resolving when it was
                            // offered (Return the Favor off Chimil, the
                            // Inner Sun), gone by now (CR 601.2c).
                            if (alt == crate::state::AltCast::None
                                || self.pool.get(def).modes().is_some())
                                && !self.exile_castable_as(p, card, alt, def)
                            {
                                if self.objects[card].cast.copy() {
                                    self.remove_from_game(card);
                                }
                                continue;
                            }
                            self.begin_way(
                                p,
                                cast_way::CastWay {
                                    face,
                                    ..cast_way::CastWay::new(card, alt)
                                },
                            );
                        }
                        // The effect's rider went with the cast
                        // (`begin_way` kept it for the payment).
                        if let Some(e) = self.exile_casts.as_mut()
                            && !e.effect_riders.is_empty()
                        {
                            e.effect_riders.retain(|r| r.1 != card);
                        }
                        continue;
                    }
                    if self.sba_loop() {
                        continue; // game-over check first, then re-enter
                    }
                    // "The next time one or more ... enter this turn": used
                    // up by the event it applied to.
                    if !self.replacements.is_empty()
                        && self
                            .replacements
                            .iter()
                            .any(|e| e.next_batch && e.remaining == 0)
                    {
                        self.replacements
                            .retain(|e| !(e.next_batch && e.remaining == 0));
                    }
                    // CR 603.8: state triggers check as a player would
                    // receive priority.
                    if self.state_trigger_sources > 0 {
                        self.check_state_triggers();
                    }
                    // CR 603.3, 117.5: triggered abilities go on the stack
                    // before priority; then the SBA check repeats.
                    if self.put_triggers_on_stack() {
                        continue;
                    }
                    let player = self.priority;
                    let spare = std::mem::take(&mut self.spare_options);
                    let options = self.priority_options(player, spare);
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::PriorityAction,
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingAdditional { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    let options = self.additional_cost_options(spell);
                    match options.as_slice() {
                        [] => {
                            // Neither can be paid any more: the cast is
                            // undone (CR 726).
                            self.undo_cast(spell, false);
                        }
                        [Choice::Mode(i)] => {
                            self.objects[spell].cast.set_other_cost(*i == 1);
                            self.flow = self.after_additional(spell);
                        }
                        _ => {
                            return StepResult::Decision(Decision {
                                player,
                                kind: DecisionKind::ChooseAdditionalCost { spell },
                                options,
                                labels: Vec::new(),
                            });
                        }
                    }
                }
                Flow::Suspending { card } => {
                    let player = self.objects[card].owner;
                    let options = match self.pool.get(self.objects[card].def).suspend.as_deref() {
                        Some((_, cost)) => self.suspend_x_options(player, cost),
                        None => Vec::new(),
                    };
                    if options.is_empty() {
                        self.flow = Flow::Priority;
                        continue;
                    }
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::ChooseX { spell: card },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::TurningFaceUp { obj } => {
                    // The card discarded or permanent returned for a
                    // morph cost (CR 702.37e, 116.2b).
                    let Some(cost) = self.face_up_cost(obj) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = self.objects[obj].controller;
                    let (kind, options): (DecisionKind, Vec<Choice>) = if cost.mana.has_x() {
                        // X in the cost (CR 107.3): no other choice joins it.
                        (
                            DecisionKind::ChooseX { spell: obj },
                            self.face_up_x_options(player, &cost),
                        )
                    } else if cost.discard > 0 {
                        (
                            DecisionKind::ChooseDiscardCost { spell: obj },
                            self.discard_candidates(player, cost.discard_filter.as_ref(), obj)
                                .into_iter()
                                .map(|id| Choice::Discard {
                                    card: id,
                                    def: self.objects[id].def,
                                })
                                .collect(),
                        )
                    } else {
                        let Some(SacCost::Filter(f)) = &cost.sacrifice else {
                            unreachable!("a morph cost choosing nothing");
                        };
                        (
                            DecisionKind::ChooseSacrifice { spell: obj },
                            self.sacrifice_candidates(player, f, obj)
                                .into_iter()
                                .map(Choice::Sacrifice)
                                .collect(),
                        )
                    };
                    if options.is_empty() {
                        self.flow = Flow::Priority;
                        continue;
                    }
                    return StepResult::Decision(Decision {
                        player,
                        kind,
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingKicker { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    let mut options = self.linked_cost_options(spell);
                    // "If this spell was kicked, instead ... target ...":
                    // without targets for the spell unkicked, it must be
                    // kicked (CR 601.2c).
                    let def = self.pool.get(obj.def);
                    if def.kicked_drops.is_some()
                        && options.contains(&Choice::Accept)
                        && !self.targets_available(player, def.unkicked_cast_targets(), Some(spell))
                    {
                        options.retain(|c| *c == Choice::Accept);
                    }
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::Kicker { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingBuyback { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    // "Buyback—Sacrifice a land.": the land, or declining.
                    let def = self.pool.get(obj.def);
                    let options = match def.buyback_sacrifice.as_deref() {
                        Some(f) => self
                            .sacrifice_candidates(player, f, spell)
                            .into_iter()
                            .map(Choice::Sacrifice)
                            .chain(std::iter::once(Choice::Decline))
                            .collect(),
                        None => vec![Choice::Accept, Choice::Decline],
                    };
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::Buyback { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingOffspring { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::Offspring { spell },
                        options: vec![Choice::Accept, Choice::Decline],
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingMultikicker { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    // Two kickers (CR 702.33f): which were paid, as a kick
                    // count (1 the first, 2 the second, 3 both).
                    let two = self.kicker2_options(spell);
                    let options = if two.is_empty() {
                        (0..=self.multikicker_max(spell)).map(Choice::X).collect()
                    } else {
                        two.into_iter().map(Choice::X).collect()
                    };
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::Multikicker { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingReplicate { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    let options = (0..=self.replicate_max(spell)).map(Choice::X).collect();
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::Replicate { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingBargain { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    let mut options: Vec<Choice> = self
                        .bargain_candidates(player)
                        .into_iter()
                        .map(Choice::Sacrifice)
                        .collect();
                    // Not bargaining may cost more ("costs {2} less to
                    // cast if it's bargained"): only if still payable.
                    if self.spell_payable(player, spell, &self.spell_requirements(spell, 0)) {
                        options.push(Choice::Decline);
                    }
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::Bargain { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingCasualty { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    let n = self.spell_casualty(spell);
                    let mut options: Vec<Choice> = self
                        .casualty_candidates(player, n)
                        .into_iter()
                        .map(Choice::Sacrifice)
                        .collect();
                    options.push(Choice::Decline);
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::Casualty { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingGift { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    // "If the gift was promised, instead ... target ...":
                    // without targets for the spell unpromised, the gift
                    // must be promised (CR 601.2c, 702.174m).
                    let def = self.pool.get(obj.def);
                    let unpromised = def.kicked_drops.is_none()
                        || self.targets_available(
                            obj.controller,
                            def.unkicked_cast_targets(),
                            Some(spell),
                        );
                    let mut options = vec![Choice::Accept];
                    if unpromised {
                        options.push(Choice::Decline);
                    }
                    return StepResult::Decision(Decision {
                        player: obj.controller,
                        kind: DecisionKind::Gift { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingTeamwork { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    // "If this spell was cast using teamwork, instead ...
                    // target ...": without targets for the spell cast
                    // without it, teamwork must be used (CR 601.2c).
                    let def = self.pool.get(obj.def);
                    let without = def.kicked_drops.is_none()
                        || self.targets_available(
                            obj.controller,
                            def.unkicked_cast_targets(),
                            Some(spell),
                        );
                    let mut options = vec![Choice::Accept];
                    if without {
                        options.push(Choice::Decline);
                    }
                    // "If this spell was cast using teamwork, choose both
                    // instead" (CR 700.2): the modes chose it.
                    match self.linked_cost_answer(spell) {
                        Some(true) => options = vec![Choice::Accept],
                        Some(false) => options = vec![Choice::Decline],
                        None => {}
                    }
                    return StepResult::Decision(Decision {
                        player: obj.controller,
                        kind: DecisionKind::Teamwork { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingOptionalCost { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let mut options = self.linked_cost_options(spell);
                    // The offer counted "this spell costs {2} less if
                    // evidence was collected" (Bite Down on Crime) as it
                    // would be paid: declining is offered only when the
                    // full cost can still be paid (CR 601.2f).
                    if options.len() > 1 && !self.unpaid_optional_payable(spell) {
                        options.retain(|c| *c == Choice::Accept);
                    }
                    return StepResult::Decision(Decision {
                        player: obj.controller,
                        kind: DecisionKind::OptionalCost { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingConspire { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    return StepResult::Decision(Decision {
                        player: obj.controller,
                        kind: DecisionKind::Conspire { spell },
                        options: vec![Choice::Accept, Choice::Decline],
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingPhyrexian {
                    spell, sacrifice, ..
                } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    let options = self
                        .phyrexian_options(spell, sacrifice)
                        .into_iter()
                        .map(Choice::X)
                        .collect();
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::PhyrexianLife { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingSplice { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    let mut options: Vec<Choice> = self
                        .splice_candidates(spell)
                        .into_iter()
                        .map(|id| Choice::Discard {
                            card: id,
                            def: self.objects[id].def,
                        })
                        .collect();
                    if options.is_empty() {
                        self.flow = self.after_splice(spell);
                        continue;
                    }
                    options.push(Choice::Done);
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::Splice { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                // "you may exile any number of white cards from your hand":
                // done (none) first, then each card that could be chosen.
                Flow::ChoosingHandExile { spell } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    let cands = self.hand_exile_candidates(spell);
                    if cands.is_empty() {
                        self.flow = self.after_hand_exile(spell);
                        continue;
                    }
                    let mut options = vec![Choice::Done];
                    options.extend(cands.into_iter().map(|id| Choice::Discard {
                        card: id,
                        def: self.objects[id].def,
                    }));
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::ChooseCard,
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingX { spell, discard, .. } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let player = obj.controller;
                    let is_ability = obj.kind == ObjKind::Ability;
                    let mut options = self.x_options(spell);
                    // "{X}, Discard a card with mana value X" (Knollspine
                    // Invocation): X is the discarded card's mana value.
                    if let Some(card) = discard
                        && let Some(a) = obj.ability
                        && let crate::card::AbilityDef::Activated(ab) = self.pool.ability(a.ability)
                        && ab
                            .cost
                            .discard_filter
                            .as_ref()
                            .is_some_and(|f| f.status.mana_value_x)
                        && let Some(c) = self.objects.get(card)
                    {
                        let mv = self.mana_value(c);
                        options.retain(|o| *o == Choice::X(mv));
                    }
                    if options.is_empty() {
                        // No affordable X has a target its mana value fits
                        // ("with mana value X"): the cast or activation is
                        // undone (CR 726).
                        self.undo_cast(spell, is_ability);
                        continue;
                    }
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::ChooseX { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::Casting {
                    spell,
                    next_target,
                    sacrifice,
                    discard,
                } => {
                    let Some(obj) = self.objects.get(spell) else {
                        self.flow = Flow::Priority;
                        continue;
                    };
                    let (caster, def) = (obj.controller, obj.def);
                    let is_ability = obj.kind == ObjKind::Ability;
                    let specs: Vec<TargetSpec> = self.targets_of(spell).to_vec();
                    if next_target >= specs.len() {
                        // CR 601.2d: a division is announced with the
                        // targets.
                        if let Some(d) = self.division_decision(spell) {
                            return StepResult::Decision(d);
                        }
                        if is_ability {
                            // Targets chosen: an activated ability pays its
                            // costs; a triggered one is already on the stack.
                            self.finish_ability_targets(spell, sacrifice, discard);
                            continue;
                        }
                        // CR 601.2h: additional costs that need a choice are
                        // settled after targets, then everything is paid;
                        // an alternative cost's permanent likewise (CR
                        // 118.9).
                        let d = self.pool.get(def);
                        // CR 702.190a: the unblocked attacker sneak returns.
                        if sacrifice.is_none()
                            && self.objects[spell].alt == crate::state::AltCast::Sneak
                        {
                            let options: Vec<Choice> = self
                                .unblocked_attackers(caster)
                                .into_iter()
                                .map(Choice::Sacrifice)
                                .collect();
                            if !options.is_empty() {
                                return StepResult::Decision(Decision {
                                    player: caster,
                                    kind: DecisionKind::ChooseSacrifice { spell },
                                    options,
                                    labels: Vec::new(),
                                });
                            }
                        }
                        // CR 702.188a: the tapped creature web-slinging
                        // returns.
                        if sacrifice.is_none()
                            && self.objects[spell].alt == crate::state::AltCast::WebSlinging
                        {
                            let options: Vec<Choice> = self
                                .web_slinging_returns(caster)
                                .into_iter()
                                .map(Choice::Sacrifice)
                                .collect();
                            if !options.is_empty() {
                                return StepResult::Decision(Decision {
                                    player: caster,
                                    kind: DecisionKind::ChooseSacrifice { spell },
                                    options,
                                    labels: Vec::new(),
                                });
                            }
                        }
                        // CR 702.188a, 118.9: a granted alternative cost's
                        // permanent ("has web-slinging {G}{W}{U}": a tapped
                        // creature to return), chosen like the card's own.
                        let granted_rest =
                            if self.objects[spell].alt == crate::state::AltCast::Granted {
                                self.granted_alt_rest(spell)
                                    .filter(|c| matches!(c.sacrifice, Some(SacCost::Filter(_))))
                            } else {
                                None
                            };
                        let add = match &d.alt_cost {
                            _ if granted_rest.is_some() => granted_rest.as_ref().expect("checked"),
                            Some(alt)
                                if self.objects[spell].alt == crate::state::AltCast::AltCost =>
                            {
                                &alt.cost
                            }
                            _ => self.additional_of(spell),
                        };
                        if sacrifice.is_none()
                            && let Some(SacCost::Filter(f)) = &add.sacrifice
                            && (add.sacrifice_any == 0 || self.x_of(spell) > 0)
                        {
                            // CR 702.48b: offering's sacrifice likewise.
                            let emerge = (self.pool.get(self.objects[spell].def).emerge
                                || self.pool.get(self.objects[spell].card).offering)
                                && self.objects[spell].alt == crate::state::AltCast::AltCost;
                            let options: Vec<Choice> = if add.taps_chosen() {
                                self.tap_first_options(spell, add)
                            } else if emerge {
                                // Only those that leave the rest payable.
                                self.emerge_sacrifices(spell, f)
                            } else {
                                let mut c = self.sacrifice_candidates(caster, f, spell);
                                // "with mana value X": the X chosen.
                                if add.sacrifice_sets_x() {
                                    let x = self.x_of(spell);
                                    c.retain(|s| self.mana_value(&self.objects[*s]) == x);
                                }
                                c
                            }
                            .into_iter()
                            .map(Choice::Sacrifice)
                            .collect();
                            if options.is_empty() {
                                unreachable!("cast offered without a permanent to sacrifice");
                            }
                            return StepResult::Decision(Decision {
                                player: caster,
                                kind: DecisionKind::ChooseSacrifice { spell },
                                options,
                                labels: Vec::new(),
                            });
                        }
                        if discard.is_none()
                            && (add.discard > 0 || (add.discard_x && self.x_of(spell) > 0))
                        {
                            let options: Vec<Choice> = self
                                .discard_candidates(caster, add.discard_filter.as_ref(), spell)
                                .into_iter()
                                .map(|id| Choice::Discard {
                                    card: id,
                                    def: self.objects[id].def,
                                })
                                .collect();
                            if options.is_empty() {
                                unreachable!("cast offered without a card to discard");
                            }
                            return StepResult::Decision(Decision {
                                player: caster,
                                kind: DecisionKind::ChooseDiscardCost { spell },
                                options,
                                labels: Vec::new(),
                            });
                        }
                        self.finish_cast(spell, sacrifice, discard);
                        continue;
                    }
                    // A spell is its own source (protection judges its
                    // colors, CR 702.16b).
                    let source = Some(if is_ability {
                        self.objects[spell].ability.map_or(spell, |a| a.source)
                    } else {
                        spell
                    });
                    let spec = specs[next_target];
                    let optional = matches!(spec, TargetSpec::UpTo(_));
                    let chosen = &self.objects[spell].targets;
                    // A variable group (CR 601.2c) takes targets until its
                    // maximum, and may stop once it has its minimum.
                    let many = match spec {
                        TargetSpec::Many(i) => {
                            let (min, max) = self.many_bounds(spell, i);
                            Some((chosen.len().saturating_sub(next_target), min, max))
                        }
                        _ => None,
                    };
                    // Strive: no more targets than the caster can pay for.
                    let strive_capped = !is_ability
                        && many.is_some_and(|(have, ..)| have >= 1)
                        && self.pool.get(def).strive.is_some()
                        && !self.strive_payable(spell);
                    if strive_capped || many.is_some_and(|(have, _, max)| have >= max) {
                        self.flow = Flow::Casting {
                            spell,
                            next_target: specs.len(),
                            sacrifice,
                            discard,
                        };
                        continue;
                    }
                    // "another target permanent", "up to one other target
                    // artifact": also not one chosen before.
                    let is_other = |s: TargetSpec| match self.pool.base_spec(s) {
                        TargetSpec::OtherCreature
                        | TargetSpec::OtherPermanent
                        | TargetSpec::AnyOther
                        | TargetSpec::AnyOtherHost => true,
                        TargetSpec::Filtered(f) => {
                            self.pool.filter(f).relation == crate::card::Relation::Other
                        }
                        _ => false,
                    };
                    let another = is_other(spec);
                    // "Any number of target enchanted creatures you control
                    // and up to one other target creature you control"
                    // (Graceful Takedown): the optional "other" target is
                    // chosen before the group (`TargetMap::ups`), and the
                    // group can't name it either.
                    let other_before = |s: TargetSpec| {
                        matches!(spec, TargetSpec::Many(_))
                            && matches!(s, TargetSpec::UpTo(_))
                            && is_other(s)
                    };
                    // CR 115.3: one "target" word names different objects
                    // ("two target lands"); a spliced card's targets are
                    // its own words (CR 702.47a).
                    let seg = self
                        .splice_segment(spell, next_target)
                        .max(self.mode_segment(spell, next_target));
                    let mut options: Vec<Choice> = self
                        .legal_targets(caster, spec, source)
                        .into_iter()
                        .filter(|t| {
                            // CR 115.5: an ability can't target itself.
                            *t != Target::Object(spell)
                                && !chosen.iter().enumerate().any(|(i, c)| {
                                    i >= seg
                                        && c == t
                                        && crate::card::spec_for(&specs, i).is_some_and(|s| {
                                            s == spec || another || other_before(s)
                                        })
                                })
                        })
                        .map(Choice::Target)
                        .collect();
                    self.retain_that_player(spell, &specs, spec, &mut options);
                    // An ability's "with mana value X" is judged with the X
                    // announced for it (its source is the permanent).
                    if is_ability
                        && !self.x_values.is_empty()
                        && let Some(x) = self.x_chosen(spell)
                    {
                        options.retain(|c| match c {
                            Choice::Target(t) => {
                                self.is_legal_target_x(caster, spec, *t, source, Some(x))
                            }
                            _ => true,
                        });
                    }
                    // "X target cards from a single graveyard", "up to two
                    // target cards from a single graveyard": the rest come
                    // from the first one's graveyard. A variable group's
                    // first is at its own index; optional targets of one
                    // phrase are consecutive copies of one spec.
                    let first_of_group = match many {
                        Some((have, ..)) if have > 0 => Some(next_target),
                        Some(_) => None,
                        None => (seg..next_target).find(|&i| {
                            specs[i] == spec && chosen.get(i).is_some_and(|t| !t.is_none())
                        }),
                    };
                    if let Some(first) = first_of_group
                        && matches!(
                            self.pool.base_spec(spec),
                            TargetSpec::GraveyardCard {
                                who: crate::card::Who::Any,
                                graveyards: false,
                                ..
                            }
                        )
                        && let Some(Target::Object(first)) =
                            self.objects[spell].targets.get(first).copied()
                    {
                        let owner = self.objects.get(first).map(|o| o.owner);
                        options.retain(|c| match c {
                            Choice::Target(Target::Object(id)) => {
                                self.objects.get(*id).map(|o| o.owner) == owner
                            }
                            _ => true,
                        });
                    }
                    // "up to six target creature cards with different
                    // names" (CR 201.2): only a card named unlike those
                    // already chosen for the group.
                    if let TargetSpec::Many(i) = spec
                        && self.pool.many(i).different_names
                    {
                        let names: Vec<&str> = self.objects[spell]
                            .targets
                            .iter()
                            .skip(next_target)
                            .filter_map(|t| match t {
                                Target::Object(id) => self.objects.get(*id),
                                Target::Player(_) => None,
                            })
                            .map(|o| self.pool.get(o.def).name.as_str())
                            .collect();
                        options.retain(|c| match c {
                            Choice::Target(Target::Object(id)) => {
                                self.objects.get(*id).is_none_or(|o| {
                                    !names.contains(&self.pool.get(o.def).name.as_str())
                                })
                            }
                            _ => true,
                        });
                    }
                    // "up to one target nonland card of each card type
                    // from your graveyard" (Uldaros Theorix): only a card
                    // that, with those already chosen, leaves each a card
                    // type of its own.
                    if let TargetSpec::Many(i) = spec
                        && self.pool.many(i).each_card_type
                    {
                        let types_of = |id: ObjId| {
                            self.characteristics(id).map_or_else(
                                || {
                                    self.objects
                                        .get(id)
                                        .map_or(crate::card::TypeSet::EMPTY, |o| {
                                            self.pool.get(o.def).types
                                        })
                                },
                                |c| c.types,
                            )
                        };
                        let mut sets: Vec<crate::card::TypeSet> = self.objects[spell]
                            .targets
                            .iter()
                            .skip(next_target)
                            .filter_map(|t| match t {
                                Target::Object(id) => Some(types_of(*id)),
                                Target::Player(_) => None,
                            })
                            .collect();
                        options.retain(|c| match c {
                            Choice::Target(Target::Object(id)) => {
                                sets.push(types_of(*id));
                                let ok = crate::card::types_distinct(&sets);
                                sets.pop();
                                ok
                            }
                            _ => true,
                        });
                    }
                    // "For each color, return up to one target card of that
                    // color" (All Suns' Dawn): only a card that, with those
                    // already chosen, leaves each a color of its own.
                    if let TargetSpec::Many(i) = spec
                        && self.pool.many(i).each_color
                    {
                        let colors_of = |id: ObjId| {
                            self.characteristics(id).map_or_else(
                                || {
                                    self.objects
                                        .get(id)
                                        .map_or(crate::mana::ColorSet::default(), |o| {
                                            self.pool.get(o.def).colors()
                                        })
                                },
                                |c| c.colors,
                            )
                        };
                        let mut sets: Vec<crate::mana::ColorSet> = self.objects[spell]
                            .targets
                            .iter()
                            .skip(next_target)
                            .filter_map(|t| match t {
                                Target::Object(id) => Some(colors_of(*id)),
                                Target::Player(_) => None,
                            })
                            .collect();
                        options.retain(|c| match c {
                            Choice::Target(Target::Object(id)) => {
                                sets.push(colors_of(*id));
                                let ok = crate::card::colors_distinct(&sets);
                                sets.pop();
                                ok
                            }
                            _ => true,
                        });
                    }
                    // "up to three target creature cards with total mana
                    // value 3 or less" (CR 601.2c): only a card that keeps
                    // the group's total within the bound.
                    if let TargetSpec::Many(i) = spec
                        && let Some(total) = self.pool.many(i).total_mv
                    {
                        let total = total.eval(self.x_of(spell));
                        let mv = |id: ObjId| self.objects.get(id).map_or(0, |o| self.mana_value(o));
                        let used: u32 = self.objects[spell]
                            .targets
                            .iter()
                            .skip(next_target)
                            .filter_map(|t| match t {
                                Target::Object(id) => Some(mv(*id)),
                                Target::Player(_) => None,
                            })
                            .sum();
                        options.retain(|c| match c {
                            Choice::Target(Target::Object(id)) => used + mv(*id) <= total,
                            _ => true,
                        });
                    }
                    // A cost that depends on the targets: only targets the
                    // caster can still pay for (CR 601.2f comes after
                    // 601.2c, but an unpayable choice would be illegal to
                    // finish).
                    // (A target that costs life, `targeted_life`, too: none
                    // left is an undone cast, not a refill.)
                    let statics = self.pool.target_cost_changes && self.cost_change_sources > 0;
                    let cost_checked = !is_ability
                        && (self.pool.get(def).target_cost.is_some()
                            || self.pool.targeted_life
                            || statics);
                    let later = &specs[(next_target + 1).min(specs.len())..];
                    // (`target_payable` holds for every target of a spell
                    // without a target cost.)
                    if cost_checked && (self.pool.get(def).target_cost.is_some() || statics) {
                        options.retain(|c| {
                            let Choice::Target(t) = c else { return true };
                            self.target_payable(spell, *t, later)
                        });
                    }
                    // "collect evidence X, where X is the total mana value
                    // of the permanents this spell targets": only targets
                    // the graveyard can still pay for.
                    if !is_ability
                        && self.pool.get(def).additional.evidence == crate::card::EVIDENCE_TARGETS
                    {
                        let have: u32 = self
                            .evidence_cards(caster, spell)
                            .iter()
                            .map(|(_, mv)| *mv)
                            .sum();
                        options.retain(|c| match c {
                            Choice::Target(Target::Object(id)) => {
                                self.targets_mana_value(spell, Some(*id)) <= have
                            }
                            _ => true,
                        });
                    }
                    // "Spells your opponents cast that target this creature
                    // cost an additional 3 life to cast.": only with that
                    // much life (CR 119.4). Only a permanent with such an
                    // ability makes a target cost life: with none in play,
                    // no target is asked about.
                    if !is_ability
                        && self.pool.targeted_life
                        && self
                            .battlefield
                            .iter()
                            .any(|id| self.pool.get(self.objects[*id].def).targeted_life)
                    {
                        let life = self.player(caster).life;
                        options.retain(|c| {
                            let Choice::Target(t) = c else { return true };
                            let need = self.targets_life(spell, Some(*t));
                            need == 0 || i64::from(need) <= i64::from(life)
                        });
                    }
                    // An ability whose cost depends on its first target
                    // ("costs {1} less if it targets ...").
                    if next_target == 0
                        && is_ability
                        && let Some(sa) = self.objects[spell].ability
                        && let crate::card::AbilityDef::Activated(ab) =
                            self.pool.ability(sa.ability)
                        && self.target_reduces(ab)
                    {
                        options.retain(|c| {
                            let Choice::Target(t) = c else { return true };
                            self.ability_target_payable(spell, *t)
                        });
                    }
                    // The Flagbearer rule: with none chosen yet, the last
                    // target that could be a Flagbearer must be one if able.
                    let forced = self.flagbearer_rule(caster)
                        && self.force_flagbearer(
                            spell,
                            &specs,
                            next_target,
                            caster,
                            source,
                            &mut options,
                        );
                    // Declining that first target ("up to two target ...")
                    // leaves the cost unchanged: only if that is payable.
                    let decline_ok =
                        !cost_checked || self.target_payable(spell, Target::none(), later);
                    if optional && !forced && decline_ok {
                        if options.is_empty() {
                            // Nothing to choose: declined, and the later
                            // targets are still chosen (CR 601.2c).
                            self.objects[spell].targets.push(Target::none());
                            self.flow = Flow::Casting {
                                spell,
                                next_target: next_target + 1,
                                sacrifice,
                                discard,
                            };
                            continue;
                        }
                        options.push(Choice::Done);
                    }
                    if let Some((have, min, _)) = many
                        && have >= min
                        && !forced
                    {
                        if options.is_empty() {
                            self.flow = Flow::Casting {
                                spell,
                                next_target: specs.len(),
                                sacrifice,
                                discard,
                            };
                            continue;
                        }
                        options.push(Choice::Done);
                    }
                    if options.is_empty() && many.is_none() && !cost_checked {
                        // Checked when offered (`targets_available`); keep
                        // going rather than stall if that ever falls short.
                        options = self
                            .legal_targets(caster, spec, source)
                            .into_iter()
                            .map(Choice::Target)
                            .collect();
                        self.retain_that_player(spell, &specs, spec, &mut options);
                        // Still judged with the ability's X ("tap target
                        // creature with power X or less", Entrancing Lyre):
                        // none fits, and the activation is undone.
                        if is_ability
                            && !self.x_values.is_empty()
                            && let Some(x) = self.x_chosen(spell)
                        {
                            options.retain(|c| match c {
                                Choice::Target(t) => {
                                    self.is_legal_target_x(caster, spec, *t, source, Some(x))
                                }
                                _ => true,
                            });
                        }
                    }
                    if options.is_empty() {
                        // Moving the card to the stack changed what is
                        // legal (a power that counts cards in hand): the
                        // cast is undone (CR 726).
                        let _ = def;
                        self.undo_cast(spell, is_ability);
                        continue;
                    }
                    // "any target chosen at random" (Goblin Test Pilot):
                    // no player chooses.
                    if let TargetSpec::Random(_) = spec {
                        let k = rand::Rng::random_range(&mut self.rng, 0..options.len());
                        if let Choice::Target(t) = options[k] {
                            self.objects[spell].targets.push(t);
                        }
                        self.flow = Flow::Casting {
                            spell,
                            next_target: next_target + 1,
                            sacrifice,
                            discard,
                        };
                        continue;
                    }
                    return StepResult::Decision(Decision {
                        player: caster,
                        kind: DecisionKind::ChooseTarget {
                            spell,
                            index: self.objects[spell].targets.len(),
                        },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::DeclareAttackers {
                    chosen,
                    incremental,
                } => {
                    let player = self.active_player;
                    let eligible: Vec<ObjId> = self
                        .eligible_attackers(player)
                        .filter(|id| !chosen.contains(id))
                        .collect();
                    // CR 508.1d: creatures that attack each combat if able.
                    let must: Vec<ObjId> = eligible
                        .iter()
                        .copied()
                        .filter(|id| {
                            self.characteristics(*id)
                                .is_some_and(|c| c.has(Keyword::MustAttack))
                        })
                        .collect();
                    if incremental {
                        // "No more than one creature can attack each
                        // combat." (Silent Arbiter).
                        let full = !chosen.is_empty() && self.one_combatant_limit(false);
                        let mut options: Vec<Choice> = if full {
                            Vec::new()
                        } else if must.is_empty() {
                            eligible
                                .into_iter()
                                .filter(|id| {
                                    self.attack_rule_sources == 0 || {
                                        let mut with = chosen.clone();
                                        with.push(*id);
                                        self.attack_set_affordable(&with)
                                    }
                                })
                                .map(Choice::AddAttacker)
                                .collect()
                        } else {
                            must.iter().copied().map(Choice::AddAttacker).collect()
                        };
                        // CR 506.5: a lone creature that can't attack
                        // alone isn't a declaration to stop at while
                        // another could join it.
                        if full
                            || (must.is_empty()
                                && (options.is_empty() || !self.attacks_alone_illegally(&chosen)))
                        {
                            options.push(Choice::Done);
                        }
                        return StepResult::Decision(Decision {
                            player,
                            kind: DecisionKind::DeclareAttackers,
                            options,
                            labels: Vec::new(),
                        });
                    }
                    if eligible.len() > 10 || (1usize << eligible.len()) > MAX_SET_OPTIONS {
                        self.flow = Flow::DeclareAttackers {
                            chosen,
                            incremental: true,
                        };
                        continue;
                    }
                    // "No more than one creature can attack each combat."
                    // (Silent Arbiter): one of those that must attack does
                    // (CR 508.1d: as many requirements as possible).
                    let one = must.len() > 1 && self.one_combatant_limit(false);
                    let mut options: Vec<Choice> = subsets(&eligible)
                        .into_iter()
                        .filter(|set| {
                            if one {
                                set.len() == 1 && must.contains(&set[0])
                            } else {
                                must.iter().all(|m| set.contains(m))
                            }
                        })
                        .filter(|set| {
                            self.set_legal(set, false) && !self.attacks_alone_illegally(set)
                        })
                        .filter(|set| self.attack_set_affordable(set))
                        .map(Choice::Attackers)
                        .collect();
                    // CR 508.1d: a creature that attacks if able needn't
                    // when a tax would have to be paid for it.
                    if options.is_empty() {
                        options = subsets(&eligible)
                            .into_iter()
                            .filter(|set| {
                                self.set_legal(set, false) && !self.attacks_alone_illegally(set)
                            })
                            .filter(|set| self.attack_set_affordable(set))
                            .map(Choice::Attackers)
                            .collect();
                    }
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::DeclareAttackers,
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::FormBands { band, led } => {
                    if band.is_empty() {
                        match self.band_leader(&led) {
                            Some(l) => {
                                self.flow = Flow::FormBands { band: vec![l], led };
                            }
                            None => self.announce_attackers(),
                        }
                        continue;
                    }
                    let candidates = self.band_candidates(&band);
                    if candidates.is_empty() {
                        self.close_band(band, led);
                        continue;
                    }
                    // `Done` first: unscripted, no band.
                    let mut options = vec![Choice::Done];
                    options.extend(candidates.into_iter().map(Choice::AddAttacker));
                    return StepResult::Decision(Decision {
                        player: self.active_player,
                        kind: DecisionKind::FormBand { leader: band[0] },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::AttackTargets { chosen, remaining } => {
                    let Some(attacker) = remaining.first().copied() else {
                        self.finish_attackers_with(chosen);
                        continue;
                    };
                    let player = self.active_player;
                    let defender = self.opponent(player);
                    let mut options = vec![Choice::AttackTarget(Target::Player(defender))];
                    // CR 701.15b: a goaded creature attacks a player other
                    // than those who goaded it if able; it can always
                    // attack the defending player unless that player goaded
                    // it, so then only that player.
                    let goaders = self.goaders(attacker);
                    if goaders.is_empty() || goaders.contains(&defender) {
                        options.extend(
                            self.planeswalkers_of(defender)
                                .map(|pw| Choice::AttackTarget(Target::Object(pw))),
                        );
                    }
                    options.extend(
                        self.attackable_battles(defender)
                            .map(|b| Choice::AttackTarget(Target::Object(b))),
                    );
                    // "Creatures with flying can't attack you" (CR 508.1c).
                    // (A goaded creature left nothing to attack keeps
                    // the player, the requirement it can't escape.)
                    if self.player_static_sources > 0
                        && options.iter().any(|c| {
                            matches!(c, Choice::AttackTarget(t) if !self.attack_banned(attacker, *t))
                        })
                    {
                        options.retain(|c| match c {
                            Choice::AttackTarget(t) => !self.attack_banned(attacker, *t),
                            _ => true,
                        });
                    }
                    // "No more than one creature can attack this
                    // planeswalker each combat." (Tomik, Orzhov Lawmage):
                    // one already chosen to attack it leaves it out.
                    if self.player_static_sources > 0 && !chosen.is_empty() {
                        options.retain(|c| match c {
                            Choice::AttackTarget(t @ Target::Object(pw)) => {
                                !(chosen.iter().any(|(_, at)| at == t)
                                    && self.one_attacker_limit(*pw))
                            }
                            _ => true,
                        });
                    }
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::ChooseAttackTarget { attacker },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::DeclareBlockers {
                    chosen,
                    incremental,
                } => {
                    let player = self.opponent(self.active_player);
                    let attackers: Vec<ObjId> = self
                        .combat
                        .as_ref()
                        .map(|c| c.attackers.iter().map(|a| a.id).collect())
                        .unwrap_or_default();
                    let all_blockers: Vec<ObjId> = self.eligible_blockers(player).collect();
                    // CR 509.1c: requirements; usually none.
                    let reqs = self.block_requirements(&attackers, &all_blockers);
                    // Blockers that can still block another attacker, with
                    // how many more (CR 509.1a).
                    let mut blockers = Vec::new();
                    let mut caps = Vec::new();
                    for b in all_blockers {
                        let used = chosen.iter().filter(|(bl, _)| *bl == b).count();
                        let cap = self.block_capacity(b);
                        if used < cap {
                            blockers.push(b);
                            caps.push(cap - used);
                        }
                    }
                    // Per blocker, the attackers it may (still) block.
                    let can_block: Vec<Vec<ObjId>> = blockers
                        .iter()
                        .map(|b| {
                            attackers
                                .iter()
                                .copied()
                                .filter(|a| !chosen.contains(&(*b, *a)) && self.can_block(*b, *a))
                                .collect()
                        })
                        .collect();
                    if incremental {
                        let mut options = Vec::new();
                        // CR 509.1c, greedily: while some block obeys another
                        // requirement, only such blocks are offered and the
                        // declaration can't stop. (Exact for lures and
                        // creatures that block if able; "must be blocked"
                        // shared among blockers is left to the player.)
                        let mut improving = Vec::new();
                        let obeyed = (!reqs.is_empty()).then(|| reqs.obeyed(&chosen));
                        for (b, attackers_for_b) in blockers.iter().zip(&can_block) {
                            for a in attackers_for_b {
                                let mut trial = chosen.clone();
                                trial.push((*b, *a));
                                if self.block_set_completable(&trial, &blockers, &can_block) {
                                    let choice = Choice::AddBlock {
                                        blocker: *b,
                                        attacker: *a,
                                    };
                                    if obeyed.is_some_and(|n| reqs.obeyed(&trial) > n) {
                                        improving.push(choice.clone());
                                    }
                                    options.push(choice);
                                }
                            }
                        }
                        if !improving.is_empty() {
                            options = improving;
                        } else if self.block_set_legal(&chosen) {
                            options.push(Choice::Done);
                        }
                        if options.is_empty() {
                            // Painted into a corner (menace); drop illegal blocks and finish.
                            let fixed: Vec<(ObjId, ObjId)> = chosen
                                .iter()
                                .copied()
                                .filter(|(_, a)| {
                                    chosen.iter().filter(|(_, a2)| a2 == a).count()
                                        >= self.min_blockers(*a)
                                })
                                .collect();
                            self.finish_blocks(fixed);
                            continue;
                        }
                        return StepResult::Decision(Decision {
                            player,
                            kind: DecisionKind::DeclareBlockers,
                            options,
                            labels: Vec::new(),
                        });
                    }
                    // Saturating: with many blockers the product overflows
                    // and would wrap to a small number.
                    let combos: usize = can_block.iter().zip(&caps).fold(1usize, |n, (v, cap)| {
                        n.saturating_mul(block_choices(v.len(), *cap))
                    });
                    if combos > MAX_SET_OPTIONS {
                        self.flow = Flow::DeclareBlockers {
                            chosen,
                            incremental: true,
                        };
                        continue;
                    }
                    let mut sets: Vec<Vec<(ObjId, ObjId)>> =
                        block_assignments(&blockers, &can_block, &caps)
                            .into_iter()
                            .filter(|s| self.block_set_legal(s))
                            .collect();
                    if !reqs.is_empty() {
                        // CR 509.1c: only declarations obeying the most
                        // requirements any restriction-abiding one can.
                        sets.retain(|s| !self.blocks_alone_illegally(s));
                        let best = sets.iter().map(|s| reqs.obeyed(s)).max().unwrap_or(0);
                        sets.retain(|s| reqs.obeyed(s) == best);
                    }
                    if sets.is_empty() {
                        unreachable!("no legal block declaration");
                    }
                    let options = sets.into_iter().map(Choice::Blocks).collect();
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::DeclareBlockers,
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::AssignDamage { queue, assigned } => {
                    let Some(attacker) = queue.first().copied() else {
                        self.deal_combat_damage(assigned);
                        continue;
                    };
                    let player = self.damage_assigner(attacker);
                    let options: Vec<Choice> = self
                        .damage_divisions(attacker)
                        .into_iter()
                        .map(Choice::Division)
                        .collect();
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::AssignCombatDamage { attacker },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::Discarding => {
                    let p = self.active_player;
                    let max = self.max_hand_size(p);
                    let ps = self.player(p);
                    if ps.hand.len() <= max {
                        self.finish_cleanup();
                        continue;
                    }
                    let options = ps
                        .hand
                        .iter()
                        .map(|id| Choice::Discard {
                            card: *id,
                            def: self.objects[*id].def,
                        })
                        .collect();
                    return StepResult::Decision(Decision {
                        player: p,
                        kind: DecisionKind::Discard,
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::OrderTriggers { player } => {
                    let mine = self.triggers_of(player);
                    if mine.len() <= 1 {
                        // Nothing left to order.
                        self.flow = Flow::Priority;
                        continue;
                    }
                    let options: Vec<Choice> = mine.into_iter().map(Choice::Trigger).collect();
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::OrderTriggers,
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::ChoosingMode { spell, .. } => {
                    let player = self.objects[spell].controller;
                    let options = self.mode_options(spell);
                    if options.is_empty() {
                        unreachable!("modal cast offered without a mode with targets");
                    }
                    return StepResult::Decision(Decision {
                        player,
                        kind: DecisionKind::ChooseMode { spell },
                        options,
                        labels: Vec::new(),
                    });
                }
                Flow::EndStep => self.end_step(),
            }
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per (`Flow`, `Choice`) pair
    fn apply_choice(&mut self, player: PlayerId, choice: Choice) {
        match (self.flow_now(), choice) {
            (
                Flow::Mulligan {
                    mut kept,
                    mut mulled,
                    mut decided,
                    current,
                },
                c @ (Choice::Keep | Choice::Mulligan),
            ) => {
                debug_assert_eq!(current, player);
                let i = current.index();
                decided[i] = true;
                if c == Choice::Keep {
                    kept[i] = true;
                } else {
                    mulled[i] = true;
                }
                // Next undecided player this round, in turn order.
                let mut next = self.next_player(current);
                let mut found = None;
                for _ in 0..self.num_players() {
                    if !kept[next.index()] && !decided[next.index()] {
                        found = Some(next);
                        break;
                    }
                    next = self.next_player(next);
                }
                if let Some(next) = found {
                    self.flow = Flow::Mulligan {
                        kept,
                        mulled,
                        decided,
                        current: next,
                    };
                    return;
                }
                // Round over: everyone who mulliganed does so simultaneously.
                for (i, _) in mulled.iter().enumerate().filter(|(_, m)| **m) {
                    {
                        let p = PlayerId(u8::try_from(i).unwrap_or(0));
                        let hand = std::mem::take(&mut self.player_mut(p).hand);
                        for id in hand {
                            self.player_mut(p).hand.push(id);
                            self.move_object(id, Zone::Library, true);
                        }
                        self.shuffle_library(p);
                        for _ in 0..7 {
                            self.draw(p);
                        }
                        self.player_mut(p).mulligans_taken += 1;
                        let count = self.player(p).mulligans_taken;
                        self.emit(Event::MulliganTaken { player: p, count });
                    }
                }
                if kept.iter().all(|k| *k) {
                    let s = self.starting_player;
                    self.flow = Flow::Bottoming {
                        current: s,
                        remaining: self.player(s).mulligans_taken,
                    };
                } else {
                    let mut first = self.starting_player;
                    while kept[first.index()] {
                        first = self.next_player(first);
                    }
                    self.flow = Flow::Mulligan {
                        kept,
                        mulled: [false; 2],
                        decided: [false; 2],
                        current: first,
                    };
                }
            }
            // "You may choose not to untap this creature": `Accept` keeps it
            // tapped.
            (
                Flow::ChoosingUntap {
                    mut asked,
                    mut keep,
                },
                c @ (Choice::Accept | Choice::Decline),
            ) => {
                if let Some(id) = self.next_may_not_untap(self.active_player, &asked, &keep) {
                    asked.push(id);
                    if c == Choice::Accept {
                        keep.push(id);
                    }
                }
                self.flow = Flow::ChoosingUntap { asked, keep };
            }
            (Flow::OpeningHand { mut asked }, c @ (Choice::Accept | Choice::Decline)) => {
                if let Some((p, card)) = self.next_opening_hand_card(&asked) {
                    asked.push(card);
                    let def = self.objects[card].def;
                    let reveal = self.pool.get(def).abilities.iter().find_map(|a| match a {
                        crate::card::AbilityDef::OpeningHandReveal(id) => Some(*id),
                        _ => None,
                    });
                    match (c, reveal) {
                        // "You may reveal this card from your opening hand.
                        // If you do, at the beginning of the first upkeep,
                        // ...": revealed, the card leaves a delayed
                        // trigger behind (CR 603.7).
                        (Choice::Accept, Some(ability)) => {
                            self.reveal_in_hand(card);
                            self.delayed_triggers.push(crate::state::DelayedTrigger {
                                controller: p,
                                ability: crate::state::StackAbility {
                                    ability,
                                    source: card,
                                    def,
                                    trigger_obj: None,
                                    trigger_player: None,
                                    trigger_amount: 0,
                                },
                                this_turn: false,
                                forever: false,
                                watch_source: false,
                                turn: self.turn_number,
                                until: crate::state::DelayedUntil::ThisTurn,
                                chosen: crate::state::Chosen::None,
                            });
                        }
                        (Choice::Accept, None) => {
                            self.move_object(card, Zone::Battlefield, true);
                        }
                        _ => {}
                    }
                }
                self.flow = Flow::OpeningHand { asked };
            }
            (Flow::Bottoming { current, remaining }, Choice::Bottom(id)) => {
                self.move_object(id, Zone::Library, false);
                self.flow = Flow::Bottoming {
                    current,
                    remaining: remaining.saturating_sub(1),
                };
            }
            (Flow::Priority, Choice::Pass) => {
                self.emit(Event::Pass { player });
                self.consecutive_passes += 1;
                if usize::from(self.consecutive_passes) >= self.players_in_game().count() {
                    self.consecutive_passes = 0;
                    if self.stack.is_empty() {
                        self.flow = Flow::EndStep;
                    } else {
                        self.resolve_top();
                        self.priority = self.active_player;
                        self.flow = Flow::Priority;
                        if self.end_turn {
                            self.end_turn = false;
                            self.skip_to_cleanup();
                        }
                    }
                } else {
                    self.priority = self.next_player_in_game(player);
                }
            }
            (Flow::Priority, Choice::PlayLand(id)) => {
                self.consecutive_passes = 0;
                // CR 305.1, 110.2a: under the control of the player who
                // played it, even a card they don't own (played from
                // exile).
                let from = self.objects[id].zone;
                if from == Zone::Exile {
                    self.use_one_of(player, id);
                    // "Once during each of your turns, you may play a land
                    // or cast a spell from among the cards exiled with this
                    // permanent" (Hauken's Insight): that permission is used.
                    if !self.linked_exiles.is_empty()
                        && let Some(used) = self.linked_land_once_use(player, id)
                    {
                        self.activated_once.push(used);
                    }
                }
                // "you may play a land ... from your graveyard" (Muldrotha):
                // its land is used, unless "You may play lands from your
                // graveyard." allows it.
                if from == Zone::Graveyard
                    && self.pool.card_grants
                    && self.player_static_sources > 0
                    && !self.lands_from_graveyard(player)
                {
                    self.use_grave_type(player, id);
                    // "Once during each of your turns, you may play a
                    // permanent card ... from your graveyard" (The
                    // Holodeck): that permission is used.
                    self.use_grave_land_once(player, id);
                }
                // CR 400.11a: a land played from outside the game leaves
                // the sideboard (The Holodeck).
                if from == Zone::Command {
                    self.take_from_outside(player, id);
                }
                // "Each land played this way enters tapped." (a
                // permission's rider, CR 614.1c).
                let tapped = from == Zone::Exile
                    && self.exile_casts.as_ref().is_some_and(|e| e.riders)
                    && self.permission_rider(player, id).land_tapped;
                let new = self.put_onto_battlefield_with(
                    id,
                    player,
                    replace::Enter {
                        tapped,
                        ..replace::Enter::default()
                    },
                );
                self.land_played(player, new, from);
            }
            (Flow::Priority, Choice::Unlock { obj, door }) => {
                // CR 709.5e: a special action; the player keeps priority.
                let half = self
                    .pool
                    .get(self.objects[obj].def)
                    .doors
                    .as_deref()
                    .map(|d| d.half(door));
                if let Some(half) = half {
                    let cost = self.pool.get(half).mana_cost.clone();
                    let sources = self.special_sources(player, &cost, true);
                    let req = self.unlock_cost(player, &cost);
                    self.pay_from(player, &req, &sources, None);
                    self.unlock(obj, door);
                }
                self.give_priority(player);
            }
            (Flow::Priority, Choice::TurnFaceUp(id)) => {
                // CR 116.2b: a special action; the player keeps priority.
                if let Some(cost) = self.face_up_cost(id) {
                    // "Morph—Discard a card.", "Morph—Return a Bird you
                    // control to its owner's hand.": the player chooses.
                    // "Disguise {X}{3}{W}": the player chooses X.
                    if cost.discard > 0
                        || matches!(cost.sacrifice, Some(SacCost::Filter(_)))
                        || cost.mana.has_x()
                    {
                        self.flow = Flow::TurningFaceUp { obj: id };
                        return;
                    }
                    self.pay_face_up(player, id, &cost, None, 0);
                }
                self.give_priority(player);
            }
            (Flow::Priority, Choice::CastFace { card, .. })
                if self.objects[card].zone == Zone::Battlefield =>
            {
                self.cast_prepared(player, card);
            }
            (Flow::Priority, Choice::CastFace { card, face })
                if self.land_face(card, face).is_some() =>
            {
                // CR 712.12: a modal double-faced card played as its back
                // face enters with that face up.
                self.consecutive_passes = 0;
                if let Some(f) = self.land_face(card, face) {
                    self.objects[card].def = f;
                }
                let from = self.objects[card].zone;
                let new = self.move_object(card, Zone::Battlefield, true);
                self.land_played(player, new, from);
            }
            // Every way to cast a card from priority (`cast_way`): one
            // description of it, one way to begin the cast.
            (
                Flow::Priority,
                choice @ (Choice::CastEvoke(_)
                | Choice::CastDash(_)
                | Choice::CastSneak(_)
                | Choice::CastImpending(_)
                | Choice::CastWebSlinging(_)
                | Choice::CastHarmonize { .. }
                | Choice::CastFree(_)
                | Choice::CastWarp(_)
                | Choice::CastBestow(_)
                | Choice::CastMutate(_)
                | Choice::CastOverload(_)
                | Choice::CastAwaken(_)
                | Choice::CastDisturb(_)
                | Choice::CastAlt(_)
                | Choice::CastFaceDown(_)
                | Choice::CastFace { .. }
                | Choice::CastGraveyardWay(_)
                | Choice::Cast(_)),
            ) => {
                self.cast_choice(player, &choice);
            }
            (Flow::Priority, Choice::Suspend(id)) => {
                // CR 702.62a, 116.2f: a special action; the player keeps
                // priority.
                // "Suspend X": the player chooses X first.
                if self
                    .pool
                    .get(self.objects[id].def)
                    .suspend
                    .as_deref()
                    .is_some_and(|s| s.0 == 0)
                {
                    self.flow = Flow::Suspending { card: id };
                    return;
                }
                self.suspend_card(player, id, 0);
                self.give_priority(player);
            }
            (Flow::Priority, Choice::Foretell(id)) => {
                // CR 702.143a, 116.2h: a special action for {2}, which
                // mana restricted to foretelling may pay (CR 106.6).
                let sources = self.foretell_sources(player);
                self.pay_from(
                    player,
                    &self.foretell_cost(player).requirements(0),
                    &sources,
                    None,
                );
                let new = self.move_object(id, Zone::Exile, true);
                self.objects[new].alt = crate::state::AltCast::Foretold;
                self.player_mut(player).adventures_in_exile += 1;
                self.exile_casts
                    .get_or_insert_with(Box::default)
                    .foretold_this_turn
                    .push(new);
                self.queue_foretell_triggers(player);
                self.give_priority(player);
            }
            (Flow::Priority, Choice::Plot(id)) => {
                // CR 702.170a-b: a special action; the player keeps
                // priority.
                let def = self.pool.get(self.objects[id].def);
                // From the top of the library (Fblthp): its plot cost or
                // its mana cost, with no hand's discount.
                if self.objects[id].zone == Zone::Library {
                    if let Some(cost) = self.top_plot_cost(player, id) {
                        self.pay(player, &cost.requirements(0));
                        self.plot(id);
                    }
                } else if let Some(cost) = def.plot.as_deref().cloned() {
                    let req = self.plot_requirements(player, &cost);
                    self.pay(player, &req);
                    self.plot(id);
                }
                self.give_priority(player);
            }
            (
                Flow::ChoosingMode {
                    spell,
                    sacrifice,
                    discard,
                },
                Choice::Mode(i),
            ) => {
                self.objects[spell]
                    .cast
                    .set_mode(u8::try_from(i).unwrap_or(0));
                // Choosing one or more modes is facing a dilemma (the
                // Star Trek set's rule; none chosen is none), once however
                // many modes, whether or not the spell or ability goes on
                // to resolve. A trigger on it waits for the next priority
                // (CR 117.5), so it resolves first.
                if self.modes_chosen_of(spell) > 0 {
                    let p = self.objects[spell].controller;
                    self.log_event(crate::card::TurnEvent::Dilemmas, p, 1);
                    self.emit(Event::FacedDilemma { player: p });
                }
                // "Choose one that hasn't been chosen [this turn]" (CR
                // 700.2): remembered for the source's ability.
                if let Some(a) = self.objects[spell].ability
                    && let Some(once) = self.modes_of(spell).and_then(|m| m.get(i)).map(|m| m.once)
                    && once != crate::card::ModeOnce::Any
                {
                    self.modes_chosen.push((
                        a.source,
                        a.ability,
                        u8::try_from(i).unwrap_or(0),
                        once == crate::card::ModeOnce::ThisTurn,
                    ));
                }
                // An activated ability goes on to X and its mode's targets
                // with what its cost chose (CR 602.2b).
                let activated = self.objects[spell].ability.is_some_and(|a| {
                    matches!(
                        self.pool.ability(a.ability),
                        crate::card::AbilityDef::Activated(_)
                    )
                });
                self.flow = if activated {
                    self.after_activated_mode(spell, sacrifice, discard)
                } else {
                    self.after_mode(spell)
                };
            }
            (
                Flow::ChoosingX {
                    spell,
                    sacrifice,
                    discard,
                },
                Choice::X(x),
            ) => {
                self.x_values.push((spell, x));
                self.flow = Flow::Casting {
                    spell,
                    next_target: 0,
                    sacrifice,
                    discard,
                };
            }
            (Flow::ChoosingAdditional { spell }, Choice::Mode(i)) => {
                self.objects[spell].cast.set_other_cost(i == 1);
                self.flow = self.after_additional(spell);
            }
            (Flow::ChoosingKicker { spell }, Choice::Accept) => {
                self.objects[spell].cast.set_kicked(true);
                self.flow = self.after_kicker(spell);
            }
            (Flow::ChoosingKicker { spell }, Choice::Decline) => {
                self.flow = self.after_kicker(spell);
            }
            (Flow::ChoosingBuyback { spell }, Choice::Accept) => {
                self.objects[spell].cast.set_bought_back(true);
                self.flow = self.after_buyback(spell);
            }
            (Flow::ChoosingBuyback { spell }, Choice::Sacrifice(s)) => {
                self.objects[spell].cast.set_bought_back(true);
                self.bargains.push((spell, s));
                self.flow = self.after_buyback(spell);
            }
            (Flow::ChoosingBuyback { spell }, Choice::Decline) => {
                self.flow = self.after_buyback(spell);
            }
            (Flow::ChoosingOffspring { spell }, Choice::Accept) => {
                self.objects[spell].cast.set_offspring(true);
                self.flow = self.after_offspring(spell);
            }
            (Flow::ChoosingOffspring { spell }, Choice::Decline) => {
                self.flow = self.after_offspring(spell);
            }
            // CR 702.56a: the replicate cost, paid this many times.
            // CR 702.33c: the multikicker cost, paid this many times.
            (Flow::ChoosingMultikicker { spell }, Choice::X(n)) => {
                self.objects[spell].cast.set_kicks(n);
                self.flow = self.after_kicker(spell);
            }
            (Flow::ChoosingReplicate { spell }, Choice::X(n)) => {
                self.objects[spell].cast.set_replicated(n);
                self.flow = self.after_replicate(spell);
            }
            // CR 702.166a: the sacrifice is an additional cost, paid with
            // the others; the spell is bargained from here on, for its
            // cost and text (CR 601.2f).
            (Flow::ChoosingBargain { spell }, Choice::Sacrifice(s)) => {
                self.objects[spell].cast.set_bargained(true);
                self.bargains.push((spell, s));
                self.flow = self.after_bargain(spell);
            }
            (Flow::ChoosingBargain { spell }, Choice::Decline) => {
                self.flow = self.after_bargain(spell);
            }
            // CR 702.153a: the sacrifice is an additional cost, paid with
            // the others (kept with bargain's).
            (Flow::ChoosingCasualty { spell }, Choice::Sacrifice(s)) => {
                self.objects[spell].cast.set_casualty(true);
                self.bargains.push((spell, s));
                self.flow = self.after_casualty(spell);
            }
            (Flow::ChoosingCasualty { spell }, Choice::Decline) => {
                self.flow = self.after_casualty(spell);
            }
            // CR 702.174k: the gift was promised (kept as the kicker flag).
            (Flow::ChoosingGift { spell }, Choice::Accept) => {
                self.objects[spell].cast.set_kicked(true);
                self.flow = self.after_gift(spell);
            }
            (Flow::ChoosingGift { spell }, Choice::Decline) => {
                self.flow = self.after_gift(spell);
            }
            // Teamwork: the creatures are tapped as the costs are paid.
            (Flow::ChoosingTeamwork { spell }, Choice::Accept) => {
                self.objects[spell].cast.set_teamwork(true);
                self.flow = self.after_teamwork(spell);
            }
            (Flow::ChoosingTeamwork { spell }, Choice::Decline) => {
                self.flow = self.after_teamwork(spell);
            }
            // CR 601.2b: the optional additional cost, paid with the others.
            (Flow::ChoosingOptionalCost { spell }, Choice::Accept) => {
                self.objects[spell].cast.set_optional_paid(true);
                self.flow = self.after_optional_cost(spell);
            }
            (Flow::ChoosingOptionalCost { spell }, Choice::Decline) => {
                self.flow = self.after_optional_cost(spell);
            }
            // CR 601.2b: this many Phyrexian symbols are paid with life.
            (
                Flow::ChoosingPhyrexian {
                    spell,
                    sacrifice,
                    discard,
                },
                Choice::X(k),
            ) => {
                self.phyrexian_life
                    .push((spell, u8::try_from(k).unwrap_or(u8::MAX)));
                // An activated ability's cost (CR 602.2b) or a spell's.
                if self
                    .objects
                    .get(spell)
                    .is_some_and(|o| o.kind == ObjKind::Ability)
                {
                    self.finish_activation(spell, sacrifice, discard);
                } else {
                    self.finish_cast(spell, sacrifice, discard);
                }
            }
            // CR 702.78a: the creatures are tapped as the costs are paid.
            (Flow::ChoosingConspire { spell }, Choice::Accept) => {
                self.objects[spell].cast.set_conspired(true);
                self.flow = self.after_conspire(spell);
            }
            (Flow::ChoosingConspire { spell }, Choice::Decline) => {
                self.flow = self.after_conspire(spell);
            }
            // CR 702.47a: the card is revealed and stays in hand; the spell
            // has its effects and targets, its splice cost paid with the
            // spell's (CR 601.2f).
            (Flow::ChoosingSplice { spell }, Choice::Discard { card, def }) => {
                let i = if let Some(i) = self.splices.iter().position(|s| s.spell == spell) {
                    i
                } else {
                    let targets = self.targets_of(spell).to_vec();
                    self.splices.push(crate::state::Spliced {
                        spell,
                        cards: smallvec::SmallVec::new(),
                        targets,
                    });
                    self.splices.len() - 1
                };
                let added = self.pool.get(def).cast_targets().to_vec();
                let s = &mut self.splices[i];
                s.cards.push((card, def));
                s.targets.extend(added);
                self.emit(Event::Revealed { obj: card, def });
            }
            (Flow::ChoosingSplice { spell }, Choice::Done) => {
                self.flow = self.after_splice(spell);
            }
            // CR 601.2b: the card is exiled as the costs are paid; each takes
            // its generic mana off the total cost (CR 601.2f).
            (Flow::ChoosingHandExile { spell }, Choice::Discard { card, .. }) => {
                self.hand_exile_picks.push((spell, card));
            }
            (Flow::ChoosingHandExile { spell }, Choice::Done) => {
                self.flow = self.after_hand_exile(spell);
            }
            (
                Flow::Priority,
                Choice::Activate {
                    source,
                    ability,
                    sacrifice,
                    discard,
                },
            ) => {
                self.activate(player, source, ability, sacrifice, discard);
            }
            (
                Flow::Casting {
                    spell,
                    next_target,
                    sacrifice,
                    discard,
                },
                Choice::Done,
            ) => {
                // A variable group stops (it is the last spec); a declined
                // "up to one" target keeps its slot so the later targets
                // are still chosen (CR 601.2c).
                let many = matches!(
                    self.targets_of(spell).get(next_target),
                    Some(TargetSpec::Many(_)) | None
                );
                if !many {
                    self.objects[spell].targets.push(Target::none());
                }
                self.flow = Flow::Casting {
                    spell,
                    next_target: if many { usize::MAX } else { next_target + 1 },
                    sacrifice,
                    discard,
                };
            }
            (
                Flow::Casting {
                    spell,
                    next_target,
                    sacrifice,
                    discard,
                },
                Choice::Target(t),
            ) => {
                self.objects[spell].targets.push(t);
                // A variable group stays at its spec for more targets.
                let many = matches!(
                    self.targets_of(spell).get(next_target),
                    Some(TargetSpec::Many(_))
                );
                self.flow = Flow::Casting {
                    spell,
                    next_target: next_target + usize::from(!many),
                    sacrifice,
                    discard,
                };
            }
            (Flow::Casting { spell, .. }, Choice::Divide(parts)) => {
                self.divisions.push((spell, parts));
            }
            (
                Flow::Casting {
                    spell,
                    next_target,
                    discard,
                    ..
                },
                Choice::Sacrifice(id),
            ) => {
                self.flow = Flow::Casting {
                    spell,
                    next_target,
                    sacrifice: Some(id),
                    discard,
                };
            }
            (
                Flow::Casting {
                    spell,
                    next_target,
                    sacrifice,
                    ..
                },
                Choice::Discard { card: id, .. },
            ) => {
                self.flow = Flow::Casting {
                    spell,
                    next_target,
                    sacrifice,
                    discard: Some(id),
                };
            }
            (Flow::DeclareAttackers { .. }, Choice::Attackers(set)) => {
                self.finish_attackers(set);
            }
            (
                Flow::DeclareAttackers {
                    mut chosen,
                    incremental,
                },
                Choice::AddAttacker(id),
            ) => {
                chosen.push(id);
                self.flow = Flow::DeclareAttackers {
                    chosen,
                    incremental,
                };
            }
            (Flow::FormBands { mut band, led }, Choice::AddAttacker(id)) => {
                band.push(id);
                self.flow = Flow::FormBands { band, led };
            }
            (Flow::FormBands { band, led }, Choice::Done) => self.close_band(band, led),
            (Flow::DeclareAttackers { chosen, .. }, Choice::Done) => {
                self.finish_attackers(chosen);
            }
            (
                Flow::AttackTargets {
                    mut chosen,
                    mut remaining,
                },
                Choice::AttackTarget(t),
            ) => {
                let attacker = remaining.remove(0);
                chosen.push((attacker, t));
                self.flow = Flow::AttackTargets { chosen, remaining };
            }
            (Flow::DeclareBlockers { .. }, Choice::Blocks(set)) => {
                self.finish_blocks(set);
            }
            (
                Flow::DeclareBlockers {
                    mut chosen,
                    incremental,
                },
                Choice::AddBlock { blocker, attacker },
            ) => {
                chosen.push((blocker, attacker));
                self.flow = Flow::DeclareBlockers {
                    chosen,
                    incremental,
                };
            }
            (Flow::DeclareBlockers { chosen, .. }, Choice::Done) => {
                self.finish_blocks(chosen);
            }
            (
                Flow::AssignDamage {
                    mut queue,
                    mut assigned,
                },
                Choice::Division(div),
            ) => {
                let source = queue.remove(0);
                for (target, amount) in div {
                    assigned.push(DamageAssignment {
                        source,
                        target,
                        amount,
                    });
                }
                self.flow = Flow::AssignDamage { queue, assigned };
            }
            (
                Flow::TurningFaceUp { obj },
                Choice::Sacrifice(pick) | Choice::Discard { card: pick, .. },
            ) => {
                self.flow = Flow::Priority;
                if let Some(cost) = self.face_up_cost(obj) {
                    self.pay_face_up(player, obj, &cost, Some(pick), 0);
                }
                self.give_priority(player);
            }
            (Flow::Suspending { card }, Choice::X(x)) => {
                self.flow = Flow::Priority;
                self.suspend_card(player, card, x);
                self.give_priority(player);
            }
            (Flow::TurningFaceUp { obj }, Choice::X(x)) => {
                self.flow = Flow::Priority;
                if let Some(cost) = self.face_up_cost(obj) {
                    self.pay_face_up(player, obj, &cost, None, x);
                }
                self.give_priority(player);
            }
            (Flow::Discarding, Choice::Discard { card: id, .. }) => {
                self.discard_card(player, id);
            }
            (Flow::OrderTriggers { .. }, Choice::Trigger(i)) => {
                self.put_trigger(i);
            }
            (flow, choice) => unreachable!("choice {choice:?} does not fit flow {flow:?}"),
        }
    }

    /// CR 702.22c: the band being formed is finished; on to the next
    /// leader.
    fn close_band(&mut self, band: Vec<ObjId>, mut led: Vec<ObjId>) {
        led.push(band[0]);
        if band.len() >= 2
            && let Some(c) = self.combat.as_mut()
        {
            c.bands.push(band);
        }
        self.flow = Flow::FormBands {
            band: Vec::new(),
            led,
        };
    }

    /// The players who goaded `creature` (CR 701.15a): by an effect, or
    /// by the static ability of a permanent attached to it ("enchanted
    /// creature is goaded").
    fn goaders(&self, creature: ObjId) -> smallvec::SmallVec<[PlayerId; 2]> {
        let mut out: smallvec::SmallVec<[PlayerId; 2]> = self
            .goads
            .iter()
            .filter(|(g, _)| *g == creature)
            .map(|(_, by)| *by)
            .collect();
        for id in &self.battlefield {
            let o = &self.objects[*id];
            if o.attached_to == Some(creature) && self.pool.get(o.def).goads {
                out.push(o.controller);
            }
        }
        out
    }

    fn after_activated_mode(
        &self,
        spell: ObjId,
        sacrifice: Option<ObjId>,
        discard: Option<ObjId>,
    ) -> Flow {
        let has_x = self.objects[spell].ability.is_some_and(|a| {
            matches!(
                self.pool.ability(a.ability),
                crate::card::AbilityDef::Activated(ab) if ab.cost.mana.has_x()
                    || ab.cost.exile_cards.as_ref().is_some_and(|g| g.x)
            )
        });
        if has_x {
            Flow::ChoosingX {
                spell,
                sacrifice,
                discard,
            }
        } else {
            Flow::Casting {
                spell,
                next_target: 0,
                sacrifice,
                discard,
            }
        }
    }

    fn after_mode(&self, spell: ObjId) -> Flow {
        // A modal triggered ability goes on to its mode's targets.
        if self.objects[spell].kind == ObjKind::Ability {
            return if self.targets_of(spell).is_empty() {
                Flow::Priority
            } else {
                Flow::Casting {
                    spell,
                    next_target: 0,
                    sacrifice: None,
                    discard: None,
                }
            };
        }
        // CR 601.2b: which additional cost, then the kicker, before X.
        if self
            .pool
            .get(self.objects[spell].def)
            .additional_or
            .is_some()
        {
            return Flow::ChoosingAdditional { spell };
        }
        self.after_additional(spell)
    }

    fn after_additional(&self, spell: ObjId) -> Flow {
        // A kicked spell needs the targets only kicking gives it (CR
        // 601.2c).
        let def = self.pool.get(self.objects[spell].def);
        let kicked_targets = def.kicker_targets.is_none_or(|_| {
            let p = self.objects[spell].controller;
            def.spell_ability()
                .is_none_or(|(t, _)| self.targets_available(p, t, Some(spell)))
        }) && (def.kicked_drops.is_none()
            || self.targets_available(
                self.objects[spell].controller,
                def.kicked_cast_targets(),
                Some(spell),
            ));
        if kicked_targets && self.kicker_payable(spell) {
            Flow::ChoosingKicker { spell }
        } else if self.multikicker_max(spell) > 0
            || kicked_targets && self.kicker2_options(spell).len() > 1
        {
            // CR 702.33c: multikicker, payable at least once; CR 702.33f:
            // two kickers, either payable.
            Flow::ChoosingMultikicker { spell }
        } else {
            self.after_kicker(spell)
        }
    }

    /// Accept or decline an optional cost, or only the answer the chosen
    /// modes require (`linked_cost_answer`).
    /// Whether `spell` could still be paid for with its optional
    /// additional cost declined.
    fn unpaid_optional_payable(&self, spell: ObjId) -> bool {
        let p = self.objects[spell].controller;
        let sources = self.spell_sources(spell);
        let req = self.spell_requirements(spell, 0);
        self.payable_tapping(
            p,
            &sources,
            &req,
            None,
            &[],
            Some(ability_mana::PayFor::Spell(spell)),
        )
    }

    fn linked_cost_options(&self, spell: ObjId) -> Vec<Choice> {
        match self.linked_cost_answer(spell) {
            Some(true) => vec![Choice::Accept],
            Some(false) => vec![Choice::Decline],
            None => vec![Choice::Accept, Choice::Decline],
        }
    }

    fn after_kicker(&self, spell: ObjId) -> Flow {
        // CR 702.174a: a gift, with an opponent to promise it to and the
        // targets only a promised gift gives (CR 702.174m).
        let o = &self.objects[spell];
        let def = self.pool.get(o.def);
        if def.gift.is_some() && !o.cast.kicked() {
            let p = o.controller;
            let targets = def.kicker_targets.is_none_or(|_| {
                def.spell_ability()
                    .is_none_or(|(t, _)| self.targets_available(p, t, Some(spell)))
            }) && (def.kicked_drops.is_none()
                || self.targets_available(p, def.kicked_cast_targets(), Some(spell)));
            if targets && self.players_in_game().any(|q| q != p) {
                return Flow::ChoosingGift { spell };
            }
        }
        self.after_gift(spell)
    }

    fn after_gift(&self, spell: ObjId) -> Flow {
        if self.buyback_payable(spell) {
            Flow::ChoosingBuyback { spell }
        } else {
            self.after_buyback(spell)
        }
    }

    fn after_buyback(&self, spell: ObjId) -> Flow {
        if self.offspring_payable(spell) {
            Flow::ChoosingOffspring { spell }
        } else {
            self.after_offspring(spell)
        }
    }

    fn after_offspring(&self, spell: ObjId) -> Flow {
        // CR 702.56a: replicate, payable at least once.
        if self.replicate_max(spell) > 0 {
            Flow::ChoosingReplicate { spell }
        } else {
            self.after_replicate(spell)
        }
    }

    fn after_replicate(&self, spell: ObjId) -> Flow {
        let o = &self.objects[spell];
        if self.pool.get(o.def).bargain
            && !o.cast.flashback()
            && !self.bargain_candidates(o.controller).is_empty()
        {
            Flow::ChoosingBargain { spell }
        } else {
            self.after_bargain(spell)
        }
    }

    fn after_bargain(&self, spell: ObjId) -> Flow {
        // CR 702.153a: casualty, with a creature to sacrifice.
        let o = &self.objects[spell];
        let n = self.spell_casualty(spell);
        if n > 0 && !self.casualty_candidates(o.controller, n).is_empty() {
            return Flow::ChoosingCasualty { spell };
        }
        self.after_casualty(spell)
    }

    fn after_casualty(&self, spell: ObjId) -> Flow {
        // Teamwork, with creatures to tap.
        let o = &self.objects[spell];
        let def = self.pool.get(o.def);
        let n = def.teamwork;
        if n > 0
            && self.teamwork_tappers(o.controller, n).is_some()
            && (def.kicked_drops.is_none()
                || self.targets_available(o.controller, def.kicked_cast_targets(), Some(spell)))
        {
            return Flow::ChoosingTeamwork { spell };
        }
        self.after_teamwork(spell)
    }

    fn after_teamwork(&self, spell: ObjId) -> Flow {
        // "As an additional cost to cast this spell, you may collect
        // evidence 6", when it could be paid.
        let o = &self.objects[spell];
        if let Some(c) = self.pool.get(o.def).optional_cost.as_deref()
            && self.other_costs_payable(o.controller, c, spell)
            && (c.mana.is_empty() || self.optional_mana_payable(spell))
        {
            return Flow::ChoosingOptionalCost { spell };
        }
        self.after_optional_cost(spell)
    }

    /// Whether `spell` (being cast) could be paid for with its optional
    /// additional cost's mana on top ("you may waterbend {4}", CR
    /// 701.67a: its artifacts and creatures helping).
    fn optional_mana_payable(&self, spell: ObjId) -> bool {
        let o = &self.objects[spell];
        let mut cast = o.cast;
        cast.set_optional_paid(true);
        let def = self.pool.get(o.def);
        let mut sources = self.mana_sources(o.controller);
        let keywords = self.spell_keywords(o.controller, def, spell).0;
        let bend = Self::bend_cap(def, cast, 0, o.alt);
        if Keyword::helps_pay(keywords) || bend > 0 {
            sources.extend(self.helper_sources(o.controller, keywords, bend));
        }
        let mut req = self.spell_requirements(spell, 0);
        if let Some(c) = def.optional_cost.as_deref() {
            req.add(&c.mana.requirements(0));
        }
        self.payable_tapping(
            o.controller,
            &sources,
            &req,
            None,
            &[],
            Some(ability_mana::PayFor::Spell(spell)),
        )
    }

    fn after_optional_cost(&self, spell: ObjId) -> Flow {
        // CR 702.78a: conspire, with two creatures to tap.
        if self.spell_conspire(spell) && self.conspirators(spell).len() >= 2 {
            return Flow::ChoosingConspire { spell };
        }
        self.after_conspire(spell)
    }

    /// CR 702.78a: the untapped creatures `spell`'s caster controls that
    /// share a color with it, the ones to tap first first (least power,
    /// those that don't make mana last).
    pub(super) fn conspirators(&self, spell: ObjId) -> Vec<ObjId> {
        let Some(colors) = self.characteristics(spell).map(|c| c.colors) else {
            return Vec::new();
        };
        let p = self.objects[spell].controller;
        let mut out: Vec<(bool, i16, ObjId)> = self
            .creatures_of(p)
            .filter(|id| !self.objects[*id].tapped)
            .filter_map(|id| {
                let c = self.characteristics(id)?;
                c.colors.intersects(colors).then(|| {
                    let mana = self
                        .pool
                        .get(self.objects[id].def)
                        .abilities
                        .iter()
                        .any(|a| matches!(a, crate::card::AbilityDef::TapForMana(_)));
                    (mana, c.power, id)
                })
            })
            .collect();
        out.sort_by_key(|(mana, power, _)| (*mana, *power));
        out.into_iter().map(|(_, _, id)| id).collect()
    }

    fn after_conspire(&self, spell: ObjId) -> Flow {
        // CR 702.47a: cards to splice onto an Arcane spell, revealed as
        // costs are announced.
        if !self.splice_candidates(spell).is_empty() {
            return Flow::ChoosingSplice { spell };
        }
        self.after_splice(spell)
    }

    /// Cards in the caster's hand that could be spliced onto `spell` now
    /// (CR 702.47a): with splice onto Arcane, onto an Arcane spell, not
    /// spliced onto it already (CR 702.47c), their cost payable on top of
    /// the spell's and their targets available.
    fn splice_candidates(&self, spell: ObjId) -> Vec<ObjId> {
        let o = &self.objects[spell];
        let p = o.controller;
        let Some(c) = self.characteristics(spell) else {
            return Vec::new();
        };
        let arcane = c.has_subtype(crate::card::Subtype::ARCANE);
        let instant_sorcery = c.types.contains(crate::card::CardType::Instant)
            || c.types.contains(crate::card::CardType::Sorcery);
        if (!arcane && !instant_sorcery)
            || !self.player(p).hand.iter().any(|id| {
                let def = self.pool.get(self.objects[*id].def);
                def.splice.is_some() && (arcane || def.splice_instant_sorcery)
            })
        {
            return Vec::new();
        }
        let done = self.splices.iter().find(|s| s.spell == spell);
        let base = self.spell_requirements(spell, 0);
        self.player(p)
            .hand
            .iter()
            .copied()
            .filter(|id| {
                let def = self.pool.get(self.objects[*id].def);
                let Some(cost) = &def.splice else {
                    return false;
                };
                // CR 702.47a: "Splice onto Arcane" or "onto instant or
                // sorcery".
                if !(if def.splice_instant_sorcery {
                    instant_sorcery
                } else {
                    arcane
                }) {
                    return false;
                }
                if done.is_some_and(|s| s.cards.iter().any(|(c, _)| c == id)) {
                    return false;
                }
                let mut req = base;
                req.add(&cost.mana.requirements(0));
                self.spell_payable(p, spell, &req)
                    && self.additional_payable(p, cost, spell)
                    && self.targets_available(p, def.unkicked_cast_targets(), Some(spell))
            })
            .collect()
    }

    /// Where the part of `spell`'s targets that target `index` belongs to
    /// begins: the spell's own (0), or a spliced card's (CR 702.47a).
    /// Where the part of a combined mode ("choose two") holding target
    /// `index` begins: each mode's "target" words are its own (CR 115.3).
    fn mode_segment(&self, spell: ObjId, index: usize) -> usize {
        self.mode_splits_of(spell)
            .into_iter()
            .map(|(_, t)| t)
            .filter(|&t| t <= index)
            .max()
            .unwrap_or(0)
    }

    fn splice_segment(&self, spell: ObjId, index: usize) -> usize {
        if self.splices.is_empty() {
            return 0;
        }
        let Some(sp) = self.splices.iter().find(|s| s.spell == spell) else {
            return 0;
        };
        let mut start = crate::state::targets_in(&self.pool, &self.objects[spell]).len();
        let mut seg = 0;
        for (_, d) in &sp.cards {
            if index < start {
                break;
            }
            seg = start;
            start += self.pool.get(*d).cast_targets().len();
        }
        seg
    }

    fn after_splice(&self, spell: ObjId) -> Flow {
        if self
            .pool
            .get(self.objects[spell].def)
            .hand_exile_less
            .is_some()
            && !self.hand_exile_candidates(spell).is_empty()
        {
            return Flow::ChoosingHandExile { spell };
        }
        self.after_hand_exile(spell)
    }

    /// The cards in `spell`'s caster's hand that could still be chosen for
    /// its "exile any number of white cards from your hand" cost.
    fn hand_exile_candidates(&self, spell: ObjId) -> Vec<ObjId> {
        let o = &self.objects[spell];
        let Some(h) = self.pool.get(o.def).hand_exile_less.as_deref() else {
            return Vec::new();
        };
        let p = o.controller;
        self.player(p)
            .hand
            .iter()
            .copied()
            .filter(|id| {
                !self
                    .hand_exile_picks
                    .iter()
                    .any(|(s, c)| *s == spell && c == id)
            })
            .filter(|id| {
                let c = &self.objects[*id];
                h.0.matches(*id, p, &self.base_characteristics(c), Some(spell), Some(p))
            })
            .collect()
    }

    fn after_hand_exile(&self, spell: ObjId) -> Flow {
        let def = self.pool.get(self.objects[spell].def);
        let add = self.additional_of(spell);
        // CR 107.3: an alternative cost with {X} in it ("Madness
        // {X}{B}{B}", "Foretell {X}{X}{W}") for a card whose mana cost has
        // none.
        let alt_x = match self.objects[spell].alt {
            crate::state::AltCast::Madness => def.madness.as_ref().is_some_and(|c| c.has_x()),
            crate::state::AltCast::Foretell => def.foretell.as_ref().is_some_and(|c| c.has_x()),
            // "Freerunning {X}{R}" (Monastery Raid).
            crate::state::AltCast::AltCost => {
                def.alt_cost.as_ref().is_some_and(|a| a.cost.mana.has_x())
            }
            _ => false,
        };
        if def.mana_cost.has_x()
            || alt_x
            || (self.objects[spell].cast.kicked() && def.kicker.as_ref().is_some_and(|k| k.has_x()))
            // "Cleave {X}{R}{W}" (Lantern Flare): an alternative cost with
            // X announces it too (CR 601.2b).
            // The cleaved face has none of its own: the card's.
            || (self.objects[spell].alt == crate::state::AltCast::AltCost
                && self
                    .pool
                    .get(self.objects[spell].card)
                    .alt_cost
                    .as_ref()
                    .is_some_and(|a| a.cost.mana.has_x()))
            || add.discard_x
            || add.life_x
            || add.blight_x
            || add.sacrifice_any > 0
            || add.exile_cards.as_ref().is_some_and(|g| g.x)
            // "As an additional cost to cast this spell, waterbend {X}."
            || add.mana.has_x()
            // "sacrifice an artifact or creature with mana value X".
            || add.sacrifice_sets_x()
        {
            Flow::ChoosingX {
                spell,
                sacrifice: None,
                discard: None,
            }
        } else {
            Flow::Casting {
                spell,
                next_target: 0,
                sacrifice: None,
                discard: None,
            }
        }
    }

    /// "Whenever you foretell a card" (CR 702.143a): the triggers of
    /// `p`'s permanents, as `p` foretells a card.
    fn queue_foretell_triggers(&mut self, p: PlayerId) {
        if self.trigger_sources == 0 {
            return;
        }
        let pool = std::sync::Arc::clone(&self.pool);
        let sources: Vec<(ObjId, crate::card::CardRef)> = self
            .battlefield
            .iter()
            .map(|id| (*id, &self.objects[*id]))
            .filter(|(_, o)| o.controller == p && self.flags_of(o).has_triggers())
            .map(|(id, o)| (id, o.def))
            .collect();
        for (src, def) in sources {
            for a in &pool.get(def).ability_ids {
                if let crate::card::AbilityDef::Triggered(t) = pool.ability(*a)
                    && t.trigger == crate::card::TriggerSpec::Foretells
                {
                    self.queue_builtin(p, *a, src, def);
                }
            }
        }
    }

    fn next_player_in_game(&self, p: PlayerId) -> PlayerId {
        let mut next = self.next_player(p);
        for _ in 0..self.num_players() {
            if self.player(next).lost.is_none() {
                return next;
            }
            next = self.next_player(next);
        }
        p
    }

    // ----- game start and turn structure -----------------------------------------

    /// The next card a player may begin the game with on the battlefield
    /// (CR 103.6a), in turn order from the starting player, skipping those
    /// already asked about.
    fn next_opening_hand_card(&self, asked: &[ObjId]) -> Option<(PlayerId, ObjId)> {
        let mut p = self.starting_player;
        for _ in 0..self.num_players() {
            for id in &self.player(p).hand {
                if !asked.contains(id)
                    && self
                        .pool
                        .get(self.objects[*id].def)
                        .abilities
                        .iter()
                        .any(|a| {
                            matches!(
                                a,
                                crate::card::AbilityDef::OpeningHand
                                    | crate::card::AbilityDef::OpeningHandReveal(_)
                            )
                        })
                {
                    return Some((p, *id));
                }
            }
            p = self.next_player(p);
        }
        None
    }

    fn begin_game(&mut self) {
        self.turn_number = 1;
        self.active_player = self.starting_player;
        self.player_mut(self.starting_player).turns_begun += 1;
        self.step = Step::Untap;
        self.emit(Event::TurnBegin {
            turn: 1,
            player: self.starting_player,
        });
        self.flow = Flow::BeginStep;
    }

    /// The untap step's actions once any "you may choose not to untap"
    /// questions are answered: `keep` stay tapped.
    fn finish_untap(&mut self, active: PlayerId, asked: &[ObjId], keep: &[ObjId]) {
        // CR 502.3: "Players can't untap more than one creature during
        // their untap steps.": past the limit, the rest stay tapped, those
        // the player chose to untap first.
        let limits = self.untap_limits(active);
        let mut kept: Vec<ObjId>;
        let keep = if limits.is_empty() {
            keep
        } else {
            kept = keep.to_vec();
            for (n, filter, src, who) in limits {
                let cands = self.untap_limited(active, filter, src, who);
                let (chosen, rest): (Vec<ObjId>, Vec<ObjId>) = cands
                    .into_iter()
                    .filter(|id| !kept.contains(id))
                    .partition(|id| asked.contains(id));
                kept.extend(chosen.into_iter().chain(rest).skip(usize::from(n)));
            }
            &kept
        };
        // "Creatures don't untap during target player's next untap step":
        // this one, every creature (any player's, Seedborn Muse's too).
        let no_creatures = self.player(active).skip_creature_untap > 0;
        if no_creatures {
            self.player_mut(active).skip_creature_untap -= 1;
        }
        self.untap_all(active, keep, no_creatures);
        self.untap_others(active, no_creatures);
        // Land plays are counted per turn (CR 305.2): an additional
        // beginning phase's untap step (CR 500.8) doesn't start them over.
        if self.resume_step.is_none() {
            self.player_mut(active).lands_played_this_turn = 0;
            for p in 0..self.num_players() {
                self.players[p].extra_land_plays = 0;
            }
        }
        self.flow = Flow::EndStep;
    }

    /// The next tapped permanent of `active` with "You may choose not to
    /// untap this creature during your untap step" not yet `asked` about
    /// (CR 502.3); one that phases out instead (CR 702.26a), or that
    /// wouldn't untap anyway, isn't asked about.
    fn next_may_not_untap(
        &self,
        active: PlayerId,
        asked: &[ObjId],
        keep: &[ObjId],
    ) -> Option<ObjId> {
        self.next_may_not_untap_kw(active, asked)
            .or_else(|| self.next_untap_limited(active, asked, keep))
    }

    /// The untap limits on `active`'s untap step (CR 502.3,
    /// `PlayerStaticKind::UntapLimit`): how many, the pooled filter, the
    /// source and its controller.
    fn untap_limits(
        &self,
        active: PlayerId,
    ) -> smallvec::SmallVec<[(u8, u16, ObjId, PlayerId); 2]> {
        if self.player_static_sources == 0 {
            return smallvec::SmallVec::new();
        }
        self.player_statics_of()
            .filter_map(|(who, kind, src)| match kind {
                crate::card::PlayerStaticKind::UntapLimit { players, n, filter }
                    if self.rule_players_include(players, who, src, active) =>
                {
                    Some((n, filter, src, who))
                }
                _ => None,
            })
            .collect()
    }

    /// `active`'s tapped permanents that an untap limit counts: matching
    /// its filter and about to untap.
    fn untap_limited(
        &self,
        active: PlayerId,
        filter: u16,
        src: ObjId,
        who: PlayerId,
    ) -> Vec<ObjId> {
        let f = self.pool.filter(filter);
        let no_creatures = self.player(active).skip_creature_untap > 0;
        self.permanents_of(active)
            .filter(|id| {
                let o = &self.objects[*id];
                o.tapped
                    && o.marks & crate::state::OBJ_SKIP_UNTAP == 0
                    && self.characteristics(*id).is_some_and(|c| {
                        !c.has(Keyword::Phasing)
                            && !c.has(Keyword::DoesntUntap)
                            && !c.has(Keyword::CantBecomeUntapped)
                            && (!no_creatures || !c.is_creature())
                            && f.matches(*id, active, &c, Some(src), Some(who))
                    })
            })
            .collect()
    }

    /// The next permanent to ask about under an untap limit (CR 502.3):
    /// `Accept` keeps it tapped. None once the choice is made: as many
    /// chosen to untap as may, or no more left than may untap.
    fn next_untap_limited(
        &self,
        active: PlayerId,
        asked: &[ObjId],
        keep: &[ObjId],
    ) -> Option<ObjId> {
        for (n, filter, src, who) in self.untap_limits(active) {
            let cands = self.untap_limited(active, filter, src, who);
            let left = cands.iter().filter(|id| !keep.contains(id)).count();
            let chosen = cands
                .iter()
                .filter(|id| asked.contains(id) && !keep.contains(id))
                .count();
            if left > usize::from(n)
                && chosen < usize::from(n)
                && let Some(id) = cands.iter().find(|id| !asked.contains(id))
            {
                return Some(*id);
            }
        }
        None
    }

    /// The next tapped permanent with "You may choose not to untap this
    /// creature" not yet asked about (`next_may_not_untap`).
    fn next_may_not_untap_kw(&self, active: PlayerId, asked: &[ObjId]) -> Option<ObjId> {
        self.permanents_of(active).find(|id| {
            let o = &self.objects[*id];
            o.tapped
                && o.marks & crate::state::OBJ_SKIP_UNTAP == 0
                && !asked.contains(id)
                && self.characteristics(*id).is_some_and(|c| {
                    c.has(Keyword::MayNotUntap)
                        && !c.has(Keyword::Phasing)
                        && !c.has(Keyword::DoesntUntap)
                        && !c.has(Keyword::CantBecomeUntapped)
                })
        })
    }

    /// CR 502.1, 502.3: the active player's permanents phase (CR 702.26a),
    /// then untap, all at once: what keeps a permanent from untapping is
    /// judged before any untaps ("for as long as this creature remains
    /// tapped"). `keep` stay tapped by their controller's choice.
    fn untap_all(&mut self, active: PlayerId, keep: &[ObjId], no_creatures: bool) {
        let phased_in =
            if self.phased_out.is_empty() || self.rule_in_force(crate::card::RuleKind::NoPhaseIn) {
                smallvec::SmallVec::new()
            } else {
                self.phase_in_all(active)
            };
        // Sized up front: a filtered iterator would grow it push by push.
        let mut perms: Vec<(ObjId, bool, bool)> = Vec::with_capacity(self.battlefield.len());
        perms.extend(self.permanents_of(active).map(|id| {
            let (phases, doesnt_untap) = self.characteristics(id).map_or((false, false), |c| {
                (c.has(Keyword::Phasing), c.has(Keyword::DoesntUntap))
            });
            let creature_stays =
                no_creatures && self.characteristics(id).is_some_and(|c| c.is_creature());
            (
                id,
                phases,
                doesnt_untap || creature_stays || keep.contains(&id),
            )
        }));
        let mut phasing: smallvec::SmallVec<[ObjId; 2]> = smallvec::SmallVec::new();
        for (id, phases, doesnt_untap) in perms {
            // Those with phasing phase out instead of untapping, all at
            // once with those phasing in (which don't phase out again).
            if phases && !phased_in.contains(&id) {
                phasing.push(id);
                continue;
            }
            let o = &mut self.objects[id];
            o.controlled_since_turn_start = true;
            let skip = o.marks & crate::state::OBJ_SKIP_UNTAP != 0;
            o.marks &= !crate::state::OBJ_SKIP_UNTAP;
            if skip || doesnt_untap {
                continue;
            }
            self.untap(id);
        }
        for id in phasing {
            self.phase_out(id, false);
        }
    }

    /// "Untap this creature during each other player's untap step" (CR
    /// 502.3): the other players' permanents with it untap too.
    fn untap_others(&mut self, active: PlayerId, no_creatures: bool) {
        let ids: smallvec::SmallVec<[ObjId; 4]> = self
            .battlefield
            .iter()
            .copied()
            .filter(|id| {
                let o = &self.objects[*id];
                o.controller != active
                    && o.tapped
                    && self.characteristics(*id).is_some_and(|c| {
                        c.has(Keyword::UntapsDuringOthers)
                            && !c.has(Keyword::DoesntUntap)
                            && !(no_creatures && c.is_creature())
                    })
            })
            .collect();
        for id in ids {
            self.untap(id);
        }
    }

    /// Turn-based actions at the start of the current step (CR 500.1 and the
    /// step rules), then priority or straight to the end of the step.
    #[allow(clippy::too_many_lines)] // one arm per step
    fn begin_step(&mut self) {
        let active = self.active_player;
        if self.step == Step::Upkeep {
            self.upkeeps_this_turn = self.upkeeps_this_turn.saturating_add(1);
        }
        if self.step == Step::End {
            self.end_steps_this_turn = self.end_steps_this_turn.saturating_add(1);
            // "until the next end step" (Niko, Light of Hope).
            if !self.temp_copies.is_empty() {
                self.end_step_copies();
            }
        }
        // CR 500.11: "skips their next untap step": the step doesn't
        // happen, nothing in it untaps (the turn's land plays still start
        // over, CR 305.2).
        if self.step == Step::Untap && self.players[active.index()].skip_untap > 0 {
            self.players[active.index()].skip_untap -= 1;
            if self.resume_step.is_none() {
                self.player_mut(active).lands_played_this_turn = 0;
                for p in 0..self.num_players() {
                    self.players[p].extra_land_plays = 0;
                }
            }
            self.flow = Flow::EndStep;
            return;
        }
        self.emit(Event::StepBegin { step: self.step });
        match self.step {
            Step::Untap => {
                // CR 502.2, 731.2: day may become night, or night day.
                if self.desig.day_night != crate::state::DayNight::Neither {
                    self.day_night_check();
                }
                // CR 502.3: "You may choose not to untap this creature
                // during your untap step": asked first.
                if self.next_may_not_untap(active, &[], &[]).is_some() {
                    self.flow = Flow::ChoosingUntap {
                        asked: Vec::new(),
                        keep: Vec::new(),
                    };
                    return;
                }
                self.finish_untap(active, &[], &[]);
            }
            Step::Draw => {
                // CR 103.8a: the starting player skips their first draw.
                self.drawn_before_draw_step = self.tallied(crate::card::TurnEvent::Drew, active);
                if !(self.turn_number == 1 && active == self.starting_player) {
                    self.draw_n(active, 1);
                }
                self.give_priority(active);
            }
            Step::BeginningOfCombat => {
                self.combat = Some(CombatState::default());
                self.combats_this_turn = self.combats_this_turn.saturating_add(1);
                self.give_priority(active);
            }
            Step::DeclareAttackers => {
                if self.eligible_attackers(active).next().is_some() {
                    self.flow = Flow::DeclareAttackers {
                        chosen: Vec::new(),
                        incremental: false,
                    };
                } else {
                    // CR 508.8: no attackers, skip blockers and damage steps.
                    self.flow = Flow::EndStep;
                }
            }
            Step::DeclareBlockers => {
                let defender = self.opponent(active);
                let any_attackers = self
                    .combat
                    .as_ref()
                    .is_some_and(|c| !c.attackers.is_empty());
                if !any_attackers {
                    self.flow = Flow::EndStep;
                } else if self.eligible_blockers(defender).next().is_some() {
                    self.flow = Flow::DeclareBlockers {
                        chosen: Vec::new(),
                        incremental: false,
                    };
                } else {
                    self.finish_blocks(Vec::new());
                }
            }
            Step::FirstStrikeDamage => {
                let any_attackers = self
                    .combat
                    .as_ref()
                    .is_some_and(|c| !c.attackers.is_empty());
                if any_attackers && self.any_first_strike_in_combat() {
                    if let Some(c) = self.combat.as_mut() {
                        c.had_first_strike_step = true;
                    }
                    self.start_damage_assignment(true);
                } else {
                    self.flow = Flow::EndStep;
                }
            }
            Step::CombatDamage => {
                let any_attackers = self
                    .combat
                    .as_ref()
                    .is_some_and(|c| !c.attackers.is_empty());
                if any_attackers {
                    self.start_damage_assignment(false);
                } else {
                    self.flow = Flow::EndStep;
                }
            }
            Step::Cleanup => {
                self.entered_x.clear();
                self.reflexive_x.clear();
                self.reflexive_moved.clear();
                self.batch_kept.clear();
                self.pending_granters.clear();
                self.flow = Flow::Discarding;
            }
            // CR 714.3b: as the precombat main phase begins, the active
            // player puts a lore counter on each Saga they control.
            Step::PrecombatMain if self.saga_count > 0 => {
                let sagas: Vec<ObjId> = self
                    .permanents_of(active)
                    .filter(|id| self.pool.get(self.objects[*id].def).final_chapter > 0)
                    .collect();
                for id in sagas {
                    self.add_counters(id, crate::card::CounterKind::Lore, 1);
                }
                self.give_priority(active);
            }
            Step::Upkeep
            | Step::PrecombatMain
            | Step::EndOfCombat
            | Step::PostcombatMain
            | Step::End => self.give_priority(active),
        }
    }

    /// CR 722.3c: the copy of a prepared permanent's prepare spell is
    /// made in exile and cast from there; the permanent stops being
    /// prepared as it is cast (CR 601.2i). The copy remembers the
    /// permanent in `attached_to` (unused on the stack) in case the cast
    /// is rewound.
    fn cast_prepared(&mut self, player: PlayerId, perm: ObjId) {
        let Some(face) = self.prepare_spell(perm) else {
            return;
        };
        self.objects[perm].marks &= !crate::state::OBJ_PREPARED;
        let copy = self.new_object(face, player, Zone::Exile);
        self.objects[copy].cast = self.objects[copy].cast.copied();
        self.player_mut(player).exile.push(copy);
        let spell = self.begin_way(
            player,
            cast_way::CastWay::new(copy, crate::state::AltCast::None),
        );
        self.objects[spell].attached_to = Some(perm);
    }

    /// CR 726: a spell or ability that turns out to have no legal target
    /// as it is put on the stack is rewound; nothing has been paid yet.
    fn undo_cast(&mut self, spell: ObjId, is_ability: bool) {
        let o = &self.objects[spell];
        let (controller, source, def) = (o.controller, o.ability.map(|a| a.source), o.def);
        if is_ability {
            // A Saga whose last chapter ability is removed for want of
            // a target is sacrificed (CR 714.4): the state-based check
            // must look again.
            self.sba_touch();
            self.emit(Event::TriggerRemoved {
                source: source.unwrap_or(spell),
                def,
            });
            self.remove_from_game(spell);
        } else if o.cast.copy() {
            // A copy cast from exile (CR 722.3c, 702.99a) goes back to
            // being an uncast copy: none remains; a prepared permanent is
            // prepared again.
            if let Some(perm) = self.objects[spell].attached_to
                && self
                    .objects
                    .get(perm)
                    .is_some_and(|p| p.zone == Zone::Battlefield)
            {
                self.objects[perm].marks |= crate::state::OBJ_PREPARED;
            }
            self.x_values.retain(|(id, _)| *id != spell);
            self.remove_from_game(spell);
        } else {
            let back = if o.cast.flashback() {
                Zone::Graveyard
            } else {
                Zone::Hand
            };
            self.x_values.retain(|(id, _)| *id != spell);
            self.divisions.retain(|(id, _)| *id != spell);
            self.bargains.retain(|(id, _)| *id != spell);
            self.harmonized.retain(|(id, ..)| *id != spell);
            self.hand_exile_picks.retain(|(id, _)| *id != spell);
            self.phyrexian_life.retain(|(id, _)| *id != spell);
            self.splices.retain(|s| s.spell != spell);
            let card = self.move_object(spell, back, false);
            self.give_priority(controller);
            self.undone_cast = Some((card, self.version));
            return;
        }
        self.give_priority(controller);
    }

    fn give_priority(&mut self, p: PlayerId) {
        self.priority = p;
        self.consecutive_passes = 0;
        self.flow = Flow::Priority;
    }

    /// CR 514.2 onward: remove damage, end "until end of turn" effects, then
    /// the 514.3a check.
    /// CR 402.2, 514.1: the hand size `p` discards down to, after static
    /// abilities that change it (`usize::MAX` for none).
    fn max_hand_size(&self, p: PlayerId) -> usize {
        // "You have no maximum hand size for the rest of the game." (or
        // "... until your next turn", Deep Space Scan).
        if self.player(p).max_hand_size == usize::MAX
            || self.player(p).turns_begun < self.player(p).no_max_hand_until
        {
            return usize::MAX;
        }
        let mut n = i64::try_from(self.player(p).max_hand_size).unwrap_or(7);
        for id in &self.battlefield {
            let o = &self.objects[*id];
            for a in &self.pool.get(o.def).ability_ids {
                if let crate::card::AbilityDef::HandSize { whose, delta, set } =
                    self.pool.ability(*a)
                {
                    let applies = match whose {
                        crate::card::Who::Any => true,
                        crate::card::Who::You => o.controller == p,
                        crate::card::Who::Opponents => o.controller != p,
                    };
                    if applies {
                        match delta {
                            None => return usize::MAX,
                            // "Your maximum hand size is eight."
                            Some(d) if *set => n = i64::from(*d),
                            Some(d) => n += i64::from(*d),
                        }
                    }
                }
            }
        }
        // "Your maximum hand size is equal to ..." (after the others; a
        // player with no maximum hand size returned above).
        if self.player_static_sources > 0 {
            let sizes: Vec<(crate::card::Num, ObjId, PlayerId)> = self
                .player_statics_of()
                .filter_map(|(who, kind, src)| match kind {
                    crate::card::PlayerStaticKind::HandSizeCount { opponents, n }
                        if (who == p) != opponents =>
                    {
                        Some((n, src, who))
                    }
                    _ => None,
                })
                .collect();
            for (k, src, who) in sizes {
                n = i64::from(self.eval_num_of(k, src, who));
            }
        }
        usize::try_from(n.max(0)).unwrap_or(0)
    }

    /// CR 724.1d: after "End the turn." the current step ends and the game
    /// skips straight to the cleanup step, creatures leaving combat; the
    /// end step (and its triggers, CR 724.1e) is skipped.
    fn skip_to_cleanup(&mut self) {
        for p in &mut self.players {
            p.mana_pool.empty();
            p.combat_mana = 0;
            p.turn_mana.empty();
        }
        self.restricted_pool.clear();
        if self.combat.take().is_some() {
            self.combat_bump();
        }
        self.pending_combat_attackers = None;
        self.combat_attackers = None;
        self.extra_phases.clear();
        self.extra_steps.clear();
        self.upkeep_phase = false;
        self.resume_step = None;
        self.cleanup_repeat = false;
        self.step = Step::Cleanup;
        self.flow = Flow::BeginStep;
    }

    /// CR 500.5a, 511.2: effects that last "until end of combat" expire as
    /// the combat phase ends.
    #[cold]
    #[inline(never)]
    fn end_combat_effects(&mut self) {
        self.combat_durations = 0;
        let ends = Duration::UntilEndOfCombat;
        let ended: Vec<ObjId> = self
            .effects
            .iter()
            .filter(|e| e.duration == ends)
            .flat_map(|e| match &e.affected {
                crate::state::Affected::Objects(set) => set.to_vec(),
                crate::state::Affected::Filter { .. } => Vec::new(),
            })
            .collect();
        let had_control = self
            .effects
            .iter()
            .any(|e| e.duration == ends && e.parts.contains(&crate::card::Modification::Control));
        self.effects.retain(|e| e.duration != ends);
        self.replacements.retain(|e| e.duration != ends);
        self.rules.retain(|e| e.duration != ends);
        self.player_grants.retain(|g| g.duration != ends);
        // Before the events: what watches them reads characteristics.
        self.cbump();
        // What an effect gave may have kept an Aura or Equipment legally
        // attached, or a creature alive (CR 704.5).
        if !ended.is_empty() {
            self.sba_touch();
        }
        for affected in ended {
            self.emit(Event::EffectEnded { affected });
        }
        if had_control {
            self.control_effects = u32::try_from(
                self.effects
                    .iter()
                    .filter(|e| e.parts.contains(&crate::card::Modification::Control))
                    .count(),
            )
            .unwrap_or(u32::MAX);
            self.control_dirty = true;
            self.sync_control();
        }
        self.cbump();
    }

    /// Whether a new turn could change what a state-based action reads: a
    /// static ability on the battlefield ("during turns other than yours,
    /// this Vehicle is an artifact creature"), a copy exception's, a
    /// player-level static, an emblem, or a stored effect or rule.
    /// Without any, characteristics are the printed values plus counters
    /// (`layers::pass`'s fast path), which no turn changes.
    fn turn_may_change_characteristics(&self) -> bool {
        !self.effects.is_empty()
            || !self.emblems.is_empty()
            || !self.rules.is_empty()
            || !self.player_rules.is_empty()
            || self.player_static_sources > 0
            || self.desig.tempted != [0; 4]
            || self.battlefield.iter().any(|id| {
                let o = &self.objects[*id];
                o.except.is_some() || self.pool.get(o.def).has_static()
            })
    }

    /// CR 514.2: permanents whose control effects ended in this cleanup
    /// step go back to their owners (or to an effect still in force).
    /// Before the turn's delayed triggers end: "When you lose control of
    /// that Equipment this turn" sees it (Stolen Uniform's ruling).
    fn return_ended_control(&mut self) {
        if self.control_effects == 0 {
            return;
        }
        self.cbump();
        let control_left = u32::try_from(
            self.effects
                .iter()
                .filter(|e| e.parts.contains(&crate::card::Modification::Control))
                .count(),
        )
        .unwrap_or(u32::MAX);
        if control_left != self.control_effects {
            self.control_effects = control_left;
            self.control_dirty = true;
            self.sync_control();
        }
    }

    fn finish_cleanup(&mut self) {
        self.combat_durations = 0;
        // Only permanents are dealt damage (CR 120.3), and a permanent
        // that changes zones is a new object without it (CR 400.7): the
        // battlefield and the phased-out permanents hold all there is.
        debug_assert!(
            self.objects
                .iter()
                .filter(|(id, _)| {
                    !self.battlefield.contains(id) && !self.phased_out.iter().any(|p| p.id == *id)
                })
                .all(|(_, o)| o.damage == 0 && !o.deathtouch_damage),
            "damage on an object that is not a permanent"
        );
        let (pool, objects) = (&self.pool, &mut self.objects);
        let damaged = self
            .battlefield
            .iter()
            .chain(self.phased_out.iter().map(|p| &p.id));
        for id in damaged {
            let Some(o) = objects.get_mut(*id) else {
                continue;
            };
            // "Damage isn't removed from this creature during cleanup
            // steps." (CR 514.2).
            if o.damage > 0
                && o.zone == Zone::Battlefield
                && pool.get(o.def).marks.has(crate::card::Marks::KEEPS_DAMAGE)
            {
                continue;
            }
            o.damage = 0;
            o.deathtouch_damage = false;
        }
        let (p, turn) = (self.active_player, self.turn_number);
        let ended: Vec<ObjId> = self
            .effects
            .iter()
            .filter(|e| e.duration.ends_at_cleanup(p, turn))
            .flat_map(|e| match &e.affected {
                crate::state::Affected::Objects(set) => set.to_vec(),
                crate::state::Affected::Filter { .. } => Vec::new(),
            })
            .collect();
        self.effects
            .retain(|e| !e.duration.ends_at_cleanup(p, turn));
        self.replacements.retain(|e| !e.duration.ends_with_turn());
        self.rules.retain(|e| !e.duration.ends_with_turn());
        // "for the rest of the game" (Stigma Lasher) stays.
        self.player_rules.retain(|r| r.kind.for_game());
        self.cast_caps.clear();
        if !self.cast_bans.is_empty() {
            self.cast_bans
                .retain(|b| !b.duration.ends_at_cleanup(p, turn));
        }
        self.untargetable.clear();
        if !self.temp_copies.is_empty() {
            self.end_temp_copies(None);
        }
        if !self.player_grants.is_empty() {
            self.player_grants.retain(|g| !g.duration.ends_with_turn());
        }
        self.granted_flashback.clear();
        self.granted_flashback_free.clear();
        self.granted_graveyard_cast.clear();
        self.top_grants.clear();
        self.loyalty_any_time.clear();
        self.loyalty_twice.clear();
        self.loyalty_again.clear();
        self.grave_turn_grants.clear();
        self.granted_harmonize.clear();
        self.granted_embalm.clear();
        // CR 603.7c: "when that creature dies this turn" ends unfired.
        // "Until your next turn, whenever ..." outlasts it, and "until the
        // end of your next turn" outlasts all but that turn's (CR 611.2b).
        if !self.delayed_triggers.is_empty() {
            self.return_ended_control();
            self.delayed_triggers.retain(|d| {
                !d.this_turn
                    || match d.until {
                        crate::state::DelayedUntil::ThisTurn => false,
                        crate::state::DelayedUntil::YourNextTurn => true,
                        crate::state::DelayedUntil::EndOfYourNextTurn => {
                            !(p == d.controller && turn > d.turn)
                        }
                    }
            });
        }
        // "Until end of turn, whenever a player taps an Island for mana"
        // (High Tide) ended with them.
        self.mana_trigger_sources -= std::mem::take(&mut self.eot_mana_triggers);
        if !self.spell_grants.is_empty() {
            self.spell_grants.clear();
        }
        // What an effect gave may have kept an Aura or Equipment legally
        // attached, or a creature alive (CR 704.5).
        if !ended.is_empty() {
            self.sba_touch();
        }
        // Before the events: what watches them reads characteristics.
        self.cbump();
        for affected in ended {
            self.emit(Event::EffectEnded { affected });
        }
        self.cbump();
        // Control effects that ended: permanents go back to their owners
        // (or to whatever effect still applies).
        self.return_ended_control();
        self.sync_control();
        let acted = self.sba_loop();
        if acted || !self.pending_triggers.is_empty() {
            // CR 514.3a: players get priority, then another cleanup step.
            self.cleanup_repeat = true;
            self.give_priority(self.active_player);
        } else {
            self.flow = Flow::EndStep;
        }
    }

    /// "If it attacked during your last turn": the turn ending is now the
    /// active player's last turn.
    fn record_attacked_last_turn(&mut self) {
        let ending = self.active_player;
        self.last_turn_ended_at.retain(|(p, _)| *p != ending);
        self.last_turn_ended_at.push((ending, self.next_timestamp));
        self.attacked_last_turn.retain(|(p, _)| *p != ending);
        self.attacked_last_turn
            .extend(self.attackers_this_turn.drain(..).map(|id| (ending, id)));
        if !self.battle_attackers_this_turn.is_empty() {
            self.battle_attackers_this_turn.clear();
            self.cbump();
        }
    }

    /// The step after the current one: the next in the turn's order,
    /// except that additional phases (CR 500.8) begin as the phase they
    /// were added after ends, and the turn goes on after them with what
    /// would have followed it. `None` after cleanup.
    fn next_step(&self) -> Option<Step> {
        let phase_ends = self.phase_ends();
        if phase_ends && (!self.extra_phases.is_empty() || self.resume_step.is_some()) {
            return self.extra_phases.first().copied().or(self.resume_step);
        }
        self.step.next()
    }

    /// Takes the next additional phase off the queue as it begins (or the
    /// step the turn resumes with after the last).
    /// Whether the current step is the last of its phase (an additional
    /// beginning phase of only an upkeep step ends with it).
    fn phase_ends(&self) -> bool {
        matches!(
            self.step,
            Step::Draw | Step::PrecombatMain | Step::EndOfCombat | Step::PostcombatMain
        ) || (self.upkeep_phase && self.step == Step::Upkeep)
    }

    fn take_extra_phase(&mut self, next: Step) {
        if !self.phase_ends() {
            return;
        }
        self.upkeep_phase = false;
        // The restricted combat phase is over.
        if self.step == Step::EndOfCombat {
            self.combat_attackers = None;
        }
        if self.extra_phases.first() == Some(&next) {
            if next == Step::BeginningOfCombat && self.pending_combat_attackers.is_some() {
                self.combat_attackers = self.pending_combat_attackers.take();
            }
            self.extra_phases.remove(0);
            if self.resume_step.is_none() {
                self.resume_step = self.step.next();
            }
            // "additional upkeep steps after this phase": a beginning
            // phase whose untap and draw steps are skipped.
            self.upkeep_phase = next == Step::Upkeep;
        } else if self.resume_step == Some(next) {
            self.resume_step = None;
        }
    }

    /// The player whose extra turn comes next, if one is in the game.
    fn next_extra_turn(&mut self) -> Option<PlayerId> {
        self.no_powerup_turn = false;
        self.extra_turn_now = false;
        while let Some(p) = self.extra_turns.pop() {
            // Kang the Conqueror: "During that turn, power-up abilities
            // can't be activated."
            let at = self.extra_turns.len();
            let banned = self.no_powerup_extra.iter().position(|i| *i == at);
            if let Some(i) = banned {
                self.no_powerup_extra.swap_remove(i);
            }
            // "At the beginning of that turn's end step" (Chance for
            // Glory): bound to this turn's number.
            if !self.delayed_triggers.is_empty() {
                let anchor = crate::state::extra_turn_anchor(at);
                let now = if self.player(p).lost.is_none() {
                    self.turn_number
                } else {
                    0
                };
                for dt in &mut self.delayed_triggers {
                    if dt.turn == anchor {
                        dt.turn = now;
                    }
                }
            }
            // "If a player would begin an extra turn, that player skips
            // that turn instead." (Ugin's Nexus, CR 614.10).
            if self.player(p).lost.is_none() && !self.extra_turns_skipped() {
                self.no_powerup_turn = banned.is_some();
                self.player_mut(p).began_extra_turn = true;
                self.extra_turn_now = true;
                return Some(p);
            }
        }
        None
    }

    /// The mana each player doesn't lose as this step ends (`kept_mana`
    /// bits, by player index): red for the turn ("until end of turn, you
    /// don't lose unspent red mana"; not through the cleanup step), and
    /// what static abilities keep.
    #[cold]
    #[inline(never)]
    fn kept_mana_players(&self, cleanup: bool) -> smallvec::SmallVec<[u8; 4]> {
        let mut out = smallvec::SmallVec::new();
        for i in 0..self.players.len() {
            let p = PlayerId(u8::try_from(i).unwrap_or(0));
            let mut bits = self.kept_mana(p);
            if self.players[i].keep_red_turn && !cleanup {
                bits |= 1 << (crate::mana::Color::Red as u8);
            }
            out.push(bits);
        }
        out
    }

    /// The players whose mana becomes red rather than emptying from their
    /// pools ("If you would lose unspent mana, that mana becomes red
    /// instead."), as bits by player index.
    fn lost_mana_red_players(&self) -> u64 {
        self.lost_mana_players(crate::card::PlayerStaticKind::LostManaBecomesRed)
    }

    /// The players with a "that mana becomes ... instead" static of this
    /// kind, as bits by player index.
    fn lost_mana_players(&self, kind: crate::card::PlayerStaticKind) -> u64 {
        let mut out: u64 = 0;
        for i in 0..self.players.len().min(64) {
            let p = PlayerId(u8::try_from(i).unwrap_or(0));
            if self.has_player_static(p, kind) {
                out |= 1 << i;
            }
        }
        out
    }

    /// The current step ends (CR 500.2): mana empties, combat clears, and the
    /// next step or turn begins.
    #[allow(clippy::too_many_lines)] // one line per turn record
    fn end_step(&mut self) {
        // CR 702.189a: firebending's mana lasts until end of combat.
        let combat = matches!(
            self.step,
            Step::BeginningOfCombat
                | Step::DeclareAttackers
                | Step::DeclareBlockers
                | Step::FirstStrikeDamage
                | Step::CombatDamage
        );
        let cleanup = self.step == Step::Cleanup;
        // "You don't lose unspent red mana as steps and phases end."
        // "Players don't lose unspent mana ..." (Upwelling), "... unspent
        // green mana" (Omnath, Locus of Mana).
        let kept_by: smallvec::SmallVec<[u8; 4]> =
            if self.player_static_sources > 0 || self.players.iter().any(|p| p.keep_red_turn) {
                self.kept_mana_players(cleanup)
            } else {
                smallvec::SmallVec::new()
            };
        // "If you would lose unspent mana, that mana becomes red instead."
        // (Ozai, CR 500.4): what would empty stays, red.
        let to_red = if self.player_static_sources > 0 {
            self.lost_mana_red_players()
        } else {
            0
        };
        // "If you would lose unspent mana, that mana becomes colorless
        // instead." (Kruphix, God of Horizons).
        let to_colorless = if self.player_static_sources > 0 {
            self.lost_mana_players(crate::card::PlayerStaticKind::LostManaBecomesColorless)
                & !to_red
        } else {
            0
        };
        for (i, p) in self.players.iter_mut().enumerate() {
            let red = crate::mana::Color::Red as usize;
            let kept_bits = kept_by.get(i).copied().unwrap_or(0);
            let keep = if combat {
                p.combat_mana.min(p.mana_pool.colored[red])
            } else {
                0
            };
            // "Until end of turn, you don't lose this mana": what is left of
            // it, through the cleanup step (CR 500.4).
            let mut kept = crate::mana::ManaPool::default();
            if !cleanup && !p.turn_mana.is_empty() {
                for c in 0..5 {
                    let left = if c == red {
                        p.mana_pool.colored[c] - keep
                    } else {
                        p.mana_pool.colored[c]
                    };
                    kept.colored[c] = p.turn_mana.colored[c].min(left);
                }
                kept.colorless = p.turn_mana.colorless.min(p.mana_pool.colorless);
            }
            if i < 64 && to_colorless & (1 << i) != 0 {
                let total = p.mana_pool.colored.iter().sum::<u32>() + p.mana_pool.colorless;
                p.mana_pool = crate::mana::ManaPool::default();
                p.mana_pool.colorless = total;
                p.turn_mana = crate::mana::ManaPool::default();
                p.combat_mana = 0;
                continue;
            }
            if i < 64 && to_red & (1 << i) != 0 {
                let total = p.mana_pool.colored.iter().sum::<u32>() + p.mana_pool.colorless;
                p.mana_pool = crate::mana::ManaPool::default();
                p.mana_pool.colored[red] = total;
                p.turn_mana = crate::mana::ManaPool::default();
                p.combat_mana = keep;
                continue;
            }
            let before = p.mana_pool;
            p.mana_pool = kept;
            p.turn_mana = kept;
            p.combat_mana = keep;
            p.mana_pool.colored[red] += keep;
            // What a static ability (or the turn's rule) keeps stays whole.
            for c in 0..5 {
                if kept_bits & (1 << c) != 0 {
                    p.mana_pool.colored[c] = before.colored[c];
                }
            }
            if kept_bits & (1 << 5) != 0 {
                p.mana_pool.colorless = before.colorless;
            }
        }
        if to_red | to_colorless == 0 {
            // Restricted mana empties too (CR 500.4), but for what is kept
            // until end of turn.
            if kept_by.iter().any(|b| *b != 0) {
                // Restricted mana of a kept kind stays too.
                let held = |u: &crate::state::RestrictedMana| {
                    let bit = match u.mana {
                        crate::mana::Mana::Colored(c) => 1u8 << (c as u8),
                        _ => 1 << 5,
                    };
                    kept_by.get(u.player.index()).is_some_and(|b| b & bit != 0)
                };
                self.restricted_pool
                    .retain(|u| held(u) || (u.turn && !cleanup));
            } else if cleanup {
                self.restricted_pool.clear();
            } else {
                self.restricted_pool.retain(|u| u.turn);
            }
        } else {
            // It becomes red too, keeping its restriction and rider (the
            // card's ruling).
            self.restricted_pool.retain_mut(|u| {
                let i = u.player.index();
                let keep = i < 64 && to_red & (1 << i) != 0;
                if keep {
                    u.mana = crate::mana::Mana::Colored(crate::mana::Color::Red);
                } else if i < 64 && to_colorless & (1 << i) != 0 {
                    u.mana = crate::mana::Mana::Colorless;
                    return true;
                }
                keep
            });
        }
        if !self.uncounterable_spells.is_empty() {
            self.uncounterable_spells.clear();
        }
        if self.step == Step::EndOfCombat {
            if self.combat.take().is_some() {
                // Filters on attacking and blocking creatures see the change.
                self.combat_bump();
            }
            if self.combat_durations > 0 {
                self.end_combat_effects();
            }
        }
        if self.step == Step::Cleanup && self.cleanup_repeat {
            self.cleanup_repeat = false;
            self.flow = Flow::BeginStep;
            return;
        }
        // CR 500.10: an additional step comes directly after the step it
        // was added after.
        let added = if self.extra_steps.is_empty() {
            None
        } else {
            Some(self.extra_steps.remove(0))
        };
        if let Some(mut next) = added.or_else(|| self.next_step()) {
            if added.is_none() {
                self.take_extra_phase(next);
            }
            // CR 500.11: a skipped step or phase doesn't happen; the game
            // proceeds to the one after it.
            let ap = self.active_player.index();
            // "Players skip their upkeep steps.", "Skip your draw step."
            // (static abilities; the turn's own beginning phase only).
            if added.is_none() && self.player_static_sources > 0 && !self.upkeep_phase {
                if next == Step::Upkeep
                    && self.step == Step::Untap
                    && self.step_skipped(self.active_player, Step::Upkeep)
                {
                    next = Step::Draw;
                }
                if next == Step::Draw && self.step_skipped(self.active_player, Step::Draw) {
                    next = Step::PrecombatMain;
                }
            }
            if added.is_none() && next == Step::Draw && self.players[ap].skip_draw > 0 {
                self.players[ap].skip_draw -= 1;
                next = Step::PrecombatMain;
            } else if added.is_none()
                && next == Step::BeginningOfCombat
                && (self.players[ap].skip_combat > 0 || self.players[ap].skip_combat_this_turn > 0)
            {
                let p = &mut self.players[ap];
                if p.skip_combat_this_turn > 0 {
                    p.skip_combat_this_turn -= 1;
                } else {
                    p.skip_combat -= 1;
                }
                next = Step::PostcombatMain;
            }
            self.step = next;
            // "Unblocked attacking Ninjas you control have lifelink"
            // (Throatseeker): an attacker is blocked or unblocked only from
            // the declare blockers step on (CR 509.1h), and the filter reads
            // the step.
            if next == Step::DeclareBlockers && self.combat.is_some() {
                self.combat_bump();
            }
            // "Until your next end step": the permission ends as it begins.
            if next == Step::End
                && let Some(e) = &mut self.exile_casts
                && !e.playable.is_empty()
            {
                let active = self.active_player;
                e.playable.retain(|pe| {
                    pe.until != crate::card::PlayUntil::YourNextEndStep || pe.player != active
                });
            }
            // A static ability conditioned on a part of the turn (CR
            // 611.3a) changes with the step.
            if self.turn_static_sources > 0
                && self
                    .battlefield
                    .iter()
                    .any(|id| self.pool.get(self.objects[*id].def).step_static)
            {
                self.cbump();
            }
        } else {
            // A delayed trigger about an object that has left keeps its
            // last known information ("at the beginning of the next end
            // step, create a token that's a copy of that artifact"), and
            // so does its source, for the trail to the card it became
            // ("exile Obzedat. ... return it to the battlefield ... at the
            // beginning of your next upkeep", CR 400.7).
            self.unattached_from.clear();
            if self.delayed_triggers.is_empty() {
                self.lki.clear();
            } else {
                let keep: Vec<ObjId> = self
                    .delayed_triggers
                    .iter()
                    .flat_map(|d| [d.ability.trigger_obj, Some(d.ability.source)])
                    .flatten()
                    .filter(|id| !self.objects.contains_key(*id))
                    .collect();
                self.lki.retain(|id, _| keep.contains(id));
            }
            // Costs of spells and abilities that never resolved.
            self.paid_costs.clear();
            self.craft_exiled.clear();
            self.exile_cast_costs.clear();
            self.granters.clear();
            self.stack_batches.clear();
            if !self.spent_mana.is_empty() {
                let objects = &self.objects;
                self.spent_mana
                    .retain(|(id, _)| objects.get(*id).is_some_and(|o| o.zone == Zone::Stack));
            }
            if !self.convoked.is_empty() {
                let objects = &self.objects;
                self.convoked
                    .retain(|(id, _)| objects.get(*id).is_some_and(|o| o.zone == Zone::Stack));
            }
            self.loyalty_activated.clear();
            self.activated_once.clear();
            self.grave_types_used.clear();
            self.limited_this_turn.clear();
            self.resolved_this_turn.clear();
            self.modes_chosen.retain(|e| !e.3);
            self.record_attacked_last_turn();
            self.blockers_this_turn.clear();
            self.targeted_by_controller.clear();
            self.dealt_damage_this_turn.clear();
            self.damaged_players_this_turn.clear();
            self.combat_damaged_players_this_turn.clear();
            self.counters_put_this_turn.clear();
            self.lore_put_this_turn.clear();
            self.object_events.clear();
            self.entered_this_turn.clear();
            self.damaged_by_this_turn.clear();
            self.combat_damaged_creature_this_turn.clear();
            self.damage_to_players_this_turn.clear();
            self.saddled.clear();
            self.crewed.clear();
            self.turn_started_at = self.next_timestamp;
            self.turn_number += 1;
            self.attacked_this_turn.clear();
            self.attack_bans.clear();
            self.resolutions_this_turn = 0;
            // "During turns other than yours, this Vehicle is an artifact
            // creature" (Midnight Mangler): a new turn can stop a
            // permanent being a creature, and an Aura on it is then
            // illegally attached (CR 704.5m). Only a static ability or a
            // stored effect can change with the turn (`layers::pass`
            // derives the printed values without either), so a board
            // without one needs no check.
            if self.turn_may_change_characteristics() {
                self.sba_touch();
            }
            self.extra_phases.clear();
            self.extra_steps.clear();
            self.upkeep_phase = false;
            self.resume_step = None;
            self.combats_this_turn = 0;
            self.end_steps_this_turn = 0;
            self.upkeeps_this_turn = 0;
            for p in &mut self.players {
                p.skip_combat_this_turn = 0;
                p.keep_red_turn = false;
            }
            let cast = self.turn_log.tally[crate::card::TurnEvent::Cast as usize];
            self.spells_last_turn = cast.map(|n| u8::try_from(n).unwrap_or(u8::MAX));
            self.noncombat_last_turn = self.turn_log.tally
                [crate::card::TurnEvent::NoncombatDamaged as usize]
                .iter()
                .enumerate()
                .filter(|(_, n)| **n > 0)
                .fold(0, |a, (i, _)| a | (1 << i));
            self.lost_life_last_turn = self.turn_log.tally
                [crate::card::TurnEvent::LifeLost as usize]
                .iter()
                .enumerate()
                .filter(|(_, n)| **n > 0)
                .fold(0, |a, (i, _)| a | (1 << i));
            self.creature_entered_last_turn = self.turn_log.tally
                [crate::card::TurnEvent::CreatureEntered as usize]
                .iter()
                .enumerate()
                .filter(|(_, n)| **n > 0)
                .fold(0, |a, (i, _)| a | (1 << i));
            self.next_spell_less = [0; 4];
            self.next_spell_free.clear();
            self.next_uncounterable = 0;
            self.spell_gains.clear();
            self.spell_counters.clear();
            self.spell_bloodthirst.clear();
            // "Until your next turn, ..." outlasts the turn (CR 611.2b).
            self.turn_spell_changes
                .retain(|tc| tc.until_turn_of.is_some());
            // "As long as you've drawn two or more cards this turn" and
            // the other this-turn statics start over (CR 611.3a).
            if self.turn_static_sources > 0 {
                self.cbump();
            }
            self.mana_spent_this_turn = [0; 4];
            self.mana_spent_before_cast = [0; 4];
            self.prowl_damage.clear();
            if !self.enter_notes.is_empty() {
                let objects = &self.objects;
                self.enter_notes.retain(|(o, _)| {
                    objects
                        .get(*o)
                        .is_some_and(|o| o.zone == crate::state::Zone::Battlefield)
                });
            }
            self.block_demands.clear();
            self.block_bans.clear();
            self.no_regen.clear();
            self.no_combat_damage.clear();
            self.died_this_turn.clear();
            self.sacrificed_this_turn.clear();
            self.mayhem_discarded.clear();
            self.cast_this_turn.clear();
            self.outside_plays.clear();
            self.cast_as.clear();
            self.turn_log = crate::state::TurnLog::default();
            if let Some(e) = &mut self.exile_casts {
                e.foretold_this_turn.clear();
                if !e.playable.is_empty() {
                    // Impulse permissions end with the turn ("this turn") or
                    // with the player's next turn.
                    let (objects, active) = (&self.objects, self.active_player);
                    e.playable.retain_mut(|pe| {
                        if !objects
                            .get(pe.card)
                            .is_some_and(|o| matches!(o.zone, Zone::Exile | Zone::Graveyard))
                        {
                            return false;
                        }
                        match pe.until {
                            crate::card::PlayUntil::ThisTurn => false,
                            crate::card::PlayUntil::EndOfYourNextTurn
                            | crate::card::PlayUntil::DuringYourNextTurn => {
                                if pe.player == active {
                                    pe.own_ends = pe.own_ends.saturating_sub(1);
                                }
                                pe.own_ends > 0
                            }
                            // CR 702.185a: a warped card, castable from
                            // the next turn on.
                            crate::card::PlayUntil::Forever => {
                                if pe.own_ends == crate::state::WARP_LATER {
                                    pe.own_ends = 0;
                                }
                                true
                            }
                            crate::card::PlayUntil::YourNextEndStep
                            | crate::card::PlayUntil::UntilYourNextTurn
                            | crate::card::PlayUntil::UntilAnotherExiled => true,
                            // Ends when its source leaves or changes
                            // control (CR 400.7).
                            crate::card::PlayUntil::WhileYouControlSource => {
                                objects.get(pe.source).is_some_and(|s| {
                                    s.zone == Zone::Battlefield && s.controller == pe.player
                                })
                            }
                            // No lore counter goes on a Saga gone from the
                            // battlefield (CR 400.7).
                            crate::card::PlayUntil::LoreCounterTurns => objects
                                .get(pe.source)
                                .is_some_and(|s| s.zone == Zone::Battlefield),
                        }
                    });
                }
            }
            self.eot_grants = self.lasting_grants;
            self.desig.last_active = Some(self.active_player);
            self.desig.sped = 0;
            // CR 500.7: an extra turn comes directly after this one, the
            // most recently created first.
            // The turn order then goes on from the player whose regular
            // turn this would have been.
            // CR 500.11: a skipped turn doesn't happen; the turn after it
            // is chosen as if it had (each skip is used up once).
            let mut current = self.active_player;
            self.active_player = loop {
                let next = match self.next_extra_turn() {
                    Some(p) => {
                        if self.resume_player.is_none() {
                            self.resume_player = Some(self.next_player_in_game(current));
                        }
                        p
                    }
                    None => match self.resume_player.take() {
                        Some(p) if self.player(p).lost.is_none() => p,
                        Some(p) => self.next_player_in_game(p),
                        None => self.next_player_in_game(current),
                    },
                };
                if self.players[next.index()].skip_turns > 0 {
                    // CR 500.11: a skipped extra turn's "that turn's end
                    // step" never comes.
                    if self.extra_turn_now {
                        let now = self.turn_number;
                        let pool = &self.pool;
                        for dt in &mut self.delayed_triggers {
                            if dt.turn == now
                                && matches!(
                                    pool.ability(dt.ability.ability),
                                    crate::card::AbilityDef::Triggered(t)
                                        if matches!(t.trigger, crate::card::TriggerSpec::ThatExtraTurnStep(_))
                                )
                            {
                                dt.turn = 0;
                            }
                        }
                    }
                    self.players[next.index()].skip_turns -= 1;
                    current = next;
                    continue;
                }
                break next;
            };
            self.player_mut(self.active_player).turns_begun += 1;
            // CR 611.2b: "until your next turn" ends as that turn begins.
            let ends = Duration::UntilYourNextTurn(self.active_player);
            if !self.turn_spell_changes.is_empty() {
                let p = self.active_player;
                self.turn_spell_changes
                    .retain(|tc| tc.until_turn_of != Some(p));
            }
            if let Some(e) = &mut self.exile_casts
                && !e.playable.is_empty()
            {
                let me = u8::try_from(self.active_player.index()).unwrap_or(0);
                e.playable.retain(|pe| {
                    pe.until != crate::card::PlayUntil::UntilYourNextTurn || pe.own_ends != me
                });
            }
            if self.effects.iter().any(|e| e.duration == ends) {
                self.effects.retain(|e| e.duration != ends);
            }
            if self.replacements.iter().any(|e| e.duration == ends) {
                self.replacements.retain(|e| e.duration != ends);
            }
            if self.rules.iter().any(|e| e.duration == ends) {
                self.rules.retain(|e| e.duration != ends);
            }
            if !self.name_rules.is_empty() {
                let p = self.active_player;
                self.name_rules.retain(|r| r.until != p);
            }
            if !self.hand_only_casts.is_empty() {
                let p = self.active_player;
                self.hand_only_casts.retain(|q| *q != p);
            }
            if !self.cast_bans.is_empty() {
                self.cast_bans.retain(|b| b.duration != ends);
            }
            // CR 723.1: a player-controlling effect lasts until the next
            // turn begins, and one waiting applies to the next turn its
            // player takes.
            if !self.player_control.is_empty() {
                let (p, turn) = (self.active_player, self.turn_number);
                self.player_control
                    .retain(|c| c.turn.is_none_or(|t| t == turn));
                for c in &mut self.player_control {
                    if c.controlled == p && c.turn.is_none() {
                        c.turn = Some(turn);
                    }
                }
            }
            if !self.delayed_triggers.is_empty() {
                let p = self.active_player;
                self.delayed_triggers.retain(|d| {
                    !(d.until == crate::state::DelayedUntil::YourNextTurn && d.controller == p)
                });
            }
            if !self.player_grants.is_empty() {
                self.player_grants.retain(|g| g.duration != ends);
            }
            if !self.goads.is_empty() {
                let p = self.active_player;
                self.goads.retain(|(_, by)| *by != p);
            }
            if !self.temp_copies.is_empty() {
                self.end_temp_copies(Some(self.active_player));
            }
            // "During your turn" static abilities (CR 611.3a) change with
            // it; nothing a state-based action looks at does.
            self.version += 1;
            self.cversion += 1;
            self.step = Step::Untap;
            self.emit(Event::TurnBegin {
                turn: self.turn_number,
                player: self.active_player,
            });
        }
        self.flow = Flow::BeginStep;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::test_pool;
    use crate::state::LossReason;

    fn deck(pool: &CardPool, spec: &[(&str, usize)]) -> Vec<CardRef> {
        spec.iter()
            .flat_map(|(name, n)| std::iter::repeat_n(pool.lookup(name).expect(name), *n))
            .collect()
    }

    fn config(pool: &CardPool, seed: u64) -> GameConfig {
        GameConfig {
            decks: vec![
                deck(
                    pool,
                    &[
                        ("Mountain", 12),
                        ("Raging Goblin", 8),
                        ("Lightning Bolt", 8),
                    ],
                ),
                deck(
                    pool,
                    &[("Forest", 12), ("Grizzly Bears", 8), ("Giant Growth", 8)],
                ),
            ],
            starting_life: 20,
            seed,
            logging: true,
            ..GameConfig::default()
        }
    }

    /// Always pick the first option: keep, pass, no attacks. Games end by
    /// decking.
    #[test]
    fn passing_game_ends_by_decking() {
        let pool = Arc::new(test_pool());
        let mut engine = Engine::new(pool.clone(), &config(&pool, 1));
        let mut steps = 0;
        while !engine.is_over() {
            engine.step(0).unwrap();
            steps += 1;
            assert!(steps < 100_000, "game did not end");
        }
        let state = engine.state();
        let loser = state
            .players
            .iter()
            .position(|p| p.lost == Some(LossReason::DrewFromEmptyLibrary))
            .expect("someone decked");
        assert_eq!(
            state.result,
            Some(GameResult::Win {
                winner: state.opponent(PlayerId(u8::try_from(loser).unwrap()))
            })
        );
        // 28-card decks, 7 drawn: the first player to run out draws on their
        // 22nd draw step.
        assert!(state.turn_number >= 40, "turn {}", state.turn_number);
    }

    #[test]
    fn same_seed_and_actions_replay_identically() {
        let pool = Arc::new(test_pool());
        let cfg = config(&pool, 7);
        let mut a = Engine::new(pool.clone(), &cfg);
        // Alternate between the last and first options to exercise casting
        // and attacking without an RNG.
        let mut i = 0u32;
        while !a.is_over() && i < 4000 {
            let n = u32::try_from(a.current().decision().unwrap().options.len()).unwrap();
            let choice = if i.is_multiple_of(3) { n - 1 } else { i % n };
            a.step(choice).unwrap();
            i += 1;
        }
        let record = crate::record::GameRecord::from_engine(&a, &pool, &cfg);
        let b = record.replay(pool.clone(), true).unwrap();
        assert_eq!(a.state().version, b.state().version);
        assert_eq!(a.state().turn_number, b.state().turn_number);
        assert_eq!(a.state().log.len(), b.state().log.len());
        for (p, q) in a.state().players.iter().zip(&b.state().players) {
            assert_eq!(p.life, q.life);
            assert_eq!(p.hand.len(), q.hand.len());
            assert_eq!(p.library.len(), q.library.len());
        }
    }

    #[test]
    fn objects_are_conserved() {
        let pool = Arc::new(test_pool());
        let cfg = config(&pool, 3);
        let mut e = Engine::new(pool.clone(), &cfg);
        let total = cfg.decks.iter().map(Vec::len).sum::<usize>();
        let mut i = 0u32;
        while !e.is_over() && i < 3000 {
            let s = e.state();
            let in_zones: usize = s
                .players
                .iter()
                .map(|p| p.library.len() + p.hand.len() + p.graveyard.len() + p.exile.len())
                .sum::<usize>()
                + s.battlefield.len()
                + s.stack.len();
            let abilities = s
                .stack
                .iter()
                .filter(|id| s.objects[**id].kind == ObjKind::Ability)
                .count();
            assert_eq!(
                in_zones - abilities,
                total,
                "zone lists lost or duplicated objects"
            );
            assert_eq!(
                s.objects.len() - abilities,
                total,
                "arena out of sync with zones"
            );
            let n = u32::try_from(e.current().decision().unwrap().options.len()).unwrap();
            e.step((i * 7) % n).unwrap();
            i += 1;
        }
    }

    #[test]
    fn bad_choice_is_rejected() {
        let pool = Arc::new(test_pool());
        let mut e = Engine::new(pool.clone(), &config(&pool, 1));
        let n = e.current().decision().unwrap().options.len();
        assert!(matches!(
            e.step(u32::try_from(n).unwrap()),
            Err(EngineError::BadChoice { .. })
        ));
    }

    #[test]
    fn divisions_give_each_target_at_least_one() {
        // CR 601.2d.
        assert_eq!(casting::divisions(3, 2), vec![vec![1, 2], vec![2, 1]]);
        assert_eq!(casting::divisions(3, 3), vec![vec![1, 1, 1]]);
        assert!(casting::divisions(2, 3).is_empty());
        assert_eq!(casting::divisions(5, 2).len(), 4);
        // Past the option cap: one heavy target each, and the even split.
        let many = casting::divisions(30, 6);
        assert_eq!(many.len(), 7);
        assert!(
            many.iter()
                .all(|d| d.iter().sum::<u32>() == 30 && d.iter().all(|n| *n >= 1))
        );
        assert!(many.contains(&vec![5; 6]));
    }
}
