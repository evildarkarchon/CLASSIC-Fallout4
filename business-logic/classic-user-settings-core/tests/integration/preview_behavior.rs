//! Behavioral checks for non-persisting User Settings Update previews.

use classic_shared_core::GameId;
use classic_user_settings_core::{
    FrontendStateTransition, GameVersionSelection, ICED_RESULTS_LIST_WIDTH_PERCENT_MAX,
    ICED_RESULTS_LIST_WIDTH_PERCENT_MIN, ICED_RESULTS_ZOOM_PERCENT_MAX,
    ICED_RESULTS_ZOOM_PERCENT_MIN, IcedStateTransition, MAX_CONCURRENT_SCANS_MAX,
    TUI_ACTIVE_TAB_MAX, TuiRememberedStateTransition, UpdateSource, UserSettings,
    UserSettingsFrontendTransitionOutcome, UserSettingsUpdate, UserSettingsUpdateField,
    UserSettingsUpdatePreview, is_absolute_user_path,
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
fn exported_validation_constants_agree_with_open_and_preview_boundaries() {
    assert_eq!(MAX_CONCURRENT_SCANS_MAX, 32);
    assert_eq!(ICED_RESULTS_ZOOM_PERCENT_MIN, 80);
    assert_eq!(ICED_RESULTS_ZOOM_PERCENT_MAX, 200);
    assert_eq!(ICED_RESULTS_LIST_WIDTH_PERCENT_MIN, 20);
    assert_eq!(ICED_RESULTS_LIST_WIDTH_PERCENT_MAX, 60);
    assert_eq!(TUI_ACTIVE_TAB_MAX, 3);

    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    // Exact boundary values are accepted by UserSettings::open with zero diagnostics.
    let valid_boundary_yaml = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Max Concurrent Scans: {max_conc}\n",
            "UI:\n",
            "  tui:\n",
            "    active_tab: {tui_tab}\n",
            "  iced:\n",
            "    results_zoom_percent: {zoom_min}\n",
            "    results_list_width_percent: {width_max}\n",
        ),
        max_conc = MAX_CONCURRENT_SCANS_MAX,
        tui_tab = TUI_ACTIVE_TAB_MAX,
        zoom_min = ICED_RESULTS_ZOOM_PERCENT_MIN,
        width_max = ICED_RESULTS_LIST_WIDTH_PERCENT_MAX,
    );
    std::fs::write(&settings_path, &valid_boundary_yaml).unwrap();
    let opened = UserSettings::open(root.path());
    assert!(opened.diagnostics().is_empty());
    assert_eq!(
        opened.crash_log_scan_settings().max_concurrent_scans(),
        MAX_CONCURRENT_SCANS_MAX
    );
    assert_eq!(
        opened.frontend_state().tui().active_tab(),
        TUI_ACTIVE_TAB_MAX
    );
    assert_eq!(
        opened.frontend_state().iced().results_zoom_percent(),
        ICED_RESULTS_ZOOM_PERCENT_MIN
    );
    assert_eq!(
        opened.frontend_state().iced().results_list_width_percent(),
        ICED_RESULTS_LIST_WIDTH_PERCENT_MAX
    );

    // Boundary + 1 / min - 1 values are rejected by open.
    let invalid_boundary_yaml = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Max Concurrent Scans: {max_conc}\n",
            "UI:\n",
            "  tui:\n",
            "    active_tab: {tui_tab}\n",
            "  iced:\n",
            "    results_zoom_percent: {zoom_high}\n",
            "    results_list_width_percent: {width_low}\n",
        ),
        max_conc = MAX_CONCURRENT_SCANS_MAX + 1,
        tui_tab = u16::from(TUI_ACTIVE_TAB_MAX) + 1,
        zoom_high = ICED_RESULTS_ZOOM_PERCENT_MAX + 1,
        width_low = ICED_RESULTS_LIST_WIDTH_PERCENT_MIN - 1,
    );
    std::fs::write(&settings_path, &invalid_boundary_yaml).unwrap();
    let invalid_opened = UserSettings::open(root.path());
    let codes = invalid_opened
        .diagnostics()
        .iter()
        .map(|d| d.code())
        .collect::<Vec<_>>();
    assert!(codes.contains(&"invalid_range_max_concurrent_scans"));
    assert!(codes.contains(&"invalid_range_tui_active_tab"));
    assert!(codes.contains(&"invalid_range_iced_results_zoom_percent"));
    assert!(codes.contains(&"invalid_range_iced_results_list_width_percent"));

    // Preview & frontend transitions enforce the exact same exported bounds.
    std::fs::write(&settings_path, &valid_boundary_yaml).unwrap();
    let current = UserSettings::open(root.path());
    assert!(matches!(
        current.preview_update(
            UserSettingsUpdate::new()
                .with_max_concurrent_scans(i64::from(MAX_CONCURRENT_SCANS_MAX))
        ),
        UserSettingsUpdatePreview::Accepted(_)
    ));
    assert!(matches!(
        current.preview_update(
            UserSettingsUpdate::new()
                .with_max_concurrent_scans(i64::from(MAX_CONCURRENT_SCANS_MAX) + 1)
        ),
        UserSettingsUpdatePreview::Rejected(_)
    ));

    let tui_rejected = UserSettings::commit_frontend_state_transition(
        root.path(),
        current.revision(),
        FrontendStateTransition::Tui(TuiRememberedStateTransition {
            active_tab: i64::from(TUI_ACTIVE_TAB_MAX) + 1,
            results_panel_width: 40,
            sort_ascending: false,
        }),
    )
    .unwrap();
    assert!(matches!(
        tui_rejected,
        UserSettingsFrontendTransitionOutcome::Rejected { .. }
    ));

    let iced_rejected = UserSettings::commit_frontend_state_transition(
        root.path(),
        current.revision(),
        FrontendStateTransition::Iced(IcedStateTransition {
            main_window: None,
            papyrus_window: None,
            results_zoom_percent: Some(ICED_RESULTS_ZOOM_PERCENT_MAX + 1),
            results_list_width_percent: Some(ICED_RESULTS_LIST_WIDTH_PERCENT_MIN - 1),
        }),
    )
    .unwrap();
    assert!(matches!(
        iced_rejected,
        UserSettingsFrontendTransitionOutcome::Rejected { .. }
    ));
}

