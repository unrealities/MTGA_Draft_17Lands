//! Port of `tests/test_limited_sets.py`, run against a fake fetcher so no test
//! touches the network. The 17Lands filters response is trimmed to the
//! expansions the assertions use. Each set keeps the format entries that the
//! merge reads (`LIMITED_TYPE_LIST` members), so the merged output is the same
//! as with Python's full response.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use chrono::Local;
use mtga_core::limited_sets::{
    JsonFetcher, LIMITED_SETS_VERSION, LimitedSets, REPLACE_PHRASE_DATE_SHIFT, SCRYFALL_SETS_URL,
    SEVENTEEN_LANDS_FILTERS_URL, SetDictionary, SetInfo, SetsError,
};
use serde_json::{Value, json};

type Response = Result<Value, String>;

/// Serves queued responses per URL and records each request URL.
struct FakeFetcher {
    responses: RefCell<HashMap<String, VecDeque<Response>>>,
    calls: Rc<RefCell<Vec<String>>>,
}

impl JsonFetcher for FakeFetcher {
    fn get_json(&self, url: &str) -> Result<Value, SetsError> {
        self.calls.borrow_mut().push(url.to_owned());
        let next = self
            .responses
            .borrow_mut()
            .get_mut(url)
            .and_then(VecDeque::pop_front);
        match next {
            Some(Ok(value)) => Ok(value),
            Some(Err(message)) => Err(SetsError::Request(message)),
            None => Err(SetsError::Request(format!("no response queued for {url}"))),
        }
    }
}

/// A fetcher answering each URL from `queue` (in order), plus its call log.
fn fetcher(queue: Vec<(&str, Response)>) -> (Box<dyn JsonFetcher>, Rc<RefCell<Vec<String>>>) {
    let mut responses: HashMap<String, VecDeque<Response>> = HashMap::new();
    for (url, response) in queue {
        responses
            .entry(url.to_owned())
            .or_default()
            .push_back(response);
    }
    let calls = Rc::new(RefCell::new(Vec::new()));
    let fake = FakeFetcher {
        responses: RefCell::new(responses),
        calls: Rc::clone(&calls),
    };
    (Box::new(fake), calls)
}

/// The scryfall and 17Lands answers a full `retrieve_limited_sets` makes, in
/// the order the Python test mocks them.
fn full_network(seventeen_lands: Value) -> Box<dyn JsonFetcher> {
    fetcher(vec![
        (SEVENTEEN_LANDS_FILTERS_URL, Ok(seventeen_lands)),
        (SCRYFALL_SETS_URL, Ok(scryfall_sets())),
    ])
    .0
}

fn sets_file(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("set_list.json")
}

/// Python: `SetInfo(...)` for a 17Lands-derived set in `CHECKED_SETS_COMBINED`.
fn merged_info(code: &str, start: &str, formats: &[&str]) -> SetInfo {
    SetInfo {
        arena: vec!["ALL".to_owned()],
        scryfall: vec![],
        seventeenlands: vec![code.to_owned()],
        formats: formats.iter().map(|f| (*f).to_owned()).collect(),
        set_code: code.to_owned(),
        start_date: start.to_owned(),
    }
}

/// Python: `SetInfo(arena=["ALL"], scryfall=[], seventeenlands=[code])`.
fn scryfall_entry(code: &str) -> SetInfo {
    SetInfo {
        arena: vec!["ALL".to_owned()],
        seventeenlands: vec![code.to_owned()],
        ..SetInfo::default()
    }
}

