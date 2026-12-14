//! Team matchup interaction tests, batch 5: Selesnya Michelangelo (+1/+1
//! counters, targeting triggers, combat), ETB hate (Doorkeeper Thrull, Karn,
//! Torpor Orb) and Sunderflock. Plan items M16, M17, M18, M40, M41, M42, M43,
//! M44, M49, M50 of the team's interaction plan.
//!
//! Every card is the real parsed card (`add_real_card`), and every token is
//! made by a real card's ability.

use engine::database::card_db::CardDatabase;
use engine::game::combat::AttackTarget;
use engine::game::engine::EngineError;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::counter::CounterType;
use engine::types::game_state::{
    ActionResult, CastPaymentMode, CombatDamageAssignmentMode, WaitingFor,
};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;
use engine::types::TargetRef;

use crate::support::shared_card_db;

const MICHELANGELO: &str = "Michelangelo, Weirdness to 11";
const OUROBOROID: &str = "Ouroboroid";
const GUIDING_HYDRA: &str = "Guiding Hydra";
const ELVES: &str = "Llanowar Elves";

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn db() -> &'static CardDatabase {
    shared_card_db().expect("card data")
}

fn eval(runner: &mut GameRunner) {
    engine::game::layers::evaluate_layers(runner.state_mut());
}

fn p1p1(runner: &GameRunner, id: ObjectId) -> u32 {
    runner.state().objects[&id]
        .counters
        .get(&CounterType::Plus1Plus1)
        .copied()
        .unwrap_or(0)
}

fn pt(runner: &mut GameRunner, id: ObjectId) -> (i32, i32) {
    eval(runner);
    let obj = &runner.state().objects[&id];
    (obj.power.unwrap_or(0), obj.toughness.unwrap_or(0))
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    runner.state().objects[&id].zone
}

fn life(runner: &GameRunner, p: PlayerId) -> i32 {
    runner.life(p)
}

fn hand_len(runner: &GameRunner, p: PlayerId) -> usize {
    runner.state().players[p.0 as usize].hand.len()
}

fn on_battlefield_named(runner: &GameRunner, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == name)
        .collect()
}

fn tokens_named(runner: &GameRunner, controller: PlayerId, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let o = &runner.state().objects[id];
            o.is_token && o.controller == controller && o.name == name
        })
        .collect()
}

fn pass(runner: &mut GameRunner) {
    runner
        .act(GameAction::PassPriority)
        .unwrap_or_else(|e| panic!("pass priority failed: {e:?}"));
}

/// Pass priority until the stack is empty or a non-priority prompt appears.
/// Unlike `advance_until_stack_empty`, this never answers a prompt (so it
/// never orders triggers on the player's behalf).
fn pass_until_prompt_or_empty(runner: &mut GameRunner) {
    for _ in 0..40 {
        if !matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
            return;
        }
        if runner.state().stack.is_empty() {
            return;
        }
        pass(runner);
    }
    panic!("stack did not settle: {:?}", runner.state().waiting_for);
}

fn assert_priority_empty_stack(runner: &GameRunner) {
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { .. }),
        "expected a priority window, got {:?}",
        runner.state().waiting_for
    );
    assert!(
        runner.state().stack.is_empty(),
        "stack should be empty, has {:?}",
        runner.stack_names()
    );
}

/// Announce a cast through the real pipeline (auto payment from lands/pool).
fn cast_raw(runner: &mut GameRunner, spell: ObjectId) {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .unwrap_or_else(|e| panic!("cast {spell:?} rejected: {e:?}"));
}

fn choose_target(runner: &mut GameRunner, target: Option<ObjectId>) {
    runner
        .act(GameAction::ChooseTarget {
            target: target.map(TargetRef::Object),
        })
        .unwrap_or_else(|e| panic!("target {target:?} rejected: {e:?}"));
}

/// Legal object targets of the current target slot (spell or trigger).
fn current_slot_targets(runner: &GameRunner) -> Vec<ObjectId> {
    let (slots, sel) = match &runner.state().waiting_for {
        WaitingFor::TargetSelection {
            target_slots,
            selection,
            ..
        }
        | WaitingFor::TriggerTargetSelection {
            target_slots,
            selection,
            ..
        } => (target_slots, selection),
        other => panic!("expected a target prompt, got {other:?}"),
    };
    slots[sel.current_slot]
        .legal_targets
        .iter()
        .filter_map(|t| match t {
            TargetRef::Object(o) => Some(*o),
            _ => None,
        })
        .collect()
}

/// Assert an `OrderTriggers` prompt for `player` naming exactly `names`
/// (any order) and return the summaries' source names in prompt order.
fn expect_order_prompt(runner: &GameRunner, player: PlayerId, names: &[&str]) -> Vec<String> {
    let WaitingFor::OrderTriggers {
        player: who,
        triggers,
    } = &runner.state().waiting_for
    else {
        panic!(
            "expected the trigger-ordering prompt, got {:?}",
            runner.state().waiting_for
        );
    };
    assert_eq!(*who, player, "the triggers' controller orders them");
    let mut got: Vec<String> = triggers.iter().map(|t| t.source_name.clone()).collect();
    let listed = got.clone();
    got.sort();
    let mut want: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(got, want, "ordering prompt lists the simultaneous triggers");
    listed
}

/// Submit an order so that the trigger from `resolves_first` (source name) is
/// put on the stack last (CR 405.5: the last-added object resolves first).
fn order_so_first_resolves(runner: &mut GameRunner, listed: &[String], resolves_first: &str) {
    let first = listed
        .iter()
        .position(|n| n == resolves_first)
        .expect("named trigger is in the prompt");
    let mut order: Vec<usize> = (0..listed.len()).filter(|i| *i != first).collect();
    order.push(first);
    runner
        .act(GameAction::OrderTriggers { order })
        .expect("ordering accepted");
}

/// From the precombat main phase with an empty stack, pass into the beginning
/// of combat step so "at the beginning of combat" triggers fire.
fn pass_into_beginning_of_combat(runner: &mut GameRunner) {
    assert_eq!(runner.state().phase, Phase::PreCombatMain);
    for _ in 0..6 {
        if runner.state().phase == Phase::BeginCombat {
            return;
        }
        pass(runner);
    }
    assert_eq!(runner.state().phase, Phase::BeginCombat);
}

/// Hand priority to the non-active player on the active player's turn by
/// having the active player pass with the given stack (CR 117.3d).
fn give_priority_to_opponent(runner: &mut GameRunner) {
    let WaitingFor::Priority { player } = runner.state().waiting_for else {
        panic!("expected priority, got {:?}", runner.state().waiting_for);
    };
    assert_eq!(player, runner.state().active_player);
    pass(runner);
    let WaitingFor::Priority { player: now } = runner.state().waiting_for else {
        panic!(
            "expected the opponent to receive priority, got {:?}",
            runner.state().waiting_for
        );
    };
    assert_ne!(now, player, "priority moved to the other player");
}

/// Make it `player`'s turn (setup only; used right after `build`).
fn make_turn(runner: &mut GameRunner, player: PlayerId) {
    let st = runner.state_mut();
    st.active_player = player;
    st.priority_player = player;
    st.waiting_for = WaitingFor::Priority { player };
}

// ---------------------------------------------------------------------------
// M16 Michelangelo with one and two Ouroboroids
// ---------------------------------------------------------------------------

/// M16 (main) Selesnya Michelangelo vs all. Two Ouroboroid triggers at the
/// beginning of combat: the first puts 1 (+1 = 2) counters on each creature, the
/// second reads its source's current power (3) and puts 3 (+1 = 4) more.
/// CR 614.1: Michelangelo's replacement modifies each counter placement.
/// CR 608.2h: X is determined as the ability resolves (Ouroboroid ruling
/// 2025-07-25). CR 603.3b: the controller orders the simultaneous triggers.
#[test]
fn m16_two_ouroboroids_with_michelangelo_end_at_six_counters_each() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db);
    let ouro_a = scenario.add_real_card(P0, OUROBOROID, Zone::Battlefield, db);
    let ouro_b = scenario.add_real_card(P0, OUROBOROID, Zone::Battlefield, db);
    let elves = scenario.add_real_card(P0, ELVES, Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    pass_into_beginning_of_combat(&mut runner);
    let listed = expect_order_prompt(&runner, P0, &[OUROBOROID, OUROBOROID]);
    // Non-identity order: put the first-listed trigger on top.
    order_so_first_resolves(&mut runner, &listed, OUROBOROID);
    assert_eq!(runner.state().stack.len(), 2);

    runner.resolve_top();
    for id in [mike, ouro_a, ouro_b, elves] {
        assert_eq!(
            p1p1(&runner, id),
            2,
            "first trigger: X=1, +1 from Michelangelo"
        );
    }
    runner.resolve_top();
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    for id in [mike, ouro_a, ouro_b, elves] {
        assert_eq!(
            p1p1(&runner, id),
            6,
            "second trigger: X=3, +1 from Michelangelo"
        );
    }
    assert_eq!(pt(&mut runner, mike), (7, 7));
    assert_eq!(pt(&mut runner, ouro_a), (7, 9));
    assert_eq!(pt(&mut runner, ouro_b), (7, 9));
    assert_eq!(pt(&mut runner, elves), (7, 7));
}

/// M16(b): one Ouroboroid + Michelangelo: each creature ends with 2 counters.
/// CR 614.1, CR 608.2h.
#[test]
fn m16b_one_ouroboroid_with_michelangelo_gives_two_counters_each() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db);
    let ouro = scenario.add_real_card(P0, OUROBOROID, Zone::Battlefield, db);
    let elves = scenario.add_real_card(P0, ELVES, Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    pass_into_beginning_of_combat(&mut runner);
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    for id in [mike, ouro, elves] {
        assert_eq!(p1p1(&runner, id), 2);
    }
    assert_eq!(pt(&mut runner, mike), (3, 3));
    assert_eq!(pt(&mut runner, ouro), (3, 5));
}

/// M16(c): two Ouroboroids, no Michelangelo: +1 each, then X=2: 3 counters
/// each. CR 608.2h (X read on resolution), CR 603.3b.
#[test]
fn m16c_two_ouroboroids_without_michelangelo_give_three_counters_each() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let ouro_a = scenario.add_real_card(P0, OUROBOROID, Zone::Battlefield, db);
    let ouro_b = scenario.add_real_card(P0, OUROBOROID, Zone::Battlefield, db);
    let elves = scenario.add_real_card(P0, ELVES, Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    pass_into_beginning_of_combat(&mut runner);
    let listed = expect_order_prompt(&runner, P0, &[OUROBOROID, OUROBOROID]);
    runner
        .act(GameAction::OrderTriggers {
            order: (0..listed.len()).rev().collect(),
        })
        .expect("order accepted");
    runner.resolve_top();
    for id in [ouro_a, ouro_b, elves] {
        assert_eq!(p1p1(&runner, id), 1);
    }
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    for id in [ouro_a, ouro_b, elves] {
        assert_eq!(p1p1(&runner, id), 3);
    }
}

/// M16(d): Ouroboroid (3/5 with two counters) is destroyed in response to its
/// own trigger: X is its last known power, 3, so the remaining creatures get
/// 3 (+1 from Michelangelo) = 4 counters. CR 608.2h + CR 113.7a; Ouroboroid
/// ruling 2025-07-25 ("use its power as it last existed on the battlefield").
#[test]
fn m16d_ouroboroid_destroyed_in_response_uses_last_known_power() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db);
    let ouro = scenario.add_real_card(P0, OUROBOROID, Zone::Battlefield, db);
    let elves = scenario.add_real_card(P0, ELVES, Zone::Battlefield, db);
    let sheriff = scenario.add_real_card(P1, "Shoot the Sheriff", Zone::Hand, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    let mut runner = scenario.build();
    runner
        .state_mut()
        .objects
        .get_mut(&ouro)
        .unwrap()
        .counters
        .insert(CounterType::Plus1Plus1, 2);
    runner.state_mut().layers_dirty.mark_full();
    assert_eq!(pt(&mut runner, ouro), (3, 5));

    pass_into_beginning_of_combat(&mut runner);
    assert_eq!(
        runner.state().stack.len(),
        1,
        "Ouroboroid's trigger is on the stack"
    );
    give_priority_to_opponent(&mut runner);
    let outcome = runner.cast(sheriff).target_object(ouro).commit();
    drop(outcome);
    // Resolve only Shoot the Sheriff (top of stack).
    runner.resolve_top();
    assert_eq!(zone(&runner, ouro), Zone::Graveyard);
    assert_eq!(
        runner.state().stack.len(),
        1,
        "the trigger is still waiting"
    );
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(p1p1(&runner, mike), 4, "X = last known power 3, +1");
    assert_eq!(p1p1(&runner, elves), 4);
}

// ---------------------------------------------------------------------------
// M40 Michelangelo + Guiding Hydra + Ouroboroid at beginning of combat
// ---------------------------------------------------------------------------

/// Common M40 setup: Michelangelo, Ouroboroid, Forest, Plains x2; cast Guiding
/// Hydra with X=2. Returns (runner, mike, ouro, hydra).
fn m40_setup_with_hydra_cast() -> (GameRunner, ObjectId, ObjectId, ObjectId) {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db);
    let ouro = scenario.add_real_card(P0, OUROBOROID, Zone::Battlefield, db);
    scenario.add_real_card(P0, "Forest", Zone::Battlefield, db);
    scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    let hydra = scenario.add_real_card(P0, GUIDING_HYDRA, Zone::Hand, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    runner.cast(hydra).x(2).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(zone(&runner, hydra), Zone::Battlefield);
    // Ruling 2026-01-27 + CR 122.6 + CR 614.1c: "enters with" counters are
    // increased by Michelangelo.
    assert_eq!(p1p1(&runner, hydra), 3, "Hydra enters with 2 + 1 counters");
    assert_eq!(pt(&mut runner, hydra), (4, 3));
    (runner, mike, ouro, hydra)
}

fn accept_optional(runner: &mut GameRunner, accept: bool) {
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::OptionalEffectChoice { player: P0, .. }
        ),
        "expected Guiding Hydra's optional removal prompt, got {:?}",
        runner.state().waiting_for
    );
    runner
        .act(GameAction::DecideOptionalEffect { accept })
        .expect("optional decision accepted");
}

/// M40 order 1 (Hydra's trigger resolves first): Hydra 2 counters, Michelangelo
/// and Ouroboroid 2 each; then Ouroboroid X=3 adds 4 to each: Hydra 6 (7/6),
/// Michelangelo 6 (7/7), Ouroboroid 6 (7/9). CR 603.3b (controller orders),
/// CR 614.1 + ruling 2026-01-27 (Michelangelo), CR 608.2h.
#[test]
fn m40_hydra_trigger_first_then_ouroboroid() {
    let (mut runner, mike, ouro, hydra) = m40_setup_with_hydra_cast();
    pass_into_beginning_of_combat(&mut runner);
    let listed = expect_order_prompt(&runner, P0, &[GUIDING_HYDRA, OUROBOROID]);
    order_so_first_resolves(&mut runner, &listed, GUIDING_HYDRA);

    runner.resolve_top();
    accept_optional(&mut runner, true);
    assert_eq!(
        runner.state().stack.len(),
        1,
        "only Ouroboroid's trigger left"
    );
    assert_eq!(p1p1(&runner, hydra), 2);
    assert_eq!(p1p1(&runner, mike), 2);
    assert_eq!(p1p1(&runner, ouro), 2);

    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(p1p1(&runner, hydra), 6);
    assert_eq!(p1p1(&runner, mike), 6);
    assert_eq!(p1p1(&runner, ouro), 6);
    assert_eq!(pt(&mut runner, hydra), (7, 6));
    assert_eq!(pt(&mut runner, mike), (7, 7));
    assert_eq!(pt(&mut runner, ouro), (7, 9));
}

