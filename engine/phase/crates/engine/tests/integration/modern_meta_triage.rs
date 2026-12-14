//! Runtime checks for Modern cards in the team's gauntlet
//! (workspace/seed/modern-meta.json) whose coverage row was a gap: flagged by
//! the census, or reported unsupported by the coverage generator. Each test
//! plays the card's printed Oracle text through the production parser and
//! pipeline and asserts what the Oracle text and rulings say.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, CastingVariant, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::mana::{ManaColor, ManaCost, ManaCostShard, ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

fn mana(kinds: &[(ManaType, usize)]) -> Vec<ManaUnit> {
    kinds
        .iter()
        .flat_map(|(kind, n)| vec![ManaUnit::new(*kind, ObjectId(9_999), false, vec![]); *n])
        .collect()
}

fn cost(generic: u32, shards: &[ManaCostShard]) -> ManaCost {
    ManaCost::Cost {
        shards: shards.to_vec(),
        generic,
    }
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    runner.state().objects[&id].zone
}

fn energy(runner: &GameRunner, player: usize) -> u32 {
    runner.state().players[player].energy
}

/// Scripted answers for `drive`.
#[derive(Default)]
struct Answers {
    targets: Vec<ObjectId>,
    pay_amount: Option<u32>,
    optional_cost: bool,
    escape: bool,
    x: u32,
    /// Objects preferred when a cost or choice asks for a selection.
    picks: Vec<ObjectId>,
    accept_optional: bool,
    /// A player to choose for a player target.
    player_target: Option<engine::types::player::PlayerId>,
}

/// Cast `spell` and answer prompts from `answers` until the engine stops
/// asking (or refuses). Returns the prompts seen, and whether a step was refused.
fn cast(runner: &mut GameRunner, spell: ObjectId, answers: &Answers) -> (Vec<&'static str>, bool) {
    let first = GameAction::CastSpell {
        object_id: spell,
        card_id: runner.state().objects[&spell].card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    };
    if runner.act(first).is_err() {
        return (vec![], true);
    }
    drive(runner, answers)
}

fn drive(runner: &mut GameRunner, answers: &Answers) -> (Vec<&'static str>, bool) {
    let mut prompts = Vec::new();
    let mut targets = answers.targets.iter().copied();
    for _ in 0..60 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::CastingVariantChoice { options, .. } => {
                let index = options
                    .iter()
                    .position(|o| (o.variant == CastingVariant::Escape) == answers.escape)
                    .expect("the requested casting variant is offered");
                GameAction::ChooseCastingVariant { index }
            }
            WaitingFor::OptionalCostChoice { .. } => GameAction::DecideOptionalCost {
                index: if answers.optional_cost { 0 } else { 1 },
            },
            WaitingFor::ChooseXValue { .. } => GameAction::ChooseX { value: answers.x },
            WaitingFor::TargetSelection { selection, .. }
            | WaitingFor::TriggerTargetSelection { selection, .. } => GameAction::ChooseTarget {
                target: targets
                    .next()
                    .map(engine::types::ability::TargetRef::Object)
                    .or(answers
                        .player_target
                        .map(engine::types::ability::TargetRef::Player))
                    .or_else(|| selection.current_legal_targets.first().cloned()),
            },
            WaitingFor::PayCost { choices, count, .. } => {
                let mut cards: Vec<ObjectId> = answers
                    .picks
                    .iter()
                    .copied()
                    .filter(|pick| choices.contains(pick))
                    .take(count)
                    .collect();
                for choice in &choices {
                    if cards.len() >= count {
                        break;
                    }
                    if !cards.contains(choice) {
                        cards.push(*choice);
                    }
                }
                GameAction::SelectCards { cards }
            }
            WaitingFor::PayAmountChoice { .. } => GameAction::SubmitPayAmount {
                amount: answers.pay_amount.expect("a pay-amount answer"),
            },
            WaitingFor::OptionalEffectChoice { .. } => GameAction::DecideOptionalEffect {
                accept: answers.accept_optional,
            },
            WaitingFor::Priority { .. } => {
                if runner.state().stack.is_empty() {
                    break;
                }
                GameAction::PassPriority
            }
            _ => break,
        };
        prompts.push(runner.waiting_for_kind());
        if runner.act(action).is_err() {
            return (prompts, true);
        }
    }
    (prompts, false)
}

// ---------------------------------------------------------------------------
// Galvanic Discharge (Boros Energy, Jeskai Energy)
// ---------------------------------------------------------------------------

const GALVANIC_DISCHARGE: &str = "Choose target creature or planeswalker. You get {E}{E}{E} \
(three energy counters), then you may pay any amount of {E}. Galvanic Discharge deals that \
much damage to that permanent.";

fn discharge_board(banked: u32) -> (GameRunner, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let discharge = scenario
        .add_spell_to_hand_from_oracle(P0, "Galvanic Discharge", true, GALVANIC_DISCHARGE)
        .with_mana_cost(cost(0, &[ManaCostShard::Red]))
        .id();
    let ogre = scenario.add_creature(P1, "Big Ogre", 6, 6).id();
    scenario.with_mana_pool(P0, mana(&[(ManaType::Red, 1)]));
    let mut runner = scenario.build();
    runner.state_mut().players[0].energy = banked;
    (runner, discharge, ogre)
}

