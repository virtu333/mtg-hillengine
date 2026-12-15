//! Wish: "You may play a card you own from outside the game this turn."
//! (CR 400.11b). Resolving Wish only grants a one-use permission for the turn;
//! the player picks the sideboard card when they play it (Wish ruling). The
//! pick waits in hand for the player's next action: playing it uses the
//! permission up, and anything else puts the card back outside the game with
//! the permission still unused. The permission ends at cleanup (CR 514.2).
//! Burning Wish ("put it into your hand") keeps choosing at resolution.

use std::sync::Arc;

use engine::game::deck_loading::DeckEntry;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::{TargetFilter, TypeFilter, TypedFilter};
use engine::types::actions::{GameAction, OutsideGameSelection};
use engine::types::game_state::{
    AutoPassRequest, CastPaymentMode, OutsideGamePlayPermission, PlayerDeckPool, WaitingFor,
};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

/// P0 in the precombat main phase with `wish` in hand, Opt and an Island in
/// the sideboard, and three Mountains and an Island to pay for both spells.
fn game_with(wish: &str) -> (GameRunner, ObjectId) {
    let (runner, wish, _) = game_with_hand(wish, &[]);
    (runner, wish)
}

/// [`game_with`], plus `others` in P0's hand.
fn game_with_hand(wish: &str, others: &[&str]) -> (GameRunner, ObjectId, Vec<ObjectId>) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let wish = scenario.add_real_card(P0, wish, Zone::Hand, db);
    let others = others
        .iter()
        .map(|name| scenario.add_real_card(P0, name, Zone::Hand, db))
        .collect();
    for land in ["Mountain", "Mountain", "Mountain", "Island"] {
        scenario.add_real_card(P0, land, Zone::Battlefield, db);
    }
    let mut runner = scenario.build();
    let face = |name: &str| db.get_face_by_name(name).expect(name).clone();
    runner.state_mut().deck_pools = vec![PlayerDeckPool {
        player: P0,
        current_sideboard: Arc::new(vec![
            DeckEntry {
                card: face("Opt"),
                count: 1,
            },
            DeckEntry {
                card: face("Island"),
                count: 1,
            },
        ]),
        ..Default::default()
    }];
    (runner, wish, others)
}

fn cast_with(runner: &mut GameRunner, object_id: ObjectId, payment_mode: CastPaymentMode) {
    let card_id = runner.state().objects[&object_id].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id,
            card_id,
            targets: vec![],
            payment_mode,
        })
        .expect("castable");
}

fn cast(runner: &mut GameRunner, object_id: ObjectId) {
    cast_with(runner, object_id, CastPaymentMode::Auto);
}

fn resolve_wish(runner: &mut GameRunner, wish: ObjectId) {
    cast(runner, wish);
    runner.pass_both_players();
}

fn can_play_from_outside_game(runner: &GameRunner) -> bool {
    engine::ai_support::legal_actions(runner.state()).contains(&GameAction::PlayFromOutsideGame)
}

/// Uses the permission and picks sideboard entry `sideboard_index`; returns
/// the picked card's object in hand.
fn pick(runner: &mut GameRunner, sideboard_index: usize) -> ObjectId {
    runner
        .act(GameAction::PlayFromOutsideGame)
        .expect("the permission can be used");
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::OutsideGameChoice {
                play_this_turn: true,
                up_to: true,
                count: 1,
                ..
            }
        ),
        "using the permission offers the sideboard: {:?}",
        runner.state().waiting_for
    );
    runner
        .act(GameAction::ChooseOutsideGameCards {
            selections: vec![OutsideGameSelection::Sideboard { sideboard_index }],
        })
        .expect("pick");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { player: P0 }
    ));
    let picked = runner.state().outside_game_play_permissions[0]
        .picked
        .as_ref()
        .expect("the pick is recorded")
        .card
        .object_id;
    assert!(runner.state().players[0].hand.contains(&picked));
    picked
}

