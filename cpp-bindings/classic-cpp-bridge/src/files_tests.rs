use super::*;

#[test]
fn test_backup_type_from_str() {
    assert!(backup_type_from_str("xse").is_ok());
    assert!(backup_type_from_str("reshade").is_ok());
    assert!(backup_type_from_str("vulkan").is_ok());
    assert!(backup_type_from_str("enb").is_ok());
    assert!(backup_type_from_str("unknown").is_err());
}

#[test]
fn test_backup_manager_new() {
    let _mgr = backup_manager_new("C:\\Games\\Fallout4");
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