/// CR 107.14 + CR 608.2c: with no banked energy, Discharge gets three and
/// deals damage equal to the amount paid, to the chosen permanent.
#[test]
fn galvanic_discharge_deals_the_paid_energy_to_its_target() {
    let (mut runner, discharge, ogre) = discharge_board(0);
    let (_, refused) = cast(
        &mut runner,
        discharge,
        &Answers {
            targets: vec![ogre],
            pay_amount: Some(3),
            accept_optional: true,
            ..Answers::default()
        },
    );
    assert!(!refused);
    assert_eq!(runner.state().objects[&ogre].damage_marked, 3);
    assert_eq!(energy(&runner, 0), 0);
}

/// Banked energy can be spent beyond the three it gives (CR 107.14), and the
/// rest stays.
#[test]
fn galvanic_discharge_spends_banked_energy_beyond_three() {
    let (mut runner, discharge, ogre) = discharge_board(4);
    let (_, refused) = cast(
        &mut runner,
        discharge,
        &Answers {
            targets: vec![ogre],
            pay_amount: Some(5),
            accept_optional: true,
            ..Answers::default()
        },
    );
    assert!(!refused);
    assert_eq!(runner.state().objects[&ogre].damage_marked, 5);
    assert_eq!(energy(&runner, 0), 2, "7 energy minus the 5 paid");
}

/// Ruling: "You may pay zero {E}. You will get {E}{E}{E}, but Galvanic
/// Discharge won't deal any damage."
#[test]
fn galvanic_discharge_paying_zero_keeps_the_energy() {
    let (mut runner, discharge, ogre) = discharge_board(0);
    let (_, refused) = cast(
        &mut runner,
        discharge,
        &Answers {
            targets: vec![ogre],
            pay_amount: Some(0),
            ..Answers::default()
        },
    );
    assert!(!refused);
    assert_eq!(runner.state().objects[&ogre].damage_marked, 0);
    assert_eq!(energy(&runner, 0), 3);
}

/// CR 608.2b: if the target is gone when Discharge resolves, it doesn't
/// resolve, so no energy is gained.
#[test]
fn galvanic_discharge_with_its_target_gone_gives_no_energy() {
    let (mut runner, discharge, ogre) = discharge_board(0);
    let first = GameAction::CastSpell {
        object_id: discharge,
        card_id: runner.state().objects[&discharge].card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    };
    runner.act(first).unwrap();
    let mut prompts = 0;
    while let WaitingFor::TargetSelection { .. } = runner.state().waiting_for {
        runner
            .act(GameAction::ChooseTarget {
                target: Some(engine::types::ability::TargetRef::Object(ogre)),
            })
            .unwrap();
        prompts += 1;
        assert!(prompts < 4);
    }
    assert_eq!(runner.state().stack.len(), 1, "Discharge is on the stack");
    // The Ogre leaves before Discharge resolves.
    let mut events = Vec::new();
    engine::game::zones::move_to_zone(runner.state_mut(), ogre, Zone::Graveyard, &mut events);
    let (_, refused) = drive(
        &mut runner,
        &Answers {
            pay_amount: Some(3),
            ..Answers::default()
        },
    );
    assert!(!refused);
    assert!(runner.state().stack.is_empty());
    assert_eq!(energy(&runner, 0), 0, "a fizzled Discharge gives no energy");
}

// ---------------------------------------------------------------------------
// Violent Urge (Izzet Prowess)
// ---------------------------------------------------------------------------

const VIOLENT_URGE: &str = "Target creature gets +1/+0 and gains first strike until end of \
turn.\nDelirium \u{2014} If there are four or more card types among cards in your graveyard, \
that creature gains double strike until end of turn.";

/// Graveyard with `types` distinct card types (artifact, creature, instant,
/// sorcery, land in that order).
fn urge_board(types: usize) -> (GameRunner, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let urge = scenario
        .add_spell_to_hand_from_oracle(P0, "Violent Urge", true, VIOLENT_URGE)
        .with_mana_cost(cost(0, &[ManaCostShard::Red]))
        .id();
    let bear = scenario.add_creature(P0, "Grizzly Bears", 2, 2).id();
    scenario.add_creature(P0, "Onlooker", 1, 1);
    let graveyard: [&dyn Fn(&mut GameScenario); 5] = [
        &|s| {
            s.add_artifact_to_graveyard(P0, "Mishra's Bauble");
        },
        &|s| {
            s.add_creature_to_graveyard(P0, "Dead Bear", 2, 2);
        },
        &|s| {
            s.add_spell_to_graveyard(P0, "Lightning Bolt", true);
        },
        &|s| {
            s.add_spell_to_graveyard(P0, "Preordain", false);
        },
        &|s| {
            s.add_land_to_graveyard(P0, "Fiery Islet");
        },
    ];
    for add in graveyard.iter().take(types) {
        add(&mut scenario);
    }
    scenario.with_mana_pool(P0, mana(&[(ManaType::Red, 1)]));
    (scenario.build(), urge, bear)
}

fn has_keyword(runner: &GameRunner, id: ObjectId, kw: &Keyword) -> bool {
    runner.state().objects[&id].keywords.contains(kw)
}

