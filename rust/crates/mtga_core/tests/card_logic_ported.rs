//! Ports of tests/test_card_logic.py, tests/test_card_logic_extra.py (the
//! non-UI parts) and extra edge cases.

use mtga_core::card::Card;
use mtga_core::card_logic::*;
use mtga_core::constants;
use serde_json::json;
use std::collections::HashMap;

fn card(v: serde_json::Value) -> Card {
    serde_json::from_value(v).unwrap()
}

struct FakeMetrics(i64);
impl SetMetricsSource for FakeMetrics {
    fn get_metrics(&self, _c: &str, _f: &str) -> (f64, f64) {
        (55.0, 3.0)
    }
    fn get_sample_count(&self, _c: &str, _f: &str) -> i64 {
        self.0
    }
}

struct Fixed {
    mean: f64,
    std: f64,
}
impl SetMetricsSource for Fixed {
    fn get_metrics(&self, _c: &str, _f: &str) -> (f64, f64) {
        (self.mean, self.std)
    }
    fn get_sample_count(&self, _c: &str, _f: &str) -> i64 {
        0
    }
}

struct Lookup(Vec<Card>);
impl CardLookup for Lookup {
    fn get_data_by_id(&self, ids: &[String]) -> Vec<Card> {
        // Mirrors the MagicMock side_effect lists: one card per requested id.
        ids.iter()
            .filter_map(|i| i.parse::<usize>().ok())
            .filter_map(|i| self.0.get(i).cloned())
            .collect()
    }
}

fn pool(n: usize) -> Vec<Card> {
    (0..n)
        .map(|i| card(json!({"name": format!("Card {i}"), "colors": ["W", "U"]})))
        .collect()
}

// test_auto_filter_requires_per_card_coverage
#[test]
fn auto_filter_requires_per_card_coverage() {
    let top = |_: &[Card], _: &dyn SetMetricsSource| vec![vec!["W".to_string(), "U".to_string()]];
    for (count, expected) in [
        (i64::from(constants::AUTO_FILTER_MIN_CARDS) - 1, "All Decks"),
        (i64::from(constants::AUTO_FILTER_MIN_CARDS), "WU"),
    ] {
        let got = filter_options(&pool(6), "Auto", &FakeMetrics(count), top);
        assert_eq!(got, vec![expected.to_string()]);
    }
}

// test_auto_filter_waits_for_five_picks
#[test]
fn auto_filter_waits_for_five_picks() {
    let top = |_: &[Card], _: &dyn SetMetricsSource| vec![vec!["W".to_string()]];
    let got = filter_options(&pool(4), "Auto", &FakeMetrics(1000), top);
    assert_eq!(got, vec!["All Decks".to_string()]);
}

#[test]
fn filter_options_passthrough_and_empty_pair() {
    let none = |_: &[Card], _: &dyn SetMetricsSource| Vec::<Vec<String>>::new();
    assert_eq!(
        filter_options(&pool(9), "WU", &FakeMetrics(99), none),
        vec!["WU".to_string()]
    );
    assert_eq!(
        filter_options(&pool(9), "Auto", &FakeMetrics(99), none),
        vec!["All Decks".to_string()]
    );
    // Pair colors come out in WUBRG order.
    let gw = |_: &[Card], _: &dyn SetMetricsSource| vec![vec!["G".to_string(), "W".to_string()]];
    assert_eq!(
        filter_options(&pool(9), "Auto", &FakeMetrics(99), gw),
        vec!["WG".to_string()]
    );
}

// test_get_functional_cmc (extra) is covered in card_utils; re-exports work:
#[test]
fn reexports() {
    assert_eq!(
        get_functional_cmc(&card(json!({"cmc": 5, "text": "landcycling"}))),
        2
    );
    assert_eq!(
        stack_cards(&[Card::named("A"), Card::named("A")])[0].count,
        Some(2)
    );
}

// test_format_types_for_ui
#[test]
fn format_types() {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        format_types_for_ui(&s(&["Enchantment", "Creature", "Legendary"])),
        "Creature Enchantment"
    );
    assert_eq!(
        format_types_for_ui(&s(&["Artifact", "Land"])),
        "Artifact Land"
    );
    assert_eq!(format_types_for_ui(&[]), "");
    assert_eq!(
        format_types_for_ui(&s(&["Artifact", "Creature", "Creature"])),
        "Creature Artifact Creature"
    );
}

// test_get_card_colors
#[test]
fn card_colors() {
    let colors = get_card_colors("{1}{W}{U}{U}");
    assert_eq!(colors["W"], 1);
    assert_eq!(colors["U"], 2);
    assert!(!colors.contains_key("R"));
    assert!(get_card_colors("").is_empty());
    let keys: Vec<_> = get_card_colors("{G}{B}{W}").into_keys().collect();
    assert_eq!(keys, ["W", "B", "G"]);
}

