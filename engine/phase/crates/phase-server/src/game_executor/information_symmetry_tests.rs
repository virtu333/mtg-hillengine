//! Information symmetry: what a seat is sent must not depend on cards it can't see.
//!
//! CR 400.2 + CR 401.2 + CR 402.3: a player's hand and library are hidden, so
//! two games that differ only in which cards are hidden in another player's
//! hand and library must look the same to the observer. Two such games are
//! driven in lockstep through the real engine with fixed stops on (the team
//! server's setting): same seed, same object ids, same public actions. Only
//! seat 1's hidden cards differ. After every submission, seat 0's
//! `StateUpdate` (built by `build_state_update_message`, as the shared server
//! builds it) and the spectator's must serialize identically in both games.
//!
//! The script covers the tells fixed in this module's change:
//! - a filtered discard ("discard a creature card") whose matching cards
//!   differ (one in game A, two in game B) must prompt in both games, and the
//!   prompt must not list the candidates or their number to anyone else;
//! - a stated-quality library search with matches in game A and none in game
//!   B must prompt in both games, without candidates for anyone else;
//! - a Resolve All run by seat 0 must stop for seat 1 in both games, whether
//!   or not seat 1 holds a response (an instant in game A, none in game B);
//! - seat 1's draw differs between the games.
//!
//! A second script covers ids: a card everyone saw on the stack is shuffled
//! into its owner's library and the owner draws. The games differ only in where
//! the shuffle put that card, so the other seat and a spectator must not be
//! able to tell whether it was drawn, which they could while hidden cards kept
//! their rules ids (`engine::game::concealment`).

use std::collections::VecDeque;

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::types::ability::{CardSelectionMode, Effect, QuantityExpr, TargetFilter, TypedFilter};
use engine::types::actions::GameAction;
use engine::types::game_state::{AutoPassRequest, CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaColor, ManaCost, ManaCostShard};
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;
use engine::types::InteractionSessionId;
use serde_json::Value;
use server_core::session::ActionResult;
use server_core::FullSessionKey;

use super::StateUpdateSource;

const ITERATION_CAP: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum World {
    /// Seat 1 holds an instant it could cast (Shock), one creature card in
    /// hand at the discard, and a creature card in its library at the search.
    A,
    /// Seat 1 holds no instant, two creature cards in hand at the discard,
    /// and no creature card in its library at the search.
    B,
}

#[derive(Clone, Debug, PartialEq)]
enum Intent {
    Cast(ObjectId),
    ResolveAll,
}

struct SymmetryGame {
    runner: GameRunner,
    /// Seat 0's plays in its main phase: two spells, then Resolve All.
    seat0: VecDeque<Intent>,
    /// Seat 1's plays in its main phase with an empty stack.
    seat1: VecDeque<Intent>,
    /// The creature card seat 1 discards; the same object in both games.
    discarded: ObjectId,
    discard_prompts: Vec<usize>,
    search_prompts: Vec<usize>,
    seat1_passes_over_resolve_all: usize,
}

fn cost(shard: ManaCostShard, generic: u32) -> ManaCost {
    ManaCost::Cost {
        shards: vec![shard],
        generic,
    }
}

