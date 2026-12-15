use std::fs;
use std::path::PathBuf;

use classic_shared_core::GameId;
use classic_user_settings_core::{
    CommitEligibility, DocumentClassification, Revision, UserSettings, UserSettingsUpdate,
    UserSettingsUpdatePreview, bootstrap_if_missing,
};
use tempfile::TempDir;

use crate::shell::desktop::{FileFilter, PickerKind};
use crate::shell::state::is_iced_state_persist_eligible;
use crate::shell::workflow::{UserSettingsCommitOutcome, commit_user_settings_update_blocking};
use crate::workspaces::settings::{
    Effect, SettingsDraft, SettingsFilePicker, SettingsFolderPicker,
};

use super::*;

#[test]
fn picker_request_for_effect_maps_folder_single_file_and_formid_multi_pickers() {
    let folder_effect = Effect::PickFolder {
        target: SettingsFolderPicker::GameRoot,
        window_id: None,
        title: "Select Game Installation Folder".to_string(),
        initial_dir: Some(PathBuf::from(r"C:\Games")),
    };
    let folder_req = picker_request_for_effect(&folder_effect).expect("folder request");
    assert_eq!(folder_req.kind, PickerKind::Folder);
    assert_eq!(folder_req.title, "Select Game Installation Folder");
    assert!(folder_req.filters.is_empty());

    let file_effect = Effect::PickFile {
        target: SettingsFilePicker::GameExecutable,
        window_id: None,
        title: "Select Game Executable".to_string(),
        initial_dir: None,
        filter_name: "Executables (*.exe)",
        extensions: &["exe"],
    };
    let file_req = picker_request_for_effect(&file_effect).expect("file request");
    assert_eq!(file_req.kind, PickerKind::SingleFile);
    assert_eq!(
        file_req.filters,
        vec![
            FileFilter {
                name: "Executables (*.exe)",
                extensions: &["exe"],
            },
            FileFilter::ALL_FILES,
        ]
    );

    let db_effect = Effect::PickFormIdDatabases {
        window_id: None,
        title: "Select Additional FormID Databases".to_string(),
        initial_dir: None,
    };
    let db_req = picker_request_for_effect(&db_effect).expect("formid request");
    assert_eq!(db_req.kind, PickerKind::MultipleFiles);
    assert_eq!(
        db_req.filters,
        vec![
            FileFilter {
                name: FORMID_DATABASE_FILTER_NAME,
                extensions: FORMID_DATABASE_EXTENSIONS,
            },
            FileFilter::ALL_FILES,
        ]
    );

    let reload_effect = Effect::ReloadSettings {
        classic_root: PathBuf::from(r"C:\CLASSIC"),
    };
    assert!(picker_request_for_effect(&reload_effect).is_none());
}

#[test]
fn commit_settings_returns_conflict_without_silent_replay_or_overwrite() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());

    let stale_snapshot = UserSettings::open(temp.path());
    let expected_rev = stale_snapshot.revision().clone();

    let concurrent_base = UserSettings::open(temp.path());
    let UserSettingsUpdatePreview::Accepted(accepted) =
        concurrent_base.preview_update(UserSettingsUpdate::new().with_fcx_mode(true))
    else {
        panic!("expected concurrent update preview acceptance");
    };
    accepted.commit(temp.path()).expect("concurrent commit");
    let newer_disk = UserSettings::open(temp.path());
    let actual_rev = newer_disk.revision().clone();
    assert_ne!(expected_rev, actual_rev);

    let outcome = commit_user_settings_update_blocking(
        temp.path(),
        &stale_snapshot,
        UserSettingsUpdate::new().with_simplify_logs(true),
    );
    assert_eq!(
        outcome,
        UserSettingsCommitOutcome::Conflict {
            expected_revision: expected_rev,
            actual_revision: actual_rev,
        }
    );

    let verified = UserSettings::open(temp.path());
    assert!(verified.crash_log_scan_settings().fcx_mode());
    assert!(!verified.crash_log_scan_settings().simplify_logs());
}

