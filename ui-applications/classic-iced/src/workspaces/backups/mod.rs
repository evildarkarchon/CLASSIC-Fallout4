//! `Backups` vertical workspace: 4 game-target snapshots (`XSE`, `ReShade`, `Vulkan`, `ENB`),
//! refresh generation guard, mutual exclusion with active backup / Game Files scan operations,
//! scoped MVU reducer, async `BackupManager` workflows, and 2×2 card view.

pub mod view;
pub mod workflow;

use std::path::{Path, PathBuf};

use classic_resource_core::{BackupType, OpenBackupsDir, resolve_open_backups_dir};
use classic_user_settings_core::UserSettings;

use crate::shell::modals::{ActiveModal, DecisionKind};
use crate::shell::signal::{SettingsSection, ShellSignal};

pub use workflow::BackupOperationOutcome;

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

/// Read-only shell context supplied to [`BackupsWorkspace::reduce`] and
/// [`BackupsWorkspace::confirm_operation`].
#[derive(Debug, Clone, Copy)]
pub struct BackupsContext<'a> {
    pub classic_root: &'a Path,
    pub settings: &'a UserSettings,
    pub is_game_files_scan_active: bool,
    pub shutting_down: bool,
}

/// Scoped MVU messages owned by the `Backups` workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    OpenFolder,
    ConfigureGameFolder,
    Refreshed {
        generation: u64,
        snapshots: [BackupTargetSnapshot; 4],
    },
    RequestCreate(BackupType),
    RequestRestore(BackupType),
    RequestRemove(BackupType),
    OperationFinished(BackupOperationOutcome),
    OpenFolderFinished(Result<(), String>),
}

/// Pure side-effect intents emitted by [`BackupsWorkspace`] and executed by [`workflow::execute`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    RefreshStatuses {
        game_root: PathBuf,
        generation: u64,
    },
    RunOperation {
        game_root: PathBuf,
        backup_type: BackupType,
        kind: BackupOperationKind,
    },
    OpenBackupsDir(OpenBackupsDir),
}

/// Combined effects and cross-workspace shell signals returned by [`BackupsWorkspace`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub effects: Vec<Effect>,
    pub signals: Vec<ShellSignal>,
}

impl Outcome {
    /// Creates an empty outcome carrying neither effects nor shell signals.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            effects: Vec::new(),
            signals: Vec::new(),
        }
    }

    /// Creates an outcome carrying a single workspace [`Effect`].
    #[must_use]
    pub fn with_effect(effect: Effect) -> Self {
        Self {
            effects: vec![effect],
            signals: Vec::new(),
        }
    }

    /// Creates an outcome carrying a single [`ShellSignal`].
    #[must_use]
    pub fn with_signal(signal: ShellSignal) -> Self {
        Self {
            effects: Vec::new(),
            signals: vec![signal],
        }
    }
}

/// Complete UI-thread state and pure reducer for the `Backups` workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupsWorkspace {
    pub targets: [BackupTargetSnapshot; 4],
    pub refreshing: bool,
    pub refresh_generation: u64,
    pub active_operation: Option<ActiveBackupOperation>,
    pub notice: Option<BackupNotice>,
    last_game_root: Option<String>,
}

impl Default for BackupsWorkspace {
    fn default() -> Self {
        Self::new()
    }
}

