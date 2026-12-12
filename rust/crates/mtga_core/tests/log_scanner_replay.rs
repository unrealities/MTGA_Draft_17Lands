//! End-to-end incremental scanner fixture, mirroring the parity driver's poll loop.

use std::fs;

use indexmap::IndexMap;
use mtga_core::limited_sets::{SetDictionary, SetInfo};
use mtga_core::log_scanner::{ArenaScanner, ScannerOptions};
use mtga_core::paths::Paths;

fn fixture_sets() -> SetDictionary {
    let mut data = IndexMap::new();
    data.insert(
        "OTJ".to_owned(),
        SetInfo {
            seventeenlands: vec!["OTJ".to_owned()],
            set_code: "OTJ".to_owned(),
            ..SetInfo::default()
        },
    );
    SetDictionary {
        data,
        ..SetDictionary::default()
    }
}

#[test]
fn incremental_human_draft_replay_preserves_ids_pool_and_history() {
    let scratch = tempfile::tempdir().unwrap();
    let log = scratch.path().join("Player.log");
    fs::write(&log, []).unwrap();
    let paths = Paths::new(scratch.path().join("state"), scratch.path());
    let mut scanner = ArenaScanner::new(
        &log,
        fixture_sets(),
        &paths,
        ScannerOptions {
            sets_location: Some(scratch.path().to_owned()),
            ..ScannerOptions::default()
        },
    );

    let chunks = [
        r#"[UnityCrossThreadLogger]==> Event_Join {"request":"{\"EventName\":\"PremierDraft_OTJ_20240416\"}"}
"#,
        r#"[UnityCrossThreadLogger]Draft.Notify {"draftId":"draft-1","SelfPick":1,"SelfPack":1,"PackCards":"101,102,103"}
"#,
        r#"[UnityCrossThreadLogger]==> Event_PlayerDraftMakePick {"request":"{\"DraftId\":\"draft-1\",\"GrpId\":102,\"Pack\":1,\"Pick\":1}"}
"#,
    ];
    for chunk in chunks {
        use std::io::Write;
        fs::OpenOptions::new()
            .append(true)
            .open(&log)
            .unwrap()
            .write_all(chunk.as_bytes())
            .unwrap();
        scanner.draft_start_search();
        scanner.draft_data_search();
    }

    assert_eq!(
        scanner.retrieve_current_limited_event(),
        ("OTJ".to_owned(), "PremierDraft".to_owned())
    );
    assert_eq!(scanner.retrieve_current_pack_and_pick(), (1, 1));
    assert_eq!(scanner.current_draft_id, "draft-1");
    assert_eq!(scanner.pack_cards[0], ["101", "102", "103"]);
    assert_eq!(scanner.taken_cards, ["102"]);
    assert_eq!(scanner.picked_cards[0], ["102"]);
    assert_eq!(
        scanner.retrieve_draft_history()[0].cards,
        ["101", "102", "103"]
    );
}
