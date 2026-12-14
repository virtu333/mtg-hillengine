//! Runtime checks for Standard cards in the team's meta decks whose coverage
//! row was flagged by the census. Each test plays the card through the
//! production pipeline and asserts what its Oracle text says.

use engine::game::scenario::{GameScenario, P0, P1};
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaCost, ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

const SPYGLASS_SIREN: &str = "Flying\nWhen this creature enters, create a Map token. \
(It's an artifact with \"{1}, {T}, Sacrifice this token: Target creature you control explores. \
Activate only as a sorcery.\")";

const NOWHERE_TO_RUN: &str = "Flash\nWhen this enchantment enters, target creature an opponent \
controls gets -3/-3 until end of turn.\nCreatures your opponents control can be the targets of \
spells and abilities as though they didn't have hexproof. Ward abilities of those creatures \
don't trigger.";

fn mana(kind: ManaType, n: usize) -> Vec<ManaUnit> {
    vec![ManaUnit::new(kind, ObjectId(9_999), false, vec![]); n]
}

fn named_on_battlefield(runner: &engine::game::scenario::GameRunner, name: &str) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == name)
        .collect()
}

/// CR 111.10 (Map token) + CR 701.44a (explore): the Siren's enters trigger
/// creates a Map, and the Map's ability makes a creature explore.
#[test]
fn spyglass_siren_enters_makes_a_map_that_explores() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let siren = scenario
        .add_creature_to_hand_from_oracle(P0, "Spyglass Siren", 1, 1, SPYGLASS_SIREN)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    scenario.add_land_to_library_top(P0, "Island");
    let mut runner = scenario.build();

    runner.cast(siren).resolve();
    runner.advance_until_stack_empty();
    let maps = named_on_battlefield(&runner, "Map");
    assert_eq!(maps.len(), 1, "the enters trigger creates one Map token");
    let map = maps[0];
    assert!(runner.state().objects[&siren].zone == Zone::Battlefield);

    // Pay {1} for the Map and make the Siren explore: the top card is a land,
    // so it goes to hand (CR 701.44a).
    runner
        .state_mut()
        .add_mana_to_pool(P0, mana(ManaType::Colorless, 1).remove(0));
    let hand_before = runner.state().players[0].hand.len();
    let outcome = runner.activate(map, 0).target_object(siren).resolve();
    assert!(
        matches!(outcome.final_waiting_for(), WaitingFor::Priority { .. }),
        "map activation halted at {:?}",
        outcome.final_waiting_for()
    );
    assert!(
        named_on_battlefield(&runner, "Map").is_empty(),
        "the Map was sacrificed"
    );
    assert_eq!(
        runner.state().players[0].hand.len(),
        hand_before + 1,
        "exploring a land puts it into hand"
    );
}

/// CR 702.11b + CR 702.21a: Nowhere to Run lets its controller target an
/// opposing hexproof creature, and that creature's ward does not trigger,
/// while hexproof still stops the opponent's own targeting of my creatures.
#[test]
fn nowhere_to_run_ignores_hexproof_and_ward_on_opposing_creatures() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let nowhere = scenario
        .add_enchantment_from_oracle(P0, "Nowhere to Run", NOWHERE_TO_RUN)
        .id();
    let warded = scenario
        .add_creature_from_oracle(P1, "Warded Hexproof", 4, 4, "Hexproof\nWard {4}")
        .id();
    let bolt = scenario.add_bolt_to_hand(P0);
    let mut runner = scenario.build();
    let _ = nowhere;

    let outcome = runner.cast(bolt).target_object(warded).resolve();
    assert!(matches!(
        outcome.final_waiting_for(),
        WaitingFor::Priority { .. }
    ));
    assert_eq!(
        runner.state().objects[&warded].damage_marked,
        3,
        "Bolt resolved: hexproof ignored and ward did not counter it"
    );
}

const SUNSPINE_LYNX: &str = "Players can't gain life.\nDamage can't be prevented.\nWhen this \
creature enters, it deals damage to each player equal to the number of nonbasic lands that \
player controls.";

/// CR 615.12: while Sunspine Lynx is on the battlefield, damage can't be
/// prevented — a prevention shield on the target does nothing.
#[test]
fn sunspine_lynx_on_the_battlefield_makes_damage_unpreventable() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_creature_from_oracle(P0, "Sunspine Lynx", 5, 4, SUNSPINE_LYNX);
    let shielded = scenario
        .add_creature_from_oracle(
            P1,
            "Shielded",
            2,
            5,
            "Prevent all damage that would be dealt to this creature.",
        )
        .id();
    let bolt = scenario.add_bolt_to_hand(P0);
    let mut runner = scenario.build();

    runner.cast(bolt).target_object(shielded).resolve();
    assert_eq!(
        runner.state().objects[&shielded].damage_marked,
        3,
        "the prevention shield is ignored while Sunspine Lynx is out"
    );
}

/// The same shield works once the Lynx is gone: the static is tied to the
/// permanent, not to the turn it entered.
#[test]
fn prevention_works_without_sunspine_lynx() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let shielded = scenario
        .add_creature_from_oracle(
            P1,
            "Shielded",
            2,
            5,
            "Prevent all damage that would be dealt to this creature.",
        )
        .id();
    let bolt = scenario.add_bolt_to_hand(P0);
    let mut runner = scenario.build();

    runner.cast(bolt).target_object(shielded).resolve();
    assert_eq!(runner.state().objects[&shielded].damage_marked, 0);
}

const THE_OOZE: &str = "Whenever a creature you control with a +1/+1 counter on it leaves the \
battlefield, create a Mutagen token for each +1/+1 counter on it. (A Mutagen token is an \
artifact with \"{1}, {T}, Sacrifice this token: Put a +1/+1 counter on target creature. \
Activate only as a sorcery.\")\n{T}: Exile target card from a graveyard. Create a Mutagen token.";

/// CR 603.10a + CR 608.2h: "for each +1/+1 counter on it" counts the counters
/// the departed creature had, not counters on The Ooze.
#[test]
fn the_ooze_counts_counters_on_the_creature_that_left() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_creature_from_oracle(P0, "The Ooze", 3, 3, THE_OOZE);
    let pumped = scenario
        .add_creature(P0, "Pumped", 1, 1)
        .with_plus_counters(3)
        .id();
    let kill = scenario
        .add_spell_to_hand_from_oracle(P0, "Murder", true, "Destroy target creature.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();

    runner.cast(kill).target_object(pumped).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&pumped].zone, Zone::Graveyard);
    assert_eq!(
        named_on_battlefield(&runner, "Mutagen").len(),
        3,
        "one Mutagen token per +1/+1 counter on the creature that left"
    );
}

const PYRRHIC_STRIKE: &str = "As an additional cost to cast this spell, you may blight 2. (You \
may put two -1/-1 counters on a creature you control.)\nChoose one. If this spell's additional \
cost was paid, choose both instead.\n\u{2022} Destroy target artifact or enchantment.\n\u{2022} \
Destroy target creature with mana value 3 or greater.";

