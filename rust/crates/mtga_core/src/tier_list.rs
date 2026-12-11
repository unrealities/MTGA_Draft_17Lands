//! Port of `src/tier_list.py`.
//!
//! A tier list holds a letter grade and an optional comment for each card. It
//! comes from the 17Lands tier-list API, or from a `Tier_<set>_<stamp>.txt`
//! JSON file saved in the Tier folder.
//!
//! Python keeps the folder path and the scan cache in module globals. Here
//! the folder is a parameter: [`TierFolder`] holds the path (the caller gets
//! it from `paths`) and its cache, so nothing is global and nothing is created
//! at import. Where Python created the folder on import, call
//! [`TierFolder::ensure_exists`].
//!
//! The HTTP call sits behind [`TierListFetcher`]. [`UreqFetcher`] is the real
//! one; tests pass a fake so parsing and file handling run offline.
//!
//! Deviations from Python:
//! - [`TierList::to_file`] returns `io::Result` and does not log; the caller
//!   decides what to do with a failed save. `from_file` and `from_api` log and
//!   return `None`, as Python does.
//! - Python's uncaught `AttributeError`s (a top-level JSON value, a rating
//!   entry or a `tier` value of the wrong type) crashed the call. Here they make
//!   the load fail and return `None`.
//! - In a file, a non-string rating becomes the blank grade. Python does the
//!   same for numbers and nulls but raises for arrays and objects.
//! - `Meta.version` accepts integers, whole floats and numeric strings, as
//!   pydantic's lax `int` does. The other `Meta` fields need the right JSON type.
//! - The HTTP timeout is a total request timeout (ureq), not requests' per-read
//!   timeout.
//! - The file is written with Python's layout: 4-space indent, `": "` between
//!   key and value, and no trailing newline.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{Local, NaiveDateTime};
use indexmap::IndexMap;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::constants::{GRADE_ORDER_DICT, LETTER_GRADE_NA, lookup};

/// Python: `TIER_FILE_PREFIX`.
pub const TIER_FILE_PREFIX: &str = "Tier";
/// Python: `TIER_URL_17LANDS`. Only URLs under this prefix are accepted.
pub const TIER_URL_17LANDS: &str = "https://www.17lands.com/tier_list/";
/// Python: `TIER_VERSION`.
pub const TIER_VERSION: i64 = 3;

/// Metadata for a tier list (Python: `Meta`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub collection_date: String,
    pub label: String,
    pub set: String,
    #[serde(deserialize_with = "lenient_int")]
    pub version: i64,
    pub url: String,
}

impl Default for Meta {
    fn default() -> Self {
        Self {
            collection_date: String::new(),
            label: String::new(),
            set: String::new(),
            version: TIER_VERSION,
            url: String::new(),
        }
    }
}

/// Accept what pydantic's lax `int` accepts: an integer, a whole float, or a
/// numeric string.
fn lenient_int<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let parsed = match &value {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    parsed.ok_or_else(|| D::Error::custom("version must be an integer"))
}

/// Rating for a single card (Python: `Rating`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rating {
    /// A grade from `GRADE_ORDER_DICT`, or the blank grade.
    pub rating: String,
    pub comment: Option<String>,
}

/// A tier list with metadata and card ratings (Python: `TierList`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TierList {
    pub meta: Meta,
    /// Card name to rating, in file order.
    pub ratings: IndexMap<String, Rating>,
}

/// One saved file, as listed by [`TierFolder::retrieve_files`]: Python's
/// `(set, label, date, filename)` tuple.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierFileSummary {
    pub set: String,
    pub label: String,
    /// `YYYY-MM-DD HH:MM:SS` when the stored date parses; otherwise the raw stored text.
    pub date: String,
    pub filename: String,
}

/// Why a tier list could not be loaded. Logged, never returned to callers.
#[derive(Debug, thiserror::Error)]
enum LoadError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Fetch(#[from] FetchError),
    #[error("{0}")]
    Shape(String),
}

/// A failed HTTP request, with the transport's message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FetchError(pub String);

/// Gets a parsed JSON document. Tests use a fake; the app uses [`UreqFetcher`].
pub trait TierListFetcher {
    fn fetch_json(&self, url: &str) -> Result<Value, FetchError>;
}

/// The real fetcher: a GET with a 10-second timeout, failing on HTTP errors
/// (Python: `requests.get(..., timeout=10)` plus `raise_for_status()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UreqFetcher {
    pub timeout: Duration,
}

impl Default for UreqFetcher {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
        }
    }
}

