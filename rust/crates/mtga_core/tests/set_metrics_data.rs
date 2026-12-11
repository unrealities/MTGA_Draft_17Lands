//! Port of `tests/test_set_metrics.py` against the MKM and OTJ snapshots.

use std::path::{Path, PathBuf};

use mtga_core::dataset::Dataset;
use mtga_core::set_metrics::SetMetrics;
use mtga_core::utils::FileIntegrity;

fn snapshot(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/data")
        .join(file)
}

fn metrics(file: &str) -> SetMetrics {
    let mut dataset = Dataset::detached(false, None);
    assert_eq!(
        dataset.open_file(&snapshot(file)).unwrap(),
        FileIntegrity::Valid
    );
    SetMetrics::new(Some(&dataset), 1)
}

/// (colors, field, mean, std) from the 17Lands card data page.
const MKM: &[(&str, &str, f64, f64)] = &[
    ("All Decks", "gihwr", 54.6, 3.9),
    ("WU", "gihwr", 54.1, 3.7),
    ("WB", "gihwr", 54.8, 3.7),
    ("WR", "gihwr", 55.8, 3.9),
    ("WG", "gihwr", 56.0, 4.1),
    ("UB", "gihwr", 53.7, 3.8),
    ("UR", "gihwr", 54.8, 3.4),
    ("UG", "gihwr", 56.4, 3.8),
    ("BR", "gihwr", 53.6, 3.5),
    ("BG", "gihwr", 55.2, 3.5),
    ("RG", "gihwr", 53.9, 3.5),
    ("WUB", "gihwr", 51.9, 3.4),
    ("WUR", "gihwr", 53.3, 3.4),
    ("WUG", "gihwr", 56.1, 4.0),
    ("WBR", "gihwr", 51.7, 2.8),
    ("WBG", "gihwr", 54.4, 3.2),
    ("WRG", "gihwr", 53.3, 3.5),
    ("UBR", "gihwr", 54.5, 2.8),
    ("UBG", "gihwr", 55.2, 3.5),
    ("URG", "gihwr", 55.3, 3.0),
    ("BRG", "gihwr", 52.2, 2.9),
];

const OTJ: &[(&str, &str, f64, f64)] = &[
    ("All Decks", "gihwr", 54.7, 4.0),
    ("All Decks", "ohwr", 53.9, 4.3),
    ("All Decks", "gpwr", 53.1, 2.9),
    ("WU", "gihwr", 53.3, 3.1),
    ("WU", "ohwr", 51.5, 3.1),
    ("WU", "gpwr", 51.2, 1.9),
    ("WB", "gihwr", 57.4, 2.9),
    ("WB", "ohwr", 56.3, 3.1),
    ("WB", "gpwr", 55.5, 2.0),
    ("WR", "gihwr", 54.5, 3.4),
    ("WR", "ohwr", 55.2, 3.4),
    ("WR", "gpwr", 54.3, 2.1),
    ("WG", "gihwr", 57.5, 3.7),
    ("WG", "ohwr", 58.1, 4.2),
    ("WG", "gpwr", 57.0, 2.0),
    ("UB", "gihwr", 55.7, 3.6),
    ("UB", "ohwr", 53.3, 3.9),
    ("UB", "gpwr", 52.7, 2.5),
    ("UR", "gihwr", 51.9, 3.0),
    ("UR", "ohwr", 50.4, 3.4),
    ("UR", "gpwr", 49.4, 2.1),
    ("UG", "gihwr", 55.4, 4.1),
    ("UG", "ohwr", 54.0, 3.9),
    ("UG", "gpwr", 53.6, 2.1),
    ("BR", "gihwr", 53.4, 3.3),
    ("BR", "ohwr", 52.9, 3.6),
    ("BR", "gpwr", 52.5, 2.0),
    ("BG", "gihwr", 57.8, 3.7),
    ("BG", "ohwr", 56.9, 4.2),
    ("BG", "gpwr", 55.6, 2.3),
    ("RG", "gihwr", 55.4, 3.7),
    ("RG", "ohwr", 55.8, 3.7),
    ("RG", "gpwr", 55.0, 1.8),
    ("WUB", "gihwr", 52.6, 2.6),
    ("WUB", "gpwr", 48.6, 2.2),
    ("WUR", "gihwr", 48.4, 2.9),
    ("WUR", "gpwr", 47.3, 2.3),
    ("WUG", "gihwr", 52.6, 3.1),
    ("WUG", "ohwr", 51.7, 3.3),
    ("WUG", "gpwr", 50.8, 2.2),
    ("WBR", "gihwr", 51.7, 2.5),
    ("WBR", "gpwr", 50.0, 2.0),
    ("WBG", "gihwr", 55.9, 2.9),
    ("WBG", "ohwr", 54.9, 3.1),
    ("WBG", "gpwr", 54.3, 2.2),
    ("WRG", "gihwr", 54.3, 3.2),
    ("WRG", "ohwr", 54.3, 3.4),
    ("WRG", "gpwr", 53.5, 2.1),
    ("UBR", "gihwr", 52.6, 3.2),
    ("UBR", "ohwr", 50.2, 3.1),
    ("UBR", "gpwr", 49.3, 2.3),
    ("UBG", "gihwr", 55.4, 3.3),
    ("UBG", "ohwr", 53.3, 3.8),
    ("UBG", "gpwr", 52.6, 2.6),
    ("URG", "gihwr", 53.7, 3.3),
    ("URG", "ohwr", 53.5, 2.6),
    ("URG", "gpwr", 51.2, 2.1),
    ("BRG", "gihwr", 52.2, 3.1),
    ("BRG", "ohwr", 52.9, 3.1),
    ("BRG", "gpwr", 50.8, 2.3),
];

