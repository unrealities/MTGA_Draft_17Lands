//! Port of `src/dataset.py`: loading a 17Lands set file and looking cards up.
//!
//! Python hands out the same `dict` objects from several indexes. Here a card
//! is an `Arc<Card>` shared by `card_ratings` and the name index, so lookups
//! never copy a card and a dataset of thousands of cards loads without
//! per-lookup clones. `name -> card` and `name -> arena id` are `HashMap`s.
//!
//! Differences from Python:
//! - **No threads.** `start_resolution` starts a daemon thread and guards the
//!   state with an `RLock`. Here [`Dataset::resolve_pending`] does the same
//!   work synchronously on `&mut self` and returns whether anything changed
//!   (Python then calls `on_resolved`). The caller picks the thread and the
//!   lock (for example `Arc<Mutex<Dataset>>`) and passes the clock (`now`, in
//!   seconds, Python's `time.monotonic()`). The `_resolving` flag and the
//!   generation check have no use without the worker; [`Dataset::generation`]
//!   still counts invalidations.
//! - **IO is injected.** The MTGA SQLite lookup (`_resolve_unknown_id`) and the
//!   Scryfall request are the [`CardSource`] trait. No SQLite crate is
//!   available, so the database half is left to the caller;
//!   [`ScryfallHttp`] implements the web half with `ureq` (3 s timeout, only
//!   status 200 counts, as in Python). The `unknown_id_cache` stays here.
//! - `initialize_card_data` and `extract_types` live in `file_extractor.py`,
//!   which is not ported yet; private copies are used here.
//! - The in-place edits Python makes to a *shared* dataset card when it fixes
//!   up basic lands (`resolve_data_by_id`) are done on a copy instead.
//!   Readers see the same result because `get_data_by_id` applies the same fix.
//! - `get_ids_by_name(return_int=True)` is [`Dataset::get_ids_by_name_as_int`],
//!   and `get_all_names` keeps first-seen order (Python returns a set order).
//!   Cards without a name are skipped there (Python raises `KeyError`).
//! - `open_file` returns `ErrorUnreadableFile` for a file that passes the
//!   integrity check but whose cards cannot be read as [`Card`]s (Python would
//!   raise). An empty `{}` card is not treated as falsy by the lookups.
//! - `custom_cards.json` is written with Python's layout (4-space indent,
//!   non-ASCII escaped), but card keys follow `Card`'s field order.
//! - `_load_custom_cache` skips an entry that is not a readable card.
//! - Dataset values are f64; `DeckColorStats` fields that are `null` count
//!   as missing.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};

use crate::card::{Card, DeckColorStats, SetFile};
use crate::constants::{
    CARD_TYPE_ARTIFACT, CARD_TYPE_CREATURE, CARD_TYPE_ENCHANTMENT, CARD_TYPE_INSTANT,
    CARD_TYPE_LAND, CARD_TYPE_PLANESWALKER, CARD_TYPE_SORCERY, COLOR_NAMES_DICT, DECK_COLORS,
    WIN_RATE_FIELDS_DICT, WIN_RATE_OPTIONS,
};
use crate::paths::Paths;
use crate::utils::{
    FileIntegrity, check_file_integrity, normalize_color_string, sanitize_card_name,
};

/// The six basic land names `get_data_by_id` fixes up (after dropping a
/// `Snow-Covered ` prefix).
const BASIC_COLORS: &[(&str, &str)] = &[
    ("Plains", "W"),
    ("Island", "U"),
    ("Swamp", "B"),
    ("Mountain", "R"),
    ("Forest", "G"),
    ("Wastes", "C"),
];

/// The basic names `resolve_data_by_id` knows, snow-covered ones included
/// (there is no snow-covered Wastes).
const RESOLVE_BASIC_COLORS: &[(&str, &str)] = &[
    ("Plains", "W"),
    ("Island", "U"),
    ("Swamp", "B"),
    ("Mountain", "R"),
    ("Forest", "G"),
    ("Wastes", "C"),
    ("Snow-Covered Plains", "W"),
    ("Snow-Covered Island", "U"),
    ("Snow-Covered Swamp", "B"),
    ("Snow-Covered Mountain", "R"),
    ("Snow-Covered Forest", "G"),
];

const SCRYFALL_COLLECTION_URL: &str = "https://api.scryfall.com/cards/collection";

