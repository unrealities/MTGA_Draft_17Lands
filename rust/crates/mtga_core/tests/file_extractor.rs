//! Port of the tests for `src/file_extractor.py`:
//! `test_file_extractor.py`, `test_file_extractor_db.py`,
//! `test_file_extractor_extra.py`, `test_proton_arena_directory.py` and
//! `test_linux_log_discovery.py`.
//!
//! Python patches methods, `sqlite3.connect` and `requests`. Here the tests use
//! the real code on fixtures in temp folders: small SQLite databases, fake
//! Steam/Proton trees under a fake home, and fake HTTP fetchers. Nothing reads
//! the real home folder, `~/.config/MTGA_Draft_Tool` or the real Steam folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use indexmap::IndexMap;
use mtga_core::card::Card;
use mtga_core::constants;
use mtga_core::dataset::CardSource;
use mtga_core::file_extractor::*;
use mtga_core::limited_sets::SetInfo;
use mtga_core::paths::Paths;
use mtga_core::scryfall_tagger::Delays;
use mtga_core::seventeenlands::{
    FetchError, HttpResponse, LegacyCardRatings, LegacyRating, Seventeenlands,
    SeventeenlandsFetcher,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

type Handler = dyn Fn(&str) -> Result<HttpResponse, FetchError>;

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

fn ok_json(value: Value) -> Result<HttpResponse, FetchError> {
    Ok(HttpResponse {
        status: 200,
        body: serde_json::to_vec(&value).unwrap(),
    })
}

fn status(code: u16) -> Result<HttpResponse, FetchError> {
    Ok(HttpResponse {
        status: code,
        body: Vec::new(),
    })
}

fn fetcher(
    handler: impl Fn(&str) -> Result<HttpResponse, FetchError> + 'static,
) -> (FakeFetcher, Arc<Mutex<Vec<String>>>) {
    let urls = Arc::new(Mutex::new(Vec::new()));
    (
        FakeFetcher {
            urls: Arc::clone(&urls),
            handler: Box::new(handler),
        },
        urls,
    )
}

/// The `/api/card_data` row of one card.
fn card_row(name: &str) -> Value {
    json!({
        "name": name,
        "url": "/static/card.jpg",
        "ever_drawn_win_rate": 0.6,
        "opening_hand_win_rate": 0.58,
        "win_rate": 0.55,
        "never_drawn_win_rate": 0.5,
        "drawn_win_rate": 0.57,
        "avg_seen": 2.0,
        "avg_pick": 3.0,
        "drawn_improvement_win_rate": 0.05,
        "ever_drawn_game_count": 2000,
        "drawn_game_count": 1000
    })
}

/// A test workspace: fake home, data folder (Paths) and Arena folder.
struct Fixture {
    _tmp: TempDir,
    home: PathBuf,
    arena: PathBuf,
    extractor: FileExtractor,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let arena = tmp.path().join("arena");
        fs::create_dir_all(&home).unwrap();
        let paths = Paths::new(tmp.path().join("data"), tmp.path().join("resources"));
        let mut extractor = FileExtractor::new(
            Some(arena.clone()),
            None,
            None,
            None,
            constants::COLOR_WIN_RATE_GAME_COUNT_THRESHOLD_DEFAULT,
            paths.clone(),
        );
        extractor.env = Environment::new(&home, Platform::Linux);
        extractor.timing = Timing::instant();
        let (offline, _) = fetcher(|_| status(404));
        extractor.seventeenlands =
            Seventeenlands::new(paths.raw_cache_folder().join("sl"), Box::new(offline));
        extractor.seventeenlands.throttle = Duration::ZERO;
        let (offline, _) = fetcher(|_| status(404));
        extractor.tagger = mtga_core::scryfall_tagger::ScryfallTagger::new(
            paths.raw_cache_folder().join("sf"),
            Box::new(offline),
        );
        extractor.tagger.delays = Delays::NONE;
        extractor.draft = "PremierDraft".into();
        extractor.user_group = constants::LIMITED_USER_GROUP_ALL.into();
        extractor.end_date = "2024-02-01".into();
        Self {
            _tmp: tmp,
            home,
            arena,
            extractor,
        }
    }

    fn raw_dir(&self) -> PathBuf {
        self.arena.join(constants::LOCAL_DOWNLOADS_DATA)
    }

    fn sets_dir(&self) -> PathBuf {
        self.extractor.paths.sets_folder()
    }

    fn with_set(mut self, code: &str) -> Self {
        self.extractor.selected_sets = SetInfo {
            arena: vec![code.into()],
            scryfall: vec![code.into()],
            seventeenlands: vec![code.into()],
            set_code: code.into(),
            ..SetInfo::default()
        };
        self
    }

    fn use_17lands(
        &mut self,
        handler: impl Fn(&str) -> Result<HttpResponse, FetchError> + 'static,
    ) -> Arc<Mutex<Vec<String>>> {
        let (fake, urls) = fetcher(handler);
        self.extractor.seventeenlands = Seventeenlands::new(
            self.extractor.paths.raw_cache_folder().join("sl2"),
            Box::new(fake),
        );
        self.extractor.seventeenlands.throttle = Duration::ZERO;
        urls
    }
}

/// Builds an Arena card database like the real one, in miniature.
/// grpid, title, set, digital set, token, cost, types, subtypes, colors,
/// rarity, primary, linked ids, linked type
#[allow(clippy::type_complexity)]
type CardRow = (
    i64,
    i64,
    &'static str,
    &'static str,
    i64,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    i64,
    i64,
    &'static str,
    i64,
);

fn make_database(raw_dir: &Path, file_name: &str) -> PathBuf {
    fs::create_dir_all(raw_dir).unwrap();
    let path = raw_dir.join(file_name);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE Localizations_enUS (LocId INTEGER, Formatted INTEGER, Loc TEXT);
         CREATE TABLE Localizations_frFR (LocId INTEGER, Formatted INTEGER, Loc TEXT);
         CREATE TABLE Enums (LocId INTEGER, Type TEXT, Value INTEGER);
         CREATE TABLE Cards (
            GrpId INTEGER, TitleId INTEGER, ExpansionCode TEXT, DigitalReleaseSet TEXT,
            IsToken INTEGER, OldSchoolManaText TEXT, Types TEXT, Subtypes TEXT,
            ColorIdentity TEXT, Rarity INTEGER, IsPrimaryCard INTEGER,
            LinkedFaceGrpIds TEXT, LinkedFaceType INTEGER);
         INSERT INTO Localizations_enUS VALUES
            (1,1,'Lightning Bolt'),(2,1,'Goblin Guide'),(3,1,'Plains'),(4,1,'Dusk'),
            (5,1,'Dawn'),(6,1,'Old Bolt'),(7,1,'Goblin Token'),(8,1,'Bolt Reprint'),
            (10,1,'Instant'),(11,1,'Creature'),(12,1,'Land'),(13,1,'Artifact'),
            (20,1,'Red'),(21,1,'White'),(22,1,'NC'),(23,1,'Mauve'),(30,1,'Goblin'),
            (31,1,'Scout');
         INSERT INTO Localizations_frFR VALUES (1,1,'Foudre');
         INSERT INTO Enums VALUES
            (10,'CardType',1),(11,'CardType',2),(12,'CardType',5),(13,'CardType',6),
            (20,'Color',2),(21,'Color',1),(22,'Color',0),(23,'Color',9),
            (30,'SubType',7),(31,'SubType',8),(99,'Other',1);",
    )
    .unwrap();
    // grpid, title, set, digital set, token, cost, types, subtypes, colors,
    // rarity, primary, linked ids, linked type
    let cards: &[CardRow] = &[
        (1001, 1, "M10", "", 0, "oR", "1", "", "2", 3, 1, "", 0),
        (
            1002, 2, "M10", "", 0, "o1oR", "2", "7,8,7", "2", 2, 1, "", 0,
        ),
        (1003, 3, "M10", "", 0, "", "5", "", "", 1, 1, "", 0),
        (1004, 7, "M10", "", 1, "", "2", "", "2", 1, 1, "", 0),
        (1005, 0, "M10", "", 0, "", "2", "", "2", 1, 1, "", 0),
        (3001, 4, "M10", "", 0, "o3oW", "2", "", "1", 4, 1, "3002", 6),
        (3002, 5, "M10", "", 0, "o1oW", "1", "", "1", 4, 0, "3001", 6),
        (4001, 6, "OTJ", "", 0, "oR", "1", "", "2", 5, 1, "", 0),
        (4002, 8, "Y24", "OTJ", 0, "oR", "1", "", "2", 5, 1, "", 0),
        (4003, 8, "Y24", "", 0, "oR", "1", "", "2", 5, 1, "", 0),
        (4004, 1, "M10", "", 0, "oR", "1", "", "2,9,0", 99, 1, "", 0),
    ];
    for c in cards {
        conn.execute(
            "INSERT INTO Cards VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
            rusqlite::params![
                c.0, c.1, c.2, c.3, c.4, c.5, c.6, c.7, c.8, c.9, c.10, c.11, c.12
            ],
        )
        .unwrap();
    }
    // Enough extra M10 cards for a valid dataset (at least 10).
    for i in 0..12 {
        conn.execute(
            "INSERT INTO Localizations_enUS VALUES (?, 1, ?)",
            rusqlite::params![500 + i, format!("Filler {i}")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO Cards VALUES (?, ?, 'M10', '', 0, 'o1', '1', '', '', 1, 1, '', 0)",
            rusqlite::params![9000 + i, 500 + i],
        )
        .unwrap();
    }
    path
}

