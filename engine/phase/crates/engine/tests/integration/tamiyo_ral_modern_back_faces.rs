//! Modern review (Dec 15): two back faces whose loyalty abilities were
//! misparsed. Tamiyo, Seasoned Scholar's [−3] added its mana with no color
//! check, and Ral, Leyline Prodigy's [+1] cost reduction was unimplemented.

use engine::ai_support::legal_actions;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::{AbilityCost, TargetRef};
use engine::types::actions::GameAction;
use engine::types::counter::CounterType;
use engine::types::game_state::{CastPaymentMode, GameState, ManaChoice, WaitingFor};
use engine::types::statics::StaticMode;
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn set_loyalty(runner: &mut GameRunner, id: ObjectId, loyalty: u32) {
    let object = runner.state_mut().objects.get_mut(&id).expect("the walker");
    object.loyalty = Some(loyalty);
    object.counters.insert(CounterType::Loyalty, loyalty);
}

fn loyalty_index(runner: &GameRunner, source: ObjectId, amount: i32) -> usize {
    runner.state().objects[&source]
        .abilities
        .iter()
        .position(|ability| ability.cost == Some(AbilityCost::Loyalty { amount }))
        .unwrap_or_else(|| panic!("no [{amount}] loyalty ability"))
}

fn add_mana(runner: &mut GameRunner, mana: &[ManaType]) {
    let pool = &mut runner.state_mut().players[0].mana_pool;
    for kind in mana {
        pool.add(ManaUnit::new(*kind, ObjectId(0), false, vec![]));
    }
}

/// Activate, answer targets and color choices, and pass until the stack is
/// empty with priority back.
fn activate_and_resolve(
    runner: &mut GameRunner,
    source: ObjectId,
    index: usize,
    target: Option<ObjectId>,
) {
    runner
        .act(GameAction::ActivateAbility {
            source_id: source,
            ability_index: index,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("activate");
    for _ in 0..40 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return,
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::TargetSelection { .. } => GameAction::SelectTargets {
                targets: target.into_iter().map(TargetRef::Object).collect(),
            },
            WaitingFor::ChooseManaColor { .. } => GameAction::ChooseManaColor {
                choice: ManaChoice::SingleColor(ManaType::Green),
                count: 1,
            },
            other => panic!("unexpected prompt {other:?}"),
        };
        runner
            .act(action.clone())
            .unwrap_or_else(|error| panic!("{action:?} refused: {error:?}"));
    }
    panic!("the stack never emptied");
}

fn tamiyo_returns(card: &str) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let tamiyo = scenario.add_real_card(P0, "Tamiyo, Seasoned Scholar", Zone::Battlefield, db);
    let returned = scenario.add_real_card(P0, card, Zone::Graveyard, db);
    let mut runner = scenario.build();
    set_loyalty(&mut runner, tamiyo, 4);
    let minus_three = loyalty_index(&runner, tamiyo, -3);
    activate_and_resolve(&mut runner, tamiyo, minus_three, Some(returned));
    assert_eq!(runner.state().objects[&returned].zone, Zone::Hand);
    (runner, returned)
}

/// CR 105.2 + CR 608.2c: a green card returned by the [−3] adds one mana.
#[test]
fn tamiyo_minus_three_adds_mana_for_a_green_card() {
    let (runner, _) = tamiyo_returns("Giant Growth");
    assert_eq!(runner.state().players[0].mana_pool.total(), 1);
}

/// A blue card returned by the [−3] adds nothing.
#[test]
fn tamiyo_minus_three_adds_no_mana_for_a_blue_card() {
    let (runner, _) = tamiyo_returns("Opt");
    assert_eq!(runner.state().players[0].mana_pool.total(), 0);
}

fn is_castable(runner: &GameRunner, spell: ObjectId) -> bool {
    legal_actions(runner.state()).iter().any(
        |action| matches!(action, GameAction::CastSpell { object_id, .. } if *object_id == spell),
    )
}

