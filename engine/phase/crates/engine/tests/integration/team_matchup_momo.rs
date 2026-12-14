//! Team matchup interaction tests, batch 3: Azorius Momo (Momo, Friendly
//! Flier; Sage of the Skies; warp; Quantum Riddler; Daydream; Springleaf Drum)
//! plus Avatar's Wrath, Rest in Peace and Clarion Conqueror.
//!
//! Every card is the real parsed card from the card export (`add_real_card`);
//! the plan IDs (M07 ...) refer to /tmp/mt/interactions-plan.md. A is P0, B is
//! P1. Each test drives the production pipeline (cast, activate, pass
//! priority, combat) and asserts the rules outcome.

use engine::ai_support::legal_actions_full;
use engine::game::casting::{can_cast_object_now, spell_objects_available_to_cast};
use engine::game::combat::AttackTarget;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::{CastingPermission, TargetRef};
use engine::types::actions::{AlternativeCastDecision, GameAction};
use engine::types::counter::CounterType;
use engine::types::game_state::{CastPaymentMode, ManaChoice, StackEntryKind, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::mana::ManaType;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const MOMO: &str = "Momo, Friendly Flier";
const SAGE: &str = "Sage of the Skies";
const RIDDLER: &str = "Quantum Riddler";
const SCHOLAR: &str = "Steamcore Scholar";
const PIXIE: &str = "Nurturing Pixie";
const MALCOLM: &str = "Malcolm, Alluring Scoundrel";
const HYDRA: &str = "Guiding Hydra";
const DAYDREAM: &str = "Daydream";
const DRUM: &str = "Springleaf Drum";
const NO_MORE_LIES: &str = "No More Lies";
const SPELL_SNARE: &str = "Spell Snare";
const ELVES: &str = "Llanowar Elves";

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn db() -> &'static engine::database::card_db::CardDatabase {
    shared_card_db().expect("card data")
}

fn new_scenario() -> GameScenario {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario
}

fn build(scenario: GameScenario) -> GameRunner {
    let mut runner = scenario.build();
    engine::game::layers::evaluate_layers(runner.state_mut());
    runner
}

fn add(scenario: &mut GameScenario, player: PlayerId, name: &str, zone: Zone) -> ObjectId {
    scenario.add_real_card(player, name, zone, db())
}

fn add_n(
    scenario: &mut GameScenario,
    player: PlayerId,
    name: &str,
    zone: Zone,
    n: usize,
) -> Vec<ObjectId> {
    (0..n).map(|_| add(scenario, player, name, zone)).collect()
}

/// Put `names` on top of `player`'s library, top card first.
fn library_top_first(
    scenario: &mut GameScenario,
    player: PlayerId,
    names: &[&str],
) -> Vec<ObjectId> {
    // add_real_card appends each card to the bottom of the library, so adding
    // the names in order leaves the first one on top.
    names
        .iter()
        .map(|name| add(scenario, player, name, Zone::Library))
        .collect()
}

fn obj(runner: &GameRunner, id: ObjectId) -> &engine::game::game_object::GameObject {
    &runner.state().objects[&id]
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    obj(runner, id).zone
}

fn pt(runner: &GameRunner, id: ObjectId) -> (i32, i32) {
    let o = obj(runner, id);
    (o.power.unwrap_or(0), o.toughness.unwrap_or(0))
}

fn plus_counters(runner: &GameRunner, id: ObjectId) -> u32 {
    obj(runner, id)
        .counters
        .get(&CounterType::Plus1Plus1)
        .copied()
        .unwrap_or(0)
}

fn on_battlefield(runner: &GameRunner, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == name)
        .collect()
}

fn hand(runner: &GameRunner, player: PlayerId) -> Vec<ObjectId> {
    runner.state().players[player.0 as usize]
        .hand
        .iter()
        .copied()
        .collect()
}

fn hand_names(runner: &GameRunner, player: PlayerId) -> Vec<String> {
    let mut names: Vec<String> = hand(runner, player)
        .iter()
        .map(|id| runner.state().objects[id].name.clone())
        .collect();
    names.sort();
    names
}

fn untapped(runner: &GameRunner, ids: &[ObjectId]) -> usize {
    ids.iter().filter(|id| !obj(runner, **id).tapped).count()
}

fn stack_desc(runner: &GameRunner) -> Vec<String> {
    runner
        .state()
        .stack
        .iter()
        .map(|e| {
            let name = runner
                .state()
                .objects
                .get(&e.source_id)
                .map(|o| o.name.clone())
                .unwrap_or_default();
            let kind = match &e.kind {
                StackEntryKind::Spell { .. } => "spell",
                StackEntryKind::TriggeredAbility { .. } => "trigger",
                StackEntryKind::ActivatedAbility { .. } => "activated",
                _ => "other",
            };
            format!("{kind}:{name}:{:?}", e.id)
        })
        .collect()
}

fn is_priority(runner: &GameRunner) -> bool {
    matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
}

fn priority_holder(runner: &GameRunner) -> Option<PlayerId> {
    match runner.state().waiting_for {
        WaitingFor::Priority { player } => Some(player),
        _ => None,
    }
}

/// Make it `active`'s turn at `phase` with `priority` holding priority
/// (setup only).
fn set_turn(runner: &mut GameRunner, active: PlayerId, phase: Phase, priority: PlayerId) {
    let state = runner.state_mut();
    state.active_player = active;
    state.phase = phase;
    state.priority_player = priority;
    state.waiting_for = WaitingFor::Priority { player: priority };
}

fn cast_action(runner: &GameRunner, spell: ObjectId, mode: CastPaymentMode) -> GameAction {
    GameAction::CastSpell {
        object_id: spell,
        card_id: runner.state().objects[&spell].card_id,
        targets: vec![],
        payment_mode: mode,
    }
}

/// Resolve everything on the stack (both players pass), answering trigger
/// ordering by identity. Fails if a prompt is left pending: the stack must be
/// empty and a player must hold priority.
fn settle(runner: &mut GameRunner) {
    runner.advance_until_stack_empty();
    assert!(
        is_priority(runner) && runner.state().stack.is_empty(),
        "expected an empty stack and a priority window, got {:?} with stack {:?}",
        runner.state().waiting_for,
        stack_desc(runner)
    );
}

/// A cast the rules forbid: the engine must not offer it, the CastSpell action
/// must fail, and nothing may change.
fn assert_cast_rejected(runner: &mut GameRunner, caster: PlayerId, spell: ObjectId, why: &str) {
    let zone_before = zone(runner, spell);
    let tapped_before: Vec<(ObjectId, bool)> = runner
        .state()
        .battlefield
        .iter()
        .map(|id| (*id, runner.state().objects[id].tapped))
        .collect();
    let pool_before = runner.state().players[caster.0 as usize].mana_pool.total();
    assert!(
        !can_cast_object_now(runner.state(), caster, spell),
        "{why}: the cast must not be offered"
    );
    let action = cast_action(runner, spell, CastPaymentMode::Auto);
    let result = runner.act(action);
    assert!(
        result.is_err(),
        "{why}: the CastSpell action must be refused, engine went to {:?}",
        runner.state().waiting_for
    );
    assert_eq!(
        zone(runner, spell),
        zone_before,
        "{why}: the card did not move"
    );
    let tapped_after: Vec<(ObjectId, bool)> = runner
        .state()
        .battlefield
        .iter()
        .map(|id| (*id, runner.state().objects[id].tapped))
        .collect();
    assert_eq!(tapped_after, tapped_before, "{why}: nothing was tapped");
    assert_eq!(
        runner.state().players[caster.0 as usize].mana_pool.total(),
        pool_before,
        "{why}: no mana was spent"
    );
}

/// Tap one land for mana during a manual payment window.
fn tap_land(runner: &mut GameRunner, land: ObjectId) {
    let (_, _, grouped) = legal_actions_full(runner.state());
    let selection = grouped
        .get(&land)
        .into_iter()
        .flatten()
        .find_map(|action| match action {
            GameAction::TapLandForMana { selection } => Some(selection.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the engine offers {land:?}'s mana ability while paying"));
    runner
        .act(GameAction::TapLandForMana { selection })
        .expect("tap the land");
}

/// Cast a spell without targets, paying manually with exactly `lands`.
fn cast_paying_with(runner: &mut GameRunner, spell: ObjectId, lands: &[ObjectId]) {
    let action = cast_action(runner, spell, CastPaymentMode::Manual);
    runner.act(action).expect("cast begins");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }),
        "manual payment window expected, got {:?}",
        runner.state().waiting_for
    );
    for land in lands {
        tap_land(runner, *land);
    }
    if matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }) {
        runner
            .act(GameAction::PassPriority)
            .expect("finalize payment");
    }
    assert!(
        is_priority(runner),
        "the spell is on the stack, got {:?}",
        runner.state().waiting_for
    );
}

/// Activate Springleaf Drum tapping `creature`, choosing `color`.
fn activate_drum(
    runner: &mut GameRunner,
    drum: ObjectId,
    creature: ObjectId,
    color: ManaType,
) -> Result<(), engine::game::engine::EngineError> {
    runner.act(GameAction::ActivateAbility {
        source_id: drum,
        ability_index: 0,
        payment_mode: CastPaymentMode::Auto,
    })?;
    for _ in 0..6 {
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } => return Ok(()),
            WaitingFor::PayCost { choices, .. } => {
                if !choices.contains(&creature) {
                    return Err(engine::game::engine::EngineError::InvalidAction(format!(
                        "creature {creature:?} not offered for the Drum, offered {choices:?}"
                    )));
                }
                runner.act(GameAction::SelectCards {
                    cards: vec![creature],
                })?;
            }
            WaitingFor::ChooseManaColor { .. } => {
                runner.act(GameAction::ChooseManaColor {
                    choice: ManaChoice::SingleColor(color),
                    count: 1,
                })?;
            }
            other => panic!("unexpected prompt while activating the Drum: {other:?}"),
        }
    }
    panic!("Drum activation did not finish");
}

fn pool(runner: &GameRunner, player: PlayerId) -> u32 {
    runner.state().players[player.0 as usize].mana_pool.total() as u32
}

/// Answer Steamcore Scholar's "discard two cards unless you discard an instant
/// or sorcery card or a creature card with flying" with `card` alone.
fn scholar_discard_one(runner: &mut GameRunner, card: ObjectId) {
    match runner.state().waiting_for.clone() {
        WaitingFor::DiscardChoice {
            player,
            count,
            cards,
            unless_filter,
            ..
        } => {
            assert_eq!(player, P0);
            assert_eq!(count, 2, "two cards unless ...");
            assert!(unless_filter.is_some(), "the unless option is offered");
            assert!(cards.contains(&card));
        }
        other => panic!("expected Steamcore Scholar's discard, got {other:?}"),
    }
    runner
        .act(GameAction::SelectCards { cards: vec![card] })
        .expect("one qualifying card satisfies the unless");
}

// ---------------------------------------------------------------------------
// M07 Momo's cost reduction
// ---------------------------------------------------------------------------

/// M07(a) Azorius/Boros Momo. Momo makes Sage of the Skies cost {1}{W}, so it
/// is castable with exactly Plains + Island.
/// CR 601.2f: the total cost includes cost reductions. CR 118.7a: a generic
/// reduction only reduces the generic component.
#[test]
fn m07a_momo_makes_sage_cost_one_and_white() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    let plains = add(&mut s, P0, "Plains", Zone::Battlefield);
    let island = add(&mut s, P0, "Island", Zone::Battlefield);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    let mut runner = build(s);

    assert!(can_cast_object_now(runner.state(), P0, sage));
    let outcome = runner.cast(sage).resolve();
    assert!(matches!(
        outcome.final_waiting_for(),
        WaitingFor::Priority { .. }
    ));
    assert_eq!(zone(&runner, sage), Zone::Battlefield);
    assert!(obj(&runner, plains).tapped && obj(&runner, island).tapped);
}

/// M07(b) Nurturing Pixie ({W}, no generic) is the first flying non-Lemur
/// creature spell, so it uses up Momo's reduction: a following Sage costs
/// {2}{W} and two lands are not enough.
/// Momo ruling 2025-10-02 (a first flyer without generic mana still uses up
/// the reduction). CR 601.2f.
#[test]
fn m07b_pixie_uses_up_the_reduction_so_sage_needs_three() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    let lands = add_n(&mut s, P0, "Plains", Zone::Battlefield, 3);
    let pixie = add(&mut s, P0, PIXIE, Zone::Hand);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    let mut runner = build(s);

    runner.cast(pixie).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, pixie), Zone::Battlefield);
    assert_eq!(untapped(&runner, &lands), 2);
    assert_cast_rejected(&mut runner, P0, sage, "Sage after Pixie with two lands");
}

/// M07(b) continued: with four lands the same sequence is legal and leaves no
/// land untapped (Pixie {W} + Sage {2}{W}).
#[test]
fn m07b_pixie_then_sage_with_four_lands_taps_everything() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    let lands = add_n(&mut s, P0, "Plains", Zone::Battlefield, 4);
    let pixie = add(&mut s, P0, PIXIE, Zone::Hand);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    let mut runner = build(s);

    runner.cast(pixie).resolve();
    settle(&mut runner);
    assert!(can_cast_object_now(runner.state(), P0, sage));
    runner.cast(sage).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, sage), Zone::Battlefield);
    assert_eq!(
        untapped(&runner, &lands),
        0,
        "Sage cost the full {{2}}{{W}}"
    );
}

/// M07(c) Quantum Riddler cast for warp under Momo costs just {U}.
/// CR 118.9d: cost reductions apply to an alternative cost. CR 702.185a.
#[test]
fn m07c_warp_riddler_costs_one_blue_under_momo() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    let island = add(&mut s, P0, "Island", Zone::Battlefield);
    let riddler = add(&mut s, P0, RIDDLER, Zone::Hand);
    library_top_first(&mut s, P0, &["Plains", "Plains", "Plains"]);
    let mut runner = build(s);

    assert!(can_cast_object_now(runner.state(), P0, riddler));
    let outcome = runner
        .cast(riddler)
        .alternative_cast(AlternativeCastDecision::Alternative)
        .resolve();
    let _ = outcome;
    settle(&mut runner);
    assert_eq!(zone(&runner, riddler), Zone::Battlefield);
    assert!(obj(&runner, island).tapped);
}

/// M07(d) Steamcore Scholar is the first flying creature spell: it costs
/// {1}{U}. A second flyer the same turn (Malcolm) pays full price: with one
/// land left it cannot be cast.
/// Momo's text ("The first ... you cast during each of your turns"); CR 601.2f.
#[test]
fn m07d_second_flyer_pays_full_price() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    let lands = add_n(&mut s, P0, "Island", Zone::Battlefield, 3);
    let scholar = add(&mut s, P0, SCHOLAR, Zone::Hand);
    let malcolm = add(&mut s, P0, MALCOLM, Zone::Hand);
    let opt = library_top_first(&mut s, P0, &["Opt", "Island", "Island", "Island"]);
    let mut runner = build(s);

    runner.cast(scholar).resolve();
    scholar_discard_one(&mut runner, opt[0]);
    settle(&mut runner);
    assert_eq!(zone(&runner, scholar), Zone::Battlefield);
    assert_eq!(untapped(&runner, &lands), 1, "Scholar cost {{1}}{{U}}");
    assert_cast_rejected(&mut runner, P0, malcolm, "second flyer with one land");
}

