//! What each seat is told when a hand or a library top is shown: the scenarios
//! from the team table information audit (Duress, Deep-Cavern Bat, Mishra's
//! Bauble, Courser of Kruphix, scry, Stock Up, Subtlety), played on real cards
//! through the production pipeline. Each test checks the rules outcome, the prompt's display context
//! and, per viewer, which card identities the projection carries — the chooser
//! must see every card they are entitled to, and no other seat or spectator
//! may learn a private look.
//!
//! A is P0 (the caster), B is P1 (the target).

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::game::visibility::{filter_state_for_unseated_viewer, filter_state_for_viewer};
use engine::types::actions::{GameAction, LibraryTopArrangement};
use engine::types::game_state::{
    ChosenCardFate, GameState, HandExposure, RevealHandChoice, WaitingFor,
};
use engine::types::identifiers::ObjectId;
use engine::types::log::{LogImportance, LogSegment};
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;
use engine::types::TargetRef;

use crate::support::shared_card_db;

fn db() -> &'static engine::database::card_db::CardDatabase {
    shared_card_db().expect("card data")
}

fn add(scenario: &mut GameScenario, player: PlayerId, name: &str, zone: Zone) -> ObjectId {
    scenario.add_real_card(player, name, zone, db())
}

/// B's hand from the audit: three Islands, Shock, Llanowar Elves, Mountain and
/// Forest. Returns (all seven, Shock, Llanowar Elves).
fn mixed_hand(scenario: &mut GameScenario) -> (Vec<ObjectId>, ObjectId, ObjectId) {
    let mut hand = Vec::new();
    for name in ["Island", "Island", "Island"] {
        hand.push(add(scenario, P1, name, Zone::Hand));
    }
    let shock = add(scenario, P1, "Shock", Zone::Hand);
    let elves = add(scenario, P1, "Llanowar Elves", Zone::Hand);
    hand.push(shock);
    hand.push(elves);
    hand.push(add(scenario, P1, "Mountain", Zone::Hand));
    hand.push(add(scenario, P1, "Forest", Zone::Hand));
    (hand, shock, elves)
}

fn new_scenario() -> GameScenario {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    // Libraries to look at and draw from.
    for player in [P0, P1] {
        for _ in 0..6 {
            add(&mut scenario, player, "Island", Zone::Library);
        }
    }
    scenario
}

fn build(scenario: GameScenario) -> GameRunner {
    let mut runner = scenario.build();
    engine::game::layers::evaluate_layers(runner.state_mut());
    runner
}

fn give_mana(runner: &mut GameRunner, player: PlayerId, kind: ManaType, n: usize) {
    for _ in 0..n {
        runner
            .state_mut()
            .add_mana_to_pool(player, ManaUnit::new(kind, ObjectId(9_999), false, vec![]));
    }
}

/// Pass priority and aim B-targeting triggers at B until a hand choice is
/// offered or the stack is empty.
fn drive(runner: &mut GameRunner) -> WaitingFor {
    for _ in 0..40 {
        let waiting = runner.state().waiting_for.clone();
        let action = match &waiting {
            WaitingFor::RevealChoice { .. } => return waiting,
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return waiting,
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::TriggerTargetSelection { .. } | WaitingFor::TargetSelection { .. } => {
                GameAction::ChooseTarget {
                    target: Some(TargetRef::Player(P1)),
                }
            }
            other => panic!("unexpected prompt {other:?}"),
        };
        runner
            .act(action)
            .unwrap_or_else(|error| panic!("at {waiting:?}: {error:?}"));
    }
    panic!("never settled: {:?}", runner.state().waiting_for);
}

/// The ids among `ids` whose identity `view` carries.
fn seen(view: &GameState, ids: &[ObjectId]) -> Vec<ObjectId> {
    ids.iter()
        .copied()
        .filter(|id| {
            view.objects
                .get(id)
                .is_some_and(|object| object.display_visible_to_viewer)
        })
        .collect()
}

