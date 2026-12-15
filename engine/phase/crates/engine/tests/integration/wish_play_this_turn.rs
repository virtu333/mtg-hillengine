//! Wish: "You may play a card you own from outside the game this turn."
//! (CR 400.11b). Phase models the permission by putting the chosen sideboard
//! card into its owner's hand; a card still there at cleanup was not played,
//! so it goes back outside the game before the hand-size check (CR 514.1),
//! and its sideboard copy is free again. Burning Wish ("put it into your
//! hand") keeps the card.

use std::sync::Arc;

use engine::game::deck_loading::DeckEntry;
use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::{GameAction, OutsideGameSelection};
use engine::types::game_state::{CastPaymentMode, PlayerDeckPool, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

/// P0 in the precombat main phase with `wish` in hand, Opt in the sideboard,
/// and three Mountains and an Island to pay for both.
fn game_with(wish: &str) -> (GameRunner, ObjectId) {
    game_with_islands_in_hand(wish, 0)
}

fn game_with_islands_in_hand(wish: &str, islands: usize) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let wish = scenario.add_real_card(P0, wish, Zone::Hand, db);
    for _ in 0..islands {
        scenario.add_real_card(P0, "Island", Zone::Hand, db);
    }
    for land in ["Mountain", "Mountain", "Mountain", "Island"] {
        scenario.add_real_card(P0, land, Zone::Battlefield, db);
    }
    let mut runner = scenario.build();
    runner.state_mut().deck_pools = vec![PlayerDeckPool {
        player: P0,
        current_sideboard: Arc::new(vec![DeckEntry {
            card: db.get_face_by_name("Opt").expect("Opt").clone(),
            count: 1,
        }]),
        ..Default::default()
    }];
    (runner, wish)
}

fn cast(runner: &mut GameRunner, object_id: ObjectId) {
    let card_id = runner.state().objects[&object_id].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("castable");
}

/// Casts and resolves the wish, takes Opt, and returns Opt's object.
fn wish_for_opt(runner: &mut GameRunner, wish: ObjectId) -> ObjectId {
    cast(runner, wish);
    runner.pass_both_players();
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::OutsideGameChoice { .. }),
        "the wish offers the sideboard: {:?}",
        runner.state().waiting_for
    );
    runner
        .act(GameAction::ChooseOutsideGameCards {
            selections: vec![OutsideGameSelection::Sideboard { sideboard_index: 0 }],
        })
        .expect("choose Opt");
    runner.state().players[0]
        .hand
        .iter()
        .copied()
        .find(|id| runner.state().objects[id].name == "Opt")
        .expect("Opt is in hand")
}

fn opt_in_hand(runner: &GameRunner) -> bool {
    runner.state().players[0]
        .hand
        .iter()
        .any(|id| runner.state().objects[id].name == "Opt")
}

fn sideboard_copies_in_use(runner: &GameRunner) -> u32 {
    runner
        .state()
        .outside_game_cards_brought_in
        .iter()
        .map(|used| used.count)
        .sum()
}

#[test]
fn wished_card_goes_back_to_the_sideboard_at_cleanup_if_not_played() {
    let (mut runner, wish) = game_with("Wish");
    wish_for_opt(&mut runner, wish);
    assert_eq!(sideboard_copies_in_use(&runner), 1);
    runner.advance_to_end_step();
    assert!(opt_in_hand(&runner), "still playable during the end step");
    runner.advance_to_upkeep();
    assert!(!opt_in_hand(&runner));
    assert!(runner.state().objects.values().all(|object| object.name != "Opt"));
    assert_eq!(sideboard_copies_in_use(&runner), 0, "the copy is free again");
}

#[test]
fn wished_card_cast_this_turn_stays_in_the_game() {
    let (mut runner, wish) = game_with("Wish");
    let opt = wish_for_opt(&mut runner, wish);
    cast(&mut runner, opt);
    runner.pass_both_players();
    assert_eq!(runner.state().objects[&opt].zone, Zone::Graveyard);
    runner.advance_to_end_step();
    runner.advance_to_upkeep();
    assert_eq!(runner.state().objects[&opt].zone, Zone::Graveyard);
    assert_eq!(sideboard_copies_in_use(&runner), 1);
}

/// Burning Wish puts the card into hand for good.
#[test]
fn burning_wish_card_stays_in_hand() {
    let (mut runner, wish) = game_with("Burning Wish");
    runner.state_mut().deck_pools[0].current_sideboard = Arc::new(vec![DeckEntry {
        card: shared_card_db()
            .expect("card data")
            .get_face_by_name("Grapeshot")
            .expect("Grapeshot")
            .clone(),
        count: 1,
    }]);
    cast(&mut runner, wish);
    runner.pass_both_players();
    runner
        .act(GameAction::ChooseOutsideGameCards {
            selections: vec![OutsideGameSelection::Sideboard { sideboard_index: 0 }],
        })
        .expect("choose Grapeshot");
    runner.advance_to_end_step();
    runner.advance_to_upkeep();
    assert!(runner.state().players[0]
        .hand
        .iter()
        .any(|id| runner.state().objects[id].name == "Grapeshot"));
}

/// CR 514.1: the unplayed card leaves before the hand-size check, so seven
/// other cards plus the wished one ask for no discard.
#[test]
fn wished_card_leaves_before_the_hand_size_check() {
    let (mut runner, wish) = game_with_islands_in_hand("Wish", 7);
    wish_for_opt(&mut runner, wish);
    assert_eq!(runner.state().players[0].hand.len(), 8);
    runner.advance_to_end_step();
    runner.advance_to_upkeep();
    assert_eq!(runner.state().phase, Phase::Upkeep, "no discard prompt stopped the turn");
    assert_eq!(runner.state().players[0].hand.len(), 7);
    assert!(!opt_in_hand(&runner));
}
