use tempfile::TempDir;

use super::*;

#[test]
fn classify_results_link_accepts_https_and_file_and_rejects_other_schemes() {
    assert_eq!(
        classify_results_link("https://www.nexusmods.com/fallout4"),
        Ok(ResultsLinkTarget::Https(
            "https://www.nexusmods.com/fallout4".to_string()
        ))
    );
    assert_eq!(
        classify_results_link("  HTTPS://github.com/evildarkarchon/CLASSIC-Fallout4  "),
        Ok(ResultsLinkTarget::Https(
            "HTTPS://github.com/evildarkarchon/CLASSIC-Fallout4".to_string()
        ))
    );

    #[cfg(windows)]
    {
        assert_eq!(
            classify_results_link("file:///C:/Users/Test%20User/crash-AUTOSCAN.md"),
            Ok(ResultsLinkTarget::File(PathBuf::from(
                r"C:\Users\Test User\crash-AUTOSCAN.md"
            )))
        );
        assert_eq!(
            classify_results_link("FILE://localhost/D:/Fallout%204/Logs/crash.log"),
            Ok(ResultsLinkTarget::File(PathBuf::from(
                r"D:\Fallout 4\Logs\crash.log"
            )))
        );
        assert_eq!(
            classify_results_link("file://fileserver/share/report.md"),
            Ok(ResultsLinkTarget::File(PathBuf::from(
                r"\\fileserver\share\report.md"
            )))
        );
    }

    for rejected in [
        "",
        "   ",
        "http://example.com",
        "ftp://example.com/file.zip",
        "javascript:alert(1)",
        "mailto:user@example.com",
        "ms-msdt:/id/PCWDiagnostic",
        "data:text/html,<script>alert(1)</script>",
        "file://",
        "file:///",
        "https://",
        "relative/path.md",
    ] {
        assert!(
            classify_results_link(rejected).is_err(),
            "expected `{rejected}` to be rejected"
        );
    }
}

#[test]
fn load_and_normalize_report_handles_windows_1252_and_classic_framing() {
    let temp = TempDir::new().expect("temp dir");
    let report_path = temp.path().join("crash-2026-01-01-12-00-00-AUTOSCAN.md");

    // Windows-1252 encoded smart quote (0x92) + CLASSIC `* text *` framing + indented rule before heading.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"    -----\n### Crash Summary\n* **SUSPECTS DETECTED!** *\nUser");
    bytes.push(0x92);
    bytes.extend_from_slice(b"s plugin list\n");
    std::fs::write(&report_path, &bytes).unwrap();

    let normalized =
        load_and_normalize_report_blocking(&report_path).expect("should read and normalize");
    assert!(normalized.contains("-----\n\n### Crash Summary"));
    assert!(normalized.contains("**SUSPECTS DETECTED!**"));
    assert!(!normalized.contains("* **SUSPECTS DETECTED!** *"));
    assert!(normalized.contains("User\u{2019}s plugin list"));
}

#[test]
fn delete_report_blocking_removes_file_and_errors_on_missing() {
    let temp = TempDir::new().expect("temp dir");
    let report_path = temp.path().join("crash-2026-01-01-AUTOSCAN.md");
    std::fs::write(&report_path, "# Report").unwrap();
    assert!(report_path.exists());

    delete_report_blocking(&report_path).expect("delete should succeed");
    assert!(!report_path.exists());
    assert!(delete_report_blocking(&report_path).is_err());
}

#[test]
fn collect_report_directories_deduplicates_crash_logs_custom_scan_and_extra_dirs() {
    let temp = TempDir::new().expect("temp dir");
    let crash_logs = temp.path().join("Crash Logs");
    let custom_dir = temp.path().join("Custom Logs");
    std::fs::create_dir_all(&crash_logs).unwrap();
    std::fs::create_dir_all(&custom_dir).unwrap();

    let settings = UserSettings::published_defaults();
    let dirs = collect_report_directories(
        temp.path(),
        &settings,
        &custom_dir.display().to_string(),
        &[crash_logs.clone(), custom_dir.clone()],
    );
    assert_eq!(dirs.len(), 2);

    let watchable = collect_watchable_directories(
        temp.path(),
        &settings,
        &custom_dir.display().to_string(),
        &[temp.path().join("DoesNotExist")],
    );
    assert_eq!(watchable.len(), 2);
}

#[test]
fn open_file_link_blocking_errors_when_target_and_parent_are_missing() {
    let missing = Path::new(r"Z:\__classic_nonexistent_dir__\__missing__\report.md");
    assert!(open_file_link_blocking(missing).is_err());
}
