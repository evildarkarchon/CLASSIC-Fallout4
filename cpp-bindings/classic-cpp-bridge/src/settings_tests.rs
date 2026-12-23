use super::*;
use std::path::{Path, PathBuf};

/// Returns one fixture from the repository-level User Settings compatibility corpus.
fn user_settings_fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/user_settings_compatibility")
        .join(name)
}

/// Installs one compatibility fixture as canonical User Settings.
fn install_user_settings_fixture(root: &Path, name: &str) {
    let source =
        std::fs::read(user_settings_fixture_path(name)).expect("read User Settings fixture");
    std::fs::write(root.join("CLASSIC Settings.yaml"), &source)
        .expect("install User Settings fixture");
}

/// Returns every backup file written under `CLASSIC Backup/User Settings/Migrations`.
fn migration_backup_files(root: &Path) -> Vec<PathBuf> {
    let dir = root.join("CLASSIC Backup/User Settings/Migrations");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .map(|entry| entry.expect("read migration backup entry").path())
        .filter(|path| path.is_file())
        .collect()
}

#[test]
fn test_user_settings_migrate_if_required_bridge_applies_flat_migration_with_backup() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "flat_classic_config.yaml");
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let original = std::fs::read(&settings_path).unwrap();

    let ffi::UserSettingsAutomaticMigrationDto {
        status,
        diagnostics,
        log_entries,
    } = user_settings_migrate_if_required(&root.path().display().to_string());

    assert_eq!(status, "applied");
    assert!(diagnostics.is_empty());
    assert_eq!(log_entries.len(), 1);
    assert_eq!(log_entries[0].level, "info");
    assert_eq!(
        log_entries[0].message,
        "Silent Startup Migration migrated User Settings to canonical layout"
    );
    let backups = migration_backup_files(root.path());
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read(&backups[0]).unwrap(), original);
    assert_ne!(std::fs::read(&settings_path).unwrap(), original);
    let reopened = user_settings_open_update_preferences(&root.path().display().to_string());
    assert_eq!(reopened.commit_eligibility, "eligible");
}

#[test]
fn test_user_settings_migrate_if_required_bridge_leaves_current_document_untouched() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "canonical_current_nested.yaml");
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let original = std::fs::read(&settings_path).unwrap();

    let ffi::UserSettingsAutomaticMigrationDto {
        status,
        diagnostics,
        log_entries,
    } = user_settings_migrate_if_required(&root.path().display().to_string());

    assert_eq!(status, "not_required");
    assert!(diagnostics.is_empty());
    assert!(log_entries.is_empty());
    assert!(!root.path().join("CLASSIC Backup").exists());
    assert_eq!(std::fs::read(&settings_path).unwrap(), original);
}

#[test]
fn test_user_settings_migrate_if_required_bridge_does_not_create_missing_document() {
    let root = tempfile::tempdir().unwrap();

    let outcome = user_settings_migrate_if_required(&root.path().display().to_string());

    assert_eq!(outcome.status, "not_required");
    assert!(outcome.log_entries.is_empty());
    assert!(!root.path().join("CLASSIC Settings.yaml").exists());
}

#[test]
fn test_user_settings_migrate_if_required_bridge_projects_warning_log_entries_on_failure_and_conflict()
 {
    let root = tempfile::tempdir().unwrap();
    let legacy_path = root.path().join("CLASSIC Data/CLASSIC Settings.yaml");
    std::fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
    let original =
        std::fs::read(user_settings_fixture_path("previous_location_nested.yaml")).unwrap();
    std::fs::write(&legacy_path, &original).unwrap();
    std::fs::write(root.path().join("CLASSIC Backup"), b"blocking file").unwrap();

    let failed = user_settings_migrate_if_required(&root.path().display().to_string());
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.log_entries.len(), 1);
    assert_eq!(failed.log_entries[0].level, "warning");
    assert!(
        failed.log_entries[0]
            .message
            .starts_with("User Settings migration failed ["),
        "unexpected failed migration log message: {}",
        failed.log_entries[0].message
    );

    let conflict = automatic_migration_dto(AutomaticMigrationOutcome::Conflict {
        expected_revision: Revision::Missing,
        actual_revision: Revision::Unavailable,
    });
    assert_eq!(conflict.status, "conflict");
    assert_eq!(conflict.log_entries.len(), 1);
    assert_eq!(conflict.log_entries[0].level, "warning");
    assert_eq!(
        conflict.log_entries[0].message,
        "User Settings migration conflict (expected missing, found unavailable); migration will be retried on the next start"
    );

    let empty_unavailable = automatic_migration_dto(AutomaticMigrationOutcome::Unavailable(vec![]));
    assert_eq!(empty_unavailable.status, "unavailable");
    assert_eq!(empty_unavailable.log_entries.len(), 1);
    assert_eq!(empty_unavailable.log_entries[0].level, "warning");
    assert_eq!(
        empty_unavailable.log_entries[0].message,
        "User Settings migration unavailable; continuing read-only"
    );
}

#[test]
fn test_user_settings_update_preferences_bridge_is_fail_closed_with_diagnostics() {
    let root = tempfile::tempdir().unwrap();
    let content = "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: invalid\n";
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), content).unwrap();

    let preferences = user_settings_open_update_preferences(&root.path().display().to_string());
    let ffi::UpdatePreferencesDto {
        update_check_enabled,
        update_check_origin,
        source_location,
        classification,
        commit_eligibility,
        diagnostics,
    } = preferences;

    assert!(!update_check_enabled);
    assert_eq!(update_check_origin, "degraded_fallback");
    assert_eq!(source_location, "canonical");
    assert_eq!(classification, "current");
    assert_eq!(commit_eligibility, "eligible");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "invalid_type_update_check");
    assert!(!diagnostics[0].message.is_empty());
}

/// Verifies CLI update-preference projections across missing, legacy unversioned, and legacy flat documents.
#[test]
fn test_user_settings_update_preferences_bridge_projects_cli_policy_across_classifications() {
    let missing_root = tempfile::tempdir().unwrap();
    let missing = user_settings_open_update_preferences(&missing_root.path().display().to_string());
    assert!(missing.update_check_enabled);
    assert_eq!(missing.update_check_origin, "default");
    assert_eq!(missing.source_location, "missing");
    assert_eq!(missing.classification, "missing");
    assert_eq!(missing.commit_eligibility, "eligible");
    assert!(missing.diagnostics.is_empty());

    let legacy_root = tempfile::tempdir().unwrap();
    let legacy_dir = legacy_root.path().join("CLASSIC Data");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    std::fs::write(
        legacy_dir.join("CLASSIC Settings.yaml"),
        "CLASSIC_Settings:\n  Update Check: false\n",
    )
    .unwrap();
    let legacy = user_settings_open_update_preferences(&legacy_root.path().display().to_string());
    assert!(!legacy.update_check_enabled);
    assert_eq!(legacy.update_check_origin, "document");
    assert_eq!(legacy.source_location, "legacy");
    assert_eq!(legacy.classification, "unversioned");
    assert_eq!(legacy.commit_eligibility, "requires_migration");

    let flat_root = tempfile::tempdir().unwrap();
    std::fs::write(
        flat_root.path().join("CLASSIC Settings.yaml"),
        "fcx_mode: true\nupdate_check: false\n",
    )
    .unwrap();
    let flat = user_settings_open_update_preferences(&flat_root.path().display().to_string());
    assert!(!flat.update_check_enabled);
    assert_eq!(flat.update_check_origin, "document");
    assert_eq!(flat.source_location, "canonical");
    assert_eq!(flat.classification, "legacy_flat");
    assert_eq!(flat.commit_eligibility, "requires_migration");
}

