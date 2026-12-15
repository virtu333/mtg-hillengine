//! Outside-review P2 cards, second batch (St. Louis Standard lists):
//!
//! - Foggy Swamp Visions: "As an additional cost to cast this spell, waterbend
//!   {X}." X is announced before targets (CR 601.2b), each creature card exiled
//!   this way is copied once (CR 707.2), and at your next end step you
//!   sacrifice the tokens still under your control (CR 701.21a + CR 603.7c).
//! - Open Communications: Beam me up {2}{U} casts it from the graveyard for
//!   {2}{U} plus returning a creature you control, then exiles it.
//! - Timeline Culler: "Warp—{B}, Pay 2 life." from the hand or, through its own
//!   permission, from the graveyard (CR 702.185a + CR 118.9b + CR 119.4).

use engine::ai_support::legal_actions;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::TargetRef;
use engine::types::actions::{AlternativeCastDecision, GameAction};
use engine::types::game_state::{CastPaymentMode, CastingVariant, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn add_mana(runner: &mut GameRunner, player: usize, mana: &[ManaType]) {
    let pool = &mut runner.state_mut().players[player].mana_pool;
    for kind in mana {
        pool.add(ManaUnit::new(*kind, ObjectId(0), false, vec![]));
    }
}

fn cast(runner: &mut GameRunner, spell: ObjectId) -> Result<(), String> {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .map(|_| ())
        .map_err(|error| format!("{error:?}"))
}

fn is_castable(runner: &GameRunner, spell: ObjectId) -> bool {
    legal_actions(runner.state()).iter().any(
        |action| matches!(action, GameAction::CastSpell { object_id, .. } if *object_id == spell),
    )
}

/// How the driver answers the cast's prompts.
#[derive(Default)]
struct Answers {
    x: u32,
    targets: Vec<ObjectId>,
    alternative: Option<AlternativeCastDecision>,
    /// Waterbend taps, in order, before the rest of the cost is paid.
    taps: Vec<ObjectId>,
    /// Objects chosen for a cost such as "return a creature you control".
    cost_picks: Vec<ObjectId>,
}

/// Answer prompts until the stack is empty with priority back.
fn drive(runner: &mut GameRunner, answers: &Answers) {
    let mut taps = answers.taps.iter();
    for _ in 0..80 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return,
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::ChooseXValue { .. } => GameAction::ChooseX { value: answers.x },
            WaitingFor::TargetSelection { .. } => GameAction::SelectTargets {
                targets: answers
                    .targets
                    .iter()
                    .copied()
                    .map(TargetRef::Object)
                    .collect(),
            },
            WaitingFor::ManaPayment { .. } => match taps.next() {
                Some(tapped) => GameAction::TapForConvoke {
                    object_id: *tapped,
                    mana_type: ManaType::Colorless,
                },
                None => GameAction::PassPriority,
            },
            WaitingFor::AlternativeCastChoice { .. } => GameAction::ChooseAlternativeCast {
                choice: answers.alternative.expect("an alternative-cost answer"),
            },
            WaitingFor::PayCost { choices, count, .. } => GameAction::SelectCards {
                cards: if answers.cost_picks.is_empty() {
                    choices.into_iter().take(count).collect()
                } else {
                    answers.cost_picks.clone()
                },
            },
            WaitingFor::DeclareAttackers { .. } => GameAction::DeclareAttackers {
                attacks: vec![],
                bands: vec![],
            },
            other => panic!("unexpected prompt {other:?}"),
        };
        runner
            .act(action.clone())
            .unwrap_or_else(|error| panic!("{action:?} refused: {error:?}"));
    }
    panic!("the stack never emptied");
}

/// Advance to the end step (declaring no attackers) and resolve its triggers.
fn through_end_step(runner: &mut GameRunner) {
    for _ in 0..8 {
        runner.advance_to_end_step();
        if runner.state().phase == Phase::End {
            break;
        }
        if let WaitingFor::DeclareAttackers { .. } = runner.state().waiting_for {
            runner
                .act(GameAction::DeclareAttackers {
                    attacks: vec![],
                    bands: vec![],
                })
                .expect("no attackers");
        }
    }
    assert_eq!(runner.state().phase, Phase::End);
    drive(runner, &Answers::default());
}