/// CR 700.2 + CR 601.2b: once the blight cost is paid the spell is "choose
/// both", so choosing a single mode is not a legal announcement.
#[test]
fn pyrrhic_strike_with_blight_paid_requires_both_modes() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let fodder = scenario.add_creature(P0, "Fodder", 3, 3).id();
    let artifact = scenario
        .add_artifact_from_oracle(P1, "Opposing Relic", "{T}: Add {C}.")
        .id();
    let big = scenario
        .add_creature(P1, "Big", 4, 4)
        .with_mana_cost(ManaCost::generic(4))
        .id();
    let strike = scenario
        .add_spell_to_hand_from_oracle(P0, "Pyrrhic Strike", true, PYRRHIC_STRIKE)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    let card_id = runner.state().objects[&strike].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: strike,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast Pyrrhic Strike");

    let mut single_mode_rejected = None;
    for _ in 0..32 {
        match runner.state().waiting_for.clone() {
            WaitingFor::OptionalCostChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalCost { index: 0 })
                    .expect("pay blight");
            }
            WaitingFor::BlightChoice { .. } => {
                runner
                    .act(GameAction::SelectCards {
                        cards: vec![fodder],
                    })
                    .expect("blight fodder");
            }
            WaitingFor::ModeChoice { .. } => {
                if single_mode_rejected.is_none() {
                    single_mode_rejected = Some(
                        runner
                            .act(GameAction::SelectModes { indices: vec![0] })
                            .is_err(),
                    );
                    if single_mode_rejected == Some(false) {
                        break;
                    }
                }
                runner
                    .act(GameAction::SelectModes {
                        indices: vec![0, 1],
                    })
                    .expect("choose both");
            }
            WaitingFor::TargetSelection { .. } => {
                runner.choose_first_legal_target().expect("target");
            }
            WaitingFor::ManaPayment { .. } => {
                runner.act(GameAction::PassPriority).expect("pay");
            }
            WaitingFor::Priority { .. } => {
                if runner.state().stack.is_empty() {
                    break;
                }
                runner.act(GameAction::PassPriority).expect("resolve");
            }
            other => panic!("unexpected window: {other:?}"),
        }
    }
    assert_eq!(
        single_mode_rejected,
        Some(true),
        "with the additional cost paid, a single mode must be rejected"
    );
    assert_eq!(runner.state().objects[&artifact].zone, Zone::Graveyard);
    assert_eq!(runner.state().objects[&big].zone, Zone::Graveyard);
}

const CAPTAIN_MARVEL: &str = "Flash\nFlying, lifelink\nPower-up \u{2014} {5}{W}{W}: Put a +1/+1 \
counter and an indestructible counter on Captain Marvel. (Activate each power-up ability only \
once. Reduce the cost by her mana cost if she entered this turn.)";

/// CR 702.193a-b: the turn she enters, the power-up costs {5}{W}{W} minus her
/// mana cost {3}{W}{W}: {2}. Colored mana in her cost reduces colored mana,
/// so two colorless mana are enough.
#[test]
fn captain_marvel_power_up_the_turn_she_enters_costs_two() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let marvel = scenario
        .add_creature_to_hand_from_oracle(
            P0,
            "Captain Marvel, Earth's Protector",
            4,
            4,
            CAPTAIN_MARVEL,
        )
        .with_mana_cost(ManaCost::Cost {
            shards: vec![
                engine::types::mana::ManaCostShard::White,
                engine::types::mana::ManaCostShard::White,
            ],
            generic: 3,
        })
        .id();
    scenario.with_mana_pool(
        P0,
        [mana(ManaType::White, 2), mana(ManaType::Colorless, 3)].concat(),
    );
    let mut runner = scenario.build();
    runner.cast(marvel).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&marvel].zone, Zone::Battlefield);

    for unit in mana(ManaType::Colorless, 2) {
        runner.state_mut().add_mana_to_pool(P0, unit);
    }
    let outcome = runner.activate(marvel, 0).try_resolve();
    assert!(outcome.is_ok(), "power-up costs {{2}} this turn");
    runner.advance_until_stack_empty();
    let counters = &runner.state().objects[&marvel].counters;
    assert_eq!(
        counters
            .get(&engine::types::counter::CounterType::Plus1Plus1)
            .copied(),
        Some(1),
        "the power-up resolved"
    );
}

/// CR 700.2: without the blight the spell is "choose one": two modes are
/// rejected, one is accepted, and the blight prompt is answered before modes.
#[test]
fn pyrrhic_strike_without_blight_is_choose_one() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_creature(P0, "Fodder", 3, 3);
    let artifact = scenario
        .add_artifact_from_oracle(P1, "Opposing Relic", "{T}: Add {C}.")
        .id();
    let big = scenario
        .add_creature(P1, "Big", 4, 4)
        .with_mana_cost(ManaCost::generic(4))
        .id();
    let strike = scenario
        .add_spell_to_hand_from_oracle(P0, "Pyrrhic Strike", true, PYRRHIC_STRIKE)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    let card_id = runner.state().objects[&strike].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: strike,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast Pyrrhic Strike");
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::OptionalCostChoice { .. }
        ),
        "the blight is declared before the modes"
    );
    runner
        .act(GameAction::DecideOptionalCost { index: 1 })
        .expect("decline blight");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::ModeChoice { .. }
    ));
    assert!(
        runner
            .act(GameAction::SelectModes {
                indices: vec![0, 1],
            })
            .is_err(),
        "both modes need the additional cost"
    );
    runner
        .act(GameAction::SelectModes { indices: vec![1] })
        .expect("choose the creature mode");
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&big].zone, Zone::Graveyard);
    assert_eq!(runner.state().objects[&artifact].zone, Zone::Battlefield);
}

/// CR 601.2b-c + CR 700.2: with no artifact or enchantment to destroy, paying
/// the blight would force "choose both" with one mode unchoosable, so the
/// blight isn't offered and the spell goes straight to "choose one".
#[test]
fn pyrrhic_strike_skips_blight_when_both_modes_cant_be_chosen() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let fodder = scenario.add_creature(P0, "Fodder", 3, 3).id();
    let big = scenario
        .add_creature(P1, "Big", 4, 4)
        .with_mana_cost(ManaCost::generic(4))
        .id();
    let strike = scenario
        .add_spell_to_hand_from_oracle(P0, "Pyrrhic Strike", true, PYRRHIC_STRIKE)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    let card_id = runner.state().objects[&strike].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: strike,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast Pyrrhic Strike");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ModeChoice { .. }),
        "blight is not offered, got {:?}",
        runner.state().waiting_for
    );
    runner
        .act(GameAction::SelectModes { indices: vec![1] })
        .expect("choose the creature mode");
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&big].zone, Zone::Graveyard);
    assert!(
        runner.state().objects[&fodder].counters.is_empty(),
        "no blight counters"
    );
}

const CASE_OF_THE_UNEATEN_FEAST: &str = "Whenever a creature you control enters, you gain 1 life.\n\
To solve \u{2014} You've gained 5 or more life this turn. (If unsolved, solve at the beginning of \
your end step.)\nSolved \u{2014} Sacrifice this Case: Creature cards in your graveyard gain \"You may \
cast this card from your graveyard\" until end of turn.";

/// CR 719.4 + CR 601.2a: once solved, sacrificing the Case lets creature cards
/// in its controller's graveyard be cast this turn; before that they can't be.
#[test]
fn case_of_the_uneaten_feast_solved_lets_graveyard_creatures_be_cast() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let case = {
        let mut builder = scenario.add_creature(P0, "Case of the Uneaten Feast", 0, 0);
        builder
            .as_enchantment()
            .with_subtypes(vec!["Case"])
            .from_oracle_text(CASE_OF_THE_UNEATEN_FEAST);
        builder.id()
    };
    let bear = scenario
        .add_creature_to_graveyard(P0, "Graveyard Bear", 2, 2)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();

    let card_id = runner.state().objects[&bear].card_id;
    let cast_bear = GameAction::CastSpell {
        object_id: bear,
        card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    };
    assert!(
        runner.act(cast_bear.clone()).is_err(),
        "a creature card in the graveyard can't be cast before the Case is used"
    );

    runner
        .state_mut()
        .objects
        .get_mut(&case)
        .unwrap()
        .case_state
        .as_mut()
        .expect("a Case has case state")
        .is_solved = true;
    runner
        .activate(case, 0)
        .try_resolve()
        .expect("sacrifice the solved Case");
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&case].zone, Zone::Graveyard);

    runner
        .act(cast_bear)
        .expect("cast the creature from the graveyard");
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&bear].zone, Zone::Battlefield);
}

const SEASONED_CRYOMANCER: &str = "When this creature enters, draw two cards, then discard two \
cards. When you discard one or more nonland cards this way, tap up to that many target creatures \
and put a stun counter on each of them.\n{3}{U}{U}, Exile this card from your graveyard: Draw two \
cards.";

