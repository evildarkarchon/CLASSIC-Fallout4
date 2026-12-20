use super::*;

#[test]
fn test_parse_backup_type() {
    assert!(parse_backup_type("xse").is_ok());
    assert!(parse_backup_type("reshade").is_ok());
    assert!(parse_backup_type("vulkan").is_ok());
    assert!(parse_backup_type("enb").is_ok());
    assert!(parse_backup_type("unknown").is_err());
}

#[test]
fn test_stateless_game_backup_round_trip_and_invalid_root() {
    let dir = tempfile::tempdir().unwrap();
    let game_root = dir.path().to_string_lossy().into_owned();
    let xse_loader = dir.path().join("f4se_loader.exe");
    std::fs::write(&xse_loader, b"loader-bytes").unwrap();

    // Unset root is rejected by Rust core.
    assert!(create_game_backup("", "xse").is_err());

    // Create -> overwrite -> restore -> remove round-trip.
    let created = create_game_backup(&game_root, "xse").unwrap();
    assert_eq!(created, "Script Extender (XSE) backup created (1 file).");

    std::fs::write(&xse_loader, b"corrupted").unwrap();
    let restored = restore_game_backup(&game_root, "xse").unwrap();
    assert_eq!(restored, "Script Extender (XSE) backup restored (1 file).");
    assert_eq!(std::fs::read(&xse_loader).unwrap(), b"loader-bytes");

    let removed = remove_game_backup(&game_root, "xse").unwrap();
    assert_eq!(removed, "Script Extender (XSE) backup removed.");
}

#[test]
fn test_prepare_open_backups_dir_bridge_contracts() {
    let dir = tempfile::tempdir().unwrap();
    let game_root = dir.path().join("Fallout4");
    let install_root = dir.path().join("CLASSIC");
    std::fs::create_dir_all(&game_root).unwrap();
    std::fs::create_dir_all(&install_root).unwrap();

    let game_str = game_root.to_string_lossy().into_owned();
    let install_str = install_root.to_string_lossy().into_owned();

    // Unset game_root and no <install_root>/CLASSIC Backup -> empty string.
    assert_eq!(prepare_open_backups_dir("", &install_str).unwrap(), "");

    // Existing <install_root>/CLASSIC Backup fallback when game_root is unset.
    let install_backup = install_root.join("CLASSIC Backup");
    std::fs::create_dir_all(&install_backup).unwrap();
    assert_eq!(
        prepare_open_backups_dir("", &install_str).unwrap(),
        install_backup.to_string_lossy()
    );

    // Valid game_root prepares and returns <game_root>/CLASSIC_Backups.
    let expected = game_root.join("CLASSIC_Backups");
    assert_eq!(
        prepare_open_backups_dir(&game_str, &install_str).unwrap(),
        expected.to_string_lossy()
    );
    assert!(expected.is_dir());
}

#[test]
fn report_catalog_projects_entries_baselines_mark_read_overwrite_and_excludes_game_setup_reports() {
    let dir = tempfile::tempdir().unwrap();
    let dir_str = dir.path().to_string_lossy().into_owned();

    let baseline = dir.path().join("crash-2025-01-01-08-00-00-AUTOSCAN.md");
    std::fs::write(&baseline, "report1").unwrap();
    std::fs::write(
        dir.path().join("GameFiles-2025-01-02-09-00-00-AUTOSCAN.md"),
        "legacy game setup",
    )
    .unwrap();
    std::fs::write(dir.path().join("notes.md"), "not a report").unwrap();
    std::fs::create_dir(dir.path().join("directory-AUTOSCAN.md")).unwrap();

    let mut catalog = report_catalog_new();
    let dirs = vec![dir_str];
    report_catalog_set_directories(&mut catalog, &dirs);

    let first = report_catalog_refresh(&mut catalog, "");
    assert_eq!(first.entries.len(), 1);
    assert_eq!(
        first.entries[0].filename,
        "crash-2025-01-01-08-00-00-AUTOSCAN.md"
    );
    assert_eq!(first.entries[0].display_timestamp, "2025-01-01 08:00:00");
    assert_eq!(first.entries[0].display_size, "7 B");
    assert!(!first.entries[0].is_new);
    assert_eq!(first.watchable_directories.len(), 1);

    // New report appears -> marked NEW; mark_read clears it.
    let fresh = dir.path().join("crash-2025-01-03-10-00-00-AUTOSCAN.md");
    std::fs::write(&fresh, "fresh report").unwrap();
    let second = report_catalog_refresh(&mut catalog, baseline.to_str().unwrap());
    assert_eq!(second.entries.len(), 2);
    assert!(!second.selected_overwritten);
    assert!(!second.selected_disappeared);
    let fresh_dto = second
        .entries
        .iter()
        .find(|e| e.filename == "crash-2025-01-03-10-00-00-AUTOSCAN.md")
        .unwrap();
    assert!(fresh_dto.is_new);

    assert!(report_catalog_mark_read(
        &mut catalog,
        fresh.to_str().unwrap()
    ));
    assert!(!report_catalog_mark_read(
        &mut catalog,
        fresh.to_str().unwrap()
    ));

    // Overwriting selected report flags selected_overwritten.
    std::fs::write(&baseline, "report1 overwritten with more bytes").unwrap();
    let third = report_catalog_refresh(&mut catalog, baseline.to_str().unwrap());
    assert!(third.selected_overwritten);

    // Removing a deleted file immediately drops it from the catalog.
    std::fs::remove_file(&fresh).unwrap();
    report_catalog_remove_deleted(&mut catalog, fresh.to_str().unwrap());
    let fourth = report_catalog_refresh(&mut catalog, fresh.to_str().unwrap());
    assert_eq!(fourth.entries.len(), 1);
    assert!(fourth.selected_disappeared);
}

#[test]
fn test_read_report_file_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test-AUTOSCAN.md");
    let path_str = path.to_str().unwrap();
    std::fs::write(&path, "# Report\n\nSome content").unwrap();

    let content = read_report_file(path_str).unwrap();
    assert!(content.contains("# Report"));
    assert!(content.contains("Some content"));
}

#[test]
fn test_read_report_file_nonexistent() {
    let result = read_report_file("nonexistent_report_xyz.md");
    assert!(result.is_err());
}
