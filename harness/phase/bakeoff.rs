//! Bake-off driver for phase-rs/phase: plays games between two of our deck
//! files headless and reports throughput, results and a per-game hash of every
//! action taken, so two runs with the same seed can be compared.
//!
//! Copy to crates/phase-ai/examples/bakeoff.rs, then
//!   cargo build --profile server-release -p phase-ai --example bakeoff
//!   target/server-release/examples/bakeoff client/public DECK_A DECK_B \
//!       --mode random|ai --games N --seed S [--difficulty VeryEasy] [--hashes]
//!
//! random: each decision picks uniformly from `legal_actions` (mana payment is
//! left to the engine's auto-pay), with the RNG seeded per game. This is the
//! closest match to Antikythera's random policy.
//! ai: phase's own AI on both seats, in measurement mode (search bounded by
//! node count, not wall clock).

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::Instant;

use engine::ai_support::legal_actions;
use engine::database::{CardDatabase, ComboTable};
use engine::game::deck_loading::{
    load_and_hydrate_decks, resolve_deck_list, DeckList, PlayerDeckList,
};
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::player::PlayerId;
use phase_ai::auto_play::run_ai_actions_headless;
use phase_ai::config::{create_config_for_players, AiDifficulty, Platform};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

const MAX_ACTIONS: usize = 20_000;

fn read_deck(path: &str) -> PlayerDeckList {
    let text = std::fs::read_to_string(path).expect("read deck");
    let mut main = Vec::new();
    let mut side = Vec::new();
    let mut in_side = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.to_ascii_lowercase().as_str() {
            "deck" | "main" | "maindeck" => {
                in_side = false;
                continue;
            }
            "sideboard" => {
                in_side = true;
                continue;
            }
            _ => {}
        }
        let (n, name) = line.split_once(' ').expect("N Name");
        let n: usize = n.trim_end_matches('x').parse().expect("count");
        let dest = if in_side { &mut side } else { &mut main };
        for _ in 0..n {
            dest.push(name.trim().to_string());
        }
    }
    let mut deck: PlayerDeckList = serde_json::from_str("{\"main_deck\":[]}").unwrap();
    deck.main_deck = main;
    deck.sideboard = side;
    deck
}

struct Outcome {
    winner: Option<PlayerId>,
    turns: u32,
    actions: usize,
    finished: bool,
    hash: u64,
    error: bool,
}

