//! Port of `src/sealed_logic.py`: the Sealed Studio's session state, the Day-1
//! heuristic card evaluator, and the shell generator.
//!
//! Python keeps the temp folder in `constants.TEMP_FOLDER`. Here the folder is
//! a parameter of [`SealedSession::save_session`] and
//! [`SealedSession::load_session`]; the caller gets it from
//! [`crate::paths::Paths::temp_folder`].
//!
//! [`generate_sealed_shells`] calls `identify_top_pairs`, `build_variant_*` and
//! `calculate_holistic_score`. Python defines those in `src/advisor/deck_scorer.py`
//! and `src/advisor/deck_builder.py`, which are not ported yet, so they come in
//! through [`ShellBuilders`]. Tests use a fake.
//!
//! Deviations from Python:
//! - Cards are [`Card`]s, not dicts. A `count` of `null` counts as 1.
//! - A card with no `name` is skipped when building a shell. Python raises
//!   `KeyError` there.
//! - [`SealedSession::move_to_main`] and the other methods that use the active
//!   variant return "nothing done" when that variant is missing. Python raises
//!   `KeyError`.
//! - [`SealedSession::get_active_deck_lists`] returns empty lists when the active
//!   variant is missing, instead of raising.
//! - [`SealedSession::load_session`] returns `None` when a variant's counts are
//!   not whole numbers. Python returned the session and failed later. A variant
//!   with no `name` (or `null`) gets `"Unnamed Variant"`.
//! - Saved JSON keeps Unicode as UTF-8. Python's `json.dump` escapes it.

use std::fs;
use std::path::Path;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::card::Card;
use crate::card_logic::{SetMetricsSource, TierData};
use crate::card_utils::get_functional_cmc;
use crate::configuration::to_pretty_json;
use crate::constants::BASIC_LANDS;

/// Python: `HeuristicEvaluator`. Scores a card from Scryfall metadata alone
/// (rarity, mana value, tags) on the 17Lands win-rate scale, 40.0 to 68.0.
pub struct HeuristicEvaluator;

impl HeuristicEvaluator {
    /// Python: `BASE_SCORES.get(rarity, 52.0)`. `rarity` is already lower-cased.
    pub fn base_score(rarity: &str) -> f64 {
        match rarity {
            "common" => 52.0,
            "uncommon" => 54.0,
            "rare" => 58.0,
            "mythic" => 60.0,
            _ => 52.0,
        }
    }

    /// Python: `HeuristicEvaluator.evaluate(card)`.
    pub fn evaluate(card: &Card) -> f64 {
        let rarity = card.rarity.to_lowercase();
        let mut score = Self::base_score(&rarity);

        let cmc = get_functional_cmc(card);
        let has_tag = |tag: &str| card.tags.iter().any(|t| t == tag);
        let is_creature = card.types.iter().any(|t| t == "Creature");

        // 1. Evaluate Removal
        if has_tag("removal") {
            if cmc <= 2 {
                score += 6.0; // Premium removal
            } else if cmc <= 4 {
                score += 4.0;
            } else {
                score += 1.5; // Clunky removal
            }
        }

        // 2. Evaluate Fixing & Ramp
        if has_tag("fixing_ramp") {
            if cmc <= 3 {
                score += 4.0;
            } else {
                score += 1.5;
            }
        }

        // 3. Evaluate Impact
        if has_tag("evasion") {
            score += 2.5;
        }
        if has_tag("card_advantage") {
            score += 3.0;
        }

        // 4. Evaluate Curve / Tempo
        if is_creature {
            if cmc == 2 {
                score += 1.5;
            } else if cmc == 3 {
                score += 1.0;
            } else if cmc >= 5 {
                // Protective or impactful traits justify the cost.
                const GOOD_TAGS: [&str; 7] = [
                    "removal",
                    "evasion",
                    "card_advantage",
                    "lifegain",
                    "protection",
                    "token_maker",
                    "mana_sink",
                ];
                const GOOD_KEYWORDS: [&str; 10] = [
                    "vigilance",
                    "reach",
                    "trample",
                    "haste",
                    "ward",
                    "hexproof",
                    "lifelink",
                    "indestructible",
                    "double strike",
                    "first strike",
                ];
                let good_tags = GOOD_TAGS.iter().any(|t| has_tag(t));
                let text = card.rules_text().to_lowercase();
                let good_keywords = GOOD_KEYWORDS.iter().any(|kw| text.contains(kw));

                if !good_tags && !good_keywords {
                    score -= 4.0; // Penalize big dumb vanilla creatures
                }
            }
        }

        // 5. Minor Synergy
        if has_tag("combat_trick") {
            score -= 1.0;
        }
        if has_tag("protection") {
            score += 1.0;
        }

        // The inputs are finite, so clamp matches Python's max(40, min(68, score)).
        score.clamp(40.0, 68.0)
    }
}

