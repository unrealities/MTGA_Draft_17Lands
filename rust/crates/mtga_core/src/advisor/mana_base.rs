//! Port of `src/advisor/mana_base.py`: Frank Karsten style mana base generation
//! and mana source analysis.
//!
//! Deviations from Python:
//! - Colors in the `colors` argument that are not one of WUBRG are ignored when
//!   they would be used as a fallback "active color" (Python would raise
//!   `KeyError` there).
//! - `select_useful_lands` takes `Option<&dyn SetMetricsSource>` instead of a
//!   duck-typed object, and returns clones of the chosen cards.
//! - `count_fixing` and `get_strict_colors` return `IndexMap<String, i64>` and
//!   `Vec<String>` (colors in WUBRG order).

use std::collections::HashMap;

use indexmap::IndexMap;

use crate::card::Card;
use crate::card_logic::SetMetricsSource;
use crate::constants;
use crate::mana_cost::{assign_mana_colors, mana_color_demand, off_color_requirements};

const NONE: &[&str] = &[];

fn color_map<T: Copy>(value: T) -> HashMap<&'static str, T> {
    constants::CARD_COLORS.iter().map(|&c| (c, value)).collect()
}

/// Python: `calculate_dynamic_mana_base(spells, non_basic_lands, colors, forced_count=17)`.
pub fn calculate_dynamic_mana_base<S: AsRef<str>>(
    spells: &[Card],
    non_basic_lands: &[Card],
    colors: &[S],
    forced_count: i64,
) -> Vec<Card> {
    if forced_count <= 0 {
        return Vec::new();
    }
    let colors: Vec<&str> = colors.iter().map(|c| c.as_ref()).collect();

    let mut strict_pips: HashMap<&str, i64> = color_map(0);
    let mut max_pip_in_single_card: HashMap<&str, i64> = color_map(0);
    let mut lowest_cmc: HashMap<&str, i64> = color_map(99);

    let pool: Vec<Card> = spells.iter().chain(non_basic_lands).cloned().collect();
    let analyzer = ManaSourceAnalyzer::new(&pool);
    let existing_sources = &analyzer.sources;
    let any_color_lands = analyzer.any_color_land_sources;
    let any_color_spells = analyzer.any_color_spell_sources;
    let any_color_enabler_pips = &analyzer.any_color_enabler_pips;

    for (card, assigned) in spells.iter().zip(assign_mana_colors(spells, &colors)) {
        let copies = card.count_or_one();
        // Python: int(card.get("cmc", 99) or 99)
        let cmc = if card.cmc == 0.0 { 99 } else { card.cmc as i64 };

        if !card.mana_cost.is_empty() {
            let mut card_color_pips: HashMap<&str, i64> = color_map(0);
            for color in assigned {
                if let Some(slot) = card_color_pips.get_mut(color.to_string().as_str()) {
                    *slot += 1;
                }
            }
            for (&c, &count) in &card_color_pips {
                if count > 0 {
                    *strict_pips.get_mut(c).unwrap() += count * copies;
                    let m = max_pip_in_single_card.get_mut(c).unwrap();
                    if count > *m {
                        *m = count;
                    }
                    let l = lowest_cmc.get_mut(c).unwrap();
                    if cmc < *l {
                        *l = cmc;
                    }
                }
            }
        } else {
            for c in &card.colors {
                if colors.contains(&c.as_str()) && strict_pips.contains_key(c.as_str()) {
                    let c = c.as_str();
                    *strict_pips.get_mut(c).unwrap() += copies;
                    let m = max_pip_in_single_card.get_mut(c).unwrap();
                    *m = (*m).max(1);
                    let l = lowest_cmc.get_mut(c).unwrap();
                    *l = cmc.min(*l);
                }
            }
        }
    }

    // Cover every color the deck actually pips, not just the declared ones.
    let mut active_colors: Vec<&str> = constants::CARD_COLORS
        .iter()
        .copied()
        .filter(|c| strict_pips[c] > 0)
        .collect();
    if active_colors.is_empty() {
        active_colors = if colors.is_empty() {
            vec!["W", "U", "B", "R", "G"]
        } else {
            colors
                .iter()
                .copied()
                .filter(|c| strict_pips.contains_key(c))
                .collect()
        };
    }
    let mut sorted_active = active_colors;
    // Stable, descending by pips (Python sorted(..., reverse=True) is stable).
    sorted_active.sort_by(|a, b| strict_pips[b].cmp(&strict_pips[a]));
    let top_two: Vec<&str> = sorted_active.iter().take(2).copied().collect();

    let src = |c: &str| existing_sources.get(c).copied().unwrap_or(0);
    let enabler = |c: &str| any_color_enabler_pips.get(c).copied().unwrap_or(0);

    let mut targets: HashMap<&str, i64> = HashMap::new();
    for &c in &sorted_active {
        let pips = strict_pips[c];
        let max_pip = max_pip_in_single_card[c];
        let mut target = if max_pip >= 3 {
            9
        } else if max_pip == 2 {
            if pips <= 3 {
                6
            } else if pips <= 5 {
                7
            } else {
                8
            }
        } else {
            match pips {
                0 => 0,
                1 => 3,
                2..=3 => 4,
                4..=5 => 5,
                6..=8 => 7,
                _ => 8,
            }
        };

        if lowest_cmc[c] <= 1 && target > 0 {
            target = target.max(8);
        } else if lowest_cmc[c] == 2 && target > 0 {
            target = target.max(7);
        }
        if enabler(c) > 0 {
            target = target.max(8);
        }
        targets.insert(c, target);
    }

    let mut allocations: IndexMap<&str, i64> = sorted_active.iter().map(|&c| (c, 0)).collect();
    for &c in &sorted_active {
        // One-shot fixers are worth roughly half a permanent source; only lands
        // that produce any color count at full weight.
        let effective_spell_fixers = (any_color_spells - enabler(c)).max(0);
        let effective_any = any_color_lands + 2.min(effective_spell_fixers / 2);
        let provided = src(c) + effective_any;
        let deficit = targets[c] - provided;

        let color_max_pip = max_pip_in_single_card[c];
        let value = if !top_two.contains(&c) {
            0.max(deficit.min(if color_max_pip >= 2 { 4 } else { 2 }))
        } else {
            0.max(deficit)
        };
        allocations.insert(c, value);
    }

    let total_allocated: i64 = allocations.values().sum();
    if total_allocated > forced_count {
        let mut diff = total_allocated - forced_count;
        let trim_order: Vec<&str> = sorted_active.iter().rev().copied().collect();
        while diff > 0 {
            for &c in &trim_order {
                if allocations[c] > 0 && diff > 0 {
                    if allocations[c] == 1
                        && !top_two.contains(&c)
                        && trim_order.iter().any(|k| allocations[k] > 1)
                    {
                        continue;
                    }
                    allocations[c] -= 1;
                    diff -= 1;
                }
            }
        }
    } else if total_allocated < forced_count {
        // Give the remaining slots to the color with the most pips per source.
        let mut diff = forced_count - total_allocated;
        while diff > 0 {
            let mut best_c = sorted_active[0];
            let mut best = f64::NEG_INFINITY;
            for &c in &sorted_active {
                let key = strict_pips[c] as f64 / ((src(c) + allocations[c]) as f64 + 1.0);
                if key > best {
                    best = key;
                    best_c = c;
                }
            }
            allocations[best_c] += 1;
            diff -= 1;
        }
    }

    // Never leave a pipped color with zero sources of any kind.
    for &c in &sorted_active {
        if allocations[c] == 0 && src(c) == 0 && any_color_lands == 0 {
            // Python max(allocations, key=...): first maximum in insertion order.
            let mut donor = *allocations.keys().next().unwrap();
            for (&k, &v) in &allocations {
                if v > allocations[donor] {
                    donor = k;
                }
            }
            if allocations[donor] > 1 {
                allocations[donor] -= 1;
                allocations[c] += 1;
            }
        }
    }

    let mut lands = Vec::new();
    for (&c, &count) in &allocations {
        if count > 0 {
            lands.extend(create_basic_lands(c, count));
        }
    }

    let final_diff = forced_count - lands.len() as i64;
    if final_diff > 0 {
        let fallback_color = sorted_active.first().copied().unwrap_or("W");
        lands.extend(create_basic_lands(fallback_color, final_diff));
    }
    lands
}

