//! Port of `src/file_extractor.py`: builds set files from the Arena card
//! database and 17Lands data, and finds the Arena log and install folders.
//!
//! Platforms: Linux (native Steam, Flatpak/snap Steam, Proton, Lutris, Bottles
//! and plain Wine prefixes, including the Wine drive-path mapping through
//! `<prefix>/dosdevices`) is the main target, macOS comes second.
//!
//! Skipped (Windows only): the `WINDOWS_DRIVES` x `WINDOWS_PROGRAM_FILES` search
//! lists in [`search_arena_log_locations`] and
//! [`FileExtractor::retrieve_local_arena_data`] (with no folder given, Windows
//! finds nothing). The Windows branch of [`retrieve_arena_directory`] (the
//! `(.*?)/Managed` regex, no Wine mapping) and the Windows branch that uses a
//! given folder are kept, as they cost nothing; neither is exercised outside
//! one test.
//!
//! Differences from Python:
//! - **Environment is explicit.** Python reads `sys.platform`, `~` and the
//!   `constants` globals. Here an [`Environment`] (home folder and
//!   [`Platform`]) is the first argument of the discovery functions, and a
//!   [`FileExtractor`] owns one plus the [`Paths`] it writes to. Nothing reads
//!   the real home folder unless the caller builds [`Environment::current`].
//! - `LOCAL_DATA_FOLDER_PATH_LINUX`, computed at import time in Python, is
//!   [`local_data_folder_path_linux`].
//! - **No glob crate.** [`glob_expand`] covers the patterns the constants use
//!   (`*` and `?` inside one path component; like Python's `glob`, they do not
//!   match dot-files). The home folder is always taken literally, which is what
//!   `glob.escape` achieves in Python.
//! - Python's mixed-type dicts are typed. A card is a [`Card`]; the
//!   intermediate rows between the database and the temp file are
//!   [`LocalCard`]s (raw ids plus the card being built). Database rows are
//!   `serde_json` maps, so the lenient `dict.get`/truthiness logic of
//!   `_retrieve_local_cards` stays as is.
//! - The Arena database is opened read-only (Python opens it read-write).
//! - `list(set(...))` of the mapped types and subtypes has no defined order in
//!   Python (it depends on hash randomization). Here duplicates are dropped and
//!   the first-seen order is kept; "Creature" still goes first.
//! - A card row that fails halfway through `_retrieve_local_cards` leaves a
//!   partial entry in Python (and reading stops there). Here no entry is added.
//!   A card whose color name is not in `CARD_COLORS_DICT` keeps its mapped
//!   name, types and subtypes but gets an empty color list (Python leaves the
//!   color ids in it).
//! - A NULL localization text is stored as `""`.
//! - `_inject_community_tags` and the 17Lands download use the clients that
//!   the [`FileExtractor`] holds (`seventeenlands`, `tagger`), which tests
//!   replace with fake fetchers. `time.sleep` calls are the [`Timing`] fields.
//! - `export_card_data` writes compact JSON (Python adds a space after `,` and
//!   `:` and escapes non-ASCII). `allow_nan=False` becomes a check of every
//!   number in the card ratings ([`ensure_finite`]). The dataset cache hook is
//!   [`FileExtractor::invalidate_local_set_cache`], since the cache is not
//!   global here. The Sets and Temp folders are created when the extractor is
//!   built (Python creates them at import).
//! - `combined_data` is the typed [`CombinedData`]; its keys come out in the
//!   order `meta`, `color_ratings`, `card_ratings`.
//! - `check_set_data` returns the missing names (Python returns `None`).
//! - Python raises `IndexError` when no 17Lands set code is selected; here
//!   [`FileExtractor::download_card_data`] returns a failure message.
//! - Python's `_download_expansion` catches every exception and turns it into
//!   the result string; nothing in the port raises, so that guard is gone.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::{Duration, SystemTime};

use indexmap::IndexMap;
use regex::Regex;
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::card::{Card, DeckColorStats};
use crate::constants;
use crate::dataset::CardSource;
use crate::limited_sets::SetInfo;
use crate::paths::Paths;
use crate::scryfall_tagger::ScryfallTagger;
use crate::seventeenlands::{LegacyCardRatings, Seventeenlands};
use crate::ui_progress::{ProgressBar, StatusVar, UIProgress, Ui};
use crate::utils::{FileIntegrity, check_file_integrity, clean_string};

// ---------------------------------------------------------------------------
// Environment
// ---------------------------------------------------------------------------

/// The operating system, as far as this module cares (Python `sys.platform`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    MacOs,
    /// Every other system. Windows is not a target; see the module docs.
    Windows,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "linux") {
            Platform::Linux
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Windows
        }
    }
}

/// What Python reads from the machine: `os.path.expanduser("~")` and
/// `sys.platform`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    pub home: PathBuf,
    pub platform: Platform,
}

impl Environment {
    pub fn new(home: impl Into<PathBuf>, platform: Platform) -> Self {
        Self {
            home: home.into(),
            platform,
        }
    }

    /// The real home folder and platform of this process.
    pub fn current() -> Self {
        let home = dirs::home_dir()
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_default();
        Self::new(home, Platform::current())
    }
}

// ---------------------------------------------------------------------------
// Small Python-compatible helpers
// ---------------------------------------------------------------------------

/// Python truthiness of a database value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python `str(value)` for the values a database row holds.
fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => format!("{:?}", n.as_f64().unwrap_or(0.0)),
        },
        other => other.to_string(),
    }
}

/// Python `int(text)` for decimal text: surrounding whitespace, a sign and
/// underscores between digits are accepted.
fn py_int(text: &str) -> Option<i64> {
    let text = text.trim();
    let (negative, digits) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || !digits.bytes().all(|b| b.is_ascii_digit() || b == b'_')
    {
        return None;
    }
    let cleaned: String = digits.chars().filter(|c| *c != '_').collect();
    let value: i64 = cleaned.parse().ok()?;
    Some(if negative { -value } else { value })
}

/// `[int(x) for x in text.split(",")]`.
fn parse_int_csv(text: &str) -> Result<Vec<i64>, String> {
    text.split(',')
        .map(|part| py_int(part).ok_or_else(|| format!("invalid literal for int(): '{part}'")))
        .collect()
}

/// The key `json.dump` writes for a dict key.
fn json_key(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        other => py_str(other),
    }
}

/// Python `str.capitalize` for the ASCII text used in time periods.
fn py_capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first
            .to_uppercase()
            .chain(chars.flat_map(char::to_lowercase))
            .collect(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------------------
// Module-level functions
// ---------------------------------------------------------------------------

/// Python `initialize_card_data`: gives a card zeroed stats for every deck
/// color, plus the defaults the UI expects. A card always has `cmc` and
/// `types` here; the name defaults to `"Unknown Card"`.
pub fn initialize_card_data(card: &mut Card) {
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
    card.deck_colors = constants::DECK_COLORS
        .iter()
        .map(|color| ((*color).to_string(), zero()))
        .collect();
    if card.name.is_none() {
        card.name = Some("Unknown Card".to_string());
    }
}

/// Python `check_set_data`: logs every 17Lands card that the assembled set
/// lacks, and returns those names.
pub fn check_set_data<S: AsRef<str>>(
    set_data: &IndexMap<String, Card>,
    ratings_data: impl IntoIterator<Item = S>,
) -> Vec<String> {
    let local_names: HashSet<String> = set_data
        .values()
        .map(|card| card.name_or_empty().replace("///", "//"))
        .collect();
    let mut missing = Vec::new();
    for rated_card in ratings_data {
        if !local_names.contains(rated_card.as_ref()) {
            log::error!("Card {} Missing", rated_card.as_ref());
            missing.push(rated_card.as_ref().to_string());
        }
    }
    missing
}

/// Python `decode_mana_cost`: the readable cost and the mana value of Arena's
/// `oldschoolmanatext` (`"o2oUoU"` is `{2}{U}{U}`, 4).
pub fn decode_mana_cost(encoded_cost: Option<&str>) -> (String, i64) {
    let mut decoded_cost = String::new();
    let mut cmc = 0;
    if let Some(encoded) = encoded_cost.filter(|c| !c.is_empty()) {
        let cost_string: String = encoded.chars().filter(|c| *c != '(' && *c != ')').collect();
        let rest: String = cost_string.chars().skip(1).collect();
        for section in rest.split('o') {
            cmc += if !section.is_empty() && section.bytes().all(|b| b.is_ascii_digit()) {
                section.parse::<i64>().unwrap_or(1)
            } else {
                1
            };
            decoded_cost.push_str(&format!("{{{section}}}"));
        }
    }
    (decoded_cost, cmc)
}

/// Python `extract_types`: the main card types found in a type line.
pub fn extract_types(type_line: &str) -> Vec<String> {
    [
        constants::CARD_TYPE_CREATURE,
        constants::CARD_TYPE_PLANESWALKER,
        constants::CARD_TYPE_LAND,
        constants::CARD_TYPE_INSTANT,
        constants::CARD_TYPE_SORCERY,
        constants::CARD_TYPE_ENCHANTMENT,
        constants::CARD_TYPE_ARTIFACT,
    ]
    .iter()
    .filter(|t| type_line.contains(**t))
    .map(|t| (*t).to_string())
    .collect()
}

/// Python `check_date`: false for a date in the future or one that does not
/// parse. Extra `-` parts are ignored, as in Python.
pub fn check_date(date: &str) -> bool {
    let parts: Vec<&str> = date.split('-').collect();
    if parts.len() < 3 {
        return false;
    }
    let (Some(year), Some(month), Some(day)) =
        (py_int(parts[0]), py_int(parts[1]), py_int(parts[2]))
    else {
        return false;
    };
    if !(1..=9999).contains(&year) {
        return false;
    }
    let (Ok(month), Ok(day)) = (u32::try_from(month), u32::try_from(day)) else {
        return false;
    };
    let Some(start_of_day) = chrono::NaiveDate::from_ymd_opt(year as i32, month, day)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
    else {
        return false;
    };
    start_of_day <= chrono::Local::now().naive_local()
}

/// Python's `os.path.abspath`: absolute, with `.` and `..` resolved lexically.
fn abspath(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Python `os.path.realpath`: symlinks resolved as far as the path exists.
fn realpath(path: &Path) -> PathBuf {
    let path = abspath(path);
    if let Ok(real) = fs::canonicalize(&path) {
        return real;
    }
    // Resolve the longest existing prefix, then append the rest.
    let mut tail = Vec::new();
    let mut head = path.clone();
    while !head.exists() {
        match head.file_name() {
            Some(name) => tail.push(name.to_os_string()),
            None => return path,
        }
        if !head.pop() {
            return path;
        }
    }
    let mut real = fs::canonicalize(&head).unwrap_or(head);
    for name in tail.into_iter().rev() {
        real.push(name);
    }
    real
}

/// `fnmatch` for one path component, with `*` and `?`.
fn component_matches(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|skip| component_matches(rest, &name[skip..])),
        Some(('?', rest)) => !name.is_empty() && component_matches(rest, &name[1..]),
        Some((c, rest)) => name.first() == Some(c) && component_matches(rest, &name[1..]),
    }
}

