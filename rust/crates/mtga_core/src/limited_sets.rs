//! Port of `src/limited_sets.py`: the list of draft sets, merged from 17Lands
//! and Scryfall and cached on disk for a day.
//!
//! Network access goes through [`JsonFetcher`], so the parsing, merging and
//! caching run in tests without a connection. [`HttpFetcher`] is the ureq
//! implementation the app uses.
//!
//! Deviations from Python:
//! - The cache path is a parameter ([`LimitedSets::new`]). Python's default
//!   `Temp/` folder and its create-on-import belong to `paths` and the caller.
//! - Timeouts: ureq's `timeout_global` caps each request at 5 s in total.
//!   urllib's `timeout` applies to each socket operation.
//! - TLS roots come from ureq's TLS stack, not from `certifi`.
//! - [`LimitedSets::write_sets_file`] escapes non-ASCII text like
//!   `json.dump`'s default `ensure_ascii=True`, so the cache file has the same
//!   bytes as Python's. Reading accepts either form.
//! - Python's `write_sets_file({})` type error has no Rust equivalent, since
//!   the argument is a [`SetDictionary`]. Its failure path, an unwritable
//!   location, still returns `false`.
//! - A Scryfall entry with an empty `seventeenlands` list would raise
//!   `IndexError` in Python while merging. Every entry this code builds has one
//!   code, so the case cannot happen; Rust skips such an entry instead.
//! - Logging goes through the `log` facade, not the app logger.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, SystemTime};

use chrono::{Datelike, Local, NaiveDate, TimeDelta};
use indexmap::IndexMap;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::configuration::to_pretty_json;
use crate::constants;

/// Python: `LIMITED_SETS_VERSION`. Cache files with an older version are ignored.
pub const LIMITED_SETS_VERSION: i64 = 7;
/// Python: `TOTAL_SCRYFALL_SETS`. Upper bound on Scryfall sets kept.
pub const TOTAL_SCRYFALL_SETS: usize = 50;
/// Python: `DATE_SHIFT_OFFSET_DAYS`.
pub const DATE_SHIFT_OFFSET_DAYS: i64 = -30;
/// Python: `CACHE_DURATION_SECONDS`.
pub const CACHE_DURATION_SECONDS: u64 = 86400;

/// Placeholder for the latest set code, replaced on load and on fetch.
pub const REPLACE_PHRASE_LATEST: &str = "{LATEST}";
/// Placeholder for a Cube's start date, replaced with today minus 30 days.
pub const REPLACE_PHRASE_DATE_SHIFT: &str = "{DATESHIFT}";

/// Python: the URL inside `retrieve_scryfall_sets`.
pub const SCRYFALL_SETS_URL: &str = "https://api.scryfall.com/sets";
/// Python: the URL inside `retrieve_17lands_sets`.
pub const SEVENTEEN_LANDS_FILTERS_URL: &str = "https://www.17lands.com/data/filters";

/// Retries used by [`LimitedSets::retrieve_limited_sets`] (Python default).
const RETRIES: u32 = 2;
/// Wait between retries (Python default: 2 s).
const RETRY_WAIT: Duration = Duration::from_secs(2);

static ALCHEMY_CODE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Y\d{2}[A-Za-z]{3}$").unwrap());
static ALCHEMY_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[yY]\d{2}$").unwrap());
static ALCHEMY_PARENT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[yY](\w{3})$").unwrap());

/// Python: `API_HEADERS["User-Agent"]`.
fn user_agent() -> String {
    format!("MTGADraftTool/{}", constants::APPLICATION_VERSION)
}

/// Python: `API_HEADERS["Accept"]`.
const ACCEPT: &str = "application/json;q=0.9,*/*;q=0.8";

/// Errors from fetching or reading the set data.
#[derive(Debug, thiserror::Error)]
pub enum SetsError {
    /// The HTTP request failed or its body could not be read.
    #[error("request failed: {0}")]
    Request(String),
    /// The response or cache file is not valid JSON.
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// The JSON is missing a field, or a field has the wrong shape.
    #[error("missing or malformed `{0}` in set data")]
    Shape(&'static str),
}

/// Fetches a URL and returns its parsed JSON body. The trait lets tests supply
/// canned responses in place of the network.
pub trait JsonFetcher {
    /// GETs `url` and parses the body as JSON. Any non-success HTTP status is
    /// an error, as with Python's `urlopen`.
    fn get_json(&self, url: &str) -> Result<Value, SetsError>;
}

/// The [`JsonFetcher`] the app uses: ureq with the Python `API_HEADERS`.
#[derive(Debug, Clone)]
pub struct HttpFetcher {
    agent: ureq::Agent,
}

impl HttpFetcher {
    /// Builds an agent with a 5 s timeout per request.
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
        }
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl JsonFetcher for HttpFetcher {
    fn get_json(&self, url: &str) -> Result<Value, SetsError> {
        let mut response = self
            .agent
            .get(url)
            .header("User-Agent", user_agent())
            .header("Accept", ACCEPT)
            .call()
            .map_err(|error| SetsError::Request(error.to_string()))?;
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| SetsError::Request(error.to_string()))?;
        Ok(serde_json::from_str(&body)?)
    }
}

/// Python: `SetInfo`. Metadata for one set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetInfo {
    pub arena: Vec<String>,
    pub scryfall: Vec<String>,
    pub seventeenlands: Vec<String>,
    pub formats: Vec<String>,
    pub set_code: String,
    pub start_date: String,
}

