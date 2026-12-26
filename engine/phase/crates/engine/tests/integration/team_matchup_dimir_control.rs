//! Team matchup interaction tests, batch 2: Dimir Control copies and evoke,
//! counterspell windows, restricted mana (plan items M19-M23, M27-M29, M45, M46).
//! Every card is the real parsed card from the card export.

use engine::ai_support::legal_actions_full;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::{is_mana_ability, Effect, ManaProduction, TargetRef};
use engine::types::actions::{AlternativeCastDecision, GameAction};
use engine::types::game_state::{CastPaymentMode, ManaChoice, StackEntryKind, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaSourceSelection, ManaType};
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn mana_options(runner: &GameRunner, source: ObjectId) -> Vec<ManaSourceSelection> {
    let (_, _, grouped) = legal_actions_full(runner.state());
    grouped
        .get(&source)
        .into_iter()
        .flatten()
        .filter_map(|a| match a {
            GameAction::TapLandForMana { selection }
            | GameAction::ActivateManaSource { selection } => Some(selection.clone()),
            _ => None,
        })
        .collect()
}

/// Put a real card onto the battlefield as a permanent that was already there
/// (setup only). Used for cards whose as-enters choice `add_real_card` cannot
/// abandon (Watery Grave's "you may pay 2 life"): it simply starts untapped.
/// The card is added to hand by `add_real_card` and moved here after `build()`.
fn hand_to_battlefield(runner: &mut GameRunner, id: ObjectId) -> ObjectId {
    let player = runner.state().objects[&id].owner;
    let state = runner.state_mut();
    engine::game::zones::remove_from_zone(state, id, Zone::Hand, player);
    engine::game::zones::add_to_zone(state, id, Zone::Battlefield, player);
    let turn = state.turn_number.saturating_sub(1);
    let obj = state.objects.get_mut(&id).unwrap();
    obj.zone = Zone::Battlefield;
    obj.tapped = false;
    obj.summoning_sick = false;
    obj.entered_battlefield_turn = Some(turn);
    engine::game::trigger_index::reindex_object_triggers(state, id);
    id
}

/// The mana-ability action the engine offers right now for `source` that
/// produces `mana`, restricted (`Some(true)`), unrestricted (`Some(false)`) or either.
fn mana_action(
    runner: &GameRunner,
    source: ObjectId,
    mana: ManaType,
    restricted: Option<bool>,
) -> Option<GameAction> {
    let (_, _, grouped) = legal_actions_full(runner.state());
    grouped
        .get(&source)
        .into_iter()
        .flatten()
        .find(|a| match a {
            GameAction::TapLandForMana { selection }
            | GameAction::ActivateManaSource { selection } => {
                selection.mana_type == mana
                    && restricted.is_none_or(|r| r == !selection.restrictions.is_empty())
            }
            _ => false,
        })
        .cloned()
}

/// Non-land mana sources (Tablet of Discovery) are offered as plain
/// `ActivateAbility` actions while paying. Pick the one whose mana ability
/// produces `mana` with (or without) a spending restriction. Reads the typed
/// ability (`Effect::Mana`), so a change to the ability's shape breaks the
/// build instead of turning every lookup into "no mana action offered".
fn mana_ability_activation(
    runner: &GameRunner,
    source: ObjectId,
    mana: ManaType,
    restricted: Option<bool>,
) -> Option<GameAction> {
    let (_, _, grouped) = legal_actions_full(runner.state());
    let obj = &runner.state().objects[&source];
    grouped
        .get(&source)
        .into_iter()
        .flatten()
        .find(|a| match a {
            GameAction::ActivateAbility { ability_index, .. } => {
                let ability = &obj.abilities[*ability_index];
                let Effect::Mana {
                    produced,
                    restrictions,
                    ..
                } = ability.effect.as_ref()
                else {
                    return false;
                };
                is_mana_ability(ability)
                    && produces(produced, mana)
                    && restricted.is_none_or(|r| r == !restrictions.is_empty())
            }
            _ => false,
        })
        .cloned()
}

/// Whether a mana ability's production includes `mana`.
fn produces(produced: &ManaProduction, mana: ManaType) -> bool {
    match produced {
        ManaProduction::Fixed { colors, .. }
        | ManaProduction::AnyOneColor {
            color_options: colors,
            ..
        } => colors.iter().any(|c| ManaType::from(*c) == mana),
        ManaProduction::Colorless { .. } => mana == ManaType::Colorless,
        _ => false,
    }
}

/// Activate one mana ability of `source` for `mana` (answering a colour prompt if one comes).
fn tap(
    runner: &mut GameRunner,
    source: ObjectId,
    mana: ManaType,
    restricted: Option<bool>,
) -> Result<(), String> {
    let action = mana_action(runner, source, mana, restricted)
        .or_else(|| mana_ability_activation(runner, source, mana, restricted))
        .ok_or_else(|| {
        format!(
            "no mana action offered for {} producing {mana:?} (restricted {restricted:?}); offered: {:?}",
            runner.state().objects[&source].name,
            mana_options(runner, source)
        )
    })?;
    runner.act(action).map_err(|e| format!("{e:?}"))?;
    if matches!(
        runner.state().waiting_for,
        WaitingFor::ChooseManaColor { .. }
    ) {
        runner
            .act(GameAction::ChooseManaColor {
                choice: ManaChoice::SingleColor(mana),
                count: 1,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

/// How a test wants a spell cast.
#[derive(Default, Clone)]
struct Cast {
    alternative: Option<AlternativeCastDecision>,
    /// Pick the casting-variant option whose debug text contains this (e.g. "Warp").
    variant: Option<&'static str>,
    modes: Option<Vec<usize>>,
    x: Option<u32>,
    /// Answers to optional additional costs (kicker, blight, teamwork...), in order.
    optional_costs: Vec<bool>,
    /// Objects to pick at `PayCost` prompts (teamwork creatures, blight creature).
    cost_objects: Vec<ObjectId>,
    targets: Vec<TargetRef>,
    /// Manual payment: (source, mana, restricted?) activated in order, then finalize.
    /// Empty = automatic payment.
    pay: Vec<(ObjectId, ManaType, Option<bool>)>,
}

/// Cast `spell` through the real pipeline, answering the casting prompts from
/// `how`. Returns Err with the engine's message if any step is refused.
fn cast(runner: &mut GameRunner, spell: ObjectId, how: Cast) -> Result<(), String> {
    let payment_mode = if how.pay.is_empty() {
        CastPaymentMode::Auto
    } else {
        CastPaymentMode::Manual
    };
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode,
        })
        .map_err(|e| format!("{e:?}"))?;
    let mut targets = how.targets.clone();
    let mut optional = how.optional_costs.clone();
    let mut paid = false;
    for _ in 0..40 {
        let waiting = runner.state().waiting_for.clone();
        let result = match &waiting {
            WaitingFor::Priority { .. } => return Ok(()),
            WaitingFor::AlternativeCastChoice { .. } => {
                runner.act(GameAction::ChooseAlternativeCast {
                    choice: how.alternative.expect("alternative cast choice asked"),
                })
            }
            WaitingFor::CastingVariantChoice { options, .. } => {
                let needle = how.variant.unwrap_or("Normal");
                let index = options
                    .iter()
                    .position(|o| format!("{:?}", o.variant).contains(needle))
                    .ok_or_else(|| format!("no casting variant {needle} in {options:?}"))?;
                runner.act(GameAction::ChooseCastingVariant { index })
            }
            WaitingFor::ModeChoice { .. } => runner.act(GameAction::SelectModes {
                indices: how.modes.clone().expect("modes asked"),
            }),
            WaitingFor::ChooseXValue { .. } => runner.act(GameAction::ChooseX {
                value: how.x.expect("X asked"),
            }),
            WaitingFor::OptionalCostChoice { .. } => {
                let accept = if optional.is_empty() {
                    false
                } else {
                    optional.remove(0)
                };
                runner.act(GameAction::DecideOptionalCost {
                    index: if accept { 0 } else { 1 },
                })
            }
            WaitingFor::PayCost { choices, count, .. } => {
                let cards: Vec<ObjectId> = how
                    .cost_objects
                    .iter()
                    .copied()
                    .filter(|c| choices.contains(c))
                    .take(*count)
                    .collect();
                runner.act(GameAction::SelectCards { cards })
            }
            WaitingFor::BlightChoice { creatures, .. } => {
                let cards: Vec<ObjectId> = how
                    .cost_objects
                    .iter()
                    .copied()
                    .filter(|c| creatures.contains(c))
                    .take(1)
                    .collect();
                runner.act(GameAction::SelectCards { cards })
            }
            WaitingFor::TargetSelection { .. } | WaitingFor::TriggerTargetSelection { .. } => {
                let target = if targets.is_empty() {
                    None
                } else {
                    Some(targets.remove(0))
                };
                runner.act(GameAction::ChooseTarget { target })
            }
            WaitingFor::ManaPayment { .. } if !paid => {
                paid = true;
                for (source, mana, restricted) in &how.pay {
                    tap(runner, *source, *mana, *restricted)?;
                }
                runner.act(GameAction::PassPriority)
            }
            other => return Err(format!("cast stopped at {other:?}")),
        };
        result.map_err(|e| format!("{e:?} at {waiting:?}"))?;
    }
    Err("cast did not reach priority".into())
}

/// Pass priority until a prompt other than priority appears, or the stack is empty.
fn settle(runner: &mut GameRunner) -> WaitingFor {
    for _ in 0..100 {
        let w = runner.state().waiting_for.clone();
        match w {
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.act(GameAction::PassPriority).expect("pass priority");
            }
            other => return other,
        }
    }
    panic!("stack never settled");
}

/// At an "unless pays" prompt, answer "pay" when the payer can't pay with the
/// mana it may spend on the cost. Two engine answers are acceptable: refusing
/// the action (Err, prompt still open; the payer then declines) or taking the
/// "pay" as not paying (Ok, prompt closed). Phase does the second: the
/// payment fails inside the resolution and the unless effect happens. The
/// callers check the strict outcome: no mana spent, no life paid, the effect
/// happens.
fn answer_pay_to_unpayable_unless(runner: &mut GameRunner) {
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::UnlessPayment { .. }),
        "{:?}",
        runner.state().waiting_for
    );
    let attempt = runner.act(GameAction::PayUnlessCost { pay: true });
    if matches!(runner.state().waiting_for, WaitingFor::UnlessPayment { .. }) {
        assert!(attempt.is_err(), "an accepted payment closes the prompt");
        runner
            .act(GameAction::PayUnlessCost { pay: false })
            .expect("decline");
    } else {
        assert!(attempt.is_ok(), "{attempt:?}");
    }
}

/// Answers for the prompts that come up while the stack resolves.
#[derive(Default, Clone)]
struct Answers {
    /// Superior Spider-Man's Mind Swap: `Some(card)` copies it, `None` declines.
    copy: Option<Option<ObjectId>>,
    /// Trigger descriptions (substrings, lowercase) in the order they should RESOLVE.
    resolve_order: Vec<&'static str>,
    /// Targets for triggered abilities, consumed in order (first legal one per slot).
    targets: Vec<TargetRef>,
    /// Cards to pick at card-choice prompts (reveal / discard / zone choices).
    picks: Vec<ObjectId>,
    /// Answers to "unless pays" prompts, in order (true = pay).
    unless: Vec<bool>,
    /// Answers to optional ("you may") effect prompts, in order.
    optional: Vec<bool>,
}

/// What the driver saw while resolving.
#[derive(Default, Debug)]
struct Trace {
    /// Every OrderTriggers prompt: the trigger descriptions offered.
    ordered: Vec<Vec<String>>,
    /// Every prompt kind seen, in order.
    prompts: Vec<String>,
    /// Errors returned by the engine to an answer (an answer it refused).
    refused: Vec<String>,
}

/// Resolve the stack, answering prompts from `answers`. Stops at an empty
/// stack with priority, or at a prompt it has no answer for (returned).
fn drive(runner: &mut GameRunner, answers: Answers) -> (Trace, WaitingFor) {
    drive_inner(runner, answers, true)
}

/// Like [`drive`], but stops at the first priority window instead of passing.
fn answer_prompts(runner: &mut GameRunner, answers: Answers) -> (Trace, WaitingFor) {
    drive_inner(runner, answers, false)
}

fn drive_inner(runner: &mut GameRunner, mut answers: Answers, pass: bool) -> (Trace, WaitingFor) {
    let mut trace = Trace::default();
    for _ in 0..80 {
        let w = if pass {
            settle(runner)
        } else {
            runner.state().waiting_for.clone()
        };
        let kind = format!("{w:?}")
            .split([' ', '{', '('])
            .next()
            .unwrap_or("")
            .to_string();
        trace.prompts.push(kind);
        let result = match &w {
            WaitingFor::Priority { .. } => return (trace, w),
            WaitingFor::ReplacementChoice { candidates, .. } if answers.copy.is_some() => {
                let decline = answers.copy.unwrap().is_none();
                let idx = candidates
                    .iter()
                    .position(|c| (c.description == "Decline") == decline)
                    .expect("copy offer candidate");
                runner.act(GameAction::ChooseReplacement { index: idx })
            }
            WaitingFor::CopyTargetChoice { .. } => runner.act(GameAction::ChooseTarget {
                target: Some(TargetRef::Object(
                    answers.copy.flatten().expect("copy target chosen"),
                )),
            }),
            WaitingFor::OrderTriggers { triggers, .. } => {
                let descs: Vec<String> = triggers
                    .iter()
                    .map(|t| t.description.to_lowercase())
                    .collect();
                trace.ordered.push(descs.clone());
                // Position 0 is the bottom of the stack (resolves last).
                let mut want: Vec<usize> = Vec::new();
                for needle in &answers.resolve_order {
                    if let Some(i) = descs.iter().position(|d| d.contains(needle)) {
                        if !want.contains(&i) {
                            want.push(i);
                        }
                    }
                }
                let mut order: Vec<usize> =
                    (0..descs.len()).filter(|i| !want.contains(i)).collect();
                // unmentioned triggers resolve first (top); then the wanted order.
                let mut bottom: Vec<usize> = want.into_iter().rev().collect();
                bottom.append(&mut order);
                runner.act(GameAction::OrderTriggers { order: bottom })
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
                let slot = &target_slots[selection.current_slot];
                let pick = answers
                    .targets
                    .iter()
                    .position(|t| slot.legal_targets.contains(t));
                let target = pick.map(|i| answers.targets.remove(i));
                runner.act(GameAction::ChooseTarget { target })
            }
            WaitingFor::RevealChoice { cards, .. }
            | WaitingFor::DigChoice { cards, .. }
            | WaitingFor::DiscardChoice { cards, .. }
            | WaitingFor::EffectZoneChoice { cards, .. } => {
                let chosen: Vec<ObjectId> = answers
                    .picks
                    .iter()
                    .copied()
                    .filter(|c| cards.contains(c))
                    .collect();
                answers.picks.retain(|c| !chosen.contains(c));
                runner.act(GameAction::SelectCards { cards: chosen })
            }
            // "The rest on the bottom of your library in any order" (Stock
            // Up): keep the order the cards were offered in.
            WaitingFor::DigRestSplitChoice { cards, .. } => runner.act(GameAction::SelectCards {
                cards: cards.clone(),
            }),
            WaitingFor::SearchChoice { cards, count, .. } => {
                // Library searches: the listed picks, else the first legal cards.
                let mut chosen: Vec<ObjectId> = answers
                    .picks
                    .iter()
                    .copied()
                    .filter(|c| cards.contains(c))
                    .take(*count)
                    .collect();
                if chosen.is_empty() {
                    chosen = cards.iter().copied().take(*count).collect();
                }
                answers.picks.retain(|c| !chosen.contains(c));
                runner.act(GameAction::SelectCards { cards: chosen })
            }
            WaitingFor::UnlessPayment { .. } if !answers.unless.is_empty() => {
                let pay = answers.unless.remove(0);
                runner.act(GameAction::PayUnlessCost { pay })
            }
            WaitingFor::OptionalEffectChoice { .. } if !answers.optional.is_empty() => {
                let accept = answers.optional.remove(0);
                runner.act(GameAction::DecideOptionalEffect { accept })
            }
            WaitingFor::ScryChoice { cards, .. } | WaitingFor::SurveilChoice { cards, .. } => {
                runner.act(GameAction::SelectCards {
                    cards: cards.clone(),
                })
            }
            _ => return (trace, w),
        };
        if let Err(e) = result {
            trace.refused.push(format!("{e:?}"));
            return (trace, runner.state().waiting_for.clone());
        }
    }
    panic!("drive did not finish: {trace:?}");
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    runner.state().objects[&id].zone
}

fn life(runner: &GameRunner, p: PlayerId) -> i32 {
    runner.life(p)
}

/// Units of mana in `p`'s pool.
fn pool(runner: &GameRunner, p: PlayerId) -> usize {
    runner.state().players[p.0 as usize].mana_pool.total()
}

fn hand_size(runner: &GameRunner, p: PlayerId) -> usize {
    runner.state().players[p.0 as usize].hand.len()
}

// ---------------------------------------------------------------------------
// Shared fixtures
// ---------------------------------------------------------------------------

const SSM: &str = "Superior Spider-Man";
const DECEIT: &str = "Deceit";

/// Add real lands for `player`. Watery Grave starts in hand and is moved onto the
/// battlefield after `build()` (see [`hand_to_battlefield`]).
fn add_lands(scenario: &mut GameScenario, player: PlayerId, names: &[&str]) -> Vec<ObjectId> {
    let db = shared_card_db().expect("card data");
    names
        .iter()
        .map(|n| {
            let zone = if *n == "Watery Grave" {
                Zone::Hand
            } else {
                Zone::Battlefield
            };
            scenario.add_real_card(player, n, zone, db)
        })
        .collect()
}

fn finish_lands(runner: &mut GameRunner, lands: &[ObjectId]) {
    for &l in lands {
        if runner.state().objects[&l].zone == Zone::Hand {
            hand_to_battlefield(runner, l);
        }
    }
}

fn set_cavern_type(runner: &mut GameRunner, cavern: ObjectId, creature_type: &str) {
    let obj = runner.state_mut().objects.get_mut(&cavern).unwrap();
    obj.chosen_attributes
        .push(engine::types::ability::ChosenAttribute::CreatureType(
            creature_type.to_string(),
        ));
}

fn has_subtypes(runner: &GameRunner, id: ObjectId, subtypes: &[&str]) -> bool {
    let obj = &runner.state().objects[&id];
    subtypes
        .iter()
        .all(|s| obj.card_types.subtypes.iter().any(|t| t == s))
}

fn is_legendary(runner: &GameRunner, id: ObjectId) -> bool {
    runner.state().objects[&id]
        .card_types
        .supertypes
        .contains(&engine::types::card_type::Supertype::Legendary)
}

fn pt(runner: &GameRunner, id: ObjectId) -> (i32, i32) {
    let obj = &runner.state().objects[&id];
    (obj.power.unwrap_or(0), obj.toughness.unwrap_or(0))
}

fn mana_value(runner: &GameRunner, id: ObjectId) -> u32 {
    runner.state().objects[&id].mana_cost.mana_value()
}

fn offered(trace: &Trace, needle: &str) -> bool {
    trace.ordered.iter().flatten().any(|d| d.contains(needle))
}

fn battlefield_named(runner: &GameRunner, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == name)
        .collect()
}

const UU: &str = "if {u}{u} was spent";
const BB: &str = "if {b}{b} was spent";

// ---------------------------------------------------------------------------
// M19 Superior Spider-Man copying Deceit
// ---------------------------------------------------------------------------

struct SsmBoard {
    runner: GameRunner,
    lands: Vec<ObjectId>,
    ssm: ObjectId,
    deceit: ObjectId,
    hydra: ObjectId,
    forest: ObjectId,
    elves_in_hand: ObjectId,
}

/// A (P0): `lands`, Superior Spider-Man in hand, Deceit in `deceit_owner`'s
/// graveyard. B (P1): Mossborn Hydra with 2 counters; hand Forest + Llanowar Elves.
fn ssm_board(lands: &[&str], deceit_owner: PlayerId) -> SsmBoard {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let lands = add_lands(&mut scenario, P0, lands);
    let ssm = scenario.add_real_card(P0, SSM, Zone::Hand, db);
    let deceit = scenario.add_real_card(deceit_owner, DECEIT, Zone::Graveyard, db);
    let hydra = scenario.add_real_card(P1, "Mossborn Hydra", Zone::Battlefield, db);
    scenario.with_counter(hydra, engine::types::counter::CounterType::Plus1Plus1, 2);
    let forest = scenario.add_real_card(P1, "Forest", Zone::Hand, db);
    let elves_in_hand = scenario.add_real_card(P1, "Llanowar Elves", Zone::Hand, db);
    let mut runner = scenario.build();
    finish_lands(&mut runner, &lands);
    engine::game::layers::evaluate_layers(runner.state_mut());
    SsmBoard {
        runner,
        lands,
        ssm,
        deceit,
        hydra,
        forest,
        elves_in_hand,
    }
}

