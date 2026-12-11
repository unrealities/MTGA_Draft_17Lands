//! Port of `src/app_update.py`: looks up the latest release and reads its
//! version and download link.
//!
//! The update source is still upstream's repository ([`UPDATE_LATEST_URL`]).
//! Our fork (`BlaiseBaptist/MTGA_Draft_17Lands`) does not publish releases yet.
//! Once it does, point this constant at the fork. The version comparison that
//! Python does in `src/ui/app_controller.py` is [`is_newer_version`] here.
//! Windows is not a target, so no Windows asset handling is needed.
//!
//! The HTTP call sits behind [`ReleaseFetcher`]. [`UreqReleaseFetcher`] is the
//! real one; tests pass a fake so nothing touches the network.
//!
//! Deviations from Python:
//! - The URL is fetched with ureq's TLS roots, not certifi's bundle.
//! - Python sets `file_location` from any value at the download-URL path, even a
//!   number. Here a non-string URL is treated as a parse error and leaves
//!   `file_location` unchanged.
//! - The legacy filename fallback matches Python's `\d` (Unicode digits), but
//!   [`parse_legacy_version`] parses with Rust's `f64` parser, which rejects
//!   non-ASCII digits. Python's `float()` accepts them, so such a file gives an
//!   empty version here.
//! - [`is_newer_version`] ignores surrounding whitespace, as Python's `float()`
//!   does, but not underscores or other Python-only spellings.
//! - Like Python, versions compare as floats, so `"4.10"` reads as 4.1 and
//!   counts as older than `"4.9"`. Kept for parity.

use std::num::ParseFloatError;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;

use crate::constants::APPLICATION_VERSION;

/// Python: `UPDATE_LATEST_URL`. Upstream's latest release, not the fork's.
pub const UPDATE_LATEST_URL: &str =
    "https://api.github.com/repos/unrealities/MTGA_Draft_17Lands/releases/latest";

/// Python: the `timeout=3` on `urlopen`.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);

/// Python: `\d+\.\d+` on the release tag.
static TAG_VERSION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+\.\d+)").expect("static regex"));

/// Python: `\d+` on the legacy asset filename.
static DIGITS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").expect("static regex"));

/// A failed release request, with the transport's message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FetchError(pub String);

/// Gets the parsed JSON of a release. Tests use a fake; the app uses
/// [`UreqReleaseFetcher`].
pub trait ReleaseFetcher {
    fn fetch_release(&self, url: &str) -> Result<Value, FetchError>;
}

/// The real fetcher: a GET with [`REQUEST_TIMEOUT`], failing on HTTP errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UreqReleaseFetcher {
    pub timeout: Duration,
}

impl Default for UreqReleaseFetcher {
    fn default() -> Self {
        Self {
            timeout: REQUEST_TIMEOUT,
        }
    }
}

