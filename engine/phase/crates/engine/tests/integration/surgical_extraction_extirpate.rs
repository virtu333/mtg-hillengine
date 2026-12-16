//! Graveyard hate for Modern: Surgical Extraction and Extirpate, through real
//! card data and real casts.
//!
//! Surgical Extraction ({B/P}, instant): "Choose target card in a graveyard
//! other than a basic land card. Search its owner's graveyard, hand, and
//! library for any number of cards with the same name as that card and exile
//! them. Then that player shuffles."
//!
//! Extirpate ({B}, instant, split second): the same with "all cards".
//!
//! Covers: the chosen copies leave every zone; zero picks is legal and the
//! OWNER still shuffles (CR 107.1c + CR 701.23b + CR 701.24a); a target gone
//! before resolution means no search and no shuffle (CR 608.2b); the Phyrexian symbol paid
//! with 2 life (CR 107.4f); Extirpate exiles every copy with no choice, and
//! split second keeps the opponent from answering (CR 702.61a).

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::events::{GameEvent, PlayerActionKind};
use engine::types::game_state::{CastPaymentMode, ShardChoice, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

struct Board {
    runner: GameRunner,
    /// Pay Phyrexian symbols with life (no Swamp) or mana.
    pay_life: bool,
    spell: ObjectId,
    /// P1's Lightning Bolts: graveyard (the target), graveyard, hand, library.
    target: ObjectId,
    graveyard_copy: ObjectId,
    hand_copy: ObjectId,
    library_copy: ObjectId,
    /// Other cards that must stay where they are.
    other_graveyard: ObjectId,
    other_library: ObjectId,
}

fn board(spell: &str, swamps: usize) -> Board {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, spell, Zone::Hand, db);
    for _ in 0..swamps {
        scenario.add_real_card(P0, "Swamp", Zone::Battlefield, db);
    }
    scenario.add_real_card(P1, "Mountain", Zone::Battlefield, db);
    let target = scenario.add_real_card(P1, "Lightning Bolt", Zone::Graveyard, db);
    let graveyard_copy = scenario.add_real_card(P1, "Lightning Bolt", Zone::Graveyard, db);
    let other_graveyard = scenario.add_real_card(P1, "Opt", Zone::Graveyard, db);
    let hand_copy = scenario.add_real_card(P1, "Lightning Bolt", Zone::Hand, db);
    let other_library = scenario.add_real_card(P1, "Opt", Zone::Library, db);
    let library_copy = scenario.add_real_card(P1, "Lightning Bolt", Zone::Library, db);
    scenario.add_real_card(P1, "Island", Zone::Library, db);
    Board {
        runner: scenario.build(),
        pay_life: swamps == 0,
        spell,
        target,
        graveyard_copy,
        hand_copy,
        library_copy,
        other_graveyard,
        other_library,
    }
}

/// Casts `board.spell` at the target and passes until it resolves or asks
/// a question. Returns every event.
fn cast_at_target(board: &mut Board) -> Vec<GameEvent> {
    let mut events = cast_only(board);
    events.extend(pass_until_resolved(board));
    events
}

