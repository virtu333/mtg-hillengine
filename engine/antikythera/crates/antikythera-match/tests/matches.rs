//! Match structure: game count, play/draw choice, sideboarding, records.
#![allow(clippy::cast_possible_truncation)] // test counts are tiny

use std::sync::{Arc, OnceLock};

use antikythera_agents::seat::Controller;
use antikythera_core::card::CardPool;
use antikythera_match::{
    AgentPilot, GameEnd, MatchConfig, MatchDeck, MatchEnd, MatchRecord, MatchView, Pilot, PlayDraw,
    play_match,
};

const RED: &str = "24 Mountain\n8 Raging Goblin\n8 Hill Giant\n4 Boggart Brute\n4 Wall of Stone\n4 Lightning Bolt\n4 Shock\n4 Lava Axe\n\nSideboard\n4 Giant Growth\n";
const GREEN: &str = "24 Forest\n8 Grizzly Bears\n8 Trained Armodon\n4 Giant Spider\n4 Craw Wurm\n4 Colossal Dreadmaw\n6 Giant Growth\n2 Dragonscale Boon\n\nSideboard\n4 Shock\n";

fn pool() -> Arc<CardPool> {
    static POOL: OnceLock<Arc<CardPool>> = OnceLock::new();
    POOL.get_or_init(|| Arc::new(antikythera_dsl::builtin_pool()))
        .clone()
}

fn decks(pool: &CardPool) -> (MatchDeck, MatchDeck) {
    (
        MatchDeck::parse("red", RED, pool).unwrap(),
        MatchDeck::parse("green", GREEN, pool).unwrap(),
    )
}

fn run(config: &MatchConfig, a: &mut dyn Pilot, b: &mut dyn Pilot) -> MatchRecord {
    let pool = pool();
    let (r, g) = decks(&pool);
    play_match(&pool, [&r, &g], [a, b], config)
}

fn greedy() -> AgentPilot {
    AgentPilot::new("greedy").unwrap()
}

#[test]
fn best_of_three_ends_at_two_wins() {
    for seed in 0..20 {
        let m = run(
            &MatchConfig {
                seed,
                ..MatchConfig::default()
            },
            &mut AgentPilot::new("random").unwrap(),
            &mut greedy(),
        );
        assert!(
            matches!(m.end, MatchEnd::Win { .. }),
            "seed {seed}: {:?}",
            m.end
        );
        let w = m.winner().unwrap();
        assert_eq!(m.wins[w], 2, "seed {seed}");
        assert!(m.wins[1 - w] <= 1);
        assert!((2..=3).contains(&m.games.len()));
        let counted: u32 = m.games.iter().filter(|g| g.end.winner() == Some(w)).count() as u32;
        assert_eq!(counted, 2);
    }
}

#[test]
fn loser_chooses_and_default_is_play() {
    for seed in 0..10 {
        let m = run(
            &MatchConfig {
                seed,
                ..MatchConfig::default()
            },
            &mut greedy(),
            &mut greedy(),
        );
        for pair in m.games.windows(2) {
            let loser = 1 - pair[0].end.winner().unwrap();
            assert_eq!(pair[1].chooser, Some(loser), "seed {seed}");
            assert_eq!(pair[1].on_play, loser, "seed {seed}");
            assert_eq!(pair[1].choice, Some(PlayDraw::Play));
        }
        // The record's starting player is the one on the play.
        for g in &m.games {
            assert_eq!(
                g.record.starting_player.map(|p| usize::from(p.0)),
                Some(g.on_play)
            );
        }
    }
}

#[test]
fn fixed_game_one_play_is_respected() {
    for seat in 0..2 {
        let m = run(
            &MatchConfig {
                seed: 3,
                game1_on_play: Some(seat),
                ..MatchConfig::default()
            },
            &mut greedy(),
            &mut greedy(),
        );
        assert_eq!(m.games[0].on_play, seat);
        assert_eq!(m.games[0].chooser, None);
    }
}

