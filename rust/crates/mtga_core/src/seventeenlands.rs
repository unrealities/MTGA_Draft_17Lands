//! Port of `src/seventeenlands.py`: the 17Lands API client.
//!
//! It downloads card ratings (`/api/card_data`) and color ratings
//! (`/color_ratings/data`), looks up a draft record (`/data/details`), and
//! keeps the raw card-data responses in a cache folder.
//!
//! HTTP goes through [`SeventeenlandsFetcher`]. [`UreqFetcher`] is the real
//! one; tests pass a fake with canned responses, so nothing touches the
//! network. Python's `requests.Session` becomes the fetcher plus the headers
//! that [`Seventeenlands`] sends with every request.
//!
//! The cache folder is a parameter ([`Seventeenlands::new`]). Python's
//! `Temp/RawCache` default belongs to `paths` (`Paths::raw_cache_folder`).
//!
//! URLs and query strings are built as Python builds them, in the same order.
//! Parameters that Python passes to `requests` as `params=` are encoded the
//! way `urllib` encodes them (a space becomes `+`). URLs that Python builds as
//! f-strings stay raw, and [`UreqFetcher`] percent-encodes them the way
//! `requests` does before sending.
//!
//! Python has no retry logic. Its only rate limiting is the 1.5 s pause after
//! each network download in `download_set_data`, kept as
//! [`Seventeenlands::throttle`].
//!
//! Deviations from Python:
//! - Failures are `Err` values ([`SeventeenLandsError`]). The 429 and 403
//!   messages match Python's; there are no `Exception` subclasses.
//! - Python's `timeout=` applies to each socket operation. ureq's
//!   `timeout_global` caps the whole request.
//! - ureq caps response bodies at 10 MB by default. This port reads up to 256 MiB,
//!   which is effectively no cap for card data.
//! - Card stats are `f64`, as in [`DeckColorStats`]. Python keeps `samples`
//!   as an int; the two agree for any count below 2^53.
//! - The game count of a color-ratings summary must be a whole number. Python
//!   returns whatever number it finds.
//! - Python's `float()` and `int()` accept `_` separators in strings
//!   (`"1_000"`). This port does not.
//! - A non-text `short_name`, or a non-numeric `games` or `wins`, is an error.
//!   Python coerces some of these and raises `TypeError` for the rest.
//! - [`crate::utils::is_cache_stale`] cannot fail, so Python's `OSError`
//!   branch around it has no equivalent.
//! - The cache file is written compact, without the spaces `json.dump` adds
//!   after `,` and `:`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tempfile::NamedTempFile;

use crate::card::{Card, DeckColorStats};
use crate::utils::{is_cache_stale, normalize_color_string, sanitize_card_name};

/// ureq reads at most 10 MB by default; Python reads any size. Card data for
/// a whole set can be large, so this cap is well above that.
const MAX_RESPONSE_BYTES: u64 = 256 * 1024 * 1024;

/// Python: the `timeout=30` on the card and color requests.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Python: the `timeout=5` on the draft-record lookup.
const DRAFT_RECORD_TIMEOUT: Duration = Duration::from_secs(5);
/// Python: `time.sleep(1.5)` after each network download.
const DEFAULT_THROTTLE: Duration = Duration::from_millis(1500);
/// Python: `is_cache_stale(cache_path, hours=12)`.
const CACHE_MAX_AGE_HOURS: u64 = 12;
/// Python: the default `threshold=5000` of `download_color_ratings`.
pub const DEFAULT_COLOR_THRESHOLD: f64 = 5000.0;

/// Python: `Seventeenlands.HEADERS["User-Agent"]`.
const USER_AGENT: &str =
    "MTGADraftTool/3.38 (Educational Tool; https://github.com/unrealities/MTGA_Draft_17Lands)";

/// The card fields that `_unwrap_card_payload` checks as numbers.
const NUMERIC_FIELDS: &[&str] = &[
    "ever_drawn_win_rate",
    "opening_hand_win_rate",
    "win_rate",
    "never_drawn_win_rate",
    "drawn_win_rate",
    "avg_seen",
    "avg_pick",
    "drawn_improvement_win_rate",
    "ever_drawn_game_count",
    "drawn_game_count",
];

/// A failed HTTP request (no response arrived), with the transport's message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FetchError(pub String);

