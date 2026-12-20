//! Game-target backup management for Bethesda game installations.
//!
//! This crate owns the stateless game-target backup policy for modding-related
//! file groups (`XSE`, `ReShade`, `Vulkan`, `ENB`) under `<game_root>/CLASSIC_Backups`,
//! together with read-only and on-demand "Open CLASSIC Backups" folder resolution
//! (ADR-0026).

/// Stateless game-target backup, restore, removal, inspection, and folder resolution.
pub mod backup;

pub use backup::{
    BackupError, BackupInfo, BackupOperation, BackupOperationOutcome, BackupTargetSnapshot,
    BackupType, GAME_BACKUPS_DIR_NAME, INSTALLATION_BACKUPS_DIR_NAME, OpenBackupsDir,
    create_backup, default_backup_dir, execute_backup_operation, format_operation_error,
    format_operation_success, inspect_all_backups, inspect_backup, prepare_open_backups_dir,
    remove_backup, resolve_open_backups_dir, restore_backup, validate_game_root,
};