/// M40 order 2 (Ouroboroid's trigger resolves first): X=1, each gets 2 (Hydra
/// 5, Michelangelo 2, Ouroboroid 2); then Hydra removes one (4, 5/4) and each
/// other creature gets 2: Michelangelo 4 (5/5), Ouroboroid 4 (5/7).
#[test]
fn m40_ouroboroid_trigger_first_then_hydra() {
    let (mut runner, mike, ouro, hydra) = m40_setup_with_hydra_cast();
    pass_into_beginning_of_combat(&mut runner);
    let listed = expect_order_prompt(&runner, P0, &[GUIDING_HYDRA, OUROBOROID]);
    order_so_first_resolves(&mut runner, &listed, OUROBOROID);

    runner.resolve_top();
    assert_eq!(p1p1(&runner, hydra), 5);
    assert_eq!(p1p1(&runner, mike), 2);
    assert_eq!(p1p1(&runner, ouro), 2);
    runner.resolve_top();
    accept_optional(&mut runner, true);
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(p1p1(&runner, hydra), 4);
    assert_eq!(p1p1(&runner, mike), 4);
    assert_eq!(p1p1(&runner, ouro), 4);
    assert_eq!(pt(&mut runner, hydra), (5, 4));
    assert_eq!(pt(&mut runner, mike), (5, 5));
    assert_eq!(pt(&mut runner, ouro), (5, 7));
}

/// M40(b): A declines Guiding Hydra's removal: no counter is removed and no
/// counters come from it; only Ouroboroid's X=1 (+1) applies. CR 608.2d
/// ("you may ... If you do").
#[test]
fn m40b_declining_hydra_removal_gives_no_counters() {
    let (mut runner, mike, ouro, hydra) = m40_setup_with_hydra_cast();
    pass_into_beginning_of_combat(&mut runner);
    let listed = expect_order_prompt(&runner, P0, &[GUIDING_HYDRA, OUROBOROID]);
    order_so_first_resolves(&mut runner, &listed, GUIDING_HYDRA);
    runner.resolve_top();
    accept_optional(&mut runner, false);
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(p1p1(&runner, hydra), 5, "3 + Ouroboroid's 2");
    assert_eq!(p1p1(&runner, mike), 2);
    assert_eq!(p1p1(&runner, ouro), 2);
}

/// M40(c): a Mutagen token (made by Michelangelo's own enters trigger) is
/// activated targeting Michelangelo: 1 + 1 = 2 counters. CR 614.1 + CR 122.6.
#[test]
fn m40c_mutagen_on_michelangelo_gives_two_counters() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Hand, db);
    for _ in 0..3 {
        scenario.add_real_card(P0, "Forest", Zone::Battlefield, db);
    }
    let mut runner = scenario.build();
    eval(&mut runner);

    runner.cast(mike).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(zone(&runner, mike), Zone::Battlefield);
    let mutagens = tokens_named(&runner, P0, "Mutagen");
    assert_eq!(
        mutagens.len(),
        1,
        "Michelangelo's enters trigger made a Mutagen"
    );
    let mutagen = mutagens[0];
    assert!(
        !runner.state().objects[&mutagen].abilities.is_empty(),
        "the Mutagen token has its predefined activated ability"
    );

    let out = runner.activate(mutagen, 0).target_object(mike).resolve();
    assert!(matches!(
        out.final_waiting_for(),
        WaitingFor::Priority { .. }
    ));
    assert!(!runner.state().battlefield.contains(&mutagen), "sacrificed");
    assert_eq!(p1p1(&runner, mike), 2);
    assert_eq!(pt(&mut runner, mike), (3, 3));
}

/// M40(d): Abandoned Air Temple's {3}{W}, {T} ability with Michelangelo out
/// puts 2 counters on each creature A controls. CR 614.1 (replacement applies
/// per creature).
#[test]
fn m40d_abandoned_air_temple_with_michelangelo_gives_two_each() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db);
    let elves = scenario.add_real_card(P0, ELVES, Zone::Battlefield, db);
    for _ in 0..4 {
        scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    }
    // Added after the basics so it enters untapped (its own condition).
    let temple = scenario.add_real_card(P0, "Abandoned Air Temple", Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    let out = runner.activate(temple, 1).resolve();
    assert!(matches!(
        out.final_waiting_for(),
        WaitingFor::Priority { .. }
    ));
    assert!(runner.state().objects[&temple].tapped);
    assert_eq!(p1p1(&runner, mike), 2);
    assert_eq!(p1p1(&runner, elves), 2);
}

// ---------------------------------------------------------------------------
// Combat helpers
// ---------------------------------------------------------------------------

/// Pass priority (and declare no blocks for the defender when asked) until
/// `stop` returns true for the current waiting state.
fn drive_until(runner: &mut GameRunner, what: &str, stop: impl Fn(&GameRunner) -> bool) {
    for _ in 0..60 {
        if stop(runner) {
            return;
        }
        match &runner.state().waiting_for {
            WaitingFor::Priority { .. } => pass(runner),
            WaitingFor::DeclareBlockers { .. } => {
                runner.declare_blockers(&[]).expect("no blocks");
            }
            other => panic!("unexpected prompt while waiting for {what}: {other:?}"),
        }
    }
    panic!("never reached {what}");
}

fn is_mode_choice(r: &GameRunner) -> bool {
    matches!(r.state().waiting_for, WaitingFor::AbilityModeChoice { .. })
}

// ---------------------------------------------------------------------------
// M42 Practiced Offense + Michelangelo + Bejeweled Warg
// ---------------------------------------------------------------------------

/// Cast Practiced Offense targeting P0 and Warg, choosing double strike, then
/// attack with Warg alone. Returns (runner, mike, warg).
fn m42_setup_and_attack() -> (GameRunner, ObjectId, ObjectId) {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db);
    let warg = scenario.add_real_card(P0, "Bejeweled Warg", Zone::Battlefield, db);
    scenario.add_real_card(P0, "Forest", Zone::Battlefield, db);
    scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    let offense = scenario.add_real_card(P0, "Practiced Offense", Zone::Hand, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    {
        let _ = runner
            .cast(offense)
            .target_player(P0)
            .target_object(warg)
            .commit();
    }
    pass_until_prompt_or_empty(&mut runner);
    let WaitingFor::ChooseOneOfBranch {
        player,
        branch_descriptions,
        ..
    } = &runner.state().waiting_for
    else {
        panic!(
            "expected the double strike / lifelink choice, got {:?}",
            runner.state().waiting_for
        );
    };
    assert_eq!(*player, P0);
    let ds = branch_descriptions
        .iter()
        .position(|d| d.to_lowercase().contains("double strike"))
        .expect("double strike branch offered");
    runner
        .act(GameAction::ChooseBranch { index: ds })
        .expect("branch accepted");
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(p1p1(&runner, mike), 2, "1 + Michelangelo");
    assert_eq!(p1p1(&runner, warg), 2);
    assert_eq!(pt(&mut runner, warg), (5, 4));

    runner.advance_to_phase(Phase::DeclareAttackers);
    runner
        .declare_attackers(&[(warg, AttackTarget::Player(P1))])
        .expect("Warg attacks");
    (runner, mike, warg)
}

/// Answer Bejeweled Warg's modal trigger: mode index 0 = counter on target
/// Wolf (Warg), 1 = Treasure.
fn answer_warg_trigger(runner: &mut GameRunner, warg: ObjectId, counter_mode: bool) {
    let WaitingFor::AbilityModeChoice {
        player, source_id, ..
    } = &runner.state().waiting_for
    else {
        panic!(
            "expected Warg's mode choice, got {:?}",
            runner.state().waiting_for
        );
    };
    assert_eq!(*player, P0);
    assert_eq!(*source_id, warg);
    let idx = if counter_mode { 0 } else { 1 };
    runner
        .act(GameAction::SelectModes { indices: vec![idx] })
        .expect("mode accepted");
    if counter_mode
        && matches!(
            runner.state().waiting_for,
            WaitingFor::TriggerTargetSelection { .. }
        )
    {
        assert!(current_slot_targets(runner).contains(&warg));
        choose_target(runner, Some(warg));
    }
    // (With Warg the only Wolf, the engine may auto-select the sole legal
    // target; the counter assertions below check it landed on Warg.)
}

/// M42 (main): first-strike damage 5 (B 15), Warg's trigger resolves before the
/// regular damage step (Warg 4 counters, 7/6), regular damage 7 (B 8), second
/// trigger: 6 counters (9/8). CR 510.4 + CR 702.4b (two damage steps, priority
/// between them), CR 603.3c (modal trigger mode chosen as it is put on the
/// stack), CR 614.1 (Michelangelo).
#[test]
fn m42_double_strike_warg_grows_between_damage_steps() {
    let (mut runner, _mike, warg) = m42_setup_and_attack();
    drive_until(&mut runner, "first Warg trigger", is_mode_choice);
    assert_eq!(life(&runner, P1), 15, "first-strike damage: 5");
    answer_warg_trigger(&mut runner, warg, true);
    // The trigger resolves in the first combat damage step.
    pass_until_prompt_or_empty(&mut runner);
    assert_eq!(p1p1(&runner, warg), 4);
    assert_eq!(pt(&mut runner, warg), (7, 6));
    assert_eq!(life(&runner, P1), 15, "regular damage not dealt yet");

    drive_until(&mut runner, "second Warg trigger", is_mode_choice);
    assert_eq!(life(&runner, P1), 8, "regular damage: 7");
    answer_warg_trigger(&mut runner, warg, true);
    pass_until_prompt_or_empty(&mut runner);
    assert_eq!(p1p1(&runner, warg), 6);
    assert_eq!(pt(&mut runner, warg), (9, 8));
}

/// M42(b): choosing the Treasure mode both times: two Treasures, Warg stays at
/// 2 counters (5/4), B ends at 10. CR 603.3c.
#[test]
fn m42b_treasure_mode_keeps_warg_at_two_counters() {
    let (mut runner, _mike, warg) = m42_setup_and_attack();
    drive_until(&mut runner, "first Warg trigger", is_mode_choice);
    assert_eq!(life(&runner, P1), 15);
    answer_warg_trigger(&mut runner, warg, false);
    pass_until_prompt_or_empty(&mut runner);
    assert_eq!(tokens_named(&runner, P0, "Treasure").len(), 1);
    drive_until(&mut runner, "second Warg trigger", is_mode_choice);
    assert_eq!(life(&runner, P1), 10);
    answer_warg_trigger(&mut runner, warg, false);
    pass_until_prompt_or_empty(&mut runner);
    assert_eq!(tokens_named(&runner, P0, "Treasure").len(), 2);
    assert_eq!(p1p1(&runner, warg), 2);
}

// ---------------------------------------------------------------------------
// M43 Brightglass Gearhulk: first strike + trample vs deathtouch
// ---------------------------------------------------------------------------

const GEARHULK: &str = "Brightglass Gearhulk";

/// Attack with Gearhulk; B blocks with `blockers`. Stops at the first
/// AssignCombatDamage prompt (returns true), or at the end of combat when the
/// engine had no assignment choice to offer (returns false).
fn m43_attack_and_block(
    runner: &mut GameRunner,
    gearhulk: ObjectId,
    blockers: &[ObjectId],
) -> bool {
    runner.advance_to_phase(Phase::DeclareAttackers);
    runner
        .declare_attackers(&[(gearhulk, AttackTarget::Player(P1))])
        .expect("Gearhulk attacks");
    for _ in 0..10 {
        match &runner.state().waiting_for {
            WaitingFor::DeclareBlockers { player, .. } => {
                assert_eq!(*player, P1);
                let blocks: Vec<(ObjectId, ObjectId)> =
                    blockers.iter().map(|b| (*b, gearhulk)).collect();
                runner.declare_blockers(&blocks).expect("blocks accepted");
            }
            WaitingFor::AssignCombatDamage { .. } => return true,
            WaitingFor::Priority { .. } if runner.state().phase == Phase::EndCombat => {
                return false
            }
            WaitingFor::Priority { .. } => pass(runner),
            other => panic!("unexpected prompt before damage: {other:?}"),
        }
    }
    panic!(
        "never reached damage assignment: phase {:?}, {:?}",
        runner.state().phase,
        runner.state().waiting_for
    );
}

fn assign(
    runner: &mut GameRunner,
    assignments: &[(ObjectId, u32)],
    trample: u32,
) -> Result<ActionResult, EngineError> {
    runner.act(GameAction::AssignCombatDamage {
        mode: CombatDamageAssignmentMode::Normal,
        assignments: assignments.to_vec(),
        trample_damage: trample,
        controller_damage: 0,
    })
}

/// M43 (main): Gearhulk (4/4 first strike, trample) blocked by Carnivorous
/// Cultivator (2/3 deathtouch). Assigning 2 to Cultivator and 2 to B is
/// rejected (lethal is 3); 3 + 1 is legal: Cultivator dies in the first-strike
/// step, B 19, and Cultivator never deals damage. CR 702.19b (lethal before
/// trample), CR 702.7b + CR 510.4 (only first strikers deal damage in the first
/// step), CR 510.1c.
#[test]
fn m43_gearhulk_first_strike_trample_kills_deathtouch_blocker_first() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let hulk = scenario.add_real_card(P0, GEARHULK, Zone::Battlefield, db);
    let cultivator = scenario.add_real_card(P1, "Carnivorous Cultivator", Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    assert!(m43_attack_and_block(&mut runner, hulk, &[cultivator]));
    let WaitingFor::AssignCombatDamage {
        player,
        attacker_id,
        total_damage,
        blockers,
        trample,
        ..
    } = &runner.state().waiting_for
    else {
        unreachable!()
    };
    assert_eq!((*player, *attacker_id, *total_damage), (P0, hulk, 4));
    assert!(trample.is_some());
    assert_eq!(blockers.len(), 1);
    assert_eq!(blockers[0].lethal_minimum, 3);

    // Rejected: less than lethal to the blocker while trampling over.
    assert!(assign(&mut runner, &[(cultivator, 2)], 2).is_err());
    assert_eq!(life(&runner, P1), 20);
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::AssignCombatDamage { .. }
    ));

    assign(&mut runner, &[(cultivator, 3)], 1).expect("3 + 1 is legal");
    let _ = runner.combat_damage();
    assert_eq!(life(&runner, P1), 19);
    assert_eq!(zone(&runner, cultivator), Zone::Graveyard);
    assert_eq!(zone(&runner, hulk), Zone::Battlefield);
    assert_eq!(runner.state().objects[&hulk].damage_marked, 0);
}

