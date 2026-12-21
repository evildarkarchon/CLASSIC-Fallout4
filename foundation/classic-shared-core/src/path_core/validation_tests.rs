use super::*;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

#[test]
fn test_validate_is_directory() {
    let temp_dir = TempDir::new().unwrap();
    let temp_path = temp_dir.path();

    // Directory should validate
    assert!(validate_is_directory(temp_path).is_ok());

    // File should fail
    let file_path = temp_path.join("test.txt");
    fs::write(&file_path, "test").unwrap();
    let result = validate_is_directory(&file_path);
    assert!(result.is_err());
    match result {
        Err(PathError::NotADirectory(p)) => assert_eq!(p, file_path),
        other => panic!("Expected NotADirectory error, got {other:?}"),
    }
}

/// A missing path is reported as `NotFound` before the directory check runs, so
/// directory validation never claims a missing path has the wrong kind.
#[test]
fn test_validate_is_directory_reports_missing_path_as_not_found() {
    let missing = PathBuf::from("nonexistent_kind_check_12345");

    match validate_is_directory(&missing) {
        Err(PathError::NotFound(p)) => assert_eq!(p, missing),
        other => panic!("Expected NotFound error, got {other:?}"),
    }
}

// ====================================================================
// Error contract — variants and messages are part of the public surface
// ====================================================================

#[test]
fn test_path_error_messages_are_stable() {
    let path = PathBuf::from("some/where");

    assert_eq!(
        PathError::NotFound(path.clone()).to_string(),
        format!("Path does not exist: {}", path.display())
    );
    assert_eq!(
        PathError::NotADirectory(path.clone()).to_string(),
        format!("Path is not a directory: {}", path.display())
    );
    assert_eq!(
        PathError::InvalidPath("bad".into()).to_string(),
        "Invalid path: bad"
    );
    let io = PathError::IoError {
        path: path.clone(),
        source: std::io::Error::new(std::io::ErrorKind::NotFound, "gone"),
    };
    assert_eq!(
        io.to_string(),
        format!("I/O error for path {}: gone", path.display())
    );
}

#[test]
fn test_is_restricted_system_path() {
    assert!(is_restricted_system_path(Path::new(r"C:\Windows")));
    assert!(is_restricted_system_path(Path::new(r"C:\Program Files")));
    assert!(is_restricted_system_path(Path::new(
        r"C:\Program Files (x86)\Game"
    )));
    assert!(is_restricted_system_path(Path::new(
        r"C:\Users\Name\AppData\Local"
    )));
    assert!(is_restricted_system_path(Path::new(r"C:\")));
    assert!(is_restricted_system_path(Path::new("/")));

    assert!(!is_restricted_system_path(Path::new(
        r"C:\Users\Name\Downloads\Mods"
    )));
    assert!(!is_restricted_system_path(Path::new(
        "/home/user/downloads"
    )));
}
