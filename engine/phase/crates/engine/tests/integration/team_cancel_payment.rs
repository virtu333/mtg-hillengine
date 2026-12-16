//! Fixed stops (the session capability for matches between people): cancelling
//! a spell while paying for it by hand also untaps the lands tapped for it, so
//! backing out leaves the board as it was before the cast.
//!
//! CR 733.1: a player backing out of a cast may reverse the legal mana
//! abilities they activated while casting it. Without fixed stops Phase keeps
//! those activations: the lands stay tapped and their mana floats. Mana made
//! before the cast was announced is not part of the cast and stays either way.

use engine::ai_support::legal_actions_full;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, GameState, ManaChoice, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaColor, ManaCost, ManaCostShard, ManaType};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

/// Bitter Triumph, verbatim Oracle text (Scryfall).
const BITTER_TRIUMPH: &str = "As an additional cost to cast this spell, discard a card or pay 3 life.\nDestroy target creature or planeswalker.";

struct Board {
    runner: GameRunner,
    /// Three Forests for P0.
    forests: [ObjectId; 3],
    /// A {2}{G} creature spell in P0's hand.
    spell: ObjectId,
}

fn board(fixed_stops: bool) -> Board {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let forests = [(); 3].map(|_| scenario.add_basic_land(P0, ManaColor::Green));
    let spell = scenario
        .add_creature_to_hand(P0, "Centaur Courser", 3, 3)
        .with_mana_cost(ManaCost::Cost {
            shards: vec![ManaCostShard::Green],
            generic: 2,
        })
        .id();
    let mut runner = scenario.build();
    runner.state_mut().format_config.fixed_stops = fixed_stops;
    Board {
        runner,
        forests,
        spell,
    }
}

/// Casts `spell` paying by hand; the cast stops at mana payment.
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
    assert!(runner.state().objects[&land].tapped);
}

fn cancel(runner: &mut GameRunner) {
    runner
        .act(GameAction::CancelCast)
        .expect("the cast can be cancelled");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { player: P0 }
    ));
}

fn pool(state: &GameState) -> Vec<(ObjectId, ManaType)> {
    state.players[0]
        .mana_pool
        .units()
        .map(|unit| (unit.source_id, unit.color))
        .collect()
}

fn tapped(state: &GameState, lands: &[ObjectId]) -> Vec<ObjectId> {
    lands
        .iter()
        .copied()
        .filter(|land| state.objects[land].tapped)
        .collect()
}

#[test]
fn cancel_at_payment_untaps_the_lands_tapped_for_the_spell() {
    let Board {
        mut runner,
        forests,
        spell,
    } = board(true);
    cast_by_hand(&mut runner, spell);
    tap(&mut runner, forests[0]);
    tap(&mut runner, forests[1]);

    cancel(&mut runner);
    let state = runner.state();
    assert_eq!(state.objects[&spell].zone, Zone::Hand);
    assert!(state.stack.is_empty());
    assert_eq!(tapped(state, &forests), vec![]);
    assert_eq!(pool(state), vec![], "the reversed taps' mana is gone");
    assert!(state.lands_tapped_for_mana.is_empty());
}

#[test]
fn cancel_keeps_mana_made_before_the_cast() {
    let Board {
        mut runner,
        forests,
        spell,
    } = board(true);
    // Mana floated at priority, before the cast was announced.
    tap(&mut runner, forests[0]);
    cast_by_hand(&mut runner, spell);
    tap(&mut runner, forests[1]);

    cancel(&mut runner);
    let state = runner.state();
    assert_eq!(state.objects[&spell].zone, Zone::Hand);
    assert_eq!(tapped(state, &forests), vec![forests[0]]);
    assert_eq!(pool(state), vec![(forests[0], ManaType::Green)]);
}

#[test]
fn the_spell_can_be_cast_again_with_the_untapped_lands() {
    let Board {
        mut runner,
        forests,
        spell,
    } = board(true);
    cast_by_hand(&mut runner, spell);
    for land in forests {
        tap(&mut runner, land);
    }
    cancel(&mut runner);
    assert_eq!(tapped(runner.state(), &forests), vec![]);

    cast_by_hand(&mut runner, spell);
    runner
        .act(GameAction::PassPriority)
        .expect("Pay taps what is still owed");
    let state = runner.state();
    assert_eq!(state.objects[&spell].zone, Zone::Stack);
    assert_eq!(tapped(state, &forests), forests.to_vec());
}