/// M19 (main case), Dimir Control / Dimir Reanimator vs all.
/// Spider-Man cast with {U}{U}{B}{B} enters as a copy of Deceit: both of
/// Deceit's mana-spent ETBs trigger (the bounce resolves first, so the bounced
/// Hydra can be discarded), the copied card is exiled, and he is a 4/4
/// nonlegendary Elemental Incarnation Spider Human Hero with mana value 6 and evoke.
/// CR 400.7d: a permanent's ability can refer to the mana spent on the spell that became it.
/// CR 707.2 + CR 707.9b: the copy takes Deceit's copiable values (no legendary supertype)
/// with the stated exceptions. CR 614.1c: "enters as" is a replacement effect.
/// CR 603.12: "When you do, exile that card" is a reflexive trigger.
/// Rulings: Superior Spider-Man 2025-09-19; Deceit 2025-11-17.
#[test]
fn m19_spider_man_copying_deceit_paid_uubb_bounces_then_discards_and_exiles_the_card() {
    let SsmBoard {
        mut runner,
        lands,
        ssm,
        deceit,
        hydra,
        forest,
        elves_in_hand: elves,
    } = ssm_board(&["Island", "Watery Grave", "Watery Grave", "Swamp"], P0);
    cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (lands[0], ManaType::Blue, None),
                (lands[1], ManaType::Blue, None),
                (lands[2], ManaType::Black, None),
                (lands[3], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Spider-Man is cast");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            copy: Some(Some(deceit)),
            resolve_order: vec![UU, BB],
            targets: vec![TargetRef::Object(hydra), TargetRef::Player(P1)],
            picks: vec![hydra],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(
        offered(&trace, UU) && offered(&trace, BB),
        "both mana-spent ETBs trigger: {trace:?}"
    );
    let obj = &runner.state().objects[&ssm];
    assert_eq!(obj.zone, Zone::Battlefield);
    assert_eq!(
        obj.name, SSM,
        "CR 707.9b: his name stays Superior Spider-Man"
    );
    assert_eq!(pt(&runner, ssm), (4, 4));
    assert!(has_subtypes(
        &runner,
        ssm,
        &["Elemental", "Incarnation", "Spider", "Human", "Hero"]
    ));
    assert!(
        !is_legendary(&runner, ssm),
        "CR 707.2: Deceit isn't legendary, so the copy isn't"
    );
    assert_eq!(mana_value(&runner, ssm), 6);
    assert!(
        obj.keywords
            .iter()
            .any(|k| matches!(k, engine::types::keywords::Keyword::Evoke(_))),
        "the copy has evoke"
    );
    assert_eq!(
        zone(&runner, deceit),
        Zone::Exile,
        "the copied card is exiled"
    );
    assert_eq!(
        zone(&runner, hydra),
        Zone::Graveyard,
        "Hydra bounced, then chosen and discarded"
    );
    assert_eq!(zone(&runner, forest), Zone::Hand);
    assert_eq!(
        zone(&runner, elves),
        Zone::Hand,
        "only one card is discarded"
    );
}

/// M19(b), first half: paid {U}{B}{B}{B} (Island + three Swamps): only the
/// discard ability triggers; the Hydra stays.
/// CR 400.7d + CR 603.4: an intervening-if ETB checks the mana spent on the spell.
/// Ruling: Deceit 2025-11-17 (total cost counts).
#[test]
fn m19b_spider_man_as_deceit_paid_ubbb_only_discards() {
    let SsmBoard {
        mut runner,
        lands,
        ssm,
        deceit,
        hydra,
        forest,
        elves_in_hand: elves,
    } = ssm_board(&["Island", "Swamp", "Swamp", "Swamp"], P0);
    cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (lands[0], ManaType::Blue, None),
                (lands[1], ManaType::Black, None),
                (lands[2], ManaType::Black, None),
                (lands[3], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Spider-Man is cast");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            copy: Some(Some(deceit)),
            resolve_order: vec![UU, BB],
            targets: vec![TargetRef::Object(hydra), TargetRef::Player(P1)],
            picks: vec![elves],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(
        offered(&trace, BB),
        "the discard ability triggers: {trace:?}"
    );
    assert!(
        !offered(&trace, UU),
        "CR 603.4: the bounce ability doesn't trigger: {trace:?}"
    );
    assert_eq!(zone(&runner, hydra), Zone::Battlefield);
    assert_eq!(
        zone(&runner, elves),
        Zone::Graveyard,
        "A chose the Elves; B discarded them"
    );
    assert_eq!(zone(&runner, forest), Zone::Hand);
    assert_eq!(zone(&runner, deceit), Zone::Exile);
    assert!(has_subtypes(&runner, ssm, &["Elemental", "Spider"]));
}

/// M19(b), second half: paid {C}{C}{U}{B} (two Cavern of Souls for {C}, Island,
/// Swamp): neither Deceit ability triggers.
/// CR 400.7d + CR 603.4. Ruling: Deceit 2025-11-17.
#[test]
fn m19b_spider_man_as_deceit_paid_with_two_colorless_triggers_nothing() {
    let SsmBoard {
        mut runner,
        lands,
        ssm,
        deceit,
        hydra,
        elves_in_hand,
        ..
    } = ssm_board(
        &["Cavern of Souls", "Cavern of Souls", "Island", "Swamp"],
        P0,
    );
    set_cavern_type(&mut runner, lands[0], "Elemental");
    set_cavern_type(&mut runner, lands[1], "Elemental");
    cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (lands[0], ManaType::Colorless, None),
                (lands[1], ManaType::Colorless, None),
                (lands[2], ManaType::Blue, None),
                (lands[3], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Spider-Man is cast");
    // Targets and picks are offered for both abilities, so a wrongly triggered
    // bounce would take the Hydra and a wrongly triggered discard the Elves.
    let (trace, end) = drive(
        &mut runner,
        Answers {
            copy: Some(Some(deceit)),
            targets: vec![TargetRef::Object(hydra), TargetRef::Player(P1)],
            picks: vec![elves_in_hand],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(!offered(&trace, UU) && !offered(&trace, BB), "{trace:?}");
    assert_eq!(zone(&runner, hydra), Zone::Battlefield, "no bounce");
    assert_eq!(zone(&runner, elves_in_hand), Zone::Hand, "no discard");
    assert_eq!(
        runner.state().players[1].hand.len(),
        2,
        "B discards nothing"
    );
    assert_eq!(zone(&runner, deceit), Zone::Exile);
    assert!(has_subtypes(
        &runner,
        ssm,
        &["Elemental", "Incarnation", "Spider"]
    ));
}

/// M19(c): A declines to copy: Superior Spider-Man is a legendary 4/4 Spider
/// Human Hero and nothing is exiled.
/// CR 614.1c ("you may have ... enter as a copy" is an optional replacement).
#[test]
fn m19c_spider_man_declining_to_copy_is_a_plain_legend() {
    let SsmBoard {
        mut runner,
        ssm,
        deceit,
        ..
    } = ssm_board(&["Island", "Watery Grave", "Watery Grave", "Swamp"], P0);
    cast(&mut runner, ssm, Cast::default()).expect("Spider-Man is cast (auto payment)");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            copy: Some(None),
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(
        trace.prompts.iter().any(|p| p == "ReplacementChoice"),
        "the copy is offered"
    );
    assert_eq!(zone(&runner, ssm), Zone::Battlefield);
    assert!(is_legendary(&runner, ssm));
    assert_eq!(pt(&runner, ssm), (4, 4));
    assert!(has_subtypes(&runner, ssm, &["Spider", "Human", "Hero"]));
    assert!(!has_subtypes(&runner, ssm, &["Elemental"]));
    assert_eq!(
        zone(&runner, deceit),
        Zone::Graveyard,
        "nothing copied, nothing exiled"
    );
}

/// Board for the legend-rule cases: eight basic lands and two Spider-Men.
fn two_spider_men_board() -> (GameRunner, ObjectId, ObjectId, ObjectId, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    add_lands(
        &mut scenario,
        P0,
        &[
            "Island", "Island", "Island", "Island", "Swamp", "Swamp", "Swamp", "Swamp",
        ],
    );
    let first = scenario.add_real_card(P0, SSM, Zone::Hand, db);
    let second = scenario.add_real_card(P0, SSM, Zone::Hand, db);
    let deceit = scenario.add_real_card(P0, DECEIT, Zone::Graveyard, db);
    let elves = scenario.add_real_card(P1, "Llanowar Elves", Zone::Hand, db);
    let runner = scenario.build();
    (runner, first, second, deceit, elves)
}

/// M19(d), first half: a Spider-Man that copies Deceit isn't legendary, so a
/// second (uncopied, legendary) Spider-Man doesn't trigger the legend rule.
/// CR 704.5j: the legend rule applies only to two or more legendary permanents
/// with the same name. CR 707.2: the copy has Deceit's (non-legendary) supertypes.
#[test]
fn m19d_spider_man_as_deceit_and_a_legendary_spider_man_both_stay() {
    let (mut runner, first, second, deceit, elves) = two_spider_men_board();
    cast(&mut runner, first, Cast::default()).expect("first Spider-Man is cast");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            copy: Some(Some(deceit)),
            targets: vec![TargetRef::Player(P1)],
            picks: vec![elves],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    cast(&mut runner, second, Cast::default()).expect("second Spider-Man is cast");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            copy: Some(None),
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert_eq!(zone(&runner, first), Zone::Battlefield);
    assert_eq!(zone(&runner, second), Zone::Battlefield);
    assert!(!is_legendary(&runner, first) && is_legendary(&runner, second));
}

/// M19(d), second half: two uncopied Spider-Men: A chooses one to keep and the
/// other goes to the graveyard. CR 704.5j.
#[test]
fn m19d_two_uncopied_spider_men_apply_the_legend_rule() {
    let (mut runner, first, second, _deceit, _elves) = two_spider_men_board();
    cast(&mut runner, first, Cast::default()).expect("first Spider-Man is cast");
    let (_, end) = drive(
        &mut runner,
        Answers {
            copy: Some(None),
            ..Default::default()
        },
    );
    assert!(matches!(end, WaitingFor::Priority { .. }), "{end:?}");
    cast(&mut runner, second, Cast::default()).expect("second Spider-Man is cast");
    let (_, end) = drive(
        &mut runner,
        Answers {
            copy: Some(None),
            ..Default::default()
        },
    );
    let WaitingFor::ChooseLegend {
        player, candidates, ..
    } = end
    else {
        panic!("CR 704.5j: the legend rule asks A to choose, got {end:?}");
    };
    assert_eq!(player, P0);
    assert!(candidates.contains(&first) && candidates.contains(&second));
    runner
        .act(GameAction::ChooseLegend { keep: second })
        .expect("keep the new one");
    settle(&mut runner);
    assert_eq!(zone(&runner, first), Zone::Graveyard);
    assert_eq!(zone(&runner, second), Zone::Battlefield);
}

/// M19(e): Spider-Man may copy a creature card in the opponent's graveyard; that
/// card is exiled from B's graveyard and A controls the Spider-Man.
/// Card text: "any creature card in a graveyard". CR 603.12 (reflexive exile).
#[test]
fn m19e_spider_man_copies_a_card_in_the_opponents_graveyard() {
    let SsmBoard {
        mut runner,
        ssm,
        deceit,
        hydra,
        elves_in_hand,
        ..
    } = ssm_board(&["Island", "Island", "Swamp", "Swamp"], P1);
    cast(&mut runner, ssm, Cast::default()).expect("Spider-Man is cast");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            copy: Some(Some(deceit)),
            resolve_order: vec![UU, BB],
            targets: vec![TargetRef::Object(hydra), TargetRef::Player(P1)],
            picks: vec![elves_in_hand],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert_eq!(
        zone(&runner, deceit),
        Zone::Exile,
        "B's Deceit card is exiled"
    );
    assert_eq!(runner.state().objects[&ssm].controller, P0);
    assert!(has_subtypes(
        &runner,
        ssm,
        &["Elemental", "Incarnation", "Spider"]
    ));
}

/// M19(f): Three Steps Ahead (copy mode) on a Spider-Man that is a copy of
/// Deceit makes a token that is also a 4/4 nonlegendary copy of Deceit named
/// Superior Spider-Man; no Deceit ETB triggers for it (no mana was spent to cast a token).
/// The original was paid {U}{U}{B}{B} (both ETBs triggered for it), and B still
/// holds a nonland card, so a wrongly triggered bounce or discard on the token
/// would show: right after Three Steps Ahead resolves, A has priority with an
/// empty stack and B's hand is unchanged.
/// CR 707.9b (the exceptions are part of the copiable values) + CR 707.2;
/// CR 400.7d + CR 603.4 + CR 603.3. Rulings: Three Steps Ahead 2024-04-12; Deceit 2025-11-17.
#[test]
fn m19f_three_steps_ahead_copies_spider_man_as_deceit_without_etbs() {
    let SsmBoard {
        mut runner,
        lands,
        ssm,
        deceit,
        hydra,
        forest,
        elves_in_hand,
    } = ssm_board(
        &[
            "Island", "Island", "Swamp", "Swamp", "Island", "Swamp", "Swamp", "Swamp",
        ],
        P0,
    );
    let snare = add_card_to_hand_after_build(&mut runner, P1, "Spell Snare");
    cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (lands[0], ManaType::Blue, None),
                (lands[1], ManaType::Blue, None),
                (lands[2], ManaType::Black, None),
                (lands[3], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Spider-Man is cast");
    // The original's bounce gets no target (Player(P1) isn't legal for it);
    // its discard takes the Elves.
    let (trace, end) = drive(
        &mut runner,
        Answers {
            copy: Some(Some(deceit)),
            resolve_order: vec![UU, BB],
            targets: vec![TargetRef::Player(P1)],
            picks: vec![elves_in_hand],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(
        offered(&trace, UU) && offered(&trace, BB),
        "reach guard: both ETBs trigger for the original: {trace:?}"
    );
    assert_eq!(zone(&runner, hydra), Zone::Battlefield);
    assert_eq!(zone(&runner, elves_in_hand), Zone::Graveyard);
    let tsa = add_card_to_hand_after_build(&mut runner, P0, "Three Steps Ahead");
    let hand_before = runner.state().players[1].hand.len();
    cast(
        &mut runner,
        tsa,
        Cast {
            modes: Some(vec![1]),
            targets: vec![TargetRef::Object(ssm)],
            pay: vec![
                (lands[4], ManaType::Blue, None),
                (lands[5], ManaType::Black, None),
                (lands[6], ManaType::Black, None),
                (lands[7], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Three Steps Ahead (copy mode) is cast");
    pass_until_resolved(&mut runner, tsa);
    assert_eq!(
        zone(&runner, tsa),
        Zone::Graveyard,
        "Three Steps Ahead resolved"
    );
    // CR 603.3: a triggered ability is put on the stack (or asks for its
    // targets) the next time a player would receive priority, i.e. now.
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P0),
        "no enters trigger for the token asks for anything: {:?}",
        runner.state().waiting_for
    );
    assert!(
        runner.state().stack.is_empty(),
        "no Deceit ETB for the token: {:?}",
        stacked_triggers(&runner)
    );
    let copies: Vec<ObjectId> = battlefield_named(&runner, SSM)
        .into_iter()
        .filter(|id| *id != ssm)
        .collect();
    assert_eq!(copies.len(), 1, "one token copy");
    let token = copies[0];
    assert!(runner.state().objects[&token].is_token);
    assert_eq!(pt(&runner, token), (4, 4));
    assert!(has_subtypes(
        &runner,
        token,
        &["Elemental", "Incarnation", "Spider", "Human", "Hero"]
    ));
    assert!(!is_legendary(&runner, token));
    assert_eq!(zone(&runner, hydra), Zone::Battlefield);
    assert_eq!(runner.state().players[1].hand.len(), hand_before);
    assert_eq!(
        (zone(&runner, forest), zone(&runner, snare)),
        (Zone::Hand, Zone::Hand),
        "no discard: B keeps the Forest and Spell Snare"
    );
}

/// Pass priority until `spell` has left the stack (each player passes in turn).
fn pass_until_resolved(runner: &mut GameRunner, spell: ObjectId) {
    for _ in 0..4 {
        if !on_stack(runner, spell) {
            return;
        }
        runner.act(GameAction::PassPriority).expect("pass priority");
    }
    panic!("{spell:?} never resolved: {:?}", runner.state().waiting_for);
}

/// The triggered abilities on the stack: (source, lowercase description).
fn stacked_triggers(runner: &GameRunner) -> Vec<(ObjectId, String)> {
    runner
        .state()
        .stack
        .iter()
        .filter_map(|e| match &e.kind {
            StackEntryKind::TriggeredAbility {
                source_id,
                description,
                ..
            } => Some((
                *source_id,
                description.clone().unwrap_or_default().to_lowercase(),
            )),
            _ => None,
        })
        .collect()
}

/// M19(g): with Torpor Orb (or Doorkeeper Thrull) on the battlefield,
/// Spider-Man still enters as a copy of Deceit (replacement effect), and
/// Deceit's ETBs don't trigger. Whether the reflexive "exile that card"
/// happens is a needs-judge question; this test only records it.
/// CR 614.1c + CR 603.6a; Torpor Orb ruling 2024-04-12; Thrull 2024-02-02.
fn m19g_case(hate: &str) {
    let SsmBoard {
        mut runner,
        lands,
        ssm,
        deceit,
        hydra,
        elves_in_hand,
        ..
    } = ssm_board(&["Island", "Watery Grave", "Watery Grave", "Swamp"], P0);
    let hate_id = add_card_to_hand_after_build(&mut runner, P1, hate);
    hand_to_battlefield(&mut runner, hate_id);
    cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (lands[0], ManaType::Blue, None),
                (lands[1], ManaType::Blue, None),
                (lands[2], ManaType::Black, None),
                (lands[3], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Spider-Man is cast");
    // Targets and picks are offered for both abilities, so a wrongly triggered
    // bounce would take the Hydra and a wrongly triggered discard the Elves.
    let (trace, end) = drive(
        &mut runner,
        Answers {
            copy: Some(Some(deceit)),
            targets: vec![TargetRef::Object(hydra), TargetRef::Player(P1)],
            picks: vec![elves_in_hand],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(
        has_subtypes(&runner, ssm, &["Elemental", "Incarnation", "Spider"]),
        "still enters as the copy"
    );
    assert!(
        !offered(&trace, UU) && !offered(&trace, BB),
        "{hate}: Deceit's ETBs don't trigger: {trace:?}"
    );
    assert_eq!(zone(&runner, hydra), Zone::Battlefield, "{hate}: no bounce");
    assert_eq!(
        zone(&runner, elves_in_hand),
        Zone::Hand,
        "{hate}: no discard"
    );
    assert_eq!(runner.state().players[1].hand.len(), 2);
    eprintln!(
        "M19(g) needs judge, {hate}: copied Deceit card ends in {:?}",
        zone(&runner, deceit)
    );
}

#[test]
fn m19g_spider_man_under_torpor_orb_still_copies_but_no_deceit_etbs() {
    m19g_case("Torpor Orb");
}

#[test]
fn m19g_spider_man_under_doorkeeper_thrull_still_copies_but_no_deceit_etbs() {
    m19g_case("Doorkeeper Thrull");
}

/// Add a real card to a player's hand after the scenario was built.
fn add_card_to_hand_after_build(runner: &mut GameRunner, player: PlayerId, name: &str) -> ObjectId {
    let db = shared_card_db().expect("card data");
    let face = db
        .get_face_by_name(name)
        .unwrap_or_else(|| panic!("{name} not found"));
    let state = runner.state_mut();
    let id = engine::game::deck_loading::create_object_from_card_face(state, face, player);
    engine::game::zones::remove_from_zone(state, id, Zone::Library, player);
    engine::game::zones::add_to_zone(state, id, Zone::Hand, player);
    state.objects.get_mut(&id).unwrap().zone = Zone::Hand;
    id
}

// ---------------------------------------------------------------------------
// M20 Evoked Deceit under Doorkeeper Thrull / Torpor Orb
// ---------------------------------------------------------------------------

struct EvokeBoard {
    runner: GameRunner,
    lands: Vec<ObjectId>,
    deceit: ObjectId,
    elves: ObjectId,
    b_card: ObjectId,
}

/// A (P0): `lands`, Deceit in hand. B (P1): Llanowar Elves (+ `hate` if any),
/// Disdainful Stroke in hand.
fn evoke_board(lands: &[&str], hate: Option<&str>) -> EvokeBoard {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let lands = add_lands(&mut scenario, P0, lands);
    let deceit = scenario.add_real_card(P0, DECEIT, Zone::Hand, db);
    let elves = scenario.add_real_card(P1, "Llanowar Elves", Zone::Battlefield, db);
    if let Some(h) = hate {
        scenario.add_real_card(P1, h, Zone::Battlefield, db);
    }
    let b_card = scenario.add_real_card(P1, "Disdainful Stroke", Zone::Hand, db);
    let mut runner = scenario.build();
    finish_lands(&mut runner, &lands);
    EvokeBoard {
        runner,
        lands,
        deceit,
        elves,
        b_card,
    }
}

fn evoke(runner: &mut GameRunner, deceit: ObjectId, pay: Vec<(ObjectId, ManaType)>) {
    cast(
        runner,
        deceit,
        Cast {
            alternative: Some(AlternativeCastDecision::Alternative),
            pay: pay.into_iter().map(|(s, m)| (s, m, None)).collect(),
            ..Default::default()
        },
    )
    .expect("Deceit is cast for its evoke cost");
}

const EVOKE_SAC: &str = "evoke";

fn m20_hate_case(hate: &str) {
    let EvokeBoard {
        mut runner,
        lands,
        deceit,
        elves,
        b_card,
    } = evoke_board(&["Island", "Island"], Some(hate));
    evoke(
        &mut runner,
        deceit,
        vec![(lands[0], ManaType::Blue), (lands[1], ManaType::Blue)],
    );
    let (trace, end) = drive(
        &mut runner,
        Answers {
            resolve_order: vec![UU, EVOKE_SAC],
            targets: vec![TargetRef::Object(elves)],
            picks: vec![b_card],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(
        trace.ordered.is_empty(),
        "{hate}: no ETB triggers at all: {trace:?}"
    );
    assert_eq!(
        zone(&runner, deceit),
        Zone::Battlefield,
        "{hate}: no evoke sacrifice, Deceit stays"
    );
    assert_eq!(pt(&runner, deceit), (5, 5));
    assert_eq!(zone(&runner, elves), Zone::Battlefield, "no bounce");
    assert_eq!(zone(&runner, b_card), Zone::Hand, "no discard");
}

/// M20(a), Selesnya's Doorkeeper Thrull vs Dimir Control: evoked Deceit enters,
/// neither the bounce nor the evoke sacrifice triggers, and Deceit stays as a 5/5.
/// CR 702.74a (evoke's sacrifice is an enters trigger) + CR 603.6a. Thrull rulings 2024-02-02.
#[test]
fn m20a_evoked_deceit_under_doorkeeper_thrull_stays() {
    m20_hate_case("Doorkeeper Thrull");
}

/// M20(b): the same with Torpor Orb. CR 702.74a + CR 603.6a; Orb ruling 2024-04-12.
#[test]
fn m20b_evoked_deceit_under_torpor_orb_stays() {
    m20_hate_case("Torpor Orb");
}

/// M20(c) control case: no Thrull: the bounce and the evoke sacrifice both
/// trigger, A orders them (bounce first), Elves return to B's hand, Deceit is sacrificed.
/// CR 702.74a + CR 603.3b. Ruling: Deceit 2025-11-17.
#[test]
fn m20c_evoked_deceit_bounces_then_is_sacrificed() {
    let EvokeBoard {
        mut runner,
        lands,
        deceit,
        elves,
        b_card,
    } = evoke_board(&["Island", "Island"], None);
    evoke(
        &mut runner,
        deceit,
        vec![(lands[0], ManaType::Blue), (lands[1], ManaType::Blue)],
    );
    // A pick is offered, so a wrongly triggered discard would take B's card.
    let (trace, end) = drive(
        &mut runner,
        Answers {
            resolve_order: vec![UU, EVOKE_SAC],
            targets: vec![TargetRef::Object(elves), TargetRef::Player(P1)],
            picks: vec![b_card],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(offered(&trace, UU), "{trace:?}");
    assert!(offered(&trace, EVOKE_SAC), "{trace:?}");
    assert!(!offered(&trace, BB), "{trace:?}");
    assert_eq!(zone(&runner, elves), Zone::Hand);
    assert_eq!(zone(&runner, b_card), Zone::Hand, "no discard");
    assert_eq!(zone(&runner, deceit), Zone::Graveyard);
}

/// M20(d): evoke paid {U}{B}: neither ETB triggers; Deceit is sacrificed.
/// CR 603.4 + CR 702.74a. Ruling: Deceit 2025-11-17.
#[test]
fn m20d_evoke_paid_ub_triggers_neither_and_is_sacrificed() {
    let EvokeBoard {
        mut runner,
        lands,
        deceit,
        elves,
        b_card,
    } = evoke_board(&["Island", "Swamp"], None);
    evoke(
        &mut runner,
        deceit,
        vec![(lands[0], ManaType::Blue), (lands[1], ManaType::Black)],
    );
    let (trace, end) = drive(
        &mut runner,
        Answers {
            targets: vec![TargetRef::Object(elves), TargetRef::Player(P1)],
            picks: vec![b_card],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(!offered(&trace, UU) && !offered(&trace, BB), "{trace:?}");
    assert_eq!(zone(&runner, elves), Zone::Battlefield);
    assert_eq!(zone(&runner, b_card), Zone::Hand);
    assert_eq!(zone(&runner, deceit), Zone::Graveyard, "evoke sacrifice");
}

/// M20(d): evoke paid {B}{B}: only the discard ability triggers.
/// CR 603.4 + CR 702.74a. Ruling: Deceit 2025-11-17.
#[test]
fn m20d_evoke_paid_bb_only_discards_and_is_sacrificed() {
    let EvokeBoard {
        mut runner,
        lands,
        deceit,
        elves,
        b_card,
    } = evoke_board(&["Swamp", "Swamp"], None);
    evoke(
        &mut runner,
        deceit,
        vec![(lands[0], ManaType::Black), (lands[1], ManaType::Black)],
    );
    let (trace, end) = drive(
        &mut runner,
        Answers {
            resolve_order: vec![BB, EVOKE_SAC],
            targets: vec![TargetRef::Object(elves), TargetRef::Player(P1)],
            picks: vec![b_card],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert!(offered(&trace, BB) && !offered(&trace, UU), "{trace:?}");
    assert_eq!(zone(&runner, elves), Zone::Battlefield);
    assert_eq!(
        zone(&runner, b_card),
        Zone::Graveyard,
        "Disdainful Stroke discarded"
    );
    assert_eq!(zone(&runner, deceit), Zone::Graveyard);
}

// ---------------------------------------------------------------------------
// M29 Evoked Deceit + Three Steps Ahead with the sacrifice trigger on the stack
// ---------------------------------------------------------------------------

/// M29, Dimir Control vs all: A evokes Deceit with {U}{U}, orders the bounce
/// above the evoke sacrifice, and after the bounce resolves (sacrifice still on
/// the stack) casts Three Steps Ahead (copy mode) on Deceit. The token copy is a
/// 5/5 with no ETBs (no mana was spent to cast it) and no evoke sacrifice:
/// right after Three Steps Ahead resolves, the stack holds only the original's
/// sacrifice trigger. Then the original is sacrificed.
/// CR 117.3c, CR 603.3, CR 603.3b, CR 702.74a, CR 603.4, CR 400.7d, CR 707.2.
/// Rulings: Deceit 2025-11-17; Three Steps Ahead 2024-04-12.
#[test]
fn m29_three_steps_ahead_copies_evoked_deceit_before_the_sacrifice() {
    let EvokeBoard {
        mut runner,
        lands,
        deceit,
        elves,
        ..
    } = evoke_board(
        &["Island", "Island", "Island", "Swamp", "Swamp", "Swamp"],
        None,
    );
    let tsa = add_card_to_hand_after_build(&mut runner, P0, "Three Steps Ahead");
    evoke(
        &mut runner,
        deceit,
        vec![(lands[0], ManaType::Blue), (lands[1], ManaType::Blue)],
    );
    // Both players pass: Deceit resolves and enters.
    runner.act(GameAction::PassPriority).unwrap();
    runner.act(GameAction::PassPriority).unwrap();
    assert_eq!(zone(&runner, deceit), Zone::Battlefield);
    // Order the triggers (bounce on top), target the Elves, then stop at priority.
    let (trace, end) = answer_prompts(
        &mut runner,
        Answers {
            resolve_order: vec![UU, EVOKE_SAC],
            targets: vec![TargetRef::Object(elves)],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { player } if player == P0),
        "{end:?} {trace:?}"
    );
    assert_eq!(
        runner.state().stack.len(),
        2,
        "bounce above the evoke sacrifice"
    );
    // Both players pass: only the bounce resolves.
    runner.act(GameAction::PassPriority).unwrap();
    runner.act(GameAction::PassPriority).unwrap();
    assert_eq!(zone(&runner, elves), Zone::Hand);
    assert_eq!(
        runner.state().stack.len(),
        1,
        "the sacrifice trigger is still waiting"
    );
    assert!(matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P0));
    assert_eq!(zone(&runner, deceit), Zone::Battlefield);

    cast(
        &mut runner,
        tsa,
        Cast {
            modes: Some(vec![1]),
            targets: vec![TargetRef::Object(deceit)],
            pay: vec![
                (lands[2], ManaType::Blue, None),
                (lands[3], ManaType::Black, None),
                (lands[4], ManaType::Black, None),
                (lands[5], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Three Steps Ahead (copy mode) is cast");
    pass_until_resolved(&mut runner, tsa);
    assert_eq!(
        zone(&runner, tsa),
        Zone::Graveyard,
        "Three Steps Ahead resolved"
    );
    // CR 603.3: any enters trigger of the token would be put on the stack (or
    // ask for its target, the original Deceit being a legal one for the
    // bounce) now. Only the original's evoke sacrifice is there.
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P0),
        "no enters trigger for the token asks for anything: {:?}",
        runner.state().waiting_for
    );
    let stack = stacked_triggers(&runner);
    assert!(
        runner.state().stack.len() == 1
            && stack.len() == 1
            && stack[0].0 == deceit
            && stack[0].1.contains(EVOKE_SAC),
        "the token has no mana-spent ETB and no evoke sacrifice: {stack:?}"
    );
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "ended at {end:?} ({trace:?})"
    );
    assert_eq!(
        zone(&runner, deceit),
        Zone::Graveyard,
        "the original is sacrificed"
    );
    let tokens = battlefield_named(&runner, DECEIT);
    assert_eq!(tokens.len(), 1, "A controls one Deceit token");
    assert!(runner.state().objects[&tokens[0]].is_token);
    assert_eq!(pt(&runner, tokens[0]), (5, 5));
}

// ---------------------------------------------------------------------------
// M23 Great Hall of the Biblioplex and Tablet of Discovery: restricted mana
// ---------------------------------------------------------------------------
// P0 plays the 4c Control player ("B" in the plan) in its own main phase.

const HALL: &str = "Great Hall of the Biblioplex";
const TABLET: &str = "Tablet of Discovery";

struct HallBoard {
    runner: GameRunner,
    hall: ObjectId,
    tablet: ObjectId,
    island: ObjectId,
    plains: ObjectId,
    extra: Vec<ObjectId>,
    spell: ObjectId,
}

/// P0: Great Hall, Tablet of Discovery, Island, Plains (+ `extra` lands); `spell` in `spell_zone`.
fn hall_board(extra: &[&str], spell: &str, spell_zone: Zone) -> HallBoard {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let hall = scenario.add_real_card(P0, HALL, Zone::Battlefield, db);
    let tablet = scenario.add_real_card(P0, TABLET, Zone::Battlefield, db);
    let island = scenario.add_real_card(P0, "Island", Zone::Battlefield, db);
    let plains = scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    let extra = add_lands(&mut scenario, P0, extra);
    let spell = scenario.add_real_card(P0, spell, spell_zone, db);
    for _ in 0..8 {
        scenario.add_real_card(P0, "Island", Zone::Library, db);
    }
    let runner = scenario.build();
    HallBoard {
        runner,
        hall,
        tablet,
        island,
        plains,
        extra,
        spell,
    }
}

fn tapped(runner: &GameRunner, id: ObjectId) -> bool {
    runner.state().objects[&id].tapped
}

fn on_stack(runner: &GameRunner, id: ObjectId) -> bool {
    runner.state().stack.iter().any(|e| e.id == id) || zone(runner, id) == Zone::Stack
}

/// M23(a), all our decks vs 4c Control: Stock Up paid with Island {U} and
/// Tablet's restricted {R}{R} for the generic part is legal.
/// Tablet: "Spend this mana only to cast instant and sorcery spells." CR 106.6, CR 601.2h.
#[test]
fn m23a_stock_up_paid_with_tablets_restricted_rr_manually() {
    let HallBoard {
        mut runner,
        tablet,
        island,
        hall,
        plains,
        spell,
        ..
    } = hall_board(&[], "Stock Up", Zone::Hand);
    cast(
        &mut runner,
        spell,
        Cast {
            pay: vec![
                (island, ManaType::Blue, None),
                (tablet, ManaType::Red, Some(true)),
            ],
            ..Default::default()
        },
    )
    .expect("CR 106.6: Tablet's {R}{R} may pay a sorcery's generic cost");
    assert!(on_stack(&runner, spell));
    assert!(tapped(&runner, island) && tapped(&runner, tablet));
    assert!(!tapped(&runner, hall) && !tapped(&runner, plains));
    assert_eq!(life(&runner, P0), 20);
}

/// M23(h), automatic payment where restricted mana is needed: with only Island
/// and Tablet untapped, auto payment of Stock Up must use Tablet's {R}{R}.
/// CR 106.6 + CR 605.3a + CR 601.2h. Diagnosis (see report): the cause is not the
/// restriction. The auto-tap planner's generic pass (casting_costs.rs, "Phase 2")
/// takes Tablet's one-mana {R} row first and then, one row per source, never
/// considers its two-mana row. With the restriction removed but both rows kept it
/// fails the same way; with the one-mana row removed it succeeds, restriction and all.
#[test]
fn m23h_auto_payment_uses_tablets_restricted_rr_for_stock_up() {
    let HallBoard {
        mut runner,
        tablet,
        island,
        hall,
        plains,
        spell,
        ..
    } = hall_board(&[], "Stock Up", Zone::Hand);
    runner.state_mut().objects.get_mut(&hall).unwrap().tapped = true;
    runner.state_mut().objects.get_mut(&plains).unwrap().tapped = true;
    // The same planner decides what is castable: today Stock Up isn't even
    // offered here (it is when all four sources are untapped).
    let (flat, _, _) = legal_actions_full(runner.state());
    assert!(
        flat.iter()
            .any(|a| matches!(a, GameAction::CastSpell { object_id, .. } if *object_id == spell)),
        "Stock Up is offered as castable (Island {{U}} + Tablet {{R}}{{R}})"
    );
    cast(&mut runner, spell, Cast::default())
        .expect("auto payment finds Island {U} + Tablet {R}{R}");
    assert!(on_stack(&runner, spell));
    assert!(tapped(&runner, island) && tapped(&runner, tablet));
    assert_eq!(life(&runner, P0), 20);
}

/// M23(h): auto payment of Stock Up with all four sources untapped is legal and
/// pays no life (Great Hall's life-costing ability isn't needed).
/// CR 106.6 + CR 601.2h.
#[test]
fn m23h_auto_payment_of_stock_up_with_all_sources_pays_no_life() {
    let HallBoard {
        mut runner, spell, ..
    } = hall_board(&[], "Stock Up", Zone::Hand);
    cast(&mut runner, spell, Cast::default()).expect("Stock Up is castable");
    assert!(on_stack(&runner, spell));
    assert_eq!(life(&runner, P0), 20, "no need to pay life to Great Hall");
}

/// M23(b): Day of Judgment paid with Plains {W}, Great Hall's restricted {W}
/// (1 life) and Tablet's {R}{R}: legal; B goes to 19.
/// Great Hall: "Spend this mana only to cast an instant or sorcery spell." CR 106.6, CR 118.3.
#[test]
fn m23b_day_of_judgment_paid_with_hall_w_and_tablet_rr_manually() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        plains,
        island,
        spell,
        ..
    } = hall_board(&[], "Day of Judgment", Zone::Hand);
    cast(
        &mut runner,
        spell,
        Cast {
            pay: vec![
                (plains, ManaType::White, None),
                (hall, ManaType::White, Some(true)),
                (tablet, ManaType::Red, Some(true)),
            ],
            ..Default::default()
        },
    )
    .expect("restricted mana pays a sorcery");
    assert!(on_stack(&runner, spell));
    assert_eq!(life(&runner, P0), 19);
    assert!(!tapped(&runner, island));
}

/// M23(h): automatic payment of Day of Judgment must find the only legal
/// payment (Plains {W} + Great Hall's restricted {W} for 1 life + two more).
/// CR 106.6 + CR 601.2h.
#[test]
fn m23h_auto_payment_of_day_of_judgment_uses_great_halls_restricted_white() {
    let HallBoard {
        mut runner, spell, ..
    } = hall_board(&[], "Day of Judgment", Zone::Hand);
    cast(&mut runner, spell, Cast::default()).expect("Day of Judgment is castable");
    assert!(on_stack(&runner, spell));
    assert_eq!(life(&runner, P0), 19, "Great Hall's {{W}} cost 1 life");
}

/// M23(c) + (h): Beza (a creature) can't be paid: the only unrestricted
/// white source is Plains. Auto payment must refuse the cast up front, with no
/// life paid to Great Hall and nothing tapped.
/// CR 106.6 + CR 118.3 + CR 601.2h; CR 733.1 (an action that can't be completed is reversed).
#[test]
fn m23c_beza_is_refused_up_front_by_auto_payment_without_losing_life() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        island,
        plains,
        spell,
        ..
    } = hall_board(&[], "Beza, the Bounding Spring", Zone::Hand);
    let result = cast(&mut runner, spell, Cast::default());
    assert!(
        result.is_err(),
        "CR 106.6: Beza can't be paid, got {result:?}"
    );
    if !matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
        let _ = runner.act(GameAction::CancelCast);
    }
    assert_eq!(zone(&runner, spell), Zone::Hand);
    assert_eq!(life(&runner, P0), 20, "no life paid to Great Hall");
    for id in [hall, tablet, island, plains] {
        assert!(
            !tapped(&runner, id),
            "{} stays untapped",
            runner.state().objects[&id].name
        );
    }
    assert!(runner.state().stack.is_empty());
}

/// M23(c), manual: Great Hall's restricted {W} can't be spent on Beza: B may
/// make the {W} (paying 1 life), but the finished payment is refused and Beza
/// is not cast. The refusal comes from the engine when B finishes paying, not
/// from the test helper failing to find a mana ability.
/// CR 106.6 + CR 118.3 + CR 733.1.
#[test]
fn m23c_beza_manual_payment_with_great_halls_white_is_refused() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        island,
        plains,
        spell,
        ..
    } = hall_board(&[], "Beza, the Bounding Spring", Zone::Hand);
    let err = cast(
        &mut runner,
        spell,
        Cast {
            pay: vec![
                (plains, ManaType::White, None),
                (hall, ManaType::White, Some(true)),
                (tablet, ManaType::Red, Some(false)),
                (island, ManaType::Blue, None),
            ],
            ..Default::default()
        },
    )
    .expect_err("the restricted {W} can't pay Beza");
    // `cast` reports a refused step as "<engine error> at <prompt>"; a mana
    // ability it couldn't find or activate has no " at ".
    assert!(
        err.contains(" at ManaPayment") && !err.contains("no mana action offered"),
        "the engine refused the finished payment: {err}"
    );
    assert_eq!(
        life(&runner, P0),
        19,
        "Great Hall's {{W}} was made: its mana ability was activated"
    );
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }),
        "the payment is refused and the cast waits for a legal payment: {:?}",
        runner.state().waiting_for
    );
    runner
        .act(GameAction::CancelCast)
        .expect("the cast can be cancelled");
    assert_eq!(zone(&runner, spell), Zone::Hand);
    assert!(runner.state().stack.is_empty());
    // CR 733.1: the player may reverse the mana abilities activated during the
    // illegal play; see the next test for the undo itself.
}

/// M23(c), manual, the way back: B's Beza cast can't be completed, so B backs
/// out of it and may reverse the mana abilities activated while trying, Great
/// Hall's life-costing {W} included: B ends back at 20, both lands untapped and
/// none of Great Hall's mana left. B uses what Phase offers: the land-tap undo
/// (`UntapLandForMana`) during the payment, then CancelCast (either fix shape
/// passes: the undo refunding the life, or CancelCast reversing the abilities;
/// Phase does the first).
/// CR 733.1: "Each player may also reverse any legal mana abilities that player
/// activated while making the illegal play". CR 605.3a + CR 118.3.
#[test]
fn m23c_backing_out_of_the_refused_payment_refunds_great_halls_life() {
    let HallBoard {
        mut runner,
        hall,
        plains,
        spell,
        ..
    } = hall_board(&[], "Beza, the Bounding Spring", Zone::Hand);
    let result = cast(
        &mut runner,
        spell,
        Cast {
            pay: vec![
                (plains, ManaType::White, None),
                (hall, ManaType::White, Some(true)),
            ],
            ..Default::default()
        },
    );
    assert!(result.is_err(), "{result:?}");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::ManaPayment { .. }
    ));
    assert_eq!(life(&runner, P0), 19, "Great Hall's {{W}} cost 1 life");
    // B undoes both activations, Great Hall's life-paid one included, then backs out.
    for land in [plains, hall] {
        runner
            .act(GameAction::UntapLandForMana { object_id: land })
            .expect("each activation can be undone");
    }
    runner
        .act(GameAction::CancelCast)
        .expect("the cast can be cancelled");
    assert_eq!(zone(&runner, spell), Zone::Hand);
    assert_eq!(
        life(&runner, P0),
        20,
        "reversing Great Hall's mana ability refunds its life cost"
    );
    assert!(!tapped(&runner, hall) && !tapped(&runner, plains));
    assert_eq!(
        runner.state().players[0]
            .mana_pool
            .count_where(|m| m.source_id == hall),
        0,
        "Great Hall's mana is gone"
    );
}

/// M23(d): Consult the Star Charts kicked: Island {U}, Great Hall's restricted
/// {U} (1 life), Tablet's {R}{R}: legal; the kicker is part of that spell's cost.
/// CR 702.33a + CR 601.2f + CR 106.6.
#[test]
fn m23d_kicked_consult_the_star_charts_paid_with_restricted_mana() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        island,
        plains,
        spell,
        ..
    } = hall_board(&[], "Consult the Star Charts", Zone::Hand);
    cast(
        &mut runner,
        spell,
        Cast {
            optional_costs: vec![true],
            pay: vec![
                (island, ManaType::Blue, None),
                (hall, ManaType::Blue, Some(true)),
                (tablet, ManaType::Red, Some(true)),
            ],
            ..Default::default()
        },
    )
    .expect("restricted mana pays a kicked instant");
    assert!(on_stack(&runner, spell));
    assert!(!tapped(&runner, plains));
    assert_eq!(life(&runner, P0), 19);
}

/// M23(d) + (h): kicked Consult the Star Charts by automatic payment. The only
/// second blue source is Great Hall's restricted {U}, so a legal auto payment
/// uses it (1 life) with Island, Plains and Tablet's {R}: all four sources tapped.
/// CR 702.33a + CR 601.2f + CR 106.6.
#[test]
fn m23h_auto_payment_of_kicked_consult_uses_great_halls_restricted_blue() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        island,
        plains,
        spell,
        ..
    } = hall_board(&[], "Consult the Star Charts", Zone::Hand);
    cast(
        &mut runner,
        spell,
        Cast {
            optional_costs: vec![true],
            ..Default::default()
        },
    )
    .expect("kicked Consult is castable by auto payment");
    assert!(on_stack(&runner, spell));
    for source in [hall, tablet, island, plains] {
        assert!(tapped(&runner, source));
    }
    assert_eq!(life(&runner, P0), 19, "Great Hall's {{U}} cost 1 life");
}

/// M23(e): Flashback (the instant) gives Stock Up flashback; Stock Up cast
/// from the graveyard with Tablet's {R}{R} + Island is legal (still a sorcery spell).
/// CR 702.34a + CR 601.2f + CR 106.6. Ruling: Flashback 2026-03-20.
#[test]
fn m23e_stock_up_flashed_back_with_tablets_restricted_rr() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        island,
        spell: stock_up,
        ..
    } = hall_board(&[], "Stock Up", Zone::Graveyard);
    let flashback = add_card_to_hand_after_build(&mut runner, P0, "Flashback");
    // Flashback ({R}) paid with Great Hall's restricted red (it is an instant): 1 life.
    cast(
        &mut runner,
        flashback,
        Cast {
            targets: vec![TargetRef::Object(stock_up)],
            pay: vec![(hall, ManaType::Red, Some(true))],
            ..Default::default()
        },
    )
    .expect("Flashback is cast");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(life(&runner, P0), 19);
    cast(
        &mut runner,
        stock_up,
        Cast {
            variant: Some("Flashback"),
            pay: vec![
                (island, ManaType::Blue, None),
                (tablet, ManaType::Red, Some(true)),
            ],
            ..Default::default()
        },
    )
    .expect("Stock Up is cast from the graveyard with Tablet's {R}{R}");
    assert!(on_stack(&runner, stock_up));
}

/// M23(f): Great Hall's {5} animation is an activated ability, not a spell:
/// Tablet's restricted {R}{R} can't pay it (refused); Island x3 + Plains +
/// Tablet's unrestricted {R} can.
/// CR 106.6 + CR 602.2b + CR 118.3.
#[test]
fn m23f_great_hall_animation_refuses_tablets_restricted_mana() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        extra,
        plains,
        island,
        ..
    } = hall_board(&["Island", "Island", "Island"], "Stock Up", Zone::Hand);
    // Only Tablet and the three extra Islands are untapped.
    for id in [plains, island] {
        runner.state_mut().objects.get_mut(&id).unwrap().tapped = true;
    }
    runner
        .act(GameAction::ActivateAbility {
            source_id: hall,
            ability_index: 2,
            payment_mode: CastPaymentMode::Manual,
        })
        .expect("the animation activation begins");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::ManaPayment { .. }
    ));
    tap(&mut runner, tablet, ManaType::Red, Some(true)).expect("Tablet may be tapped for {R}{R}");
    for &i in &extra {
        tap(&mut runner, i, ManaType::Blue, None).unwrap();
    }
    let finalize = runner.act(GameAction::PassPriority);
    assert!(
        finalize.is_err() || matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }),
        "CR 106.6: {{R}}{{R}} from Tablet can't pay an activated ability; got {finalize:?} / {:?}",
        runner.state().waiting_for
    );
    assert!(
        runner.state().stack.is_empty(),
        "the animation is not activated"
    );
    let _ = runner.act(GameAction::CancelCast);
    assert!(runner.state().stack.is_empty());
    assert!(!is_creature(&runner, hall), "Great Hall was not animated");
}

