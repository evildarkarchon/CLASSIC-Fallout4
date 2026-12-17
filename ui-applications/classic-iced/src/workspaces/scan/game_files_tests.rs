use classic_user_settings_core::prepare_interactive_startup;
use tempfile::TempDir;

use super::*;

#[test]
fn build_game_setup_intake_executes_cleanly_on_bootstrapped_root() {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;

    let intake = build_game_setup_intake(temp.path(), &settings);
    let result = intake.run();
    assert_eq!(
        result.game_id,
        settings.game_setup_settings().managed_game()
    );
    assert!(!result.status.label().is_empty());
}
