use std::fs;
use std::time::Duration;

use classic_shared_core::GameId;
use classic_user_settings_core::{
    CommitEligibility, DocumentClassification, IcedMainWindowTransition, Revision, UserSettings,
    UserSettingsUpdate, UserSettingsUpdateCommitOutcome, prepare_interactive_startup,
};
use tempfile::TempDir;

use crate::shell::state::{MainWindowGeometry, is_iced_state_persist_eligible};

use super::*;

#[test]
fn commit_user_settings_returns_conflict_without_silent_replay_or_overwrite() {
    let temp = TempDir::new().expect("temp dir");
    let stale_snapshot = prepare_interactive_startup(temp.path()).settings;
    let expected_rev = stale_snapshot.revision().clone();

    // Concurrent external writer modifies CLASSIC Settings.yaml on disk.
    let concurrent_outcome = UserSettings::commit_update(
        temp.path(),
        &expected_rev,
        UserSettingsUpdate::new().with_fcx_mode(true),
    )
    .expect("concurrent commit");
    let UserSettingsUpdateCommitOutcome::Committed {
        settings: newer_disk,
        ..
    } = concurrent_outcome
    else {
        panic!("expected concurrent commit to succeed, got {concurrent_outcome:?}");
    };
    let actual_rev = newer_disk.revision().clone();
    assert_ne!(expected_rev, actual_rev);

    // Committing against the stale snapshot must return Conflict with NO silent replay.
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
    assert!(outcome.into_simple_result().is_err());

    // Newer disk bytes must remain intact (fcx_mode == true, simplify_logs == false).
    let verified = reload_user_settings_blocking(temp.path());
    assert!(verified.crash_log_scan_settings().fcx_mode());
    assert!(!verified.crash_log_scan_settings().simplify_logs());
}

