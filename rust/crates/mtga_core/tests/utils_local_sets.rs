//! Port of the dataset cases of `tests/test_utils.py`: `retrieve_local_set_list`,
//! its cache, and the persisted index. Each test uses its own temp folder.
//!
//! Python mocks `os.listdir` and `check_file_integrity`. These tests write real
//! files instead, so every dataset passes `check_file_integrity` for real.

use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use mtga_core::paths::Paths;
use mtga_core::utils::{LocalSetCache, UtilsError, read_dataset_info, retrieve_local_set_list};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

/// A dataset body with `cards` ratings (the validator needs at least 10).
fn dataset(meta: Value, cards: usize) -> String {
    let mut card_ratings = Map::new();
    for i in 0..cards {
        card_ratings.insert(
            format!("{i}"),
            json!({"name": format!("Card {i}"), "deck_colors": {"All Decks": {"gihwr": 0.5}}}),
        );
    }
    json!({"meta": meta, "card_ratings": card_ratings}).to_string()
}

fn v2_meta() -> Value {
    json!({
        "version": 2,
        "start_date": "2019-01-01",
        "end_date": "2024-07-11",
        "collection_date": "2025-11-28 10:15:45.788070",
    })
}

struct Fixture {
    _dir: TempDir,
    paths: Paths,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let paths = Paths::new(dir.path(), dir.path());
        fs::create_dir_all(paths.sets_folder()).unwrap();
        Self { _dir: dir, paths }
    }

    fn sets(&self) -> std::path::PathBuf {
        self.paths.sets_folder()
    }

    fn write(&self, name: &str, body: &str) {
        fs::write(self.sets().join(name), body).unwrap();
    }

    /// Sets the Sets folder's mtime, which drives the cache's fast path.
    fn set_folder_mtime(&self, secs_since_epoch: u64) {
        File::open(self.sets())
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(secs_since_epoch))
            .unwrap();
    }
}

/// The mock file names of `test_utils.py` (`MOCKED_DATASETS`).
const MOCKED_DATASETS: &[&str] = &[
    "MH3_PremierDraft_Data.json",
    "MH3_PremierDraft_All_Data.json",
    "MH3_PremierDraft_Side_Data.json",
    "MH3_PremierDraft_Top_Data.json",
    "OTJ_TradDraft_Middle_Data.json",
    "OTJ_PremierDraft_All.json",
    "OTJ_PremierDraft_All_Data.txt",
    "OTJ_QuickDraft_Bottom_Data.json",
    "OTJ_FakeDraft_All_Data.json",
];

/// `test_retrieve_local_set_list_skip_old`
///
/// Python compares against listing order; this port lists in sorted filename
/// order, so `OTJ_QuickDraft_Bottom` comes before `OTJ_TradDraft_Middle`.
#[test]
fn retrieve_local_set_list_skip_old() {
    let fx = Fixture::new();
    for name in MOCKED_DATASETS {
        fx.write(name, &dataset(v2_meta(), 10));
    }
    let mut cache = LocalSetCache::default();
    let (files, errors) =
        retrieve_local_set_list(&fx.paths, &mut cache, Some(&["MH3", "OTJ"]), None).unwrap();

    assert!(errors.is_empty());
    let got: Vec<(&str, &str, &str, &str, &str, i64, &str)> = files
        .iter()
        .map(|f| {
            (
                f.set_name.as_str(),
                f.event_type.as_str(),
                f.user_group.as_str(),
                f.start_date.as_str(),
                f.end_date.as_str(),
                f.game_count,
                f.collection_date.as_str(),
            )
        })
        .collect();
    let collected = "2025-11-28 10:15:45.788070";
    assert_eq!(
        got,
        vec![
            (
                "MH3",
                "PremierDraft",
                "All",
                "2019-01-01",
                "2024-07-11",
                0,
                collected
            ),
            (
                "MH3",
                "PremierDraft",
                "Top",
                "2019-01-01",
                "2024-07-11",
                0,
                collected
            ),
            (
                "OTJ",
                "QuickDraft",
                "Bottom",
                "2019-01-01",
                "2024-07-11",
                0,
                collected
            ),
            (
                "OTJ",
                "TradDraft",
                "Middle",
                "2019-01-01",
                "2024-07-11",
                0,
                collected
            ),
        ]
    );
    // file_location is the full path in the Sets folder.
    assert_eq!(
        Path::new(&files[0].file_location),
        fx.sets().join("MH3_PremierDraft_All_Data.json")
    );
}

