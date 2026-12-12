//! Port of `src/advisor/deck_builder.py`'s pure deck construction and suggestion
//! pipeline.
//!
//! [`suggest_deck`] returns ordered, typed [`DeckSuggestion`] values rather than
//! Python's insertion-ordered dictionary keyed by display strings.  Constructing
//! the final UI display label and emitting progress callbacks are deliberately
//! deferred to the UI layer.  The Python process-global cache is also deliberately
//! omitted: this API is pure and deterministic (including simulation, which uses
//! a fixed seed), so callers may cache results with their own dataset lifetime.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::advisor::deck_scorer::{
    calculate_holistic_score, estimate_record, get_card_rating, identify_top_pairs,
};
use crate::advisor::mana_base::{
    calculate_dynamic_mana_base, count_fixing, get_strict_colors, is_castable, select_useful_lands,
};
use crate::advisor::simulator::{DEFAULT_ITERATIONS, SimulationResult, simulate_deck};
use crate::card::Card;
use crate::card_logic::{SetMetricsSource, TierData};
use crate::card_utils::{get_functional_cmc, stack_cards};
use crate::constants;
use crate::mana_cost::{mana_color_demand, off_color_requirements};
use crate::utils::normalize_color_string;

pub const SAFE_DECK_PROMOTE_TO_TOP_GAP: f64 = 6.0;

fn is_land(card: &Card) -> bool {
    card.types.iter().any(|kind| kind == "Land")
}
fn gihwr(card: &Card, key: &str) -> f64 {
    card.stats(key).and_then(|stats| stats.gihwr).unwrap_or(0.0)
}

fn descending_by_rating(
    cards: &mut [Card],
    colors: &[String],
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) {
    cards.sort_by(|a, b| {
        get_card_rating(b, colors, metrics, tier_data)
            .partial_cmp(&get_card_rating(a, colors, metrics, tier_data))
            .unwrap_or(Ordering::Equal)
    });
}
fn trim_non_basic_lands(mut lands: Vec<Card>, needed: i64) -> Vec<Card> {
    let needed = needed.max(0) as usize;
    if lands.len() <= needed {
        return lands;
    }
    lands.sort_by(|a, b| {
        gihwr(b, "All Decks")
            .partial_cmp(&gihwr(a, "All Decks"))
            .unwrap_or(Ordering::Equal)
    });
    lands.truncate(needed);
    lands
}
fn finish_deck(
    spells: Vec<Card>,
    pool: &[Card],
    colors: &[String],
    metrics: Option<&dyn SetMetricsSource>,
) -> Vec<Card> {
    let land_slots = 40 - spells.len() as i64;
    let lands = trim_non_basic_lands(select_useful_lands(pool, colors, metrics), land_slots);
    let basics = calculate_dynamic_mana_base(
        &spells,
        &lands,
        colors,
        (land_slots - lands.len() as i64).max(0),
    );
    let mut deck = spells;
    deck.extend(lands);
    deck.extend(basics);
    stack_cards(&deck)
}

/// Python: `get_sideboard(pool, deck_stacked)`.
pub fn get_sideboard(pool: &[Card], deck_stacked: &[Card]) -> Vec<Card> {
    let used: BTreeMap<&str, i64> = deck_stacked
        .iter()
        .map(|card| (card.name_or_empty(), card.count_or_one()))
        .collect();
    stack_cards(pool)
        .into_iter()
        .filter_map(|mut card| {
            let remaining =
                card.count_or_one() - used.get(card.name_or_empty()).copied().unwrap_or(0);
            (remaining > 0).then(|| {
                card.count = Some(remaining);
                card
            })
        })
        .collect()
}

