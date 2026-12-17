use super::*;
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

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

#[test]
fn test_user_settings_migrate_if_required_bridge_applies_flat_migration_with_backup() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "flat_classic_config.yaml");
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let original = std::fs::read(&settings_path).unwrap();

    let outcome = user_settings_migrate_if_required(&root.path().display().to_string());

    assert_eq!(outcome.status, "applied");
    assert!(outcome.diagnostics.is_empty());
    assert_eq!(std::fs::read(&outcome.backup_path).unwrap(), original);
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

    let outcome = user_settings_migrate_if_required(&root.path().display().to_string());

    assert_eq!(outcome.status, "not_required");
    assert!(outcome.backup_path.is_empty());
    assert!(outcome.diagnostics.is_empty());
    assert_eq!(std::fs::read(&settings_path).unwrap(), original);
}

#[test]
fn test_user_settings_migrate_if_required_bridge_does_not_create_missing_document() {
    let root = tempfile::tempdir().unwrap();

    let outcome = user_settings_migrate_if_required(&root.path().display().to_string());

    assert_eq!(outcome.status, "not_required");
    assert!(!root.path().join("CLASSIC Settings.yaml").exists());
}

// ── YAML ops tests (pre-existing) ──────────────────────────────

/// Writes `content` to a fresh temporary YAML file for the load-then-read tests.
fn yaml_file(content: &str) -> NamedTempFile {
    let mut file = tempfile::Builder::new().suffix(".yaml").tempfile().unwrap();
    file.write_all(content.as_bytes()).unwrap();
    file.flush().unwrap();
    file
}

#[test]
fn test_yaml_ops_new() {
    let ops = yaml_ops_new();
    assert!(ops.doc.is_none());
}

#[test]
fn test_get_string_setting() {
    let file = yaml_file("game: Fallout4\n");
    let mut ops = yaml_ops_new();
    yaml_ops_load_file(&mut ops, file.path().to_str().unwrap()).unwrap();
    assert_eq!(yaml_ops_get_string(&ops, "game", "default"), "Fallout4");
}

#[test]
fn test_get_string_default_when_missing() {
    let file = yaml_file("other: value\n");
    let mut ops = yaml_ops_new();
    yaml_ops_load_file(&mut ops, file.path().to_str().unwrap()).unwrap();
    assert_eq!(yaml_ops_get_string(&ops, "game", "default"), "default");
}

#[test]
fn test_get_string_no_document() {
    let ops = yaml_ops_new();
    assert_eq!(yaml_ops_get_string(&ops, "game", "default"), "default");
}

#[test]
fn test_invalid_yaml_parse() {
    let mut ops = yaml_ops_new();
    let result = yaml_ops_load_file(&mut ops, "nonexistent_file_12345.yaml");
    assert!(result.is_err());
}

#[test]
fn test_user_settings_update_preferences_bridge_is_fail_closed_with_diagnostics() {
    let root = tempfile::tempdir().unwrap();
    let content = "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: invalid\n";
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), content).unwrap();

    let preferences = user_settings_open_update_preferences(&root.path().display().to_string());

    assert!(!preferences.update_check_enabled);
    assert_eq!(preferences.update_check_origin, "degraded_fallback");
    assert_eq!(preferences.source_location, "canonical");
    assert_eq!(preferences.classification, "current");
    assert!(preferences.has_schema_version);
    assert_eq!(preferences.schema_major, 1);
    assert_eq!(preferences.schema_minor, 0);
    assert_eq!(preferences.commit_eligibility, "eligible");
    assert_eq!(preferences.diagnostics.len(), 1);
    assert_eq!(preferences.diagnostics[0].code, "invalid_type_update_check");
    assert!(!preferences.diagnostics[0].message.is_empty());
    assert!(preferences.has_original_content);
    assert_eq!(preferences.original_content, content.as_bytes());
    assert!(preferences.revision.starts_with("sha256:"));
}