/// Python: `create_basic_lands(color, count)`.
pub fn create_basic_lands(color: &str, count: i64) -> Vec<Card> {
    if count <= 0 {
        return Vec::new();
    }
    let name = match color {
        "W" => "Plains",
        "U" => "Island",
        "B" => "Swamp",
        "R" => "Mountain",
        "G" => "Forest",
        _ => "Wastes",
    };
    (0..count)
        .map(|_| Card {
            name: Some(name.to_string()),
            cmc: 0.0,
            types: vec!["Land".into(), "Basic".into()],
            colors: vec![color.to_string()],
            count: Some(1),
            ..Card::default()
        })
        .collect()
}

/// Color feasibility, not proof of sufficient sources or mana this turn.
/// Python: `is_castable(card, colors, strict=True)`.
pub fn is_castable<S: AsRef<str>>(card: &Card, colors: &[S], strict: bool) -> bool {
    if card.colors.is_empty() && card.mana_cost.is_empty() {
        return true;
    }
    if strict {
        off_color_requirements(card, colors).is_empty()
    } else {
        card.colors
            .iter()
            .any(|c| colors.iter().any(|x| x.as_ref() == c))
    }
}

/// Python: `ManaSourceAnalyzer`.
#[derive(Debug, Clone)]
pub struct ManaSourceAnalyzer {
    pub sources: IndexMap<String, i64>,
    /// Lands that produce any color are dependable sources.
    pub any_color_land_sources: i64,
    /// Spells that fix (Treasure makers, dorks) are transient.
    pub any_color_spell_sources: i64,
    pub any_color_enabler_pips: IndexMap<String, i64>,
    pub total_fixing_cards: i64,
}