impl Default for SetInfo {
    fn default() -> Self {
        Self {
            arena: Vec::new(),
            scryfall: Vec::new(),
            seventeenlands: Vec::new(),
            formats: Vec::new(),
            set_code: String::new(),
            start_date: constants::START_DATE_DEFAULT.to_owned(),
        }
    }
}

/// Python: `SpecialEvent`. A queue that is not a set (Arena Open, Qualifier).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpecialEvent {
    pub label: String,
    pub r#type: String,
    pub set_code: String,
    pub keywords: Vec<String>,
    pub number_of_players: i64,
}

impl Default for SpecialEvent {
    fn default() -> Self {
        Self {
            label: String::new(),
            r#type: String::new(),
            set_code: String::new(),
            keywords: Vec::new(),
            number_of_players: 8,
        }
    }
}

fn special_event(label: &str, r#type: &str, keywords: &[&str]) -> SpecialEvent {
    SpecialEvent {
        label: label.to_owned(),
        r#type: r#type.to_owned(),
        set_code: REPLACE_PHRASE_LATEST.to_owned(),
        keywords: keywords.iter().map(|k| (*k).to_owned()).collect(),
        ..SpecialEvent::default()
    }
}

/// Python: `SetDictionary`. The whole set list, as stored in the cache file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetDictionary {
    pub version: i64,
    pub latest_set: String,
    pub data: IndexMap<String, SetInfo>,
    pub special_events: Vec<SpecialEvent>,
}

impl Default for SetDictionary {
    fn default() -> Self {
        Self {
            version: 0,
            latest_set: String::new(),
            data: IndexMap::new(),
            special_events: vec![
                special_event("OpenDay1", "Sealed", &["ArenaOpen", "Day1"]),
                special_event("OpenDay2", "PremierDraft", &["ArenaOpen", "Day2"]),
                special_event("QualSealed", "Sealed", &["Qualifier"]),
                special_event("QualDraft", "PremierDraft", &["Qualifier", "Draft"]),
            ],
        }
    }
}

/// Python: `shift_date`. Shifts `start_date` by `shifted_days`, optionally
/// moves forward to the next weekday `next_dow` (Monday = 0), and formats the
/// result with `string_format` (empty string when no format is given).
///
/// On failure (out of range, or a bad format) Python returns `date.min` and
/// `""`. This returns the same values.
pub fn shift_date(
    start_date: NaiveDate,
    shifted_days: i64,
    string_format: Option<&str>,
    next_dow: Option<i64>,
) -> (NaiveDate, String) {
    let failed = || (date_min(), String::new());

    let Some(mut shifted) =
        TimeDelta::try_days(shifted_days).and_then(|delta| start_date.checked_add_signed(delta))
    else {
        log::error!("shift_date: {start_date} + {shifted_days} days is out of range");
        return failed();
    };

    if let Some(dow) = next_dow
        && (0..=6).contains(&dow)
    {
        let current = i64::from(shifted.weekday().num_days_from_monday());
        let ahead = (dow - current).rem_euclid(7);
        let Some(next) =
            TimeDelta::try_days(ahead).and_then(|delta| shifted.checked_add_signed(delta))
        else {
            return failed();
        };
        shifted = next;
    }

    let text = match string_format {
        Some(format) if !format.is_empty() => {
            let mut text = String::new();
            if std::fmt::Write::write_fmt(&mut text, format_args!("{}", shifted.format(format)))
                .is_err()
            {
                return failed();
            }
            text
        }
        _ => String::new(),
    };
    (shifted, text)
}

/// Python's `datetime.date.min` (0001-01-01).
fn date_min() -> NaiveDate {
    NaiveDate::from_ymd_opt(1, 1, 1).expect("0001-01-01 is a valid date")
}

/// Python: `truthiness` of a JSON value (`if value:`).
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// The `"Cube"` sets name their code by removing the spaces: `"Cube - Powered"`
/// gives `"CUBE-POWERED"`. Other sets use the first word, upper-cased.
fn code_from_name(name: &str) -> String {
    if name.contains("Cube") {
        name.replace(' ', "").to_uppercase()
    } else {
        name.split(' ').next().unwrap_or("").to_uppercase()
    }
}

/// Python: `__process_scryfall_sets_alchemy`. `None` where Python raises.
fn alchemy_set_info(set_code: &str, data: &Value) -> Option<SetInfo> {
    let has_parent = data.get("parent_set_code").is_some();
    let has_block = data.get("block_code").is_some();
    if has_parent && has_block {
        let block = data.get("block_code")?.as_str()?.to_uppercase();
        let parent = data.get("parent_set_code")?.as_str()?.to_uppercase();
        return Some(scryfall_info(&format!("{block}{parent}")));
    }
    if has_block {
        let block = data.get("block_code")?.as_str()?;
        if ALCHEMY_BLOCK_RE.is_match(block)
            && let Some(captures) = ALCHEMY_PARENT_RE.captures(set_code)
        {
            let parent = captures[1].to_uppercase();
            return Some(scryfall_info(&format!("{}{parent}", block.to_uppercase())));
        }
    }
    Some(scryfall_info(&set_code.to_uppercase()))
}

/// A Scryfall-derived [`SetInfo`]: the 17Lands code is `code`, and the set is
/// open to all Arena players.
fn scryfall_info(code: &str) -> SetInfo {
    SetInfo {
        arena: vec![constants::SET_SELECTION_ALL.to_owned()],
        seventeenlands: vec![code.to_owned()],
        ..SetInfo::default()
    }
}

