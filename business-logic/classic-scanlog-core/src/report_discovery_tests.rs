use super::*;
use std::fs::{self, FileTimes};
use std::time::{Duration, UNIX_EPOCH};
use tempfile::TempDir;

#[test]
fn autoscan_filename_filter_matches_case_insensitively_and_rejects_arbitrary_markdown() {
    assert!(is_autoscan_report_filename("crash-2025-01-01-AUTOSCAN.md"));
    assert!(is_autoscan_report_filename(
        "GameFiles-2025-01-01-12-30-45-autoscan.MD"
    ));
    assert!(is_autoscan_report_filename("custom-AutoScan.md"));
    assert!(!is_autoscan_report_filename("notes.md"));
    assert!(!is_autoscan_report_filename("README.MD"));
    assert!(!is_autoscan_report_filename("crash-2025-01-01.log"));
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

    let underscore = parse_report_filename_timestamp("GameFiles-2024-01-15_08-30-45-AUTOSCAN.md")
        .expect("underscore datetime separator should parse");
    assert_eq!(underscore, hyphen);

    let all_underscore =
        parse_report_filename_timestamp("GameFiles_2024_01_15_08_30_45-AUTOSCAN.md")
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
fn discover_reports_filters_deduplicates_and_sorts_newest_first_with_filename_tiebreak() {
    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();

    // Matching files
    let older = dir_a.path().join("crash-2025-01-01-08-00-00-AUTOSCAN.md");
    let tied_a = dir_a.path().join("crash-2025-01-02-09-00-00-AUTOSCAN.md");
    let tied_b = dir_b
        .path()
        .join("GameFiles-2025-01-02_09-00-00-autoscan.md");

    // Non-matching entries that must be excluded
    let arbitrary_md = dir_a.path().join("notes.md");
    let crash_log = dir_a.path().join("crash-2025-01-03.log");
    let fake_dir = dir_a.path().join("directory-AUTOSCAN.md");
    let nested_dir = dir_a.path().join("nested");

    fs::write(&older, "older report").unwrap();
    fs::write(&tied_a, "tied a report").unwrap();
    fs::write(&tied_b, "tied b report").unwrap();
    fs::write(&arbitrary_md, "# Not an autoscan report").unwrap();
    fs::write(&crash_log, "crash log").unwrap();
    fs::create_dir(&fake_dir).unwrap();
    fs::create_dir(&nested_dir).unwrap();
    fs::write(
        nested_dir.join("crash-2025-01-04-AUTOSCAN.md"),
        "nested report must not be returned",
    )
    .unwrap();

    let t_older = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let t_newer = UNIX_EPOCH + Duration::from_secs(1_700_000_500);

    fs::File::options()
        .write(true)
        .open(&older)
        .unwrap()
        .set_times(FileTimes::new().set_modified(t_older))
        .unwrap();
    for path in [&tied_a, &tied_b] {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(t_newer))
            .unwrap();
    }

    // Pass dir_a twice plus a missing directory to verify deduplication and fail-soft skipping.
    let missing = dir_a.path().join("does-not-exist");
    let discovered = discover_reports([dir_a.path(), &missing, dir_b.path(), dir_a.path()]);

    let filenames: Vec<&str> = discovered.iter().map(|r| r.filename.as_str()).collect();
    // Both tied files share t_newer; 'c' > 'G' in ASCII descending order so crash-... comes first.
    assert_eq!(
        filenames,
        vec![
            "crash-2025-01-02-09-00-00-AUTOSCAN.md",
            "GameFiles-2025-01-02_09-00-00-autoscan.md",
            "crash-2025-01-01-08-00-00-AUTOSCAN.md",
        ]
    );
    assert_eq!(
        discovered[1].timestamp.map(|ts| ts.to_string()),
        Some("2025-01-02 09:00:00".to_string())
    );
    assert_eq!(discovered[0].size_bytes, "tied a report".len() as u64);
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
