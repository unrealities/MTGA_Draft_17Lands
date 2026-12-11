//! Loads every dataset file under `$MTGA_SETS_DIR` (run with `--ignored`).

use mtga_core::card::SetFile;

#[test]
#[ignore = "needs MTGA_SETS_DIR pointing at a copy of the Sets folder"]
fn loads_every_dataset_file() {
    let dir = std::env::var("MTGA_SETS_DIR").expect("set MTGA_SETS_DIR");
    let mut cards = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with("Data.json") {
            continue;
        }
        let set: SetFile = serde_json::from_str(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        cards += set.card_ratings.len();
    }
    assert!(cards > 0);
}
