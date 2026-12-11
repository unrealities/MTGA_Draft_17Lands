//! Port of the client tests in `tests/test_seventeenlands.py`: request URLs,
//! query parameters, headers, HTTP status handling, the draft-record lookup,
//! the raw cache, and the color-ratings parsing.
//!
//! Python's mocked `requests` session becomes [`FakeFetcher`]: it replays
//! canned replies in order and records every request, so nothing touches the
//! network. Test names follow the Python ones where there is a match.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::{self, File};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use indexmap::IndexMap;
use mtga_core::seventeenlands::{
    DEFAULT_COLOR_THRESHOLD, FetchError, HttpResponse, LegacyCardRatings, SeventeenLandsError,
    Seventeenlands, SeventeenlandsFetcher,
};
use serde_json::{Value, json};

/// Python: `Seventeenlands.HEADERS["User-Agent"]`.
const USER_AGENT: &str =
    "MTGADraftTool/3.38 (Educational Tool; https://github.com/unrealities/MTGA_Draft_17Lands)";

/// The cache file the Python tests use for `OTJ` / `PremierDraft` / `ALL_TIME` / `All`.
const OTJ_CACHE: &str = "otj_premierdraft_all_time_all_all_v2.json";

type Reply = Result<HttpResponse, FetchError>;

/// One request the client made.
#[derive(Debug, Clone, PartialEq)]
struct Request {
    url: String,
    headers: Vec<(String, String)>,
    timeout: Duration,
}

type RequestLog = Rc<RefCell<Vec<Request>>>;

/// Replays `replies` in order and logs each request. Asking for more replies
/// than were queued is a transport error.
struct FakeFetcher {
    replies: Rc<RefCell<VecDeque<Reply>>>,
    requests: RequestLog,
}

impl SeventeenlandsFetcher for FakeFetcher {
    fn get(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<HttpResponse, FetchError> {
        self.requests.borrow_mut().push(Request {
            url: url.to_owned(),
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            timeout,
        });
        self.replies
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Err(FetchError(format!("no reply queued for {url}"))))
    }
}

/// A client on `dir` with no throttle pause, plus its request log.
fn client(dir: &Path, replies: Vec<Reply>) -> (Seventeenlands, RequestLog) {
    let requests: RequestLog = Rc::new(RefCell::new(Vec::new()));
    let fetcher = FakeFetcher {
        replies: Rc::new(RefCell::new(replies.into())),
        requests: Rc::clone(&requests),
    };
    let mut seventeenlands = Seventeenlands::new(dir, Box::new(fetcher));
    seventeenlands.throttle = Duration::ZERO;
    (seventeenlands, requests)
}

fn json_reply(body: &Value) -> Reply {
    Ok(HttpResponse {
        status: 200,
        body: serde_json::to_vec(body).expect("serializes"),
    })
}

fn status_reply(status: u16) -> Reply {
    Ok(HttpResponse {
        status,
        body: Vec::new(),
    })
}

fn raw_reply(body: &[u8]) -> Reply {
    Ok(HttpResponse {
        status: 200,
        body: body.to_vec(),
    })
}

fn url_of(requests: &RequestLog, index: usize) -> String {
    requests.borrow()[index].url.clone()
}

/// Makes a file look older than the 12-hour cache limit.
fn make_stale(path: &Path) {
    File::options()
        .write(true)
        .open(path)
        .expect("cache file exists")
        .set_modified(SystemTime::now() - Duration::from_secs(13 * 3600))
        .expect("mtime set");
}

// --- Request URLs --------------------------------------------------------

#[test]
fn build_card_ratings_url() {
    // Python: test_build_card_ratings_url
    let url = Seventeenlands::build_card_ratings_url(
        "TLA",
        "PremierDraft",
        "ALL_TIME",
        "All",
        "All Decks",
    );
    assert_eq!(
        url,
        "https://www.17lands.com/api/card_data?expansion=TLA&event_type=PremierDraft&time_period=ALL_TIME"
    );
}

#[test]
fn build_card_ratings_url_adds_user_group_before_colors() {
    // Python appends user_group first, then colors (unlike _fetch_archetype_with_cache).
    let url =
        Seventeenlands::build_card_ratings_url("TLA", "PremierDraft", "ALL_TIME", "Top", "WU");
    assert_eq!(
        url,
        "https://www.17lands.com/api/card_data?expansion=TLA&event_type=PremierDraft&time_period=ALL_TIME&user_group=Top&colors=WU"
    );
}

