//! Active blocking modal state and two-tier dismissal classification.
//!
//! Self-contained under `shell` with zero dependencies on any workspace module so every
//! workspace can emit modal requests via [`crate::shell::signal::ShellSignal`].

use std::path::{Path, PathBuf};

use classic_resource_core::BackupType;
use classic_scan_presentation::{DisplayLine, RecoveryPrompt};
use classic_scangame_core::{
    GameSetupIntakeResult, GameSetupPathUpdateKind, GameSetupRequiredAction,
};
use classic_scanlog_core::is_restricted_path;
use classic_shared_core::GameId;
use classic_update_core::YamlDataUpdateApproval;
use classic_user_settings_core::UserSettings;
use classic_xse_core::{XseType, is_xse_installed};
use iced::window;

use crate::shell::state::Workspace;

/// Dismissal behavior tier enforced by `widgets/modal.rs` and `App`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalTier {
    /// Informational modal (`Help`, `About`, `Degraded Settings Diagnostics`, `Scan Summary`,
    /// `Backups Folder Unavailable`): dismissible via both `Escape` and clicking the dimmed
    /// backdrop.
    Informational,
    /// Decision / confirmation modal (`Local Ignore Recovery`, `Game Setup Intake`,
    /// `Dirty Settings Guard`, `Cancel Scan & Exit`, destructive confirmations): backdrop click
    /// does NOT dismiss, `Escape` maps strictly to the non-destructive safe action, and `Enter`
    /// is never bound to destructive/durable actions.
    Decision,
}

/// Async load state for the `Help` modal body sourced from `classic-config-core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelpModalContent {
    Loading,
    Loaded(String),
    Error(String),
}

/// Retained terminal scan summary rendered both in the `Scan Summary` modal and via the bottom
/// bar's clickable `View Scan Summary` pill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanSummaryData {
    pub title: String,
    pub headline: String,
    pub lines: Vec<DisplayLine>,
    pub has_reports: bool,
    pub report_paths: Vec<PathBuf>,
}

/// Deferred navigation or window-close target held while the `Dirty Settings Guard` Decision
/// modal or an initiated `Save & Leave` commit is in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingSettingsLeave {
    Navigate(Workspace),
    CloseWindow(window::Id),
}

/// Action kind carried by a generic confirmation/decision modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecisionKind {
    /// Confirmation when closing while a Crash Log Scan Run, pending recovery, or Game Files scan
    /// is active.
    CancelActiveWorkAndExit,
    /// Permanent deletion confirmation for the active Autoscan Report in the `Results` workspace.
    DeleteReport { path: PathBuf },
    /// Reviewed confirmation before applying approved `YAML Data Update Channel` files.
    ApplyYamlDataUpdates { approval: YamlDataUpdateApproval },
    /// Confirmation before rolling back previously applied `YAML Data Update Channel` files.
    RollbackYamlDataUpdate,
    /// Overwrite confirmation when creating a backup for a target that already has a snapshot.
    OverwriteBackup { backup_type: BackupType },
    /// Confirmation before restoring backed-up files over the game folder.
    RestoreBackup { backup_type: BackupType },
    /// Permanent deletion confirmation before removing a game-target backup snapshot.
    RemoveBackup { backup_type: BackupType },
}

/// Cloneable Display Content state for the blocking `Local Ignore Recovery Decision` modal.
///
/// Deliberately carries no continuation: the single-use `PendingRecoveryWithPrompt` stays in
/// non-cloneable runtime state so presentation can never duplicate, persist, or replay it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalIgnoreRecoveryModalData {
    pub prompt: RecoveryPrompt,
    pub run_message: Option<String>,
}

/// Interactive state for the unified first-run `Game Setup Intake` modal.
///
/// Combines pre-filled detected `Game Setup Path Update` proposals with missing/invalid
/// Game/Documents folder inputs, inline existence + restricted-path validation, and the expected
/// XSE loader hint from `classic-xse-core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSetupIntakeModalState {
    pub game_id: GameId,
    pub game_display_name: String,
    pub expected_xse_name: &'static str,
    pub expected_xse_loader: &'static str,
    pub game_root_input: String,
    pub game_root_proposed: bool,
    pub game_root_error: Option<String>,
    pub xse_loader_found: bool,
    pub docs_root_input: String,
    pub docs_root_proposed: bool,
    pub docs_root_error: Option<String>,
    pub save_error: Option<String>,
    pub saving: bool,
}

