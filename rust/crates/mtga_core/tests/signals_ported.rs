//! Ports of tests/test_signals.py.

use mtga_core::card::Card;
use mtga_core::card_logic::{CardLookup, SetMetricsSource};
use mtga_core::signals::SignalCalculator;
use serde_json::json;

struct Metrics(f64, f64);
impl SetMetricsSource for Metrics {
    fn get_metrics(&self, _c: &str, _f: &str) -> (f64, f64) {
        (self.0, self.1)
    }
    fn get_sample_count(&self, _c: &str, _f: &str) -> i64 {
        0
    }
}

struct Dataset(Vec<Card>);
impl CardLookup for Dataset {
    fn get_data_by_id(&self, _ids: &[String]) -> Vec<Card> {
        self.0.clone()
    }
}

fn card(colors: &[&str], gihwr: f64, ata: Option<f64>) -> Card {
    let mut stats = json!({"gihwr": gihwr});
    if let Some(a) = ata {
        stats["ata"] = json!(a);
    }
    serde_json::from_value(json!({"colors": colors, "deck_colors": {"All Decks": stats}})).unwrap()
}

// test_calculate_wheel_signals
#[test]
fn calculate_wheel_signals() {
    let calc = SignalCalculator::new(&Metrics(55.0, 0.0));
    let ds = Dataset(vec![card(&["W"], 60.0, None), card(&["U"], 50.0, None)]);
    let current = vec![card(&["W"], 60.0, None)];
    let s = calc.calculate_wheel_signals(&current, &["1".into(), "2".into()], &ds);
    assert_eq!(s["W"], 20.0);
    assert_eq!(s["U"], 0.0);
    let keys: Vec<_> = s.keys().map(String::as_str).collect();
    assert_eq!(keys, ["W", "U", "B", "R", "G"]);
}

#[test]
fn wheel_signal_needs_enough_retention() {
    let calc = SignalCalculator::new(&Metrics(55.0, 0.0));
    let ds = Dataset(vec![card(&["W"], 65.0, None)]);
    // 10% of the P1P1 quality came back: below the 30% threshold.
    let s = calc.calculate_wheel_signals(&[card(&["W"], 56.0, None)], &[], &ds);
    assert_eq!(s["W"], 0.0);
    let s = calc.calculate_wheel_signals(&[], &[], &ds);
    assert_eq!(s["W"], 0.0);
}

// test_signal_calculation_logic
#[test]
fn signal_calculation_logic() {
    let calc = SignalCalculator::new(&Metrics(55.0, 0.0));
    let pack = vec![
        card(&["W"], 60.0, Some(2.0)),
        card(&["U"], 50.0, Some(2.0)),
        card(&["R"], 60.0, Some(7.0)),
        card(&["G", "B"], 57.0, Some(4.0)),
    ];
    let s = calc.calculate_pack_signals(&pack, 5.0);
    assert_eq!(s["W"], 15.0);
    assert_eq!(s["U"], 0.0);
    assert_eq!(s["R"], 0.0);
    assert_eq!(s["G"], 2.0);
    assert_eq!(s["B"], 2.0);
}

#[test]
fn baseline_defaults_and_mana_cost_fallback() {
    assert_eq!(SignalCalculator::new(&Metrics(0.0, 0.0)).baseline_wr, 54.0);
    assert_eq!(SignalCalculator::new(&Metrics(56.5, 1.0)).baseline_wr, 56.5);
    let calc = SignalCalculator::new(&Metrics(0.0, 0.0));
    // No colors listed: colors come from the mana cost. ata 0 is skipped.
    let c: Card = serde_json::from_value(json!({
        "mana_cost": "{1}{W}{B}",
        "deck_colors": {"All Decks": {"gihwr": 58.0, "ata": 1.0}}
    }))
    .unwrap();
    let skipped: Card = serde_json::from_value(json!({
        "colors": ["R"], "deck_colors": {"All Decks": {"gihwr": 58.0}}
    }))
    .unwrap();
    let s = calc.calculate_pack_signals(&[c, skipped, Card::default()], 3.0);
    assert_eq!(s["W"], 8.0);
    assert_eq!(s["B"], 8.0);
    assert_eq!(s["R"], 0.0);
}
