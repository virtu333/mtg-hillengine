//! Team matchup interaction tests, batch 1: Kaito, ninjutsu, Tishana's
//! Tidebinder, stun counters and Enduring Curiosity (Dimir Midrange).
//!
//! Plan items M01-M06, M25, M26, M30, M31 of the team's interaction plan. Every
//! card is the REAL parsed card (`add_real_card`) and the game is driven through
//! the production pipeline (cast, activate, priority, combat). Setup mutations
//! are limited to whose turn it is, counters (and tapped state) on a permanent,
//! and treating a Watery Grave played during setup as an untapped land from an
//! earlier turn (see `put_watery_grave`).
//!
//! Engine bugs found here are kept as `#[ignore = "engine bug: ..."]` tests
//! that assert the rules-correct behavior.
//!
//! Players: A = P0 (the Dimir Midrange player), B = P1.

use engine::ai_support::legal_actions_full;
use engine::database::card_db::CardDatabase;
use engine::game::combat::AttackTarget;
use engine::game::game_object::GameObject;
use engine::game::layers::evaluate_layers;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::AbilityCost;
use engine::types::actions::GameAction;
use engine::types::card_type::CoreType;
use engine::types::counter::CounterType;
use engine::types::game_state::{CastPaymentMode, ManaChoice, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::mana::ManaType;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;
use engine::types::TargetRef;

use crate::support::shared_card_db;

const KAITO: &str = "Kaito, Bane of Nightmares";
const SIREN: &str = "Spyglass Siren";
const CURIOSITY: &str = "Enduring Curiosity";
const SALT_VAMPIRE: &str = "Salt Vampire";
const TIDEBINDER: &str = "Tishana's Tidebinder";
const DROWNER: &str = "Floodpits Drowner";

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn db() -> &'static CardDatabase {
    shared_card_db().expect("card data")
}

fn add(scenario: &mut GameScenario, player: PlayerId, name: &str, zone: Zone) -> ObjectId {
    scenario.add_real_card(player, name, zone, db())
}

fn add_n(scenario: &mut GameScenario, player: PlayerId, name: &str, zone: Zone, n: usize) {
    for _ in 0..n {
        add(scenario, player, name, zone);
    }
}

/// Filler libraries so turn advancement never decks anyone.
fn fill_libraries(scenario: &mut GameScenario) {
    add_n(scenario, P0, "Island", Zone::Library, 6);
    add_n(scenario, P1, "Forest", Zone::Library, 6);
}

fn o(runner: &GameRunner, id: ObjectId) -> &GameObject {
    &runner.state().objects[&id]
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    o(runner, id).zone
}

fn life(runner: &GameRunner, player: PlayerId) -> i32 {
    runner.state().players[player.0 as usize].life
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
        .into_iter()
        .map(|id| o(runner, id).name.clone())
        .collect();
    names.sort();
    names
}

fn counters(runner: &GameRunner, id: ObjectId, kind: CounterType) -> u32 {
    o(runner, id).counters.get(&kind).copied().unwrap_or(0)
}

fn is_creature(runner: &GameRunner, id: ObjectId) -> bool {
    o(runner, id)
        .card_types
        .core_types
        .contains(&CoreType::Creature)
}

fn has_hexproof(runner: &GameRunner, id: ObjectId) -> bool {
    o(runner, id).keywords.contains(&Keyword::Hexproof)
}

fn has_keyword(runner: &GameRunner, id: ObjectId, kw: &Keyword) -> bool {
    o(runner, id).keywords.contains(kw)
}

fn pt(runner: &GameRunner, id: ObjectId) -> (Option<i32>, Option<i32>) {
    (o(runner, id).power, o(runner, id).toughness)
}

fn named_on_battlefield(runner: &GameRunner, controller: PlayerId, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let obj = &runner.state().objects[id];
            obj.name == name && obj.controller == controller
        })
        .collect()
}

fn set_counters(runner: &mut GameRunner, id: ObjectId, kind: CounterType, n: u32) {
    let state = runner.state_mut();
    state.objects.get_mut(&id).unwrap().counters.insert(kind, n);
    state.layers_dirty.mark_full();
    evaluate_layers(state);
}

/// Put a real Watery Grave (staged in its controller's hand) onto the
/// battlefield. `add_real_card` can't place it directly: it panics on the
/// land's "As this land enters, you may pay 2 life" prompt (harness limit). So
/// it is played through the real pipeline (PlayLand, decline the payment: it
/// enters tapped), then setup treats it as a land played on an earlier turn:
/// untapped, and this turn's land drop restored. Must run on the controller's
/// main phase with an empty stack.
fn put_watery_grave(runner: &mut GameRunner, grave: ObjectId) {
    let card_id = o(runner, grave).card_id;
    let owner = o(runner, grave).owner;
    runner
        .act(GameAction::PlayLand {
            object_id: grave,
            card_id,
        })
        .expect("Watery Grave can be played");
    match runner.state().waiting_for.clone() {
        WaitingFor::ReplacementChoice { candidates, .. } => {
            assert_eq!(candidates.len(), 2, "pay 2 life / decline");
            runner
                .act(GameAction::ChooseReplacement { index: 1 })
                .expect("decline paying 2 life");
        }
        other => panic!("expected Watery Grave's pay-2-life choice, got {other:?}"),
    }
    assert_eq!(zone(runner, grave), Zone::Battlefield);
    assert!(o(runner, grave).tapped, "declined: entered tapped");
    assert_eq!(life(runner, owner), 20, "no life paid");
    let state = runner.state_mut();
    state.objects.get_mut(&grave).unwrap().tapped = false;
    state.players[owner.0 as usize].lands_played_this_turn = 0;
    state.lands_played_this_turn = 0;
}

/// Setup only: make `player` the active player in `phase` with priority and an
/// empty stack (the brief allows setting whose turn it is).
fn set_turn(runner: &mut GameRunner, player: PlayerId, phase: Phase) {
    let state = runner.state_mut();
    state.active_player = player;
    state.priority_player = player;
    state.phase = phase;
    state.waiting_for = WaitingFor::Priority { player };
    state.layers_dirty.mark_full();
    evaluate_layers(state);
}

fn priority_player(runner: &GameRunner) -> Option<PlayerId> {
    match runner.state().waiting_for {
        WaitingFor::Priority { player } => Some(player),
        _ => None,
    }
}

fn pass(runner: &mut GameRunner) {
    runner
        .act(GameAction::PassPriority)
        .expect("passing priority is legal");
}

/// With an empty stack, the holder passes so that `player` receives priority
/// in the same step (CR 117.3d).
fn give_priority_to(runner: &mut GameRunner, player: PlayerId) {
    if priority_player(runner) == Some(player) {
        return;
    }
    pass(runner);
    assert_eq!(
        priority_player(runner),
        Some(player),
        "after one pass {player:?} should hold priority; got {:?}",
        runner.state().waiting_for
    );
}

/// Pass priority (declaring no attackers / no blockers on the way) until
/// `player`'s turn reaches `phase`. Stops at a Priority window, or at the
/// DeclareAttackers prompt when `phase` is `Phase::DeclareAttackers`.
fn advance_to(runner: &mut GameRunner, player: PlayerId, phase: Phase) {
    for _ in 0..400 {
        let state = runner.state();
        let here = state.active_player == player && state.phase == phase;
        match state.waiting_for.clone() {
            WaitingFor::Priority { .. } if here && state.stack.is_empty() => return,
            WaitingFor::DeclareAttackers { .. } if here => return,
            WaitingFor::Priority { .. } => pass(runner),
            WaitingFor::DeclareAttackers { .. } => {
                runner
                    .act(GameAction::DeclareAttackers {
                        attacks: vec![],
                        bands: vec![],
                    })
                    .expect("declaring no attackers is legal");
            }
            WaitingFor::DeclareBlockers { .. } => {
                runner
                    .act(GameAction::DeclareBlockers {
                        assignments: vec![],
                    })
                    .expect("declaring no blockers is legal");
            }
            other => panic!("advance_to({player:?}, {phase:?}) stuck at {other:?}"),
        }
    }
    panic!("advance_to({player:?}, {phase:?}) did not arrive");
}

/// From A's precombat main: go to declare attackers and declare `attacks`.
fn attack(runner: &mut GameRunner, attacks: &[(ObjectId, AttackTarget)]) {
    runner.advance_to_combat();
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::DeclareAttackers { .. }
        ),
        "expected the declare attackers prompt, got {:?}",
        runner.state().waiting_for
    );
    runner
        .declare_attackers(attacks)
        .expect("the attack declaration is legal");
}

/// Pass from the declare attackers step until the defending player declares
/// `blocks`, then stop at the first priority in the declare blockers step.
fn block(runner: &mut GameRunner, blocks: &[(ObjectId, ObjectId)]) {
    for _ in 0..20 {
        match runner.state().waiting_for.clone() {
            WaitingFor::DeclareBlockers { player, .. } => {
                assert_eq!(player, P1);
                runner
                    .declare_blockers(blocks)
                    .expect("the block declaration is legal");
                break;
            }
            WaitingFor::Priority { .. } => {
                assert!(
                    runner.state().phase == Phase::DeclareAttackers
                        || runner.state().phase == Phase::DeclareBlockers,
                    "left combat before blockers: {:?}",
                    runner.state().phase
                );
                if runner.state().phase == Phase::DeclareBlockers && blocks.is_empty() {
                    // No blocker could be declared; the prompt was skipped.
                    break;
                }
                pass(runner);
            }
            other => panic!("unexpected prompt before blockers: {other:?}"),
        }
    }
    // Priority in the declare blockers step goes to the active player first.
    for _ in 0..4 {
        if runner.state().phase == Phase::DeclareBlockers
            && priority_player(runner) == Some(P0)
            && runner.state().stack.is_empty()
        {
            return;
        }
        if matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
            && !runner.state().stack.is_empty()
        {
            runner.advance_until_stack_empty();
            continue;
        }
        panic!(
            "expected A's priority in declare blockers, got {:?} in {:?}",
            runner.state().waiting_for,
            runner.state().phase
        );
    }
}

/// Pass priority until the game reaches `phase` with priority and an empty
/// stack (used to stop inside combat steps).
fn pass_until_phase(runner: &mut GameRunner, phase: Phase) {
    for _ in 0..20 {
        if runner.state().phase == phase
            && matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
            && runner.state().stack.is_empty()
        {
            return;
        }
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } => pass(runner),
            other => panic!("pass_until_phase({phase:?}) stuck at {other:?}"),
        }
    }
    panic!("never reached {phase:?}");
}

fn is_attacking(runner: &GameRunner, id: ObjectId) -> bool {
    runner
        .state()
        .combat
        .as_ref()
        .is_some_and(|c| c.attackers.iter().any(|a| a.object_id == id))
}

fn attack_target_of(runner: &GameRunner, id: ObjectId) -> Option<AttackTarget> {
    runner.state().combat.as_ref().and_then(|c| {
        c.attackers
            .iter()
            .find(|a| a.object_id == id)
            .map(|a| a.attack_target)
    })
}

/// Index of the loyalty ability with this loyalty cost in the CURRENT ability
/// list (None if the permanent has no such ability, e.g. after losing them).
fn loyalty_index(runner: &GameRunner, id: ObjectId, amount: i32) -> Option<usize> {
    o(runner, id)
        .abilities
        .iter()
        .position(|a| matches!(&a.cost, Some(AbilityCost::Loyalty { amount: n }) if *n == amount))
}

/// Index of the loyalty ability in the PRINTED (base) ability list, for trying
/// to activate an ability the permanent no longer has.
fn base_loyalty_index(runner: &GameRunner, id: ObjectId, amount: i32) -> usize {
    o(runner, id)
        .base_abilities
        .iter()
        .position(|a| matches!(&a.cost, Some(AbilityCost::Loyalty { amount: n }) if *n == amount))
        .expect("printed loyalty ability")
}

/// Kaito (his controller holding priority) has lost his loyalty abilities:
/// none is offered, and activating each printed one (by its index in the
/// printed list) is refused because Kaito no longer has it. Phase reports that
/// as an invalid ability index; a loyalty ability he still had but may not use
/// now (CR 606.3, once per turn) is refused as "Cannot activate loyalty
/// ability" instead. Nothing is paid.
fn assert_loyalty_abilities_gone(r: &mut GameRunner, kaito: ObjectId) {
    assert_eq!(
        priority_player(r),
        Some(o(r, kaito).controller),
        "Kaito's controller holds priority"
    );
    assert!(
        o(r, kaito).abilities.is_empty(),
        "Kaito has no abilities: {:?}",
        o(r, kaito).abilities
    );
    let (_, _, grouped) = legal_actions_full(r.state());
    assert!(
        !grouped
            .get(&kaito)
            .into_iter()
            .flatten()
            .any(|a| matches!(a, GameAction::ActivateAbility { .. })),
        "no ability of Kaito is offered"
    );
    let loyalty = counters(r, kaito, CounterType::Loyalty);
    for amount in [1, 0, -2] {
        let idx = base_loyalty_index(r, kaito, amount);
        match activate_raw(r, kaito, idx) {
            Err(engine::game::engine::EngineError::InvalidAction(message))
                if message == "Invalid ability index" => {}
            other => {
                panic!("[{amount}] must be refused because Kaito no longer has it, got {other:?}")
            }
        }
    }
    assert_eq!(
        counters(r, kaito, CounterType::Loyalty),
        loyalty,
        "no loyalty paid"
    );
    assert!(r.state().stack.is_empty());
}

fn activate_raw(
    runner: &mut GameRunner,
    source: ObjectId,
    index: usize,
) -> Result<(), engine::game::engine::EngineError> {
    runner
        .act(GameAction::ActivateAbility {
            source_id: source,
            ability_index: index,
            payment_mode: CastPaymentMode::Auto,
        })
        .map(|_| ())
}

/// Activate an ability and answer its target prompts with `targets`, stopping
/// with the ability on the stack (priority back to the activator).
fn activate_onto_stack(
    runner: &mut GameRunner,
    source: ObjectId,
    index: usize,
    targets: &[ObjectId],
) -> ObjectId {
    activate_raw(runner, source, index).expect("activation is legal");
    let mut targets = targets.to_vec();
    for _ in 0..10 {
        match runner.state().waiting_for.clone() {
            WaitingFor::TargetSelection {
                target_slots,
                selection,
                ..
            } => {
                let slot = &target_slots[selection.current_slot];
                let pos = targets
                    .iter()
                    .position(|t| slot.legal_targets.contains(&TargetRef::Object(*t)))
                    .unwrap_or_else(|| {
                        panic!(
                            "declared targets {targets:?} not legal: {:?}",
                            slot.legal_targets
                        )
                    });
                let t = targets.remove(pos);
                runner
                    .act(GameAction::ChooseTarget {
                        target: Some(TargetRef::Object(t)),
                    })
                    .expect("target accepted");
            }
            WaitingFor::ManaPayment { .. } => pass(runner),
            WaitingFor::Priority { .. } => break,
            other => panic!("activation stuck at {other:?}"),
        }
    }
    runner
        .state()
        .stack
        .back()
        .expect("ability on the stack")
        .id
}