fn in_game(runner: &GameRunner, name: &str) -> bool {
    runner
        .state()
        .objects
        .values()
        .any(|object| object.name == name)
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
fn resolving_wish_grants_the_permission_without_choosing() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::Priority { player: P0 }
        ),
        "no card is chosen at resolution: {:?}",
        runner.state().waiting_for
    );
    assert_eq!(runner.state().outside_game_play_permissions.len(), 1);
    assert!(!in_game(&runner, "Opt"));
    assert!(can_play_from_outside_game(&runner));
}

#[test]
fn picked_card_is_cast_and_the_permission_is_used_up() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    let opt = pick(&mut runner, 0);
    cast(&mut runner, opt);
    runner.pass_both_players();
    assert_eq!(runner.state().objects[&opt].zone, Zone::Graveyard);
    assert!(runner.state().outside_game_play_permissions.is_empty());
    assert!(!can_play_from_outside_game(&runner), "one use only");
    assert_eq!(sideboard_copies_in_use(&runner), 1);
    runner.advance_to_end_step();
    runner.advance_to_upkeep();
    assert_eq!(runner.state().objects[&opt].zone, Zone::Graveyard);
}

/// The card is chosen when it is played, so other spells can come first
/// (Ruby Storm: Wish, then more spells, then the pick).
#[test]
fn permission_waits_while_other_spells_are_cast() {
    let (mut runner, wish, others) = game_with_hand("Wish", &["Memnite"]);
    let memnite = others[0];
    resolve_wish(&mut runner, wish);
    cast(&mut runner, memnite);
    runner.pass_both_players();
    assert_eq!(runner.state().objects[&memnite].zone, Zone::Battlefield);
    assert!(can_play_from_outside_game(&runner), "still unused");
    let opt = pick(&mut runner, 0);
    cast(&mut runner, opt);
    runner.pass_both_players();
    assert_eq!(runner.state().objects[&opt].zone, Zone::Graveyard);
}

/// "Play" includes playing a land, which uses the turn's land drop.
#[test]
fn picked_land_is_played() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    let island = pick(&mut runner, 1);
    let card_id = runner.state().objects[&island].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: island,
            card_id,
        })
        .expect("land drop available");
    assert_eq!(runner.state().objects[&island].zone, Zone::Battlefield);
    runner.act(GameAction::PassPriority).expect("pass");
    assert!(runner.state().outside_game_play_permissions.is_empty());
    assert_eq!(sideboard_copies_in_use(&runner), 1);
}

#[test]
fn doing_something_else_puts_the_pick_back_and_keeps_the_permission() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    pick(&mut runner, 0);
    assert_eq!(sideboard_copies_in_use(&runner), 1);
    runner.act(GameAction::PassPriority).expect("pass");
    assert!(!in_game(&runner, "Opt"), "the unplayed pick left the game");
    assert_eq!(
        sideboard_copies_in_use(&runner),
        0,
        "its sideboard copy is free"
    );
    let permissions = &runner.state().outside_game_play_permissions;
    assert_eq!(permissions.len(), 1);
    assert!(permissions[0].picked.is_none(), "the permission is unused");
}

/// Cancelling the cast returns the card to hand; it is still the pick, and
/// casting it afterwards uses the permission.
#[test]
fn cancelled_cast_keeps_the_pick() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    let opt = pick(&mut runner, 0);
    cast_with(&mut runner, opt, CastPaymentMode::Manual);
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }),
        "manual payment stops for mana: {:?}",
        runner.state().waiting_for
    );
    runner.act(GameAction::CancelCast).expect("cancel");
    assert!(runner.state().players[0].hand.contains(&opt));
    cast(&mut runner, opt);
    runner.pass_both_players();
    assert_eq!(runner.state().objects[&opt].zone, Zone::Graveyard);
    assert!(runner.state().outside_game_play_permissions.is_empty());
}

#[test]
fn unused_permission_ends_at_cleanup() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    runner.advance_to_end_step();
    assert_eq!(runner.state().outside_game_play_permissions.len(), 1);
    runner.advance_to_upkeep();
    assert!(runner.state().outside_game_play_permissions.is_empty());
    assert!(!in_game(&runner, "Opt"));
}