#[test]
fn crate_root_is_absolute_user_path_matches_unsolved_destination_and_preserves_formid_paths() {
    let proton_path =
        "/home/deck/.local/share/Steam/steamapps/compatdata/377160/pfx/drive_c/Unsolved";
    assert!(is_absolute_user_path(proton_path));
    assert!(is_absolute_user_path(r"C:\CLASSIC\Unsolved"));
    assert!(is_absolute_user_path(r"\\fileserver\classic\Unsolved"));
    assert!(!is_absolute_user_path("relative/unsolved"));

    let root = tempfile::tempdir().unwrap();
    install_fixture(root.path(), "canonical_current_nested.yaml");
    let settings = UserSettings::open(root.path());

    let verbatim_formid_paths = vec![
        "databases/Fallout4 FormIDs.db".to_string(),
        r"..\shared\Custom FormIDs.db".to_string(),
        "/opt/classic/extra.db".to_string(),
    ];
    let preview = settings.preview_update(
        UserSettingsUpdate::new()
            .with_unsolved_logs_destination(Some(proton_path.to_string()))
            .with_formid_databases_for_game("Fallout4", verbatim_formid_paths.clone()),
    );
    let UserSettingsUpdatePreview::Accepted(accepted) = preview else {
        panic!(
            "expected Proton Unsolved Logs Destination and verbatim FormID paths to be accepted"
        );
    };
    assert!(
        accepted
            .fields()
            .contains(&UserSettingsUpdateField::UnsolvedLogsDestination(Some(
                proton_path.to_string()
            )))
    );
    let saved = accepted.commit(root.path()).unwrap();
    assert!(matches!(
        saved,
        classic_user_settings_core::UserSettingsCommitOutcome::Committed { .. }
    ));
    let reopened = UserSettings::open(root.path());
    assert_eq!(
        reopened
            .crash_log_scan_settings()
            .unsolved_logs_destination(),
        Some(proton_path)
    );
    assert_eq!(
        reopened
            .crash_log_scan_settings()
            .formid_databases_for_game(GameId::Fallout4),
        vec![
            "databases/Fallout4 FormIDs.db",
            r"..\shared\Custom FormIDs.db",
            "/opt/classic/extra.db",
        ]
    );
}