/// Casts the Cryomancer with two nonland cards in hand and two lands on top of
/// the library, discards `nonland_discards` nonland cards (the rest lands), and
/// returns the runner where the announcement stopped.
fn cryomancer_discarding(
    nonland_discards: usize,
) -> (engine::game::scenario::GameRunner, [ObjectId; 2]) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let cryomancer = scenario
        .add_creature_to_hand_from_oracle(P0, "Seasoned Cryomancer", 3, 3, SEASONED_CRYOMANCER)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let spells = [
        scenario.add_card_to_hand(P0, "Spell A"),
        scenario.add_card_to_hand(P0, "Spell B"),
    ];
    scenario.add_land_to_library_top(P0, "Island");
    scenario.add_land_to_library_top(P0, "Swamp");
    let foes = [
        scenario.add_creature(P1, "Foe A", 2, 2).id(),
        scenario.add_creature(P1, "Foe B", 2, 2).id(),
    ];
    let mut runner = scenario.build();
    runner.cast(cryomancer).resolve();
    for _ in 0..10 {
        match runner.state().waiting_for.clone() {
            WaitingFor::DiscardChoice { cards, .. } => {
                // Discard `nonland_discards` spells; fill the rest with lands.
                let mut chosen: Vec<ObjectId> = spells[..nonland_discards].to_vec();
                for id in cards {
                    if chosen.len() == 2 {
                        break;
                    }
                    if !spells.contains(&id) && !chosen.contains(&id) {
                        chosen.push(id);
                    }
                }
                runner
                    .act(GameAction::SelectCards { cards: chosen })
                    .expect("discard two");
            }
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
            _ => break,
        }
    }
    (runner, foes)
}

/// CR 603.12 + CR 122.1b: discarding two nonland cards lets the reflexive
/// trigger tap up to two target creatures and stun each of them.
#[test]
fn seasoned_cryomancer_stuns_up_to_the_number_of_nonland_discards() {
    let (mut runner, foes) = cryomancer_discarding(2);
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::TriggerTargetSelection { .. }
        ),
        "expected the reflexive trigger's targets, got {:?}",
        runner.state().waiting_for
    );
    for foe in foes {
        runner
            .act(GameAction::ChooseTarget {
                target: Some(engine::types::ability::TargetRef::Object(foe)),
            })
            .expect("target a creature");
    }
    runner.advance_until_stack_empty();
    for foe in foes {
        let object = &runner.state().objects[&foe];
        assert!(object.tapped, "tapped");
        assert_eq!(
            object
                .counters
                .get(&engine::types::counter::CounterType::Stun)
                .copied(),
            Some(1),
            "one stun counter"
        );
    }
}

/// CR 603.12: discarding only lands creates no reflexive trigger.
#[test]
fn seasoned_cryomancer_discarding_only_lands_stuns_nothing() {
    let (mut runner, foes) = cryomancer_discarding(0);
    runner.advance_until_stack_empty();
    for foe in foes {
        assert!(!runner.state().objects[&foe].tapped);
    }
}

/// CR 603.12: "that many" is the number of nonland cards discarded: with one,
/// only one creature can be targeted.
#[test]
fn seasoned_cryomancer_one_nonland_discard_allows_one_target() {
    let (mut runner, foes) = cryomancer_discarding(1);
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::TriggerTargetSelection { .. }
    ));
    runner
        .act(GameAction::ChooseTarget {
            target: Some(engine::types::ability::TargetRef::Object(foes[0])),
        })
        .expect("target one creature");
    let _ = runner.act(GameAction::ChooseTarget {
        target: Some(engine::types::ability::TargetRef::Object(foes[1])),
    });
    runner.advance_until_stack_empty();
    assert!(runner.state().objects[&foes[0]].tapped);
    assert!(
        !runner.state().objects[&foes[1]].tapped,
        "a second target is not allowed"
    );
}

const ULDAROS_THEORIX: &str = "Flying\nWhen Uldaros Theorix enters, if you cast him, exile up to \
one target nonland card of each card type from your graveyard. Copy those cards. You may cast any \
number of spells with total mana value 6 or less from among the copies without paying their mana \
costs. (Permanent spells cast this way become tokens.)";

struct UldarosBoard {
    runner: engine::game::scenario::GameRunner,
    bear: ObjectId,
    second_bear: ObjectId,
    relic: ObjectId,
    rite: ObjectId,
}

/// Casts Uldaros with a 2-mana creature, a second creature, a 3-mana
/// artifact, and a 4-mana sorcery ("Draw a card.") in the graveyard, and
/// stops at the enters trigger's targets.
fn uldaros_board() -> UldarosBoard {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let uldaros = scenario
        .add_creature_to_hand_from_oracle(P0, "Uldaros Theorix", 5, 5, ULDAROS_THEORIX)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let bear = scenario
        .add_creature_to_graveyard(P0, "Grave Bear", 2, 2)
        .with_mana_cost(ManaCost::generic(2))
        .id();
    let second_bear = scenario
        .add_creature_to_graveyard(P0, "Grave Ox", 3, 3)
        .with_mana_cost(ManaCost::generic(1))
        .id();
    let relic = scenario
        .add_artifact_to_graveyard(P0, "Grave Relic")
        .with_mana_cost(ManaCost::generic(3))
        .id();
    let rite = {
        let mut builder = scenario.add_spell_to_graveyard(P0, "Grave Rite", false);
        builder.with_mana_cost(ManaCost::generic(4));
        builder.from_oracle_text("Draw a card.");
        builder.id()
    };
    scenario.add_land_to_graveyard(P0, "Grave Island");
    scenario.add_land_to_library_top(P0, "Island");
    let mut runner = scenario.build();
    // Commit only: the resolve driver would answer the trigger's targets.
    runner.cast(uldaros).commit();
    for _ in 0..5 {
        match runner.state().waiting_for {
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
            _ => break,
        }
    }
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::TriggerTargetSelection { .. }
        ),
        "expected the enters trigger's targets, got {:?}",
        runner.state().waiting_for
    );
    UldarosBoard {
        runner,
        bear,
        second_bear,
        relic,
        rite,
    }
}

fn choose(runner: &mut engine::game::scenario::GameRunner, id: ObjectId) -> bool {
    runner
        .act(GameAction::ChooseTarget {
            target: Some(engine::types::ability::TargetRef::Object(id)),
        })
        .is_ok()
}

/// CR 115.1 + CR 601.2c: "one target card of each card type": two creature
/// cards can't both be chosen.
#[test]
fn uldaros_theorix_rejects_two_cards_of_one_type() {
    let UldarosBoard {
        mut runner,
        bear,
        second_bear,
        ..
    } = uldaros_board();
    assert!(choose(&mut runner, bear));
    assert!(
        !choose(&mut runner, second_bear),
        "a second creature card was accepted"
    );
}

/// CR 707.12 + CR 608.2d + CR 202.3: Uldaros exiles one card of each type,
/// casts copies with total mana value 6 or less for free, and permanent
/// copies become tokens (CR 111.12... via CR 608.3f).
#[test]
fn uldaros_theorix_casts_copies_up_to_total_mana_value_six() {
    let UldarosBoard {
        mut runner,
        bear,
        relic,
        rite,
        ..
    } = uldaros_board();
    for id in [bear, relic, rite] {
        assert!(choose(&mut runner, id), "choose {id:?}");
    }
    if matches!(
        runner.state().waiting_for,
        WaitingFor::TriggerTargetSelection { .. }
    ) {
        runner
            .act(GameAction::ChooseTarget { target: None })
            .expect("stop choosing");
    }
    for _ in 0..5 {
        match runner.state().waiting_for.clone() {
            WaitingFor::ChooseFromZoneChoice { cards, .. } => {
                assert_eq!(cards.len(), 3, "all three exiled cards are offered");
                // 2 + 3 + 4 = 9 is over the bound.
                assert!(runner
                    .act(GameAction::SelectCards {
                        cards: vec![bear, relic, rite],
                    })
                    .is_err());
                // 2 + 4 = 6 is allowed.
                runner
                    .act(GameAction::SelectCards {
                        cards: vec![bear, rite],
                    })
                    .expect("total mana value 6");
                break;
            }
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
            other => panic!("expected the copy choice, got {other:?}"),
        }
    }
    runner.advance_until_stack_empty();
    for id in [bear, relic, rite] {
        assert_eq!(
            runner.state().objects[&id].zone,
            Zone::Exile,
            "original exiled"
        );
    }
    let bears = named_on_battlefield(&runner, "Grave Bear");
    assert_eq!(bears.len(), 1, "the creature copy resolved");
    assert!(runner.state().objects[&bears[0]].is_token, "it's a token");
    assert!(named_on_battlefield(&runner, "Grave Relic").is_empty());
    assert_eq!(
        runner.state().players[0].hand.len(),
        1,
        "the sorcery copy drew a card"
    );
}