#[test]
fn test_user_settings_frontend_state_bridge_maps_canonical_fixture() {
    let root = tempfile::tempdir().expect("create temporary CLASSIC root");
    install_user_settings_fixture(root.path(), "gui_geometry.yaml");

    let snapshot = user_settings_open_gui_settings(&root.path().display().to_string());
    let ffi::FrontendStateDto {
        auto_switch_after_scan,
        window_geometry,
    } = snapshot.frontend_state;

    assert!(auto_switch_after_scan);
    assert_eq!(window_geometry.len(), 4);
    assert_eq!(
        window_geometry
            .iter()
            .map(|geometry| geometry.tab.as_str())
            .collect::<Vec<_>>(),
        vec!["main_tab", "backups_tab", "articles_tab", "results_tab"]
    );

    let ffi::WindowGeometryDto {
        tab: main_tab,
        maximized: main_maximized,
        width: main_width,
        height: main_height,
    } = &window_geometry[0];
    assert_eq!(main_tab, "main_tab");
    assert_eq!(
        (*main_width, *main_height, *main_maximized),
        (705, 641, false)
    );

    let backups = &window_geometry[1];
    assert_eq!(
        (backups.width, backups.height, backups.maximized),
        (750, 580, false)
    );
    let articles = &window_geometry[2];
    assert_eq!(
        (articles.width, articles.height, articles.maximized),
        (550, 350, false)
    );
    let results = &window_geometry[3];
    assert_eq!(
        (results.width, results.height, results.maximized),
        (750, 450, true)
    );

    assert_eq!(snapshot.classification, "current");
    assert!(snapshot.revision.starts_with("sha256:"));
    assert_eq!(snapshot.commit_eligibility, "eligible");
    assert!(snapshot.diagnostics.is_empty());
}

#[test]
fn test_user_settings_frontend_state_bridge_preserves_invalid_fixture_fallbacks() {
    let root = tempfile::tempdir().expect("create temporary CLASSIC root");
    install_user_settings_fixture(root.path(), "invalid_known_values.yaml");

    let snapshot = user_settings_open_gui_settings(&root.path().display().to_string());
    let frontend = &snapshot.frontend_state;
    let main = frontend
        .window_geometry
        .iter()
        .find(|geometry| geometry.tab == "main_tab")
        .expect("main-tab geometry");

    assert!(frontend.auto_switch_after_scan);
    assert_eq!((main.width, main.height, main.maximized), (640, 500, false));
    assert_eq!(snapshot.classification, "current");
    assert!(snapshot.revision.starts_with("sha256:"));
    assert_eq!(snapshot.commit_eligibility, "eligible");

    let diagnostic_codes = snapshot
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect::<Vec<_>>();
    assert!(diagnostic_codes.contains(&"invalid_type_gui_geometry_width"));
    assert!(diagnostic_codes.contains(&"invalid_type_gui_geometry_maximized"));
}

fn empty_user_settings_update() -> ffi::UserSettingsUpdateDto {
    ffi::UserSettingsUpdateDto {
        has_update_check: false,
        update_check: false,
        has_update_source: false,
        update_source: String::new(),
        has_auto_switch_after_scan: false,
        auto_switch_after_scan: false,
        has_game_version_selection: false,
        game_version_selection: String::new(),
        has_game_root: false,
        has_game_root_value: false,
        game_root: String::new(),
        has_game_executable: false,
        has_game_executable_value: false,
        game_executable: String::new(),
        has_documents_root: false,
        has_documents_root_value: false,
        documents_root: String::new(),
        has_ini_folder: false,
        has_ini_folder_value: false,
        ini_folder: String::new(),
        has_mods_folder: false,
        has_mods_folder_value: false,
        mods_folder: String::new(),
        has_fcx_mode: false,
        fcx_mode: false,
        has_simplify_logs: false,
        simplify_logs: false,
        has_show_statistics: false,
        show_statistics: false,
        has_formid_value_lookup: false,
        formid_value_lookup: false,
        has_formid_database_save: false,
        formid_database_save_game: String::new(),
        formid_database_save_paths: Vec::new(),
        has_move_unsolved_logs: false,
        move_unsolved_logs: false,
        has_unsolved_logs_destination: false,
        has_unsolved_logs_destination_value: false,
        unsolved_logs_destination: String::new(),
        has_custom_scan_input: false,
        has_custom_scan_input_value: false,
        custom_scan_input: String::new(),
        has_max_concurrent_scans: false,
        max_concurrent_scans: 0,
    }
}

#[test]
fn test_user_settings_game_setup_snapshot_preserves_paths_and_alias_diagnostics() {
    let root = tempfile::tempdir().unwrap();
    let content = concat!(
        "schema_version: \"1.0\"\n",
        "CLASSIC_Settings:\n",
        "  Managed Game: Fallout4VR\n",
        "  Game Version: VR\n",
        "  Game Folder Path: 'C:\\Games\\Fallout 4 VR'\n",
        "  Game EXE Path: D:/Games/Fallout4VR.exe\n",
        "  Documents Folder Path: C:/Users/Test/Documents/My Games/Fallout4VR\n",
        "  INI Folder Path: C:/Users/Test/Documents/My Games/Fallout4VR\n",
        "  MODS Folder Path: E:/Canonical Mods\n",
        "  Staging Mods Folder: F:/Legacy Mods Alias\n",
        "  SCAN Custom Path: G:/Canonical Crash Logs\n",
        "  Custom Scan Folder: H:/Legacy Scan Alias\n",
        "  Papyrus Log Path: C:/Users/Test/Documents/My Games/Fallout4VR/Logs/Script/Papyrus.0.log\n",
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), content).unwrap();

    let snapshot = user_settings_open_gui_settings(&root.path().display().to_string());
    let ffi::GameSetupSettingsDto {
        managed_game,
        has_game_root,
        game_root,
        has_game_executable,
        game_executable,
        has_documents_root,
        documents_root,
        has_mods_root,
        mods_root,
        has_resolved_papyrus_log,
        resolved_papyrus_log,
    } = snapshot.game_setup;

    assert_eq!(managed_game, "Fallout4VR");
    assert_eq!(snapshot.crash_log_scan.game_version_selection, "VR");
    assert!(has_game_root);
    assert_eq!(game_root, r"C:\Games\Fallout 4 VR");
    assert!(has_game_executable);
    assert_eq!(game_executable, "D:/Games/Fallout4VR.exe");
    assert!(has_documents_root);
    assert_eq!(
        documents_root,
        "C:/Users/Test/Documents/My Games/Fallout4VR"
    );
    assert!(has_mods_root);
    assert_eq!(mods_root, "E:/Canonical Mods");
    assert!(snapshot.crash_log_scan.has_custom_scan_input);
    assert_eq!(
        snapshot.crash_log_scan.custom_scan_input,
        "G:/Canonical Crash Logs"
    );
    assert!(has_resolved_papyrus_log);
    assert_eq!(
        resolved_papyrus_log,
        "C:/Users/Test/Documents/My Games/Fallout4VR/Logs/Script/Papyrus.0.log"
    );
    assert_eq!(snapshot.classification, "current");
    assert_eq!(snapshot.commit_eligibility, "eligible");
    assert!(snapshot.revision.starts_with("sha256:"));
    let diagnostic_codes = snapshot
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        diagnostic_codes,
        vec![
            "canonical_alias_conflict_mods_folder",
            "canonical_alias_conflict_custom_scan_folder",
        ],
        "Game Setup diagnostics must precede shared Crash Log Scan diagnostics"
    );
}