/// M07(e) A non-flying creature spell (Guiding Hydra) does not use up the
/// reduction: Sage cast afterwards still costs {1}{W}.
#[test]
fn m07e_nonflying_creature_first_keeps_the_reduction() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    let lands = add_n(&mut s, P0, "Plains", Zone::Battlefield, 4);
    let hydra = add(&mut s, P0, HYDRA, Zone::Hand);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    let mut runner = build(s);

    runner.cast(hydra).x(1).resolve();
    settle(&mut runner);
    assert_eq!(untapped(&runner, &lands), 2, "Hydra X=1 cost {{1}}{{W}}");
    assert!(
        can_cast_object_now(runner.state(), P0, sage),
        "Sage still gets the reduction"
    );
    runner.cast(sage).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, sage), Zone::Battlefield);
    assert_eq!(untapped(&runner, &lands), 0);
}

/// M07(f) On B's turn, Malcolm (flash, flying) costs its full {1}{U}: Momo
/// only reduces during A's own turns. With one Island it can't be cast.
#[test]
fn m07f_malcolm_on_opponents_turn_is_not_reduced() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let malcolm = add(&mut s, P0, MALCOLM, Zone::Hand);
    let mut runner = build(s);
    set_turn(&mut runner, P1, Phase::PreCombatMain, P0);

    assert_cast_rejected(
        &mut runner,
        P0,
        malcolm,
        "Malcolm on B's turn with one Island",
    );
}

/// M07(f) continued: with two Islands on B's turn Malcolm is castable (full
/// price) and taps both.
#[test]
fn m07f_malcolm_on_opponents_turn_taps_two_islands() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    let lands = add_n(&mut s, P0, "Island", Zone::Battlefield, 2);
    let malcolm = add(&mut s, P0, MALCOLM, Zone::Hand);
    let mut runner = build(s);
    set_turn(&mut runner, P1, Phase::PreCombatMain, P0);

    runner.cast(malcolm).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, malcolm), Zone::Battlefield);
    assert_eq!(untapped(&runner, &lands), 0);
}

/// M07(f) continued: on A's own turn, as the first flyer, Malcolm costs {U}.
#[test]
fn m07f_malcolm_on_own_turn_costs_one_blue() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let malcolm = add(&mut s, P0, MALCOLM, Zone::Hand);
    let mut runner = build(s);

    runner.cast(malcolm).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, malcolm), Zone::Battlefield);
}

// ---------------------------------------------------------------------------
// M08 Sage of the Skies copy trigger
// ---------------------------------------------------------------------------

struct SageBoard {
    runner: GameRunner,
    momo: ObjectId,
    sage: ObjectId,
    nml: ObjectId,
    snare: ObjectId,
}

/// M08 board: A has Momo, Plains x2, Island and Springleaf Drum + Sage in hand;
/// B has two untapped Hallowed Fountains, No More Lies and Spell Snare.
fn sage_board() -> SageBoard {
    let mut s = new_scenario();
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    let mut lands = add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    lands.push(add(&mut s, P0, "Island", Zone::Battlefield));
    let drum = add(&mut s, P0, DRUM, Zone::Hand);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    // Plan: two untapped Hallowed Fountains. add_real_card can't answer the
    // shockland's as-enters life payment, so B's W/U comes from basics.
    add(&mut s, P1, "Plains", Zone::Battlefield);
    add(&mut s, P1, "Island", Zone::Battlefield);
    let nml = add(&mut s, P1, NO_MORE_LIES, Zone::Hand);
    let snare = add(&mut s, P1, SPELL_SNARE, Zone::Hand);
    let mut runner = build(s);
    // A casts Springleaf Drum with a Plains.
    cast_paying_with(&mut runner, drum, &[lands[0]]);
    settle(&mut runner);
    assert_eq!(zone(&runner, drum), Zone::Battlefield);
    SageBoard {
        runner,
        momo,
        sage,
        nml,
        snare,
    }
}

fn sage_tokens(runner: &GameRunner) -> Vec<ObjectId> {
    on_battlefield(runner, SAGE)
        .into_iter()
        .filter(|id| obj(runner, *id).is_token)
        .collect()
}

/// Cast Sage as the second spell and stop with the cast trigger on the stack.
fn cast_sage_with_trigger(b: &mut SageBoard) {
    let sage = b.sage;
    let commit = b.runner.cast(sage).commit();
    drop(commit);
    let stack = stack_desc(&b.runner);
    assert_eq!(
        stack.len(),
        2,
        "CR 601.2i: Sage's cast trigger goes on the stack above Sage, got {stack:?}"
    );
    assert!(
        stack[1].starts_with("trigger:"),
        "trigger on top: {stack:?}"
    );
    assert_eq!(
        b.runner.state().stack[0].id,
        sage,
        "the original Sage spell is the bottom entry"
    );
    assert_eq!(
        priority_holder(&b.runner),
        Some(P0),
        "CR 117.3c: A gets priority first after casting"
    );
}

/// Both players pass priority once, so exactly the top object resolves.
fn resolve_one(runner: &mut GameRunner) {
    let before = runner.state().stack.last().map(|e| e.id);
    runner.pass_holding_team().expect("A passes");
    runner.pass_holding_team().expect("B passes");
    assert_ne!(
        runner.state().stack.last().map(|e| e.id),
        before,
        "the top of the stack resolved"
    );
}

/// M08 main: Sage cast as A's second spell is copied; the copy resolves into
/// a token, Momo triggers twice, both Sages are summoning sick.
/// CR 601.2i + CR 603.4 (cast trigger with intervening if), CR 707.10 (the copy
/// is not cast), CR 707.10f + CR 608.3f (copy of a permanent spell becomes a
/// token).
#[test]
fn m08_second_spell_sage_is_copied_and_momo_triggers_twice() {
    let mut b = sage_board();
    cast_sage_with_trigger(&mut b);
    // B passes throughout.
    settle(&mut b.runner);
    assert_eq!(zone(&b.runner, b.sage), Zone::Battlefield);
    let sages = on_battlefield(&b.runner, SAGE);
    assert_eq!(sages.len(), 2, "original + token copy");
    let tokens = sage_tokens(&b.runner);
    assert_eq!(tokens.len(), 1, "exactly one Sage is a token");
    assert_eq!(pt(&b.runner, b.momo), (3, 3), "Momo +1/+1 twice");
    for s in sages {
        assert!(obj(&b.runner, s).summoning_sick, "both Sages are sick");
    }
    assert!(is_priority(&b.runner));
}

/// M08(b) Sage as the first spell of the turn: no copy trigger.
#[test]
fn m08b_first_spell_sage_is_not_copied() {
    let mut s = new_scenario();
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    add(&mut s, P0, "Plains", Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    let mut runner = build(s);

    runner.cast(sage).commit();
    assert_eq!(
        stack_desc(&runner).len(),
        1,
        "CR 603.4: no other spell this turn, so no trigger"
    );
    settle(&mut runner);
    assert_eq!(on_battlefield(&runner, SAGE).len(), 1);
    assert_eq!(pt(&runner, momo), (2, 2));
}

/// Find the copy of Sage on the stack (the spell entry that is not the card).
fn sage_copy_on_stack(runner: &GameRunner, original: ObjectId) -> ObjectId {
    runner
        .state()
        .stack
        .iter()
        .find(|e| matches!(e.kind, StackEntryKind::Spell { .. }) && e.id != original)
        .map(|e| e.id)
        .unwrap_or_else(|| panic!("copy on the stack: {:?}", stack_desc(runner)))
}

/// B (holding priority) casts No More Lies on `target`; A cannot pay {3}.
fn b_casts_no_more_lies(b: &mut SageBoard, target: ObjectId) {
    // A passes, B receives priority.
    b.runner.act(GameAction::PassPriority).expect("A passes");
    assert_eq!(priority_holder(&b.runner), Some(P1));
    let nml = b.nml;
    b.runner.cast(nml).target_object(target).commit();
    // Both pass: No More Lies resolves. A has no untapped mana for {3}.
    b.runner.resolve_top();
    if let WaitingFor::UnlessPayment { .. } = b.runner.state().waiting_for {
        b.runner
            .act(GameAction::PayUnlessCost { pay: false })
            .expect("A declines");
    }
}

/// M08(c) After the copy exists, No More Lies exiles the original; the copy
/// still resolves into a token. CR 707.10 (the copy is independent of the
/// original), No More Lies text (exile instead of graveyard).
#[test]
fn m08c_no_more_lies_on_original_after_copy_leaves_the_token() {
    let mut b = sage_board();
    // Pay Sage with Plains + Island so A has nothing left for {3}.
    cast_sage_with_trigger(&mut b);
    resolve_one(&mut b.runner); // the copy trigger
    let copy = sage_copy_on_stack(&b.runner, b.sage);
    assert_eq!(
        b.runner.state().stack.len(),
        2,
        "{:?}",
        stack_desc(&b.runner)
    );
    let original = b.sage;
    b_casts_no_more_lies(&mut b, original);
    settle(&mut b.runner);
    assert_eq!(zone(&b.runner, b.sage), Zone::Exile, "original exiled");
    assert_eq!(zone(&b.runner, b.nml), Zone::Graveyard);
    let tokens = sage_tokens(&b.runner);
    assert_eq!(tokens.len(), 1, "the copy became a token");
    assert_eq!(on_battlefield(&b.runner, SAGE).len(), 1);
    assert_eq!(pt(&b.runner, b.momo), (2, 2));
    let _ = copy;
}

/// M08(d) No More Lies on the copy: the copy ceases to exist (CR 707.10a);
/// the original resolves.
#[test]
fn m08d_no_more_lies_on_copy_leaves_the_original() {
    let mut b = sage_board();
    cast_sage_with_trigger(&mut b);
    resolve_one(&mut b.runner);
    let copy = sage_copy_on_stack(&b.runner, b.sage);
    b_casts_no_more_lies(&mut b, copy);
    settle(&mut b.runner);
    assert_eq!(zone(&b.runner, b.sage), Zone::Battlefield);
    assert!(
        sage_tokens(&b.runner).is_empty(),
        "the countered copy is gone"
    );
    assert_eq!(on_battlefield(&b.runner, SAGE).len(), 1);
    assert!(
        !runner_exile_has_name(&b.runner, SAGE, true),
        "CR 707.10a: no copy remains in exile"
    );
    assert_eq!(pt(&b.runner, b.momo), (2, 2));
}

fn runner_exile_has_name(runner: &GameRunner, name: &str, token_or_copy: bool) -> bool {
    runner.state().exile.iter().any(|id| {
        let o = &runner.state().objects[id];
        o.name == name && (!token_or_copy || o.is_token)
    })
}

/// M08(e) Spell Snare can't target Sage or its copy: mana value 3 even
/// though only {1}{W} was paid. Daydream ruling 2026-03-20 / CR 118.9c (the
/// mana value is from the mana cost, not the cost paid).
#[test]
fn m08e_spell_snare_cannot_target_a_reduced_sage() {
    let mut b = sage_board();
    cast_sage_with_trigger(&mut b);
    resolve_one(&mut b.runner);
    let _copy = sage_copy_on_stack(&b.runner, b.sage);
    b.runner.act(GameAction::PassPriority).expect("A passes");
    assert_eq!(priority_holder(&b.runner), Some(P1));
    let snare = b.snare;
    let stack_before = b.runner.state().stack.len();
    assert_cast_rejected(
        &mut b.runner,
        P1,
        snare,
        "Spell Snare with only MV 3 spells",
    );
    assert_eq!(b.runner.state().stack.len(), stack_before);
    assert_eq!(zone(&b.runner, snare), Zone::Hand);
}

/// M08(e) control: the same B side (Plains + Island untapped, Spell Snare in
/// hand, priority with A's spell on the stack) casts Spell Snare when that
/// spell has mana value 2 (Malcolm, {1}{U}), so the refusal above comes from
/// Sage's mana value. Spell Snare text, CR 202.3.
#[test]
fn m08e_control_spell_snare_counters_a_mana_value_two_spell() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 2);
    let malcolm = add(&mut s, P0, MALCOLM, Zone::Hand);
    add(&mut s, P1, "Plains", Zone::Battlefield);
    add(&mut s, P1, "Island", Zone::Battlefield);
    let snare = add(&mut s, P1, SPELL_SNARE, Zone::Hand);
    let mut runner = build(s);

    let mut commit = runner.cast(malcolm).commit();
    commit.act(GameAction::PassPriority).expect("A passes");
    drop(commit);
    assert_eq!(priority_holder(&runner), Some(P1));
    assert!(
        can_cast_object_now(runner.state(), P1, snare),
        "Spell Snare is offered against a mana value 2 spell"
    );
    runner.cast(snare).target_object(malcolm).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, snare), Zone::Graveyard);
    assert_eq!(zone(&runner, malcolm), Zone::Graveyard, "Malcolm countered");
}

/// M08(f) [needs judge] No More Lies exiles the original Sage in response to
/// its own cast trigger. Plan expectation: the trigger still copies the spell
/// from last known information (CR 608.2h, CR 707.10), so A gets a token.
#[test]
fn m08f_countered_before_copy_still_copies_from_last_known_information() {
    let mut b = sage_board();
    cast_sage_with_trigger(&mut b);
    let original = b.sage;
    b_casts_no_more_lies(&mut b, original);
    // No More Lies resolved; the copy trigger is still on the stack.
    assert_eq!(zone(&b.runner, b.sage), Zone::Exile);
    settle(&mut b.runner);
    assert_eq!(
        sage_tokens(&b.runner).len(),
        1,
        "the trigger copies the spell as it last existed on the stack"
    );
    assert_eq!(pt(&b.runner, b.momo), (2, 2));
}

// ---------------------------------------------------------------------------
// M24 Springleaf Drum
// ---------------------------------------------------------------------------

/// M24 main: Drum with a Plains, Drum tapping Momo for {W}, Island, Sage for
/// {1}{W}: Sage is the second spell and is copied.
/// CR 302.6 (only {T} costs of the creature itself care about summoning
/// sickness), CR 605.1a (Drum's ability is a mana ability), Drum ruling
/// 2025-11-17.
#[test]
fn m24_drum_taps_momo_for_the_double_sage() {
    let mut s = new_scenario();
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    let plains = add(&mut s, P0, "Plains", Zone::Battlefield);
    let island = add(&mut s, P0, "Island", Zone::Battlefield);
    let drum = add(&mut s, P0, DRUM, Zone::Hand);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    let mut runner = build(s);

    cast_paying_with(&mut runner, drum, &[plains]);
    settle(&mut runner);
    activate_drum(&mut runner, drum, momo, ManaType::White).expect("Drum taps Momo");
    assert!(obj(&runner, momo).tapped && obj(&runner, drum).tapped);
    assert_eq!(pool(&runner, P0), 1);
    runner.cast(sage).resolve();
    settle(&mut runner);
    assert_eq!(on_battlefield(&runner, SAGE).len(), 2);
    assert_eq!(sage_tokens(&runner).len(), 1);
    assert!(obj(&runner, island).tapped && obj(&runner, plains).tapped);
    assert!(obj(&runner, momo).tapped);
    assert_eq!(pt(&runner, momo), (3, 3));
}

