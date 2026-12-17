//! A one-turn phase stop (`PhaseStopScope::OnlyTurn`): a stop a player sets
//! from the step bar for the current turn alone, as MTGO's one-turn stops do.
//! It holds the player's empty-stack window in its step on that turn, whoever's
//! turn it is, and on no other turn. Read through
//! `auto_pass_recommended_for_viewer`, the authority the client asks, after the
//! stops arrive through the real `SetPhaseStops` action.
//!
//! CR 117.3a + CR 117.3d: the active player receives priority first, then the
//! next player once it passes; CR 513.1 names the end step.

use engine::ai_support;
use engine::game::engine::apply;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::types::actions::GameAction;
use engine::types::game_state::WaitingFor;
use engine::types::phase::{Phase, PhaseStop, PhaseStopScope};
use engine::types::PlayerId;

fn recommended(runner: &GameRunner, viewer: PlayerId) -> bool {
    let (actions, _, _) = ai_support::legal_actions_for_viewer(runner.state(), viewer);
    ai_support::auto_pass_recommended_for_viewer(runner.state(), viewer, &actions)
}

fn set_stops(runner: &mut GameRunner, seat: PlayerId, stops: Vec<PhaseStop>) {
    apply(
        runner.state_mut(),
        seat,
        GameAction::SetPhaseStops { stops },
    )
    .expect("a player may always set their stops");
}

fn only_turn(phase: Phase, turn_number: u32) -> PhaseStop {
    PhaseStop {
        phase,
        scope: PhaseStopScope::OnlyTurn { turn_number },
    }
}

/// P0's end step with P0 holding priority and nothing to cast: a window the
/// engine recommends passing unless a stop holds it.
fn end_step() -> GameRunner {
    let mut sc = GameScenario::new();
    sc.at_phase(Phase::End);
    let runner = sc.build();
    assert_eq!(
        runner.state().waiting_for,
        WaitingFor::Priority { player: P0 }
    );
    assert!(
        recommended(&runner, P0),
        "reach guard: no stop, nothing to cast"
    );
    runner
}

#[test]
fn a_one_turn_stop_holds_its_step_on_its_turn_only() {
    let mut runner = end_step();
    let turn = runner.state().turn_number;

    set_stops(&mut runner, P0, vec![only_turn(Phase::End, turn)]);
    assert!(runner.state().phase_stop_hit(P0));
    assert!(
        !recommended(&runner, P0),
        "the stop for this turn holds the window"
    );

    set_stops(&mut runner, P0, vec![only_turn(Phase::End, turn + 2)]);
    assert!(!runner.state().phase_stop_hit(P0));
    assert!(recommended(&runner, P0), "a stop for another turn does not");

    // Another step of this turn does not either.
    set_stops(&mut runner, P0, vec![only_turn(Phase::Upkeep, turn)]);
    assert!(recommended(&runner, P0));
}

/// The opponent's turn too: a one-turn stop is not limited to its owner's turns.
#[test]
fn a_one_turn_stop_holds_on_the_opponents_turn() {
    let mut runner = end_step();
    let turn = runner.state().turn_number;
    set_stops(&mut runner, P1, vec![only_turn(Phase::End, turn)]);

    // CR 117.3d: P0 passes, so P1 receives priority in P0's end step.
    apply(runner.state_mut(), P0, GameAction::PassPriority).expect("P0 passes");
    assert_eq!(
        runner.state().waiting_for,
        WaitingFor::Priority { player: P1 }
    );
    assert_eq!(runner.state().active_player, P0);
    assert!(runner.state().phase_stop_hit(P1));
    assert!(
        !recommended(&runner, P1),
        "P1's stop for this turn holds P0's end step"
    );
}