/// `"Y23ONE"`-style alchemy codes. Those sets are merged into their own group.
fn is_alchemy_code(set_code: &str) -> bool {
    ALCHEMY_CODE_RE.is_match(set_code)
}

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

/// Python: `LimitedSets`. Builds the set list from 17Lands and Scryfall, or
/// reads it from the cache file.
pub struct LimitedSets {
    pub sets_file_location: PathBuf,
    pub limited_sets: SetDictionary,
    pub sets_scryfall: SetDictionary,
    pub sets_17lands: SetDictionary,
    pub latest_set: String,
    fetcher: Box<dyn JsonFetcher>,
}

impl LimitedSets {
    /// Uses `sets_file_location` as the cache and `fetcher` for the network.
    pub fn new(sets_file_location: impl Into<PathBuf>, fetcher: Box<dyn JsonFetcher>) -> Self {
        Self {
            sets_file_location: sets_file_location.into(),
            limited_sets: SetDictionary::default(),
            sets_scryfall: SetDictionary::default(),
            sets_17lands: SetDictionary::default(),
            latest_set: String::new(),
            fetcher,
        }
    }

    /// Like [`LimitedSets::new`], using the ureq [`HttpFetcher`].
    pub fn with_http(sets_file_location: impl Into<PathBuf>) -> Self {
        Self::new(sets_file_location, Box::new(HttpFetcher::new()))
    }

    /// Python: `retrieve_limited_sets`. Returns the cached list while it is
    /// fresh. Otherwise it fetches 17Lands and Scryfall, merges them, and
    /// writes the cache.
    pub fn retrieve_limited_sets(&mut self) -> &SetDictionary {
        let today = Local::now().date_naive();
        self.retrieve_limited_sets_on(today)
    }

    fn retrieve_limited_sets_on(&mut self, today: NaiveDate) -> &SetDictionary {
        self.limited_sets = SetDictionary::default();
        if self.is_cache_valid() {
            log::info!("Using cached set list.");
            self.limited_sets = self.read_sets_file().0;
            self.substitute_strings(today);
            return &self.limited_sets;
        }

        log::info!("Cache expired or missing. Fetching new set list from network.");
        self.retrieve_17lands_sets(RETRIES, RETRY_WAIT);
        self.retrieve_scryfall_sets(RETRIES, RETRY_WAIT);
        self.assemble_limited_sets();
        self.substitute_strings(today);
        let mut sets = std::mem::take(&mut self.limited_sets);
        self.write_sets_file(&mut sets);
        self.limited_sets = sets;
        &self.limited_sets
    }

    /// Python: `_is_cache_valid`. The file exists and is less than
    /// [`CACHE_DURATION_SECONDS`] old.
    pub fn is_cache_valid(&self) -> bool {
        is_cache_valid_at(&self.sets_file_location, SystemTime::now())
    }

    /// Python: `retrieve_scryfall_sets`. Fetches every page of `/sets`, keeps
    /// the supported set types, and stops at [`TOTAL_SCRYFALL_SETS`]. A failed
    /// request is retried `retries` times in all, waiting `wait` between tries.
    pub fn retrieve_scryfall_sets(&mut self, retries: u32, wait: Duration) -> &SetDictionary {
        self.sets_scryfall = SetDictionary::default();
        let mut url = SCRYFALL_SETS_URL.to_owned();
        let mut retries = retries;
        while retries > 0 {
            match self.fetch_scryfall_pages(&mut url) {
                Ok(()) => break,
                Err(error) => {
                    log::error!("limited_sets.retrieve_scryfall_sets - {error}");
                    retries -= 1;
                    if retries > 0 {
                        thread::sleep(wait);
                    }
                }
            }
        }
        &self.sets_scryfall
    }

    /// Fetches pages starting at `url`. `url` ends up at the page that failed,
    /// so a retry continues from there (as in Python).
    fn fetch_scryfall_pages(&mut self, url: &mut String) -> Result<(), SetsError> {
        let mut page = self.fetcher.get_json(url)?;
        loop {
            let data = page
                .get("data")
                .and_then(Value::as_array)
                .ok_or(SetsError::Shape("data"))?;
            self.process_scryfall_sets(data);

            let has_more = page.get("has_more").ok_or(SetsError::Shape("has_more"))?;
            if !truthy(has_more) {
                return Ok(());
            }
            *url = page
                .get("next_page")
                .and_then(Value::as_str)
                .ok_or(SetsError::Shape("next_page"))?
                .to_owned();
            page = self.fetcher.get_json(url)?;
        }
    }

    /// Python: `retrieve_17lands_sets`. Fetches the 17Lands filters once,
    /// retrying a failed request. A processing error is logged without a retry,
    /// as in Python, and the sets read so far are kept.
    pub fn retrieve_17lands_sets(&mut self, retries: u32, wait: Duration) -> &SetDictionary {
        self.sets_17lands = SetDictionary::default();
        let mut retries = retries;
        while retries > 0 {
            match self.fetcher.get_json(SEVENTEEN_LANDS_FILTERS_URL) {
                Ok(json) => {
                    if let Err(error) = self.process_17lands_sets(&json) {
                        log::error!("{error}");
                    }
                    break;
                }
                Err(error) => {
                    log::error!("limited_sets.retrieve_17lands_sets - {error}");
                    retries -= 1;
                    if retries > 0 {
                        thread::sleep(wait);
                    }
                }
            }
        }
        &self.sets_17lands
    }

