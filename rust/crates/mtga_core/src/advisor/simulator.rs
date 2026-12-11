//! Port of `src/advisor/simulator.py`: approximate early-turn deck castability
//! with lands and non-land mana sources (Monte Carlo).
//!
//! Known limitation (as in Python): mana available only via a separately cast
//! prepared spell, such as Konstrari Improviser's ability, is not modeled.
//!
//! Deviations from Python:
//! - The shuffle uses a small built-in seedable PRNG (xoshiro256** seeded with
//!   splitmix64), not numpy's Mersenne Twister, so a given seed gives
//!   statistically equivalent but not identical counts. Results are still
//!   deterministic per seed and independent of card order (canonical sorting).
//! - `simulate_deck` has no default arguments: pass `DEFAULT_ITERATIONS` and
//!   `0` for Python's `iterations=10000, seed=0`.
//! - `simulate_deck` returns a [`SimulationResult`] struct instead of a dict;
//!   field names match the dict keys.
//! - `parse_mana_cost` takes `&str` (Python `None` is the empty string).
//! - "Digit" checks use ASCII digits.

use std::sync::LazyLock;

use regex::Regex;

use crate::card::Card;

/// Mana bitmask mapping.
pub const COLOR_BITS: [(char, i32); 5] = [('W', 1), ('U', 2), ('B', 4), ('R', 8), ('G', 16)];
pub const ANY_COLOR: i32 = 31;

/// A deck needs at least DECK_SIZE cards; a larger one is simulated whole.
pub const DECK_SIZE: usize = 40;
/// Colored pips tracked per card (more only occurs on 8+ drops).
pub const MAX_PIPS: usize = 8;
/// Lands + ramp seen by turn 4 is at most 7 + 3 = 10.
pub const MAX_SOURCES: usize = 16;
/// Python's default `iterations`.
pub const DEFAULT_ITERATIONS: usize = 10000;

static PIP_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{(.*?)\}").unwrap());
static ABILITY_SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.\n]").unwrap());
static ABILITY_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.*?):\s*add\b(.*)").unwrap());
static OPTION_SPLIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r",\s*(?:or\s+)?|\s+or\s+").unwrap());
static MANA_WORD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\w+) mana\b").unwrap());
static ANY_COLOR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bany (?:one |combination of )?colors?\b").unwrap());
static ADD_CLAUSE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\badd\b([^.;\n]*)").unwrap());

fn color_bit(c: &str) -> i32 {
    let mut chars = c.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => COLOR_BITS
            .iter()
            .find(|(k, _)| *k == ch)
            .map_or(0, |(_, b)| *b),
        _ => 0,
    }
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

fn parse_int(s: &str) -> i64 {
    s.parse().unwrap_or(i64::MAX / 4)
}

/// Per-card arrays (one entry per physical card, copies expanded).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeckArrays {
    pub is_land: Vec<bool>,
    /// Non-land mana sources (rocks, dorks, treasure).
    pub is_ramp: Vec<bool>,
    /// Mana filters: fix colors, add no mana.
    pub is_filter: Vec<bool>,
    pub is_removal: Vec<bool>,
    /// Printed mana value used for castability.
    pub costs: Vec<i32>,
    /// Color mask produced by lands/ramp/filters.
    pub mana_produced: Vec<i32>,
    /// Colored pips, each a mask of options.
    pub pips: Vec<[i32; MAX_PIPS]>,
    pub pip_count: Vec<i32>,
    /// Generic portion of the cost.
    pub generic: Vec<i32>,
}

impl DeckArrays {
    pub fn len(&self) -> usize {
        self.is_land.len()
    }

    pub fn is_empty(&self) -> bool {
        self.is_land.is_empty()
    }

    fn reordered(&self, order: &[usize]) -> DeckArrays {
        DeckArrays {
            is_land: order.iter().map(|&i| self.is_land[i]).collect(),
            is_ramp: order.iter().map(|&i| self.is_ramp[i]).collect(),
            is_filter: order.iter().map(|&i| self.is_filter[i]).collect(),
            is_removal: order.iter().map(|&i| self.is_removal[i]).collect(),
            costs: order.iter().map(|&i| self.costs[i]).collect(),
            mana_produced: order.iter().map(|&i| self.mana_produced[i]).collect(),
            pips: order.iter().map(|&i| self.pips[i]).collect(),
            pip_count: order.iter().map(|&i| self.pip_count[i]).collect(),
            generic: order.iter().map(|&i| self.generic[i]).collect(),
        }
    }
}