/// Python: `SealedVariant`. One deck build: the main deck as name to copy count.
/// Counts keep insertion order, as Python dicts do.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SealedVariant {
    pub name: String,
    pub main_deck_counts: IndexMap<String, i64>,
}

impl SealedVariant {
    /// Python: `SealedVariant(name)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            main_deck_counts: IndexMap::new(),
        }
    }

    /// Python: `add_card(card_name, count)`.
    pub fn add_card(&mut self, card_name: &str, count: i64) {
        *self
            .main_deck_counts
            .entry(card_name.to_owned())
            .or_insert(0) += count;
    }

    /// Python: `remove_card(card_name, count)`. Drops the name once its count
    /// reaches zero or below.
    pub fn remove_card(&mut self, card_name: &str, count: i64) {
        let Some(current) = self.main_deck_counts.get_mut(card_name) else {
            return;
        };
        *current -= count;
        if *current <= 0 {
            self.main_deck_counts.shift_remove(card_name);
        }
    }
}

/// One variant as read from the saved file (Python: `SealedVariant.from_dict`).
#[derive(Deserialize)]
struct VariantFileIn {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    main_deck_counts: IndexMap<String, i64>,
}

/// The saved session file, read side.
#[derive(Deserialize)]
struct SessionFileIn {
    session_id: Option<String>,
    active_variant_name: Option<String>,
    #[serde(default)]
    variants: IndexMap<String, VariantFileIn>,
}

/// The saved session file, write side. Same keys and order as Python's
/// `save_session` dict.
#[derive(Serialize)]
struct SessionFileOut<'a> {
    session_id: &'a str,
    active_variant_name: &'a str,
    variants: &'a IndexMap<String, SealedVariant>,
}

/// Python: `SealedSession`. The master pool plus the named builds.
#[derive(Debug, Clone, PartialEq)]
pub struct SealedSession {
    pub session_id: String,
    pub master_pool: Vec<Card>,
    pub variants: IndexMap<String, SealedVariant>,
    /// Empty when no variant is active.
    pub active_variant_name: String,
    /// Copies owned, per card name (Python: `_pool_inventory`).
    pool_inventory: IndexMap<String, i64>,
}

