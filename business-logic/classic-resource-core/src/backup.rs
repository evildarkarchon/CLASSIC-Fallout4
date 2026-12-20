//! Stateless game-target backup management for Bethesda game installations.
//!
//! Manages per-target (`XSE`, `ReShade`, `Vulkan`, `ENB`) snapshots under
//! `<game_root>/CLASSIC_Backups/<Target>_Backup`, plus "Open CLASSIC Backups"
//! folder resolution and on-demand directory preparation.
//!
//! Key invariants enforced here:
//! - Every mutating or inspecting operation validates that `game_root` is a
//!   non-empty existing directory (never falling back to an installation root).
//! - File and directory patterns match ASCII case-insensitively; directory
//!   patterns (such as `enbseries`) are copied and restored recursively while
//!   skipping symlinks.
//! - [`create_backup`] matches files before touching disk and uses
//!   stage-then-swap under `<game_root>/CLASSIC_Backups` so a failed or
//!   zero-match backup never destroys an existing snapshot.
//! - [`restore_backup`] merges/overwrites backed-up files and subdirectories
//!   into `game_root` without deleting unrelated user files.
//! - Empty backup directories (0 regular files) are reported as non-existent
//!   and cannot be restored, while [`remove_backup`] idempotently removes any
//!   existing backup directory.

use chrono::{DateTime, Local};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;
use tokio::fs;

/// Default directory name for game-target backups under `<game_root>`.
pub const GAME_BACKUPS_DIR_NAME: &str = "CLASSIC_Backups";

/// Directory name for installation-level backups under `<Installation Root>`.
pub const INSTALLATION_BACKUPS_DIR_NAME: &str = "CLASSIC Backup";

/// Monotonic counter used to disambiguate sibling staging/backup-swap directories.
static TEMP_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Errors returned by game-target backup operations.
#[derive(Debug, Error)]
pub enum BackupError {
    /// Configured `game_root` is empty, missing, or not a directory.
    #[error("{0}")]
    InvalidGameRoot(String),

    /// Standard I/O error occurred.
    #[error("I/O error: {0}")]
    IoError(#[from] std::io::Error),

    /// Expected backup directory or matching game files were not found.
    #[error("File not found: {0}")]
    NotFound(String),

    /// Source file path lacked a valid filename component.
    #[error("Invalid path: {0}")]
    InvalidPath(String),

    /// Caller passed an unrecognized backup type string.
    #[error("Unknown backup type: {0}")]
    UnknownBackupType(String),
}

/// Supported game-target backup categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackupType {
    /// Script Extender (F4SE, F4SEVR, SKSE, SKSE64, SKSEVR, SFSE, generic XSE).
    XSE,
    /// ReShade DLLs and preset INI files.
    ReShade,
    /// Vulkan / DXVK DLL and layer files.
    Vulkan,
    /// ENB Series DLLs, INIs, and `enbseries/` directory.
    ENB,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PatternKind {
    File,
    Directory,
}

#[derive(Debug, Clone, Copy)]
struct MatchPattern {
    pattern: &'static str,
    kind: PatternKind,
}

const XSE_PATTERNS: &[&str] = &[
    "f4se*.dll",
    "f4se*_loader.exe",
    "skse*.dll",
    "skse*_loader.exe",
    "sfse*.dll",
    "sfse*_loader.exe",
    "xse_*.dll",
    "xse_*.exe",
];

const RESHADE_PATTERNS: &[&str] = &["dxgi.dll", "d3d11.dll", "ReShade*.ini"];

const VULKAN_PATTERNS: &[&str] = &["vulkan-1.dll", "VkLayer_*.dll"];

const ENB_PATTERNS: &[&str] = &[
    "d3d11.dll",
    "d3dcompiler_*.dll",
    "enbseries.ini",
    "enblocal.ini",
    "enbseries",
];

const XSE_MATCH_PATTERNS: &[MatchPattern] = &[
    MatchPattern {
        pattern: "f4se*.dll",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "f4se*_loader.exe",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "skse*.dll",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "skse*_loader.exe",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "sfse*.dll",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "sfse*_loader.exe",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "xse_*.dll",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "xse_*.exe",
        kind: PatternKind::File,
    },
];

const RESHADE_MATCH_PATTERNS: &[MatchPattern] = &[
    MatchPattern {
        pattern: "dxgi.dll",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "d3d11.dll",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "ReShade*.ini",
        kind: PatternKind::File,
    },
];

const VULKAN_MATCH_PATTERNS: &[MatchPattern] = &[
    MatchPattern {
        pattern: "vulkan-1.dll",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "VkLayer_*.dll",
        kind: PatternKind::File,
    },
];

const ENB_MATCH_PATTERNS: &[MatchPattern] = &[
    MatchPattern {
        pattern: "d3d11.dll",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "d3dcompiler_*.dll",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "enbseries.ini",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "enblocal.ini",
        kind: PatternKind::File,
    },
    MatchPattern {
        pattern: "enbseries",
        kind: PatternKind::Directory,
    },
];

impl BackupType {
    /// Canonical order of all 4 game-target backup categories.
    pub const ALL: [Self; 4] = [Self::XSE, Self::ReShade, Self::Vulkan, Self::ENB];

