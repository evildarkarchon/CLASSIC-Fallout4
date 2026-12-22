use classic_web_core::{SafeLinkTarget, classify_safe_link};
use tempfile::TempDir;

use super::*;

/// Verifies `classic_web_core::classify_safe_link` accepts canonical HTTPS and local `file:` URIs
/// while rejecting unsafe or malformed link schemes.
#[test]
fn classify_results_link_accepts_https_and_file_and_rejects_other_schemes() {
    assert_eq!(
        classify_safe_link("https://www.nexusmods.com/fallout4"),
        Ok(SafeLinkTarget::Https(
            "https://www.nexusmods.com/fallout4".to_string()
        ))
    );
    assert_eq!(
        classify_safe_link("  HTTPS://github.com/evildarkarchon/CLASSIC-Fallout4  "),
        Ok(SafeLinkTarget::Https(
            "https://github.com/evildarkarchon/CLASSIC-Fallout4".to_string()
        ))
    );

    #[cfg(windows)]
    {
        assert_eq!(
            classify_safe_link("file:///C:/Users/Test%20User/crash-AUTOSCAN.md"),
            Ok(SafeLinkTarget::File(PathBuf::from(
                r"C:\Users\Test User\crash-AUTOSCAN.md"
            )))
        );
        assert_eq!(
            classify_safe_link("FILE://localhost/D:/Fallout%204/Logs/crash.log"),
            Ok(SafeLinkTarget::File(PathBuf::from(
                r"D:\Fallout 4\Logs\crash.log"
            )))
        );
        assert_eq!(
            classify_safe_link("file://fileserver/share/report.md"),
            Ok(SafeLinkTarget::File(PathBuf::from(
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
            classify_safe_link(rejected).is_err(),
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
fn open_file_link_blocking_errors_when_target_and_parent_are_missing() {
    let missing = Path::new(r"Z:\__classic_nonexistent_dir__\__missing__\report.md");
    assert!(open_file_link_blocking(missing).is_err());
}
