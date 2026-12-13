//! Bake-off driver for SA-engine. Copy into SA-engine's
//! crates/mtg-engine/examples/ and run:
//!   cargo run --release --example bakeoff -- <cardsfolder> <deckA> <deckB> <games> <seed>
//! Deck files are `<count> <name>` lines; lines after `Sideboard` and `#`
//! comments are ignored. Random legal play for both seats (the same policy as
//! SA-engine's own perf example: random priority action, all-out attacks,
//! default answers elsewhere). Prints games/s on one core, outcomes, errors,
//! and an FNV-1a hash over every game's serialized event stream, so two runs
//! can be compared for determinism. Set NO_HASH=1 to time play without hashing.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

use mtg_engine::{Action, CardDb, Decision, Game, PlayerId, Zone};

fn read_deck(path: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    for line in std::fs::read_to_string(path).expect("deck file").lines() {
        let l = line.trim();
        if l.eq_ignore_ascii_case("sideboard") { break; }
        if l.is_empty() || l.starts_with('#') || l.eq_ignore_ascii_case("deck") { continue; }
        let (n, name) = l.split_once(' ').expect("count name");
        out.push((name.trim().to_string(), n.parse().expect("count")));
    }
    out
}

struct Fnv(u64);
impl Fnv {
    fn feed(&mut self, b: &[u8]) { for x in b { self.0 ^= *x as u64; self.0 = self.0.wrapping_mul(0x100000001b3); } }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (root, da, db_, games, seed0): (&str, &str, &str, u64, u64) =
        (&a[1], &a[2], &a[3], a[4].parse().unwrap(), a[5].parse().unwrap());
    let hashing = std::env::var("NO_HASH").is_err();
    let max_steps: u64 = std::env::var("MAX_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(20_000);
    let t_load = Instant::now();
    let mut db = CardDb::from_dir(root);
    let load_s = t_load.elapsed().as_secs_f64();
    let mut decks = Vec::new();
    for path in [da, db_] {
        let mut defs = Vec::new();
        for (name, n) in read_deck(path) {
            match db.get(&name) {
                Ok(d) => defs.push((d, n)),
                Err(e) => { eprintln!("MISSING card: {name}: {e}"); std::process::exit(2); }
            }
        }
        decks.push(defs);
    }
    let mut total = Fnv(0xcbf29ce484222325);
    let (mut wins, mut draws, mut capped, mut errors, mut panics, mut steps_all) = ([0u64; 2], 0u64, 0u64, 0u64, 0u64, 0u64);
    let started = Instant::now();
    for seed in seed0..seed0 + games {
        let r = catch_unwind(AssertUnwindSafe(|| {
            let mut g = Game::new(2, seed);
            for (p, defs) in [PlayerId(0), PlayerId(1)].into_iter().zip(&decks) {
                for (def, k) in defs { for _ in 0..*k { g.create_card(p, def.clone(), Zone::Library); } }
            }
            let mut h = Fnv(0xcbf29ce484222325);
            for e in g.start(PlayerId(0), 7) { if hashing { h.feed(serde_json::to_string(&e).unwrap().as_bytes()); } }
            let mut rng = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
            let mut steps = 0u64;
            loop {
                if steps >= max_steps { return (2u8, steps, h.0, false); }
                rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17;
                let (who, action) = match g.pending() {
                    Decision::GameOver { winners } => {
                        let w = if winners.len() == 1 { winners[0].0 as u8 } else { 3 };
                        return (w, steps, h.0, false);
                    }
                    Decision::Priority { player } => {
                        let acts = g.legal_actions(player);
                        (player, acts[(rng as usize) % acts.len()].clone())
                    }
                    Decision::DeclareAttackers { player, candidates, defenders } => (player, Action::DeclareAttackers {
                        attackers: candidates.iter().map(|c| (*c, defenders[0])).collect() }),
                    _ => match mtg_engine::scenario::default_answer(&g) { Some(x) => x, None => return (4, steps, h.0, true) },
                };
                match g.submit(who, action) {
                    Ok(evs) => if hashing { for e in evs { h.feed(serde_json::to_string(&e).unwrap().as_bytes()); } },
                    Err(_) => return (4, steps, h.0, true),
                }
                steps += 1;
            }
        }));
        match r {
            Ok((w, steps, hash, err)) => {
                steps_all += steps;
                total.feed(&hash.to_le_bytes());
                if err { errors += 1 } else if w < 2 { wins[w as usize] += 1 } else if w == 2 { capped += 1 } else { draws += 1 }
            }
            Err(_) => { panics += 1; total.feed(b"panic"); }
        }
    }
    let el = started.elapsed().as_secs_f64();
    println!("card db load: {load_s:.2}s");
    println!("{games} games in {el:.2}s on one thread: {:.1} games/s, {:.0} decisions/s", games as f64 / el, steps_all as f64 / el);
    println!("wins P1 {} P2 {}  draws {draws}  hit step cap {capped}  engine errors {errors}  panics {panics}", wins[0], wins[1]);
    println!("mean decisions/game {:.0}", steps_all as f64 / games as f64);
    println!("event-stream hash {:016x}", total.0);
}
