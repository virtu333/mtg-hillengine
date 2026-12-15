//! Team matchup interaction tests, batch 4: landfall and earthbend
//! (Mono-Green Landfall and Selesnya Landfall).
//!
//! Plan IDs (M11 ...) refer to /tmp/mt/interactions-plan.md. A is P0 (the
//! landfall player unless a test says otherwise), B is P1. Every card is the
//! real parsed card from the card export (`add_real_card`); each test drives
//! the production pipeline (play land, cast, activate, pass priority, order
//! triggers, choose targets, search) and asserts the rules outcome. State is
//! mutated only for setup (counters already on a permanent, whose turn it is).

use engine::ai_support::legal_actions_full;
use engine::game::casting::can_cast_object_now;
use engine::game::combat::AttackTarget;
use engine::game::game_object::GameObject;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::{AbilityCost, TargetRef};
use engine::types::actions::{AlternativeCastDecision, GameAction};
use engine::types::card_type::CoreType;
use engine::types::counter::CounterType;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::mana::{ManaSourceSelection, ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const FOREST: &str = "Forest";
const PLAINS: &str = "Plains";
const ISLAND: &str = "Island";
const SWAMP: &str = "Swamp";
const FABLED: &str = "Fabled Passage";
const ELVEN: &str = "Elven Passage";
const BA_SING_SE: &str = "Ba Sing Se";
const ASCENSION: &str = "Earthbender Ascension";
const ICETILL: &str = "Icetill Explorer";
const CHOCOBO: &str = "Sazh's Chocobo";
const HYDRA: &str = "Mossborn Hydra";
const NURSERY: &str = "Sapling Nursery";
const HARMONIZER: &str = "Mightform Harmonizer";
const CULTIVATOR: &str = "Carnivorous Cultivator";
const ELVES: &str = "Llanowar Elves";
const WORLDWAGON: &str = "Lumbering Worldwagon";
const BUSHWHACK: &str = "Bushwhack";
const TEMPLE_GARDEN: &str = "Temple Garden";
const WAN_SHI_TONG: &str = "Wan Shi Tong, Librarian";
const HAMLET: &str = "Petrified Hamlet";
const DAY_OF_JUDGMENT: &str = "Day of Judgment";
const DAY_OF_BLACK_SUN: &str = "Day of Black Sun";
const REQUITING_HEX: &str = "Requiting Hex";
const STRATEGIC_BETRAYAL: &str = "Strategic Betrayal";
const THEORIST: &str = "The Theorist, Jace Beleren";
const SEAM_RIP: &str = "Seam Rip";
const SHELTERED: &str = "Sheltered by Ghosts";
const INEVITABLE_DEFEAT: &str = "Inevitable Defeat";
const DEADLY_COVER_UP: &str = "Deadly Cover-Up";
const ERODE: &str = "Erode";
const SHEPHERD: &str = "Starfield Shepherd";
const GEARHULK: &str = "Brightglass Gearhulk";
const SPELL_SNARE: &str = "Spell Snare";
const NEGATE: &str = "Negate";
const FLASHFREEZE: &str = "Flashfreeze";
const DOORKEEPER: &str = "Doorkeeper Thrull";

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
    // Setup: a Ba Sing Se placed by `add_real_card` before the basics are in
    // entered tapped ("unless you control a basic land"); on this board it
    // entered on an earlier turn, so it starts untapped.
    let ba: Vec<ObjectId> = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == BA_SING_SE)
        .collect();
    for id in ba {
        untap(&mut runner, id);
    }
    engine::game::layers::evaluate_layers(runner.state_mut());
    runner
}

/// Setup: a real game loads every card name at start (`printed_cards`), and
/// an open "choose a card name" prompt checks the answer against that list
/// (CR 201.4). A scenario starts with none, so tests that name a card load
/// the fixture's names.
fn load_card_names(runner: &mut GameRunner) {
    runner.state_mut().all_card_names = db().card_names();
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

/// Library cards in top-first order (`add_real_card` appends to the bottom).
fn library_top_first(scenario: &mut GameScenario, player: PlayerId, names: &[&str]) {
    for name in names {
        add(scenario, player, name, Zone::Library);
    }
}

fn mana(kind: ManaType, n: usize) -> Vec<ManaUnit> {
    vec![ManaUnit::new(kind, ObjectId(9_999), false, vec![]); n]
}

fn obj(runner: &GameRunner, id: ObjectId) -> &GameObject {
    &runner.state().objects[&id]
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    obj(runner, id).zone
}

fn refresh(runner: &mut GameRunner) {
    runner.state_mut().layers_dirty.mark_full();
    engine::game::layers::evaluate_layers(runner.state_mut());
}

fn pt(runner: &mut GameRunner, id: ObjectId) -> (i32, i32) {
    refresh(runner);
    let o = obj(runner, id);
    (
        o.power.expect("has power"),
        o.toughness.expect("has toughness"),
    )
}

fn counters(runner: &GameRunner, id: ObjectId, kind: CounterType) -> u32 {
    obj(runner, id).counters.get(&kind).copied().unwrap_or(0)
}

fn plus(runner: &GameRunner, id: ObjectId) -> u32 {
    counters(runner, id, CounterType::Plus1Plus1)
}

fn quest_kind() -> CounterType {
    CounterType::Generic("quest".to_string())
}

fn quest(runner: &GameRunner, id: ObjectId) -> u32 {
    counters(runner, id, quest_kind())
}

/// Setup: set the exact number of counters of `kind` on a permanent.
fn set_counters(runner: &mut GameRunner, id: ObjectId, kind: CounterType, n: u32) {
    let o = runner.state_mut().objects.get_mut(&id).unwrap();
    if n == 0 {
        o.counters.remove(&kind);
    } else {
        o.counters.insert(kind, n);
    }
    runner.state_mut().layers_dirty.mark_full();
}

fn is_creature(runner: &GameRunner, id: ObjectId) -> bool {
    obj(runner, id)
        .card_types
        .core_types
        .contains(&CoreType::Creature)
}

fn is_land(runner: &GameRunner, id: ObjectId) -> bool {
    obj(runner, id)
        .card_types
        .core_types
        .contains(&CoreType::Land)
}

fn has_keyword(runner: &GameRunner, id: ObjectId, kw: Keyword) -> bool {
    obj(runner, id).keywords.contains(&kw)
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

fn lands_of(runner: &GameRunner, player: PlayerId) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].controller == player && is_land(runner, *id))
        .collect()
}

fn treefolk_tokens(runner: &GameRunner, player: PlayerId) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let o = &runner.state().objects[id];
            o.is_token
                && o.controller == player
                && o.card_types.subtypes.iter().any(|s| s == "Treefolk")
        })
        .collect()
}

fn graveyard_names(runner: &GameRunner, player: PlayerId) -> Vec<String> {
    let mut names: Vec<String> = runner
        .state()
        .graveyard_of(player)
        .iter()
        .map(|id| runner.state().objects[id].name.clone())
        .collect();
    names.sort();
    names
}

fn graveyard_named(runner: &GameRunner, player: PlayerId, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .graveyard_of(player)
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == name)
        .collect()
}

fn exile_named(runner: &GameRunner, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .exile
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == name)
        .collect()
}

fn hand(runner: &GameRunner, player: PlayerId) -> Vec<ObjectId> {
    runner
        .state()
        .players
        .iter()
        .find(|p| p.id == player)
        .unwrap()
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

fn library_len(runner: &GameRunner, player: PlayerId) -> usize {
    runner.state().library_of(player).len()
}

fn life(runner: &GameRunner, player: PlayerId) -> i32 {
    runner.life(player)
}

fn pool_count(runner: &GameRunner, player: PlayerId, kind: ManaType) -> usize {
    runner
        .state()
        .players
        .iter()
        .find(|p| p.id == player)
        .unwrap()
        .mana_pool
        .count_color(kind)
}

/// The mana rows (one per color/ability) the engine offers for tapping `land`
/// right now: the TapLandForMana actions grouped under it.
fn land_mana_rows(runner: &GameRunner, land: ObjectId) -> Vec<ManaSourceSelection> {
    legal_actions_full(runner.state())
        .2
        .get(&land)
        .into_iter()
        .flatten()
        .filter_map(|action| match action {
            GameAction::TapLandForMana { selection } => Some(selection.clone()),
            _ => None,
        })
        .collect()
}

fn is_settled(runner: &GameRunner) -> bool {
    runner.state().stack.is_empty()
        && matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
}

fn assert_settled(runner: &GameRunner) {
    assert!(
        is_settled(runner),
        "expected an empty stack and a priority window, got {:?} with stack {:?}",
        runner.state().waiting_for,
        runner.stack_names()
    );
}

/// Make it `active`'s turn in its precombat main phase with `active` holding
/// priority (setup only: the brief allows choosing whose turn it is). It bumps
/// the turn number and resets land plays, but runs no untap step and no
/// cleanup step: permanents stay tapped and "until end of turn" effects do not
/// end. No test that uses it has such an effect crossing the change; tests
/// that need untapped permanents untap them as setup.
fn give_turn_to(runner: &mut GameRunner, active: PlayerId) {
    let state = runner.state_mut();
    state.active_player = active;
    state.phase = Phase::PreCombatMain;
    state.turn_number += 1;
    state.priority_player = active;
    state.priority_passes.clear();
    state.lands_played_this_turn = 0;
    for p in state.players.iter_mut() {
        p.lands_played_this_turn = 0;
    }
    state.waiting_for = WaitingFor::Priority { player: active };
    state.layers_dirty.mark_full();
    engine::game::layers::evaluate_layers(state);
}

/// Setup: a land that entered on an earlier turn is untapped (Ba Sing Se
/// enters tapped when `add_real_card` puts it in before any basic land).
fn untap(runner: &mut GameRunner, id: ObjectId) {
    runner.state_mut().objects.get_mut(&id).unwrap().tapped = false;
}

/// Setup: untap every permanent `player` controls.
fn untap_all(runner: &mut GameRunner, player: PlayerId) {
    let ids: Vec<ObjectId> = runner.state().battlefield.iter().copied().collect();
    for id in ids {
        let o = runner.state_mut().objects.get_mut(&id).unwrap();
        if o.controller == player {
            o.tapped = false;
        }
    }
}

/// Find an activated ability index on `id` by a predicate over its Debug text.
fn ability_index(runner: &GameRunner, id: ObjectId, needle: &str) -> usize {
    let o = obj(runner, id);
    o.abilities
        .iter()
        .position(|a| format!("{a:?}").contains(needle))
        .unwrap_or_else(|| {
            panic!(
                "{}: no ability mentioning {needle:?}; abilities: {:#?}",
                o.name, o.abilities
            )
        })
}

/// The non-mana ability index of a fetch land / Ba Sing Se style land.
fn fetch_ability(runner: &GameRunner, land: ObjectId) -> usize {
    ability_index(runner, land, "SearchLibrary")
}

fn earthbend_ability(runner: &GameRunner, land: ObjectId) -> usize {
    ability_index(runner, land, "Earthbend")
}

fn play_land(runner: &mut GameRunner, land: ObjectId) -> Result<(), String> {
    let card_id = obj(runner, land).card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: land,
            card_id,
        })
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

fn activate(runner: &mut GameRunner, source: ObjectId, ability_index: usize) {
    runner
        .act(GameAction::ActivateAbility {
            source_id: source,
            ability_index,
            payment_mode: CastPaymentMode::Auto,
        })
        .unwrap_or_else(|e| {
            panic!(
                "activating {} ability {ability_index} must be accepted: {e:?}",
                obj(runner, source).name
            )
        });
}

fn cast_action(runner: &GameRunner, spell: ObjectId) -> GameAction {
    GameAction::CastSpell {
        object_id: spell,
        card_id: obj(runner, spell).card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    }
}

fn cast(runner: &mut GameRunner, spell: ObjectId) {
    let action = cast_action(runner, spell);
    runner.act(action).unwrap_or_else(|e| {
        panic!(
            "casting {} must be accepted: {e:?}",
            obj(runner, spell).name
        )
    });
}

/// How the settle loop answers the prompts it meets.
#[derive(Default)]
struct Answers {
    /// Objects to pick for target prompts, consumed in order.
    targets: Vec<ObjectId>,
    /// Card name to pick in a library search (`None`: panic on a search).
    search: Option<&'static str>,
    /// Answer to "you may" prompts (`None`: panic on one).
    optional: Option<bool>,
    /// Object to behold (else the first offered).
    behold: Option<ObjectId>,
    /// Order trigger groups by identity instead of stopping at the prompt.
    identity_order: bool,
    /// Value for a named choice.
    name: Option<&'static str>,
}

impl Answers {
    fn search(name: &'static str) -> Self {
        Answers {
            search: Some(name),
            ..Default::default()
        }
    }
    fn any_order(mut self) -> Self {
        self.identity_order = true;
        self
    }
    fn target(mut self, id: ObjectId) -> Self {
        self.targets.push(id);
        self
    }
    fn optional(mut self, accept: bool) -> Self {
        self.optional = Some(accept);
        self
    }
}

/// Pass priority and answer prompts until the stack is empty at a priority
/// window, or until a trigger-ordering prompt appears (unless
/// `identity_order`), which the caller then asserts and answers.
fn settle(runner: &mut GameRunner, answers: &mut Answers) {
    for _ in 0..300 {
        let waiting = runner.state().waiting_for.clone();
        match waiting {
            WaitingFor::Priority { .. } => {
                if runner.state().stack.is_empty() {
                    return;
                }
                runner.act(GameAction::PassPriority).expect("pass priority");
            }
            WaitingFor::OrderTriggers { .. } => {
                if !answers.identity_order {
                    return;
                }
                engine::game::triggers::drain_order_triggers_with_identity(runner.state_mut());
            }
            WaitingFor::TriggerTargetSelection {
                target_slots,
                selection,
                ..
            }
            | WaitingFor::TargetSelection {
                target_slots,
                selection,
                ..
            } => {
                let legal = target_slots[selection.current_slot].legal_targets.clone();
                let pos = answers
                    .targets
                    .iter()
                    .position(|t| legal.contains(&TargetRef::Object(*t)));
                let choice = match pos {
                    Some(i) => TargetRef::Object(answers.targets.remove(i)),
                    None if legal.len() == 1 => legal[0].clone(),
                    None => panic!("no declared target among legal targets {legal:?}"),
                };
                runner
                    .act(GameAction::ChooseTarget {
                        target: Some(choice),
                    })
                    .expect("choose target");
            }
            WaitingFor::SearchChoice { cards, .. } => {
                let name = answers
                    .search
                    .unwrap_or_else(|| panic!("unexpected library search among {cards:?}"));
                let pick: Vec<ObjectId> = cards
                    .iter()
                    .copied()
                    .filter(|c| runner.state().objects[c].name == name)
                    .take(1)
                    .collect();
                assert!(!pick.is_empty(), "search offered no {name}");
                runner
                    .act(GameAction::SelectCards { cards: pick })
                    .expect("select searched card");
            }
            WaitingFor::OptionalEffectChoice { .. } => {
                let accept = answers.optional.unwrap_or_else(|| {
                    panic!(
                        "unexpected optional prompt {:?}",
                        runner.state().waiting_for
                    )
                });
                runner
                    .act(GameAction::DecideOptionalEffect { accept })
                    .expect("decide optional");
            }
            WaitingFor::OptionalCostChoice { .. } => {
                let accept = answers.optional.unwrap_or_else(|| {
                    panic!("unexpected optional cost {:?}", runner.state().waiting_for)
                });
                runner
                    .act(GameAction::DecideOptionalCost {
                        index: if accept { 0 } else { 1 },
                    })
                    .expect("decide optional cost");
            }
            WaitingFor::CollectEvidenceChoice { cards, .. } => {
                runner
                    .act(GameAction::SelectCards { cards })
                    .expect("collect evidence");
            }
            WaitingFor::BeholdChoice { choices, .. } => {
                let pick = answers.behold.unwrap_or(choices[0]);
                runner
                    .act(GameAction::SelectCards { cards: vec![pick] })
                    .expect("behold");
            }
            WaitingFor::NamedChoice {
                options,
                choice_type,
                ..
            } => {
                let choice = answers.name.expect("unexpected named choice").to_string();
                runner
                    .act(GameAction::ChooseOption { choice })
                    .unwrap_or_else(|e| {
                        panic!(
                            "choose name: {e:?}; choice type {choice_type:?}, {} options, first {:?}",
                            options.len(),
                            options.iter().take(5).collect::<Vec<_>>()
                        )
                    });
            }
            other => panic!("settle: unhandled prompt {other:?}"),
        }
    }
    panic!("settle did not finish: {:?}", runner.state().waiting_for);
}

