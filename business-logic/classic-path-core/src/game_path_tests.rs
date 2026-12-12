use super::*;
use std::fs;
use tempfile::TempDir;

#[test]
fn test_game_path_finder_new() {
    let finder = GamePathFinder::new("Fallout4.exe", Some("f4se_loader.exe"), "Fallout4", false);

    assert_eq!(finder.game_exe(), "Fallout4.exe");
    assert_eq!(finder.xse_loader(), Some("f4se_loader.exe"));
    assert!(!finder.is_vr());
}

#[test]
fn test_game_path_finder_vr() {
    let finder = GamePathFinder::new("Fallout4VR.exe", None::<&str>, "Fallout4", true);

    assert_eq!(finder.game_exe(), "Fallout4VR.exe");
    assert_eq!(finder.xse_loader(), None);
    assert!(finder.is_vr());
}

#[test]
fn test_validate_game_path_success() {
    let temp_dir = TempDir::new().unwrap();
    let game_dir = temp_dir.path();

    // Create mock game files
    fs::write(game_dir.join("Fallout4.exe"), "mock exe").unwrap();
    fs::write(game_dir.join("f4se_loader.exe"), "mock loader").unwrap();

    let finder = GamePathFinder::new("Fallout4.exe", Some("f4se_loader.exe"), "Fallout4", false);

    let result = finder.validate_game_path(game_dir);
    assert!(result.is_ok());
}

#[test]
fn test_validate_game_path_missing_exe() {
    let temp_dir = TempDir::new().unwrap();
    let game_dir = temp_dir.path();

    let finder = GamePathFinder::new("Fallout4.exe", None::<&str>, "Fallout4", false);

    let result = finder.validate_game_path(game_dir);
    assert!(result.is_err());
    match result {
        Err(GamePathError::ValidationFailed(msg)) => {
            assert!(msg.contains("Fallout4.exe"));
        }
        _ => panic!("Expected ValidationFailed error"),
    }
}

#[test]
fn test_validate_game_path_missing_loader() {
    let temp_dir = TempDir::new().unwrap();
    let game_dir = temp_dir.path();

    // Create only the game exe, not the loader
    fs::write(game_dir.join("Fallout4.exe"), "mock exe").unwrap();

    let finder = GamePathFinder::new("Fallout4.exe", Some("f4se_loader.exe"), "Fallout4", false);

    let result = finder.validate_game_path(game_dir);
    assert!(result.is_err());
}

#[test]
fn test_find_game_path_cached() {
    let temp_dir = TempDir::new().unwrap();
    let game_dir = temp_dir.path();

    // Create mock game files
    fs::write(game_dir.join("Fallout4.exe"), "mock exe").unwrap();

    let finder = GamePathFinder::new("Fallout4.exe", None::<&str>, "Fallout4", false);

    let result = finder.find_game_path(Some(game_dir), None);
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), game_dir);
}

#[test]
fn test_find_game_path_invalid_cached() {
    let temp_dir = TempDir::new().unwrap();
    let invalid_dir = temp_dir.path().join("nonexistent");

    // Use a fake game name that won't be in registry
    let finder = GamePathFinder::new("FakeGame.exe", None::<&str>, "FakeGame123", false);

    let result = finder.find_game_path(Some(&invalid_dir), None);
    assert!(result.is_err());
}

#[test]
fn test_parse_xse_log_success() {
    let temp_dir = TempDir::new().unwrap();
    let log_path = temp_dir.path().join("f4se.log");

    // Create mock XSE log with plugin directory line
    let log_content = r#"
F4SE version = 0.6.23
plugin directory = C:\Games\Fallout4\Data\F4SE\Plugins\
checking plugin C:\Games\Fallout4\Data\F4SE\Plugins\example.dll
"#;
    fs::write(&log_path, log_content).unwrap();

    let result = parse_xse_log(&log_path);
    assert!(result.is_ok());

    let game_path = result.unwrap();
    assert_eq!(game_path, PathBuf::from("C:\\Games\\Fallout4"));
}

#[test]
fn test_parse_xse_log_with_quotes() {
    let temp_dir = TempDir::new().unwrap();
    let log_path = temp_dir.path().join("f4se.log");

    // Create mock XSE log with quoted path
    let log_content = r#"
plugin directory = "C:\Program Files\Fallout4\Data\F4SE\Plugins\"
"#;
    fs::write(&log_path, log_content).unwrap();

    let result = parse_xse_log(&log_path);
    assert!(result.is_ok());

    let game_path = result.unwrap();
    assert_eq!(game_path, PathBuf::from("C:\\Program Files\\Fallout4"));
}

#[test]
fn test_parse_xse_log_missing_line() {
    let temp_dir = TempDir::new().unwrap();
    let log_path = temp_dir.path().join("f4se.log");

    // Create log without plugin directory line
    let log_content = "F4SE version = 0.6.23\nloading plugins...\n";
    fs::write(&log_path, log_content).unwrap();

    let result = parse_xse_log(&log_path);
    assert!(result.is_err());
    match result {
        Err(GamePathError::XseLogParseError(_)) => {}
        _ => panic!("Expected XseLogParseError"),
    }
}