// test_row_color_tag
#[test]
fn row_tags() {
    assert_eq!(row_color_tag("{1}{W}"), "white_card");
    assert_eq!(row_color_tag("{1}{W}{U}"), "gold_card");
    assert_eq!(row_color_tag("{2}"), "colorless_card");
    assert_eq!(row_color_tag("{1}{B}"), "black_card");
    assert_eq!(row_color_tag(""), "colorless_card");
    assert_eq!(row_color_tag("{R}"), "red_card");
    assert_eq!(row_color_tag("{G}{G}"), "green_card");
    assert_eq!(row_color_tag("{U}"), "blue_card");
}

// test_get_deck_metrics_empty / only_lands / creatures_and_spells
#[test]
fn deck_metrics() {
    let m = get_deck_metrics(&[]);
    assert_eq!((m.total_cards, m.cmc_average), (0, 0.0));
    assert_eq!(m.distribution_all.iter().sum::<i64>(), 0);

    let lands: Vec<Card> = (0..40)
        .map(|_| card(json!({"name": "Plains", "types": ["Land", "Basic"]})))
        .collect();
    let m = get_deck_metrics(&lands);
    assert_eq!(
        (m.total_cards, m.total_non_land_cards, m.cmc_average),
        (40, 0, 0.0)
    );

    let deck = vec![
        card(json!({"name": "Bear", "types": ["Creature"], "cmc": 2})),
        card(json!({"name": "Bear", "types": ["Creature"], "cmc": 2})),
        card(json!({"name": "Bolt", "types": ["Instant"], "cmc": 1})),
        card(json!({"name": "Big Spell", "types": ["Sorcery"], "cmc": 10})),
    ];
    let m = get_deck_metrics(&deck);
    assert_eq!(m.total_non_land_cards, 4);
    assert_eq!((m.creature_count, m.noncreature_count), (2, 2));
    assert_eq!(m.cmc_average, 3.75);
    assert_eq!(m.distribution_creatures[2], 2);
    assert_eq!(m.distribution_noncreatures[1], 1);
    assert_eq!(m.distribution_noncreatures[7], 1);
    assert_eq!(m.distribution_all[7], 1);
}

#[test]
fn deck_metrics_uses_functional_cmc() {
    let deck = vec![card(
        json!({"types": ["Creature"], "cmc": 5, "oracle_text": "landcycling"}),
    )];
    let m = get_deck_metrics(&deck);
    assert_eq!(m.distribution_creatures[2], 1);
    assert_eq!(m.cmc_average, 2.0);
}

#[test]
fn field_sort() {
    let t = |s: &str| field_process_sort(&FieldValue::Text(s.into()));
    assert_eq!(t("NA"), SortKey::Missing);
    assert_eq!(t("-"), SortKey::Missing);
    assert_eq!(t(" "), SortKey::Missing);
    assert_eq!(t("A+"), SortKey::Number(14.0));
    assert_eq!(t("C+"), SortKey::Number(8.0));
    assert_eq!(t("F"), SortKey::Number(2.0));
    assert_eq!(t("55.5%"), SortKey::Number(55.5));
    assert_eq!(t("*3.2*"), SortKey::Number(3.2));
    assert_eq!(t("1_000"), SortKey::Number(1000.0));
    assert_eq!(t("Foo"), SortKey::Other("foo".into()));
    assert_eq!(t("_1"), SortKey::Other("_1".into()));
    assert_eq!(field_process_sort(&FieldValue::None), SortKey::Missing);
    assert_eq!(
        field_process_sort(&FieldValue::Number(3.0)),
        SortKey::Number(3.0)
    );
    assert!(t("A+") > t("C+"));
    assert!(t("zzz") > t("5"));
    assert!(t("5") > t("NA"));
}

#[test]
fn copy_deck_format() {
    let deck = vec![card(json!({"name": "Plains", "count": 3})), card(json!({}))];
    let sb = vec![Card::named("Bear")];
    assert_eq!(copy_deck(&deck, &[]), "Deck\n3 Plains\n1 Unknown\n");
    assert_eq!(
        copy_deck(&deck, &sb),
        "Deck\n3 Plains\n1 Unknown\n\nSideboard\n1 Bear\n"
    );
}

fn history() -> Vec<DraftHistoryEntry> {
    vec![DraftHistoryEntry {
        pack: 1,
        pick: 1,
        cards: vec!["0".into(), "1".into()],
    }]
}

// test_export_draft_to_csv
#[test]
fn export_csv() {
    let ds = Lookup(vec![
        card(json!({"name": "Card A", "cmc": 2})),
        card(json!({"name": "Card B", "cmc": 3})),
    ]);
    let out = export_draft_to_csv(&history(), &ds, &[vec!["0".into()]]);
    let lines: Vec<_> = out.trim().split("\r\n").collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].contains("Picked"));
    assert_eq!(lines[1].split(',').nth(2), Some("1"));
    assert!(lines[1].contains("Card A"));
    assert_eq!(lines[2].split(',').nth(2), Some("0"));
    assert_eq!(lines[1], "1,1,1,Card A,,2,,,,,");
}