/// Python: `MOCK_URL_RESPONSE_17LANDS_FILTERS`, trimmed as described above.
fn seventeen_lands_filters() -> Value {
    json!({
        "expansions": [
            "OM1", "OTJ", "WOE", "MOM", "MAT", "SIR", "ONE", "Y23ONE", "BRO", "Y23BRO",
            "CORE", "Cube - Powered", "Cube"
        ],
        "start_dates": {
            "OM1": "2025-09-23T15:00:00Z",
            "OTJ": "2024-04-16T15:00:00Z",
            "WOE": "2023-09-05T15:00:00Z",
            "MOM": "2023-04-18T15:00:00Z",
            "MAT": "2023-05-09T15:00:00Z",
            "SIR": "2023-03-21T15:00:00Z",
            "ONE": "2023-02-07T15:00:00Z",
            "Y23ONE": "2023-02-28T15:00:00Z",
            "BRO": "2022-11-15T15:00:00Z",
            "Y23BRO": "2022-12-13T15:00:00Z",
            "CORE": "2021-03-26T00:00:00Z",
            "Cube - Powered": "2025-10-03T14:04:46.735569Z",
            "Cube": "2024-06-03T18:31:12.496522Z"
        },
        "formats_by_expansion": {
            "OM1": ["PickTwoDraft", "PickTwoTradDraft", "QuickDraft", "Sealed", "TradSealed", "Emblem_QuickDraft"],
            "OTJ": ["PremierDraft", "TradDraft", "QuickDraft", "Sealed", "TradSealed", "ArenaDirect_Sealed"],
            "WOE": ["PremierDraft", "TradDraft", "QuickDraft", "Sealed", "TradSealed"],
            "MOM": ["PremierDraft", "TradDraft", "QuickDraft", "Sealed", "TradSealed"],
            "MAT": ["PremierDraft", "QuickDraft", "TradDraft", "Sealed", "TradSealed"],
            "SIR": ["PremierDraft", "TradDraft", "Sealed", "TradSealed", "MidWeekSealed", "QuickDraft"],
            "ONE": ["PremierDraft", "TradDraft", "QuickDraft", "Sealed", "TradSealed"],
            "Y23ONE": ["PremierDraft"],
            "BRO": ["PremierDraft", "TradDraft", "QuickDraft", "Sealed", "TradSealed"],
            "Y23BRO": ["PremierDraft"],
            "CORE": ["PremierDraft"],
            "Cube - Powered": ["PremierDraft", "TradDraft"],
            "Cube": ["PremierDraft", "TradDraft", "CubeSealed"]
        }
    })
}

/// Python: `MOCK_URL_RESPONSE_SCRYFALL_SETS`, one page.
fn scryfall_sets() -> Value {
    json!({
        "object": "list",
        "has_more": false,
        "data": [
            {"object": "set", "code": "om1", "digital": true, "name": "Through the Omenpaths", "set_type": "expansion"},
            {"object": "set", "code": "mh3", "digital": true, "name": "Modern Horizons 3", "set_type": "draft_innovation"},
            {"object": "set", "code": "otj", "digital": true, "name": "Outlaws of Thunder Junction", "set_type": "expansion"},
            {"object": "set", "code": "woe", "digital": true, "name": "Wilds of Eldraine", "set_type": "expansion"},
            {"object": "set", "code": "mom", "digital": true, "name": "March of the Machine", "set_type": "expansion"},
            {"object": "set", "code": "mom", "digital": true, "name": "March of the Machine", "set_type": "expansion"},
            {"object": "set", "code": "mat", "digital": true, "name": "March of the Machine: The Aftermath", "set_type": "expansion"},
            {"object": "set", "code": "sir", "digital": true, "name": "Shadows over Innistrad Remastered", "set_type": "masters"},
            {"object": "set", "code": "one", "digital": true, "name": "Phyrexia: All Will Be One", "set_type": "expansion"},
            {"object": "set", "code": "yone", "digital": true, "parent_set_code": "one", "name": "Alchemy: Phyrexia", "block_code": "y23", "set_type": "alchemy"},
            {"object": "set", "code": "bro", "digital": true, "name": "The Brothers' War", "set_type": "expansion"},
            {"object": "set", "code": "ybro", "digital": true, "parent_set_code": "bro", "name": "Alchemy: The Brothers' War", "block_code": "y23", "set_type": "alchemy"}
        ]
    })
}

