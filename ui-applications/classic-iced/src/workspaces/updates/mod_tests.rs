use std::path::Path;

use classic_update_core::{
    AppNotificationDisplay, ApprovedUpdate, Classification, DEFAULT_RELEASES_URL,
    NotificationStatus, UpdateDisplaySeverity, YamlApplyDisplayContent, YamlCheckDisplayContent,
    YamlCompatibleFileSummary, YamlRollbackDisplayContent, describe_app_notification,
};
use classic_user_settings_core::{UserSettings, UserSettingsUpdate, UserSettingsUpdatePreview};

use crate::shell::modals::{ActiveModal, DecisionKind};
use crate::shell::signal::ShellSignal;

use super::*;

fn idle_ctx(root: &Path) -> UpdatesContext<'_> {
    UpdatesContext {
        classic_root: root,
        update_check_enabled: true,
        is_scan_or_recovery_active: false,
        shutting_down: false,
    }
}

#[test]
fn app_update_banner_dismisses_update_available_but_persists_deprecated() {
    let root = Path::new(r"C:\CLASSIC");
    let mut ws = UpdatesWorkspace::new();

    // Startup check (silent on status bar)
    let startup_settings = UserSettings::published_defaults();
    let Some(Effect::CheckAppUpdates {
        request_id: req1,
        is_manual: false,
    }) = ws.begin_startup_app_update_check(&startup_settings)
    else {
        panic!("expected startup CheckAppUpdates effect");
    };
    assert!(ws.is_app_check_in_flight());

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
    let startup_done = ws.reduce(
        Message::AppUpdatesChecked {
            request_id: req1,
            is_manual: false,
            display: update_available,
        },
        idle_ctx(root),
    );
    assert!(
        startup_done.signals.is_empty(),
        "startup app update check must stay silent on bottom status bar"
    );
    assert!(!ws.is_app_check_in_flight());

    // Non-HTTPS CTA falls back to DEFAULT_RELEASES_URL.
    let (banner, dismissible) = ws.app_update_banner_data().expect("UpdateAvailable banner");
    assert!(dismissible);
    assert_eq!(
        AppUpdateState::validated_cta_url(banner).as_deref(),
        Some(DEFAULT_RELEASES_URL)
    );

    // Dismissing hides UpdateAvailable for the session.
    let _ = ws.reduce(Message::DismissAppUpdateBanner, idle_ctx(root));
    assert!(ws.app_update_banner_data().is_none());

    // Manual trigger emits CheckAppUpdates(is_manual: true) and updates bottom status.
    let manual = ws.reduce(Message::CheckAppUpdatesManual, idle_ctx(root));
    let req2 = match manual.effects.as_slice() {
        [
            Effect::CheckAppUpdates {
                request_id,
                is_manual: true,
            },
        ] => *request_id,
        other => panic!("expected manual CheckAppUpdates effect, got {other:?}"),
    };
    assert!(matches!(
        manual.signals.as_slice(),
        [ShellSignal::SetBottomStatus(_)]
    ));

    // Duplicate manual trigger while checking is ignored.
    assert!(
        ws.reduce(Message::CheckAppUpdatesManual, idle_ctx(root))
            .effects
            .is_empty()
    );

    // Stale response with older request_id is ignored.
    let stale = ws.reduce(
        Message::AppUpdatesChecked {
            request_id: req1,
            is_manual: false,
            display: describe_app_notification(&NotificationStatus {
                classification: Classification::UpToDate,
                latest_version: "9.1.0".to_string(),
                published_at: String::new(),
                min_supported_version: None,
                display: None,
                parse_error: None,
            }),
        },
        idle_ctx(root),
    );
    assert!(stale.signals.is_empty());
    assert!(ws.is_app_check_in_flight());

    // DeprecatedClient overrides session dismissal and is NOT dismissible.
    let deprecated = describe_app_notification(&NotificationStatus {
        classification: Classification::DeprecatedClient,
        latest_version: "10.0.0".to_string(),
        published_at: "2026-12-12T00:00:00Z".to_string(),
        min_supported_version: Some("9.5.0".to_string()),
        display: None,
        parse_error: None,
    });
    let manual_done = ws.reduce(
        Message::AppUpdatesChecked {
            request_id: req2,
            is_manual: true,
            display: deprecated,
        },
        idle_ctx(root),
    );
    assert!(matches!(
        manual_done.signals.as_slice(),
        [ShellSignal::SetBottomStatus(_)]
    ));
    let (_banner, dismissible) = ws.app_update_banner_data().expect("Deprecated banner");
    assert!(!dismissible);

    // Dismissing DeprecatedClient has no effect.
    let _ = ws.reduce(Message::DismissAppUpdateBanner, idle_ctx(root));
    let (_banner, dismissible) = ws
        .app_update_banner_data()
        .expect("Deprecated banner must remain persistent");
    assert!(!dismissible);

    // OpenReleaseUrl emits ShellSignal::OpenExternalUrl.
    let open = ws.reduce(
        Message::OpenReleaseUrl(DEFAULT_RELEASES_URL.to_string()),
        idle_ctx(root),
    );
    assert_eq!(
        open.signals,
        vec![ShellSignal::OpenExternalUrl(
            DEFAULT_RELEASES_URL.to_string()
        )]
    );
}

