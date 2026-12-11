//! Port of `src/dataset_updater.py`: keeps the local `Sets` folder in step with
//! the datasets the publisher serves.
//!
//! The download's SHA-256 check and gzip decompression live in [`HttpFetcher`],
//! the real [`DatasetFetcher`]. It sits on a small [`HttpGet`] trait so tests
//! can inject the HTTP layer; [`UreqGet`] is the real one.
//!
//! Python reads the folder from `constants.SETS_FOLDER`. Here it is a parameter
//! (the caller gets it from [`crate::paths::Paths::sets_folder`]). The config is
//! also a parameter: Python's `self.config.card_data.excluded_datasets` becomes an
//! `is_excluded` predicate, which the sync calls under [`CONFIG_LOCK`] before it
//! installs a file, as Python does.
//!
//! Deviations from Python:
//! - Dates must be `YYYY-MM-DD`. Python's `date.fromisoformat` also accepts the
//!   compact and week/ordinal ISO forms.
//! - The HTTP layer goes behind [`DatasetFetcher`] and [`HttpGet`], with timeouts
//!   passed in. `requests` applies its timeout to each read; [`UreqGet`] applies
//!   it to connecting and to the response headers, and allows the body eight
//!   times as long in total (ureq has no per-read timeout).
//! - Non-2xx replies fail through ureq's status check. Python's health report
//!   check also needs status 200 exactly; any 2xx with a JSON body counts here.
//! - [`HttpFetcher`] reads multi-member gzip files like Python's `GzipFile`.
//!   A JSON reply is read whole, up to [`MAX_DATASET_BYTES`].
//! - The sets folder is resolved leniently, so a missing folder is reported when
//!   the file is written (after the download), not before the request.
//! - Python's `os.replace` becomes a `persist` from a temp file, which is atomic
//!   on the same filesystem.
//! - Writes of the local manifest are compact JSON, as Python's `json.dump` is.
//!   The bytes differ only in Unicode escaping.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use chrono::NaiveDate;
use flate2::read::MultiGzDecoder;
use regex::Regex;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::configuration::CONFIG_LOCK;
use crate::constants::{REMOTE_DATASET_BASE_URL, REMOTE_MANIFEST_URL};
use crate::dataset_manifest::{ManifestError, validate_manifest};

/// Python: `MAX_COMPRESSED_BYTES`. The implementation of
/// [`HttpFetcher`] enforces it.
pub const MAX_COMPRESSED_BYTES: usize = 32 * 1024 * 1024;
/// Python: `MAX_DATASET_BYTES`. The implementation of
/// [`HttpFetcher`] enforces it.
pub const MAX_DATASET_BYTES: usize = 256 * 1024 * 1024;

/// Python: the `timeout=3` on the health report.
pub const HEALTH_TIMEOUT: Duration = Duration::from_secs(3);
/// Python: the `timeout=5` on the manifest.
pub const MANIFEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Python: the `timeout=15` on a dataset download.
pub const DATASET_TIMEOUT: Duration = Duration::from_secs(15);

/// Python: `local_manifest.json` under `SETS_FOLDER`.
pub const LOCAL_MANIFEST_NAME: &str = "local_manifest.json";

const ACTIVE_SETS_ERROR: &str = "Manifest is missing a valid active_sets list";

/// Python: `^\d{4}-\d{2}-\d{2}$`, the shape `date.fromisoformat` accepts here.
static ISO_DATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$").expect("static regex"));

/// A failed request, with the transport's message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FetchError(pub String);

/// Why a dataset or the sync failed. Logged, never returned to callers.
#[derive(Debug, thiserror::Error)]
pub enum DatasetError {
    /// A `ValueError` from Python, with its message.
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error(transparent)]
    Fetch(#[from] FetchError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

fn invalid(message: impl Into<String>) -> DatasetError {
    DatasetError::Invalid(message.into())
}

/// The network calls the sync makes. Tests pass a fake; the app passes the real
/// HTTP implementation, which is not written yet (see the module docs).
pub trait DatasetFetcher {
    /// GETs `url` and parses the body as JSON. A non-success HTTP status is an
    /// error, as with `raise_for_status()`.
    fn fetch_json(&self, url: &str, timeout: Duration) -> Result<Value, FetchError>;

    /// GETs the gzip archive at `url`, checks that the SHA-256 of the compressed
    /// bytes is `expected_sha256`, and returns the decompressed bytes. The
    /// implementation must enforce [`MAX_COMPRESSED_BYTES`] on the download and
    /// [`MAX_DATASET_BYTES`] on the output. The sync checks that the bytes are
    /// valid JSON and a valid dataset, so a fetcher may return them unparsed.
    fn fetch_dataset_payload(
        &self,
        url: &str,
        expected_sha256: &str,
    ) -> Result<Vec<u8>, FetchError>;
}

/// The one HTTP call the real fetcher needs: GET `url` and return the body as a
/// stream. A non-success status is an error, as with `raise_for_status()`.
/// Tests inject a fake; the app uses [`UreqGet`].
pub trait HttpGet {
    fn get(&self, url: &str, timeout: Duration) -> Result<Box<dyn Read>, FetchError>;
}

/// The real HTTP layer, on `ureq`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UreqGet;

impl HttpGet for UreqGet {
    fn get(&self, url: &str, timeout: Duration) -> Result<Box<dyn Read>, FetchError> {
        let response = ureq::get(url)
            .config()
            .timeout_connect(Some(timeout))
            .timeout_send_request(Some(timeout))
            .timeout_recv_response(Some(timeout))
            .timeout_recv_body(Some(timeout * 8))
            .build()
            .call()
            .map_err(|error| FetchError(error.to_string()))?;
        Ok(Box::new(response.into_body().into_reader()))
    }
}

/// Size of the chunks the download is read in (Python: `chunk_size=64 * 1024`).
const CHUNK_SIZE: usize = 64 * 1024;

/// The real [`DatasetFetcher`]: downloads over `H`, verifies the SHA-256 of the
/// compressed bytes and decompresses, within the size limits.
#[derive(Debug, Clone)]
pub struct HttpFetcher<H = UreqGet> {
    http: H,
    max_compressed_bytes: usize,
    max_dataset_bytes: usize,
}

impl HttpFetcher<UreqGet> {
    /// The fetcher the app uses: real HTTP and the Python size limits.
    pub fn new() -> Self {
        Self::with_http(UreqGet)
    }
}

impl Default for HttpFetcher<UreqGet> {
    fn default() -> Self {
        Self::new()
    }
}

impl<H: HttpGet> HttpFetcher<H> {
    /// A fetcher over another HTTP layer, with the Python size limits.
    pub fn with_http(http: H) -> Self {
        Self {
            http,
            max_compressed_bytes: MAX_COMPRESSED_BYTES,
            max_dataset_bytes: MAX_DATASET_BYTES,
        }
    }

    /// Replaces the size limits. Python's tests patch the constants instead.
    pub fn with_limits(mut self, max_compressed_bytes: usize, max_dataset_bytes: usize) -> Self {
        self.max_compressed_bytes = max_compressed_bytes;
        self.max_dataset_bytes = max_dataset_bytes;
        self
    }
}

/// Lower-case hex, as `hexdigest()`.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

impl<H: HttpGet> DatasetFetcher for HttpFetcher<H> {
    fn fetch_json(&self, url: &str, timeout: Duration) -> Result<Value, FetchError> {
        let reader = self.http.get(url, timeout)?;
        let mut body = Vec::new();
        reader
            .take(MAX_DATASET_BYTES as u64)
            .read_to_end(&mut body)
            .map_err(|error| FetchError(error.to_string()))?;
        serde_json::from_slice(&body).map_err(|error| FetchError(error.to_string()))
    }

    /// Python: `DatasetUpdater._download`, up to and including the decompression
    /// size check. The limit on the download is checked before each chunk is
    /// kept; the checksum before anything is decompressed.
    fn fetch_dataset_payload(
        &self,
        url: &str,
        expected_sha256: &str,
    ) -> Result<Vec<u8>, FetchError> {
        let mut reader = self.http.get(url, DATASET_TIMEOUT)?;
        let mut compressed: Vec<u8> = Vec::new();
        let mut digest = Sha256::new();
        let mut chunk = vec![0_u8; CHUNK_SIZE];
        loop {
            let read = reader
                .read(&mut chunk)
                .map_err(|error| FetchError(error.to_string()))?;
            if read == 0 {
                break;
            }
            if compressed.len() + read > self.max_compressed_bytes {
                return Err(FetchError("Compressed dataset exceeds size limit".into()));
            }
            compressed.extend_from_slice(&chunk[..read]);
            digest.update(&chunk[..read]);
        }
        if hex(&digest.finalize()) != expected_sha256.to_lowercase() {
            return Err(FetchError("Dataset SHA-256 checksum mismatch".into()));
        }

        let mut payload = Vec::new();
        MultiGzDecoder::new(compressed.as_slice())
            .take(self.max_dataset_bytes as u64 + 1)
            .read_to_end(&mut payload)
            .map_err(|error| FetchError(error.to_string()))?;
        if payload.len() > self.max_dataset_bytes {
            return Err(FetchError("Decompressed dataset exceeds size limit".into()));
        }
        Ok(payload)
    }
}

/// Python: `validate_dataset_payload(data)`. Checks the structure `Dataset`
/// reads before a working cache is replaced. Any failure is a rejection.
pub fn validate_dataset_payload(data: &Value) -> Result<(), DatasetError> {
    let meta = data
        .get("meta")
        .filter(|meta| meta.is_object())
        .ok_or_else(|| invalid("Dataset must contain metadata"))?;

    // Python: `type(...) not in (int, float)` rejects booleans; `== 1` also
    // matches 1.0, so whole floats count.
    let version = meta
        .get("version")
        .and_then(Value::as_f64)
        .filter(|version| [1.0, 2.0, 3.0].contains(version))
        .ok_or_else(|| invalid("Unsupported dataset version"))?;

    let (start, end) = if version == 1.0 {
        let range = match meta.get("date_range") {
            None => "",
            Some(Value::String(range)) => range.as_str(),
            Some(_) => return Err(invalid("Invalid date range")),
        };
        match range.split("->").collect::<Vec<_>>().as_slice() {
            [start, end] => ((*start).to_owned(), (*end).to_owned()),
            _ => return Err(invalid("Invalid date range")),
        }
    } else {
        let field = |name: &str| {
            meta.get(name)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| invalid("Invalid dataset dates"))
        };
        (field("start_date")?, field("end_date")?)
    };
    if parse_iso_date(&start)? > parse_iso_date(&end)? {
        return Err(invalid("Dataset date range is reversed"));
    }

    if let Some(collection_date) = meta.get("collection_date")
        && !collection_date.is_string()
    {
        return Err(invalid("Invalid collection timestamp"));
    }

    // Python: `type(game_count) is int and game_count >= 0`. `as_u64` accepts
    // whole non-negative numbers and rejects floats and booleans.
    if let Some(game_count) = meta.get("game_count")
        && game_count.as_u64().is_none()
    {
        return Err(invalid("Invalid game count"));
    }

    let cards = match data.get("card_ratings") {
        Some(Value::Object(cards)) if cards.len() >= 10 => cards,
        _ => return Err(invalid("Dataset must contain at least ten card ratings")),
    };

    let empty = Map::new();
    let color_ratings = match data.get("color_ratings") {
        None => &empty,
        Some(Value::Object(ratings)) => ratings,
        Some(_) => return Err(invalid("Invalid color ratings")),
    };
    if color_ratings.values().any(|value| !value.is_number()) {
        return Err(invalid("Invalid color win rate"));
    }

    for card in cards.values() {
        validate_card_rating(card)?;
    }
    Ok(())
}