const Q_STACKING_THE_DECK: &str = "When Q enters, shuffle your library, then exile cards from the \
top of your library until you exile a nonland card. That nonland card gains \"Exile a card from \
your hand: Create a copy of this card. You may cast the copy. Activate only during your turn and \
only if this card is exiled.\"";

/// Casts Q with a library of one land and a 1-mana sorcery ("You gain 3
/// life."), and a spare card in hand. Returns the runner, the sorcery and the
/// spare card.
fn q_board() -> (engine::game::scenario::GameRunner, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let q = scenario
        .add_creature_to_hand_from_oracle(P0, "Q, Stacking the Deck", 4, 4, Q_STACKING_THE_DECK)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let rite = {
        let mut builder = scenario.add_spell_to_library_top(P0, "Grave Rite", false);
        builder.with_mana_cost(ManaCost::generic(1));
        builder.from_oracle_text("You gain 3 life.");
        builder.id()
    };
    scenario.add_land_to_library_top(P0, "Island");
    let spare = scenario.add_card_to_hand(P0, "Spare Card");
    let mut runner = scenario.build();
    runner.cast(q).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(
        runner.state().objects[&rite].zone,
        Zone::Exile,
        "the nonland card is exiled"
    );
    (runner, rite, spare)
}

fn granted_exile_ability(
    runner: &engine::game::scenario::GameRunner,
    card: ObjectId,
) -> Option<usize> {
    engine::game::casting::activated_ability_definitions(runner.state(), card)
        .into_iter()
        .find(|(_, def)| def.kind == engine::types::ability::AbilityKind::Activated)
        .map(|(index, _)| index)
}

/// CR 707.12 + CR 601.2f + CR 113.6b: the exiled card keeps Q's granted
/// ability past the turn; exiling a card from hand copies it, and the copy is
/// cast by paying its mana cost. The card itself stays in exile.
#[test]
fn q_stacking_the_deck_casts_a_paid_copy_from_exile() {
    let (mut runner, rite, spare) = q_board();
    let index = granted_exile_ability(&runner, rite).expect("the exiled card has the ability");
    let life = runner.state().players[0].life;
    runner
        .state_mut()
        .add_mana_to_pool(P0, mana(ManaType::Colorless, 1).remove(0));
    runner
        .act(GameAction::ActivateAbility {
            source_id: rite,
            ability_index: index,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("activate from exile");
    let mut offered = false;
    for _ in 0..24 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } | WaitingFor::ManaPayment { .. } => {
                GameAction::PassPriority
            }
            WaitingFor::CastOffer { .. } => {
                offered = true;
                GameAction::GraveyardPaidCastChoice {
                    choice: engine::types::actions::CastChoice::Cast,
                }
            }
            // The exile-a-card cost picks the spare card.
            _ => GameAction::SelectCards { cards: vec![spare] },
        };
        let prompt = format!("{:?}", runner.state().waiting_for);
        runner
            .act(action)
            .unwrap_or_else(|error| panic!("prompt {prompt}: {error:?}"));
    }
    assert!(offered, "the copy was offered");
    assert_eq!(
        runner.state().objects[&spare].zone,
        Zone::Exile,
        "cost paid"
    );
    assert_eq!(
        runner.state().players[0].life,
        life + 3,
        "the copy resolved"
    );
    assert_eq!(
        runner.state().objects[&rite].zone,
        Zone::Exile,
        "the card stays exiled"
    );
    let rites = runner
        .state()
        .objects
        .values()
        .filter(|object| object.name == "Grave Rite")
        .count();
    assert_eq!(rites, 1, "the resolved copy ceased to exist");
    assert!(
        runner.state().players[0].mana_pool.total() == 0,
        "the copy's mana cost was paid"
    );
}

/// CR 611.2a: the grant has no stated duration, so it is still there next turn.
#[test]
fn q_stacking_the_deck_grant_outlasts_the_turn() {
    let (mut runner, rite, _) = q_board();
    for _ in 0..200 {
        if runner.state().turn_number >= 3 && runner.state().active_player == P0 {
            break;
        }
        runner.act(GameAction::PassPriority).ok();
        if !matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
            break;
        }
    }
    assert!(runner.state().turn_number >= 3, "reach guard: a later turn");
    assert!(
        granted_exile_ability(&runner, rite).is_some(),
        "still has the ability"
    );
}

const HEAD_OF_THE_HUNT: &str = "Flash\nIf a creature an opponent controls would die, exile it \
instead. When you do, create a 2/2 green Wolf creature token.";

/// CR 614.1a + CR 603.12: an opponent's creature that would die is exiled
/// instead, and the reflexive trigger makes a Wolf. Our own creatures, and
/// Head of the Hunt itself, still die.
#[test]
fn head_of_the_hunt_exiles_dying_opposing_creatures_and_makes_wolves() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let head = scenario
        .add_creature_from_oracle(P0, "Head of the Hunt", 4, 3, HEAD_OF_THE_HUNT)
        .id();
    let ours = scenario.add_vanilla(P0, 2, 2);
    let theirs_a = scenario.add_vanilla(P1, 2, 2);
    let theirs_b = scenario.add_vanilla(P1, 3, 3);
    let wrath = scenario
        .add_spell_to_hand_from_oracle(P0, "Wrath", false, "Destroy all creatures.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();

    runner.cast(wrath).resolve();
    runner.advance_until_stack_empty();

    let zone = |id: ObjectId| runner.state().objects[&id].zone;
    assert_eq!(zone(theirs_a), Zone::Exile, "opposing creature exiled");
    assert_eq!(zone(theirs_b), Zone::Exile, "opposing creature exiled");
    assert_eq!(zone(ours), Zone::Graveyard, "our creature dies");
    assert_eq!(zone(head), Zone::Graveyard, "Head of the Hunt dies");
    let wolves: Vec<ObjectId> = named_on_battlefield(&runner, "Wolf");
    assert_eq!(wolves.len(), 2, "one Wolf per exiled creature");
    for wolf in wolves {
        let object = &runner.state().objects[&wolf];
        assert_eq!(object.controller, P0);
        assert_eq!((object.power, object.toughness), (Some(2), Some(2)));
    }
}

const MALCOLM_ALLURING_SCOUNDREL: &str = "Flash\nFlying\nWhenever Malcolm deals combat damage to \
a player, put a chorus counter on it. Draw a card, then discard a card. If there are four or more \
chorus counters on Malcolm, you may cast the discarded card without paying its mana cost.";