fn tokens_named(runner: &GameRunner, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let object = &runner.state().objects[id];
            object.is_token && object.name == name
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Foggy Swamp Visions
// ---------------------------------------------------------------------------

/// P0 holds Foggy Swamp Visions; a Grizzly Bears card sits in each graveyard
/// and a Hill Giant in P1's.
fn foggy_board() -> (GameRunner, ObjectId, [ObjectId; 3]) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, "Foggy Swamp Visions", Zone::Hand, db);
    let mine = scenario.add_real_card(P0, "Grizzly Bears", Zone::Graveyard, db);
    let theirs = scenario.add_real_card(P1, "Grizzly Bears", Zone::Graveyard, db);
    let giant = scenario.add_real_card(P1, "Hill Giant", Zone::Graveyard, db);
    (scenario.build(), spell, [mine, theirs, giant])
}

/// X=2 paid in mana: two cards from two graveyards are exiled, each copied
/// once, and both tokens are sacrificed at the end step.
#[test]
fn foggy_swamp_visions_x2_copies_each_card_once_then_sacrifices_them() {
    let (mut runner, spell, [mine, theirs, giant]) = foggy_board();
    add_mana(
        &mut runner,
        0,
        &[
            ManaType::Black,
            ManaType::Black,
            ManaType::Colorless,
            ManaType::Colorless,
            ManaType::Colorless,
        ],
    );
    assert!(is_castable(&runner, spell));
    cast(&mut runner, spell).expect("cast");
    drive(
        &mut runner,
        &Answers {
            x: 2,
            targets: vec![mine, giant],
            ..Answers::default()
        },
    );
    assert_eq!(runner.state().objects[&mine].zone, Zone::Exile);
    assert_eq!(runner.state().objects[&giant].zone, Zone::Exile);
    assert_eq!(runner.state().objects[&theirs].zone, Zone::Graveyard);
    assert_eq!(tokens_named(&runner, "Grizzly Bears").len(), 1);
    assert_eq!(tokens_named(&runner, "Hill Giant").len(), 1);
    for token in tokens_named(&runner, "Grizzly Bears")
        .into_iter()
        .chain(tokens_named(&runner, "Hill Giant"))
    {
        assert_eq!(runner.state().objects[&token].controller, P0);
    }

    through_end_step(&mut runner);
    assert!(tokens_named(&runner, "Grizzly Bears").is_empty());
    assert!(tokens_named(&runner, "Hill Giant").is_empty());
    assert_eq!(runner.state().objects[&mine].zone, Zone::Exile);
}

/// X=0: the spell costs {1}{B}{B}, exiles nothing and makes no token.
#[test]
fn foggy_swamp_visions_x0_does_nothing() {
    let (mut runner, spell, [mine, ..]) = foggy_board();
    add_mana(
        &mut runner,
        0,
        &[ManaType::Black, ManaType::Black, ManaType::Colorless],
    );
    cast(&mut runner, spell).expect("cast");
    drive(&mut runner, &Answers::default());
    assert_eq!(runner.state().objects[&spell].zone, Zone::Graveyard);
    assert_eq!(runner.state().objects[&mine].zone, Zone::Graveyard);
    assert!(tokens_named(&runner, "Grizzly Bears").is_empty());
}

/// X=1 paid by tapping a creature for the waterbend part.
#[test]
fn foggy_swamp_visions_x1_paid_by_waterbending_a_creature() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, "Foggy Swamp Visions", Zone::Hand, db);
    let bear = scenario.add_real_card(P1, "Grizzly Bears", Zone::Graveyard, db);
    let giant = scenario.add_real_card(P0, "Hill Giant", Zone::Battlefield, db);
    let mut runner = scenario.build();
    add_mana(
        &mut runner,
        0,
        &[ManaType::Black, ManaType::Black, ManaType::Colorless],
    );
    cast(&mut runner, spell).expect("cast");
    drive(
        &mut runner,
        &Answers {
            x: 1,
            targets: vec![bear],
            taps: vec![giant],
            ..Answers::default()
        },
    );
    assert!(
        runner.state().objects[&giant].tapped,
        "the giant paid the waterbend"
    );
    assert_eq!(runner.state().objects[&bear].zone, Zone::Exile);
    assert_eq!(tokens_named(&runner, "Grizzly Bears").len(), 1);
}

