//! Async `Task::perform` workflows for payload-free **App Update Notifications** and the
//! reviewed **`YAML Data Update Channel`**, running natively on `SharedTokioExecutor`.

use std::path::{Path, PathBuf};

use classic_update_core::yaml_update::{
    apply_yaml_data_update_with_decision, check_yaml_data_update, rollback_yaml_data_update,
};
use classic_update_core::{
    AppNotificationDisplayContent, ApprovedUpdate, GithubClient, NotificationStatus,
    UpdateCheckConfig, UpdateError, YamlApplyDisplayContent, YamlRollbackDisplayContent,
    YamlUpdateStatus, check_app_notification, describe_app_notification,
    describe_app_notification_error, describe_yaml_apply_error, describe_yaml_apply_report,
    describe_yaml_rollback_outcomes, describe_yaml_update_check_error, describe_yaml_update_status,
};
use iced::Task;

use crate::startup::CLASSIC_APP_VERSION;
use crate::workspaces::updates::{Effect, Message, YamlCheckOutcome};

/// Canonical first-party GitHub repository owner for CLASSIC update channels.
pub const GITHUB_OWNER: &str = "evildarkarchon";

/// Canonical first-party GitHub repository name for CLASSIC update channels.
pub const GITHUB_REPO: &str = "CLASSIC-Fallout4";

/// Converts a raw App Update Notification result into Rust-owned Display Content.
#[must_use]
pub fn describe_app_notification_result(
    result: Result<NotificationStatus, UpdateError>,
) -> AppNotificationDisplayContent {
    match result {
        Ok(status) => describe_app_notification(&status),
        Err(err) => describe_app_notification_error(&err),
    }
}

/// Converts a raw YAML Data Update check result into Display Content plus an optional reviewed
/// [`ApprovedUpdate`] token (populated only when compatible updates are available).
#[must_use]
pub fn describe_yaml_check_result(
    result: Result<YamlUpdateStatus, UpdateError>,
) -> YamlCheckOutcome {
    match result {
        Ok(status) => {
            let approved = ApprovedUpdate::from_status(&status)
                .filter(|decision| !decision.file_names.is_empty());
            let display = describe_yaml_update_status(&status);
            YamlCheckOutcome { display, approved }
        }
        Err(err) => YamlCheckOutcome {
            display: describe_yaml_update_check_error(&err),
            approved: None,
        },
    }
}

/// Builds the first-party [`UpdateCheckConfig`] anchored to `classic_root`'s bundled databases.
#[must_use]
pub fn build_yaml_update_config(classic_root: &Path, enabled: bool) -> UpdateCheckConfig {
    let config = if enabled {
        UpdateCheckConfig::enabled()
    } else {
        UpdateCheckConfig::disabled()
    };
    config.with_bundled_yaml_dir(classic_root.join("CLASSIC Data").join("databases"))
}

/// Executes an [`Effect`] from `workspaces::updates` on `SharedTokioExecutor`.
pub fn execute(effect: Effect) -> Task<Message> {
    match effect {
        Effect::CheckAppUpdates {
            request_id,
            is_manual,
        } => check_app_updates_task(request_id, is_manual, |request_id, is_manual, display| {
            Message::AppUpdatesChecked {
                request_id,
                is_manual,
                display,
            }
        }),
        Effect::CheckYamlDataUpdates {
            classic_root,
            enabled,
        } => check_yaml_data_task(classic_root, enabled, Message::YamlDataChecked),
        Effect::ApplyYamlDataUpdates {
            classic_root,
            enabled,
            approved,
        } => apply_yaml_data_task(classic_root, enabled, approved, Message::YamlDataApplied),
        Effect::RollbackYamlDataUpdate => rollback_yaml_data_task(Message::YamlDataRolledBack),
    }
}

/// Dispatches a non-blocking, strictly payload-free App Update Notification check.
pub fn check_app_updates_task<M, F>(request_id: u64, is_manual: bool, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(u64, bool, AppNotificationDisplayContent) -> M + Send + 'static,
{
    Task::perform(
        async move {
            let result =
                check_app_notification(GITHUB_OWNER, GITHUB_REPO, CLASSIC_APP_VERSION).await;
            describe_app_notification_result(result)
        },
        move |display| map(request_id, is_manual, display),
    )
}

/// Dispatches a manual `YAML Data Update Channel` check returning Display Content + review token.
pub fn check_yaml_data_task<M, F>(classic_root: PathBuf, enabled: bool, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(YamlCheckOutcome) -> M + Send + 'static,
{
    Task::perform(
        async move {
            let client = match GithubClient::new(GITHUB_OWNER, GITHUB_REPO) {
                Ok(client) => client,
                Err(err) => {
                    return YamlCheckOutcome {
                        display: describe_yaml_update_check_error(&err),
                        approved: None,
                    };
                }
            };
            let config = build_yaml_update_config(&classic_root, enabled);
            let result = check_yaml_data_update(&client, config).await;
            describe_yaml_check_result(result)
        },
        map,
    )
}

/// Dispatches a user-confirmed `YAML Data Update Channel` apply for an [`ApprovedUpdate`].
pub fn apply_yaml_data_task<M, F>(
    classic_root: PathBuf,
    enabled: bool,
    approved: ApprovedUpdate,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(YamlApplyDisplayContent) -> M + Send + 'static,
{
    Task::perform(
        async move {
            let client = match GithubClient::new(GITHUB_OWNER, GITHUB_REPO) {
                Ok(client) => client,
                Err(err) => return describe_yaml_apply_error(&err),
            };
            let config = build_yaml_update_config(&classic_root, enabled);
            match apply_yaml_data_update_with_decision(&client, config, &approved).await {
                Ok(report) => describe_yaml_apply_report(&report),
                Err(err) => describe_yaml_apply_error(&err),
            }
        },
        map,
    )
}

/// Dispatches a user-confirmed `YAML Data Update Channel` rollback across all shippable targets.
pub fn rollback_yaml_data_task<M, F>(map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(YamlRollbackDisplayContent) -> M + Send + 'static,
{
    Task::perform(
        async move {
            let outcomes = rollback_yaml_data_update().await;
            describe_yaml_rollback_outcomes(&outcomes)
        },
        map,
    )
}

#[cfg(test)]
#[path = "workflow_tests.rs"]
mod tests;