/// Without delirium: +1/+0 and first strike, no double strike.
#[test]
fn violent_urge_without_delirium_gives_first_strike_only() {
    let (mut runner, urge, bear) = urge_board(3);
    let (_, refused) = cast(
        &mut runner,
        urge,
        &Answers {
            targets: vec![bear],
            ..Answers::default()
        },
    );
    assert!(!refused);
    let obj = &runner.state().objects[&bear];
    assert_eq!(obj.power, Some(3));
    assert!(has_keyword(&runner, bear, &Keyword::FirstStrike));
    assert!(!has_keyword(&runner, bear, &Keyword::DoubleStrike));
}

/// CR 702.4 + delirium (ability word): with four card types in the graveyard
/// the target also gains double strike.
#[test]
fn violent_urge_with_delirium_gives_its_target_double_strike() {
    let (mut runner, urge, bear) = urge_board(4);
    let other = {
        // A second creature, to make sure double strike goes to the target only.
        runner
            .state()
            .battlefield
            .iter()
            .copied()
            .find(|id| *id != bear)
            .expect("the board has a second creature")
    };
    let (_, refused) = cast(
        &mut runner,
        urge,
        &Answers {
            targets: vec![bear],
            ..Answers::default()
        },
    );
    assert!(!refused);
    assert_eq!(runner.state().objects[&bear].power, Some(3));
    assert!(has_keyword(&runner, bear, &Keyword::FirstStrike));
    assert!(has_keyword(&runner, bear, &Keyword::DoubleStrike));
    assert!(!has_keyword(&runner, other, &Keyword::DoubleStrike));
}

/// Delirium is checked as Violent Urge resolves (CR 608.2c): a fourth type
/// arriving while it's on the stack turns on double strike.
#[test]
fn violent_urge_checks_delirium_on_resolution() {
    let (mut runner, urge, bear) = urge_board(3);
    let land = {
        let id = engine::game::zones::create_object(
            runner.state_mut(),
            engine::types::identifiers::CardId(77_001),
            P0,
            "Spare Land".to_string(),
            Zone::Hand,
        );
        let obj = runner.state_mut().objects.get_mut(&id).unwrap();
        obj.card_types
            .core_types
            .push(engine::types::card_type::CoreType::Land);
        obj.base_card_types = obj.card_types.clone();
        id
    };
    let first = GameAction::CastSpell {
        object_id: urge,
        card_id: runner.state().objects[&urge].card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    };
    runner.act(first).unwrap();
    while let WaitingFor::TargetSelection { .. } = runner.state().waiting_for {
        runner
            .act(GameAction::ChooseTarget {
                target: Some(engine::types::ability::TargetRef::Object(bear)),
            })
            .unwrap();
    }
    let mut events = Vec::new();
    engine::game::zones::move_to_zone(runner.state_mut(), land, Zone::Graveyard, &mut events);
    let (_, refused) = drive(&mut runner, &Answers::default());
    assert!(!refused);
    assert!(has_keyword(&runner, bear, &Keyword::DoubleStrike));
}

// ---------------------------------------------------------------------------
// Ob Nixilis, the Adversary (Rakdos Midrange sideboard)
// ---------------------------------------------------------------------------

const OB_NIXILIS: &str = "Casualty X. The copy isn't legendary and has starting loyalty X. \
(As you cast this spell, you may sacrifice a creature with power X. When you do, copy this \
spell. The copy becomes a token.)\n[+1]: Each opponent loses 2 life unless they discard a \
card. If you control a Demon or Devil, you gain 2 life.\n[\u{2212}2]: Create a 1/1 red Devil \
creature token with \"When this token dies, it deals 1 damage to any target.\"\n[\u{2212}7]: \
Target player draws seven cards and loses 7 life.";

fn ob_nixilis_board() -> (GameRunner, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let ob = scenario
        .add_creature_to_hand(P0, "Ob Nixilis, the Adversary", 0, 0)
        .as_planeswalker_with_loyalty("Nixilis", 3)
        .as_legendary()
        .from_oracle_text(OB_NIXILIS)
        .as_planeswalker_with_loyalty("Nixilis", 3)
        .with_mana_cost(cost(1, &[ManaCostShard::Black, ManaCostShard::Red]))
        .id();
    let fodder = scenario.add_creature(P0, "Fodder Ogre", 3, 3).id();
    scenario.with_mana_pool(
        P0,
        mana(&[
            (ManaType::Black, 1),
            (ManaType::Red, 1),
            (ManaType::Colorless, 1),
        ]),
    );
    (scenario.build(), ob, fodder)
}

fn walkers(runner: &GameRunner) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].name == "Ob Nixilis, the Adversary")
        .collect()
}

/// CR 702.153a + rulings: sacrificing a power-3 creature for casualty X makes
/// a nonlegendary token copy with starting loyalty 3; both stay (CR 704.5j
/// only applies to legendary permanents with the same name).
#[test]
fn ob_nixilis_casualty_makes_a_nonlegendary_copy_with_loyalty_x() {
    let (mut runner, ob, fodder) = ob_nixilis_board();
    let (_, refused) = cast(
        &mut runner,
        ob,
        &Answers {
            optional_cost: true,
            x: 3,
            picks: vec![fodder],
            ..Answers::default()
        },
    );
    assert!(!refused);
    assert_eq!(
        zone(&runner, fodder),
        Zone::Graveyard,
        "the casualty sacrifice is paid"
    );
    let obs = walkers(&runner);
    assert_eq!(
        obs.len(),
        2,
        "the original and the copy are both on the battlefield"
    );
    let copy = obs
        .iter()
        .copied()
        .find(|id| runner.state().objects[id].is_token)
        .expect("the copy became a token");
    let original = obs.iter().copied().find(|id| *id != copy).unwrap();
    let loyalty = |id: ObjectId| runner.state().objects[&id].loyalty;
    assert_eq!(loyalty(copy), Some(3), "the copy's starting loyalty is X");
    assert_eq!(
        loyalty(original),
        Some(3),
        "the original keeps its printed loyalty"
    );
    assert!(!runner.state().objects[&copy]
        .card_types
        .supertypes
        .contains(&engine::types::card_type::Supertype::Legendary));
}

