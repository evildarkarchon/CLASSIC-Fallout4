//! Game Setup bridge for CXX FFI (ADR-0020, ADR-0035).
//!
//! Bridges `classic_scangame_core` for the four operations `classic-gui`
//! consumes:
//! - single-pass first-run **Game Setup Intake** prompt planning (opens
//!   **User Settings** once, short-circuits before intake probing when not
//!   `CommitEligibility::Eligible`, and remains strictly read-only)
//! - canonical **Game Setup Report** scan-and-write via **Durable Publication**
//! - manual Game/Documents path validation (including restricted-path checks on
//!   both folders and active-game XSE loader lookup)
//! - accepted-path normalization (`game_executable` normalization + `ini_folder`
//!   sync) prior to an explicit caller-consented **User Settings Update** commit

use classic_scangame_core::{
    GameSetupScanOutcome,
    normalize_accepted_game_setup_paths as core_normalize_accepted_game_setup_paths,
    plan_first_run_game_setup_intake_for_installation,
    run_game_setup_scan_and_write_report_for_installation_sync,
    validate_game_setup_paths as core_validate_game_setup_paths,
};
use classic_shared_core::GameId;
use classic_vocabulary::Vocabulary;
use std::path::Path;

fn parse_game_id_or_default(game_id: &str) -> GameId {
    game_id.trim().parse::<GameId>().unwrap_or(GameId::Fallout4)
}

/// Opens typed **User Settings** read-only once at `installation_root`,
/// short-circuits without intake probing whenever settings are not
/// `CommitEligibility::Eligible`, and otherwise runs read-only **Game Setup
/// Intake** and projects the unified first-run prompt plan.
fn plan_first_run_game_setup_intake(
    installation_root: &str,
) -> ffi::FirstRunGameSetupIntakePlanDto {
    let Some(planned) =
        plan_first_run_game_setup_intake_for_installation(Path::new(installation_root))
    else {
        return empty_first_run_plan_dto();
    };

    let plan = planned.plan;
    ffi::FirstRunGameSetupIntakePlanDto {
        should_prompt: true,
        base_revision: planned.base_revision.token(),
        managed_game: plan.game_id.as_str().to_string(),
        game_display_name: plan.game_display_name.to_string(),
        selected_game_version: planned.selected_game_version,
        existing_game_executable: plan.existing_game_executable.unwrap_or_default(),
        xse_name: plan.expected_xse_name.to_string(),
        xse_loader_name: plan.expected_xse_loader.to_string(),
        xse_loader_found: plan.initial_validation.xse_loader_found,
        game_root_input: plan.game_root_input,
        game_root_proposed: plan.game_root_proposed,
        game_root_error: plan
            .initial_validation
            .game_root_error
            .map(|err| err.game_root_message().to_string())
            .unwrap_or_default(),
        docs_root_input: plan.docs_root_input,
        docs_root_proposed: plan.docs_root_proposed,
        docs_root_error: plan
            .initial_validation
            .docs_root_error
            .map(|err| err.docs_root_message().to_string())
            .unwrap_or_default(),
    }
}

fn empty_first_run_plan_dto() -> ffi::FirstRunGameSetupIntakePlanDto {
    ffi::FirstRunGameSetupIntakePlanDto {
        should_prompt: false,
        base_revision: String::new(),
        managed_game: String::new(),
        game_display_name: String::new(),
        selected_game_version: String::new(),
        existing_game_executable: String::new(),
        xse_name: String::new(),
        xse_loader_name: String::new(),
        xse_loader_found: false,
        game_root_input: String::new(),
        game_root_proposed: false,
        game_root_error: String::new(),
        docs_root_input: String::new(),
        docs_root_proposed: false,
        docs_root_error: String::new(),
    }
}

/// Opens typed User Settings read-only at `installation_root`, runs **Game
/// Setup Intake** with internal **XSE Folder** log resolution plus unpacked
/// DDS and BA2 `DX10` texture dimension compliance scanning, and writes the
/// canonical **Game Setup Report** via **Durable Publication**.
fn run_game_setup_scan_and_write_report(installation_root: &str) -> ffi::GameSetupScanReportDto {
    let outcome =
        run_game_setup_scan_and_write_report_for_installation_sync(Path::new(installation_root));
    game_setup_scan_outcome_to_dto(outcome)
}

/// Projects a core [`GameSetupScanOutcome`] into the CXX completion DTO using
/// `classic-scangame-core`'s structured Display Content, preserving intake
/// diagnostics when report persistence fails.
fn game_setup_scan_outcome_to_dto(outcome: GameSetupScanOutcome) -> ffi::GameSetupScanReportDto {
    let display = outcome.display_content();
    ffi::GameSetupScanReportDto {
        severity: display.severity.as_str().to_string(),
        status_label: display.status_label.to_string(),
        requires_attention: display.requires_attention,
        headline: display.headline,
        detail_lines: display.detail_lines,
        total_checks: display.total_checks as u32,
        passed_checks: display.passed_checks as u32,
        warning_checks: display.warning_checks as u32,
        failed_checks: display.failed_checks as u32,
        action_required_checks: display.action_required_checks as u32,
        skipped_checks: display.skipped_checks as u32,
        unsupported_checks: display.unsupported_checks as u32,
        report_written: display.report_written,
        report_path: display
            .report_path
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        report_filename: display.report_filename.unwrap_or_default(),
        write_error: display.write_error.unwrap_or_default(),
        report_body: display.report_body,
    }
}

