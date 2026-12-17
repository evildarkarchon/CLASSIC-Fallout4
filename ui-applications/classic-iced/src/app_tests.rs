use std::fs;
use std::path::PathBuf;

use classic_scan_presentation::{DisplayLine, DisplaySegment, DisplaySeverity, RecoveryPrompt};
use classic_user_settings_core::{
    IcedMainWindowTransition, IcedStateTransition, UserSettings, UserSettingsUpdate,
    UserSettingsUpdatePreview, prepare_interactive_startup,
};
use tempfile::TempDir;

use crate::shell::modals::{
    ActiveModal, DecisionKind, HelpModalContent, LocalIgnoreRecoveryModalData, PendingSettingsLeave,
};
use crate::shell::signal::{SettingsSection, SettingsUpdateSource};
use crate::shell::state::Workspace;
use crate::workspaces::{backups, papyrus, results, scan, settings, updates};

use super::*;

fn app_with_bootstrapped_settings() -> (TempDir, App) {
    let temp = TempDir::new().expect("temp dir should be created");
    let settings = prepare_interactive_startup(temp.path()).settings;
    let app = App::new_for_testing(temp.path().to_path_buf(), settings);
    (temp, app)
}

#[test]
fn rail_navigation_and_shortcut_respect_modal_and_yaml_lock() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    assert_eq!(app.shell.active_workspace, Workspace::Scan);

    // Normal navigation
    let effects = app.reduce(Message::NavigateTo(Workspace::Results));
    assert!(effects.is_empty());
    assert_eq!(app.shell.active_workspace, Workspace::Results);

    // Global Ctrl+, opens Settings when idle and no modal is open
    app.reduce(Message::ShortcutOpenSettings);
    assert_eq!(app.shell.active_workspace, Workspace::Settings);

    // Opening a modal suppresses global workspace shortcuts
    app.reduce(Message::NavigateTo(Workspace::Scan));
    app.reduce(Message::OpenAbout);
    assert!(matches!(app.active_modal, Some(ActiveModal::About)));

    app.reduce(Message::ShortcutOpenSettings);
    assert_eq!(
        app.shell.active_workspace,
        Workspace::Scan,
        "global Ctrl+, shortcut must be suppressed while any modal is open"
    );

    // Escape dismisses Informational About modal
    app.reduce(Message::ModalEscapePressed);
    assert!(app.active_modal.is_none());

    // YAML update lock derived from UpdatesWorkspace blocks navigation, OpenSettingsSection, and close
    app.updates.yaml_updates.operation = updates::YamlDataOperation::Checking;
    assert!(app.is_yaml_update_in_flight());

    app.reduce(Message::NavigateTo(Workspace::Backups));
    assert_eq!(app.shell.active_workspace, Workspace::Scan);
    assert!(app.updates.yaml_updates.lock_notice.is_some());

    app.reduce(Message::OpenSettingsSection(SettingsSection::Paths));
    assert_eq!(app.shell.active_workspace, Workspace::Scan);

    let id = app.main_window_id().unwrap();
    let close_effects = app.reduce(Message::WindowCloseRequested(id));
    assert!(close_effects.is_empty());
    assert!(!app.shell.shutting_down);
}

#[test]
fn dirty_settings_guard_protects_navigation_and_window_close() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let id = app.main_window_id().unwrap();

    app.reduce(Message::NavigateTo(Workspace::Settings));
    app.reduce(Message::Settings(settings::Message::Edit(
        settings::FieldEdit::FcxMode(true),
    )));
    assert!(app.is_settings_dirty());

    // Attempting to navigate away opens DirtySettingsGuard modal
    app.reduce(Message::NavigateTo(Workspace::Scan));
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::DirtySettingsGuard {
            target: PendingSettingsLeave::Navigate(Workspace::Scan),
        })
    );

    // Stay / Escape cancels leave and preserves dirty edits
    app.reduce(Message::ModalEscapePressed);
    assert!(app.active_modal.is_none());
    assert!(app.is_settings_dirty());
    assert_eq!(app.shell.active_workspace, Workspace::Settings);

    // Attempting to close while dirty opens DirtySettingsGuard targeting CloseWindow
    app.reduce(Message::WindowCloseRequested(id));
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::DirtySettingsGuard {
            target: PendingSettingsLeave::CloseWindow(id),
        })
    );

    // Discard reverts edits, closes modal, and proceeds to CollectCloseGeometry
    let close_effects = app.reduce(Message::DirtyGuardDiscard);
    assert!(app.active_modal.is_none());
    assert!(!app.is_settings_dirty());
    assert!(app.shell.shutting_down);
    assert_eq!(close_effects, vec![Effect::CollectCloseGeometry(id)]);
}