/// Begin casting `spell` and walk its announcement up to the first target
/// prompt; returns that slot's legal targets and cancels the cast. Returns
/// `Err` if the engine refuses the cast outright.
fn first_slot_legal_targets(
    runner: &mut GameRunner,
    spell: ObjectId,
) -> Result<Vec<TargetRef>, String> {
    let card_id = o(runner, spell).card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .map_err(|e| format!("{e:?}"))?;
    for _ in 0..10 {
        match runner.state().waiting_for.clone() {
            WaitingFor::TargetSelection {
                target_slots,
                selection,
                ..
            } => {
                let legal = target_slots[selection.current_slot].legal_targets.clone();
                runner
                    .act(GameAction::CancelCast)
                    .expect("cancelling the cast is legal");
                return Ok(legal);
            }
            // Bitter Triumph: "discard a card or pay 3 life" -> option 1 pays life.
            WaitingFor::OptionalCostChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalCost { index: 1 })
                    .expect("choose to pay 3 life");
            }
            other => panic!("cast of {} stuck at {other:?}", o(runner, spell).name),
        }
    }
    panic!("no target prompt");
}

fn tapped_count(runner: &GameRunner, ids: &[ObjectId]) -> usize {
    ids.iter().filter(|id| o(runner, **id).tapped).count()
}

fn library_names_top(runner: &GameRunner, player: PlayerId, n: usize) -> Vec<String> {
    runner.state().players[player.0 as usize]
        .library
        .iter()
        .take(n)
        .map(|id| o(runner, *id).name.clone())
        .collect()
}

fn final_priority(runner: &GameRunner) {
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { .. }),
        "expected a clean priority window, got {:?}",
        runner.state().waiting_for
    );
    assert!(runner.state().stack.is_empty(), "stack should be empty");
}

/// Answer a Bitter Triumph-style additional cost ("discard a card or pay 3
/// life") by paying life, and any target prompt with `target`, until the spell
/// is on the stack.
fn cast_onto_stack(runner: &mut GameRunner, spell: ObjectId, targets: &[ObjectId]) {
    let card_id = o(runner, spell).card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast is legal");
    let mut targets = targets.to_vec();
    for _ in 0..12 {
        match runner.state().waiting_for.clone() {
            WaitingFor::TargetSelection {
                target_slots,
                selection,
                ..
            } => {
                let slot = &target_slots[selection.current_slot];
                let pos = targets
                    .iter()
                    .position(|t| slot.legal_targets.contains(&TargetRef::Object(*t)));
                let choice = match pos {
                    Some(p) => Some(TargetRef::Object(targets.remove(p))),
                    None if slot.optional => None,
                    None => panic!("targets {targets:?} not legal: {:?}", slot.legal_targets),
                };
                runner
                    .act(GameAction::ChooseTarget { target: choice })
                    .expect("target accepted");
            }
            // Bitter Triumph: "discard a card or pay 3 life" -> option 1 pays life.
            WaitingFor::OptionalCostChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalCost { index: 1 })
                    .expect("choose to pay 3 life");
            }
            WaitingFor::Priority { .. } => return,
            other => {
                panic!("cast of {} stuck at {other:?}", o(runner, spell).name)
            }
        }
    }
    panic!("spell never reached the stack");
}

// ===========================================================================
// M01 Ninjutsu after blockers: Kaito deals damage, Enduring Curiosity draws,
// Kaito's 0 counts the life loss
// ===========================================================================

struct M01Board {
    runner: GameRunner,
    kaito: ObjectId,
    siren: ObjectId,
    curiosity: ObjectId,
    lands: Vec<ObjectId>,
}

/// A's precombat main. A: Kaito in hand; Spyglass Siren, Enduring Curiosity,
/// Island, Swamp, Watery Grave on the battlefield. Library (top first):
/// Island, Swamp, Spell Snare, Dream Beavers, Salt Vampire. B: no creatures.
fn m01_board() -> M01Board {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Hand);
    let siren = add(&mut scenario, P0, SIREN, Zone::Battlefield);
    let curiosity = add(&mut scenario, P0, CURIOSITY, Zone::Battlefield);
    let island = add(&mut scenario, P0, "Island", Zone::Battlefield);
    let swamp = add(&mut scenario, P0, "Swamp", Zone::Battlefield);
    let grave = add(&mut scenario, P0, "Watery Grave", Zone::Hand);
    for name in [
        "Island",
        "Swamp",
        "Spell Snare",
        "Dream Beavers",
        "Salt Vampire",
    ] {
        add(&mut scenario, P0, name, Zone::Library);
    }
    add_n(&mut scenario, P1, "Forest", Zone::Library, 4);
    let mut runner = scenario.build();
    put_watery_grave(&mut runner, grave);
    evaluate_layers(runner.state_mut());
    assert_eq!(
        library_names_top(&runner, P0, 5),
        vec![
            "Island",
            "Swamp",
            "Spell Snare",
            "Dream Beavers",
            "Salt Vampire"
        ]
    );
    M01Board {
        runner,
        kaito,
        siren,
        curiosity,
        lands: vec![island, swamp, grave],
    }
}

/// Drives M01 through ninjutsu (declare blockers step) and combat damage.
fn m01_through_combat(b: &mut M01Board) -> engine::game::scenario::Outcome {
    let r = &mut b.runner;
    attack(
        r,
        &[
            (b.siren, AttackTarget::Player(P1)),
            (b.curiosity, AttackTarget::Player(P1)),
        ],
    );
    block(r, &[]);
    r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: b.kaito,
        creature_to_return: b.siren,
    })
    .expect("ninjutsu in the declare blockers step is legal");
    assert_eq!(zone(r, b.siren), Zone::Hand, "Siren returned as a cost");
    assert_eq!(zone(r, b.kaito), Zone::Hand, "Kaito enters on resolution");
    assert_eq!(tapped_count(r, &b.lands), 3, "{{1}}{{U}}{{B}} paid");
    r.resolve_top();
    evaluate_layers(r.state_mut());
    r.combat_damage()
}

/// M01 main line (Dimir Midrange vs everything): A attacks with Spyglass Siren
/// and Enduring Curiosity, B doesn't block, A ninjutsus Kaito in for the Siren
/// in the declare blockers step. Kaito enters tapped and attacking B as a 3/4
/// hexproof Ninja creature with loyalty 4; Kaito and Curiosity deal 7 (B 13);
/// Curiosity triggers twice (A draws Island, Swamp). On B's next turn Kaito is
/// a plain planeswalker (no P/T, no hexproof).
///
/// CR 702.49a: ninjutsu returns an unblocked attacker and puts the card onto
/// the battlefield tapped and attacking. CR 702.49c: same defender.
/// CR 510.2: combat damage is dealt simultaneously. Kaito rulings 2024-09-20
/// (ninjutsu only after blockers are declared).
#[test]
fn m01_ninjutsu_after_blockers_kaito_and_curiosity_connect() {
    let mut b = m01_board();
    let kaito = b.kaito;
    let outcome = m01_through_combat(&mut b);
    let r = &mut b.runner;

    assert_eq!(zone(r, kaito), Zone::Battlefield);
    assert!(o(r, kaito).tapped, "entered tapped");
    assert!(
        outcome.events().iter().any(|e| matches!(
            e,
            engine::types::events::GameEvent::DamageDealt { source_id, amount: 3, .. }
                if *source_id == kaito
        )),
        "Kaito dealt 3 combat damage while attacking"
    );
    assert_eq!(counters(r, kaito, CounterType::Loyalty), 4);
    assert!(is_creature(r, kaito));
    assert_eq!(pt(r, kaito), (Some(3), Some(4)));
    assert!(o(r, kaito).card_types.subtypes.iter().any(|s| s == "Ninja"));
    assert!(has_hexproof(r, kaito));
    assert_eq!(life(r, P1), 13, "Kaito 3 + Curiosity 4");
    assert_eq!(
        outcome.hand_drawn(P0),
        2,
        "Curiosity triggers once for each creature that dealt combat damage"
    );
    assert_eq!(hand_names(r, P0), vec!["Island", "Spyglass Siren", "Swamp"]);

    advance_to(r, P1, Phase::PreCombatMain);
    evaluate_layers(r.state_mut());
    assert!(!is_creature(r, kaito), "not a creature on B's turn");
    assert!(o(r, kaito)
        .card_types
        .core_types
        .contains(&CoreType::Planeswalker));
    assert!(!has_hexproof(r, kaito));
    assert_eq!(counters(r, kaito, CounterType::Loyalty), 4);
}

/// M01 Kaito entering attacking: the entry check right after the ninjutsu
/// ability resolves (before damage): tapped, attacking B, loyalty 4.
/// CR 702.49a, CR 702.49c.
#[test]
fn m01_ninjutsu_kaito_enters_tapped_attacking_the_same_player() {
    let mut b = m01_board();
    let r = &mut b.runner;
    attack(r, &[(b.siren, AttackTarget::Player(P1))]);
    block(r, &[]);
    r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: b.kaito,
        creature_to_return: b.siren,
    })
    .expect("ninjutsu");
    r.resolve_top();
    evaluate_layers(r.state_mut());
    assert_eq!(zone(r, b.kaito), Zone::Battlefield);
    assert!(o(r, b.kaito).tapped);
    assert_eq!(
        attack_target_of(r, b.kaito),
        Some(AttackTarget::Player(P1)),
        "CR 702.49c: attacking B like the returned Siren"
    );
    assert_eq!(counters(r, b.kaito, CounterType::Loyalty), 4);
    assert_eq!(zone(r, b.siren), Zone::Hand);
}

/// Minimal repro of the Kaito loyalty bug: on his controller's turn Kaito is a
/// creature (not a planeswalker) because of his own static, and Phase then
/// refuses every loyalty ability. The rules let any permanent's loyalty
/// abilities be activated (CR 606.3 says "a loyalty ability of a permanent",
/// not "of a planeswalker"), and Kaito's ruling 2024-09-20 says "You can still
/// activate Kaito's loyalty abilities."
#[test]
fn m01_kaito_loyalty_abilities_are_offered_on_his_controllers_turn() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Battlefield);
    add_n(&mut scenario, P0, "Island", Zone::Library, 4);
    let mut r = scenario.build();
    evaluate_layers(r.state_mut());
    assert!(is_creature(&r, kaito), "reach-guard: Kaito is animated");
    let (flat, _, _) = legal_actions_full(r.state());
    for amount in [1, 0, -2] {
        let idx = loyalty_index(&r, kaito, amount).expect("printed ability");
        let offered = flat.iter().any(|a| {
            matches!(a, GameAction::ActivateAbility { source_id, ability_index, .. }
                if *source_id == kaito && *ability_index == idx)
        });
        assert!(offered, "loyalty ability {amount} should be offered");
    }
    let plus = loyalty_index(&r, kaito, 1).unwrap();
    r.activate(kaito, plus).resolve();
    assert_eq!(counters(&r, kaito, CounterType::Loyalty), 5);
    assert_eq!(r.state().command_zone.len(), 1, "A got the Ninja emblem");
}

/// M01 postcombat: after the ninjutsu combat, Kaito's [0] is legal the turn he
/// entered (even tapped); loyalty stays 4; surveil 2 sees Spell Snare and Dream
/// Beavers (both kept on top); A then draws exactly one card (Spell Snare): B
/// lost life this turn. Final hand: Spyglass Siren, Island, Swamp, Spell Snare.
/// CR 606.3. Kaito rulings 2024-09-20 (loyalty abilities usable while he is a
/// creature; the [0] counts opponents who lost life).
#[test]
fn m01_kaito_zero_after_ninjutsu_surveils_and_draws_one() {
    let mut b = m01_board();
    let kaito = b.kaito;
    m01_through_combat(&mut b);
    let r = &mut b.runner;
    assert_eq!(life(r, P1), 13, "reach-guard: B lost life this turn");
    pass_until_phase(r, Phase::PostCombatMain);
    assert_eq!(priority_player(r), Some(P0));
    let zero = loyalty_index(r, kaito, 0).expect("Kaito's [0]");
    activate_raw(r, kaito, zero).expect("CR 606.3: [0] is legal though Kaito is tapped");
    let mut surveil_seen = None;
    for _ in 0..10 {
        match r.state().waiting_for.clone() {
            WaitingFor::SurveilChoice { cards, .. } => {
                let names: Vec<String> = cards.iter().map(|c| o(r, *c).name.clone()).collect();
                surveil_seen = Some(names);
                r.act(GameAction::SelectCards {
                    cards: cards.clone(),
                })
                .expect("keep both on top");
            }
            WaitingFor::Priority { .. } if r.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } => pass(r),
            other => panic!("unexpected prompt {other:?}"),
        }
    }
    let mut seen = surveil_seen.expect("surveil 2 prompt");
    seen.sort();
    assert_eq!(seen, vec!["Dream Beavers", "Spell Snare"]);
    assert_eq!(counters(r, kaito, CounterType::Loyalty), 4, "[0]");
    assert_eq!(
        hand_names(r, P0),
        vec!["Island", "Spell Snare", "Spyglass Siren", "Swamp"],
        "drew exactly one card: B lost life this turn"
    );
    final_priority(r);
}

// ===========================================================================
// M02 Ninjutsu timing windows; first-strike step; same planeswalker
// ===========================================================================

struct NinjaBoard {
    runner: GameRunner,
    kaito: ObjectId,
    siren: ObjectId,
    vampire: ObjectId,
    lands: Vec<ObjectId>,
}

fn ninja_board(extra_b: &[&str]) -> (NinjaBoard, Vec<ObjectId>) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Hand);
    let siren = add(&mut scenario, P0, SIREN, Zone::Battlefield);
    let vampire = add(&mut scenario, P0, SALT_VAMPIRE, Zone::Battlefield);
    let mut lands = vec![
        add(&mut scenario, P0, "Island", Zone::Battlefield),
        add(&mut scenario, P0, "Swamp", Zone::Battlefield),
    ];
    let grave = add(&mut scenario, P0, "Watery Grave", Zone::Hand);
    let b: Vec<ObjectId> = extra_b
        .iter()
        .map(|n| add(&mut scenario, P1, n, Zone::Battlefield))
        .collect();
    fill_libraries(&mut scenario);
    let mut runner = scenario.build();
    put_watery_grave(&mut runner, grave);
    lands.push(grave);
    evaluate_layers(runner.state_mut());
    (
        NinjaBoard {
            runner,
            kaito,
            siren,
            vampire,
            lands,
        },
        b,
    )
}

/// M02(a): in the declare attackers step no attacker is blocked or unblocked
/// yet, so ninjutsu is rejected and nothing changes.
/// CR 509.1h: a creature becomes blocked/unblocked only as blockers are
/// declared. Kaito ruling 2024-09-20 (only after blockers are declared).
#[test]
fn m02a_ninjutsu_in_declare_attackers_step_is_rejected() {
    let (mut nb, _) = ninja_board(&[]);
    let r = &mut nb.runner;
    attack(r, &[(nb.siren, AttackTarget::Player(P1))]);
    assert_eq!(r.state().phase, Phase::DeclareAttackers);
    assert_eq!(priority_player(r), Some(P0));
    let result = r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: nb.kaito,
        creature_to_return: nb.siren,
    });
    assert!(
        result.is_err(),
        "ninjutsu before blockers must be refused: {result:?}"
    );
    assert_eq!(zone(r, nb.kaito), Zone::Hand);
    assert_eq!(zone(r, nb.siren), Zone::Battlefield);
    assert!(is_attacking(r, nb.siren));
    assert_eq!(tapped_count(r, &nb.lands), 0, "no mana spent");
    assert!(r.state().stack.is_empty());
}