/// Settle completely, ordering every trigger group by identity.
fn settle_all(runner: &mut GameRunner, answers: Answers) {
    let mut answers = answers.any_order();
    settle(runner, &mut answers);
    assert_settled(runner);
}

/// The pending ordering prompt: asserts it is `player`'s and returns the
/// trigger sources in prompt order.
fn order_prompt(runner: &GameRunner, player: PlayerId) -> Vec<ObjectId> {
    match &runner.state().waiting_for {
        WaitingFor::OrderTriggers {
            player: p,
            triggers,
        } => {
            assert_eq!(
                *p, player,
                "CR 603.3b: the triggers' controller orders them"
            );
            triggers.iter().map(|t| t.source_id).collect()
        }
        other => panic!("expected a CR 603.3b trigger-ordering prompt, got {other:?}"),
    }
}

/// Answer the ordering prompt so the triggers resolve in `resolution_order`
/// (sources, first to resolve first). Returns the submitted order.
fn order_to_resolve(runner: &mut GameRunner, resolution_order: &[ObjectId]) -> Vec<usize> {
    let sources = order_prompt(runner, runner.state().active_player);
    assert_eq!(sources.len(), resolution_order.len(), "prompt: {sources:?}");
    let mut used = vec![false; sources.len()];
    let mut order = Vec::new();
    // Index 0 is put on the stack first and resolves last (CR 405.5).
    for src in resolution_order.iter().rev() {
        let i = (0..sources.len())
            .find(|&i| !used[i] && sources[i] == *src)
            .unwrap_or_else(|| panic!("{src:?} not in ordering prompt {sources:?}"));
        used[i] = true;
        order.push(i);
    }
    runner
        .act(GameAction::OrderTriggers {
            order: order.clone(),
        })
        .expect("order triggers");
    order
}

fn is_identity(order: &[usize]) -> bool {
    order.iter().enumerate().all(|(i, x)| i == *x)
}

fn chocobo_hydra_nursery_icetill_sources(
    chocobo: ObjectId,
    hydra: ObjectId,
    nursery: ObjectId,
    icetill: ObjectId,
) -> Vec<ObjectId> {
    let mut v = vec![chocobo, hydra, nursery, icetill];
    v.sort();
    v
}

// ---------------------------------------------------------------------------
// M11 Fabled Passage: two landfall batches with four landfall permanents
// ---------------------------------------------------------------------------

struct M11Board {
    runner: GameRunner,
    chocobo: ObjectId,
    hydra: ObjectId,
    nursery: ObjectId,
    icetill: ObjectId,
    passage: ObjectId,
    elves: ObjectId,
}

fn m11_board(forests: usize) -> M11Board {
    let mut s = new_scenario();
    add_n(&mut s, P0, FOREST, Zone::Battlefield, forests);
    let chocobo = add(&mut s, P0, CHOCOBO, Zone::Battlefield);
    let hydra = add(&mut s, P0, HYDRA, Zone::Battlefield);
    let nursery = add(&mut s, P0, NURSERY, Zone::Battlefield);
    let icetill = add(&mut s, P0, ICETILL, Zone::Battlefield);
    let passage = add(&mut s, P0, FABLED, Zone::Hand);
    let elves = add(&mut s, P0, ELVES, Zone::Library);
    library_top_first(&mut s, P0, &[FOREST; 10]);
    let mut runner = build(s);
    set_counters(&mut runner, chocobo, CounterType::Plus1Plus1, 0);
    set_counters(&mut runner, hydra, CounterType::Plus1Plus1, 1);
    assert_eq!(runner.state().library_of(P0)[0], elves, "Elves on top");
    M11Board {
        runner,
        chocobo,
        hydra,
        nursery,
        icetill,
        passage,
        elves,
    }
}

/// Answer one landfall batch of the four permanents: assert the ordering
/// prompt lists exactly the four landfall sources, submit a non-identity order
/// and settle.
fn m11_resolve_batch(b: &mut M11Board, answers: &mut Answers) {
    let expected = chocobo_hydra_nursery_icetill_sources(b.chocobo, b.hydra, b.nursery, b.icetill);
    let mut sources = order_prompt(&b.runner, P0);
    sources.sort();
    assert_eq!(sources, expected, "CR 603.3b: all four landfall triggers");
    // Resolve Icetill, Nursery, Hydra, Chocobo in that order.
    let order = order_to_resolve(&mut b.runner, &[b.icetill, b.nursery, b.hydra, b.chocobo]);
    let _ = order;
    settle(&mut b.runner, answers);
    assert_settled(&b.runner);
}

/// M11 main (Mono-Green/Selesnya Landfall): Fabled Passage played, then
/// cracked, with Chocobo, Hydra, Nursery and Icetill on the battlefield: two
/// landfall batches of four triggers each, ordered by A.
/// CR 603.2 + CR 603.3b (controller orders simultaneous triggers), CR 305.4
/// (the fetched land is put onto the battlefield, not played); landfall rulings
/// 2024-11-08 / 2025-07-25; Fabled Passage rulings 2020-06-23 (the fetched land
/// counts toward four, Passage doesn't; it enters tapped and is then untapped).
#[test]
fn m11_fabled_passage_two_landfall_batches_with_four_landfall_permanents() {
    let mut b = m11_board(3);
    play_land(&mut b.runner, b.passage).expect("play Fabled Passage");
    let mut answers = Answers::search(FOREST);
    m11_resolve_batch(&mut b, &mut answers);

    assert_eq!(plus(&b.runner, b.chocobo), 1);
    assert_eq!(plus(&b.runner, b.hydra), 2);
    assert_eq!(treefolk_tokens(&b.runner, P0).len(), 1);
    let tf = treefolk_tokens(&b.runner, P0)[0];
    assert_eq!(pt(&mut b.runner, tf), (3, 4));
    assert!(has_keyword(&b.runner, tf, Keyword::Reach));
    assert_eq!(
        zone(&b.runner, b.elves),
        Zone::Graveyard,
        "Icetill milled the Elves"
    );

    let passage = battlefield_named(&b.runner, P0, FABLED)[0];
    let idx = fetch_ability(&b.runner, passage);
    activate(&mut b.runner, passage, idx);
    settle(&mut b.runner, &mut answers);
    m11_resolve_batch(&mut b, &mut answers);

    assert_eq!(plus(&b.runner, b.chocobo), 2);
    assert_eq!(pt(&mut b.runner, b.chocobo), (2, 3));
    assert_eq!(plus(&b.runner, b.hydra), 4);
    assert_eq!(pt(&mut b.runner, b.hydra), (4, 4));
    assert_eq!(treefolk_tokens(&b.runner, P0).len(), 2);
    assert_eq!(
        graveyard_names(&b.runner, P0),
        vec![FABLED.to_string(), FOREST.to_string(), ELVES.to_string()]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    );
    let lands = lands_of(&b.runner, P0);
    assert_eq!(lands.len(), 4, "Forest x4");
    assert!(lands.iter().all(|l| obj(&b.runner, *l).name == FOREST));
    assert!(
        lands.iter().all(|l| !obj(&b.runner, *l).tapped),
        "four lands: the fetched Forest is untapped"
    );
}

/// M11(b): with only Forest x2 A controls three lands after the fetch, so the
/// fetched Forest stays tapped. Fabled Passage ruling 2020-06-23.
#[test]
fn m11b_with_two_forests_the_fetched_forest_stays_tapped() {
    let mut b = m11_board(2);
    play_land(&mut b.runner, b.passage).expect("play Fabled Passage");
    let mut answers = Answers::search(FOREST);
    m11_resolve_batch(&mut b, &mut answers);
    let before: Vec<ObjectId> = battlefield_named(&b.runner, P0, FOREST);
    let passage = battlefield_named(&b.runner, P0, FABLED)[0];
    let idx = fetch_ability(&b.runner, passage);
    activate(&mut b.runner, passage, idx);
    settle(&mut b.runner, &mut answers);
    m11_resolve_batch(&mut b, &mut answers);

    let lands = lands_of(&b.runner, P0);
    assert_eq!(lands.len(), 3);
    let fetched: Vec<ObjectId> = lands.into_iter().filter(|l| !before.contains(l)).collect();
    assert_eq!(fetched.len(), 1);
    assert!(
        obj(&b.runner, fetched[0]).tapped,
        "three lands: stays tapped"
    );
    assert_eq!(plus(&b.runner, b.chocobo), 2);
    assert_eq!(plus(&b.runner, b.hydra), 4);
    assert_eq!(treefolk_tokens(&b.runner, P0).len(), 2);
}

// ---------------------------------------------------------------------------
// M12 Icetill Explorer: replaying Fabled Passage from the graveyard
// ---------------------------------------------------------------------------

/// M12 main: play Passage from hand, crack it, replay it from the graveyard
/// with Icetill, crack it again; a third land play (Forest from the graveyard)
/// is rejected. Fetched lands are not land plays.
/// Icetill Explorer text; CR 305.2 / 305.2a / 305.2b (number of land plays),
/// CR 305.3, CR 305.4 (a land put onto the battlefield isn't played); rulings
/// 2025-07-25.
#[test]
fn m12_icetill_replays_fabled_passage_from_the_graveyard() {
    let mut s = new_scenario();
    let icetill = add(&mut s, P0, ICETILL, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let chocobo = add(&mut s, P0, CHOCOBO, Zone::Battlefield);
    let passage = add(&mut s, P0, FABLED, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 10]);
    let mut runner = build(s);
    set_counters(&mut runner, chocobo, CounterType::Plus1Plus1, 0);
    let _ = icetill;

    play_land(&mut runner, passage).expect("first land play: Passage from hand");
    settle_all(&mut runner, Answers::search(FOREST));
    assert_eq!(plus(&runner, chocobo), 1);

    let p = battlefield_named(&runner, P0, FABLED)[0];
    let idx = fetch_ability(&runner, p);
    activate(&mut runner, p, idx);
    settle_all(&mut runner, Answers::search(FOREST));
    assert_eq!(plus(&runner, chocobo), 2);

    let in_gy = graveyard_named(&runner, P0, FABLED);
    assert_eq!(in_gy.len(), 1, "Passage is in the graveyard");
    play_land(&mut runner, in_gy[0]).expect("second land play: Passage from the graveyard");
    settle_all(&mut runner, Answers::search(FOREST));
    assert_eq!(plus(&runner, chocobo), 3);

    let p = battlefield_named(&runner, P0, FABLED)[0];
    let idx = fetch_ability(&runner, p);
    activate(&mut runner, p, idx);
    settle_all(&mut runner, Answers::search(FOREST));
    assert_eq!(plus(&runner, chocobo), 4);
    assert_eq!(pt(&mut runner, chocobo), (4, 5));

    // Third land play: rejected, nothing changes.
    let gy_forests = graveyard_named(&runner, P0, FOREST);
    assert_eq!(gy_forests.len(), 4, "four Forests milled");
    let lands_before = lands_of(&runner, P0);
    let result = play_land(&mut runner, gy_forests[0]);
    assert!(
        result.is_err(),
        "CR 305.2: two land plays used, a third is rejected"
    );
    assert_eq!(zone(&runner, gy_forests[0]), Zone::Graveyard);
    assert_eq!(lands_of(&runner, P0), lands_before);

    let lands = lands_of(&runner, P0);
    assert_eq!(lands.len(), 5, "Forest x5");
    assert!(lands.iter().all(|l| obj(&runner, *l).name == FOREST));
    assert!(lands.iter().all(|l| !obj(&runner, *l).tapped));
    let mut expected = vec![FABLED.to_string()];
    expected.extend(std::iter::repeat_n(FOREST.to_string(), 4));
    expected.sort();
    assert_eq!(graveyard_names(&runner, P0), expected);
    assert_eq!(library_len(&runner, P0), 4);
}

/// M12(b): without Icetill Explorer a land can't be played from the
/// graveyard; a land from hand still can (reach guard). CR 305.1 / 305.2.
#[test]
fn m12b_without_icetill_playing_a_land_from_the_graveyard_is_rejected() {
    let mut s = new_scenario();
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    let gy_forest = add(&mut s, P0, FOREST, Zone::Graveyard);
    let hand_forest = add(&mut s, P0, FOREST, Zone::Hand);
    let mut runner = build(s);
    assert!(play_land(&mut runner, gy_forest).is_err());
    assert_eq!(zone(&runner, gy_forest), Zone::Graveyard);
    play_land(&mut runner, hand_forest).expect("the land play itself is still available");
}