/// The permission is the owner's to see; the opponent's view drops it.
#[test]
fn opponent_does_not_see_the_permission() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    pick(&mut runner, 0);
    let own = engine::game::visibility::filter_state_for_viewer(runner.state(), P0);
    assert_eq!(own.outside_game_play_permissions.len(), 1);
    let opponent = engine::game::visibility::filter_state_for_viewer(runner.state(), P1);
    assert!(opponent.outside_game_play_permissions.is_empty());
}

/// Review finding: auto-passing never ran the action-boundary settle, so a
/// pick could wait in hand through later steps. Any pass ends it.
#[test]
fn auto_pass_puts_the_pick_back() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    pick(&mut runner, 0);
    runner
        .act(GameAction::SetAutoPass {
            mode: AutoPassRequest::UntilTurnBoundary {
                until: Default::default(),
                first_pass: Default::default(),
            },
        })
        .expect("auto-pass");
    assert!(!in_game(&runner, "Opt"), "the unplayed pick left the game");
    assert_eq!(sideboard_copies_in_use(&runner), 0);
}

/// Review finding: reordering the hand (dragging the new card) is a
/// preference, not a game action, and must not put the pick back.
#[test]
fn reordering_the_hand_keeps_the_pick() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    let opt = pick(&mut runner, 0);
    let mut order = runner.state().players[0]
        .hand
        .iter()
        .copied()
        .collect::<Vec<_>>();
    order.reverse();
    runner
        .act(GameAction::ReorderHand { order })
        .expect("reorder");
    assert!(runner.state().players[0].hand.contains(&opt));
    cast(&mut runner, opt);
    runner.pass_both_players();
    assert_eq!(runner.state().objects[&opt].zone, Zone::Graveyard);
}

/// Review finding: a pick that leaves hand without being played (here moved
/// to the graveyard the way a mana ability's discard cost would) was not
/// played: it goes back outside the game and the permission stays unused.
#[test]
fn pick_that_leaves_hand_unplayed_goes_back() {
    let (mut runner, wish) = game_with("Wish");
    resolve_wish(&mut runner, wish);
    let opt = pick(&mut runner, 0);
    {
        let state = runner.state_mut();
        state.players[0].hand.retain(|id| *id != opt);
        state.players[0].graveyard.push_back(opt);
        state.objects.get_mut(&opt).expect("Opt").zone = Zone::Graveyard;
    }
    runner.act(GameAction::PassPriority).expect("pass");
    assert!(!in_game(&runner, "Opt"));
    assert_eq!(sideboard_copies_in_use(&runner), 0);
    let permissions = &runner.state().outside_game_play_permissions;
    assert_eq!(permissions.len(), 1);
    assert!(permissions[0].picked.is_none());
}

/// Review finding: the permission keeps the effect's filter, so a "cast an
/// instant card you own from outside the game this turn" permission offers
/// only instants.
#[test]
fn permission_offers_only_cards_its_filter_covers() {
    let (mut runner, _wish) = game_with("Wish");
    runner.state_mut().outside_game_play_permissions = vec![OutsideGamePlayPermission {
        player: P0,
        source_id: ObjectId(9_999),
        filter: TargetFilter::Typed(TypedFilter::new(TypeFilter::Instant)),
        picked: None,
    }];
    runner
        .act(GameAction::PlayFromOutsideGame)
        .expect("the permission can be used");
    let WaitingFor::OutsideGameChoice { choices, .. } = &runner.state().waiting_for else {
        panic!("expected the pick: {:?}", runner.state().waiting_for);
    };
    let names: Vec<&str> = choices.iter().map(|choice| choice.name.as_str()).collect();
    assert_eq!(names, ["Opt"], "the Island is not an instant");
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
    assert!(runner.state().outside_game_play_permissions.is_empty());
    runner
        .act(GameAction::ChooseOutsideGameCards {
            selections: vec![OutsideGameSelection::Sideboard { sideboard_index: 0 }],
        })
        .expect("choose Grapeshot");
    runner.act(GameAction::PassPriority).expect("pass");
    runner.advance_to_end_step();
    runner.advance_to_upkeep();
    assert!(runner.state().players[0]
        .hand
        .iter()
        .any(|id| runner.state().objects[id].name == "Grapeshot"));
}
