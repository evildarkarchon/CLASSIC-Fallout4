//! Behavioral checks for non-persisting User Settings Update previews.

use classic_shared_core::GameId;
use classic_user_settings_core::{
    GameVersionSelection, GuiWindow, UpdateSource, UserSettings, UserSettingsUpdate,
    UserSettingsUpdateField, UserSettingsUpdatePreview,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Returns a checked-in compatibility fixture through the repository root.
fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/fixtures/user_settings_compatibility")
        .join(name)
}

/// Copies one compatibility fixture to the canonical User Settings path.
fn install_fixture(root: &Path, fixture: &str) -> PathBuf {
    let destination = root.join("CLASSIC Settings.yaml");
    std::fs::copy(fixture_path(fixture), &destination).unwrap();
    destination
}

#[test]
fn ordinary_update_preview_rejects_a_missing_document_without_creating_it() {
    let root = tempfile::tempdir().unwrap();
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(UserSettingsUpdate::new().with_update_check(false));

    let UserSettingsUpdatePreview::Rejected(diagnostics) = preview else {
        panic!("a missing document must require the explicit bootstrap path");
    };
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].field_path(), None);
    assert_eq!(diagnostics[0].code(), "update_base_requires_bootstrap");
    assert!(!root.path().join("CLASSIC Settings.yaml").exists());
}

#[test]
fn bootstrap_preview_only_accepts_a_missing_trusted_snapshot() {
    let missing_root = tempfile::tempdir().unwrap();
    let missing = UserSettings::open(missing_root.path());
    let missing_preview =
        missing.preview_bootstrap(UserSettingsUpdate::new().with_update_check(false));
    let UserSettingsUpdatePreview::Accepted(accepted) = missing_preview else {
        panic!("a missing trusted snapshot should produce an accepted bootstrap preview");
    };
    assert!(matches!(
        accepted.fields(),
        [UserSettingsUpdateField::UpdateCheck(false)]
    ));
    assert!(!missing_root.path().join("CLASSIC Settings.yaml").exists());

    let current_root = tempfile::tempdir().unwrap();
    install_fixture(current_root.path(), "canonical_current_nested.yaml");
    let current = UserSettings::open(current_root.path());
    let UserSettingsUpdatePreview::Rejected(current_diagnostics) =
        current.preview_bootstrap(UserSettingsUpdate::new())
    else {
        panic!("an existing document must not be overwritten through bootstrap");
    };
    assert_eq!(current_diagnostics.len(), 1);
    assert_eq!(current_diagnostics[0].code(), "bootstrap_base_not_missing");

    let malformed_root = tempfile::tempdir().unwrap();
    std::fs::write(
        malformed_root.path().join("CLASSIC Settings.yaml"),
        "CLASSIC_Settings: [\n",
    )
    .unwrap();
    let malformed = UserSettings::open(malformed_root.path());
    let UserSettingsUpdatePreview::Rejected(malformed_diagnostics) =
        malformed.preview_bootstrap(UserSettingsUpdate::new())
    else {
        panic!("an untrusted source must not be replaced through bootstrap");
    };
    assert_eq!(malformed_diagnostics.len(), 1);
    assert_eq!(
        malformed_diagnostics[0].code(),
        "bootstrap_base_not_missing"
    );
}

#[test]
fn preview_accepts_a_multi_field_update_without_changing_unknown_entries_or_snapshot_values() {
    let root = tempfile::tempdir().unwrap();
    let path = install_fixture(root.path(), "unknown_entries.yaml");
    let bytes_before = std::fs::read(&path).unwrap();
    let modified_before = std::fs::metadata(&path).unwrap().modified().unwrap();
    let settings = UserSettings::open(root.path());
    let update = UserSettingsUpdate::new()
        .with_update_check(false)
        .with_max_concurrent_scans(4);

    let preview = settings.preview_update(update);

    let UserSettingsUpdatePreview::Accepted(accepted) = preview else {
        panic!("valid requested fields should produce one accepted preview");
    };
    assert_eq!(accepted.base_revision(), settings.revision());
    assert_eq!(
        accepted.fields(),
        &[
            UserSettingsUpdateField::UpdateCheck(false),
            UserSettingsUpdateField::MaxConcurrentScans(4),
        ]
    );
    assert_eq!(
        accepted
            .fields()
            .iter()
            .map(UserSettingsUpdateField::canonical_path)
            .collect::<Vec<_>>(),
        vec![
            "/CLASSIC_Settings/Update Check",
            "/CLASSIC_Settings/Max Concurrent Scans",
        ]
    );
    assert!(settings.update_preferences().update_check());
    assert_eq!(settings.crash_log_scan_settings().max_concurrent_scans(), 0);
    assert_eq!(settings.original_bytes(), Some(bytes_before.as_slice()));
    assert_eq!(std::fs::read(&path).unwrap(), bytes_before);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified_before
    );
}