#[test]
fn test_user_settings_frontend_state_bridge_maps_canonical_fixture() {
    let root = tempfile::tempdir().expect("create temporary CLASSIC root");
    install_user_settings_fixture(root.path(), "gui_geometry.yaml");

    let frontend =
        user_settings_open_gui_settings(&root.path().display().to_string()).frontend_state;

    assert!(frontend.auto_switch_after_scan);
    assert_eq!(frontend.auto_switch_after_scan_origin, "document");
    assert_eq!(frontend.auto_refresh_interval_ms, 5_000);
    assert_eq!(frontend.auto_refresh_interval_ms_origin, "document");
    assert_eq!(frontend.window_geometry.len(), 4);
    assert_eq!(
        frontend
            .window_geometry
            .iter()
            .map(|geometry| geometry.tab.as_str())
            .collect::<Vec<_>>(),
        vec!["main_tab", "backups_tab", "articles_tab", "results_tab"]
    );

    let main = &frontend.window_geometry[0];
    assert_eq!((main.width, main.height, main.maximized), (705, 641, false));
    assert_eq!(main.width_origin, "document");
    assert_eq!(main.height_origin, "document");
    assert_eq!(main.maximized_origin, "document");

    let backups = &frontend.window_geometry[1];
    assert_eq!(
        (backups.width, backups.height, backups.maximized),
        (750, 580, false)
    );
    let articles = &frontend.window_geometry[2];
    assert_eq!(
        (articles.width, articles.height, articles.maximized),
        (550, 350, false)
    );
    let results = &frontend.window_geometry[3];
    assert_eq!(
        (results.width, results.height, results.maximized),
        (750, 450, true)
    );

    assert_eq!(frontend.tui_active_tab, 0);
    assert_eq!(frontend.tui_active_tab_origin, "default");
    assert_eq!(frontend.tui_results_panel_width, 30);
    assert_eq!(frontend.tui_results_panel_width_origin, "default");
    assert!(!frontend.tui_sort_ascending);
    assert_eq!(frontend.tui_sort_ascending_origin, "default");
    assert_eq!(frontend.classification, "current");
    assert!(frontend.revision.starts_with("sha256:"));
    assert_eq!(frontend.commit_eligibility, "eligible");
    assert!(frontend.diagnostics.is_empty());
}

