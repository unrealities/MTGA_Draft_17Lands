//! Port of `tests/test_configuration.py`. Every test works in its own temp
//! folder, never in `~/.config/MTGA_Draft_Tool`.

use std::fs;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use mtga_core::configuration::{
    CONFIG_LOCK, Configuration, get_config_path, read_configuration, reset_configuration,
    write_configuration,
};
use serde_json::{Value, json};

/// Python: the `example_configuration` fixture.
fn example_configuration() -> Configuration {
    let mut config = Configuration::default();
    config.features.override_scale_factor = 1.5;
    config.features.images_enabled = false;
    config
}

fn to_value(config: &Configuration) -> Value {
    serde_json::to_value(config).unwrap()
}

#[test]
fn read_configuration_existing_file() {
    // Python: test_read_configuration_existing_file
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    fs::write(
        &path,
        serde_json::to_string(&to_value(&example_configuration())).unwrap(),
    )
    .unwrap();

    let (config, success) = read_configuration(&path);

    assert!(success);
    assert_eq!(config, example_configuration());
}

#[test]
fn read_configuration_ignores_removed_hotkey_setting() {
    // Python: test_read_configuration_ignores_removed_hotkey_setting. Old
    // configs carry `hotkey_enabled`; it is ignored and dropped on write.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let mut data = to_value(&example_configuration());
    data["features"]["hotkey_enabled"] = json!(true);
    fs::write(&path, data.to_string()).unwrap();

    let (config, success) = read_configuration(&path);

    assert!(success);
    assert_eq!(config, example_configuration());
    assert!(
        to_value(&config)["features"]
            .get("hotkey_enabled")
            .is_none()
    );
}

#[test]
fn read_configuration_nonexistent_file() {
    // Python: test_read_configuration_nonexistent_file
    let dir = tempfile::tempdir().unwrap();
    let (config, success) = read_configuration(&dir.path().join("nonexistent.json"));
    assert!(!success);
    assert_eq!(config, Configuration::default());
}

#[test]
fn read_configuration_empty_invalid_and_mistyped_files_give_defaults() {
    // Not in Python's tests: each failure path gives defaults and `false`. A
    // mistyped value counts as a failure for the whole file, as with pydantic's
    // ValidationError.
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        ("empty.json", "  \n"),
        ("broken.json", "{\"settings\": "),
        ("array.json", "[]"),
        ("mistyped.json", r#"{"settings": {"table_width": "wide"}}"#),
    ];
    for (name, content) in cases {
        let path = dir.path().join(name);
        fs::write(&path, content).unwrap();
        let (config, success) = read_configuration(&path);
        assert!(!success, "{name} should not count as read");
        assert_eq!(config, Configuration::default(), "{name}");
    }
}

#[test]
fn read_configuration_partial_file_fills_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    fs::write(&path, r#"{"settings": {"theme": "Light"}}"#).unwrap();

    let (config, success) = read_configuration(&path);

    assert!(success);
    assert_eq!(config.settings.theme, "Light");
    assert_eq!(config.settings.table_width, 270);
    assert_eq!(config.card_logic, Configuration::default().card_logic);
}

#[test]
fn read_configuration_accepts_non_utf8_bytes_with_replacement() {
    // Python opens with errors="replace", so a bad byte in a string does not
    // stop the read.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let mut bytes = br#"{"settings": {"theme": "Dar"#.to_vec();
    bytes.push(0xff);
    bytes.extend_from_slice(br#"k"}}"#);
    fs::write(&path, bytes).unwrap();

    let (config, success) = read_configuration(&path);

    assert!(success);
    assert_eq!(config.settings.theme, "Dar\u{fffd}k");
}

#[test]
fn write_configuration_matches_the_model() {
    // Python: test_write_configuration
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");

    assert!(write_configuration(&example_configuration(), &path));

    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written, to_value(&example_configuration()));
}

#[test]
fn write_configuration_uses_four_space_indent_and_top_level_key_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    assert!(write_configuration(&Configuration::default(), &path));

    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("{\n    \"settings\": {\n        \"table_width\": 270,"));
    let order: Vec<&str> = [
        "\"settings\"",
        "\"card_logic\"",
        "\"features\"",
        "\"card_data\"",
    ]
    .to_vec();
    let positions: Vec<usize> = order.iter().map(|key| text.find(key).unwrap()).collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn write_configuration_creates_missing_folder_and_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("new").join("MTGA_Draft_Tool");
    let path = folder.join("config.json");

    assert!(write_configuration(&Configuration::default(), &path));

    assert!(path.exists());
    let names: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["config.json"]);
}

#[test]
fn write_configuration_replaces_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    fs::write(&path, "old contents").unwrap();

    assert!(write_configuration(&example_configuration(), &path));

    let (config, success) = read_configuration(&path);
    assert!(success);
    assert_eq!(config, example_configuration());
}

#[cfg(unix)]
#[test]
fn write_configuration_is_private_like_the_python_temp_file() {
    use std::os::unix::fs::PermissionsExt;
    // Python's mkstemp creates the file 0600, and os.replace keeps that mode.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    assert!(write_configuration(&Configuration::default(), &path));
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn write_configuration_to_an_unwritable_location_returns_false() {
    let dir = tempfile::tempdir().unwrap();
    // A file where the folder should be makes the write fail.
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, "not a folder").unwrap();
    assert!(!write_configuration(
        &Configuration::default(),
        &blocker.join("config.json")
    ));
}

#[test]
fn reset_configuration_writes_defaults() {
    // Python: test_reset_configuration
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    fs::write(
        &path,
        serde_json::to_string(&to_value(&example_configuration())).unwrap(),
    )
    .unwrap();

    assert!(reset_configuration(&path));

    let reset: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(reset, to_value(&Configuration::default()));
}

#[test]
fn reset_configuration_missing_folder_returns_false() {
    // Python: json.dump into a missing folder raises FileNotFoundError, which
    // is caught and reported as False. reset does not create folders.
    let dir = tempfile::tempdir().unwrap();
    assert!(!reset_configuration(
        &dir.path().join("gone").join("config.json")
    ));
}

#[test]
fn get_config_path_joins_app_folder_and_creates_it() {
    // Python: test_get_config_path (Linux case). The base folder is a parameter
    // here, so the test passes a temp folder in place of `~/.config`.
    let base = tempfile::tempdir().unwrap();
    let path = get_config_path(base.path());
    assert_eq!(
        path,
        base.path().join("MTGA_Draft_Tool").join("config.json")
    );
    assert!(base.path().join("MTGA_Draft_Tool").is_dir());
}

#[test]
fn config_lock_is_reentrant_on_one_thread() {
    // download.py takes CONFIG_LOCK and then calls write_configuration inside
    // it, so this must not deadlock.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let _outer = CONFIG_LOCK.lock();
    assert!(write_configuration(&Configuration::default(), &path));
    let _inner = CONFIG_LOCK.lock();
    assert!(path.exists());
}

#[test]
fn config_lock_blocks_other_threads_until_released() {
    let lock = Arc::new(mtga_core::configuration::ConfigLock::new());
    let guard = lock.lock();
    let (tx, rx) = mpsc::channel();
    let other = Arc::clone(&lock);
    let handle = thread::spawn(move || {
        let _held = other.lock();
        tx.send(()).unwrap();
    });
    // The other thread cannot get the lock while this one holds it.
    assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    drop(guard);
    rx.recv_timeout(Duration::from_secs(5))
        .expect("lock released");
    handle.join().unwrap();
}
