//! mtg-hillengine fork: decision logs of games this engine runs in the browser
//! (games against the bot), in the format the game server writes for games
//! between teammates (`decision-record`).
//!
//! The client starts a recording when a bot game begins
//! ([`start_decision_recording`]), drains the finished lines after each step
//! ([`take_decision_lines`]) to keep them across a reload, and uploads the
//! whole log once the match is over ([`decision_recording_ended`]). Every
//! action applied to the installed game — the player's and the bot's — goes
//! through [`begin`] before it is applied and [`record`] after, from the
//! three submit paths in `lib.rs`.

use std::cell::RefCell;

use decision_record::{Accepted, Decider, Host, LogInfo, Recorder};
use engine::types::actions::GameAction;
use engine::types::game_state::GameState;
use engine::types::player::PlayerId;
use engine::types::replay::RecordedActionKind;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use wasm_bindgen::prelude::*;

thread_local! {
    static RECORDER: RefCell<Option<Recorder>> = const { RefCell::new(None) };
    /// SHA-256 of the installed card data, for the log header.
    static CARD_DATA_SHA256: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    }
}

/// SHA-256 (lowercase hex) of card data about to be installed.
pub(crate) fn card_data_sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Name the card data now installed, by [`card_data_sha256`].
pub(crate) fn note_card_data(sha256: String) {
    CARD_DATA_SHA256.with(|cell| *cell.borrow_mut() = Some(sha256));
}

fn with_recorder(f: impl FnOnce(&mut Recorder)) {
    RECORDER.with(|cell| {
        if let Some(recorder) = cell.borrow_mut().as_mut() {
            f(recorder);
        }
    });
}

/// Before an action is applied to the installed game.
pub(crate) fn begin(state: &GameState) {
    with_recorder(|recorder| recorder.begin(state, now_ms()));
}

/// How an applied action is replayed.
pub(crate) enum Applied {
    /// Through `submit_action`.
    Submitted,
    /// Through the interaction path, answering for `semantic_owner`.
    Interaction { semantic_owner: PlayerId },
    /// The AI's verified stack pass (`AiProposalApplication::AppliedStackPass`).
    VerifiedAiPass { semantic_owner: PlayerId },
}

/// After an action [`begin`] was called for was applied: its line, and the
/// `end` line when it finished the match.
pub(crate) fn record(actor: PlayerId, action: &GameAction, applied: Applied, state: &GameState) {
    with_recorder(|recorder| {
        let kind = match applied {
            Applied::Submitted => RecordedActionKind::Submitted,
            Applied::Interaction { semantic_owner } => {
                recorder.interaction_kind(Some(semantic_owner), action)
            }
            Applied::VerifiedAiPass { semantic_owner } => {
                RecordedActionKind::VerifiedAiPriorityPass { semantic_owner }
            }
        };
        let now = now_ms();
        recorder.record(
            Accepted {
                actor,
                action,
                kind,
                state_after: state,
            },
            now,
        );
        recorder.finish_if_over(state, now);
    });
}

/// A concession (the next action snapshots), and the `end` line when it
/// finished the match.
pub(crate) fn concede(actor: PlayerId, state: &GameState) {
    with_recorder(|recorder| recorder.concede(state, actor, now_ms()));
}

/// The key of a saved undo position: a hash of its bytes, which the client
/// hands back unchanged when it undoes to it.
fn checkpoint_key(json: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    json.hash(&mut hasher);
    hasher.finish()
}

/// An undo position was saved.
pub(crate) fn checkpoint(json: &str) {
    with_recorder(|recorder| recorder.checkpoint(checkpoint_key(json)));
}

/// An undo in a game against the bot back to the saved position `json`: the
/// person took back everything recorded after it (their seat is the requester).
pub(crate) fn undo_to(json: &str) {
    with_recorder(|recorder| {
        let requester = recorder.info().seats.iter().position(Decider::is_human);
        recorder.undo_to(checkpoint_key(json), requester, now_ms());
    });
}

/// The game was changed by hand (debug tools).
pub(crate) fn edited() {
    with_recorder(|recorder| recorder.note_edit(now_ms()));
}

/// The game moved outside any recorded action (a physical contest): the next
/// action writes a snapshot, and the `end` line is written if the match ended.
pub(crate) fn changed_outside_play(state: &GameState) {
    with_recorder(|recorder| {
        recorder.invalidate();
        recorder.finish_if_over(state, now_ms());
    });
}

