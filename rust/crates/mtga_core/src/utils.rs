//! Port of `src/utils.py`.
//!
//! Differences from Python:
//! - Python's `Result` enum is [`FileIntegrity`], since `Result` is Rust's
//!   standard result type.
//! - Module globals become arguments. Folders come from [`Paths`]. The dataset
//!   cache `_LOCAL_SET_CACHE` is a [`LocalSetCache`] that the caller owns.
//! - Python returns `()` for a dataset it skips and a tuple for one it reads.
//!   Here that is `Option<DatasetInfo>`. Errors that Python collects into
//!   `error_list` are [`UtilsError`] values.
//! - [`retrieve_local_set_list`] walks the Sets folder in sorted filename order.
//!   Python uses `os.listdir` order, which is arbitrary.
//! - [`read_dataset_info`] stores `start_date`, `end_date` and
//!   `collection_date` only when they are strings (`collection_date` falls back
//!   to `""`). Python stores whatever JSON value it finds. A missing
//!   `start_date` or `end_date` is an error, as a `KeyError` is in Python.
//! - [`read_dataset_info`] with `names` shorter than `codes` falls back to the
//!   set code. Python raises `IndexError`. (The callers in this module never
//!   pass `names` to it.)
//! - [`detect_string`] returns the position in characters, as Python's
//!   `str.find` does, as an `Option` instead of `-1`.
//! - [`process_json`] and [`json_find`] work on `serde_json::Value`. Python's
//!   `json.loads` also accepts `NaN` and `Infinity`, which JSON does not.
//! - [`open_file`] works on Linux and macOS. On Windows it returns
//!   `ErrorKind::Unsupported` (Windows is not a target).
//! - Not ported: `bind_scroll`, which binds Tk widget events and belongs to
//!   the UI port.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::constants::{
    CARD_COLORS, CARD_NAME_CORRECTIONS, LIMITED_GROUPS_LIST, LIMITED_TYPES_DICT, SET_FILE_SUFFIX,
    time_period_label,
};
use crate::paths::Paths;

/// Errors that Python raises from the dataset helpers and collects into
/// `error_list`.
#[derive(Debug, Error)]
pub enum UtilsError {
    /// A file could not be read or listed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// A dataset file has a valid shape but a value that cannot be used.
    #[error("{0}")]
    Dataset(String),
}

/// Outcome of [`check_file_integrity`]. Python `Result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileIntegrity {
    Valid,
    ErrorMissingFile,
    ErrorUnreadableFile,
}

/// One dataset file: the 8-field tuple that Python's `read_dataset_info` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetInfo {
    pub set_name: String,
    pub event_type: String,
    pub user_group: String,
    pub start_date: String,
    pub end_date: String,
    pub game_count: i64,
    pub file_location: String,
    pub collection_date: String,
}

/// `(size, mtime_ns)` of a file, Python's `_file_stamp`.
type FileStamp = (u64, i64);

#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheEntry {
    stamp: Option<FileStamp>,
    info: Option<DatasetInfo>,
}

/// In-process state of `_LOCAL_SET_CACHE`. Create one per app and pass it to
/// [`retrieve_local_set_list`].
#[derive(Debug, Default)]
pub struct LocalSetCache {
    mtime_ns: i64,
    files: Vec<DatasetInfo>,
    entries: BTreeMap<String, CacheEntry>,
    /// `read_dataset_info` calls made by [`retrieve_local_set_list`] since
    /// this cache was created. Name-only rejects count too, since they read no
    /// file. Cache hits do not count.
    pub dataset_reads: usize,
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

/// Python `process_json`: parses strings that hold JSON, repairs MTGA's
/// unescaped `"request"` and `"Payload"` values, and recurses into objects.
pub fn process_json(obj: &Value) -> Value {
    match obj {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), process_json(value)))
                .collect(),
        ),
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(parsed) => process_json(&parsed),
            Err(_) => repair_mtga_json(text).unwrap_or_else(|| obj.clone()),
        },
        _ => obj.clone(),
    }
}

