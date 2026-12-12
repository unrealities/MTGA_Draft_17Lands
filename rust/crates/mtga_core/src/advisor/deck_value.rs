//! Port of `src/advisor/deck_value.py`: average filler cards and marginal
//! value of a card to the best quick-built deck.
//!
//! Cards are typed [`Card`]s and metrics/tier lists use the core traits and
//! aliases. `pool_value` and `marginal_values` use the same four quick-build
//! variants as the Python implementation.

use indexmap::IndexMap;

use crate::advisor::deck_builder::{
    build_variant_consistency, build_variant_curve, build_variant_greedy, build_variant_soup,
    score_build,
};
use crate::advisor::deck_scorer::identify_top_pairs;
use crate::card::Card;
use crate::card_logic::{SetMetricsSource, TierData};

struct EmptyMetrics;
impl SetMetricsSource for EmptyMetrics {
    fn get_metrics(&self, _color: &str, _field: &str) -> (f64, f64) {
        (0.0, 0.0)
    }
    fn get_sample_count(&self, _color: &str, _field: &str) -> i64 {
        0
    }
}

/// A full draft's picks and a deck's spells, as the deck score counts them.
pub const PICKS: usize = 42;
pub const DECK_SPELLS: usize = 23;
pub const FILLER_CMC: f64 = 3.0;
pub const FILLER_GIHWR_FALLBACK: f64 = 54.0;

/// Fillers to pad a pool of `pool_size` cards with, before its next pick.
/// Python's `round` is ties-to-even; the positive integer expression below
/// reproduces that behavior without floating point.
pub fn filler_count(pool_size: usize) -> usize {
    let numerator = DECK_SPELLS * (PICKS - 1).saturating_sub(pool_size);
    let quotient = numerator / PICKS;
    let remainder = numerator % PICKS;
    quotient + usize::from(remainder * 2 > PICKS || (remainder * 2 == PICKS && quotient % 2 == 1))
}

/// `count` average cards that fit any deck: colorless three-mana creatures.
pub fn make_fillers(count: usize, metrics: Option<&dyn SetMetricsSource>) -> Vec<Card> {
    let (mean, _) = metrics.map_or((0.0, 0.0), |m| m.get_metrics("All Decks", "gihwr"));
    let gihwr = if mean == 0.0 {
        FILLER_GIHWR_FALLBACK
    } else {
        mean
    };
    (0..count)
        .map(|i| {
            let mut card = Card::named(format!("Deck Value Filler {}", i + 1));
            card.types = vec!["Creature".into()];
            card.mana_cost = "{3}".into();
            card.cmc = FILLER_CMC;
            card.deck_colors.insert(
                "All Decks".into(),
                crate::card::DeckColorStats {
                    gihwr: Some(gihwr),
                    ..Default::default()
                },
            );
            card
        })
        .collect()
}

/// Quick builders take one entry per available copy. A zero/negative count is
/// ignored; absent count means one, matching Python's `card.get('count', 1)`.
fn single_copies(cards: &[Card]) -> Vec<Card> {
    let mut copies = Vec::new();
    for card in cards {
        let count = card.count_or_one();
        if count == 1 {
            copies.push(card.clone());
        } else if count > 1 {
            for _ in 0..count {
                let mut copy = card.clone();
                copy.count = Some(1);
                copies.push(copy);
            }
        }
    }
    copies
}

/// V: the best deck score among quick builds of `pool` plus `fillers`.
pub fn pool_value(
    pool: &[Card],
    metrics: Option<&dyn SetMetricsSource>,
    fillers: &[Card],
    tier_data: Option<&TierData>,
) -> f64 {
    let mut full = single_copies(pool);
    full.extend(single_copies(fillers));
    best_score(&full, metrics, tier_data)
}

