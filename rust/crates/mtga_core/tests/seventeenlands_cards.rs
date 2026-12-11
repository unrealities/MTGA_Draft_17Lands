//! Port of the card-data tests in `tests/test_seventeenlands.py`: the legacy
//! per-card ratings, the master card map from `download_set_data`, response
//! validation, and the cache rules for invalid responses.
//!
//! The Python tests mocked the session. Here a [`FakeFetcher`] replays canned
//! replies, so nothing touches the network.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use indexmap::IndexMap;
use mtga_core::card::Card;
use mtga_core::seventeenlands::{
    FetchError, HttpResponse, LegacyCardRatings, SeventeenLandsError, Seventeenlands,
    SeventeenlandsFetcher, py_round,
};
use serde_json::{Value, json};

const OTJ_CACHE: &str = "otj_premierdraft_all_time_all_all_v2.json";

/// Replays canned replies in order. Asking for more than were queued is a
/// transport error.
struct FakeFetcher {
    replies: Rc<RefCell<VecDeque<Result<HttpResponse, FetchError>>>>,
}

impl SeventeenlandsFetcher for FakeFetcher {
    fn get(
        &self,
        url: &str,
        _headers: &[(&str, &str)],
        _timeout: Duration,
    ) -> Result<HttpResponse, FetchError> {
        self.replies
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Err(FetchError(format!("no reply queued for {url}"))))
    }
}

fn client(dir: &std::path::Path, replies: Vec<Result<HttpResponse, FetchError>>) -> Seventeenlands {
    let fetcher = FakeFetcher {
        replies: Rc::new(RefCell::new(replies.into())),
    };
    let mut client = Seventeenlands::new(dir, Box::new(fetcher));
    client.throttle = Duration::ZERO;
    client
}

fn json_reply(body: &Value) -> Result<HttpResponse, FetchError> {
    Ok(HttpResponse {
        status: 200,
        body: serde_json::to_vec(body).expect("serializes"),
    })
}

/// Python's `process_card_ratings` for one color, on fresh data.
fn legacy_ratings(color: &str, data: &Value) -> IndexMap<String, LegacyCardRatings> {
    let mut card_data = IndexMap::new();
    Seventeenlands::process_card_ratings(color, data.as_array().unwrap(), &mut card_data).unwrap();
    card_data
}

// --- process_card_ratings (legacy per-card shape) -------------------------

#[test]
fn process_card_ratings_converts_to_percentages_and_handles_nulls() {
    // Python: test_process_card_ratings
    let data = json!([
        {
            "name": "Sol Ring",
            "url": "/static/images/cards/s_123.jpg",
            "ever_drawn_win_rate": 0.65,
            "avg_seen": 1.1,
            "drawn_improvement_win_rate": 0.1,
            "drawn_game_count": 1000,
        },
        {
            "name": "Island",
            "url": "https://c1.scryfall.com/island.jpg",
            "ever_drawn_win_rate": null,
            "avg_seen": 9.5,
            "drawn_improvement_win_rate": -0.05,
            "drawn_game_count": 500,
        },
    ]);

    let card_data = legacy_ratings("All Decks", &data);

    assert_eq!(
        card_data["Sol Ring"].image,
        ["https://www.17lands.com/static/images/cards/s_123.jpg"]
    );
    let sol_ring = &card_data["Sol Ring"].ratings[0]["All Decks"];
    assert_eq!(sol_ring.gihwr, 65.0);
    assert_eq!(sol_ring.alsa, 1.1);
    assert_eq!(sol_ring.iwd, 10.0);
    assert_eq!(sol_ring.ngd, 1000);

    let island = &card_data["Island"].ratings[0]["All Decks"];
    assert_eq!(island.gihwr, 0.0);
    assert_eq!(island.iwd, -5.0);
    assert_eq!(
        card_data["Island"].image,
        ["https://c1.scryfall.com/island.jpg"]
    );
}

#[test]
fn process_card_ratings_writes_python_key_names() {
    let data = json!([{"name": "Card", "win_rate": 0.5, "opening_hand_win_rate": 0.25}]);

    let card_data = legacy_ratings("WU", &data);
    let value = serde_json::to_value(&card_data["Card"]).unwrap();

    assert_eq!(
        value,
        json!({
            "image": [],
            "ratings": [{"WU": {
                "gihwr": 0.0, "alsa": 0.0, "iwd": 0.0, "ngd": 0,
                "ohwr": 25.0, "gpwr": 50.0,
            }}],
        })
    );
}

