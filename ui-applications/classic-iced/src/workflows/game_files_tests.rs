use classic_user_settings_core::{UserSettings, UserSettingsUpdate, bootstrap_if_missing};
use tempfile::TempDir;

use super::*;

#[test]
fn commit_user_settings_update_persists_paths_and_detects_stale_revision() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let initial = UserSettings::open(temp.path());
    let initial_rev = initial.revision().clone();

    let updated = commit_user_settings_update_blocking(
        temp.path(),
        &initial_rev,
        UserSettingsUpdate::new()
            .with_mods_folder(Some(r"C:\Games\Mods".to_string()))
            .with_custom_scan_input(Some(r"C:\Games\CustomLogs".to_string())),
    )
    .expect("valid commit should succeed");

    assert_eq!(
        updated.game_setup_settings().mods_root(),
        Some(r"C:\Games\Mods")
    );
    assert_eq!(
        updated.crash_log_scan_settings().custom_scan_input(),
        Some(r"C:\Games\CustomLogs")
    );

    // Reusing the stale initial revision must be rejected cleanly.
    let conflict = commit_user_settings_update_blocking(
        temp.path(),
        &initial_rev,
        UserSettingsUpdate::new().with_mods_folder(Some(r"C:\Other".to_string())),
    );
    assert!(conflict.is_err());
}
