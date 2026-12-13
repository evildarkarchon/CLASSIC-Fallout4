use tempfile::TempDir;

use super::*;

fn app_with_bootstrapped_settings() -> (TempDir, App) {
    let temp = TempDir::new().expect("temp dir should be created");
    let _ = classic_user_settings_core::bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());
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

    // Escape dismisses the Informational About modal
    app.reduce(Message::ModalEscapePressed);
    assert!(app.active_modal.is_none());

    // YAML update lock blocks navigation and close
    app.shell.yaml_update_in_flight = true;
    app.reduce(Message::NavigateTo(Workspace::Backups));
    assert_eq!(app.shell.active_workspace, Workspace::Scan);
    let id = app.main_window_id().unwrap();
    let close_effects = app.reduce(Message::WindowCloseRequested(id));
    assert!(close_effects.is_empty());
    assert!(!app.shell.shutting_down);
}

#[test]
fn decision_modal_ignores_backdrop_click_and_maps_escape_to_safe_cancel() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    app.shell.is_scanning = true;
    let id = app.main_window_id().unwrap();

    // Close request while scanning opens a Decision modal instead of exiting.
    let effects = app.reduce(Message::WindowCloseRequested(id));
    assert!(effects.is_empty());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision { .. })
    ));
    assert!(!app.shell.shutting_down);

    // Backdrop click must NOT dismiss a Decision modal.
    app.reduce(Message::ModalBackdropClicked);
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision { .. })
    ));

    // Escape maps strictly to the safe cancel action (Keep Running, not Exit).
    let esc_effects = app.reduce(Message::ModalEscapePressed);
    assert!(esc_effects.is_empty());
    assert!(app.active_modal.is_none());
    assert!(!app.shell.shutting_down);
    assert!(app.shell.is_scanning);
}

#[test]
fn close_emits_persist_effect_only_when_geometry_changed_and_eligible() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let id = app.main_window_id().unwrap();

    // Unchanged geometry -> skips PersistIcedMainWindow and emits Exit directly.
    let req_effects = app.reduce(Message::WindowCloseRequested(id));
    assert_eq!(req_effects, vec![Effect::CollectCloseGeometry(id)]);

    let unchanged_geom = app.shell.persisted_main_window;
    let effects = app.reduce(Message::CloseGeometryCollected {
        maximized: unchanged_geom.maximized,
        width: unchanged_geom.width,
        height: unchanged_geom.height,
    });
    assert_eq!(effects, vec![Effect::Exit]);

    // Reset shutdown flag and simulate resized geometry -> emits PersistIcedState, then Exit.
    app.shell.shutting_down = false;
    let effects = app.reduce(Message::CloseGeometryCollected {
        maximized: false,
        width: 1360,
        height: 840,
    });
    assert_eq!(
        effects,
        vec![Effect::PersistIcedState {
            classic_root: app.classic_root.clone(),
            revision: app.settings.revision().clone(),
            main_window: Some(MainWindowGeometry {
                maximized: false,
                width: 1360,
                height: 840,
            }),
            papyrus_window: None,
            results_zoom_percent: None,
            results_list_width_percent: None,
        }]
    );

    let after_persist = app.reduce(Message::IcedStatePersisted(Ok(())));
    assert_eq!(after_persist, vec![Effect::Exit]);
}

#[test]
fn close_skips_persist_when_user_settings_are_degraded_or_missing() {
    let temp = TempDir::new().expect("temp dir");
    std::fs::write(temp.path().join("CLASSIC Settings.yaml"), "broken: [yaml").unwrap();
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
fn help_modal_emits_load_effect_and_caches_loaded_text() {
    let (_temp, mut app) = app_with_bootstrapped_settings();

    let effects = app.reduce(Message::OpenHelp);
    assert_eq!(
        effects,
        vec![Effect::LoadHelpText {
            bundled_dir: app.classic_root.join("CLASSIC Data").join("databases"),
        }]
    );
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Help {
            content: HelpModalContent::Loading
        })
    ));

    app.reduce(Message::HelpLoaded(Ok("Help body text".to_string())));
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::Help {
            content: HelpModalContent::Loaded("Help body text".to_string())
        })
    );

    // Dismissing and re-opening serves cached help without re-emitting LoadHelpText.
    app.reduce(Message::DismissModal);
    let second_effects = app.reduce(Message::OpenHelp);
    assert!(second_effects.is_empty());
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::Help {
            content: HelpModalContent::Loaded("Help body text".to_string())
        })
    );
}

#[test]
fn focus_main_window_message_emits_focus_effect() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let id = app.main_window_id().unwrap();

    let effects = app.reduce(Message::FocusMainWindow);
    assert_eq!(effects, vec![Effect::FocusMainWindow(id)]);
}

#[test]
fn clipboard_feedback_reports_copied_only_on_ok_and_auto_clears() {
    let (_temp, mut app) = app_with_bootstrapped_settings();

    let effects = app.reduce(Message::CopyToClipboard {
        label: "Path".to_string(),
        text: r"C:\Games\CLASSIC Settings.yaml".to_string(),
    });
    assert_eq!(
        effects,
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
fn mutual_exclusion_prevents_concurrent_scans_and_blocks_during_yaml_update() {
    let (_temp, mut app) = app_with_bootstrapped_settings();

    // Start Crash Log scan (Standard)
    let effects = app.reduce(Message::StartCrashLogScan);
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::RunCrashLogScan { .. }))
    );
    assert!(app.shell.is_scanning);
    assert!(matches!(
        app.scan.active_scan,
        ActiveScanKind::CrashLogRunning { cancelling: false }
    ));

    // Starting a second Crash Log scan or a Game Files scan while busy is rejected
    assert!(app.reduce(Message::StartCrashLogScan).is_empty());
    assert!(app.reduce(Message::StartGameFilesScan).is_empty());

    // Cooperative Cancel sets cancellation synchronously and switches to cancelling state
    assert!(app.reduce(Message::CancelActiveScan).is_empty());
    assert!(
        app.active_cancellation()
            .is_some_and(Cancellation::is_cancelled)
    );
    assert!(matches!(
        app.scan.active_scan,
        ActiveScanKind::CrashLogRunning { cancelling: true }
    ));

    // Once idle, YAML update lock also blocks scan launches
    app.scan.active_scan = ActiveScanKind::Idle;
    app.shell.is_scanning = false;
    app.shell.yaml_update_in_flight = true;
    assert!(app.reduce(Message::StartCrashLogScan).is_empty());
    assert!(app.reduce(Message::StartGameFilesScan).is_empty());
}