#[test]
fn build_card_ratings_url_sends_color_all_as_is() {
    // Python only skips "All Decks" here, so color "All" becomes colors=All.
    let url =
        Seventeenlands::build_card_ratings_url("TLA", "PremierDraft", "ALL_TIME", "All", "All");
    assert!(url.ends_with("&colors=All"), "{url}");
}

// --- download_card_ratings -----------------------------------------------

#[test]
fn download_card_ratings_reads_the_wrapped_payload() {
    // Python: test_download_card_ratings
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(
        dir.path(),
        vec![json_reply(&json!({
            "copyright": "(c) 2026 17Lands LLC",
            "notes": "usage notes",
            "data": [{
                "name": "Test Card",
                "url": "/static/images/cards/test_card.jpg",
                "ever_drawn_win_rate": 0.6,
                "avg_seen": 2.5,
                "drawn_improvement_win_rate": 0.05,
                "drawn_game_count": 1000,
            }],
        }))],
    );
    let mut card_data = IndexMap::new();

    client
        .download_card_ratings(
            "TLA",
            "All Decks",
            "PremierDraft",
            "ALL_TIME",
            "All",
            &mut card_data,
        )
        .unwrap();

    let card = &card_data["Test Card"];
    assert_eq!(
        card.image,
        ["https://www.17lands.com/static/images/cards/test_card.jpg"]
    );
    assert_eq!(card.ratings.len(), 1);
    assert_eq!(requests.borrow().len(), 1);
    // The old /card_ratings/data route ignores the filters; hit /api/card_data
    // with its event_type param, and no `format` param.
    assert_eq!(
        url_of(&requests, 0),
        "https://www.17lands.com/api/card_data?expansion=TLA&event_type=PremierDraft&time_period=ALL_TIME"
    );
}

#[test]
fn download_card_ratings_sends_colors_and_user_group_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(dir.path(), vec![json_reply(&json!({"data": []}))]);
    let mut card_data = IndexMap::new();

    client
        .download_card_ratings(
            "TLA",
            "WU",
            "PremierDraft",
            "ALL_TIME",
            "Top",
            &mut card_data,
        )
        .unwrap();

    assert_eq!(
        url_of(&requests, 0),
        "https://www.17lands.com/api/card_data?expansion=TLA&event_type=PremierDraft&time_period=ALL_TIME&colors=WU&user_group=Top"
    );
}

#[test]
fn download_card_ratings_encodes_params_like_requests() {
    // Python sends `params=`, which urlencodes spaces as `+`.
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(dir.path(), vec![json_reply(&json!([]))]);
    let mut card_data = IndexMap::new();

    client
        .download_card_ratings(
            "Cube - Powered",
            "All Decks",
            "PremierDraft",
            "ALL_TIME",
            "All",
            &mut card_data,
        )
        .unwrap();

    assert!(
        url_of(&requests, 0)
            .ends_with("?expansion=Cube+-+Powered&event_type=PremierDraft&time_period=ALL_TIME")
    );
}

#[test]
fn download_card_ratings_raises_on_http_error_and_leaves_ratings_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(dir.path(), vec![status_reply(500)]);
    let mut card_data = IndexMap::new();
    card_data.insert("Existing Card".to_owned(), LegacyCardRatings::default());

    let error = client
        .download_card_ratings(
            "TLA",
            "All Decks",
            "PremierDraft",
            "ALL_TIME",
            "All",
            &mut card_data,
        )
        .unwrap_err();

    assert!(matches!(error, SeventeenLandsError::Status(500)));
    assert_eq!(card_data.len(), 1);
}

// --- download_color_ratings ----------------------------------------------

