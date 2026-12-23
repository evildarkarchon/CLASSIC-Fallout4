//! Unified Game Setup orchestration for interactive frontends (ADR-0020).
//!
//! Keeps `game_setup_intake` strictly read-only while providing one
//! deep workflow surface that every interactive frontend (`classic-gui` via
//! `classic-cpp-bridge`, `classic-iced`, and `classic-tui`) shares for:
//! - settings-backed **Game Setup Intake** with internal **XSE Folder** log resolution
//! - canonical **Game Setup Report** persistence via **Durable Publication**
//! - active-game XSE loader metadata and restricted-path validation for both
//!   `game_root` and `documents_root`
//! - caller-consented accepted-path **User Settings Update** assembly
//!   (normalizing `game_executable` and syncing `ini_folder` with `documents_root`)

use crate::game_setup_intake::{
    GameSetupCheck, GameSetupCheckKind, GameSetupCheckState, GameSetupIntake,
    GameSetupIntakeResult, GameSetupPathUpdateKind, GameSetupRequiredAction,
};
use crate::game_setup_report::{
    GameSetupReportError, WrittenGameSetupReport, write_game_setup_report_sync,
};
use crate::path_discovery::normalize_game_executable_path;
use crate::texture_compliance::scan_game_textures;
use crate::xse::{XseLogError, XseType, is_xse_installed};
use crate::xse_folder::resolve_xse_log_for_scan_with_registry;
use classic_config_core::load_installed_version_registry_or_embedded;
use classic_shared_core::GameId;
use classic_shared_core::path_core::is_restricted_system_path;
use classic_user_settings_core::{
    CommitEligibility, GameSetupSettings, Revision, UserSettings, UserSettingsUpdate,
};
use classic_version_registry_core::VersionRegistry;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Combined outcome of running **Game Setup Intake**, texture dimension
/// compliance scanning, and attempting to write the canonical **Game Setup Report**.
///
/// Even when persisting the report fails, `intake` is preserved so callers
/// (such as `classic-gui`'s fallback dialog) still have the rendered report,
/// check counts, and attention status.
#[derive(Debug)]
pub struct GameSetupScanOutcome {
    /// Completed **Game Setup Intake** result (including the `TextureDimensions`
    /// check when executed via the full game-files scan workflow).
    pub intake: GameSetupIntakeResult,
    /// Outcome of publishing the canonical **Game Setup Report** via
    /// **Durable Publication**.
    pub report: Result<WrittenGameSetupReport, GameSetupReportError>,
}

/// Validation failure kind for one manually selected Game Setup folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameSetupPathFieldError {
    /// Path input is empty or whitespace-only.
    Missing,
    /// Path does not exist or is not a directory.
    NotDirectory,
    /// Path sits inside a restricted Windows system location or filesystem root.
    RestrictedLocation,
}

impl GameSetupPathFieldError {
    /// Human-readable validation message for the Game folder field.
    #[must_use]
    pub const fn game_root_message(self) -> &'static str {
        match self {
            Self::Missing => "Select an existing game installation folder.",
            Self::NotDirectory => "Game folder does not exist or is not a directory.",
            Self::RestrictedLocation => {
                "Selected game folder is in a restricted system location. Choose your actual game install folder."
            }
        }
    }

    /// Human-readable validation message for the Documents / INI folder field.
    #[must_use]
    pub const fn docs_root_message(self) -> &'static str {
        match self {
            Self::Missing => "Select an existing Documents / INI folder for this game.",
            Self::NotDirectory => "Documents folder does not exist or is not a directory.",
            Self::RestrictedLocation => {
                "Selected Documents folder is in a restricted system location."
            }
        }
    }
}

/// Structured validation result for Game Setup manual path entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSetupPathsValidation {
    /// Canonical XSE loader executable name for the active game (e.g. `f4se_loader.exe`, `f4sevr_loader.exe`).
    pub xse_loader_name: &'static str,
    /// Whether the active game's XSE loader was found under the supplied `game_root`.
    pub xse_loader_found: bool,
    /// Validation failure for `game_root`, when validated and invalid.
    pub game_root_error: Option<GameSetupPathFieldError>,
    /// Validation failure for `docs_root`, when validated and invalid.
    pub docs_root_error: Option<GameSetupPathFieldError>,
}

impl GameSetupPathsValidation {
    /// Returns `true` when every validated field passed without errors.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.game_root_error.is_none() && self.docs_root_error.is_none()
    }
}