impl TierListFetcher for UreqFetcher {
    fn fetch_json(&self, url: &str) -> Result<Value, FetchError> {
        let mut response = ureq::get(url)
            .config()
            .timeout_global(Some(self.timeout))
            .build()
            .call()
            .map_err(|e| FetchError(e.to_string()))?;
        response
            .body_mut()
            .read_json::<Value>()
            .map_err(|e| FetchError(e.to_string()))
    }
}

/// `"%m/%d/%Y %H:%M:%S"` dates are rewritten as `"%Y-%m-%d %H:%M:%S"`; anything
/// else is kept as stored.
fn normalize_date(stored: &str) -> String {
    NaiveDateTime::parse_from_str(stored, "%m/%d/%Y %H:%M:%S")
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|_| stored.to_owned())
}

fn now_stamp() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn as_object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>, LoadError> {
    value
        .as_object()
        .ok_or_else(|| LoadError::Shape(format!("{what} must be a JSON object")))
}

/// Python: `data.get(key, default)` where the value must be a string. A
/// `null` or non-string value is an error, as pydantic rejects it.
fn string_field(obj: &Map<String, Value>, key: &str, default: &str) -> Result<String, LoadError> {
    match obj.get(key) {
        None => Ok(default.to_owned()),
        Some(Value::String(s)) => Ok(s.clone()),
        Some(other) => Err(LoadError::Shape(format!(
            "{key} must be a string, got {other}"
        ))),
    }
}

/// An optional comment: a missing or `null` value is `None`; a string is kept;
/// anything else is an error.
fn optional_comment(value: Option<&Value>) -> Result<Option<String>, LoadError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(other) => Err(LoadError::Shape(format!(
            "comment must be a string or null, got {other}"
        ))),
    }
}

/// Parse a saved tier-list file. The rating is coerced to a known grade and
/// the comment is optional, as in `TierList.from_file`.
fn parse_file(text: &str) -> Result<TierList, LoadError> {
    let data: Value = serde_json::from_str(text)?;
    let root = as_object(&data, "tier list file")?;

    let meta = match root.get("meta") {
        // serde would also accept a JSON array as a struct; Python's `**` needs a mapping.
        Some(value) => {
            as_object(value, "meta")?;
            Meta::deserialize(value)?
        }
        None => Meta::default(),
    };

    let mut ratings = IndexMap::new();
    if let Some(raw) = root.get("ratings") {
        for (name, entry) in as_object(raw, "ratings")? {
            let entry = as_object(entry, "rating entry")?;
            let rating = match entry.get("rating") {
                Some(Value::String(grade))
                    if lookup(GRADE_ORDER_DICT, grade.as_str()).is_some() =>
                {
                    grade.clone()
                }
                _ => LETTER_GRADE_NA.to_owned(),
            };
            let comment = optional_comment(entry.get("comment"))?;
            ratings.insert(name.clone(), Rating { rating, comment });
        }
    }

    Ok(TierList { meta, ratings })
}

/// Build a tier list from the 17Lands API reply. A missing `comment` becomes
/// `""` (not `None`, unlike a saved file), and a `tier` is padded to two
/// characters before the grade check.
fn parse_api(url: &str, data: &Value) -> Result<TierList, LoadError> {
    let data = as_object(data, "API response")?;

    let meta = Meta {
        collection_date: now_stamp(),
        label: string_field(data, "name", "")?,
        set: string_field(data, "expansion", "")?,
        version: TIER_VERSION,
        url: url.to_owned(),
    };

    let cards: &[Value] = match data.get("ratings") {
        None => &[],
        Some(Value::Array(cards)) => cards,
        // Python iterates a dict's keys; with no keys nothing is read.
        Some(Value::Object(map)) if map.is_empty() => &[],
        Some(other) => {
            return Err(LoadError::Shape(format!(
                "ratings must be a list, got {other}"
            )));
        }
    };

    let mut ratings = IndexMap::new();
    for card in cards {
        let card = as_object(card, "rating entry")?;
        let name = string_field(card, "name", "")?;
        let tier = format!("{:<2}", string_field(card, "tier", "")?);
        let rating = if lookup(GRADE_ORDER_DICT, tier.as_str()).is_some() {
            tier
        } else {
            LETTER_GRADE_NA.to_owned()
        };
        let comment = match card.get("comment") {
            None => Some(String::new()),
            other => optional_comment(other)?,
        };
        ratings.insert(name, Rating { rating, comment });
    }

    Ok(TierList { meta, ratings })
}

fn fetch_tier_list<F: TierListFetcher + ?Sized>(
    url: &str,
    fetcher: &F,
) -> Result<TierList, LoadError> {
    if !url.starts_with(TIER_URL_17LANDS) {
        return Err(LoadError::Shape(format!(
            "URL must start with '{TIER_URL_17LANDS}'"
        )));
    }
    let code = url.rsplit('/').next().unwrap_or("");
    let api_url = format!("https://www.17lands.com/data/tier_list/{code}");
    let data = fetcher.fetch_json(&api_url)?;
    parse_api(url, &data)
}