fn s(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_string()).collect()
}

// ---------------------------------------------------------------------------
// Pure helpers (test_file_extractor.py)
// ---------------------------------------------------------------------------

#[test]
fn test_decode_mana_cost() {
    for (encoded, decoded, cmc) in [
        (Some("o1oW"), "{1}{W}", 2),
        (Some("o2oUoU"), "{2}{U}{U}", 4),
        (Some("oXoGoG"), "{X}{G}{G}", 3),
        (Some("o5"), "{5}", 5),
        (Some(""), "", 0),
        (None, "", 0),
        (Some("(o2oG)"), "{2}{G}", 3),
    ] {
        assert_eq!(decode_mana_cost(encoded), (decoded.to_string(), cmc));
    }
}

#[test]
fn test_extract_types() {
    // Includes test_extract_types_identifies_all_categories.
    for (line, expected) in [
        ("Creature — Human Soldier", vec!["Creature"]),
        ("Artifact Creature — Golem", vec!["Creature", "Artifact"]),
        (
            "Legendary Enchantment Artifact",
            vec!["Enchantment", "Artifact"],
        ),
        ("Instant", vec!["Instant"]),
        ("Basic Land — Forest", vec!["Land"]),
        ("Vanguard", vec![]),
    ] {
        assert_eq!(extract_types(line), expected, "{line}");
    }
    assert!(extract_types("Basic Snow Land").contains(&"Land".to_string()));
    assert!(extract_types("Sorcery").contains(&"Sorcery".to_string()));
}

#[test]
fn test_initialize_card_data() {
    let mut card = Card::default();
    initialize_card_data(&mut card);
    assert_eq!(card.name.as_deref(), Some("Unknown Card"));
    assert!(card.types.is_empty());
    assert_eq!(card.cmc, 0.0);
    assert!(card.deck_colors.contains_key("All Decks"));
    assert!(card.deck_colors.contains_key("W"));
    assert!(card.deck_colors.contains_key("WUBRG"));
    for color in constants::DECK_COLORS {
        let stats = &card.deck_colors[*color];
        assert_eq!(stats.gihwr, Some(0.0));
        assert_eq!(stats.ngd, Some(0.0));
    }
    // An existing name is kept.
    let mut named = Card::named("Bolt");
    initialize_card_data(&mut named);
    assert_eq!(named.name.as_deref(), Some("Bolt"));
}

#[test]
fn test_initialize_card_data_keys_normalized() {
    let mut card = Card::default();
    initialize_card_data(&mut card);
    for color in constants::DECK_COLORS {
        let normalized = mtga_core::utils::normalize_color_string(color);
        assert!(card.deck_colors.contains_key(&normalized), "{color}");
    }
}

#[test]
fn test_check_date() {
    assert!(check_date("2023-01-01"));
    assert!(!check_date("9999-12-31")); // future
    assert!(!check_date("invalid-date"));
    assert!(!check_date("2023-13-01")); // invalid month
    assert!(!check_date("2023-02-30"));
    assert!(!check_date("2023-01"));
    assert!(!check_date(""));
    assert!(check_date("2023-01-01-extra"));
}

#[test]
fn test_check_set_data() {
    let mut set_data = IndexMap::new();
    set_data.insert("1".to_string(), Card::named("Bolt"));
    set_data.insert("2".to_string(), Card::named("Dusk /// Dawn"));
    let missing = check_set_data(&set_data, ["Bolt", "Shock", "Dusk // Dawn"]);
    assert_eq!(missing, ["Shock"]);
}

#[test]
fn test_file_extractor_default_threshold() {
    let tmp = tempfile::tempdir().unwrap();
    let extractor = FileExtractor::new(
        None,
        None,
        None,
        None,
        constants::COLOR_WIN_RATE_GAME_COUNT_THRESHOLD_DEFAULT,
        Paths::new(tmp.path(), tmp.path()),
    );
    assert_eq!(extractor.threshold, 500);
    assert!(extractor.directory.is_none());
    // The Sets and Temp folders exist, as Python creates them on import.
    assert!(tmp.path().join("Sets").is_dir());
    assert!(tmp.path().join("Temp").is_dir());
}

#[test]
fn test_setters() {
    let mut fx = Fixture::new();
    let e = &mut fx.extractor;
    assert!(e.set_start_date("2023-01-01"));
    assert!(!e.set_start_date("9999-01-01"));
    assert_eq!(e.start_date, "2023-01-01");
    assert!(e.set_end_date("2023-02-01"));
    assert!(!e.set_end_date("nope"));
    e.set_time_period("");
    assert_eq!(e.time_period, "ALL_TIME");
    e.set_time_period("LATEST_EVENT");
    e.set_user_group("Top");
    assert_eq!(e.user_group, "Top");
    e.set_user_group("bogus");
    assert_eq!(e.user_group, "All");
    e.set_version(json!(3));
    e.set_game_count(7);
    let meta = &e.combined_data.meta;
    assert_eq!(meta["start_date"], "2023-01-01");
    assert_eq!(meta["end_date"], "2023-02-01");
    assert_eq!(meta["time_period"], "LATEST_EVENT");
    assert_eq!(meta["version"], 3);
    assert_eq!(meta["game_count"], 7);
    assert!(meta["collection_date"].as_str().unwrap().contains(':'));
    e.card_dict.insert("1".into(), Card::named("x"));
    e.clear_data();
    assert!(e.card_dict.is_empty());
    assert!(!e.combined_data.meta.contains_key("start_date"));
}

// ---------------------------------------------------------------------------
// Color ratings
// ---------------------------------------------------------------------------

fn color_ratings_payload() -> Value {
    json!([
        {"is_summary": true, "color_name": "All Decks", "games": 3000, "wins": 1700},
        {"short_name": "WU", "games": 1000, "wins": 600},
        {"short_name": "UB", "games": 2000, "wins": 1100},
    ])
}

/// test_retrieve_17lands_color_ratings_passes_threshold
#[test]
fn test_retrieve_17lands_color_ratings_passes_threshold() {
    let mut fx = Fixture::new().with_set("SET");
    let urls = fx.use_17lands(|_| ok_json(color_ratings_payload()));
    fx.extractor.threshold = 1234;
    let (ok, games) = fx.extractor.retrieve_17lands_color_ratings();
    assert!(ok);
    assert_eq!(games, 3000);
    assert_eq!(urls.lock().unwrap().len(), 1);
    // 1000 games is under the threshold; 2000 and the summary are kept.
    let ratings = fx.extractor.combined_data.color_ratings.clone().unwrap();
    assert_eq!(ratings.keys().collect::<Vec<_>>(), ["All Decks", "UB"]);
    assert_eq!(ratings["UB"], 55.0);
    assert_eq!(fx.extractor.combined_data.meta["game_count"], 3000);
}

#[test]
fn color_ratings_not_yet_available_still_succeeds() {
    let mut fx = Fixture::new().with_set("SET");
    let urls = fx.use_17lands(|_| status(404));
    let (ok, games) = fx.extractor.retrieve_17lands_color_ratings();
    assert!(ok);
    assert_eq!(games, 0);
    assert_eq!(urls.lock().unwrap().len(), 1);
    assert_eq!(
        fx.extractor.combined_data.color_ratings,
        Some(IndexMap::new())
    );
    assert_eq!(fx.extractor.combined_data.meta["game_count"], 0);
}

#[test]
fn color_ratings_blocked_is_not_retried_and_other_errors_are() {
    let mut fx = Fixture::new().with_set("SET");
    let urls = fx.use_17lands(|_| status(429));
    assert_eq!(fx.extractor.retrieve_17lands_color_ratings(), (false, 0));
    assert_eq!(urls.lock().unwrap().len(), 1);

    let urls = fx.use_17lands(|_| status(500));
    assert_eq!(fx.extractor.retrieve_17lands_color_ratings(), (false, 0));
    assert_eq!(urls.lock().unwrap().len(), 5);
}

// ---------------------------------------------------------------------------
// 17Lands card ratings
// ---------------------------------------------------------------------------

/// test_retrieve_17lands_data_success
#[test]
fn test_retrieve_17lands_data_success() {
    let mut fx = Fixture::new().with_set("M10");
    let urls = fx.use_17lands(|_| ok_json(json!({"data": [card_row("Lightning Bolt")]})));
    assert!(
        fx.extractor
            .retrieve_17lands_data(&s(&["M10"]), &s(&["All Decks"]))
    );
    assert_eq!(urls.lock().unwrap().len(), 1);
    assert!(fx.extractor.card_ratings.contains_key("Lightning Bolt"));
}

