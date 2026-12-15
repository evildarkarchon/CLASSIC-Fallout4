use std::fs;
use std::path::PathBuf;

use classic_shared_core::GameId;
use classic_user_settings_core::{
    GameVersionSelection, UpdateSource, UserSettings, UserSettingsUpdate,
    UserSettingsUpdatePreview, bootstrap_if_missing,
};
use tempfile::TempDir;

use super::*;

#[test]
fn published_defaults_update_preserves_ui_iced_presentation_state() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let opened = UserSettings::open(temp.path());

    let update = UserSettingsUpdate::new()
        .with_fcx_mode(true)
        .with_simplify_logs(true)
        .with_auto_switch_after_scan(false)
        .with_max_concurrent_scans(8)
        .with_iced_main_window(true, 1440, 900)
        .with_iced_results_zoom_percent(130)
        .with_iced_results_list_width_percent(45);
    let UserSettingsUpdatePreview::Accepted(accepted) = opened.preview_update(update) else {
        panic!("expected accepted update");
    };
    accepted.commit(temp.path()).expect("commit");

    let custom = UserSettings::open(temp.path());
    let defaults_draft = SettingsDraft::published_defaults();
    let reset_update = defaults_draft.to_user_settings_update();
    let UserSettingsUpdatePreview::Accepted(accepted) = custom.preview_update(reset_update) else {
        panic!("reset update should be accepted");
    };
    accepted.commit(temp.path()).expect("commit reset");

    let after = UserSettings::open(temp.path());
    assert!(!after.crash_log_scan_settings().fcx_mode());
    assert!(
        after
            .frontend_state()
            .preferences()
            .auto_switch_after_scan()
    );
    assert_eq!(after.frontend_state().iced().main_window().width(), 1440);
    assert_eq!(after.frontend_state().iced().main_window().height(), 900);
    assert!(after.frontend_state().iced().main_window().maximized());
    assert_eq!(after.frontend_state().iced().results_zoom_percent(), 130);
    assert_eq!(
        after.frontend_state().iced().results_list_width_percent(),
        45
    );
}

#[test]
fn game_executable_normalization_uses_game_root_and_resolved_name() {
    let temp = TempDir::new().expect("temp dir");
    let game_root = temp.path().join("Fallout4VR");
    fs::create_dir_all(&game_root).expect("create game root");

    let defaults = UserSettings::published_defaults();
    let mut draft = SettingsDraft::from_settings(&defaults);
    draft.managed_game = GameId::Fallout4VR;
    draft.game_version_selection = GameVersionSelection::Vr;
    draft.game_root = game_root.display().to_string();
    draft.game_executable = temp.path().join("elsewhere.exe").display().to_string();

    let update = draft.to_user_settings_update();
    let UserSettingsUpdatePreview::Accepted(accepted) = defaults.preview_bootstrap(update) else {
        panic!("expected accepted bootstrap preview");
    };
    accepted.commit(temp.path()).expect("commit");

    let saved = UserSettings::open(temp.path());
    let expected = game_root.join("Fallout4VR.exe").display().to_string();
    assert_eq!(
        saved.game_setup_settings().game_executable(),
        Some(expected.as_str())
    );
}

#[test]
fn formid_database_add_deduplicates_case_insensitively_and_remove_works() {
    let mut draft = SettingsDraft::published_defaults();
    assert!(draft.add_formid_databases(vec![
        PathBuf::from(r"C:\Data\extra.db"),
        PathBuf::from(r"c:\data\extra.db"),
        PathBuf::from(r"C:\Data\second.sqlite"),
    ]));
    assert_eq!(
        draft.formid_databases,
        vec![
            r"C:\Data\extra.db".to_string(),
            r"C:\Data\second.sqlite".to_string()
        ]
    );
    assert!(!draft.add_formid_databases(vec![PathBuf::from(r"C:\DATA\EXTRA.DB")]));
    assert!(draft.remove_formid_database(0));
    assert!(!draft.remove_formid_database(99));
    assert_eq!(
        draft.formid_databases,
        vec![r"C:\Data\second.sqlite".to_string()]
    );
}

#[test]
fn picker_targets_resolve_initial_dirs_and_map_into_field_edits() {
    let mut draft = SettingsDraft::published_defaults();
    draft.game_root = r"C:\Games\Fallout 4".to_string();
    draft.documents_root = r"C:\Users\Player\Documents\My Games\Fallout4".to_string();

    assert_eq!(
        SettingsFilePicker::GameExecutable.initial_dir(&draft),
        Some(PathBuf::from(r"C:\Games\Fallout 4"))
    );
    assert_eq!(
        SettingsFilePicker::PapyrusLogPath.initial_dir(&draft),
        Some(PathBuf::from(
            r"C:\Users\Player\Documents\My Games\Fallout4"
        ))
    );

    draft.game_executable = r"C:\Custom\Fallout4.exe".to_string();
    assert_eq!(
        SettingsFilePicker::GameExecutable.initial_dir(&draft),
        Some(PathBuf::from(r"C:\Custom"))
    );

    assert_eq!(
        SettingsFolderPicker::CustomScanFolder.into_field_edit(PathBuf::from(r"D:\CrashLogs")),
        FieldEdit::CustomScanFolder(r"D:\CrashLogs".to_string())
    );
    assert_eq!(
        SettingsFilePicker::PapyrusLogPath.into_field_edit(PathBuf::from(r"D:\Logs\Papyrus.0.log")),
        FieldEdit::PapyrusLogPath(r"D:\Logs\Papyrus.0.log".to_string())
    );
}

#[test]
fn update_source_and_game_version_options_preserve_known_values() {
    assert_eq!(
        UPDATE_SOURCE_OPTIONS,
        [UpdateSource::GitHub, UpdateSource::Both]
    );
    assert_eq!(game_version_label(GameVersionSelection::Auto), "Auto");
    assert_eq!(game_version_label(GameVersionSelection::Vr), "VR");
}