/// The serialized shape: `{"meta": ..., "ratings": ...}`.
#[derive(Serialize)]
struct TierListFile<'a> {
    meta: &'a Meta,
    ratings: &'a IndexMap<String, Rating>,
}

impl TierList {
    /// Python: `TierList.from_api(url)`, using the real HTTP fetcher.
    pub fn from_api(url: &str) -> Option<TierList> {
        Self::from_api_with(url, &UreqFetcher::default())
    }

    /// Python: `TierList.from_api(url)` with the fetcher supplied. Returns
    /// `None` for a URL outside [`TIER_URL_17LANDS`], a failed request, or a
    /// malformed reply.
    pub fn from_api_with<F: TierListFetcher + ?Sized>(url: &str, fetcher: &F) -> Option<TierList> {
        match fetch_tier_list(url, fetcher) {
            Ok(tier_list) => Some(tier_list),
            Err(error) => {
                log::error!("Failed to fetch tier list from API: {error}");
                None
            }
        }
    }

    /// Python: `TierList.from_file(file_path)`. Returns `None` when the file
    /// cannot be read or parsed.
    pub fn from_file(path: &Path) -> Option<TierList> {
        let parsed = fs::read_to_string(path)
            .map_err(LoadError::from)
            .and_then(|text| parse_file(&text));
        match parsed {
            Ok(tier_list) => Some(tier_list),
            Err(error) => {
                log::error!("Failed to load tier list from {}: {error}", path.display());
                None
            }
        }
    }

    /// Python: `to_file(file_path)`, writing `json.dump(..., indent=4)`. Returns
    /// the I/O error instead of logging it.
    pub fn to_file(&self, path: &Path) -> io::Result<()> {
        let mut buf = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut serializer = serde_json::Serializer::with_formatter(&mut buf, formatter);
        TierListFile {
            meta: &self.meta,
            ratings: &self.ratings,
        }
        .serialize(&mut serializer)
        .map_err(io::Error::other)?;
        fs::write(path, buf)
    }
}

/// One scanned file: the summary plus the parsed list.
#[derive(Debug, Clone, PartialEq)]
struct CachedFile {
    summary: TierFileSummary,
    tier: TierList,
}

/// The scan cache. Python: `_TIER_CACHE`.
#[derive(Debug, Default)]
struct TierCache {
    /// The folder's mtime at the last scan; `None` is Python's `0.0`
    /// ("no folder" or "invalidated").
    mtime: Option<SystemTime>,
    files: Vec<CachedFile>,
}

/// A Tier folder and its scan cache. Python keeps these in module globals
/// (`TIER_FOLDER`, `_TIER_CACHE`); here each folder has its own.
#[derive(Debug)]
pub struct TierFolder {
    path: PathBuf,
    cache: TierCache,
}

impl TierFolder {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            cache: TierCache::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Create the folder if it is missing (Python created it at import).
    pub fn ensure_exists(&self) -> io::Result<()> {
        if self.path.exists() {
            return Ok(());
        }
        fs::create_dir_all(&self.path)
    }

    /// Python: `_get_all_files()`. Names are visited newest first (reverse
    /// sort). The cache is reused while the folder's mtime is unchanged.
    fn all_files(&mut self) -> &[CachedFile] {
        let mtime = fs::metadata(&self.path)
            .and_then(|meta| meta.modified())
            .ok();
        let hit = mtime.is_some() && mtime == self.cache.mtime && !self.cache.files.is_empty();
        if !hit {
            let files = self.scan();
            self.cache = TierCache { mtime, files };
        }
        &self.cache.files
    }

    fn scan(&self) -> Vec<CachedFile> {
        let mut names: Vec<String> = fs::read_dir(&self.path)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        names.sort_unstable_by(|a, b| b.cmp(a));

        let mut files = Vec::new();
        for name in names {
            // Only `Tier_<set>_<stamp>` names: exactly three underscore parts.
            let is_tier_name = {
                let segments: Vec<&str> = name.split('_').collect();
                segments.len() == 3 && segments[0] == TIER_FILE_PREFIX
            };
            if !is_tier_name {
                continue;
            }
            let Some(tier) = TierList::from_file(&self.path.join(&name)) else {
                continue;
            };
            let summary = TierFileSummary {
                set: tier.meta.set.clone(),
                label: tier.meta.label.clone(),
                date: normalize_date(&tier.meta.collection_date),
                filename: name,
            };
            files.push(CachedFile { summary, tier });
        }
        files
    }

