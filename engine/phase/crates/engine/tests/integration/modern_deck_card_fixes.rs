//! Modern cards whose printed text the parser or a resolver used to misread, played
//! from real card data.

use std::collections::HashMap;

use engine::ai_support::legal_actions;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::parser::oracle::parse_oracle_text;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::counter::CounterType;
use engine::types::events::GameEvent;
use engine::types::game_state::{CastPaymentMode, PileSide, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

/// A two-player game in P0's main phase, driven one player decision at a time.
struct Table {
    runner: GameRunner,
    events: Vec<GameEvent>,
}

impl Table {
    /// Put `cards` into play; a card's index in the returned ids is its index here.
    /// Libraries are listed top first.
    fn new(cards: &[(PlayerId, Zone, &str)]) -> (Self, Vec<ObjectId>) {
        let db = shared_card_db().expect("card data");
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        let ids = cards
            .iter()
            .map(|(player, zone, name)| scenario.add_real_card(*player, name, *zone, db))
            .collect();
        let mut runner = scenario.build();
        // The card-name choices offer every known name.
        runner.state_mut().all_card_names = db.card_names();
        let events = Vec::new();
        (Self { runner, events }, ids)
    }

    fn act(&mut self, action: GameAction) {
        let result = self
            .runner
            .act(action.clone())
            .unwrap_or_else(|error| panic!("{action:?} refused: {error:?}"));
        self.events.extend(result.events);
    }

    fn cast(&mut self, spell: ObjectId) {
        self.act(self.cast_action(spell));
    }

    fn cast_action(&self, spell: ObjectId) -> GameAction {
        GameAction::CastSpell {
            object_id: spell,
            card_id: self.runner.state().objects[&spell].card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        }
    }

    fn can_cast(&self, spell: ObjectId) -> bool {
        legal_actions(self.runner.state()).iter().any(
            |action| matches!(action, GameAction::CastSpell { object_id, .. } if *object_id == spell),
        )
    }

    fn activate(&mut self, source: ObjectId, ability_index: usize) {
        self.act(GameAction::ActivateAbility {
            source_id: source,
            ability_index,
            payment_mode: CastPaymentMode::Auto,
        });
    }

    fn target(&mut self, target: impl Into<Pick>) {
        self.act(GameAction::ChooseTarget {
            target: target.into().0,
        });
    }

    fn offered_targets(&self) -> Vec<TargetRef> {
        legal_actions(self.runner.state())
            .into_iter()
            .filter_map(|action| match action {
                GameAction::ChooseTarget { target } => target,
                _ => None,
            })
            .collect()
    }

    fn can_target(&self, object: ObjectId) -> bool {
        self.offered_targets().contains(&TargetRef::Object(object))
    }

    /// Pass priority until the stack is empty or a player has a decision to make.
    fn resolve(&mut self) {
        for _ in 0..40 {
            let at_priority =
                matches!(self.runner.state().waiting_for, WaitingFor::Priority { .. });
            if !at_priority || self.runner.state().stack.is_empty() {
                return;
            }
            self.act(GameAction::PassPriority);
        }
        panic!("the stack never emptied");
    }

    fn pass(&mut self) {
        self.act(GameAction::PassPriority);
    }

    fn pick(&mut self, cards: &[ObjectId]) {
        self.act(GameAction::SelectCards {
            cards: cards.to_vec(),
        });
    }

    fn name(&mut self, name: &str) {
        self.act(GameAction::ChooseOption {
            choice: name.to_string(),
        });
    }

    fn answer(&mut self, accept: bool) {
        self.act(GameAction::DecideOptionalEffect { accept });
    }

    fn zone(&self, object: ObjectId) -> Zone {
        self.runner.state().objects[&object].zone
    }

    fn zones(&self, objects: &[ObjectId]) -> Vec<Zone> {
        objects.iter().map(|object| self.zone(*object)).collect()
    }

    fn damage(&self, object: ObjectId) -> u32 {
        self.runner.state().objects[&object].damage_marked
    }

    fn counters(&self, object: ObjectId, kind: CounterType) -> u32 {
        self.runner.state().objects[&object]
            .counters
            .get(&kind)
            .copied()
            .unwrap_or(0)
    }

    fn life(&self, player: PlayerId) -> i32 {
        self.runner.life(player)
    }

    fn set_loyalty(&mut self, planeswalker: ObjectId, loyalty: u32) {
        let object = self
            .runner
            .state_mut()
            .objects
            .get_mut(&planeswalker)
            .expect("planeswalker");
        object.loyalty = Some(loyalty);
        object.counters.insert(CounterType::Loyalty, loyalty);
    }

    /// Give `player` control of `object` for the rest of the test.
    fn lend(&mut self, object: ObjectId, player: PlayerId) {
        let object = self
            .runner
            .state_mut()
            .objects
            .get_mut(&object)
            .expect("permanent");
        object.controller = player;
        object.base_controller = Some(player);
    }

    fn waiting(&self) -> &WaitingFor {
        &self.runner.state().waiting_for
    }
}

/// A target choice: a player, an object, or no target for an "up to one" slot.
struct Pick(Option<TargetRef>);

impl From<PlayerId> for Pick {
    fn from(player: PlayerId) -> Self {
        Self(Some(TargetRef::Player(player)))
    }
}

impl From<ObjectId> for Pick {
    fn from(object: ObjectId) -> Self {
        Self(Some(TargetRef::Object(object)))
    }
}

impl From<Option<TargetRef>> for Pick {
    fn from(target: Option<TargetRef>) -> Self {
        Self(target)
    }
}

/// `count` copies of `name` for `player` in `zone`.
fn copies(player: PlayerId, zone: Zone, name: &str, count: usize) -> Vec<(PlayerId, Zone, &str)> {
    vec![(player, zone, name); count]
}

const BF: Zone = Zone::Battlefield;
const HAND: Zone = Zone::Hand;
const LIB: Zone = Zone::Library;
const GY: Zone = Zone::Graveyard;

/// The card fixture stores parsed cards, so the tests below would keep passing on a parser
/// that reads these cards wrongly again. Hold the stored reading of each to today's parser.
#[test]
fn the_fixture_reads_these_cards_as_the_parser_does() {
    let db = shared_card_db().expect("card data");
    for name in [
        "Alpine Moon",
        "Chandra, Pyromaster",
        "Cranial Extraction",
        "Disrupting Shoal",
        "Emrakul, the Aeons Torn",
        "Frost Titan",
        "Hurkyl's Recall",
        "Kira, Great Glass-Spinner",
        "Lavinia, Azorius Renegade",
        "Liliana of the Veil",
        "Matter Reshaper",
        "Obosh, the Preypiercer",
        "Reality Smasher",
        "Searing Blaze",
        "Spoils of the Vault",
        "Stormchaser Drake",
        "Suppression Ray",
        "Timely Reinforcements",
        "Vendilion Clique",
    ] {
        let face = db.get_face_by_name(name).expect("fixture card");
        let types: Vec<String> = face
            .card_type
            .core_types
            .iter()
            .map(|core_type| core_type.to_string())
            .collect();
        let text = face.oracle_text.as_deref().expect("Oracle text");
        let keywords: Vec<String> = [
            "Annihilator",
            "Companion",
            "Flash",
            "Flying",
            "Haste",
            "Protection",
            "Trample",
        ]
        .into_iter()
        .filter(|keyword| text.to_lowercase().contains(&keyword.to_lowercase()))
        .map(str::to_string)
        .collect();
        let parsed = parse_oracle_text(text, name, &keywords, &types, &face.card_type.subtypes);
        // The stored card also holds what its keywords add (Emrakul's annihilator trigger).
        assert_stored(name, &parsed.abilities, &face.abilities);
        assert_stored(name, &parsed.triggers, &face.triggers);
        assert_stored(name, &parsed.statics, &face.static_abilities);
        assert_stored(name, &parsed.replacements, &face.replacements);
        assert_stored(name, &parsed.extracted_keywords, &face.keywords);
    }
}

fn assert_stored<T: PartialEq + std::fmt::Debug>(name: &str, parsed: &[T], stored: &[T]) {
    for definition in parsed {
        assert!(
            stored.contains(definition),
            "{name} is stored differently than it is read now: {definition:?}"
        );
    }
}

// --- Belcher ---------------------------------------------------------------------------

/// "Counter target spell if its mana value is X.": X = 3 counters Divination, X = 2
/// leaves it alone.
#[test]
fn disrupting_shoal_counters_only_a_spell_of_mana_value_x() {
    for (x, countered) in [(3, true), (2, false)] {
        let mut cards = vec![(P0, HAND, "Divination"), (P1, HAND, "Disrupting Shoal")];
        cards.extend(copies(P0, BF, "Island", 3));
        cards.extend(copies(P1, BF, "Island", 6));
        cards.extend(copies(P0, LIB, "Forest", 3));
        let (mut table, ids) = Table::new(&cards);
        table.cast(ids[0]);
        table.pass();
        table.cast(ids[1]);
        table.act(GameAction::ChooseX { value: x });
        table.resolve();
        let drew = table.zones(&ids[ids.len() - 3..]).contains(&HAND);
        assert_eq!(drew, !countered, "X = {x}");
    }
}

/// Paid by exiling a blue card, X is that card's mana value.
#[test]
fn disrupting_shoal_reads_x_from_the_exiled_card() {
    for (pitched, countered) in [("Divination", true), ("Counterspell", false)] {
        let mut cards = vec![
            (P0, HAND, "Divination"),
            (P1, HAND, "Disrupting Shoal"),
            (P1, HAND, pitched),
        ];
        cards.extend(copies(P0, BF, "Island", 3));
        cards.extend(copies(P0, LIB, "Forest", 3));
        let (mut table, ids) = Table::new(&cards);
        table.cast(ids[0]);
        table.pass();
        table.cast(ids[1]);
        table.act(GameAction::DecideOptionalCost { index: 0 });
        table.pick(&[ids[2]]);
        table.resolve();
        assert_eq!(table.zone(ids[2]), Zone::Exile);
        let drew = table.zones(&ids[ids.len() - 3..]).contains(&HAND);
        assert_eq!(drew, !countered, "pitching {pitched}");
    }
}

/// "tap all creatures target player controls, then you may pay X {E}. If you do, choose up
/// to X creatures tapped this way. Put a stun counter on each of them."
#[test]
fn suppression_ray_stuns_up_to_the_energy_paid() {
    let mut cards = vec![
        (P0, HAND, "Suppression Ray"),
        (P1, BF, "Grizzly Bears"),
        (P1, BF, "Memnite"),
        (P1, BF, "Goblin Guide"),
        (P0, BF, "Wall of Omens"),
    ];
    cards.extend(copies(P0, BF, "Plains", 5));
    let (mut table, ids) = Table::new(&cards);
    table.runner.state_mut().players[0].energy = 5;
    table.cast(ids[0]);
    table.target(P1);
    table.resolve();
    table.answer(true);
    table.act(GameAction::SubmitPayAmount { amount: 2 });
    let picks = legal_actions(table.runner.state());
    assert!(
        !picks
            .iter()
            .any(|action| format!("{action:?}").contains(&format!("{:?}", ids[4]))),
        "an untapped creature is not one tapped this way"
    );
    let choose = |creatures: &[ObjectId]| GameAction::SelectTargets {
        targets: creatures.iter().copied().map(TargetRef::Object).collect(),
    };
    assert!(
        table.runner.act(choose(&ids[1..4])).is_err(),
        "three creatures for two energy"
    );
    table.act(choose(&ids[1..3]));
    table.resolve();
    assert_eq!(table.runner.state().players[0].energy, 3);
    let stunned: Vec<u32> = ids[1..5]
        .iter()
        .map(|creature| table.counters(*creature, CounterType::Stun))
        .collect();
    assert_eq!(stunned, [1, 1, 0, 0]);
}

/// Tezzeret's −X finds an artifact of mana value X or less, and his −5 animates only
/// artifacts its controller controls.
#[test]
fn tezzeret_the_seeker_searches_by_x_and_animates_artifacts() {
    let (mut table, ids) = Table::new(&[
        (P0, BF, "Tezzeret the Seeker"),
        (P0, LIB, "Sol Ring"),
        (P0, LIB, "Wurmcoil Engine"),
        (P0, LIB, "Island"),
    ]);
    table.activate(ids[0], 1);
    table.act(GameAction::ChooseX { value: 1 });
    table.resolve();
    let WaitingFor::SearchChoice { cards, .. } = table.waiting() else {
        panic!("expected a search, got {:?}", table.waiting());
    };
    assert_eq!(cards, &[ids[1]]);
    table.pick(&[ids[1]]);
    assert_eq!(table.zone(ids[1]), BF);
    assert_eq!(table.counters(ids[0], CounterType::Loyalty), 3);

    let (mut table, ids) = Table::new(&[
        (P0, BF, "Tezzeret the Seeker"),
        (P0, BF, "Sol Ring"),
        (P0, BF, "Grizzly Bears"),
        (P1, BF, "Sol Ring"),
    ]);
    table.set_loyalty(ids[0], 6);
    table.activate(ids[0], 2);
    table.resolve();
    let power: Vec<Option<i32>> = ids[1..]
        .iter()
        .map(|object| table.runner.state().objects[object].power)
        .collect();
    assert_eq!(power, [Some(5), Some(2), None]);
}

/// "You lose 1 life for each of the exiled cards."
#[test]
fn spoils_of_the_vault_costs_a_life_for_each_exiled_card() {
    let (mut table, ids) = Table::new(&[
        (P0, HAND, "Spoils of the Vault"),
        (P0, BF, "Swamp"),
        (P0, LIB, "Island"),
        (P0, LIB, "Forest"),
        (P0, LIB, "Lightning Bolt"),
        (P0, LIB, "Opt"),
    ]);
    table.cast(ids[0]);
    table.resolve();
    table.name("Lightning Bolt");
    table.resolve();
    assert_eq!(
        table.zones(&ids[2..]),
        [Zone::Exile, Zone::Exile, HAND, LIB]
    );
    assert_eq!(table.life(P0), 18);
}

// --- Targets and protection --------------------------------------------------------------

/// Emrakul has protection from spells that are one or more colors, also while the spell
/// is being cast (CR 702.16b).
#[test]
fn emrakul_can_be_targeted_only_by_a_colorless_spell() {
    for (spell, mana, targetable) in [
        ("Lightning Bolt", "Mountain", false),
        ("Spatial Contortion", "Wastes", true),
    ] {
        let (mut table, ids) = Table::new(&[
            (P0, HAND, spell),
            (P0, BF, mana),
            (P0, BF, mana),
            (P1, BF, "Emrakul, the Aeons Torn"),
            (P1, BF, "Grizzly Bears"),
        ]);
        table.cast(ids[0]);
        assert!(table.can_target(ids[4]), "{spell} on the Bears");
        assert_eq!(table.can_target(ids[3]), targetable, "{spell} on Emrakul");
    }
}

/// "Whenever this creature becomes the target of a spell an opponent controls, counter that
/// spell unless its controller discards a card.": an opponent's spell asks for the discard,
/// its own controller's does not.
#[test]
fn reality_smasher_taxes_only_opposing_spells() {
    let (mut table, ids) = Table::new(&[
        (P0, HAND, "Lightning Bolt"),
        (P0, HAND, "Opt"),
        (P0, BF, "Mountain"),
        (P1, BF, "Reality Smasher"),
    ]);
    table.cast(ids[0]);
    table.target(ids[3]);
    table.resolve();
    assert!(
        matches!(table.waiting(), WaitingFor::UnlessPayment { player, .. } if *player == P0),
        "{:?}",
        table.waiting()
    );
    table.act(GameAction::PayUnlessCost { pay: false });
    table.resolve();
    assert_eq!(table.damage(ids[3]), 0);
    assert_eq!(table.zone(ids[1]), HAND);

    let (mut table, ids) = Table::new(&[
        (P0, HAND, "Lightning Bolt"),
        (P0, BF, "Mountain"),
        (P0, BF, "Reality Smasher"),
    ]);
    table.cast(ids[0]);
    table.target(ids[2]);
    table.resolve();
    assert_eq!(table.damage(ids[2]), 3);
}

/// CR 701.6a: "counter that spell or ability unless its controller pays {2}" names the
/// spell that did the targeting, not the permanent that became its target.
#[test]
fn frost_titan_counters_the_targeting_spell_unless_two_is_paid() {
    for (lands, pay) in [(1, false), (3, true)] {
        let mut cards = vec![(P0, HAND, "Lightning Bolt"), (P1, BF, "Frost Titan")];
        cards.extend(copies(P0, BF, "Mountain", lands));
        let (mut table, ids) = Table::new(&cards);
        table.cast(ids[0]);
        table.target(ids[1]);
        table.resolve();
        assert!(
            matches!(table.waiting(), WaitingFor::UnlessPayment { player, .. } if *player == P0),
            "{:?}",
            table.waiting()
        );
        table.act(GameAction::PayUnlessCost { pay });
        table.resolve();
        assert_eq!(table.damage(ids[1]), if pay { 3 } else { 0 }, "paid: {pay}");
        assert_eq!(table.zone(ids[0]), GY);
    }
}

/// The same qualifier read the other way: Stormchaser Drake draws only for its controller's
/// spells.
#[test]
fn stormchaser_drake_draws_only_for_its_controllers_spell() {
    for (caster, drawn) in [(P1, 0), (P0, 1)] {
        let (mut table, ids) = Table::new(&[
            (P0, HAND, "Lightning Bolt"),
            (P0, BF, "Mountain"),
            (caster, BF, "Stormchaser Drake"),
            (caster, LIB, "Forest"),
            (caster, LIB, "Forest"),
        ]);
        // `caster` names the Drake's controller: P0's Bolt is an opposing spell for P1.
        table.cast(ids[0]);
        table.target(ids[2]);
        table.resolve();
        let in_hand = table
            .zones(&ids[3..])
            .iter()
            .filter(|z| **z == HAND)
            .count();
        assert_eq!(in_hand, drawn, "Drake controlled by {caster:?}");
    }
}

/// "target creature that player or that planeswalker's controller controls": the second
/// target belongs to the player or to the planeswalker's controller.
#[test]
fn chandra_pyromasters_second_target_follows_the_first() {
    for first in [None, Some("planeswalker")] {
        let (mut table, ids) = Table::new(&[
            (P0, BF, "Chandra, Pyromaster"),
            (P0, BF, "Grizzly Bears"),
            (P1, BF, "Karn Liberated"),
            (P1, BF, "Goblin Guide"),
        ]);
        table.activate(ids[0], 0);
        match first {
            None => table.target(P1),
            Some(_) => table.target(ids[2]),
        }
        table.target(ids[3]);
        table.resolve();
        let hit = if first.is_none() {
            20 - table.life(P1)
        } else {
            6 - table.counters(ids[2], CounterType::Loyalty) as i32
        };
        assert_eq!(hit, 1);
        assert_eq!(table.damage(ids[3]), 1);
        assert!(!table.runner.state().objects[&ids[3]].tapped);
    }

    // A creature its first target does not control makes an illegal second target.
    let (mut table, ids) = Table::new(&[
        (P0, BF, "Chandra, Pyromaster"),
        (P0, BF, "Grizzly Bears"),
        (P1, BF, "Goblin Guide"),
    ]);
    table.activate(ids[0], 0);
    table.target(P1);
    table.target(ids[1]);
    table.resolve();
    assert_eq!(table.damage(ids[1]), 0);
}

// --- Searing Blaze -----------------------------------------------------------------------

/// Without landfall each leg deals 1, with it each deals 3, and the creature is a target
/// either way.
#[test]
fn searing_blaze_deals_three_to_each_target_with_landfall() {
    for landfall in [false, true] {
        let (mut table, ids) = Table::new(&[
            (P0, HAND, "Searing Blaze"),
            (P0, HAND, "Mountain"),
            (P0, BF, "Mountain"),
            (P0, BF, "Mountain"),
            (P0, BF, "Memnite"),
            (P1, BF, "Wall of Omens"),
        ]);
        table
            .runner
            .state_mut()
            .battlefield_entries_this_turn
            .clear();
        if landfall {
            let card_id = table.runner.state().objects[&ids[1]].card_id;
            table.act(GameAction::PlayLand {
                object_id: ids[1],
                card_id,
            });
        }
        table.cast(ids[0]);
        table.target(P1);
        if !table.offered_targets().is_empty() {
            assert!(
                !table.can_target(ids[4]),
                "the target player's creature only"
            );
            table.target(ids[5]);
        }
        table.resolve();
        let dealt = if landfall { 3 } else { 1 };
        assert_eq!(table.life(P1), 20 - dealt, "landfall {landfall}");
        assert_eq!(table.damage(ids[5]), dealt as u32, "landfall {landfall}");
    }
}

/// CR 608.2b: with its creature gone the spell still damages the planeswalker.
#[test]
fn searing_blaze_still_hits_the_other_target() {
    let (mut table, ids) = Table::new(&[
        (P0, HAND, "Searing Blaze"),
        (P0, HAND, "Lightning Bolt"),
        (P0, HAND, "Mountain"),
        (P0, BF, "Mountain"),
        (P0, BF, "Mountain"),
        (P0, BF, "Mountain"),
        (P1, BF, "Goblin Guide"),
        (P1, BF, "Memnite"),
        (P1, BF, "Karn Liberated"),
    ]);
    let card_id = table.runner.state().objects[&ids[2]].card_id;
    table.act(GameAction::PlayLand {
        object_id: ids[2],
        card_id,
    });
    table.cast(ids[0]);
    table.target(ids[8]);
    table.target(ids[6]);
    table.cast(ids[1]);
    table.target(ids[6]);
    table.resolve();
    assert_eq!(table.counters(ids[8], CounterType::Loyalty), 3);
    assert_eq!(table.zones(&ids[6..8]), [GY, BF]);
}

/// Ruling (2010-03-01): "If either target is illegal by the time Searing Blaze resolves, it
/// still deals damage to the other target."
#[test]
fn searing_blaze_still_hits_the_creature_when_the_planeswalker_is_gone() {
    let (mut table, ids) = Table::new(&[
        (P0, HAND, "Searing Blaze"),
        (P0, HAND, "Lightning Bolt"),
        (P0, HAND, "Mountain"),
        (P0, BF, "Mountain"),
        (P0, BF, "Mountain"),
        (P0, BF, "Mountain"),
        (P1, BF, "Karn Liberated"),
        (P1, BF, "Wall of Omens"),
    ]);
    table.set_loyalty(ids[6], 3);
    let card_id = table.runner.state().objects[&ids[2]].card_id;
    table.act(GameAction::PlayLand {
        object_id: ids[2],
        card_id,
    });
    table.cast(ids[0]);
    table.target(ids[6]);
    // The Wall is the only creature its second target can be.
    if !table.offered_targets().is_empty() {
        table.target(ids[7]);
    }
    table.cast(ids[1]);
    table.target(ids[6]);
    table.resolve();
    assert_eq!(table.zone(ids[6]), GY);
    assert_eq!(table.damage(ids[7]), 3);
}

/// "Creatures you control have \"Whenever this creature becomes the target of a spell or
/// ability for the first time each turn, counter that spell or ability.\""
#[test]
fn kira_counters_the_first_spell_at_each_creature_each_turn() {
    let (mut table, ids) = Table::new(&[
        (P0, HAND, "Lightning Bolt"),
        (P0, HAND, "Lightning Bolt"),
        (P0, BF, "Mountain"),
        (P0, BF, "Mountain"),
        (P1, BF, "Kira, Great Glass-Spinner"),
        (P1, BF, "Wall of Omens"),
    ]);
    for (bolt, damage) in [(ids[0], 0), (ids[1], 3)] {
        table.cast(bolt);
        table.target(ids[5]);
        table.resolve();
        assert_eq!(table.zone(bolt), GY);
        assert_eq!(table.damage(ids[5]), damage);
    }
}

// --- Piles ---------------------------------------------------------------------------------

/// "Separate all permanents target player controls into two piles. That player sacrifices
/// all permanents in the pile of their choice.": Liliana's controller makes the piles and
/// the target player picks one.
#[test]
fn liliana_of_the_veil_separates_and_her_target_chooses() {
    for (side, gone, kept) in [(PileSide::A, 1..3, 3..5), (PileSide::B, 3..5, 1..3)] {
        let (mut table, ids) = Table::new(&[
            (P0, BF, "Liliana of the Veil"),
            (P1, BF, "Wall of Omens"),
            (P1, BF, "Karn Liberated"),
            (P1, BF, "Mountain"),
            (P1, BF, "Memnite"),
            (P0, BF, "Goblin Guide"),
        ]);
        table.set_loyalty(ids[0], 7);
        table.activate(ids[0], 2);
        table.target(P1);
        table.resolve();
        let WaitingFor::SeparatePilesPartition {
            player, eligible, ..
        } = table.waiting()
        else {
            panic!("expected piles, got {:?}", table.waiting());
        };
        assert_eq!(*player, P0);
        assert_eq!(
            eligible.iter().copied().collect::<Vec<_>>(),
            ids[1..5].to_vec()
        );
        table.act(GameAction::SubmitPilePartition {
            pile_a: ids[1..3].to_vec(),
        });
        assert!(
            matches!(table.waiting(), WaitingFor::SeparatePilesChoice { player, .. } if *player == P1),
            "{:?}",
            table.waiting()
        );
        table.act(GameAction::ChoosePile { pile: side });
        assert_eq!(table.zones(&ids[gone]), [GY, GY]);
        assert_eq!(table.zones(&ids[kept]), [BF, BF]);
        assert_eq!(table.zone(ids[5]), BF);
    }
}

/// The pile is sacrificed all at once, so a Blood Artist in it sees the whole pile die
/// (CR 603.10a).
#[test]
fn liliana_of_the_veil_sacrifices_the_pile_together() {
    let (mut table, ids) = Table::new(&[
        (P0, BF, "Liliana of the Veil"),
        (P1, BF, "Blood Artist"),
        (P1, BF, "Wall of Omens"),
        (P1, BF, "Memnite"),
        (P1, BF, "Mountain"),
    ]);
    table.set_loyalty(ids[0], 7);
    table.activate(ids[0], 2);
    table.target(P1);
    table.resolve();
    table.act(GameAction::SubmitPilePartition {
        pile_a: ids[1..4].to_vec(),
    });
    table.act(GameAction::ChoosePile { pile: PileSide::A });
    assert_eq!(table.zones(&ids[1..5]), [GY, GY, GY, BF]);
    for _ in 0..3 {
        while matches!(table.waiting(), WaitingFor::TriggerTargetSelection { .. }) {
            table.target(P0);
        }
        table.resolve();
    }
    assert_eq!((table.life(P0), table.life(P1)), (17, 23));
}

// --- Hands, libraries and names ---------------------------------------------------------

/// "Look at target player's hand. You may choose a nonland card from it. If you do, that
/// player reveals the chosen card, puts it on the bottom of their library, then draws".
#[test]
fn vendilion_clique_bottoms_the_chosen_card() {
    let mut cards = vec![
        (P0, HAND, "Vendilion Clique"),
        (P1, HAND, "Opt"),
        (P1, HAND, "Forest"),
        (P1, LIB, "Memnite"),
        (P1, LIB, "Island"),
    ];
    cards.extend(copies(P0, BF, "Island", 3));
    let (mut table, ids) = Table::new(&cards);
    table.cast(ids[0]);
    table.resolve();
    table.target(P1);
    table.resolve();
    table.pick(&[ids[1]]);
    table.resolve();
    assert!(
        table.events.iter().any(|event| matches!(
            event,
            GameEvent::CardsRevealed { card_names, .. } if card_names == &["Opt"]
        )),
        "the chosen card is revealed"
    );
    assert_eq!(table.zone(ids[3]), HAND);
    assert_eq!(
        table.runner.state().players[1].library.iter().last(),
        Some(&ids[1])
    );
}

/// "Return all artifacts target player owns to their hand."
#[test]
fn hurkyls_recall_returns_only_the_target_players_artifacts() {
    let (mut table, ids) = Table::new(&[
        (P0, HAND, "Hurkyl's Recall"),
        (P0, BF, "Island"),
        (P0, BF, "Island"),
        (P0, BF, "Ornithopter"),
        (P1, BF, "Memnite"),
        (P1, BF, "Grizzly Bears"),
        (P0, BF, "Bonesplitter"),
        (P1, BF, "Darksteel Citadel"),
    ]);
    // "All artifacts target player OWNS": P1 borrows the Bonesplitter, P0 the Citadel.
    table.lend(ids[6], P1);
    table.lend(ids[7], P0);
    table.cast(ids[0]);
    table.target(P1);
    table.resolve();
    assert_eq!(table.zones(&ids[3..]), [BF, HAND, BF, BF, HAND]);
}

/// "all cards with that name" are the copies of the chosen card, in all three zones.
#[test]
fn cranial_extraction_exiles_every_copy_of_the_named_card() {
    let mut cards = vec![
        (P0, HAND, "Cranial Extraction"),
        (P1, HAND, "Lightning Bolt"),
        (P1, GY, "Lightning Bolt"),
        (P1, LIB, "Lightning Bolt"),
        (P1, HAND, "Opt"),
        (P1, LIB, "Island"),
    ];
    cards.extend(copies(P0, BF, "Swamp", 4));
    let (mut table, ids) = Table::new(&cards);
    table.cast(ids[0]);
    table.target(P1);
    table.resolve();
    table.name("Lightning Bolt");
    table.pick(&ids[1..4]);
    table.resolve();
    assert_eq!(table.zones(&ids[1..4]), [Zone::Exile; 3]);
    assert_eq!(table.zones(&ids[4..6]), [HAND, LIB]);
}

/// "You may put that card onto the battlefield if it's a permanent card with mana value 3 or
/// less. Otherwise, put that card into your hand."
#[test]
fn matter_reshaper_offers_only_a_cheap_permanent() {
    for (top, offered, accept, zone) in [
        ("Wall of Omens", true, true, BF),
        ("Wall of Omens", true, false, HAND),
        ("Opt", false, false, HAND),
        ("Wurmcoil Engine", false, false, HAND),
    ] {
        let (mut table, ids) = Table::new(&[
            (P0, HAND, "Lightning Bolt"),
            (P0, BF, "Mountain"),
            (P0, BF, "Matter Reshaper"),
            (P0, LIB, top),
            (P0, LIB, "Forest"),
        ]);
        table.cast(ids[0]);
        table.target(ids[2]);
        table.resolve();
        let asked = matches!(table.waiting(), WaitingFor::OptionalEffectChoice { .. });
        assert_eq!(asked, offered, "{top}");
        if asked {
            table.answer(accept);
            table.resolve();
        }
        assert_eq!(table.zone(ids[3]), zone, "{top}, accept {accept}");
    }
}

// --- Conditions and static abilities ----------------------------------------------------

/// "If you have less life than an opponent" and "if you control fewer creatures than an
/// opponent" are separate conditions.
#[test]
fn timely_reinforcements_checks_life_and_creatures_separately() {
    for (behind_on_life, behind_on_creatures) in
        [(true, true), (true, false), (false, true), (false, false)]
    {
        let mut cards = vec![
            (P0, HAND, "Timely Reinforcements"),
            (P1, BF, "Grizzly Bears"),
        ];
        cards.extend(copies(P0, BF, "Plains", 3));
        if !behind_on_creatures {
            cards.push((P0, BF, "Memnite"));
        }
        let (mut table, ids) = Table::new(&cards);
        let life = if behind_on_life { 5 } else { 20 };
        table.runner.state_mut().players[0].life = life;
        table.cast(ids[0]);
        table.resolve();
        let soldiers = table
            .runner
            .battlefield_names()
            .iter()
            .filter(|name| *name == "Soldier")
            .count();
        assert_eq!(table.life(P0), life + if behind_on_life { 6 } else { 0 });
        assert_eq!(soldiers, if behind_on_creatures { 3 } else { 0 });
    }
}

/// "If a source you control with an odd mana value would deal damage": Lightning Bolt is
/// doubled, Boros Charm is not.
#[test]
fn obosh_doubles_only_odd_mana_value_sources() {
    for (spell, dealt) in [("Lightning Bolt", 6), ("Boros Charm", 4)] {
        let (mut table, ids) = Table::new(&[
            (P0, HAND, spell),
            (P0, BF, "Obosh, the Preypiercer"),
            (P0, BF, "Mountain"),
            (P0, BF, "Plains"),
        ]);
        table.cast(ids[0]);
        if matches!(table.waiting(), WaitingFor::ModeChoice { .. }) {
            table.act(GameAction::SelectModes { indices: vec![0] });
        }
        table.target(P1);
        table.resolve();
        assert_eq!(table.life(P1), 20 - dealt, "{spell}");
    }
}

/// "Your opponents can't cast noncreature spells with mana value greater than the number of
/// lands that player controls."
#[test]
fn lavinia_counts_the_casting_players_lands() {
    let mut cards = vec![
        (P0, HAND, "Lightning Helix"),
        (P0, HAND, "Fact or Fiction"),
        (P0, HAND, "Goblin Rabblemaster"),
        (P0, BF, "Plateau"),
        (P0, BF, "Plateau"),
        (P0, BF, "Mox Sapphire"),
        (P0, BF, "Mox Ruby"),
        (P1, BF, "Lavinia, Azorius Renegade"),
    ];
    cards.extend(copies(P1, BF, "Island", 6));
    let (table, ids) = Table::new(&cards);
    assert!(table.can_cast(ids[0]), "mana value 2 with two lands");
    assert!(!table.can_cast(ids[1]), "mana value 4 with two lands");
    assert!(table.can_cast(ids[2]), "a creature spell is never stopped");
}

/// "As this enchantment enters, choose a nonbasic land card name. Lands your opponents
/// control with the chosen name lose all land types and abilities, and they gain '{T}: Add
/// one mana of any color.'"
#[test]
fn alpine_moon_names_a_nonbasic_land() {
    let (mut table, ids) = Table::new(&[
        (P0, HAND, "Alpine Moon"),
        (P0, BF, "Mountain"),
        (P1, BF, "Urza's Tower"),
        (P1, BF, "Mutavault"),
    ]);
    let db = shared_card_db().expect("card data");
    table.runner.state_mut().card_face_registry = ["Island", "Urza's Tower"]
        .into_iter()
        .map(|name| {
            let face = db.get_face_by_name(name).expect("fixture card").clone();
            (name.to_lowercase(), face)
        })
        .collect::<HashMap<_, _>>()
        .into();
    table.cast(ids[0]);
    table.resolve();
    assert!(
        table
            .runner
            .act(GameAction::ChooseOption {
                choice: "Island".to_string()
            })
            .is_err(),
        "a basic land's name is not offered"
    );
    table.name("Urza's Tower");
    table.resolve();
    let subtypes = |object: ObjectId| {
        table.runner.state().objects[&object]
            .card_types
            .subtypes
            .clone()
    };
    assert!(subtypes(ids[2]).is_empty(), "{:?}", subtypes(ids[2]));
}

// --- Listed as misread, and in fact right ------------------------------------------------
//
// These cards sat in `confirmed-misparses.toml`; each test is the evidence for removing
// its row.

/// Ferocious: the payment is asked for unless Stubborn Denial's controller has a creature
/// with power 4 or greater.
#[test]
fn stubborn_denial_is_a_hard_counter_only_with_ferocious() {
    for (creature, asks) in [("Memnite", true), ("Wurmcoil Engine", false)] {
        let (mut table, ids) = Table::new(&[
            (P0, HAND, "Lightning Bolt"),
            (P0, BF, "Mountain"),
            (P0, BF, "Mountain"),
            (P1, HAND, "Stubborn Denial"),
            (P1, BF, "Island"),
            (P1, BF, creature),
        ]);
        table.cast(ids[0]);
        table.target(P1);
        table.pass();
        table.cast(ids[3]);
        table.resolve();
        assert_eq!(
            matches!(table.waiting(), WaitingFor::UnlessPayment { player, .. } if *player == P0),
            asks,
            "with {creature}: {:?}",
            table.waiting()
        );
        if asks {
            table.act(GameAction::PayUnlessCost { pay: true });
            table.resolve();
        }
        assert_eq!(
            table.life(P1),
            if asks { 17 } else { 20 },
            "with {creature}"
        );
    }
}

/// "Activate only if an opponent controls four or more lands."
#[test]
fn tectonic_edge_needs_four_opposing_lands() {
    for (lands, allowed) in [(3, false), (4, true)] {
        let mut cards = vec![
            (P0, BF, "Tectonic Edge"),
            (P0, BF, "Wastes"),
            (P0, BF, "Wastes"),
        ];
        cards.extend(copies(P1, BF, "Mutavault", lands));
        let (table, ids) = Table::new(&cards);
        let offered = legal_actions(table.runner.state()).iter().any(|action| {
            matches!(action, GameAction::ActivateAbility { source_id, ability_index: 1, .. }
                if *source_id == ids[0])
        });
        assert_eq!(offered, allowed, "{lands} lands");
    }
}

/// "Exile each permanent with mana value X or less that's one or more colors."
#[test]
fn ugin_exiles_only_colored_permanents_within_x() {
    let (mut table, ids) = Table::new(&[
        (P0, BF, "Ugin, the Spirit Dragon"),
        (P0, BF, "Ornithopter"),
        (P1, BF, "Grizzly Bears"),
        (P1, BF, "Wall of Omens"),
        (P1, BF, "Glorybringer"),
        (P1, BF, "Forest"),
    ]);
    table.activate(ids[0], 1);
    table.act(GameAction::ChooseX { value: 2 });
    table.resolve();
    assert_eq!(
        table.zones(&ids),
        [BF, BF, Zone::Exile, Zone::Exile, BF, BF]
    );
}

/// The named spell can't be cast by anyone; other spells can.
#[test]
fn meddling_mage_stops_the_named_spell() {
    let (mut table, ids) = Table::new(&[
        (P0, HAND, "Meddling Mage"),
        (P0, HAND, "Lightning Bolt"),
        (P0, HAND, "Shock"),
        (P0, BF, "Plains"),
        (P0, BF, "Island"),
        (P0, BF, "Mountain"),
    ]);
    table.cast(ids[0]);
    table.resolve();
    table.name("Lightning Bolt");
    assert!(!table.can_cast(ids[1]));
    assert!(table.can_cast(ids[2]));
}

/// "a creature card with an even mana value from among the milled cards": either library's.
#[test]
fn gyruda_reanimates_an_even_creature_milled_from_either_library() {
    let mut cards = vec![
        (P0, HAND, "Gyruda, Doom of Depths"),
        (P0, LIB, "Goblin Guide"),
        (P0, LIB, "Opt"),
        (P0, LIB, "Forest"),
        (P0, LIB, "Forest"),
        (P1, LIB, "Grizzly Bears"),
        (P1, LIB, "Goblin Guide"),
        (P1, LIB, "Forest"),
        (P1, LIB, "Forest"),
    ];
    cards.extend(copies(P0, BF, "Swamp", 6));
    let (mut table, ids) = Table::new(&cards);
    table.cast(ids[0]);
    table.resolve();
    if !matches!(table.waiting(), WaitingFor::Priority { .. }) {
        table.pick(&[ids[5]]);
        table.resolve();
    }
    assert_eq!(table.zones(&[ids[1], ids[5], ids[6]]), [GY, BF, GY]);
    assert_eq!(table.runner.state().objects[&ids[5]].controller, P0);
}