#[test]
fn all_six_hover_clear_triggers_reset_is_file_hovered_and_drop_coalesces() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let id = app.main_window_id().unwrap();

    // Hover accepted on Scan when no modal is open
    app.reduce(Message::WindowFileHovered(id));
    assert!(app.scan.is_file_hovered);

    // 1. FilesHoveredLeft
    app.reduce(Message::WindowFilesHoveredLeft(id));
    assert!(!app.scan.is_file_hovered);

    // 2. FileDropped (and coalescing + deduplication)
    app.reduce(Message::WindowFileHovered(id));
    assert!(app.scan.is_file_hovered);
    let drop1 = app.reduce(Message::WindowFileDropped(
        id,
        PathBuf::from(r"C:\Logs\crash-a.log"),
    ));
    assert!(!app.scan.is_file_hovered);
    assert_eq!(
        drop1,
        vec![Effect::ScheduleDropCoalesceFlush { generation: 1 }]
    );

    let drop2 = app.reduce(Message::WindowFileDropped(
        id,
        PathBuf::from(r"C:\Logs\crash-a.log"),
    ));
    assert_eq!(
        drop2,
        vec![Effect::ScheduleDropCoalesceFlush { generation: 2 }]
    );
    // Stale flush ignored
    assert!(app.reduce(Message::FlushDropAcknowledgement(1)).is_empty());
    // Current flush emits ScheduleQueueNoticeClear with coalesced count
    let flush = app.reduce(Message::FlushDropAcknowledgement(2));
    assert_eq!(
        flush,
        vec![Effect::ScheduleQueueNoticeClear { generation: 1 }]
    );
    assert_eq!(
        app.scan.queue_notice.as_ref().map(|n| n.message.as_str()),
        Some("Added 1 item (1 duplicate skipped)")
    );

    // 3. Unfocused
    app.reduce(Message::WindowFileHovered(id));
    assert!(app.scan.is_file_hovered);
    app.reduce(Message::WindowUnfocused(id));
    assert!(!app.scan.is_file_hovered);

    // 4. Mouse press
    app.reduce(Message::WindowFileHovered(id));
    assert!(app.scan.is_file_hovered);
    app.reduce(Message::WindowMousePressed);
    assert!(!app.scan.is_file_hovered);

    // 5. Workspace switch
    app.reduce(Message::WindowFileHovered(id));
    assert!(app.scan.is_file_hovered);
    app.reduce(Message::NavigateTo(Workspace::Results));
    assert!(!app.scan.is_file_hovered);

    // Drop on non-Scan workspace shows brief non-blocking notice without mutating queue
    let prev_len = app.scan.targeted_queue.len();
    let non_scan_drop = app.reduce(Message::WindowFileDropped(
        id,
        PathBuf::from(r"C:\Logs\crash-b.log"),
    ));
    assert_eq!(app.scan.targeted_queue.len(), prev_len);
    assert_eq!(
        app.shell.shell_notice.as_ref().map(|n| n.message.as_str()),
        Some("Switch to Scan to add targeted inputs.")
    );
    assert!(matches!(
        non_scan_drop.as_slice(),
        [Effect::ScheduleShellNoticeClear { .. }]
    ));

    // 6. Modal open
    app.reduce(Message::NavigateTo(Workspace::Scan));
    app.reduce(Message::WindowFileHovered(id));
    assert!(app.scan.is_file_hovered);
    app.reduce(Message::OpenAbout);
    assert!(!app.scan.is_file_hovered);

    // Drops while modal is open are ignored cleanly
    let modal_drop = app.reduce(Message::WindowFileDropped(
        id,
        PathBuf::from(r"C:\Logs\crash-c.log"),
    ));
    assert!(modal_drop.is_empty());
    assert_eq!(app.scan.targeted_queue.len(), prev_len);
}

#[test]
fn custom_scan_validation_blocks_standard_scan_preserves_text_and_allows_targeted_scan() {
    let (_temp, mut app) = app_with_bootstrapped_settings();

    // Type invalid relative path
    app.reduce(Message::CustomScanFolderChanged(
        "not-absolute/logs".to_string(),
    ));
    assert!(app.scan.custom_scan_error.is_none());

    // Pre-Standard-scan launch validates, sets red inline error, keeps text intact, and blocks launch
    let effects = app.reduce(Message::StartCrashLogScan);
    assert!(effects.is_empty());
    assert_eq!(app.scan.custom_scan_folder, "not-absolute/logs");
    assert!(app.scan.custom_scan_error.is_some());
    assert!(!app.scan.active_scan.is_busy());

    // Typing clears the inline error softly without wiping input
    app.reduce(Message::CustomScanFolderChanged(
        "not-absolute/logs2".to_string(),
    ));
    assert!(app.scan.custom_scan_error.is_none());
    app.reduce(Message::CustomScanFolderSubmitted);
    assert!(app.scan.custom_scan_error.is_some());

    // Targeted scan ignores invalid Custom Scan Folder and launches immediately
    app.scan
        .targeted_queue
        .push(PathBuf::from(r"C:\Logs\crash-1.log"));
    let targeted_effects = app.reduce(Message::StartCrashLogScan);
    assert!(targeted_effects.iter().any(|e| matches!(
        e,
        Effect::RunCrashLogScan {
            intent: CrashLogScanIntent::Targeted(inputs),
            ..
        } if inputs.len() == 1
    )));
    assert_eq!(app.scan.custom_scan_folder, "not-absolute/logs2");
}