fn build(world: World) -> SymmetryGame {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);

    // Seat 0: two Plains and two instants for the Resolve All run.
    scenario.add_basic_land(P0, ManaColor::White);
    scenario.add_basic_land(P0, ManaColor::White);
    let blessings: Vec<ObjectId> = (0..2)
        .map(|_| {
            scenario
                .add_spell_to_hand_from_oracle(P0, "Small Blessing", true, "You gain 1 life.")
                .with_mana_cost(cost(ManaCostShard::White, 0))
                .id()
        })
        .collect();
    scenario.with_library_top(P0, &["Seat 0 Card 1", "Seat 0 Card 2"]);

    // Seat 1's public board: one land of each color it casts with.
    scenario.add_basic_land(P1, ManaColor::Black);
    scenario.add_basic_land(P1, ManaColor::Green);
    scenario.add_basic_land(P1, ManaColor::Red);

    // Every card in seat 1's hand and library goes through its printed face
    // (`from_oracle_text` runs `apply_card_face_to_object`), as deck loading
    // writes every dealt card, so no card differs from another in how it was
    // built, only in what it is.

    // Seat 1's spells, the same in both games (public once cast).
    let purge = scenario
        .add_spell_to_hand(P1, "Purge", false)
        .with_mana_cost(cost(ManaCostShard::Black, 0))
        .from_oracle_text("")
        .with_ability(Effect::Discard {
            count: QuantityExpr::Fixed { value: 1 },
            target: TargetFilter::Controller,
            selection: CardSelectionMode::Chosen,
            unless_filter: None,
            filter: Some(TargetFilter::Typed(TypedFilter::creature())),
        })
        .id();
    let seek = scenario
        .add_spell_to_hand_from_oracle(
            P1,
            "Seek",
            false,
            "Search your library for a creature card, reveal it, put it into your hand, then shuffle.",
        )
        .with_mana_cost(cost(ManaCostShard::Green, 0))
        .id();
    // The creature card seat 1 discards: the same card in both games.
    let discarded = scenario
        .add_creature_to_hand(P1, "Grizzly Bears", 2, 2)
        .with_mana_cost(cost(ManaCostShard::Green, 1))
        .from_oracle_text("")
        .id();

    // Seat 1's hidden cards: one object per slot in both games, so ids match.
    match world {
        World::A => {
            scenario
                .add_spell_to_hand_from_oracle(
                    P1,
                    "Shock",
                    true,
                    "Shock deals 2 damage to any target.",
                )
                .with_mana_cost(cost(ManaCostShard::Red, 0));
            scenario.add_land_to_hand(P1, "Island").from_oracle_text("");
        }
        World::B => {
            scenario.add_land_to_hand(P1, "Forest").from_oracle_text("");
            scenario
                .add_creature_to_hand(P1, "Hill Giant", 3, 3)
                .with_mana_cost(cost(ManaCostShard::Red, 3))
                .from_oracle_text("");
        }
    }
    // Library, bottom first; the last card added is the top, which seat 1
    // draws on its turn.
    scenario
        .add_land_to_library_top(P1, "Plains")
        .from_oracle_text("");
    scenario
        .add_land_to_library_top(P1, "Plains")
        .from_oracle_text("");
    match world {
        World::A => {
            scenario
                .add_creature_to_library_top(P1, "Elvish Mystic", 1, 1)
                .with_mana_cost(cost(ManaCostShard::Green, 0))
                .from_oracle_text("{T}: Add {G}.");
            scenario
                .add_spell_to_library_top(P1, "Opt", true)
                .with_mana_cost(cost(ManaCostShard::Blue, 0))
                .from_oracle_text("Scry 1.\nDraw a card.");
        }
        World::B => {
            scenario
                .add_land_to_library_top(P1, "Mountain")
                .from_oracle_text("");
            scenario
                .add_land_to_library_top(P1, "Swamp")
                .from_oracle_text("");
        }
    }

    let mut runner = scenario.build();
    {
        let state = runner.state_mut();
        // The team server stamps fixed stops on every game it creates.
        state.format_config.fixed_stops = true;
        state.log_player_names = vec!["Seat 0".into(), "Seat 1".into()];
        engine::game::interaction::bind_interaction_authority(
            state,
            InteractionSessionId("SYMMETRY".into()),
        )
        .expect("bind interaction authority");
    }

    SymmetryGame {
        runner,
        seat0: VecDeque::from([
            Intent::Cast(blessings[0]),
            Intent::Cast(blessings[1]),
            Intent::ResolveAll,
        ]),
        seat1: VecDeque::from([Intent::Cast(purge), Intent::Cast(seek)]),
        discarded,
        discard_prompts: Vec::new(),
        search_prompts: Vec::new(),
        seat1_passes_over_resolve_all: 0,
    }
}

impl SymmetryGame {
    fn cast(&self, object_id: ObjectId) -> GameAction {
        GameAction::CastSpell {
            object_id,
            card_id: self.runner.state().objects[&object_id].card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        }
    }

    /// The scripted game is over once both seats have made every play and
    /// seat 1 holds priority in its main phase with an empty stack.
    fn finished(&self) -> bool {
        let state = self.runner.state();
        self.seat0.is_empty()
            && self.seat1.is_empty()
            && state.active_player == P1
            && state.phase == Phase::PreCombatMain
            && state.stack.is_empty()
            && matches!(state.waiting_for, WaitingFor::Priority { player } if player == P1)
    }

