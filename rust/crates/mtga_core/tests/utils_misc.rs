//! Port of the non-dataset cases of `tests/test_utils.py`, plus edge cases for
//! the other helpers in `src/utils.py`.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use mtga_core::constants::CARD_NAME_CORRECTIONS;
use mtga_core::paths::Paths;
use mtga_core::utils::{
    FileIntegrity, LocalSetCache, check_file_integrity, clean_string, clear_set_history,
    invalidate_local_set_cache, is_cache_stale, normalize_color_string, purge_raw_cache,
    read_local_manifest, sanitize_card_name,
};
use serde_json::json;
use tempfile::TempDir;

fn paths_in(dir: &Path) -> Paths {
    Paths::new(dir, dir)
}

/// `test_normalize_color_string` (parametrized in Python).
#[test]
fn normalize_color_string_cases() {
    let cases = [
        ("RW", "WR"),
        ("GW", "WG"),
        ("UG", "UG"),
        ("GU", "UG"),
        ("WUBRG", "WUBRG"),
        ("GRBUW", "WUBRG"),
        ("U", "U"),
        ("", ""),
        ("All Decks", "All Decks"),
        ("Auto", "Auto"),
    ];
    for (input, expected) in cases {
        assert_eq!(normalize_color_string(input), expected, "input={input:?}");
    }
}

/// Edge cases: repeats collapse, lowercase works, non-color text is dropped.
#[test]
fn normalize_color_string_edge_cases() {
    assert_eq!(normalize_color_string("wwrr"), "WR");
    assert_eq!(normalize_color_string("NC"), "");
    assert_eq!(normalize_color_string("Red / Blue"), "UBR");
}

/// `test_purge_raw_cache_removes_files`
#[test]
fn purge_raw_cache_removes_files() {
    let dir = TempDir::new().unwrap();
    let paths = paths_in(dir.path());
    let cache_dir = paths.raw_cache_folder();
    fs::create_dir_all(&cache_dir).unwrap();
    fs::write(
        cache_dir.join("otj_premierdraft_2024-01-01_2024-02-01_all_all.json"),
        "[]",
    )
    .unwrap();
    fs::write(
        cache_dir.join("otj_premierdraft_2024-01-02_2024-02-02_wu_all.json"),
        "[]",
    )
    .unwrap();

    assert_eq!(purge_raw_cache(&paths), 2);
    assert_eq!(fs::read_dir(&cache_dir).unwrap().count(), 0);
}

/// `test_purge_raw_cache_missing_dir_is_safe`
#[test]
fn purge_raw_cache_missing_dir_is_safe() {
    let dir = TempDir::new().unwrap();
    assert_eq!(purge_raw_cache(&paths_in(dir.path())), 0);
}

/// Subfolders in the cache are left alone (Python only removes files).
#[test]
fn purge_raw_cache_keeps_subfolders() {
    let dir = TempDir::new().unwrap();
    let paths = paths_in(dir.path());
    let cache_dir = paths.raw_cache_folder();
    fs::create_dir_all(cache_dir.join("nested")).unwrap();
    fs::write(cache_dir.join("a.json"), "[]").unwrap();

    assert_eq!(purge_raw_cache(&paths), 1);
    assert!(cache_dir.join("nested").is_dir());
}

/// `test_clear_set_history_removes_datasets`
#[test]
fn clear_set_history_removes_datasets() {
    let dir = TempDir::new().unwrap();
    let paths = paths_in(dir.path());
    let sets = paths.sets_folder();
    fs::create_dir_all(&sets).unwrap();
    fs::write(sets.join("MSH_PremierDraft_All_Data.json"), "{}").unwrap();
    fs::write(sets.join("BLB_QuickDraft_Top_Data.json"), "{}").unwrap();
    fs::write(sets.join("local_manifest.json"), "{}").unwrap();
    fs::write(sets.join("unrelated.txt"), "keep me").unwrap();

    let mut cache = LocalSetCache::default();
    assert_eq!(clear_set_history(&paths, &mut cache), 2);
    assert!(!sets.join("MSH_PremierDraft_All_Data.json").exists());
    assert!(!sets.join("local_manifest.json").exists());
    assert!(sets.join("unrelated.txt").exists());
}

/// Python `clear_set_history` on a missing folder returns 0.
#[test]
fn clear_set_history_missing_folder_is_zero() {
    let dir = TempDir::new().unwrap();
    let mut cache = LocalSetCache::default();
    assert_eq!(clear_set_history(&paths_in(dir.path()), &mut cache), 0);
}

/// A directory named like a dataset is not removed, so it is not counted.
#[test]
fn clear_set_history_skips_directories() {
    let dir = TempDir::new().unwrap();
    let paths = paths_in(dir.path());
    let sets = paths.sets_folder();
    fs::create_dir_all(sets.join("ODD_PremierDraft_All_Data.json")).unwrap();
    let mut cache = LocalSetCache::default();
    assert_eq!(clear_set_history(&paths, &mut cache), 0);
    assert!(sets.join("ODD_PremierDraft_All_Data.json").is_dir());
}

