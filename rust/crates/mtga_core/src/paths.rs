//! Port of `get_base_dir` and `get_resource_dir` from `src/constants.py`, plus
//! the folders that `constants.py` builds from `BASE_DIR` and `RESOURCE_DIR`.
//!
//! Differences from Python:
//! - Python picks the data folder at import time, based on `sys.frozen`. The
//!   Rust app is never frozen, so it always uses the frozen-app location:
//!   `~/.config/MTGA_Draft_Tool` on Linux and
//!   `~/Library/Application Support/MTGA_Draft_Tool` on macOS.
//! - `MTGA_DRAFT_TOOL_DIR` overrides the data folder, so tests and smoke runs
//!   never touch the real one. An empty value counts as unset.
//! - Nothing is computed at import time. Callers build a [`Paths`] with
//!   [`Paths::from_env`] or [`Paths::new`] and pass it along.
//! - [`get_base_dir`] creates the folder when it is missing, best effort, as
//!   Python does. Nothing else creates folders here.
//! - Windows is not a target. Its branch (the executable's folder, as Python's
//!   frozen Windows branch uses) is kept as the fallback for any OS that is not
//!   Linux or macOS, but it is not tested.
//! - [`get_resource_dir`] returns the current directory, which is Python's
//!   non-frozen branch. The frozen `_MEIPASS` branch does not apply.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// Environment variable that overrides the data folder.
pub const BASE_DIR_ENV: &str = "MTGA_DRAFT_TOOL_DIR";

/// Name of the data folder inside the platform's config location.
pub const APP_DIR_NAME: &str = "MTGA_Draft_Tool";

/// The data and resource folders, as `constants.py` has them as globals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Python `BASE_DIR`: user data (`Logs`, `Sets`, `Temp`, `Debug`).
    pub base_dir: PathBuf,
    /// Python `RESOURCE_DIR`: bundled resources.
    pub resource_dir: PathBuf,
}

impl Paths {
    /// Builds the paths from explicit folders.
    pub fn new(base_dir: impl Into<PathBuf>, resource_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: base_dir.into(),
            resource_dir: resource_dir.into(),
        }
    }

    /// Builds the paths for this process: [`get_base_dir`] and
    /// [`get_resource_dir`].
    pub fn from_env() -> Self {
        Self {
            base_dir: get_base_dir(),
            resource_dir: get_resource_dir(),
        }
    }

    /// Python `DRAFT_LOG_FOLDER`: `BASE_DIR/Logs`.
    pub fn draft_log_folder(&self) -> PathBuf {
        self.base_dir.join("Logs")
    }

    /// Python `DEBUG_LOG_FOLDER` (logger module): `BASE_DIR/Debug`.
    pub fn debug_log_folder(&self) -> PathBuf {
        self.base_dir.join("Debug")
    }

    /// Python `DEBUG_LOG_FILE`: `BASE_DIR/Debug/debug.log`.
    pub fn debug_log_file(&self) -> PathBuf {
        self.debug_log_folder().join("debug.log")
    }

    /// Python `SETS_FOLDER`: `BASE_DIR/Sets`.
    pub fn sets_folder(&self) -> PathBuf {
        self.base_dir.join("Sets")
    }

    /// `SETS_FOLDER/local_manifest.json`, read by `utils.read_local_manifest`.
    pub fn local_manifest_file(&self) -> PathBuf {
        self.sets_folder().join("local_manifest.json")
    }

    /// Python `TEMP_FOLDER`: `BASE_DIR/Temp`.
    pub fn temp_folder(&self) -> PathBuf {
        self.base_dir.join("Temp")
    }

    /// Python `TEMP_LOCALIZATION_FILE`: `TEMP_FOLDER/temp_localization.json`.
    pub fn temp_localization_file(&self) -> PathBuf {
        self.temp_folder().join("temp_localization.json")
    }

    /// Python `TEMP_CARD_DATA_FILE`: `TEMP_FOLDER/temp_card_data.json`.
    pub fn temp_card_data_file(&self) -> PathBuf {
        self.temp_folder().join("temp_card_data.json")
    }

    /// `TEMP_FOLDER/dataset_index.json`, the persisted per-file dataset index
    /// (`utils._index_path`).
    pub fn dataset_index_file(&self) -> PathBuf {
        self.temp_folder().join("dataset_index.json")
    }

    /// `TEMP_FOLDER/RawCache`, the 17Lands response cache (`utils.purge_raw_cache`).
    pub fn raw_cache_folder(&self) -> PathBuf {
        self.temp_folder().join("RawCache")
    }
}