#[test]
fn test_game_setup_dto_projects_resolved_papyrus_log_override_fallback_and_absent() {
    let root = tempfile::tempdir().unwrap();

    // Neither configured -> absent
    let empty_defaults =
        user_settings_open_gui_settings(&root.path().display().to_string()).game_setup;
    assert!(!empty_defaults.has_resolved_papyrus_log);
    assert!(empty_defaults.resolved_papyrus_log.is_empty());

    // Documents root only -> derived fallback under <documents_root>/Logs/Script/Papyrus.0.log
    std::fs::write(
        root.path().join("CLASSIC Settings.yaml"),
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Documents Folder Path: 'D:/Documents/My Games/Fallout4'\n",
        ),
    )
    .unwrap();
    let fallback = user_settings_open_gui_settings(&root.path().display().to_string()).game_setup;
    assert!(fallback.has_resolved_papyrus_log);
    assert_eq!(
        std::path::PathBuf::from(&fallback.resolved_papyrus_log),
        std::path::PathBuf::from("D:/Documents/My Games/Fallout4")
            .join("Logs")
            .join("Script")
            .join("Papyrus.0.log")
    );

    // Explicit Papyrus Log Path wins over Documents Folder Path
    std::fs::write(
        root.path().join("CLASSIC Settings.yaml"),
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Documents Folder Path: 'D:/Documents/My Games/Fallout4'\n",
            "  Papyrus Log Path: 'E:/CustomLogs/Papyrus.0.log'\n",
        ),
    )
    .unwrap();
    let explicit = user_settings_open_gui_settings(&root.path().display().to_string()).game_setup;
    assert!(explicit.has_resolved_papyrus_log);
    assert_eq!(explicit.resolved_papyrus_log, "E:/CustomLogs/Papyrus.0.log");
}

#[test]
fn test_user_settings_crash_log_scan_snapshot_is_typed_and_projects_scan_fields() {
    let root = tempfile::tempdir().unwrap();
    let content = concat!(
        "schema_version: \"1.0\"\n",
        "CLASSIC_Settings:\n",
        "  Game Version: NextGen\n",
        "  FCX Mode: true\n",
        "  Simplify Logs: false\n",
        "  Show Statistics: true\n",
        "  Show FormID Values: true\n",
        "  Move Unsolved Logs: false\n",
        "  Unsolved Logs Destination: D:/CLASSIC/Unsolved\n",
        "  SCAN Custom Path: E:/Crash Logs\n",
        "  Custom Scan Folder: C:/Conflicting Alias\n",
        "  Max Concurrent Scans: 6\n",
        "  FormID Databases:\n",
        "    Fallout4:\n",
        "      - databases/Fallout4.db\n",
        "      - D:/Databases/Community.db\n",
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), content).unwrap();

    let snapshot = user_settings_open_gui_settings(&root.path().display().to_string());
    let ffi::CrashLogScanSettingsDto {
        fcx_mode,
        simplify_logs,
        show_statistics,
        formid_value_lookup,
        scan_formid_database_paths,
        move_unsolved_logs,
        has_unsolved_logs_destination,
        unsolved_logs_destination,
        has_custom_scan_input,
        custom_scan_input,
        game_version_selection,
        max_concurrent_scans,
    } = snapshot.crash_log_scan;

    assert!(fcx_mode);
    assert!(!simplify_logs);
    assert!(show_statistics);
    assert!(formid_value_lookup);
    let scan_rows = scan_formid_database_paths
        .iter()
        .map(|row| (row.game.as_str(), row.path.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        scan_rows,
        vec![
            ("Fallout4", "databases/Fallout4.db"),
            ("Fallout4", "D:/Databases/Community.db"),
            ("Fallout4VR", "databases/Fallout4.db"),
            ("Fallout4VR", "D:/Databases/Community.db"),
        ]
    );
    assert!(!move_unsolved_logs);
    assert!(has_unsolved_logs_destination);
    assert_eq!(unsolved_logs_destination, "D:/CLASSIC/Unsolved");
    assert!(has_custom_scan_input);
    assert_eq!(custom_scan_input, "E:/Crash Logs");
    assert_eq!(game_version_selection, "NextGen");
    assert_eq!(max_concurrent_scans, 6);
    assert_eq!(snapshot.classification, "current");
    assert_eq!(snapshot.commit_eligibility, "eligible");
    assert!(snapshot.revision.starts_with("sha256:"));
    assert_eq!(snapshot.diagnostics.len(), 1);
    assert_eq!(
        snapshot.diagnostics[0].code,
        "canonical_alias_conflict_custom_scan_folder"
    );
}

#[test]
fn test_user_settings_crash_log_scan_snapshot_carries_game_aware_scan_formid_rows() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "vr_shared_and_legacy_formid_databases.yaml");

    let snapshot =
        user_settings_open_gui_settings(&root.path().display().to_string()).crash_log_scan;
    let rows = snapshot
        .scan_formid_database_paths
        .iter()
        .map(|row| (row.game.as_str(), row.path.as_str()))
        .collect::<Vec<_>>();

    // Rows arrive grouped in supported-game order with the Fallout 4 VR read rule already applied.
    assert_eq!(
        rows,
        vec![
            ("Fallout4", "databases/Fallout4 FormIDs.db"),
            ("Fallout4", "databases/Shared Extra FormIDs.db"),
            ("Fallout4VR", "databases/Fallout4 FormIDs.db"),
            ("Fallout4VR", "databases/Shared Extra FormIDs.db"),
            ("Fallout4VR", "databases/Legacy VR FormIDs.db"),
            ("Skyrim", "databases/Skyrim FormIDs.db"),
        ]
    );
}