/// Casts `board.spell` at the target and pays for it, leaving it on the stack.
fn cast_only(board: &mut Board) -> Vec<GameEvent> {
    let mut events = Vec::new();
    let card_id = board.runner.state().objects[&board.spell].card_id;
    let result = board
        .runner
        .act(GameAction::CastSpell {
            object_id: board.spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("castable");
    events.extend(result.events);
    if matches!(board.runner.state().waiting_for, WaitingFor::TargetSelection { .. }) {
        let result = board
            .runner
            .act(GameAction::SelectTargets {
                targets: vec![TargetRef::Object(board.target)],
            })
            .expect("legal target");
        events.extend(result.events);
    }
    // CR 107.4f + CR 601.2b: Surgical Extraction's {B/P} asks how it is paid.
    if let WaitingFor::PhyrexianPayment { shards, .. } = &board.runner.state().waiting_for {
        let choice = if board.pay_life {
            ShardChoice::PayLife
        } else {
            ShardChoice::PayMana
        };
        let choices = vec![choice; shards.len()];
        let result = board
            .runner
            .act(GameAction::SubmitPhyrexianChoices { choices })
            .expect("Phyrexian payment");
        events.extend(result.events);
    }
    events
}

fn pass_until_resolved(board: &mut Board) -> Vec<GameEvent> {
    let mut events = Vec::new();
    for _ in 0..4 {
        if !matches!(board.runner.state().waiting_for, WaitingFor::Priority { .. })
            || board.runner.state().stack.is_empty()
        {
            break;
        }
        let result = board.runner.act(GameAction::PassPriority).expect("pass");
        events.extend(result.events);
    }
    events
}

fn shuffles(events: &[GameEvent], player: PlayerId) -> usize {
    events
        .iter()
        .filter(|event| {
            matches!(
                event,
                GameEvent::PlayerPerformedAction {
                    player_id,
                    action: PlayerActionKind::ShuffledLibrary,
                    ..
                } if *player_id == player
            )
        })
        .count()
}

fn zone(board: &Board, id: ObjectId) -> Zone {
    board.runner.state().objects[&id].zone
}

fn choose(board: &mut Board, cards: Vec<ObjectId>) -> Vec<GameEvent> {
    let WaitingFor::SearchChoice { cards: offered, up_to, .. } =
        board.runner.state().waiting_for.clone()
    else {
        panic!("expected the search: {:?}", board.runner.state().waiting_for);
    };
    assert!(up_to, "any number: zero is allowed");
    for card in [board.target, board.graveyard_copy, board.hand_copy, board.library_copy] {
        assert!(offered.contains(&card), "every Bolt is offered: {offered:?}");
    }
    assert!(!offered.contains(&board.other_graveyard) && !offered.contains(&board.other_library));
    board
        .runner
        .act(GameAction::SelectCards { cards })
        .expect("pick")
        .events
}

#[test]
fn surgical_extraction_exiles_the_chosen_copies_and_the_owner_shuffles() {
    let mut board = board("Surgical Extraction", 1);
    let mut events = cast_at_target(&mut board);
    let picks = vec![board.target, board.hand_copy, board.library_copy];
    events.extend(choose(&mut board, picks));
    assert_eq!(zone(&board, board.target), Zone::Exile);
    assert_eq!(zone(&board, board.hand_copy), Zone::Exile);
    assert_eq!(zone(&board, board.library_copy), Zone::Exile);
    assert_eq!(zone(&board, board.graveyard_copy), Zone::Graveyard, "not chosen");
    assert_eq!(zone(&board, board.other_graveyard), Zone::Graveyard);
    assert_eq!(zone(&board, board.other_library), Zone::Library);
    assert_eq!(shuffles(&events, P1), 1, "the target's owner shuffles");
    assert_eq!(shuffles(&events, P0), 0, "the caster doesn't");
    assert_eq!(zone(&board, board.spell), Zone::Graveyard);
}

/// "Any number" includes zero; "Then that player shuffles" still happens.
#[test]
fn surgical_extraction_with_no_cards_chosen_still_shuffles_the_owner() {
    let mut board = board("Surgical Extraction", 1);
    let mut events = cast_at_target(&mut board);
    events.extend(choose(&mut board, vec![]));
    for card in [board.target, board.graveyard_copy] {
        assert_eq!(zone(&board, card), Zone::Graveyard);
    }
    assert_eq!(zone(&board, board.hand_copy), Zone::Hand);
    assert_eq!(zone(&board, board.library_copy), Zone::Library);
    assert_eq!(shuffles(&events, P1), 1, "the target's owner shuffles");
    assert_eq!(shuffles(&events, P0), 0);
}

/// CR 608.2b: the target leaves the graveyard in response, so its only
/// target is illegal and the spell does nothing: no exile, no shuffle.
#[test]
fn surgical_extraction_does_nothing_when_its_target_leaves_first() {
    let mut board = board("Surgical Extraction", 1);
    let mut events = cast_only(&mut board);
    engine::game::zones::move_to_zone(
        board.runner.state_mut(),
        board.target,
        Zone::Exile,
        &mut events,
    );
    events.extend(pass_until_resolved(&mut board));
    assert!(
        !matches!(board.runner.state().waiting_for, WaitingFor::SearchChoice { .. }),
        "no search: {:?}",
        board.runner.state().waiting_for
    );
    assert_eq!(zone(&board, board.graveyard_copy), Zone::Graveyard);
    assert_eq!(zone(&board, board.hand_copy), Zone::Hand);
    assert_eq!(zone(&board, board.library_copy), Zone::Library);
    assert_eq!(shuffles(&events, P1), 0);
    assert_eq!(shuffles(&events, P0), 0);
    assert_eq!(zone(&board, board.spell), Zone::Graveyard);
}

/// CR 107.4f: with no black mana, {B/P} is paid with 2 life.
#[test]
fn surgical_extraction_is_paid_with_life_without_black_mana() {
    let mut board = board("Surgical Extraction", 0);
    let life = board.runner.state().players[0].life;
    cast_at_target(&mut board);
    assert!(
        matches!(board.runner.state().waiting_for, WaitingFor::SearchChoice { .. }),
        "cast and resolved for life: {:?}",
        board.runner.state().waiting_for
    );
    assert_eq!(board.runner.state().players[0].life, life - 2);
}

/// Extirpate: "all cards", so no choice; the owner shuffles.
#[test]
fn extirpate_exiles_every_copy_and_the_owner_shuffles() {
    let mut board = board("Extirpate", 1);
    let events = cast_at_target(&mut board);
    for card in [board.target, board.graveyard_copy, board.hand_copy, board.library_copy] {
        assert_eq!(zone(&board, card), Zone::Exile, "every Bolt is exiled");
    }
    assert_eq!(zone(&board, board.other_graveyard), Zone::Graveyard);
    assert_eq!(zone(&board, board.other_library), Zone::Library);
    assert_eq!(shuffles(&events, P1), 1);
    assert_eq!(shuffles(&events, P0), 0);
}

/// CR 702.61a: while Extirpate is on the stack the opponent can't cast the
/// Bolt in hand in response.
#[test]
fn extirpate_has_split_second() {
    let mut board = board("Extirpate", 1);
    let card_id = board.runner.state().objects[&board.spell].card_id;
    board
        .runner
        .act(GameAction::CastSpell {
            object_id: board.spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("castable");
    if matches!(board.runner.state().waiting_for, WaitingFor::TargetSelection { .. }) {
        board
            .runner
            .act(GameAction::SelectTargets {
                targets: vec![TargetRef::Object(board.target)],
            })
            .expect("legal target");
    }
    board.runner.act(GameAction::PassPriority).expect("pass to P1");
    assert!(matches!(
        board.runner.state().waiting_for,
        WaitingFor::Priority { player: P1 }
    ));
    let casts = engine::ai_support::legal_actions(board.runner.state())
        .into_iter()
        .filter(|action| matches!(action, GameAction::CastSpell { .. }))
        .count();
    assert_eq!(casts, 0, "split second: no spells in response");
    let bolt_card = board.runner.state().objects[&board.hand_copy].card_id;
    assert!(board
        .runner
        .act(GameAction::CastSpell {
            object_id: board.hand_copy,
            card_id: bolt_card,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .is_err());
}

/// The controller-axis form of the same text: "Exile target nonbasic land.
/// Search its controller's graveyard, hand, and library for any number of
/// cards with the same name as that land and exile them. Then that player
/// shuffles." (Crumble to Dust). Zero picks still makes that player shuffle
/// (CR 107.1c + CR 701.24a).
#[test]
fn crumble_to_dust_with_no_cards_chosen_still_shuffles_the_controller() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, "Crumble to Dust", Zone::Hand, db);
    for _ in 0..4 {
        scenario.add_real_card(P0, "Mountain", Zone::Battlefield, db);
    }
    let target = scenario.add_real_card(P1, "Ancient Tomb", Zone::Battlefield, db);
    let library_copy = scenario.add_real_card(P1, "Ancient Tomb", Zone::Library, db);
    scenario.add_real_card(P1, "Island", Zone::Library, db);
    let mut runner = scenario.build();
    let mut events = Vec::new();
    let card_id = runner.state().objects[&spell].card_id;
    let result = runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("castable");
    events.extend(result.events);
    if matches!(runner.state().waiting_for, WaitingFor::TargetSelection { .. }) {
        let result = runner
            .act(GameAction::SelectTargets {
                targets: vec![TargetRef::Object(target)],
            })
            .expect("legal target");
        events.extend(result.events);
    }
    for _ in 0..4 {
        if !matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
            || runner.state().stack.is_empty()
        {
            break;
        }
        events.extend(runner.act(GameAction::PassPriority).expect("pass").events);
    }
    let WaitingFor::SearchChoice { cards: offered, .. } = runner.state().waiting_for.clone()
    else {
        panic!("expected the search: {:?}", runner.state().waiting_for);
    };
    assert!(offered.contains(&library_copy), "{offered:?}");
    events.extend(
        runner
            .act(GameAction::SelectCards { cards: vec![] })
            .expect("pick none")
            .events,
    );
    assert_eq!(runner.state().objects[&target].zone, Zone::Exile);
    assert_eq!(runner.state().objects[&library_copy].zone, Zone::Library);
    assert_eq!(shuffles(&events, P1), 1, "the land's controller shuffles");
    assert_eq!(shuffles(&events, P0), 0);
}