/// test_retrieve_17lands_data_fail (ATTEMPT_MAX patched to 1 in Python)
#[test]
fn test_retrieve_17lands_data_fail() {
    let mut fx = Fixture::new().with_set("M10");
    let urls = fx.use_17lands(|_| Err(FetchError("API Error".into())));
    fx.extractor.timing.attempt_max = 1;
    assert!(
        !fx.extractor
            .retrieve_17lands_data(&s(&["M10"]), &s(&["All Decks"]))
    );
    assert_eq!(urls.lock().unwrap().len(), 1);

    // With the default of five attempts it tries five times, then stops at the
    // first failing color.
    fx.extractor.timing.attempt_max = 5;
    urls.lock().unwrap().clear();
    assert!(
        !fx.extractor
            .retrieve_17lands_data(&s(&["M10"]), &s(&["All Decks", "W"]))
    );
    assert_eq!(urls.lock().unwrap().len(), 5);
}

/// test_process_card_data
#[test]
fn test_process_card_data() {
    let fx = Fixture::new();
    let mut extractor = fx.extractor;
    let stat = |gihwr, alsa| LegacyRating {
        gihwr,
        alsa,
        iwd: 1.0,
        ngd: 10,
        ohwr: 2.0,
        gpwr: 3.0,
    };
    extractor.card_ratings.insert(
        "Lightning Bolt".into(),
        LegacyCardRatings {
            image: vec!["img.jpg".into()],
            ratings: vec![
                IndexMap::from([("All Decks".to_string(), stat(60.0, 2.0))]),
                IndexMap::from([("UR".to_string(), stat(62.0, 1.5))]),
            ],
        },
    );
    let mut card = Card::named("Lightning Bolt");
    card.cmc = 1.0;
    assert!(extractor.process_card_data(&mut card));
    assert_eq!(card.image, ["img.jpg"]);
    assert_eq!(card.deck_colors["All Decks"].gihwr, Some(60.0));
    assert_eq!(card.deck_colors["All Decks"].alsa, Some(2.0));
    assert_eq!(card.deck_colors["UR"].gihwr, Some(62.0));
    assert_eq!(card.deck_colors["UR"].ngd, Some(10.0));
    // Colors without ratings stay zeroed.
    assert_eq!(card.deck_colors["W"].gihwr, Some(0.0));

    // No ratings, no name, or a color that is not a deck filter.
    assert!(!extractor.process_card_data(&mut Card::named("Unrated")));
    assert!(!extractor.process_card_data(&mut Card::default()));
    extractor.card_ratings.insert(
        "Odd".into(),
        LegacyCardRatings {
            image: vec![],
            ratings: vec![IndexMap::from([("XX".to_string(), stat(1.0, 1.0))])],
        },
    );
    assert!(extractor.process_card_data(&mut Card::named("Odd")));
}

// ---------------------------------------------------------------------------
// Arena database (test_file_extractor_db.py)
// ---------------------------------------------------------------------------

/// test_retrieve_local_arena_data_success
#[test]
fn test_retrieve_local_arena_data_success() {
    let mut fx = Fixture::new().with_set("M10");
    let db = make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    let size = fs::metadata(&db).unwrap().len();

    let (result, message, database_size) = fx.extractor.retrieve_local_arena_data(0);
    assert!(result);
    assert_eq!(
        message,
        "Unable to access local Arena data. Log in to MTGA and try again."
    );
    assert_eq!(database_size, size);

    let cards = &fx.extractor.card_dict;
    let bolt = &cards["1001"];
    assert_eq!(bolt.name.as_deref(), Some("Lightning Bolt"));
    assert_eq!(bolt.types, ["Instant"]);
    assert_eq!(bolt.colors, ["R"]);
    assert_eq!(bolt.cmc, 1.0);
    assert_eq!(bolt.mana_cost, "{R}");
    assert_eq!(bolt.rarity, "uncommon");
    assert_eq!(bolt.set, "M10");
    assert_eq!(bolt.isprimarycard, Some(1));

    // Creature first, tribes without repeats, "Land" for the colorless land.
    assert_eq!(cards["1002"].types, ["Creature"]);
    assert_eq!(cards["1002"].subtypes, ["Goblin", "Scout"]);
    assert_eq!(cards["1002"].mana_cost, "{1}{R}");
    assert_eq!(cards["1002"].cmc, 2.0);
    assert_eq!(cards["1003"].types, ["Land"]);
    assert!(cards["1003"].colors.is_empty());
    assert_eq!(cards["1003"].cmc, 0.0);
    // Tokens and untitled cards are skipped; other sets are not selected.
    assert!(!cards.contains_key("1004"));
    assert!(!cards.contains_key("1005"));
    assert!(!cards.contains_key("4001"));
    // Unknown rarity falls back to common; "NC" is colorless; an unknown color
    // id or name is dropped or fails the card's color mapping.
    assert_eq!(cards["4004"].rarity, "common");

    // The temp file was written under the data folder.
    assert!(fx.extractor.paths.temp_card_data_file().is_file());
}

#[test]
fn linked_faces_share_types_and_the_lowest_cost() {
    let mut fx = Fixture::new().with_set("M10");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    assert!(fx.extractor.retrieve_local_arena_data(0).0);
    let cards = &fx.extractor.card_dict;
    // Dusk (3001, primary) takes Dawn's type and its lower cost.
    assert_eq!(cards["3001"].name.as_deref(), Some("Dusk"));
    assert_eq!(cards["3001"].types, ["Creature", "Instant"]);
    assert_eq!(cards["3001"].cmc, 2.0);
    assert_eq!(cards["3001"].mana_cost, "{1}{W}");
    assert_eq!(cards["3001"].colors, ["W"]);
    assert_eq!(cards["3002"].types, ["Instant"]);
}

#[test]
fn digital_release_sets_replace_year_codes() {
    let mut fx = Fixture::new().with_set("OTJ");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    assert!(fx.extractor.retrieve_local_arena_data(0).0);
    let cards = &fx.extractor.card_dict;
    assert_eq!(cards["4001"].set, "OTJ");
    // Y24 with a digital release set of OTJ counts as OTJ; without one it stays Y24.
    assert_eq!(cards["4002"].set, "OTJ");
    assert!(!cards.contains_key("4003"));
    assert_eq!(cards.len(), 2);
}

#[test]
fn selecting_all_sets_and_set_substrings() {
    let mut fx = Fixture::new();
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    fx.extractor.selected_sets.arena = s(&["ALL"]);
    assert!(fx.extractor.retrieve_local_arena_data(0).0);
    let all = fx.extractor.card_dict.len();
    assert!(fx.extractor.card_dict.contains_key("4003"));
    assert!(all > 20);

    // A set matches when its code contains the selected code.
    fx.extractor.selected_sets.arena = s(&["Y2"]);
    assert!(fx.extractor.retrieve_local_arena_data(0).0);
    assert_eq!(fx.extractor.card_dict.keys().collect::<Vec<_>>(), ["4003"]);

    fx.extractor.selected_sets.arena = s(&["ZZZ"]);
    assert!(!fx.extractor.retrieve_local_arena_data(0).0);
}

#[test]
fn unchanged_database_size_reuses_the_stored_data() {
    let mut fx = Fixture::new().with_set("M10");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    let (_, _, size) = fx.extractor.retrieve_local_arena_data(0);
    // Edit the temp file; a second call with the same size must not rebuild it.
    let temp = fx.extractor.paths.temp_card_data_file();
    fs::write(&temp, r#"{"M10": {"7": {"name": "Edited"}}}"#).unwrap();
    let (ok, _, again) = fx.extractor.retrieve_local_arena_data(size);
    assert!(ok);
    assert_eq!(again, size);
    assert_eq!(fx.extractor.card_dict.len(), 1);
    assert_eq!(fx.extractor.card_dict["7"].name.as_deref(), Some("Edited"));
    // A different previous size rebuilds from the database.
    assert!(fx.extractor.retrieve_local_arena_data(size + 1).0);
    assert!(fx.extractor.card_dict.len() > 1);
}

#[test]
fn newest_database_file_wins() {
    let mut fx = Fixture::new().with_set("M10");
    let old = make_database(&fx.raw_dir(), "Raw_CardDatabase_old.mtga");
    Connection::open(&old)
        .unwrap()
        .execute(
            "UPDATE Localizations_enUS SET Loc = 'Stale Bolt' WHERE LocId = 1",
            [],
        )
        .unwrap();
    let new = make_database(&fx.raw_dir().join("sub"), "Raw_CardDatabase_new.mtga");
    let _ = new;
    // Same folder: make a newer copy of the original with a different title.
    let newer = fx.raw_dir().join("Raw_CardDatabase_newer.mtga");
    fs::copy(
        fx.raw_dir().join("sub").join("Raw_CardDatabase_new.mtga"),
        &newer,
    )
    .unwrap();
    let future = SystemTime::now() + Duration::from_secs(60);
    fs::File::options()
        .write(true)
        .open(&newer)
        .unwrap()
        .set_modified(future)
        .unwrap();
    assert!(fx.extractor.retrieve_local_arena_data(0).0);
    assert_eq!(
        fx.extractor.card_dict["1001"].name.as_deref(),
        Some("Lightning Bolt")
    );
}

#[test]
fn missing_database_fails_with_the_standard_message() {
    let mut fx = Fixture::new().with_set("M10");
    let (ok, message, size) = fx.extractor.retrieve_local_arena_data(0);
    assert!(!ok);
    assert_eq!(size, 0);
    assert_eq!(
        message,
        "Unable to access local Arena data. Log in to MTGA and try again."
    );
    // A file that is not a database fails too.
    fs::create_dir_all(fx.raw_dir()).unwrap();
    fs::write(fx.raw_dir().join("Raw_CardDatabase_bad.mtga"), "not sqlite").unwrap();
    assert!(!fx.extractor.retrieve_local_arena_data(0).0);
}

#[test]
fn database_is_found_through_the_steam_libraries() {
    let mut fx = Fixture::new().with_set("M10");
    fx.extractor.directory = None;
    // A second library declared in libraryfolders.vdf.
    let library = fx
        .home
        .parent()
        .unwrap()
        .join("second_drive")
        .join("SteamLibrary");
    let mtga_data = library.join("steamapps/common/MTGA/MTGA_Data");
    make_database(
        &mtga_data.join(constants::LOCAL_DOWNLOADS_DATA),
        "Raw_CardDatabase_x.mtga",
    );
    let config = fx.home.join(".local/share/Steam/config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
            library.display()
        ),
    )
    .unwrap();
    assert!(fx.extractor.retrieve_local_arena_data(0).0);
    assert!(fx.extractor.card_dict.contains_key("1001"));
}