/// M43(b): an animated Restless Reef (4/4 deathtouch) blocks: Gearhulk assigns
/// all 4 to it in the first-strike step and it dies before dealing damage.
/// CR 702.7b, CR 510.4.
#[test]
fn m43b_gearhulk_kills_animated_restless_reef_before_it_strikes() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let hulk = scenario.add_real_card(P0, GEARHULK, Zone::Battlefield, db);
    let reef = scenario.add_real_card(P1, "Restless Reef", Zone::Battlefield, db);
    let lands: Vec<ObjectId> = ["Island", "Island", "Swamp", "Swamp"]
        .iter()
        .map(|land| scenario.add_real_card(P1, land, Zone::Battlefield, db))
        .collect();
    let mut runner = scenario.build();
    // Setup: the Reef has been out since an earlier turn (untapped).
    runner.state_mut().objects.get_mut(&reef).unwrap().tapped = false;
    eval(&mut runner);

    give_priority_to_opponent(&mut runner);
    let animate = runner.state().objects[&reef]
        .abilities
        .iter()
        .position(|a| {
            matches!(
                &a.cost,
                Some(engine::types::ability::AbilityCost::Mana { .. })
                    | Some(engine::types::ability::AbilityCost::Composite { .. })
            )
        })
        .expect("Reef's animation ability");
    // Pay with the four basics so the Reef itself stays untapped to block.
    runner.activate(reef, animate).pay_with(&lands).resolve();
    pass_until_prompt_or_empty(&mut runner);
    assert_eq!(pt(&mut runner, reef), (4, 4));
    assert!(!runner.state().objects[&reef].tapped);

    // Lethal for the 4/4 Reef is all 4 damage, so there is no assignment
    // choice to make; the engine may assign it without a prompt.
    if m43_attack_and_block(&mut runner, hulk, &[reef]) {
        assign(&mut runner, &[(reef, 4)], 0).expect("all 4 to the Reef");
        let _ = runner.combat_damage();
    }
    assert_eq!(zone(&runner, reef), Zone::Graveyard);
    assert_eq!(zone(&runner, hulk), Zone::Battlefield);
    assert_eq!(runner.state().objects[&hulk].damage_marked, 0);
    assert_eq!(life(&runner, P1), 20);
}

/// M43(c): two Treefolk tokens (3/4 reach) block: Gearhulk kills one with 4
/// first-strike damage and takes 3 from the other in the regular step,
/// surviving. CR 510.1c, CR 702.7b. The tokens are real: on B's turn B plays a
/// Forest with two Sapling Nurseries out, and each Nursery's landfall makes a
/// Treefolk.
#[test]
fn m43c_gearhulk_vs_two_treefolk_kills_one_and_survives() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let hulk = scenario.add_real_card(P0, GEARHULK, Zone::Battlefield, db);
    scenario.add_real_card(P1, "Sapling Nursery", Zone::Battlefield, db);
    scenario.add_real_card(P1, "Sapling Nursery", Zone::Battlefield, db);
    let forest = scenario.add_real_card(P1, "Forest", Zone::Hand, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    // B's turn: the land drop triggers both Nurseries.
    make_turn(&mut runner, P1);
    let card_id = runner.state().objects[&forest].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: forest,
            card_id,
        })
        .expect("B's land drop");
    settle(&mut runner);
    let treefolk = tokens_named(&runner, P1, "Treefolk");
    assert_eq!(treefolk.len(), 2, "one Treefolk per Nursery");
    for t in &treefolk {
        assert_eq!(pt(&mut runner, *t), (3, 4));
        assert!(
            runner.state().objects[t]
                .keywords
                .iter()
                .any(|k| matches!(k, engine::types::keywords::Keyword::Reach)),
            "the Treefolk has reach"
        );
    }
    let (t1, t2) = (treefolk[0], treefolk[1]);

    // A's turn: Gearhulk attacks, both Treefolk block.
    make_turn(&mut runner, P0);
    assert!(m43_attack_and_block(&mut runner, hulk, &[t1, t2]));
    assign(&mut runner, &[(t1, 4), (t2, 0)], 0).expect("4 to the first Treefolk");
    let _ = runner.combat_damage();
    assert!(
        !runner.state().battlefield.contains(&t1),
        "the first Treefolk died (CR 704.5g; the token then ceases to exist, CR 111.7)"
    );
    assert_eq!(zone(&runner, t2), Zone::Battlefield);
    assert_eq!(runner.state().objects[&hulk].damage_marked, 3);
    assert_eq!(zone(&runner, hulk), Zone::Battlefield);
    assert_eq!(life(&runner, P1), 20);
}

// ---------------------------------------------------------------------------
// M41 Ambitious Augmenter
// ---------------------------------------------------------------------------

const AUGMENTER: &str = "Ambitious Augmenter";

fn set_p1p1(runner: &mut GameRunner, id: ObjectId, n: u32) {
    runner
        .state_mut()
        .objects
        .get_mut(&id)
        .unwrap()
        .counters
        .insert(CounterType::Plus1Plus1, n);
    runner.state_mut().layers_dirty.mark_full();
    eval(runner);
}

fn m41_board(
    with_mike: bool,
) -> (
    GameRunner,
    Option<ObjectId>,
    ObjectId,
    ObjectId,
    ObjectId,
    ObjectId,
) {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mike = with_mike.then(|| scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db));
    let aug = scenario.add_real_card(P0, AUGMENTER, Zone::Battlefield, db);
    for _ in 0..10 {
        scenario.add_real_card(P0, "Forest", Zone::Battlefield, db);
    }
    let recruit = scenario.add_real_card(P0, "Pawpatch Recruit", Zone::Hand, db);
    let surrak = scenario.add_real_card(P0, "Surrak, Elusive Hunter", Zone::Hand, db);
    let ouro = scenario.add_real_card(P0, OUROBOROID, Zone::Hand, db);
    let mut runner = scenario.build();
    eval(&mut runner);
    (runner, mike, aug, recruit, surrak, ouro)
}

/// Cast Pawpatch Recruit paying offspring; check increment is on the stack
/// above it and resolves first. Returns the offspring token.
fn m41_cast_recruit_with_offspring(
    runner: &mut GameRunner,
    aug: ObjectId,
    recruit: ObjectId,
    expect_counters: u32,
) {
    {
        let _ = runner.cast(recruit).accept_optional().commit();
    }
    assert_eq!(
        runner.stack_names(),
        vec!["Pawpatch Recruit".to_string(), AUGMENTER.to_string()],
        "increment (3 mana spent > 1) is above the Recruit spell"
    );
    runner.resolve_top();
    assert_eq!(p1p1(runner, aug), expect_counters);
    assert_eq!(
        zone(runner, recruit),
        Zone::Stack,
        "increment resolved first"
    );
    pass_until_prompt_or_empty(runner);
    assert_priority_empty_stack(runner);
    assert_eq!(zone(runner, recruit), Zone::Battlefield);
    let copies = tokens_named(runner, P0, "Pawpatch Recruit");
    assert_eq!(copies.len(), 1, "offspring made one token copy");
    assert_eq!(pt(runner, copies[0]), (1, 1));
}

/// M41(a)+(b): with Michelangelo, a 3-mana Recruit (offspring paid) triggers
/// increment for 2 counters (3/3) before the Recruit resolves; then a 3-mana
/// Surrak does not trigger it (3 is not greater than 3), but a 4-mana
/// Ouroboroid does (+2 more). CR 702.191a, CR 603.4 (intervening if),
/// CR 702.175a, CR 614.1.
#[test]
fn m41ab_augmenter_increment_with_michelangelo() {
    let (mut runner, _mike, aug, recruit, surrak, ouro) = m41_board(true);
    m41_cast_recruit_with_offspring(&mut runner, aug, recruit, 2);
    assert_eq!(pt(&mut runner, aug), (3, 3));

    {
        let _ = runner.cast(surrak).commit();
    }
    assert_eq!(
        runner.stack_names(),
        vec!["Surrak, Elusive Hunter".to_string()],
        "no increment for 3 mana"
    );
    pass_until_prompt_or_empty(&mut runner);
    assert_eq!(p1p1(&runner, aug), 2);

    {
        let _ = runner.cast(ouro).commit();
    }
    assert_eq!(runner.state().stack.len(), 2, "increment for 4 mana");
    pass_until_prompt_or_empty(&mut runner);
    assert_eq!(p1p1(&runner, aug), 4);
}

/// M41(c): without Michelangelo, the Recruit gives 1 counter (2/2); a 3-mana
/// spell then triggers increment again (3 > 2). CR 702.191a.
#[test]
fn m41c_augmenter_without_michelangelo() {
    let (mut runner, _mike, aug, recruit, surrak, _ouro) = m41_board(false);
    m41_cast_recruit_with_offspring(&mut runner, aug, recruit, 1);
    assert_eq!(pt(&mut runner, aug), (2, 2));
    {
        let _ = runner.cast(surrak).commit();
    }
    assert_eq!(
        runner.state().stack.len(),
        2,
        "3 mana > 2: increment triggers"
    );
    pass_until_prompt_or_empty(&mut runner);
    assert_eq!(p1p1(&runner, aug), 2);
}

/// M41(d): Augmenter with 2 counters is destroyed (Bitter Triumph) while
/// Michelangelo is out: the Fractal is created 0/0 and gets 2 + 1 = 3 counters
/// in the same resolution, so it survives as a 3/3. CR 603.10a (leaves-the-
/// battlefield lookback), CR 704.3 (no SBA mid-resolution), CR 614.1;
/// Augmenter ruling 2026-03-20 (counters are put, not moved).
#[test]
fn m41d_fractal_gets_three_counters_with_michelangelo() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db);
    let aug = scenario.add_real_card(P0, AUGMENTER, Zone::Battlefield, db);
    let triumph = scenario.add_real_card(P1, "Bitter Triumph", Zone::Hand, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    let mut runner = scenario.build();
    set_p1p1(&mut runner, aug, 2);

    give_priority_to_opponent(&mut runner);
    {
        let _ = runner.cast(triumph).target_object(aug).commit();
    }
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(zone(&runner, aug), Zone::Graveyard);
    let fractals = tokens_named(&runner, P0, "Fractal");
    assert_eq!(fractals.len(), 1);
    assert_eq!(p1p1(&runner, fractals[0]), 3);
    assert_eq!(pt(&mut runner, fractals[0]), (3, 3));
}

/// M41(e): Day of Judgment destroys Michelangelo and Augmenter (2 counters)
/// together: Michelangelo is gone when the death trigger resolves, so the
/// Fractal gets exactly 2 counters (2/2). CR 603.10a, CR 614.1 (replacement
/// only from a permanent on the battlefield).
#[test]
fn m41e_day_of_judgment_fractal_gets_exactly_two() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db);
    let aug = scenario.add_real_card(P0, AUGMENTER, Zone::Battlefield, db);
    let doj = scenario.add_real_card(P1, "Day of Judgment", Zone::Hand, db);
    for _ in 0..4 {
        scenario.add_real_card(P1, "Plains", Zone::Battlefield, db);
    }
    let mut runner = scenario.build();
    make_turn(&mut runner, P1);
    set_p1p1(&mut runner, aug, 2);

    runner.cast(doj).resolve();
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(zone(&runner, mike), Zone::Graveyard);
    assert_eq!(zone(&runner, aug), Zone::Graveyard);
    let fractals = tokens_named(&runner, P0, "Fractal");
    assert_eq!(fractals.len(), 1);
    assert_eq!(p1p1(&runner, fractals[0]), 2);
    assert_eq!(pt(&mut runner, fractals[0]), (2, 2));
}

/// M41(f): an Augmenter with no counters dies: no Fractal (intervening if).
/// CR 603.4, CR 603.10a.
#[test]
fn m41f_augmenter_without_counters_makes_no_fractal() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let aug = scenario.add_real_card(P0, AUGMENTER, Zone::Battlefield, db);
    let sheriff = scenario.add_real_card(P1, "Shoot the Sheriff", Zone::Hand, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);
    give_priority_to_opponent(&mut runner);
    runner.cast(sheriff).target_object(aug).resolve();
    pass_until_prompt_or_empty(&mut runner);
    assert_eq!(zone(&runner, aug), Zone::Graveyard);
    assert!(tokens_named(&runner, P0, "Fractal").is_empty());
}

/// M41(g): mana spent is the actual payment: Practiced Offense cast with
/// flashback ({1}{W}) counts as 2, so a 2/2 Augmenter does not increment
/// (2 is not greater than 2), while the same card cast for {2}{W} (3) would.
/// CR 702.191a; Practiced Offense ruling 2026-03-20 (total cost vs mana value).
#[test]
fn m41g_flashback_practiced_offense_counts_two_mana() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let aug = scenario.add_real_card(P0, AUGMENTER, Zone::Battlefield, db);
    let offense = scenario.add_real_card(P0, "Practiced Offense", Zone::Graveyard, db);
    scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    let mut runner = scenario.build();
    set_p1p1(&mut runner, aug, 1);
    assert_eq!(pt(&mut runner, aug), (2, 2));

    {
        let _ = runner
            .cast(offense)
            .target_player(P1)
            .target_object(aug)
            .commit();
    }
    assert_eq!(
        runner.stack_names(),
        vec!["Practiced Offense".to_string()],
        "2 mana spent is not greater than 2: no increment"
    );
    let untapped = runner
        .state()
        .battlefield
        .iter()
        .filter(|id| {
            runner.state().objects[id].name == "Plains" && !runner.state().objects[id].tapped
        })
        .count();
    assert_eq!(untapped, 0, "both Plains paid the flashback cost");
    resolve_offense(&mut runner);
    assert_eq!(p1p1(&runner, aug), 1, "no increment counter");
    assert_eq!(zone(&runner, offense), Zone::Exile, "flashback exiles it");
}

/// Resolve the stack, choosing the first branch (double strike) at Practiced
/// Offense's keyword choice.
fn resolve_offense(runner: &mut GameRunner) {
    for _ in 0..10 {
        pass_until_prompt_or_empty(runner);
        match &runner.state().waiting_for {
            WaitingFor::ChooseOneOfBranch { .. } => {
                runner
                    .act(GameAction::ChooseBranch { index: 0 })
                    .expect("branch accepted");
            }
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return,
            other => panic!("unexpected prompt: {other:?}"),
        }
    }
    panic!("stack never settled");
}

/// M41(g) control: the same Practiced Offense cast from hand for {2}{W} (3 mana
/// spent) does trigger increment on the 2/2 Augmenter, which resolves first.
/// CR 702.191a.
#[test]
fn m41g_hand_cast_practiced_offense_counts_three_mana() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let aug = scenario.add_real_card(P0, AUGMENTER, Zone::Battlefield, db);
    let offense = scenario.add_real_card(P0, "Practiced Offense", Zone::Hand, db);
    add_lands(&mut scenario, P0, "Plains", 3);
    let mut runner = scenario.build();
    set_p1p1(&mut runner, aug, 1);

    {
        let _ = runner
            .cast(offense)
            .target_player(P1)
            .target_object(aug)
            .commit();
    }
    assert_eq!(
        runner.stack_names(),
        vec!["Practiced Offense".to_string(), AUGMENTER.to_string()],
        "3 mana spent is greater than 2: increment"
    );
    resolve_offense(&mut runner);
    assert_eq!(p1p1(&runner, aug), 2);
    assert_eq!(zone(&runner, offense), Zone::Graveyard);
}