/// M12(c): Icetill leaves the battlefield after the first land play; the
/// additional land play and the graveyard permission are gone.
/// CR 305.2a (the number of plays is recomputed from current effects),
/// CR 611.3a (a static ability's effect applies only while it exists).
#[test]
fn m12c_icetill_leaving_removes_the_second_land_play() {
    let mut s = new_scenario();
    let icetill = add(&mut s, P0, ICETILL, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    add_n(&mut s, P0, PLAINS, Zone::Battlefield, 4);
    let first = add(&mut s, P0, FOREST, Zone::Hand);
    let second = add(&mut s, P0, FOREST, Zone::Hand);
    let gy_forest = add(&mut s, P0, FOREST, Zone::Graveyard);
    // A's own Day of Judgment is just the removal that makes Icetill leave.
    let doj = add(&mut s, P0, DAY_OF_JUDGMENT, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    let mut runner = build(s);

    play_land(&mut runner, first).expect("first land play");
    settle_all(&mut runner, Answers::default());
    cast(&mut runner, doj);
    settle_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, icetill), Zone::Graveyard);

    assert!(
        play_land(&mut runner, second).is_err(),
        "only one land play without Icetill, already used"
    );
    assert!(
        play_land(&mut runner, gy_forest).is_err(),
        "no graveyard permission without Icetill"
    );
    assert_eq!(zone(&runner, second), Zone::Hand);
    assert_eq!(zone(&runner, gy_forest), Zone::Graveyard);
}

/// M12(d): Icetill doesn't change when a land may be played: not while a
/// spell is on the stack. Ruling 2025-07-25; CR 305.1 / CR 116.2a.
#[test]
fn m12d_graveyard_land_play_rejected_with_a_spell_on_the_stack() {
    let mut s = new_scenario();
    add(&mut s, P0, ICETILL, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    let gy_forest = add(&mut s, P0, FOREST, Zone::Graveyard);
    let bushwhack = add(&mut s, P0, BUSHWHACK, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    let mut runner = build(s);

    let mut commit = runner.cast(bushwhack).modes(&[0]).commit();
    assert!(
        !commit.state().stack.is_empty(),
        "Bushwhack is on the stack"
    );
    let card_id = commit.state().objects[&gy_forest].card_id;
    let result = commit.act(GameAction::PlayLand {
        object_id: gy_forest,
        card_id,
    });
    assert!(result.is_err(), "no land play with a non-empty stack");
    drop(commit);
    assert_eq!(zone(&runner, gy_forest), Zone::Graveyard);
    settle_all(&mut runner, Answers::search(FOREST));
    // Reach guard: with the stack empty again the graveyard land play is legal.
    play_land(&mut runner, gy_forest).expect("legal once the stack is empty");
}

/// M12(d): not on B's turn either. Ruling 2025-07-25; CR 305.1.
#[test]
fn m12d_graveyard_land_play_rejected_on_the_opponents_turn() {
    let mut s = new_scenario();
    add(&mut s, P0, ICETILL, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    let gy_forest = add(&mut s, P0, FOREST, Zone::Graveyard);
    let mut runner = build(s);
    give_turn_to(&mut runner, P1);
    let state = runner.state_mut();
    state.priority_player = P0;
    state.waiting_for = WaitingFor::Priority { player: P0 };
    assert!(play_land(&mut runner, gy_forest).is_err());
    assert_eq!(zone(&runner, gy_forest), Zone::Graveyard);
}

// ---------------------------------------------------------------------------
// M13 Earthbender Ascension's reflexive trigger and Mossborn Hydra
// ---------------------------------------------------------------------------

struct M13Board {
    runner: GameRunner,
    ascension: ObjectId,
    hydra: ObjectId,
    forest: ObjectId,
}

fn m13_board(quest_counters: u32, with_hydra: bool) -> M13Board {
    let mut s = new_scenario();
    let ascension = add(&mut s, P0, ASCENSION, Zone::Battlefield);
    let hydra = if with_hydra {
        add(&mut s, P0, HYDRA, Zone::Battlefield)
    } else {
        ObjectId(0)
    };
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let forest = add(&mut s, P0, FOREST, Zone::Hand);
    let mut runner = build(s);
    set_counters(&mut runner, ascension, quest_kind(), quest_counters);
    if with_hydra {
        set_counters(&mut runner, hydra, CounterType::Plus1Plus1, 2);
    }
    refresh(&mut runner);
    M13Board {
        runner,
        ascension,
        hydra,
        forest,
    }
}

/// M13 order X: Ascension's trigger resolves first (4th quest counter), its
/// reflexive trigger goes on the stack above Hydra's waiting trigger and puts
/// a counter on Hydra (3, trample); then Hydra doubles to 6.
/// CR 603.3b (controller orders), CR 603.12 (reflexive trigger triggers during
/// resolution and is put on the stack next time a player would receive
/// priority, above the waiting trigger), CR 603.3d, CR 701.10e (doubling
/// counters puts that many more).
#[test]
fn m13_order_x_ascension_first_hydra_ends_with_six_counters() {
    let mut b = m13_board(3, true);
    play_land(&mut b.runner, b.forest).expect("play Forest");
    order_to_resolve(&mut b.runner, &[b.ascension, b.hydra]);

    // Ascension's trigger resolves (A and B pass).
    let mut answers = Answers::default().target(b.hydra);
    b.runner.act(GameAction::PassPriority).expect("A passes");
    b.runner.act(GameAction::PassPriority).expect("B passes");
    // Answer the reflexive trigger's target if prompted.
    if matches!(
        b.runner.state().waiting_for,
        WaitingFor::TriggerTargetSelection { .. }
    ) {
        let legal = match &b.runner.state().waiting_for {
            WaitingFor::TriggerTargetSelection { target_slots, .. } => {
                target_slots[0].legal_targets.clone()
            }
            _ => unreachable!(),
        };
        assert!(legal.contains(&TargetRef::Object(b.hydra)));
        b.runner
            .act(GameAction::ChooseTarget {
                target: Some(TargetRef::Object(b.hydra)),
            })
            .expect("target Hydra");
    }
    assert_eq!(quest(&b.runner, b.ascension), 4);
    let stack = &b.runner.state().stack;
    assert_eq!(
        stack.len(),
        2,
        "reflexive trigger above Hydra's landfall: {:?}",
        b.runner.stack_names()
    );
    assert_eq!(
        stack.last().unwrap().source_id,
        b.ascension,
        "reflexive on top"
    );
    assert_eq!(stack[0].source_id, b.hydra, "Hydra's landfall waits below");
    assert_eq!(plus(&b.runner, b.hydra), 2, "nothing resolved on Hydra yet");

    settle(&mut b.runner, &mut answers);
    assert_settled(&b.runner);
    assert_eq!(plus(&b.runner, b.hydra), 6);
    assert_eq!(pt(&mut b.runner, b.hydra), (6, 6));
    // (Mossborn Hydra has printed trample, so the granted trample is not
    // observable on it.)
}

/// M13 order Y: Hydra's trigger resolves first (4), then Ascension's
/// reflexive counter: 5. Same rules as order X.
#[test]
fn m13_order_y_hydra_first_ends_with_five_counters() {
    let mut b = m13_board(3, true);
    play_land(&mut b.runner, b.forest).expect("play Forest");
    order_to_resolve(&mut b.runner, &[b.hydra, b.ascension]);
    let mut answers = Answers::default().target(b.hydra);
    settle(&mut b.runner, &mut answers);
    assert_settled(&b.runner);
    assert_eq!(quest(&b.runner, b.ascension), 4);
    assert_eq!(plus(&b.runner, b.hydra), 5);
    assert_eq!(pt(&mut b.runner, b.hydra), (5, 5));
}

/// M13: the two orders give different results, so the controller must be
/// asked and one of the two orders submitted is non-identity.
#[test]
fn m13_ordering_prompt_offers_both_triggers_and_one_order_is_non_identity() {
    let mut b = m13_board(3, true);
    play_land(&mut b.runner, b.forest).expect("play Forest");
    let mut sources = order_prompt(&b.runner, P0);
    sources.sort();
    let mut expected = vec![b.ascension, b.hydra];
    expected.sort();
    assert_eq!(sources, expected);
    let x = order_to_resolve(&mut b.runner, &[b.ascension, b.hydra]);
    let mut b2 = m13_board(3, true);
    play_land(&mut b2.runner, b2.forest).expect("play Forest");
    let y = order_to_resolve(&mut b2.runner, &[b2.hydra, b2.ascension]);
    assert!(
        !is_identity(&x) || !is_identity(&y),
        "one of the two orders is a non-identity permutation"
    );
}

/// M13(b): Ascension at 2 goes to 3: the reflexive trigger's "if it has four
/// or more" fails, nothing is targeted; Hydra doubles 2 -> 4.
/// CR 603.12 + CR 603.4 (intervening if).
#[test]
fn m13b_below_threshold_no_reflexive_counter() {
    let mut b = m13_board(2, true);
    play_land(&mut b.runner, b.forest).expect("play Forest");
    // Order irrelevant here; take Ascension first so the reflexive check runs
    // before Hydra's doubling.
    order_to_resolve(&mut b.runner, &[b.ascension, b.hydra]);
    let mut answers = Answers::default();
    settle(&mut b.runner, &mut answers);
    assert_settled(&b.runner);
    assert_eq!(quest(&b.runner, b.ascension), 3);
    assert_eq!(plus(&b.runner, b.hydra), 4);
}

/// M13(c): Ascension at 4+ with no creature: the reflexive trigger has no
/// legal target and is removed; the quest counter is still added.
/// CR 603.3d (a triggered ability with no legal targets is removed).
#[test]
fn m13c_no_creature_reflexive_trigger_is_removed() {
    let mut b = m13_board(4, false);
    play_land(&mut b.runner, b.forest).expect("play Forest");
    let mut answers = Answers::default();
    settle(&mut b.runner, &mut answers);
    assert_settled(&b.runner);
    assert_eq!(quest(&b.runner, b.ascension), 5);
}

/// M13, trample clause: with Llanowar Elves as the only creature, the 4th
/// quest counter's reflexive trigger puts a +1/+1 counter on the Elves and
/// they gain trample until end of turn; after the cleanup step the counter
/// stays and trample is gone. (Mossborn Hydra has printed trample, so the
/// clause is shown on the Elves.) Earthbender Ascension text; CR 603.12
/// (reflexive trigger), CR 514.2 (until-end-of-turn effects end in cleanup).
#[test]
fn m13_reflexive_trigger_gives_elves_a_counter_and_trample_until_end_of_turn() {
    let mut s = new_scenario();
    let ascension = add(&mut s, P0, ASCENSION, Zone::Battlefield);
    let elves = add(&mut s, P0, ELVES, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let forest = add(&mut s, P0, FOREST, Zone::Hand);
    library_top_first(&mut s, P1, &[ISLAND; 3]);
    let mut runner = build(s);
    set_counters(&mut runner, ascension, quest_kind(), 3);
    refresh(&mut runner);
    assert!(
        !has_keyword(&runner, elves, Keyword::Trample),
        "reach: Llanowar Elves has no trample of its own"
    );

    play_land(&mut runner, forest).expect("play Forest");
    settle_all(&mut runner, Answers::default().target(elves));
    refresh(&mut runner);
    assert_eq!(quest(&runner, ascension), 4);
    assert_eq!(plus(&runner, elves), 1, "the reflexive +1/+1 counter");
    assert!(
        has_keyword(&runner, elves, Keyword::Trample),
        "it gains trample until end of turn"
    );
    assert_eq!(pt(&mut runner, elves), (2, 2));

    advance_to_next_turn(&mut runner);
    assert_eq!(runner.state().active_player, P1);
    refresh(&mut runner);
    assert_eq!(plus(&runner, elves), 1, "the counter stays");
    assert!(
        !has_keyword(&runner, elves, Keyword::Trample),
        "trample ended in the cleanup step"
    );
}

/// M13(d): cast Ascension with Forest x3. Its ETB earthbend 2 targets a land
/// already on the battlefield (not the land the same ability fetches); the
/// target becomes a 0/0 haste land creature with two counters; the fetched
/// basic enters tapped and Ascension's own landfall gives it a quest counter.
/// CR 701.66a (earthbend), CR 603.3d (targets chosen as the trigger is put on
/// the stack); ruling 2025-10-02 (fetched land can't be the earthbend target).
#[test]
fn m13d_cast_ascension_earthbends_an_existing_land_then_fetches() {
    let mut s = new_scenario();
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let ascension = add(&mut s, P0, ASCENSION, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    let mut runner = build(s);

    cast(&mut runner, ascension);
    // Resolve the spell; the ETB trigger asks for its earthbend target.
    for _ in 0..10 {
        if matches!(
            runner.state().waiting_for,
            WaitingFor::TriggerTargetSelection { .. }
        ) {
            break;
        }
        runner.act(GameAction::PassPriority).expect("pass");
    }
    let legal = match &runner.state().waiting_for {
        WaitingFor::TriggerTargetSelection { target_slots, .. } => {
            target_slots[0].legal_targets.clone()
        }
        other => panic!("expected the earthbend target prompt, got {other:?}"),
    };
    let mut legal_ids: Vec<ObjectId> = legal
        .iter()
        .filter_map(|t| match t {
            TargetRef::Object(id) => Some(*id),
            _ => None,
        })
        .collect();
    legal_ids.sort();
    let mut expected = forests.clone();
    expected.sort();
    assert_eq!(
        legal_ids, expected,
        "only the lands already on the battlefield"
    );
    runner
        .act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(forests[1])),
        })
        .expect("earthbend Forest #2");
    settle_all(&mut runner, Answers::search(FOREST));

    let bent = forests[1];
    assert!(is_creature(&runner, bent) && is_land(&runner, bent));
    assert!(obj(&runner, bent)
        .card_types
        .subtypes
        .iter()
        .any(|s| s == FOREST));
    assert!(has_keyword(&runner, bent, Keyword::Haste));
    assert_eq!(plus(&runner, bent), 2);
    assert_eq!(pt(&mut runner, bent), (2, 2));
    let fetched: Vec<ObjectId> = battlefield_named(&runner, P0, FOREST)
        .into_iter()
        .filter(|f| !forests.contains(f))
        .collect();
    assert_eq!(fetched.len(), 1);
    assert!(
        obj(&runner, fetched[0]).tapped,
        "fetched basic enters tapped"
    );
    assert!(!is_creature(&runner, fetched[0]));
    let asc = battlefield_named(&runner, P0, ASCENSION)[0];
    assert_eq!(quest(&runner, asc), 1, "landfall for the fetched land");
}

// ---------------------------------------------------------------------------
// M14 Earthbending a fetch land
// ---------------------------------------------------------------------------

/// M14 main: Ba Sing Se earthbends Fabled Passage (haste lets it use {T}),
/// Passage is sacrificed to its own ability: earthbend's delayed trigger
/// returns it tapped (plain land, landfall), then the fetch resolves (six
/// lands: untapped Forest, landfall). Later, the returned Passage is a plain
/// fetch land that just goes to the graveyard.
/// CR 701.66a, CR 302.6 (haste), CR 603.7 (delayed trigger), CR 400.7 (the
/// returned land is a new object), CR 700.4 (dies); earthbend rulings
/// 2025-10-02.
#[test]
fn m14_earthbent_fabled_passage_returns_when_sacrificed() {
    let mut s = new_scenario();
    let ba_sing_se = add(&mut s, P0, BA_SING_SE, Zone::Battlefield);
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let chocobo = add(&mut s, P0, CHOCOBO, Zone::Battlefield);
    let passage = add(&mut s, P0, FABLED, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 10]);
    let mut runner = build(s);
    set_counters(&mut runner, chocobo, CounterType::Plus1Plus1, 0);

    play_land(&mut runner, passage).expect("play Passage");
    settle_all(&mut runner, Answers::default());
    assert_eq!(plus(&runner, chocobo), 1);
    let passage = battlefield_named(&runner, P0, FABLED)[0];

    let eb = earthbend_ability(&runner, ba_sing_se);
    activate(&mut runner, ba_sing_se, eb);
    settle_all(&mut runner, Answers::default().target(passage));
    assert!(obj(&runner, ba_sing_se).tapped);
    assert!(
        forests.iter().all(|f| obj(&runner, *f).tapped),
        "paid {{2}}{{G}}"
    );
    assert!(is_creature(&runner, passage) && is_land(&runner, passage));
    assert!(has_keyword(&runner, passage, Keyword::Haste));
    assert_eq!(pt(&mut runner, passage), (2, 2));
    assert_eq!(
        plus(&runner, chocobo),
        1,
        "becoming a creature is not landfall"
    );

    let fetch = fetch_ability(&runner, passage);
    activate(&mut runner, passage, fetch);
    // CR 603.7 + CR 603.3: earthbend's delayed trigger (source Ba Sing Se) is
    // put on the stack above Passage's still-waiting fetch ability.
    let mut answers = Answers::search(FOREST).any_order();
    let stack = &runner.state().stack;
    assert_eq!(stack.len(), 2, "stack: {:?}", runner.stack_names());
    assert_eq!(stack[0].source_id, passage, "fetch ability below");
    assert_eq!(
        stack.last().unwrap().source_id,
        ba_sing_se,
        "earthbend's return trigger on top"
    );
    // The return resolves first: Passage is back while the fetch still waits.
    runner.act(GameAction::PassPriority).expect("A passes");
    runner.act(GameAction::PassPriority).expect("B passes");
    assert_eq!(battlefield_named(&runner, P0, FABLED).len(), 1);
    assert!(
        runner.state().stack.iter().any(|e| e.source_id == passage),
        "the fetch ability has not resolved yet: {:?}",
        runner.stack_names()
    );
    assert_eq!(battlefield_named(&runner, P0, FOREST).len(), 3);
    settle(&mut runner, &mut answers);
    assert_settled(&runner);

    let returned = battlefield_named(&runner, P0, FABLED);
    assert_eq!(returned.len(), 1, "Passage returned to the battlefield");
    let returned = returned[0];
    assert!(obj(&runner, returned).tapped, "returns tapped");
    assert!(!is_creature(&runner, returned), "a plain land again");
    assert_eq!(plus(&runner, returned), 0);
    assert_eq!(plus(&runner, chocobo), 3, "two more landfalls");
    assert_eq!(pt(&mut runner, chocobo), (3, 4));
    let new_forests: Vec<ObjectId> = battlefield_named(&runner, P0, FOREST)
        .into_iter()
        .filter(|f| !forests.contains(f))
        .collect();
    assert_eq!(new_forests.len(), 1);
    assert!(!obj(&runner, new_forests[0]).tapped, "six lands: untapped");
    assert_eq!(lands_of(&runner, P0).len(), 6);
    assert!(graveyard_named(&runner, P0, FABLED).is_empty());

    // "Later turn": the returned Passage untaps; cracking it now just sends it
    // to the graveyard (no earthbend link on the new object).
    runner
        .state_mut()
        .objects
        .get_mut(&returned)
        .unwrap()
        .tapped = false;
    let fetch = fetch_ability(&runner, returned);
    activate(&mut runner, returned, fetch);
    settle_all(&mut runner, Answers::search(FOREST));
    assert!(battlefield_named(&runner, P0, FABLED).is_empty());
    assert_eq!(graveyard_named(&runner, P0, FABLED).len(), 1);
    assert_eq!(plus(&runner, chocobo), 4);
}

/// M14(b): the same with Elven Passage and Llanowar Elves: pay 1 life,
/// behold the Elves, the fetched Forest is untapped; Elven Passage returns
/// tapped. CR 701.66a; Elven Passage text; behold CR 701.4a.
#[test]
fn m14b_earthbent_elven_passage_returns_and_beholds_the_elves() {
    let mut s = new_scenario();
    let ba_sing_se = add(&mut s, P0, BA_SING_SE, Zone::Battlefield);
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let chocobo = add(&mut s, P0, CHOCOBO, Zone::Battlefield);
    let elves = add(&mut s, P0, ELVES, Zone::Battlefield);
    let passage = add(&mut s, P0, ELVEN, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 10]);
    let mut runner = build(s);
    set_counters(&mut runner, chocobo, CounterType::Plus1Plus1, 0);

    play_land(&mut runner, passage).expect("play Elven Passage");
    settle_all(&mut runner, Answers::default());
    let passage = battlefield_named(&runner, P0, ELVEN)[0];
    let eb = earthbend_ability(&runner, ba_sing_se);
    // Pay with the Forests, keeping the Elves untapped.
    activate(&mut runner, ba_sing_se, eb);
    settle_all(&mut runner, Answers::default().target(passage));
    assert!(is_creature(&runner, passage));

    let fetch = fetch_ability(&runner, passage);
    activate(&mut runner, passage, fetch);
    let mut answers = Answers::search(FOREST).optional(true).any_order();
    answers.behold = Some(elves);
    settle(&mut runner, &mut answers);
    assert_settled(&runner);

    assert_eq!(life(&runner, P0), 19);
    let returned = battlefield_named(&runner, P0, ELVEN);
    assert_eq!(returned.len(), 1);
    assert!(obj(&runner, returned[0]).tapped);
    assert!(!is_creature(&runner, returned[0]));
    let new_forests: Vec<ObjectId> = battlefield_named(&runner, P0, FOREST)
        .into_iter()
        .filter(|f| !forests.contains(f))
        .collect();
    assert_eq!(new_forests.len(), 1);
    assert!(
        !obj(&runner, new_forests[0]).tapped,
        "beheld an Elf: untapped"
    );
    assert_eq!(plus(&runner, chocobo), 3);
}