#[test]
fn database_is_found_in_the_default_install_folder() {
    let mut fx = Fixture::new().with_set("M10");
    fx.extractor.directory = None;
    let mtga_data = fx
        .home
        .join(".local/share/Steam/steamapps/common/MTGA/MTGA_Data");
    make_database(
        &mtga_data.join(constants::LOCAL_DOWNLOADS_DATA),
        "Raw_CardDatabase_x.mtga",
    );
    assert!(fx.extractor.retrieve_local_arena_data(0).0);
    // On macOS the standard and Steam folders under the home are searched.
    fx.extractor.env.platform = Platform::MacOs;
    assert!(!fx.extractor.retrieve_local_arena_data(0).0);
    let mac = fx.home.join(constants::LOCAL_DATA_FOLDER_PATH_OSX_STEAM);
    make_database(
        &mac.join(constants::LOCAL_DOWNLOADS_DATA),
        "Raw_CardDatabase_x.mtga",
    );
    assert!(fx.extractor.retrieve_local_arena_data(0).0);
}

/// Rows built by hand, as test_file_extractor_db.py's mocked cursor returns.
fn row(value: Value) -> Row {
    value.as_object().unwrap().clone()
}

fn card_row_data(grpid: i64, extra: Value) -> Row {
    let mut base = row(json!({
        "expansioncode": "M10", "digitalreleaseset": "", "grpid": grpid,
        "istoken": 0, "titleid": 1, "cmc": 1, "coloridentity": "2",
        "types": "1", "oldschoolmanatext": "oR", "rarity": 2,
        "isprimarycard": 1, "linkedfacegrpids": "", "linkedfacetype": 0,
    }));
    base.extend(extra.as_object().unwrap().clone());
    base
}

#[test]
fn retrieve_local_cards_stops_at_the_first_unreadable_row() {
    let fx = Fixture::new();
    let rows = vec![
        card_row_data(1, json!({})),
        card_row_data(2, json!({"types": "1,,2"})),
        card_row_data(3, json!({})),
    ];
    let (result, data) = fx.extractor.retrieve_local_cards(&rows);
    assert!(result);
    assert_eq!(data["M10"].keys().collect::<Vec<_>>(), [&1]);

    // A missing column is an error too; nothing was read, so no result.
    let mut broken = card_row_data(1, json!({}));
    broken.remove("grpid");
    let (result, _) = fx.extractor.retrieve_local_cards(&[broken]);
    assert!(!result);

    // Upper-case column names (as the real table has them) are lowered.
    let upper: Row = card_row_data(5, json!({}))
        .into_iter()
        .map(|(k, v)| (k.to_uppercase(), v))
        .collect();
    let (result, data) = fx.extractor.retrieve_local_cards(&[upper]);
    assert!(result);
    assert!(data["M10"].contains_key(&5));
}

#[test]
fn tokens_and_untitled_cards_create_the_set_but_no_card() {
    let fx = Fixture::new();
    let rows = vec![
        card_row_data(1, json!({"istoken": 1, "expansioncode": "TKN"})),
        card_row_data(2, json!({"titleid": 0, "expansioncode": "NOT"})),
    ];
    let (result, data) = fx.extractor.retrieve_local_cards(&rows);
    assert!(!result);
    assert!(data["TKN"].is_empty());
    assert!(data["NOT"].is_empty());
}

fn local_card(
    cmc: f64,
    mana_cost: &str,
    primary: i64,
    linked_type: i64,
    types: &[i64],
) -> LocalCard {
    LocalCard {
        name_ids: vec![1],
        type_ids: types.to_vec(),
        card: Card {
            cmc,
            mana_cost: mana_cost.into(),
            isprimarycard: Some(primary),
            linkedfacetype: Some(linked_type),
            ..Card::default()
        },
        ..LocalCard::default()
    }
}

/// test_process_linked_faces
#[test]
fn test_process_linked_faces() {
    let fx = Fixture::new();
    let mut card_data = LocalCardData::new();
    card_data
        .entry("M10".into())
        .or_default()
        .insert(100, local_card(4.0, "{3}{W}", 1, 6, &[1]));
    card_data
        .entry("M10".into())
        .or_default()
        .insert(101, local_card(2.0, "{1}{W}", 0, 6, &[2]));
    let back = row(json!({
        "linkedfacegrpids": "100", "isprimarycard": 0, "linkedfacetype": 6,
        "types": "2", "oldschoolmanatext": "o1oW",
    }));
    // Process the back face first, which updates the front face (id 100).
    fx.extractor
        .process_linked_faces(&back, &mut card_data, "M10", 101);
    let front = &card_data["M10"][&100];
    assert_eq!(front.card.cmc, 2.0);
    assert_eq!(front.card.mana_cost, "{1}{W}");
    assert_eq!(front.type_ids, [1, 2]);
}

#[test]
fn linked_faces_primary_card_copies_types_and_errors_are_contained() {
    let mut card_data = LocalCardData::new();
    card_data
        .entry("M10".into())
        .or_default()
        .insert(100, local_card(2.0, "{1}{W}", 0, 6, &[2]));
    card_data
        .entry("M10".into())
        .or_default()
        .insert(101, local_card(4.0, "{3}{W}", 1, 6, &[1]));
    let front = row(json!({
        "linkedfacegrpids": "100", "isprimarycard": 1, "linkedfacetype": 6,
        "types": "1", "oldschoolmanatext": "o3oW",
    }));
    process_linked_faces(&front, &mut card_data, "M10", 101);
    assert_eq!(card_data["M10"][&101].type_ids, [1, 2]);
    // Python assigns the card's own cmc back to itself: no change.
    assert_eq!(card_data["M10"][&101].card.cmc, 4.0);

    // A linked id that is higher, empty, or unknown is skipped or logged.
    let mut unchanged = card_data.clone();
    for ids in ["", "500", "102"] {
        let r = row(json!({
            "linkedfacegrpids": ids, "isprimarycard": 0, "linkedfacetype": 6,
            "types": "1", "oldschoolmanatext": "oW",
        }));
        process_linked_faces(&r, &mut unchanged, "M10", 101);
    }
    assert_eq!(unchanged, card_data);
    // A missing key is an error that is only logged.
    process_linked_faces(
        &row(json!({"linkedfacegrpids": "100"})),
        &mut unchanged,
        "M10",
        101,
    );
    assert_eq!(unchanged, card_data);
}

/// test_assemble_stored_data_success
#[test]
fn test_assemble_stored_data_success() {
    let fx = Fixture::new();
    let card_text: CardText = [
        (1, "Lightning Bolt"),
        (100, "Instant"),
        (200, "Burn"),
        (300, "Red"),
    ]
    .into_iter()
    .map(|(k, v)| (k, v.to_string()))
    .collect();
    let enums = CardEnumerators {
        types: [(10, 100)].into(),
        subtypes: [(20, 200)].into(),
        colors: [(1, 300)].into(),
    };
    let mut card_data = LocalCardData::new();
    card_data.entry("M10".into()).or_default().insert(
        1001,
        LocalCard {
            name_ids: vec![1],
            type_ids: vec![10],
            subtype_ids: vec![20],
            color_ids: vec![1],
            card: Card::default(),
        },
    );
    assert!(
        fx.extractor
            .assemble_stored_data(&card_text, &enums, &mut card_data)
    );
    let c = &card_data["M10"][&1001].card;
    assert_eq!(c.name.as_deref(), Some("Lightning Bolt"));
    assert!(c.types.contains(&"Instant".to_string()));
    assert!(c.subtypes.contains(&"Burn".to_string()));
    assert!(c.colors.contains(&"R".to_string()));
    // The temp file has the mapped card.
    let stored: Value =
        serde_json::from_slice(&fs::read(fx.extractor.paths.temp_card_data_file()).unwrap())
            .unwrap();
    assert_eq!(stored["M10"]["1001"]["name"], "Lightning Bolt");
}