/// `test_retrieve_local_set_list_custom_preset_label`
#[test]
fn custom_preset_label_uses_time_period() {
    let fx = Fixture::new();
    let name = "MSH_ContenderDraft_All_Custom-LatestEvent-20260708_Data.json";
    let meta = json!({
        "version": 3.0,
        "start_date": "2019-01-01",
        "end_date": "2026-07-08",
        "time_period": "LATEST_EVENT",
        "collection_date": "2026-07-08 19:36:27.000000",
    });
    fx.write(name, &dataset(meta, 10));

    let mut cache = LocalSetCache::default();
    let (files, errors) =
        retrieve_local_set_list(&fx.paths, &mut cache, Some(&["MSH"]), None).unwrap();
    assert!(errors.is_empty());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].user_group, "All (Latest Event)");
}

/// `test_retrieve_local_set_list_custom_legacy_date_label`
#[test]
fn custom_legacy_file_uses_date_range_label() {
    let fx = Fixture::new();
    let name = "OTJ_PremierDraft_All_Custom-20240416-20240503_Data.json";
    let meta = json!({
        "version": 2,
        "start_date": "2024-04-16",
        "end_date": "2024-05-03",
        "collection_date": "2024-05-03 10:15:45.788070",
    });
    fx.write(name, &dataset(meta, 10));

    let mut cache = LocalSetCache::default();
    let (files, errors) =
        retrieve_local_set_list(&fx.paths, &mut cache, Some(&["OTJ"]), None).unwrap();
    assert!(errors.is_empty());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].user_group, "All (04/16-05/03)");
}

/// Custom files without `time_period` and without the custom stamp still get a label.
#[test]
fn custom_label_falls_back_to_default_for_unknown_preset() {
    let fx = Fixture::new();
    let name = "OTJ_PremierDraft_Top_Custom-1_Data.json";
    let meta = json!({"version": 3, "start_date": "2024-04-16", "end_date": "2024-05-03", "time_period": "NOPE"});
    fx.write(name, &dataset(meta, 10));
    let info = read_dataset_info(&fx.paths, name, None, None)
        .unwrap()
        .unwrap();
    assert_eq!(info.user_group, "Top (All Time)");
}

/// `names` replaces the display name of a matching code, as Python does.
#[test]
fn names_replace_display_name_for_matching_code() {
    let fx = Fixture::new();
    fx.write("MH3_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    let mut cache = LocalSetCache::default();
    let (files, _) = retrieve_local_set_list(
        &fx.paths,
        &mut cache,
        Some(&["MH3"]),
        Some(&["Modern Horizons 3"]),
    )
    .unwrap();
    assert_eq!(files[0].set_name, "Modern Horizons 3");
}

/// Python skips a dataset whose set code is not in `codes`.
#[test]
fn codes_filter_drops_other_sets() {
    let fx = Fixture::new();
    fx.write("MH3_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    fx.write("OTJ_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    let mut cache = LocalSetCache::default();
    let (files, _) = retrieve_local_set_list(&fx.paths, &mut cache, Some(&["otj"]), None).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].set_name, "OTJ");
}

/// An empty `codes` list means "no filter", as in Python (`[]` is falsy).
#[test]
fn empty_codes_means_no_filter() {
    let fx = Fixture::new();
    fx.write("MH3_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    fx.write("OTJ_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    let mut cache = LocalSetCache::default();
    let (files, _) = retrieve_local_set_list(&fx.paths, &mut cache, Some(&[]), None).unwrap();
    assert_eq!(files.len(), 2);
}

/// A bad file is reported in the error list, and the rest still load.
#[test]
fn unreadable_dataset_is_an_error_not_a_failure() {
    let fx = Fixture::new();
    // Valid name, but the meta has no start_date: read_dataset_info fails.
    fx.write(
        "MH3_PremierDraft_All_Data.json",
        &dataset(json!({"version": 2, "end_date": "2024-07-11"}), 10),
    );
    fx.write("OTJ_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    let mut cache = LocalSetCache::default();
    let (files, errors) = retrieve_local_set_list(&fx.paths, &mut cache, None, None).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].set_name, "OTJ");
    assert_eq!(errors.len(), 1);
    assert!(matches!(errors[0], UtilsError::Dataset(_)));
}

