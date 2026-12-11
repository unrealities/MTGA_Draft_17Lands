//! Port of `src/advisor/engine.py`: the pick advisor ("Compositional Brain").
//!
//! Differences from Python:
//! - The advisor only calls `set_metrics.get_metrics("All Decks", "gihwr")`, so
//!   the constructor takes any [`MetricsProvider`] (implemented for
//!   [`SetMetrics`]) instead of a `SetMetrics` object. Python's tests pass a
//!   mock; Rust tests pass [`FixedMetrics`]. The engine calls nothing from
//!   `deck_scorer` or `deck_builder`.
//! - Cards are [`Card`]s. A stat that is `null` in the data counts as missing
//!   (Python would raise inside its `try` and skip or zero the card).
//! - Private methods lose their leading underscore (`calculate_castability_v5`,
//!   `calculate_weighted_score`, ...) and are `pub` so tests can reach them;
//!   Python's default arguments become explicit parameters.
//! - `pool_metrics` is a [`PoolMetrics`] struct instead of a dict, and
//!   `TOTAL_PICKS` and the other class constants are associated consts.
//! - Python wraps each card of `evaluate_pack` in `try/except` and skips it on
//!   an error; with typed cards nothing in that body can fail, so there is no
//!   such guard. The `KeyError` skip in `identify_main_colors` (a card color
//!   outside WUBRG) is kept.
//! - `statistics.mean`/`pstdev` use the exact-sum versions from `set_metrics`.

use std::collections::HashMap;

use indexmap::IndexMap;

use crate::advisor::mana_base::{count_fixing, is_castable};
use crate::advisor::schema::Recommendation;
use crate::card::Card;
use crate::card_utils::get_functional_cmc;
use crate::constants;
use crate::mana_cost::{ColorOptions, off_color_requirements};
use crate::set_metrics::{SetMetrics, mean, pstdev, py_round};
use crate::utils::normalize_color_string;

/// What the advisor needs from `SetMetrics`: Python's
/// `get_metrics(color, field) -> (mean, std)`.
pub trait MetricsProvider {
    fn get_metrics(&self, color: &str, field: &str) -> (f64, f64);
}

impl MetricsProvider for SetMetrics {
    fn get_metrics(&self, color: &str, field: &str) -> (f64, f64) {
        SetMetrics::get_metrics(self, color, field)
    }
}

/// A fixed `(mean, std)` for every color and field (the Python tests' mock).
#[derive(Debug, Clone, Copy)]
pub struct FixedMetrics(pub f64, pub f64);

impl MetricsProvider for FixedMetrics {
    fn get_metrics(&self, _color: &str, _field: &str) -> (f64, f64) {
        (self.0, self.1)
    }
}

/// Python's `pool_metrics` dict.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PoolMetrics {
    pub early_plays: i64,
    pub hard_removal_count: i64,
    pub fixing_count: i64,
    pub off_color_playables: i64,
    pub creature_count: i64,
}

#[derive(Debug, Clone)]
pub struct DraftAdvisor {
    pub pool: Vec<Card>,
    pub global_mean: f64,
    pub global_std: f64,
    pub main_colors: Vec<String>,
    pub color_counts: IndexMap<String, i64>,
    pub main_archetype: String,
    pub active_colors: Vec<String>,
    pub fixing_map: IndexMap<String, i64>,
    pub pool_metrics: PoolMetrics,
}

fn all_decks_stat(card: &Card, field: fn(&crate::card::DeckColorStats) -> Option<f64>) -> f64 {
    card.stats("All Decks").and_then(field).unwrap_or(0.0)
}

fn gihwr(card: &Card) -> f64 {
    all_decks_stat(card, |s| s.gihwr)
}

impl DraftAdvisor {
    pub const TOTAL_PICKS: i64 = 45;
    pub const TARGET_EARLY_PLAYS: i64 = 7;
    pub const TARGET_HARD_REMOVAL: i64 = 3;
    pub const BOMB_Z_SCORE: f64 = 1.5;
    pub const IWD_PREMIUM_THRESHOLD: f64 = 4.5;
    // The archetype weight starts at ARCH_WEIGHT_START and grows by
    // ARCH_WEIGHT_RAMP over ARCH_RAMP_PICKS picks (see engine.py).
    pub const ARCH_RAMP_PICKS: i64 = 15;
    pub const ARCH_WEIGHT_START: f64 = 0.6;
    pub const ARCH_WEIGHT_RAMP: f64 = 0.7;
    /// Name the archetype in a card's reasons once it moves its score this much.
    pub const ARCH_REASON_POINTS: f64 = 5.0;

    pub fn new<M: MetricsProvider + ?Sized>(set_metrics: &M, taken_cards: Vec<Card>) -> Self {
        let (mut global_mean, mut global_std) = set_metrics.get_metrics("All Decks", "gihwr");
        if global_mean <= 0.0 {
            global_mean = 54.0;
        }
        if global_std <= 0.0 {
            global_std = 4.0;
        }
        let mut advisor = Self {
            pool: taken_cards,
            global_mean,
            global_std,
            main_colors: Vec::new(),
            color_counts: IndexMap::new(),
            main_archetype: String::new(),
            active_colors: Vec::new(),
            fixing_map: IndexMap::new(),
            pool_metrics: PoolMetrics::default(),
        };
        let (main_colors, color_counts) = advisor.identify_main_colors();
        advisor.main_archetype = if main_colors.len() >= 2 {
            normalize_color_string(&main_colors[..2].concat())
        } else {
            "All Decks".to_string()
        };
        advisor.active_colors = main_colors.clone();
        advisor.main_colors = main_colors;
        advisor.color_counts = color_counts;
        advisor.fixing_map = count_fixing(&advisor.pool);
        advisor.pool_metrics = advisor.analyze_pool();
        advisor
    }