#[test]
fn test_user_settings_frontend_state_bridge_preserves_invalid_fixture_fallbacks() {
    let root = tempfile::tempdir().expect("create temporary CLASSIC root");
    install_user_settings_fixture(root.path(), "invalid_known_values.yaml");

    let frontend =
        user_settings_open_gui_settings(&root.path().display().to_string()).frontend_state;
    let main = frontend
        .window_geometry
        .iter()
        .find(|geometry| geometry.tab == "main_tab")
        .expect("main-tab geometry");

    assert_eq!((main.width, main.height, main.maximized), (640, 500, false));
    assert_eq!(main.width_origin, "degraded_fallback");
    assert_eq!(main.height_origin, "document");
    assert_eq!(main.maximized_origin, "degraded_fallback");
    assert_eq!(frontend.auto_switch_after_scan_origin, "default");
    assert_eq!(frontend.auto_refresh_interval_ms_origin, "default");
    assert_eq!(frontend.tui_active_tab_origin, "default");
    assert_eq!(frontend.classification, "current");
    assert!(frontend.revision.starts_with("sha256:"));
    assert_eq!(frontend.commit_eligibility, "eligible");

    let diagnostic_codes = frontend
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
        window_geometry_updates: Vec::new(),
        has_tui_remembered_state: false,
        tui_active_tab: 0,
        tui_results_panel_width: 0,
        tui_sort_ascending: false,
        has_managed_game: false,
        managed_game: String::new(),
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
        has_papyrus_log_path: false,
        has_papyrus_log_path_value: false,
        papyrus_log_path: String::new(),
        has_fcx_mode: false,
        fcx_mode: false,
        has_simplify_logs: false,
        simplify_logs: false,
        has_show_statistics: false,
        show_statistics: false,
        has_formid_value_lookup: false,
        formid_value_lookup: false,
        has_formid_databases: false,
        formid_database_games: Vec::new(),
        formid_database_paths: Vec::new(),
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
fn test_user_settings_game_setup_snapshot_preserves_paths_origins_and_alias_diagnostics() {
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

    let snapshot = user_settings_open_game_setup_settings(&root.path().display().to_string());

    assert_eq!(snapshot.managed_game, "Fallout4VR");
    assert_eq!(snapshot.managed_game_origin, "document");
    assert_eq!(snapshot.game_version_selection, "VR");
    assert_eq!(snapshot.game_version_selection_origin, "document");
    assert!(snapshot.has_game_root);
    assert_eq!(snapshot.game_root, r"C:\Games\Fallout 4 VR");
    assert_eq!(snapshot.game_root_origin, "document");
    assert!(snapshot.has_game_executable);
    assert_eq!(snapshot.game_executable, "D:/Games/Fallout4VR.exe");
    assert_eq!(snapshot.game_executable_origin, "document");
    assert!(snapshot.has_documents_root);
    assert_eq!(
        snapshot.documents_root,
        "C:/Users/Test/Documents/My Games/Fallout4VR"
    );
    assert_eq!(snapshot.documents_root_origin, "document");
    assert!(snapshot.has_ini_folder);
    assert_eq!(
        snapshot.ini_folder,
        "C:/Users/Test/Documents/My Games/Fallout4VR"
    );
    assert_eq!(snapshot.ini_folder_origin, "document");
    assert!(snapshot.has_mods_root);
    assert_eq!(snapshot.mods_root, "E:/Canonical Mods");
    assert_eq!(snapshot.mods_root_origin, "document");
    assert!(snapshot.has_custom_scan_input);
    assert_eq!(snapshot.custom_scan_input, "G:/Canonical Crash Logs");
    assert_eq!(snapshot.custom_scan_input_origin, "document");
    assert!(snapshot.has_papyrus_log);
    assert_eq!(
        snapshot.papyrus_log,
        "C:/Users/Test/Documents/My Games/Fallout4VR/Logs/Script/Papyrus.0.log"
    );
    assert_eq!(snapshot.papyrus_log_origin, "document");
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
fn test_user_settings_crash_log_scan_snapshot_is_typed_and_preserves_origins() {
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

    let snapshot =
        user_settings_open_gui_settings(&root.path().display().to_string()).crash_log_scan;

    assert!(snapshot.fcx_mode);
    assert_eq!(snapshot.fcx_mode_origin, "document");
    assert!(!snapshot.simplify_logs);
    assert_eq!(snapshot.simplify_logs_origin, "document");
    assert!(snapshot.show_statistics);
    assert!(snapshot.formid_value_lookup);
    assert_eq!(snapshot.formid_database_games, vec!["Fallout4"]);
    assert_eq!(snapshot.formid_database_paths.len(), 2);
    assert_eq!(snapshot.formid_database_paths[0].game, "Fallout4");
    assert_eq!(
        snapshot.formid_database_paths[0].path,
        "databases/Fallout4.db"
    );
    assert_eq!(snapshot.formid_databases_origin, "document");
    assert!(!snapshot.move_unsolved_logs);
    assert!(snapshot.has_unsolved_logs_destination);
    assert_eq!(snapshot.unsolved_logs_destination, "D:/CLASSIC/Unsolved");
    assert!(snapshot.has_custom_scan_input);
    assert_eq!(snapshot.custom_scan_input, "E:/Crash Logs");
    assert_eq!(snapshot.game_version_selection, "NextGen");
    assert_eq!(snapshot.game_version_selection_origin, "document");
    assert_eq!(snapshot.max_concurrent_scans, 6);
    assert_eq!(snapshot.max_concurrent_scans_origin, "document");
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
fn test_user_settings_vr_formid_save_reports_the_legacy_key_removal_in_preview_and_commit() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "vr_shared_and_legacy_formid_databases.yaml");
    let root_string = root.path().display().to_string();
    let mut update = empty_user_settings_update();
    update.has_formid_database_save = true;
    update.formid_database_save_game = "Fallout4VR".to_string();
    update.formid_database_save_paths = vec!["D:/VR.db".to_string()];

    let preview = user_settings_preview_update(&root_string, &update);

    assert!(preview.accepted);
    let rows = preview
        .formid_database_paths
        .iter()
        .map(|row| (row.game.as_str(), row.path.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        vec![
            ("Fallout4", "D:/VR.db"),
            ("Skyrim", "databases/Skyrim FormIDs.db")
        ]
    );
    let codes = |diagnostics: &[ffi::UserSettingsUpdateDiagnosticDto]| {
        diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.field_path.clone(), diagnostic.code.clone()))
            .collect::<Vec<_>>()
    };
    let expected = vec![(
        "/CLASSIC_Settings/FormID Databases".to_string(),
        "legacy_formid_databases_key_removed".to_string(),
    )];
    assert_eq!(codes(&preview.diagnostics), expected);

    let committed =
        user_settings_commit_update(&root_string, &preview.base_revision, &update).unwrap();

    assert_eq!(committed.status, "committed");
    assert_eq!(codes(&committed.diagnostics), expected);
    let reopened = user_settings_open_gui_settings(&root_string).crash_log_scan;
    assert_eq!(reopened.formid_database_games, vec!["Fallout4", "Skyrim"]);
}