/// Declining casualty casts just the legendary original.
#[test]
fn ob_nixilis_without_casualty_is_one_walker() {
    let (mut runner, ob, fodder) = ob_nixilis_board();
    let (_, refused) = cast(&mut runner, ob, &Answers::default());
    assert!(!refused);
    assert_eq!(zone(&runner, fodder), Zone::Battlefield);
    assert_eq!(walkers(&runner).len(), 1);
}

// ---------------------------------------------------------------------------
// Sanctifier en-Vec (Boros Energy, Esper Blink, Jeskai Energy sideboards)
// ---------------------------------------------------------------------------

const SANCTIFIER_EN_VEC: &str = "Protection from black and from red\nWhen this creature enters, \
exile all cards that are black or red from all graveyards.\nIf a black or red permanent, \
spell, or card not on the battlefield would be put into a graveyard, exile it instead.";

const SHOCKWAVE: &str = "Shockwave deals 3 damage to target creature.";
const TWO_MILL: &str = "Target player mills two cards.";

fn sanctifier_board() -> GameScenario {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario
        .add_creature_from_oracle(P0, "Sanctifier en-Vec", 2, 2, SANCTIFIER_EN_VEC)
        .with_color(vec![ManaColor::White]);
    scenario
}

fn colored_spell(
    scenario: &mut GameScenario,
    name: &str,
    text: &str,
    color: Option<ManaColor>,
) -> ObjectId {
    scenario
        .add_spell_to_hand_from_oracle(P0, name, true, text)
        .with_mana_cost(cost(0, &[]))
        .with_color(color.into_iter().collect())
        .id()
}

/// CR 614.1a + CR 105.2: a red spell resolving is exiled instead of going
/// to the graveyard, and the red creature it kills is exiled too.
#[test]
fn sanctifier_exiles_a_red_spell_and_the_red_creature_it_kills() {
    let mut scenario = sanctifier_board();
    let shock = colored_spell(
        &mut scenario,
        "Red Shockwave",
        SHOCKWAVE,
        Some(ManaColor::Red),
    );
    let goblin = scenario
        .add_creature(P1, "Red Goblin", 2, 2)
        .with_color(vec![ManaColor::Red])
        .id();
    let mut runner = scenario.build();
    let (_, refused) = cast(
        &mut runner,
        shock,
        &Answers {
            targets: vec![goblin],
            ..Answers::default()
        },
    );
    assert!(!refused);
    runner.advance_until_stack_empty();
    assert_eq!(zone(&runner, shock), Zone::Exile, "the red spell is exiled");
    assert_eq!(
        zone(&runner, goblin),
        Zone::Exile,
        "the red creature is exiled"
    );
}

/// The redirect is limited to black and red: a colorless spell and a green
/// creature it kills reach the graveyard.
#[test]
fn sanctifier_leaves_other_colors_alone() {
    let mut scenario = sanctifier_board();
    let shock = colored_spell(&mut scenario, "Colorless Shockwave", SHOCKWAVE, None);
    let elf = scenario
        .add_creature(P1, "Green Elf", 2, 2)
        .with_color(vec![ManaColor::Green])
        .id();
    let mut runner = scenario.build();
    let (_, refused) = cast(
        &mut runner,
        shock,
        &Answers {
            targets: vec![elf],
            ..Answers::default()
        },
    );
    assert!(!refused);
    runner.advance_until_stack_empty();
    assert_eq!(zone(&runner, shock), Zone::Graveyard);
    assert_eq!(zone(&runner, elf), Zone::Graveyard);
}

/// "card not on the battlefield": a black card milled from a library is
/// exiled, a white one is not.
#[test]
fn sanctifier_exiles_milled_black_cards_only() {
    let mut scenario = sanctifier_board();
    let mill = colored_spell(&mut scenario, "Colorless Mill", TWO_MILL, None);
    let black = scenario.add_card_to_library_top(P1, "Black Card");
    let white = scenario.add_card_to_library_top(P1, "White Card");
    let mut runner = scenario.build();
    for (id, color) in [(black, ManaColor::Black), (white, ManaColor::White)] {
        let obj = runner.state_mut().objects.get_mut(&id).unwrap();
        obj.color = vec![color];
        obj.base_color = vec![color];
    }
    let (_, refused) = cast(
        &mut runner,
        mill,
        &Answers {
            player_target: Some(P1),
            ..Answers::default()
        },
    );
    assert!(!refused);
    runner.advance_until_stack_empty();
    assert_eq!(zone(&runner, black), Zone::Exile);
    assert_eq!(zone(&runner, white), Zone::Graveyard);
}

