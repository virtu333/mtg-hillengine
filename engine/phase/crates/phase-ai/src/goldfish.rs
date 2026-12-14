//! A goldfish seat: an opponent that does nothing, so a player can practise
//! sequencing a deck on its own.
//!
//! It keeps its opening hand, passes every time it gets priority (so it never
//! plays a land or casts a spell), declares no attackers and no blockers, and
//! turns down every optional offer (a "may" ability, a companion, a free or
//! alternative cast, an "unless pays" cost). Any other prompt it owes
//! (discarding to hand size, a forced choice from the player's own spells) is
//! left to the caller, which answers it with the ordinary AI.

use engine::ai_support::AiDecisionContract;
use engine::types::actions::{CastChoice, GameAction, MulliganChoice};
use engine::types::game_state::{
    CompanionDeclaration, GameState, MulliganDecisionPhase, WaitingFor,
};

/// Label the client sends as an AI seat's difficulty to get a goldfish seat.
pub const GOLDFISH_LABEL: &str = "goldfish";

/// Whether a difficulty label names the goldfish seat.
pub fn is_goldfish_label(label: &str) -> bool {
    label.trim().eq_ignore_ascii_case(GOLDFISH_LABEL)
}

/// The passive answer to the prompt `contract` was issued for, if it is one of
/// the prompts a goldfish answers itself and the engine accepts that answer.
pub fn goldfish_action(state: &GameState, contract: &AiDecisionContract) -> Option<GameAction> {
    let owner = contract.semantic_owner;
    let action = match &state.waiting_for {
        WaitingFor::Priority { player } if *player == owner => GameAction::PassPriority,
        WaitingFor::DeclareAttackers { player, .. } if *player == owner => {
            GameAction::DeclareAttackers {
                attacks: Vec::new(),
                bands: Vec::new(),
            }
        }
        WaitingFor::DeclareBlockers { player, .. } if *player == owner => {
            GameAction::DeclareBlockers {
                assignments: Vec::new(),
            }
        }
        WaitingFor::MulliganDecision { pending, .. } => {
            let entry = pending.iter().find(|entry| entry.player == owner)?;
            if !matches!(entry.phase, MulliganDecisionPhase::Declare) {
                return None;
            }
            GameAction::MulliganDecision {
                choice: MulliganChoice::Keep,
            }
        }
        _ if state.waiting_for.acting_players().contains(&owner) => {
            return contract
                .candidates
                .iter()
                .map(|candidate| &candidate.action)
                .find(|action| declines_an_offer(action))
                .cloned();
        }
        _ => return None,
    };
    contract.contains_action(state, &action).then_some(action)
}

/// Whether `action` turns down something optional the seat was offered.
fn declines_an_offer(action: &GameAction) -> bool {
    matches!(
        action,
        GameAction::DecideOptionalEffect { accept: false }
            | GameAction::PayUnlessCost { pay: false }
            | GameAction::RespondToSpliceOffer { card: None }
            | GameAction::DeclareCompanion {
                choice: CompanionDeclaration::Decline
            }
            | GameAction::DiscoverChoice {
                choice: CastChoice::Decline
            }
            | GameAction::GraveyardPaidCastChoice {
                choice: CastChoice::Decline
            }
            | GameAction::CascadeChoice {
                choice: CastChoice::Decline
            }
            | GameAction::RippleChoice {
                choice: CastChoice::Decline
            }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::types::player::PlayerId;

    #[test]
    fn label_matches_any_case() {
        assert!(is_goldfish_label("Goldfish"));
        assert!(is_goldfish_label(" goldfish "));
        assert!(!is_goldfish_label("VeryEasy"));
    }

    #[test]
    fn passes_priority() {
        let mut state = GameState::new_two_player(7);
        state.priority_player = PlayerId(1);
        state.waiting_for = WaitingFor::Priority {
            player: PlayerId(1),
        };
        let contract = AiDecisionContract::issue(&state, PlayerId(1));
        assert_eq!(
            goldfish_action(&state, &contract),
            Some(GameAction::PassPriority)
        );
    }

    #[test]
    fn turns_down_offers_only() {
        assert!(declines_an_offer(&GameAction::DecideOptionalEffect {
            accept: false
        }));
        assert!(declines_an_offer(&GameAction::CascadeChoice {
            choice: CastChoice::Decline
        }));
        assert!(!declines_an_offer(&GameAction::DecideOptionalEffect {
            accept: true
        }));
        assert!(!declines_an_offer(&GameAction::PassPriority));
    }

    #[test]
    fn leaves_other_seats_prompts_alone() {
        let mut state = GameState::new_two_player(7);
        state.waiting_for = WaitingFor::Priority {
            player: PlayerId(0),
        };
        let contract = AiDecisionContract::issue(&state, PlayerId(1));
        assert_eq!(goldfish_action(&state, &contract), None);
    }
}
