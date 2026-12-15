//! Async `Backups` workflows wrapping `classic-resource-core`'s `BackupManager` and
//! `OpenBackupsDir` preparation/opening on `SharedTokioExecutor`.

use std::path::PathBuf;

use classic_resource_core::{BackupInfo, BackupManager, BackupType, OpenBackupsDir};
use iced::Task;

use super::{
    BACKUP_TARGETS, BackupOperationKind, BackupTargetSnapshot, Effect, Message, backup_target_title,
};

/// Outcome returned when a `BackupManager` create/restore/remove operation finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupOperationOutcome {
    pub backup_type: BackupType,
    pub kind: BackupOperationKind,
    pub result: Result<String, String>,
    pub refreshed_snapshots: [BackupTargetSnapshot; 4],
}

/// Converts a `classic-resource-core` [`BackupInfo`] into a pure UI [`BackupTargetSnapshot`].
#[must_use]
pub fn snapshot_from_backup_info(info: BackupInfo) -> BackupTargetSnapshot {
    let last_snapshot = info
        .created_at
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string());
    BackupTargetSnapshot {
        backup_type: info.backup_type,
        backup_dir: Some(info.backup_dir),
        exists: info.exists,
        file_count: info.file_count,
        last_snapshot,
        query_error: None,
    }
}

/// Queries `BackupManager::get_backup_info` for all 4 game-target backup types.
pub async fn query_all_backup_infos(game_root: PathBuf) -> [BackupTargetSnapshot; 4] {
    let manager = BackupManager::new(game_root, None);
    let mut snapshots = [
        BackupTargetSnapshot::empty(BackupType::XSE),
        BackupTargetSnapshot::empty(BackupType::ReShade),
        BackupTargetSnapshot::empty(BackupType::Vulkan),
        BackupTargetSnapshot::empty(BackupType::ENB),
    ];

    for (index, backup_type) in BACKUP_TARGETS.into_iter().enumerate() {
        snapshots[index] = match manager.get_backup_info(backup_type).await {
            Ok(info) => snapshot_from_backup_info(info),
            Err(err) => BackupTargetSnapshot {
                backup_type,
                backup_dir: None,
                exists: false,
                file_count: 0,
                last_snapshot: None,
                query_error: Some(err.to_string()),
            },
        };
    }

    snapshots
}

/// Executes one `BackupManager` mutation (`Create`, `Restore`, or `Remove`) and immediately
/// refreshes all 4 target snapshots so card state stays synchronized with disk.
pub async fn execute_backup_operation(
    game_root: PathBuf,
    backup_type: BackupType,
    kind: BackupOperationKind,
) -> BackupOperationOutcome {
    let manager = BackupManager::new(game_root.clone(), None);
    let title = backup_target_title(backup_type);

    let result = match kind {
        BackupOperationKind::Create => match manager.create_backup(backup_type).await {
            Ok(info) => Ok(format!(
                "{title} backup created ({} file{}).",
                info.file_count,
                if info.file_count == 1 { "" } else { "s" }
            )),
            Err(err) => Err(format!("Failed to create {title} backup: {err}")),
        },
        BackupOperationKind::Restore => match manager.restore_backup(backup_type).await {
            Ok(count) => Ok(format!(
                "{title} backup restored ({count} file{}).",
                if count == 1 { "" } else { "s" }
            )),
            Err(err) => Err(format!("Failed to restore {title} backup: {err}")),
        },
        BackupOperationKind::Remove => match manager.remove_backup(backup_type).await {
            Ok(()) => Ok(format!("{title} backup removed.")),
            Err(err) => Err(format!("Failed to remove {title} backup: {err}")),
        },
    };

    let refreshed_snapshots = query_all_backup_infos(game_root).await;

    BackupOperationOutcome {
        backup_type,
        kind,
        result,
        refreshed_snapshots,
    }
}

/// Prepares (creating `<game_root>/CLASSIC_Backups` on demand when valid) and opens the resolved
/// backups directory in the OS file manager.
pub fn open_backups_dir_blocking(target: &OpenBackupsDir) -> Result<(), String> {
    if target.should_create_if_missing() {
        std::fs::create_dir_all(target.path()).map_err(|err| {
            format!(
                "Failed to prepare backups folder `{}`: {err}",
                target.path().display()
            )
        })?;
    }
    open::that_detached(target.path()).map_err(|err| {
        format!(
            "Failed to open backups folder `{}`: {err}",
            target.path().display()
        )
    })
}

/// Dispatches an async `BackupManager::get_backup_info` refresh across all 4 targets.
pub fn refresh_backup_infos_task<M, F>(game_root: PathBuf, generation: u64, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(u64, [BackupTargetSnapshot; 4]) -> M + Send + 'static,
{
    Task::perform(query_all_backup_infos(game_root), move |snapshots| {
        map(generation, snapshots)
    })
}

/// Dispatches one `BackupManager` mutation (`Create`, `Restore`, or `Remove`) on the shared
/// runtime.
pub fn run_backup_operation_task<M, F>(
    game_root: PathBuf,
    backup_type: BackupType,
    kind: BackupOperationKind,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(BackupOperationOutcome) -> M + Send + 'static,
{
    Task::perform(execute_backup_operation(game_root, backup_type, kind), map)
}

/// Dispatches creating (if needed) and opening the resolved backups folder on a blocking worker.
pub fn open_backups_dir_task<M, F>(target: OpenBackupsDir, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<(), String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || open_backups_dir_blocking(&target))
                .await
                .unwrap_or_else(|err| Err(format!("Open backups worker failed: {err}")))
        },
        map,
    )
}

/// Executes a scoped [`Effect`] from `BackupsWorkspace` into an Iced [`Task<Message>`].
pub fn execute(effect: Effect) -> Task<Message> {
    match effect {
        Effect::RefreshStatuses {
            game_root,
            generation,
        } => refresh_backup_infos_task(game_root, generation, |generation, snapshots| {
            Message::Refreshed {
                generation,
                snapshots,
            }
        }),
        Effect::RunOperation {
            game_root,
            backup_type,
            kind,
        } => run_backup_operation_task(game_root, backup_type, kind, Message::OperationFinished),
        Effect::OpenBackupsDir(target) => {
            open_backups_dir_task(target, Message::OpenFolderFinished)
        }
    }
}

#[cfg(test)]
#[path = "workflow_tests.rs"]
mod tests;