/// Python: `CHECKED_SETS_COMBINED` (the entries the assertions check), with each
/// set's format order as Python lists it.
fn checked_combined() -> Vec<(&'static str, SetInfo)> {
    const PICK_TWO_TAIL: [&str; 3] = ["PickTwoDraft", "PickTwoTradDraft", "ContenderDraft"];
    let with_tail = |head: &[&'static str]| -> Vec<&'static str> {
        head.iter().chain(PICK_TWO_TAIL.iter()).copied().collect()
    };
    let std_order = [
        "PremierDraft",
        "TradDraft",
        "QuickDraft",
        "Sealed",
        "TradSealed",
    ];
    let quick_second = [
        "PremierDraft",
        "QuickDraft",
        "TradDraft",
        "Sealed",
        "TradSealed",
    ];
    let sealed_first = [
        "PremierDraft",
        "TradDraft",
        "Sealed",
        "TradSealed",
        "QuickDraft",
    ];
    vec![
        (
            "Through the Omenpaths",
            merged_info(
                "OM1",
                "2025-09-23",
                &[
                    "PickTwoDraft",
                    "PickTwoTradDraft",
                    "QuickDraft",
                    "Sealed",
                    "TradSealed",
                    "PremierDraft",
                    "TradDraft",
                    "ContenderDraft",
                ],
            ),
        ),
        (
            "Outlaws of Thunder Junction",
            merged_info("OTJ", "2024-04-16", &with_tail(&std_order)),
        ),
        (
            "Wilds of Eldraine",
            merged_info("WOE", "2023-09-05", &with_tail(&std_order)),
        ),
        (
            "March of the Machine",
            merged_info("MOM", "2023-04-18", &with_tail(&std_order)),
        ),
        (
            "March of the Machine: The Aftermath",
            merged_info("MAT", "2023-05-09", &with_tail(&quick_second)),
        ),
        (
            "Shadows over Innistrad Remastered",
            merged_info("SIR", "2023-03-21", &with_tail(&sealed_first)),
        ),
        (
            "Phyrexia: All Will Be One",
            merged_info("ONE", "2023-02-07", &with_tail(&std_order)),
        ),
        (
            "Alchemy: Phyrexia",
            merged_info("Y23ONE", "2023-02-28", &with_tail(&quick_second)),
        ),
        (
            "The Brothers' War",
            merged_info("BRO", "2022-11-15", &with_tail(&std_order)),
        ),
        (
            "Alchemy: The Brothers' War",
            merged_info("Y23BRO", "2022-12-13", &with_tail(&quick_second)),
        ),
        (
            "CORE",
            merged_info("CORE", "2021-03-26", &with_tail(&quick_second)),
        ),
    ]
}

fn assert_sets(data: &indexmap::IndexMap<String, SetInfo>, expected: &[(&str, SetInfo)]) {
    for (name, info) in expected {
        let actual = data
            .get(*name)
            .unwrap_or_else(|| panic!("missing set {name}"));
        assert_eq!(actual, info, "SetInfo mismatch for set '{name}'");
    }
}

fn written_cache(dir: &tempfile::TempDir, sets: &mut SetDictionary) {
    let writer = LimitedSets::new(sets_file(dir), fetcher(vec![]).0);
    assert!(writer.write_sets_file(sets));
}

/// Makes the cache file look `age` old, so it counts as expired.
fn age_cache(path: &PathBuf, age: Duration) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
}

#[test]
fn retrieve_limited_sets_merges_17lands_and_scryfall() {
    let dir = tempfile::tempdir().unwrap();
    let mut sets = LimitedSets::new(sets_file(&dir), full_network(seventeen_lands_filters()));
    let output = sets.retrieve_limited_sets().clone();
    assert!(!output.data.is_empty());
    assert_sets(&output.data, &checked_combined());
}

#[test]
fn retrieve_limited_sets_reads_latest_set_from_first_expansion() {
    let dir = tempfile::tempdir().unwrap();
    let mut sets = LimitedSets::new(sets_file(&dir), full_network(seventeen_lands_filters()));
    let output = sets.retrieve_limited_sets();
    assert_eq!(output.special_events[0].set_code, "OM1");
    assert_eq!(sets.latest_set, "OM1");
}

#[test]
fn retrieve_limited_sets_writes_cache_with_dates_filled_in() {
    let dir = tempfile::tempdir().unwrap();
    let mut sets = LimitedSets::new(sets_file(&dir), full_network(seventeen_lands_filters()));
    let before = Local::now().date_naive();
    sets.retrieve_limited_sets();
    let after = Local::now().date_naive();

    // The cache holds real dates, not the placeholder.
    let reader = LimitedSets::new(sets_file(&dir), fetcher(vec![]).0);
    let (cached, ok) = reader.read_sets_file();
    assert!(ok);
    assert_eq!(cached.version, LIMITED_SETS_VERSION);
    let cube = &cached.data["Cube"];
    assert_ne!(cube.start_date, REPLACE_PHRASE_DATE_SHIFT);
    // Today minus 30 days, checked on both sides of the call in case it
    // crossed midnight.
    let expected = [before, after].map(|day| {
        (day - chrono::TimeDelta::days(30))
            .format("%Y-%m-%d")
            .to_string()
    });
    assert!(
        expected.contains(&cube.start_date),
        "got {}",
        cube.start_date
    );
    assert_eq!(cached.special_events[0].set_code, "OM1");
}