/// Why a 17Lands call failed.
#[derive(Debug, thiserror::Error)]
pub enum SeventeenLandsError {
    /// Python: `Exception("Rate Limited (HTTP 429). ...")`.
    #[error("Rate Limited (HTTP 429). You are requesting data too fast.")]
    RateLimited,
    /// Python: `Exception("Access Denied (HTTP 403). ...")`.
    #[error("Access Denied (HTTP 403). 17Lands is blocking the request.")]
    AccessDenied,
    /// Python: `response.raise_for_status()` on a 4xx or 5xx status.
    #[error("HTTP error {0}")]
    Status(u16),
    /// The request never got a response.
    #[error(transparent)]
    Fetch(#[from] FetchError),
    /// A cache file could not be read or written.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// A response body or cache file is not JSON.
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Python: `ValueError("Invalid 17Lands card data: ...")`.
    #[error("Invalid 17Lands card data: {0}")]
    InvalidCardData(String),
    /// A JSON value has a shape or type that Python would have crashed on.
    #[error("unexpected 17Lands data: {0}")]
    Shape(String),
}

/// Python `download_set_data`'s `progress_callback(message, percent)`.
pub type ProgressCallback<'a> = &'a mut dyn FnMut(&str, u32);

/// What a fetcher got back: the status and the raw body, for any status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Sends a GET. Tests use a fake; the app uses [`UreqFetcher`].
pub trait SeventeenlandsFetcher {
    /// GETs `url` with `headers`, waiting at most `timeout`. Any HTTP status
    /// is an `Ok` response; `Err` means no response arrived.
    fn get(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<HttpResponse, FetchError>;
}

/// The real fetcher, on ureq. HTTP error statuses come back as responses,
/// not errors, so the client can tell 429 and 403 apart.
#[derive(Debug, Clone, Copy, Default)]
pub struct UreqFetcher;

impl SeventeenlandsFetcher for UreqFetcher {
    fn get(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<HttpResponse, FetchError> {
        let url = requote_uri(url);
        let mut request = ureq::get(&url)
            .config()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .build();
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut response = request
            .call()
            .map_err(|error| FetchError(error.to_string()))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES)
            .read_to_vec()
            .map_err(|error| FetchError(error.to_string()))?;
        Ok(HttpResponse { status, body })
    }
}

/// One line of per-card ratings as `process_card_ratings` writes it:
/// Python's `{"image": [...], "ratings": [{color: entry}, ...]}`.
///
/// This is not a [`Card`]: the ratings sit in a list keyed by color, not in
/// `deck_colors`, and the entry has only these six stats.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LegacyCardRatings {
    pub image: Vec<String>,
    pub ratings: Vec<IndexMap<String, LegacyRating>>,
}

/// The stats of one [`LegacyCardRatings`] entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyRating {
    pub gihwr: f64,
    pub alsa: f64,
    pub iwd: f64,
    pub ngd: i64,
    pub ohwr: f64,
    pub gpwr: f64,
}

/// The 17Lands client (Python: `Seventeenlands`).
pub struct Seventeenlands {
    cache_dir: PathBuf,
    fetcher: Box<dyn SeventeenlandsFetcher>,
    /// Pause after each network download. Python: `time.sleep(1.5)`. Tests
    /// set it to zero.
    pub throttle: Duration,
}

impl Seventeenlands {
    /// Python: `Seventeenlands.URL_BASE`.
    pub const URL_BASE: &str = "https://www.17lands.com";
    /// Python: `Seventeenlands.HEADERS`.
    pub const HEADERS: &[(&str, &str)] = &[("User-Agent", USER_AGENT)];
    /// Python: `Seventeenlands.ARCHETYPES`.
    pub const ARCHETYPES: &[&str] = &[
        "All", "WU", "UB", "BR", "RG", "WG", "WB", "UR", "BG", "WR", "UG",
    ];

    /// Uses `cache_dir` for raw responses and `fetcher` for the network.
    /// Creates `cache_dir` if it is missing, as Python's `__init__` does; a
    /// failure is logged, and downloads still work without the cache.
    pub fn new(cache_dir: impl Into<PathBuf>, fetcher: Box<dyn SeventeenlandsFetcher>) -> Self {
        let cache_dir = cache_dir.into();
        if let Err(error) = fs::create_dir_all(&cache_dir) {
            log::warn!("Could not create 17Lands cache directory: {error}");
        }
        Self {
            cache_dir,
            fetcher,
            throttle: DEFAULT_THROTTLE,
        }
    }

    /// Like [`Seventeenlands::new`], using the ureq [`UreqFetcher`].
    pub fn with_http(cache_dir: impl Into<PathBuf>) -> Self {
        Self::new(cache_dir, Box::new(UreqFetcher))
    }

    /// The raw cache folder.
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    fn get(&self, url: &str, timeout: Duration) -> Result<HttpResponse, FetchError> {
        self.fetcher.get(url, Self::HEADERS, timeout)
    }

