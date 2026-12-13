//! Run time with a huge board: hundreds of creatures blocking one
//! attacker, declared one block at a time (the incremental declaration
//! offers every possible next block, and judges each).

use std::sync::Arc;
use std::time::{Duration, Instant};

use antikythera_dsl::builtin_pool;

/// Six hundred Bears block one Memnite. Judging a possible next block
/// once counted, for each block, the blocks of its attacker (quadratic
/// in the blocks, so quartic over the declaration): a game with
/// thousands of tokens spent seconds in one declaration. Timed in a
/// release build only; the bound is generous (four hundred Bears took
/// 1.7 s and now 0.2 s; six hundred, about 8 s by that growth, now 0.5 s).
#[test]
#[cfg_attr(debug_assertions, ignore = "timed: release build only")]
fn six_hundred_blockers_declare_quickly() {
    const N: usize = 600;
    let mut text = format!(
        "scenario \"{N} Bears block one Memnite\" {{\n  battlefield A: {N} \"Grizzly Bears\"\n  \
         battlefield B: \"Memnite\"\n  start turn 2 B\n  turn 2 B: attack \"Memnite\"\n"
    );
    for _ in 0..N {
        text.push_str("  turn 2 A: block \"Memnite\" with \"Grizzly Bears\"\n");
    }
    text.push_str(
        "  run_to turn 2 postcombat_main\n  assert graveyard B contains \"Memnite\"\n}\n",
    );
    let pool = Arc::new(builtin_pool());
    let parsed = antikythera_scenario::parse(&text).expect("scenario parses");
    let start = Instant::now();
    let r = antikythera_scenario::run(&pool, &parsed[0]);
    let took = start.elapsed();
    if let Some(f) = r.failure {
        panic!("line {}: {}", f.line, f.message);
    }
    assert!(
        took < Duration::from_secs(4),
        "{N} blocks took {took:?} to declare"
    );
}
