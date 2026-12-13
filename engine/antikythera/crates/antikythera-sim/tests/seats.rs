//! The seat driver (`antikythera_agents::seat`): a seat that fails stops the game
//! without losing it, and notes land on the action they belong to.

use std::sync::Arc;

use antikythera_agents::seat::{self, Answer, Controller, End, PlayError, Rules, SeatError};
use antikythera_agents::{Agent, GreedyAgent, RandomAgent};
use antikythera_core::decision::{Decision, StepResult};
use antikythera_core::engine::{Engine, GameConfig};
use antikythera_core::record::{DecisionNote, GameRecord};

/// A random agent that notes every decision and fails on a schedule.
struct Flaky {
    agent: RandomAgent,
    asked: u32,
    fail_every: u32,
}

impl Controller for Flaky {
    fn decide(&mut self, engine: &Engine, d: &Decision) -> Result<Answer, SeatError> {
        self.asked += 1;
        if self.fail_every > 0 && self.asked.is_multiple_of(self.fail_every) {
            return Err("the provider is down".into());
        }
        Ok(Answer {
            choice: self.agent.choose_in(engine, d),
            note: Some(DecisionNote {
                reasoning: format!("{} options", d.options.len()),
                ..DecisionNote::default()
            }),
        })
    }
}

fn config(pool: &antikythera_core::card::CardPool, seed: u64) -> GameConfig {
    let deck = |n| antikythera_sim::decks::by_name(pool, n).unwrap();
    GameConfig {
        decks: vec![deck("mono-red"), deck("mono-green")],
        starting_life: 20,
        seed,
        logging: false,
        ..GameConfig::default()
    }
}

fn game(
    pool: &Arc<antikythera_core::card::CardPool>,
    seed: u64,
    fail_every: u32,
) -> (Engine, Vec<DecisionNote>, u32) {
    let config = config(pool, seed);
    let mut engine = Engine::new(pool.clone(), &config);
    let mut model = Flaky {
        agent: RandomAgent::new(seed),
        asked: 0,
        fail_every,
    };
    let mut greedy = GreedyAgent::default();
    let mut notes = Vec::new();
    let mut failures = 0;
    loop {
        match seat::play(
            &mut engine,
            &mut [&mut model, &mut greedy],
            &Rules::limit(20_000),
            &mut notes,
        ) {
            Ok(played) => {
                assert!(matches!(played.end, End::Over(_)), "seed {seed}");
                break;
            }
            Err(PlayError::Seat { player, .. }) => {
                assert_eq!(player.0, 0);
                // Nothing is stepped for the decision that failed: it is
                // still the one in front of the same player.
                let StepResult::Decision(d) = engine.current() else {
                    panic!("the game ended on a failed decision");
                };
                assert_eq!(d.player.0, 0);
                failures += 1;
            }
            Err(e) => panic!("{e}"),
        }
    }
    (engine, notes, failures)
}

#[test]
fn a_failing_seat_stops_the_game_and_play_resumes_it() {
    let pool = Arc::new(antikythera_dsl::builtin_pool());
    for seed in 0..4 {
        let (whole, whole_notes, none) = game(&pool, seed, 0);
        let (resumed, resumed_notes, failures) = game(&pool, seed, 7);
        assert_eq!(none, 0);
        assert!(failures > 0, "seed {seed}: the seat never failed");
        assert_eq!(whole.history(), resumed.history(), "seed {seed}");
        assert_eq!(whole.state().result, resumed.state().result);
        assert_eq!(whole_notes, resumed_notes);
    }
}

#[test]
fn notes_carry_their_action_and_player_and_survive_the_record() {
    let pool = Arc::new(antikythera_dsl::builtin_pool());
    let (engine, notes, _) = game(&pool, 1, 0);
    assert_ne!(notes.len(), 0);
    let mut again = Engine::new(pool.clone(), &config(&pool, 1));
    for n in &notes {
        assert_eq!(n.player, 0);
        while again.history().len() < n.action {
            again.step(engine.history()[again.history().len()]).unwrap();
        }
        let StepResult::Decision(d) = again.current() else {
            panic!("a note past the end of the game");
        };
        assert_eq!(d.player.0, 0);
        assert_eq!(n.reasoning, format!("{} options", d.options.len()));
    }
    let mut record = GameRecord::from_engine(&engine, &pool, &config(&pool, 1));
    record.notes = notes;
    let text = serde_json::to_string(&record).unwrap();
    let back: GameRecord = serde_json::from_str(&text).unwrap();
    assert_eq!(back.notes, record.notes);
    assert_eq!(
        back.replay(pool, false).unwrap().state().result,
        engine.state().result
    );
}

#[test]
fn an_answer_that_is_not_an_option_is_an_error_not_a_panic() {
    struct Wrong;
    impl Controller for Wrong {
        fn decide(&mut self, _: &Engine, d: &Decision) -> Result<Answer, SeatError> {
            Ok(u32::try_from(d.options.len()).unwrap().into())
        }
    }
    let pool = Arc::new(antikythera_dsl::builtin_pool());
    let mut engine = Engine::new(pool.clone(), &config(&pool, 3));
    let err = seat::play(
        &mut engine,
        &mut [&mut Wrong, &mut Wrong],
        &Rules::limit(10),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(matches!(err, PlayError::Illegal { .. }));
    assert_eq!(engine.history().len(), 0);
}
