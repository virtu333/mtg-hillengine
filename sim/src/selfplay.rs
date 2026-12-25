//! Games written down for training the learned player (`net`).
//!
//! `hillsim selfplay` plays single games between the decks it is given
//! and writes every decision of the learner's seat as the network reads
//! it (`net::encode`), the option taken, and who won. The learner is any
//! pilot: `net-sample:FILE` for self-play (the chance it gave its choice
//! is kept, which the training needs), or a rule pilot whose games a new
//! network imitates first. `--label PILOT` also asks another pilot what
//! it would have done at each decision written down.
//!
//! Every seed has its top bit set; no study or evaluation uses such
//! seeds, so those games are never ones the learner trained on.
//!
//! Files in the output directory, all little-endian:
//!
//! - `dec.bin`, 24 bytes a decision: game u32, seat u8, result i8 (1 won,
//!   -1 lost, 0 neither), elements u8, options u8, chosen u8, label u8
//!   (255: none), subject u8, deck u8, log chance f32, value f32, turn
//!   u8, other deck u8, flags u8 (1: a network chose), unused u8.
//! - `g.bin`, `net::NG` bytes a decision.
//! - `elem.bin`, 32 bytes an element: card u32, group u8, `net::NI` bytes.
//! - `opt.bin`, 12 bytes an option: kind u8, element u8, sizes of its two
//!   sets u8 u8, `net::NN` bytes.
//! - `ref.bin`: the sets' elements, a byte each, in option order.
//! - `meta.json`: what was played and how it went.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use antikythera_agents::Agent;
use antikythera_core::card::{CardPool, CardRef};
use antikythera_core::decision::StepResult;
use antikythera_core::engine::{Engine, GameConfig};
use antikythera_core::state::GameResult;
use rayon::prelude::*;

use crate::net::{self, Enc, NetAgent};
use crate::pilot;
use crate::study::DeckIn;

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The seed of training game `g` of a run: top bit set.
pub fn game_seed(run: u64, g: u64) -> u64 {
    mix(mix(run) ^ g) | (1 << 63)
}

pub const DEC: usize = 24;
pub const ELEM: usize = 32;
pub const OPT: usize = 12;

#[derive(Default)]
struct Streams {
    dec: Vec<u8>,
    g: Vec<u8>,
    elem: Vec<u8>,
    opt: Vec<u8>,
    refs: Vec<u8>,
}

struct Row {
    game: u32,
    seat: u8,
    chosen: u8,
    label: u8,
    deck: u8,
    other: u8,
    logp: f32,
    value: f32,
    turn: u8,
    net: bool,
}

impl Streams {
    fn push(&mut self, e: &Enc, r: &Row) {
        self.dec.extend(r.game.to_le_bytes());
        self.dec.extend([r.seat, 0, e.elems.len() as u8, e.opts.len() as u8, r.chosen, r.label, e.subject, r.deck]);
        self.dec.extend(r.logp.to_le_bytes());
        self.dec.extend(r.value.to_le_bytes());
        self.dec.extend([r.turn, r.other, u8::from(r.net), 0]);
        self.g.extend(e.g);
        for el in &e.elems {
            self.elem.extend(el.card.0.to_le_bytes());
            self.elem.push(el.group);
            self.elem.extend(el.inst);
        }
        for o in &e.opts {
            self.opt.extend([o.kind, o.src, o.a.len() as u8, o.b.len() as u8]);
            self.opt.extend(o.nums);
            self.refs.extend(&o.a);
            self.refs.extend(&o.b);
        }
    }

    /// Write who won into every decision.
    fn settle(&mut self, winner: Option<u8>) {
        for d in self.dec.chunks_exact_mut(DEC) {
            d[5] = match winner {
                Some(w) if w == d[4] => 1,
                Some(_) => (-1i8) as u8,
                None => 0,
            };
        }
    }

