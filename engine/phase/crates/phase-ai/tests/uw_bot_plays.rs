//! Fork: plays a UW Control bot made in a team game (2026-12-15), on real cards.
//! Loads the real card export and skips when it isn't generated.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use engine::database::CardDatabase;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::counter::CounterType;
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;
use phase_ai::auto_play::run_ai_actions_bounded;
use phase_ai::config::{create_config, AiConfig, AiDifficulty, Platform};
use phase_ai::search::score_candidates;
use rand::rngs::SmallRng;
use rand::SeedableRng;

const DIFFICULTIES: [AiDifficulty; 3] = [
    AiDifficulty::Easy,
    AiDifficulty::Medium,
    AiDifficulty::VeryHard,
];

fn load_db() -> Option<CardDatabase> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../client/public/card-data.json");
    path.exists()
        .then(|| CardDatabase::from_export(&path).expect("card export loads"))
}

/// The configs a team game uses: with and without hand reading.
fn configs(difficulty: AiDifficulty) -> [AiConfig; 2] {
    let plain = create_config(difficulty, Platform::Native);
    [plain.clone(), plain.with_hand_reading(0.5, 0)]
}

/// Runs P1 as the AI for up to `n` actions while P0 only passes.
fn step(state: &mut GameState, config: &AiConfig, n: usize) -> Vec<String> {
    let players: HashSet<PlayerId> = [P1].into_iter().collect();
    let configs: HashMap<PlayerId, AiConfig> = [(P1, config.clone())].into_iter().collect();
    let session = phase_ai::session::AiSession::arc_from_game(state);
    let mut rng = SmallRng::seed_from_u64(7);
    let mut log = Vec::new();
    for _ in 0..n {
        if matches!(state.waiting_for, WaitingFor::Priority { player } if player == P0) {
            engine::game::engine::apply(state, P0, GameAction::PassPriority).expect("P0 passes");
            log.push("P0 passes".to_string());
            continue;
        }
        let run = run_ai_actions_bounded(state, &players, &configs, &mut rng, &session, 1);
        let Some(result) = run.results.first() else {
            break;
        };
        log.push(format!("{:?}", result.action));
    }
    log
}

fn libraries(scenario: &mut GameScenario, db: &CardDatabase) {
    for _ in 0..5 {
        scenario.add_real_card(P0, "Island", Zone::Library, db);
        scenario.add_real_card(P1, "Plains", Zone::Library, db);
    }
}

fn give_priority(runner: &mut GameRunner, active: PlayerId, turn: u32) {
    let state = runner.state_mut();
    state.active_player = active;
    state.priority_player = P1;
    state.turn_number = turn;
    state.waiting_for = WaitingFor::Priority { player: P1 };
}

fn names(state: &GameState, ids: &[ObjectId]) -> Vec<String> {
    ids.iter()
        .map(|id| state.objects[id].name.clone())
        .collect()
}

fn hand(state: &GameState, player: PlayerId) -> Vec<String> {
    names(
        state,
        &state.players[player.0 as usize]
            .hand
            .iter()
            .copied()
            .collect::<Vec<_>>(),
    )
}

fn graveyard(state: &GameState, player: PlayerId) -> Vec<String> {
    names(
        state,
        &state.players[player.0 as usize]
            .graveyard
            .iter()
            .copied()
            .collect::<Vec<_>>(),
    )
}

fn fountainport_board(db: &CardDatabase, active: PlayerId, phase: Phase) -> GameRunner {
    let mut scenario = GameScenario::new();
    scenario.at_phase(phase);
    scenario.add_real_card(P0, "Island", Zone::Battlefield, db);
    libraries(&mut scenario, db);
    scenario.add_real_card(P1, "Fountainport", Zone::Battlefield, db);
    for _ in 0..3 {
        scenario.add_real_card(P1, "Plains", Zone::Battlefield, db);
    }
    let mut runner = scenario.build();
    give_priority(&mut runner, active, 6);
    runner
}

fn fish_score_over_pass(state: &GameState, config: &AiConfig) -> f64 {
    let scores = score_candidates(state, P1, config);
    let pass = scores
        .iter()
        .find(|(action, _)| matches!(action, GameAction::PassPriority))
        .expect("pass is offered")
        .1;
    // Fountainport's abilities: 0 mana, 1 draw, 2 Fish, 3 Treasure.
    let fish = scores
        .iter()
        .find(|(action, _)| {
            matches!(action, GameAction::ActivateAbility { source_id, ability_index: 2, .. }
                if state.objects[source_id].name == "Fountainport")
        })
        .expect("the Fish ability is offered")
        .1;
    fish - pass
}