fn is_creature(runner: &GameRunner, id: ObjectId) -> bool {
    runner.state().objects[&id]
        .card_types
        .core_types
        .contains(&engine::types::card_type::CoreType::Creature)
}

/// M23(f) + (h): the legal way, by automatic payment. Great Hall and the first
/// Island are already tapped, so exactly five unrestricted mana are left:
/// Island x3 + Plains + Tablet's unrestricted {R}. The payment needs Tablet's
/// {R}; taking Tablet's restricted {R}{R} instead would be illegal (and would
/// leave an Island untapped or an {R} floating).
/// CR 106.6 + CR 602.2b.
#[test]
fn m23f_great_hall_animation_auto_paid_with_unrestricted_mana() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        island,
        plains,
        extra,
        ..
    } = hall_board(&["Island", "Island", "Island"], "Stock Up", Zone::Hand);
    // The {5} ability has no {T}: a tapped Great Hall can still activate it.
    for id in [hall, island] {
        runner.state_mut().objects.get_mut(&id).unwrap().tapped = true;
    }
    let result = runner.act(GameAction::ActivateAbility {
        source_id: hall,
        ability_index: 2,
        payment_mode: CastPaymentMode::Auto,
    });
    assert!(result.is_ok(), "{result:?}");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { .. }),
        "auto payment completes: {:?}",
        runner.state().waiting_for
    );
    assert_eq!(
        runner.state().stack.len(),
        1,
        "the animation ability is on the stack"
    );
    for &id in extra.iter().chain([&plains, &tablet]) {
        assert!(
            tapped(&runner, id),
            "{} paid for the ability",
            runner.state().objects[&id].name
        );
    }
    assert_eq!(pool(&runner, P0), 0, "no mana left floating");
    assert_eq!(life(&runner, P0), 20);
    settle(&mut runner);
    assert_eq!(pt(&runner, hall), (2, 4), "Great Hall is a 2/4 Wizard");
}

