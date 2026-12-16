//! mtg-hillengine fork: which player is part way through putting a spell or
//! activated ability on the stack that they chose to start while holding
//! priority.
//!
//! The team's games show the other players such a play only once it is on the
//! stack (a design call for the team's games, 2026-12-15: a player can lay a
//! cast out and back out of it unseen, as at a real table). The server keeps
//! what the others are shown; this is the rules half of that, so the server
//! never has to read the casting prompts itself.

use crate::types::game_state::GameState;
use crate::types::player::PlayerId;

/// The player announcing a spell (CR 601.2a-h) or an activated ability
/// (CR 602.2a-b) they started from priority: from the first choice about how to
/// make the play (`chooses_play_before_announcement`) until it is on the stack
/// or withdrawn. `None` when no such play is under way, including a cast offered
/// by a resolving spell or ability, which happens inside that resolution, and
/// a standalone mana ability or special action, which are not announcements.
pub fn announcing_player(state: &GameState) -> Option<PlayerId> {
    if state.resolving_stack_entry.is_some() {
        return None;
    }
    if let Some(announcer) = state.announcement_in_flight_recipient() {
        return Some(announcer);
    }
    if state.waiting_for.chooses_play_before_announcement() {
        return state.waiting_for.acting_player();
    }
    None
}