/// The sanitizing branch of Python `process_json`. Returns `None` when the
/// repaired text still does not parse.
fn repair_mtga_json(text: &str) -> Option<Value> {
    let mut sanitized = text
        .trim()
        .replace("\"request\":\"{", "\"request\":{")
        .replace("\"Payload\":\"{", "\"Payload\":{");
    if sanitized.ends_with("}\"}") {
        sanitized.truncate(sanitized.len() - 3);
        sanitized.push_str("}}");
    }
    serde_json::from_str::<Value>(&sanitized)
        .ok()
        .map(|parsed| process_json(&parsed))
}

/// Python `json_find`: the first value stored under `key`, searching nested
/// objects depth-first. A JSON `null` counts as not found, as `None` does in
/// Python.
pub fn json_find<'a>(key: &str, obj: &'a Value) -> Option<&'a Value> {
    match obj {
        Value::Object(map) => match map.get(key) {
            Some(value) => non_null(value),
            None => map.values().find_map(|value| json_find(key, value)),
        },
        _ => None,
    }
}

fn non_null(value: &Value) -> Option<&Value> {
    (!value.is_null()).then_some(value)
}

/// Python `detect_string`: the position (in characters) of the `{` that
/// starts a JSON block, when the line contains one of `search_strings`.
///
/// The match first tries the plain substring. If that fails, it ignores case,
/// underscores and spaces.
pub fn detect_string(search_line: &str, search_strings: &[&str]) -> Option<usize> {
    let brace = search_line.find('{')?;
    let json_start = search_line[..brace].chars().count();

    if search_strings
        .iter()
        .any(|pattern| search_line.contains(pattern))
    {
        return Some(json_start);
    }

    let norm_line = normalize_for_search(search_line);
    search_strings
        .iter()
        .any(|pattern| norm_line.contains(&normalize_for_search(pattern)))
        .then_some(json_start)
}

fn normalize_for_search(text: &str) -> String {
    text.to_uppercase().replace(['_', ' '], "")
}

// ---------------------------------------------------------------------------
// Files and folders
// ---------------------------------------------------------------------------

/// Python `open_file`: opens a file in its default application (`open` on
/// macOS, `xdg-open` elsewhere). Does not wait for the application.
pub fn open_file(file_path: &Path) -> io::Result<()> {
    if cfg!(windows) {
        return Err(io::Error::new(
            ErrorKind::Unsupported,
            "open_file is not supported on Windows",
        ));
    }
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(program).arg(file_path).status().map(|_| ())
}

/// Python `clean_string`: removes ` `, `.`, `/` and `_`, then upper-cases
/// unless `uppercase` is false.
pub fn clean_string(input_string: &str, uppercase: bool) -> String {
    let cleaned: String = input_string
        .chars()
        .filter(|c| !matches!(c, ' ' | '.' | '/' | '_'))
        .collect();
    if uppercase {
        cleaned.to_uppercase()
    } else {
        cleaned
    }
}

/// Python `is_cache_stale`: true when the file is missing or older than
/// `hours`. A file dated in the future is not stale.
pub fn is_cache_stale(filepath: &Path, hours: u64) -> bool {
    let Ok(meta) = fs::metadata(filepath) else {
        return true;
    };
    let Ok(modified) = meta.modified() else {
        return true;
    };
    match SystemTime::now().duration_since(modified) {
        Ok(age) => age.as_secs_f64() > hours.saturating_mul(3600) as f64,
        Err(_) => false,
    }
}

