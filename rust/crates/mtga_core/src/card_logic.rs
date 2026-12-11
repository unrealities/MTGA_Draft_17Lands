//! Port of `src/card_logic.py`: deck metrics and UI-facing card helpers.
//!
//! Not ported here:
//! - The advisor re-exports at the bottom of the Python module (`simulate_deck`,
//!   mana base, deck scorer and deck builder functions). They live in
//!   `crate::advisor` and are not re-exported from this module.
//! - `get_functional_cmc` / `stack_cards` are re-exported from
//!   [`crate::card_utils`] below, as in Python.
//!
//! Dependencies that are not ported yet or belong to other modules come in as
//! small traits or plain parameters: [`SetMetricsSource`] (for `SetMetrics`),
//! [`CardLookup`] (for `Dataset.get_data_by_id`), `TierData` (a plain map for
//! the tier lists) and a closure for `identify_top_pairs` (in `deck_scorer`).
//!
//! Deviations from Python:
//! - `filter_options` drops the unused `configuration` argument and takes
//!   `identify_top_pairs` as a closure. `CardResult` takes `result_format`
//!   (`configuration.settings.result_format`) instead of the configuration.
//! - `CardResult.return_results` returns [`ResultCard`] rows (card plus the
//!   `results` list) instead of a card dict with a `results` key.
//! - [`Card`] cannot tell a missing `cmc` from `0`, or `2` from `2.0`; the CSV
//!   export prints `cmc` as an integer when it is whole and `"0"` when missing
//!   (Python prints `""`). Stats in the CSV print as floats (`55.0`).
//! - `null` for `name` counts as missing (`"Unknown"`), see `README.md`.
//! - `field_process_sort` ignores non-ASCII digits in numbers; Python's
//!   `float()` accepts them.
//! - History entries hold `Pack`/`Pick` as integers and card ids as strings.

use std::collections::HashMap;

use indexmap::IndexMap;
use serde_json::{Value, json};

use crate::card::{Card, DeckColorStats};
use crate::constants;
use crate::utils::normalize_color_string;

pub use crate::card_utils::{get_functional_cmc, stack_cards};

/// Python `constants.CARD_ROW_COLOR_*_TAG` (Tk-only constants that are not in
/// `constants.rs`).
pub const CARD_ROW_COLOR_WHITE_TAG: &str = "white_card";
pub const CARD_ROW_COLOR_RED_TAG: &str = "red_card";
pub const CARD_ROW_COLOR_BLUE_TAG: &str = "blue_card";
pub const CARD_ROW_COLOR_BLACK_TAG: &str = "black_card";
pub const CARD_ROW_COLOR_GREEN_TAG: &str = "green_card";
pub const CARD_ROW_COLOR_GOLD_TAG: &str = "gold_card";
pub const CARD_ROW_COLOR_COLORLESS_TAG: &str = "colorless_card";

/// What card_logic and signals need from `SetMetrics`.
pub trait SetMetricsSource {
    /// `(mean, std)` for a color key and field, `(0.0, 0.0)` when unknown.
    fn get_metrics(&self, color: &str, field: &str) -> (f64, f64);
    /// Number of cards that contributed to `get_metrics(color, field)`.
    fn get_sample_count(&self, color: &str, field: &str) -> i64;
}

/// What card_logic and signals need from `Dataset`: `get_data_by_id`.
pub trait CardLookup {
    fn get_data_by_id(&self, id_list: &[String]) -> Vec<Card>;
}

/// Tier lists: tier option (`"TIER0"`) -> card name -> rating.
pub type TierData = HashMap<String, HashMap<String, String>>;

/// One entry of `draft_history`.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftHistoryEntry {
    pub pack: i64,
    pub pick: i64,
    pub cards: Vec<String>,
}