    /// Fixed index matching [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::XSE => 0,
            Self::ReShade => 1,
            Self::Vulkan => 2,
            Self::ENB => 3,
        }
    }

    /// Canonical user-facing display name for this backup target.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::XSE => "Script Extender (XSE)",
            Self::ReShade => "ReShade",
            Self::Vulkan => "Vulkan",
            Self::ENB => "ENB",
        }
    }

    /// File and directory patterns tracked by this backup target.
    #[must_use]
    pub const fn file_patterns(self) -> &'static [&'static str] {
        match self {
            Self::XSE => XSE_PATTERNS,
            Self::ReShade => RESHADE_PATTERNS,
            Self::Vulkan => VULKAN_PATTERNS,
            Self::ENB => ENB_PATTERNS,
        }
    }

    /// Subdirectory name under `<game_root>/CLASSIC_Backups` for this target.
    #[must_use]
    pub const fn backup_dir_name(self) -> &'static str {
        match self {
            Self::XSE => "XSE_Backup",
            Self::ReShade => "ReShade_Backup",
            Self::Vulkan => "Vulkan_Backup",
            Self::ENB => "ENB_Backup",
        }
    }

    /// Return all 4 backup targets in canonical [`Self::ALL`] order.
    #[must_use]
    pub const fn all() -> [Self; 4] {
        Self::ALL
    }

    const fn match_patterns(self) -> &'static [MatchPattern] {
        match self {
            Self::XSE => XSE_MATCH_PATTERNS,
            Self::ReShade => RESHADE_MATCH_PATTERNS,
            Self::Vulkan => VULKAN_MATCH_PATTERNS,
            Self::ENB => ENB_MATCH_PATTERNS,
        }
    }
}

impl FromStr for BackupType {
    type Err = BackupError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "xse" => Ok(Self::XSE),
            "reshade" => Ok(Self::ReShade),
            "vulkan" => Ok(Self::Vulkan),
            "enb" => Ok(Self::ENB),
            _ => Err(BackupError::UnknownBackupType(s.to_string())),
        }
    }
}

/// Mutating operation executed against a game-target backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackupOperation {
    /// Snapshot matching game files into `<game_root>/CLASSIC_Backups/<Target>_Backup`.
    Create,
    /// Merge/overwrite saved backup files back into `<game_root>`.
    Restore,
    /// Remove the saved backup directory for the target.
    Remove,
}

impl BackupOperation {
    /// Present-participle verb for in-progress UI status chrome.
    #[must_use]
    pub const fn in_progress_verb(self) -> &'static str {
        match self {
            Self::Create => "Backing up",
            Self::Restore => "Restoring",
            Self::Remove => "Removing",
        }
    }
}

/// Metadata for a single game-target backup on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupInfo {
    /// Backup target category.
    pub backup_type: BackupType,
    /// Full path to `<game_root>/CLASSIC_Backups/<Target>_Backup`.
    pub backup_dir: PathBuf,
    /// Snapshot timestamp (`modified` or `created` metadata of `backup_dir`).
    pub created_at: Option<DateTime<Local>>,
    /// Recursive count of regular files in the snapshot (symlinks skipped).
    pub file_count: usize,
    /// `true` iff `backup_dir` exists and contains at least one regular file.
    pub exists: bool,
}