/// Python `glob.glob(os.path.join(glob.escape(base), pattern))`, sorted. The
/// `pattern` is relative to `base` and uses `/`; `*` and `?` match inside one
/// component and never match a leading dot.
pub fn glob_expand(base: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut current = vec![base.to_path_buf()];
    for component in pattern.split('/').filter(|c| !c.is_empty()) {
        if component.contains('*') || component.contains('?') {
            let pattern_chars: Vec<char> = component.chars().collect();
            let mut next = Vec::new();
            for dir in &current {
                let Ok(entries) = fs::read_dir(dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.') && !component.starts_with('.') {
                        continue;
                    }
                    let name_chars: Vec<char> = name.chars().collect();
                    if component_matches(&pattern_chars, &name_chars) {
                        next.push(dir.join(&name));
                    }
                }
            }
            current = next;
        } else {
            current = current.into_iter().map(|dir| dir.join(component)).collect();
        }
    }
    let mut found: Vec<PathBuf> = current
        .into_iter()
        .filter(|path| fs::symlink_metadata(path).is_ok())
        .collect();
    found.sort();
    found.dedup();
    found
}

static LIBRARY_PATH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""path"\s+"([^"]+)""#).expect("valid regex"));

/// Python `_linux_steam_libraries`: every Steam library root, the well-known
/// install locations plus the extra libraries that `libraryfolders.vdf`
/// declares. Duplicates are dropped, first occurrence kept.
pub fn linux_steam_libraries(home: &Path) -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = constants::STEAM_ROOTS_LINUX
        .iter()
        .map(|root| home.join(root))
        .collect();
    let mut libraries = roots.clone();

    for root in &roots {
        for config_path in [
            root.join("config").join("libraryfolders.vdf"),
            root.join("steamapps").join("libraryfolders.vdf"),
        ] {
            match fs::read(&config_path) {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    libraries.extend(
                        LIBRARY_PATH_RE
                            .captures_iter(&text)
                            .map(|capture| PathBuf::from(&capture[1])),
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => log::error!(
                    "Error reading Steam library folders from {}: {error}",
                    config_path.display()
                ),
            }
        }
    }

    let mut seen = HashSet::new();
    libraries.retain(|library| seen.insert(library.clone()));
    libraries
}

/// Python `LOCAL_DATA_FOLDER_PATH_LINUX`: the first existing `MTGA_Data`
/// folder under the Steam roots, then the Wine prefixes.
pub fn local_data_folder_path_linux(home: &Path) -> Option<PathBuf> {
    let steam = constants::STEAM_ROOTS_LINUX
        .iter()
        .map(|root| format!("{root}/{}", constants::_STEAM_MTGA_DATA_TAIL));
    let wine = constants::WINE_PREFIXES_LINUX
        .iter()
        .map(|prefix| format!("{prefix}/{}", constants::_WINE_MTGA_DATA_TAIL));
    steam
        .chain(wine)
        .find_map(|pattern| glob_expand(home, &pattern).into_iter().next())
}

/// Python `linux_arena_log_locations`: every existing `Player.log`, most
/// recently written first. Paths are canonicalized, so a symlinked Steam root
/// does not list the same file twice.
pub fn linux_arena_log_locations(home: &Path) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    for library in linux_steam_libraries(home) {
        candidates.push(
            library
                .join("steamapps")
                .join("compatdata")
                .join(constants::MTGA_STEAM_APPID)
                .join("pfx")
                .join("drive_c")
                .join("users")
                .join("steamuser")
                .join(constants::LOG_LOCATION_APPDATA_SUFFIX),
        );
    }

    for prefix in constants::WINE_PREFIXES_LINUX {
        let pattern = format!(
            "{prefix}/drive_c/users/*/{}",
            constants::LOG_LOCATION_APPDATA_SUFFIX
        );
        candidates.extend(glob_expand(home, &pattern));
    }

    let mut found: IndexMap<PathBuf, SystemTime> = IndexMap::new();
    for candidate in &candidates {
        let Ok(real) = fs::canonicalize(candidate) else {
            continue;
        };
        match fs::metadata(&real) {
            Ok(meta) if meta.is_file() => match meta.modified() {
                Ok(modified) => {
                    found.insert(real, modified);
                }
                Err(error) => log::error!(
                    "Error checking Arena log candidate {}: {error}",
                    candidate.display()
                ),
            },
            _ => {}
        }
    }

    let mut ordered: Vec<(PathBuf, SystemTime)> = found.into_iter().collect();
    ordered.sort_by_key(|a| std::cmp::Reverse(a.1));
    let ordered: Vec<PathBuf> = ordered.into_iter().map(|(path, _)| path).collect();
    if ordered.len() > 1 {
        log::info!("Multiple Arena logs found, using most recently written: {ordered:?}");
    }
    ordered
}

/// Python `search_arena_log_locations`: the command-line location, then a
/// location the user pinned, then the system locations, then the stored
/// location (unless it looks like a temp folder). `""` when nothing is found.
pub fn search_arena_log_locations(
    env: &Environment,
    arg_location: Option<&str>,
    config_location: Option<&str>,
    config_pinned: bool,
) -> String {
    let exists = |path: &str| !path.is_empty() && Path::new(path).exists();
    let arg_location = arg_location.unwrap_or("");
    let config_location = config_location.unwrap_or("");

    // 1. Manual command line argument.
    if exists(arg_location) {
        return arg_location.to_string();
    }

    // 2. A pinned location beats auto-discovery while it still exists.
    if config_pinned && exists(config_location) {
        return config_location.to_string();
    }

    // 3. System default paths.
    let system_paths: Vec<PathBuf> = match env.platform {
        Platform::Linux => linux_arena_log_locations(&env.home),
        Platform::MacOs => vec![env.home.join(constants::LOG_LOCATION_OSX)],
        // Skipped: the Windows drive search.
        Platform::Windows => Vec::new(),
    };
    for path in &system_paths {
        if path.exists() {
            return path.to_string_lossy().into_owned();
        }
    }

    // 4. The unpinned stored path, unless it looks like a temp folder.
    if exists(config_location)
        && !config_location.contains("/private/var/")
        && !config_location.contains("/tmp/")
    {
        return config_location.to_string();
    }

    String::new()
}

static WINE_DRIVE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z]):[/\\](.*)$").expect("valid regex"));
static MANAGED_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"'([^']+)/Managed'").expect("valid regex"));
static MANAGED_WINDOWS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)'(.*?)/Managed'").expect("valid regex"));
static DRIVE_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z]:").expect("valid regex"));

/// Python `_wine_path_to_unix`: translates a Wine path such as
/// `S:/steamapps/common/MTGA/MTGA_Data` into the Unix path it maps to, through
/// the drive-letter links in `<prefix>/dosdevices`. The prefix is found from
/// the log location, which always lies inside the prefix's `drive_c`. `""` when
/// the path cannot be mapped.
pub fn wine_path_to_unix(windows_path: &str, log_location: &Path) -> String {
    let Some(capture) = WINE_DRIVE_RE.captures(windows_path) else {
        return String::new();
    };
    let drive = capture[1].to_lowercase();
    let rest = capture[2].replace('\\', "/");

    let log = abspath(log_location);
    let components: Vec<Component> = log.components().collect();
    let Some(index) = components
        .iter()
        .position(|c| c.as_os_str() == std::ffi::OsStr::new("drive_c"))
    else {
        return String::new();
    };
    let prefix: PathBuf = components[..index].iter().collect();
    let drive_root = prefix.join("dosdevices").join(format!("{drive}:"));
    if !drive_root.exists() {
        return String::new();
    }
    realpath(&drive_root.join(rest))
        .to_string_lossy()
        .into_owned()
}