fn validate_card_rating(card: &Value) -> Result<(), DatasetError> {
    let card = card
        .as_object()
        .ok_or_else(|| invalid("Invalid card rating"))?;
    match card.get("name").and_then(Value::as_str) {
        Some(name) if !name.is_empty() => {}
        _ => return Err(invalid("Invalid card rating")),
    }

    let colors = match card.get("deck_colors") {
        Some(Value::Object(colors)) => colors,
        _ => return Err(invalid("Card is missing All Decks statistics")),
    };
    if !colors.get("All Decks").is_some_and(Value::is_object) {
        return Err(invalid("Card is missing All Decks statistics"));
    }
    for stats in colors.values() {
        let stats = stats
            .as_object()
            .ok_or_else(|| invalid("Invalid archetype statistics"))?;
        if stats.values().any(|value| !value.is_number()) {
            return Err(invalid("Invalid archetype statistic value"));
        }
    }

    if card.get("cmc").is_some_and(|cmc| !cmc.is_number()) {
        return Err(invalid("Invalid card mana value"));
    }
    for field in ["colors", "types", "image"] {
        if let Some(value) = card.get(field) {
            let is_string_list = value
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string));
            if !is_string_list {
                return Err(invalid(format!("Invalid card {field}")));
            }
        }
    }
    Ok(())
}

/// Python: `date.fromisoformat` for the `YYYY-MM-DD` form.
fn parse_iso_date(text: &str) -> Result<NaiveDate, DatasetError> {
    if !ISO_DATE_RE.is_match(text) {
        return Err(invalid("Invalid ISO date"));
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| invalid("Invalid ISO date"))
}

/// Python: `parse` of `urllib.parse.quote(value, safe="")`. Keeps ASCII letters,
/// digits and `_.-~`; percent-encodes every other byte.
pub fn quote_component(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'~') {
            quoted.push(char::from(byte));
        } else {
            // Writing into a String cannot fail.
            let _ = write!(quoted, "%{byte:02X}");
        }
    }
    quoted
}

/// The URL of a dataset file on the publisher (Python: `REMOTE_DATASET_BASE_URL`
/// plus the quoted filename).
pub fn dataset_url(filename: &str) -> String {
    format!("{REMOTE_DATASET_BASE_URL}{}", quote_component(filename))
}

/// Python: `resolve(strict=False)`. Like `canonicalize`, but a path that does not
/// exist resolves through its parent, and a dangling symlink through its target.
fn resolve_lenient(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(resolved) => Ok(resolved),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Ok(target) = fs::read_link(path) {
                let target = if target.is_absolute() {
                    target
                } else {
                    path.parent().unwrap_or(Path::new("")).join(target)
                };
                return resolve_lenient(&target);
            }
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return Err(error);
            };
            Ok(resolve_lenient(parent)?.join(name))
        }
        Err(error) => Err(error),
    }
}

/// The entries of one remote manifest dataset that the sync needs.
struct DatasetEntry<'a> {
    key: &'a str,
    /// The `.json.gz` name on the publisher.
    filename: &'a str,
    /// The local name, without `.gz`.
    local_filename: &'a str,
    /// The SHA-256 the publisher lists.
    hash: &'a str,
    /// The hash the local manifest has for this key, if any.
    local_hash: Option<&'a str>,
}

/// Python: `DatasetUpdater`. Owns the sets folder and the local manifest in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetUpdater {
    sets_folder: PathBuf,
}

impl DatasetUpdater {
    /// Python: `DatasetUpdater(config)`, with the folder passed in.
    pub fn new(sets_folder: impl Into<PathBuf>) -> Self {
        Self {
            sets_folder: sets_folder.into(),
        }
    }

    /// `sets_folder/local_manifest.json`.
    pub fn local_manifest_path(&self) -> PathBuf {
        self.sets_folder.join(LOCAL_MANIFEST_NAME)
    }

    /// Python: `get_local_manifest()`. Returns the saved manifest if it has a
    /// `datasets` object, otherwise `{"datasets": {}}`.
    pub fn get_local_manifest(&self) -> Value {
        fs::read_to_string(self.local_manifest_path())
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .filter(|data| data.get("datasets").is_some_and(Value::is_object))
            .unwrap_or_else(|| json!({"datasets": {}}))
    }

