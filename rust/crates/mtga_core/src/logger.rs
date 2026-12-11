//! Port of `src/logger.py`: the `debug_log` logger that writes
//! `Debug/debug.log` and stdout.
//!
//! Built on the `log` facade with a small file logger written here, so no
//! extra crate is needed. Line format and file naming match Python:
//! - Every line is `<%m/%d/%Y %H:%M:%S> - LEVEL - message` in local time.
//! - ERROR lines are `<time> - ERROR - module.function - message`. Python reads
//!   `%(module)s` and `%(funcName)s` from the call stack. The `log` crate does not
//!   record the function name, so [`function_name!`] supplies it as the log
//!   target. Without that macro the function name is the module's last path
//!   segment.
//! - The file rotates every 24 hours, as `TimedRotatingFileHandler(when="D",
//!   interval=1, backupCount=7, utc=True)` does. Rotated files are named
//!   `debug.log.YYYY-MM-DD` with the UTC date of the day they cover.
//!
//! Deviations from Python:
//! - The logger name `debug_log` is kept as [`DEBUG_LOGGER_NAME`] for reference.
//!   The `log` crate has one global logger, so callers use the `log` macros
//!   directly.
//! - Python creates the folder and attaches handlers at import time. Here
//!   [`init`] does that when the app starts.
//! - Trace records are dropped, since Python has no trace level.
//! - Rotation errors do not drop the record. Python's `handleError` would.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, TimeZone};
use log::{Level, LevelFilter, Log, Metadata, Record, SetLoggerError};
use regex::Regex;
use thiserror::Error;

use crate::paths::Paths;

/// Python logger name (`create_logger()` returns it).
pub const DEBUG_LOGGER_NAME: &str = "debug_log";

/// Python `datefmt` of the line formatter.
pub const DATE_FORMAT: &str = "<%m/%d/%Y %H:%M:%S>";

/// Seconds between rotations (`when="D", interval=1`).
pub const ROTATION_INTERVAL_SECS: i64 = 24 * 60 * 60;

/// Rotated files kept besides the active one (`backupCount=7`).
pub const BACKUP_COUNT: usize = 7;

static ROTATED_SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}(\.[A-Za-z0-9_]+)?$").unwrap());

/// Returns the function name of the caller, for the ERROR line's `funcName`.
///
/// Use it as the log target, for example
/// `log::error!(target: crate::function_name!(), "...")`.
#[macro_export]
macro_rules! function_name {
    () => {{
        fn __function_name_probe() {}
        let full = ::std::any::type_name_of_val(&__function_name_probe);
        let trimmed = full.strip_suffix("::__function_name_probe").unwrap_or(full);
        trimmed.rsplit("::").next().unwrap_or(trimmed)
    }};
}

/// Python `logging` level name for a `log` level.
pub fn level_name(level: Level) -> &'static str {
    match level {
        Level::Error => "ERROR",
        Level::Warn => "WARNING",
        Level::Info => "INFO",
        Level::Debug | Level::Trace => "DEBUG",
    }
}

/// One log line, without the trailing newline. Python `CustomFormatter.format`.
pub fn format_line<Tz>(
    level: Level,
    module: &str,
    func_name: &str,
    message: &str,
    now: &DateTime<Tz>,
) -> String
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    let asctime = now.format(DATE_FORMAT);
    let levelname = level_name(level);
    if level == Level::Error {
        format!("{asctime} - {levelname} - {module}.{func_name} - {message}")
    } else {
        format!("{asctime} - {levelname} - {message}")
    }
}

/// The logger installed by [`init`]. `log::set_logger` needs a `'static`
/// reference, and the `log` crate's boxed variant is not enabled in this build.
static GLOBAL_LOGGER: OnceLock<DebugLogger> = OnceLock::new();

/// Installs the file-and-stdout logger as the global `log` logger.
///
/// Creates `Debug/` under the base folder if needed. Fails if this process
/// has already called it or another global logger is installed.
pub fn init(paths: &Paths) -> Result<(), InitError> {
    fs::create_dir_all(paths.debug_log_folder())?;
    let logger = DebugLogger::open(&paths.debug_log_file())?;
    if GLOBAL_LOGGER.set(logger).is_err() {
        return Err(InitError::AlreadyInitialized);
    }
    let installed = GLOBAL_LOGGER.get().ok_or(InitError::AlreadyInitialized)?;
    log::set_max_level(LevelFilter::Debug);
    log::set_logger(installed).map_err(InitError::Logger)?;
    Ok(())
}

