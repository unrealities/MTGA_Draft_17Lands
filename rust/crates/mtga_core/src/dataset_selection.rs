//! Port of `src/dataset_selection.py`.
//!
//! One policy for choosing the dataset file for the current event, used at
//! startup and by live scanning. Python reads the scanner object; here the
//! three things it reads are the [`EventSource`] trait, so the policy has no
//! dependency on the log scanner and can be tested with a fake.
//!
//! Matching works on the data-source labels `[SET] Format (Group ...)`:
//! - the set code is compared after stripping spaces, dots, underscores,
//!   slashes and dashes, and upper-casing;
//! - the format must be one the event maps to (see `LIMITED_TYPES_DICT`);
//! - the group is the text before the first ` (`, and `All` wins over other
//!   groups; among equal candidates the source order is kept, so the newest
//!   dataset wins.
//!
//! Deviations from Python:
//! - `None` and `""` are both "not given" for the target arguments (Python's
//!   `or` treats both as falsy). The trait returns owned values instead of
//!   duck-typed attributes.
//! - `os.path.basename` is applied with `/` only, which is what the Linux and
//!   macOS paths use.

use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::Regex;

use crate::constants::{LIMITED_TYPES_DICT, lookup};

/// What the selection policy needs from the log scanner (Python's `scanner`).
pub trait EventSource {
    /// Python: `retrieve_current_limited_event()`, returning `(set, format)`.
    /// Either may be empty when no event is known.
    fn current_limited_event(&self) -> (String, String);

    /// Python: `retrieve_data_sources()`. Data-source label to file path, in
    /// the scanner's order (newest datasets first).
    fn data_sources(&self) -> IndexMap<String, String>;

    /// Python: `scanner.draft_type`, one of the `LIMITED_TYPE_*` constants.
    fn draft_type(&self) -> i32;
}

/// `[SET] Format (Group)`, where the group may itself contain brackets.
static LABEL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[([^\]]+)\] ([^()]+) \((.+)\)$").unwrap());

/// Characters ignored when comparing set codes (`re.sub(r"[\s._/-]", ...)`).
static NORMALIZE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s._/-]").unwrap());

fn normalize(code: &str) -> String {
    NORMALIZE_RE.replace_all(code, "").to_uppercase()
}

/// Python's `value or fallback`: an empty string counts as not given.
fn non_empty(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.is_empty())
}

/// Python: `os.path.basename(path)`.
fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or("")
}

/// Every format whose `LIMITED_TYPES_DICT` kind is `kind`, in table order.
fn formats_of_kind(kind: i32) -> Vec<&'static str> {
    LIMITED_TYPES_DICT
        .iter()
        .filter(|(_, k)| *k == kind)
        .map(|(format, _)| *format)
        .collect()
}