/// Pass priority until the next turn's precombat main phase, so its active
/// player has drawn for the turn.
fn pass_to_next_main(runner: &mut GameRunner) {
    let start = runner.state().turn_number;
    for _ in 0..80 {
        let state = runner.state();
        if state.turn_number > start
            && state.phase == Phase::PreCombatMain
            && matches!(state.waiting_for, WaitingFor::Priority { .. })
        {
            return;
        }
        match &state.waiting_for {
            WaitingFor::Priority { .. } => {
                runner.pass_holding_team().expect("pass priority");
            }
            other => panic!("unexpected prompt {other:?}"),
        }
    }
    panic!("never reached the next main phase");
}

fn hand_choice(waiting: &WaitingFor) -> Option<&RevealHandChoice> {
    match waiting {
        WaitingFor::RevealChoice { hand_choice, .. } => hand_choice.as_deref(),
        _ => None,
    }
}

/// CR 701.20a: Duress reveals the whole hand. The chooser is offered only the
/// noncreature, nonland card, but the prompt names B's hand, Duress and the
/// discard, and every one of the seven cards is visible to A (and, being a
/// public reveal, to B and to spectators).
#[test]
fn duress_shows_the_whole_hand_and_names_the_discard() {
    let mut scenario = new_scenario();
    let (hand, shock, _) = mixed_hand(&mut scenario);
    let duress = add(&mut scenario, P0, "Duress", Zone::Hand);
    let mut runner = build(scenario);
    give_mana(&mut runner, P0, ManaType::Black, 1);

    runner.cast(duress).target_player(P1).commit();
    let waiting = drive(&mut runner);
    let WaitingFor::RevealChoice { player, cards, .. } = &waiting else {
        panic!("expected the hand choice, got {waiting:?}");
    };
    assert_eq!(*player, P0);
    assert_eq!(cards, &vec![shock], "only Shock is noncreature and nonland");
    assert_eq!(
        hand_choice(&waiting),
        Some(&RevealHandChoice {
            hand_owner: P1,
            source_id: duress,
            exposure: HandExposure::Revealed,
            chosen_card_fate: Some(ChosenCardFate::Discard),
        })
    );

    let chooser = filter_state_for_viewer(runner.state(), P0);
    assert_eq!(seen(&chooser, &hand), hand, "A sees all seven cards");
    let target = filter_state_for_viewer(runner.state(), P1);
    assert!(
        hand_choice(&target.waiting_for).is_some(),
        "the context is public: B is told whose hand and what happens"
    );
    let spectator = filter_state_for_unseated_viewer(runner.state());
    assert_eq!(seen(&spectator, &hand), hand, "a public reveal is public");

    runner
        .act(GameAction::SelectCards { cards: vec![shock] })
        .expect("A takes Shock");
    drive(&mut runner);
    assert_eq!(runner.state().objects[&shock].zone, Zone::Graveyard);
    let after = filter_state_for_viewer(runner.state(), P0);
    let rest: Vec<_> = hand.iter().copied().filter(|id| *id != shock).collect();
    assert_eq!(
        seen(&after, &rest),
        rest,
        "the six cards left in B's hand stay known after Duress resolves"
    );
}

/// With nothing eligible there is no choice and no prompt, but the hand was
/// still revealed, so A keeps seeing all seven cards.
#[test]
fn duress_that_misses_still_shows_the_hand() {
    let mut scenario = new_scenario();
    let hand: Vec<_> = (0..7)
        .map(|_| add(&mut scenario, P1, "Island", Zone::Hand))
        .collect();
    let duress = add(&mut scenario, P0, "Duress", Zone::Hand);
    let mut runner = build(scenario);
    give_mana(&mut runner, P0, ManaType::Black, 1);

    runner.cast(duress).target_player(P1).commit();
    let waiting = drive(&mut runner);
    assert!(
        matches!(waiting, WaitingFor::Priority { .. }),
        "no choice to make: {waiting:?}"
    );
    let chooser = filter_state_for_viewer(runner.state(), P0);
    assert_eq!(seen(&chooser, &hand), hand);
}

