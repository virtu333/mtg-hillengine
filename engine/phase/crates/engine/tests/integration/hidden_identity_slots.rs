//! CR 400.2 + CR 401.2: what another seat is sent about a card in a hidden zone
//! must not depend on which card it is, including by the id the card carries.
//!
//! Each test drives two games that differ only in hidden information (the order
//! of a library, which cards go back from a hand) through the same public
//! actions, and compares what the other seat and an unseated viewer are sent:
//! the viewer projection after `conceal_hidden_identities`, written by
//! `concealed_json` as the server writes it. Before concealment the hidden cards
//! kept their rules ids, so a card seen on the stack could be followed through a
//! shuffle into its owner's hand; each test also checks that the plain
//! projections differ, so it exercises that leak.

use std::collections::BTreeSet;

use engine::ai_support::legal_actions_for_viewer;
use engine::game::concealment::{
    conceal_hidden_identities, concealed_json, is_slot_id, CONCEALED_REFERENCE,
};
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::visibility::{filter_state_for_unseated_viewer, filter_state_for_viewer};
use engine::types::actions::GameAction;
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::identifiers::{object_id_wire, ObjectId};
use engine::types::mana::{ManaColor, ManaCost, ManaCostShard};
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;
use serde_json::Value;

const HOMING_BEACON: &str = "You gain 1 life. Shuffle Homing Beacon into its owner's library.";
const QUICK_STUDY: &str = "Draw a card.";
const BRAINSTORM: &str =
    "Draw three cards, then put two cards from your hand on top of your library in any order.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum World {
    A,
    B,
}

fn blue(generic: u32) -> ManaCost {
    ManaCost::Cost {
        shards: vec![ManaCostShard::Blue],
        generic,
    }
}

/// The projection `viewer` is sent (`None`: an unseated viewer), as written.
fn sent(state: &GameState, viewer: Option<PlayerId>) -> Value {
    let mut projection = match viewer {
        Some(viewer) => filter_state_for_viewer(state, viewer),
        None => filter_state_for_unseated_viewer(state),
    };
    conceal_hidden_identities(state, &mut projection, viewer);
    concealed_json(&projection).expect("a concealed projection serializes")
}

/// The projection before concealment, as the server used to write it.
fn unconcealed(state: &GameState, viewer: PlayerId) -> Value {
    serde_json::to_value(filter_state_for_viewer(state, viewer)).expect("projection serializes")
}

/// Every place two JSON documents differ (up to `LIMIT`).
fn differences(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    const LIMIT: usize = 30;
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
                    (l, r) => out.push(format!("{path}: {l:?} vs {r:?}")),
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
        _ if a != b => {
            let brief = |value: &Value| value.to_string().chars().take(200).collect::<String>();
            out.push(format!("{path}: {} vs {}", brief(a), brief(b)));
        }
        _ => {}
    }
}

/// Asserts that P1 and an unseated viewer are sent the same thing in both games.
fn assert_observers_see_the_same(label: &str, games: [&GameRunner; 2]) {
    for (viewer, name) in [(Some(P1), "the other seat"), (None, "an unseated viewer")] {
        let [a, b] = games.map(|runner| sent(runner.state(), viewer));
        let mut found = Vec::new();
        differences("", &a, &b, &mut found);
        assert!(
            found.is_empty(),
            "{label}: what {name} is sent depends on P0's hidden cards:\n{}",
            found.join("\n")
        );
    }
}

/// Asserts that the plain projections differ, so the step really exercises a
/// card the observer could have followed by its id.
fn assert_ids_used_to_differ(label: &str, games: [&GameRunner; 2]) {
    let [a, b] = games.map(|runner| unconcealed(runner.state(), P1));
    assert_ne!(
        a, b,
        "{label}: reach guard: the unconcealed projections must tell the games apart"
    );
}

/// Asserts that no card concealed from `viewer` is named by its rules id
/// anywhere in what the viewer is sent, and that its pile slots are slot ids.
fn assert_no_concealed_id_is_written(state: &GameState, viewer: Option<PlayerId>) {
    let mut projection = match viewer {
        Some(viewer) => filter_state_for_viewer(state, viewer),
        None => filter_state_for_unseated_viewer(state),
    };
    let concealment = conceal_hidden_identities(state, &mut projection, viewer);
    assert!(
        !concealment.is_empty(),
        "reach guard: the viewer is shown hidden cards"
    );
    let (_, written) = object_id_wire::collect(|| concealed_json(&projection));
    let concealed: BTreeSet<ObjectId> = concealment.concealed_ids().collect();
    let named: Vec<_> = written.intersection(&concealed).collect();
    assert!(
        named.is_empty(),
        "concealed cards are named by their rules ids: {named:?}"
    );
    for player in &projection.players {
        if Some(player.id) == viewer {
            continue;
        }
        for id in player.hand.iter().chain(player.library.iter()) {
            assert!(
                is_slot_id(*id),
                "{id:?} in another seat's hand or library is not a slot id"
            );
            let placeholder = &projection.objects[id];
            assert!(!placeholder.display_visible_to_viewer);
            assert_eq!(placeholder.id, *id);
        }
    }
}