#[test]
fn commit_settings_from_defensive_missing_fallback_bootstraps_and_enables_iced_persist() {
    let temp = TempDir::new().expect("temp dir");
    let missing = UserSettings::open(temp.path());
    assert_eq!(missing.classification(), DocumentClassification::Missing);
    assert_eq!(missing.revision(), &Revision::Missing);
    assert!(!is_iced_state_persist_eligible(&missing));

    let mut draft = SettingsDraft::from_settings(&missing);
    draft.fcx_mode = true;
    draft.auto_switch_after_scan = false;

    let outcome = commit_user_settings_update_blocking(
        temp.path(),
        &missing,
        draft.to_user_settings_update(),
    );
    let UserSettingsCommitOutcome::Committed { reopened, .. } = outcome else {
        panic!("expected Committed from Missing bootstrap fallback, got {outcome:?}");
    };

    assert_eq!(reopened.classification(), DocumentClassification::Current);
    assert_eq!(reopened.commit_eligibility(), CommitEligibility::Eligible);
    assert!(is_iced_state_persist_eligible(&reopened));
    assert!(reopened.crash_log_scan_settings().fcx_mode());
    assert!(
        !reopened
            .frontend_state()
            .preferences()
            .auto_switch_after_scan()
    );
}

#[test]
fn commit_settings_surfaces_non_rejecting_diagnostics_and_preserves_ui_siblings() {
    let temp = TempDir::new().expect("temp dir");
    let settings_path = temp.path().join("CLASSIC Settings.yaml");

    let seeded = r#"schema_version: "1.0"
CLASSIC_Settings:
  Managed Game: Fallout 4 VR
  Update Check: true
  Game Version: VR
  FormID Databases:
    Fallout4:
      - C:/Data/shared.db
    Fallout4VR:
      - C:/Data/legacy_vr.db
UI:
  preferences:
    auto_switch_after_scan: true
    auto_refresh_interval_ms: 9250
  window_geometry:
    main_tab:
      maximized: false
      width: 777
      height: 555
  tui:
    active_tab: 2
    results_panel_width: 42
    sort_ascending: true
  iced:
    main_window:
      maximized: false
      width: 1280
      height: 800
    results_zoom_percent: 120
    results_list_width_percent: 35
"#;
    fs::write(&settings_path, seeded).expect("write seeded settings");

    let opened = UserSettings::open(temp.path());
    assert_eq!(
        opened.game_setup_settings().managed_game(),
        GameId::Fallout4VR
    );
    let mut draft = SettingsDraft::from_settings(&opened);
    draft.show_statistics = true;

    let outcome =
        commit_user_settings_update_blocking(temp.path(), &opened, draft.to_user_settings_update());
    let UserSettingsCommitOutcome::Committed {
        reopened,
        diagnostics,
        ..
    } = outcome
    else {
        panic!("expected Committed with non-rejecting diagnostics, got {outcome:?}");
    };

    assert!(
        diagnostics
            .iter()
            .any(|diag| diag.code() == "legacy_formid_databases_key_removed"),
        "expected legacy_formid_databases_key_removed diagnostic, got {diagnostics:?}"
    );

    assert!(reopened.crash_log_scan_settings().show_statistics());
    assert_eq!(
        reopened
            .frontend_state()
            .preferences()
            .auto_refresh_interval_ms(),
        9250
    );
    assert_eq!(
        reopened
            .frontend_state()
            .window_geometry()
            .main_tab()
            .width(),
        777
    );
    assert_eq!(reopened.frontend_state().tui().active_tab(), 2);
    assert_eq!(reopened.frontend_state().tui().results_panel_width(), 42);
    assert_eq!(reopened.frontend_state().iced().main_window().width(), 1280);
    assert_eq!(reopened.frontend_state().iced().results_zoom_percent(), 120);
    assert_eq!(
        reopened
            .frontend_state()
            .iced()
            .results_list_width_percent(),
        35
    );
}