/// Python `retrieve_arena_directory`: the Arena install folder named in the
/// first 50 lines of `Player.log`. On Linux, Wine drive paths are mapped
/// through the prefix, and the default install folder is the fallback.
pub fn retrieve_arena_directory(env: &Environment, log_location: &Path) -> String {
    let mut arena_directory = String::new();
    let result = (|| -> std::io::Result<()> {
        let file = fs::File::open(log_location)?;
        let mut reader = BufReader::new(file);
        for _ in 0..50 {
            let mut raw = Vec::new();
            if reader.read_until(b'\n', &mut raw)? == 0 {
                break;
            }
            let line = String::from_utf8_lossy(&raw);
            if !line.contains("Managed") {
                continue;
            }
            let path = if env.platform == Platform::Windows {
                MANAGED_WINDOWS_RE
                    .captures(&line)
                    .map(|c| c[1].to_string())
                    .unwrap_or_default()
            } else {
                let mut path = MANAGED_RE
                    .captures(&line)
                    .map(|c| c[1].to_string())
                    .unwrap_or_default();
                // Wine/Proton logs a drive-letter path ('S:/...').
                if DRIVE_PREFIX_RE.is_match(&path) {
                    path = wine_path_to_unix(&path, log_location);
                }
                path
            };
            if !path.is_empty() && Path::new(&path).exists() {
                arena_directory = path;
                break;
            }
        }
        if arena_directory.is_empty()
            && env.platform == Platform::Linux
            && let Some(fallback) = local_data_folder_path_linux(&env.home)
            && fallback.exists()
        {
            arena_directory = fallback.to_string_lossy().into_owned();
        }
        Ok(())
    })();
    if let Err(error) = result {
        log::error!("{error}");
    }
    arena_directory
}

/// Python `search_local_files`: the files in `paths` whose names start with
/// one of `file_prefixes`, newest first.
pub fn search_local_files(paths: &[PathBuf], file_prefixes: &[&str]) -> Vec<PathBuf> {
    let mut file_locations = Vec::new();
    for file_path in paths {
        if !file_path.exists() {
            continue;
        }
        for prefix in file_prefixes {
            match fs::read_dir(file_path) {
                Ok(entries) => {
                    let mut names: Vec<String> = entries
                        .flatten()
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .filter(|name| name.starts_with(prefix))
                        .collect();
                    names.sort();
                    file_locations.extend(names.into_iter().map(|name| file_path.join(name)));
                }
                Err(error) => log::error!("{error}"),
            }
        }
    }

    let mut stamped = Vec::with_capacity(file_locations.len());
    let mut failed = false;
    for location in &file_locations {
        match fs::metadata(location).and_then(|m| m.modified()) {
            Ok(modified) => stamped.push((location.clone(), modified)),
            Err(error) => {
                log::error!("Error sorting local files: {error}");
                failed = true;
                break;
            }
        }
    }
    if !failed {
        stamped.sort_by_key(|a| std::cmp::Reverse(a.1));
        file_locations = stamped.into_iter().map(|(path, _)| path).collect();
    }
    file_locations
}

// ---------------------------------------------------------------------------
// Arena database as a CardSource
// ---------------------------------------------------------------------------

/// The MTGA SQLite lookup that `Dataset._resolve_unknown_id` does: the card
/// title for an arena id, from the newest `Raw_CardDatabase_*` file under
/// `<db_path>/Downloads/Raw` that knows it. The Scryfall half is delegated to
/// `fallback` (nothing by default).
pub struct ArenaDatabase {
    db_path: Option<PathBuf>,
    fallback: Option<Box<dyn CardSource>>,
}

impl ArenaDatabase {
    /// `db_path` is the Arena data folder (`.../MTGA_Data`), Python's `db_path`.
    pub fn new(db_path: Option<PathBuf>) -> Self {
        Self {
            db_path,
            fallback: None,
        }
    }

    /// Uses `fallback` for `scryfall_collection`.
    pub fn with_fallback(mut self, fallback: Box<dyn CardSource>) -> Self {
        self.fallback = Some(fallback);
        self
    }

    fn lookup_in_file(db_file: &Path, grp_id: &str) -> Option<String> {
        let conn = Connection::open_with_flags(
            db_file,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| log::error!("Failed to read MTGA DB file {}: {e}", db_file.display()))
        .ok()?;
        let _ = conn.busy_timeout(Duration::from_secs(5));

        // Every localization table, so non-English clients work and empty
        // deprecated tables do not hide a match.
        let mut tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'Localizations%'",
            )
            .and_then(|mut stmt| {
                stmt.query_map([], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(|e| log::error!("Failed to read MTGA DB file {}: {e}", db_file.display()))
            .ok()?;
        if tables.is_empty() {
            tables.push(constants::LOCAL_DATABASE_TABLE_LOCALIZATION.to_string());
        }

        let numeric_id = py_int(grp_id);
        for table in tables {
            let query = format!(
                "SELECT loc.Loc FROM Cards c JOIN \"{table}\" loc ON c.titleid = loc.LocId WHERE c.grpid = ?"
            );
            let name: Option<Option<String>> = match numeric_id {
                Some(id) => conn.query_row(&query, [id], |row| row.get(0)),
                None => conn.query_row(&query, [grp_id], |row| row.get(0)),
            }
            .ok();
            if let Some(Some(name)) = name
                && !name.is_empty()
            {
                return Some(name);
            }
        }
        None
    }
}

impl CardSource for ArenaDatabase {
    fn lookup_arena_db(&mut self, grp_id: &str) -> Option<String> {
        let db_folder = self
            .db_path
            .as_ref()
            .filter(|p| !p.as_os_str().is_empty())?
            .join(constants::LOCAL_DOWNLOADS_DATA);
        if !db_folder.exists() {
            return None;
        }
        let files = search_local_files(
            std::slice::from_ref(&db_folder),
            &[constants::LOCAL_DATA_FILE_PREFIX_DATABASE],
        );
        // Several files, in case Arena split the data (basics in an older one).
        files
            .iter()
            .find_map(|db_file| Self::lookup_in_file(db_file, grp_id))
    }

    fn scryfall_collection(&mut self, arena_ids: &[i64]) -> Result<Vec<Value>, String> {
        match self.fallback.as_mut() {
            Some(fallback) => fallback.scryfall_collection(arena_ids),
            None => Ok(Vec::new()),
        }
    }
}

// ---------------------------------------------------------------------------
// Local database rows
// ---------------------------------------------------------------------------

/// Python's `{localization id: text}`.
pub type CardText = HashMap<i64, String>;

/// Python's `card_enumerators`: enum value to localization id, per kind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardEnumerators {
    pub colors: HashMap<i64, i64>,
    pub types: HashMap<i64, i64>,
    pub subtypes: HashMap<i64, i64>,
}

/// One card between the database and the temp file: the Arena ids that still
/// have to be mapped to names, and the card as far as it is built.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LocalCard {
    /// Python `name`, while it is a list of localization ids.
    pub name_ids: Vec<i64>,
    /// Python `types`, while it is a list of enum values.
    pub type_ids: Vec<i64>,
    pub subtype_ids: Vec<i64>,
    pub color_ids: Vec<i64>,
    pub card: Card,
}

/// Python's `{expansion code: {group id: card}}`.
pub type LocalCardData = IndexMap<String, IndexMap<i64, LocalCard>>;

/// A database row as Python's `dict(row)`.
pub type Row = Map<String, Value>;

/// Runs `sql` and returns each row as a map keyed by column name.
fn query_rows(conn: &Connection, sql: &str) -> rusqlite::Result<Vec<Row>> {
    let mut statement = conn.prepare(sql)?;
    let names: Vec<String> = statement.column_names().map(str::to_string).collect();
    let rows = statement.query_map([], |row| {
        let mut map = Row::new();
        for (index, name) in names.iter().enumerate() {
            let value = match row.get_ref(index)? {
                ValueRef::Null | ValueRef::Blob(_) => Value::Null,
                ValueRef::Integer(i) => Value::from(i),
                ValueRef::Real(f) => Value::from(f),
                ValueRef::Text(bytes) => Value::from(String::from_utf8_lossy(bytes).into_owned()),
            };
            map.insert(name.clone(), value);
        }
        Ok(map)
    })?;
    rows.collect()
}

fn required<'a>(row: &'a Row, key: &str) -> Result<&'a Value, String> {
    row.get(key).ok_or_else(|| format!("KeyError: '{key}'"))
}

static DIGITAL_SET_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[yY]\d{2}$").expect("valid regex"));

/// Python `FileExtractor._process_linked_faces`: shares types and the lowest
/// mana cost between the faces of a double-faced card. Errors are logged.
pub fn process_linked_faces(
    card: &Row,
    card_data: &mut LocalCardData,
    card_set: &str,
    group_id: i64,
) {
    if let Err(error) = process_linked_faces_inner(card, card_data, card_set, group_id) {
        log::error!("{error}");
    }
}

fn primary_truthy(card: &Card) -> bool {
    card.isprimarycard.is_some_and(|v| v != 0)
}

