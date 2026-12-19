use std::path::PathBuf;

use crate::{
    UserSettings, UserSettingsUpdate, UserSettingsUpdatePreview, prepare_interactive_startup,
};
use tempfile::TempDir;

use super::*;

fn setup_with_paths(papyrus_log: Option<&str>, documents_root: Option<&str>) -> GameSetupSettings {
    let mut setup = GameSetupSettings::published_defaults();
    setup.papyrus_log =
        Preference::new(papyrus_log.map(str::to_string), PreferenceOrigin::Document);
    setup.documents_root = Preference::new(
        documents_root.map(str::to_string),
        PreferenceOrigin::Document,
    );
    setup
}

#[test]
fn resolved_papyrus_log_path_is_none_when_both_paths_absent_or_whitespace() {
    let defaults = GameSetupSettings::published_defaults();
    assert_eq!(defaults.resolved_papyrus_log_path(), None);

    let whitespace_only = setup_with_paths(Some("   \t\n "), Some("   "));
    assert_eq!(whitespace_only.resolved_papyrus_log_path(), None);

    let empty_strings = setup_with_paths(Some(""), Some(""));
    assert_eq!(empty_strings.resolved_papyrus_log_path(), None);
}

#[test]
fn resolved_papyrus_log_path_derives_from_documents_root_when_override_absent_or_blank() {
    let docs_dir = PathBuf::from(r"C:\Users\Player\Documents\My Games\Fallout4");
    let expected = docs_dir.join("Logs").join("Script").join("Papyrus.0.log");

    let from_docs = setup_with_paths(None, Some(r"C:\Users\Player\Documents\My Games\Fallout4"));
    assert_eq!(
        from_docs.resolved_papyrus_log_path(),
        Some(expected.clone())
    );

    let blank_override = setup_with_paths(
        Some("   "),
        Some(r"  C:\Users\Player\Documents\My Games\Fallout4  "),
    );
    assert_eq!(blank_override.resolved_papyrus_log_path(), Some(expected));
}

#[test]
fn resolved_papyrus_log_path_prefers_trimmed_explicit_override() {
    let setup = setup_with_paths(
        Some(r"  D:\CustomLogs\Papyrus.0.log  "),
        Some(r"C:\Users\Player\Documents\My Games\Fallout4"),
    );
    assert_eq!(
        setup.resolved_papyrus_log_path(),
        Some(PathBuf::from(r"D:\CustomLogs\Papyrus.0.log"))
    );
}

#[test]
fn resolved_papyrus_log_path_round_trips_through_persisted_user_settings() {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;
    assert_eq!(
        settings.game_setup_settings().resolved_papyrus_log_path(),
        None
    );

    let docs_dir = temp.path().join("MyDocs");
    std::fs::create_dir_all(&docs_dir).unwrap();
    let UserSettingsUpdatePreview::Accepted(accepted) = settings.preview_update(
        UserSettingsUpdate::new().with_documents_root(Some(docs_dir.display().to_string())),
    ) else {
        panic!("expected accepted documents_root update");
    };
    accepted.commit(temp.path()).unwrap();

    let with_docs = UserSettings::open(temp.path());
    assert_eq!(
        with_docs.game_setup_settings().resolved_papyrus_log_path(),
        Some(docs_dir.join("Logs").join("Script").join("Papyrus.0.log"))
    );

    let custom_log = temp.path().join("CustomPapyrus.0.log");
    let UserSettingsUpdatePreview::Accepted(accepted2) = with_docs.preview_update(
        UserSettingsUpdate::new().with_papyrus_log_path(Some(custom_log.display().to_string())),
    ) else {
        panic!("expected accepted papyrus_log_path update");
    };
    accepted2.commit(temp.path()).unwrap();

    let with_override = UserSettings::open(temp.path());
    assert_eq!(
        with_override
            .game_setup_settings()
            .resolved_papyrus_log_path(),
        Some(custom_log)
    );
}