impl ReleaseFetcher for UreqReleaseFetcher {
    fn fetch_release(&self, url: &str) -> Result<Value, FetchError> {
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

/// Why a release could not be read. Logged, never returned to callers.
#[derive(Debug, thiserror::Error)]
enum ReleaseError {
    #[error("missing or invalid assets[0]: {0}")]
    Asset(&'static str),
    #[error("tag_name must be a string")]
    TagType,
    #[error("invalid legacy version code: {0}")]
    LegacyCode(#[from] ParseFloatError),
}

/// Python: `AppUpdate`. Holds the last version and download link found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppUpdate {
    /// The release version, or `""` when none was found.
    pub version: String,
    /// The first asset's download URL, or `""` when none was found.
    pub file_location: String,
}

impl AppUpdate {
    /// Python: `AppUpdate()`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Python: `retrieve_latest` default of `retrieve_file_version()`, using the
    /// real fetcher and [`UPDATE_LATEST_URL`].
    pub fn retrieve_latest_file_version(&mut self) -> (String, String) {
        self.retrieve_file_version(UPDATE_LATEST_URL)
    }

    /// Python: `retrieve_file_version(search_location)` with the real fetcher.
    pub fn retrieve_file_version(&mut self, search_location: &str) -> (String, String) {
        self.retrieve_file_version_with(search_location, &UreqReleaseFetcher::default())
    }

    /// Python: `retrieve_file_version(search_location)` with the fetcher
    /// supplied. Returns `(version, file_location)`, both `""` on a failed
    /// request.
    pub fn retrieve_file_version_with<F: ReleaseFetcher + ?Sized>(
        &mut self,
        search_location: &str,
        fetcher: &F,
    ) -> (String, String) {
        self.version.clear();
        self.file_location.clear();
        match fetcher.fetch_release(search_location) {
            Ok(release) => self.process_file_version(&release),
            Err(error) => log::error!("AppUpdate network error: {error}"),
        }
        (self.version.clone(), self.file_location.clone())
    }

    /// Python: `__process_file_version(release)`. Reads the first asset's
    /// download link, then the version from the tag or the legacy filename.
    /// The link is kept even when the version cannot be read.
    pub fn process_file_version(&mut self, release: &Value) {
        if let Err(error) = self.parse_release(release) {
            log::error!("Version parsing error: {error}");
        }
    }

    fn parse_release(&mut self, release: &Value) -> Result<(), ReleaseError> {
        let first_asset = release
            .get("assets")
            .and_then(Value::as_array)
            .and_then(|assets| assets.first())
            .ok_or(ReleaseError::Asset("no first asset"))?;

        // 1. Grab the download URL first so it is kept even if parsing fails.
        let download_url = first_asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .ok_or(ReleaseError::Asset("no browser_download_url"))?;
        self.file_location = download_url.to_owned();

        // 2. Semantic tag first (v4.05, v3.2, ...). A missing tag reads as "".
        let tag_name = match release.get("tag_name") {
            None => "",
            Some(Value::String(tag)) => tag.as_str(),
            Some(_) => return Err(ReleaseError::TagType),
        };
        if let Some(captures) = TAG_VERSION_RE.captures(tag_name) {
            self.version = captures[1].to_owned();
            return Ok(());
        }

        // 3. Legacy filename (MTGA_Draft_Tool_V0320.zip -> 0320 -> 3.2).
        let filename = first_asset
            .get("name")
            .and_then(Value::as_str)
            .ok_or(ReleaseError::Asset("no asset name"))?;
        if let Some(digits) = DIGITS_RE.find(filename) {
            self.version = parse_legacy_version(digits.as_str())?;
        }
        Ok(())
    }
}

/// The legacy version from the first digit run of a filename. Codes of three or
/// more digits are divided by 100 and printed as a float (`"0320"` gives
/// `"3.2"`, `"0300"` gives `"3.0"`). Shorter codes are kept as they are.
fn parse_legacy_version(version_code: &str) -> Result<String, ParseFloatError> {
    if version_code.chars().count() >= 3 {
        let value: f64 = version_code.parse()?;
        // Debug prints a float the way Python's str() does for these magnitudes.
        Ok(format!("{:?}", value / 100.0))
    } else {
        Ok(version_code.to_owned())
    }
}

/// Python: `float(v) > float(constants.APPLICATION_VERSION)` from
/// `src/ui/app_controller.py`. An empty `latest` is never newer. A string that
/// is not a number is an error, which the Python caller logs and ignores.
pub fn is_newer_version(latest: &str, current: &str) -> Result<bool, ParseFloatError> {
    if latest.is_empty() {
        return Ok(false);
    }
    let latest_value: f64 = latest.trim().parse()?;
    let current_value: f64 = current.trim().parse()?;
    Ok(latest_value > current_value)
}

/// [`is_newer_version`] against this build's `APPLICATION_VERSION`.
pub fn is_newer_than_app(latest: &str) -> Result<bool, ParseFloatError> {
    is_newer_version(latest, APPLICATION_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::OLD_APPLICATION_VERSION;
    use serde_json::json;
    use std::cell::RefCell;

    /// Returns a canned release, or fails, and records the URL it was asked for.
    struct FakeFetcher {
        response: Result<Value, String>,
        requested: RefCell<Vec<String>>,
    }

    impl FakeFetcher {
        fn replying(release: Value) -> Self {
            Self {
                response: Ok(release),
                requested: RefCell::new(Vec::new()),
            }
        }

        fn failing() -> Self {
            Self {
                response: Err("Network Error".into()),
                requested: RefCell::new(Vec::new()),
            }
        }
    }

    impl ReleaseFetcher for FakeFetcher {
        fn fetch_release(&self, url: &str) -> Result<Value, FetchError> {
            self.requested.borrow_mut().push(url.to_owned());
            self.response.clone().map_err(FetchError)
        }
    }

    fn release(tag: &str, asset_name: &str) -> Value {
        json!({
            "tag_name": tag,
            "assets": [{
                "browser_download_url": "https://mock.url/file.exe",
                "name": asset_name,
            }],
        })
    }

    /// Python: `test_retrieve_file_version_latest_success`.
    #[test]
    fn latest_release_reads_version_and_link() {
        let fetcher = FakeFetcher::replying(release("v4.07", "MTGA_Draft_Tool.exe"));
        let mut update = AppUpdate::new();

        let (version, file_location) =
            update.retrieve_file_version_with(UPDATE_LATEST_URL, &fetcher);

        assert_eq!(version, "4.07");
        assert!(version.parse::<f64>().is_ok());
        assert_eq!(file_location, "https://mock.url/file.exe");
        assert_eq!(fetcher.requested.borrow().as_slice(), [UPDATE_LATEST_URL]);
    }

    /// Python: `test_retrieve_file_version_old_success`.
    #[test]
    fn old_release_matches_old_application_version() {
        let fetcher = FakeFetcher::replying(json!({
            "tag_name": format!("v{OLD_APPLICATION_VERSION}"),
            "assets": [{
                "browser_download_url": "https://mock.url/old.zip",
                "name": "MTGA_Draft_Tool_old.zip",
            }],
        }));
        let mut update = AppUpdate::new();

        let (version, file_location) = update.retrieve_file_version_with(
            "https://api.github.com/repos/unrealities/MTGA_Draft_17Lands/releases/163580064",
            &fetcher,
        );

        assert_eq!(version, OLD_APPLICATION_VERSION);
        assert_eq!(file_location, "https://mock.url/old.zip");
    }

    /// Python: `test_retrieve_file_version_failure`.
    #[test]
    fn network_failure_returns_empty_pair() {
        let fetcher = FakeFetcher::failing();
        let mut update = AppUpdate::new();

        let (version, file_location) =
            update.retrieve_file_version_with("http://invalid_location", &fetcher);

        assert_eq!(version, "");
        assert_eq!(file_location, "");
    }

    #[test]
    fn each_retrieve_resets_previous_state() {
        let mut update = AppUpdate::new();
        update.retrieve_file_version_with(
            UPDATE_LATEST_URL,
            &FakeFetcher::replying(release("v4.07", "a.exe")),
        );
        let (version, file_location) =
            update.retrieve_file_version_with(UPDATE_LATEST_URL, &FakeFetcher::failing());
        assert_eq!((version.as_str(), file_location.as_str()), ("", ""));
        assert_eq!(update, AppUpdate::new());
    }

    /// Legacy filename fallback when the tag has no version (Python step 3).
    #[test]
    fn legacy_filename_is_divided_by_one_hundred() {
        let mut update = AppUpdate::new();
        update.process_file_version(&release("", "MTGA_Draft_Tool_V0320.zip"));
        assert_eq!(update.version, "3.2");

        update.process_file_version(&release("", "MTGA_Draft_Tool_V0434.zip"));
        assert_eq!(update.version, "4.34");
    }

    /// Python's `str(300.0 / 100.0)` is `"3.0"`, so the whole part keeps its `.0`.
    #[test]
    fn legacy_whole_version_keeps_point_zero() {
        let mut update = AppUpdate::new();
        update.process_file_version(&release("", "MTGA_Draft_Tool_V0300.zip"));
        assert_eq!(update.version, "3.0");
    }

    /// Codes shorter than three digits are kept as written.
    #[test]
    fn short_legacy_code_is_kept_as_written() {
        let mut update = AppUpdate::new();
        update.process_file_version(&release("", "MTGA_Draft_Tool_12.zip"));
        assert_eq!(update.version, "12");
    }

    #[test]
    fn tag_wins_over_legacy_filename() {
        let mut update = AppUpdate::new();
        update.process_file_version(&release("v4.10", "MTGA_Draft_Tool_V0320.zip"));
        assert_eq!(update.version, "4.10");
    }

    #[test]
    fn no_version_in_tag_or_filename_leaves_version_empty() {
        let mut update = AppUpdate::new();
        update.process_file_version(&release("latest", "MTGA_Draft_Tool.exe"));
        assert_eq!(update.version, "");
        assert_eq!(update.file_location, "https://mock.url/file.exe");
    }

    /// Python sets `file_location` before parsing the tag, so a missing asset
    /// name keeps the link while the version stays empty.
    #[test]
    fn missing_asset_name_keeps_link_but_no_version() {
        let mut update = AppUpdate::new();
        update.process_file_version(&json!({
            "tag_name": "latest",
            "assets": [{"browser_download_url": "https://mock.url/file.exe"}],
        }));
        assert_eq!(update.version, "");
        assert_eq!(update.file_location, "https://mock.url/file.exe");
    }

    #[test]
    fn non_string_tag_keeps_link_but_no_version() {
        let mut update = AppUpdate::new();
        update.process_file_version(&json!({
            "tag_name": null,
            "assets": [{"browser_download_url": "https://mock.url/file.exe", "name": "x.zip"}],
        }));
        assert_eq!(update.version, "");
        assert_eq!(update.file_location, "https://mock.url/file.exe");
    }

    #[test]
    fn release_without_assets_sets_nothing() {
        let mut update = AppUpdate::new();
        update.process_file_version(&json!({"tag_name": "v4.07", "assets": []}));
        assert_eq!(update, AppUpdate::new());
        update.process_file_version(&json!({"tag_name": "v4.07"}));
        assert_eq!(update, AppUpdate::new());
    }

    #[test]
    fn asset_without_download_url_sets_nothing() {
        let mut update = AppUpdate::new();
        update.process_file_version(&json!({
            "tag_name": "v4.07",
            "assets": [{"name": "x.zip"}],
        }));
        assert_eq!(update, AppUpdate::new());
    }

    #[test]
    fn newer_version_compares_as_float() {
        assert_eq!(is_newer_version("4.36", "4.35"), Ok(true));
        assert_eq!(is_newer_version("4.35", "4.35"), Ok(false));
        assert_eq!(is_newer_version("4.22", "4.35"), Ok(false));
        assert_eq!(is_newer_version(" 4.36 ", "4.35"), Ok(true));
    }

    #[test]
    fn empty_latest_is_never_newer() {
        assert_eq!(is_newer_version("", "not a number"), Ok(false));
    }

    #[test]
    fn non_numeric_version_is_an_error() {
        assert!(is_newer_version("v4.36", "4.35").is_err());
        assert!(is_newer_version("4.36", "x").is_err());
    }

    /// Parity with Python: `float("4.10")` is 4.1, which is below `4.9`.
    #[test]
    fn four_ten_is_older_than_four_nine_as_in_python() {
        assert_eq!(is_newer_version("4.10", "4.9"), Ok(false));
    }

    #[test]
    fn app_comparison_uses_application_version() {
        assert_eq!(is_newer_than_app("99.99"), Ok(true));
        assert_eq!(is_newer_than_app(APPLICATION_VERSION), Ok(false));
        assert_eq!(is_newer_than_app(""), Ok(false));
    }
}