#[test]
fn preview_accepts_a_typed_update_source_without_persisting_it() {
    let root = tempfile::tempdir().unwrap();
    let path = install_fixture(root.path(), "canonical_current_nested.yaml");
    let bytes_before = std::fs::read(&path).unwrap();
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(UserSettingsUpdate::new().with_update_source("Both"));

    let UserSettingsUpdatePreview::Accepted(accepted) = preview else {
        panic!("a supported update source should produce an accepted preview");
    };
    assert_eq!(
        accepted.fields(),
        &[UserSettingsUpdateField::UpdateSource(UpdateSource::Both)]
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes_before);
}

#[test]
fn preview_accepts_the_frontend_auto_switch_preference_without_persisting_it() {
    let root = tempfile::tempdir().unwrap();
    let path = install_fixture(root.path(), "canonical_current_nested.yaml");
    let bytes_before = std::fs::read(&path).unwrap();
    let settings = UserSettings::open(root.path());

    let preview =
        settings.preview_update(UserSettingsUpdate::new().with_auto_switch_after_scan(false));

    let UserSettingsUpdatePreview::Accepted(accepted) = preview else {
        panic!("the frontend auto-switch preference should produce an accepted preview");
    };
    assert_eq!(
        accepted.fields(),
        &[UserSettingsUpdateField::AutoSwitchAfterScan(false)]
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes_before);
}

#[test]
fn preview_accepts_one_typed_gui_window_geometry_transition_without_persisting_it() {
    let root = tempfile::tempdir().unwrap();
    let path = install_fixture(root.path(), "canonical_current_nested.yaml");
    let bytes_before = std::fs::read(&path).unwrap();
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(UserSettingsUpdate::new().with_window_geometry(
        GuiWindow::Results,
        true,
        1280,
        720,
    ));

    let UserSettingsUpdatePreview::Accepted(accepted) = preview else {
        panic!("a valid typed GUI geometry transition should produce an accepted preview");
    };
    assert_eq!(
        accepted.fields(),
        &[
            UserSettingsUpdateField::WindowMaximized(GuiWindow::Results, true),
            UserSettingsUpdateField::WindowWidth(GuiWindow::Results, 1280),
            UserSettingsUpdateField::WindowHeight(GuiWindow::Results, 720),
        ]
    );
    assert_eq!(
        accepted
            .fields()
            .iter()
            .map(UserSettingsUpdateField::canonical_path)
            .collect::<Vec<_>>(),
        vec![
            "/UI/window_geometry/results_tab/maximized",
            "/UI/window_geometry/results_tab/width",
            "/UI/window_geometry/results_tab/height",
        ]
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes_before);
}

#[test]
fn preview_rejects_non_positive_gui_window_dimensions_as_one_update() {
    let root = tempfile::tempdir().unwrap();
    install_fixture(root.path(), "canonical_current_nested.yaml");
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(UserSettingsUpdate::new().with_window_geometry(
        GuiWindow::Main,
        false,
        0,
        -1,
    ));

    let UserSettingsUpdatePreview::Rejected(diagnostics) = preview else {
        panic!("invalid GUI dimensions must reject the complete geometry transition");
    };
    assert_eq!(
        diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.field_path(), diagnostic.code()))
            .collect::<Vec<_>>(),
        vec![
            (
                Some("/UI/window_geometry/main_tab/width"),
                "invalid_range_gui_geometry_width",
            ),
            (
                Some("/UI/window_geometry/main_tab/height"),
                "invalid_range_gui_geometry_height",
            ),
        ]
    );
}

