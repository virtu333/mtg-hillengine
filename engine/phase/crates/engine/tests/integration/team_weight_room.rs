//! Weight Room (Moldering Gym // Weight Room): "When you unlock this door,
//! manifest dread, then put three +1/+1 counters on that creature."
//!
//! "That creature" is the creature manifest dread just put onto the
//! battlefield (CR 701.62a + CR 608.2c). Phase bound it to the trigger's
//! source, the Room, so the manifested creature stayed a 2/2 with no counters.

use engine::game::game_object::RoomDoor;
use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::counter::CounterType;
use engine::types::game_state::WaitingFor;
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn room_board(library: &[&str]) -> (GameRunner, ObjectId, Vec<ObjectId>) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let room = scenario.add_real_card(P0, "Moldering Gym", Zone::Battlefield, db);
    let library = library
        .iter()
        .map(|name| scenario.add_real_card(P0, name, Zone::Library, db))
        .collect();
    let mut runner = scenario.build();
    let pool = &mut runner.state_mut().players[0].mana_pool;
    for mana in [ManaType::Green; 6] {
        pool.add(ManaUnit::new(mana, ObjectId(0), false, vec![]));
    }
    (runner, room, library)
}

/// Unlock Weight Room and resolve its trigger, manifesting the first offered
/// card. Returns the manifested object.
fn unlock_weight_room(runner: &mut GameRunner, room: ObjectId) -> Option<ObjectId> {
    runner
        .act(GameAction::UnlockRoomDoor {
            object_id: room,
            door: RoomDoor::Right,
        })
        .expect("Weight Room unlocks");
    let mut manifested = None;
    for _ in 0..20 {
        match runner.state().waiting_for.clone() {
            WaitingFor::ManifestDreadChoice { cards, .. } => {
                manifested = Some(cards[0]);
                runner
                    .act(GameAction::SelectCards {
                        cards: vec![cards[0]],
                    })
                    .expect("choose the card to manifest");
            }
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return manifested,
            WaitingFor::Priority { .. } => runner
                .act(GameAction::PassPriority)
                .map(|_| ())
                .expect("pass"),
            other => panic!("unexpected prompt {other:?}"),
        }
    }
    panic!("the unlock trigger never resolved");
}

/// The manifested creature gets the three counters and is a 5/5; the Room gets none.
#[test]
fn weight_room_puts_its_counters_on_the_manifested_creature() {
    let (mut runner, room, _) = room_board(&["Forest", "Opt", "Island"]);
    let manifested = unlock_weight_room(&mut runner, room).expect("a card was manifested");
    let creature = &runner.state().objects[&manifested];
    assert_eq!(creature.zone, Zone::Battlefield);
    assert!(creature.face_down);
    assert_eq!(
        creature.counters.get(&CounterType::Plus1Plus1).copied(),
        Some(3)
    );
    assert_eq!((creature.power, creature.toughness), (Some(5), Some(5)));
    let room = &runner.state().objects[&room];
    assert!(room.counters.get(&CounterType::Plus1Plus1).is_none());
}

/// With one card in the library manifest dread still manifests it, and it
/// gets the counters. With an empty library nothing is manifested and no
/// counters go anywhere.
#[test]
fn weight_room_with_a_short_library() {
    let (mut runner, room, library) = room_board(&["Forest"]);
    let manifested = unlock_weight_room(&mut runner, room).or(Some(library[0]));
    let creature = &runner.state().objects[&manifested.unwrap()];
    assert!(creature.face_down && creature.zone == Zone::Battlefield);
    assert_eq!(
        creature.counters.get(&CounterType::Plus1Plus1).copied(),
        Some(3)
    );

    let (mut runner, room, _) = room_board(&[]);
    assert!(unlock_weight_room(&mut runner, room).is_none());
    let room = &runner.state().objects[&room];
    assert!(room.counters.get(&CounterType::Plus1Plus1).is_none());
    assert!(runner
        .state()
        .objects
        .values()
        .all(|object| object.counters.get(&CounterType::Plus1Plus1).is_none()));
}
