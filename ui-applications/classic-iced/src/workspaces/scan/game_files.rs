//! Game Files scan (`classic_scangame_core::run_game_setup_scan_and_write_report`)
//! and startup **Game Setup Intake** check executed on `SharedTokioExecutor`.

use std::path::PathBuf;

use classic_scangame_core::{
    GameSetupCheckState, GameSetupIntakeResult, WrittenGameSetupReport,
    run_game_setup_intake_from_settings, run_game_setup_scan_and_write_report,
};
use classic_user_settings_core::GameSetupSettings;
use classic_vocabulary::Vocabulary;
use iced::Task;

/// Completed Game Files scan outcome including the persisted report metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameFilesScanOutcome {
    pub report: WrittenGameSetupReport,
    pub status_label: &'static str,
    pub passed_checks: usize,
    pub warning_checks: usize,
    pub failed_checks: usize,
    pub path_updates_count: usize,
}

/// Runs **Game Setup Intake** and publishes the canonical
/// `<Installation Root>/Crash Logs/GameFiles-*-AUTOSCAN.md` report via
/// `classic-scangame-core`.
pub async fn run_game_files_scan_and_write_report(
    classic_root: PathBuf,
    settings: GameSetupSettings,
) -> Result<GameFilesScanOutcome, String> {
    let outcome = run_game_setup_scan_and_write_report(&classic_root, settings).await;
    let report = outcome.report.map_err(|err| err.to_string())?;
    let result = outcome.intake;

    let passed_checks = result
        .checks
        .iter()
        .filter(|check| check.state == GameSetupCheckState::Passed)
        .count();
    let warning_checks = result
        .checks
        .iter()
        .filter(|check| check.state == GameSetupCheckState::Warning)
        .count();
    let failed_checks = result
        .checks
        .iter()
        .filter(|check| {
            matches!(
                check.state,
                GameSetupCheckState::Failed | GameSetupCheckState::ActionRequired
            )
        })
        .count();

    Ok(GameFilesScanOutcome {
        report,
        status_label: result.status.label(),
        passed_checks,
        warning_checks,
        failed_checks,
        path_updates_count: result.path_updates.len(),
    })
}

/// Dispatches an on-demand Game Files scan + report write as a one-shot Iced [`Task::perform`].
pub fn game_files_scan_task<M, F>(
    classic_root: PathBuf,
    settings: GameSetupSettings,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<GameFilesScanOutcome, String>) -> M + Send + 'static,
{
    Task::perform(
        run_game_files_scan_and_write_report(classic_root, settings),
        map,
    )
}

/// Dispatches the asynchronous startup **Game Setup Intake** check as a one-shot [`Task::perform`].
///
/// Exported for `App::boot` to drive the unified first-run **Game Setup Intake** modal.
pub fn startup_game_setup_intake_task<M, F>(
    classic_root: PathBuf,
    settings: GameSetupSettings,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<GameSetupIntakeResult, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                run_game_setup_intake_from_settings(&classic_root, &settings)
            })
            .await
            .map_err(|err| format!("Startup Game Setup Intake worker failed: {err}"))
        },
        map,
    )
}

#[cfg(test)]
#[path = "game_files_tests.rs"]
mod tests;