#[test]
fn mutual_exclusion_locks_across_scan_yaml_and_backups() {
    let (temp, mut app) = app_with_bootstrapped_settings();
    let game_dir = temp.path().join("Fallout4");
    fs::create_dir_all(&game_dir).expect("game dir");

    // Configure valid game_root via apply_user_settings
    let UserSettingsUpdatePreview::Accepted(accepted) = app.settings.preview_update(
        UserSettingsUpdate::new().with_game_root(Some(game_dir.display().to_string())),
    ) else {
        panic!("expected accepted preview");
    };
    accepted.commit(temp.path()).unwrap();
    let reopened = UserSettings::open(temp.path());
    let prop_effects = app.apply_user_settings(reopened, SettingsUpdateSource::SettingsSave);
    assert!(
        prop_effects
            .iter()
            .any(|e| matches!(e, Effect::Backups(backups::Effect::RefreshStatuses { .. })))
    );

    // Starting a Crash Log scan blocks YAML apply/rollback and concurrent Game Files scans
    let start_effects = app.reduce(Message::Scan(scan::Message::StartCrashLogScan));
    assert!(
        start_effects
            .iter()
            .any(|e| matches!(e, Effect::Scan(scan::Effect::RunCrashLogScan { .. })))
    );
    assert!(app.is_scan_or_recovery_active());
    assert!(app.results_watcher_paused());

    assert!(
        app.reduce(Message::Scan(scan::Message::StartGameFilesScan))
            .is_empty()
    );
    assert!(
        app.reduce(Message::Updates(updates::Message::YamlDataRequestRollback))
            .is_empty()
    );
    assert!(app.updates.yaml_updates.lock_notice.is_some());

    // Starting a Game Files scan while a backup is busy is blocked
    app.scan.state.active_scan = scan::ActiveScanKind::Idle;
    app.backups.active_operation = Some(backups::ActiveBackupOperation {
        backup_type: classic_resource_core::BackupType::XSE,
        kind: backups::BackupOperationKind::Create,
    });
    assert!(
        app.reduce(Message::Scan(scan::Message::StartGameFilesScan))
            .is_empty()
    );
    assert!(app.shell.bottom_status_text.contains("backup"));

    // Starting a backup while Game Files scan is active is blocked
    app.backups.active_operation = None;
    app.scan.state.active_scan = scan::ActiveScanKind::GameFilesRunning;
    assert!(app.is_game_files_scan_active());
    assert!(
        app.reduce(Message::Backups(backups::Message::RequestCreate(
            classic_resource_core::BackupType::XSE
        )))
        .is_empty()
    );
}

#[test]
fn decision_modal_shutdown_drain_stashes_and_restores_recovery_modal() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let id = app.main_window_id().unwrap();

    // Simulate paused recovery modal
    let recovery_data = LocalIgnoreRecoveryModalData {
        prompt: RecoveryPrompt {
            lines: vec![DisplayLine {
                severity: DisplaySeverity::Warning,
                segments: vec![DisplaySegment::Text("Malformed Local Ignore")],
            }],
            decisions: Vec::new(),
            context_lines: Vec::new(),
        },
        run_message: Some("Recovery required".to_string()),
    };
    app.scan.state.active_scan = scan::ActiveScanKind::CrashLogRecoveryPending;
    app.active_modal = Some(ActiveModal::LocalIgnoreRecovery(recovery_data.clone()));

    // Window close stashes LocalIgnoreRecovery and opens CancelActiveWorkAndExit Decision modal
    let close_effects = app.reduce(Message::WindowCloseRequested(id));
    assert!(close_effects.is_empty());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::CancelActiveWorkAndExit,
            ..
        })
    ));

    // Backdrop click does NOT dismiss Decision modal
    app.reduce(Message::ModalBackdropClicked);
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::CancelActiveWorkAndExit,
            ..
        })
    ));

    // Escape / CancelDecisionModal restores the stashed LocalIgnoreRecovery modal
    app.reduce(Message::ModalEscapePressed);
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::LocalIgnoreRecovery(recovery_data))
    );
    assert!(!app.shell.shutting_down);

    // Re-open CancelActiveWorkAndExit and confirm -> enters shutdown drain
    app.reduce(Message::WindowCloseRequested(id));
    let confirm_effects = app.reduce(Message::ConfirmDecisionModal);
    assert!(app.shell.shutting_down);
    // Without a held PendingRecovery handle, begin_shutdown_drain emits ActiveWorkDrained -> CollectCloseGeometry
    assert_eq!(confirm_effects, vec![Effect::CollectCloseGeometry(id)]);
}