const SPECIFIC_FIXING: &[(&str, &str)] = &[
    ("plainscycling", "W"),
    ("search your library for a plains", "W"),
    ("islandcycling", "U"),
    ("search your library for an island", "U"),
    ("swampcycling", "B"),
    ("search your library for a swamp", "B"),
    ("mountaincycling", "R"),
    ("search your library for a mountain", "R"),
    ("forestcycling", "G"),
    ("search your library for a forest", "G"),
];

fn zero_colors() -> IndexMap<String, i64> {
    constants::CARD_COLORS
        .iter()
        .map(|c| (c.to_string(), 0))
        .collect()
}

impl ManaSourceAnalyzer {
    pub fn new(pool: &[Card]) -> Self {
        let mut a = Self {
            sources: zero_colors(),
            any_color_land_sources: 0,
            any_color_spell_sources: 0,
            any_color_enabler_pips: zero_colors(),
            total_fixing_cards: 0,
        };
        for card in pool {
            a.evaluate(card);
        }
        a
    }

    /// Python property `any_color_sources`.
    pub fn any_color_sources(&self) -> i64 {
        self.any_color_land_sources + self.any_color_spell_sources
    }

    fn evaluate(&mut self, card: &Card) {
        let count = card.count_or_one();
        let text = card.rules_text().to_lowercase();
        let name = card.name_or_empty().to_lowercase();
        let is_land = card.types.iter().any(|t| t == "Land");
        let has_tag = |t: &str| card.tags.iter().any(|x| x == t);

        let mut specific_match_found = false;
        for (phrase, color) in SPECIFIC_FIXING {
            if text.contains(phrase) {
                *self.sources.get_mut(*color).unwrap() += count;
                self.total_fixing_cards += count;
                specific_match_found = true;
            }
        }

        let mut is_universal = constants::FIXING_KEYWORDS.iter().any(|p| text.contains(p))
            || constants::FIXING_NAMES.iter().any(|f| name.contains(f));

        if has_tag("fixing_ramp") && !is_land && !specific_match_found && !is_universal {
            let mut produces_specific = false;
            for c in constants::CARD_COLORS {
                let lc = c.to_lowercase();
                if text.contains(&format!("add {{{lc}}}"))
                    || text.contains(&format!("adds {{{lc}}}"))
                {
                    *self.sources.get_mut(*c).unwrap() += count;
                    produces_specific = true;
                }
            }
            if produces_specific {
                self.total_fixing_cards += count;
            } else {
                is_universal = true;
            }
        }

        if is_universal && !specific_match_found {
            if is_land {
                self.any_color_land_sources += count;
            } else {
                self.any_color_spell_sources += count;
            }
            self.total_fixing_cards += count;
            for c in &card.colors {
                if let Some(v) = self.any_color_enabler_pips.get_mut(c.as_str()) {
                    *v += count;
                }
            }
            return;
        }

        if is_land && !card.types.iter().any(|t| t == "Basic") {
            if card.colors.is_empty() && has_tag("fixing_ramp") && !specific_match_found {
                self.any_color_land_sources += count;
                self.total_fixing_cards += count;
                return;
            }
            for c in &card.colors {
                if let Some(v) = self.sources.get_mut(c.as_str()) {
                    *v += count;
                }
            }
            if card.colors.len() > 1 || has_tag("fixing_ramp") {
                self.total_fixing_cards += count;
            }
        }
    }
}