#[test]
fn preview_rejects_all_requested_fields_as_one_unit_with_field_specific_diagnostics() {
    let root = tempfile::tempdir().unwrap();
    let path = install_fixture(root.path(), "invalid_known_values.yaml");
    let bytes_before = std::fs::read(&path).unwrap();
    let settings = UserSettings::open(root.path());
    let update = UserSettingsUpdate::new()
        .with_update_check(true)
        .with_managed_game("Future Game")
        .with_game_version_selection("Future")
        .with_game_root(Some("relative/game".to_string()))
        .with_game_executable(Some("relative/game.exe".to_string()))
        .with_documents_root(Some("relative/documents".to_string()))
        .with_ini_folder(Some("relative/ini".to_string()))
        .with_mods_folder(Some("relative/mods".to_string()))
        .with_papyrus_log_path(Some("relative/Papyrus.0.log".to_string()))
        .with_max_concurrent_scans(-9);

    let preview = settings.preview_update(update);

    let UserSettingsUpdatePreview::Rejected(diagnostics) = preview else {
        panic!("one invalid requested field must prevent a partial accepted preview");
    };
    assert_eq!(
        diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.field_path(), diagnostic.code()))
            .collect::<Vec<_>>(),
        vec![
            (
                Some("/CLASSIC_Settings/Managed Game"),
                "invalid_enum_managed_game",
            ),
            (
                Some("/CLASSIC_Settings/Game Version"),
                "invalid_enum_game_version",
            ),
            (
                Some("/CLASSIC_Settings/Game Folder Path"),
                "invalid_path_game_root",
            ),
            (
                Some("/CLASSIC_Settings/Game EXE Path"),
                "invalid_path_game_executable",
            ),
            (
                Some("/CLASSIC_Settings/Documents Folder Path"),
                "invalid_path_documents_root",
            ),
            (
                Some("/CLASSIC_Settings/INI Folder Path"),
                "invalid_path_ini_folder",
            ),
            (
                Some("/CLASSIC_Settings/MODS Folder Path"),
                "invalid_path_mods_folder",
            ),
            (
                Some("/CLASSIC_Settings/Papyrus Log Path"),
                "invalid_path_papyrus_log",
            ),
            (
                Some("/CLASSIC_Settings/Max Concurrent Scans"),
                "invalid_range_max_concurrent_scans",
            ),
        ]
    );
    assert_eq!(settings.original_bytes(), Some(bytes_before.as_slice()));
    assert_eq!(std::fs::read(path).unwrap(), bytes_before);
}

#[test]
fn preview_does_not_include_or_repair_an_unrelated_conflicting_alias() {
    let root = tempfile::tempdir().unwrap();
    let path = install_fixture(root.path(), "canonical_alias_conflict.yaml");
    let bytes_before = std::fs::read(&path).unwrap();
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(UserSettingsUpdate::new().with_max_concurrent_scans(4));

    let UserSettingsUpdatePreview::Accepted(accepted) = preview else {
        panic!("an unrelated alias conflict must not reject a valid requested field");
    };
    assert_eq!(
        accepted.fields(),
        &[UserSettingsUpdateField::MaxConcurrentScans(4)]
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes_before);
}

#[test]
fn preview_carries_every_requested_scan_field_without_normalizing_values() {
    let root = tempfile::tempdir().unwrap();
    let path = install_fixture(root.path(), "canonical_current_nested.yaml");
    let bytes_before = std::fs::read(&path).unwrap();
    let settings = UserSettings::open(root.path());
    let databases = BTreeMap::from([(
        "Fallout4".to_string(),
        vec!["databases/custom.db".to_string()],
    )]);
    let update = UserSettingsUpdate::new()
        .with_game_version_selection("VR")
        .with_fcx_mode(true)
        .with_simplify_logs(true)
        .with_show_statistics(true)
        .with_formid_value_lookup(true)
        .with_formid_databases(databases.clone())
        .with_move_unsolved_logs(false)
        .with_unsolved_logs_destination(Some("C:/CLASSIC/Unsolved".to_string()))
        .with_custom_scan_input(Some("D:/Crash Logs".to_string()))
        .with_max_concurrent_scans(8);

    let UserSettingsUpdatePreview::Accepted(accepted) = settings.preview_update(update) else {
        panic!("canonical scan values should produce an accepted preview");
    };

    assert_eq!(
        accepted.fields(),
        &[
            UserSettingsUpdateField::GameVersionSelection(GameVersionSelection::Vr),
            UserSettingsUpdateField::FcxMode(true),
            UserSettingsUpdateField::SimplifyLogs(true),
            UserSettingsUpdateField::ShowStatistics(true),
            UserSettingsUpdateField::FormIdValueLookup(true),
            UserSettingsUpdateField::FormIdDatabases(databases),
            UserSettingsUpdateField::MoveUnsolvedLogs(false),
            UserSettingsUpdateField::UnsolvedLogsDestination(Some(
                "C:/CLASSIC/Unsolved".to_string(),
            )),
            UserSettingsUpdateField::CustomScanInput(Some("D:/Crash Logs".to_string())),
            UserSettingsUpdateField::MaxConcurrentScans(8),
        ]
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes_before);
}