    /// Python: `save_local_manifest(manifest_data)`. Writes to a temp file in the
    /// sets folder and renames it into place.
    pub fn save_local_manifest(&self, manifest: &Value) -> io::Result<()> {
        let bytes = serde_json::to_vec(manifest).map_err(io::Error::other)?;
        let mut tmp = tempfile::Builder::new()
            .suffix(".tmp")
            .tempfile_in(&self.sets_folder)?;
        tmp.write_all(&bytes)?;
        tmp.persist(self.local_manifest_path())
            .map_err(|error| error.error)?;
        Ok(())
    }

    /// Python: `_destination(filename)`. The path for `filename` directly inside
    /// the sets folder. Errors when the file would land anywhere else, for
    /// example through `..`, an absolute path, or an existing symlink.
    pub fn destination(&self, filename: &str) -> Result<PathBuf, DatasetError> {
        let root = resolve_lenient(&self.sets_folder)?;
        let destination = root.join(filename);
        if resolve_lenient(&destination)?.parent() != Some(root.as_path()) {
            return Err(invalid("Dataset destination is outside Sets"));
        }
        Ok(destination)
    }

    /// Python: `sync_datasets(progress_callback)`. Installs each live dataset that
    /// is new or changed, and reports progress. `is_excluded` says whether the
    /// user deleted a file (Python checks `excluded_datasets`). It is checked
    /// before each download and again under [`CONFIG_LOCK`] before the file is
    /// written. Failures keep the cached data and never stop the other datasets.
    pub fn sync_datasets(
        &self,
        fetcher: &dyn DatasetFetcher,
        is_excluded: &dyn Fn(&str) -> bool,
        progress: &mut dyn FnMut(&str),
    ) {
        if let Err(error) = self.run_sync(fetcher, is_excluded, progress) {
            log::error!("Failed to sync datasets; kept cached data: {error}");
            progress("Skipped dataset sync. Kept cached data.");
        }
    }

    fn run_sync(
        &self,
        fetcher: &dyn DatasetFetcher,
        is_excluded: &dyn Fn(&str) -> bool,
        progress: &mut dyn FnMut(&str),
    ) -> Result<(), DatasetError> {
        report_health(fetcher, progress);

        progress("Checking for official dataset updates...");
        let remote = validate_manifest(fetcher.fetch_json(REMOTE_MANIFEST_URL, MANIFEST_TIMEOUT)?)?;
        let active_sets = active_set_codes(&remote)?;

        let mut local = self.get_local_manifest();
        let mut updates_made = false;
        let mut failures = 0_usize;

        let datasets = remote
            .get("datasets")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("Manifest must contain a datasets object"))?;
        for (key, file_info) in datasets {
            // Keys are SET_EVENT_GROUP, and an event may contain underscores
            // (ArenaDirect_Sealed), so the set is the part before the first "_".
            // Historical sets are not refreshed automatically.
            let set_code = key.split_once('_').map_or(key.as_str(), |(set, _)| set);
            if !active_sets.contains(set_code) {
                continue;
            }

            let (Some(filename), Some(hash)) = (
                file_info.get("filename").and_then(Value::as_str),
                file_info.get("hash").and_then(Value::as_str),
            ) else {
                failures += 1;
                continue;
            };
            let Some(local_filename) = filename.strip_suffix(".gz") else {
                failures += 1;
                continue;
            };
            if is_excluded(local_filename) {
                continue;
            }

            let local_hash = local
                .get("datasets")
                .and_then(|datasets| datasets.get(key))
                .filter(|info| info.is_object())
                .and_then(|info| info.get("hash"))
                .and_then(Value::as_str);
            let entry = DatasetEntry {
                key,
                filename,
                local_filename,
                hash,
                local_hash,
            };
            match self.install_dataset(fetcher, &entry, is_excluded, progress) {
                Ok(true) => {
                    if let Some(map) = local.get_mut("datasets").and_then(Value::as_object_mut) {
                        map.insert(key.clone(), file_info.clone());
                    }
                    updates_made = true;
                }
                Ok(false) => {}
                Err(error) => {
                    failures += 1;
                    log::error!("Rejected dataset {key}; kept cached data: {error}");
                }
            }
        }

        if let (Some(map), Some(sets)) = (local.as_object_mut(), remote.get("active_sets")) {
            map.insert("active_sets".to_owned(), sets.clone());
        }
        self.save_local_manifest(&local)?;

        if failures > 0 {
            progress(&format!(
                "Skipped {failures} dataset update(s). Kept cached data."
            ));
        } else if updates_made {
            progress("Datasets updated successfully.");
        }
        Ok(())
    }

    /// Installs one dataset. Returns `Ok(true)` when the file was written,
    /// `Ok(false)` when it was already current or was deleted meanwhile.
    fn install_dataset(
        &self,
        fetcher: &dyn DatasetFetcher,
        entry: &DatasetEntry<'_>,
        is_excluded: &dyn Fn(&str) -> bool,
        progress: &mut dyn FnMut(&str),
    ) -> Result<bool, DatasetError> {
        let destination = self.destination(entry.local_filename)?;
        if destination.exists() && entry.local_hash == Some(entry.hash) {
            return Ok(false);
        }

        progress(&format!("Downloading {}...", entry.key));
        let payload = fetcher.fetch_dataset_payload(&dataset_url(entry.filename), entry.hash)?;
        validate_payload(&payload)?;

        let mut tmp = tempfile::Builder::new()
            .suffix(".tmp")
            .tempfile_in(&self.sets_folder)?;
        tmp.write_all(&payload)?;

        // Python checks the exclusion list and replaces the file under CONFIG_LOCK,
        // so a deletion that lands mid-download is not undone.
        let _guard = CONFIG_LOCK.lock();
        if is_excluded(entry.local_filename) {
            return Ok(false);
        }
        let destination = self.destination(entry.local_filename)?;
        tmp.persist(destination).map_err(|error| error.error)?;
        Ok(true)
    }
}

/// Python: the health check at the start of `sync_datasets`. Reports a failed
/// pipeline run. Any error is logged and ignored.
fn report_health(fetcher: &dyn DatasetFetcher, progress: &mut dyn FnMut(&str)) {
    let url = format!("{REMOTE_DATASET_BASE_URL}report.json");
    match fetcher.fetch_json(&url, HEALTH_TIMEOUT) {
        Ok(report) => {
            if report
                .pointer("/pipeline_run/status")
                .and_then(Value::as_str)
                == Some("FAILED")
            {
                progress("⚠️ Server sync failed today. Using cached data.");
            }
        }
        Err(error) => log::debug!("Failed to fetch health report (non-fatal): {error}"),
    }
}

/// Python: the parse and checks `_download` runs on a decompressed payload.
fn validate_payload(payload: &[u8]) -> Result<(), DatasetError> {
    let data: Value = serde_json::from_slice(payload)?;
    validate_dataset_payload(&data)
}

