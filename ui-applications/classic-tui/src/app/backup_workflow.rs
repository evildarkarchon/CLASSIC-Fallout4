use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use classic_resource_core::{
    BackupOperation, BackupType, execute_backup_operation, inspect_all_backups,
    prepare_open_backups_dir,
};
use classic_shared_core::get_runtime;

use super::{App, AsyncMessage, Overlay, STATUS_CLEAR_SECONDS};

impl App {
    pub fn backup_select_next(&mut self) {
        self.backup_selected_row = (self.backup_selected_row + 1) % BackupType::ALL.len();
    }

    pub fn backup_select_prev(&mut self) {
        self.backup_selected_row = if self.backup_selected_row == 0 {
            BackupType::ALL.len() - 1
        } else {
            self.backup_selected_row - 1
        };
    }

    pub fn backup_select_row(&mut self, row: usize) {
        self.backup_selected_row = row.min(BackupType::ALL.len() - 1);
    }

    pub fn refresh_backup_statuses(&mut self) {
        let Some(game_root) = self.configured_game_root_for_backup() else {
            self.backup_exists = [false; 4];
            return;
        };
        let tx = self.async_tx.clone();

        get_runtime().spawn(async move {
            let statuses = match inspect_all_backups(&game_root).await {
                Ok(snapshots) => snapshots.map(|s| s.exists),
                Err(_) => [false; 4],
            };
            let _ = tx.send(AsyncMessage::BackupStatuses(statuses));
        });
    }

    pub fn backup_create_selected(&mut self) {
        self.run_backup_operation(self.selected_backup_type(), BackupOperation::Create);
    }

    pub fn backup_restore_selected(&mut self) {
        if !self.backup_exists[self.backup_selected_row] {
            self.scan_status = "No backup exists for selected type".to_string();
            self.status_clear_at = Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
            return;
        }

        self.run_backup_operation(self.selected_backup_type(), BackupOperation::Restore);
    }

    pub fn backup_request_remove_selected(&mut self) {
        let backup_type = self.selected_backup_type();
        if !self.backup_exists[self.backup_selected_row] {
            self.scan_status = "No backup exists for selected type".to_string();
            self.status_clear_at = Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
            return;
        }

        self.pending_backup_remove = Some(backup_type);
        self.active_overlay = Some(Overlay::ConfirmRemoveBackup(backup_type));
    }

    pub fn confirm_backup_remove(&mut self) {
        if let Some(backup_type) = self.pending_backup_remove {
            self.run_backup_operation(backup_type, BackupOperation::Remove);
        }
        self.pending_backup_remove = None;
        self.active_overlay = None;
    }

    pub fn open_backups_folder(&mut self) {
        let configured_game_root = self
            .settings
            .game_setup_settings()
            .game_root()
            .map(Path::new);
        let target = match prepare_open_backups_dir(configured_game_root, Some(&self.classic_root))
        {
            Ok(Some(target)) => target,
            Ok(None) => {
                self.scan_status =
                    "Game folder is not configured. Configure the Game Folder in Settings first."
                        .to_string();
                self.status_clear_at =
                    Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
                return;
            }
            Err(error) => {
                self.scan_status = format!("Failed to prepare backups folder: {error}");
                self.status_clear_at =
                    Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
                return;
            }
        };

        match (self.folder_opener)(target.path()) {
            Ok(_) => {
                self.scan_status = "Opened CLASSIC backups folder".to_string();
                self.status_clear_at =
                    Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
            }
            Err(error) => {
                self.scan_status = format!("Failed to open backups folder: {error}");
                self.status_clear_at =
                    Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
            }
        }
    }

    fn selected_backup_type(&self) -> BackupType {
        BackupType::ALL[self.backup_selected_row.min(BackupType::ALL.len() - 1)]
    }

    fn configured_game_root_for_backup(&self) -> Option<PathBuf> {
        self.settings
            .game_setup_settings()
            .game_root()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
    }

    fn run_backup_operation(&mut self, backup_type: BackupType, operation: BackupOperation) {
        let Some(game_root) = self.configured_game_root_for_backup() else {
            self.scan_status =
                "Game folder is not configured. Configure the Game Folder in Settings first."
                    .to_string();
            self.status_clear_at = Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
            return;
        };
        let tx = self.async_tx.clone();

        self.scan_status = format!(
            "{} {} backup...",
            operation.in_progress_verb(),
            backup_type.display_name()
        );
        self.status_clear_at = None;

        get_runtime().spawn(async move {
            let outcome = execute_backup_operation(&game_root, backup_type, operation).await;
            let statuses = outcome.refreshed_snapshots.map(|s| s.exists);

            match outcome.result {
                Ok(message) => {
                    let _ = tx.send(AsyncMessage::BackupComplete(message));
                }
                Err(message) => {
                    let _ = tx.send(AsyncMessage::BackupError(message));
                }
            }

            let _ = tx.send(AsyncMessage::BackupStatuses(statuses));
        });
    }
}
