use super::*;
use std::fs;
use tempfile::TempDir;

fn create_test_docs(temp_dir: &Path, game_name: &str) -> std::path::PathBuf {
    let docs_path = temp_dir.join("My Games").join(game_name);
    fs::create_dir_all(&docs_path).unwrap();
    docs_path
}

fn create_test_ini(docs_path: &Path, ini_name: &str, content: &str) {
    fs::write(docs_path.join(ini_name), content).unwrap();
}

#[test]
fn check_onedrive_detects_onedrive_case_insensitively_with_warning_state() {
    let normal = Path::new(r"C:\Users\Name\Documents\My Games\Fallout4");
    assert!(check_onedrive_in_path(normal).is_none());

    let onedrive = Path::new(r"C:\Users\Name\OneDrive\Documents\My Games\Fallout4");
    let warning = check_onedrive_in_path(onedrive).expect("OneDrive path should warn");
    assert_eq!(warning.state, DocumentsCheckState::Warning);
    assert!(warning.message.contains("OneDrive"));
}

#[test]
fn check_documents_folder_passes_when_all_inis_valid_and_archive_enabled() {
    let temp_dir = TempDir::new().unwrap();
    let docs_path = create_test_docs(temp_dir.path(), "Fallout4");
    create_test_ini(&docs_path, "Fallout4.ini", "[General]\nkey=value\n");
    create_test_ini(
        &docs_path,
        "Fallout4Custom.ini",
        "[Archive]\nbInvalidateOlderFiles=1\n",
    );
    create_test_ini(&docs_path, "Fallout4Prefs.ini", "[Display]\niSize W=1920\n");

    let results = check_documents_folder("Fallout4", &docs_path);
    assert_eq!(results.len(), 3);
    assert!(
        results
            .iter()
            .all(|result| result.state == DocumentsCheckState::Passed)
    );
    assert!(results[1].message.contains("enabled"));
}

#[test]
fn check_documents_folder_flags_corrupted_missing_and_missing_archive() {
    let temp_dir = TempDir::new().unwrap();
    let docs_path = create_test_docs(temp_dir.path(), "Fallout4");
    create_test_ini(&docs_path, "Fallout4.ini", "[General\nkey=value\n");
    create_test_ini(&docs_path, "Fallout4Custom.ini", "[General]\nkey=value\n");
    // Fallout4Prefs.ini intentionally missing

    let results = check_documents_folder("Fallout4", &docs_path);
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].state, DocumentsCheckState::Failed);
    assert!(results[0].message.contains("corrupted"));
    assert_eq!(results[1].state, DocumentsCheckState::Failed);
    assert!(results[1].message.contains("Archive Invalidation"));
    assert_eq!(results[2].state, DocumentsCheckState::Failed);
    assert!(results[2].message.contains("missing"));
}