/// Python: the `active_sets` check in `sync_datasets`. Must be a list of
/// non-blank strings; an empty list is allowed.
fn active_set_codes(remote: &Value) -> Result<HashSet<String>, DatasetError> {
    let sets = remote
        .get("active_sets")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid(ACTIVE_SETS_ERROR))?;
    let mut codes = HashSet::new();
    for code in sets {
        match code.as_str() {
            Some(code) if !code.trim().is_empty() => {
                codes.insert(code.to_owned());
            }
            _ => return Err(invalid(ACTIVE_SETS_ERROR)),
        }
    }
    Ok(codes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configuration::{Configuration, read_configuration, write_configuration};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    const KEY: &str = "MH3_PremierDraft_All";
    const FILENAME: &str = "MH3_PremierDraft_All_Data.json.gz";
    const LOCAL_NAME: &str = "MH3_PremierDraft_All_Data.json";
    const HASH: &str = "ab";

    fn hash() -> String {
        HASH.repeat(32)
    }

    fn file_info(filename: &str, hash: &str) -> Value {
        json!({"filename": filename, "hash": hash})
    }

    fn cards() -> Value {
        let mut map = Map::new();
        for i in 0..10 {
            map.insert(
                i.to_string(),
                json!({"name": format!("Card {i}"), "deck_colors": {"All Decks": {"gihwr": 50}}}),
            );
        }
        Value::Object(map)
    }

    fn base_data() -> Value {
        json!({
            "meta": {"version": 3, "start_date": "2026-01-01", "end_date": "2026-01-02"},
            "card_ratings": cards(),
            "color_ratings": {"WU": 50},
        })
    }

    fn payload() -> Vec<u8> {
        serde_json::to_vec(&base_data()).unwrap()
    }

    /// Serializes `data` after `edit` changes it.
    fn payload_with(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
        let mut data = base_data();
        edit(&mut data);
        serde_json::to_vec(&data).unwrap()
    }

    /// Replies to URLs from a table. Records every call, so tests can count
    /// requests the way Python's `mock_get.call_count` does.
    struct FakeFetcher {
        json: HashMap<String, Value>,
        payloads: HashMap<String, Vec<u8>>,
        calls: RefCell<Vec<String>>,
        /// Runs when a dataset is downloaded, before the reply is returned.
        during_download: Option<Box<dyn Fn()>>,
    }

    impl FakeFetcher {
        /// A fetcher whose health report is clean and whose manifest is `manifest`.
        fn new(manifest: Value) -> Self {
            let mut json = HashMap::new();
            json.insert(format!("{REMOTE_DATASET_BASE_URL}report.json"), json!({}));
            json.insert(REMOTE_MANIFEST_URL.to_owned(), manifest);
            Self {
                json,
                payloads: HashMap::new(),
                calls: RefCell::new(Vec::new()),
                during_download: None,
            }
        }

        fn with_payload(mut self, filename: &str, bytes: Vec<u8>) -> Self {
            self.payloads.insert(dataset_url(filename), bytes);
            self
        }

        fn call_count(&self) -> usize {
            self.calls.borrow().len()
        }
    }

    impl DatasetFetcher for FakeFetcher {
        fn fetch_json(&self, url: &str, _timeout: Duration) -> Result<Value, FetchError> {
            self.calls.borrow_mut().push(url.to_owned());
            self.json
                .get(url)
                .cloned()
                .ok_or_else(|| FetchError(format!("no reply for {url}")))
        }

        fn fetch_dataset_payload(
            &self,
            url: &str,
            _expected_sha256: &str,
        ) -> Result<Vec<u8>, FetchError> {
            self.calls.borrow_mut().push(url.to_owned());
            if let Some(hook) = &self.during_download {
                hook();
            }
            self.payloads
                .get(url)
                .cloned()
                .ok_or_else(|| FetchError(format!("no payload for {url}")))
        }
    }

    fn no_exclusions(_: &str) -> bool {
        false
    }

    /// Runs a sync and returns the progress messages it sent.
    fn run_sync(
        updater: &DatasetUpdater,
        fetcher: &FakeFetcher,
        is_excluded: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        let mut messages = Vec::new();
        updater.sync_datasets(fetcher, is_excluded, &mut |message: &str| {
            messages.push(message.to_owned());
        });
        messages
    }

    fn tmp_files(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "tmp"))
            .collect()
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Python: `test_sync_datasets_downloads_new_files`.
    #[test]
    fn sync_downloads_new_files() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let info = file_info(FILENAME, &hash());
        let fetcher = FakeFetcher::new(json!({"active_sets": ["MH3"], "datasets": {KEY: info}}))
            .with_payload(FILENAME, payload());

        let messages = run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(fs::read(dir.path().join(LOCAL_NAME)).unwrap(), payload());
        let manifest = updater.get_local_manifest();
        assert_eq!(manifest["datasets"][KEY], info);
        assert_eq!(manifest["active_sets"], json!(["MH3"]));
        assert!(tmp_files(dir.path()).is_empty());
        assert_eq!(
            messages,
            [
                "Checking for official dataset updates...",
                "Downloading MH3_PremierDraft_All...",
                "Datasets updated successfully.",
            ]
        );
    }

    /// Python: `test_auto_sync_only_downloads_live_sets`.
    #[test]
    fn auto_sync_only_downloads_live_sets() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let keys = [
            "MH_PremierDraft_All",
            KEY,
            "MH3_Sealed_Top",
            "OTJ_PremierDraft_All",
        ];
        let mut datasets = Map::new();
        let mut fetcher = FakeFetcher::new(Value::Null);
        for key in keys {
            let filename = format!("{key}_Data.json.gz");
            datasets.insert(key.to_owned(), file_info(&filename, &hash()));
            fetcher = fetcher.with_payload(&filename, payload());
        }
        fetcher.json.insert(
            REMOTE_MANIFEST_URL.to_owned(),
            json!({"active_sets": ["MH3"], "datasets": datasets}),
        );

        // A changed historical dataset already on disk must not be refreshed.
        let historical = dir.path().join("OTJ_PremierDraft_All_Data.json");
        fs::write(&historical, b"saved historical data").unwrap();
        let old_info =
            json!({"filename": "OTJ_PremierDraft_All_Data.json.gz", "hash": "0".repeat(64)});
        updater
            .save_local_manifest(&json!({"datasets": {keys[3]: old_info}}))
            .unwrap();

        run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(fetcher.call_count(), 4);
        assert!(!dir.path().join("MH_PremierDraft_All_Data.json").exists());
        for key in &keys[1..3] {
            assert_eq!(
                fs::read(dir.path().join(format!("{key}_Data.json"))).unwrap(),
                payload()
            );
        }
        assert_eq!(fs::read(&historical).unwrap(), b"saved historical data");
        assert_eq!(updater.get_local_manifest()["datasets"][keys[3]], old_info);
    }

    /// Python: `test_no_live_set_metadata_never_downloads_warehouse`.
    #[test]
    fn missing_or_invalid_active_sets_never_downloads() {
        let cases: [Option<Value>; 7] = [
            None,
            Some(json!("MH3")),
            Some(json!({})),
            Some(json!([null])),
            Some(json!([123])),
            Some(json!([""])),
            Some(json!([" "])),
        ];
        for active in cases {
            let dir = tempfile::tempdir().unwrap();
            let updater = DatasetUpdater::new(dir.path());
            let old = json!({"active_sets": ["MH3"], "datasets": {}});
            updater.save_local_manifest(&old).unwrap();
            let mut manifest = json!({"datasets": {KEY: file_info(FILENAME, &hash())}});
            if let Some(active) = active {
                manifest["active_sets"] = active;
            }
            let fetcher = FakeFetcher::new(manifest).with_payload(FILENAME, payload());

            let messages = run_sync(&updater, &fetcher, &no_exclusions);

            assert_eq!(fetcher.call_count(), 2);
            assert!(!dir.path().join(LOCAL_NAME).exists());
            assert_eq!(updater.get_local_manifest(), old);
            assert_eq!(
                messages,
                [
                    "Checking for official dataset updates...",
                    "Skipped dataset sync. Kept cached data.",
                ]
            );
        }
    }

    /// Python: the `active == []` branch of the same test. An empty list is valid:
    /// nothing downloads and the manifest is saved with it.
    #[test]
    fn empty_active_sets_saves_manifest_without_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        updater
            .save_local_manifest(&json!({"active_sets": ["MH3"], "datasets": {}}))
            .unwrap();
        let fetcher = FakeFetcher::new(json!({
            "active_sets": [],
            "datasets": {KEY: file_info(FILENAME, &hash())},
        }))
        .with_payload(FILENAME, payload());

        run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(fetcher.call_count(), 2);
        assert!(!dir.path().join(LOCAL_NAME).exists());
        assert_eq!(
            updater.get_local_manifest(),
            json!({"active_sets": [], "datasets": {}})
        );
    }

    /// Python: `test_sync_datasets_skips_existing_hashes`.
    #[test]
    fn existing_matching_hash_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let info = file_info(FILENAME, &hash());
        updater
            .save_local_manifest(&json!({"datasets": {KEY: info}}))
            .unwrap();
        fs::write(dir.path().join(LOCAL_NAME), payload()).unwrap();
        let fetcher = FakeFetcher::new(json!({"active_sets": ["MH3"], "datasets": {KEY: info}}));

        run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(fetcher.call_count(), 2);
    }

    /// Python: `test_deleted_dataset_stays_excluded_after_restart`. The exclusion
    /// goes through a config file and is read back before the sync.
    #[test]
    fn deleted_dataset_stays_excluded_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Configuration::default();
        config.card_data.excluded_datasets = vec![LOCAL_NAME.to_owned()];
        let config_path = dir.path().join("config.json");
        assert!(write_configuration(&config, &config_path));
        let (restored, success) = read_configuration(&config_path);
        assert!(success);

        let other_key = "MSH_PremierDraft_All";
        let updater = DatasetUpdater::new(dir.path());
        let fetcher = FakeFetcher::new(json!({
            "active_sets": ["MH3", "MSH"],
            "datasets": {
                KEY: file_info(FILENAME, &hash()),
                other_key: file_info(&format!("{other_key}_Data.json.gz"), &hash()),
            },
        }))
        .with_payload(&format!("{other_key}_Data.json.gz"), payload());

        let excluded = restored.card_data.excluded_datasets.clone();
        run_sync(&updater, &fetcher, &|name: &str| {
            excluded.iter().any(|e| e == name)
        });

        assert!(!dir.path().join(LOCAL_NAME).exists());
        assert!(dir.path().join(format!("{other_key}_Data.json")).exists());
        assert_eq!(fetcher.call_count(), 3);
        assert_eq!(
            updater.get_local_manifest()["active_sets"],
            json!(["MH3", "MSH"])
        );
    }

    /// Python: `test_deletion_during_download_does_not_restore_file`. The user
    /// deletes the file while it downloads; the sync must not write it back.
    #[test]
    fn deletion_during_download_does_not_restore_file() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let excluded = Rc::new(RefCell::new(Vec::<String>::new()));

        let mut fetcher = FakeFetcher::new(json!({
            "active_sets": ["MH3"],
            "datasets": {KEY: file_info(FILENAME, &hash())},
        }))
        .with_payload(FILENAME, payload());
        let hook_excluded = Rc::clone(&excluded);
        fetcher.during_download = Some(Box::new(move || {
            hook_excluded.borrow_mut().push(LOCAL_NAME.to_owned());
        }));

        let predicate_excluded = Rc::clone(&excluded);
        let is_excluded = move |name: &str| predicate_excluded.borrow().iter().any(|e| e == name);
        run_sync(&updater, &fetcher, &is_excluded);

        assert!(!dir.path().join(LOCAL_NAME).exists());
        assert!(tmp_files(dir.path()).is_empty());
        assert!(updater.get_local_manifest()["datasets"].get(KEY).is_none());
    }

    /// Python: `test_untrusted_filename_never_reaches_download`.
    #[test]
    fn untrusted_filename_never_reaches_download() {
        let filenames = [
            "../outside.py.gz",
            "..\\outside.py.gz",
            "/tmp/outside.py.gz",
            "C:\\outside.py.gz",
            "MH3_PremierDraft_All_Data.json.gz/extra",
            "%2e%2e%2foutside.py.gz",
            "local_manifest.json.gz",
        ];
        for filename in filenames {
            let dir = tempfile::tempdir().unwrap();
            let updater = DatasetUpdater::new(dir.path());
            let old = json!({"datasets": {}});
            updater.save_local_manifest(&old).unwrap();
            let fetcher = FakeFetcher::new(json!({
                "active_sets": ["MH3"],
                "datasets": {KEY: file_info(filename, &hash())},
            }))
            .with_payload(filename, payload());

            run_sync(&updater, &fetcher, &no_exclusions);

            assert_eq!(fetcher.call_count(), 2, "{filename}");
            assert_eq!(updater.get_local_manifest(), old, "{filename}");
            assert_eq!(entries(dir.path()), ["local_manifest.json"], "{filename}");
        }
    }

    /// Python: `test_invalid_checksum_metadata_rejected`.
    #[test]
    fn invalid_checksum_metadata_is_rejected() {
        for bad_hash in [Value::Null, json!("fake_hash"), json!("g".repeat(64))] {
            let dir = tempfile::tempdir().unwrap();
            let updater = DatasetUpdater::new(dir.path());
            let info = json!({"filename": FILENAME, "hash": bad_hash});
            let fetcher =
                FakeFetcher::new(json!({"active_sets": ["MH3"], "datasets": {KEY: info}}))
                    .with_payload(FILENAME, payload());

            run_sync(&updater, &fetcher, &no_exclusions);

            assert_eq!(fetcher.call_count(), 2);
            assert_eq!(updater.get_local_manifest(), json!({"datasets": {}}));
        }
    }

    /// Python: `test_unsafe_key_rejected_even_when_filename_matches`.
    #[test]
    fn unsafe_key_is_rejected_even_when_filename_matches() {
        for key in [
            "../outside",
            r"..\outside",
            "C:outside",
            "%2e%2e",
            "bad.key",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let updater = DatasetUpdater::new(dir.path());
            let filename = format!("{key}_Data.json.gz");
            let fetcher = FakeFetcher::new(json!({
                "active_sets": ["MH3"],
                "datasets": {key: file_info(&filename, &hash())},
            }))
            .with_payload(&filename, payload());

            run_sync(&updater, &fetcher, &no_exclusions);

            assert_eq!(fetcher.call_count(), 2, "{key}");
            assert_eq!(
                updater.get_local_manifest(),
                json!({"datasets": {}}),
                "{key}"
            );
        }
    }

    /// UTF-16LE with a byte-order mark, which is not UTF-8 JSON.
    fn utf16_with_bom(text: &str) -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend(unit.to_le_bytes());
        }
        bytes
    }

    /// The payload cases that Python's `_download` rejects after decompression.
    /// The checksum and gzip cases are not here: the fetcher handles them.
    #[test]
    fn failed_update_preserves_cache_and_manifest() {
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("json", b"not json".to_vec()),
            ("encoding", utf16_with_bom(&base_data().to_string())),
            ("schema", br#"{"meta": {}, "card_ratings": {}}"#.to_vec()),
            (
                "card",
                payload_with(|data| data["card_ratings"]["9"] = json!([])),
            ),
            (
                "statistic",
                payload_with(|data| {
                    data["card_ratings"]["9"]["deck_colors"]["All Decks"]["gihwr"] =
                        json!("invalid");
                }),
            ),
            (
                // Python's parse_constant rejects non-finite numbers. serde_json
                // rejects 1e999 as out of range, so the payload is rejected either way.
                "infinity",
                String::from_utf8(payload())
                    .unwrap()
                    .replace("\"gihwr\":50", "\"gihwr\":1e999")
                    .into_bytes(),
            ),
            (
                "metadata_count",
                payload_with(|data| data["meta"]["game_count"] = json!([])),
            ),
            (
                "metadata_timestamp",
                payload_with(|data| data["meta"]["collection_date"] = json!([])),
            ),
        ];
        for (failure, bad_payload) in cases {
            let dir = tempfile::tempdir().unwrap();
            let updater = DatasetUpdater::new(dir.path());
            let target = dir.path().join(LOCAL_NAME);
            fs::write(&target, payload()).unwrap();
            let old_info = json!({"filename": FILENAME, "hash": "0".repeat(64)});
            updater
                .save_local_manifest(&json!({"datasets": {KEY: old_info}}))
                .unwrap();
            let fetcher = FakeFetcher::new(json!({
                "active_sets": ["MH3"],
                "datasets": {KEY: file_info(FILENAME, &hash())},
            }))
            .with_payload(FILENAME, bad_payload);

            let messages = run_sync(&updater, &fetcher, &no_exclusions);

            assert_eq!(fs::read(&target).unwrap(), payload(), "{failure}");
            assert_eq!(
                updater.get_local_manifest()["datasets"][KEY],
                old_info,
                "{failure}"
            );
            assert!(tmp_files(dir.path()).is_empty(), "{failure}");
            assert!(
                messages.contains(&"Skipped 1 dataset update(s). Kept cached data.".to_owned()),
                "{failure}"
            );
        }
    }

    /// Python: the `replace` case of `test_failed_update_preserves_cache_and_manifest`.
    /// Python patches `os.replace` to fail. Here the destination is a directory,
    /// so the rename fails for real.
    #[test]
    fn failed_replace_keeps_cache_and_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let target = dir.path().join(LOCAL_NAME);
        fs::create_dir(&target).unwrap();
        let old_info = json!({"filename": FILENAME, "hash": "0".repeat(64)});
        updater
            .save_local_manifest(&json!({"datasets": {KEY: old_info}}))
            .unwrap();
        let fetcher = FakeFetcher::new(json!({
            "active_sets": ["MH3"],
            "datasets": {KEY: file_info(FILENAME, &hash())},
        }))
        .with_payload(FILENAME, payload());

        let messages = run_sync(&updater, &fetcher, &no_exclusions);

        assert!(target.is_dir());
        assert_eq!(updater.get_local_manifest()["datasets"][KEY], old_info);
        assert!(tmp_files(dir.path()).is_empty());
        assert!(messages.contains(&"Skipped 1 dataset update(s). Kept cached data.".to_owned()));
    }

    /// Python: `test_rejected_dataset_does_not_block_other_updates`, with a bad
    /// payload in place of the bad checksum.
    #[test]
    fn rejected_dataset_does_not_block_other_updates() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let other_key = "MH3_Sealed_All";
        let other_filename = format!("{other_key}_Data.json.gz");
        let fetcher = FakeFetcher::new(json!({
            "active_sets": ["MH3"],
            "datasets": {
                KEY: file_info(FILENAME, &hash()),
                other_key: file_info(&other_filename, &hash()),
            },
        }))
        .with_payload(FILENAME, b"not json".to_vec())
        .with_payload(&other_filename, payload());

        run_sync(&updater, &fetcher, &no_exclusions);

        assert!(!dir.path().join(LOCAL_NAME).exists());
        assert_eq!(
            fs::read(dir.path().join(format!("{other_key}_Data.json"))).unwrap(),
            payload()
        );
        let manifest = updater.get_local_manifest();
        let installed: Vec<&String> = manifest["datasets"].as_object().unwrap().keys().collect();
        assert_eq!(installed, [other_key]);
    }

    /// Python: `test_cube_filename_is_supported`. The URL is percent-encoded.
    #[test]
    fn cube_filename_is_supported_and_quoted() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let key = "Cube - Powered_PremierDraft_All";
        let filename = format!("{key}_Data.json.gz");
        let fetcher = FakeFetcher::new(json!({
            "active_sets": ["Cube - Powered"],
            "datasets": {key: file_info(&filename, &hash())},
        }))
        .with_payload(&filename, payload());

        run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(
            fs::read(dir.path().join(format!("{key}_Data.json"))).unwrap(),
            payload()
        );
        assert!(
            fetcher
                .calls
                .borrow()
                .iter()
                .any(|url| url.contains("Cube%20-%20Powered"))
        );
    }

    /// Python: `test_existing_symlink_cannot_escape_sets`.
    #[cfg(unix)]
    #[test]
    fn existing_symlink_cannot_escape_sets() {
        let sets = tempfile::tempdir().unwrap();
        let outside_dir = tempfile::tempdir().unwrap();
        let outside = outside_dir.path().join("outside.json");
        fs::write(&outside, b"untouched").unwrap();
        std::os::unix::fs::symlink(&outside, sets.path().join(LOCAL_NAME)).unwrap();

        let updater = DatasetUpdater::new(sets.path());
        let fetcher = FakeFetcher::new(json!({
            "active_sets": ["MH3"],
            "datasets": {KEY: file_info(FILENAME, &hash())},
        }))
        .with_payload(FILENAME, payload());

        run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(fetcher.call_count(), 2);
        assert_eq!(fs::read(&outside).unwrap(), b"untouched");
    }

    /// Python: `test_auto_sync_includes_live_set_events_with_underscores`.
    #[test]
    fn live_set_events_with_underscores_are_included() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let key = "MH3_ArenaDirect_Sealed_All";
        let filename = format!("{key}_Data.json.gz");
        let fetcher = FakeFetcher::new(json!({
            "active_sets": ["MH3"],
            "datasets": {key: file_info(&filename, &hash())},
        }))
        .with_payload(&filename, payload());

        run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(
            fs::read(dir.path().join(format!("{key}_Data.json"))).unwrap(),
            payload()
        );
    }

    /// A failed health report is logged and the sync continues (Python: a debug
    /// log, not a progress message).
    #[test]
    fn health_report_failure_does_not_stop_sync() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let mut fetcher = FakeFetcher::new(json!({"active_sets": [], "datasets": {}}));
        fetcher
            .json
            .remove(&format!("{REMOTE_DATASET_BASE_URL}report.json"));

        let messages = run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(messages, ["Checking for official dataset updates..."]);
        assert_eq!(fetcher.call_count(), 2);
    }

    /// A failed health report is sent as the Python warning when the pipeline failed.
    #[test]
    fn failed_pipeline_run_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let mut fetcher = FakeFetcher::new(json!({"active_sets": [], "datasets": {}}));
        fetcher.json.insert(
            format!("{REMOTE_DATASET_BASE_URL}report.json"),
            json!({"pipeline_run": {"status": "FAILED"}}),
        );

        let messages = run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(
            messages[0],
            "⚠️ Server sync failed today. Using cached data."
        );
    }

    /// A manifest the fetcher cannot reach skips the sync without changing the
    /// local manifest.
    #[test]
    fn unreachable_manifest_skips_sync() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let mut fetcher = FakeFetcher::new(Value::Null);
        fetcher.json.remove(REMOTE_MANIFEST_URL);

        let messages = run_sync(&updater, &fetcher, &no_exclusions);

        assert_eq!(
            messages,
            [
                "Checking for official dataset updates...",
                "Skipped dataset sync. Kept cached data.",
            ]
        );
        assert!(!dir.path().join(LOCAL_NAME).exists());
    }

    #[test]
    fn destination_stays_inside_sets() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        assert_eq!(
            updater.destination(LOCAL_NAME).unwrap(),
            fs::canonicalize(dir.path()).unwrap().join(LOCAL_NAME)
        );
        for bad in ["../outside.json", "/tmp/outside.json", "sub/inner.json"] {
            assert!(updater.destination(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn destination_resolves_a_missing_sets_folder_without_creating_it() {
        let parent = tempfile::tempdir().unwrap();
        let sets = parent.path().join("Sets");
        let updater = DatasetUpdater::new(&sets);
        assert!(updater.destination(LOCAL_NAME).is_ok());
        assert!(!sets.exists());
    }

    #[test]
    fn local_manifest_defaults_when_missing_or_malformed() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        assert_eq!(updater.get_local_manifest(), json!({"datasets": {}}));

        fs::write(updater.local_manifest_path(), b"[1, 2]").unwrap();
        assert_eq!(updater.get_local_manifest(), json!({"datasets": {}}));

        fs::write(updater.local_manifest_path(), b"{not json").unwrap();
        assert_eq!(updater.get_local_manifest(), json!({"datasets": {}}));
    }

    #[test]
    fn local_manifest_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let manifest =
            json!({"active_sets": ["MH3"], "datasets": {KEY: file_info(FILENAME, &hash())}});
        updater.save_local_manifest(&manifest).unwrap();
        assert_eq!(updater.get_local_manifest(), manifest);
        assert!(tmp_files(dir.path()).is_empty());
    }

    #[test]
    fn quote_component_matches_python_quote_with_empty_safe() {
        assert_eq!(quote_component("Cube - Powered"), "Cube%20-%20Powered");
        assert_eq!(quote_component("a_b.c-d~e"), "a_b.c-d~e");
        assert_eq!(quote_component("a/b"), "a%2Fb");
        assert_eq!(quote_component("é"), "%C3%A9");
    }

    fn assert_rejected(data: Value) {
        assert!(validate_dataset_payload(&data).is_err(), "{data}");
    }

    #[test]
    fn valid_payload_passes() {
        validate_dataset_payload(&base_data()).unwrap();
    }

    #[test]
    fn legacy_version_one_uses_date_range() {
        let mut data = base_data();
        data["meta"] = json!({"version": 1, "date_range": "2026-01-01->2026-01-02"});
        validate_dataset_payload(&data).unwrap();

        data["meta"]["date_range"] = json!("2026-01-02->2026-01-01");
        assert_rejected(data.clone());
        data["meta"]["date_range"] = json!("2026-01-01");
        assert_rejected(data);
    }

    #[test]
    fn whole_float_versions_are_accepted_and_booleans_are_not() {
        let mut data = base_data();
        data["meta"]["version"] = json!(2.0);
        validate_dataset_payload(&data).unwrap();

        data["meta"]["version"] = json!(true);
        assert_rejected(data.clone());
        data["meta"]["version"] = json!(4);
        assert_rejected(data);
    }

    #[test]
    fn reversed_or_malformed_dates_are_rejected() {
        let mut data = base_data();
        data["meta"]["end_date"] = json!("2025-12-31");
        assert_rejected(data.clone());

        data["meta"]["end_date"] = json!("2026-1-2");
        assert_rejected(data.clone());

        data["meta"]["end_date"] = json!("2026-02-30");
        assert_rejected(data);
    }

    #[test]
    fn game_count_must_be_a_non_negative_integer() {
        let mut data = base_data();
        data["meta"]["game_count"] = json!(0);
        validate_dataset_payload(&data).unwrap();

        data["meta"]["game_count"] = json!(5.0);
        assert_rejected(data.clone());
        data["meta"]["game_count"] = json!(-1);
        assert_rejected(data);
    }

    #[test]
    fn card_count_and_fields_are_checked() {
        let mut too_few = base_data();
        too_few["card_ratings"] = json!({"0": {"name": "A", "deck_colors": {"All Decks": {}}}});
        assert_rejected(too_few);

        let mut null_cmc = base_data();
        null_cmc["card_ratings"]["0"]["cmc"] = Value::Null;
        assert_rejected(null_cmc);

        let mut bad_colors = base_data();
        bad_colors["card_ratings"]["0"]["colors"] = json!([1]);
        assert_rejected(bad_colors);

        let mut no_all_decks = base_data();
        no_all_decks["card_ratings"]["0"]["deck_colors"] = json!({"WU": {"gihwr": 50}});
        assert_rejected(no_all_decks);

        let mut blank_name = base_data();
        blank_name["card_ratings"]["0"]["name"] = json!("");
        assert_rejected(blank_name);
    }

    #[test]
    fn color_ratings_must_be_finite_numbers() {
        let mut data = base_data();
        data["color_ratings"] = json!({"WU": "high"});
        assert_rejected(data.clone());
        data["color_ratings"] = json!([]);
        assert_rejected(data);
    }

    #[test]
    fn non_object_meta_is_rejected() {
        assert_rejected(json!({"meta": [], "card_ratings": {}}));
        assert_rejected(json!([]));
    }

    #[test]
    fn dataset_url_joins_base_and_quoted_name() {
        assert_eq!(
            dataset_url(FILENAME),
            format!("{REMOTE_DATASET_BASE_URL}MH3_PremierDraft_All_Data.json.gz")
        );
    }

    #[test]
    fn set_codes_are_compared_exactly() {
        let remote = json!({"active_sets": [" MH3"]});
        // Python compares the untrimmed key segment, so " MH3" is kept as written.
        let codes = active_set_codes(&remote).unwrap();
        assert!(codes.contains(" MH3"));
        assert!(!codes.contains("MH3"));
    }

    // --- HttpFetcher, over an injected HTTP layer ---

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    /// A reader that hands out at most `chunk` bytes per call, as a network
    /// stream does.
    struct Chunked {
        data: io::Cursor<Vec<u8>>,
        chunk: usize,
    }

    impl Read for Chunked {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let limit = buf.len().min(self.chunk);
            self.data.read(&mut buf[..limit])
        }
    }

    /// The injected HTTP layer: replies from a table of URL to body, and records
    /// each request with its timeout.
    #[derive(Clone)]
    struct FakeHttp {
        replies: Rc<RefCell<HashMap<String, Vec<u8>>>>,
        calls: Rc<RefCell<Vec<(String, Duration)>>>,
        chunk: usize,
    }

    impl FakeHttp {
        fn new() -> Self {
            Self {
                replies: Rc::default(),
                calls: Rc::default(),
                chunk: 7,
            }
        }

        fn reply(self, url: &str, body: Vec<u8>) -> Self {
            self.replies.borrow_mut().insert(url.to_owned(), body);
            self
        }

        /// The health report, the manifest and one compressed dataset.
        fn serving(manifest: Value, filename: &str, compressed: Vec<u8>) -> Self {
            Self::new()
                .reply(
                    &format!("{REMOTE_DATASET_BASE_URL}report.json"),
                    b"{}".to_vec(),
                )
                .reply(REMOTE_MANIFEST_URL, manifest.to_string().into_bytes())
                .reply(&dataset_url(filename), compressed)
        }

        fn call_count(&self) -> usize {
            self.calls.borrow().len()
        }
    }

    impl HttpGet for FakeHttp {
        fn get(&self, url: &str, timeout: Duration) -> Result<Box<dyn Read>, FetchError> {
            self.calls.borrow_mut().push((url.to_owned(), timeout));
            let body = self
                .replies
                .borrow()
                .get(url)
                .cloned()
                .ok_or_else(|| FetchError(format!("404 for {url}")))?;
            Ok(Box::new(Chunked {
                data: io::Cursor::new(body),
                chunk: self.chunk,
            }))
        }
    }

    /// Runs the sync through `fetcher` and returns the progress messages.
    fn sync_with(updater: &DatasetUpdater, fetcher: &HttpFetcher<FakeHttp>) -> Vec<String> {
        let mut messages = Vec::new();
        updater.sync_datasets(fetcher, &no_exclusions, &mut |message: &str| {
            messages.push(message.to_owned());
        });
        messages
    }

    fn manifest_for(filename: &str, hash: &str) -> Value {
        json!({"active_sets": ["MH3"], "datasets": {KEY: file_info(filename, hash)}})
    }

    /// Python: `test_sync_datasets_downloads_new_files`, over real fetching.
    #[test]
    fn http_fetcher_installs_a_verified_dataset() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let compressed = gzip(&payload());
        // Python lower-cases the manifest's hash before comparing.
        let hash = sha256_hex(&compressed).to_uppercase();
        let http = FakeHttp::serving(manifest_for(FILENAME, &hash), FILENAME, compressed);
        let fetcher = HttpFetcher::with_http(http.clone());

        let messages = sync_with(&updater, &fetcher);

        assert_eq!(fs::read(dir.path().join(LOCAL_NAME)).unwrap(), payload());
        assert_eq!(
            messages.last().map(String::as_str),
            Some("Datasets updated successfully.")
        );
        let timeouts: Vec<Duration> = http.calls.borrow().iter().map(|c| c.1).collect();
        assert_eq!(
            timeouts,
            [HEALTH_TIMEOUT, MANIFEST_TIMEOUT, DATASET_TIMEOUT]
        );
    }

    /// (failure, compressed bytes, manifest hash or `None` for the real one,
    /// compressed limit, decompressed limit)
    type DownloadFailure = (&'static str, Vec<u8>, Option<String>, usize, usize);

    /// Python: the `checksum`, `gzip`, `compressed_limit` and
    /// `decompressed_limit` cases of `test_failed_update_preserves_cache_and_manifest`.
    #[test]
    fn failed_update_preserves_cache_and_manifest_for_download_failures() {
        // (failure, compressed bytes, manifest hash or None for the real one,
        // compressed limit, decompressed limit)
        let good = gzip(&payload());
        let cases: Vec<DownloadFailure> = vec![
            (
                "checksum",
                good.clone(),
                Some("1".repeat(64)),
                MAX_COMPRESSED_BYTES,
                MAX_DATASET_BYTES,
            ),
            (
                "gzip",
                b"not gzip".to_vec(),
                None,
                MAX_COMPRESSED_BYTES,
                MAX_DATASET_BYTES,
            ),
            (
                "compressed_limit",
                good.clone(),
                None,
                10,
                MAX_DATASET_BYTES,
            ),
            (
                "decompressed_limit",
                good.clone(),
                None,
                MAX_COMPRESSED_BYTES,
                10,
            ),
        ];
        for (failure, compressed, hash, max_compressed, max_dataset) in cases {
            let dir = tempfile::tempdir().unwrap();
            let updater = DatasetUpdater::new(dir.path());
            let target = dir.path().join(LOCAL_NAME);
            fs::write(&target, payload()).unwrap();
            let old_info = json!({"filename": FILENAME, "hash": "0".repeat(64)});
            updater
                .save_local_manifest(&json!({"datasets": {KEY: old_info}}))
                .unwrap();
            let hash = hash.unwrap_or_else(|| sha256_hex(&compressed));
            let http = FakeHttp::serving(manifest_for(FILENAME, &hash), FILENAME, compressed);
            let fetcher = HttpFetcher::with_http(http).with_limits(max_compressed, max_dataset);

            let messages = sync_with(&updater, &fetcher);

            assert_eq!(fs::read(&target).unwrap(), payload(), "{failure}");
            assert_eq!(
                updater.get_local_manifest()["datasets"][KEY],
                old_info,
                "{failure}"
            );
            assert!(tmp_files(dir.path()).is_empty(), "{failure}");
            assert!(
                messages.contains(&"Skipped 1 dataset update(s). Kept cached data.".to_owned()),
                "{failure}: {messages:?}"
            );
        }
    }

    /// The error each download failure reports, called directly.
    #[test]
    fn fetch_dataset_payload_reports_each_failure() {
        let compressed = gzip(&payload());
        let url = dataset_url(FILENAME);
        let fetch = |bytes: Vec<u8>, hash: &str, limits: (usize, usize)| {
            HttpFetcher::with_http(FakeHttp::new().reply(&url, bytes))
                .with_limits(limits.0, limits.1)
                .fetch_dataset_payload(&url, hash)
        };
        let ok_hash = sha256_hex(&compressed);
        let big = (MAX_COMPRESSED_BYTES, MAX_DATASET_BYTES);

        assert_eq!(fetch(compressed.clone(), &ok_hash, big).unwrap(), payload());
        assert_eq!(
            fetch(compressed.clone(), &"1".repeat(64), big)
                .unwrap_err()
                .0,
            "Dataset SHA-256 checksum mismatch"
        );
        assert_eq!(
            fetch(compressed.clone(), &ok_hash, (10, big.1))
                .unwrap_err()
                .0,
            "Compressed dataset exceeds size limit"
        );
        assert_eq!(
            fetch(compressed.clone(), &ok_hash, (big.0, 10))
                .unwrap_err()
                .0,
            "Decompressed dataset exceeds size limit"
        );
        // Not gzip, with a matching checksum: the error is the decompressor's.
        let junk = b"not gzip".to_vec();
        assert!(fetch(junk.clone(), &sha256_hex(&junk), big).is_err());
        // A truncated archive is an error too.
        let cut = compressed[..compressed.len() / 2].to_vec();
        assert!(fetch(cut.clone(), &sha256_hex(&cut), big).is_err());
        // An unreachable URL is an error.
        let missing = HttpFetcher::with_http(FakeHttp::new());
        assert!(missing.fetch_dataset_payload(&url, &ok_hash).is_err());
    }

    /// The limits are inclusive: a download or payload of exactly the limit passes,
    /// one byte more is rejected.
    #[test]
    fn size_limits_are_exact() {
        let compressed = gzip(&payload());
        let url = dataset_url(FILENAME);
        let hash = sha256_hex(&compressed);
        let run = |max_compressed: usize, max_dataset: usize| {
            HttpFetcher::with_http(FakeHttp::new().reply(&url, compressed.clone()))
                .with_limits(max_compressed, max_dataset)
                .fetch_dataset_payload(&url, &hash)
        };
        let (c, d) = (compressed.len(), payload().len());
        assert!(run(c, d).is_ok());
        assert!(run(c - 1, d).is_err());
        assert!(run(c, d - 1).is_err());
    }

    /// Python's `GzipFile` reads every member of a concatenated archive.
    #[test]
    fn multi_member_gzip_is_read_whole() {
        let data = payload();
        let (first, second) = data.split_at(data.len() / 2);
        let mut compressed = gzip(first);
        compressed.extend(gzip(second));
        let url = dataset_url(FILENAME);
        let fetcher = HttpFetcher::with_http(FakeHttp::new().reply(&url, compressed.clone()));
        let payload = fetcher
            .fetch_dataset_payload(&url, &sha256_hex(&compressed))
            .unwrap();
        assert_eq!(payload, data);
    }

    /// Python: `test_cube_filename_is_supported`.
    #[test]
    fn http_fetcher_quotes_cube_filenames() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let key = "Cube - Powered_PremierDraft_All";
        let filename = format!("{key}_Data.json.gz");
        let compressed = gzip(&payload());
        let manifest = json!({
            "active_sets": ["Cube - Powered"],
            "datasets": {key: file_info(&filename, &sha256_hex(&compressed))},
        });
        let http = FakeHttp::serving(manifest, &filename, compressed);
        let fetcher = HttpFetcher::with_http(http.clone());

        sync_with(&updater, &fetcher);

        let local = filename.strip_suffix(".gz").unwrap();
        assert_eq!(fs::read(dir.path().join(local)).unwrap(), payload());
        let last = http.calls.borrow().last().unwrap().0.clone();
        assert!(last.contains("Cube%20-%20Powered"), "{last}");
    }

    /// Python: `test_rejected_dataset_does_not_block_other_updates`, with the real
    /// checksum check rejecting the first dataset.
    #[test]
    fn bad_checksum_does_not_block_other_updates() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let compressed = gzip(&payload());
        let other_key = "MH3_Sealed_All";
        let other_filename = format!("{other_key}_Data.json.gz");
        let manifest = json!({
            "active_sets": ["MH3"],
            "datasets": {
                KEY: file_info(FILENAME, &"1".repeat(64)),
                other_key: file_info(&other_filename, &sha256_hex(&compressed)),
            },
        });
        let http = FakeHttp::serving(manifest, FILENAME, compressed.clone())
            .reply(&dataset_url(&other_filename), compressed);
        let fetcher = HttpFetcher::with_http(http);

        sync_with(&updater, &fetcher);

        assert!(!dir.path().join(LOCAL_NAME).exists());
        assert_eq!(
            fs::read(dir.path().join(format!("{other_key}_Data.json"))).unwrap(),
            payload()
        );
        let manifest = updater.get_local_manifest();
        let installed: Vec<&String> = manifest["datasets"].as_object().unwrap().keys().collect();
        assert_eq!(installed, [other_key]);
    }

    #[test]
    fn http_fetcher_json_errors_are_fetch_errors() {
        let url = "https://example.invalid/x.json";
        let fetcher = HttpFetcher::with_http(
            FakeHttp::new()
                .reply(url, b"{\"a\": 1}".to_vec())
                .reply("https://example.invalid/bad", b"not json".to_vec()),
        );
        assert_eq!(
            fetcher.fetch_json(url, MANIFEST_TIMEOUT).unwrap(),
            json!({"a": 1})
        );
        assert!(
            fetcher
                .fetch_json("https://example.invalid/bad", MANIFEST_TIMEOUT)
                .is_err()
        );
        assert!(
            fetcher
                .fetch_json("https://example.invalid/none", MANIFEST_TIMEOUT)
                .is_err()
        );
    }

    /// Python: `test_sync_datasets_skips_existing_hashes`: no download request.
    #[test]
    fn http_fetcher_sync_skips_current_files() {
        let dir = tempfile::tempdir().unwrap();
        let updater = DatasetUpdater::new(dir.path());
        let compressed = gzip(&payload());
        let hash = sha256_hex(&compressed);
        fs::write(dir.path().join(LOCAL_NAME), payload()).unwrap();
        updater
            .save_local_manifest(&json!({"datasets": {KEY: file_info(FILENAME, &hash)}}))
            .unwrap();
        let http = FakeHttp::serving(manifest_for(FILENAME, &hash), FILENAME, compressed);
        let fetcher = HttpFetcher::with_http(http.clone());

        sync_with(&updater, &fetcher);

        assert_eq!(http.call_count(), 2);
    }
}
