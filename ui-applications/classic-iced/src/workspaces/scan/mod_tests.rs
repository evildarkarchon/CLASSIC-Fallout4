use classic_scangame_core::{
    GameSetupDisplaySeverity, GameSetupIntakeStatus, GameSetupScanDisplayContent,
};
use classic_scanlog_core::scan_run::contract::CrashLogScanRunStatus;
use classic_user_settings_core::{UserSettings, UserSettingsUpdate, prepare_interactive_startup};
use tempfile::TempDir;

use super::*;

fn setup_workspace() -> (TempDir, UserSettings, ScanWorkspace) {
    let temp = TempDir::new().expect("temp dir should be created");
    let settings = prepare_interactive_startup(temp.path()).settings;
    let ws = ScanWorkspace::from_settings(&settings);
    (temp, settings, ws)
}

fn ctx<'a>(
    root: &'a Path,
    settings: &'a UserSettings,
    yaml_update_in_flight: bool,
    backups_busy: bool,
    shutting_down: bool,
) -> ScanContext<'a> {
    ScanContext {
        classic_root: root,
        settings,
        yaml_update_in_flight,
        backups_busy,
        shutting_down,
    }
}

#[test]
fn mutual_exclusion_prevents_concurrent_scans_and_blocks_during_yaml_and_backup_locks() {
    let (temp, settings, mut ws) = setup_workspace();
    let idle = ctx(temp.path(), &settings, false, false, false);

    // Start Crash Log scan (Standard)
    let out = ws.reduce(Message::StartCrashLogScan, idle);
    assert!(
        out.effects
            .iter()
            .any(|e| matches!(e, Effect::RunCrashLogScan { .. }))
    );
    assert!(ws.is_busy());
    assert!(matches!(
        ws.active_scan_kind(),
        ActiveScanKind::CrashLogRunning { cancelling: false }
    ));

    // Concurrent Crash Log or Game Files launch is rejected while busy
    assert_eq!(
        ws.reduce(Message::StartCrashLogScan, idle),
        Outcome::empty()
    );
    assert_eq!(
        ws.reduce(Message::StartGameFilesScan, idle),
        Outcome::empty()
    );

    // Cooperative Cancel sets Cancellation synchronously and transitions to cancelling
    let cancel_out = ws.reduce(Message::CancelActiveScan, idle);
    assert!(cancel_out.effects.is_empty());
    assert!(cancel_out.signals.contains(&ShellSignal::SetBottomStatus(
        "Cancelling scan…".to_string()
    )));
    assert!(
        ws.active_cancellation()
            .is_some_and(Cancellation::is_cancelled)
    );
    assert!(matches!(
        ws.active_scan_kind(),
        ActiveScanKind::CrashLogRunning { cancelling: true }
    ));

    // Complete scan cleanly to return to Idle
    let terminal = CrashLogScanTerminal {
        status: CrashLogScanRunStatus::Cancelled,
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
    let _ = ws.reduce(
        Message::CrashLogScanStream(CrashLogScanStreamEvent::Completed(terminal)),
        idle,
    );
    assert!(!ws.is_busy());

    // YAML update lock blocks both scan types and emits RecordYamlLockNotice
    let yaml_locked = ctx(temp.path(), &settings, true, false, false);
    let out_cl = ws.reduce(Message::StartCrashLogScan, yaml_locked);
    assert!(out_cl.effects.is_empty());
    assert!(
        out_cl
            .signals
            .iter()
            .any(|s| matches!(s, ShellSignal::RecordYamlLockNotice(_)))
    );

    let out_gf = ws.reduce(Message::StartGameFilesScan, yaml_locked);
    assert!(out_gf.effects.is_empty());
    assert!(
        out_gf
            .signals
            .iter()
            .any(|s| matches!(s, ShellSignal::RecordYamlLockNotice(_)))
    );

    // Backup busy blocks Game Files scan and sets status text
    let backups_locked = ctx(temp.path(), &settings, false, true, false);
    let out_bk = ws.reduce(Message::StartGameFilesScan, backups_locked);
    assert!(out_bk.effects.is_empty());
    assert!(
        out_bk
            .signals
            .iter()
            .any(|s| matches!(s, ShellSignal::SetBottomStatus(msg) if msg.contains("backup")))
    );
}

#[test]
fn custom_scan_validation_blocks_standard_scan_preserves_text_and_allows_targeted_scan() {
    let (temp, settings, mut ws) = setup_workspace();
    let idle = ctx(temp.path(), &settings, false, false, false);

    ws.reduce(
        Message::CustomScanFolderChanged("not-absolute/logs".to_string()),
        idle,
    );
    assert!(ws.state.custom_scan_error.is_none());

    // Standard scan validates, records inline error, preserves text, and blocks launch
    let blocked = ws.reduce(Message::StartCrashLogScan, idle);
    assert_eq!(blocked, Outcome::empty());
    assert_eq!(ws.custom_scan_folder(), "not-absolute/logs");
    assert!(ws.state.custom_scan_error.is_some());
    assert!(!ws.is_busy());

    // Typing clears error softly without wiping text
    ws.reduce(
        Message::CustomScanFolderChanged("not-absolute/logs2".to_string()),
        idle,
    );
    assert!(ws.state.custom_scan_error.is_none());
    ws.reduce(Message::CustomScanFolderSubmitted, idle);
    assert!(ws.state.custom_scan_error.is_some());

    // Targeted scan ignores invalid Custom Scan Folder and launches immediately
    let _ = ws.reduce(
        Message::TargetedFilesPicked(vec![PathBuf::from(r"C:\Logs\crash-1.log")]),
        idle,
    );
    let targeted = ws.reduce(Message::StartCrashLogScan, idle);
    assert!(targeted.effects.iter().any(|e| matches!(
        e,
        Effect::RunCrashLogScan {
            intent: CrashLogScanIntent::Targeted(inputs),
            ..
        } if inputs.len() == 1
    )));
    assert_eq!(ws.custom_scan_folder(), "not-absolute/logs2");
}

#[test]
fn hover_drop_coalescing_and_queue_notice_timers() {
    let (temp, settings, mut ws) = setup_workspace();
    let idle = ctx(temp.path(), &settings, false, false, false);

    ws.reduce(Message::FileHovered, idle);
    assert!(ws.state.is_file_hovered);

    ws.reduce(Message::ClearHover, idle);
    assert!(!ws.state.is_file_hovered);

    ws.reduce(Message::FileHovered, idle);
    let drop1 = ws.reduce(
        Message::FileDropped(PathBuf::from(r"C:\Logs\crash-a.log")),
        idle,
    );
    assert!(!ws.state.is_file_hovered);
    assert_eq!(
        drop1.effects,
        vec![Effect::ScheduleDropCoalesceFlush { generation: 1 }]
    );

    let drop2 = ws.reduce(
        Message::FileDropped(PathBuf::from(r"C:\Logs\crash-a.log")),
        idle,
    );
    assert_eq!(
        drop2.effects,
        vec![Effect::ScheduleDropCoalesceFlush { generation: 2 }]
    );

    // Stale generation flush is ignored
    assert_eq!(
        ws.reduce(Message::FlushDropAcknowledgement(1), idle),
        Outcome::empty()
    );

    // Current generation flushes coalesced acknowledgement and schedules auto-clear
    let flush = ws.reduce(Message::FlushDropAcknowledgement(2), idle);
    assert_eq!(
        flush.effects,
        vec![Effect::ScheduleQueueNoticeClear { generation: 1 }]
    );
    assert_eq!(
        ws.state.queue_notice.as_ref().map(|n| n.message.as_str()),
        Some("Added 1 item (1 duplicate skipped)")
    );

    // Stale notice clear does nothing; current generation clears notice
    ws.reduce(Message::ClearQueueNotice(99), idle);
    assert!(ws.state.queue_notice.is_some());
    ws.reduce(Message::ClearQueueNotice(1), idle);
    assert!(ws.state.queue_notice.is_none());
}

#[test]
fn scan_locations_persist_when_eligible_and_mark_session_only_when_degraded() {
    let (temp, settings, mut ws) = setup_workspace();
    let idle = ctx(temp.path(), &settings, false, false, false);

    // Eligible settings emit PersistScanLocation
    ws.reduce(
        Message::StagingModsFolderChanged(r"C:\Games\Mods".to_string()),
        idle,
    );
    let out = ws.reduce(Message::StagingModsFolderSubmitted, idle);
    assert!(matches!(
        out.effects.as_slice(),
        [Effect::PersistScanLocation {
            field: ScanLocationField::StagingModsFolder,
            value: Some(val),
            ..
        }] if val == r"C:\Games\Mods"
    ));

    // Persistence completion emits UserSettingsUpdated (+ DiscoverReports for CustomScanFolder)
    let persisted = ws.reduce(
        Message::LocationPersisted {
            field: ScanLocationField::CustomScanFolder,
            result: Ok(Box::new(settings.clone())),
        },
        idle,
    );
    assert!(persisted.signals.iter().any(|s| matches!(
        s,
        ShellSignal::UserSettingsUpdated {
            source: SettingsUpdateSource::ScanLocation,
            ..
        }
    )));
    assert!(persisted.signals.contains(&ShellSignal::DiscoverReports));

    // Degraded settings mark session-only and emit no disk persistence effect
    let degraded_dir = TempDir::new().expect("degraded dir");
    std::fs::write(
        degraded_dir.path().join("CLASSIC Settings.yaml"),
        "bad: [yaml",
    )
    .unwrap();
    let degraded = UserSettings::open(degraded_dir.path());
    let mut degraded_ws = ScanWorkspace::from_settings(&degraded);
    let degraded_ctx = ctx(degraded_dir.path(), &degraded, false, false, false);

    degraded_ws.reduce(
        Message::StagingModsFolderChanged(r"C:\Games\Mods".to_string()),
        degraded_ctx,
    );
    let degraded_out = degraded_ws.reduce(Message::StagingModsFolderSubmitted, degraded_ctx);
    assert_eq!(degraded_out, Outcome::empty());
    assert!(degraded_ws.state.staging_mods_session_only);
}

#[test]
fn completed_scan_and_game_files_scan_respect_auto_switch_and_emit_signals() {
    let temp = TempDir::new().expect("temp dir");
    let initial = prepare_interactive_startup(temp.path()).settings;
    let classic_user_settings_core::UserSettingsUpdatePreview::Accepted(accepted) =
        initial.preview_update(UserSettingsUpdate::new().with_auto_switch_after_scan(true))
    else {
        panic!("expected accepted preview");
    };
    accepted.commit(temp.path()).unwrap();
    let settings = UserSettings::open(temp.path());
    let mut ws = ScanWorkspace::from_settings(&settings);
    let idle = ctx(temp.path(), &settings, false, false, false);

    // Clean completed crash log scan with reports + auto_switch_after_scan emits AutoSwitchAfterScan
    let report_path = temp.path().join("Crash Logs").join("crash-AUTOSCAN.md");
    let terminal = CrashLogScanTerminal {
        status: CrashLogScanRunStatus::Completed,
        total: 1,
        succeeded: 1,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        terminal_percent: 100.0,
        report_paths: vec![report_path.clone()],
        lines: Vec::new(),
        is_clean_completed: true,
    };
    let out = ws.reduce(
        Message::CrashLogScanStream(CrashLogScanStreamEvent::Completed(terminal)),
        idle,
    );
    assert!(out.signals.contains(&ShellSignal::AutoSwitchAfterScan));
    assert!(out.signals.contains(&ShellSignal::DiscoverReports));
    assert!(out.signals.contains(&ShellSignal::ReportsProduced {
        paths: vec![report_path.clone()],
        auto_select: true,
    }));
    assert!(
        !out.signals
            .iter()
            .any(|s| matches!(s, ShellSignal::OpenModal(ActiveModal::ScanSummary(_))))
    );

    // Game Files scan always opens dedicated GameSetupSummary modal and never routes Game Setup
    // Reports into Results (ADR-0025) or overwrites Crash Log ScanSummaryData.
    let _ = ws.reduce(Message::StartGameFilesScan, idle);
    assert!(ws.is_game_files_scan_active());

    let gf_report = temp
        .path()
        .join("Game Setup Reports")
        .join("GameFiles-2026-04-15-09-30-45.md");
    let gf_display = GameSetupScanDisplayContent {
        severity: GameSetupDisplaySeverity::Success,
        status: GameSetupIntakeStatus::Ready,
        status_label: "ready",
        requires_attention: false,
        total_checks: 4,
        passed_checks: 4,
        warning_checks: 0,
        failed_checks: 0,
        action_required_checks: 0,
        skipped_checks: 0,
        unsupported_checks: 0,
        headline: "Game Setup scan completed: 4 checks — GameFiles-2026-04-15-09-30-45.md"
            .to_string(),
        detail_lines: vec![
            "Status: ready".to_string(),
            "Checks: 4 total (4 passed, 0 warnings, 0 failed)".to_string(),
            format!("Saved to: {}", gf_report.display()),
        ],
        report_written: true,
        report_path: Some(gf_report.clone()),
        report_filename: Some("GameFiles-2026-04-15-09-30-45.md".to_string()),
        write_error: None,
        report_body: "Game Setup Intake: Fallout4 (ready)\n".to_string(),
    };
    let gf_out = ws.reduce(Message::GameFilesScanFinished(gf_display.clone()), idle);
    assert!(!ws.is_game_files_scan_active());
    assert!(
        gf_out
            .signals
            .contains(&ShellSignal::SetBottomStatus(gf_display.headline.clone()))
    );
    assert!(gf_out.signals.iter().any(|s| matches!(
        s,
        ShellSignal::OpenModal(ActiveModal::GameSetupSummary(display))
            if display.report_path.as_ref() == Some(&gf_report)
    )));
    assert_eq!(ws.latest_game_setup_summary(), Some(&gf_display));
    // Crash Log latest_scan_summary must stay untouched by Game Files scans.
    assert!(
        ws.latest_scan_summary()
            .is_some_and(|summary| summary.has_reports && summary.report_paths == vec![report_path])
    );
    // OpenLatestGameSetupSummary reopens the dedicated GameSetupSummary modal.
    let reopen = ws.reduce(Message::OpenLatestGameSetupSummary, idle);
    assert_eq!(
        reopen,
        Outcome::signal(ShellSignal::OpenModal(ActiveModal::GameSetupSummary(
            gf_display
        )))
    );
    assert!(
        !gf_out
            .signals
            .iter()
            .any(|s| matches!(s, ShellSignal::ReportsProduced { .. }))
    );
    assert!(!gf_out.signals.contains(&ShellSignal::AutoSwitchAfterScan));
    assert!(!gf_out.signals.contains(&ShellSignal::DiscoverReports));
}

#[test]
fn shutdown_drain_cancels_crash_log_scan_and_waits_for_game_files_scan() {
    let (temp, settings, mut ws) = setup_workspace();
    let idle = ctx(temp.path(), &settings, false, false, false);
    let draining = ctx(temp.path(), &settings, false, false, true);

    // Active Crash Log Scan Run drains via cancellation -> Completed emits ActiveWorkDrained
    let _ = ws.reduce(Message::StartCrashLogScan, idle);
    let drain_out = ws.begin_shutdown_drain();
    assert!(drain_out.effects.is_empty());
    assert!(
        ws.active_cancellation()
            .is_some_and(Cancellation::is_cancelled)
    );

    let terminal = CrashLogScanTerminal {
        status: CrashLogScanRunStatus::Cancelled,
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
    let done = ws.reduce(
        Message::CrashLogScanStream(CrashLogScanStreamEvent::Completed(terminal)),
        draining,
    );
    assert!(done.signals.contains(&ShellSignal::ActiveWorkDrained));
    assert!(
        !done
            .signals
            .iter()
            .any(|s| matches!(s, ShellSignal::OpenModal(_)))
    );

    // Active Game Files scan waits for completion then emits ActiveWorkDrained
    let _ = ws.reduce(Message::StartGameFilesScan, idle);
    let gf_drain = ws.begin_shutdown_drain();
    assert!(gf_drain.effects.is_empty());
    assert!(!gf_drain.signals.contains(&ShellSignal::ActiveWorkDrained));
    let gf_done = ws.reduce(
        Message::GameFilesScanFinished(GameSetupScanDisplayContent {
            severity: GameSetupDisplaySeverity::Failure,
            status: GameSetupIntakeStatus::FatalError,
            status_label: "fatal error",
            requires_attention: true,
            total_checks: 0,
            passed_checks: 0,
            warning_checks: 0,
            failed_checks: 0,
            action_required_checks: 0,
            skipped_checks: 0,
            unsupported_checks: 0,
            headline: "Game Setup scan failed: simulated finish".to_string(),
            detail_lines: vec!["Status: fatal error".to_string()],
            report_written: false,
            report_path: None,
            report_filename: None,
            write_error: Some("simulated finish".to_string()),
            report_body: "Game Setup Intake: Fallout4 (fatal_error)\n".to_string(),
        }),
        draining,
    );
    assert_eq!(gf_done, Outcome::signal(ShellSignal::ActiveWorkDrained));
}

#[test]
fn open_results_from_summary_closes_modal_and_forwards_latest_report_paths() {
    let (temp, settings, mut ws) = setup_workspace();
    let idle = ctx(temp.path(), &settings, false, false, false);
    let report = temp.path().join("Crash Logs").join("crash-AUTOSCAN.md");
    ws.state.latest_report_paths = vec![report.clone()];
    ws.state.is_file_hovered = true;

    let out = ws.reduce(Message::OpenResultsFromSummary, idle);
    assert!(!ws.state.is_file_hovered);
    assert_eq!(
        out.signals,
        vec![
            ShellSignal::CloseModal,
            ShellSignal::OpenResultsForReports(vec![report]),
        ]
    );
}

#[test]
fn launch_diagnostics_prepend_onto_failed_summary_and_pickers_emit_scoped_effects() {
    let (temp, settings, mut ws) = setup_workspace();
    let idle = ctx(temp.path(), &settings, false, false, false);

    // Location & targeted file pickers emit workspace-scoped Effects (no global FolderPickerTarget)
    let pick_staging = ws.reduce(Message::BrowseStagingModsFolder, idle);
    assert!(matches!(
        pick_staging.effects.as_slice(),
        [Effect::PickLocationFolder {
            field: ScanLocationField::StagingModsFolder,
            ..
        }]
    ));
    let pick_custom = ws.reduce(Message::BrowseCustomScanFolder, idle);
    assert!(matches!(
        pick_custom.effects.as_slice(),
        [Effect::PickLocationFolder {
            field: ScanLocationField::CustomScanFolder,
            ..
        }]
    ));
    let pick_targeted = ws.reduce(Message::BrowseTargetedFiles, idle);
    assert!(matches!(
        pick_targeted.effects.as_slice(),
        [Effect::PickTargetedFiles { .. }]
    ));

    // OpenCrashLogsFolder emits OpenPath shell signal
    assert_eq!(
        ws.reduce(Message::OpenCrashLogsFolder, idle),
        Outcome::signal(ShellSignal::OpenPath(temp.path().join("Crash Logs")))
    );

    // LaunchDiagnostics buffer prepends onto terminal Failed summary
    let _ = ws.reduce(Message::StartCrashLogScan, idle);
    ws.reduce(
        Message::CrashLogScanStream(CrashLogScanStreamEvent::LaunchDiagnostics(vec![
            DisplayLine {
                severity: DisplaySeverity::Warning,
                segments: vec![DisplaySegment::Text("Diagnostic warning")],
            },
        ])),
        idle,
    );
    let failed_out = ws.reduce(
        Message::CrashLogScanStream(CrashLogScanStreamEvent::Failed {
            lines: vec![DisplayLine {
                severity: DisplaySeverity::Failure,
                segments: vec![DisplaySegment::Text("Failure detail")],
            }],
        }),
        idle,
    );
    assert!(!ws.is_busy());
    let summary = ws
        .latest_scan_summary()
        .expect("latest scan summary should be retained");
    assert_eq!(summary.lines.len(), 2);
    assert!(
        failed_out
            .signals
            .iter()
            .any(|s| matches!(s, ShellSignal::OpenModal(ActiveModal::ScanSummary(_))))
    );

    // Settling recovery with no pending handle is a safe no-op; idle shutdown drain exits immediately
    assert_eq!(
        ws.reduce(Message::SettleLocalIgnoreRecovery(None), idle),
        Outcome::empty()
    );
    assert_eq!(
        ws.begin_shutdown_drain(),
        Outcome::signal(ShellSignal::ActiveWorkDrained)
    );
}

#[test]
fn stream_events_and_completed_headline_skip_empty_segments_and_preserve_root_paths() {
    let (temp, settings, mut ws) = setup_workspace();
    let idle = ctx(temp.path(), &settings, false, false, false);

    let event_out = ws.reduce(
        Message::CrashLogScanStream(CrashLogScanStreamEvent::Event(Box::new(
            classic_scanlog_core::scan_run::contract::Event::LogStarted(
                classic_scanlog_core::scan_run::contract::LogEvent {
                    discovery_index: 0,
                    crash_log: PathBuf::from("/"),
                    completed: 0,
                    total: 1,
                },
            ),
        ))),
        idle,
    );
    assert_eq!(
        event_out.signals,
        vec![ShellSignal::SetBottomStatus(
            "Scanning / - 1 of 1 log".to_string()
        )]
    );

    let completed = CrashLogScanTerminal {
        status: CrashLogScanRunStatus::Completed,
        total: 1,
        succeeded: 1,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        terminal_percent: 100.0,
        report_paths: Vec::new(),
        lines: vec![DisplayLine {
            severity: DisplaySeverity::Success,
            segments: vec![
                DisplaySegment::Text(""),
                DisplaySegment::Label("completed"),
                DisplaySegment::Emphasis(String::new()),
                DisplaySegment::Text("-"),
                DisplaySegment::Count {
                    value: 1,
                    noun: "log",
                },
                DisplaySegment::Text("scanned"),
                DisplaySegment::Text(""),
            ],
        }],
        is_clean_completed: false,
    };
    let done_out = ws.reduce(
        Message::CrashLogScanStream(CrashLogScanStreamEvent::Completed(completed)),
        idle,
    );
    assert!(
        done_out.signals.contains(&ShellSignal::SetBottomStatus(
            "Completed - 1 log scanned".to_string()
        )),
        "headline must skip empty segment payloads without leading/trailing/doubled spaces: {:?}",
        done_out.signals
    );
}