fn process_linked_faces_inner(
    card: &Row,
    card_data: &mut LocalCardData,
    card_set: &str,
    group_id: i64,
) -> Result<(), String> {
    let linked_faces = required(card, constants::LOCAL_CARDS_KEY_LINKED_FACES)?;
    if !truthy(linked_faces) {
        return Ok(());
    }
    let linked_text = linked_faces
        .as_str()
        .ok_or("AttributeError: linked faces are not text")?;
    let linked_ids = parse_int_csv(linked_text)?;
    let primary_value = required(card, constants::LOCAL_CARDS_KEY_PRIMARY)?;
    let card_is_primary = truthy(primary_value);

    for linked_id in linked_ids {
        if linked_id >= group_id {
            continue;
        }
        let lookup = |card_data: &LocalCardData, id: i64| -> Result<(), String> {
            card_data
                .get(card_set)
                .and_then(|set| set.get(&id))
                .map(|_| ())
                .ok_or_else(|| format!("KeyError: {id}"))
        };

        if !card_is_primary {
            lookup(card_data, linked_id)?;
            let linked_is_primary = primary_truthy(&card_data[card_set][&linked_id].card);
            if linked_is_primary {
                // Add types to the previously seen linked card.
                let types_value = required(card, constants::LOCAL_CARDS_KEY_TYPES)?;
                let types = if truthy(types_value) {
                    let text = types_value
                        .as_str()
                        .ok_or("AttributeError: types are not text")?;
                    parse_int_csv(text)?
                } else {
                    Vec::new()
                };
                let cost_value = required(card, constants::LOCAL_CARDS_KEY_CASTING_COST)?;
                let linked = card_data
                    .get_mut(card_set)
                    .and_then(|set| set.get_mut(&linked_id))
                    .ok_or("KeyError")?;
                linked.type_ids.extend(types);

                // Use the lowest mana cost for double-faced cards
                // (4 for Dusk // Dawn).
                if truthy(cost_value) && linked.card.linkedfacetype.is_some_and(|t| t == 6) {
                    let cost = cost_value
                        .as_str()
                        .ok_or("TypeError: mana cost is not text")?;
                    let (mana_cost, cmc) = decode_mana_cost(Some(cost));
                    if (cmc as f64) < linked.card.cmc {
                        linked.card.cmc = cmc as f64;
                        linked.card.mana_cost = mana_cost;
                    }
                }
                continue;
            }
        }
        if card_is_primary {
            // Retrieve types from the previously seen linked card.
            lookup(card_data, linked_id)?;
            let linked_types = card_data[card_set][&linked_id].type_ids.clone();
            let group = card_data
                .get_mut(card_set)
                .and_then(|set| set.get_mut(&group_id))
                .ok_or("KeyError")?;
            group.type_ids.extend(linked_types);

            // Python also tests `linked.cmc < group.cmc` here for linked-face
            // type 6, but then assigns the group's cmc and mana cost to
            // themselves, so nothing changes.
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Combined data
// ---------------------------------------------------------------------------

/// Python `combined_data`: the set file being built.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CombinedData {
    pub meta: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_ratings: Option<IndexMap<String, f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_ratings: Option<IndexMap<String, Card>>,
    /// Anything else a caller stores.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl CombinedData {
    /// `{"meta": {"collection_date": str(datetime.datetime.now())}}`.
    pub fn fresh() -> Self {
        let mut meta = Map::new();
        meta.insert(
            "collection_date".to_string(),
            Value::from(
                chrono::Local::now()
                    .naive_local()
                    .format("%Y-%m-%d %H:%M:%S%.6f")
                    .to_string(),
            ),
        );
        Self {
            meta,
            ..Self::default()
        }
    }
}

/// Python's `json.dump(..., allow_nan=False)`: false when a card holds a NaN
/// or infinite number (serde would write those as `null`).
pub fn ensure_finite(data: &CombinedData) -> bool {
    let finite = |value: &Option<f64>| value.is_none_or(f64::is_finite);
    let ratings_ok = data
        .color_ratings
        .as_ref()
        .is_none_or(|ratings| ratings.values().all(|v| v.is_finite()));
    let cards_ok = data.card_ratings.as_ref().is_none_or(|cards| {
        cards.values().all(|card| {
            card.cmc.is_finite()
                && card.deck_colors.values().all(|s| {
                    [
                        &s.gihwr,
                        &s.ohwr,
                        &s.gpwr,
                        &s.gnswr,
                        &s.gdwr,
                        &s.alsa,
                        &s.ata,
                        &s.iwd,
                        &s.samples,
                        &s.seen_count,
                        &s.pick_count,
                        &s.game_count,
                        &s.play_rate,
                        &s.ngp,
                        &s.ngoh,
                        &s.gih,
                        &s.ngnd,
                        &s.ngd,
                    ]
                    .into_iter()
                    .all(finite)
                })
        })
    });
    ratings_ok && cards_ok
}

// ---------------------------------------------------------------------------
// FileExtractor
// ---------------------------------------------------------------------------

/// The pauses and retry counts that Python reads from `constants` and
/// `time.sleep`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// `CARD_RATINGS_ATTEMPT_MAX`.
    pub attempt_max: i32,
    /// `CARD_RATINGS_BACKOFF_DELAY_SECONDS`.
    pub backoff_delay: Duration,
    /// `CARD_RATINGS_INTER_DELAY_SECONDS`.
    pub inter_delay: Duration,
    /// The `time.sleep(2)` between color-ratings attempts.
    pub color_ratings_retry_delay: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            attempt_max: constants::CARD_RATINGS_ATTEMPT_MAX,
            backoff_delay: Duration::from_secs(
                constants::CARD_RATINGS_BACKOFF_DELAY_SECONDS as u64,
            ),
            inter_delay: Duration::from_secs(constants::CARD_RATINGS_INTER_DELAY_SECONDS as u64),
            color_ratings_retry_delay: Duration::from_secs(2),
        }
    }
}

impl Timing {
    /// No pauses, default attempt count; for tests.
    pub fn instant() -> Self {
        Self {
            backoff_delay: Duration::ZERO,
            inter_delay: Duration::ZERO,
            color_ratings_retry_delay: Duration::ZERO,
            ..Self::default()
        }
    }
}

const NO_DATABASE_MESSAGE: &str =
    "Unable to access local Arena data. Log in to MTGA and try again.";

/// Python `FileExtractor`.
pub struct FileExtractor {
    /// Python's `UIProgress` base class.
    pub ui_progress: UIProgress,
    pub selected_sets: SetInfo,
    pub set_list: Vec<String>,
    pub draft: String,
    pub session: String,
    pub start_date: String,
    pub end_date: String,
    pub time_period: String,
    pub user_group: String,
    pub directory: Option<PathBuf>,
    pub card_ratings: IndexMap<String, LegacyCardRatings>,
    pub combined_data: CombinedData,
    pub card_dict: IndexMap<String, Card>,
    pub deck_colors: Vec<String>,
    pub sets_17lands: Vec<String>,
    pub threshold: i32,
    pub paths: Paths,
    pub env: Environment,
    pub seventeenlands: Seventeenlands,
    pub tagger: ScryfallTagger,
    pub timing: Timing,
    /// Called after a dataset file was written, so the app can drop its
    /// cached set list (`utils.invalidate_local_set_cache` in Python).
    pub invalidate_local_set_cache: Option<Box<dyn FnMut() + Send>>,
}

impl FileExtractor {
    /// Python `FileExtractor(directory, progress, status, ui, threshold)`.
    /// Files go under `paths`; discovery uses [`Environment::current`] and the
    /// real HTTP clients (replace the public fields to change that).
    pub fn new(
        directory: Option<PathBuf>,
        progress: Option<Arc<dyn ProgressBar>>,
        status: Option<Arc<dyn StatusVar>>,
        ui: Option<Arc<dyn Ui>>,
        threshold: i32,
        paths: Paths,
    ) -> Self {
        for folder in [paths.sets_folder(), paths.temp_folder()] {
            if let Err(error) = fs::create_dir_all(&folder) {
                log::error!("Could not create {}: {error}", folder.display());
            }
        }
        let seventeenlands = Seventeenlands::with_http(paths.raw_cache_folder());
        let tagger = ScryfallTagger::with_http(paths.raw_cache_folder());
        Self {
            ui_progress: UIProgress::new(progress, status, ui, 0.0),
            selected_sets: SetInfo::default(),
            set_list: Vec::new(),
            draft: String::new(),
            session: String::new(),
            start_date: String::new(),
            end_date: String::new(),
            time_period: constants::TIME_PERIOD_DEFAULT.to_string(),
            user_group: String::new(),
            directory: directory.filter(|d| !d.as_os_str().is_empty()),
            card_ratings: IndexMap::new(),
            combined_data: CombinedData::fresh(),
            card_dict: IndexMap::new(),
            deck_colors: constants::DECK_COLORS
                .iter()
                .map(|c| (*c).to_string())
                .collect(),
            sets_17lands: Vec::new(),
            threshold,
            paths,
            env: Environment::current(),
            seventeenlands,
            tagger,
            timing: Timing::default(),
            invalidate_local_set_cache: None,
        }
    }

    /// Python `_update_status`.
    pub fn update_status(&self, message: &str) {
        self.ui_progress.update_status(message);
    }

    /// Python `_update_progress`.
    pub fn update_progress(&self, value: f64, increment: bool) {
        self.ui_progress.update_progress(value, increment);
    }

    /// Python `clear_data`.
    pub fn clear_data(&mut self) {
        self.combined_data = CombinedData::fresh();
        self.card_dict = IndexMap::new();
        self.card_ratings = IndexMap::new();
    }

