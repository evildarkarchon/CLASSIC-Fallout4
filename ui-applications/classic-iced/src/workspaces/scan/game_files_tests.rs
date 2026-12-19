use classic_scangame_core::run_game_setup_intake_from_settings;
use classic_user_settings_core::prepare_interactive_startup;
use classic_vocabulary::Vocabulary;
use tempfile::TempDir;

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