/// Splits a printed mana cost into `(colored_pips, generic)`.
///
/// `colored_pips` is a list of bitmasks; each pip may be paid by any color in
/// its mask (`{G/U}` -> G|U, `{G/P}` -> G). Numbers add to generic, `{2/W}`
/// counts as 2 generic, `{C}` and `{S}` count as generic and `{X}` counts as 0,
/// so the total always matches the printed mana value. Only the front face of
/// split / modal costs is used. A card without a mana cost string falls back to
/// `fallback_cmc` generic mana.
pub fn parse_mana_cost(mana_cost: &str, fallback_cmc: f64) -> (Vec<i32>, i64) {
    let cost = mana_cost.split("//").next().unwrap_or("");
    let symbols: Vec<&str> = PIP_PATTERN
        .captures_iter(cost)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    if symbols.is_empty() {
        let n = if fallback_cmc.is_finite() {
            fallback_cmc as i64
        } else {
            0
        };
        return (Vec::new(), n.max(0));
    }

    let mut colored = Vec::new();
    let mut generic: i64 = 0;
    for sym in symbols {
        let sym = sym.to_uppercase();
        if is_digits(&sym) {
            generic += parse_int(&sym);
            continue;
        }
        // Monocolored hybrid {2/W}: count it at its mana value (2 generic).
        if let Some(d) = sym.split('/').find(|o| is_digits(o)) {
            generic += parse_int(d);
            continue;
        }
        let mask = sym.split('/').fold(0, |m, o| m | color_bit(o));
        if mask != 0 {
            colored.push(mask);
        } else if sym == "C" || sym == "S" {
            generic += 1;
        }
        // X, Y, Z and unknown symbols contribute nothing to the mana value.
    }
    (colored, generic)
}

fn mana_word(word: &str) -> i64 {
    match word {
        "one" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        _ => 1,
    }
}

/// Compares the mana each "cost: Add ..." ability spends with the mana it
/// makes. Returns `(net_gain, filter)`: whether any ability makes more mana
/// than it costs (Sol Ring, Signets, "{T}: Add {G}"), and whether any ability
/// costs mana and makes no more than it costs (Prophetic Prism's
/// "{1}, {T}: Add one mana of any color"). `text` must be lowercase.
fn mana_ability_balance(text: &str) -> (bool, bool) {
    let mut net_gain = false;
    let mut has_filter = false;
    for ability in ABILITY_SPLIT.split(text) {
        let Some(m) = ABILITY_RE.captures(ability) else {
            continue;
        };
        let cost = m.get(1).unwrap().as_str();
        let output = m.get(2).unwrap().as_str();

        let mut paid: i64 = 0;
        for c in PIP_PATTERN.captures_iter(cost) {
            let sym = c.get(1).unwrap().as_str();
            if is_digits(sym) {
                paid += parse_int(sym);
            // Energy is a counter cost, not mana spent on activation.
            } else if !matches!(sym, "t" | "q" | "x" | "e") {
                paid += 1;
            }
        }

        // "Add {R} or {G}" makes one mana; take the largest alternative.
        let mut made = OPTION_SPLIT
            .split(output)
            .map(|o| PIP_PATTERN.find_iter(o).count() as i64)
            .max()
            .unwrap_or(0);
        if made == 0 {
            made = MANA_WORD_RE
                .captures(output)
                .map_or(1, |w| mana_word(w.get(1).unwrap().as_str()));
        }

        if made > paid {
            net_gain = true;
        } else if paid != 0 {
            has_filter = true;
        }
    }
    (net_gain, has_filter)
}

/// Converts the deck from cards to flat arrays. `None` for fewer than
/// [`DECK_SIZE`] cards.
pub fn parse_deck_to_arrays(deck_list: &[Card]) -> Option<DeckArrays> {
    let mut flat_deck: Vec<&Card> = Vec::new();
    for c in deck_list {
        for _ in 0..c.count_or_one().max(0) {
            flat_deck.push(c);
        }
    }
    if flat_deck.len() < DECK_SIZE {
        return None;
    }

    let n = flat_deck.len();
    let mut a = DeckArrays {
        is_land: vec![false; n],
        is_ramp: vec![false; n],
        is_filter: vec![false; n],
        is_removal: vec![false; n],
        costs: vec![0; n],
        mana_produced: vec![0; n],
        pips: vec![[0; MAX_PIPS]; n],
        pip_count: vec![0; n],
        generic: vec![0; n],
    };

    for (i, c) in flat_deck.iter().enumerate() {
        let text = c.rules_text().to_lowercase();
        let any_color = ANY_COLOR_RE.is_match(&text);
        let has_tag = |t: &str| c.tags.iter().any(|x| x == t);

        let is_land = c.types.iter().any(|t| t == "Land");
        a.is_land[i] = is_land;
        // Mana filters (Prophetic Prism, Chromatic Star) only convert mana:
        // they fix colors but add no source. A card with any net-gain mana
        // ability or a treasure ability stays ramp.
        let (net_gain, filters) = mana_ability_balance(&text);
        let is_filter = filters && !net_gain && !text.contains("treasure") && !is_land;
        a.is_filter[i] = is_filter;
        let is_ramp = (has_tag("fixing_ramp") || any_color || text.contains("treasure"))
            && !is_land
            && !is_filter;
        a.is_ramp[i] = is_ramp;
        a.is_removal[i] = has_tag("removal");

        if is_land || is_ramp || is_filter {
            if any_color || text.contains("treasure") {
                a.mana_produced[i] = ANY_COLOR;
            } else {
                // Read production clauses, excluding symbols in activation costs.
                let mut symbols: Vec<String> = Vec::new();
                for clause in ADD_CLAUSE_RE.captures_iter(&text) {
                    for s in PIP_PATTERN.captures_iter(clause.get(1).unwrap().as_str()) {
                        symbols.push(s.get(1).unwrap().as_str().to_string());
                    }
                }
                let mut mask = 0;
                if !symbols.is_empty() {
                    for symbol in &symbols {
                        for color in symbol.to_uppercase().split('/') {
                            mask |= color_bit(color);
                        }
                    }
                } else {
                    for color in &c.colors {
                        mask |= color_bit(color);
                    }
                }
                a.mana_produced[i] = mask;
            }
        }

        // Printed cost (castability deliberately ignores cycling / alt costs).
        if !is_land {
            let (colored, gen_) = parse_mana_cost(&c.mana_cost, c.cmc);
            let total = colored.len() as i64 + gen_;
            // Pips beyond MAX_PIPS (8+ colored pips) are treated as generic.
            let kept = colored.len().min(MAX_PIPS);
            for (p, mask) in colored.iter().take(MAX_PIPS).enumerate() {
                a.pips[i][p] = *mask;
            }
            a.pip_count[i] = kept as i32;
            a.generic[i] = (total - kept as i64).min(100) as i32;
            a.costs[i] = total.min(100) as i32;
        }
    }
    Some(a)
}