/// A token an opponent gained control of is not sacrificed, and a token that
/// already left is skipped.
#[test]
fn foggy_swamp_visions_sacrifices_only_tokens_you_still_control() {
    let (mut runner, spell, [mine, _, giant]) = foggy_board();
    add_mana(
        &mut runner,
        0,
        &[
            ManaType::Black,
            ManaType::Black,
            ManaType::Colorless,
            ManaType::Colorless,
            ManaType::Colorless,
        ],
    );
    cast(&mut runner, spell).expect("cast");
    drive(
        &mut runner,
        &Answers {
            x: 2,
            targets: vec![mine, giant],
            ..Answers::default()
        },
    );
    let bear_token = tokens_named(&runner, "Grizzly Bears")[0];
    let giant_token = tokens_named(&runner, "Hill Giant")[0];
    // The opponent steals the bear token; the giant token dies early.
    {
        let stolen = runner.state_mut().objects.get_mut(&bear_token).unwrap();
        stolen.base_controller = Some(P1);
        stolen.controller = P1;
    }
    runner.state_mut().layers_dirty.mark_full();
    runner
        .state_mut()
        .objects
        .get_mut(&giant_token)
        .unwrap()
        .damage_marked = 10;
    runner.act(GameAction::PassPriority).expect("pass");
    drive(&mut runner, &Answers::default());
    assert!(tokens_named(&runner, "Hill Giant").is_empty());

    through_end_step(&mut runner);
    assert_eq!(tokens_named(&runner, "Grizzly Bears"), vec![bear_token]);
}

// ---------------------------------------------------------------------------
// Open Communications
// ---------------------------------------------------------------------------

/// Open Communications in P0's graveyard, a Grizzly Bears on P0's battlefield,
/// and a card to draw.
fn beam_board(with_creature: bool) -> (GameRunner, ObjectId, Option<ObjectId>) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, "Open Communications", Zone::Graveyard, db);
    let bear =
        with_creature.then(|| scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db));
    scenario.add_real_card(P0, "Island", Zone::Library, db);
    scenario.add_real_card(P0, "Island", Zone::Library, db);
    let mut runner = scenario.build();
    add_mana(
        &mut runner,
        0,
        &[ManaType::Blue, ManaType::Colorless, ManaType::Colorless],
    );
    (runner, spell, bear)
}

/// From the graveyard: pay {2}{U}, return the bear, draw a card, then the
/// spell is exiled.
#[test]
fn open_communications_beams_up_from_the_graveyard() {
    let (mut runner, spell, bear) = beam_board(true);
    let bear = bear.unwrap();
    let hand_before = runner.state().players[0].hand.len();
    assert!(is_castable(&runner, spell));
    cast(&mut runner, spell).expect("cast");
    drive(&mut runner, &Answers::default());
    assert_eq!(runner.state().objects[&bear].zone, Zone::Hand);
    assert_eq!(runner.state().objects[&spell].zone, Zone::Exile);
    // The bear and the drawn card.
    assert_eq!(runner.state().players[0].hand.len(), hand_before + 2);
    assert_eq!(runner.state().players[0].mana_pool.total(), 0);
}

/// With no creature to return, Beam me up can't be cast.
#[test]
fn open_communications_needs_a_creature_to_return() {
    let (mut runner, spell, _) = beam_board(false);
    assert!(!is_castable(&runner, spell));
    assert!(cast(&mut runner, spell).is_err());
    assert_eq!(runner.state().objects[&spell].zone, Zone::Graveyard);
}