#[test]
fn test_user_settings_gui_snapshot_opens_every_typed_group_at_one_revision() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "canonical_current_nested.yaml");

    let snapshot = user_settings_open_gui_settings(&root.path().display().to_string());

    assert_eq!(snapshot.update_preferences.update_source, "GitHub");
    assert!(snapshot.frontend_state.auto_switch_after_scan);
    assert_eq!(
        snapshot.update_preferences.revision,
        snapshot.crash_log_scan.revision
    );
    assert_eq!(
        snapshot.crash_log_scan.revision,
        snapshot.game_setup.revision
    );
    assert_eq!(
        snapshot.game_setup.revision,
        snapshot.frontend_state.revision
    );
}

#[test]
fn test_user_settings_gui_published_defaults_do_not_require_a_root() {
    let defaults = user_settings_gui_published_defaults();

    assert_eq!(defaults.update_preferences.classification, "missing");
    assert_eq!(defaults.update_preferences.revision, "missing");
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
    let mut update = empty_user_settings_update();
    update.has_update_source = true;
    update.update_source = "Both".to_string();
    update.has_auto_switch_after_scan = true;
    update.auto_switch_after_scan = false;

    let preview = user_settings_preview_update(&root_string, &update);

    assert!(preview.accepted);
    assert_eq!(
        preview
            .accepted_fields
            .iter()
            .map(|field| (field.field_path.as_str(), field.value_kind.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("/CLASSIC_Settings/Update Source", "string"),
            ("/UI/preferences/auto_switch_after_scan", "bool"),
        ]
    );
    let committed =
        user_settings_commit_update(&root_string, &preview.base_revision, &update).unwrap();
    assert_eq!(committed.status, "committed");

    let reopened = user_settings_open_gui_settings(&root_string);
    assert_eq!(reopened.update_preferences.update_source, "Both");
    assert!(!reopened.frontend_state.auto_switch_after_scan);
}

#[test]
fn test_user_settings_tui_remembered_state_round_trips_as_one_transition() {
    let root = tempfile::tempdir().unwrap();
    install_user_settings_fixture(root.path(), "unknown_entries.yaml");
    let root_string = root.path().display().to_string();
    let mut update = empty_user_settings_update();
    update.has_tui_remembered_state = true;
    update.tui_active_tab = 2;
    update.tui_results_panel_width = 42;
    update.tui_sort_ascending = true;

    let preview = user_settings_preview_update(&root_string, &update);

    assert!(preview.accepted);
    assert_eq!(
        preview
            .accepted_fields
            .iter()
            .map(|field| {
                (
                    field.field_path.as_str(),
                    field.value_kind.as_str(),
                    field.bool_value,
                    field.u32_value,
                )
            })
            .collect::<Vec<_>>(),
        vec![
            ("/UI/tui/active_tab", "u32", false, 2),
            ("/UI/tui/results_panel_width", "u32", false, 42),
            ("/UI/tui/sort_ascending", "bool", true, 0),
        ]
    );

    let committed =
        user_settings_commit_update(&root_string, &preview.base_revision, &update).unwrap();
    assert_eq!(committed.status, "committed");

    let reopened = user_settings_open_gui_settings(&root_string).frontend_state;
    assert_eq!(reopened.tui_active_tab, 2);
    assert_eq!(reopened.tui_results_panel_width, 42);
    assert!(reopened.tui_sort_ascending);
}

#[test]
fn test_user_settings_window_geometry_update_round_trips_with_canonical_fields() {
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
    let mut update = empty_user_settings_update();
    update.window_geometry_updates = vec![ffi::UserSettingsWindowGeometryUpdateDto {
        tab: "results_tab".to_string(),
        maximized: true,
        width: 1280,
        height: 720,
    }];

    let preview = user_settings_preview_update(&root_string, &update);

    assert!(preview.accepted);
    assert!(preview.diagnostics.is_empty());
    assert_eq!(
        preview
            .accepted_fields
            .iter()
            .map(|field| {
                (
                    field.field_path.as_str(),
                    field.value_kind.as_str(),
                    field.bool_value,
                    field.u32_value,
                )
            })
            .collect::<Vec<_>>(),
        vec![
            ("/UI/window_geometry/results_tab/maximized", "bool", true, 0,),
            ("/UI/window_geometry/results_tab/width", "u32", false, 1280,),
            ("/UI/window_geometry/results_tab/height", "u32", false, 720,),
        ]
    );

    let committed =
        user_settings_commit_update(&root_string, &preview.base_revision, &update).unwrap();
    assert_eq!(committed.status, "committed");

    let reopened = user_settings_open_gui_settings(&root_string).frontend_state;
    let results = reopened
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
fn test_user_settings_window_geometry_update_rejects_unknown_tab_token() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let content = "schema_version: \"1.0\"\nCLASSIC_Settings: {}\n";
    std::fs::write(&settings_path, content).unwrap();
    let root_string = root.path().display().to_string();
    let revision = user_settings_open_gui_settings(&root_string)
        .frontend_state
        .revision;
    let mut update = empty_user_settings_update();
    update.window_geometry_updates = vec![ffi::UserSettingsWindowGeometryUpdateDto {
        tab: "settings_dialog".to_string(),
        maximized: false,
        width: 800,
        height: 600,
    }];

    let preview = user_settings_preview_update(&root_string, &update);

    assert!(!preview.accepted);
    assert_eq!(preview.diagnostics.len(), 1);
    assert_eq!(preview.diagnostics[0].field_path, "/UI/window_geometry");
    assert_eq!(preview.diagnostics[0].code, "invalid_enum_gui_window");
    let committed = user_settings_commit_update(&root_string, &revision, &update).unwrap();
    assert_eq!(committed.status, "rejected");
    assert_eq!(committed.diagnostics[0].code, "invalid_enum_gui_window");
    assert_eq!(std::fs::read(&settings_path).unwrap(), content.as_bytes());
}

#[test]
fn test_user_settings_window_geometry_update_preserves_dimension_diagnostics() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let content = "schema_version: \"1.0\"\nCLASSIC_Settings: {}\n";
    std::fs::write(&settings_path, content).unwrap();
    let mut update = empty_user_settings_update();
    update.window_geometry_updates = vec![ffi::UserSettingsWindowGeometryUpdateDto {
        tab: "main_tab".to_string(),
        maximized: false,
        width: 0,
        height: -1,
    }];

    let preview = user_settings_preview_update(&root.path().display().to_string(), &update);

    assert!(!preview.accepted);
    assert_eq!(
        preview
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
}

#[test]
fn test_user_settings_update_preview_maps_all_game_setup_fields() {
    let root = tempfile::tempdir().unwrap();
    let content = "schema_version: \"1.0\"\nCLASSIC_Settings: {}\n";
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), content).unwrap();
    let mut update = empty_user_settings_update();
    update.has_managed_game = true;
    update.managed_game = "Fallout4VR".to_string();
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
    update.has_papyrus_log_path = true;
    update.has_papyrus_log_path_value = true;
    update.papyrus_log_path =
        "C:/Users/Test/Documents/My Games/Fallout4VR/Logs/Script/Papyrus.0.log".to_string();

    let preview = user_settings_preview_update(&root.path().display().to_string(), &update);

    assert!(preview.accepted);
    assert!(preview.diagnostics.is_empty());
    assert_eq!(
        preview
            .accepted_fields
            .iter()
            .map(|field| (field.field_path.as_str(), field.value_kind.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("/CLASSIC_Settings/Managed Game", "string"),
            ("/CLASSIC_Settings/Game Folder Path", "optional_string"),
            ("/CLASSIC_Settings/Game EXE Path", "optional_string"),
            ("/CLASSIC_Settings/Documents Folder Path", "optional_string"),
            ("/CLASSIC_Settings/INI Folder Path", "optional_string"),
            ("/CLASSIC_Settings/MODS Folder Path", "optional_string"),
            ("/CLASSIC_Settings/Papyrus Log Path", "optional_string"),
        ]
    );
    assert_eq!(preview.accepted_fields[0].string_value, "Fallout4VR");
    assert_eq!(
        preview
            .accepted_fields
            .iter()
            .skip(1)
            .map(|field| field.string_value.as_str())
            .collect::<Vec<_>>(),
        vec![
            r"C:\Games\Fallout 4 VR",
            "D:/Games/Fallout4VR.exe",
            "C:/Users/Test/Documents/My Games/Fallout4VR",
            "C:/Users/Test/Documents/My Games/Fallout4VR",
            "E:/Mod Staging/Fallout4VR",
            "C:/Users/Test/Documents/My Games/Fallout4VR/Logs/Script/Papyrus.0.log",
        ]
    );
    assert!(
        preview
            .accepted_fields
            .iter()
            .all(|field| field.has_string_value)
    );
}

