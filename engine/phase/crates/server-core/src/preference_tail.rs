//! Revisions that only changed players' own preferences (mtg-hillengine fork).
//!
//! Stops, the passing mode and the other actor-scoped preferences
//! (`GameAction::is_actor_scoped_preference`) advance the game's revision so
//! every client gets the new state, but they change no decision anyone faces.
//! A client that reconnects sends its preferences again, and the other
//! player's next action, made against the revision before, used to be refused
//! as stale. An action made against a revision that was followed only by
//! preference changes faces the same game, so the stale-action guard lets it
//! through. Runtime only: after a restart the strict guard applies.

/// The run of preference-only revisions that ends at the game's revision, if
/// the latest revisions were all preference changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PreferenceTail {
    /// The revision before the run began.
    base: u64,
    /// The revision the run reached; `None` before any preference change.
    top: Option<u64>,
}

impl PreferenceTail {
    /// Records that a preference change alone moved the revision from
    /// `before` to `after`. It extends the run when `before` is where the run
    /// stopped; otherwise a new run starts at `before`.
    pub fn record(&mut self, before: u64, after: u64) {
        let base = if self.top == Some(before) {
            self.base
        } else {
            before
        };
        *self = Self {
            base,
            top: Some(after),
        };
    }

    /// Whether every revision after `expected`, up to `current`, was a
    /// preference change. False when any other change came after the run.
    pub fn covers(&self, expected: u64, current: u64) -> bool {
        self.top == Some(current) && self.base <= expected && expected < current
    }
}
