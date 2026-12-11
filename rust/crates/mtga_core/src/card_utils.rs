//! Port of `src/card_utils.py`: leaf-level card helpers.
//!
//! Deviations from Python: a non-ASCII digit in a cost-reduction clause is
//! treated like Python's `ValueError` path (the clause is ignored) and integer
//! arithmetic saturates instead of growing without bound. `oracle_text: null`
//! in JSON counts as absent, so `text` is used (Python would read `"none"`).

use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::Regex;

use crate::card::Card;

static REDUCTION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"costs?\s+(.*?)\s+less").unwrap());
static BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{(.*?)\}").unwrap());
static DIGITS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());

/// Alternate cost keywords that typically mean it's castable for much cheaper.
const ALT_KEYWORDS: &[&str] = &[
    "evoke {",
    "prototype {",
    "spectacle {",
    "surge {",
    "cleave {",
    "blitz {",
    "prowl {",
    "madness {",
    "miracle {",
    "convoke",
    "affinity for",
    "improvise",
    "spree",
    "sneak {",
];

/// Total mana a "costs ... less" clause removes, or `None` when the clause
/// holds something that Python's `int()` would reject.
fn total_reduction(cost_str: &str) -> Option<i64> {
    let blocks: Vec<&str> = BLOCK_RE
        .captures_iter(cost_str)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    let mut total: i64 = 0;
    if blocks.is_empty() {
        // e.g. "costs 2 less"
        for d in DIGITS_RE.find_iter(cost_str) {
            total = total.saturating_add(d.as_str().parse::<i64>().ok()?);
        }
    } else {
        // e.g. "costs {1} and {U} less"
        for b in blocks {
            if !b.is_empty() && b.chars().all(|c| c.is_ascii_digit()) {
                total = total.saturating_add(b.parse::<i64>().ok()?);
            } else {
                total = total.saturating_add(1);
            }
        }
    }
    Some(total)
}

/// Determines the practical mana cost of a card by checking for cost-reduction
/// mechanics, alternate casting costs (Disguise/Morph/Evoke), and channel
/// abilities. Prevents expensive but highly playable cards from being falsely
/// penalized as "clunky".
pub fn get_functional_cmc(card: &Card) -> i64 {
    let raw_cmc = card.cmc.trunc() as i64; // Python: int(cmc)
    let text = card.rules_text().to_lowercase();

    if text.is_empty() {
        return raw_cmc;
    }

    if text.contains("landcycling") || text.contains("bloodrush") {
        return raw_cmc.min(2);
    }

    // Mechanics that let you play the card face down for 3.
    if text.contains("disguise {")
        || text.contains("morph {")
        || text.contains("face down as a 2/2")
    {
        return raw_cmc.min(3);
    }

    // Channel abilities (act as spells).
    if text.contains("channel \u{2014}") || text.contains("channel -") {
        return raw_cmc.min(2);
    }

    // Generic cost reduction: "costs {3} less", "costs {1} and {U} less", "costs 2 less".
    if let Some(m) = REDUCTION_RE.captures(&text)
        && let Some(total) = total_reduction(m.get(1).unwrap().as_str())
        && total > 0
    {
        return raw_cmc.saturating_sub(total).max(1);
    }

    // Generically treat alternate costs as 2 mana cheaper for curve/simulation purposes.
    if raw_cmc > 3 && ALT_KEYWORDS.iter().any(|kw| text.contains(kw)) {
        return (raw_cmc - 2).max(2);
    }

    raw_cmc
}

