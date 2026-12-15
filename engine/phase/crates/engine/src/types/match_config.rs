use serde::{Deserialize, Serialize};

use super::game_state::LoopDetectionMode;
use super::player::PlayerId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MatchType {
    #[default]
    Bo1,
    Bo3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MatchPhase {
    #[default]
    InGame,
    BetweenGames,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MatchConfig {
    pub match_type: MatchType,
    /// CR 732.2a: combo (infinite-loop) detector opt-in for this match. Chosen at
    /// match creation, immutable during play, whole-table by construction. Projected
    /// onto `GameState::loop_detection` by [`GameState::set_match_config`]. Default
    /// `Off` = exact pre-detector behavior (opt-in invariant, issue #4603).
    ///
    /// Available at every player count (infinite loops are a multiplayer/Commander
    /// staple); unlike `match_type` (Bo3 is inherently 2-player), this carries through
    /// for 3- and 4-player tables. CR 732.5 (no player can be forced to break a loop)
    /// is player-count-agnostic.
    ///
    /// `skip_serializing_if` keeps existing serialized `MatchConfig` bytes unchanged
    /// when the detector is `Off` (mirrors the `unbounded_resources` elision).
    #[serde(default, skip_serializing_if = "LoopDetectionMode::is_off")]
    pub loop_detection: LoopDetectionMode,
    /// Team play (mtg-hillengine fork): how much help the table gives both
    /// players in this match. Chosen by the host at creation, the same for
    /// every seat and every game. It implements no game rule: the engine only
    /// reads it to refuse takebacks in a rehearsal (see `game::takeback`).
    /// Elided at the default, so existing serialized configs are unchanged.
    #[serde(default, skip_serializing_if = "AssistMode::is_practice")]
    pub assist: AssistMode,
    /// Team play (mtg-hillengine fork): whether the players see each other's
    /// lists registered for the match. Chosen by the host at creation, the
    /// same for every seat and every game. Elided at the `Closed` default, so
    /// existing serialized configs (and upstream behavior) are unchanged.
    #[serde(default, skip_serializing_if = "Decklists::is_closed")]
    pub decklists: Decklists,
}

/// Whether the players of a match may see each other's registered lists.
///
/// MTR 2.4 + CR 100.4: under `Open`, each player may see the main deck and
/// sideboard the other registered for the match (game 1's lists), as at an
/// open-decklist event. Never the lists a player boarded into after game 1:
/// those stay private (`visibility.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Decklists {
    /// Each player sees only their own list, as at most tournaments.
    #[default]
    Closed,
    /// Each player may see the other's registered list.
    Open,
}

impl Decklists {
    /// Takes `&self` so it can serve as a serde `skip_serializing_if` predicate.
    pub fn is_closed(&self) -> bool {
        matches!(self, Decklists::Closed)
    }
}

/// What the table offers beyond the game's required information. Every mode
/// shows what the rules require (reveals, private looks); the modes differ in
/// memory aids, odds, takebacks and after-match review. The client reads the
/// mode to decide which aids to draw; the server records it with the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AssistMode {
    /// Tournament rehearsal: required information only, no takebacks.
    Rehearsal,
    /// Memory aids, odds and the hand-reading panel; takebacks allowed.
    #[default]
    Practice,
    /// Practice plus branching and full-information comparison after the match.
    Review,
}

impl AssistMode {
    /// Takes `&self` so it can serve as a serde `skip_serializing_if` predicate.
    pub fn is_practice(&self) -> bool {
        matches!(self, AssistMode::Practice)
    }

    /// Whether players may ask to take an action back.
    pub fn allows_takebacks(self) -> bool {
        !matches!(self, AssistMode::Rehearsal)
    }

    /// The mode's name in workspace records ("rehearsal", "practice", "review").
    pub fn workspace_name(self) -> &'static str {
        match self {
            AssistMode::Rehearsal => "rehearsal",
            AssistMode::Practice => "practice",
            AssistMode::Review => "review",
        }
    }
}

/// One finished game of a match, recorded by
/// `match_flow::handle_game_over_transition` when the game ends. Match-level
/// bookkeeping for reporting (who was on the play, who won, how long it ran);
/// it implements no game rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchGameResult {
    /// The game's number within the match, from 1.
    pub game_number: u8,
    /// CR 103.1: the player who took the first turn.
    pub starting_player: PlayerId,
    /// `None` for a drawn game (CR 104.4a).
    pub winner: Option<PlayerId>,
    /// Game turns taken (CR 500.1), counting every player's turns.
    pub turns: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MatchScore {
    pub p0_wins: u8,
    pub p1_wins: u8,
    pub draws: u8,
}

