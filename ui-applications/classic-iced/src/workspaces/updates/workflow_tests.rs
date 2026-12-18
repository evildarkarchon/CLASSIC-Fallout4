use std::path::Path;

use classic_shared_core::get_runtime;
use classic_update_core::{
    ApprovedYamlFile, UpdateChannel, UpdateDisplaySeverity, UpdateOverrides, YamlApplyOutcome,
    YamlCheckOutcome, YamlDataUpdateApproval, YamlRollbackOutcome, apply_yaml_data_updates,
    check_yaml_data_updates,
};
use tempfile::TempDir;

use super::*;

#[test]
fn yaml_check_result_from_disabled_and_empty_root_preserves_core_display_content() {
    let disabled_check =
        get_runtime().block_on(check_yaml_data_updates(Path::new(r"C:\CLASSIC"), false));
    assert_eq!(disabled_check.outcome, YamlCheckOutcome::Disabled);
    assert!(disabled_check.approval.is_none());

    let disabled_result = YamlCheckResult::from(disabled_check);
    assert_eq!(
        disabled_result.display.severity,
        UpdateDisplaySeverity::Notice
    );
    assert!(!disabled_result.display.can_apply);
    assert!(disabled_result.approval.is_none());

    let empty_root_check = get_runtime().block_on(check_yaml_data_updates(Path::new(""), true));
    assert_eq!(empty_root_check.outcome, YamlCheckOutcome::Failed);
    assert!(empty_root_check.error().is_some());

    let empty_root_result = YamlCheckResult::from(empty_root_check);
    assert_eq!(
        empty_root_result.display.severity,
        UpdateDisplaySeverity::Failure
    );
    assert!(!empty_root_result.display.can_apply);
    assert!(empty_root_result.approval.is_none());
}

#[test]
fn apply_yaml_data_updates_when_disabled_short_circuits_with_core_display_content() {
    let approval = YamlDataUpdateApproval::try_from_parts(
        "yaml-data-v2026.12.12".to_string(),
        vec![ApprovedYamlFile {
            name: "CLASSIC Main.yaml".to_string(),
            sha256: "b".repeat(64),
        }],
    )
    .expect("valid approval");

    let apply = get_runtime().block_on(apply_yaml_data_updates(
        Path::new(r"C:\CLASSIC"),
        false,
        &approval,
    ));
    assert_eq!(apply.outcome, YamlApplyOutcome::Disabled);
    assert_eq!(apply.display.severity, UpdateDisplaySeverity::Notice);
    assert_eq!(apply.display.installed_count, 0);
    assert_eq!(apply.display.failed_count, 0);
    assert!(!apply.display.requires_recheck);
}

#[test]
fn sandboxed_sync_rollback_runs_cleanly_on_spawn_blocking() {
    let cache_root = TempDir::new().expect("temp cache root");
    let channel =
        UpdateChannel::custom(UpdateOverrides::default().with_cache_root(cache_root.path()))
            .expect("custom channel");

    let rollback = get_runtime().block_on(async move {
        tokio::task::spawn_blocking(move || channel.rollback_yaml_data_updates())
            .await
            .expect("blocking rollback task should join")
    });
    assert_eq!(rollback.outcome, YamlRollbackOutcome::NoPreviousVersion);
    assert_eq!(rollback.display.severity, UpdateDisplaySeverity::Info);
    assert!(rollback.errors().is_empty());
}