/// P0 holds two spells: Homing Beacon (shuffles itself into P0's library as it
/// resolves) and Quick Study (draws a card), with an Island to spare. P0's
/// library holds three lands.
fn beacon_game() -> (GameRunner, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    for _ in 0..3 {
        scenario.add_basic_land(P0, ManaColor::Blue);
    }
    let beacon = scenario
        .add_spell_to_hand_from_oracle(P0, "Homing Beacon", false, HOMING_BEACON)
        .with_mana_cost(blue(0))
        .id();
    let study = scenario
        .add_spell_to_hand_from_oracle(P0, "Quick Study", false, QUICK_STUDY)
        .with_mana_cost(blue(0))
        .id();
    for name in ["Library Land 1", "Library Land 2", "Library Land 3"] {
        scenario.add_land_to_library_top(P0, name);
    }
    (scenario.build(), beacon, study)
}

fn pair(games: &[(GameRunner, ObjectId, ObjectId); 2]) -> [&GameRunner; 2] {
    [&games[0].0, &games[1].0]
}

/// The shuffle that put the beacon back is hidden information: game A's shuffle
/// put it on top of the library, game B's at the bottom.
fn settle_shuffle(runner: &mut GameRunner, beacon: ObjectId, world: World) {
    let library = &mut runner.state_mut().players[0].library;
    library.retain(|id| *id != beacon);
    match world {
        World::A => library.push_front(beacon),
        World::B => library.push_back(beacon),
    }
}

/// CR 401.2: a card everyone saw on the stack is shuffled into its owner's
/// library and drawn. Whether the draw was that card is hidden.
#[test]
fn a_card_shuffled_into_a_library_cannot_be_followed_into_the_hand() {
    let mut games = [beacon_game(), beacon_game()];
    let (beacon, study) = (games[0].1, games[0].2);
    assert_eq!(
        (games[1].1, games[1].2),
        (beacon, study),
        "same ids in both"
    );

    for (world, (runner, ..)) in [World::A, World::B].into_iter().zip(games.iter_mut()) {
        runner.cast(beacon).resolve();
        assert_eq!(runner.state().objects[&beacon].zone, Zone::Library);
        settle_shuffle(runner, beacon, world);
    }
    assert_observers_see_the_same("after the shuffle", pair(&games));

    for (runner, ..) in games.iter_mut() {
        runner.cast(study).resolve();
    }
    let [a, b] = pair(&games);
    assert_eq!(
        a.state().objects[&beacon].zone,
        Zone::Hand,
        "reach guard: game A drew the beacon"
    );
    assert_eq!(b.state().objects[&beacon].zone, Zone::Library);
    assert_ids_used_to_differ("after the draw", pair(&games));
    assert_observers_see_the_same("after the draw", pair(&games));
    for runner in pair(&games) {
        assert_no_concealed_id_is_written(runner.state(), Some(P1));
        assert_no_concealed_id_is_written(runner.state(), None);
    }
}

/// The drawing seat still names its own hand by rules id, so its actions
/// (which name cards by rules id) match what it is sent.
#[test]
fn a_seat_keeps_its_own_hand_by_id() {
    let (mut runner, beacon, study) = beacon_game();
    runner.cast(beacon).resolve();
    settle_shuffle(&mut runner, beacon, World::A);
    runner.cast(study).resolve();
    let state = runner.state();
    assert_eq!(state.objects[&beacon].zone, Zone::Hand);

    let mut own = filter_state_for_viewer(state, P0);
    let concealment = conceal_hidden_identities(state, &mut own, Some(P0));
    assert!(own.players[0].hand.contains(&beacon));
    assert!(!concealment.conceals(beacon));
    assert!(
        own.players[0].library.iter().all(|id| is_slot_id(*id)),
        "CR 401.2: the owner can't identify its own library either"
    );

    let (legal, _, _) = legal_actions_for_viewer(state, P0);
    let mentioned = object_id_wire::mentioned_ids(&legal);
    assert!(
        mentioned.contains(&beacon),
        "reach guard: the beacon can be cast again from the hand"
    );
    for id in mentioned {
        assert!(
            own.objects.contains_key(&id),
            "{id:?} is named by an action but not by the projection"
        );
    }

    let other = sent(state, Some(P1));
    let hand = other["players"][0]["hand"].as_array().expect("hand");
    assert!(hand
        .iter()
        .all(|id| id.as_u64().is_some_and(|id| is_slot_id(ObjectId(id)))));
}