#[test]
fn degraded_user_settings_applies_scan_location_edits_session_only_and_skips_startup_intake() {
    let temp = TempDir::new().expect("temp dir");
    std::fs::write(temp.path().join("CLASSIC Settings.yaml"), "bad: [yaml").unwrap();
    let degraded = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), degraded);

    app.reduce(Message::StagingModsFolderChanged(
        r"C:\Games\Mods".to_string(),
    ));
    let effects = app.reduce(Message::StagingModsFolderSubmitted);
    assert!(
        effects.is_empty(),
        "degraded settings must not emit PersistScanLocation"
    );
    assert!(app.scan.staging_mods_session_only);

    // Startup Game Setup Intake is skipped while BlockedUntrusted
    let intake_res = classic_scangame_core::GameSetupIntakeResult {
        status: classic_scangame_core::GameSetupIntakeStatus::ActionRequired,
        game_id: classic_shared_core::GameId::Fallout4,
        paths: Default::default(),
        path_updates: Vec::new(),
        version: Default::default(),
        checks: Vec::new(),
        actions: vec![classic_scangame_core::GameSetupRequiredAction::ChooseGamePath],
        fatal_errors: Vec::new(),
        rendered_report: String::new(),
    };
    app.reduce(Message::StartupGameSetupIntakeFinished(Ok(intake_res)));
    assert!(app.active_modal.is_none());
}

#[test]
fn shutting_down_drains_crash_log_scan_and_game_files_scan_before_exiting() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let id = app.main_window_id().unwrap();

    // Case 1: Active Crash Log Scan Run drains via cancellation -> terminal Completed -> CollectCloseGeometry
    let _ = app.reduce(Message::StartCrashLogScan);
    assert!(app.reduce(Message::WindowCloseRequested(id)).is_empty());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision { .. })
    ));

    let confirm_effects = app.reduce(Message::ConfirmDecisionModal);
    assert!(
        confirm_effects.is_empty(),
        "must wait for active Crash Log Scan Run to finish before exiting"
    );
    assert!(app.shell.shutting_down);
    assert!(
        app.active_cancellation()
            .is_some_and(Cancellation::is_cancelled)
    );

    let terminal = scan_workflow::CrashLogScanTerminal {
        status: classic_scanlog_core::scan_run::contract::CrashLogScanRunStatus::Cancelled,
        total: 1,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 1,
        terminal_percent: 0.0,
        report_paths: Vec::new(),
        lines: Vec::new(),
        is_clean_completed: false,
    };
    let after_drain = app.reduce(Message::CrashLogScanStream(
        scan_workflow::CrashLogScanStreamEvent::Completed(terminal),
    ));
    assert_eq!(after_drain, vec![Effect::CollectCloseGeometry(id)]);
    assert!(app.active_modal.is_none());

    // Case 2: Active Game Files scan waits for spawn_blocking completion before exiting
    let (_temp2, mut app2) = app_with_bootstrapped_settings();
    let id2 = app2.main_window_id().unwrap();
    let _ = app2.reduce(Message::StartGameFilesScan);
    assert!(app2.reduce(Message::WindowCloseRequested(id2)).is_empty());
    assert!(app2.reduce(Message::ConfirmDecisionModal).is_empty());
    assert!(app2.shell.shutting_down);

    let after_game_files = app2.reduce(Message::GameFilesScanFinished(Err(
        "simulated finish".to_string()
    )));
    assert_eq!(after_game_files, vec![Effect::CollectCloseGeometry(id2)]);
}

#[test]
fn results_watcher_pauses_during_active_scans_and_resumes_afterward() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    assert!(!app.results_watcher_paused());

    // Idle watcher notification triggers discovery.
    let effects = app.reduce(Message::ResultsDirectoryChanged);
    assert!(matches!(
        effects.as_slice(),
        [Effect::DiscoverReports { .. }]
    ));

    // Starting a Crash Log Scan Run pauses the watcher and suppresses notifications.
    let _ = app.reduce(Message::StartCrashLogScan);
    assert!(app.results_watcher_paused());
    assert!(app.reduce(Message::ResultsDirectoryChanged).is_empty());

    // Completing the scan resumes the watcher.
    let terminal = scan_workflow::CrashLogScanTerminal {
        status: classic_scanlog_core::scan_run::contract::CrashLogScanRunStatus::NoCrashLogsFound,
        total: 0,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        terminal_percent: 100.0,
        report_paths: Vec::new(),
        lines: Vec::new(),
        is_clean_completed: false,
    };
    let _ = app.reduce(Message::CrashLogScanStream(
        scan_workflow::CrashLogScanStreamEvent::Completed(terminal),
    ));
    assert!(!app.results_watcher_paused());
    assert!(matches!(
        app.reduce(Message::ResultsDirectoryChanged).as_slice(),
        [Effect::DiscoverReports { .. }]
    ));

    // Game Files scan also pauses the watcher until completion.
    let _ = app.reduce(Message::StartGameFilesScan);
    assert!(app.results_watcher_paused());
    let _ = app.reduce(Message::GameFilesScanFinished(Err("done".to_string())));
    assert!(!app.results_watcher_paused());
}

#[test]
fn results_zoom_and_split_width_persist_only_on_close_never_on_tick() {
    let (_temp, mut app) = app_with_bootstrapped_settings();

    // Drag ticks and zoom steps emit zero disk persistence effects.
    assert!(app.reduce(Message::ResultsSplitResized(42)).is_empty());
    assert!(app.reduce(Message::ResultsZoomIn).is_empty());
    assert!(app.reduce(Message::ResultsZoomIn).is_empty());
    assert_eq!(app.results.list_width_percent, 42);
    assert_eq!(app.results.zoom_percent, 120);

    // Close with unchanged window geometry still persists the changed Results UI.iced leaves.
    let initial = app.shell.persisted_main_window;
    let close_effects = app.reduce(Message::CloseGeometryCollected {
        maximized: initial.maximized,
        width: initial.width,
        height: initial.height,
    });
    assert_eq!(
        close_effects,
        vec![Effect::PersistIcedState {
            classic_root: app.classic_root.clone(),
            revision: app.settings.revision().clone(),
            main_window: None,
            papyrus_window: None,
            results_zoom_percent: Some(120),
            results_list_width_percent: Some(42),
        }]
    );
}

