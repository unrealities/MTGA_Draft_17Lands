//! Port of `src/log_scanner.py`: `ArenaScanner`, which reads the Arena
//! `Player.log` and keeps the state of the current draft (event, packs, picks,
//! pool, history). It also persists that state (`Temp/active_draft_state.json`)
//! and writes the per-draft `DraftLog_*.log` files.
//!
//! The scanner is **thread-agnostic**: every method takes `&self`/`&mut self`
//! and nothing locks. Python's `RLock` is the caller's job here (wrap the
//! scanner in a `Mutex`). Python releases the lock while it reads the log;
//! a caller that needs that must not hold the lock across `draft_start_search`
//! and `draft_data_search`, or accept the pause.
//!
//! Behaviour is ported line by line, including the quirks that matter for
//! correctness: the stale-pool and re-detection guards, the Pick-Two upgrade,
//! the offsets that `clear_draft(false)` resets in the middle of a scan, and
//! the "lazy" reading in which each log line is handled before the next is
//! read.
//!
//! Deviations from Python:
//! - [`ArenaScanner::new`] creates `Logs/`, `Temp/` (for recovery state),
//!   and `Tier/` rather than relying on Python startup side effects.
//! - Paths come from a [`Paths`] instead of the `constants` globals.
//! - `set_list` is a [`SetDictionary`]; Python duck-types it.
//! - The draft log (`logging.getLogger("draftLog")`) is a [`DraftLog`] owned by
//!   the scanner, not a process-wide logger, so two scanners never share a
//!   handler. Its line format (`<%d%m%Y %H:%M:%S>,<message>`), delayed file
//!   creation and the INFO/CRITICAL level switch are kept.
//! - Python text-mode reading is mirrored byte-wise: lines end at `\n`, `\r\n`
//!   or a lone `\r`; invalid UTF-8 becomes U+FFFD; an unterminated last line is
//!   left for the next scan. Offsets are byte offsets.
//! - The ids and cards are plain strings (as in Python). Python's `int()` and
//!   `str()` on JSON values are mirrored by small helpers; a value `int()`
//!   would reject makes that one log entry fail with a logged parse error,
//!   as in Python.
//! - Where Python raises `IndexError` on corrupt restored state, the methods
//!   return `Err(ScanError)` and the caller (the scan loop) logs and goes on.
//! - `str.isdigit` on a log line's first character is ASCII-only here.
//! - `retrieve_current_pack_cards` sets the `returnable_at` field through
//!   `Card::extra`.
//! - State files are written with serde_json's compact layout (Python adds
//!   spaces after `,` and `:`); both read each other's files.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::card::Card;
use crate::constants::{
    self, COLOR_NAMES_DICT, DATA_SOURCES_NONE, DECK_FILTERS, DRAFT_DETECTION_CATCH_ALL,
    DRAFT_PACK_STRING_PREMIER, DRAFT_PACK_STRING_QUICK, DRAFT_PICK_STRING_PREMIER,
    DRAFT_PICK_STRING_PREMIER_OLD, DRAFT_PICK_STRING_QUICK, DRAFT_START_STRINGS,
    LIMITED_TYPE_DRAFT_CONTENDER, LIMITED_TYPE_DRAFT_PICK_TWO, LIMITED_TYPE_DRAFT_PICK_TWO_QUICK,
    LIMITED_TYPE_DRAFT_PICK_TWO_TRAD, LIMITED_TYPE_DRAFT_PREMIER_V1, LIMITED_TYPE_DRAFT_PREMIER_V2,
    LIMITED_TYPE_DRAFT_QUICK, LIMITED_TYPE_DRAFT_TRADITIONAL, LIMITED_TYPE_SEALED,
    LIMITED_TYPE_SEALED_TRADITIONAL, LIMITED_TYPE_STRING_DRAFT_PREMIER,
    LIMITED_TYPE_STRING_DRAFT_QUICK, LIMITED_TYPE_STRING_SEALED, LIMITED_TYPE_STRING_TRAD_SEALED,
    LIMITED_TYPE_UNKNOWN, LIMITED_TYPES_DICT, PICK_TWO_EVENT_STRING, lookup,
};
use crate::dataset::Dataset;
use crate::limited_sets::SetDictionary;
use crate::paths::Paths;
use crate::set_metrics::SetMetrics;
use crate::tier_list::{TierFolder, TierList};
use crate::utils::{
    DatasetInfo, FileIntegrity, LocalSetCache, detect_string, json_find, normalize_color_string,
    process_json, retrieve_local_set_list,
};

/// Python `LOG_TYPE_DRAFT`: the name of the draft-log logger.
pub const LOG_TYPE_DRAFT: &str = "draftLog";

/// Python `Source` enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Refresh = 1,
    Update = 2,
}

/// Where a log entry failed in a way Python reports as an exception
/// (`ValueError`, `TypeError`, `IndexError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanError(pub String);

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ScanError {}

fn scan_error(message: impl Into<String>) -> ScanError {
    ScanError(message.into())
}

// ---------------------------------------------------------------------------
// Python value helpers
// ---------------------------------------------------------------------------

/// Python truthiness of a JSON value.
fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn py_repr(value: &Value) -> String {
    match value {
        Value::String(s) => format!("'{s}'"),
        other => py_str(other),
    }
}

/// Python `str(value)` of a value read from JSON.
fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                format!("{:?}", n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Object(map) => {
            let inner: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("'{k}': {}", py_repr(v)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

/// Python `int(value)` of a value read from JSON.
fn py_int(value: &Value) -> Result<i64, ScanError> {
    match value {
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i)
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    Ok(f.trunc() as i64)
                } else {
                    Err(scan_error("cannot convert float to integer"))
                }
            } else {
                Err(scan_error("integer out of range"))
            }
        }
        Value::String(s) => s
            .trim()
            .replace('_', "")
            .parse::<i64>()
            .map_err(|_| scan_error(format!("invalid literal for int(): '{s}'"))),
        other => Err(scan_error(format!(
            "int() argument must be a string or a number, not '{}'",
            py_str(other)
        ))),
    }
}

/// `int(v) if v is not None else default`.
fn int_or(value: Option<&Value>, default: i64) -> Result<i64, ScanError> {
    value.map_or(Ok(default), py_int)
}

/// `[str(c) for c in value]` for a list, otherwise `str(value).split(",")`.
fn card_id_list(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items.iter().map(py_str).collect(),
        other => py_str(other).split(',').map(str::to_string).collect(),
    }
}

/// `str(draft_id) if draft_id else ""`.
fn draft_id_text(value: Option<&Value>) -> String {
    value
        .filter(|v| py_truthy(v))
        .map(py_str)
        .unwrap_or_default()
}

/// `json_find(first, data)`, falling back to `json_find(second, data)` when the
/// first is missing or null.
fn find_either<'a>(first: &str, second: &str, data: &'a Value) -> Option<&'a Value> {
    json_find(first, data).or_else(|| json_find(second, data))
}

/// Python `list(...)`: the items of a list (a string yields its characters, an
/// object its keys); other values are a `TypeError`.
fn py_iter(value: &Value) -> Result<Vec<Value>, ScanError> {
    match value {
        Value::Array(items) => Ok(items.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(map) => Ok(map.keys().map(|k| Value::String(k.clone())).collect()),
        other => Err(scan_error(format!("'{}' is not iterable", py_str(other)))),
    }
}

/// Python `str.isdigit` for ASCII (event-name sections).
fn py_isdigit(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

/// Python `str.isalnum`.
fn py_isalnum(text: &str) -> bool {
    !text.is_empty() && text.chars().all(char::is_alphanumeric)
}

fn empty_slots(count: usize) -> Vec<Vec<String>> {
    vec![Vec::new(); count]
}

fn is_pick_two(draft_type: i32) -> bool {
    [
        LIMITED_TYPE_DRAFT_PICK_TWO,
        LIMITED_TYPE_DRAFT_PICK_TWO_TRAD,
        LIMITED_TYPE_DRAFT_PICK_TWO_QUICK,
    ]
    .contains(&draft_type)
}

fn value_strings(value: Option<&Value>) -> Option<Vec<String>> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().map(py_str).collect())
}

fn value_slots(value: Option<&Value>) -> Option<Vec<Vec<String>>> {
    value.and_then(Value::as_array).map(|slots| {
        slots
            .iter()
            .map(|slot| value_strings(Some(slot)).unwrap_or_default())
            .collect()
    })
}

// ---------------------------------------------------------------------------
// Draft log (Python `logging.getLogger("draftLog")`)
// ---------------------------------------------------------------------------

/// The level of the draft log: INFO writes, CRITICAL silences it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftLogLevel {
    Info,
    Critical,
}