/// CR 701.20e: Deep-Cavern Bat looks at the hand. A sees every card, the
/// prompt says it was only looked at and that the chosen card is exiled, and
/// a spectator learns nothing about B's hand.
#[test]
fn deep_cavern_bat_is_a_private_look_that_names_the_exile() {
    let mut scenario = new_scenario();
    let (hand, shock, elves) = mixed_hand(&mut scenario);
    let bat = add(&mut scenario, P0, "Deep-Cavern Bat", Zone::Hand);
    let mut runner = build(scenario);
    give_mana(&mut runner, P0, ManaType::Black, 2);

    runner.cast(bat).commit();
    let waiting = drive(&mut runner);
    let WaitingFor::RevealChoice {
        player,
        cards,
        optional,
        ..
    } = &waiting
    else {
        panic!("expected the hand choice, got {waiting:?}");
    };
    assert_eq!(*player, P0);
    assert!(*optional, "\"you may exile\"");
    let mut eligible = cards.clone();
    eligible.sort();
    let mut expected = vec![shock, elves];
    expected.sort();
    assert_eq!(eligible, expected, "the nonland cards");
    assert_eq!(
        hand_choice(&waiting),
        Some(&RevealHandChoice {
            hand_owner: P1,
            source_id: bat,
            exposure: HandExposure::LookedAt,
            chosen_card_fate: Some(ChosenCardFate::MoveTo { zone: Zone::Exile }),
        })
    );

    let chooser = filter_state_for_viewer(runner.state(), P0);
    assert_eq!(seen(&chooser, &hand), hand, "A looked at all seven");
    let spectator = filter_state_for_unseated_viewer(runner.state());
    assert!(
        seen(&spectator, &hand).is_empty(),
        "a private look tells a spectator nothing"
    );
    match &spectator.waiting_for {
        WaitingFor::RevealChoice { cards, .. } => {
            assert!(cards.is_empty(), "the eligible cards stay private")
        }
        other => panic!("spectator sees {other:?}"),
    }

    // Decline: nothing is exiled, and A still knows the hand.
    runner
        .act(GameAction::SelectCards { cards: vec![] })
        .expect("A declines");
    drive(&mut runner);
    assert!(hand
        .iter()
        .all(|id| runner.state().objects[id].zone == Zone::Hand));
    let after = filter_state_for_viewer(runner.state(), P0);
    assert_eq!(seen(&after, &hand), hand, "what A looked at stays known");
    let spectator = filter_state_for_unseated_viewer(runner.state());
    assert!(seen(&spectator, &hand).is_empty());
}

/// CR 701.20e: Mishra's Bauble targeting B lets A, and only A, look at B's top
/// card. Being targeted doesn't let B look, and a spectator sees nothing.
#[test]
fn mishras_bauble_shows_the_top_to_the_activator_only() {
    let mut scenario = new_scenario();
    let bauble = add(&mut scenario, P0, "Mishra's Bauble", Zone::Battlefield);
    let mut runner = build(scenario);
    let top = *runner.state().players[1]
        .library
        .front()
        .expect("B has a library");

    runner.activate(bauble, 0).target_player(P1).resolve();
    drive(&mut runner);
    let activator = filter_state_for_viewer(runner.state(), P0);
    assert_eq!(seen(&activator, &[top]), vec![top], "A saw B's top card");
    assert!(
        !activator.objects[&top].display_known_to_every_seat,
        "a private look is not marked as known to both players"
    );
    let target = filter_state_for_viewer(runner.state(), P1);
    assert!(
        seen(&target, &[top]).is_empty(),
        "being targeted doesn't let B look"
    );
    let spectator = filter_state_for_unseated_viewer(runner.state());
    assert!(seen(&spectator, &[top]).is_empty());

    // CR 121.1: B draws that card. A knew it, so A still knows it in B's hand.
    pass_to_next_main(&mut runner);
    assert_eq!(runner.state().active_player, P1);
    assert_eq!(runner.state().objects[&top].zone, Zone::Hand, "B drew it");
    let activator = filter_state_for_viewer(runner.state(), P0);
    assert_eq!(
        seen(&activator, &[top]),
        vec![top],
        "A still knows the card B drew"
    );
    let spectator = filter_state_for_unseated_viewer(runner.state());
    assert!(seen(&spectator, &[top]).is_empty());
}

