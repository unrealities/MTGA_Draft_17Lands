//! Port of `src/configuration.py`: the `config.json` model and its read, write
//! and reset helpers.
//!
//! The file keeps the Python app's layout, so a config written by either app
//! loads in the other. Keys keep their order, unknown keys are dropped on write
//! (pydantic's default `extra="ignore"`), and a removed key from an old version
//! (`features.hotkey_enabled`) is ignored.
//!
//! Deviations from Python:
//! - Paths are parameters. [`get_config_path`] takes the platform's base
//!   directory (see `paths`), and the module-level choice between the dev
//!   `config.json` and the user one, plus the create-on-import reset, belong to
//!   the caller.
//! - Validation is strict. Pydantic coerces some input (`"270"` to `270`,
//!   `23.0` to `23`); serde accepts only the declared JSON type. A file with a
//!   wrong type falls back to the defaults, as Python's `ValidationError` does,
//!   but a value pydantic would have coerced is rejected here.
//! - serde reads a JSON array as a struct, so a nested `"settings": []` gives
//!   default settings where pydantic rejects the file. The top level must be an
//!   object (checked), but nested objects are not.
//! - [`Settings`] string fields that are not an allowed choice fall back to
//!   their default while deserializing, like the Python `field_validator`s.
//!   Python does not validate on assignment, and neither does Rust.
//! - [`write_configuration`] logs its error and returns `false`. Python also
//!   shows a Tk message box; the UI caller does that.
//! - [`CONFIG_LOCK`] is a reentrant lock built on `Mutex` and `Condvar`,
//!   because `std::sync::ReentrantLock` is not stable yet. `download.py` takes
//!   the lock and then calls `write_configuration` inside it, so the writer has
//!   to re-enter.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use crate::constants;

/// Python: `CONFIG_LOCK = threading.RLock()`. Held by writers of the config and
/// by code that changes shared lists in it.
pub static CONFIG_LOCK: ConfigLock = ConfigLock::new();

/// A reentrant lock: the thread that holds it can take it again (Python:
/// `threading.RLock`). Other threads wait until every guard is dropped.
#[derive(Debug, Default)]
pub struct ConfigLock {
    state: Mutex<LockState>,
    released: Condvar,
}

#[derive(Debug, Default)]
struct LockState {
    owner: Option<ThreadId>,
    depth: usize,
}

/// Holds a [`ConfigLock`] until dropped.
#[derive(Debug)]
pub struct ConfigLockGuard<'a> {
    lock: &'a ConfigLock,
}

impl ConfigLock {
    /// An unlocked lock; usable in a `static`.
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(LockState {
                owner: None,
                depth: 0,
            }),
            released: Condvar::new(),
        }
    }

    /// Blocks until this thread holds the lock. Calling it again on the same
    /// thread succeeds at once.
    pub fn lock(&self) -> ConfigLockGuard<'_> {
        let me = thread::current().id();
        let mut state = lock_state(&self.state);
        while state.owner.is_some_and(|owner| owner != me) {
            state = self
                .released
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.owner = Some(me);
        state.depth += 1;
        ConfigLockGuard { lock: self }
    }

    fn unlock(&self) {
        let mut state = lock_state(&self.state);
        state.depth -= 1;
        if state.depth == 0 {
            state.owner = None;
            self.released.notify_one();
        }
    }
}

fn lock_state(state: &Mutex<LockState>) -> MutexGuard<'_, LockState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for ConfigLockGuard<'_> {
    fn drop(&mut self) {
        self.lock.unlock();
    }
}

/// Python: `DeckType`. One deck archetype's land and card targets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeckType {
    /// Python: `list` with no item type. Kept as JSON values so unusual data
    /// round-trips unchanged.
    pub distribution: Vec<Value>,
    pub maximum_card_count: i64,
    pub recommended_creature_count: i64,
    pub cmc_average: f64,
}