#[test]
fn results_shortcuts_respect_workspace_modal_and_numpad_keys() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let window_id = app.main_window_id().unwrap();

    // Shortcuts ignored while on Scan workspace.
    assert!(app.reduce(Message::ShortcutResultsFocusSearch).is_empty());
    assert!(app.reduce(Message::ShortcutResultsRefresh).is_empty());
    app.reduce(Message::ShortcutResultsZoomIn);
    assert_eq!(app.results.zoom_percent, 100);

    // Navigate to Results: shortcuts work.
    app.reduce(Message::NavigateTo(Workspace::Results));
    assert_eq!(
        app.reduce(Message::ShortcutResultsFocusSearch),
        vec![Effect::FocusResultsSearch]
    );
    assert!(matches!(
        app.reduce(Message::ShortcutResultsRefresh).as_slice(),
        [Effect::DiscoverReports { .. }]
    ));
    app.reduce(Message::ShortcutResultsZoomIn);
    assert_eq!(app.results.zoom_percent, 110);
    app.reduce(Message::ShortcutResultsZoomOut);
    assert_eq!(app.results.zoom_percent, 100);
    app.reduce(Message::ShortcutResultsZoomIn);
    app.reduce(Message::ShortcutResultsZoomReset);
    assert_eq!(app.results.zoom_percent, 100);

    // Modal suppresses all Results workspace shortcuts.
    app.reduce(Message::OpenAbout);
    assert!(app.reduce(Message::ShortcutResultsFocusSearch).is_empty());
    assert!(app.reduce(Message::ShortcutResultsRefresh).is_empty());
    app.reduce(Message::ShortcutResultsZoomIn);
    assert_eq!(app.results.zoom_percent, 100);

    // Verify input event translator handles Ctrl+F, F5, and main + numpad zoom keys.
    let key_event = |key: Key, physical_key: Physical, modifiers: keyboard::Modifiers| {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key,
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    };

    assert!(matches!(
        handle_window_and_input_event(
            key_event(
                Key::Character("f".into()),
                Physical::Code(Code::KeyF),
                keyboard::Modifiers::COMMAND
            ),
            event::Status::Ignored,
            window_id,
        ),
        Some(Message::ShortcutResultsFocusSearch)
    ));
    assert!(matches!(
        handle_window_and_input_event(
            key_event(
                Key::Named(Named::F5),
                Physical::Code(Code::F5),
                keyboard::Modifiers::empty()
            ),
            event::Status::Ignored,
            window_id,
        ),
        Some(Message::ShortcutResultsRefresh)
    ));
    assert!(matches!(
        handle_window_and_input_event(
            key_event(
                Key::Character("+".into()),
                Physical::Code(Code::NumpadAdd),
                keyboard::Modifiers::COMMAND
            ),
            event::Status::Ignored,
            window_id,
        ),
        Some(Message::ShortcutResultsZoomIn)
    ));
    assert!(matches!(
        handle_window_and_input_event(
            key_event(
                Key::Character("-".into()),
                Physical::Code(Code::NumpadSubtract),
                keyboard::Modifiers::COMMAND
            ),
            event::Status::Ignored,
            window_id,
        ),
        Some(Message::ShortcutResultsZoomOut)
    ));
    assert!(matches!(
        handle_window_and_input_event(
            key_event(
                Key::Character("0".into()),
                Physical::Code(Code::Numpad0),
                keyboard::Modifiers::COMMAND
            ),
            event::Status::Ignored,
            window_id,
        ),
        Some(Message::ShortcutResultsZoomReset)
    ));
}

#[test]
fn results_link_clicks_filter_schemes_and_surface_parent_fallback_notice() {
    let (_temp, mut app) = app_with_bootstrapped_settings();

    // Valid https: opens external URL.
    assert_eq!(
        app.reduce(Message::ResultsLinkClicked(
            "https://www.nexusmods.com/fallout4".to_string()
        )),
        vec![Effect::OpenExternalUrl(
            "https://www.nexusmods.com/fallout4".to_string()
        )]
    );

    // Valid file: dispatches OpenFileLink.
    let file_effects = app.reduce(Message::ResultsLinkClicked(
        "file:///C:/Logs/crash.log".to_string(),
    ));
    assert!(matches!(file_effects.as_slice(), [Effect::OpenFileLink(_)]));

    // Rejected scheme never opens anything and sets inline warning notice.
    let bad_effects = app.reduce(Message::ResultsLinkClicked(
        "javascript:alert(1)".to_string(),
    ));
    assert!(matches!(
        bad_effects.as_slice(),
        [Effect::ScheduleResultsNoticeClear { .. }]
    ));
    assert!(app.results.notice.as_ref().is_some_and(|n| n.is_warning));

    // Missing file: target parent-folder fallback surfaces inline notice.
    let fallback_effects = app.reduce(Message::ResultsFileLinkOpened(Ok(
        results_workflow::FileOpenOutcome::OpenedParentFallback {
            missing_target: PathBuf::from(r"C:\Logs\deleted.log"),
            opened_parent: PathBuf::from(r"C:\Logs"),
        },
    )));
    assert!(matches!(
        fallback_effects.as_slice(),
        [Effect::ScheduleResultsNoticeClear { .. }]
    ));
    assert!(
        app.results
            .notice
            .as_ref()
            .is_some_and(|n| n.message.contains("opened parent folder"))
    );
}

