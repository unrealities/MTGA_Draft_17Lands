//! `get_base_dir` reads `MTGA_DRAFT_TOOL_DIR`. This is the only test in its
//! binary, so changing the process environment does not race other tests.

use mtga_core::paths::{BASE_DIR_ENV, get_base_dir};
use tempfile::TempDir;

#[test]
fn base_dir_env_override_is_used_and_created() {
    let dir = TempDir::new().unwrap();
    let target = dir.path().join("scratch-data");
    // SAFETY: this binary runs a single test, so no other thread reads the
    // environment while it is set.
    unsafe { std::env::set_var(BASE_DIR_ENV, &target) };

    let got = get_base_dir();

    unsafe { std::env::remove_var(BASE_DIR_ENV) };
    assert_eq!(got, target);
    assert!(
        target.is_dir(),
        "get_base_dir creates the folder when missing"
    );
}