#[test]
fn test_user_settings_vr_formid_save_reports_the_legacy_key_removal_on_commit() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "vr_shared_and_legacy_formid_databases.yaml");
    let root_string = root.path().display().to_string();
    let revision = user_settings_open_gui_settings(&root_string).revision;
    let mut update = empty_user_settings_update();
    update.has_formid_database_save = true;
    update.formid_database_save_game = "Fallout4VR".to_string();
    update.formid_database_save_paths = vec!["D:/VR.db".to_string()];

    let ffi::UserSettingsCommitResultDto {
        status,
        expected_revision,
        actual_revision,
        diagnostics,
    } = user_settings_commit_update(&root_string, &revision, &update).unwrap();

    let codes = diagnostics
        .iter()
        .map(
            |ffi::UserSettingsUpdateDiagnosticDto {
                 field_path,
                 code,
                 message,
             }| {
                assert!(!message.is_empty());
                (field_path.clone(), code.clone())
            },
        )
        .collect::<Vec<_>>();
    let expected = vec![(
        "/CLASSIC_Settings/FormID Databases".to_string(),
        "legacy_formid_databases_key_removed".to_string(),
    )];
    assert_eq!(status, "committed");
    assert!(expected_revision.is_empty());
    assert!(actual_revision.is_empty());
    assert_eq!(codes, expected);
    let reopened = user_settings_open_gui_settings(&root_string);
    assert!(reopened.revision.starts_with("sha256:"));
    assert_ne!(reopened.revision, revision);
    let rows = reopened
        .crash_log_scan
        .scan_formid_database_paths
        .iter()
        .map(|row| (row.game.as_str(), row.path.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        vec![
            ("Fallout4", "D:/VR.db"),
            ("Fallout4VR", "D:/VR.db"),
            ("Skyrim", "databases/Skyrim FormIDs.db"),
        ]
    );
    let persisted = std::fs::read_to_string(root.path().join("CLASSIC Settings.yaml")).unwrap();
    assert!(!persisted.contains("Fallout4VR:"));
    assert!(persisted.contains("D:/VR.db"));
}

#[test]
fn test_user_settings_gui_snapshot_opens_every_typed_group_at_one_revision() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "canonical_current_nested.yaml");

    let snapshot = user_settings_open_gui_settings(&root.path().display().to_string());
    let ffi::GuiSettingsSnapshotDto {
        update_preferences:
            ffi::GuiUpdatePreferencesDto {
                update_check_enabled,
                update_source,
            },
        crash_log_scan,
        game_setup,
        frontend_state,
        classification,
        revision,
        commit_eligibility,
        diagnostics,
    } = snapshot;

    assert!(update_check_enabled);
    assert_eq!(update_source, "GitHub");
    assert_eq!(crash_log_scan.game_version_selection, "auto");
    assert_eq!(game_setup.managed_game, "Fallout4");
    assert!(frontend_state.auto_switch_after_scan);
    assert_eq!(classification, "current");
    assert!(revision.starts_with("sha256:"));
    assert_eq!(commit_eligibility, "eligible");
    assert!(diagnostics.is_empty());
}

#[test]
fn test_user_settings_gui_published_defaults_do_not_require_a_root() {
    let defaults = user_settings_gui_published_defaults();

    assert_eq!(defaults.classification, "missing");
    assert_eq!(defaults.revision, "missing");
    assert_eq!(defaults.commit_eligibility, "eligible");
    assert!(defaults.diagnostics.is_empty());
    assert!(defaults.update_preferences.update_check_enabled);
    assert_eq!(defaults.update_preferences.update_source, "GitHub");
    assert_eq!(defaults.crash_log_scan.game_version_selection, "auto");
    assert!(defaults.crash_log_scan.move_unsolved_logs);
    assert_eq!(defaults.crash_log_scan.max_concurrent_scans, 0);
    assert!(defaults.frontend_state.auto_switch_after_scan);
    assert!(!defaults.game_setup.has_game_root);
    assert!(!defaults.game_setup.has_game_executable);
}

#[test]
fn test_user_settings_gui_preferences_round_trip_through_one_typed_update() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "canonical_current_nested.yaml");
    let root_string = root.path().display().to_string();
    let revision = user_settings_open_gui_settings(&root_string).revision;
    let mut update = empty_user_settings_update();
    update.has_update_source = true;
    update.update_source = "Both".to_string();
    update.has_auto_switch_after_scan = true;
    update.auto_switch_after_scan = false;

    let committed = user_settings_commit_update(&root_string, &revision, &update).unwrap();
    assert_eq!(committed.status, "committed");
    assert!(committed.diagnostics.is_empty());

    let reopened = user_settings_open_gui_settings(&root_string);
    assert!(reopened.revision.starts_with("sha256:"));
    assert_ne!(reopened.revision, revision);
    assert_eq!(reopened.update_preferences.update_source, "Both");
    assert!(!reopened.frontend_state.auto_switch_after_scan);
}

#[test]
fn test_user_settings_frontend_geometry_transition_round_trips_and_preserves_unknowns() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let content = concat!(
        "schema_version: \"1.0\"\n",
        "CLASSIC_Settings: {}\n",
        "UI:\n",
        "  window_geometry:\n",
        "    results_tab:\n",
        "      maximized: false\n",
        "      width: 750\n",
        "      height: 450\n",
        "    future_tab:\n",
        "      layout: ultrawide\n",
        "  community_frontend:\n",
        "    theme: amber\n",
    );
    std::fs::write(&settings_path, content).unwrap();
    let root_string = root.path().display().to_string();
    let revision = user_settings_open_gui_settings(&root_string).revision;
    let transition = ffi::UserSettingsWindowGeometryUpdateDto {
        tab: "results_tab".to_string(),
        maximized: true,
        width: 1280,
        height: 720,
    };

    let committed =
        user_settings_commit_frontend_geometry_transition(&root_string, &revision, &transition)
            .unwrap();
    assert_eq!(committed.status, "committed");
    assert!(committed.diagnostics.is_empty());

    let reopened = user_settings_open_gui_settings(&root_string);
    assert!(reopened.revision.starts_with("sha256:"));
    assert_ne!(reopened.revision, revision);
    let results = reopened
        .frontend_state
        .window_geometry
        .iter()
        .find(|geometry| geometry.tab == "results_tab")
        .expect("Results geometry should remain in the typed frontend projection");
    assert!(results.maximized);
    assert_eq!(results.width, 1280);
    assert_eq!(results.height, 720);

    let persisted = std::fs::read_to_string(settings_path).unwrap();
    assert!(persisted.contains("future_tab:"));
    assert!(persisted.contains("layout: ultrawide"));
    assert!(persisted.contains("community_frontend:"));
    assert!(persisted.contains("theme: amber"));
}

#[test]
fn test_user_settings_frontend_geometry_transition_rejects_unknown_tab_token() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let content = "schema_version: \"1.0\"\nCLASSIC_Settings: {}\n";
    std::fs::write(&settings_path, content).unwrap();
    let root_string = root.path().display().to_string();
    let revision = user_settings_open_gui_settings(&root_string).revision;
    let transition = ffi::UserSettingsWindowGeometryUpdateDto {
        tab: "settings_dialog".to_string(),
        maximized: false,
        width: 800,
        height: 600,
    };

    let committed =
        user_settings_commit_frontend_geometry_transition(&root_string, &revision, &transition)
            .unwrap();
    assert_eq!(committed.status, "rejected");
    assert_eq!(committed.diagnostics.len(), 1);
    assert_eq!(committed.diagnostics[0].field_path, "/UI/window_geometry");
    assert_eq!(committed.diagnostics[0].code, "invalid_enum_gui_window");
    assert_eq!(std::fs::read(&settings_path).unwrap(), content.as_bytes());
}

