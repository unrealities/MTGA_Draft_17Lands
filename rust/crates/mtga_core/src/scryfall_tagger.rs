//! Port of `src/scryfall_tagger.py`: harvests community card tags from the
//! Scryfall Oracle Tags (otag) project, with a per-set cache.
//!
//! Differences from Python:
//! - HTTP goes through [`SeventeenlandsFetcher`] (the same one-method trait the
//!   17Lands client uses, so [`UreqFetcher`] is the real one). Tests use a fake.
//! - `requests.get` raises `RequestException` for transport failures, which
//!   Python retries and then drops quietly. [`FetchError`] is the same case
//!   here. A failure that is not a `RequestException` (for example a body that
//!   is not JSON) still reaches the caller's error list, as in Python.
//!   `tests/test_scryfall_tagger.py::test_harvest_set_tags_api_error` makes
//!   `requests.get` raise a bare `Exception`; the Rust test feeds an invalid
//!   body instead, which takes the same path (an error message in `errors`).
//! - The `time.sleep` calls are [`Delays`], so tests set them to zero.
//! - The cache folder is passed in (`Temp/RawCache`, i.e.
//!   [`Paths::raw_cache_folder`]) instead of being built from `BASE_DIR`.
//! - The cache file is written with Python's layout (4-space indent, ASCII
//!   only). A cache that is valid JSON but not a `{name: [tags]}` map is
//!   treated like a corrupt cache and refetched; Python would return it as is.
//! - [`ScryfallTagger::harvest_set_tags`] returns
//!   `(IndexMap<name, tags>, Vec<error message>)`, as Python's tuple.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use indexmap::IndexMap;
use serde_json::Value;

use crate::seventeenlands::{
    FetchError, HttpResponse, ProgressCallback, SeventeenlandsFetcher, UreqFetcher,
};
use crate::utils::is_cache_stale;

/// Python `ScryfallTagger.BASE_URL`.
pub const BASE_URL: &str = "https://api.scryfall.com/cards/search";

/// Python `ScryfallTagger.HEADERS`.
pub const HEADERS: &[(&str, &str)] = &[
    ("User-Agent", "MTGADraftTool/5.0 (Educational Tool)"),
    ("Accept", "application/json"),
];

/// Python `ScryfallTagger.TAG_QUERIES`, in order.
pub const TAG_QUERIES: &[(&str, &str)] = &[
    (
        "removal",
        "otag:removal OR otag:board-wipe OR otag:pacifism OR otag:counterspell OR otag:bounce OR otag:edict OR otag:burn",
    ),
    ("combat_trick", "otag:combat-trick OR otag:pump-spell"),
    ("enhancement", "otag:aura OR otag:equipment OR otag:vehicle"),
    (
        "fixing_ramp",
        "otag:mana-fixing OR otag:fetchland OR otag:mana-dork OR otag:mana-rock OR otag:treasure OR otag:ramp",
    ),
    (
        "card_advantage",
        "otag:card-draw OR otag:card-selection OR otag:recursion OR otag:tutor OR otag:cantrip OR kw:investigate OR kw:surveil",
    ),
    (
        "evasion",
        "otag:evasion OR kw:flying OR kw:menace OR kw:trample",
    ),
    ("mana_sink", "otag:mana-sink"),
    ("token_maker", "otag:token-generator"),
    ("lifegain", "otag:lifegain OR kw:lifelink"),
    (
        "protection",
        "otag:hexproof-granter OR otag:indestructible-granter OR otag:protection-spell OR otag:blink OR otag:flicker",
    ),
    (
        "hate",
        "otag:graveyard-hate OR otag:artifact-destruction OR otag:enchantment-destruction",
    ),
];

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const CACHE_MAX_AGE_HOURS: u64 = 12;

/// The pauses Python spends in `time.sleep`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delays {
    /// After each tag query (0.5 s).
    pub between_queries: Duration,
    /// After a 429 answer (3 s).
    pub rate_limit_backoff: Duration,
    /// After a failed request (2 s).
    pub retry_backoff: Duration,
    /// Between result pages (0.1 s).
    pub between_pages: Duration,
}

impl Default for Delays {
    fn default() -> Self {
        Self {
            between_queries: Duration::from_millis(500),
            rate_limit_backoff: Duration::from_secs(3),
            retry_backoff: Duration::from_secs(2),
            between_pages: Duration::from_millis(100),
        }
    }
}