/// Errors from [`init`].
#[derive(Debug, Error)]
pub enum InitError {
    /// The log folder or file could not be created.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// [`init`] was already called in this process.
    #[error("the debug logger is already initialized")]
    AlreadyInitialized,
    /// Another global logger is already installed.
    #[error("could not install the debug logger: {0}")]
    Logger(SetLoggerError),
}

/// File and stdout logger with Python's line format and daily rotation.
pub struct DebugLogger {
    state: Mutex<FileState>,
}

struct FileState {
    path: PathBuf,
    file: File,
    /// Unix seconds at which the file rotates next.
    rollover_at: i64,
}

impl DebugLogger {
    /// Opens (or creates) the log file in append mode.
    ///
    /// The first rotation is due one day after the file's modification
    /// time, or one day from now if the file is new (Python `__init__`).
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_at(path, now_secs())
    }

    fn open_at(path: &Path, now: i64) -> io::Result<Self> {
        let start = fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .map(system_time_secs)
            .unwrap_or(now);
        let file = open_append(path)?;
        Ok(Self {
            state: Mutex::new(FileState {
                path: path.to_path_buf(),
                file,
                rollover_at: start + ROTATION_INTERVAL_SECS,
            }),
        })
    }

    /// Writes one line to the file at time `now` (Unix seconds), rotating
    /// first if due.
    fn write_file_line(&self, line: &str, now: i64) -> io::Result<()> {
        let mut state = self.lock_state();
        if now >= state.rollover_at {
            // Rotation failures leave the old file in place; the next line retries.
            let _ = state.rollover(now);
        }
        writeln!(state.file, "{line}")
    }

    fn lock_state(&self) -> MutexGuard<'_, FileState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl FileState {
    /// Python `doRollover`: prune old backups, rename the active file to its
    /// date, reopen it and schedule the next rotation.
    fn rollover(&mut self, now: i64) -> io::Result<()> {
        let covered_day = self.rollover_at - ROTATION_INTERVAL_SECS;
        for old in files_to_delete(&self.path) {
            let _ = fs::remove_file(old);
        }
        let mut rotated = self.path.clone().into_os_string();
        rotated.push(".");
        rotated.push(utc_date(covered_day));
        let rotated = PathBuf::from(rotated);
        if rotated.exists() {
            let _ = fs::remove_file(&rotated);
        }
        if self.path.exists() {
            fs::rename(&self.path, &rotated)?;
        }
        self.file = open_append(&self.path)?;
        self.rollover_at = now + ROTATION_INTERVAL_SECS;
        Ok(())
    }
}

impl Log for DebugLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        // Python's logger is at DEBUG: every level except Trace.
        metadata.level() <= Level::Debug
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let module = last_segment(record.module_path().unwrap_or(""));
        let func_name = last_segment(record.target());
        let message = record.args().to_string();
        let line = format_line(record.level(), module, func_name, &message, &Local::now());
        let _ = self.write_file_line(&line, now_secs());
        let _ = writeln!(io::stdout().lock(), "{line}");
    }

    fn flush(&self) {
        let _ = self.lock_state().file.flush();
    }
}

/// Python `TimedRotatingFileHandler.getFilesToDelete`: backups beyond
/// `BACKUP_COUNT`, oldest first. Nothing is deleted until more than
/// `BACKUP_COUNT` backups exist.
fn files_to_delete(log_path: &Path) -> Vec<PathBuf> {
    let dir = log_path.parent().unwrap_or(Path::new("."));
    let Some(base) = log_path.file_name() else {
        return Vec::new();
    };
    let prefix = format!("{}.", base.to_string_lossy());
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            name.to_string_lossy()
                .strip_prefix(&prefix)
                .is_some_and(|suffix| ROTATED_SUFFIX_RE.is_match(suffix))
        })
        .map(|entry| entry.path())
        .collect();
    if found.len() < BACKUP_COUNT {
        return Vec::new();
    }
    found.sort();
    found.truncate(found.len() - BACKUP_COUNT);
    found
}

fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