/// Audit R-09: the only Elf is in hand. Beholding it reveals it (no choice to
/// make) and must still untap the fetched land.
#[test]
fn m14c_elven_passage_beholds_the_only_elf_from_hand() {
    let mut s = new_scenario();
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    let passage = add(&mut s, P0, ELVEN, Zone::Battlefield);
    let elves = add(&mut s, P0, ELVES, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 10]);
    let mut runner = build(s);

    let fetch = fetch_ability(&runner, passage);
    activate(&mut runner, passage, fetch);
    let mut answers = Answers::search(FOREST).optional(true).any_order();
    settle(&mut runner, &mut answers);
    assert_settled(&runner);

    assert_eq!(life(&runner, P0), 19);
    assert!(
        runner.state().players[0].hand.contains(&elves),
        "Elf stays in hand"
    );
    let new_forests: Vec<ObjectId> = battlefield_named(&runner, P0, FOREST)
        .into_iter()
        .filter(|f| !forests.contains(f))
        .collect();
    assert_eq!(new_forests.len(), 1);
    assert!(
        !obj(&runner, new_forests[0]).tapped,
        "beheld the Elf in hand: untapped"
    );
}

// ---------------------------------------------------------------------------
// M15 Earthbent land vs sweepers, removal and bounce
// ---------------------------------------------------------------------------

struct M15Board {
    runner: GameRunner,
    bent: ObjectId,
    chocobo: Option<ObjectId>,
    nursery: ObjectId,
    ascension: ObjectId,
}

/// A: Ba Sing Se, Forest x3 (one earthbent through Ba Sing Se on A's turn),
/// Sapling Nursery, Earthbender Ascension (2 quest counters) and optionally
/// Sazh's Chocobo (2 counters) / extra creatures. Then it is B's main phase,
/// with A's permanents untapped (setup: the earthbend was on an earlier turn of
/// A's), so the earthbent Forest is untapped when it dies or is exiled and
/// "returns tapped" is observable.
fn m15_board(with_chocobo: bool, extra_p0: &[(&str, Zone)], p1_cards: &[(&str, Zone)]) -> M15Board {
    let mut s = new_scenario();
    let ba_sing_se = add(&mut s, P0, BA_SING_SE, Zone::Battlefield);
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let nursery = add(&mut s, P0, NURSERY, Zone::Battlefield);
    let ascension = add(&mut s, P0, ASCENSION, Zone::Battlefield);
    let chocobo = with_chocobo.then(|| add(&mut s, P0, CHOCOBO, Zone::Battlefield));
    for (name, z) in extra_p0 {
        add(&mut s, P0, name, *z);
    }
    for (name, z) in p1_cards {
        add(&mut s, P1, name, *z);
    }
    library_top_first(&mut s, P0, &[FOREST; 5]);
    library_top_first(&mut s, P1, &[ISLAND; 5]);
    let mut runner = build(s);
    set_counters(&mut runner, ascension, quest_kind(), 2);
    if let Some(c) = chocobo {
        set_counters(&mut runner, c, CounterType::Plus1Plus1, 2);
    }
    let bent = forests[0];
    let eb = earthbend_ability(&runner, ba_sing_se);
    activate(&mut runner, ba_sing_se, eb);
    settle_all(&mut runner, Answers::default().target(bent));
    assert!(is_creature(&runner, bent));
    assert_eq!(plus(&runner, bent), 2);
    give_turn_to(&mut runner, P1);
    untap_all(&mut runner, P0);
    assert!(
        !obj(&runner, bent).tapped,
        "reach: the earthbent Forest is untapped"
    );
    M15Board {
        runner,
        bent,
        chocobo,
        nursery,
        ascension,
    }
}

/// The earthbent Forest `bent` died or was exiled and earthbend's delayed
/// trigger returned it: the same object id (ids persist across zone changes)
/// is on A's battlefield again, tapped, no longer a creature and without the
/// two +1/+1 counters. The earthbend effect and the counters end when the
/// land leaves the battlefield, so a plain Forest with no counters can only be
/// the returned card. CR 701.66a ("return it to the battlefield tapped"),
/// CR 400.7.
fn assert_returned_plain_forest(runner: &GameRunner, bent: ObjectId) {
    let o = obj(runner, bent);
    assert_eq!(o.zone, Zone::Battlefield, "the earthbent Forest returned");
    assert_eq!(o.controller, P0, "under A's control");
    assert!(o.tapped, "CR 701.66a: it returns tapped");
    assert!(!is_creature(runner, bent), "a plain land again");
    assert_eq!(plus(runner, bent), 0, "no +1/+1 counters");
}

/// M15 main: B's Day of Judgment destroys Chocobo and the earthbent Forest;
/// earthbend returns the Forest tapped; its landfall gives a Treefolk and the
/// 3rd quest counter; Chocobo is gone.
/// CR 701.66a, CR 603.7c (the delayed trigger's controller is the earthbend
/// controller), CR 603.10a (Chocobo, destroyed simultaneously, doesn't see the
/// return); earthbend ruling 2025-10-02.
#[test]
fn m15_day_of_judgment_earthbent_forest_returns_tapped_with_landfall() {
    let mut b = m15_board(
        true,
        &[],
        &[
            (DAY_OF_JUDGMENT, Zone::Hand),
            (PLAINS, Zone::Battlefield),
            (PLAINS, Zone::Battlefield),
            (PLAINS, Zone::Battlefield),
            (PLAINS, Zone::Battlefield),
        ],
    );
    let doj = hand(&b.runner, P1)[0];
    cast(&mut b.runner, doj);
    let mut answers = Answers::default();
    settle(&mut b.runner, &mut answers);
    // CR 603.3b: the landfall triggers (Nursery, Ascension) are A's to order,
    // on B's turn.
    let mut sources = order_prompt(&b.runner, P0);
    sources.sort();
    let mut expected = vec![b.nursery, b.ascension];
    expected.sort();
    assert_eq!(sources, expected);
    settle_all(&mut b.runner, Answers::default());

    let chocobo = b.chocobo.unwrap();
    assert_eq!(zone(&b.runner, chocobo), Zone::Graveyard);
    assert_returned_plain_forest(&b.runner, b.bent);
    assert_eq!(treefolk_tokens(&b.runner, P0).len(), 1);
    assert_eq!(quest(&b.runner, b.ascension), 3);
    assert_eq!(zone(&b.runner, b.nursery), Zone::Battlefield);
    assert_eq!(battlefield_named(&b.runner, P0, FOREST).len(), 3);
}

/// M15(b): Requiting Hex can target the earthbent Forest (a creature with
/// mana value 0); it dies, returns tapped, landfall triggers.
/// CR 202.3 (a land's mana value is 0), CR 701.66a.
#[test]
fn m15b_requiting_hex_on_the_earthbent_forest() {
    let mut b = m15_board(
        true,
        &[],
        &[(REQUITING_HEX, Zone::Hand), (SWAMP, Zone::Battlefield)],
    );
    let hex = hand(&b.runner, P1)[0];
    b.runner.cast(hex).target_object(b.bent).commit();
    settle_all(&mut b.runner, Answers::default());
    assert_returned_plain_forest(&b.runner, b.bent);
    assert_eq!(battlefield_named(&b.runner, P0, FOREST).len(), 3);
    let chocobo = b.chocobo.unwrap();
    assert_eq!(plus(&b.runner, chocobo), 3, "Chocobo saw the landfall");
    assert_eq!(treefolk_tokens(&b.runner, P0).len(), 1);
    assert_eq!(quest(&b.runner, b.ascension), 3);
}

/// M15(c): Strategic Betrayal when the earthbent Forest is A's only creature:
/// A exiles it and its graveyard; earthbend returns it tapped.
/// CR 701.66a ("dies or is put into exile").
#[test]
fn m15c_strategic_betrayal_exiles_the_earthbent_forest_and_it_returns() {
    let mut b = m15_board(
        false,
        &[(ELVES, Zone::Graveyard)],
        &[
            (STRATEGIC_BETRAYAL, Zone::Hand),
            (SWAMP, Zone::Battlefield),
            (SWAMP, Zone::Battlefield),
        ],
    );
    let betrayal = hand(&b.runner, P1)[0];
    b.runner.cast(betrayal).target_player(P0).commit();
    settle_all(&mut b.runner, Answers::default());
    assert_returned_plain_forest(&b.runner, b.bent);
    assert!(graveyard_named(&b.runner, P0, ELVES).is_empty());
    assert_eq!(
        exile_named(&b.runner, ELVES).len(),
        1,
        "A's graveyard exiled"
    );
    assert_eq!(battlefield_named(&b.runner, P0, FOREST).len(), 3);
    assert_eq!(treefolk_tokens(&b.runner, P0).len(), 1);
    assert_eq!(quest(&b.runner, b.ascension), 3);
}

