//! Port of `src/advisor/deck_scorer.py`: pool strength, the holistic deck
//! score, top color pairs and the record estimate.
//!
//! Deviations from Python:
//! - Cards are [`Card`]s, not dicts. A `count` of `null` counts as 1.
//! - `metrics` is `Option<&dyn SetMetricsSource>` where Python accepts `None`
//!   ([`get_card_rating`], [`identify_top_pairs`]). [`deck_features`] and
//!   [`calculate_holistic_score`] need metrics, as in Python.
//! - `tier_data` is a [`TierData`] (tier option to card name to grade), not a
//!   map of tier list objects.
//! - [`DeckFeatures`] is a struct, not a dict; [`WEIGHTS`] keeps the Python
//!   order and [`DeckFeatures::get`] looks a feature up by its Python key.
//! - [`identify_top_pairs`] ignores a card color outside `CARD_COLORS`, where
//!   Python raises `KeyError`.
//! - [`expected_wins`] with a negative `max_wins` or `max_losses` is not
//!   supported (Python raises there too).
//!
//! The `build_variant_*` functions of `deck_builder.py` are not ported yet.
//! [`VariantBuilders`] stands in for them; [`ShellScorer`] wraps one and
//! implements [`ShellBuilders`] for the sealed shell generator, with the
//! scoring parts coming from this module.

use crate::advisor::mana_base::ManaSourceAnalyzer;
use crate::card::Card;
use crate::card_logic::{SetMetricsSource, TierData};
use crate::constants;
use crate::sealed_logic::{HeuristicEvaluator, ShellBuilders};
use crate::utils::normalize_color_string;

/// `itertools.combinations(items, 2)` as lists, in Python's order.
fn combinations_of_two(items: &[String]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for (i, a) in items.iter().enumerate() {
        for b in &items[i + 1..] {
            out.push(vec![a.clone(), b.clone()]);
        }
    }
    out
}

/// Python: `TIER_TO_GIHWR`.
pub const TIER_TO_GIHWR: &[(&str, f64)] = &[
    ("A+", 68.0),
    ("A ", 66.0),
    ("A-", 64.0),
    ("B+", 62.0),
    ("B ", 60.0),
    ("B-", 58.0),
    ("C+", 56.0),
    ("C ", 54.0),
    ("C-", 52.0),
    ("D+", 50.0),
    ("D ", 48.0),
    ("D-", 46.0),
    ("F ", 40.0),
    ("SB", 40.0),
    ("NA", 0.0),
];

/// Python: `TIER_TO_GIHWR.get(grade, 0.0)`.
fn tier_to_gihwr(grade: &str) -> f64 {
    TIER_TO_GIHWR
        .iter()
        .find(|(g, _)| *g == grade)
        .map_or(0.0, |(_, v)| *v)
}

/// `card.deck_colors[key].gihwr or 0.0`.
fn stat_gihwr(card: &Card, key: &str) -> f64 {
    card.deck_colors
        .get(key)
        .and_then(|s| s.gihwr)
        .unwrap_or(0.0)
}

/// Python: `"".join(colors) if len(colors) <= 2 else "".join(colors[:2])`,
/// normalized to the dataset's WUBRG order.
fn arch_key(colors: &[String]) -> String {
    let used = &colors[..colors.len().min(2)];
    normalize_color_string(&used.concat())
}

/// Python: `get_card_rating(card, colors, metrics, tier_data)`. A rating on
/// the 17Lands GIH WR scale (percent), 0.0 for an unplayable card.
pub fn get_card_rating(
    card: &Card,
    colors: &[String],
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) -> f64 {
    let mut set_has_data = false;
    if let Some(metrics) = metrics {
        let (mean_val, _) = metrics.get_metrics("All Decks", constants::DATA_FIELD_GIHWR);
        if mean_val > 0.0 {
            set_has_data = true;
        }
    }

    let global_wr = stat_gihwr(card, "All Decks");
    // Dataset deck_colors keys are WUBRG-ordered ("UB", not "BU").
    let arch_wr = stat_gihwr(card, &arch_key(colors));

    if arch_wr > 30.0 && global_wr > 30.0 {
        return (arch_wr * 0.7) + (global_wr * 0.3);
    } else if global_wr > 30.0 {
        return global_wr;
    } else if arch_wr > 30.0 {
        return arch_wr;
    }

    if let Some(tier_data) = tier_data {
        let name = card.name_or_empty();
        let mut tier_scores = Vec::new();
        for tier_obj in tier_data.values() {
            if let Some(grade) = tier_obj.get(name) {
                let score = tier_to_gihwr(grade);
                if score > 0.0 {
                    tier_scores.push(score);
                }
            }
        }
        if !tier_scores.is_empty() {
            return py_sum(tier_scores.iter().copied()) / tier_scores.len() as f64;
        }
    }

    // In an established format (the set already has win-rate data), a card with
    // no data of its own is one nobody drafts or plays: effectively unplayable.
    // The metadata heuristic is only for Day 1, before any data exists.
    if set_has_data {
        return 0.0;
    }

    HeuristicEvaluator::evaluate(card)
}