#[test]
fn open_results_from_summary_selects_newly_discovered_report_even_when_older_new_report_exists() {
    let (temp, mut app) = app_with_bootstrapped_settings();
    let dir = temp.path().join("Crash Logs");
    std::fs::create_dir_all(&dir).unwrap();

    let older_new = classic_scanlog_core::report_discovery::DiscoveredReport {
        filename: "crash-2026-01-01-10-00-00-AUTOSCAN.md".to_string(),
        path: dir.join("crash-2026-01-01-10-00-00-AUTOSCAN.md"),
        timestamp: classic_scanlog_core::report_discovery::parse_report_filename_timestamp(
            "crash-2026-01-01-10-00-00-AUTOSCAN.md",
        ),
        size_bytes: 120,
        modified: Some(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(100)),
    };
    let latest_new = classic_scanlog_core::report_discovery::DiscoveredReport {
        filename: "crash-2026-01-02-12-00-00-AUTOSCAN.md".to_string(),
        path: dir.join("crash-2026-01-02-12-00-00-AUTOSCAN.md"),
        timestamp: classic_scanlog_core::report_discovery::parse_report_filename_timestamp(
            "crash-2026-01-02-12-00-00-AUTOSCAN.md",
        ),
        size_bytes: 240,
        modified: Some(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(200)),
    };

    // Seed empty dir, then add older_new while on Scan so an older unread NEW report exists.
    app.reduce(Message::ResultsDiscovered {
        generation: 1,
        scanned_dirs: vec![dir.clone()],
        reports: Vec::new(),
    });
    app.reduce(Message::ResultsDiscovered {
        generation: 2,
        scanned_dirs: vec![dir.clone()],
        reports: vec![older_new.clone()],
    });
    assert_eq!(app.shell.session_new_reports_count, 1);

    // Latest scan produces latest_new, but its discovery has not returned yet when user clicks Open Results.
    app.results
        .record_session_generated_reports(std::slice::from_ref(&latest_new.path));
    app.scan.latest_report_paths = vec![latest_new.path.clone()];
    app.shell.session_new_reports_count = app.results.unread_count();
    assert_eq!(app.shell.session_new_reports_count, 2);

    let open_effects = app.reduce(Message::OpenResultsFromSummary);
    assert_eq!(app.shell.active_workspace, Workspace::Results);
    let disc_gen = open_effects
        .iter()
        .find_map(|e| match e {
            Effect::DiscoverReports { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("OpenResultsFromSummary should dispatch DiscoverReports");
    assert_ne!(
        app.results.selected_path.as_ref(),
        Some(&older_new.path),
        "must not prematurely select older unread report before latest discovery returns"
    );

    // When discovery arrives with newest-first [latest_new, older_new], latest_new is selected & marked read.
    let load_effects = app.reduce(Message::ResultsDiscovered {
        generation: disc_gen,
        scanned_dirs: vec![dir],
        reports: vec![latest_new.clone(), older_new.clone()],
    });
    assert_eq!(app.results.selected_path.as_ref(), Some(&latest_new.path));
    assert!(!app.results.is_report_new(&latest_new.path));
    assert!(app.results.is_report_new(&older_new.path));
    assert_eq!(app.shell.session_new_reports_count, 1);
    assert!(load_effects.iter().any(|e| matches!(
        e,
        Effect::LoadReport { path, .. } if path == &latest_new.path
    )));
}

#[test]
fn dirty_settings_guard_handles_stay_escape_discard_and_save_and_leave() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let window_id = app.main_window_id().unwrap();

    // Navigate to Settings and modify a behavioral toggle.
    app.reduce(Message::NavigateTo(Workspace::Settings));
    assert!(!app.shell.settings_dirty);
    app.reduce(Message::SettingsFcxModeToggled(true));
    assert!(app.shell.settings_dirty);
    assert!(app.settings_state.is_dirty());

    // Attempting to navigate away opens the DirtySettingsGuard Decision modal.
    let nav_effects = app.reduce(Message::NavigateTo(Workspace::Scan));
    assert!(nav_effects.is_empty());
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::DirtySettingsGuard {
            target: PendingSettingsLeave::Navigate(Workspace::Scan)
        })
    );

    // Backdrop click does NOT dismiss Decision-tier DirtySettingsGuard.
    app.reduce(Message::ModalBackdropClicked);
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::DirtySettingsGuard { .. })
    ));

    // Escape maps strictly to Stay: closes modal, stays on Settings, preserves dirty edits.
    app.reduce(Message::ModalEscapePressed);
    assert!(app.active_modal.is_none());
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert!(app.settings_state.draft.fcx_mode);
    assert!(app.shell.settings_dirty);

    // Re-trigger via WindowCloseRequested -> Save & Leave emits CommitSettings and closes on Committed.
    assert!(
        app.reduce(Message::WindowCloseRequested(window_id))
            .is_empty()
    );
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::DirtySettingsGuard {
            target: PendingSettingsLeave::CloseWindow(window_id)
        })
    );
    let save_effects = app.reduce(Message::DirtyGuardSaveAndLeave);
    assert!(app.active_modal.is_none());
    assert!(app.settings_state.saving);
    let (classic_root, base_settings, update) = save_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::CommitSettings {
                classic_root,
                base_settings,
                update,
            } => Some((classic_root, base_settings, update)),
            _ => None,
        })
        .expect("Save & Leave must dispatch Effect::CommitSettings");

    let outcome =
        settings_workflow::commit_settings_blocking(&classic_root, &base_settings, *update);
    let after_save = app.reduce(Message::SettingsSaved(outcome));
    assert!(!app.shell.settings_dirty);
    assert!(app.settings.crash_log_scan_settings().fcx_mode());
    assert_eq!(after_save, vec![Effect::CollectCloseGeometry(window_id)]);

    // Discard path: make dirty again, navigate away, click Discard -> reverts edits and navigates.
    app.shell.shutting_down = false;
    app.reduce(Message::SettingsSimplifyLogsToggled(true));
    assert!(app.shell.settings_dirty);
    app.reduce(Message::NavigateTo(Workspace::Results));
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::DirtySettingsGuard {
            target: PendingSettingsLeave::Navigate(Workspace::Results)
        })
    ));
    let _ = app.reduce(Message::DirtyGuardDiscard);
    assert!(app.active_modal.is_none());
    assert!(!app.shell.settings_dirty);
    assert!(!app.settings_state.draft.simplify_logs);
    assert_eq!(app.shell.active_workspace, Workspace::Results);
}

#[test]
fn settings_conflict_stops_leave_shows_revisions_and_reloads_latest() {
    let (temp, mut app) = app_with_bootstrapped_settings();
    app.reduce(Message::NavigateTo(Workspace::Settings));
    app.reduce(Message::SettingsSimplifyLogsToggled(true));

    // Concurrent external edit on disk before Save.
    let external = UserSettings::open(temp.path());
    let classic_user_settings_core::UserSettingsUpdatePreview::Accepted(accepted) =
        external.preview_update(UserSettingsUpdate::new().with_fcx_mode(true))
    else {
        panic!("expected accepted external preview");
    };
    accepted.commit(temp.path()).expect("external commit");

    // Attempt Save & Leave via DirtySettingsGuard.
    app.reduce(Message::NavigateTo(Workspace::Scan));
    let save_effects = app.reduce(Message::DirtyGuardSaveAndLeave);
    let (classic_root, base_settings, update) = save_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::CommitSettings {
                classic_root,
                base_settings,
                update,
            } => Some((classic_root, base_settings, update)),
            _ => None,
        })
        .expect("CommitSettings effect");

    let outcome =
        settings_workflow::commit_settings_blocking(&classic_root, &base_settings, *update);
    let after = app.reduce(Message::SettingsSaved(outcome));
    assert!(
        after.is_empty(),
        "Conflict must stay on Settings without navigating"
    );
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert!(app.settings_state.conflict.is_some());
    assert!(app.settings_state.draft.simplify_logs);

    // Reload Latest Settings emits ReloadSettings and replaces state cleanly.
    let reload_effects = app.reduce(Message::SettingsReloadLatest);
    assert_eq!(
        reload_effects,
        vec![Effect::ReloadSettings {
            classic_root: temp.path().to_path_buf()
        }]
    );
    let latest = UserSettings::open(temp.path());
    app.reduce(Message::SettingsReloaded(Ok(latest)));
    assert!(app.settings_state.conflict.is_none());
    assert!(!app.shell.settings_dirty);
    assert!(app.settings_state.draft.fcx_mode);
    assert!(!app.settings_state.draft.simplify_logs);
}

