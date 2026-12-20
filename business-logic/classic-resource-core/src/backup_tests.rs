// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::*;
use tempfile::tempdir;

#[test]
fn test_backup_type_metadata_and_parsing() {
    assert_eq!(BackupType::ALL.len(), 4);
    assert_eq!(BackupType::all(), BackupType::ALL);
    assert_eq!(BackupType::XSE.display_name(), "Script Extender (XSE)");
    assert_eq!(BackupType::ReShade.display_name(), "ReShade");
    assert_eq!(BackupType::Vulkan.display_name(), "Vulkan");
    assert_eq!(BackupType::ENB.display_name(), "ENB");

    for (index, bt) in BackupType::ALL.into_iter().enumerate() {
        assert_eq!(bt.index(), index);
    }

    assert_eq!("xse".parse::<BackupType>().unwrap(), BackupType::XSE);
    assert_eq!("XSE".parse::<BackupType>().unwrap(), BackupType::XSE);
    assert_eq!(
        "ReShade".parse::<BackupType>().unwrap(),
        BackupType::ReShade
    );
    assert_eq!("vulkan".parse::<BackupType>().unwrap(), BackupType::Vulkan);
    assert_eq!("ENB".parse::<BackupType>().unwrap(), BackupType::ENB);
    assert!(matches!(
        "unknown".parse::<BackupType>(),
        Err(BackupError::UnknownBackupType(_))
    ));
}

#[test]
fn test_case_insensitive_pattern_matching() {
    assert!(matches_pattern_ci("f4se_1_10_163.dll", "f4se*.dll"));
    assert!(matches_pattern_ci("F4SEVR_1_2_72.DLL", "f4se*.dll"));
    assert!(matches_pattern_ci("f4se_loader.exe", "f4se*_loader.exe"));
    assert!(matches_pattern_ci("F4SEVR_Loader.exe", "f4se*_loader.exe"));
    assert!(matches_pattern_ci("skse64_1_6_1170.dll", "skse*.dll"));
    assert!(matches_pattern_ci("skse64_loader.exe", "skse*_loader.exe"));
    assert!(matches_pattern_ci("sksevr_loader.exe", "skse*_loader.exe"));
    assert!(matches_pattern_ci("sfse_1_11_36.dll", "sfse*.dll"));
    assert!(matches_pattern_ci("sfse_loader.exe", "sfse*_loader.exe"));
    assert!(matches_pattern_ci("xse_custom.exe", "xse_*.exe"));
    assert!(matches_pattern_ci("reshade.ini", "ReShade*.ini"));
    assert!(matches_pattern_ci("ReShadePreset.INI", "ReShade*.ini"));
    assert!(matches_pattern_ci("vklayer_test.dll", "VkLayer_*.dll"));
    assert!(matches_pattern_ci("ENBSeries", "enbseries"));
    assert!(!matches_pattern_ci("other.dll", "f4se*.dll"));
    assert!(!matches_pattern_ci("f4se_readme.txt", "f4se*.dll"));
}

#[tokio::test]
async fn test_rejects_unset_missing_or_file_game_root() {
    let temp = tempdir().unwrap();
    let missing = temp.path().join("does_not_exist");
    let not_a_dir = temp.path().join("file.txt");
    std::fs::write(&not_a_dir, b"file").unwrap();

    for invalid in [Path::new(""), Path::new("   "), &missing, &not_a_dir] {
        assert!(matches!(
            validate_game_root(invalid),
            Err(BackupError::InvalidGameRoot(_))
        ));
        assert!(matches!(
            inspect_backup(invalid, BackupType::XSE).await,
            Err(BackupError::InvalidGameRoot(_))
        ));
        assert!(matches!(
            inspect_all_backups(invalid).await,
            Err(BackupError::InvalidGameRoot(_))
        ));
        assert!(matches!(
            create_backup(invalid, BackupType::XSE).await,
            Err(BackupError::InvalidGameRoot(_))
        ));
        assert!(matches!(
            restore_backup(invalid, BackupType::XSE).await,
            Err(BackupError::InvalidGameRoot(_))
        ));
        assert!(matches!(
            remove_backup(invalid, BackupType::XSE).await,
            Err(BackupError::InvalidGameRoot(_))
        ));
    }

    // Never creates CLASSIC_Backups anywhere when game_root is invalid.
    assert!(!missing.exists());
    assert!(!temp.path().join(GAME_BACKUPS_DIR_NAME).exists());
}