fn best_score(
    full: &[Card],
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) -> f64 {
    let mut builds: Vec<(Vec<Card>, Vec<String>, Vec<String>)> = Vec::new();
    for pair in identify_top_pairs(full, metrics, tier_data) {
        builds.push((
            build_variant_consistency(full, &pair, metrics, tier_data),
            pair.clone(),
            vec![],
        ));
        builds.push((
            build_variant_curve(full, &pair, metrics, tier_data),
            pair.clone(),
            vec![],
        ));
        let (deck, splash) = build_variant_greedy(full, &pair, metrics, tier_data);
        if let Some(splash) = splash {
            let mut colors = pair;
            colors.push(splash.clone());
            builds.push((deck, colors, vec![splash]));
        } else {
            builds.push((deck, pair, vec![]));
        }
    }
    let (deck, colors) = build_variant_soup(full, metrics, tier_data);
    if !deck.is_empty() {
        let soup_colors = if colors.is_empty() {
            vec!["All Decks".into()]
        } else {
            colors.into_iter().take(3).collect()
        };
        builds.push((deck, soup_colors, vec![]));
    }
    let empty = EmptyMetrics;
    let metrics_for_score = metrics.unwrap_or(&empty);
    builds
        .into_iter()
        .filter(|(deck, _, _)| !deck.is_empty())
        .map(|(deck, colors, splash)| {
            score_build(
                &deck,
                &colors,
                full.len(),
                metrics_for_score,
                &splash,
                tier_data,
            )
            .0
        })
        .fold(0.0, f64::max)
}

/// `{card name: V(pool + card) - V(pool)}` for distinct named pack cards.
/// Both values use the same filler cards.
pub fn marginal_values(
    pack: &[Card],
    pool: &[Card],
    metrics: Option<&dyn SetMetricsSource>,
    tier_data: Option<&TierData>,
) -> IndexMap<String, f64> {
    let mut candidates = IndexMap::new();
    for card in pack {
        let name = card.name_or_empty();
        if !name.is_empty() && card.count_or_one() > 0 && !candidates.contains_key(name) {
            let mut one = card.clone();
            one.count = Some(1);
            candidates.insert(name.to_owned(), one);
        }
    }
    if candidates.is_empty() {
        return IndexMap::new();
    }
    let copies = single_copies(pool);
    let fillers = make_fillers(filler_count(copies.len()), metrics);
    let mut base_full = copies.clone();
    base_full.extend(fillers.clone());
    let base = best_score(&base_full, metrics, tier_data);
    candidates
        .into_iter()
        .map(|(name, card)| {
            let mut full = copies.clone();
            full.push(card);
            full.extend(fillers.clone());
            (name, best_score(&full, metrics, tier_data) - base)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filler_count_fades_from_full_deck_to_none() {
        assert_eq!(filler_count(0), 22);
        assert_eq!(filler_count(14), 15);
        assert_eq!(filler_count(28), 7);
        assert_eq!(filler_count(41), 0);
        assert_eq!(filler_count(60), 0);
    }

    #[test]
    fn fillers_are_unique_colorless_three_drop_creatures() {
        let fillers = make_fillers(3, None);
        assert_eq!(
            fillers.iter().map(Card::name_or_empty).collect::<Vec<_>>(),
            [
                "Deck Value Filler 1",
                "Deck Value Filler 2",
                "Deck Value Filler 3"
            ]
        );
        assert!(
            fillers
                .iter()
                .all(|c| c.colors.is_empty() && c.cmc == 3.0 && c.types == ["Creature"])
        );
        assert!(
            fillers
                .iter()
                .all(|c| c.stats("All Decks").unwrap().gihwr == Some(54.0))
        );
    }

    #[test]
    fn stacks_expand_to_single_copies() {
        let mut stack = Card::named("Stack");
        stack.count = Some(3);
        let copies = single_copies(&[stack]);
        assert_eq!(copies.len(), 3);
        assert!(copies.iter().all(|c| c.count == Some(1)));
        assert!(single_copies(&[]).is_empty());
    }

    #[test]
    fn empty_pool_and_pack_have_zero_value_and_no_marginals() {
        assert_eq!(pool_value(&[], None, &[], None), 0.0);
        assert!(marginal_values(&[], &[], None, None).is_empty());
    }
}