/// M23(f): the legal way, paid by hand: Island x3 + Plains + Tablet's first
/// ability ({R}, unrestricted). No life is paid; Great Hall becomes a 2/4.
/// CR 106.6 + CR 602.2b + CR 605.3a.
#[test]
fn m23f_great_hall_animation_paid_manually_with_unrestricted_mana() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        extra,
        plains,
        island,
        ..
    } = hall_board(&["Island", "Island", "Island"], "Stock Up", Zone::Hand);
    // Island is left for nothing: the five mana come from the three extra
    // Islands, Plains and Tablet's {R}.
    runner.state_mut().objects.get_mut(&island).unwrap().tapped = true;
    runner
        .act(GameAction::ActivateAbility {
            source_id: hall,
            ability_index: 2,
            payment_mode: CastPaymentMode::Manual,
        })
        .expect("the animation activation begins");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::ManaPayment { .. }
    ));
    for &i in &extra {
        tap(&mut runner, i, ManaType::Blue, None).expect("Island");
    }
    tap(&mut runner, plains, ManaType::White, None).expect("Plains");
    tap(&mut runner, tablet, ManaType::Red, Some(false)).expect("Tablet's unrestricted {R}");
    runner
        .act(GameAction::PassPriority)
        .expect("the payment is complete");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { .. }
    ));
    assert_eq!(
        runner.state().stack.len(),
        1,
        "the animation ability is on the stack"
    );
    assert_eq!(life(&runner, P0), 20);
    settle(&mut runner);
    assert_eq!(pt(&runner, hall), (2, 4), "Great Hall is a 2/4 Wizard");
}

// ---------------------------------------------------------------------------
// M45 We Say Thee Nay!: teamwork and paying the tax with restricted mana
// ---------------------------------------------------------------------------
// P0 is the 4c Control player ("B", active, casts Stock Up); P1 is the Dimir
// Midrange player ("A") with We Say Thee Nay!.

struct NayBoard {
    runner: GameRunner,
    hall: ObjectId,
    tablet: ObjectId,
    stock_up: ObjectId,
    nay: ObjectId,
    beavers: ObjectId,
    siren: ObjectId,
    library: Vec<ObjectId>,
}

fn nay_board() -> NayBoard {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let islands = add_lands(&mut scenario, P0, &["Island", "Island", "Island"]);
    let hall = scenario.add_real_card(P0, HALL, Zone::Battlefield, db);
    let tablet = scenario.add_real_card(P0, TABLET, Zone::Battlefield, db);
    let stock_up = scenario.add_real_card(P0, "Stock Up", Zone::Hand, db);
    let library: Vec<ObjectId> = (0..6)
        .map(|_| scenario.add_real_card(P0, "Island", Zone::Library, db))
        .collect();
    add_lands(&mut scenario, P1, &["Island", "Swamp"]);
    let beavers = scenario.add_real_card(P1, "Dream Beavers", Zone::Battlefield, db);
    let siren = scenario.add_real_card(P1, "Spyglass Siren", Zone::Battlefield, db);
    let nay = scenario.add_real_card(P1, "We Say Thee Nay!", Zone::Hand, db);
    let mut runner = scenario.build();
    cast(
        &mut runner,
        stock_up,
        Cast {
            pay: islands.iter().map(|&i| (i, ManaType::Blue, None)).collect(),
            ..Default::default()
        },
    )
    .expect("B casts Stock Up with three Islands");
    runner.act(GameAction::PassPriority).expect("B passes");
    assert!(matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P1));
    NayBoard {
        runner,
        hall,
        tablet,
        stock_up,
        nay,
        beavers,
        siren,
        library,
    }
}

fn cast_nay(
    runner: &mut GameRunner,
    nay: ObjectId,
    teamwork: Option<Vec<ObjectId>>,
) -> Result<(), String> {
    let r = cast(
        runner,
        nay,
        Cast {
            optional_costs: vec![teamwork.is_some()],
            cost_objects: teamwork.unwrap_or_default(),
            ..Default::default()
        },
    );
    if r.is_err() && !matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
        let _ = runner.act(GameAction::CancelCast);
    }
    r
}

/// Resolve Nay (both players pass) and return the tax prompt's generic amount.
fn resolve_to_tax(runner: &mut GameRunner) -> u32 {
    let w = settle(runner);
    let WaitingFor::UnlessPayment { player, cost, .. } = w else {
        panic!("CR 118.12a: the spell's controller is asked to pay, got {w:?}");
    };
    assert_eq!(player, P0);
    match cost {
        engine::types::ability::AbilityCost::Mana { cost } => cost.mana_value(),
        other => panic!("mana tax expected, got {other:?}"),
    }
}

/// M45(a), Dimir Midrange vs 4c Control: We Say Thee Nay! with teamwork
/// (tapping Dream Beavers and Spyglass Siren) makes the tax {4}. B has Great
/// Hall, Tablet and one more Island untapped: 4 mana if the spending
/// restrictions were ignored (Hall 1 + Tablet {R}{R} + Island {U}), but only 3
/// that may pay a tax (Hall {C}, Tablet {R}, Island {U}). So the restrictions
/// are what stop the payment: B can't pay and Stock Up is countered, with no
/// mana spent and no life paid. Phase takes B's "pay" as not paying (see
/// `answer_pay_to_unpayable_unless`).
/// CR 702.194a-b (teamwork), CR 118.12a, CR 106.6, CR 118.3.
#[test]
fn m45a_teamwork_nay_tax_of_four_cant_be_paid_with_restricted_mana() {
    let NayBoard {
        mut runner,
        hall,
        tablet,
        stock_up,
        nay,
        beavers,
        siren,
        library,
    } = nay_board();
    let island = add_card_to_hand_after_build(&mut runner, P0, "Island");
    hand_to_battlefield(&mut runner, island);
    assert!(
        teamwork_offered(&runner, nay),
        "reach guard: teamwork is offered"
    );
    cast_nay(&mut runner, nay, Some(vec![beavers, siren])).expect("teamwork with total power 2");
    assert!(tapped(&runner, beavers) && tapped(&runner, siren));
    assert_eq!(resolve_to_tax(&mut runner), 4);
    let hand_before = hand_size(&runner, P0);
    answer_pay_to_unpayable_unless(&mut runner);
    assert_eq!(pool(&runner, P0), 0, "no mana was made for the payment");
    for source in [hall, tablet, island] {
        assert!(
            !tapped(&runner, source),
            "nothing is tapped for a payment that fails"
        );
    }
    assert_eq!(life(&runner, P0), 20, "no life paid to Great Hall");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            picks: library[..2].to_vec(),
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }) && runner.state().stack.is_empty(),
        "{end:?} {trace:?}"
    );
    assert_eq!(
        zone(&runner, stock_up),
        Zone::Graveyard,
        "Stock Up is countered"
    );
    assert_eq!(
        hand_size(&runner, P0),
        hand_before,
        "Stock Up didn't resolve: no cards were put into B's hand"
    );
}

/// M45(b): without teamwork the tax is {2}; B pays with Great Hall's {C} and
/// Tablet's unrestricted {R}, and Stock Up resolves. CR 118.12a + CR 106.6.
#[test]
fn m45b_nay_tax_of_two_paid_manually_with_hall_c_and_tablet_r() {
    let NayBoard {
        mut runner,
        hall,
        tablet,
        stock_up,
        nay,
        library,
        ..
    } = nay_board();
    cast_nay(&mut runner, nay, None).expect("Nay without teamwork");
    assert_eq!(resolve_to_tax(&mut runner), 2);
    tap(&mut runner, hall, ManaType::Colorless, Some(false)).expect("Great Hall {C}");
    tap(&mut runner, tablet, ManaType::Red, Some(false)).expect("Tablet {R}");
    runner
        .act(GameAction::PayUnlessCost { pay: true })
        .expect("legal payment of {2}");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            picks: library[..2].to_vec(),
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(zone(&runner, stock_up), Zone::Graveyard);
    assert!(
        library[..2].iter().any(|c| zone(&runner, *c) == Zone::Hand),
        "Stock Up resolved"
    );
    assert_eq!(life(&runner, P0), 20);
}

/// M45(b), automatic payment: B just says "pay"; the engine must find
/// Great Hall {C} + Tablet {R} (not Tablet's restricted {R}{R}, not Great Hall's
/// restricted colored mana). CR 118.12a + CR 106.6 + CR 118.3.
#[test]
fn m45b_nay_tax_of_two_auto_paid_with_unrestricted_mana() {
    let NayBoard {
        mut runner,
        stock_up,
        nay,
        library,
        ..
    } = nay_board();
    cast_nay(&mut runner, nay, None).expect("Nay without teamwork");
    assert_eq!(resolve_to_tax(&mut runner), 2);
    runner
        .act(GameAction::PayUnlessCost { pay: true })
        .expect("auto payment of {2}");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            picks: library[..2].to_vec(),
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert!(
        library[..2].iter().any(|c| zone(&runner, *c) == Zone::Hand),
        "Stock Up resolved: the tax was paid; stock up zone {:?}",
        zone(&runner, stock_up)
    );
    assert_eq!(life(&runner, P0), 20);
}

/// M45(b): Tablet's restricted {R}{R} can't pay the tax (it isn't spent to cast
/// an instant or sorcery): with {R}{R} floating, B can't pay {2} from it and
/// Stock Up is countered; the {R}{R} stays in B's pool. Phase takes B's "pay"
/// as not paying (see `answer_pay_to_unpayable_unless`). CR 106.6 + CR 118.3.
#[test]
fn m45b_nay_tax_cant_be_paid_with_tablets_restricted_rr() {
    let NayBoard {
        mut runner,
        hall,
        tablet,
        stock_up,
        nay,
        library,
        ..
    } = nay_board();
    // Great Hall is already used up: only Tablet is left.
    runner.state_mut().objects.get_mut(&hall).unwrap().tapped = true;
    cast_nay(&mut runner, nay, None).expect("Nay without teamwork");
    assert_eq!(resolve_to_tax(&mut runner), 2);
    tap(&mut runner, tablet, ManaType::Red, Some(true)).expect("B may tap Tablet for {R}{R}");
    assert_eq!(pool(&runner, P0), 2, "reach guard: {{R}}{{R}} floating");
    let hand_before = hand_size(&runner, P0);
    answer_pay_to_unpayable_unless(&mut runner);
    assert_eq!(
        pool(&runner, P0),
        2,
        "the restricted {{R}}{{R}} isn't spent on the tax"
    );
    assert_eq!(life(&runner, P0), 20);
    let (trace, end) = drive(
        &mut runner,
        Answers {
            picks: library[..2].to_vec(),
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }) && runner.state().stack.is_empty(),
        "{end:?} {trace:?}"
    );
    assert_eq!(
        zone(&runner, stock_up),
        Zone::Graveyard,
        "CR 106.6: the restricted {{R}}{{R}} doesn't pay the tax; Stock Up is countered"
    );
    assert_eq!(
        hand_size(&runner, P0),
        hand_before,
        "Stock Up didn't resolve: no cards were put into B's hand"
    );
}

/// M45(c): teamwork needs total power 2 or more: with only Dream Beavers (power 1),
/// teamwork is refused; Nay without teamwork is still castable.
/// CR 702.194a + CR 118.3.
#[test]
fn m45c_teamwork_with_one_one_power_creature_is_refused() {
    let NayBoard {
        mut runner,
        nay,
        beavers,
        siren,
        stock_up,
        ..
    } = nay_board();
    move_to_hand(&mut runner, siren);
    assert!(
        !teamwork_offered(&runner, nay),
        "teamwork can't be paid with total power 1, so it isn't offered"
    );
    let _ = cast_nay(&mut runner, nay, Some(vec![beavers]));
    assert!(!tapped(&runner, beavers));
    assert_eq!(
        resolve_to_tax(&mut runner),
        2,
        "Nay is cast without teamwork"
    );
    let _ = stock_up;
}

/// M45(d): teamwork may tap summoning-sick creatures (it's not a {T} cost).
/// CR 702.194a + CR 302.6 (only {T}/{Q} abilities of a creature need it to be unsick).
#[test]
fn m45d_teamwork_may_tap_summoning_sick_creatures() {
    let NayBoard {
        mut runner,
        nay,
        beavers,
        siren,
        ..
    } = nay_board();
    for id in [beavers, siren] {
        let obj = runner.state_mut().objects.get_mut(&id).unwrap();
        obj.summoning_sick = true;
        obj.entered_battlefield_turn = Some(obj.entered_battlefield_turn.unwrap_or(0) + 1);
    }
    cast_nay(&mut runner, nay, Some(vec![beavers, siren]))
        .expect("sick creatures can be tapped for teamwork");
    assert!(tapped(&runner, beavers) && tapped(&runner, siren));
    assert_eq!(resolve_to_tax(&mut runner), 4);
}

/// M45(e): on B's turn A's Kaito is not a creature, so he can't be tapped for
/// teamwork: Kaito + Dream Beavers can't pay teamwork. Kaito has real loyalty
/// counters, so his "during your turn" static is the only thing in the way:
/// the same board with A as the active player makes him a creature (control).
/// CR 702.194a (tap untapped *creatures*); Kaito's text ("During your turn, as
/// long as Kaito has one or more loyalty counters on him, he's a 3/4 Ninja creature").
#[test]
fn m45e_kaito_on_the_opponents_turn_cant_be_tapped_for_teamwork() {
    let NayBoard {
        mut runner,
        nay,
        beavers,
        siren,
        ..
    } = nay_board();
    move_to_hand(&mut runner, siren);
    let kaito = add_card_to_hand_after_build(&mut runner, P1, "Kaito, Bane of Nightmares");
    hand_to_battlefield(&mut runner, kaito);
    let obj = runner.state_mut().objects.get_mut(&kaito).unwrap();
    obj.loyalty = Some(4);
    obj.counters
        .insert(engine::types::counter::CounterType::Loyalty, 4);
    engine::game::layers::evaluate_layers(runner.state_mut());
    assert_eq!(zone(&runner, kaito), Zone::Battlefield);
    assert_eq!(runner.state().active_player, P0, "it's B's turn");
    assert!(
        !is_creature(&runner, kaito),
        "Kaito isn't a creature on B's turn"
    );
    // Control: on A's turn the same Kaito is a creature.
    let mut a_turn = GameRunner::from_state(runner.state().clone());
    a_turn.state_mut().active_player = P1;
    a_turn.state_mut().layers_dirty.mark_full();
    engine::game::layers::evaluate_layers(a_turn.state_mut());
    assert!(
        is_creature(&a_turn, kaito),
        "control: Kaito is a creature on A's turn"
    );
    assert!(
        !teamwork_offered(&runner, nay),
        "Kaito can't help pay teamwork, so it isn't offered"
    );
    let _ = cast_nay(&mut runner, nay, Some(vec![kaito, beavers]));
    assert!(!tapped(&runner, kaito) && !tapped(&runner, beavers));
    assert_eq!(resolve_to_tax(&mut runner), 2);
}

/// M45(e): an Enduring Curiosity that died and came back is an enchantment,
/// not a creature, so it can't help pay teamwork (with Dream Beavers, total
/// power would otherwise be 5): teamwork isn't offered and the tax stays {2}.
/// Setup: the Curiosity starts with three -1/-1 counters, so it dies to the
/// first state-based action check and its own trigger returns it.
/// CR 702.194a + CR 704.5f + CR 205.1a. Enduring Curiosity rulings 2024-09-20.
#[test]
fn m45e_returned_enduring_curiosity_cant_be_tapped_for_teamwork() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let islands = add_lands(&mut scenario, P0, &["Island", "Island", "Island"]);
    scenario.add_real_card(P0, HALL, Zone::Battlefield, db);
    scenario.add_real_card(P0, TABLET, Zone::Battlefield, db);
    let stock_up = scenario.add_real_card(P0, "Stock Up", Zone::Hand, db);
    for _ in 0..6 {
        scenario.add_real_card(P0, "Island", Zone::Library, db);
    }
    add_lands(&mut scenario, P1, &["Island", "Swamp"]);
    let beavers = scenario.add_real_card(P1, "Dream Beavers", Zone::Battlefield, db);
    let curiosity = scenario.add_real_card(P1, "Enduring Curiosity", Zone::Battlefield, db);
    scenario.with_counter(
        curiosity,
        engine::types::counter::CounterType::Minus1Minus1,
        3,
    );
    let nay = scenario.add_real_card(P1, "We Say Thee Nay!", Zone::Hand, db);
    let mut runner = scenario.build();
    cast(
        &mut runner,
        stock_up,
        Cast {
            pay: islands.iter().map(|&i| (i, ManaType::Blue, None)).collect(),
            ..Default::default()
        },
    )
    .expect("B casts Stock Up with three Islands");
    // The 1/0 Curiosity dies; its return trigger resolves above Stock Up.
    for _ in 0..10 {
        if runner.state().stack.len() <= 1 {
            break;
        }
        runner.act(GameAction::PassPriority).expect("pass");
    }
    assert!(on_stack(&runner, stock_up), "Stock Up is still waiting");
    engine::game::layers::evaluate_layers(runner.state_mut());
    let returned = battlefield_named(&runner, "Enduring Curiosity");
    assert_eq!(returned.len(), 1, "Enduring Curiosity came back");
    let returned = returned[0];
    assert!(!is_creature(&runner, returned), "it's not a creature");
    assert!(runner.state().objects[&returned]
        .card_types
        .core_types
        .contains(&engine::types::card_type::CoreType::Enchantment));
    runner.act(GameAction::PassPriority).expect("B passes");
    assert!(matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P1));
    assert!(
        !teamwork_offered(&runner, nay),
        "Beavers alone has power 1 and the Curiosity can't be tapped for teamwork"
    );
    let _ = cast_nay(&mut runner, nay, Some(vec![returned, beavers]));
    assert!(!tapped(&runner, returned) && !tapped(&runner, beavers));
    assert_eq!(resolve_to_tax(&mut runner), 2);
}

/// M45(f): tapped creatures can't be tapped for teamwork.
/// CR 702.194a + CR 701.26a (only untapped permanents can be tapped).
#[test]
fn m45f_tapped_creatures_cant_pay_teamwork() {
    let NayBoard {
        mut runner,
        nay,
        beavers,
        siren,
        ..
    } = nay_board();
    runner.state_mut().objects.get_mut(&beavers).unwrap().tapped = true;
    assert!(
        !teamwork_offered(&runner, nay),
        "only Siren (power 1) is untapped, so teamwork isn't offered"
    );
    let _ = cast_nay(&mut runner, nay, Some(vec![beavers, siren]));
    assert!(!tapped(&runner, siren));
    assert_eq!(resolve_to_tax(&mut runner), 2);
}

/// Whether starting to cast Nay offers the teamwork additional cost (probed on a copy).
fn teamwork_offered(runner: &GameRunner, nay: ObjectId) -> bool {
    let mut probe = GameRunner::from_state(runner.state().clone());
    let card_id = probe.state().objects[&nay].card_id;
    probe
        .act(GameAction::CastSpell {
            object_id: nay,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Nay can be cast");
    matches!(
        probe.state().waiting_for,
        WaitingFor::OptionalCostChoice { .. }
    )
}

/// Move a permanent to its owner's hand (setup only).
fn move_to_hand(runner: &mut GameRunner, id: ObjectId) {
    let owner = runner.state().objects[&id].owner;
    let state = runner.state_mut();
    engine::game::zones::remove_from_zone(state, id, Zone::Battlefield, owner);
    engine::game::zones::add_to_zone(state, id, Zone::Hand, owner);
    state.objects.get_mut(&id).unwrap().zone = Zone::Hand;
}

// ---------------------------------------------------------------------------
// M46 Cavern of Souls: spending restriction and "can't be countered"
// ---------------------------------------------------------------------------

/// Play Cavern of Souls from hand (land drop) and name `creature_type` through
/// the real as-enters choice. CR 614.1c / CR 614.12a.
fn play_cavern(runner: &mut GameRunner, cavern: ObjectId, creature_type: &str) {
    let card_id = runner.state().objects[&cavern].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: cavern,
            card_id,
        })
        .expect("play Cavern of Souls");
    for _ in 0..4 {
        match &runner.state().waiting_for {
            WaitingFor::NamedChoice { .. } => {
                runner
                    .act(GameAction::ChooseOption {
                        choice: creature_type.to_string(),
                    })
                    .expect("name the creature type");
            }
            WaitingFor::ReplacementChoice { .. } => {
                runner
                    .act(GameAction::ChooseReplacement { index: 0 })
                    .expect("apply the as-enters choice");
            }
            _ => break,
        }
    }
    assert_eq!(zone(runner, cavern), Zone::Battlefield);
    assert!(
        runner.state().objects[&cavern].chosen_attributes.contains(
            &engine::types::ability::ChosenAttribute::CreatureType(creature_type.to_string())
        ),
        "Cavern named {creature_type}: {:?}",
        runner.state().objects[&cavern].chosen_attributes
    );
}

struct CavernBoard {
    runner: GameRunner,
    cavern: ObjectId,
    lands: Vec<ObjectId>,
    spell: ObjectId,
    nml: ObjectId,
    elves: ObjectId,
}

/// A (P0): Cavern of Souls (played now, naming `creature_type`) + `lands`; `spell` in hand.
/// B (P1): Plains + Island (No More Lies in hand), Llanowar Elves.
fn cavern_board(creature_type: &str, lands: &[&str], spell: &str) -> CavernBoard {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let cavern = scenario.add_real_card(P0, "Cavern of Souls", Zone::Hand, db);
    let lands = add_lands(&mut scenario, P0, lands);
    let spell = scenario.add_real_card(P0, spell, Zone::Hand, db);
    add_lands(&mut scenario, P1, &["Plains", "Island"]);
    let nml = scenario.add_real_card(P1, "No More Lies", Zone::Hand, db);
    let elves = scenario.add_real_card(P1, "Llanowar Elves", Zone::Battlefield, db);
    for _ in 0..4 {
        scenario.add_real_card(P0, "Island", Zone::Library, db);
    }
    for _ in 0..4 {
        scenario.add_real_card(P1, "Island", Zone::Library, db);
    }
    let mut runner = scenario.build();
    finish_lands(&mut runner, &lands);
    // A real game seeds the creature-type vocabulary from the card database at
    // game start (CR 205.3m); the scenario harness doesn't, so do it here.
    runner.state_mut().all_creature_types = db.creature_type_vocabulary().to_vec();
    play_cavern(&mut runner, cavern, creature_type);
    CavernBoard {
        runner,
        cavern,
        lands,
        spell,
        nml,
        elves,
    }
}

/// P0 passes with `spell` on the stack; P1 casts No More Lies on it.
fn no_more_lies_on(runner: &mut GameRunner, nml: ObjectId, spell: ObjectId) -> Result<(), String> {
    runner.act(GameAction::PassPriority).expect("A passes");
    assert!(matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P1));
    cast(
        runner,
        nml,
        Cast {
            targets: vec![TargetRef::Object(spell)],
            ..Default::default()
        },
    )
}

