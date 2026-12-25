//! SCRATCH: remove before commit.
use engine::types::game_state::GameState;
use std::sync::atomic::{AtomicBool, Ordering};
pub static ON: AtomicBool = AtomicBool::new(false);
fn on() -> bool {
    ON.load(Ordering::Relaxed)
}
fn brief(state: &GameState) -> String {
    let wf = format!("{:?}", state.waiting_for);
    let wf: String = wf.chars().take(70).collect();
    let life: Vec<i32> = state.players.iter().map(|p| p.life).collect();
    let hands: Vec<usize> = state.players.iter().map(|p| p.hand.len()).collect();
    format!(
        "T{} {:?} stack={} bf={} life={:?} hands={:?} wf={}",
        state.turn_number,
        state.phase,
        state.stack.len(),
        state.battlefield.len(),
        life,
        hands,
        wf
    )
}
pub fn leaf(tag: &str, state: &GameState, v: f64) {
    if on() {
        eprintln!("        {tag} {v:.2} | {}", brief(state));
    }
}
pub fn node(tag: &str, state: &GameState, depth: u32) {
    if on() {
        eprintln!("    {tag} d={depth} | {}", brief(state));
    }
}
pub fn note(tag: &str, v: f64) {
    if on() {
        eprintln!("      {tag} {v:.3}");
    }
}
pub fn root(rung: u32, action: &engine::types::actions::GameAction, sim: &GameState) {
    if on() {
        let a = format!("{action:?}");
        let a: String = a.chars().take(60).collect();
        eprintln!("  ROOT rung={rung} {a} | {}", brief(sim));
    }
}
