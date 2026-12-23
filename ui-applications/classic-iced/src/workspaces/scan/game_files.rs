//! Game Files scan (`classic_scangame_core::run_game_setup_scan_and_write_report`)
//! and startup **Game Setup Intake** check executed on `SharedTokioExecutor`.

use std::path::PathBuf;

use classic_scangame_core::{
    GameSetupIntakeResult, GameSetupScanDisplayContent, run_game_setup_intake_from_settings,
    run_game_setup_scan_and_write_report,
};
use classic_user_settings_core::GameSetupSettings;
use iced::Task;

/// Runs **Game Setup Intake**, scans texture dimensions, publishes the canonical
/// `<Installation Root>/Game Setup Reports/GameFiles-YYYY-MM-DD-HH-MM-SS.md`
/// report via `classic-scangame-core`, and projects core-owned completion
/// Display Content without discarding intake diagnostics on write failure.
pub async fn run_game_files_scan_and_write_report(
    classic_root: PathBuf,
    settings: GameSetupSettings,
) -> GameSetupScanDisplayContent {
    run_game_setup_scan_and_write_report(&classic_root, settings)
        .await
        .display_content()
}

/// Dispatches an on-demand Game Files scan + report write as a one-shot Iced [`Task::perform`].
pub fn game_files_scan_task<M, F>(
    classic_root: PathBuf,
    settings: GameSetupSettings,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(GameSetupScanDisplayContent) -> M + Send + 'static,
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