#[test]
fn download_color_ratings_returns_win_rates_and_game_count() {
    // Python: test_download_color_ratings
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(
        dir.path(),
        vec![json_reply(&json!([
            {"short_name": "W", "is_summary": false, "games": 6000, "wins": 3000},
            {"color_name": "All Decks", "is_summary": true, "games": 10000},
        ]))],
    );

    let (ratings, game_count) = client
        .download_color_ratings(
            "TLA",
            "PremierDraft",
            "ALL_TIME",
            "All",
            DEFAULT_COLOR_THRESHOLD,
            None,
        )
        .unwrap();

    assert_eq!(ratings["W"], 50.0);
    assert_eq!(game_count, 10000);
    assert_eq!(requests.borrow().len(), 1);
    assert_eq!(
        url_of(&requests, 0),
        "https://www.17lands.com/color_ratings/data?expansion=TLA&event_type=PremierDraft&time_period=ALL_TIME&combine_splash=True"
    );
}

#[test]
fn download_color_ratings_sends_user_group_unless_all() {
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(
        dir.path(),
        vec![json_reply(&json!([])), json_reply(&json!([]))],
    );

    client
        .download_color_ratings("TLA", "PremierDraft", "ALL_TIME", "ALL", 5000.0, None)
        .unwrap();
    client
        .download_color_ratings(
            "TLA",
            "PremierDraft",
            "ALL_TIME",
            "Pro Players",
            5000.0,
            None,
        )
        .unwrap();

    assert!(!url_of(&requests, 0).contains("user_group"));
    assert!(url_of(&requests, 1).ends_with("&user_group=Pro+Players"));
}

#[test]
fn download_color_ratings_normalizes_keys() {
    // Python: test_seventeenlands_color_ratings_normalization
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(
        dir.path(),
        vec![json_reply(&json!([
            {"short_name": "GW", "is_summary": false, "games": 6000, "wins": 3000},
            {"color_name": "All Decks", "is_summary": true, "games": 10000},
        ]))],
    );

    let (ratings, _) = client
        .download_color_ratings(
            "SET",
            "Draft",
            "ALL_TIME",
            "User",
            DEFAULT_COLOR_THRESHOLD,
            Some(&["WG"]),
        )
        .unwrap();

    assert_eq!(ratings["WG"], 50.0);
    assert!(!ratings.contains_key("GW"));
}

#[test]
fn download_color_ratings_traps_rate_limit_and_forbidden() {
    // Python: test_download_color_ratings_http_errors
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(
        dir.path(),
        vec![status_reply(429), status_reply(403), status_reply(500)],
    );

    let limited = client
        .download_color_ratings(
            "TLA",
            "Draft",
            "ALL_TIME",
            "All",
            DEFAULT_COLOR_THRESHOLD,
            None,
        )
        .unwrap_err();
    assert!(limited.to_string().contains("Rate Limited"), "{limited}");
    assert!(matches!(limited, SeventeenLandsError::RateLimited));

    let denied = client
        .download_color_ratings(
            "TLA",
            "Draft",
            "ALL_TIME",
            "All",
            DEFAULT_COLOR_THRESHOLD,
            None,
        )
        .unwrap_err();
    assert!(denied.to_string().contains("Access Denied"), "{denied}");
    assert!(matches!(denied, SeventeenLandsError::AccessDenied));

    let other = client
        .download_color_ratings(
            "TLA",
            "Draft",
            "ALL_TIME",
            "All",
            DEFAULT_COLOR_THRESHOLD,
            None,
        )
        .unwrap_err();
    assert!(matches!(other, SeventeenLandsError::Status(500)));
}

#[test]
fn download_color_ratings_reports_a_failed_connection() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(dir.path(), vec![]);

    let error = client
        .download_color_ratings(
            "TLA",
            "Draft",
            "ALL_TIME",
            "All",
            DEFAULT_COLOR_THRESHOLD,
            None,
        )
        .unwrap_err();

    assert!(matches!(error, SeventeenLandsError::Fetch(_)));
}

// --- process_color_ratings -----------------------------------------------

#[test]
fn process_color_ratings_falls_back_to_color_name() {
    // Python: test_process_color_ratings_fallback_logic
    let data = json!([
        {"color_name": "Dimir (UB)", "is_summary": false, "games": 6000, "wins": 3000},
        {"color_name": "Simic (GU)", "short_name": "", "is_summary": false, "games": 10000, "wins": 6000},
    ]);

    let (ratings, game_count) =
        Seventeenlands::process_color_ratings(&data, None, DEFAULT_COLOR_THRESHOLD).unwrap();

    assert_eq!(ratings["UB"], 50.0);
    // "GU" from "Simic (GU)", normalized to WUBRG order.
    assert_eq!(ratings["UG"], 60.0);
    assert_eq!(game_count, 0);
}

