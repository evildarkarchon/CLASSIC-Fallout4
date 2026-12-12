use std::path::PathBuf;

use classic_user_settings_core::{UserSettings, bootstrap_if_missing};
use tempfile::TempDir;

use super::*;

fn default_scan_state() -> (TempDir, ScanState) {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());
    let state = ScanState::from_settings(&settings);
    (temp, state)
}

#[test]
fn targeted_queue_deduplicates_and_coalesces_drop_bursts() {
    let (_temp, mut state) = default_scan_state();

    let gen1 = state.record_dropped_path(PathBuf::from(r"C:\Logs\crash-1.log"));
    let gen2 = state.record_dropped_path(PathBuf::from(r"C:\Logs\crash-2.log"));
    let gen3 = state.record_dropped_path(if cfg!(windows) {
        PathBuf::from(r"c:/logs/CRASH-1.LOG")
    } else {
        PathBuf::from(r"C:\Logs\crash-1.log")
    });

    assert_eq!(state.targeted_queue.len(), 2);
    // Stale generation flush is ignored
    assert!(state.flush_drop_burst(gen1).is_none());
    assert!(state.flush_drop_burst(gen2).is_none());

    // Latest generation flushes the coalesced burst into one acknowledgement strip
    let notice_gen = state
        .flush_drop_burst(gen3)
        .expect("latest burst generation should flush");
    assert_eq!(
        state.queue_notice.as_ref().map(|n| n.message.as_str()),
        Some("Added 2 items (1 duplicate skipped)")
    );

    // Clearing with stale generation preserves current notice; current generation clears it
    state.clear_queue_notice_if_current(notice_gen.wrapping_add(1));
    assert!(state.queue_notice.is_some());
    state.clear_queue_notice_if_current(notice_gen);
    assert!(state.queue_notice.is_none());
}

#[test]
fn case_folding_helper_normalizes_windows_paths_case_insensitively() {
    let a = normalize_dedup_key_with_case_folding(Path::new(r"C:\Games\FO4\Crash-1.log"), true);
    let b = normalize_dedup_key_with_case_folding(Path::new(r"c:/games/fo4/crash-1.LOG"), true);
    assert_eq!(a, b);

    let c = normalize_dedup_key_with_case_folding(Path::new("/tmp/Crash-1.log"), false);
    let d = normalize_dedup_key_with_case_folding(Path::new("/tmp/crash-1.log"), false);
    assert_ne!(c, d);
}

#[test]
fn custom_scan_validation_never_wipes_invalid_text_and_rejects_bad_paths() {
    let (temp, mut state) = default_scan_state();

    // Relative path is invalid and text must remain intact
    state.custom_scan_folder = "relative/folder".to_string();
    let err = state
        .validate_custom_scan(temp.path())
        .expect_err("relative path must be rejected");
    assert!(!err.is_empty());
    assert_eq!(state.custom_scan_folder, "relative/folder");
    assert_eq!(state.custom_scan_error.as_deref(), Some(err.as_str()));

    // Inside <Installation Root>/Crash Logs is rejected
    let crash_logs = temp.path().join("Crash Logs");
    std::fs::create_dir_all(&crash_logs).unwrap();
    state.custom_scan_folder = crash_logs.display().to_string();
    assert!(state.validate_custom_scan(temp.path()).is_err());
    assert_eq!(state.custom_scan_folder, crash_logs.display().to_string());

    // Valid external directory succeeds and clears error
    let external = TempDir::new().expect("external temp dir");
    let valid_dir = external.path().join("MyLogs");
    std::fs::create_dir_all(&valid_dir).unwrap();
    // On Windows TempDir lives under AppData which `is_restricted_path` flags; test clearing instead
    // if `valid_dir` happens to sit under AppData.
    if !classic_scanlog_core::is_restricted_path(&valid_dir) {
        state.custom_scan_folder = valid_dir.display().to_string();
        assert_eq!(
            state.validate_custom_scan(temp.path()),
            Ok(Some(valid_dir.clone()))
        );
        assert!(state.custom_scan_error.is_none());
    }

    // Empty path clears error and returns Ok(None)
    state.custom_scan_folder.clear();
    assert_eq!(state.validate_custom_scan(temp.path()), Ok(None));
    assert!(state.custom_scan_error.is_none());
}

#[test]
fn clear_targeted_queue_resets_items_burst_and_notice() {
    let (_temp, mut state) = default_scan_state();
    let generation = state.record_dropped_path(PathBuf::from(r"C:\Logs\crash-1.log"));
    let _ = state.flush_drop_burst(generation);
    assert!(state.is_targeted_mode());
    assert!(state.queue_notice.is_some());

    state.clear_targeted_queue();
    assert!(!state.is_targeted_mode());
    assert!(state.queue_notice.is_none());
    assert_eq!(state.drop_burst_added, 0);
    assert_eq!(state.drop_burst_duplicates, 0);
}