/// Python: `_swap_one(deck, sb, out_card, in_card)`.
pub fn swap_one(
    deck: &[Card],
    sideboard: &[Card],
    out_card: &Card,
    in_card: &Card,
) -> (Vec<Card>, Vec<Card>) {
    fn take_one(cards: &[Card], name: &str) -> Vec<Card> {
        let mut taken = false;
        cards
            .iter()
            .filter_map(|card| {
                if !taken && card.name_or_empty() == name {
                    taken = true;
                    let mut reduced = card.clone();
                    reduced.count = Some(card.count_or_one() - 1);
                    (reduced.count_or_one() > 0).then_some(reduced)
                } else {
                    Some(card.clone())
                }
            })
            .collect()
    }
    fn add_one(mut cards: Vec<Card>, card: &Card) -> Vec<Card> {
        if let Some(old) = cards
            .iter_mut()
            .find(|old| old.name_or_empty() == card.name_or_empty())
        {
            old.count = Some(old.count_or_one() + 1);
        } else {
            let mut added = card.clone();
            added.count = Some(1);
            cards.push(added);
        }
        cards
    }
    (
        add_one(take_one(deck, out_card.name_or_empty()), in_card),
        add_one(take_one(sideboard, in_card.name_or_empty()), out_card),
    )
}

/// Python: `build_variant_consistency(pool, colors, metrics, tier_data=None)`.
pub fn build_variant_consistency(
    pool: &[Card],
    colors: &[String],
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) -> Vec<Card> {
    let mut spells: Vec<Card> = pool
        .iter()
        .filter(|card| !is_land(card) && is_castable(card, colors, true))
        .cloned()
        .collect();
    descending_by_rating(&mut spells, colors, metrics, tier_data);
    spells.truncate(23);
    finish_deck(spells, pool, colors, metrics)
}

/// Python: `build_variant_greedy(pool, colors, metrics, tier_data=None)`.
pub fn build_variant_greedy(
    pool: &[Card],
    colors: &[String],
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) -> (Vec<Card>, Option<String>) {
    let (mut mean, mut deviation) =
        metrics.map_or((54.0, 4.0), |m| m.get_metrics("All Decks", "gihwr"));
    if mean == 0.0 {
        mean = 54.0;
    }
    if deviation == 0.0 {
        deviation = 4.0;
    }
    let fixing = count_fixing(pool);
    let threshold = mean - deviation * 0.5;
    let mut candidates: Vec<(&Card, String, f64)> = Vec::new();
    for card in pool.iter().filter(|card| !is_land(card)) {
        let missing = off_color_requirements(card, colors);
        if missing.is_empty() {
            continue;
        }
        let rating = get_card_rating(card, &["All Decks".into()], metrics, tier_data);
        for &color in constants::CARD_COLORS {
            if !missing
                .iter()
                .all(|options| options.contains(&color.chars().next().unwrap()))
            {
                continue;
            }
            let sources = fixing.get(color).copied().unwrap_or(0);
            let expensive_double =
                missing.len() == 2 && get_functional_cmc(card) >= 5 && sources >= 2;
            if (missing.len() <= 1 || expensive_double) && rating > threshold && sources >= 1 {
                candidates.push((card, color.to_string(), rating));
            }
        }
    }
    candidates.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(Ordering::Equal));
    let splash = match candidates.first() {
        Some((_, splash, _)) => splash.clone(),
        None => return (Vec::new(), None),
    };
    let mut main: Vec<Card> = pool
        .iter()
        .filter(|card| !is_land(card) && is_castable(card, colors, true))
        .cloned()
        .collect();
    descending_by_rating(&mut main, colors, metrics, tier_data);
    let valid: Vec<Card> = candidates
        .into_iter()
        .filter(|(_, color, _)| color == &splash)
        .map(|(card, _, _)| card.clone())
        .collect();
    let cap = if fixing.get(&splash).copied().unwrap_or(0) >= 3 {
        3
    } else {
        2
    };
    if main.len() < 23 {
        main.extend(valid.into_iter().take((23 - main.len()).min(cap)));
        if main.iter().map(Card::count_or_one).sum::<i64>() < 20 {
            return (Vec::new(), None);
        }
    } else if let Some(card) = valid.first() {
        main.truncate(22);
        main.push(card.clone());
    }
    let mut target = colors.to_vec();
    target.push(splash.clone());
    (finish_deck(main, pool, &target, metrics), Some(splash))
}