#[test]
fn process_color_ratings_all_decks_from_color_name() {
    let data =
        json!([{"color_name": "All Decks", "is_summary": true, "games": 9000, "wins": 4500}]);

    let (ratings, game_count) = Seventeenlands::process_color_ratings(&data, None, 5000.0).unwrap();

    assert_eq!(ratings["All Decks"], 50.0);
    assert_eq!(game_count, 9000);
}

#[test]
fn process_color_ratings_applies_threshold_filter_and_last_summary() {
    let data = json!([
        {"short_name": "W", "games": 4999, "wins": 4000},
        {"short_name": "U", "games": 5000, "wins": 2500},
        {"short_name": "B", "games": 7000, "wins": 0},
        {"is_summary": true, "games": 100},
        {"is_summary": true, "games": 200},
    ]);

    let (ratings, game_count) = Seventeenlands::process_color_ratings(&data, None, 5000.0).unwrap();

    assert_eq!(ratings.keys().collect::<Vec<_>>(), ["U", "B"]);
    assert_eq!(ratings["U"], 50.0);
    assert_eq!(ratings["B"], 0.0);
    assert_eq!(game_count, 200);
}

#[test]
fn process_color_ratings_empty_filter_keeps_everything() {
    let data = json!([{"short_name": "W", "games": 6000, "wins": 3000}]);

    let (ratings, _) = Seventeenlands::process_color_ratings(&data, Some(&[]), 5000.0).unwrap();

    assert!(ratings.contains_key("W"));
}

#[test]
fn process_color_ratings_skips_names_without_a_color() {
    let data = json!([{"color_name": "Mystery", "games": 6000, "wins": 3000}]);

    let (ratings, _) = Seventeenlands::process_color_ratings(&data, None, 5000.0).unwrap();

    assert!(ratings.is_empty());
}

#[test]
fn process_color_ratings_rejects_shapes_python_would_crash_on() {
    for data in [
        json!({"short_name": "W"}),
        json!(["not an object"]),
        json!([{"short_name": 5, "games": 6000}]),
        json!([{"short_name": "W", "games": "6000"}]),
        json!([{"is_summary": true, "games": 10.5}]),
    ] {
        let error = Seventeenlands::process_color_ratings(&data, None, 5000.0).unwrap_err();
        assert!(
            matches!(error, SeventeenLandsError::Shape(_)),
            "{data}: {error}"
        );
    }
}

// --- get_draft_record ----------------------------------------------------

#[test]
fn get_draft_record_success_strips_hyphens_and_adds_url() {
    // Python: test_get_draft_record_success
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(
        dir.path(),
        vec![json_reply(&json!({"wins": 7, "losses": 2}))],
    );

    let record = client
        .get_draft_record("draft-uuid-1234")
        .expect("tracked draft");

    assert_eq!(record["wins"], 7);
    assert_eq!(record["url"], "https://www.17lands.com/draft/draftuuid1234");
    assert_eq!(
        url_of(&requests, 0),
        "https://www.17lands.com/data/details?draft_id=draftuuid1234"
    );
    assert_eq!(requests.borrow()[0].timeout, Duration::from_secs(5));
}

#[test]
fn get_draft_record_untracked_draft_is_none() {
    // Python: test_get_draft_record_not_found
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(
        dir.path(),
        vec![json_reply(&json!({})), json_reply(&json!({"wins": null}))],
    );

    assert!(client.get_draft_record("draft-uuid-1234").is_none());
    assert!(client.get_draft_record("draft-uuid-1234").is_none());
}

#[test]
fn get_draft_record_other_statuses_and_failures_are_none() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(
        dir.path(),
        vec![
            Ok(HttpResponse {
                status: 404,
                body: br#"{"wins": 3}"#.to_vec(),
            }),
            raw_reply(b"not json"),
            Err(FetchError("connection reset".into())),
        ],
    );

    assert!(client.get_draft_record("abc").is_none());
    assert!(client.get_draft_record("abc").is_none());
    assert!(client.get_draft_record("abc").is_none());
}

#[test]
fn get_draft_record_non_object_body_is_none() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(dir.path(), vec![json_reply(&json!([{"wins": 1}]))]);

    assert!(client.get_draft_record("abc").is_none());
}