impl BackupsWorkspace {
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
            last_game_root: None,
        }
    }

    /// Initializes `BackupsWorkspace` tracking the current configured `game_root` from
    /// [`UserSettings`] so unrelated settings commits do not trigger redundant status refreshes.
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        let mut workspace = Self::new();
        workspace.last_game_root = settings
            .game_setup_settings()
            .game_root()
            .map(str::to_string);
        workspace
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

    /// Requests a snapshot status refresh for the currently configured `game_root` (or clears
    /// cached snapshots when `game_root` is unset or does not exist on disk).
    pub fn request_refresh(&mut self, settings: &UserSettings, _classic_root: &Path) -> Outcome {
        self.last_game_root = settings
            .game_setup_settings()
            .game_root()
            .map(str::to_string);
        self.refresh_for_settings(settings)
    }

    /// Synchronizes cached snapshots after `UserSettings` changes (e.g., Settings save/reload or
    /// `Game Setup Intake` commit).
    ///
    /// Emits [`Effect::RefreshStatuses`] only when the configured `game_root` changed and points
    /// to an existing directory; clears stale snapshots if `game_root` became unset or invalid.
    pub fn on_settings_updated(&mut self, settings: &UserSettings) -> Outcome {
        let next_game_root = settings
            .game_setup_settings()
            .game_root()
            .map(str::to_string);
        if next_game_root != self.last_game_root {
            self.last_game_root = next_game_root;
            return self.refresh_for_settings(settings);
        }
        if valid_game_root(settings).is_none()
            && (self.refreshing
                || self
                    .targets
                    .iter()
                    .any(|t| t.exists || t.backup_dir.is_some() || t.query_error.is_some()))
        {
            self.clear_snapshots();
        }
        Outcome::empty()
    }

    /// Dispatches a confirmed `BackupManager` mutation (`Create`, `Restore`, or `Remove`).
    ///
    /// Called both directly on first-time backup creation and by `App` after the user confirms a
    /// `DecisionKind::{OverwriteBackup, RestoreBackup, RemoveBackup}` modal.
    pub fn confirm_operation(
        &mut self,
        kind: BackupOperationKind,
        backup_type: BackupType,
        ctx: BackupsContext<'_>,
    ) -> Outcome {
        if !self.can_run_mutation(ctx) {
            return Outcome::empty();
        }
        let Some(game_root) = valid_game_root(ctx.settings) else {
            return Outcome::empty();
        };
        let title = backup_target_title(backup_type);
        self.active_operation = Some(ActiveBackupOperation { backup_type, kind });
        self.notice = None;
        Outcome {
            effects: vec![Effect::RunOperation {
                game_root,
                backup_type,
                kind,
            }],
            signals: vec![ShellSignal::SetBottomStatus(format!(
                "{} {title} backup…",
                kind.in_progress_verb()
            ))],
        }
    }

    /// Pure MVU reducer for all `Backups` workspace messages.
    pub fn reduce(&mut self, msg: Message, ctx: BackupsContext<'_>) -> Outcome {
        match msg {
            Message::OpenFolder => {
                let configured_game_root = ctx
                    .settings
                    .game_setup_settings()
                    .game_root()
                    .map(Path::new);
                if let Some(target) =
                    resolve_open_backups_dir(configured_game_root, Some(ctx.classic_root))
                {
                    Outcome::with_effect(Effect::OpenBackupsDir(target))
                } else {
                    Outcome::with_signal(ShellSignal::OpenModal(
                        ActiveModal::BackupsFolderUnavailable,
                    ))
                }
            }
            Message::ConfigureGameFolder => {
                Outcome::with_signal(ShellSignal::OpenSettingsSection(SettingsSection::Paths))
            }
            Message::Refreshed {
                generation,
                snapshots,
            } => {
                self.apply_refresh(generation, snapshots);
                Outcome::empty()
            }
            Message::RequestCreate(backup_type) => self.request_create(backup_type, ctx),
            Message::RequestRestore(backup_type) => self.request_restore(backup_type, ctx),
            Message::RequestRemove(backup_type) => self.request_remove(backup_type, ctx),
            Message::OperationFinished(outcome) => self.handle_operation_finished(outcome),
            Message::OpenFolderFinished(result) => match result {
                Ok(()) => Outcome::empty(),
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to open backups folder");
                    Outcome::with_signal(ShellSignal::SetBottomStatus(err))
                }
            },
        }
    }

    fn refresh_for_settings(&mut self, settings: &UserSettings) -> Outcome {
        if let Some(game_root) = valid_game_root(settings) {
            let generation = self.begin_refresh();
            Outcome::with_effect(Effect::RefreshStatuses {
                game_root,
                generation,
            })
        } else {
            self.clear_snapshots();
            Outcome::empty()
        }
    }

    fn can_run_mutation(&self, ctx: BackupsContext<'_>) -> bool {
        !self.is_busy()
            && !ctx.is_game_files_scan_active
            && !ctx.shutting_down
            && valid_game_root(ctx.settings).is_some()
    }

    fn request_create(&mut self, backup_type: BackupType, ctx: BackupsContext<'_>) -> Outcome {
        if !self.can_run_mutation(ctx) {
            return Outcome::empty();
        }
        if self.exists(backup_type) {
            let title = backup_target_title(backup_type);
            return Outcome::with_signal(ShellSignal::OpenModal(ActiveModal::Decision {
                kind: DecisionKind::OverwriteBackup { backup_type },
                title: format!("Overwrite {title} Backup?"),
                body: format!(
                    "A {title} backup snapshot already exists. Creating a new backup will replace the existing snapshot."
                ),
                confirm_label: "Overwrite Backup".to_string(),
                cancel_label: "Cancel".to_string(),
            }));
        }
        self.confirm_operation(BackupOperationKind::Create, backup_type, ctx)
    }

    fn request_restore(&mut self, backup_type: BackupType, ctx: BackupsContext<'_>) -> Outcome {
        if !self.can_run_mutation(ctx) || !self.exists(backup_type) {
            return Outcome::empty();
        }
        let title = backup_target_title(backup_type);
        Outcome::with_signal(ShellSignal::OpenModal(ActiveModal::Decision {
            kind: DecisionKind::RestoreBackup { backup_type },
            title: format!("Restore {title} Backup?"),
            body: format!(
                "Restoring {title} will overwrite matching files in your game installation folder with the saved backup snapshot."
            ),
            confirm_label: "Restore Files".to_string(),
            cancel_label: "Cancel".to_string(),
        }))
    }

    fn request_remove(&mut self, backup_type: BackupType, ctx: BackupsContext<'_>) -> Outcome {
        if !self.can_run_mutation(ctx) || !self.exists(backup_type) {
            return Outcome::empty();
        }
        let title = backup_target_title(backup_type);
        Outcome::with_signal(ShellSignal::OpenModal(ActiveModal::Decision {
            kind: DecisionKind::RemoveBackup { backup_type },
            title: format!("Remove {title} Backup?"),
            body: format!(
                "Permanently delete the saved {title} backup snapshot? This cannot be undone."
            ),
            confirm_label: "Remove Permanently".to_string(),
            cancel_label: "Cancel".to_string(),
        }))
    }

    fn handle_operation_finished(&mut self, outcome: BackupOperationOutcome) -> Outcome {
        self.active_operation = None;
        self.refreshing = false;
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.targets = outcome.refreshed_snapshots;
        let status = match outcome.result {
            Ok(msg) => {
                self.set_notice(msg.clone(), false);
                msg
            }
            Err(err) => {
                tracing::warn!(
                    backup_type = ?outcome.backup_type,
                    kind = ?outcome.kind,
                    error = %err,
                    "BackupManager operation failed"
                );
                self.set_notice(err.clone(), true);
                err
            }
        };
        Outcome::with_signal(ShellSignal::SetBottomStatus(status))
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
