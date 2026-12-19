//! A permanent that enters as a copy of an "enters prepared" creature
//! (review finding RU-02): Superior Spider-Man copying a card in a graveyard,
//! and a token created as a copy.
//!
//! CR 722.2b: the prepare spell's characteristics are copiable values.
//! CR 722.3a: a permanent that enters prepared gets the prepared designation.
//! CR 722.3c: a copy of its prepare spell is created in exile, and its
//! controller may cast it. CR 707.5: an object entering "as a copy" applies
//! the copied "enters with" and "as this enters" replacement abilities.
//!
//! Every card is the real parsed card from the card export. A is P0, B is P1.

use engine::ai_support::legal_actions_full;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::events::GameEvent;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const CULTIVATOR: &str = "Carnivorous Cultivator";
const SSM: &str = "Superior Spider-Man";
const EMERITUS: &str = "Emeritus of Ideation";
const HYDRA: &str = "Mossborn Hydra";
const THREE_STEPS: &str = "Three Steps Ahead";
const HUMILITY: &str = "All creatures lose all abilities and have base power and toughness 1/1.";

fn db() -> &'static engine::database::card_db::CardDatabase {
    shared_card_db().expect("card data")
}

fn new_scenario() -> GameScenario {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario
}

fn add(scenario: &mut GameScenario, player: PlayerId, name: &str, zone: Zone) -> ObjectId {
    scenario.add_real_card(player, name, zone, db())
}

fn add_n(scenario: &mut GameScenario, player: PlayerId, name: &str, zone: Zone, n: usize) {
    for _ in 0..n {
        add(scenario, player, name, zone);
    }
}

fn build(scenario: GameScenario) -> GameRunner {
    let mut runner = scenario.build();
    engine::game::layers::evaluate_layers(runner.state_mut());
    runner
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    runner.state().objects[&id].zone
}

fn is_prepared(runner: &GameRunner, id: ObjectId) -> bool {
    runner.state().objects[&id].prepared.is_some()
}

/// The prepare-spell copies in exile that belong to `source` (CR 722.3c).
fn prepared_copies(runner: &GameRunner, source: ObjectId) -> Vec<ObjectId> {
    runner
        .state()
        .objects
        .values()
        .filter(|o| o.prepared_copy_source == Some(source) && o.zone == Zone::Exile)
        .map(|o| o.id)
        .collect()
}

fn battlefield_named(runner: &GameRunner, player: PlayerId, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let o = &runner.state().objects[id];
            o.name == name && o.controller == player
        })
        .collect()
}

/// Whether the engine offers `CastPreparedCopy` for the permanent `source`.
fn prepared_cast_offered(runner: &GameRunner, source: ObjectId) -> bool {
    let (actions, _, _) = legal_actions_full(runner.state());
    actions
        .iter()
        .any(|a| matches!(a, GameAction::CastPreparedCopy { source: s } if *s == source))
}

/// What a test answers while a spell is cast and the stack resolves.
#[derive(Default)]
struct Answers {
    /// Spree / modal choice.
    modes: Option<Vec<usize>>,
    /// Targets for the spell and for triggers, consumed in order.
    targets: Vec<TargetRef>,
    /// Superior Spider-Man's Mind Swap: the graveyard card to copy.
    copy: Option<ObjectId>,
    /// CR 616.1: which of several replacement effects to apply first.
    first_replacement: Option<usize>,
}

/// Cast `spell` with automatic payment and resolve the stack, answering the
/// prompts from `answers`. Returns the prompt it stopped at (`Priority` with an
/// empty stack when everything resolved), or Err with the engine's refusal.
fn cast_and_resolve(
    runner: &mut GameRunner,
    spell: ObjectId,
    answers: Answers,
) -> Result<WaitingFor, String> {
    cast_and_resolve_with_events(runner, spell, answers, &mut Vec::new())
}

/// How many times `id` became prepared in `events` (CR 722.3a).
fn times_prepared(events: &[GameEvent], id: ObjectId) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, GameEvent::BecamePrepared { object_id } if *object_id == id))
        .count()
}

