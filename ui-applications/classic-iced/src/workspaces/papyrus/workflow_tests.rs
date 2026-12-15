use std::io::Write as _;

use tempfile::TempDir;

use super::*;

#[test]
fn poller_waits_for_missing_log_auto_attaches_tracks_appends_and_detects_rotation() {
    let temp = TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    let mut poller = PapyrusMonitorPoller::new(log_path.clone());

    // 1. Missing file emits Waiting once, then None while still absent.
    assert_eq!(poller.poll_once(), Some(PapyrusPollEvent::Waiting));
    assert_eq!(poller.poll_once(), None);

    // 2. File appears while waiting -> auto-attaches and reads initial lines.
    std::fs::write(
        &log_path,
        "[01/01/2026 - 10:00:00AM] Dumping Stacks\n\
         [01/01/2026 - 10:00:01AM] warning: minor notice\n",
    )
    .expect("create Papyrus.0.log");

    let Some(PapyrusPollEvent::Attached { stats }) = poller.poll_once() else {
        panic!("expected Attached when Papyrus.0.log appears");
    };
    assert_eq!(stats.dumps, 1);
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.lines_processed, 2);

    // 3. Unchanged file returns None.
    assert_eq!(poller.poll_once(), None);

    // 4. Appending new lines emits Updated with cumulative counters.
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .expect("open for append");
        writeln!(file, "[01/01/2026 - 10:00:02AM] Dumping Stack").unwrap();
        writeln!(file, "[01/01/2026 - 10:00:03AM] error: script fault").unwrap();
    }
    let Some(PapyrusPollEvent::Updated { stats }) = poller.poll_once() else {
        panic!("expected Updated on appended lines");
    };
    assert_eq!(stats.dumps, 1);
    assert_eq!(stats.stacks, 1);
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.errors, 1);
    assert_eq!(stats.lines_processed, 4);

    // 5. Truncation/rotation emits Rotated with reset counters.
    std::fs::write(&log_path, "[01/01/2026 - 10:05:00AM] error: fresh boot\n")
        .expect("truncate/rotate log");
    let Some(PapyrusPollEvent::Rotated { stats }) = poller.poll_once() else {
        panic!("expected Rotated when Papyrus.0.log shrinks");
    };
    assert_eq!(stats.dumps, 0);
    assert_eq!(stats.stacks, 0);
    assert_eq!(stats.warnings, 0);
    assert_eq!(stats.errors, 1);
    assert_eq!(stats.lines_processed, 1);

    // 6. Deleting file transitions cleanly back to Waiting.
    std::fs::remove_file(&log_path).expect("remove log");
    assert_eq!(poller.poll_once(), Some(PapyrusPollEvent::Waiting));
}

#[test]
fn poller_attached_to_existing_log_starts_at_eof_and_counts_only_new_lines() {
    let temp = TempDir::new().expect("temp dir");
    let log_path = temp.path().join("Papyrus.0.log");
    std::fs::write(
        &log_path,
        "[01/01/2026 - 09:00:00AM] Dumping Stacks\n\
         [01/01/2026 - 09:00:01AM] error: prior session error\n",
    )
    .expect("seed existing log");

    let mut poller = PapyrusMonitorPoller::new(log_path.clone());
    let Some(PapyrusPollEvent::Attached { stats }) = poller.poll_once() else {
        panic!("expected immediate Attached for existing log");
    };
    assert_eq!(stats.dumps, 0);
    assert_eq!(stats.errors, 0);
    assert_eq!(stats.lines_processed, 0);

    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        writeln!(file, "[01/01/2026 - 09:05:00AM] warning: live warning").unwrap();
    }
    let Some(PapyrusPollEvent::Updated { stats }) = poller.poll_once() else {
        panic!("expected Updated for appended line");
    };
    assert_eq!(stats.warnings, 1);
    assert_eq!(stats.errors, 0);
    assert_eq!(stats.lines_processed, 1);
}

#[test]
fn build_papyrus_window_settings_clamps_to_minimum_dimensions() {
    let settings = build_papyrus_window_settings(PapyrusWindowSize {
        width: 120,
        height: 100,
    });
    assert_eq!(settings.size.width, MIN_PAPYRUS_WINDOW_WIDTH as f32);
    assert_eq!(settings.size.height, MIN_PAPYRUS_WINDOW_HEIGHT as f32);
    assert_eq!(
        settings.min_size,
        Some(Size::new(
            MIN_PAPYRUS_WINDOW_WIDTH as f32,
            MIN_PAPYRUS_WINDOW_HEIGHT as f32,
        ))
    );
    assert!(!settings.exit_on_close_request);
    assert!(settings.resizable);
}
