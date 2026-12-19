use super::*;
use std::io::Write;

#[test]
fn test_papyrus_stats_ratios() {
    let mut stats = PapyrusStats::new();
    stats.dumps = 10;
    stats.stacks = 5;

    assert_eq!(stats.dumps_to_stacks_ratio(), 2.0);
}

#[test]
fn test_process_line() {
    let mut stats = PapyrusStats::new();

    stats.process_line("Some log content");
    assert_eq!(stats.lines_processed, 1);
    assert_eq!(stats.dumps, 0);

    stats.process_line("Dumping Stacks for thread 0x1234");
    assert_eq!(stats.dumps, 1);

    stats.process_line("Dumping Stack for function foo");
    assert_eq!(stats.stacks, 1);

    stats.process_line("[2024/01/01] warning: Variable not initialized");
    assert_eq!(stats.warnings, 1);

    stats.process_line("[2024/01/01] error: Null reference");
    assert_eq!(stats.errors, 1);
}

#[test]
fn monitor_waiting_deduplicates_and_auto_attaches_from_byte_zero_when_created() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let mut monitor = PapyrusMonitor::new(log_path.clone());

    assert_eq!(monitor.log_path(), log_path.as_path());
    assert_eq!(monitor.stats(), &PapyrusStats::new());

    // Missing file emits Waiting once, then None while still absent.
    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));
    assert_eq!(monitor.poll_once(), None);
    assert_eq!(monitor.poll_once(), None);

    // Creating the file after waiting attaches from byte 0 and counts initial complete lines.
    std::fs::write(
        &log_path,
        "[01/01/2026 - 10:00:00AM] Dumping Stacks\r\n\
         [01/01/2026 - 10:00:01AM] warning: minor notice\n",
    )
    .expect("create Papyrus.0.log");

    let Some(PapyrusPollEvent::Attached { stats }) = monitor.poll_once() else {
        panic!("expected Attached when Papyrus.0.log appears after waiting");
    };
    assert_eq!(stats.dumps, 1);
    assert_eq!(stats.stacks, 0);
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.errors, 0);
    assert_eq!(stats.lines_processed, 2);
    assert!(stats.last_modified.is_some());
    assert_eq!(monitor.stats(), &stats);
}

#[test]
fn monitor_preexisting_log_attaches_at_eof_with_zeroed_counters() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    std::fs::write(
        &log_path,
        "[01/01/2026 - 09:00:00AM] Dumping Stacks\n\
         [01/01/2026 - 09:00:01AM] error: prior session error\n",
    )
    .expect("seed existing Papyrus.0.log");

    let mut monitor = PapyrusMonitor::new(log_path);
    let Some(PapyrusPollEvent::Attached { stats }) = monitor.poll_once() else {
        panic!("expected Attached for pre-existing Papyrus.0.log");
    };
    assert_eq!(stats.dumps, 0);
    assert_eq!(stats.stacks, 0);
    assert_eq!(stats.warnings, 0);
    assert_eq!(stats.errors, 0);
    assert_eq!(stats.lines_processed, 0);
    assert!(stats.last_modified.is_some());
    assert_eq!(monitor.stats(), &stats);
}

#[test]
fn monitor_returns_none_when_unchanged_and_tracks_incremental_appends_and_ratio() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    std::fs::write(&log_path, "[01/01/2026 - 09:00:00AM] prior line\n").expect("seed log");

    let mut monitor = PapyrusMonitor::new(log_path.clone());
    assert!(matches!(
        monitor.poll_once(),
        Some(PapyrusPollEvent::Attached { .. })
    ));

    // Unchanged file emits None.
    assert_eq!(monitor.poll_once(), None);

    // Append complete lines -> Updated with cumulative counters and ratio.
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .expect("open for append");
        writeln!(file, "[01/01/2026 - 09:01:00AM] Dumping Stacks").unwrap();
        writeln!(file, "[01/01/2026 - 09:01:01AM] Dumping Stacks").unwrap();
        writeln!(file, "[01/01/2026 - 09:01:02AM] Dumping Stack").unwrap();
        writeln!(file, "[01/01/2026 - 09:01:03AM] warning: minor lag").unwrap();
        writeln!(file, "[01/01/2026 - 09:01:04AM] error: script fault").unwrap();
    }

    let Some(PapyrusPollEvent::Updated { stats }) = monitor.poll_once() else {
        panic!("expected Updated after appending complete lines");
    };
    assert_eq!(stats.dumps, 2);
    assert_eq!(stats.stacks, 1);
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.errors, 1);
    assert_eq!(stats.lines_processed, 5);
    assert_eq!(stats.dumps_to_stacks_ratio(), 2.0);
    assert_eq!(monitor.stats(), &stats);

    // Next poll without further writes returns None.
    assert_eq!(monitor.poll_once(), None);
}

