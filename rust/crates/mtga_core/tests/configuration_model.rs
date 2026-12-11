//! Model checks for `src/configuration.py`: defaults, the `field_validator`
//! fallbacks, and round-tripping a config in the layout the app writes.
//!
//! The fixture below is synthetic. It has the same keys, in the same order, as
//! the app's `config.json`, with made-up values and no personal paths.

use indexmap::IndexMap;
use mtga_core::configuration::{Configuration, Settings, read_configuration, write_configuration};
use serde_json::{Value, json};

/// A config in the app's layout (keys in Python's field order).
const FIXTURE: &str = r#"{
    "settings": {
        "table_width": 280,
        "overlay_geometry": "320x640+10+20",
        "main_window_geometry": "1280x800+0+0",
        "paned_window_sash": 300,
        "dashboard_sash": 600,
        "collapsible_states": {"sidebar_panel": false, "advisor_panel": true},
        "column_configs": {
            "pack_table": ["name", "value", "gihwr"],
            "missing_table": ["name", "alsa"],
            "taken_table": ["name", "count", "gihwr"],
            "compare_table": ["name", "gihwr", "iwd"],
            "overlay_table": ["name", "value", "gihwr"],
            "overlay_pool_table": ["name", "count", "gihwr"],
            "custom_deck_main": ["name", "count", "cmc", "types", "colors", "gihwr"]
        },
        "table_sort_states": {
            "pack": {"column": "value", "reverse": true},
            "deck_builder": {"column": "name", "reverse": false}
        },
        "column_display_orders": {"pack_table": ["value", "name"]},
        "deck_filter": "All Decks",
        "filter_format": "Names",
        "result_format": "Grade",
        "ui_size": "110%",
        "theme": "Light",
        "theme_base": "clam",
        "theme_palette": "Neutral",
        "theme_custom_path": "",
        "always_on_top": false,
        "card_colors_enabled": true,
        "draft_log_enabled": true,
        "update_notifications_enabled": false,
        "missing_notifications_enabled": true,
        "auto_sync_datasets": true,
        "show_splash_screen": false,
        "advisor_enabled": true,
        "arena_log_location": "/example/Player.log",
        "arena_log_pinned": true,
        "database_location": "/example/MTGA_Data",
        "last_run_version": "4.35"
    },
    "card_logic": {
        "minimum_creatures": 9,
        "minimum_noncreatures": 6,
        "ratings_threshold": 500,
        "alsa_weight": 0.5,
        "iwd_weight": 0.25,
        "deck_mid": {"distribution": [0, 0, 4, 3, 2, 1, 0], "maximum_card_count": 23, "recommended_creature_count": 15, "cmc_average": 3.04},
        "deck_aggro": {"distribution": [0, 2, 5, 3, 0, 0, 0], "maximum_card_count": 24, "recommended_creature_count": 17, "cmc_average": 2.4},
        "deck_control": {"distribution": [0, 0, 3, 2, 2, 1, 0], "maximum_card_count": 22, "recommended_creature_count": 10, "cmc_average": 3.68}
    },
    "features": {
        "override_scale_factor": 1.25,
        "images_enabled": true
    },
    "card_data": {
        "database_size": 1234,
        "latest_dataset": "Cube - Powered_PremierDraft_All_Data.json",
        "excluded_datasets": ["Old_PremierDraft_All_Data.json"],
        "last_check": 1700000000.5,
        "last_auto_check": 1700000100.25
    }
}"#;

fn parse(text: &str) -> Configuration {
    serde_json::from_str(text).unwrap()
}

fn to_value(config: &Configuration) -> Value {
    serde_json::to_value(config).unwrap()
}

#[test]
fn defaults_match_the_python_model() {
    // Values from src/configuration.py.
    let config = Configuration::default();
    let settings = &config.settings;
    assert_eq!(settings.table_width, 270);
    assert_eq!(settings.overlay_geometry, "300x600+50+50");
    assert_eq!(settings.main_window_geometry, "600x1080");
    assert_eq!(settings.paned_window_sash, 500);
    assert_eq!(settings.dashboard_sash, 800);
    assert_eq!(settings.deck_filter, "Auto");
    assert_eq!(settings.filter_format, "Colors");
    assert_eq!(settings.result_format, "Percentage");
    assert_eq!(settings.ui_size, "100%");
    assert_eq!(settings.theme, "Dark");
    assert_eq!(settings.theme_base, "clam");
    assert_eq!(settings.theme_palette, "Neutral");
    assert!(!settings.always_on_top);
    assert!(settings.draft_log_enabled);
    assert!(settings.advisor_enabled);
    assert!(settings.arena_log_location.is_empty());
    assert!(!settings.arena_log_pinned);
    assert_eq!(
        settings
            .column_configs
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "pack_table",
            "missing_table",
            "taken_table",
            "compare_table",
            "overlay_table",
            "overlay_pool_table"
        ]
    );
    assert_eq!(
        settings.column_configs["pack_table"],
        ["name", "value", "gihwr"]
    );

    let logic = &config.card_logic;
    assert_eq!(logic.minimum_creatures, 9);
    assert_eq!(logic.minimum_noncreatures, 6);
    assert_eq!(logic.ratings_threshold, 500);
    assert_eq!(logic.alsa_weight, 0.0);
    assert_eq!(logic.deck_mid.distribution.len(), 7);
    assert_eq!(logic.deck_mid.maximum_card_count, 23);
    assert_eq!(logic.deck_mid.cmc_average, 3.04);
    assert_eq!(logic.deck_aggro.recommended_creature_count, 17);
    assert_eq!(logic.deck_control.cmc_average, 3.68);

    assert_eq!(config.features.override_scale_factor, 0.0);
    assert!(config.features.images_enabled);
    assert_eq!(config.card_data.excluded_datasets.len(), 0);
}