/// M24(b) Momo cast this turn (summoning sick) can still be tapped for the
/// Drum. CR 302.6.
#[test]
fn m24b_sick_momo_can_be_tapped_for_drum() {
    let mut s = new_scenario();
    let plains = add(&mut s, P0, "Plains", Zone::Battlefield);
    let drum = add(&mut s, P0, DRUM, Zone::Battlefield);
    let momo = add(&mut s, P0, MOMO, Zone::Hand);
    let mut runner = build(s);

    cast_paying_with(&mut runner, momo, &[plains]);
    settle(&mut runner);
    assert!(obj(&runner, momo).summoning_sick, "reach: Momo is sick");
    activate_drum(&mut runner, drum, momo, ManaType::Blue).expect("tapping sick Momo is legal");
    assert!(obj(&runner, momo).tapped);
    assert_eq!(pool(&runner, P0), 1);
}

/// M24(c) Llanowar Elves cast this turn: its own {T}: Add {G} is refused
/// (CR 302.6), but tapping it for Springleaf Drum is legal.
#[test]
fn m24c_sick_elves_cannot_tap_for_g_but_can_tap_for_drum() {
    let mut s = new_scenario();
    let forest = add(&mut s, P0, "Forest", Zone::Battlefield);
    let drum = add(&mut s, P0, DRUM, Zone::Battlefield);
    let elves = add(&mut s, P0, ELVES, Zone::Hand);
    let mut runner = build(s);

    cast_paying_with(&mut runner, elves, &[forest]);
    settle(&mut runner);
    assert!(obj(&runner, elves).summoning_sick);
    let r = runner.act(GameAction::ActivateAbility {
        source_id: elves,
        ability_index: 0,
        payment_mode: CastPaymentMode::Auto,
    });
    assert!(
        r.is_err(),
        "CR 302.6: sick Elves can't use {{T}}: Add {{G}}"
    );
    assert!(!obj(&runner, elves).tapped);
    assert_eq!(pool(&runner, P0), 0);
    activate_drum(&mut runner, drum, elves, ManaType::Green).expect("Drum may tap sick Elves");
    assert!(obj(&runner, elves).tapped);
    assert_eq!(pool(&runner, P0), 1);
}

/// M24(d) An already tapped creature can't be tapped for the Drum. CR 118.3.
#[test]
fn m24d_tapped_creature_cannot_pay_for_drum() {
    for stunned in [false, true] {
        let mut s = new_scenario();
        let drum = add(&mut s, P0, DRUM, Zone::Battlefield);
        let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
        if stunned {
            s.with_counter(momo, CounterType::Stun, 1);
        }
        let mut runner = build(s);
        runner.state_mut().objects.get_mut(&momo).unwrap().tapped = true;

        let r = activate_drum(&mut runner, drum, momo, ManaType::White);
        assert!(r.is_err(), "stunned={stunned}: no untapped creature to tap");
        // The activation, if it was begun, must not have left Drum tapped or
        // mana in the pool.
        if !is_priority(&runner) {
            let _ = runner.act(GameAction::CancelCast);
        }
        assert!(
            !obj(&runner, drum).tapped,
            "stunned={stunned}: Drum untapped"
        );
        assert_eq!(pool(&runner, P0), 0);
    }
}

/// M24(e) Drum's mana is any color: blue from the Drum pays Quantum Riddler's
/// warp cost (reduced to {U} by Momo) while a Plains stays untapped.
#[test]
fn m24e_drum_blue_pays_warp_riddler() {
    let mut s = new_scenario();
    let plains = add(&mut s, P0, "Plains", Zone::Battlefield);
    let drum = add(&mut s, P0, DRUM, Zone::Battlefield);
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    let riddler = add(&mut s, P0, RIDDLER, Zone::Hand);
    library_top_first(&mut s, P0, &["Plains", "Plains", "Plains"]);
    let mut runner = build(s);

    activate_drum(&mut runner, drum, momo, ManaType::Blue).expect("Drum for blue");
    runner
        .cast(riddler)
        .alternative_cast(AlternativeCastDecision::Alternative)
        .resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, riddler), Zone::Battlefield);
    assert!(
        !obj(&runner, plains).tapped,
        "the Plains could not pay {{U}}"
    );
}

/// M24(f) A creature tapped for the Drum before combat can't attack.
/// CR 508.1a (only untapped creatures can be declared as attackers).
#[test]
fn m24f_creature_tapped_for_drum_cannot_attack() {
    let mut s = new_scenario();
    let drum = add(&mut s, P0, DRUM, Zone::Battlefield);
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    library_top_first(&mut s, P1, &["Island"]);
    let mut runner = build(s);

    activate_drum(&mut runner, drum, momo, ManaType::White).expect("Drum taps Momo");
    runner.advance_to_phase(Phase::BeginCombat);
    let r = runner.declare_attackers(&[(momo, AttackTarget::Player(P1))]);
    assert!(r.is_err(), "tapped Momo can't attack");
    assert_eq!(runner.life(P1), 20);
}

/// M24(g) Automatic payment must find the Drum: Plains + Drum + untapped Momo
/// pay Sage's {1}{W}. CR 601.2g + CR 605.3a (mana abilities may be activated
/// while paying), CR 605.1a (Drum's ability is a mana ability).
#[test]
fn m24g_auto_payment_uses_the_drum() {
    let mut s = new_scenario();
    let plains = add(&mut s, P0, "Plains", Zone::Battlefield);
    let drum = add(&mut s, P0, DRUM, Zone::Battlefield);
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    let mut runner = build(s);

    assert!(
        can_cast_object_now(runner.state(), P0, sage),
        "Sage is castable with Plains + Drum(Momo)"
    );
    let outcome = runner.cast(sage).try_resolve();
    assert!(
        outcome.is_ok(),
        "auto payment succeeds: {:?}",
        outcome.err()
    );
    settle(&mut runner);
    assert_eq!(zone(&runner, sage), Zone::Battlefield);
    assert!(obj(&runner, plains).tapped && obj(&runner, drum).tapped && obj(&runner, momo).tapped);
}

// ---------------------------------------------------------------------------
// Turn driving
// ---------------------------------------------------------------------------

/// Pass through the turn structure until `player`'s next precombat main phase
/// opens with an empty stack. Attacks/blocks are declared empty.
fn advance_to_next_main_of(runner: &mut GameRunner, player: PlayerId) {
    let start_turn = runner.state().turn_number;
    for _ in 0..400 {
        let s = runner.state();
        if s.turn_number > start_turn
            && s.active_player == player
            && s.phase == Phase::PreCombatMain
            && s.stack.is_empty()
            && matches!(s.waiting_for, WaitingFor::Priority { .. })
        {
            return;
        }
        step_once(runner);
    }
    panic!(
        "did not reach {player:?}'s next main phase: {:?} {:?}",
        runner.state().phase,
        runner.state().waiting_for
    );
}

/// Pass through the turn structure until the active player's end step has
/// begun and its triggers have resolved.
fn advance_through_end_step(runner: &mut GameRunner) {
    let turn = runner.state().turn_number;
    for _ in 0..200 {
        let s = runner.state();
        if s.turn_number == turn
            && s.phase == Phase::End
            && s.stack.is_empty()
            && matches!(s.waiting_for, WaitingFor::Priority { .. })
        {
            return;
        }
        assert_eq!(s.turn_number, turn, "skipped past the end step");
        step_once(runner);
    }
    panic!("did not reach the end step");
}

fn step_once(runner: &mut GameRunner) {
    match runner.state().waiting_for.clone() {
        WaitingFor::Priority { .. } => {
            runner.pass_holding_team().expect("pass priority");
        }
        WaitingFor::DeclareAttackers { .. } => {
            runner
                .act(GameAction::DeclareAttackers {
                    attacks: vec![],
                    bands: vec![],
                })
                .expect("no attacks");
        }
        WaitingFor::DeclareBlockers { .. } => {
            runner
                .act(GameAction::DeclareBlockers {
                    assignments: vec![],
                })
                .expect("no blocks");
        }
        WaitingFor::OrderTriggers { .. } => {
            engine::game::triggers::drain_order_triggers_with_identity(runner.state_mut());
        }
        other => panic!("unexpected prompt while advancing turns: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// M09 Warp + Daydream
// ---------------------------------------------------------------------------

fn riddler_on_battlefield(runner: &GameRunner) -> ObjectId {
    let r = on_battlefield(runner, RIDDLER);
    assert_eq!(r.len(), 1, "one Quantum Riddler on the battlefield");
    r[0]
}

/// M09 main: warped Riddler draws 2 (hand of 1), Daydream blinks it with a
/// +1/+1 counter (5/7, a new object whose ETB draws 1 with two cards in hand),
/// and the warp exile no longer applies to it.
/// CR 702.185a (the delayed trigger exiles "the permanent this spell
/// becomes"), CR 603.7c + CR 400.7 (the returned permanent is a new object),
/// Daydream ruling 2026-03-20.
#[test]
fn m09_daydream_keeps_the_warped_riddler() {
    let mut s = new_scenario();
    let lands = vec![
        add(&mut s, P0, "Plains", Zone::Battlefield),
        add(&mut s, P0, "Plains", Zone::Battlefield),
        add(&mut s, P0, "Island", Zone::Battlefield),
    ];
    let riddler = add(&mut s, P0, RIDDLER, Zone::Hand);
    let daydream = add(&mut s, P0, DAYDREAM, Zone::Hand);
    library_top_first(&mut s, P0, &["Plains", "Island", MOMO, "Get Lost", DRUM]);
    library_top_first(&mut s, P1, &["Island", "Island", "Island"]);
    let mut runner = build(s);

    runner
        .cast(riddler)
        .alternative_cast(AlternativeCastDecision::Alternative)
        .resolve();
    settle(&mut runner);
    assert_eq!(
        hand_names(&runner, P0),
        vec!["Daydream", "Island", "Plains"],
        "ETB draw with one card in hand becomes two"
    );
    assert_eq!(untapped(&runner, &lands), 1);

    let r0 = riddler_on_battlefield(&runner);
    runner.cast(daydream).target_object(r0).resolve();
    settle(&mut runner);
    let r1 = riddler_on_battlefield(&runner);
    assert_eq!(plus_counters(&runner, r1), 1);
    assert_eq!(pt(&runner, r1), (5, 7));
    assert_eq!(
        hand_names(&runner, P0),
        vec!["Island", MOMO, "Plains"],
        "second ETB with two cards in hand draws exactly one"
    );
    assert_eq!(zone(&runner, daydream), Zone::Graveyard);

    advance_through_end_step(&mut runner);
    assert_eq!(
        on_battlefield(&runner, RIDDLER).len(),
        1,
        "the blinked Riddler is not exiled at end step"
    );
    advance_to_next_main_of(&mut runner, P0);
    let r2 = riddler_on_battlefield(&runner);
    assert_eq!(plus_counters(&runner, r2), 1);
    assert_eq!(zone(&runner, daydream), Zone::Graveyard);
}

/// Warp Riddler, then go to the end step: it is exiled.
fn warped_riddler_exiled(lands: usize) -> (GameRunner, ObjectId) {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, lands);
    let riddler = add(&mut s, P0, RIDDLER, Zone::Hand);
    library_top_first(
        &mut s,
        P0,
        &["Plains", "Plains", "Plains", "Plains", "Plains"],
    );
    library_top_first(&mut s, P1, &["Island", "Island", "Island"]);
    let mut runner = build(s);
    runner
        .cast(riddler)
        .alternative_cast(AlternativeCastDecision::Alternative)
        .resolve();
    settle(&mut runner);
    assert_eq!(on_battlefield(&runner, RIDDLER).len(), 1);
    advance_through_end_step(&mut runner);
    let exiled: Vec<ObjectId> = runner
        .state()
        .exile
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == RIDDLER)
        .collect();
    assert_eq!(exiled.len(), 1, "CR 702.185a: exiled at the next end step");
    (runner, exiled[0])
}

/// M09(b) Without Daydream the warped Riddler is exiled at end step, and its
/// owner may cast it only after the current turn has ended (CR 702.185a): the
/// card in exile carries the warp permission keyed to this turn. A cast
/// attempt can't show this, since no card in these decks gives the Riddler
/// flash and the end step forbids a sorcery-speed cast anyway; the two tests
/// below show the cast on A's next turn.
#[test]
fn m09b_warped_riddler_is_exiled_and_not_castable_that_turn() {
    let (runner, exiled) = warped_riddler_exiled(3);
    let turn = runner.state().turn_number;
    let permissions = &obj(&runner, exiled).casting_permissions;
    assert!(
        permissions.iter().any(|p| matches!(
            p,
            CastingPermission::WarpExile { castable_after_turn } if *castable_after_turn == turn
        )),
        "the warp permission starts after this turn, got {permissions:?}"
    );
    assert!(
        !spell_objects_available_to_cast(runner.state(), P0).contains(&exiled),
        "not castable from exile in the same turn"
    );
}

/// M09(b) On A's next turn the warped card in exile can't be cast for its
/// warp cost (warp only casts from hand): with three lands (enough for {1}{U}
/// but not {3}{U}{U}) it is not castable.
/// CR 702.185a ("You may cast this card from your hand by paying [cost]").
#[test]
fn m09b_warp_cost_not_available_from_exile() {
    let (mut runner, exiled) = warped_riddler_exiled(3);
    advance_to_next_main_of(&mut runner, P0);
    assert_cast_rejected(&mut runner, P0, exiled, "warp cost from exile");
}

/// M09(b) On A's next turn the card can be cast from exile for its mana cost
/// {3}{U}{U}, and then it stays (no warp exile).
#[test]
fn m09b_full_cost_from_exile_next_turn_and_it_stays() {
    let (mut runner, exiled) = warped_riddler_exiled(5);
    advance_to_next_main_of(&mut runner, P0);
    assert!(can_cast_object_now(runner.state(), P0, exiled));
    runner.cast(exiled).resolve();
    settle(&mut runner);
    let r = riddler_on_battlefield(&runner);
    let islands = on_battlefield(&runner, "Island");
    assert_eq!(
        untapped(&runner, &islands),
        0,
        "paid the full {{3}}{{U}}{{U}}"
    );
    advance_through_end_step(&mut runner);
    assert_eq!(
        zone(&runner, r),
        Zone::Battlefield,
        "no warp exile this time"
    );
}

/// M09(c) Nurturing Pixie returns the warped Riddler to hand: nothing is
/// exiled at end step (CR 400.7: the delayed trigger lost track of it), and
/// next turn it can be warped again from hand.
#[test]
fn m09c_pixie_bounce_dodges_warp_exile_and_allows_rewarp() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    add_n(&mut s, P0, "Island", Zone::Battlefield, 2);
    let riddler = add(&mut s, P0, RIDDLER, Zone::Hand);
    let pixie = add(&mut s, P0, PIXIE, Zone::Hand);
    library_top_first(
        &mut s,
        P0,
        &["Plains", "Plains", "Plains", "Plains", "Plains"],
    );
    library_top_first(&mut s, P1, &["Island", "Island", "Island"]);
    let mut runner = build(s);

    runner
        .cast(riddler)
        .alternative_cast(AlternativeCastDecision::Alternative)
        .resolve();
    settle(&mut runner);
    let r0 = riddler_on_battlefield(&runner);
    runner.cast(pixie).target_object(r0).resolve();
    settle(&mut runner);
    let in_hand: Vec<ObjectId> = hand(&runner, P0)
        .into_iter()
        .filter(|id| obj(&runner, *id).name == RIDDLER)
        .collect();
    assert_eq!(in_hand.len(), 1, "Riddler returned to hand");
    assert_eq!(plus_counters(&runner, pixie), 1, "Pixie got its counter");

    advance_through_end_step(&mut runner);
    assert_eq!(zone(&runner, in_hand[0]), Zone::Hand, "nothing exiled");
    advance_to_next_main_of(&mut runner, P0);
    runner
        .cast(in_hand[0])
        .alternative_cast(AlternativeCastDecision::Alternative)
        .resolve();
    settle(&mut runner);
    assert_eq!(on_battlefield(&runner, RIDDLER).len(), 1, "warped again");
}