/// A look stops counting once the library is shuffled: the card B draws after
/// the shuffle is not known to A, even if it is the card A saw.
#[test]
fn a_shuffle_before_the_draw_ends_the_look() {
    let mut scenario = new_scenario();
    let bauble = add(&mut scenario, P0, "Mishra's Bauble", Zone::Battlefield);
    let mut runner = build(scenario);
    let top = *runner.state().players[1]
        .library
        .front()
        .expect("B has a library");

    runner.activate(bauble, 0).target_player(P1).resolve();
    drive(&mut runner);
    engine::game::library::resolve_and_apply_library_shuffle(
        runner.state_mut(),
        P1,
        &mut Vec::new(),
    )
    .expect("shuffle");
    pass_to_next_main(&mut runner);
    let drawn = *runner.state().players[1]
        .hand
        .last()
        .expect("B drew a card");
    let activator = filter_state_for_viewer(runner.state(), P0);
    assert!(seen(&activator, &[top, drawn]).is_empty());
}

/// Courser of Kruphix ("Play with the top card of your library revealed"):
/// B's top card is visible to everyone.
#[test]
fn courser_of_kruphix_top_is_public() {
    let mut scenario = new_scenario();
    add(&mut scenario, P1, "Courser of Kruphix", Zone::Battlefield);
    let mut runner = build(scenario);
    // The export path refreshes continuous reveals before every projection.
    engine::game::derived::sync_continuous_reveals(runner.state_mut());
    let top = *runner.state().players[1]
        .library
        .front()
        .expect("B has a library");

    for view in [
        filter_state_for_viewer(runner.state(), P0),
        filter_state_for_viewer(runner.state(), P1),
        filter_state_for_unseated_viewer(runner.state()),
    ] {
        assert_eq!(seen(&view, &[top]), vec![top]);
    }

    // CR 121.1: everyone saw which card B drew, so A still knows it in B's hand.
    pass_to_next_main(&mut runner);
    assert_eq!(runner.state().objects[&top].zone, Zone::Hand, "B drew it");
    let opponent = filter_state_for_viewer(runner.state(), P0);
    assert_eq!(seen(&opponent, &[top]), vec![top]);
}

/// Pass priority (aiming any trigger at `target`) until `stop` matches the
/// prompt, and return it.
fn pass_until(
    runner: &mut GameRunner,
    target: Option<TargetRef>,
    stop: impl Fn(&WaitingFor) -> bool,
) -> WaitingFor {
    for _ in 0..40 {
        let waiting = runner.state().waiting_for.clone();
        if stop(&waiting) {
            return waiting;
        }
        let action = match &waiting {
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::TriggerTargetSelection { .. } | WaitingFor::TargetSelection { .. } => {
                GameAction::ChooseTarget {
                    target: target.clone(),
                }
            }
            other => panic!("unexpected prompt {other:?}"),
        };
        runner
            .act(action)
            .unwrap_or_else(|error| panic!("at {waiting:?}: {error:?}"));
    }
    panic!("never reached the prompt: {:?}", runner.state().waiting_for);
}

/// A library of six different basics for `player`, so positions are easy to
/// tell apart.
fn varied_library(scenario: &mut GameScenario, player: PlayerId) {
    for name in ["Forest", "Mountain", "Plains", "Swamp", "Island", "Wastes"] {
        add(scenario, player, name, Zone::Library);
    }
}