/// Normalized accepted Game Setup paths ready to commit into **User Settings**.
///
/// Only the groups supplied by the caller are populated:
/// - Supplying `game_root` populates both `game_root` and a normalized
///   `game_executable` for the active game.
/// - Supplying `docs_root` populates both `documents_root` and `ini_folder`
///   to keep the `INI Folder Path` compatibility alias synchronized.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcceptedGameSetupPaths {
    /// Normalized game installation folder, when accepted.
    pub game_root: Option<String>,
    /// Normalized game executable path under `game_root`, when `game_root` is accepted.
    pub game_executable: Option<String>,
    /// Normalized Documents folder, when accepted.
    pub documents_root: Option<String>,
    /// Synchronized INI folder alias matching `documents_root`, when `docs_root` is accepted.
    pub ini_folder: Option<String>,
}

impl AcceptedGameSetupPaths {
    /// Returns `true` when no accepted path values are present.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.game_root.is_none()
            && self.game_executable.is_none()
            && self.documents_root.is_none()
            && self.ini_folder.is_none()
    }
}

/// Returns the canonical XSE acronym for `game`
/// (for example `F4SE` for Fallout 4 or `F4SEVR` for Fallout 4 VR).
#[must_use]
pub fn game_setup_xse_name(game: GameId) -> &'static str {
    XseType::from_game_id(game).as_str()
}

/// Returns the canonical XSE loader executable name for `game`
/// (for example `f4se_loader.exe` for Fallout 4 or `f4sevr_loader.exe` for Fallout 4 VR).
#[must_use]
pub fn game_setup_xse_loader_name(game: GameId) -> &'static str {
    XseType::from_game_id(game).loader_name()
}

/// Runs **Game Setup Intake** from an already-opened [`GameSetupSettings`]
/// group, loading the installation's **Version Registry** from Installed YAML
/// Data (falling back fail-soft to compile-time embedded defaults) and
/// resolving the **XSE Folder** log hint internally from `installation_root`.
///
/// Never mutates **User Settings** or writes files. If inspecting the XSE log
/// hint fails with [`XseLogError::Inspect`], the remaining checks still run
/// and a `Warning` [`GameSetupCheck`] is appended to `XseVersion` and reflected
/// in `rendered_report`.
#[must_use]
pub fn run_game_setup_intake_from_settings(
    installation_root: &Path,
    settings: &GameSetupSettings,
) -> GameSetupIntakeResult {
    let version_registry = load_installed_version_registry_or_embedded(installation_root);
    let mut intake = GameSetupIntake::from_user_settings(settings)
        .with_version_registry(Arc::clone(&version_registry));
    let mut inspect_warning: Option<String> = None;

    match resolve_xse_log_for_scan_with_registry(
        installation_root,
        settings.managed_game().as_str(),
        settings.game_version_selection().as_str(),
        settings.documents_root().map(Path::new),
        &version_registry,
    ) {
        Ok(Some(xse_log)) => {
            intake = intake.with_xse_log_path(xse_log);
        }
        Ok(None) => {}
        Err(XseLogError::Inspect { path, source }) => {
            inspect_warning = Some(format!(
                "Could not inspect XSE log hint at {}: {source}",
                path.display()
            ));
        }
    }

    let mut result = intake.run();
    if let Some(message) = inspect_warning {
        result.checks.push(GameSetupCheck::new(
            GameSetupCheckKind::XseVersion,
            GameSetupCheckState::Warning,
            message,
        ));
        result.rendered_report = result.render_report();
    }
    result
}

/// Core-planned initial state for the unified first-run **Game Setup Intake** prompt.
///
/// Produced only when **User Settings** are [`CommitEligibility::Eligible`] and
/// at least one detected path proposal, path-selection action, or missing/invalid
/// saved folder requires user review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSetupIntakePromptPlan {
    /// Managed game identifier.
    pub game_id: GameId,
    /// Human-facing display name for `game_id` (for example `"Fallout 4"`).
    pub game_display_name: &'static str,
    /// Canonical XSE acronym for `game_id` (for example `"F4SE"`).
    pub expected_xse_name: &'static str,
    /// Canonical XSE loader executable name for `game_id` (for example `"f4se_loader.exe"`).
    pub expected_xse_loader: &'static str,
    /// Pre-filled game installation folder (`proposed -> resolved -> saved`).
    pub game_root_input: String,
    /// Whether `game_root_input` came from a detected `GameRoot` path update proposal.
    pub game_root_proposed: bool,
    /// Pre-filled Documents / INI folder (`proposed -> resolved -> saved`).
    pub docs_root_input: String,
    /// Whether `docs_root_input` came from a detected `DocsRoot` path update proposal.
    pub docs_root_proposed: bool,
    /// Saved `Game EXE Path` override from **User Settings**, used when normalizing accepted paths.
    pub existing_game_executable: Option<String>,
    /// Initial [`validate_game_setup_paths`] result for the pre-filled inputs
    /// (including `xse_loader_found`, `game_root_error`, and `docs_root_error`).
    pub initial_validation: GameSetupPathsValidation,
}

