//! Atraxa, Grand Unifier: "When Atraxa enters, reveal the top ten cards of your
//! library. For each card type, you may put a card of that type from among the
//! revealed cards into your hand. Put the rest on the bottom of your library in
//! a random order."
//!
//! CR 205.2a: a card with two card types (an artifact creature) can be the
//! pick for either type, but each pick covers one type. CR 701.20b: the pool is
//! the revealed cards only.

use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const REVEALED: [&str; 10] = [
    "Ornithopter",
    "Grizzly Bears",
    "Lightning Bolt",
    "Opt",
    "Forest",
    "Duress",
    "Pacifism",
    "Island",
    "Shock",
    "Llanowar Elves",
];

/// P0 with Atraxa in hand, seven lands to cast it, and a library of the ten
/// `REVEALED` cards on top of two Plains. Returns the runner parked on the
/// ETB choice, the revealed ids in library order, and the two Plains.
fn atraxa_etb() -> (GameRunner, Vec<ObjectId>, Vec<ObjectId>) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let atraxa = scenario.add_real_card(P0, "Atraxa, Grand Unifier", Zone::Hand, db);
    for land in ["Plains", "Island", "Swamp", "Forest", "Forest", "Forest", "Forest"] {
        scenario.add_real_card(P0, land, Zone::Battlefield, db);
    }
    let revealed: Vec<ObjectId> = REVEALED
        .iter()
        .map(|name| scenario.add_real_card(P0, name, Zone::Library, db))
        .collect();
    let padding: Vec<ObjectId> = (0..2)
        .map(|_| scenario.add_real_card(P0, "Plains", Zone::Library, db))
        .collect();
    let mut runner = scenario.build();
    let mut library = revealed.clone();
    library.extend(padding.iter().copied());
    runner.state_mut().players[0].library = library.into();

    let card_id = runner.state().objects[&atraxa].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: atraxa,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Atraxa is castable");
    for _ in 0..4 {
        if matches!(runner.state().waiting_for, WaitingFor::ChooseFromZoneChoice { .. }) {
            break;
        }
        runner.pass_both_players();
    }
    let WaitingFor::ChooseFromZoneChoice { cards, .. } = &runner.state().waiting_for else {
        panic!("Atraxa's trigger asks for picks: {:?}", runner.state().waiting_for);
    };
    let mut offered = cards.clone();
    offered.sort();
    let mut expected = revealed.clone();
    expected.sort();
    assert_eq!(offered, expected, "the pool is exactly the ten revealed cards");
    (runner, revealed, padding)
}

fn ids(revealed: &[ObjectId], names: &[&str]) -> Vec<ObjectId> {
    names
        .iter()
        .map(|name| revealed[REVEALED.iter().position(|n| n == name).unwrap()])
        .collect()
}

fn library(runner: &GameRunner) -> Vec<ObjectId> {
    runner.state().players[0].library.iter().copied().collect()
}

/// The unpicked revealed cards sit under the two Plains, which are now on top.
fn assert_rest_on_bottom(runner: &GameRunner, padding: &[ObjectId], rest: &[ObjectId]) {
    let library = library(runner);
    assert_eq!(&library[..2], padding, "the unrevealed cards are on top now");
    let mut bottom = library[2..].to_vec();
    bottom.sort();
    let mut rest = rest.to_vec();
    rest.sort();
    assert_eq!(bottom, rest, "the rest went to the bottom");
}

#[test]
fn atraxa_takes_one_card_of_each_type() {
    let (mut runner, revealed, padding) = atraxa_etb();
    // Ornithopter is the artifact, Grizzly Bears the creature.
    let picks = ids(
        &revealed,
        &["Ornithopter", "Grizzly Bears", "Lightning Bolt", "Forest", "Duress", "Pacifism"],
    );
    runner
        .act(GameAction::SelectCards { cards: picks.clone() })
        .expect("one card per type");
    for id in &picks {
        assert_eq!(runner.state().objects[id].zone, Zone::Hand);
    }
    let rest = ids(&revealed, &["Opt", "Island", "Shock", "Llanowar Elves"]);
    assert_rest_on_bottom(&runner, &padding, &rest);
}

#[test]
fn atraxa_refuses_two_cards_of_one_type() {
    let (mut runner, revealed, _) = atraxa_etb();
    let picks = ids(&revealed, &["Lightning Bolt", "Opt"]);
    assert!(runner.act(GameAction::SelectCards { cards: picks }).is_err());
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::ChooseFromZoneChoice { .. }
    ));
}

#[test]
fn atraxa_artifact_creature_covers_only_one_type() {
    let (mut runner, revealed, _) = atraxa_etb();
    // Two types (artifact, creature) for three cards: one too many.
    let picks = ids(&revealed, &["Ornithopter", "Grizzly Bears", "Llanowar Elves"]);
    assert!(runner.act(GameAction::SelectCards { cards: picks }).is_err());
}

#[test]
fn atraxa_taking_nothing_puts_all_ten_on_the_bottom() {
    let (mut runner, revealed, padding) = atraxa_etb();
    runner
        .act(GameAction::SelectCards { cards: vec![] })
        .expect("every pick is optional");
    assert_rest_on_bottom(&runner, &padding, &revealed);
}