#[test]
fn monitor_buffers_incomplete_trailing_lines_across_polls_including_split_crlf() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let mut monitor = PapyrusMonitor::new(log_path.clone());

    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));

    // File appears with 1 complete line + 1 incomplete trailing fragment (no newline).
    std::fs::write(
        &log_path,
        b"[01/01/2026] warning: initial\n[01/01/2026] Dumping ",
    )
    .expect("create with partial trailing line");

    let Some(PapyrusPollEvent::Attached { stats }) = monitor.poll_once() else {
        panic!("expected Attached");
    };
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.dumps, 0);
    assert_eq!(stats.lines_processed, 1);

    // Append more of the same line ending in CR only -> still incomplete, no Updated event.
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        file.write_all(b"Stacks\r").unwrap();
    }
    assert_eq!(monitor.poll_once(), None);
    assert_eq!(monitor.stats().dumps, 0);
    assert_eq!(monitor.stats().lines_processed, 1);

    // Append LF + another partial fragment -> completes the first line and buffers the next.
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        file.write_all(b"\n[01/01/2026] err").unwrap();
    }
    let Some(PapyrusPollEvent::Updated { stats }) = monitor.poll_once() else {
        panic!("expected Updated once LF completes buffered line");
    };
    assert_eq!(stats.dumps, 1);
    assert_eq!(stats.errors, 0);
    assert_eq!(stats.lines_processed, 2);

    // Finish the second partial line.
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        file.write_all(b"or: delayed flush\n").unwrap();
    }
    let Some(PapyrusPollEvent::Updated { stats }) = monitor.poll_once() else {
        panic!("expected Updated once second line completes");
    };
    assert_eq!(stats.dumps, 1);
    assert_eq!(stats.errors, 1);
    assert_eq!(stats.lines_processed, 3);
}

#[test]
fn monitor_preserves_exact_raw_byte_offsets_across_invalid_utf8_bytes() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let mut monitor = PapyrusMonitor::new(log_path.clone());

    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));

    // Invalid UTF-8 bytes (0x80, 0x92, 0xFF) expand under lossy UTF-8 conversion
    // (1 raw byte -> 3 UTF-8 bytes per replacement char). Cursor must track raw bytes.
    std::fs::write(
        &log_path,
        b"[01/01/2026] \x80\x92\xff warning: cp1252 line\n",
    )
    .expect("write non-UTF-8 initial line");

    let Some(PapyrusPollEvent::Attached { stats }) = monitor.poll_once() else {
        panic!("expected Attached");
    };
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.lines_processed, 1);

    // Immediately append a short line (shorter than the UTF-8 expansion delta!).
    // If cursor had drifted by UTF-8 lossy length, this would falsely look shrunk or skip bytes.
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        file.write_all(b"\xff error: next\n").unwrap();
    }

    let Some(PapyrusPollEvent::Updated { stats }) = monitor.poll_once() else {
        panic!("expected Updated without false rotation or byte skip");
    };
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.errors, 1);
    assert_eq!(stats.lines_processed, 2);

    // Append one more short line to verify the second invalid-UTF-8 poll also tracked exact bytes.
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        file.write_all(b"Dumping Stack\n").unwrap();
    }

    let Some(PapyrusPollEvent::Updated { stats }) = monitor.poll_once() else {
        panic!("expected Updated on third line");
    };
    assert_eq!(stats.stacks, 1);
    assert_eq!(stats.lines_processed, 3);
}