/// M02(b): Siren and Salt Vampire attack; B blocks the Vampire with Llanowar
/// Elves. Returning the blocked Vampire is rejected; returning the unblocked
/// Siren is legal.
/// CR 702.49a: the cost returns an UNBLOCKED attacking creature. CR 509.1h.
#[test]
fn m02b_ninjutsu_cannot_return_a_blocked_attacker() {
    let (mut nb, b) = ninja_board(&["Llanowar Elves"]);
    let elves = b[0];
    let r = &mut nb.runner;
    attack(
        r,
        &[
            (nb.siren, AttackTarget::Player(P1)),
            (nb.vampire, AttackTarget::Player(P1)),
        ],
    );
    block(r, &[(elves, nb.vampire)]);
    let result = r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: nb.kaito,
        creature_to_return: nb.vampire,
    });
    assert!(result.is_err(), "blocked Vampire can't be returned");
    assert_eq!(zone(r, nb.vampire), Zone::Battlefield);
    assert_eq!(zone(r, nb.kaito), Zone::Hand);
    assert_eq!(tapped_count(r, &nb.lands), 0);

    r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: nb.kaito,
        creature_to_return: nb.siren,
    })
    .expect("returning the unblocked Siren is legal");
    r.resolve_top();
    assert_eq!(zone(r, nb.kaito), Zone::Battlefield);
    assert_eq!(zone(r, nb.siren), Zone::Hand);
    assert!(is_attacking(r, nb.kaito));
}

/// M02(c): after combat damage (Siren dealt 1, B at 19) ninjutsu returning the
/// Siren is still legal in the combat damage step; Kaito enters tapped and
/// attacking but deals no damage.
/// CR 510.2 (damage is dealt once per step), CR 702.49a. Kaito ruling
/// 2024-09-20 (combat damage step; "won't normally deal combat damage").
#[test]
fn m02c_ninjutsu_after_combat_damage_deals_no_damage() {
    let (mut nb, _) = ninja_board(&[]);
    let r = &mut nb.runner;
    attack(r, &[(nb.siren, AttackTarget::Player(P1))]);
    block(r, &[]);
    pass_until_phase(r, Phase::CombatDamage);
    assert_eq!(life(r, P1), 19, "Siren dealt 1");
    assert_eq!(priority_player(r), Some(P0));
    r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: nb.kaito,
        creature_to_return: nb.siren,
    })
    .expect("ninjutsu in the combat damage step is legal");
    r.resolve_top();
    assert_eq!(zone(r, nb.kaito), Zone::Battlefield);
    assert!(o(r, nb.kaito).tapped);
    assert!(is_attacking(r, nb.kaito));
    pass_until_phase(r, Phase::PostCombatMain);
    assert_eq!(life(r, P1), 19, "Kaito dealt no damage");
}

/// M02(d): ninjutsu in the end of combat step returning the unblocked Siren is
/// legal; Kaito enters attacking and deals no damage.
/// CR 511.3: creatures stay attacking until the end of combat step ends.
#[test]
fn m02d_ninjutsu_in_end_of_combat_step() {
    let (mut nb, _) = ninja_board(&[]);
    let r = &mut nb.runner;
    attack(r, &[(nb.siren, AttackTarget::Player(P1))]);
    block(r, &[]);
    pass_until_phase(r, Phase::EndCombat);
    assert_eq!(priority_player(r), Some(P0));
    assert_eq!(life(r, P1), 19);
    r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: nb.kaito,
        creature_to_return: nb.siren,
    })
    .expect("ninjutsu in the end of combat step is legal");
    r.resolve_top();
    assert_eq!(zone(r, nb.kaito), Zone::Battlefield);
    assert!(o(r, nb.kaito).tapped);
    assert!(is_attacking(r, nb.kaito));
    pass_until_phase(r, Phase::PostCombatMain);
    assert_eq!(life(r, P1), 19);
}

/// A's precombat main with Kaito cast from hand (4 real lands, Watery Grave
/// among them) and a non-sick Spyglass Siren.
fn m02e_cast_kaito() -> (GameRunner, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Hand);
    let siren = add(&mut scenario, P0, SIREN, Zone::Battlefield);
    add(&mut scenario, P0, "Island", Zone::Battlefield);
    add(&mut scenario, P0, "Island", Zone::Battlefield);
    add(&mut scenario, P0, "Swamp", Zone::Battlefield);
    let grave = add(&mut scenario, P0, "Watery Grave", Zone::Hand);
    fill_libraries(&mut scenario);
    let mut runner = scenario.build();
    put_watery_grave(&mut runner, grave);
    runner.cast(kaito).resolve();
    evaluate_layers(runner.state_mut());
    assert_eq!(zone(&runner, kaito), Zone::Battlefield);
    assert_eq!(counters(&runner, kaito, CounterType::Loyalty), 4);
    assert!(is_creature(&runner, kaito), "a creature on A's turn");
    (runner, kaito, siren)
}

/// M02(e) part 1: Kaito cast normally precombat is summoning sick: he can't
/// be declared as an attacker.
/// CR 302.6.
#[test]
fn m02e_cast_kaito_is_summoning_sick_and_cannot_attack() {
    let (mut runner, kaito, siren) = m02e_cast_kaito();
    runner.advance_to_combat();
    match &runner.state().waiting_for {
        WaitingFor::DeclareAttackers {
            valid_attacker_ids, ..
        } => {
            assert!(valid_attacker_ids.contains(&siren), "reach-guard");
            assert!(!valid_attacker_ids.contains(&kaito), "Kaito is sick");
        }
        other => panic!("expected declare attackers, got {other:?}"),
    }
    let result = runner.declare_attackers(&[(kaito, AttackTarget::Player(P1))]);
    assert!(result.is_err(), "attacking with sick Kaito is rejected");
    assert!(!is_attacking(&runner, kaito));
}

/// M02(e) part 2: the sick Kaito's loyalty abilities are still legal (summoning
/// sickness only stops attacking and {T}/{Q} abilities).
/// CR 302.6, CR 606.3.
#[test]
fn m02e_cast_kaito_can_use_loyalty_while_sick() {
    let (mut runner, kaito, _) = m02e_cast_kaito();
    let plus = loyalty_index(&runner, kaito, 1).expect("+1");
    activate_raw(&mut runner, kaito, plus).expect("loyalty ability legal while sick");
    runner.advance_until_stack_empty();
    assert_eq!(counters(&runner, kaito, CounterType::Loyalty), 5);
}

/// M02(f): B's Brightglass Gearhulk (first strike) blocks Salt Vampire. In the
/// first-strike damage step the Vampire dies; A ninjutsus Kaito in for the
/// unblocked Siren in that step; Kaito deals 3 in the regular damage step.
/// CR 510.4: creatures without first strike (and new arrivals) deal damage in
/// the second step. Kaito ruling 2024-09-20 (first-strike step case).
#[test]
fn m02f_ninjutsu_in_first_strike_damage_step_kaito_deals_damage() {
    let (mut nb, b) = ninja_board(&["Brightglass Gearhulk"]);
    let gearhulk = b[0];
    let r = &mut nb.runner;
    attack(
        r,
        &[
            (nb.siren, AttackTarget::Player(P1)),
            (nb.vampire, AttackTarget::Player(P1)),
        ],
    );
    block(r, &[(gearhulk, nb.vampire)]);
    pass_until_phase(r, Phase::CombatDamage);
    assert!(
        r.between_combat_damage_steps(),
        "first-strike damage step with priority"
    );
    assert_eq!(zone(r, nb.vampire), Zone::Graveyard, "Gearhulk killed it");
    assert_eq!(life(r, P0), 20, "the Vampire dealt no damage: no lifelink");
    assert_eq!(life(r, P1), 20, "the Siren has not dealt damage yet");
    assert_eq!(priority_player(r), Some(P0));
    r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: nb.kaito,
        creature_to_return: nb.siren,
    })
    .expect("ninjutsu in the first-strike damage step is legal");
    r.resolve_top();
    assert_eq!(zone(r, nb.kaito), Zone::Battlefield);
    pass_until_phase(r, Phase::PostCombatMain);
    assert_eq!(life(r, P1), 17, "Kaito dealt 3 in the regular step");
    assert_eq!(life(r, P0), 20);
    assert!(o(r, nb.kaito).tapped);
    assert_eq!(zone(r, nb.siren), Zone::Hand);
    assert_eq!(zone(r, nb.vampire), Zone::Graveyard);
}

/// M02(g): A attacks The Theorist, Jace Beleren (loyalty 3) with the Siren and
/// ninjutsus Kaito in: Kaito attacks Jace without A choosing, and his 3 damage
/// removes Jace's loyalty; B's life is unchanged.
/// CR 702.49c (same planeswalker), CR 120.3c, CR 704.5i.
#[test]
fn m02g_ninjutsu_kaito_attacks_the_same_planeswalker() {
    let (mut nb, b) = ninja_board(&["The Theorist, Jace Beleren"]);
    let jace = b[0];
    let r = &mut nb.runner;
    assert_eq!(
        counters(r, jace, CounterType::Loyalty),
        3,
        "Jace starts at 3"
    );
    attack(r, &[(nb.siren, AttackTarget::Planeswalker(jace))]);
    block(r, &[]);
    r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: nb.kaito,
        creature_to_return: nb.siren,
    })
    .expect("ninjutsu is legal");
    r.resolve_top();
    assert!(
        matches!(r.state().waiting_for, WaitingFor::Priority { .. }),
        "A is not asked to choose what Kaito attacks: {:?}",
        r.state().waiting_for
    );
    assert_eq!(
        attack_target_of(r, nb.kaito),
        Some(AttackTarget::Planeswalker(jace))
    );
    pass_until_phase(r, Phase::PostCombatMain);
    assert_eq!(zone(r, jace), Zone::Graveyard, "Jace lost 3 loyalty");
    assert_eq!(life(r, P1), 20);
}

// ===========================================================================
// M03 Kaito under Tishana's Tidebinder (team judge ruling 2026-12-13)
// ===========================================================================

struct TidebinderBoard {
    runner: GameRunner,
    kaito: ObjectId,
    tidebinder: ObjectId,
    sheriff_b: ObjectId,
    explorer: ObjectId,
    sheriff_a: ObjectId,
}

/// A activates Kaito's [-2] on Icetill Explorer; B flashes in Tidebinder and
/// its trigger counters the [-2].
fn kaito_minus_two_countered_by_tidebinder() -> TidebinderBoard {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Battlefield);
    let sheriff_a = add(&mut scenario, P0, "Shoot the Sheriff", Zone::Hand);
    add_n(&mut scenario, P0, "Swamp", Zone::Battlefield, 2);
    let tidebinder = add(&mut scenario, P1, TIDEBINDER, Zone::Hand);
    let sheriff_b = add(&mut scenario, P1, "Shoot the Sheriff", Zone::Hand);
    add_n(&mut scenario, P1, "Island", Zone::Battlefield, 3);
    add_n(&mut scenario, P1, "Swamp", Zone::Battlefield, 2);
    let explorer = add(&mut scenario, P1, "Icetill Explorer", Zone::Battlefield);
    fill_libraries(&mut scenario);
    let mut runner = scenario.build();
    evaluate_layers(runner.state_mut());
    assert!(has_hexproof(&runner, kaito), "reach-guard: hexproof before");

    let minus_two = loyalty_index(&runner, kaito, -2).expect("[-2]");
    let ability = activate_onto_stack(&mut runner, kaito, minus_two, &[explorer]);
    assert_eq!(
        counters(&runner, kaito, CounterType::Loyalty),
        2,
        "cost paid"
    );
    give_priority_to(&mut runner, P1);
    runner.cast(tidebinder).target_object(ability).resolve();
    evaluate_layers(runner.state_mut());
    TidebinderBoard {
        runner,
        kaito,
        tidebinder,
        sheriff_b,
        explorer,
        sheriff_a,
    }
}

/// M03 main case: the [-2] is countered (Explorer untapped, no stun counters,
/// Kaito at loyalty 2). On A's turn Kaito is still a 3/4 Ninja creature but
/// has no hexproof and no loyalty abilities: activating any is rejected
/// because he no longer has it (not only because a loyalty ability was already
/// activated this turn). B's Shoot the Sheriff is a legal cast on him and
/// destroys him.
/// Team judge ruling 2026-12-13. CR 613.1d (layer 4 type change) + CR 613.1f
/// (layer 6 ability add/remove) + CR 613.7 (timestamp order within layer 6) +
/// CR 613.6. CR 701.6a (countered ability), CR 701.6b (no refund).
#[test]
fn m03_kaito_under_tidebinder_stays_a_creature_without_hexproof() {
    let mut tb = kaito_minus_two_countered_by_tidebinder();
    let r = &mut tb.runner;
    assert!(r.state().stack.is_empty());
    assert_eq!(zone(r, tb.tidebinder), Zone::Battlefield);
    assert!(!o(r, tb.explorer).tapped, "the [-2] was countered");
    assert_eq!(counters(r, tb.explorer, CounterType::Stun), 0);
    assert_eq!(counters(r, tb.kaito, CounterType::Loyalty), 2);

    assert!(is_creature(r, tb.kaito), "still a creature (ruling)");
    assert_eq!(pt(r, tb.kaito), (Some(3), Some(4)));
    assert!(
        o(r, tb.kaito)
            .card_types
            .subtypes
            .iter()
            .any(|s| s == "Ninja"),
        "a Ninja creature (ruling): {:?}",
        o(r, tb.kaito).card_types.subtypes
    );
    assert!(!has_hexproof(r, tb.kaito), "no hexproof (ruling)");
    assert!(
        loyalty_index(r, tb.kaito, 1).is_none()
            && loyalty_index(r, tb.kaito, 0).is_none()
            && loyalty_index(r, tb.kaito, -2).is_none(),
        "Kaito lost his loyalty abilities"
    );
    assert_loyalty_abilities_gone(r, tb.kaito);

    give_priority_to(r, P1);
    let outcome = r.cast(tb.sheriff_b).target_object(tb.kaito).resolve();
    assert_eq!(
        outcome.zone_of(tb.kaito),
        Zone::Graveyard,
        "Shoot the Sheriff destroys the non-outlaw creature Kaito"
    );
}

/// M03(b): on B's turn (Tidebinder still there) Kaito is a noncreature
/// planeswalker with loyalty 2 and no abilities.
/// CR 613.1f + Tidebinder text ("for as long as this creature remains").
#[test]
fn m03b_kaito_under_tidebinder_on_opponents_turn() {
    let mut tb = kaito_minus_two_countered_by_tidebinder();
    let r = &mut tb.runner;
    advance_to(r, P1, Phase::PreCombatMain);
    evaluate_layers(r.state_mut());
    assert!(!is_creature(r, tb.kaito));
    assert!(o(r, tb.kaito)
        .card_types
        .core_types
        .contains(&CoreType::Planeswalker));
    assert_eq!(counters(r, tb.kaito, CounterType::Loyalty), 2);
    assert!(o(r, tb.kaito).abilities.is_empty(), "no abilities");
    assert!(!has_hexproof(r, tb.kaito));
}