/// CR 701.22a: scry puts the bottom pile "in any order", so the scrying player
/// names it (Preordain, both cards to the bottom, the first one lowest). The
/// scrying player keeps knowing both cards down there; the opponent learns
/// nothing.
#[test]
fn scry_bottom_order_is_the_players_and_they_keep_knowing_the_cards() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    varied_library(&mut scenario, P0);
    for _ in 0..6 {
        add(&mut scenario, P1, "Island", Zone::Library);
    }
    let preordain = add(&mut scenario, P0, "Preordain", Zone::Hand);
    let mut runner = build(scenario);
    give_mana(&mut runner, P0, ManaType::Blue, 1);

    runner.cast(preordain).commit();
    let WaitingFor::ScryChoice { cards, .. } = pass_until(&mut runner, None, |w| {
        matches!(w, WaitingFor::ScryChoice { .. })
    }) else {
        unreachable!()
    };
    let (first, second) = (cards[0], cards[1]);

    // Every looked-at card must be placed.
    let partial = runner.act(GameAction::ArrangeLibraryTop {
        arrangements: vec![LibraryTopArrangement {
            holder: P0,
            top: vec![],
            bottom: vec![first],
        }],
    });
    assert!(
        partial.is_err(),
        "an arrangement that drops a card is refused"
    );

    runner
        .act(GameAction::ArrangeLibraryTop {
            arrangements: vec![LibraryTopArrangement {
                holder: P0,
                top: vec![],
                bottom: vec![second, first],
            }],
        })
        .expect("scry arrangement");
    let library: Vec<_> = runner.state().players[0].library.iter().copied().collect();
    assert_eq!(&library[library.len() - 2..], &[second, first]);

    let scryer = filter_state_for_viewer(runner.state(), P0);
    assert_eq!(seen(&scryer, &[first, second]), vec![first, second]);
    let opponent = filter_state_for_viewer(runner.state(), P1);
    assert!(seen(&opponent, &[first, second]).is_empty());
}

/// Stock Up: "put two of them into your hand and the rest on the bottom of
/// your library in any order" — the player orders the three on the bottom.
#[test]
fn stock_up_lets_the_player_order_the_rest_on_the_bottom() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    varied_library(&mut scenario, P0);
    add(&mut scenario, P0, "Island", Zone::Library);
    for _ in 0..6 {
        add(&mut scenario, P1, "Island", Zone::Library);
    }
    let stock_up = add(&mut scenario, P0, "Stock Up", Zone::Hand);
    let mut runner = build(scenario);
    give_mana(&mut runner, P0, ManaType::Blue, 3);

    runner.cast(stock_up).commit();
    let WaitingFor::DigChoice { cards, .. } = pass_until(&mut runner, None, |w| {
        matches!(w, WaitingFor::DigChoice { .. })
    }) else {
        unreachable!()
    };
    assert_eq!(cards.len(), 5);
    runner
        .act(GameAction::SelectCards {
            cards: vec![cards[0], cards[1]],
        })
        .expect("keep two");

    let WaitingFor::DigRestSplitChoice {
        player,
        cards: rest,
        top_count,
        bottom_count,
        ..
    } = runner.state().waiting_for.clone()
    else {
        panic!(
            "expected the bottom order prompt, got {:?}",
            runner.state().waiting_for
        );
    };
    assert_eq!(player, P0);
    assert_eq!((top_count, bottom_count), (0, 3));
    let mut expected_rest = cards[2..].to_vec();
    expected_rest.sort();
    let mut offered = rest.clone();
    offered.sort();
    assert_eq!(offered, expected_rest);

    let chosen = vec![rest[2], rest[0], rest[1]];
    runner
        .act(GameAction::SelectCards {
            cards: chosen.clone(),
        })
        .expect("bottom order");
    let library: Vec<_> = runner.state().players[0].library.iter().copied().collect();
    assert_eq!(&library[library.len() - 3..], chosen.as_slice());
    for kept in &cards[..2] {
        assert_eq!(runner.state().objects[kept].zone, Zone::Hand);
    }
}