#[test]
fn preview_rejects_an_untrusted_base_without_exposing_requested_fields() {
    let root = tempfile::tempdir().unwrap();
    let path = install_fixture(root.path(), "malformed.yaml");
    let bytes_before = std::fs::read(&path).unwrap();
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(UserSettingsUpdate::new().with_update_check(true));

    let UserSettingsUpdatePreview::Rejected(diagnostics) = preview else {
        panic!("an untrusted source cannot produce an accepted update preview");
    };
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].field_path(), None);
    assert_eq!(diagnostics[0].code(), "update_base_not_commit_eligible");
    assert_eq!(std::fs::read(path).unwrap(), bytes_before);
}

#[test]
fn preview_carries_every_requested_game_setup_field_as_canonical_paths() {
    let root = tempfile::tempdir().unwrap();
    install_fixture(root.path(), "canonical_current_nested.yaml");
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(
        UserSettingsUpdate::new()
            .with_managed_game("Skyrim")
            .with_game_version_selection("AnniversaryEdition")
            .with_game_root(Some("C:\\Games\\Skyrim".to_string()))
            .with_game_executable(Some("C:\\Games\\Skyrim\\SkyrimSE.exe".to_string()))
            .with_documents_root(Some("/home/deck/My Documents/My Games/Skyrim".to_string()))
            .with_ini_folder(None)
            .with_mods_folder(Some("D:/Mod Staging/Skyrim".to_string()))
            .with_custom_scan_input(Some("D:/Crash Logs".to_string()))
            .with_papyrus_log_path(Some("D:/Logs/Papyrus.0.log".to_string())),
    );

    let UserSettingsUpdatePreview::Accepted(accepted) = preview else {
        panic!("valid Game Setup update should be accepted");
    };
    assert_eq!(
        accepted
            .fields()
            .iter()
            .map(UserSettingsUpdateField::canonical_path)
            .collect::<Vec<_>>(),
        vec![
            "/CLASSIC_Settings/Managed Game",
            "/CLASSIC_Settings/Game Version",
            "/CLASSIC_Settings/Game Folder Path",
            "/CLASSIC_Settings/Game EXE Path",
            "/CLASSIC_Settings/Documents Folder Path",
            "/CLASSIC_Settings/INI Folder Path",
            "/CLASSIC_Settings/MODS Folder Path",
            "/CLASSIC_Settings/SCAN Custom Path",
            "/CLASSIC_Settings/Papyrus Log Path",
        ]
    );
    assert!(matches!(
        accepted.fields()[0],
        UserSettingsUpdateField::ManagedGame(GameId::Skyrim)
    ));
    assert!(matches!(
        accepted.fields()[2],
        UserSettingsUpdateField::GameRoot(Some(ref path)) if path == "C:\\Games\\Skyrim"
    ));
    assert!(matches!(
        accepted.fields()[5],
        UserSettingsUpdateField::IniFolder(None)
    ));
}

#[test]
fn preview_carries_one_complete_tui_remembered_state_transition() {
    let root = tempfile::tempdir().unwrap();
    install_fixture(root.path(), "canonical_current_nested.yaml");
    let settings = UserSettings::open(root.path());

    let preview =
        settings.preview_update(UserSettingsUpdate::new().with_tui_remembered_state(2, 42, true));

    let UserSettingsUpdatePreview::Accepted(accepted) = preview else {
        panic!("valid TUI remembered state should be accepted");
    };
    assert_eq!(
        accepted
            .fields()
            .iter()
            .map(UserSettingsUpdateField::canonical_path)
            .collect::<Vec<_>>(),
        vec![
            "/UI/tui/active_tab",
            "/UI/tui/results_panel_width",
            "/UI/tui/sort_ascending",
        ]
    );
    assert_eq!(
        accepted.fields(),
        &[
            UserSettingsUpdateField::TuiActiveTab(2),
            UserSettingsUpdateField::TuiResultsPanelWidth(42),
            UserSettingsUpdateField::TuiSortAscending(true),
        ]
    );
}