// ---------------------------------------------------------------------------
// M10 Quantum Riddler's draw replacement
// ---------------------------------------------------------------------------

/// M10 main: Steamcore Scholar's "draw two" with an empty hand becomes draw
/// three; discarding the sorcery Daydream satisfies the "unless".
/// CR 614.5 / Riddler ruling 2025-07-25 (applies once to the whole
/// instruction), CR 121.2.
#[test]
fn m10_scholar_draws_three_and_discards_only_daydream() {
    let mut s = new_scenario();
    add(&mut s, P0, RIDDLER, Zone::Battlefield);
    add_n(&mut s, P0, "Island", Zone::Battlefield, 3);
    let scholar = add(&mut s, P0, SCHOLAR, Zone::Hand);
    let lib = library_top_first(
        &mut s,
        P0,
        &[DAYDREAM, "Plains", "Island", "Get Lost", MOMO],
    );
    let mut runner = build(s);

    runner.cast(scholar).resolve();
    // A land alone does not satisfy the "unless".
    let lone_land = runner.act(GameAction::SelectCards {
        cards: vec![lib[1]],
    });
    assert!(lone_land.is_err(), "discarding only a Plains is not enough");
    scholar_discard_one(&mut runner, lib[0]);
    settle(&mut runner);
    assert_eq!(zone(&runner, lib[0]), Zone::Graveyard, "Daydream discarded");
    assert_eq!(hand_names(&runner, P0), vec!["Island", "Plains"]);
    assert_eq!(zone(&runner, lib[3]), Zone::Library, "only three drawn");
}

fn draw_step_board(hand_cards: usize) -> GameRunner {
    let mut s = GameScenario::new();
    s.at_phase(Phase::Upkeep);
    add(&mut s, P0, RIDDLER, Zone::Battlefield);
    add_n(&mut s, P0, "Plains", Zone::Hand, hand_cards);
    library_top_first(&mut s, P0, &["Island", "Island", "Island"]);
    build(s)
}

/// M10(b) Draw step with one card in hand: draw 2; with two: draw 1.
#[test]
fn m10b_draw_step_with_one_or_two_cards() {
    for (start, expected) in [(1usize, 3usize), (2, 3)] {
        let mut runner = draw_step_board(start);
        runner.advance_to_phase(Phase::PreCombatMain);
        assert_eq!(
            hand(&runner, P0).len(),
            expected,
            "hand of {start} before the draw"
        );
    }
}

/// M10(c) The hand size is checked at the draw: Opt from a two-card hand
/// leaves one card, so Opt's draw becomes two (I19).
#[test]
fn m10c_opt_from_two_card_hand_draws_two() {
    let mut s = new_scenario();
    add(&mut s, P0, RIDDLER, Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let opt = add(&mut s, P0, "Opt", Zone::Hand);
    add(&mut s, P0, "Plains", Zone::Hand);
    library_top_first(&mut s, P0, &["Island", "Island", "Island"]);
    let mut runner = build(s);

    let outcome = runner.cast(opt).resolve();
    outcome.assert_hand_drawn(P0, 2);
    assert_eq!(hand(&runner, P0).len(), 3);
}

/// M10(d) Two Riddlers and an empty hand: one "draw a card" becomes three
/// (each replacement applies once to the event, CR 614.5 + CR 616.1).
#[test]
fn m10d_two_riddlers_make_one_draw_three() {
    let mut s = new_scenario();
    add_n(&mut s, P0, RIDDLER, Zone::Battlefield, 2);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let opt = add(&mut s, P0, "Opt", Zone::Hand);
    library_top_first(&mut s, P0, &["Island", "Island", "Island", "Island"]);
    let mut runner = build(s);

    runner.cast(opt).replacement_choice(0).resolve();
    settle(&mut runner);
    assert_eq!(hand(&runner, P0).len(), 3);
}

/// M10(e) Riddler cast from a two-card hand: its own ETB draw becomes two.
#[test]
fn m10e_riddler_etb_from_two_card_hand_draws_two() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 5);
    let riddler = add(&mut s, P0, RIDDLER, Zone::Hand);
    add(&mut s, P0, "Plains", Zone::Hand);
    library_top_first(&mut s, P0, &["Island", "Island", "Island"]);
    let mut runner = build(s);

    runner
        .cast(riddler)
        .alternative_cast(AlternativeCastDecision::Normal)
        .resolve();
    settle(&mut runner);
    assert_eq!(hand(&runner, P0).len(), 3, "1 card + 2 drawn");
}

// ---------------------------------------------------------------------------
// M36 Practiced Offense
// ---------------------------------------------------------------------------

const OFFENSE: &str = "Practiced Offense";

struct OffenseBoard {
    runner: GameRunner,
    sage: ObjectId,
    momo: ObjectId,
    offense: ObjectId,
}

fn offense_board(extra_b: &[(&str, Zone)]) -> (OffenseBoard, Vec<ObjectId>) {
    let mut s = new_scenario();
    let sage = add(&mut s, P0, SAGE, Zone::Battlefield);
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 3);
    let offense = add(&mut s, P0, OFFENSE, Zone::Hand);
    let extra: Vec<ObjectId> = extra_b
        .iter()
        .map(|(name, z)| add(&mut s, P1, name, *z))
        .collect();
    library_top_first(&mut s, P1, &["Island", "Island"]);
    let runner = build(s);
    (
        OffenseBoard {
            runner,
            sage,
            momo,
            offense,
        },
        extra,
    )
}

/// Answer Practiced Offense's double strike / lifelink choice at resolution
/// (`want` is "DoubleStrike" or "Lifelink").
fn answer_keyword_choice(runner: &mut GameRunner, want: &str) {
    for _ in 0..4 {
        match runner.state().waiting_for.clone() {
            WaitingFor::ChooseOneOfBranch {
                player, branches, ..
            } => {
                assert_eq!(player, P0, "the caster chooses");
                assert_eq!(branches.len(), 2, "double strike or lifelink");
                let index = branches
                    .iter()
                    .position(|b| format!("{b:?}").contains(want))
                    .unwrap_or_else(|| panic!("{want} offered in {branches:?}"));
                runner
                    .act(GameAction::ChooseBranch { index })
                    .expect("choose keyword");
            }
            WaitingFor::Priority { .. } => return,
            other => panic!("unexpected prompt for the keyword choice: {other:?}"),
        }
    }
}

/// M36 main: Practiced Offense on A + Sage, choosing double strike; Sage (3/4
/// lifelink, double strike) hits twice: B 14, A 26.
/// CR 510.4 + CR 702.4b (two combat damage steps), CR 702.15b (lifelink).
#[test]
fn m36_practiced_offense_double_strike_lifelink_sage() {
    let (mut b, _) = offense_board(&[]);
    let offense = b.offense;
    let sage = b.sage;
    b.runner
        .cast(offense)
        .target_player(P0)
        .target_object(sage)
        .commit()
        .stop_at_optional()
        .resolve();
    answer_keyword_choice(&mut b.runner, "DoubleStrike");
    settle(&mut b.runner);
    assert_eq!(pt(&b.runner, b.sage), (3, 4));
    assert_eq!(pt(&b.runner, b.momo), (2, 2));
    assert!(obj(&b.runner, sage)
        .keywords
        .contains(&Keyword::DoubleStrike));
    assert_eq!(zone(&b.runner, offense), Zone::Graveyard);

    b.runner.advance_to_phase(Phase::BeginCombat);
    b.runner
        .declare_attackers(&[(sage, AttackTarget::Player(P1))])
        .expect("Sage attacks");
    b.runner.combat_damage();
    assert_eq!(b.runner.life(P1), 14);
    assert_eq!(b.runner.life(P0), 26);
}

/// M36(b) Flashback for {1}{W} from the graveyard; the card is exiled after
/// resolving. CR 702.34a.
#[test]
fn m36b_flashback_exiles_practiced_offense() {
    let mut s = new_scenario();
    let sage = add(&mut s, P0, SAGE, Zone::Battlefield);
    let lands = add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    let offense = add(&mut s, P0, OFFENSE, Zone::Graveyard);
    let mut runner = build(s);

    assert!(can_cast_object_now(runner.state(), P0, offense));
    runner
        .cast(offense)
        .target_player(P0)
        .target_object(sage)
        .commit()
        .stop_at_optional()
        .resolve();
    answer_keyword_choice(&mut runner, "Lifelink");
    settle(&mut runner);
    assert_eq!(untapped(&runner, &lands), 0, "flashback cost {{1}}{{W}}");
    assert_eq!(plus_counters(&runner, sage), 1);
    assert_eq!(zone(&runner, offense), Zone::Exile);
}

/// M36(b) A flashed-back Practiced Offense that is countered (Negate) is
/// exiled too. Flashback ruling 2026-03-20, CR 702.34a.
#[test]
fn m36b_countered_flashback_is_exiled() {
    let mut s = new_scenario();
    let sage = add(&mut s, P0, SAGE, Zone::Battlefield);
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    let offense = add(&mut s, P0, OFFENSE, Zone::Graveyard);
    add_n(&mut s, P1, "Island", Zone::Battlefield, 2);
    let negate = add(&mut s, P1, "Negate", Zone::Hand);
    let mut runner = build(s);

    let mut commit = runner
        .cast(offense)
        .target_player(P0)
        .target_object(sage)
        .commit();
    commit.act(GameAction::PassPriority).expect("A passes");
    drop(commit);
    assert_eq!(priority_holder(&runner), Some(P1));
    runner.cast(negate).target_object(offense).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, negate), Zone::Graveyard);
    assert_eq!(zone(&runner, offense), Zone::Exile);
    assert_eq!(plus_counters(&runner, sage), 0);
}

/// M36(c) B destroys Sage in response (Bitter Triumph): Practiced Offense
/// resolves for its legal player target (Momo gets a counter) and nothing
/// gains double strike. CR 608.2b.
#[test]
fn m36c_sage_destroyed_in_response_rest_still_happens() {
    let (mut b, extra) = offense_board(&[
        ("Swamp", Zone::Battlefield),
        ("Swamp", Zone::Battlefield),
        ("Bitter Triumph", Zone::Hand),
        ("Island", Zone::Hand),
    ]);
    let triumph = extra[2];
    let discard = extra[3];
    let (offense, sage) = (b.offense, b.sage);
    let mut commit = b
        .runner
        .cast(offense)
        .target_player(P0)
        .target_object(sage)
        .commit();
    commit.act(GameAction::PassPriority).expect("A passes");
    drop(commit);
    assert_eq!(priority_holder(&b.runner), Some(P1));
    b.runner
        .cast(triumph)
        .target_object(sage)
        .pay_cost_with(&[discard])
        .decline_optional()
        .resolve();
    // Bitter Triumph resolved; Practiced Offense now resolves. The engine
    // still asks A for the keyword although the creature target is gone; the
    // choice then does nothing (CR 608.2b).
    b.runner.advance_until_stack_empty();
    answer_keyword_choice(&mut b.runner, "DoubleStrike");
    settle(&mut b.runner);
    assert_eq!(zone(&b.runner, sage), Zone::Graveyard);
    assert_eq!(plus_counters(&b.runner, b.momo), 1, "Momo gets the counter");
    assert!(!obj(&b.runner, b.momo)
        .keywords
        .contains(&Keyword::DoubleStrike));
    assert_eq!(zone(&b.runner, offense), Zone::Graveyard);
}

/// M36(d) The keyword is chosen as the spell resolves, not on casting: no
/// choice prompt appears before the spell is on the stack, and the choice is
/// asked of A during resolution. CR 608.2d (choices made on resolution).
#[test]
fn m36d_keyword_is_chosen_on_resolution() {
    let (mut b, _) = offense_board(&[]);
    let (offense, sage) = (b.offense, b.sage);
    let commit = b
        .runner
        .cast(offense)
        .target_player(P0)
        .target_object(sage)
        .commit();
    drop(commit);
    assert!(
        is_priority(&b.runner),
        "cast completed without a keyword choice"
    );
    assert_eq!(b.runner.state().stack.len(), 1);
    // Pass until the spell starts resolving.
    b.runner.pass_holding_team().expect("A passes");
    b.runner.pass_holding_team().expect("B passes");
    match &b.runner.state().waiting_for {
        WaitingFor::ChooseOneOfBranch { player, .. } => assert_eq!(*player, P0),
        other => panic!("expected the keyword choice on resolution, got {other:?}"),
    }
    answer_keyword_choice(&mut b.runner, "Lifelink");
    settle(&mut b.runner);
    assert!(obj(&b.runner, sage).keywords.contains(&Keyword::Lifelink));
    assert!(!obj(&b.runner, sage)
        .keywords
        .contains(&Keyword::DoubleStrike));
}

/// M36(e) The player target may be the opponent and the creature target any
/// creature: B's creatures get the counters and B's Elves gains double
/// strike.
#[test]
fn m36e_targets_can_be_the_opponent() {
    let (mut b, extra) = offense_board(&[(ELVES, Zone::Battlefield)]);
    let elves = extra[0];
    let offense = b.offense;
    b.runner
        .cast(offense)
        .target_player(P1)
        .target_object(elves)
        .commit()
        .stop_at_optional()
        .resolve();
    answer_keyword_choice(&mut b.runner, "DoubleStrike");
    settle(&mut b.runner);
    assert_eq!(plus_counters(&b.runner, elves), 1);
    assert_eq!(plus_counters(&b.runner, b.sage), 0);
    assert!(obj(&b.runner, elves)
        .keywords
        .contains(&Keyword::DoubleStrike));
}

// ---------------------------------------------------------------------------
// M37 Daydream and Nurturing Pixie
// ---------------------------------------------------------------------------