#[test]
fn get_draft_record_empty_id_makes_no_request() {
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(dir.path(), vec![]);

    assert!(client.get_draft_record("").is_none());
    assert!(requests.borrow().is_empty());
}

// --- Request headers and transport ---------------------------------------

#[test]
fn requests_send_the_python_user_agent_and_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(dir.path(), vec![json_reply(&json!([]))]);
    let mut card_data = IndexMap::new();

    client
        .download_card_ratings(
            "TLA",
            "All Decks",
            "PremierDraft",
            "ALL_TIME",
            "All",
            &mut card_data,
        )
        .unwrap();

    let request = &requests.borrow()[0];
    assert_eq!(
        request.headers,
        [("User-Agent".to_owned(), USER_AGENT.to_owned())]
    );
    assert_eq!(request.timeout, Duration::from_secs(30));
    assert_eq!(Seventeenlands::HEADERS, [("User-Agent", USER_AGENT)]);
}

// --- fetch_archetype_with_cache ------------------------------------------

#[test]
fn fetch_archetype_with_cache_hit_bypasses_the_network() {
    // Python: test_fetch_archetype_with_cache_hit
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(OTJ_CACHE),
        json!([{"name": "Cached Card"}]).to_string(),
    )
    .unwrap();
    let (client, requests) = client(dir.path(), vec![]);

    let (data, from_cache) = client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
        .unwrap();

    assert!(from_cache);
    assert_eq!(data[0]["name"], "Cached Card");
    assert!(requests.borrow().is_empty());
}

#[test]
fn fetch_archetype_with_cache_miss_writes_to_disk() {
    // Python: test_fetch_archetype_with_cache_miss_writes_to_disk
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(
        dir.path(),
        vec![json_reply(&json!({"data": [{"name": "Network Card"}]}))],
    );

    let (data, from_cache) = client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
        .unwrap();

    assert!(!from_cache);
    assert_eq!(data[0]["name"], "Network Card");
    assert_eq!(requests.borrow().len(), 1);
    assert_eq!(
        url_of(&requests, 0),
        "https://www.17lands.com/api/card_data?expansion=OTJ&event_type=PremierDraft&time_period=ALL_TIME"
    );
    let cached: Value =
        serde_json::from_str(&fs::read_to_string(dir.path().join(OTJ_CACHE)).unwrap()).unwrap();
    assert_eq!(cached[0]["name"], "Network Card");
}

#[test]
fn fetch_archetype_with_cache_adds_colors_and_user_group_when_set() {
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(dir.path(), vec![json_reply(&json!([]))]);

    client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "WU", "Top")
        .unwrap();

    assert_eq!(
        url_of(&requests, 0),
        "https://www.17lands.com/api/card_data?expansion=OTJ&event_type=PremierDraft&time_period=ALL_TIME&colors=WU&user_group=Top"
    );
}

#[test]
fn fetch_archetype_tolerates_bare_list_payload() {
    // Python: test_fetch_archetype_tolerates_bare_list_payload
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(
        dir.path(),
        vec![json_reply(&json!([{"name": "Bare Card"}]))],
    );

    let (data, from_cache) = client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
        .unwrap();

    assert!(!from_cache);
    assert_eq!(data[0]["name"], "Bare Card");
}

#[test]
fn fetch_archetype_preserves_expansion_case() {
    // Python: test_fetch_archetype_preserves_expansion_case
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(dir.path(), vec![json_reply(&json!({"data": []}))]);

    client
        .fetch_archetype_with_cache(
            "Cube - Powered",
            "PremierDraft",
            "LATEST_EVENT",
            "All Decks",
            "All",
        )
        .unwrap();

    let url = url_of(&requests, 0);
    assert!(url.contains("expansion=Cube - Powered&"), "{url}");
    assert!(!url.contains("CUBE"), "{url}");
}