/// Python `get_base_dir()` for this process.
///
/// Uses `MTGA_DRAFT_TOOL_DIR` when set, otherwise the platform's frozen-app
/// folder. Creates the folder if it is missing; failures are ignored, as in
/// Python.
pub fn get_base_dir() -> PathBuf {
    let override_dir = std::env::var_os(BASE_DIR_ENV);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let home = dirs::home_dir();
    let path = base_dir_for(
        std::env::consts::OS,
        home.as_deref(),
        &exe_dir,
        override_dir.as_deref(),
    );
    let _ = fs::create_dir_all(&path);
    path
}

/// Python `get_resource_dir()` for this process: the current directory.
pub fn get_resource_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// The base-dir decision without reading the environment, so tests can
/// check every platform.
///
/// `os` is `std::env::consts::OS`. A missing home directory falls back to `.`
/// (Python would leave a literal `~`).
pub fn base_dir_for(
    os: &str,
    home: Option<&Path>,
    exe_dir: &Path,
    override_dir: Option<&OsStr>,
) -> PathBuf {
    if let Some(dir) = override_dir.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = home.unwrap_or_else(|| Path::new("."));
    match os {
        "macos" => home
            .join("Library")
            .join("Application Support")
            .join(APP_DIR_NAME),
        "linux" => home.join(".config").join(APP_DIR_NAME),
        _ => exe_dir.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_default_is_config_folder() {
        let got = base_dir_for("linux", Some(Path::new("/home/u")), Path::new("/x"), None);
        assert_eq!(got, PathBuf::from("/home/u/.config/MTGA_Draft_Tool"));
    }

    #[test]
    fn macos_default_is_application_support() {
        let got = base_dir_for("macos", Some(Path::new("/Users/u")), Path::new("/x"), None);
        assert_eq!(
            got,
            PathBuf::from("/Users/u/Library/Application Support/MTGA_Draft_Tool")
        );
    }

    #[test]
    fn override_wins_on_every_platform() {
        let dir = OsStr::new("/tmp/scratch");
        for os in ["linux", "macos", "windows"] {
            let got = base_dir_for(os, Some(Path::new("/home/u")), Path::new("/x"), Some(dir));
            assert_eq!(got, PathBuf::from("/tmp/scratch"), "os={os}");
        }
    }

    #[test]
    fn empty_override_is_ignored() {
        let got = base_dir_for(
            "linux",
            Some(Path::new("/home/u")),
            Path::new("/x"),
            Some(OsStr::new("")),
        );
        assert_eq!(got, PathBuf::from("/home/u/.config/MTGA_Draft_Tool"));
    }

    #[test]
    fn other_platforms_use_executable_folder() {
        // Python's frozen branch for Windows (not a target) and anything else.
        for os in ["windows", "freebsd"] {
            let got = base_dir_for(os, Some(Path::new("/home/u")), Path::new("/apps/bin"), None);
            assert_eq!(got, PathBuf::from("/apps/bin"), "os={os}");
        }
    }

    #[test]
    fn missing_home_falls_back_to_dot() {
        let got = base_dir_for("linux", None, Path::new("/x"), None);
        assert_eq!(got, PathBuf::from("./.config/MTGA_Draft_Tool"));
    }

    #[test]
    fn folder_accessors_match_python_names() {
        let p = Paths::new("/data", "/res");
        assert_eq!(p.draft_log_folder(), PathBuf::from("/data/Logs"));
        assert_eq!(p.debug_log_folder(), PathBuf::from("/data/Debug"));
        assert_eq!(p.debug_log_file(), PathBuf::from("/data/Debug/debug.log"));
        assert_eq!(p.sets_folder(), PathBuf::from("/data/Sets"));
        assert_eq!(
            p.local_manifest_file(),
            PathBuf::from("/data/Sets/local_manifest.json")
        );
        assert_eq!(p.temp_folder(), PathBuf::from("/data/Temp"));
        assert_eq!(
            p.temp_localization_file(),
            PathBuf::from("/data/Temp/temp_localization.json")
        );
        assert_eq!(
            p.temp_card_data_file(),
            PathBuf::from("/data/Temp/temp_card_data.json")
        );
        assert_eq!(
            p.dataset_index_file(),
            PathBuf::from("/data/Temp/dataset_index.json")
        );
        assert_eq!(p.raw_cache_folder(), PathBuf::from("/data/Temp/RawCache"));
        assert_eq!(p.resource_dir, PathBuf::from("/res"));
    }

    #[test]
    fn resource_dir_is_current_dir() {
        assert_eq!(
            get_resource_dir(),
            std::env::current_dir().expect("cwd should be readable")
        );
    }
}
