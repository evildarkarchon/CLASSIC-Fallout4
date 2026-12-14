//! `Backups` workspace state: 4 game-target snapshots (`XSE`, `ReShade`, `Vulkan`, `ENB`),
//! refresh generation guard, mutual exclusion with active backup / Game Files scan operations,
//! and inline operation feedback.

use std::path::{Path, PathBuf};

use classic_resource_core::BackupType;
use classic_user_settings_core::UserSettings;

/// Canonical 2×2 display order for game-target backup cards.
pub const BACKUP_TARGETS: [BackupType; 4] = [
    BackupType::XSE,
    BackupType::ReShade,
    BackupType::Vulkan,
    BackupType::ENB,
];

/// Display card title for a [`BackupType`].
#[must_use]
pub const fn backup_target_title(backup_type: BackupType) -> &'static str {
    match backup_type {
        BackupType::XSE => "Script Extender (XSE)",
        BackupType::ReShade => "ReShade",
        BackupType::Vulkan => "Vulkan",
        BackupType::ENB => "ENB",
    }
}

/// Concise 1-line description rendered on each backup target card.
#[must_use]
pub const fn backup_target_description(backup_type: BackupType) -> &'static str {
    match backup_type {
        BackupType::XSE => "Backs up F4SE/SKSE/XSE loader DLLs in your game installation folder.",
        BackupType::ReShade => "Backs up ReShade DLLs and preset INI configuration files.",
        BackupType::Vulkan => "Backs up Vulkan / DXVK DLL and layer files.",
        BackupType::ENB => "Backs up ENB Series binaries, shaders, and configuration files.",
    }
}

/// Monospace tracked file pattern summary sourced directly from `classic-resource-core`.
#[must_use]
pub fn backup_tracked_files_summary(backup_type: BackupType) -> String {
    backup_type.file_patterns().join(", ")
}

/// Returns the configured Game Installation Folder only when it is non-empty and exists as a
/// directory on disk.
#[must_use]
pub fn valid_game_root(settings: &UserSettings) -> Option<PathBuf> {
    let raw = settings.game_setup_settings().game_root()?.trim();
    if raw.is_empty() {
        return None;
    }
    let path = Path::new(raw);
    path.is_dir().then(|| path.to_path_buf())
}

/// Projected UI-safe snapshot of one `BackupManager::get_backup_info` query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupTargetSnapshot {
    pub backup_type: BackupType,
    pub backup_dir: Option<PathBuf>,
    pub exists: bool,
    pub file_count: usize,
    pub last_snapshot: Option<String>,
    pub query_error: Option<String>,
}

impl BackupTargetSnapshot {
    /// Creates an empty/unbacked-up placeholder snapshot for `backup_type`.
    #[must_use]
    pub const fn empty(backup_type: BackupType) -> Self {
        Self {
            backup_type,
            backup_dir: None,
            exists: false,
            file_count: 0,
            last_snapshot: None,
            query_error: None,
        }
    }
}

/// Operation kind executed by `BackupManager`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupOperationKind {
    Create,
    Restore,
    Remove,
}

impl BackupOperationKind {
    /// Present-participle progress label for status chrome.
    #[must_use]
    pub const fn in_progress_verb(self) -> &'static str {
        match self {
            Self::Create => "Backing up",
            Self::Restore => "Restoring",
            Self::Remove => "Removing",
        }
    }
}

/// Currently executing `BackupManager` operation (enforcing at most one operation at a time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveBackupOperation {
    pub backup_type: BackupType,
    pub kind: BackupOperationKind,
}

/// Inline status/error feedback displayed inside the `Backups` workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupNotice {
    pub is_error: bool,
    pub message: String,
}

/// Complete UI-thread state for the `Backups` workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupsState {
    pub targets: [BackupTargetSnapshot; 4],
    pub refreshing: bool,
    pub refresh_generation: u64,
    pub active_operation: Option<ActiveBackupOperation>,
    pub notice: Option<BackupNotice>,
}

impl Default for BackupsState {
    fn default() -> Self {
        Self::new()
    }
}

impl BackupsState {
    /// Initializes empty snapshot metadata for all 4 backup targets.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            targets: [
                BackupTargetSnapshot::empty(BackupType::XSE),
                BackupTargetSnapshot::empty(BackupType::ReShade),
                BackupTargetSnapshot::empty(BackupType::Vulkan),
                BackupTargetSnapshot::empty(BackupType::ENB),
            ],
            refreshing: false,
            refresh_generation: 0,
            active_operation: None,
            notice: None,
        }
    }

    /// Maps a [`BackupType`] to its fixed slot index in [`Self::targets`].
    #[must_use]
    pub const fn index_of(backup_type: BackupType) -> usize {
        match backup_type {
            BackupType::XSE => 0,
            BackupType::ReShade => 1,
            BackupType::Vulkan => 2,
            BackupType::ENB => 3,
        }
    }

    /// Returns the snapshot for `backup_type`.
    #[must_use]
    pub fn snapshot(&self, backup_type: BackupType) -> &BackupTargetSnapshot {
        &self.targets[Self::index_of(backup_type)]
    }

    /// Returns whether a snapshot currently exists on disk for `backup_type`.
    #[must_use]
    pub fn exists(&self, backup_type: BackupType) -> bool {
        self.snapshot(backup_type).exists
    }

    /// Returns `true` while any `BackupManager` mutation is in flight.
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.active_operation.is_some()
    }

    /// Advances the refresh generation token and marks a metadata refresh in flight.
    pub fn begin_refresh(&mut self) -> u64 {
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.refreshing = true;
        self.refresh_generation
    }

    /// Applies refreshed metadata if `generation` is not stale; returns `true` when applied.
    pub fn apply_refresh(&mut self, generation: u64, snapshots: [BackupTargetSnapshot; 4]) -> bool {
        if generation < self.refresh_generation {
            return false;
        }
        self.refresh_generation = generation;
        self.refreshing = false;
        self.targets = snapshots;
        true
    }

    /// Clears all snapshots when `game_root` becomes unset or invalid.
    pub fn clear_snapshots(&mut self) {
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.refreshing = false;
        self.targets = [
            BackupTargetSnapshot::empty(BackupType::XSE),
            BackupTargetSnapshot::empty(BackupType::ReShade),
            BackupTargetSnapshot::empty(BackupType::Vulkan),
            BackupTargetSnapshot::empty(BackupType::ENB),
        ];
    }

    /// Sets an inline notice inside the `Backups` workspace.
    pub fn set_notice(&mut self, message: impl Into<String>, is_error: bool) {
        self.notice = Some(BackupNotice {
            is_error,
            message: message.into(),
        });
    }
}

#[cfg(test)]
#[path = "backups_tests.rs"]
mod tests;