/// Scratch buffers for the kernel.
#[derive(Debug, Clone, Default)]
pub struct Scratch {
    pub src_masks: [i32; MAX_SOURCES],
    pub land_masks: [i32; MAX_SOURCES],
    pub cover: [i32; 32],
}

/// `cover[u]` = number of sources able to produce at least one color in `u`.
fn fill_cover(src_masks: &[i32], n_src: usize, cover: &mut [i32; 32]) {
    cover.fill(0);
    for &m in &src_masks[..n_src] {
        for (u, slot) in cover.iter_mut().enumerate().skip(1) {
            if m & (u as i32) != 0 {
                *slot += 1;
            }
        }
    }
}

/// True if the card's cost can be paid by `n_src` distinct mana sources.
///
/// Every pip needs its own source. The colored pips must be matched to
/// distinct sources that can make one of their colors; by Hall's theorem that
/// is possible iff every subset S of pips is covered by at least |S| sources
/// that produce a color in the union of S's masks. Generic pips then take any
/// of the remaining sources.
fn can_pay(card: usize, arrays: &DeckArrays, n_src: i64, cover: &[i32; 32]) -> bool {
    let k = arrays.pip_count[card] as usize;
    if k as i64 + arrays.generic[card] as i64 > n_src {
        return false;
    }
    for subset in 1usize..(1 << k) {
        let mut union = 0;
        let mut size = 0;
        for p in 0..k {
            if subset & (1 << p) != 0 {
                union |= arrays.pips[card][p];
                size += 1;
            }
        }
        if cover[union as usize] < size {
            return false;
        }
    }
    true
}

/// Fills `scratch.src_masks` with the mana sources available on `turn`, where
/// `seen` cards (from `deck_indices[start]`) have been drawn. Returns
/// `(mask count, usable source count)`. All drawn land masks are retained for
/// Hall's color matching, so the player can choose the best subset to play;
/// usable lands are capped at `turn` (one land drop per turn, on the play).
///
/// Ramp must be in hand on the previous turn and individually payable from
/// that turn's land colors. Ramp cards share a scalar mana budget capped at
/// `turn - 1`, spent greedily in deck order. Casting ramp is not charged
/// against the current turn's mana.
///
/// Filters are deployed the same way but add only a color option, not a
/// source: their mask joins Hall's matching while the usable count stays the
/// same.
fn collect_sources(
    deck_indices: &[usize],
    start: usize,
    seen: usize,
    turn: i64,
    arrays: &DeckArrays,
    scratch: &mut Scratch,
) -> (usize, i64) {
    let mut n = 0;
    for &idx in &deck_indices[start..start + seen] {
        if arrays.is_land[idx] && n < MAX_SOURCES {
            scratch.src_masks[n] = arrays.mana_produced[idx];
            n += 1;
        }
    }

    let mut usable = (n as i64).min(turn);
    if turn < 2 {
        return (n, usable);
    }

    let prev_seen = seen - 1;
    let mut n_prev = 0;
    for &idx in &deck_indices[start..start + prev_seen] {
        if arrays.is_land[idx] && n_prev < MAX_SOURCES {
            scratch.land_masks[n_prev] = arrays.mana_produced[idx];
            n_prev += 1;
        }
    }

    let mut remaining = (n_prev as i64).min(turn - 1);
    let mut has_cover = false;
    for &idx in &deck_indices[start..start + prev_seen] {
        if (arrays.is_ramp[idx] || arrays.is_filter[idx])
            && (arrays.costs[idx] as i64) < turn
            && n < MAX_SOURCES
        {
            if !has_cover {
                fill_cover(&scratch.land_masks, n_prev, &mut scratch.cover);
                has_cover = true;
            }
            if can_pay(idx, arrays, remaining, &scratch.cover) {
                scratch.src_masks[n] = arrays.mana_produced[idx];
                n += 1;
                if arrays.is_ramp[idx] {
                    usable += 1;
                }
                remaining -= arrays.costs[idx] as i64;
            }
        }
    }
    (n, usable)
}