// test_export_draft_to_csv_edge_cases
#[test]
fn export_csv_edge_cases() {
    let ds = Lookup(vec![card(
        json!({"name": "Æther Potion", "deck_colors": {}}),
    )]);
    let h = vec![DraftHistoryEntry {
        pack: 1,
        pick: 1,
        cards: vec!["0".into()],
    }];
    let out = export_draft_to_csv(&h, &ds, &[]);
    let lines: Vec<_> = out.trim_end().split("\r\n").collect();
    assert_eq!(lines.len(), 2);
    let row: Vec<_> = lines[1].split(',').collect();
    assert_eq!(row[2], "0");
    assert!(lines[1].contains("Æther Potion"));
    assert_eq!(row[10].trim(), "");
}

#[test]
fn export_csv_quotes_stats_and_empty_history() {
    let ds = Lookup(vec![card(json!({
        "name": "A, \"B\"", "cmc": 3, "colors": ["W", "U"], "types": ["Creature", "Artifact"],
        "deck_colors": {"All Decks": {"gihwr": 55.0, "alsa": 3.25, "ata": 4.5, "iwd": 1.5}}
    }))]);
    let h = vec![DraftHistoryEntry {
        pack: 2,
        pick: 5,
        cards: vec!["0".into(), "9".into()],
    }];
    let out = export_draft_to_csv(&h, &ds, &[vec![]]);
    assert!(out.ends_with("2,5,0,\"A, \"\"B\"\"\",WU,3,Creature Artifact,55.0,3.25,4.5,1.5\r\n"));
    let empty = export_draft_to_csv(&[], &ds, &[]);
    assert_eq!(empty.lines().count(), 1);
}

// test_export_draft_to_json
#[test]
fn export_json() {
    let ds = Lookup(vec![
        card(json!({"name": "Card A", "cmc": 2})),
        Card::named("Card B"),
    ]);
    let h = vec![DraftHistoryEntry {
        pack: 1,
        pick: 1,
        cards: vec!["0".into()],
    }];
    let out = export_draft_to_json(&h, &ds, &[vec!["0".into()]]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v[0]["Cards"][0]["Picked"], json!(true));
    // json.dumps(indent=4) layout.
    assert!(out.starts_with("[\n    {\n        \"Pack\": 1,"));
    assert_eq!(export_draft_to_json(&[], &ds, &[]), "[]");
}

#[test]
fn export_json_escapes_non_ascii_like_python() {
    let ds = Lookup(vec![card(json!({"name": "Æther \u{1F600}"}))]);
    let h = vec![DraftHistoryEntry {
        pack: 1,
        pick: 1,
        cards: vec!["0".into()],
    }];
    let out = export_draft_to_json(&h, &ds, &[]);
    assert!(out.contains("\"\\u00c6ther \\ud83d\\ude00\""));
}

fn tier_data() -> TierData {
    let mut ratings = HashMap::new();
    for (n, r) in [("Push // Pull", "C+"), ("Etali, Primal Conqueror", "A+")] {
        ratings.insert(n.to_string(), r.to_string());
    }
    HashMap::from([("TIER0".to_string(), ratings)])
}

// test_tier_results
#[test]
fn tier_results() {
    let td = tier_data();
    let res = CardResult::new(
        Some(&Fixed {
            mean: 0.0,
            std: 0.0,
        }),
        Some(&td),
        "Percentage",
        1,
    );
    for (name, expected) in [
        ("Push // Pull", "C+"),
        ("Etali, Primal Conqueror", "A+"),
        ("Fake Card", "NA"),
    ] {
        let out = res.return_results(&[Card::named(name)], &["All Decks".into()], &["TIER0"]);
        assert_eq!(out[0].results[0], ResultValue::Text(expected.into()));
    }
    // Unknown tier option or no tier data.
    let out = res.return_results(&[Card::named("Push // Pull")], &[], &["TIER9"]);
    assert_eq!(out[0].results[0], ResultValue::Text("NA".into()));
    let none = CardResult::new(None, None, "Percentage", 1);
    let out = none.return_results(&[Card::named("Push // Pull")], &[], &["TIER0"]);
    assert_eq!(out[0].results[0], ResultValue::Text("NA".into()));
}