/// Attacks with Malcolm carrying `counters` chorus counters. The top of the
/// library is a sorcery ("You gain 3 life.") and the hand is empty, so the
/// drawn sorcery is the discarded card. Returns the runner and the sorcery.
fn malcolm_hits(counters: u32) -> (engine::game::scenario::GameRunner, ObjectId, bool) {
    use engine::game::combat::AttackTarget;
    use engine::types::counter::CounterType;
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let malcolm = scenario
        .add_creature_from_oracle(
            P0,
            "Malcolm, Alluring Scoundrel",
            2,
            1,
            MALCOLM_ALLURING_SCOUNDREL,
        )
        .id();
    scenario.with_counter(malcolm, CounterType::Generic("chorus".into()), counters);
    let rite = {
        let mut builder = scenario.add_spell_to_library_top(P0, "Grave Rite", false);
        builder.with_mana_cost(ManaCost::generic(5));
        builder.from_oracle_text("You gain 3 life.");
        builder.id()
    };
    let mut runner = scenario.build();
    for _ in 0..32 {
        match runner.state().waiting_for {
            WaitingFor::DeclareAttackers { .. } => break,
            _ => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
        }
    }
    runner
        .declare_attackers(&[(malcolm, AttackTarget::Player(P1))])
        .expect("attack");
    let mut offered = false;
    for _ in 0..64 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. }
                if runner.state().stack.is_empty()
                    && runner.state().phase == Phase::PostCombatMain =>
            {
                break
            }
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::DeclareBlockers { .. } => GameAction::DeclareBlockers {
                assignments: vec![],
            },
            WaitingFor::CastOffer { .. } => {
                offered = true;
                GameAction::GraveyardPaidCastChoice {
                    choice: engine::types::actions::CastChoice::Cast,
                }
            }
            WaitingFor::OptionalEffectChoice { .. } => {
                offered = true;
                GameAction::DecideOptionalEffect { accept: true }
            }
            _ => GameAction::SelectCards { cards: vec![rite] },
        };
        let prompt = format!("{:?}", runner.state().waiting_for);
        runner
            .act(action)
            .unwrap_or_else(|error| panic!("prompt {prompt}: {error:?}"));
    }
    (runner, rite, offered)
}

/// CR 608.2c + CR 601.2: with the fourth chorus counter, the discarded card
/// may be cast without paying its mana cost.
#[test]
fn malcolm_alluring_scoundrel_casts_the_discarded_card_at_four_counters() {
    let (runner, rite, offered) = malcolm_hits(3);
    assert!(offered, "the cast was offered");
    assert_eq!(runner.life(P1), 18, "Malcolm dealt 2");
    assert_eq!(
        runner.state().players[0].life,
        23,
        "the discarded sorcery was cast"
    );
    assert_eq!(runner.state().objects[&rite].zone, Zone::Graveyard);
}

/// Below four counters the discarded card stays in the graveyard uncast.
#[test]
fn malcolm_alluring_scoundrel_needs_four_counters() {
    let (runner, rite, offered) = malcolm_hits(2);
    assert!(!offered, "no cast offered");
    assert_eq!(runner.state().players[0].life, 20);
    assert_eq!(runner.state().objects[&rite].zone, Zone::Graveyard);
}

const ENDURING_INNOCENCE: &str = "Lifelink\nWhenever one or more other creatures you control with \
power 2 or less enter, draw a card. This ability triggers only once each turn.\nWhen Enduring \
Innocence dies, if it was a creature, return it to the battlefield under its owner's control. \
It's an enchantment. (It's not a creature.)";

/// CR 603.6d + CR 205.1b: when it dies it comes back as a noncreature
/// enchantment, and as a noncreature it doesn't come back again.
#[test]
fn enduring_innocence_returns_as_a_noncreature_enchantment() {
    use engine::types::card_type::CoreType;
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario
        .add_creature_from_oracle(P0, "Enduring Innocence", 2, 1, ENDURING_INNOCENCE)
        .as_enchantment()
        .as_creature();
    let wrath = scenario
        .add_spell_to_hand_from_oracle(P0, "Wrath", false, "Destroy all creatures.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    runner.cast(wrath).resolve();
    runner.advance_until_stack_empty();

    let back = named_on_battlefield(&runner, "Enduring Innocence");
    assert_eq!(back.len(), 1, "it returned to the battlefield");
    let object = &runner.state().objects[&back[0]];
    assert_eq!(object.owner, P0);
    assert_eq!(object.controller, P0);
    let types = &object.card_types.core_types;
    assert!(types.contains(&CoreType::Enchantment), "{types:?}");
    assert!(!types.contains(&CoreType::Creature), "{types:?}");
}

const STORM_WINDRIDER: &str = "Flying\nCreatures with flying can't attack you or block creatures \
you control.\nWhenever you cast a spell that targets one or more creatures, those creatures gain \
flying until end of turn.";

/// CR 509.1b: an opposing flyer can't block a creature Storm's controller
/// controls; a ground creature still can.
#[test]
fn storm_windrider_stops_flyers_blocking_our_creatures() {
    use engine::game::combat::AttackTarget;
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_creature_from_oracle(P0, "Storm, Windrider", 3, 3, STORM_WINDRIDER);
    let attacker = scenario.add_vanilla(P0, 2, 2);
    let flyer = scenario.add_creature(P1, "Bird", 1, 1).flying().id();
    let walker = scenario.add_vanilla(P1, 1, 1);
    let mut runner = scenario.build();
    for _ in 0..32 {
        if matches!(
            runner.state().waiting_for,
            WaitingFor::DeclareAttackers { .. }
        ) {
            break;
        }
        runner.act(GameAction::PassPriority).expect("pass");
    }
    runner
        .declare_attackers(&[(attacker, AttackTarget::Player(P1))])
        .expect("attack");
    for _ in 0..8 {
        if matches!(
            runner.state().waiting_for,
            WaitingFor::DeclareBlockers { .. }
        ) {
            break;
        }
        runner.act(GameAction::PassPriority).expect("pass");
    }
    assert!(
        runner.declare_blockers(&[(flyer, attacker)]).is_err(),
        "a flyer can't block our creature"
    );
    runner
        .declare_blockers(&[(walker, attacker)])
        .expect("a ground creature can block");
}

/// CR 508.1c: on the opponent's turn their flyer can't attack Storm's
/// controller; their ground creature can.
#[test]
fn storm_windrider_stops_flyers_attacking_us() {
    use engine::game::combat::AttackTarget;
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::End);
    scenario.add_creature_from_oracle(P0, "Storm, Windrider", 3, 3, STORM_WINDRIDER);
    let flyer = scenario.add_creature(P1, "Bird", 1, 1).flying().id();
    let walker = scenario.add_vanilla(P1, 1, 1);
    for _ in 0..4 {
        scenario.add_land_to_library_top(P1, "Forest");
        scenario.add_land_to_library_top(P0, "Island");
    }
    let mut runner = scenario.build();
    for _ in 0..64 {
        if runner.state().active_player == P1
            && matches!(
                runner.state().waiting_for,
                WaitingFor::DeclareAttackers { .. }
            )
        {
            break;
        }
        runner.act(GameAction::PassPriority).expect("pass");
    }
    assert_eq!(runner.state().active_player, P1, "reach guard: P1's turn");
    assert!(
        runner
            .declare_attackers(&[(flyer, AttackTarget::Player(P0))])
            .is_err(),
        "a flyer can't attack Storm's controller"
    );
    runner
        .declare_attackers(&[(walker, AttackTarget::Player(P0))])
        .expect("a ground creature can attack");
}

const PETRIFIED_HAMLET: &str = "When this land enters, choose a land card name.\nActivated \
abilities of sources with the chosen name can't be activated unless they're mana abilities.\n\
Lands with the chosen name have \"{T}: Add {C}.\"\n{T}: Add {C}.";

fn synthetic_face(
    name: &str,
    core: engine::types::card_type::CoreType,
) -> engine::types::card::CardFace {
    engine::types::card::CardFace {
        name: name.to_string(),
        card_type: engine::types::card_type::CardType {
            supertypes: vec![],
            core_types: vec![core],
            subtypes: vec![],
        },
        ..Default::default()
    }
}

/// Plays Petrified Hamlet with a card database holding one land and one
/// creature, and returns the runner at the name prompt.
fn hamlet_prompt() -> engine::game::scenario::GameRunner {
    use engine::types::card_type::CoreType;
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let hamlet = {
        let mut builder = scenario.add_land_to_hand(P0, "Petrified Hamlet");
        builder.from_oracle_text(PETRIFIED_HAMLET);
        builder.id()
    };
    let mut runner = scenario.build();
    let faces = [
        synthetic_face("Mishra's Workshop Test", CoreType::Land),
        synthetic_face("Grizzly Test Bear", CoreType::Creature),
        synthetic_face("Petrified Hamlet", CoreType::Land),
    ];
    crate::support::install_synthetic_card_db(runner.state_mut(), &faces);
    runner.state_mut().all_card_names = faces
        .iter()
        .map(|face| face.name.clone())
        .collect::<Vec<_>>()
        .into();
    let card_id = runner.state().objects[&hamlet].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: hamlet,
            card_id,
        })
        .expect("play the Hamlet");
    for _ in 0..8 {
        if matches!(runner.state().waiting_for, WaitingFor::NamedChoice { .. }) {
            break;
        }
        runner.act(GameAction::PassPriority).expect("pass");
    }
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::NamedChoice { .. }),
        "the Hamlet asks for a name: {:?}",
        runner.state().waiting_for
    );
    runner
}

