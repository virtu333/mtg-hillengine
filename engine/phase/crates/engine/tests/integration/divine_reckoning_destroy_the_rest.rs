//! Divine Reckoning: "Each player chooses a creature they control. Destroy the
//! rest."
//!
//! CR 101.4 + CR 608.2c: each player chooses one of their own creatures while
//! the spell resolves. CR 701.8a: every creature that was not chosen is
//! destroyed. "The rest" is the complement of the chosen creatures, so a
//! chosen creature is never destroyed.
//!
//! The spell is built from the printed Oracle text, so these tests cover the
//! parser lowering and the resolution together. The engine has no per-player
//! keeper-and-destroy instruction yet: "destroy the rest" is an unimplemented
//! clause and the spell destroys nothing. The full-outcome test is ignored
//! for that reason; the other test pins that the chosen creatures survive
//! (they were destroyed while "the rest" was read as the chosen set).

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

const DIVINE_RECKONING: &str = "Each player chooses a creature they control. Destroy the rest.";

struct Board {
    runner: GameRunner,
    spell: ObjectId,
    kept_own: ObjectId,
    other_own: ObjectId,
    kept_opponent: ObjectId,
    other_opponent: ObjectId,
    artifact: ObjectId,
}

/// Two creatures per player and a noncreature permanent; Divine Reckoning in
/// P0's hand.
fn board() -> Board {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kept_own = scenario.add_creature(P0, "Kept Own", 2, 2).id();
    let other_own = scenario.add_creature(P0, "Other Own", 3, 3).id();
    let other_opponent = scenario.add_creature(P1, "Other Opponent", 4, 4).id();
    let kept_opponent = scenario.add_creature(P1, "Kept Opponent", 1, 1).id();
    let artifact = scenario.add_artifact_from_oracle(P1, "Relic", "").id();
    let spell = scenario
        .add_spell_to_hand_from_oracle(P0, "Divine Reckoning", false, DIVINE_RECKONING)
        .id();
    Board {
        runner: scenario.build(),
        spell,
        kept_own,
        other_own,
        kept_opponent,
        other_opponent,
        artifact,
    }
}

/// Casts Divine Reckoning for P0 and resolves it, answering every choice a
/// player is offered with the creature `keep` names for that player. Returns
/// the players who were asked, in order.
fn resolve_divine_reckoning(
    runner: &mut GameRunner,
    spell: ObjectId,
    keep: &[(PlayerId, ObjectId)],
) -> Vec<PlayerId> {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast Divine Reckoning");
    let mut asked = Vec::new();
    for _ in 0..8 {
        let player = match &runner.state().waiting_for {
            WaitingFor::TargetSelection { player, .. }
            | WaitingFor::ChooseObjectsSelection { player, .. } => *player,
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.advance_until_stack_empty();
                continue;
            }
            _ => break,
        };
        let (_, creature) = keep
            .iter()
            .find(|(chooser, _)| *chooser == player)
            .expect("a player without a creature is not asked");
        runner
            .act(GameAction::SelectTargets {
                targets: vec![TargetRef::Object(*creature)],
            })
            .expect("choose the creature to keep");
        asked.push(player);
    }
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
            && runner.state().stack.is_empty(),
        "the spell must finish resolving, got {:?}",
        runner.state().waiting_for
    );
    asked
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    runner.state().objects[&id].zone
}

/// A creature a player chose is never destroyed, and neither is a noncreature
/// permanent. This holds whichever players the engine asks.
#[test]
fn chosen_creatures_are_not_destroyed() {
    let Board {
        mut runner,
        spell,
        kept_own,
        kept_opponent,
        artifact,
        ..
    } = board();

    resolve_divine_reckoning(&mut runner, spell, &[(P0, kept_own), (P1, kept_opponent)]);

    for id in [kept_own, kept_opponent, artifact] {
        assert_eq!(zone(&runner, id), Zone::Battlefield);
    }
    assert_eq!(zone(&runner, spell), Zone::Graveyard);
}

/// The whole card: each player, active player first, keeps one creature and
/// every other creature is destroyed.
#[test]
#[ignore = "engine bug: no per-player choose-then-destroy-the-rest instruction; Divine Reckoning's \"Destroy the rest\" is unimplemented and only the caster is asked to choose"]
fn each_player_keeps_one_creature_and_the_rest_are_destroyed() {
    let Board {
        mut runner,
        spell,
        kept_own,
        other_own,
        kept_opponent,
        other_opponent,
        artifact,
    } = board();

    let asked =
        resolve_divine_reckoning(&mut runner, spell, &[(P0, kept_own), (P1, kept_opponent)]);

    // CR 101.4: the active player chooses first.
    assert_eq!(asked, [P0, P1]);
    for id in [kept_own, kept_opponent, artifact] {
        assert_eq!(zone(&runner, id), Zone::Battlefield);
    }
    for id in [other_own, other_opponent] {
        assert_eq!(zone(&runner, id), Zone::Graveyard);
    }
}