/// Returns `(has_drop, castable)`: whether a non-land card with mana value
/// `turn` is in hand, and whether at least one such card can be cast on `turn`
/// from the mana sources available then.
pub fn castable_on_turn(
    deck_indices: &[usize],
    start: usize,
    seen: usize,
    turn: i64,
    arrays: &DeckArrays,
    scratch: &mut Scratch,
) -> (bool, bool) {
    let hand = &deck_indices[start..start + seen];
    let is_drop = |idx: usize| !arrays.is_land[idx] && arrays.costs[idx] as i64 == turn;
    if !hand.iter().any(|&i| is_drop(i)) {
        return (false, false);
    }

    let (n_masks, n_src) = collect_sources(deck_indices, start, seen, turn, arrays, scratch);
    if n_src < turn {
        return (true, false);
    }

    fill_cover(&scratch.src_masks, n_masks, &mut scratch.cover);
    for &idx in hand {
        if is_drop(idx) && can_pay(idx, arrays, n_src, &scratch.cover) {
            return (true, true);
        }
    }
    (true, false)
}

/// Small seedable PRNG (xoshiro256** seeded through splitmix64).
#[derive(Debug, Clone)]
pub struct Rng {
    s: [u64; 4],
}

impl Rng {
    pub fn seed_from_u64(seed: u64) -> Self {
        let mut x = seed;
        let mut next = || {
            x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        Rng {
            s: [next(), next(), next(), next()],
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let result = self.s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    /// Uniform in `0..bound` (Lemire's method, unbiased).
    pub fn below(&mut self, bound: u64) -> u64 {
        let mut m = (self.next_u64() as u128) * (bound as u128);
        if (m as u64) < bound {
            let threshold = bound.wrapping_neg() % bound;
            while (m as u64) < threshold {
                m = (self.next_u64() as u128) * (bound as u128);
            }
        }
        (m >> 64) as u64
    }

    /// In-place Fisher-Yates shuffle.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            items.swap(i, j);
        }
    }
}

/// Raw event counts from the Monte Carlo loop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawCounts {
    pub mulligans: u64,
    pub screw_t3: u64,
    pub screw_t4: u64,
    pub flood_t5: u64,
    pub cast_t2: u64,
    pub cast_t3: u64,
    pub cast_t4: u64,
    pub curve_out: u64,
    pub removal_t4: u64,
    pub color_screw_t3: u64,
    pub total_kept_cards: u64,
}

fn count_lands(arrays: &DeckArrays, idx: &[usize]) -> usize {
    idx.iter().filter(|&&i| arrays.is_land[i]).count()
}

/// The Monte Carlo loop over `iterations` shuffles of an already canonical deck.
pub fn run_fast_monte_carlo(arrays: &DeckArrays, iterations: usize, seed: u64) -> RawCounts {
    let mut rng = Rng::seed_from_u64(seed);
    let mut r = RawCounts::default();
    let mut deck_indices: Vec<usize> = (0..arrays.len()).collect();
    let mut scratch = Scratch::default();

    for _ in 0..iterations {
        rng.shuffle(&mut deck_indices);

        let mut mull_count = 0usize;
        let mut lands_in_hand = count_lands(arrays, &deck_indices[0..7]);
        if !(2..=5).contains(&lands_in_hand) {
            mull_count = 1;
            lands_in_hand = count_lands(arrays, &deck_indices[7..14]);
            if !(2..=4).contains(&lands_in_hand) {
                mull_count = 2;
            }
        }

        let kept_size = 7 - mull_count;
        r.total_kept_cards += kept_size as u64;
        if mull_count > 0 {
            r.mulligans += 1;
        }
        let start = mull_count * 7;

        // Turn 3, 4 and 5 states (on the play: one draw per turn from turn 2).
        let t3_lands = count_lands(arrays, &deck_indices[start..start + kept_size + 2]);
        if t3_lands < 3 {
            r.screw_t3 += 1;
        }
        let t4 = &deck_indices[start..start + kept_size + 3];
        if count_lands(arrays, t4) < 4 {
            r.screw_t4 += 1;
        }
        if t4.iter().any(|&i| arrays.is_removal[i]) {
            r.removal_t4 += 1;
        }
        if count_lands(arrays, &deck_indices[start..start + kept_size + 4]) >= 6 {
            r.flood_t5 += 1;
        }

        // Castability: each pip needs its own source of a matching color.
        let (_, c2) =
            castable_on_turn(&deck_indices, start, kept_size + 1, 2, arrays, &mut scratch);
        let (has_3_drop, c3) =
            castable_on_turn(&deck_indices, start, kept_size + 2, 3, arrays, &mut scratch);
        let (_, c4) =
            castable_on_turn(&deck_indices, start, kept_size + 3, 4, arrays, &mut scratch);

        // Color screw: enough lands and a 3-drop in hand, but none castable.
        if t3_lands >= 3 && has_3_drop && !c3 {
            r.color_screw_t3 += 1;
        }
        r.cast_t2 += c2 as u64;
        r.cast_t3 += c3 as u64;
        r.cast_t4 += c4 as u64;
        if c2 && c3 && c4 {
            r.curve_out += 1;
        }
    }
    r
}