/// Python: `count_fixing(pool)`.
pub fn count_fixing(pool: &[Card]) -> IndexMap<String, i64> {
    let a = ManaSourceAnalyzer::new(pool);
    constants::CARD_COLORS
        .iter()
        .map(|c| (c.to_string(), a.sources[*c] + a.any_color_sources()))
        .collect()
}

/// Python: `get_strict_colors(spells)`.
pub fn get_strict_colors(spells: &[Card]) -> Vec<String> {
    let pips = mana_color_demand(spells, NONE);
    constants::CARD_COLORS
        .iter()
        .filter(|c| pips[&c.chars().next().unwrap()] > 0)
        .map(|c| c.to_string())
        .collect()
}

fn all_decks_gihwr(card: &Card) -> f64 {
    card.stats("All Decks").and_then(|s| s.gihwr).unwrap_or(0.0)
}

/// Python: `select_useful_lands(pool, target_colors, metrics=None)`.
pub fn select_useful_lands<S: AsRef<str>>(
    pool: &[Card],
    target_colors: &[S],
    metrics: Option<&dyn SetMetricsSource>,
) -> Vec<Card> {
    let mut useful_lands: Vec<Card> = Vec::new();
    let mut baseline_wr = 54.0;
    if let Some(m) = metrics {
        let (b, _) = m.get_metrics("All Decks", "gihwr");
        if b > 0.0 {
            baseline_wr = b;
        }
    }

    for card in pool {
        let name = card.name_or_empty();
        if constants::BASIC_LANDS.contains(&name)
            || !card.types.iter().any(|t| t == "Land")
            || card.types.iter().any(|t| t == "Basic")
        {
            continue;
        }
        let text = card.rules_text().to_lowercase();
        let lname = name.to_lowercase();
        let is_universal = constants::FIXING_KEYWORDS.iter().any(|p| text.contains(p))
            || constants::FIXING_NAMES.iter().any(|f| lname.contains(f));
        let gihwr = all_decks_gihwr(card);

        if (is_universal
            || (!card.colors.is_empty()
                && card
                    .colors
                    .iter()
                    .all(|c| target_colors.iter().any(|t| t.as_ref() == c)))
            || card.colors.is_empty())
            && (gihwr >= baseline_wr - 2.0 || gihwr == 0.0)
        {
            useful_lands.push(card.clone());
        }
    }

    let mut colorless_lands: Vec<Card> = useful_lands
        .iter()
        .filter(|c| {
            c.colors.is_empty()
                && !constants::FIXING_NAMES
                    .iter()
                    .any(|f| c.name_or_empty().to_lowercase().contains(f))
        })
        .cloned()
        .collect();
    if colorless_lands.len() > 2 {
        colorless_lands.sort_by(|a, b| all_decks_gihwr(b).total_cmp(&all_decks_gihwr(a)));
        for c in &colorless_lands[2..] {
            if let Some(pos) = useful_lands.iter().position(|x| x == c) {
                useful_lands.remove(pos);
            }
        }
    }
    useful_lands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::DeckColorStats;
    use std::collections::BTreeMap;

    const NONE_COLORS: &[&str] = &[];

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn gihwr(wr: f64) -> IndexMap<String, DeckColorStats> {
        let mut m = IndexMap::new();
        m.insert(
            "All Decks".to_string(),
            DeckColorStats {
                gihwr: Some(wr),
                ..Default::default()
            },
        );
        m
    }

    /// tests/test_mana_base.py `_spell`.
    fn spell_t(name: &str, color: &str, cmc: i64, tags: &[&str], text: &str) -> Card {
        Card {
            name: Some(name.into()),
            types: s(&["Creature"]),
            colors: s(&[color]),
            cmc: cmc as f64,
            mana_cost: format!("{{{}}}{{{}}}", cmc - 1, color),
            tags: s(tags),
            oracle_text: Some(text.into()),
            deck_colors: gihwr(56.0),
            ..Card::default()
        }
    }

    /// tests/test_hybrid_mana.py `spell`.
    fn spell(name: &str, cost: &str, colors: &[&str], cmc: f64) -> Card {
        Card {
            name: Some(name.into()),
            mana_cost: cost.into(),
            colors: s(colors),
            cmc,
            types: s(&["Creature"]),
            deck_colors: gihwr(55.0),
            ..Card::default()
        }
    }

    fn with_count(mut c: Card, n: i64) -> Card {
        c.count = Some(n);
        c
    }

    fn name_counts(lands: &[Card]) -> BTreeMap<String, usize> {
        let mut m = BTreeMap::new();
        for l in lands {
            *m.entry(l.name_or_empty().to_string()).or_insert(0) += 1;
        }
        m
    }

    fn stacked_matches_expanded(kind: &str) {
        let (mut spells, colors): (Vec<Card>, Vec<&str>) = if kind == "hybrid" {
            let mut v: Vec<Card> = (0..2)
                .map(|i| spell_t(&format!("Green {i}"), "G", 3, &[], ""))
                .collect();
            v.extend((0..5).map(|i| spell_t(&format!("Red {i}"), "R", 3, &[], "")));
            let mut h = spell_t("Hybrid", "G", 3, &[], "");
            h.mana_cost = "{2}{G/U}".into();
            h.colors = s(&["G", "U"]);
            v.push(with_count(h, 4));
            (v, vec!["G", "U", "R"])
        } else {
            let mut v: Vec<Card> = (0..4)
                .map(|i| with_count(spell_t(&format!("Green {i}"), "G", 3, &[], ""), 2))
                .collect();
            if kind == "color_fallback" {
                for c in &mut v {
                    c.mana_cost = String::new();
                }
            }
            v.extend((0..5).map(|i| spell_t(&format!("Blue {i}"), "U", 3, &[], "")));
            (v, vec!["G", "U"])
        };
        let filler_count = 23 - spells.iter().map(|c| c.count_or_one()).sum::<i64>();
        for i in 0..filler_count {
            spells.push(Card {
                name: Some(format!("Colorless {i}")),
                types: s(&["Artifact"]),
                cmc: 3.0,
                mana_cost: "{3}".into(),
                ..Card::default()
            });
        }
        let expanded: Vec<Card> = spells
            .iter()
            .flat_map(|c| (0..c.count_or_one()).map(move |_| with_count(c.clone(), 1)))
            .collect();
        assert_eq!(expanded.len(), 23);

        let stacked = name_counts(&calculate_dynamic_mana_base(&spells, &[], &colors, 17));
        let exp = name_counts(&calculate_dynamic_mana_base(&expanded, &[], &colors, 17));
        assert_eq!(stacked.values().sum::<usize>(), 17);
        assert_eq!(stacked, exp);
    }

    // test_dynamic_mana_base_stacked_matches_expanded_copies[printed|color_fallback|hybrid]
    #[test]
    fn test_dynamic_mana_base_stacked_matches_expanded_copies_printed() {
        stacked_matches_expanded("printed");
    }
    #[test]
    fn test_dynamic_mana_base_stacked_matches_expanded_copies_color_fallback() {
        stacked_matches_expanded("color_fallback");
    }
    #[test]
    fn test_dynamic_mana_base_stacked_matches_expanded_copies_hybrid() {
        stacked_matches_expanded("hybrid");
    }

    #[test]
    fn test_treasure_spells_do_not_replace_basic_lands() {
        let mut spells: Vec<Card> = (0..12)
            .map(|i| spell_t(&format!("G Bear {i}"), "G", 2, &[], ""))
            .collect();
        spells.extend((0..5).map(|i| spell_t(&format!("U Flyer {i}"), "U", 2, &[], "")));
        spells.extend((0..6).map(|i| {
            spell_t(
                &format!("G Treasure Maker {i}"),
                "G",
                2,
                &["fixing_ramp"],
                "When this enters, create a Treasure token.",
            )
        }));
        let counts = name_counts(&calculate_dynamic_mana_base(&spells, &[], &["G", "U"], 17));
        assert_eq!(counts.values().sum::<usize>(), 17);
        assert!(counts["Island"] >= 4, "{counts:?}");
        assert!(counts["Forest"] >= 8, "{counts:?}");
    }

    #[test]
    fn test_every_pipped_color_gets_a_source() {
        let mut spells: Vec<Card> = (0..10)
            .map(|i| spell_t(&format!("G Bear {i}"), "G", 2, &[], ""))
            .collect();
        spells.extend((0..4).map(|i| spell_t(&format!("U Card {i}"), "U", 3, &[], "")));
        spells.extend((0..3).map(|i| spell_t(&format!("B Card {i}"), "B", 4, &[], "")));
        spells.push(spell_t("W Card", "W", 2, &[], ""));
        spells.push(spell_t("R Card", "R", 2, &[], ""));
        spells.extend((0..5).map(|i| {
            spell_t(
                &format!("Fixer {i}"),
                "G",
                2,
                &["fixing_ramp"],
                "Create a Treasure token.",
            )
        }));
        let basics = calculate_dynamic_mana_base(&spells, &[], &["W", "U", "B", "R", "G"], 17);
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for l in &basics {
            *counts.entry(l.colors[0].clone()).or_insert(0) += 1;
        }
        assert_eq!(counts.values().sum::<usize>(), 17);
        for c in ["W", "U", "B", "R", "G"] {
            assert!(counts.get(c).copied().unwrap_or(0) >= 1, "{c}: {counts:?}");
        }
    }

    // tests/test_hybrid_mana.py
    #[test]
    fn test_two_brid_does_not_force_an_off_color_basic() {
        let mut spells: Vec<Card> = vec![spell("Green", "{2}{G}", &["G"], 3.0); 15];
        spells.extend(vec![spell("Optional blue", "{2/U}", &["U"], 2.0); 8]);
        let lands = calculate_dynamic_mana_base(&spells, &[], &["G"], 17);
        assert_eq!(
            name_counts(&lands),
            BTreeMap::from([("Forest".to_string(), 17)])
        );
    }

    #[test]
    fn test_hybrid_only_color_cover_is_order_independent() {
        let a = spell("A", "{W/U}", &["W", "U"], 1.0);
        let b = spell("B", "{U/B}", &["U", "B"], 1.0);
        assert_eq!(get_strict_colors(&[a.clone(), b.clone()]), ["U"]);
        assert_eq!(get_strict_colors(&[b, a]), ["U"]);
    }

    #[test]
    fn test_hybrid_helpers_do_not_change_card_colors() {
        let card = spell("Hybrid", "{G/U}", &["G", "U"], 1.0);
        assert!(is_castable(&card, &["G"], true));
        assert_eq!(
            mana_color_demand(std::slice::from_ref(&card), &["G"])[&'U'],
            0
        );
        assert_eq!(card.colors, ["G", "U"]);
    }

    #[test]
    fn test_optional_symbols_still_ask_for_sources_of_a_deck_color() {
        for cost in ["{U/P}", "{2/U}"] {
            let mut spells = vec![spell("White", "{2}{W}", &["W"], 3.0); 12];
            spells.extend(vec![spell("Blue", cost, &["U"], 2.0); 10]);
            assert_eq!(mana_color_demand(&spells, &["W", "U"])[&'U'], 10);
            let lands = name_counts(&calculate_dynamic_mana_base(&spells, &[], &["W", "U"], 17));
            assert!(lands["Island"] > 0 && lands["Plains"] > 0, "{lands:?}");
        }
    }

    // Edge cases without Python coverage.
    #[test]
    fn forced_count_zero_or_negative_is_empty() {
        assert!(calculate_dynamic_mana_base(&[], &[], NONE_COLORS, 0).is_empty());
        assert!(calculate_dynamic_mana_base(&[], &[], NONE_COLORS, -3).is_empty());
    }

    #[test]
    fn empty_pool_falls_back_to_declared_colors() {
        let lands = calculate_dynamic_mana_base(&[], &[], &["R"], 17);
        assert_eq!(
            name_counts(&lands),
            BTreeMap::from([("Mountain".to_string(), 17)])
        );
        // No colors at all: five-color fallback still yields exactly 17 lands.
        assert_eq!(
            calculate_dynamic_mana_base(&[], &[], NONE_COLORS, 17).len(),
            17
        );
    }

    #[test]
    fn dual_land_counts_as_source_for_both_colors() {
        let mut dual = Card::named("WB Dual");
        dual.types = s(&["Land"]);
        dual.colors = s(&["W", "B"]);
        let a = ManaSourceAnalyzer::new(&[with_count(dual, 2)]);
        assert_eq!(a.sources["W"], 2);
        assert_eq!(a.sources["B"], 2);
        assert_eq!(a.total_fixing_cards, 2);
    }

    #[test]
    fn analyzer_separates_land_and_spell_any_color_sources() {
        let mut shores = Card::named("Unknown Shores");
        shores.types = s(&["Land"]);
        shores.oracle_text = Some("{T}: Add one mana of any color.".into());
        let mut maker = Card::named("Maker");
        maker.colors = s(&["G"]);
        maker.tags = s(&["fixing_ramp"]);
        maker.oracle_text = Some("Create a Treasure token.".into());
        let a = ManaSourceAnalyzer::new(&[shores, maker]);
        assert_eq!(a.any_color_land_sources, 1);
        assert_eq!(a.any_color_spell_sources, 1);
        assert_eq!(a.any_color_sources(), 2);
        assert_eq!(a.any_color_enabler_pips["G"], 1);
    }

    #[test]
    fn fixing_ramp_dork_with_specific_color_adds_to_that_color() {
        let mut dork = Card::named("Elf");
        dork.colors = s(&["G"]);
        dork.tags = s(&["fixing_ramp"]);
        dork.oracle_text = Some("{T}: Add {G}.".into());
        let a = ManaSourceAnalyzer::new(&[dork]);
        assert_eq!(a.sources["G"], 1);
        assert_eq!(a.any_color_spell_sources, 0);
    }

    #[test]
    fn landcycling_counts_for_its_color() {
        let mut c = Card::named("Cycler");
        c.oracle_text = Some("Plainscycling {2}".into());
        let fixing = count_fixing(&[c]);
        assert_eq!(fixing["W"], 1);
        assert_eq!(fixing["U"], 0);
    }

    #[test]
    fn create_basic_lands_names() {
        assert!(create_basic_lands("W", 0).is_empty());
        let lands = create_basic_lands("B", 2);
        assert_eq!(lands.len(), 2);
        assert_eq!(lands[0].name_or_empty(), "Swamp");
        assert_eq!(lands[0].types, ["Land", "Basic"]);
        assert_eq!(create_basic_lands("X", 1)[0].name_or_empty(), "Wastes");
    }

    #[test]
    fn is_castable_modes() {
        let colorless = Card::named("Rock");
        assert!(is_castable(&colorless, NONE_COLORS, true));
        let gold = spell("Gold", "{G}{U}", &["G", "U"], 2.0);
        assert!(!is_castable(&gold, &["G"], true));
        assert!(is_castable(&gold, &["G"], false));
        assert!(!is_castable(&gold, &["W"], false));
    }

    struct Metrics(f64);
    impl SetMetricsSource for Metrics {
        fn get_metrics(&self, _: &str, _: &str) -> (f64, f64) {
            (self.0, 3.0)
        }
        fn get_sample_count(&self, _: &str, _: &str) -> i64 {
            0
        }
    }

    fn land(name: &str, colors: &[&str], wr: f64) -> Card {
        Card {
            name: Some(name.into()),
            types: s(&["Land"]),
            colors: s(colors),
            deck_colors: gihwr(wr),
            ..Card::default()
        }
    }

    #[test]
    fn select_useful_lands_filters_and_caps_colorless() {
        let pool = vec![
            land("Island", &["U"], 0.0),
            land("On Color", &["W", "U"], 55.0),
            land("Off Color", &["R"], 55.0),
            land("Weak", &["W"], 40.0),
            land("Colorless A", &[], 56.0),
            land("Colorless B", &[], 58.0),
            land("Colorless C", &[], 57.0),
            land("Unrated", &["W"], 0.0),
        ];
        let m = Metrics(55.0);
        let got = select_useful_lands(&pool, &["W", "U"], Some(&m));
        let names: Vec<&str> = got.iter().map(|c| c.name_or_empty()).collect();
        assert_eq!(names, ["On Color", "Colorless B", "Colorless C", "Unrated"]);
        // Without metrics the baseline is 54.0, so "Weak" still fails.
        let got = select_useful_lands(&pool, &["W", "U"], None);
        assert!(got.iter().all(|c| c.name_or_empty() != "Weak"));
    }
}
