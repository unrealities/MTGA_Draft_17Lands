//! Port of `src/mana_cost.py`.
//!
//! Which colors a mana cost asks for, separate from a card's rules colors.
//!
//! Each symbol is a set of payment options: `{G/U}` is one symbol that G or U
//! can pay, while `{G}{U}` is two. A symbol that generic mana (`{2/U}`) or life
//! (`{U/P}`) can also pay is optional. It never makes a deck need its color, but
//! in a deck that already plays that color it still asks for sources of it.
//!
//! These helpers decide color feasibility and land demand. They do not check
//! that a deck has enough sources to cast a card on a given turn.
//!
//! Deviations from Python:
//! - `mana_symbols` is not memoized (`lru_cache`); callers can cache if needed.
//! - "Digit" checks use ASCII digits (Python's `str.isdigit` also accepts other
//!   Unicode digits, which never occur in mana costs).
//! - [`assign_mana_colors`] where Python would raise `ValueError` (a card
//!   with no printed cost whose `colors` holds an empty string, so no color set
//!   can cover it) falls back to the preferred colors instead of failing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::card::Card;

/// Python: `COLORS = "WUBRG"`.
pub const COLORS: &str = "WUBRG";

/// A set of colors, one per payment option of a symbol.
pub type ColorOptions = BTreeSet<char>;

static SYMBOL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{(.*?)\}").unwrap());

/// Front-face symbols, each an order-independent set of options.
///
/// Options are the upper-cased `/`-separated parts: `{2/u}` gives `{"2", "U"}`.
pub fn mana_symbols(cost: &str) -> Vec<BTreeSet<String>> {
    let front = cost.split("//").next().unwrap_or("");
    SYMBOL_RE
        .captures_iter(front)
        .map(|c| c[1].to_uppercase().split('/').map(str::to_owned).collect())
        .collect()
}

fn is_digits(option: &str) -> bool {
    !option.is_empty() && option.chars().all(|c| c.is_ascii_digit())
}

/// (color options, optional) for each symbol that a color can pay.
fn colored_symbols(card: &Card) -> Vec<(ColorOptions, bool)> {
    if card.mana_cost.is_empty() {
        // No printed cost: assume one solid pip of each listed color.
        return card
            .colors
            .iter()
            .filter(|c| COLORS.contains(c.as_str()))
            .map(|c| (c.chars().collect(), false))
            .collect();
    }
    mana_symbols(&card.mana_cost)
        .into_iter()
        .filter_map(|symbol| {
            let options: ColorOptions = symbol
                .iter()
                .filter_map(|o| {
                    let mut chars = o.chars();
                    let c = chars.next()?;
                    (chars.next().is_none() && COLORS.contains(c)).then_some(c)
                })
                .collect();
            if options.is_empty() {
                return None;
            }
            let optional = symbol.iter().any(|o| is_digits(o) || o == "P");
            Some((options, optional))
        })
        .collect()
}

/// Symbols that some color must pay: AND across symbols, OR within one.
pub fn color_requirements(card: &Card) -> Vec<ColorOptions> {
    colored_symbols(card)
        .into_iter()
        .filter(|(_, optional)| !optional)
        .map(|(options, _)| options)
        .collect()
}

/// The requirements that none of `colors` can pay. Entries of `colors` that are
/// not a single character are ignored.
pub fn off_color_requirements<S: AsRef<str>>(card: &Card, colors: &[S]) -> Vec<ColorOptions> {
    let colors = single_chars(colors);
    color_requirements(card)
        .into_iter()
        .filter(|options| options.is_disjoint(&colors))
        .collect()
}

/// The single-character entries of `colors` that are one of WUBRG.
fn single_chars<S: AsRef<str>>(colors: &[S]) -> BTreeSet<char> {
    colors
        .iter()
        .filter_map(|s| {
            let mut chars = s.as_ref().chars();
            let c = chars.next()?;
            chars.next().is_none().then_some(c)
        })
        .collect()
}

/// All size-`n` combinations of `0..len` in lexicographic order
/// (Python: `itertools.combinations`).
fn combinations(len: usize, n: usize) -> Vec<Vec<usize>> {
    fn go(start: usize, len: usize, n: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == n {
            out.push(cur.clone());
            return;
        }
        for i in start..len {
            cur.push(i);
            go(i + 1, len, n, cur, out);
            cur.pop();
        }
    }
    let mut out = Vec::new();
    go(0, len, n, &mut Vec::new(), &mut out);
    out
}

fn color_chars() -> Vec<char> {
    COLORS.chars().collect()
}

