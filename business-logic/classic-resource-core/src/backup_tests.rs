// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::*;
use tempfile::tempdir;

#[test]
fn test_backup_type_display_names() {
    assert_eq!(BackupType::XSE.display_name(), "XSE (F4SE/SKSE)");
    assert_eq!(BackupType::ReShade.display_name(), "ReShade");
    assert_eq!(BackupType::Vulkan.display_name(), "Vulkan");
    assert_eq!(BackupType::ENB.display_name(), "ENB");
}

#[test]
fn test_backup_type_patterns() {
    let xse_patterns = BackupType::XSE.file_patterns();
    assert!(xse_patterns.contains(&"f4se_*.dll"));

    let reshade_patterns = BackupType::ReShade.file_patterns();
    assert!(reshade_patterns.contains(&"dxgi.dll"));
}

#[test]
fn test_pattern_matching() {
    assert!(BackupManager::matches_pattern(
        "f4se_1_10_163.dll",
        "f4se_*.dll"
    ));
    assert!(BackupManager::matches_pattern("dxgi.dll", "dxgi.dll"));
    assert!(!BackupManager::matches_pattern("other.dll", "f4se_*.dll"));
}

#[tokio::test]
async fn test_backup_manager_creation() {
    let temp_dir = tempdir().unwrap();
    let game_root = temp_dir.path().to_path_buf();

    let manager = BackupManager::new(game_root.clone(), None);
    assert_eq!(manager.game_root, game_root);
    assert_eq!(manager.backup_base, game_root.join("CLASSIC_Backups"));
}

#[tokio::test]
async fn test_backup_exists_empty() {
    let temp_dir = tempdir().unwrap();
    let game_root = temp_dir.path().to_path_buf();

    let manager = BackupManager::new(game_root, None);
    let exists = manager.backup_exists(BackupType::XSE).await.unwrap();
    assert!(!exists);
}

#[tokio::test]
async fn test_create_and_restore_backup() {
    let temp_dir = tempdir().unwrap();
    let game_root = temp_dir.path().to_path_buf();

    // Create test files
    let test_file = game_root.join("f4se_1_10_163.dll");
    fs::write(&test_file, b"test content").await.unwrap();

    let manager = BackupManager::new(game_root.clone(), None);

    // Create backup
    let backup_info = manager.create_backup(BackupType::XSE).await.unwrap();
    assert!(backup_info.exists);
    assert_eq!(backup_info.file_count, 1);

    // Delete original file
    fs::remove_file(&test_file).await.unwrap();
    assert!(!test_file.exists());

    // Restore backup
    let restored_count = manager.restore_backup(BackupType::XSE).await.unwrap();
    assert_eq!(restored_count, 1);
    assert!(test_file.exists());

    // Verify content
    let content = fs::read(&test_file).await.unwrap();
    assert_eq!(content, b"test content");
}

#[tokio::test]
async fn test_remove_backup() {
    let temp_dir = tempdir().unwrap();
    let game_root = temp_dir.path().to_path_buf();

    // Create test file
    let test_file = game_root.join("f4se_1_10_163.dll");
    fs::write(&test_file, b"test").await.unwrap();

    let manager = BackupManager::new(game_root, None);

    // Create backup
    manager.create_backup(BackupType::XSE).await.unwrap();
    assert!(manager.backup_exists(BackupType::XSE).await.unwrap());

    // Remove backup
    manager.remove_backup(BackupType::XSE).await.unwrap();
    assert!(!manager.backup_exists(BackupType::XSE).await.unwrap());
}

#[test]
fn test_default_backup_dir_and_backup_base_accessor() {
    let temp_dir = tempdir().unwrap();
    let game_root = temp_dir.path().join("Fallout4");
    let expected_default = game_root.join("CLASSIC_Backups");

    assert_eq!(
        BackupManager::default_backup_dir(&game_root),
        expected_default
    );

    let default_mgr = BackupManager::new(game_root.clone(), None);
    assert_eq!(default_mgr.backup_base(), expected_default.as_path());

    let custom_base = temp_dir.path().join("CustomBackups");
    let custom_mgr = BackupManager::new(game_root, Some(custom_base.clone()));
    assert_eq!(custom_mgr.backup_base(), custom_base.as_path());
}

#[test]
fn test_resolve_open_backups_dir_uses_game_backups_when_game_root_is_valid() {
    let temp = tempdir().unwrap();
    let game_root = temp.path().join("Fallout4");
    let install_root = temp.path().join("CLASSIC");
    std::fs::create_dir_all(&game_root).unwrap();
    std::fs::create_dir_all(install_root.join("CLASSIC Backup")).unwrap();

    let resolved = resolve_open_backups_dir(Some(&game_root), Some(&install_root))
        .expect("valid game_root should resolve to CLASSIC_Backups");

    assert_eq!(
        resolved,
        OpenBackupsDir::GameBackups(game_root.join("CLASSIC_Backups"))
    );
    assert_eq!(resolved.path(), game_root.join("CLASSIC_Backups").as_path());
    assert!(resolved.should_create_if_missing());
    // Resolution itself is read-only and does not create the folder on disk.
    assert!(!game_root.join("CLASSIC_Backups").exists());
}

#[test]
fn test_resolve_open_backups_dir_falls_back_to_existing_installation_backup_when_game_root_missing()
{
    let temp = tempdir().unwrap();
    let missing_game_root = temp.path().join("MissingGame");
    let install_root = temp.path().join("CLASSIC");
    let install_backup = install_root.join("CLASSIC Backup");
    std::fs::create_dir_all(&install_backup).unwrap();

    for game_root in [None, Some(missing_game_root.as_path()), Some(Path::new(""))] {
        let resolved = resolve_open_backups_dir(game_root, Some(&install_root))
            .expect("existing <Installation Root>/CLASSIC Backup should be returned");
        assert_eq!(
            resolved,
            OpenBackupsDir::InstallationBackups(install_backup.clone())
        );
        assert_eq!(resolved.path(), install_backup.as_path());
        assert!(!resolved.should_create_if_missing());
    }
    assert!(!install_root.join("CLASSIC_Backups").exists());
}

#[test]
fn test_resolve_open_backups_dir_returns_none_when_game_root_unset_and_install_backup_absent() {
    let temp = tempdir().unwrap();
    let install_root = temp.path().join("CLASSIC");
    let missing_game_root = temp.path().join("MissingGame");
    let file_game_root = temp.path().join("not_a_dir.txt");
    std::fs::create_dir_all(&install_root).unwrap();
    std::fs::write(&file_game_root, b"not a directory").unwrap();

    assert_eq!(resolve_open_backups_dir(None, Some(&install_root)), None);
    assert_eq!(
        resolve_open_backups_dir(Some(&missing_game_root), Some(&install_root)),
        None
    );
    assert_eq!(
        resolve_open_backups_dir(Some(&file_game_root), Some(&install_root)),
        None
    );
    assert_eq!(resolve_open_backups_dir(None, None), None);
    assert!(!install_root.join("CLASSIC_Backups").exists());
    assert!(!install_root.join("CLASSIC Backup").exists());
}
