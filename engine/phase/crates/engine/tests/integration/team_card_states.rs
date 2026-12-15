//! Card states the team table draws at a glance, read from what the client
//! receives (thread "Design visual effects for card states", 2026-12-15).
//!
//! Each test plays a real card, then checks the client wire carries the fact
//! the table reads: a pending end-step exile (CR 603.7), a change that ends
//! this turn (CR 514.2) apart from a lasting one, borrowed control, summoning
//! sickness (CR 302.6), phasing, counters, abilities lost (CR 613.1f) and a
//! permanent the next untap step skips (CR 502.3). Where the fact ends, the
//! test plays on to the point it should be gone.
//!
//! With `TEAM_TABLE_FIXTURES=<dir>` set, each state is also written there as
//! the client receives it; the client's card-state tests render those files.

use std::path::Path;

use engine::game::derived_views::ClientGameStateRef;
use engine::game::layers::evaluate_layers;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::{ContinuousModification, Duration, TargetFilter, TargetRef};
use engine::types::actions::{AlternativeCastDecision, GameAction};
use engine::types::counter::CounterType;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;
use serde_json::Value;

use crate::support::shared_card_db;

fn pool(types: &[ManaType]) -> Vec<ManaUnit> {
    types
        .iter()
        .map(|&mana| ManaUnit::new(mana, ObjectId(0), false, vec![]))
        .collect()
}

/// Casts `spell` (warped when `warp`) at `target`, then resolves everything,
/// pointing any triggered ability at `trigger_target`.
fn play(
    runner: &mut GameRunner,
    spell: ObjectId,
    target: Option<ObjectId>,
    warp: bool,
    trigger_target: Option<ObjectId>,
) {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("the spell is castable");
    for _ in 0..40 {
        let action = match &runner.state().waiting_for {
            WaitingFor::AlternativeCastChoice { .. } => GameAction::ChooseAlternativeCast {
                choice: if warp {
                    AlternativeCastDecision::Alternative
                } else {
                    AlternativeCastDecision::Normal
                },
            },
            WaitingFor::OptionalCostChoice { .. } => GameAction::DecideOptionalCost { index: 1 },
            WaitingFor::TargetSelection { .. } => GameAction::SelectTargets {
                targets: target.map(TargetRef::Object).into_iter().collect(),
            },
            WaitingFor::TriggerTargetSelection { .. } => GameAction::SelectTargets {
                targets: trigger_target.map(TargetRef::Object).into_iter().collect(),
            },
            WaitingFor::ManaPayment { .. } => GameAction::PassPriority,
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return,
            WaitingFor::Priority { .. } => {
                runner.resolve_top();
                continue;
            }
            other => panic!("unexpected prompt: {other:?}"),
        };
        runner.act(action).expect("the play advances");
    }
    panic!("the play never finished");
}

/// The state as `viewer`'s client receives it; written out for the client
/// tests when `TEAM_TABLE_FIXTURES` is set.
fn received(runner: &GameRunner, viewer: PlayerId, name: &str) -> Value {
    let value = serde_json::to_value(ClientGameStateRef::wrap(runner.state(), Some(viewer)))
        .expect("the client state serializes");
    if let Some(dir) = std::env::var_os("TEAM_TABLE_FIXTURES") {
        let path = Path::new(&dir).join(format!("{name}.json"));
        std::fs::write(&path, serde_json::to_string(&slim(&value)).unwrap())
            .expect("fixture written");
    }
    value
}

/// Drops the parts of each object the table doesn't read on the battlefield,
/// to keep the fixture files small.
fn slim(value: &Value) -> Value {
    let mut value = value.clone();
    if let Some(objects) = value["state"]["objects"].as_object_mut() {
        for obj in objects.values_mut() {
            if let Some(map) = obj.as_object_mut() {
                for key in [
                    "abilities",
                    "trigger_definitions",
                    "replacement_definitions",
                    "static_definitions",
                    "printed_ref",
                    "back_face",
                ] {
                    map.remove(key);
                }
            }
        }
    }
    value
}

fn object<'a>(wire: &'a Value, id: ObjectId) -> &'a Value {
    &wire["state"]["objects"][id.0.to_string()]
}