// ---------------------------------------------------------------------------
// M17 Pawpatch Recruit and Surrak when the opponent targets
// ---------------------------------------------------------------------------

const RECRUIT: &str = "Pawpatch Recruit";
const SURRAK: &str = "Surrak, Elusive Hunter";

/// Cast `spell` for its controller (who must hold priority) with one object
/// target, through the real pipeline, stopping as soon as the spell is on the
/// stack (any trigger prompts are left for the caller).
fn cast_targeting(runner: &mut GameRunner, spell: ObjectId, target: ObjectId) {
    cast_raw(runner, spell);
    // With a single legal target the engine selects it without a prompt.
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TargetSelection { .. }
    ) {
        assert!(current_slot_targets(runner).contains(&target));
        choose_target(runner, Some(target));
    }
    assert_eq!(zone(runner, spell), Zone::Stack);
    assert!(
        stack_targets_of(runner, spell).contains(&TargetRef::Object(target)),
        "the spell targets {target:?}"
    );
}

/// Targets of the stack entry whose source is `source` (topmost such entry).
fn stack_targets_of(runner: &GameRunner, source: ObjectId) -> Vec<TargetRef> {
    runner
        .state()
        .stack
        .iter()
        .rev()
        .find(|e| e.source_id == source)
        .and_then(|e| e.ability())
        .map(|a| a.targets.clone())
        .unwrap_or_default()
}

/// Answer A's trigger prompts after an opponent's targeting: order them in a
/// non-identity order (reverse) when asked, and point Recruit's trigger at
/// `recruit_target`. Returns whether an ordering prompt was seen.
fn settle_target_triggers(runner: &mut GameRunner, recruit_target: Option<ObjectId>) -> bool {
    let mut ordered = false;
    for _ in 0..10 {
        match &runner.state().waiting_for {
            WaitingFor::OrderTriggers { player, triggers } => {
                assert_eq!(*player, P0, "A controls and orders both triggers");
                let n = triggers.len();
                ordered = true;
                runner
                    .act(GameAction::OrderTriggers {
                        order: (0..n).rev().collect(),
                    })
                    .expect("order accepted");
            }
            WaitingFor::TriggerTargetSelection { player, .. } => {
                assert_eq!(*player, P0);
                let t = recruit_target.expect("Recruit's trigger asked for a target");
                choose_target(runner, Some(t));
            }
            WaitingFor::Priority { .. } => return ordered,
            other => panic!("unexpected prompt: {other:?}"),
        }
    }
    panic!("trigger prompts did not settle");
}

fn m17_board(
    recruit: bool,
    surrak: bool,
    mike: bool,
) -> (
    GameScenario,
    Option<ObjectId>,
    Option<ObjectId>,
    Option<ObjectId>,
) {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let r = recruit.then(|| scenario.add_real_card(P0, RECRUIT, Zone::Battlefield, db));
    let s = surrak.then(|| scenario.add_real_card(P0, SURRAK, Zone::Battlefield, db));
    let m = mike.then(|| scenario.add_real_card(P0, MICHELANGELO, Zone::Battlefield, db));
    scenario.add_real_card(P0, "Forest", Zone::Library, db);
    (scenario, r, s, m)
}

/// M17 (main): B's Shoot the Sheriff targets Surrak. Recruit's and Surrak's
/// triggers both go on the stack above the spell (A orders them); Recruit's
/// targets Michelangelo (2 counters with his replacement); A draws. Then Surrak
/// is destroyed. CR 603.2 + CR 603.3b (triggers go on the stack before the
/// opponent can let the spell resolve), CR 614.1; Recruit ruling 2024-07-26
/// (resolves before the spell).
#[test]
fn m17_shoot_the_sheriff_on_surrak_both_triggers_resolve_first() {
    let db = db();
    let (mut scenario, recruit, surrak, mike) = m17_board(true, true, true);
    let (recruit, surrak, mike) = (recruit.unwrap(), surrak.unwrap(), mike.unwrap());
    let sheriff = scenario.add_real_card(P1, "Shoot the Sheriff", Zone::Hand, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, sheriff, surrak);
    // Recruit's trigger may not target Surrak (the targeted creature).
    let ordered = settle_target_triggers(&mut runner, Some(mike));
    assert!(
        ordered,
        "A is asked to order Recruit's and Surrak's triggers"
    );
    assert_eq!(runner.state().stack.len(), 3);
    let hand0 = hand_len(&runner, P0);

    runner.resolve_top();
    runner.resolve_top();
    assert_eq!(
        zone(&runner, sheriff),
        Zone::Stack,
        "both triggers resolve first"
    );
    assert_eq!(zone(&runner, surrak), Zone::Battlefield);
    assert_eq!(p1p1(&runner, mike), 2);
    assert_eq!(p1p1(&runner, recruit), 0);
    assert_eq!(hand_len(&runner, P0), hand0 + 1, "Surrak drew a card");

    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(zone(&runner, surrak), Zone::Graveyard);
    assert_eq!(pt(&mut runner, mike), (3, 3));
}

/// M17(b): B targets the Recruit itself: Recruit's trigger must target another
/// creature; choosing the Recruit is rejected. CR 115.1 + CR 601.2c via
/// CR 603.3d (targets chosen as the trigger goes on the stack must be legal).
#[test]
fn m17b_recruit_targeted_its_trigger_cannot_target_itself() {
    let db = db();
    let (mut scenario, recruit, surrak, mike) = m17_board(true, true, true);
    let (recruit, _surrak, mike) = (recruit.unwrap(), surrak.unwrap(), mike.unwrap());
    let sheriff = scenario.add_real_card(P1, "Shoot the Sheriff", Zone::Hand, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, sheriff, recruit);
    // Walk to Recruit's target prompt.
    for _ in 0..5 {
        if let WaitingFor::OrderTriggers { triggers, .. } = &runner.state().waiting_for {
            let n = triggers.len();
            runner
                .act(GameAction::OrderTriggers {
                    order: (0..n).rev().collect(),
                })
                .unwrap();
        } else {
            break;
        }
    }
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::TriggerTargetSelection { player: P0, .. }
        ),
        "Recruit's trigger asks A for a target, got {:?}",
        runner.state().waiting_for
    );
    let legal = current_slot_targets(&runner);
    assert!(
        !legal.contains(&recruit),
        "the targeted Recruit is excluded"
    );
    assert!(legal.contains(&mike));
    assert!(
        runner
            .act(GameAction::ChooseTarget {
                target: Some(TargetRef::Object(recruit))
            })
            .is_err(),
        "choosing the targeted Recruit is rejected"
    );
    settle_target_triggers(&mut runner, Some(mike));
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(p1p1(&runner, mike), 2);
    assert_eq!(zone(&runner, recruit), Zone::Graveyard);
}

/// M17(c): the Recruit is A's only creature and is targeted: its trigger has
/// no legal target and is removed; nothing else happens. CR 603.3d.
#[test]
fn m17c_lone_recruit_trigger_has_no_target_and_is_removed() {
    let db = db();
    let (mut scenario, recruit, _, _) = m17_board(true, false, false);
    let recruit = recruit.unwrap();
    let sheriff = scenario.add_real_card(P1, "Shoot the Sheriff", Zone::Hand, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    scenario.add_real_card(P1, "Swamp", Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, sheriff, recruit);
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { .. }),
        "no prompt for a trigger without legal targets, got {:?}",
        runner.state().waiting_for
    );
    assert_eq!(runner.stack_names(), vec!["Shoot the Sheriff".to_string()]);
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(zone(&runner, recruit), Zone::Graveyard);
}

/// M17(d): B's flashed-in Floodpits Drowner's enters ability targets Surrak:
/// both of A's triggers happen (an ability, not just a spell). Surrak ends
/// tapped with a stun counter. CR 603.2 + CR 113.3c (the Drowner's enters
/// ability is a triggered ability, covered by "a spell or ability an opponent
/// controls"), CR 115.1d (it targets as it is put on the stack).
#[test]
fn m17d_floodpits_drowner_ability_targeting_surrak_triggers_both() {
    let db = db();
    let (mut scenario, recruit, surrak, mike) = m17_board(true, true, true);
    let (_recruit, surrak, mike) = (recruit.unwrap(), surrak.unwrap(), mike.unwrap());
    let drowner = scenario.add_real_card(P1, "Floodpits Drowner", Zone::Hand, db);
    scenario.add_real_card(P1, "Island", Zone::Battlefield, db);
    scenario.add_real_card(P1, "Island", Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    give_priority_to_opponent(&mut runner);
    cast_raw(&mut runner, drowner);
    pass_until_prompt_or_empty(&mut runner);
    // Drowner resolved; its enters trigger asks B for a target.
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::TriggerTargetSelection { player: P1, .. }
        ),
        "Drowner's trigger targets, got {:?}",
        runner.state().waiting_for
    );
    choose_target(&mut runner, Some(surrak));
    let hand0 = hand_len(&runner, P0);
    let ordered = settle_target_triggers(&mut runner, Some(mike));
    assert!(ordered);
    assert_eq!(runner.state().stack.len(), 3);
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(p1p1(&runner, mike), 2);
    assert_eq!(hand_len(&runner, P0), hand0 + 1);
    assert!(runner.state().objects[&surrak].tapped);
    assert_eq!(
        runner.state().objects[&surrak]
            .counters
            .get(&CounterType::Stun)
            .copied()
            .unwrap_or(0),
        1
    );
}

/// M17(e) setup: Surrak and Recruit on the battlefield, A casts Michelangelo
/// and B targets the spell with Spell Snare. Returns (runner, recruit, surrak,
/// mike, hand size after the cast).
fn m17e_snare_michelangelo() -> (GameRunner, ObjectId, ObjectId, ObjectId, usize) {
    let db = db();
    let (mut scenario, recruit, surrak, _) = m17_board(true, true, false);
    let (recruit, surrak) = (recruit.unwrap(), surrak.unwrap());
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Hand, db);
    scenario.add_real_card(P0, "Forest", Zone::Battlefield, db);
    scenario.add_real_card(P0, "Forest", Zone::Battlefield, db);
    let snare = scenario.add_real_card(P1, "Spell Snare", Zone::Hand, db);
    scenario.add_real_card(P1, "Island", Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    cast_raw(&mut runner, mike);
    assert_eq!(zone(&runner, mike), Zone::Stack);
    let hand0 = hand_len(&runner, P0);
    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, snare, mike);
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { .. }),
        "no ordering or Recruit target prompt, got {:?}",
        runner.state().waiting_for
    );
    (runner, recruit, surrak, mike, hand0)
}

/// M17(e), Recruit half: a creature *spell* becoming a target does not trigger
/// Pawpatch Recruit ("a creature you control" means a creature permanent), and
/// Spell Snare counters Michelangelo (mana value 2). CR 109.2, CR 701.6a.
#[test]
fn m17e_spell_snare_on_michelangelo_spell_no_recruit_trigger_and_countered() {
    let (mut runner, recruit, surrak, mike, _hand0) = m17e_snare_michelangelo();
    assert!(
        !runner.state().stack.iter().any(|e| e.source_id == recruit),
        "Recruit does not trigger for a creature spell"
    );
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(zone(&runner, mike), Zone::Graveyard, "countered");
    assert_eq!(p1p1(&runner, recruit), 0);
    assert_eq!(p1p1(&runner, surrak), 0);
}

/// M17(e), Surrak half: "Whenever a creature you control or a creature spell
/// you control becomes the target of a spell or ability an opponent controls,
/// draw a card" triggers when the Michelangelo *spell* is targeted, so A draws.
/// CR 603.2 + CR 601.2c (the trigger fires as the target is chosen), CR 109.2
/// (the word "spell" points the description at the stack).
#[test]
fn m17e_surrak_draws_when_opponent_targets_our_creature_spell() {
    let (mut runner, _recruit, surrak, mike, hand0) = m17e_snare_michelangelo();
    assert!(
        runner.state().stack.iter().any(|e| e.source_id == surrak),
        "Surrak's trigger is on the stack above Spell Snare: {:?}",
        runner.stack_names()
    );
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(hand_len(&runner, P0), hand0 + 1, "Surrak drew");
    assert_eq!(zone(&runner, mike), Zone::Graveyard);
}

/// M17(f): A casts Surrak and B targets it with No More Lies: Surrak can't be
/// countered and resolves; A draws nothing (Surrak's trigger only works from
/// the battlefield); No More Lies goes to B's graveyard (it was not "countered
/// this way"). CR 101.2 ("can't" wins), CR 113.6 + CR 113.6g, CR 608.2b.
#[test]
fn m17f_no_more_lies_on_surrak_resolves_and_draws_nothing() {
    let db = db();
    let (mut scenario, _, _, _) = m17_board(false, false, false);
    let surrak = scenario.add_real_card(P0, SURRAK, Zone::Hand, db);
    for _ in 0..3 {
        scenario.add_real_card(P0, "Forest", Zone::Battlefield, db);
    }
    let nml = scenario.add_real_card(P1, "No More Lies", Zone::Hand, db);
    scenario.add_real_card(P1, "Plains", Zone::Battlefield, db);
    scenario.add_real_card(P1, "Island", Zone::Battlefield, db);
    let mut runner = scenario.build();
    eval(&mut runner);

    cast_raw(&mut runner, surrak);
    let hand0 = hand_len(&runner, P0);
    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, nml, surrak);
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { .. }
    ));
    assert_eq!(
        runner.state().stack.len(),
        2,
        "no Surrak trigger from the stack"
    );
    for _ in 0..10 {
        match &runner.state().waiting_for {
            WaitingFor::UnlessPayment { .. } => {
                runner
                    .act(GameAction::PayUnlessCost { pay: false })
                    .expect("decline");
            }
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => pass(&mut runner),
            _ => break,
        }
    }
    assert_priority_empty_stack(&runner);
    assert_eq!(zone(&runner, surrak), Zone::Battlefield);
    assert_eq!(hand_len(&runner, P0), hand0);
    assert_eq!(zone(&runner, nml), Zone::Graveyard);
}

/// M17(g): B's Day of Judgment targets nothing: no Recruit or Surrak trigger.
/// CR 603.2 (the trigger event "becomes the target" does not occur).
#[test]
fn m17g_day_of_judgment_causes_no_triggers() {
    let db = db();
    let (mut scenario, recruit, surrak, mike) = m17_board(true, true, true);
    let doj = scenario.add_real_card(P1, "Day of Judgment", Zone::Hand, db);
    for _ in 0..4 {
        scenario.add_real_card(P1, "Plains", Zone::Battlefield, db);
    }
    let mut runner = scenario.build();
    make_turn(&mut runner, P1);
    eval(&mut runner);
    let hand0 = hand_len(&runner, P0);
    cast_raw(&mut runner, doj);
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { .. }
    ));
    assert_eq!(runner.stack_names(), vec!["Day of Judgment".to_string()]);
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    for id in [recruit.unwrap(), surrak.unwrap(), mike.unwrap()] {
        assert_eq!(zone(&runner, id), Zone::Graveyard);
    }
    assert_eq!(hand_len(&runner, P0), hand0);
}

