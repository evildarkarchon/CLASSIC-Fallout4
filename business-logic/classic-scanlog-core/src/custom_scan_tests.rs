use super::*;
use classic_shared_core::path_core::is_restricted_system_path;
use std::fs;
use std::path::PathBuf;

#[test]
fn validate_custom_scan_folder_reports_each_typed_rejection_and_accepts_safe_folder() {
    // Anchor under current_dir so Windows %TEMP% (under AppData) does not trip RestrictedPath
    // on the happy-path folder.
    let sandbox = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let installation_root = sandbox.path().join("CLASSIC");
    let crash_logs = installation_root.join("Crash Logs");
    let nested_crash_logs = crash_logs.join("nested");
    let simplified_logs = installation_root.join("Simplified Logs");
    let nested_simplified = simplified_logs.join("child");
    let safe_dir = sandbox.path().join("safe").join("custom-logs");
    let restricted_dir = sandbox.path().join("Program Files").join("Mods");
    let regular_file = sandbox.path().join("not-a-dir.txt");

    fs::create_dir_all(&nested_crash_logs).unwrap();
    fs::create_dir_all(&nested_simplified).unwrap();
    fs::create_dir_all(&safe_dir).unwrap();
    fs::create_dir_all(&restricted_dir).unwrap();
    fs::write(&regular_file, "file").unwrap();

    // NotAbsolute
    assert_eq!(
        validate_custom_scan_folder(&installation_root, Path::new("relative/logs")),
        Err(CustomScanFolderError::NotAbsolute)
    );

    // NotFound
    assert_eq!(
        validate_custom_scan_folder(&installation_root, &sandbox.path().join("missing-folder")),
        Err(CustomScanFolderError::NotFound)
    );

    // NotADirectory
    assert_eq!(
        validate_custom_scan_folder(&installation_root, &regular_file),
        Err(CustomScanFolderError::NotADirectory)
    );

    // InsideCrashLogs (root, nested, and forward-slash spelling)
    assert_eq!(
        validate_custom_scan_folder(&installation_root, &crash_logs),
        Err(CustomScanFolderError::InsideCrashLogs)
    );
    assert_eq!(
        validate_custom_scan_folder(&installation_root, &nested_crash_logs),
        Err(CustomScanFolderError::InsideCrashLogs)
    );
    let forward_slash_nested =
        PathBuf::from(nested_crash_logs.to_string_lossy().replace('\\', "/"));
    assert_eq!(
        validate_custom_scan_folder(&installation_root, &forward_slash_nested),
        Err(CustomScanFolderError::InsideCrashLogs)
    );

    // InsideSimplifiedLogs (root and nested)
    assert_eq!(
        validate_custom_scan_folder(&installation_root, &simplified_logs),
        Err(CustomScanFolderError::InsideSimplifiedLogs)
    );
    assert_eq!(
        validate_custom_scan_folder(&installation_root, &nested_simplified),
        Err(CustomScanFolderError::InsideSimplifiedLogs)
    );

    // RestrictedPath
    assert_eq!(
        validate_custom_scan_folder(&installation_root, &restricted_dir),
        Err(CustomScanFolderError::RestrictedPath)
    );

    // Valid unrestricted folder outside Crash Logs and Simplified Logs
    if !is_restricted_system_path(&safe_dir) {
        assert_eq!(
            validate_custom_scan_folder(&installation_root, &safe_dir),
            Ok(())
        );
    }
}