#[test]
fn fetch_archetype_sends_empty_card_list_without_caching_it() {
    // Python: test_empty_card_response_is_valid_and_not_cached
    for payload in [json!([]), json!({"data": []})] {
        let dir = tempfile::tempdir().unwrap();
        let (client, _) = client(dir.path(), vec![json_reply(&payload)]);

        let result = client
            .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
            .unwrap();

        assert_eq!(result, (Vec::new(), false));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn fresh_empty_cache_is_fetched_again() {
    // Python: an empty cache falls through to the network.
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(OTJ_CACHE), "[]").unwrap();
    let (client, requests) = client(
        dir.path(),
        vec![json_reply(&json!([{"name": "Fresh Card"}]))],
    );

    let (data, from_cache) = client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
        .unwrap();

    assert_eq!((data.len(), from_cache), (1, false));
    assert_eq!(requests.borrow().len(), 1);
}

#[test]
fn stale_cache_is_fetched_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(OTJ_CACHE);
    fs::write(&path, json!([{"name": "Old Card"}]).to_string()).unwrap();
    make_stale(&path);
    let (client, requests) = client(dir.path(), vec![json_reply(&json!([{"name": "New Card"}]))]);

    let (data, from_cache) = client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
        .unwrap();

    assert!(!from_cache);
    assert_eq!(data[0]["name"], "New Card");
    assert_eq!(requests.borrow().len(), 1);
}

#[test]
fn unusable_cache_is_refetched() {
    // Python: test_unusable_cache_is_refetched
    let cases: [&[u8]; 5] = [
        b"{broken",
        b"\xff",
        br#"{"error": "Unavailable"}"#,
        b"[null]",
        br#"[{"name": "Card", "ever_drawn_win_rate": "bad"}]"#,
    ];
    for cached in cases {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(OTJ_CACHE);
        fs::write(&path, cached).unwrap();
        let cards = json!([{"name": "Fresh Card"}]);
        let (client, requests) = client(dir.path(), vec![json_reply(&json!({"data": cards}))]);

        let result = client
            .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
            .unwrap();

        assert_eq!(result, (cards.as_array().unwrap().clone(), false));
        assert_eq!(requests.borrow().len(), 1);
        let rewritten: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(rewritten, cards);
    }
}

#[test]
fn cache_directory_removed_before_write_still_returns_the_download() {
    // Python: test_cache_io_failure_does_not_discard_download (mkstemp failure).
    let root = tempfile::tempdir().unwrap();
    let cache_dir = root.path().join("RawCache");
    let (client, _) = client(
        &cache_dir,
        vec![json_reply(&json!({"data": [{"name": "Fresh Card"}]}))],
    );
    fs::remove_dir_all(&cache_dir).unwrap();

    let result = client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
        .unwrap();

    assert_eq!(result.0[0]["name"], "Fresh Card");
    assert!(!cache_dir.exists());
}

#[test]
fn failed_cache_replace_keeps_the_download_and_leaves_no_temp_file() {
    // Python: test_cache_io_failure_does_not_discard_download (os.replace failure).
    // A directory where the cache file should go makes the final rename fail.
    let dir = tempfile::tempdir().unwrap();
    let cache_path = dir.path().join(OTJ_CACHE);
    fs::create_dir(&cache_path).unwrap();
    let (client, _) = client(
        dir.path(),
        vec![json_reply(&json!({"data": [{"name": "Fresh Card"}]}))],
    );

    let result = client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
        .unwrap();

    assert_eq!(result, (vec![json!({"name": "Fresh Card"})], false));
    let entries: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(entries, [cache_path]);
}

#[test]
fn cache_directory_failure_allows_download() {
    // Python: test_cache_directory_failure_allows_download
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("not-a-dir");
    fs::write(&blocker, "x").unwrap();
    let (client, _) = client(
        &blocker.join("RawCache"),
        vec![json_reply(&json!({"data": [{"name": "Fresh Card"}]}))],
    );

    let result = client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
        .unwrap();

    assert_eq!(result, (vec![json!({"name": "Fresh Card"})], false));
}

#[test]
fn fetch_archetype_raises_on_http_error_without_touching_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(dir.path(), vec![status_reply(503)]);

    let error = client
        .fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All")
        .unwrap_err();

    assert!(matches!(error, SeventeenLandsError::Status(503)));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

// --- download_set_data ----------------------------------------------------

