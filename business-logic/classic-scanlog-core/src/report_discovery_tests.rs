use super::*;
use std::fs::{self, FileTimes};
use std::time::{Duration, UNIX_EPOCH};
use tempfile::TempDir;

fn set_mtime(path: &Path, secs: u64) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(secs)))
        .unwrap();
}

#[test]
fn autoscan_filename_filter_matches_autoscan_reports_and_excludes_game_setup_reports() {
    assert!(is_autoscan_report_filename("crash-2025-01-01-AUTOSCAN.md"));
    assert!(is_autoscan_report_filename("custom-AutoScan.md"));
    assert!(is_autoscan_report_filename(
        "crash-2025-01-01-12-30-45-autoscan.MD"
    ));

    // Legacy Game Setup Reports must be excluded case-insensitively.
    assert!(!is_autoscan_report_filename(
        "GameFiles-2025-01-01-12-30-45-AUTOSCAN.md"
    ));
    assert!(!is_autoscan_report_filename(
        "gamefiles-2025-01-01_12-30-45-autoscan.MD"
    ));
    assert!(!is_autoscan_report_filename(
        "GameFiles-2026-04-15-09-30-45.md"
    ));

    // Arbitrary markdown, logs, and empty stems must be excluded.
    assert!(!is_autoscan_report_filename("notes.md"));
    assert!(!is_autoscan_report_filename("README.MD"));
    assert!(!is_autoscan_report_filename("crash-2025-01-01.log"));
    assert!(!is_autoscan_report_filename("-AUTOSCAN.md"));
    assert!(!is_autoscan_report_filename("AUTOSCAN.md"));
}

#[test]
fn parse_timestamp_supports_hyphen_underscore_and_date_only_formats() {
    let hyphen = parse_report_filename_timestamp("crash-2024-01-15-08-30-45-AUTOSCAN.md")
        .expect("hyphenated datetime should parse");
    assert_eq!(
        hyphen,
        ReportFilenameTimestamp {
            year: 2024,
            month: 1,
            day: 15,
            time: Some((8, 30, 45)),
        }
    );
    assert_eq!(hyphen.to_string(), "2024-01-15 08:30:45");

    let underscore = parse_report_filename_timestamp("crash-2024-01-15_08-30-45-AUTOSCAN.md")
        .expect("underscore datetime separator should parse");
    assert_eq!(underscore, hyphen);

    let all_underscore = parse_report_filename_timestamp("crash_2024_01_15_08_30_45-AUTOSCAN.md")
        .expect("underscore date and time separators should parse");
    assert_eq!(all_underscore, hyphen);

    let date_only = parse_report_filename_timestamp("crash-2025-02-28-AUTOSCAN.md")
        .expect("date-only fallback should parse");
    assert_eq!(
        date_only,
        ReportFilenameTimestamp {
            year: 2025,
            month: 2,
            day: 28,
            time: None,
        }
    );
    assert_eq!(date_only.to_string(), "2025-02-28");

    let bad_time = parse_report_filename_timestamp("crash-2025-02-28-25-99-00-AUTOSCAN.md")
        .expect("invalid time should fall back to date-only");
    assert_eq!(bad_time, date_only);

    assert_eq!(parse_report_filename_timestamp("notes-AUTOSCAN.md"), None);
    assert_eq!(
        parse_report_filename_timestamp("crash-2025-13-01-AUTOSCAN.md"),
        None
    );
    assert_eq!(
        parse_report_filename_timestamp("crash-2025-02-30-AUTOSCAN.md"),
        None
    );
}

