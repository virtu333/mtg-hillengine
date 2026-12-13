//! The Theorist, Jace Beleren — "−2: For each opponent, return up to one target
//! artifact or creature that player controls to its owner's hand."
//!
//! CR 115.1 + CR 601.2c: "for each opponent ... up to one target ... that player
//! controls" declares one optional target per opponent, each drawn from that
//! opponent's own permanents. CR 606.4: the loyalty cost is paid on activation.

use engine::game::scenario::{GameScenario, P0, P1};
use engine::types::game_state::WaitingFor;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

const ORACLE: &str = "At the beginning of each opponent's draw step, you draw a card.\n\
+1: Create a 1/1 blue Illusion creature token.\n\
\u{2212}2: For each opponent, return up to one target artifact or creature that player controls to its owner's hand.\n\
\u{2212}6: Draw three cards. Then put X +1/+1 counters on each creature you control, where X is the number of cards in your hand.";

const P2: PlayerId = PlayerId(2);

#[test]
fn minus_two_returns_the_chosen_opponent_creature_and_spares_the_rest() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let theorist = scenario
        .add_planeswalker_from_oracle(P0, "The Theorist, Jace Beleren", "Jace", 4, ORACLE)
        .id();
    let bear = scenario.add_creature(P1, "Opposing Bear", 2, 2).id();
    let other = scenario.add_creature(P1, "Other Bear", 2, 2).id();
    let mine = scenario.add_creature(P0, "My Bear", 2, 2).id();
    let mut runner = scenario.build();

    let outcome = runner.activate(theorist, 1).target_object(bear).resolve();

    outcome.assert_zone(&[bear], Zone::Hand);
    outcome.assert_zone(&[other, mine], Zone::Battlefield);
    assert!(matches!(
        outcome.final_waiting_for(),
        WaitingFor::Priority { .. }
    ));
    assert_eq!(
        runner.state().objects[&theorist].loyalty,
        Some(2),
        "the -2 loyalty cost is paid"
    );
}

#[test]
fn minus_two_cannot_take_my_own_creature() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let theorist = scenario
        .add_planeswalker_from_oracle(P0, "The Theorist, Jace Beleren", "Jace", 4, ORACLE)
        .id();
    let mine = scenario.add_creature(P0, "My Bear", 2, 2).id();
    let mut runner = scenario.build();

    // CR 115.1: with no opponent artifact or creature there is no target slot
    // at all, so the ability resolves with no targets and my creature stays.
    let outcome = runner.activate(theorist, 1).target_object(mine).resolve();
    assert!(matches!(
        outcome.final_waiting_for(),
        WaitingFor::Priority { .. }
    ));
    outcome.assert_zone(&[mine], Zone::Battlefield);
    assert_eq!(runner.state().objects[&theorist].loyalty, Some(2));
}

#[test]
fn minus_two_takes_one_permanent_from_each_opponent() {
    let mut scenario = GameScenario::new_n_player(3, 7);
    scenario.at_phase(Phase::PreCombatMain);
    let theorist = scenario
        .add_planeswalker_from_oracle(P0, "The Theorist, Jace Beleren", "Jace", 4, ORACLE)
        .id();
    let p1_bear = scenario.add_creature(P1, "P1 Bear", 2, 2).id();
    let p2_bear = scenario.add_creature(P2, "P2 Bear", 2, 2).id();
    let mut runner = scenario.build();

    let outcome = runner
        .activate(theorist, 1)
        .target_objects(&[p1_bear, p2_bear])
        .resolve();

    outcome.assert_zone(&[p1_bear, p2_bear], Zone::Hand);
}
