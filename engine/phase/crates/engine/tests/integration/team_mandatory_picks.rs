//! "Put a <type> card from among them/the milled cards ..." without "you may"
//! is an instruction, not an option: when a card of that type is there, the
//! player must take one (CR 608.2c + CR 609.3). Phase used to accept an empty
//! choice for Hit It!, Fetch Quest, Free the Fae and Speak Secrets. These
//! tests pin the required pick, the automatic pick when exactly one card
//! qualifies, no prompt when none does, and that "you may put" (Temporal
//! Anomaly, Dredger's Insight) still lets the player take none.

use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

struct Board {
    runner: GameRunner,
    spell: ObjectId,
    /// Library cards, first = bottom, last = top.
    library: Vec<ObjectId>,
}

fn board(spell: &str, library: &[&str]) -> Board {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, spell, Zone::Hand, db);
    let library = library
        .iter()
        .map(|name| scenario.add_real_card(P0, name, Zone::Library, db))
        .collect();
    let mut runner = scenario.build();
    let pool = &mut runner.state_mut().players[0].mana_pool;
    for mana in [
        ManaType::Red,
        ManaType::Green,
        ManaType::Green,
        ManaType::Blue,
        ManaType::Blue,
        ManaType::Colorless,
        ManaType::Colorless,
        ManaType::Colorless,
        ManaType::Colorless,
        ManaType::Colorless,
    ] {
        pool.add(ManaUnit::new(mana, ObjectId(0), false, vec![]));
    }
    Board {
        runner,
        spell,
        library,
    }
}

/// Cast `spell` (its Adventure half when it has one) and resolve it, stopping
/// at the first selection prompt or at an empty stack.
fn cast_and_resolve(runner: &mut GameRunner, spell: ObjectId) -> WaitingFor {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("the cast is accepted");
    for _ in 0..30 {
        match runner.state().waiting_for.clone() {
            WaitingFor::CastOffer { .. } => {
                runner
                    .act(GameAction::ChooseAdventureFace { creature: false })
                    .expect("the Adventure half is chosen");
            }
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
            other => return other,
        }
    }
    panic!("the spell never resolved");
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    runner.state().objects[&id].zone
}

/// The prompt's selectable cards and the fewest the player must take.
fn prompt(waiting: &WaitingFor) -> (Vec<ObjectId>, usize) {
    match waiting {
        WaitingFor::EffectZoneChoice {
            cards,
            min_count,
            up_to,
            ..
        } => (
            cards.clone(),
            if *up_to {
                *min_count
            } else {
                (*min_count).max(1)
            },
        ),
        WaitingFor::DigChoice {
            selectable_cards,
            keep_count,
            up_to,
            ..
        } => (
            selectable_cards.clone(),
            if *up_to { 0 } else { *keep_count },
        ),
        other => panic!("expected a selection prompt, got {other:?}"),
    }
}

/// With two or more qualifying cards the player chooses, and choosing none is
/// refused with the prompt and the cards left as they were.
fn empty_choice_is_refused(runner: &mut GameRunner) {
    let before = runner.state().waiting_for.clone();
    let (selectable, min) = prompt(&before);
    assert!(selectable.len() >= 2, "{before:?}");
    assert_eq!(min, 1, "one card must be taken: {before:?}");
    assert!(
        runner
            .act(GameAction::SelectCards { cards: vec![] })
            .is_err(),
        "an empty choice is refused"
    );
    assert_eq!(runner.state().waiting_for, before, "the prompt stays");
}

/// Speak Secrets: "Mill four cards, then put an instant or sorcery card from
/// among them into your hand." Two hits: the player must take one.
#[test]
fn speak_secrets_requires_a_pick_when_two_qualify() {
    let Board {
        mut runner,
        spell,
        library,
    } = board(
        "Most Decrepit Old Bird",
        &["Island", "Opt", "Shock", "Grizzly Bears"],
    );
    let waiting = cast_and_resolve(&mut runner, spell);
    let (selectable, _) = prompt(&waiting);
    assert_eq!(selectable.len(), 2);
    empty_choice_is_refused(&mut runner);
    runner
        .act(GameAction::SelectCards {
            cards: vec![library[1]],
        })
        .expect("Opt is taken");
    assert_eq!(zone(&runner, library[1]), Zone::Hand);
    for other in [library[0], library[2], library[3]] {
        assert_eq!(zone(&runner, other), Zone::Graveyard);
    }
}

/// One instant among the four: it goes to hand with no prompt.
#[test]
fn speak_secrets_takes_the_only_hit() {
    let Board {
        mut runner,
        spell,
        library,
    } = board(
        "Most Decrepit Old Bird",
        &["Island", "Opt", "Grizzly Bears", "Forest"],
    );
    let waiting = cast_and_resolve(&mut runner, spell);
    assert!(
        matches!(waiting, WaitingFor::Priority { .. }),
        "{waiting:?}"
    );
    assert_eq!(zone(&runner, library[1]), Zone::Hand);
}

