//! Undoing a manual mana activation that paid life (Great Hall of the
//! Biblioplex, Starting Town: "{T}, Pay 1 life: Add one mana of any color").
//!
//! CR 733.1: when a player backs out of an illegal play, they may reverse the
//! legal mana abilities they activated while making it. Phase's undo
//! (`UntapLandForMana`) used to refuse any activation that paid life, so a
//! player who tapped Starting Town for a cast they then couldn't finish kept
//! the land tapped, the life paid and the mana floating. These tests pin the
//! undo giving back the tap, the mana and the life together, the choice to keep
//! the activation instead, and the cases where the life payment was observed
//! by a trigger and the undo is withheld.

use engine::ai_support::legal_actions_full;
use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, ManaChoice, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::ManaType;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const STARTING_TOWN: &str = "Starting Town";
const GREAT_HALL: &str = "Great Hall of the Biblioplex";

struct Board {
    runner: GameRunner,
    life_land: ObjectId,
    plains: ObjectId,
    islands: [ObjectId; 2],
    spell: ObjectId,
}

fn board(life_land: &str, spell: &str, extra: &[&str]) -> Board {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let life_land = scenario.add_real_card(P0, life_land, Zone::Battlefield, db);
    let plains = scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    let islands = [
        scenario.add_real_card(P0, "Island", Zone::Battlefield, db),
        scenario.add_real_card(P0, "Island", Zone::Battlefield, db),
    ];
    for card in extra {
        scenario.add_real_card(P0, card, Zone::Battlefield, db);
    }
    let spell = scenario.add_real_card(P0, spell, Zone::Hand, db);
    for _ in 0..8 {
        scenario.add_real_card(P0, "Island", Zone::Library, db);
    }
    Board {
        runner: scenario.build(),
        life_land,
        plains,
        islands,
        spell,
    }
}

fn begin_manual_cast(runner: &mut GameRunner, spell: ObjectId) {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Manual,
        })
        .expect("the cast is announced");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }),
        "{:?}",
        runner.state().waiting_for
    );
}

/// Tap `source` for `mana` through the action the engine offers.
fn tap(runner: &mut GameRunner, source: ObjectId, mana: ManaType) {
    let (_, _, grouped) = legal_actions_full(runner.state());
    let action = grouped
        .get(&source)
        .into_iter()
        .flatten()
        .find(|action| match action {
            GameAction::TapLandForMana { selection }
            | GameAction::ActivateManaSource { selection } => selection.mana_type == mana,
            _ => false,
        })
        .cloned()
        .unwrap_or_else(|| panic!("no mana action for {source:?} making {mana:?}"));
    runner.act(action).expect("the mana ability activates");
    if matches!(
        runner.state().waiting_for,
        WaitingFor::ChooseManaColor { .. }
    ) {
        runner
            .act(GameAction::ChooseManaColor {
                choice: ManaChoice::SingleColor(mana),
                count: 1,
            })
            .expect("colour chosen");
    }
}

/// The undo affordance the engine publishes to the payer
/// (`DerivedViews::undoable_mana_taps`), derived as every transport does.
fn undo_offered(runner: &GameRunner, source: ObjectId) -> bool {
    let state = runner.state();
    let filtered = engine::game::visibility::filter_state_for_viewer(state, P0);
    engine::game::derived_views::derive_filtered_views(state, &filtered, Some(P0))
        .undoable_mana_taps
        .contains(&source)
}

fn life(runner: &GameRunner) -> i32 {
    runner.state().players[0].life
}

fn pool(runner: &GameRunner) -> usize {
    runner.state().players[0].mana_pool.count_where(|_| true)
}

fn tapped(runner: &GameRunner, id: ObjectId) -> bool {
    runner.state().objects[&id].tapped
}

/// The reviewer's case for each land: Beza ({2}{W}{W}) paid with Plains, both
/// Islands and the life land. With Starting Town's red (or Great Hall's
/// instant-and-sorcery-only white) there is one usable {W}, so finishing the
/// payment is refused. Undoing all four activations and cancelling leaves the
/// player at 20 life with four untapped lands and no mana.
/// CR 733.1 + CR 119.4 + CR 601.2h + CR 106.6.
fn refused_payment_is_fully_undone(life_land: &str, mana: ManaType) {
    let Board {
        mut runner,
        life_land,
        plains,
        islands,
        spell,
    } = board(life_land, "Beza, the Bounding Spring", &[]);
    begin_manual_cast(&mut runner, spell);
    tap(&mut runner, plains, ManaType::White);
    tap(&mut runner, islands[0], ManaType::Blue);
    tap(&mut runner, islands[1], ManaType::Blue);
    tap(&mut runner, life_land, mana);
    assert_eq!(
        life(&runner),
        19,
        "the life land's colored mana cost 1 life"
    );
    assert_eq!(pool(&runner), 4);
    assert!(
        runner.act(GameAction::PassPriority).is_err(),
        "only one {{W}} can pay Beza, so the payment is refused"
    );
    assert!(
        undo_offered(&runner, life_land),
        "the life land's tap can be undone"
    );
    for land in [plains, islands[0], islands[1], life_land] {
        runner
            .act(GameAction::UntapLandForMana { object_id: land })
            .expect("each activation can be undone");
    }
    assert_eq!(life(&runner), 20, "the life paid comes back");
    assert_eq!(runner.state().players[0].life_lost_this_turn, 0);
    assert_eq!(runner.state().players[0].life_gained_this_turn, 0);
    assert_eq!(pool(&runner), 0, "no mana is left");
    for land in [plains, islands[0], islands[1], life_land] {
        assert!(!tapped(&runner, land));
    }
    runner
        .act(GameAction::CancelCast)
        .expect("the cast is cancelled");
    assert_eq!(runner.state().objects[&spell].zone, Zone::Hand);
    assert_eq!(life(&runner), 20);
    assert!(runner.state().pending_trigger.is_none());
    assert!(runner.state().deferred_triggers.is_empty());
}

