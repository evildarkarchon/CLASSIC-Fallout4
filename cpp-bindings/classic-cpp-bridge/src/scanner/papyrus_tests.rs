use super::*;
use classic_scanlog_core::PapyrusStats;
use std::fs::{self, OpenOptions};
use std::io::Write;

#[test]
fn test_papyrus_monitor_poll_covers_waiting_attached_no_change_updated_rotated_and_delete() {
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("Papyrus.0.log");
    let mut monitor = papyrus_monitor_new(&log_path.to_string_lossy());

    // Missing file -> Waiting once, then NoChange on repeated polls
    let first = papyrus_monitor_poll(&mut monitor);
    assert_eq!(first.kind, ffi::PapyrusPollEventKind::Waiting);
    assert!(first.error_message.is_empty());
    assert_eq!(first.stats.lines_processed, 0);

    let still_missing = papyrus_monitor_poll(&mut monitor);
    assert_eq!(still_missing.kind, ffi::PapyrusPollEventKind::NoChange);
    assert!(still_missing.error_message.is_empty());

    // Create file after waiting -> Attached from byte 0
    fs::write(
        &log_path,
        "[01/01/2026 - 12:00:00AM] Dumping Stacks\n[01/01/2026 - 12:00:01AM] warning: minor\n",
    )
    .unwrap();
    let attached = papyrus_monitor_poll(&mut monitor);
    assert_eq!(attached.kind, ffi::PapyrusPollEventKind::Attached);
    assert!(attached.error_message.is_empty());
    assert_eq!(attached.stats.dumps, 1);
    assert_eq!(attached.stats.warnings, 1);
    assert_eq!(attached.stats.lines_processed, 2);

    // No new bytes -> NoChange
    let idle = papyrus_monitor_poll(&mut monitor);
    assert_eq!(idle.kind, ffi::PapyrusPollEventKind::NoChange);
    assert!(idle.error_message.is_empty());

    // Append complete lines -> Updated
    {
        let mut file = OpenOptions::new().append(true).open(&log_path).unwrap();
        writeln!(file, "[01/01/2026 - 12:00:02AM] Dumping Stack").unwrap();
        writeln!(file, "[01/01/2026 - 12:00:03AM] error: script failure").unwrap();
        file.flush().unwrap();
    }
    let updated = papyrus_monitor_poll(&mut monitor);
    assert_eq!(updated.kind, ffi::PapyrusPollEventKind::Updated);
    assert!(updated.error_message.is_empty());
    assert_eq!(updated.stats.dumps, 1);
    assert_eq!(updated.stats.stacks, 1);
    assert_eq!(updated.stats.warnings, 1);
    assert_eq!(updated.stats.errors, 1);
    assert_eq!(updated.stats.lines_processed, 4);
    assert_eq!(updated.stats.dumps_stacks_ratio, 1.0);

    // Shrink/truncate file -> Rotated with reset counters
    fs::write(&log_path, "[01/01/2026 - 12:01:00AM] error: fresh\n").unwrap();
    let rotated = papyrus_monitor_poll(&mut monitor);
    assert_eq!(rotated.kind, ffi::PapyrusPollEventKind::Rotated);
    assert!(rotated.error_message.is_empty());
    assert_eq!(rotated.stats.dumps, 0);
    assert_eq!(rotated.stats.stacks, 0);
    assert_eq!(rotated.stats.warnings, 0);
    assert_eq!(rotated.stats.errors, 1);
    assert_eq!(rotated.stats.lines_processed, 1);

    // Delete file -> Waiting with zeroed counters
    fs::remove_file(&log_path).unwrap();
    let deleted = papyrus_monitor_poll(&mut monitor);
    assert_eq!(deleted.kind, ffi::PapyrusPollEventKind::Waiting);
    assert!(deleted.error_message.is_empty());
    assert_eq!(deleted.stats.lines_processed, 0);
}

#[test]
fn test_papyrus_monitor_preexisting_file_attaches_at_eof() {
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("Papyrus.0.log");
    fs::write(
        &log_path,
        "[01/01/2026 - 12:00:00AM] Dumping Stacks\n[01/01/2026 - 12:00:01AM] error: old\n",
    )
    .unwrap();

    let mut monitor = papyrus_monitor_new(&log_path.to_string_lossy());
    let attached = papyrus_monitor_poll(&mut monitor);
    assert_eq!(attached.kind, ffi::PapyrusPollEventKind::Attached);
    assert!(attached.error_message.is_empty());
    assert_eq!(attached.stats.dumps, 0);
    assert_eq!(attached.stats.errors, 0);
    assert_eq!(attached.stats.lines_processed, 0);
}