/// A slot is a position in a pile, not a card: the k-th unidentified card of a
/// pile goes out under the same id whatever card it is, and a mention of a
/// concealed card outside its slot goes out as the concealed reference.
#[test]
fn slots_are_positions_and_other_mentions_are_the_concealed_reference() {
    let (mut runner, beacon, study) = beacon_game();
    runner.cast(beacon).resolve();
    settle_shuffle(&mut runner, beacon, World::A);
    runner.cast(study).resolve();
    let state = runner.state();

    let mut projection = filter_state_for_viewer(state, P1);
    let concealment = conceal_hidden_identities(state, &mut projection, Some(P1));
    let hand_slots: Vec<ObjectId> = projection.players[0].hand.iter().copied().collect();
    assert_eq!(
        Some(hand_slots[0]),
        concealment.slot_of(state.players[0].hand[0])
    );
    assert!(hand_slots.windows(2).all(|pair| pair[0].0 + 1 == pair[1].0));
    assert_eq!(concealment.mention(beacon), CONCEALED_REFERENCE);
    assert_eq!(concealment.mention(hand_slots[0]), hand_slots[0]);

    // Idempotent: concealing a concealed projection changes nothing.
    let again = conceal_hidden_identities(state, &mut projection, Some(P1));
    assert_eq!(again.len(), concealment.len());
    assert_eq!(
        projection.players[0]
            .hand
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        hand_slots
    );
}

fn brainstorm_game() -> (GameRunner, ObjectId, [ObjectId; 2]) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_basic_land(P0, ManaColor::Blue);
    let brainstorm = scenario
        .add_spell_to_hand_from_oracle(P0, "Brainstorm", true, BRAINSTORM)
        .with_mana_cost(blue(0))
        .id();
    let held = [
        scenario.add_land_to_hand(P0, "Held Land 1").id(),
        scenario.add_land_to_hand(P0, "Held Land 2").id(),
    ];
    for name in [
        "Library Land 1",
        "Library Land 2",
        "Library Land 3",
        "Library Land 4",
    ] {
        scenario.add_land_to_library_top(P0, name);
    }
    (scenario.build(), brainstorm, held)
}

/// Answers Brainstorm's prompts: game A puts back the first held card, game B
/// the second, each with the same drawn card.
fn finish_brainstorm(runner: &mut GameRunner, held: [ObjectId; 2], world: World) {
    for _ in 0..12 {
        let action = match &runner.state().waiting_for {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return,
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::EffectZoneChoice {
                player,
                cards,
                zone: Zone::Hand,
                ..
            } if *player == P0 => {
                let drawn = cards
                    .iter()
                    .copied()
                    .find(|id| {
                        !held.contains(id) && runner.state().objects[id].name != "Brainstorm"
                    })
                    .expect("a drawn card");
                let kept = match world {
                    World::A => held[0],
                    World::B => held[1],
                };
                GameAction::SelectCards {
                    cards: vec![kept, drawn],
                }
            }
            other => panic!("unscripted Brainstorm prompt: {other:?}"),
        };
        runner
            .act(action)
            .expect("Brainstorm's prompt accepts the answer");
    }
    panic!("Brainstorm did not finish");
}

/// CR 401.2: which cards went back from a hand is hidden; so is which stayed.
#[test]
fn a_card_put_back_from_a_hand_cannot_be_followed() {
    let mut games = [brainstorm_game(), brainstorm_game()];
    let (brainstorm, held) = (games[0].1, games[0].2);
    for (world, (runner, ..)) in [World::A, World::B].into_iter().zip(games.iter_mut()) {
        runner.cast(brainstorm).commit();
        finish_brainstorm(runner, held, world);
    }
    let pair = [&games[0].0, &games[1].0];
    assert_eq!(pair[0].state().objects[&held[0]].zone, Zone::Library);
    assert_eq!(pair[1].state().objects[&held[0]].zone, Zone::Hand);
    assert_ids_used_to_differ("after the put-back", pair);
    assert_observers_see_the_same("after the put-back", pair);
    for runner in pair {
        assert_no_concealed_id_is_written(runner.state(), Some(P1));
    }
}
