//! Fork: preset values an AI label can override for a measurement.
//!
//! `ai-ablate` compares two labels on the same games, so every knob here can
//! be measured without a rebuild: `Medium+read=standard+temp=0.3+p.risk=0.8`.
//! Every key is for measuring; no table bot carries one.
//!
//! | key | sets |
//! |---|---|
//! | `temp` | selection temperature |
//! | `depth`, `nodes`, `branch`, `rollout`, `samples` | search size |
//! | `clock` | `off` leaves the damage race out of the evaluation ([`DamageClock`]) |
//! | `forced` | `free` stops charging search depth for forced steps inside a move ([`ForcedMoves`]) |
//! | `arch` | `flat` gives every deck type the fitted weights ([`ArchetypeMultipliers::FLAT`]); `upstream` is the preset |
//! | `p.risk`, `p.patience`, `p.stabilize`, `p.floor`, `p.trick`, `p.nofollow` | [`AiProfile`] |
//! | `combat` | `1` turns the combat lookahead on |
//! | `w.life`, `w.presence`, `w.power`, `w.toughness`, `w.hand`, `w.zone`, `w.cards`, `w.synergy`, `w.aggression` | multiplies that evaluation weight in every phase |

use crate::config::{AiConfig, DamageClock, ForcedMoves};
use crate::deck_profile::ArchetypeMultipliers;
use crate::eval::EvalWeights;

/// `None` keeps the preset's value.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Overrides {
    pub temperature: Option<f64>,
    pub max_depth: Option<u32>,
    pub max_nodes: Option<u32>,
    pub max_branching: Option<u32>,
    pub rollout_depth: Option<u32>,
    pub rollout_samples: Option<u32>,
    pub damage_clock: Option<DamageClock>,
    pub forced_moves: Option<ForcedMoves>,
    pub risk_tolerance: Option<f64>,
    pub interaction_patience: Option<f64>,
    pub stabilize_bias: Option<f64>,
    pub offclock_attack_ev_floor: Option<f64>,
    pub trick_risk_scale: Option<f64>,
    pub no_follow_up_downside_mult: Option<f64>,
    pub combat_lookahead: Option<bool>,
    pub archetypes: Option<ArchetypeWeights>,
    pub weights: WeightFactors,
}

/// Which deck-type multipliers scale the evaluation weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchetypeWeights {
    /// [`ArchetypeMultipliers::FLAT`].
    Flat,
    /// Upstream's hand-set table ([`ArchetypeMultipliers::default`]), the
    /// preset.
    Upstream,
}

/// Multipliers on the evaluation weights; `None` is 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WeightFactors {
    pub life: Option<f64>,
    pub aggression: Option<f64>,
    pub board_presence: Option<f64>,
    pub board_power: Option<f64>,
    pub board_toughness: Option<f64>,
    pub hand_size: Option<f64>,
    pub zone_quality: Option<f64>,
    pub card_advantage: Option<f64>,
    pub synergy: Option<f64>,
}

impl WeightFactors {
    fn apply(self, weights: &mut EvalWeights) {
        let scale = |weight: &mut f64, factor: Option<f64>| {
            if let Some(factor) = factor {
                *weight *= factor;
            }
        };
        scale(&mut weights.life, self.life);
        scale(&mut weights.aggression, self.aggression);
        scale(&mut weights.board_presence, self.board_presence);
        scale(&mut weights.board_power, self.board_power);
        scale(&mut weights.board_toughness, self.board_toughness);
        scale(&mut weights.hand_size, self.hand_size);
        scale(&mut weights.zone_quality, self.zone_quality);
        scale(&mut weights.card_advantage, self.card_advantage);
        scale(&mut weights.synergy, self.synergy);
    }
}

impl Overrides {
    /// Record `key=value`; a key or value this does not know changes nothing.
    /// Whether `key=value` is an option this module sets. A measurement
    /// checks its labels with this, so that a mistyped option does not
    /// compare a setting with itself.
    pub fn reads(key: &str, value: &str) -> bool {
        let mut read = Self::default();
        read.set(key, value);
        read != Self::default()
    }

