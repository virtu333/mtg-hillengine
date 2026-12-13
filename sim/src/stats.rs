//! Intervals. Kept small enough to check by hand.

use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
pub struct Interval {
    /// Point estimate.
    pub p: f64,
    pub lo: f64,
    pub hi: f64,
}

/// Wilson score interval, 95%. Draws count as half a win, the same as
/// the workspace does.
pub fn wilson(wins: f64, n: f64) -> Interval {
    if n <= 0.0 {
        return Interval { p: f64::NAN, lo: 0.0, hi: 1.0 };
    }
    let z = 1.96_f64;
    let z2 = z * z;
    let p = wins / n;
    let denom = 1.0 + z2 / n;
    let center = (p + z2 / (2.0 * n)) / denom;
    let half = z * ((p * (1.0 - p) / n) + z2 / (4.0 * n * n)).sqrt() / denom;
    Interval { p, lo: (center - half).max(0.0), hi: (center + half).min(1.0) }
}

/// Normal interval on the mean of per-unit scores in [0, 1]. Used for
/// seat-swapped pairs, where each pair scores 0, 0.5 or 1 for deck A and
/// the two games in a pair are not independent.
pub fn mean_interval(scores: &[f64]) -> Interval {
    let n = scores.len() as f64;
    if n < 2.0 {
        return Interval { p: scores.first().copied().unwrap_or(f64::NAN), lo: 0.0, hi: 1.0 };
    }
    let mean = scores.iter().sum::<f64>() / n;
    let var = scores.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / (n - 1.0);
    let half = 1.96 * (var / n).sqrt();
    Interval { p: mean, lo: (mean - half).max(0.0), hi: (mean + half).min(1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wilson_matches_known_values() {
        // 50 of 100: 0.404 to 0.596.
        let i = wilson(50.0, 100.0);
        assert!((i.lo - 0.4038).abs() < 1e-3 && (i.hi - 0.5962).abs() < 1e-3, "{i:?}");
        // 0 of 10: 0 to 0.278.
        let i = wilson(0.0, 10.0);
        assert!(i.lo == 0.0 && (i.hi - 0.2775).abs() < 1e-3, "{i:?}");
    }

    #[test]
    fn mean_interval_of_constant_scores_is_a_point() {
        let i = mean_interval(&[0.5; 40]);
        assert!((i.p - 0.5).abs() < 1e-12 && (i.hi - i.lo).abs() < 1e-12);
    }
}
