use std::fs;
use std::path::PathBuf;

use classic_shared_core::GameId;
use classic_update_core::{
    AppNotificationDisplay, ApprovedUpdate, Classification, DEFAULT_RELEASES_URL,
    NotificationStatus, describe_app_notification,
};
use classic_user_settings_core::{
    GameVersionSelection, UpdateSource, UserSettings, UserSettingsUpdate,
    UserSettingsUpdatePreview, bootstrap_if_missing,
};
use tempfile::TempDir;

use super::*;

#[test]
fn reset_to_published_defaults_scopes_only_editable_controls() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let opened = UserSettings::open(temp.path());

    // Mutate behavioral settings AND UI.iced presentation state.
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
    let mut state = SettingsState::from_settings(&custom);
    assert!(!state.is_dirty());
    assert!(state.draft.fcx_mode);
    assert!(!state.draft.auto_switch_after_scan);
    assert_eq!(state.draft.max_concurrent_scans, 8);

    state.reset_to_published_defaults();
    assert!(state.is_dirty());

    let defaults = UserSettings::published_defaults();
    assert_eq!(
        state.draft.fcx_mode,
        defaults.crash_log_scan_settings().fcx_mode()
    );
    assert_eq!(
        state.draft.simplify_logs,
        defaults.crash_log_scan_settings().simplify_logs()
    );
    assert_eq!(
        state.draft.auto_switch_after_scan,
        defaults
            .frontend_state()
            .preferences()
            .auto_switch_after_scan()
    );
    assert_eq!(
        state.draft.max_concurrent_scans,
        defaults.crash_log_scan_settings().max_concurrent_scans()
    );

    // Committing the reset draft must leave UI.iced completely untouched!
    let reset_update = state.draft.to_user_settings_update();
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
fn custom_scan_and_unsolved_destination_validate_inline() {
    let temp = TempDir::new().expect("temp dir");
    let valid_custom = temp.path().join("ExternalLogs");
    let crash_logs = temp.path().join("Crash Logs");
    fs::create_dir_all(&valid_custom).expect("create valid custom dir");
    fs::create_dir_all(&crash_logs).expect("create crash logs dir");

    let mut state = SettingsState::from_settings(&UserSettings::published_defaults());

    // Relative custom scan folder -> rejected
    state.draft.custom_scan_folder = "relative/logs".to_string();
    assert!(!state.validate_custom_scan_inline(temp.path()));
    assert!(state.custom_scan_error.is_some());

    // Inside Crash Logs -> rejected
    state.draft.custom_scan_folder = crash_logs.display().to_string();
    assert!(!state.validate_custom_scan_inline(temp.path()));
    assert!(state.custom_scan_error.is_some());

    // Valid non-restricted directory (e.g. crate src dir outside AppData) -> accepted
    let valid_custom = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    assert!(valid_custom.is_dir());
    if !classic_scanlog_core::is_restricted_path(&valid_custom) {
        state.draft.custom_scan_folder = valid_custom.display().to_string();
        assert!(state.validate_custom_scan_inline(temp.path()));
        assert!(state.custom_scan_error.is_none());
    }

    // Empty -> accepted (automatic discovery)
    state.draft.custom_scan_folder.clear();
    assert!(state.validate_custom_scan_inline(temp.path()));
    assert!(state.custom_scan_error.is_none());

    // Relative Unsolved Logs Destination -> rejected; absolute -> accepted
    state.draft.unsolved_logs_destination = "relative/unsolved".to_string();
    assert!(!state.validate_unsolved_logs_destination_inline());
    assert!(state.unsolved_logs_destination_error.is_some());

    state.draft.unsolved_logs_destination = temp.path().join("ExternalLogs").display().to_string();
    assert!(state.validate_unsolved_logs_destination_inline());
    assert!(state.unsolved_logs_destination_error.is_none());
}