// ---------------------------------------------------------------------------
// M18 Doorkeeper Thrull / Karn / Torpor Orb
// ---------------------------------------------------------------------------

const THRULL: &str = "Doorkeeper Thrull";
const KARN: &str = "Karn, Argent Defender";
const TORPOR_ORB: &str = "Torpor Orb";

/// Resolve the whole stack, answering ordering with the engine's identity
/// default; used only where no ordering matters. Fails on any other prompt.
fn settle(runner: &mut GameRunner) {
    runner.advance_until_stack_empty();
    assert_priority_empty_stack(runner);
}

/// A scenario on B's (P1's) turn with `hate` (Thrull / Karn / Orb) under A's
/// control. Lands for B are added by the caller.
fn m18_scenario(hate: &str) -> (GameScenario, ObjectId) {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let h = scenario.add_real_card(P0, hate, Zone::Battlefield, db);
    (scenario, h)
}

fn add_lands(scenario: &mut GameScenario, p: PlayerId, name: &str, n: usize) -> Vec<ObjectId> {
    (0..n)
        .map(|_| scenario.add_real_card(p, name, Zone::Battlefield, db()))
        .collect()
}

/// M18(a): under A's Doorkeeper Thrull, B (Momo out) casts Springleaf Drum then
/// Sage of the Skies: Sage's cast trigger still copies it (not an enters
/// trigger), both Sages enter, and Momo does not trigger (stays 1/1).
/// CR 603.6a + CR 603.2 (only abilities that trigger on entering are
/// stopped); Thrull rulings 2024-02-02.
#[test]
fn m18a_thrull_stops_momo_but_not_sage_cast_copy() {
    let db = db();
    let (mut scenario, _thrull) = m18_scenario(THRULL);
    let momo = scenario.add_real_card(P1, "Momo, Friendly Flier", Zone::Battlefield, db);
    let drum = scenario.add_real_card(P1, "Springleaf Drum", Zone::Hand, db);
    let sage = scenario.add_real_card(P1, "Sage of the Skies", Zone::Hand, db);
    add_lands(&mut scenario, P1, "Plains", 4);
    let mut runner = scenario.build();
    make_turn(&mut runner, P1);
    eval(&mut runner);

    runner.cast(drum).resolve();
    settle(&mut runner);
    {
        let _ = runner.cast(sage).commit();
    }
    assert_eq!(
        runner.state().stack.len(),
        2,
        "Sage and its cast trigger are on the stack: {:?}",
        runner.stack_names()
    );
    settle(&mut runner);
    let sages = on_battlefield_named(&runner, "Sage of the Skies");
    assert_eq!(sages.len(), 2, "the original and its token copy");
    assert!(sages.iter().any(|s| runner.state().objects[s].is_token));
    assert_eq!(
        pt(&mut runner, momo),
        (1, 1),
        "Momo's enters trigger is stopped"
    );
}

/// M18(b): B warps Quantum Riddler under Thrull: no enters draw; it is still
/// exiled at the beginning of the end step (warp's exile is a delayed trigger
/// set up by the spell, not an enters trigger). CR 702.185a, CR 603.6a.
#[test]
fn m18b_thrull_stops_riddler_draw_but_warp_still_exiles() {
    let db = db();
    let (mut scenario, _thrull) = m18_scenario(THRULL);
    let riddler = scenario.add_real_card(P1, "Quantum Riddler", Zone::Hand, db);
    add_lands(&mut scenario, P1, "Island", 2);
    scenario.add_real_card(P1, "Island", Zone::Library, db);
    scenario.add_real_card(P1, "Island", Zone::Library, db);
    let mut runner = scenario.build();
    make_turn(&mut runner, P1);
    eval(&mut runner);
    let hand0 = hand_len(&runner, P1);

    runner
        .cast(riddler)
        .alternative_cast(engine::types::actions::AlternativeCastDecision::Alternative)
        .resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, riddler), Zone::Battlefield);
    assert_eq!(hand_len(&runner, P1), hand0 - 1, "no enters draw");

    runner.advance_to_phase(Phase::End);
    runner.advance_until_stack_empty();
    let riddler_in_exile = runner
        .state()
        .exile
        .iter()
        .any(|id| runner.state().objects[id].name == "Quantum Riddler");
    assert!(riddler_in_exile, "CR 702.185a: warp exile still happens");
}

/// M18(c): under Thrull, B's Starfield Shepherd finds nothing (no search) and
/// Nurturing Pixie returns nothing and gets no counter. CR 603.6a.
#[test]
fn m18c_thrull_stops_shepherd_search_and_pixie_bounce() {
    let db = db();
    let (mut scenario, _thrull) = m18_scenario(THRULL);
    let shepherd = scenario.add_real_card(P1, "Starfield Shepherd", Zone::Hand, db);
    let pixie = scenario.add_real_card(P1, "Nurturing Pixie", Zone::Hand, db);
    let drum = scenario.add_real_card(P1, "Springleaf Drum", Zone::Battlefield, db);
    add_lands(&mut scenario, P1, "Plains", 6);
    scenario.add_real_card(P1, "Plains", Zone::Library, db);
    let mut runner = scenario.build();
    make_turn(&mut runner, P1);
    eval(&mut runner);

    let lib0 = runner.state().players[1].library.len();
    {
        let _ = runner
            .cast(shepherd)
            .alternative_cast(engine::types::actions::AlternativeCastDecision::Normal)
            .commit();
    }
    settle(&mut runner);
    assert_eq!(zone(&runner, shepherd), Zone::Battlefield);
    assert_eq!(runner.state().players[1].library.len(), lib0, "no search");

    {
        let _ = runner.cast(pixie).commit();
    }
    settle(&mut runner);
    assert_eq!(zone(&runner, pixie), Zone::Battlefield);
    assert_eq!(zone(&runner, drum), Zone::Battlefield, "nothing bounced");
    assert_eq!(p1p1(&runner, pixie), 0);
}

/// M18(d) body: B's Salt Vampire, Spyglass Siren, Dream Beavers and Floodpits
/// Drowner all enter without their enters abilities triggering. A also has
/// Llanowar Elves, so the Drowner's "tap target creature an opponent
/// controls" would have a target even when the hate card is not a creature
/// (Torpor Orb).
fn m18d_dimir_etbs_do_nothing(hate: &str) {
    let db = db();
    let (mut scenario, hate_id) = m18_scenario(hate);
    let a_card = scenario.add_real_card(P0, "Day of Judgment", Zone::Hand, db);
    let elves = scenario.add_real_card(P0, ELVES, Zone::Battlefield, db);
    let creatures: Vec<ObjectId> = [
        "Salt Vampire",
        "Spyglass Siren",
        "Dream Beavers",
        "Floodpits Drowner",
    ]
    .iter()
    .map(|n| scenario.add_real_card(P1, n, Zone::Hand, db))
    .collect();
    add_lands(&mut scenario, P1, "Swamp", 3);
    add_lands(&mut scenario, P1, "Island", 3);
    scenario.add_real_card(P1, "Island", Zone::Library, db);
    let mut runner = scenario.build();
    make_turn(&mut runner, P1);
    eval(&mut runner);

    for c in &creatures {
        {
            let _ = runner.cast(*c).commit();
        }
        assert_eq!(
            runner.state().stack.len(),
            1,
            "only the creature spell is on the stack"
        );
        settle(&mut runner);
        assert_eq!(zone(&runner, *c), Zone::Battlefield);
        assert!(
            runner.state().stack.is_empty(),
            "no enters trigger after {}",
            runner.state().objects[c].name
        );
    }
    assert_eq!(
        zone(&runner, a_card),
        Zone::Hand,
        "Salt Vampire took nothing"
    );
    assert!(tokens_named(&runner, P1, "Map").is_empty(), "no Map");
    assert_eq!(life(&runner, P0), 20, "Dream Beavers drained nothing");
    assert_eq!(life(&runner, P1), 20);
    for id in [hate_id, elves] {
        let o = &runner.state().objects[&id];
        assert!(!o.tapped, "Drowner tapped nothing ({})", o.name);
        assert!(o.counters.is_empty(), "no stun counter on {}", o.name);
    }
}

/// M18(d) with Doorkeeper Thrull. CR 603.6a; Thrull rulings 2024-02-02.
#[test]
fn m18d_thrull_stops_dimir_enters_abilities() {
    m18d_dimir_etbs_do_nothing(THRULL);
}

/// M18(d) with Karn, Argent Defender (same ability). CR 603.6a; Karn rulings
/// 2026-08-21.
#[test]
fn m18d_karn_stops_dimir_enters_abilities() {
    m18d_dimir_etbs_do_nothing(KARN);
}

/// M18(d) with Torpor Orb ("Creatures entering don't cause abilities to
/// trigger"): it stops the creatures' own enters abilities too. CR 603.6a;
/// Torpor Orb rulings 2024-04-12.
#[test]
fn m18d_torpor_orb_stops_dimir_enters_abilities() {
    m18d_dimir_etbs_do_nothing(TORPOR_ORB);
}

/// M18(e): under Thrull, B casts Superior Spider-Man (paid with UUBB) with
/// Deceit in a graveyard: he may still enter as a copy (a replacement effect),
/// but the copied Deceit's enters abilities do not trigger. CR 614.1c +
/// CR 707.9 (enter as a copy), CR 603.6a. The reflexive "exile that card"
/// is needs-judge (plan question 2) and is not asserted here.
#[test]
fn m18e_thrull_spider_man_still_copies_deceit_without_its_etbs() {
    let db = db();
    let (mut scenario, thrull) = m18_scenario(THRULL);
    let a_card = scenario.add_real_card(P0, "Day of Judgment", Zone::Hand, db);
    let spidey = scenario.add_real_card(P1, "Superior Spider-Man", Zone::Hand, db);
    let deceit = scenario.add_real_card(P1, "Deceit", Zone::Graveyard, db);
    let mut lands = add_lands(&mut scenario, P1, "Island", 2);
    lands.extend(add_lands(&mut scenario, P1, "Swamp", 2));
    let mut runner = scenario.build();
    make_turn(&mut runner, P1);
    eval(&mut runner);

    {
        let _ = runner.cast(spidey).commit();
    }
    for _ in 0..20 {
        match &runner.state().waiting_for {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } => pass(&mut runner),
            WaitingFor::ReplacementChoice { candidates, .. } => {
                let idx = candidates
                    .iter()
                    .position(|c| c.description != "Decline")
                    .expect("copy offer");
                runner
                    .act(GameAction::ChooseReplacement { index: idx })
                    .expect("accept copy");
            }
            WaitingFor::CopyTargetChoice { valid_targets, .. } => {
                assert!(valid_targets.contains(&deceit));
                runner
                    .act(GameAction::ChooseTarget {
                        target: Some(TargetRef::Object(deceit)),
                    })
                    .expect("copy Deceit");
            }
            // Reflexive exile of the copied card: needs judge; let it happen
            // either way without asserting.
            WaitingFor::OptionalEffectChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalEffect { accept: true })
                    .unwrap();
            }
            other => panic!("unexpected prompt: {other:?}"),
        }
    }
    assert_eq!(zone(&runner, spidey), Zone::Battlefield);
    eval(&mut runner);
    let obj = &runner.state().objects[&spidey];
    assert_eq!(obj.name, "Superior Spider-Man");
    assert!(
        obj.card_types.subtypes.iter().any(|s| s == "Elemental"),
        "copied Deceit"
    );
    assert_eq!((obj.power, obj.toughness), (Some(4), Some(4)));
    // Neither Deceit enters ability did anything (both conditions were met:
    // UU and BB were spent).
    assert_eq!(zone(&runner, a_card), Zone::Hand, "no discard");
    assert_eq!(zone(&runner, thrull), Zone::Battlefield, "no bounce");
}

/// M18(f): Thrull stops A's own triggers too: Michelangelo makes no Mutagen;
/// Guiding Hydra (X=2) still enters with 3 counters (an "enters with"
/// replacement, modified by Michelangelo); Pawpatch Recruit with offspring paid
/// makes no token. CR 603.6a, CR 614.1c, CR 603.6d; Thrull ruling 2024-02-02
/// (replacement effects are unaffected).
#[test]
fn m18f_thrull_stops_our_own_etbs_but_not_enters_with_counters() {
    let db = db();
    let (mut scenario, _thrull) = m18_scenario(THRULL);
    let mike = scenario.add_real_card(P0, MICHELANGELO, Zone::Hand, db);
    let hydra = scenario.add_real_card(P0, GUIDING_HYDRA, Zone::Hand, db);
    let recruit = scenario.add_real_card(P0, RECRUIT, Zone::Hand, db);
    add_lands(&mut scenario, P0, "Forest", 5);
    add_lands(&mut scenario, P0, "Plains", 3);
    let mut runner = scenario.build();
    eval(&mut runner);

    runner.cast(mike).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, mike), Zone::Battlefield);
    assert!(
        tokens_named(&runner, P0, "Mutagen").is_empty(),
        "no Mutagen"
    );

    runner.cast(hydra).x(2).resolve();
    settle(&mut runner);
    assert_eq!(p1p1(&runner, hydra), 3, "enters with 2 + 1 counters");

    {
        let _ = runner.cast(recruit).accept_optional().commit();
    }
    settle(&mut runner);
    assert_eq!(zone(&runner, recruit), Zone::Battlefield);
    assert!(
        tokens_named(&runner, P0, RECRUIT).is_empty(),
        "no offspring token"
    );
}

/// M18(g): lands are not stopped: with Thrull out, A's land drop triggers
/// Sazh's Chocobo and Mossborn Hydra landfall, and Earthbender Ascension (an
/// enchantment) still gets its own enters trigger. CR 603.6a; Thrull ruling
/// 2024-02-02 (nonartifact, noncreature lands still trigger).
#[test]
fn m18g_thrull_does_not_stop_landfall_or_enchantment_etb() {
    let db = db();
    let (mut scenario, _thrull) = m18_scenario(THRULL);
    let chocobo = scenario.add_real_card(P0, "Sazh's Chocobo", Zone::Battlefield, db);
    let mossborn = scenario.add_real_card(P0, "Mossborn Hydra", Zone::Battlefield, db);
    let forest_in_hand = scenario.add_real_card(P0, "Forest", Zone::Hand, db);
    let ascension = scenario.add_real_card(P0, "Earthbender Ascension", Zone::Hand, db);
    let lands = add_lands(&mut scenario, P0, "Forest", 3);
    scenario.add_real_card(P0, "Forest", Zone::Library, db);
    let mut runner = scenario.build();
    set_p1p1(&mut runner, mossborn, 1);
    let card_id = runner.state().objects[&forest_in_hand].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: forest_in_hand,
            card_id,
        })
        .expect("land drop");
    settle(&mut runner);
    assert_eq!(p1p1(&runner, chocobo), 1, "Chocobo landfall");
    assert_eq!(p1p1(&runner, mossborn), 2, "Mossborn doubled");

    let outcome = runner
        .cast(ascension)
        .target_object(lands[0])
        .search_first_legal()
        .resolve();
    drop(outcome);
    settle(&mut runner);
    assert_eq!(zone(&runner, ascension), Zone::Battlefield);
    eval(&mut runner);
    let earthbent = &runner.state().objects[&lands[0]];
    assert!(
        earthbent
            .card_types
            .core_types
            .contains(&engine::types::card_type::CoreType::Creature),
        "Ascension's enters trigger earthbent the Forest"
    );
    assert_eq!(p1p1(&runner, lands[0]), 2);
    assert_eq!(
        p1p1(&runner, chocobo),
        2,
        "searched basic land: landfall again"
    );
}