/// No instant or sorcery: everything stays milled and nothing is asked. A
/// Faerie creature is not an instant or sorcery, so it doesn't qualify for
/// Speak Secrets.
#[test]
fn speak_secrets_with_no_hit_asks_nothing() {
    let Board {
        mut runner,
        spell,
        library,
    } = board(
        "Most Decrepit Old Bird",
        &["Island", "Faerie Mastermind", "Grizzly Bears", "Forest"],
    );
    let waiting = cast_and_resolve(&mut runner, spell);
    assert!(
        matches!(waiting, WaitingFor::Priority { .. }),
        "{waiting:?}"
    );
    for card in &library {
        assert_eq!(zone(&runner, *card), Zone::Graveyard);
    }
}

/// Free the Fae: "an instant, sorcery, or Faerie card". The Faerie creature
/// is the only hit, so it goes to hand.
#[test]
fn free_the_fae_takes_a_faerie_creature() {
    let Board {
        mut runner,
        spell,
        library,
    } = board(
        "Picklock Prankster",
        &["Island", "Faerie Mastermind", "Grizzly Bears", "Forest"],
    );
    let waiting = cast_and_resolve(&mut runner, spell);
    assert!(
        matches!(waiting, WaitingFor::Priority { .. }),
        "{waiting:?}"
    );
    assert_eq!(zone(&runner, library[1]), Zone::Hand);
}

/// Free the Fae with an instant and a Faerie: the player must take one.
#[test]
fn free_the_fae_requires_a_pick_when_two_qualify() {
    let Board {
        mut runner, spell, ..
    } = board(
        "Picklock Prankster",
        &["Island", "Faerie Mastermind", "Opt", "Forest"],
    );
    cast_and_resolve(&mut runner, spell);
    empty_choice_is_refused(&mut runner);
}

/// Fetch Quest: "Mill seven cards. Then put a creature, enchantment, or land
/// card from among the milled cards onto the battlefield."
#[test]
fn fetch_quest_requires_a_pick_when_several_qualify() {
    let Board {
        mut runner,
        spell,
        library,
    } = board(
        "Bramble Familiar",
        &[
            "Opt",
            "Grizzly Bears",
            "Forest",
            "Shock",
            "Opt",
            "Shock",
            "Opt",
        ],
    );
    cast_and_resolve(&mut runner, spell);
    empty_choice_is_refused(&mut runner);
    runner
        .act(GameAction::SelectCards {
            cards: vec![library[1]],
        })
        .expect("the Bears are put onto the battlefield");
    assert_eq!(zone(&runner, library[1]), Zone::Battlefield);
    assert_eq!(zone(&runner, library[2]), Zone::Graveyard);
}

/// Hit It!: "reveal the top five cards of your library. Put a land card from
/// among them onto the battlefield tapped and the rest into your graveyard."
/// Two lands: one must be taken, and it enters tapped.
#[test]
fn hit_it_requires_a_land_when_two_are_revealed() {
    let Board {
        mut runner,
        spell,
        library,
    } = board("Hit It!", &["Opt", "Forest", "Island", "Shock", "Opt"]);
    cast_and_resolve(&mut runner, spell);
    empty_choice_is_refused(&mut runner);
    runner
        .act(GameAction::SelectCards {
            cards: vec![library[1]],
        })
        .expect("the Forest is taken");
    let forest = &runner.state().objects[&library[1]];
    assert_eq!(forest.zone, Zone::Battlefield);
    assert!(forest.tapped);
    for other in [library[0], library[2], library[3], library[4]] {
        assert_eq!(zone(&runner, other), Zone::Graveyard);
    }
}

/// Hit It! with no land: all five go to the graveyard, nothing is asked.
#[test]
fn hit_it_with_no_land_mills_all_five() {
    let Board {
        mut runner,
        spell,
        library,
    } = board("Hit It!", &["Opt", "Shock", "Opt", "Shock", "Opt"]);
    let waiting = cast_and_resolve(&mut runner, spell);
    assert!(
        matches!(waiting, WaitingFor::Priority { .. }),
        "{waiting:?}"
    );
    for card in &library {
        assert_eq!(zone(&runner, *card), Zone::Graveyard);
    }
}

/// Dredger's Insight: "You may put an artifact, creature, or land card from
/// among the milled cards into your hand." The "may" still lets the player
/// take none.
#[test]
fn dredgers_insight_may_take_none() {
    let Board {
        mut runner,
        spell,
        library,
    } = board(
        "Dredger's Insight",
        &["Forest", "Grizzly Bears", "Opt", "Island"],
    );
    let waiting = cast_and_resolve(&mut runner, spell);
    let waiting = if let WaitingFor::OptionalEffectChoice { .. } = waiting {
        runner
            .act(GameAction::DecideOptionalEffect { accept: true })
            .expect("accept");
        runner.state().waiting_for.clone()
    } else {
        waiting
    };
    let (_, min) = prompt(&waiting);
    assert_eq!(min, 0, "{waiting:?}");
    runner
        .act(GameAction::SelectCards { cards: vec![] })
        .expect("taking none is allowed");
    for card in &library {
        assert_eq!(zone(&runner, *card), Zone::Graveyard);
    }
}