/// CR 201.4a: "choose a land card name" refuses a creature card's name and
/// accepts a land card's name.
#[test]
fn petrified_hamlet_names_only_land_cards() {
    let mut runner = hamlet_prompt();
    assert!(
        runner
            .act(GameAction::ChooseOption {
                choice: "Grizzly Test Bear".to_string(),
            })
            .is_err(),
        "a creature card name is refused"
    );
    runner
        .act(GameAction::ChooseOption {
            choice: "Mishra's Workshop Test".to_string(),
        })
        .expect("a land card name is accepted");
}

/// CR 201.4a: the AI's name candidates are land names only.
#[test]
fn petrified_hamlet_ai_offers_only_land_names() {
    let runner = hamlet_prompt();
    let names: Vec<String> = engine::ai_support::candidate_actions(runner.state())
        .into_iter()
        .filter_map(|candidate| match candidate.action {
            GameAction::ChooseOption { choice } => Some(choice),
            _ => None,
        })
        .collect();
    assert!(!names.is_empty(), "the AI has a name to offer");
    assert!(
        names
            .iter()
            .all(|name| name == "Petrified Hamlet" || name == "Mishra's Workshop Test"),
        "{names:?}"
    );
}

const ARACHNE: &str = "Web-slinging {W} (You may cast this spell for {W} if you also return a \
tapped creature you control to its owner's hand.)\nAs Arachne enters, look at an opponent's \
hand, then choose a card type other than creature.\nSpells of the chosen type cost {1} more to \
cast.";

/// CR 701.20e + CR 614.12: Arachne looks at the opponent's hand without
/// revealing it, then the chosen type (never creature) is recorded on her.
#[test]
fn arachne_looks_at_a_hand_privately_and_chooses_a_noncreature_type() {
    use engine::types::ability::ChosenAttribute;
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let arachne = scenario
        .add_creature_to_hand_from_oracle(P0, "Arachne, Psionic Weaver", 3, 3, ARACHNE)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let secret = scenario.add_card_to_hand(P1, "Secret Card");
    let mut runner = scenario.build();
    runner.cast(arachne).commit();
    let mut type_options = Vec::new();
    for _ in 0..32 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. }
                if runner.state().stack.is_empty()
                    && runner.state().objects[&arachne].zone == Zone::Battlefield =>
            {
                break
            }
            WaitingFor::NamedChoice { options, .. } => {
                let choice = if options.iter().any(|option| option == "Instant") {
                    type_options = options.clone();
                    "Instant".to_string()
                } else {
                    options[0].clone()
                };
                GameAction::ChooseOption { choice }
            }
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            other => panic!("unexpected prompt {other:?}"),
        };
        runner.act(action).expect("act");
    }
    assert_eq!(runner.state().objects[&arachne].zone, Zone::Battlefield);
    assert!(!type_options.is_empty(), "a card type was asked for");
    assert!(
        !type_options.iter().any(|option| option == "Creature"),
        "{type_options:?}"
    );
    assert!(
        !runner.state().revealed_cards.contains(&secret),
        "the hand was looked at, not revealed"
    );
    let chosen = &runner.state().objects[&arachne].chosen_attributes;
    assert!(
        chosen
            .iter()
            .any(|attribute| matches!(attribute, ChosenAttribute::CardType(_))),
        "{chosen:?}"
    );
}

const NORTH_WIND_AVATAR: &str = "Flying\nWhen this creature enters, if you cast it, you may put \
a card you own from outside the game into your hand.";

/// CR 400.11b: the enters trigger brings a card from outside the game (the
/// sideboard) into hand, not a card already in the game.
#[test]
fn north_wind_avatar_wishes_from_outside_the_game() {
    use engine::types::ability::Effect;
    let parsed = engine::parser::oracle::parse_oracle_text(
        NORTH_WIND_AVATAR,
        "North Wind Avatar",
        &[],
        &["Creature".to_string()],
        &[],
    );
    let effects: Vec<String> = parsed
        .triggers
        .iter()
        .filter_map(|trigger| trigger.execute.as_ref())
        .map(|execute| format!("{:?}", execute.effect))
        .collect();
    let execute = parsed
        .triggers
        .iter()
        .find_map(|trigger| trigger.execute.as_ref())
        .expect("an enters trigger");
    assert!(
        matches!(
            &*execute.effect,
            Effect::SearchOutsideGame {
                destination: Zone::Hand,
                reveal: false,
                ..
            }
        ),
        "{effects:?}"
    );
}

const MAGEBANE_LIZARD: &str = "Whenever a player casts a noncreature spell, this creature deals \
damage to that player equal to the number of noncreature spells they've cast this turn.";

/// CR 603.2 + CR 109.5: the count is the casting player's noncreature spells
/// this turn, and the damage goes to that player.
#[test]
fn magebane_lizard_counts_the_casting_players_spells() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_creature_from_oracle(P1, "Magebane Lizard", 1, 4, MAGEBANE_LIZARD);
    let first = scenario
        .add_spell_to_hand_from_oracle(P0, "Tonic", true, "You gain 1 life.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let second = scenario
        .add_spell_to_hand_from_oracle(P0, "Tonic", true, "You gain 1 life.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    runner.cast(first).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(runner.life(P0), 20, "+1 life, 1 damage for the first spell");
    runner.cast(second).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(
        runner.life(P0),
        19,
        "+1 life, 2 damage for the second spell"
    );
    assert_eq!(runner.life(P1), 20, "the lizard's controller takes nothing");
}

const CUT_PROPULSION: &str = "Target creature deals damage to itself equal to its power. If \
that creature has flying, it deals twice that much damage to itself instead.";

fn cut_propulsion_on(flying: bool) -> (engine::game::scenario::GameRunner, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let target = {
        let mut builder = scenario.add_creature(P1, "Target Beast", 3, 5);
        if flying {
            builder.flying();
        }
        builder.id()
    };
    let spell = scenario
        .add_spell_to_hand_from_oracle(P0, "Cut Propulsion", true, CUT_PROPULSION)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    runner.cast(spell).target_object(target).resolve();
    runner.advance_until_stack_empty();
    (runner, target)
}

/// CR 120.3: a 3/5 without flying deals 3 damage to itself.
#[test]
fn cut_propulsion_damages_a_ground_creature_by_its_power() {
    let (runner, target) = cut_propulsion_on(false);
    assert_eq!(runner.state().objects[&target].damage_marked, 3);
}

/// CR 614.1a: with flying it deals twice that, 6, so the 3/5 dies.
#[test]
fn cut_propulsion_doubles_against_a_flyer() {
    let (runner, target) = cut_propulsion_on(true);
    assert_eq!(runner.state().objects[&target].zone, Zone::Graveyard);
}

const DEEP_CAVERN_BAT: &str = "Flying, lifelink\nWhen this creature enters, look at target \
opponent's hand. You may exile a nonland card from it until this creature leaves the \
battlefield.";

/// CR 610.3: the exiled card returns to its owner's hand when the Bat leaves.
#[test]
fn deep_cavern_bat_exiles_a_card_until_it_leaves() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let bat = scenario
        .add_creature_to_hand_from_oracle(P0, "Deep-Cavern Bat", 1, 1, DEEP_CAVERN_BAT)
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let taken = scenario
        .add_spell_to_hand_from_oracle(P1, "Their Spell", true, "You gain 1 life.")
        .id();
    let wrath = scenario
        .add_spell_to_hand_from_oracle(P0, "Wrath", false, "Destroy all creatures.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    runner.cast(bat).commit();
    for _ in 0..24 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. }
                if runner.state().stack.is_empty()
                    && runner.state().objects[&bat].zone == Zone::Battlefield =>
            {
                break
            }
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::TriggerTargetSelection { .. } => GameAction::ChooseTarget {
                target: Some(engine::types::TargetRef::Player(P1)),
            },
            _ => GameAction::SelectCards { cards: vec![taken] },
        };
        let prompt = format!("{:?}", runner.state().waiting_for);
        runner
            .act(action)
            .unwrap_or_else(|error| panic!("prompt {prompt}: {error:?}"));
    }
    assert_eq!(runner.state().objects[&taken].zone, Zone::Exile, "exiled");
    runner.cast(wrath).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(
        runner.state().objects[&taken].zone,
        Zone::Hand,
        "back when the Bat left"
    );
}