/// The permanent leg: a black token creature that dies is exiled (a token is
/// not a card, so only "permanent" covers it; CR 111.1, 614.1a).
#[test]
fn sanctifier_exiles_a_dying_black_token() {
    let mut scenario = sanctifier_board();
    let shock = colored_spell(&mut scenario, "Colorless Shockwave", SHOCKWAVE, None);
    let zombie = scenario
        .add_creature(P1, "Zombie Token", 2, 2)
        .with_color(vec![ManaColor::Black])
        .id();
    let mut runner = scenario.build();
    runner
        .state_mut()
        .objects
        .get_mut(&zombie)
        .unwrap()
        .is_token = true;
    let (_, refused) = cast(
        &mut runner,
        shock,
        &Answers {
            targets: vec![zombie],
            ..Answers::default()
        },
    );
    assert!(!refused);
    runner.advance_until_stack_empty();
    let graveyard = &runner.state().players[1].graveyard;
    assert!(
        !graveyard.contains(&zombie),
        "the black token never reaches the graveyard"
    );
}

/// The "card not on the battlefield" leg from a hand: discarded black and red
/// cards are exiled, a green one is discarded normally.
#[test]
fn sanctifier_exiles_discarded_black_and_red_cards() {
    let mut scenario = sanctifier_board();
    let wheel = colored_spell(
        &mut scenario,
        "Colorless Purge",
        "Each player discards their hand.",
        None,
    );
    let black = scenario.add_card_to_hand(P1, "Black Card");
    let red = scenario.add_card_to_hand(P1, "Red Card");
    let green = scenario.add_card_to_hand(P1, "Green Card");
    let mut runner = scenario.build();
    for (id, color) in [
        (black, ManaColor::Black),
        (red, ManaColor::Red),
        (green, ManaColor::Green),
    ] {
        let obj = runner.state_mut().objects.get_mut(&id).unwrap();
        obj.color = vec![color];
        obj.base_color = vec![color];
    }
    let (_, refused) = cast(&mut runner, wheel, &Answers::default());
    assert!(!refused);
    runner.advance_until_stack_empty();
    assert_eq!(zone(&runner, black), Zone::Exile);
    assert_eq!(zone(&runner, red), Zone::Exile);
    assert_eq!(zone(&runner, green), Zone::Graveyard);
}

// ---------------------------------------------------------------------------
// "Each creature you control deals damage equal to its power to that
// creature" (Moonlight Hunt; same binding fix as Galvanic Discharge)
// ---------------------------------------------------------------------------

/// CR 608.2c: each Wolf deals damage equal to its power to the chosen
/// creature, not to itself.
#[test]
fn moonlight_hunt_wolves_damage_the_chosen_creature() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let hunt = scenario
        .add_spell_to_hand_from_oracle(
            P0,
            "Moonlight Hunt",
            true,
            "Choose target creature you don't control. Each creature you control that's a \
Wolf or a Werewolf deals damage equal to its power to that creature.",
        )
        .with_mana_cost(cost(0, &[]))
        .id();
    let wolf = scenario
        .add_creature(P0, "Wolf", 2, 2)
        .with_subtypes(vec!["Wolf"])
        .id();
    let werewolf = scenario
        .add_creature(P0, "Werewolf", 3, 3)
        .with_subtypes(vec!["Werewolf"])
        .id();
    let wurm = scenario.add_creature(P1, "Big Wurm", 9, 9).id();
    let mut runner = scenario.build();
    let (_, refused) = cast(
        &mut runner,
        hunt,
        &Answers {
            targets: vec![wurm],
            ..Answers::default()
        },
    );
    assert!(!refused);
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&wurm].damage_marked, 5);
    assert_eq!(runner.state().objects[&wolf].damage_marked, 0);
    assert_eq!(runner.state().objects[&werewolf].damage_marked, 0);
}

// ---------------------------------------------------------------------------
// Nethergoyf (Golgari Yawgmoth, Dimir Murktide)
// ---------------------------------------------------------------------------

const NETHERGOYF: &str = "Nethergoyf's power is equal to the number of card types among cards \
in your graveyard and its toughness is equal to that number plus 1.\nEscape\u{2014}{2}{B}, Exile \
any number of other cards from your graveyard with four or more card types among them. (You may \
cast this card from your graveyard for its escape cost.)";

/// Nethergoyf in its owner's graveyard with {B}{B}{B} floating, beside the
/// first `types` of: an artifact, a creature, an instant, a sorcery, a land —
/// and, when `second_creature`, one more creature card (a card that adds no new
/// card type). Returns the fodder in that order (the second creature last).
fn nethergoyf_board(types: usize, second_creature: bool) -> (GameRunner, ObjectId, Vec<ObjectId>) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let goyf = scenario
        .add_creature_to_graveyard(P0, "Nethergoyf", 0, 1)
        .with_subtypes(vec!["Lhurgoyf"])
        .with_mana_cost(cost(0, &[ManaCostShard::Black]))
        .from_oracle_text(NETHERGOYF)
        .id();
    let graveyard: [&dyn Fn(&mut GameScenario) -> ObjectId; 5] = [
        &|s| s.add_artifact_to_graveyard(P0, "Mishra's Bauble").id(),
        &|s| s.add_creature_to_graveyard(P0, "Dead Bear", 2, 2).id(),
        &|s| s.add_spell_to_graveyard(P0, "Lightning Bolt", true).id(),
        &|s| s.add_spell_to_graveyard(P0, "Preordain", false).id(),
        &|s| s.add_land_to_graveyard(P0, "Fiery Islet").id(),
    ];
    let mut fodder: Vec<ObjectId> = graveyard
        .iter()
        .take(types)
        .map(|add| add(&mut scenario))
        .collect();
    if second_creature {
        fodder.push(
            scenario
                .add_creature_to_graveyard(P0, "Other Dead Bear", 2, 2)
                .id(),
        );
    }
    scenario.with_mana_pool(P0, mana(&[(ManaType::Black, 3)]));
    (scenario.build(), goyf, fodder)
}