/// M37(a) Daydream on a tapped Sage with two stun counters: it returns as a
/// new object, untapped, without stun counters, with one +1/+1 counter (3/4)
/// and summoning sick; Momo triggers. CR 400.7, Daydream ruling 2026-03-20,
/// CR 122.6 (the counter is put on as it enters).
#[test]
fn m37a_daydream_resets_a_stunned_sage() {
    let mut s = new_scenario();
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    let sage = add(&mut s, P0, SAGE, Zone::Battlefield);
    s.with_counter(sage, CounterType::Stun, 2);
    add(&mut s, P0, "Plains", Zone::Battlefield);
    let daydream = add(&mut s, P0, DAYDREAM, Zone::Hand);
    let mut runner = build(s);
    runner.state_mut().objects.get_mut(&sage).unwrap().tapped = true;

    runner.cast(daydream).target_object(sage).resolve();
    settle(&mut runner);
    let sages = on_battlefield(&runner, SAGE);
    assert_eq!(sages.len(), 1);
    let new_sage = sages[0];
    let o = obj(&runner, new_sage);
    assert!(!o.tapped, "returns untapped");
    assert_eq!(o.counters.get(&CounterType::Stun).copied().unwrap_or(0), 0);
    assert_eq!(plus_counters(&runner, new_sage), 1);
    assert_eq!(pt(&runner, new_sage), (3, 4));
    assert!(o.summoning_sick, "a new object is summoning sick");
    assert_eq!(pt(&runner, momo), (2, 2), "Momo saw a flyer enter");
}

/// M37(b) Guiding Hydra with three counters: Daydream returns it with X=0 plus
/// Daydream's counter: one counter, 2/1, it survives. CR 400.7, CR 107.3
/// (X is 0 for an object not cast with X).
#[test]
fn m37b_daydream_on_guiding_hydra_leaves_one_counter() {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    let hydra = add(&mut s, P0, HYDRA, Zone::Battlefield);
    add(&mut s, P0, "Plains", Zone::Battlefield);
    let daydream = add(&mut s, P0, DAYDREAM, Zone::Hand);
    let mut runner = build(s);
    runner
        .state_mut()
        .objects
        .get_mut(&hydra)
        .unwrap()
        .counters
        .insert(CounterType::Plus1Plus1, 3);
    engine::game::layers::evaluate_layers(runner.state_mut());
    assert_eq!(pt(&runner, hydra), (4, 3), "reach: 4/3 with three counters");

    runner.cast(daydream).target_object(hydra).resolve();
    settle(&mut runner);
    let hydras = on_battlefield(&runner, HYDRA);
    assert_eq!(hydras.len(), 1, "the Hydra survives");
    assert_eq!(plus_counters(&runner, hydras[0]), 1);
    assert_eq!(pt(&runner, hydras[0]), (2, 1));
}

/// Momo board where A makes a Sage token: Pixie (declining its target) is the
/// first spell, then Sage is copied. Returns (runner, original sage, token).
fn board_with_sage_token(extra_hand: &[&str]) -> (GameRunner, ObjectId, ObjectId, Vec<ObjectId>) {
    board_with_sage_token_on(extra_hand, &[], 5)
}

fn board_with_sage_token_on(
    extra_hand: &[&str],
    extra_battlefield: &[&str],
    plains: usize,
) -> (GameRunner, ObjectId, ObjectId, Vec<ObjectId>) {
    let mut s = new_scenario();
    add(&mut s, P0, MOMO, Zone::Battlefield);
    add_n(&mut s, P0, "Plains", Zone::Battlefield, plains);
    for name in extra_battlefield {
        add(&mut s, P0, name, Zone::Battlefield);
    }
    let pixie = add(&mut s, P0, PIXIE, Zone::Hand);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    let extra: Vec<ObjectId> = extra_hand
        .iter()
        .map(|name| add(&mut s, P0, name, Zone::Hand))
        .collect();
    let mut runner = build(s);
    runner.cast(pixie).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, pixie), Zone::Battlefield);
    runner.cast(sage).resolve();
    settle(&mut runner);
    let tokens = sage_tokens(&runner);
    assert_eq!(tokens.len(), 1, "reach: a Sage token exists");
    (runner, sage, tokens[0], extra)
}

/// M37(c) Daydream on a Sage token: it is exiled and ceases to exist; nothing
/// returns. CR 111.7, CR 111.8.
#[test]
fn m37c_daydream_on_a_token_loses_it() {
    let (mut runner, sage, token, extra) = board_with_sage_token(&[DAYDREAM]);
    runner.cast(extra[0]).target_object(token).resolve();
    settle(&mut runner);
    assert_eq!(
        on_battlefield(&runner, SAGE),
        vec![sage],
        "only the card Sage"
    );
    assert!(
        !runner.state().exile.contains(&token),
        "CR 111.7: the token ceased to exist"
    );
}

/// M37(d) Nurturing Pixie returns a Sage token: it ceases to exist in hand;
/// Pixie still gets its counter ("If a permanent was returned this way").
/// CR 111.7.
#[test]
fn m37d_pixie_returning_a_token_still_gets_the_counter() {
    let (mut runner, sage, token, extra) = board_with_sage_token(&[PIXIE]);
    let pixie2 = extra[0];
    runner.cast(pixie2).target_object(token).resolve();
    settle(&mut runner);
    assert_eq!(on_battlefield(&runner, SAGE), vec![sage]);
    assert!(
        !hand(&runner, P0).contains(&token),
        "the token does not stay in hand"
    );
    assert_eq!(plus_counters(&runner, pixie2), 1);
}

/// M37(e) Nurturing Pixie returns A's Seam Rip that was exiling B's
/// Michelangelo: Michelangelo returns under B's control at once and its ETB
/// makes a new Mutagen for B; Pixie gets a counter. Seam Rip rulings
/// 2025-07-25 (new object), CR 610.3 + CR 610.3c ("until" exile returns under
/// its owner's control).
#[test]
fn m37e_pixie_bouncing_seam_rip_returns_michelangelo() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    let rip = add(&mut s, P0, "Seam Rip", Zone::Hand);
    let pixie = add(&mut s, P0, PIXIE, Zone::Hand);
    let mike = add(
        &mut s,
        P1,
        "Michelangelo, Weirdness to 11",
        Zone::Battlefield,
    );
    let mut runner = build(s);

    runner.cast(rip).target_object(mike).resolve();
    settle(&mut runner);
    assert_eq!(
        zone(&runner, mike),
        Zone::Exile,
        "reach: Seam Rip exiled him"
    );
    runner.cast(pixie).target_object(rip).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, rip), Zone::Hand);
    let mikes = on_battlefield(&runner, "Michelangelo, Weirdness to 11");
    assert_eq!(mikes.len(), 1, "Michelangelo is back");
    assert_eq!(obj(&runner, mikes[0]).controller, P1);
    let mutagens: Vec<ObjectId> = on_battlefield(&runner, "Mutagen");
    assert_eq!(mutagens.len(), 1, "his ETB made a Mutagen");
    assert_eq!(obj(&runner, mutagens[0]).controller, P1);
    assert_eq!(plus_counters(&runner, pixie), 1);
}

/// M37(f) Daydream cast with flashback ({2}{W}) is exiled afterwards.
/// CR 702.34a.
#[test]
fn m37f_flashback_daydream_is_exiled() {
    let mut s = new_scenario();
    let sage = add(&mut s, P0, SAGE, Zone::Battlefield);
    let lands = add_n(&mut s, P0, "Plains", Zone::Battlefield, 3);
    let daydream = add(&mut s, P0, DAYDREAM, Zone::Graveyard);
    let mut runner = build(s);

    runner.cast(daydream).target_object(sage).resolve();
    settle(&mut runner);
    assert_eq!(untapped(&runner, &lands), 0);
    assert_eq!(zone(&runner, daydream), Zone::Exile);
    let sages = on_battlefield(&runner, SAGE);
    assert_eq!(plus_counters(&runner, sages[0]), 1);
}

// ---------------------------------------------------------------------------
// Ability lookup
// ---------------------------------------------------------------------------

/// Index of `id`'s first activated ability whose effect/cost debug text
/// contains `needle` (used to find e.g. Ba Sing Se's earthbend ability).
fn ability_index(runner: &GameRunner, id: ObjectId, needle: &str) -> usize {
    let o = obj(runner, id);
    o.abilities
        .iter()
        .position(|a| format!("{a:?}").contains(needle))
        .unwrap_or_else(|| {
            panic!(
                "{} has no ability mentioning {needle}: {:#?}",
                o.name, o.abilities
            )
        })
}

fn play_land(runner: &mut GameRunner, land: ObjectId) {
    let card_id = obj(runner, land).card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: land,
            card_id,
        })
        .expect("play the land");
}

/// B earthbends `forest` with Ba Sing Se (mana from `payers`), on B's turn.
fn earthbend_with_ba_sing_se(runner: &mut GameRunner, ba_sing_se: ObjectId, forest: ObjectId) {
    let idx = ability_index(runner, ba_sing_se, "Earthbend");
    runner
        .activate(ba_sing_se, idx)
        .target_object(forest)
        .resolve();
    settle(runner);
    let f = obj(runner, forest);
    assert!(
        f.card_types
            .core_types
            .contains(&engine::types::card_type::CoreType::Creature),
        "reach: the Forest is an earthbent creature"
    );
    assert_eq!(plus_counters(runner, forest), 2);
}

fn is_creature(runner: &GameRunner, id: ObjectId) -> bool {
    obj(runner, id)
        .card_types
        .core_types
        .contains(&engine::types::card_type::CoreType::Creature)
}

/// The lands `player` controls on the battlefield.
fn lands_of(runner: &GameRunner, player: PlayerId) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let o = obj(runner, *id);
            o.controller == player
                && o.card_types
                    .core_types
                    .contains(&engine::types::card_type::CoreType::Land)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// M38 Avatar's Wrath
// ---------------------------------------------------------------------------

const WRATH: &str = "Avatar's Wrath";
const MOSSBORN: &str = "Mossborn Hydra";
const NURSERY: &str = "Sapling Nursery";

struct WrathBoard {
    runner: GameRunner,
    riddler: ObjectId,
    momo: ObjectId,
    plains: Vec<ObjectId>,
    elves: ObjectId,
    mossborn: ObjectId,
    treefolk: ObjectId,
    bent_forest: ObjectId,
    wrath: ObjectId,
}

/// M38 board. B's turn first: B plays a Forest (Sapling Nursery makes a real
/// Treefolk token) and earthbends a Forest with Ba Sing Se. Then A's turn:
/// A casts Avatar's Wrath choosing Quantum Riddler.
fn wrath_board() -> WrathBoard {
    let mut s = new_scenario();
    let riddler = add(&mut s, P0, RIDDLER, Zone::Battlefield);
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    let plains = add_n(&mut s, P0, "Plains", Zone::Battlefield, 6);
    let wrath = add(&mut s, P0, WRATH, Zone::Hand);
    let elves = add(&mut s, P1, ELVES, Zone::Battlefield);
    let mossborn = add(&mut s, P1, MOSSBORN, Zone::Battlefield);
    let forests = add_n(&mut s, P1, "Forest", Zone::Battlefield, 3);
    let ba_sing_se = add(&mut s, P1, "Ba Sing Se", Zone::Battlefield);
    add(&mut s, P1, NURSERY, Zone::Battlefield);
    let forest_in_hand = add(&mut s, P1, "Forest", Zone::Hand);
    library_top_first(&mut s, P0, &["Plains", "Plains", "Plains", "Plains"]);
    library_top_first(&mut s, P1, &["Forest", "Forest", "Forest", "Forest"]);
    let mut runner = build(s);
    set_turn(&mut runner, P1, Phase::PreCombatMain, P1);

    play_land(&mut runner, forest_in_hand);
    settle(&mut runner);
    let treefolks = on_battlefield(&runner, "Treefolk");
    assert_eq!(treefolks.len(), 1, "reach: landfall made a Treefolk");
    earthbend_with_ba_sing_se(&mut runner, ba_sing_se, forests[0]);
    runner
        .state_mut()
        .objects
        .get_mut(&mossborn)
        .unwrap()
        .counters
        .insert(CounterType::Plus1Plus1, 4);

    advance_to_next_main_of(&mut runner, P0);
    assert!(
        is_creature(&runner, forests[0]),
        "still earthbent on A's turn"
    );
    runner.cast(wrath).target_object(riddler).resolve();
    settle(&mut runner);
    WrathBoard {
        runner,
        riddler,
        momo,
        plains,
        elves,
        mossborn,
        treefolk: treefolks[0],
        bent_forest: forests[0],
        wrath,
    }
}

/// M38 main: Avatar's Wrath keeps the chosen Riddler, airbends everything
/// else (tokens cease to exist, the earthbent Forest comes back tapped as a
/// plain land and Sapling Nursery makes a new Treefolk), and exiles itself.
/// CR 701.65a (airbend), CR 701.66a (earthbend returns it tapped), CR 111.7,
/// Avatar's Wrath rulings 2025-10-02.
#[test]
fn m38_avatars_wrath_airbends_all_other_creatures() {
    let b = wrath_board();
    let r = &b.runner;
    assert_eq!(
        zone(r, b.riddler),
        Zone::Battlefield,
        "the chosen creature stays"
    );
    for id in [b.momo, b.elves, b.mossborn] {
        assert_eq!(zone(r, id), Zone::Exile, "{} airbent", obj(r, id).name);
    }
    assert!(
        !r.state().battlefield.contains(&b.treefolk) && !r.state().exile.contains(&b.treefolk),
        "the old Treefolk token ceased to exist"
    );
    assert_eq!(
        zone(r, b.wrath),
        Zone::Exile,
        "Avatar's Wrath exiles itself"
    );
    let forest = on_battlefield(r, "Forest")
        .into_iter()
        .find(|id| obj(r, *id).card_id == obj(r, b.bent_forest).card_id)
        .expect("the earthbent Forest returned");
    assert!(obj(r, forest).tapped, "returns tapped");
    assert!(!is_creature(r, forest), "a plain land again");
    assert_eq!(plus_counters(r, forest), 0);
    let treefolks = on_battlefield(r, "Treefolk");
    assert_eq!(treefolks.len(), 1, "Sapling Nursery made a new Treefolk");
    assert_ne!(treefolks[0], b.treefolk);
}

/// M38 main continued: A casts Momo from exile for {2} (Momo is a Lemur: no
/// reduction for itself). CR 701.65a.
#[test]
fn m38_momo_recast_from_exile_for_two() {
    let mut b = wrath_board();
    assert_eq!(untapped(&b.runner, &b.plains), 2, "reach: Wrath took four");
    assert!(can_cast_object_now(b.runner.state(), P0, b.momo));
    let momo = b.momo;
    b.runner.cast(momo).resolve();
    settle(&mut b.runner);
    assert_eq!(on_battlefield(&b.runner, MOMO).len(), 1);
    assert_eq!(untapped(&b.runner, &b.plains), 0, "paid {{2}}");
}

/// M38(b) On B's next turn B can't cast Elves or the Hydra from exile
/// ("Until your next turn, your opponents can't cast spells from anywhere
/// other than their hands").
#[test]
fn m38b_lock_stops_b_casting_from_exile() {
    let mut b = wrath_board();
    advance_to_next_main_of(&mut b.runner, P1);
    for id in [b.elves, b.mossborn] {
        assert_eq!(zone(&b.runner, id), Zone::Exile);
        assert_cast_rejected(&mut b.runner, P1, id, "cast from exile during the lock");
    }
}