#[test]
fn canonical_formatting_covers_sizes_filename_timestamps_and_utc_fallbacks() {
    assert_eq!(format_report_size(0), "0 B");
    assert_eq!(format_report_size(1023), "1023 B");
    assert_eq!(format_report_size(1024), "1.0 KB");
    assert_eq!(format_report_size(1536), "1.5 KB");
    assert_eq!(format_report_size(1024 * 1024), "1.00 MB");
    assert_eq!(format_report_size(2 * 1024 * 1024 + 524_288), "2.50 MB");

    let ts = parse_report_filename_timestamp("crash-2024-02-29-12-34-56-AUTOSCAN.md");
    assert_eq!(
        format_report_timestamp(ts, Some(UNIX_EPOCH)),
        Some("2024-02-29 12:34:56".to_string())
    );

    // Leap day UTC fallback (2024-02-29 12:34:56 UTC = 1_709_210_096).
    let leap_day = UNIX_EPOCH + Duration::from_secs(1_709_210_096);
    assert_eq!(
        format_report_timestamp(None, Some(leap_day)),
        Some("2024-02-29 12:34:56 UTC".to_string())
    );
    assert_eq!(
        format_report_timestamp(None, Some(UNIX_EPOCH)),
        Some("1970-01-01 00:00:00 UTC".to_string())
    );
    assert_eq!(format_report_timestamp(None, None), None);
}

#[test]
fn catalog_directories_for_installation_root_adds_crash_logs_and_filters_relative_customs() {
    let root = TempDir::new().unwrap();
    let custom = TempDir::new().unwrap();
    let dirs = CatalogDirectories::for_installation_root(
        root.path(),
        [
            PathBuf::from("   "),
            PathBuf::from("relative/folder"),
            custom.path().to_path_buf(),
        ],
    );

    assert_eq!(dirs.primary(), &[root.path().join("Crash Logs")]);
    assert_eq!(dirs.custom(), &[custom.path().to_path_buf()]);
}

#[test]
fn catalog_filters_excludes_game_setup_reports_deduplicates_and_sorts_newest_first() {
    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();

    let older = dir_a.path().join("crash-2025-01-01-08-00-00-AUTOSCAN.md");
    let tied_a = dir_a.path().join("crash-2025-01-02-09-00-00-AUTOSCAN.md");
    let tied_b = dir_b.path().join("alpha-2025-01-02_09-00-00-autoscan.md");
    let legacy_game_setup = dir_a
        .path()
        .join("GameFiles-2025-01-03-10-00-00-AUTOSCAN.md");
    let new_game_setup = dir_a.path().join("GameFiles-2025-01-03-10-00-00.md");
    let arbitrary_md = dir_a.path().join("notes.md");
    let crash_log = dir_a.path().join("crash-2025-01-03.log");
    let fake_dir = dir_a.path().join("directory-AUTOSCAN.md");
    let nested_dir = dir_a.path().join("nested");

    fs::write(&older, "older report").unwrap();
    fs::write(&tied_a, "tied a report").unwrap();
    fs::write(&tied_b, "tied b report").unwrap();
    fs::write(&legacy_game_setup, "# Game Files").unwrap();
    fs::write(&new_game_setup, "# Game Files").unwrap();
    fs::write(&arbitrary_md, "# Not an autoscan report").unwrap();
    fs::write(&crash_log, "crash log").unwrap();
    fs::create_dir(&fake_dir).unwrap();
    fs::create_dir(&nested_dir).unwrap();
    fs::write(
        nested_dir.join("crash-2025-01-04-AUTOSCAN.md"),
        "nested report must not be returned",
    )
    .unwrap();

    set_mtime(&older, 1_700_000_000);
    set_mtime(&tied_a, 1_700_000_500);
    set_mtime(&tied_b, 1_700_000_500);
    set_mtime(&legacy_game_setup, 1_700_001_000);

    let missing = dir_a.path().join("does-not-exist");
    let mut catalog = AutoscanReportCatalog::with_directories(CatalogDirectories::from_paths([
        dir_a.path().to_path_buf(),
        missing,
        dir_b.path().to_path_buf(),
        dir_a.path().to_path_buf(),
    ]));

    let summary = catalog.refresh(None);
    assert!(summary.inventory_changed);
    assert!(summary.watchable_dirs_changed);
    assert_eq!(summary.selected, SelectedReportStatus::NoneSelected);
    assert_eq!(catalog.watchable_directories().len(), 2);

    let filenames: Vec<&str> = catalog
        .entries()
        .iter()
        .map(|entry| entry.filename.as_str())
        .collect();
    assert_eq!(
        filenames,
        vec![
            "crash-2025-01-02-09-00-00-AUTOSCAN.md",
            "alpha-2025-01-02_09-00-00-autoscan.md",
            "crash-2025-01-01-08-00-00-AUTOSCAN.md",
        ]
    );
    assert_eq!(
        catalog.entries()[1].display_timestamp.as_deref(),
        Some("2025-01-02 09:00:00")
    );
    assert_eq!(
        catalog.entries()[0].size_bytes,
        "tied a report".len() as u64
    );
    assert_eq!(catalog.entries()[0].display_size, "13 B");

    // Second unchanged refresh reports inventory_changed = false and watchable_dirs_changed = false.
    let second = catalog.refresh(None);
    assert!(!second.inventory_changed);
    assert!(!second.watchable_dirs_changed);
}