#[test]
fn download_set_data_builds_sparse_card_statistics() {
    // Python: test_valid_sparse_card_statistics_download
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(
        dir.path(),
        vec![json_reply(&json!({"data": [{
            "name": "Card", "url": null, "ever_drawn_win_rate": "0.6",
            "opening_hand_win_rate": null, "ever_drawn_game_count": "100",
            "drawn_improvement_win_rate": -0.05,
        }]}))],
    );

    let cards = client
        .download_set_data("OTJ", "PremierDraft", "ALL_TIME", &["All"], "All", None)
        .unwrap();

    let stats = &cards["Card"].deck_colors["All Decks"];
    assert_eq!(stats.gihwr, Some(60.0));
    assert_eq!(stats.ohwr, Some(0.0));
    assert_eq!(stats.iwd, Some(-5.0));
    assert_eq!(stats.samples, Some(100.0));
}

#[test]
fn download_set_data_reports_progress_with_python_messages() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(
        dir.path(),
        vec![
            json_reply(&json!({"data": []})),
            json_reply(&json!({"data": []})),
        ],
    );
    let mut messages: Vec<(String, u32)> = Vec::new();
    let mut record = |msg: &str, pct: u32| messages.push((msg.to_owned(), pct));

    client
        .download_set_data(
            "OTJ",
            "PremierDraft",
            "ALL_TIME",
            &["All", "WU"],
            "All",
            Some(&mut record),
        )
        .unwrap();

    assert_eq!(messages.len(), 3);
    // Before any archetype, Python guesses 2 s per archetype: 4 s for two.
    assert_eq!(
        messages[0],
        ("Downloading 'All' (1/2) - 0% [ETA: 4s]".to_owned(), 0)
    );
    assert_eq!(messages[1].1, 50);
    assert!(
        messages[1]
            .0
            .starts_with("Downloading 'WU' (2/2) - 50% [ETA: "),
        "{}",
        messages[1].0
    );
    assert_eq!(messages[2], ("Finalizing Dataset...".to_owned(), 100));
}

#[test]
fn download_set_data_uses_every_archetype_when_colors_are_empty() {
    let dir = tempfile::tempdir().unwrap();
    let replies = (0..Seventeenlands::ARCHETYPES.len())
        .map(|_| json_reply(&json!({"data": []})))
        .collect();
    let (client, requests) = client(dir.path(), replies);
    let mut messages: Vec<String> = Vec::new();
    let mut record = |msg: &str, _pct: u32| messages.push(msg.to_owned());

    client
        .download_set_data(
            "OTJ",
            "PremierDraft",
            "ALL_TIME",
            &[],
            "All",
            Some(&mut record),
        )
        .unwrap();

    assert_eq!(requests.borrow().len(), 11);
    // 11 archetypes at 2 s each: the first ETA is 22 s.
    assert_eq!(messages[0], "Downloading 'All' (1/11) - 0% [ETA: 22s]");
    assert!(url_of(&requests, 1).ends_with("&colors=WU"));
}

#[test]
fn download_set_data_stops_at_the_first_failed_archetype() {
    let dir = tempfile::tempdir().unwrap();
    let (client, requests) = client(dir.path(), vec![json_reply(&json!([])), status_reply(502)]);

    let error = client
        .download_set_data(
            "OTJ",
            "PremierDraft",
            "ALL_TIME",
            &["All", "WU", "UB"],
            "All",
            None,
        )
        .unwrap_err();

    assert!(matches!(error, SeventeenLandsError::Status(502)));
    assert_eq!(requests.borrow().len(), 2);
}

#[test]
fn download_set_data_merges_archetypes_into_one_card() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = client(
        dir.path(),
        vec![
            json_reply(&json!([{"name": "Sol Ring", "ever_drawn_win_rate": 0.6}])),
            json_reply(&json!([{"name": "Sol Ring", "ever_drawn_win_rate": 0.55}])),
        ],
    );

    let cards = client
        .download_set_data(
            "OTJ",
            "PremierDraft",
            "ALL_TIME",
            &["All", "WU"],
            "All",
            None,
        )
        .unwrap();

    let sol_ring = &cards["Sol Ring"];
    let keys: Vec<&str> = sol_ring.deck_colors.keys().map(String::as_str).collect();
    assert_eq!(keys, ["All Decks", "WU"]);
    assert_eq!(sol_ring.deck_colors["All Decks"].gihwr, Some(60.0));
    assert_eq!(sol_ring.deck_colors["WU"].gihwr, Some(55.0));
    assert_eq!(cards.len(), 1);
}