#[test]
fn settings_save_from_defensive_missing_fallback_enables_close_time_iced_persistence() {
    let temp = TempDir::new().expect("temp dir");
    let missing = UserSettings::open(temp.path());
    assert_eq!(
        missing.classification(),
        classic_user_settings_core::DocumentClassification::Missing
    );

    let mut app = App::new_for_testing(temp.path().to_path_buf(), missing);
    app.reduce(Message::NavigateTo(Workspace::Settings));
    app.reduce(Message::SettingsFcxModeToggled(true));

    let save_effects = app.reduce(Message::SettingsSave);
    let (classic_root, base_settings, update) = save_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::CommitSettings {
                classic_root,
                base_settings,
                update,
            } => Some((classic_root, base_settings, update)),
            _ => None,
        })
        .expect("CommitSettings effect");

    let outcome =
        settings_workflow::commit_settings_blocking(&classic_root, &base_settings, *update);
    app.reduce(Message::SettingsSaved(outcome));
    assert!(crate::state::shell::is_iced_state_persist_eligible(
        &app.settings
    ));

    // Subsequent window close with resized geometry now emits PersistIcedState!
    let close_effects = app.reduce(Message::CloseGeometryCollected {
        maximized: false,
        width: 1280,
        height: 820,
    });
    assert!(close_effects.iter().any(|e| matches!(
        e,
        Effect::PersistIcedState {
            main_window: Some(MainWindowGeometry {
                maximized: false,
                width: 1280,
                height: 820
            }),
            ..
        }
    )));
}

#[test]
fn yaml_data_update_locks_navigation_close_and_scans_and_blocks_apply_during_scan() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let window_id = app.main_window_id().unwrap();
    app.reduce(Message::NavigateTo(Workspace::Settings));

    // Start YAML Check -> locks navigation, WindowCloseRequested, and scan starts.
    let check_effects = app.reduce(Message::YamlDataCheck);
    assert!(app.shell.yaml_update_in_flight);
    assert!(matches!(
        check_effects.as_slice(),
        [Effect::CheckYamlDataUpdates { enabled: true, .. }]
    ));

    assert!(app.reduce(Message::NavigateTo(Workspace::Scan)).is_empty());
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert!(app.settings_state.yaml_updates.lock_notice.is_some());

    assert!(
        app.reduce(Message::WindowCloseRequested(window_id))
            .is_empty()
    );
    assert!(!app.shell.shutting_down);
    assert!(app.active_modal.is_none());

    assert!(app.reduce(Message::StartCrashLogScan).is_empty());
    assert!(app.reduce(Message::StartGameFilesScan).is_empty());

    // Finish Check with compatible files -> unlocks navigation & enables Apply.
    let approved = classic_update_core::ApprovedUpdate {
        release_tag: "yaml-data-v2026.12.12".to_string(),
        file_names: vec!["CLASSIC Main.yaml".to_string()],
        file_sha256: vec!["d".repeat(64)],
    };
    app.reduce(Message::YamlDataChecked(
        updates_workflow::YamlCheckOutcome {
            display: classic_update_core::YamlCheckDisplayContent {
                severity: classic_update_core::UpdateDisplaySeverity::Notice,
                headline: "1 compatible YAML Data file available in release yaml-data-v2026.12.12."
                    .to_string(),
                detail_lines: Vec::new(),
                release_tag: Some("yaml-data-v2026.12.12".to_string()),
                published_at: Some("2026-12-12T00:00:00Z".to_string()),
                compatible_files: vec![classic_update_core::YamlCompatibleFileSummary {
                    name: "CLASSIC Main.yaml".to_string(),
                    schema_version: "1.0".to_string(),
                    size_bytes: 1024,
                    summary: "CLASSIC Main.yaml (schema 1.0, 1024 bytes)".to_string(),
                }],
                incompatible_files: Vec::new(),
                upgrade_notice: None,
                can_apply: true,
            },
            approved: Some(approved.clone()),
        },
    ));
    assert!(!app.shell.yaml_update_in_flight);

    // While a scan is active, Apply and Rollback are blocked!
    app.shell.is_scanning = true;
    app.reduce(Message::YamlDataRequestApply);
    assert!(app.active_modal.is_none());
    assert!(app.settings_state.yaml_updates.lock_notice.is_some());

    app.reduce(Message::YamlDataRequestRollback);
    assert!(app.active_modal.is_none());
    app.shell.is_scanning = false;

    // When idle, Apply opens a Decision confirmation modal naming release_tag & file count.
    app.reduce(Message::YamlDataRequestApply);
    let Some(ActiveModal::Decision {
        kind: DecisionKind::ApplyYamlDataUpdates {
            approved: modal_approved,
        },
        body,
        ..
    }) = &app.active_modal
    else {
        panic!("expected ApplyYamlDataUpdates Decision modal");
    };
    assert_eq!(modal_approved, &approved);
    assert!(body.contains("yaml-data-v2026.12.12"));
    assert!(body.contains("rollback"));

    // Confirming Apply locks navigation and emits ApplyYamlDataUpdates.
    let apply_effects = app.reduce(Message::ConfirmDecisionModal);
    assert!(app.shell.yaml_update_in_flight);
    assert!(matches!(
        apply_effects.as_slice(),
        [Effect::ApplyYamlDataUpdates { .. }]
    ));

    // Completing Apply clears the lock AND clears approved_update (one Check per Apply).
    app.reduce(Message::YamlDataApplied(
        classic_update_core::YamlApplyDisplayContent {
            severity: classic_update_core::UpdateDisplaySeverity::Success,
            headline: "Installed 1 YAML Data file. Previous copies are retained for rollback."
                .to_string(),
            detail_lines: Vec::new(),
            installed_lines: vec![
                "CLASSIC Main.yaml (schema 1.0, previous copy retained)".to_string(),
            ],
            failed_lines: Vec::new(),
            installed_count: 1,
            failed_count: 0,
            requires_recheck: false,
        },
    ));
    assert!(!app.shell.yaml_update_in_flight);
    assert!(app.settings_state.yaml_updates.approved_update.is_none());
}