/// Python `purge_raw_cache`: deletes the files in `Temp/RawCache` and returns
/// how many were removed. A missing folder gives 0.
pub fn purge_raw_cache(paths: &Paths) -> usize {
    let cache_dir = paths.raw_cache_folder();
    if !cache_dir.is_dir() {
        return 0;
    }
    let Ok(entries) = fs::read_dir(&cache_dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Python `clear_set_history`: deletes the `*Data.json` datasets and
/// `local_manifest.json` from the Sets folder, then invalidates the cache.
/// Returns how many datasets were removed (not counting the manifest).
pub fn clear_set_history(paths: &Paths, cache: &mut LocalSetCache) -> usize {
    let sets = paths.sets_folder();
    let listing = if sets.is_dir() {
        fs::read_dir(&sets).ok()
    } else {
        None
    };
    let mut removed = 0;
    for entry in listing.into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dataset = name.ends_with(SET_FILE_SUFFIX);
        if (is_dataset || name == "local_manifest.json")
            && fs::remove_file(entry.path()).is_ok()
            && is_dataset
        {
            removed += 1;
        }
    }
    invalidate_local_set_cache(cache);
    removed
}

/// Python `read_local_manifest`: the synced manifest, or an empty object if
/// it is missing or unreadable.
pub fn read_local_manifest(paths: &Paths) -> Value {
    fs::read_to_string(paths.local_manifest_file())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(empty_object)
}

/// Python `invalidate_local_set_cache`: the next [`retrieve_local_set_list`]
/// rescans the folder. Stamped entries stay, so unchanged files are not
/// re-read.
pub fn invalidate_local_set_cache(cache: &mut LocalSetCache) {
    cache.mtime_ns = 0;
}

/// Python `normalize_color_string`: keeps the WUBRG symbols of a color string,
/// in WUBRG order, without repeats. `""`, `"All Decks"` and `"Auto"` come back
/// unchanged.
pub fn normalize_color_string(color_string: &str) -> String {
    if color_string.is_empty() || color_string == "All Decks" || color_string == "Auto" {
        return color_string.to_string();
    }
    let upper = color_string.to_uppercase();
    CARD_COLORS
        .iter()
        .filter(|symbol| upper.contains(**symbol))
        .copied()
        .collect()
}

/// Python `sanitize_card_name`: repairs known encoding damage in card names
/// (`CARD_NAME_CORRECTIONS`).
pub fn sanitize_card_name(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    // 1. Exact match (fast path).
    if let Some((_, good)) = CARD_NAME_CORRECTIONS.iter().find(|(bad, _)| *bad == name) {
        return (*good).to_string();
    }
    // 2. Already fully corrected.
    if CARD_NAME_CORRECTIONS.iter().any(|(_, good)| *good == name) {
        return name.to_string();
    }
    // 3. Substring fixes, applied in table order.
    let mut out = name.to_string();
    for (bad, good) in CARD_NAME_CORRECTIONS {
        if out.contains(bad) {
            out = out.replace(bad, good);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Dataset files
// ---------------------------------------------------------------------------

/// Python `check_file_integrity`: reads a dataset file and checks its shape.
///
/// A missing file gives [`FileIntegrity::ErrorMissingFile`]. Other read errors
/// are returned as `Err`, as Python raises them. Invalid JSON and shape
/// problems are logged at ERROR and give [`FileIntegrity::ErrorUnreadableFile`].
pub fn check_file_integrity(filename: &Path) -> io::Result<(FileIntegrity, Value)> {
    let bytes = match fs::read(filename) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Ok((FileIntegrity::ErrorMissingFile, empty_object()));
        }
        Err(err) => return Err(err),
    };
    let text = String::from_utf8_lossy(&bytes);
    let name = filename.display();

    let json_data = match serde_json::from_str::<Value>(&text) {
        Ok(value) => value,
        Err(err) => {
            log::error!(
                target: crate::function_name!(),
                "Validation Failed: JSON Decode Error in {name}: {err}"
            );
            return Ok((FileIntegrity::ErrorUnreadableFile, Value::Null));
        }
    };

    match validate_dataset(&json_data) {
        Ok(()) => Ok((FileIntegrity::Valid, json_data)),
        Err(problem) => {
            log::error!(
                target: crate::function_name!(),
                "{}",
                problem.message(&name.to_string())
            );
            Ok((FileIntegrity::ErrorUnreadableFile, json_data))
        }
    }
}

/// Why a dataset failed [`validate_dataset`]. Each one has a Python log line.
enum Problem {
    MissingMeta,
    InsufficientCards(usize),
    Unexpected(String),
}

impl Problem {
    fn message(&self, filename: &str) -> String {
        match self {
            Problem::MissingMeta => {
                format!("Validation Failed: Missing 'meta' field in {filename}")
            }
            Problem::InsufficientCards(count) => {
                format!("Validation Failed: Insufficient cards ({count} < 10) in {filename}")
            }
            Problem::Unexpected(reason) => {
                format!("Validation Failed: Unexpected Error in {filename}: {reason}")
            }
        }
    }
}

/// The shape checks of `check_file_integrity`, in Python's order.
fn validate_dataset(json_data: &Value) -> Result<(), Problem> {
    let root = json_data
        .as_object()
        .ok_or_else(|| Problem::Unexpected(no_get_attribute(json_data)))?;

    let meta = match root.get("meta") {
        Some(meta) if is_truthy(Some(meta)) => meta,
        _ => return Err(Problem::MissingMeta),
    };
    let meta = meta
        .as_object()
        .ok_or_else(|| Problem::Unexpected(no_get_attribute(meta)))?;

    if equals_one(meta.get("version")) {
        // Python only splits this string here, so it must be a string.
        match meta.get("date_range") {
            None => {}
            Some(Value::String(_)) => {}
            Some(other) => return Err(Problem::Unexpected(no_get_attribute(other))),
        }
    }

    match root.get("card_ratings").and_then(Value::as_object) {
        Some(cards) if cards.len() >= 10 => {
            let first = cards.values().next().expect("at least 10 cards");
            check_first_card(first)
        }
        other => Err(Problem::InsufficientCards(other.map_or(0, Map::len))),
    }
}

fn check_first_card(card: &Value) -> Result<(), Problem> {
    let card = card
        .as_object()
        .ok_or_else(|| Problem::Unexpected(no_get_attribute(card)))?;
    if let Some(deck_colors) = object_or_empty(card.get("deck_colors"))? {
        object_or_empty(deck_colors.get("All Decks"))?;
    }
    Ok(())
}

/// Python `x.get(key, {})` followed by use as a dict. A missing key gives an
/// empty dict (`None`); any non-object value is an error.
fn object_or_empty(value: Option<&Value>) -> Result<Option<&Map<String, Value>>, Problem> {
    match value {
        None => Ok(None),
        Some(Value::Object(map)) => Ok(Some(map)),
        Some(other) => Err(Problem::Unexpected(no_get_attribute(other))),
    }
}

/// `"'<type>' object has no attribute 'get'"`, the Python message for a
/// non-dict `.get` call.
fn no_get_attribute(value: &Value) -> String {
    format!("'{}' object has no attribute 'get'", py_type_name(value))
}

fn py_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() && !n.is_i64() && !n.is_u64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Python truthiness of an optional JSON value.
fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

/// Python `version == 1`. `True` and `1.0` also compare equal to 1.
fn equals_one(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(true)) => true,
        Some(Value::Number(n)) => n.as_f64() == Some(1.0),
        _ => false,
    }
}