#[test]
fn test_user_settings_frontend_geometry_transition_preserves_dimension_diagnostics_and_never_bootstraps_missing()
 {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let content = "schema_version: \"1.0\"\nCLASSIC_Settings: {}\n";
    std::fs::write(&settings_path, content).unwrap();
    let root_string = root.path().display().to_string();
    let revision = user_settings_open_gui_settings(&root_string).revision;
    let transition = ffi::UserSettingsWindowGeometryUpdateDto {
        tab: "main_tab".to_string(),
        maximized: false,
        width: 0,
        height: -1,
    };

    let rejected =
        user_settings_commit_frontend_geometry_transition(&root_string, &revision, &transition)
            .unwrap();
    assert_eq!(rejected.status, "rejected");
    assert_eq!(
        rejected
            .diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.field_path.as_str(), diagnostic.code.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (
                "/UI/window_geometry/main_tab/width",
                "invalid_range_gui_geometry_width",
            ),
            (
                "/UI/window_geometry/main_tab/height",
                "invalid_range_gui_geometry_height",
            ),
        ]
    );
    assert_eq!(std::fs::read(&settings_path).unwrap(), content.as_bytes());

    // Frontend transitions must never auto-bootstrap a missing document.
    let missing_root = tempfile::tempdir().unwrap();
    let missing_transition = ffi::UserSettingsWindowGeometryUpdateDto {
        tab: "main_tab".to_string(),
        maximized: false,
        width: 900,
        height: 600,
    };
    let missing_outcome = user_settings_commit_frontend_geometry_transition(
        &missing_root.path().display().to_string(),
        "missing",
        &missing_transition,
    )
    .unwrap();
    assert_eq!(missing_outcome.status, "rejected");
    assert!(!missing_root.path().join("CLASSIC Settings.yaml").exists());
}

#[test]
fn test_user_settings_commit_update_maps_all_game_setup_fields() {
    let root = tempfile::tempdir().unwrap();
    let content = "schema_version: \"1.0\"\nCLASSIC_Settings: {}\n";
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), content).unwrap();
    let root_string = root.path().display().to_string();
    let revision = user_settings_open_gui_settings(&root_string).revision;
    let mut update = empty_user_settings_update();
    update.has_game_root = true;
    update.has_game_root_value = true;
    update.game_root = r"C:\Games\Fallout 4 VR".to_string();
    update.has_game_executable = true;
    update.has_game_executable_value = true;
    update.game_executable = "D:/Games/Fallout4VR.exe".to_string();
    update.has_documents_root = true;
    update.has_documents_root_value = true;
    update.documents_root = "C:/Users/Test/Documents/My Games/Fallout4VR".to_string();
    update.has_ini_folder = true;
    update.has_ini_folder_value = true;
    update.ini_folder = "C:/Users/Test/Documents/My Games/Fallout4VR".to_string();
    update.has_mods_folder = true;
    update.has_mods_folder_value = true;
    update.mods_folder = "E:/Mod Staging/Fallout4VR".to_string();

    let committed = user_settings_commit_update(&root_string, &revision, &update).unwrap();

    assert_eq!(committed.status, "committed");
    assert!(committed.diagnostics.is_empty());
    let setup = user_settings_open_gui_settings(&root_string).game_setup;
    assert_eq!(setup.managed_game, "Fallout4");
    assert_eq!(setup.game_root, r"C:\Games\Fallout 4 VR");
    assert_eq!(setup.game_executable, "D:/Games/Fallout4VR.exe");
    assert_eq!(
        setup.documents_root,
        "C:/Users/Test/Documents/My Games/Fallout4VR"
    );
    assert_eq!(setup.mods_root, "E:/Mod Staging/Fallout4VR");
    assert!(setup.has_resolved_papyrus_log);
    assert_eq!(
        PathBuf::from(&setup.resolved_papyrus_log),
        PathBuf::from("C:/Users/Test/Documents/My Games/Fallout4VR")
            .join("Logs")
            .join("Script")
            .join("Papyrus.0.log")
    );
    let persisted = std::fs::read_to_string(root.path().join("CLASSIC Settings.yaml")).unwrap();
    assert!(
        persisted.lines().any(|line| {
            line.trim_start().starts_with("INI Folder Path:")
                && line.contains("C:/Users/Test/Documents/My Games/Fallout4VR")
        }),
        "expected persisted INI Folder Path in YAML:\n{persisted}"
    );
}

#[test]
fn test_user_settings_commit_update_missing_bootstraps_and_detects_drift_as_conflict() {
    let root = tempfile::tempdir().unwrap();
    let root_string = root.path().display().to_string();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let mut update = empty_user_settings_update();
    update.has_fcx_mode = true;
    update.fcx_mode = true;

    // Unrecognized revision tokens fail fast with invalid_user_settings_revision.
    let bad_rev = match user_settings_commit_update(&root_string, "not-a-revision", &update) {
        Ok(result) => panic!(
            "unrecognized revision token must fail, got status {:?}",
            result.status
        ),
        Err(error) => error,
    };
    assert!(bad_rev.starts_with("invalid_user_settings_revision: "));
    assert!(!settings_path.exists());

    // Passing "missing" when the document is absent bootstraps-with-update in one call.
    let bootstrapped = user_settings_commit_update(&root_string, "missing", &update).unwrap();
    assert_eq!(bootstrapped.status, "committed");
    assert!(bootstrapped.expected_revision.is_empty());
    assert!(bootstrapped.actual_revision.is_empty());
    assert!(bootstrapped.diagnostics.is_empty());
    let content = std::fs::read_to_string(&settings_path).expect("bootstrapped User Settings");
    assert!(
        content.contains("schema_version: '1.0'") || content.contains("schema_version: \"1.0\"")
    );
    assert!(content.contains("CLASSIC_Settings:"));
    let reopened = user_settings_open_gui_settings(&root_string);
    assert!(reopened.crash_log_scan.fcx_mode);
    assert!(reopened.revision.starts_with("sha256:"));
    let bootstrapped_revision = reopened.revision;

    // Passing "missing" against an already-existing document returns "conflict", not "rejected".
    let existing_conflict = user_settings_commit_update(&root_string, "missing", &update).unwrap();
    assert_eq!(existing_conflict.status, "conflict");
    assert_eq!(existing_conflict.expected_revision, "missing");
    assert_eq!(existing_conflict.actual_revision, bootstrapped_revision);

    // External corruption after opening returns "conflict" rather than "rejected".
    std::fs::write(&settings_path, "schema_version: [corrupt\n").unwrap();
    let corrupt_conflict =
        user_settings_commit_update(&root_string, &bootstrapped_revision, &update).unwrap();
    assert_eq!(corrupt_conflict.status, "conflict");
    assert_eq!(corrupt_conflict.expected_revision, bootstrapped_revision);
    assert_ne!(corrupt_conflict.actual_revision, bootstrapped_revision);

    // External deletion after opening returns "conflict" with actual_revision == "missing".
    std::fs::remove_file(&settings_path).unwrap();
    let deleted_conflict =
        user_settings_commit_update(&root_string, &bootstrapped_revision, &update).unwrap();
    assert_eq!(deleted_conflict.status, "conflict");
    assert_eq!(deleted_conflict.expected_revision, bootstrapped_revision);
    assert_eq!(deleted_conflict.actual_revision, "missing");
    assert!(!settings_path.exists());
}