#[test]
fn retrieve_scryfall_sets_success() {
    let dir = tempfile::tempdir().unwrap();
    let (fake, _) = fetcher(vec![(SCRYFALL_SETS_URL, Ok(scryfall_sets()))]);
    let mut sets = LimitedSets::new(sets_file(&dir), fake);
    let output = sets.retrieve_scryfall_sets(2, Duration::ZERO).clone();
    assert!(!output.data.is_empty());
    let expected = [
        ("Through the Omenpaths", scryfall_entry("OM1")),
        ("Outlaws of Thunder Junction", scryfall_entry("OTJ")),
        ("Wilds of Eldraine", scryfall_entry("WOE")),
        ("March of the Machine", scryfall_entry("MOM")),
        ("March of the Machine: The Aftermath", scryfall_entry("MAT")),
        ("Shadows over Innistrad Remastered", scryfall_entry("SIR")),
        ("Phyrexia: All Will Be One", scryfall_entry("ONE")),
        ("Alchemy: Phyrexia", scryfall_entry("Y23ONE")),
        ("The Brothers' War", scryfall_entry("BRO")),
        ("Alchemy: The Brothers' War", scryfall_entry("Y23BRO")),
    ];
    assert_sets(&output.data, &expected);
    // Eleven unique names: the duplicate "March of the Machine" collapses.
    assert_eq!(output.data.len(), 11);
}

#[test]
fn retrieve_17lands_sets_success() {
    let dir = tempfile::tempdir().unwrap();
    let (fake, _) = fetcher(vec![(
        SEVENTEEN_LANDS_FILTERS_URL,
        Ok(seventeen_lands_filters()),
    )]);
    let mut sets = LimitedSets::new(sets_file(&dir), fake);
    let output = sets.retrieve_17lands_sets(2, Duration::ZERO).clone();
    assert_eq!(output.data["OM1"].set_code, "OM1");
    assert_eq!(output.data["OM1"].start_date, "2025-09-23");
    assert_eq!(output.data["Y23ONE"].set_code, "Y23ONE");
    // Cube start dates stay as the placeholder until the list is assembled.
    let cube = &output.data["Cube - Powered"];
    assert_eq!(cube.set_code, "CUBE-POWERED");
    assert_eq!(cube.start_date, REPLACE_PHRASE_DATE_SHIFT);
    assert_eq!(
        cube.formats,
        [
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft"
        ]
    );
    assert_eq!(output.data["Cube"].set_code, "CUBE");
    assert_eq!(sets.latest_set, "OM1");
}

#[test]
fn write_then_read_sets_file_success() {
    let dir = tempfile::tempdir().unwrap();
    let path = sets_file(&dir);
    let sets = LimitedSets::new(path.clone(), fetcher(vec![]).0);
    let mut data = SetDictionary {
        data: checked_combined()
            .into_iter()
            .map(|(n, i)| (n.to_owned(), i))
            .collect(),
        ..SetDictionary::default()
    };
    assert!(sets.write_sets_file(&mut data));
    assert!(path.exists());

    let (read, ok) = sets.read_sets_file();
    assert!(ok);
    assert_eq!(read.version, LIMITED_SETS_VERSION);
    assert_sets(&read.data, &checked_combined());
}

#[test]
fn append_success_keeps_cached_sets_and_drops_removed_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut cached = SetDictionary {
        data: checked_combined()
            .into_iter()
            .map(|(n, i)| (n.to_owned(), i))
            .collect(),
        ..SetDictionary::default()
    };
    cached.data.shift_remove("March of the Machine");
    cached
        .data
        .insert("Test1".to_owned(), scryfall_entry("TEST1"));
    cached
        .data
        .insert("Test2".to_owned(), scryfall_entry("TEST2"));
    written_cache(&dir, &mut cached);
    age_cache(&sets_file(&dir), Duration::from_secs(2 * 86400));

    let mut sets = LimitedSets::new(sets_file(&dir), full_network(seventeen_lands_filters()));
    let output = sets.retrieve_limited_sets();
    assert!(!output.data.is_empty());
    assert!(output.data.contains_key("Test1"));
    assert!(output.data.contains_key("Test2"));
    assert!(output.data.contains_key("March of the Machine"));
}