#[test]
fn test_user_settings_bootstrap_preview_is_explicit_and_does_not_write() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let update = empty_user_settings_update();

    let preview = user_settings_preview_bootstrap(&root.path().display().to_string(), &update);

    assert!(preview.accepted);
    assert_eq!(preview.base_revision, "missing");
    assert!(preview.diagnostics.is_empty());
    assert!(
        !settings_path.exists(),
        "previewing the explicit bootstrap must not create User Settings"
    );
}

#[test]
fn test_user_settings_bootstrap_preview_commits_only_through_explicit_bootstrap_seam() {
    let root = tempfile::tempdir().unwrap();
    let root_string = root.path().display().to_string();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let update = empty_user_settings_update();
    let preview = user_settings_preview_bootstrap(&root_string, &update);
    assert!(preview.accepted);

    let ordinary =
        user_settings_commit_update(&root_string, &preview.base_revision, &update).unwrap();
    assert_eq!(ordinary.status, "rejected");
    assert!(
        !settings_path.exists(),
        "ordinary commit must not create missing User Settings"
    );

    let committed =
        user_settings_commit_bootstrap(&root_string, &preview.base_revision, &update).unwrap();

    assert_eq!(committed.status, "committed");
    assert!(committed.revision.starts_with("sha256:"));
    let content = std::fs::read_to_string(settings_path).expect("bootstrapped User Settings");
    assert!(
        content.contains("schema_version: '1.0'") || content.contains("schema_version: \"1.0\"")
    );
    assert!(
        content.contains("CLASSIC_Settings:"),
        "bootstrap commit should render Rust-owned published defaults"
    );
}

