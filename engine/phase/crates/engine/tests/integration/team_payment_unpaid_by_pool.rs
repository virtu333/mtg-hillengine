//! Paying by hand on the team table: the payment bar shows the part of the cost
//! the player's mana pool cannot pay yet, so the cost shrinks as they tap their
//! lands one by one (mtg-hillengine fork).
//!
//! CR 118.3a + CR 601.2g: mana abilities are activated while the cost is being
//! paid and their mana goes to the pool; the cost is then paid from the pool.
//! `DerivedViews::pending_payment_unpaid_by_pool` is that cost reduced against
//! the whole pool, published to the payer alone.

use engine::game::derived_views::derive_views;
use engine::game::printed_cards::rehydrate_game_from_card_db;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaColor, ManaCost, ManaCostShard};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn cost(shards: Vec<ManaCostShard>, generic: u32) -> ManaCost {
    ManaCost::Cost { shards, generic }
}

/// A creature spell costing `spell_cost` in P0's hand and one basic land of each of `lands` on P0's side.
fn board(spell_cost: ManaCost, lands: &[ManaColor]) -> (GameRunner, ObjectId, Vec<ObjectId>) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let lands = lands
        .iter()
        .map(|&color| scenario.add_basic_land(P0, color))
        .collect();
    let spell = scenario
        .add_creature_to_hand(P0, "Test Creature", 2, 2)
        .with_mana_cost(spell_cost)
        .id();
    let mut runner = scenario.build();
    runner.state_mut().format_config.fixed_stops = true;
    (runner, spell, lands)
}

fn cast_by_hand(runner: &mut GameRunner, spell: ObjectId) {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Manual,
        })
        .expect("the cast is accepted");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }),
        "paying by hand stops at mana payment"
    );
}

fn tap(runner: &mut GameRunner, land: ObjectId) {
    let selection =
        engine::game::mana_sources::activatable_mana_source_selections(runner.state(), P0)
            .into_iter()
            .find(|selection| selection.source.object_id == land)
            .expect("the land offers its mana");
    runner
        .act(GameAction::TapLandForMana { selection })
        .expect("the land taps for mana");
}

fn unpaid(runner: &GameRunner) -> Option<ManaCost> {
    derive_views(runner.state(), Some(P0)).pending_payment_unpaid_by_pool
}

#[test]
fn the_cost_shrinks_with_each_land_tapped_and_is_covered_at_the_last() {
    use ManaColor::Green;
    let (mut runner, spell, forests) =
        board(cost(vec![ManaCostShard::Green], 2), &[Green, Green, Green]);
    cast_by_hand(&mut runner, spell);
    assert_eq!(unpaid(&runner), Some(cost(vec![ManaCostShard::Green], 2)));

    tap(&mut runner, forests[0]);
    assert_eq!(
        unpaid(&runner),
        Some(cost(vec![], 2)),
        "green pays the {{G}} first"
    );
    tap(&mut runner, forests[1]);
    assert_eq!(unpaid(&runner), Some(cost(vec![], 1)));
    tap(&mut runner, forests[2]);
    assert_eq!(unpaid(&runner), Some(ManaCost::NoCost));
}

#[test]
fn mana_of_the_wrong_color_pays_only_generic() {
    let (mut runner, spell, lands) = board(
        cost(vec![ManaCostShard::Green, ManaCostShard::Green], 0),
        &[ManaColor::Blue],
    );
    cast_by_hand(&mut runner, spell);
    tap(&mut runner, lands[0]);
    assert_eq!(
        unpaid(&runner),
        Some(cost(vec![ManaCostShard::Green, ManaCostShard::Green], 0)),
        "blue mana pays no part of {{G}}{{G}}"
    );
}

/// CR 107.4e: a hybrid symbol is paid with either of its colors.
#[test]
fn either_color_pays_a_hybrid_symbol() {
    let (mut runner, spell, lands) = board(
        cost(vec![ManaCostShard::BlueBlack, ManaCostShard::BlueBlack], 1),
        &[ManaColor::Blue, ManaColor::Black],
    );
    cast_by_hand(&mut runner, spell);
    tap(&mut runner, lands[0]);
    tap(&mut runner, lands[1]);
    assert_eq!(unpaid(&runner), Some(cost(vec![], 1)));
}

/// Mana made before the cast was announced is in the pool too, and pays.
#[test]
fn mana_floating_before_the_cast_counts() {
    use ManaColor::Green;
    let (mut runner, spell, forests) = board(cost(vec![ManaCostShard::Green], 1), &[Green, Green]);
    tap(&mut runner, forests[0]);
    cast_by_hand(&mut runner, spell);
    assert_eq!(unpaid(&runner), Some(cost(vec![], 1)));
}

#[test]
fn only_the_payer_sees_it_and_only_while_paying() {
    use ManaColor::Green;
    let (mut runner, spell, forests) = board(cost(vec![ManaCostShard::Green], 0), &[Green]);
    assert_eq!(unpaid(&runner), None, "no payment at priority");
    cast_by_hand(&mut runner, spell);
    tap(&mut runner, forests[0]);
    assert_eq!(
        derive_views(runner.state(), Some(P1)).pending_payment_unpaid_by_pool,
        None,
        "the opponent is not shown the caster's payment"
    );
    assert_eq!(
        derive_views(runner.state(), None).pending_payment_unpaid_by_pool,
        None
    );

    runner.act(GameAction::PassPriority).expect("Pay");
    assert_eq!(runner.state().objects[&spell].zone, Zone::Stack);
    assert_eq!(unpaid(&runner), None, "the payment is over");
}

/// CR 602.2b: an activated ability's mana cost is paid the way a spell's is.
#[test]
fn an_activated_ability_paid_by_hand_shrinks_too() {
    let db = shared_card_db().expect("the checked-in fixture contains the cards");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let bonesplitter = scenario.add_real_card(P0, "Bonesplitter", Zone::Battlefield, db);
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let mountain = scenario.add_real_card(P0, "Mountain", Zone::Battlefield, db);
    let mut runner = scenario.build();
    rehydrate_game_from_card_db(runner.state_mut(), db);
    runner.state_mut().format_config.fixed_stops = true;

    let ability_index = runner.state().objects[&bonesplitter]
        .abilities
        .iter()
        .position(|ability| !engine::game::mana_abilities::is_mana_ability(ability))
        .expect("Bonesplitter has its equip ability");
    runner
        .act(GameAction::ActivateAbility {
            source_id: bonesplitter,
            ability_index,
            payment_mode: CastPaymentMode::Manual,
        })
        .expect("the activation begins");
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TargetSelection { .. }
    ) {
        runner
            .act(GameAction::SelectTargets {
                targets: vec![TargetRef::Object(bears)],
            })
            .expect("the Bears are a legal target");
    }
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::ManaPayment { .. }
    ));
    assert_eq!(unpaid(&runner), Some(cost(vec![], 1)));
    tap(&mut runner, mountain);
    assert_eq!(unpaid(&runner), Some(ManaCost::NoCost));
}