#[test]
fn coin_flip_reaches_both_seats() {
    let firsts: Vec<usize> = (0..40)
        .map(|seed| {
            run(
                &MatchConfig {
                    seed,
                    best_of: 1,
                    ..MatchConfig::default()
                },
                &mut greedy(),
                &mut greedy(),
            )
            .games[0]
                .on_play
        })
        .collect();
    assert!(firsts.contains(&0) && firsts.contains(&1));
}

#[test]
fn same_seed_same_match() {
    let config = MatchConfig {
        seed: 11,
        ..MatchConfig::default()
    };
    let a = run(
        &config,
        &mut AgentPilot::new("random").unwrap(),
        &mut greedy(),
    );
    let b = run(
        &config,
        &mut AgentPilot::new("random").unwrap(),
        &mut greedy(),
    );
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
}

/// Draws and takes four Shock in for Giant Growth after game 1.
struct Boarder {
    inner: AgentPilot,
    choice: PlayDraw,
    legal: bool,
}

impl Pilot for Boarder {
    fn name(&self) -> String {
        "boarder".into()
    }
    fn start_game(&mut self, view: &MatchView<'_>, seed: u64) {
        self.inner.start_game(view, seed);
    }
    fn seat(&mut self) -> &mut dyn Controller {
        self.inner.seat()
    }
    fn play_or_draw(&mut self, _view: &MatchView<'_>) -> PlayDraw {
        self.choice
    }
    fn sideboard(
        &mut self,
        _v: &MatchView<'_>,
        registered: &MatchDeck,
        current: &MatchDeck,
    ) -> MatchDeck {
        let pool = pool();
        let shock = pool.lookup("Shock").unwrap();
        let growth = pool.lookup("Giant Growth").unwrap();
        if current != registered {
            return current.clone();
        }
        let mut next = current.clone();
        if !self.legal {
            next.main.truncate(50);
            return next;
        }
        let mut out = 0;
        next.main.retain(|c| {
            if *c == growth && out < 4 {
                out += 1;
                false
            } else {
                true
            }
        });
        next.sideboard.retain(|c| *c != shock);
        next.main.extend(std::iter::repeat_n(shock, 4));
        next.sideboard.extend(std::iter::repeat_n(growth, 4));
        assert_eq!(next.main.len(), registered.main.len());
        next
    }
}

#[test]
fn sideboarding_changes_the_deck_played() {
    let pool = pool();
    let shock = "Shock".to_string();
    let mut green = Boarder {
        inner: greedy(),
        choice: PlayDraw::Draw,
        legal: true,
    };
    let m = run(
        &MatchConfig {
            seed: 5,
            ..MatchConfig::default()
        },
        &mut greedy(),
        &mut green,
    );
    assert!(m.games.len() >= 2);
    assert!(!m.games[0].sideboarded[1]);
    assert!(!m.games[0].record.decks[1].contains(&shock));
    for g in &m.games[1..] {
        assert!(g.sideboarded[1]);
        assert_eq!(g.record.decks[1].iter().filter(|n| **n == shock).count(), 4);
        assert_eq!(
            g.record.sideboards[1]
                .iter()
                .filter(|n| *n == "Giant Growth")
                .count(),
            4
        );
        if g.chooser == Some(1) {
            assert_eq!(g.on_play, 0, "chose to draw");
        }
    }
    // Registered lists in the match record are the game-1 lists.
    assert!(
        m.decks[1]
            .sideboard
            .iter()
            .any(|(n, k)| n == &shock && *k == 4)
    );
    let _ = pool;
}

#[test]
fn illegal_sideboard_aborts() {
    let mut green = Boarder {
        inner: greedy(),
        choice: PlayDraw::Play,
        legal: false,
    };
    let m = run(
        &MatchConfig {
            seed: 5,
            ..MatchConfig::default()
        },
        &mut greedy(),
        &mut green,
    );
    assert_eq!(m.games.len(), 1);
    assert!(matches!(m.end, MatchEnd::Aborted { .. }));
    let body = antikythera_match::ingest::to_workspace(&m, ["a", "b"], "standard", None);
    assert_eq!(body["complete"], false);
}