#[test]
fn test_user_settings_commit_update_applies_only_requested_fields_and_preserves_aliases() {
    let root = tempfile::tempdir().unwrap();
    let content = concat!(
        "schema_version: \"1.0\"\n",
        "CLASSIC_Settings:\n",
        "  Update Check: true\n",
        "  Game Version: auto\n",
        "  FCX Mode: false\n",
        "  Simplify Logs: false\n",
        "  Show Statistics: false\n",
        "  Show FormID Values: false\n",
        "  Move Unsolved Logs: true\n",
        "  SCAN Custom Path: null\n",
        "  Custom Scan Folder: D:/Legacy Alias\n",
        "  Max Concurrent Scans: 0\n",
        "  FormID Databases: {}\n",
    );
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    std::fs::write(&settings_path, content).unwrap();
    let root_string = root.path().display().to_string();
    let revision = user_settings_open_gui_settings(&root_string).revision;
    let mut update = empty_user_settings_update();
    update.has_fcx_mode = true;
    update.fcx_mode = true;
    update.has_formid_database_save = true;
    update.formid_database_save_game = "Fallout4".to_string();
    update.formid_database_save_paths = vec!["databases/Replacement.db".to_string()];
    update.has_game_version_selection = true;
    update.game_version_selection = "Original".to_string();
    update.has_max_concurrent_scans = true;
    update.max_concurrent_scans = 8;

    let committed = user_settings_commit_update(&root_string, &revision, &update).unwrap();

    assert_eq!(committed.status, "committed");
    assert!(committed.diagnostics.is_empty());
    let reopened = user_settings_open_gui_settings(&root_string);
    assert!(reopened.revision.starts_with("sha256:"));
    assert_ne!(reopened.revision, revision);
    let scan = &reopened.crash_log_scan;
    assert_eq!(scan.game_version_selection, "Original");
    assert!(scan.fcx_mode);
    let scan_rows = scan
        .scan_formid_database_paths
        .iter()
        .map(|row| (row.game.as_str(), row.path.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        scan_rows,
        vec![
            ("Fallout4", "databases/Replacement.db"),
            ("Fallout4VR", "databases/Replacement.db"),
        ]
    );
    assert_eq!(scan.max_concurrent_scans, 8);
    let persisted = std::fs::read_to_string(&settings_path).unwrap();
    assert!(persisted.contains("Custom Scan Folder"));
    assert!(persisted.contains("D:/Legacy Alias"));
}

#[test]
fn test_user_settings_commit_update_rejects_all_fields_with_specific_diagnostics_without_writing() {
    let root = tempfile::tempdir().unwrap();
    let content = concat!(
        "schema_version: \"1.0\"\n",
        "CLASSIC_Settings:\n",
        "  Update Check: true\n",
        "  Game Version: auto\n",
        "  FCX Mode: false\n",
        "  Simplify Logs: false\n",
        "  Show Statistics: false\n",
        "  Show FormID Values: false\n",
        "  Move Unsolved Logs: true\n",
        "  SCAN Custom Path: null\n",
        "  Max Concurrent Scans: 0\n",
        "  FormID Databases: {}\n",
    );
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    std::fs::write(&settings_path, content).unwrap();
    let root_string = root.path().display().to_string();
    let revision = user_settings_open_gui_settings(&root_string).revision;
    let mut update = empty_user_settings_update();
    update.has_simplify_logs = true;
    update.simplify_logs = true;
    update.has_game_version_selection = true;
    update.game_version_selection = "AE".to_string();
    update.has_custom_scan_input = true;
    update.has_custom_scan_input_value = true;
    update.custom_scan_input = "relative/logs".to_string();
    update.has_max_concurrent_scans = true;
    update.max_concurrent_scans = 33;

    let rejected = user_settings_commit_update(&root_string, &revision, &update).unwrap();

    assert_eq!(rejected.status, "rejected");
    assert_eq!(rejected.diagnostics.len(), 3);
    assert_eq!(
        rejected
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.field_path.as_str())
            .collect::<Vec<_>>(),
        vec![
            "/CLASSIC_Settings/Game Version",
            "/CLASSIC_Settings/SCAN Custom Path",
            "/CLASSIC_Settings/Max Concurrent Scans",
        ]
    );
    assert!(
        rejected
            .diagnostics
            .iter()
            .all(|diagnostic| !diagnostic.field_path.is_empty())
    );
    assert_eq!(std::fs::read(&settings_path).unwrap(), content.as_bytes());
}

#[test]
fn test_user_settings_commit_update_requires_the_current_base_revision() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    std::fs::write(
        &settings_path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Unsolved Logs Destination: null\n",
    )
    .unwrap();
    let mut update = empty_user_settings_update();
    update.has_unsolved_logs_destination = true;
    update.has_unsolved_logs_destination_value = true;
    update.unsolved_logs_destination = "D:/CLASSIC/Unsolved".to_string();
    let root_string = root.path().display().to_string();
    let base_revision = user_settings_open_gui_settings(&root_string).revision;

    let committed = user_settings_commit_update(&root_string, &base_revision, &update).unwrap();

    assert_eq!(committed.status, "committed");
    assert!(committed.diagnostics.is_empty());
    let committed_revision = user_settings_open_gui_settings(&root_string).revision;
    assert!(committed_revision.starts_with("sha256:"));
    assert_ne!(committed_revision, base_revision);

    let stale = user_settings_commit_update(&root_string, &base_revision, &update).unwrap();

    assert_eq!(stale.status, "conflict");
    assert_eq!(stale.expected_revision, base_revision);
    assert_eq!(stale.actual_revision, committed_revision);
    assert!(stale.diagnostics.is_empty());
}

#[test]
fn test_user_settings_commit_current_bootstraps_missing_and_patches_current_preserving_unknowns() {
    let missing_root = tempfile::tempdir().unwrap();
    let missing_root_str = missing_root.path().display().to_string();
    let mut set_update = empty_user_settings_update();
    set_update.has_unsolved_logs_destination = true;
    set_update.has_unsolved_logs_destination_value = true;
    set_update.unsolved_logs_destination = "D:/CLASSIC/First Run Unsolved".to_string();

    let bootstrapped = user_settings_commit_current(&missing_root_str, &set_update).unwrap();

    assert_eq!(bootstrapped.status, "committed");
    assert!(bootstrapped.expected_revision.is_empty());
    assert!(bootstrapped.actual_revision.is_empty());
    assert!(bootstrapped.diagnostics.is_empty());
    let after_bootstrap = user_settings_open_gui_settings(&missing_root_str);
    assert_eq!(after_bootstrap.classification, "current");
    assert!(after_bootstrap.revision.starts_with("sha256:"));
    assert!(after_bootstrap.crash_log_scan.has_unsolved_logs_destination);
    assert_eq!(
        after_bootstrap.crash_log_scan.unsolved_logs_destination,
        "D:/CLASSIC/First Run Unsolved"
    );

    let existing_root = tempfile::tempdir().unwrap();
    let existing_root_str = existing_root.path().display().to_string();
    let settings_path = existing_root.path().join("CLASSIC Settings.yaml");
    std::fs::write(
        &settings_path,
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Custom Scan Folder: E:/Legacy Alias\n",
            "ThirdPartyPlugin:\n",
            "  enabled: true\n",
        ),
    )
    .unwrap();
    let before_patch_revision = user_settings_open_gui_settings(&existing_root_str).revision;

    let patched = user_settings_commit_current(&existing_root_str, &set_update).unwrap();
    assert_eq!(patched.status, "committed");
    let after_patch = user_settings_open_gui_settings(&existing_root_str);
    assert!(after_patch.revision.starts_with("sha256:"));
    assert_ne!(after_patch.revision, before_patch_revision);
    assert!(after_patch.crash_log_scan.has_unsolved_logs_destination);
    assert_eq!(
        after_patch.crash_log_scan.unsolved_logs_destination,
        "D:/CLASSIC/First Run Unsolved"
    );

    let mut reset_update = empty_user_settings_update();
    reset_update.has_unsolved_logs_destination = true;
    reset_update.has_unsolved_logs_destination_value = false;
    let cleared = user_settings_commit_current(&existing_root_str, &reset_update).unwrap();
    assert_eq!(cleared.status, "committed");
    let after_clear = user_settings_open_gui_settings(&existing_root_str).crash_log_scan;
    assert!(!after_clear.has_unsolved_logs_destination);

    let persisted = std::fs::read_to_string(&settings_path).unwrap();
    assert!(persisted.contains("Custom Scan Folder"));
    assert!(persisted.contains("ThirdPartyPlugin"));
}