/// M03(c) (plan: needs judge, confirmation only): on A's following turn, with
/// Tidebinder still on the battlefield, Kaito is again a 3/4 creature without
/// hexproof and activating any loyalty ability is rejected.
/// Same reasoning as the 2026-12-13 ruling: CR 613.6 + CR 613.7.
#[test]
fn m03c_kaito_under_tidebinder_on_his_controllers_next_turn() {
    let mut tb = kaito_minus_two_countered_by_tidebinder();
    let r = &mut tb.runner;
    advance_to(r, P1, Phase::PreCombatMain);
    advance_to(r, P0, Phase::PreCombatMain);
    evaluate_layers(r.state_mut());
    assert_eq!(zone(r, tb.tidebinder), Zone::Battlefield);
    assert!(is_creature(r, tb.kaito), "3/4 creature again on A's turn");
    assert_eq!(pt(r, tb.kaito), (Some(3), Some(4)));
    assert!(!has_hexproof(r, tb.kaito));
    // A new turn: the once-per-turn loyalty limit is fresh, so the lost
    // abilities are the only reason for the rejection.
    assert_loyalty_abilities_gone(r, tb.kaito);
}

/// M03(d): once Tidebinder leaves the battlefield, Kaito regains every
/// ability, including hexproof on A's turn.
/// Tidebinder text ("for as long as this creature remains on the
/// battlefield"); CR 611.2b is not needed: the duration simply ends.
#[test]
fn m03d_kaito_regains_abilities_when_tidebinder_leaves() {
    let mut tb = kaito_minus_two_countered_by_tidebinder();
    let r = &mut tb.runner;
    assert!(!has_hexproof(r, tb.kaito), "reach-guard: lost hexproof");
    assert_eq!(priority_player(r), Some(P0));
    r.cast(tb.sheriff_a).target_object(tb.tidebinder).resolve();
    assert_eq!(zone(r, tb.tidebinder), Zone::Graveyard);
    evaluate_layers(r.state_mut());
    assert!(is_creature(r, tb.kaito));
    assert!(has_hexproof(r, tb.kaito), "hexproof is back");
    assert!(loyalty_index(r, tb.kaito, 1).is_some());
    assert!(loyalty_index(r, tb.kaito, 0).is_some());
    assert!(loyalty_index(r, tb.kaito, -2).is_some());
}

// ===========================================================================
// Shoot the Sheriff and outlaws (whole-table review 2026-12-18, RU-01)
// ===========================================================================

/// "Destroy target non-outlaw creature." CR 700.12: an outlaw has the
/// Assassin, Mercenary, Pirate, Rogue and/or Warlock creature type.
/// Carnivorous Cultivator is an Elf Warlock and Spyglass Siren a Siren Pirate,
/// so with both sides' Llanowar Elves on the battlefield the two Elves are
/// the only legal targets.
#[test]
fn ru01_shoot_the_sheriff_offers_only_non_outlaws() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    add_n(&mut scenario, P0, "Swamp", Zone::Battlefield, 2);
    let sheriff = add(&mut scenario, P0, "Shoot the Sheriff", Zone::Hand);
    let siren = add(&mut scenario, P0, SIREN, Zone::Battlefield);
    let my_elves = add(&mut scenario, P0, "Llanowar Elves", Zone::Battlefield);
    let cultivator = add(
        &mut scenario,
        P1,
        "Carnivorous Cultivator",
        Zone::Battlefield,
    );
    let their_elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    let mut r = scenario.build();
    evaluate_layers(r.state_mut());
    for (id, subtype) in [(cultivator, "Warlock"), (siren, "Pirate")] {
        assert!(
            o(&r, id).card_types.subtypes.iter().any(|s| s == subtype),
            "reach-guard: {} is a {subtype}",
            o(&r, id).name
        );
    }

    let legal = first_slot_legal_targets(&mut r, sheriff).expect("the cast starts");
    assert!(legal.contains(&TargetRef::Object(my_elves)), "{legal:?}");
    assert!(legal.contains(&TargetRef::Object(their_elves)), "{legal:?}");
    assert!(
        !legal.contains(&TargetRef::Object(cultivator)),
        "a Warlock is an outlaw: {legal:?}"
    );
    assert!(
        !legal.contains(&TargetRef::Object(siren)),
        "a Pirate is an outlaw: {legal:?}"
    );

    // Naming the outlaw anyway is refused, and it stays on the battlefield.
    let card_id = o(&r, sheriff).card_id;
    r.act(GameAction::CastSpell {
        object_id: sheriff,
        card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    })
    .expect("the cast starts again");
    assert!(matches!(
        r.state().waiting_for,
        WaitingFor::TargetSelection { .. }
    ));
    assert!(
        r.act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(cultivator)),
        })
        .is_err(),
        "an outlaw is not a legal target"
    );
    assert_eq!(zone(&r, cultivator), Zone::Battlefield);
}

/// CR 601.2c: with only outlaws on the battlefield Shoot the Sheriff has no
/// legal target, so it can't be cast at all.
#[test]
fn ru01_shoot_the_sheriff_cannot_be_cast_when_every_creature_is_an_outlaw() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    add_n(&mut scenario, P0, "Swamp", Zone::Battlefield, 2);
    let sheriff = add(&mut scenario, P0, "Shoot the Sheriff", Zone::Hand);
    add(&mut scenario, P0, SIREN, Zone::Battlefield);
    add(
        &mut scenario,
        P1,
        "Carnivorous Cultivator",
        Zone::Battlefield,
    );
    let mut r = scenario.build();
    evaluate_layers(r.state_mut());

    assert!(!engine::game::casting::can_cast_object_now(
        r.state(),
        P0,
        sheriff
    ));
    let (actions, _, _) = legal_actions_full(r.state());
    assert!(
        !actions
            .iter()
            .any(|a| matches!(a, GameAction::CastSpell { object_id, .. } if *object_id == sheriff)),
        "no legal target, so the cast is not offered"
    );
}

/// Caught in the Crossfire, Oracle text as printed (Scryfall, 2026-12-19).
const CROSSFIRE: &str = "Spree (Choose one or more additional costs.)\n+ {1} — Caught in the Crossfire deals 2 damage to each outlaw creature. (Assassins, Mercenaries, Pirates, Rogues, and Warlocks are outlaws.)\n+ {1} — Caught in the Crossfire deals 2 damage to each non-outlaw creature.";

/// Casts Caught in the Crossfire with the one spree mode `mode` on a board of
/// two Llanowar Elves (one a side), A's Spyglass Siren (Siren Pirate) and B's
/// Carnivorous Cultivator (Elf Warlock). Returns (runner, elves, outlaws).
fn crossfire(mode: usize) -> (GameRunner, [ObjectId; 2], [ObjectId; 2]) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    add_n(&mut scenario, P0, "Swamp", Zone::Battlefield, 3);
    let spell = scenario
        .add_spell_to_hand_from_oracle(P0, "Caught in the Crossfire", true, CROSSFIRE)
        .id();
    let siren = add(&mut scenario, P0, SIREN, Zone::Battlefield);
    let my_elves = add(&mut scenario, P0, "Llanowar Elves", Zone::Battlefield);
    let cultivator = add(
        &mut scenario,
        P1,
        "Carnivorous Cultivator",
        Zone::Battlefield,
    );
    let their_elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    let mut r = scenario.build();
    evaluate_layers(r.state_mut());

    let card_id = o(&r, spell).card_id;
    r.act(GameAction::CastSpell {
        object_id: spell,
        card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    })
    .expect("the cast starts");
    for _ in 0..20 {
        let waiting = r.state().waiting_for.clone();
        let step = match &waiting {
            WaitingFor::Priority { .. } if r.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } => r.act(GameAction::PassPriority),
            WaitingFor::ModeChoice { .. } => r.act(GameAction::SelectModes {
                indices: vec![mode],
            }),
            other => panic!("unexpected stop while casting Caught in the Crossfire: {other:?}"),
        };
        step.unwrap_or_else(|e| panic!("{e:?} at {waiting:?}"));
    }
    assert!(r.state().stack.is_empty(), "the spell resolved");
    (r, [my_elves, their_elves], [siren, cultivator])
}

/// RU-01, same parse: "each non-outlaw creature" is every creature that is
/// none of the five outlaw types (CR 700.12). The Elves take 2 and die; the
/// Pirate and the Warlock are not dealt damage.
#[test]
fn ru01_caught_in_the_crossfire_non_outlaw_mode_spares_outlaws() {
    let (r, elves, outlaws) = crossfire(1);
    for id in elves {
        assert_eq!(zone(&r, id), Zone::Graveyard, "a non-outlaw took 2");
    }
    for id in outlaws {
        assert_eq!(zone(&r, id), Zone::Battlefield, "{}", o(&r, id).name);
        assert_eq!(o(&r, id).damage_marked, 0, "{}", o(&r, id).name);
    }
}

/// The other mode is the complement: only the outlaws are dealt damage.
#[test]
fn ru01_caught_in_the_crossfire_outlaw_mode_spares_non_outlaws() {
    let (r, elves, outlaws) = crossfire(0);
    for id in elves {
        assert_eq!(zone(&r, id), Zone::Battlefield, "a non-outlaw is spared");
        assert_eq!(o(&r, id).damage_marked, 0);
    }
    let [siren, cultivator] = outlaws;
    assert_eq!(zone(&r, siren), Zone::Graveyard, "the 1/1 Pirate took 2");
    assert!(
        zone(&r, cultivator) != Zone::Battlefield || o(&r, cultivator).damage_marked == 2,
        "the Warlock took 2"
    );
}

// ===========================================================================
// M04 Kaito: hexproof/targeting windows, damage while a creature, sweepers
// ===========================================================================

fn kaito_board(
    b_hand: &[&str],
    b_lands: &[&str],
) -> (GameRunner, ObjectId, ObjectId, Vec<ObjectId>) {
    kaito_board_with(b_hand, b_lands, &[])
}

/// `kaito_board` with more creatures on A's side.
fn kaito_board_with(
    b_hand: &[&str],
    b_lands: &[&str],
    more_a_creatures: &[&str],
) -> (GameRunner, ObjectId, ObjectId, Vec<ObjectId>) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Battlefield);
    let siren = add(&mut scenario, P0, SIREN, Zone::Battlefield);
    // A second legal creature target, so the engine asks for a target instead
    // of auto-picking the only legal one.
    add(&mut scenario, P0, SALT_VAMPIRE, Zone::Battlefield);
    for name in more_a_creatures {
        add(&mut scenario, P0, name, Zone::Battlefield);
    }
    let spells: Vec<ObjectId> = b_hand
        .iter()
        .map(|n| add(&mut scenario, P1, n, Zone::Hand))
        .collect();
    for land in b_lands {
        add(&mut scenario, P1, land, Zone::Battlefield);
    }
    fill_libraries(&mut scenario);
    let mut runner = scenario.build();
    evaluate_layers(runner.state_mut());
    (runner, kaito, siren, spells)
}

/// M04(a): on A's turn B can't target Kaito with Bitter Triumph (hexproof).
/// CR 702.11b.
#[test]
fn m04a_bitter_triumph_cannot_target_kaito_on_his_turn() {
    let (mut r, kaito, siren, spells) =
        kaito_board(&["Bitter Triumph", "Forest"], &["Swamp", "Swamp"]);
    let triumph = spells[0];
    assert!(has_hexproof(&r, kaito));
    give_priority_to(&mut r, P1);
    let legal = first_slot_legal_targets(&mut r, triumph).expect("cast can start");
    assert!(
        legal.contains(&TargetRef::Object(siren)),
        "reach-guard: the Siren is a legal target"
    );
    assert!(
        !legal.contains(&TargetRef::Object(kaito)),
        "hexproof Kaito must not be offered: {legal:?}"
    );
    assert_eq!(zone(&r, triumph), Zone::Hand);
    assert_eq!(life(&r, P1), 20);
    assert_eq!(zone(&r, kaito), Zone::Battlefield);
}

/// M04(b): on B's turn Kaito is not a creature: Shoot the Sheriff can't
/// target him, while Bitter Triumph (paying 3 life) destroys him.
/// Kaito's static applies only during his controller's turn; CR 109.2.
#[test]
fn m04b_on_bs_turn_sheriff_cannot_target_but_triumph_kills_kaito() {
    // The Siren is a Pirate, an outlaw (CR 700.12), so Shoot the Sheriff needs
    // two other creatures to ask for a target: the Vampire and the Elves.
    let (mut r, kaito, siren, spells) = kaito_board_with(
        &["Shoot the Sheriff", "Bitter Triumph"],
        &["Swamp", "Swamp", "Swamp", "Swamp"],
        &["Llanowar Elves"],
    );
    let (sheriff, triumph) = (spells[0], spells[1]);
    set_turn(&mut r, P1, Phase::PreCombatMain);
    assert!(!is_creature(&r, kaito));
    let vampire = named_on_battlefield(&r, P0, SALT_VAMPIRE)[0];
    let legal = first_slot_legal_targets(&mut r, sheriff).expect("cast can start");
    assert!(legal.contains(&TargetRef::Object(vampire)), "reach-guard");
    assert!(!legal.contains(&TargetRef::Object(siren)), "an outlaw");
    assert!(!legal.contains(&TargetRef::Object(kaito)));
    assert_eq!(zone(&r, sheriff), Zone::Hand);

    cast_onto_stack(&mut r, triumph, &[kaito]);
    r.advance_until_stack_empty();
    assert_eq!(zone(&r, kaito), Zone::Graveyard);
    assert_eq!(life(&r, P1), 17, "paid 3 life");
    assert_eq!(zone(&r, sheriff), Zone::Hand);
}

/// M04(c): B's Day of Judgment on B's turn leaves Kaito (not a creature) on
/// the battlefield; the Siren dies.
#[test]
fn m04c_day_of_judgment_on_bs_turn_spares_kaito() {
    let (mut r, kaito, siren, spells) = kaito_board(
        &["Day of Judgment"],
        &["Plains", "Plains", "Plains", "Plains"],
    );
    set_turn(&mut r, P1, Phase::PreCombatMain);
    r.cast(spells[0]).resolve();
    assert_eq!(zone(&r, siren), Zone::Graveyard, "reach-guard: it resolved");
    assert_eq!(zone(&r, kaito), Zone::Battlefield);
    assert_eq!(counters(&r, kaito, CounterType::Loyalty), 4);
}

/// A's main phase: Kaito, 5 lands, Deadly Cover-Up in hand; B's graveyard
/// holds `b_graveyard`.
fn m04d_board(b_graveyard: &[&str]) -> (GameRunner, ObjectId, ObjectId, Vec<ObjectId>) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Battlefield);
    let coverup = add(&mut scenario, P0, "Deadly Cover-Up", Zone::Hand);
    add_n(&mut scenario, P0, "Swamp", Zone::Battlefield, 3);
    add_n(&mut scenario, P0, "Island", Zone::Battlefield, 2);
    let gy: Vec<ObjectId> = b_graveyard
        .iter()
        .map(|n| add(&mut scenario, P1, n, Zone::Graveyard))
        .collect();
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    evaluate_layers(r.state_mut());
    assert!(is_creature(&r, kaito) && has_hexproof(&r, kaito));
    (r, kaito, coverup, gy)
}