#[test]
fn assemble_stored_data_handles_unmapped_ids_and_unknown_colors() {
    let fx = Fixture::new();
    let card_text: CardText = [
        (1, "A"),
        (2, "B"),
        (3, "Creature"),
        (4, "Mauve"),
        (5, "Artifact"),
    ]
    .into_iter()
    .map(|(k, v)| (k, v.to_string()))
    .collect();
    let enums = CardEnumerators {
        types: [(1, 5), (2, 3), (3, 3)].into(),
        subtypes: HashMap_new(),
        colors: [(9, 4)].into(),
    };
    let mut card_data = LocalCardData::new();
    let cards = card_data.entry("M10".into()).or_default();
    cards.insert(
        1,
        LocalCard {
            name_ids: vec![1, 99, 2], // 99 has no text and is skipped
            type_ids: vec![1, 2, 3, 77],
            ..LocalCard::default()
        },
    );
    cards.insert(
        2,
        LocalCard {
            name_ids: vec![1],
            color_ids: vec![9], // "Mauve" is not a color
            ..LocalCard::default()
        },
    );
    // Only the first card maps fully, so the file is written.
    assert!(
        fx.extractor
            .assemble_stored_data(&card_text, &enums, &mut card_data)
    );
    let first = &card_data["M10"][&1].card;
    assert_eq!(first.name.as_deref(), Some("A // B"));
    assert_eq!(first.types, ["Creature", "Artifact"]);

    // With only the failing card, nothing maps and no file is written.
    let fx2 = Fixture::new();
    let mut only_bad = LocalCardData::new();
    only_bad.entry("M10".into()).or_default().insert(
        2,
        LocalCard {
            name_ids: vec![1],
            color_ids: vec![9],
            ..LocalCard::default()
        },
    );
    assert!(
        !fx2.extractor
            .assemble_stored_data(&card_text, &enums, &mut only_bad)
    );
    assert!(!fx2.extractor.paths.temp_card_data_file().exists());
    assert_eq!(only_bad["M10"][&2].card.name.as_deref(), Some("A"));
    assert!(only_bad["M10"][&2].card.colors.is_empty());
    assert!(
        !fx2.extractor
            .assemble_stored_data(&card_text, &enums, &mut LocalCardData::new())
    );
}

#[allow(non_snake_case)]
fn HashMap_new() -> std::collections::HashMap<i64, i64> {
    std::collections::HashMap::new()
}

#[test]
fn local_database_with_missing_tables_fails_cleanly() {
    let fx = Fixture::new();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Raw_CardDatabase_empty.mtga");
    Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE Other (x)")
        .unwrap();
    let (result, text, enums, cards) = fx.extractor.retrieve_local_database(&path);
    assert!(!result);
    assert!(text.is_empty() && cards.is_empty());
    assert_eq!(enums, CardEnumerators::default());

    // Empty localization table: nothing to build from.
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE Localizations_enUS (LocId INTEGER, Formatted INTEGER, Loc TEXT)",
        )
        .unwrap();
    assert!(!fx.extractor.retrieve_local_database(&path).0);
    // A missing file fails (and is not created).
    let missing = tmp.path().join("missing.mtga");
    assert!(!fx.extractor.retrieve_local_database(&missing).0);
    assert!(!missing.exists());
}

/// test_retrieve_stored_data
#[test]
fn test_retrieve_stored_data() {
    let mut fx = Fixture::new();
    let temp = fx.extractor.paths.temp_card_data_file();
    fs::write(
        &temp,
        json!({"M10": {"1001": {"name": "Bolt"}}, "OTJ": {"2002": {"name": "Snake"}}}).to_string(),
    )
    .unwrap();

    assert!(fx.extractor.retrieve_stored_data(&s(&["M10"])));
    assert_eq!(fx.extractor.card_dict["1001"].name.as_deref(), Some("Bolt"));
    assert_eq!(fx.extractor.card_dict["1001"].set, "M10");
    assert!(!fx.extractor.card_dict.contains_key("2002"));

    assert!(fx.extractor.retrieve_stored_data(&s(&["ALL"])));
    assert!(fx.extractor.card_dict.contains_key("1001"));
    assert!(fx.extractor.card_dict.contains_key("2002"));

    // No match, a missing file and broken JSON all fail and clear the dict.
    assert!(!fx.extractor.retrieve_stored_data(&s(&["XYZ"])));
    assert!(fx.extractor.card_dict.is_empty());
    fs::write(&temp, "{broken").unwrap();
    assert!(!fx.extractor.retrieve_stored_data(&s(&["ALL"])));
    fs::remove_file(&temp).unwrap();
    assert!(!fx.extractor.retrieve_stored_data(&s(&["ALL"])));
}

/// test_initialize_17lands_data
#[test]
fn test_initialize_17lands_data() {
    let mut fx = Fixture::new();
    let mut bolt = Card::named("Bolt");
    bolt.cmc = 1.0;
    fx.extractor.card_dict.insert("1001".into(), bolt);
    fx.extractor.initialize_17lands_data();
    let card = &fx.extractor.card_dict["1001"];
    assert!(card.deck_colors.contains_key("All Decks"));
    assert!(card.types.is_empty());
}

// ---------------------------------------------------------------------------
// Assembling and exporting
// ---------------------------------------------------------------------------

fn extractor_with_cards(count: usize) -> Fixture {
    let mut fx = Fixture::new().with_set("OTJ");
    let cards: IndexMap<String, Card> = (0..count)
        .map(|i| (i.to_string(), Card::named(format!("Card {i}"))))
        .collect();
    fx.extractor.combined_data.card_ratings = Some(cards);
    fx.extractor.time_period = "LATEST_EVENT".into();
    fx
}

/// test_export_card_data
#[test]
fn test_export_card_data() {
    let mut fx = extractor_with_cards(10);
    fx.extractor
        .combined_data
        .meta
        .insert("version".into(), json!(3));
    let invalidated = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&invalidated);
    fx.extractor.invalidate_local_set_cache = Some(Box::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let destination = fx
        .sets_dir()
        .join("OTJ_PremierDraft_All_Custom-LatestEvent-20240201_Data.json");
    fs::write(&destination, "previous dataset").unwrap();

    let filename = fx.extractor.export_card_data();

    // The stamp holds the time_period preset, so presets downloaded on the same
    // day do not overwrite each other.
    assert_eq!(
        filename,
        "OTJ_PremierDraft_All_Custom-LatestEvent-20240201_Data.json"
    );
    let written: Value = serde_json::from_slice(&fs::read(&destination).unwrap()).unwrap();
    assert_eq!(
        written,
        serde_json::to_value(&fx.extractor.combined_data).unwrap()
    );
    assert_eq!(written["card_ratings"]["3"]["name"], "Card 3");
    let entries: Vec<_> = fs::read_dir(fx.sets_dir()).unwrap().flatten().collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(invalidated.load(Ordering::SeqCst), 1);
}

/// test_failed_export_preserves_previous_dataset (validation, serialization,
/// replace). The Python "write" case patches `json.dump`; the equivalent here
/// is a Sets folder that cannot hold the staged file.
#[test]
fn test_failed_export_preserves_previous_dataset() {
    for failure in ["validation", "serialization", "replace"] {
        let mut fx = extractor_with_cards(10);
        fx.extractor.time_period = "ALL_TIME".into();
        let invalidated = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&invalidated);
        fx.extractor.invalidate_local_set_cache = Some(Box::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        let destination = fx
            .sets_dir()
            .join("OTJ_PremierDraft_All_Custom-AllTime-20240201_Data.json");
        match failure {
            "validation" => {
                fx.extractor.combined_data.card_ratings = Some(IndexMap::new());
                fs::write(&destination, b"previous dataset").unwrap();
            }
            "serialization" => {
                let cards = fx.extractor.combined_data.card_ratings.as_mut().unwrap();
                cards["0"].cmc = f64::NAN;
                fs::write(&destination, b"previous dataset").unwrap();
            }
            _ => {
                // The destination cannot be replaced: it is a folder.
                fs::create_dir_all(destination.join("keep")).unwrap();
            }
        }
        assert_eq!(fx.extractor.export_card_data(), "", "{failure}");
        assert_eq!(invalidated.load(Ordering::SeqCst), 0, "{failure}");
        if failure == "replace" {
            assert!(destination.join("keep").is_dir());
        } else {
            assert_eq!(
                fs::read(&destination).unwrap(),
                b"previous dataset",
                "{failure}"
            );
        }
        let names: Vec<_> = fs::read_dir(fx.sets_dir())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names.len(), 1, "{failure}: {names:?}");
    }
}

#[test]
fn export_fails_when_the_sets_folder_is_unusable() {
    let mut fx = extractor_with_cards(10);
    let sets = fx.sets_dir();
    fs::remove_dir_all(&sets).unwrap();
    fs::write(&sets, "a file, not a folder").unwrap();
    assert_eq!(fx.extractor.export_card_data(), "");
    // And with no selected set there is no file name.
    let mut fx = extractor_with_cards(10);
    fx.extractor.selected_sets.seventeenlands.clear();
    assert_eq!(fx.extractor.export_card_data(), "");
}