/// M15(d): The Theorist's -2 bounces the earthbent Forest to A's hand; it is
/// not returned to the battlefield and there is no landfall.
/// CR 701.66a; earthbend ruling 2025-10-02 (any other zone: not returned).
#[test]
fn m15d_theorist_bounce_does_not_return_the_earthbent_forest() {
    let mut b = m15_board(true, &[], &[(THEORIST, Zone::Battlefield)]);
    let theorist = battlefield_named(&b.runner, P1, THEORIST)[0];
    let minus_two = obj(&b.runner, theorist)
        .abilities
        .iter()
        .position(|a| matches!(a.cost, Some(AbilityCost::Loyalty { amount: -2 })))
        .expect("Theorist -2");
    b.runner
        .activate(theorist, minus_two)
        .target_object(b.bent)
        .resolve();
    settle_all(&mut b.runner, Answers::default());
    assert_eq!(zone(&b.runner, b.bent), Zone::Hand);
    assert_eq!(battlefield_named(&b.runner, P0, FOREST).len(), 2);
    let chocobo = b.chocobo.unwrap();
    assert_eq!(plus(&b.runner, chocobo), 2, "no landfall");
    assert!(treefolk_tokens(&b.runner, P0).is_empty());
    assert_eq!(quest(&b.runner, b.ascension), 2);
}

fn legal_object_targets(runner: &GameRunner) -> Vec<ObjectId> {
    let slots = match &runner.state().waiting_for {
        WaitingFor::TriggerTargetSelection {
            target_slots,
            selection,
            ..
        }
        | WaitingFor::TargetSelection {
            target_slots,
            selection,
            ..
        } => target_slots[selection.current_slot].legal_targets.clone(),
        other => panic!("expected a target prompt, got {other:?}"),
    };
    slots
        .iter()
        .filter_map(|t| match t {
            TargetRef::Object(id) => Some(*id),
            _ => None,
        })
        .collect()
}

/// M15(e) Seam Rip: its ETB can't target the earthbent Forest (a land);
/// Chocobo (MV 1) is a legal target. Seam Rip text ("nonland permanent").
#[test]
fn m15e_seam_rip_cannot_target_the_earthbent_forest() {
    let mut b = m15_board(
        true,
        &[(ELVES, Zone::Battlefield)],
        &[(SEAM_RIP, Zone::Hand), (PLAINS, Zone::Battlefield)],
    );
    let rip = hand(&b.runner, P1)[0];
    cast(&mut b.runner, rip);
    for _ in 0..6 {
        if matches!(
            b.runner.state().waiting_for,
            WaitingFor::TriggerTargetSelection { .. }
        ) {
            break;
        }
        b.runner.act(GameAction::PassPriority).expect("pass");
    }
    let legal = legal_object_targets(&b.runner);
    assert!(
        legal.contains(&b.chocobo.unwrap()),
        "reach guard: {legal:?}"
    );
    assert!(!legal.contains(&b.bent), "the earthbent Forest is a land");
    let result = b.runner.act(GameAction::ChooseTarget {
        target: Some(TargetRef::Object(b.bent)),
    });
    assert!(result.is_err(), "choosing the land is rejected");
}

/// M15(e) Sheltered by Ghosts: its ETB can't target the earthbent Forest.
#[test]
fn m15e_sheltered_by_ghosts_cannot_target_the_earthbent_forest() {
    let mut b = m15_board(
        true,
        &[(ELVES, Zone::Battlefield)],
        &[
            (SHELTERED, Zone::Hand),
            (ELVES, Zone::Battlefield),
            (PLAINS, Zone::Battlefield),
            (PLAINS, Zone::Battlefield),
        ],
    );
    let aura = hand(&b.runner, P1)[0];
    let host = battlefield_named(&b.runner, P1, ELVES)[0];
    b.runner.cast(aura).target_object(host).commit();
    for _ in 0..6 {
        if matches!(
            b.runner.state().waiting_for,
            WaitingFor::TriggerTargetSelection { .. }
        ) {
            break;
        }
        b.runner.act(GameAction::PassPriority).expect("pass");
    }
    let legal = legal_object_targets(&b.runner);
    assert!(
        legal.contains(&b.chocobo.unwrap()),
        "reach guard: {legal:?}"
    );
    assert!(!legal.contains(&b.bent));
    let result = b.runner.act(GameAction::ChooseTarget {
        target: Some(TargetRef::Object(b.bent)),
    });
    assert!(result.is_err());
}

/// M15(e) Inevitable Defeat: can't target the earthbent Forest.
#[test]
fn m15e_inevitable_defeat_cannot_target_the_earthbent_forest() {
    let mut b = m15_board(
        true,
        &[(ELVES, Zone::Battlefield)],
        &[
            (INEVITABLE_DEFEAT, Zone::Hand),
            (PLAINS, Zone::Battlefield),
            (SWAMP, Zone::Battlefield),
            ("Mountain", Zone::Battlefield),
            (PLAINS, Zone::Battlefield),
        ],
    );
    let spell = hand(&b.runner, P1)[0];
    cast(&mut b.runner, spell);
    let legal = legal_object_targets(&b.runner);
    assert!(
        legal.contains(&b.chocobo.unwrap()),
        "reach guard: {legal:?}"
    );
    assert!(!legal.contains(&b.bent));
    let result = b.runner.act(GameAction::ChooseTarget {
        target: Some(TargetRef::Object(b.bent)),
    });
    assert!(result.is_err());
    assert_eq!(zone(&b.runner, b.bent), Zone::Battlefield);
}

// ---------------------------------------------------------------------------
// M32 Wan Shi Tong, Librarian vs opponents' library searches
// ---------------------------------------------------------------------------

/// Wan Shi Tong for B (P1) with `wst_counters` counters; B's library Island,
/// Swamp, Spell Snare, Dream Beavers. A (P0) is the active, searching player.
fn wst_scenario(wst_counters: Option<u32>) -> (GameScenario, Option<ObjectId>) {
    let mut s = new_scenario();
    let wst = wst_counters.map(|_| add(&mut s, P1, WAN_SHI_TONG, Zone::Battlefield));
    library_top_first(&mut s, P1, &[ISLAND, SWAMP, SPELL_SNARE, "Dream Beavers"]);
    (s, wst)
}

fn wst_ready(s: GameScenario, wst: Option<ObjectId>, wst_counters: Option<u32>) -> GameRunner {
    let mut runner = build(s);
    if let (Some(w), Some(n)) = (wst, wst_counters) {
        set_counters(&mut runner, w, CounterType::Plus1Plus1, n);
    }
    refresh(&mut runner);
    runner
}

/// M32 main (roles swapped: P1 has Wan Shi Tong, P0 is the landfall player):
/// P0 cracks Fabled Passage, then Elven Passage; after
/// each ability finishes resolving, Wan Shi Tong (P1) triggers: +1 counter and
/// a draw. After both: 4 counters (5/5), P1 drew Island and Swamp.
/// Wan Shi Tong text; CR 603.2, CR 603.3 (put on the stack the next time a
/// player would receive priority, i.e. after the ability finished); rulings
/// 2025-10-02.
#[test]
fn m32_wan_shi_tong_triggers_after_each_opponent_fetch() {
    let (mut s, wst) = wst_scenario(Some(2));
    let fabled = add(&mut s, P0, FABLED, Zone::Battlefield);
    let elven = add(&mut s, P0, ELVEN, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    library_top_first(&mut s, P0, &[FOREST; 10]);
    let mut runner = wst_ready(s, wst, Some(2));
    let wst = wst.unwrap();

    let idx = fetch_ability(&runner, fabled);
    activate(&mut runner, fabled, idx);
    assert_eq!(runner.state().stack.len(), 1, "only the fetch ability");
    runner.act(GameAction::PassPriority).expect("A passes");
    runner.act(GameAction::PassPriority).expect("B passes");
    // Answer the search; stop at the next priority window.
    for _ in 0..5 {
        match runner.state().waiting_for.clone() {
            WaitingFor::SearchChoice { cards, .. } => {
                let pick: Vec<ObjectId> = cards
                    .iter()
                    .copied()
                    .filter(|c| obj(&runner, *c).name == FOREST)
                    .take(1)
                    .collect();
                runner
                    .act(GameAction::SelectCards { cards: pick })
                    .expect("search");
            }
            _ => break,
        }
    }
    assert_eq!(
        battlefield_named(&runner, P0, FOREST).len(),
        3,
        "the fetch finished before Wan Shi Tong's trigger"
    );
    assert_eq!(
        runner.state().stack.len(),
        1,
        "Wan Shi Tong's trigger on the stack: {:?}",
        runner.stack_names()
    );
    assert_eq!(runner.state().stack[0].source_id, wst);
    settle_all(&mut runner, Answers::default());
    assert_eq!(plus(&runner, wst), 3);
    assert_eq!(hand_names(&runner, P1), vec![ISLAND.to_string()]);

    let idx = fetch_ability(&runner, elven);
    activate(&mut runner, elven, idx);
    settle_all(&mut runner, Answers::search(FOREST).optional(false));
    assert_eq!(life(&runner, P0), 19);
    assert_eq!(plus(&runner, wst), 4);
    assert_eq!(pt(&mut runner, wst), (5, 5));
    assert_eq!(
        hand_names(&runner, P1),
        vec![ISLAND.to_string(), SWAMP.to_string()]
    );
}

/// M32(b): casting Wan Shi Tong with X puts X counters, then draws half X
/// rounded down. Wan Shi Tong text; CR 107.1a (round down when told to).
fn m32b_cast_wst(x: u32) -> (u32, (i32, i32), usize) {
    let mut s = new_scenario();
    let wst = add(&mut s, P0, WAN_SHI_TONG, Zone::Hand);
    library_top_first(&mut s, P0, &[ISLAND, ISLAND, ISLAND]);
    s.with_mana_pool(P0, mana(ManaType::Blue, 2 + x as usize));
    let mut runner = build(s);
    let hand_before = hand(&runner, P0).len();
    runner.cast(wst).x(x).resolve();
    settle_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, wst), Zone::Battlefield);
    let drawn = hand(&runner, P0).len() + 1 - hand_before;
    (plus(&runner, wst), pt(&mut runner, wst), drawn)
}

#[test]
fn m32b_wan_shi_tong_x2_two_counters_draw_one() {
    assert_eq!(m32b_cast_wst(2), (2, (3, 3), 1));
}

#[test]
fn m32b_wan_shi_tong_x3_three_counters_draw_one() {
    assert_eq!(m32b_cast_wst(3), (3, (4, 4), 1));
}

#[test]
fn m32b_wan_shi_tong_x0_is_a_one_one_and_draws_nothing() {
    assert_eq!(m32b_cast_wst(0), (0, (1, 1), 0));
}