/// M04(d): on A's turn A's own Deadly Cover-Up (no evidence collected)
/// destroys Kaito, a creature then; hexproof is irrelevant (no target). With
/// no evidence, nothing is exiled from B's graveyard.
/// Deadly Cover-Up text ("If evidence was collected, ...").
#[test]
fn m04d_own_deadly_cover_up_destroys_kaito_on_as_turn() {
    let (mut r, kaito, coverup, gy) = m04d_board(&["Spell Snare"]);
    let outcome = r.cast(coverup).decline_optional().resolve();
    assert_eq!(outcome.zone_of(kaito), Zone::Graveyard);
    assert_eq!(outcome.zone_of(coverup), Zone::Graveyard);
    assert_eq!(
        zone(&r, gy[0]),
        Zone::Graveyard,
        "no evidence: B's graveyard is untouched"
    );
}

/// M04(d) with B's graveyard empty (the usual early-game board): Deadly
/// Cover-Up has no targets at all ("exile a card from an opponent's
/// graveyard" is not targeted and only happens if evidence was collected), so
/// it must be castable and destroy Kaito.
/// CR 115.1a (a spell is targeted only by "target [something]"), CR 115.10a.
#[test]
fn m04d_deadly_cover_up_castable_with_empty_opponent_graveyard() {
    let (mut r, kaito, coverup, _) = m04d_board(&[]);
    let outcome = r
        .cast(coverup)
        .decline_optional()
        .try_resolve()
        .expect("Deadly Cover-Up is castable without collecting evidence");
    assert_eq!(outcome.zone_of(kaito), Zone::Graveyard);
}

fn kaito_vs_hydra(hydra_counters: u32) -> (GameRunner, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Battlefield);
    let hydra = add(&mut scenario, P1, "Mossborn Hydra", Zone::Battlefield);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    set_counters(&mut r, hydra, CounterType::Plus1Plus1, hydra_counters);
    let n = hydra_counters as i32;
    assert_eq!(pt(&r, hydra), (Some(n), Some(n)));
    attack(&mut r, &[(kaito, AttackTarget::Player(P1))]);
    block(&mut r, &[(hydra, kaito)]);
    pass_until_phase(&mut r, Phase::PostCombatMain);
    (r, kaito, hydra)
}

/// M04(e): Kaito (3/4 creature) attacks and is blocked by a 3/3 Mossborn
/// Hydra: Kaito keeps all 4 loyalty (damage is marked, not removed as
/// loyalty), the Hydra dies; on B's turn Kaito is a loyalty-4 planeswalker.
/// CR 120.3e vs CR 120.3c, CR 704.5g, CR 514.2. Kaito ruling 2024-09-20.
#[test]
fn m04e_kaito_blocked_by_3_3_hydra_keeps_loyalty() {
    let (mut r, kaito, hydra) = kaito_vs_hydra(3);
    assert_eq!(zone(&r, kaito), Zone::Battlefield);
    assert_eq!(o(&r, kaito).damage_marked, 3);
    assert_eq!(counters(&r, kaito, CounterType::Loyalty), 4);
    assert_eq!(zone(&r, hydra), Zone::Graveyard);
    advance_to(&mut r, P1, Phase::PreCombatMain);
    evaluate_layers(r.state_mut());
    assert!(!is_creature(&r, kaito));
    assert_eq!(counters(&r, kaito, CounterType::Loyalty), 4);
    assert_eq!(o(&r, kaito).damage_marked, 0, "CR 514.2");
}

/// M04(f): blocked by a 4/4 Hydra, Kaito (toughness 4) takes lethal damage and
/// is destroyed; the Hydra survives with 3 damage.
/// CR 704.5g.
#[test]
fn m04f_kaito_blocked_by_4_4_hydra_dies() {
    let (r, kaito, hydra) = kaito_vs_hydra(4);
    assert_eq!(zone(&r, kaito), Zone::Graveyard);
    assert_eq!(zone(&r, hydra), Zone::Battlefield);
    assert_eq!(o(&r, hydra).damage_marked, 3);
}

// ===========================================================================
// M05 Enduring Curiosity returns as an enchantment
// ===========================================================================

fn assert_curiosity_is_noncreature_enchantment(r: &GameRunner, curiosity: ObjectId) {
    let obj = o(r, curiosity);
    assert_eq!(obj.zone, Zone::Battlefield);
    assert_eq!(
        obj.card_types.core_types,
        vec![CoreType::Enchantment],
        "enchantment only"
    );
    assert!(
        obj.card_types.subtypes.is_empty(),
        "no creature types: {:?}",
        obj.card_types.subtypes
    );
    // CR 208.3: a noncreature permanent has no power or toughness. Phase keeps
    // the printed 4/3 in the object's P/T fields but its rules readers treat a
    // noncreature as having none, so the observable checks are the type line
    // and the attack/block eligibility (see the M05 test body).
    assert_eq!(obj.controller, P0);
}

/// M05: B's Get Lost kills Curiosity; it returns as a noncreature enchantment
/// and A gets 2 Maps. In B's combat the returned Curiosity can't block B's
/// attacking Llanowar Elves (the Siren could). On A's turn it can't attack;
/// the Siren connects and Curiosity draws. B's second Get Lost (legal on an
/// enchantment) puts it in the graveyard for good and A gets 2 more Maps.
/// Curiosity text; CR 700.4, CR 603.4 (intervening if), CR 603.10a, CR 400.7,
/// CR 508.1a and CR 509.1a (only creatures attack and block).
/// Ruling 2024-09-20 (no creature types after returning).
#[test]
fn m05_curiosity_returns_as_enchantment_and_second_removal_sticks() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let curiosity = add(&mut scenario, P0, CURIOSITY, Zone::Battlefield);
    let siren = add(&mut scenario, P0, SIREN, Zone::Battlefield);
    let elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    let get_lost_1 = add(&mut scenario, P1, "Get Lost", Zone::Hand);
    let get_lost_2 = add(&mut scenario, P1, "Get Lost", Zone::Hand);
    add_n(&mut scenario, P1, "Plains", Zone::Battlefield, 4);
    add_n(&mut scenario, P0, "Island", Zone::Library, 3);
    add_n(&mut scenario, P0, "Swamp", Zone::Library, 3);
    add_n(&mut scenario, P1, "Plains", Zone::Library, 6);
    let mut r = scenario.build();
    set_turn(&mut r, P1, Phase::PreCombatMain);

    r.cast(get_lost_1).target_object(curiosity).resolve();
    r.advance_until_stack_empty();
    evaluate_layers(r.state_mut());
    assert_curiosity_is_noncreature_enchantment(&r, curiosity);
    assert_eq!(named_on_battlefield(&r, P0, "Map").len(), 2);

    // B attacks A with the Elves: the returned Curiosity can't block.
    r.advance_to_combat();
    r.declare_attackers(&[(elves, AttackTarget::Player(P0))])
        .expect("the Elves attack A");
    for _ in 0..6 {
        if !matches!(r.state().waiting_for, WaitingFor::Priority { .. }) {
            break;
        }
        pass(&mut r);
    }
    match r.state().waiting_for.clone() {
        WaitingFor::DeclareBlockers {
            player,
            valid_blocker_ids,
            ..
        } => {
            assert_eq!(player, P0);
            assert!(valid_blocker_ids.contains(&siren), "reach-guard");
            assert!(
                !valid_blocker_ids.contains(&curiosity),
                "a noncreature can't block"
            );
        }
        other => panic!("expected A's declare blockers, got {other:?}"),
    }
    let res = r.act(GameAction::DeclareBlockers {
        assignments: vec![(curiosity, elves)],
    });
    assert!(res.is_err(), "the Curiosity can't be declared as a blocker");
    r.declare_blockers(&[]).expect("A declares no blockers");
    pass_until_phase(&mut r, Phase::PostCombatMain);
    assert_eq!(life(&r, P0), 19, "the unblocked Elves dealt 1");

    advance_to(&mut r, P0, Phase::PreCombatMain);
    evaluate_layers(r.state_mut());
    assert_curiosity_is_noncreature_enchantment(&r, curiosity);
    r.advance_to_combat();
    match &r.state().waiting_for {
        WaitingFor::DeclareAttackers {
            valid_attacker_ids, ..
        } => assert!(
            !valid_attacker_ids.contains(&curiosity),
            "a noncreature can't attack"
        ),
        other => panic!("expected declare attackers, got {other:?}"),
    }
    r.declare_attackers(&[(siren, AttackTarget::Player(P1))])
        .expect("Siren attacks");
    block(&mut r, &[]);
    let outcome = r.combat_damage();
    assert_eq!(life(&r, P1), 19);
    assert_eq!(outcome.hand_drawn(P0), 1, "Curiosity still draws");

    advance_to(&mut r, P1, Phase::PreCombatMain);
    r.cast(get_lost_2).target_object(curiosity).resolve();
    r.advance_until_stack_empty();
    assert_eq!(
        zone(&r, curiosity),
        Zone::Graveyard,
        "not a creature when it died: stays in the graveyard"
    );
    assert_eq!(named_on_battlefield(&r, P0, "Map").len(), 4);
}

/// M05 sub-case: B's Day of Judgment with A controlling Curiosity and Siren:
/// the Siren stays in the graveyard, Curiosity returns as an enchantment.
#[test]
fn m05b_day_of_judgment_curiosity_returns_siren_stays_dead() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let curiosity = add(&mut scenario, P0, CURIOSITY, Zone::Battlefield);
    let siren = add(&mut scenario, P0, SIREN, Zone::Battlefield);
    let doj = add(&mut scenario, P1, "Day of Judgment", Zone::Hand);
    add_n(&mut scenario, P1, "Plains", Zone::Battlefield, 4);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    set_turn(&mut r, P1, Phase::PreCombatMain);
    r.cast(doj).resolve();
    r.advance_until_stack_empty();
    evaluate_layers(r.state_mut());
    assert_eq!(zone(&r, siren), Zone::Graveyard);
    assert_curiosity_is_noncreature_enchantment(&r, curiosity);
}

// ===========================================================================
// M06 Enduring Curiosity does not return
// ===========================================================================

/// B's turn, A controls only Enduring Curiosity (plus whatever `a_extra`
/// names); B has `b_hand` in hand and `b_board` on the battlefield.
fn curiosity_vs(
    a_extra: &[&str],
    b_hand: &[&str],
    b_board: &[&str],
) -> (
    GameRunner,
    ObjectId,
    Vec<ObjectId>,
    Vec<ObjectId>,
    Vec<ObjectId>,
) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let curiosity = add(&mut scenario, P0, CURIOSITY, Zone::Battlefield);
    let a: Vec<ObjectId> = a_extra
        .iter()
        .map(|n| add(&mut scenario, P0, n, Zone::Battlefield))
        .collect();
    let hand: Vec<ObjectId> = b_hand
        .iter()
        .map(|n| add(&mut scenario, P1, n, Zone::Hand))
        .collect();
    let board: Vec<ObjectId> = b_board
        .iter()
        .map(|n| add(&mut scenario, P1, n, Zone::Battlefield))
        .collect();
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    set_turn(&mut r, P1, Phase::PreCombatMain);
    (r, curiosity, a, hand, board)
}

fn assert_not_returned(r: &GameRunner, curiosity: ObjectId, expected: Zone) {
    assert_eq!(zone(r, curiosity), expected);
    assert!(
        named_on_battlefield(r, P0, CURIOSITY).is_empty(),
        "Curiosity must not return to the battlefield"
    );
    assert!(r.state().stack.is_empty(), "no return trigger pending");
}

/// M06(a): Torch the Tower bargained (B sacrifices a Map token made by its own
/// Spyglass Siren; the plan's Clue is the same class: a token) deals 3 to
/// Curiosity: it is exiled instead of dying and doesn't return; B scries 1.
/// Torch ruling 2023-09-01; CR 614.6, CR 603.2g.
#[test]
fn m06a_torch_the_tower_bargained_exiles_curiosity() {
    let (mut r, curiosity, _, hand, _) =
        curiosity_vs(&[], &["Torch the Tower", SIREN], &["Mountain", "Island"]);
    let (torch, b_siren) = (hand[0], hand[1]);
    r.cast(b_siren).resolve();
    r.advance_until_stack_empty();
    let map = named_on_battlefield(&r, P1, "Map");
    assert_eq!(map.len(), 1, "B's Siren made a Map token");
    let outcome = r
        .cast(torch)
        .accept_optional()
        .sacrifice_with(&map)
        .target_object(curiosity)
        .resolve();
    r.advance_until_stack_empty();
    assert!(
        named_on_battlefield(&r, P1, "Map").is_empty(),
        "the Map was sacrificed for bargain"
    );
    assert!(
        outcome.events().iter().any(|e| matches!(
            e,
            engine::types::events::GameEvent::DamageDealt { target: TargetRef::Object(t), amount: 3, .. }
                if *t == curiosity
        )),
        "bargained: 3 damage"
    );
    assert!(
        outcome.events().iter().any(|e| matches!(
            e,
            engine::types::events::GameEvent::PlayerPerformedAction {
                player_id: P1,
                action: engine::types::events::PlayerActionKind::Scry,
                ..
            }
        )),
        "bargained: B scries 1"
    );
    assert_not_returned(&r, curiosity, Zone::Exile);
}

/// M06(b): Torch the Tower unbargained deals 2 (Curiosity 4/3 survives); later
/// the same turn Bitter Triumph destroys it and it is exiled instead.
/// Torch ruling 2023-09-01 ("if it would die this turn for any reason").
#[test]
fn m06b_torch_unbargained_then_bitter_triumph_exiles_curiosity() {
    let (mut r, curiosity, _, hand, _) = curiosity_vs(
        &[],
        &["Torch the Tower", "Bitter Triumph"],
        &["Mountain", "Swamp", "Swamp"],
    );
    let (torch, triumph) = (hand[0], hand[1]);
    r.cast(torch)
        .decline_optional()
        .target_object(curiosity)
        .resolve();
    r.advance_until_stack_empty();
    assert_eq!(zone(&r, curiosity), Zone::Battlefield);
    assert_eq!(o(&r, curiosity).damage_marked, 2);
    cast_onto_stack(&mut r, triumph, &[curiosity]);
    r.advance_until_stack_empty();
    assert_not_returned(&r, curiosity, Zone::Exile);
}

/// M06(c): Day of Black Sun with X=4 makes Curiosity (mana value 4) and A's
/// Spyglass Siren (mana value 1) lose all abilities, then destroys them:
/// Curiosity stays in the graveyard (its dies trigger no longer exists).
/// Day of Black Sun ruling 2025-10-02; CR 603.10a; CR 613.1f.
#[test]
fn m06c_day_of_black_sun_x4_curiosity_stays_dead() {
    let (mut r, curiosity, a, hand, _) =
        curiosity_vs(&[SIREN], &["Day of Black Sun"], &["Swamp"; 6]);
    let siren = a[0];
    r.cast(hand[0]).x(4).resolve();
    r.advance_until_stack_empty();
    assert_eq!(zone(&r, siren), Zone::Graveyard, "mana value 1 <= 4");
    assert_not_returned(&r, curiosity, Zone::Graveyard);
}