    /// Python: `_unwrap_card_payload`. Accepts `{copyright, notes, data}` (the
    /// current `/api/card_data` shape) or a bare list (older responses and
    /// caches). Every row is checked before anything is cached or merged.
    pub fn unwrap_card_payload(payload: Value) -> Result<Vec<Value>, SeventeenLandsError> {
        let rows = match payload {
            Value::Object(mut wrapper) => match wrapper.remove("data") {
                Some(Value::Array(rows)) => rows,
                _ => return Err(invalid_card("expected a list of card objects")),
            },
            Value::Array(rows) => rows,
            _ => return Err(invalid_card("expected a list of card objects")),
        };
        if rows.iter().any(|row| !row.is_object()) {
            return Err(invalid_card("expected a list of card objects"));
        }
        for row in &rows {
            validate_card(row)?;
        }
        Ok(rows)
    }

    /// Python: `download_set_data`. Builds one master map of cards across the
    /// given archetypes (every archetype when `colors` is empty). `progress`
    /// gets a message and a percentage before each archetype and a final
    /// `("Finalizing Dataset...", 100)`.
    pub fn download_set_data(
        &self,
        set_code: &str,
        draft_format: &str,
        time_period: &str,
        colors: &[&str],
        user_group: &str,
        mut progress: Option<ProgressCallback<'_>>,
    ) -> Result<IndexMap<String, Card>, SeventeenLandsError> {
        let mut master_card_map = IndexMap::new();
        let target_colors: &[&str] = if colors.is_empty() {
            Self::ARCHETYPES
        } else {
            colors
        };
        let total = target_colors.len();
        let start_time = Instant::now();

        for (i, color) in target_colors.iter().enumerate() {
            let pct = ((i as f64 / total as f64) * 100.0) as u32;

            if let Some(callback) = progress.as_mut() {
                let rem_time = if i > 0 {
                    // Rolling average of the archetypes done so far.
                    let avg_time = start_time.elapsed().as_secs_f64() / i as f64;
                    avg_time * (total - i) as f64
                } else {
                    // Initial guess: ~2 s per archetype.
                    2.0 * total as f64
                };
                let rem_mins = (rem_time / 60.0) as u64;
                let rem_secs = (rem_time % 60.0) as u64;
                let eta = if rem_mins > 0 {
                    format!("{rem_mins}m {rem_secs}s")
                } else {
                    format!("{rem_secs}s")
                };
                let msg = format!(
                    "Downloading '{color}' ({}/{total}) - {pct}% [ETA: {eta}]",
                    i + 1
                );
                callback(&msg, pct);
            }

            let (raw_data, from_cache) = self.fetch_archetype_with_cache(
                set_code,
                draft_format,
                time_period,
                color,
                user_group,
            )?;
            Self::process_archetype_data(color, &raw_data, &mut master_card_map)?;

            // Throttle only real network hits; cache hits go straight through.
            if !from_cache {
                thread::sleep(self.throttle);
            }
        }

        if let Some(callback) = progress.as_mut() {
            callback("Finalizing Dataset...", 100);
        }
        Ok(master_card_map)
    }

    /// Python: `_fetch_archetype_with_cache`. Returns `(cards, from_cache)`.
    /// A fresh, non-empty cache file is used without a request. Otherwise the
    /// card data is fetched, and a non-empty result is written to the cache.
    pub fn fetch_archetype_with_cache(
        &self,
        set_code: &str,
        draft_format: &str,
        time_period: &str,
        color: &str,
        user_group: &str,
    ) -> Result<(Vec<Value>, bool), SeventeenLandsError> {
        let ug_label = if !user_group.is_empty() && user_group != "All" {
            user_group
        } else {
            "All"
        };
        // The _v2 marker skips cache files fetched from the retired
        // /card_ratings/data route, which served degraded data.
        let cache_name =
            format!("{set_code}_{draft_format}_{time_period}_{color}_{ug_label}_v2.json")
                .to_lowercase();
        let cache_path = self.cache_dir.join(&cache_name);

        if !is_cache_stale(&cache_path, CACHE_MAX_AGE_HOURS) {
            match read_cache(&cache_path) {
                // An empty cache means 17Lands had no data last time, so fetch again.
                Ok(cached) if !cached.is_empty() => {
                    log::info!("Using cached 17Lands data for {cache_name}");
                    return Ok((cached, true));
                }
                Ok(_) => {}
                Err(error) => {
                    log::warn!("Ignoring unusable 17Lands cache {cache_name}: {error}");
                }
            }
        }

        // Python builds this URL by hand. The old /card_ratings/data route
        // still answers 200 but ignores colors and time_period, so it is not
        // used. `expansion` is matched case-sensitively by 17Lands and must
        // be sent exactly as listed by /data/filters.
        let mut url = format!(
            "{}/api/card_data?expansion={set_code}&event_type={draft_format}&time_period={time_period}",
            Self::URL_BASE
        );
        if color != "All" && color != "All Decks" {
            url.push_str(&format!("&colors={color}"));
        }
        if !user_group.is_empty() && user_group != "All" {
            url.push_str(&format!("&user_group={user_group}"));
        }

        let response = self.get(&url, REQUEST_TIMEOUT)?;
        ensure_success(&response)?;
        let data = Self::unwrap_card_payload(serde_json::from_slice(&response.body)?)?;

        // Only cache a response that actually has cards.
        if !data.is_empty()
            && let Err(error) = write_cache(&self.cache_dir, &cache_path, &data)
        {
            log::warn!("Could not save 17Lands cache {cache_name}: {error}");
        }
        Ok((data, false))
    }