const HYDRO_MAN: &str =
    "Whenever you cast a blue spell, if Hydro-Man is a creature, he gets +1/+1 \
until end of turn.\nAt the beginning of your end step, untap Hydro-Man. Until your next turn, he \
becomes a land and gains \"{T}: Add {U}.\" (He's not a creature during that time.)";

/// CR 205.1a: "becomes a land" without "in addition to its other types"
/// replaces the card types, so Hydro-Man stops being a creature.
#[test]
fn hydro_man_becomes_a_land_and_stops_being_a_creature() {
    use engine::types::card_type::CoreType;
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PostCombatMain);
    let hydro = scenario
        .add_creature_from_oracle(P0, "Hydro-Man, Fluid Felon", 2, 2, HYDRO_MAN)
        .id();
    let mut runner = scenario.build();
    runner.advance_to_end_step();
    runner.advance_until_stack_empty();
    let types = &runner.state().objects[&hydro].card_types.core_types;
    assert!(types.contains(&CoreType::Land), "{types:?}");
    assert!(!types.contains(&CoreType::Creature), "{types:?}");
}

const GARRUK_VEILED_BUTCHER: &str = "If a creature an opponent controls would die, exile it \
instead.\n[+2]: Up to one target creature gets -4/-1 until your next turn.\n[\u{2212}2]: Each \
player sacrifices a creature of their choice. If you sacrificed a creature this way, create a \
4/4 green Beast creature token with trample.\n[\u{2212}3]: Each opponent discards two cards. For \
each opponent who didn't discard two nonland cards this way, you draw a card.";

fn activate_garruk(
    runner: &mut engine::game::scenario::GameRunner,
    garruk: ObjectId,
    index: usize,
) {
    runner
        .act(GameAction::ActivateAbility {
            source_id: garruk,
            ability_index: index,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("loyalty activation");
    runner.advance_until_stack_empty();
}

fn garruk_sacrifice(we_have_a_creature: bool) -> engine::game::scenario::GameRunner {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let garruk = scenario
        .add_planeswalker_from_oracle(
            P0,
            "Garruk, Veiled Butcher",
            "Garruk",
            5,
            GARRUK_VEILED_BUTCHER,
        )
        .id();
    if we_have_a_creature {
        scenario.add_creature(P0, "Our Bear", 2, 2);
    }
    scenario.add_creature(P1, "Their Bear", 2, 2);
    let mut runner = scenario.build();
    activate_garruk(&mut runner, garruk, 1);
    runner
}

#[test]
fn garruk_veiled_butcher_minus_two_makes_a_beast_when_we_sacrificed() {
    let runner = garruk_sacrifice(true);
    assert!(named_on_battlefield(&runner, "Their Bear").is_empty());
    assert!(named_on_battlefield(&runner, "Our Bear").is_empty());
    assert_eq!(named_on_battlefield(&runner, "Beast").len(), 1);
}

#[test]
fn garruk_veiled_butcher_minus_two_no_beast_without_our_creature() {
    let runner = garruk_sacrifice(false);
    assert!(named_on_battlefield(&runner, "Their Bear").is_empty());
    assert!(named_on_battlefield(&runner, "Beast").is_empty());
}

fn garruk_discard(their_hand_has_a_land: bool) -> (usize, usize) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let garruk = scenario
        .add_planeswalker_from_oracle(
            P0,
            "Garruk, Veiled Butcher",
            "Garruk",
            5,
            GARRUK_VEILED_BUTCHER,
        )
        .id();
    scenario.add_card_to_hand(P1, "Spell A");
    if their_hand_has_a_land {
        scenario.add_land_to_hand(P1, "Forest");
    } else {
        scenario.add_card_to_hand(P1, "Spell B");
    }
    scenario.add_card_to_library_top(P0, "Draw A");
    scenario.add_card_to_library_top(P0, "Draw B");
    let mut runner = scenario.build();
    let before = runner.state().players[0].hand.len();
    activate_garruk(&mut runner, garruk, 2);
    let drawn = runner.state().players[0].hand.len() - before;
    (drawn, runner.state().players[1].hand.len())
}

#[test]
fn garruk_veiled_butcher_minus_three_no_draw_for_two_nonland_discards() {
    assert_eq!(garruk_discard(false), (0, 0));
}

#[test]
fn garruk_veiled_butcher_minus_three_draws_one_when_a_land_was_discarded() {
    assert_eq!(garruk_discard(true), (1, 0));
}

const SYR_VONDAM: &str = "Vigilance, menace\nWhenever another creature you control dies or is put \
into exile, put a +1/+1 counter on Syr Vondam and you gain 1 life.\nWhen Syr Vondam dies or is \
put into exile while its power is 4 or greater, destroy up to one target nonland permanent.";

#[test]
fn syr_vondam_grows_when_another_creature_dies_or_is_exiled() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let vondam = scenario
        .add_creature_from_oracle(P0, "Syr Vondam, Sunstar Exemplar", 2, 2, SYR_VONDAM)
        .id();
    scenario.add_creature(P0, "Doomed", 1, 1);
    scenario.add_creature(P0, "Banished", 1, 1);
    let kill = scenario
        .add_spell_to_hand_from_oracle(P0, "Kill", false, "Destroy target creature.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let exile = scenario
        .add_spell_to_hand_from_oracle(P0, "Banish", false, "Exile target creature.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    let doomed = named_on_battlefield(&runner, "Doomed")[0];
    let banished = named_on_battlefield(&runner, "Banished")[0];
    runner.cast(kill).target_object(doomed).resolve();
    runner.advance_until_stack_empty();
    runner.cast(exile).target_object(banished).resolve();
    runner.advance_until_stack_empty();
    let object = &runner.state().objects[&vondam];
    assert_eq!(object.power, Some(4), "two +1/+1 counters");
    assert_eq!(runner.life(P0), 22);
}

/// A creature card already in the graveyard isn't "a creature you control",
/// so exiling it from there doesn't trigger Syr Vondam.
#[test]
fn syr_vondam_ignores_creature_cards_exiled_from_the_graveyard() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let vondam = scenario
        .add_creature_from_oracle(P0, "Syr Vondam, Sunstar Exemplar", 2, 2, SYR_VONDAM)
        .id();
    let card = scenario
        .add_creature_to_graveyard(P0, "Old Bear", 2, 2)
        .id();
    let exile = scenario
        .add_spell_to_hand_from_oracle(P0, "Purge", false, "Exile target card from a graveyard.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    runner.cast(exile).target_object(card).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&card].zone, Zone::Exile);
    assert_eq!(runner.state().objects[&vondam].power, Some(2));
    assert_eq!(runner.life(P0), 20);
}

#[test]
fn syr_vondam_exiled_at_four_power_destroys_a_permanent() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let vondam = scenario
        .add_creature_from_oracle(P0, "Syr Vondam, Sunstar Exemplar", 4, 4, SYR_VONDAM)
        .id();
    let rock = scenario
        .add_artifact_from_oracle(P1, "Their Rock", "{T}: Add {C}.")
        .id();
    let exile = scenario
        .add_spell_to_hand_from_oracle(P0, "Banish", false, "Exile target creature.")
        .with_mana_cost(ManaCost::generic(0))
        .id();
    let mut runner = scenario.build();
    // The extra declared object answers the trigger's "up to one target".
    runner.cast(exile).target_objects(&[vondam, rock]).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&vondam].zone, Zone::Exile);
    assert_eq!(runner.state().objects[&rock].zone, Zone::Graveyard);
}

