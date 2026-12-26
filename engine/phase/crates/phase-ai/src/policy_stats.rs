//! Fork: counts of what each tactical policy said, for measurement runs.
//!
//! Off unless [`enable`] was called (the `ai-ablate` tool does); the registry
//! then records every verdict on the thread that asked for it, and the thread
//! that played a game collects its counts with [`take`]. A policy that never
//! speaks in a set of games cannot change them, so these counts say which
//! policies are worth an ablation run at all.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::policies::context::SearchDepth;
use crate::policies::registry::{PolicyId, PolicyVerdict};

static ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static COUNTS: RefCell<BTreeMap<String, PolicyCounts>> = const { RefCell::new(BTreeMap::new()) };
}

/// What one policy said over a run, split by where in the search it was asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PolicyCounts {
    /// Verdicts given on a candidate the AI could commit to.
    pub root_calls: u64,
    /// Root verdicts with a non-zero score.
    pub root_scored: u64,
    pub root_rejects: u64,
    /// Sum of the absolute root scores, after scaling.
    pub root_abs_delta: f64,
    /// Verdicts given inside the search.
    pub lookahead_calls: u64,
    pub lookahead_scored: u64,
    pub lookahead_rejects: u64,
}

impl PolicyCounts {
    pub fn add(&mut self, other: &PolicyCounts) {
        self.root_calls += other.root_calls;
        self.root_scored += other.root_scored;
        self.root_rejects += other.root_rejects;
        self.root_abs_delta += other.root_abs_delta;
        self.lookahead_calls += other.lookahead_calls;
        self.lookahead_scored += other.lookahead_scored;
        self.lookahead_rejects += other.lookahead_rejects;
    }
}

/// Start counting, on every thread, for the rest of the process.
pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(crate) fn record(id: PolicyId, depth: SearchDepth, verdict: &PolicyVerdict) {
    COUNTS.with_borrow_mut(|counts| {
        let entry = counts.entry(format!("{id:?}")).or_default();
        match (depth, verdict) {
            (SearchDepth::Root, PolicyVerdict::Reject { .. }) => {
                entry.root_calls += 1;
                entry.root_rejects += 1;
            }
            (SearchDepth::Root, PolicyVerdict::Score { delta, .. }) => {
                entry.root_calls += 1;
                if *delta != 0.0 {
                    entry.root_scored += 1;
                    entry.root_abs_delta += delta.abs();
                }
            }
            (SearchDepth::Lookahead, PolicyVerdict::Reject { .. }) => {
                entry.lookahead_calls += 1;
                entry.lookahead_rejects += 1;
            }
            (SearchDepth::Lookahead, PolicyVerdict::Score { delta, .. }) => {
                entry.lookahead_calls += 1;
                if *delta != 0.0 {
                    entry.lookahead_scored += 1;
                }
            }
        }
    });
}

/// This thread's counts since the last call, by policy name.
pub fn take() -> BTreeMap<String, PolicyCounts> {
    COUNTS.with_borrow_mut(std::mem::take)
}