#[test]
fn decision_limit_is_a_drawn_game_and_chooser_repeats() {
    // A tiny cap: every game stops unfinished.
    let config = MatchConfig {
        seed: 2,
        max_decisions: 30,
        ..MatchConfig::default()
    };
    let m = run(&config, &mut greedy(), &mut greedy());
    assert_eq!(m.games.len() as u32, config.max_games);
    assert!(m.games.iter().all(|g| g.end == GameEnd::DecisionLimit));
    assert_eq!(m.end, MatchEnd::Draw);
    let first = m.games[0].chooser;
    assert!(
        m.games.iter().all(|g| g.chooser == first),
        "MTR 2.2: the same player chooses"
    );
}

#[test]
fn checkpoints_verify_after_a_json_round_trip() {
    let m = run(
        &MatchConfig {
            seed: 9,
            ..MatchConfig::default()
        },
        &mut AgentPilot::new("random").unwrap(),
        &mut greedy(),
    );
    let text = serde_json::to_string(&m).unwrap();
    let back: MatchRecord = serde_json::from_str(&text).unwrap();
    for g in &back.games {
        assert!(g.record.checkpoints.len() >= 2);
        assert_eq!(
            g.record.card_db.as_deref(),
            Some(antikythera_dsl::card_db_hash())
        );
        assert_eq!(g.record.verify(pool()).unwrap(), None);
    }
    // A wrong digest is reported at its checkpoint.
    let mut bad = back.games[0].record.clone();
    let i = bad.checkpoints.len() / 2;
    bad.checkpoints[i].digest ^= 1;
    let (cp, _) = bad.verify(pool()).unwrap().expect("divergence found");
    assert_eq!(cp.actions, bad.checkpoints[i].actions);
}

#[test]
fn workspace_body_has_the_ingest_shape() {
    let m = run(
        &MatchConfig {
            seed: 4,
            ..MatchConfig::default()
        },
        &mut greedy(),
        &mut greedy(),
    );
    let body = antikythera_match::ingest::to_workspace(&m, ["sim:a", "sim:b"], "modern", Some("s1"));
    assert_eq!(body["format"], "modern");
    assert_eq!(body["engine"]["name"], "antikythera");
    assert_eq!(body["seats"].as_array().unwrap().len(), 2);
    assert_eq!(body["complete"], true);
    assert_eq!(body["sessionId"], "s1");
    let games = body["games"].as_array().unwrap();
    assert_eq!(games.len(), m.games.len());
    for (g, e) in games.iter().zip(&m.games) {
        assert!(g["onPlay"] == 0 || g["onPlay"] == 1);
        assert_eq!(g["winner"].as_u64().map(|w| w as usize), e.end.winner());
    }
    let main: u64 = body["seats"][0]["deck"]["main"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["qty"].as_u64().unwrap())
        .sum();
    assert_eq!(main, 60);
}

#[test]
fn record_id_tells_runs_apart() {
    use antikythera_match::ingest::record_id;
    let config = MatchConfig {
        seed: 4,
        ..MatchConfig::default()
    };
    let a = run(&config, &mut greedy(), &mut greedy());
    let again = run(&config, &mut greedy(), &mut greedy());
    let other_pilot = run(
        &config,
        &mut AgentPilot::new("random").unwrap(),
        &mut greedy(),
    );
    let fixed = run(
        &MatchConfig {
            game1_on_play: Some(0),
            ..config
        },
        &mut greedy(),
        &mut greedy(),
    );
    assert_eq!(record_id(&a), record_id(&again));
    assert_ne!(record_id(&a), record_id(&other_pilot));
    assert_ne!(record_id(&a), record_id(&fixed));
}