    fn append(&mut self, other: Streams) {
        self.dec.extend(other.dec);
        self.g.extend(other.g);
        self.elem.extend(other.elem);
        self.opt.extend(other.opt);
        self.refs.extend(other.refs);
    }
}

enum Seat {
    Net(NetAgent),
    Other(Box<dyn Agent>),
}

fn seat(name: &str, seed: u64) -> Seat {
    // A network that looks ahead needs the whole engine, as any other pilot.
    match net::parse(name) {
        Some((_, mode)) if !matches!(mode, net::Mode::Look(_)) => Seat::Net(NetAgent::by_name(name, seed).expect("pilot checked")),
        _ => Seat::Other(pilot::by_name(name, seed).expect("pilot checked")),
    }
}

pub struct Options<'a> {
    /// The pilot whose decisions are written down.
    pub learner: &'a str,
    /// Who it plays, with a weight each; `self` is the learner in both
    /// seats, both written down.
    pub opponents: Vec<(String, u32)>,
    pub label: Option<&'a str>,
    pub games: u32,
    pub seed: u64,
    /// Percent of the decisions written down.
    pub keep: u32,
    /// Decisions after which a game is left unfinished.
    pub cap: u32,
}

struct Played {
    streams: Streams,
    /// Whether the learner (seat `learner`) won; `None` for no result.
    won: Option<bool>,
    key: (String, String, String),
    decisions: u32,
}

struct Job<'a> {
    game: u32,
    seed: u64,
    decks: [&'a DeckIn; 2],
    ids: [u8; 2],
    learner: usize,
    foe: &'a str,
}

fn play(pool: &Arc<CardPool>, o: &Options, job: &Job) -> Option<Played> {
    let both = job.foe == "self";
    let names: [&str; 2] = if both {
        [o.learner, o.learner]
    } else if job.learner == 0 {
        [o.learner, job.foe]
    } else {
        [job.foe, o.learner]
    };
    let lists: Vec<Vec<CardRef>> = vec![job.decks[0].md.main.clone(), job.decks[1].md.main.clone()];
    let config = GameConfig { decks: lists, starting_life: 20, seed: job.seed, logging: false, ..GameConfig::default() };
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut engine = Engine::new(pool.clone(), &config);
        let mut seats = [seat(names[0], mix(job.seed ^ 1)), seat(names[1], mix(job.seed ^ 2))];
        let mut streams = Streams::default();
        let mut rng = mix(job.seed ^ 0x6b65_6570);
        let mut steps = 0u32;
        let winner = loop {
            let d = match engine.current() {
                StepResult::Over(GameResult::Win { winner }) => break Some(winner.0),
                StepResult::Over(GameResult::Draw) => break None,
                StepResult::Decision(d) => d.clone(),
            };
            if steps >= o.cap {
                break None;
            }
            steps += 1;
            let p = d.player.index();
            let written = (both || p == job.learner) && d.options.len() >= 2;
            let enc = (written || matches!(seats[p], Seat::Net(_))).then(|| net::encode(engine.state(), &d));
            let (choice, logp, value, by_net) = match &mut seats[p] {
                Seat::Net(a) if d.options.len() >= 2 => {
                    let act = a.act(enc.as_ref().expect("encoded for a network"));
                    (act.choice, act.logp, act.value, true)
                }
                Seat::Net(_) => (0, 0.0, 0.0, true),
                Seat::Other(a) => (a.choose_in(&engine, &d), 0.0, 0.0, false),
            };
            rng = mix(rng);
            if written && rng % 100 < u64::from(o.keep) && (choice as usize) < net::MAX_OPTS {
                // A pilot new at each decision: one kept through the game
                // would answer from plans (a target for the spell it would
                // have cast, the rest of its attack) that the game, which
                // follows the learner, never played.
                let label = match o.label {
                    Some(l) => {
                        let mut pilot = pilot::by_name(l, mix(job.seed ^ u64::from(steps) << 8 ^ 3)).expect("pilot checked");
                        u8::try_from(pilot.choose_in(&engine, &d)).ok().filter(|c| usize::from(*c) < net::MAX_OPTS).unwrap_or(net::NONE)
                    }
                    None => net::NONE,
                };
                let row = Row { game: job.game, seat: p as u8, chosen: choice as u8, label, deck: job.ids[p], other: job.ids[1 - p], logp, value, turn: engine.state().turn_number.min(255) as u8, net: by_net };
                streams.push(enc.as_ref().expect("encoded when written"), &row);
            }
            if engine.step(choice).is_err() {
                break None;
            }
        };
        streams.settle(winner);
        (streams, winner, steps)
    }));
    let (streams, winner, decisions) = run.ok()?;
    let l = job.learner;
    Some(Played { streams, won: winner.map(|w| usize::from(w) == l), key: (job.decks[l].name.clone(), job.decks[1 - l].name.clone(), job.foe.to_string()), decisions })
}