impl SealedSession {
    /// Python: `SealedSession(session_id)`.
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            master_pool: Vec::new(),
            variants: IndexMap::new(),
            active_variant_name: String::new(),
            pool_inventory: IndexMap::new(),
        }
    }

    /// Python: `load_pool(raw_pool)`. Replaces the pool and its inventory, and
    /// creates "Build 1" when there are no variants yet.
    pub fn load_pool(&mut self, raw_pool: Vec<Card>) {
        self.pool_inventory.clear();
        for card in &raw_pool {
            if let Some(name) = card.name.as_deref().filter(|n| !n.is_empty()) {
                *self.pool_inventory.entry(name.to_owned()).or_insert(0) += card.count_or_one();
            }
        }
        self.master_pool = raw_pool;

        if self.variants.is_empty() {
            self.create_variant("Build 1", None);
        }
    }

    /// Python: `create_variant(name, copy_from)`. Adds " (n)" to the name until
    /// it is unused, makes the new variant active, and copies `copy_from` when
    /// that variant exists.
    pub fn create_variant(&mut self, name: &str, copy_from: Option<&str>) {
        let mut unique = name.to_owned();
        let mut counter = 1;
        while self.variants.contains_key(&unique) {
            unique = format!("{name} ({counter})");
            counter += 1;
        }

        let mut variant = SealedVariant::new(unique.clone());
        if let Some(source) = copy_from
            .filter(|c| !c.is_empty())
            .and_then(|c| self.variants.get(c))
        {
            variant.main_deck_counts = source.main_deck_counts.clone();
        }

        self.variants.insert(unique.clone(), variant);
        self.active_variant_name = unique;
    }

    /// Python: `delete_variant(name)`. Keeps at least one variant. Deleting the
    /// active variant makes the first remaining one active.
    pub fn delete_variant(&mut self, name: &str) {
        if self.variants.contains_key(name) && self.variants.len() > 1 {
            self.variants.shift_remove(name);
            if self.active_variant_name == name {
                self.active_variant_name = self.variants.keys().next().cloned().unwrap_or_default();
            }
        }
    }

    /// Python: `rename_variant(old_name, new_name)`. Returns `false` when the old
    /// name is missing or the new name is taken. A renamed variant moves to the
    /// end of the order, as a popped and re-added dict key does.
    pub fn rename_variant(&mut self, old_name: &str, new_name: &str) -> bool {
        if !self.variants.contains_key(old_name) || self.variants.contains_key(new_name) {
            return false;
        }
        let Some(mut variant) = self.variants.shift_remove(old_name) else {
            return false;
        };
        variant.name = new_name.to_owned();
        self.variants.insert(new_name.to_owned(), variant);
        if self.active_variant_name == old_name {
            self.active_variant_name = new_name.to_owned();
        }
        true
    }

    /// The pool name a card resolves to. Python tries the exact name first, then
    /// the first inventory name that starts with "`<name> //`" (a DFC imported
    /// with only its front face).
    fn inventory_name_for(&self, card_name: &str) -> Option<String> {
        if self.pool_inventory.contains_key(card_name) {
            return Some(card_name.to_owned());
        }
        let prefix = format!("{card_name} //");
        self.pool_inventory
            .keys()
            .find(|key| key.starts_with(prefix.as_str()))
            .cloned()
    }

    /// Python: `move_to_main(card_name, count)`. Basic lands are unlimited. Any
    /// other card is limited by its pool count. Returns whether it was added.
    pub fn move_to_main(&mut self, card_name: &str, count: i64) -> bool {
        if self.active_variant_name.is_empty() {
            return false;
        }
        let is_basic = BASIC_LANDS.contains(&card_name);
        let actual_name = if is_basic {
            card_name.to_owned()
        } else {
            match self.inventory_name_for(card_name) {
                Some(name) => name,
                None => return false,
            }
        };

        let max_available = self.pool_inventory.get(&actual_name).copied().unwrap_or(0);
        let Some(variant) = self.variants.get_mut(&self.active_variant_name) else {
            return false;
        };
        let current_in_main = variant
            .main_deck_counts
            .get(&actual_name)
            .copied()
            .unwrap_or(0);

        if is_basic || current_in_main + count <= max_available {
            variant.add_card(&actual_name, count);
            true
        } else {
            false
        }
    }

    /// Python: `move_to_sideboard(card_name, count)`. Removes copies from the
    /// active main deck.
    pub fn move_to_sideboard(&mut self, card_name: &str, count: i64) {
        if self.active_variant_name.is_empty() {
            return;
        }
        let actual_name = self
            .inventory_name_for(card_name)
            .unwrap_or_else(|| card_name.to_owned());
        if let Some(variant) = self.variants.get_mut(&self.active_variant_name) {
            variant.remove_card(&actual_name, count);
        }
    }

    /// Python: `get_active_deck_lists()`. Returns `(main, sideboard)` as cards
    /// with `count` set. Main cards come from the pool when it has them, or as
    /// basic-land stubs. The sideboard holds the copies not in the main deck.
    pub fn get_active_deck_lists(&self) -> (Vec<Card>, Vec<Card>) {
        let Some(variant) = self.variants.get(&self.active_variant_name) else {
            return (Vec::new(), Vec::new());
        };

        // First pool entry per name, as Python's `card_prototypes`.
        let mut prototypes: IndexMap<&str, &Card> = IndexMap::new();
        for card in &self.master_pool {
            if let Some(name) = card.name.as_deref().filter(|n| !n.is_empty()) {
                prototypes.entry(name).or_insert(card);
            }
        }

        let mut main_deck = Vec::new();
        for (name, &count) in &variant.main_deck_counts {
            if let Some(prototype) = prototypes.get(name.as_str()) {
                let mut card = (*prototype).clone();
                card.count = Some(count);
                main_deck.push(card);
            } else if BASIC_LANDS.contains(&name.as_str()) {
                main_deck.push(basic_land_stub(name, count));
            }
        }

        let mut sideboard = Vec::new();
        for (name, &total) in &self.pool_inventory {
            let remaining = total - variant.main_deck_counts.get(name).copied().unwrap_or(0);
            if remaining > 0
                && let Some(prototype) = prototypes.get(name.as_str())
            {
                let mut card = (*prototype).clone();
                card.count = Some(remaining);
                sideboard.push(card);
            }
        }

        (main_deck, sideboard)
    }

    /// Python: `save_session()`. Writes `sealed_<session_id>.json` into
    /// `temp_folder`. Returns `false` and logs the error when the write fails,
    /// as Python does.
    pub fn save_session(&self, temp_folder: &Path) -> bool {
        let path = temp_folder.join(format!("sealed_{}.json", self.session_id));
        let data = SessionFileOut {
            session_id: &self.session_id,
            active_variant_name: &self.active_variant_name,
            variants: &self.variants,
        };
        let result = to_pretty_json(&data)
            .map_err(std::io::Error::other)
            .and_then(|json| fs::write(&path, json));
        match result {
            Ok(()) => true,
            Err(error) => {
                log::error!("Failed to save sealed session: {error}");
                false
            }
        }
    }

    /// Python: `SealedSession.load_session(session_id, raw_pool)`. Returns `None`
    /// when the file is missing, unreadable, malformed, or belongs to another
    /// session id. Restored counts are capped at the pool's copies, except basic
    /// lands, which are unlimited.
    pub fn load_session(
        session_id: &str,
        raw_pool: Vec<Card>,
        temp_folder: &Path,
    ) -> Option<SealedSession> {
        let path = temp_folder.join(format!("sealed_{session_id}.json"));
        let text = fs::read_to_string(path).ok()?;
        let data: SessionFileIn = serde_json::from_str(&text).ok()?;
        if data.session_id.as_deref() != Some(session_id) {
            return None;
        }

        let mut session = SealedSession::new(session_id);
        session.load_pool(raw_pool);
        session.active_variant_name = data.active_variant_name.unwrap_or_default();

        for (key, saved) in data.variants {
            let mut variant =
                SealedVariant::new(saved.name.unwrap_or_else(|| "Unnamed Variant".to_owned()));
            variant.main_deck_counts = saved
                .main_deck_counts
                .into_iter()
                .filter_map(|(name, count)| {
                    if BASIC_LANDS.contains(&name.as_str()) {
                        Some((name, count))
                    } else {
                        let owned = *session.pool_inventory.get(&name)?;
                        Some((name, count.min(owned)))
                    }
                })
                .collect();
            session.variants.insert(key, variant);
        }
        Some(session)
    }
}

