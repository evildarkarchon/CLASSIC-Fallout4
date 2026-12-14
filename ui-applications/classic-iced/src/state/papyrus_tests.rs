use classic_user_settings_core::{
    UserSettings, UserSettingsUpdate, UserSettingsUpdatePreview, bootstrap_if_missing,
};
use tempfile::TempDir;

use super::*;

#[test]
fn papyrus_window_size_clamps_to_minimum_and_tracks_persist_eligibility() {
    assert_eq!(
        PapyrusWindowSize::clamped(200, 150),
        PapyrusWindowSize {
            width: MIN_PAPYRUS_WINDOW_WIDTH,
            height: MIN_PAPYRUS_WINDOW_HEIGHT,
        }
    );

    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());

    let mut state = PapyrusState::from_settings(&settings);
    assert_eq!(
        state.current_size,
        PapyrusWindowSize {
            width: DEFAULT_PAPYRUS_WINDOW_WIDTH,
            height: DEFAULT_PAPYRUS_WINDOW_HEIGHT,
        }
    );
    // Unchanged size skips persistence.
    assert_eq!(state.changed_size_for_persist(&settings), None);

    // Resizing changes persisted diff.
    state.record_resized(510.0, 440.0);
    assert_eq!(
        state.changed_size_for_persist(&settings),
        Some(PapyrusWindowSize {
            width: 510,
            height: 440,
        })
    );

    // Marking persisted clears diff.
    state.mark_persisted(PapyrusWindowSize {
        width: 510,
        height: 440,
    });
    assert_eq!(state.changed_size_for_persist(&settings), None);
}

#[test]
fn resolve_papyrus_log_path_prefers_explicit_override_over_documents_root() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());
    assert_eq!(resolve_papyrus_log_path(&settings), None);

    // Configure documents_root -> derives <documents_root>/Logs/Script/Papyrus.0.log.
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
        resolve_papyrus_log_path(&with_docs),
        Some(docs_dir.join("Logs").join("Script").join("Papyrus.0.log"))
    );

    // Explicit Papyrus Log Path overrides derived path.
    let custom_log = temp.path().join("CustomPapyrus.log");
    let UserSettingsUpdatePreview::Accepted(accepted2) = with_docs.preview_update(
        UserSettingsUpdate::new().with_papyrus_log_path(Some(custom_log.display().to_string())),
    ) else {
        panic!("expected accepted papyrus_log_path update");
    };
    accepted2.commit(temp.path()).unwrap();

    let with_override = UserSettings::open(temp.path());
    assert_eq!(resolve_papyrus_log_path(&with_override), Some(custom_log));
}

#[test]
fn papyrus_state_machine_handles_waiting_attach_update_rotation_and_stop() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let docs_dir = temp.path().join("Docs");
    std::fs::create_dir_all(&docs_dir).unwrap();
    let settings = UserSettings::open(temp.path());
    let UserSettingsUpdatePreview::Accepted(accepted) = settings.preview_update(
        UserSettingsUpdate::new().with_documents_root(Some(docs_dir.display().to_string())),
    ) else {
        panic!("expected accepted update");
    };
    accepted.commit(temp.path()).unwrap();
    let settings = UserSettings::open(temp.path());

    let expected_path = docs_dir.join("Logs").join("Script").join("Papyrus.0.log");
    let mut state = PapyrusState::from_settings(&settings);
    assert!(state.active_poll_path().is_none());

    state.begin_open(&settings);
    assert_eq!(state.active_poll_path(), Some(expected_path.clone()));
    assert_eq!(
        state.status,
        PapyrusMonitorStatus::Waiting {
            expected_path: expected_path.clone(),
        }
    );

    // Attach event
    let attached_stats = PapyrusStats {
        dumps: 1,
        stacks: 2,
        warnings: 3,
        errors: 1,
        last_modified: None,
        lines_processed: 10,
    };
    state.apply_poll_event(PapyrusPollEvent::Attached {
        stats: attached_stats.clone(),
    });
    assert_eq!(state.stats, attached_stats);
    assert_eq!(
        state.status,
        PapyrusMonitorStatus::Monitoring {
            path: expected_path.clone(),
            rotated_notice: false,
        }
    );

    // Rotation resets counters and flags rotated_notice
    let rotated_stats = PapyrusStats {
        dumps: 0,
        stacks: 0,
        warnings: 1,
        errors: 0,
        last_modified: None,
        lines_processed: 2,
    };
    state.apply_poll_event(PapyrusPollEvent::Rotated {
        stats: rotated_stats.clone(),
    });
    assert_eq!(state.stats, rotated_stats);
    assert_eq!(
        state.status,
        PapyrusMonitorStatus::Monitoring {
            path: expected_path.clone(),
            rotated_notice: true,
        }
    );

    // Subsequent normal update clears rotated_notice
    let updated_stats = PapyrusStats {
        lines_processed: 5,
        ..rotated_stats
    };
    state.apply_poll_event(PapyrusPollEvent::Updated {
        stats: updated_stats.clone(),
    });
    assert_eq!(state.stats, updated_stats);
    assert_eq!(
        state.status,
        PapyrusMonitorStatus::Monitoring {
            path: expected_path,
            rotated_notice: false,
        }
    );

    // Stop clears active polling
    state.stop_monitoring();
    assert!(state.active_poll_path().is_none());
    assert_eq!(state.status, PapyrusMonitorStatus::Idle);
}