/// M46(a), Dimir Control vs counterspell decks: Deceit evoked with Cavern
/// (Elemental) colored {U} + Island {U}: No More Lies may target it, but it
/// can't be countered whether or not A pays; it resolves and, {U}{U} having been
/// spent, the bounce triggers.
/// Cavern: "that spell can't be countered". CR 101.2 + CR 106.6 + CR 400.7d. Cavern rulings 2023-11-10.
#[test]
fn m46a_cavern_evoked_deceit_cant_be_countered_and_still_bounces() {
    let CavernBoard {
        mut runner,
        cavern,
        lands,
        spell: deceit,
        nml,
        elves,
    } = cavern_board("Elemental", &["Island"], DECEIT);
    cast(
        &mut runner,
        deceit,
        Cast {
            alternative: Some(AlternativeCastDecision::Alternative),
            pay: vec![
                (cavern, ManaType::Blue, Some(true)),
                (lands[0], ManaType::Blue, None),
            ],
            ..Default::default()
        },
    )
    .expect("Cavern's {U} pays an Elemental creature spell");
    no_more_lies_on(&mut runner, nml, deceit)
        .expect("No More Lies may target the uncounterable spell");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            resolve_order: vec![UU, EVOKE_SAC],
            targets: vec![TargetRef::Object(elves)],
            unless: vec![false],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(zone(&runner, nml), Zone::Graveyard);
    assert!(
        offered(&trace, UU),
        "{{U}}{{U}} was spent, the bounce triggers: {trace:?}"
    );
    assert_eq!(zone(&runner, elves), Zone::Hand, "Elves bounced");
    assert_eq!(
        zone(&runner, deceit),
        Zone::Graveyard,
        "Deceit resolved, then the evoke sacrifice"
    );
}

/// M46(b): Cavern (Elemental) colored mana can't pay for Superior Spider-Man:
/// the spell is a Spider Human Hero (it would only *enter* as a copy).
/// CR 106.6 + CR 601.2h.
#[test]
fn m46b_cavern_elemental_colored_mana_cant_pay_for_spider_man() {
    let CavernBoard {
        mut runner,
        cavern,
        lands,
        spell: ssm,
        ..
    } = cavern_board("Elemental", &["Island", "Swamp", "Swamp"], SSM);
    let r = cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (cavern, ManaType::Blue, Some(true)),
                (lands[0], ManaType::Blue, None),
                (lands[1], ManaType::Black, None),
                (lands[2], ManaType::Black, None),
            ],
            ..Default::default()
        },
    );
    assert!(
        r.is_err(),
        "Cavern (Elemental) colored mana can't pay for Spider-Man, got {r:?}"
    );
    let _ = runner.act(GameAction::CancelCast);
    assert_eq!(zone(&runner, ssm), Zone::Hand);
}

/// M46(b): Cavern's {C} may pay Spider-Man's generic cost; the spell is then
/// counterable: No More Lies (A can't pay) exiles it.
/// CR 106.6 + CR 118.12a; Cavern rulings 2023-11-10.
#[test]
fn m46b_cavern_colorless_for_spider_man_leaves_him_counterable() {
    let CavernBoard {
        mut runner,
        cavern,
        lands,
        spell: ssm,
        nml,
        ..
    } = cavern_board("Elemental", &["Island", "Swamp", "Swamp"], SSM);
    cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (cavern, ManaType::Colorless, Some(false)),
                (lands[0], ManaType::Blue, None),
                (lands[1], ManaType::Black, None),
                (lands[2], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Cavern's {C} pays generic");
    no_more_lies_on(&mut runner, nml, ssm).expect("No More Lies targets Spider-Man");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            unless: vec![false],
            copy: Some(None),
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(
        zone(&runner, ssm),
        Zone::Exile,
        "countered and exiled by No More Lies"
    );
}

/// M46(c): Cavern naming Spider: its colored mana pays for Superior Spider-Man
/// and he can't be countered.
/// CR 106.6 + CR 101.2; Cavern rulings 2023-11-10.
#[test]
fn m46c_cavern_spider_casts_spider_man_uncounterably() {
    let CavernBoard {
        mut runner,
        cavern,
        lands,
        spell: ssm,
        nml,
        ..
    } = cavern_board("Spider", &["Island", "Swamp", "Swamp"], SSM);
    cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (cavern, ManaType::Blue, Some(true)),
                (lands[0], ManaType::Blue, None),
                (lands[1], ManaType::Black, None),
                (lands[2], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Cavern (Spider) pays for Spider-Man");
    no_more_lies_on(&mut runner, nml, ssm).expect("No More Lies may target him");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            unless: vec![false],
            copy: Some(None),
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(
        zone(&runner, ssm),
        Zone::Battlefield,
        "he can't be countered"
    );
}

/// M46(d): Cavern's colored mana can't pay for a noncreature spell (Requiting Hex).
/// CR 106.6.
#[test]
fn m46d_cavern_colored_mana_cant_pay_for_requiting_hex() {
    let CavernBoard {
        mut runner,
        cavern,
        spell: hex,
        elves,
        ..
    } = cavern_board("Elf", &[], "Requiting Hex");
    let r = cast(
        &mut runner,
        hex,
        Cast {
            targets: vec![TargetRef::Object(elves)],
            pay: vec![(cavern, ManaType::Black, Some(true))],
            ..Default::default()
        },
    );
    assert!(
        r.is_err(),
        "Cavern's colored mana can't pay a noncreature spell, got {r:?}"
    );
    let _ = runner.act(GameAction::CancelCast);
    assert_eq!(zone(&runner, hex), Zone::Hand);
    assert_eq!(zone(&runner, elves), Zone::Battlefield);
}

/// M46(d): Cavern's colored mana can't pay an activated ability (Great Hall's {5}).
/// With Cavern's {U}, three Islands and Great Hall's own {C} (the {5} has no {T},
/// so Great Hall may tap itself for mana) there are exactly five mana, four of
/// them allowed: the restriction is what stops the payment.
/// CR 106.6 + CR 602.2b.
#[test]
fn m46d_cavern_colored_mana_cant_pay_an_activated_ability() {
    let CavernBoard {
        mut runner,
        cavern,
        lands,
        ..
    } = cavern_board(
        "Wizard",
        &["Great Hall of the Biblioplex", "Island", "Island", "Island"],
        "Stock Up",
    );
    let hall = lands[0];
    runner
        .act(GameAction::ActivateAbility {
            source_id: hall,
            ability_index: 2,
            payment_mode: CastPaymentMode::Manual,
        })
        .expect("the animation activation begins");
    tap(&mut runner, cavern, ManaType::Blue, Some(true))
        .expect("Cavern may be tapped for colored mana");
    for &l in &lands[1..] {
        tap(&mut runner, l, ManaType::Blue, None).unwrap();
    }
    tap(&mut runner, hall, ManaType::Colorless, Some(false)).expect("Great Hall's own {C}");
    assert_eq!(pool(&runner, P0), 5, "reach guard: five mana floating");
    let finalize = runner.act(GameAction::PassPriority);
    assert!(
        finalize.is_err() || matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }),
        "Cavern's colored mana can't pay an ability; got {finalize:?} / {:?}",
        runner.state().waiting_for
    );
    let _ = runner.act(GameAction::CancelCast);
    assert!(runner.state().stack.is_empty());
    assert!(!is_creature(&runner, hall));
}

/// M46(d): Cavern's colored mana can't pay No More Lies' {3}: with only Cavern's
/// colored mana and two Islands' mana floating, A can't pay and the spell is
/// exiled; all three mana stay in A's pool. Phase takes A's "pay" as not
/// paying (see `answer_pay_to_unpayable_unless`).
/// CR 106.6 + CR 118.12a + CR 118.3.
#[test]
fn m46d_cavern_colored_mana_cant_pay_no_more_lies_tax() {
    let CavernBoard {
        mut runner,
        cavern,
        lands,
        spell: stock_up,
        nml,
        ..
    } = cavern_board(
        "Elf",
        &["Island", "Island", "Island", "Island", "Island"],
        "Stock Up",
    );
    cast(
        &mut runner,
        stock_up,
        Cast {
            pay: lands[..3]
                .iter()
                .map(|&l| (l, ManaType::Blue, None))
                .collect(),
            ..Default::default()
        },
    )
    .expect("Stock Up with three Islands");
    no_more_lies_on(&mut runner, nml, stock_up).expect("No More Lies on Stock Up");
    let w = settle(&mut runner);
    assert!(
        matches!(w, WaitingFor::UnlessPayment { player, .. } if player == P0),
        "{w:?}"
    );
    tap(&mut runner, cavern, ManaType::Blue, Some(true)).expect("Cavern may be tapped");
    tap(&mut runner, lands[3], ManaType::Blue, None).unwrap();
    tap(&mut runner, lands[4], ManaType::Blue, None).unwrap();
    assert_eq!(pool(&runner, P0), 3, "reach guard: three {{U}} floating");
    let hand_before = hand_size(&runner, P0);
    answer_pay_to_unpayable_unless(&mut runner);
    assert_eq!(pool(&runner, P0), 3, "none of the mana is spent on the tax");
    assert_eq!(life(&runner, P0), 20);
    settle(&mut runner);
    assert_eq!(zone(&runner, stock_up), Zone::Exile, "countered and exiled");
    assert_eq!(
        hand_size(&runner, P0),
        hand_before,
        "Stock Up didn't resolve"
    );
}

/// M46(e): Jeskai Revelation may return a Cavern-cast (uncounterable) spell to
/// its owner's hand: that isn't countering it.
/// CR 101.2 + CR 701.6a; Jeskai Revelation ruling 2025-04-04.
#[test]
fn m46e_jeskai_revelation_returns_a_cavern_cast_spell_to_hand() {
    let db = shared_card_db().expect("card data");
    let CavernBoard {
        mut runner,
        cavern,
        lands,
        spell: deceit,
        ..
    } = cavern_board("Elemental", &["Island"], DECEIT);
    let revelation = add_card_to_hand_after_build(&mut runner, P1, "Jeskai Revelation");
    for name in ["Island", "Mountain", "Plains", "Plains", "Island"] {
        let id = add_card_to_hand_after_build(&mut runner, P1, name);
        hand_to_battlefield(&mut runner, id);
    }
    let _ = db;
    cast(
        &mut runner,
        deceit,
        Cast {
            alternative: Some(AlternativeCastDecision::Alternative),
            pay: vec![
                (cavern, ManaType::Blue, Some(true)),
                (lands[0], ManaType::Blue, None),
            ],
            ..Default::default()
        },
    )
    .expect("Deceit evoked with Cavern");
    runner.act(GameAction::PassPriority).expect("A passes");
    cast(
        &mut runner,
        revelation,
        Cast {
            targets: vec![TargetRef::Object(deceit), TargetRef::Player(P0)],
            ..Default::default()
        },
    )
    .expect("Jeskai Revelation targets the uncounterable spell");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(
        zone(&runner, deceit),
        Zone::Hand,
        "returned to its owner's hand"
    );
}

/// M46(f): automatic payment of a noncreature spell must use Cavern only for
/// {C}: Three Steps Ahead (draw mode, {U}+{2}) auto-paid from Cavern, Island,
/// Swamp gets no "can't be countered" and is exiled by No More Lies.
/// CR 106.6 + CR 702.172a.
#[test]
fn m46f_auto_payment_of_a_noncreature_spell_uses_cavern_for_colorless_only() {
    let CavernBoard {
        mut runner,
        cavern,
        spell: tsa,
        nml,
        ..
    } = cavern_board("Elemental", &["Island", "Swamp"], "Three Steps Ahead");
    cast(
        &mut runner,
        tsa,
        Cast {
            modes: Some(vec![2]),
            ..Default::default()
        },
    )
    .expect("auto payment finds Island {U} + Cavern {C} + Swamp");
    assert!(tapped(&runner, cavern));
    no_more_lies_on(&mut runner, nml, tsa).expect("No More Lies on Three Steps Ahead");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            unless: vec![false],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(
        zone(&runner, tsa),
        Zone::Exile,
        "counterable: no Cavern grant"
    );
}

// ---------------------------------------------------------------------------
// M22 "Can't be countered", ward, and No More Lies' exile
// ---------------------------------------------------------------------------

/// P0 = caster ("B" in (a)/(b)/(e), "A" in (c)/(d)/(f)/(g)); P1 = the other player.
fn board(
    p0: &[&str],
    p0_hand: &[&str],
    p1: &[&str],
    p1_hand: &[&str],
) -> (
    GameRunner,
    Vec<ObjectId>,
    Vec<ObjectId>,
    Vec<ObjectId>,
    Vec<ObjectId>,
) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let a = add_lands(&mut scenario, P0, p0);
    let ah: Vec<ObjectId> = p0_hand
        .iter()
        .map(|n| scenario.add_real_card(P0, n, Zone::Hand, db))
        .collect();
    let b = add_lands(&mut scenario, P1, p1);
    let bh: Vec<ObjectId> = p1_hand
        .iter()
        .map(|n| scenario.add_real_card(P1, n, Zone::Hand, db))
        .collect();
    for p in [P0, P1] {
        for _ in 0..6 {
            scenario.add_real_card(p, "Island", Zone::Library, db);
        }
    }
    let mut runner = scenario.build();
    finish_lands(&mut runner, &a);
    finish_lands(&mut runner, &b);
    engine::game::layers::evaluate_layers(runner.state_mut());
    (runner, a, ah, b, bh)
}

/// The ward trigger resolves into an "unless pays" prompt for `payer`.
fn to_ward_prompt(runner: &mut GameRunner, payer: PlayerId) -> engine::types::ability::AbilityCost {
    let w = settle(runner);
    let WaitingFor::UnlessPayment { player, cost, .. } = w else {
        panic!("CR 702.21a: ward asks the caster to pay, got {w:?}");
    };
    assert_eq!(player, payer);
    cost
}

/// M22(a), Dimir Control / Selesnya / Azorius Momo vs 4c Control: B casts
/// Inevitable Defeat ("can't be countered") at A's Emeritus of Ideation (ward {2})
/// and doesn't pay: ward's counter does nothing; Emeritus is exiled, A 17, B 23.
/// CR 702.21a + CR 101.2. Ruling: Hexing Squelcher 2025-11-17 (uncounterable
/// spells can be targeted; ward's other effects still happen).
#[test]
fn m22a_inevitable_defeat_ignores_ward_counter() {
    let (mut runner, _, hand, b, _) = board(
        &["Plains", "Swamp", "Mountain", "Island"],
        &["Inevitable Defeat"],
        &[],
        &[],
    );
    let _ = b;
    let emeritus = add_card_to_hand_after_build(&mut runner, P1, "Emeritus of Ideation");
    hand_to_battlefield(&mut runner, emeritus);
    cast(
        &mut runner,
        hand[0],
        Cast {
            targets: vec![TargetRef::Object(emeritus)],
            ..Default::default()
        },
    )
    .expect("Inevitable Defeat targets the warded creature");
    to_ward_prompt(&mut runner, P0);
    runner
        .act(GameAction::PayUnlessCost { pay: false })
        .expect("B doesn't pay");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(zone(&runner, emeritus), Zone::Exile);
    assert_eq!(life(&runner, P1), 17);
    assert_eq!(life(&runner, P0), 23);
}

/// M22(b): Get Lost with exactly two lands: B can't pay ward {2}; Get Lost is
/// countered; Emeritus stays; no Map tokens. Phase takes B's "pay" as not
/// paying (see `answer_pay_to_unpayable_unless`); B pays no life and makes no
/// mana. CR 702.21a + CR 118.3.
#[test]
fn m22b_get_lost_is_countered_by_ward_when_b_cant_pay() {
    let (mut runner, _, hand, _, _) = board(&["Plains", "Island"], &["Get Lost"], &[], &[]);
    let emeritus = add_card_to_hand_after_build(&mut runner, P1, "Emeritus of Ideation");
    hand_to_battlefield(&mut runner, emeritus);
    cast(
        &mut runner,
        hand[0],
        Cast {
            targets: vec![TargetRef::Object(emeritus)],
            ..Default::default()
        },
    )
    .expect("Get Lost on Emeritus");
    to_ward_prompt(&mut runner, P0);
    answer_pay_to_unpayable_unless(&mut runner);
    assert_eq!(pool(&runner, P0), 0);
    assert_eq!(life(&runner, P0), 20);
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(
        zone(&runner, hand[0]),
        Zone::Graveyard,
        "Get Lost countered"
    );
    assert_eq!(zone(&runner, emeritus), Zone::Battlefield);
    assert!(
        battlefield_named(&runner, "Map").is_empty(),
        "no Map tokens"
    );
}

/// Index of Kaito's loyalty ability with the given loyalty change.
fn kaito_ability(runner: &GameRunner, kaito: ObjectId, amount: i32) -> usize {
    runner.state().objects[&kaito]
        .abilities
        .iter()
        .position(|a| matches!(&a.cost, Some(engine::types::ability::AbilityCost::Loyalty { amount: n }) if *n == amount))
        .expect("Kaito loyalty ability")
}