    /// The next submission, read from public state and each seat's own plan.
    fn next_action(&mut self) -> GameAction {
        let state = self.runner.state();
        match &state.waiting_for {
            WaitingFor::Priority { player } if *player == P0 => {
                let own_main = state.active_player == P0 && state.phase == Phase::PreCombatMain;
                match own_main.then(|| self.seat0.pop_front()).flatten() {
                    Some(Intent::Cast(spell)) => self.cast(spell),
                    Some(Intent::ResolveAll) => GameAction::SetAutoPass {
                        mode: AutoPassRequest::UntilStackEmpty,
                    },
                    None => GameAction::PassPriority,
                }
            }
            WaitingFor::Priority { player } if *player == P1 => {
                let own_main = state.active_player == P1
                    && state.phase == Phase::PreCombatMain
                    && state.stack.is_empty();
                if state.active_player == P0 && !state.stack.is_empty() {
                    self.seat1_passes_over_resolve_all += 1;
                }
                match own_main.then(|| self.seat1.pop_front()).flatten() {
                    Some(Intent::Cast(spell)) => self.cast(spell),
                    Some(Intent::ResolveAll) => unreachable!("seat 1 runs no Resolve All"),
                    None => GameAction::PassPriority,
                }
            }
            WaitingFor::DiscardChoice { player, cards, .. } if *player == P1 => {
                self.discard_prompts.push(cards.len());
                GameAction::SelectCards {
                    cards: vec![self.discarded],
                }
            }
            WaitingFor::SearchChoice { player, cards, .. } if *player == P1 => {
                self.search_prompts.push(cards.len());
                // CR 701.23b: a search for a stated quality may find nothing.
                GameAction::SelectCards { cards: vec![] }
            }
            WaitingFor::DeclareAttackers { .. } => GameAction::DeclareAttackers {
                attacks: vec![],
                bands: vec![],
            },
            WaitingFor::DeclareBlockers { .. } => GameAction::DeclareBlockers {
                assignments: vec![],
            },
            _ => panic!(
                "unscripted prompt WaitingFor::{} in phase {:?}",
                self.runner.waiting_for_kind(),
                state.phase
            ),
        }
    }
}

/// The session tail (`GameSession::handle_action_with_card_db_outcome`): the
/// post-action state, its events and log, and the legal actions computed from it.
fn server_action_result(
    state: &engine::types::game_state::GameState,
    events: Vec<engine::types::events::GameEvent>,
    log_entries: Vec<engine::types::log::GameLogEntry>,
) -> ActionResult {
    let (legal_actions, spell_costs, by_object) = engine::ai_support::legal_actions_full(state);
    let auto_pass = engine::ai_support::auto_pass_recommended(state, &legal_actions);
    (
        state.clone(),
        events,
        legal_actions,
        log_entries,
        auto_pass,
        spell_costs,
        by_object,
    )
}

/// What seat 0 and a spectator are sent for this revision.
fn observer_payloads(result: &ActionResult, revision: u64) -> [Value; 2] {
    payloads_for(result, revision, P0)
}

/// What `seat` and a spectator are sent for this revision.
fn payloads_for(result: &ActionResult, revision: u64, seat: PlayerId) -> [Value; 2] {
    let source = StateUpdateSource::from_result(result, revision)
        .guarded("SYMMETRY")
        .expect("the snapshot guard admits the scripted board");
    let full_key = FullSessionKey {
        game_code: "SYMMETRY".into(),
        generation: 1,
    };
    let seat0 = crate::build_state_update_message(
        &source,
        &full_key,
        seat,
        Vec::new(),
        &source.state.eliminated_players,
    );
    let spectator = crate::build_spectator_state_update_message(
        &full_key,
        source.state,
        &source.events,
        source.log_entries,
        revision,
    )
    .expect("spectator update builds");
    [
        serde_json::to_value(seat0).expect("seat update serializes"),
        serde_json::to_value(spectator).expect("spectator update serializes"),
    ]
}

