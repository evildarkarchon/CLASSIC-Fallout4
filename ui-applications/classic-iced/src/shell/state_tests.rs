use std::time::{Duration, SystemTime};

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
    assert_eq!(
        shell.main_window_geometry,
        MainWindowGeometry {
            maximized: false,
            width: 1280,
            height: 820,
        }
    );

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
    assert!(is_missing_settings_fallback(&missing));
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
    assert!(!is_missing_settings_fallback(&valid));
    let shell_ok = ShellState::from_settings(&valid);
    assert!(!shell_ok.should_persist_main_window(&valid, shell_ok.persisted_main_window));
    assert!(shell_ok.should_persist_main_window(&valid, changed));
}

#[test]
fn clipboard_and_shell_notices_guard_against_stale_generations() {
    let settings = UserSettings::published_defaults();
    let mut shell = ShellState::from_settings(&settings);

    let g1 = shell.next_clipboard_generation();
    let g2 = shell.next_clipboard_generation();
    assert!(!shell.apply_clipboard_result("Old".to_string(), g1, Ok(())));
    assert!(shell.clipboard_feedback.is_none());

    assert!(shell.apply_clipboard_result("Path".to_string(), g2, Ok(())));
    assert_eq!(
        shell
            .clipboard_feedback
            .as_ref()
            .map(|fb| fb.message.as_str()),
        Some("Path copied!")
    );
    shell.clear_clipboard_feedback_if_current(g1);
    assert!(shell.clipboard_feedback.is_some());
    shell.clear_clipboard_feedback_if_current(g2);
    assert!(shell.clipboard_feedback.is_none());

    let n1 = shell.set_shell_notice("First");
    let n2 = shell.set_shell_notice("Second");
    shell.clear_shell_notice_if_current(n1);
    assert_eq!(
        shell.shell_notice.as_ref().map(|n| n.message.as_str()),
        Some("Second")
    );
    shell.clear_shell_notice_if_current(n2);
    assert!(shell.shell_notice.is_none());
}

#[test]
fn format_system_time_utc_formats_epoch_and_leap_day() {
    assert_eq!(
        format_system_time_utc(SystemTime::UNIX_EPOCH),
        "1970-01-01 00:00:00 UTC"
    );
    // 2024-02-29 12:34:56 UTC = 1_709_210_096 seconds since UNIX epoch.
    let leap_day = SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_210_096);
    assert_eq!(format_system_time_utc(leap_day), "2024-02-29 12:34:56 UTC");
}