/// Extracts supertypes from a raw types array, guaranteeing 'Creature' is
/// always first.
pub fn format_types_for_ui(types_array: &[String]) -> String {
    const ALLOWED: [&str; 8] = [
        "Creature",
        "Enchantment",
        "Land",
        "Artifact",
        "Planeswalker",
        "Instant",
        "Sorcery",
        "Battle",
    ];
    let mut filtered: Vec<&str> = types_array
        .iter()
        .map(String::as_str)
        .filter(|t| ALLOWED.contains(t))
        .collect();
    if let Some(pos) = filtered.iter().position(|t| *t == "Creature") {
        filtered.remove(pos);
        filtered.insert(0, "Creature");
    }
    filtered.join(" ")
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeckMetrics {
    pub cmc_average: f64,
    pub creature_count: i64,
    pub noncreature_count: i64,
    pub total_cards: i64,
    pub total_non_land_cards: i64,
    pub distribution_all: [i64; 8],
    pub distribution_creatures: [i64; 8],
    pub distribution_noncreatures: [i64; 8],
    pub pip_counts: IndexMap<String, i64>,
    pub fixing_sources: IndexMap<String, i64>,
}

impl Default for DeckMetrics {
    fn default() -> Self {
        Self {
            cmc_average: 0.0,
            creature_count: 0,
            noncreature_count: 0,
            total_cards: 0,
            total_non_land_cards: 0,
            distribution_all: [0; 8],
            distribution_creatures: [0; 8],
            distribution_noncreatures: [0; 8],
            pip_counts: IndexMap::new(),
            fixing_sources: IndexMap::new(),
        }
    }
}

/// Returns the active color filter for the dashboard. Handles 'Auto' by
/// detecting the top color pair in the pool.
///
/// `option_selection` is tested with a substring check like Python's `in` on a
/// string. `identify_top_pairs` is `deck_scorer.identify_top_pairs` bound to the
/// caller's arguments.
pub fn filter_options<F>(
    deck: &[Card],
    option_selection: &str,
    metrics: &dyn SetMetricsSource,
    identify_top_pairs: F,
) -> Vec<String>
where
    F: Fn(&[Card], &dyn SetMetricsSource) -> Vec<Vec<String>>,
{
    if !option_selection.contains(constants::FILTER_OPTION_AUTO) {
        return vec![option_selection.to_string()];
    }
    // Don't auto-switch until we have enough data (e.g. pick 5).
    if deck.len() < 5 {
        return vec![constants::FILTER_OPTION_ALL_DECKS.to_string()];
    }
    let top_pair = identify_top_pairs(deck, metrics);
    if let Some(first) = top_pair.first()
        && !first.is_empty()
    {
        let pair_str = normalize_color_string(&first.concat());
        // A sparse dataset can carry a pair mean built from a handful of cards;
        // stay on All Decks until per-card coverage is real.
        if !pair_str.is_empty() {
            let (mean, _std) = metrics.get_metrics(&pair_str, constants::DATA_FIELD_GIHWR);
            let sample_count = metrics.get_sample_count(&pair_str, constants::DATA_FIELD_GIHWR);
            if mean > 0.0 && sample_count >= i64::from(constants::AUTO_FILTER_MIN_CARDS) {
                return vec![pair_str];
            }
        }
    }
    vec![constants::FILTER_OPTION_ALL_DECKS.to_string()]
}

/// Calculates distribution and average CMC.
///
/// Python catches an `IndexError` from a cmc below -8 and returns the partial
/// metrics; this does the same. Negative cmc values index from the end.
pub fn get_deck_metrics(deck: &[Card]) -> DeckMetrics {
    let mut metrics = DeckMetrics {
        total_cards: deck.len() as i64,
        ..DeckMetrics::default()
    };
    let mut cmc_total: i64 = 0;
    for card in deck {
        let c_cmc = get_functional_cmc(card);
        if card.types.iter().any(|t| t == constants::CARD_TYPE_LAND) {
            continue;
        }
        cmc_total = cmc_total.saturating_add(c_cmc);
        metrics.total_non_land_cards += 1;

        let mut idx = c_cmc.min(7);
        if idx < 0 {
            idx += 8;
        }
        if idx < 0 {
            return metrics; // IndexError in Python
        }
        let idx = idx as usize;
        metrics.distribution_all[idx] += 1;
        if card
            .types
            .iter()
            .any(|t| t == constants::CARD_TYPE_CREATURE)
        {
            metrics.creature_count += 1;
            metrics.distribution_creatures[idx] += 1;
        } else {
            metrics.noncreature_count += 1;
            metrics.distribution_noncreatures[idx] += 1;
        }
    }
    metrics.cmc_average = if metrics.total_non_land_cards != 0 {
        cmc_total as f64 / metrics.total_non_land_cards as f64
    } else {
        0.0
    };
    metrics
}

/// Parses a mana cost string (e.g., "{1}{W}{U}") into color counts
/// (e.g., `{'W': 1, 'U': 1}`), in WUBRG order.
pub fn get_card_colors(mana_cost: &str) -> IndexMap<String, i64> {
    let mut colors = IndexMap::new();
    for color in constants::CARD_COLORS {
        let count = mana_cost.matches(color).count() as i64;
        if count > 0 {
            colors.insert((*color).to_string(), count);
        }
    }
    colors
}

/// Selects the color tag for a table row based on mana cost.
pub fn row_color_tag(mana_cost: &str) -> &'static str {
    if mana_cost.is_empty() {
        return CARD_ROW_COLOR_COLORLESS_TAG;
    }
    let colors: Vec<&str> = constants::CARD_COLORS
        .iter()
        .copied()
        .filter(|c| mana_cost.contains(c))
        .collect();
    if colors.len() > 1 {
        return CARD_ROW_COLOR_GOLD_TAG;
    }
    match colors.first().copied() {
        Some(constants::CARD_COLOR_SYMBOL_RED) => CARD_ROW_COLOR_RED_TAG,
        Some(constants::CARD_COLOR_SYMBOL_BLUE) => CARD_ROW_COLOR_BLUE_TAG,
        Some(constants::CARD_COLOR_SYMBOL_BLACK) => CARD_ROW_COLOR_BLACK_TAG,
        Some(constants::CARD_COLOR_SYMBOL_WHITE) => CARD_ROW_COLOR_WHITE_TAG,
        Some(constants::CARD_COLOR_SYMBOL_GREEN) => CARD_ROW_COLOR_GREEN_TAG,
        _ => CARD_ROW_COLOR_COLORLESS_TAG,
    }
}

