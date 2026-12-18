//! Async `Task::perform` workflows for payload-free **App Update Notifications** and the
//! reviewed **`YAML Data Update Channel`**, running natively on `SharedTokioExecutor`.

use std::path::PathBuf;

use classic_update_core::{
    AppNotificationDisplayContent, UpdateDisplaySeverity, YamlApplyDisplayContent,
    YamlDataUpdateApproval, YamlRollbackDisplayContent, apply_yaml_data_updates, check_app_updates,
    check_yaml_data_updates, rollback_yaml_data_updates,
};
use iced::Task;

use crate::startup::CLASSIC_APP_VERSION;
use crate::workspaces::updates::{Effect, Message, YamlCheckResult};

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
            approval,
        } => apply_yaml_data_task(classic_root, enabled, approval, Message::YamlDataApplied),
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
        async move { check_app_updates(CLASSIC_APP_VERSION).await.display },
        move |display| map(request_id, is_manual, display),
    )
}

/// Dispatches a manual `YAML Data Update Channel` check returning Display Content + approval.
pub fn check_yaml_data_task<M, F>(classic_root: PathBuf, enabled: bool, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(YamlCheckResult) -> M + Send + 'static,
{
    Task::perform(
        async move { YamlCheckResult::from(check_yaml_data_updates(&classic_root, enabled).await) },
        map,
    )
}

/// Dispatches a user-confirmed `YAML Data Update Channel` apply for a [`YamlDataUpdateApproval`].
pub fn apply_yaml_data_task<M, F>(
    classic_root: PathBuf,
    enabled: bool,
    approval: YamlDataUpdateApproval,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(YamlApplyDisplayContent) -> M + Send + 'static,
{
    Task::perform(
        async move {
            apply_yaml_data_updates(&classic_root, enabled, &approval)
                .await
                .display
        },
        map,
    )
}

/// Dispatches a user-confirmed synchronous `YAML Data Update Channel` rollback off the UI thread.
pub fn rollback_yaml_data_task<M, F>(map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(YamlRollbackDisplayContent) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(rollback_yaml_data_updates)
                .await
                .map(|rollback| rollback.display)
                .unwrap_or_else(|err| YamlRollbackDisplayContent {
                    severity: UpdateDisplaySeverity::Failure,
                    headline: format!("YAML Data rollback worker failed: {err}"),
                    detail_lines: Vec::new(),
                    rolled_back: Vec::new(),
                    no_previous_version: Vec::new(),
                    failed: Vec::new(),
                })
        },
        map,
    )
}

#[cfg(test)]
#[path = "workflow_tests.rs"]
mod tests;
