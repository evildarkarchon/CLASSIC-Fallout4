use std::fs;
use std::time::Duration;

use classic_shared_core::GameId;
use classic_user_settings_core::{
    CommitEligibility, DocumentClassification, Revision, UserSettings, UserSettingsUpdate,
    UserSettingsUpdatePreview, bootstrap_if_missing,
};
use tempfile::TempDir;

use crate::shell::state::{MainWindowGeometry, is_iced_state_persist_eligible};

use super::*;

#[test]
fn commit_user_settings_returns_conflict_without_silent_replay_or_overwrite() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());

    let stale_snapshot = UserSettings::open(temp.path());
    let expected_rev = stale_snapshot.revision().clone();

    // Concurrent external writer modifies CLASSIC Settings.yaml on disk.
    let concurrent_base = UserSettings::open(temp.path());
    let UserSettingsUpdatePreview::Accepted(accepted) =
        concurrent_base.preview_update(UserSettingsUpdate::new().with_fcx_mode(true))
    else {
        panic!("expected concurrent update preview acceptance");
    };
    accepted.commit(temp.path()).expect("concurrent commit");
    let newer_disk = reload_user_settings_blocking(temp.path());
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
fn commit_iced_state_transition_persists_fields_and_optionally_reopens() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let initial = UserSettings::open(temp.path());

    let papyrus_transition = IcedStateTransition {
        papyrus_window: Some((520, 410)),
        ..IcedStateTransition::default()
    };
    assert!(papyrus_transition.has_changes());
    assert!(!IcedStateTransition::default().has_changes());

    let reopened = commit_iced_state_transition_blocking(
        temp.path(),
        initial.revision(),
        papyrus_transition,
        true,
    )
    .expect("papyrus transition should commit")
    .expect("reopen_on_commit=true should return reopened settings");

    assert_eq!(
        reopened.frontend_state().iced().papyrus_window().width(),
        520
    );
    assert_eq!(
        reopened.frontend_state().iced().papyrus_window().height(),
        410
    );

    let close_transition = IcedStateTransition {
        main_window: Some(MainWindowGeometry::clamped(true, 1400, 900)),
        results_zoom_percent: Some(130),
        results_list_width_percent: Some(40),
        ..IcedStateTransition::default()
    };
    let none = commit_iced_state_transition_blocking(
        temp.path(),
        reopened.revision(),
        close_transition,
        false,
    )
    .expect("close transition should commit");
    assert!(none.is_none());

    let verified = reload_user_settings_blocking(temp.path());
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
fn timer_helpers_construct_subscription_and_delay_task_cleanly() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Msg {
        Tick,
        Clear,
    }

    let _sub = interval_subscription("test-timer", Duration::from_millis(250)).map(|()| Msg::Tick);
    let _task = delay_task(Duration::from_millis(50), Msg::Clear);
}