/// Input of [`field_process_sort`]: a table cell (Python: str, None or number).
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    None,
    Text(String),
    Number(f64),
}

/// Sort key of [`field_process_sort`]; Python's tuples `(0, 0.0)`,
/// `(1, number)` and `(2, text)`. The derived order matches tuple order.
#[derive(Debug, Clone, PartialEq, PartialOrd)]
pub enum SortKey {
    Missing,
    Number(f64),
    Other(String),
}

/// Python `float(str)` for already stripped text.
fn parse_python_float(text: &str) -> Option<f64> {
    if text.contains('_') {
        // Underscores are only allowed between digits.
        let b: Vec<char> = text.chars().collect();
        for (i, c) in b.iter().enumerate() {
            if *c == '_' {
                let ok = i > 0
                    && i + 1 < b.len()
                    && b[i - 1].is_ascii_digit()
                    && b[i + 1].is_ascii_digit();
                if !ok {
                    return None;
                }
            }
        }
        return text.replace('_', "").parse().ok();
    }
    text.parse().ok()
}

/// Helper for treeview sorting.
pub fn field_process_sort(field_value: &FieldValue) -> SortKey {
    match field_value {
        FieldValue::None => SortKey::Missing,
        FieldValue::Number(n) => SortKey::Number(*n),
        FieldValue::Text(text) => {
            let val = text.replace(['*', '%'], "");
            let val = val.trim();
            if val == "NA" || val == "-" || val.is_empty() {
                return SortKey::Missing;
            }
            for (k, v) in constants::GRADE_ORDER_DICT {
                if k.trim() == val {
                    return SortKey::Number(f64::from(*v));
                }
            }
            match parse_python_float(val) {
                Some(f) => SortKey::Number(f),
                None => SortKey::Other(text.to_lowercase()),
            }
        }
    }
}