/// What the client is told ends this turn for `id`, or `Null` when nothing.
fn this_turn<'a>(wire: &'a Value, id: ObjectId) -> &'a Value {
    &wire["derived"]["this_turn_changes"][id.0.to_string()]
}

fn listed(wire: &Value, view: &str, id: ObjectId) -> bool {
    wire["derived"][view]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|v| v == id.0))
}

/// Plays on to `player`'s next upkeep, attacking with nothing on the way.
fn to_next_upkeep(runner: &mut GameRunner, player: PlayerId) {
    for _ in 0..4 {
        runner.advance_to_upkeep();
        match runner.state().waiting_for {
            WaitingFor::DeclareAttackers { .. } => {
                runner.declare_attackers(&[]).expect("no attack");
            }
            _ if runner.state().phase == Phase::Upkeep
                && runner.state().active_player == player =>
            {
                return;
            }
            ref other => panic!("stopped at {other:?}"),
        }
    }
    panic!("never reached {player:?}'s upkeep");
}

fn main_phase() -> GameScenario {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario
}

#[test]
fn warped_creature_is_marked_as_leaving_and_cant_attack_yet() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let riddler = scenario.add_real_card(P0, "Quantum Riddler", Zone::Hand, db);
    scenario.with_library_top(P0, &["Island", "Island", "Island"]);
    scenario.with_mana_pool(P0, pool(&[ManaType::Blue, ManaType::Colorless]));
    let mut runner = scenario.build();
    play(&mut runner, riddler, None, true, None);
    for viewer in [P0, P1] {
        let wire = received(
            &runner,
            viewer,
            if viewer == P0 {
                "warp-own"
            } else {
                "warp-theirs"
            },
        );
        let triggers = wire["derived"]["delayed_triggers"].as_array().unwrap();
        assert!(
            triggers
                .iter()
                .any(|t| t["removes_from_battlefield"] == true
                    && t["objects"] == serde_json::json!([riddler.0])),
            "{triggers:?}"
        );
        assert_eq!(object(&wire, riddler)["has_summoning_sickness"], true);
    }
}

#[test]
fn a_token_exiled_at_end_step_is_marked_as_leaving() {
    // Elemental Appeal's delayed exile names the token it created through a
    // tracked set, not a target or "this".
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let appeal = scenario.add_real_card(P0, "Elemental Appeal", Zone::Hand, db);
    scenario.with_mana_pool(P0, pool(&[ManaType::Red; 4]));
    let mut runner = scenario.build();
    play(&mut runner, appeal, None, false, None);
    let token = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .find(|id| runner.state().objects[id].name == "Elemental")
        .expect("the Elemental token is on the battlefield");
    let wire = received(&runner, P1, "elemental-appeal");
    let triggers = wire["derived"]["delayed_triggers"].as_array().unwrap();
    assert!(
        triggers
            .iter()
            .any(|t| t["removes_from_battlefield"] == true
                && t["objects"] == serde_json::json!([token.0])),
        "{triggers:?}"
    );
}

#[test]
fn giant_growth_is_marked_for_this_turn_and_gone_next_turn() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let growth = scenario.add_real_card(P0, "Giant Growth", Zone::Hand, db);
    scenario.with_mana_pool(P0, pool(&[ManaType::Green]));
    scenario.with_library_top(P1, &["Island", "Island"]);
    let mut runner = scenario.build();
    play(&mut runner, growth, Some(bears), false, None);
    let wire = received(&runner, P1, "giant-growth");
    assert_eq!(object(&wire, bears)["power"], 5);
    assert_eq!(object(&wire, bears)["base_power"], 2);
    assert_eq!(
        this_turn(&wire, bears)["changed"],
        serde_json::json!(["Power", "Toughness"])
    );
    assert_eq!(this_turn(&wire, bears)["power_change"], 3);
    assert_eq!(this_turn(&wire, bears)["toughness_change"], 3);

    to_next_upkeep(&mut runner, P1);
    let wire = serde_json::to_value(ClientGameStateRef::wrap(runner.state(), Some(P1))).unwrap();
    assert_eq!(object(&wire, bears)["power"], 2);
    assert!(
        this_turn(&wire, bears).is_null(),
        "{}",
        this_turn(&wire, bears)
    );
}

