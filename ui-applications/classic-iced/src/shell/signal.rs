//! Cross-workspace intent signals returned by workspace reducers to `App`.
//!
//! Workspaces never mutate each other's state or global shell chrome directly; instead they emit
//! [`ShellSignal`] values that `App` routes centrally while enforcing cross-cutting guards (such
//! as the `YAML Data Update Channel` navigation lock and the `Dirty Settings Guard`).

use std::path::PathBuf;

use classic_user_settings_core::UserSettings;

use crate::shell::modals::{ActiveModal, PendingSettingsLeave};
use crate::shell::state::Workspace;

/// Sub-navigation sections inside the `Settings` workspace.
///
/// Defined in `shell::signal` so both `shell` and every workspace (such as `Backups`, `Papyrus`,
/// and `Settings`) can target a Settings section without circular module dependencies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    General,
    Scanning,
    Paths,
    Updates,
}

impl SettingsSection {
    /// Ordered vertical sub-navigation sections.
    pub const ALL: [Self; 4] = [Self::General, Self::Scanning, Self::Paths, Self::Updates];

    /// Display label rendered in the Settings vertical sub-navigation rail.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Scanning => "Scanning",
            Self::Paths => "Paths",
            Self::Updates => "Updates",
        }
    }
}

/// Identifies which workflow produced a newly opened or committed [`UserSettings`] snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsUpdateSource {
    /// Explicit `Save Settings` commit in the `Settings` workspace.
    SettingsSave,
    /// Explicit `Reload Latest` action in the `Settings` workspace.
    SettingsReload,
    /// Inline `Staging Mods Folder` or `Custom Scan Folder` persistence from `Scan`.
    ScanLocation,
    /// Unified first-run `Game Setup Intake` modal path save.
    GameSetupIntake,
    /// Detached `Papyrus Monitor` window close persisting `UI.iced.papyrus_window`.
    PapyrusClose,
}

/// Cross-workspace and shell-chrome intentions returned by workspace reducers to `App`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellSignal {
    // Navigation
    Navigate(Workspace),
    OpenSettingsSection(SettingsSection),
    CompletePendingSettingsLeave(PendingSettingsLeave),

    // Status bar, notices & clipboard
    SetBottomStatus(String),
    ShowShellNotice(String),
    CopyToClipboard {
        label: String,
        text: String,
    },
    RecordYamlLockNotice(String),

    // Blocking modals
    OpenModal(ActiveModal),
    OpenModalIfIdle(ActiveModal),
    CloseModal,
    RestoreSavedRecoveryModal,

    // Desktop OS integrations
    OpenExternalUrl(String),
    OpenPath(PathBuf),
    RevealPath(PathBuf),

    // Cross-workspace domain events
    UserSettingsUpdated {
        settings: Box<UserSettings>,
        source: SettingsUpdateSource,
    },
    ReportsProduced {
        paths: Vec<PathBuf>,
        auto_select: bool,
    },
    OpenResultsForReports(Vec<PathBuf>),
    DiscoverReports,
    RefreshBackupStatuses,
    AutoSwitchAfterScan,
    ActiveWorkDrained,

    // Window focus
    FocusMainWindow,
}

#[cfg(test)]
#[path = "signal_tests.rs"]
mod tests;