#[test]
fn apply_user_settings_on_reload_triggers_discover_reports_and_backup_refresh() {
    let (temp, mut app) = app_with_bootstrapped_settings();
    let custom_dir = temp.path().join("ExternalLogs");
    let game_dir = temp.path().join("Fallout4");
    fs::create_dir_all(&custom_dir).expect("custom dir");
    fs::create_dir_all(&game_dir).expect("game dir");

    // Simulate external disk change updating BOTH custom_scan_input and game_root
    let UserSettingsUpdatePreview::Accepted(accepted) = app.settings.preview_update(
        UserSettingsUpdate::new()
            .with_custom_scan_input(Some(custom_dir.display().to_string()))
            .with_game_root(Some(game_dir.display().to_string())),
    ) else {
        panic!("expected accepted preview");
    };
    accepted
        .commit(temp.path())
        .expect("commit external change");
    let reloaded = UserSettings::open(temp.path());

    // Drive Settings::Reloaded through App::reduce -> UserSettingsUpdated(SettingsReload)
    let effects = app.reduce(Message::Settings(settings::Message::Reloaded(Ok(
        Box::new(reloaded),
    ))));

    // Must emit EXACTLY ONE DiscoverReports (fixing previous SettingsReloaded omission)
    let discover_count = effects
        .iter()
        .filter(|e| matches!(e, Effect::Results(results::Effect::DiscoverReports { .. })))
        .count();
    assert_eq!(
        discover_count, 1,
        "SettingsReload with changed custom_scan_input must trigger DiscoverReports once, got: {effects:?}"
    );

    // Must emit EXACTLY ONE RefreshStatuses for changed game_root
    let refresh_count = effects
        .iter()
        .filter(|e| matches!(e, Effect::Backups(backups::Effect::RefreshStatuses { .. })))
        .count();
    assert_eq!(
        refresh_count, 1,
        "SettingsReload with changed game_root must trigger Backups refresh once, got: {effects:?}"
    );

    // Scan workspace locations must be synced to the reloaded snapshot
    assert_eq!(
        app.scan.custom_scan_folder(),
        custom_dir.display().to_string()
    );
}

#[test]
fn close_persists_combined_main_papyrus_zoom_and_split_only_when_changed_and_eligible() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let main_id = app.main_window_id().unwrap();

    // Unchanged state -> CollectCloseGeometry -> Exit without PersistIcedState
    assert_eq!(
        app.reduce(Message::WindowCloseRequested(main_id)),
        vec![Effect::CollectCloseGeometry(main_id)]
    );
    let initial = app.shell.persisted_main_window;
    assert_eq!(
        app.reduce(Message::CloseGeometryCollected {
            maximized: initial.maximized,
            width: initial.width,
            height: initial.height,
        }),
        vec![Effect::Exit]
    );

    // Changed main window, papyrus window, zoom, and split width -> single PersistIcedState
    app.shell.shutting_down = false;
    let papyrus_id = window::Id::unique();
    app.papyrus.window_id = Some(papyrus_id);
    app.papyrus.active = true;
    app.reduce(Message::Results(results::Message::ZoomIn));
    app.reduce(Message::Results(results::Message::SplitResized(42)));

    assert_eq!(
        app.reduce(Message::WindowCloseRequested(main_id)),
        vec![Effect::CollectAllCloseGeometry {
            main_id,
            papyrus_id,
        }]
    );
    assert!(!app.is_papyrus_active());

    let effects = app.reduce(Message::CloseAllGeometryCollected {
        maximized: false,
        width: 1360,
        height: 840,
        papyrus_width: 520,
        papyrus_height: 410,
    });
    assert_eq!(
        effects,
        vec![Effect::PersistIcedState {
            classic_root: app.classic_root.clone(),
            revision: app.settings.revision().clone(),
            transition: IcedStateTransition {
                main_window: Some(IcedMainWindowTransition {
                    maximized: false,
                    width: 1360,
                    height: 840,
                }),
                papyrus_window: Some((520, 410)),
                results_zoom_percent: Some(110),
                results_list_width_percent: Some(42),
            },
        }]
    );
    assert_eq!(
        app.reduce(Message::IcedStatePersisted(Ok(()))),
        vec![Effect::Exit]
    );
}

#[test]
fn close_skips_persist_when_user_settings_are_degraded() {
    let temp = TempDir::new().expect("temp dir");
    fs::write(temp.path().join("CLASSIC Settings.yaml"), "broken: [yaml").unwrap();
    let degraded = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), degraded);

    let effects = app.reduce(Message::CloseGeometryCollected {
        maximized: true,
        width: 1400,
        height: 900,
    });
    assert_eq!(
        effects,
        vec![Effect::Exit],
        "BlockedUntrusted UserSettings must skip UI.iced persistence on close"
    );
}