/// M06(d): Strategic Betrayal targeting A: A exiles Curiosity (its only
/// creature) and A's graveyard.
#[test]
fn m06d_strategic_betrayal_exiles_curiosity_and_graveyard() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let curiosity = add(&mut scenario, P0, CURIOSITY, Zone::Battlefield);
    let gy_card = add(&mut scenario, P0, "Spell Snare", Zone::Graveyard);
    let betrayal = add(&mut scenario, P1, "Strategic Betrayal", Zone::Hand);
    add_n(&mut scenario, P1, "Swamp", Zone::Battlefield, 2);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    set_turn(&mut r, P1, Phase::PreCombatMain);
    r.cast(betrayal).target_player(P0).resolve();
    r.advance_until_stack_empty();
    assert_eq!(zone(&r, gy_card), Zone::Exile, "A's graveyard is exiled");
    assert_not_returned(&r, curiosity, Zone::Exile);
}

/// M06(e): with Rest in Peace on the battlefield, Bitter Triumph's destroy
/// exiles Curiosity; nothing triggers.
/// Rest in Peace ruling 2018-03-16; CR 614.6, CR 603.2g.
#[test]
fn m06e_rest_in_peace_then_bitter_triumph_exiles_curiosity() {
    let (mut r, curiosity, _, hand, _) = curiosity_vs(
        &[],
        &["Bitter Triumph"],
        &["Rest in Peace", "Swamp", "Swamp"],
    );
    cast_onto_stack(&mut r, hand[0], &[curiosity]);
    r.advance_until_stack_empty();
    assert_not_returned(&r, curiosity, Zone::Exile);
}

/// M06(f): B controls Head of the Hunt; Bitter Triumph destroys Curiosity,
/// which is exiled instead; B's reflexive trigger makes a 2/2 green Wolf.
/// Head of the Hunt ruling 2026-06-29; CR 603.12 (reflexive trigger).
#[test]
fn m06f_head_of_the_hunt_exiles_curiosity_and_makes_a_wolf() {
    let (mut r, curiosity, _, hand, _) = curiosity_vs(
        &[],
        &["Bitter Triumph"],
        &["Head of the Hunt", "Swamp", "Swamp"],
    );
    cast_onto_stack(&mut r, hand[0], &[curiosity]);
    r.advance_until_stack_empty();
    assert_not_returned(&r, curiosity, Zone::Exile);
    let wolves = named_on_battlefield(&r, P1, "Wolf");
    assert_eq!(wolves.len(), 1, "a Wolf token for B");
    assert_eq!(pt(&r, wolves[0]), (Some(2), Some(2)));
}

/// M06(g): Inevitable Defeat exiles Curiosity; A loses 3 and B gains 3.
#[test]
fn m06g_inevitable_defeat_exiles_curiosity() {
    let (mut r, curiosity, _, hand, _) = curiosity_vs(
        &[],
        &["Inevitable Defeat"],
        &["Mountain", "Plains", "Swamp", "Swamp"],
    );
    r.cast(hand[0]).target_object(curiosity).resolve();
    r.advance_until_stack_empty();
    assert_not_returned(&r, curiosity, Zone::Exile);
    assert_eq!(life(&r, P0), 17);
    assert_eq!(life(&r, P1), 23);
}

/// M06(h): Seam Rip's enters trigger can't target Curiosity (mana value 4);
/// A's Spyglass Siren (mana value 1) is the legal target.
#[test]
fn m06h_seam_rip_cannot_target_curiosity() {
    let (mut r, curiosity, a, hand, _) =
        curiosity_vs(&[SIREN, SALT_VAMPIRE], &["Seam Rip"], &["Plains"]);
    let siren = a[0];
    let seam = hand[0];
    let commit = r.cast(seam).commit();
    drop(commit);
    let mut offered = None;
    for _ in 0..10 {
        match r.state().waiting_for.clone() {
            WaitingFor::TriggerTargetSelection {
                target_slots,
                selection,
                ..
            } => {
                let legal = target_slots[selection.current_slot].legal_targets.clone();
                offered = Some(legal);
                let bad = r.act(GameAction::ChooseTarget {
                    target: Some(TargetRef::Object(curiosity)),
                });
                assert!(bad.is_err(), "choosing Curiosity must be rejected");
                r.act(GameAction::ChooseTarget {
                    target: Some(TargetRef::Object(siren)),
                })
                .expect("the Siren is a legal target");
            }
            WaitingFor::Priority { .. } if r.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } => pass(&mut r),
            other => panic!("unexpected prompt {other:?}"),
        }
    }
    let offered = offered.expect("Seam Rip's trigger asked for a target");
    assert!(offered.contains(&TargetRef::Object(siren)), "reach-guard");
    assert!(!offered.contains(&TargetRef::Object(curiosity)));
    assert_eq!(zone(&r, curiosity), Zone::Battlefield);
    assert_eq!(zone(&r, siren), Zone::Exile);
}

// ===========================================================================
// M25 Kaito's ninjutsu countered by Tishana's Tidebinder
// ===========================================================================

/// M25: B counters the ninjutsu ability with Tidebinder: Kaito stays in A's
/// hand (no longer revealed), the Siren stays in hand (cost), A's 3 lands
/// stay tapped, nobody is attacking, B stays at 20; nothing loses abilities.
/// Later A casts Kaito normally and he has every ability.
/// CR 702.49a-b, CR 701.6a, CR 701.6b, CR 109.2. Kaito ruling 2024-09-20.
#[test]
fn m25_tidebinder_counters_ninjutsu() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Hand);
    let siren = add(&mut scenario, P0, SIREN, Zone::Battlefield);
    let lands = vec![
        add(&mut scenario, P0, "Island", Zone::Battlefield),
        add(&mut scenario, P0, "Swamp", Zone::Battlefield),
        add(&mut scenario, P0, "Watery Grave", Zone::Hand),
        add(&mut scenario, P0, "Island", Zone::Battlefield),
    ];
    let tidebinder = add(&mut scenario, P1, TIDEBINDER, Zone::Hand);
    add_n(&mut scenario, P1, "Island", Zone::Battlefield, 3);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    put_watery_grave(&mut r, lands[2]);
    evaluate_layers(r.state_mut());

    attack(&mut r, &[(siren, AttackTarget::Player(P1))]);
    block(&mut r, &[]);
    r.act(GameAction::ActivateNinjutsu {
        ninjutsu_object_id: kaito,
        creature_to_return: siren,
    })
    .expect("ninjutsu");
    let ability = r.state().stack.back().unwrap().id;
    assert!(r.state().holds_stack_bound_reveal(kaito), "revealed");
    give_priority_to(&mut r, P1);
    r.cast(tidebinder).target_object(ability).resolve();
    assert!(r.state().stack.is_empty());
    assert_eq!(zone(&r, kaito), Zone::Hand);
    assert!(!r.state().holds_stack_bound_reveal(kaito));
    assert_eq!(zone(&r, siren), Zone::Hand);
    assert_eq!(tapped_count(&r, &lands), 3, "no refund");
    assert!(
        r.state()
            .combat
            .as_ref()
            .is_none_or(|c| c.attackers.is_empty()),
        "no attackers left"
    );
    assert!(
        r.state()
            .transient_continuous_effects
            .iter()
            .all(|e| e.source_id != tidebinder),
        "no lose-all-abilities effect (source was a card in hand)"
    );
    pass_until_phase(&mut r, Phase::PostCombatMain);
    assert_eq!(life(&r, P1), 20);

    advance_to(&mut r, P1, Phase::PreCombatMain);
    advance_to(&mut r, P0, Phase::PreCombatMain);
    r.cast(kaito).resolve();
    evaluate_layers(r.state_mut());
    assert_eq!(zone(&r, kaito), Zone::Battlefield);
    assert!(is_creature(&r, kaito));
    assert!(has_hexproof(&r, kaito));
    assert!(loyalty_index(&r, kaito, 1).is_some());
    assert!(loyalty_index(&r, kaito, 0).is_some());
    assert!(loyalty_index(&r, kaito, -2).is_some());
}

// ===========================================================================
// M26 Stun counters: Kaito's -2 and Floodpits Drowner
// ===========================================================================

/// M26(a): Kaito's [-2] on B's untapped Llanowar Elves: tapped with 2 stun
/// counters, Kaito at 2. B's next two untap steps each remove a stun counter
/// instead of untapping; the third untaps it.
/// CR 122.1d, CR 502.3. Kaito ruling 2024-09-20 (stun replacement).
#[test]
fn m26a_kaito_minus_two_stun_counters_over_untap_steps() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Battlefield);
    let elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    add_n(&mut scenario, P0, "Island", Zone::Library, 10);
    add_n(&mut scenario, P1, "Forest", Zone::Library, 10);
    let mut r = scenario.build();
    evaluate_layers(r.state_mut());
    let idx = loyalty_index(&r, kaito, -2).expect("[-2]");
    r.activate(kaito, idx).target_object(elves).resolve();
    assert!(o(&r, elves).tapped);
    assert_eq!(counters(&r, elves, CounterType::Stun), 2);
    assert_eq!(counters(&r, kaito, CounterType::Loyalty), 2);

    advance_to(&mut r, P1, Phase::Upkeep);
    assert!(o(&r, elves).tapped, "first untap: still tapped");
    assert_eq!(counters(&r, elves, CounterType::Stun), 1);
    advance_to(&mut r, P0, Phase::PreCombatMain);
    advance_to(&mut r, P1, Phase::Upkeep);
    assert!(o(&r, elves).tapped, "second untap: still tapped");
    assert_eq!(counters(&r, elves, CounterType::Stun), 0);
    advance_to(&mut r, P0, Phase::PreCombatMain);
    advance_to(&mut r, P1, Phase::Upkeep);
    assert!(!o(&r, elves).tapped, "third untap: untaps");
}

/// M26(a) stun half, runnable today: the board the [-2] would leave (B's
/// Llanowar Elves tapped with two stun counters; staged as setup because the
/// [-2] itself is blocked by the loyalty bug). B's next two untap steps each
/// remove one stun counter instead of untapping it; the third untaps it.
/// CR 122.1d, CR 502.3.
#[test]
fn m26a_two_stun_counters_hold_a_creature_through_two_untap_steps() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    add_n(&mut scenario, P0, "Island", Zone::Library, 10);
    add_n(&mut scenario, P1, "Forest", Zone::Library, 10);
    let mut r = scenario.build();
    r.state_mut().objects.get_mut(&elves).unwrap().tapped = true;
    set_counters(&mut r, elves, CounterType::Stun, 2);

    advance_to(&mut r, P1, Phase::Upkeep);
    assert!(o(&r, elves).tapped, "first untap: still tapped");
    assert_eq!(counters(&r, elves, CounterType::Stun), 1);
    advance_to(&mut r, P0, Phase::PreCombatMain);
    advance_to(&mut r, P1, Phase::Upkeep);
    assert!(o(&r, elves).tapped, "second untap: still tapped");
    assert_eq!(counters(&r, elves, CounterType::Stun), 0);
    advance_to(&mut r, P0, Phase::PreCombatMain);
    advance_to(&mut r, P1, Phase::Upkeep);
    assert!(!o(&r, elves).tapped, "third untap: untaps");
}

/// M26(b): on B's turn (beginning of combat) A flashes in Floodpits Drowner;
/// its ETB taps B's 4/4 Mossborn Hydra with a stun counter, so the Hydra can't
/// attack. On A's next turn the Drowner's ability (legal: under A's control
/// since A's turn began) shuffles both into their owners' libraries.
/// CR 122.1d, CR 302.6. Drowner text.
#[test]
fn m26b_drowner_flash_stun_then_shuffle_both_away() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drowner = add(&mut scenario, P0, DROWNER, Zone::Hand);
    add_n(&mut scenario, P0, "Island", Zone::Battlefield, 4);
    let hydra = add(&mut scenario, P1, "Mossborn Hydra", Zone::Battlefield);
    // An untapped B creature, so B's declare attackers prompt is guaranteed.
    let elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    set_counters(&mut r, hydra, CounterType::Plus1Plus1, 4);
    set_turn(&mut r, P1, Phase::BeginCombat);
    give_priority_to(&mut r, P0);
    r.cast(drowner).target_object(hydra).resolve();
    assert_eq!(zone(&r, drowner), Zone::Battlefield);
    assert!(o(&r, hydra).tapped);
    assert_eq!(counters(&r, hydra, CounterType::Stun), 1);

    // Back to B: B tries to attack with the stunned, tapped Hydra.
    for _ in 0..6 {
        if matches!(r.state().waiting_for, WaitingFor::DeclareAttackers { .. })
            || r.state().phase != Phase::BeginCombat
        {
            break;
        }
        pass(&mut r);
    }
    match r.state().waiting_for.clone() {
        WaitingFor::DeclareAttackers {
            player,
            valid_attacker_ids,
            ..
        } => {
            assert_eq!(player, P1);
            assert!(valid_attacker_ids.contains(&elves), "reach-guard");
            assert!(!valid_attacker_ids.contains(&hydra));
        }
        other => panic!("expected B's declare attackers, got {other:?}"),
    }
    let res = r.act(GameAction::DeclareAttackers {
        attacks: vec![(hydra, AttackTarget::Player(P0))],
        bands: vec![],
    });
    assert!(res.is_err(), "the tapped, stunned Hydra can't attack");
    assert!(!is_attacking(&r, hydra));

    advance_to(&mut r, P0, Phase::PreCombatMain);
    assert_eq!(counters(&r, hydra, CounterType::Stun), 1);
    let outcome = r.activate(drowner, 0).target_object(hydra).resolve();
    assert_eq!(outcome.zone_of(drowner), Zone::Library);
    assert_eq!(outcome.zone_of(hydra), Zone::Library);
    assert!(r.state().players[0].library.contains(&drowner));
    assert!(r.state().players[1].library.contains(&hydra));
}

/// M26(c): Drowner cast in A's own main phase can't use its {T} ability that
/// turn (summoning sick; vigilance doesn't help a {T} cost).
/// CR 302.6.
#[test]
fn m26c_drowner_cast_this_turn_cannot_activate() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drowner = add(&mut scenario, P0, DROWNER, Zone::Hand);
    let islands: Vec<ObjectId> = (0..4)
        .map(|_| add(&mut scenario, P0, "Island", Zone::Battlefield))
        .collect();
    let elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    r.cast(drowner).target_object(elves).resolve();
    assert_eq!(counters(&r, elves, CounterType::Stun), 1, "reach-guard");
    let tapped_before = tapped_count(&r, &islands);
    let res = activate_raw(&mut r, drowner, 0);
    assert!(res.is_err(), "sick Drowner can't pay {{T}}");
    assert_eq!(zone(&r, drowner), Zone::Battlefield);
    assert_eq!(zone(&r, elves), Zone::Battlefield);
    assert_eq!(tapped_count(&r, &islands), tapped_before);
    assert!(r.state().stack.is_empty());
}