#[test]
fn baseline_seeding_new_badges_mark_read_pruning_and_session_registration() {
    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();

    let preexisting = dir_a.path().join("crash-2025-01-01-08-00-00-AUTOSCAN.md");
    fs::write(&preexisting, "initial").unwrap();
    set_mtime(&preexisting, 1_700_000_000);

    let mut catalog =
        AutoscanReportCatalog::with_directories(CatalogDirectories::from_paths([dir_a
            .path()
            .to_path_buf()]));

    // Initial discovery seeds dir_a without marking pre-existing reports NEW.
    catalog.refresh(None);
    assert_eq!(catalog.entries().len(), 1);
    assert_eq!(catalog.unread_count(), 0);
    assert!(!catalog.is_new(&preexisting));

    // A new report created in the already-seeded directory becomes NEW.
    let appeared = dir_a.path().join("crash-2025-01-02-09-00-00-AUTOSCAN.md");
    fs::write(&appeared, "new crash").unwrap();
    set_mtime(&appeared, 1_700_000_500);

    let summary = catalog.refresh(Some(&preexisting));
    assert!(summary.inventory_changed);
    assert_eq!(summary.selected, SelectedReportStatus::Unchanged);
    assert_eq!(catalog.unread_count(), 1);
    assert!(catalog.is_new(&appeared));
    assert_eq!(
        catalog.newest_unread().map(|e| e.path.as_path()),
        Some(appeared.as_path())
    );

    // Marking read clears NEW and updates entries() + unread_count().
    assert!(catalog.mark_read(&appeared));
    assert!(!catalog.mark_read(&appeared));
    assert_eq!(catalog.unread_count(), 0);
    assert!(!catalog.entry(&appeared).unwrap().is_new);

    // Registering a session-generated report in a never-before-seen directory preserves NEW even
    // while seeding other pre-existing files in that directory, and ignores Game Setup Reports.
    let other_preexisting = dir_b.path().join("crash-2025-01-01-07-00-00-AUTOSCAN.md");
    let generated = dir_b.path().join("crash-2025-01-03-10-00-00-AUTOSCAN.md");
    let game_setup = dir_b
        .path()
        .join("GameFiles-2025-01-03-10-00-00-AUTOSCAN.md");
    fs::write(&other_preexisting, "old in b").unwrap();
    fs::write(&generated, "generated in b").unwrap();
    fs::write(&game_setup, "# game setup").unwrap();
    set_mtime(&other_preexisting, 1_699_999_000);
    set_mtime(&generated, 1_700_001_000);

    catalog.register_generated([&generated, &game_setup]);
    assert_eq!(catalog.extra_directories(), &[dir_b.path().to_path_buf()]);
    assert_eq!(catalog.unread_count(), 1);

    catalog.refresh(None);
    assert_eq!(catalog.entries().len(), 4);
    assert!(catalog.is_new(&generated));
    assert!(!catalog.is_new(&other_preexisting));
    assert!(catalog.entry(&game_setup).is_none());
    assert_eq!(catalog.unread_count(), 1);

    // Deleting a file on disk prunes it so re-creating it later marks it NEW again.
    fs::remove_file(&appeared).unwrap();
    let after_delete = catalog.refresh(Some(&appeared));
    assert!(after_delete.inventory_changed);
    assert_eq!(after_delete.selected, SelectedReportStatus::Disappeared);
    assert!(catalog.entry(&appeared).is_none());

    fs::write(&appeared, "recreated").unwrap();
    set_mtime(&appeared, 1_700_002_000);
    catalog.refresh(None);
    assert!(catalog.is_new(&appeared));
    assert_eq!(catalog.unread_count(), 2);
}