fn kaito_minus_two_on_emeritus(pay: bool) -> (GameRunner, ObjectId, ObjectId) {
    let (mut runner, _, _, _, _) = board(&["Island", "Swamp"], &[], &[], &[]);
    let kaito = add_card_to_hand_after_build(&mut runner, P0, "Kaito, Bane of Nightmares");
    hand_to_battlefield(&mut runner, kaito);
    runner.state_mut().objects.get_mut(&kaito).unwrap().loyalty = Some(4);
    runner
        .state_mut()
        .objects
        .get_mut(&kaito)
        .unwrap()
        .counters
        .insert(engine::types::counter::CounterType::Loyalty, 4);
    let emeritus = add_card_to_hand_after_build(&mut runner, P1, "Emeritus of Ideation");
    hand_to_battlefield(&mut runner, emeritus);
    engine::game::layers::evaluate_layers(runner.state_mut());
    let idx = kaito_ability(&runner, kaito, -2);
    runner
        .act(GameAction::ActivateAbility {
            source_id: kaito,
            ability_index: idx,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Kaito -2");
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TargetSelection { .. }
    ) {
        runner
            .act(GameAction::ChooseTarget {
                target: Some(TargetRef::Object(emeritus)),
            })
            .expect("target Emeritus");
    }
    assert_eq!(
        runner.state().objects[&kaito].loyalty,
        Some(2),
        "loyalty cost paid"
    );
    to_ward_prompt(&mut runner, P0);
    runner
        .act(GameAction::PayUnlessCost { pay })
        .expect("ward answer");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    (runner, kaito, emeritus)
}

/// M22(c): ward vs an ability: A's Kaito [-2] targets B's Emeritus and A
/// doesn't pay {2}: the ability is countered, Kaito stays at 2 loyalty, and
/// Emeritus is untapped with no stun counters.
/// CR 702.21a + CR 701.6b (costs aren't refunded) + CR 606.4 (the loyalty cost is paid on activation).
#[test]
fn m22c_kaito_minus_two_countered_by_ward_keeps_loyalty_paid() {
    let (runner, kaito, emeritus) = kaito_minus_two_on_emeritus(false);
    assert_eq!(runner.state().objects[&kaito].loyalty, Some(2));
    assert!(!tapped(&runner, emeritus));
    assert_eq!(
        runner.state().objects[&emeritus]
            .counters
            .get(&engine::types::counter::CounterType::Stun)
            .copied()
            .unwrap_or(0),
        0
    );
}

/// M22(c): A pays ward {2}: Emeritus is tapped with two stun counters.
/// CR 702.21a + CR 118.12a.
#[test]
fn m22c_kaito_minus_two_with_ward_paid_taps_and_stuns() {
    let (runner, kaito, emeritus) = kaito_minus_two_on_emeritus(true);
    assert_eq!(runner.state().objects[&kaito].loyalty, Some(2));
    assert!(tapped(&runner, emeritus));
    assert_eq!(
        runner.state().objects[&emeritus]
            .counters
            .get(&engine::types::counter::CounterType::Stun)
            .copied()
            .unwrap_or(0),
        2
    );
}

/// M22(c), the same rule with a planeswalker that is never a creature: ward
/// counters a loyalty ability too. A's The Theorist, Jace Beleren uses [-2] on
/// B's Emeritus of Ideation (ward {2}) and A doesn't pay: the ability is
/// countered, Emeritus stays, and Jace's loyalty stays paid (3 -> 1).
/// Supplements the two Kaito tests above.
/// CR 702.21a + CR 701.6b (no refund) + CR 606.4.
#[test]
fn m22c_ward_counters_jaces_minus_two_and_the_loyalty_stays_paid() {
    let (mut runner, _, _, _, _) = board(&["Island", "Swamp"], &[], &[], &[]);
    let jace = add_card_to_hand_after_build(&mut runner, P0, "The Theorist, Jace Beleren");
    hand_to_battlefield(&mut runner, jace);
    let obj = runner.state_mut().objects.get_mut(&jace).unwrap();
    obj.loyalty = Some(3);
    obj.counters
        .insert(engine::types::counter::CounterType::Loyalty, 3);
    let emeritus = add_card_to_hand_after_build(&mut runner, P1, "Emeritus of Ideation");
    hand_to_battlefield(&mut runner, emeritus);
    engine::game::layers::evaluate_layers(runner.state_mut());
    let idx = kaito_ability(&runner, jace, -2);
    runner
        .act(GameAction::ActivateAbility {
            source_id: jace,
            ability_index: idx,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Jace -2");
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TargetSelection { .. }
    ) {
        runner
            .act(GameAction::ChooseTarget {
                target: Some(TargetRef::Object(emeritus)),
            })
            .expect("target Emeritus");
    }
    assert_eq!(
        runner.state().objects[&jace].loyalty,
        Some(1),
        "loyalty cost paid"
    );
    to_ward_prompt(&mut runner, P0);
    runner
        .act(GameAction::PayUnlessCost { pay: false })
        .expect("A doesn't pay ward");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(
        zone(&runner, emeritus),
        Zone::Battlefield,
        "the ability was countered"
    );
    assert_eq!(runner.state().objects[&jace].loyalty, Some(1));
}

fn hex_on_amalia(blight: bool, pay_life: bool) -> (GameRunner, ObjectId, ObjectId, ObjectId) {
    let (mut runner, _, hand, _, _) = board(&["Swamp"], &["Requiting Hex"], &[], &[]);
    let vampire = add_card_to_hand_after_build(&mut runner, P0, "Salt Vampire");
    hand_to_battlefield(&mut runner, vampire);
    let amalia = add_card_to_hand_after_build(&mut runner, P1, "Amalia Benavides Aguirre");
    hand_to_battlefield(&mut runner, amalia);
    engine::game::layers::evaluate_layers(runner.state_mut());
    cast(
        &mut runner,
        hand[0],
        Cast {
            optional_costs: vec![blight],
            cost_objects: vec![vampire],
            targets: vec![TargetRef::Object(amalia)],
            ..Default::default()
        },
    )
    .expect("Requiting Hex on Amalia");
    let cost = to_ward_prompt(&mut runner, P0);
    assert!(
        matches!(cost, engine::types::ability::AbilityCost::PayLife { .. }),
        "{cost:?}"
    );
    runner
        .act(GameAction::PayUnlessCost { pay: pay_life })
        .expect("ward answer");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    (runner, hand[0], amalia, vampire)
}

fn minus_counters(runner: &GameRunner, id: ObjectId) -> u32 {
    runner.state().objects[&id]
        .counters
        .get(&engine::types::counter::CounterType::Minus1Minus1)
        .copied()
        .unwrap_or(0)
}

/// M22(d): Requiting Hex on Amalia (ward: pay 3 life): A pays 3 life: Amalia
/// destroyed, A 17. CR 702.21a + CR 118.12a + CR 119.4.
#[test]
fn m22d_requiting_hex_paying_amalias_ward_life() {
    let (runner, _hex, amalia, _) = hex_on_amalia(false, true);
    assert_eq!(zone(&runner, amalia), Zone::Graveyard);
    assert_eq!(life(&runner, P0), 17);
}

/// M22(d): A declines: Hex is countered, Amalia stays, A 20. CR 702.21a.
#[test]
fn m22d_requiting_hex_declining_amalias_ward_is_countered() {
    let (runner, hex, amalia, _) = hex_on_amalia(false, false);
    assert_eq!(zone(&runner, amalia), Zone::Battlefield);
    assert_eq!(zone(&runner, hex), Zone::Graveyard);
    assert_eq!(life(&runner, P0), 20);
}

/// M22(d) with blight: the -1/-1 counter stays on A's creature either way; A
/// gains 2 only if Hex resolved (17 + 2 = 19).
/// CR 701.68a + CR 701.6b (no refund of costs). Ruling: Requiting Hex 2025-11-17.
#[test]
fn m22d_blighted_hex_paying_ward_gains_two() {
    let (runner, _hex, amalia, vampire) = hex_on_amalia(true, true);
    assert_eq!(zone(&runner, amalia), Zone::Graveyard);
    assert_eq!(minus_counters(&runner, vampire), 1);
    assert_eq!(life(&runner, P0), 19);
}

#[test]
fn m22d_blighted_hex_declining_ward_keeps_the_counter_and_gains_nothing() {
    let (runner, hex, amalia, vampire) = hex_on_amalia(true, false);
    assert_eq!(zone(&runner, amalia), Zone::Battlefield);
    assert_eq!(zone(&runner, hex), Zone::Graveyard);
    assert_eq!(
        minus_counters(&runner, vampire),
        1,
        "CR 701.6b: the blight isn't refunded"
    );
    assert_eq!(life(&runner, P0), 20);
}

/// Board for M22(e): B (P0) has Tablet, Great Hall, Mountain, Island; A (P1) has Emeritus.
/// B casts Sear with Mountain + Island at Emeritus; ward asks B for {2}.
fn sear_into_ward() -> (GameRunner, ObjectId, ObjectId, ObjectId, ObjectId) {
    let (mut runner, lands, hand, _, _) = board(&["Mountain", "Island", HALL], &["Sear"], &[], &[]);
    let tablet = add_card_to_hand_after_build(&mut runner, P0, TABLET);
    hand_to_battlefield(&mut runner, tablet);
    let emeritus = add_card_to_hand_after_build(&mut runner, P1, "Emeritus of Ideation");
    hand_to_battlefield(&mut runner, emeritus);
    engine::game::layers::evaluate_layers(runner.state_mut());
    cast(
        &mut runner,
        hand[0],
        Cast {
            targets: vec![TargetRef::Object(emeritus)],
            pay: vec![
                (lands[0], ManaType::Red, None),
                (lands[1], ManaType::Blue, None),
            ],
            ..Default::default()
        },
    )
    .expect("Sear at Emeritus");
    let cost = to_ward_prompt(&mut runner, P0);
    assert!(
        matches!(cost, engine::types::ability::AbilityCost::Mana { .. }),
        "{cost:?}"
    );
    (runner, hand[0], emeritus, lands[2], tablet)
}

fn finish_ward(runner: &mut GameRunner) {
    if matches!(runner.state().waiting_for, WaitingFor::UnlessPayment { .. }) {
        runner
            .act(GameAction::PayUnlessCost { pay: false })
            .expect("decline");
    }
    let (trace, end) = drive(runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
}

/// M22(e): ward {2} can't be paid with Tablet's restricted {R}{R} (ward's payment
/// isn't casting an instant or sorcery): Sear is countered and the {R}{R}
/// stays in B's pool. Phase takes B's "pay" as not paying (see
/// `answer_pay_to_unpayable_unless`).
/// CR 106.6 + CR 702.21a + CR 118.3.
#[test]
fn m22e_ward_cant_be_paid_with_tablets_restricted_rr() {
    let (mut runner, sear, emeritus, hall, tablet) = sear_into_ward();
    runner.state_mut().objects.get_mut(&hall).unwrap().tapped = true;
    tap(&mut runner, tablet, ManaType::Red, Some(true)).expect("Tablet may be tapped for {R}{R}");
    assert_eq!(pool(&runner, P0), 2, "reach guard: {{R}}{{R}} floating");
    answer_pay_to_unpayable_unless(&mut runner);
    assert_eq!(
        pool(&runner, P0),
        2,
        "the restricted {{R}}{{R}} isn't spent on ward"
    );
    assert_eq!(life(&runner, P0), 20);
    finish_ward(&mut runner);
    assert_eq!(zone(&runner, sear), Zone::Graveyard);
    assert_eq!(
        runner.state().objects[&emeritus].damage_marked,
        0,
        "Sear was countered"
    );
}

/// M22(e): nor with Great Hall's restricted colored mana: with Great Hall's {R}
/// (1 life already paid) and a Mountain's {R} floating, B can't pay ward {2};
/// both mana stay in B's pool and no more life is paid. Phase takes B's "pay"
/// as not paying (see `answer_pay_to_unpayable_unless`). CR 106.6 + CR 702.21a.
#[test]
fn m22e_ward_cant_be_paid_with_great_halls_restricted_mana() {
    let (mut runner, sear, emeritus, hall, tablet) = sear_into_ward();
    runner.state_mut().objects.get_mut(&tablet).unwrap().tapped = true;
    tap(&mut runner, hall, ManaType::Red, Some(true))
        .expect("Great Hall may be tapped for colored mana");
    let mountain_like = add_card_to_hand_after_build(&mut runner, P0, "Mountain");
    hand_to_battlefield(&mut runner, mountain_like);
    tap(&mut runner, mountain_like, ManaType::Red, None).expect("one more {R}");
    assert_eq!(pool(&runner, P0), 2, "reach guard: two {{R}} floating");
    assert_eq!(
        life(&runner, P0),
        19,
        "Great Hall's colored mana cost 1 life"
    );
    answer_pay_to_unpayable_unless(&mut runner);
    assert_eq!(pool(&runner, P0), 2, "neither {{R}} is spent on ward");
    assert_eq!(life(&runner, P0), 19);
    finish_ward(&mut runner);
    assert_eq!(zone(&runner, sear), Zone::Graveyard);
    assert_eq!(
        runner.state().objects[&emeritus].damage_marked,
        0,
        "Sear was countered"
    );
}

/// M22(e): Tablet's unrestricted {R} + Great Hall's {C} pay ward {2}; Sear deals 4.
/// CR 702.21a + CR 118.12a.
#[test]
fn m22e_ward_paid_with_tablet_r_and_hall_c() {
    let (mut runner, _sear, emeritus, hall, tablet) = sear_into_ward();
    tap(&mut runner, tablet, ManaType::Red, Some(false)).expect("Tablet {R}");
    tap(&mut runner, hall, ManaType::Colorless, Some(false)).expect("Great Hall {C}");
    runner
        .act(GameAction::PayUnlessCost { pay: true })
        .expect("legal ward payment");
    finish_ward(&mut runner);
    assert_eq!(
        runner.state().objects[&emeritus].damage_marked,
        4,
        "Sear resolved"
    );
    assert_eq!(life(&runner, P0), 20);
}

/// M22(e), automatic payment: "pay" with nothing tapped must find Tablet {R} +
/// Great Hall {C} and pay no life. CR 106.6 + CR 118.12a.
#[test]
fn m22e_ward_auto_paid_with_unrestricted_mana() {
    let (mut runner, _sear, emeritus, _hall, _tablet) = sear_into_ward();
    runner
        .act(GameAction::PayUnlessCost { pay: true })
        .expect("auto ward payment");
    finish_ward(&mut runner);
    assert_eq!(
        runner.state().objects[&emeritus].damage_marked,
        4,
        "Sear resolved"
    );
    assert_eq!(life(&runner, P0), 20, "no life paid to Great Hall");
}

fn daydream_vs_no_more_lies(pay: bool) -> (GameRunner, ObjectId) {
    let (mut runner, _, hand, _, bh) = board(
        &["Plains", "Island", "Island", "Island"],
        &["Daydream"],
        &["Plains", "Island"],
        &["No More Lies"],
    );
    let elves = add_card_to_hand_after_build(&mut runner, P0, "Llanowar Elves");
    hand_to_battlefield(&mut runner, elves);
    let lands: Vec<ObjectId> = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let o = &runner.state().objects[id];
            o.controller == P0 && o.name == "Plains"
        })
        .collect();
    cast(
        &mut runner,
        hand[0],
        Cast {
            targets: vec![TargetRef::Object(elves)],
            pay: vec![(lands[0], ManaType::White, None)],
            ..Default::default()
        },
    )
    .expect("Daydream on Elves");
    no_more_lies_on(&mut runner, bh[0], hand[0]).expect("No More Lies on Daydream");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            unless: vec![pay],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    (runner, hand[0])
}

/// M22(f): No More Lies on Daydream, A doesn't pay {3}: Daydream is exiled
/// (no flashback from the graveyard later). Card text: "exile it instead".
/// CR 614.1a + CR 118.12a.
#[test]
fn m22f_no_more_lies_exiles_daydream_when_unpaid() {
    let (runner, daydream) = daydream_vs_no_more_lies(false);
    assert_eq!(zone(&runner, daydream), Zone::Exile);
}

/// M22(f): A pays {3}: Daydream resolves and goes to the graveyard. CR 118.12a.
#[test]
fn m22f_no_more_lies_paid_daydream_resolves_to_graveyard() {
    let (runner, daydream) = daydream_vs_no_more_lies(true);
    assert_eq!(zone(&runner, daydream), Zone::Graveyard);
}

/// M22(f): No More Lies on a creature spell (A's Salt Vampire; A doesn't pay
/// {3}): the card is exiled, not put into the graveyard, so A's Superior
/// Spider-Man can't copy it later (he may still copy Deceit in A's graveyard;
/// choosing the exiled Vampire is refused).
/// No More Lies: "If that spell is countered this way, exile it instead of
/// putting it into its owner's graveyard." CR 701.6a + CR 614.1a.
#[test]
fn m22f_no_more_lies_exiles_a_creature_spell_so_spider_man_cant_copy_it() {
    let SsmBoard {
        mut runner,
        lands,
        ssm,
        deceit,
        hydra,
        elves_in_hand,
        ..
    } = ssm_board(
        &["Swamp", "Swamp", "Island", "Island", "Swamp", "Swamp"],
        P0,
    );
    let vampire = add_card_to_hand_after_build(&mut runner, P0, "Salt Vampire");
    let nml = add_card_to_hand_after_build(&mut runner, P1, "No More Lies");
    for n in ["Plains", "Island"] {
        let l = add_card_to_hand_after_build(&mut runner, P1, n);
        hand_to_battlefield(&mut runner, l);
    }
    cast(
        &mut runner,
        vampire,
        Cast {
            pay: vec![
                (lands[0], ManaType::Black, None),
                (lands[1], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Salt Vampire");
    no_more_lies_on(&mut runner, nml, vampire).expect("No More Lies on Salt Vampire");
    let w = settle(&mut runner);
    assert!(
        matches!(w, WaitingFor::UnlessPayment { player, .. } if player == P0),
        "{w:?}"
    );
    runner
        .act(GameAction::PayUnlessCost { pay: false })
        .expect("A doesn't pay");
    settle(&mut runner);
    assert_eq!(zone(&runner, vampire), Zone::Exile, "countered and exiled");
    cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (lands[2], ManaType::Blue, None),
                (lands[3], ManaType::Blue, None),
                (lands[4], ManaType::Black, None),
                (lands[5], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Spider-Man");
    let (trace, w) = drive(
        &mut runner,
        Answers {
            copy: Some(Some(vampire)),
            ..Default::default()
        },
    );
    let WaitingFor::CopyTargetChoice { valid_targets, .. } = w else {
        panic!("expected the copy choice, got {w:?} ({trace:?})");
    };
    assert!(
        !trace.refused.is_empty(),
        "choosing the exiled Salt Vampire is refused"
    );
    assert!(
        valid_targets.contains(&deceit) && !valid_targets.contains(&vampire),
        "{valid_targets:?}"
    );
    runner
        .act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(deceit)),
        })
        .expect("Spider-Man copies Deceit instead");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            resolve_order: vec![UU, BB],
            targets: vec![TargetRef::Object(hydra), TargetRef::Player(P1)],
            picks: vec![elves_in_hand],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(zone(&runner, vampire), Zone::Exile);
    assert!(has_subtypes(&runner, ssm, &["Elemental", "Spider"]));
}

/// M22(g): Surrak can't be countered: No More Lies may target it but it
/// resolves. (His draw trigger doesn't fire for himself: it works only on the
/// battlefield, CR 113.6.) CR 101.2; Surrak's text. Reuses I26.
#[test]
fn m22g_surrak_resolves_through_no_more_lies() {
    let (mut runner, _, hand, _, bh) = board(
        &["Forest", "Forest", "Forest"],
        &["Surrak, Elusive Hunter"],
        &["Plains", "Island"],
        &["No More Lies"],
    );
    let surrak = hand[0];
    cast(&mut runner, surrak, Cast::default()).expect("Surrak");
    let hand_before = runner.state().players[0].hand.len();
    no_more_lies_on(&mut runner, bh[0], surrak).expect("No More Lies may target Surrak");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            unless: vec![false],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(zone(&runner, surrak), Zone::Battlefield);
    // CR 113.6: Surrak's own trigger works only from the battlefield, so it
    // doesn't see Surrak-the-spell being targeted: A draws nothing.
    assert_eq!(runner.state().players[0].hand.len(), hand_before);
}

/// M22(g): Jeskai Revelation returns Surrak (on the stack) to A's hand; that
/// isn't countering. CR 101.2 + CR 701.6a; ruling Jeskai Revelation 2025-04-04. Reuses I27.
#[test]
fn m22g_jeskai_revelation_returns_surrak_from_the_stack() {
    let (mut runner, _, hand, _, bh) = board(
        &["Forest", "Forest", "Forest"],
        &["Surrak, Elusive Hunter"],
        &[
            "Plains", "Plains", "Island", "Island", "Mountain", "Island", "Island",
        ],
        &["Jeskai Revelation"],
    );
    let surrak = hand[0];
    cast(&mut runner, surrak, Cast::default()).expect("Surrak");
    runner.act(GameAction::PassPriority).expect("A passes");
    cast(
        &mut runner,
        bh[0],
        Cast {
            targets: vec![TargetRef::Object(surrak), TargetRef::Player(P0)],
            ..Default::default()
        },
    )
    .expect("Jeskai Revelation targets Surrak on the stack");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(zone(&runner, surrak), Zone::Hand);
}

/// M23(g): No More Lies' {3} can't be paid with Great Hall's or Tablet's
/// restricted mana: B (Stock Up on the stack, only Great Hall and Tablet
/// untapped: 3 mana with the restricted kinds, 2 without) can't pay; Stock Up
/// is exiled; B makes no mana and loses no life. Phase takes B's "pay" as not
/// paying (see `answer_pay_to_unpayable_unless`).
/// CR 106.6 + CR 118.12a + CR 118.3.
#[test]
fn m23g_no_more_lies_tax_cant_be_paid_with_restricted_mana() {
    let HallBoard {
        mut runner,
        hall,
        tablet,
        island,
        plains,
        extra,
        spell: stock_up,
    } = hall_board(&["Island", "Island"], "Stock Up", Zone::Hand);
    cast(
        &mut runner,
        stock_up,
        Cast {
            pay: vec![
                (island, ManaType::Blue, None),
                (extra[0], ManaType::Blue, None),
                (extra[1], ManaType::Blue, None),
            ],
            ..Default::default()
        },
    )
    .expect("Stock Up with three Islands");
    runner.state_mut().objects.get_mut(&plains).unwrap().tapped = true;
    let nml = add_card_to_hand_after_build(&mut runner, P1, "No More Lies");
    for n in ["Plains", "Island"] {
        let l = add_card_to_hand_after_build(&mut runner, P1, n);
        hand_to_battlefield(&mut runner, l);
    }
    no_more_lies_on(&mut runner, nml, stock_up).expect("No More Lies on Stock Up");
    let w = settle(&mut runner);
    assert!(
        matches!(w, WaitingFor::UnlessPayment { player, .. } if player == P0),
        "{w:?}"
    );
    let hand_before = hand_size(&runner, P0);
    answer_pay_to_unpayable_unless(&mut runner);
    assert_eq!(pool(&runner, P0), 0, "no mana was made for the payment");
    assert_eq!(life(&runner, P0), 20);
    assert!(
        !tapped(&runner, hall) && !tapped(&runner, tablet),
        "nothing tapped for a payment that fails"
    );
    settle(&mut runner);
    assert_eq!(zone(&runner, stock_up), Zone::Exile);
    assert_eq!(
        hand_size(&runner, P0),
        hand_before,
        "Stock Up didn't resolve"
    );
}

// ---------------------------------------------------------------------------
// M27 Salt Vampire's forced draw into Quantum Riddler
// ---------------------------------------------------------------------------

struct VampireBoard {
    runner: GameRunner,
    vampire: ObjectId,
    /// B's hand, in the order given.
    b_hand: Vec<ObjectId>,
    /// B's library, top first: Island, Momo, Get Lost.
    b_library: Vec<ObjectId>,
}

/// A (P0): Swamp x2, Salt Vampire in hand. B (P1): Quantum Riddler on the
/// battlefield, `b_hand` in hand, library (top first) Island, Momo, Get Lost.
fn vampire_board(b_hand: &[&str]) -> VampireBoard {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let swamps = add_lands(&mut scenario, P0, &["Swamp", "Swamp"]);
    let vampire = scenario.add_real_card(P0, "Salt Vampire", Zone::Hand, db);
    scenario.add_real_card(P1, "Quantum Riddler", Zone::Battlefield, db);
    let b_hand = b_hand
        .iter()
        .map(|n| scenario.add_real_card(P1, n, Zone::Hand, db))
        .collect();
    let b_library: Vec<ObjectId> = ["Island", "Momo, Friendly Flier", "Get Lost"]
        .iter()
        .map(|n| scenario.add_real_card(P1, n, Zone::Library, db))
        .collect();
    for _ in 0..4 {
        scenario.add_real_card(P0, "Island", Zone::Library, db);
    }
    let mut runner = scenario.build();
    finish_lands(&mut runner, &swamps);
    engine::game::layers::evaluate_layers(runner.state_mut());
    let library: Vec<ObjectId> = runner.state().players[1].library.iter().copied().collect();
    assert_eq!(library, b_library, "B's library, top first");
    VampireBoard {
        runner,
        vampire,
        b_hand,
        b_library,
    }
}

/// Cast Salt Vampire (auto payment) and resolve it; its enters trigger targets
/// B. At the hand choice, `refused` (if any) is tried first and must be refused
/// with nothing changed; then A picks `pick` (None = chooses nothing). Returns
/// the cards the choice showed, or None if A was never asked.
fn salt_vampire(
    board: &mut VampireBoard,
    refused: Option<ObjectId>,
    pick: Option<ObjectId>,
) -> Option<Vec<ObjectId>> {
    let runner = &mut board.runner;
    cast(runner, board.vampire, Cast::default()).expect("Salt Vampire is cast");
    let mut shown = None;
    for _ in 0..20 {
        match settle(runner) {
            WaitingFor::Priority { .. } => return shown,
            WaitingFor::TriggerTargetSelection { .. } => {
                runner
                    .act(GameAction::ChooseTarget {
                        target: Some(TargetRef::Player(P1)),
                    })
                    .expect("the trigger targets B");
            }
            WaitingFor::RevealChoice { player, cards, .. } => {
                assert_eq!(player, P0, "A makes the choice");
                shown = Some(cards.clone());
                if let Some(bad) = refused {
                    let hand = runner.state().players[1].hand.clone();
                    let library = runner.state().players[1].library.clone();
                    assert!(
                        runner
                            .act(GameAction::SelectCards { cards: vec![bad] })
                            .is_err(),
                        "a land can't be chosen"
                    );
                    assert_eq!(runner.state().players[1].hand, hand);
                    assert_eq!(runner.state().players[1].library, library);
                }
                runner
                    .act(GameAction::SelectCards {
                        cards: pick.into_iter().collect(),
                    })
                    .expect("A's choice");
            }
            other => panic!("unexpected prompt {other:?}"),
        }
    }
    panic!("Salt Vampire's trigger never finished");
}

/// M27, Dimir Midrange/Control (Salt Vampire) vs Azorius Momo (Quantum Riddler):
/// A takes Daydream from B's hand of Daydream + Plains. B exiles it, then has
/// one card in hand, so Riddler makes the draw two: B draws Island and Momo and
/// ends with Plains, Island, Momo; Get Lost stays on top.
/// CR 608.2c: the instructions happen in the order written (exile, then draw),
/// so Riddler sees one card in hand. CR 614.1a: Riddler's "instead" is a
/// replacement effect. Quantum Riddler rulings 2025-07-25.
#[test]
fn m27_salt_vampire_taking_daydream_makes_riddler_draw_two() {
    let mut board = vampire_board(&["Daydream", "Plains"]);
    let (daydream, plains) = (board.b_hand[0], board.b_hand[1]);
    let shown = salt_vampire(&mut board, None, Some(daydream));
    assert!(
        shown.as_ref().is_some_and(|c| c.contains(&daydream)),
        "A may choose Daydream: {shown:?}"
    );
    let runner = &board.runner;
    assert_eq!(zone(runner, daydream), Zone::Exile);
    let hand: Vec<ObjectId> = runner.state().players[1].hand.iter().copied().collect();
    assert_eq!(hand.len(), 3, "Plains, Island, Momo: {hand:?}");
    for card in [plains, board.b_library[0], board.b_library[1]] {
        assert!(hand.contains(&card), "{hand:?}");
    }
    assert_eq!(
        zone(runner, board.b_library[2]),
        Zone::Library,
        "Get Lost isn't drawn"
    );
}

/// M27(b): the choice is optional. A chooses nothing: nothing is exiled and B
/// draws nothing (the draw only follows "if you do").
/// CR 608.2d: choices offered by an effect are made as it resolves. CR 608.2c.
#[test]
fn m27b_salt_vampire_choosing_nothing_means_no_draw() {
    let mut board = vampire_board(&["Daydream", "Plains"]);
    let daydream = board.b_hand[0];
    let shown = salt_vampire(&mut board, None, None);
    assert!(shown.is_some(), "A looks at B's hand and may choose");
    let runner = &board.runner;
    assert_eq!(zone(runner, daydream), Zone::Hand);
    assert_eq!(runner.state().players[1].hand.len(), 2);
    assert_eq!(
        runner.state().players[1].library.len(),
        3,
        "B draws nothing"
    );
}

/// M27(c): B's hand holds only lands: there is no nonland card to choose (a
/// land is refused), nothing is exiled and B draws nothing.
/// CR 608.2d + CR 608.2c.
#[test]
fn m27c_salt_vampire_into_a_hand_of_lands_draws_nothing() {
    let mut board = vampire_board(&["Plains", "Island"]);
    let plains = board.b_hand[0];
    let shown = salt_vampire(&mut board, Some(plains), None);
    eprintln!("M27(c) hand choice shown: {shown:?}");
    let runner = &board.runner;
    assert_eq!(zone(runner, plains), Zone::Hand);
    assert_eq!(runner.state().players[1].hand.len(), 2);
    assert_eq!(
        runner.state().players[1].library.len(),
        3,
        "B draws nothing"
    );
}

// ---------------------------------------------------------------------------
// Target probes shared by M28 (Requiting Hex) and M21 (Spell Snare / Stroke)
// ---------------------------------------------------------------------------

/// The targets of `id`'s spell entry on the stack.
fn stack_targets(runner: &GameRunner, id: ObjectId) -> Vec<TargetRef> {
    runner
        .state()
        .stack
        .iter()
        .filter(|e| e.id == id || e.source_id == id)
        .flat_map(|e| match &e.kind {
            engine::types::game_state::StackEntryKind::Spell {
                ability: Some(a), ..
            } => a.targets.clone(),
            _ => Vec::new(),
        })
        .collect()
}

/// On a copy of the game: may the player with priority cast `spell` (auto
/// payment, optional costs declined) with `target` as its target? Also checks
/// that the targets the engine offers and the targets it accepts agree.
/// Err = the cast itself is refused (the engine's message).
fn may_target(runner: &GameRunner, spell: ObjectId, target: TargetRef) -> Result<bool, String> {
    let mut probe = GameRunner::from_state(runner.state().clone());
    let card_id = probe.state().objects[&spell].card_id;
    probe
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .map_err(|e| format!("{e:?}"))?;
    for _ in 0..6 {
        match probe.state().waiting_for.clone() {
            WaitingFor::OptionalCostChoice { .. } => {
                probe
                    .act(GameAction::DecideOptionalCost { index: 1 })
                    .expect("decline the optional cost");
            }
            WaitingFor::TargetSelection {
                target_slots,
                selection,
                ..
            } => {
                let offered = target_slots[selection.current_slot]
                    .legal_targets
                    .contains(&target);
                let accepted = probe
                    .act(GameAction::ChooseTarget {
                        target: Some(target.clone()),
                    })
                    .is_ok();
                assert_eq!(
                    offered, accepted,
                    "offered and accepted targets agree for {target:?}"
                );
                return Ok(offered);
            }
            // A single legal target is chosen automatically.
            WaitingFor::Priority { .. } => {
                return Ok(stack_targets(&probe, spell).contains(&target))
            }
            other => return Err(format!("stopped at {other:?}")),
        }
    }
    Err("no target prompt".into())
}

// ---------------------------------------------------------------------------
// M28 Requiting Hex: what "mana value 2 or less" can hit, and blight
// ---------------------------------------------------------------------------

struct HexBoard {
    runner: GameRunner,
    /// B's permanents (P0, the active player), in the order given.
    b: Vec<ObjectId>,
    /// B's hand.
    b_hand: Vec<ObjectId>,
    /// A's (P1) Requiting Hex cards in hand.
    hexes: Vec<ObjectId>,
    /// A's Salt Vampire on the battlefield.
    vampire: ObjectId,
}

/// B (P0, active, first main phase): `b` permanents and `b_hand`.
/// A (P1): Swamp x2, Salt Vampire; `hexes` copies of Requiting Hex in hand.
fn hex_board(b: &[&str], b_hand: &[&str], hexes: usize) -> HexBoard {
    let a_hand = vec!["Requiting Hex"; hexes];
    let (runner, b, b_hand, a, hexes) =
        board(b, b_hand, &["Swamp", "Swamp", "Salt Vampire"], &a_hand);
    HexBoard {
        runner,
        b,
        b_hand,
        hexes,
        vampire: a[2],
    }
}

/// B passes priority with an empty stack, so A may act on B's turn.
fn b_passes(runner: &mut GameRunner) {
    assert!(runner.state().stack.is_empty(), "the stack is empty");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P0),
        "{:?}",
        runner.state().waiting_for
    );
    runner.act(GameAction::PassPriority).expect("B passes");
    assert!(matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P1));
}