/// Play the games and write them to `out`. Returns a line of results.
pub fn run(pool: &Arc<CardPool>, decks: &[DeckIn], o: &Options, out: &Path) -> Result<String, String> {
    let total: u32 = o.opponents.iter().map(|(_, w)| *w).sum();
    if total == 0 {
        return Err("no opponent with a weight".into());
    }
    let n = decks.len() as u64;
    let jobs: Vec<Job> = (0..o.games)
        .map(|g| {
            let seed = game_seed(o.seed, u64::from(g));
            let r = mix(seed ^ 0x7061_6972);
            let (i, j) = ((r % n) as usize, ((r / n) % n) as usize);
            let mut pick = (mix(r) % u64::from(total)) as u32;
            let mut foe = o.opponents[0].0.as_str();
            for (name, w) in &o.opponents {
                if pick < *w {
                    foe = name.as_str();
                    break;
                }
                pick -= w;
            }
            Job { game: g, seed, decks: [&decks[i], &decks[j]], ids: [i as u8, j as u8], learner: (g % 2) as usize, foe }
        })
        .collect();
    let played: Vec<Option<Played>> = jobs.par_iter().map(|job| play(pool, o, job)).collect();
    let mut all = Streams::default();
    // Learner's deck, the other deck, the other pilot: games, wins, no result.
    let mut table: BTreeMap<(String, String, String), [u32; 3]> = BTreeMap::new();
    let (mut failed, mut decisions) = (0u32, 0u64);
    for p in played {
        let Some(p) = p else {
            failed += 1;
            continue;
        };
        decisions += u64::from(p.decisions);
        let cell = table.entry(p.key).or_default();
        cell[0] += 1;
        match p.won {
            Some(true) => cell[1] += 1,
            Some(false) => {}
            None => cell[2] += 1,
        }
        all.append(p.streams);
    }
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let write = |name: &str, bytes: &[u8]| std::fs::write(out.join(name), bytes).map_err(|e| format!("{}: {e}", out.join(name).display()));
    write("dec.bin", &all.dec)?;
    write("g.bin", &all.g)?;
    write("elem.bin", &all.elem)?;
    write("opt.bin", &all.opt)?;
    write("ref.bin", &all.refs)?;
    let cells: Vec<serde_json::Value> = table
        .iter()
        .map(|((deck, other, foe), c)| serde_json::json!({"deck": deck, "against": other, "pilot": foe, "games": c[0], "wins": c[1], "unfinished": c[2]}))
        .collect();
    let written = all.dec.len() / DEC;
    let meta = serde_json::json!({
        "learner": o.learner,
        "opponents": o.opponents,
        "label": o.label,
        "games": o.games,
        "failed": failed,
        "seed": o.seed,
        "keep": o.keep,
        "cap": o.cap,
        "decks": decks.iter().map(|d| d.name.clone()).collect::<Vec<_>>(),
        "cards": pool.len(),
        "decisions_played": decisions,
        "decisions_written": written,
        "sizes": {"dec": DEC, "g": net::NG, "elem": ELEM, "opt": OPT, "ni": net::NI, "nn": net::NN},
        "results": cells,
    });
    write("meta.json", serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?.as_bytes())?;
    let mut line = format!("{} games ({failed} failed), {written} decisions written of {decisions} played", o.games);
    for ((deck, other, foe), c) in &table {
        if foe != "self" {
            line.push_str(&format!("\n  {deck} vs {other} ({foe}): won {} of {} ({} unfinished)", c[1], c[0], c[2]));
        }
    }
    Ok(line)
}

