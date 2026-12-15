use classic_user_settings_core::{
    UserSettings, UserSettingsUpdate, UserSettingsUpdatePreview, bootstrap_if_missing,
};
use tempfile::TempDir;

use super::*;

fn ctx<'a>(
    classic_root: &'a Path,
    settings: &'a UserSettings,
    shutting_down: bool,
) -> PapyrusContext<'a> {
    PapyrusContext {
        classic_root,
        settings,
        shutting_down,
    }
}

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

    let mut ws = PapyrusWorkspace::from_settings(&settings);
    assert_eq!(
        ws.current_size,
        PapyrusWindowSize {
            width: DEFAULT_PAPYRUS_WINDOW_WIDTH,
            height: DEFAULT_PAPYRUS_WINDOW_HEIGHT,
        }
    );
    // Unchanged size skips persistence.
    assert_eq!(ws.persistable_window_size(&settings), None);

    // Resizing changes persisted diff.
    ws.record_resized(510.0, 440.0);
    assert_eq!(
        ws.persistable_window_size(&settings),
        Some(PapyrusWindowSize {
            width: 510,
            height: 440,
        })
    );

    // Marking persisted clears diff.
    ws.mark_persisted(PapyrusWindowSize {
        width: 510,
        height: 440,
    });
    assert_eq!(ws.persistable_window_size(&settings), None);

    // Degraded (BlockedUntrusted) settings skip persistence even when resized.
    let bad_temp = TempDir::new().expect("bad temp dir");
    std::fs::write(bad_temp.path().join("CLASSIC Settings.yaml"), "bad: [yaml").unwrap();
    let degraded = UserSettings::open(bad_temp.path());
    ws.record_resized(600.0, 500.0);
    assert_eq!(ws.persistable_window_size(&degraded), None);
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
fn papyrus_workspace_reducer_handles_open_focus_settings_jump_and_close_persistence() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());

    let mut ws = PapyrusWorkspace::from_settings(&settings);
    assert!(!ws.is_active());
    assert!(ws.window_id().is_none());

    // 1. Opening when documents_root is unset enters NotConfigured state.
    let open = ws.reduce(Message::OpenOrFocus, ctx(temp.path(), &settings, false));
    assert_eq!(
        open.effects,
        vec![Effect::OpenWindow {
            width: DEFAULT_PAPYRUS_WINDOW_WIDTH,
            height: DEFAULT_PAPYRUS_WINDOW_HEIGHT,
        }]
    );
    assert!(ws.is_active());
    assert!(ws.is_open_or_opening());
    assert_eq!(ws.status, PapyrusMonitorStatus::NotConfigured);

    // Duplicate click while opening is a no-op.
    assert_eq!(
        ws.reduce(Message::OpenOrFocus, ctx(temp.path(), &settings, false)),
        Outcome::empty()
    );

    let papyrus_id = window::Id::unique();
    assert_eq!(
        ws.reduce(
            Message::WindowOpened(papyrus_id),
            ctx(temp.path(), &settings, false)
        ),
        Outcome::empty()
    );
    assert_eq!(ws.window_id(), Some(papyrus_id));
    assert_eq!(ws.title(), PAPYRUS_WINDOW_TITLE);

    // Clicking while already open focuses the detached window.
    assert_eq!(
        ws.reduce(Message::OpenOrFocus, ctx(temp.path(), &settings, false)),
        Outcome::with_effect(Effect::FocusWindow(papyrus_id))
    );

    // OpenSettingsPaths emits OpenSettingsSection(Paths) and FocusMainWindow signals.
    let jump = ws.reduce(
        Message::OpenSettingsPaths,
        ctx(temp.path(), &settings, false),
    );
    assert!(jump.effects.is_empty());
    assert_eq!(
        jump.signals,
        vec![
            ShellSignal::OpenSettingsSection(SettingsSection::Paths),
            ShellSignal::FocusMainWindow,
        ]
    );

    // 2. Resizing + StopMonitoring collects close geometry, closes window, and persists size.
    ws.reduce(
        Message::WindowResized(Size::new(500.0, 410.0)),
        ctx(temp.path(), &settings, false),
    );
    let stop = ws.reduce(Message::StopMonitoring, ctx(temp.path(), &settings, false));
    assert!(!ws.is_active());
    assert_eq!(stop.effects, vec![Effect::CollectCloseGeometry(papyrus_id)]);

    let collected = ws.reduce(
        Message::CloseGeometryCollected {
            window_id: papyrus_id,
            width: 500,
            height: 410,
        },
        ctx(temp.path(), &settings, false),
    );
    assert!(ws.window_id().is_none());
    assert_eq!(
        collected.effects,
        vec![
            Effect::CloseWindow(papyrus_id),
            Effect::PersistWindowSize {
                classic_root: temp.path().to_path_buf(),
                revision: settings.revision().clone(),
                size: PapyrusWindowSize {
                    width: 500,
                    height: 410,
                },
            },
        ]
    );

    // WindowSizePersisted updates persisted baseline and emits UserSettingsUpdated when reopened.
    let reopened = UserSettings::open(temp.path());
    let persisted = ws.reduce(
        Message::WindowSizePersisted {
            size: PapyrusWindowSize {
                width: 500,
                height: 410,
            },
            result: Ok(Some(Box::new(reopened))),
        },
        ctx(temp.path(), &settings, false),
    );
    assert!(persisted.effects.is_empty());
    assert!(matches!(
        persisted.signals.as_slice(),
        [ShellSignal::UserSettingsUpdated {
            source: SettingsUpdateSource::PapyrusClose,
            ..
        }]
    ));
    assert_eq!(ws.persistable_window_size(&settings), None);

    // 3. Reopening uses the persisted 500x410 dimensions; stale WindowOpened after shutdown closes it.
    let reopen = ws.reduce(Message::OpenOrFocus, ctx(temp.path(), &settings, false));
    assert_eq!(
        reopen.effects,
        vec![Effect::OpenWindow {
            width: 500,
            height: 410,
        }]
    );
    let late_id = window::Id::unique();
    let late_open = ws.reduce(
        Message::WindowOpened(late_id),
        ctx(temp.path(), &settings, true),
    );
    assert_eq!(late_open.effects, vec![Effect::CloseWindow(late_id)]);
}