impl BackupInfo {
    /// Format [`Self::created_at`] as `YYYY-MM-DD HH:MM:SS` for UI display.
    #[must_use]
    pub fn formatted_timestamp(&self) -> Option<String> {
        self.created_at
            .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
    }
}

/// UI-ready snapshot for one backup target, capturing either [`BackupInfo`] or a per-target error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupTargetSnapshot {
    /// Backup target category.
    pub backup_type: BackupType,
    /// Full path to the backup directory when inspected.
    pub backup_dir: Option<PathBuf>,
    /// `true` iff a non-empty backup snapshot exists on disk.
    pub exists: bool,
    /// Recursive count of regular files in the backup snapshot.
    pub file_count: usize,
    /// Formatted `YYYY-MM-DD HH:MM:SS` timestamp of the snapshot, if present.
    pub last_snapshot: Option<String>,
    /// Per-target inspection error, if querying this target failed.
    pub query_error: Option<String>,
}

impl BackupTargetSnapshot {
    /// Placeholder snapshot for an uninspected or absent backup target.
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

    /// Empty snapshots for all 4 targets in canonical [`BackupType::ALL`] order.
    #[must_use]
    pub const fn empty_all() -> [Self; 4] {
        [
            Self::empty(BackupType::XSE),
            Self::empty(BackupType::ReShade),
            Self::empty(BackupType::Vulkan),
            Self::empty(BackupType::ENB),
        ]
    }

    /// Build a snapshot from a successful [`BackupInfo`] inspection.
    #[must_use]
    pub fn from_info(info: BackupInfo) -> Self {
        let last_snapshot = info.formatted_timestamp();
        Self {
            backup_type: info.backup_type,
            backup_dir: Some(info.backup_dir),
            exists: info.exists,
            file_count: info.file_count,
            last_snapshot,
            query_error: None,
        }
    }

    /// Build a snapshot recording an inspection error for one target.
    #[must_use]
    pub fn from_error(backup_type: BackupType, error: impl Into<String>) -> Self {
        Self {
            backup_type,
            backup_dir: None,
            exists: false,
            file_count: 0,
            last_snapshot: None,
            query_error: Some(error.into()),
        }
    }
}

/// Complete result of running one [`BackupOperation`] followed by a 4-target snapshot refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupOperationOutcome {
    /// Target operated on.
    pub backup_type: BackupType,
    /// Operation executed.
    pub operation: BackupOperation,
    /// Canonical user-facing status message (`Ok`) or error message (`Err`).
    pub result: Result<String, String>,
    /// Fresh 4-target snapshots in [`BackupType::ALL`] order.
    pub refreshed_snapshots: [BackupTargetSnapshot; 4],
}

/// Target directory resolved for an "Open CLASSIC Backups" frontend action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenBackupsDir {
    /// Game-target backups directory (`<game_root>/CLASSIC_Backups`).
    ///
    /// May not exist yet and is created on demand when prepared/opened.
    GameBackups(PathBuf),
    /// Existing installation-level backup directory (`<Installation Root>/CLASSIC Backup`),
    /// returned only when no valid `game_root` is configured and the directory already exists.
    InstallationBackups(PathBuf),
}

impl OpenBackupsDir {
    /// Return the resolved directory path.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::GameBackups(path) | Self::InstallationBackups(path) => path,
        }
    }

    /// Consume the target and return the resolved directory path.
    #[must_use]
    pub fn into_path(self) -> PathBuf {
        match self {
            Self::GameBackups(path) | Self::InstallationBackups(path) => path,
        }
    }

    /// Report whether the directory should be created on demand before opening it.
    #[must_use]
    pub const fn should_create_if_missing(&self) -> bool {
        matches!(self, Self::GameBackups(_))
    }

    /// Ensure the target directory exists on disk when [`Self::should_create_if_missing`]
    /// is `true`, and return the path ready to open in the OS file manager.
    ///
    /// # Errors
    ///
    /// Returns [`BackupError::IoError`] if creating `<game_root>/CLASSIC_Backups` fails.
    pub fn prepare(&self) -> Result<&Path, BackupError> {
        if self.should_create_if_missing() {
            std::fs::create_dir_all(self.path())?;
        }
        Ok(self.path())
    }
}