/// Plans the unified first-run **Game Setup Intake** prompt from a completed
/// [`GameSetupIntakeResult`] and its corresponding opened [`UserSettings`].
///
/// Returns `None` whenever `settings.commit_eligibility() != CommitEligibility::Eligible`
/// (covering both `BlockedUntrusted` and unmigrated `RequiresMigration`), or when both
/// saved folders are existing directories and intake produced neither path updates nor
/// path-selection actions (`ChooseGamePath` / `ChooseDocumentsPath`).
///
/// Pre-fills both folder inputs in `proposed -> resolved -> saved` priority, records
/// `game_root_proposed` / `docs_root_proposed`, runs initial [`validate_game_setup_paths`],
/// and carries saved `settings.game_setup_settings().game_executable()` for normalization.
/// Never mutates **User Settings** or disk.
#[must_use]
pub fn plan_first_run_game_setup_intake(
    result: &GameSetupIntakeResult,
    settings: &UserSettings,
) -> Option<GameSetupIntakePromptPlan> {
    if settings.commit_eligibility() != CommitEligibility::Eligible {
        return None;
    }

    let setup = settings.game_setup_settings();
    let saved_game_root = setup.game_root().unwrap_or_default().trim();
    let saved_docs_root = setup.documents_root().unwrap_or_default().trim();

    let proposed_game = result
        .path_updates
        .iter()
        .find(|u| u.kind == GameSetupPathUpdateKind::GameRoot)
        .and_then(|u| trim_non_empty_path(&u.path))
        .map(|p| p.to_string_lossy().into_owned());
    let proposed_docs = result
        .path_updates
        .iter()
        .find(|u| u.kind == GameSetupPathUpdateKind::DocsRoot)
        .and_then(|u| trim_non_empty_path(&u.path))
        .map(|p| p.to_string_lossy().into_owned());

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
                .as_deref()
                .and_then(trim_non_empty_path)
                .map(|p| p.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| saved_game_root.to_string());

    let docs_root_proposed = proposed_docs.is_some();
    let docs_root_input = proposed_docs
        .or_else(|| {
            result
                .paths
                .docs_root
                .as_deref()
                .and_then(trim_non_empty_path)
                .map(|p| p.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| saved_docs_root.to_string());

    let initial_validation = validate_game_setup_paths(
        result.game_id,
        Some(&game_root_input),
        Some(&docs_root_input),
    );
    let existing_game_executable = setup
        .game_executable()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    Some(GameSetupIntakePromptPlan {
        game_id: result.game_id,
        game_display_name: result.game_id.display_name(),
        expected_xse_name: game_setup_xse_name(result.game_id),
        expected_xse_loader: initial_validation.xse_loader_name,
        game_root_input,
        game_root_proposed,
        docs_root_input,
        docs_root_proposed,
        existing_game_executable,
        initial_validation,
    })
}

/// Single-pass first-run **Game Setup Intake** prompt plan bound to the
/// **User Settings** revision opened once for the installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFirstRunGameSetupIntake {
    /// Optimistic-concurrency revision token from the opened **User Settings** view.
    pub base_revision: Revision,
    /// Canonical selected game version token from **User Settings** (for example `"auto"` or `"Original"`).
    pub selected_game_version: String,
    /// Core-planned prompt state for the unified first-run intake dialog.
    pub plan: GameSetupIntakePromptPlan,
}

/// Opens **User Settings** read-only once at `installation_root`, returns `None`
/// immediately without running intake probing whenever
/// `settings.commit_eligibility() != CommitEligibility::Eligible` (covering both
/// `BlockedUntrusted` and unmigrated `RequiresMigration`), and otherwise runs
/// [`run_game_setup_intake_from_settings`] and plans the unified first-run prompt
/// via [`plan_first_run_game_setup_intake`].
///
/// Strictly read-only: never mutates **User Settings** or writes any files.
#[must_use]
pub fn plan_first_run_game_setup_intake_for_installation(
    installation_root: &Path,
) -> Option<PlannedFirstRunGameSetupIntake> {
    let settings = UserSettings::open(installation_root);
    plan_first_run_game_setup_intake_with(
        installation_root,
        &settings,
        run_game_setup_intake_from_settings,
    )
}

fn plan_first_run_game_setup_intake_with<F>(
    installation_root: &Path,
    settings: &UserSettings,
    run_intake: F,
) -> Option<PlannedFirstRunGameSetupIntake>
where
    F: FnOnce(&Path, &GameSetupSettings) -> GameSetupIntakeResult,
{
    if settings.commit_eligibility() != CommitEligibility::Eligible {
        return None;
    }

    let setup = settings.game_setup_settings();
    let result = run_intake(installation_root, setup);
    let plan = plan_first_run_game_setup_intake(&result, settings)?;

    Some(PlannedFirstRunGameSetupIntake {
        base_revision: settings.revision().clone(),
        selected_game_version: setup.game_version_selection().as_str().to_string(),
        plan,
    })
}

/// Opens **User Settings** read-only at `installation_root` and runs
/// [`run_game_setup_intake_from_settings`].
///
/// Never mutates **User Settings** or writes any files.
#[must_use]
pub fn run_game_setup_intake_for_installation(installation_root: &Path) -> GameSetupIntakeResult {
    let settings = UserSettings::open(installation_root);
    run_game_setup_intake_from_settings(installation_root, settings.game_setup_settings())
}

/// Runs **Game Setup Intake** from `settings`, evaluates unpacked DDS and BA2
/// `DX10` texture dimension compliance for the resolved game root, and writes
/// the canonical **Game Setup Report** via synchronous **Durable Publication**
/// inside a single blocking worker task.
///
/// If the blocking worker task panics, returns a pure in-memory
/// [`crate::GameSetupIntakeStatus::FatalError`] outcome for `settings.managed_game()`
/// with zero async-thread disk I/O and [`GameSetupReportError::TaskPanicked`].
pub async fn run_game_setup_scan_and_write_report(
    installation_root: &Path,
    settings: GameSetupSettings,
) -> GameSetupScanOutcome {
    let managed_game = settings.managed_game();
    let requested_version = settings.game_version_selection().as_str().to_string();
    let root = installation_root.to_path_buf();
    run_game_setup_scan_and_write_report_with(managed_game, requested_version, move || {
        let intake = run_game_setup_scan_with_textures(&root, &settings);
        let report = write_game_setup_report_sync(&root, &intake);
        GameSetupScanOutcome { intake, report }
    })
    .await
}

async fn run_game_setup_scan_and_write_report_with<F>(
    managed_game: GameId,
    requested_version: String,
    work: F,
) -> GameSetupScanOutcome
where
    F: FnOnce() -> GameSetupScanOutcome + Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|err| build_panicked_scan_outcome(managed_game, &requested_version, &err))
}