/// Python `str.isdigit` for the ASCII digits that arena ids use.
fn py_isdigit(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn lookup_color(table: &[(&str, &'static str)], name: &str) -> Option<&'static str> {
    table.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

/// Where unknown arena ids get resolved from. Python reads the MTGA SQLite
/// database and then asks Scryfall; both are IO, so the caller supplies them.
pub trait CardSource {
    /// The card title for `grp_id` from the local MTGA database
    /// (`Dataset._resolve_unknown_id` after its cache check). `None` when
    /// there is no database or no match.
    fn lookup_arena_db(&mut self, _grp_id: &str) -> Option<String> {
        None
    }

    /// The `data` list of Scryfall's `/cards/collection` answer for these
    /// arena ids. A non-200 answer is `Ok(vec![])`; transport and parse
    /// failures are `Err` (Python logs them and moves on).
    fn scryfall_collection(&mut self, _arena_ids: &[i64]) -> Result<Vec<Value>, String> {
        Ok(Vec::new())
    }
}

/// A [`CardSource`] that knows nothing (no database, no network).
#[derive(Debug, Default, Clone, Copy)]
pub struct OfflineSource;

impl CardSource for OfflineSource {}

/// The Scryfall half of Python's resolution, over HTTP.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScryfallHttp;

impl CardSource for ScryfallHttp {
    fn scryfall_collection(&mut self, arena_ids: &[i64]) -> Result<Vec<Value>, String> {
        let identifiers: Vec<Value> = arena_ids.iter().map(|id| json!({"arena_id": id})).collect();
        let payload = json!({ "identifiers": identifiers });
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(3)))
            .http_status_as_error(false)
            .build();
        let agent: ureq::Agent = agent.into();
        let mut response = agent
            .post(SCRYFALL_COLLECTION_URL)
            .send_json(&payload)
            .map_err(|e| e.to_string())?;
        if response.status().as_u16() != 200 {
            return Ok(Vec::new());
        }
        let body: Value = response.body_mut().read_json().map_err(|e| e.to_string())?;
        Ok(body
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }
}

/// One row of [`Dataset::get_card_archetypes_by_field`]: Python's
/// `[name, colors, value, sample_count]` list.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchetypeStat {
    /// Guild or shard name; `""` for "All Decks".
    pub name: String,
    /// Deck color key such as `"WG"`.
    pub colors: String,
    pub value: f64,
    pub sample_count: f64,
}

/// A card as `initialize_card_data` leaves it: zeroed stats for every deck
/// color, a name, and defaults.
fn initialize_card_data(card: &mut Card) {
    let zero = || DeckColorStats {
        gihwr: Some(0.0),
        ohwr: Some(0.0),
        gpwr: Some(0.0),
        alsa: Some(0.0),
        iwd: Some(0.0),
        ata: Some(0.0),
        ngp: Some(0.0),
        ngoh: Some(0.0),
        gih: Some(0.0),
        gnswr: Some(0.0),
        ngnd: Some(0.0),
        gdwr: Some(0.0),
        ngd: Some(0.0),
        ..DeckColorStats::default()
    };
    card.deck_colors = DECK_COLORS
        .iter()
        .map(|color| ((*color).to_string(), zero()))
        .collect();
    if card.name.is_none() {
        card.name = Some("Unknown Card".to_string());
    }
}

/// Python `file_extractor.extract_types`.
fn extract_types(type_line: &str) -> Vec<String> {
    [
        CARD_TYPE_CREATURE,
        CARD_TYPE_PLANESWALKER,
        CARD_TYPE_LAND,
        CARD_TYPE_INSTANT,
        CARD_TYPE_SORCERY,
        CARD_TYPE_ENCHANTMENT,
        CARD_TYPE_ARTIFACT,
    ]
    .iter()
    .filter(|t| type_line.contains(**t))
    .map(|t| (*t).to_string())
    .collect()
}

/// Python `Dataset._card_metadata`: the card without its statistics.
fn card_metadata(card: &Card) -> Card {
    let mut metadata = card.clone();
    metadata.deck_colors.clear();
    metadata
}

/// The `resolve_data_by_id` finishing step for basic lands: make sure the
/// card has the `Basic` type and a color. Returns the same `Arc` when nothing
/// changes.
fn with_basic_land_fix(card: Arc<Card>) -> Arc<Card> {
    let Some(color) = lookup_color(RESOLVE_BASIC_COLORS, card.name_or_empty()) else {
        return card;
    };
    let types_ok = card.types.iter().any(|t| t == "Basic");
    if types_ok && !card.colors.is_empty() {
        return card;
    }
    let mut card = card;
    let inner = Arc::make_mut(&mut card);
    if !types_ok {
        inner.types = vec!["Land".to_string(), "Basic".to_string()];
    }
    if inner.colors.is_empty() {
        inner.colors = vec![color.to_string()];
    }
    card
}

/// Python `str(value)` for the JSON values a Scryfall answer holds.
fn py_str(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(other) => other.to_string(),
    }
}

/// Dataset: the active 17Lands set plus the cache of cards resolved by id.
#[derive(Debug)]
pub struct Dataset {
    loaded: bool,
    meta: Map<String, Value>,
    color_ratings: Map<String, Value>,
    card_ratings: IndexMap<String, Arc<Card>>,
    retrieve_unknown: bool,
    /// Python `db_path`: the MTGA install folder, for the caller's
    /// [`CardSource`].
    pub db_path: Option<PathBuf>,
    name_index: HashMap<String, Arc<Card>>,
    id_index: HashMap<String, String>,
    /// Python `unknown_id_cache`: arena id to the title the database gave
    /// (or the id itself when it did not know it).
    pub unknown_id_cache: HashMap<String, String>,
    fallback_ratings: IndexMap<String, Arc<Card>>,
    pending_ids: IndexSet<String>,
    retry_after: HashMap<String, f64>,
    retry_counts: HashMap<String, u32>,
    generation: u64,
    custom_cache_path: Option<PathBuf>,
    /// Python class attribute `skip_unresolved_ids`: drop cards whose name is
    /// still a bare numeric id.
    pub skip_unresolved_ids: bool,
}

impl Dataset {
    /// Failed lookups retry with backoff this many times, then wait for a
    /// dataset switch to re-queue them.
    pub const MAX_RESOLVE_ATTEMPTS: u32 = 10;

    /// Python `Dataset(retrieve_unknown, db_path)`. The custom card cache is
    /// `<Sets folder>/custom_cards.json`, loaded now.
    pub fn new(retrieve_unknown: bool, db_path: Option<PathBuf>, paths: &Paths) -> Self {
        let mut dataset = Self::detached(retrieve_unknown, db_path);
        dataset.custom_cache_path = Some(paths.sets_folder().join("custom_cards.json"));
        dataset.load_custom_cache();
        dataset
    }

    /// A dataset with no custom card cache file (nothing is read or written).
    pub fn detached(retrieve_unknown: bool, db_path: Option<PathBuf>) -> Self {
        Self {
            loaded: false,
            meta: Map::new(),
            color_ratings: Map::new(),
            card_ratings: IndexMap::new(),
            retrieve_unknown,
            db_path,
            name_index: HashMap::new(),
            id_index: HashMap::new(),
            unknown_id_cache: HashMap::new(),
            fallback_ratings: IndexMap::new(),
            pending_ids: IndexSet::new(),
            retry_after: HashMap::new(),
            retry_counts: HashMap::new(),
            generation: 0,
            custom_cache_path: None,
            skip_unresolved_ids: true,
        }
    }

    /// Number of times the resolution state was invalidated (`open_file`,
    /// `clear`).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The `meta` block of the loaded file (empty when none is loaded).
    pub fn meta(&self) -> &Map<String, Value> {
        &self.meta
    }

    /// Cards resolved by id that no dataset knows (`custom_cards.json`).
    pub fn fallback_ratings(&self) -> &IndexMap<String, Arc<Card>> {
        &self.fallback_ratings
    }

    /// Mutable access, for callers that seed the cache (Python pokes
    /// `_fallback_ratings` directly).
    pub fn fallback_ratings_mut(&mut self) -> &mut IndexMap<String, Arc<Card>> {
        &mut self.fallback_ratings
    }

    /// Arena ids waiting for resolution, in the order they were queued.
    pub fn pending_ids(&self) -> impl Iterator<Item = &str> {
        self.pending_ids.iter().map(String::as_str)
    }

    /// When `aid` may be retried (Python `_retry_after[aid]`), if it failed.
    pub fn retry_after(&self, aid: &str) -> Option<f64> {
        self.retry_after.get(aid).copied()
    }

    /// Python `_card_metadata`.
    pub fn card_metadata(card: &Card) -> Card {
        card_metadata(card)
    }

    fn remember(&mut self, aid: &str, card: Arc<Card>) {
        if self.loaded {
            self.card_ratings.insert(aid.to_string(), card);
        } else {
            self.fallback_ratings
                .insert(aid.to_string(), Arc::new(card_metadata(&card)));
        }
    }

    /// Caches a freshly built card and returns the version to hand out (basic
    /// lands fixed up). With a dataset, Python's later in-place fix also
    /// reaches the cached copy; without one the cached copy stays unfixed.
    fn store_new_card(&mut self, aid: &str, card: Card) -> Arc<Card> {
        let original = Arc::new(card);
        let fixed = with_basic_land_fix(original.clone());
        if self.loaded {
            self.remember(aid, fixed.clone());
        } else {
            self.remember(aid, original);
        }
        fixed
    }

    fn load_custom_cache(&mut self) {
        let Some(path) = &self.custom_cache_path else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(Value::Object(cached)) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        let mut ratings = IndexMap::new();
        for (key, value) in cached {
            let Value::Object(entry) = &value else {
                continue;
            };
            let numeric_name = match entry.get("name") {
                Some(Value::String(s)) => py_isdigit(s),
                Some(Value::Number(n)) => py_isdigit(&n.to_string()),
                _ => false,
            };
            if numeric_name {
                continue;
            }
            if let Ok(card) = serde_json::from_value::<Card>(value) {
                ratings.insert(key, Arc::new(card_metadata(&card)));
            }
        }
        self.fallback_ratings = ratings;
    }

    /// Python `_save_custom_cache`: atomic write, every failure ignored.
    pub fn save_custom_cache(&self) {
        let Some(path) = &self.custom_cache_path else {
            return;
        };
        let _ = self.write_custom_cache(path);
    }

    fn write_custom_cache(&self, path: &Path) -> io::Result<()> {
        let mut snapshot = Map::new();
        for (aid, card) in &self.fallback_ratings {
            snapshot.insert(aid.clone(), serde_json::to_value(&**card)?);
        }
        let mut buf = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
        serde::Serialize::serialize(&Value::Object(snapshot), &mut ser)?;
        let text = ascii_escape(&String::from_utf8_lossy(&buf));
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let mut tmp = tempfile::Builder::new().suffix(".tmp").tempfile_in(dir)?;
        tmp.write_all(text.as_bytes())?;
        tmp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    /// Python `clear`: drops the dataset and its derived caches. The fallback
    /// cache stays, as it mirrors `custom_cards.json`.
    pub fn clear(&mut self) {
        self.invalidate_resolution();
        self.loaded = false;
        self.meta.clear();
        self.color_ratings.clear();
        self.card_ratings.clear();
        self.name_index.clear();
        self.id_index.clear();
        self.unknown_id_cache.clear();
    }

    fn invalidate_resolution(&mut self) {
        self.generation += 1;
        self.pending_ids.clear();
        self.retry_after.clear();
        self.retry_counts.clear();
    }

    /// Python `_resolve_unknown_id`: a title for the id from the cache or the
    /// source; the id itself when nobody knows it.
    fn resolve_unknown_id(&mut self, grp_id: &str, source: &mut dyn CardSource) -> String {
        if let Some(cached) = self.unknown_id_cache.get(grp_id)
            && !py_isdigit(cached)
        {
            return cached.clone();
        }
        if let Some(name) = source.lookup_arena_db(grp_id)
            && !name.is_empty()
        {
            self.unknown_id_cache
                .insert(grp_id.to_string(), name.clone());
            return name;
        }
        self.unknown_id_cache
            .insert(grp_id.to_string(), grp_id.to_string());
        grp_id.to_string()
    }

    /// Python `open_file`: loads a dataset file. `Valid` on success.
    pub fn open_file(&mut self, file_location: &Path) -> io::Result<FileIntegrity> {
        if file_location.as_os_str().is_empty() {
            return Ok(FileIntegrity::ErrorMissingFile);
        }
        let (result, json_data) = check_file_integrity(file_location)?;
        if result != FileIntegrity::Valid {
            return Ok(result);
        }
        match serde_json::from_value::<SetFile>(json_data) {
            Ok(set) => {
                self.load_set_file(set);
                Ok(FileIntegrity::Valid)
            }
            Err(err) => {
                log::error!(
                    "Validation Failed: cards in {} are unreadable: {err}",
                    file_location.display()
                );
                Ok(FileIntegrity::ErrorUnreadableFile)
            }
        }
    }

    /// The part of `open_file` after validation: normalizes color keys,
    /// sanitizes names and builds the indexes. When two cards share a name the
    /// later one wins, as in Python.
    pub fn load_set_file(&mut self, set: SetFile) {
        let SetFile {
            meta,
            color_ratings,
            card_ratings,
        } = set;
        let color_ratings: Map<String, Value> = color_ratings
            .into_iter()
            .map(|(k, v)| (normalize_color_string(&k), v))
            .collect();

        let mut ratings = IndexMap::with_capacity(card_ratings.len());
        let mut name_index = HashMap::with_capacity(card_ratings.len());
        let mut id_index = HashMap::with_capacity(card_ratings.len());
        for (key, mut card) in card_ratings {
            if card
                .deck_colors
                .keys()
                .any(|k| normalize_color_string(k) != *k)
            {
                let old = std::mem::take(&mut card.deck_colors);
                card.deck_colors = old
                    .into_iter()
                    .map(|(k, v)| (normalize_color_string(&k), v))
                    .collect();
            }
            let card_name = sanitize_card_name(card.name_or_empty());
            if card_name.is_empty() {
                ratings.insert(key, Arc::new(card));
                continue;
            }
            card.name = Some(card_name.clone());
            let card = Arc::new(card);
            name_index.insert(card_name.clone(), card.clone());
            id_index.insert(card_name, key.clone());
            ratings.insert(key, card);
        }

        self.invalidate_resolution();
        self.name_index = name_index;
        self.id_index = id_index;
        self.meta = meta;
        self.color_ratings = color_ratings;
        self.card_ratings = ratings;
        self.loaded = true;
    }

    /// Dataset entry first, then the fallback cache (Python `a.get() or b.get()`).
    fn lookup(&self, aid: &str) -> Option<&Arc<Card>> {
        let primary = if self.loaded {
            &self.card_ratings
        } else {
            &self.fallback_ratings
        };
        primary.get(aid).or_else(|| self.fallback_ratings.get(aid))
    }

    /// Python `get_data_by_id`: cached cards only. Missing ids are queued for
    /// [`Dataset::resolve_pending`] when `retrieve_unknown` is on. Ids may be
    /// strings or numbers.
    pub fn get_data_by_id<T: ToString>(&mut self, id_list: &[T]) -> Vec<Arc<Card>> {
        let mut result = Vec::with_capacity(id_list.len());
        for arena_id in id_list {
            let aid = arena_id.to_string();
            let card = self.lookup(&aid).cloned();
            let unresolved = match &card {
                None => true,
                Some(c) => py_isdigit(c.name_or_empty()),
            };
            if unresolved && self.retrieve_unknown {
                self.pending_ids.insert(aid.clone());
            }
            if let Some(card) = card
                && (!unresolved || !self.skip_unresolved_ids)
            {
                // Prefer current statistics when this id was resolved in an
                // earlier session against a different dataset.
                let card = match self.name_index.get(card.name_or_empty()) {
                    Some(current) => current.clone(),
                    None => card,
                };
                let name = card.name_or_empty();
                let name = name.strip_prefix("Snow-Covered ").unwrap_or(name);
                let card = match lookup_color(BASIC_COLORS, name) {
                    Some(color) => {
                        let types_ok = card.types.len() == 2
                            && card.types[0] == "Land"
                            && card.types[1] == "Basic";
                        if types_ok && !card.colors.is_empty() {
                            card
                        } else {
                            let mut copy = (*card).clone();
                            copy.types = vec!["Land".to_string(), "Basic".to_string()];
                            if copy.colors.is_empty() {
                                copy.colors = vec![color.to_string()];
                            }
                            Arc::new(copy)
                        }
                    }
                    None => card,
                };
                result.push(card);
            } else if self.retrieve_unknown && !self.skip_unresolved_ids {
                // Diagnostic callers may show the raw id while its metadata is
                // pending; never persist that placeholder.
                let mut placeholder = Card {
                    name: Some(aid),
                    ..Card::default()
                };
                initialize_card_data(&mut placeholder);
                result.push(Arc::new(placeholder));
            }
        }
        result
    }

    /// Python `resolve_data_by_id`: blocking resolution through `source`.
    /// Never call it from a UI getter.
    pub fn resolve_data_by_id<T: ToString>(
        &mut self,
        id_list: &[T],
        source: &mut dyn CardSource,
    ) -> Vec<Arc<Card>> {
        let mut result_map: HashMap<String, Arc<Card>> = HashMap::new();
        let mut to_fetch: Vec<String> = Vec::new();

        for arena_id in id_list {
            let sid = arena_id.to_string();
            let card = self.lookup(&sid).cloned();
            if let Some(card) = card
                && !py_isdigit(card.name_or_empty())
            {
                let current = self
                    .name_index
                    .get(card.name_or_empty())
                    .cloned()
                    .unwrap_or(card);
                result_map.insert(sid, current);
            } else if self.retrieve_unknown {
                let display = self.resolve_unknown_id(&sid, source);
                if !display.is_empty()
                    && display != sid
                    && let Some(known) = self.name_index.get(&display)
                {
                    let matched = (**known).clone();
                    let stored = self.store_new_card(&sid, matched);
                    result_map.insert(sid, stored);
                } else if display == sid && py_isdigit(&sid) {
                    // The database failed completely: ask Scryfall.
                    if !to_fetch.contains(&sid) {
                        to_fetch.push(sid);
                    }
                } else {
                    // A local name that the 17Lands dataset lacks (day-one basics).
                    let is_basic = lookup_color(RESOLVE_BASIC_COLORS, &display).is_some();
                    let mut empty = Card {
                        name: Some(display.clone()),
                        types: if is_basic {
                            vec!["Land".to_string(), "Basic".to_string()]
                        } else {
                            Vec::new()
                        },
                        colors: lookup_color(RESOLVE_BASIC_COLORS, &display)
                            .map(|c| vec![c.to_string()])
                            .unwrap_or_default(),
                        image: Vec::new(),
                        ..Card::default()
                    };
                    initialize_card_data(&mut empty);
                    let stored = self.store_new_card(&sid, empty);
                    result_map.insert(sid, stored);
                }
            }
        }

        if !to_fetch.is_empty() {
            self.resolve_through_scryfall(&mut to_fetch, &mut result_map, source);
        }

        // The output keeps the order and duplicates of the input.
        let mut card_data = Vec::with_capacity(id_list.len());
        for arena_id in id_list {
            let sid = arena_id.to_string();
            let Some(card) = result_map.get(&sid) else {
                continue;
            };
            if py_isdigit(card.name_or_empty()) && self.skip_unresolved_ids {
                continue;
            }
            let fixed = with_basic_land_fix(card.clone());
            card_data.push(fixed);
        }
        card_data
    }

    /// The Scryfall fallback of `resolve_data_by_id`.
    fn resolve_through_scryfall(
        &mut self,
        to_fetch: &mut Vec<String>,
        result_map: &mut HashMap<String, Arc<Card>>,
        source: &mut dyn CardSource,
    ) {
        let chunks: Vec<Vec<String>> = to_fetch.chunks(75).map(<[String]>::to_vec).collect();
        let mut made_new_cache_entries = false;
        for chunk in chunks {
            let ids: Vec<i64> = chunk.iter().filter_map(|a| a.parse().ok()).collect();
            let data = match source.scryfall_collection(&ids) {
                Ok(data) => data,
                Err(err) => {
                    log::error!("Scryfall bulk resolve failed: {err}");
                    continue;
                }
            };
            for entry in data {
                let aid = py_str(entry.get("arena_id"));
                let name = entry
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .split(" // ")
                    .next()
                    .unwrap_or("")
                    .to_string();
                let type_line = entry.get("type_line").and_then(Value::as_str).unwrap_or("");
                let colors: Vec<String> = entry
                    .get("colors")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|c| c.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let cmc = entry
                    .get("cmc")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
                    .trunc();
                let is_basic = type_line.contains("Basic") && type_line.contains("Land");

                let stored = if let Some(known) = self.name_index.get(&name) {
                    let matched = (**known).clone();
                    self.store_new_card(&aid, matched)
                } else {
                    let mut types = extract_types(type_line);
                    if is_basic && !types.iter().any(|t| t == "Basic") {
                        types.push("Basic".to_string());
                    }
                    let mut empty = Card {
                        name: Some(name),
                        cmc,
                        mana_cost: entry
                            .get("mana_cost")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        types,
                        colors,
                        image: Vec::new(),
                        ..Card::default()
                    };
                    initialize_card_data(&mut empty);
                    self.store_new_card(&aid, empty)
                };
                made_new_cache_entries = true;
                to_fetch.retain(|a| *a != aid);
                result_map.insert(aid, stored);
            }
        }

        for aid in to_fetch.iter() {
            if !result_map.contains_key(aid) {
                let mut dummy = Card {
                    name: Some(aid.clone()),
                    image: Vec::new(),
                    ..Card::default()
                };
                initialize_card_data(&mut dummy);
                result_map.insert(aid.clone(), Arc::new(dummy));
            }
        }
        if made_new_cache_entries {
            self.save_custom_cache();
        }
    }

    /// Python `start_resolution` plus its worker, run synchronously: resolves
    /// the queued ids that are due at `now` (seconds, a monotonic clock) and
    /// publishes the results. Returns `true` when something resolved, which is
    /// when Python calls `on_resolved`. Failed ids back off 5, 10, 20, ...
    /// seconds (capped at 300) and are given up after
    /// [`Dataset::MAX_RESOLVE_ATTEMPTS`] tries until a dataset switch.
    pub fn resolve_pending(&mut self, now: f64, source: &mut dyn CardSource) -> bool {
        let ids: Vec<String> = self
            .pending_ids
            .iter()
            .filter(|aid| self.retry_after.get(*aid).copied().unwrap_or(0.0) <= now)
            .cloned()
            .collect();
        if ids.is_empty() {
            return false;
        }

        // Resolve against a private snapshot, like Python's resolver copy.
        let mut resolver = Dataset::detached(self.retrieve_unknown, self.db_path.clone());
        resolver.skip_unresolved_ids = self.skip_unresolved_ids;
        resolver.name_index = self.name_index.clone();
        resolver.unknown_id_cache = self.unknown_id_cache.clone();
        resolver.resolve_data_by_id(&ids, source);

        let mut changed = false;
        for aid in &ids {
            let resolved = resolver
                .fallback_ratings
                .get(aid)
                .filter(|card| !py_isdigit(card.name_or_empty()));
            if let Some(card) = resolved {
                let metadata = card_metadata(card);
                let shared = self
                    .name_index
                    .get(metadata.name_or_empty())
                    .cloned()
                    .unwrap_or_else(|| Arc::new(metadata.clone()));
                if self.loaded {
                    self.card_ratings.insert(aid.clone(), shared);
                }
                self.fallback_ratings
                    .insert(aid.clone(), Arc::new(metadata));
                self.pending_ids.shift_remove(aid);
                self.retry_after.remove(aid);
                self.retry_counts.remove(aid);
                changed = true;
            } else {
                let attempts = self.retry_counts.get(aid).copied().unwrap_or(0) + 1;
                self.retry_counts.insert(aid.clone(), attempts);
                let retry_at = if attempts >= Self::MAX_RESOLVE_ATTEMPTS {
                    f64::INFINITY
                } else {
                    now + (5.0 * 2f64.powi(attempts as i32 - 1)).min(300.0)
                };
                self.retry_after.insert(aid.clone(), retry_at);
            }
        }
        self.unknown_id_cache.extend(resolver.unknown_id_cache);
        if changed {
            self.save_custom_cache();
        }
        changed
    }

    /// Python `get_data_by_name`: cards with these names, skipping unknown ones.
    pub fn get_data_by_name<S: AsRef<str>>(&self, name_list: &[S]) -> Vec<Arc<Card>> {
        if !self.loaded {
            return Vec::new();
        }
        name_list
            .iter()
            .filter_map(|n| self.name_index.get(n.as_ref()).cloned())
            .collect()
    }

    /// Python `get_names_by_id`.
    pub fn get_names_by_id<T: ToString>(&mut self, id_list: &[T]) -> Vec<String> {
        self.get_data_by_id(id_list)
            .iter()
            .filter_map(|c| c.name.clone())
            .collect()
    }

    /// Python `get_ids_by_name(name_list, return_int=False)`.
    pub fn get_ids_by_name<S: AsRef<str>>(&self, name_list: &[S]) -> Vec<String> {
        if !self.loaded {
            return Vec::new();
        }
        name_list
            .iter()
            .filter_map(|n| self.id_index.get(n.as_ref()).cloned())
            .collect()
    }

    /// Python `get_ids_by_name(name_list, return_int=True)`. An id that is not
    /// a number is an error, as `int()` raises in Python.
    pub fn get_ids_by_name_as_int<S: AsRef<str>>(
        &self,
        name_list: &[S],
    ) -> Result<Vec<i64>, std::num::ParseIntError> {
        self.get_ids_by_name(name_list)
            .iter()
            .map(|id| id.parse())
            .collect()
    }

    /// Python `get_card_ratings`: arena id to card, in file order.
    pub fn get_card_ratings(&self) -> &IndexMap<String, Arc<Card>> {
        &self.card_ratings
    }

    /// Python `get_color_ratings`, keys normalized.
    pub fn get_color_ratings(&self) -> &Map<String, Value> {
        &self.color_ratings
    }

    /// Python `get_all_names`: every distinct card name, first-seen order.
    pub fn get_all_names(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        self.card_ratings
            .values()
            .filter_map(|c| c.name.as_deref())
            .filter(|n| seen.insert(*n))
            .map(str::to_string)
            .collect()
    }

    /// Python `get_card_archetypes_by_field`: the card's stat for `field` per
    /// archetype (All Decks first, then the colors of `COLOR_NAMES_DICT`),
    /// largest sample first.
    pub fn get_card_archetypes_by_field(&self, card_name: &str, field: &str) -> Vec<ArchetypeStat> {
        if !self.loaded || !WIN_RATE_OPTIONS.contains(&field) {
            return Vec::new();
        }
        let Some(card) = self.name_index.get(card_name) else {
            return Vec::new();
        };
        let Some(count_field) = WIN_RATE_FIELDS_DICT
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, c)| *c)
        else {
            return Vec::new();
        };
        let mut list = Vec::new();

        if let Some(all) = card.deck_colors.get("All Decks")
            && stat(all, field).unwrap_or(0.0) > 0.0
        {
            list.push(ArchetypeStat {
                name: String::new(),
                colors: "All Decks".to_string(),
                value: stat(all, field).unwrap_or(0.0),
                sample_count: stat(all, count_field).unwrap_or(0.0),
            });
        }
        for (color, name) in COLOR_NAMES_DICT {
            if let Some(spec) = card.deck_colors.get(*color)
                && stat(spec, field).unwrap_or(0.0) > 0.0
            {
                list.push(ArchetypeStat {
                    name: (*name).to_string(),
                    colors: (*color).to_string(),
                    value: stat(spec, field).unwrap_or(0.0),
                    sample_count: stat(spec, count_field).unwrap_or(0.0),
                });
            }
        }
        // Stable, so equal sample counts keep their order (as `reverse=True`).
        list.sort_by(|a, b| b.sample_count.total_cmp(&a.sample_count));
        list
    }
}

/// One numeric field of an archetype's stats by its data name.
pub fn stat(stats: &DeckColorStats, field: &str) -> Option<f64> {
    match field {
        "gihwr" => stats.gihwr,
        "ohwr" => stats.ohwr,
        "gpwr" => stats.gpwr,
        "gnswr" => stats.gnswr,
        "gdwr" => stats.gdwr,
        "alsa" => stats.alsa,
        "ata" => stats.ata,
        "iwd" => stats.iwd,
        "ngp" => stats.ngp,
        "ngoh" => stats.ngoh,
        "gih" => stats.gih,
        "ngnd" => stats.ngnd,
        "ngd" => stats.ngd,
        other => stats.extra.get(other).and_then(Value::as_f64),
    }
}

/// Python's `json.dump(ensure_ascii=True)`: non-ASCII characters can only be
/// inside strings, so escaping them over the whole text is safe.
fn ascii_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    #[derive(Default)]
    struct Mock {
        db: HashMap<String, String>,
        db_calls: usize,
        scryfall: VecDeque<Result<Vec<Value>, String>>,
        scryfall_calls: usize,
    }

    impl CardSource for Mock {
        fn lookup_arena_db(&mut self, grp_id: &str) -> Option<String> {
            self.db_calls += 1;
            self.db.get(grp_id).cloned()
        }
        fn scryfall_collection(&mut self, _ids: &[i64]) -> Result<Vec<Value>, String> {
            self.scryfall_calls += 1;
            self.scryfall.pop_front().unwrap_or(Ok(Vec::new()))
        }
    }

    fn recovered() -> Value {
        json!({"arena_id": 999, "name": "Recovered Card", "type_line": "Creature",
               "colors": ["G"], "cmc": 2, "mana_cost": "{1}{G}"})
    }

    fn name_of(cards: &[Arc<Card>]) -> Vec<&str> {
        cards.iter().map(|c| c.name_or_empty()).collect()
    }

    fn dataset() -> Dataset {
        Dataset::detached(true, None)
    }

    fn with_cards(entries: &[(&str, Card)]) -> Dataset {
        let mut ds = dataset();
        let set = SetFile {
            card_ratings: entries
                .iter()
                .map(|(k, c)| ((*k).to_string(), c.clone()))
                .collect(),
            ..SetFile::default()
        };
        ds.load_set_file(set);
        ds
    }

    // test_card_resolution.py::test_retry_without_log_growth (scryfall failures)
    #[test]
    fn retry_without_log_growth() {
        for failure in [Err("offline".to_string()), Ok(vec![])] {
            let mut ds = dataset();
            let mut src = Mock::default();
            src.scryfall.push_back(failure);
            src.scryfall.push_back(Ok(vec![recovered()]));
            assert!(ds.get_data_by_id(&[999]).is_empty());
            assert_eq!(src.scryfall_calls, 0);
            assert!(!ds.resolve_pending(100.0, &mut src));
            assert!(!ds.fallback_ratings.contains_key("999"));
            // Backing off: nothing due yet.
            assert!(!ds.resolve_pending(100.0, &mut src));
            assert_eq!(src.scryfall_calls, 1);
            assert!(ds.resolve_pending(105.0, &mut src));
            let got = ds.get_data_by_id(&[999, 999]);
            assert_eq!(name_of(&got), ["Recovered Card"; 2]);
            assert_eq!(src.scryfall_calls, 2);
        }
    }

    // test_card_resolution.py::test_legacy_numeric_cache_entries_are_retried
    #[test]
    fn legacy_numeric_cache_entries_are_retried() {
        let mut ds = dataset();
        ds.fallback_ratings
            .insert("999".into(), Arc::new(Card::named("999")));
        let mut src = Mock::default();
        src.scryfall.push_back(Ok(vec![recovered()]));
        assert!(ds.get_data_by_id(&[999]).is_empty());
        assert!(ds.resolve_pending(0.0, &mut src));
        assert_eq!(
            ds.get_data_by_id(&[999])[0].name_or_empty(),
            "Recovered Card"
        );
    }

    // test_card_resolution.py::test_cached_getter_never_queries_database
    #[test]
    fn cached_getter_never_queries_source() {
        let mut ds = dataset();
        assert!(ds.get_data_by_id(&[999]).is_empty());
        assert_eq!(ds.pending_ids().collect::<Vec<_>>(), ["999"]);
        assert!(ds.unknown_id_cache.is_empty());
    }

    // test_card_resolution.py::test_diagnostic_placeholder_is_not_cached
    #[test]
    fn diagnostic_placeholder_is_not_cached() {
        let mut ds = dataset();
        ds.skip_unresolved_ids = false;
        let got = ds.get_data_by_id(&[999]);
        assert_eq!(got[0].name_or_empty(), "999");
        assert!(got[0].deck_colors.contains_key("All Decks"));
        assert!(!ds.fallback_ratings.contains_key("999"));
    }

    // test_card_resolution.py::test_cached_alias_uses_current_dataset_statistics
    #[test]
    fn cached_alias_uses_current_dataset_statistics() {
        let old = Card {
            cmc: 2.0,
            ..Card::named("Known Card")
        };
        let current = Card {
            cmc: 3.0,
            ..Card::named("Known Card")
        };
        let mut ds = with_cards(&[("123", current.clone())]);
        ds.fallback_ratings.insert("999".into(), Arc::new(old));
        let got = ds.get_data_by_id(&[999]);
        assert_eq!(*got[0], current);
        assert!(Arc::ptr_eq(&got[0], &ds.card_ratings["123"]));
    }

    // test_card_resolution.py::test_resolution_preserves_existing_rating_snapshot
    #[test]
    fn resolution_adds_to_ratings_and_keeps_the_old_entries() {
        let mut ds = with_cards(&[("123", Card::named("Known Card"))]);
        let before = ds.card_ratings["123"].clone();
        let mut src = Mock::default();
        src.scryfall.push_back(Ok(vec![recovered()]));
        ds.get_data_by_id(&[999]);
        assert!(ds.resolve_pending(0.0, &mut src));
        assert!(Arc::ptr_eq(&before, &ds.card_ratings["123"]));
        assert_eq!(
            ds.get_card_ratings()["999"].name_or_empty(),
            "Recovered Card"
        );
    }

    // test_card_resolution.py::test_cached_basic_land_normalization_preserved
    #[test]
    fn cached_basic_land_normalization_preserved() {
        let raw = Card {
            types: vec!["Land".into()],
            ..Card::named("Snow-Covered Island")
        };
        let mut ds = with_cards(&[("123", raw)]);
        let card = ds.get_data_by_id(&[123]).remove(0);
        assert_eq!(card.types, ["Land", "Basic"]);
        assert_eq!(card.colors, ["U"]);
        assert!(ds.card_ratings["123"].colors.is_empty());
    }

    // test_card_resolution.py::test_retry_delay_increases_and_is_capped
    #[test]
    fn retry_delay_increases_and_is_capped() {
        let mut ds = dataset();
        let mut src = Mock::default();
        let mut clock = 100.0;
        ds.get_data_by_id(&[999]);
        for delay in [5.0, 10.0, 20.0, 40.0, 80.0, 160.0, 300.0, 300.0] {
            assert!(!ds.resolve_pending(clock, &mut src));
            assert_eq!(ds.retry_after("999"), Some(clock + delay));
            clock += delay;
        }
    }

    // test_card_resolution.py::test_load_cache_discards_legacy_failed_lookups
    #[test]
    fn load_cache_discards_legacy_failed_lookups() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), dir.path());
        std::fs::create_dir_all(paths.sets_folder()).unwrap();
        std::fs::write(
            paths.sets_folder().join("custom_cards.json"),
            r#"{"999": {"name": "999"}, "123": {"name": "Known Card"}, "7": 5}"#,
        )
        .unwrap();
        let loaded = Dataset::new(true, None, &paths);
        assert_eq!(loaded.fallback_ratings.len(), 1);
        assert_eq!(loaded.fallback_ratings["123"].name_or_empty(), "Known Card");
    }

    #[test]
    fn unreadable_custom_cache_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), dir.path());
        std::fs::create_dir_all(paths.sets_folder()).unwrap();
        std::fs::write(paths.sets_folder().join("custom_cards.json"), "[1, 2").unwrap();
        assert!(Dataset::new(true, None, &paths).fallback_ratings.is_empty());
        std::fs::write(paths.sets_folder().join("custom_cards.json"), "[1]").unwrap();
        assert!(Dataset::new(true, None, &paths).fallback_ratings.is_empty());
    }

    // test_card_resolution.py::test_clear_keeps_persisted_fallback
    #[test]
    fn clear_keeps_persisted_fallback() {
        let mut ds = dataset();
        ds.fallback_ratings.insert(
            "106526".into(),
            Arc::new(Card {
                types: vec!["Land".into(), "Basic".into()],
                colors: vec!["W".into()],
                ..Card::named("Plains")
            }),
        );
        ds.clear();
        assert_eq!(ds.get_data_by_id(&[106526])[0].name_or_empty(), "Plains");
        assert!(!ds.resolve_pending(0.0, &mut Mock::default()));
    }

    // test_card_resolution.py::test_resolver_gives_up_after_max_attempts
    #[test]
    fn resolver_gives_up_after_max_attempts() {
        let mut ds = dataset();
        let mut src = Mock::default();
        let mut clock = 100.0;
        ds.get_data_by_id(&[999]);
        for _ in 0..Dataset::MAX_RESOLVE_ATTEMPTS {
            ds.resolve_pending(clock, &mut src);
            clock += 1000.0;
        }
        assert_eq!(src.scryfall_calls as u32, Dataset::MAX_RESOLVE_ATTEMPTS);
        assert_eq!(ds.retry_after("999"), Some(f64::INFINITY));
        ds.resolve_pending(clock, &mut src);
        assert_eq!(src.scryfall_calls as u32, Dataset::MAX_RESOLVE_ATTEMPTS);
        // A dataset switch clears the bookkeeping and re-queues the id.
        ds.clear();
        ds.get_data_by_id(&[999]);
        ds.resolve_pending(clock, &mut src);
        assert_eq!(src.scryfall_calls as u32, Dataset::MAX_RESOLVE_ATTEMPTS + 1);
    }

    // test_card_resolution.py::test_resolved_alias_persists_metadata_but_not_ratings
    #[test]
    fn resolved_alias_persists_metadata_but_not_ratings() {
        for from_db in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let paths = Paths::new(dir.path(), dir.path());
            std::fs::create_dir_all(paths.sets_folder()).unwrap();
            let mut ds = Dataset::new(true, None, &paths);
            let mut current = Card {
                colors: vec!["G".into()],
                types: vec!["Creature".into()],
                cmc: 2.0,
                mana_cost: "{1}{G}".into(),
                ..Card::named("Recovered Card")
            };
            current.deck_colors.insert(
                "All Decks".into(),
                DeckColorStats {
                    gihwr: Some(63.0),
                    samples: Some(1000.0),
                    ..DeckColorStats::default()
                },
            );
            let mut ds2 = with_cards(&[("123", current.clone())]);
            std::mem::swap(&mut ds.loaded, &mut ds2.loaded);
            ds.card_ratings = ds2.card_ratings.clone();
            ds.name_index = ds2.name_index.clone();
            let mut src = Mock::default();
            if from_db {
                src.db.insert("999".into(), "Recovered Card".into());
            }
            src.scryfall.push_back(Ok(vec![recovered()]));

            ds.get_data_by_id(&[999]);
            assert!(ds.resolve_pending(0.0, &mut src));
            assert_eq!(*ds.get_data_by_id(&[999])[0], current);
            assert_eq!(src.scryfall_calls == 1, !from_db);
            assert!(ds.fallback_ratings["999"].deck_colors.is_empty());
            let saved: Value = serde_json::from_str(
                &std::fs::read_to_string(paths.sets_folder().join("custom_cards.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(saved["999"]["mana_cost"], "{1}{G}");
            assert_eq!(saved["999"]["deck_colors"], json!({}));
            assert_eq!(
                ds.card_ratings["123"].deck_colors["All Decks"].gihwr,
                Some(63.0)
            );

            ds.clear();
            let got = ds.get_data_by_id(&[999]);
            assert!(got[0].deck_colors.is_empty());
            assert!(!ds.resolve_pending(1000.0, &mut src));
            let mut reopened = Dataset::new(false, None, &paths);
            assert_eq!(reopened.get_data_by_id(&[999]), ds.get_data_by_id(&[999]));
        }
    }

    // test_dataset_extra.py::test_resolve_unknown_id
    #[test]
    fn resolve_unknown_id_uses_db_and_caches() {
        let mut ds = Dataset::detached(true, Some("/mock/path".into()));
        let mut src = Mock::default();
        src.db.insert("123".into(), "Lightning Bolt".into());
        assert_eq!(ds.resolve_unknown_id("123", &mut src), "Lightning Bolt");
        assert_eq!(ds.unknown_id_cache["123"], "Lightning Bolt");
        assert_eq!(ds.resolve_unknown_id("123", &mut src), "Lightning Bolt");
        assert_eq!(src.db_calls, 1);
    }

    // test_dataset_extra.py::test_resolve_unknown_id_no_db_dir / _db_corrupted
    #[test]
    fn resolve_unknown_id_without_a_database_returns_the_id() {
        let mut ds = Dataset::detached(true, Some("/fake/path".into()));
        assert_eq!(ds.resolve_unknown_id("999", &mut OfflineSource), "999");
        assert_eq!(ds.unknown_id_cache["999"], "999");
    }

    #[test]
    fn numeric_cache_entries_are_asked_again() {
        let mut ds = dataset();
        let mut src = Mock::default();
        assert_eq!(ds.resolve_unknown_id("5", &mut src), "5");
        src.db.insert("5".into(), "Island".into());
        assert_eq!(ds.resolve_unknown_id("5", &mut src), "Island");
    }

    // test_dataset_extra.py::test_get_data_by_id_scryfall_bulk_fallback
    #[test]
    fn scryfall_bulk_fallback_caches_and_saves() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), dir.path());
        std::fs::create_dir_all(paths.sets_folder()).unwrap();
        let mut ds = Dataset::new(true, None, &paths);
        let mut src = Mock::default();
        src.scryfall.push_back(Ok(vec![json!({
            "arena_id": 999, "name": "New Day 1 Card", "type_line": "Creature",
            "colors": ["G"], "cmc": 2, "mana_cost": "{1}{G}"})]));
        let result = ds.resolve_data_by_id(&["999"], &mut src);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].name_or_empty(), "New Day 1 Card");
        assert_eq!(result[0].types, ["Creature"]);
        assert_eq!(result[0].cmc, 2.0);
        assert_eq!(ds.fallback_ratings["999"].name_or_empty(), "New Day 1 Card");
        assert!(paths.sets_folder().join("custom_cards.json").exists());
    }

    // test_dataset_extra.py::test_get_data_by_id_scryfall_api_failure
    #[test]
    fn scryfall_api_failure_gives_an_initialized_dummy() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), dir.path());
        std::fs::create_dir_all(paths.sets_folder()).unwrap();
        let mut ds = Dataset::new(true, None, &paths);
        ds.skip_unresolved_ids = false;
        let mut src = Mock::default();
        src.scryfall.push_back(Err("Network Timeout".into()));
        let result = ds.resolve_data_by_id(&["999"], &mut src);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].name_or_empty(), "999");
        assert!(result[0].deck_colors.contains_key("All Decks"));
        assert!(!ds.fallback_ratings.contains_key("999"));
        assert!(!paths.sets_folder().join("custom_cards.json").exists());
    }

    #[test]
    fn local_names_outside_the_dataset_become_cards_and_basics_get_types() {
        let mut ds = dataset();
        let mut src = Mock::default();
        src.db.insert("1".into(), "Snow-Covered Forest".into());
        src.db.insert("2".into(), "Odd Card".into());
        let got = ds.resolve_data_by_id(&[1, 2, 1], &mut src);
        assert_eq!(
            name_of(&got),
            ["Snow-Covered Forest", "Odd Card", "Snow-Covered Forest"]
        );
        assert_eq!(got[0].types, ["Land", "Basic"]);
        assert_eq!(got[0].colors, ["G"]);
        assert!(got[1].types.is_empty());
        assert_eq!(ds.fallback_ratings.len(), 2);
    }

    #[test]
    fn resolve_without_retrieve_unknown_skips_unknown_ids() {
        let mut ds = Dataset::detached(false, None);
        let mut src = Mock::default();
        assert!(ds.resolve_data_by_id(&[1], &mut src).is_empty());
        assert_eq!(src.db_calls, 0);
        assert!(ds.get_data_by_id(&[1]).is_empty());
        assert_eq!(ds.pending_ids().count(), 0);
    }

    #[test]
    fn scryfall_match_by_name_reuses_dataset_card() {
        let known = Card {
            cmc: 2.0,
            ..Card::named("Recovered Card")
        };
        let mut ds = with_cards(&[("5", known.clone())]);
        let mut src = Mock::default();
        src.scryfall.push_back(Ok(vec![recovered()]));
        let got = ds.resolve_data_by_id(&["999"], &mut src);
        assert_eq!(*got[0], known);
        assert_eq!(*ds.card_ratings["999"], known);
    }

    #[test]
    fn scryfall_split_names_keep_the_front_face_and_basics_are_typed() {
        let mut ds = dataset();
        let mut src = Mock::default();
        src.scryfall.push_back(Ok(vec![
            json!({"arena_id": 1, "name": "Front // Back", "type_line": "Creature // Land",
                   "colors": [], "cmc": 2.7}),
            json!({"arena_id": 2, "name": "Forest", "type_line": "Basic Land — Forest",
                   "colors": [], "cmc": 0}),
        ]));
        let got = ds.resolve_data_by_id(&[1, 2], &mut src);
        assert_eq!(got[0].name_or_empty(), "Front");
        assert_eq!(got[0].cmc, 2.0);
        assert_eq!(got[0].types, ["Creature", "Land"]);
        assert_eq!(got[1].types, ["Land", "Basic"]);
        assert_eq!(got[1].colors, ["G"]);
    }

    #[test]
    fn json_cache_is_ascii_with_four_space_indent() {
        assert_eq!(ascii_escape("é😀"), "\\u00e9\\ud83d\\ude00");
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path(), dir.path());
        std::fs::create_dir_all(paths.sets_folder()).unwrap();
        let mut ds = Dataset::new(true, None, &paths);
        ds.fallback_ratings
            .insert("1".into(), Arc::new(Card::named("Lim-Dûl")));
        ds.save_custom_cache();
        let text = std::fs::read_to_string(paths.sets_folder().join("custom_cards.json")).unwrap();
        assert!(text.contains("\n    \"1\": {\n        "));
        assert!(text.contains("Lim-D\\u00fbl"));
        let again = Dataset::new(true, None, &paths);
        assert_eq!(again.fallback_ratings["1"].name_or_empty(), "Lim-Dûl");
    }

    // test_dataset.py::test_dataset_normalization_on_load
    #[test]
    fn normalization_on_load() {
        let set: SetFile = serde_json::from_value(json!({
            "color_ratings": {"GW": 55.0, "RW": 52.0},
            "card_ratings": {"1": {"name": "Test Card", "deck_colors": {
                "GW": {"gihwr": 55.0}, "RW": {"gihwr": 52.0}}}}
        }))
        .unwrap();
        let mut ds = dataset();
        ds.load_set_file(set);
        assert!(ds.get_color_ratings().contains_key("WG"));
        assert!(!ds.get_color_ratings().contains_key("GW"));
        let colors = &ds.get_card_ratings()["1"].deck_colors;
        assert!(colors.contains_key("WG") && colors.contains_key("WR"));
        assert!(!colors.contains_key("GW"));
    }

    #[test]
    fn names_are_sanitized_and_later_duplicates_win() {
        let mut ds = with_cards(&[
            ("1", Card::named("Same")),
            ("2", Card::named("Same")),
            ("3", Card::default()),
        ]);
        assert_eq!(ds.get_ids_by_name(&["Same"]), ["2"]);
        assert_eq!(ds.get_all_names(), ["Same"]);
        assert_eq!(ds.get_card_ratings().len(), 3);
        assert!(ds.get_data_by_id(&["3"]).len() == 1);
    }

    #[test]
    fn open_file_edge_cases() {
        let mut ds = dataset();
        assert_eq!(
            ds.open_file(Path::new("")).unwrap(),
            FileIntegrity::ErrorMissingFile
        );
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("x_Data.json");
        std::fs::write(&bad, "not json").unwrap();
        assert_eq!(
            ds.open_file(&bad).unwrap(),
            FileIntegrity::ErrorUnreadableFile
        );
        assert!(ds.get_data_by_name(&["Anything"]).is_empty());
    }

    #[test]
    fn unloaded_lookups_are_empty() {
        let ds = dataset();
        assert!(ds.get_ids_by_name(&["A"]).is_empty());
        assert!(ds.get_all_names().is_empty());
        assert!(ds.get_card_archetypes_by_field("A", "gihwr").is_empty());
        let _ = RefCell::new(0);
    }
}