#[test]
fn test_parse_xse_log_not_found() {
    let nonexistent = PathBuf::from("nonexistent_log.txt");

    let result = parse_xse_log(&nonexistent);
    assert!(result.is_err());
    match result {
        Err(GamePathError::XseLogNotFound(path)) => {
            assert_eq!(path, nonexistent);
        }
        _ => panic!("Expected XseLogNotFound error"),
    }
}

#[test]
fn test_find_via_xse_log_integration() {
    let temp_dir = TempDir::new().unwrap();

    // Create game directory with exe
    let game_dir = temp_dir.path().join("Games").join("Fallout4");
    fs::create_dir_all(&game_dir).unwrap();
    fs::write(game_dir.join("Fallout4.exe"), "mock exe").unwrap();

    // Create XSE log pointing to this game
    let log_path = temp_dir.path().join("f4se.log");
    let plugin_path = game_dir.join("Data").join("F4SE").join("Plugins");
    let log_content = format!("plugin directory = {}\\", plugin_path.display());
    fs::write(&log_path, log_content).unwrap();

    let finder = GamePathFinder::new("Fallout4.exe", None::<&str>, "Fallout4", false);

    let result = finder.find_via_xse_log(&log_path);
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), game_dir);
}

#[test]
fn normalize_game_executable_path_returns_saved_exe_unchanged_without_game_root() {
    let missing = PathBuf::from("C:/Missing/Fallout4Custom.exe");
    assert_eq!(
        normalize_game_executable_path(Some(&missing), None, "Fallout4.exe"),
        Some(missing)
    );
    assert_eq!(
        normalize_game_executable_path(None, None, "Fallout4.exe"),
        None
    );
}

#[test]
fn normalize_game_executable_path_keeps_existing_file_directly_under_game_root() {
    let temp = TempDir::new().unwrap();
    let game_root = temp.path().join("Fallout4");
    fs::create_dir_all(&game_root).unwrap();
    let custom_exe = game_root.join("Fallout4Launcher.exe");
    fs::write(&custom_exe, b"exe").unwrap();

    assert_eq!(
        normalize_game_executable_path(Some(&custom_exe), Some(&game_root), "Fallout4.exe"),
        Some(custom_exe)
    );
}

#[test]
fn normalize_game_executable_path_rejects_directory_matching_exe_name() {
    let temp = TempDir::new().unwrap();
    let game_root = temp.path().join("Fallout4");
    let fake_exe_dir = game_root.join("Fallout4Custom.exe");
    fs::create_dir_all(&fake_exe_dir).unwrap();

    assert_eq!(
        normalize_game_executable_path(Some(&fake_exe_dir), Some(&game_root), "Fallout4.exe"),
        Some(game_root.join("Fallout4.exe"))
    );
}

#[test]
fn normalize_game_executable_path_replaces_missing_or_outside_exe_with_fallback() {
    let temp = TempDir::new().unwrap();
    let game_root = temp.path().join("Fallout4");
    let nested_dir = game_root.join("Data");
    let other_dir = temp.path().join("OtherGame");
    fs::create_dir_all(&nested_dir).unwrap();
    fs::create_dir_all(&other_dir).unwrap();

    let missing_exe = game_root.join("Fallout4Custom.exe");
    let nested_exe = nested_dir.join("Fallout4.exe");
    let outside_exe = other_dir.join("Fallout4.exe");
    fs::write(&nested_exe, b"nested").unwrap();
    fs::write(&outside_exe, b"outside").unwrap();

    let expected = Some(game_root.join("Fallout4VR.exe"));
    assert_eq!(
        normalize_game_executable_path(None, Some(&game_root), "Fallout4VR.exe"),
        expected
    );
    assert_eq!(
        normalize_game_executable_path(Some(&missing_exe), Some(&game_root), "Fallout4VR.exe"),
        expected
    );
    assert_eq!(
        normalize_game_executable_path(Some(&nested_exe), Some(&game_root), "Fallout4VR.exe"),
        expected
    );
    assert_eq!(
        normalize_game_executable_path(Some(&outside_exe), Some(&game_root), "Fallout4VR.exe"),
        expected
    );
}

#[test]
fn normalize_game_executable_path_matches_parent_via_canonical_and_lexical_normalization() {
    let temp = TempDir::new().unwrap();
    let game_root = temp.path().join("Fallout4");
    let sub_dir = game_root.join("Data");
    fs::create_dir_all(&sub_dir).unwrap();
    let custom_exe = game_root.join("Fallout4Custom.exe");
    fs::write(&custom_exe, b"exe").unwrap();

    // Parent path with `..` and `.` components resolves to the same directory via canonicalization.
    let dotted_root = game_root.join("Data").join("..").join(".");
    assert_eq!(
        normalize_game_executable_path(Some(&custom_exe), Some(&dotted_root), "Fallout4.exe"),
        Some(custom_exe.clone())
    );

    // Case-insensitive parent comparison (lexical fallback when case differs or path strings differ).
    let upper_root_str = game_root.to_string_lossy().to_uppercase();
    let upper_root = PathBuf::from(upper_root_str);
    assert_eq!(
        normalize_game_executable_path(Some(&custom_exe), Some(&upper_root), "Fallout4.exe"),
        Some(custom_exe)
    );
}
