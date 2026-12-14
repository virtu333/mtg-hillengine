//! CR 100.4 + MTR 2.4: sideboarding between games changes the deck a player
//! starts the next game with, not the deck they registered for the match. The
//! registration stays the game 1 list through every game, so "reset" before
//! game 3 goes back to it and a match record reports it.

use engine::game::deck_loading::{
    load_and_hydrate_decks, DeckEntry, DeckPayload, PlayerDeckPayload,
};
use engine::game::engine::start_game_with_starting_player;
use engine::game::scenario::GameRunner;
use engine::game::visibility::filter_state_for_viewer;
use engine::types::actions::GameAction;
use engine::types::card::CardFace;
use engine::types::card_type::{CardType, CoreType, Supertype};
use engine::types::format::FormatConfig;
use engine::types::game_state::{GameState, PlayerDeckPool, WaitingFor};
use engine::types::mana::ManaCost;
use engine::types::match_config::{DeckCardCount, MatchPhase, MatchType};
use engine::types::player::PlayerId;

use crate::support::install_synthetic_card_db;

fn basic(name: &str) -> CardFace {
    CardFace {
        name: name.to_string(),
        mana_cost: ManaCost::NoCost,
        card_type: CardType {
            supertypes: vec![Supertype::Basic],
            core_types: vec![CoreType::Land],
            subtypes: vec![name.to_string()],
        },
        ..Default::default()
    }
}

fn counts(pool: &[DeckEntry]) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = pool
        .iter()
        .map(|entry| (entry.card.name.clone(), entry.count))
        .collect();
    out.sort();
    out
}

fn pool(state: &GameState, player: PlayerId) -> &PlayerDeckPool {
    state
        .deck_pools
        .iter()
        .find(|p| p.player == player)
        .unwrap()
}

fn submit(runner: &mut GameRunner, islands: u32, mountains: u32) {
    runner
        .act(GameAction::SubmitSideboard {
            main: vec![
                DeckCardCount {
                    name: "Island".into(),
                    count: islands,
                },
                DeckCardCount {
                    name: "Mountain".into(),
                    count: mountains,
                },
            ]
            .into_iter()
            .filter(|c| c.count > 0)
            .collect(),
            sideboard: vec![
                DeckCardCount {
                    name: "Island".into(),
                    count: 60 - islands,
                },
                DeckCardCount {
                    name: "Mountain".into(),
                    count: 15 - mountains,
                },
            ]
            .into_iter()
            .filter(|c| c.count > 0)
            .collect(),
        })
        .expect("a partition of the registered 75 is accepted");
}

#[test]
fn sideboarding_keeps_the_match_registration() {
    let island = basic("Island");
    let mountain = basic("Mountain");
    let mut state = GameState::new(FormatConfig::standard(), 2, 11);
    state.match_config.match_type = MatchType::Bo3;
    let db = install_synthetic_card_db(&mut state, &[island.clone(), mountain.clone()]);
    let seat = || PlayerDeckPayload {
        main_deck: vec![DeckEntry {
            card: island.clone(),
            count: 60,
        }],
        sideboard: vec![DeckEntry {
            card: mountain.clone(),
            count: 15,
        }],
        ..Default::default()
    };
    let payload = DeckPayload {
        player: seat(),
        opponent: seat(),
        ..Default::default()
    };
    load_and_hydrate_decks(&mut state, &payload, Some(&db));
    start_game_with_starting_player(&mut state, PlayerId(0));
    let mut runner = GameRunner::from_state(state);
    let registered = vec![("Island".to_string(), 60)];

    // Game 1: P1 concedes. Both board; P0 brings in 5 Mountains.
    runner
        .act(GameAction::Concede {
            player_id: PlayerId(1),
        })
        .expect("concede game 1");
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::BetweenGamesSideboard { .. }
    ));
    submit(&mut runner, 55, 5);
    submit(&mut runner, 60, 0);
    runner
        .act(GameAction::ChoosePlayDraw { play_first: true })
        .expect("start game 2");
    assert_eq!(runner.state().game_number, 2);
    let p0 = pool(runner.state(), PlayerId(0));
    assert_eq!(
        counts(&p0.current_main),
        vec![("Island".into(), 55), ("Mountain".into(), 5)]
    );
    assert_eq!(
        counts(p0.match_main()),
        registered,
        "game 2 keeps the game 1 registration"
    );

    // Game 2: P0 concedes, so there is a game 3.
    runner
        .act(GameAction::Concede {
            player_id: PlayerId(0),
        })
        .expect("concede game 2");
    assert_eq!(runner.state().match_phase, MatchPhase::BetweenGames);
    let p0 = pool(runner.state(), PlayerId(0));
    assert_eq!(
        counts(p0.match_main()),
        registered,
        "reset before game 3 is the game 1 list"
    );
    assert_eq!(
        counts(p0.match_sideboard()),
        vec![("Mountain".to_string(), 15)]
    );

    // The opponent never sees P0's lists.
    let p1_view = filter_state_for_viewer(runner.state(), PlayerId(1));
    let hidden = pool(&p1_view, PlayerId(0));
    assert!(hidden.match_registered_main.is_empty());
    assert!(hidden.match_registered_sideboard.is_empty());

    submit(&mut runner, 50, 10);
    submit(&mut runner, 60, 0);
    runner
        .act(GameAction::ChoosePlayDraw { play_first: true })
        .expect("start game 3");
    assert_eq!(runner.state().game_number, 3);
    let p0 = pool(runner.state(), PlayerId(0));
    assert_eq!(
        counts(&p0.current_main),
        vec![("Island".into(), 50), ("Mountain".into(), 10)]
    );
    assert_eq!(counts(p0.match_main()), registered);
}