/// Sorts the cards by their simulation profile, so list order and card names
/// don't change which random draws each card receives.
pub fn canonical_order(arrays: &DeckArrays) -> DeckArrays {
    let key = |i: usize| {
        (
            arrays.is_land[i],
            arrays.is_ramp[i],
            arrays.is_filter[i],
            arrays.is_removal[i],
            arrays.costs[i],
            arrays.mana_produced[i],
            arrays.pip_count[i],
            arrays.generic[i],
            arrays.pips[i],
        )
    };
    let mut order: Vec<usize> = (0..arrays.len()).collect();
    order.sort_by_key(|&i| key(i)); // stable, like np.lexsort
    arrays.reordered(&order)
}

/// Simulation results as percentages (`avg_hand_size` is a card count).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SimulationResult {
    pub mulligans: f64,
    pub screw_t3: f64,
    pub screw_t4: f64,
    pub flood_t5: f64,
    pub cast_t2: f64,
    pub cast_t3: f64,
    pub cast_t4: f64,
    pub curve_out: f64,
    pub removal_t4: f64,
    pub color_screw_t3: f64,
    pub avg_hand_size: f64,
}

/// Every deck uses the same fixed seed (Common Random Numbers): a deck always
/// gets the same results, and deck-to-deck comparisons share one random
/// stream. Cards are put in a canonical order first, so decks with the same
/// simulation profile get identical results whatever their order or names.
/// Python: `simulate_deck(deck_list, iterations=10000, seed=0)`.
pub fn simulate_deck(deck_list: &[Card], iterations: usize, seed: u64) -> Option<SimulationResult> {
    let arrays = parse_deck_to_arrays(deck_list)?;
    let r = run_fast_monte_carlo(&canonical_order(&arrays), iterations, seed);
    let it = iterations as f64;
    let pct = |x: u64| (x as f64 / it) * 100.0;
    Some(SimulationResult {
        mulligans: pct(r.mulligans),
        screw_t3: pct(r.screw_t3),
        screw_t4: pct(r.screw_t4),
        flood_t5: pct(r.flood_t5),
        cast_t2: pct(r.cast_t2),
        cast_t3: pct(r.cast_t3),
        cast_t4: pct(r.cast_t4),
        curve_out: pct(r.curve_out),
        removal_t4: pct(r.removal_t4),
        color_screw_t3: pct(r.color_screw_t3),
        avg_hand_size: r.total_kept_cards as f64 / it,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/test_simulator.py `make_card`.
    fn make_card(
        name: &str,
        count: i64,
        cmc: f64,
        types: &[&str],
        cost: &str,
        colors: &[&str],
    ) -> Card {
        Card {
            name: Some(name.into()),
            count: Some(count),
            cmc,
            types: types.iter().map(|s| s.to_string()).collect(),
            mana_cost: cost.into(),
            colors: colors.iter().map(|s| s.to_string()).collect(),
            ..Card::default()
        }
    }

    fn with_text(mut c: Card, text: &str, tags: &[&str]) -> Card {
        c.oracle_text = Some(text.into());
        c.tags = tags.iter().map(|s| s.to_string()).collect();
        c
    }

    fn sim(deck: &[Card], iterations: usize) -> SimulationResult {
        simulate_deck(deck, iterations, 0).unwrap()
    }

    #[test]
    fn test_ramp_produced_colors_follow_rules_text() {
        let cases: [(&str, &[&str], i32); 7] = [
            ("{T}: Add {G}.", &["G"], 16),
            ("Add one mana of any color", &[], 31),
            ("Add one mana of any one color", &[], 31),
            ("Add {R} or {G}", &[], 24),
            ("{U}, {T}: Add {W}{W}.", &[], 1),
            ("Add {C}.", &["U"], 0),
            ("", &["G"], 16),
        ];
        for (text, colors, expected) in cases {
            let deck = vec![
                with_text(
                    make_card("Ramp", 1, 0.0, &[], "", colors),
                    text,
                    &["fixing_ramp"],
                ),
                make_card("Filler", 39, 0.0, &[], "", &[]),
            ];
            let a = parse_deck_to_arrays(&deck).unwrap();
            assert!(a.is_ramp[0], "{text}");
            assert_eq!(a.mana_produced[0], expected, "{text}");
        }
    }

    #[test]
    fn test_green_dork_cannot_fix_blue_spells() {
        let deck = vec![
            make_card("Forest", 17, 0.0, &["Land"], "", &["G"]),
            with_text(
                make_card("Green Dork", 1, 1.0, &["Creature"], "{G}", &["G"]),
                "{T}: Add {G}.",
                &["fixing_ramp"],
            ),
            make_card("Blue Spell", 22, 4.0, &["Creature"], "{3}{U}", &[]),
        ];
        assert_eq!(sim(&deck, 2000).cast_t4, 0.0);
    }

    fn cast_with_fixed_order(deck: &[Card], seen: usize, turn: i64) -> (bool, bool) {
        let arrays = parse_deck_to_arrays(deck).unwrap();
        let order: Vec<usize> = (0..40).collect();
        castable_on_turn(&order, 0, seen, turn, &arrays, &mut Scratch::default())
    }

    #[test]
    fn test_ramp_shares_previous_turn_budget_and_land_drop_cap() {
        for (forests, dorks) in [(2, 2), (2, 1), (3, 2), (4, 2)] {
            let forest = make_card("Forest", 1, 0.0, &["Land"], "", &["G"]);
            let dork = with_text(
                make_card(
                    "Ornithopter of Paradise",
                    1,
                    2.0,
                    &["Artifact", "Creature"],
                    "{2}",
                    &[],
                ),
                "{T}: Add one mana of any color.",
                &["fixing_ramp"],
            );
            let murder = make_card("Murder", 1, 3.0, &["Instant"], "{1}{B}{B}", &[]);
            let filler = make_card("Filler", 1, 6.0, &["Creature"], "{6}", &[]);
            let mut opening: Vec<Card> = vec![forest.clone(); forests];
            opening.extend(vec![dork; dorks]);
            opening.push(murder);
            while opening.len() < 7 {
                opening.push(filler.clone());
            }
            // On the play: draw a filler on turn 2 and a Forest on turn 3.
            let mut deck = opening;
            deck.push(filler.clone());
            deck.push(forest);
            deck.extend(vec![filler; 31]);
            assert_eq!(
                cast_with_fixed_order(&deck, 9, 3),
                (true, false),
                "{forests} forests, {dorks} dorks"
            );
        }
    }

    #[test]
    fn test_land_drop_cap_keeps_all_drawn_color_choices() {
        let deck = vec![
            make_card("Forest", 3, 0.0, &["Land"], "", &["G"]),
            make_card("Island", 2, 0.0, &["Land"], "", &["U"]),
            make_card("Blue Spell", 1, 2.0, &["Creature"], "{U}{U}", &[]),
            make_card("Filler", 34, 6.0, &[], "{6}", &[]),
        ];
        // Both Islands can be chosen even though Forests appear first in the hand.
        assert_eq!(cast_with_fixed_order(&deck, 8, 2), (true, true));
    }

    #[test]
    fn test_simulator_invalid_deck_size() {
        let deck = vec![make_card("Mountain", 39, 0.0, &["Land"], "", &[])];
        assert!(simulate_deck(&deck, DEFAULT_ITERATIONS, 0).is_none());
    }

    #[test]
    fn test_simulator_uses_every_card_of_a_larger_deck() {
        let spells = make_card("Bear", 28, 2.0, &["Creature"], "{1}{G}", &["G"]);
        let forests = make_card("Forest", 17, 0.0, &["Land"], "", &["G"]);
        let mut twelve = forests.clone();
        twelve.count = Some(12);

        let lands_last = sim(&[spells.clone(), forests.clone()], 4000);
        let lands_first = sim(&[forests, spells.clone()], 4000);
        let first_forty = sim(&[spells, twelve], 4000);

        assert_eq!(lands_last, lands_first);
        // 17 of 45 is 37.8% lands, far more than the 30% of the first 40 cards.
        assert!(lands_last.screw_t3 < first_forty.screw_t3 - 5.0);
    }

    #[test]
    fn test_parsing_bitmasks_and_flags() {
        let mut deck = vec![
            make_card("Mountain", 1, 0.0, &["Land"], "", &["R"]),
            make_card("Watery Grave", 1, 0.0, &["Land"], "", &["U", "B"]),
            with_text(
                make_card("Unknown Shores", 1, 0.0, &["Land"], "", &[]),
                "add one mana of any color",
                &[],
            ),
            with_text(
                make_card("Manalith", 1, 0.0, &["Artifact"], "", &[]),
                "{T}: Add one mana of any color.",
                &["fixing_ramp"],
            ),
            with_text(
                make_card("Murder", 1, 3.0, &["Instant"], "{1}{B}{B}", &[]),
                "",
                &["removal"],
            ),
            make_card("Hybrid Spell", 1, 2.0, &["Sorcery"], "{U/R}{U/R}", &[]),
        ];
        deck.push(make_card("Filler", 34, 0.0, &["Creature"], "", &[]));
        let a = parse_deck_to_arrays(&deck).unwrap();

        assert!(a.is_land[0]);
        assert!(!a.is_land[3]);
        assert!(a.is_ramp[3]);
        assert!(a.is_removal[4]);
        assert_eq!(a.mana_produced[0], 8);
        assert_eq!(a.mana_produced[1], 6);
        assert_eq!(a.mana_produced[2], 31);
        assert_eq!(a.mana_produced[3], 31);
        assert_eq!(a.pip_count[4], 2);
        assert_eq!(a.pips[4][..2], [4, 4]);
        assert_eq!(a.generic[4], 1);
        assert_eq!(a.costs[4], 3);
        assert_eq!(a.pip_count[5], 2);
        assert_eq!(a.pips[5][..2], [10, 10]);
        assert_eq!(a.generic[5], 0);
        assert_eq!(a.len(), 40);
    }

    #[test]
    fn test_parse_mana_cost() {
        #[allow(clippy::type_complexity)]
        let cases: [(&str, f64, (Vec<i32>, i64)); 10] = [
            ("{1}{B}{B}", 3.0, (vec![4, 4], 1)),
            ("{G/U}", 1.0, (vec![18], 0)),
            ("{G/P}", 1.0, (vec![16], 0)),
            ("{2/W}{2/W}", 4.0, (vec![], 4)),
            ("{X}{R}{R}", 2.0, (vec![8, 8], 0)),
            ("{C}{C}", 2.0, (vec![], 2)),
            ("{10}", 10.0, (vec![], 10)),
            ("{1}{R} // {3}{U}{U}", 7.0, (vec![8], 1)),
            ("", 3.0, (vec![], 3)),
            ("", 0.0, (vec![], 0)),
        ];
        for (cost, cmc, expected) in cases {
            assert_eq!(parse_mana_cost(cost, cmc), expected, "{cost}");
        }
        assert_eq!(parse_mana_cost("", -2.0), (vec![], 0));
    }

    #[test]
    fn test_mulligan_0_lands() {
        let deck = vec![make_card("Goblin", 40, 1.0, &["Creature"], "{R}", &[])];
        let s = sim(&deck, 1000);
        assert_eq!(s.mulligans, 100.0);
        assert_eq!(s.screw_t3, 100.0);
        assert_eq!(s.cast_t2, 0.0);
    }

    #[test]
    fn test_mulligan_40_lands() {
        let deck = vec![make_card("Mountain", 40, 0.0, &["Land"], "", &["R"])];
        let s = sim(&deck, 1000);
        assert_eq!(s.mulligans, 100.0);
        assert_eq!(s.flood_t5, 100.0);
        assert_eq!(s.screw_t3, 0.0);
        assert_eq!(s.cast_t2, 0.0);
    }

    #[test]
    fn test_perfect_mono_red_aggro() {
        let deck = vec![
            make_card("Mountain", 17, 0.0, &["Land"], "", &["R"]),
            make_card("Red 2-Drop", 15, 2.0, &["Creature"], "{1}{R}", &[]),
            make_card("Red 3-Drop", 8, 3.0, &["Creature"], "{2}{R}", &[]),
        ];
        let s = sim(&deck, 2000);
        assert_eq!(s.color_screw_t3, 0.0);
        assert!(s.cast_t2 > 50.0);
        assert!(s.cast_t3 > 50.0);
    }

    #[test]
    fn test_uncastable_deck_color_screw() {
        let deck = vec![
            make_card("Forest", 17, 0.0, &["Land"], "", &["G"]),
            make_card("Blue 3-Drop", 23, 3.0, &["Creature"], "{1}{U}{U}", &[]),
        ];
        let s = sim(&deck, 2000);
        assert_eq!(s.cast_t3, 0.0);
        assert!(s.color_screw_t3 > 50.0);
    }

    #[test]
    fn test_any_color_ramp_fixing() {
        let deck = vec![
            make_card("Island", 5, 0.0, &["Land"], "", &["U"]),
            with_text(
                make_card("Unknown Shores", 12, 0.0, &["Land"], "", &[]),
                "add one mana of any color",
                &[],
            ),
            make_card("Archmage Charm", 23, 3.0, &["Instant"], "{U}{U}{U}", &[]),
        ];
        let s = sim(&deck, 2000);
        assert!(s.cast_t3 > 10.0);
        assert!(s.color_screw_t3 < 100.0);
    }

    #[test]
    fn test_removal_tracking() {
        let deck = vec![
            make_card("Swamp", 17, 0.0, &["Land"], "", &["B"]),
            with_text(
                make_card("Murder", 23, 3.0, &["Instant"], "", &[]),
                "",
                &["removal"],
            ),
        ];
        assert!(sim(&deck, 1000).removal_t4 > 95.0);
    }

    // Regression tests: issue #203 (castability used a bitmask OR of colors).
    #[test]
    fn test_single_source_cannot_pay_double_pip() {
        let deck = vec![
            make_card("Swamp", 1, 0.0, &["Land"], "", &["B"]),
            make_card("Island", 16, 0.0, &["Land"], "", &["U"]),
            make_card("Murder", 23, 3.0, &["Instant"], "{1}{B}{B}", &[]),
        ];
        assert_eq!(sim(&deck, 1000).cast_t3, 0.0);
    }

    #[test]
    fn test_two_sources_can_pay_double_pip() {
        let deck = vec![
            make_card("Swamp", 9, 0.0, &["Land"], "", &["B"]),
            make_card("Island", 8, 0.0, &["Land"], "", &["U"]),
            make_card("Murder", 23, 3.0, &["Instant"], "{1}{B}{B}", &[]),
        ];
        assert!(sim(&deck, 2000).cast_t3 > 30.0);
    }

    #[test]
    fn test_dual_land_is_a_single_source() {
        let lands = vec![
            make_card("Watery Grave", 1, 0.0, &["Land"], "", &["U", "B"]),
            make_card("Island", 16, 0.0, &["Land"], "", &["U"]),
        ];
        let mut double_black = lands.clone();
        double_black.push(make_card("Pip Hog", 23, 2.0, &["Creature"], "{B}{B}", &[]));
        let mut gold = lands;
        gold.push(make_card(
            "Dimir Bear",
            23,
            2.0,
            &["Creature"],
            "{U}{B}",
            &[],
        ));
        assert_eq!(sim(&double_black, 1000).cast_t2, 0.0);
        assert!(sim(&gold, 2000).cast_t2 > 0.0);
    }

    #[test]
    fn test_hybrid_pip_accepts_either_color() {
        let deck = vec![
            make_card("Island", 17, 0.0, &["Land"], "", &["U"]),
            make_card("Hybrid Bear", 23, 2.0, &["Creature"], "{1}{G/U}", &[]),
        ];
        assert!(sim(&deck, 2000).cast_t2 > 50.0);
    }

    #[test]
    fn test_uncastable_fixer_does_not_provide_mana() {
        let deck = vec![
            make_card("Island", 17, 0.0, &["Land"], "", &["U"]),
            with_text(
                make_card("Red Rock", 3, 2.0, &["Artifact"], "{R}{R}", &[]),
                "{T}: Add one mana of any color.",
                &[],
            ),
            make_card("Red Bear", 20, 2.0, &["Creature"], "{1}{R}", &[]),
        ];
        assert_eq!(sim(&deck, 1000).cast_t2, 0.0);
    }

    fn rock_deck(rock_cost: &str, rock_cmc: f64, spell_cost: &str, spell_cmc: f64) -> Vec<Card> {
        vec![
            make_card("Island", 17, 0.0, &["Land"], "", &["U"]),
            with_text(
                make_card("Mind Stone", 3, rock_cmc, &["Artifact"], rock_cost, &[]),
                "{T}: Add one mana of any color.",
                &[],
            ),
            make_card("Red Spell", 20, spell_cmc, &["Creature"], spell_cost, &[]),
        ]
    }

    #[test]
    fn test_expensive_ramp_does_not_fix_early_turns() {
        assert_eq!(
            sim(&rock_deck("{3}", 3.0, "{1}{R}", 2.0), 1000).cast_t2,
            0.0
        );
    }

    #[test]
    fn test_castable_ramp_fixes_later_turns() {
        assert!(sim(&rock_deck("{2}", 2.0, "{2}{R}", 3.0), 2000).cast_t3 > 20.0);
    }

    #[test]
    fn test_castability_uses_printed_cost_not_landcycling() {
        let deck = vec![
            make_card("Island", 17, 0.0, &["Land"], "", &["U"]),
            with_text(
                make_card("Big Cycler", 23, 6.0, &["Creature"], "{5}{U}", &[]),
                "Islandcycling {2}",
                &[],
            ),
        ];
        let s = sim(&deck, 1000);
        assert_eq!((s.cast_t2, s.cast_t3, s.cast_t4), (0.0, 0.0, 0.0));
    }

    // Edge cases without Python coverage.
    #[test]
    fn mana_filter_is_not_ramp_and_adds_color() {
        let prism = with_text(
            make_card("Prism", 1, 2.0, &["Artifact"], "{2}", &[]),
            "{1}, {T}: Add one mana of any color.",
            &["fixing_ramp"],
        );
        let mut deck = vec![prism];
        deck.push(make_card("Filler", 39, 0.0, &[], "", &[]));
        let a = parse_deck_to_arrays(&deck).unwrap();
        assert!(a.is_filter[0]);
        assert!(!a.is_ramp[0]);
        assert_eq!(a.mana_produced[0], 31);
    }

    #[test]
    fn extra_pips_beyond_max_pips_count_as_generic() {
        let deck = vec![
            make_card(
                "Rainbow",
                1,
                9.0,
                &["Creature"],
                "{W}{W}{W}{W}{W}{W}{W}{W}{W}",
                &[],
            ),
            make_card("Filler", 39, 0.0, &[], "", &[]),
        ];
        let a = parse_deck_to_arrays(&deck).unwrap();
        assert_eq!(a.pip_count[0] as usize, MAX_PIPS);
        assert_eq!(a.generic[0], 1);
        assert_eq!(a.costs[0], 9);
    }

    #[test]
    fn same_seed_is_deterministic_and_seeds_differ() {
        let deck = rock_deck("{2}", 2.0, "{2}{R}", 3.0);
        assert_eq!(simulate_deck(&deck, 500, 7), simulate_deck(&deck, 500, 7));
        assert_ne!(simulate_deck(&deck, 500, 7), simulate_deck(&deck, 500, 8));
    }

    #[test]
    fn rng_below_is_uniform_enough() {
        let mut rng = Rng::seed_from_u64(1);
        let mut buckets = [0u32; 7];
        for _ in 0..70_000 {
            buckets[rng.below(7) as usize] += 1;
        }
        for b in buckets {
            assert!((9_500..10_500).contains(&b), "{buckets:?}");
        }
    }

    #[test]
    fn two_land_hand_odds_match_hypergeometric() {
        // 17 lands in 40: P(opening hand of 7 keeps without a mulligan) from
        // the hypergeometric distribution, within sampling error.
        let deck = vec![
            make_card("Plains", 17, 0.0, &["Land"], "", &["W"]),
            make_card("Spell", 23, 2.0, &["Creature"], "{1}{W}", &[]),
        ];
        let s = sim(&deck, 40_000);
        // P(lands in [2,5]) = 1 - P(0,1,6,7 lands) ~ 0.8886 (exact below).
        let choose = |n: u64, k: u64| -> f64 {
            (1..=k).fold(1.0, |acc, i| acc * (n - k + i) as f64 / i as f64)
        };
        let p = |k: u64| choose(17, k) * choose(23, 7 - k) / choose(40, 7);
        let keep: f64 = (2..=5).map(p).sum();
        assert!(
            (s.mulligans - (1.0 - keep) * 100.0).abs() < 1.0,
            "{}",
            s.mulligans
        );
    }
}