#[test]
fn papyrus_workspace_poll_events_and_settings_update_transitions() {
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
    let mut ws = PapyrusWorkspace::from_settings(&settings);
    assert!(ws.active_poll_path().is_none());

    ws.reduce(Message::OpenOrFocus, ctx(temp.path(), &settings, false));
    assert_eq!(ws.active_poll_path(), Some(expected_path.clone()));
    assert_eq!(
        ws.status,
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
    ws.reduce(
        Message::PollEvent(PapyrusPollEvent::Attached {
            stats: attached_stats.clone(),
        }),
        ctx(temp.path(), &settings, false),
    );
    assert_eq!(ws.stats, attached_stats);
    assert_eq!(
        ws.status,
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
    ws.reduce(
        Message::PollEvent(PapyrusPollEvent::Rotated {
            stats: rotated_stats.clone(),
        }),
        ctx(temp.path(), &settings, false),
    );
    assert_eq!(ws.stats, rotated_stats);
    assert_eq!(
        ws.status,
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
    ws.reduce(
        Message::PollEvent(PapyrusPollEvent::Updated {
            stats: updated_stats.clone(),
        }),
        ctx(temp.path(), &settings, false),
    );
    assert_eq!(ws.stats, updated_stats);
    assert_eq!(
        ws.status,
        PapyrusMonitorStatus::Monitoring {
            path: expected_path,
            rotated_notice: false,
        }
    );

    // Updating settings to a custom Papyrus log path resets counters and transitions to Waiting.
    let custom_log = temp.path().join("Override.log");
    let UserSettingsUpdatePreview::Accepted(accepted2) = settings.preview_update(
        UserSettingsUpdate::new().with_papyrus_log_path(Some(custom_log.display().to_string())),
    ) else {
        panic!("expected accepted override update");
    };
    accepted2.commit(temp.path()).unwrap();
    let updated_settings = UserSettings::open(temp.path());
    ws.on_settings_updated(&updated_settings);
    assert_eq!(ws.active_poll_path(), Some(custom_log.clone()));
    assert_eq!(ws.stats.lines_processed, 0);
    assert_eq!(
        ws.status,
        PapyrusMonitorStatus::Waiting {
            expected_path: custom_log,
        }
    );

    // Shutdown stop keeps window_id intact for close geometry collection while halting polling.
    let win_id = window::Id::unique();
    ws.reduce(
        Message::WindowOpened(win_id),
        ctx(temp.path(), &updated_settings, false),
    );
    ws.stop_for_shutdown();
    assert!(!ws.is_active());
    assert!(ws.active_poll_path().is_none());
    assert_eq!(ws.status, PapyrusMonitorStatus::Idle);
    assert_eq!(ws.window_id(), Some(win_id));
}