/// May A's Requiting Hex target `target`? (Salt Vampire, mana value 2, is
/// always a legal target, so the Hex itself can always be cast.)
fn hex_may_target(runner: &GameRunner, hex: ObjectId, target: ObjectId) -> bool {
    may_target(runner, hex, TargetRef::Object(target))
        .expect("Requiting Hex can be cast (Salt Vampire is a legal target)")
}

fn plus_counters(runner: &GameRunner, id: ObjectId) -> u32 {
    runner.state().objects[&id]
        .counters
        .get(&engine::types::counter::CounterType::Plus1Plus1)
        .copied()
        .unwrap_or(0)
}

fn tokens_with_subtype(runner: &GameRunner, subtype: &str) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let obj = &runner.state().objects[id];
            obj.is_token && obj.card_types.subtypes.iter().any(|t| t == subtype)
        })
        .collect()
}

fn resolve_all(runner: &mut GameRunner, answers: Answers) {
    let (trace, end) = drive(runner, answers);
    assert!(
        matches!(end, WaitingFor::Priority { .. }) && runner.state().stack.is_empty(),
        "ended at {end:?} ({trace:?})"
    );
}

/// M28(a), Dimir Midrange/Control vs Azorius/Boros Momo: B's Guiding Hydra cast
/// with X=4 has four +1/+1 counters but mana value 1 on the battlefield, so A's
/// Requiting Hex may target it.
/// CR 202.3e: X is 0 while the object is not on the stack. Hex ruling 2025-11-17.
#[test]
fn m28a_hex_may_target_guiding_hydra_cast_with_x_four() {
    let HexBoard {
        mut runner,
        b_hand,
        hexes,
        vampire,
        ..
    } = hex_board(&["Plains"; 5], &["Guiding Hydra"], 1);
    let hydra = b_hand[0];
    cast(
        &mut runner,
        hydra,
        Cast {
            x: Some(4),
            ..Default::default()
        },
    )
    .expect("Guiding Hydra with X=4");
    resolve_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, hydra), Zone::Battlefield);
    assert_eq!(plus_counters(&runner, hydra), 4);
    b_passes(&mut runner);
    assert!(
        hex_may_target(&runner, hexes[0], vampire),
        "control: Salt Vampire"
    );
    assert!(hex_may_target(&runner, hexes[0], hydra));
}

/// M28(a): Mossborn Hydra ({2}{G}, mana value 3) can't be targeted.
/// CR 202.3 + CR 601.2c (only an appropriate object can be chosen as a target).
#[test]
fn m28a_hex_cant_target_mossborn_hydra() {
    let HexBoard {
        mut runner,
        b,
        hexes,
        ..
    } = hex_board(&["Mossborn Hydra"], &[], 1);
    b_passes(&mut runner);
    // Reach guard: the 0/0 Hydra is alive thanks to its enters-with counter.
    assert_eq!(zone(&runner, b[0]), Zone::Battlefield);
    assert_eq!(plus_counters(&runner, b[0]), 1);
    assert!(!hex_may_target(&runner, hexes[0], b[0]));
}

/// M28(a): Sazh's Chocobo ({G}) with five +1/+1 counters is still mana value 1.
/// CR 202.3: counters don't change mana value.
#[test]
fn m28a_hex_may_target_sazhs_chocobo_with_five_counters() {
    let HexBoard {
        mut runner,
        b,
        hexes,
        ..
    } = hex_board(&["Sazh's Chocobo"], &[], 1);
    let chocobo = b[0];
    runner
        .state_mut()
        .objects
        .get_mut(&chocobo)
        .unwrap()
        .counters
        .insert(engine::types::counter::CounterType::Plus1Plus1, 5);
    engine::game::layers::evaluate_layers(runner.state_mut());
    assert_eq!(pt(&runner, chocobo), (5, 6));
    b_passes(&mut runner);
    assert!(hex_may_target(&runner, hexes[0], chocobo));
}

/// M28(a): the Treefolk token Sapling Nursery makes on landfall has no mana
/// cost: mana value 0, a legal target.
/// CR 111.3 + CR 202.3a: a token with no mana cost has mana value 0.
#[test]
fn m28a_hex_may_target_a_sapling_nursery_treefolk_token() {
    let HexBoard {
        mut runner,
        b_hand,
        hexes,
        ..
    } = hex_board(&["Sapling Nursery"], &["Forest"], 1);
    let forest = b_hand[0];
    let card_id = runner.state().objects[&forest].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: forest,
            card_id,
        })
        .expect("B plays Forest");
    resolve_all(&mut runner, Answers::default());
    let treefolk = tokens_with_subtype(&runner, "Treefolk");
    assert_eq!(treefolk.len(), 1, "landfall made a Treefolk");
    assert_eq!(mana_value(&runner, treefolk[0]), 0);
    b_passes(&mut runner);
    assert!(hex_may_target(&runner, hexes[0], treefolk[0]));
}

/// M28(a): A's first Requiting Hex destroys B's Ambitious Augmenter (with a
/// +1/+1 counter); its death trigger makes a Fractal token with that counter.
/// The Fractal has mana value 0: A's second Hex may target it.
/// CR 111.3 + CR 202.3a. Augmenter ruling 2026-03-20.
#[test]
fn m28a_hex_may_target_an_ambitious_augmenter_fractal_token() {
    let HexBoard {
        mut runner,
        b,
        hexes,
        ..
    } = hex_board(&["Ambitious Augmenter"], &[], 2);
    let augmenter = b[0];
    runner
        .state_mut()
        .objects
        .get_mut(&augmenter)
        .unwrap()
        .counters
        .insert(engine::types::counter::CounterType::Plus1Plus1, 1);
    engine::game::layers::evaluate_layers(runner.state_mut());
    b_passes(&mut runner);
    cast(
        &mut runner,
        hexes[0],
        Cast {
            optional_costs: vec![false],
            targets: vec![TargetRef::Object(augmenter)],
            ..Default::default()
        },
    )
    .expect("the first Hex on Augmenter");
    resolve_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, augmenter), Zone::Graveyard);
    let fractal = tokens_with_subtype(&runner, "Fractal");
    assert_eq!(fractal.len(), 1, "Augmenter's death trigger made a Fractal");
    assert_eq!(plus_counters(&runner, fractal[0]), 1);
    assert_eq!(mana_value(&runner, fractal[0]), 0);
    b_passes(&mut runner);
    assert!(hex_may_target(&runner, hexes[1], fractal[0]));
}

/// M28(a): the Illusion token from The Theorist, Jace Beleren's +1 has mana
/// value 0: a legal target.
/// CR 111.3 + CR 202.3a + CR 606.3 (loyalty ability on B's main phase).
#[test]
fn m28a_hex_may_target_a_jace_illusion_token() {
    let HexBoard {
        mut runner,
        b,
        hexes,
        ..
    } = hex_board(&["The Theorist, Jace Beleren"], &[], 1);
    let jace = b[0];
    let obj = runner.state_mut().objects.get_mut(&jace).unwrap();
    obj.loyalty = Some(3);
    obj.counters
        .insert(engine::types::counter::CounterType::Loyalty, 3);
    let idx = kaito_ability(&runner, jace, 1);
    runner
        .act(GameAction::ActivateAbility {
            source_id: jace,
            ability_index: idx,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Jace +1");
    resolve_all(&mut runner, Answers::default());
    let illusion = tokens_with_subtype(&runner, "Illusion");
    assert_eq!(illusion.len(), 1, "Jace made an Illusion");
    assert_eq!(mana_value(&runner, illusion[0]), 0);
    b_passes(&mut runner);
    assert!(hex_may_target(&runner, hexes[0], illusion[0]));
}

/// M28(a): Sage of the Skies cast after Momo is copied; the copy resolves into
/// a token that has Sage's mana cost ({2}{W}, mana value 3): not a legal
/// target (nor is the Sage card).
/// CR 707.10 + CR 608.3f: a copy of a permanent spell becomes a token.
/// CR 707.2: the copy has the copied mana cost.
#[test]
fn m28a_hex_cant_target_a_sage_of_the_skies_token_copy() {
    let HexBoard {
        mut runner,
        b_hand,
        hexes,
        ..
    } = hex_board(
        &["Plains"; 4],
        &["Momo, Friendly Flier", "Sage of the Skies"],
        1,
    );
    let (momo, sage) = (b_hand[0], b_hand[1]);
    cast(&mut runner, momo, Cast::default()).expect("Momo");
    resolve_all(&mut runner, Answers::default());
    cast(&mut runner, sage, Cast::default()).expect("Sage of the Skies");
    resolve_all(&mut runner, Answers::default());
    let sages = battlefield_named(&runner, "Sage of the Skies");
    let token: Vec<ObjectId> = sages
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].is_token)
        .collect();
    assert_eq!(sages.len(), 2, "Sage and its token copy: {sages:?}");
    assert_eq!(token.len(), 1);
    assert_eq!(mana_value(&runner, token[0]), 3);
    b_passes(&mut runner);
    assert_eq!(zone(&runner, sage), Zone::Battlefield, "reach guard");
    assert_eq!(zone(&runner, token[0]), Zone::Battlefield, "reach guard");
    assert!(!hex_may_target(&runner, hexes[0], token[0]));
    assert!(!hex_may_target(&runner, hexes[0], sage));
}

/// M28(a): Pawpatch Recruit's offspring token is a 1/1 copy with the copied
/// mana cost {G}: mana value 1, a legal target.
/// CR 702.175a + CR 707.2.
#[test]
fn m28a_hex_may_target_a_pawpatch_offspring_token() {
    let HexBoard {
        mut runner,
        b_hand,
        hexes,
        ..
    } = hex_board(&["Forest"; 3], &["Pawpatch Recruit"], 1);
    cast(
        &mut runner,
        b_hand[0],
        Cast {
            optional_costs: vec![true],
            ..Default::default()
        },
    )
    .expect("Pawpatch Recruit with offspring");
    resolve_all(&mut runner, Answers::default());
    let recruits = battlefield_named(&runner, "Pawpatch Recruit");
    let token: Vec<ObjectId> = recruits
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].is_token)
        .collect();
    assert_eq!(token.len(), 1, "offspring made a token: {recruits:?}");
    assert_eq!(pt(&runner, token[0]), (1, 1));
    assert_eq!(mana_value(&runner, token[0]), 1);
    b_passes(&mut runner);
    assert!(hex_may_target(&runner, hexes[0], token[0]));
}

/// M28(a): a Forest earthbent by Earthbender Ascension is a 0/0 land creature
/// with two +1/+1 counters and no mana cost: mana value 0, a legal target.
/// CR 701.66a + CR 202.3a.
#[test]
fn m28a_hex_may_target_an_earthbent_forest() {
    let HexBoard {
        mut runner,
        b,
        b_hand,
        hexes,
        ..
    } = hex_board(&["Forest"; 3], &["Earthbender Ascension"], 1);
    let forest = b[0];
    cast(&mut runner, b_hand[0], Cast::default()).expect("Earthbender Ascension");
    resolve_all(
        &mut runner,
        Answers {
            targets: vec![TargetRef::Object(forest)],
            ..Default::default()
        },
    );
    engine::game::layers::evaluate_layers(runner.state_mut());
    assert!(is_creature(&runner, forest), "the Forest was earthbent");
    assert_eq!(pt(&runner, forest), (2, 2));
    assert_eq!(mana_value(&runner, forest), 0);
    b_passes(&mut runner);
    assert!(hex_may_target(&runner, hexes[0], forest));
}

/// M28(a): Quantum Riddler cast for its warp cost is still mana value 5.
/// CR 702.185a + CR 118.9c: an alternative cost doesn't change the mana cost.
#[test]
fn m28a_hex_cant_target_a_warped_quantum_riddler() {
    let HexBoard {
        mut runner,
        b_hand,
        hexes,
        ..
    } = hex_board(&["Island"; 2], &["Quantum Riddler"], 1);
    let riddler = b_hand[0];
    cast(
        &mut runner,
        riddler,
        Cast {
            variant: Some("Warp"),
            ..Default::default()
        },
    )
    .expect("Riddler for warp");
    resolve_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, riddler), Zone::Battlefield);
    assert_eq!(mana_value(&runner, riddler), 5);
    b_passes(&mut runner);
    assert!(!hex_may_target(&runner, hexes[0], riddler));
}

/// M28(a), Dimir mirror: B's Superior Spider-Man entered as a copy of Deceit
/// has Deceit's mana cost (mana value 6): not a legal target.
/// CR 707.2 + CR 707.9b (copy exceptions keep the copied mana cost).
#[test]
fn m28a_hex_cant_target_spider_man_copying_deceit() {
    let SsmBoard {
        mut runner,
        lands,
        ssm,
        deceit,
        ..
    } = ssm_board(
        &["Cavern of Souls", "Cavern of Souls", "Island", "Swamp"],
        P0,
    );
    set_cavern_type(&mut runner, lands[0], "Elemental");
    set_cavern_type(&mut runner, lands[1], "Elemental");
    cast(
        &mut runner,
        ssm,
        Cast {
            pay: vec![
                (lands[0], ManaType::Colorless, None),
                (lands[1], ManaType::Colorless, None),
                (lands[2], ManaType::Blue, None),
                (lands[3], ManaType::Black, None),
            ],
            ..Default::default()
        },
    )
    .expect("Spider-Man is cast");
    resolve_all(
        &mut runner,
        Answers {
            copy: Some(Some(deceit)),
            ..Default::default()
        },
    );
    assert!(has_subtypes(&runner, ssm, &["Elemental", "Spider"]));
    assert_eq!(mana_value(&runner, ssm), 6);
    for name in ["Swamp", "Salt Vampire"] {
        let id = add_card_to_hand_after_build(&mut runner, P1, name);
        hand_to_battlefield(&mut runner, id);
    }
    let hex = add_card_to_hand_after_build(&mut runner, P1, "Requiting Hex");
    engine::game::layers::evaluate_layers(runner.state_mut());
    b_passes(&mut runner);
    assert!(!hex_may_target(&runner, hex, ssm));
}

/// M28(a): Kaito, Bane of Nightmares on his controller's turn is a creature
/// with hexproof and mana value 4: A can't target him, twice over.
/// CR 702.11b (hexproof) + CR 202.3.
#[test]
fn m28a_hex_cant_target_kaito_on_his_controllers_turn() {
    let HexBoard {
        mut runner, hexes, ..
    } = hex_board(&[], &[], 1);
    let kaito = add_card_to_hand_after_build(&mut runner, P0, "Kaito, Bane of Nightmares");
    hand_to_battlefield(&mut runner, kaito);
    let obj = runner.state_mut().objects.get_mut(&kaito).unwrap();
    obj.loyalty = Some(4);
    obj.counters
        .insert(engine::types::counter::CounterType::Loyalty, 4);
    engine::game::layers::evaluate_layers(runner.state_mut());
    assert!(
        is_creature(&runner, kaito),
        "Kaito is a creature on B's turn"
    );
    assert_eq!(mana_value(&runner, kaito), 4);
    b_passes(&mut runner);
    assert!(!hex_may_target(&runner, hexes[0], kaito));
}

/// A (P0, active): `a` permanents, Requiting Hex in hand. B (P1): `b` permanents.
fn blight_board(a: &[&str], b: &[&str]) -> (GameRunner, Vec<ObjectId>, ObjectId, Vec<ObjectId>) {
    let (runner, a, a_hand, b, _) = board(a, &["Requiting Hex"], b, &[]);
    (runner, a, a_hand[0], b)
}

fn blighted_hex(runner: &mut GameRunner, hex: ObjectId, blighted: ObjectId, target: ObjectId) {
    cast(
        runner,
        hex,
        Cast {
            optional_costs: vec![true],
            cost_objects: vec![blighted],
            targets: vec![TargetRef::Object(target)],
            ..Default::default()
        },
    )
    .expect("Requiting Hex with blight 1");
}

/// M28 (blight): A blights Salt Vampire (it gets a -1/-1 counter: 1/1) and
/// destroys B's Llanowar Elves; the additional cost was paid, so A gains 2 (22).
/// CR 701.68a + CR 118.8 (additional cost) + CR 601.2h.
#[test]
fn m28_blighted_hex_destroys_elves_and_gains_two() {
    let (mut runner, a, hex, b) = blight_board(&["Swamp", "Salt Vampire"], &["Llanowar Elves"]);
    let (vampire, elves) = (a[1], b[0]);
    blighted_hex(&mut runner, hex, vampire, elves);
    assert_eq!(minus_counters(&runner, vampire), 1);
    engine::game::layers::evaluate_layers(runner.state_mut());
    assert_eq!(pt(&runner, vampire), (1, 1));
    resolve_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, elves), Zone::Graveyard);
    assert_eq!(life(&runner, P0), 22);
}

/// M28(b): B sacrifices the targeted Elves to Umbral Collar Zealot in response:
/// the Hex doesn't resolve, A gains no life, and the blight counter stays.
/// CR 608.2b (all targets illegal: the spell doesn't resolve). Hex ruling 2025-11-17.
#[test]
fn m28b_target_sacrificed_in_response_means_no_life_and_the_counter_stays() {
    let (mut runner, a, hex, b) = blight_board(
        &["Swamp", "Salt Vampire"],
        &["Llanowar Elves", "Umbral Collar Zealot"],
    );
    let (vampire, elves, zealot) = (a[1], b[0], b[1]);
    blighted_hex(&mut runner, hex, vampire, elves);
    runner.act(GameAction::PassPriority).expect("A passes");
    assert!(matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P1));
    runner
        .act(GameAction::ActivateAbility {
            source_id: zealot,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Umbral Collar Zealot's ability");
    for _ in 0..4 {
        match runner.state().waiting_for.clone() {
            WaitingFor::PayCost { choices, .. } => {
                assert!(choices.contains(&elves), "{choices:?}");
                runner
                    .act(GameAction::SelectCards { cards: vec![elves] })
                    .expect("sacrifice Elves");
            }
            _ => break,
        }
    }
    assert_eq!(
        zone(&runner, elves),
        Zone::Graveyard,
        "sacrificed as a cost"
    );
    resolve_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, hex), Zone::Graveyard);
    assert_eq!(life(&runner, P0), 20, "no life gained");
    assert_eq!(
        minus_counters(&runner, vampire),
        1,
        "the blight counter stays"
    );
}

/// M28(c): A controls no creatures: choosing to blight is refused (or not
/// offered); Requiting Hex without blight is legal and destroys Elves (A 20).
/// CR 701.68b: a player who can't put the counters can't choose to blight.
/// Hex ruling 2025-11-17.
#[test]
fn m28c_no_creatures_means_no_blight_but_the_hex_is_legal() {
    let (mut runner, _, hex, b) = blight_board(&["Swamp"], &["Llanowar Elves"]);
    let elves = b[0];
    let card_id = runner.state().objects[&hex].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: hex,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Requiting Hex can be cast without blight");
    let mut blight_offered = false;
    for _ in 0..6 {
        match runner.state().waiting_for.clone() {
            WaitingFor::OptionalCostChoice { .. } => {
                blight_offered = true;
                assert!(
                    runner
                        .act(GameAction::DecideOptionalCost { index: 0 })
                        .is_err(),
                    "blight can't be chosen with no creature"
                );
                runner
                    .act(GameAction::DecideOptionalCost { index: 1 })
                    .expect("decline blight");
            }
            WaitingFor::TargetSelection { .. } => {
                runner
                    .act(GameAction::ChooseTarget {
                        target: Some(TargetRef::Object(elves)),
                    })
                    .expect("target Elves");
            }
            WaitingFor::Priority { .. } => break,
            other => panic!("unexpected prompt {other:?}"),
        }
    }
    eprintln!("M28(c) blight choice offered: {blight_offered}");
    assert!(on_stack(&runner, hex));
    resolve_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, elves), Zone::Graveyard);
    assert_eq!(life(&runner, P0), 20);
}