/// `test_retrieve_local_set_list_reparses_only_changed_files`
///
/// Python counts integrity checks. This port counts `read_dataset_info` calls
/// through `dataset_reads`.
#[test]
fn retrieve_reparses_only_changed_files() {
    let fx = Fixture::new();
    for name in MOCKED_DATASETS {
        fx.write(name, &dataset(v2_meta(), 10));
    }
    let codes = Some(&["MH3", "OTJ"][..]);
    let mut cache = LocalSetCache::default();
    fx.set_folder_mtime(1_700_000_000);

    let (first, _) = retrieve_local_set_list(&fx.paths, &mut cache, codes, None).unwrap();
    let reads = cache.dataset_reads;
    assert_eq!(reads, MOCKED_DATASETS.len());

    // A sibling changed, so the folder mtime moved, but no dataset's stamp did.
    fx.set_folder_mtime(1_700_000_100);
    let (second, _) = retrieve_local_set_list(&fx.paths, &mut cache, codes, None).unwrap();
    assert_eq!(second, first);
    assert_eq!(cache.dataset_reads, reads);

    // One dataset is rewritten (its size changes): only that file is read again.
    fx.write(
        "MH3_PremierDraft_Top_Data.json",
        &dataset(v2_meta(), 10).replacen("{", "{ ", 1),
    );
    fx.set_folder_mtime(1_700_000_200);
    let (third, _) = retrieve_local_set_list(&fx.paths, &mut cache, codes, None).unwrap();
    assert_eq!(third, first);
    assert_eq!(cache.dataset_reads, reads + 1);
}