#[test]
fn assemble_set_keeps_unrated_cards_unless_matching_only() {
    let mut fx = Fixture::new();
    fx.extractor.card_ratings.insert(
        "Rated".into(),
        LegacyCardRatings {
            image: vec!["i".into()],
            ratings: vec![IndexMap::from([(
                "All Decks".to_string(),
                LegacyRating {
                    gihwr: 55.0,
                    alsa: 1.0,
                    iwd: 1.0,
                    ngd: 3,
                    ohwr: 1.0,
                    gpwr: 1.0,
                },
            )])],
        },
    );
    for (id, name) in [("1", "Rated"), ("2", "Unrated")] {
        fx.extractor.card_dict.insert(id.into(), Card::named(name));
    }
    fx.extractor.assemble_set(true);
    assert_eq!(
        fx.extractor
            .combined_data
            .card_ratings
            .as_ref()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["1"]
    );
    fx.extractor.assemble_set(false);
    let cards = fx.extractor.combined_data.card_ratings.as_ref().unwrap();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards["1"].deck_colors["All Decks"].gihwr, Some(55.0));
}

// ---------------------------------------------------------------------------
// The download pipelines
// ---------------------------------------------------------------------------

/// test_download_expansion
#[test]
fn test_download_expansion() {
    let mut fx = Fixture::new().with_set("M10");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    let urls = fx.use_17lands(|_| ok_json(json!({"data": [card_row("Lightning Bolt")]})));
    let (result, _message, size) = fx.extractor.download_expansion(0);
    assert!(result);
    assert!(size > 0);
    // One request per deck color.
    assert_eq!(urls.lock().unwrap().len(), constants::DECK_COLORS.len());
    let cards = fx.extractor.combined_data.card_ratings.as_ref().unwrap();
    assert_eq!(cards["1001"].deck_colors["All Decks"].gihwr, Some(60.0));
    assert_eq!(
        cards["1001"].image,
        ["https://www.17lands.com/static/card.jpg"]
    );
    // Narrow Arena set: cards without ratings are kept, zeroed.
    assert_eq!(cards["1002"].deck_colors["WUBRG"].gihwr, Some(0.0));
}

/// test_download_expansion with the ALL flag keeps only rated cards.
#[test]
fn download_expansion_matching_only() {
    let mut fx = Fixture::new().with_set("M10");
    fx.extractor.selected_sets.arena = s(&["ALL"]);
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    fx.use_17lands(|_| ok_json(json!({"data": [card_row("Lightning Bolt")]})));
    assert!(fx.extractor.download_expansion(0).0);
    let cards = fx.extractor.combined_data.card_ratings.as_ref().unwrap();
    assert!(
        cards
            .keys()
            .all(|id| cards[id].name_or_empty() == "Lightning Bolt")
    );
    assert!(cards.contains_key("1001") && cards.contains_key("4004"));
}

/// test_download_expansion_local_fail
#[test]
fn test_download_expansion_local_fail() {
    let mut fx = Fixture::new().with_set("M10");
    let (result, message, _) = fx.extractor.download_expansion(0);
    assert!(!result);
    assert_eq!(
        message,
        "Unable to access local Arena data. Log in to MTGA and try again."
    );
}

/// test_download_expansion_17lands_fail
#[test]
fn test_download_expansion_17lands_fail() {
    let mut fx = Fixture::new().with_set("M10");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    fx.use_17lands(|_| status(503));
    fx.extractor.timing.attempt_max = 1;
    let (result, message, _) = fx.extractor.download_expansion(0);
    assert!(!result);
    assert_eq!(message, "Couldn't Collect 17Lands Data");
}

/// test_download_card_data_success_pipeline
#[test]
fn test_download_card_data_success_pipeline() {
    let mut fx = Fixture::new().with_set("M10");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    let urls = fx.use_17lands(|_| ok_json(json!({"data": [card_row("Lightning Bolt")]})));
    fx.extractor.combined_data.color_ratings =
        Some(IndexMap::from([("All Decks".to_string(), 55.0)]));

    let (success, message, size) = fx.extractor.download_card_data(0);

    assert!(success, "{message}");
    assert!(message.contains("Download Successful"), "{message}");
    assert!(
        message.contains("17Lands Coverage: 1 / 1 cards (100.0%)"),
        "{message}"
    );
    assert!(message.contains("Archetypes Downloaded: 1"));
    assert!(message.contains("Cards with Scryfall Tags: 0 (Not yet tagged by Scryfall community)"));
    assert!(message.contains("Very few MTGA cards were found"));
    assert!(size > 0);
    assert_eq!(urls.lock().unwrap().len(), 1);

    let cards = fx.extractor.combined_data.card_ratings.as_ref().unwrap();
    assert_eq!(cards["1001"].deck_colors["All Decks"].gihwr, Some(60.0));
    // Unrated card of the target set: initialized fallback.
    assert_eq!(cards["1003"].deck_colors["All Decks"].gihwr, Some(0.0));
    // Other sets are not in the file.
    assert!(!cards.contains_key("4001"));
    // game_count was backfilled from the samples of "All Decks".
    assert_eq!(fx.extractor.combined_data.meta["game_count"], 2000);

    // The dataset was written and validated.
    let exported = fx
        .sets_dir()
        .join("M10_PremierDraft_All_Custom-AllTime-20240201_Data.json");
    assert!(exported.is_file());
}

#[test]
fn download_card_data_reports_tag_state_and_matching_only() {
    let mut fx = Fixture::new().with_set("M10");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    fx.use_17lands(|_| ok_json(json!({"data": [card_row("Lightning Bolt")]})));
    // Scryfall answers with a tag for Bolt.
    let (scryfall, _) = fetcher(|_| ok_json(json!({"data": [{"name": "Lightning Bolt"}]})));
    fx.extractor.tagger = mtga_core::scryfall_tagger::ScryfallTagger::new(
        fx.extractor.paths.raw_cache_folder().join("sf2"),
        Box::new(scryfall),
    );
    fx.extractor.tagger.delays = Delays::NONE;
    fx.extractor.combined_data.color_ratings =
        Some(IndexMap::from([("All Decks".to_string(), 55.0)]));
    let (success, message, _) = fx.extractor.download_card_data(0);
    assert!(success);
    // Both cards titled "Lightning Bolt" (1001 and 4004) get the tags.
    assert!(
        message.contains("Cards with Scryfall Tags: 2\n"),
        "{message}"
    );
    let cards = fx.extractor.combined_data.card_ratings.as_ref().unwrap();
    assert_eq!(cards["1001"].tags.len(), 11);
    assert_eq!(cards["1001"].tags[0], "removal");
    assert!(cards["1003"].tags.is_empty());
}

/// test_download_card_data_api_failure_graceful_fallback
#[test]
fn test_download_card_data_api_failure_graceful_fallback() {
    let mut fx = Fixture::new().with_set("M10");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    // 17Lands has no data yet (Day 1 release).
    fx.use_17lands(|_| status(404));
    let (success, message, _) = fx.extractor.download_card_data(0);
    // The app must report success so the JSON is saved: the UI needs the card
    // text and tooltips from it.
    assert!(success, "{message}");
    assert!(
        message.contains("17Lands data not yet available"),
        "{message}"
    );
    let cards = fx.extractor.combined_data.card_ratings.as_ref().unwrap();
    assert!(cards.contains_key("1001"));
    assert!(cards["1001"].deck_colors.contains_key("All Decks"));
    assert!(message.contains("0 cards matched"));
}

#[test]
fn download_card_data_other_failures() {
    // A network error that is not a missing set stops the download.
    let mut fx = Fixture::new().with_set("M10");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    fx.use_17lands(|_| status(500));
    let (success, message, size) = fx.extractor.download_card_data(0);
    assert!(!success);
    assert!(message.starts_with("Network Error: "), "{message}");
    assert_eq!(size, 0);

    // No local database.
    let mut fx = Fixture::new().with_set("M10");
    let (success, message, _) = fx.extractor.download_card_data(0);
    assert!(!success);
    assert!(message.starts_with("Unable to access local Arena data"));

    // The staged dataset is invalid (fewer than 10 cards): validation fails.
    let mut fx = Fixture::new().with_set("OTJ");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    fx.use_17lands(|_| status(404));
    let (success, message, _) = fx.extractor.download_card_data(0);
    assert!(!success);
    assert_eq!(message, "Dataset Validation Failed");

    // Colors exist but none passed the threshold message.
    let mut fx = Fixture::new().with_set("M10");
    make_database(&fx.raw_dir(), "Raw_CardDatabase_123.mtga");
    fx.use_17lands(|_| ok_json(json!({"data": [card_row("Lightning Bolt")]})));
    fx.extractor.combined_data.color_ratings = Some(IndexMap::new());
    fx.extractor.set_game_count(5000);
    let (success, message, _) = fx.extractor.download_card_data(0);
    assert!(success);
    assert!(
        message.starts_with(
            "Cards Downloaded, but no color archetypes met your 'Min Games' threshold."
        )
    );
}

// ---------------------------------------------------------------------------
// ArenaDatabase as a CardSource
// ---------------------------------------------------------------------------

struct CountingSource(usize);
impl CardSource for CountingSource {
    fn scryfall_collection(&mut self, ids: &[i64]) -> Result<Vec<Value>, String> {
        self.0 += 1;
        Ok(vec![json!({"arena_id": ids[0]})])
    }
}