/// Python: `build_variant_curve(pool, colors, metrics, tier_data=None)`.
pub fn build_variant_curve(
    pool: &[Card],
    colors: &[String],
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) -> Vec<Card> {
    let mut spells: Vec<Card> = pool
        .iter()
        .filter(|card| !is_land(card) && is_castable(card, colors, true))
        .cloned()
        .collect();
    spells.sort_by(|a, b| {
        let tempo = |card: &Card| {
            let base = get_card_rating(card, colors, metrics, tier_data);
            match get_functional_cmc(card) {
                ..=2 => base + 4.0,
                5.. => base - 8.0,
                _ => base,
            }
        };
        tempo(b).partial_cmp(&tempo(a)).unwrap_or(Ordering::Equal)
    });
    spells.truncate(24);
    finish_deck(spells, pool, colors, metrics)
}

/// Python: `build_variant_soup(pool, metrics, tier_data=None)`.
pub fn build_variant_soup(
    pool: &[Card],
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) -> (Vec<Card>, Vec<String>) {
    let mut spells: Vec<Card> = pool.iter().filter(|card| !is_land(card)).cloned().collect();
    if spells.is_empty() {
        return (Vec::new(), Vec::new());
    }
    spells.sort_by(|a, b| {
        soup_rating(b, metrics, tier_data)
            .partial_cmp(&soup_rating(a, metrics, tier_data))
            .unwrap_or(Ordering::Equal)
    });
    spells.truncate(23);
    let mut colors = get_strict_colors(&spells);
    if colors.is_empty() {
        colors = constants::CARD_COLORS
            .iter()
            .map(|c| c.to_string())
            .collect();
    }
    (finish_deck(spells, pool, &colors, metrics), colors)
}
fn soup_rating(
    card: &Card,
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) -> f64 {
    let name = card.name_or_empty().to_lowercase();
    let text = card.rules_text().to_lowercase();
    let fixer = card.tags.iter().any(|tag| tag == "fixing_ramp")
        || constants::FIXING_NAMES
            .iter()
            .any(|name_part| name.contains(name_part))
        || [
            "any color",
            "any one color",
            "any type",
            "chosen color",
            "{w}, {u}, {b}, {r}, or {g}",
            "search your library for a basic",
            "create a treasure",
            "treasure token",
            "basic landcycling",
        ]
        .iter()
        .any(|phrase| text.contains(phrase));
    get_card_rating(card, &["All Decks".into()], metrics, tier_data) + if fixer { 5.0 } else { 0.0 }
}

/// Python: `score_build(deck, colors, pool_size, metrics, splash=(), tier_data=None)`.
pub fn score_build(
    deck: &[Card],
    colors: &[String],
    pool_size: usize,
    metrics: &dyn SetMetricsSource,
    splash: &[String],
    tier_data: Option<&TierData>,
) -> (f64, String) {
    let spells: Vec<Card> = deck.iter().filter(|card| !is_land(card)).cloned().collect();
    let pips = crate::mana_cost::mana_color_demand(&spells, colors);
    let active = active_deck_colors(&pips);
    let main: Vec<String> = colors
        .iter()
        .filter(|color| !splash.contains(color))
        .cloned()
        .collect();
    let splash_colors: Vec<String> = active
        .iter()
        .filter(|color| !main.contains(color))
        .cloned()
        .collect();
    calculate_holistic_score(deck, &active, pool_size, metrics, tier_data, &splash_colors)
}