    pub fn set(&mut self, key: &str, value: &str) {
        // A negative temperature would prefer the worst move.
        let number = value.parse::<f64>().ok().filter(|n| *n >= 0.0);
        let count = value.parse::<u32>().ok();
        match key {
            "temp" => self.temperature = number,
            "depth" => self.max_depth = count,
            "nodes" => self.max_nodes = count,
            "branch" => self.max_branching = count,
            "rollout" => self.rollout_depth = count,
            "samples" => self.rollout_samples = count,
            "clock" => {
                self.damage_clock = match value {
                    "off" => Some(DamageClock::Ignored),
                    "on" => Some(DamageClock::Priced),
                    _ => None,
                }
            }
            "forced" => {
                self.forced_moves = match value {
                    "charged" => Some(ForcedMoves::Charged),
                    "free" => Some(ForcedMoves::Free),
                    _ => None,
                }
            }
            "p.risk" => self.risk_tolerance = number,
            "p.patience" => self.interaction_patience = number,
            "p.stabilize" => self.stabilize_bias = number,
            "p.floor" => self.offclock_attack_ev_floor = number,
            "p.trick" => self.trick_risk_scale = number,
            "p.nofollow" => self.no_follow_up_downside_mult = number,
            "combat" => self.combat_lookahead = count.map(|on| on != 0),
            "arch" => {
                self.archetypes = match value {
                    "flat" => Some(ArchetypeWeights::Flat),
                    "upstream" => Some(ArchetypeWeights::Upstream),
                    _ => None,
                }
            }
            "w.life" => self.weights.life = number,
            "w.aggression" => self.weights.aggression = number,
            "w.presence" => self.weights.board_presence = number,
            "w.power" => self.weights.board_power = number,
            "w.toughness" => self.weights.board_toughness = number,
            "w.hand" => self.weights.hand_size = number,
            "w.zone" => self.weights.zone_quality = number,
            "w.cards" => self.weights.card_advantage = number,
            "w.synergy" => self.weights.synergy = number,
            _ => {}
        }
    }

    pub fn apply(self, config: &mut AiConfig) {
        let set = |slot: &mut f64, value: Option<f64>| {
            if let Some(value) = value {
                *slot = value;
            }
        };
        let set_count = |slot: &mut u32, value: Option<u32>| {
            if let Some(value) = value {
                *slot = value;
            }
        };
        set(&mut config.temperature, self.temperature);
        set_count(&mut config.search.max_depth, self.max_depth);
        set_count(&mut config.search.max_nodes, self.max_nodes);
        set_count(&mut config.search.max_branching, self.max_branching);
        set_count(&mut config.search.rollout_depth, self.rollout_depth);
        set_count(&mut config.search.rollout_samples, self.rollout_samples);
        if let Some(damage_clock) = self.damage_clock {
            config.damage_clock = damage_clock;
        }
        if let Some(forced_moves) = self.forced_moves {
            config.forced_moves = forced_moves;
        }
        set(&mut config.profile.risk_tolerance, self.risk_tolerance);
        set(
            &mut config.profile.interaction_patience,
            self.interaction_patience,
        );
        set(&mut config.profile.stabilize_bias, self.stabilize_bias);
        set(
            &mut config.profile.offclock_attack_ev_floor,
            self.offclock_attack_ev_floor,
        );
        set(&mut config.profile.trick_risk_scale, self.trick_risk_scale);
        set(
            &mut config.profile.no_follow_up_downside_mult,
            self.no_follow_up_downside_mult,
        );
        if let Some(on) = self.combat_lookahead {
            config.combat_lookahead = on;
        }
        match self.archetypes {
            Some(ArchetypeWeights::Flat) => {
                config.archetype_multipliers = ArchetypeMultipliers::FLAT
            }
            Some(ArchetypeWeights::Upstream) => {
                config.archetype_multipliers = ArchetypeMultipliers::default();
            }
            None => {}
        }
        self.weights.apply(&mut config.weights.early);
        self.weights.apply(&mut config.weights.mid);
        self.weights.apply(&mut config.weights.late);
    }
}