    /// Python: `_process_archetype_data`. Adds one archetype's stats to the
    /// master map. `"All"` and `"All Decks"` both store under `"All Decks"`.
    pub fn process_archetype_data(
        color_key: &str,
        raw_list: &[Value],
        card_map: &mut IndexMap<String, Card>,
    ) -> Result<(), SeventeenLandsError> {
        let internal_color_key = if color_key == "All" || color_key == "All Decks" {
            "All Decks"
        } else {
            color_key
        };

        for card in raw_list {
            let obj = card_object(card)?;
            let Some(name) = truthy_text(obj, "name")? else {
                continue;
            };
            let name = sanitize_card_name(name);

            if !card_map.contains_key(&name) {
                let image = extract_images(obj)?;
                card_map.insert(
                    name.clone(),
                    Card {
                        name: Some(name.clone()),
                        image,
                        ..Card::default()
                    },
                );
            }

            let stats = DeckColorStats {
                gihwr: Some(py_round(
                    number_or_zero(obj.get("ever_drawn_win_rate"))? * 100.0,
                    2,
                )),
                ohwr: Some(py_round(
                    number_or_zero(obj.get("opening_hand_win_rate"))? * 100.0,
                    2,
                )),
                gpwr: Some(py_round(number_or_zero(obj.get("win_rate"))? * 100.0, 2)),
                gnswr: Some(py_round(
                    number_or_zero(obj.get("never_drawn_win_rate"))? * 100.0,
                    2,
                )),
                gdwr: Some(py_round(
                    number_or_zero(obj.get("drawn_win_rate"))? * 100.0,
                    2,
                )),
                alsa: Some(py_round(number_or_zero(obj.get("avg_seen"))?, 2)),
                ata: Some(py_round(number_or_zero(obj.get("avg_pick"))?, 2)),
                iwd: Some(py_round(
                    number_or_zero(obj.get("drawn_improvement_win_rate"))? * 100.0,
                    2,
                )),
                samples: Some(int_or_zero(obj.get("ever_drawn_game_count"))? as f64),
                ..DeckColorStats::default()
            };
            if let Some(entry) = card_map.get_mut(&name) {
                entry
                    .deck_colors
                    .insert(internal_color_key.to_owned(), stats);
            }
        }
        Ok(())
    }

    /// Python: `_extract_images`. The `url` and `url_back` of a card, with
    /// `/static` paths made absolute. Empty values are skipped.
    pub fn extract_images(card: &Map<String, Value>) -> Result<Vec<String>, SeventeenLandsError> {
        extract_images(card)
    }

    /// Python: `get_draft_record`. Looks up the match record of an MTGA draft
    /// ID. Returns the 17Lands record with a `url` added, or `None` when the
    /// draft is not tracked or the lookup fails for any reason.
    pub fn get_draft_record(&self, draft_id: &str) -> Option<Map<String, Value>> {
        if draft_id.is_empty() {
            return None;
        }
        // 17Lands strips the hyphens from the MTGA UUID.
        let clean_id = draft_id.replace('-', "");
        match self.fetch_draft_record(&clean_id) {
            Ok(record) => record,
            Err(error) => {
                log::debug!("Failed to fetch 17Lands draft record for {clean_id}: {error}");
                None
            }
        }
    }

    fn fetch_draft_record(
        &self,
        clean_id: &str,
    ) -> Result<Option<Map<String, Value>>, SeventeenLandsError> {
        let url = format!("{}/data/details?draft_id={clean_id}", Self::URL_BASE);
        let response = self.get(&url, DRAFT_RECORD_TIMEOUT)?;
        if response.status != 200 {
            return Ok(None);
        }
        let Value::Object(mut data) = serde_json::from_slice::<Value>(&response.body)? else {
            return Ok(None);
        };
        // A `wins` value means 17Lands tracked the draft.
        match data.get("wins") {
            None | Some(Value::Null) => Ok(None),
            Some(_) => {
                data.insert(
                    "url".to_owned(),
                    Value::String(format!("{}/draft/{clean_id}", Self::URL_BASE)),
                );
                Ok(Some(data))
            }
        }
    }