/// Format the canonical success message for a completed backup operation.
#[must_use]
pub fn format_operation_success(
    backup_type: BackupType,
    operation: BackupOperation,
    file_count: usize,
) -> String {
    let title = backup_type.display_name();
    let files_word = if file_count == 1 { "file" } else { "files" };
    match operation {
        BackupOperation::Create => {
            format!("{title} backup created ({file_count} {files_word}).")
        }
        BackupOperation::Restore => {
            format!("{title} backup restored ({file_count} {files_word}).")
        }
        BackupOperation::Remove => format!("{title} backup removed."),
    }
}

/// Format the canonical failure message for a failed backup operation.
#[must_use]
pub fn format_operation_error(
    backup_type: BackupType,
    operation: BackupOperation,
    error: &BackupError,
) -> String {
    let title = backup_type.display_name();
    match operation {
        BackupOperation::Create => format!("Failed to create {title} backup: {error}"),
        BackupOperation::Restore => format!("Failed to restore {title} backup: {error}"),
        BackupOperation::Remove => format!("Failed to remove {title} backup: {error}"),
    }
}

/// Return the canonical game-target backup directory (`<game_root>/CLASSIC_Backups`).
#[must_use]
pub fn default_backup_dir(game_root: &Path) -> PathBuf {
    game_root.join(GAME_BACKUPS_DIR_NAME)
}

/// Validate that `game_root` is configured (non-empty/non-whitespace) and exists as a directory.
///
/// # Errors
///
/// Returns [`BackupError::InvalidGameRoot`] when `game_root` is empty, missing,
/// or not a directory.
pub fn validate_game_root(game_root: &Path) -> Result<(), BackupError> {
    let is_blank = game_root
        .to_str()
        .map(|s| s.trim().is_empty())
        .unwrap_or_else(|| game_root.as_os_str().is_empty());
    if is_blank {
        return Err(BackupError::InvalidGameRoot(
            "Game folder is not configured. Configure the Game Folder in Settings first."
                .to_string(),
        ));
    }
    if !game_root.is_dir() {
        return Err(BackupError::InvalidGameRoot(format!(
            "Game folder does not exist or is not a directory: {}",
            game_root.display()
        )));
    }
    Ok(())
}

fn is_non_blank_path(path: &Path) -> bool {
    path.to_str()
        .map(|s| !s.trim().is_empty())
        .unwrap_or_else(|| !path.as_os_str().is_empty())
}

/// Resolve which backups folder an "Open CLASSIC Backups" frontend action should open.
///
/// - When a valid `game_root` directory is configured, resolves to
///   `OpenBackupsDir::GameBackups(<game_root>/CLASSIC_Backups)` (which may be
///   created on demand via [`prepare_open_backups_dir`]).
/// - When `game_root` is unset or does not exist as a directory, falls back to
///   `OpenBackupsDir::InstallationBackups(<Installation Root>/CLASSIC Backup)`
///   only if that directory already exists.
/// - Otherwise returns `None` so the frontend prompts to configure the Game
///   Folder (never creating `<Installation Root>/CLASSIC_Backups`).
///
/// This function is read-only and never creates directories.
#[must_use]
pub fn resolve_open_backups_dir(
    game_root: Option<&Path>,
    installation_root: Option<&Path>,
) -> Option<OpenBackupsDir> {
    if let Some(root) = game_root.filter(|path| is_non_blank_path(path) && path.is_dir()) {
        return Some(OpenBackupsDir::GameBackups(default_backup_dir(root)));
    }

    let install_root = installation_root.filter(|path| is_non_blank_path(path))?;
    let fallback = install_root.join(INSTALLATION_BACKUPS_DIR_NAME);
    fallback
        .is_dir()
        .then_some(OpenBackupsDir::InstallationBackups(fallback))
}

