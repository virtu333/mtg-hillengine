//! The team's games hide a play from the other players until it is on the
//! stack (server-core `cast_hold`). The engine half is `announcing_player`:
//! who is part way through putting a spell or ability on the stack that they
//! started from priority. It must cover every step of the cast (CR 601.2a-h)
//! and end the moment the spell is on the stack or withdrawn.

use engine::game::announcing_player;
use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaColor, ManaCost, ManaCostShard};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

struct Board {
    runner: GameRunner,
    forests: [ObjectId; 3],
    /// A {2}{G} creature spell in P0's hand.
    creature: ObjectId,
    /// A {1} spell with a target in P0's hand.
    shock: ObjectId,
}

fn board() -> Board {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let forests = [(); 3].map(|_| scenario.add_basic_land(P0, ManaColor::Green));
    let creature = scenario
        .add_creature_to_hand(P0, "Centaur Courser", 3, 3)
        .with_mana_cost(ManaCost::Cost {
            shards: vec![ManaCostShard::Green],
            generic: 2,
        })
        .id();
    let shock = scenario
        .add_spell_to_hand_from_oracle(P0, "Test Shock", true, "Deal 2 damage to any target.")
        .with_mana_cost(ManaCost::generic(1))
        .id();
    let mut runner = scenario.build();
    runner.state_mut().format_config.fixed_stops = true;
    Board {
        runner,
        forests,
        creature,
        shock,
    }
}

fn cast(runner: &mut GameRunner, spell: ObjectId) {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Manual,
        })
        .expect("the cast is accepted");
}

fn tap(runner: &mut GameRunner, forest: ObjectId) {
    let selection =
        engine::game::mana_sources::activatable_mana_source_selections(runner.state(), P0)
            .into_iter()
            .find(|selection| selection.source.object_id == forest)
            .expect("the Forest offers its mana");
    runner
        .act(GameAction::TapLandForMana { selection })
        .expect("the Forest taps for mana");
}

#[test]
fn the_caster_is_announcing_from_the_cast_until_the_spell_is_on_the_stack() {
    let Board {
        mut runner,
        forests,
        creature,
        ..
    } = board();
    assert_eq!(announcing_player(runner.state()), None);

    cast(&mut runner, creature);
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::ManaPayment { .. }
    ));
    assert_eq!(announcing_player(runner.state()), Some(P0));
    tap(&mut runner, forests[0]);
    assert_eq!(announcing_player(runner.state()), Some(P0));

    runner
        .act(GameAction::PassPriority)
        .expect("Pay taps what is still owed");
    let state = runner.state();
    assert_eq!(state.objects[&creature].zone, Zone::Stack);
    assert!(matches!(
        state.waiting_for,
        WaitingFor::Priority { player: P0 }
    ));
    assert_eq!(announcing_player(state), None);
}

#[test]
fn choosing_a_target_is_part_of_the_announcement() {
    let Board {
        mut runner, shock, ..
    } = board();
    cast(&mut runner, shock);
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::TargetSelection { .. }
        ),
        "the cast asks for its target first: {:?}",
        runner.state().waiting_for
    );
    assert_eq!(announcing_player(runner.state()), Some(P0));
}

#[test]
fn a_withdrawn_cast_ends_the_announcement() {
    let Board {
        mut runner,
        forests,
        creature,
        ..
    } = board();
    cast(&mut runner, creature);
    tap(&mut runner, forests[0]);
    runner
        .act(GameAction::CancelCast)
        .expect("the cast can be withdrawn");
    let state = runner.state();
    assert_eq!(state.objects[&creature].zone, Zone::Hand);
    assert_eq!(announcing_player(state), None);
}