impl GameSetupIntakeModalState {
    /// Builds the unified modal state from a startup [`GameSetupIntakeResult`] when action or
    /// path approval is needed; returns `None` when Game & Documents folders are already valid
    /// and no path updates were proposed.
    #[must_use]
    pub fn from_intake_result(
        result: &GameSetupIntakeResult,
        settings: &UserSettings,
    ) -> Option<Self> {
        let setup = settings.game_setup_settings();
        let saved_game_root = setup.game_root().unwrap_or_default().trim();
        let saved_docs_root = setup.documents_root().unwrap_or_default().trim();

        let proposed_game = result
            .path_updates
            .iter()
            .find(|u| u.kind == GameSetupPathUpdateKind::GameRoot)
            .map(|u| u.path.display().to_string());
        let proposed_docs = result
            .path_updates
            .iter()
            .find(|u| u.kind == GameSetupPathUpdateKind::DocsRoot)
            .map(|u| u.path.display().to_string());

        let saved_game_missing_or_invalid =
            saved_game_root.is_empty() || !Path::new(saved_game_root).is_dir();
        let saved_docs_missing_or_invalid =
            saved_docs_root.is_empty() || !Path::new(saved_docs_root).is_dir();

        let needs_game_action = result
            .actions
            .contains(&GameSetupRequiredAction::ChooseGamePath);
        let needs_docs_action = result
            .actions
            .contains(&GameSetupRequiredAction::ChooseDocumentsPath);

        let should_open = !result.path_updates.is_empty()
            || needs_game_action
            || needs_docs_action
            || saved_game_missing_or_invalid
            || saved_docs_missing_or_invalid;

        if !should_open {
            return None;
        }

        let game_root_proposed = proposed_game.is_some();
        let game_root_input = proposed_game
            .or_else(|| {
                result
                    .paths
                    .game_root
                    .as_ref()
                    .map(|p| p.display().to_string())
            })
            .unwrap_or_else(|| saved_game_root.to_string());

        let docs_root_proposed = proposed_docs.is_some();
        let docs_root_input = proposed_docs
            .or_else(|| {
                result
                    .paths
                    .docs_root
                    .as_ref()
                    .map(|p| p.display().to_string())
            })
            .unwrap_or_else(|| saved_docs_root.to_string());

        let xse_type = XseType::from_game_id(result.game_id);

        let mut modal = Self {
            game_id: result.game_id,
            game_display_name: result.game_id.display_name().to_string(),
            expected_xse_name: xse_type.as_str(),
            expected_xse_loader: xse_type.loader_name(),
            game_root_input,
            game_root_proposed,
            game_root_error: None,
            xse_loader_found: false,
            docs_root_input,
            docs_root_proposed,
            docs_root_error: None,
            save_error: None,
            saving: false,
        };
        modal.revalidate();
        Some(modal)
    }

    /// Re-runs inline existence + restricted-path validation and XSE loader detection.
    pub fn revalidate(&mut self) {
        let xse_type = XseType::from_game_id(self.game_id);

        let game_trimmed = self.game_root_input.trim();
        if game_trimmed.is_empty() {
            self.game_root_error = Some("Select an existing game installation folder.".to_string());
            self.xse_loader_found = false;
        } else {
            let game_path = Path::new(game_trimmed);
            if !game_path.is_dir() {
                self.game_root_error =
                    Some("Game folder does not exist or is not a directory.".to_string());
                self.xse_loader_found = false;
            } else if is_restricted_path(game_path) {
                self.game_root_error = Some(
                    "Selected game folder is in a restricted system location. Choose your actual game install folder."
                        .to_string(),
                );
                self.xse_loader_found = is_xse_installed(game_path, xse_type);
            } else {
                self.game_root_error = None;
                self.xse_loader_found = is_xse_installed(game_path, xse_type);
            }
        }

        let docs_trimmed = self.docs_root_input.trim();
        if docs_trimmed.is_empty() {
            self.docs_root_error =
                Some("Select an existing Documents / INI folder for this game.".to_string());
        } else {
            let docs_path = Path::new(docs_trimmed);
            if !docs_path.is_dir() {
                self.docs_root_error =
                    Some("Documents folder does not exist or is not a directory.".to_string());
            } else if is_restricted_path(docs_path) {
                self.docs_root_error = Some(
                    "Selected Documents folder is in a restricted system location.".to_string(),
                );
            } else {
                self.docs_root_error = None;
            }
        }
    }

    /// Returns `true` when both paths pass inline validation and no save is currently in flight.
    #[must_use]
    pub fn can_save(&self) -> bool {
        !self.saving
            && self.game_root_error.is_none()
            && self.docs_root_error.is_none()
            && !self.game_root_input.trim().is_empty()
            && !self.docs_root_input.trim().is_empty()
    }
}

/// Currently displayed blocking in-window modal sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    Help {
        content: HelpModalContent,
    },
    About,
    DegradedSettingsDiagnostics,
    BackupsFolderUnavailable,
    ScanSummary(ScanSummaryData),
    LocalIgnoreRecovery(LocalIgnoreRecoveryModalData),
    GameSetupIntake(GameSetupIntakeModalState),
    DirtySettingsGuard {
        target: PendingSettingsLeave,
    },
    Decision {
        kind: DecisionKind,
        title: String,
        body: String,
        confirm_label: String,
        cancel_label: String,
    },
}

impl ActiveModal {
    /// Returns the dismissal tier governing Escape and backdrop clicks for this modal.
    #[must_use]
    pub const fn tier(&self) -> ModalTier {
        match self {
            Self::Help { .. }
            | Self::About
            | Self::DegradedSettingsDiagnostics
            | Self::BackupsFolderUnavailable
            | Self::ScanSummary(_) => ModalTier::Informational,
            Self::LocalIgnoreRecovery(_)
            | Self::GameSetupIntake(_)
            | Self::DirtySettingsGuard { .. }
            | Self::Decision { .. } => ModalTier::Decision,
        }
    }

    /// Returns whether clicking the dimmed backdrop should dismiss this modal.
    #[must_use]
    pub const fn dismisses_on_backdrop(&self) -> bool {
        matches!(self.tier(), ModalTier::Informational)
    }
}

#[cfg(test)]
#[path = "modals_tests.rs"]
mod tests;