/// M32(c): B flashes in Wan Shi Tong (X=0) in response to A's Fabled Passage
/// activation; it is on the battlefield when A searches, so it triggers.
/// CR 702.8a (flash), CR 603.2.
#[test]
fn m32c_flashed_in_wan_shi_tong_sees_the_search() {
    let (mut s, _) = wst_scenario(None);
    let wst = add(&mut s, P1, WAN_SHI_TONG, Zone::Hand);
    let fabled = add(&mut s, P0, FABLED, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    library_top_first(&mut s, P0, &[FOREST; 10]);
    s.with_mana_pool(P1, mana(ManaType::Blue, 2));
    let mut runner = build(s);

    let idx = fetch_ability(&runner, fabled);
    activate(&mut runner, fabled, idx);
    runner.act(GameAction::PassPriority).expect("A passes");
    assert_eq!(
        runner.state().waiting_for,
        WaitingFor::Priority { player: P1 },
        "B gets priority with the fetch on the stack"
    );
    runner.cast(wst).x(0).commit();
    assert_eq!(runner.state().stack.len(), 2);
    settle_all(&mut runner, Answers::search(FOREST));
    assert_eq!(zone(&runner, wst), Zone::Battlefield);
    assert_eq!(plus(&runner, wst), 1, "triggered once");
    assert_eq!(hand_names(&runner, P1), vec![ISLAND.to_string()]);
}

/// M32(d): Lumbering Worldwagon's "you may search": declined, no trigger;
/// accepted, one trigger (reach guard). Wan Shi Tong text ("searches").
fn m32d_worldwagon(accept: bool) -> (u32, usize) {
    let (mut s, wst) = wst_scenario(Some(2));
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let wagon = add(&mut s, P0, WORLDWAGON, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    let mut runner = wst_ready(s, wst, Some(2));
    cast(&mut runner, wagon);
    settle_all(&mut runner, Answers::search(FOREST).optional(accept));
    assert_eq!(zone(&runner, wagon), Zone::Battlefield);
    let fetched = battlefield_named(&runner, P0, FOREST).len() - 3;
    assert_eq!(fetched, accept as usize);
    (plus(&runner, wst.unwrap()), hand(&runner, P1).len())
}

#[test]
fn m32d_worldwagon_declined_search_does_not_trigger() {
    assert_eq!(m32d_worldwagon(false), (2, 0));
}

#[test]
fn m32d_worldwagon_accepted_search_triggers_once() {
    assert_eq!(m32d_worldwagon(true), (3, 1));
}

/// M32(d): Brightglass Gearhulk's "you may search" declined: no trigger.
#[test]
fn m32d_gearhulk_declined_search_does_not_trigger() {
    let (mut s, wst) = wst_scenario(Some(2));
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    add_n(&mut s, P0, PLAINS, Zone::Battlefield, 2);
    let gearhulk = add(&mut s, P0, GEARHULK, Zone::Hand);
    library_top_first(&mut s, P0, &[ELVES, FOREST, FOREST]);
    let mut runner = wst_ready(s, wst, Some(2));
    cast(&mut runner, gearhulk);
    settle_all(&mut runner, Answers::default().optional(false));
    assert_eq!(zone(&runner, gearhulk), Zone::Battlefield);
    assert_eq!(plus(&runner, wst.unwrap()), 2);
    assert!(hand(&runner, P1).is_empty());
}

/// M32(d): B (Wan Shi Tong's controller) Erodes A's creature; A may search:
/// declined, no trigger; accepted, one trigger.
fn m32d_erode(accept: bool) -> (u32, usize, usize) {
    let (mut s, wst) = wst_scenario(Some(2));
    let elves = add(&mut s, P0, ELVES, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    let erode = add(&mut s, P1, ERODE, Zone::Hand);
    add(&mut s, P1, PLAINS, Zone::Battlefield);
    let mut runner = wst_ready(s, wst, Some(2));
    give_turn_to(&mut runner, P1);
    runner.cast(erode).target_object(elves).commit();
    settle_all(&mut runner, Answers::search(FOREST).optional(accept));
    assert_eq!(zone(&runner, elves), Zone::Graveyard);
    (
        plus(&runner, wst.unwrap()),
        hand(&runner, P1).len(),
        battlefield_named(&runner, P0, FOREST).len(),
    )
}

#[test]
fn m32d_erode_declined_search_does_not_trigger() {
    assert_eq!(m32d_erode(false), (2, 0, 2));
}

#[test]
fn m32d_erode_accepted_search_triggers_wan_shi_tong() {
    assert_eq!(m32d_erode(true), (3, 1, 3));
}

/// M32(f): A's Enroot (from a prepared Carnivorous Cultivator) searches A's
/// library: Wan Shi Tong triggers once. CR 722.3c (prepared copy).
#[test]
fn m32f_enroot_triggers_wan_shi_tong_once() {
    let (mut s, wst) = wst_scenario(Some(2));
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let cultivator = add(&mut s, P0, CULTIVATOR, Zone::Hand);
    library_top_first(&mut s, P0, &[FABLED, FOREST, FOREST]);
    let mut runner = wst_ready(s, wst, Some(2));
    cast(&mut runner, cultivator);
    settle_all(&mut runner, Answers::default());
    let cultivator = battlefield_named(&runner, P0, CULTIVATOR)[0];
    runner
        .act(GameAction::CastPreparedCopy { source: cultivator })
        .expect("cast Enroot");
    settle_all(&mut runner, Answers::search(FABLED));
    assert_eq!(graveyard_named(&runner, P0, FABLED).len(), 1);
    assert_eq!(plus(&runner, wst.unwrap()), 3);
    assert_eq!(hand(&runner, P1).len(), 1);
}

/// M32(f): Earthbender Ascension's ETB search triggers Wan Shi Tong once.
#[test]
fn m32f_earthbender_ascension_etb_triggers_wan_shi_tong_once() {
    let (mut s, wst) = wst_scenario(Some(2));
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let ascension = add(&mut s, P0, ASCENSION, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    let mut runner = wst_ready(s, wst, Some(2));
    cast(&mut runner, ascension);
    settle_all(&mut runner, Answers::search(FOREST).target(forests[0]));
    assert_eq!(battlefield_named(&runner, P0, FOREST).len(), 4);
    assert_eq!(plus(&runner, wst.unwrap()), 3);
    assert_eq!(hand(&runner, P1).len(), 1);
}

/// M32(f): Starfield Shepherd's ETB search triggers Wan Shi Tong once.
#[test]
fn m32f_starfield_shepherd_etb_triggers_wan_shi_tong_once() {
    let (mut s, wst) = wst_scenario(Some(2));
    add_n(&mut s, P0, PLAINS, Zone::Battlefield, 5);
    let shepherd = add(&mut s, P0, SHEPHERD, Zone::Hand);
    library_top_first(&mut s, P0, &[PLAINS, PLAINS, PLAINS]);
    let mut runner = wst_ready(s, wst, Some(2));
    runner
        .cast(shepherd)
        .alternative_cast(AlternativeCastDecision::Normal)
        .commit();
    settle_all(&mut runner, Answers::search(PLAINS));
    assert_eq!(zone(&runner, shepherd), Zone::Battlefield);
    assert_eq!(plus(&runner, wst.unwrap()), 3);
    assert_eq!(hand(&runner, P1).len(), 1);
}

/// M32(f): Bushwhack's search mode triggers Wan Shi Tong once.
#[test]
fn m32f_bushwhack_search_triggers_wan_shi_tong_once() {
    let (mut s, wst) = wst_scenario(Some(2));
    add(&mut s, P0, FOREST, Zone::Battlefield);
    let bushwhack = add(&mut s, P0, BUSHWHACK, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 3]);
    let mut runner = wst_ready(s, wst, Some(2));
    runner.cast(bushwhack).modes(&[0]).commit();
    settle_all(&mut runner, Answers::search(FOREST));
    assert_eq!(hand_names(&runner, P0), vec![FOREST.to_string()]);
    assert_eq!(plus(&runner, wst.unwrap()), 3);
    assert_eq!(hand(&runner, P1).len(), 1);
}

/// M32(e) (plan corrected): B's Deadly Cover-Up destroys all creatures,
/// Wan Shi Tong included, before its search of A's library, so it can't show
/// the "searching an opponent's library" ruling. What is checked: the
/// sweeper resolves fully (A's cards with the exiled name are exiled from A's
/// library) and B draws nothing. Deadly Cover-Up text; CR 608.2 (instructions
/// in order).
#[test]
fn m32e_deadly_cover_up_kills_wan_shi_tong_before_its_search() {
    let (mut s, wst) = wst_scenario(Some(2));
    add(&mut s, P0, ELVES, Zone::Graveyard);
    library_top_first(&mut s, P0, &[ELVES, FOREST, FOREST]);
    let cover_up = add(&mut s, P1, DEADLY_COVER_UP, Zone::Hand);
    add_n(&mut s, P1, SWAMP, Zone::Battlefield, 5);
    // Evidence: B's graveyard holds mana value 6 or more.
    add(&mut s, P1, DEADLY_COVER_UP, Zone::Graveyard);
    add(&mut s, P1, SEAM_RIP, Zone::Graveyard);
    let mut runner = wst_ready(s, wst, Some(2));
    give_turn_to(&mut runner, P1);
    cast(&mut runner, cover_up);
    settle_all(&mut runner, Answers::search(ELVES).optional(true));
    assert_eq!(zone(&runner, wst.unwrap()), Zone::Graveyard);
    assert_eq!(
        exile_named(&runner, ELVES).len(),
        2,
        "the Elves from A's graveyard and the one found in A's library"
    );
    assert_eq!(library_len(&runner, P0), 2);
    assert!(hand(&runner, P1).is_empty(), "no Wan Shi Tong draw");
}

// ---------------------------------------------------------------------------
// M33 Mightform Harmonizer and Mossborn Hydra: doubling order
// ---------------------------------------------------------------------------

struct M33Board {
    runner: GameRunner,
    harmonizer: ObjectId,
    hydra: ObjectId,
    forest: ObjectId,
    fabled: Option<ObjectId>,
}

fn m33_board(with_fabled: bool) -> M33Board {
    let mut s = new_scenario();
    let harmonizer = add(&mut s, P0, HARMONIZER, Zone::Battlefield);
    let hydra = add(&mut s, P0, HYDRA, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let fabled = with_fabled.then(|| add(&mut s, P0, FABLED, Zone::Battlefield));
    let forest = add(&mut s, P0, FOREST, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    library_top_first(&mut s, P1, &[ISLAND; 5]);
    let mut runner = build(s);
    set_counters(&mut runner, hydra, CounterType::Plus1Plus1, 2);
    refresh(&mut runner);
    M33Board {
        runner,
        harmonizer,
        hydra,
        forest,
        fabled,
    }
}

/// Put the landfall batch on the stack: Harmonizer's target is Hydra; then
/// order so `first` resolves first. Returns the submitted order.
fn m33_order(b: &mut M33Board, hydra_first: bool) -> Vec<usize> {
    let first = if hydra_first { b.hydra } else { b.harmonizer };
    for _ in 0..4 {
        match b.runner.state().waiting_for.clone() {
            WaitingFor::TriggerTargetSelection { target_slots, .. } => {
                let legal = target_slots[0].legal_targets.clone();
                assert!(legal.contains(&TargetRef::Object(b.hydra)));
                assert!(legal.contains(&TargetRef::Object(b.harmonizer)));
                b.runner
                    .act(GameAction::ChooseTarget {
                        target: Some(TargetRef::Object(b.hydra)),
                    })
                    .expect("Harmonizer targets Hydra");
            }
            WaitingFor::OrderTriggers { .. } => break,
            other => panic!("expected target/order prompts, got {other:?}"),
        }
    }
    let second = if first == b.hydra {
        b.harmonizer
    } else {
        b.hydra
    };
    let order = order_to_resolve(&mut b.runner, &[first, second]);
    // A target chosen after ordering is answered by settle.
    let mut answers = Answers::default().target(b.hydra);
    settle(&mut b.runner, &mut answers);
    assert_settled(&b.runner);
    order
}

/// M33 order X: Hydra's trigger first (4 counters), then Harmonizer doubles
/// power 4 -> 8/4. CR 701.10b (doubling power gives +X/+0, X fixed on
/// resolution), CR 701.10e, CR 613.4c; Harmonizer ruling 2025-07-25.
#[test]
fn m33_order_x_hydra_first_is_eight_four() {
    let mut b = m33_board(false);
    play_land(&mut b.runner, b.forest).expect("play Forest");
    m33_order(&mut b, true);
    assert_eq!(plus(&b.runner, b.hydra), 4);
    assert_eq!(pt(&mut b.runner, b.hydra), (8, 4));
}

/// M33 order Y: Harmonizer first (+2/+0 on a 2/2), then counters double to 4:
/// 6/4. Same rules.
#[test]
fn m33_order_y_harmonizer_first_is_six_four() {
    let mut b = m33_board(false);
    play_land(&mut b.runner, b.forest).expect("play Forest");
    m33_order(&mut b, false);
    assert_eq!(plus(&b.runner, b.hydra), 4);
    assert_eq!(pt(&mut b.runner, b.hydra), (6, 4));
}

/// M33(b): a second landfall (Fabled Passage) after order X, Hydra first
/// again: 8 counters (12/8 with the earlier +4), Harmonizer +12: 24/8.
#[test]
fn m33b_second_landfall_hydra_first_is_twenty_four_eight() {
    let mut b = m33_board(true);
    play_land(&mut b.runner, b.forest).expect("play Forest");
    m33_order(&mut b, true);
    assert_eq!(pt(&mut b.runner, b.hydra), (8, 4));
    let fabled = b.fabled.unwrap();
    let idx = fetch_ability(&b.runner, fabled);
    activate(&mut b.runner, fabled, idx);
    let mut answers = Answers::search(FOREST);
    settle(&mut b.runner, &mut answers);
    m33_order(&mut b, true);
    assert_eq!(plus(&b.runner, b.hydra), 8);
    assert_eq!(pt(&mut b.runner, b.hydra), (24, 8));
}

/// M33(c): after the cleanup step Hydra's P/T equals its counters.
/// CR 514.2 (until-end-of-turn effects end in cleanup).
#[test]
fn m33c_after_cleanup_hydra_is_its_counters() {
    let mut b = m33_board(false);
    play_land(&mut b.runner, b.forest).expect("play Forest");
    m33_order(&mut b, true);
    assert_eq!(pt(&mut b.runner, b.hydra), (8, 4));
    advance_to_next_turn(&mut b.runner);
    assert_eq!(b.runner.state().active_player, P1);
    assert_eq!(pt(&mut b.runner, b.hydra), (4, 4));
}

/// Pass priority / steps until the other player's turn has started.
fn advance_to_next_turn(runner: &mut GameRunner) {
    let turn = runner.state().turn_number;
    for _ in 0..200 {
        if runner.state().turn_number > turn {
            return;
        }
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
            other => panic!("unexpected prompt while advancing: {other:?}"),
        }
    }
    panic!("turn did not advance");
}

/// M33(d): Harmonizer cast for warp is exiled at the beginning of the next end
/// step; the doubling that already resolved stays until end of turn.
/// CR 702.185a (warp), CR 611.2a (a resolved effect's duration doesn't depend
/// on its source); Harmonizer ruling 2025-07-25.
#[test]
fn m33d_warped_harmonizer_exiled_at_end_step_effect_stays() {
    let mut s = new_scenario();
    let hydra = add(&mut s, P0, HYDRA, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let harmonizer = add(&mut s, P0, HARMONIZER, Zone::Hand);
    let forest = add(&mut s, P0, FOREST, Zone::Hand);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    library_top_first(&mut s, P1, &[ISLAND; 5]);
    let mut runner = build(s);
    set_counters(&mut runner, hydra, CounterType::Plus1Plus1, 2);

    runner
        .cast(harmonizer)
        .alternative_cast(AlternativeCastDecision::Alternative)
        .resolve();
    settle_all(&mut runner, Answers::default());
    let harm = battlefield_named(&runner, P0, HARMONIZER);
    assert_eq!(harm.len(), 1, "warped Harmonizer on the battlefield");
    let harm = harm[0];
    assert_eq!(
        lands_of(&runner, P0)
            .iter()
            .filter(|l| obj(&runner, **l).tapped)
            .count(),
        3,
        "warp cost {{2}}{{G}}"
    );

    play_land(&mut runner, forest).expect("play Forest");
    let mut b = M33Board {
        runner,
        harmonizer: harm,
        hydra,
        forest,
        fabled: None,
    };
    m33_order(&mut b, true);
    assert_eq!(pt(&mut b.runner, hydra), (8, 4));

    // To the end step: the warp delayed trigger exiles Harmonizer.
    let turn = b.runner.state().turn_number;
    for _ in 0..100 {
        let st = b.runner.state();
        if st.phase == Phase::End
            && st.stack.is_empty()
            && exile_named(&b.runner, HARMONIZER).len() == 1
        {
            break;
        }
        assert_eq!(st.turn_number, turn, "passed the end step");
        match st.waiting_for.clone() {
            WaitingFor::Priority { .. } => {
                b.runner.pass_holding_team().expect("pass");
            }
            WaitingFor::DeclareAttackers { .. } => {
                b.runner
                    .act(GameAction::DeclareAttackers {
                        attacks: vec![],
                        bands: vec![],
                    })
                    .expect("no attacks");
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(exile_named(&b.runner, HARMONIZER).len(), 1);
    assert_eq!(
        pt(&mut b.runner, hydra),
        (8, 4),
        "the +4/+0 lasts until end of turn"
    );
}

// ---------------------------------------------------------------------------
// M34 Sapling Nursery: affinity for Forests and its indestructible ability
// ---------------------------------------------------------------------------

/// Play Temple Garden paying 2 life so it enters untapped; returns the
/// permanent.
fn play_temple_garden_paying_life(runner: &mut GameRunner, card: ObjectId) -> ObjectId {
    play_land(runner, card).expect("play Temple Garden");
    for _ in 0..5 {
        let w = runner.state().waiting_for.clone();
        match w {
            WaitingFor::Priority { .. } => break,
            WaitingFor::OptionalEffectChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalEffect { accept: true })
                    .expect("pay 2 life");
            }
            WaitingFor::ReplacementChoice { .. } => {
                runner
                    .act(GameAction::ChooseReplacement { index: 0 })
                    .expect("pay 2 life");
            }
            other => panic!("Temple Garden prompt {other:?}"),
        }
    }
    let t = battlefield_named(runner, P0, TEMPLE_GARDEN);
    assert_eq!(t.len(), 1);
    assert!(!obj(runner, t[0]).tapped, "paid 2 life: untapped");
    assert_eq!(life(runner, P0), 18);
    t[0]
}

/// A: Forest x4 (`tapped_forests` of them tapped), Temple Garden (untapped),
/// Ba Sing Se (tapped); hand Sapling Nursery.
fn m34a_board(tapped_forests: usize) -> (GameRunner, ObjectId, Vec<ObjectId>) {
    let mut s = new_scenario();
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 4);
    let temple = add(&mut s, P0, TEMPLE_GARDEN, Zone::Hand);
    let ba_sing_se = add(&mut s, P0, BA_SING_SE, Zone::Battlefield);
    let nursery = add(&mut s, P0, NURSERY, Zone::Hand);
    let mut runner = build(s);
    let temple = play_temple_garden_paying_life(&mut runner, temple);
    for (i, f) in forests.iter().enumerate() {
        runner.state_mut().objects.get_mut(f).unwrap().tapped = i < tapped_forests;
    }
    runner
        .state_mut()
        .objects
        .get_mut(&ba_sing_se)
        .unwrap()
        .tapped = true;
    let mut untapped: Vec<ObjectId> = forests[tapped_forests..].to_vec();
    untapped.push(temple);
    (runner, nursery, untapped)
}

/// M34(a): five Forests (Temple Garden counts, Ba Sing Se doesn't): Nursery
/// costs {1}{G}{G}, castable with the three untapped lands.
/// CR 702.41a (affinity), CR 205.3i (Temple Garden has the Forest subtype).
#[test]
fn m34a_nursery_costs_three_with_five_forests() {
    let (mut runner, nursery, untapped) = m34a_board(2);
    assert_eq!(untapped.len(), 3);
    cast(&mut runner, nursery);
    settle_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, nursery), Zone::Battlefield);
    assert!(untapped.iter().all(|l| obj(&runner, *l).tapped));
}

/// M34(a): with one more Forest tapped only two lands are untapped: rejected,
/// nothing changes (also shows Ba Sing Se is not counted: six Forests would
/// make it {G}{G}).
#[test]
fn m34a_nursery_rejected_with_two_untapped_lands() {
    let (mut runner, nursery, untapped) = m34a_board(3);
    assert_eq!(untapped.len(), 2);
    assert!(!can_cast_object_now(runner.state(), P0, nursery));
    let action = cast_action(&runner, nursery);
    let result = runner.act(action);
    assert!(result.is_err(), "got {:?}", runner.state().waiting_for);
    assert_eq!(zone(&runner, nursery), Zone::Hand);
    assert!(untapped.iter().all(|l| !obj(&runner, *l).tapped));
}

/// M34(a): an earthbent Forest is still a Forest (and still counts).
/// Ba Sing Se earthbend ruling 2025-10-02 (keeps its types).
#[test]
fn m34a_earthbent_forest_still_counts_for_affinity() {
    let mut s = new_scenario();
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 4);
    let temple = add(&mut s, P0, TEMPLE_GARDEN, Zone::Hand);
    let ba_sing_se = add(&mut s, P0, BA_SING_SE, Zone::Battlefield);
    add_n(&mut s, P0, PLAINS, Zone::Battlefield, 3);
    let nursery = add(&mut s, P0, NURSERY, Zone::Hand);
    let mut runner = build(s);
    let temple = play_temple_garden_paying_life(&mut runner, temple);
    // Earthbend Forest #1, paying {2}{G} with the Plains and Temple Garden or
    // Forests as auto payment chooses.
    let eb = earthbend_ability(&runner, ba_sing_se);
    activate(&mut runner, ba_sing_se, eb);
    settle_all(&mut runner, Answers::default().target(forests[0]));
    assert!(is_creature(&runner, forests[0]));
    assert!(obj(&runner, forests[0])
        .card_types
        .subtypes
        .iter()
        .any(|s| s == FOREST));
    // Untap A's lands (setup: a later turn), then tap two Forests so exactly
    // three lands are untapped: castable only if the cost is {1}{G}{G}.
    untap_all(&mut runner, P0);
    for id in lands_of(&runner, P0) {
        let o = runner.state_mut().objects.get_mut(&id).unwrap();
        o.tapped = !(id == forests[0] || id == forests[1] || id == temple);
    }
    cast(&mut runner, nursery);
    settle_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, nursery), Zone::Battlefield);
}