#[test]
fn test_papyrus_monitor_poll_surfaces_read_error_without_swallowing() {
    let dir = tempfile::tempdir().unwrap();
    // Pointing at a directory forces a non-NotFound ReadError from PapyrusMonitor.
    let mut monitor = papyrus_monitor_new(&dir.path().to_string_lossy());

    let step = papyrus_monitor_poll(&mut monitor);
    assert_eq!(step.kind, ffi::PapyrusPollEventKind::ReadError);
    assert!(
        !step.error_message.is_empty(),
        "poll errors must surface across the CXX seam instead of being swallowed"
    );
    assert_eq!(step.stats.lines_processed, 0);
}

#[test]
fn test_papyrus_monitor_poll_preserves_last_known_stats_on_read_error() {
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("Papyrus.0.log");
    let parked_path = dir.path().join("Papyrus.0.log.parked");
    let mut monitor = papyrus_monitor_new(&log_path.to_string_lossy());

    assert_eq!(
        papyrus_monitor_poll(&mut monitor).kind,
        ffi::PapyrusPollEventKind::Waiting
    );

    fs::write(
        &log_path,
        "[01/01/2026 - 12:00:00AM] Dumping Stacks\n\
         [01/01/2026 - 12:00:01AM] Dumping Stacks\n\
         [01/01/2026 - 12:00:02AM] Dumping Stack\n\
         [01/01/2026 - 12:00:03AM] warning: minor\n\
         [01/01/2026 - 12:00:04AM] error: script fault\n",
    )
    .unwrap();

    let attached = papyrus_monitor_poll(&mut monitor);
    assert_eq!(attached.kind, ffi::PapyrusPollEventKind::Attached);
    assert_eq!(attached.stats.dumps, 2);
    assert_eq!(attached.stats.stacks, 1);
    assert_eq!(attached.stats.warnings, 1);
    assert_eq!(attached.stats.errors, 1);
    assert_eq!(attached.stats.lines_processed, 5);
    assert_eq!(attached.stats.dumps_stacks_ratio, 2.0);

    // Swap file out for a blocking directory to force a non-fatal ReadError while attached.
    fs::rename(&log_path, &parked_path).unwrap();
    fs::create_dir(&log_path).unwrap();

    let err_step = papyrus_monitor_poll(&mut monitor);
    assert_eq!(err_step.kind, ffi::PapyrusPollEventKind::ReadError);
    assert!(
        !err_step.error_message.is_empty(),
        "ReadError step must carry a non-empty error_message"
    );
    assert_eq!(err_step.stats.dumps, 2);
    assert_eq!(err_step.stats.stacks, 1);
    assert_eq!(err_step.stats.warnings, 1);
    assert_eq!(err_step.stats.errors, 1);
    assert_eq!(err_step.stats.lines_processed, 5);
    assert_eq!(err_step.stats.dumps_stacks_ratio, 2.0);
}

#[test]
fn test_papyrus_stats_dto_no_activity() {
    let stats = PapyrusStats {
        dumps: 0,
        stacks: 0,
        warnings: 10,
        errors: 0,
        last_modified: None,
        lines_processed: 100,
    };
    let dto = papyrus_stats_to_dto(&stats);
    assert_eq!(dto.dumps_stacks_ratio, 0.0);
    assert_eq!(dto.warnings, 10);
    assert_eq!(dto.lines_processed, 100);
}

#[test]
fn test_papyrus_stats_dto_with_activity() {
    let stats = PapyrusStats {
        dumps: 5,
        stacks: 2,
        warnings: 0,
        errors: 10,
        last_modified: None,
        lines_processed: 50,
    };
    let dto = papyrus_stats_to_dto(&stats);
    assert_eq!(dto.dumps, 5);
    assert_eq!(dto.stacks, 2);
    assert_eq!(dto.errors, 10);
    assert_eq!(dto.dumps_stacks_ratio, 2.5);
}