/// The color that pays each colored symbol, per card, in one deck plan.
///
/// Solid pips fix their colors. Hybrid symbols that those don't cover get the
/// fewest colors outside the preferred ones, then the fewest colors; all 32
/// subsets of WUBRG are checked so the result does not depend on card order.
/// Each symbol is paid with a preferred color when it can be, then with the
/// color that has the most solid pips. Optional symbols count only when the
/// plan already has one of their colors.
pub fn assign_mana_colors<S: AsRef<str>>(cards: &[Card], preferred_colors: &[S]) -> Vec<Vec<char>> {
    let symbols: Vec<_> = cards.iter().map(colored_symbols).collect();
    let required: Vec<&ColorOptions> = symbols
        .iter()
        .flatten()
        .filter(|(_, optional)| !optional)
        .map(|(options, _)| options)
        .collect();
    let preferred: BTreeSet<char> = single_chars(preferred_colors)
        .into_iter()
        .filter(|c| COLORS.contains(*c))
        .collect();
    let solid: BTreeSet<char> = required
        .iter()
        .filter(|options| options.len() == 1)
        .flat_map(|options| options.iter().copied())
        .collect();

    let all = color_chars();
    // Subsets come in size order, then WUBRG order, so min_by_key (which keeps
    // the first minimum) breaks ties consistently.
    let plan_core: BTreeSet<char> = (0..=all.len())
        .flat_map(|n| combinations(all.len(), n))
        .map(|idx| idx.iter().map(|&i| all[i]).collect::<BTreeSet<char>>())
        .filter(|subset| solid.is_subset(subset) && required.iter().all(|o| !o.is_disjoint(subset)))
        .min_by_key(|s| (s.difference(&preferred).count(), s.len()))
        .unwrap_or_default();
    let plan: BTreeSet<char> = plan_core.union(&preferred).copied().collect();

    let mut solid_pips: BTreeMap<char, i64> = all.iter().map(|&c| (c, 0)).collect();
    for (card, syms) in cards.iter().zip(&symbols) {
        for (options, optional) in syms {
            if options.len() == 1 && !optional {
                let color = *options.iter().next().unwrap();
                *solid_pips.get_mut(&color).unwrap() += card.count_or_one();
            }
        }
    }

    let pay = |options: &ColorOptions| -> Option<char> {
        options.intersection(&plan).copied().max_by_key(|c| {
            (
                preferred.contains(c),
                solid_pips[c],
                -(COLORS.find(*c).unwrap() as i64),
            )
        })
    };

    symbols
        .iter()
        .map(|syms| {
            syms.iter()
                .filter(|(options, optional)| !optional || !options.is_disjoint(&plan))
                .filter_map(|(options, _)| pay(options))
                .collect()
        })
        .collect()
}