/// M18(h): B casts Pinnacle Starcage (an artifact). With A's Thrull: no exile
/// trigger, A's Llanowar Elves stay. With Torpor Orb instead (creatures only):
/// Starcage's trigger happens and exiles the Elves (and the Orb, an artifact
/// with mana value 2). CR 603.6a; Orb rulings 2024-04-12.
#[test]
fn m18h_starcage_stopped_by_thrull_but_not_by_torpor_orb() {
    for (hate, stopped) in [(THRULL, true), (TORPOR_ORB, false)] {
        let db = db();
        let (mut scenario, hate_id) = m18_scenario(hate);
        let elves = scenario.add_real_card(P0, ELVES, Zone::Battlefield, db);
        let starcage = scenario.add_real_card(P1, "Pinnacle Starcage", Zone::Hand, db);
        add_lands(&mut scenario, P1, "Plains", 3);
        let mut runner = scenario.build();
        make_turn(&mut runner, P1);
        eval(&mut runner);

        {
            let _ = runner.cast(starcage).commit();
        }
        settle(&mut runner);
        assert_eq!(zone(&runner, starcage), Zone::Battlefield);
        if stopped {
            assert_eq!(
                zone(&runner, elves),
                Zone::Battlefield,
                "{hate}: no trigger"
            );
            assert_eq!(zone(&runner, hate_id), Zone::Battlefield);
        } else {
            assert_eq!(
                zone(&runner, elves),
                Zone::Exile,
                "{hate}: Starcage triggers"
            );
            assert_eq!(zone(&runner, hate_id), Zone::Exile);
        }
    }
}

/// M18(i): timing. B casts Salt Vampire; A flashes in Thrull in response to
/// the creature spell: Vampire enters with no trigger. If A instead waits until
/// the Vampire's enters trigger is on the stack, it resolves normally.
/// CR 603.2 + CR 603.6a (whether the ability triggers is checked as the event
/// happens), CR 113.7a (a triggered ability exists independently of its source).
#[test]
fn m18i_thrull_timing_vs_salt_vampire() {
    for thrull_before_entry in [true, false] {
        let db = db();
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        let thrull = scenario.add_real_card(P0, THRULL, Zone::Hand, db);
        let a_card = scenario.add_real_card(P0, "Day of Judgment", Zone::Hand, db);
        add_lands(&mut scenario, P0, "Plains", 2);
        scenario.add_real_card(P0, "Plains", Zone::Library, db);
        let vampire = scenario.add_real_card(P1, "Salt Vampire", Zone::Hand, db);
        add_lands(&mut scenario, P1, "Swamp", 2);
        let mut runner = scenario.build();
        make_turn(&mut runner, P1);
        eval(&mut runner);

        cast_raw(&mut runner, vampire);
        if thrull_before_entry {
            give_priority_to_opponent(&mut runner);
            cast_raw(&mut runner, thrull);
            pass_until_prompt_or_empty(&mut runner);
            assert_eq!(zone(&runner, thrull), Zone::Battlefield);
            assert_eq!(zone(&runner, vampire), Zone::Battlefield);
            assert_priority_empty_stack(&runner);
            assert_eq!(zone(&runner, a_card), Zone::Hand);
        } else {
            // Resolve the Vampire spell; stop once its trigger is on the stack.
            for _ in 0..6 {
                if zone(&runner, vampire) == Zone::Battlefield {
                    break;
                }
                pass(&mut runner);
            }
            assert_eq!(zone(&runner, vampire), Zone::Battlefield);
            assert_eq!(
                runner.stack_names(),
                vec!["Salt Vampire".to_string()],
                "the enters trigger is waiting"
            );
            give_priority_to_opponent(&mut runner);
            cast_raw(&mut runner, thrull);
            // Resolve Thrull, then the Vampire's trigger; B picks A's card.
            for _ in 0..20 {
                match &runner.state().waiting_for {
                    WaitingFor::Priority { .. } if runner.state().stack.is_empty() => break,
                    WaitingFor::Priority { .. } => pass(&mut runner),
                    WaitingFor::OptionalEffectChoice { .. } => {
                        runner
                            .act(GameAction::DecideOptionalEffect { accept: true })
                            .unwrap();
                    }
                    WaitingFor::RevealChoice { .. }
                    | WaitingFor::EffectZoneChoice { .. }
                    | WaitingFor::ChooseFromZoneChoice { .. } => {
                        runner
                            .act(GameAction::SelectCards {
                                cards: vec![a_card],
                            })
                            .expect("B picks Day of Judgment");
                    }
                    other => panic!("unexpected prompt: {other:?}"),
                }
            }
            assert_eq!(zone(&runner, thrull), Zone::Battlefield);
            assert_eq!(
                zone(&runner, a_card),
                Zone::Exile,
                "the trigger resolved normally"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// M44 Sheltered by Ghosts and Seam Rip
// ---------------------------------------------------------------------------

const SHELTERED: &str = "Sheltered by Ghosts";
const SEAM_RIP: &str = "Seam Rip";
const CHOCOBO: &str = "Sazh's Chocobo";
const CURIOSITY: &str = "Enduring Curiosity";

/// Resolve the stack answering "unless pays" prompts with `pay` and nothing
/// else; returns how many unless prompts were seen.
fn settle_with_unless(runner: &mut GameRunner, pay: bool) -> usize {
    let mut seen = 0;
    for _ in 0..40 {
        match &runner.state().waiting_for {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return seen,
            WaitingFor::Priority { .. } => pass(runner),
            WaitingFor::UnlessPayment { player, .. } => {
                assert_eq!(*player, P1, "the targeting opponent decides on ward");
                seen += 1;
                runner
                    .act(GameAction::PayUnlessCost { pay })
                    .expect("unless answer accepted");
            }
            other => panic!("unexpected prompt: {other:?}"),
        }
    }
    panic!("stack never settled");
}

/// A's turn: Chocobo + Plains x2 + Sheltered by Ghosts; B: Enduring Curiosity
/// and `b_lands` Plains plus Get Lost. A casts Sheltered by Ghosts on the
/// Chocobo, its trigger exiles Curiosity. Returns ids.
fn m44_sheltered_board(b_lands: usize) -> (GameRunner, ObjectId, ObjectId, ObjectId, ObjectId) {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let chocobo = scenario.add_real_card(P0, CHOCOBO, Zone::Battlefield, db);
    let aura = scenario.add_real_card(P0, SHELTERED, Zone::Hand, db);
    add_lands(&mut scenario, P0, "Plains", 2);
    let curiosity = scenario.add_real_card(P1, CURIOSITY, Zone::Battlefield, db);
    let get_lost = scenario.add_real_card(P1, "Get Lost", Zone::Hand, db);
    add_lands(&mut scenario, P1, "Plains", b_lands);
    let mut runner = scenario.build();
    eval(&mut runner);

    {
        let _ = runner.cast(aura).target_object(chocobo).commit();
    }
    pass_until_prompt_or_empty(&mut runner);
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TriggerTargetSelection { .. }
    ) {
        choose_target(&mut runner, Some(curiosity));
    }
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    (runner, chocobo, aura, curiosity, get_lost)
}

/// M44(a): Sheltered by Ghosts on Sazh's Chocobo exiles B's Enduring
/// Curiosity; the Chocobo is 1/1 with lifelink and ward {2}. CR 610.3,
/// CR 702.21a, CR 702.15b.
#[test]
fn m44a_sheltered_by_ghosts_exiles_curiosity_and_grants_ward() {
    let (mut runner, chocobo, aura, curiosity, _) = m44_sheltered_board(2);
    assert_eq!(zone(&runner, curiosity), Zone::Exile);
    assert_eq!(zone(&runner, aura), Zone::Battlefield);
    assert_eq!(pt(&mut runner, chocobo), (1, 1));
    let kws = &runner.state().objects[&chocobo].keywords;
    assert!(kws
        .iter()
        .any(|k| matches!(k, engine::types::keywords::Keyword::Lifelink)));
    assert!(
        kws.iter()
            .any(|k| matches!(k, engine::types::keywords::Keyword::Ward(_))),
        "ward {{2}}: {kws:?}"
    );
}

/// M44(b) part 1: B (two Plains) casts Get Lost on the Chocobo. Both Plains
/// pay for Get Lost, so when ward asks for {2} B has nothing to pay with
/// (CR 118.3): B tries to pay anyway, no mana is spent, and Get Lost is
/// countered (CR 702.21a, CR 118.12). The Chocobo and its aura stay and
/// Enduring Curiosity stays exiled.
#[test]
fn m44b_get_lost_without_ward_mana_is_countered() {
    let (mut runner, chocobo, aura, curiosity, get_lost) = m44_sheltered_board(2);
    let b_plains: Vec<ObjectId> = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let o = &runner.state().objects[id];
            o.controller == P1 && o.name == "Plains"
        })
        .collect();
    assert_eq!(b_plains.len(), 2);
    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, get_lost, chocobo);
    let all_tapped =
        |runner: &GameRunner| b_plains.iter().all(|id| runner.state().objects[id].tapped);
    assert!(all_tapped(&runner), "both Plains paid for Get Lost");

    pass_until_prompt_or_empty(&mut runner);
    let WaitingFor::UnlessPayment { player, .. } = runner.state().waiting_for else {
        panic!(
            "expected the ward payment prompt, got {:?}",
            runner.state().waiting_for
        );
    };
    assert_eq!(player, P1, "the targeting opponent decides on ward");
    assert_eq!(runner.state().players[1].mana_pool.total(), 0);
    // B answers "pay" with nothing to pay with. The engine accepts the answer
    // and treats it as declining: the payment fails, nothing is spent and the
    // prompt closes. An engine that refused the answer instead would leave
    // the prompt open, and B then declines. Either way the outcome below must
    // hold.
    let _ = runner.act(GameAction::PayUnlessCost { pay: true });
    if matches!(runner.state().waiting_for, WaitingFor::UnlessPayment { .. }) {
        runner
            .act(GameAction::PayUnlessCost { pay: false })
            .expect("B declines");
    }
    settle(&mut runner);

    assert!(all_tapped(&runner), "no Plains untapped");
    assert_eq!(
        runner.state().players[1].mana_pool.total(),
        0,
        "no mana was spent or added"
    );
    assert_eq!(
        zone(&runner, get_lost),
        Zone::Graveyard,
        "Get Lost countered"
    );
    assert_eq!(zone(&runner, chocobo), Zone::Battlefield);
    assert_eq!(runner.state().objects[&chocobo].damage_marked, 0);
    assert_eq!(zone(&runner, aura), Zone::Battlefield);
    assert_eq!(zone(&runner, curiosity), Zone::Exile);
    assert!(tokens_named(&runner, P0, "Map").is_empty(), "no Maps for A");
}

/// M44(b) part 2: B (4 lands) pays ward: the Chocobo is destroyed (A gets two
/// Maps), Sheltered by Ghosts goes to the graveyard, and Enduring Curiosity
/// returns at once under B's control as a new 4/3 enchantment creature.
/// CR 704.5m, CR 610.3 + CR 610.3c (returns under its owner's control),
/// CR 400.7; Sheltered by Ghosts ruling 2024-09-20.
#[test]
fn m44b_get_lost_paying_ward_returns_curiosity() {
    let (mut runner, chocobo, aura, curiosity, get_lost) = m44_sheltered_board(4);
    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, get_lost, chocobo);
    let seen = settle_with_unless(&mut runner, true);
    assert_eq!(seen, 1, "B was asked to pay ward");
    assert_eq!(zone(&runner, chocobo), Zone::Graveyard);
    assert_eq!(zone(&runner, aura), Zone::Graveyard);
    assert_eq!(tokens_named(&runner, P0, "Map").len(), 2);
    let back = on_battlefield_named(&runner, CURIOSITY);
    assert_eq!(back.len(), 1, "Curiosity returned");
    let back = back[0];
    let _ = curiosity;
    assert_eq!(runner.state().objects[&back].controller, P1);
    assert_eq!(pt(&mut runner, back), (4, 3));
    let types = &runner.state().objects[&back].card_types.core_types;
    assert!(types.contains(&engine::types::card_type::CoreType::Creature));
    assert!(types.contains(&engine::types::card_type::CoreType::Enchantment));
}

/// M44(c): Seam Rip exiling a token (B's Map from Spyglass Siren): the token
/// ceases to exist; when Seam Rip later leaves, nothing returns. CR 111.7,
/// CR 610.3; Seam Rip ruling 2025-07-25.
#[test]
fn m44c_seam_rip_on_a_token_nothing_returns() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let rip = scenario.add_real_card(P0, SEAM_RIP, Zone::Hand, db);
    add_lands(&mut scenario, P0, "Plains", 1);
    let siren = scenario.add_real_card(P1, "Spyglass Siren", Zone::Hand, db);
    let get_lost = scenario.add_real_card(P1, "Get Lost", Zone::Hand, db);
    add_lands(&mut scenario, P1, "Island", 1);
    add_lands(&mut scenario, P1, "Plains", 2);
    let mut runner = scenario.build();
    // B's turn: Siren makes a Map.
    make_turn(&mut runner, P1);
    runner.cast(siren).resolve();
    settle(&mut runner);
    let maps = tokens_named(&runner, P1, "Map");
    assert_eq!(maps.len(), 1);
    let map = maps[0];
    // Setup: now it is A's turn.
    make_turn(&mut runner, P0);

    {
        let _ = runner.cast(rip).commit();
    }
    pass_until_prompt_or_empty(&mut runner);
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TriggerTargetSelection { .. }
    ) {
        assert!(current_slot_targets(&runner).contains(&map));
        choose_target(&mut runner, Some(map));
    }
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert!(tokens_named(&runner, P1, "Map").is_empty());
    let map_in_exile = runner.state().exile.iter().any(|id| *id == map);
    assert!(!map_in_exile, "CR 111.7: the token ceased to exist");

    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, get_lost, rip);
    settle(&mut runner);
    assert_eq!(zone(&runner, rip), Zone::Graveyard);
    assert!(
        tokens_named(&runner, P1, "Map").is_empty(),
        "nothing returns"
    );
}

/// A's turn: Seam Rip in hand + Plains; `b_cards` on B's battlefield. A casts
/// Seam Rip targeting `victim`.
fn m44_rip(
    victim_name: &str,
    victim_counters: u32,
    b_extra: &[&str],
    b_hand: &[&str],
    b_lands: usize,
) -> (GameRunner, ObjectId, ObjectId, Vec<ObjectId>, Vec<ObjectId>) {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let rip = scenario.add_real_card(P0, SEAM_RIP, Zone::Hand, db);
    add_lands(&mut scenario, P0, "Plains", 1);
    let victim = scenario.add_real_card(P1, victim_name, Zone::Battlefield, db);
    let extra: Vec<ObjectId> = b_extra
        .iter()
        .map(|n| scenario.add_real_card(P1, n, Zone::Battlefield, db))
        .collect();
    let hand: Vec<ObjectId> = b_hand
        .iter()
        .map(|n| scenario.add_real_card(P1, n, Zone::Hand, db))
        .collect();
    add_lands(&mut scenario, P1, "Plains", b_lands);
    let mut runner = scenario.build();
    set_p1p1(&mut runner, victim, victim_counters);
    {
        let _ = runner.cast(rip).commit();
    }
    pass_until_prompt_or_empty(&mut runner);
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TriggerTargetSelection { .. }
    ) {
        choose_target(&mut runner, Some(victim));
    }
    pass_until_prompt_or_empty(&mut runner);
    assert_priority_empty_stack(&runner);
    assert_eq!(zone(&runner, victim), Zone::Exile);
    (runner, rip, victim, extra, hand)
}