/// Announce Nethergoyf's escape cast, answering a casting-variant menu if one
/// is raised. `Err` when the engine refuses the cast.
fn announce_escape(runner: &mut GameRunner, goyf: ObjectId) -> Result<(), ()> {
    let first = GameAction::CastSpell {
        object_id: goyf,
        card_id: runner.state().objects[&goyf].card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    };
    runner.act(first).map_err(|_| ())?;
    if let WaitingFor::CastingVariantChoice { options, .. } = runner.state().waiting_for.clone() {
        let index = options
            .iter()
            .position(|o| o.variant == CastingVariant::Escape)
            .expect("escape is offered");
        runner
            .act(GameAction::ChooseCastingVariant { index })
            .map_err(|_| ())?;
    }
    Ok(())
}

/// The cards the escape exile prompt offers. Panics unless the engine is asking
/// for the card-type-threshold exile.
fn escape_exile_choices(runner: &GameRunner) -> Vec<ObjectId> {
    match &runner.state().waiting_for {
        WaitingFor::PayCost {
            kind:
                engine::types::game_state::PayCostKind::ExileAggregate {
                    measure: engine::types::ability::SetMeasure::DistinctCardTypes,
                    value: 4,
                    ..
                },
            choices,
            ..
        } => choices.clone(),
        other => panic!("expected the escape exile prompt, got {other:?}"),
    }
}

/// CR 702.138a + CR 205.2a: Nethergoyf escapes by exiling cards with four card
/// types among them. "Any number": four of the five other cards are enough, and
/// only the chosen ones leave. It resolves onto the battlefield, and its
/// power/toughness read what is left in the graveyard (one land card: 1/2).
#[test]
fn nethergoyf_escapes_by_exiling_four_card_types() {
    let (mut runner, goyf, fodder) = nethergoyf_board(5, false);
    announce_escape(&mut runner, goyf).expect("escape is castable with five card types");

    let choices = escape_exile_choices(&runner);
    assert!(!choices.contains(&goyf), "\"other cards\": never itself");
    for card in &fodder {
        assert!(choices.contains(card));
    }

    let (chosen, kept) = fodder.split_at(4); // artifact, creature, instant, sorcery | land
    runner
        .act(GameAction::SelectCards {
            cards: chosen.to_vec(),
        })
        .expect("four card types among the chosen cards pays the cost");
    let (_, refused) = drive(&mut runner, &Answers::default());
    assert!(!refused);

    assert_eq!(zone(&runner, goyf), Zone::Battlefield);
    for card in chosen {
        assert_eq!(zone(&runner, *card), Zone::Exile);
    }
    assert_eq!(
        zone(&runner, kept[0]),
        Zone::Graveyard,
        "the land was not chosen"
    );
    assert!(
        runner.state().players[0].mana_pool.is_empty(),
        "{{2}}{{B}} paid"
    );
    let obj = &runner.state().objects[&goyf];
    assert_eq!((obj.power, obj.toughness), (Some(1), Some(2)));
}

/// CR 118.3: with only three card types among the other cards in the graveyard
/// the escape cost can't be paid, so the cast is refused — even though there
/// are four other cards.
#[test]
fn nethergoyf_cannot_escape_with_three_card_types() {
    let (mut runner, goyf, fodder) = nethergoyf_board(3, true);
    assert_eq!(fodder.len(), 4, "four other cards, three card types");

    assert!(announce_escape(&mut runner, goyf).is_err());

    assert_eq!(zone(&runner, goyf), Zone::Graveyard);
    for card in &fodder {
        assert_eq!(zone(&runner, *card), Zone::Graveyard);
    }
}

/// Nethergoyf's own card type doesn't count: it is not one of the "other
/// cards". An artifact, an instant and a sorcery beside it are three types.
#[test]
fn nethergoyf_does_not_count_its_own_card_type() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let goyf = scenario
        .add_creature_to_graveyard(P0, "Nethergoyf", 0, 1)
        .with_mana_cost(cost(0, &[ManaCostShard::Black]))
        .from_oracle_text(NETHERGOYF)
        .id();
    scenario.add_artifact_to_graveyard(P0, "Mishra's Bauble");
    scenario.add_spell_to_graveyard(P0, "Lightning Bolt", true);
    scenario.add_spell_to_graveyard(P0, "Preordain", false);
    scenario.with_mana_pool(P0, mana(&[(ManaType::Black, 3)]));
    let mut runner = scenario.build();

    assert!(announce_escape(&mut runner, goyf).is_err());
    assert_eq!(zone(&runner, goyf), Zone::Graveyard);
}