/// Outside review of PR 140: a 2/2 with three +1/+1 counters shrunk by
/// Disfigure is 3/3, above its printed 2/2, yet the change that ends this turn
/// took it down. The wire says which way this turn's effects moved it.
#[test]
fn a_shrink_on_a_grown_creature_reads_as_a_drop() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let bears = scenario.add_real_card(P1, "Grizzly Bears", Zone::Battlefield, db);
    scenario.with_counter(bears, CounterType::Plus1Plus1, 3);
    let disfigure = scenario.add_real_card(P0, "Disfigure", Zone::Hand, db);
    scenario.with_mana_pool(P0, pool(&[ManaType::Black]));
    let mut runner = scenario.build();
    play(&mut runner, disfigure, Some(bears), false, None);
    let wire = received(&runner, P0, "disfigure-on-counters");
    assert_eq!(object(&wire, bears)["power"], 3);
    assert_eq!(object(&wire, bears)["base_power"], 2);
    assert_eq!(this_turn(&wire, bears)["power_change"], -2);
    assert_eq!(this_turn(&wire, bears)["toughness_change"], -2);
}

/// A keyword granted until end of combat is told apart from one granted
/// until end of turn. No card in the test pool grants a keyword until end of
/// combat, so the effect is installed the way a resolving one would be.
#[test]
fn a_keyword_until_end_of_combat_is_marked_as_ending_with_combat() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let mut runner = scenario.build();
    let grant = |runner: &mut GameRunner, duration: Duration, keyword: Keyword| {
        runner.state_mut().add_transient_continuous_effect(
            bears,
            P0,
            duration,
            TargetFilter::SpecificObject { id: bears },
            vec![ContinuousModification::AddKeyword { keyword }],
            None,
        );
    };
    grant(&mut runner, Duration::UntilEndOfCombat, Keyword::Flying);
    grant(&mut runner, Duration::UntilEndOfCombat, Keyword::Trample);
    grant(&mut runner, Duration::UntilEndOfTurn, Keyword::Trample);
    runner.state_mut().layers_dirty.mark_full();
    evaluate_layers(runner.state_mut());
    let wire = received(&runner, P1, "flying-until-combat");
    let changes = this_turn(&wire, bears);
    assert_eq!(
        changes["keywords"],
        serde_json::json!(["Trample", "Flying"]),
        "{changes}"
    );
    // Trample is also granted until end of turn, so it stays past combat.
    assert_eq!(
        changes["keywords_until_combat"],
        serde_json::json!(["Flying"]),
        "{changes}"
    );
}

#[test]
fn an_aura_is_a_lasting_change_not_a_this_turn_one() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let aura = scenario.add_real_card(P0, "Unholy Strength", Zone::Hand, db);
    scenario.with_mana_pool(P0, pool(&[ManaType::Black]));
    let mut runner = scenario.build();
    play(&mut runner, aura, Some(bears), false, None);
    let wire = received(&runner, P1, "unholy-strength");
    assert_eq!(object(&wire, bears)["power"], 4);
    assert!(
        this_turn(&wire, bears).is_null(),
        "{}",
        this_turn(&wire, bears)
    );
}

#[test]
fn act_of_treason_is_borrowed_control_that_ends_this_turn() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let bears = scenario.add_real_card(P1, "Grizzly Bears", Zone::Battlefield, db);
    let treason = scenario.add_real_card(P0, "Act of Treason", Zone::Hand, db);
    scenario.with_mana_pool(
        P0,
        pool(&[ManaType::Red, ManaType::Colorless, ManaType::Colorless]),
    );
    let mut runner = scenario.build();
    play(&mut runner, treason, Some(bears), false, None);
    let wire = received(&runner, P0, "act-of-treason");
    assert_eq!(object(&wire, bears)["owner"], 1);
    assert_eq!(object(&wire, bears)["controller"], 0);
    let changed = this_turn(&wire, bears)["changed"].as_array().unwrap();
    assert!(changed.iter().any(|c| c == "Control"), "{changed:?}");
}