/// Countered: the creature stays in hand (the cost was paid) and the spell is
/// exiled rather than put into the graveyard.
#[test]
fn open_communications_countered_still_returned_the_creature() {
    let db = shared_card_db().expect("card data");
    let (mut runner, spell, bear) = {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        let spell = scenario.add_real_card(P0, "Open Communications", Zone::Graveyard, db);
        let bear = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
        scenario.add_real_card(P1, "Counterspell", Zone::Hand, db);
        scenario.add_real_card(P0, "Island", Zone::Library, db);
        (scenario.build(), spell, bear)
    };
    add_mana(
        &mut runner,
        0,
        &[ManaType::Blue, ManaType::Colorless, ManaType::Colorless],
    );
    add_mana(&mut runner, 1, &[ManaType::Blue, ManaType::Blue]);
    cast(&mut runner, spell).expect("cast");
    // Pay the costs; stop once the spell is on the stack.
    for _ in 0..10 {
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } => break,
            WaitingFor::ManaPayment { .. } => {
                runner.act(GameAction::PassPriority).unwrap();
            }
            WaitingFor::PayCost { choices, count, .. } => {
                runner
                    .act(GameAction::SelectCards {
                        cards: choices.into_iter().take(count).collect(),
                    })
                    .unwrap();
            }
            other => panic!("unexpected prompt {other:?}"),
        }
    }
    assert_eq!(runner.state().objects[&bear].zone, Zone::Hand);
    runner.act(GameAction::PassPriority).expect("P0 passes");
    let counter = runner.state().players[1]
        .hand
        .iter()
        .copied()
        .next()
        .unwrap();
    let card_id = runner.state().objects[&counter].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: counter,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("counter");
    drive(
        &mut runner,
        &Answers {
            targets: vec![spell],
            ..Answers::default()
        },
    );
    assert_eq!(runner.state().objects[&spell].zone, Zone::Exile);
    assert_eq!(runner.state().objects[&bear].zone, Zone::Hand);
}

/// From the hand it is an ordinary {U} sorcery that goes to the graveyard.
#[test]
fn open_communications_from_hand_is_ordinary() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, "Open Communications", Zone::Hand, db);
    let bear = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    scenario.add_real_card(P0, "Island", Zone::Library, db);
    let mut runner = scenario.build();
    add_mana(&mut runner, 0, &[ManaType::Blue]);
    cast(&mut runner, spell).expect("cast");
    drive(&mut runner, &Answers::default());
    assert_eq!(runner.state().objects[&spell].zone, Zone::Graveyard);
    assert_eq!(runner.state().objects[&bear].zone, Zone::Battlefield);
}

// ---------------------------------------------------------------------------
// Timeline Culler
// ---------------------------------------------------------------------------

fn culler_board(zone: Zone, life: i32) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.with_life(P0, life);
    let culler = scenario.add_real_card(P0, "Timeline Culler", zone, db);
    (scenario.build(), culler)
}

/// From the graveyard for {B} and 2 life; exiled at the end step with a
/// later-turn cast permission.
#[test]
fn timeline_culler_warps_from_the_graveyard_for_b_and_two_life() {
    let (mut runner, culler) = culler_board(Zone::Graveyard, 20);
    add_mana(&mut runner, 0, &[ManaType::Black]);
    assert!(is_castable(&runner, culler));
    cast(&mut runner, culler).expect("cast");
    drive(&mut runner, &Answers::default());
    assert_eq!(runner.state().objects[&culler].zone, Zone::Battlefield);
    assert_eq!(runner.life(P0), 18);
    assert_eq!(runner.state().players[0].mana_pool.total(), 0);

    through_end_step(&mut runner);
    assert_eq!(runner.state().objects[&culler].zone, Zone::Exile);
    assert!(
        runner.state().objects[&culler]
            .casting_permissions
            .iter()
            .any(|p| matches!(
                p,
                engine::types::ability::CastingPermission::WarpExile { .. }
            )),
        "warped cards may be cast from exile on a later turn"
    );
}

/// The graveyard permission grants only the warp cast: with {B}{B} but too
/// little life for warp, nothing is castable from the graveyard.
#[test]
fn timeline_culler_has_no_ordinary_graveyard_cast() {
    let (mut runner, culler) = culler_board(Zone::Graveyard, 1);
    add_mana(&mut runner, 0, &[ManaType::Black, ManaType::Black]);
    assert!(!is_castable(&runner, culler));
    assert!(cast(&mut runner, culler).is_err());
    assert_eq!(runner.state().objects[&culler].zone, Zone::Graveyard);
    assert_eq!(runner.life(P0), 1);
}