/// CR 118.3 + CR 601.2h: the threshold binds the CHOSEN cards, not the
/// graveyard. With five types available, two creatures, an artifact and an
/// instant are only three types: that selection is refused and nothing moves.
/// A selection that does reach four types then pays.
#[test]
fn nethergoyf_refuses_a_chosen_set_with_three_card_types() {
    let (mut runner, goyf, fodder) = nethergoyf_board(5, true);
    announce_escape(&mut runner, goyf).expect("escape is castable with five card types");
    escape_exile_choices(&runner);

    // artifact, creature, instant, second creature.
    let three_types = vec![fodder[0], fodder[1], fodder[2], fodder[5]];
    assert!(
        runner
            .act(GameAction::SelectCards {
                cards: three_types.clone(),
            })
            .is_err(),
        "four cards with three card types among them don't pay the cost"
    );
    for card in &three_types {
        assert_eq!(zone(&runner, *card), Zone::Graveyard);
    }
    assert_ne!(zone(&runner, goyf), Zone::Battlefield);

    // Still being asked; artifact, creature, instant, land is four types.
    escape_exile_choices(&runner);
    let four_types = vec![fodder[0], fodder[1], fodder[2], fodder[4]];
    runner
        .act(GameAction::SelectCards {
            cards: four_types.clone(),
        })
        .expect("four card types among the chosen cards pays the cost");
    let (_, refused) = drive(&mut runner, &Answers::default());
    assert!(!refused);
    assert_eq!(zone(&runner, goyf), Zone::Battlefield);
    for card in &four_types {
        assert_eq!(zone(&runner, *card), Zone::Exile);
    }
    assert_eq!(
        zone(&runner, fodder[3]),
        Zone::Graveyard,
        "the sorcery stays"
    );
    assert_eq!(
        zone(&runner, fodder[5]),
        Zone::Graveyard,
        "the second creature stays"
    );
}

// ---------------------------------------------------------------------------
// Obsidian Charmaw (Boros Energy SB, Rakdos Midrange SB) and Break the Ice
// ---------------------------------------------------------------------------

const OBSIDIAN_CHARMAW: &str = "This spell costs {1} less to cast for each land your opponents \
control that could produce {C}.\nFlying\nWhen this creature enters, destroy target nonbasic land \
an opponent controls.";

const COLORLESS_LAND: &str = "{T}: Add {C}.";

/// Charmaw ({3}{R}{R}) in P0's hand with `pool` floating. P1 controls
/// `opposing_colorless` lands with "{T}: Add {C}." and one Mountain; P0
/// controls `own_colorless` such lands. Returns the opposing colorless lands.
fn charmaw_board(
    opposing_colorless: usize,
    own_colorless: usize,
    pool: &[(ManaType, usize)],
) -> (GameRunner, ObjectId, Vec<ObjectId>) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let charmaw = scenario
        .add_creature_to_hand_from_oracle(P0, "Obsidian Charmaw", 4, 4, OBSIDIAN_CHARMAW)
        .with_mana_cost(cost(3, &[ManaCostShard::Red, ManaCostShard::Red]))
        .id();
    let lands = (0..opposing_colorless)
        .map(|_| {
            scenario
                .add_land_from_oracle(P1, "Blasted Flat", COLORLESS_LAND)
                .id()
        })
        .collect();
    for _ in 0..own_colorless {
        scenario
            .add_land_from_oracle(P0, "Blasted Flat", COLORLESS_LAND)
            .id();
    }
    scenario.add_basic_land(P1, ManaColor::Red);
    scenario.with_mana_pool(P0, mana(pool));
    (scenario.build(), charmaw, lands)
}

fn pool_total(runner: &GameRunner, player: usize) -> usize {
    runner.state().players[player].mana_pool.total()
}

/// CR 106.7 + CR 601.2f: two opposing lands that could produce {C} make
/// Charmaw cost {1}{R}{R}. The opposing Mountain could produce only {R} and
/// doesn't count, so {R}{R} alone is not enough.
#[test]
fn obsidian_charmaw_costs_one_less_per_opposing_colorless_land() {
    let (mut runner, charmaw, _) =
        charmaw_board(2, 0, &[(ManaType::Red, 2), (ManaType::Colorless, 1)]);
    let (_, refused) = cast(&mut runner, charmaw, &Answers::default());
    assert!(!refused);
    assert_eq!(zone(&runner, charmaw), Zone::Battlefield);
    assert_eq!(pool_total(&runner, 0), 0, "{{1}}{{R}}{{R}} was paid");

    let (mut runner, charmaw, _) = charmaw_board(2, 0, &[(ManaType::Red, 2)]);
    cast(&mut runner, charmaw, &Answers::default());
    assert_ne!(
        zone(&runner, charmaw),
        Zone::Battlefield,
        "the Mountain is not a third reduction"
    );
}

/// With no opposing land that could produce {C}, Charmaw costs its full
/// {3}{R}{R}: three mana can't cast it, five can.
#[test]
fn obsidian_charmaw_costs_full_without_colorless_lands() {
    let (mut runner, charmaw, _) =
        charmaw_board(0, 0, &[(ManaType::Red, 2), (ManaType::Colorless, 1)]);
    cast(&mut runner, charmaw, &Answers::default());
    assert_ne!(zone(&runner, charmaw), Zone::Battlefield);

    let (mut runner, charmaw, _) =
        charmaw_board(0, 0, &[(ManaType::Red, 2), (ManaType::Colorless, 3)]);
    let (_, refused) = cast(&mut runner, charmaw, &Answers::default());
    assert!(!refused);
    assert_eq!(zone(&runner, charmaw), Zone::Battlefield);
    assert_eq!(pool_total(&runner, 0), 0);
}