#[test]
fn test_user_settings_commit_current_preserves_effect_diagnostics_on_commit() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "vr_shared_and_legacy_formid_databases.yaml");
    let root_str = root.path().display().to_string();
    let mut update = empty_user_settings_update();
    update.has_formid_database_save = true;
    update.formid_database_save_game = "Fallout4VR".to_string();
    update.formid_database_save_paths = vec!["D:/VR.db".to_string()];

    let committed = user_settings_commit_current(&root_str, &update).unwrap();

    assert_eq!(committed.status, "committed");
    assert_eq!(committed.diagnostics.len(), 1);
    assert_eq!(
        committed.diagnostics[0].code,
        "legacy_formid_databases_key_removed"
    );
    assert_eq!(
        committed.diagnostics[0].field_path,
        "/CLASSIC_Settings/FormID Databases"
    );
    let reopened = user_settings_open_gui_settings(&root_str);
    assert!(reopened.revision.starts_with("sha256:"));
}

#[test]
fn test_user_settings_commit_current_rejects_invalid_fields_and_non_eligible_bases_without_writing()
{
    // Invalid field value against missing root creates neither settings file nor commit lock.
    let invalid_root = tempfile::tempdir().unwrap();
    let mut invalid_path = empty_user_settings_update();
    invalid_path.has_unsolved_logs_destination = true;
    invalid_path.has_unsolved_logs_destination_value = true;
    invalid_path.unsolved_logs_destination = "relative/unsolved".to_string();

    let rejected_invalid =
        user_settings_commit_current(&invalid_root.path().display().to_string(), &invalid_path)
            .unwrap();
    assert_eq!(rejected_invalid.status, "rejected");
    assert!(!rejected_invalid.diagnostics.is_empty());
    assert!(
        rejected_invalid
            .diagnostics
            .iter()
            .any(|d| d.field_path == "/CLASSIC_Settings/Unsolved Logs Destination")
    );
    assert!(!invalid_root.path().join("CLASSIC Settings.yaml").exists());
    assert!(
        !invalid_root
            .path()
            .join("CLASSIC Settings.yaml.commit.lock")
            .exists()
    );

    // Malformed, future-major, and migration-required documents are rejected untouched.
    let mut valid_update = empty_user_settings_update();
    valid_update.has_unsolved_logs_destination = true;
    valid_update.has_unsolved_logs_destination_value = true;
    valid_update.unsolved_logs_destination = "D:/CLASSIC/Unsolved".to_string();

    for raw in [
        "schema_version: \"1.0\"\nCLASSIC_Settings: [\n",
        "schema_version: \"99.0\"\nCLASSIC_Settings:\n  Update Check: true\n",
        "fcx_mode: true\nupdate_check: false\n",
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("CLASSIC Settings.yaml");
        std::fs::write(&path, raw).unwrap();

        let outcome =
            user_settings_commit_current(&root.path().display().to_string(), &valid_update)
                .unwrap();

        assert_eq!(outcome.status, "rejected");
        assert!(!outcome.diagnostics.is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
        assert!(
            !root
                .path()
                .join("CLASSIC Settings.yaml.commit.lock")
                .exists()
        );
    }
}

#[test]
fn test_user_settings_commit_current_surfaces_operational_lock_failure() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "canonical_current_nested.yaml");
    std::fs::create_dir(root.path().join("CLASSIC Settings.yaml.commit.lock")).unwrap();
    let mut update = empty_user_settings_update();
    update.has_unsolved_logs_destination = true;
    update.has_unsolved_logs_destination_value = true;
    update.unsolved_logs_destination = "D:/CLASSIC/Unsolved".to_string();

    let error = match user_settings_commit_current(&root.path().display().to_string(), &update) {
        Ok(result) => panic!(
            "directory at lock path must fail commit, got status {:?}",
            result.status
        ),
        Err(error) => error,
    };

    assert!(
        error.starts_with("commit_lock_open_failed: "),
        "unexpected error: {error}"
    );
}

#[test]
fn test_user_settings_prepare_interactive_startup_bootstraps_fresh_root_once() {
    let root = tempfile::tempdir().unwrap();
    let root_string = root.path().display().to_string();
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    let ffi::InteractiveStartupSettingsDto {
        migration_status,
        migration_diagnostics,
        bootstrap_status,
        bootstrap_diagnostics,
        log_entries,
        snapshot: first_snapshot,
    } = user_settings_prepare_interactive_startup(&root_string);

    assert_eq!(migration_status, "not_required");
    assert!(migration_diagnostics.is_empty());
    assert_eq!(bootstrap_status, "bootstrapped");
    assert!(bootstrap_diagnostics.is_empty());
    assert_eq!(log_entries.len(), 1);
    assert_eq!(log_entries[0].level, "info");
    assert_eq!(
        log_entries[0].message,
        "Silent Startup Bootstrap created canonical CLASSIC Settings.yaml"
    );
    assert!(settings_path.exists());
    assert!(!root.path().join("CLASSIC Backup").exists());
    assert_eq!(first_snapshot.classification, "current");
    assert_eq!(first_snapshot.commit_eligibility, "eligible");
    assert!(first_snapshot.revision.starts_with("sha256:"));
    assert!(first_snapshot.diagnostics.is_empty());

    let second = user_settings_prepare_interactive_startup(&root_string);
    assert_eq!(second.migration_status, "not_required");
    assert_eq!(second.bootstrap_status, "not_required");
    assert!(second.bootstrap_diagnostics.is_empty());
    assert!(second.log_entries.is_empty());
    assert_eq!(second.snapshot.revision, first_snapshot.revision);
}