#[derive(Debug)]
struct DraftLogHandler {
    path: PathBuf,
    /// Opened on the first record (`FileHandler(delay=True)`).
    file: Option<File>,
}

/// The application draft log: one file per draft, one `<ddmmYYYY HH:MM:SS>,line`
/// record per matching log line.
#[derive(Debug)]
pub struct DraftLog {
    pub level: DraftLogLevel,
    handler: Option<DraftLogHandler>,
}

impl DraftLog {
    fn new() -> Self {
        Self {
            level: DraftLogLevel::Info,
            handler: None,
        }
    }

    /// Path of the current draft log file, when one is attached.
    pub fn path(&self) -> Option<&Path> {
        self.handler.as_ref().map(|h| h.path.as_path())
    }

    fn set_handler(&mut self, path: PathBuf) {
        self.handler = Some(DraftLogHandler { path, file: None });
    }

    fn info(&mut self, message: &str) {
        if self.level != DraftLogLevel::Info {
            return;
        }
        let Some(handler) = self.handler.as_mut() else {
            return;
        };
        if handler.file.is_none() {
            match OpenOptions::new()
                .create(true)
                .append(true)
                .open(&handler.path)
            {
                Ok(file) => handler.file = Some(file),
                Err(error) => {
                    log::error!("Draft log open failed: {error}");
                    return;
                }
            }
        }
        if let Some(file) = handler.file.as_mut() {
            let stamp = chrono::Local::now().format("<%d%m%Y %H:%M:%S>");
            if let Err(error) = writeln!(file, "{stamp},{message}") {
                log::error!("Draft log write failed: {error}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Line reading
// ---------------------------------------------------------------------------

/// Reads lines the way Python's text-mode `readline()` does: `\n`, `\r\n` and a
/// lone `\r` end a line, and the line is returned with a `\n`. An unterminated
/// last line is not returned.
struct LineReader<R: BufRead> {
    reader: R,
}

impl<R: BufRead> LineReader<R> {
    /// The next complete line and the number of bytes it used.
    fn next_line(&mut self) -> Option<(String, u64)> {
        let mut buf: Vec<u8> = Vec::new();
        let mut used = 0u64;
        loop {
            let chunk = self.reader.fill_buf().ok()?;
            if chunk.is_empty() {
                return None;
            }
            if let Some(i) = chunk.iter().position(|&b| b == b'\n' || b == b'\r') {
                let terminator = chunk[i];
                buf.extend_from_slice(&chunk[..i]);
                self.reader.consume(i + 1);
                used += i as u64 + 1;
                if terminator == b'\r'
                    && let Ok(next) = self.reader.fill_buf()
                    && next.first() == Some(&b'\n')
                {
                    self.reader.consume(1);
                    used += 1;
                }
                let mut line = String::from_utf8_lossy(&buf).into_owned();
                line.push('\n');
                return Some((line, used));
            }
            buf.extend_from_slice(chunk);
            let len = chunk.len();
            self.reader.consume(len);
            used += len as u64;
        }
    }
}

fn open_at(path: &Path, offset: u64) -> std::io::Result<LineReader<BufReader<File>>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    Ok(LineReader {
        reader: BufReader::with_capacity(1 << 16, file),
    })
}

/// The file pointers the generic scanner can advance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offset {
    Pick,
    Pack,
    Pool,
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// One entry of `draft_history`: the pack seen at a pick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    #[serde(rename = "Pack")]
    pub pack: i64,
    #[serde(rename = "Pick")]
    pub pick: i64,
    #[serde(rename = "Cards")]
    pub cards: Vec<String>,
}

/// The constructor options Python takes as keyword arguments.
#[derive(Debug, Clone, Default)]
pub struct ScannerOptions {
    /// Python `sets_location` (default: the Sets folder). Stored, never read.
    pub sets_location: Option<PathBuf>,
    pub step_through: bool,
    pub retrieve_unknown: bool,
    pub db_path: Option<PathBuf>,
}

/// A recognized event: what `__check_special_event` and
/// `__check_standard_event` return.
struct EventMatch {
    event_type: String,
    label: String,
    sets: Vec<String>,
    number_of_players: usize,
}

type Extractor = fn(&mut ArenaScanner, &Value) -> Result<bool, ScanError>;

/// Python `ArenaScanner`: processes the Arena `Player.log` and keeps the
/// state of the current draft.
pub struct ArenaScanner {
    pub arena_file: PathBuf,
    pub set_list: SetDictionary,
    pub draft_log: DraftLog,
    pub sets_location: PathBuf,
    pub state_file: PathBuf,
    pub paths: Paths,

    pub logging_enabled: bool,
    pub step_through: bool,
    pub set_data: Dataset,
    pub tier_folder: TierFolder,
    pub draft_type: i32,

    // File pointers (byte offsets into the log).
    pub pick_offset: u64,
    pub pack_offset: u64,
    pub pool_offset: u64,
    pub search_offset: u64,
    pub draft_start_offset: u64,
    pub file_size: u64,

    // State trackers.
    /// `None` after a `clear_draft` (Python sets it to `None`).
    pub draft_sets: Option<Vec<String>>,
    pub current_pick: i64,
    pub current_pack: i64,
    pub number_of_players: usize,

    pub picked_cards: Vec<Vec<String>>,
    pub pack_cards: Vec<Vec<String>>,
    pub initial_pack: Vec<Vec<String>>,
    pub taken_cards: Vec<String>,
    pub sideboard: Vec<String>,

    pub previous_scanned_pack: i64,
    pub previous_picked_pack: i64,
    pub current_picked_pick: i64,

    pub data_source: String,
    pub event_string: String,
    pub current_transaction_id: String,
    pub draft_label: String,
    pub draft_history: Vec<HistoryEntry>,
    pub current_draft_id: String,
    pub draft_start_time: String,
    pub last_seen_timestamp: String,

    metrics_cache: Option<SetMetrics>,
    local_set_cache: RefCell<LocalSetCache>,
}

impl ArenaScanner {
    /// Python `ArenaScanner(filename, set_list, sets_location, step_through,
    /// retrieve_unknown, db_path)`. Restores a saved draft state when one exists.
    pub fn new(
        filename: impl Into<PathBuf>,
        set_list: SetDictionary,
        paths: &Paths,
        options: ScannerOptions,
    ) -> Self {
        // Unlike Python's app startup, constructing a scanner is sufficient
        // to initialize its log and recovery-state directories.
        let _ = fs::create_dir_all(paths.draft_log_folder());
        let temp_folder = paths.temp_folder();
        let _ = fs::create_dir_all(&temp_folder);
        let tier_folder = TierFolder::new(paths.base_dir.join("Tier"));
        let _ = tier_folder.ensure_exists();

        let number_of_players = 8;
        let mut scanner = Self {
            arena_file: filename.into(),
            set_list,
            draft_log: DraftLog::new(),
            sets_location: options.sets_location.unwrap_or_else(|| paths.sets_folder()),
            state_file: temp_folder.join("active_draft_state.json"),
            paths: paths.clone(),
            logging_enabled: false,
            step_through: options.step_through,
            set_data: Dataset::new(options.retrieve_unknown, options.db_path, paths),
            tier_folder,
            draft_type: LIMITED_TYPE_UNKNOWN,
            pick_offset: 0,
            pack_offset: 0,
            pool_offset: 0,
            search_offset: 0,
            draft_start_offset: 0,
            file_size: 0,
            draft_sets: Some(Vec::new()),
            current_pick: 0,
            current_pack: 0,
            number_of_players,
            picked_cards: empty_slots(number_of_players),
            pack_cards: empty_slots(number_of_players),
            initial_pack: empty_slots(number_of_players),
            taken_cards: Vec::new(),
            sideboard: Vec::new(),
            previous_scanned_pack: 0,
            previous_picked_pack: 0,
            current_picked_pick: 0,
            data_source: "None".to_string(),
            event_string: String::new(),
            current_transaction_id: String::new(),
            draft_label: String::new(),
            draft_history: Vec::new(),
            current_draft_id: String::new(),
            draft_start_time: String::new(),
            last_seen_timestamp: "Unknown".to_string(),
            metrics_cache: None,
            local_set_cache: RefCell::new(LocalSetCache::default()),
        };
        scanner.load_state(None);
        scanner
    }

    /// Updates the log path and resets pointers for a clean scan.
    pub fn set_arena_file(&mut self, filename: impl Into<PathBuf>) {
        let filename = filename.into();
        if self.arena_file != filename {
            log::info!("Scanner path updated to: {}", filename.display());
            self.arena_file = filename;
            self.search_offset = 0;
            self.draft_start_offset = 0;
            self.file_size = 0;
            self.clear_draft(true);

            // Do not write to past draft logs.
            let is_past_log = self
                .arena_file
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("DraftLog_"));
            if is_past_log {
                self.log_enable(false);
            }
        }
    }

    /// Enable/disable the application draft log feature.
    pub fn log_enable(&mut self, enable: bool) {
        self.logging_enabled = enable;
        self.log_suspend(!enable);
    }

    /// Prevents the application from updating the draft log file.
    pub fn log_suspend(&mut self, suspended: bool) {
        if suspended {
            self.draft_log.level = DraftLogLevel::Critical;
        } else if self.logging_enabled {
            self.draft_log.level = DraftLogLevel::Info;
        }
    }

    /// Python `__new_log`: create a new draft log file.
    fn new_log(&mut self, card_set: &str, event: &str, draft_id: &str) {
        if !self.logging_enabled {
            return;
        }
        let log_name = format!("DraftLog_{card_set}_{event}_{draft_id}.log");
        let log_path = self.paths.draft_log_folder().join(log_name);

        // Prevent writing to the file we are currently reading.
        let absolute =
            |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if absolute(&self.arena_file) == absolute(&log_path) {
            return;
        }
        log::info!("Creating new draft log: {}", log_path.display());
        self.draft_log.set_handler(log_path);
    }

    // -----------------------------------------------------------------------
    // State persistence
    // -----------------------------------------------------------------------

    /// Recovers the active draft state if the app was closed mid-draft. With
    /// `target_draft_id`, the saved state must be for that draft.
    pub fn load_state(&mut self, target_draft_id: Option<&str>) -> bool {
        match self.try_load_state(target_draft_id) {
            Ok(loaded) => loaded,
            Err(error) => {
                log::error!("Failed to load draft state: {error}");
                false
            }
        }
    }

    fn try_load_state(&mut self, target_draft_id: Option<&str>) -> Result<bool, ScanError> {
        if !self.state_file.exists() {
            return Ok(false);
        }
        let text = fs::read_to_string(&self.state_file).map_err(|e| scan_error(e.to_string()))?;
        let state: Value = serde_json::from_str(&text).map_err(|e| scan_error(e.to_string()))?;
        let Some(state) = state.as_object() else {
            return Err(scan_error("draft state is not an object"));
        };

        // If an ID is provided, strictly match it.
        if let Some(target) = target_draft_id {
            let saved = state.get("current_draft_id").map_or(String::new(), py_str);
            if saved != target {
                return Ok(false);
            }
        }

        self.draft_type = match state.get("draft_type") {
            None => LIMITED_TYPE_UNKNOWN,
            Some(Value::Number(n)) if n.is_i64() => n.as_i64().unwrap_or(0) as i32,
            // States saved before v4.19 could hold an event-name string
            // (e.g. "ContenderDraft"), which matches no parser dispatch.
            Some(Value::String(name)) => {
                lookup(LIMITED_TYPES_DICT, name.as_str()).unwrap_or(LIMITED_TYPE_UNKNOWN)
            }
            Some(_) => LIMITED_TYPE_UNKNOWN,
        };
        self.draft_sets = match state.get("draft_sets") {
            None => Some(Vec::new()),
            Some(Value::Null) => None,
            Some(other) => Some(value_strings(Some(other)).unwrap_or_default()),
        };
        let text_field = |key: &str| state.get(key).map_or(String::new(), py_str);
        self.draft_label = text_field("draft_label");
        self.event_string = text_field("event_string");
        self.current_draft_id = text_field("current_draft_id");
        self.current_transaction_id = text_field("current_transaction_id");
        self.number_of_players = state
            .get("number_of_players")
            .and_then(Value::as_u64)
            .map_or(8, |n| n as usize);
        self.taken_cards = value_strings(state.get("taken_cards")).unwrap_or_default();
        let default_slots = || empty_slots(self.number_of_players);
        self.picked_cards = value_slots(state.get("picked_cards")).unwrap_or_else(default_slots);
        self.initial_pack = value_slots(state.get("initial_pack")).unwrap_or_else(default_slots);
        self.pack_cards = value_slots(state.get("pack_cards")).unwrap_or_else(default_slots);
        let number = |key: &str| state.get(key).and_then(Value::as_i64).unwrap_or(0);
        self.current_pack = number("current_pack");
        self.current_pick = number("current_pick");
        self.previous_scanned_pack = number("previous_scanned_pack");
        self.previous_picked_pack = number("previous_picked_pack");
        self.current_picked_pick = number("current_picked_pick");
        self.draft_history = state
            .get("draft_history")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .map(|entry| HistoryEntry {
                        pack: entry.get("Pack").and_then(Value::as_i64).unwrap_or(0),
                        pick: entry.get("Pick").and_then(Value::as_i64).unwrap_or(0),
                        cards: value_strings(entry.get("Cards")).unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.draft_start_time = text_field("draft_start_time");

        if self.draft_type != LIMITED_TYPE_UNKNOWN {
            log::info!(
                "Restored previous draft state: {} (Pack {}, Pick {})",
                self.event_string,
                self.current_pack,
                self.current_pick
            );
        }
        Ok(true)
    }

    /// Persists the memory state to disk to survive application crashes.
    pub fn save_state(&self) {
        let state = json!({
            "draft_type": self.draft_type,
            "draft_sets": self.draft_sets,
            "draft_label": self.draft_label,
            "event_string": self.event_string,
            "current_draft_id": self.current_draft_id,
            "current_transaction_id": self.current_transaction_id,
            "number_of_players": self.number_of_players,
            "taken_cards": self.taken_cards,
            "picked_cards": self.picked_cards,
            "initial_pack": self.initial_pack,
            "pack_cards": self.pack_cards,
            "current_pack": self.current_pack,
            "current_pick": self.current_pick,
            "previous_scanned_pack": self.previous_scanned_pack,
            "previous_picked_pack": self.previous_picked_pack,
            "current_picked_pick": self.current_picked_pick,
            "draft_history": self.draft_history,
            "draft_start_time": self.draft_start_time,
        });
        let result = serde_json::to_vec(&state)
            .map_err(|e| e.to_string())
            .and_then(|bytes| fs::write(&self.state_file, bytes).map_err(|e| e.to_string()));
        if let Err(error) = result {
            log::error!("Failed to save draft state: {error}");
        }
    }

    pub fn clear_draft(&mut self, full_clear: bool) {
        if full_clear {
            self.search_offset = 0;
            self.draft_start_offset = 0;
            self.file_size = 0;
            self.current_transaction_id = String::new();
            if self.state_file.exists() {
                let _ = fs::remove_file(&self.state_file);
            }
            self.set_data.clear();
            self.metrics_cache = None;
        }

        self.draft_type = LIMITED_TYPE_UNKNOWN;
        self.pick_offset = 0;
        self.pack_offset = 0;
        self.pool_offset = 0;
        self.draft_sets = None;
        self.current_pick = 0;
        self.current_pack = 0;
        self.previous_scanned_pack = 0;
        self.previous_picked_pack = 0;
        self.current_picked_pick = 0;
        self.number_of_players = 8;
        self.picked_cards = empty_slots(self.number_of_players);
        self.pack_cards = empty_slots(self.number_of_players);
        self.initial_pack = empty_slots(self.number_of_players);
        self.taken_cards = Vec::new();
        self.sideboard = Vec::new();
        self.data_source = "None".to_string();
        self.draft_label = String::new();
        self.draft_history = Vec::new();
        self.current_draft_id = String::new();
        self.event_string = String::new();
        self.draft_start_time = String::new();
        if !full_clear {
            self.save_state();
        }
    }

    // -----------------------------------------------------------------------
    // Draft start detection
    // -----------------------------------------------------------------------

    /// Search for the string that represents the start of a draft. Returns
    /// whether a new event was found.
    pub fn draft_start_search(&mut self) -> bool {
        let arena_file_size = match fs::metadata(&self.arena_file) {
            Ok(meta) => meta.len(),
            Err(_) => return false,
        };
        if self.file_size > arena_file_size {
            self.clear_draft(true);
            log::info!(
                "New Arena Log Detected ({}), ({})",
                self.file_size,
                arena_file_size
            );
        }
        self.file_size = arena_file_size;
        let mut offset = self.search_offset;

        let mut update = false;
        let mut event_type = String::new();
        let mut event_line = String::new();
        let mut draft_id = String::new();

        let mut reader = match open_at(&self.arena_file, offset) {
            Ok(reader) => reader,
            Err(error) => {
                log::error!("{error}");
                return update;
            }
        };
        while let Some((line, used)) = reader.next_line() {
            offset += used;
            self.search_offset = offset;
            self.note_timestamp(&line);

            if detect_string(&line, DRAFT_START_STRINGS).is_some() {
                // `detect_string` found a `{`; the entry starts there.
                let entry_string = line.find('{').map_or("", |i| &line[i..]);
                let event_data = process_json(&Value::String(entry_string.to_string()));
                let (is_new, et, did) = self.check_event(&event_data);
                if is_new {
                    update = true;
                    event_type = et;
                    draft_id = did;
                    event_line = line.clone();
                    self.draft_start_offset = offset;
                    self.draft_start_time = self.last_seen_timestamp.clone();
                }
            } else if line.contains("InternalEventName") && line.contains("CardPool") {
                // Deck recovery line.
                if let Some(json_start) = line.find('{') {
                    let event_data = process_json(&Value::String(line[json_start..].to_string()));
                    let internal_name = json_find("InternalEventName", &event_data);
                    if let Some(name) = internal_name.filter(|v| py_truthy(v)) {
                        let dummy_payload = json!({ "EventName": name });
                        let (is_new, et, did) = self.check_event(&dummy_payload);
                        if is_new {
                            update = true;
                            event_type = et;
                            draft_id = did;
                            event_line = line.clone();
                            let card_pool = json_find("CardPool", &event_data);
                            self.draft_start_offset = offset;
                            if let Some(pool) = card_pool.filter(|v| py_truthy(v)) {
                                match py_iter(pool) {
                                    Ok(items) => {
                                        self.taken_cards = items.iter().map(py_str).collect();
                                    }
                                    Err(error) => {
                                        log::error!("Error parsing Deck Recovery line: {error}");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if update {
            if let Some(first) = self.draft_sets.as_ref().and_then(|s| s.first()).cloned() {
                self.new_log(&first, &event_type, &draft_id);
            }
            self.draft_log.info(event_line.trim());
            self.pick_offset = self.draft_start_offset;
            self.pack_offset = self.draft_start_offset;
            self.pool_offset = self.draft_start_offset;
        }
        update
    }

    /// Tracks the newest `[UnityCrossThreadLogger]` timestamp.
    fn note_timestamp(&mut self, line: &str) {
        if let Some(content) = line.strip_prefix("[UnityCrossThreadLogger]") {
            let content = content.trim();
            if content.chars().next().is_some_and(|c| c.is_ascii_digit()) && content.contains(':') {
                self.last_seen_timestamp = content.to_string();
            }
        }
    }

    /// Python `__check_event`: parse a draft start entry. Returns
    /// `(new event, event type, draft id)`.
    fn check_event(&mut self, event_data: &Value) -> (bool, String, String) {
        let draft_id = json_find("id", event_data).map(py_str).unwrap_or_default();
        let event_name = json_find("EventName", event_data);

        let current_event_string = self.event_string.clone();
        let current_transaction_id = self.current_transaction_id.clone();

        if let Some(Value::String(name)) = event_name
            && *name == current_event_string
        {
            if current_transaction_id == draft_id {
                return (false, String::new(), draft_id);
            }
            if json_find("EntryCurrencyType", event_data).is_none() {
                return (false, String::new(), draft_id);
            }
        }

        // Python raises (and logs) for a missing or non-string event name.
        let Some(event_name) = event_name.and_then(Value::as_str) else {
            log::error!("EventName is missing or not a string");
            return (false, String::new(), draft_id);
        };

        log::info!("Event found {event_name}");
        let matched = self
            .check_special_event(event_name)
            .or_else(|| self.check_standard_event(event_name));

        let Some(matched) = matched else {
            return (false, String::new(), draft_id);
        };
        self.clear_draft(false);
        self.draft_type =
            lookup(LIMITED_TYPES_DICT, matched.event_type.as_str()).unwrap_or(LIMITED_TYPE_UNKNOWN);
        self.draft_sets = Some(matched.sets);
        self.draft_label = matched.label;
        self.event_string = event_name.to_string();
        self.current_transaction_id = draft_id.clone();
        self.number_of_players = matched.number_of_players;
        self.save_state();
        (true, matched.event_type, draft_id)
    }

    fn check_special_event(&self, event_name: &str) -> Option<EventMatch> {
        // A specific Qualifier + Draft rule must win over generic Qualifier.
        let mut events: Vec<_> = self.set_list.special_events.iter().collect();
        events.sort_by_key(|event| Reverse(event.keywords.len()));
        for event in events {
            if lookup(LIMITED_TYPES_DICT, event.r#type.as_str()).is_some()
                && event
                    .keywords
                    .iter()
                    .all(|k| event_name.contains(k.as_str()))
            {
                let number_of_players = if event_name.contains(PICK_TWO_EVENT_STRING) {
                    4
                } else {
                    event.number_of_players.max(0) as usize
                };
                return Some(EventMatch {
                    event_type: event.r#type.clone(),
                    label: event.label.chars().take(12).collect(),
                    sets: vec![event.set_code.clone()],
                    number_of_players,
                });
            }
        }
        None
    }

    fn check_standard_event(&self, event_name: &str) -> Option<EventMatch> {
        let event_sections: Vec<&str> = event_name.split('_').collect();

        // Prefer the complete format over an embedded shorter name:
        // PickTwoTradDraft/TradDraft, PickTwoQuickDraft/QuickDraft and
        // TradSealed/Sealed use different rules and statistics.
        let mut type_names: Vec<&str> = LIMITED_TYPES_DICT.iter().map(|(k, _)| *k).collect();
        type_names.sort_by_key(|name| Reverse(name.chars().count()));
        let mut events: Vec<&str> = Vec::new();
        for name in &type_names {
            for section in &event_sections {
                if section.contains(name) {
                    events.push(name);
                }
            }
        }
        if events.is_empty() && event_sections.contains(&"Bot") && event_sections.contains(&"Draft")
        {
            events.push(LIMITED_TYPE_STRING_DRAFT_QUICK);
        }

        let catch_all = DRAFT_DETECTION_CATCH_ALL
            .iter()
            .any(|word| event_sections.iter().any(|section| section.contains(word)));
        if events.is_empty() && catch_all {
            events.push(LIMITED_TYPE_STRING_DRAFT_PREMIER);
        }

        if events.is_empty() {
            return None;
        }

        let upper_sections: Vec<String> = event_sections.iter().map(|s| s.to_uppercase()).collect();
        let mut event_set: Vec<String> = Vec::new();
        let mut candidates: Vec<_> = self.set_list.data.values().collect();
        candidates.sort_by(|a, b| b.set_code.chars().count().cmp(&a.set_code.chars().count()));
        for info in candidates {
            if info.set_code.is_empty() {
                continue;
            }
            let normalized_code = info.set_code.replace('-', " ").replace("CUBE", " CUBE ");
            if normalized_code.split_whitespace().all(|part| {
                let part = part.to_uppercase();
                upper_sections.iter().any(|sec| sec.contains(&part))
            }) {
                event_set = vec![info.set_code.clone()];
                break;
            }
        }

        if event_set.is_empty() {
            for section in &event_sections {
                if events.iter().any(|ev| section.contains(ev)) || py_isdigit(section) {
                    continue;
                }
                if ["TRAD", "COMP", "BOT", "PICK", "TWO"].contains(&section.to_uppercase().as_str())
                {
                    continue;
                }
                let length = section.chars().count();
                if (3..=4).contains(&length) && py_isalnum(section) {
                    event_set = vec![section.to_uppercase()];
                    break;
                }
            }
        }
        if event_set.is_empty() {
            event_set = vec!["UNKN".to_string()];
        }

        let event_type = if events[0] == LIMITED_TYPE_STRING_SEALED {
            if event_sections.contains(&"Trad") {
                LIMITED_TYPE_STRING_TRAD_SEALED
            } else {
                LIMITED_TYPE_STRING_SEALED
            }
        } else {
            events[0]
        };
        Some(EventMatch {
            event_type: event_type.to_string(),
            label: event_type.to_string(),
            sets: event_set,
            number_of_players: if event_name.contains(PICK_TWO_EVENT_STRING) {
                4
            } else {
                8
            },
        })
    }

    // -----------------------------------------------------------------------
    // Core modular logic engines
    // -----------------------------------------------------------------------

    fn offset_mut(&mut self, which: Offset) -> &mut u64 {
        match which {
            Offset::Pick => &mut self.pick_offset,
            Offset::Pack => &mut self.pack_offset,
            Offset::Pool => &mut self.pool_offset,
        }
    }

    /// Python `_scan_log_for_events`: reads the log from one of the pointers,
    /// advances it line by line, logs matching lines to the draft log and hands
    /// each payload (the text from the first `{`) to `handle`. `handle` returns
    /// `true` to stop. The handler runs before the next line is read, as the
    /// Python generator does, so a handler that resets the pointers (a new event)
    /// is seen by the rest of the scan.
    fn scan_log_for_events<F>(&mut self, which: Offset, search_strings: &[&str], mut handle: F)
    where
        F: FnMut(&mut Self, &str) -> bool,
    {
        let mut offset = *self.offset_mut(which);
        let mut reader = match open_at(&self.arena_file, offset) {
            Ok(reader) => reader,
            Err(error) => {
                log::error!("Error scanning {search_strings:?}: {error}");
                return;
            }
        };
        while let Some((line, used)) = reader.next_line() {
            offset += used;
            *self.offset_mut(which) = offset;
            self.note_timestamp(&line);

            if let Some(start_idx) = detect_string(&line, search_strings) {
                self.draft_log.info(line.trim());
                // Ensure we grab the start of the valid JSON dictionary.
                let payload = match line.find('{') {
                    Some(json_start) => &line[json_start..],
                    None => {
                        let at = line
                            .char_indices()
                            .nth(start_idx)
                            .map_or(line.len(), |(i, _)| i);
                        &line[at..]
                    }
                };
                if handle(self, payload) {
                    break;
                }
            }
        }
    }

    /// Python `_parse_events`: the generic event processor.
    fn parse_events(
        &mut self,
        which: Offset,
        search_strings: &[&str],
        extractor: Extractor,
    ) -> bool {
        let mut update = false;
        self.scan_log_for_events(which, search_strings, |scanner, payload| {
            let draft_data = process_json(&Value::String(payload.to_string()));
            if py_truthy(&draft_data) {
                match extractor(scanner, &draft_data) {
                    Ok(true) => update = true,
                    Ok(false) => {}
                    Err(error) => {
                        log::error!("Parse Error for {search_strings:?}: {error}");
                        return false;
                    }
                }
            }
            scanner.step_through
        });
        update
    }

    fn expected_players(&self) -> usize {
        if is_pick_two(self.draft_type) { 4 } else { 8 }
    }

    /// Python `_process_pack_data`: the universal handler for packs across all
    /// draft formats. Returns whether the pack set a new high watermark.
    pub fn process_pack_data(
        &mut self,
        pack: i64,
        pick: i64,
        pack_cards: Vec<String>,
        draft_id: Option<&str>,
    ) -> Result<bool, ScanError> {
        if pack == 0 || pick == 0 || pack_cards.is_empty() {
            return Ok(false);
        }

        self.check_and_wipe_stale_pool(pack, pick, &pack_cards, draft_id, true);

        let expected_players = self.expected_players();
        self.number_of_players = expected_players;

        // Handle pack transitions securely.
        if pack > self.previous_scanned_pack || self.initial_pack.len() != expected_players {
            self.initial_pack = empty_slots(expected_players);
            self.pack_cards = empty_slots(expected_players);
            self.previous_scanned_pack = pack;
        } else if pack < self.previous_scanned_pack {
            // Ignore severely delayed logs from a completely different pack to
            // prevent memory corruption.
            return Ok(false);
        }

        let pack_index = (pick - 1).rem_euclid(expected_players as i64) as usize;

        // Prevent duplicate processing of the exact same pack.
        if self.pack_cards.len() > pack_index && self.pack_cards[pack_index] == pack_cards {
            return Ok(false);
        }

        // Commit data safely.
        let initial_empty = self
            .initial_pack
            .get(pack_index)
            .ok_or_else(|| scan_error("list index out of range"))?
            .is_empty();
        if initial_empty && pick <= expected_players as i64 {
            self.initial_pack[pack_index] = pack_cards.clone();
        }
        *self
            .pack_cards
            .get_mut(pack_index)
            .ok_or_else(|| scan_error("list assignment index out of range"))? = pack_cards.clone();

        // Update high watermark.
        let mut is_new_high_watermark = false;
        if pack > self.current_pack || (pack == self.current_pack && pick >= self.current_pick) {
            self.current_pack = pack;
            self.current_pick = pick;
            is_new_high_watermark = true;
        }

        self.record_pack(pack, pick, pack_cards);
        self.save_state();
        Ok(is_new_high_watermark)
    }

    /// Python `_process_pick_data`: the universal handler for human and bot
    /// picks. Returns whether the pick was new.
    pub fn process_pick_data(
        &mut self,
        pack: i64,
        pick: i64,
        cards: Vec<String>,
        draft_id: Option<&str>,
    ) -> Result<bool, ScanError> {
        if cards.is_empty() || pack == 0 || pick == 0 {
            return Ok(false);
        }

        self.check_and_wipe_stale_pool(pack, pick, &cards, draft_id, false);

        // DYNAMIC EVENT UPGRADE: if MTGA mislabels a Pick-Two draft as a
        // standard draft, detect it from the number of cards in the pick.
        if cards.len() >= 2 && !is_pick_two(self.draft_type) {
            log::info!(
                "Dynamically upgrading event to Pick-Two based on payload size: {}",
                cards.len()
            );
            self.draft_type = if self.draft_type == LIMITED_TYPE_DRAFT_TRADITIONAL {
                LIMITED_TYPE_DRAFT_PICK_TWO_TRAD
            } else if self.draft_type == LIMITED_TYPE_DRAFT_QUICK {
                LIMITED_TYPE_DRAFT_PICK_TWO_QUICK
            } else {
                LIMITED_TYPE_DRAFT_PICK_TWO
            };
            // Keep packs recorded under 8 seats; picks 1-4 use the same slot in
            // a 4-seat pod.
            self.initial_pack.truncate(4);
            self.pack_cards.truncate(4);
            self.picked_cards.truncate(4);
        }

        // Enforce the maximum cards per pick (MTGA JSON array-bloat bugs).
        let mut cards = cards;
        cards.truncate(self.cards_per_pick());

        let expected_players = self.expected_players();
        self.number_of_players = expected_players;

        // Prevent duplicate processing of historical picks.
        if pack < self.previous_picked_pack {
            return Ok(false);
        }
        if pack == self.previous_picked_pack && pick <= self.current_picked_pick {
            return Ok(false);
        }

        let pack_index = (pick - 1).rem_euclid(expected_players as i64) as usize;

        if pack > self.previous_picked_pack || self.picked_cards.len() != expected_players {
            self.picked_cards = empty_slots(expected_players);
        }

        self.picked_cards[pack_index].extend(cards.iter().cloned());
        self.taken_cards.extend(cards);

        self.previous_picked_pack = pack;
        self.current_picked_pick = pick;

        if pack > self.current_pack || (pack == self.current_pack && pick >= self.current_pick) {
            self.current_pack = pack;
            self.current_pick = pick;
        }

        self.save_state();
        Ok(true)
    }

    /// Python `_check_and_wipe_stale_pool`: starts over when a pack or pick
    /// belongs to a different draft than the pool in memory.
    pub fn check_and_wipe_stale_pool(
        &mut self,
        pack: i64,
        pick: i64,
        current_cards: &[String],
        draft_id: Option<&str>,
        is_pack: bool,
    ) {
        let mut wipe = false;
        let str_draft_id = draft_id.unwrap_or("").to_string();
        let str_current_id = self.current_draft_id.clone();

        // 1. Draft ID exact match protection.
        if !str_draft_id.is_empty() && !str_current_id.is_empty() {
            if str_draft_id != str_current_id {
                wipe = true;
            } else {
                // Exact match: we are re-reading history. Do not wipe.
                return;
            }
        } else if !str_draft_id.is_empty()
            && str_current_id.is_empty()
            && !self.load_state(Some(&str_draft_id))
            && !self.taken_cards.is_empty()
        {
            wipe = true;
        }

        // ID-less bot drafts still need reset detection. A replayed pick can
        // contain a subset of its recorded pack; one shared card is not enough
        // to identify an entire new pack as historical.
        let mut position = (self.current_pack, self.current_pick);
        if is_pack {
            // Picks are scanned before packs. Their newer watermark must not
            // make earlier, not-yet-reconstructed packs look like a new draft.
            position = self
                .draft_history
                .iter()
                .map(|entry| (entry.pack, entry.pick))
                .fold((self.previous_scanned_pack, 0), |best, item| best.max(item));
        }
        let backwards = (pack, pick) < position;
        if !wipe && backwards && !current_cards.is_empty() {
            let is_historical = self.draft_history.iter().any(|entry| {
                entry.pack == pack
                    && entry.pick == pick
                    && current_cards.iter().all(|c| entry.cards.contains(c))
            });
            wipe = !is_historical;
        }

        if wipe {
            log::info!(
                "Stale Pool Wiped. Trigger: Pack {pack} Pick {pick} vs Current P{}P{}",
                self.current_pack,
                self.current_pick
            );
            self.taken_cards = Vec::new();
            self.picked_cards = empty_slots(self.number_of_players);
            self.draft_history = Vec::new();
            self.sideboard = Vec::new();
            self.current_pack = 0;
            self.current_pick = 0;
            self.previous_picked_pack = 0;
            self.previous_scanned_pack = 0;
            self.current_picked_pick = 0;
            self.initial_pack = empty_slots(self.number_of_players);
            self.pack_cards = empty_slots(self.number_of_players);
        }

        if !str_draft_id.is_empty() && str_draft_id != str_current_id {
            self.current_draft_id = str_draft_id;
            self.save_state();
        }
    }

    // -----------------------------------------------------------------------
    // Event dispatcher
    // -----------------------------------------------------------------------

    /// Scans the log for new packs, picks and pools. Returns whether anything
    /// changed. Like the orchestrator, call [`Self::draft_start_search`] first.
    pub fn draft_data_search(&mut self) -> bool {
        let changes = self.perform_search_logic();
        if self.draft_type == LIMITED_TYPE_UNKNOWN {
            self.draft_start_search();
        }
        changes
    }

    fn perform_search_logic(&mut self) -> bool {
        let (pk, pi, pp) = (
            self.current_pack,
            self.current_pick,
            self.current_picked_pick,
        );
        let mut explicit_update = false;

        // RECOVERY MODE: if the app restarts mid-draft and misses EventJoin,
        // infer the draft type from the active log events.
        if self.draft_type == LIMITED_TYPE_UNKNOWN {
            if self.search_pack_notify() || self.search_pick_human() {
                self.draft_type = LIMITED_TYPE_DRAFT_PREMIER_V2;
                self.number_of_players = 8;
                explicit_update = true;
            } else if self.search_pack_bot() || self.search_pick_bot() {
                self.draft_type = LIMITED_TYPE_DRAFT_QUICK;
                self.number_of_players = 8;
                explicit_update = true;
            } else if self.search_card_pool() {
                self.draft_type = LIMITED_TYPE_SEALED;
                explicit_update = true;
            }
        }

        let draft_type = self.draft_type;
        if draft_type == LIMITED_TYPE_DRAFT_PREMIER_V1 {
            explicit_update |= self.search_pick_v1();
            explicit_update |= self.search_pack_notify();
            explicit_update |= self.search_card_pool();
        } else if [
            LIMITED_TYPE_DRAFT_PREMIER_V2,
            LIMITED_TYPE_DRAFT_PICK_TWO,
            LIMITED_TYPE_DRAFT_TRADITIONAL,
            LIMITED_TYPE_DRAFT_PICK_TWO_TRAD,
            // Contender drafts are human live drafts (Premier protocol).
            LIMITED_TYPE_DRAFT_CONTENDER,
        ]
        .contains(&draft_type)
        {
            explicit_update |= self.search_pick_human();
            explicit_update |= self.search_pack_notify();
            explicit_update |= self.search_card_pool();
        } else if [LIMITED_TYPE_DRAFT_QUICK, LIMITED_TYPE_DRAFT_PICK_TWO_QUICK]
            .contains(&draft_type)
        {
            explicit_update |= self.search_pick_bot();
            explicit_update |= self.search_pack_bot();
            explicit_update |= self.search_card_pool();
        } else if [LIMITED_TYPE_SEALED, LIMITED_TYPE_SEALED_TRADITIONAL].contains(&draft_type) {
            explicit_update |= self.search_card_pool();
        }

        pk != self.current_pack
            || pi != self.current_pick
            || pp != self.current_picked_pick
            || explicit_update
    }

    // -----------------------------------------------------------------------
    // Modular parsers
    // -----------------------------------------------------------------------

    fn search_pack_notify(&mut self) -> bool {
        fn extract(scanner: &mut ArenaScanner, data: &Value) -> Result<bool, ScanError> {
            let Some(cards_raw) = json_find("PackCards", data).filter(|v| py_truthy(v)) else {
                return Ok(false);
            };
            let pack = int_or(json_find("SelfPack", data), 0)?;
            let pick = int_or(json_find("SelfPick", data), 0)?;
            let draft_id = draft_id_text(find_either("DraftId", "draftId", data));
            let pack_cards = card_id_list(cards_raw);
            scanner.process_pack_data(pack, pick, pack_cards, Some(&draft_id))
        }
        self.parse_events(Offset::Pack, &[DRAFT_PACK_STRING_PREMIER], extract)
    }

    fn search_pick_human(&mut self) -> bool {
        fn extract(scanner: &mut ArenaScanner, data: &Value) -> Result<bool, ScanError> {
            let cards: Vec<String> = match find_either("GrpIds", "cardIds", data) {
                Some(Value::Array(items)) => items
                    .iter()
                    .map(py_str)
                    .filter(|card| card != "0")
                    .collect(),
                _ => {
                    let grp_id = json_find("GrpId", data)
                        .or_else(|| json_find("cardId", data))
                        .or_else(|| json_find("PickGrpId", data));
                    match grp_id {
                        Some(value) if py_str(value) != "0" => vec![py_str(value)],
                        _ => Vec::new(),
                    }
                }
            };
            if cards.is_empty() {
                return Ok(false);
            }

            let pack = int_or(find_either("Pack", "packNumber", data), 0)?;
            let pick = int_or(find_either("Pick", "pickNumber", data), 0)?;
            let draft_id = draft_id_text(find_either("DraftId", "draftId", data));
            scanner.process_pick_data(pack, pick, cards, Some(&draft_id))
        }
        self.parse_events(Offset::Pick, &[DRAFT_PICK_STRING_PREMIER], extract)
    }

    fn search_pick_v1(&mut self) -> bool {
        fn extract(scanner: &mut ArenaScanner, data: &Value) -> Result<bool, ScanError> {
            let pack = int_or(json_find("Pack", data), 0)?;
            let pick = int_or(json_find("Pick", data), 0)?;
            let cards = match json_find("GrpId", data) {
                Some(value) if py_str(value) != "0" => vec![py_str(value)],
                _ => Vec::new(),
            };
            if cards.is_empty() {
                return Ok(false);
            }
            let draft_id = draft_id_text(find_either("DraftId", "draftId", data));
            scanner.process_pick_data(pack, pick, cards, Some(&draft_id))
        }
        self.parse_events(Offset::Pick, &[DRAFT_PICK_STRING_PREMIER_OLD], extract)
    }

    fn search_pack_bot(&mut self) -> bool {
        fn extract(scanner: &mut ArenaScanner, data: &Value) -> Result<bool, ScanError> {
            if json_find("DraftStatus", data) != Some(&Value::String("PickNext".to_string())) {
                return Ok(false);
            }
            let Some(cards) = json_find("DraftPack", data).filter(|v| py_truthy(v)) else {
                return Ok(false);
            };

            // Bot drafts are 0-indexed, so we add 1.
            let pack = match json_find("PackNumber", data) {
                Some(value) => py_int(value)? + 1,
                None => 1,
            };
            let pick = match json_find("PickNumber", data) {
                Some(value) => py_int(value)? + 1,
                None => 1,
            };

            let pack_cards = card_id_list(cards);
            let mut changed = scanner.process_pack_data(pack, pick, pack_cards, None)?;

            // Quick draft explicit taken cards sync.
            if let Some(picked) = json_find("PickedCards", data).filter(|v| py_truthy(v)) {
                let picked_list = card_id_list(picked);
                if picked_list.len() > scanner.taken_cards.len() {
                    scanner.taken_cards = picked_list.clone();
                    // Copy: sharing one list makes the next slot-0 pick count twice.
                    *scanner
                        .picked_cards
                        .get_mut(0)
                        .ok_or_else(|| scan_error("list assignment index out of range"))? =
                        picked_list;
                    changed = true;
                }
            }
            Ok(changed)
        }
        self.parse_events(Offset::Pack, &[DRAFT_PACK_STRING_QUICK], extract)
    }

    fn search_pick_bot(&mut self) -> bool {
        fn extract(scanner: &mut ArenaScanner, data: &Value) -> Result<bool, ScanError> {
            let cards: Vec<String> = match find_either("CardIds", "cardIds", data) {
                Some(Value::Array(items)) => items
                    .iter()
                    .map(py_str)
                    .filter(|card| card != "0")
                    .collect(),
                _ => match find_either("CardId", "cardId", data) {
                    Some(value) if py_str(value) != "0" => vec![py_str(value)],
                    _ => Vec::new(),
                },
            };
            if cards.is_empty() {
                return Ok(false);
            }

            let pack = match json_find("PackNumber", data) {
                Some(value) => py_int(value)? + 1,
                None => 1,
            };
            let pick = match json_find("PickNumber", data) {
                Some(value) => py_int(value)? + 1,
                None => 1,
            };
            scanner.process_pick_data(pack, pick, cards, None)
        }
        self.parse_events(Offset::Pick, &[DRAFT_PICK_STRING_QUICK], extract)
    }

    fn search_card_pool(&mut self) -> bool {
        let mut update = false;
        self.scan_log_for_events(Offset::Pool, &["\"CardPool\":["], |scanner, payload| {
            match scanner.card_pool_payload(payload) {
                Ok(true) => update = true,
                Ok(false) => {}
                Err(error) => log::error!("Card Pool Search Error: {error}"),
            }
            false
        });
        update
    }

    /// One payload of `_search_card_pool`. Returns whether the pool changed.
    fn card_pool_payload(&mut self, payload: &str) -> Result<bool, ScanError> {
        let data = process_json(&Value::String(payload.to_string()));
        if !py_truthy(&data) {
            return Ok(false);
        }
        let Some(data) = data.as_object() else {
            return Err(scan_error("payload is not an object"));
        };
        let mut pool: Vec<Value> = Vec::new();
        let mut detected_event_name: Option<Value> = None;
        let current_event_string = self.event_string.clone();
        let matches_current = |name: Option<&Value>| {
            current_event_string.is_empty()
                || name == Some(&Value::String(current_event_string.clone()))
        };

        // Check root first.
        if data.contains_key("CardPool") && data.contains_key("InternalEventName") {
            let name = data.get("InternalEventName");
            detected_event_name = name.cloned();
            if matches_current(name) {
                pool.extend(py_iter(data.get("CardPool").unwrap_or(&Value::Null))?);
            }
        } else {
            let course = data
                .get("Course")
                .or_else(|| data.get("Courses"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            match &course {
                Value::Array(courses) => {
                    for entry in courses {
                        let Some(entry) = entry.as_object() else {
                            return Err(scan_error("course entry is not an object"));
                        };
                        let name = entry.get("InternalEventName");
                        if matches_current(name) {
                            detected_event_name = name.cloned();
                            pool.extend(py_iter(entry.get("CardPool").unwrap_or(&Value::Null))?);
                            break;
                        }
                    }
                }
                Value::Object(entry) => {
                    let name = entry.get("InternalEventName");
                    if matches_current(name) {
                        detected_event_name = name.cloned();
                        pool.extend(py_iter(entry.get("CardPool").unwrap_or(&Value::Null))?);
                    }
                }
                _ => {}
            }
        }

        // RECOVERY: if we found a pool but didn't have an event registered,
        // register it now.
        if !pool.is_empty()
            && current_event_string.is_empty()
            && let Some(name) = detected_event_name.filter(py_truthy)
        {
            let dummy_payload = json!({ "EventName": name });
            self.check_event(&dummy_payload);
        }

        if pool.is_empty() {
            return Ok(false);
        }
        let pool_strs: Vec<String> = pool.iter().map(py_str).collect();
        let mut current_sorted = self.taken_cards.clone();
        current_sorted.sort();
        let mut pool_sorted = pool_strs.clone();
        pool_sorted.sort();
        if self.taken_cards.is_empty() || current_sorted != pool_sorted {
            self.taken_cards = pool_strs;
            self.save_state();
            return Ok(true);
        }
        Ok(false)
    }

    // -----------------------------------------------------------------------
    // Data retrieval
    // -----------------------------------------------------------------------

    /// Python `retrieve_data_sources`: data-source label to file path, with the
    /// current event's formats and the newest datasets first.
    pub fn retrieve_data_sources(&self) -> IndexMap<String, String> {
        let result = retrieve_local_set_list(
            &self.paths,
            &mut self.local_set_cache.borrow_mut(),
            None,
            None,
        );
        match result {
            Ok((file_list, _errors)) => data_sources_from(file_list, self.draft_type),
            Err(error) => {
                log::error!("{error}");
                none_data_sources()
            }
        }
    }

    /// Python `retrieve_set_data`: loads a dataset file as the active data.
    pub fn retrieve_set_data(&mut self, file: &Path) -> std::io::Result<FileIntegrity> {
        self.set_data.clear();
        let result = self.set_data.open_file(file);
        self.metrics_cache = Some(SetMetrics::new(Some(&self.set_data), 2));
        result
    }

    pub fn retrieve_set_metrics(&mut self) -> &SetMetrics {
        if self.metrics_cache.is_none() {
            self.metrics_cache = Some(SetMetrics::new(Some(&self.set_data), 2));
        }
        self.metrics_cache.as_ref().expect("metrics cache just set")
    }

    pub fn retrieve_tier_data(&mut self) -> IndexMap<String, TierList> {
        let (event_set, _) = self.retrieve_current_limited_event();
        self.tier_folder.retrieve_data(&event_set).0
    }

    /// Python `_has_win_rate`.
    fn has_win_rate(value: &Value) -> bool {
        match value {
            Value::Number(n) => n.as_f64().is_some_and(|f| f > 0.0),
            Value::Bool(b) => *b,
            Value::String(s) => s.trim().parse::<f64>().is_ok_and(|f| f > 0.0),
            _ => false,
        }
    }

    /// Python `retrieve_color_win_rate`: UI label to deck-filter key.
    pub fn retrieve_color_win_rate(&self, label_type: &str) -> IndexMap<String, String> {
        self.color_win_rate_for(DECK_FILTERS, label_type)
    }

    /// [`Self::retrieve_color_win_rate`] over an explicit filter list (Python's
    /// tests patch `constants.DECK_FILTERS`).
    pub fn color_win_rate_for(
        &self,
        deck_filters: &[&str],
        label_type: &str,
    ) -> IndexMap<String, String> {
        let ratings = self.set_data.get_color_ratings();
        let mut deck_colors: IndexMap<String, String> = IndexMap::new();
        for filter_key in deck_filters {
            let std_key = normalize_color_string(filter_key);
            let mut display_label = std_key.clone();
            if label_type == constants::DECK_FILTER_FORMAT_NAMES
                && let Some(name) = lookup(COLOR_NAMES_DICT, std_key.as_str())
            {
                display_label = name.to_string();
            }
            let rating = ratings.get(&std_key);
            if *filter_key == constants::FILTER_OPTION_AUTO
                || *filter_key == constants::FILTER_OPTION_ALL_DECKS
            {
                if let Some(rating) = rating {
                    display_label = format!("{display_label} ({}%)", py_str(rating));
                }
                deck_colors.insert((*filter_key).to_string(), display_label);
            } else if let Some(rating) = rating
                && Self::has_win_rate(rating)
            {
                // Pairs the dataset lists at 0.0% have no games behind them;
                // offering them only produces a table of "-".
                deck_colors.insert(
                    (*filter_key).to_string(),
                    format!("{display_label} ({}%)", py_str(rating)),
                );
            }
        }
        deck_colors.into_iter().map(|(k, v)| (v, k)).collect()
    }

    pub fn retrieve_current_picked_cards(&mut self) -> Vec<Arc<Card>> {
        if self.current_pick == 0 {
            return Vec::new();
        }
        let pack_index =
            (self.current_pick - 1).rem_euclid(self.expected_players() as i64) as usize;
        match self.picked_cards.get(pack_index).cloned() {
            Some(ids) => self.set_data.get_data_by_id(&ids),
            None => Vec::new(),
        }
    }

    pub fn retrieve_current_missing_cards(&mut self) -> Vec<Arc<Card>> {
        let pack_index =
            (self.current_pick - 1).rem_euclid(self.expected_players() as i64) as usize;
        if pack_index < self.pack_cards.len() && pack_index < self.initial_pack.len() {
            let card_list: Vec<String> = self.initial_pack[pack_index]
                .iter()
                .filter(|x| !self.pack_cards[pack_index].contains(x))
                .cloned()
                .collect();
            return self.set_data.get_data_by_id(&card_list);
        }
        Vec::new()
    }

    /// Python `retrieve_current_pack_cards`: the current pack, each card with a
    /// `returnable_at` list (the picks at which it may wheel back).
    pub fn retrieve_current_pack_cards(&mut self) -> Vec<Card> {
        if self.current_pick == 0 {
            return Vec::new();
        }
        let expected_players = self.expected_players();
        let pack_index = (self.current_pick - 1).rem_euclid(expected_players as i64) as usize;
        let Some(pack_ids) = self.pack_cards.get(pack_index).cloned() else {
            return Vec::new();
        };
        let raw_cards = self.set_data.get_data_by_id(&pack_ids);

        // WHEEL PREDICTION: cross-reference initial_pack slots to see which
        // cards might come back.
        let rotation_size = expected_players as i64;
        let mut returnable_picks_by_name: HashMap<String, Vec<i64>> = HashMap::new();
        for i in 0..self.initial_pack.len() {
            if i == pack_index || self.initial_pack[i].is_empty() {
                continue;
            }
            // A pack from slot i wheels back at pick (i+1) + rotation_size.
            let return_pick = (i as i64 + 1) + rotation_size;
            if return_pick > self.current_pick {
                let picked_from_slot: &[String] =
                    self.picked_cards.get(i).map_or(&[], Vec::as_slice);
                let remaining_ids: Vec<String> = self.initial_pack[i]
                    .iter()
                    .filter(|cid| !picked_from_slot.contains(cid))
                    .cloned()
                    .collect();
                for name in self.set_data.get_names_by_id(&remaining_ids) {
                    returnable_picks_by_name
                        .entry(name)
                        .or_default()
                        .push(return_pick);
                }
            }
        }

        raw_cards
            .iter()
            .map(|card| {
                let mut card_copy = (**card).clone();
                let mut picks = returnable_picks_by_name
                    .get(card.name_or_empty())
                    .cloned()
                    .unwrap_or_default();
                picks.sort_unstable();
                card_copy
                    .extra
                    .insert("returnable_at".to_string(), json!(picks));
                card_copy
            })
            .collect()
    }

    /// The number of cards taken per passing round (1, or 2 for Pick-Two).
    pub fn cards_per_pick(&self) -> usize {
        if is_pick_two(self.draft_type) { 2 } else { 1 }
    }

    pub fn retrieve_taken_cards(&mut self) -> Vec<Arc<Card>> {
        let ids = self.taken_cards.clone();
        self.set_data.get_data_by_id(&ids)
    }

    pub fn retrieve_current_pack_and_pick(&self) -> (i64, i64) {
        (self.current_pack, self.current_pick)
    }

    /// `(set code, event label)` of the current event; empty when unknown.
    pub fn retrieve_current_limited_event(&self) -> (String, String) {
        (
            self.draft_sets
                .as_ref()
                .and_then(|sets| sets.first())
                .cloned()
                .unwrap_or_default(),
            self.draft_label.clone(),
        )
    }

    fn record_pack(&mut self, pack: i64, pick: i64, card_ids: Vec<String>) {
        if self
            .draft_history
            .last()
            .is_some_and(|last| last.pack == pack && last.pick == pick)
        {
            return;
        }
        self.draft_history.push(HistoryEntry {
            pack,
            pick,
            cards: card_ids,
        });
    }

    pub fn retrieve_draft_history(&self) -> &[HistoryEntry] {
        &self.draft_history
    }
}

fn none_data_sources() -> IndexMap<String, String> {
    DATA_SOURCES_NONE
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

/// The ordering and labelling half of `retrieve_data_sources`, on an
/// already-read file list. With a known `draft_type`, datasets of that
/// format come first, then the newest collection and end dates.
pub fn data_sources_from(
    mut file_list: Vec<DatasetInfo>,
    draft_type: i32,
) -> IndexMap<String, String> {
    if draft_type != LIMITED_TYPE_UNKNOWN && !file_list.is_empty() {
        let found_types: Vec<&str> = LIMITED_TYPES_DICT
            .iter()
            .filter(|(_, v)| *v == draft_type)
            .map(|(k, _)| *k)
            .collect();
        // `sort(reverse=True)` keeps equal keys in their original order.
        file_list.sort_by(|a, b| {
            let key = |x: &DatasetInfo| {
                (
                    found_types.contains(&x.event_type.as_str()),
                    x.collection_date.clone(),
                    x.end_date.clone(),
                )
            };
            key(b).cmp(&key(a))
        });
    }
    let mut data_sources = IndexMap::new();
    for file in &file_list {
        let set_code = &file.set_name;
        let chars: Vec<char> = set_code.chars().collect();
        let is_year_code = chars.len() >= 3
            && matches!(chars[0], 'Y' | 'y')
            && chars[1].is_ascii_digit()
            && chars[2].is_ascii_digit();
        let prefix = if is_year_code {
            format!("[{}]", chars.iter().take(6).collect::<String>())
        } else {
            format!("[{set_code}]")
        };
        data_sources.insert(
            format!("{prefix} {} ({})", file.event_type, file.user_group),
            file.file_location.clone(),
        );
    }
    if data_sources.is_empty() {
        none_data_sources()
    } else {
        data_sources
    }
}

impl crate::dataset_selection::EventSource for ArenaScanner {
    fn current_limited_event(&self) -> (String, String) {
        self.retrieve_current_limited_event()
    }

    fn data_sources(&self) -> IndexMap<String, String> {
        self.retrieve_data_sources()
    }

    fn draft_type(&self) -> i32 {
        self.draft_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scanner(paths: &Paths) -> ArenaScanner {
        ArenaScanner::new(
            paths.base_dir.join("Player.log"),
            SetDictionary::default(),
            paths,
            ScannerOptions::default(),
        )
    }

    fn ids(cards: &[&str]) -> Vec<String> {
        cards.iter().map(|card| (*card).into()).collect()
    }

    // Python: test_draft_state_recovery and
    // test_load_state_normalizes_legacy_string_draft_type.
    #[test]
    fn saves_and_reopens_a_draft_in_a_fresh_data_directory() {
        let temp = tempfile::tempdir().unwrap();
        let paths = Paths::new(temp.path(), temp.path());
        let mut first = scanner(&paths);
        first.draft_type = LIMITED_TYPE_DRAFT_CONTENDER;
        first.event_string = "ContenderDraft_MSH_20260707".into();
        first
            .process_pack_data(1, 1, ids(&["123", "456"]), Some("draft-one"))
            .unwrap();
        first
            .process_pick_data(1, 1, ids(&["456"]), Some("draft-one"))
            .unwrap();

        let mut restored = scanner(&paths);
        assert!(!restored.load_state(Some("draft-two")));
        assert_eq!(restored.draft_type, LIMITED_TYPE_DRAFT_CONTENDER);
        assert_eq!(restored.event_string, first.event_string);
        assert_eq!(restored.current_draft_id, "draft-one");
        assert_eq!(restored.retrieve_current_pack_and_pick(), (1, 1));
        assert_eq!(restored.taken_cards, ["456"]);
        assert_eq!(restored.draft_history, first.draft_history);
        assert_eq!(restored.initial_pack, first.initial_pack);

        let mut legacy: Value =
            serde_json::from_slice(&fs::read(&restored.state_file).unwrap()).unwrap();
        legacy["draft_type"] = json!("ContenderDraft");
        fs::write(&restored.state_file, serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(scanner(&paths).draft_type, LIMITED_TYPE_DRAFT_CONTENDER);
    }

    // Python: test_idless_p1p1_replay_preserves_completed_pool and
    // test_idless_new_pack_resets_old_pool_even_with_shared_card.
    #[test]
    fn distinguishes_a_replayed_pack_from_a_new_idless_draft() {
        let temp = tempfile::tempdir().unwrap();
        let mut scanner = scanner(&Paths::new(temp.path(), temp.path()));
        scanner.draft_type = LIMITED_TYPE_DRAFT_QUICK;
        scanner
            .process_pack_data(1, 1, ids(&["shared", "old"]), None)
            .unwrap();
        scanner
            .process_pick_data(1, 1, ids(&["old"]), None)
            .unwrap();
        scanner
            .process_pack_data(3, 10, ids(&["last"]), None)
            .unwrap();
        assert!(
            !scanner
                .process_pack_data(1, 1, ids(&["shared", "old"]), None)
                .unwrap()
        );
        assert_eq!(scanner.taken_cards, ["old"]);
        assert!(
            scanner
                .process_pack_data(1, 1, ids(&["shared", "new"]), None)
                .unwrap()
        );
        assert!(scanner.taken_cards.is_empty());
        assert_eq!(scanner.retrieve_current_pack_and_pick(), (1, 1));
    }

    #[test]
    fn does_not_advance_past_an_unterminated_log_entry() {
        let temp = tempfile::tempdir().unwrap();
        let mut scanner = scanner(&Paths::new(temp.path(), temp.path()));
        fs::write(&scanner.arena_file, b"unrelated\r\npartial").unwrap();
        scanner.draft_start_search();
        assert_eq!(scanner.search_offset, 11);
        let mut file = OpenOptions::new()
            .append(true)
            .open(&scanner.arena_file)
            .unwrap();
        file.write_all(b" line\n").unwrap();
        scanner.draft_start_search();
        assert_eq!(
            scanner.search_offset,
            fs::metadata(&scanner.arena_file).unwrap().len()
        );
    }
}
