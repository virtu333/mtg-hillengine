//! Issue #5287 — Samwise the Stouthearted ETB with no eligible graveyard return.
//!
//! Oracle: Flash
//! When Samwise enters, choose up to one target permanent card in your graveyard
//! that was put there from the battlefield this turn. Return it to your hand.
//! Then the Ring tempts you.
//!
//! When zero graveyard cards qualify, the optional target is declined and the
//! bounce anaphor must not fall back to Samwise himself; Ring temptation still
//! resolves.

use engine::game::scenario::{GameScenario, P0};
use engine::game::zones::move_to_zone;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;
use engine::types::ObjectId;

const SAMWISE_ORACLE: &str = "Flash\nWhen Samwise enters, choose up to one target permanent card in your graveyard that was put there from the battlefield this turn. Return it to your hand. Then the Ring tempts you.";

fn white_mana_pool() -> Vec<ManaUnit> {
    vec![
        ManaUnit::new(ManaType::White, ObjectId(0), false, vec![]),
        ManaUnit::new(ManaType::Colorless, ObjectId(0), false, vec![]),
    ]
}

#[test]
fn samwise_etb_with_no_graveyard_return_stays_on_battlefield_and_tempts_ring() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.with_mana_pool(P0, white_mana_pool());
    let samwise = scenario
        .add_creature_to_hand_from_oracle(P0, "Samwise the Stouthearted", 2, 1, SAMWISE_ORACLE)
        .id();

    let mut runner = scenario.build();
    runner.cast(samwise).resolve();

    assert_eq!(
        runner.state().objects.get(&samwise).map(|o| o.zone),
        Some(Zone::Battlefield),
        "declining the up-to-one graveyard return must not bounce Samwise to hand"
    );
    assert_eq!(
        runner.state().ring_level.get(&P0).copied(),
        Some(1),
        "Ring temptation must still resolve after a declined optional return"
    );
}

#[test]
fn samwise_etb_returns_creature_put_into_graveyard_from_battlefield_this_turn() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.with_mana_pool(P0, white_mana_pool());
    let victim = scenario.add_creature(P0, "Fallen Knight", 2, 2).id();
    let samwise = scenario
        .add_creature_to_hand_from_oracle(P0, "Samwise the Stouthearted", 2, 1, SAMWISE_ORACLE)
        .id();

    let mut runner = scenario.build();
    let mut events = Vec::new();
    move_to_zone(runner.state_mut(), victim, Zone::Graveyard, &mut events);

    let outcome = runner.cast(samwise).target_object(victim).resolve();

    outcome.assert_zone(&[victim], Zone::Hand);
    outcome.assert_zone(&[samwise], Zone::Battlefield);
    assert_eq!(
        runner.state().ring_level.get(&P0).copied(),
        Some(1),
        "Ring temptation follows a successful optional return"
    );
}

// ---------------------------------------------------------------------------
// The declined-head skip asks whether a reader NEEDS the referent. A pure
// exclusion of the parent ("all OTHER creatures") does not: with no target
// chosen it excludes nothing (CR 115.6 + CR 608.2c), so the mass instruction
// still affects every creature. The "return it" reader above keeps being
// skipped.
// ---------------------------------------------------------------------------

// The exclusion is lowered as `And { Creature, Not { ParentTarget } }` for the
// airbend verb (Avatar's Wrath's own sentence, without its other paragraphs).
// Other verbs ("destroy/exile all other creatures") currently lower "other" to
// `FilterProp::Another` instead, which this skip never sees.
const SPARE_ONE_SWEEPER: &str =
    "Choose up to one target creature, then airbend all other creatures.";

fn spare_one_sweeper_board() -> (engine::game::scenario::GameRunner, ObjectId, [ObjectId; 2]) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mine = scenario.add_creature(P0, "Mine", 2, 2).id();
    let theirs = scenario
        .add_creature(engine::game::scenario::P1, "Theirs", 2, 2)
        .id();
    let spell = scenario
        .add_spell_to_hand_from_oracle(P0, "Spare One Sweeper", false, SPARE_ONE_SWEEPER)
        .with_mana_cost(engine::types::mana::ManaCost::generic(0))
        .id();
    (scenario.build(), spell, [mine, theirs])
}

#[test]
fn up_to_one_head_declined_still_runs_an_all_other_exclusion_over_everything() {
    let (mut runner, spell, [mine, theirs]) = spare_one_sweeper_board();
    runner.cast(spell).resolve();
    assert_eq!(runner.state().objects[&spell].zone, Zone::Graveyard);
    assert_eq!(
        runner.state().objects[&mine].zone,
        Zone::Exile,
        "no creature was chosen, so none is spared"
    );
    assert_eq!(runner.state().objects[&theirs].zone, Zone::Exile);
}

#[test]
fn up_to_one_head_chosen_spares_exactly_its_target() {
    let (mut runner, spell, [mine, theirs]) = spare_one_sweeper_board();
    runner.cast(spell).target_objects(&[mine]).resolve();
    assert_eq!(
        runner.state().objects[&mine].zone,
        Zone::Battlefield,
        "the chosen creature is not one of the 'other' creatures"
    );
    assert_eq!(runner.state().objects[&theirs].zone, Zone::Exile);
}