#[test]
fn arena_database_resolves_titles_by_group_id() {
    let tmp = tempfile::tempdir().unwrap();
    let raw = tmp.path().join(constants::LOCAL_DOWNLOADS_DATA);
    make_database(&raw, "Raw_CardDatabase_new.mtga");
    let mut source = ArenaDatabase::new(Some(tmp.path().to_path_buf()));
    assert_eq!(
        source.lookup_arena_db("1001").as_deref(),
        Some("Lightning Bolt")
    );
    assert_eq!(source.lookup_arena_db("3002").as_deref(), Some("Dawn"));
    assert_eq!(source.lookup_arena_db("424242"), None);
    assert_eq!(source.lookup_arena_db("not-a-number"), None);
    // The Scryfall half does nothing unless a fallback is given.
    assert_eq!(source.scryfall_collection(&[1]), Ok(vec![]));
    let mut with = ArenaDatabase::new(None).with_fallback(Box::new(CountingSource(0)));
    assert_eq!(with.scryfall_collection(&[7]).unwrap()[0]["arena_id"], 7);
    assert_eq!(with.lookup_arena_db("1001"), None);
}

#[test]
fn arena_database_checks_every_file_newest_first_and_other_languages() {
    let tmp = tempfile::tempdir().unwrap();
    let raw = tmp.path().join(constants::LOCAL_DOWNLOADS_DATA);
    let old = make_database(&raw, "Raw_CardDatabase_old.mtga");
    let new = make_database(&raw, "Raw_CardDatabase_new.mtga");
    let set_time = |path: &Path, secs: u64| {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    };
    set_time(&old, 1_000);
    set_time(&new, 2_000);
    Connection::open(&new)
        .unwrap()
        .execute(
            "UPDATE Localizations_enUS SET Loc = 'New Bolt' WHERE LocId = 1",
            [],
        )
        .unwrap();
    // The older file knows a card the newer one lost.
    Connection::open(&new)
        .unwrap()
        .execute("DELETE FROM Cards WHERE GrpId = 1002", [])
        .unwrap();
    set_time(&old, 1_000);
    set_time(&new, 2_000);
    let mut source = ArenaDatabase::new(Some(tmp.path().to_path_buf()));
    assert_eq!(source.lookup_arena_db("1001").as_deref(), Some("New Bolt"));
    assert_eq!(
        source.lookup_arena_db("1002").as_deref(),
        Some("Goblin Guide")
    );

    // Only a non-English table has the title.
    Connection::open(&new)
        .unwrap()
        .execute_batch(
            "DELETE FROM Localizations_enUS WHERE LocId = 3; INSERT INTO Localizations_frFR VALUES (3, 1, 'Plaine');",
        )
        .unwrap();
    set_time(&new, 2_000);
    let mut source = ArenaDatabase::new(Some(tmp.path().to_path_buf()));
    assert_eq!(source.lookup_arena_db("1003").as_deref(), Some("Plaine"));
    // No folder, or an unreadable file, finds nothing.
    assert_eq!(
        ArenaDatabase::new(Some(tmp.path().join("nope"))).lookup_arena_db("1001"),
        None
    );
    fs::write(raw.join("Raw_CardDatabase_zzz.mtga"), "garbage").unwrap();
    set_time(&raw.join("Raw_CardDatabase_zzz.mtga"), 3_000);
    assert_eq!(source.lookup_arena_db("1001").as_deref(), Some("New Bolt"));
}

// ---------------------------------------------------------------------------
// Log discovery (test_linux_log_discovery.py)
// ---------------------------------------------------------------------------

fn make_steam_log(home: &Path, steam_root: &str) -> PathBuf {
    let path = home
        .join(steam_root)
        .join("steamapps/compatdata")
        .join(constants::MTGA_STEAM_APPID)
        .join("pfx/drive_c/users/steamuser")
        .join(constants::LOG_LOCATION_APPDATA_SUFFIX);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "DETAILED LOGS: ENABLED\n").unwrap();
    path
}

fn make_prefix_log(home: &Path, prefix: &str, user: &str) -> PathBuf {
    let path = home
        .join(prefix)
        .join("drive_c/users")
        .join(user)
        .join(constants::LOG_LOCATION_APPDATA_SUFFIX);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "DETAILED LOGS: ENABLED\n").unwrap();
    path
}

fn linux(home: &Path) -> Environment {
    Environment::new(home, Platform::Linux)
}

fn canonical(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn fake_home() -> (TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    (tmp, home)
}

#[test]
fn finds_log_under_each_steam_root() {
    for root in [
        ".local/share/Steam",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        "snap/steam/common/.local/share/Steam",
        ".steam/root",
    ] {
        let (_tmp, home) = fake_home();
        let expected = make_steam_log(&home, root);
        assert_eq!(
            search_arena_log_locations(&linux(&home), None, None, false),
            canonical(&expected),
            "{root}"
        );
    }
}

#[test]
fn finds_log_in_non_steam_prefix() {
    // The user directory is the real login name here, not "steamuser".
    for prefix in [".wine", "Games/magic-the-gathering-arena"] {
        let (_tmp, home) = fake_home();
        let expected = make_prefix_log(&home, prefix, "dorian");
        assert_eq!(
            search_arena_log_locations(&linux(&home), None, None, false),
            canonical(&expected),
            "{prefix}"
        );
    }
}

#[test]
fn finds_log_in_secondary_steam_library() {
    let (tmp, home) = fake_home();
    let library = tmp.path().join("second_drive/SteamLibrary");
    let path = library
        .join("steamapps/compatdata")
        .join(constants::MTGA_STEAM_APPID)
        .join("pfx/drive_c/users/steamuser")
        .join(constants::LOG_LOCATION_APPDATA_SUFFIX);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "").unwrap();
    let vdf_dir = home.join(".local/share/Steam/config");
    fs::create_dir_all(&vdf_dir).unwrap();
    fs::write(
        vdf_dir.join("libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
            library.display()
        ),
    )
    .unwrap();
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, None, false),
        canonical(&path)
    );
}

#[test]
fn prefers_most_recently_written_log() {
    let (_tmp, home) = fake_home();
    let old = make_steam_log(&home, ".local/share/Steam");
    let new = make_steam_log(&home, ".var/app/com.valvesoftware.Steam/.local/share/Steam");
    let stamp = |path: &Path, secs: u64| {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    };
    stamp(&old, 1000);
    stamp(&new, 2000);
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, None, false),
        canonical(&new)
    );
}

#[cfg(unix)]
#[test]
fn symlinked_steam_roots_are_not_returned_twice() {
    let (_tmp, home) = fake_home();
    let real = make_steam_log(&home, ".local/share/Steam");
    fs::create_dir_all(home.join(".steam")).unwrap();
    std::os::unix::fs::symlink(home.join(".local/share/Steam"), home.join(".steam/steam")).unwrap();
    let found = linux_arena_log_locations(&home);
    assert_eq!(found, [fs::canonicalize(real).unwrap()]);
}

#[test]
fn returns_empty_when_nothing_installed() {
    let (_tmp, home) = fake_home();
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, None, false),
        ""
    );
}

#[test]
fn command_line_argument_still_wins() {
    let (tmp, home) = fake_home();
    make_steam_log(&home, ".local/share/Steam");
    let manual = tmp.path().join("manual.log");
    fs::write(&manual, "").unwrap();
    let manual = manual.to_string_lossy().into_owned();
    assert_eq!(
        search_arena_log_locations(&linux(&home), Some(&manual), None, false),
        manual
    );
    // A manual path that does not exist is ignored.
    assert_ne!(
        search_arena_log_locations(&linux(&home), Some("/nowhere.log"), None, false),
        "/nowhere.log"
    );
}

#[test]
fn pinned_config_location_beats_discovery() {
    let (tmp, home) = fake_home();
    make_steam_log(&home, ".local/share/Steam");
    let pinned = tmp.path().join("pinned.log");
    fs::write(&pinned, "").unwrap();
    let pinned = pinned.to_string_lossy().into_owned();
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, Some(&pinned), true),
        pinned
    );
}

#[test]
fn missing_pinned_location_falls_back_to_discovery() {
    let (tmp, home) = fake_home();
    let expected = make_steam_log(&home, ".local/share/Steam");
    let gone = tmp.path().join("gone.log").to_string_lossy().into_owned();
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, Some(&gone), true),
        canonical(&expected)
    );
}

#[test]
fn unpinned_config_location_is_outranked_by_discovery() {
    let (tmp, home) = fake_home();
    let expected = make_steam_log(&home, ".local/share/Steam");
    let stored = tmp.path().join("stored.log");
    fs::write(&stored, "").unwrap();
    let stored = stored.to_string_lossy().into_owned();
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, Some(&stored), false),
        canonical(&expected)
    );
}

#[test]
fn unpinned_config_location_is_the_last_resort_unless_it_looks_temporary() {
    let (_tmp, home) = fake_home();
    // Not under /tmp/ or /private/var/: used as is.
    let outside = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    assert!(!outside.path().to_string_lossy().contains("/tmp/"));
    let keep = outside.path().join("keep.log");
    fs::write(&keep, "").unwrap();
    let keep_path = keep.to_string_lossy().into_owned();
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, Some(&keep_path), false),
        keep_path
    );
    // The test folders live under /tmp/ on Linux; such a path is rejected.
    let temp = tempfile::NamedTempFile::new_in("/tmp").unwrap();
    let temp_path = temp.path().to_string_lossy().into_owned();
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, Some(&temp_path), false),
        ""
    );
}