    /// Python: `read_sets_file`. Returns the cached list and whether it was
    /// read. A missing, invalid or older cache gives an empty list at the
    /// current version, and `false`.
    pub fn read_sets_file(&self) -> (SetDictionary, bool) {
        let empty = SetDictionary {
            version: LIMITED_SETS_VERSION,
            ..SetDictionary::default()
        };
        let parsed = fs::read_to_string(&self.sets_file_location)
            .ok()
            .and_then(|text| serde_json::from_str::<SetDictionary>(&text).ok());
        let Some(mut sets) = parsed else {
            return (empty, false);
        };
        if sets.version < LIMITED_SETS_VERSION {
            return (empty, false);
        }
        for (name, info) in sets.data.iter_mut() {
            if name.contains("Cube") {
                info.set_code = name.replace(' ', "").to_uppercase();
            } else if info.set_code.is_empty() {
                info.set_code = name.split(' ').next().unwrap_or("").to_uppercase();
            }
        }
        (sets, true)
    }

    /// Python: `write_sets_file`. Sets `version` to [`LIMITED_SETS_VERSION`] and
    /// writes the list as pretty JSON with non-ASCII escaped. Returns `false`
    /// and logs the error when the write fails.
    pub fn write_sets_file(&self, sets_object: &mut SetDictionary) -> bool {
        sets_object.version = LIMITED_SETS_VERSION;
        let result = to_ascii_json(sets_object)
            .map_err(io::Error::other)
            .and_then(|json| fs::write(&self.sets_file_location, json));
        match result {
            Ok(()) => true,
            Err(error) => {
                log::error!("Failed to write sets file: {error}");
                false
            }
        }
    }

    /// Python: `__assemble_limited_sets`.
    fn assemble_limited_sets(&mut self) {
        let (mut read_sets, _) = self.read_sets_file();
        if !self.latest_set.is_empty() {
            read_sets.latest_set = self.latest_set.clone();
        }
        self.limited_sets = if self.sets_17lands.data.is_empty() {
            read_sets
        } else {
            self.append_limited_sets(read_sets)
        };
    }

    /// Python: `__append_limited_sets`. Merges the Scryfall and 17Lands sets.
    /// Alchemy sets go last. Sets in the cache win over fetched ones.
    fn append_limited_sets(&self, read_sets: SetDictionary) -> SetDictionary {
        let mut temp = SetDictionary {
            version: LIMITED_SETS_VERSION,
            ..SetDictionary::default()
        };
        let mut alchemy_sets: IndexMap<String, SetInfo> = IndexMap::new();

        if !self.sets_scryfall.data.is_empty() && !self.sets_17lands.data.is_empty() {
            let mut set_codes_to_remove: Vec<String> = Vec::new();

            for (set_name, set_fields) in &self.sets_scryfall.data {
                // Scryfall entries always carry one 17Lands code (Python: [0]).
                let Some(set_code) = set_fields.seventeenlands.first() else {
                    continue;
                };
                if let Some(seventeen_lands) = self.sets_17lands.data.get(set_code) {
                    if is_alchemy_code(set_code) {
                        alchemy_sets.insert(set_name.clone(), seventeen_lands.clone());
                    } else {
                        temp.data.insert(set_name.clone(), seventeen_lands.clone());
                    }
                    set_codes_to_remove.push(set_code.clone());
                } else {
                    // Keep Scryfall sets that 17Lands does not have yet, so
                    // Day 1 card data and tier lists still work.
                    temp.data.insert(set_name.clone(), set_fields.clone());
                }
            }

            for (set_code, set_fields) in &self.sets_17lands.data {
                if !set_codes_to_remove.contains(set_code) {
                    if is_alchemy_code(set_code) {
                        alchemy_sets.insert(set_code.clone(), set_fields.clone());
                    } else {
                        temp.data.insert(set_code.clone(), set_fields.clone());
                    }
                }
            }
        }

        let latest_set = read_sets.latest_set;
        for (name, info) in read_sets.data {
            temp.data.insert(name, info);
        }
        for (name, info) in alchemy_sets {
            temp.data.insert(name, info);
        }
        temp.latest_set = latest_set;
        temp
    }