/// Colored pips per color, counting copies, under [`assign_mana_colors`].
/// The map always has all five colors.
pub fn mana_color_demand<S: AsRef<str>>(
    cards: &[Card],
    preferred_colors: &[S],
) -> BTreeMap<char, i64> {
    let mut pips: BTreeMap<char, i64> = COLORS.chars().map(|c| (c, 0)).collect();
    for (card, assigned) in cards
        .iter()
        .zip(assign_mana_colors(cards, preferred_colors))
    {
        for color in assigned {
            *pips.get_mut(&color).unwrap() += card.count_or_one();
        }
    }
    pips
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: &[&str] = &[];

    fn spell(name: &str, cost: &str, colors: &[&str], cmc: f64) -> Card {
        Card {
            name: Some(name.into()),
            mana_cost: cost.into(),
            colors: colors.iter().map(|c| c.to_string()).collect(),
            cmc,
            types: vec!["Creature".into()],
            ..Card::default()
        }
    }

    fn with_count(mut card: Card, count: i64) -> Card {
        card.count = Some(count);
        card
    }

    fn set(chars: &str) -> ColorOptions {
        chars.chars().collect()
    }

    fn demand(w: i64, u: i64, b: i64, r: i64, g: i64) -> BTreeMap<char, i64> {
        BTreeMap::from([('W', w), ('U', u), ('B', b), ('R', r), ('G', g)])
    }

    #[test]
    fn symbols_are_option_sets_of_the_front_face() {
        let strs = |v: &[&str]| -> BTreeSet<String> { v.iter().map(|s| s.to_string()).collect() };
        assert_eq!(
            mana_symbols("{2}{g/u}{U/P}"),
            vec![strs(&["2"]), strs(&["G", "U"]), strs(&["U", "P"])]
        );
        assert_eq!(
            mana_symbols("{1}{R} // {2}{B}"),
            vec![strs(&["1"]), strs(&["R"])]
        );
        assert_eq!(mana_symbols("{U/G}"), mana_symbols("{G/U}"));
        assert!(mana_symbols("").is_empty());
        assert_eq!(mana_symbols("{X}{X}{R}").len(), 3);
    }

    #[test]
    fn requirements_skip_optional_and_non_colored_symbols() {
        let card = spell("C", "{X}{2}{G/U}{W/P}{2/B}{R}", &[], 3.0);
        assert_eq!(color_requirements(&card), vec![set("GU"), set("R")]);
        assert_eq!(
            off_color_requirements(&card, &["G", "R"]),
            Vec::<ColorOptions>::new()
        );
        assert_eq!(off_color_requirements(&card, &["U"]), vec![set("R")]);
    }

    #[test]
    fn costless_card_assumes_one_pip_per_color() {
        let card = spell("No cost", "", &["U", "R"], 0.0);
        assert_eq!(color_requirements(&card), vec![set("U"), set("R")]);
        assert_eq!(mana_color_demand(&[card], NONE), demand(0, 1, 0, 1, 0));
    }

    // tests/test_hybrid_mana.py::test_hybrid_helpers_do_not_change_card_colors
    #[test]
    fn hybrid_helpers_do_not_change_card_colors() {
        let card = spell("Hybrid", "{G/U}", &["G", "U"], 1.0);
        assert_eq!(
            mana_color_demand(std::slice::from_ref(&card), &["G"])[&'U'],
            0
        );
        assert_eq!(card.colors, ["G", "U"]);
    }

    // tests/test_hybrid_mana.py::test_hybrid_demand_is_invariant_to_stacking_and_order
    #[test]
    fn hybrid_demand_is_invariant_to_stacking_and_order() {
        let a = spell("A", "{W/U}", &["W", "U"], 1.0);
        let b = spell("B", "{U/B}", &["U", "B"], 1.0);
        let stacked = mana_color_demand(&[with_count(a.clone(), 4), b.clone()], NONE);
        let flat = mana_color_demand(
            &[b.clone(), a.clone(), a.clone(), a.clone(), a.clone()],
            NONE,
        );
        assert_eq!(stacked, flat);
        assert_eq!(mana_color_demand(&[a, b], NONE), demand(0, 2, 0, 0, 0));
    }

    // tests/test_hybrid_mana.py::test_hybrid_is_paid_with_a_deck_color_before_a_splash_color
    #[test]
    fn hybrid_is_paid_with_a_deck_color_before_a_splash_color() {
        // More solid red pips than blue must not pull {U/R} onto the splash.
        let blue = spell("Blue", "{U}{U}{U}", &["U"], 3.0);
        let splash = with_count(spell("Splash", "{R}{R}", &["R"], 3.0), 2);
        let hybrid = spell("Hybrid", "{U/R}", &["U", "R"], 1.0);
        let assigned = assign_mana_colors(&[blue, splash, hybrid], &["W", "U"]);
        assert_eq!(assigned[2], vec!['U']);
    }

    // tests/test_hybrid_mana.py::test_optional_symbols_still_ask_for_sources_of_a_deck_color
    #[test]
    fn optional_symbols_still_ask_for_sources_of_a_deck_color() {
        for cost in ["{U/P}", "{2/U}"] {
            let mut spells = vec![spell("White", "{2}{W}", &["W"], 3.0); 12];
            spells.extend(vec![spell("Blue", cost, &["U"], 2.0); 10]);
            assert_eq!(mana_color_demand(&spells, &["W", "U"])[&'U'], 10, "{cost}");
        }
    }

    // tests/test_hybrid_mana.py::test_two_brid_does_not_force_an_off_color_basic
    // (the land-count half lives with the mana_base port)
    #[test]
    fn optional_symbols_never_make_a_deck_need_their_color() {
        let mut spells = vec![spell("Green", "{2}{G}", &["G"], 3.0); 15];
        spells.extend(vec![spell("Optional blue", "{2/U}", &["U"], 2.0); 8]);
        assert_eq!(mana_color_demand(&spells, &["G"]), demand(0, 0, 0, 0, 15));
    }

    #[test]
    fn hybrid_only_color_cover_prefers_the_shared_color() {
        let a = spell("A", "{W/U}", &["W", "U"], 1.0);
        let b = spell("B", "{U/B}", &["U", "B"], 1.0);
        for cards in [[a.clone(), b.clone()], [b, a]] {
            assert_eq!(assign_mana_colors(&cards, NONE).concat(), vec!['U', 'U']);
        }
    }

    #[test]
    fn preferred_colors_join_the_plan_and_win_ties() {
        let hybrid = spell("H", "{W/B}", &["W", "B"], 1.0);
        assert_eq!(
            assign_mana_colors(std::slice::from_ref(&hybrid), &["B"]),
            vec![vec!['B']]
        );
        // No preference: fewest colors, WUBRG order breaks the tie.
        assert_eq!(assign_mana_colors(&[hybrid], NONE), vec![vec!['W']]);
    }

    #[test]
    fn empty_card_list_and_empty_color_string() {
        assert!(assign_mana_colors(&[], NONE).is_empty());
        let weird = spell("Weird", "", &[""], 0.0);
        assert_eq!(color_requirements(&weird), vec![ColorOptions::new()]);
        // Python raises here; we fall back to the preferred colors.
        assert_eq!(
            assign_mana_colors(&[weird], &["G"]),
            vec![Vec::<char>::new()]
        );
    }
}