/// M38(c) After A's next turn has begun the lock is over: on B's following
/// turn Elves is castable from exile for {2}, and the Hydra cast for {2}
/// enters with its one counter. The land counts tell {2} apart from the mana
/// costs ({G}, {2}{G}). CR 701.65a.
#[test]
fn m38c_after_the_lock_b_recasts_for_two() {
    let mut b = wrath_board();
    advance_to_next_main_of(&mut b.runner, P1);
    advance_to_next_main_of(&mut b.runner, P0);
    advance_to_next_main_of(&mut b.runner, P1);
    let (elves, mossborn) = (b.elves, b.mossborn);
    let lands = lands_of(&b.runner, P1);
    assert_eq!(
        untapped(&b.runner, &lands),
        lands.len(),
        "B's lands untapped"
    );
    let tapped = |runner: &GameRunner| lands.len() - untapped(runner, &lands);
    assert!(can_cast_object_now(b.runner.state(), P1, elves));
    b.runner.cast(elves).resolve();
    settle(&mut b.runner);
    assert_eq!(zone(&b.runner, elves), Zone::Battlefield);
    assert_eq!(tapped(&b.runner), 2, "Elves cost {{2}}, not {{G}}");
    b.runner.cast(mossborn).resolve();
    settle(&mut b.runner);
    assert_eq!(tapped(&b.runner), 4, "the Hydra cost {{2}}, not {{2}}{{G}}");
    let hydras = on_battlefield(&b.runner, MOSSBORN);
    assert_eq!(hydras.len(), 1);
    assert_eq!(plus_counters(&b.runner, hydras[0]), 1);
}

/// M38(d) Wrath choosing Momo airbends A's Sage; with Momo out, A casts Sage
/// from exile for {1} (CR 118.9d: Momo reduces the airbend cost {2}) and,
/// because Avatar's Wrath was cast this turn, Sage's trigger copies it.
#[test]
fn m38d_airbent_sage_recast_for_one_and_copied() {
    let mut s = new_scenario();
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    let sage = add(&mut s, P0, SAGE, Zone::Battlefield);
    let plains = add_n(&mut s, P0, "Plains", Zone::Battlefield, 5);
    let wrath = add(&mut s, P0, WRATH, Zone::Hand);
    let mut runner = build(s);

    runner.cast(wrath).target_object(momo).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, sage), Zone::Exile);
    assert_eq!(untapped(&runner, &plains), 1);
    assert!(
        can_cast_object_now(runner.state(), P0, sage),
        "{{1}} for Sage"
    );
    runner.cast(sage).resolve();
    settle(&mut runner);
    assert_eq!(
        on_battlefield(&runner, SAGE).len(),
        2,
        "Sage and its token copy"
    );
    assert_eq!(sage_tokens(&runner).len(), 1);
    assert_eq!(untapped(&runner, &plains), 0);
    assert_eq!(pt(&runner, momo), (3, 3));
}

/// M38(e) A Guiding Hydra cast from exile for {2} has X=0 and dies.
/// Avatar's Wrath ruling 2025-10-02 (X must be 0), CR 704.5f.
#[test]
fn m38e_guiding_hydra_from_exile_has_x_zero() {
    let mut s = new_scenario();
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    let hydra = add(&mut s, P0, HYDRA, Zone::Battlefield);
    s.with_counter(hydra, CounterType::Plus1Plus1, 2);
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 6);
    let wrath = add(&mut s, P0, WRATH, Zone::Hand);
    let mut runner = build(s);

    runner.cast(wrath).target_object(momo).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, hydra), Zone::Exile);
    assert!(can_cast_object_now(runner.state(), P0, hydra));
    runner.cast(hydra).x(0).resolve();
    settle(&mut runner);
    assert!(on_battlefield(&runner, HYDRA).is_empty(), "1/0 Hydra died");
    assert!(
        graveyard(&runner, P0).contains(&hydra),
        "the Hydra is in A's graveyard"
    );
}

/// M38 (zero targets) Avatar's Wrath cast choosing no creature ("up to one")
/// must still airbend every creature. CR 601.2c (a variable number of targets,
/// zero allowed), CR 608.2c (the instructions are followed in order), Avatar's
/// Wrath text.
#[test]
fn m38_wrath_with_no_target_airbends_every_creature() {
    let mut s = new_scenario();
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 4);
    let wrath = add(&mut s, P0, WRATH, Zone::Hand);
    let elves = add(&mut s, P1, ELVES, Zone::Battlefield);
    let mut runner = build(s);

    runner.cast(wrath).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, wrath), Zone::Exile, "reach: Wrath resolved");
    assert_eq!(zone(&runner, momo), Zone::Exile, "A's Momo airbent");
    assert_eq!(zone(&runner, elves), Zone::Exile, "B's Elves airbent");
}

/// M38(f) During the lock B can't cast a warped card from exile or flash
/// back a spell; once A's next turn has begun, both are castable again.
#[test]
fn m38f_lock_stops_warp_and_flashback_casts() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 4);
    let wrath = add(&mut s, P0, WRATH, Zone::Hand);
    add_n(&mut s, P1, "Plains", Zone::Battlefield, 5);
    let shepherd = add(&mut s, P1, "Starfield Shepherd", Zone::Hand);
    let offense = add(&mut s, P1, OFFENSE, Zone::Graveyard);
    let elves = add(&mut s, P1, ELVES, Zone::Battlefield);
    library_top_first(&mut s, P0, &["Plains", "Plains", "Plains", "Plains"]);
    library_top_first(&mut s, P1, &["Island", "Island", "Island", "Island"]);
    let mut runner = build(s);
    set_turn(&mut runner, P1, Phase::PreCombatMain, P1);

    runner
        .cast(shepherd)
        .alternative_cast(AlternativeCastDecision::Alternative)
        .search_none()
        .resolve();
    settle(&mut runner);
    advance_through_end_step(&mut runner);
    assert_eq!(
        zone(&runner, shepherd),
        Zone::Exile,
        "reach: warp exiled it"
    );

    advance_to_next_main_of(&mut runner, P0);
    runner.cast(wrath).target_object(elves).resolve();
    settle(&mut runner);
    advance_to_next_main_of(&mut runner, P1);
    assert_cast_rejected(
        &mut runner,
        P1,
        shepherd,
        "warped card from exile during the lock",
    );
    assert_cast_rejected(&mut runner, P1, offense, "flashback during the lock");

    advance_to_next_main_of(&mut runner, P0);
    advance_to_next_main_of(&mut runner, P1);
    assert!(
        can_cast_object_now(runner.state(), P1, offense),
        "reach: flashback is castable after the lock"
    );
    assert!(
        can_cast_object_now(runner.state(), P1, shepherd),
        "reach: the warped card is castable after the lock"
    );
}

const CULTIVATOR: &str = "Carnivorous Cultivator";

fn is_prepared(runner: &GameRunner, id: ObjectId) -> bool {
    obj(runner, id).prepared.is_some()
}

/// The copy of `source`'s prepare spell waiting in exile (CR 722.3c).
fn prepared_copies(runner: &GameRunner, source: ObjectId) -> Vec<ObjectId> {
    runner
        .state()
        .exile
        .iter()
        .copied()
        .filter(|id| obj(runner, *id).prepared_copy_source == Some(source))
        .collect()
}

/// Whether the engine offers casting `source`'s prepared copy right now.
fn prepared_copy_offered(runner: &GameRunner, source: ObjectId) -> bool {
    legal_actions_full(runner.state())
        .0
        .iter()
        .any(|a| matches!(a, GameAction::CastPreparedCopy { source: s } if *s == source))
}

/// M38(f) The lock also stops the prepared copy of Enroot. B's Carnivorous
/// Cultivator enters prepared, so a copy of Enroot waits in exile and B may
/// cast it from there (CR 722.3a, CR 722.3c). A's Avatar's Wrath chooses the
/// Cultivator, so it stays prepared. On B's next turn the copy is not offered
/// and CastPreparedCopy is refused with nothing changed ("can't cast spells
/// from anywhere other than their hands"; CR 101.2). Once A's next turn has
/// begun, B casts it and the Cultivator becomes unprepared.
#[test]
fn m38f_lock_stops_casting_the_prepared_enroot_copy() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 4);
    let wrath = add(&mut s, P0, WRATH, Zone::Hand);
    let forests = add_n(&mut s, P1, "Forest", Zone::Battlefield, 3);
    let card = add(&mut s, P1, CULTIVATOR, Zone::Hand);
    library_top_first(&mut s, P0, &["Plains", "Plains", "Plains", "Plains"]);
    library_top_first(&mut s, P1, &["Forest", "Forest", "Forest", "Forest"]);
    let mut runner = build(s);
    set_turn(&mut runner, P1, Phase::PreCombatMain, P1);

    runner.cast(card).resolve();
    settle(&mut runner);
    let cultivators = on_battlefield(&runner, CULTIVATOR);
    assert_eq!(cultivators.len(), 1);
    let cultivator = cultivators[0];
    assert!(is_prepared(&runner, cultivator), "enters prepared");
    let copies = prepared_copies(&runner, cultivator);
    assert_eq!(copies.len(), 1, "a copy of Enroot in exile");
    assert!(
        prepared_copy_offered(&runner, cultivator),
        "reach: Enroot is offered before the Wrath"
    );

    advance_to_next_main_of(&mut runner, P0);
    runner.cast(wrath).target_object(cultivator).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, wrath), Zone::Exile, "reach: Wrath resolved");
    assert_eq!(
        zone(&runner, cultivator),
        Zone::Battlefield,
        "the chosen creature stays"
    );
    assert!(is_prepared(&runner, cultivator));

    advance_to_next_main_of(&mut runner, P1);
    assert_eq!(untapped(&runner, &forests), 3, "B has {{G}} for Enroot");
    assert!(
        !prepared_copy_offered(&runner, cultivator),
        "the lock: Enroot is not offered"
    );
    let result = runner.act(GameAction::CastPreparedCopy { source: cultivator });
    assert!(
        result.is_err(),
        "the lock: CastPreparedCopy must be refused, engine went to {:?}",
        runner.state().waiting_for
    );
    assert!(runner.state().stack.is_empty(), "nothing was cast");
    assert!(is_prepared(&runner, cultivator), "still prepared");
    assert_eq!(
        prepared_copies(&runner, cultivator),
        copies,
        "the copy is still in exile"
    );
    assert_eq!(untapped(&runner, &forests), 3, "nothing was paid");

    advance_to_next_main_of(&mut runner, P0);
    advance_to_next_main_of(&mut runner, P1);
    assert!(
        prepared_copy_offered(&runner, cultivator),
        "reach: Enroot is offered after the lock"
    );
    runner
        .act(GameAction::CastPreparedCopy { source: cultivator })
        .expect("reach: B casts Enroot after the lock");
    assert!(
        !is_prepared(&runner, cultivator),
        "CR 722.3c: unprepared as Enroot is cast"
    );
    runner.advance_until_stack_empty();
    match runner.state().waiting_for.clone() {
        WaitingFor::SearchChoice { cards, .. } => {
            assert!(!cards.is_empty(), "Enroot finds a land card");
            runner
                .act(GameAction::SelectCards {
                    cards: vec![cards[0]],
                })
                .expect("choose a land card");
        }
        other => panic!("expected Enroot's library search, got {other:?}"),
    }
    settle(&mut runner);
    let forests_in_graveyard = graveyard(&runner, P1)
        .into_iter()
        .filter(|id| obj(&runner, *id).name == "Forest")
        .count();
    assert_eq!(
        forests_in_graveyard, 1,
        "Enroot put a Forest into the graveyard"
    );
}

// ---------------------------------------------------------------------------
// Generic activation driver
// ---------------------------------------------------------------------------

/// Activate `source`'s ability `index`, answering targets from `targets`,
/// object costs from `pay` and mana colors with the first option. Leaves a
/// non-mana ability on the stack. Errors if the engine refuses any step.
fn try_activate(
    runner: &mut GameRunner,
    source: ObjectId,
    index: usize,
    targets: &[ObjectId],
    pay: &[ObjectId],
) -> Result<(), engine::game::engine::EngineError> {
    use engine::types::ability::TargetRef;
    runner.act(GameAction::ActivateAbility {
        source_id: source,
        ability_index: index,
        payment_mode: CastPaymentMode::Auto,
    })?;
    let mut targets: Vec<ObjectId> = targets.to_vec();
    for _ in 0..12 {
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } => return Ok(()),
            WaitingFor::TargetSelection {
                target_slots,
                selection,
                ..
            } => {
                let slot = &target_slots[selection.current_slot];
                let pick = targets
                    .iter()
                    .position(|t| slot.legal_targets.contains(&TargetRef::Object(*t)));
                let target = pick.map(|i| TargetRef::Object(targets.remove(i)));
                runner.act(GameAction::ChooseTarget { target })?;
            }
            WaitingFor::PayCost { choices, count, .. } => {
                let cards: Vec<ObjectId> = pay
                    .iter()
                    .copied()
                    .filter(|c| choices.contains(c))
                    .take(count)
                    .collect();
                runner.act(GameAction::SelectCards { cards })?;
            }
            WaitingFor::ChooseManaColor { choice, .. } => {
                let color = match choice {
                    engine::types::game_state::ManaChoicePrompt::SingleColor { options } => {
                        options[0]
                    }
                    other => panic!("unexpected mana prompt {other:?}"),
                };
                runner.act(GameAction::ChooseManaColor {
                    choice: ManaChoice::SingleColor(color),
                    count: 1,
                })?;
            }
            WaitingFor::ManaPayment { .. } => {
                runner.act(GameAction::PassPriority)?;
            }
            other => panic!("unexpected prompt while activating: {other:?}"),
        }
    }
    panic!("activation did not finish");
}

/// The engine must refuse to activate `source`'s ability `index`; nothing
/// changes (tapped state, mana pool, stack).
fn assert_activation_rejected(runner: &mut GameRunner, source: ObjectId, index: usize, why: &str) {
    let tapped_before = obj(runner, source).tapped;
    let pool_before = pool(runner, P0) + pool(runner, P1);
    let stack_before = runner.state().stack.len();
    assert!(
        !activation_offered(runner, source, index),
        "{why}: the activation must not be offered"
    );
    let r = runner.act(GameAction::ActivateAbility {
        source_id: source,
        ability_index: index,
        payment_mode: CastPaymentMode::Auto,
    });
    assert!(
        r.is_err(),
        "{why}: ActivateAbility must be refused, engine went to {:?}",
        runner.state().waiting_for
    );
    assert_eq!(
        obj(runner, source).tapped,
        tapped_before,
        "{why}: not tapped"
    );
    assert_eq!(
        pool(runner, P0) + pool(runner, P1),
        pool_before,
        "{why}: no mana"
    );
    assert_eq!(
        runner.state().stack.len(),
        stack_before,
        "{why}: nothing on the stack"
    );
}