/// Resolve and prepare (creating `<game_root>/CLASSIC_Backups` on demand when valid)
/// the folder for an "Open CLASSIC Backups" action.
///
/// Returns `Ok(None)` when neither a valid `game_root` nor an existing
/// `<Installation Root>/CLASSIC Backup` directory is available.
///
/// # Errors
///
/// Returns [`BackupError::IoError`] if creating `<game_root>/CLASSIC_Backups` fails.
pub fn prepare_open_backups_dir(
    game_root: Option<&Path>,
    installation_root: Option<&Path>,
) -> Result<Option<OpenBackupsDir>, BackupError> {
    let Some(target) = resolve_open_backups_dir(game_root, installation_root) else {
        return Ok(None);
    };
    let _ = target.prepare()?;
    Ok(Some(target))
}

fn target_backup_dir(game_root: &Path, backup_type: BackupType) -> PathBuf {
    default_backup_dir(game_root).join(backup_type.backup_dir_name())
}

/// Inspect a single game-target backup under `game_root`.
///
/// Empty backup directories (0 regular files) are reported with `exists: false`
/// and `file_count: 0`.
///
/// # Errors
///
/// Returns [`BackupError::InvalidGameRoot`] if `game_root` is invalid, or
/// [`BackupError::IoError`] if inspecting an existing backup directory fails.
pub async fn inspect_backup(
    game_root: &Path,
    backup_type: BackupType,
) -> Result<BackupInfo, BackupError> {
    validate_game_root(game_root)?;

    let backup_dir = target_backup_dir(game_root, backup_type);
    let metadata = match fs::symlink_metadata(&backup_dir).await {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BackupInfo {
                backup_type,
                backup_dir,
                created_at: None,
                file_count: 0,
                exists: false,
            });
        }
        Err(err) => return Err(BackupError::IoError(err)),
    };

    if !metadata.is_dir() {
        return Ok(BackupInfo {
            backup_type,
            backup_dir,
            created_at: None,
            file_count: 0,
            exists: false,
        });
    }

    let file_count = count_regular_files_recursive(&backup_dir).await?;
    let exists = file_count > 0;
    let created_at = if exists {
        metadata
            .modified()
            .ok()
            .or_else(|| metadata.created().ok())
            .map(DateTime::<Local>::from)
    } else {
        None
    };

    Ok(BackupInfo {
        backup_type,
        backup_dir,
        created_at,
        file_count,
        exists,
    })
}

/// Inspect all 4 game-target backups in canonical [`BackupType::ALL`] order.
///
/// Validates `game_root` up front; per-target I/O errors are captured in the
/// corresponding [`BackupTargetSnapshot::query_error`] so one unreadable backup
/// directory does not block inspection of the other three targets.
///
/// # Errors
///
/// Returns [`BackupError::InvalidGameRoot`] when `game_root` is empty, missing,
/// or not a directory.
pub async fn inspect_all_backups(
    game_root: &Path,
) -> Result<[BackupTargetSnapshot; 4], BackupError> {
    validate_game_root(game_root)?;

    let mut snapshots = BackupTargetSnapshot::empty_all();
    for (index, backup_type) in BackupType::ALL.into_iter().enumerate() {
        snapshots[index] = match inspect_backup(game_root, backup_type).await {
            Ok(info) => BackupTargetSnapshot::from_info(info),
            Err(err) => BackupTargetSnapshot::from_error(backup_type, err.to_string()),
        };
    }
    Ok(snapshots)
}