/// Every card of the pool as the network reads it as printed: `cards.bin`
/// (`net::NS` bytes a card) and `cards.json` (their names, in order).
pub fn write_cards(pool: &CardPool, out: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut bytes = Vec::with_capacity(pool.len() * net::NS);
    let mut names = Vec::with_capacity(pool.len());
    for i in 0..pool.len() {
        let card = CardRef(i as u32);
        bytes.extend(net::card_static(pool, card));
        names.push(pool.get(card).name.clone());
    }
    std::fs::write(out.join("cards.bin"), bytes).map_err(|e| e.to_string())?;
    let sizes = serde_json::json!({"ng": net::NG, "ns": net::NS, "ni": net::NI, "nk": net::NK, "nn": net::NN, "groups": net::GROUPS, "on": net::ON, "names": names});
    std::fs::write(out.join("cards.json"), serde_json::to_string(&sizes).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// The network's scores for the first decisions of a data directory, one
/// line each, to compare with the training script's: `hillsim selfplay
/// --parity` and `train.py parity` must print the same numbers.
pub fn parity(pool: &CardPool, weights: &str, dir: &Path, count: usize) -> Result<String, String> {
    let model = net::model(weights, pool)?;
    let read = |name: &str| std::fs::read(dir.join(name)).map_err(|e| format!("{}: {e}", dir.join(name).display()));
    let (dec, g, elem, opt, refs) = (read("dec.bin")?, read("g.bin")?, read("elem.bin")?, read("opt.bin")?, read("ref.bin")?);
    let (mut ei, mut oi, mut ri) = (0usize, 0usize, 0usize);
    let mut out = String::new();
    for (i, d) in dec.chunks_exact(DEC).take(count).enumerate() {
        let (ne, no) = (usize::from(d[6]), usize::from(d[7]));
        let mut gs = [0u8; net::NG];
        gs.copy_from_slice(&g[i * net::NG..(i + 1) * net::NG]);
        let elems = (0..ne)
            .map(|k| {
                let e = &elem[(ei + k) * ELEM..(ei + k + 1) * ELEM];
                let mut inst = [0u8; net::NI];
                inst.copy_from_slice(&e[5..5 + net::NI]);
                net::Elem { group: e[4], card: CardRef(u32::from_le_bytes([e[0], e[1], e[2], e[3]])), inst }
            })
            .collect();
        ei += ne;
        let mut opts = Vec::with_capacity(no);
        for k in 0..no {
            let o = &opt[(oi + k) * OPT..(oi + k + 1) * OPT];
            let (na, nb) = (usize::from(o[2]), usize::from(o[3]));
            let mut nums = [0u8; net::NN];
            nums.copy_from_slice(&o[4..4 + net::NN]);
            opts.push(net::Opt { kind: o[0], src: o[1], a: refs[ri..ri + na].to_vec(), b: refs[ri + na..ri + na + nb].to_vec(), nums });
            ri += na + nb;
        }
        oi += no;
        let s = model.forward(&Enc { g: gs, elems, subject: d[10], opts });
        out.push_str(&format!("{i} {:.4}", s.value));
        for l in &s.logits {
            out.push_str(&format!(" {l:.4}"));
        }
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is written down can be read back as the decisions that were
    /// played: the counts add up, every chosen option and label is one of
    /// the decision's options, both seats of a game get opposite results,
    /// the same seed writes the same bytes, and the network's scores for
    /// what was written are the ones it played by.
    #[test]
    fn written_games_read_back_as_played() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let decks: Vec<DeckIn> = net::tests::DECKS.iter().map(|p| crate::study::load_deck(&pool, std::path::Path::new(p)).unwrap()).collect();
        let weights = net::tests::made_up_weights("written");
        let learner = format!("net-sample:{weights}");
        pilot::check(&learner, &pool).unwrap();
        let o = Options { learner: &learner, opponents: vec![("self".into(), 2), ("skilled-fast".into(), 1)], label: Some("skilled-fast"), games: 12, seed: 5, keep: 100, cap: 1500 };
        let dir = |tag: &str| std::env::temp_dir().join(format!("hillsim-selfplay-{}-{tag}", std::process::id()));
        let (one, two) = (dir("one"), dir("two"));
        run(&pool, &decks, &o, &one).unwrap();
        run(&pool, &decks, &o, &two).unwrap();
        let read = |d: &Path, name: &str| std::fs::read(d.join(name)).unwrap();
        for name in ["dec.bin", "g.bin", "elem.bin", "opt.bin", "ref.bin"] {
            assert_eq!(read(&one, name), read(&two, name), "{name}");
        }
        let (dec, g, elem, opt, refs) = (read(&one, "dec.bin"), read(&one, "g.bin"), read(&one, "elem.bin"), read(&one, "opt.bin"), read(&one, "ref.bin"));
        let rows = dec.len() / DEC;
        assert!(rows > 100 && g.len() == rows * net::NG);
        let (mut elems, mut opts) = (0usize, 0usize);
        let mut results: std::collections::HashMap<(u32, u8), i8> = std::collections::HashMap::new();
        for d in dec.chunks_exact(DEC) {
            let game = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
            assert!(d[4] < 2 && d[7] >= 2 && d[8] < d[7] && d[9] < d[7], "seat, options, chosen, label");
            assert!(d[10] == net::NONE || d[10] < d[6], "the subject is an element");
            assert_eq!(d[22], 1, "a network chose");
            assert!(game >= (1 << 31) || game_seed(o.seed, u64::from(game)) >> 63 == 1);
            let was = results.insert((game, d[4]), d[5] as i8);
            assert!(was.is_none_or(|z| z == d[5] as i8), "one result a seat a game");
            elems += usize::from(d[6]);
            opts += usize::from(d[7]);
        }
        assert_eq!(elem.len(), elems * ELEM);
        assert_eq!(opt.len(), opts * OPT);
        assert_eq!(refs.len(), opt.chunks_exact(OPT).map(|o| usize::from(o[2]) + usize::from(o[3])).sum::<usize>());
        for ((game, seat), z) in &results {
            if let Some(other) = results.get(&(*game, 1 - seat)) {
                assert_eq!(*z, -other, "game {game}");
            }
        }
        // The chance written for each choice is the one the weights give
        // the written decision.
        let scores = parity(&pool, &weights, &one, 200).unwrap();
        for (line, d) in scores.lines().zip(dec.chunks_exact(DEC)) {
            let nums: Vec<f32> = line.split(' ').skip(1).map(|x| x.parse().unwrap()).collect();
            let (value, logits) = (nums[0], &nums[1..]);
            assert_eq!(logits.len(), usize::from(d[7]));
            let total: f32 = logits.iter().map(|l| l.exp()).sum();
            let logp = (logits[usize::from(d[8])].exp() / total).ln();
            let written = f32::from_le_bytes([d[12], d[13], d[14], d[15]]);
            let written_value = f32::from_le_bytes([d[16], d[17], d[18], d[19]]);
            assert!((logp - written).abs() < 2e-3 && (value - written_value).abs() < 2e-3, "{logp} {written} {value} {written_value}");
        }
        for d in [&one, &two] {
            std::fs::remove_dir_all(d).unwrap();
        }
        std::fs::remove_file(&weights).unwrap();
    }
}