/// Server-authorized causes for ending an unfinished best-of-three match.
///
/// This is deliberately separate from [`crate::types::actions::GameAction::Concede`]:
/// that public action is a current-game concession under CR 104.3a, whereas a
/// match forfeit is admitted only by an authenticated transport boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MatchForfeitCause {
    MatchConcede,
    HostKick,
    DisconnectedForfeit,
}

/// Immutable result of a trusted match-level forfeit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchForfeitResult {
    pub winner: PlayerId,
    pub forfeiting_player: PlayerId,
    pub cause: MatchForfeitCause,
    /// True when the match was forfeited between games (during sideboarding or
    /// the play/draw choice), so no game was in progress to lose.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub between_games: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeckCardCount {
    pub name: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BetweenGamesPrompt {
    pub game_number: u8,
    pub score: MatchScore,
    pub player: PlayerId,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CR 732.2a opt-in byte-stability: a default `MatchConfig` (detector Off) serializes
    /// WITHOUT a `loop_detection` key, so existing serialized configs are byte-unchanged;
    /// a pre-feature config (only `match_type`) deserializes with the detector Off; and an
    /// opted-in config round-trips. This is the #4603 opt-in invariant at the wire layer.
    ///
    /// REVERT-FAIL: drop `skip_serializing_if` ⇒ the `is_none()` assertion flips (the key
    /// is emitted); drop `#[serde(default)]` ⇒ the pre-feature deserialize errors.
    #[test]
    fn match_config_loop_detection_serde_byte_stable() {
        // Default (Off) elides the key — byte-identical to pre-feature configs.
        let json = serde_json::to_value(MatchConfig::default()).expect("serialize default");
        assert!(
            json.get("loop_detection").is_none(),
            "default MatchConfig must elide loop_detection (existing wire bytes unchanged): {json}"
        );

        // A pre-feature config (no loop_detection key) loads with the detector Off.
        let restored: MatchConfig = serde_json::from_str(r#"{"match_type":"Bo3"}"#)
            .expect("deserialize pre-feature config");
        assert_eq!(restored.match_type, MatchType::Bo3);
        assert_eq!(restored.loop_detection, LoopDetectionMode::Off);

        // An opted-in config round-trips and DOES emit the key.
        let on = MatchConfig {
            match_type: MatchType::Bo1,
            loop_detection: LoopDetectionMode::Interactive,
            ..MatchConfig::default()
        };
        let on_json = serde_json::to_value(on).expect("serialize Interactive");
        assert!(
            on_json.get("loop_detection").is_some(),
            "an opted-in config must serialize the loop_detection key: {on_json}"
        );
        let round: MatchConfig = serde_json::from_value(on_json).expect("deserialize Interactive");
        assert_eq!(round.loop_detection, LoopDetectionMode::Interactive);
    }

    /// CR 732.2a: a legacy `On` loads as `Interactive` and re-serializes as `Interactive`.
    #[test]
    fn a_legacy_on_loop_detection_loads_as_interactive() {
        let decode = |mode: &str| {
            serde_json::from_str::<MatchConfig>(&format!(
                r#"{{"match_type":"Bo1","loop_detection":{{"type":"{mode}"}}}}"#
            ))
        };
        assert_eq!(
            decode("Interactive").unwrap().loop_detection,
            LoopDetectionMode::Interactive
        );
        assert!(decode("Bogus").is_err());
        let legacy = decode("On").expect("a legacy On must still load");
        assert_eq!(legacy.loop_detection, LoopDetectionMode::Interactive);
        assert_eq!(
            serde_json::to_value(legacy).unwrap()["loop_detection"]["type"],
            "Interactive"
        );
    }

    /// A default config has no `assist` key (existing bytes unchanged), a
    /// config without it loads as Practice, and a rehearsal round-trips.
    #[test]
    fn assist_mode_defaults_to_practice_and_round_trips() {
        let json = serde_json::to_value(MatchConfig::default()).unwrap();
        assert!(json.get("assist").is_none(), "{json}");
        let old: MatchConfig = serde_json::from_str(r#"{"match_type":"Bo3"}"#).unwrap();
        assert_eq!(old.assist, AssistMode::Practice);
        let rehearsal = MatchConfig {
            assist: AssistMode::Rehearsal,
            ..MatchConfig::default()
        };
        let wire = serde_json::to_value(rehearsal).unwrap();
        assert_eq!(wire["assist"], "Rehearsal");
        let back: MatchConfig = serde_json::from_value(wire).unwrap();
        assert_eq!(back, rehearsal);
        assert!(!AssistMode::Rehearsal.allows_takebacks());
        assert!(AssistMode::Review.allows_takebacks());
    }
}