/// `cast_and_resolve`, collecting every event the engine reported on the way.
fn cast_and_resolve_with_events(
    runner: &mut GameRunner,
    spell: ObjectId,
    mut answers: Answers,
    events: &mut Vec<GameEvent>,
) -> Result<WaitingFor, String> {
    let card_id = runner.state().objects[&spell].card_id;
    let cast = runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .map_err(|e| format!("cast refused: {e:?}"))?;
    events.extend(cast.events);
    for _ in 0..80 {
        let waiting = runner.state().waiting_for.clone();
        let result = match &waiting {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return Ok(waiting),
            WaitingFor::Priority { .. } => runner.act(GameAction::PassPriority),
            WaitingFor::ModeChoice { .. } => runner.act(GameAction::SelectModes {
                indices: answers.modes.clone().expect("modes asked"),
            }),
            WaitingFor::TargetSelection { .. } | WaitingFor::TriggerTargetSelection { .. } => {
                if answers.targets.is_empty() {
                    return Ok(waiting);
                }
                runner.act(GameAction::ChooseTarget {
                    target: Some(answers.targets.remove(0)),
                })
            }
            // Mind Swap: "you may have ... enter as a copy" (candidate 0 is
            // the copy, the other is "Decline"), then the card to copy.
            WaitingFor::ReplacementChoice { candidates, .. } if answers.copy.is_some() => {
                let index = candidates
                    .iter()
                    .position(|c| c.description != "Decline")
                    .expect("copy candidate offered");
                runner.act(GameAction::ChooseReplacement { index })
            }
            WaitingFor::ReplacementChoice { .. } if answers.first_replacement.is_some() => runner
                .act(GameAction::ChooseReplacement {
                    index: answers.first_replacement.expect("checked"),
                }),
            WaitingFor::CopyTargetChoice { .. } => runner.act(GameAction::ChooseTarget {
                target: Some(TargetRef::Object(answers.copy.expect("copy target asked"))),
            }),
            _ => return Ok(waiting),
        };
        let result = result.map_err(|e| format!("{e:?} at {waiting:?}"))?;
        events.extend(result.events);
    }
    Err("stack did not settle".into())
}

/// Control (passes today): Spider-Man entering as a copy of Mossborn Hydra
/// gets the copied "enters with a +1/+1 counter" replacement, so copied
/// enters-replacements do apply to him.
#[test]
fn ru02_control_spider_man_copying_mossborn_hydra_enters_with_its_counter() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 2);
    add_n(&mut s, P0, "Swamp", Zone::Battlefield, 2);
    let ssm = add(&mut s, P0, SSM, Zone::Hand);
    let hydra = add(&mut s, P0, HYDRA, Zone::Graveyard);
    let mut runner = build(s);

    let end = cast_and_resolve(
        &mut runner,
        ssm,
        Answers {
            copy: Some(hydra),
            ..Default::default()
        },
    )
    .expect("Spider-Man is cast");
    assert!(matches!(end, WaitingFor::Priority { .. }), "{end:?}");
    assert_eq!(zone(&runner, ssm), Zone::Battlefield);
    assert_eq!(
        zone(&runner, hydra),
        Zone::Exile,
        "Mind Swap exiles the card"
    );
    let counters = runner.state().objects[&ssm]
        .counters
        .get(&engine::types::counter::CounterType::Plus1Plus1)
        .copied()
        .unwrap_or(0);
    assert_eq!(counters, 1, "copied 'enters with a +1/+1 counter' applies");
}

/// RU-02 (fails on 749cb7f0): Spider-Man entering as a copy of Emeritus of
/// Ideation ("This creature enters prepared") enters prepared: a copy of
/// Ancestral Recall is in exile and its controller may cast it.
/// Today: not prepared, no copy in exile, no `CastPreparedCopy` offered.
#[test]
fn ru02_spider_man_entering_as_a_copy_of_emeritus_enters_prepared() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 5);
    add_n(&mut s, P0, "Swamp", Zone::Battlefield, 2);
    let ssm = add(&mut s, P0, SSM, Zone::Hand);
    let emeritus = add(&mut s, P0, EMERITUS, Zone::Graveyard);
    add_n(&mut s, P0, "Island", Zone::Library, 5);
    let mut runner = build(s);

    let mut events = Vec::new();
    let end = cast_and_resolve_with_events(
        &mut runner,
        ssm,
        Answers {
            copy: Some(emeritus),
            ..Default::default()
        },
        &mut events,
    )
    .expect("Spider-Man is cast");
    assert_eq!(times_prepared(&events, ssm), 1, "he becomes prepared once");
    assert!(matches!(end, WaitingFor::Priority { .. }), "{end:?}");
    assert_eq!(zone(&runner, ssm), Zone::Battlefield);
    assert_eq!(zone(&runner, emeritus), Zone::Exile);
    assert_eq!(runner.state().objects[&ssm].name, SSM);

    assert!(
        is_prepared(&runner, ssm),
        "CR 722.3a: the copied 'This creature enters prepared' applies as Spider-Man enters"
    );
    let copies = prepared_copies(&runner, ssm);
    assert_eq!(
        copies.len(),
        1,
        "CR 722.3c: one prepare-spell copy in exile"
    );
    assert_eq!(runner.state().objects[&copies[0]].name, "Ancestral Recall");
    // Three untapped lands remain (Ancestral Recall costs {U}).
    assert!(
        prepared_cast_offered(&runner, ssm),
        "the controller may cast the prepared copy"
    );

    // And the copy is a real spell: cast for {U}, it draws its controller
    // three cards and Spider-Man is no longer prepared (CR 722.3c).
    let hand_before = runner.state().players[0].hand.len();
    runner
        .act(GameAction::CastPreparedCopy { source: ssm })
        .expect("the prepared copy is cast");
    for _ in 0..20 {
        let waiting = runner.state().waiting_for.clone();
        let step = match &waiting {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } => runner.act(GameAction::PassPriority),
            WaitingFor::TargetSelection { .. } | WaitingFor::CopyRetarget { .. } => {
                runner.act(GameAction::ChooseTarget {
                    target: Some(TargetRef::Player(P0)),
                })
            }
            other => panic!("unexpected stop while casting Ancestral Recall: {other:?}"),
        };
        step.unwrap_or_else(|e| panic!("{e:?} at {waiting:?}"));
    }
    assert!(runner.state().stack.is_empty(), "the spell resolved");
    assert_eq!(
        runner.state().players[0].hand.len(),
        hand_before + 3,
        "Ancestral Recall drew three"
    );
    assert!(
        !is_prepared(&runner, ssm),
        "casting the copy unprepares him"
    );
    assert!(prepared_copies(&runner, ssm).is_empty());
}