/// Create (or replace) a game-target backup using stage-then-swap.
///
/// Matching files and directories (such as `enbseries/`) are discovered first.
/// If no regular files match, [`BackupError::NotFound`] is returned without
/// creating `CLASSIC_Backups` or touching any existing snapshot. Otherwise,
/// matched content is copied into a sibling staging directory and swapped into
/// place, preserving the previous backup on failure.
///
/// # Errors
///
/// Returns [`BackupError::InvalidGameRoot`], [`BackupError::NotFound`],
/// [`BackupError::InvalidPath`], or [`BackupError::IoError`].
pub async fn create_backup(
    game_root: &Path,
    backup_type: BackupType,
) -> Result<BackupInfo, BackupError> {
    validate_game_root(game_root)?;

    let matched = find_matching_entries(game_root, backup_type).await?;
    let mut candidate_files = 0usize;
    for entry in &matched {
        match entry.kind {
            PatternKind::File => candidate_files += 1,
            PatternKind::Directory => {
                candidate_files += count_regular_files_recursive(&entry.path).await?;
            }
        }
    }

    if candidate_files == 0 {
        return Err(BackupError::NotFound(format!(
            "No files found matching {} patterns",
            backup_type.display_name()
        )));
    }

    let backup_base = default_backup_dir(game_root);
    fs::create_dir_all(&backup_base).await?;

    let backup_dir = target_backup_dir(game_root, backup_type);
    let staging_dir = unique_sibling_dir(&backup_base, backup_type.backup_dir_name(), "staging");
    fs::create_dir(&staging_dir).await?;

    let copy_result: Result<usize, BackupError> = async {
        let mut copied_files = 0usize;
        for entry in &matched {
            let file_name = entry
                .path
                .file_name()
                .ok_or_else(|| BackupError::InvalidPath(entry.path.display().to_string()))?;
            let dest_path = staging_dir.join(file_name);

            match entry.kind {
                PatternKind::File => {
                    fs::copy(&entry.path, &dest_path).await?;
                    copied_files += 1;
                }
                PatternKind::Directory => {
                    copied_files += copy_dir_recursive(&entry.path, &dest_path).await?;
                }
            }
        }
        Ok(copied_files)
    }
    .await;

    let copied_files = match copy_result {
        Ok(count) => count,
        Err(err) => {
            let _ = fs::remove_dir_all(&staging_dir).await;
            return Err(err);
        }
    };

    if copied_files == 0 {
        let _ = fs::remove_dir_all(&staging_dir).await;
        return Err(BackupError::NotFound(format!(
            "No files found matching {} patterns",
            backup_type.display_name()
        )));
    }

    swap_staged_directory(&backup_base, backup_type, &staging_dir, &backup_dir).await?;

    inspect_backup(game_root, backup_type).await
}

/// Restore a saved game-target backup into `game_root`.
///
/// Copies all regular files (including nested files under directories such as
/// `enbseries/`) back into `game_root`, overwriting matching files while
/// preserving unrelated files. Symlinks inside the backup directory are skipped.
///
/// # Errors
///
/// Returns [`BackupError::InvalidGameRoot`], [`BackupError::NotFound`] (when the
/// backup directory is absent or empty), [`BackupError::InvalidPath`], or
/// [`BackupError::IoError`].
pub async fn restore_backup(
    game_root: &Path,
    backup_type: BackupType,
) -> Result<usize, BackupError> {
    validate_game_root(game_root)?;

    let backup_dir = target_backup_dir(game_root, backup_type);
    let metadata = match fs::symlink_metadata(&backup_dir).await {
        Ok(meta) if meta.is_dir() => meta,
        Ok(_) => {
            return Err(BackupError::NotFound(format!(
                "Backup not found: {}",
                backup_dir.display()
            )));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(BackupError::NotFound(format!(
                "Backup not found: {}",
                backup_dir.display()
            )));
        }
        Err(err) => return Err(BackupError::IoError(err)),
    };
    let _ = metadata;

    let files = collect_regular_files_relative(&backup_dir).await?;
    if files.is_empty() {
        return Err(BackupError::NotFound(format!(
            "Backup contains no files: {}",
            backup_dir.display()
        )));
    }

    let mut restored_count = 0usize;
    for rel_path in files {
        let source_path = backup_dir.join(&rel_path);
        let dest_path = game_root.join(&rel_path);
        if let Some(parent) = dest_path.parent()
            && parent != game_root
        {
            fs::create_dir_all(parent).await?;
        }
        fs::copy(&source_path, &dest_path).await?;
        restored_count += 1;
    }

    Ok(restored_count)
}