#[tokio::test]
async fn test_xse_matches_loaders_and_all_supported_extender_dlls_case_insensitively() {
    let temp = tempdir().unwrap();
    let game_root = temp.path();

    let expected_files = [
        "f4se_1_10_163.dll",
        "f4se_loader.exe",
        "F4SEVR_Loader.EXE",
        "skse64_1_6_1170.dll",
        "skse64_loader.exe",
        "sfse_1_11_36.dll",
        "sfse_loader.exe",
        "xse_helper.dll",
        "xse_launcher.exe",
    ];
    for name in expected_files {
        fs::write(game_root.join(name), name.as_bytes())
            .await
            .unwrap();
    }
    // Unrelated files and a directory masquerading as a DLL name must be ignored.
    fs::write(game_root.join("Fallout4.exe"), b"game")
        .await
        .unwrap();
    fs::create_dir(game_root.join("f4se_not_a_file.dll"))
        .await
        .unwrap();

    let info = create_backup(game_root, BackupType::XSE).await.unwrap();
    assert!(info.exists);
    assert_eq!(info.file_count, expected_files.len());
    assert_eq!(
        info.backup_dir,
        game_root.join(GAME_BACKUPS_DIR_NAME).join("XSE_Backup")
    );

    for name in expected_files {
        assert_eq!(
            fs::read(info.backup_dir.join(name)).await.unwrap(),
            name.as_bytes()
        );
    }
    assert!(!info.backup_dir.join("Fallout4.exe").exists());
    assert!(!info.backup_dir.join("f4se_not_a_file.dll").exists());
}

#[tokio::test]
async fn test_stage_then_swap_preserves_previous_backup_when_no_files_match() {
    let temp = tempdir().unwrap();
    let game_root = temp.path();

    let f4se_dll = game_root.join("f4se_1_10_163.dll");
    fs::write(&f4se_dll, b"original-good-backup").await.unwrap();

    let first = create_backup(game_root, BackupType::XSE).await.unwrap();
    assert!(first.exists);
    assert_eq!(first.file_count, 1);

    // Delete source file from game_root, then attempt another create_backup.
    fs::remove_file(&f4se_dll).await.unwrap();
    let err = create_backup(game_root, BackupType::XSE).await.unwrap_err();
    assert!(matches!(err, BackupError::NotFound(_)));

    // The previous backup MUST still be intact and restorable!
    let inspected = inspect_backup(game_root, BackupType::XSE).await.unwrap();
    assert!(inspected.exists);
    assert_eq!(inspected.file_count, 1);

    let restored = restore_backup(game_root, BackupType::XSE).await.unwrap();
    assert_eq!(restored, 1);
    assert_eq!(fs::read(&f4se_dll).await.unwrap(), b"original-good-backup");
}

#[tokio::test]
async fn test_create_backup_does_not_create_classic_backups_dir_when_nothing_matches() {
    let temp = tempdir().unwrap();
    let game_root = temp.path();

    let err = create_backup(game_root, BackupType::Vulkan)
        .await
        .unwrap_err();
    assert!(matches!(err, BackupError::NotFound(_)));
    assert!(!game_root.join(GAME_BACKUPS_DIR_NAME).exists());
}