#[test]
fn read_local_manifest_missing_is_empty_object() {
    let dir = TempDir::new().unwrap();
    assert_eq!(read_local_manifest(&paths_in(dir.path())), json!({}));
}

#[test]
fn read_local_manifest_reads_and_tolerates_garbage() {
    let dir = TempDir::new().unwrap();
    let paths = paths_in(dir.path());
    fs::create_dir_all(paths.sets_folder()).unwrap();
    fs::write(paths.local_manifest_file(), r#"{"MSH": {"version": 2}}"#).unwrap();
    assert_eq!(read_local_manifest(&paths), json!({"MSH": {"version": 2}}));

    fs::write(paths.local_manifest_file(), "not json").unwrap();
    assert_eq!(read_local_manifest(&paths), json!({}));
}

#[test]
fn is_cache_stale_cases() {
    let dir = TempDir::new().unwrap();
    let fresh = dir.path().join("fresh.json");
    fs::write(&fresh, "{}").unwrap();
    assert!(!is_cache_stale(&fresh, 24));

    // Missing file is stale.
    assert!(is_cache_stale(&dir.path().join("missing.json"), 24));

    // Older than the window is stale.
    let old = dir.path().join("old.json");
    fs::write(&old, "{}").unwrap();
    let two_days_ago = SystemTime::now() - Duration::from_secs(2 * 24 * 3600);
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(two_days_ago)
        .unwrap();
    assert!(is_cache_stale(&old, 24));
    assert!(!is_cache_stale(&old, 72));

    // Modified in the future is not stale.
    let future = dir.path().join("future.json");
    fs::write(&future, "{}").unwrap();
    fs::File::options()
        .write(true)
        .open(&future)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(3600))
        .unwrap();
    assert!(!is_cache_stale(&future, 24));
}

#[test]
fn sanitize_card_name_cases() {
    assert_eq!(sanitize_card_name(""), "");
    let (bad, good) = CARD_NAME_CORRECTIONS[0];
    assert_eq!(sanitize_card_name(bad), good);
    // Already corrected names pass through.
    assert_eq!(sanitize_card_name(good), good);
    assert_eq!(sanitize_card_name("Plain Name"), "Plain Name");
}

/// Python applies the substring fixes in table order, one after another. The
/// first fix's output still contains the second fix's `bad` text, so the
/// second fix runs again. The port keeps that: "Bōō", not "Bō".
#[test]
fn sanitize_card_name_substring_fixes_chain_like_python() {
    let (bad, good) = CARD_NAME_CORRECTIONS[0];
    assert_eq!(
        sanitize_card_name(&format!("{bad} Extra")),
        format!("{good}ō Extra")
    );
}

#[test]
fn clean_string_cases() {
    assert_eq!(clean_string("m h.3/_x", true), "MH3X");
    assert_eq!(clean_string("m h.3/_x", false), "mh3x");
}

#[test]
fn check_file_integrity_missing_file() {
    let dir = TempDir::new().unwrap();
    let (result, _) = check_file_integrity(&dir.path().join("nope_Data.json")).unwrap();
    assert_eq!(result, FileIntegrity::ErrorMissingFile);
}

#[test]
fn check_file_integrity_bad_json_is_unreadable() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("bad.json");
    fs::write(&path, "{ broken").unwrap();
    let (result, _) = check_file_integrity(&path).unwrap();
    assert_eq!(result, FileIntegrity::ErrorUnreadableFile);
}

#[test]
fn check_file_integrity_needs_ten_cards() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("few.json");
    let cards: serde_json::Map<String, serde_json::Value> = (0..9)
        .map(|i| (i.to_string(), json!({"name": "x"})))
        .collect();
    let body =
        json!({"meta": {"version": 2, "start_date": "a", "end_date": "b"}, "card_ratings": cards});
    fs::write(&path, body.to_string()).unwrap();
    let (result, _) = check_file_integrity(&path).unwrap();
    assert_eq!(result, FileIntegrity::ErrorUnreadableFile);
}

#[test]
fn check_file_integrity_missing_meta_is_unreadable() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nometa.json");
    fs::write(&path, r#"{"card_ratings": {}}"#).unwrap();
    let (result, _) = check_file_integrity(&path).unwrap();
    assert_eq!(result, FileIntegrity::ErrorUnreadableFile);
}

#[test]
fn invalidate_keeps_working_after_clear() {
    let dir = TempDir::new().unwrap();
    let mut cache = LocalSetCache::default();
    invalidate_local_set_cache(&mut cache);
    assert_eq!(clear_set_history(&paths_in(dir.path()), &mut cache), 0);
}