/// Whether the engine offers `source`'s ability `index` (for a land's mana
/// ability, any TapLandForMana row of that land counts).
fn activation_offered(runner: &GameRunner, source: ObjectId, index: usize) -> bool {
    let is_mana = obj(runner, source)
        .abilities
        .get(index)
        .is_some_and(engine::game::mana_abilities::is_mana_ability);
    legal_actions_full(runner.state())
        .2
        .get(&source)
        .into_iter()
        .flatten()
        .any(|a| match a {
            GameAction::ActivateAbility { ability_index, .. } => *ability_index == index,
            GameAction::TapLandForMana { .. } => is_mana,
            _ => false,
        })
}

/// M47 reach guard / assertion pair: without Clarion Conqueror the ability is
/// offered; with it, it is refused.
fn check_stopped(
    runner: &mut GameRunner,
    with_conqueror: bool,
    source: ObjectId,
    index: usize,
    why: &str,
) {
    if with_conqueror {
        assert_activation_rejected(runner, source, index, why);
    } else {
        assert!(
            activation_offered(runner, source, index),
            "reach guard: without Clarion Conqueror {why} is offered"
        );
    }
}

fn graveyard(runner: &GameRunner, player: PlayerId) -> Vec<ObjectId> {
    runner.state().players[player.0 as usize]
        .graveyard
        .iter()
        .copied()
        .collect()
}

// ---------------------------------------------------------------------------
// M39 Rest in Peace
// ---------------------------------------------------------------------------

const RIP: &str = "Rest in Peace";

/// Board with A's Rest in Peace already on the battlefield and Get Lost in
/// hand (two Plains), plus B's `b_cards` on the battlefield.
fn rip_board(b_cards: &[&str]) -> (GameRunner, ObjectId, Vec<ObjectId>) {
    let mut s = new_scenario();
    add(&mut s, P0, RIP, Zone::Battlefield);
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    let get_lost = add(&mut s, P0, "Get Lost", Zone::Hand);
    let bs: Vec<ObjectId> = b_cards
        .iter()
        .map(|n| add(&mut s, P1, n, Zone::Battlefield))
        .collect();
    (build(s), get_lost, bs)
}

/// M39(a) Rest in Peace's ETB exiles both graveyards. Rest in Peace text.
#[test]
fn m39a_rest_in_peace_exiles_all_graveyards() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    let rip = add(&mut s, P0, RIP, Zone::Hand);
    let mine = add(&mut s, P0, "Opt", Zone::Graveyard);
    let theirs = add(&mut s, P1, ELVES, Zone::Graveyard);
    let mut runner = build(s);

    runner.cast(rip).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, rip), Zone::Battlefield);
    assert_eq!(zone(&runner, mine), Zone::Exile);
    assert_eq!(zone(&runner, theirs), Zone::Exile);
    assert!(graveyard(&runner, P0).is_empty() && graveyard(&runner, P1).is_empty());
}

/// M39(b) B's Enduring Curiosity destroyed under Rest in Peace is exiled and
/// does not return (it never died). CR 614.6, CR 603.2g, CR 700.4.
#[test]
fn m39b_enduring_curiosity_is_exiled_and_stays() {
    let (mut runner, get_lost, bs) = rip_board(&["Enduring Curiosity"]);
    let cat = bs[0];
    runner.cast(get_lost).target_object(cat).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, cat), Zone::Exile);
    assert!(on_battlefield(&runner, "Enduring Curiosity").is_empty());
    assert_eq!(
        on_battlefield(&runner, "Map").len(),
        2,
        "reach: Get Lost resolved"
    );
}

/// M39(c) B's earthbent Forest destroyed under Rest in Peace: it is exiled
/// instead, and earthbend's "dies or is put into exile" trigger returns it
/// tapped. CR 701.66a, CR 614.6.
#[test]
fn m39c_earthbent_forest_exiled_by_rest_in_peace_returns_tapped() {
    let mut s = new_scenario();
    add(&mut s, P0, RIP, Zone::Battlefield);
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    let get_lost = add(&mut s, P0, "Get Lost", Zone::Hand);
    let forests = add_n(&mut s, P1, "Forest", Zone::Battlefield, 4);
    let ba = add(&mut s, P1, "Ba Sing Se", Zone::Battlefield);
    library_top_first(&mut s, P0, &["Plains", "Plains"]);
    library_top_first(&mut s, P1, &["Forest", "Forest"]);
    let mut runner = build(s);
    set_turn(&mut runner, P1, Phase::PreCombatMain, P1);
    earthbend_with_ba_sing_se(&mut runner, ba, forests[0]);
    advance_to_next_main_of(&mut runner, P0);

    runner.cast(get_lost).target_object(forests[0]).resolve();
    settle(&mut runner);
    let card = obj(&runner, forests[0]).card_id;
    let back: Vec<ObjectId> = on_battlefield(&runner, "Forest")
        .into_iter()
        .filter(|id| obj(&runner, *id).card_id == card)
        .collect();
    assert_eq!(back.len(), 1, "the Forest returned");
    assert!(obj(&runner, back[0]).tapped);
    assert!(!is_creature(&runner, back[0]));
    assert!(graveyard(&runner, P1).is_empty());
}

/// M39(d) Ambitious Augmenter with two counters is exiled: it didn't die, so
/// no Fractal token. CR 700.4, CR 603.2g.
#[test]
fn m39d_augmenter_makes_no_fractal() {
    let (mut runner, get_lost, bs) = rip_board(&["Ambitious Augmenter"]);
    let aug = bs[0];
    runner
        .state_mut()
        .objects
        .get_mut(&aug)
        .unwrap()
        .counters
        .insert(CounterType::Plus1Plus1, 2);
    runner.cast(get_lost).target_object(aug).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, aug), Zone::Exile);
    assert!(on_battlefield(&runner, "Fractal").is_empty());
}

/// M39(e) Sphinx of False Conclusions is exiled: no token copy (I11).
#[test]
fn m39e_sphinx_makes_no_token_copy() {
    let (mut runner, get_lost, bs) = rip_board(&["Sphinx of False Conclusions"]);
    let sphinx = bs[0];
    runner.cast(get_lost).target_object(sphinx).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, sphinx), Zone::Exile);
    assert!(on_battlefield(&runner, "Sphinx of False Conclusions").is_empty());
}

/// M39(f) Superior Spider-Man under Rest in Peace. A's Get Lost destroys a
/// creature (B's Sage of the Skies, which has no enters ability, so the copy
/// in the control run adds no prompts). Rest in Peace exiles it instead
/// (CR 614.6), so no graveyard holds a creature card: Spider-Man is not
/// offered a copy and enters as himself, a 4/4 without flying. Control run
/// without Rest in Peace: the Sage card is in the graveyard, the Mind Swap
/// copy is offered with it as a choice, and Spider-Man enters as a copy of it
/// (flying). CR 614.1c, CR 707.9.
#[test]
fn m39f_spider_man_enters_as_himself() {
    for with_rip in [true, false] {
        let mut s = new_scenario();
        if with_rip {
            add(&mut s, P0, RIP, Zone::Battlefield);
        }
        add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
        let get_lost = add(&mut s, P0, "Get Lost", Zone::Hand);
        let sage = add(&mut s, P1, SAGE, Zone::Battlefield);
        add_n(&mut s, P1, "Island", Zone::Battlefield, 2);
        add_n(&mut s, P1, "Swamp", Zone::Battlefield, 2);
        let spidey = add(&mut s, P1, "Superior Spider-Man", Zone::Hand);
        let mut runner = build(s);

        runner.cast(get_lost).target_object(sage).resolve();
        settle(&mut runner);
        let expected = if with_rip {
            Zone::Exile
        } else {
            Zone::Graveyard
        };
        assert_eq!(
            zone(&runner, sage),
            expected,
            "rip={with_rip}: the Sage card"
        );

        set_turn(&mut runner, P1, Phase::PreCombatMain, P1);
        let outcome = runner.cast(spidey).resolve();
        if with_rip {
            assert!(
                matches!(outcome.final_waiting_for(), WaitingFor::Priority { .. }),
                "nothing to copy, so no Mind Swap prompt, got {:?}",
                outcome.final_waiting_for()
            );
        } else {
            assert!(
                matches!(
                    outcome.final_waiting_for(),
                    WaitingFor::ReplacementChoice { .. }
                ),
                "control: the Mind Swap copy is offered, got {:?}",
                outcome.final_waiting_for()
            );
            let mut sage_offered = false;
            for _ in 0..20 {
                match runner.state().waiting_for.clone() {
                    WaitingFor::Priority { .. } if runner.state().stack.is_empty() => break,
                    WaitingFor::Priority { .. } => {
                        runner.pass_holding_team().expect("pass priority");
                    }
                    WaitingFor::ReplacementChoice { candidates, .. } => {
                        let index = candidates
                            .iter()
                            .position(|c| c.description != "Decline")
                            .expect("copy offer");
                        runner
                            .act(GameAction::ChooseReplacement { index })
                            .expect("enter as a copy");
                    }
                    WaitingFor::CopyTargetChoice { valid_targets, .. } => {
                        sage_offered = valid_targets.contains(&sage);
                        assert!(sage_offered, "the Sage card is a choice: {valid_targets:?}");
                        runner
                            .act(GameAction::ChooseTarget {
                                target: Some(TargetRef::Object(sage)),
                            })
                            .expect("copy the Sage card");
                    }
                    other => panic!("unexpected prompt: {other:?}"),
                }
            }
            assert!(sage_offered, "control: the copy choice was asked");
        }
        settle(&mut runner);
        engine::game::layers::evaluate_layers(runner.state_mut());
        assert_eq!(zone(&runner, spidey), Zone::Battlefield);
        assert_eq!(obj(&runner, spidey).name, "Superior Spider-Man");
        assert_eq!(pt(&runner, spidey), (4, 4));
        assert_eq!(
            obj(&runner, spidey).keywords.contains(&Keyword::Flying),
            !with_rip,
            "rip={with_rip}: flying only as a copy of the Sage"
        );
    }
}

/// M39(g) A's own Daydream is exiled on resolution (not the graveyard), so it
/// can't be flashed back. CR 614.6.
#[test]
fn m39g_daydream_is_exiled_and_cannot_flash_back() {
    let mut s = new_scenario();
    add(&mut s, P0, RIP, Zone::Battlefield);
    let sage = add(&mut s, P0, SAGE, Zone::Battlefield);
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 4);
    let daydream = add(&mut s, P0, DAYDREAM, Zone::Hand);
    let mut runner = build(s);

    runner.cast(daydream).target_object(sage).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, daydream), Zone::Exile);
    assert!(!can_cast_object_now(runner.state(), P0, daydream));
}

/// M39(g) A's Curious Farm Animals sacrificed to its own ability is exiled;
/// it didn't die, so A gains no life. CR 700.4, CR 603.2g.
#[test]
fn m39g_farm_animals_exiled_no_life() {
    let mut s = new_scenario();
    add(&mut s, P0, RIP, Zone::Battlefield);
    let animals = add(&mut s, P0, "Curious Farm Animals", Zone::Battlefield);
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    let mut runner = build(s);

    let idx = ability_index(&runner, animals, "Sacrifice");
    try_activate(&mut runner, animals, idx, &[], &[animals]).expect("sacrifice the Animals");
    settle(&mut runner);
    assert_eq!(zone(&runner, animals), Zone::Exile);
    assert_eq!(runner.life(P0), 20, "no dies trigger");
    assert_eq!(on_battlefield(&runner, RIP).len(), 1);
}

/// M39(h) B's Icetill Explorer under Rest in Peace: the sacrificed Fabled
/// Passage and the milled card are exiled, so there is nothing to replay.
#[test]
fn m39h_icetill_explorer_has_nothing_to_replay() {
    let mut s = new_scenario();
    add(&mut s, P0, RIP, Zone::Battlefield);
    add(&mut s, P1, "Icetill Explorer", Zone::Battlefield);
    let passage = add(&mut s, P1, "Fabled Passage", Zone::Battlefield);
    let lib = library_top_first(&mut s, P1, &["Forest", "Forest", "Forest", "Forest"]);
    let mut runner = build(s);
    set_turn(&mut runner, P1, Phase::PreCombatMain, P1);

    runner
        .activate(passage, 0)
        .pay_with(&[passage])
        .search_first_legal()
        .resolve();
    settle(&mut runner);
    assert_eq!(
        zone(&runner, passage),
        Zone::Exile,
        "sacrificed land exiled"
    );
    assert!(
        graveyard(&runner, P1).is_empty(),
        "the milled card was exiled too"
    );
    let exiled_forests = lib
        .iter()
        .filter(|id| zone(&runner, **id) == Zone::Exile)
        .count();
    assert_eq!(exiled_forests, 1, "reach: the landfall mill happened");
    let can_play = legal_actions_full(runner.state())
        .0
        .iter()
        .any(|a| matches!(a, GameAction::PlayLand { object_id, .. } if *object_id == passage));
    assert!(!can_play, "nothing to replay from the graveyard");
}

/// M39(i) Greedy Freebooter destroyed is exiled: no Treasure (its dies
/// trigger never triggers). CR 603.2g.
#[test]
fn m39i_freebooter_makes_no_treasure() {
    let (mut runner, get_lost, bs) = rip_board(&["Greedy Freebooter"]);
    let fb = bs[0];
    runner.cast(get_lost).target_object(fb).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, fb), Zone::Exile);
    assert!(on_battlefield(&runner, "Treasure").is_empty());
}

/// M39(i) A token that would die is exiled and ceases to exist (CR 111.7).
#[test]
fn m39i_token_is_exiled_and_ceases_to_exist() {
    let (mut runner, _sage, token, extra) = board_with_sage_token_on(&["Get Lost"], &[RIP], 6);
    runner.cast(extra[0]).target_object(token).resolve();
    settle(&mut runner);
    assert!(!runner.state().battlefield.contains(&token));
    assert!(!runner.state().exile.contains(&token));
    assert!(graveyard(&runner, P0).is_empty());
    assert_eq!(
        on_battlefield(&runner, "Map").len(),
        2,
        "reach: Get Lost resolved"
    );
}

// ---------------------------------------------------------------------------
// M47 Clarion Conqueror
// ---------------------------------------------------------------------------

const CONQUEROR: &str = "Clarion Conqueror";

fn conqueror_scenario_with(with_conqueror: bool) -> GameScenario {
    let mut s = new_scenario();
    if with_conqueror {
        add(&mut s, P1, CONQUEROR, Zone::Battlefield);
    }
    s
}

fn conqueror_scenario() -> GameScenario {
    conqueror_scenario_with(true)
}

/// M47 Springleaf Drum and Llanowar Elves mana abilities are stopped (each is
/// checked against the same board without Clarion Conqueror).
/// CR 605.1a (mana abilities are activated abilities), Conqueror ruling
/// 2025-04-04.
#[test]
fn m47_drum_and_elves_mana_abilities_are_stopped() {
    for with in [false, true] {
        let mut s = conqueror_scenario_with(with);
        let drum = add(&mut s, P0, DRUM, Zone::Battlefield);
        let elves = add(&mut s, P0, ELVES, Zone::Battlefield);
        add(&mut s, P0, MOMO, Zone::Battlefield);
        let mut runner = build(s);
        check_stopped(&mut runner, with, drum, 0, "Springleaf Drum");
        check_stopped(&mut runner, with, elves, 0, "Llanowar Elves");
    }
}