fn last_segment(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// UTC `%Y-%m-%d` for Unix seconds.
fn utc_date(secs: i64) -> String {
    DateTime::from_timestamp(secs, 0)
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

fn now_secs() -> i64 {
    system_time_secs(SystemTime::now())
}

fn system_time_secs(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap()
    }

    /// Unix seconds for a UTC date and time.
    fn secs(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> i64 {
        at(y, mo, d, h, mi, s).timestamp()
    }

    #[test]
    fn logger_name_matches_python() {
        // Python test_create_logger: name "debug_log", level DEBUG.
        assert_eq!(DEBUG_LOGGER_NAME, "debug_log");
        let dir = tempfile::tempdir().unwrap();
        let logger =
            DebugLogger::open_at(&dir.path().join("debug.log"), secs(2026, 12, 11, 0, 0, 0))
                .unwrap();
        let meta = |level| Metadata::builder().level(level).build();
        assert!(logger.enabled(&meta(Level::Debug)));
        assert!(logger.enabled(&meta(Level::Error)));
        assert!(!logger.enabled(&meta(Level::Trace)));
    }

    #[test]
    fn custom_formatter_error_line_has_module_and_function() {
        // Python test_custom_formatter, ERROR branch.
        let line = format_line(
            Level::Error,
            "utils",
            "check_file",
            "msg",
            &at(2026, 12, 11, 10, 15, 3),
        );
        assert_eq!(
            line,
            "<12/11/2026 10:15:03> - ERROR - utils.check_file - msg"
        );
    }

    #[test]
    fn custom_formatter_info_line_has_no_module() {
        // Python test_custom_formatter, non-ERROR branch.
        let line = format_line(
            Level::Info,
            "utils",
            "f",
            "info msg",
            &at(2026, 12, 11, 10, 15, 3),
        );
        assert_eq!(line, "<12/11/2026 10:15:03> - INFO - info msg");
    }

    #[test]
    fn level_names_match_python() {
        assert_eq!(level_name(Level::Warn), "WARNING");
        assert_eq!(level_name(Level::Debug), "DEBUG");
        assert_eq!(level_name(Level::Trace), "DEBUG");
    }

    #[test]
    fn function_name_macro_gives_enclosing_function() {
        fn sample_fn() -> &'static str {
            crate::function_name!()
        }
        assert_eq!(sample_fn(), "sample_fn");
    }

    #[test]
    fn file_line_is_appended_and_rotates_after_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("debug.log");
        let t0 = secs(2026, 12, 10, 23, 0, 0);
        let logger = DebugLogger::open_at(&path, t0).unwrap();
        logger.write_file_line("first", t0).unwrap();
        // Still before the rollover time (t0 + 1 day).
        logger.write_file_line("second", t0 + 3600).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "first\nsecond\n");

        // Next day: the old file moves to debug.log.<UTC date it covered>.
        logger
            .write_file_line("third", t0 + ROTATION_INTERVAL_SECS)
            .unwrap();
        let rotated = dir.path().join("debug.log.2026-12-10");
        assert_eq!(fs::read_to_string(&rotated).unwrap(), "first\nsecond\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), "third\n");
    }

    #[test]
    fn rotation_prunes_backups_beyond_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("debug.log");
        // Eight old backups, one more than BACKUP_COUNT allows.
        for day in 1..=8 {
            fs::write(
                dir.path().join(format!("debug.log.2026-11-{day:02}")),
                "old",
            )
            .unwrap();
        }
        let t0 = secs(2026, 12, 10, 12, 0, 0);
        let logger = DebugLogger::open_at(&path, t0).unwrap();
        logger.write_file_line("x", t0).unwrap();
        logger
            .write_file_line("y", t0 + ROTATION_INTERVAL_SECS)
            .unwrap();

        // The oldest backup is pruned; the rest plus the new one remain.
        assert!(!dir.path().join("debug.log.2026-11-01").exists());
        assert!(dir.path().join("debug.log.2026-11-02").exists());
        assert!(dir.path().join("debug.log.2026-12-10").exists());
        let backups = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("debug.log."))
            .count();
        assert_eq!(backups, BACKUP_COUNT + 1);
    }

    #[test]
    fn utc_date_uses_utc_day() {
        assert_eq!(utc_date(secs(2026, 12, 11, 23, 59, 59)), "2026-12-11");
        assert_eq!(utc_date(secs(2026, 1, 1, 0, 0, 0)), "2026-01-01");
    }

    #[test]
    fn existing_file_sets_first_rollover_from_its_mtime() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("debug.log");
        fs::write(&path, "old\n").unwrap();
        let mtime = secs(2026, 12, 1, 0, 0, 0);
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(mtime as u64))
            .unwrap();
        drop(file);
        let logger = DebugLogger::open_at(&path, secs(2026, 12, 11, 0, 0, 0)).unwrap();
        let state = logger.lock_state();
        assert_eq!(state.rollover_at, mtime + ROTATION_INTERVAL_SECS);
    }
}