#[test]
fn overwrite_detection_remove_deleted_and_stale_async_batches() {
    let dir = TempDir::new().unwrap();
    let r1 = dir.path().join("crash-2025-01-01-08-00-00-AUTOSCAN.md");
    let r2 = dir.path().join("crash-2025-01-02-09-00-00-AUTOSCAN.md");
    fs::write(&r1, "v1").unwrap();
    fs::write(&r2, "v1").unwrap();
    set_mtime(&r1, 1_700_000_000);
    set_mtime(&r2, 1_700_000_500);

    let mut catalog =
        AutoscanReportCatalog::with_directories(CatalogDirectories::from_paths([dir
            .path()
            .to_path_buf()]));
    catalog.refresh(Some(&r2));

    // Overwriting selected report changes size/mtime -> SelectedReportStatus::Overwritten.
    fs::write(&r2, "v2 overwritten content").unwrap();
    set_mtime(&r2, 1_700_000_600);
    let summary = catalog.refresh(Some(&r2));
    assert!(summary.inventory_changed);
    assert_eq!(summary.selected, SelectedReportStatus::Overwritten);

    // Async two-phase refresh rejects stale batches when a newer plan or remove_deleted intervenes.
    let stale_plan = catalog.prepare_refresh();
    let stale_batch = stale_plan.execute();

    let removed = catalog.remove_deleted(&r2);
    assert!(removed.removed);
    assert_eq!(removed.adjacent.as_deref(), Some(r1.as_path()));
    assert!(catalog.entry(&r2).is_none());

    // Applying the pre-delete batch must be rejected as Stale so r2 is not resurrected.
    assert_eq!(
        catalog.apply_refresh(stale_batch.clone(), Some(&r1)),
        RefreshOutcome::Stale
    );
    assert!(catalog.entry(&r2).is_none());

    // A fresh async batch applies cleanly, and replaying it returns Stale.
    let fresh_batch = catalog.prepare_refresh().execute();
    let applied = catalog.apply_refresh(fresh_batch.clone(), Some(&r1));
    assert!(matches!(applied, RefreshOutcome::Applied(_)));
    assert_eq!(
        catalog.apply_refresh(fresh_batch, Some(&r1)),
        RefreshOutcome::Stale
    );
}

#[test]
fn read_report_file_handles_utf8_bom_and_windows_1252_both_async_and_sync() {
    let dir = TempDir::new().unwrap();

    let utf8_bom_path = dir.path().join("bom-AUTOSCAN.md");
    let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
    bom_bytes.extend_from_slice("# Report — Café".as_bytes());
    fs::write(&utf8_bom_path, bom_bytes).unwrap();

    // Windows-1252 bytes: "Report — caf\xe9" (0x97 = em dash, 0xE9 = é)
    let win1252_path = dir.path().join("legacy-AUTOSCAN.md");
    fs::write(&win1252_path, b"Report \x97 caf\xe9").unwrap();

    let sync_bom = read_report_file_sync(&utf8_bom_path).unwrap();
    assert_eq!(sync_bom, "# Report — Café");

    let sync_1252 = read_report_file_sync(&win1252_path).unwrap();
    assert_eq!(sync_1252, "Report — café");

    let runtime = classic_shared_core::get_runtime();
    let async_bom = runtime.block_on(read_report_file(&utf8_bom_path)).unwrap();
    assert_eq!(async_bom, "# Report — Café");

    let async_1252 = runtime.block_on(read_report_file(&win1252_path)).unwrap();
    assert_eq!(async_1252, "Report — café");
}