    /// Python: `evaluate_pack(pack_cards, current_pick, current_pack=1,
    /// cards_per_pick=1, number_of_players=8)`.
    pub fn evaluate_pack(
        &self,
        pack_cards: &[Card],
        current_pick: i64,
        current_pack: i64,
        cards_per_pick: i64,
        number_of_players: i64,
    ) -> Vec<Recommendation> {
        if pack_cards.is_empty() {
            return Vec::new();
        }
        let safe_pick = current_pick.clamp(1, Self::TOTAL_PICKS);
        let pack_number = current_pack.max(1);
        // Progress as cards removed, not passing rounds.
        let effective_pick = (safe_pick - 1) * cards_per_pick.max(1) + 1;

        let pack_wrs: Vec<f64> = pack_cards
            .iter()
            .map(gihwr)
            .filter(|wr| *wr > 0.0)
            .collect();
        let pack_mean = if pack_wrs.is_empty() {
            self.global_mean
        } else {
            mean(&pack_wrs)
        };
        let mut pack_std = if pack_wrs.len() > 1 {
            pstdev(&pack_wrs)
        } else {
            self.global_std
        };
        if pack_std <= 0.0 {
            pack_std = self.global_std;
        }

        let mut sorted: Vec<&Card> = pack_cards.iter().collect();
        sorted.sort_by(|a, b| {
            gihwr(b)
                .partial_cmp(&gihwr(a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let pack_ranks: HashMap<String, usize> = sorted
            .iter()
            .enumerate()
            .map(|(i, c)| (card_name(c), i))
            .collect();

        let mut recommendations = Vec::new();
        for card in pack_cards {
            let name = card_name(card);
            let raw_gihwr = gihwr(card);
            let raw_iwd = all_decks_stat(card, |s| s.iwd);
            let mut reasons: Vec<String> = Vec::new();

            // STEP 1: blended base score
            let mut base_score = self.calculate_weighted_score(card, effective_pick);

            // STEP 2: bomb detection
            let z_score = (raw_gihwr - pack_mean) / pack_std;
            let iwd_mult = if raw_iwd > Self::IWD_PREMIUM_THRESHOLD && z_score > 1.0 {
                1.15
            } else {
                1.0
            };
            let power_bonus = if z_score > 0.5 {
                (z_score * 10.0 * iwd_mult).max(0.0)
            } else {
                0.0
            };

            // STEP 3: lane
            let arch_points = base_score - self.score_from_wr(raw_gihwr);
            if arch_points.abs() >= Self::ARCH_REASON_POINTS {
                let word = if arch_points > 0.0 { "Better" } else { "Worse" };
                reasons.push(format!(
                    "{word} in {} ({arch_points:+.1})",
                    self.main_archetype
                ));
            }
            let is_on_lane = is_castable(card, &self.main_colors, true);
            if self.main_colors.len() >= 2 && is_on_lane {
                base_score *= 1.1;
            }

            // STEP 4: castability
            let (cast_mult, cast_reason) =
                self.calculate_castability_v5(card, pack_number, effective_pick, z_score);
            if !cast_reason.is_empty() {
                reasons.push(cast_reason);
            }

            // STEP 5: composition and synergies
            let (role_mult, role_reason) = self.calculate_composition_bonus(card, pack_number);
            if !role_reason.is_empty() {
                reasons.push(role_reason);
            }

            // STEP 6: wheel chance (shown, not scored)
            let rank_in_pack = pack_ranks.get(&name).copied().unwrap_or(99);
            let wheel_pct = self.wheel_chance(
                card,
                safe_pick,
                rank_in_pack,
                Some(pack_cards.len()),
                cards_per_pick,
                number_of_players,
            );

            let mut final_score = (base_score + power_bonus) * cast_mult * role_mult;

            let is_basic_land = constants::BASIC_LANDS.contains(&name.as_str())
                || (card.types.iter().any(|t| t == "Basic")
                    && card.types.iter().any(|t| t == "Land"));
            if is_basic_land {
                final_score = 0.0;
                reasons = if pack_cards.len() == 1 {
                    vec!["This is the only available option.".to_string()]
                } else {
                    vec!["Basic Land (Skip)".to_string()]
                };
            }
            if iwd_mult > 1.0 && final_score > 0.0 {
                reasons.insert(0, "TRUE BOMB (High IWD)".to_string());
            }

            recommendations.push(Recommendation {
                card_name: name,
                contextual_score: py_round(final_score.max(0.0), 1),
                z_score: py_round(z_score, 2),
                wheel_chance: wheel_pct,
                reasoning: reasons,
                is_elite: !is_basic_land && z_score >= Self::BOMB_Z_SCORE && cast_mult > 0.4,
                tags: card.tags.clone(),
            });
        }

        recommendations.sort_by(|a, b| {
            b.contextual_score
                .partial_cmp(&a.contextual_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        recommendations
    }

    /// Python: `_identify_main_colors()`.
    pub fn identify_main_colors(&self) -> (Vec<String>, IndexMap<String, i64>) {
        let mut color_weights: IndexMap<String, f64> = constants::CARD_COLORS
            .iter()
            .map(|c| (c.to_string(), 0.0))
            .collect();
        let mut color_counts: IndexMap<String, i64> = constants::CARD_COLORS
            .iter()
            .map(|c| (c.to_string(), 0))
            .collect();
        let playable_threshold = self.global_mean - self.global_std;
        let total_pool_size = self.pool.len();
        for (idx, c) in self.pool.iter().enumerate() {
            let wr = gihwr(c);
            if !c.types.iter().any(|t| t == "Land") {
                let mut key_error = false;
                for col in &c.colors {
                    match color_counts.get_mut(col) {
                        Some(n) => *n += 1,
                        None => {
                            // Python: KeyError, caught by the bare except; the
                            // card is skipped.
                            key_error = true;
                            break;
                        }
                    }
                }
                if key_error {
                    continue;
                }
            }
            if wr < playable_threshold {
                continue;
            }
            let base_points = (1.0 + 2.0 * ((wr - self.global_mean) / self.global_std)).max(0.2);
            let recency_mult = 1.0 + (2.0 * (idx as f64 / total_pool_size.max(1) as f64));
            for color in &c.colors {
                if let Some(w) = color_weights.get_mut(color) {
                    *w += base_points * recency_mult;
                }
            }
        }
        let mut sorted_w: Vec<(&String, f64)> =
            color_weights.iter().map(|(k, v)| (k, *v)).collect();
        sorted_w.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let total_counts: i64 = color_counts.values().sum();
        let mut main_colors: Vec<String> = Vec::new();
        if total_pool_size >= 15 && total_counts > 5 {
            let threshold = total_counts as f64 * 0.15;
            let mut by_count: Vec<(&String, i64)> =
                color_counts.iter().map(|(k, v)| (k, *v)).collect();
            by_count.sort_by_key(|a| std::cmp::Reverse(a.1));
            let leader_set: Vec<&String> = by_count
                .iter()
                .take(2)
                .filter(|(_, v)| *v > 0)
                .map(|(k, _)| *k)
                .collect();
            for (col, _) in &sorted_w {
                if leader_set.contains(col) || color_counts[*col] as f64 >= threshold {
                    main_colors.push((*col).clone());
                }
            }
        } else {
            for (col, weight) in &sorted_w {
                if *weight >= 2.5 {
                    main_colors.push((*col).clone());
                }
            }
        }
        main_colors.truncate(3);
        (main_colors, color_counts)
    }

    /// Python: `_analyze_pool()`.
    pub fn analyze_pool(&self) -> PoolMetrics {
        let mut m = PoolMetrics::default();
        for c in &self.pool {
            let cmc = get_functional_cmc(c);
            let has_tag = |t: &str| c.tags.iter().any(|x| x == t);
            let is_type = |t: &str| c.types.iter().any(|x| x == t);

            if is_type("Creature") {
                m.creature_count += 1;
                if cmc <= 2 {
                    m.early_plays += 1;
                }
            }
            if has_tag("removal") {
                m.hard_removal_count += 1;
                if cmc <= 2 && !is_type("Creature") {
                    m.early_plays += 1;
                }
            }
            if has_tag("fixing_ramp") || (is_type("Land") && c.colors.len() > 1) {
                m.fixing_count += 1;
            }
            let wr = gihwr(c);
            let is_off_color = !self.main_colors.is_empty()
                && !c.colors.is_empty()
                && !is_castable(c, &self.main_colors, true);
            if is_off_color && wr > (self.global_mean - self.global_std) {
                m.off_color_playables += 1;
            }
        }
        m
    }

    /// Python: `_calculate_composition_bonus(card, pack)`.
    pub fn calculate_composition_bonus(&self, card: &Card, pack: i64) -> (f64, String) {
        let cmc = get_functional_cmc(card);
        let has_tag = |t: &str| card.tags.iter().any(|x| x == t);
        let is_type = |t: &str| card.types.iter().any(|x| x == t);
        let pm = &self.pool_metrics;
        let per_pool = Self::TOTAL_PICKS as f64 / self.pool.len().max(1) as f64;

        // 1. Creature quota
        if pack >= 2 && is_type("Creature") {
            let projected_creatures = pm.creature_count as f64 * per_pool;
            if projected_creatures < 13.0 {
                return (1.25, "Critical: Needs Creatures".into());
            }
        }

        // 2. Fixing hunger
        if is_type("Land") || has_tag("fixing_ramp") {
            if pack >= 2 && pm.off_color_playables > 0 && pm.fixing_count <= pm.off_color_playables
            {
                return (1.4, "Critical: Needs Fixing".into());
            }
            return (1.0, String::new());
        }

        // 3. Removal check
        if has_tag("removal") && pack >= 2 && pm.hard_removal_count < Self::TARGET_HARD_REMOVAL {
            return (1.3, "Critical: Needs Removal".into());
        }

        // 4. Early interaction
        if cmc <= 2 && (is_type("Creature") || has_tag("removal")) {
            let projected = pm.early_plays as f64 * per_pool;
            if projected < Self::TARGET_EARLY_PLAYS as f64 {
                return if pack >= 2 {
                    (
                        1.0 + 0.5_f64.min((Self::TARGET_EARLY_PLAYS as f64 - projected) * 0.15),
                        "Critical: Needs 2-Drops".into(),
                    )
                } else {
                    (1.1, "Curve Foundation".into())
                };
            }
        }
        (1.0, String::new())
    }

    /// Python: `_calculate_castability_v5(card, pack, pick, z_score)`.
    pub fn calculate_castability_v5(
        &self,
        card: &Card,
        pack: i64,
        _pick: i64,
        z_score: f64,
    ) -> (f64, String) {
        let top_2_lane = &self.main_colors[..self.main_colors.len().min(2)];

        let off_color: Vec<ColorOptions> = off_color_requirements(card, top_2_lane);
        let is_on_lane = off_color.is_empty();
        // Without a printed cost the pip count is unknown; keep the one-pip guess.
        let off_color_pips = if !card.mana_cost.is_empty() {
            off_color.len()
        } else {
            off_color.len().min(1)
        };

        // Pack 1 has no off-color penalty: the lane is still forming.
        if pack == 1 {
            return (1.0, String::new());
        }

        if !is_on_lane {
            let fixing_count = self.pool_metrics.fixing_count;
            if pack >= 2 && off_color_pips >= 2 && fixing_count < 2 {
                return (0.01, "Uncastable (Double Pip)".into());
            }

            // AND across symbols, OR within each hybrid symbol.
            let has_specific_fixing = off_color.iter().all(|options| {
                options.iter().any(|c| {
                    self.fixing_map
                        .get(c.to_string().as_str())
                        .copied()
                        .unwrap_or(0)
                        > 0
                })
            });

            let is_premium_removal = card.tags.iter().any(|t| t == "removal") && z_score >= 1.0;

            if z_score >= Self::BOMB_Z_SCORE || is_premium_removal {
                if off_color_pips == 1 {
                    if has_specific_fixing || fixing_count >= if pack == 3 { 4 } else { 3 } {
                        let reason = if z_score >= Self::BOMB_Z_SCORE {
                            "Bomb Splash"
                        } else {
                            "Premium Removal Splash"
                        };
                        return (if pack == 3 { 0.35 } else { 0.45 }, reason.into());
                    }
                } else if off_color_pips == 2
                    && get_functional_cmc(card) >= 5
                    && z_score >= Self::BOMB_Z_SCORE
                    && fixing_count >= 4
                {
                    return (0.30, "Greedy Bomb Splash".into());
                }
            }

            if off_color_pips == 1 && has_specific_fixing {
                return (0.3, "Splashable".into());
            }

            return (if pack == 3 { 0.01 } else { 0.05 }, "Off-Color".into());
        }
        (1.0, String::new())
    }

    /// Python: `_wheel_chance(card, pick, rank_in_pack, pack_size=None,
    /// cards_per_pick=1, number_of_players=8)`.
    pub fn wheel_chance(
        &self,
        card: &Card,
        pick: i64,
        rank_in_pack: usize,
        pack_size: Option<usize>,
        cards_per_pick: i64,
        number_of_players: i64,
    ) -> f64 {
        // The ALSA curves assume eight-player, one-card picks.
        if cards_per_pick != 1 || number_of_players != 8 {
            return 0.0;
        }
        // A pack comes back after 8 picks, so it needs 9+ cards now.
        if pick >= 9 || pack_size.is_some_and(|n| n < 9) {
            return 0.0;
        }
        let alsa = all_decks_stat(card, |s| s.alsa);
        if alsa <= pick as f64 {
            return 0.0;
        }
        // Python indexes with min(pick - 1, 5); a negative index counts from the end.
        let idx = (pick - 1).min(5);
        let idx = if idx < 0 { idx + 6 } else { idx } as usize;
        let coeffs = constants::WHEEL_COEFFICIENTS[idx];
        // np.polyval: Horner's rule, highest power first.
        let mut context_prob = coeffs.iter().fold(0.0, |y, c| y * alsa + c);
        if rank_in_pack == 0 {
            context_prob *= 0.10;
        } else if rank_in_pack <= 2 {
            context_prob *= 0.40;
        }
        context_prob.clamp(0.0, 100.0)
    }

    /// Python: `_calculate_weighted_score(card, pick_number)`.
    pub fn calculate_weighted_score(&self, card: &Card, pick_number: i64) -> f64 {
        let global_wr = gihwr(card);
        let ramp_pick = pick_number.min(Self::ARCH_RAMP_PICKS);
        let arch_weight = Self::ARCH_WEIGHT_START
            + (ramp_pick as f64 / Self::ARCH_RAMP_PICKS as f64) * Self::ARCH_WEIGHT_RAMP;
        let arch_stats = card.stats(&self.main_archetype);
        let arch_wr = arch_stats.and_then(|s| s.gihwr).unwrap_or(global_wr);
        let samples = arch_stats.and_then(|s| s.samples).unwrap_or(0.0);
        if !samples.is_finite() {
            // Python: int(nan) raises; the bare except returns 0.0.
            return 0.0;
        }
        let blended_wr = if arch_wr > 0.0 && samples.trunc() >= 10.0 {
            (global_wr * (1.0 - arch_weight)) + (arch_wr * arch_weight)
        } else {
            global_wr
        };
        self.score_from_wr(blended_wr)
    }

    /// A win rate on the score scale: 50 at the format's mean, 15 points per SD.
    pub fn score_from_wr(&self, wr: f64) -> f64 {
        (50.0 + ((wr - self.global_mean) / self.global_std.max(0.1)) * 15.0).max(0.0)
    }
}

/// `str(card.get("name", "Unknown")).strip()`.
fn card_name(card: &Card) -> String {
    card.name.as_deref().unwrap_or("Unknown").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const M: FixedMetrics = FixedMetrics(55.0, 4.0);

    fn card(v: Value) -> Card {
        serde_json::from_value(v).unwrap()
    }

    fn adv(pool: Vec<Card>) -> DraftAdvisor {
        DraftAdvisor::new(&M, pool)
    }

    fn colors(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn eval(a: &DraftAdvisor, pack: &[Card], pick: i64) -> Vec<Recommendation> {
        a.evaluate_pack(pack, pick, 1, 1, 8)
    }

    fn colored(color: &str, wr: f64) -> Card {
        card(json!({"colors": [color], "deck_colors": {"All Decks": {"gihwr": wr}}}))
    }

    #[test]
    fn identify_main_colors() {
        let a = adv(vec![
            colored("W", 60.0),
            colored("W", 60.0),
            colored("U", 55.0),
            colored("R", 40.0),
        ]);
        assert!(a.main_colors.contains(&"W".to_string()));
    }

    #[test]
    fn main_archetype_uses_wubrg_key() {
        for (first, second, expected) in [
            ("B", "U", "UB"),
            ("U", "B", "UB"),
            ("G", "W", "WG"),
            ("R", "G", "RG"),
        ] {
            let mut pool: Vec<Card> = (0..4).map(|_| colored(first, 62.0)).collect();
            pool.extend((0..3).map(|_| colored(second, 60.0)));
            let a = adv(pool);
            assert_eq!(a.main_archetype, expected);
            assert_eq!(a.main_colors.len(), 2);
        }
    }

    #[test]
    fn analyze_pool() {
        let mut pool: Vec<Card> = (0..15)
            .map(|_| {
                card(json!({"colors": ["W"], "types": ["Creature"], "cmc": 2,
                    "deck_colors": {"All Decks": {"gihwr": 60.0}}}))
            })
            .collect();
        pool.push(card(json!({"colors": ["B"], "tags": ["removal"], "cmc": 4,
            "deck_colors": {"All Decks": {"gihwr": 55.0}}})));
        pool.push(card(
            json!({"colors": ["G"], "tags": ["fixing_ramp"], "cmc": 1,
            "deck_colors": {"All Decks": {"gihwr": 65.0}}}),
        ));
        let a = adv(pool);
        assert_eq!(a.pool_metrics.early_plays, 15);
        assert_eq!(a.pool_metrics.hard_removal_count, 1);
        assert_eq!(a.pool_metrics.fixing_count, 1);
    }

    #[test]
    fn calculate_castability_v5() {
        let mut a = adv(vec![]);
        a.main_colors = colors(&["W", "U"]);
        a.pool_metrics = PoolMetrics {
            fixing_count: 0,
            ..PoolMetrics::default()
        };
        let (mult, _) = a.calculate_castability_v5(&card(json!({"colors": ["W"]})), 2, 1, 0.0);
        assert_eq!(mult, 1.0);
        let (mult, _) = a.calculate_castability_v5(
            &card(json!({"colors": ["B"], "mana_cost": "{B}{B}"})),
            2,
            1,
            0.0,
        );
        assert_eq!(mult, 0.01);
        let (mult, _) = a.calculate_castability_v5(
            &card(json!({"colors": ["R"], "mana_cost": "{R}"})),
            2,
            1,
            2.0,
        );
        assert_eq!(mult, 0.05);
    }

    fn wheel(a: &DraftAdvisor, alsa: f64, pick: i64, rank: usize, size: Option<usize>) -> f64 {
        let c = card(json!({"deck_colors": {"All Decks": {"alsa": alsa}}}));
        a.wheel_chance(&c, pick, rank, size, 1, 8)
    }

    #[test]
    fn wheel_chance_basic() {
        let a = adv(vec![]);
        assert!(wheel(&a, 10.0, 2, 5, None) > 0.0);
    }

    #[test]
    fn wheel_chance_needs_nine_cards() {
        let a = adv(vec![]);
        for (pick, size) in [(6, 8), (7, 8), (8, 7)] {
            assert_eq!(wheel(&a, 8.5, pick, 5, Some(size)), 0.0);
        }
    }

    #[test]
    fn wheel_chance_allows_last_wheelable_pick() {
        let a = adv(vec![]);
        assert!(wheel(&a, 8.5, 6, 5, Some(9)) > 0.0);
    }

    #[test]
    fn wheel_chance_edges() {
        let a = adv(vec![]);
        // ALSA at or below the pick never wheels; pick 9+ never wheels.
        assert_eq!(wheel(&a, 2.0, 2, 5, None), 0.0);
        assert_eq!(wheel(&a, 14.0, 9, 5, None), 0.0);
        // Top-ranked cards are discounted harder than ranks 1-2.
        let top = wheel(&a, 12.0, 2, 0, None);
        let near = wheel(&a, 12.0, 2, 2, None);
        let rest = wheel(&a, 12.0, 2, 3, None);
        assert!(top < near && near < rest && rest <= 100.0);
        // Pick-Two and custom pods show nothing.
        let c = card(json!({"deck_colors": {"All Decks": {"alsa": 12.0}}}));
        assert_eq!(a.wheel_chance(&c, 2, 5, None, 2, 8), 0.0);
        assert_eq!(a.wheel_chance(&c, 2, 5, None, 1, 6), 0.0);
    }

    fn filler(i: usize, wr: f64, alsa: f64, cmc: i64) -> Card {
        card(
            json!({"name": format!("Filler{i}"), "colors": ["G"], "types": ["Creature"],
            "cmc": cmc, "deck_colors": {"All Decks": {"gihwr": wr, "alsa": alsa}}}),
        )
    }

    #[test]
    fn evaluate_pack_wheel_chance_uses_pack_size() {
        for (pack_size, wheels) in [(8, false), (9, true)] {
            let a = adv(vec![]);
            let pack: Vec<Card> = (0..pack_size).map(|i| filler(i, 50.0, 8.5, 2)).collect();
            let recs = eval(&a, &pack, 7);
            assert_eq!(recs.iter().any(|r| r.wheel_chance > 0.0), wheels);
        }
    }

    #[test]
    fn wheel_chance_does_not_change_score() {
        let a = adv(vec![]);
        let pack: Vec<Card> = [1.5, 1.5, 1.5, 1.5, 1.5, 12.0, 12.0, 12.0, 12.0]
            .iter()
            .enumerate()
            .map(|(i, alsa)| {
                card(
                    json!({"name": format!("Card{i}"), "colors": ["G"], "types": ["Creature"],
                    "cmc": 3, "deck_colors": {"All Decks": {"gihwr": 55.0, "alsa": alsa}}}),
                )
            })
            .collect();
        let recs = eval(&a, &pack, 2);
        let by = |n: &str| recs.iter().find(|r| r.card_name == n).unwrap();
        assert!(by("Card8").wheel_chance >= 75.0);
        assert_eq!(by("Card8").contextual_score, by("Card0").contextual_score);
    }

    #[test]
    fn evaluate_pack_elite_detection() {
        let grizzly = card(json!({"name": "Grizzly Bears", "colors": ["G"],
            "types": ["Creature"], "cmc": 2, "deck_colors": {"All Decks": {"gihwr": 55.0}}}));
        let a = adv(vec![grizzly; 10]);
        let mut pack = vec![card(
            json!({"name": "Bomb", "colors": ["G"], "types": ["Creature"],
            "cmc": 4, "deck_colors": {"All Decks": {"gihwr": 75.0, "iwd": 5.0, "alsa": 2.0}}}),
        )];
        for i in 1..4 {
            pack.push(filler(i, 50.0, 4.0, 2));
        }
        let recs = eval(&a, &pack, 1);
        assert_eq!(recs.len(), 4);
        assert_eq!(recs[0].card_name, "Bomb");
        assert!(recs[0].is_elite);
        assert_eq!(recs[0].reasoning[0], "TRUE BOMB (High IWD)");
    }

    fn white_blue_advisor() -> DraftAdvisor {
        let mut pool: Vec<Card> = (0..4).map(|_| colored("W", 62.0)).collect();
        pool.extend((0..3).map(|_| colored("U", 60.0)));
        let a = adv(pool);
        assert_eq!(a.main_archetype, "WU");
        a
    }

    fn white_card(name: &str, pair_wr: f64, samples: f64) -> Card {
        card(
            json!({"name": name, "colors": ["W"], "types": ["Creature"], "cmc": 2,
            "rarity": "common", "deck_colors": {"All Decks": {"gihwr": 55.0},
            "WU": {"gihwr": pair_wr, "samples": samples}}}),
        )
    }

    #[test]
    fn archetype_weight_ramps_within_the_pack() {
        for (pick, expected) in [(1, 59.7), (13, 68.1), (15, 69.5), (30, 69.5)] {
            let mut a = adv(vec![]);
            a.main_archetype = "WU".into();
            let score = a.calculate_weighted_score(&white_card("Glue", 59.0, 1000.0), pick);
            assert!((score - expected).abs() <= 0.05, "{pick}: {score}");
        }
    }

    #[test]
    fn pair_rate_counts_in_full_from_ten_games() {
        for (samples, expected) in [(1000.0, 69.5), (500.0, 69.5), (10.0, 69.5), (9.0, 50.0)] {
            let mut a = adv(vec![]);
            a.main_archetype = "WU".into();
            let score = a.calculate_weighted_score(&white_card("Glue", 59.0, samples), 15);
            assert!((score - expected).abs() <= 0.05, "{samples}: {score}");
        }
    }

    #[test]
    fn pick_two_weighs_a_pick_by_the_cards_gone() {
        for (pick, cpp, points) in [
            (1, 1, "9.7"),
            (6, 1, "13.2"),
            (1, 2, "9.7"),
            (6, 2, "16.7"),
            (7, 2, "18.1"),
        ] {
            let a = white_blue_advisor();
            let pack = [
                white_card("Glue", 59.0, 1000.0),
                white_card("Plain", 55.0, 1000.0),
            ];
            let recs = a.evaluate_pack(&pack, pick, 1, cpp, 8);
            let glue = recs.iter().find(|r| r.card_name == "Glue").unwrap();
            assert!(
                glue.reasoning
                    .contains(&format!("Better in WU (+{points})")),
                "{pick} {cpp}: {:?}",
                glue.reasoning
            );
        }
    }

    #[test]
    fn evaluate_pack_counts_the_archetype_edge_once() {
        let a = white_blue_advisor();
        let (glue, plain) = (
            white_card("Glue", 59.0, 1000.0),
            white_card("Plain", 55.0, 1000.0),
        );
        let recs = eval(&a, &[glue.clone(), plain.clone()], 1);
        let by = |n: &str| recs.iter().find(|r| r.card_name == n).unwrap();
        let ratio = a.calculate_weighted_score(&glue, 1) / a.calculate_weighted_score(&plain, 1);
        assert!((by("Glue").contextual_score - by("Plain").contextual_score * ratio).abs() <= 0.1);
        assert!(
            by("Glue")
                .reasoning
                .contains(&"Better in WU (+9.7)".to_string())
        );
        assert!(!by("Plain").reasoning.iter().any(|r| r.contains("WU")));
    }

    #[test]
    fn composition_bonus_heuristics() {
        let mut a = adv(vec![]);
        a.pool_metrics = PoolMetrics {
            creature_count: 5,
            fixing_count: 0,
            off_color_playables: 2,
            hard_removal_count: 1,
            early_plays: 2,
        };
        a.pool = vec![Card::default(); 20];
        let none = (1.0, String::new());
        assert_eq!(
            a.calculate_composition_bonus(&card(json!({"cmc": 6, "types": ["Sorcery"]})), 2),
            none
        );
        let (m, r) =
            a.calculate_composition_bonus(&card(json!({"cmc": 3, "types": ["Creature"]})), 2);
        assert_eq!((m, r.as_str()), (1.25, "Critical: Needs Creatures"));
        let (m, r) = a.calculate_composition_bonus(&card(json!({"types": ["Land"]})), 2);
        assert_eq!((m, r.as_str()), (1.4, "Critical: Needs Fixing"));
        let (m, r) = a.calculate_composition_bonus(&card(json!({"tags": ["removal"]})), 2);
        assert_eq!((m, r.as_str()), (1.3, "Critical: Needs Removal"));
        a.pool_metrics.hard_removal_count = 7;
        assert_eq!(
            a.calculate_composition_bonus(
                &card(json!({"cmc": 3, "types": ["Instant"], "tags": ["removal"]})),
                2
            ),
            none
        );
    }

    #[test]
    fn composition_early_plays() {
        let mut a = adv(vec![]);
        a.pool = vec![Card::default(); 20];
        a.pool_metrics.early_plays = 2; // projected 4.5 of 7
        let two_drop = card(json!({"cmc": 2, "types": ["Creature"]}));
        let (m, r) = a.calculate_composition_bonus(&two_drop, 1);
        assert_eq!((m, r.as_str()), (1.1, "Curve Foundation"));
        // Pack 1 creature quota does not apply, pack 2 projects 5 * 45/20 < 13.
        a.pool_metrics.creature_count = 20;
        let (m, r) = a.calculate_composition_bonus(&two_drop, 2);
        assert_eq!(r, "Critical: Needs 2-Drops");
        assert!((m - (1.0 + 0.15 * (7.0 - 4.5))).abs() < 1e-12);
    }

    #[test]
    fn fixing_gets_no_bonus_without_a_need() {
        for pack in 1..=3 {
            let mut a = adv(vec![]);
            a.pool_metrics = PoolMetrics {
                fixing_count: 3,
                off_color_playables: 1,
                ..PoolMetrics::default()
            };
            let land = card(json!({"types": ["Land"], "colors": ["W", "U"]}));
            assert_eq!(
                a.calculate_composition_bonus(&land, pack),
                (1.0, String::new())
            );
        }
    }

    #[test]
    fn pack_one_has_no_off_color_penalty() {
        let mut a = adv(vec![]);
        a.main_colors = colors(&["W", "U"]);
        for _pick in [1, 9, 14] {
            for cost in ["{1}{B}", "{B}{R}", "{B}{B}"] {
                let c = card(json!({"colors": ["B"], "mana_cost": cost}));
                assert_eq!(
                    a.calculate_castability_v5(&c, 1, 1, 0.0),
                    (1.0, String::new())
                );
            }
        }
        let c = card(json!({"colors": ["B"], "mana_cost": "{1}{B}"}));
        assert_eq!(
            a.calculate_castability_v5(&c, 2, 1, 0.0),
            (0.05, "Off-Color".to_string())
        );
    }

    // tests/test_format_consistency.py

    fn fc_card(name: &str, color: &str, wr: f64) -> Card {
        card(
            json!({"name": name, "colors": [color], "types": ["Creature"], "cmc": 3,
            "mana_cost": format!("{{2}}{{{color}}}"),
            "deck_colors": {"All Decks": {"gihwr": wr, "alsa": 12.0}}}),
        )
    }

    #[test]
    fn draft_advice_uses_format_progress_and_supported_wheels() {
        let mut pool = vec![fc_card("White", "W", 62.0); 5];
        pool.extend(vec![fc_card("Blue", "U", 61.0); 5]);
        let pack: Vec<Card> = (0..12)
            .map(|i| fc_card(&format!("Green {i}"), "G", 55.0 + i as f64 / 10.0))
            .collect();
        let a = adv(pool);
        assert_eq!(a.main_archetype, "WU");
        assert!(a.evaluate_pack(&[], 0, 0, 1, 8).is_empty());
        for cards_per_pick in [1, 2] {
            for pick in [1, 3, 5, 7] {
                let effective = (pick - 1) * cards_per_pick + 1;
                let actual = a.evaluate_pack(&pack, pick, 1, cards_per_pick, 8);
                let reference = eval(&a, &pack, effective);
                let s =
                    |v: &[Recommendation]| v.iter().map(|r| r.contextual_score).collect::<Vec<_>>();
                assert_eq!(s(&actual), s(&reference));
                assert_eq!(
                    actual.iter().any(|r| r.wheel_chance > 0.0),
                    cards_per_pick == 1
                );
            }
        }
    }

    #[test]
    fn custom_pods_do_not_show_standard_wheel_percentages() {
        let pack: Vec<Card> = (0..12)
            .map(|i| fc_card(&format!("Card {i}"), "G", 55.0))
            .collect();
        for seats in [2, 4, 6, 10] {
            let recs = adv(vec![]).evaluate_pack(&pack, 2, 1, 1, seats);
            assert_eq!(recs.len(), pack.len());
            assert!(recs.iter().all(|r| r.wheel_chance == 0.0));
        }
    }

    // tests/test_hybrid_mana.py

    fn spell(name: &str, cost: &str, cols: &[&str]) -> Card {
        card(
            json!({"name": name, "mana_cost": cost, "colors": cols, "cmc": 3,
            "types": ["Creature"], "deck_colors": {"All Decks": {"gihwr": 55.0}}}),
        )
    }

    #[test]
    fn payable_hybrid_gets_same_lane_treatment() {
        for (cost, cols, plain_cost) in [
            ("{2}{G/U}", vec!["G", "U"], "{2}{G}"),
            ("{2}{U/G}", vec!["U", "G"], "{2}{G}"),
            ("{2/U}", vec!["U"], "{2}"),
        ] {
            for pack in 1..=3 {
                let mut a = adv(vec![]);
                a.main_colors = colors(&["G", "R"]);
                let hybrid = spell("Hybrid", cost, &cols);
                let plain_cols: &[&str] = if plain_cost.contains('G') {
                    &["G"]
                } else {
                    &[]
                };
                let plain = spell("Plain", plain_cost, plain_cols);
                assert!(is_castable(&hybrid, &["G", "R"], true));
                let recs = a.evaluate_pack(&[hybrid, plain], 10, pack, 1, 8);
                let by = |n: &str| {
                    recs.iter()
                        .find(|r| r.card_name == n)
                        .unwrap()
                        .contextual_score
                };
                assert_eq!(by("Hybrid"), by("Plain"), "{cost} pack {pack}");
            }
        }
    }

    #[test]
    fn splash_requires_a_payable_route_for_each_symbol() {
        type Case<'a> = (&'a str, &'a [(&'a str, i64)], f64);
        let cases: [Case; 5] = [
            ("{2}{U/R}", &[("R", 1)], 0.45),
            ("{2}{R/U}", &[("U", 1)], 0.45),
            ("{2}{U/R}", &[], 0.05),
            ("{G/U}{B}", &[("U", 1)], 0.05),
            ("{U}{R}", &[("R", 1)], 0.01),
        ];
        for (cost, fixing, expected) in cases {
            let mut a = adv(vec![]);
            a.main_colors = colors(&["W", "G"]);
            a.fixing_map = fixing.iter().map(|(k, v)| (k.to_string(), *v)).collect();
            a.pool_metrics.fixing_count = fixing.iter().map(|(_, v)| v).sum();
            let cols: Vec<String> = cost
                .chars()
                .filter(|c| "WUBRG".contains(*c))
                .map(String::from)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let c = card(
                json!({"name": "Splash", "mana_cost": cost, "colors": cols, "cmc": 3,
                "types": ["Creature"]}),
            );
            assert_eq!(
                a.calculate_castability_v5(&c, 2, 1, 2.0).0,
                expected,
                "{cost}"
            );
        }
    }

    #[test]
    fn costless_gold_card_keeps_the_one_pip_estimate() {
        let mut a = adv(vec![]);
        a.main_colors = colors(&["W", "G"]);
        a.fixing_map = [("U", 1), ("R", 1)]
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect();
        a.pool_metrics.fixing_count = 1;
        let c = spell("No cost", "", &["U", "R"]);
        assert_eq!(
            a.calculate_castability_v5(&c, 2, 1, 2.0),
            (0.45, "Bomb Splash".to_string())
        );
    }

    // tests/test_brain_integration.py: the engine part of its two scenarios,
    // with the mock dataset's cards and metrics (the Tk app is not ported).

    fn brain_cards() -> Vec<Card> {
        let c =
            |name: &str, cmc: i64, types: Value, cols: Value, cost: &str, wr: f64, alsa: f64| {
                card(
                    json!({"name": name, "cmc": cmc, "types": types, "colors": cols,
                "mana_cost": cost, "deck_colors": {"All Decks": {"gihwr": wr, "alsa": alsa}}}),
                )
            };
        vec![
            c(
                "Green Hulk",
                6,
                json!(["Creature"]),
                json!(["G"]),
                "{4}{G}{G}",
                62.0,
                2.0,
            ),
            c(
                "Red Bomb Double Pip",
                4,
                json!(["Creature"]),
                json!(["R"]),
                "{2}{R}{R}",
                68.0,
                1.5,
            ),
            c(
                "Black Removal Single Pip",
                2,
                json!(["Instant"]),
                json!(["B"]),
                "{1}{B}",
                58.0,
                3.0,
            ),
            c(
                "Wheeling Dork",
                1,
                json!(["Creature"]),
                json!(["G"]),
                "{G}",
                55.0,
                13.0,
            ),
            c(
                "Golgari Guildgate",
                0,
                json!(["Land"]),
                json!(["B", "G"]),
                "",
                52.0,
                5.0,
            ),
        ]
    }

    fn brain_metrics() -> FixedMetrics {
        let wrs = [62.0, 68.0, 58.0, 55.0, 52.0, 56.0, 56.0, 56.0];
        FixedMetrics(py_round(mean(&wrs), 2), py_round(pstdev(&wrs), 2))
    }

    #[test]
    fn brain_pro_logic_scenarios() {
        let all = brain_cards();
        let pool = vec![
            all[0].clone(),
            all[0].clone(),
            all[0].clone(),
            all[4].clone(),
        ];
        let a = DraftAdvisor::new(&brain_metrics(), pool);
        let recs = a.evaluate_pack(&all[..4], 20, 2, 1, 8);
        let score = |n: &str| {
            recs.iter()
                .find(|r| r.card_name == n)
                .unwrap()
                .contextual_score
        };
        assert!(score("Red Bomb Double Pip") < 20.0);
        assert!(score("Black Removal Single Pip") > score("Red Bomb Double Pip"));
    }

    #[test]
    fn brain_wheel_greed_logic() {
        let all = brain_cards();
        let a = DraftAdvisor::new(&brain_metrics(), vec![]);
        let pack = [&all[0], &all[1], &all[2], &all[4], &all[3]].map(Clone::clone);
        let recs = a.evaluate_pack(&pack, 2, 1, 1, 8);
        let dork = recs
            .iter()
            .find(|r| r.card_name == "Wheeling Dork")
            .unwrap();
        assert!(dork.contextual_score < 50.0);
    }

    // Edge cases the Python tests do not cover.

    #[test]
    fn basic_lands_score_zero() {
        let a = adv(vec![]);
        let island = card(json!({"name": "Island", "types": ["Basic", "Land"],
            "deck_colors": {"All Decks": {"gihwr": 60.0}}}));
        let other = filler(1, 55.0, 5.0, 2);
        let recs = eval(&a, &[island.clone(), other], 1);
        let r = recs.iter().find(|r| r.card_name == "Island").unwrap();
        assert_eq!((r.contextual_score, r.is_elite), (0.0, false));
        assert_eq!(r.reasoning, vec!["Basic Land (Skip)"]);
        let recs = eval(&a, &[island], 1);
        assert_eq!(
            recs[0].reasoning,
            vec!["This is the only available option."]
        );
    }

    #[test]
    fn empty_pack_and_defaults() {
        let a = adv(vec![]);
        assert!(eval(&a, &[], 1).is_empty());
        let a = DraftAdvisor::new(&FixedMetrics(0.0, 0.0), vec![]);
        assert_eq!((a.global_mean, a.global_std), (54.0, 4.0));
        assert_eq!(a.main_archetype, "All Decks");
    }

    #[test]
    fn unknown_color_skips_the_card_in_lane_detection() {
        // Python's KeyError: counts already added stay, the card adds no weight.
        let pool = vec![card(json!({"colors": ["W", "C"],
            "deck_colors": {"All Decks": {"gihwr": 70.0}}}))];
        let a = adv(pool);
        assert_eq!(a.color_counts["W"], 1);
        assert!(a.main_colors.is_empty());
    }
}