struct M34Board {
    runner: GameRunner,
    nursery: ObjectId,
    elves: ObjectId,
    bent: ObjectId,
    treefolk: Vec<ObjectId>,
}

/// A: Sapling Nursery, two Treefolk tokens (made by Nursery's own landfall),
/// Llanowar Elves, Forest x3 with one earthbent (Ba Sing Se). Then B's turn.
fn m34_sweeper_board(p1_cards: &[(&str, Zone)]) -> M34Board {
    let mut s = new_scenario();
    let nursery = add(&mut s, P0, NURSERY, Zone::Battlefield);
    let elves = add(&mut s, P0, ELVES, Zone::Battlefield);
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let ba_sing_se = add(&mut s, P0, BA_SING_SE, Zone::Battlefield);
    let fabled = add(&mut s, P0, FABLED, Zone::Battlefield);
    let forest_in_hand = add(&mut s, P0, FOREST, Zone::Hand);
    library_top_first(&mut s, P0, &[PLAINS; 5]);
    for (name, z) in p1_cards {
        add(&mut s, P1, name, *z);
    }
    library_top_first(&mut s, P1, &[ISLAND; 5]);
    let mut runner = build(s);

    // Two landfalls make two Treefolk.
    play_land(&mut runner, forest_in_hand).expect("play Forest");
    settle_all(&mut runner, Answers::default());
    let idx = fetch_ability(&runner, fabled);
    activate(&mut runner, fabled, idx);
    settle_all(&mut runner, Answers::search(PLAINS));
    let treefolk = treefolk_tokens(&runner, P0);
    assert_eq!(treefolk.len(), 2);
    // Earthbend Forest #1.
    let eb = earthbend_ability(&runner, ba_sing_se);
    activate(&mut runner, ba_sing_se, eb);
    settle_all(&mut runner, Answers::default().target(forests[0]));
    assert!(is_creature(&runner, forests[0]));
    give_turn_to(&mut runner, P1);
    // Setup: A's lands are untapped (spare mana for Nursery's ability).
    untap_all(&mut runner, P0);
    M34Board {
        runner,
        nursery,
        elves,
        bent: forests[0],
        treefolk,
    }
}

fn nursery_ability(runner: &GameRunner, nursery: ObjectId) -> usize {
    ability_index(runner, nursery, "Indestructible")
}

/// B casts `sweeper` (with `x`), passes; A responds with Nursery's ability,
/// which waits on the stack above the sweeper.
fn m34_cast_sweeper_and_respond(b: &mut M34Board, sweeper: ObjectId, x: Option<u32>) {
    match x {
        Some(x) => {
            b.runner.cast(sweeper).x(x).commit();
        }
        None => {
            b.runner.cast(sweeper).commit();
        }
    }
    b.runner.act(GameAction::PassPriority).expect("B passes");
    assert_eq!(
        b.runner.state().waiting_for,
        WaitingFor::Priority { player: P0 }
    );
    let idx = nursery_ability(&b.runner, b.nursery);
    activate(&mut b.runner, b.nursery, idx);
}

/// B casts `sweeper`, A responds with Nursery's ability, and both resolve.
fn m34_sweep_with_response(b: &mut M34Board, sweeper: ObjectId, x: Option<u32>) {
    m34_cast_sweeper_and_respond(b, sweeper, x);
    settle_all(&mut b.runner, Answers::default());
}

/// M34(b): Day of Judgment with Nursery's response: Elves die; both Treefolk
/// and the earthbent Forest survive; Nursery is in exile.
/// CR 702.12b (indestructible), CR 611.2c (affected set fixed on resolution).
#[test]
fn m34b_nursery_saves_treefolk_and_earthbent_forest_from_day_of_judgment() {
    let mut b = m34_sweeper_board(&[
        (DAY_OF_JUDGMENT, Zone::Hand),
        (PLAINS, Zone::Battlefield),
        (PLAINS, Zone::Battlefield),
        (PLAINS, Zone::Battlefield),
        (PLAINS, Zone::Battlefield),
    ]);
    let doj = hand(&b.runner, P1)[0];
    m34_sweep_with_response(&mut b, doj, None);
    assert_eq!(zone(&b.runner, b.elves), Zone::Graveyard);
    for t in &b.treefolk {
        assert!(
            b.runner.state().battlefield.contains(t),
            "Treefolk survives"
        );
    }
    assert_eq!(zone(&b.runner, b.bent), Zone::Battlefield);
    assert!(
        is_creature(&b.runner, b.bent),
        "still the earthbent creature"
    );
    assert_eq!(exile_named(&b.runner, NURSERY).len(), 1);
}

/// M34(c): Day of Black Sun X=1 with Nursery's response: the creatures with
/// mana value 1 or less lose all abilities, including the indestructible
/// just granted (later timestamp), and are destroyed; the earthbent Forest
/// returns tapped (the delayed trigger is not an ability of the land).
/// CR 613.1f + CR 613.7 (timestamps in layer 6), CR 701.66a.
#[test]
fn m34c_day_of_black_sun_overrides_nursery_and_the_forest_returns() {
    let mut b = m34_sweeper_board(&[
        (DAY_OF_BLACK_SUN, Zone::Hand),
        (SWAMP, Zone::Battlefield),
        (SWAMP, Zone::Battlefield),
        (SWAMP, Zone::Battlefield),
    ]);
    let dobs = hand(&b.runner, P1)[0];
    m34_cast_sweeper_and_respond(&mut b, dobs, Some(1));
    assert!(
        !obj(&b.runner, b.bent).tapped,
        "reach: Nursery's {{1}}{{G}} was paid with other lands, so the earthbent \
         Forest is untapped when it is destroyed"
    );
    settle_all(&mut b.runner, Answers::default());
    assert_eq!(zone(&b.runner, b.elves), Zone::Graveyard);
    assert!(
        treefolk_tokens(&b.runner, P0).is_empty(),
        "tokens destroyed (and Nursery, now in exile, makes no new Treefolk)"
    );
    assert_returned_plain_forest(&b.runner, b.bent);
    assert_eq!(
        battlefield_named(&b.runner, P0, FOREST).len(),
        4,
        "Forest x4: the earthbent Forest is back with the other three"
    );
    assert_eq!(exile_named(&b.runner, NURSERY).len(), 1);
}

/// M34(d): permanents that arrive after Nursery's ability resolved don't get
/// indestructible: a Treefolk made later by a second Nursery, and a Forest
/// played later. CR 611.2c.
#[test]
fn m34d_later_treefolk_and_forest_are_not_indestructible() {
    let mut s = new_scenario();
    let nursery_a = add(&mut s, P0, NURSERY, Zone::Battlefield);
    add(&mut s, P0, NURSERY, Zone::Battlefield);
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let new_forest = add(&mut s, P0, FOREST, Zone::Hand);
    let mut runner = build(s);
    let idx = nursery_ability(&runner, nursery_a);
    activate(&mut runner, nursery_a, idx);
    settle_all(&mut runner, Answers::default());
    refresh(&mut runner);
    assert!(
        forests
            .iter()
            .all(|f| has_keyword(&runner, *f, Keyword::Indestructible)),
        "reach guard: the Forests there at resolution are indestructible"
    );
    play_land(&mut runner, new_forest).expect("play Forest");
    settle_all(&mut runner, Answers::default());
    refresh(&mut runner);
    let tf = treefolk_tokens(&runner, P0);
    assert_eq!(tf.len(), 1);
    assert!(!has_keyword(&runner, tf[0], Keyword::Indestructible));
    assert!(!has_keyword(&runner, new_forest, Keyword::Indestructible));
}

// ---------------------------------------------------------------------------
// M35 Petrified Hamlet naming a fetch land
// ---------------------------------------------------------------------------