/// Python `int(value)` for a JSON value.
fn python_int(value: &Value) -> Result<i64, UtilsError> {
    match value {
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.trunc() as i64))
            .ok_or_else(|| UtilsError::Dataset(format!("cannot convert {value} to int"))),
        Value::String(s) => s
            .trim()
            .parse::<i64>()
            .map_err(|_| UtilsError::Dataset(format!("invalid literal for int(): {s:?}"))),
        other => Err(UtilsError::Dataset(format!(
            "int() argument must be a string or a number, not '{}'",
            py_type_name(other)
        ))),
    }
}

/// Required string field of `meta`. Python would raise `KeyError`.
fn required_str(meta: &Map<String, Value>, key: &str) -> Result<String, UtilsError> {
    match meta.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(UtilsError::Dataset(format!(
            "meta['{key}'] is not a string"
        ))),
        None => Err(UtilsError::Dataset(format!("KeyError: '{key}'"))),
    }
}

/// Python `s[start:end]` for a string, by characters.
fn py_slice(s: &str, start: usize, end: usize) -> String {
    s.chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect()
}

/// Python `read_dataset_info`: reads the `meta` of one dataset file.
///
/// `filename` is the bare name in the Sets folder. It must have 4 segments
/// (`SET_EVENT_GROUP_Data.json`) or 5 for a custom download
/// (`SET_EVENT_GROUP_GROUP_STAMP_Data.json`). Returns `None` for names that
/// do not match or files that fail [`check_file_integrity`].
pub fn read_dataset_info(
    paths: &Paths,
    filename: &str,
    codes: Option<&[&str]>,
    names: Option<&[&str]>,
) -> Result<Option<DatasetInfo>, UtilsError> {
    let segments: Vec<&str> = filename.split('_').collect();
    let (set_code, event_type, user_group, file_suffix, is_custom) = match segments.as_slice() {
        [set, event, group, _stamp, suffix] => (*set, *event, *group, *suffix, true),
        [set, event, group, suffix] => (*set, *event, *group, *suffix, false),
        _ => return Ok(None),
    };

    let set_code = set_code.to_uppercase();
    let cleaned_set_code = clean_string(&set_code, true);
    let cleaned_codes = cleaned_code_list(codes);

    if cleaned_codes
        .as_ref()
        .is_some_and(|list| !list.contains(&cleaned_set_code))
        || !LIMITED_TYPES_DICT.iter().any(|(key, _)| *key == event_type)
        || !LIMITED_GROUPS_LIST.contains(&user_group)
        || file_suffix != SET_FILE_SUFFIX
    {
        return Ok(None);
    }

    let set_name = match (names, cleaned_codes.as_ref()) {
        (Some(names), Some(list)) if !names.is_empty() => list
            .iter()
            .position(|code| *code == cleaned_set_code)
            .and_then(|index| names.get(index))
            .map_or_else(|| set_code.clone(), |name| (*name).to_string()),
        _ => set_code.clone(),
    };

    let file_location = paths.sets_folder().join(filename);
    let (integrity, json_data) = check_file_integrity(&file_location)?;
    if integrity != FileIntegrity::Valid {
        return Ok(None);
    }

    let meta = json_data
        .get("meta")
        .and_then(Value::as_object)
        .ok_or_else(|| UtilsError::Dataset("meta is not an object".to_string()))?;

    let (start_date, end_date) = if equals_one(meta.get("version")) {
        let date_range = match meta.get("date_range") {
            Some(Value::String(s)) => s.as_str(),
            _ => "",
        };
        let parts: Vec<&str> = date_range.split("->").collect();
        match parts.as_slice() {
            [start, end] => ((*start).to_string(), (*end).to_string()),
            _ => {
                return Err(UtilsError::Dataset(format!(
                    "expected 2 values to unpack from date_range, got {}",
                    parts.len()
                )));
            }
        }
    } else {
        (
            required_str(meta, "start_date")?,
            required_str(meta, "end_date")?,
        )
    };

    let collection_date = meta
        .get("collection_date")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let game_count = match meta.get("game_count") {
        Some(value) => python_int(value)?,
        None => 0,
    };

    let user_group = if is_custom {
        let time_period = meta.get("time_period");
        if is_truthy(time_period) {
            // A non-string value matches no preset and gets the default label.
            let value = time_period.and_then(Value::as_str).unwrap_or("");
            format!("{user_group} ({})", time_period_label(value))
        } else {
            // The date-range label. Dates are always strings here, so
            // Python's fallback to "(Custom)" cannot happen.
            let s = format!(
                "{}/{}",
                py_slice(&start_date, 5, 7),
                py_slice(&start_date, 8, 10)
            );
            let e = format!(
                "{}/{}",
                py_slice(&end_date, 5, 7),
                py_slice(&end_date, 8, 10)
            );
            format!("{user_group} ({s}-{e})")
        }
    } else {
        user_group.to_string()
    };

    Ok(Some(DatasetInfo {
        set_name,
        event_type: event_type.to_string(),
        user_group,
        start_date,
        end_date,
        game_count,
        file_location: file_location.to_string_lossy().into_owned(),
        collection_date,
    }))
}