/// Python: `identify_top_pairs(pool, metrics, tier_data)`. The six color pairs
/// among the pool's four strongest colors, strongest first; empty when no color
/// has a playable card.
pub fn identify_top_pairs(
    pool: &[Card],
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) -> Vec<Vec<String>> {
    let (mut global_mean, mut global_std) = match metrics {
        Some(m) => m.get_metrics("All Decks", constants::DATA_FIELD_GIHWR),
        None => (54.0, 4.0),
    };
    if global_mean == 0.0 {
        global_mean = 54.0;
    }
    if global_std == 0.0 {
        global_std = 4.0;
    }

    let playable_baseline = global_mean - (global_std * 0.5);
    let mut scores: Vec<(String, f64)> = constants::CARD_COLORS
        .iter()
        .map(|c| (c.to_string(), 0.0))
        .collect();

    let all_decks = ["All Decks".to_string()];
    for card in pool {
        let wr = get_card_rating(card, &all_decks, metrics, tier_data);
        if wr > playable_baseline {
            let points = (wr - playable_baseline) / global_std;
            for c in &card.colors {
                if let Some(entry) = scores.iter_mut().find(|(k, _)| k == c) {
                    entry.1 += points;
                }
            }
        }
    }

    // Python's sort is stable and `reverse=True` keeps equal items in order.
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));
    if scores[0].1 <= 0.0 {
        return Vec::new();
    }

    let top_4_colors: Vec<String> = scores.iter().take(4).map(|c| c.0.clone()).collect();
    combinations_of_two(&top_4_colors)
}

/// Python: `BASE_SCORE`.
pub const BASE_SCORE: f64 = 75.0;

/// Python: `WEIGHTS`, in order. The deck score is [`BASE_SCORE`] plus each
/// feature times its weight, in units of card quality (12 points are one
/// standard deviation). Fit to about 915,000 17Lands Premier Draft decks; see
/// the comments in `deck_scorer.py`.
pub const WEIGHTS: &[(&str, f64)] = &[
    ("card_quality", 12.0),
    ("splash", -1.5),
    ("splash_spells", -0.4),
    ("three_colors", -3.3),
    ("four_colors", -5.0),
    ("missing_fixing", -2.5),
    ("missing_spells", -10.0),
];

/// Python: `WEIGHTS[name]`.
pub fn weight(name: &str) -> f64 {
    WEIGHTS
        .iter()
        .find(|(k, _)| *k == name)
        .map_or(0.0, |(_, w)| *w)
}

/// Python: `NOTES`. How a feature's adjustment is named in the deck's notes;
/// card quality has none.
pub const NOTES: &[(&str, &str)] = &[
    ("splash", "Splash"),
    ("splash_spells", "Splash"),
    ("three_colors", "Three Colors"),
    ("four_colors", "Four+ Colors"),
    ("missing_fixing", "Greedy Mana Strain"),
    ("missing_spells", "Incomplete Deck"),
];

/// Python: `WIN_LOG_ODDS_AT_BASE`.
pub const WIN_LOG_ODDS_AT_BASE: f64 = 0.1503;
/// Python: `WIN_LOG_ODDS_PER_POINT`.
pub const WIN_LOG_ODDS_PER_POINT: f64 = 0.05048;

/// Python: the dict `deck_features` returns, one value per key of [`WEIGHTS`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DeckFeatures {
    pub card_quality: f64,
    pub splash: f64,
    pub splash_spells: f64,
    pub three_colors: f64,
    pub four_colors: f64,
    pub missing_fixing: f64,
    pub missing_spells: f64,
}

impl DeckFeatures {
    /// Python: `features[name]`; 0.0 for an unknown name.
    pub fn get(&self, name: &str) -> f64 {
        match name {
            "card_quality" => self.card_quality,
            "splash" => self.splash,
            "splash_spells" => self.splash_spells,
            "three_colors" => self.three_colors,
            "four_colors" => self.four_colors,
            "missing_fixing" => self.missing_fixing,
            "missing_spells" => self.missing_spells,
            _ => 0.0,
        }
    }
}