/// Consolidates duplicates for UI display: one card per name (first one wins,
/// in first-seen order) with `count` set to how many were given. A card with no
/// name is grouped under `"Unknown"`.
pub fn stack_cards(cards: &[Card]) -> Vec<Card> {
    let mut stacked: IndexMap<&str, Card> = IndexMap::new();
    for card in cards {
        let name = card.name.as_deref().unwrap_or("Unknown");
        stacked
            .entry(name)
            .and_modify(|c| c.count = Some(c.count.unwrap_or(0) + 1))
            .or_insert_with(|| Card {
                count: Some(1),
                ..card.clone()
            });
    }
    stacked.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oracle(cmc: f64, text: &str) -> Card {
        Card {
            cmc,
            oracle_text: Some(text.into()),
            ..Card::default()
        }
    }

    fn text(cmc: f64, text: &str) -> Card {
        Card {
            cmc,
            text: Some(text.into()),
            ..Card::default()
        }
    }

    // tests/test_card_logic.py::test_get_functional_cmc_mechanics
    #[test]
    fn get_functional_cmc_mechanics() {
        // Disguise / Morph (max 3)
        assert_eq!(get_functional_cmc(&oracle(5.0, "disguise {2}{G}")), 3);
        assert_eq!(get_functional_cmc(&oracle(4.0, "face down as a 2/2")), 3);
        // General cost reduction
        assert_eq!(
            get_functional_cmc(&oracle(8.0, "this spell costs {1} and {U} less")),
            6
        );
        assert_eq!(get_functional_cmc(&oracle(5.0, "costs 2 less to cast")), 3);
        // Spree, Blitz
        assert_eq!(get_functional_cmc(&oracle(6.0, "spree")), 4);
        assert_eq!(get_functional_cmc(&oracle(5.0, "blitz {1}{R}")), 3);
        // Empty / missing data
        assert_eq!(get_functional_cmc(&Card::default()), 0);
        let null_text: Card = serde_json::from_str(r#"{"cmc": 2, "oracle_text": null}"#).unwrap();
        assert_eq!(get_functional_cmc(&null_text), 2);
    }

    // tests/test_card_logic_extra.py::test_get_functional_cmc
    #[test]
    fn get_functional_cmc_extra() {
        assert_eq!(get_functional_cmc(&text(5.0, "landcycling")), 2);
        assert_eq!(get_functional_cmc(&text(4.0, "morph {3}")), 3);
        assert_eq!(get_functional_cmc(&text(6.0, "channel \u{2014}")), 2);
        assert_eq!(get_functional_cmc(&text(6.0, "costs {2} less")), 4);
        assert_eq!(get_functional_cmc(&text(5.0, "evoke {2}")), 3);
        assert_eq!(get_functional_cmc(&text(2.0, "")), 2);
        assert_eq!(get_functional_cmc(&text(0.0, "prototype {1}")), 0);
    }

    #[test]
    fn get_functional_cmc_edge_cases() {
        // Keyword checks are case-insensitive; bloodrush and ASCII-hyphen channel too.
        assert_eq!(
            get_functional_cmc(&oracle(5.0, "Bloodrush \u{2014} {R}")),
            2
        );
        assert_eq!(get_functional_cmc(&oracle(4.0, "Channel - discard")), 2);
        assert_eq!(get_functional_cmc(&oracle(1.0, "landcycling {1}")), 1);
        // Reduction never goes below 1 and is skipped when it totals 0.
        assert_eq!(get_functional_cmc(&oracle(2.0, "costs {5} less")), 1);
        assert_eq!(get_functional_cmc(&oracle(4.0, "costs 0 less")), 4);
        // Non-numeric blocks count 1 each; text before "costs" is ignored.
        assert_eq!(get_functional_cmc(&oracle(7.0, "costs {x}{y}{z} less")), 4);
        assert_eq!(get_functional_cmc(&oracle(5.0, "this costs one less")), 5);
        // A reduction that applies beats the alt-keyword discount; without one the
        // discount needs cmc > 3 and never goes below 2.
        assert_eq!(
            get_functional_cmc(&oracle(5.0, "convoke. costs {1} less")),
            4
        );
        assert_eq!(get_functional_cmc(&oracle(4.0, "improvise")), 2);
        assert_eq!(get_functional_cmc(&oracle(3.0, "improvise")), 3);
        assert_eq!(
            get_functional_cmc(&oracle(9.0, "affinity for artifacts")),
            7
        );
        // Oracle text takes priority over text, even when empty.
        let both = Card {
            cmc: 5.0,
            oracle_text: Some(String::new()),
            text: Some("landcycling".into()),
            ..Card::default()
        };
        assert_eq!(get_functional_cmc(&both), 5);
        // Fractional cmc truncates like int().
        assert_eq!(get_functional_cmc(&oracle(3.9, "")), 3);
    }

    // tests/test_taken_cards.py::test_card_stacking (logic part)
    #[test]
    fn stack_cards_counts_duplicates_in_first_seen_order() {
        let mut aven = Card::named("Aven");
        aven.cmc = 2.0;
        let cards = [
            Card::named("Plains"),
            aven.clone(),
            Card::named("Plains"),
            Card::default(),
            Card::default(),
        ];
        let stacked = stack_cards(&cards);
        let summary: Vec<_> = stacked
            .iter()
            .map(|c| (c.name.as_deref(), c.count))
            .collect();
        assert_eq!(
            summary,
            [
                (Some("Plains"), Some(2)),
                (Some("Aven"), Some(1)),
                (None, Some(2))
            ]
        );
        assert_eq!(stacked[1].cmc, 2.0);
        // Inputs are not modified and a pre-set count is reset to 1.
        assert_eq!(cards[0].count, None);
        let mut pre = Card::named("X");
        pre.count = Some(7);
        assert_eq!(stack_cards(&[pre])[0].count, Some(1));
        assert!(stack_cards(&[]).is_empty());
    }
}