fn cleaned_code_list(codes: Option<&[&str]>) -> Option<Vec<String>> {
    codes
        .filter(|list| !list.is_empty())
        .map(|list| list.iter().map(|code| clean_string(code, true)).collect())
}

/// Python `retrieve_local_set_list`: the valid dataset files in the Sets
/// folder, optionally limited to `codes`.
///
/// Returns `(files, errors)`. `files` have their `set_name` replaced by the
/// matching entry of `names` when one is given. `errors` lists files that could
/// not be read; the rest of the folder is still returned. A folder that cannot
/// be listed is an `Err`.
///
/// Files are checked against the cache by size and mtime. The cache is reused
/// while the folder's mtime is unchanged, and the persisted index in
/// `Temp/dataset_index.json` is used when the in-memory cache is empty.
pub fn retrieve_local_set_list(
    paths: &Paths,
    cache: &mut LocalSetCache,
    codes: Option<&[&str]>,
    names: Option<&[&str]>,
) -> io::Result<(Vec<DatasetInfo>, Vec<UtilsError>)> {
    let sets = paths.sets_folder();
    let current_mtime = fs::metadata(&sets)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .map_or(0, system_time_ns);

    let mut error_list = Vec::new();
    let all_files =
        if current_mtime != 0 && current_mtime == cache.mtime_ns && !cache.files.is_empty() {
            cache.files.clone()
        } else {
            refresh_cache(paths, cache, current_mtime, &mut error_list)?
        };

    let cleaned_codes = cleaned_code_list(codes);
    let mut file_list = Vec::new();
    for info in &all_files {
        let filename = Path::new(&info.file_location)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let first_segment = filename.split('_').next().unwrap_or("");
        let cleaned_set_code = clean_string(&first_segment.to_uppercase(), true);

        if cleaned_codes
            .as_ref()
            .is_some_and(|list| !list.contains(&cleaned_set_code))
        {
            continue;
        }

        let mut row = info.clone();
        if let (Some(names), Some(list)) = (names, cleaned_codes.as_ref())
            && !names.is_empty()
            && let Some(name) = list
                .iter()
                .position(|code| *code == cleaned_set_code)
                .and_then(|index| names.get(index))
        {
            row.set_name = (*name).to_string();
        }
        file_list.push(row);
    }

    Ok((file_list, error_list))
}