#[tokio::test]
async fn test_enb_recursive_directory_backup_and_merge_restore() {
    let temp = tempdir().unwrap();
    let game_root = temp.path();

    fs::write(game_root.join("d3d11.dll"), b"enb-d3d11")
        .await
        .unwrap();
    fs::write(game_root.join("enbseries.ini"), b"[GLOBAL]\nUseEffect=true")
        .await
        .unwrap();
    let enb_dir = game_root.join("enbseries");
    let nested_dir = enb_dir.join("shaders");
    fs::create_dir_all(&nested_dir).await.unwrap();
    fs::write(enb_dir.join("enbeffect.fx"), b"fx-v1")
        .await
        .unwrap();
    fs::write(nested_dir.join("bloom.fxh"), b"bloom-v1")
        .await
        .unwrap();

    // Create ENB backup: 2 top-level files + 2 files inside enbseries/ = 4 files.
    let info = create_backup(game_root, BackupType::ENB).await.unwrap();
    assert!(info.exists);
    assert_eq!(info.file_count, 4);
    assert!(info.backup_dir.join("enbseries/enbeffect.fx").is_file());
    assert!(
        info.backup_dir
            .join("enbseries/shaders/bloom.fxh")
            .is_file()
    );

    // Mutate backed-up files and add an extra user file inside enbseries/.
    fs::write(game_root.join("d3d11.dll"), b"corrupted")
        .await
        .unwrap();
    fs::write(enb_dir.join("enbeffect.fx"), b"fx-corrupted")
        .await
        .unwrap();
    fs::remove_file(nested_dir.join("bloom.fxh")).await.unwrap();
    fs::write(enb_dir.join("user_custom.fx"), b"keep-me")
        .await
        .unwrap();

    // Restore merges/overwrites backed-up files while preserving user_custom.fx.
    let restored = restore_backup(game_root, BackupType::ENB).await.unwrap();
    assert_eq!(restored, 4);
    assert_eq!(
        fs::read(game_root.join("d3d11.dll")).await.unwrap(),
        b"enb-d3d11"
    );
    assert_eq!(
        fs::read(enb_dir.join("enbeffect.fx")).await.unwrap(),
        b"fx-v1"
    );
    assert_eq!(
        fs::read(nested_dir.join("bloom.fxh")).await.unwrap(),
        b"bloom-v1"
    );
    assert_eq!(
        fs::read(enb_dir.join("user_custom.fx")).await.unwrap(),
        b"keep-me"
    );
}

#[tokio::test]
async fn test_empty_backup_dir_is_reported_nonexistent_and_cannot_restore_but_can_be_removed() {
    let temp = tempdir().unwrap();
    let game_root = temp.path();

    let empty_dir = default_backup_dir(game_root).join(BackupType::ReShade.backup_dir_name());
    fs::create_dir_all(&empty_dir).await.unwrap();

    let info = inspect_backup(game_root, BackupType::ReShade)
        .await
        .unwrap();
    assert!(!info.exists);
    assert_eq!(info.file_count, 0);
    assert!(info.created_at.is_none());

    assert!(matches!(
        restore_backup(game_root, BackupType::ReShade).await,
        Err(BackupError::NotFound(_))
    ));

    remove_backup(game_root, BackupType::ReShade).await.unwrap();
    assert!(!empty_dir.exists());
    // Removing again is idempotent.
    remove_backup(game_root, BackupType::ReShade).await.unwrap();
}

#[tokio::test]
async fn test_inspect_all_and_execute_backup_operation_round_trip() {
    let temp = tempdir().unwrap();
    let game_root = temp.path();
    let dll = game_root.join("f4se_1_10_163.dll");
    fs::write(&dll, b"payload").await.unwrap();

    let initial = inspect_all_backups(game_root).await.unwrap();
    assert!(initial.iter().all(|s| !s.exists && s.query_error.is_none()));

    let created =
        execute_backup_operation(game_root, BackupType::XSE, BackupOperation::Create).await;
    assert_eq!(
        created.result,
        Ok("Script Extender (XSE) backup created (1 file).".to_string())
    );
    assert!(created.refreshed_snapshots[BackupType::XSE.index()].exists);
    assert_eq!(
        created.refreshed_snapshots[BackupType::XSE.index()].file_count,
        1
    );
    assert!(
        created.refreshed_snapshots[BackupType::XSE.index()]
            .last_snapshot
            .is_some()
    );

    fs::write(&dll, b"mutated").await.unwrap();
    let restored =
        execute_backup_operation(game_root, BackupType::XSE, BackupOperation::Restore).await;
    assert_eq!(
        restored.result,
        Ok("Script Extender (XSE) backup restored (1 file).".to_string())
    );
    assert_eq!(fs::read(&dll).await.unwrap(), b"payload");

    let removed =
        execute_backup_operation(game_root, BackupType::XSE, BackupOperation::Remove).await;
    assert_eq!(
        removed.result,
        Ok("Script Extender (XSE) backup removed.".to_string())
    );
    assert!(!removed.refreshed_snapshots[BackupType::XSE.index()].exists);
    assert_eq!(
        removed.refreshed_snapshots[BackupType::XSE.index()].file_count,
        0
    );
}