/// A different game was installed: the recording ends, untaken lines dropped.
pub(crate) fn stop() {
    RECORDER.with(|cell| *cell.borrow_mut() = None);
}

/// One seat as the client describes it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeatOptions {
    /// The seat's display name (the bot's is "Bot").
    name: String,
    /// The bot's difficulty label; absent for a person.
    bot: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordingOptions {
    /// The client's id for this game.
    game: String,
    /// The client build (git commit in team images).
    build: Option<String>,
    seats: Vec<SeatOptions>,
    /// Continue a log whose earlier lines were already taken (after a reload).
    #[serde(default)]
    resumed: bool,
    /// The earlier part of a resumed log was edited by hand.
    #[serde(default)]
    edited: bool,
}

fn start(options: RecordingOptions) {
    let seats = options
        .seats
        .iter()
        .map(|seat| match &seat.bot {
            Some(settings) => Decider::Bot {
                settings: settings.clone(),
            },
            None => Decider::Human,
        })
        .collect();
    let names = options.seats.into_iter().map(|seat| seat.name).collect();
    let info = LogInfo {
        game: options.game,
        build: options.build,
        host: Host::Browser,
        seats,
        card_data_sha256: CARD_DATA_SHA256.with(|cell| cell.borrow().clone()),
    };
    let mut recorder = Recorder::new(info, names, options.resumed);
    if options.edited {
        recorder.carry_edit();
    }
    RECORDER.with(|cell| *cell.borrow_mut() = Some(recorder));
}

/// Start recording the installed game's decisions. `options`:
/// `{ game, build?, seats: [{ name, bot? }], resumed? }`, seats in seat order,
/// `bot` set to the bot's difficulty label for a bot seat. Replaces any
/// recording in progress.
#[wasm_bindgen]
pub fn start_decision_recording(options: JsValue) -> Result<(), JsValue> {
    let options: RecordingOptions = serde_wasm_bindgen::from_value(options)
        .map_err(|error| JsValue::from_str(&format!("bad recording options: {error}")))?;
    start(options);
    Ok(())
}