/// Remove a saved game-target backup directory if present (idempotent).
///
/// # Errors
///
/// Returns [`BackupError::InvalidGameRoot`] if `game_root` is invalid, or
/// [`BackupError::IoError`] if removing an existing backup directory fails.
pub async fn remove_backup(game_root: &Path, backup_type: BackupType) -> Result<(), BackupError> {
    validate_game_root(game_root)?;

    let backup_dir = target_backup_dir(game_root, backup_type);
    match fs::symlink_metadata(&backup_dir).await {
        Ok(meta) if meta.is_dir() => {
            fs::remove_dir_all(&backup_dir).await?;
            Ok(())
        }
        Ok(_) => {
            fs::remove_file(&backup_dir).await?;
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(BackupError::IoError(err)),
    }
}

/// Execute one [`BackupOperation`] (`Create`, `Restore`, or `Remove`), format
/// its canonical summary/error message, and immediately refresh all 4 target
/// snapshots so interactive UIs stay synchronized with disk.
pub async fn execute_backup_operation(
    game_root: &Path,
    backup_type: BackupType,
    operation: BackupOperation,
) -> BackupOperationOutcome {
    let result = match operation {
        BackupOperation::Create => match create_backup(game_root, backup_type).await {
            Ok(info) => Ok(format_operation_success(
                backup_type,
                operation,
                info.file_count,
            )),
            Err(err) => Err(format_operation_error(backup_type, operation, &err)),
        },
        BackupOperation::Restore => match restore_backup(game_root, backup_type).await {
            Ok(count) => Ok(format_operation_success(backup_type, operation, count)),
            Err(err) => Err(format_operation_error(backup_type, operation, &err)),
        },
        BackupOperation::Remove => match remove_backup(game_root, backup_type).await {
            Ok(()) => Ok(format_operation_success(backup_type, operation, 0)),
            Err(err) => Err(format_operation_error(backup_type, operation, &err)),
        },
    };

    let refreshed_snapshots = inspect_all_backups(game_root)
        .await
        .unwrap_or_else(|_| BackupTargetSnapshot::empty_all());

    BackupOperationOutcome {
        backup_type,
        operation,
        result,
        refreshed_snapshots,
    }
}

struct MatchedEntry {
    path: PathBuf,
    kind: PatternKind,
}

async fn find_matching_entries(
    game_root: &Path,
    backup_type: BackupType,
) -> Result<Vec<MatchedEntry>, BackupError> {
    let patterns = backup_type.match_patterns();
    let mut matches = Vec::new();
    let mut entries = fs::read_dir(game_root).await?;

    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path).await {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(BackupError::IoError(err)),
        };

        if meta.file_type().is_symlink() {
            continue;
        }

        let entry_kind = if meta.is_file() {
            PatternKind::File
        } else if meta.is_dir() {
            PatternKind::Directory
        } else {
            continue;
        };

        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        if patterns
            .iter()
            .any(|p| p.kind == entry_kind && matches_pattern_ci(file_name, p.pattern))
        {
            matches.push(MatchedEntry {
                path,
                kind: entry_kind,
            });
        }
    }

    matches.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(matches)
}

/// ASCII case-insensitive glob matching supporting zero or more `*` wildcards.
fn matches_pattern_ci(name: &str, pattern: &str) -> bool {
    let name_bytes: Vec<u8> = name.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let pat_bytes: Vec<u8> = pattern.bytes().map(|b| b.to_ascii_lowercase()).collect();

    let mut ni = 0usize;
    let mut pi = 0usize;
    let mut star_pi: Option<usize> = None;
    let mut star_ni = 0usize;

    while ni < name_bytes.len() {
        if pi < pat_bytes.len() && pat_bytes[pi] == b'*' {
            star_pi = Some(pi);
            pi += 1;
            star_ni = ni;
        } else if pi < pat_bytes.len() && pat_bytes[pi] == name_bytes[ni] {
            pi += 1;
            ni += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ni += 1;
            ni = star_ni;
        } else {
            return false;
        }
    }

    while pi < pat_bytes.len() && pat_bytes[pi] == b'*' {
        pi += 1;
    }

    pi == pat_bytes.len()
}

fn unique_sibling_dir(parent: &Path, dir_name: &str, tag: &str) -> PathBuf {
    let nonce = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    parent.join(format!(".{dir_name}.{tag}-{pid}-{nonce}"))
}