/// Paying 2 life at exactly 2 life is allowed (CR 119.4) and the caster then
/// loses the game.
#[test]
fn timeline_culler_life_payment_can_be_lethal() {
    let (mut runner, culler) = culler_board(Zone::Graveyard, 2);
    add_mana(&mut runner, 0, &[ManaType::Black]);
    assert!(is_castable(&runner, culler));
    cast(&mut runner, culler).expect("cast");
    for _ in 0..10 {
        match runner.state().waiting_for.clone() {
            WaitingFor::ManaPayment { .. } => {
                runner.act(GameAction::PassPriority).unwrap();
            }
            _ => break,
        }
    }
    assert_eq!(runner.life(P0), 0);
    let _ = runner.act(GameAction::PassPriority);
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::GameOver { .. }),
        "{:?}",
        runner.state().waiting_for
    );
}

/// From the hand with {B}{B} available the player chooses: warp costs {B}
/// and 2 life.
#[test]
fn timeline_culler_hand_warp_pays_life() {
    let (mut runner, culler) = culler_board(Zone::Hand, 20);
    add_mana(&mut runner, 0, &[ManaType::Black, ManaType::Black]);
    cast(&mut runner, culler).expect("cast");
    drive(
        &mut runner,
        &Answers {
            alternative: Some(AlternativeCastDecision::Alternative),
            ..Answers::default()
        },
    );
    assert_eq!(runner.state().objects[&culler].zone, Zone::Battlefield);
    assert_eq!(runner.life(P0), 18);
    assert_eq!(runner.state().players[0].mana_pool.total(), 1);
}

/// From the hand with too little life only the printed {B}{B} cast is left.
#[test]
fn timeline_culler_hand_without_life_casts_normally() {
    let (mut runner, culler) = culler_board(Zone::Hand, 1);
    add_mana(&mut runner, 0, &[ManaType::Black, ManaType::Black]);
    cast(&mut runner, culler).expect("cast");
    drive(&mut runner, &Answers::default());
    assert_eq!(runner.state().objects[&culler].zone, Zone::Battlefield);
    assert_eq!(runner.life(P0), 1);
    assert_eq!(runner.state().players[0].mana_pool.total(), 0);
}

// ---------------------------------------------------------------------------
// Warp from the graveyard needs a permission that names warp
// ---------------------------------------------------------------------------

/// Quantum Riddler (printed {3}{U}{U}, warp {1}{U}) in P0's graveyard with
/// Muldrotha, the Gravetide on the battlefield.
fn riddler_under_muldrotha(blue: usize) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_real_card(P0, "Muldrotha, the Gravetide", Zone::Battlefield, db);
    let riddler = scenario.add_real_card(P0, "Quantum Riddler", Zone::Graveyard, db);
    for _ in 0..5 {
        scenario.add_real_card(P0, "Island", Zone::Library, db);
    }
    let mut runner = scenario.build();
    add_mana(&mut runner, 0, &vec![ManaType::Blue; blue]);
    (runner, riddler)
}

/// CR 702.185a: Muldrotha leaves the method open, but warp only works from
/// the hand. With five mana the Riddler is cast for its printed cost: no warp
/// choice, all five mana spent, and no end-step exile.
#[test]
fn muldrotha_does_not_let_a_graveyard_card_warp() {
    let (mut runner, riddler) = riddler_under_muldrotha(5);
    assert!(is_castable(&runner, riddler));
    cast(&mut runner, riddler).expect("printed-cost cast through Muldrotha");
    assert!(
        !matches!(
            runner.state().waiting_for,
            WaitingFor::AlternativeCastChoice { .. }
        ),
        "no warp choice from the graveyard"
    );
    drive(&mut runner, &Answers::default());
    assert_eq!(runner.state().objects[&riddler].zone, Zone::Battlefield);
    assert_eq!(runner.state().players[0].mana_pool.total(), 0);

    through_end_step(&mut runner);
    assert_eq!(
        runner.state().objects[&riddler].zone,
        Zone::Battlefield,
        "a printed-cost cast is not exiled at the end step"
    );
}

