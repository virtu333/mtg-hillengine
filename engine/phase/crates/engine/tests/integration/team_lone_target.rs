//! Fixed stops (the session capability for matches between people): a player's
//! own spell or activated ability asks for its target even when only one object
//! is legal, so the play is not put together for them and they can still
//! cancel (CR 601.2c, CR 602.2b). Without fixed stops Phase keeps declaring the
//! lone target itself, and a lone player target (the one opponent) is declared
//! automatically either way.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

struct Board {
    runner: GameRunner,
    /// P0's card: a spell in hand or a permanent with an activated ability.
    card: ObjectId,
    /// P1's lone creature.
    creature: ObjectId,
}

/// `card` for P0 in `zone`, one Grizzly Bears for P1, and plenty of mana.
fn board(card: &str, zone: Zone, fixed_stops: bool) -> Option<Board> {
    let db = shared_card_db()?;
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let card = scenario.add_real_card(P0, card, zone, db);
    let creature = scenario.add_real_card(P1, "Grizzly Bears", Zone::Battlefield, db);
    let mut runner = scenario.build();
    runner.state_mut().format_config.fixed_stops = fixed_stops;
    let pool = &mut runner.state_mut().players[0].mana_pool;
    for mana in [
        ManaType::White,
        ManaType::White,
        ManaType::Black,
        ManaType::Black,
        ManaType::Colorless,
        ManaType::Colorless,
        ManaType::Colorless,
    ] {
        pool.add(ManaUnit::new(mana, ObjectId(0), false, vec![]));
    }
    Some(Board {
        runner,
        card,
        creature,
    })
}

fn cast(runner: &mut GameRunner, spell: ObjectId) {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("the cast is accepted");
}

fn asks_for(runner: &GameRunner, target: ObjectId) -> bool {
    matches!(
        &runner.state().waiting_for,
        WaitingFor::TargetSelection { target_slots, .. }
            if target_slots.len() == 1
                && target_slots[0].legal_targets == vec![TargetRef::Object(target)]
    )
}

fn stack_top_targets(runner: &GameRunner) -> Vec<TargetRef> {
    let top = runner.state().stack.last().expect("something on the stack");
    top.ability()
        .map(|ability| ability.targets.clone())
        .unwrap_or_default()
}

#[test]
fn fixed_stops_asks_for_a_lone_creature_target_and_cancel_puts_the_spell_back() {
    let Some(Board {
        mut runner,
        card: murder,
        creature: bears,
    }) = board("Murder", Zone::Hand, true)
    else {
        return;
    };

    cast(&mut runner, murder);
    assert!(
        asks_for(&runner, bears),
        "the caster picks the lone target: {:?}",
        runner.state().waiting_for
    );

    runner.act(GameAction::CancelCast).expect("cancel the cast");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { player: P0 }
    ));
    assert_eq!(runner.state().objects[&murder].zone, Zone::Hand);
    assert!(runner.state().stack.is_empty());

    cast(&mut runner, murder);
    runner
        .act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(bears)),
        })
        .expect("choose the target");
    assert_eq!(stack_top_targets(&runner), vec![TargetRef::Object(bears)]);
}

#[test]
fn without_fixed_stops_the_lone_target_is_declared_for_the_caster() {
    let Some(Board {
        mut runner,
        card: murder,
        creature: bears,
    }) = board("Murder", Zone::Hand, false)
    else {
        return;
    };

    cast(&mut runner, murder);
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { .. }
    ));
    assert_eq!(stack_top_targets(&runner), vec![TargetRef::Object(bears)]);
}

#[test]
fn fixed_stops_asks_where_a_lone_aura_goes() {
    let Some(Board {
        mut runner,
        card: pacifism,
        creature: bears,
    }) = board("Pacifism", Zone::Hand, true)
    else {
        return;
    };

    cast(&mut runner, pacifism);
    assert!(
        asks_for(&runner, bears),
        "the caster picks the lone creature to enchant: {:?}",
        runner.state().waiting_for
    );
}

#[test]
fn fixed_stops_asks_for_a_lone_target_of_an_activated_ability() {
    let Some(Board {
        mut runner,
        card: assassin,
        creature: bears,
    }) = board("Royal Assassin", Zone::Battlefield, true)
    else {
        return;
    };
    // CR 701.26a: Royal Assassin destroys a tapped creature; the Bears is the only one.
    runner
        .state_mut()
        .objects
        .get_mut(&bears)
        .expect("bears")
        .tapped = true;

    runner
        .act(GameAction::ActivateAbility {
            source_id: assassin,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("activate");
    assert!(
        asks_for(&runner, bears),
        "the activator picks the lone target: {:?}",
        runner.state().waiting_for
    );

    runner
        .act(GameAction::CancelCast)
        .expect("cancel the activation");
    assert!(runner.state().stack.is_empty());
    assert!(
        !runner.state().objects[&assassin].tapped,
        "a cancelled activation pays nothing"
    );
}

#[test]
fn fixed_stops_still_declares_a_lone_opponent_target() {
    let Some(Board {
        mut runner,
        card: duress,
        ..
    }) = board("Duress", Zone::Hand, true)
    else {
        return;
    };

    cast(&mut runner, duress);
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { .. }
    ));
    assert_eq!(stack_top_targets(&runner), vec![TargetRef::Player(P1)]);
}

#[test]
fn fixed_stops_keeps_the_payment_choice_of_a_modal_spell_that_asks_for_its_target() {
    // Orzhov Charm, "destroy target creature" mode, at the lone Grizzly Bears:
    // the caster who chose to pay by hand still pays by hand after picking it.
    let Some(Board {
        mut runner,
        card: charm,
        creature: bears,
    }) = board("Orzhov Charm", Zone::Hand, true)
    else {
        return;
    };

    let card_id = runner.state().objects[&charm].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: charm,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Manual,
        })
        .expect("the cast is accepted");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ModeChoice { .. }),
        "Orzhov Charm asks for its mode: {:?}",
        runner.state().waiting_for
    );
    runner
        .act(GameAction::SelectModes { indices: vec![1] })
        .expect("choose the destroy mode");
    assert!(
        asks_for(&runner, bears),
        "the caster picks the lone target: {:?}",
        runner.state().waiting_for
    );
    match &runner.state().waiting_for {
        WaitingFor::TargetSelection { pending_cast, .. } => {
            assert_eq!(pending_cast.payment_mode, CastPaymentMode::Manual);
        }
        other => panic!("expected the target prompt, got {other:?}"),
    }

    runner
        .act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(bears)),
        })
        .expect("choose the target");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }),
        "paying by hand stops at the payment step: {:?}",
        runner.state().waiting_for
    );
}