#[test]
fn test_default_backup_dir_and_prepare_open_backups_dir() {
    let temp = tempdir().unwrap();
    let game_root = temp.path().join("Fallout4");
    let install_root = temp.path().join("CLASSIC");
    std::fs::create_dir_all(&game_root).unwrap();
    std::fs::create_dir_all(install_root.join("CLASSIC Backup")).unwrap();

    let expected = game_root.join("CLASSIC_Backups");
    assert_eq!(default_backup_dir(&game_root), expected);

    // Read-only resolution does not create CLASSIC_Backups.
    let resolved = resolve_open_backups_dir(Some(&game_root), Some(&install_root))
        .expect("valid game_root should resolve to CLASSIC_Backups");
    assert_eq!(resolved, OpenBackupsDir::GameBackups(expected.clone()));
    assert!(resolved.should_create_if_missing());
    assert!(!expected.exists());

    // prepare_open_backups_dir creates CLASSIC_Backups on demand.
    let prepared = prepare_open_backups_dir(Some(&game_root), Some(&install_root))
        .unwrap()
        .expect("valid game_root should prepare CLASSIC_Backups");
    assert_eq!(prepared, OpenBackupsDir::GameBackups(expected.clone()));
    assert!(expected.is_dir());
}

#[test]
fn test_open_backups_dir_falls_back_to_existing_installation_backup_when_game_root_missing() {
    let temp = tempdir().unwrap();
    let missing_game_root = temp.path().join("MissingGame");
    let install_root = temp.path().join("CLASSIC");
    let install_backup = install_root.join("CLASSIC Backup");
    std::fs::create_dir_all(&install_backup).unwrap();

    for game_root in [
        None,
        Some(missing_game_root.as_path()),
        Some(Path::new("")),
        Some(Path::new("   ")),
    ] {
        let prepared = prepare_open_backups_dir(game_root, Some(&install_root))
            .unwrap()
            .expect("existing <Installation Root>/CLASSIC Backup should be returned");
        assert_eq!(
            prepared,
            OpenBackupsDir::InstallationBackups(install_backup.clone())
        );
        assert_eq!(prepared.path(), install_backup.as_path());
        assert!(!prepared.should_create_if_missing());
    }
    assert!(!install_root.join("CLASSIC_Backups").exists());
}

#[test]
fn test_open_backups_dir_returns_none_when_game_root_unset_and_install_backup_absent() {
    let temp = tempdir().unwrap();
    let install_root = temp.path().join("CLASSIC");
    let missing_game_root = temp.path().join("MissingGame");
    let file_game_root = temp.path().join("not_a_dir.txt");
    std::fs::create_dir_all(&install_root).unwrap();
    std::fs::write(&file_game_root, b"not a directory").unwrap();

    assert_eq!(
        prepare_open_backups_dir(None, Some(&install_root)).unwrap(),
        None
    );
    assert_eq!(
        prepare_open_backups_dir(Some(&missing_game_root), Some(&install_root)).unwrap(),
        None
    );
    assert_eq!(
        prepare_open_backups_dir(Some(&file_game_root), Some(&install_root)).unwrap(),
        None
    );
    assert_eq!(prepare_open_backups_dir(None, None).unwrap(), None);
    assert!(!install_root.join("CLASSIC_Backups").exists());
    assert!(!install_root.join("CLASSIC Backup").exists());
}