async fn swap_staged_directory(
    backup_base: &Path,
    backup_type: BackupType,
    staging_dir: &Path,
    backup_dir: &Path,
) -> Result<(), BackupError> {
    let existing = match fs::symlink_metadata(backup_dir).await {
        Ok(meta) => Some(meta),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            let _ = fs::remove_dir_all(staging_dir).await;
            return Err(BackupError::IoError(err));
        }
    };

    if existing.is_some() {
        let old_dir = unique_sibling_dir(backup_base, backup_type.backup_dir_name(), "old");
        if let Err(err) = fs::rename(backup_dir, &old_dir).await {
            let _ = fs::remove_dir_all(staging_dir).await;
            return Err(BackupError::IoError(err));
        }

        if let Err(err) = fs::rename(staging_dir, backup_dir).await {
            let _ = fs::rename(&old_dir, backup_dir).await;
            let _ = fs::remove_dir_all(staging_dir).await;
            return Err(BackupError::IoError(err));
        }

        let _ = fs::remove_dir_all(&old_dir).await;
    } else if let Err(err) = fs::rename(staging_dir, backup_dir).await {
        let _ = fs::remove_dir_all(staging_dir).await;
        return Err(BackupError::IoError(err));
    }

    Ok(())
}

async fn count_regular_files_recursive(root: &Path) -> Result<usize, BackupError> {
    let mut stack = vec![root.to_path_buf()];
    let mut count = 0usize;

    while let Some(dir) = stack.pop() {
        let mut entries = fs::read_dir(&dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path).await {
                Ok(meta) => meta,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => return Err(BackupError::IoError(err)),
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_file() {
                count += 1;
            } else if meta.is_dir() {
                stack.push(path);
            }
        }
    }

    Ok(count)
}

async fn copy_dir_recursive(src_root: &Path, dst_root: &Path) -> Result<usize, BackupError> {
    let mut stack = vec![(src_root.to_path_buf(), dst_root.to_path_buf())];
    let mut copied_files = 0usize;

    while let Some((src_dir, dst_dir)) = stack.pop() {
        let mut entries = fs::read_dir(&src_dir).await?;
        let mut created_dst = false;

        while let Some(entry) = entries.next_entry().await? {
            let src_path = entry.path();
            let meta = match fs::symlink_metadata(&src_path).await {
                Ok(meta) => meta,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => return Err(BackupError::IoError(err)),
            };
            if meta.file_type().is_symlink() {
                continue;
            }

            let file_name = src_path
                .file_name()
                .ok_or_else(|| BackupError::InvalidPath(src_path.display().to_string()))?;
            let dst_path = dst_dir.join(file_name);

            if meta.is_file() {
                if !created_dst {
                    fs::create_dir_all(&dst_dir).await?;
                    created_dst = true;
                }
                fs::copy(&src_path, &dst_path).await?;
                copied_files += 1;
            } else if meta.is_dir() {
                stack.push((src_path, dst_path));
            }
        }
    }

    Ok(copied_files)
}

async fn collect_regular_files_relative(root: &Path) -> Result<Vec<PathBuf>, BackupError> {
    let mut stack = vec![(root.to_path_buf(), PathBuf::new())];
    let mut files = Vec::new();

    while let Some((abs_dir, rel_dir)) = stack.pop() {
        let mut entries = fs::read_dir(&abs_dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let abs_path = entry.path();
            let meta = match fs::symlink_metadata(&abs_path).await {
                Ok(meta) => meta,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => return Err(BackupError::IoError(err)),
            };
            if meta.file_type().is_symlink() {
                continue;
            }

            let file_name = abs_path
                .file_name()
                .ok_or_else(|| BackupError::InvalidPath(abs_path.display().to_string()))?;
            let rel_path = rel_dir.join(file_name);

            if meta.is_file() {
                files.push(rel_path);
            } else if meta.is_dir() {
                stack.push((abs_path, rel_path));
            }
        }
    }

    files.sort();
    Ok(files)
}

#[cfg(test)]
#[path = "backup_tests.rs"]
mod tests;