#[test]
fn formid_database_add_deduplicates_and_remove_works() {
    let mut state = SettingsState::from_settings(&UserSettings::published_defaults());
    state.add_formid_databases(vec![
        PathBuf::from(r"C:\Data\extra.db"),
        PathBuf::from(r"c:\data\extra.db"),
        PathBuf::from(r"C:\Data\second.sqlite"),
    ]);
    assert_eq!(
        state.draft.formid_databases,
        vec![
            r"C:\Data\extra.db".to_string(),
            r"C:\Data\second.sqlite".to_string()
        ]
    );
    state.remove_formid_database(0);
    assert_eq!(
        state.draft.formid_databases,
        vec![r"C:\Data\second.sqlite".to_string()]
    );
}

#[test]
fn app_update_banner_dismisses_update_available_but_persists_deprecated() {
    let mut updates = AppUpdateState::default();

    let req1 = updates.begin_check(false);
    let update_available = describe_app_notification(&NotificationStatus {
        classification: Classification::UpdateAvailable,
        latest_version: "9.2.0".to_string(),
        published_at: "2026-12-12T00:00:00Z".to_string(),
        min_supported_version: None,
        display: Some(AppNotificationDisplay {
            title: "New release".to_string(),
            body: "Includes fixes.".to_string(),
            cta_url: Some("http://insecure.example.com/release".to_string()),
        }),
        parse_error: None,
    });
    assert!(updates.finish_check(req1, false, update_available));

    // Non-HTTPS CTA must fall back to validated DEFAULT_RELEASES_URL via resolve_cta_url.
    let (banner, dismissible) = updates.active_banner().expect("UpdateAvailable banner");
    assert!(dismissible);
    assert_eq!(
        AppUpdateState::validated_cta_url(banner).as_deref(),
        Some(DEFAULT_RELEASES_URL)
    );

    // Dismissing hides UpdateAvailable for the session.
    updates.dismiss_banner();
    assert!(updates.active_banner().is_none());

    // Stale response with older request_id is ignored.
    let req2 = updates.begin_check(true);
    assert!(!updates.finish_check(
        req1,
        false,
        describe_app_notification(&NotificationStatus {
            classification: Classification::UpToDate,
            latest_version: "9.1.0".to_string(),
            published_at: String::new(),
            min_supported_version: None,
            display: None,
            parse_error: None,
        })
    ));
    assert!(updates.checking);

    // DeprecatedClient overrides session dismissal and is NOT dismissible.
    let deprecated = describe_app_notification(&NotificationStatus {
        classification: Classification::DeprecatedClient,
        latest_version: "10.0.0".to_string(),
        published_at: "2026-12-12T00:00:00Z".to_string(),
        min_supported_version: Some("9.5.0".to_string()),
        display: None,
        parse_error: None,
    });
    assert!(updates.finish_check(req2, true, deprecated));
    let (_banner, dismissible) = updates.active_banner().expect("Deprecated banner");
    assert!(!dismissible);

    // Attempting to dismiss DeprecatedClient has no effect.
    updates.dismiss_banner();
    let (_banner, dismissible) = updates
        .active_banner()
        .expect("Deprecated banner must stay persistent");
    assert!(!dismissible);
}

#[test]
fn yaml_data_update_state_guards_apply_and_rollback_against_busy_and_scans() {
    let mut yaml = YamlDataUpdateState::default();
    assert!(yaml.can_check());
    assert!(!yaml.can_apply(false), "Apply disabled before Check review");
    assert!(yaml.can_rollback(false));
    assert!(!yaml.can_rollback(true), "Rollback blocked during scan");

    yaml.approved_update = Some(ApprovedUpdate {
        release_tag: "yaml-data-v2026.12.12".to_string(),
        file_names: vec!["CLASSIC Main.yaml".to_string()],
        file_sha256: vec!["a".repeat(64)],
    });
    assert!(yaml.can_apply(false));
    assert!(!yaml.can_apply(true), "Apply blocked during scan");

    yaml.operation = YamlDataOperation::Applying;
    assert!(!yaml.can_check());
    assert!(!yaml.can_apply(false));
    assert!(!yaml.can_rollback(false));
}

#[test]
fn update_source_options_preserve_known_values() {
    assert_eq!(
        UPDATE_SOURCE_OPTIONS,
        [UpdateSource::GitHub, UpdateSource::Both]
    );
}