/// The cache-miss branch of [`retrieve_local_set_list`]: re-reads only the
/// files whose stamp changed and rebuilds the cache.
fn refresh_cache(
    paths: &Paths,
    cache: &mut LocalSetCache,
    current_mtime: i64,
    error_list: &mut Vec<UtilsError>,
) -> io::Result<Vec<DatasetInfo>> {
    let sets = paths.sets_folder();
    let old_entries = if cache.entries.is_empty() {
        load_persisted_index(paths)
    } else {
        std::mem::take(&mut cache.entries)
    };

    let mut new_entries = BTreeMap::new();
    let mut all_files = Vec::new();
    let mut parsed_any = false;

    if sets.exists() {
        let mut names: Vec<String> = fs::read_dir(&sets)?
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();

        for name in names {
            let stamp = file_stamp(&sets.join(&name));
            let info = match old_entries.get(&name) {
                Some(entry) if stamp.is_some() && entry.stamp == stamp => entry.info.clone(),
                _ => {
                    cache.dataset_reads += 1;
                    match read_dataset_info(paths, &name, None, None) {
                        Ok(info) => {
                            parsed_any = true;
                            info
                        }
                        Err(err) => {
                            error_list.push(err);
                            continue;
                        }
                    }
                }
            };
            if let Some(info) = &info {
                all_files.push(info.clone());
            }
            new_entries.insert(name, CacheEntry { stamp, info });
        }
    }

    cache.mtime_ns = current_mtime;
    cache.files = all_files.clone();
    if parsed_any {
        save_persisted_index(paths, &new_entries);
    }
    cache.entries = new_entries;
    Ok(all_files)
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta.modified().ok().map(system_time_ns)?;
    Some((meta.len(), mtime))
}

