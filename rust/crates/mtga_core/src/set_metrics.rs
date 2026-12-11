//! Port of `src/set_metrics.py`: mean and standard deviation of a set's win
//! rates per deck color and field.
//!
//! Differences from Python:
//! - `SetMetrics(None)` is `SetMetrics::new(None, digits)`.
//! - `statistics.mean` and `pstdev` are exact in Python (fractions). Here the
//!   sums use Shewchuk's exact summation (`math.fsum`) and a two-pass
//!   deviation, which agree to within an ulp or two before the results are
//!   rounded to `digits`.
//! - `NormalDist.cdf` needs `erf`, which Rust's std lacks; it is computed from
//!   its power series (accurate to about 1e-15).
//! - `calculate_percentile` returns an error where Python raises
//!   `StatisticsError` (a zero standard deviation, such as an unknown color).
//! - A stat that is `null` in the file counts as missing (Python would raise).
//! - Python rounds with `round(x, digits)`; [`py_round`] rounds the exact
//!   binary value half to even, as Python does.
//! - Cards are scanned once to find the first card of each name; Python
//!   repeats that scan for every color and field. The results are the same.

use std::collections::HashMap;

use thiserror::Error;

use crate::card::Card;
use crate::constants::{DECK_COLORS, WIN_RATE_OPTIONS};
use crate::dataset::{Dataset, stat};
use crate::utils::normalize_color_string;

/// Python `statistics.StatisticsError`.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum StatisticsError {
    #[error("cdf() undefined when sigma is zero")]
    ZeroSigma,
}

/// Python `ColorMetrics`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ColorMetrics {
    pub mean: f64,
    pub std: f64,
    /// Distinct cards with a non-zero value for this color/field.
    pub count: usize,
}

/// Python `round(x, digits)` for floats.
pub fn py_round(x: f64, digits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{x:.digits$}").parse().unwrap_or(x)
}

/// Shewchuk's exact running sum: non-overlapping partials whose exact sum is
/// the sum of the inputs.
fn expansion(values: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let mut partials: Vec<f64> = Vec::new();
    for mut x in values {
        let mut i = 0;
        for j in 0..partials.len() {
            let mut y = partials[j];
            if x.abs() < y.abs() {
                std::mem::swap(&mut x, &mut y);
            }
            let hi = x + y;
            let lo = y - (hi - x);
            if lo != 0.0 {
                partials[i] = lo;
                i += 1;
            }
            x = hi;
        }
        partials.truncate(i);
        partials.push(x);
    }
    partials
}

/// Python `math.fsum`: the correctly rounded sum.
fn fsum(values: impl IntoIterator<Item = f64>) -> f64 {
    round_expansion(&expansion(values))
}

fn round_expansion(partials: &[f64]) -> f64 {
    let Some(mut n) = partials.len().checked_sub(1) else {
        return 0.0;
    };
    let mut hi = partials[n];
    let mut lo = 0.0;
    while n > 0 {
        let x = hi;
        n -= 1;
        let y = partials[n];
        hi = x + y;
        lo = y - (hi - x);
        if lo != 0.0 {
            break;
        }
    }
    if n > 0 && ((lo < 0.0 && partials[n - 1] < 0.0) || (lo > 0.0 && partials[n - 1] > 0.0)) {
        let y = lo * 2.0;
        let x = hi + y;
        if y == x - hi {
            hi = x;
        }
    }
    hi
}

/// Python `statistics.mean`: the exact mean, rounded once. The exact sum is
/// divided by correcting a first quotient with its exact remainder.
pub(crate) fn mean(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    let mut partials = expansion(values.iter().copied());
    let q = round_expansion(&partials) / n;
    if !q.is_finite() {
        return q;
    }
    let product = q * n;
    partials.push(-product);
    partials.push(-q.mul_add(n, -product));
    q + round_expansion(&expansion(partials)) / n
}

pub(crate) fn pstdev(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    let m = mean(values);
    let sum_sq = fsum(values.iter().map(|v| (v - m) * (v - m)));
    let sum = fsum(values.iter().map(|v| v - m));
    ((sum_sq - sum * sum / n) / n).max(0.0).sqrt()
}

/// `erf` by its power series, `2/sqrt(pi) * exp(-x^2) * sum 2^n x^(2n+1)/(2n+1)!!`
/// (all terms positive, so no cancellation).
fn erf(x: f64) -> f64 {
    let a = x.abs();
    if a > 6.0 {
        return x.signum();
    }
    let mut term = a;
    let mut sum = a;
    let mut n = 0.0;
    while term > sum * 1e-17 {
        n += 1.0;
        term *= 2.0 * a * a / (2.0 * n + 1.0);
        sum += term;
    }
    let value = 2.0 / std::f64::consts::PI.sqrt() * (-a * a).exp() * sum;
    value.min(1.0).copysign(x)
}

/// Python `NormalDist(mu, sigma).cdf(x)`.
fn normal_cdf(x: f64, mu: f64, sigma: f64) -> Result<f64, StatisticsError> {
    if sigma == 0.0 {
        return Err(StatisticsError::ZeroSigma);
    }
    Ok(0.5 * (1.0 + erf((x - mu) / (sigma * std::f64::consts::SQRT_2))))
}

/// Mean and standard deviation for a set, per field and deck color.
#[derive(Debug, Clone)]
pub struct SetMetrics {
    color_metrics: HashMap<String, HashMap<String, ColorMetrics>>,
    digits: usize,
}

