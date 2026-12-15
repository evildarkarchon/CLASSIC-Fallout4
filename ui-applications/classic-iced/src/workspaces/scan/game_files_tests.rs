use classic_user_settings_core::{UserSettings, bootstrap_if_missing};
use tempfile::TempDir;

use super::*;

#[test]
fn build_game_setup_intake_executes_cleanly_on_bootstrapped_root() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());

    let intake = build_game_setup_intake(temp.path(), &settings);
    let result = intake.run();
    assert_eq!(
        result.game_id,
        settings.game_setup_settings().managed_game()
    );
    assert!(!result.status.label().is_empty());
}
