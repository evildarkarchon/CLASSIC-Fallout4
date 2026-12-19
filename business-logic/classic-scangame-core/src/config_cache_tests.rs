use super::*;
use tempfile::TempDir;

#[test]
fn new_errors_when_game_root_is_missing_or_not_a_directory() {
    let temp = TempDir::new().unwrap();
    let missing = temp.path().join("does-not-exist");
    let err = ConfigFileCache::new(&missing)
        .err()
        .expect("missing root should fail");
    assert!(matches!(err, FcxConfigError::GameRootNotFound(path) if path == missing));

    let file_path = temp.path().join("not-a-dir.txt");
    std::fs::write(&file_path, "plain file").unwrap();
    let err = ConfigFileCache::new(&file_path)
        .err()
        .expect("file root should fail");
    assert!(matches!(err, FcxConfigError::GameRootAccess { path, .. } if path == file_path));
}

#[test]
fn get_str_preserves_inline_semicolon_values_and_decodes_latin1() {
    let temp = TempDir::new().unwrap();
    let ini_path = temp.path().join("ESPExplorer.ini");
    std::fs::write(&ini_path, "[General]\nHotKey = ; F10\n").unwrap();

    // Non-UTF-8 (Windows-1252) INI file.
    let latin_path = temp.path().join("f4ee.ini");
    let mut bytes = b"[CharGen]\nbUnlockHeadParts=0\n; caf".to_vec();
    bytes.push(0xE9);
    bytes.push(b'\n');
    std::fs::write(&latin_path, bytes).unwrap();

    let mut cache = ConfigFileCache::new(temp.path()).unwrap();
    assert!(cache.contains("espexplorer.ini"));
    assert_eq!(
        cache
            .get_str("espexplorer.ini", "General", "HotKey")
            .unwrap()
            .as_deref(),
        Some("; F10")
    );
    assert_eq!(
        cache
            .get_str("f4ee.ini", "CharGen", "bUnlockHeadParts")
            .unwrap()
            .as_deref(),
        Some("0")
    );
    assert_eq!(
        cache.get_str("missing.ini", "General", "HotKey").unwrap(),
        None
    );
}

#[test]
fn get_str_propagates_read_error_instead_of_swallowing_it() {
    let temp = TempDir::new().unwrap();
    let ini_path = temp.path().join("f4ee.ini");
    std::fs::write(&ini_path, "[CharGen]\nbUnlockHeadParts=0\n").unwrap();

    let mut cache = ConfigFileCache::new(temp.path()).unwrap();
    // Remove the file after discovery so lazy read fails with NotFound.
    std::fs::remove_file(&ini_path).unwrap();

    let err = cache
        .get_str("f4ee.ini", "CharGen", "bUnlockHeadParts")
        .unwrap_err();
    assert!(matches!(err, FcxConfigError::ReadFile { path, .. } if path == ini_path));
}

#[test]
fn get_str_propagates_parse_error_instead_of_swallowing_it() {
    let temp = TempDir::new().unwrap();
    let ini_path = temp.path().join("f4ee.ini");
    // Unclosed section header triggers configparser parse failure.
    std::fs::write(&ini_path, "[CharGen\nbUnlockHeadParts=0\n").unwrap();

    let mut cache = ConfigFileCache::new(temp.path()).unwrap();
    let err = cache
        .get_str("f4ee.ini", "CharGen", "bUnlockHeadParts")
        .unwrap_err();
    assert!(matches!(err, FcxConfigError::ParseIni { path, .. } if path == ini_path));
}