    /// Python: `__process_17lands_sets`. Each error it returns stops processing
    /// at that point; sets added before it stay.
    fn process_17lands_sets(&mut self, data: &Value) -> Result<(), SetsError> {
        let expansions = data
            .get("expansions")
            .and_then(Value::as_array)
            .ok_or(SetsError::Shape("expansions"))?;
        for card_set in expansions {
            let card_set = card_set.as_str().ok_or(SetsError::Shape("expansions"))?;
            let info = SetInfo {
                arena: vec![constants::SET_SELECTION_ALL.to_owned()],
                seventeenlands: vec![card_set.to_owned()],
                set_code: code_from_name(card_set),
                ..SetInfo::default()
            };
            self.sets_17lands.data.insert(card_set.to_owned(), info);
        }

        let start_dates = data
            .get("start_dates")
            .and_then(Value::as_object)
            .ok_or(SetsError::Shape("start_dates"))?;
        for (card_set, date_string) in start_dates {
            let Some(info) = self.sets_17lands.data.get_mut(card_set) else {
                continue;
            };
            info.start_date = if card_set.contains("Cube") {
                REPLACE_PHRASE_DATE_SHIFT.to_owned()
            } else {
                let text = date_string
                    .as_str()
                    .ok_or(SetsError::Shape("start_dates"))?;
                text.split('T').next().unwrap_or("").to_owned()
            };
        }

        let formats_by_expansion = data
            .get("formats_by_expansion")
            .and_then(Value::as_object)
            .ok_or(SetsError::Shape("formats_by_expansion"))?;
        for (card_set, formats) in formats_by_expansion {
            let Some(info) = self.sets_17lands.data.get_mut(card_set) else {
                continue;
            };
            let formats = formats
                .as_array()
                .ok_or(SetsError::Shape("formats_by_expansion"))?
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<&str>>();
            // Known formats first, in the order they appear in the data, then
            // the rest of the known formats.
            info.formats = formats
                .iter()
                .filter(|format| constants::LIMITED_TYPE_LIST.contains(format))
                .map(|format| (*format).to_owned())
                .chain(
                    constants::LIMITED_TYPE_LIST
                        .iter()
                        .filter(|format| !formats.contains(format))
                        .map(|format| (*format).to_owned()),
                )
                .collect();
        }

        if let Some((_, first)) = self.sets_17lands.data.get_index(0) {
            self.latest_set = first.set_code.clone();
        }
        Ok(())
    }

    /// Python: `__process_scryfall_sets`. One bad entry is skipped. The 50-set
    /// limit counts entries already in the list, across pages.
    fn process_scryfall_sets(&mut self, data: &[Value]) {
        let mut counter = self.sets_scryfall.data.len();
        for card_set in data {
            let (Some(set_name), Some(set_code), Some(set_type)) = (
                str_field(card_set, "name"),
                str_field(card_set, "code"),
                str_field(card_set, "set_type"),
            ) else {
                continue;
            };
            if !constants::SUPPORTED_SET_TYPES.contains(&set_type) {
                continue;
            }
            if counter >= TOTAL_SCRYFALL_SETS {
                break;
            }

            let info = if set_type == constants::SET_TYPE_ALCHEMY {
                match alchemy_set_info(set_code, card_set) {
                    Some(info) => info,
                    None => continue,
                }
            } else {
                // Masters sets count only when they are digital.
                if set_type == constants::SET_TYPE_MASTERS {
                    match card_set.get("digital") {
                        Some(digital) if truthy(digital) => {}
                        _ => continue,
                    }
                }
                scryfall_info(&set_code.to_uppercase())
            };
            self.sets_scryfall.data.insert(set_name.to_owned(), info);
            counter += 1;
        }
    }

    /// Python: `__substitute_strings`. Fills in the latest set code and the
    /// Cube start dates. Done before the cache is written, so the file holds
    /// real values.
    fn substitute_strings(&mut self, today: NaiveDate) {
        let latest = if self.latest_set.is_empty() {
            self.limited_sets.latest_set.clone()
        } else {
            self.latest_set.clone()
        };
        for event in &mut self.limited_sets.special_events {
            if event.set_code == REPLACE_PHRASE_LATEST && !latest.is_empty() {
                event.set_code = latest.clone();
            }
        }
        for info in self.limited_sets.data.values_mut() {
            if info.start_date == REPLACE_PHRASE_DATE_SHIFT {
                info.start_date =
                    shift_date(today, DATE_SHIFT_OFFSET_DAYS, Some("%Y-%m-%d"), None).1;
            }
        }
    }
}

/// [`LimitedSets::is_cache_valid`] at a given time. A file modified after `now`
/// counts as valid, as Python's negative age does.
fn is_cache_valid_at(path: &Path, now: SystemTime) -> bool {
    let Ok(modified) = fs::metadata(path).and_then(|meta| meta.modified()) else {
        return false;
    };
    match now.duration_since(modified) {
        Ok(age) => age < Duration::from_secs(CACHE_DURATION_SECONDS),
        Err(_) => true,
    }
}