#[test]
fn process_card_ratings_does_not_deserialize_as_a_card() {
    // The legacy shape keeps its ratings in a list keyed by color; a Card has
    // them in `deck_colors`. The list lands in `extra`, and no deck colors load.
    let data = json!([{"name": "Card", "ever_drawn_win_rate": 0.5}]);
    let legacy = &legacy_ratings("All Decks", &data)["Card"];

    let card: Card = serde_json::from_value(serde_json::to_value(legacy).unwrap()).unwrap();

    assert!(card.deck_colors.is_empty());
    assert!(card.extra.contains_key("ratings"));
}

#[test]
fn process_card_ratings_dedupes_images_and_skips_unnamed_rows() {
    let data = json!([
        {"name": "Card", "url": "/static/a.jpg"},
        {"name": "Card", "url": "/static/a.jpg"},
        {"name": "Card", "url": "https://example.com/b.jpg"},
        {"name": "", "url": "/static/c.jpg"},
        {"url": "/static/d.jpg"},
    ]);

    let card_data = legacy_ratings("All Decks", &data);

    assert_eq!(card_data.len(), 1);
    assert_eq!(
        card_data["Card"].image,
        [
            "https://www.17lands.com/static/a.jpg",
            "https://example.com/b.jpg"
        ]
    );
    assert_eq!(card_data["Card"].ratings.len(), 3);
}

#[test]
fn process_card_ratings_repairs_card_names() {
    // The name goes through sanitize_card_name: "Bespoke B" is a known mojibake.
    let card_data = legacy_ratings("All Decks", &json!([{"name": "Bespoke B"}]));

    assert!(card_data.contains_key("Bespoke Bō"));
}

// --- download_set_data's card map ----------------------------------------

#[test]
fn process_archetype_data_stores_python_deck_color_stats() {
    let raw = json!([{
        "name": "Sol Ring",
        "url": "/static/images/cards/s_123.jpg",
        "url_back": "https://c1.scryfall.com/back.jpg",
        "ever_drawn_win_rate": 0.65,
        "opening_hand_win_rate": 0.5,
        "win_rate": 0.55,
        "never_drawn_win_rate": 0.4,
        "drawn_win_rate": 0.7,
        "avg_seen": 1.1,
        "avg_pick": 2.345,
        "drawn_improvement_win_rate": 0.1,
        "ever_drawn_game_count": 1234.0,
    }]);
    let mut card_map = IndexMap::new();

    Seventeenlands::process_archetype_data("All", raw.as_array().unwrap(), &mut card_map).unwrap();

    let card = &card_map["Sol Ring"];
    assert_eq!(card.name.as_deref(), Some("Sol Ring"));
    assert_eq!(
        card.image,
        [
            "https://www.17lands.com/static/images/cards/s_123.jpg",
            "https://c1.scryfall.com/back.jpg",
        ]
    );
    let stats = &card.deck_colors["All Decks"];
    assert_eq!(stats.gihwr, Some(65.0));
    assert_eq!(stats.ohwr, Some(50.0));
    assert_eq!(stats.gpwr, Some(55.0));
    assert_eq!(stats.gnswr, Some(40.0));
    assert_eq!(stats.gdwr, Some(70.0));
    assert_eq!(stats.alsa, Some(1.1));
    // round(2.345, 2) is 2.35 in Python: 2.345 sits just above the midpoint.
    assert_eq!(stats.ata, Some(2.35));
    assert_eq!(stats.iwd, Some(10.0));
    assert_eq!(stats.samples, Some(1234.0));
    assert_eq!(stats.seen_count, None);
}

#[test]
fn process_archetype_data_rounds_like_python() {
    // Python: round(2.675, 2) == 2.67 and round(2.555, 2) == 2.56.
    assert_eq!(py_round(2.675, 2), 2.67);
    assert_eq!(py_round(2.555, 2), 2.56);
    let raw = json!([{"name": "Card", "avg_seen": 2.675}]);
    let mut card_map = IndexMap::new();

    Seventeenlands::process_archetype_data("All", raw.as_array().unwrap(), &mut card_map).unwrap();

    assert_eq!(card_map["Card"].deck_colors["All Decks"].alsa, Some(2.67));
}

