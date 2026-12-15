//! Extrapolate the Impossible: "You may reveal exactly two cards you own with
//! different names from outside the game. An opponent chooses one of them. You
//! put that card into your hand."
//!
//! CR 400.11a: in a tournament the cards come from the caster's sideboard.
//! CR 201.2: the two cards must have different names. CR 608.2d: the opponent
//! makes the pick; only the picked card comes into the game (CR 400.11b), the
//! other stays in the sideboard (Extrapolate's ruling: "The other card stays
//! outside the game."). Phase used to leave the reveal unimplemented, so the
//! spell did nothing.

use std::sync::Arc;

use engine::game::deck_loading::DeckEntry;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::game::visibility::filter_state_for_viewer;
use engine::types::actions::{GameAction, OutsideGameSelection};
use engine::types::game_state::{CastPaymentMode, OutsideGamePickStep, PlayerDeckPool, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const EXTRAPOLATE: &str = "Extrapolate the Impossible";

/// P0 holds Extrapolate with {1}{B} floating and the given sideboard.
fn board(sideboard: &[(&str, u32)]) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, EXTRAPOLATE, Zone::Hand, db);
    let mut runner = scenario.build();
    let entries = sideboard
        .iter()
        .map(|(name, count)| DeckEntry {
            card: db
                .get_face_by_name(name)
                .unwrap_or_else(|| panic!("{name} is in the card data"))
                .clone(),
            count: *count,
        })
        .collect();
    runner.state_mut().deck_pools = vec![PlayerDeckPool {
        player: P0,
        current_sideboard: Arc::new(entries),
        ..Default::default()
    }];
    let pool = &mut runner.state_mut().players[0].mana_pool;
    for mana in [ManaType::Black, ManaType::Colorless] {
        pool.add(ManaUnit::new(mana, ObjectId(0), false, vec![]));
    }
    (runner, spell)
}

/// Cast Extrapolate, accept its "you may", and stop at the first choice.
fn cast(runner: &mut GameRunner, spell: ObjectId) -> WaitingFor {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("the cast is accepted");
    for _ in 0..20 {
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
            WaitingFor::OptionalEffectChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalEffect { accept: true })
                    .expect("accept the reveal");
            }
            other => return other,
        }
    }
    panic!("the spell never resolved");
}

fn sideboard(index: usize) -> OutsideGameSelection {
    OutsideGameSelection::Sideboard {
        sideboard_index: index,
    }
}

fn hand_names(runner: &GameRunner, player: usize) -> Vec<String> {
    runner.state().players[player]
        .hand
        .iter()
        .map(|id| runner.state().objects[id].name.clone())
        .collect()
}

/// Copies of each sideboard entry still outside the game.
fn sideboard_counts(runner: &GameRunner) -> Vec<u32> {
    let state = runner.state();
    state.deck_pools[0]
        .current_sideboard
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let used: u32 = state
                .outside_game_cards_brought_in
                .iter()
                .filter(|used| used.player == P0 && used.sideboard_index == index)
                .map(|used| used.count)
                .sum();
            entry.count - used
        })
        .collect()
}

#[test]
fn caster_reveals_two_and_the_opponent_picks_the_card_that_goes_to_hand() {
    let (mut runner, spell) = board(&[("Duress", 2), ("Negate", 1), ("Shock", 1)]);

    let waiting = cast(&mut runner, spell);
    let WaitingFor::OutsideGameChoice {
        player,
        count,
        up_to,
        distinct_names,
        pick_step,
        ref choices,
        ..
    } = waiting
    else {
        panic!("the caster chooses from the sideboard, got {waiting:?}");
    };
    assert_eq!(player, P0);
    assert_eq!((count, up_to, distinct_names), (2, false, true));
    assert_eq!(
        pick_step,
        Some(OutsideGamePickStep::RevealForOpponent { chooser: P1 })
    );
    assert_eq!(choices.len(), 3);

    runner
        .act(GameAction::ChooseOutsideGameCards {
            selections: vec![sideboard(0), sideboard(1)],
        })
        .expect("Duress and Negate have different names");

    let waiting = runner.state().waiting_for.clone();
    let WaitingFor::OutsideGameChoice {
        player,
        count,
        ref choices,
        pick_step,
        ..
    } = waiting
    else {
        panic!("the opponent picks next, got {waiting:?}");
    };
    assert_eq!(player, P1, "an opponent chooses one of them");
    assert_eq!(count, 1);
    assert_eq!(
        pick_step,
        Some(OutsideGamePickStep::OpponentPicks { recipient: P0 })
    );
    let names: Vec<&str> = choices.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Duress", "Negate"]);

    // The revealed pair is public: the caster sees what the opponent sees.
    let caster_view = filter_state_for_viewer(runner.state(), P0);
    let WaitingFor::OutsideGameChoice { choices, .. } = &caster_view.waiting_for else {
        panic!("caster view keeps the choice");
    };
    assert_eq!(choices.len(), 2, "revealed cards are visible to the caster");

    runner
        .act(GameAction::ChooseOutsideGameCards {
            selections: vec![sideboard(1)],
        })
        .expect("the opponent picks Negate");

    assert_eq!(hand_names(&runner, 0), ["Negate"]);
    assert!(
        hand_names(&runner, 1).is_empty(),
        "nothing goes to the chooser"
    );
    let negate = runner.state().players[0].hand[0];
    assert_eq!(runner.state().objects[&negate].owner, P0);
    assert_eq!(
        sideboard_counts(&runner),
        [2, 0, 1],
        "only the picked card left the sideboard; Duress stays outside the game"
    );
    assert!(runner.state().stack.is_empty());
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { .. }
    ));
}

#[test]
fn two_copies_of_one_name_are_refused() {
    let (mut runner, spell) = board(&[("Duress", 2), ("Negate", 1)]);
    cast(&mut runner, spell);

    let result = runner.act(GameAction::ChooseOutsideGameCards {
        selections: vec![sideboard(0), sideboard(0)],
    });
    assert!(result.is_err(), "two Duress share a name (CR 201.2)");
    let result = runner.act(GameAction::ChooseOutsideGameCards {
        selections: vec![sideboard(1)],
    });
    assert!(result.is_err(), "exactly two cards must be revealed");
    assert_eq!(sideboard_counts(&runner), [2, 1]);
}

#[test]
fn fewer_than_two_names_outside_the_game_does_nothing() {
    let (mut runner, spell) = board(&[("Duress", 3)]);
    let waiting = cast(&mut runner, spell);

    assert!(
        matches!(waiting, WaitingFor::Priority { .. }),
        "no two different names can be revealed, got {waiting:?}"
    );
    assert!(
        hand_names(&runner, 0).is_empty(),
        "hand: {:?}",
        hand_names(&runner, 0)
    );
    assert_eq!(sideboard_counts(&runner), [3]);
}

#[test]
fn declining_the_reveal_does_nothing() {
    let (mut runner, spell) = board(&[("Duress", 1), ("Negate", 1)]);
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast");
    for _ in 0..20 {
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
            WaitingFor::OptionalEffectChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalEffect { accept: false })
                    .expect("decline");
            }
            _ => break,
        }
    }
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { .. }
    ));
    assert!(runner.state().stack.is_empty());
    assert!(hand_names(&runner, 0).is_empty());
    assert_eq!(sideboard_counts(&runner), [1, 1]);
}