#[test]
fn test_user_settings_prepare_interactive_startup_migrates_legacy_before_bootstrap() {
    for (relative_path, fixture) in [
        ("CLASSIC Settings.yaml", "flat_classic_config.yaml"),
        (
            "CLASSIC Data/CLASSIC Settings.yaml",
            "previous_location_nested.yaml",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let legacy_path = root.path().join(relative_path);
        std::fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
        let original = std::fs::read(user_settings_fixture_path(fixture)).unwrap();
        std::fs::write(&legacy_path, &original).unwrap();

        let outcome = user_settings_prepare_interactive_startup(&root.path().display().to_string());

        assert_eq!(outcome.migration_status, "applied", "{fixture}");
        assert!(outcome.migration_diagnostics.is_empty(), "{fixture}");
        assert_eq!(outcome.log_entries.len(), 1, "{fixture}");
        assert_eq!(outcome.log_entries[0].level, "info", "{fixture}");
        assert_eq!(
            outcome.log_entries[0].message,
            "Silent Startup Migration migrated User Settings to canonical layout",
            "{fixture}"
        );
        let backups = migration_backup_files(root.path());
        assert_eq!(backups.len(), 1, "{fixture}");
        assert_eq!(std::fs::read(&backups[0]).unwrap(), original, "{fixture}");
        assert_eq!(outcome.bootstrap_status, "not_required", "{fixture}");
        assert!(outcome.bootstrap_diagnostics.is_empty(), "{fixture}");
        assert!(
            root.path().join("CLASSIC Settings.yaml").exists(),
            "{fixture}"
        );
        assert_eq!(outcome.snapshot.classification, "current", "{fixture}");
        assert_eq!(outcome.snapshot.commit_eligibility, "eligible", "{fixture}");
        assert!(
            outcome.snapshot.revision.starts_with("sha256:"),
            "{fixture}"
        );
    }
}

#[test]
fn test_user_settings_prepare_interactive_startup_leaves_degraded_documents_untouched() {
    for (fixture, expected_classification) in [
        ("malformed.yaml", "malformed"),
        ("newer_major_schema.yaml", "future_major"),
    ] {
        let root = tempfile::tempdir().unwrap();
        install_user_settings_fixture(root.path(), fixture);
        let settings_path = root.path().join("CLASSIC Settings.yaml");
        let original = std::fs::read(&settings_path).unwrap();

        let outcome = user_settings_prepare_interactive_startup(&root.path().display().to_string());

        assert_eq!(outcome.migration_status, "not_required", "{fixture}");
        assert!(outcome.migration_diagnostics.is_empty(), "{fixture}");
        assert_eq!(outcome.bootstrap_status, "not_required", "{fixture}");
        assert!(outcome.bootstrap_diagnostics.is_empty(), "{fixture}");
        assert!(outcome.log_entries.is_empty(), "{fixture}");
        assert_eq!(
            outcome.snapshot.classification, expected_classification,
            "{fixture}"
        );
        assert_eq!(
            outcome.snapshot.commit_eligibility, "blocked_untrusted",
            "{fixture}"
        );
        assert!(!outcome.snapshot.diagnostics.is_empty(), "{fixture}");
        assert_eq!(
            std::fs::read(&settings_path).unwrap(),
            original,
            "{fixture}"
        );
    }
}

#[test]
fn test_user_settings_prepare_interactive_startup_reports_failed_bootstrap_with_defaults() {
    let root = tempfile::tempdir().unwrap();
    let nonexistent = root.path().join("unwritable-missing-root");

    let outcome = user_settings_prepare_interactive_startup(&nonexistent.display().to_string());

    assert_eq!(outcome.migration_status, "not_required");
    assert!(outcome.migration_diagnostics.is_empty());
    assert_eq!(outcome.bootstrap_status, "failed");
    assert_eq!(outcome.bootstrap_diagnostics.len(), 1);
    assert!(!outcome.bootstrap_diagnostics[0].code.is_empty());
    assert!(!outcome.bootstrap_diagnostics[0].message.is_empty());
    assert_eq!(outcome.log_entries.len(), 1);
    assert_eq!(outcome.log_entries[0].level, "warning");
    assert!(
        outcome.log_entries[0]
            .message
            .starts_with("User Settings bootstrap failed ["),
        "unexpected failed bootstrap log message: {}",
        outcome.log_entries[0].message
    );
    assert!(!nonexistent.exists());

    let defaults = user_settings_gui_published_defaults();
    assert_eq!(outcome.snapshot.classification, "missing");
    assert_eq!(outcome.snapshot.revision, "missing");
    assert_eq!(
        outcome.snapshot.update_preferences.update_check_enabled,
        defaults.update_preferences.update_check_enabled
    );
    assert_eq!(
        outcome.snapshot.frontend_state.auto_switch_after_scan,
        defaults.frontend_state.auto_switch_after_scan
    );
}

#[test]
fn test_user_settings_prepare_interactive_startup_failed_migration_skips_bootstrap() {
    let root = tempfile::tempdir().unwrap();
    let legacy_path = root.path().join("CLASSIC Data/CLASSIC Settings.yaml");
    std::fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
    let original =
        std::fs::read(user_settings_fixture_path("previous_location_nested.yaml")).unwrap();
    std::fs::write(&legacy_path, &original).unwrap();
    std::fs::write(root.path().join("CLASSIC Backup"), b"blocking file").unwrap();

    let outcome = user_settings_prepare_interactive_startup(&root.path().display().to_string());

    assert_eq!(outcome.migration_status, "failed");
    assert_eq!(outcome.migration_diagnostics.len(), 1);
    assert!(!outcome.migration_diagnostics[0].code.is_empty());
    assert_eq!(outcome.log_entries.len(), 1);
    assert_eq!(outcome.log_entries[0].level, "warning");
    assert!(
        outcome.log_entries[0]
            .message
            .starts_with("User Settings migration failed ["),
        "unexpected failed migration log message: {}",
        outcome.log_entries[0].message
    );
    assert_eq!(outcome.bootstrap_status, "not_required");
    assert!(outcome.bootstrap_diagnostics.is_empty());
    assert!(!root.path().join("CLASSIC Settings.yaml").exists());
    assert_eq!(std::fs::read(&legacy_path).unwrap(), original);
    assert_eq!(outcome.snapshot.commit_eligibility, "requires_migration");
}

#[test]
fn test_user_settings_validation_metadata_projects_core_limit_and_ordered_options() {
    let ffi::UserSettingsValidationMetadataDto {
        max_concurrent_scans_max,
        game_version_options,
        update_source_options,
    } = user_settings_validation_metadata();

    assert_eq!(max_concurrent_scans_max, 32);
    assert_eq!(
        game_version_options
            .iter()
            .map(|ffi::UserSettingsOptionDto { token, label }| (token.as_str(), label.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("auto", "Auto"),
            ("Original", "Original"),
            ("NextGen", "NextGen"),
            ("AnniversaryEdition", "AnniversaryEdition"),
            ("VR", "VR"),
        ]
    );
    assert_eq!(
        update_source_options
            .iter()
            .map(|ffi::UserSettingsOptionDto { token, label }| (token.as_str(), label.as_str()))
            .collect::<Vec<_>>(),
        vec![("GitHub", "GitHub"), ("Both", "Both")]
    );
}

#[test]
fn test_user_settings_is_absolute_path_matches_cross_platform_core_rule() {
    for accepted in [
        "/",
        "/home/deck/.local/share/Steam/steamapps/compatdata/377160/pfx/drive_c/Unsolved",
        "C:/CLASSIC/Unsolved",
        r"D:\CLASSIC\Unsolved",
        r"\\server\share\Unsolved",
        "//server/share/Unsolved",
    ] {
        assert!(
            user_settings_is_absolute_path(accepted),
            "expected {accepted:?} to be accepted"
        );
    }

    for rejected in [
        "",
        "relative/unsolved",
        "./unsolved",
        "C:relative",
        r"\rooted",
    ] {
        assert!(
            !user_settings_is_absolute_path(rejected),
            "expected {rejected:?} to be rejected"
        );
    }
}