fn drowner_ready() -> (GameRunner, ObjectId, ObjectId, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drowner = add(&mut scenario, P0, DROWNER, Zone::Battlefield);
    add_n(&mut scenario, P0, "Island", Zone::Battlefield, 2);
    let elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    // A second stunned creature, so the target prompt is shown rather than
    // auto-answered with the only legal target.
    let elves2 = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    let claw = add(&mut scenario, P1, "Hired Claw", Zone::Battlefield);
    let sheriff = add(&mut scenario, P1, "Shoot the Sheriff", Zone::Hand);
    add_n(&mut scenario, P1, "Swamp", Zone::Battlefield, 2);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    set_counters(&mut r, elves, CounterType::Stun, 1);
    set_counters(&mut r, elves2, CounterType::Stun, 1);
    (r, drowner, elves, claw, sheriff)
}

/// M26(d) part 1: the Drowner's ability can't target a creature without a stun
/// counter (Hired Claw); the stunned Elves are offered.
#[test]
fn m26d_drowner_cannot_target_creature_without_stun_counter() {
    let (mut r, drowner, elves, claw, _) = drowner_ready();
    activate_raw(&mut r, drowner, 0).expect("activation starts");
    match r.state().waiting_for.clone() {
        WaitingFor::TargetSelection {
            target_slots,
            selection,
            ..
        } => {
            let legal = &target_slots[selection.current_slot].legal_targets;
            assert!(legal.contains(&TargetRef::Object(elves)), "reach-guard");
            assert!(!legal.contains(&TargetRef::Object(claw)));
            let bad = r.act(GameAction::ChooseTarget {
                target: Some(TargetRef::Object(claw)),
            });
            assert!(bad.is_err());
        }
        other => panic!("expected target selection, got {other:?}"),
    }
}

/// M26(d) part 2: the stunned target leaves before the ability resolves (B
/// kills its own Elves with Shoot the Sheriff): the ability doesn't resolve
/// and the Drowner stays on the battlefield, tapped.
/// CR 608.2b. Drowner ruling 2024-09-20.
#[test]
fn m26d_drowner_target_gone_drowner_stays() {
    let (mut r, drowner, elves, _, sheriff) = drowner_ready();
    activate_onto_stack(&mut r, drowner, 0, &[elves]);
    give_priority_to(&mut r, P1);
    r.cast(sheriff).target_object(elves).resolve();
    r.advance_until_stack_empty();
    assert_eq!(zone(&r, elves), Zone::Graveyard);
    assert_eq!(zone(&r, drowner), Zone::Battlefield, "not shuffled away");
    assert!(o(&r, drowner).tapped);
}

/// M26(d) part 3: the target loses its last stun counter before the ability
/// resolves (B sacrifices Vampire Hexmage to remove all counters from its
/// Elves). The Elves are no longer "a creature with a stun counter on it", so
/// the only target is illegal: the ability doesn't resolve, nothing is
/// shuffled, and the Drowner stays on the battlefield, tapped.
/// CR 608.2b (a target whose characteristics changed can become illegal).
/// Drowner ruling 2024-09-20.
#[test]
fn m26d_drowner_target_loses_its_stun_counter_drowner_stays() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drowner = add(&mut scenario, P0, DROWNER, Zone::Battlefield);
    add_n(&mut scenario, P0, "Island", Zone::Battlefield, 2);
    let elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    let hexmage = add(&mut scenario, P1, "Vampire Hexmage", Zone::Battlefield);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    set_counters(&mut r, elves, CounterType::Stun, 1);
    let drown = activate_onto_stack(&mut r, drowner, 0, &[elves]);
    assert!(o(&r, drowner).tapped, "{{T}} paid");
    give_priority_to(&mut r, P1);
    activate_onto_stack(&mut r, hexmage, 0, &[elves]);
    assert_eq!(zone(&r, hexmage), Zone::Graveyard, "sacrificed as a cost");
    assert_eq!(
        r.state().stack.len(),
        2,
        "Hexmage's ability above the Drowner's"
    );
    r.resolve_top();
    assert_eq!(
        counters(&r, elves, CounterType::Stun),
        0,
        "reach-guard: the stun counter is gone"
    );
    assert!(
        r.state().stack.iter().any(|e| e.id == drown),
        "the Drowner's ability is still waiting"
    );
    r.advance_until_stack_empty();
    final_priority(&r);
    assert_eq!(zone(&r, elves), Zone::Battlefield, "not shuffled away");
    assert_eq!(zone(&r, drowner), Zone::Battlefield, "not shuffled away");
    assert!(o(&r, drowner).tapped);
}

/// M26(e): the target is a creature token (B's Illusion from The Theorist's
/// +1) with a stun counter from the Drowner's ETB: the token is shuffled away
/// and ceases to exist; the Drowner goes into A's library.
/// CR 111.7.
#[test]
fn m26e_drowner_on_a_stunned_token() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drowner = add(&mut scenario, P0, DROWNER, Zone::Hand);
    add_n(&mut scenario, P0, "Island", Zone::Battlefield, 4);
    let jace = add(
        &mut scenario,
        P1,
        "The Theorist, Jace Beleren",
        Zone::Battlefield,
    );
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    set_turn(&mut r, P1, Phase::PreCombatMain);
    let plus = loyalty_index(&r, jace, 1).expect("Jace +1");
    r.activate(jace, plus).resolve();
    let illusions = named_on_battlefield(&r, P1, "Illusion");
    assert_eq!(illusions.len(), 1, "Jace made an Illusion token");
    let token = illusions[0];
    give_priority_to(&mut r, P0);
    r.cast(drowner).target_object(token).resolve();
    assert_eq!(counters(&r, token, CounterType::Stun), 1);

    advance_to(&mut r, P0, Phase::PreCombatMain);
    r.activate(drowner, 0).target_object(token).resolve();
    assert_eq!(zone(&r, drowner), Zone::Library);
    assert!(
        !r.state().battlefield.contains(&token) && !r.state().players[1].library.contains(&token),
        "the token left the battlefield and ceased to exist"
    );
}

// ===========================================================================
// M30 "Players can't gain life" (Sunspine Lynx) vs our lifegain
// ===========================================================================

struct M30Board {
    runner: GameRunner,
    claw: ObjectId,
    vampire: ObjectId,
    kaito: ObjectId,
    hex: ObjectId,
}

/// A's turn. B: Sunspine Lynx, Hired Claw. A: Swamp x2, Island x2, Salt
/// Vampire, Kaito; hand Dream Beavers, Requiting Hex; library Island, Swamp,
/// Spell Snare. A casts Dream Beavers (scry: keep), then attacks with Salt
/// Vampire, no blocks, and reaches the postcombat main phase.
fn m30_after_combat() -> M30Board {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    add(&mut scenario, P1, "Sunspine Lynx", Zone::Battlefield);
    let claw = add(&mut scenario, P1, "Hired Claw", Zone::Battlefield);
    add_n(&mut scenario, P0, "Swamp", Zone::Battlefield, 2);
    add_n(&mut scenario, P0, "Island", Zone::Battlefield, 2);
    let vampire = add(&mut scenario, P0, SALT_VAMPIRE, Zone::Battlefield);
    let kaito = add(&mut scenario, P0, KAITO, Zone::Battlefield);
    let beavers = add(&mut scenario, P0, "Dream Beavers", Zone::Hand);
    let hex = add(&mut scenario, P0, "Requiting Hex", Zone::Hand);
    for name in ["Island", "Swamp", "Spell Snare", "Island", "Island"] {
        add(&mut scenario, P0, name, Zone::Library);
    }
    add_n(&mut scenario, P1, "Mountain", Zone::Library, 4);
    let mut r = scenario.build();
    evaluate_layers(r.state_mut());

    r.cast(beavers).resolve();
    r.advance_until_stack_empty();
    assert_eq!(zone(&r, beavers), Zone::Battlefield);
    assert_eq!(life(&r, P1), 19, "Beavers: each opponent loses 1");
    assert_eq!(life(&r, P0), 20, "Beavers: A can't gain the 1 life");

    attack(&mut r, &[(vampire, AttackTarget::Player(P1))]);
    block(&mut r, &[]);
    r.combat_damage();
    assert_eq!(life(&r, P1), 17, "Vampire dealt 2");
    assert_eq!(life(&r, P0), 20, "lifelink gains nothing");
    pass_until_phase(&mut r, Phase::PostCombatMain);
    M30Board {
        runner: r,
        claw,
        vampire,
        kaito,
        hex,
    }
}

/// M30 main line: under B's Sunspine Lynx, A's Dream Beavers drains 1 without
/// gaining, Salt Vampire's lifelink gains nothing, and Requiting Hex with
/// blight (a -1/-1 counter on Salt Vampire) destroys Hired Claw but its "you
/// gain 2 life" does nothing. A is at 20 throughout.
/// CR 119.7, CR 702.15b, CR 120.3f. Lynx rulings 2024-07-26 (spells that gain
/// life still resolve; their other effects happen).
#[test]
fn m30_sunspine_lynx_stops_all_of_our_lifegain() {
    let mut b = m30_after_combat();
    let r = &mut b.runner;
    // Requiting Hex with blight: target Hired Claw, pay the optional blight 1
    // with a -1/-1 counter on Salt Vampire (the SpellCast driver doesn't know
    // the BlightChoice prompt, so the cast is driven action by action).
    let card_id = o(r, b.hex).card_id;
    r.act(GameAction::CastSpell {
        object_id: b.hex,
        card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    })
    .expect("cast Requiting Hex");
    let mut blighted = false;
    for _ in 0..10 {
        match r.state().waiting_for.clone() {
            WaitingFor::TargetSelection { .. } => {
                r.act(GameAction::ChooseTarget {
                    target: Some(TargetRef::Object(b.claw)),
                })
                .expect("Hired Claw (mana value 1) is a legal target");
            }
            WaitingFor::OptionalCostChoice { .. } => {
                r.act(GameAction::DecideOptionalCost { index: 0 })
                    .expect("pay the blight cost");
            }
            WaitingFor::BlightChoice { creatures, .. } => {
                assert!(creatures.contains(&b.vampire));
                r.act(GameAction::SelectCards {
                    cards: vec![b.vampire],
                })
                .expect("blight Salt Vampire");
                blighted = true;
            }
            WaitingFor::Priority { .. } => break,
            other => panic!("unexpected prompt {other:?}"),
        }
    }
    assert!(blighted, "the blight cost was offered and paid");
    r.advance_until_stack_empty();
    assert_eq!(zone(r, b.claw), Zone::Graveyard, "Hex resolved");
    assert_eq!(counters(r, b.vampire, CounterType::Minus1Minus1), 1);
    assert_eq!(pt(r, b.vampire), (Some(1), Some(1)));
    assert_eq!(life(r, P0), 20, "the blight bonus life is not gained");
    assert_eq!(life(r, P1), 17);
}

/// M30, Kaito step: after the Lynx-blanked lifelink combat, Kaito's [0]
/// surveils 2 and draws one card (B lost life this turn); A stays at 20.
/// Kaito ruling 2024-09-20 (cares whether opponents lost life).
#[test]
fn m30_kaito_zero_draws_after_lynx_blanked_lifelink() {
    let mut b = m30_after_combat();
    let r = &mut b.runner;
    let zero = loyalty_index(r, b.kaito, 0).expect("[0]");
    let outcome = r.activate(b.kaito, zero).resolve();
    assert_eq!(outcome.hand_drawn(P0), 1, "B lost life this turn");
    assert_eq!(life(r, P0), 20);
}

/// M30(b): Sage of the Skies (lifelink) given double strike by Practiced
/// Offense attacks under Sunspine Lynx: it deals 3 + 3, A gains nothing.
/// CR 119.7, CR 702.15b, CR 510.4.
#[test]
fn m30b_sage_lifelink_double_strike_under_lynx_gains_nothing() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    add(&mut scenario, P1, "Sunspine Lynx", Zone::Battlefield);
    let sage = add(&mut scenario, P0, "Sage of the Skies", Zone::Battlefield);
    let offense = add(&mut scenario, P0, "Practiced Offense", Zone::Hand);
    add_n(&mut scenario, P0, "Plains", Zone::Battlefield, 3);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    let commit = r
        .cast(offense)
        .target_player(P0)
        .target_object(sage)
        .commit();
    drop(commit);
    let mut branches_seen = None;
    for _ in 0..10 {
        match r.state().waiting_for.clone() {
            WaitingFor::ChooseOneOfBranch {
                player,
                branch_descriptions,
                ..
            } => {
                assert_eq!(player, P0, "the caster chooses");
                let pick = branch_descriptions
                    .iter()
                    .position(|d| d.to_lowercase().contains("double strike"))
                    .expect("a double strike branch");
                branches_seen = Some(branch_descriptions.clone());
                r.act(GameAction::ChooseBranch { index: pick })
                    .expect("choose double strike");
            }
            WaitingFor::Priority { .. } if r.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } => pass(&mut r),
            other => panic!("unexpected {other:?}"),
        }
    }
    let seen = branches_seen.expect("double strike or lifelink choice");
    assert_eq!(seen.len(), 2, "{seen:?}");
    evaluate_layers(r.state_mut());
    assert_eq!(pt(&r, sage), (Some(3), Some(4)), "+1/+1 counter");
    assert!(has_keyword(&r, sage, &Keyword::DoubleStrike));
    assert!(
        has_keyword(&r, sage, &Keyword::Lifelink),
        "printed lifelink"
    );
    attack(&mut r, &[(sage, AttackTarget::Player(P1))]);
    block(&mut r, &[]);
    r.combat_damage();
    pass_until_phase(&mut r, Phase::PostCombatMain);
    assert_eq!(life(&r, P1), 14, "3 + 3");
    assert_eq!(life(&r, P0), 20, "lifelink gains nothing");
}

/// M30(c): B casts Sunspine Lynx: its ETB deals damage to each player equal to
/// the nonbasic lands they control: A (Watery Grave x2 + Island) takes 2, B
/// (basic Mountains) takes 0.
#[test]
fn m30c_sunspine_lynx_etb_counts_nonbasic_lands() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let graves = [
        add(&mut scenario, P0, "Watery Grave", Zone::Hand),
        add(&mut scenario, P0, "Watery Grave", Zone::Hand),
    ];
    add(&mut scenario, P0, "Island", Zone::Battlefield);
    let lynx = add(&mut scenario, P1, "Sunspine Lynx", Zone::Hand);
    add_n(&mut scenario, P1, "Mountain", Zone::Battlefield, 4);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    for grave in graves {
        put_watery_grave(&mut r, grave);
    }
    set_turn(&mut r, P1, Phase::PreCombatMain);
    r.cast(lynx).resolve();
    r.advance_until_stack_empty();
    assert_eq!(zone(&r, lynx), Zone::Battlefield);
    assert_eq!(life(&r, P0), 18);
    assert_eq!(life(&r, P1), 20);
}

// ===========================================================================
// M31 Tishana's Tidebinder vs landfall
// ===========================================================================

