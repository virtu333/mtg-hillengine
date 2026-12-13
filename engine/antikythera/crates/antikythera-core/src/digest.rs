//! A digest of the game state for replay checkpoints.
//!
//! A game record that carries digests at a few action indices lets a
//! replay on another machine or another build report the first point
//! where it went a different way, instead of only a different winner.
//!
//! The digest covers what decides the rest of the game and is cheap to
//! read: turn, step, active and priority players, the result, the state
//! version counter (bumped on every change), the random stream position,
//! each player's life, counters, and zones in order, and each object on
//! the battlefield and the stack with its card, controller, tapped state,
//! damage, counters, and attachment. It is not every field of
//! `GameState`; two states with the same digest can still differ in
//! bookkeeping the digest leaves out, though the version counter makes a
//! silent difference unlikely.
//!
//! The hash is FNV-1a over fixed-width little-endian integers, so it is
//! the same on every platform and build.

use slotmap::Key;

use crate::ids::ObjId;
use crate::state::{GameResult, GameState};

struct Fnv(u64);

impl Fnv {
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    fn bytes(&mut self, b: &[u8]) {
        for x in b {
            self.0 ^= u64::from(*x);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    fn obj(&mut self, state: &GameState, id: ObjId) {
        self.u64(id.data().as_ffi());
        if let Some(o) = state.objects.get(id) {
            self.u64(u64::from(o.def.0));
            self.u64(u64::from(o.card.0));
        }
    }

    fn zone(&mut self, state: &GameState, ids: &[ObjId]) {
        self.u64(ids.len() as u64);
        for id in ids {
            self.obj(state, *id);
        }
    }
}

/// The state digest described in the module documentation.
#[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)] // bit patterns: life, and the two halves of the stream position
pub fn state_digest(state: &GameState) -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    h.u64(state.version);
    h.u64(u64::from(state.turn_number));
    h.u64(state.step as u64);
    h.u64(u64::from(state.active_player.0));
    h.u64(u64::from(state.priority.0));
    h.u64(match state.result {
        None => 0,
        Some(GameResult::Draw) => 1,
        Some(GameResult::Win { winner }) => 2 + u64::from(winner.0),
    });
    let pos = state.rng.get_word_pos();
    h.u64(pos as u64);
    h.u64((pos >> 64) as u64);
    for p in &state.players {
        h.u64(p.life as u64);
        h.u64(u64::from(p.poison));
        h.u64(u64::from(p.energy));
        h.u64(u64::from(p.mulligans_taken));
        h.u64(u64::from(p.lost.is_some()));
        h.zone(state, &p.library);
        h.zone(state, &p.hand);
        h.zone(state, &p.graveyard);
        h.zone(state, &p.exile);
    }
    for ids in [&state.battlefield, &state.stack] {
        h.u64(ids.len() as u64);
        for id in ids {
            h.obj(state, *id);
            if let Some(o) = state.objects.get(*id) {
                h.u64(u64::from(o.controller.0));
                h.u64(u64::from(o.tapped));
                h.u64(u64::from(o.damage));
                h.u64(o.attached_to.map_or(0, |a| a.data().as_ffi()));
                h.u64(o.counters.len() as u64);
                for (kind, n) in &o.counters {
                    h.bytes(format!("{kind:?}").as_bytes());
                    h.u64(u64::from(*n));
                }
            }
        }
    }
    h.0
}