    /// Python: `retrieve_files(code)`. Saved files whose set contains `code`
    /// (a substring match; an empty `code` matches all).
    pub fn retrieve_files(&mut self, code: &str) -> Vec<TierFileSummary> {
        self.all_files()
            .iter()
            .filter(|file| code.is_empty() || file.summary.set.contains(code))
            .map(|file| file.summary.clone())
            .collect()
    }

    /// Python: `delete_file(filename)`. Missing files are ignored. The cache
    /// is invalidated when a file is removed.
    pub fn delete_file(&mut self, filename: &str) -> io::Result<()> {
        let path = self.path.join(filename);
        if path.exists() {
            fs::remove_file(&path)?;
            self.cache.mtime = None;
        }
        Ok(())
    }

    /// Python: `retrieve_data(code)`. Returns `(data, options)`:
    /// `data` maps `TIER{idx}` to the list, and `options` maps
    /// `TIER: <label> (<set>)` to `TIER{idx}`. The index counts every readable
    /// file, before the `code` filter, so a column label stays stable.
    pub fn retrieve_data(
        &mut self,
        code: &str,
    ) -> (IndexMap<String, TierList>, IndexMap<String, String>) {
        let mut data = IndexMap::new();
        let mut options = IndexMap::new();
        for (idx, file) in self.all_files().iter().enumerate() {
            if !code.is_empty() && !file.summary.set.contains(code) {
                continue;
            }
            let label = format!("TIER{idx}");
            options.insert(
                format!("TIER: {} ({})", file.tier.meta.label, file.summary.set),
                label.clone(),
            );
            data.insert(label, file.tier.clone());
        }
        (data, options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    /// Records the URL it was asked for and returns a canned result.
    struct FakeFetcher {
        response: Result<Value, String>,
        requested: RefCell<Vec<String>>,
    }

    impl FakeFetcher {
        fn replying(value: Value) -> Self {
            Self {
                response: Ok(value),
                requested: RefCell::new(Vec::new()),
            }
        }

        fn failing() -> Self {
            Self {
                response: Err("connection refused".into()),
                requested: RefCell::new(Vec::new()),
            }
        }
    }

    impl TierListFetcher for FakeFetcher {
        fn fetch_json(&self, url: &str) -> Result<Value, FetchError> {
            self.requested.borrow_mut().push(url.to_owned());
            self.response.clone().map_err(FetchError)
        }
    }

    fn review_reply() -> Value {
        json!({
            "name": "Pro Player Review",
            "expansion": "OTJ",
            "ratings": [
                {"name": "Great Card", "tier": "A+", "comment": "First pick."},
                {"name": "Bad Card", "tier": "Z", "comment": "Trash."},
            ],
        })
    }

    fn tier(set: &str, label: &str, date: &str, cards: &[(&str, &str)]) -> TierList {
        TierList {
            meta: Meta {
                collection_date: date.into(),
                label: label.into(),
                set: set.into(),
                version: TIER_VERSION,
                url: String::new(),
            },
            ratings: cards
                .iter()
                .map(|(name, grade)| {
                    (
                        name.to_string(),
                        Rating {
                            rating: grade.to_string(),
                            comment: None,
                        },
                    )
                })
                .collect(),
        }
    }

    /// Write a tier list the way the app does, into `dir/name`.
    fn save(dir: &Path, name: &str, list: &TierList) {
        list.to_file(&dir.join(name)).unwrap();
    }

    // tests/test_tier_list.py::test_tier_list_from_api
    #[test]
    fn from_api_parses_ratings_and_normalizes_grades() {
        let fetcher = FakeFetcher::replying(review_reply());
        let url = "https://www.17lands.com/tier_list/123456789";

        let tl = TierList::from_api_with(url, &fetcher).expect("parsed");

        assert_eq!(
            fetcher.requested.borrow().as_slice(),
            ["https://www.17lands.com/data/tier_list/123456789"]
        );
        assert_eq!(tl.meta.label, "Pro Player Review");
        assert_eq!(tl.meta.set, "OTJ");
        assert_eq!(tl.meta.url, url);
        assert_eq!(tl.meta.version, TIER_VERSION);
        assert_eq!(tl.ratings["Great Card"].rating, "A+");
        assert_eq!(
            tl.ratings["Great Card"].comment.as_deref(),
            Some("First pick.")
        );
        // Invalid grade normalized to the blank grade.
        assert_eq!(tl.ratings["Bad Card"].rating, " ");
    }

    #[test]
    fn from_api_stamps_collection_date_in_the_saved_format() {
        let tl = TierList::from_api_with(
            "https://www.17lands.com/tier_list/1",
            &FakeFetcher::replying(review_reply()),
        )
        .unwrap();
        NaiveDateTime::parse_from_str(&tl.meta.collection_date, "%Y-%m-%d %H:%M:%S")
            .expect("collection_date is YYYY-MM-DD HH:MM:SS");
    }

    #[test]
    fn from_api_rejects_foreign_urls_without_a_request() {
        for url in [
            "https://example.com/tier_list/1",
            "https://www.17lands.com/data/tier_list/1",
            "",
        ] {
            let fetcher = FakeFetcher::replying(review_reply());
            assert_eq!(TierList::from_api_with(url, &fetcher), None, "{url}");
            assert!(fetcher.requested.borrow().is_empty(), "{url}");
        }
    }

    #[test]
    fn from_api_uses_the_last_url_segment_as_the_code() {
        let fetcher = FakeFetcher::replying(review_reply());
        TierList::from_api_with("https://www.17lands.com/tier_list/abc/", &fetcher);
        assert_eq!(
            fetcher.requested.borrow().as_slice(),
            ["https://www.17lands.com/data/tier_list/"]
        );
    }

    #[test]
    fn from_api_returns_none_when_the_request_fails() {
        let fetcher = FakeFetcher::failing();
        assert_eq!(
            TierList::from_api_with("https://www.17lands.com/tier_list/1", &fetcher),
            None
        );
    }

    #[test]
    fn from_api_pads_short_grades_and_blanks_unknown_ones() {
        let reply = json!({"ratings": [
            {"name": "Short", "tier": "A"},
            {"name": "Blank", "tier": ""},
            {"name": "Sideboard", "tier": "SB"},
            {"name": "Long", "tier": "SBX"},
            {"name": "Missing"},
        ]});
        let tl = TierList::from_api_with(
            "https://www.17lands.com/tier_list/1",
            &FakeFetcher::replying(reply),
        )
        .unwrap();
        assert_eq!(tl.ratings["Short"].rating, "A ");
        assert_eq!(tl.ratings["Blank"].rating, " ");
        assert_eq!(tl.ratings["Sideboard"].rating, "SB");
        assert_eq!(tl.ratings["Long"].rating, " ");
        assert_eq!(tl.ratings["Missing"].rating, " ");
    }

    #[test]
    fn from_api_comment_defaults_to_empty_and_null_stays_none() {
        let reply = json!({"ratings": [
            {"name": "Missing", "tier": "B+"},
            {"name": "Null", "tier": "B+", "comment": null},
            {"name": "Empty", "tier": "B+", "comment": ""},
        ]});
        let tl = TierList::from_api_with(
            "https://www.17lands.com/tier_list/1",
            &FakeFetcher::replying(reply),
        )
        .unwrap();
        assert_eq!(tl.ratings["Missing"].comment.as_deref(), Some(""));
        assert_eq!(tl.ratings["Null"].comment, None);
        assert_eq!(tl.ratings["Empty"].comment.as_deref(), Some(""));
    }

    #[test]
    fn from_api_non_string_comment_fails_the_whole_list() {
        let reply = json!({"ratings": [{"name": "X", "tier": "A", "comment": 5}]});
        assert_eq!(
            TierList::from_api_with(
                "https://www.17lands.com/tier_list/1",
                &FakeFetcher::replying(reply)
            ),
            None
        );
    }

    #[test]
    fn from_api_missing_name_and_expansion_default_to_empty() {
        let tl = TierList::from_api_with(
            "https://www.17lands.com/tier_list/1",
            &FakeFetcher::replying(json!({})),
        )
        .unwrap();
        assert_eq!(tl.meta.label, "");
        assert_eq!(tl.meta.set, "");
        assert!(tl.ratings.is_empty());
    }

    #[test]
    fn from_api_rejects_a_non_list_ratings_value() {
        for reply in [
            json!({"ratings": null}),
            json!({"ratings": "A+"}),
            json!({"ratings": {"Card": {"tier": "A"}}}),
            json!([]),
        ] {
            assert_eq!(
                TierList::from_api_with(
                    "https://www.17lands.com/tier_list/1",
                    &FakeFetcher::replying(reply.clone())
                ),
                None,
                "{reply}"
            );
        }
    }

    #[test]
    fn from_api_accepts_an_empty_object_as_no_ratings() {
        let tl = TierList::from_api_with(
            "https://www.17lands.com/tier_list/1",
            &FakeFetcher::replying(json!({"ratings": {}})),
        )
        .unwrap();
        assert!(tl.ratings.is_empty());
    }

    // tests/test_tier_list.py::test_tier_list_file_io
    #[test]
    fn file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_M10_123.txt");
        let original = TierList {
            meta: Meta {
                label: "File Test".into(),
                set: "M10".into(),
                ..Meta::default()
            },
            ratings: IndexMap::from([(
                "Bolt".to_string(),
                Rating {
                    rating: "A+".into(),
                    comment: Some(String::new()),
                },
            )]),
        };

        original.to_file(&path).unwrap();
        assert!(path.exists());

        let loaded = TierList::from_file(&path).expect("loads");
        assert_eq!(loaded.meta.label, "File Test");
        assert_eq!(loaded.ratings["Bolt"].rating, "A+");
        assert_eq!(loaded, original);
    }

    #[test]
    fn saved_layout_is_four_space_indented_and_ordered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_M10_1.txt");
        let list = TierList {
            meta: Meta {
                label: "L".into(),
                set: "M10".into(),
                ..Meta::default()
            },
            ratings: IndexMap::from([(
                "Bolt".to_string(),
                Rating {
                    rating: "A+".into(),
                    comment: Some("hot".into()),
                },
            )]),
        };
        list.to_file(&path).unwrap();
        let expected = concat!(
            "{\n",
            "    \"meta\": {\n",
            "        \"collection_date\": \"\",\n",
            "        \"label\": \"L\",\n",
            "        \"set\": \"M10\",\n",
            "        \"version\": 3,\n",
            "        \"url\": \"\"\n",
            "    },\n",
            "    \"ratings\": {\n",
            "        \"Bolt\": {\n",
            "            \"rating\": \"A+\",\n",
            "            \"comment\": \"hot\"\n",
            "        }\n",
            "    }\n",
            "}",
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }

    #[test]
    fn to_file_writes_null_comments_and_keeps_non_ascii() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_M10_1.txt");
        let list = TierList {
            meta: Meta {
                label: "Ünïcode ✓".into(),
                ..Meta::default()
            },
            ratings: IndexMap::from([(
                "Æther".to_string(),
                Rating {
                    rating: "B ".into(),
                    comment: None,
                },
            )]),
        };
        list.to_file(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"label\": \"Ünïcode ✓\""), "{text}");
        assert!(text.contains("\"comment\": null"), "{text}");
    }

    #[test]
    fn to_file_reports_an_unwritable_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing-dir").join("Tier_M10_1.txt");
        assert!(TierList::default().to_file(&path).is_err());
    }

    // tests/test_tier_list.py::test_tier_list_from_file_corrupt_json
    #[test]
    fn from_file_corrupt_json_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_MKM_123.txt");
        fs::write(&path, "{ invalid json formatting").unwrap();
        assert_eq!(TierList::from_file(&path), None);
    }

    #[test]
    fn from_file_missing_file_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(TierList::from_file(&dir.path().join("nope.txt")), None);
    }

    #[test]
    fn from_file_normalizes_ratings_to_known_grades() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_OTJ_1.txt");
        fs::write(
            &path,
            r#"{"meta": {"set": "OTJ"}, "ratings": {
                "A": {"rating": "A+", "comment": "x"},
                "B": {"rating": "Z"},
                "C": {},
                "D": {"rating": 5, "comment": null},
                "E": {"rating": "A", "comment": "unpadded"}
            }}"#,
        )
        .unwrap();

        let tl = TierList::from_file(&path).unwrap();
        assert_eq!(tl.meta.set, "OTJ");
        assert_eq!(tl.meta.version, TIER_VERSION, "missing version defaults");
        assert_eq!(tl.ratings["A"].rating, "A+");
        assert_eq!(tl.ratings["A"].comment.as_deref(), Some("x"));
        // Missing comment is None in a file (unlike the API path).
        assert_eq!(
            tl.ratings["B"],
            Rating {
                rating: " ".into(),
                comment: None
            }
        );
        assert_eq!(
            tl.ratings["C"],
            Rating {
                rating: " ".into(),
                comment: None
            }
        );
        assert_eq!(
            tl.ratings["D"],
            Rating {
                rating: " ".into(),
                comment: None
            }
        );
        // A file stores the padded key "A ", so an unpadded "A" is not a grade.
        assert_eq!(tl.ratings["E"].rating, " ");
    }

    #[test]
    fn from_file_keeps_file_order_of_ratings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_OTJ_1.txt");
        fs::write(
            &path,
            r#"{"ratings": {"Zed": {"rating": "A "}, "Alpha": {"rating": "B "}}}"#,
        )
        .unwrap();
        let names: Vec<_> = TierList::from_file(&path)
            .unwrap()
            .ratings
            .keys()
            .cloned()
            .collect();
        assert_eq!(names, ["Zed", "Alpha"]);
    }

    #[test]
    fn from_file_rejects_a_non_string_comment() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_OTJ_1.txt");
        fs::write(
            &path,
            r#"{"ratings": {"X": {"rating": "A ", "comment": 7}}}"#,
        )
        .unwrap();
        assert_eq!(TierList::from_file(&path), None);
    }

    #[test]
    fn from_file_rejects_bad_meta_types() {
        let dir = tempfile::tempdir().unwrap();
        for meta in [
            r#"{"label": null}"#,
            r#"{"set": 5}"#,
            r#"{"version": "three"}"#,
            r#"{"version": 3.5}"#,
            r#"null"#,
            r#"[]"#,
        ] {
            let path = dir.path().join("Tier_OTJ_1.txt");
            fs::write(&path, format!(r#"{{"meta": {meta}, "ratings": {{}}}}"#)).unwrap();
            assert_eq!(TierList::from_file(&path), None, "{meta}");
        }
    }

    #[test]
    fn meta_version_accepts_lax_integers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_OTJ_1.txt");
        for (raw, expected) in [("2", 2), ("2.0", 2), (r#""2""#, 2)] {
            fs::write(&path, format!(r#"{{"meta": {{"version": {raw}}}}}"#)).unwrap();
            assert_eq!(
                TierList::from_file(&path).unwrap().meta.version,
                expected,
                "{raw}"
            );
        }
    }

    #[test]
    fn from_file_top_level_must_be_an_object() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_OTJ_1.txt");
        fs::write(&path, "[]").unwrap();
        assert_eq!(TierList::from_file(&path), None);
    }

    #[test]
    fn from_file_non_utf8_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tier_OTJ_1.txt");
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(TierList::from_file(&path), None);
    }

    // tests/test_tier_list.py::test_tier_list_retrieve_files
    #[test]
    fn retrieve_files_filters_by_set_and_skips_other_names() {
        let dir = tempfile::tempdir().unwrap();
        save(
            dir.path(),
            "Tier_M10_123.txt",
            &tier("M10", "M10 Review", "2024-01-01 12:00:00", &[]),
        );
        save(
            dir.path(),
            "Tier_OTJ_456.txt",
            &tier("OTJ", "OTJ Review", "2024-05-01 12:00:00", &[]),
        );
        fs::write(dir.path().join("Random_File.txt"), "{}").unwrap();

        let mut folder = TierFolder::new(dir.path());
        let files = folder.retrieve_files("OTJ");

        assert_eq!(files.len(), 1);
        assert_eq!(files[0].set, "OTJ");
        assert_eq!(files[0].label, "OTJ Review");
        assert_eq!(files[0].date, "2024-05-01 12:00:00");
        assert_eq!(files[0].filename, "Tier_OTJ_456.txt");
    }

    #[test]
    fn retrieve_files_without_a_code_lists_newest_name_first() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), "Tier_M10_123.txt", &tier("M10", "A", "", &[]));
        save(dir.path(), "Tier_OTJ_456.txt", &tier("OTJ", "B", "", &[]));
        let mut folder = TierFolder::new(dir.path());
        let names: Vec<_> = folder
            .retrieve_files("")
            .into_iter()
            .map(|f| f.filename)
            .collect();
        assert_eq!(names, ["Tier_OTJ_456.txt", "Tier_M10_123.txt"]);
    }

    #[test]
    fn retrieve_files_code_is_a_substring_match() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), "Tier_OTJ_1.txt", &tier("OTJ", "x", "", &[]));
        save(dir.path(), "Tier_OTJ2_2.txt", &tier("OTJ2", "y", "", &[]));
        let mut folder = TierFolder::new(dir.path());
        assert_eq!(folder.retrieve_files("OTJ").len(), 2);
        assert_eq!(folder.retrieve_files("OTJ2").len(), 1);
        assert_eq!(folder.retrieve_files("M10").len(), 0);
    }

    #[test]
    fn retrieve_files_needs_exactly_three_underscore_parts() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Tier_OTJ.txt", "Tier_A_B_C.txt", "Other_OTJ_1.txt"] {
            save(dir.path(), name, &tier("OTJ", "x", "", &[]));
        }
        let mut folder = TierFolder::new(dir.path());
        assert!(folder.retrieve_files("").is_empty());
    }

    #[test]
    fn retrieve_files_rewrites_legacy_dates_and_keeps_others_raw() {
        let dir = tempfile::tempdir().unwrap();
        save(
            dir.path(),
            "Tier_OTJ_1.txt",
            &tier("OTJ", "legacy", "05/01/2024 12:00:00", &[]),
        );
        save(
            dir.path(),
            "Tier_OTJ_2.txt",
            &tier("OTJ", "odd", "yesterday", &[]),
        );
        let mut folder = TierFolder::new(dir.path());
        let dates: Vec<_> = folder
            .retrieve_files("")
            .into_iter()
            .map(|f| (f.label, f.date))
            .collect();
        assert_eq!(
            dates,
            [
                ("odd".to_string(), "yesterday".to_string()),
                ("legacy".to_string(), "2024-05-01 12:00:00".to_string()),
            ]
        );
    }

    #[test]
    fn retrieve_files_missing_folder_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let mut folder = TierFolder::new(dir.path().join("absent"));
        assert!(folder.retrieve_files("").is_empty());
    }

    #[test]
    fn retrieve_files_skips_a_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Tier_MKM_1.txt"), "garbage").unwrap();
        save(dir.path(), "Tier_OTJ_2.txt", &tier("OTJ", "Good", "", &[]));
        let mut folder = TierFolder::new(dir.path());
        let names: Vec<_> = folder
            .retrieve_files("")
            .into_iter()
            .map(|f| f.filename)
            .collect();
        assert_eq!(names, ["Tier_OTJ_2.txt"]);
    }

    // tests/test_tier_list.py::test_tier_list_retrieve_data_graceful_skip
    #[test]
    fn retrieve_data_skips_corrupt_files_but_loads_good_ones() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Tier_MKM_1.txt"), "garbage").unwrap();
        save(dir.path(), "Tier_OTJ_2.txt", &tier("OTJ", "Good", "", &[]));

        let mut folder = TierFolder::new(dir.path());
        let (data, options) = folder.retrieve_data("");

        assert_eq!(data.len(), 1);
        assert_eq!(data["TIER0"].meta.label, "Good");
        assert_eq!(options.len(), 1);
        assert_eq!(options["TIER: Good (OTJ)"], "TIER0");
    }

    #[test]
    fn retrieve_data_index_counts_before_the_code_filter() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), "Tier_M10_1.txt", &tier("M10", "Old", "", &[]));
        save(dir.path(), "Tier_OTJ_2.txt", &tier("OTJ", "New", "", &[]));
        let mut folder = TierFolder::new(dir.path());

        // Newest name first: OTJ is index 0, M10 is index 1.
        let (data, options) = folder.retrieve_data("M10");
        assert_eq!(data.keys().collect::<Vec<_>>(), ["TIER1"]);
        assert_eq!(options["TIER: Old (M10)"], "TIER1");
    }

    #[test]
    fn retrieve_data_options_collide_like_python_dicts() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), "Tier_OTJ_1.txt", &tier("OTJ", "Same", "", &[]));
        save(dir.path(), "Tier_OTJ_2.txt", &tier("OTJ", "Same", "", &[]));
        let mut folder = TierFolder::new(dir.path());
        let (data, options) = folder.retrieve_data("");
        assert_eq!(data.len(), 2);
        // The later index overwrites the option's value but keeps its position.
        assert_eq!(options.len(), 1);
        assert_eq!(options["TIER: Same (OTJ)"], "TIER1");
    }

    #[test]
    fn retrieve_data_carries_the_parsed_ratings() {
        let dir = tempfile::tempdir().unwrap();
        save(
            dir.path(),
            "Tier_OTJ_1.txt",
            &tier("OTJ", "Ratings", "", &[("Bolt", "A ")]),
        );
        let mut folder = TierFolder::new(dir.path());
        let (data, _) = folder.retrieve_data("");
        assert_eq!(data["TIER0"].ratings["Bolt"].rating, "A ");
    }

    #[test]
    fn delete_file_removes_it_and_refreshes_the_listing() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), "Tier_OTJ_1.txt", &tier("OTJ", "x", "", &[]));
        let mut folder = TierFolder::new(dir.path());
        assert_eq!(folder.retrieve_files("").len(), 1);

        folder.delete_file("Tier_OTJ_1.txt").unwrap();

        assert!(!dir.path().join("Tier_OTJ_1.txt").exists());
        assert!(folder.retrieve_files("").is_empty());
    }

    #[test]
    fn delete_file_ignores_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut folder = TierFolder::new(dir.path());
        folder.delete_file("Tier_OTJ_9.txt").unwrap();
    }

    #[test]
    fn ensure_exists_creates_the_folder_once() {
        let dir = tempfile::tempdir().unwrap();
        let folder = TierFolder::new(dir.path().join("Tier"));
        folder.ensure_exists().unwrap();
        assert!(folder.path().is_dir());
        folder.ensure_exists().unwrap();
    }

    #[test]
    fn tier_list_defaults_match_python() {
        let tl = TierList::default();
        assert_eq!(tl.meta, Meta::default());
        assert_eq!(tl.meta.version, 3);
        assert!(tl.ratings.is_empty());
    }
}