/// `test_metrics_mkm_premier`: absolute tolerance 0.1.
#[test]
fn metrics_mkm_premier() {
    let m = metrics("MKM_PremierDraft_Data_2024_5_3.json");
    for (colors, field, mean, std) in MKM {
        let (got_mean, got_std) = m.get_metrics(colors, field);
        assert!(
            (got_mean - mean).abs() <= 0.1 + 1e-9,
            "{colors} {field} mean {got_mean} vs {mean}"
        );
        assert!(
            (got_std - std).abs() <= 0.1 + 1e-9,
            "{colors} {field} std {got_std} vs {std}"
        );
    }
}

/// `test_metrics_otj_premier`: pytest's `approx(x, 0.1)` is a 10% relative tolerance.
#[test]
fn metrics_otj_premier() {
    let m = metrics("OTJ_PremierDraft_Data_2024_5_3.json");
    for (colors, field, mean, std) in OTJ {
        let (got_mean, got_std) = m.get_metrics(colors, field);
        assert!(
            (got_mean - mean).abs() <= mean * 0.1,
            "{colors} {field} mean {got_mean} vs {mean}"
        );
        assert!(
            (got_std - std).abs() <= std * 0.1,
            "{colors} {field} std {got_std} vs {std}"
        );
    }
}

/// `test_metrics_missing_set`
#[test]
fn metrics_missing_set() {
    let m = SetMetrics::new(None, 1);
    for (colors, field, _, _) in MKM {
        assert_eq!(m.get_metrics(colors, field), (0.0, 0.0));
    }
    assert_eq!(m.get_sample_count("WU", "gihwr"), 0);
}

/// `test_metrics_unknown_color`
#[test]
fn metrics_unknown_color() {
    let m = metrics("OTJ_PremierDraft_Data_2024_5_3.json");
    assert_eq!(m.get_metrics("Unknown Color", "gihwr"), (0.0, 0.0));
}

/// `test_metrics_unknown_field`
#[test]
fn metrics_unknown_field() {
    let m = metrics("OTJ_PremierDraft_Data_2024_5_3.json");
    assert_eq!(m.get_metrics("All Decks", "Unknown Field"), (0.0, 0.0));
}

/// `test_sample_count_tracks_cards_with_data`
#[test]
fn sample_count_tracks_cards_with_data() {
    let m = metrics("OTJ_PremierDraft_Data_2024_5_3.json");
    let all_decks = m.get_sample_count("All Decks", "gihwr");
    let pair = m.get_sample_count("WU", "gihwr");
    assert!(all_decks > 100);
    assert!(0 < pair && pair <= all_decks);
    assert_eq!(m.get_sample_count("WU", "not-a-field"), 0);
}

/// Python has no test for `calculate_percentile`; its value follows from the
/// normal CDF of the rounded metrics.
#[test]
fn percentile_of_the_mean_is_fifty() {
    let m = metrics("OTJ_PremierDraft_Data_2024_5_3.json");
    let (mean, std) = m.get_metrics("All Decks", "gihwr");
    assert!(std > 0.0);
    assert_eq!(m.calculate_percentile(mean, "All Decks", "gihwr"), Ok(50.0));
    let above = m
        .calculate_percentile(mean + std, "All Decks", "gihwr")
        .unwrap();
    assert!((above - 84.13).abs() < 0.01, "{above}");
    assert!(
        m.calculate_percentile(50.0, "Unknown Color", "gihwr")
            .is_err()
    );
}