    /// Python `select_sets`.
    pub fn select_sets(&mut self, sets: SetInfo) {
        self.selected_sets = sets;
    }

    /// Python `set_draft_type`.
    pub fn set_draft_type(&mut self, draft_type: &str) {
        self.draft = draft_type.to_string();
    }

    /// Python `set_start_date`: false (and no change) for a future or invalid
    /// date.
    pub fn set_start_date(&mut self, start_date: &str) -> bool {
        if !check_date(start_date) {
            return false;
        }
        self.start_date = start_date.to_string();
        self.combined_data
            .meta
            .insert("start_date".to_string(), Value::from(start_date));
        true
    }

    /// Python `set_end_date`.
    pub fn set_end_date(&mut self, end_date: &str) -> bool {
        if !check_date(end_date) {
            return false;
        }
        self.end_date = end_date.to_string();
        self.combined_data
            .meta
            .insert("end_date".to_string(), Value::from(end_date));
        true
    }

    /// Python `set_time_period`: an empty value means the default preset.
    pub fn set_time_period(&mut self, time_period: &str) {
        self.time_period = if time_period.is_empty() {
            constants::TIME_PERIOD_DEFAULT.to_string()
        } else {
            time_period.to_string()
        };
        self.combined_data.meta.insert(
            "time_period".to_string(),
            Value::from(self.time_period.clone()),
        );
    }

    /// Python `set_user_group`: anything unknown means "All".
    pub fn set_user_group(&mut self, user_group: &str) {
        self.user_group = if constants::LIMITED_GROUPS_LIST.contains(&user_group) {
            user_group.to_string()
        } else {
            constants::LIMITED_USER_GROUP_ALL.to_string()
        };
    }

    /// Python `set_version`.
    pub fn set_version(&mut self, version: Value) {
        self.combined_data
            .meta
            .insert("version".to_string(), version);
    }

    /// Python `set_game_count`.
    pub fn set_game_count(&mut self, game_count: i64) {
        self.combined_data
            .meta
            .insert("game_count".to_string(), Value::from(game_count));
    }

    /// Python `set_color_ratings`.
    pub fn set_color_ratings(&mut self, color_ratings: IndexMap<String, f64>) {
        self.combined_data.color_ratings = Some(color_ratings);
    }

    /// Python `_get_linux_steam_library_paths`.
    pub fn get_linux_steam_library_paths(&self) -> Vec<PathBuf> {
        linux_steam_libraries(&self.env.home)
    }

    /// Python `download_card_data`: the local Arena cards, the 17Lands data per
    /// archetype and the Scryfall tags, assembled into one set file. Returns
    /// `(success, message, database size)`.
    pub fn download_card_data(&mut self, database_size: u64) -> (bool, String, u64) {
        self.update_status("Searching Local Files");
        // 1. The local card database (name, id, colors).
        let (result, result_string, temp_size) = self.retrieve_local_arena_data(database_size);
        if !result {
            return (false, result_string, 0);
        }

        self.update_status("Starting Deep Data Retrieval...");

        // 2. One download per archetype in color_ratings (already filtered by
        // the threshold); "All Decks" is always fetched.
        let mut target_colors: Vec<String> = self
            .combined_data
            .color_ratings
            .as_ref()
            .map(|ratings| ratings.keys().cloned().collect())
            .unwrap_or_default();
        if !target_colors.iter().any(|c| c == "All Decks") {
            target_colors.insert(0, "All Decks".to_string());
        }
        log::info!(
            "Fetching card data for {} archetypes: {target_colors:?}",
            target_colors.len()
        );

        let Some(set_code) = self.selected_sets.seventeenlands.first().cloned() else {
            return (false, "No 17Lands set code is selected".to_string(), 0);
        };

        let ui = self.ui_progress.clone();
        let mut update_ui = move |message: &str, value: u32| {
            ui.update_status(message);
            ui.update_progress(f64::from(value), false);
        };
        let color_refs: Vec<&str> = target_colors.iter().map(String::as_str).collect();
        let download = self.seventeenlands.download_set_data(
            &set_code,
            &self.draft,
            &self.time_period,
            &color_refs,
            &self.user_group,
            Some(&mut update_ui),
        );
        let deep_ratings = match download {
            Ok(ratings) => ratings,
            Err(error) => {
                let text = error.to_string();
                if text.contains("404") || text.contains("400") {
                    log::warn!(
                        "17Lands API returned {text}. Proceeding with local card data only."
                    );
                    IndexMap::new()
                } else {
                    return (false, format!("Network Error: {text}"), 0);
                }
            }
        };

        // 3. Assemble the final dataset.
        let (matched_count, total_17lands_count) = self.assemble_deep_set(&deep_ratings);

        // Backfill game_count if needed.
        let current_game_count = self
            .combined_data
            .meta
            .get("game_count")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if current_game_count == 0.0 {
            let mut max_samples = 0.0_f64;
            for card in self
                .combined_data
                .card_ratings
                .iter()
                .flat_map(|c| c.values())
            {
                if let Some(samples) = card.deck_colors.get("All Decks").and_then(|s| s.samples)
                    && samples > max_samples
                {
                    max_samples = samples;
                }
            }
            if max_samples > 0.0 {
                let value = if max_samples.fract() == 0.0 {
                    Value::from(max_samples as i64)
                } else {
                    Value::from(max_samples)
                };
                self.combined_data
                    .meta
                    .insert("game_count".to_string(), value);
                log::info!("Backfilled game_count to {max_samples} from card data");
            }
        }

        let ui = self.ui_progress.clone();
        let mut update_ui = move |message: &str, value: u32| {
            ui.update_status(message);
            ui.update_progress(f64::from(value), false);
        };
        let tag_errors = self.inject_community_tags(Some(&mut update_ui));

        // 4. Export.
        let filename = self.export_card_data();

        let total_cards = self
            .combined_data
            .card_ratings
            .as_ref()
            .map_or(0, |c| c.len());
        let cards_with_tags = self
            .combined_data
            .card_ratings
            .iter()
            .flat_map(|c| c.values())
            .filter(|c| !c.tags.is_empty())
            .count();
        let archetypes_found = target_colors.len();

        let coverage_pct = if total_17lands_count > 0 {
            matched_count as f64 / total_17lands_count as f64 * 100.0
        } else {
            0.0
        };

        let mut tag_status = cards_with_tags.to_string();
        if cards_with_tags == 0 {
            if tag_errors.is_empty() {
                tag_status.push_str(" (Not yet tagged by Scryfall community)");
            } else {
                tag_status.push_str(" (Network/API Error)");
            }
        }

        let mut stats_msg = format!(
            "17Lands Coverage: {matched_count} / {total_17lands_count} cards ({coverage_pct:.1}%)\n\
             Archetypes Downloaded: {archetypes_found}\n\
             Cards with Scryfall Tags: {tag_status}\n\n"
        );

        if matched_count == 0 {
            stats_msg.push_str("\n\n⚠️ WARNING: 0 cards matched! Please launch Magic Arena to ensure the latest game files are downloaded, then try again.");
        }
        if total_cards < 50 {
            stats_msg.push_str("\n\n⚠️ WARNING: Very few MTGA cards were found! Please launch Magic Arena to ensure the latest game files are downloaded, then try again.");
        }

        if filename.is_empty() {
            return (false, "Dataset Validation Failed".to_string(), 0);
        }
        let has_color_ratings = self
            .combined_data
            .color_ratings
            .as_ref()
            .is_some_and(|r| !r.is_empty());
        if !has_color_ratings {
            let game_count = self
                .combined_data
                .meta
                .get("game_count")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            return if game_count == 0.0 {
                (
                    true,
                    format!(
                        "Local Cards Downloaded. 17Lands data not yet available for this set.\n\n{stats_msg}"
                    ),
                    temp_size,
                )
            } else {
                (
                    true,
                    format!(
                        "Cards Downloaded, but no color archetypes met your 'Min Games' threshold.\n\n{stats_msg}"
                    ),
                    temp_size,
                )
            };
        }
        (
            true,
            format!("Download Successful!\n\n{stats_msg}"),
            temp_size,
        )
    }

    /// Python `_assemble_deep_set`: combines the 17Lands data with the local
    /// Arena ids. Returns `(matched names, 17Lands card count)`.
    pub fn assemble_deep_set(&mut self, deep_ratings: &IndexMap<String, Card>) -> (usize, usize) {
        let mut card_ratings: IndexMap<String, Card> = IndexMap::new();
        let mut matched_names: HashSet<String> = HashSet::new();

        let matching_only = self
            .selected_sets
            .arena
            .iter()
            .any(|s| s == constants::SET_SELECTION_ALL);
        let target_set = self.selected_sets.set_code.to_uppercase();

        // Basic lands that Arena injects into packs from random old sets.
        const SAFELIST_NAMES: &[&str] = &[
            "Plains",
            "Island",
            "Swamp",
            "Mountain",
            "Forest",
            "Wastes",
            "Snow-Covered Plains",
            "Snow-Covered Island",
            "Snow-Covered Swamp",
            "Snow-Covered Mountain",
            "Snow-Covered Forest",
        ];

        for (arena_id, local_card) in self.card_dict.iter_mut() {
            let name = local_card.name_or_empty().replace("///", "//");
            let card_set = local_card.set.to_uppercase();

            if let Some(deep) = deep_ratings.get(&name) {
                matched_names.insert(name);
                // Inject the deep performance data into the card.
                local_card.deck_colors = deep.deck_colors.clone();
                local_card.image = deep.image.clone();
                card_ratings.insert(arena_id.clone(), local_card.clone());
            } else if !target_set.is_empty() && card_set.contains(&target_set) {
                // Day 1 fallback, or unrated cards of this set.
                initialize_card_data(local_card);
                card_ratings.insert(arena_id.clone(), local_card.clone());
            } else if SAFELIST_NAMES.contains(&name.as_str()) {
                // Basic lands always stay, so ids never show up in the UI.
                initialize_card_data(local_card);
                card_ratings.insert(arena_id.clone(), local_card.clone());
            } else if !matching_only {
                // A narrow Arena set (no "ALL" flag): include everything.
                initialize_card_data(local_card);
                card_ratings.insert(arena_id.clone(), local_card.clone());
            }
        }

        self.combined_data.card_ratings = Some(card_ratings);
        (matched_names.len(), deep_ratings.len())
    }