/// "your opponents control": the caster's own colorless lands give no
/// reduction.
#[test]
fn obsidian_charmaw_ignores_its_controllers_colorless_lands() {
    let (mut runner, charmaw, _) =
        charmaw_board(0, 2, &[(ManaType::Red, 2), (ManaType::Colorless, 1)]);
    // Tap our own lands so they can't simply pay the full cost.
    let own: Vec<ObjectId> = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| runner.state().objects[id].controller == P0)
        .collect();
    for id in own {
        runner.state_mut().objects.get_mut(&id).unwrap().tapped = true;
    }
    cast(&mut runner, charmaw, &Answers::default());
    assert_ne!(zone(&runner, charmaw), Zone::Battlefield);
}

/// Ruling (2021-06-18): "It doesn't matter whether that land's controller
/// could currently activate the ability or not." CR 106.7 ignores whether an
/// ability's costs could be paid, so tapped lands still count.
#[test]
fn obsidian_charmaw_counts_tapped_colorless_lands() {
    let (mut runner, charmaw, lands) =
        charmaw_board(2, 0, &[(ManaType::Red, 2), (ManaType::Colorless, 1)]);
    for land in &lands {
        runner.state_mut().objects.get_mut(land).unwrap().tapped = true;
    }
    let (_, refused) = cast(&mut runner, charmaw, &Answers::default());
    assert!(!refused);
    assert_eq!(zone(&runner, charmaw), Zone::Battlefield);
    assert_eq!(pool_total(&runner, 0), 0);
}

/// CR 601.2f: the reduction applies to generic mana only. Four opposing
/// colorless lands reduce {3}{R}{R} to {R}{R}, not below.
#[test]
fn obsidian_charmaw_reduction_stops_at_its_colored_cost() {
    let (mut runner, charmaw, _) = charmaw_board(4, 0, &[(ManaType::Red, 2)]);
    let (_, refused) = cast(&mut runner, charmaw, &Answers::default());
    assert!(!refused);
    assert_eq!(zone(&runner, charmaw), Zone::Battlefield);

    let (mut runner, charmaw, _) = charmaw_board(4, 0, &[(ManaType::Red, 1)]);
    cast(&mut runner, charmaw, &Answers::default());
    assert_ne!(zone(&runner, charmaw), Zone::Battlefield);
}

const BREAK_THE_ICE: &str = "Destroy target land that is snow or could produce {C}.";

/// Break the Ice ({B}{B}) in P0's hand; P1 controls a land that could produce
/// {C}, a snow land that could produce only {G}, and a Mountain.
fn break_the_ice_board() -> (GameRunner, ObjectId, [ObjectId; 3]) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let spell = scenario
        .add_spell_to_hand_from_oracle(P0, "Break the Ice", false, BREAK_THE_ICE)
        .with_mana_cost(cost(0, &[ManaCostShard::Black, ManaCostShard::Black]))
        .id();
    let colorless = scenario
        .add_land_from_oracle(P1, "Blasted Flat", COLORLESS_LAND)
        .id();
    let snow = scenario
        .add_land_from_oracle(P1, "Frozen Glade", "{T}: Add {G}.")
        .as_snow()
        .id();
    let mountain = scenario.add_basic_land(P1, ManaColor::Red);
    scenario.with_mana_pool(P0, mana(&[(ManaType::Black, 2)]));
    (scenario.build(), spell, [colorless, snow, mountain])
}

/// CR 106.7: a land that could produce {C} is a legal target, snow or not.
#[test]
fn break_the_ice_destroys_a_land_that_could_produce_colorless() {
    let (mut runner, spell, [colorless, snow, mountain]) = break_the_ice_board();
    let (_, refused) = cast(
        &mut runner,
        spell,
        &Answers {
            targets: vec![colorless],
            ..Answers::default()
        },
    );
    assert!(!refused);
    assert_eq!(zone(&runner, colorless), Zone::Graveyard);
    assert_eq!(zone(&runner, snow), Zone::Battlefield);
    assert_eq!(zone(&runner, mountain), Zone::Battlefield);
}

/// CR 205.4a: a snow land is a legal target even though it couldn't produce
/// {C}.
#[test]
fn break_the_ice_destroys_a_snow_land() {
    let (mut runner, spell, [colorless, snow, _]) = break_the_ice_board();
    let (_, refused) = cast(
        &mut runner,
        spell,
        &Answers {
            targets: vec![snow],
            ..Answers::default()
        },
    );
    assert!(!refused);
    assert_eq!(zone(&runner, snow), Zone::Graveyard);
    assert_eq!(zone(&runner, colorless), Zone::Battlefield);
}

/// A nonsnow land that could produce only colored mana is not a legal target.
#[test]
fn break_the_ice_cannot_target_a_plain_mountain() {
    let (mut runner, spell, [_, _, mountain]) = break_the_ice_board();
    cast(
        &mut runner,
        spell,
        &Answers {
            targets: vec![mountain],
            ..Answers::default()
        },
    );
    assert_eq!(zone(&runner, mountain), Zone::Battlefield);
}