#[test]
fn monitor_detects_shrink_rotation_and_resets_counters_cursor_and_partial_buffer() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let mut monitor = PapyrusMonitor::new(log_path.clone());

    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));

    // Initial large log with a trailing incomplete "Dumping " fragment.
    std::fs::write(
        &log_path,
        b"[01/01/2026 - 10:00:00AM] Dumping Stacks\n\
          [01/01/2026 - 10:00:01AM] warning: old session warning with padding text\n\
          Dumping ",
    )
    .expect("create initial log");

    let Some(PapyrusPollEvent::Attached { stats }) = monitor.poll_once() else {
        panic!("expected Attached");
    };
    assert_eq!(stats.dumps, 1);
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.lines_processed, 2);

    // Shrink / rotate the log; first line starts with "Stacks\n" to prove old "Dumping " partial
    // buffer was cleared rather than concatenated into "Dumping Stacks".
    std::fs::write(&log_path, b"Stacks\n[01/01/2026] error: fresh boot\n")
        .expect("rotate Papyrus.0.log");

    let Some(PapyrusPollEvent::Rotated { stats }) = monitor.poll_once() else {
        panic!("expected Rotated when file shrinks");
    };
    assert_eq!(stats.dumps, 0);
    assert_eq!(stats.stacks, 0);
    assert_eq!(stats.warnings, 0);
    assert_eq!(stats.errors, 1);
    assert_eq!(stats.lines_processed, 2);
    assert_eq!(monitor.stats(), &stats);

    // Unchanged after rotation returns None, then subsequent appends resume from the new cursor.
    assert_eq!(monitor.poll_once(), None);
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        writeln!(file, "[01/01/2026] warning: post-rotation").unwrap();
    }
    let Some(PapyrusPollEvent::Updated { stats }) = monitor.poll_once() else {
        panic!("expected Updated after post-rotation append");
    };
    assert_eq!(stats.errors, 1);
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.lines_processed, 3);
}

#[test]
fn monitor_deletion_resets_state_to_waiting_and_recreates_from_byte_zero() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let mut monitor = PapyrusMonitor::new(log_path.clone());

    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));

    std::fs::write(
        &log_path,
        b"[01/01/2026] Dumping Stacks\n\
          [01/01/2026] error: before delete\n\
          Dumping ",
    )
    .expect("create log");
    assert!(matches!(
        monitor.poll_once(),
        Some(PapyrusPollEvent::Attached { .. })
    ));
    assert_eq!(monitor.stats().dumps, 1);
    assert_eq!(monitor.stats().errors, 1);

    // Delete file -> emits Waiting, resets counters/cursor/partial buffer, deduplicates while gone.
    std::fs::remove_file(&log_path).expect("delete log");
    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));
    assert_eq!(monitor.stats(), &PapyrusStats::new());
    assert_eq!(monitor.poll_once(), None);

    // Recreate log -> attaches from byte 0 without leaking old partial buffer or counters.
    std::fs::write(&log_path, b"Stacks\n[01/01/2026] warning: recreated\n").expect("recreate log");
    let Some(PapyrusPollEvent::Attached { stats }) = monitor.poll_once() else {
        panic!("expected Attached from byte 0 after recreation");
    };
    assert_eq!(stats.dumps, 0);
    assert_eq!(stats.errors, 0);
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.lines_processed, 2);
}

#[test]
fn monitor_non_fatal_read_error_preserves_attached_state_and_recovers_automatically() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let parked_path = temp.path().join("Papyrus.0.log.parked");
    let mut monitor = PapyrusMonitor::new(log_path.clone());

    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));
    std::fs::write(&log_path, b"[01/01/2026] Dumping Stacks\n").expect("create log");
    let Some(PapyrusPollEvent::Attached { stats }) = monitor.poll_once() else {
        panic!("expected Attached");
    };
    assert_eq!(stats.dumps, 1);
    assert_eq!(stats.lines_processed, 1);

    // Swap file out for a directory at the same path to force a deterministic cross-platform
    // non-NotFound I/O error without deleting the monitor's attached state.
    std::fs::rename(&log_path, &parked_path).expect("park log file");
    std::fs::create_dir(&log_path).expect("create blocking directory at log_path");

    let Some(PapyrusPollEvent::ReadError(message)) = monitor.poll_once() else {
        panic!("expected ReadError when log_path is unreadable/directory");
    };
    assert!(!message.is_empty());
    // Valid attached state must remain intact across the non-fatal ReadError.
    assert_eq!(monitor.stats().dumps, 1);
    assert_eq!(monitor.stats().lines_processed, 1);

    // Restore the file and append a new line -> monitor recovers automatically at prior cursor.
    std::fs::remove_dir(&log_path).expect("remove blocking directory");
    std::fs::rename(&parked_path, &log_path).expect("restore log file");
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        writeln!(file, "[01/01/2026] error: recovered after error").unwrap();
    }

    let Some(PapyrusPollEvent::Updated { stats }) = monitor.poll_once() else {
        panic!("expected automatic Updated recovery once file is readable again");
    };
    assert_eq!(stats.dumps, 1);
    assert_eq!(stats.errors, 1);
    assert_eq!(stats.lines_processed, 2);
}