impl Default for DeckType {
    fn default() -> Self {
        Self {
            distribution: vec![json!(0); 7],
            maximum_card_count: 0,
            recommended_creature_count: 0,
            cmc_average: 0.0,
        }
    }
}

/// Python: `Settings`. UI settings, feature toggles and paths.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub table_width: i64,
    pub overlay_geometry: String,

    pub main_window_geometry: String,
    pub paned_window_sash: i64,
    pub dashboard_sash: i64,

    pub collapsible_states: IndexMap<String, bool>,

    pub column_configs: IndexMap<String, Vec<String>>,

    pub table_sort_states: IndexMap<String, Map<String, Value>>,
    pub column_display_orders: IndexMap<String, Vec<String>>,
    #[serde(deserialize_with = "validate_deck_filter")]
    pub deck_filter: String,
    #[serde(deserialize_with = "validate_filter_format")]
    pub filter_format: String,
    #[serde(deserialize_with = "validate_result_format")]
    pub result_format: String,
    #[serde(deserialize_with = "validate_ui_size")]
    pub ui_size: String,
    pub theme: String,
    /// Python comment: aqua, vista, clam, etc.
    pub theme_base: String,
    /// Python comment: Forest, Island, etc.
    pub theme_palette: String,
    /// Path to the user's `.tcl` theme file.
    pub theme_custom_path: String,

    // Core feature toggles
    pub always_on_top: bool,
    pub card_colors_enabled: bool,
    pub draft_log_enabled: bool,
    pub update_notifications_enabled: bool,
    pub missing_notifications_enabled: bool,
    pub auto_sync_datasets: bool,
    pub show_splash_screen: bool,
    pub advisor_enabled: bool,

    // System paths
    pub arena_log_location: String,
    /// True when the user set `arena_log_location` by hand. A pinned location
    /// outranks auto-discovery and is never overwritten by it.
    pub arena_log_pinned: bool,
    pub database_location: String,

    /// The app version of the last successful launch, for one-time migrations
    /// on upgrade.
    pub last_run_version: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            table_width: 270,
            overlay_geometry: "300x600+50+50".to_owned(),
            main_window_geometry: "600x1080".to_owned(),
            paned_window_sash: 500,
            dashboard_sash: 800,
            collapsible_states: IndexMap::new(),
            column_configs: default_column_configs(),
            table_sort_states: IndexMap::new(),
            column_display_orders: IndexMap::new(),
            deck_filter: constants::DECK_FILTER_DEFAULT.to_owned(),
            filter_format: constants::DECK_FILTER_FORMAT_COLORS.to_owned(),
            result_format: constants::RESULT_FORMAT_WIN_RATE.to_owned(),
            ui_size: constants::UI_SIZE_DEFAULT.to_owned(),
            theme: "Dark".to_owned(),
            theme_base: "clam".to_owned(),
            theme_palette: "Neutral".to_owned(),
            theme_custom_path: String::new(),
            always_on_top: false,
            card_colors_enabled: false,
            draft_log_enabled: true,
            update_notifications_enabled: true,
            missing_notifications_enabled: true,
            auto_sync_datasets: true,
            show_splash_screen: true,
            advisor_enabled: true,
            arena_log_location: String::new(),
            arena_log_pinned: false,
            database_location: String::new(),
            last_run_version: String::new(),
        }
    }
}

fn default_column_configs() -> IndexMap<String, Vec<String>> {
    let columns = [
        ("pack_table", vec!["name", "value", "gihwr"]),
        ("missing_table", vec!["name", "alsa"]),
        ("taken_table", vec!["name", "count", "gihwr"]),
        ("compare_table", vec!["name", "gihwr", "iwd"]),
        ("overlay_table", vec!["name", "value", "gihwr"]),
        ("overlay_pool_table", vec!["name", "count", "gihwr"]),
    ];
    columns
        .into_iter()
        .map(|(table, names)| {
            (
                table.to_owned(),
                names.into_iter().map(str::to_owned).collect(),
            )
        })
        .collect()
}