/// RU-02 (fails on 749cb7f0): the same from the opponent's graveyard, the
/// line a Dimir Control player takes against the landfall decks: Spider-Man
/// copies Carnivorous Cultivator and enters prepared with Enroot.
#[test]
fn ru02_spider_man_copying_an_opposing_cultivator_enters_prepared() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 3);
    add_n(&mut s, P0, "Swamp", Zone::Battlefield, 3);
    let ssm = add(&mut s, P0, SSM, Zone::Hand);
    let cultivator = add(&mut s, P1, CULTIVATOR, Zone::Graveyard);
    let mut runner = build(s);

    let end = cast_and_resolve(
        &mut runner,
        ssm,
        Answers {
            copy: Some(cultivator),
            ..Default::default()
        },
    )
    .expect("Spider-Man is cast");
    assert!(matches!(end, WaitingFor::Priority { .. }), "{end:?}");
    assert_eq!(zone(&runner, ssm), Zone::Battlefield);
    assert!(is_prepared(&runner, ssm), "CR 722.3a");
    assert_eq!(prepared_copies(&runner, ssm).len(), 1, "CR 722.3c");
}

/// RU-02 (fails on 749cb7f0): a token created as a copy of a creature with
/// "This creature enters prepared" (Three Steps Ahead, spree mode 2) enters
/// prepared with its own prepare-spell copy. The original keeps its own.
/// Today: the token is not prepared and only the original's copy exists.
#[test]
fn ru02_three_steps_ahead_token_copy_of_cultivator_enters_prepared() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 4);
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 2);
    let cultivator_card = add(&mut s, P0, CULTIVATOR, Zone::Hand);
    let steps = add(&mut s, P0, THREE_STEPS, Zone::Hand);
    let mut runner = build(s);

    // Cast the Cultivator for real so the original enters prepared.
    let end = cast_and_resolve(&mut runner, cultivator_card, Answers::default())
        .expect("Cultivator is cast");
    assert!(matches!(end, WaitingFor::Priority { .. }), "{end:?}");
    let original = battlefield_named(&runner, P0, CULTIVATOR);
    assert_eq!(original.len(), 1);
    let original = original[0];
    assert!(
        is_prepared(&runner, original),
        "setup: original is prepared"
    );
    assert_eq!(prepared_copies(&runner, original).len(), 1);

    // Three Steps Ahead: {U} + {3} "create a token that's a copy of target
    // artifact or creature you control" (mode index 1).
    let mut events = Vec::new();
    let end = cast_and_resolve_with_events(
        &mut runner,
        steps,
        Answers {
            modes: Some(vec![1]),
            targets: vec![TargetRef::Object(original)],
            ..Default::default()
        },
        &mut events,
    )
    .expect("Three Steps Ahead is cast");
    assert!(matches!(end, WaitingFor::Priority { .. }), "{end:?}");

    let all = battlefield_named(&runner, P0, CULTIVATOR);
    assert_eq!(all.len(), 2, "the token copy exists");
    let token = *all
        .iter()
        .find(|id| runner.state().objects[id].is_token)
        .expect("one of them is the token");
    assert_eq!(
        times_prepared(&events, token),
        1,
        "the token becomes prepared once"
    );
    assert_eq!(
        times_prepared(&events, original),
        0,
        "the original is not prepared again"
    );
    assert!(
        is_prepared(&runner, token),
        "CR 722.3a: the token copy enters prepared"
    );
    assert_eq!(
        prepared_copies(&runner, token).len(),
        1,
        "CR 722.3c: the token has its own Enroot copy in exile"
    );
    assert_eq!(
        prepared_copies(&runner, original).len(),
        1,
        "the original keeps its own copy"
    );
}

