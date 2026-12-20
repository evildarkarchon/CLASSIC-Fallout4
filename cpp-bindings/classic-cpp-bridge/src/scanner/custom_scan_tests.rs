use super::*;
use classic_shared_core::path_core::is_restricted_system_path;
use std::fs;

#[test]
fn validate_custom_scan_folder_projects_all_rejections_and_happy_path() {
    let sandbox = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let installation_root = sandbox.path().join("CLASSIC");
    let crash_logs = installation_root.join("Crash Logs");
    let simplified_logs = installation_root.join("Simplified Logs");
    let safe_dir = sandbox.path().join("safe").join("logs");
    let restricted_dir = sandbox.path().join("Program Files").join("Mods");
    let regular_file = sandbox.path().join("file.txt");

    fs::create_dir_all(&crash_logs).unwrap();
    fs::create_dir_all(&simplified_logs).unwrap();
    fs::create_dir_all(&safe_dir).unwrap();
    fs::create_dir_all(&restricted_dir).unwrap();
    fs::write(&regular_file, "x").unwrap();

    let root = installation_root.to_string_lossy();

    let rel = validate_custom_scan_folder(&root, "relative/logs");
    assert!(!rel.is_valid);
    assert!(rel.error_message.contains("absolute"));

    let missing =
        validate_custom_scan_folder(&root, &sandbox.path().join("missing").to_string_lossy());
    assert!(!missing.is_valid);
    assert!(missing.error_message.contains("does not exist"));

    let file = validate_custom_scan_folder(&root, &regular_file.to_string_lossy());
    assert!(!file.is_valid);
    assert!(file.error_message.contains("not a directory"));

    let crash = validate_custom_scan_folder(&root, &crash_logs.to_string_lossy());
    assert!(!crash.is_valid);
    assert!(crash.error_message.contains("Crash Logs"));

    let simplified = validate_custom_scan_folder(&root, &simplified_logs.to_string_lossy());
    assert!(!simplified.is_valid);
    assert!(simplified.error_message.contains("Simplified Logs"));

    let restricted = validate_custom_scan_folder(&root, &restricted_dir.to_string_lossy());
    assert!(!restricted.is_valid);
    assert!(restricted.error_message.contains("restricted"));

    if !is_restricted_system_path(&safe_dir) {
        let ok = validate_custom_scan_folder(&root, &safe_dir.to_string_lossy());
        assert!(ok.is_valid);
        assert!(ok.error_message.is_empty());
    }
}