fn ral_board() -> (GameRunner, ObjectId, ObjectId, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let ral = scenario.add_real_card(P0, "Ral, Leyline Prodigy", Zone::Battlefield, db);
    let divination = scenario.add_real_card(P0, "Divination", Zone::Hand, db);
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Hand, db);
    for _ in 0..4 {
        scenario.add_real_card(P0, "Island", Zone::Library, db);
        scenario.add_real_card(P1, "Island", Zone::Library, db);
    }
    let mut runner = scenario.build();
    set_loyalty(&mut runner, ral, 3);
    (runner, ral, divination, bears)
}

/// CR 601.2f + CR 611.2a: after Ral's [+1], Divination ({2}{U}) costs {1}{U}.
#[test]
fn ral_plus_one_makes_instants_and_sorceries_cost_one_less() {
    let (mut runner, ral, divination, _) = ral_board();
    add_mana(&mut runner, &[ManaType::Blue; 2]);
    assert!(!is_castable(&runner, divination), "two mana is short before the +1");
    let plus_one = loyalty_index(&runner, ral, 1);
    activate_and_resolve(&mut runner, ral, plus_one, None);
    assert!(is_castable(&runner, divination));
    runner
        .act(GameAction::CastSpell {
            object_id: divination,
            card_id: runner.state().objects[&divination].card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast for {1}{U}");
    assert_eq!(runner.state().players[0].mana_pool.total(), 0);
}

/// The reduction covers instants and sorceries only: Grizzly Bears still
/// costs {1}{G}.
#[test]
fn ral_plus_one_leaves_creature_spells_alone() {
    let (mut runner, ral, _, bears) = ral_board();
    add_mana(&mut runner, &[ManaType::Green]);
    let plus_one = loyalty_index(&runner, ral, 1);
    activate_and_resolve(&mut runner, ral, plus_one, None);
    assert!(!is_castable(&runner, bears));
}

/// Pass priority (no attacks, no blocks) until `stop` holds.
fn drive_until(runner: &mut GameRunner, stop: impl Fn(&GameState) -> bool) {
    for _ in 0..200 {
        if stop(runner.state()) {
            return;
        }
        let action = match &runner.state().waiting_for {
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::DeclareAttackers { .. } => GameAction::DeclareAttackers {
                attacks: vec![],
                bands: vec![],
            },
            WaitingFor::DeclareBlockers { .. } => GameAction::DeclareBlockers {
                assignments: Vec::new(),
            },
            other => panic!("unexpected prompt while driving: {other:?}"),
        };
        runner.act(action).expect("driver action accepted");
    }
    panic!("never reached the stop");
}

fn ral_reduces_costs(runner: &GameRunner, ral: ObjectId) -> bool {
    runner.state().objects[&ral]
        .static_definitions
        .as_slice()
        .iter()
        .any(|definition| matches!(definition.mode, StaticMode::ModifyCost { .. }))
}

/// CR 611.2a: the [+1]'s reduction lasts through the opponent's turn and ends
/// as the controller's next turn begins.
#[test]
fn ral_plus_one_lasts_until_your_next_turn() {
    let (mut runner, ral, _, _) = ral_board();
    assert!(!ral_reduces_costs(&runner, ral));
    let plus_one = loyalty_index(&runner, ral, 1);
    activate_and_resolve(&mut runner, ral, plus_one, None);
    assert!(ral_reduces_costs(&runner, ral));
    let turn = runner.state().turn_number;
    drive_until(&mut runner, |state| {
        state.turn_number == turn + 1 && state.phase == Phase::PreCombatMain
    });
    assert_eq!(runner.state().active_player, P1);
    assert!(ral_reduces_costs(&runner, ral), "still on during the opponent's turn");
    drive_until(&mut runner, |state| {
        state.turn_number == turn + 2 && state.phase == Phase::PreCombatMain
    });
    assert_eq!(runner.state().active_player, P0);
    assert!(!ral_reduces_costs(&runner, ral), "gone on your next turn");
}