    /// Python `_download_expansion`: local Arena data, 17Lands ratings and the
    /// assembled set. Returns `(success, message, database size)`.
    pub fn download_expansion(&mut self, database_size: u64) -> (bool, String, u64) {
        self.update_progress(5.0, true);
        let (result, result_string, temp_size) = self.retrieve_local_arena_data(database_size);
        if !result {
            return (result, result_string, temp_size);
        }

        self.update_progress(10.0, true);
        self.update_status("Collecting 17Lands Data");

        let sets = self.selected_sets.seventeenlands.clone();
        let deck_colors = self.deck_colors.clone();
        if !self.retrieve_17lands_data(&sets, &deck_colors) {
            return (
                false,
                "Couldn't Collect 17Lands Data".to_string(),
                temp_size,
            );
        }

        let matching_only = self
            .selected_sets
            .arena
            .iter()
            .any(|s| s == constants::SET_SELECTION_ALL);
        if !matching_only {
            self.initialize_17lands_data();
        }

        self.update_status("Building Data Set File");
        self.assemble_set(matching_only);
        if let Some(cards) = &self.combined_data.card_ratings {
            check_set_data(cards, self.card_ratings.keys());
        }
        (result, result_string, temp_size)
    }

    /// The folders that may hold `Downloads/Raw` on this platform.
    fn local_database_folders(&self) -> Vec<PathBuf> {
        let downloads = constants::LOCAL_DOWNLOADS_DATA;
        match self.env.platform {
            Platform::MacOs => match &self.directory {
                None => vec![
                    self.env
                        .home
                        .join(constants::LOCAL_DATA_FOLDER_PATH_OSX)
                        .join(downloads),
                    self.env
                        .home
                        .join(constants::LOCAL_DATA_FOLDER_PATH_OSX_STEAM)
                        .join(downloads),
                ],
                Some(directory) => vec![directory.join(downloads)],
            },
            Platform::Linux => {
                let mut candidates: Vec<PathBuf> = Vec::new();
                // 1. A folder the user gave.
                if let Some(directory) = &self.directory {
                    candidates.push(directory.clone());
                }
                // 2. The default install folder.
                if let Some(default) = local_data_folder_path_linux(&self.env.home) {
                    candidates.push(default);
                }
                // 3. Every Steam library.
                for library in self.get_linux_steam_library_paths() {
                    let mtga_data = library
                        .join("steamapps")
                        .join("common")
                        .join("MTGA")
                        .join("MTGA_Data");
                    if mtga_data.exists() {
                        candidates.push(mtga_data);
                    }
                }
                let mut seen = HashSet::new();
                candidates.retain(|c| seen.insert(c.clone()));
                candidates.into_iter().map(|d| d.join(downloads)).collect()
            }
            // Skipped: the Windows drive and Program Files search.
            Platform::Windows => match &self.directory {
                Some(directory) => vec![directory.join(downloads)],
                None => Vec::new(),
            },
        }
    }

    /// Python `_retrieve_local_arena_data`: builds the card data from the
    /// newest Arena database (unless its size is `previous_database_size`, in
    /// which case the stored temp file is reused). Returns
    /// `(success, message, database size)`.
    pub fn retrieve_local_arena_data(
        &mut self,
        previous_database_size: u64,
    ) -> (bool, String, u64) {
        let result_string = NO_DATABASE_MESSAGE.to_string();
        let mut result = false;
        let mut database_size = 0;
        self.card_dict = IndexMap::new();
        self.update_status("Searching Local Files");

        let paths = self.local_database_folders();
        let arena_database_locations =
            search_local_files(&paths, &[constants::LOCAL_DATA_FILE_PREFIX_DATABASE]);

        'once: {
            let Some(newest) = arena_database_locations.first() else {
                log::error!("Can't Locate Local Files");
                break 'once;
            };
            let current_database_size = match fs::metadata(newest) {
                Ok(meta) => meta.len(),
                Err(error) => {
                    log::error!("{error}");
                    break 'once;
                }
            };

            if current_database_size != previous_database_size {
                log::info!(
                    "Local File Change Detected {current_database_size}, {previous_database_size}"
                );
                log::info!(
                    "Local Database Data: Searching File Path {}",
                    newest.display()
                );
                self.update_status("Retrieving Localization Data");
                let (ok, card_text, card_enumerators, mut raw_card_data) =
                    self.retrieve_local_database(newest);
                if !ok {
                    break 'once;
                }

                self.update_status("Building Temporary Card Data File");
                result =
                    self.assemble_stored_data(&card_text, &card_enumerators, &mut raw_card_data);
                if !result {
                    break 'once;
                }
            }

            self.update_status("Retrieving Temporary Card Data");
            let arena_sets = self.selected_sets.arena.clone();
            result = self.retrieve_stored_data(&arena_sets);
            database_size = current_database_size;
        }