fn build_panicked_scan_outcome(
    managed_game: GameId,
    requested_version: &str,
    err: &tokio::task::JoinError,
) -> GameSetupScanOutcome {
    let intake = GameSetupIntakeResult::fatal_error(
        managed_game,
        requested_version,
        format!("Game Setup scan task panicked: {err}"),
    );
    GameSetupScanOutcome {
        intake,
        report: Err(GameSetupReportError::TaskPanicked(err.to_string())),
    }
}

/// Synchronous variant of [`run_game_setup_scan_and_write_report`] that opens
/// **User Settings** read-only at `installation_root` for worker threads
/// (such as the C++ GUI `GameFilesWorker`) that already run off the UI thread.
#[must_use]
pub fn run_game_setup_scan_and_write_report_for_installation_sync(
    installation_root: &Path,
) -> GameSetupScanOutcome {
    let settings = UserSettings::open(installation_root);
    let intake =
        run_game_setup_scan_with_textures(installation_root, settings.game_setup_settings());
    let report = write_game_setup_report_sync(installation_root, &intake);
    GameSetupScanOutcome { intake, report }
}

fn run_game_setup_scan_with_textures(
    installation_root: &Path,
    settings: &GameSetupSettings,
) -> GameSetupIntakeResult {
    let mut intake = run_game_setup_intake_from_settings(installation_root, settings);
    match intake.paths.game_root.as_deref() {
        Some(game_root) => {
            let report = scan_game_textures(game_root);
            intake.checks.push(report.to_game_setup_check());
        }
        None => {
            intake.checks.push(GameSetupCheck::new(
                GameSetupCheckKind::TextureDimensions,
                GameSetupCheckState::Skipped,
                "Texture dimension compliance check needs a resolved game root.",
            ));
        }
    }
    intake.rendered_report = intake.render_report();
    intake
}