/// CR 614.12: whether a permanent enters prepared is read from the permanent
/// as it would exist on the battlefield. Under Humility a token copy of the
/// Cultivator has no abilities there, so it is not prepared and gets no
/// prepare-spell copy, exactly as a Cultivator cast under Humility would not.
#[test]
fn ru02_token_copy_made_under_humility_is_not_prepared() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 4);
    let original = add(&mut s, P0, CULTIVATOR, Zone::Battlefield);
    s.add_enchantment_from_oracle(P1, "Humility", HUMILITY);
    let steps = add(&mut s, P0, THREE_STEPS, Zone::Hand);
    let mut runner = build(s);

    let mut events = Vec::new();
    let end = cast_and_resolve_with_events(
        &mut runner,
        steps,
        Answers {
            modes: Some(vec![1]),
            targets: vec![TargetRef::Object(original)],
            ..Default::default()
        },
        &mut events,
    )
    .expect("Three Steps Ahead is cast");
    assert!(matches!(end, WaitingFor::Priority { .. }), "{end:?}");

    let all = battlefield_named(&runner, P0, CULTIVATOR);
    assert_eq!(all.len(), 2, "the token copy exists");
    let token = *all
        .iter()
        .find(|id| runner.state().objects[id].is_token)
        .expect("one of them is the token");
    assert!(
        !is_prepared(&runner, token),
        "no ability, so no 'enters prepared'"
    );
    assert_eq!(times_prepared(&events, token), 0);
    assert!(prepared_copies(&runner, token).is_empty());
}

/// CR 614.6 + CR 722.3a: a token copy that is exiled instead of entering
/// (Hallowed Moonlight) never entered the battlefield, so nothing becomes
/// prepared and no prepare-spell copy is made for it, whichever of the two
/// replacement effects its controller applies first (CR 616.1).
#[test]
fn ru02_token_copy_exiled_instead_of_entering_is_not_prepared() {
    for first_replacement in [0, 1] {
        token_copy_exiled_instead_of_entering(first_replacement);
    }
}

fn token_copy_exiled_instead_of_entering(first_replacement: usize) {
    const HALLOWED: &str = "Until end of turn, if a creature would enter and it wasn't cast, exile it instead.\nDraw a card.";
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 4);
    add_n(&mut s, P0, "Island", Zone::Library, 3);
    let original = add(&mut s, P0, CULTIVATOR, Zone::Battlefield);
    let moonlight = s
        .add_spell_to_hand_from_oracle(P0, "Hallowed Moonlight", true, HALLOWED)
        .id();
    let steps = add(&mut s, P0, THREE_STEPS, Zone::Hand);
    let mut runner = build(s);

    let end =
        cast_and_resolve(&mut runner, moonlight, Answers::default()).expect("Moonlight is cast");
    assert!(matches!(end, WaitingFor::Priority { .. }), "{end:?}");

    let mut events = Vec::new();
    let end = cast_and_resolve_with_events(
        &mut runner,
        steps,
        Answers {
            modes: Some(vec![1]),
            targets: vec![TargetRef::Object(original)],
            first_replacement: Some(first_replacement),
            ..Default::default()
        },
        &mut events,
    )
    .expect("Three Steps Ahead is cast");
    assert!(matches!(end, WaitingFor::Priority { .. }), "{end:?}");

    assert_eq!(
        battlefield_named(&runner, P0, CULTIVATOR),
        vec![original],
        "the token did not enter"
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            GameEvent::ZoneChanged {
                to: Zone::Exile,
                ..
            }
        )),
        "setup: the token was exiled instead"
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, GameEvent::BecamePrepared { .. })),
        "nothing became prepared"
    );
    assert!(
        runner
            .state()
            .objects
            .values()
            .all(|o| o.prepared_copy_source.is_none() || o.prepared_copy_source == Some(original)),
        "no prepare-spell copy was made for the token"
    );
}