/// A ranked suggestion from [`suggest_deck`].  `label_prefix` is the concise
/// variant name; presentation owns the full Python-style display label.
#[derive(Debug, Clone, PartialEq)]
pub struct DeckSuggestion {
    pub archetype_key: String,
    pub label_prefix: String,
    pub rating: f64,
    pub record: String,
    pub deck_cards: Vec<Card>,
    pub sideboard_cards: Vec<Card>,
    pub colors: Vec<String>,
    pub identity_colors: Vec<String>,
    pub breakdown: String,
    pub stats: Option<SimulationResult>,
}

fn active_deck_colors(pips: &BTreeMap<char, i64>) -> Vec<String> {
    let mut colors: Vec<_> = constants::CARD_COLORS
        .iter()
        .filter(|color| {
            pips.get(&color.chars().next().unwrap())
                .copied()
                .unwrap_or(0)
                > 0
        })
        .map(|color| color.to_string())
        .collect();
    // Stable, like Python's `sorted(..., key=-pips)`: WUBRG resolves equal pips.
    colors.sort_by_key(|color| std::cmp::Reverse(pips[&color.chars().next().unwrap()]));
    colors
}

fn deck_signature(deck: &[Card]) -> BTreeMap<String, i64> {
    let mut signature = BTreeMap::new();
    for card in deck {
        *signature
            .entry(card.name_or_empty().to_string())
            .or_default() += card.count_or_one();
    }
    signature
}

fn display_variant(
    variant_name: &str,
    arch_key: &str,
    active: &[String],
    pips: &BTreeMap<char, i64>,
) -> (String, String) {
    if active.is_empty() {
        return (arch_key.to_string(), variant_name.to_string());
    }
    if active.len() == 1 {
        return (active[0].clone(), "Consistent".to_string());
    }
    if active.len() == 2 {
        if pips[&active[1].chars().next().unwrap()] <= 3 {
            return (active[0].clone(), format!("Splash {}", active[1]));
        }
        return (
            normalize_color_string(&active[..2].concat()),
            "Consistent".to_string(),
        );
    }
    let true_arch = normalize_color_string(&active[..2].concat());
    let label = if variant_name.contains("Soup") {
        "Good Stuff (Soup)".to_string()
    } else {
        format!("Splash {}", active[2..].concat())
    };
    (true_arch, label)
}

/// Python: `deck_identity_colors(data)`.
pub fn deck_identity_colors(suggestion: &DeckSuggestion) -> &[String] {
    &suggestion.identity_colors
}

/// Python: `select_safe_deck_index(final_list)`.
pub fn select_safe_deck_index(final_list: &[DeckSuggestion]) -> Option<usize> {
    final_list
        .iter()
        .enumerate()
        .filter(|(_, data)| deck_identity_colors(data).len() <= 2)
        .max_by(|(ia, a), (ib, b)| {
            let complete_a = !a.breakdown.contains("Incomplete Deck");
            let complete_b = !b.breakdown.contains("Incomplete Deck");
            complete_a
                .cmp(&complete_b)
                .then_with(|| {
                    a.rating
                        .round_ties_even()
                        .total_cmp(&b.rating.round_ties_even())
                })
                // `max_by` wants a greater result for fewer displayed colors.
                .then_with(|| b.colors.len().cmp(&a.colors.len()))
                .then_with(|| ib.cmp(ia))
        })
        .map(|(index, _)| index)
}

struct SuggestionPipeline<'a> {
    complete: Vec<DeckSuggestion>,
    incomplete: Vec<DeckSuggestion>,
    seen: BTreeSet<BTreeMap<String, i64>>,
    pool: &'a [Card],
    metrics: &'a dyn SetMetricsSource,
    tier_data: Option<&'a TierData>,
    iterations: usize,
    is_bo3: bool,
}