    /// Python: `download_color_ratings`. Returns each color's win rate (as a
    /// percentage, one decimal place) and the game count from the summary row.
    /// Colors with fewer than `threshold` games are left out. When
    /// `color_filter` is non-empty, only those (normalized) colors are kept.
    pub fn download_color_ratings(
        &self,
        set_code: &str,
        draft: &str,
        time_period: &str,
        user_group: &str,
        threshold: f64,
        color_filter: Option<&[&str]>,
    ) -> Result<(IndexMap<String, f64>, i64), SeventeenLandsError> {
        let mut params = vec![
            ("expansion", set_code),
            ("event_type", draft),
            ("time_period", time_period),
            ("combine_splash", "True"),
        ];
        if !user_group.is_empty() && user_group.to_lowercase() != "all" {
            params.push(("user_group", user_group));
        }

        let url = format!(
            "{}/color_ratings/data?{}",
            Self::URL_BASE,
            form_encode(&params)
        );
        let response = self.get(&url, REQUEST_TIMEOUT)?;
        match response.status {
            429 => return Err(SeventeenLandsError::RateLimited),
            403 => return Err(SeventeenLandsError::AccessDenied),
            _ => {}
        }
        ensure_success(&response)?;
        let data: Value = serde_json::from_slice(&response.body)?;
        Self::process_color_ratings(&data, color_filter, threshold)
    }

    /// Python: `_process_color_ratings`. Turns the color-ratings rows into
    /// `(win rates, game count)`. A row without `short_name` takes its color
    /// from `color_name`: `"All Decks"` if it appears, else the text inside
    /// the first parentheses.
    pub fn process_color_ratings(
        data: &Value,
        color_filter: Option<&[&str]>,
        threshold: f64,
    ) -> Result<(IndexMap<String, f64>, i64), SeventeenLandsError> {
        let rows = data
            .as_array()
            .ok_or_else(|| shape("color ratings must be a list"))?;
        let mut results = IndexMap::new();
        let mut game_count = 0;

        for row in rows {
            let entry = row
                .as_object()
                .ok_or_else(|| shape("color rating entry must be an object"))?;
            if truthy(entry.get("is_summary").unwrap_or(&Value::Null)) {
                game_count = match entry.get("games") {
                    None => 0,
                    Some(value) => integer_value(value)
                        .ok_or_else(|| shape("summary games must be a whole number"))?,
                };
            }

            let Some(color_key) = color_key_of(entry)? else {
                continue;
            };
            let normalized_key = normalize_color_string(&color_key);
            let wanted = match color_filter {
                Some(filter) if !filter.is_empty() => filter.contains(&normalized_key.as_str()),
                _ => true,
            };
            if !wanted {
                continue;
            }

            let games = number_field(entry, "games")?;
            if games >= threshold {
                let winrate = if games > 0.0 {
                    let wins = number_field(entry, "wins")?;
                    (wins / games) * 100.0
                } else {
                    0.0
                };
                results.insert(normalized_key, py_round(winrate, 1));
            }
        }
        Ok((results, game_count))
    }

    /// Python: `download_card_ratings`. Fetches the card data for one color
    /// (`"All Decks"` sends no `colors` parameter) and adds it to `card_data`.
    /// Nothing is added when the response is invalid.
    pub fn download_card_ratings(
        &self,
        set_code: &str,
        color: &str,
        draft: &str,
        time_period: &str,
        user_group: &str,
        card_data: &mut IndexMap<String, LegacyCardRatings>,
    ) -> Result<(), SeventeenLandsError> {
        let mut params = vec![
            ("expansion", set_code),
            ("event_type", draft),
            ("time_period", time_period),
        ];
        if color != "All Decks" {
            params.push(("colors", color));
        }
        if !user_group.is_empty() && user_group.to_lowercase() != "all" {
            params.push(("user_group", user_group));
        }

        let url = format!("{}/api/card_data?{}", Self::URL_BASE, form_encode(&params));
        let response = self.get(&url, REQUEST_TIMEOUT)?;
        ensure_success(&response)?;
        let data = Self::unwrap_card_payload(serde_json::from_slice(&response.body)?)?;
        Self::process_card_ratings(color, &data, card_data)
    }