fn play(
    db: &CardDatabase,
    list: &DeckList,
    seed: u64,
    ai: Option<AiDifficulty>,
) -> Outcome {
    let payload = resolve_deck_list(db, &ComboTable::default(), list);
    let mut state = GameState::new_two_player(seed);
    load_and_hydrate_decks(&mut state, &payload, Some(db));
    engine::game::engine::start_game(&mut state);
    let mut h = DefaultHasher::new();
    let mut actions = 0usize;
    let mut error = false;
    let mut rng = StdRng::seed_from_u64(seed ^ 0x9e37_79b9_7f4a_7c15);
    match ai {
        Some(diff) => {
            let players: HashSet<PlayerId> = [PlayerId(0), PlayerId(1)].into_iter().collect();
            let cfg = create_config_for_players(diff, Platform::Native, 2).into_measurement(seed);
            let cfgs: HashMap<PlayerId, _> =
                [(PlayerId(0), cfg.clone()), (PlayerId(1), cfg)].into_iter().collect();
            let session = phase_ai::session::AiSession::arc_from_game(&state);
            loop {
                let run = run_ai_actions_headless(&mut state, &players, &cfgs, &mut rng, &session);
                for r in &run.results {
                    format!("{:?}", r.action).hash(&mut h);
                }
                actions += run.results.len();
                if actions >= MAX_ACTIONS {
                    break;
                }
                // Stop on the driver's own stop reason, not only on an empty batch:
                // a failed or stuck AI must count as an error, not as unfinished.
                match &run.stop {
                    phase_ai::auto_play::AiActionsStop::ActionSafetyCapReached { .. }
                    | phase_ai::auto_play::AiActionsStop::ActionBudgetReached { .. }
                        if !run.results.is_empty() => {}
                    phase_ai::auto_play::AiActionsStop::NoEligibleAiActor
                        if matches!(state.waiting_for, WaitingFor::GameOver { .. }) => break,
                    other => {
                        if std::env::var("BAKEOFF_DIAG").is_ok() {
                            eprintln!("seed {seed}: AI stopped: {:?}", other);
                        }
                        error = true;
                        break;
                    }
                }
            }
        }
        None => loop {
            if matches!(state.waiting_for, WaitingFor::GameOver { .. }) {
                break;
            }
            let acts = legal_actions(&state);
            if acts.is_empty() {
                if std::env::var("BAKEOFF_DIAG").is_ok() {
                    let w = format!("{:?}", state.waiting_for);
                    eprintln!("seed {seed}: no legal actions at turn {} waiting_for {}", state.turn_number, &w[..w.len().min(300)]);
                }
                error = true;
                break;
            }
            // Simultaneous decisions (mulligans) list actions for several seats at
            // once, so try the pending seats in order until one accepts the action.
            let mut seats = state.waiting_for.acting_players();
            if seats.is_empty() {
                seats.push(state.active_player);
            }
            let mut pool = acts;
            let mut applied = false;
            while !pool.is_empty() && !applied {
                let a = pool.swap_remove(rng.random_range(0..pool.len()));
                if seats.len() == 1 {
                    if engine::game::engine::apply(&mut state, seats[0], a.clone()).is_ok() {
                        format!("{:?}", a).hash(&mut h);
                        applied = true;
                    }
                    continue;
                }
                for &seat in &seats {
                    let mut trial = state.clone();
                    if engine::game::engine::apply(&mut trial, seat, a.clone()).is_ok() {
                        state = trial;
                        format!("{:?}", a).hash(&mut h);
                        applied = true;
                        break;
                    }
                }
            }
            if !applied {
                if std::env::var("BAKEOFF_DIAG").is_ok() {
                    let w = format!("{:?}", state.waiting_for);
                    eprintln!("seed {seed}: no listed action applies at turn {} waiting_for {}", state.turn_number, &w[..w.len().min(300)]);
                }
                error = true;
                break;
            }
            actions += 1;
            if actions >= MAX_ACTIONS {
                break;
            }
        },
    }
    let (finished, winner) = match &state.waiting_for {
        WaitingFor::GameOver { winner } => (true, *winner),
        _ => (false, None),
    };
    for p in &state.players {
        p.life.hash(&mut h);
    }
    Outcome { winner, turns: state.turn_number, actions, finished, hash: h.finish(), error }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(&args[1]);
    let (a, b) = (&args[2], &args[3]);
    let flag = |name: &str| args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone());
    let games: usize = flag("--games").map(|s| s.parse().unwrap()).unwrap_or(100);
    let seed: u64 = flag("--seed").map(|s| s.parse().unwrap()).unwrap_or(1);
    let mode = flag("--mode").unwrap_or_else(|| "random".into());
    let diff = flag("--difficulty").unwrap_or_else(|| "VeryEasy".into());
    let ai = if mode == "ai" {
        Some(match diff.as_str() {
            "VeryEasy" => AiDifficulty::VeryEasy,
            "Easy" => AiDifficulty::Easy,
            "Medium" => AiDifficulty::Medium,
            "Hard" => AiDifficulty::Hard,
            "VeryHard" => AiDifficulty::VeryHard,
            other => panic!("unknown --difficulty {other}"),
        })
    } else if mode == "random" {
        None
    } else {
        panic!("unknown --mode {mode} (random or ai)");
    };
    assert!(games > 0, "--games must be at least 1");
    let print_hashes = args.iter().any(|s| s == "--hashes");

    let t0 = Instant::now();
    let db = CardDatabase::from_export(&root.join("card-data.json")).expect("card db");
    eprintln!("card db load: {:.2}s", t0.elapsed().as_secs_f64());
    let mut list: DeckList = serde_json::from_str(
        r#"{"player":{"main_deck":[]},"opponent":{"main_deck":[]}}"#,
    )
    .expect("empty deck list");
    list.player = read_deck(a);
    list.opponent = read_deck(b);

    if args.iter().any(|s| s == "--clone-bench") {
        let payload = resolve_deck_list(&db, &ComboTable::default(), &list);
        let mut st = GameState::new_two_player(seed);
        load_and_hydrate_decks(&mut st, &payload, Some(&db));
        engine::game::engine::start_game(&mut st);
        let n = 2000;
        let t = Instant::now();
        let mut keep = 0usize;
        for _ in 0..n {
            let c = st.clone();
            keep += c.players.len();
        }
        println!("state clone after start_game: {:.1} us ({keep})", t.elapsed().as_secs_f64() * 1e6 / n as f64);
        let t = Instant::now();
        for _ in 0..n {
            let _ = legal_actions(&st);
        }
        println!("legal_actions at opening: {:.1} us", t.elapsed().as_secs_f64() * 1e6 / n as f64);
    }

    // resolve_deck_list skips names it doesn't know, so check nothing was dropped.
    {
        let payload = resolve_deck_list(&db, &ComboTable::default(), &list);
        let count = |e: &Vec<engine::game::deck_loading::DeckEntry>| e.iter().map(|x| x.count as usize).sum::<usize>();
        for (label, want, got) in [
            ("first deck", list.player.main_deck.len() + list.player.sideboard.len(), count(&payload.player.main_deck) + count(&payload.player.sideboard)),
            ("second deck", list.opponent.main_deck.len() + list.opponent.sideboard.len(), count(&payload.opponent.main_deck) + count(&payload.opponent.sideboard)),
        ] {
            assert_eq!(want, got, "{label}: {want} cards listed but {got} resolved; a name is not in card-data.json");
        }
    }

    let start = Instant::now();
    let (mut w0, mut w1, mut draws, mut unfinished, mut errors) = (0, 0, 0, 0, 0);
    let (mut turns, mut acts) = (0u64, 0u64);
    let mut combined = DefaultHasher::new();
    for g in 0..games {
        let o = play(&db, &list, seed.wrapping_add(g as u64), ai);
        match (o.finished, o.winner) {
            (true, Some(PlayerId(0))) => w0 += 1,
            (true, Some(_)) => w1 += 1,
            (true, None) => draws += 1,
            _ if o.error => errors += 1,
            _ => unfinished += 1,
        }
        turns += o.turns as u64;
        acts += o.actions as u64;
        o.hash.hash(&mut combined);
        if print_hashes {
            println!("game {g} seed {} hash {:016x}", seed.wrapping_add(g as u64), o.hash);
        }
    }
    let secs = start.elapsed().as_secs_f64();
    println!("mode {mode}{} games {games} seed {seed}",
        if ai.is_some() { format!(" ({diff})") } else { String::new() });
    println!("wins: P1 {w0}  P2 {w1}  draws {draws}  unfinished (hit the action cap) {unfinished}  stuck/errors {errors}");
    println!("mean turns {:.1}, mean decisions {:.0}", turns as f64 / games as f64, acts as f64 / games as f64);
    println!("{games} games in {secs:.2}s on one thread: {:.2} games/s, {:.0} decisions/s",
        games as f64 / secs, acts as f64 / secs);
    println!("run hash {:016x}", combined.finish());
}