/// M28(d): blight on a 1/1 (Dream Beavers) is legal; the Beavers dies to the
/// state-based action; the Hex still destroys Elves and A gains 2.
/// CR 701.68a + CR 704.5f.
#[test]
fn m28d_blight_on_dream_beavers_kills_it() {
    let (mut runner, a, hex, b) = blight_board(&["Swamp", "Dream Beavers"], &["Llanowar Elves"]);
    let (beavers, elves) = (a[1], b[0]);
    blighted_hex(&mut runner, hex, beavers, elves);
    resolve_all(&mut runner, Answers::default());
    assert_eq!(zone(&runner, beavers), Zone::Graveyard, "0 toughness");
    assert_eq!(zone(&runner, elves), Zone::Graveyard);
    assert_eq!(life(&runner, P0), 22);
}

// ---------------------------------------------------------------------------
// M21 Spell Snare / Disdainful Stroke: mana value on the stack
// ---------------------------------------------------------------------------

struct SnareBoard {
    runner: GameRunner,
    /// A's permanents (P0, the active player).
    a: Vec<ObjectId>,
    /// A's hand.
    a_hand: Vec<ObjectId>,
    snare: ObjectId,
    stroke: ObjectId,
}

/// A (P0, active, first main phase): `a` permanents and `a_hand`.
/// B (P1): Island x3; Spell Snare and Disdainful Stroke in hand.
fn snare_board(a: &[&str], a_hand: &[&str]) -> SnareBoard {
    let (runner, a, a_hand, _, b_hand) = board(
        a,
        a_hand,
        &["Island", "Island", "Island"],
        &["Spell Snare", "Disdainful Stroke"],
    );
    SnareBoard {
        runner,
        a,
        a_hand,
        snare: b_hand[0],
        stroke: b_hand[1],
    }
}

/// With `spell` on the stack, A also casts a mana-value-2 spell (Consult the
/// Star Charts, unkicked, from two new Islands) and passes priority. Returns
/// whether B's Spell Snare and Disdainful Stroke may target `spell` (each
/// probed on a copy of the game). Control: Spell Snare may target the Consult,
/// so a `false` means "can't target this spell", not "B can't cast at all".
fn snare_and_stroke(board: &mut SnareBoard, spell: ObjectId) -> (bool, bool) {
    let (snare, stroke) = (board.snare, board.stroke);
    let runner = &mut board.runner;
    assert!(on_stack(runner, spell), "the spell is on the stack");
    let control = cast_mana_value_two_control(runner);
    runner.act(GameAction::PassPriority).expect("A passes");
    assert!(matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P1));
    assert_eq!(
        may_target(runner, snare, TargetRef::Object(control)),
        Ok(true),
        "control: B may cast Spell Snare at the mana-value-2 Consult the Star Charts"
    );
    let answer = |counter: ObjectId| match may_target(runner, counter, TargetRef::Object(spell)) {
        Ok(legal) => legal,
        // Nothing on the stack that this counterspell may target: it can't be cast.
        Err(e) if e.contains("No legal targets") => false,
        Err(e) => panic!("B's counterspell is refused for another reason: {e}"),
    };
    (answer(snare), answer(stroke))
}

/// A casts Consult the Star Charts ({1}{U}, no target, mana value 2) from two
/// new Islands and keeps priority.
fn cast_mana_value_two_control(runner: &mut GameRunner) -> ObjectId {
    let islands: Vec<ObjectId> = (0..2)
        .map(|_| {
            let island = add_card_to_hand_after_build(runner, P0, "Island");
            hand_to_battlefield(runner, island)
        })
        .collect();
    let control = add_card_to_hand_after_build(runner, P0, "Consult the Star Charts");
    cast(
        runner,
        control,
        Cast {
            optional_costs: vec![false],
            pay: islands.iter().map(|&i| (i, ManaType::Blue, None)).collect(),
            ..Default::default()
        },
    )
    .expect("A casts Consult the Star Charts unkicked");
    assert_eq!(mana_value(runner, control), 2);
    assert!(on_stack(runner, control));
    control
}

fn cast_and_probe(a: &[&str], card: &str, how: Cast) -> (bool, bool) {
    let mut board = snare_board(a, &[card]);
    let spell = board.a_hand[0];
    cast(&mut board.runner, spell, how).unwrap_or_else(|e| panic!("{card}: {e}"));
    snare_and_stroke(&mut board, spell)
}

/// M21, Dimir Midrange/Control (Spell Snare, Disdainful Stroke) vs Selesnya
/// Aggro: Michelangelo, Weirdness to 11 ({1}{G}) has mana value 2: Spell Snare
/// yes, Disdainful Stroke no.
/// CR 202.3: mana value is the total mana in the mana cost. CR 601.2c.
#[test]
fn m21_michelangelo_can_be_snared_not_stroked() {
    let r = cast_and_probe(
        &["Forest", "Forest"],
        "Michelangelo, Weirdness to 11",
        Cast::default(),
    );
    assert_eq!(r, (true, false));
}

fn hydra(x: u32) -> (bool, bool) {
    let plains = vec!["Plains"; x as usize + 1];
    cast_and_probe(
        &plains,
        "Guiding Hydra",
        Cast {
            x: Some(x),
            ..Default::default()
        },
    )
}

/// M21: Guiding Hydra ({X}{W}) with X=1 is mana value 2 on the stack: Snare yes.
/// CR 202.3e: X counts as the chosen number on the stack. Disdainful Stroke ruling 2021-02-05.
#[test]
fn m21_guiding_hydra_x_one_can_be_snared() {
    assert_eq!(hydra(1), (true, false));
}

/// M21: Guiding Hydra with X=3 is mana value 4: Snare no, Stroke yes. CR 202.3e.
#[test]
fn m21_guiding_hydra_x_three_can_be_stroked() {
    assert_eq!(hydra(3), (false, true));
}

/// M21: Guiding Hydra with X=0 is mana value 1: neither. CR 202.3e.
#[test]
fn m21_guiding_hydra_x_zero_is_neither() {
    assert_eq!(hydra(0), (false, false));
}

fn wan_shi_tong(x: u32) -> (bool, bool) {
    let islands = vec!["Island"; x as usize + 2];
    cast_and_probe(
        &islands,
        "Wan Shi Tong, Librarian",
        Cast {
            x: Some(x),
            ..Default::default()
        },
    )
}

/// M21, vs Dimir Midrange / Azorius Control: Wan Shi Tong, Librarian
/// ({X}{U}{U}) with X=0 is mana value 2: Snare yes. CR 202.3e.
#[test]
fn m21_wan_shi_tong_x_zero_can_be_snared() {
    assert_eq!(wan_shi_tong(0), (true, false));
}

/// M21: Wan Shi Tong with X=2 is mana value 4: Stroke yes. CR 202.3e.
#[test]
fn m21_wan_shi_tong_x_two_can_be_stroked() {
    assert_eq!(wan_shi_tong(2), (false, true));
}

/// M21, vs Azorius Momo: Quantum Riddler cast for warp ({1}{U} paid) is still
/// mana value 5: Snare no, Stroke yes.
/// CR 702.185a + CR 118.9c: an alternative cost doesn't change the mana cost.
#[test]
fn m21_warped_quantum_riddler_can_be_stroked() {
    let r = cast_and_probe(
        &["Island", "Island"],
        "Quantum Riddler",
        Cast {
            variant: Some("Warp"),
            ..Default::default()
        },
    );
    assert_eq!(r, (false, true));
}

/// M21, Dimir mirror: Deceit cast for evoke is mana value 6: Stroke yes.
/// CR 702.74a + CR 118.9c.
#[test]
fn m21_evoked_deceit_can_be_stroked() {
    let r = cast_and_probe(
        &["Island", "Island"],
        DECEIT,
        Cast {
            alternative: Some(AlternativeCastDecision::Alternative),
            ..Default::default()
        },
    );
    assert_eq!(r, (false, true));
}

/// M21, vs Mono-Green / Selesnya Landfall: Sapling Nursery ({6}{G}{G}) cast for
/// {1}{G}{G} with five Forests (affinity) is mana value 8: Stroke yes.
/// CR 702.41a + CR 601.2f: cost reductions change only the total cost.
#[test]
fn m21_sapling_nursery_with_affinity_can_be_stroked() {
    let mut board = snare_board(&["Forest"; 5], &["Sapling Nursery"]);
    let spell = board.a_hand[0];
    cast(&mut board.runner, spell, Cast::default()).expect("Sapling Nursery for {1}{G}{G}");
    let untapped = board
        .a
        .iter()
        .filter(|l| !tapped(&board.runner, **l))
        .count();
    assert_eq!(untapped, 2, "affinity: only three Forests were tapped");
    assert_eq!(snare_and_stroke(&mut board, spell), (false, true));
}

/// M21, vs Azorius/Boros Momo: Sage of the Skies cast for {1}{W} thanks to Momo
/// is still mana value 3: neither.
/// CR 601.2f: the reduction changes only the total cost.
#[test]
fn m21_sage_of_the_skies_reduced_by_momo_is_neither() {
    let mut board = snare_board(
        &["Plains", "Plains", "Momo, Friendly Flier"],
        &["Sage of the Skies"],
    );
    let spell = board.a_hand[0];
    cast(&mut board.runner, spell, Cast::default()).expect("Sage of the Skies for {1}{W}");
    assert_eq!(snare_and_stroke(&mut board, spell), (false, false));
}

/// M21, vs Azorius Momo / Selesnya: Practiced Offense cast with flashback
/// ({1}{W} paid) is mana value 3: neither.
/// CR 702.34a + CR 118.9c. Flashback ruling 2026-03-20.
#[test]
fn m21_flashed_back_practiced_offense_is_neither() {
    let mut board = snare_board(&["Plains", "Plains", "Momo, Friendly Flier"], &[]);
    let offense = add_card_to_hand_after_build(&mut board.runner, P0, "Practiced Offense");
    {
        let state = board.runner.state_mut();
        engine::game::zones::remove_from_zone(state, offense, Zone::Hand, P0);
        engine::game::zones::add_to_zone(state, offense, Zone::Graveyard, P0);
        state.objects.get_mut(&offense).unwrap().zone = Zone::Graveyard;
    }
    let momo = board.a[2];
    cast(
        &mut board.runner,
        offense,
        Cast {
            variant: Some("Flashback"),
            targets: vec![TargetRef::Player(P0), TargetRef::Object(momo)],
            ..Default::default()
        },
    )
    .expect("Practiced Offense with flashback");
    assert_eq!(snare_and_stroke(&mut board, offense), (false, false));
}

/// M21, Dimir Control's own Three Steps Ahead: cast with only the counter mode
/// ({U} + {1}{U}) it is mana value 1: neither. (It targets A's own Burst
/// Lightning, cast first; A keeps priority.)
/// CR 702.172a + CR 601.2f: spree costs are additional costs. CR 117.3c.
#[test]
fn m21_three_steps_ahead_counter_mode_is_neither() {
    let mut board = snare_board(
        &["Mountain", "Island", "Island", "Island"],
        &["Burst Lightning", "Three Steps Ahead"],
    );
    let (bolt, tsa) = (board.a_hand[0], board.a_hand[1]);
    cast(
        &mut board.runner,
        bolt,
        Cast {
            optional_costs: vec![false],
            targets: vec![TargetRef::Player(P1)],
            ..Default::default()
        },
    )
    .expect("Burst Lightning");
    cast(
        &mut board.runner,
        tsa,
        Cast {
            modes: Some(vec![0]),
            targets: vec![TargetRef::Object(bolt)],
            ..Default::default()
        },
    )
    .expect("Three Steps Ahead, counter mode");
    assert_eq!(snare_and_stroke(&mut board, tsa), (false, false));
}

/// M21, vs 4c/Jund Sacrifice: Lively Dirge with both modes (5 mana paid) is
/// mana value 2: Snare yes. CR 702.172a + CR 601.2f. Spree ruling 2024-04-12.
#[test]
fn m21_lively_dirge_with_both_modes_can_be_snared() {
    let r = cast_and_probe(
        &["Swamp"; 5],
        "Lively Dirge",
        Cast {
            modes: Some(vec![0, 1]),
            ..Default::default()
        },
    );
    assert_eq!(r, (true, false));
}

fn day_of_black_sun(x: u32) -> (bool, bool) {
    let swamps = vec!["Swamp"; x as usize + 2];
    cast_and_probe(
        &swamps,
        "Day of Black Sun",
        Cast {
            x: Some(x),
            ..Default::default()
        },
    )
}

/// M21, Dimir mirror: Day of Black Sun ({X}{B}{B}) with X=0 is mana value 2:
/// Snare yes. CR 202.3e.
#[test]
fn m21_day_of_black_sun_x_zero_can_be_snared() {
    assert_eq!(day_of_black_sun(0), (true, false));
}

/// M21: Day of Black Sun with X=2 is mana value 4: Stroke yes. CR 202.3e.
#[test]
fn m21_day_of_black_sun_x_two_can_be_stroked() {
    assert_eq!(day_of_black_sun(2), (false, true));
}

/// M21, vs Izzet / Mono-Red: Burst Lightning kicked ({R} + {4}) is mana value 1:
/// neither. CR 702.33a + CR 601.2f: kicker is an additional cost.
#[test]
fn m21_kicked_burst_lightning_is_neither() {
    let r = cast_and_probe(
        &["Mountain"; 5],
        "Burst Lightning",
        Cast {
            optional_costs: vec![true],
            targets: vec![TargetRef::Player(P1)],
            ..Default::default()
        },
    );
    assert_eq!(r, (false, false));
}

/// M46(g), paying by hand on the team table: the player taps one mana more
/// than Deceit costs, Cavern among it, and presses Pay. The table has no way to
/// pick which floating mana pays, so Pay itself must spend Cavern's mana (its
/// rider makes the spell uncounterable) and leave a plain land's mana floating,
/// whether Cavern was tapped first or last.
/// CR 106.6 + CR 601.2h; Cavern rulings 2023-11-10.
fn cavern_among_extra_mana_is_spent(cavern_first: bool) {
    let CavernBoard {
        mut runner,
        cavern,
        lands,
        spell: deceit,
        nml,
        ..
    } = cavern_board(
        "Elemental",
        &["Island", "Island", "Island", "Swamp", "Swamp", "Swamp"],
        DECEIT,
    );
    let mut pay: Vec<_> = lands[..3]
        .iter()
        .map(|&l| (l, ManaType::Blue, None))
        .chain(lands[3..].iter().map(|&l| (l, ManaType::Black, None)))
        .collect();
    let cavern_tap = (cavern, ManaType::Blue, Some(true));
    if cavern_first {
        pay.insert(0, cavern_tap);
    } else {
        pay.push(cavern_tap);
    }
    cast(
        &mut runner,
        deceit,
        Cast {
            alternative: Some(AlternativeCastDecision::Normal),
            pay,
            ..Default::default()
        },
    )
    .expect("Deceit is cast for six with seven mana tapped");
    assert_eq!(zone(&runner, deceit), Zone::Stack);
    let floating: Vec<_> = runner.state().players[0]
        .mana_pool
        .units()
        .map(|u| u.source_id)
        .collect();
    assert_eq!(floating.len(), 1, "one mana left over: {floating:?}");
    assert_ne!(floating[0], cavern, "Cavern's mana paid for the spell");
    no_more_lies_on(&mut runner, nml, deceit).expect("No More Lies may target it");
    drive(
        &mut runner,
        Answers {
            unless: vec![false],
            ..Default::default()
        },
    );
    assert_eq!(zone(&runner, nml), Zone::Graveyard);
    assert_ne!(
        zone(&runner, deceit),
        Zone::Exile,
        "Deceit can't be countered"
    );
}

#[test]
fn m46g_cavern_tapped_last_among_extra_mana_is_spent() {
    cavern_among_extra_mana_is_spent(false);
}

#[test]
fn m46g_cavern_tapped_first_among_extra_mana_is_spent() {
    cavern_among_extra_mana_is_spent(true);
}

// ---------------------------------------------------------------------------
// Cases the model-played simulator games reported (2026-12-25), on this engine.
// The simulator's side is engine/antikythera/scenarios/m5/playtester-reports.scn.
// ---------------------------------------------------------------------------

fn quest_counters(runner: &GameRunner, id: ObjectId) -> u32 {
    runner.state().objects[&id]
        .counters
        .get(&engine::types::counter::CounterType::Generic(
            "quest".to_string(),
        ))
        .copied()
        .unwrap_or(0)
}

fn plus_one_counters(runner: &GameRunner, id: ObjectId) -> u32 {
    runner.state().objects[&id]
        .counters
        .get(&engine::types::counter::CounterType::Plus1Plus1)
        .copied()
        .unwrap_or(0)
}

/// Consult the Star Charts given flashback by Flashback (the instant) and cast
/// from the graveyard can be kicked: an additional cost is applied to the
/// alternative cost. Kicked, two of the cards looked at go to hand.
/// CR 118.9d + CR 702.33a + CR 702.34a.
#[test]
fn consult_the_star_charts_flashed_back_can_be_kicked() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    for _ in 0..5 {
        scenario.add_real_card(P0, "Island", Zone::Battlefield, db);
    }
    scenario.add_real_card(P0, "Mountain", Zone::Battlefield, db);
    let flashback = scenario.add_real_card(P0, "Flashback", Zone::Hand, db);
    let consult = scenario.add_real_card(P0, "Consult the Star Charts", Zone::Graveyard, db);
    let library: Vec<ObjectId> = (0..8)
        .map(|_| scenario.add_real_card(P0, "Plains", Zone::Library, db))
        .collect();
    let mut runner = scenario.build();

    cast(
        &mut runner,
        flashback,
        Cast {
            targets: vec![TargetRef::Object(consult)],
            ..Default::default()
        },
    )
    .expect("Flashback is cast");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );

    cast(
        &mut runner,
        consult,
        Cast {
            variant: Some("Flashback"),
            optional_costs: vec![true],
            ..Default::default()
        },
    )
    .expect("Consult the Star Charts is cast from the graveyard, kicked");
    assert!(on_stack(&runner, consult));
    let (trace, end) = drive(
        &mut runner,
        Answers {
            picks: vec![library[0], library[1]],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(zone(&runner, library[0]), Zone::Hand, "{trace:?}");
    assert_eq!(zone(&runner, library[1]), Zone::Hand, "kicked: two cards");
    assert_eq!(zone(&runner, consult), Zone::Exile, "flashback exiles it");
}

/// Earthbender Ascension's "When you do, if it has four or more quest counters
/// on it" is a reflexive trigger with an intervening "if": below four counters
/// it doesn't trigger, so no target is asked for. CR 603.4 + CR 603.12.
#[test]
fn earthbender_ascension_asks_no_target_below_four_counters() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let ascension = scenario.add_real_card(P0, "Earthbender Ascension", Zone::Battlefield, db);
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let forest = scenario.add_real_card(P0, "Forest", Zone::Hand, db);
    let mut runner = scenario.build();
    let card_id = runner.state().objects[&forest].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: forest,
            card_id,
        })
        .expect("play Forest");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(quest_counters(&runner, ascension), 1);
    assert!(
        !trace.prompts.iter().any(|p| p.contains("TargetSelection")),
        "no target below four counters: {trace:?}"
    );
    assert_eq!(plus_one_counters(&runner, bears), 0);
}

/// At the fourth quest counter the reflexive trigger does trigger and puts a
/// +1/+1 counter on the chosen creature.
#[test]
fn earthbender_ascension_puts_a_counter_at_four() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let ascension = scenario.add_real_card(P0, "Earthbender Ascension", Zone::Battlefield, db);
    scenario.with_counter(
        ascension,
        engine::types::counter::CounterType::Generic("quest".to_string()),
        3,
    );
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let forest = scenario.add_real_card(P0, "Forest", Zone::Hand, db);
    let mut runner = scenario.build();
    let card_id = runner.state().objects[&forest].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: forest,
            card_id,
        })
        .expect("play Forest");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            targets: vec![TargetRef::Object(bears)],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert_eq!(quest_counters(&runner, ascension), 4);
    assert_eq!(plus_one_counters(&runner, bears), 1, "{trace:?}");
}

/// Elven Passage's "You may behold an Elf" can't be done with no Elf on the
/// battlefield or in hand: saying yes beholds nothing, so "if you do" fails
/// and the land stays tapped. CR 701.4a + CR 608.2c.
///
/// This engine still asks the question in that case (the simulator no longer
/// does); the answer changes nothing.
#[test]
fn elven_passage_with_no_elf_to_behold_leaves_the_land_tapped() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let passage = scenario.add_real_card(P0, "Elven Passage", Zone::Battlefield, db);
    let forest = scenario.add_real_card(P0, "Forest", Zone::Library, db);
    let mut runner = scenario.build();
    runner
        .act(GameAction::ActivateAbility {
            source_id: passage,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Elven Passage is activated");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            picks: vec![forest],
            optional: vec![true],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "nothing left to answer: {end:?} {trace:?}"
    );
    assert_eq!(zone(&runner, forest), Zone::Battlefield);
    assert!(tapped(&runner, forest), "the land stays tapped: {trace:?}");
    assert_eq!(life(&runner, P0), 19);
}

/// With an Elf card in hand, beholding it untaps the land.
#[test]
fn elven_passage_beholding_an_elf_untaps_the_land() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let passage = scenario.add_real_card(P0, "Elven Passage", Zone::Battlefield, db);
    let elves = scenario.add_real_card(P0, "Llanowar Elves", Zone::Hand, db);
    let forest = scenario.add_real_card(P0, "Forest", Zone::Library, db);
    let mut runner = scenario.build();
    runner
        .act(GameAction::ActivateAbility {
            source_id: passage,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Elven Passage is activated");
    let (trace, end) = drive(
        &mut runner,
        Answers {
            picks: vec![forest, elves],
            optional: vec![true],
            ..Default::default()
        },
    );
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "nothing left to answer: {end:?} {trace:?}"
    );
    assert_eq!(zone(&runner, forest), Zone::Battlefield);
    assert!(!tapped(&runner, forest), "the land is untapped: {trace:?}");
    assert_eq!(zone(&runner, elves), Zone::Hand, "revealed, not moved");
}

/// Great Hall of the Biblioplex's {5} animation, paid automatically with six
/// other lands untapped, leaves the Hall itself untapped: the player chooses
/// what to tap, and the Hall is about to be a creature. CR 601.2g + CR 602.2b.
#[test]
fn great_hall_animation_auto_payment_leaves_the_hall_untapped() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let hall = scenario.add_real_card(P0, HALL, Zone::Battlefield, db);
    for name in ["Island", "Island", "Island", "Plains", "Plains", "Plains"] {
        scenario.add_real_card(P0, name, Zone::Battlefield, db);
    }
    scenario.add_real_card(P0, "No More Lies", Zone::Hand, db);
    let mut runner = scenario.build();
    runner
        .act(GameAction::ActivateAbility {
            source_id: hall,
            ability_index: 2,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("the animation is activated");
    let (trace, end) = drive(&mut runner, Answers::default());
    assert!(
        matches!(end, WaitingFor::Priority { .. }),
        "{end:?} {trace:?}"
    );
    assert!(is_creature(&runner, hall), "Great Hall is animated");
    assert!(!tapped(&runner, hall), "Great Hall did not pay for itself");
}
