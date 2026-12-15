//! What both players hear when a spell is cast and what they remember after
//! (team table mechanics audit, items 1 and 4).
//!
//! CR 601.2b + CR 601.2f: the caster announces X, kicker, optional additional
//! costs (bargain, gift, replicate) and an alternative cost (evoke, warp). The
//! stack row's paid facts now name which additional cost was paid, and the
//! cast's log line keeps the facts after the spell leaves the stack.
//!
//! CR 603.7: a delayed trigger (warp's end-step exile) is public. The derived
//! view lists it with the permanent it acts on and a sentence, and when it
//! triggers its stack row reads as that sentence instead of a bare
//! "Triggered ability".

use engine::game::derived_views::{derive_views, StackPaidFactView};
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::{AdditionalCostOrigin, TargetRef};
use engine::types::actions::{AlternativeCastDecision, GameAction};
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::log::{GameLogEntry, LogSegment};
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn pool(types: &[ManaType]) -> Vec<ManaUnit> {
    types
        .iter()
        .map(|&mana| ManaUnit::new(mana, ObjectId(0), false, vec![]))
        .collect()
}

fn log_text(entries: &[GameLogEntry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| {
            entry
                .segments
                .iter()
                .map(|segment| match segment {
                    LogSegment::Text(text) | LogSegment::Mana(text) | LogSegment::Keyword(text) => {
                        text.clone()
                    }
                    LogSegment::CardName { name, .. } | LogSegment::PlayerName { name, .. } => {
                        name.clone()
                    }
                    LogSegment::Number(n) => n.to_string(),
                    LogSegment::Zone(zone) => format!("{zone:?}"),
                })
                .collect::<String>()
        })
        .collect()
}

/// Casts `spell` answering every announcement prompt: pay optional costs when
/// `pay`, take the alternative cost when `alternative`, promise gifts to P1,
/// and choose `target`. Returns the log lines written on the way.
fn cast(
    runner: &mut GameRunner,
    spell: ObjectId,
    pay: bool,
    alternative: bool,
    target: Option<TargetRef>,
) -> Vec<String> {
    let card_id = runner.state().objects[&spell].card_id;
    let mut lines = log_text(
        &runner
            .act(GameAction::CastSpell {
                object_id: spell,
                card_id,
                targets: vec![],
                payment_mode: CastPaymentMode::Auto,
            })
            .expect("the spell is castable")
            .log_entries,
    );
    for _ in 0..20 {
        let action = match &runner.state().waiting_for {
            WaitingFor::OptionalCostChoice { .. } => GameAction::DecideOptionalCost {
                index: if pay { 0 } else { 1 },
            },
            WaitingFor::AlternativeCastChoice { .. } => GameAction::ChooseAlternativeCast {
                choice: if alternative {
                    AlternativeCastDecision::Alternative
                } else {
                    AlternativeCastDecision::Normal
                },
            },
            WaitingFor::ChooseGiftRecipient { .. } => {
                GameAction::ChooseGiftRecipient { opponent: P1 }
            }
            WaitingFor::TargetSelection { .. } => GameAction::SelectTargets {
                targets: target.clone().into_iter().collect(),
            },
            WaitingFor::ManaPayment { .. } => GameAction::PassPriority,
            WaitingFor::Priority { .. } => return lines,
            other => panic!("unexpected prompt while casting: {other:?}"),
        };
        lines.extend(log_text(
            &runner.act(action).expect("the cast advances").log_entries,
        ));
    }
    panic!("the cast never finished");
}

fn paid(runner: &GameRunner, spell: ObjectId) -> Vec<StackPaidFactView> {
    derive_views(runner.state(), Some(P1))
        .stack_entry_details
        .get(&spell)
        .expect("the spell has a stack row")
        .paid
        .clone()
}

#[test]
fn kicked_burst_lightning_is_announced_on_the_stack_and_in_the_log() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, "Burst Lightning", Zone::Hand, db);
    scenario.with_mana_pool(
        P0,
        pool(&[
            ManaType::Red,
            ManaType::Colorless,
            ManaType::Colorless,
            ManaType::Colorless,
            ManaType::Colorless,
        ]),
    );
    let mut runner = scenario.build();
    let lines = cast(&mut runner, spell, true, false, Some(TargetRef::Player(P1)));

    assert!(
        paid(&runner, spell)
            .iter()
            .any(|fact| matches!(fact, StackPaidFactView::Kicked { count: 1 })),
        "the opponent's stack row says it was kicked"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("casts") && line.contains("(kicked)")),
        "the cast's log line keeps the kicker: {lines:?}"
    );
}