#[test]
fn startup_app_update_check_respects_update_check_preference() {
    let mut ws = UpdatesWorkspace::new();
    let defaults = UserSettings::published_defaults();
    let UserSettingsUpdatePreview::Accepted(accepted) =
        defaults.preview_bootstrap(UserSettingsUpdate::new().with_update_check(false))
    else {
        panic!("expected accepted bootstrap preview");
    };
    let temp = tempfile::TempDir::new().expect("temp dir");
    accepted.commit(temp.path()).expect("commit");
    let disabled = UserSettings::open(temp.path());

    assert!(ws.begin_startup_app_update_check(&disabled).is_none());
    assert!(!ws.is_app_check_in_flight());
}

#[test]
fn yaml_data_update_check_apply_and_rollback_enforce_scan_exclusion_and_confirmation() {
    let root = Path::new(r"C:\CLASSIC");
    let mut ws = UpdatesWorkspace::new();
    assert!(!ws.is_yaml_update_in_flight());

    // 1. Check starts in-flight lock and emits CheckYamlDataUpdates.
    let check_out = ws.reduce(Message::YamlDataCheck, idle_ctx(root));
    assert!(ws.is_yaml_update_in_flight());
    assert_eq!(
        check_out.effects,
        vec![Effect::CheckYamlDataUpdates {
            classic_root: root.to_path_buf(),
            enabled: true,
        }]
    );
    assert!(matches!(
        check_out.signals.as_slice(),
        [ShellSignal::SetBottomStatus(_)]
    ));

    // Shell can record & clear lock notices cleanly while busy.
    ws.record_lock_notice("Navigation is locked while a YAML Data update is in progress.");
    assert!(ws.yaml_updates().lock_notice.is_some());

    // 2. Finishing Check clears lock & lock_notice and arms approved_update.
    let approved = ApprovedUpdate {
        release_tag: "yaml-data-v2026.12.12".to_string(),
        file_names: vec!["CLASSIC Main.yaml".to_string()],
        file_sha256: vec!["d".repeat(64)],
    };
    let checked = ws.reduce(
        Message::YamlDataChecked(YamlCheckOutcome {
            display: YamlCheckDisplayContent {
                severity: UpdateDisplaySeverity::Notice,
                headline: "1 compatible YAML Data file available in release yaml-data-v2026.12.12."
                    .to_string(),
                detail_lines: Vec::new(),
                release_tag: Some("yaml-data-v2026.12.12".to_string()),
                published_at: Some("2026-12-12T00:00:00Z".to_string()),
                compatible_files: vec![YamlCompatibleFileSummary {
                    name: "CLASSIC Main.yaml".to_string(),
                    schema_version: "1.0".to_string(),
                    size_bytes: 1024,
                    summary: "CLASSIC Main.yaml (schema 1.0, 1024 bytes)".to_string(),
                }],
                incompatible_files: Vec::new(),
                upgrade_notice: None,
                can_apply: true,
            },
            approved: Some(approved.clone()),
        }),
        idle_ctx(root),
    );
    assert!(!ws.is_yaml_update_in_flight());
    assert!(ws.yaml_updates().lock_notice.is_none());
    assert!(matches!(
        checked.signals.as_slice(),
        [ShellSignal::SetBottomStatus(_)]
    ));

    // 3. While scan/recovery is active, Apply and Rollback requests are blocked with lock notice.
    let scan_ctx = UpdatesContext {
        is_scan_or_recovery_active: true,
        ..idle_ctx(root)
    };
    let blocked_apply = ws.reduce(Message::YamlDataRequestApply, scan_ctx);
    assert!(blocked_apply.effects.is_empty());
    assert!(matches!(
        blocked_apply.signals.as_slice(),
        [ShellSignal::SetBottomStatus(_)]
    ));
    assert!(ws.yaml_updates().lock_notice.is_some());

    ws.clear_lock_notice();
    assert!(ws.yaml_updates().lock_notice.is_none());

    let blocked_rollback = ws.reduce(Message::YamlDataRequestRollback, scan_ctx);
    assert!(blocked_rollback.effects.is_empty());
    assert!(ws.yaml_updates().lock_notice.is_some());

    // 4. When idle, Apply request emits Decision confirmation modal naming release_tag.
    let modal_out = ws.reduce(Message::YamlDataRequestApply, idle_ctx(root));
    assert!(modal_out.effects.is_empty());
    let Some(ShellSignal::OpenModal(ActiveModal::Decision {
        kind: DecisionKind::ApplyYamlDataUpdates {
            approved: modal_approved,
        },
        body,
        ..
    })) = modal_out.signals.first()
    else {
        panic!("expected OpenModal(Decision::ApplyYamlDataUpdates)");
    };
    assert_eq!(modal_approved, &approved);
    assert!(body.contains("yaml-data-v2026.12.12"));

    // 5. Confirming Apply locks navigation and emits ApplyYamlDataUpdates.
    let apply_out = ws.confirm_yaml_apply(approved, idle_ctx(root));
    assert!(ws.is_yaml_update_in_flight());
    assert!(matches!(
        apply_out.effects.as_slice(),
        [Effect::ApplyYamlDataUpdates { enabled: true, .. }]
    ));

    // 6. Completing Apply clears lock AND clears approved_update (one Check per Apply).
    let applied = ws.reduce(
        Message::YamlDataApplied(YamlApplyDisplayContent {
            severity: UpdateDisplaySeverity::Success,
            headline: "Installed 1 YAML Data file. Previous copies are retained for rollback."
                .to_string(),
            detail_lines: Vec::new(),
            installed_lines: vec![
                "CLASSIC Main.yaml (schema 1.0, previous copy retained)".to_string(),
            ],
            failed_lines: Vec::new(),
            installed_count: 1,
            failed_count: 0,
            requires_recheck: false,
        }),
        idle_ctx(root),
    );
    assert!(!ws.is_yaml_update_in_flight());
    assert!(ws.yaml_updates().approved_update.is_none());
    assert!(matches!(
        applied.signals.as_slice(),
        [ShellSignal::SetBottomStatus(_)]
    ));

    // 7. Rollback confirmation modal -> confirm_yaml_rollback -> completion.
    let rb_modal = ws.reduce(Message::YamlDataRequestRollback, idle_ctx(root));
    assert!(matches!(
        rb_modal.signals.as_slice(),
        [ShellSignal::OpenModal(ActiveModal::Decision {
            kind: DecisionKind::RollbackYamlDataUpdate,
            ..
        })]
    ));

    let rb_start = ws.confirm_yaml_rollback(idle_ctx(root));
    assert!(ws.is_yaml_update_in_flight());
    assert_eq!(rb_start.effects, vec![Effect::RollbackYamlDataUpdate]);

    let rb_done = ws.reduce(
        Message::YamlDataRolledBack(YamlRollbackDisplayContent {
            severity: UpdateDisplaySeverity::Success,
            headline: "Rolled back 1 YAML Data file.".to_string(),
            detail_lines: vec!["CLASSIC Main.yaml: restored previous copy".to_string()],
            rolled_back: vec!["CLASSIC Main.yaml".to_string()],
            no_previous_version: Vec::new(),
            failed: Vec::new(),
        }),
        idle_ctx(root),
    );
    assert!(!ws.is_yaml_update_in_flight());
    assert!(matches!(
        rb_done.signals.as_slice(),
        [ShellSignal::SetBottomStatus(_)]
    ));
}