#[test]
fn process_archetype_data_keys_each_archetype_and_keeps_order() {
    let mut card_map = IndexMap::new();
    let all = json!([{"name": "Card", "win_rate": 0.5}]);
    let ub = json!([{"name": "Card", "win_rate": 0.6}]);

    Seventeenlands::process_archetype_data("All Decks", all.as_array().unwrap(), &mut card_map)
        .unwrap();
    Seventeenlands::process_archetype_data("UB", ub.as_array().unwrap(), &mut card_map).unwrap();
    Seventeenlands::process_archetype_data("All", all.as_array().unwrap(), &mut card_map).unwrap();

    let keys: Vec<&str> = card_map["Card"]
        .deck_colors
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["All Decks", "UB"]);
    assert_eq!(card_map["Card"].deck_colors["UB"].gpwr, Some(60.0));
}

#[test]
fn process_archetype_data_skips_rows_without_a_name_and_repairs_others() {
    let raw = json!([
        {"win_rate": 0.5},
        {"name": "", "win_rate": 0.5},
        {"name": "Bespoke B", "win_rate": 0.5},
    ]);
    let mut card_map = IndexMap::new();

    Seventeenlands::process_archetype_data("All", raw.as_array().unwrap(), &mut card_map).unwrap();

    assert_eq!(card_map.keys().collect::<Vec<_>>(), ["Bespoke Bō"]);
}

#[test]
fn process_archetype_data_accepts_text_numbers_and_missing_stats() {
    let raw =
        json!([{"name": "Card", "ever_drawn_win_rate": "0.6", "ever_drawn_game_count": "100"}]);
    let mut card_map = IndexMap::new();

    Seventeenlands::process_archetype_data("All", raw.as_array().unwrap(), &mut card_map).unwrap();

    let stats = &card_map["Card"].deck_colors["All Decks"];
    assert_eq!(stats.gihwr, Some(60.0));
    assert_eq!(stats.ohwr, Some(0.0));
    assert_eq!(stats.samples, Some(100.0));
}

#[test]
fn master_card_map_round_trips_through_card_json() {
    let raw = json!([{"name": "Sol Ring", "url": "/static/s.jpg", "win_rate": 0.5, "ever_drawn_game_count": 7}]);
    let mut card_map = IndexMap::new();
    Seventeenlands::process_archetype_data("All", raw.as_array().unwrap(), &mut card_map).unwrap();

    let value = serde_json::to_value(&card_map["Sol Ring"]).unwrap();
    let back: Card = serde_json::from_value(value).unwrap();

    assert_eq!(back, card_map["Sol Ring"]);
    assert_eq!(back.name.as_deref(), Some("Sol Ring"));
    assert_eq!(back.deck_colors["All Decks"].gpwr, Some(50.0));
}

#[test]
fn extract_images_expands_static_paths_and_skips_empties() {
    let obj = json!({"url": "/static/front.jpg", "url_back": ""});
    let images = Seventeenlands::extract_images(obj.as_object().unwrap()).unwrap();
    assert_eq!(images, ["https://www.17lands.com/static/front.jpg"]);

    let obj = json!({"url": null});
    assert!(
        Seventeenlands::extract_images(obj.as_object().unwrap())
            .unwrap()
            .is_empty()
    );
}

// --- Response validation ---------------------------------------------------

#[test]
fn unwrap_accepts_the_wrapper_and_the_bare_list() {
    let wrapped = json!({"copyright": "(c) 2026", "notes": "", "data": [{"name": "A"}]});
    let bare = json!([{"name": "A"}]);

    assert_eq!(
        Seventeenlands::unwrap_card_payload(wrapped).unwrap(),
        [json!({"name": "A"})]
    );
    assert_eq!(
        Seventeenlands::unwrap_card_payload(bare).unwrap(),
        [json!({"name": "A"})]
    );
}

#[test]
fn unwrap_keeps_unknown_fields_for_the_cache() {
    let rows =
        Seventeenlands::unwrap_card_payload(json!({"data": [{"name": "A", "brand_new": 1}]}))
            .unwrap();

    assert_eq!(rows[0]["brand_new"], 1);
}