#[test]
fn preview_rejects_the_complete_tui_transition_when_numeric_values_are_invalid() {
    let root = tempfile::tempdir().unwrap();
    install_fixture(root.path(), "canonical_current_nested.yaml");
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(UserSettingsUpdate::new().with_tui_remembered_state(
        4,
        i64::from(u16::MAX) + 1,
        true,
    ));

    let UserSettingsUpdatePreview::Rejected(diagnostics) = preview else {
        panic!("invalid TUI remembered state must reject the complete update");
    };
    assert_eq!(
        diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.field_path(), diagnostic.code()))
            .collect::<Vec<_>>(),
        vec![
            (Some("/UI/tui/active_tab"), "invalid_range_tui_active_tab"),
            (
                Some("/UI/tui/results_panel_width"),
                "invalid_range_tui_results_panel_width"
            ),
        ]
    );
}

#[test]
fn preview_carries_composable_iced_state_updates_without_persisting() {
    let root = tempfile::tempdir().unwrap();
    let path = install_fixture(root.path(), "canonical_current_nested.yaml");
    let bytes_before = std::fs::read(&path).unwrap();
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(
        UserSettingsUpdate::new()
            .with_iced_main_window(true, 1_440, 900)
            .with_iced_papyrus_window(500, 410)
            .with_iced_results_zoom_percent(115)
            .with_iced_results_list_width_percent(42),
    );

    let UserSettingsUpdatePreview::Accepted(accepted) = preview else {
        panic!("valid UI.iced update should be accepted");
    };
    assert_eq!(
        accepted
            .fields()
            .iter()
            .map(UserSettingsUpdateField::canonical_path)
            .collect::<Vec<_>>(),
        vec![
            "/UI/iced/main_window/maximized",
            "/UI/iced/main_window/width",
            "/UI/iced/main_window/height",
            "/UI/iced/papyrus_window/width",
            "/UI/iced/papyrus_window/height",
            "/UI/iced/results_zoom_percent",
            "/UI/iced/results_list_width_percent",
        ]
    );
    assert_eq!(
        accepted.fields(),
        &[
            UserSettingsUpdateField::IcedMainWindowMaximized(true),
            UserSettingsUpdateField::IcedMainWindowWidth(1_440),
            UserSettingsUpdateField::IcedMainWindowHeight(900),
            UserSettingsUpdateField::IcedPapyrusWindowWidth(500),
            UserSettingsUpdateField::IcedPapyrusWindowHeight(410),
            UserSettingsUpdateField::IcedResultsZoomPercent(115),
            UserSettingsUpdateField::IcedResultsListWidthPercent(42),
        ]
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes_before);
}

#[test]
fn preview_rejects_out_of_range_iced_fields_in_one_pass() {
    let root = tempfile::tempdir().unwrap();
    install_fixture(root.path(), "canonical_current_nested.yaml");
    let settings = UserSettings::open(root.path());

    let preview = settings.preview_update(
        UserSettingsUpdate::new()
            .with_iced_main_window(false, 0, 0)
            .with_iced_papyrus_window(0, 0)
            .with_iced_results_zoom_percent(79)
            .with_iced_results_list_width_percent(61),
    );

    let UserSettingsUpdatePreview::Rejected(diagnostics) = preview else {
        panic!("out-of-range UI.iced values must reject the complete update");
    };
    assert_eq!(
        diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.field_path(), diagnostic.code()))
            .collect::<Vec<_>>(),
        vec![
            (
                Some("/UI/iced/main_window/width"),
                "invalid_range_iced_main_window_width",
            ),
            (
                Some("/UI/iced/main_window/height"),
                "invalid_range_iced_main_window_height",
            ),
            (
                Some("/UI/iced/papyrus_window/width"),
                "invalid_range_iced_papyrus_window_width",
            ),
            (
                Some("/UI/iced/papyrus_window/height"),
                "invalid_range_iced_papyrus_window_height",
            ),
            (
                Some("/UI/iced/results_zoom_percent"),
                "invalid_range_iced_results_zoom_percent",
            ),
            (
                Some("/UI/iced/results_list_width_percent"),
                "invalid_range_iced_results_list_width_percent",
            ),
        ]
    );
}