#[test]
fn test_user_settings_update_preview_accepts_only_requested_fields_without_writing() {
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
    let mut update = empty_user_settings_update();
    update.has_fcx_mode = true;
    update.fcx_mode = true;
    update.has_formid_databases = true;
    update.formid_database_games = vec!["Fallout4".to_string()];
    update.formid_database_paths = vec![ffi::FormIdDatabasePathDto {
        game: "Fallout4".to_string(),
        path: "databases/Replacement.db".to_string(),
    }];
    update.has_game_version_selection = true;
    update.game_version_selection = "Original".to_string();
    update.has_max_concurrent_scans = true;
    update.max_concurrent_scans = 8;

    let preview = user_settings_preview_update(&root.path().display().to_string(), &update);

    assert!(preview.accepted);
    assert!(preview.base_revision.starts_with("sha256:"));
    assert!(preview.diagnostics.is_empty());
    assert_eq!(preview.accepted_fields.len(), 4);
    assert_eq!(
        preview
            .accepted_fields
            .iter()
            .map(|field| field.field_path.as_str())
            .collect::<Vec<_>>(),
        vec![
            "/CLASSIC_Settings/Game Version",
            "/CLASSIC_Settings/FCX Mode",
            "/CLASSIC_Settings/FormID Databases",
            "/CLASSIC_Settings/Max Concurrent Scans",
        ]
    );
    assert_eq!(preview.accepted_fields[0].value_kind, "string");
    assert_eq!(preview.accepted_fields[0].string_value, "Original");
    assert_eq!(preview.accepted_fields[1].value_kind, "bool");
    assert!(preview.accepted_fields[1].bool_value);
    assert_eq!(preview.accepted_fields[2].value_kind, "formid_databases");
    assert_eq!(preview.formid_database_games, vec!["Fallout4"]);
    assert_eq!(preview.formid_database_paths.len(), 1);
    assert_eq!(preview.formid_database_paths[0].game, "Fallout4");
    assert_eq!(
        preview.formid_database_paths[0].path,
        "databases/Replacement.db"
    );
    assert_eq!(preview.accepted_fields[3].value_kind, "u32");
    assert_eq!(preview.accepted_fields[3].u32_value, 8);
    assert_eq!(std::fs::read(&settings_path).unwrap(), content.as_bytes());
}