#[test]
fn app_update_notifications_manual_trigger_and_banner_dismissal() {
    let (_temp, mut app) = app_with_bootstrapped_settings();

    // Top strip Check Updates dispatches manual App Update check (never switches workspace).
    let effects = app.reduce(Message::TopStripCheckUpdatesClicked);
    assert_eq!(app.shell.active_workspace, Workspace::Scan);
    let request_id = match effects.as_slice() {
        [
            Effect::CheckAppUpdates {
                request_id,
                is_manual: true,
            },
        ] => *request_id,
        other => panic!("expected CheckAppUpdates manual effect, got {other:?}"),
    };

    let update_available =
        classic_update_core::describe_app_notification(&classic_update_core::NotificationStatus {
            classification: classic_update_core::Classification::UpdateAvailable,
            latest_version: "9.4.0".to_string(),
            published_at: "2026-12-12T00:00:00Z".to_string(),
            min_supported_version: None,
            display: None,
            parse_error: None,
        });
    app.reduce(Message::AppUpdatesChecked {
        request_id,
        is_manual: true,
        display: update_available,
    });
    assert!(matches!(
        app.settings_state.app_updates.active_banner(),
        Some((_, true))
    ));

    // Dismissing hides UpdateAvailable for the session.
    app.reduce(Message::DismissAppUpdateBanner);
    assert!(app.settings_state.app_updates.active_banner().is_none());
}

#[test]
fn backups_confirmation_modals_mutual_exclusion_missing_game_root_and_open_folder() {
    let (temp, mut app) = app_with_bootstrapped_settings();

    // 1. Missing game_root: entering Backups emits no refresh, card actions are ignored, and
    //    Open CLASSIC Backups opens BackupsFolderUnavailable modal routing to Settings -> Paths.
    assert!(
        app.reduce(Message::NavigateTo(Workspace::Backups))
            .is_empty()
    );
    assert!(
        app.reduce(Message::BackupsRequestCreate(BackupType::XSE))
            .is_empty()
    );
    assert!(app.reduce(Message::BackupsOpenFolder).is_empty());
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::BackupsFolderUnavailable)
    );

    let _ = app.reduce(Message::OpenSettingsPaths);
    assert!(app.active_modal.is_none());
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert_eq!(app.settings_state.active_section, SettingsSection::Paths);

    // Existing installation fallback `<Installation Root>/CLASSIC Backup` resolves when game_root is unset.
    let install_backup = temp.path().join("CLASSIC Backup");
    std::fs::create_dir_all(&install_backup).unwrap();
    let fallback_effects = app.reduce(Message::BackupsOpenFolder);
    assert_eq!(
        fallback_effects,
        vec![Effect::OpenBackupsDir(OpenBackupsDir::InstallationBackups(
            install_backup
        ))]
    );

    // 2. Configure valid game_root: entering Backups queries all 4 targets via get_backup_info.
    let game_dir = temp.path().join("Fallout4");
    std::fs::create_dir_all(&game_dir).unwrap();
    let classic_user_settings_core::UserSettingsUpdatePreview::Accepted(accepted) =
        app.settings.preview_update(
            UserSettingsUpdate::new().with_game_root(Some(game_dir.display().to_string())),
        )
    else {
        panic!("expected accepted game_root update");
    };
    accepted.commit(temp.path()).unwrap();
    app.settings = UserSettings::open(temp.path());

    let enter_effects = app.reduce(Message::NavigateTo(Workspace::Backups));
    assert!(matches!(
        enter_effects.as_slice(),
        [Effect::RefreshBackupStatuses { game_root, .. }] if game_root == &game_dir
    ));

    // Open CLASSIC Backups now resolves to `<game_root>/CLASSIC_Backups` (on-demand creation).
    let open_effects = app.reduce(Message::BackupsOpenFolder);
    assert_eq!(
        open_effects,
        vec![Effect::OpenBackupsDir(OpenBackupsDir::GameBackups(
            game_dir.join("CLASSIC_Backups")
        ))]
    );

    // 3. First-time Backup runs directly without a confirmation modal.
    let create_effects = app.reduce(Message::BackupsRequestCreate(BackupType::XSE));
    assert_eq!(
        create_effects,
        vec![Effect::RunBackupOperation {
            game_root: game_dir.clone(),
            backup_type: BackupType::XSE,
            kind: BackupOperationKind::Create,
        }]
    );
    assert!(app.active_modal.is_none());
    assert!(app.backups.is_busy());

    // Mutual exclusion: second backup action and Game Files scan are blocked while busy.
    assert!(
        app.reduce(Message::BackupsRequestCreate(BackupType::ReShade))
            .is_empty()
    );
    assert!(app.reduce(Message::StartGameFilesScan).is_empty());

    // Finish Create with XSE snapshot existing.
    let mut snapshots = app.backups.targets.clone();
    snapshots[0].exists = true;
    snapshots[0].file_count = 2;
    snapshots[0].last_snapshot = Some("2026-12-12 18:00:00".to_string());
    app.reduce(Message::BackupsOperationFinished(
        backups_workflow::BackupOperationOutcome {
            backup_type: BackupType::XSE,
            kind: BackupOperationKind::Create,
            result: Ok("Script Extender (XSE) backup created (2 files).".to_string()),
            refreshed_snapshots: snapshots,
        },
    ));
    assert!(!app.backups.is_busy());
    assert!(app.backups.exists(BackupType::XSE));

    // 4. Existing snapshot -> Backup requires Overwrite Decision modal (no backdrop dismiss, Escape cancels).
    assert!(
        app.reduce(Message::BackupsRequestCreate(BackupType::XSE))
            .is_empty()
    );
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::OverwriteBackup {
                backup_type: BackupType::XSE
            },
            ..
        })
    ));
    app.reduce(Message::ModalBackdropClicked);
    assert!(app.active_modal.is_some());
    app.reduce(Message::ModalEscapePressed);
    assert!(app.active_modal.is_none());

    // 5. Restore & Remove require Decision confirmation modals; confirming dispatches the operation.
    assert!(
        app.reduce(Message::BackupsRequestRestore(BackupType::XSE))
            .is_empty()
    );
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::RestoreBackup {
                backup_type: BackupType::XSE
            },
            ..
        })
    ));
    let restore_effects = app.reduce(Message::ConfirmDecisionModal);
    assert_eq!(
        restore_effects,
        vec![Effect::RunBackupOperation {
            game_root: game_dir.clone(),
            backup_type: BackupType::XSE,
            kind: BackupOperationKind::Restore,
        }]
    );
    app.backups.active_operation = None;

    assert!(
        app.reduce(Message::BackupsRequestRemove(BackupType::XSE))
            .is_empty()
    );
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::RemoveBackup {
                backup_type: BackupType::XSE
            },
            ..
        })
    ));
    let remove_effects = app.reduce(Message::ConfirmDecisionModal);
    assert_eq!(
        remove_effects,
        vec![Effect::RunBackupOperation {
            game_root: game_dir,
            backup_type: BackupType::XSE,
            kind: BackupOperationKind::Remove,
        }]
    );
    app.backups.active_operation = None;

    // 6. Backup actions are disabled while a Game Files scan is running.
    app.scan.active_scan = ActiveScanKind::GameFilesRunning;
    assert!(
        app.reduce(Message::BackupsRequestRemove(BackupType::XSE))
            .is_empty()
    );
    assert!(app.active_modal.is_none());
}

