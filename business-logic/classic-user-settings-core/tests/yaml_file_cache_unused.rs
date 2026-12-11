//! Pins that User Settings never uses the shared path/mtime YAML-file cache.
//!
//! This core only uses `YamlOperations` as a stateless parse, dump, and
//! dot-path helper, never for `load_yaml_file` / `save_yaml_file`. If a future
//! change starts reading or writing User Settings through the shared
//! process-global YAML-file cache, this probe fails so revision-anchored User
//! Settings I/O stays isolated from cached YAML documents. The cache is
//! process-global, so this probe lives in its own test binary.

use classic_shared_core::yaml::yaml_cache_stats;
use classic_user_settings_core::{
    UserSettings, UserSettingsCommitOutcome, UserSettingsUpdate, UserSettingsUpdatePreview,
};

/// `(hits, misses, entries)` for the process-global YAML-file cache.
fn counters() -> (u64, u64, usize) {
    let stats = yaml_cache_stats();
    (stats.hits, stats.misses, stats.size)
}

#[test]
fn open_preview_and_commit_leave_the_shared_yaml_file_cache_untouched() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("CLASSIC Settings.yaml"),
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: true\n",
    )
    .unwrap();
    let before = counters();

    let settings = UserSettings::open(root.path());
    let UserSettingsUpdatePreview::Accepted(accepted) =
        settings.preview_update(UserSettingsUpdate::new().with_update_check(false))
    else {
        panic!("valid Update Check change should be accepted");
    };
    let outcome = accepted.commit(root.path()).unwrap();
    assert!(matches!(
        outcome,
        UserSettingsCommitOutcome::Committed { .. }
    ));
    assert!(
        !UserSettings::open(root.path())
            .update_preferences()
            .update_check()
    );

    assert_eq!(
        counters(),
        before,
        "User Settings must not read, fill, or count the shared YAML-file cache"
    );
}