/// Every place two JSON documents differ (up to `LIMIT`), as a JSON pointer
/// and both values.
fn differences(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    const LIMIT: usize = 40;
    fn brief(value: Option<&Value>) -> String {
        let text = value.map_or_else(|| "(absent)".to_string(), Value::to_string);
        text.chars().take(300).collect()
    }
    if out.len() >= LIMIT {
        return;
    }
    match (a, b) {
        (Value::Object(left), Value::Object(right)) => {
            for key in left
                .keys()
                .chain(right.keys().filter(|key| !left.contains_key(*key)))
            {
                let path = format!("{path}/{key}");
                match (left.get(key), right.get(key)) {
                    (Some(l), Some(r)) => differences(&path, l, r, out),
                    (l, r) => out.push(format!("{path}: {} vs {}", brief(l), brief(r))),
                }
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            for (index, (l, r)) in left.iter().zip(right).enumerate() {
                differences(&format!("{path}/{index}"), l, r, out);
            }
            if left.len() != right.len() {
                out.push(format!("{path}: length {} vs {}", left.len(), right.len()));
            }
        }
        _ if a != b => out.push(format!("{path}: {} vs {}", brief(Some(a)), brief(Some(b)))),
        _ => {}
    }
}

/// Records every difference between game A's and game B's payloads.
fn compare(label: &str, payloads: &[[Value; 2]; 2], leaks: &mut Vec<String>) {
    for (viewer, (a, b)) in ["the observing seat", "spectator"]
        .iter()
        .zip(payloads[0].iter().zip(&payloads[1]))
    {
        let mut found = Vec::new();
        differences("", a, b, &mut found);
        leaks.extend(
            found
                .into_iter()
                .map(|difference| format!("{label}, {viewer}: {difference}")),
        );
    }
}

#[test]
fn observers_are_sent_the_same_updates_whatever_seat_1_holds() {
    let mut games = [build(World::A), build(World::B)];
    let mut revision = 0u64;
    let mut leaks = Vec::new();
    let initial = games.each_ref().map(|game| {
        observer_payloads(
            &server_action_result(game.runner.state(), Vec::new(), Vec::new()),
            revision,
        )
    });
    compare("before any action", &initial, &mut leaks);

    let mut steps = 0;
    while !games[0].finished() {
        assert!(
            steps < ITERATION_CAP,
            "the script did not finish within {ITERATION_CAP} submissions"
        );
        steps += 1;
        revision += 1;
        let actions = [games[0].next_action(), games[1].next_action()];
        assert_eq!(
            actions[0],
            actions[1],
            "step {steps}: the games asked for different submissions (A waits on {}, B on {})",
            games[0].runner.waiting_for_kind(),
            games[1].runner.waiting_for_kind(),
        );
        let payloads = games.each_mut().map(|game| {
            let applied = game.runner.act(actions[0].clone()).unwrap_or_else(|error| {
                panic!("step {steps}: {:?} rejected: {error:?}", actions[0])
            });
            observer_payloads(
                &server_action_result(game.runner.state(), applied.events, applied.log_entries),
                revision,
            )
        });
        compare(
            &format!("step {steps} ({:?})", actions[0]),
            &payloads,
            &mut leaks,
        );
    }
    assert!(games[1].finished(), "both games end together");
    assert!(
        leaks.is_empty(),
        "what an observer is sent depends on seat 1's hidden cards:\n{}",
        leaks.join("\n")
    );

    // The script reached every tell it claims to cover, in both games.
    let [a, b] = &games;
    assert_eq!(
        (a.discard_prompts.as_slice(), b.discard_prompts.as_slice()),
        (&[1][..], &[2][..]),
        "the discard prompted with one eligible card in A and two in B"
    );
    assert_eq!(
        (a.search_prompts.as_slice(), b.search_prompts.as_slice()),
        (&[1][..], &[0][..]),
        "the search prompted with a match in A and none in B"
    );
    assert_eq!(
        a.seat1_passes_over_resolve_all, 2,
        "seat 1 passed over each of seat 0's spells in the Resolve All run"
    );
    assert_eq!(
        b.seat1_passes_over_resolve_all,
        a.seat1_passes_over_resolve_all
    );
    for game in &games {
        let state = game.runner.state();
        assert!(state.players[1].graveyard.contains(&game.discarded));
        assert_eq!(state.players[0].life, 22, "both blessings resolved");
    }
}

const HOMING_BEACON: &str = "You gain 1 life. Shuffle Homing Beacon into its owner's library.";

/// Seat 0 holds Homing Beacon (it shuffles itself into seat 0's library as it
/// resolves) and a "Draw a card." spell, with three Islands; its library holds
/// three lands.
fn beacon_game() -> (engine::game::scenario::GameRunner, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    for _ in 0..3 {
        scenario.add_basic_land(P0, ManaColor::Blue);
    }
    let beacon = scenario
        .add_spell_to_hand_from_oracle(P0, "Homing Beacon", false, HOMING_BEACON)
        .with_mana_cost(cost(ManaCostShard::Blue, 0))
        .id();
    let study = scenario
        .add_spell_to_hand_from_oracle(P0, "Quick Study", false, "Draw a card.")
        .with_mana_cost(cost(ManaCostShard::Blue, 0))
        .id();
    for name in ["Library Land 1", "Library Land 2", "Library Land 3"] {
        scenario
            .add_land_to_library_top(P0, name)
            .from_oracle_text("");
    }
    let mut runner = scenario.build();
    let state = runner.state_mut();
    state.format_config.fixed_stops = true;
    state.log_player_names = vec!["Seat 0".into(), "Seat 1".into()];
    engine::game::interaction::bind_interaction_authority(
        state,
        InteractionSessionId("SYMMETRY".into()),
    )
    .expect("bind interaction authority");
    (runner, beacon, study)
}

#[test]
fn observers_cannot_follow_a_card_by_its_id_through_a_shuffle_into_a_hand() {
    let mut games = [beacon_game(), beacon_game()];
    let (beacon, study) = (games[0].1, games[0].2);
    let mut leaks = Vec::new();
    let mut revision = 0u64;

    for (game, on_top) in games.iter_mut().zip([true, false]) {
        game.0.cast(beacon).resolve();
        assert_eq!(game.0.state().objects[&beacon].zone, Zone::Library);
        // The shuffle is hidden: game A's put the beacon on top, game B's at the bottom.
        let library = &mut game.0.state_mut().players[0].library;
        library.retain(|id| *id != beacon);
        if on_top {
            library.push_front(beacon);
        } else {
            library.push_back(beacon);
        }
    }
    let shuffled = games.each_ref().map(|game| {
        payloads_for(
            &server_action_result(game.0.state(), Vec::new(), Vec::new()),
            revision,
            P1,
        )
    });
    compare("after the shuffle", &shuffled, &mut leaks);

    // Seat 0 casts the draw spell and both seats pass: the spell resolves.
    let cast = GameAction::CastSpell {
        object_id: study,
        card_id: games[0].0.state().objects[&study].card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    };
    for action in [cast, GameAction::PassPriority, GameAction::PassPriority] {
        revision += 1;
        let payloads = games.each_mut().map(|game| {
            let applied = game
                .0
                .act(action.clone())
                .unwrap_or_else(|error| panic!("{action:?} rejected: {error:?}"));
            payloads_for(
                &server_action_result(game.0.state(), applied.events, applied.log_entries),
                revision,
                P1,
            )
        });
        compare(&format!("{action:?}"), &payloads, &mut leaks);
    }
    assert_eq!(
        games[0].0.state().objects[&beacon].zone,
        Zone::Hand,
        "reach guard: game A drew the beacon"
    );
    assert_eq!(games[1].0.state().objects[&beacon].zone, Zone::Library);
    let plain = games.each_ref().map(|game| {
        serde_json::to_value(server_core::filter_state_for_player(game.0.state(), P1)).unwrap()
    });
    assert_ne!(
        plain[0], plain[1],
        "reach guard: before concealment, seat 1's projection told the games apart"
    );
    assert!(
        leaks.is_empty(),
        "what an observer is sent tells whether the beacon was drawn:\n{}",
        leaks.join("\n")
    );
}

/// Narset, Parter of Veils' −2 as a sorcery: a private look whose kept card is
/// revealed (audit item 6).
const NARSET_MINUS_TWO: &str = "Look at the top four cards of your library. You may reveal a noncreature, nonland card from among them and put it into your hand. Put the rest on the bottom of your library in a random order.";

/// Seat 0 holds the look spell. The top four cards of its library are the kept
/// Opt in both games; the other three differ between the games (game B has no
/// other eligible card), with the same object ids.
fn narset_game(world: World) -> (GameRunner, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let look = scenario
        .add_spell_to_hand_from_oracle(P0, "Narset's Look", false, NARSET_MINUS_TWO)
        .with_mana_cost(ManaCost::zero())
        .id();
    // Library, bottom first; the last card added is the top.
    for name in ["Deep Land 1", "Deep Land 2"] {
        scenario
            .add_land_to_library_top(P0, name)
            .from_oracle_text("");
    }
    match world {
        World::A => {
            scenario
                .add_spell_to_library_top(P0, "Shock", true)
                .with_mana_cost(cost(ManaCostShard::Red, 0))
                .from_oracle_text("Shock deals 2 damage to any target.");
            scenario
                .add_creature_to_library_top(P0, "Grizzly Bears", 2, 2)
                .with_mana_cost(cost(ManaCostShard::Green, 1))
                .from_oracle_text("");
            scenario
                .add_land_to_library_top(P0, "Island")
                .from_oracle_text("");
        }
        World::B => {
            scenario
                .add_land_to_library_top(P0, "Mountain")
                .from_oracle_text("");
            scenario
                .add_land_to_library_top(P0, "Forest")
                .from_oracle_text("");
            scenario
                .add_creature_to_library_top(P0, "Hill Giant", 3, 3)
                .with_mana_cost(cost(ManaCostShard::Red, 3))
                .from_oracle_text("");
        }
    }
    let opt = scenario
        .add_spell_to_library_top(P0, "Opt", true)
        .with_mana_cost(cost(ManaCostShard::Blue, 0))
        .from_oracle_text("Scry 1.\nDraw a card.")
        .id();
    let mut runner = scenario.build();
    let state = runner.state_mut();
    state.format_config.fixed_stops = true;
    state.log_player_names = vec!["Seat 0".into(), "Seat 1".into()];
    engine::game::interaction::bind_interaction_authority(
        state,
        InteractionSessionId("SYMMETRY".into()),
    )
    .expect("bind interaction authority");
    (runner, look, opt)
}

#[test]
fn observers_see_only_the_card_a_look_reveals() {
    let mut games = [narset_game(World::A), narset_game(World::B)];
    let (look, opt) = (games[0].1, games[0].2);
    let mut leaks = Vec::new();
    let mut revision = 0u64;
    let mut kept_prompts = 0;
    let mut cast = false;

    for step in 1..=ITERATION_CAP {
        let state = games[0].0.state();
        let action = match &state.waiting_for {
            WaitingFor::Priority { player } if *player == P0 && !cast => {
                cast = true;
                GameAction::CastSpell {
                    object_id: look,
                    card_id: state.objects[&look].card_id,
                    targets: vec![],
                    payment_mode: CastPaymentMode::Auto,
                }
            }
            WaitingFor::Priority { .. } if cast && state.stack.is_empty() => break,
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::DigChoice { player, .. } if *player == P0 => {
                kept_prompts += 1;
                GameAction::SelectCards { cards: vec![opt] }
            }
            other => panic!("step {step}: unscripted prompt {other:?}"),
        };
        revision += 1;
        let payloads = games.each_mut().map(|game| {
            let applied = game
                .0
                .act(action.clone())
                .unwrap_or_else(|error| panic!("step {step}: {action:?} rejected: {error:?}"));
            payloads_for(
                &server_action_result(game.0.state(), applied.events, applied.log_entries),
                revision,
                P1,
            )
        });
        compare(&format!("step {step} ({action:?})"), &payloads, &mut leaks);
    }

    assert_eq!(kept_prompts, 1, "reach guard: the look prompted once");
    for game in &games {
        assert_eq!(game.0.state().objects[&opt].zone, Zone::Hand);
    }
    let seat1_view = server_core::filter_state_for_player(games[0].0.state(), P1);
    assert_eq!(
        seat1_view.objects.get(&opt).map(|o| o.name.as_str()),
        Some("Opt"),
        "the kept card was revealed, so seat 1 can name it in seat 0's hand"
    );
    assert!(
        leaks.is_empty(),
        "what an observer is sent depends on the cards seat 0 only looked at:\n{}",
        leaks.join("\n")
    );
}