fn graveyard_named(runner: &GameRunner, p: PlayerId, name: &str) -> Vec<ObjectId> {
    runner.state().players[p.0 as usize]
        .graveyard
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == name)
        .collect()
}

/// M44(d): A's Seam Rip exiles B's Guiding Hydra with 3 counters (mana value 1,
/// X is 0 off the stack). B destroys Seam Rip with Curious Farm Animals: the
/// Hydra returns with X=0 as a 1/0 and dies, even with B's Michelangelo out
/// (zero counters are not "one or more"). CR 202.3e, CR 107.3m (only a
/// resolving spell carries its X into "enters with X"), CR 610.3, CR 400.7,
/// CR 704.5f (toughness 0: put into the graveyard) + CR 704.3 (checked before
/// any player receives priority); Seam Rip ruling 2025-07-25; Michelangelo
/// text ("one or more").
#[test]
fn m44d_seam_rip_hydra_returns_as_one_zero_and_dies() {
    let (mut runner, rip, _hydra, extra, _) = m44_rip(
        GUIDING_HYDRA,
        3,
        &[MICHELANGELO, "Curious Farm Animals"],
        &[],
        2,
    );
    let animals = extra[1];
    give_priority_to_opponent(&mut runner);
    let idx = runner.state().objects[&animals]
        .abilities
        .iter()
        .position(|a| a.cost.is_some())
        .expect("Farm Animals' activated ability");
    runner.activate(animals, idx).target_object(rip).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, rip), Zone::Graveyard);
    assert!(
        !runner
            .state()
            .exile
            .iter()
            .any(|id| runner.state().objects[id].name == GUIDING_HYDRA),
        "the Hydra left exile"
    );
    assert!(on_battlefield_named(&runner, GUIDING_HYDRA).is_empty());
    assert_eq!(
        graveyard_named(&runner, P1, GUIDING_HYDRA).len(),
        1,
        "the returned Hydra entered with no counters and died"
    );
}

/// M44(e): Seam Rip exiles B's Sazh's Chocobo with 4 counters; B destroys Seam
/// Rip with Get Lost: the Chocobo returns as a new 0/1 with no counters.
/// CR 400.7, CR 610.3; Seam Rip ruling 2025-07-25.
#[test]
fn m44e_seam_rip_chocobo_returns_without_counters() {
    let (mut runner, rip, _chocobo, _, hand) = m44_rip(CHOCOBO, 4, &[], &["Get Lost"], 2);
    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, hand[0], rip);
    settle(&mut runner);
    assert_eq!(zone(&runner, rip), Zone::Graveyard);
    let back = on_battlefield_named(&runner, CHOCOBO);
    assert_eq!(back.len(), 1);
    assert_eq!(runner.state().objects[&back[0]].controller, P1);
    assert_eq!(p1p1(&runner, back[0]), 0);
    assert_eq!(pt(&mut runner, back[0]), (0, 1));
}

/// M44(f): Seam Rip's target legality. B (on B's turn) casts Springleaf Drum,
/// Michelangelo (Mutagen token) and Sage of the Skies (copied: a Sage token),
/// and Earthbender Ascension (earthbends a Forest). On A's turn Seam Rip may
/// target Michelangelo, Momo, Springleaf Drum and the Mutagen token (MV 0),
/// but not Mossborn Hydra (MV 3), the Sage token (MV 3, copied mana cost) or
/// the earthbent land (a land). CR 202.3e, CR 707.2 (a copy has the copied
/// mana cost), CR 701.66a. The plan's Treasure token is replaced by the
/// Mutagen token (same point: a token with mana value 0).
#[test]
fn m44f_seam_rip_target_legality() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let rip = scenario.add_real_card(P0, SEAM_RIP, Zone::Hand, db);
    add_lands(&mut scenario, P0, "Plains", 1);
    let momo = scenario.add_real_card(P1, "Momo, Friendly Flier", Zone::Battlefield, db);
    let mossborn = scenario.add_real_card(P1, "Mossborn Hydra", Zone::Battlefield, db);
    let drum = scenario.add_real_card(P1, "Springleaf Drum", Zone::Hand, db);
    let mike = scenario.add_real_card(P1, MICHELANGELO, Zone::Hand, db);
    let sage = scenario.add_real_card(P1, "Sage of the Skies", Zone::Hand, db);
    let ascension = scenario.add_real_card(P1, "Earthbender Ascension", Zone::Hand, db);
    let forests = add_lands(&mut scenario, P1, "Forest", 5);
    add_lands(&mut scenario, P1, "Plains", 4);
    scenario.add_real_card(P1, "Forest", Zone::Library, db);
    let mut runner = scenario.build();
    make_turn(&mut runner, P1);

    runner.cast(drum).resolve();
    settle(&mut runner);
    runner.cast(mike).resolve();
    settle(&mut runner);
    runner.cast(sage).resolve();
    settle(&mut runner);
    runner
        .cast(ascension)
        .target_object(forests[0])
        .search_first_legal()
        .resolve();
    settle(&mut runner);
    eval(&mut runner);
    let mutagen = tokens_named(&runner, P1, "Mutagen");
    assert_eq!(mutagen.len(), 1);
    let sage_token: Vec<ObjectId> = tokens_named(&runner, P1, "Sage of the Skies");
    assert_eq!(sage_token.len(), 1, "Sage copied itself");
    assert!(runner.state().objects[&forests[0]]
        .card_types
        .core_types
        .contains(&engine::types::card_type::CoreType::Creature));

    make_turn(&mut runner, P0);
    {
        let _ = runner.cast(rip).commit();
    }
    pass_until_prompt_or_empty(&mut runner);
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::TriggerTargetSelection { player: P0, .. }
        ),
        "Seam Rip's trigger asks for a target, got {:?}",
        runner.state().waiting_for
    );
    let legal = current_slot_targets(&runner);
    for (id, what) in [
        (mike, "Michelangelo"),
        (momo, "Momo"),
        (drum, "Springleaf Drum"),
        (mutagen[0], "Mutagen token"),
    ] {
        assert!(legal.contains(&id), "{what} is a legal target");
    }
    for (id, what) in [
        (mossborn, "Mossborn Hydra"),
        (sage_token[0], "Sage token"),
        (forests[0], "earthbent Forest"),
        (ascension, "Earthbender Ascension (MV 3)"),
    ] {
        assert!(!legal.contains(&id), "{what} is not a legal target");
        assert!(
            runner
                .act(GameAction::ChooseTarget {
                    target: Some(TargetRef::Object(id))
                })
                .is_err(),
            "choosing {what} is rejected"
        );
    }
    choose_target(&mut runner, Some(mike));
    settle(&mut runner);
    assert_eq!(zone(&runner, mike), Zone::Exile);
}

/// M44(g): the enchanted creature is killed in response to Sheltered by
/// Ghosts' trigger: the Aura goes to the graveyard first, so the trigger exiles
/// nothing. CR 704.5m, CR 610.3b; Sheltered by Ghosts ruling 2024-09-20.
#[test]
fn m44g_aura_gone_before_trigger_resolves_exiles_nothing() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let chocobo = scenario.add_real_card(P0, CHOCOBO, Zone::Battlefield, db);
    let aura = scenario.add_real_card(P0, SHELTERED, Zone::Hand, db);
    add_lands(&mut scenario, P0, "Plains", 2);
    let curiosity = scenario.add_real_card(P1, CURIOSITY, Zone::Battlefield, db);
    let sheriff = scenario.add_real_card(P1, "Shoot the Sheriff", Zone::Hand, db);
    add_lands(&mut scenario, P1, "Swamp", 4);
    let mut runner = scenario.build();
    eval(&mut runner);

    {
        let _ = runner.cast(aura).target_object(chocobo).commit();
    }
    // Resolve the Aura spell only; stop with its trigger on the stack.
    for _ in 0..6 {
        if zone(&runner, aura) == Zone::Battlefield {
            break;
        }
        pass(&mut runner);
    }
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TriggerTargetSelection { .. }
    ) {
        choose_target(&mut runner, Some(curiosity));
    }
    assert_eq!(runner.state().stack.len(), 1, "the exile trigger waits");
    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, sheriff, chocobo);
    settle_with_unless(&mut runner, true);
    assert_eq!(zone(&runner, chocobo), Zone::Graveyard);
    assert_eq!(zone(&runner, aura), Zone::Graveyard);
    assert_eq!(
        zone(&runner, curiosity),
        Zone::Battlefield,
        "nothing exiled"
    );
}

// ---------------------------------------------------------------------------
// M49 Meltstrider's Resolve
// ---------------------------------------------------------------------------

const RESOLVE: &str = "Meltstrider's Resolve";

/// A: Ouroboroid with 2 counters (3/5), Forest, Meltstrider's Resolve in hand.
/// B: Salt Vampire and `b_extra`.
fn m49_board(
    b_extra: &[&str],
    b_hand: &[&str],
    b_lands: &[&str],
) -> (GameRunner, ObjectId, ObjectId, ObjectId, Vec<ObjectId>) {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let ouro = scenario.add_real_card(P0, OUROBOROID, Zone::Battlefield, db);
    add_lands(&mut scenario, P0, "Forest", 1);
    let aura = scenario.add_real_card(P0, RESOLVE, Zone::Hand, db);
    let vampire = scenario.add_real_card(P1, "Salt Vampire", Zone::Battlefield, db);
    let mut other: Vec<ObjectId> = b_extra
        .iter()
        .map(|n| scenario.add_real_card(P1, n, Zone::Battlefield, db))
        .collect();
    other.extend(
        b_hand
            .iter()
            .map(|n| scenario.add_real_card(P1, n, Zone::Hand, db)),
    );
    for l in b_lands {
        scenario.add_real_card(P1, l, Zone::Battlefield, db);
    }
    let mut runner = scenario.build();
    set_p1p1(&mut runner, ouro, 2);
    (runner, ouro, aura, vampire, other)
}

/// Cast the Aura on Ouroboroid and resolve it, stopping with the enters
/// trigger's target prompt or on the stack.
fn m49_cast_resolve_aura(runner: &mut GameRunner, ouro: ObjectId, aura: ObjectId) {
    {
        let _ = runner.cast(aura).target_object(ouro).commit();
    }
    for _ in 0..6 {
        if zone(runner, aura) != Zone::Stack {
            break;
        }
        pass(runner);
    }
}

/// Answer the "up to one target" prompt of the Resolve's trigger.
fn m49_choose_fight_target(runner: &mut GameRunner, target: Option<ObjectId>) {
    match &runner.state().waiting_for {
        WaitingFor::TriggerTargetSelection { .. } => choose_target(runner, target),
        WaitingFor::MultiTargetSelection { .. } => {
            runner
                .act(GameAction::SelectCards {
                    cards: target.into_iter().collect(),
                })
                .expect("up-to-one target accepted");
        }
        other => panic!("expected the fight target prompt, got {other:?}"),
    }
}

/// M49 (main): the Resolve makes Ouroboroid 3/7; it fights Salt Vampire: the
/// Vampire takes 3 and dies, Ouroboroid takes 2, B gains 2 (lifelink applies to
/// fight damage). CR 701.14a, CR 702.15b, CR 115.1b.
#[test]
fn m49_resolve_fight_kills_vampire_and_lifelink_applies() {
    let (mut runner, ouro, aura, vampire, _) = m49_board(&[], &[], &[]);
    m49_cast_resolve_aura(&mut runner, ouro, aura);
    m49_choose_fight_target(&mut runner, Some(vampire));
    settle(&mut runner);
    assert_eq!(pt(&mut runner, ouro), (3, 7));
    assert_eq!(zone(&runner, vampire), Zone::Graveyard);
    assert_eq!(runner.state().objects[&ouro].damage_marked, 2);
    assert_eq!(life(&runner, P1), 22);
}

/// M49(b): B destroys Ouroboroid in response to the Aura spell: the spell's
/// only target is illegal, so it doesn't resolve and goes to the graveyard; no
/// trigger. CR 608.2b + CR 608.3b (an Aura spell whose target is illegal
/// doesn't resolve and is put into its owner's graveyard).
#[test]
fn m49b_aura_spell_fizzles_when_creature_dies_in_response() {
    let (mut runner, ouro, aura, vampire, other) =
        m49_board(&[], &["Shoot the Sheriff"], &["Swamp", "Swamp"]);
    {
        let _ = runner.cast(aura).target_object(ouro).commit();
    }
    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, other[0], ouro);
    settle(&mut runner);
    assert_eq!(zone(&runner, ouro), Zone::Graveyard);
    assert_eq!(zone(&runner, aura), Zone::Graveyard);
    assert_eq!(zone(&runner, vampire), Zone::Battlefield);
    assert_eq!(runner.state().objects[&vampire].damage_marked, 0);
}

/// M49(c): B destroys Ouroboroid in response to the enters trigger: the Aura
/// goes to the graveyard; the trigger resolves but no fight happens and no
/// damage is dealt. CR 704.5m, CR 701.14b.
#[test]
fn m49c_no_fight_when_enchanted_creature_dies_in_response_to_trigger() {
    let (mut runner, ouro, aura, vampire, other) =
        m49_board(&[], &["Shoot the Sheriff"], &["Swamp", "Swamp"]);
    m49_cast_resolve_aura(&mut runner, ouro, aura);
    m49_choose_fight_target(&mut runner, Some(vampire));
    assert_eq!(runner.state().stack.len(), 1, "fight trigger waiting");
    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, other[0], ouro);
    settle(&mut runner);
    assert_eq!(zone(&runner, ouro), Zone::Graveyard);
    assert_eq!(zone(&runner, aura), Zone::Graveyard);
    assert_eq!(zone(&runner, vampire), Zone::Battlefield);
    assert_eq!(runner.state().objects[&vampire].damage_marked, 0);
    assert_eq!(life(&runner, P1), 20, "no lifelink damage dealt");
}

/// M49(d): "up to one target": A chooses no target; no fight. CR 601.2c (a
/// variable number of targets, here zero) via CR 603.3d, CR 701.14b.
#[test]
fn m49d_up_to_one_target_may_choose_none() {
    let (mut runner, ouro, aura, vampire, _) = m49_board(&[], &[], &[]);
    m49_cast_resolve_aura(&mut runner, ouro, aura);
    m49_choose_fight_target(&mut runner, None);
    settle(&mut runner);
    assert_eq!(zone(&runner, aura), Zone::Battlefield);
    assert_eq!(runner.state().objects[&vampire].damage_marked, 0);
    assert_eq!(runner.state().objects[&ouro].damage_marked, 0);
    assert_eq!(pt(&mut runner, ouro), (3, 7));
}