/// With only the warp cost available, the Riddler is neither offered nor
/// accepted as a direct cast from the graveyard.
#[test]
fn muldrotha_graveyard_warp_is_refused_even_as_a_direct_cast() {
    let (mut runner, riddler) = riddler_under_muldrotha(2);
    assert!(!is_castable(&runner, riddler));
    assert!(cast(&mut runner, riddler).is_err());
    assert_eq!(runner.state().objects[&riddler].zone, Zone::Graveyard);
    assert_eq!(runner.state().players[0].mana_pool.total(), 2);
    assert!(runner.state().stack.is_empty());
}

/// Timeline Culler's own permission still allows its graveyard warp with
/// Muldrotha on the battlefield too.
#[test]
fn timeline_culler_still_warps_from_the_graveyard_beside_muldrotha() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_real_card(P0, "Muldrotha, the Gravetide", Zone::Battlefield, db);
    let culler = scenario.add_real_card(P0, "Timeline Culler", Zone::Graveyard, db);
    let mut runner = scenario.build();
    add_mana(&mut runner, 0, &[ManaType::Black]);
    assert!(is_castable(&runner, culler));
    cast(&mut runner, culler).expect("cast");
    drive(&mut runner, &Answers::default());
    assert_eq!(runner.state().objects[&culler].zone, Zone::Battlefield);
    assert_eq!(runner.life(P0), 18);
}

/// Timeline Culler in the graveyard beside Muldrotha with {B}{B}{B}: the
/// printed cost (through Muldrotha) and the warp cost (through the Culler's
/// own permission) are both payable, so the player picks one. Returns the
/// runner after the pick, with the cast driven to resolution.
fn culler_beside_muldrotha(warp: bool) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_real_card(P0, "Muldrotha, the Gravetide", Zone::Battlefield, db);
    let culler = scenario.add_real_card(P0, "Timeline Culler", Zone::Graveyard, db);
    let mut runner = scenario.build();
    add_mana(&mut runner, 0, &[ManaType::Black; 3]);
    cast(&mut runner, culler).expect("cast");
    let WaitingFor::CastingVariantChoice { options, .. } = runner.state().waiting_for.clone()
    else {
        panic!("printed or warp: {:?}", runner.state().waiting_for);
    };
    assert_eq!(options.len(), 2, "{options:?}");
    let index = options
        .iter()
        .position(|option| (option.variant == CastingVariant::Warp) == warp)
        .expect("both options offered");
    runner
        .act(GameAction::ChooseCastingVariant { index })
        .expect("pick");
    drive(&mut runner, &Answers::default());
    (runner, culler)
}

/// CR 601.2b: picking the printed cost casts the Culler from the graveyard
/// through Muldrotha for {B}{B}: no life paid, no end-step exile.
#[test]
fn culler_beside_muldrotha_printed_cost_pick_casts_from_the_graveyard() {
    let (mut runner, culler) = culler_beside_muldrotha(false);
    assert_eq!(runner.state().objects[&culler].zone, Zone::Battlefield);
    assert_eq!(runner.life(P0), 20);
    assert_eq!(runner.state().players[0].mana_pool.total(), 1);
    through_end_step(&mut runner);
    assert_eq!(runner.state().objects[&culler].zone, Zone::Battlefield);
}

/// CR 702.185a: picking warp pays {B} and 2 life through the Culler's own
/// permission, and the Culler is exiled at the end step.
#[test]
fn culler_beside_muldrotha_warp_pick_pays_b_and_two_life() {
    let (mut runner, culler) = culler_beside_muldrotha(true);
    assert_eq!(runner.state().objects[&culler].zone, Zone::Battlefield);
    assert_eq!(runner.life(P0), 18);
    assert_eq!(runner.state().players[0].mana_pool.total(), 2);
    through_end_step(&mut runner);
    assert_ne!(runner.state().objects[&culler].zone, Zone::Battlefield);
}
