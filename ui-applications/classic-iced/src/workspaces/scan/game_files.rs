//! Game Files scan (`GameSetupIntake::run` + `game_setup_report`) and startup `Game Setup Intake`
//! check executed on `SharedTokioExecutor`.

use std::path::{Path, PathBuf};

use classic_scangame_core::{
    GameSetupCheckState, GameSetupIntake, GameSetupIntakeResult, WrittenGameSetupReport,
    resolve_xse_log_for_scan, write_game_setup_report,
};
use classic_user_settings_core::UserSettings;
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

/// Builds a read-only [`GameSetupIntake`] request from the active [`UserSettings`], attaching
/// any discovered XSE log path as a detection hint.
#[must_use]
pub fn build_game_setup_intake(classic_root: &Path, settings: &UserSettings) -> GameSetupIntake {
    let setup = settings.game_setup_settings();
    let mut intake = GameSetupIntake::from_user_settings(setup);

    if let Ok(Some(xse_log_path)) = resolve_xse_log_for_scan(
        classic_root.join("CLASSIC Data"),
        setup.managed_game().as_str(),
        setup.game_version_selection().as_str(),
        setup.documents_root().map(Path::new),
    ) {
        intake = intake.with_xse_log_path(xse_log_path);
    }

    intake
}

/// Runs `GameSetupIntake::run` in `tokio::task::spawn_blocking` and writes the canonical
/// `<Installation Root>/Crash Logs/GameFiles-*-AUTOSCAN.md` report.
pub async fn run_game_files_scan_and_write_report(
    classic_root: PathBuf,
    intake: GameSetupIntake,
) -> Result<GameFilesScanOutcome, String> {
    let result = tokio::task::spawn_blocking(move || intake.run())
        .await
        .map_err(|err| format!("Game Files scan worker failed: {err}"))?;

    let report = write_game_setup_report(&classic_root, &result)
        .await
        .map_err(|err| err.to_string())?;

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
pub fn game_files_scan_task<M, F>(classic_root: PathBuf, intake: GameSetupIntake, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<GameFilesScanOutcome, String>) -> M + Send + 'static,
{
    Task::perform(
        run_game_files_scan_and_write_report(classic_root, intake),
        map,
    )
}

/// Dispatches the asynchronous startup `GameSetupIntake::run` check as a one-shot [`Task::perform`].
///
/// Exported for `App::boot` to drive the unified first-run `Game Setup Intake` modal.
pub fn startup_game_setup_intake_task<M, F>(intake: GameSetupIntake, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<GameSetupIntakeResult, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || intake.run())
                .await
                .map_err(|err| format!("Startup Game Setup Intake worker failed: {err}"))
        },
        map,
    )
}

#[cfg(test)]
#[path = "game_files_tests.rs"]
mod tests;