/// Formats deck for Clipboard.
pub fn copy_deck(deck: &[Card], sideboard: &[Card]) -> String {
    fn line(c: &Card) -> String {
        format!(
            "{} {}\n",
            c.count_or_one(),
            c.name.as_deref().unwrap_or("Unknown")
        )
    }
    let mut output = String::from("Deck\n");
    for c in deck {
        output.push_str(&line(c));
    }
    if !sideboard.is_empty() {
        output.push_str("\nSideboard\n");
        for c in sideboard {
            output.push_str(&line(c));
        }
    }
    output
}

/// Python `csv.writer` default dialect: quote only when needed, `\r\n` ends.
fn csv_row(fields: &[String]) -> String {
    let mut out = String::new();
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        if f.contains([',', '"', '\r', '\n']) {
            out.push('"');
            out.push_str(&f.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(f);
        }
    }
    out.push_str("\r\n");
    out
}

/// Python `str(float)` for data files (always floats there).
fn float_str(v: f64) -> String {
    format!("{v:?}")
}

fn stat_str(
    stats: Option<&DeckColorStats>,
    pick: impl Fn(&DeckColorStats) -> Option<f64>,
) -> String {
    stats.and_then(pick).map(float_str).unwrap_or_default()
}

/// Python `str(cmc)` where cmc is an int in the data files.
fn cmc_str(cmc: f64) -> String {
    if cmc.fract() == 0.0 && cmc.abs() < 1e15 {
        format!("{}", cmc as i64)
    } else {
        format!("{cmc:?}")
    }
}

pub fn export_draft_to_csv(
    history: &[DraftHistoryEntry],
    dataset: &dyn CardLookup,
    picked_cards_map: &[Vec<String>],
) -> String {
    let mut output = csv_row(
        &[
            "Pack", "Pick", "Picked", "Name", "Colors", "CMC", "Type", "GIHWR", "ALSA", "ATA",
            "IWD",
        ]
        .map(String::from),
    );
    if history.is_empty() {
        return output;
    }
    let empty = Vec::new();
    let user_picks = picked_cards_map.first().unwrap_or(&empty);
    for entry in history {
        for cid in &entry.cards {
            let c_list = dataset.get_data_by_id(std::slice::from_ref(cid));
            let Some(c) = c_list.first() else {
                continue;
            };
            let stats = c.deck_colors.get(constants::FILTER_OPTION_ALL_DECKS);
            output.push_str(&csv_row(&[
                entry.pack.to_string(),
                entry.pick.to_string(),
                if user_picks.contains(cid) { "1" } else { "0" }.to_string(),
                c.name_or_empty().to_string(),
                c.colors.concat(),
                cmc_str(c.cmc),
                c.types.join(" "),
                stat_str(stats, |s| s.gihwr),
                stat_str(stats, |s| s.alsa),
                stat_str(stats, |s| s.ata),
                stat_str(stats, |s| s.iwd),
            ]));
        }
    }
    output
}