#[test]
fn old_cache_version_is_replaced_by_fresh_data() {
    let dir = tempfile::tempdir().unwrap();
    let old_format = r#"{"version": 0, "data": {
        "WOE": {"arena": ["WOE", "WOT"], "scryfall": ["WOE", "WOT"], "seventeenlands": ["WOE"]},
        "OTJ": {"arena": ["OTJ", "BIG"], "scryfall": ["OTJ", "BIG"], "seventeenlands": ["OTJ"]}
    }}"#;
    fs::write(sets_file(&dir), old_format).unwrap();
    // A fresh file would be used as-is, so age it to force the fetch.
    age_cache(&sets_file(&dir), Duration::from_secs(2 * 86400));

    let mut sets = LimitedSets::new(sets_file(&dir), full_network(seventeen_lands_filters()));
    let output = sets.retrieve_limited_sets();
    assert_sets(&output.data, &checked_combined());
    assert_eq!(output.data["Wilds of Eldraine"].arena, ["ALL"]);
}

#[test]
fn substitute_latest_takes_the_first_17lands_expansion() {
    let dir = tempfile::tempdir().unwrap();
    let mut sets = LimitedSets::new(
        sets_file(&dir),
        fetcher(vec![
            (
                SEVENTEEN_LANDS_FILTERS_URL,
                Ok(json!({
                    "expansions": ["MKM", "OTJ"],
                    "start_dates": {"MKM": "2024-02-06T00:00:00Z", "OTJ": "2024-04-16T15:00:00Z"},
                    "formats_by_expansion": {"MKM": ["PremierDraft"], "OTJ": ["PremierDraft"]}
                })),
            ),
            (SCRYFALL_SETS_URL, Ok(scryfall_sets())),
        ])
        .0,
    );
    let output = sets.retrieve_limited_sets();
    assert_eq!(output.special_events[0].set_code, "MKM");
}

#[test]
fn read_sets_file_with_invalid_fields_gives_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    let invalid = json!({
        "Test1": {"arena": "aDfafdfasdf", "scryfall": []},
        "Test2": {"arena": [""], "scryfall": [12345]},
        "Test3": {"start_date": ["111111111"]}
    });
    fs::write(sets_file(&dir), invalid.to_string()).unwrap();
    let sets = LimitedSets::new(sets_file(&dir), fetcher(vec![]).0);
    let (read, ok) = sets.read_sets_file();
    assert!(!ok);
    assert_eq!(
        read,
        SetDictionary {
            version: LIMITED_SETS_VERSION,
            ..SetDictionary::default()
        }
    );
}

#[test]
fn fresh_cache_is_used_without_any_request() {
    let dir = tempfile::tempdir().unwrap();
    let mut cached = SetDictionary {
        data: checked_combined()
            .into_iter()
            .map(|(n, i)| (n.to_owned(), i))
            .collect(),
        ..SetDictionary::default()
    };
    written_cache(&dir, &mut cached);

    let (fake, calls) = fetcher(vec![]);
    let mut sets = LimitedSets::new(sets_file(&dir), fake);
    let output = sets.retrieve_limited_sets();
    assert!(calls.borrow().is_empty(), "no request expected");
    assert_sets(&output.data, &checked_combined());
}

#[test]
fn expired_cache_triggers_a_fetch() {
    let dir = tempfile::tempdir().unwrap();
    let mut cached = SetDictionary::default();
    written_cache(&dir, &mut cached);
    age_cache(&sets_file(&dir), Duration::from_secs(86401));

    let (fake, calls) = fetcher(vec![
        (SEVENTEEN_LANDS_FILTERS_URL, Ok(seventeen_lands_filters())),
        (SCRYFALL_SETS_URL, Ok(scryfall_sets())),
    ]);
    let mut sets = LimitedSets::new(sets_file(&dir), fake);
    sets.retrieve_limited_sets();
    assert_eq!(
        *calls.borrow(),
        [SEVENTEEN_LANDS_FILTERS_URL, SCRYFALL_SETS_URL]
    );
}

#[test]
fn failed_fetch_leaves_an_empty_list_and_still_writes_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let (fake, calls) = fetcher(vec![]);
    let mut sets = LimitedSets::new(sets_file(&dir), fake);
    // Each source is tried twice with a 2 s wait between tries (about 4 s).
    let output = sets.retrieve_limited_sets().clone();
    assert!(output.data.is_empty());
    // 17Lands and Scryfall each get two tries.
    assert_eq!(calls.borrow().len(), 4);
    assert!(sets_file(&dir).exists());
}