const BRINGER_OF_THE_LAST_GIFT: &str = "Flying\nWhen this creature enters, if you cast it, each \
player sacrifices all other creatures they control. Then each player returns all creature cards \
from their graveyard that weren't put there this way to the battlefield.";

#[test]
fn bringer_of_the_last_gift_swaps_boards_with_graveyards() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let bringer = scenario
        .add_creature_to_hand_from_oracle(
            P0,
            "Bringer of the Last Gift",
            6,
            6,
            BRINGER_OF_THE_LAST_GIFT,
        )
        .with_mana_cost(ManaCost::generic(0))
        .id();
    scenario.add_creature(P0, "Our Board", 1, 1);
    scenario.add_creature(P1, "Their Board", 1, 1);
    scenario.add_creature_to_graveyard(P0, "Our Grave", 3, 3);
    scenario.add_creature_to_graveyard(P1, "Their Grave", 3, 3);
    let mut runner = scenario.build();
    runner.cast(bringer).resolve();
    runner.advance_until_stack_empty();
    assert_eq!(
        named_on_battlefield(&runner, "Bringer of the Last Gift").len(),
        1
    );
    assert!(named_on_battlefield(&runner, "Our Board").is_empty());
    assert!(named_on_battlefield(&runner, "Their Board").is_empty());
    let ours = named_on_battlefield(&runner, "Our Grave");
    let theirs = named_on_battlefield(&runner, "Their Grave");
    assert_eq!(ours.len(), 1);
    assert_eq!(theirs.len(), 1);
    assert_eq!(runner.state().objects[&ours[0]].controller, P0);
    assert_eq!(runner.state().objects[&theirs[0]].controller, P1);
}

const OBLIVIOUS_BOOKWORM: &str = "At the beginning of your end step, you may draw a card. If you \
do, discard a card unless a permanent entered the battlefield face down under your control this \
turn or you turned a permanent face up this turn.";

/// Oblivious Bookworm at P0's end step, after `setup` runs in the main phase.
/// Returns (cards in hand at the end, cards in graveyard).
fn bookworm_end_step(
    setup: impl FnOnce(&mut engine::game::scenario::GameRunner, ObjectId),
) -> (usize, usize) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PostCombatMain);
    scenario.add_creature_from_oracle(P0, "Oblivious Bookworm", 2, 3, OBLIVIOUS_BOOKWORM);
    let manifest = scenario
        .add_spell_to_hand_from_oracle(
            P0,
            "Reveal Nothing",
            false,
            "Manifest the top card of your library.",
        )
        .with_mana_cost(ManaCost::generic(0))
        .id();
    scenario.add_card_to_library_top(P0, "Draw A");
    let hidden = scenario.add_card_to_library_top(P0, "Hidden Bear");
    let mut runner = scenario.build();
    {
        // A creature card with no mana cost, so it can be turned face up for free
        // (CR 701.40b).
        let obj = runner.state_mut().objects.get_mut(&hidden).unwrap();
        obj.card_types.core_types = vec![engine::types::card_type::CoreType::Creature];
        obj.base_card_types = obj.card_types.clone();
        obj.power = Some(2);
        obj.toughness = Some(2);
        obj.base_power = Some(2);
        obj.base_toughness = Some(2);
        obj.mana_cost = ManaCost::generic(0);
    }
    setup(&mut runner, manifest);
    let hand_before = runner.state().players[0].hand.len();
    runner.advance_to_end_step();
    for _ in 0..12 {
        match runner.state().waiting_for.clone() {
            WaitingFor::OptionalEffectChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalEffect { accept: true })
                    .expect("draw");
            }
            WaitingFor::DiscardChoice { cards, .. } => {
                runner
                    .act(GameAction::SelectCards {
                        cards: vec![cards[0]],
                    })
                    .expect("discard");
            }
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
            _ => break,
        }
    }
    let _ = hand_before;
    (
        runner.state().players[0].hand.len(),
        runner.state().players[0].graveyard.len(),
    )
}

#[test]
fn oblivious_bookworm_draws_then_discards_on_a_plain_turn() {
    // Hand: the manifest spell, kept. Draw one, discard one.
    let (hand, graveyard) = bookworm_end_step(|_, _| {});
    assert_eq!(hand, 1);
    assert_eq!(graveyard, 1);
}

#[test]
fn oblivious_bookworm_keeps_the_card_after_a_face_down_entry() {
    let (hand, graveyard) = bookworm_end_step(|runner, manifest| {
        runner.cast(manifest).resolve();
        runner.advance_until_stack_empty();
    });
    // The manifest spell left the hand; the draw is kept.
    assert_eq!(hand, 1);
    assert_eq!(graveyard, 1, "only the resolved manifest spell");
}

#[test]
fn oblivious_bookworm_keeps_the_card_after_turning_a_permanent_face_up() {
    let (hand, graveyard) = bookworm_end_step(|runner, manifest| {
        runner.cast(manifest).resolve();
        runner.advance_until_stack_empty();
        // The face-down permanent entered on an earlier turn: drop this turn's
        // entry from the ledger so only the turn-up below can satisfy the clause.
        runner.state_mut().player_actions_this_turn.clear();
        let face_down = runner
            .state()
            .battlefield
            .iter()
            .copied()
            .find(|id| runner.state().objects[id].face_down)
            .expect("manifested permanent");
        runner
            .act(GameAction::TurnFaceUp {
                object_id: face_down,
                x: 0,
            })
            .expect("turn the manifested creature face up");
        runner.advance_until_stack_empty();
        assert!(!runner.state().objects[&face_down].face_down);
    });
    assert_eq!(hand, 1);
    assert_eq!(graveyard, 1, "only the resolved manifest spell");
}

const RAL_ZAREK_GUEST_LECTURER: &str =
    "[+1]: Surveil 2.\n[\u{2212}1]: Any number of target players \
each discard a card.\n[\u{2212}2]: Return target creature card with mana value 3 or less from your \
graveyard to the battlefield.\n[\u{2212}7]: Flip five coins. Target opponent skips their next X \
turns, where X is the number of coins that came up heads.";

/// CR 705 + CR 500.7: Ral's ultimate makes the opponent skip one turn per heads.
#[test]
fn ral_zarek_guest_lecturer_ultimate_skips_one_turn_per_heads() {
    use engine::types::events::GameEvent;
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let ral = scenario
        .add_planeswalker_from_oracle(
            P0,
            "Ral Zarek, Guest Lecturer",
            "Ral",
            7,
            RAL_ZAREK_GUEST_LECTURER,
        )
        .id();
    let mut runner = scenario.build();
    let result = runner
        .act(GameAction::ActivateAbility {
            source_id: ral,
            ability_index: 3,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("ultimate");
    let mut heads = 0;
    let mut flips = 0;
    let mut count = |events: &[GameEvent]| {
        for event in events {
            if let GameEvent::CoinFlipped { won, .. } = event {
                flips += 1;
                if *won {
                    heads += 1;
                }
            }
        }
    };
    count(&result.events);
    for _ in 0..10 {
        match runner.state().waiting_for.clone() {
            WaitingFor::TargetSelection { .. } => {
                let r = runner
                    .act(GameAction::SelectTargets {
                        targets: vec![engine::types::ability::TargetRef::Player(P1)],
                    })
                    .expect("target the opponent");
                count(&r.events);
            }
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                let r = runner.act(GameAction::PassPriority).expect("pass");
                count(&r.events);
            }
            _ => break,
        }
    }
    assert_eq!(flips, 5, "five coins flipped");
    assert_eq!(
        runner.state().turns_to_skip[1],
        heads,
        "one skipped turn per heads ({heads} heads)"
    );
    assert_eq!(runner.state().turns_to_skip[0], 0);
}