    /// Python: `process_card_ratings`. Adds one color's per-card ratings to
    /// `card_data`, with win rates as percentages.
    pub fn process_card_ratings(
        color: &str,
        data: &[Value],
        card_data: &mut IndexMap<String, LegacyCardRatings>,
    ) -> Result<(), SeventeenLandsError> {
        for card in data {
            let obj = card_object(card)?;
            let Some(name) = truthy_text(obj, "name")? else {
                continue;
            };
            let name = sanitize_card_name(name);
            let entry = card_data.entry(name).or_default();

            if let Some(url) = truthy_text(obj, "url")? {
                let img = absolute_image(url);
                if !entry.image.contains(&img) {
                    entry.image.push(img);
                }
            }

            let rating = LegacyRating {
                gihwr: number_or_zero(obj.get("ever_drawn_win_rate"))? * 100.0,
                alsa: number_or_zero(obj.get("avg_seen"))?,
                iwd: number_or_zero(obj.get("drawn_improvement_win_rate"))? * 100.0,
                ngd: int_or_zero(obj.get("drawn_game_count"))?,
                ohwr: number_or_zero(obj.get("opening_hand_win_rate"))? * 100.0,
                gpwr: number_or_zero(obj.get("win_rate"))? * 100.0,
            };
            entry
                .ratings
                .push(IndexMap::from([(color.to_owned(), rating)]));
        }
        Ok(())
    }

    /// Python: `build_card_ratings_url`. The raw URL of a card-ratings request,
    /// with no encoding, as Python builds it.
    pub fn build_card_ratings_url(
        set_code: &str,
        draft: &str,
        time_period: &str,
        user_group: &str,
        color: &str,
    ) -> String {
        let mut base = format!(
            "{}/api/card_data?expansion={set_code}&event_type={draft}&time_period={time_period}",
            Self::URL_BASE
        );
        if !user_group.is_empty() && user_group != "All" {
            base.push_str(&format!("&user_group={user_group}"));
        }
        if !color.is_empty() && color != "All Decks" {
            base.push_str(&format!("&colors={color}"));
        }
        base
    }
}