impl Delays {
    /// No pauses; for tests.
    pub const NONE: Delays = Delays {
        between_queries: Duration::ZERO,
        rate_limit_backoff: Duration::ZERO,
        retry_backoff: Duration::ZERO,
        between_pages: Duration::ZERO,
    };
}

/// Card name to the tags found for it.
pub type CardTags = IndexMap<String, Vec<String>>;

/// Python `ScryfallTagger`.
pub struct ScryfallTagger {
    cache_dir: PathBuf,
    fetcher: Box<dyn SeventeenlandsFetcher>,
    pub delays: Delays,
}

impl ScryfallTagger {
    /// Python `ScryfallTagger()`: creates the cache folder if it is missing.
    pub fn new(cache_dir: impl Into<PathBuf>, fetcher: Box<dyn SeventeenlandsFetcher>) -> Self {
        let cache_dir = cache_dir.into();
        if let Err(error) = fs::create_dir_all(&cache_dir) {
            log::warn!("Could not create Scryfall cache directory: {error}");
        }
        Self {
            cache_dir,
            fetcher,
            delays: Delays::default(),
        }
    }

    /// [`ScryfallTagger::new`] with the real HTTP client.
    pub fn with_http(cache_dir: impl Into<PathBuf>) -> Self {
        Self::new(cache_dir, Box::new(UreqFetcher))
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Python `harvest_set_tags`: queries Scryfall for the tags of one set.
    /// `progress_callback` gets `(message, 100)` as in Python.
    pub fn harvest_set_tags(
        &self,
        set_code: &str,
        mut progress_callback: Option<ProgressCallback<'_>>,
    ) -> (CardTags, Vec<String>) {
        if set_code.to_uppercase().contains("CUBE") {
            log::info!("Skipping Scryfall community tags for {set_code} to prevent API abuse.");
            if let Some(callback) = progress_callback.as_mut() {
                callback("Skipping tags for Cube...", 100);
            }
            return (CardTags::new(), Vec::new());
        }

        let safe_set_code = set_code.to_lowercase().replace(' ', "");
        let cache_path = self
            .cache_dir
            .join(format!("{safe_set_code}_scryfall_tags.json"));

        // 1. Check the cache.
        if !is_cache_stale(&cache_path, CACHE_MAX_AGE_HOURS) {
            match fs::read_to_string(&cache_path)
                .ok()
                .and_then(|text| serde_json::from_str::<CardTags>(&text).ok())
            {
                Some(cached) if !cached.is_empty() => {
                    log::info!("Using cached Scryfall tags for {set_code}");
                    return (cached, Vec::new());
                }
                // Empty or corrupt cache: fetch again.
                _ => {}
            }
        }

        // 2. Fetch from Scryfall.
        log::info!("Harvesting Scryfall tags for {set_code} from network...");
        let mut card_tags = CardTags::new();
        let total_tags = TAG_QUERIES.len();
        let mut error_msgs = Vec::new();

        for (i, (tag_name, query_string)) in TAG_QUERIES.iter().enumerate() {
            if let Some(callback) = progress_callback.as_mut() {
                callback(
                    &format!("Harvesting Tags: '{tag_name}' ({}/{total_tags})", i + 1),
                    100,
                );
            }

            let q = format!("set:{set_code} ({query_string})");
            log::info!("Querying Scryfall: {q}");

            if let Err(message) = self.fetch_and_map_tags(&q, tag_name, &mut card_tags) {
                log::error!(
                    "Failed to harvest Scryfall tag '{tag_name}' for {set_code}: {message}"
                );
                error_msgs.push(message);
            }

            // Scryfall allows 10 requests a second, but a 429 means stop; the
            // pause keeps well below the ceiling.
            thread::sleep(self.delays.between_queries);
        }

        // 3. Save to the cache.
        if !card_tags.is_empty()
            && let Err(error) = write_cache(&cache_path, &card_tags)
        {
            log::error!("Failed to write Scryfall tags cache: {error}");
        }

        (card_tags, error_msgs)
    }

    /// Python `_fetch_and_map_tags`: follows the pagination and adds each card
    /// to `card_tags` under `tag_name`. `Err` is Python's uncaught exception
    /// (an answer that is not valid JSON).
    pub fn fetch_and_map_tags(
        &self,
        query: &str,
        tag_name: &str,
        card_tags: &mut CardTags,
    ) -> Result<(), String> {
        let mut url = Some(format!("{BASE_URL}?q={}", quote(query)));

        while let Some(current) = url.take() {
            let mut retries = 3;
            let mut response: Option<HttpResponse> = None;
            let mut success = false;

            while retries > 0 {
                match self.fetcher.get(&current, HEADERS, REQUEST_TIMEOUT) {
                    Ok(answer) => {
                        if answer.status == 429 {
                            log::warn!("Scryfall 429 Rate Limit hit. Backing off for 3s...");
                            response = Some(answer);
                            thread::sleep(self.delays.rate_limit_backoff);
                            retries -= 1;
                            continue;
                        }
                        // raise_for_status() for anything but 404.
                        if answer.status != 404 && answer.status >= 400 {
                            log::warn!(
                                "Network issue querying Scryfall (HTTP error {}). Retries left: {}",
                                answer.status,
                                retries - 1
                            );
                            response = Some(answer);
                            retries -= 1;
                            thread::sleep(self.delays.retry_backoff);
                            continue;
                        }
                        response = Some(answer);
                        success = true;
                        break;
                    }
                    Err(FetchError(message)) => {
                        log::warn!(
                            "Network issue querying Scryfall ({message}). Retries left: {}",
                            retries - 1
                        );
                        retries -= 1;
                        thread::sleep(self.delays.retry_backoff);
                    }
                }
            }

            let Some(response) = response.filter(|_| success) else {
                break;
            };

            if response.status == 404 {
                log::info!("Scryfall returned 0 results (404) for query: {query}");
                break;
            }

            let data: Value = serde_json::from_slice(&response.body).map_err(|e| e.to_string())?;
            if let Some(cards) = data.get("data").and_then(Value::as_array) {
                for card in cards {
                    let name = card
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .replace("///", "//");
                    let tags = card_tags.entry(name).or_default();
                    if !tags.iter().any(|t| t == tag_name) {
                        tags.push(tag_name.to_owned());
                    }
                }
            }

            url = data
                .get("next_page")
                .and_then(Value::as_str)
                .filter(|next| !next.is_empty())
                .map(str::to_owned);
            if url.is_some() {
                thread::sleep(self.delays.between_pages);
            }
        }
        Ok(())
    }
}

/// Python `requests.utils.quote(text)`: percent-encodes everything except
/// letters, digits, `_.-~` and `/`.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `json.dump(card_tags, f, indent=4)`.
fn write_cache(path: &Path, card_tags: &CardTags) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut buf, formatter);
    serde::Serialize::serialize(card_tags, &mut serializer)?;
    let text = String::from_utf8_lossy(&buf);
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            escaped.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                escaped.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    let mut file = fs::File::create(path)?;
    file.write_all(escaped.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};

    type Handler = dyn Fn(&str) -> Result<HttpResponse, FetchError> + Send + Sync;

    /// Records every URL and answers with `handler`.
    struct FakeFetcher {
        urls: Arc<Mutex<Vec<String>>>,
        handler: Box<Handler>,
    }

    impl SeventeenlandsFetcher for FakeFetcher {
        fn get(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
            _timeout: Duration,
        ) -> Result<HttpResponse, FetchError> {
            self.urls.lock().unwrap().push(url.to_owned());
            (self.handler)(url)
        }
    }

    fn json_response(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            body: body.as_bytes().to_vec(),
        }
    }

    fn status_response(status: u16) -> HttpResponse {
        HttpResponse {
            status,
            body: Vec::new(),
        }
    }

    fn tagger(
        dir: &Path,
        handler: impl Fn(&str) -> Result<HttpResponse, FetchError> + Send + Sync + 'static,
    ) -> (ScryfallTagger, Arc<Mutex<Vec<String>>>) {
        let urls = Arc::new(Mutex::new(Vec::new()));
        let fetcher = FakeFetcher {
            urls: Arc::clone(&urls),
            handler: Box::new(handler),
        };
        let mut tagger = ScryfallTagger::new(dir.join("RawCache"), Box::new(fetcher));
        tagger.delays = Delays::NONE;
        (tagger, urls)
    }

    /// tests/test_scryfall_tagger.py::test_harvest_set_tags_cube, and the cube
    /// cases of tests/test_file_extractor.py (unpacking, case insensitivity).
    #[test]
    fn test_harvest_set_tags_cube() {
        let dir = tempfile::tempdir().unwrap();
        let (tagger, urls) = tagger(dir.path(), |_| panic!("no request for a cube"));
        for code in ["CUBE", "CUBE-POWERED", "arena_cube"] {
            let mut messages = Vec::new();
            let mut callback = |msg: &str, value: u32| messages.push((msg.to_owned(), value));
            let (tags, errors) = tagger.harvest_set_tags(code, Some(&mut callback));
            assert!(tags.is_empty());
            assert!(errors.is_empty());
            assert_eq!(messages, [("Skipping tags for Cube...".to_owned(), 100)]);
        }
        assert!(urls.lock().unwrap().is_empty());
    }

    /// tests/test_scryfall_tagger.py::test_harvest_set_tags_cache_hit
    #[test]
    fn test_harvest_set_tags_cache_hit() {
        let dir = tempfile::tempdir().unwrap();
        let (tagger, urls) = tagger(dir.path(), |_| panic!("cache hit must not fetch"));
        fs::write(
            tagger.cache_dir().join("m10_scryfall_tags.json"),
            r#"{"Lightning Bolt": ["removal"]}"#,
        )
        .unwrap();
        let (tags, errors) = tagger.harvest_set_tags("M10", None);
        assert_eq!(tags["Lightning Bolt"], ["removal"]);
        assert_eq!(tags.len(), 1);
        assert!(errors.is_empty());
        assert!(urls.lock().unwrap().is_empty());
    }

    /// tests/test_scryfall_tagger.py::test_harvest_set_tags_api_fetch
    #[test]
    fn test_harvest_set_tags_api_fetch() {
        let dir = tempfile::tempdir().unwrap();
        let (tagger, urls) = tagger(dir.path(), |url| {
            if url.contains("removal") {
                Ok(json_response(
                    r#"{"data": [{"name": "Lightning Bolt"}], "next_page": null}"#,
                ))
            } else {
                Ok(status_response(404))
            }
        });
        let mut messages = Vec::new();
        let mut callback = |msg: &str, value: u32| messages.push((msg.to_owned(), value));
        let (tags, errors) = tagger.harvest_set_tags("M10", Some(&mut callback));
        assert_eq!(tags["Lightning Bolt"], ["removal"]);
        assert!(errors.is_empty());
        assert_eq!(urls.lock().unwrap().len(), TAG_QUERIES.len());
        assert_eq!(messages[0].0, "Harvesting Tags: 'removal' (1/11)");
        assert_eq!(messages.len(), TAG_QUERIES.len());
        // The result was cached, with Python's layout.
        let cached = fs::read_to_string(tagger.cache_dir().join("m10_scryfall_tags.json")).unwrap();
        assert_eq!(
            cached,
            "{\n    \"Lightning Bolt\": [\n        \"removal\"\n    ]\n}"
        );
    }

    /// tests/test_scryfall_tagger.py::test_harvest_set_tags_api_error: Python
    /// raises a bare `Exception` from `requests.get`; here the answer is not
    /// JSON, which also escapes the retry loop and reaches `errors`.
    #[test]
    fn test_harvest_set_tags_api_error() {
        let dir = tempfile::tempdir().unwrap();
        let (tagger, _) = tagger(dir.path(), |_| Ok(json_response("API Error")));
        let (tags, errors) = tagger.harvest_set_tags("M10", None);
        assert!(tags.is_empty());
        assert_eq!(errors.len(), TAG_QUERIES.len());
        assert!(!errors[0].is_empty());
        assert!(!tagger.cache_dir().join("m10_scryfall_tags.json").exists());
    }

    #[test]
    fn transport_errors_are_retried_then_dropped_quietly() {
        let dir = tempfile::tempdir().unwrap();
        let (tagger, urls) = tagger(dir.path(), |_| Err(FetchError("boom".into())));
        let (tags, errors) = tagger.harvest_set_tags("M10", None);
        assert!(tags.is_empty());
        assert!(errors.is_empty());
        // Three attempts per query.
        assert_eq!(urls.lock().unwrap().len(), 3 * TAG_QUERIES.len());
    }

    #[test]
    fn rate_limit_and_server_errors_use_up_the_retries() {
        let dir = tempfile::tempdir().unwrap();
        for status in [429, 500] {
            let (tagger, urls) = tagger(dir.path(), move |_| Ok(status_response(status)));
            let mut tags = CardTags::new();
            tagger
                .fetch_and_map_tags("q", "removal", &mut tags)
                .unwrap();
            assert!(tags.is_empty());
            assert_eq!(urls.lock().unwrap().len(), 3, "status {status}");
        }
    }

    #[test]
    fn a_retry_can_recover() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Arc::new(Mutex::new(0));
        let counter = Arc::clone(&calls);
        let (tagger, _) = tagger(dir.path(), move |_| {
            let mut n = counter.lock().unwrap();
            *n += 1;
            if *n == 1 {
                Ok(status_response(429))
            } else {
                Ok(json_response(r#"{"data": [{"name": "Shock"}]}"#))
            }
        });
        let mut tags = CardTags::new();
        tagger
            .fetch_and_map_tags("q", "removal", &mut tags)
            .unwrap();
        assert_eq!(tags["Shock"], ["removal"]);
    }

    #[test]
    fn pagination_follows_next_page_and_dedupes_tags() {
        let dir = tempfile::tempdir().unwrap();
        let (tagger, urls) = tagger(dir.path(), |url| {
            if url.contains("page2") {
                Ok(json_response(
                    r#"{"data": [{"name": "Dusk /// Dawn"}, {"name": "Shock"}]}"#,
                ))
            } else {
                Ok(json_response(
                    r#"{"data": [{"name": "Shock"}], "next_page": "https://example.test/page2"}"#,
                ))
            }
        });
        let mut tags = CardTags::new();
        tagger
            .fetch_and_map_tags("q", "removal", &mut tags)
            .unwrap();
        tagger
            .fetch_and_map_tags("q", "removal", &mut tags)
            .unwrap();
        tagger
            .fetch_and_map_tags("q", "evasion", &mut tags)
            .unwrap();
        assert_eq!(tags["Shock"], ["removal", "evasion"]);
        assert_eq!(tags["Dusk // Dawn"], ["removal", "evasion"]);
        assert_eq!(urls.lock().unwrap()[1], "https://example.test/page2");
    }

    #[test]
    fn query_is_percent_encoded_like_requests_quote() {
        assert_eq!(
            quote("set:m10 (otag:a OR kw:b)"),
            "set%3Am10%20%28otag%3Aa%20OR%20kw%3Ab%29"
        );
        assert_eq!(quote("a/b_c.d-e~f"), "a/b_c.d-e~f");
        let dir = tempfile::tempdir().unwrap();
        let (tagger, urls) = tagger(dir.path(), |_| Ok(status_response(404)));
        let _ = tagger.harvest_set_tags("M10", None);
        assert!(
            urls.lock().unwrap()[0].starts_with(
                "https://api.scryfall.com/cards/search?q=set%3AM10%20%28otag%3Aremoval"
            )
        );
    }

    #[test]
    fn stale_or_corrupt_caches_are_refetched() {
        let dir = tempfile::tempdir().unwrap();
        let (tagger, urls) = tagger(dir.path(), |_| {
            Ok(json_response(r#"{"data": [{"name": "Shock"}]}"#))
        });
        let cache = tagger.cache_dir().join("m10_scryfall_tags.json");

        fs::write(&cache, "{not json").unwrap();
        let (tags, _) = tagger.harvest_set_tags("M10", None);
        assert!(tags.contains_key("Shock"));

        // Make the (now valid) cache 13 hours old.
        let old = SystemTime::now() - Duration::from_secs(13 * 3600);
        fs::File::options()
            .write(true)
            .open(&cache)
            .unwrap()
            .set_modified(old)
            .unwrap();
        urls.lock().unwrap().clear();
        let _ = tagger.harvest_set_tags("M10", None);
        assert_eq!(urls.lock().unwrap().len(), TAG_QUERIES.len());

        // An empty cache is not a hit either.
        fs::write(&cache, "{}").unwrap();
        urls.lock().unwrap().clear();
        let _ = tagger.harvest_set_tags("M10", None);
        assert_eq!(urls.lock().unwrap().len(), TAG_QUERIES.len());
    }

    #[test]
    fn set_code_is_lowercased_and_stripped_for_the_cache_name() {
        let dir = tempfile::tempdir().unwrap();
        let (tagger, _) = tagger(dir.path(), |_| {
            Ok(json_response(r#"{"data": [{"name": "Shock"}]}"#))
        });
        let _ = tagger.harvest_set_tags("Ab C", None);
        assert!(tagger.cache_dir().join("abc_scryfall_tags.json").exists());
    }
}