#[test]
fn a_deck_type_missing_fields_defaults_to_zeros() {
    // Python: DeckType() fields default to zero, with seven zero distribution.
    let config = parse(r#"{"card_logic": {"deck_mid": {}}}"#);
    let mid = &config.card_logic.deck_mid;
    assert_eq!(mid.distribution, vec![json!(0); 7]);
    assert_eq!(mid.maximum_card_count, 0);
    assert_eq!(mid.cmc_average, 0.0);
}

#[test]
fn fixture_round_trips_unchanged() {
    let config = parse(FIXTURE);
    let written = to_value(&config);
    let original: Value = serde_json::from_str(FIXTURE).unwrap();
    assert_eq!(written, original);
}

#[test]
fn fixture_keys_keep_their_order_on_write() {
    let config = parse(FIXTURE);
    let written = to_value(&config);
    let original: Value = serde_json::from_str(FIXTURE).unwrap();
    let keys = |value: &Value| {
        value
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&written), keys(&original));
    assert_eq!(keys(&written["settings"]), keys(&original["settings"]));
}

#[test]
fn fixture_reads_and_writes_through_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    std::fs::write(&path, FIXTURE).unwrap();

    let (config, success) = read_configuration(&path);
    assert!(success);
    assert!(write_configuration(&config, &path));

    let (again, success) = read_configuration(&path);
    assert!(success);
    assert_eq!(again, config);
    assert_eq!(config.settings.table_sort_states["pack"].len(), 2);
}

#[test]
fn unknown_keys_are_dropped_on_write_like_pydantic() {
    // Python's pydantic default is extra="ignore": unknown keys are read and
    // then dropped on the next write.
    let mut value: Value = serde_json::from_str(FIXTURE).unwrap();
    value["settings"]["removed_setting"] = json!("gone");
    value["card_data"]["future_field"] = json!(1);
    let config = parse(&value.to_string());
    let written = to_value(&config);
    assert!(written["settings"].get("removed_setting").is_none());
    assert!(written["card_data"].get("future_field").is_none());
}

#[test]
fn deck_filter_outside_the_choices_falls_back_to_auto() {
    // Python: validate_deck_filter returns the field default for an unknown value.
    let config = parse(r#"{"settings": {"deck_filter": "Bogus"}}"#);
    assert_eq!(config.settings.deck_filter, "Auto");
    let config = parse(r#"{"settings": {"deck_filter": "Auto"}}"#);
    assert_eq!(config.settings.deck_filter, "Auto");
    let config = parse(r#"{"settings": {"deck_filter": "All Decks"}}"#);
    assert_eq!(config.settings.deck_filter, "All Decks");
}

#[test]
fn filter_format_only_accepts_colors_or_names() {
    // "Set Names" is a constant in Python but not in DECK_FILTER_FORMAT_LIST,
    // so it falls back.
    let config = parse(r#"{"settings": {"filter_format": "Names"}}"#);
    assert_eq!(config.settings.filter_format, "Names");
    let config = parse(r#"{"settings": {"filter_format": "Set Names"}}"#);
    assert_eq!(config.settings.filter_format, "Colors");
}

#[test]
fn result_format_and_ui_size_fall_back_when_unknown() {
    let config = parse(r#"{"settings": {"result_format": "Stars", "ui_size": "999%"}}"#);
    assert_eq!(config.settings.result_format, "Percentage");
    assert_eq!(config.settings.ui_size, "100%");

    let config = parse(r#"{"settings": {"result_format": "Rating", "ui_size": "130%"}}"#);
    assert_eq!(config.settings.result_format, "Rating");
    assert_eq!(config.settings.ui_size, "130%");
}

#[test]
fn a_bad_choice_only_resets_that_field() {
    // The validators run per field, so the rest of the file is kept.
    let config = parse(
        FIXTURE
            .replace(
                "\"deck_filter\": \"All Decks\"",
                "\"deck_filter\": \"Nope\"",
            )
            .as_str(),
    );
    assert_eq!(config.settings.deck_filter, "Auto");
    assert_eq!(config.settings.result_format, "Grade");
    assert_eq!(config.settings.table_width, 280);
}

#[test]
fn a_wrong_type_is_an_error_not_a_fallback() {
    // Pydantic's validators only run after the type check, so a number in a
    // string field fails the whole read. read_configuration turns that into
    // defaults.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    std::fs::write(&path, r#"{"settings": {"theme": 5}}"#).unwrap();
    let (config, success) = read_configuration(&path);
    assert!(!success);
    assert_eq!(config, Configuration::default());
}

#[test]
fn fields_set_in_code_are_not_validated() {
    // Python does not validate on assignment (validate_assignment is off), so a
    // bad value set in code stays until the next read.
    let settings = Settings {
        deck_filter: "Bogus".to_owned(),
        ..Settings::default()
    };
    assert_eq!(settings.deck_filter, "Bogus");
}

#[test]
fn settings_keep_arbitrary_table_sort_state_dicts() {
    let config =
        parse(r#"{"settings": {"table_sort_states": {"x": {"column": 3, "extra": [1, 2]}}}}"#);
    let sort: &IndexMap<String, serde_json::Map<String, Value>> =
        &config.settings.table_sort_states;
    assert_eq!(sort["x"]["column"], json!(3));
    assert_eq!(sort["x"]["extra"], json!([1, 2]));
}