#[test]
fn monitor_handles_truncation_to_zero_bytes_and_resumes_counting() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let mut monitor = PapyrusMonitor::new(log_path.clone());

    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));
    std::fs::write(&log_path, b"[01/01/2026] Dumping Stacks\n").expect("create log");
    assert!(matches!(
        monitor.poll_once(),
        Some(PapyrusPollEvent::Attached { .. })
    ));

    // Truncate completely to 0 bytes.
    std::fs::write(&log_path, b"").expect("truncate to empty");
    let Some(PapyrusPollEvent::Rotated { stats }) = monitor.poll_once() else {
        panic!("expected Rotated on 0-byte truncation");
    };
    assert_eq!(stats.dumps, 0);
    assert_eq!(stats.lines_processed, 0);
    assert_eq!(monitor.poll_once(), None);

    // Append after 0-byte rotation.
    std::fs::write(&log_path, b"[01/01/2026] error: after empty rotation\n").expect("append");
    let Some(PapyrusPollEvent::Updated { stats }) = monitor.poll_once() else {
        panic!("expected Updated after appending to empty rotated file");
    };
    assert_eq!(stats.errors, 1);
    assert_eq!(stats.lines_processed, 1);
}

#[test]
fn monitor_waiting_read_error_recovers_to_waiting_on_not_found_and_attaches_from_byte_zero() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let mut monitor = PapyrusMonitor::new(log_path.clone());

    // Initial missing file emits Waiting once, then deduplicates.
    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));
    assert_eq!(monitor.poll_once(), None);

    // Transient fault (blocking directory) emits ReadError while unattached.
    std::fs::create_dir(&log_path).expect("create blocking directory at log_path");
    let Some(PapyrusPollEvent::ReadError(message)) = monitor.poll_once() else {
        panic!("expected ReadError while blocking directory exists");
    };
    assert!(!message.is_empty());

    // Fault disappears (NotFound): must re-emit Waiting so frontends clear Error, then deduplicate.
    std::fs::remove_dir(&log_path).expect("remove blocking directory");
    assert_eq!(monitor.poll_once(), Some(PapyrusPollEvent::Waiting));
    assert_eq!(monitor.poll_once(), None);

    // File appears afterwards: must still attach from byte 0 and count initial lines.
    std::fs::write(
        &log_path,
        b"[01/01/2026] Dumping Stacks\n[01/01/2026] warning: initial after recovery\n",
    )
    .expect("create Papyrus.0.log");
    let Some(PapyrusPollEvent::Attached { stats }) = monitor.poll_once() else {
        panic!("expected Attached from byte 0 after Waiting -> ReadError -> NotFound");
    };
    assert_eq!(stats.dumps, 1);
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.lines_processed, 2);
}

#[test]
fn monitor_updates_last_modified_on_partial_trailing_fragment_read() {
    use std::time::{Duration, SystemTime};

    let temp = tempfile::TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let initial_time = SystemTime::now()
        .checked_sub(Duration::from_secs(60))
        .expect("subtract 60s");
    let updated_time = initial_time + Duration::from_secs(30);

    {
        let mut file = std::fs::File::create(&log_path).expect("create log");
        file.write_all(b"[01/01/2026] warning: initial\n").unwrap();
        file.flush().unwrap();
        file.set_modified(initial_time).expect("set initial mtime");
    }

    let mut monitor = PapyrusMonitor::new(log_path.clone());
    assert!(matches!(
        monitor.poll_once(),
        Some(PapyrusPollEvent::Attached { .. })
    ));
    let attached_mtime = monitor
        .stats()
        .last_modified
        .expect("attached last_modified");

    // Append an incomplete trailing fragment (no newline) with a newer modification timestamp.
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .expect("open for append");
        file.write_all(b"[01/01/2026] Dumping ").unwrap();
        file.flush().unwrap();
        file.set_modified(updated_time).expect("set updated mtime");
    }

    // No complete line yet -> poll_once returns None, but last_modified advances.
    assert_eq!(monitor.poll_once(), None);
    let partial_mtime = monitor
        .stats()
        .last_modified
        .expect("last_modified after partial read");
    assert!(
        partial_mtime > attached_mtime,
        "expected last_modified to advance on partial-line read (attached={attached_mtime:?}, partial={partial_mtime:?})"
    );
    assert_eq!(monitor.stats().lines_processed, 0);
}