/// Validates manually selected `game_root` and/or `docs_root` values for
/// `game_id`, enforcing directory existence and restricted-location checks on
/// both folders.
fn validate_game_setup_paths(
    game_id: &str,
    check_game_root: bool,
    game_root: &str,
    check_docs_root: bool,
    docs_root: &str,
) -> ffi::GameSetupPathsValidationDto {
    let validation = core_validate_game_setup_paths(
        parse_game_id_or_default(game_id),
        check_game_root.then_some(game_root),
        check_docs_root.then_some(docs_root),
    );

    ffi::GameSetupPathsValidationDto {
        is_valid: validation.is_valid(),
        xse_loader_name: validation.xse_loader_name.to_string(),
        xse_loader_found: validation.xse_loader_found,
        game_root_error: validation
            .game_root_error
            .map(|err| err.game_root_message().to_string())
            .unwrap_or_default(),
        docs_root_error: validation
            .docs_root_error
            .map(|err| err.docs_root_message().to_string())
            .unwrap_or_default(),
    }
}

/// Normalizes accepted Game Setup paths for `game_id` and `selected_version`:
/// resolves `game_executable` under `game_root` when `game_root` is non-empty,
/// and mirrors `documents_root` to `ini_folder` when `docs_root` is non-empty.
fn normalize_accepted_game_setup_paths(
    game_id: &str,
    selected_version: &str,
    game_root: &str,
    docs_root: &str,
    existing_game_executable: &str,
) -> ffi::AcceptedGameSetupPathsDto {
    let game_root_opt = (!game_root.trim().is_empty()).then(|| Path::new(game_root));
    let docs_root_opt = (!docs_root.trim().is_empty()).then(|| Path::new(docs_root));
    let existing_exe_opt =
        (!existing_game_executable.trim().is_empty()).then(|| Path::new(existing_game_executable));

    let accepted = core_normalize_accepted_game_setup_paths(
        parse_game_id_or_default(game_id),
        selected_version,
        game_root_opt,
        docs_root_opt,
        existing_exe_opt,
    );

    ffi::AcceptedGameSetupPathsDto {
        game_root: accepted.game_root.unwrap_or_default(),
        game_executable: accepted.game_executable.unwrap_or_default(),
        documents_root: accepted.documents_root.unwrap_or_default(),
        ini_folder: accepted.ini_folder.unwrap_or_default(),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// CXX bridge — namespace classic::scangame
// ─────────────────────────────────────────────────────────────────────────────

#[cxx::bridge(namespace = "classic::scangame")]
mod ffi {
    /// Single-pass first-run Game Setup Intake prompt plan produced by Rust core.
    ///
    /// When `should_prompt` is `false` (settings are not `CommitEligibility::Eligible`,
    /// or saved Game and Documents folders are already valid with no proposed path
    /// updates or path-selection actions), callers skip the first-run dialog.
    struct FirstRunGameSetupIntakePlanDto {
        should_prompt: bool,
        base_revision: String,
        managed_game: String,
        game_display_name: String,
        selected_game_version: String,
        existing_game_executable: String,
        xse_name: String,
        xse_loader_name: String,
        xse_loader_found: bool,
        game_root_input: String,
        game_root_proposed: bool,
        game_root_error: String,
        docs_root_input: String,
        docs_root_proposed: bool,
        docs_root_error: String,
    }

    /// Result of running Game Setup Intake and publishing the canonical
    /// Game Setup Report via Durable Publication, carrying core-owned
    /// completion Display Content (`GameSetupScanDisplayContent`).
    struct GameSetupScanReportDto {
        severity: String,
        status_label: String,
        requires_attention: bool,
        headline: String,
        detail_lines: Vec<String>,
        total_checks: u32,
        passed_checks: u32,
        warning_checks: u32,
        failed_checks: u32,
        action_required_checks: u32,
        skipped_checks: u32,
        unsupported_checks: u32,
        report_written: bool,
        report_path: String,
        report_filename: String,
        write_error: String,
        report_body: String,
    }

    /// Structured validation outcome for manually selected Game Setup paths.
    struct GameSetupPathsValidationDto {
        is_valid: bool,
        xse_loader_name: String,
        xse_loader_found: bool,
        game_root_error: String,
        docs_root_error: String,
    }

    /// Normalized accepted Game Setup paths ready for a User Settings commit.
    struct AcceptedGameSetupPathsDto {
        game_root: String,
        game_executable: String,
        documents_root: String,
        ini_folder: String,
    }

    extern "Rust" {
        /// Open typed User Settings read-only once, short-circuit without intake
        /// probing when not commit-eligible, and plan the unified first-run
        /// Game Setup Intake prompt without writing anything.
        fn plan_first_run_game_setup_intake(
            installation_root: &str,
        ) -> FirstRunGameSetupIntakePlanDto;

        /// Run settings-backed Game Setup Intake and write the canonical
        /// Game Setup Report via Durable Publication.
        fn run_game_setup_scan_and_write_report(installation_root: &str) -> GameSetupScanReportDto;

        /// Validate manually selected game and/or documents folders for the
        /// active game (existence, directory kind, and restricted locations).
        fn validate_game_setup_paths(
            game_id: &str,
            check_game_root: bool,
            game_root: &str,
            check_docs_root: bool,
            docs_root: &str,
        ) -> GameSetupPathsValidationDto;

        /// Normalize accepted Game Setup paths (game executable normalization
        /// and INI folder synchronization) prior to committing User Settings.
        fn normalize_accepted_game_setup_paths(
            game_id: &str,
            selected_version: &str,
            game_root: &str,
            docs_root: &str,
            existing_game_executable: &str,
        ) -> AcceptedGameSetupPathsDto;
    }
}

#[cfg(test)]
#[path = "scangame_tests.rs"]
mod tests;