impl SetMetrics {
    /// Python `SetMetrics(dataset, digits)`; `None` gives an empty set whose
    /// metrics are all zero.
    pub fn new(dataset: Option<&Dataset>, digits: usize) -> Self {
        let mut metrics = Self {
            color_metrics: HashMap::new(),
            digits,
        };
        if let Some(dataset) = dataset {
            metrics.generate_metrics(dataset);
        }
        metrics
    }

    fn entry(&self, color: &str, field: &str) -> Option<&ColorMetrics> {
        self.color_metrics.get(field)?.get(color)
    }

    /// Mean and standard deviation for a color and field, rounded to `digits`;
    /// `(0.0, 0.0)` when unknown.
    pub fn get_metrics(&self, color: &str, field: &str) -> (f64, f64) {
        let (mean, std) = self
            .entry(color, field)
            .map_or((0.0, 0.0), |m| (m.mean, m.std));
        (py_round(mean, self.digits), py_round(std, self.digits))
    }

    /// Number of distinct cards behind `get_metrics(color, field)`.
    pub fn get_sample_count(&self, color: &str, field: &str) -> usize {
        self.entry(color, field).map_or(0, |m| m.count)
    }

    /// Percentile of `winrate` under the normal distribution of the (rounded)
    /// metrics for `colors` and `field`.
    pub fn calculate_percentile(
        &self,
        winrate: f64,
        colors: &str,
        field: &str,
    ) -> Result<f64, StatisticsError> {
        let (mean, std) = self.get_metrics(colors, field);
        Ok(py_round(normal_cdf(winrate, mean, std)? * 100.0, 2))
    }

    /// Computes the metrics of every supported color and win rate field.
    pub fn generate_metrics(&mut self, dataset: &Dataset) {
        let unique = unique_named_cards(dataset);
        for field in WIN_RATE_OPTIONS {
            let mut by_color = HashMap::new();
            for color in DECK_COLORS {
                by_color.insert(
                    (*color).to_string(),
                    self.metrics_for(color, field, &unique),
                );
            }
            self.color_metrics.insert((*field).to_string(), by_color);
        }
    }

    /// Python `generate_color_metrics`.
    pub fn generate_color_metrics(
        &self,
        color: &str,
        field: &str,
        dataset: &Dataset,
    ) -> ColorMetrics {
        self.metrics_for(color, field, &unique_named_cards(dataset))
    }

    fn metrics_for(&self, color: &str, field: &str, unique: &[&Card]) -> ColorMetrics {
        let std_color = normalize_color_string(color);
        let values: Vec<f64> = unique
            .iter()
            .filter_map(|card| {
                let value = stat(card.deck_colors.get(&std_color)?, field)?;
                // Only real data points: an empty metric stays empty.
                (value != 0.0).then(|| py_round(value, self.digits))
            })
            .collect();
        if values.is_empty() {
            return ColorMetrics::default();
        }
        ColorMetrics {
            mean: mean(&values),
            std: pstdev(&values),
            count: values.len(),
        }
    }
}

/// The first card of each name, in file order; nameless cards are skipped.
fn unique_named_cards(dataset: &Dataset) -> Vec<&Card> {
    let mut seen = std::collections::HashSet::new();
    dataset
        .get_card_ratings()
        .values()
        .map(|c| &**c)
        .filter(|c| !c.name_or_empty().is_empty() && seen.insert(c.name_or_empty()))
        .collect()
}

impl crate::card_logic::SetMetricsSource for SetMetrics {
    fn get_metrics(&self, color: &str, field: &str) -> (f64, f64) {
        SetMetrics::get_metrics(self, color, field)
    }

    fn get_sample_count(&self, color: &str, field: &str) -> i64 {
        SetMetrics::get_sample_count(self, color, field) as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_matches_python() {
        assert_eq!(py_round(2.675, 2), 2.67);
        assert_eq!(py_round(0.125, 2), 0.12);
        assert_eq!(py_round(0.375, 2), 0.38);
        assert_eq!(py_round(55.755, 1), 55.8);
        assert_eq!(py_round(-0.0004, 2), 0.0);
        assert_eq!(py_round(f64::INFINITY, 2), f64::INFINITY);
    }

    #[test]
    fn fsum_is_exact() {
        assert_eq!(fsum([0.1; 10]), 1.0);
        assert_eq!(fsum([1e100, 1.0, -1e100]), 1.0);
        assert_eq!(fsum([]), 0.0);
    }

    #[test]
    fn statistics_helpers() {
        assert_eq!(mean(&[1.0, 2.0, 3.0, 4.0]), 2.5);
        assert!((pstdev(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]) - 2.0).abs() < 1e-15);
        assert_eq!(pstdev(&[5.0]), 0.0);
    }

    #[test]
    fn erf_and_cdf_values() {
        assert!((erf(0.5) - 0.520_499_877_813_046_5).abs() < 1e-15);
        assert!((erf(-1.0) + 0.842_700_792_949_714_9).abs() < 1e-15);
        assert!((erf(3.0) - 0.999_977_909_503_001_4).abs() < 1e-15);
        assert_eq!(erf(0.0), 0.0);
        assert_eq!(erf(10.0), 1.0);
        assert_eq!(normal_cdf(50.0, 50.0, 4.0), Ok(0.5));
        assert_eq!(normal_cdf(1.0, 0.0, 0.0), Err(StatisticsError::ZeroSigma));
    }
}