/// M49(e): the enchanted creature can't be blocked by more than one creature:
/// a two-blocker declaration is rejected; one blocker is fine. CR 509.1b.
#[test]
fn m49e_enchanted_creature_cannot_be_double_blocked() {
    let (mut runner, ouro, aura, vampire, other) = m49_board(&["Floodpits Drowner"], &[], &[]);
    let drowner = other[0];
    m49_cast_resolve_aura(&mut runner, ouro, aura);
    m49_choose_fight_target(&mut runner, None);
    settle(&mut runner);
    // Into combat (Ouroboroid's beginning-of-combat trigger resolves first).
    pass_into_beginning_of_combat(&mut runner);
    settle(&mut runner);
    runner
        .declare_attackers(&[(ouro, AttackTarget::Player(P1))])
        .expect("attack");
    for _ in 0..6 {
        if matches!(
            runner.state().waiting_for,
            WaitingFor::DeclareBlockers { .. }
        ) {
            break;
        }
        pass(&mut runner);
    }
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::DeclareBlockers { player: P1, .. }
    ));
    assert!(
        runner
            .declare_blockers(&[(vampire, ouro), (drowner, ouro)])
            .is_err(),
        "two blockers rejected"
    );
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::DeclareBlockers { player: P1, .. }
    ));
    runner
        .declare_blockers(&[(vampire, ouro)])
        .expect("one blocker is legal");
}

/// M49(f): Doorkeeper Thrull / Torpor Orb (on B's side) do not stop the
/// Resolve's enters trigger (an Aura is neither artifact nor creature).
/// CR 603.6a; Thrull/Orb rulings.
#[test]
fn m49f_thrull_and_orb_do_not_stop_the_aura_trigger() {
    for hate in [THRULL, TORPOR_ORB] {
        let (mut runner, ouro, aura, vampire, _) = m49_board(&[hate], &[], &[]);
        m49_cast_resolve_aura(&mut runner, ouro, aura);
        m49_choose_fight_target(&mut runner, Some(vampire));
        settle(&mut runner);
        assert_eq!(
            zone(&runner, vampire),
            Zone::Graveyard,
            "{hate}: fight happened"
        );
    }
}

// ---------------------------------------------------------------------------
// M50 Sunderflock
// ---------------------------------------------------------------------------

const SUNDERFLOCK: &str = "Sunderflock";

/// B's Eddymurk Crab + Islands + Sunderflock in hand; returns the scenario.
fn m50_b_side(scenario: &mut GameScenario, islands: usize) -> (ObjectId, ObjectId) {
    let db = db();
    let crab = scenario.add_real_card(P1, "Eddymurk Crab", Zone::Battlefield, db);
    let flock = scenario.add_real_card(P1, SUNDERFLOCK, Zone::Hand, db);
    add_lands(scenario, P1, "Island", islands);
    (crab, flock)
}

/// Cast Sunderflock for {U}{U} on B's turn (the Crab is an Elemental with mana
/// value 7) and resolve everything.
fn m50_cast_flock(runner: &mut GameRunner, flock: ObjectId) {
    make_turn(runner, P1);
    {
        let _ = runner.cast(flock).commit();
    }
    settle(runner);
    assert_eq!(zone(runner, flock), Zone::Battlefield);
}

/// M50 (main): A (Dimir Control) has a Superior Spider-Man that copies Deceit,
/// Salt Vampire and an Illusion token (from The Theorist). B casts Sunderflock
/// for {U}{U}: the Vampire returns to A's hand, the Illusion ceases to exist,
/// and the Spider-Man (an Elemental) stays, as do Crab and Sunderflock.
/// CR 601.2f (cost reduction), CR 603.4 ("if you cast it"), CR 111.7,
/// CR 707.2 (copiable values include the Elemental subtype).
#[test]
fn m50_sunderflock_bounces_non_elementals_only() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spidey = scenario.add_real_card(P0, "Superior Spider-Man", Zone::Hand, db);
    let deceit = scenario.add_real_card(P0, "Deceit", Zone::Graveyard, db);
    let vampire = scenario.add_real_card(P0, "Salt Vampire", Zone::Battlefield, db);
    let theorist = scenario.add_real_card(P0, "The Theorist, Jace Beleren", Zone::Battlefield, db);
    for l in ["Island", "Swamp", "Plains", "Plains"] {
        scenario.add_real_card(P0, l, Zone::Battlefield, db);
    }
    let (crab, flock) = m50_b_side(&mut scenario, 2);
    let mut runner = scenario.build();
    eval(&mut runner);

    // A's turn: Theorist +1 (Illusion), then Spider-Man copying Deceit (paid
    // without UU or BB, so Deceit's enters abilities don't apply).
    let plus = runner.state().objects[&theorist]
        .abilities
        .iter()
        .position(|a| {
            matches!(
                a.cost,
                Some(engine::types::ability::AbilityCost::Loyalty { amount }) if amount > 0
            )
        })
        .expect("+1 ability");
    runner.activate(theorist, plus).resolve();
    settle(&mut runner);
    let illusions = tokens_named(&runner, P0, "Illusion");
    assert_eq!(illusions.len(), 1);
    {
        let _ = runner.cast(spidey).commit();
    }
    for _ in 0..20 {
        match &runner.state().waiting_for {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } => pass(&mut runner),
            WaitingFor::ReplacementChoice { candidates, .. } => {
                let idx = candidates
                    .iter()
                    .position(|c| c.description != "Decline")
                    .unwrap();
                runner
                    .act(GameAction::ChooseReplacement { index: idx })
                    .unwrap();
            }
            WaitingFor::CopyTargetChoice { .. } => {
                runner
                    .act(GameAction::ChooseTarget {
                        target: Some(TargetRef::Object(deceit)),
                    })
                    .unwrap();
            }
            WaitingFor::OptionalEffectChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalEffect { accept: true })
                    .unwrap();
            }
            other => panic!("unexpected prompt: {other:?}"),
        }
    }
    eval(&mut runner);
    assert!(runner.state().objects[&spidey]
        .card_types
        .subtypes
        .iter()
        .any(|s| s == "Elemental"));

    m50_cast_flock(&mut runner, flock);
    assert_eq!(zone(&runner, vampire), Zone::Hand);
    assert!(tokens_named(&runner, P0, "Illusion").is_empty());
    assert!(
        !runner.state().objects.contains_key(&illusions[0])
            || runner.state().objects[&illusions[0]].zone != Zone::Battlefield
    );
    assert_eq!(
        zone(&runner, spidey),
        Zone::Battlefield,
        "Elemental copy stays"
    );
    assert_eq!(zone(&runner, crab), Zone::Battlefield);
    assert_eq!(zone(&runner, theorist), Zone::Battlefield);
}

/// M50(b): A's Kaito on B's turn is not a creature and stays. CR 611.3a
/// (Kaito's static applies only while its "during your turn" condition holds),
/// CR 109.2 ("non-Elemental creatures" means creature permanents).
#[test]
fn m50b_kaito_is_not_a_creature_on_bs_turn_and_stays() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = scenario.add_real_card(P0, "Kaito, Bane of Nightmares", Zone::Battlefield, db);
    let vampire = scenario.add_real_card(P0, "Salt Vampire", Zone::Battlefield, db);
    let (_crab, flock) = m50_b_side(&mut scenario, 2);
    let mut runner = scenario.build();
    m50_cast_flock(&mut runner, flock);
    assert_eq!(zone(&runner, kaito), Zone::Battlefield);
    assert_eq!(zone(&runner, vampire), Zone::Hand);
}

/// M50(c): A (Mono-Green) has an earthbent Forest, Mossborn Hydra, a Treefolk
/// token and Sapling Nursery: the earthbent Forest goes to A's hand (it does
/// not come back: earthbend's return is only for dying or being exiled), the
/// token ceases to exist, the Nursery stays. PLAN CORRECTED: Mossborn Hydra is
/// an "Elemental Hydra", so it is an Elemental and stays (the plan sent it to
/// hand). CR 701.66a, CR 111.7, CR 205.3 (subtypes).
#[test]
fn m50c_earthbent_forest_bounced_tokens_vanish_elemental_hydra_and_nursery_stay() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let nursery = scenario.add_real_card(P0, "Sapling Nursery", Zone::Battlefield, db);
    let mossborn = scenario.add_real_card(P0, "Mossborn Hydra", Zone::Battlefield, db);
    let ascension = scenario.add_real_card(P0, "Earthbender Ascension", Zone::Hand, db);
    let forests = add_lands(&mut scenario, P0, "Forest", 4);
    scenario.add_real_card(P0, "Forest", Zone::Library, db);
    let (_crab, flock) = m50_b_side(&mut scenario, 2);
    let mut runner = scenario.build();
    eval(&mut runner);

    runner
        .cast(ascension)
        .target_object(forests[0])
        .search_first_legal()
        .resolve();
    settle(&mut runner);
    eval(&mut runner);
    assert!(runner.state().objects[&forests[0]]
        .card_types
        .core_types
        .contains(&engine::types::card_type::CoreType::Creature));
    let treefolk = tokens_named(&runner, P0, "Treefolk");
    assert!(!treefolk.is_empty(), "Nursery made a Treefolk");
    m50_cast_flock(&mut runner, flock);
    assert_eq!(
        zone(&runner, forests[0]),
        Zone::Hand,
        "earthbent Forest bounced"
    );
    assert_eq!(
        zone(&runner, mossborn),
        Zone::Battlefield,
        "Mossborn Hydra is an Elemental Hydra"
    );
    assert!(tokens_named(&runner, P0, "Treefolk").is_empty());
    assert_eq!(zone(&runner, nursery), Zone::Battlefield);
    assert_eq!(zone(&runner, ascension), Zone::Battlefield);
    assert_eq!(
        zone(&runner, forests[1]),
        Zone::Battlefield,
        "plain lands stay"
    );
}

/// M50(d): an animated Soulstone Sanctuary (all creature types, so an
/// Elemental) stays. CR 205.3m: Elemental is a creature type, so a permanent
/// with all creature types is an Elemental.
#[test]
fn m50d_animated_soulstone_sanctuary_stays() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let sanctuary = scenario.add_real_card(P0, "Soulstone Sanctuary", Zone::Battlefield, db);
    let lands = add_lands(&mut scenario, P0, "Forest", 4);
    let (_crab, flock) = m50_b_side(&mut scenario, 2);
    let mut runner = scenario.build();
    // Setup: a real game seeds the creature-type vocabulary from the card
    // database when decks are loaded (`hydrate_loaded_game_from_card_db`);
    // `GameScenario` does not, and "all creature types" expands over it.
    let mut vocabulary = db.creature_type_vocabulary().to_vec();
    vocabulary.sort();
    runner.state_mut().all_creature_types = vocabulary;
    eval(&mut runner);
    let animate = runner.state().objects[&sanctuary]
        .abilities
        .iter()
        .position(|a| {
            matches!(
                a.cost,
                Some(engine::types::ability::AbilityCost::Mana { .. })
            )
        })
        .expect("animation ability");
    runner
        .activate(sanctuary, animate)
        .pay_with(&lands)
        .resolve();
    settle(&mut runner);
    eval(&mut runner);
    assert!(runner.state().objects[&sanctuary]
        .card_types
        .core_types
        .contains(&engine::types::card_type::CoreType::Creature));
    assert!(
        runner.state().objects[&sanctuary]
            .card_types
            .subtypes
            .iter()
            .any(|s| s == "Elemental"),
        "all creature types includes Elemental"
    );
    m50_cast_flock(&mut runner, flock);
    assert_eq!(zone(&runner, sanctuary), Zone::Battlefield);
}

/// M50(e): B's own warped Quantum Riddler returns to B's hand and is not
/// exiled at the end step (the warp delayed trigger tracks the permanent, a
/// new object in hand). CR 702.185a, CR 400.7.
#[test]
fn m50e_warped_riddler_bounced_to_hand_stays_there() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let (_crab, flock) = m50_b_side(&mut scenario, 4);
    let riddler = scenario.add_real_card(P1, "Quantum Riddler", Zone::Hand, db);
    for _ in 0..3 {
        scenario.add_real_card(P1, "Island", Zone::Library, db);
    }
    let mut runner = scenario.build();
    make_turn(&mut runner, P1);
    runner
        .cast(riddler)
        .alternative_cast(engine::types::actions::AlternativeCastDecision::Alternative)
        .resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, riddler), Zone::Battlefield);
    m50_cast_flock(&mut runner, flock);
    assert_eq!(zone(&runner, riddler), Zone::Hand);
    runner.advance_to_phase(Phase::End);
    runner.advance_until_stack_empty();
    assert_eq!(zone(&runner, riddler), Zone::Hand, "not exiled at end step");
}

/// M50(f) part 1: Sunderflock entering under A's Doorkeeper Thrull: no bounce.
/// CR 603.6a.
#[test]
fn m50f_sunderflock_under_thrull_bounces_nothing() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let thrull = scenario.add_real_card(P0, THRULL, Zone::Battlefield, db);
    let vampire = scenario.add_real_card(P0, "Salt Vampire", Zone::Battlefield, db);
    let (_crab, flock) = m50_b_side(&mut scenario, 2);
    let mut runner = scenario.build();
    m50_cast_flock(&mut runner, flock);
    assert_eq!(zone(&runner, thrull), Zone::Battlefield);
    assert_eq!(zone(&runner, vampire), Zone::Battlefield);
}

/// M50(f) part 2: Sunderflock put onto the battlefield without being cast (it
/// returns when A's Sheltered by Ghosts, which exiled it, is destroyed): the
/// "if you cast it" condition is false, so nothing is bounced. CR 603.4,
/// CR 610.3; Sunderflock rulings 2025-11-17.
#[test]
fn m50f_sunderflock_returning_from_exile_was_not_cast() {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let chocobo = scenario.add_real_card(P0, CHOCOBO, Zone::Battlefield, db);
    let aura = scenario.add_real_card(P0, SHELTERED, Zone::Hand, db);
    add_lands(&mut scenario, P0, "Plains", 2);
    let flock = scenario.add_real_card(P1, SUNDERFLOCK, Zone::Battlefield, db);
    let get_lost = scenario.add_real_card(P1, "Get Lost", Zone::Hand, db);
    add_lands(&mut scenario, P1, "Plains", 2);
    let mut runner = scenario.build();
    eval(&mut runner);

    {
        let _ = runner.cast(aura).target_object(chocobo).commit();
    }
    pass_until_prompt_or_empty(&mut runner);
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TriggerTargetSelection { .. }
    ) {
        choose_target(&mut runner, Some(flock));
    }
    settle(&mut runner);
    assert_eq!(zone(&runner, flock), Zone::Exile);

    give_priority_to_opponent(&mut runner);
    cast_targeting(&mut runner, get_lost, aura);
    settle(&mut runner);
    assert_eq!(zone(&runner, aura), Zone::Graveyard);
    let back = on_battlefield_named(&runner, SUNDERFLOCK);
    assert_eq!(back.len(), 1, "Sunderflock returned");
    assert_eq!(zone(&runner, chocobo), Zone::Battlefield, "no bounce");
}