impl SuggestionPipeline<'_> {
    fn process_variant(
        &mut self,
        variant_name: &str,
        deck: Vec<Card>,
        colors: Vec<String>,
        arch_key: &str,
        splash: &[String],
    ) {
        if deck.is_empty() {
            return;
        }
        let spells: Vec<_> = deck.iter().filter(|card| !is_land(card)).cloned().collect();
        if spells.iter().map(Card::count_or_one).sum::<i64>() < 15 {
            return;
        }
        let signature = deck_signature(&deck);
        if !self.seen.insert(signature) {
            return;
        }
        let pips = mana_color_demand(&spells, &colors);
        let active = active_deck_colors(&pips);
        let mut identity: Vec<_> = active
            .iter()
            .filter(|color| pips[&color.chars().next().unwrap()] >= 2)
            .cloned()
            .collect();
        if identity.is_empty() {
            identity = active.iter().take(2).cloned().collect();
        }
        let (archetype_key, label_prefix) = display_variant(variant_name, arch_key, &active, &pips);
        let (rating, breakdown) = score_build(
            &deck,
            &colors,
            self.pool.len(),
            self.metrics,
            splash,
            self.tier_data,
        );
        let incomplete = breakdown.contains("Incomplete Deck");
        let suggestion = DeckSuggestion {
            archetype_key,
            label_prefix,
            rating,
            record: estimate_record(rating, self.is_bo3),
            sideboard_cards: get_sideboard(self.pool, &deck),
            stats: simulate_deck(&deck, self.iterations, 0),
            deck_cards: deck,
            colors: active,
            identity_colors: identity,
            breakdown,
        };
        if incomplete {
            self.incomplete.push(suggestion);
        } else {
            self.complete.push(suggestion);
        }
    }
}

/// Core, deterministic port of Python `suggest_deck`, without global caching,
/// progress callbacks, or final UI labels.  `event_type` determines the record
/// estimate exactly as Python (`"Trad"` means best-of-three).
pub fn suggest_deck(
    taken_cards: &[Card],
    metrics: &dyn SetMetricsSource,
    event_type: &str,
    tier_data: Option<&TierData>,
) -> Vec<DeckSuggestion> {
    suggest_deck_with_iterations(
        taken_cards,
        metrics,
        event_type,
        tier_data,
        DEFAULT_ITERATIONS,
    )
}