#[test]
fn papyrus_window_open_focus_waiting_rotation_settings_focus_and_close_persistence() {
    let (temp, mut app) = app_with_bootstrapped_settings();
    let main_id = app.main_window_id().unwrap();

    // 1. Opening Papyrus Monitor when documents_root is unset starts in NotConfigured state.
    let open_effects = app.reduce(Message::TopStripPapyrusClicked);
    assert_eq!(
        open_effects,
        vec![Effect::OpenPapyrusWindow {
            width: crate::state::papyrus::DEFAULT_PAPYRUS_WINDOW_WIDTH,
            height: crate::state::papyrus::DEFAULT_PAPYRUS_WINDOW_HEIGHT,
        }]
    );
    assert!(app.shell.papyrus_active);
    assert_eq!(
        app.papyrus.status,
        crate::state::papyrus::PapyrusMonitorStatus::NotConfigured
    );
    // Duplicate click while opening is a no-op (never spawns a second window).
    assert!(app.reduce(Message::TopStripPapyrusClicked).is_empty());

    let papyrus_id = window::Id::unique();
    app.reduce(Message::PapyrusWindowOpened(papyrus_id));
    assert_eq!(app.papyrus_window_id(), Some(papyrus_id));
    assert_eq!(app.title(papyrus_id), "CLASSIC — Papyrus Monitor");

    // Clicking the pill while already open focuses the detached Papyrus window.
    assert_eq!(
        app.reduce(Message::TopStripPapyrusClicked),
        vec![Effect::FocusPapyrusWindow(papyrus_id)]
    );

    // Clicking Open Settings -> Paths from Papyrus focuses the main window on Settings -> Paths.
    let jump_effects = app.reduce(Message::PapyrusOpenSettingsPaths);
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert_eq!(app.settings_state.active_section, SettingsSection::Paths);
    assert_eq!(jump_effects, vec![Effect::FocusMainWindow(main_id)]);

    // 2. Resizing Papyrus window + closing it persists UI.iced.papyrus_window and closes the window.
    app.reduce(Message::WindowResized(papyrus_id, Size::new(500.0, 410.0)));
    let close_papyrus = app.reduce(Message::WindowCloseRequested(papyrus_id));
    assert!(!app.shell.papyrus_active);
    assert!(!app.papyrus.active);
    assert_eq!(
        close_papyrus,
        vec![Effect::CollectPapyrusCloseGeometry(papyrus_id)]
    );

    let collected = app.reduce(Message::PapyrusCloseGeometryCollected {
        window_id: papyrus_id,
        width: 500,
        height: 410,
    });
    assert!(app.papyrus_window_id().is_none());
    assert_eq!(
        collected,
        vec![
            Effect::CloseWindow(papyrus_id),
            Effect::PersistPapyrusWindowSize {
                classic_root: temp.path().to_path_buf(),
                revision: app.settings.revision().clone(),
                size: PapyrusWindowSize {
                    width: 500,
                    height: 410,
                },
            }
        ]
    );
    app.reduce(Message::PapyrusWindowSizePersisted {
        size: PapyrusWindowSize {
            width: 500,
            height: 410,
        },
        result: Ok(None),
    });

    // 3. Re-opening and closing the main window while Papyrus is open & resized stops Papyrus and
    //    persists BOTH main_window and papyrus_window together.
    let reopen = app.reduce(Message::TopStripPapyrusClicked);
    assert_eq!(
        reopen,
        vec![Effect::OpenPapyrusWindow {
            width: 500,
            height: 410,
        }]
    );
    let papyrus_id2 = window::Id::unique();
    app.reduce(Message::PapyrusWindowOpened(papyrus_id2));

    let main_close = app.reduce(Message::WindowCloseRequested(main_id));
    assert!(app.shell.shutting_down);
    assert!(!app.papyrus.active);
    assert!(!app.shell.papyrus_active);
    assert_eq!(
        main_close,
        vec![Effect::CollectAllCloseGeometry {
            main_id,
            papyrus_id: papyrus_id2,
        }]
    );

    let persist_both = app.reduce(Message::CloseAllGeometryCollected {
        maximized: false,
        width: 1240,
        height: 800,
        papyrus_width: 540,
        papyrus_height: 430,
    });
    assert_eq!(
        persist_both,
        vec![Effect::PersistIcedState {
            classic_root: temp.path().to_path_buf(),
            revision: app.settings.revision().clone(),
            main_window: Some(MainWindowGeometry {
                maximized: false,
                width: 1240,
                height: 800,
            }),
            papyrus_window: Some(PapyrusWindowSize {
                width: 540,
                height: 430,
            }),
            results_zoom_percent: None,
            results_list_width_percent: None,
        }]
    );
}