/// Writes `data` to `path` through a temporary file in `dir`, so a failed
/// write never leaves a partial cache file. Python: `mkstemp` plus
/// `os.replace`.
fn write_cache(dir: &Path, path: &Path, data: &[Value]) -> io::Result<()> {
    let mut temp = NamedTempFile::new_in(dir)?;
    serde_json::to_writer(temp.as_file_mut(), data).map_err(io::Error::other)?;
    temp.as_file_mut().flush()?;
    // On failure the temporary file is removed when `temp` is dropped.
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Reads and checks one cache file. Any problem makes it unusable.
fn read_cache(path: &Path) -> Result<Vec<Value>, SeventeenLandsError> {
    let bytes = fs::read(path)?;
    Seventeenlands::unwrap_card_payload(serde_json::from_slice(&bytes)?)
}

fn ensure_success(response: &HttpResponse) -> Result<(), SeventeenLandsError> {
    if response.status >= 400 {
        Err(SeventeenLandsError::Status(response.status))
    } else {
        Ok(())
    }
}

fn invalid_card(detail: impl Into<String>) -> SeventeenLandsError {
    SeventeenLandsError::InvalidCardData(detail.into())
}

fn shape(detail: impl Into<String>) -> SeventeenLandsError {
    SeventeenLandsError::Shape(detail.into())
}

/// The shape checks of `_unwrap_card_payload` for one row.
fn validate_card(card: &Value) -> Result<(), SeventeenLandsError> {
    let obj = card_object(card)?;
    match obj.get("name") {
        Some(Value::String(name)) if !name.trim().is_empty() => {}
        _ => return Err(invalid_card("missing card name")),
    }
    for field in ["url", "url_back"] {
        match obj.get(field) {
            None | Some(Value::Null) | Some(Value::String(_)) => {}
            Some(_) => return Err(invalid_card(format!("{field} must be text"))),
        }
    }
    for field in NUMERIC_FIELDS {
        match obj.get(*field) {
            None | Some(Value::Null) => {}
            Some(value) => {
                if !valid_card_number(value, field.ends_with("game_count")) {
                    return Err(invalid_card(format!("invalid {field}")));
                }
            }
        }
    }
    Ok(())
}

/// Whether a value passes Python's `float()` (and, for game counts, `int()`)
/// check. Booleans never pass.
fn valid_card_number(value: &Value, is_count: bool) -> bool {
    match value {
        Value::Number(_) => !is_count || integer_value(value).is_some_and(|count| count >= 0),
        Value::String(text) => {
            let text = text.trim();
            if is_count {
                text.parse::<i64>().is_ok_and(|count| count >= 0)
            } else {
                text.parse::<f64>().is_ok_and(f64::is_finite)
            }
        }
        _ => false,
    }
}

fn card_object(card: &Value) -> Result<&Map<String, Value>, SeventeenLandsError> {
    card.as_object()
        .ok_or_else(|| shape("card entry must be an object"))
}

/// Python truthiness of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_none_or(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `obj.get(key)` as text when the value is truthy. Missing, `null`, and
/// falsy values are `None`. Any other non-text value is an error, since Python
/// would fail on it.
fn truthy_text<'a>(
    obj: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, SeventeenLandsError> {
    match obj.get(key) {
        None => Ok(None),
        Some(value) if !truthy(value) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(other) => Err(shape(format!("{key} must be text, got {other}"))),
    }
}

/// The JSON number as an integer, if it is one. Floats must be whole.
fn integer_value(value: &Value) -> Option<i64> {
    let Value::Number(number) = value else {
        return None;
    };
    number
        .as_i64()
        .or_else(|| number.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| {
            number
                .as_f64()
                .filter(|f| f.fract() == 0.0 && f.abs() < 9.0e18)
                .map(|f| f as i64)
        })
}

/// Python: `float(obj.get(key) or 0)`.
fn number_or_zero(value: Option<&Value>) -> Result<f64, SeventeenLandsError> {
    match value {
        None => Ok(0.0),
        Some(value) if !truthy(value) => Ok(0.0),
        Some(Value::Bool(_)) => Ok(1.0),
        Some(Value::Number(number)) => number.as_f64().ok_or_else(|| shape("number out of range")),
        Some(Value::String(text)) => text
            .trim()
            .parse::<f64>()
            .map_err(|_| shape(format!("could not convert string to float: {text:?}"))),
        Some(other) => Err(shape(format!(
            "float() argument must be a string or a number, got {other}"
        ))),
    }
}

/// Python: `int(obj.get(key) or 0)`. Floats are truncated toward zero.
fn int_or_zero(value: Option<&Value>) -> Result<i64, SeventeenLandsError> {
    match value {
        None => Ok(0),
        Some(value) if !truthy(value) => Ok(0),
        Some(Value::Bool(_)) => Ok(1),
        Some(number @ Value::Number(_)) => match integer_value(number) {
            Some(whole) => Ok(whole),
            // Truncates, as Python's `int()` does.
            None => Ok(number.as_f64().unwrap_or(0.0).trunc() as i64),
        },
        Some(Value::String(text)) => text
            .trim()
            .parse::<i64>()
            .map_err(|_| shape(format!("invalid literal for int(): {text:?}"))),
        Some(other) => Err(shape(format!(
            "int() argument must be a number, got {other}"
        ))),
    }
}

/// A numeric field of a color-ratings row. Missing means 0, as with Python's
/// `get(key, 0)`. Any non-number is an error.
fn number_field(entry: &Map<String, Value>, key: &str) -> Result<f64, SeventeenLandsError> {
    match entry.get(key) {
        None => Ok(0.0),
        Some(Value::Number(number)) => number
            .as_f64()
            .ok_or_else(|| shape(format!("{key} out of range"))),
        Some(other) => Err(shape(format!("{key} must be a number, got {other}"))),
    }
}

/// The archetype key of a color-ratings row. Python: `short_name` if truthy,
/// else `"All Decks"` when `color_name` contains it, else the text of the
/// first parentheses in `color_name`. An empty result means no key.
fn color_key_of(entry: &Map<String, Value>) -> Result<Option<String>, SeventeenLandsError> {
    let short_name = entry.get("short_name").unwrap_or(&Value::Null);
    if truthy(short_name) {
        return match short_name {
            Value::String(text) => Ok(Some(text.clone())),
            other => Err(shape(format!("short_name must be text, got {other}"))),
        };
    }
    let color_name = match entry.get("color_name") {
        None => "",
        Some(Value::String(text)) => text.as_str(),
        Some(other) => return Err(shape(format!("color_name must be text, got {other}"))),
    };
    let key = if color_name.contains("All Decks") {
        Some("All Decks".to_owned())
    } else {
        parenthesized_color()
            .captures(color_name)
            .and_then(|caps| caps.get(1))
            .map(|m| m.as_str().to_owned())
    };
    Ok(key.filter(|key| !key.is_empty()))
}

/// Python: `re.search(r"\((.*?)\)", color_name)`.
fn parenthesized_color() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\((.*?)\)").expect("static pattern is valid"))
}