#[test]
fn without_fixed_stops_cancel_keeps_the_lands_tapped_and_their_mana() {
    let Board {
        mut runner,
        forests,
        spell,
    } = board(false);
    cast_by_hand(&mut runner, spell);
    tap(&mut runner, forests[0]);

    cancel(&mut runner);
    let state = runner.state();
    assert_eq!(state.objects[&spell].zone, Zone::Hand);
    assert_eq!(tapped(state, &forests), vec![forests[0]]);
    assert_eq!(pool(state), vec![(forests[0], ManaType::Green)]);
}

/// A cost paid before mana payment (Bitter Triumph's 3 life) makes the cancel
/// rewind the whole cast, taps included; the lands are untapped once and the
/// life comes back once.
#[test]
fn cancel_after_a_paid_life_cost_restores_the_cast_once() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario
        .add_spell_to_hand_from_oracle(P0, "Bitter Triumph", true, BITTER_TRIUMPH)
        .with_mana_cost(ManaCost::Cost {
            shards: vec![ManaCostShard::Black],
            generic: 1,
        })
        .id();
    let swamps = [(); 2].map(|_| scenario.add_basic_land(P0, ManaColor::Black));
    let foe = scenario.add_creature(P1, "Foe", 2, 2).id();
    let mut runner = scenario.build();
    runner.state_mut().format_config.fixed_stops = true;

    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Manual,
        })
        .expect("the cast is accepted");
    runner
        .act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(foe)),
        })
        .expect("the foe is targeted");
    runner
        .act(GameAction::DecideOptionalCost { index: 1 })
        .expect("pay 3 life");
    assert_eq!(runner.life(P0), 17);
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::ManaPayment { .. }
    ));
    tap(&mut runner, swamps[0]);

    cancel(&mut runner);
    let state = runner.state();
    assert_eq!(state.objects[&spell].zone, Zone::Hand);
    assert_eq!(runner.life(P0), 20);
    assert_eq!(tapped(state, &swamps), vec![]);
    assert_eq!(pool(state), vec![]);
}

/// A land whose mana ability paid life (Starting Town: "{T}, Pay 1 life: Add
/// one mana of any color") gives the life back with the untap, once.
#[test]
fn cancel_gives_back_life_paid_by_a_land_tapped_for_the_spell() {
    let Some(db) = shared_card_db() else {
        return;
    };
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let town = scenario.add_real_card(P0, "Starting Town", Zone::Battlefield, db);
    let forest = scenario.add_real_card(P0, "Forest", Zone::Battlefield, db);
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Hand, db);
    let mut runner = scenario.build();
    runner.state_mut().format_config.fixed_stops = true;

    cast_by_hand(&mut runner, bears);
    let (_, _, grouped) = legal_actions_full(runner.state());
    let green = grouped
        .get(&town)
        .into_iter()
        .flatten()
        .find(|action| match action {
            GameAction::TapLandForMana { selection }
            | GameAction::ActivateManaSource { selection } => {
                selection.mana_type == ManaType::Green
            }
            _ => false,
        })
        .cloned()
        .expect("Starting Town makes green for 1 life");
    runner.act(green).expect("Starting Town taps for green");
    if matches!(
        runner.state().waiting_for,
        WaitingFor::ChooseManaColor { .. }
    ) {
        runner
            .act(GameAction::ChooseManaColor {
                choice: ManaChoice::SingleColor(ManaType::Green),
                count: 1,
            })
            .expect("green chosen");
    }
    assert_eq!(runner.life(P0), 19);
    assert!(runner.state().objects[&town].tapped);

    cancel(&mut runner);
    let state = runner.state();
    assert_eq!(state.objects[&bears].zone, Zone::Hand);
    assert_eq!(runner.life(P0), 20);
    assert_eq!(tapped(state, &[town, forest]), vec![]);
    assert_eq!(pool(state), vec![]);
}