/// Fountainport's "{3}, {T}, Pay 1 life: Create a 1/1 blue Fish creature token" waits for the
/// opponent's end step: the mana stays up through their turn, and the Fish can attack on the
/// AI's next turn either way.
#[test]
fn fountainport_fish_waits_for_the_opponents_end_step() {
    let Some(db) = load_db() else { return };
    for difficulty in DIFFICULTIES {
        for config in configs(difficulty) {
            for (active, phase) in [
                (P1, Phase::PreCombatMain),
                (P1, Phase::PostCombatMain),
                (P1, Phase::End),
                (P0, Phase::Upkeep),
                (P0, Phase::PreCombatMain),
            ] {
                let mut runner = fountainport_board(&db, active, phase);
                let margin = fish_score_over_pass(runner.state_mut(), &config);
                assert!(
                    margin < 0.0,
                    "{difficulty:?} makes the Fish on {active:?}'s {phase:?} (margin {margin})"
                );
            }
            // The heuristic Easy bot prices the Fish near Pass everywhere, so it only has to
            // like the end step better than its own main phase.
            let mut runner = fountainport_board(&db, P0, Phase::End);
            let margin = fish_score_over_pass(runner.state_mut(), &config);
            let mut own_main = fountainport_board(&db, P1, Phase::PreCombatMain);
            let held = fish_score_over_pass(own_main.state_mut(), &config);
            let floor = if difficulty == AiDifficulty::Easy {
                held
            } else {
                0.0
            };
            assert!(
                margin > floor,
                "{difficulty:?} holds the Fish at the opponent's end step (margin {margin})"
            );
        }
    }
}

/// Seam Rip's enters trigger is exiling the opponent's only creature. Get Lost on that same
/// creature in response spends a card for nothing.
#[test]
fn get_lost_is_not_cast_on_a_creature_seam_rip_is_exiling() {
    let Some(db) = load_db() else { return };
    for difficulty in DIFFICULTIES {
        for config in configs(difficulty) {
            let mut scenario = GameScenario::new();
            scenario.at_phase(Phase::PreCombatMain);
            let siren = scenario.add_real_card(P0, "Spyglass Siren", Zone::Battlefield, &db);
            for _ in 0..4 {
                scenario.add_real_card(P0, "Island", Zone::Battlefield, &db);
            }
            libraries(&mut scenario, &db);
            let seam_rip = scenario.add_real_card(P1, "Seam Rip", Zone::Hand, &db);
            scenario.add_real_card(P1, "Get Lost", Zone::Hand, &db);
            scenario.add_real_card(P1, "Floodfarm Verge", Zone::Battlefield, &db);
            scenario.add_real_card(P1, "Plains", Zone::Battlefield, &db);
            scenario.add_real_card(P1, "Plains", Zone::Battlefield, &db);
            scenario.add_real_card(P1, "Island", Zone::Battlefield, &db);
            let mut runner = scenario.build();
            give_priority(&mut runner, P1, 5);
            let state = runner.state_mut();
            state
                .objects
                .get_mut(&siren)
                .unwrap()
                .counters
                .insert(CounterType::Plus1Plus1, 1);
            engine::game::layers::flush_layers(state);

            // Cast Seam Rip and let it resolve, so its trigger targets the Siren.
            let card_id = state.objects[&seam_rip].card_id;
            engine::game::engine::apply(
                state,
                P1,
                GameAction::CastSpell {
                    object_id: seam_rip,
                    card_id,
                    targets: vec![],
                    payment_mode: Default::default(),
                },
            )
            .expect("Seam Rip is cast");
            for _ in 0..4 {
                if state.stack.iter().any(|entry| entry.id != seam_rip) {
                    break;
                }
                if let WaitingFor::Priority { player } = state.waiting_for {
                    engine::game::engine::apply(state, player, GameAction::PassPriority)
                        .expect("pass");
                }
            }
            assert!(
                !state.stack.is_empty() && state.battlefield.contains(&seam_rip),
                "Seam Rip's trigger is on the stack"
            );

            let log = step(state, &config, 8);
            assert!(
                hand(state, P1).iter().any(|name| name == "Get Lost"),
                "{difficulty:?} read={}: Get Lost spent on the Siren Seam Rip was exiling: {log:?}",
                config.hand_reading.is_some()
            );
        }
    }
}