/// The image URL of a card, with `/static` paths made absolute.
fn absolute_image(value: &str) -> String {
    if value.starts_with("/static") {
        format!("{}{value}", Seventeenlands::URL_BASE)
    } else {
        value.to_owned()
    }
}

/// Python: `_extract_images`.
fn extract_images(card: &Map<String, Value>) -> Result<Vec<String>, SeventeenLandsError> {
    let mut images = Vec::new();
    for field in ["url", "url_back"] {
        if let Some(value) = truthy_text(card, field)? {
            images.push(absolute_image(value));
        }
    }
    Ok(images)
}

/// Python's `round(value, digits)`. Rounds the exact binary value, halves to
/// even, by going through the decimal formatter and back.
pub fn py_round(value: f64, digits: usize) -> f64 {
    if !value.is_finite() {
        return value;
    }
    format!("{value:.digits$}").parse().unwrap_or(value)
}

/// Python's `urllib` `quote_plus`: letters, digits and `-._~` stay, a space
/// becomes `+`, and every other byte becomes `%XX`.
fn quote_plus(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The query string `requests` builds from a `params=` dict: `key=value`
/// pairs joined with `&`, in the order given.
fn form_encode(params: &[(&str, &str)]) -> String {
    params
        .iter()
        .map(|(key, value)| format!("{}={}", quote_plus(key), quote_plus(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Percent-encodes what `requests` encodes in a URL before sending it: spaces
/// and other bytes outside the URL grammar. Characters already valid in a URL,
/// and `%`, are left alone.
fn requote_uri(url: &str) -> String {
    const SAFE: &[u8] = b"-._~!#$%&'()*+,/:;=?@[]";
    let mut out = String::with_capacity(url.len());
    for byte in url.bytes() {
        if byte.is_ascii_alphanumeric() || SAFE.contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn py_round_matches_python_on_ties() {
        // Python: round(0.125, 2) == 0.12 and round(0.375, 2) == 0.38.
        assert_eq!(py_round(0.125, 2), 0.12);
        assert_eq!(py_round(0.375, 2), 0.38);
        assert_eq!(py_round(-0.001, 2).to_bits(), (-0.0_f64).to_bits());
        assert_eq!(py_round(f64::INFINITY, 1), f64::INFINITY);
    }

    #[test]
    fn quote_plus_matches_urllib() {
        assert_eq!(quote_plus("Cube - Powered"), "Cube+-+Powered");
        assert_eq!(quote_plus("a&b=c/d~_."), "a%26b%3Dc%2Fd~_.");
    }

    #[test]
    fn requote_uri_encodes_spaces_and_keeps_url_syntax() {
        assert_eq!(
            requote_uri("https://www.17lands.com/api/card_data?expansion=Cube - Powered&x=%20"),
            "https://www.17lands.com/api/card_data?expansion=Cube%20-%20Powered&x=%20"
        );
    }

    #[test]
    fn truthiness_follows_python() {
        for falsy in [
            json!(null),
            json!(false),
            json!(0),
            json!(0.0),
            json!(""),
            json!([]),
            json!({}),
        ] {
            assert!(!truthy(&falsy), "{falsy} should be falsy");
        }
        for truthy_value in [
            json!(true),
            json!(1),
            json!(-1),
            json!("0"),
            json!([0]),
            json!({"a": null}),
        ] {
            assert!(truthy(&truthy_value), "{truthy_value} should be truthy");
        }
    }

    #[test]
    fn integer_value_accepts_only_whole_numbers() {
        assert_eq!(integer_value(&json!(100)), Some(100));
        assert_eq!(integer_value(&json!(100.0)), Some(100));
        assert_eq!(integer_value(&json!(100.5)), None);
        assert_eq!(integer_value(&json!("100")), None);
    }

    #[test]
    fn number_and_int_helpers_follow_python_or_zero() {
        assert_eq!(number_or_zero(None).unwrap(), 0.0);
        assert_eq!(number_or_zero(Some(&json!(null))).unwrap(), 0.0);
        assert_eq!(number_or_zero(Some(&json!("0.5"))).unwrap(), 0.5);
        assert!(number_or_zero(Some(&json!([1]))).is_err());
        assert_eq!(int_or_zero(Some(&json!(1.9))).unwrap(), 1);
        assert_eq!(int_or_zero(Some(&json!("42"))).unwrap(), 42);
        assert!(int_or_zero(Some(&json!("4.2"))).is_err());
    }

    #[test]
    fn default_throttle_is_one_and_a_half_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let client = Seventeenlands::new(dir.path().join("RawCache"), Box::new(UreqFetcher));
        assert_eq!(client.throttle, Duration::from_millis(1500));
        assert!(client.cache_dir().ends_with("RawCache"));
    }
}