/// Reads a string and keeps it when `is_allowed` accepts it, else `default`.
fn keep_allowed<'de, D, F>(
    deserializer: D,
    default: &str,
    is_allowed: F,
) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
    F: FnOnce(&str) -> bool,
{
    let value = String::deserialize(deserializer)?;
    Ok(if is_allowed(&value) {
        value
    } else {
        default.to_owned()
    })
}

/// Python: `Settings.validate_deck_filter` (allowed: `constants.DECK_FILTERS`).
fn validate_deck_filter<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    keep_allowed(deserializer, constants::DECK_FILTER_DEFAULT, |value| {
        value == constants::FILTER_OPTION_AUTO || constants::DECK_COLORS.contains(&value)
    })
}

/// Python: `Settings.validate_filter_format`.
fn validate_filter_format<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    keep_allowed(
        deserializer,
        constants::DECK_FILTER_FORMAT_COLORS,
        |value| constants::DECK_FILTER_FORMAT_LIST.contains(&value),
    )
}

/// Python: `Settings.validate_result_format`.
fn validate_result_format<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    keep_allowed(deserializer, constants::RESULT_FORMAT_WIN_RATE, |value| {
        constants::RESULT_FORMAT_LIST.contains(&value)
    })
}

/// Python: `Settings.validate_ui_size` (allowed: the keys of `UI_SIZE_DICT`).
fn validate_ui_size<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    keep_allowed(deserializer, constants::UI_SIZE_DEFAULT, |value| {
        constants::UI_SIZE_DICT
            .iter()
            .any(|(size, _)| *size == value)
    })
}

/// Python: `CardLogic`. Deck-building targets and the card-scoring weights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardLogic {
    pub minimum_creatures: i64,
    pub minimum_noncreatures: i64,
    pub ratings_threshold: i64,
    pub alsa_weight: f64,
    pub iwd_weight: f64,
    pub deck_mid: DeckType,
    pub deck_aggro: DeckType,
    pub deck_control: DeckType,
}

impl Default for CardLogic {
    fn default() -> Self {
        Self {
            minimum_creatures: 9,
            minimum_noncreatures: 6,
            ratings_threshold: 500,
            alsa_weight: 0.0,
            iwd_weight: 0.0,
            deck_mid: DeckType {
                distribution: [0, 0, 4, 3, 2, 1, 0].map(|n| json!(n)).to_vec(),
                maximum_card_count: 23,
                recommended_creature_count: 15,
                cmc_average: 3.04,
            },
            deck_aggro: DeckType {
                distribution: [0, 2, 5, 3, 0, 0, 0].map(|n| json!(n)).to_vec(),
                maximum_card_count: 24,
                recommended_creature_count: 17,
                cmc_average: 2.40,
            },
            deck_control: DeckType {
                distribution: [0, 0, 3, 2, 2, 1, 0].map(|n| json!(n)).to_vec(),
                maximum_card_count: 22,
                recommended_creature_count: 10,
                cmc_average: 3.68,
            },
        }
    }
}

/// Python: `Features`. Overlay options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Features {
    pub override_scale_factor: f64,
    pub images_enabled: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self {
            override_scale_factor: 0.0,
            images_enabled: true,
        }
    }
}

/// Python: `CardData`. State of the local dataset cache.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardData {
    pub database_size: i64,
    pub latest_dataset: String,
    /// Filenames the user deleted. Kept apart from the dataset cache.
    pub excluded_datasets: Vec<String>,
    pub last_check: f64,
    pub last_auto_check: f64,
}

impl Default for CardData {
    fn default() -> Self {
        Self {
            database_size: 0,
            latest_dataset: String::new(),
            excluded_datasets: Vec::new(),
            last_check: 0.0,
            last_auto_check: 0.0,
        }
    }
}

/// Python: `Configuration`. Everything stored in `config.json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Configuration {
    pub settings: Settings,
    pub card_logic: CardLogic,
    pub features: Features,
    pub card_data: CardData,
}