/// Python: `deck_features(deck, colors, pool_size, metrics, tier_data,
/// splash_colors)`. `None` when the deck has no spells. `colors` are all the
/// deck's colors and `splash_colors` the ones among them that are a splash.
pub fn deck_features(
    deck: &[Card],
    colors: &[String],
    pool_size: usize,
    metrics: &dyn SetMetricsSource,
    tier_data: Option<&TierData>,
    splash_colors: &[String],
) -> Option<DeckFeatures> {
    let (mut global_mean, mut global_std) =
        metrics.get_metrics("All Decks", constants::DATA_FIELD_GIHWR);
    if global_mean == 0.0 {
        global_mean = 54.0;
    }
    if global_std == 0.0 {
        global_std = 4.0;
    }

    let spells: Vec<&Card> = deck
        .iter()
        .filter(|c| !c.types.iter().any(|t| t == constants::CARD_TYPE_LAND))
        .collect();
    let spell_count: i64 = spells.iter().map(|c| c.count_or_one()).sum();
    if spell_count == 0 {
        return None;
    }
    let mut features = DeckFeatures::default();

    let key = arch_key(colors);
    let arch_colors = [key];

    // The card's overall win rate, whatever the deck's colors. A pair's rates
    // also carry how well the pair does as a whole, and between builds of
    // different pairs the score over-rewarded that. A card with no overall
    // rate falls back to get_card_rating().
    let rating = |card: &Card| -> f64 {
        let overall = stat_gihwr(card, "All Decks");
        if overall > 30.0 {
            return overall;
        }
        get_card_rating(card, &arch_colors, Some(metrics), tier_data)
    };

    let mut valid_ratings = Vec::new();
    for card in &spells {
        let r = rating(card);
        for _ in 0..card.count_or_one().max(0) {
            if r > 0.0 {
                valid_ratings.push(r);
            }
        }
    }
    let avg_gihwr = if valid_ratings.is_empty() {
        global_mean - global_std
    } else {
        py_sum(valid_ratings.iter().copied()) / valid_ratings.len() as f64
    };
    features.card_quality = (avg_gihwr - global_mean) / global_std;

    let main: Vec<&String> = colors
        .iter()
        .filter(|c| !splash_colors.contains(c))
        .collect();
    let has_splash = !splash_colors.is_empty();
    if has_splash && main.len() <= 2 {
        features.splash = 1.0;
        features.splash_spells = spells
            .iter()
            .filter(|c| c.colors.iter().any(|x| splash_colors.contains(x)))
            .map(|c| c.count_or_one())
            .sum::<i64>() as f64;
    } else if main.len() == 3 && !has_splash {
        features.three_colors = 1.0;
    } else if main.len() >= 3 {
        features.four_colors = 1.0;
    }

    if colors.len() > 2 {
        let fixing_count = ManaSourceAnalyzer::new(deck).total_fixing_cards;
        features.missing_fixing = (colors.len() as i64 - 1 - fixing_count).max(0) as f64;
    }

    let expected_spells = (23.0 * (pool_size.min(42) as f64 / 42.0)) as i64;
    if spell_count < expected_spells - 1 {
        features.missing_spells = ((expected_spells - 1) - spell_count) as f64;
    }

    Some(features)
}

/// Python: `calculate_holistic_score(...)`: `(score, notes)`, `(0.0, "")` for
/// an empty deck or one with no spells.
pub fn calculate_holistic_score(
    deck: &[Card],
    colors: &[String],
    pool_size: usize,
    metrics: &dyn SetMetricsSource,
    tier_data: Option<&TierData>,
    splash_colors: &[String],
) -> (f64, String) {
    if deck.is_empty() {
        return (0.0, String::new());
    }
    let Some(features) = deck_features(deck, colors, pool_size, metrics, tier_data, splash_colors)
    else {
        return (0.0, String::new());
    };

    let mut power_level = BASE_SCORE;
    // Points by note; a splash's two parts share one note.
    let mut noted: Vec<(&str, f64)> = Vec::new();
    for (name, w) in WEIGHTS {
        let points = w * features.get(name);
        power_level += points;
        if points != 0.0
            && let Some((_, note)) = NOTES.iter().find(|(k, _)| k == name)
        {
            match noted.iter_mut().find(|(n, _)| n == note) {
                Some(entry) => entry.1 += points,
                None => noted.push((note, points)),
            }
        }
    }
    let breakdown_notes: Vec<String> = noted
        .iter()
        .map(|(note, points)| {
            format!(
                "{note} ({}{:.1})",
                if *points > 0.0 { '+' } else { '-' },
                points.abs()
            )
        })
        .collect();

    (power_level.max(0.0), breakdown_notes.join(", "))
}

/// Python's `sum()` of floats. CPython 3.12 adds floats with Neumaier
/// compensation, so a plain `Iterator::sum` differs in the last digits.
fn py_sum(values: impl Iterator<Item = f64>) -> f64 {
    let mut result = 0.0_f64;
    let mut compensation = 0.0_f64;
    for x in values {
        let t = result + x;
        if result.abs() >= x.abs() {
            compensation += (result - t) + x;
        } else {
            compensation += (x - t) + result;
        }
        result = t;
    }
    if compensation != 0.0 && compensation.is_finite() {
        result += compensation;
    }
    result
}

/// `math.comb(n, k)` as a float (exact for the small values used here).
fn comb(n: u64, k: u64) -> f64 {
    let k = k.min(n - k.min(n));
    let mut result = 1.0_f64;
    for i in 0..k {
        result = result * (n - i) as f64 / (i + 1) as f64;
    }
    result.round()
}