/// Python `json.dumps(obj, indent=4)`: four-space indent and non-ASCII
/// characters escaped as `\uXXXX`.
fn dumps_indent4(value: &Value) -> String {
    use serde::Serialize;
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    value.serialize(&mut ser).expect("serializing a Value");
    let text = String::from_utf8(buf).expect("serde_json writes UTF-8");
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut units = [0u16; 2];
            for u in ch.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

fn cmc_json(cmc: f64) -> Value {
    if cmc.fract() == 0.0 && cmc.abs() < 1e15 {
        json!(cmc as i64)
    } else {
        json!(cmc)
    }
}

pub fn export_draft_to_json(
    history: &[DraftHistoryEntry],
    dataset: &dyn CardLookup,
    picked_cards_map: &[Vec<String>],
) -> String {
    let empty = Vec::new();
    let user_picks = picked_cards_map.first().unwrap_or(&empty);
    let mut output = Vec::new();
    for entry in history {
        let mut cards = Vec::new();
        for cid in &entry.cards {
            let c_list = dataset.get_data_by_id(std::slice::from_ref(cid));
            let Some(c) = c_list.first() else {
                continue;
            };
            cards.push(json!({
                "Name": c.name_or_empty(),
                "Picked": user_picks.contains(cid),
                "Colors": c.colors,
                "CMC": cmc_json(c.cmc),
                "Type": c.types,
            }));
        }
        output.push(json!({"Pack": entry.pack, "Pick": entry.pick, "Cards": cards}));
    }
    dumps_indent4(&Value::Array(output))
}

/// A cell of a results table: Python mixes strings, floats and ints.
#[derive(Debug, Clone, PartialEq)]
pub enum ResultValue {
    Text(String),
    Float(f64),
    Int(i64),
}

impl ResultValue {
    fn as_f64(&self) -> Option<f64> {
        match self {
            ResultValue::Float(f) => Some(*f),
            ResultValue::Int(i) => Some(*i as f64),
            ResultValue::Text(_) => None,
        }
    }

    /// Python `val == 0.0`.
    fn is_zero(&self) -> bool {
        self.as_f64() == Some(0.0)
    }

    /// `f"{val:.1f}" if isinstance(val, float) else str(val)`.
    fn plain_str(&self) -> String {
        match self {
            ResultValue::Float(f) => format!("{f:.1}"),
            ResultValue::Int(i) => i.to_string(),
            ResultValue::Text(s) => s.clone(),
        }
    }
}

/// Python `round(x, 1)` (the shortest-repr, ties-to-even behavior matches
/// formatting to one decimal).
fn round1(x: f64) -> f64 {
    format!("{x:.1}").parse().unwrap_or(x)
}

pub fn format_win_rate(
    val: &ResultValue,
    color: &str,
    field: &str,
    metrics: Option<&dyn SetMetricsSource>,
    result_format: &str,
) -> String {
    if val.is_zero() || *val == ResultValue::Text("-".into()) {
        return "-".into();
    }
    let Some(metrics) = metrics else {
        return val.plain_str();
    };
    if result_format == constants::RESULT_FORMAT_WIN_RATE
        || !constants::WIN_RATE_OPTIONS.contains(&field)
    {
        return val.plain_str();
    }
    let (mean, std) = metrics.get_metrics(color, field);
    let Some(v) = val.as_f64() else {
        return val.plain_str(); // Python raises TypeError here
    };
    if std == 0.0 {
        return val.plain_str();
    }
    let z_score = (v - mean) / std;
    if result_format == constants::RESULT_FORMAT_GRADE {
        for (grade, limit) in constants::GRADE_DEVIATION_DICT {
            if z_score >= *limit {
                return grade.trim().to_string();
            }
        }
        return "F".into();
    } else if result_format == constants::RESULT_FORMAT_RATING {
        let (upper, lower) = (mean + 2.0 * std, mean - 1.67 * std);
        if upper == lower {
            return "2.5".into();
        }
        let rating = ((v - lower) / (upper - lower)) * 5.0;
        return format!("{:.1}", rating.clamp_py(0.0, 5.0));
    }
    val.plain_str()
}

/// `max(lo, min(hi, x))` as Python evaluates it (NaN resolves to `hi`).
trait ClampPy {
    fn clamp_py(self, lo: f64, hi: f64) -> f64;
}

impl ClampPy for f64 {
    fn clamp_py(self, lo: f64, hi: f64) -> f64 {
        let m = if self < hi { self } else { hi };
        if m > lo { m } else { lo }
    }
}

/// A card with the `results` list [`CardResult::return_results`] attaches.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultCard {
    pub card: Card,
    pub results: Vec<ResultValue>,
}

/// Processes lists for UI Tables (Dashboard/Overlay).
pub struct CardResult<'a> {
    pub metrics: Option<&'a dyn SetMetricsSource>,
    pub tier_data: Option<&'a TierData>,
    /// `configuration.settings.result_format`.
    pub result_format: String,
    pub pick_number: i64,
}