#[test]
fn starting_town_red_is_undone_with_its_life_after_a_refused_payment() {
    refused_payment_is_fully_undone(STARTING_TOWN, ManaType::Red);
}

#[test]
fn great_halls_restricted_white_is_undone_with_its_life_after_a_refused_payment() {
    refused_payment_is_fully_undone(GREAT_HALL, ManaType::White);
}

/// CR 733.1 says the player *may* reverse the mana abilities: backing out
/// without undoing keeps the activation. Life stays at 19, the land stays
/// tapped, and its mana stays in the pool.
#[test]
fn cancelling_without_undo_keeps_the_life_paid_activation() {
    let Board {
        mut runner,
        life_land,
        spell,
        ..
    } = board(STARTING_TOWN, "Beza, the Bounding Spring", &[]);
    begin_manual_cast(&mut runner, spell);
    tap(&mut runner, life_land, ManaType::Red);
    runner
        .act(GameAction::CancelCast)
        .expect("the cast is cancelled");
    assert_eq!(life(&runner), 19);
    assert!(tapped(&runner, life_land));
    assert_eq!(
        runner.state().players[0]
            .mana_pool
            .count_where(|unit| unit.source_id == life_land),
        1,
        "the red mana stays"
    );
}

/// Undo, tap again, undo again: each undo gives back only the life its own
/// activation paid.
#[test]
fn a_second_undo_refunds_only_its_own_payment() {
    let Board {
        mut runner,
        life_land,
        spell,
        ..
    } = board(STARTING_TOWN, "Beza, the Bounding Spring", &[]);
    begin_manual_cast(&mut runner, spell);
    for _ in 0..2 {
        tap(&mut runner, life_land, ManaType::Green);
        assert_eq!(life(&runner), 19);
        assert!(undo_offered(&runner, life_land));
        runner
            .act(GameAction::UntapLandForMana {
                object_id: life_land,
            })
            .expect("undo");
        assert_eq!(life(&runner), 20);
        assert!(!tapped(&runner, life_land));
        assert_eq!(pool(&runner), 0);
    }
    // The free {C} ability is undone without touching life.
    tap(&mut runner, life_land, ManaType::Colorless);
    assert_eq!(life(&runner), 20);
    runner
        .act(GameAction::UntapLandForMana {
            object_id: life_land,
        })
        .expect("undo the free tap");
    assert_eq!(life(&runner), 20);
    assert_eq!(pool(&runner), 0);
}

/// With Vilis, Broker of Blood ("Whenever you lose life, draw that many
/// cards") on the battlefield, paying the life triggers Vilis. Undo can't take
/// a trigger back, so the life-paid activation is not offered an undo and
/// stays paid. CR 603.2 + CR 733.1.
#[test]
fn no_undo_when_a_trigger_saw_the_life_payment() {
    let Board {
        mut runner,
        life_land,
        plains,
        spell,
        ..
    } = board(
        STARTING_TOWN,
        "Beza, the Bounding Spring",
        &["Vilis, Broker of Blood"],
    );
    begin_manual_cast(&mut runner, spell);
    tap(&mut runner, plains, ManaType::White);
    tap(&mut runner, life_land, ManaType::Red);
    assert_eq!(life(&runner), 19);
    assert!(!undo_offered(&runner, life_land));
    assert!(runner
        .act(GameAction::UntapLandForMana {
            object_id: life_land,
        })
        .is_err());
    assert_eq!(life(&runner), 19);
    assert!(tapped(&runner, life_land));
    // The free Plains tap is still undoable.
    runner
        .act(GameAction::UntapLandForMana { object_id: plains })
        .expect("the Plains undo is unaffected");
}

/// A legal cast paid with Starting Town's colored mana goes through: the life
/// stays paid and nothing is left to undo. Stock Up costs {2}{U}.
#[test]
fn a_finished_payment_keeps_the_life_paid() {
    let Board {
        mut runner,
        life_land,
        islands,
        spell,
        ..
    } = board(STARTING_TOWN, "Stock Up", &[]);
    begin_manual_cast(&mut runner, spell);
    tap(&mut runner, islands[0], ManaType::Blue);
    tap(&mut runner, islands[1], ManaType::Blue);
    tap(&mut runner, life_land, ManaType::Black);
    runner
        .act(GameAction::PassPriority)
        .expect("the payment is legal");
    assert!(runner.state().stack.iter().any(|entry| entry.id == spell));
    assert_eq!(life(&runner), 19);
    assert!(!undo_offered(&runner, life_land));
    assert!(runner.state().mana_tap_life_paid.is_empty());
}