#[test]
fn snakeskin_veil_counter_lasts_and_its_hexproof_is_this_turn() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let veil = scenario.add_real_card(P0, "Snakeskin Veil", Zone::Hand, db);
    scenario.with_mana_pool(P0, pool(&[ManaType::Green]));
    let mut runner = scenario.build();
    play(&mut runner, veil, Some(bears), false, None);
    let wire = received(&runner, P1, "snakeskin-veil");
    assert_eq!(object(&wire, bears)["counters"]["P1P1"], 1);
    assert_eq!(
        this_turn(&wire, bears)["keywords"],
        serde_json::json!(["Hexproof"])
    );
    // The counter's +1/+1 lasts: it is not a this-turn change.
    assert!(
        this_turn(&wire, bears).get("changed").is_none(),
        "{}",
        this_turn(&wire, bears)
    );
}

#[test]
fn turn_to_frog_takes_its_abilities_for_the_turn() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let bears = scenario.add_real_card(P1, "Grizzly Bears", Zone::Battlefield, db);
    let frog = scenario.add_real_card(P0, "Turn to Frog", Zone::Hand, db);
    scenario.with_mana_pool(P0, pool(&[ManaType::Blue, ManaType::Colorless]));
    let mut runner = scenario.build();
    play(&mut runner, frog, Some(bears), false, None);
    let wire = received(&runner, P0, "turn-to-frog");
    assert_eq!(object(&wire, bears)["zone"], "Battlefield");
    assert_eq!(object(&wire, bears)["power"], 1);
    let changed = this_turn(&wire, bears)["changed"].as_array().unwrap();
    for change in ["Power", "Toughness", "LostAbilities"] {
        assert!(changed.iter().any(|c| c == change), "{change}: {changed:?}");
    }
    assert!(listed(&wire, "lost_all_abilities", bears));
}

#[test]
fn press_for_answers_holds_it_tapped_through_one_untap_step() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let bears = scenario.add_real_card(P1, "Grizzly Bears", Zone::Battlefield, db);
    let press = scenario.add_real_card(P0, "Press for Answers", Zone::Hand, db);
    scenario.with_mana_pool(P0, pool(&[ManaType::Blue, ManaType::Colorless]));
    scenario.with_library_top(P1, &["Island", "Island"]);
    let mut runner = scenario.build();
    play(&mut runner, press, Some(bears), false, None);
    let wire = received(&runner, P0, "press-for-answers");
    assert_eq!(object(&wire, bears)["tapped"], true);
    assert!(listed(&wire, "doesnt_untap", bears), "{}", wire["derived"]);

    // P1's untap step skips it, and then the effect is spent.
    to_next_upkeep(&mut runner, P1);
    let wire = serde_json::to_value(ClientGameStateRef::wrap(runner.state(), Some(P1))).unwrap();
    assert_eq!(object(&wire, bears)["tapped"], true);
    assert!(!listed(&wire, "doesnt_untap", bears), "{}", wire["derived"]);
}

#[test]
fn teferis_protection_phases_out_and_floodpits_drowner_stuns() {
    let Some(db) = shared_card_db() else { return };
    let mut scenario = main_phase();
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let protection = scenario.add_real_card(P0, "Teferi's Protection", Zone::Hand, db);
    scenario.with_mana_pool(
        P0,
        pool(&[ManaType::White, ManaType::Colorless, ManaType::Colorless]),
    );
    let mut runner = scenario.build();
    play(&mut runner, protection, None, false, None);
    let wire = received(&runner, P1, "teferis-protection");
    assert_eq!(object(&wire, bears)["phase_status"]["status"], "PhasedOut");

    let mut scenario = main_phase();
    let hydra = scenario.add_real_card(P1, "Grizzly Bears", Zone::Battlefield, db);
    let drowner = scenario.add_real_card(P0, "Floodpits Drowner", Zone::Hand, db);
    scenario.with_mana_pool(P0, pool(&[ManaType::Blue, ManaType::Colorless]));
    let mut runner = scenario.build();
    play(&mut runner, drowner, None, false, Some(hydra));
    let wire = received(&runner, P0, "floodpits-drowner");
    assert_eq!(object(&wire, hydra)["tapped"], true);
    assert_eq!(object(&wire, hydra)["counters"]["stun"], 1);
    assert_eq!(object(&wire, drowner)["has_summoning_sickness"], true);
}