/// Validates manually entered `game_root` and/or `docs_root` values for `game`.
///
/// Passing `Some(raw)` validates that field (empty/whitespace -> `Missing`,
/// non-existent or non-directory -> `NotDirectory`, restricted Windows system
/// or root path -> `RestrictedLocation`). Passing `None` skips validation for
/// that field.
#[must_use]
pub fn validate_game_setup_paths(
    game: GameId,
    game_root: Option<&str>,
    docs_root: Option<&str>,
) -> GameSetupPathsValidation {
    let xse_type = XseType::from_game_id(game);
    let xse_loader_name = xse_type.loader_name();
    let mut xse_loader_found = false;

    let game_root_error = game_root.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Some(GameSetupPathFieldError::Missing);
        }
        let path = Path::new(trimmed);
        if !path.is_dir() {
            return Some(GameSetupPathFieldError::NotDirectory);
        }
        xse_loader_found = is_xse_installed(path, xse_type);
        if is_restricted_system_path(path) {
            return Some(GameSetupPathFieldError::RestrictedLocation);
        }
        None
    });

    let docs_root_error = docs_root.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Some(GameSetupPathFieldError::Missing);
        }
        let path = Path::new(trimmed);
        if !path.is_dir() {
            return Some(GameSetupPathFieldError::NotDirectory);
        }
        if is_restricted_system_path(path) {
            return Some(GameSetupPathFieldError::RestrictedLocation);
        }
        None
    });

    GameSetupPathsValidation {
        xse_loader_name,
        xse_loader_found,
        game_root_error,
        docs_root_error,
    }
}

/// Normalizes accepted Game Setup paths for `game`.
///
/// - When `game_root` is non-empty, computes `game_executable` using
///   `VersionRegistry::embedded().resolve_executable_name(game, selected_version)` +
///   `normalize_game_executable_path` (preserving `existing_game_executable`
///   only if it is an existing file inside `game_root`, otherwise
///   `<game_root>/<default_exe>`).
/// - When `docs_root` is non-empty, sets both `documents_root` and `ini_folder`
///   to the trimmed `docs_root` so `INI Folder Path` never drifts into a
///   canonical alias conflict.
#[must_use]
pub fn normalize_accepted_game_setup_paths(
    game: GameId,
    selected_version: &str,
    game_root: Option<&Path>,
    docs_root: Option<&Path>,
    existing_game_executable: Option<&Path>,
) -> AcceptedGameSetupPaths {
    let trimmed_game_root = game_root.and_then(trim_non_empty_path);
    let trimmed_docs_root = docs_root.and_then(trim_non_empty_path);

    let (game_root_str, game_executable_str) = match trimmed_game_root {
        Some(root) => {
            let fallback_exe =
                VersionRegistry::embedded().resolve_executable_name(game, selected_version);
            let normalized_exe = normalize_game_executable_path(
                existing_game_executable,
                Some(&root),
                &fallback_exe,
            )
            .map(|p| p.to_string_lossy().into_owned());
            (Some(root.to_string_lossy().into_owned()), normalized_exe)
        }
        None => (None, None),
    };

    let (documents_root_str, ini_folder_str) = match trimmed_docs_root {
        Some(docs) => {
            let docs_str = docs.to_string_lossy().into_owned();
            (Some(docs_str.clone()), Some(docs_str))
        }
        None => (None, None),
    };

    AcceptedGameSetupPaths {
        game_root: game_root_str,
        game_executable: game_executable_str,
        documents_root: documents_root_str,
        ini_folder: ini_folder_str,
    }
}

/// Builds a caller-consented [`UserSettingsUpdate`] for accepted Game Setup
/// paths without opening or persisting **User Settings** (ADR-0004).
#[must_use]
pub fn build_accepted_game_setup_paths_update(
    game: GameId,
    selected_version: &str,
    game_root: Option<&Path>,
    docs_root: Option<&Path>,
    existing_game_executable: Option<&Path>,
) -> UserSettingsUpdate {
    let accepted = normalize_accepted_game_setup_paths(
        game,
        selected_version,
        game_root,
        docs_root,
        existing_game_executable,
    );
    let mut update = UserSettingsUpdate::new();
    if let Some(root) = accepted.game_root {
        update = update.with_game_root(Some(root));
    }
    if let Some(exe) = accepted.game_executable {
        update = update.with_game_executable(Some(exe));
    }
    if let Some(docs) = accepted.documents_root {
        update = update.with_documents_root(Some(docs));
    }
    if let Some(ini) = accepted.ini_folder {
        update = update.with_ini_folder(Some(ini));
    }
    update
}

fn trim_non_empty_path(path: &Path) -> Option<PathBuf> {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

#[cfg(test)]
#[path = "game_setup_workflow_tests.rs"]
mod tests;
