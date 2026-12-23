use classic_scangame_core::{GameSetupDisplaySeverity, run_game_setup_intake_from_settings};
use classic_shared_core::get_runtime;
use classic_user_settings_core::prepare_interactive_startup;
use classic_vocabulary::Vocabulary;
use tempfile::TempDir;

use super::run_game_files_scan_and_write_report;

#[test]
fn run_game_setup_intake_executes_cleanly_on_bootstrapped_root() {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;

    let result = run_game_setup_intake_from_settings(temp.path(), settings.game_setup_settings());
    assert_eq!(
        result.game_id,
        settings.game_setup_settings().managed_game()
    );
    assert!(!result.status.label().is_empty());
}

#[test]
fn run_game_files_scan_preserves_display_content_and_report_body_on_write_failure() {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;
    // Block `<root>/Game Setup Reports` directory creation with a regular file.
    std::fs::write(temp.path().join("Game Setup Reports"), b"blocker").unwrap();

    let display = get_runtime().block_on(run_game_files_scan_and_write_report(
        temp.path().to_path_buf(),
        settings.game_setup_settings().clone(),
    ));

    assert!(!display.report_written);
    assert_eq!(display.severity, GameSetupDisplaySeverity::Warning);
    assert!(display.write_error.is_some());
    assert!(display.headline.ends_with(" — report not saved"));
    assert!(display.total_checks > 0);
    assert!(display.report_body.contains("Game Setup Intake:"));
    assert!(!display.report_body.starts_with("# Game Files Scan Report"));
}