#[test]
fn unwrap_accepts_game_counts_as_numbers_or_whole_text() {
    let rows = json!([{
        "name": "Card", "drawn_game_count": "100", "ever_drawn_game_count": 100.0,
        "ever_drawn_win_rate": "0.6", "url": null, "url_back": "/static/b.jpg",
    }]);

    assert!(Seventeenlands::unwrap_card_payload(rows).is_ok());
}

/// Python: `test_invalid_card_response_preserves_cache_and_ratings`'s payloads.
/// `nan` and `inf` are text here, since JSON has no such numbers.
fn invalid_payloads() -> Vec<Value> {
    vec![
        Value::Null,
        json!({}),
        json!({"error": "Unavailable"}),
        json!({"data": null}),
        json!({"data": {}}),
        json!({"data": "invalid"}),
        json!([null]),
        json!(["card"]),
        json!([{"name": 123}]),
        json!([{"name": " "}]),
        json!([{"name": "Card", "url": []}]),
        json!([{"name": "Card", "ever_drawn_win_rate": "bad"}]),
        json!([{"name": "Card", "ever_drawn_win_rate": "nan"}]),
        json!([{"name": "Card", "avg_seen": "inf"}]),
        json!([{"name": "Card", "avg_pick": true}]),
        json!([{"name": "Card", "ever_drawn_game_count": -1}]),
        json!([{"name": "Card", "drawn_game_count": 1.5}]),
        json!([{"name": "Card", "drawn_game_count": "100.0"}]),
        json!([{"name": "Card", "drawn_game_count": "1e3"}]),
        json!([{"name": "Good Card"}, {"name": "Bad Card", "url_back": 12}]),
    ]
}

#[test]
fn invalid_card_payloads_are_rejected() {
    for payload in invalid_payloads() {
        let error = Seventeenlands::unwrap_card_payload(payload.clone()).unwrap_err();
        assert!(
            matches!(error, SeventeenLandsError::InvalidCardData(_)),
            "{payload}: {error}"
        );
        assert!(
            error.to_string().starts_with("Invalid 17Lands card data"),
            "{error}"
        );
    }
}

#[test]
fn invalid_response_keeps_the_cache_and_the_ratings() {
    // Python: test_invalid_card_response_preserves_cache_and_ratings
    for payload in invalid_payloads() {
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join(OTJ_CACHE);
        let original = json!([{"name": "Previous Card"}]).to_string();
        fs::write(&cache_path, &original).unwrap();
        File::options()
            .write(true)
            .open(&cache_path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(13 * 3600))
            .unwrap();
        let client = client(dir.path(), vec![json_reply(&payload), json_reply(&payload)]);

        let fetch =
            client.fetch_archetype_with_cache("OTJ", "PremierDraft", "ALL_TIME", "All", "All");
        assert!(
            matches!(fetch, Err(SeventeenLandsError::InvalidCardData(_))),
            "{payload}"
        );
        assert_eq!(fs::read_to_string(&cache_path).unwrap(), original);

        let mut ratings = IndexMap::new();
        ratings.insert("Existing Card".to_owned(), LegacyCardRatings::default());
        let download = client.download_card_ratings(
            "OTJ",
            "All Decks",
            "PremierDraft",
            "ALL_TIME",
            "All",
            &mut ratings,
        );
        assert!(
            matches!(download, Err(SeventeenLandsError::InvalidCardData(_))),
            "{payload}"
        );
        assert_eq!(ratings.keys().collect::<Vec<_>>(), ["Existing Card"]);
        assert_eq!(ratings["Existing Card"], LegacyCardRatings::default());
    }
}

#[test]
fn sparse_card_fields_download_with_defaults() {
    // Python: test_valid_sparse_card_statistics_download, with the cache folder
    // set aside so nothing is written.
    let dir = tempfile::tempdir().unwrap();
    let client = client(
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
fn download_set_data_fails_on_an_invalid_archetype() {
    let dir = tempfile::tempdir().unwrap();
    let client = client(
        dir.path(),
        vec![json_reply(&json!({"data": [{"name": ""}]}))],
    );

    let error = client
        .download_set_data("OTJ", "PremierDraft", "ALL_TIME", &["All"], "All", None)
        .unwrap_err();

    assert!(matches!(error, SeventeenLandsError::InvalidCardData(_)));
}

use std::fs::File;