/// Python: `select_event_dataset(...)`. Returns the chosen data-source path,
/// or `None` when the event has no matching dataset. A missing format never
/// falls back to another event's data.
pub fn select_event_dataset<S: EventSource + ?Sized>(
    scanner: &S,
    target_set: Option<&str>,
    target_format: Option<&str>,
    target_user: Option<&str>,
    preferred_filename: &str,
) -> Option<String> {
    let (event_set, event_format) = scanner.current_limited_event();
    let set_code = non_empty(target_set).unwrap_or(event_set.as_str());
    if set_code.is_empty() {
        return None;
    }

    let format_name = non_empty(target_format).unwrap_or(event_format.as_str());
    let formats: Vec<&str> = match lookup(LIMITED_TYPES_DICT, format_name) {
        // A known format name: every format that shares its kind (BotDraft ->
        // QuickDraft statistics).
        Some(kind) => formats_of_kind(kind),
        None => match non_empty(target_format) {
            // An explicit format the table does not know is used as given.
            Some(format) => vec![format],
            // Special event labels (e.g. OpenDay1) are not formats: use the
            // formats of the draft type the scanner detected.
            None => formats_of_kind(scanner.draft_type()),
        },
    };

    let target_code = normalize(set_code);
    // (basename is not the preferred file, group is not All, path)
    let mut candidates: Vec<(bool, bool, String)> = Vec::new();
    for (label, path) in scanner.data_sources() {
        let Some(captures) = LABEL_RE.captures(&label) else {
            continue;
        };
        let code = &captures[1];
        let format = &captures[2];
        let group = captures[3].split(" (").next().unwrap_or("");

        if normalize(code) != target_code || !formats.contains(&format) {
            continue;
        }
        if non_empty(target_user).is_some_and(|user| group != user) {
            continue;
        }
        candidates.push((basename(&path) != preferred_filename, group != "All", path));
    }

    // Stable sort: equal candidates keep the scanner's newest-first order.
    candidates.sort_by_key(|candidate| (candidate.0, candidate.1));
    candidates.into_iter().next().map(|candidate| candidate.2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{
        LIMITED_TYPE_DRAFT_CONTENDER, LIMITED_TYPE_DRAFT_PICK_TWO,
        LIMITED_TYPE_DRAFT_PICK_TWO_QUICK, LIMITED_TYPE_DRAFT_PICK_TWO_TRAD,
        LIMITED_TYPE_DRAFT_PREMIER_V2, LIMITED_TYPE_DRAFT_QUICK, LIMITED_TYPE_DRAFT_TRADITIONAL,
        LIMITED_TYPE_SEALED, LIMITED_TYPE_SEALED_TRADITIONAL, LIMITED_TYPE_UNKNOWN,
    };

    /// Python's `scanner` fixture from `tests/test_dataset_selection.py`.
    struct FakeScanner {
        event: (String, String),
        sources: IndexMap<String, String>,
        draft_type: i32,
    }

    impl EventSource for FakeScanner {
        fn current_limited_event(&self) -> (String, String) {
            self.event.clone()
        }
        fn data_sources(&self) -> IndexMap<String, String> {
            self.sources.clone()
        }
        fn draft_type(&self) -> i32 {
            self.draft_type
        }
    }

    fn scanner_with(event: (&str, &str), sources: &[(&str, &str)], draft_type: i32) -> FakeScanner {
        FakeScanner {
            event: (event.0.into(), event.1.into()),
            sources: sources
                .iter()
                .map(|(label, path)| (label.to_string(), path.to_string()))
                .collect(),
            draft_type,
        }
    }

    fn fixture() -> FakeScanner {
        scanner_with(
            ("MH3", "PremierDraft"),
            &[
                ("[MH3] Sealed (All)", "sealed.json"),
                ("[OTJ] PremierDraft (All)", "other-set.json"),
                ("[MH3] PremierDraft (Top)", "top.json"),
                ("[MH3] PremierDraft (All)", "premier.json"),
            ],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        )
    }

    fn select(scanner: &FakeScanner) -> Option<String> {
        select_event_dataset(scanner, None, None, None, "")
    }

    // tests/test_dataset_selection.py::test_selection_matches_event_and_prefers_all
    #[test]
    fn selection_matches_event_and_prefers_all() {
        assert_eq!(select(&fixture()).as_deref(), Some("premier.json"));
    }

    // tests/test_dataset_selection.py::test_explicit_format_and_user_override_preferred_file
    #[test]
    fn explicit_format_and_user_override_preferred_file() {
        let s = fixture();
        assert_eq!(
            select_event_dataset(&s, None, Some("Sealed"), Some("All"), "premier.json").as_deref(),
            Some("sealed.json")
        );
        assert_eq!(
            select_event_dataset(&s, None, None, Some("Top"), "").as_deref(),
            Some("top.json")
        );
        assert_eq!(
            select_event_dataset(&s, None, None, Some("Bottom"), ""),
            None
        );
    }

    // tests/test_dataset_selection.py::test_preferred_dataset_is_retained_only_for_matching_event
    #[test]
    fn preferred_dataset_is_retained_only_for_matching_event() {
        let s = fixture();
        assert_eq!(
            select_event_dataset(&s, None, None, None, "top.json").as_deref(),
            Some("top.json")
        );
        assert_eq!(
            select_event_dataset(&s, None, None, None, "sealed.json").as_deref(),
            Some("premier.json")
        );
    }

    // tests/test_dataset_selection.py::test_missing_format_does_not_fall_back_to_another_event
    #[test]
    fn missing_format_does_not_fall_back_to_another_event() {
        let s = scanner_with(
            ("MH3", "PremierDraft"),
            &[("[MH3] Sealed (All)", "sealed.json")],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(select(&s), None);
    }

    // tests/test_dataset_selection.py::test_group_fallback_stays_within_same_event
    #[test]
    fn group_fallback_stays_within_same_event() {
        let s = scanner_with(
            ("MH3", "PremierDraft"),
            &[
                ("[MH3] PremierDraft (Top)", "top.json"),
                ("[OTJ] PremierDraft (All)", "other-set.json"),
            ],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(select(&s).as_deref(), Some("top.json"));
    }

    // tests/test_dataset_selection.py::test_special_event_uses_underlying_format
    #[test]
    fn special_event_uses_underlying_format() {
        let s = scanner_with(
            ("MH3", "OpenDay1"),
            &[
                ("[MH3] Sealed (All)", "sealed.json"),
                ("[MH3] PremierDraft (All)", "premier.json"),
            ],
            LIMITED_TYPE_SEALED,
        );
        assert_eq!(select(&s).as_deref(), Some("sealed.json"));
    }

    // tests/test_dataset_selection.py::test_bot_draft_alias_selects_quick_draft_statistics
    #[test]
    fn bot_draft_alias_selects_quick_draft_statistics() {
        let s = scanner_with(
            ("MH3", "BotDraft"),
            &[("[MH3] QuickDraft (All)", "quick.json")],
            LIMITED_TYPE_DRAFT_QUICK,
        );
        assert_eq!(select(&s).as_deref(), Some("quick.json"));
        assert_eq!(
            select_event_dataset(&s, None, Some("BotDraft"), None, "").as_deref(),
            Some("quick.json")
        );
    }

    // tests/test_dataset_selection.py::test_cube_and_custom_dataset_labels
    #[test]
    fn cube_and_custom_dataset_labels() {
        let s = scanner_with(
            ("Cube - Powered", "PremierDraft"),
            &[(
                "[CUBE-POWERED] PremierDraft (All (Last Week))",
                "cube-custom.json",
            )],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(
            select_event_dataset(&s, None, None, Some("All"), "").as_deref(),
            Some("cube-custom.json")
        );
    }

    // tests/test_dataset_selection.py::test_newest_dataset_wins_among_equal_groups
    #[test]
    fn newest_dataset_wins_among_equal_groups() {
        let s = scanner_with(
            ("MH3", "PremierDraft"),
            &[
                ("[MH3] PremierDraft (All (Last Week))", "new.json"),
                ("[MH3] PremierDraft (All)", "old.json"),
            ],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(select(&s).as_deref(), Some("new.json"));
    }

    // Python has no direct test for this; the path-order case is the
    // log scanner's job. Here the scanner order is taken as given.
    #[test]
    fn source_order_is_kept_for_ties_and_preferred_file_still_wins() {
        let s = scanner_with(
            ("MH3", "PremierDraft"),
            &[
                ("[MH3] PremierDraft (All (Old))", "a.json"),
                ("[MH3] PremierDraft (All (New))", "b.json"),
            ],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(select(&s).as_deref(), Some("a.json"));
        assert_eq!(
            select_event_dataset(&s, None, None, None, "b.json").as_deref(),
            Some("b.json")
        );
    }

    #[test]
    fn set_codes_compare_without_spaces_dots_dashes_or_case() {
        let s = scanner_with(
            ("mh-3", "PremierDraft"),
            &[("[MH3] PremierDraft (All)", "premier.json")],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(select(&s).as_deref(), Some("premier.json"));
        assert_eq!(
            select_event_dataset(&s, Some("M.H 3"), None, None, "").as_deref(),
            Some("premier.json")
        );
    }

    #[test]
    fn no_event_and_no_target_set_selects_nothing() {
        let s = scanner_with(("", ""), &[("[MH3] PremierDraft (All)", "p.json")], 0);
        assert_eq!(select(&s), None);
        assert_eq!(
            select_event_dataset(&s, Some(""), None, None, ""),
            None,
            "an empty target set is not given"
        );
    }

    #[test]
    fn empty_target_strings_fall_back_to_the_event() {
        let s = fixture();
        assert_eq!(
            select_event_dataset(&s, Some(""), Some(""), Some(""), "").as_deref(),
            Some("premier.json")
        );
    }

    #[test]
    fn target_set_overrides_the_event_set() {
        let s = scanner_with(
            ("MH3", "PremierDraft"),
            &[("[OTJ] PremierDraft (All)", "otj.json")],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(
            select_event_dataset(&s, Some("OTJ"), None, None, "").as_deref(),
            Some("otj.json")
        );
    }

    #[test]
    fn unknown_draft_type_matches_no_special_event() {
        let s = scanner_with(
            ("MH3", "OpenDay1"),
            &[("[MH3] PremierDraft (All)", "premier.json")],
            LIMITED_TYPE_UNKNOWN,
        );
        assert_eq!(select(&s), None);
    }

    #[test]
    fn unknown_explicit_format_is_used_as_given() {
        let s = scanner_with(
            ("MH3", "PremierDraft"),
            &[("[MH3] Custom (All)", "custom.json")],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(
            select_event_dataset(&s, None, Some("Custom"), None, "").as_deref(),
            Some("custom.json")
        );
    }

    #[test]
    fn labels_that_do_not_match_the_pattern_are_ignored() {
        let s = scanner_with(
            ("MH3", "PremierDraft"),
            &[
                ("MH3 PremierDraft (All)", "no-brackets.json"),
                ("[MH3] PremierDraft", "no-group.json"),
                ("[MH3] PremierDraft (All)", "premier.json"),
            ],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(select(&s).as_deref(), Some("premier.json"));
    }

    #[test]
    fn group_is_the_text_before_the_first_paren_group() {
        let s = scanner_with(
            ("MH3", "PremierDraft"),
            &[("[MH3] PremierDraft (Top (Last Week))", "top.json")],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(
            select_event_dataset(&s, None, None, Some("Top"), "").as_deref(),
            Some("top.json")
        );
    }

    #[test]
    fn basename_match_uses_the_last_path_segment() {
        let s = scanner_with(
            ("MH3", "PremierDraft"),
            &[
                ("[MH3] PremierDraft (Top)", "/data/Sets/top.json"),
                ("[MH3] PremierDraft (All)", "/data/Sets/premier.json"),
            ],
            LIMITED_TYPE_DRAFT_PREMIER_V2,
        );
        assert_eq!(
            select_event_dataset(&s, None, None, None, "top.json").as_deref(),
            Some("/data/Sets/top.json")
        );
    }

    /// Every format in the registry as a `[set] format (All)` source.
    fn all_formats_for(set: &str, skip: &[&str]) -> FakeScanner {
        FakeScanner {
            event: (set.into(), String::new()),
            sources: LIMITED_TYPES_DICT
                .iter()
                .map(|(format, _)| *format)
                .filter(|format| !skip.contains(format))
                .map(|format| (format!("[{set}] {format} (All)"), format!("{format}.json")))
                .collect(),
            draft_type: LIMITED_TYPE_UNKNOWN,
        }
    }

    // Selection half of tests/test_format_consistency.py::test_event_join_selects_format_and_matching_dataset.
    // The event-join half needs the log scanner, which is not ported yet.
    #[test]
    fn each_format_selects_its_own_dataset() {
        let cases = [
            (
                "PremierDraft",
                LIMITED_TYPE_DRAFT_PREMIER_V2,
                "PremierDraft",
            ),
            ("QuickDraft", LIMITED_TYPE_DRAFT_QUICK, "QuickDraft"),
            ("BotDraft", LIMITED_TYPE_DRAFT_QUICK, "QuickDraft"),
            ("TradDraft", LIMITED_TYPE_DRAFT_TRADITIONAL, "TradDraft"),
            ("Sealed", LIMITED_TYPE_SEALED, "Sealed"),
            ("TradSealed", LIMITED_TYPE_SEALED_TRADITIONAL, "TradSealed"),
            ("PickTwoDraft", LIMITED_TYPE_DRAFT_PICK_TWO, "PickTwoDraft"),
            (
                "PickTwoTradDraft",
                LIMITED_TYPE_DRAFT_PICK_TWO_TRAD,
                "PickTwoTradDraft",
            ),
            (
                "PickTwoQuickDraft",
                LIMITED_TYPE_DRAFT_PICK_TWO_QUICK,
                "PickTwoQuickDraft",
            ),
            (
                "ContenderDraft",
                LIMITED_TYPE_DRAFT_CONTENDER,
                "ContenderDraft",
            ),
        ];
        for (event_format, draft_type, dataset_format) in cases {
            // Python leaves BotDraft out of the sources: it has no statistics of its own.
            let mut s = all_formats_for("OTJ", &["BotDraft"]);
            s.event = ("OTJ".into(), event_format.into());
            s.draft_type = draft_type;
            assert_eq!(
                select(&s),
                Some(format!("{dataset_format}.json")),
                "{event_format}"
            );
        }
    }

    // Selection half of tests/test_format_consistency.py::test_cube_and_special_events_keep_their_underlying_format.
    #[test]
    fn cube_and_special_events_keep_their_underlying_format() {
        let cases = [
            (
                "CUBE-POWERED",
                "PremierDraft",
                LIMITED_TYPE_DRAFT_PREMIER_V2,
                "PremierDraft",
            ),
            ("OTJ", "OpenDay1", LIMITED_TYPE_SEALED, "Sealed"),
            (
                "OTJ",
                "OpenDay2",
                LIMITED_TYPE_DRAFT_PREMIER_V2,
                "PremierDraft",
            ),
            ("OTJ", "QualSealed", LIMITED_TYPE_SEALED, "Sealed"),
            (
                "OTJ",
                "QualDraft",
                LIMITED_TYPE_DRAFT_PREMIER_V2,
                "PremierDraft",
            ),
            (
                "OTJ",
                "TradSealed",
                LIMITED_TYPE_SEALED_TRADITIONAL,
                "TradSealed",
            ),
        ];
        for (set, event_format, draft_type, dataset_format) in cases {
            let mut s = all_formats_for(set, &[]);
            s.event = (set.into(), event_format.into());
            s.draft_type = draft_type;
            assert_eq!(
                select(&s),
                Some(format!("{dataset_format}.json")),
                "{set} {event_format}"
            );
        }
    }
}
