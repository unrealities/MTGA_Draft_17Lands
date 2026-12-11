//! Port of `tests/test_utils_extra.py` (JSON and detection helpers in `src/utils.py`).

use mtga_core::utils::{detect_string, json_find, process_json};
use serde_json::{Value, json};

/// Python passes JSON text as a `str`; the Rust port takes it as a string value.
fn text(raw: &str) -> Value {
    Value::String(raw.to_string())
}

/// `test_process_json_valid_nested`
#[test]
fn process_json_valid_nested() {
    let raw = r#"{"key1": "value1", "key2": {"inner": 42}}"#;
    let result = process_json(&text(raw));
    assert_eq!(result["key1"], "value1");
    assert_eq!(result["key2"]["inner"], 42);
}

/// `test_process_json_mtga_malformed`
#[test]
fn process_json_mtga_malformed() {
    // MTGA sometimes outputs a JSON string inside a value without escaping the quotes.
    let malformed = r#"{"id":"1","request":"{"EventName":"PremierDraft_OTJ_20240416"}"}"#;
    let result = process_json(&text(malformed));

    assert!(result.is_object());
    assert!(result["request"].is_object());
    assert_eq!(result["request"]["EventName"], "PremierDraft_OTJ_20240416");

    let malformed_payload = r#"{"CurrentModule":"Draft","Payload":"{"DraftId":"123"}"}"#;
    let result_payload = process_json(&text(malformed_payload));
    // Python: str(result_payload["Payload"]["DraftId"]) == "123", so the parsed
    // value is the number 123.
    assert_eq!(result_payload["Payload"]["DraftId"], json!(123));
}

/// `test_process_json_completely_broken`
#[test]
fn process_json_completely_broken_returns_input() {
    let garbage = r#"{"key": "value", broken_json"#;
    assert_eq!(process_json(&text(garbage)), text(garbage));
}

/// Python `process_json` recurses into a string that holds another JSON string.
#[test]
fn process_json_unwraps_double_encoded_string() {
    let double = r#""{\"a\":1}""#;
    assert_eq!(process_json(&text(double)), json!({"a": 1}));
}

/// Python `process_json` only descends into dicts, not lists.
#[test]
fn process_json_leaves_list_items_alone() {
    let value = json!(["{\"a\":1}"]);
    assert_eq!(process_json(&value), value);
}

/// `test_json_find_recursive`
#[test]
fn json_find_recursive() {
    let obj = json!({
        "level1": "ignore",
        "level2": {"level3": {"TargetKey": "FoundMe!"}, "OtherKey": "IgnoreMe"},
    });
    assert_eq!(json_find("TargetKey", &obj), Some(&json!("FoundMe!")));
    assert_eq!(json_find("MissingKey", &obj), None);
}

/// Python returns `None` for a key whose value is `null`, which is the same as a missing key.
#[test]
fn json_find_null_counts_as_missing() {
    let obj = json!({"a": {"k": null}, "b": {"k": 7}});
    assert_eq!(json_find("k", &obj), Some(&json!(7)));
    assert_eq!(json_find("a", &json!({"a": null})), None);
}

/// `test_detect_string_robustness`
#[test]
fn detect_string_robustness() {
    let targets = ["Event_Join", "Draft.Notify"];

    // Standard match.
    assert!(detect_string(r#"==> Event_Join {"data": 1}"#, &targets).is_some());

    // No JSON brace: fail fast.
    assert_eq!(
        detect_string("==> Event_Join NO BRACE HERE", &targets),
        None
    );

    // Mismatched casing and spacing (WOTC changes this often).
    assert!(detect_string(r#"==> E V E N T J O I N {"data": 1}"#, &targets).is_some());
}

/// Python returns the character index of `{`, not the byte index.
#[test]
fn detect_string_returns_character_index() {
    // "é" is 2 bytes but 1 character, so `{` is at character 2.
    assert_eq!(
        detect_string("é {\"x\":1} Event_Join", &["Event_Join"]),
        Some(2)
    );
    assert_eq!(
        detect_string(r#"Event_Join {"a":1}"#, &["Event_Join"]),
        Some(11)
    );
}

/// Empty pattern: Python `"" in line` is always true.
#[test]
fn detect_string_empty_pattern_matches_any_json_line() {
    assert_eq!(detect_string(r#"x {"a":1}"#, &[""]), Some(2));
}