#[test]
fn test_user_settings_update_preview_rejects_all_fields_with_specific_diagnostics() {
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

    let preview = user_settings_preview_update(&root.path().display().to_string(), &update);

    assert!(!preview.accepted);
    assert!(preview.base_revision.is_empty());
    assert!(preview.accepted_fields.is_empty());
    assert_eq!(preview.diagnostics.len(), 3);
    assert_eq!(
        preview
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
        preview
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.has_field_path)
    );
    assert_eq!(std::fs::read(&settings_path).unwrap(), content.as_bytes());
}

#[test]
fn test_user_settings_commit_update_requires_the_accepted_base_revision() {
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
    let preview = user_settings_preview_update(&root_string, &update);
    assert!(preview.accepted);

    let committed =
        user_settings_commit_update(&root_string, &preview.base_revision, &update).unwrap();

    assert_eq!(committed.status, "committed");
    assert!(committed.revision.starts_with("sha256:"));
    assert!(committed.diagnostics.is_empty());

    let stale = user_settings_commit_update(&root_string, &preview.base_revision, &update).unwrap();

    assert_eq!(stale.status, "conflict");
    assert_eq!(stale.expected_revision, preview.base_revision);
    assert_eq!(stale.actual_revision, committed.revision);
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
    assert!(bootstrapped.revision.starts_with("sha256:"));
    assert!(bootstrapped.expected_revision.is_empty());
    assert!(bootstrapped.actual_revision.is_empty());
    assert!(bootstrapped.diagnostics.is_empty());
    let after_bootstrap = user_settings_open_gui_settings(&missing_root_str).crash_log_scan;
    assert_eq!(after_bootstrap.classification, "current");
    assert_eq!(after_bootstrap.revision, bootstrapped.revision);
    assert!(after_bootstrap.has_unsolved_logs_destination);
    assert_eq!(
        after_bootstrap.unsolved_logs_destination,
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

    let patched = user_settings_commit_current(&existing_root_str, &set_update).unwrap();
    assert_eq!(patched.status, "committed");
    assert!(patched.revision.starts_with("sha256:"));
    let after_patch = user_settings_open_gui_settings(&existing_root_str).crash_log_scan;
    assert!(after_patch.has_unsolved_logs_destination);
    assert_eq!(
        after_patch.unsolved_logs_destination,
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
    assert!(committed.revision.starts_with("sha256:"));
    assert_eq!(committed.diagnostics.len(), 1);
    assert_eq!(
        committed.diagnostics[0].code,
        "legacy_formid_databases_key_removed"
    );
    assert_eq!(
        committed.diagnostics[0].field_path,
        "/CLASSIC_Settings/FormID Databases"
    );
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

    // Invalid bridge-level geometry tab token is rejected without touching disk.
    let mut bad_geom = empty_user_settings_update();
    bad_geom
        .window_geometry_updates
        .push(ffi::UserSettingsWindowGeometryUpdateDto {
            tab: "unknown_tab".to_string(),
            maximized: false,
            width: 800,
            height: 600,
        });
    let rejected_geom =
        user_settings_commit_current(&invalid_root.path().display().to_string(), &bad_geom)
            .unwrap();
    assert_eq!(rejected_geom.status, "rejected");
    assert_eq!(rejected_geom.diagnostics.len(), 1);
    assert_eq!(rejected_geom.diagnostics[0].code, "invalid_enum_gui_window");
    assert!(!invalid_root.path().join("CLASSIC Settings.yaml").exists());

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

    let first = user_settings_prepare_interactive_startup(&root_string);

    assert_eq!(first.migration_status, "not_required");
    assert!(first.migration_backup_path.is_empty());
    assert!(first.migration_diagnostics.is_empty());
    assert_eq!(first.bootstrap_status, "bootstrapped");
    assert!(first.bootstrap_revision.starts_with("sha256:"));
    assert!(first.bootstrap_diagnostics.is_empty());
    assert!(settings_path.exists());
    assert_eq!(
        first.snapshot.update_preferences.source_location,
        "canonical"
    );
    assert_eq!(first.snapshot.update_preferences.classification, "current");
    assert_eq!(
        first.snapshot.update_preferences.commit_eligibility,
        "eligible"
    );
    assert_eq!(
        first.snapshot.update_preferences.revision,
        first.bootstrap_revision
    );
    assert!(first.snapshot.update_preferences.diagnostics.is_empty());

    let second = user_settings_prepare_interactive_startup(&root_string);
    assert_eq!(second.migration_status, "not_required");
    assert_eq!(second.bootstrap_status, "not_required");
    assert!(second.bootstrap_revision.is_empty());
    assert!(second.bootstrap_diagnostics.is_empty());
    assert_eq!(
        second.snapshot.update_preferences.revision,
        first.bootstrap_revision
    );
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
        assert_eq!(
            std::fs::read(&outcome.migration_backup_path).unwrap(),
            original,
            "{fixture}"
        );
        assert_eq!(outcome.bootstrap_status, "not_required", "{fixture}");
        assert!(outcome.bootstrap_revision.is_empty(), "{fixture}");
        assert!(outcome.bootstrap_diagnostics.is_empty(), "{fixture}");
        assert_eq!(
            outcome.snapshot.update_preferences.source_location, "canonical",
            "{fixture}"
        );
        assert_eq!(
            outcome.snapshot.update_preferences.classification, "current",
            "{fixture}"
        );
        assert_eq!(
            outcome.snapshot.update_preferences.commit_eligibility, "eligible",
            "{fixture}"
        );
        assert!(
            outcome
                .snapshot
                .update_preferences
                .revision
                .starts_with("sha256:"),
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
        assert_eq!(
            outcome.snapshot.update_preferences.classification, expected_classification,
            "{fixture}"
        );
        assert_eq!(
            outcome.snapshot.update_preferences.commit_eligibility, "blocked_untrusted",
            "{fixture}"
        );
        assert!(
            !outcome.snapshot.update_preferences.diagnostics.is_empty(),
            "{fixture}"
        );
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
    assert!(outcome.bootstrap_revision.is_empty());
    assert_eq!(outcome.bootstrap_diagnostics.len(), 1);
    assert!(!outcome.bootstrap_diagnostics[0].code.is_empty());
    assert!(!outcome.bootstrap_diagnostics[0].message.is_empty());
    assert!(!nonexistent.exists());

    let defaults = user_settings_gui_published_defaults();
    assert_eq!(
        outcome.snapshot.update_preferences.classification,
        "missing"
    );
    assert_eq!(outcome.snapshot.update_preferences.revision, "missing");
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
    assert!(outcome.migration_backup_path.is_empty());
    assert_eq!(outcome.migration_diagnostics.len(), 1);
    assert!(!outcome.migration_diagnostics[0].code.is_empty());
    assert_eq!(outcome.bootstrap_status, "not_required");
    assert!(outcome.bootstrap_diagnostics.is_empty());
    assert!(!root.path().join("CLASSIC Settings.yaml").exists());
    assert_eq!(std::fs::read(&legacy_path).unwrap(), original);
    assert_eq!(
        outcome.snapshot.update_preferences.commit_eligibility,
        "requires_migration"
    );
}