        if !result {
            log::error!("{result_string}");
        }
        (result, result_string, database_size)
    }

    /// Python `_retrieve_local_cards`: the pertinent card data from the raw
    /// `Cards` rows. Reading stops at the first row that cannot be read.
    /// Returns `(at least one card was read, cards by set)`.
    pub fn retrieve_local_cards(&self, data: &[Row]) -> (bool, LocalCardData) {
        let mut result = false;
        let mut card_data = LocalCardData::new();
        for row in data {
            // All keys lowercase.
            let card: Row = row
                .iter()
                .map(|(k, v)| (k.to_lowercase(), v.clone()))
                .collect();
            match self.read_local_card(&card, &mut card_data) {
                Ok(read) => result |= read,
                Err(error) => {
                    log::error!("Card Read Error: {error}, {}", Value::Object(card));
                    break;
                }
            }
        }
        (result, card_data)
    }

    /// One iteration of `_retrieve_local_cards`. `Ok(true)` when the card was
    /// stored, `Ok(false)` when it is skipped (token, no title).
    fn read_local_card(&self, card: &Row, card_data: &mut LocalCardData) -> Result<bool, String> {
        let mut card_set = required(card, constants::LOCAL_CARDS_KEY_SET)?.clone();
        let digital_release = required(card, constants::LOCAL_CARDS_KEY_DIGITAL_RELEASE_SET)?;
        if truthy(digital_release) {
            let text = card_set.as_str().ok_or("TypeError: expected string")?;
            if DIGITAL_SET_RE.is_match(text) {
                card_set = digital_release.clone();
            }
        }
        let set_key = json_key(&card_set);
        card_data.entry(set_key.clone()).or_default();

        if truthy(required(card, constants::LOCAL_CARDS_KEY_TOKEN)?) {
            return Ok(false); // Skip tokens.
        }
        let title_id = required(card, constants::LOCAL_CARDS_KEY_TITLE_ID)?;
        if !truthy(title_id) {
            return Ok(false); // Skip cards without titles.
        }
        let title_id = title_id.as_i64().ok_or("title id is not an integer")?;
        let group_id = required(card, constants::LOCAL_CARDS_KEY_GROUP_ID)?
            .as_i64()
            .ok_or("group id is not an integer")?;

        let cost_value = required(card, constants::LOCAL_CARDS_KEY_CASTING_COST)?;
        let (mana_cost, cmc) = if truthy(cost_value) {
            let cost = cost_value
                .as_str()
                .ok_or("TypeError: mana cost is not text")?;
            decode_mana_cost(Some(cost))
        } else {
            (String::new(), 0)
        };

        let type_ids = match card.get(constants::LOCAL_CARDS_KEY_TYPES) {
            Some(value) if truthy(value) => parse_int_csv(&py_str(value))?,
            _ => Vec::new(),
        };
        let subtype_ids = match card.get("subtypes") {
            Some(value) if truthy(value) => parse_int_csv(&py_str(value))?,
            _ => Vec::new(),
        };
        let color_value = required(card, constants::LOCAL_CARDS_KEY_COLOR_ID)?;
        let color_ids = if truthy(color_value) {
            parse_int_csv(
                color_value
                    .as_str()
                    .ok_or("AttributeError: color identity is not text")?,
            )?
        } else {
            Vec::new()
        };

        let rarity_value = required(card, constants::LOCAL_CARDS_KEY_RARITY)?;
        let rarity = rarity_value
            .as_i64()
            .or_else(|| {
                rarity_value
                    .as_f64()
                    .filter(|f| f.fract() == 0.0)
                    .map(|f| f as i64)
            })
            .and_then(|key| i32::try_from(key).ok())
            .and_then(|key| constants::lookup(constants::CARD_RARITY_DICT, &key))
            .unwrap_or(constants::CARD_RARITY_COMMON);

        let optional_int = |key: &str| -> Result<Option<i64>, String> {
            match required(card, key)? {
                Value::Null => Ok(None),
                Value::Bool(b) => Ok(Some(i64::from(*b))),
                Value::Number(n) => n
                    .as_i64()
                    .or_else(|| n.as_f64().map(|f| f as i64))
                    .map(Some)
                    .ok_or_else(|| format!("{key} is not a number")),
                _ => Err(format!("{key} is not a number")),
            }
        };
        let primary = optional_int(constants::LOCAL_CARDS_KEY_PRIMARY)?;
        let linked_face_type = optional_int(constants::LOCAL_CARDS_KEY_LINKED_FACE_TYPE)?;

        card_data.entry(set_key.clone()).or_default().insert(
            group_id,
            LocalCard {
                name_ids: vec![title_id],
                type_ids,
                subtype_ids,
                color_ids,
                card: Card {
                    cmc: cmc as f64,
                    mana_cost,
                    isprimarycard: primary,
                    linkedfacetype: linked_face_type,
                    rarity: rarity.to_string(),
                    ..Card::default()
                },
            },
        );

        process_linked_faces(card, card_data, &set_key, group_id);
        Ok(true)
    }

    /// Python `_process_linked_faces`.
    pub fn process_linked_faces(
        &self,
        card: &Row,
        card_data: &mut LocalCardData,
        card_set: &str,
        group_id: i64,
    ) {
        process_linked_faces(card, card_data, card_set, group_id);
    }

    /// Python `_retrieve_local_database`: the localization, enumeration and
    /// card data of an Arena database. Returns
    /// `(success, card text, enumerators, cards)`.
    pub fn retrieve_local_database(
        &self,
        file_location: &Path,
    ) -> (bool, CardText, CardEnumerators, LocalCardData) {
        let mut result = false;
        let mut card_text = CardText::new();
        let mut card_enumerators = CardEnumerators::default();
        let mut card_data = LocalCardData::new();

        let outcome = (|| -> Result<(), rusqlite::Error> {
            let connection = Connection::open_with_flags(
                file_location,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;

            let rows = query_rows(&connection, constants::LOCAL_DATABASE_LOCALIZATION_QUERY)?;
            if rows.is_empty() {
                return Ok(());
            }
            let (ok, text) = self.retrieve_local_card_text(&rows);
            result = ok;
            card_text = text;
            if !result {
                return Ok(());
            }

            let rows = query_rows(&connection, constants::LOCAL_DATABASE_ENUMERATOR_QUERY)?;
            if rows.is_empty() {
                return Ok(());
            }
            let (ok, enumerators) = self.retrieve_local_card_enumerators(&rows);
            result = ok;
            card_enumerators = enumerators;
            if !result {
                return Ok(());
            }

            let rows = query_rows(&connection, constants::LOCAL_DATABASE_CARDS_QUERY)?;
            let (ok, cards) = self.retrieve_local_cards(&rows);
            result = ok;
            card_data = cards;
            Ok(())
        })();
        if let Err(error) = outcome {
            result = false;
            log::error!("{error}");
        }
        (result, card_text, card_enumerators, card_data)
    }

    /// Python `_retrieve_local_card_text`: `{loc id: text}`.
    pub fn retrieve_local_card_text(&self, data: &[Row]) -> (bool, CardText) {
        let mut card_text = CardText::new();
        for row in data {
            let id = row
                .get(constants::LOCAL_DATABASE_LOCALIZATION_COLUMN_ID)
                .and_then(Value::as_i64);
            let Some(id) = id else {
                log::error!(
                    "KeyError: '{}'",
                    constants::LOCAL_DATABASE_LOCALIZATION_COLUMN_ID
                );
                return (false, CardText::new());
            };
            let text = row
                .get(constants::LOCAL_DATABASE_LOCALIZATION_COLUMN_TEXT)
                .and_then(Value::as_str)
                .unwrap_or("");
            card_text.insert(id, text.to_string());
        }
        (true, card_text)
    }

    /// Python `_retrieve_local_card_enumerators`. Rows without an integer
    /// value or id cannot match anything and are skipped.
    pub fn retrieve_local_card_enumerators(&self, data: &[Row]) -> (bool, CardEnumerators) {
        let mut enumerators = CardEnumerators::default();
        for row in data {
            let column = |upper: &str, lower: &str| row.get(upper).or_else(|| row.get(lower));
            let col_type = column("Type", "type")
                .map(py_str)
                .unwrap_or_default()
                .to_lowercase();
            let value = column("Value", "value").and_then(Value::as_i64);
            let loc_id = column("LocId", "locid").and_then(Value::as_i64);
            let (Some(value), Some(loc_id)) = (value, loc_id) else {
                continue;
            };
            match col_type.as_str() {
                "cardtype" => {
                    enumerators.types.insert(value, loc_id);
                }
                "subtype" => {
                    enumerators.subtypes.insert(value, loc_id);
                }
                "color" => {
                    enumerators.colors.insert(value, loc_id);
                }
                _ => {}
            }
        }
        (true, enumerators)
    }

    /// Python `_assemble_stored_data`: maps the ids of every card to names and
    /// writes the temp card data file. `card_data` is updated in place.
    pub fn assemble_stored_data(
        &self,
        card_text: &CardText,
        card_enumerators: &CardEnumerators,
        card_data: &mut LocalCardData,
    ) -> bool {
        let mut result = false;
        for (card_set, cards) in card_data.iter_mut() {
            for (group_id, local) in cards.iter_mut() {
                match Self::map_local_card(local, card_text, card_enumerators) {
                    Ok(()) => result = true,
                    Err(error) => {
                        log::error!("Error mapping data for {card_set}/{group_id}: {error}");
                    }
                }
            }
        }

        if result {
            let stored: IndexMap<&String, IndexMap<String, &Card>> = card_data
                .iter()
                .map(|(card_set, cards)| {
                    (
                        card_set,
                        cards
                            .iter()
                            .map(|(id, local)| (id.to_string(), &local.card))
                            .collect(),
                    )
                })
                .collect();
            if let Err(error) = self.write_temp_card_data(&stored) {
                log::error!("{error}");
                return false;
            }
        }
        result
    }

    fn write_temp_card_data(
        &self,
        stored: &IndexMap<&String, IndexMap<String, &Card>>,
    ) -> std::io::Result<()> {
        let path = self.paths.temp_card_data_file();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut writer = BufWriter::new(fs::File::create(path)?);
        serde_json::to_writer(&mut writer, stored)?;
        writer.flush()
    }

    /// The per-card body of `_assemble_stored_data`.
    fn map_local_card(
        local: &mut LocalCard,
        card_text: &CardText,
        card_enumerators: &CardEnumerators,
    ) -> Result<(), String> {
        // 1. Names: the ids become one readable string.
        local.card.name = Some(
            local
                .name_ids
                .iter()
                .filter_map(|id| card_text.get(id).map(String::as_str))
                .collect::<Vec<_>>()
                .join(" // "),
        );

        // 2. Card types, without repeats, "Creature" first.
        let mut mapped_types: Vec<String> = Vec::new();
        for id in &local.type_ids {
            if let Some(text) = card_enumerators
                .types
                .get(id)
                .and_then(|loc_id| card_text.get(loc_id))
                && !mapped_types.contains(text)
            {
                mapped_types.push(text.clone());
            }
        }
        if let Some(index) = mapped_types
            .iter()
            .position(|t| t == constants::CARD_TYPE_CREATURE)
        {
            let creature = mapped_types.remove(index);
            mapped_types.insert(0, creature);
        }
        local.card.types = mapped_types;

        // 3. Subtypes (tribes like Ninja, Turtle, Human).
        let mut mapped_subs: Vec<String> = Vec::new();
        for id in &local.subtype_ids {
            if let Some(text) = card_enumerators
                .subtypes
                .get(id)
                .and_then(|loc_id| card_text.get(loc_id))
                && !mapped_subs.contains(text)
            {
                mapped_subs.push(text.clone());
            }
        }
        local.card.subtypes = mapped_subs;

        // 4. Colors.
        let mut colors = Vec::new();
        for id in &local.color_ids {
            let Some(text) = card_enumerators
                .colors
                .get(id)
                .and_then(|loc_id| card_text.get(loc_id))
            else {
                continue;
            };
            let symbol = constants::lookup(constants::CARD_COLORS_DICT, text.as_str())
                .ok_or_else(|| format!("KeyError: '{text}'"))?;
            colors.push(symbol.to_string());
        }
        local.card.colors = colors;
        Ok(())
    }

    /// Python `_retrieve_stored_data`: loads the cards of the selected sets
    /// from the temp card data file into `card_dict`.
    pub fn retrieve_stored_data(&mut self, set_list: &[String]) -> bool {
        self.card_dict = IndexMap::new();
        let loaded = (|| -> Result<IndexMap<String, IndexMap<String, Value>>, String> {
            let bytes = fs::read(self.paths.temp_card_data_file()).map_err(|e| e.to_string())?;
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())
        })();
        let json_data = match loaded {
            Ok(data) => data,
            Err(error) => {
                log::error!("{error}");
                return false;
            }
        };

        let mut take = |card_set: &str, cards: &IndexMap<String, Value>| {
            for (card_id, info) in cards {
                match serde_json::from_value::<Card>(info.clone()) {
                    Ok(mut card) => {
                        card.set = card_set.to_string();
                        self.card_dict.insert(card_id.clone(), card);
                    }
                    Err(error) => log::error!("Unreadable card {card_id}: {error}"),
                }
            }
        };
        if set_list.iter().any(|s| s == constants::SET_SELECTION_ALL) {
            for (card_set, cards) in &json_data {
                take(card_set, cards);
            }
        } else {
            for search_set in set_list {
                for (card_set, cards) in &json_data {
                    if card_set.contains(search_set.as_str()) {
                        take(card_set, cards);
                    }
                }
            }
        }
        !self.card_dict.is_empty()
    }

    /// Python `_initialize_17lands_data`: zeroed stats for cards without any.
    pub fn initialize_17lands_data(&mut self) {
        for card in self.card_dict.values_mut() {
            initialize_card_data(card);
        }
    }

    /// Python `retrieve_17lands_data`: downloads the card ratings of every
    /// deck filter for each set. True when the last request succeeded.
    pub fn retrieve_17lands_data(&mut self, sets: &[String], deck_colors: &[String]) -> bool {
        self.card_ratings = IndexMap::new();
        let mut result = false;
        for set_code in sets {
            for color in deck_colors {
                let mut retry = self.timing.attempt_max;
                result = false;
                while retry > 0 {
                    self.update_status(&format!("Collecting {color} 17Lands Data"));
                    match self.seventeenlands.download_card_ratings(
                        set_code,
                        color,
                        &self.draft,
                        &self.time_period,
                        &self.user_group,
                        &mut self.card_ratings,
                    ) {
                        Ok(()) => {
                            result = true;
                            break;
                        }
                        Err(error) => {
                            log::error!("{error}");
                            retry -= 1;
                            if retry > 0 {
                                let attempt_count = self.timing.attempt_max - retry;
                                self.update_status(&format!(
                                    "Collecting {color} 17Lands Data - Request Failed ({attempt_count}/{}) - Retry in {} seconds",
                                    self.timing.attempt_max,
                                    self.timing.backoff_delay.as_secs()
                                ));
                                thread::sleep(self.timing.backoff_delay);
                            }
                        }
                    }
                }

                if result {
                    let current_progress = 3.0 / sets.len() as f64;
                    self.update_progress(current_progress, true);
                } else {
                    break;
                }
                thread::sleep(self.timing.inter_delay);
            }
        }
        result
    }

    /// Python `_inject_community_tags`: adds the Scryfall tags to every card in
    /// the assembled set. Returns the tagger's error messages.
    pub fn inject_community_tags(
        &mut self,
        progress_callback: Option<crate::seventeenlands::ProgressCallback<'_>>,
    ) -> Vec<String> {
        let set_code = self
            .selected_sets
            .scryfall
            .first()
            .or_else(|| self.selected_sets.seventeenlands.first())
            .cloned()
            .unwrap_or_default();

        let (harvested_tags, errors) = self.tagger.harvest_set_tags(&set_code, progress_callback);

        if let Some(cards) = self.combined_data.card_ratings.as_mut() {
            for card in cards.values_mut() {
                card.tags = harvested_tags
                    .get(card.name_or_empty())
                    .cloned()
                    .unwrap_or_default();
            }
        }
        errors
    }

    /// Python `_assemble_set`: combines the 17Lands ratings with the card data.
    pub fn assemble_set(&mut self, matching_only: bool) {
        let mut card_ratings = IndexMap::new();
        let mut cards = std::mem::take(&mut self.card_dict);
        for (id, card) in cards.iter_mut() {
            if self.process_card_data(card) || !matching_only {
                card_ratings.insert(id.clone(), card.clone());
            }
        }
        self.card_dict = cards;
        self.combined_data.card_ratings = Some(card_ratings);
    }

    /// Python `retrieve_17lands_color_ratings`: the win rate of each color
    /// pair, with retries. Returns `(success, game count)`.
    pub fn retrieve_17lands_color_ratings(&mut self) -> (bool, i64) {
        let mut result = true;
        let mut game_count = 0;
        let mut retry = self.timing.attempt_max;
        let set_code = self
            .selected_sets
            .seventeenlands
            .first()
            .cloned()
            .unwrap_or_default();

        while retry > 0 {
            match self.seventeenlands.download_color_ratings(
                &set_code,
                &self.draft,
                &self.time_period,
                &self.user_group,
                f64::from(self.threshold),
                None,
            ) {
                Ok((ratings, games)) => {
                    self.combined_data.color_ratings = Some(ratings);
                    game_count = games;
                    self.set_game_count(game_count);
                    result = true;
                    break;
                }
                Err(error) => {
                    log::error!("Color Ratings Error: {error}");
                    result = false;
                    let text = error.to_string();

                    // Hard-blocked by 17Lands: do not hammer the server.
                    if text.contains("429") || text.contains("403") {
                        break;
                    }
                    // No data yet (day 1 of a set): carry on with the local
                    // cards so tier lists and tooltips still work.
                    if text.contains("404") || text.contains("400") {
                        self.combined_data.color_ratings = Some(IndexMap::new());
                        self.set_game_count(0);
                        result = true;
                        break;
                    }

                    retry -= 1;
                    if retry > 0 {
                        let attempt_count = self.timing.attempt_max - retry;
                        self.update_status(&format!(
                            "Retrying Color Ratings ({attempt_count}/{})...",
                            self.timing.attempt_max
                        ));
                        thread::sleep(self.timing.color_ratings_retry_delay);
                    }
                }
            }
        }

        if result {
            log::info!(
                "Color Ratings Downloaded Successfully. Game Count: {game_count}, Ratings Found: {}",
                self.combined_data
                    .color_ratings
                    .as_ref()
                    .map_or(0, |r| r.len())
            );
        } else {
            log::error!("Failed to download Color Ratings after multiple attempts.");
        }
        (result, game_count)
    }

    /// Python `_process_card_data`: links the 17Lands ratings to a card by
    /// name. False when the card has no ratings.
    pub fn process_card_data(&self, card: &mut Card) -> bool {
        let Some(name) = card.name.as_ref() else {
            log::error!("KeyError: 'name'");
            return false;
        };
        let card_name = name.replace("///", "//");
        let Some(ratings) = self.card_ratings.get(&card_name) else {
            return false;
        };

        card.image = ratings.image.clone();
        card.deck_colors = self
            .deck_colors
            .iter()
            .map(|color| {
                (
                    color.clone(),
                    DeckColorStats {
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
                    },
                )
            })
            .collect();
        for deck_color in &ratings.ratings {
            for (key, value) in deck_color {
                let Some(stats) = card.deck_colors.get_mut(key) else {
                    // Python: KeyError, logged; the card still counts as matched.
                    log::error!("KeyError: '{key}'");
                    return true;
                };
                stats.gihwr = Some(value.gihwr);
                stats.alsa = Some(value.alsa);
                stats.iwd = Some(value.iwd);
                stats.ngd = Some(value.ngd as f64);
                stats.ohwr = Some(value.ohwr);
                stats.gpwr = Some(value.gpwr);
            }
        }
        true
    }

    /// Python `export_card_data`: validates the dataset in a staged file, then
    /// replaces the saved copy atomically. Returns the file name, or `""` on
    /// any failure (the previous file is left alone).
    pub fn export_card_data(&mut self) -> String {
        match self.try_export_card_data() {
            Ok(name) => name,
            Err(error) => {
                log::error!("{error}");
                String::new()
            }
        }
    }

    fn try_export_card_data(&mut self) -> Result<String, String> {
        // The time_period preset is part of the stamp (without underscores, so
        // the name still has five segments), so presets downloaded on the same
        // day do not overwrite each other.
        let period_stamp: String = self.time_period.split('_').map(py_capitalize).collect();
        let e_clean = self.end_date.replace('-', "");
        let custom_stamp = format!("Custom-{period_stamp}-{e_clean}");

        let set_code = self
            .selected_sets
            .seventeenlands
            .first()
            .ok_or("IndexError: no 17Lands set code")?;
        let output_file = [
            clean_string(set_code, true),
            self.draft.clone(),
            self.user_group.clone(),
            custom_stamp,
            constants::SET_FILE_SUFFIX.to_string(),
        ]
        .join("_");
        let sets_folder = self.paths.sets_folder();
        let location = sets_folder.join(&output_file);

        if !ensure_finite(&self.combined_data) {
            return Err("Out of range float values are not JSON compliant".to_string());
        }

        let _ = fs::create_dir_all(&sets_folder);
        let mut staged = tempfile::Builder::new()
            .suffix(".tmp")
            .tempfile_in(&sets_folder)
            .map_err(|e| e.to_string())?;
        {
            let mut writer = BufWriter::new(staged.as_file_mut());
            serde_json::to_writer(&mut writer, &self.combined_data).map_err(|e| e.to_string())?;
            writer.flush().map_err(|e| e.to_string())?;
        }

        // Verify that the staged file is a valid dataset.
        let (integrity, _) = check_file_integrity(staged.path()).map_err(|e| e.to_string())?;
        if integrity != FileIntegrity::Valid {
            return Err("Dataset Validation Failed".to_string());
        }
        staged.persist(&location).map_err(|e| e.error.to_string())?;
        if let Some(invalidate) = self.invalidate_local_set_cache.as_mut() {
            invalidate();
        }
        Ok(output_file)
    }
}