/// Dave saw Get Lost go to Dream Beavers (1/1 flier) over Spyglass Siren with a +1/+1 counter.
/// Not reproduced: when the bot casts it here, it takes the Siren.
#[test]
fn get_lost_takes_the_bigger_flier() {
    let Some(db) = load_db() else { return };
    let mut sirens_taken = 0;
    for difficulty in DIFFICULTIES {
        for config in configs(difficulty) {
            for active in [P1, P0] {
                let mut scenario = GameScenario::new();
                scenario.at_phase(if active == P1 {
                    Phase::PreCombatMain
                } else {
                    Phase::End
                });
                let siren = scenario.add_real_card(P0, "Spyglass Siren", Zone::Battlefield, &db);
                scenario.add_real_card(P0, "Dream Beavers", Zone::Battlefield, &db);
                for _ in 0..3 {
                    scenario.add_real_card(P0, "Island", Zone::Battlefield, &db);
                }
                libraries(&mut scenario, &db);
                scenario.add_real_card(P1, "Get Lost", Zone::Hand, &db);
                scenario.add_real_card(P1, "Plains", Zone::Battlefield, &db);
                scenario.add_real_card(P1, "Plains", Zone::Battlefield, &db);
                scenario.add_real_card(P1, "Island", Zone::Battlefield, &db);
                let mut runner = scenario.build();
                give_priority(&mut runner, active, 4);
                let state = runner.state_mut();
                state
                    .objects
                    .get_mut(&siren)
                    .unwrap()
                    .counters
                    .insert(CounterType::Plus1Plus1, 1);
                engine::game::layers::flush_layers(state);
                let log = step(state, &config, 6);
                let dead = graveyard(state, P0);
                sirens_taken += usize::from(dead.iter().any(|name| name == "Spyglass Siren"));
                assert!(
                    !dead.iter().any(|name| name == "Dream Beavers"),
                    "{difficulty:?} read={} active={active:?}: Get Lost took Dream Beavers: {log:?}",
                    config.hand_reading.is_some()
                );
            }
        }
    }
    assert!(
        sirens_taken > 0,
        "no bot cast Get Lost, so this proved nothing"
    );
}

// ---------------------------------------------------------------------------
// Jund Sacrifice bot against Dimir Control (Dave's game, 2026-12-16)
// ---------------------------------------------------------------------------

/// P1 (Jund Sacrifice) on its own turn: a 2/2 out (The Sackville-Bagginses in
/// Dave's game) and Torch the Tower in hand, against P0's untapped Superior
/// Spider-Man (4/4) at 13 life. Every real card is in the engine's committed
/// integration fixture, so the test runs without the client's card data.
fn torch_board(db: &CardDatabase) -> (GameRunner, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    for land in ["Island", "Swamp", "Island", "Swamp"] {
        scenario.add_real_card(P0, land, Zone::Battlefield, db);
    }
    let spider = scenario.add_real_card(P0, "Superior Spider-Man", Zone::Battlefield, db);
    for land in ["Swamp", "Mountain", "Forest", "Swamp"] {
        scenario.add_real_card(P1, land, Zone::Battlefield, db);
    }
    scenario.add_creature(P1, "Sackville Stand-In", 2, 2);
    scenario.add_real_card(P1, "Torch the Tower", Zone::Hand, db);
    for card in ["Greedy Freebooter", "Greedy Freebooter", "Swamp", "Forest"] {
        scenario.add_real_card(P1, card, Zone::Library, db);
    }
    for _ in 0..5 {
        scenario.add_real_card(P0, "Island", Zone::Library, db);
    }
    let mut runner = scenario.build();
    give_priority(&mut runner, P1, 9);
    let state = runner.state_mut();
    state.players[1].lands_played_this_turn = 1;
    state.players[0].life = 13;
    (runner, spider)
}

fn torch_margin(state: &GameState, config: &AiConfig) -> f64 {
    let scores = score_candidates(state, P1, config);
    let score_of = |wanted: &dyn Fn(&GameAction) -> bool| {
        scores
            .iter()
            .find(|(action, _)| wanted(action))
            .map(|(_, score)| *score)
    };
    let pass = score_of(&|action| matches!(action, GameAction::PassPriority)).expect("pass");
    let torch = score_of(&|action| {
        matches!(action, GameAction::CastSpell { object_id, .. }
            if state.objects[object_id].name == "Torch the Tower")
    })
    .expect("Torch the Tower is castable");
    torch - pass
}

/// Dave's game: the bot cast Torch the Tower (2 damage) at a 4/4 with nothing
/// to finish it, once before combat and once after attacking with nothing. The
/// damage wears off at cleanup (CR 514.2), so the card bought nothing. The
/// lookahead used to add each decision's policy score to its line, so the
/// Torch line, which has a target to choose, outscored passing for having
/// that choice.
#[test]
fn torch_the_tower_is_not_spent_on_a_creature_it_cannot_kill() {
    let db = CardDatabase::from_integration_fixture_cached().expect("integration fixture loads");
    for difficulty in [AiDifficulty::Medium, AiDifficulty::VeryHard] {
        for config in configs(difficulty) {
            let (runner, _) = torch_board(&db);
            let margin = torch_margin(runner.state(), &config);
            assert!(
                margin < 0.0,
                "{difficulty:?}: Torch at a 4/4 before combat (margin {margin})"
            );

            // After combat with no attack: nothing can add damage this turn.
            let (mut runner, _) = torch_board(&db);
            let state = runner.state_mut();
            state.phase = Phase::EndCombat;
            let margin = torch_margin(runner.state(), &config);
            assert!(
                margin < 0.0,
                "{difficulty:?}: Torch at a 4/4 after combat (margin {margin})"
            );
        }
    }
}