/// [`to_pretty_json`] with every non-ASCII character escaped as `\uXXXX`, the
/// way Python's `json.dump` writes it. Non-ASCII text appears only inside
/// strings, so this does not touch any structural whitespace.
fn to_ascii_json<T: Serialize>(value: &T) -> serde_json::Result<String> {
    let text = to_pretty_json(value)?;
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf).iter() {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::{HashMap, VecDeque};
    use std::rc::Rc;
    use std::time::SystemTime;

    type Response = Result<Value, String>;

    /// Serves queued responses per URL and records every request URL.
    struct FakeFetcher {
        responses: RefCell<HashMap<String, VecDeque<Response>>>,
        calls: Rc<RefCell<Vec<String>>>,
    }

    impl JsonFetcher for FakeFetcher {
        fn get_json(&self, url: &str) -> Result<Value, SetsError> {
            self.calls.borrow_mut().push(url.to_owned());
            let next = self
                .responses
                .borrow_mut()
                .get_mut(url)
                .and_then(VecDeque::pop_front);
            match next {
                Some(Ok(value)) => Ok(value),
                Some(Err(message)) => Err(SetsError::Request(message)),
                None => Err(SetsError::Request(format!("no response queued for {url}"))),
            }
        }
    }

    /// A fetcher with `queue` as its responses, plus the shared call log.
    fn fake_fetcher(
        queue: &[(&str, Response)],
    ) -> (Box<dyn JsonFetcher>, Rc<RefCell<Vec<String>>>) {
        let mut responses: HashMap<String, VecDeque<Response>> = HashMap::new();
        for (url, response) in queue {
            responses
                .entry((*url).to_owned())
                .or_default()
                .push_back(response.clone());
        }
        let calls = Rc::new(RefCell::new(Vec::new()));
        let fetcher = FakeFetcher {
            responses: RefCell::new(responses),
            calls: Rc::clone(&calls),
        };
        (Box::new(fetcher), calls)
    }

    /// Python: `Temp/unit_test_sets.json`, in a scratch folder per test.
    fn sets_file(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("set_list.json")
    }

    fn no_fetch() -> Box<dyn JsonFetcher> {
        fake_fetcher(&[]).0
    }

    #[test]
    fn shift_date_moves_days_and_formats() {
        let start = NaiveDate::from_ymd_opt(2024, 5, 15).unwrap();
        let (shifted, text) = shift_date(start, -30, Some("%Y-%m-%d"), None);
        assert_eq!(shifted, NaiveDate::from_ymd_opt(2024, 4, 15).unwrap());
        assert_eq!(text, "2024-04-15");
    }

    #[test]
    fn shift_date_without_format_gives_empty_string() {
        let start = NaiveDate::from_ymd_opt(2024, 5, 15).unwrap();
        assert_eq!(shift_date(start, 1, None, None).1, "");
        assert_eq!(shift_date(start, 1, Some(""), None).1, "");
    }

    #[test]
    fn shift_date_next_weekday_uses_python_monday_zero() {
        // 2024-05-15 is a Wednesday (weekday 2). The next Monday (0) is 2024-05-20.
        let start = NaiveDate::from_ymd_opt(2024, 5, 15).unwrap();
        assert_eq!(
            shift_date(start, 0, None, Some(0)).0,
            NaiveDate::from_ymd_opt(2024, 5, 20).unwrap()
        );
        // Already on the target weekday: no move.
        assert_eq!(shift_date(start, 0, None, Some(2)).0, start);
        // An out-of-range weekday is ignored.
        assert_eq!(shift_date(start, 0, None, Some(7)).0, start);
    }

    #[test]
    fn shift_date_out_of_range_gives_date_min() {
        let start = NaiveDate::from_ymd_opt(2024, 5, 15).unwrap();
        let (shifted, text) = shift_date(start, i64::MAX / 2, Some("%Y"), None);
        assert_eq!(shifted, date_min());
        assert_eq!(text, "");
    }

    #[test]
    fn cache_missing_file_is_invalid() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_cache_valid_at(&sets_file(&dir), SystemTime::now()));
    }

    #[test]
    fn cache_age_is_compared_with_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = sets_file(&dir);
        fs::write(&path, "{}").unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let fresh = modified + Duration::from_secs(CACHE_DURATION_SECONDS - 1);
        let stale = modified + Duration::from_secs(CACHE_DURATION_SECONDS);
        assert!(is_cache_valid_at(&path, fresh));
        assert!(!is_cache_valid_at(&path, stale));
    }

    #[test]
    fn cache_modified_in_the_future_is_valid() {
        let dir = tempfile::tempdir().unwrap();
        let path = sets_file(&dir);
        fs::write(&path, "{}").unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        assert!(is_cache_valid_at(&path, modified - Duration::from_secs(60)));
    }

    #[test]
    fn code_from_name_handles_cubes_and_words() {
        assert_eq!(code_from_name("Cube - Powered"), "CUBE-POWERED");
        assert_eq!(code_from_name("Cube"), "CUBE");
        assert_eq!(code_from_name("Through the Omenpaths"), "THROUGH");
        assert_eq!(code_from_name("OM1"), "OM1");
    }

    #[test]
    fn alchemy_info_uses_parent_and_block_codes() {
        let both = json!({"parent_set_code": "one", "block_code": "y23"});
        assert_eq!(
            alchemy_set_info("yone", &both).unwrap().seventeenlands,
            vec!["Y23ONE".to_owned()]
        );
        // A block like "y23" with a `y` + three-letter code in the set code.
        let block_only = json!({"block_code": "y23"});
        assert_eq!(
            alchemy_set_info("yone", &block_only)
                .unwrap()
                .seventeenlands,
            vec!["Y23ONE".to_owned()]
        );
        // A block that is not `y` + two digits falls back to the set code.
        let other = json!({"block_code": "abc"});
        assert_eq!(
            alchemy_set_info("yone", &other).unwrap().seventeenlands,
            vec!["YONE".to_owned()]
        );
        // A non-string value makes Python raise, so there is no set.
        let bad = json!({"parent_set_code": 5, "block_code": "y23"});
        assert!(alchemy_set_info("yone", &bad).is_none());
    }

    #[test]
    fn read_sets_file_names_cubes_and_fills_missing_codes() {
        let dir = tempfile::tempdir().unwrap();
        let path = sets_file(&dir);
        fs::write(
            &path,
            r#"{"version": 7, "data": {"Cube - Powered": {"start_date": "{DATESHIFT}"},
                 "Through the Omenpaths": {}}}"#,
        )
        .unwrap();
        let sets = LimitedSets::new(path, no_fetch());
        let (read, ok) = sets.read_sets_file();
        assert!(ok);
        assert_eq!(read.data["Cube - Powered"].set_code, "CUBE-POWERED");
        assert_eq!(read.data["Through the Omenpaths"].set_code, "THROUGH");
        // No special_events in the file, so the defaults apply.
        assert_eq!(read.special_events, SetDictionary::default().special_events);
    }

    #[test]
    fn read_sets_file_old_version_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = sets_file(&dir);
        fs::write(&path, r#"{"version": 6, "data": {"OTJ": {}}}"#).unwrap();
        let sets = LimitedSets::new(path, no_fetch());
        let (read, ok) = sets.read_sets_file();
        assert!(!ok);
        assert!(read.data.is_empty());
        assert_eq!(read.version, LIMITED_SETS_VERSION);
    }

    #[test]
    fn write_sets_file_escapes_non_ascii_and_sets_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = sets_file(&dir);
        let sets = LimitedSets::new(path.clone(), no_fetch());
        let mut dictionary = SetDictionary::default();
        dictionary.data.insert(
            "Café 😀".to_owned(),
            SetInfo {
                set_code: "CAFÉ".to_owned(),
                ..SetInfo::default()
            },
        );
        assert!(sets.write_sets_file(&mut dictionary));
        assert_eq!(dictionary.version, LIMITED_SETS_VERSION);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.is_ascii());
        assert!(text.contains(r"Caf\u00e9 \ud83d\ude00"));
        let (read, ok) = sets.read_sets_file();
        assert!(ok);
        assert_eq!(read.data["Café 😀"].set_code, "CAFÉ");
    }

    #[test]
    fn write_sets_file_failure_returns_false() {
        let dir = tempfile::tempdir().unwrap();
        // The parent folder does not exist, so the write fails.
        let path = dir.path().join("missing").join("set_list.json");
        let sets = LimitedSets::new(path.clone(), no_fetch());
        assert!(!sets.write_sets_file(&mut SetDictionary::default()));
        assert!(!path.exists());
    }

    #[test]
    fn process_17lands_error_keeps_partial_sets_and_no_latest() {
        let dir = tempfile::tempdir().unwrap();
        let mut sets = LimitedSets::new(sets_file(&dir), no_fetch());
        // No "start_dates", so processing stops after the expansions.
        let data = json!({"expansions": ["OTJ", "WOE"]});
        let result = sets.process_17lands_sets(&data);
        assert!(matches!(result, Err(SetsError::Shape("start_dates"))));
        assert_eq!(sets.sets_17lands.data.len(), 2);
        assert_eq!(sets.sets_17lands.data["OTJ"].start_date, "2019-01-01");
        assert!(sets.latest_set.is_empty());
    }

    #[test]
    fn process_17lands_formats_put_known_types_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut sets = LimitedSets::new(sets_file(&dir), no_fetch());
        let data = json!({
            "expansions": ["CORE"],
            "start_dates": {"CORE": "2021-03-26T00:00:00Z"},
            "formats_by_expansion": {"CORE": ["PremierDraft", "Unknown", 3]}
        });
        sets.process_17lands_sets(&data).unwrap();
        assert_eq!(
            sets.sets_17lands.data["CORE"].formats,
            [
                "PremierDraft",
                "QuickDraft",
                "TradDraft",
                "Sealed",
                "TradSealed",
                "PickTwoDraft",
                "PickTwoTradDraft",
                "ContenderDraft",
            ]
        );
        assert_eq!(sets.latest_set, "CORE");
    }

    #[test]
    fn cube_start_date_is_not_read_as_a_date() {
        let dir = tempfile::tempdir().unwrap();
        let mut sets = LimitedSets::new(sets_file(&dir), no_fetch());
        // Python never touches a Cube's start date, so a non-string is harmless.
        let data = json!({"expansions": ["Cube"], "start_dates": {"Cube": 42},
            "formats_by_expansion": {}});
        sets.process_17lands_sets(&data).unwrap();
        assert_eq!(
            sets.sets_17lands.data["Cube"].start_date,
            REPLACE_PHRASE_DATE_SHIFT
        );
    }

    #[test]
    fn substitute_strings_fills_latest_and_cube_dates() {
        let dir = tempfile::tempdir().unwrap();
        let mut sets = LimitedSets::new(sets_file(&dir), no_fetch());
        sets.latest_set = "MKM".to_owned();
        sets.limited_sets.data.insert(
            "Cube".to_owned(),
            SetInfo {
                start_date: REPLACE_PHRASE_DATE_SHIFT.to_owned(),
                ..SetInfo::default()
            },
        );
        sets.substitute_strings(NaiveDate::from_ymd_opt(2024, 5, 15).unwrap());
        assert_eq!(sets.limited_sets.data["Cube"].start_date, "2024-04-15");
        assert!(
            sets.limited_sets
                .special_events
                .iter()
                .all(|event| event.set_code == "MKM")
        );
    }

    #[test]
    fn scryfall_masters_need_digital_and_the_limit_caps_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let mut sets = LimitedSets::new(sets_file(&dir), no_fetch());
        let mut entries: Vec<Value> = vec![
            json!({"name": "Paper Masters", "code": "pm", "set_type": "masters", "digital": false}),
            json!({"name": "Digital Masters", "code": "dm", "set_type": "masters", "digital": true}),
            json!({"name": "Not Supported", "code": "ns", "set_type": "funny"}),
            json!({"name": "No Digital Flag", "code": "nd", "set_type": "masters"}),
        ];
        for i in 0..(TOTAL_SCRYFALL_SETS + 5) {
            entries.push(json!({
                "name": format!("Expansion {i}"),
                "code": format!("e{i}"),
                "set_type": "expansion",
            }));
        }
        sets.process_scryfall_sets(&entries);
        assert!(sets.sets_scryfall.data.contains_key("Digital Masters"));
        assert!(!sets.sets_scryfall.data.contains_key("Paper Masters"));
        assert!(!sets.sets_scryfall.data.contains_key("Not Supported"));
        assert!(!sets.sets_scryfall.data.contains_key("No Digital Flag"));
        assert_eq!(sets.sets_scryfall.data.len(), TOTAL_SCRYFALL_SETS);
    }

    #[test]
    fn retrieve_17lands_retries_until_the_last_try() {
        let dir = tempfile::tempdir().unwrap();
        let (fetcher, calls) = fake_fetcher(&[
            (SEVENTEEN_LANDS_FILTERS_URL, Err("down".to_owned())),
            (SEVENTEEN_LANDS_FILTERS_URL, Err("still down".to_owned())),
            (
                SEVENTEEN_LANDS_FILTERS_URL,
                Ok(json!({"expansions": ["OTJ"]})),
            ),
        ]);
        let mut sets = LimitedSets::new(sets_file(&dir), fetcher);
        // Two tries in all: the third queued response is never asked for.
        sets.retrieve_17lands_sets(2, Duration::ZERO);
        assert_eq!(calls.borrow().len(), 2);
        assert!(sets.sets_17lands.data.is_empty());
    }

    #[test]
    fn retrieve_17lands_succeeds_on_a_retry() {
        let dir = tempfile::tempdir().unwrap();
        let (fetcher, calls) = fake_fetcher(&[
            (SEVENTEEN_LANDS_FILTERS_URL, Err("down".to_owned())),
            (
                SEVENTEEN_LANDS_FILTERS_URL,
                Ok(json!({
                    "expansions": ["OTJ"],
                    "start_dates": {"OTJ": "2024-04-16T15:00:00Z"},
                    "formats_by_expansion": {"OTJ": ["PremierDraft"]}
                })),
            ),
        ]);
        let mut sets = LimitedSets::new(sets_file(&dir), fetcher);
        sets.retrieve_17lands_sets(2, Duration::ZERO);
        assert_eq!(calls.borrow().len(), 2);
        assert_eq!(sets.sets_17lands.data["OTJ"].start_date, "2024-04-16");
        assert_eq!(sets.latest_set, "OTJ");
    }

    #[test]
    fn scryfall_pages_follow_next_page_and_retry_from_the_failed_page() {
        let dir = tempfile::tempdir().unwrap();
        let page_two = "https://example.test/sets?page=2";
        let (fetcher, calls) = fake_fetcher(&[
            (
                SCRYFALL_SETS_URL,
                Ok(json!({
                    "has_more": true,
                    "next_page": page_two,
                    "data": [{"name": "One", "code": "one", "set_type": "expansion"}]
                })),
            ),
            (page_two, Err("timeout".to_owned())),
            (
                page_two,
                Ok(json!({
                    "has_more": false,
                    "data": [{"name": "Two", "code": "two", "set_type": "expansion"}]
                })),
            ),
        ]);
        let mut sets = LimitedSets::new(sets_file(&dir), fetcher);
        sets.retrieve_scryfall_sets(2, Duration::ZERO);
        assert_eq!(*calls.borrow(), [SCRYFALL_SETS_URL, page_two, page_two]);
        assert_eq!(sets.sets_scryfall.data.len(), 2);
        assert_eq!(sets.sets_scryfall.data["Two"].seventeenlands, ["TWO"]);
    }

    #[test]
    fn scryfall_missing_has_more_is_a_failed_try() {
        let dir = tempfile::tempdir().unwrap();
        let (fetcher, calls) = fake_fetcher(&[(
            SCRYFALL_SETS_URL,
            Ok(json!({"data": [{"name": "One", "code": "one", "set_type": "expansion"}]})),
        )]);
        let mut sets = LimitedSets::new(sets_file(&dir), fetcher);
        sets.retrieve_scryfall_sets(2, Duration::ZERO);
        // The page is malformed, so both tries fail. Its entries are still
        // merged, as in Python, since processing runs before the check.
        assert_eq!(calls.borrow().len(), 2);
        assert!(sets.sets_scryfall.data.contains_key("One"));
    }

    #[test]
    fn alchemy_sets_are_grouped_after_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let mut sets = LimitedSets::new(sets_file(&dir), no_fetch());
        sets.sets_scryfall
            .data
            .insert("Alchemy: Phyrexia".to_owned(), scryfall_info("Y23ONE"));
        sets.sets_scryfall
            .data
            .insert("Phyrexia".to_owned(), scryfall_info("ONE"));
        sets.sets_17lands.data.insert(
            "Y23ONE".to_owned(),
            SetInfo {
                set_code: "Y23ONE".to_owned(),
                ..SetInfo::default()
            },
        );
        sets.sets_17lands.data.insert(
            "ONE".to_owned(),
            SetInfo {
                set_code: "ONE".to_owned(),
                ..SetInfo::default()
            },
        );
        let merged = sets.append_limited_sets(SetDictionary::default());
        let names: Vec<&str> = merged.data.keys().map(String::as_str).collect();
        assert_eq!(names, ["Phyrexia", "Alchemy: Phyrexia"]);
        assert_eq!(merged.data["Phyrexia"].set_code, "ONE");
        assert_eq!(merged.data["Alchemy: Phyrexia"].set_code, "Y23ONE");
    }
}