fn system_time_ns(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_nanos()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_nanos()).unwrap_or(i64::MAX),
    }
}

/// Python `_load_persisted_index`. Entries with a malformed stamp or info are
/// skipped.
fn load_persisted_index(paths: &Paths) -> BTreeMap<String, CacheEntry> {
    let Ok(text) = fs::read_to_string(paths.dataset_index_file()) else {
        return BTreeMap::new();
    };
    let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(&text) else {
        return BTreeMap::new();
    };
    raw.iter()
        .filter_map(|(name, item)| {
            let item = item.as_object()?;
            let stamp = parse_stamp(item.get("stamp")?)?;
            let info = parse_info(item.get("info")?)?;
            Some((
                name.clone(),
                CacheEntry {
                    stamp: Some(stamp),
                    info: Some(info),
                },
            ))
        })
        .collect()
}

fn parse_stamp(value: &Value) -> Option<FileStamp> {
    match value.as_array()?.as_slice() {
        [size, mtime] => Some((size.as_u64()?, mtime.as_i64()?)),
        _ => None,
    }
}

fn parse_info(value: &Value) -> Option<DatasetInfo> {
    match value.as_array()?.as_slice() {
        [
            set_name,
            event_type,
            user_group,
            start,
            end,
            game_count,
            location,
            collected,
        ] => Some(DatasetInfo {
            set_name: set_name.as_str()?.to_string(),
            event_type: event_type.as_str()?.to_string(),
            user_group: user_group.as_str()?.to_string(),
            start_date: start.as_str()?.to_string(),
            end_date: end.as_str()?.to_string(),
            game_count: game_count.as_i64()?,
            file_location: location.as_str()?.to_string(),
            collection_date: collected.as_str()?.to_string(),
        }),
        _ => None,
    }
}

fn info_to_json(info: &DatasetInfo) -> Value {
    json!([
        info.set_name,
        info.event_type,
        info.user_group,
        info.start_date,
        info.end_date,
        info.game_count,
        info.file_location,
        info.collection_date,
    ])
}

/// Python `_save_persisted_index`: writes the valid entries through a `.tmp`
/// file. Does nothing when there are no valid entries. Errors are ignored.
fn save_persisted_index(paths: &Paths, entries: &BTreeMap<String, CacheEntry>) {
    let mut payload = Map::new();
    for (name, entry) in entries {
        if let (Some((size, mtime)), Some(info)) = (entry.stamp, &entry.info) {
            payload.insert(
                name.clone(),
                json!({"stamp": [size, mtime], "info": info_to_json(info)}),
            );
        }
    }
    if payload.is_empty() {
        return;
    }
    let path = paths.dataset_index_file();
    let mut tmp = path.clone().into_os_string();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    if write_index_file(&path, &tmp, &Value::Object(payload)).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn write_index_file(path: &Path, tmp: &Path, payload: &Value) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(payload).map_err(io::Error::other)?;
    fs::write(tmp, bytes)?;
    fs::rename(tmp, path)
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}