#[test]
fn hover_clearing_non_scan_drop_notice_help_cache_clipboard_and_focus_work() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let id = app.main_window_id().unwrap();

    // All hover clear triggers reset scan hover highlight
    app.reduce(Message::WindowFileHovered(id));
    assert!(app.scan.state.is_file_hovered);
    app.reduce(Message::WindowFilesHoveredLeft(id));
    assert!(!app.scan.state.is_file_hovered);

    app.reduce(Message::WindowFileHovered(id));
    app.reduce(Message::WindowUnfocused(id));
    assert!(!app.scan.state.is_file_hovered);

    app.reduce(Message::WindowFileHovered(id));
    app.reduce(Message::WindowMousePressed);
    assert!(!app.scan.state.is_file_hovered);

    app.reduce(Message::WindowFileHovered(id));
    app.reduce(Message::NavigateTo(Workspace::Results));
    assert!(!app.scan.state.is_file_hovered);

    // Dropping on non-Scan shows brief non-blocking shell notice
    let non_scan_drop = app.reduce(Message::WindowFileDropped(
        id,
        PathBuf::from(r"C:\Logs\crash-b.log"),
    ));
    assert_eq!(
        app.shell.shell_notice.as_ref().map(|n| n.message.as_str()),
        Some("Switch to Scan to add targeted inputs.")
    );
    assert!(matches!(
        non_scan_drop.as_slice(),
        [Effect::ScheduleShellNoticeClear { .. }]
    ));

    // Help load + error surfacing + cache reuse
    let load_effects = app.reduce(Message::OpenHelp);
    assert_eq!(
        load_effects,
        vec![Effect::LoadHelpText {
            classic_root: app.classic_root.clone(),
        }]
    );
    app.reduce(Message::HelpLoaded(Err(
        "Failed to load CLASSIC Help text: missing candidate".to_string(),
    )));
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::Help {
            content: HelpModalContent::Error(
                "Failed to load CLASSIC Help text: missing candidate".to_string()
            ),
        })
    );
    assert!(app.cached_help_text.is_none());

    app.reduce(Message::HelpLoaded(Ok("Help body".to_string())));
    app.reduce(Message::DismissModal);
    assert!(app.reduce(Message::OpenHelp).is_empty());
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::Help {
            content: HelpModalContent::Loaded("Help body".to_string()),
        })
    );

    // Focus main window
    assert_eq!(
        app.reduce(Message::FocusMainWindow),
        vec![Effect::FocusMainWindow(id)]
    );

    // Clipboard feedback lifecycle
    let clip_effects = app.reduce(Message::CopyToClipboard {
        label: "Path".to_string(),
        text: r"C:\Games\CLASSIC Settings.yaml".to_string(),
    });
    assert_eq!(
        clip_effects,
        vec![Effect::WriteClipboard {
            label: "Path".to_string(),
            text: r"C:\Games\CLASSIC Settings.yaml".to_string(),
            generation: 1,
        }]
    );
    let clear_effects = app.reduce(Message::ClipboardWritten {
        label: "Path".to_string(),
        generation: 1,
        result: Ok(()),
    });
    assert_eq!(
        clear_effects,
        vec![Effect::ScheduleClipboardClear { generation: 1 }]
    );
    assert_eq!(
        app.shell
            .clipboard_feedback
            .as_ref()
            .map(|f| f.message.as_str()),
        Some("Path copied!")
    );
    app.reduce(Message::ClearClipboardFeedback(1));
    assert!(app.shell.clipboard_feedback.is_none());
}

#[test]
fn papyrus_open_and_close_update_derived_active_state_and_main_window_focus() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let main_id = app.main_window_id().unwrap();
    assert!(!app.is_papyrus_active());

    let open_effects = app.reduce(Message::Papyrus(papyrus::Message::OpenOrFocus));
    assert!(app.is_papyrus_active());
    assert!(matches!(
        open_effects.as_slice(),
        [Effect::Papyrus(papyrus::Effect::OpenWindow { .. })]
    ));

    let papyrus_id = window::Id::unique();
    app.reduce(Message::Papyrus(papyrus::Message::WindowOpened(papyrus_id)));
    assert_eq!(app.papyrus_window_id(), Some(papyrus_id));
    assert_eq!(app.title(papyrus_id), papyrus::PAPYRUS_WINDOW_TITLE);

    // OpenSettingsPaths from Papyrus navigates to Settings -> Paths and focuses main window
    let jump_effects = app.reduce(Message::Papyrus(papyrus::Message::OpenSettingsPaths));
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert_eq!(app.settings_ws.active_section(), SettingsSection::Paths);
    assert_eq!(jump_effects, vec![Effect::FocusMainWindow(main_id)]);
}