/// Python: `expected_wins(game_win_rate, max_wins, max_losses)`. Expected wins
/// in an event that ends at `max_wins` wins or `max_losses` losses.
pub fn expected_wins(game_win_rate: f64, max_wins: u64, max_losses: u64) -> f64 {
    let p = game_win_rate;
    let q = 1.0 - game_win_rate;
    // Ending on a loss after w wins, for each w short of the cap...
    let total = py_sum((0..max_wins).map(|w| {
        w as f64 * comb(w + max_losses - 1, w) * p.powf(w as f64) * q.powf(max_losses as f64)
    }));
    // ...or reaching the cap with fewer than max_losses losses.
    let reach = py_sum((0..max_losses).map(|losses| {
        comb(max_wins - 1 + losses, losses) * p.powf(max_wins as f64) * q.powf(losses as f64)
    }));
    total + max_wins as f64 * reach
}

/// Python: `estimate_record(power_level, is_bo3)`. Expected wins for a deck of
/// this score, as text such as `"3.4 wins"`.
pub fn estimate_record(power_level: f64, is_bo3: bool) -> String {
    let log_odds = WIN_LOG_ODDS_AT_BASE + WIN_LOG_ODDS_PER_POINT * (power_level - BASE_SCORE);
    let p = 1.0 / (1.0 + (-log_odds).exp());
    if is_bo3 {
        let matches = p * p * (3.0 - 2.0 * p); // two games out of three
        return format!("{:.1} wins", 3.0 * matches);
    }
    format!("{:.1} wins", expected_wins(p, 7, 3))
}

/// The deck-building half of [`ShellBuilders`], which lives in
/// `src/advisor/deck_builder.py` and is not ported yet. Same signatures as the
/// `build_variant_*` functions there.
pub trait VariantBuilders {
    /// Python: `build_variant_consistency(pool, colors, metrics, tier_data)`.
    fn build_variant_consistency(
        &self,
        pool: &[Card],
        colors: &[String],
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
    ) -> Vec<Card>;

    /// Python: `build_variant_greedy(...)`, returning `(deck, splash_color)`.
    fn build_variant_greedy(
        &self,
        pool: &[Card],
        colors: &[String],
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
    ) -> (Vec<Card>, Option<String>);

    /// Python: `build_variant_curve(...)`.
    fn build_variant_curve(
        &self,
        pool: &[Card],
        colors: &[String],
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
    ) -> Vec<Card>;
}

/// [`ShellBuilders`] for the sealed shell generator: `identify_top_pairs` and
/// `calculate_holistic_score` are this module's, the deck builders come from
/// `V`.
pub struct ShellScorer<V>(pub V);

impl<V: VariantBuilders> ShellBuilders for ShellScorer<V> {
    fn identify_top_pairs(
        &self,
        pool: &[Card],
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
    ) -> Vec<Vec<String>> {
        identify_top_pairs(pool, Some(metrics), tier_data)
    }

    fn build_variant_consistency(
        &self,
        pool: &[Card],
        colors: &[String],
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
    ) -> Vec<Card> {
        self.0
            .build_variant_consistency(pool, colors, metrics, tier_data)
    }

    fn build_variant_greedy(
        &self,
        pool: &[Card],
        colors: &[String],
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
    ) -> (Vec<Card>, Option<String>) {
        self.0
            .build_variant_greedy(pool, colors, metrics, tier_data)
    }

    fn build_variant_curve(
        &self,
        pool: &[Card],
        colors: &[String],
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
    ) -> Vec<Card> {
        self.0.build_variant_curve(pool, colors, metrics, tier_data)
    }

    fn calculate_holistic_score(
        &self,
        deck: &[Card],
        colors: &[String],
        pool_size: usize,
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
        splash_colors: Option<&[String]>,
    ) -> f64 {
        calculate_holistic_score(
            deck,
            colors,
            pool_size,
            metrics,
            tier_data,
            splash_colors.unwrap_or(&[]),
        )
        .0
    }
}

