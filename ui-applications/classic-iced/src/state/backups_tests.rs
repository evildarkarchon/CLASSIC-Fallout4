use classic_user_settings_core::{
    UserSettings, UserSettingsUpdate, UserSettingsUpdatePreview, bootstrap_if_missing,
};
use tempfile::TempDir;

use super::*;

#[test]
fn target_metadata_covers_all_four_types_and_sources_patterns_from_core() {
    assert_eq!(BACKUP_TARGETS.len(), 4);
    for (idx, bt) in BACKUP_TARGETS.into_iter().enumerate() {
        assert_eq!(BackupsState::index_of(bt), idx);
        assert!(!backup_target_title(bt).is_empty());
        assert!(!backup_target_description(bt).is_empty());
        let summary = backup_tracked_files_summary(bt);
        for pattern in bt.file_patterns() {
            assert!(
                summary.contains(pattern),
                "summary `{summary}` should include core pattern `{pattern}`"
            );
        }
    }
}

#[test]
fn refresh_generation_discards_stale_completions_and_clear_resets_state() {
    let mut state = BackupsState::new();
    let gen1 = state.begin_refresh();
    let gen2 = state.begin_refresh();
    assert!(state.refreshing);

    let mut snaps = state.targets.clone();
    snaps[0].exists = true;
    snaps[0].file_count = 3;

    // Stale generation 1 must be ignored.
    assert!(!state.apply_refresh(gen1, snaps.clone()));
    assert!(!state.exists(BackupType::XSE));
    assert!(state.refreshing);

    // Current generation 2 applies cleanly.
    assert!(state.apply_refresh(gen2, snaps));
    assert!(state.exists(BackupType::XSE));
    assert_eq!(state.snapshot(BackupType::XSE).file_count, 3);
    assert!(!state.refreshing);

    // Clearing snapshots resets every target and invalidates prior generations.
    state.clear_snapshots();
    assert!(!state.exists(BackupType::XSE));
    assert!(!state.apply_refresh(gen2, state.targets.clone()));
}

#[test]
fn valid_game_root_requires_existing_directory() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());
    assert!(valid_game_root(&settings).is_none());

    // Non-existent configured path still returns None.
    let missing = temp.path().join("MissingGame");
    let UserSettingsUpdatePreview::Accepted(accepted) = settings.preview_update(
        UserSettingsUpdate::new().with_game_root(Some(missing.display().to_string())),
    ) else {
        panic!("expected accepted update");
    };
    accepted.commit(temp.path()).expect("commit missing path");
    let reopened_missing = UserSettings::open(temp.path());
    assert!(valid_game_root(&reopened_missing).is_none());

    // Creating the directory makes it valid.
    std::fs::create_dir_all(&missing).expect("create game dir");
    assert_eq!(valid_game_root(&reopened_missing), Some(missing));
}