#[test]
fn macos_uses_the_library_log() {
    let (_tmp, home) = fake_home();
    let log = home.join(constants::LOG_LOCATION_OSX);
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, "").unwrap();
    let env = Environment::new(&home, Platform::MacOs);
    assert_eq!(
        search_arena_log_locations(&env, None, None, false),
        log.to_string_lossy()
    );
}

#[test]
fn bottles_prefix_with_custom_bottle_name() {
    let (_tmp, home) = fake_home();
    let expected = make_prefix_log(
        &home,
        ".var/app/com.usebottles.bottles/data/bottles/bottles/Gaming",
        "dorian",
    );
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, None, false),
        canonical(&expected)
    );
}

#[test]
fn home_with_glob_metacharacters() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home[1]");
    fs::create_dir_all(&home).unwrap();
    let expected = make_prefix_log(&home, ".wine", "dorian");
    assert_eq!(
        search_arena_log_locations(&linux(&home), None, None, false),
        canonical(&expected)
    );
}

#[test]
fn glob_does_not_match_dot_files_with_a_wildcard() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("Games/.hidden")).unwrap();
    fs::create_dir_all(tmp.path().join("Games/visible")).unwrap();
    fs::create_dir_all(tmp.path().join("Games/v2")).unwrap();
    let found = glob_expand(tmp.path(), "Games/*");
    assert_eq!(
        found,
        [
            tmp.path().join("Games/v2"),
            tmp.path().join("Games/visible")
        ]
    );
    assert_eq!(
        glob_expand(tmp.path(), "Games/v?"),
        [tmp.path().join("Games/v2")]
    );
    assert!(glob_expand(tmp.path(), "Nope/*").is_empty());
    assert_eq!(glob_expand(tmp.path(), "Games"), [tmp.path().join("Games")]);
}

/// test_get_linux_steam_library_paths
#[test]
fn test_get_linux_steam_library_paths() {
    let (_tmp, home) = fake_home();
    let vdf = "\n    \"libraryfolders\"\n    {\n        \"0\"\n        {\n            \"path\"      \"/home/user/.local/share/Steam\"\n            \"label\"     \"\"\n        }\n        \"1\"\n        {\n            \"path\"      \"/mnt/secondary_drive/SteamLibrary\"\n            \"label\"     \"\"\n        }\n    }\n";
    for config in [
        ".local/share/Steam/config/libraryfolders.vdf",
        ".local/share/Steam/steamapps/libraryfolders.vdf",
    ] {
        let path = home.join(config);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vdf).unwrap();
    }
    let paths = linux_steam_libraries(&home);
    assert!(paths.contains(&PathBuf::from("/home/user/.local/share/Steam")));
    assert!(paths.contains(&PathBuf::from("/mnt/secondary_drive/SteamLibrary")));
    // Declared twice, listed once; the well-known roots come first, in order.
    assert_eq!(
        paths
            .iter()
            .filter(|p| p.as_path() == Path::new("/mnt/secondary_drive/SteamLibrary"))
            .count(),
        1
    );
    assert_eq!(paths[0], home.join(".local/share/Steam"));
    assert_eq!(paths.len(), constants::STEAM_ROOTS_LINUX.len() + 2);
    let fx = Fixture::new();
    assert!(!fx.extractor.get_linux_steam_library_paths().is_empty());
}

#[test]
fn local_data_folder_is_the_first_existing_install() {
    let (_tmp, home) = fake_home();
    assert_eq!(local_data_folder_path_linux(&home), None);
    let wine = home.join(".wine").join(constants::_WINE_MTGA_DATA_TAIL);
    fs::create_dir_all(&wine).unwrap();
    assert_eq!(local_data_folder_path_linux(&home), Some(wine));
    // Steam wins over Wine.
    let steam = home
        .join(".local/share/Steam")
        .join(constants::_STEAM_MTGA_DATA_TAIL);
    fs::create_dir_all(&steam).unwrap();
    assert_eq!(local_data_folder_path_linux(&home), Some(steam));
}

#[test]
fn search_local_files_sorts_newest_first() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("raw");
    fs::create_dir_all(&dir).unwrap();
    for (name, secs) in [("Raw_a", 10), ("Raw_b", 30), ("Raw_c", 20), ("Other_d", 40)] {
        let path = dir.join(name);
        fs::write(&path, "").unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }
    let found = search_local_files(&[dir.clone(), tmp.path().join("missing")], &["Raw_"]);
    assert_eq!(
        found,
        [dir.join("Raw_b"), dir.join("Raw_c"), dir.join("Raw_a")]
    );
    assert!(search_local_files(&[], &["Raw_"]).is_empty());
}

// ---------------------------------------------------------------------------
// Arena directory from Player.log (test_file_extractor_extra.py,
// test_proton_arena_directory.py)
// ---------------------------------------------------------------------------

/// test_retrieve_arena_directory (the Windows branch, with a real folder)
#[test]
fn test_retrieve_arena_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp
        .path()
        .join("Program Files/Wizards of the Coast/MTGA/MTGA_Data");
    fs::create_dir_all(&data).unwrap();
    let log = tmp.path().join("log.txt");
    fs::write(
        &log,
        format!(
            "Garbage line 1\nGarbage line 2\nSome log line '{}/Managed'\n",
            data.display()
        ),
    )
    .unwrap();
    let env = Environment::new(tmp.path(), Platform::Windows);
    assert_eq!(retrieve_arena_directory(&env, &log), data.to_string_lossy());
    // The same line on Linux and macOS.
    for platform in [Platform::Linux, Platform::MacOs] {
        let env = Environment::new(tmp.path(), platform);
        assert_eq!(retrieve_arena_directory(&env, &log), data.to_string_lossy());
    }
}

#[test]
fn arena_directory_only_reads_the_first_fifty_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("MTGA_Data");
    fs::create_dir_all(&data).unwrap();
    let log = tmp.path().join("Player.log");
    let mut text = "filler\n".repeat(50);
    text.push_str(&format!("'{}/Managed'\n", data.display()));
    fs::write(&log, text).unwrap();
    let env = Environment::new(tmp.path().join("home"), Platform::Linux);
    assert_eq!(retrieve_arena_directory(&env, &log), "");
    // A missing log is an empty answer, not a panic.
    assert_eq!(
        retrieve_arena_directory(&env, &tmp.path().join("none.log")),
        ""
    );
}

/// test_wine_drive_path_maps_through_dosdevices
#[cfg(unix)]
#[test]
fn test_wine_drive_path_maps_through_dosdevices() {
    let tmp = tempfile::tempdir().unwrap();
    let steam = tmp.path().join("Steam");
    let data = steam.join("steamapps/common/MTGA/MTGA_Data");
    fs::create_dir_all(&data).unwrap();

    let prefix = tmp.path().join("compatdata/2141910/pfx");
    fs::create_dir_all(prefix.join("dosdevices")).unwrap();
    std::os::unix::fs::symlink(&steam, prefix.join("dosdevices/s:")).unwrap();

    let log_dir = prefix.join("drive_c/users/steamuser/AppData/LocalLow");
    fs::create_dir_all(&log_dir).unwrap();
    let log = log_dir.join("Player.log");
    fs::write(
        &log,
        "Mono path[0] = 'S:/steamapps/common/MTGA/MTGA_Data/Managed'\n",
    )
    .unwrap();

    let env = Environment::new(tmp.path().join("home"), Platform::Linux);
    assert_eq!(retrieve_arena_directory(&env, &log), canonical(&data));
    // Backslashes work too.
    assert_eq!(
        wine_path_to_unix(r"S:\steamapps\common\MTGA\MTGA_Data", &log),
        canonical(&data)
    );
}

/// test_unmapped_drive_returns_empty_without_fallback
#[test]
fn test_unmapped_drive_returns_empty_without_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("pfx/drive_c/Player.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, "Mono path[0] = 'Q:/nowhere/MTGA_Data/Managed'\n").unwrap();
    // The home has no default install folder either.
    let env = Environment::new(tmp.path().join("home"), Platform::Linux);
    assert_eq!(retrieve_arena_directory(&env, &log), "");
}

#[test]
fn unmapped_drive_falls_back_to_the_default_install_folder_on_linux() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let default = home
        .join(".local/share/Steam")
        .join(constants::_STEAM_MTGA_DATA_TAIL);
    fs::create_dir_all(&default).unwrap();
    let log = tmp.path().join("pfx/drive_c/Player.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, "Mono path[0] = 'Q:/nowhere/MTGA_Data/Managed'\n").unwrap();
    let env = Environment::new(&home, Platform::Linux);
    assert_eq!(
        retrieve_arena_directory(&env, &log),
        default.to_string_lossy()
    );
    // Not on macOS.
    let env = Environment::new(&home, Platform::MacOs);
    assert_eq!(retrieve_arena_directory(&env, &log), "");
}

#[test]
fn wine_paths_that_cannot_be_mapped_are_empty() {
    let tmp = tempfile::tempdir().unwrap();
    // Not a drive path, a log outside any prefix, and a prefix without dosdevices.
    assert_eq!(
        wine_path_to_unix("/usr/share", &tmp.path().join("drive_c/Player.log")),
        ""
    );
    assert_eq!(
        wine_path_to_unix("S:/x", &tmp.path().join("Player.log")),
        ""
    );
    assert_eq!(
        wine_path_to_unix("S:/x", &tmp.path().join("pfx/drive_c/Player.log")),
        ""
    );
}
