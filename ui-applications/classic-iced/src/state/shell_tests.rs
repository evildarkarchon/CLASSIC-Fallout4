use tempfile::TempDir;

use super::*;

#[test]
fn main_window_geometry_clamps_below_minimum_size() {
    let clamped = MainWindowGeometry::clamped(false, 400, 300);
    assert_eq!(clamped.width, MIN_MAIN_WINDOW_WIDTH);
    assert_eq!(clamped.height, MIN_MAIN_WINDOW_HEIGHT);
    assert!(!clamped.maximized);

    let above = MainWindowGeometry::clamped(true, 1440, 900);
    assert_eq!(above.width, 1440);
    assert_eq!(above.height, 900);
    assert!(above.maximized);
}

#[test]
fn close_geometry_preserves_normal_size_when_closing_maximized() {
    let settings = UserSettings::published_defaults();
    let mut shell = ShellState::from_settings(&settings);

    shell.record_resized(1280.0, 820.0);
    assert_eq!(shell.main_window_normal_size, (1280, 820));

    // Closing while maximized reports full-monitor dimensions (e.g. 1920x1080),
    // but we must retain the last normal-state size (1280x820).
    let final_geom = shell.resolve_close_geometry(true, 1920, 1080);
    assert_eq!(
        final_geom,
        MainWindowGeometry {
            maximized: true,
            width: 1280,
            height: 820,
        }
    );
}

#[test]
fn should_persist_skips_unchanged_and_non_eligible_documents() {
    // Missing document (published defaults): must skip even when geometry changes.
    let missing = UserSettings::published_defaults();
    let shell_missing = ShellState::from_settings(&missing);
    let changed = MainWindowGeometry::clamped(false, 1300, 800);
    assert!(!shell_missing.should_persist_main_window(&missing, changed));

    // Malformed / BlockedUntrusted document: must skip.
    let temp_bad = TempDir::new().expect("temp dir");
    std::fs::write(temp_bad.path().join("CLASSIC Settings.yaml"), "not: [valid").unwrap();
    let blocked = UserSettings::open(temp_bad.path());
    assert_eq!(
        blocked.commit_eligibility(),
        CommitEligibility::BlockedUntrusted
    );
    let shell_blocked = ShellState::from_settings(&blocked);
    assert!(!shell_blocked.should_persist_main_window(&blocked, changed));

    // Valid bootstrapped document: skip unchanged, allow changed.
    let temp_ok = TempDir::new().expect("temp dir");
    let _ = classic_user_settings_core::bootstrap_if_missing(temp_ok.path());
    let valid = UserSettings::open(temp_ok.path());
    let shell_ok = ShellState::from_settings(&valid);
    assert!(!shell_ok.should_persist_main_window(&valid, shell_ok.persisted_main_window));
    assert!(shell_ok.should_persist_main_window(&valid, changed));
}