/// M31(a): A counters B's Fabled Passage activation with Tidebinder: the
/// Passage is in B's graveyard (sacrificed as a cost), no land is fetched, no
/// landfall; nothing loses abilities (the source was a land).
/// CR 701.6a, CR 701.6b, CR 109.2. Tidebinder text.
#[test]
fn m31a_tidebinder_counters_fabled_passage() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let tidebinder = add(&mut scenario, P0, TIDEBINDER, Zone::Hand);
    add_n(&mut scenario, P0, "Island", Zone::Battlefield, 3);
    let passage = add(&mut scenario, P1, "Fabled Passage", Zone::Battlefield);
    let hydra = add(&mut scenario, P1, "Mossborn Hydra", Zone::Battlefield);
    add_n(&mut scenario, P0, "Island", Zone::Library, 4);
    add_n(&mut scenario, P1, "Forest", Zone::Library, 4);
    let mut r = scenario.build();
    set_counters(&mut r, hydra, CounterType::Plus1Plus1, 1);
    set_turn(&mut r, P1, Phase::PreCombatMain);
    let ability = activate_onto_stack(&mut r, passage, 0, &[]);
    assert_eq!(zone(&r, passage), Zone::Graveyard, "sacrificed as a cost");
    give_priority_to(&mut r, P0);
    r.cast(tidebinder).target_object(ability).resolve();
    r.advance_until_stack_empty();
    assert!(r.state().stack.is_empty());
    let forests = named_on_battlefield(&r, P1, "Forest");
    assert!(forests.is_empty(), "no land fetched");
    assert_eq!(
        counters(&r, hydra, CounterType::Plus1Plus1),
        1,
        "no landfall"
    );
    assert!(
        r.state()
            .transient_continuous_effects
            .iter()
            .all(|e| e.source_id != tidebinder),
        "nothing loses abilities"
    );
}

struct HydraTide {
    runner: GameRunner,
    hydra: ObjectId,
    tidebinder: ObjectId,
    passage: ObjectId,
    sheriff: ObjectId,
}

/// B (active) has Mossborn Hydra with 4 counters and plays a Forest; the
/// landfall trigger waits on the stack and A has priority holding Tidebinder.
fn hydra_landfall_on_stack() -> (HydraTide, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let tidebinder = add(&mut scenario, P0, TIDEBINDER, Zone::Hand);
    add_n(&mut scenario, P0, "Island", Zone::Battlefield, 3);
    let hydra = add(&mut scenario, P1, "Mossborn Hydra", Zone::Battlefield);
    let passage = add(&mut scenario, P1, "Fabled Passage", Zone::Battlefield);
    let forest = add(&mut scenario, P1, "Forest", Zone::Hand);
    let sheriff = add(&mut scenario, P1, "Shoot the Sheriff", Zone::Hand);
    add_n(&mut scenario, P1, "Swamp", Zone::Battlefield, 2);
    add_n(&mut scenario, P0, "Island", Zone::Library, 6);
    add_n(&mut scenario, P1, "Forest", Zone::Library, 6);
    let mut r = scenario.build();
    set_counters(&mut r, hydra, CounterType::Plus1Plus1, 4);
    set_turn(&mut r, P1, Phase::PreCombatMain);
    let card_id = o(&r, forest).card_id;
    r.act(GameAction::PlayLand {
        object_id: forest,
        card_id,
    })
    .expect("B plays a Forest");
    assert_eq!(r.state().stack.len(), 1, "landfall trigger on the stack");
    let trigger = r.state().stack.back().unwrap().id;
    give_priority_to(&mut r, P0);
    (
        HydraTide {
            runner: r,
            hydra,
            tidebinder,
            passage,
            sheriff,
        },
        trigger,
    )
}

/// M31(b): Tidebinder counters the Hydra's landfall trigger: the Hydra stays a
/// 4/4 and loses all abilities while Tidebinder remains (no trample, a later
/// land doesn't double it). When Tidebinder leaves, its abilities return.
/// Tidebinder text; CR 613.1f.
#[test]
fn m31b_tidebinder_counters_landfall_and_hydra_loses_abilities() {
    let (mut ht, trigger) = hydra_landfall_on_stack();
    let r = &mut ht.runner;
    r.cast(ht.tidebinder).target_object(trigger).resolve();
    r.advance_until_stack_empty();
    evaluate_layers(r.state_mut());
    assert_eq!(counters(r, ht.hydra, CounterType::Plus1Plus1), 4);
    assert_eq!(pt(r, ht.hydra), (Some(4), Some(4)));
    assert!(!has_keyword(r, ht.hydra, &Keyword::Trample), "no trample");

    // B fetches with Fabled Passage: another land enters, no landfall.
    give_priority_to(r, P1);
    activate_onto_stack(r, ht.passage, 0, &[]);
    r.advance_until_stack_empty();
    let s = r.state().waiting_for.clone();
    if let WaitingFor::SearchChoice { cards, .. } = s {
        r.act(GameAction::SelectCards {
            cards: vec![cards[0]],
        })
        .expect("find a Forest");
        r.advance_until_stack_empty();
    }
    assert_eq!(
        named_on_battlefield(r, P1, "Forest").len(),
        2,
        "reach-guard: the fetched Forest entered"
    );
    assert_eq!(
        counters(r, ht.hydra, CounterType::Plus1Plus1),
        4,
        "no landfall doubling"
    );

    // B kills Tidebinder: the Hydra's abilities return.
    if priority_player(r) != Some(P1) {
        give_priority_to(r, P1);
    }
    r.cast(ht.sheriff).target_object(ht.tidebinder).resolve();
    assert_eq!(zone(r, ht.tidebinder), Zone::Graveyard);
    evaluate_layers(r.state_mut());
    assert!(has_keyword(r, ht.hydra, &Keyword::Trample), "trample back");
}

/// M31(c): B kills Tidebinder in response to its ETB trigger: the landfall
/// trigger is still countered, but the Hydra keeps its abilities.
/// Tidebinder ruling 2023-11-10; CR 113.7a.
#[test]
fn m31c_tidebinder_dies_before_trigger_resolves_hydra_keeps_abilities() {
    let (mut ht, trigger) = hydra_landfall_on_stack();
    let r = &mut ht.runner;
    let commit = r.cast(ht.tidebinder).target_object(trigger).commit();
    drop(commit);
    // Resolve Tidebinder (the spell); its trigger targets the landfall trigger.
    let mut trigger_on_stack = false;
    for _ in 0..12 {
        match r.state().waiting_for.clone() {
            WaitingFor::TriggerTargetSelection { .. } => {
                r.act(GameAction::ChooseTarget {
                    target: Some(TargetRef::Object(trigger)),
                })
                .expect("target the landfall trigger");
            }
            WaitingFor::Priority { player } => {
                if zone(r, ht.tidebinder) == Zone::Battlefield && r.state().stack.len() == 2 {
                    trigger_on_stack = true;
                    if player == P1 {
                        break;
                    }
                }
                pass(r);
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(trigger_on_stack, "Tidebinder's trigger waits on the stack");
    assert_eq!(priority_player(r), Some(P1));
    cast_onto_stack(r, ht.sheriff, &[ht.tidebinder]);
    r.advance_until_stack_empty();
    evaluate_layers(r.state_mut());
    assert_eq!(zone(r, ht.tidebinder), Zone::Graveyard);
    assert!(r.state().stack.is_empty());
    assert_eq!(
        counters(r, ht.hydra, CounterType::Plus1Plus1),
        4,
        "landfall still countered"
    );
    assert!(
        has_keyword(r, ht.hydra, &Keyword::Trample),
        "keeps abilities"
    );
    assert!(!o(r, ht.hydra).trigger_definitions.is_empty());
}

struct ManaAbilityBoard {
    runner: GameRunner,
    tidebinder: ObjectId,
    /// Fabled Passage's ability on the stack.
    ability: ObjectId,
    /// What Tidebinder's trigger offers as targets.
    offered: Vec<TargetRef>,
    /// B's library size before the Passage was activated.
    library_before: usize,
}

/// B's turn. B activates Fabled Passage (a real ability on the stack), then,
/// holding priority, activates the mana abilities of Llanowar Elves,
/// Springleaf Drum (tapping Hired Claw) and a Treasure (made earlier by
/// Fountainport): each resolves at once and the stack still holds only the
/// Passage ability (checked after each). A then flashes in Tidebinder; stops
/// at its trigger's target prompt.
fn mana_abilities_then_tidebinder() -> ManaAbilityBoard {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let tidebinder = add(&mut scenario, P0, TIDEBINDER, Zone::Hand);
    add_n(&mut scenario, P0, "Island", Zone::Battlefield, 3);
    let passage = add(&mut scenario, P1, "Fabled Passage", Zone::Battlefield);
    let elves = add(&mut scenario, P1, "Llanowar Elves", Zone::Battlefield);
    let drum = add(&mut scenario, P1, "Springleaf Drum", Zone::Battlefield);
    let claw = add(&mut scenario, P1, "Hired Claw", Zone::Battlefield);
    let port = add(&mut scenario, P1, "Fountainport", Zone::Battlefield);
    add_n(&mut scenario, P1, "Forest", Zone::Battlefield, 4);
    fill_libraries(&mut scenario);
    let mut r = scenario.build();
    set_turn(&mut r, P1, Phase::PreCombatMain);

    // Setup through the real pipeline: Fountainport makes B a Treasure.
    let make_treasure = o(&r, port)
        .abilities
        .iter()
        .position(|a| format!("{a:?}").contains("Treasure"))
        .expect("Fountainport's Treasure ability");
    activate_onto_stack(&mut r, port, make_treasure, &[]);
    r.advance_until_stack_empty();
    let treasures = named_on_battlefield(&r, P1, "Treasure");
    assert_eq!(treasures.len(), 1, "reach-guard: B has a Treasure");
    let treasure = treasures[0];
    assert!(
        [elves, drum, claw].iter().all(|id| !o(&r, *id).tapped),
        "reach-guard: the Treasure was paid for with the Forests"
    );
    assert_eq!(priority_player(&r), Some(P1));

    let library_before = r.state().players[1].library.len();
    let ability = activate_onto_stack(&mut r, passage, 0, &[]);
    assert_eq!(zone(&r, passage), Zone::Graveyard, "sacrificed as a cost");
    assert_eq!(priority_player(&r), Some(P1), "B holds priority");
    for source in [elves, drum, treasure] {
        activate_mana_ability(&mut r, source);
        let stack: Vec<ObjectId> = r.state().stack.iter().map(|e| e.id).collect();
        assert_eq!(
            stack,
            vec![ability],
            "CR 605.3b: {}'s mana ability resolved without using the stack",
            o(&r, source).name
        );
    }
    assert!(
        [elves, drum, claw].iter().all(|id| o(&r, *id).tapped),
        "the Elves, the Drum and the Claw (the Drum's cost) are tapped"
    );
    assert!(
        !r.state().battlefield.contains(&treasure),
        "the Treasure was sacrificed"
    );
    assert_eq!(r.state().players[1].mana_pool.total(), 3, "three mana made");

    give_priority_to(&mut r, P0);
    drop(r.cast(tidebinder).commit());
    for _ in 0..10 {
        match r.state().waiting_for.clone() {
            WaitingFor::TriggerTargetSelection {
                target_slots,
                selection,
                ..
            } => {
                let offered = target_slots[selection.current_slot].legal_targets.clone();
                return ManaAbilityBoard {
                    runner: r,
                    tidebinder,
                    ability,
                    offered,
                    library_before,
                };
            }
            WaitingFor::Priority { .. } => pass(&mut r),
            other => panic!("unexpected {other:?}"),
        }
    }
    panic!("Tidebinder's trigger never asked for its target (up to one)");
}

/// M31(d): mana abilities can't be targeted by Tidebinder's trigger: with
/// three mana abilities activated in response to Fabled Passage, the trigger
/// is offered the Passage ability and nothing else from B: every offered
/// target is an ability on the stack, and none of the mana abilities ever
/// was. Tidebinder then counters the Passage ability.
/// CR 605.3a + CR 605.3b (a mana ability doesn't go on the stack, so it can't
/// be targeted). Tidebinder text ("activated or triggered ability"; reminder
/// "Mana abilities can't be targeted").
#[test]
fn m31d_mana_abilities_cannot_be_targeted_by_tidebinder() {
    let ManaAbilityBoard {
        runner: mut r,
        tidebinder,
        ability,
        offered,
        library_before,
    } = mana_abilities_then_tidebinder();
    assert!(
        offered.contains(&TargetRef::Object(ability)),
        "the Passage ability is offered: {offered:?}"
    );
    let on_stack: Vec<TargetRef> = r
        .state()
        .stack
        .iter()
        .map(|e| TargetRef::Object(e.id))
        .collect();
    assert!(
        offered.iter().all(|t| on_stack.contains(t)),
        "only abilities on the stack are offered: {offered:?}"
    );
    assert!(
        r.state()
            .stack
            .iter()
            .all(|e| e.id == ability || e.source_id == tidebinder),
        "the stack holds only the Passage ability and Tidebinder's trigger"
    );
    r.act(GameAction::ChooseTarget {
        target: Some(TargetRef::Object(ability)),
    })
    .expect("target the Passage ability");
    r.advance_until_stack_empty();
    final_priority(&r);
    assert_eq!(zone(&r, tidebinder), Zone::Battlefield);
    assert_eq!(
        r.state().players[1].library.len(),
        library_before,
        "the Passage ability was countered: no land fetched"
    );
    assert!(
        r.state()
            .transient_continuous_effects
            .iter()
            .all(|e| e.source_id != tidebinder),
        "nothing loses abilities (the countered ability's source is a land)"
    );
}

/// M31(d), exact target list: in the same position Tidebinder's trigger must
/// be offered exactly the Passage ability, not the trigger itself (which is
/// already on the stack while its target is chosen).
/// CR 115.5 ("A spell or ability on the stack is an illegal target for
/// itself") + CR 603.3d + CR 605.3b.
#[test]
fn m31d_tidebinder_trigger_is_offered_only_the_passage_ability() {
    let board = mana_abilities_then_tidebinder();
    assert_eq!(
        board.offered,
        vec![TargetRef::Object(board.ability)],
        "only the Passage ability can be targeted"
    );
}

/// Activate `source`'s mana ability for its controller, who holds priority.
/// A color choice is answered with green; a "tap an untapped creature" cost
/// with the first creature offered.
fn activate_mana_ability(r: &mut GameRunner, source: ObjectId) {
    let name = o(r, source).name.clone();
    let (_, _, grouped) = legal_actions_full(r.state());
    let action = grouped
        .get(&source)
        .into_iter()
        .flatten()
        .find(|a| {
            matches!(
                a,
                GameAction::TapLandForMana { .. }
                    | GameAction::ActivateManaSource { .. }
                    | GameAction::ActivateAbility { .. }
            )
        })
        .cloned()
        .unwrap_or_else(|| panic!("{name}'s mana ability is offered"));
    r.act(action)
        .unwrap_or_else(|e| panic!("{name}'s mana ability: {e:?}"));
    for _ in 0..4 {
        match r.state().waiting_for.clone() {
            WaitingFor::ChooseManaColor { .. } => {
                r.act(GameAction::ChooseManaColor {
                    choice: ManaChoice::SingleColor(ManaType::Green),
                    count: 1,
                })
                .expect("choose green");
            }
            WaitingFor::PayCost { choices, count, .. } => {
                r.act(GameAction::SelectCards {
                    cards: choices.into_iter().take(count).collect(),
                })
                .expect("pay the cost");
            }
            WaitingFor::Priority { .. } => return,
            other => panic!("{name}'s mana ability stopped at {other:?}"),
        }
    }
    panic!("{name}'s mana ability did not finish");
}