// test_card_result_empty_metrics
#[test]
fn card_result_empty_metrics() {
    let res = CardResult::new(None, None, "Percentage", 1);
    let c = card(json!({"name": "Blank Card", "colors": ["W"]}));
    let out = res.return_results(
        &[c],
        &["All Decks".into()],
        &["gihwr", "alsa", "colors", "name"],
    );
    assert_eq!(out.len(), 1);
    let r = &out[0].results;
    assert_eq!(r[0], ResultValue::Text("-".into()));
    assert_eq!(r[1], ResultValue::Text("-".into()));
    assert_eq!(r[2], ResultValue::Text("W".into()));
    assert_eq!(r[3], ResultValue::Text("Blank Card".into()));
}

fn rated(gihwr: f64) -> Card {
    card(
        json!({"name": "X", "deck_colors": {"All Decks": {"gihwr": gihwr, "alsa": 4.5}, "WG": {"gihwr": 60.0}}}),
    )
}

// Stands in for test_otj_grades (the real one needs Dataset + SetMetrics).
#[test]
fn card_result_grades_and_ratings() {
    let m = Fixed {
        mean: 55.0,
        std: 3.0,
    };
    let grade = CardResult::new(Some(&m), None, "Grade", 1);
    let all = vec!["All Decks".to_string()];
    let g = |wr: f64| grade.return_results(&[rated(wr)], &all, &["gihwr"])[0].results[0].clone();
    assert_eq!(g(61.0), ResultValue::Text("A+".into()));
    assert_eq!(g(59.0), ResultValue::Text("A-".into()));
    assert_eq!(g(58.0), ResultValue::Text("B+".into()));
    assert_eq!(g(55.0), ResultValue::Text("C+".into()));
    assert_eq!(g(40.0), ResultValue::Text("F ".into()));
    // Different color key, and non-win-rate columns stay raw.
    let wg = grade.return_results(&[rated(50.0)], &["WG".into()], &["gihwr", "alsa"]);
    assert_eq!(wg[0].results[0], ResultValue::Text("A-".into()));
    assert_eq!(wg[0].results[1], ResultValue::Text("-".into()));
    let all_alsa = grade.return_results(&[rated(50.0)], &all, &["alsa", "value", "ngp"]);
    assert_eq!(all_alsa[0].results[0], ResultValue::Float(4.5));
    assert_eq!(all_alsa[0].results[1], ResultValue::Int(0));
    assert_eq!(all_alsa[0].results[2], ResultValue::Text("NA".into()));

    let rating = CardResult::new(Some(&m), None, "Rating", 1);
    let r = rating.return_results(&[rated(55.0)], &all, &["gihwr"]);
    // lower = 55 - 5.01, upper = 61; (5.01 / 11.01) * 5 = 2.27 -> 2.3
    assert_eq!(r[0].results[0], ResultValue::Float(2.3));
    let r = rating.return_results(&[rated(99.0)], &all, &["gihwr"]);
    assert_eq!(r[0].results[0], ResultValue::Float(5.0));

    // Percentage format and zero std leave the number alone.
    let pct = CardResult::new(Some(&m), None, "Percentage", 1);
    assert_eq!(
        pct.return_results(&[rated(61.0)], &all, &["gihwr"])[0].results[0],
        ResultValue::Float(61.0)
    );
    let flat = Fixed {
        mean: 55.0,
        std: 0.0,
    };
    let z = CardResult::new(Some(&flat), None, "Grade", 1);
    assert_eq!(
        z.return_results(&[rated(61.0)], &all, &["gihwr"])[0].results[0],
        ResultValue::Float(61.0)
    );
}

#[test]
fn format_win_rate_cases() {
    let m = Fixed {
        mean: 55.0,
        std: 3.0,
    };
    let f = |v: ResultValue, field: &str, fmt: &str| {
        format_win_rate(&v, "All Decks", field, Some(&m), fmt)
    };
    assert_eq!(f(ResultValue::Float(0.0), "gihwr", "Grade"), "-");
    assert_eq!(f(ResultValue::Text("-".into()), "gihwr", "Grade"), "-");
    assert_eq!(f(ResultValue::Float(61.0), "gihwr", "Grade"), "A+");
    assert_eq!(f(ResultValue::Float(40.0), "gihwr", "Grade"), "F");
    assert_eq!(f(ResultValue::Float(55.0), "gihwr", "Grade"), "C+");
    assert_eq!(f(ResultValue::Float(57.123), "gihwr", "Percentage"), "57.1");
    assert_eq!(f(ResultValue::Float(57.123), "alsa", "Grade"), "57.1");
    assert_eq!(f(ResultValue::Int(7), "alsa", "Grade"), "7");
    assert_eq!(f(ResultValue::Float(61.0), "gihwr", "Rating"), "5.0");
    assert_eq!(f(ResultValue::Float(10.0), "gihwr", "Rating"), "0.0");
    assert_eq!(
        format_win_rate(
            &ResultValue::Float(61.0),
            "All Decks",
            "gihwr",
            None,
            "Grade"
        ),
        "61.0"
    );
}
