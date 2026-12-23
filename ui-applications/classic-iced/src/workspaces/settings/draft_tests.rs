use std::fs;
use std::path::PathBuf;

use classic_shared_core::GameId;
use classic_user_settings_core::{
    FrontendStateTransition, GameVersionSelection, IcedMainWindowTransition, IcedStateTransition,
    MAX_CONCURRENT_SCANS_MAX, UpdateSource, UserSettings, UserSettingsFrontendTransitionOutcome,
    UserSettingsUpdate, UserSettingsUpdateCommitOutcome, prepare_interactive_startup,
};
use classic_vocabulary::Vocabulary;
use tempfile::TempDir;

use super::*;

#[test]
fn published_defaults_update_preserves_ui_iced_presentation_state() {
    let temp = TempDir::new().expect("temp dir");
    let opened = prepare_interactive_startup(temp.path()).settings;

    let update = UserSettingsUpdate::new()
        .with_fcx_mode(true)
        .with_simplify_logs(true)
        .with_auto_switch_after_scan(false)
        .with_max_concurrent_scans(8);
    let UserSettingsUpdateCommitOutcome::Committed {
        settings: after_behavioral,
        ..
    } = UserSettings::commit_update(temp.path(), opened.revision(), update)
        .expect("behavioral commit should succeed")
    else {
        panic!("expected committed behavioral update");
    };

    let UserSettingsFrontendTransitionOutcome::Committed { settings: custom } =
        UserSettings::commit_frontend_state_transition(
            temp.path(),
            after_behavioral.revision(),
            FrontendStateTransition::Iced(IcedStateTransition {
                main_window: Some(IcedMainWindowTransition {
                    maximized: true,
                    width: 1440,
                    height: 900,
                }),
                papyrus_window: None,
                results_zoom_percent: Some(130),
                results_list_width_percent: Some(45),
            }),
        )
        .expect("iced transition should succeed")
    else {
        panic!("expected committed iced transition");
    };

    let defaults_draft = SettingsDraft::published_defaults();
    let reset_update = defaults_draft.to_user_settings_update();
    let UserSettingsUpdateCommitOutcome::Committed {
        settings: after, ..
    } = UserSettings::commit_update(temp.path(), custom.revision(), reset_update)
        .expect("reset commit should succeed")
    else {
        panic!("reset update should commit");
    };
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
    let UserSettingsUpdateCommitOutcome::Committed {
        settings: saved, ..
    } = UserSettings::commit_update(temp.path(), defaults.revision(), update)
        .expect("bootstrap commit should succeed")
    else {
        panic!("expected committed bootstrap update");
    };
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
fn update_source_and_game_version_options_come_from_core_vocabulary() {
    assert_eq!(
        UpdateSource::VARIANTS,
        &[UpdateSource::GitHub, UpdateSource::Both]
    );
    assert_eq!(
        GameVersionSelection::VARIANTS,
        &[
            GameVersionSelection::Auto,
            GameVersionSelection::Original,
            GameVersionSelection::NextGen,
            GameVersionSelection::AnniversaryEdition,
            GameVersionSelection::Vr,
        ]
    );
    assert_eq!(GameVersionSelection::Auto.label(), "Auto");
    assert_eq!(GameVersionSelection::Vr.label(), "VR");
    assert_eq!(UpdateSource::GitHub.label(), "GitHub");
    assert_eq!(UpdateSource::Both.label(), "Both");
    assert_eq!(MAX_CONCURRENT_SCANS_MAX, 32);
}
