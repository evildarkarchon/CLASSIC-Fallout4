//! Active blocking modal state and two-tier dismissal classification.
//!
//! Self-contained under `shell` with zero dependencies on any workspace module so every
//! workspace can emit modal requests via [`crate::shell::signal::ShellSignal`].

use std::path::PathBuf;

use classic_resource_core::BackupType;
use classic_scan_presentation::{DisplayLine, RecoveryPrompt};
use classic_scangame_core::{
    GameSetupIntakePromptPlan, GameSetupIntakeResult, plan_first_run_game_setup_intake,
    validate_game_setup_paths,
};
use classic_shared_core::GameId;
use classic_update_core::YamlDataUpdateApproval;
use classic_user_settings_core::UserSettings;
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
    /// True when **Autoscan Reports** were produced and can be opened in the `Results` workspace.
    pub has_reports: bool,
    pub report_paths: Vec<PathBuf>,
    /// Optional standalone report file (such as a **Game Setup Report**) opened directly rather
    /// than routed to the `Results` workspace.
    pub open_file_path: Option<PathBuf>,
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
/// XSE loader hint from `classic-scangame-core`.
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
    /// Builds the unified modal state from a startup [`GameSetupIntakeResult`] by projecting
    /// directly over [`plan_first_run_game_setup_intake`]; returns `None` when settings are
    /// not `CommitEligibility::Eligible` or when Game & Documents folders are already valid
    /// and no path updates or path-selection actions were produced.
    #[must_use]
    pub fn from_intake_result(
        result: &GameSetupIntakeResult,
        settings: &UserSettings,
    ) -> Option<Self> {
        plan_first_run_game_setup_intake(result, settings).map(Self::from_plan)
    }

    /// Projects a core [`GameSetupIntakePromptPlan`] directly into modal UI state.
    #[must_use]
    pub fn from_plan(plan: GameSetupIntakePromptPlan) -> Self {
        Self {
            game_id: plan.game_id,
            game_display_name: plan.game_display_name.to_string(),
            expected_xse_name: plan.expected_xse_name,
            expected_xse_loader: plan.expected_xse_loader,
            game_root_input: plan.game_root_input,
            game_root_proposed: plan.game_root_proposed,
            game_root_error: plan
                .initial_validation
                .game_root_error
                .map(|err| err.game_root_message().to_string()),
            xse_loader_found: plan.initial_validation.xse_loader_found,
            docs_root_input: plan.docs_root_input,
            docs_root_proposed: plan.docs_root_proposed,
            docs_root_error: plan
                .initial_validation
                .docs_root_error
                .map(|err| err.docs_root_message().to_string()),
            save_error: None,
            saving: false,
        }
    }

    /// Re-runs inline existence + restricted-path validation and XSE loader detection
    /// through `classic_scangame_core::validate_game_setup_paths`.
    pub fn revalidate(&mut self) {
        let validation = validate_game_setup_paths(
            self.game_id,
            Some(&self.game_root_input),
            Some(&self.docs_root_input),
        );
        self.expected_xse_loader = validation.xse_loader_name;
        self.xse_loader_found = validation.xse_loader_found;
        self.game_root_error = validation
            .game_root_error
            .map(|err| err.game_root_message().to_string());
        self.docs_root_error = validation
            .docs_root_error
            .map(|err| err.docs_root_message().to_string());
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