/// M35 main: B plays Petrified Hamlet naming Fabled Passage: A's Passage
/// can't be sacrificed for its ability but can tap for {C}.
/// Hamlet text; CR 605.1a; rulings 2026-03-20.
#[test]
fn m35_hamlet_naming_fabled_passage_stops_its_ability() {
    let mut s = new_scenario();
    let fabled = add(&mut s, P0, FABLED, Zone::Battlefield);
    let elven = add(&mut s, P0, ELVEN, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    let hamlet = add(&mut s, P1, HAMLET, Zone::Hand);
    let mut runner = build(s);
    load_card_names(&mut runner);
    give_turn_to(&mut runner, P1);
    play_land(&mut runner, hamlet).expect("B plays Hamlet");
    let mut answers = Answers {
        name: Some(FABLED),
        ..Default::default()
    }
    .any_order();
    settle(&mut runner, &mut answers);
    assert_settled(&runner);
    let state = runner.state_mut();
    state.priority_player = P0;
    state.waiting_for = WaitingFor::Priority { player: P0 };
    let idx = fetch_ability(&runner, fabled);
    let result = runner.act(GameAction::ActivateAbility {
        source_id: fabled,
        ability_index: idx,
        payment_mode: CastPaymentMode::Auto,
    });
    assert!(
        result.is_err(),
        "Fabled Passage's ability can't be activated"
    );
    assert_eq!(zone(&runner, fabled), Zone::Battlefield);
    // Hamlet gives it "{T}: Add {C}" (a mana ability, so not stopped): A taps
    // Passage for {C} and keeps it on the battlefield.
    let rows = land_mana_rows(&runner, fabled);
    let colorless = rows
        .iter()
        .find(|s| s.mana_type == ManaType::Colorless)
        .cloned()
        .unwrap_or_else(|| panic!("Fabled Passage offers {{T}}: Add {{C}}: {rows:?}"));
    runner
        .act(GameAction::TapLandForMana {
            selection: colorless,
        })
        .expect("tap Fabled Passage for {C}");
    assert!(obj(&runner, fabled).tapped);
    assert_eq!(zone(&runner, fabled), Zone::Battlefield);
    assert_eq!(
        pool_count(&runner, P0, ManaType::Colorless),
        1,
        "A has {{C}}"
    );
    // Elven Passage is unaffected.
    let idx = fetch_ability(&runner, elven);
    activate(&mut runner, elven, idx);
}

/// M35(c): naming Ba Sing Se stops the earthbend ability, not its mana
/// ability: "{T}: Add {G}" stays legal and it also has Hamlet's "{T}: Add {C}".
/// Hamlet rulings 2026-03-20.
#[test]
fn m35c_hamlet_naming_ba_sing_se_stops_earthbend() {
    let mut s = new_scenario();
    let ba_sing_se = add(&mut s, P0, BA_SING_SE, Zone::Battlefield);
    let forests = add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let hamlet = add(&mut s, P1, HAMLET, Zone::Hand);
    let mut runner = build(s);
    load_card_names(&mut runner);
    give_turn_to(&mut runner, P1);
    play_land(&mut runner, hamlet).expect("B plays Hamlet");
    let mut answers = Answers {
        name: Some(BA_SING_SE),
        ..Default::default()
    }
    .any_order();
    settle(&mut runner, &mut answers);
    give_turn_to(&mut runner, P0);
    let eb = earthbend_ability(&runner, ba_sing_se);
    let result = runner.act(GameAction::ActivateAbility {
        source_id: ba_sing_se,
        ability_index: eb,
        payment_mode: CastPaymentMode::Auto,
    });
    assert!(result.is_err());
    assert!(forests.iter().all(|f| !obj(&runner, *f).tapped));
    // Plan M35(c): "{T}: Add {G}" stays legal and Ba Sing Se also has the
    // granted "{T}: Add {C}"; A taps it for {G}.
    let rows = land_mana_rows(&runner, ba_sing_se);
    let colors: Vec<ManaType> = rows.iter().map(|s| s.mana_type).collect();
    assert!(
        colors.contains(&ManaType::Green),
        "{{T}}: Add {{G}} is still offered: {colors:?}"
    );
    assert!(
        colors.contains(&ManaType::Colorless),
        "Ba Sing Se has {{T}}: Add {{C}}: {colors:?}"
    );
    let green = rows
        .into_iter()
        .find(|s| s.mana_type == ManaType::Green)
        .expect("green row");
    runner
        .act(GameAction::TapLandForMana { selection: green })
        .expect("tap Ba Sing Se for {G}");
    assert!(obj(&runner, ba_sing_se).tapped);
    assert_eq!(pool_count(&runner, P0, ManaType::Green), 1, "A has {{G}}");
}

// ---------------------------------------------------------------------------
// M48 Carnivorous Cultivator: prepared, Enroot, Icetill
// ---------------------------------------------------------------------------

fn enroot_copies(runner: &GameRunner, cultivator: ObjectId) -> Vec<ObjectId> {
    runner
        .state()
        .objects
        .values()
        .filter(|o| o.prepared_copy_source == Some(cultivator))
        .map(|o| o.id)
        .collect()
}

fn is_prepared(runner: &GameRunner, id: ObjectId) -> bool {
    obj(runner, id).prepared.is_some()
}

/// Cast Cultivator from hand and return the permanent.
fn cast_cultivator(runner: &mut GameRunner, card: ObjectId) -> ObjectId {
    cast(runner, card);
    settle_all(runner, Answers::default());
    let c = battlefield_named(runner, P0, CULTIVATOR);
    assert_eq!(c.len(), 1);
    c[0]
}

/// M48 main: Cultivator enters prepared (a copy of Enroot in exile); casting
/// Enroot unprepares it; Enroot puts Fabled Passage into the graveyard and
/// its copy ceases to exist; Passage is played from the graveyard (Icetill)
/// and Icetill's landfall mills a card.
/// CR 722.3a (enters prepared) + CR 722.3c (copy in exile; unprepared as it is cast), CR 305.2 + Icetill text.
#[test]
fn m48_cultivator_enroot_then_play_passage_from_the_graveyard() {
    let mut s = new_scenario();
    add(&mut s, P0, ICETILL, Zone::Battlefield);
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let card = add(&mut s, P0, CULTIVATOR, Zone::Hand);
    add(&mut s, P0, FABLED, Zone::Library);
    library_top_first(&mut s, P0, &[FOREST; 10]);
    let mut runner = build(s);

    let cultivator = cast_cultivator(&mut runner, card);
    assert!(is_prepared(&runner, cultivator), "enters prepared");
    let copies = enroot_copies(&runner, cultivator);
    assert_eq!(copies.len(), 1, "a copy of Enroot in exile");
    assert!(runner.state().exile.contains(&copies[0]));

    runner
        .act(GameAction::CastPreparedCopy { source: cultivator })
        .expect("cast Enroot");
    // Finish casting (payment) up to the spell on the stack.
    assert!(!runner.state().stack.is_empty(), "Enroot is on the stack");
    assert!(
        !is_prepared(&runner, cultivator),
        "unprepared as Enroot is cast"
    );
    settle_all(&mut runner, Answers::search(FABLED));
    assert!(enroot_copies(&runner, cultivator).is_empty());
    assert!(
        !runner.state().objects.contains_key(&copies[0]) || zone(&runner, copies[0]) != Zone::Exile
    );
    let gy = graveyard_named(&runner, P0, FABLED);
    assert_eq!(gy.len(), 1, "Enroot put Passage into the graveyard");
    let milled_before = runner.state().graveyard_of(P0).len();
    play_land(&mut runner, gy[0]).expect("play Passage from the graveyard");
    settle_all(&mut runner, Answers::default());
    assert_eq!(battlefield_named(&runner, P0, FABLED).len(), 1);
    assert_eq!(
        runner.state().graveyard_of(P0).len(),
        milled_before,
        "Passage left the graveyard, one card milled into it"
    );
    assert!(graveyard_named(&runner, P0, FOREST).len() == 1);
}

fn m48_enroot_on_stack(p1: &[(&str, Zone)]) -> (GameRunner, ObjectId, ObjectId) {
    let mut s = new_scenario();
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 3);
    let card = add(&mut s, P0, CULTIVATOR, Zone::Hand);
    library_top_first(&mut s, P0, &[FABLED, FOREST, FOREST]);
    for (name, z) in p1 {
        add(&mut s, P1, name, *z);
    }
    let mut runner = build(s);
    let cultivator = cast_cultivator(&mut runner, card);
    runner
        .act(GameAction::CastPreparedCopy { source: cultivator })
        .expect("cast Enroot");
    let enroot = runner.state().stack.last().expect("Enroot on the stack").id;
    runner.act(GameAction::PassPriority).expect("A passes");
    assert_eq!(
        runner.state().waiting_for,
        WaitingFor::Priority { player: P1 }
    );
    (runner, cultivator, enroot)
}

/// M48(b): Enroot is a green sorcery with mana value 1: Spell Snare can't
/// target it; Negate can, and if Enroot is countered Cultivator stays
/// unprepared. CR 202.3, CR 722.3c (unprepared once cast, even if countered), CR 701.6a (counter).
#[test]
fn m48b_spell_snare_cannot_target_enroot_negate_counters_it() {
    let (mut runner, cultivator, enroot) = m48_enroot_on_stack(&[
        (SPELL_SNARE, Zone::Hand),
        (NEGATE, Zone::Hand),
        (ISLAND, Zone::Battlefield),
        (ISLAND, Zone::Battlefield),
        (ISLAND, Zone::Battlefield),
    ]);
    let snare = hand(&runner, P1)
        .into_iter()
        .find(|h| obj(&runner, *h).name == SPELL_SNARE)
        .unwrap();
    let negate = hand(&runner, P1)
        .into_iter()
        .find(|h| obj(&runner, *h).name == NEGATE)
        .unwrap();
    assert!(
        !can_cast_object_now(runner.state(), P1, snare),
        "Spell Snare has no legal target (Enroot is MV 1)"
    );
    let action = cast_action(&runner, snare);
    let res = runner.act(action);
    if res.is_ok() {
        let legal = legal_object_targets(&runner);
        panic!("Spell Snare cast was accepted; legal targets {legal:?}");
    }
    assert_eq!(zone(&runner, snare), Zone::Hand);

    runner.cast(negate).target_object(enroot).commit();
    settle_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, negate), Zone::Graveyard);
    assert!(
        graveyard_named(&runner, P0, FABLED).is_empty(),
        "Enroot countered"
    );
    assert!(!is_prepared(&runner, cultivator));
    assert!(enroot_copies(&runner, cultivator).is_empty());
}

/// M48(b): Flashfreeze (red or green spell) counters Enroot. CR 105.2.
#[test]
fn m48b_flashfreeze_counters_enroot() {
    let (mut runner, cultivator, enroot) = m48_enroot_on_stack(&[
        (FLASHFREEZE, Zone::Hand),
        (ISLAND, Zone::Battlefield),
        (ISLAND, Zone::Battlefield),
    ]);
    let ff = hand(&runner, P1)[0];
    runner.cast(ff).target_object(enroot).commit();
    settle_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, ff), Zone::Graveyard);
    assert!(graveyard_named(&runner, P0, FABLED).is_empty());
    assert!(!is_prepared(&runner, cultivator));
}

/// M48(c): Enroot can't be cast again while Cultivator isn't prepared.
/// CR 722.3c (the copy exists only while prepared).
#[test]
fn m48c_enroot_cannot_be_cast_again() {
    let mut s = new_scenario();
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 4);
    let card = add(&mut s, P0, CULTIVATOR, Zone::Hand);
    library_top_first(&mut s, P0, &[FABLED, FOREST, FOREST]);
    let mut runner = build(s);
    let cultivator = cast_cultivator(&mut runner, card);
    runner
        .act(GameAction::CastPreparedCopy { source: cultivator })
        .expect("cast Enroot");
    settle_all(&mut runner, Answers::search(FABLED));
    let res = runner.act(GameAction::CastPreparedCopy { source: cultivator });
    assert!(res.is_err(), "not prepared: no Enroot");
    assert!(runner.state().stack.is_empty());
}

/// M48(d): Cultivator's combat damage trigger returns a land card from A's
/// graveyard to A's hand. CR 510.3a / CR 603.2.
#[test]
fn m48d_combat_damage_returns_a_land_card() {
    let mut s = new_scenario();
    let cultivator = add(&mut s, P0, CULTIVATOR, Zone::Battlefield);
    let gy_forest = add(&mut s, P0, FOREST, Zone::Graveyard);
    library_top_first(&mut s, P1, &[ISLAND; 3]);
    let mut runner = build(s);
    runner.advance_to_combat();
    runner
        .declare_attackers(&[(cultivator, AttackTarget::Player(P1))])
        .expect("attack");
    for _ in 0..30 {
        match runner.state().waiting_for.clone() {
            WaitingFor::DeclareBlockers { .. } => {
                runner
                    .act(GameAction::DeclareBlockers {
                        assignments: vec![],
                    })
                    .expect("no blocks");
            }
            WaitingFor::TriggerTargetSelection { .. } => {
                runner
                    .act(GameAction::ChooseTarget {
                        target: Some(TargetRef::Object(gy_forest)),
                    })
                    .expect("target Forest card");
            }
            WaitingFor::Priority { .. } => {
                if zone(&runner, gy_forest) == Zone::Hand {
                    break;
                }
                runner.act(GameAction::PassPriority).expect("pass");
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(life(&runner, P1), 18);
    assert_eq!(zone(&runner, gy_forest), Zone::Hand);
}

/// M48(e): with Doorkeeper Thrull on the battlefield Cultivator still enters
/// prepared ("enters prepared" is not a triggered ability). CR 722.3a.
#[test]
fn m48e_doorkeeper_thrull_does_not_stop_entering_prepared() {
    let mut s = new_scenario();
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    let card = add(&mut s, P0, CULTIVATOR, Zone::Hand);
    add(&mut s, P1, DOORKEEPER, Zone::Battlefield);
    let mut runner = build(s);
    let cultivator = cast_cultivator(&mut runner, card);
    assert!(is_prepared(&runner, cultivator));
    assert_eq!(enroot_copies(&runner, cultivator).len(), 1);
}

/// M48(f): Cultivator leaves the battlefield while prepared: the copy of
/// Enroot in exile ceases to exist. CR 722.3c.
#[test]
fn m48f_cultivator_dies_and_the_enroot_copy_ceases_to_exist() {
    let mut s = new_scenario();
    add_n(&mut s, P0, FOREST, Zone::Battlefield, 2);
    let card = add(&mut s, P0, CULTIVATOR, Zone::Hand);
    let hex = add(&mut s, P1, REQUITING_HEX, Zone::Hand);
    add(&mut s, P1, SWAMP, Zone::Battlefield);
    let mut runner = build(s);
    let cultivator = cast_cultivator(&mut runner, card);
    let copies = enroot_copies(&runner, cultivator);
    assert_eq!(copies.len(), 1);
    give_turn_to(&mut runner, P1);
    runner.cast(hex).target_object(cultivator).commit();
    settle_all(&mut runner, Answers::default());
    assert_ne!(zone(&runner, cultivator), Zone::Battlefield);
    assert!(
        !runner.state().exile.contains(&copies[0]),
        "the Enroot copy ceased to exist"
    );
}

/// M48(g): Elven Passage can behold Carnivorous Cultivator (an Elf): the
/// fetched land is untapped. Elven Passage text; CR 701.4a.
#[test]
fn m48g_elven_passage_beholds_the_cultivator() {
    let mut s = new_scenario();
    let cultivator = add(&mut s, P0, CULTIVATOR, Zone::Battlefield);
    let elven = add(&mut s, P0, ELVEN, Zone::Battlefield);
    add(&mut s, P0, FOREST, Zone::Battlefield);
    library_top_first(&mut s, P0, &[FOREST; 5]);
    let mut runner = build(s);
    let idx = fetch_ability(&runner, elven);
    activate(&mut runner, elven, idx);
    let mut answers = Answers::search(FOREST).optional(true).any_order();
    answers.behold = Some(cultivator);
    settle(&mut runner, &mut answers);
    assert_settled(&runner);
    let forests = battlefield_named(&runner, P0, FOREST);
    assert_eq!(forests.len(), 2);
    assert!(
        forests.iter().all(|f| !obj(&runner, *f).tapped),
        "beheld an Elf"
    );
    assert_eq!(life(&runner, P0), 19);
}

/// M34(c) control: Day of Black Sun X=1 without Nursery's response destroys
/// the Elves, both Treefolk and the earthbent Forest (which returns). Nursery
/// stays on the battlefield here, so the returned Forest's landfall makes one
/// new Treefolk. Day of Black Sun text ("Destroy those creatures"), CR 701.8a;
/// CR 701.66a (the earthbent land returns); CR 111.7 (destroyed tokens cease
/// to exist).
#[test]
fn m34c_control_day_of_black_sun_without_response_destroys_them() {
    let mut b = m34_sweeper_board(&[
        (DAY_OF_BLACK_SUN, Zone::Hand),
        (SWAMP, Zone::Battlefield),
        (SWAMP, Zone::Battlefield),
        (SWAMP, Zone::Battlefield),
    ]);
    let dobs = hand(&b.runner, P1)[0];
    assert!(
        !obj(&b.runner, b.bent).tapped,
        "reach: untapped before it dies"
    );
    b.runner.cast(dobs).x(1).commit();
    settle_all(&mut b.runner, Answers::default());
    assert_eq!(zone(&b.runner, dobs), Zone::Graveyard);
    assert_eq!(zone(&b.runner, b.elves), Zone::Graveyard);
    let treefolk_now = treefolk_tokens(&b.runner, P0);
    assert!(
        b.treefolk.iter().all(|t| !treefolk_now.contains(t)),
        "both original Treefolk were destroyed"
    );
    assert_eq!(
        treefolk_now.len(),
        1,
        "the returned Forest's landfall made one new Treefolk"
    );
    assert_returned_plain_forest(&b.runner, b.bent);
    assert_eq!(battlefield_named(&b.runner, P0, FOREST).len(), 4);
}