/// The stub Python builds for a basic land that is not in the pool.
fn basic_land_stub(name: &str, count: i64) -> Card {
    Card {
        name: Some(name.to_owned()),
        cmc: 0.0,
        types: vec!["Land".to_owned(), "Basic".to_owned()],
        count: Some(count),
        ..Card::default()
    }
}

/// The advisor functions the shell generator needs. Python defines them in
/// `src/advisor/deck_scorer.py` and `src/advisor/deck_builder.py`, which are not
/// ported yet. Once they are, an implementation of this trait wraps them.
pub trait ShellBuilders {
    /// Python: `identify_top_pairs(pool, metrics, tier_data)`. Ranked color
    /// pairs, best first. Empty means "none found".
    fn identify_top_pairs(
        &self,
        pool: &[Card],
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
    ) -> Vec<Vec<String>>;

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

    /// Python: the score from `calculate_holistic_score(...)`. The second
    /// element Python returns is unused here, so it is dropped.
    fn calculate_holistic_score(
        &self,
        deck: &[Card],
        colors: &[String],
        pool_size: usize,
        metrics: &dyn SetMetricsSource,
        tier_data: Option<&TierData>,
        splash_colors: Option<&[String]>,
    ) -> f64;
}

/// Adds each named card of a generated deck to `variant`.
fn add_deck_cards(variant: &mut SealedVariant, deck: &[Card]) {
    for card in deck {
        let Some(name) = card.name.as_deref() else {
            continue;
        };
        variant.add_card(name, card.count_or_one());
    }
}