/// The log lines written since the last call, each ending in a newline
/// (empty when there are none or nothing is recording).
#[wasm_bindgen]
pub fn take_decision_lines() -> String {
    RECORDER.with(|cell| {
        cell.borrow_mut()
            .as_mut()
            .map(|recorder| {
                recorder
                    .drain()
                    .into_iter()
                    .map(|line| line + "\n")
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// Whether the recording has its `end` line (the match is over).
#[wasm_bindgen]
pub fn decision_recording_ended() -> bool {
    RECORDER.with(|cell| cell.borrow().as_ref().is_some_and(Recorder::is_ended))
}

/// Whether the recording in progress was edited by hand (debug tools) at
/// any point, so a resumed log can carry it on.
#[wasm_bindgen]
pub fn decision_recording_edited() -> bool {
    RECORDER.with(|cell| cell.borrow().as_ref().is_some_and(Recorder::is_edited))
}

/// The game id of the recording in progress, if any.
#[wasm_bindgen]
pub fn decision_recording_game() -> Option<String> {
    RECORDER.with(|cell| cell.borrow().as_ref().map(|r| r.info().game.clone()))
}

/// Whether a recording is in progress (it stops when another game is
/// installed, a saved one included).
#[wasm_bindgen]
pub fn decision_recording_active() -> bool {
    RECORDER.with(|cell| cell.borrow().is_some())
}

/// Stop recording. Lines not yet taken are dropped.
#[wasm_bindgen]
pub fn stop_decision_recording() {
    stop();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use engine::ai_support::AiDecisionContract;
    use engine::database::CardDatabase;
    use engine::game::deck_loading::{DeckList, PlayerDeckList};
    use engine::types::match_config::{MatchConfig, MatchPhase, MatchType};
    use phase_ai::config::AiDifficulty;
    use rand::SeedableRng;
    use rand_chacha::ChaCha20Rng;
    use serde_json::Value;
    use server_core::decision_log::{export_decisions, ExportOptions};

    use super::*;
    use crate::{
        ai_semantic_owner, ai_session_for, capture_local_checkpoint_inner, clear_game_state,
        concede_local_match_inner, initialize_game_inner, install_card_database,
        issue_ai_proposal_token, labeled_ai_config, set_multiplayer_mode, submit_action_inner,
        submit_ai_action_proposal_inner, undo_to_checkpoint_inner, with_installed_state,
        with_installed_state_mut, AiProposalSubmission, InitSessionKind, LocalCheckpointCapture,
        SubmittedAction, UndoOutcome,
    };

    const BOT: &str = "Medium";

    fn red_deck() -> PlayerDeckList {
        let mut main_deck = vec!["Mountain".to_string(); 44];
        for card in ["Goblin Guide", "Hill Giant", "Lightning Bolt", "Shock"] {
            main_deck.extend(std::iter::repeat_n(card.to_string(), 4));
        }
        PlayerDeckList {
            main_deck,
            sideboard: vec!["Mountain".to_string(); 15],
            ..Default::default()
        }
    }

    /// The decision in front of `seat` now, as the AI would take it.
    fn ai_choice(
        seat: PlayerId,
        rng: &mut ChaCha20Rng,
    ) -> Option<(AiDecisionContract, GameAction)> {
        with_installed_state_mut(|state| {
            engine::game::layers::flush_layers(state);
            let owner = ai_semantic_owner(state, seat)?;
            let contract = AiDecisionContract::issue(state, owner);
            let config = labeled_ai_config(BOT, AiDifficulty::from_label(BOT), 2);
            let session = ai_session_for(state);
            let action = phase_ai::search::choose_action_with_issued_contract(
                state, &config, rng, &session, &contract,
            )?;
            Some((contract, action))
        })
        .expect("a game is installed")
    }

    /// Seat 0 plays as the client submits a person's actions (`submit_action`),
    /// seat 1 as it submits the bot's (`submit_ai_action_proposal`), each
    /// choosing with the AI, until the match is over or `steps` run out.
    fn play(steps: usize, rng: &mut ChaCha20Rng) -> usize {
        let mut applied = 0;
        for _ in 0..steps {
            let over = with_installed_state(|state| state.match_phase == MatchPhase::Completed)
                .expect("a game is installed");
            if over {
                break;
            }
            let Some((seat, (contract, action))) = (0..2)
                .map(PlayerId)
                .find_map(|seat| ai_choice(seat, rng).map(|choice| (seat, choice)))
            else {
                break;
            };
            let actor = contract.authorized_actor;
            let ok = if seat == PlayerId(0) {
                matches!(
                    submit_action_inner(actor, action),
                    Ok(SubmittedAction::Applied { .. })
                )
            } else {
                let token = issue_ai_proposal_token(contract).expect("no takeback vote");
                matches!(
                    submit_ai_action_proposal_inner(&token, actor, action),
                    AiProposalSubmission::Applied { .. }
                )
            };
            assert!(ok, "the chosen action applies");
            applied += 1;
        }
        applied
    }

    fn lines(text: &str) -> Vec<Value> {
        text.lines()
            .map(|line| serde_json::from_str(line).expect("each line is JSON"))
            .collect()
    }

    /// A best-of-three against the bot, recorded the way the browser records
    /// it, replays through the server's exporter with no desync: every
    /// decision of both seats, the bot's verified stack passes and the person's
    /// owned passes included, and a reload in the middle.
    #[test]
    fn a_recorded_bot_game_replays_through_the_exporter() {
        clear_game_state();
        set_multiplayer_mode(false);
        let card_data = engine::database::integration_fixture::json()
            .expect("the integration fixture is present")
            .into_bytes();
        let card_data_sha256 = format!("{:x}", Sha256::digest(&card_data));
        install_card_database(card_data.clone()).expect("the fixture loads");
        initialize_game_inner(
            Some(Ok(DeckList {
                player: red_deck(),
                opponent: red_deck(),
                ai_difficulties: vec![BOT.to_string()],
                ..Default::default()
            })),
            7,
            Some(Ok(serde_json::to_value(
                engine::types::format::FormatConfig::modern(),
            )
            .unwrap())),
            MatchConfig {
                match_type: MatchType::Bo3,
                ..MatchConfig::default()
            },
            2,
            Some(0),
            None,
            None,
            InitSessionKind::Local,
        )
        .expect("the game starts");
        let options = |resumed, edited| RecordingOptions {
            game: "local-game-1".to_string(),
            build: Some("abc123".to_string()),
            seats: vec![
                SeatOptions {
                    name: "Sam".to_string(),
                    bot: None,
                },
                SeatOptions {
                    name: "Bot".to_string(),
                    bot: Some(BOT.to_string()),
                },
            ],
            resumed,
            edited,
        };
        start(options(false, false));

        let mut rng = ChaCha20Rng::seed_from_u64(11);
        let mut acts = play(150, &mut rng);
        // The player takes back plays: undo four actions and then two more,
        // the second undo going back past the first checkpoint's position.
        let checkpoint = || {
            let LocalCheckpointCapture::Captured { context, json } =
                capture_local_checkpoint_inner(None).expect("a checkpoint")
            else {
                panic!("the checkpoint is current");
            };
            (json, context.scope.expect("a scope"))
        };
        let undo = |(json, scope): &(String, String)| {
            assert!(matches!(
                undo_to_checkpoint_inner(json, scope),
                Ok(UndoOutcome::Restored)
            ));
        };
        let first = checkpoint();
        acts += play(4, &mut rng);
        let second = checkpoint();
        acts += play(2, &mut rng);
        undo(&second);
        undo(&first);
        // The player fixes the board by hand (debug tools).
        edited();
        let mut text = take_decision_lines();
        // A reload: the page drops the recorder and starts it again, resumed,
        // and tells it the earlier part was edited.
        let was_edited = decision_recording_edited();
        assert!(was_edited);
        start(options(true, was_edited));
        acts += play(4000, &mut rng);
        if !decision_recording_ended() {
            with_installed_state(|_| ()).unwrap();
            assert!(matches!(
                concede_local_match_inner(PlayerId(0)),
                Ok(SubmittedAction::Applied { .. })
            ));
        }
        assert!(decision_recording_ended(), "the match is over");
        text.push_str(&take_decision_lines());
        stop_decision_recording();
        clear_game_state();

        let log = lines(&text);
        let header = &log[0];
        assert_eq!(header["t"], "start");
        assert_eq!(header["v"], decision_record::DECISION_LOG_VERSION);
        assert_eq!(header["host"], "browser");
        assert_eq!(header["build"], "abc123");
        assert_eq!(header["match"], "bo3");
        assert_eq!(header["seats"][0]["decider"], "human");
        assert_eq!(header["seats"][1]["decider"], "bot");
        assert_eq!(header["seats"][1]["settings"], BOT);
        assert_eq!(header["cardData"]["sha256"], card_data_sha256.as_str());
        assert_eq!(log.iter().filter(|l| l["t"] == "start").count(), 1);
        let end = log.last().unwrap();
        assert_eq!(end["t"], "end");
        assert!(end["recordId"]
            .as_str()
            .unwrap()
            .starts_with("local-game-1-"));
        assert_eq!(end["seats"][1]["player"], "Bot");
        assert_eq!(end["sandbox"], true, "the edit before the reload is kept");
        assert_eq!(log.iter().filter(|l| l["t"] == "edit").count(), 1);
        let recorded = log.iter().filter(|l| l["t"] == "act").count();
        assert_eq!(recorded, acts, "every applied action has a line");
        assert!(
            log.iter()
                .any(|l| l["kind"]["type"] == "VerifiedAiPriorityPass"),
            "the bot's stack passes are recorded as such"
        );
        assert!(
            log.iter().any(|l| l["kind"]["type"] == "OwnedPriorityPass"),
            "owned passes are recorded as such"
        );
        let undos: Vec<&Value> = log.iter().filter(|l| l["t"] == "takeback").collect();
        assert_eq!(undos.len(), 2);
        assert!(
            undos.iter().all(|l| l["requester"] == 0),
            "the person took them back"
        );
        assert_eq!(undos[0]["undone"], 2);
        assert_eq!(
            undos[1]["undone"], 4,
            "the earlier undo's actions are not counted twice"
        );

        let db = Arc::new(CardDatabase::from_export_bytes(card_data).unwrap());
        let mut rows = Vec::new();
        let summary = export_decisions(
            text.as_bytes(),
            &db,
            ExportOptions {
                no_view: true,
                no_legal: true,
            },
            &mut rows,
        )
        .expect("the log exports");
        assert_eq!(summary.desynced, 0, "replay matches the live game");
        assert_eq!(summary.decisions, recorded);
        let rows = lines(std::str::from_utf8(&rows).unwrap());
        assert!(rows
            .iter()
            .all(|row| row["by"] == if row["actor"] == 0 { "human" } else { "bot" }));
        assert_eq!(
            rows.iter().filter(|row| row["takenBack"] == true).count(),
            6,
            "exactly the six undone actions are flagged"
        );
    }
}