fn stat_by_name(stats: Option<&DeckColorStats>, option: &str) -> f64 {
    let Some(s) = stats else {
        return 0.0;
    };
    let v = match option {
        "gihwr" => s.gihwr,
        "ohwr" => s.ohwr,
        "gpwr" => s.gpwr,
        "gnswr" => s.gnswr,
        "gdwr" => s.gdwr,
        "alsa" => s.alsa,
        "iwd" => s.iwd,
        "ata" => s.ata,
        _ => None,
    };
    v.unwrap_or(0.0)
}

impl<'a> CardResult<'a> {
    pub fn new(
        metrics: Option<&'a dyn SetMetricsSource>,
        tier_data: Option<&'a TierData>,
        result_format: &str,
        pick_number: i64,
    ) -> Self {
        Self {
            metrics,
            tier_data,
            result_format: result_format.to_string(),
            pick_number,
        }
    }

    pub fn return_results<S: AsRef<str>>(
        &self,
        card_list: &[Card],
        colors: &[String],
        fields: &[S],
    ) -> Vec<ResultCard> {
        let primary_color = colors
            .first()
            .map(String::as_str)
            .unwrap_or(constants::FILTER_OPTION_ALL_DECKS);
        let mut return_list = Vec::new();
        for card in card_list {
            let mut results = vec![ResultValue::Text("NA".into()); fields.len()];
            for (count, option) in fields.iter().map(AsRef::as_ref).enumerate() {
                if constants::WIN_RATE_OPTIONS.contains(&option)
                    || ["alsa", "iwd", "ata", "ohwr", "gpwr", "gdwr", "gnswr"].contains(&option)
                {
                    let stats = card.deck_colors.get(primary_color);
                    let mut val = ResultValue::Float(stat_by_name(stats, option));
                    if constants::WIN_RATE_OPTIONS.contains(&option)
                        && self.result_format != constants::RESULT_FORMAT_WIN_RATE
                    {
                        val = self._format_win_rate(val, primary_color, option);
                    }
                    results[count] = if val.is_zero() {
                        ResultValue::Text("-".into())
                    } else {
                        val
                    };
                } else if option == "name" {
                    results[count] =
                        ResultValue::Text(card.name.as_deref().unwrap_or("Unknown").to_string());
                } else if option == "colors" {
                    results[count] = ResultValue::Text(card.colors.concat());
                } else if option.contains("TIER") {
                    let rating = self
                        .tier_data
                        .filter(|t| !t.is_empty())
                        .and_then(|t| t.get(option))
                        .and_then(|ratings| ratings.get(card.name_or_empty()));
                    results[count] = ResultValue::Text(rating.cloned().unwrap_or("NA".into()));
                } else if option == "value" {
                    results[count] = ResultValue::Int(0);
                }
            }
            return_list.push(ResultCard {
                card: card.clone(),
                results,
            });
        }
        return_list
    }

    /// Converts raw winrate to Grade (A+) or Rating (0-5.0) based on set metrics.
    fn _format_win_rate(&self, val: ResultValue, color: &str, field: &str) -> ResultValue {
        let Some(metrics) = self.metrics else {
            return val;
        };
        let (mean, std) = metrics.get_metrics(color, field);
        let Some(v) = val.as_f64() else {
            return val;
        };
        if std == 0.0 {
            return val;
        }
        let z_score = (v - mean) / std;
        if self.result_format == constants::RESULT_FORMAT_GRADE {
            for (grade, limit) in constants::GRADE_DEVIATION_DICT {
                if z_score >= *limit {
                    return ResultValue::Text((*grade).to_string());
                }
            }
            ResultValue::Text(constants::LETTER_GRADE_F.to_string())
        } else if self.result_format == constants::RESULT_FORMAT_RATING {
            let (upper, lower) = (mean + 2.0 * std, mean - 1.67 * std);
            if upper == lower {
                return ResultValue::Float(2.5);
            }
            let rating = ((v - lower) / (upper - lower)) * 5.0;
            ResultValue::Float(round1(rating.clamp_py(0.0, 5.0)))
        } else {
            val
        }
    }
}