/// Python: `generate_sealed_shells(session, metrics, tier_data)`. Builds up to
/// three shells from the master pool and stores them as variants. A pool of
/// fewer than 40 cards leaves the session unchanged.
pub fn generate_sealed_shells<B: ShellBuilders + ?Sized>(
    session: &mut SealedSession,
    metrics: &dyn SetMetricsSource,
    tier_data: Option<&TierData>,
    builders: &B,
) {
    let pool = session.master_pool.clone();
    if pool.len() < 40 {
        return;
    }
    let pool_size = pool.len();

    session.variants.clear();
    let mut top_pairs = builders.identify_top_pairs(&pool, metrics, tier_data);
    if top_pairs.is_empty() {
        top_pairs = vec![vec!["W".to_owned(), "U".to_owned()]];
    }
    let primary_pair = top_pairs[0].clone();

    // 1. Safe 2-Color
    let con_deck = builders.build_variant_consistency(&pool, &primary_pair, metrics, tier_data);
    if !con_deck.is_empty() {
        let score = builders.calculate_holistic_score(
            &con_deck,
            &primary_pair,
            pool_size,
            metrics,
            tier_data,
            None,
        );
        let name = format!("Safe 2-Color ({}) [{score:.0}]", primary_pair.concat());
        let mut variant = SealedVariant::new(name.clone());
        add_deck_cards(&mut variant, &con_deck);
        session.variants.insert(name.clone(), variant);
        session.active_variant_name = name;
    }

    // 2. Greedy Splash
    let (greedy_deck, splash_color) =
        builders.build_variant_greedy(&pool, &primary_pair, metrics, tier_data);
    if let Some(splash) = splash_color.filter(|s| !s.is_empty())
        && !greedy_deck.is_empty()
    {
        let mut target_colors = primary_pair.clone();
        target_colors.push(splash.clone());
        let splash_colors = [splash.clone()];
        let score = builders.calculate_holistic_score(
            &greedy_deck,
            &target_colors,
            pool_size,
            metrics,
            tier_data,
            Some(&splash_colors),
        );
        let name = format!("Greedy Splash (+{splash}) [{score:.0}]");
        let mut variant = SealedVariant::new(name.clone());
        add_deck_cards(&mut variant, &greedy_deck);
        session.variants.insert(name, variant);
    }

    // 3. Aggro / Tempo
    let secondary_pair = if top_pairs.len() > 1 {
        top_pairs[1].clone()
    } else {
        primary_pair.clone()
    };
    let tempo_deck = builders.build_variant_curve(&pool, &secondary_pair, metrics, tier_data);
    if !tempo_deck.is_empty() {
        let score = builders.calculate_holistic_score(
            &tempo_deck,
            &secondary_pair,
            pool_size,
            metrics,
            tier_data,
            None,
        );
        let name = format!("Aggro Curve ({}) [{score:.0}]", secondary_pair.concat());
        if !session.variants.contains_key(&name) {
            let mut variant = SealedVariant::new(name.clone());
            add_deck_cards(&mut variant, &tempo_deck);
            session.variants.insert(name, variant);
        }
    }

    if session.variants.is_empty() {
        session.create_variant("Empty Build", None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// A card from a JSON object, as the dict-based Python tests build them.
    fn card(value: Value) -> Card {
        serde_json::from_value(value).unwrap()
    }

    fn named(name: &str, count: i64) -> Card {
        Card {
            name: Some(name.to_owned()),
            count: Some(count),
            ..Card::default()
        }
    }

    /// Metrics that return one fixed value, as in the Python test.
    struct FixedMetrics;

    impl SetMetricsSource for FixedMetrics {
        fn get_metrics(&self, _color: &str, _field: &str) -> (f64, f64) {
            (55.0, 4.0)
        }

        fn get_sample_count(&self, _color: &str, _field: &str) -> i64 {
            0
        }
    }

    /// Builders that return fixed results, so the naming and wiring of
    /// [`generate_sealed_shells`] can be checked without the advisor code.
    struct FakeBuilders {
        pairs: Vec<Vec<String>>,
        splash: Option<String>,
        score: f64,
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    impl FakeBuilders {
        fn standard() -> Self {
            Self {
                pairs: vec![strings(&["G", "R"]), strings(&["W", "U"])],
                splash: Some("B".to_owned()),
                score: 61.4,
            }
        }
    }

    impl ShellBuilders for FakeBuilders {
        fn identify_top_pairs(
            &self,
            _pool: &[Card],
            _metrics: &dyn SetMetricsSource,
            _tier_data: Option<&TierData>,
        ) -> Vec<Vec<String>> {
            self.pairs.clone()
        }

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
                pool.iter().skip(23).take(17).cloned().collect(),
                self.splash.clone(),
            )
        }

        fn build_variant_curve(
            &self,
            pool: &[Card],
            _colors: &[String],
            _metrics: &dyn SetMetricsSource,
            _tier_data: Option<&TierData>,
        ) -> Vec<Card> {
            pool.iter().take(16).cloned().collect()
        }

        fn calculate_holistic_score(
            &self,
            _deck: &[Card],
            _colors: &[String],
            _pool_size: usize,
            _metrics: &dyn SetMetricsSource,
            _tier_data: Option<&TierData>,
            _splash_colors: Option<&[String]>,
        ) -> f64 {
            self.score
        }
    }

    fn forty_card_pool() -> Vec<Card> {
        (0..40)
            .map(|i| {
                card(json!({
                    "name": format!("GR Card {i}"),
                    "colors": ["G", "R"],
                    "cmc": 2,
                    "types": ["Creature"],
                    "deck_colors": {"All Decks": {"gihwr": 55.0}},
                }))
            })
            .collect()
    }

    /// Python: `test_load_session_clamps_restored_counts_to_pool`.
    #[test]
    fn load_session_clamps_restored_counts_to_pool() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = SealedSession::new("shared_slot");
        session.load_pool(vec![named("Shared", 2), Card::named("Gone")]);
        session.move_to_main("Shared", 2);
        session.move_to_main("Gone", 1);
        session.move_to_main("Forest", 17);
        session.create_variant("Copy", Some("Build 1"));
        assert!(session.save_session(dir.path()));

        let restored =
            SealedSession::load_session("shared_slot", vec![named("Shared", 1)], dir.path())
                .unwrap();

        assert!(!restored.variants.is_empty());
        for variant in restored.variants.values() {
            let expected: IndexMap<String, i64> =
                [("Shared".to_owned(), 1), ("Forest".to_owned(), 17)]
                    .into_iter()
                    .collect();
            assert_eq!(variant.main_deck_counts, expected);
        }
    }

    /// Python: `test_heuristic_evaluator`.
    #[test]
    fn heuristic_evaluator_scores_match_python() {
        let premium_removal = card(json!({"rarity": "uncommon", "cmc": 2, "tags": ["removal"]}));
        assert_eq!(HeuristicEvaluator::evaluate(&premium_removal), 60.0);

        let vanilla_beater =
            card(json!({"rarity": "common", "cmc": 6, "types": ["Creature"], "tags": []}));
        assert_eq!(HeuristicEvaluator::evaluate(&vanilla_beater), 48.0);

        let evasion_threat = card(json!({
            "rarity": "rare",
            "cmc": 3,
            "types": ["Creature"],
            "tags": ["evasion"],
        }));
        assert_eq!(HeuristicEvaluator::evaluate(&evasion_threat), 61.5);
    }

    #[test]
    fn heuristic_base_scores_and_unknown_rarity() {
        assert_eq!(HeuristicEvaluator::base_score("mythic"), 60.0);
        assert_eq!(HeuristicEvaluator::base_score("special"), 52.0);
        // A missing rarity reads as "common" in Python, and as "" here. Both use 52.
        let bare = card(json!({"cmc": 0}));
        assert_eq!(HeuristicEvaluator::evaluate(&bare), 52.0);
    }

    /// A big creature keeps its score when its text names a keyword.
    #[test]
    fn big_creature_with_keyword_is_not_penalized() {
        let plain = card(json!({"rarity": "common", "cmc": 5, "types": ["Creature"]}));
        assert_eq!(HeuristicEvaluator::evaluate(&plain), 48.0);

        let trample = card(json!({
            "rarity": "common",
            "cmc": 5,
            "types": ["Creature"],
            "oracle_text": "Trample",
        }));
        assert_eq!(HeuristicEvaluator::evaluate(&trample), 52.0);
    }

    #[test]
    fn heuristic_scores_clamp_to_range() {
        let low = card(
            json!({"rarity": "common", "cmc": 7, "types": ["Creature"], "tags": ["combat_trick"]}),
        );
        assert_eq!(HeuristicEvaluator::evaluate(&low), 47.0);

        let high = card(json!({
            "rarity": "mythic",
            "cmc": 1,
            "types": ["Creature"],
            "tags": ["removal", "card_advantage", "evasion", "protection"],
        }));
        assert_eq!(HeuristicEvaluator::evaluate(&high), 68.0);
    }

    /// Python: `test_sealed_session_variant_management`.
    #[test]
    fn session_variant_management() {
        let mut session = SealedSession::new("test_id");
        session.load_pool(vec![
            named("Card A", 2),
            card(json!({"name": "Plains", "types": ["Basic", "Land"]})),
        ]);

        assert_eq!(session.variants.len(), 1);
        assert!(session.variants.contains_key("Build 1"));

        assert!(session.move_to_main("Card A", 1));
        assert_eq!(session.variants["Build 1"].main_deck_counts["Card A"], 1);
        assert!(session.move_to_main("Card A", 1));
        assert!(!session.move_to_main("Card A", 1));
        assert!(session.move_to_main("Plains", 17));

        let (main, sideboard) = session.get_active_deck_lists();
        assert_eq!(main.iter().map(|c| c.count_or_one()).sum::<i64>(), 19);
        assert!(sideboard.is_empty());
    }

    #[test]
    fn create_variant_suffixes_duplicate_names_and_copies_source() {
        let mut session = SealedSession::new("s");
        session.load_pool(vec![named("A", 4)]);
        session.move_to_main("A", 2);

        session.create_variant("Build 1", None);
        assert_eq!(session.active_variant_name, "Build 1 (1)");
        session.create_variant("Build 1", None);
        assert_eq!(session.active_variant_name, "Build 1 (2)");

        // "Build 1" holds two copies of A, so a copy keeps them.
        session.create_variant("Copy", Some("Build 1"));
        assert_eq!(session.variants["Copy"].main_deck_counts["A"], 2);
        // A source that does not exist gives an empty build.
        session.create_variant("Fresh", Some("Missing"));
        assert!(session.variants["Fresh"].main_deck_counts.is_empty());
        // An empty source name is not a source, even if such a variant exists.
        session.create_variant("", None);
        session.create_variant("Blank", Some(""));
        assert!(session.variants["Blank"].main_deck_counts.is_empty());
    }

    #[test]
    fn delete_keeps_one_variant_and_reactivates_first() {
        let mut session = SealedSession::new("s");
        session.load_pool(vec![named("A", 1)]);
        session.create_variant("Second", None);
        session.delete_variant("Build 1");
        assert_eq!(session.variants.keys().collect::<Vec<_>>(), ["Second"]);

        session.delete_variant("Second");
        assert_eq!(session.variants.len(), 1);
    }

    #[test]
    fn deleting_the_active_variant_selects_the_first_remaining() {
        let mut session = SealedSession::new("s");
        session.load_pool(vec![named("A", 1)]);
        session.create_variant("Second", None);
        session.create_variant("Third", None);
        // Python picks `list(keys())[0]`, which is the first variant in order.
        session.delete_variant("Third");
        assert_eq!(session.active_variant_name, "Build 1");
        session.active_variant_name = "Second".to_owned();
        session.delete_variant("Second");
        assert_eq!(session.active_variant_name, "Build 1");
    }

    #[test]
    fn rename_moves_variant_to_end_and_follows_active() {
        let mut session = SealedSession::new("s");
        session.load_pool(vec![named("A", 1)]);
        session.create_variant("Second", None);

        assert!(session.rename_variant("Build 1", "Renamed"));
        assert_eq!(
            session.variants.keys().collect::<Vec<_>>(),
            ["Second", "Renamed"]
        );
        assert_eq!(session.variants["Renamed"].name, "Renamed");
        assert_eq!(session.active_variant_name, "Second");

        session.active_variant_name = "Renamed".to_owned();
        assert!(!session.rename_variant("Renamed", "Second"));
        assert!(!session.rename_variant("Missing", "New"));
        assert!(session.rename_variant("Renamed", "Other"));
        assert_eq!(session.active_variant_name, "Other");
    }

    #[test]
    fn dfc_front_face_resolves_to_full_pool_name() {
        let mut session = SealedSession::new("s");
        session.load_pool(vec![named("Fire // Ice", 1)]);
        assert!(session.move_to_main("Fire", 1));
        assert_eq!(
            session.variants["Build 1"]
                .main_deck_counts
                .keys()
                .collect::<Vec<_>>(),
            ["Fire // Ice"]
        );
        assert!(!session.move_to_main("Fire", 1));
        assert!(!session.move_to_main("Missing", 1));
    }

    #[test]
    fn basic_lands_are_unlimited_and_stub_when_not_in_pool() {
        let mut session = SealedSession::new("s");
        session.load_pool(vec![named("A", 1)]);
        assert!(session.move_to_main("Forest", 17));
        let (main, sideboard) = session.get_active_deck_lists();
        assert_eq!(main.len(), 1);
        assert_eq!(main[0].name.as_deref(), Some("Forest"));
        assert_eq!(main[0].types, ["Land", "Basic"]);
        assert_eq!(main[0].count, Some(17));
        // The unused pool copy of A goes to the sideboard.
        assert_eq!(sideboard.len(), 1);
        assert_eq!(sideboard[0].name.as_deref(), Some("A"));
    }

    #[test]
    fn sideboard_lists_copies_not_in_main() {
        let mut session = SealedSession::new("s");
        session.load_pool(vec![named("A", 3), named("B", 1)]);
        session.move_to_main("A", 2);

        let (main, sideboard) = session.get_active_deck_lists();
        assert_eq!(main[0].count, Some(2));
        assert_eq!(sideboard.len(), 2);
        assert_eq!(sideboard[0].count, Some(1));
        assert_eq!(sideboard[1].name.as_deref(), Some("B"));
    }

    #[test]
    fn move_to_sideboard_removes_copies_from_main() {
        let mut session = SealedSession::new("s");
        session.load_pool(vec![named("A", 2)]);
        session.move_to_main("A", 2);
        session.move_to_sideboard("A", 1);
        assert_eq!(session.variants["Build 1"].main_deck_counts["A"], 1);
        session.move_to_sideboard("A", 5);
        assert!(session.variants["Build 1"].main_deck_counts.is_empty());
    }

    #[test]
    fn no_active_variant_means_no_moves_and_empty_lists() {
        let mut session = SealedSession::new("s");
        assert!(!session.move_to_main("A", 1));
        session.move_to_sideboard("A", 1);
        assert_eq!(session.get_active_deck_lists(), (Vec::new(), Vec::new()));
    }

    #[test]
    fn load_session_rejects_other_ids_and_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(SealedSession::load_session("nothing", Vec::new(), dir.path()).is_none());

        let mut session = SealedSession::new("first");
        session.load_pool(vec![named("A", 1)]);
        assert!(session.save_session(dir.path()));
        fs::copy(
            dir.path().join("sealed_first.json"),
            dir.path().join("sealed_second.json"),
        )
        .unwrap();
        assert!(SealedSession::load_session("second", Vec::new(), dir.path()).is_none());
    }

    #[test]
    fn saved_session_has_python_layout() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = SealedSession::new("layout");
        session.load_pool(vec![named("A", 1)]);
        session.move_to_main("A", 1);
        assert!(session.save_session(dir.path()));

        let text = fs::read_to_string(dir.path().join("sealed_layout.json")).unwrap();
        let expected = "{\n    \"session_id\": \"layout\",\n    \"active_variant_name\": \"Build 1\",\n    \"variants\": {\n        \"Build 1\": {\n            \"name\": \"Build 1\",\n            \"main_deck_counts\": {\n                \"A\": 1\n            }\n        }\n    }\n}";
        assert_eq!(text, expected);
    }

    #[test]
    fn save_session_reports_failure_when_folder_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let session = SealedSession::new("x");
        assert!(!session.save_session(&dir.path().join("missing")));
    }

    #[test]
    fn load_session_restores_basic_lands_uncapped() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("sealed_s.json"),
            r#"{"session_id": "s", "active_variant_name": "V",
                "variants": {"V": {"name": "V",
                    "main_deck_counts": {"Forest": 17, "Gone": 2}}}}"#,
        )
        .unwrap();
        let restored =
            SealedSession::load_session("s", vec![named("Gone", 1)], dir.path()).unwrap();
        assert_eq!(
            restored.variants["V"].main_deck_counts.get("Forest"),
            Some(&17)
        );
        assert_eq!(
            restored.variants["V"].main_deck_counts.get("Gone"),
            Some(&1)
        );
    }

    #[test]
    fn generate_shells_builds_three_named_variants() {
        let mut session = SealedSession::new("test_id");
        session.load_pool(forty_card_pool());

        generate_sealed_shells(&mut session, &FixedMetrics, None, &FakeBuilders::standard());

        let names: Vec<&String> = session.variants.keys().collect();
        assert_eq!(
            names,
            [
                "Safe 2-Color (GR) [61]",
                "Greedy Splash (+B) [61]",
                "Aggro Curve (WU) [61]",
            ]
        );
        assert_eq!(session.active_variant_name, "Safe 2-Color (GR) [61]");
        assert_eq!(
            session.variants["Safe 2-Color (GR) [61]"]
                .main_deck_counts
                .values()
                .sum::<i64>(),
            23
        );
    }

    #[test]
    fn small_pool_leaves_session_unchanged() {
        let mut session = SealedSession::new("s");
        session.load_pool(vec![named("A", 1)]);
        let before = session.clone();
        generate_sealed_shells(&mut session, &FixedMetrics, None, &FakeBuilders::standard());
        assert_eq!(session, before);
    }

    #[test]
    fn no_pairs_falls_back_to_white_blue() {
        let mut session = SealedSession::new("s");
        session.load_pool(forty_card_pool());
        let builders = FakeBuilders {
            pairs: Vec::new(),
            splash: None,
            score: 50.0,
        };
        generate_sealed_shells(&mut session, &FixedMetrics, None, &builders);
        assert!(session.variants.contains_key("Safe 2-Color (WU) [50]"));
        assert!(session.variants.contains_key("Aggro Curve (WU) [50]"));
    }

    #[test]
    fn single_pair_reuses_primary_for_aggro() {
        let mut session = SealedSession::new("s");
        session.load_pool(forty_card_pool());
        let builders = FakeBuilders {
            pairs: vec![strings(&["G", "R"])],
            splash: Some(String::new()),
            score: 50.0,
        };
        generate_sealed_shells(&mut session, &FixedMetrics, None, &builders);
        let names: Vec<&String> = session.variants.keys().collect();
        assert_eq!(names, ["Safe 2-Color (GR) [50]", "Aggro Curve (GR) [50]"]);
    }

    #[test]
    fn empty_builders_create_an_empty_build() {
        struct Nothing;
        impl ShellBuilders for Nothing {
            fn identify_top_pairs(
                &self,
                _: &[Card],
                _: &dyn SetMetricsSource,
                _: Option<&TierData>,
            ) -> Vec<Vec<String>> {
                Vec::new()
            }
            fn build_variant_consistency(
                &self,
                _: &[Card],
                _: &[String],
                _: &dyn SetMetricsSource,
                _: Option<&TierData>,
            ) -> Vec<Card> {
                Vec::new()
            }
            fn build_variant_greedy(
                &self,
                _: &[Card],
                _: &[String],
                _: &dyn SetMetricsSource,
                _: Option<&TierData>,
            ) -> (Vec<Card>, Option<String>) {
                (Vec::new(), None)
            }
            fn build_variant_curve(
                &self,
                _: &[Card],
                _: &[String],
                _: &dyn SetMetricsSource,
                _: Option<&TierData>,
            ) -> Vec<Card> {
                Vec::new()
            }
            fn calculate_holistic_score(
                &self,
                _: &[Card],
                _: &[String],
                _: usize,
                _: &dyn SetMetricsSource,
                _: Option<&TierData>,
                _: Option<&[String]>,
            ) -> f64 {
                0.0
            }
        }

        let mut session = SealedSession::new("s");
        session.load_pool(forty_card_pool());
        generate_sealed_shells(&mut session, &FixedMetrics, None, &Nothing);
        assert_eq!(session.variants.keys().collect::<Vec<_>>(), ["Empty Build"]);
        assert_eq!(session.active_variant_name, "Empty Build");
    }

    #[test]
    fn unnamed_cards_are_skipped_when_building_a_shell() {
        let mut variant = SealedVariant::new("v");
        add_deck_cards(&mut variant, &[Card::default(), named("Named", 2)]);
        assert_eq!(variant.main_deck_counts.len(), 1);
        assert_eq!(variant.main_deck_counts["Named"], 2);
    }
}
