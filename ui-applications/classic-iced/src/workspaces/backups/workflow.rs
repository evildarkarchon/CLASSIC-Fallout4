//! Thin async `Backups` workflows delegating to `classic-resource-core`'s stateless
//! game-target backup operations on `SharedTokioExecutor`.

use std::path::PathBuf;

use classic_resource_core::{
    BackupOperation, BackupOperationOutcome, BackupTargetSnapshot, BackupType, OpenBackupsDir,
    execute_backup_operation as core_execute_backup_operation, inspect_all_backups,
};
use iced::Task;

use super::{Effect, Message};

/// Inspects all 4 game-target backups under `game_root`.
pub async fn query_all_backup_infos(game_root: PathBuf) -> [BackupTargetSnapshot; 4] {
    inspect_all_backups(&game_root)
        .await
        .unwrap_or_else(|_| BackupTargetSnapshot::empty_all())
}

/// Executes one backup mutation (`Create`, `Restore`, or `Remove`) and returns
/// the canonical summary message alongside refreshed 4-target snapshots.
pub async fn execute_backup_operation(
    game_root: PathBuf,
    backup_type: BackupType,
    kind: BackupOperation,
) -> BackupOperationOutcome {
    core_execute_backup_operation(&game_root, backup_type, kind).await
}

/// Prepares (creating `<game_root>/CLASSIC_Backups` on demand when valid) and opens
/// the resolved backups directory in the OS file manager.
pub fn open_backups_dir_blocking(target: &OpenBackupsDir) -> Result<(), String> {
    let path = target.prepare().map_err(|err| {
        format!(
            "Failed to prepare backups folder `{}`: {err}",
            target.path().display()
        )
    })?;
    open::that_detached(path)
        .map_err(|err| format!("Failed to open backups folder `{}`: {err}", path.display()))
}

/// Dispatches an async 4-target backup inspection refresh.
pub fn refresh_backup_infos_task<M, F>(game_root: PathBuf, generation: u64, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(u64, [BackupTargetSnapshot; 4]) -> M + Send + 'static,
{
    Task::perform(query_all_backup_infos(game_root), move |snapshots| {
        map(generation, snapshots)
    })
}

/// Dispatches one backup mutation (`Create`, `Restore`, or `Remove`) on the shared runtime.
pub fn run_backup_operation_task<M, F>(
    game_root: PathBuf,
    backup_type: BackupType,
    kind: BackupOperation,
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