/// Python: `get_config_path()` for the given platform base directory
/// (`~/.config` on Linux, `~/Library/Application Support` on macOS, `%APPDATA%`
/// on Windows). Creates `<base>/MTGA_Draft_Tool` when it is missing and returns
/// `<base>/MTGA_Draft_Tool/config.json`. A failed `mkdir` is ignored, as in
/// Python.
pub fn get_config_path(base_path: &Path) -> PathBuf {
    let config_dir = base_path.join("MTGA_Draft_Tool");
    if !config_dir.exists() {
        let _ = fs::create_dir_all(&config_dir);
    }
    config_dir.join("config.json")
}

/// Pretty-prints with four-space indent, like `json.dump(indent=4)` and
/// pydantic's `model_dump_json(indent=4)`. Non-ASCII text stays as UTF-8.
pub(crate) fn to_pretty_json<T: Serialize + ?Sized>(value: &T) -> serde_json::Result<String> {
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut buf, formatter);
    value.serialize(&mut serializer)?;
    Ok(String::from_utf8(buf).expect("serde_json writes valid UTF-8"))
}

/// Python: `read_configuration`. Returns the configuration and whether the file
/// was read. Any problem gives the defaults and `false`: a missing file, an
/// empty or invalid file, or a value of the wrong type.
pub fn read_configuration(file_location: &Path) -> (Configuration, bool) {
    let content = match fs::read(file_location) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) => {
            if error.kind() == io::ErrorKind::NotFound {
                log::warn!(
                    "Using default config. Could not read {}: {error}",
                    file_location.display()
                );
            } else {
                log::error!("Unexpected error loading config: {error}");
            }
            return (Configuration::default(), false);
        }
    };

    if content.trim().is_empty() {
        log::warn!(
            "Using default config. Could not read {}: File is empty",
            file_location.display()
        );
        return (Configuration::default(), false);
    }

    match parse_configuration(&content) {
        Ok(config) => (config, true),
        Err(error) if error.is_data() => {
            log::error!("Unexpected error loading config: {error}");
            (Configuration::default(), false)
        }
        Err(error) => {
            log::warn!(
                "Using default config. Could not read {}: {error}",
                file_location.display()
            );
            (Configuration::default(), false)
        }
    }
}

/// Parses the file text. The top level must be a JSON object: serde would
/// otherwise read `[]` as an all-default config, where pydantic rejects it.
fn parse_configuration(content: &str) -> Result<Configuration, serde_json::Error> {
    let value: Value = serde_json::from_str(content)?;
    if !value.is_object() {
        return Err(serde::de::Error::custom("expected a JSON object"));
    }
    serde_json::from_value(value)
}

/// Python: `write_configuration`. Writes to a temp file in the same folder and
/// renames it over `file_location`, so a failed write never leaves a truncated
/// config. The folder is created if needed. Holds [`CONFIG_LOCK`]. Returns
/// `false` and logs the error on failure.
pub fn write_configuration(config_object: &Configuration, file_location: &Path) -> bool {
    let _guard = CONFIG_LOCK.lock();
    match write_atomic(config_object, file_location) {
        Ok(()) => true,
        Err(error) => {
            log::error!("Config write error: {error}");
            false
        }
    }
}

fn write_atomic(config_object: &Configuration, file_location: &Path) -> io::Result<()> {
    let dir = file_location
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;

    let json = to_pretty_json(config_object).map_err(io::Error::other)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(json.as_bytes())?;
    tmp.persist(file_location).map_err(|error| error.error)?;
    Ok(())
}

/// Python: `reset_configuration`. Overwrites `file_location` with the default
/// configuration (not atomic, as in Python). Returns `false` and logs the error
/// on failure.
pub fn reset_configuration(file_location: &Path) -> bool {
    let result = to_pretty_json(&Configuration::default())
        .map_err(io::Error::other)
        .and_then(|json| fs::write(file_location, json));
    match result {
        Ok(()) => true,
        Err(error) => {
            log::error!("{error}");
            false
        }
    }
}