/// A cache hit (same folder mtime, cache not empty) reads nothing.
#[test]
fn retrieve_hits_cache_when_folder_unchanged() {
    let fx = Fixture::new();
    fx.write("MH3_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    fx.set_folder_mtime(1_700_000_000);
    let mut cache = LocalSetCache::default();
    retrieve_local_set_list(&fx.paths, &mut cache, None, None).unwrap();
    let reads = cache.dataset_reads;
    let (files, _) = retrieve_local_set_list(&fx.paths, &mut cache, None, None).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(cache.dataset_reads, reads);
}

/// Invalidating the cache forces a rescan, but stamps still avoid re-reading files.
#[test]
fn invalidate_forces_rescan_without_rereading_unchanged_files() {
    let fx = Fixture::new();
    fx.write("MH3_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    fx.set_folder_mtime(1_700_000_000);
    let mut cache = LocalSetCache::default();
    retrieve_local_set_list(&fx.paths, &mut cache, None, None).unwrap();
    let reads = cache.dataset_reads;

    mtga_core::utils::invalidate_local_set_cache(&mut cache);
    retrieve_local_set_list(&fx.paths, &mut cache, None, None).unwrap();
    assert_eq!(cache.dataset_reads, reads);
}

/// `test_retrieve_local_set_list_index_survives_restart`
///
/// After a restart (empty in-memory cache, index on disk) only the
/// name-rejected files are re-checked, since they never read a file. A
/// changed dataset is still read.
#[test]
fn persisted_index_survives_restart() {
    let fx = Fixture::new();
    for name in MOCKED_DATASETS {
        fx.write(name, &dataset(v2_meta(), 10));
    }
    let codes = Some(&["MH3", "OTJ"][..]);
    fx.set_folder_mtime(1_700_000_000);

    let mut first_cache = LocalSetCache::default();
    let (first, _) = retrieve_local_set_list(&fx.paths, &mut first_cache, codes, None).unwrap();
    assert!(fx.paths.dataset_index_file().exists());

    // New "process": empty in-memory cache, index on disk.
    let rejected_by_name = MOCKED_DATASETS.len() - first.len();
    let mut second_cache = LocalSetCache::default();
    let (second, _) = retrieve_local_set_list(&fx.paths, &mut second_cache, codes, None).unwrap();
    assert_eq!(second, first);
    assert_eq!(second_cache.dataset_reads, rejected_by_name);

    // A changed file is still read after a restart.
    fx.write(
        "OTJ_TradDraft_Middle_Data.json",
        &dataset(v2_meta(), 10).replacen("{", "{ ", 1),
    );
    fx.set_folder_mtime(1_700_000_300);
    let mut third_cache = LocalSetCache::default();
    retrieve_local_set_list(&fx.paths, &mut third_cache, codes, None).unwrap();
    assert_eq!(third_cache.dataset_reads, rejected_by_name + 1);
}

/// A corrupt index is ignored rather than failing the scan.
#[test]
fn corrupt_persisted_index_is_ignored() {
    let fx = Fixture::new();
    fx.write("MH3_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    fs::create_dir_all(fx.paths.temp_folder()).unwrap();
    fs::write(fx.paths.dataset_index_file(), "{not json").unwrap();
    let mut cache = LocalSetCache::default();
    let (files, errors) = retrieve_local_set_list(&fx.paths, &mut cache, None, None).unwrap();
    assert!(errors.is_empty());
    assert_eq!(files.len(), 1);
}

/// A missing Sets folder gives an empty list, not an error.
#[test]
fn missing_sets_folder_is_empty() {
    let dir = TempDir::new().unwrap();
    let paths = Paths::new(dir.path(), dir.path());
    let mut cache = LocalSetCache::default();
    let (files, errors) = retrieve_local_set_list(&paths, &mut cache, None, None).unwrap();
    assert!(files.is_empty());
    assert!(errors.is_empty());
}

/// The time-period label for each preset in the Python table.
#[test]
fn time_period_labels_match_python_table() {
    let fx = Fixture::new();
    for (i, (value, label)) in [
        ("ALL_TIME", "All Time"),
        ("LAST_WEEK", "Last Week"),
        ("ALL_EXCEPT_FIRST_WEEK", "All Except First Week"),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("OTJ_PremierDraft_All_Custom-{i}_Data.json");
        let meta = json!({"version": 2, "start_date": "a", "end_date": "b", "time_period": value});
        fx.write(&name, &dataset(meta, 10));
        let info = read_dataset_info(&fx.paths, &name, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(info.user_group, format!("All ({label})"));
    }
}

/// Only the `SET_EVENT_GROUP_Data.json` (4 segments) and 5-segment forms are accepted.
#[test]
fn read_dataset_info_rejects_bad_names() {
    let fx = Fixture::new();
    for name in [
        "MH3_PremierDraft_Data.json",
        "MH3_PremierDraft_Side_Data.json",
        "MH3_FakeDraft_All_Data.json",
        "MH3_PremierDraft_All_Data.txt",
        "a_b_c_d_e_f_Data.json",
    ] {
        assert!(
            read_dataset_info(&fx.paths, name, None, None)
                .unwrap()
                .is_none(),
            "{name}"
        );
    }
}

/// `game_count` is read as an integer, and stored as 0 when missing.
#[test]
fn game_count_is_read_as_int() {
    let fx = Fixture::new();
    let mut meta = v2_meta();
    meta["game_count"] = json!("1234");
    fx.write("MH3_PremierDraft_All_Data.json", &dataset(meta, 10));
    let info = read_dataset_info(&fx.paths, "MH3_PremierDraft_All_Data.json", None, None)
        .unwrap()
        .unwrap();
    assert_eq!(info.game_count, 1234);

    let mut meta = v2_meta();
    meta["game_count"] = json!(12.9);
    fx.write("MH3_PremierDraft_Top_Data.json", &dataset(meta, 10));
    let info = read_dataset_info(&fx.paths, "MH3_PremierDraft_Top_Data.json", None, None)
        .unwrap()
        .unwrap();
    assert_eq!(info.game_count, 12);
}

/// A `game_count` that Python's `int()` rejects is an error.
#[test]
fn game_count_garbage_is_error() {
    let fx = Fixture::new();
    let mut meta = v2_meta();
    meta["game_count"] = json!("many");
    fx.write("MH3_PremierDraft_All_Data.json", &dataset(meta, 10));
    let err =
        read_dataset_info(&fx.paths, "MH3_PremierDraft_All_Data.json", None, None).unwrap_err();
    assert!(matches!(err, UtilsError::Dataset(_)));
}

/// Version 1 reads its dates from `date_range` (`start->end`).
#[test]
fn version_one_reads_date_range() {
    let fx = Fixture::new();
    let meta = json!({"version": 1, "date_range": "2019-01-01->2024-07-11"});
    fx.write("MH3_PremierDraft_All_Data.json", &dataset(meta, 10));
    let info = read_dataset_info(&fx.paths, "MH3_PremierDraft_All_Data.json", None, None)
        .unwrap()
        .unwrap();
    assert_eq!(info.start_date, "2019-01-01");
    assert_eq!(info.end_date, "2024-07-11");
    assert_eq!(info.collection_date, "");
}

/// `names` shorter than `codes` falls back to the set code instead of failing.
#[test]
fn names_shorter_than_codes_fall_back_to_set_code() {
    let fx = Fixture::new();
    fx.write("OTJ_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    let info = read_dataset_info(
        &fx.paths,
        "OTJ_PremierDraft_All_Data.json",
        Some(&["MH3", "OTJ"]),
        Some(&["Only One"]),
    )
    .unwrap()
    .unwrap();
    assert_eq!(info.set_name, "OTJ");
}

/// `names` with a matching code replaces the set name in `read_dataset_info`.
#[test]
fn read_dataset_info_uses_names_for_matching_code() {
    let fx = Fixture::new();
    fx.write("OTJ_PremierDraft_All_Data.json", &dataset(v2_meta(), 10));
    let info = read_dataset_info(
        &fx.paths,
        "OTJ_PremierDraft_All_Data.json",
        Some(&["MH3", "OTJ"]),
        Some(&["Modern Horizons 3", "Outlaws"]),
    )
    .unwrap()
    .unwrap();
    assert_eq!(info.set_name, "Outlaws");
}