/// The closure `card_logic::filter_options` takes: [`identify_top_pairs`]
/// bound to the tier data. Python binds it the same way through
/// `card_logic.identify_top_pairs`.
pub fn top_pairs_for_filter<'a>(
    tier_data: Option<&'a TierData>,
) -> impl Fn(&[Card], &dyn SetMetricsSource) -> Vec<Vec<String>> + 'a {
    move |pool, metrics| identify_top_pairs(pool, Some(metrics), tier_data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card_logic::filter_options;
    use crate::sealed_logic::{SealedSession, generate_sealed_shells};
    use serde_json::{Value, json};
    use std::collections::HashMap;

    /// Python: the `mock_metrics` fixture, `get_metrics` always `(55.0, 4.0)`.
    struct Fixed(f64, f64, i64);

    impl SetMetricsSource for Fixed {
        fn get_metrics(&self, _color: &str, _field: &str) -> (f64, f64) {
            (self.0, self.1)
        }

        fn get_sample_count(&self, _color: &str, _field: &str) -> i64 {
            self.2
        }
    }

    fn metrics() -> Fixed {
        Fixed(55.0, 4.0, 0)
    }

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| (*x).to_owned()).collect()
    }

    fn card_from(value: Value) -> Card {
        serde_json::from_value(value).unwrap()
    }

    /// Python: `make_card`.
    fn make_card(name: &str, count: i64, types: &[&str], colors: &[&str], gihwr: f64) -> Card {
        card_from(json!({
            "name": name,
            "count": count,
            "types": types,
            "colors": colors,
            "cmc": 2,
            "tags": [],
            "oracle_text": "",
            "deck_colors": {"All Decks": {"gihwr": gihwr}},
        }))
    }

    fn creature(name: &str, count: i64, colors: &[&str], gihwr: f64) -> Card {
        make_card(name, count, &["Creature"], colors, gihwr)
    }

    fn land(name: &str, count: i64) -> Card {
        make_card(name, count, &["Land"], &[], 55.0)
    }

    fn with_archetype(mut card: Card, key: &str, gihwr: f64) -> Card {
        let stats = crate::card::DeckColorStats {
            gihwr: Some(gihwr),
            ..Default::default()
        };
        card.deck_colors.insert(key.to_owned(), stats);
        card
    }

    fn approx(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    fn no_splash() -> Vec<String> {
        Vec::new()
    }

    /// Python: `test_get_card_rating_tier_fallback`.
    #[test]
    fn get_card_rating_tier_fallback() {
        let card = creature("New Card", 1, &[], 0.0);
        let tier: TierData = HashMap::from([(
            "Pro_List".to_owned(),
            HashMap::from([("New Card".to_owned(), "A+".to_owned())]),
        )]);
        let m = metrics();
        assert_eq!(
            get_card_rating(&card, &s(&["W"]), Some(&m), Some(&tier)),
            68.0
        );
    }

    #[test]
    fn get_card_rating_tier_fallback_averages_lists_and_skips_unknown_grades() {
        let card = creature("New Card", 1, &[], 0.0);
        let tier: TierData = HashMap::from([
            (
                "A".to_owned(),
                HashMap::from([("New Card".to_owned(), "A+".to_owned())]),
            ),
            (
                "B".to_owned(),
                HashMap::from([("New Card".to_owned(), "C ".to_owned())]),
            ),
            (
                "C".to_owned(),
                HashMap::from([("New Card".to_owned(), "NA".to_owned())]),
            ),
            (
                "D".to_owned(),
                HashMap::from([("New Card".to_owned(), "??".to_owned())]),
            ),
            (
                "E".to_owned(),
                HashMap::from([("Other".to_owned(), "F ".to_owned())]),
            ),
        ]);
        let m = metrics();
        assert_eq!(get_card_rating(&card, &[], Some(&m), Some(&tier)), 61.0);
    }

    /// Python: `test_get_card_rating_no_data_in_established_set_is_unplayable`.
    #[test]
    fn get_card_rating_no_data_in_established_set_is_unplayable() {
        let card = creature("Worlds Within Worlds", 1, &["G", "U"], 0.0);
        let m = metrics();
        assert_eq!(get_card_rating(&card, &s(&["G", "U"]), Some(&m), None), 0.0);
    }

    /// Python: `test_get_card_rating_no_data_day1_uses_heuristic`.
    #[test]
    fn get_card_rating_no_data_day1_uses_heuristic() {
        let card = creature("Fresh Uncommon", 1, &["G"], 0.0);
        assert!(get_card_rating(&card, &s(&["G"]), None, None) > 0.0);
    }

    /// Python: `test_get_card_rating_no_data_zero_mean_metrics_uses_heuristic`.
    #[test]
    fn get_card_rating_no_data_zero_mean_metrics_uses_heuristic() {
        let card = creature("Fresh Uncommon", 1, &["G"], 0.0);
        let day1 = Fixed(0.0, 0.0, 0);
        let rating = get_card_rating(&card, &s(&["G"]), Some(&day1), None);
        assert_eq!(rating, HeuristicEvaluator::evaluate(&card));
        assert!(rating > 0.0);
    }

    /// Python: `test_get_card_rating_archetype_only_data_is_kept`.
    #[test]
    fn get_card_rating_archetype_only_data_is_kept() {
        let card = with_archetype(creature("Niche Payoff", 1, &["U"], 0.0), "UG", 60.0);
        let m = metrics();
        approx(
            get_card_rating(&card, &s(&["G", "U"]), Some(&m), None),
            60.0,
        );
    }

    const WUBRG_PAIRS: &[&str] = &["WU", "WB", "WR", "WG", "UB", "UR", "UG", "BR", "BG", "RG"];

    fn pair_colors(pair: &str, reverse: bool) -> Vec<String> {
        let mut colors: Vec<String> = pair.chars().map(String::from).collect();
        if reverse {
            colors.reverse();
        }
        colors
    }

    /// Python: `test_get_card_rating_uses_wubrg_archetype_key`.
    #[test]
    fn get_card_rating_uses_wubrg_archetype_key() {
        for pair in WUBRG_PAIRS {
            for reverse in [false, true] {
                let card = with_archetype(
                    card_from(json!({"deck_colors": {"All Decks": {"gihwr": 0}}})),
                    pair,
                    60.0,
                );
                approx(
                    get_card_rating(&card, &pair_colors(pair, reverse), None, None),
                    60.0,
                );
            }
        }
    }

    /// Python: `test_get_card_rating_blends_archetype_with_all_decks`.
    #[test]
    fn get_card_rating_blends_archetype_with_all_decks() {
        for pair in WUBRG_PAIRS {
            let card = with_archetype(
                card_from(json!({"deck_colors": {"All Decks": {"gihwr": 50.0}}})),
                pair,
                60.0,
            );
            approx(
                get_card_rating(&card, &pair_colors(pair, true), None, None),
                57.0,
            );
        }
    }

    /// Python: `test_get_card_rating_three_colors_uses_first_two_in_wubrg_order`.
    #[test]
    fn get_card_rating_three_colors_uses_first_two_in_wubrg_order() {
        let card = with_archetype(
            card_from(json!({"deck_colors": {"All Decks": {"gihwr": 0}}})),
            "UG",
            61.0,
        );
        approx(
            get_card_rating(&card, &s(&["G", "U", "W"]), None, None),
            61.0,
        );
    }

    #[test]
    fn get_card_rating_null_stat_counts_as_missing() {
        let card = card_from(json!({"deck_colors": {"All Decks": {"gihwr": null}}}));
        let m = metrics();
        assert_eq!(get_card_rating(&card, &[], Some(&m), None), 0.0);
    }

    /// Python: `test_holistic_score_uses_overall_rating_not_the_pairs`.
    #[test]
    fn holistic_score_uses_overall_rating_not_the_pairs() {
        let m = metrics();
        let score = |pair_rate: f64| {
            let spell = with_archetype(
                creature("Dimir Spell", 23, &["U", "B"], 55.0),
                "UB",
                pair_rate,
            );
            let deck = vec![land("Land", 17), spell];
            calculate_holistic_score(&deck, &s(&["B", "U"]), 45, &m, None, &no_splash()).0
        };
        assert_eq!(score(65.0), score(45.0));
    }

    /// Python: `test_holistic_score_falls_back_to_the_pair_rating`.
    #[test]
    fn holistic_score_falls_back_to_the_pair_rating() {
        let m = metrics();
        let score = |key: &str| {
            let spell = with_archetype(creature("Dimir Spell", 23, &["U", "B"], 0.0), key, 65.0);
            let deck = vec![land("Land", 17), spell];
            calculate_holistic_score(&deck, &s(&["B", "U"]), 45, &m, None, &no_splash()).0
        };
        assert!(score("UB") > score("BU"));
    }

    /// Python: `test_identify_top_pairs`.
    #[test]
    fn identify_top_pairs_picks_the_strongest_colors() {
        let pool = vec![
            creature("White Bomb", 1, &["W"], 65.0),
            creature("White Good", 1, &["W"], 60.0),
            creature("Blue Good", 1, &["U"], 60.0),
            creature("Red Trash", 1, &["R"], 40.0),
        ];
        let m = metrics();
        let pairs = identify_top_pairs(&pool, Some(&m), None);
        assert_eq!(pairs[0], s(&["W", "U"]));
        assert_eq!(pairs.len(), 6);
    }

    #[test]
    fn identify_top_pairs_empty_without_playables_and_ties_keep_color_order() {
        let m = metrics();
        let trash = vec![creature("Red Trash", 1, &["R"], 40.0)];
        assert!(identify_top_pairs(&trash, Some(&m), None).is_empty());
        assert!(identify_top_pairs(&[], None, None).is_empty());

        // Equal scores keep W, U, B, R, G order, as Python's stable sort does.
        let pool = vec![
            creature("G", 1, &["G"], 60.0),
            creature("B", 1, &["B"], 60.0),
            creature("R", 1, &["R"], 60.0),
            creature("U", 1, &["U"], 60.0),
            creature("W", 1, &["W"], 60.0),
        ];
        let pairs = identify_top_pairs(&pool, Some(&m), None);
        assert_eq!(
            pairs,
            vec![
                s(&["W", "U"]),
                s(&["W", "B"]),
                s(&["W", "R"]),
                s(&["U", "B"]),
                s(&["U", "R"]),
                s(&["B", "R"]),
            ]
        );
    }

    /// Python: `test_holistic_score_missing_fixing`.
    #[test]
    fn holistic_score_missing_fixing() {
        let m = metrics();
        let colors = s(&["W", "U", "B", "R"]);
        let mut soup = creature("Spell", 23, &[], 55.0);
        soup.text = Some("basic land types".to_owned());
        let greedy = vec![land("Basic", 17), soup];
        let (_, notes) = calculate_holistic_score(&greedy, &colors, 45, &m, None, &no_splash());
        assert!(
            notes.contains(&format!("Greedy Mana Strain (-{:.1})", 3.0 * 2.5)),
            "{notes}"
        );

        let supported = vec![
            land("Basic", 13),
            make_card("Dual Land", 4, &["Land"], &["W", "U"], 55.0),
            creature("Domain Payoff", 2, &[], 55.0),
            creature("Filler", 21, &[], 55.0),
        ];
        let (_, notes) = calculate_holistic_score(&supported, &colors, 45, &m, None, &no_splash());
        assert_eq!(notes, "Four+ Colors (-5.0)");
    }

    /// Python: `test_holistic_score_incomplete_deck`.
    #[test]
    fn holistic_score_incomplete_deck() {
        let m = metrics();
        let deck = vec![creature("Spell", 5, &[], 65.0)];
        let (score, notes) =
            calculate_holistic_score(&deck, &s(&["W"]), 45, &m, None, &no_splash());
        assert!(notes.contains("Incomplete Deck"));
        assert!(score < 50.0);
    }

    #[test]
    fn holistic_score_empty_and_spell_free_decks_are_zero() {
        let m = metrics();
        let none = no_splash();
        assert_eq!(
            calculate_holistic_score(&[], &s(&["W"]), 45, &m, None, &none),
            (0.0, String::new())
        );
        let lands = vec![land("Plains", 17)];
        assert_eq!(
            calculate_holistic_score(&lands, &s(&["W"]), 45, &m, None, &none),
            (0.0, String::new())
        );
        assert!(deck_features(&lands, &s(&["W"]), 45, &m, None, &none).is_none());
    }

    /// Python: `test_holistic_score_is_the_weighted_sum_of_deck_features`.
    #[test]
    fn holistic_score_is_the_weighted_sum_of_deck_features() {
        let m = metrics();
        let deck = vec![
            land("Swamp", 17),
            creature("Good Spell", 13, &[], 59.0),
            creature("Big Spell", 10, &[], 55.0),
        ];
        let colors = s(&["B"]);
        let none = no_splash();
        let (score, notes) = calculate_holistic_score(&deck, &colors, 45, &m, None, &none);
        let f = deck_features(&deck, &colors, 45, &m, None, &none).unwrap();
        approx(
            f.card_quality,
            (59.0 * 13.0 + 55.0 * 10.0) / 23.0 / 4.0 - 55.0 / 4.0,
        );
        assert_eq!(
            (f.splash, f.splash_spells, f.three_colors, f.four_colors),
            (0.0, 0.0, 0.0, 0.0)
        );
        approx(
            score,
            BASE_SCORE + WEIGHTS.iter().map(|(k, w)| w * f.get(k)).sum::<f64>(),
        );
        assert_eq!(notes, "");
    }

    fn color_test_deck() -> Vec<Card> {
        vec![
            land("Land", 17),
            creature("Blue", 11, &["U"], 55.0),
            creature("Black", 9, &["B"], 55.0),
            creature("Red", 2, &["R"], 55.0),
            creature("Rakdos", 1, &["B", "R"], 55.0),
        ]
    }

    /// Python: `test_a_splash_is_priced_by_its_spells`.
    #[test]
    fn a_splash_is_priced_by_its_spells() {
        let m = metrics();
        let deck = color_test_deck();
        let colors = s(&["U", "B", "R"]);
        let splash = s(&["R"]);
        let f = deck_features(&deck, &colors, 45, &m, None, &splash).unwrap();
        assert_eq!((f.splash, f.splash_spells), (1.0, 3.0));
        assert_eq!(f.three_colors, 0.0);
        assert_eq!(f.four_colors, 0.0);

        let (_, notes) = calculate_holistic_score(&deck, &colors, 45, &m, None, &splash);
        let cost = weight("splash") + 3.0 * weight("splash_spells");
        assert!(
            notes.starts_with(&format!("Splash (-{:.1})", -cost)),
            "{notes}"
        );
    }

    /// Python: `test_main_colors_beyond_two`.
    #[test]
    fn main_colors_beyond_two() {
        let m = metrics();
        let deck = color_test_deck();
        let none = no_splash();
        let three = deck_features(&deck, &s(&["U", "B", "R"]), 45, &m, None, &none).unwrap();
        assert_eq!(three.three_colors, 1.0);
        assert_eq!(three.splash, 0.0);
        let more =
            deck_features(&deck, &s(&["U", "B", "R", "G"]), 45, &m, None, &s(&["G"])).unwrap();
        assert_eq!(more.four_colors, 1.0);
        assert_eq!(more.three_colors, 0.0);
        let four = deck_features(&deck, &s(&["U", "B", "R", "G"]), 45, &m, None, &none).unwrap();
        assert_eq!(four.four_colors, 1.0);
    }

    /// Python: `test_a_splash_costs_less_than_a_third_main_color`.
    #[test]
    fn a_splash_costs_less_than_a_third_main_color() {
        let m = metrics();
        let deck = color_test_deck();
        let none = no_splash();
        let splash =
            calculate_holistic_score(&deck, &s(&["U", "B", "R"]), 45, &m, None, &s(&["R"])).0;
        let three = calculate_holistic_score(&deck, &s(&["U", "B", "R"]), 45, &m, None, &none).0;
        let two = calculate_holistic_score(&deck, &s(&["U", "B"]), 45, &m, None, &none).0;
        assert!(two > splash && splash > three);
    }

    /// Python: `test_expected_wins_by_recursion`.
    #[test]
    fn expected_wins_by_recursion() {
        fn by_recursion(p: f64, max_wins: u64, max_losses: u64, wins: u64, losses: u64) -> f64 {
            if wins == max_wins || losses == max_losses {
                return wins as f64;
            }
            p * by_recursion(p, max_wins, max_losses, wins + 1, losses)
                + (1.0 - p) * by_recursion(p, max_wins, max_losses, wins, losses + 1)
        }
        for p in [0.0, 0.3, 0.55, 1.0] {
            approx(expected_wins(p, 7, 3), by_recursion(p, 7, 3, 0, 0));
        }
    }

    /// Python: `test_estimate_record`.
    #[test]
    fn estimate_record_rises_with_score() {
        let even = BASE_SCORE - WIN_LOG_ODDS_AT_BASE / WIN_LOG_ODDS_PER_POINT;
        let wins = |score: f64, bo3: bool| -> f64 {
            estimate_record(score, bo3)
                .split_whitespace()
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        let bo1: Vec<f64> = [50.0, even, 90.0, 200.0]
            .iter()
            .map(|x| wins(*x, false))
            .collect();
        assert!(bo1.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(bo1[3], 7.0);
        assert!((2.8..=3.2).contains(&bo1[1]));
        let bo3: Vec<f64> = [50.0, even, 200.0].iter().map(|x| wins(*x, true)).collect();
        assert!(bo3.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(bo3[2], 3.0);
        assert!((1.4..=1.6).contains(&bo3[1]));
        assert!(estimate_record(BASE_SCORE, false).ends_with(" wins"));
    }

    // --- wiring ---

    /// Deck builders for the wiring tests: the first cards of the pool.
    struct Slices;

    impl VariantBuilders for Slices {
        fn build_variant_consistency(
            &self,
            pool: &[Card],
            _colors: &[String],
            _metrics: &dyn SetMetricsSource,
            _tier_data: Option<&TierData>,
        ) -> Vec<Card> {
            pool.iter().take(23).cloned().collect()
        }

        fn build_variant_greedy(
            &self,
            pool: &[Card],
            _colors: &[String],
            _metrics: &dyn SetMetricsSource,
            _tier_data: Option<&TierData>,
        ) -> (Vec<Card>, Option<String>) {
            (
                pool.iter().take(23).cloned().collect(),
                Some("B".to_owned()),
            )
        }

        fn build_variant_curve(
            &self,
            pool: &[Card],
            _colors: &[String],
            _metrics: &dyn SetMetricsSource,
            _tier_data: Option<&TierData>,
        ) -> Vec<Card> {
            pool.iter().take(23).cloned().collect()
        }
    }

    fn wiring_pool() -> Vec<Card> {
        (0..45)
            .map(|i| {
                let colors: &[&str] = if i % 2 == 0 { &["W"] } else { &["U"] };
                creature(&format!("Card {i}"), 1, colors, 58.0 + (i % 5) as f64)
            })
            .collect()
    }

    #[test]
    fn shell_scorer_wires_pairs_and_scores_into_the_shell_generator() {
        let m = metrics();
        let pool = wiring_pool();
        let mut session = SealedSession::new("deck_scorer_wiring");
        session.load_pool(pool.clone());

        generate_sealed_shells(&mut session, &m, None, &ShellScorer(Slices));

        let top = identify_top_pairs(&pool, Some(&m), None);
        assert_eq!(top[0], s(&["W", "U"]));
        let deck: Vec<Card> = pool.iter().take(23).cloned().collect();
        let safe = calculate_holistic_score(&deck, &top[0], pool.len(), &m, None, &[]).0;
        let splash_colors = s(&["W", "U", "B"]);
        let greedy =
            calculate_holistic_score(&deck, &splash_colors, pool.len(), &m, None, &s(&["B"])).0;
        let curve = calculate_holistic_score(&deck, &top[1], pool.len(), &m, None, &[]).0;
        let names: Vec<&String> = session.variants.keys().collect();
        assert_eq!(
            names,
            vec![
                &format!("Safe 2-Color (WU) [{safe:.0}]"),
                &format!("Greedy Splash (+B) [{greedy:.0}]"),
                &format!("Aggro Curve (WB) [{curve:.0}]"),
            ]
        );
    }

    #[test]
    fn top_pairs_for_filter_feeds_filter_options_auto() {
        let m = Fixed(55.0, 4.0, 100);
        let pool = wiring_pool();
        // Auto picks the pool's best pair once the pair's metrics have coverage.
        let picked = filter_options(&pool, "Auto", &m, top_pairs_for_filter(None));
        assert_eq!(picked, vec!["WU".to_owned()]);
        // Under five cards it stays on All Decks without asking for pairs.
        let few = filter_options(&pool[..4], "Auto", &m, top_pairs_for_filter(None));
        assert_eq!(few, vec!["All Decks".to_owned()]);
        // A fixed selection is returned as is.
        let fixed = filter_options(&pool, "UB", &m, top_pairs_for_filter(None));
        assert_eq!(fixed, vec!["UB".to_owned()]);
    }
}
