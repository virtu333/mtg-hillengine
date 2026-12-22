//! CR 104.3b + CR 104.3c: "You don't lose the game for having 0 or less life"
//! (Georgiou, Terran Emperor; Phyrexian Unlife; Lich) exempts its controller from
//! that one cause of loss. Drawing from an empty library, poison and an effect that
//! says the player loses still end the game. Platinum Angel's "You can't lose the
//! game" covers them all.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::types::identifiers::ObjectId;
use engine::types::mana::ManaCost;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;

const GEORGIOU: &str = "You don't lose the game for having 0 or less life.\nAt the beginning of your end step, you lose 3 life and draw a card. Then if your life total is 0 or less, create ten 1/1 red Officer creature tokens.";
const PLATINUM_ANGEL: &str =
    "Flying\nYou can't lose the game and your opponents can't win the game.";
const MINE_MINE_MINE: &str =
    "Players have no maximum hand size and don't lose the game for drawing from an empty library.";
const GRIMOIRE: &str =
    "You have no maximum hand size and don't lose the game for having 0 or less life.";

/// P0 controls a permanent with `text` and has a free spell with `spell` in hand.
/// Both libraries are empty.
fn board(text: &str, spell: &str) -> (GameRunner, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_creature_from_oracle(P0, "Test Source", 7, 7, text);
    let spell = scenario
        .add_spell_to_hand_from_oracle(P0, "Test Spell", false, spell)
        .with_mana_cost(ManaCost::zero())
        .id();
    (scenario.build(), spell)
}

fn has_lost(runner: &GameRunner, player: PlayerId) -> bool {
    runner.state().players[player.0 as usize].is_eliminated
}

#[test]
fn a_life_exemption_covers_zero_life() {
    for text in [GEORGIOU, GRIMOIRE, PLATINUM_ANGEL] {
        let (mut runner, spell) = board(text, "You lose 25 life.");
        runner.cast(spell).resolve();
        assert_eq!(runner.life(P0), -5, "the life loss resolved");
        assert!(
            !has_lost(&runner, P0),
            "P0 stays in at 0 or less life: {text}"
        );
    }
}

#[test]
fn a_life_exemption_does_not_cover_an_empty_library() {
    for text in [GEORGIOU, GRIMOIRE] {
        let (mut runner, spell) = board(text, "Draw a card.");
        runner.cast(spell).resolve();
        assert!(
            has_lost(&runner, P0),
            "P0 drew from an empty library: {text}"
        );
    }
    let (mut runner, spell) = board(PLATINUM_ANGEL, "Draw a card.");
    runner.cast(spell).resolve();
    assert!(!has_lost(&runner, P0), "Platinum Angel covers every cause");
}

/// Georgiou's own end step: at 2 life with no library left, the trigger takes P0 below
/// zero and the draw loses P0 the game.
#[test]
fn georgiou_end_step_draw_loses_with_no_library() {
    for (library, loses) in [(vec!["Swamp"], false), (vec![], true)] {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PostCombatMain);
        scenario.with_life(P0, 2);
        scenario.add_creature_from_oracle(P0, "Georgiou, Terran Emperor", 5, 5, GEORGIOU);
        scenario.with_library_top(P0, &library);
        scenario.with_library_top(P1, &["Island", "Island"]);
        let mut runner = scenario.build();
        runner.advance_to_end_step();
        runner.advance_until_stack_empty();
        assert_eq!(runner.life(P0), -1, "the end step trigger resolved");
        assert_eq!(has_lost(&runner, P0), loses, "library {library:?}");
    }
}

#[test]
fn a_life_exemption_does_not_cover_poison_or_a_stated_loss() {
    let (mut runner, spell) = board(GEORGIOU, "You get ten poison counters.");
    runner.cast(spell).resolve();
    assert!(has_lost(&runner, P0), "ten poison counters");

    let (mut runner, spell) = board(GEORGIOU, "Target player loses the game.");
    runner.cast(spell).target_player(P0).resolve();
    assert!(has_lost(&runner, P0), "an effect said P0 loses");
}

/// CR 104.3c: Mine, Mine, Mine! exempts every player from the empty library alone.
#[test]
fn a_library_exemption_covers_each_player_and_not_life() {
    let (mut runner, spell) = board(MINE_MINE_MINE, "Each player draws a card.");
    runner.cast(spell).resolve();
    assert!(!has_lost(&runner, P0) && !has_lost(&runner, P1));

    let (mut runner, spell) = board(MINE_MINE_MINE, "You lose 25 life.");
    runner.cast(spell).resolve();
    assert!(has_lost(&runner, P0), "0 or less life still loses");
}

#[test]
fn the_exemption_is_its_controllers_alone() {
    let (mut runner, spell) = board(GEORGIOU, "Target player loses 25 life.");
    runner.cast(spell).target_player(P1).resolve();
    assert!(has_lost(&runner, P1));
    assert!(!has_lost(&runner, P0));
}

/// CR 704.5b: only a draw attempt since the last state-based check counts. One a player
/// was exempt from doesn't make them lose when the exemption leaves.
#[test]
fn an_exempted_empty_draw_is_not_held_against_the_player_later() {
    for text in [MINE_MINE_MINE, PLATINUM_ANGEL] {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        let source = scenario
            .add_creature_from_oracle(P0, "Test Source", 7, 7, text)
            .id();
        let mut spell = |oracle: &str| {
            scenario
                .add_spell_to_hand_from_oracle(P0, "Test Spell", false, oracle)
                .with_mana_cost(ManaCost::zero())
                .id()
        };
        let draw = spell("Draw a card.");
        let removal = spell("Destroy target creature.");
        let second_draw = spell("Draw a card.");
        let mut runner = scenario.build();
        runner.cast(draw).resolve();
        runner.cast(removal).target_object(source).resolve();
        assert!(!has_lost(&runner, P0), "the exempted draw is spent: {text}");
        runner.cast(second_draw).resolve();
        assert!(has_lost(&runner, P0), "a new empty draw still loses: {text}");
    }
}