/// M47 Fountainport (a land) still works: it makes a Treasure; the
/// Treasure's ability is stopped (artifact).
#[test]
fn m47_fountainport_works_but_treasure_is_stopped() {
    for with in [false, true] {
        let mut s = conqueror_scenario_with(with);
        let port = add(&mut s, P0, "Fountainport", Zone::Battlefield);
        add_n(&mut s, P0, "Plains", Zone::Battlefield, 4);
        let mut runner = build(s);

        let idx = ability_index(&runner, port, "Treasure");
        try_activate(&mut runner, port, idx, &[], &[]).expect("Fountainport is a land");
        settle(&mut runner);
        let treasures = on_battlefield(&runner, "Treasure");
        assert_eq!(treasures.len(), 1, "Fountainport made a Treasure");
        check_stopped(&mut runner, with, treasures[0], 0, "Treasure");
    }
}

/// M47 Map and Mutagen token abilities are stopped (artifacts).
#[test]
fn m47_map_and_mutagen_are_stopped() {
    for with in [false, true] {
        let mut s = conqueror_scenario_with(with);
        let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
        add_n(&mut s, P0, "Plains", Zone::Battlefield, 3);
        add_n(&mut s, P0, "Forest", Zone::Battlefield, 3);
        let get_lost = add(&mut s, P0, "Get Lost", Zone::Hand);
        let mike = add(&mut s, P0, "Michelangelo, Weirdness to 11", Zone::Hand);
        let mut runner = build(s);

        runner.cast(get_lost).target_object(momo).resolve();
        settle(&mut runner);
        runner.cast(mike).resolve();
        settle(&mut runner);
        let maps = on_battlefield(&runner, "Map");
        let mutagens = on_battlefield(&runner, "Mutagen");
        assert_eq!(maps.len(), 2, "reach: Maps exist");
        assert_eq!(mutagens.len(), 1, "reach: a Mutagen exists");
        check_stopped(&mut runner, with, maps[0], 0, "Map");
        check_stopped(&mut runner, with, mutagens[0], 0, "Mutagen");
    }
}

fn kaito_loyalty_board(with_conqueror: bool) -> (GameRunner, ObjectId, Vec<usize>) {
    let mut s = conqueror_scenario_with(with_conqueror);
    let kaito = add(&mut s, P0, "Kaito, Bane of Nightmares", Zone::Battlefield);
    let runner = build(s);
    let loyalty: Vec<usize> = obj(&runner, kaito)
        .abilities
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            matches!(
                a.cost,
                Some(engine::types::ability::AbilityCost::Loyalty { .. })
            )
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(loyalty.len(), 3, "reach: Kaito has three loyalty abilities");
    assert!(
        is_creature(&runner, kaito),
        "reach: on A's turn Kaito (4 loyalty) is a creature"
    );
    (runner, kaito, loyalty)
}

/// M47 Kaito's loyalty abilities are stopped under Clarion Conqueror: on A's
/// turn Kaito is a 3/4 Ninja creature (and off A's turn loyalty abilities are
/// illegal anyway by CR 606.3), so the "creatures" clause applies. CR 109.2,
/// CR 606.3. Note: this assertion alone is confounded by the separate Kaito
/// loyalty bug (see `m47_kaito_loyalty_offered_without_conqueror`).
#[test]
fn m47_kaito_loyalty_stopped() {
    let (mut runner, kaito, loyalty) = kaito_loyalty_board(true);
    for i in loyalty {
        check_stopped(&mut runner, true, kaito, i, "Kaito loyalty ability");
    }
}

/// M47 reach guard for `m47_kaito_loyalty_stopped`: without Clarion Conqueror
/// Kaito's loyalty abilities are offered on A's turn even though he is a
/// creature (CR 606.3 "a loyalty ability of a permanent"; Kaito ruling
/// 2024-09-20). Same engine bug batch b1 reported for M01.
#[test]
fn m47_kaito_loyalty_offered_without_conqueror() {
    let (mut runner, kaito, loyalty) = kaito_loyalty_board(false);
    for i in loyalty {
        check_stopped(&mut runner, false, kaito, i, "Kaito loyalty ability");
    }
}

/// M47 Kaito's ninjutsu from hand is legal under Clarion Conqueror (the card
/// in hand is not a planeswalker permanent). CR 109.2.
#[test]
fn m47_kaito_ninjutsu_from_hand_is_legal() {
    let mut s = conqueror_scenario();
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    add(&mut s, P0, "Swamp", Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let kaito = add(&mut s, P0, "Kaito, Bane of Nightmares", Zone::Hand);
    library_top_first(&mut s, P1, &["Island"]);
    let mut runner = build(s);

    runner.advance_to_phase(Phase::BeginCombat);
    runner
        .declare_attackers(&[(momo, AttackTarget::Player(P1))])
        .expect("Momo attacks");
    for _ in 0..6 {
        match runner.state().waiting_for.clone() {
            WaitingFor::DeclareBlockers { .. } => {
                runner
                    .act(GameAction::DeclareBlockers {
                        assignments: vec![],
                    })
                    .expect("no blocks");
            }
            WaitingFor::Priority { .. } if runner.state().phase == Phase::DeclareBlockers => break,
            WaitingFor::Priority { .. } => {
                runner.pass_holding_team().expect("pass");
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(runner.state().phase, Phase::DeclareBlockers);
    runner
        .act(GameAction::ActivateNinjutsu {
            ninjutsu_object_id: kaito,
            creature_to_return: momo,
        })
        .expect("ninjutsu is legal under Clarion Conqueror");
    for _ in 0..6 {
        match runner.state().waiting_for.clone() {
            WaitingFor::ManaPayment { .. } => {
                runner.act(GameAction::PassPriority).expect("pay");
            }
            _ => break,
        }
    }
    settle(&mut runner);
    assert_eq!(zone(&runner, kaito), Zone::Battlefield);
    assert_eq!(zone(&runner, momo), Zone::Hand);
}

/// M47 Lands are not stopped: Fabled Passage, Elven Passage, basic lands, and
/// Ba Sing Se's earthbend. The earthbent Forest (now a land creature) can't
/// use "{T}: Add {G}" (checked against the same board without Conqueror).
/// CR 109.2, CR 701.66a.
#[test]
fn m47_lands_work_but_earthbent_forest_mana_is_stopped() {
    for with in [false, true] {
        let mut s = conqueror_scenario_with(with);
        let fabled = add(&mut s, P0, "Fabled Passage", Zone::Battlefield);
        let elven = add(&mut s, P0, "Elven Passage", Zone::Battlefield);
        let forests = add_n(&mut s, P0, "Forest", Zone::Battlefield, 4);
        let ba = add(&mut s, P0, "Ba Sing Se", Zone::Battlefield);
        library_top_first(&mut s, P0, &["Forest", "Forest", "Forest", "Forest"]);
        let mut runner = build(s);

        runner
            .activate(fabled, 0)
            .pay_with(&[fabled])
            .search_first_legal()
            .resolve();
        settle(&mut runner);
        assert_eq!(
            zone(&runner, fabled),
            Zone::Graveyard,
            "Fabled Passage works"
        );
        runner
            .activate(elven, 0)
            .pay_with(&[elven])
            .search_first_legal()
            .decline_optional()
            .resolve();
        settle(&mut runner);
        assert_eq!(zone(&runner, elven), Zone::Graveyard, "Elven Passage works");
        assert_eq!(runner.life(P0), 19);

        earthbend_with_ba_sing_se(&mut runner, ba, forests[3]);
        let bent = forests[3];
        assert!(
            !obj(&runner, bent).tapped,
            "reach: the bent Forest is untapped"
        );
        check_stopped(
            &mut runner,
            with,
            bent,
            0,
            "earthbent Forest's mana ability",
        );
        // A plain Forest still taps for mana.
        let fresh = on_battlefield(&runner, "Forest")
            .into_iter()
            .find(|id| *id != bent && !obj(&runner, *id).tapped)
            .expect("an untapped plain Forest");
        try_activate(&mut runner, fresh, 0, &[], &[]).expect("basic Forest mana");
        assert!(pool(&runner, P0) >= 1);
    }
}

/// M47 Restless Reef: the animation ability is legal while it's only a land;
/// once it's a creature its abilities (including mana) are stopped.
#[test]
fn m47_restless_reef_animates_then_is_stopped() {
    for with in [false, true] {
        let mut s = conqueror_scenario_with(with);
        let reef = add(&mut s, P0, "Restless Reef", Zone::Battlefield);
        add_n(&mut s, P0, "Island", Zone::Battlefield, 2);
        add_n(&mut s, P0, "Swamp", Zone::Battlefield, 2);
        let mut runner = build(s);
        runner.state_mut().objects.get_mut(&reef).unwrap().tapped = false;

        let animate = ability_index(&runner, reef, "Shark");
        try_activate(&mut runner, reef, animate, &[], &[]).expect("animation is a land ability");
        settle(&mut runner);
        assert!(is_creature(&runner, reef), "reach: Reef is a creature");
        assert!(!obj(&runner, reef).tapped);
        // The mana ability (index 0) is the one a player can still afford.
        check_stopped(
            &mut runner,
            with,
            reef,
            0,
            "animated Restless Reef's mana ability",
        );
        if with {
            for i in 0..obj(&runner, reef).abilities.len() {
                assert_activation_rejected(&mut runner, reef, i, "animated Restless Reef");
            }
        }
    }
}

/// M47 Soulstone Sanctuary stays a creature after its ability resolved, so
/// its mana ability is stopped from then on.
#[test]
fn m47_soulstone_sanctuary_creature_mana_is_stopped() {
    for with in [false, true] {
        let mut s = conqueror_scenario_with(with);
        let sanctuary = add(&mut s, P0, "Soulstone Sanctuary", Zone::Battlefield);
        let plains = add_n(&mut s, P0, "Plains", Zone::Battlefield, 4);
        library_top_first(&mut s, P0, &["Plains", "Plains"]);
        library_top_first(&mut s, P1, &["Plains", "Plains"]);
        let mut runner = build(s);

        // Pay {4} from the Plains first so automatic payment cannot tap the
        // Sanctuary itself for its own activation.
        for plains in plains.clone() {
            tap_land(&mut runner, plains);
        }
        let animate = ability_index(&runner, sanctuary, "Vigilance");
        try_activate(&mut runner, sanctuary, animate, &[], &[]).expect("land ability");
        assert!(!obj(&runner, sanctuary).tapped, "Sanctuary stays untapped");
        settle(&mut runner);
        assert!(is_creature(&runner, sanctuary));
        check_stopped(&mut runner, with, sanctuary, 0, "Soulstone Sanctuary mana");
        advance_to_next_main_of(&mut runner, P0);
        assert!(is_creature(&runner, sanctuary), "permanently a creature");
        check_stopped(
            &mut runner,
            with,
            sanctuary,
            0,
            "Soulstone Sanctuary mana later",
        );
    }
}

/// M47 Sapling Nursery's exile ability is legal under Clarion Conqueror: it is
/// an enchantment, not an artifact, creature or planeswalker. CR 109.2.
#[test]
fn m47_sapling_nursery_ability_works() {
    let mut s = conqueror_scenario();
    let nursery = add(&mut s, P0, NURSERY, Zone::Battlefield);
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 2);
    let mut runner = build(s);

    let idx = ability_index(&runner, nursery, "Indestructible");
    try_activate(&mut runner, nursery, idx, &[], &[nursery]).expect("Nursery is an enchantment");
    settle(&mut runner);
    assert_eq!(zone(&runner, nursery), Zone::Exile);
}

/// Seasoned Cryomancer's "{3}{U}{U}, Exile this card from your graveyard: Draw
/// two cards." with an optional Clarion Conqueror on B's side.
fn cryomancer_graveyard_activation(with_conqueror: bool) -> Result<GameRunner, String> {
    let mut s = new_scenario();
    if with_conqueror {
        add(&mut s, P1, CONQUEROR, Zone::Battlefield);
    }
    let cryo = add(&mut s, P0, "Seasoned Cryomancer", Zone::Graveyard);
    add_n(&mut s, P0, "Island", Zone::Battlefield, 5);
    library_top_first(&mut s, P0, &["Island", "Island", "Island"]);
    let mut runner = build(s);
    let idx = ability_index(&runner, cryo, "Draw");
    let hand_before = hand(&runner, P0).len();
    try_activate(&mut runner, cryo, idx, &[], &[cryo]).map_err(|e| format!("{e:?}"))?;
    settle(&mut runner);
    assert_eq!(zone(&runner, cryo), Zone::Exile);
    assert_eq!(hand(&runner, P0).len(), hand_before + 2);
    Ok(runner)
}

/// Reach guard for the next test: without Clarion Conqueror the graveyard
/// ability works.
#[test]
fn m47_cryomancer_graveyard_ability_works_without_conqueror() {
    cryomancer_graveyard_activation(false).expect("graveyard ability");
}

/// M47 Seasoned Cryomancer's graveyard ability is legal under Clarion
/// Conqueror: the card in the graveyard is not a creature permanent. CR 109.2
/// ("creature" without a zone means a creature permanent on the battlefield),
/// Conqueror ruling 2025-04-04.
#[test]
fn m47_cryomancer_graveyard_ability_works_under_conqueror() {
    cryomancer_graveyard_activation(true).expect("graveyard ability under Conqueror");
}

/// M47 Clarion Conqueror doesn't stop static or triggered abilities: Momo's
/// cost reduction and enters trigger, and Mossborn Hydra's landfall. With the
/// Forest played there are three lands; Sage ({2}{W}) taps only two of them,
/// so the reduction applied.
#[test]
fn m47_static_and_triggered_abilities_still_work() {
    let mut s = conqueror_scenario();
    let momo = add(&mut s, P0, MOMO, Zone::Battlefield);
    let hydra = add(&mut s, P0, MOSSBORN, Zone::Battlefield);
    let plains = add(&mut s, P0, "Plains", Zone::Battlefield);
    let island = add(&mut s, P0, "Island", Zone::Battlefield);
    let forest = add(&mut s, P0, "Forest", Zone::Hand);
    let sage = add(&mut s, P0, SAGE, Zone::Hand);
    let mut runner = build(s);
    // Setup: exactly one +1/+1 counter (as if it entered with it).
    runner
        .state_mut()
        .objects
        .get_mut(&hydra)
        .unwrap()
        .counters
        .insert(CounterType::Plus1Plus1, 1);

    play_land(&mut runner, forest);
    settle(&mut runner);
    assert_eq!(
        plus_counters(&runner, hydra),
        2,
        "landfall doubled the counters"
    );
    runner.cast(sage).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, sage), Zone::Battlefield);
    assert_eq!(
        untapped(&runner, &[plains, island, forest]),
        1,
        "Sage cost {{1}}{{W}}: two of the three lands"
    );
    assert_eq!(pt(&runner, momo), (2, 2), "Momo's trigger");
}