/// As [`suggest_deck`], with a caller-controlled deterministic simulation
/// budget.  This exists for fast tests and non-UI callers.
pub fn suggest_deck_with_iterations(
    taken_cards: &[Card],
    metrics: &dyn SetMetricsSource,
    event_type: &str,
    tier_data: Option<&TierData>,
    iterations: usize,
) -> Vec<DeckSuggestion> {
    if taken_cards.iter().filter(|card| !is_land(card)).count() < 15 {
        return Vec::new();
    }
    let mut pipeline = SuggestionPipeline {
        complete: Vec::new(),
        incomplete: Vec::new(),
        seen: BTreeSet::new(),
        pool: taken_cards,
        metrics,
        tier_data,
        iterations,
        is_bo3: event_type.contains("Trad"),
    };
    for main_colors in identify_top_pairs(taken_cards, Some(metrics), tier_data) {
        let arch_key = normalize_color_string(&main_colors.concat());
        let deck = build_variant_consistency(taken_cards, &main_colors, Some(metrics), tier_data);
        pipeline.process_variant("Consistent", deck, main_colors.clone(), &arch_key, &[]);
        let (deck, splash) =
            build_variant_greedy(taken_cards, &main_colors, Some(metrics), tier_data);
        if let Some(splash) = splash {
            let mut colors = main_colors.clone();
            colors.push(splash.clone());
            pipeline.process_variant(
                &format!("Splash {splash}"),
                deck,
                colors,
                &arch_key,
                &[splash],
            );
        }
    }
    let (deck, colors) = build_variant_soup(taken_cards, Some(metrics), tier_data);
    if !deck.is_empty() {
        let soup_colors: Vec<_> = if colors.is_empty() {
            vec!["All Decks".into()]
        } else {
            colors.iter().take(3).cloned().collect()
        };
        let arch = if colors.is_empty() {
            "All Decks".into()
        } else {
            normalize_color_string(&soup_colors.concat())
        };
        pipeline.process_variant("Good Stuff (Soup)", deck, soup_colors, &arch, &[]);
    }
    let mut final_list = if pipeline.complete.len() >= 3 {
        let mut result = pipeline.complete;
        if !result.iter().any(|data| data.identity_colors.len() <= 2)
            && let Some(best) = pipeline
                .incomplete
                .iter()
                .rev()
                .filter(|data| data.identity_colors.len() <= 2)
                .max_by(|a, b| a.rating.total_cmp(&b.rating))
        {
            result.push(best.clone());
        }
        result
    } else {
        pipeline
            .complete
            .into_iter()
            .chain(pipeline.incomplete)
            .collect()
    };
    final_list.sort_by(|a, b| b.rating.total_cmp(&a.rating));
    let best_score = match final_list.first() {
        Some(data) => data.rating,
        None => return Vec::new(),
    };
    let best_safe = select_safe_deck_index(&final_list);
    let mut filtered = Vec::new();
    let mut accepted = Vec::new();
    for (index, item) in final_list.into_iter().enumerate() {
        let signature = deck_signature(&item.deck_cards);
        let overlap = accepted
            .iter()
            .map(|other: &BTreeMap<String, i64>| {
                signature
                    .iter()
                    .map(|(name, count)| (*count).min(*other.get(name).unwrap_or(&0)))
                    .sum::<i64>()
            })
            .max()
            .unwrap_or(0);
        let diff = 40 - overlap;
        let is_safe = best_safe == Some(index);
        let keep = filtered.is_empty()
            || is_safe
            || (diff >= 3
                && if diff >= 10 {
                    item.rating >= best_score - 25.0
                } else {
                    item.rating >= best_score - 50.0
                });
        if keep {
            accepted.push(signature);
            filtered.push(item);
            if filtered.len() == 10 {
                break;
            }
        }
    }
    if let Some(index) = select_safe_deck_index(&filtered) {
        filtered[index].label_prefix = filtered[index]
            .label_prefix
            .replace("Consistent", "Safe Core");
        if index > 0 && filtered[0].rating - filtered[index].rating <= SAFE_DECK_PROMOTE_TO_TOP_GAP
        {
            let safe = filtered.remove(index);
            filtered.insert(0, safe);
        }
    }
    filtered
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::DeckColorStats;
    use indexmap::IndexMap;
    fn card(name: &str, land: bool, color: &str, wr: f64) -> Card {
        Card {
            name: Some(name.into()),
            types: if land {
                vec!["Land".into()]
            } else {
                vec!["Creature".into()]
            },
            colors: if !color.is_empty() {
                vec![color.into()]
            } else {
                Vec::new()
            },
            mana_cost: if !color.is_empty() {
                format!("{{1}}{{{color}}}")
            } else {
                String::new()
            },
            deck_colors: IndexMap::from([(
                String::from("All Decks"),
                DeckColorStats {
                    gihwr: Some(wr),
                    ..Default::default()
                },
            )]),
            ..Card::default()
        }
    }
    struct TestMetrics;
    impl SetMetricsSource for TestMetrics {
        fn get_metrics(&self, _color: &str, _field: &str) -> (f64, f64) {
            (55.0, 3.0)
        }
        fn get_sample_count(&self, _color: &str, _field: &str) -> i64 {
            1
        }
    }

    #[test]
    fn sideboard_subtracts_stacked_counts() {
        let pool = vec![
            card("A", false, "G", 55.0),
            card("A", false, "G", 55.0),
            card("B", false, "G", 55.0),
        ];
        let deck = vec![pool[0].clone()];
        let sideboard = get_sideboard(&pool, &deck);
        assert_eq!(
            sideboard
                .iter()
                .map(|c| (c.name_or_empty(), c.count_or_one()))
                .collect::<Vec<_>>(),
            vec![("A", 1), ("B", 1)]
        );
    }
    #[test]
    fn swap_one_merges_counts_without_mutating_inputs() {
        let mut a = card("A", false, "G", 51.0);
        a.count = Some(2);
        let b = card("B", false, "G", 60.0);
        let (deck, sideboard) = swap_one(&[a.clone(), b.clone()], std::slice::from_ref(&b), &a, &b);
        assert_eq!(
            deck.iter()
                .find(|c| c.name_or_empty() == "B")
                .unwrap()
                .count_or_one(),
            2
        );
        assert_eq!(sideboard[0].count_or_one(), 1);
        assert_eq!(a.count_or_one(), 2);
    }
    #[test]
    fn consistency_builds_forty_cards_and_keeps_best_spells() {
        let mut pool: Vec<Card> = (0..24)
            .map(|n| card(&format!("G{n}"), false, "G", 50.0 + n as f64))
            .collect();
        pool.push(card("Bad", false, "G", 10.0));
        let deck = build_variant_consistency(&pool, &["G".into()], Some(&TestMetrics), None);
        assert_eq!(deck.iter().map(Card::count_or_one).sum::<i64>(), 40);
        assert!(deck.iter().all(|c| c.name_or_empty() != "Bad"));
    }

    #[test]
    fn safe_index_prefers_complete_tight_mana() {
        let make = |rating, colors: &[&str], identity: &[&str], breakdown: &str| DeckSuggestion {
            archetype_key: "BG".into(),
            label_prefix: "Consistent".into(),
            rating,
            record: String::new(),
            deck_cards: Vec::new(),
            sideboard_cards: Vec::new(),
            colors: colors.iter().map(|s| s.to_string()).collect(),
            identity_colors: identity.iter().map(|s| s.to_string()).collect(),
            breakdown: breakdown.into(),
            stats: None,
        };
        let suggestions = vec![
            make(83.0, &["B", "G", "U"], &["B", "G", "U"], "Solid"),
            make(50.0, &["G", "U"], &["G", "U"], "Incomplete Deck (-20.0)"),
            make(45.0, &["B", "G"], &["B", "G"], "Solid"),
        ];
        assert_eq!(select_safe_deck_index(&suggestions), Some(2));
    }

    #[test]
    fn safe_index_keeps_the_first_deck_on_equal_rounded_rating() {
        let suggestion = DeckSuggestion {
            archetype_key: "BG".into(),
            label_prefix: "Consistent".into(),
            rating: 44.1,
            record: String::new(),
            deck_cards: Vec::new(),
            sideboard_cards: Vec::new(),
            colors: vec!["B".into(), "G".into()],
            identity_colors: vec!["B".into(), "G".into()],
            breakdown: String::new(),
            stats: None,
        };
        let mut later = suggestion.clone();
        later.rating = 44.5;
        assert_eq!(select_safe_deck_index(&[suggestion, later]), Some(0));
    }

    #[test]
    fn suggestions_are_ranked_deterministic_and_include_sideboards() {
        let mut pool: Vec<Card> = (0..24)
            .map(|n| card(&format!("Red {n}"), false, "R", 57.0 + (n % 3) as f64))
            .collect();
        pool.extend((0..20).map(|n| card(&format!("Green {n}"), false, "G", 56.0)));
        pool.extend((0..3).map(|n| card(&format!("Blue {n}"), false, "U", 63.0)));
        pool.push(card("Evolving Wilds", true, "", 55.0));
        let first = suggest_deck_with_iterations(&pool, &TestMetrics, "PremierDraft", None, 20);
        let second = suggest_deck_with_iterations(&pool, &TestMetrics, "PremierDraft", None, 20);
        assert!(!first.is_empty());
        assert_eq!(first, second);
        assert!(first.windows(2).all(|pair| pair[0].rating >= pair[1].rating || pair[0].label_prefix == "Safe Core"));
        assert!(
            first
                .iter()
                .all(|suggestion| !suggestion.sideboard_cards.is_empty())
        );
        assert!(first.iter().all(|suggestion| suggestion.stats.is_some()));
    }
}