#[test]
fn a_promised_gift_is_named_on_the_stack() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario.add_real_card(P0, "Into the Flood Maw", Zone::Hand, db);
    let bear = scenario.add_vanilla(P1, 2, 2);
    scenario.with_mana_pool(P0, pool(&[ManaType::Blue]));
    let mut runner = scenario.build();
    let lines = cast(
        &mut runner,
        spell,
        true,
        false,
        Some(TargetRef::Object(bear)),
    );

    assert!(
        paid(&runner, spell).iter().any(|fact| matches!(
            fact,
            StackPaidFactView::AdditionalCost {
                origin: AdditionalCostOrigin::Gift,
                count: 1,
                label,
            } if label == "gift promised"
        )),
        "the stack row names the gift: {:?}",
        paid(&runner, spell)
    );
    assert!(
        lines.iter().any(|line| line.contains("gift promised")),
        "the log keeps the gift: {lines:?}"
    );
}

#[test]
fn warp_end_step_exile_is_listed_and_named_when_it_triggers() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let riddler = scenario.add_real_card(P0, "Quantum Riddler", Zone::Hand, db);
    scenario.with_library_top(P0, &["Island", "Island", "Island"]);
    scenario.with_mana_pool(P0, pool(&[ManaType::Blue, ManaType::Colorless]));
    let mut runner = scenario.build();
    let lines = cast(&mut runner, riddler, false, true, None);
    assert!(
        lines.iter().any(|line| line.contains("(warped)")),
        "the log says it was warped: {lines:?}"
    );
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&riddler].zone, Zone::Battlefield);

    // Both seats see the pending exile, on the Riddler.
    for viewer in [P0, P1] {
        let views = derive_views(runner.state(), Some(viewer)).delayed_triggers;
        assert_eq!(views.len(), 1, "one pending delayed trigger: {views:?}");
        let view = &views[0];
        assert_eq!(view.objects, vec![riddler]);
        assert_eq!(view.label, "Exile at end step");
        assert!(
            view.text
                .starts_with("At the beginning of the next end step, exile Quantum Riddler"),
            "{}",
            view.text
        );
        assert!(view.text.contains("warp"), "{}", view.text);
        // The table draws the Riddler as leaving at the end of the turn.
        assert!(view.removes_from_battlefield, "{view:?}");
    }

    // When it triggers, its stack row says what it does.
    runner.advance_to_end_step();
    let views = derive_views(runner.state(), Some(P1));
    let description = runner
        .state()
        .stack
        .iter()
        .find_map(|entry| views.stack_entry_details.get(&entry.id))
        .and_then(|detail| detail.ability_description.clone())
        .expect("the end-step trigger is on the stack with a description");
    assert!(
        description.starts_with("Exile Quantum Riddler"),
        "{description}"
    );
}

/// Flickerwisp's "return that card at the beginning of the next end step" is a
/// delayed trigger too, but it brings a card back: the table must not draw
/// anything as leaving because of it.
#[test]
fn a_delayed_return_is_not_drawn_as_leaving() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let bears = scenario.add_real_card(P1, "Grizzly Bears", Zone::Battlefield, db);
    let wisp = scenario.add_real_card(P0, "Flickerwisp", Zone::Hand, db);
    scenario.with_mana_pool(
        P0,
        pool(&[ManaType::White, ManaType::White, ManaType::Colorless]),
    );
    let mut runner = scenario.build();
    cast(&mut runner, wisp, false, false, None);
    for _ in 0..20 {
        match &runner.state().waiting_for {
            WaitingFor::TriggerTargetSelection { .. } => {
                runner
                    .act(GameAction::SelectTargets {
                        targets: vec![TargetRef::Object(bears)],
                    })
                    .expect("Flickerwisp targets the Bears");
            }
            _ if runner.state().stack.is_empty() => break,
            _ => runner.resolve_top(),
        }
    }
    assert_eq!(runner.state().objects[&wisp].zone, Zone::Battlefield);
    assert_eq!(runner.state().objects[&bears].zone, Zone::Exile);
    let views = derive_views(runner.state(), Some(P1)).delayed_triggers;
    assert_eq!(views.len(), 1, "the return waits: {views:?}");
    assert!(!views[0].removes_from_battlefield, "{:?}", views[0]);
}