#[test]
fn commit_user_settings_from_defensive_missing_fallback_bootstraps_and_enables_iced_persist() {
    let temp = TempDir::new().expect("temp dir");
    let missing = UserSettings::open(temp.path());
    assert_eq!(missing.classification(), DocumentClassification::Missing);
    assert_eq!(missing.revision(), &Revision::Missing);
    assert!(!is_iced_state_persist_eligible(&missing));

    let update = UserSettingsUpdate::new()
        .with_fcx_mode(true)
        .with_auto_switch_after_scan(false);

    let outcome = commit_user_settings_update_blocking(temp.path(), &missing, update);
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
fn commit_user_settings_from_missing_fallback_conflicts_when_disk_created_externally() {
    let temp = TempDir::new().expect("temp dir");
    let missing = UserSettings::open(temp.path());
    assert_eq!(missing.revision(), &Revision::Missing);

    // Another process creates CLASSIC Settings.yaml before our defensive Missing save commits.
    let created = prepare_interactive_startup(temp.path()).settings;
    let actual_revision = created.revision().clone();

    let outcome = commit_user_settings_update_blocking(
        temp.path(),
        &missing,
        UserSettingsUpdate::new().with_fcx_mode(true),
    );
    assert_eq!(
        outcome,
        UserSettingsCommitOutcome::Conflict {
            expected_revision: Revision::Missing,
            actual_revision,
        }
    );
}

#[test]
fn commit_user_settings_surfaces_non_rejecting_diagnostics_and_preserves_ui_siblings() {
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

    let update = UserSettingsUpdate::new()
        .with_show_statistics(true)
        .with_formid_databases_for_game(
            GameId::Fallout4VR.as_str(),
            vec!["C:/Data/shared.db".to_string()],
        );

    let outcome = commit_user_settings_update_blocking(temp.path(), &opened, update);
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
    assert!(
        format_update_diagnostics(&diagnostics).contains("[legacy_formid_databases_key_removed]")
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
    assert_eq!(reopened.frontend_state().iced().main_window().width(), 1280);
    assert_eq!(reopened.frontend_state().iced().results_zoom_percent(), 120);
}

#[test]
fn commit_iced_state_transition_persists_fields_and_returns_reopened_snapshot() {
    let temp = TempDir::new().expect("temp dir");
    let initial = prepare_interactive_startup(temp.path()).settings;

    let papyrus_transition = IcedStateTransition {
        papyrus_window: Some((520, 410)),
        ..IcedStateTransition::default()
    };
    assert!(papyrus_transition.has_changes());
    assert!(!IcedStateTransition::default().has_changes());

    let reopened =
        commit_iced_state_transition_blocking(temp.path(), initial.revision(), papyrus_transition)
            .expect("papyrus transition should commit");

    assert_ne!(
        reopened.revision(),
        initial.revision(),
        "reopened snapshot must carry the advanced revision"
    );
    assert_eq!(
        reopened.frontend_state().iced().papyrus_window().width(),
        520
    );
    assert_eq!(
        reopened.frontend_state().iced().papyrus_window().height(),
        410
    );

    let close_transition = IcedStateTransition {
        main_window: Some(IcedMainWindowTransition::from(MainWindowGeometry::clamped(
            true, 1400, 900,
        ))),
        results_zoom_percent: Some(130),
        results_list_width_percent: Some(40),
        ..IcedStateTransition::default()
    };
    let after_close =
        commit_iced_state_transition_blocking(temp.path(), reopened.revision(), close_transition)
            .expect("close transition should commit");
    assert_ne!(after_close.revision(), reopened.revision());

    let verified = reload_user_settings_blocking(temp.path());
    assert_eq!(after_close.revision(), verified.revision());
    assert!(verified.frontend_state().iced().main_window().maximized());
    assert_eq!(verified.frontend_state().iced().main_window().width(), 1400);
    assert_eq!(verified.frontend_state().iced().results_zoom_percent(), 130);
    assert_eq!(
        verified
            .frontend_state()
            .iced()
            .results_list_width_percent(),
        40
    );
}

#[test]
fn commit_iced_state_transition_does_not_auto_bootstrap_missing_settings() {
    let temp = TempDir::new().expect("temp dir");
    let missing = UserSettings::open(temp.path());
    assert_eq!(missing.revision(), &Revision::Missing);

    let result = commit_iced_state_transition_blocking(
        temp.path(),
        missing.revision(),
        IcedStateTransition {
            papyrus_window: Some((520, 410)),
            ..IcedStateTransition::default()
        },
    );
    assert!(result.is_err());
    assert!(
        !temp.path().join("CLASSIC Settings.yaml").exists(),
        "UI.iced transition must never auto-bootstrap Missing settings"
    );
}

#[test]
fn timer_helpers_construct_subscription_and_delay_task_cleanly() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Msg {
        Tick,
        Clear,
    }

    let _sub = interval_subscription("test-timer", Duration::from_millis(250)).map(|()| Msg::Tick);
    let _task = delay_task(Duration::from_millis(50), Msg::Clear);
}

#[test]
fn load_help_text_blocking_loads_from_installation_root_and_surfaces_diagnostic_errors() {
    let temp = TempDir::new().expect("temp dir");
    let databases = temp.path().join("CLASSIC Data").join("databases");
    fs::create_dir_all(&databases).expect("databases dir");
    fs::write(
        databases.join("CLASSIC Main.yaml"),
        "schema_version: \"2.0\"\nCLASSIC_Info:\n  version: \"9.1.0\"\nCLASSIC_Interface:\n  help_popup_main: |\n    ICED HELP BODY\n",
    )
    .expect("write bundled Main.yaml");

    let loaded = load_help_text_blocking(temp.path()).expect("valid root should load help text");
    assert!(!loaded.trim().is_empty());

    let empty_root_err =
        load_help_text_blocking(Path::new("")).expect_err("empty root must fail deterministically");
    assert!(empty_root_err.contains("Failed to load CLASSIC Help text:"));
    assert!(empty_root_err.contains("missing candidate"));

    let _task = load_help_text_task(temp.path().to_path_buf(), |res| res);
}

#[test]
fn format_help_load_error_renders_structured_diagnostics_from_config_core() {
    let temp = TempDir::new().expect("temp dir");
    let cache_root = TempDir::new().expect("cache dir");
    let cache = cache_root.path().join("CLASSIC").join("yaml-cache");
    fs::create_dir_all(&cache).expect("cache subdir");
    let cache_main = cache.join("CLASSIC Main.yaml");
    fs::write(
        &cache_main,
        "schema_version: \"2.0\"\nCLASSIC_Info:\n  version: \"9.2.0\"\nCLASSIC_Interface:\n  help_popup_main: \"   \"\n",
    )
    .expect("write blank cached Main.yaml");

    let cache_root_str = cache_root.path().to_string_lossy().into_owned();
    let core_err =
        classic_config_core::load_installed_help_popup_main_with_env(temp.path(), move |name| {
            match name {
                #[cfg(target_os = "windows")]
                "LOCALAPPDATA" => Some(cache_root_str.clone()),
                #[cfg(not(target_os = "windows"))]
                "XDG_CACHE_HOME" => Some(cache_root_str.clone()),
                _ => None,
            }
        })
        .expect_err("blank cache and missing bundled must return NoUsableSource");

    let formatted = format_help_load_error(&core_err);
    assert!(formatted.contains("Failed to load CLASSIC Help text:"));
    assert!(formatted.contains("updated"));
    assert!(formatted.contains("invalid role data"));
    assert!(formatted.contains("bundled"));
    assert!(formatted.contains("missing candidate"));
}