/// Subtlety: B's creature spell goes on top of B's library. Both players
/// watched it go there, so both know it on top (and the log says where it
/// went), and A still knows it once B draws it.
#[test]
fn subtlety_puts_the_spell_on_top_where_both_players_know_it() {
    let mut scenario = new_scenario();
    let sailor = add(&mut scenario, P1, "Spectral Sailor", Zone::Hand);
    let subtlety = add(&mut scenario, P0, "Subtlety", Zone::Hand);
    let mut runner = build(scenario);
    give_mana(&mut runner, P1, ManaType::Blue, 1);
    give_mana(&mut runner, P0, ManaType::Blue, 4);

    // A passes in their main phase; B flashes in Spectral Sailor; A answers
    // with Subtlety and aims its trigger at the Sailor.
    runner.act(GameAction::PassPriority).expect("A passes");
    runner.cast(sailor).commit();
    runner.act(GameAction::PassPriority).expect("B passes");
    runner.cast(subtlety).commit();
    let waiting = pass_until(&mut runner, Some(TargetRef::Object(sailor)), |w| {
        matches!(w, WaitingFor::TopOrBottomChoice { .. })
    });
    assert!(matches!(
        waiting,
        WaitingFor::TopOrBottomChoice { player, .. } if player == P1
    ));

    let before = runner.state().clone();
    let result = runner
        .act(GameAction::ChooseTopOrBottom { top: true })
        .expect("B puts it on top");
    assert_eq!(runner.state().players[1].library.front(), Some(&sailor));
    for viewer in [P0, P1] {
        let view = filter_state_for_viewer(runner.state(), viewer);
        assert_eq!(
            seen(&view, &[sailor]),
            vec![sailor],
            "P{} knows it",
            viewer.0
        );
        assert!(
            view.objects[&sailor].display_known_to_every_seat,
            "P{} is told both players know it",
            viewer.0
        );
    }
    let entries = engine::game::log::resolve_log_entries(&result.events, &before, runner.state());
    let placement = entries
        .iter()
        .find(|entry| {
            entry.segments.iter().any(|segment| {
                matches!(segment, LogSegment::Text(text) if text.contains("goes on top of its owner's library"))
            })
        })
        .expect("a log line names where the spell went");
    assert_eq!(placement.presentation.importance, LogImportance::Context);

    // CR 121.1: B draws the Sailor; A watched it go on top, so A knows it.
    pass_to_next_main(&mut runner);
    assert_eq!(
        runner.state().objects[&sailor].zone,
        Zone::Hand,
        "B drew it"
    );
    let opponent = filter_state_for_viewer(runner.state(), P0);
    assert_eq!(seen(&opponent, &[sailor]), vec![sailor]);
}

/// CR 400.2: a player who concedes keeps their hand hidden from the winner.
/// The game is over, but the hand was never revealed, so the winner's view (the
/// board behind the result and the sideboarding screen) must not show it.
#[test]
fn conceded_players_hand_stays_hidden_from_the_winner() {
    let mut scenario = new_scenario();
    let (hand, _, _) = mixed_hand(&mut scenario);
    let mut runner = build(scenario);
    runner
        .act(GameAction::Concede { player_id: P1 })
        .expect("P1 concedes");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::GameOver { .. }
    ));

    let winner_view = filter_state_for_viewer(runner.state(), P0);
    assert!(
        seen(&winner_view, &hand).is_empty(),
        "the winner saw the conceder's hand"
    );
    let spectator_view = filter_state_for_unseated_viewer(runner.state());
    assert!(
        seen(&spectator_view, &hand).is_empty(),
        "a spectator saw the conceder's hand"
    );
    let own_view = filter_state_for_viewer(runner.state(), P1);
    assert_eq!(
        seen(&own_view, &hand),
        hand,
        "the conceder still sees their own hand"
    );
}
