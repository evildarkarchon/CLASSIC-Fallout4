//! Headless `iced_test::Simulator` UI integration tests for the `Scan` workbench,
//! Targeted Crash Log Queue, `Custom Scan Folder` validation, live progress bar + `Cancel` ->
//! `"Cancelling…"`, `Local Ignore Recovery Decision` modal (ADR-0007 / ADR-0009), two-tier
//! `Scan Summary`, and unified first-run `Game Setup Intake` modal.

use crate::common;

use std::path::PathBuf;

use classic_iced::app::{App, Effect};
use classic_iced::message::Message;
use classic_iced::shell::modals::{
    ActiveModal, GameSetupIntakeModalState, LocalIgnoreRecoveryModalData, ScanSummaryData,
};
use classic_iced::shell::state::Workspace;
use classic_iced::workspaces::scan::{
    self, ActiveScanKind, CrashLogScanStreamEvent, CrashLogScanTerminal,
};
use classic_scan_presentation::{
    DisplayLine, DisplaySegment, DisplaySeverity, RecoveryDecisionDescription, RecoveryPrompt,
};
use classic_scangame_core::{
    GameSetupDisplaySeverity, GameSetupIntakeResult, GameSetupIntakeStatus, GameSetupPathUpdate,
    GameSetupPathUpdateKind, GameSetupResolvedPaths, GameSetupScanDisplayContent,
    GameSetupVersionFacts,
};
use classic_scanlog_core::scan_run::contract::{
    CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource, CrashLogScanRunStatus, Event,
    LocalIgnoreRecoveryDecision, LogEvent,
};
use classic_shared_core::GameId;
use classic_user_settings_core::{UserSettings, UserSettingsUpdate, prepare_interactive_startup};
use classic_vocabulary::Vocabulary;
use tempfile::TempDir;

use common::{build_simulator, interact_and_reduce};

fn new_bootstrapped_app() -> (TempDir, App) {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;
    let app = App::new_for_testing(temp.path().to_path_buf(), settings);
    (temp, app)
}

#[test]
fn scan_workbench_renders_split_columns_adapts_cta_and_opens_crash_logs_folder() {
    let (_temp, mut app) = new_bootstrapped_app();

    // Initial Standard workbench state
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Scan Workbench").is_ok());
        assert!(sim.find("Open Crash Logs Folder").is_ok());
        assert!(sim.find("Crash Log Scan Run").is_ok());
        assert!(sim.find("Scan Crash Logs").is_ok());
        assert!(sim.find("Game Files Scan").is_ok());
        assert!(sim.find("Scan Game Files").is_ok());
        assert!(sim.find("Scan Locations").is_ok());
        assert!(sim.find("Staging Mods Folder").is_ok());
        assert!(sim.find("Custom Scan Folder").is_ok());
        assert!(sim.find("Targeted Crash Log Queue").is_ok());
        assert!(sim.find("Add Files…").is_ok());
        assert!(sim.find("Mode: Standard").is_ok());
    }

    // Open Crash Logs Folder emits Effect::OpenPath(<classic_root>/Crash Logs)
    let effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Open Crash Logs Folder")
            .expect("Open Crash Logs Folder must be clickable");
    });
    assert_eq!(
        effects,
        vec![Effect::OpenPath(app.classic_root.join("Crash Logs"))]
    );

    // Staging 2 targeted items updates CTA, chips, and Mode footer
    app.reduce(Message::Scan(scan::Message::TargetedFilesPicked(vec![
        PathBuf::from(r"C:\Logs\crash-001.log"),
        PathBuf::from(r"C:\Logs\crash-002.log"),
    ])));
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Scan 2 Targeted Items").is_ok());
        assert!(sim.find("crash-001.log").is_ok());
        assert!(sim.find("crash-002.log").is_ok());
        assert!(sim.find("Mode: Targeted (2)").is_ok());
        assert!(sim.find("Added 2 items").is_ok());
    }

    // Clicking Clear resets queue back to Standard mode
    interact_and_reduce(&mut app, |sim| {
        sim.click("Clear").expect("Clear button must be clickable");
    });
    assert!(app.scan.state.targeted_queue.is_empty());
    let mut verify = build_simulator(&app);
    assert!(verify.find("Scan Crash Logs").is_ok());
    assert!(verify.find("Mode: Standard").is_ok());
}

#[test]
fn custom_scan_error_renders_inline_and_blocks_standard_but_allows_targeted_launch() {
    let (_temp, mut app) = new_bootstrapped_app();

    app.reduce(Message::Scan(scan::Message::CustomScanFolderChanged(
        "relative/bad".to_string(),
    )));
    let effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Scan Crash Logs")
            .expect("Scan Crash Logs CTA must be clickable");
    });
    assert!(
        effects.is_empty(),
        "invalid Custom Scan Folder must block Standard scan launch"
    );
    assert_eq!(app.scan.custom_scan_folder(), "relative/bad");
    {
        let mut sim = build_simulator(&app);
        assert!(
            sim.find("Custom Scan Folder must be an absolute path")
                .is_ok(),
            "inline validation error must render without wiping invalid input"
        );
    }

    // Queue a targeted item -> Targeted CTA launches despite invalid Custom Scan Folder
    app.reduce(Message::Scan(scan::Message::TargetedFilesPicked(vec![
        PathBuf::from(r"C:\Logs\crash-target.log"),
    ])));
    let targeted_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Scan 1 Targeted Item")
            .expect("Targeted scan CTA must be clickable");
    });
    assert!(
        targeted_effects
            .iter()
            .any(|e| matches!(e, Effect::Scan(scan::Effect::RunCrashLogScan { .. })))
    );
}

#[test]
fn bottom_progress_bar_shows_live_progress_and_cancel_transitions_to_cancelling() {
    let (_temp, mut app) = new_bootstrapped_app();

    let _ = app.reduce(Message::Scan(scan::Message::StartCrashLogScan));
    app.reduce(Message::Scan(scan::Message::CrashLogScanStream(
        CrashLogScanStreamEvent::Event(Box::new(Event::DiscoveryCompleted(
            CrashLogScanDiscoveryResult {
                source: CrashLogScanDiscoverySource::Standard,
                accepted_logs: vec![
                    PathBuf::from(r"C:\Logs\crash-1.log"),
                    PathBuf::from(r"C:\Logs\crash-2.log"),
                ],
                rejected_inputs: Vec::new(),
                searched_locations: vec![PathBuf::from(r"C:\Logs")],
            },
        ))),
    )));
    app.reduce(Message::Scan(scan::Message::CrashLogScanStream(
        CrashLogScanStreamEvent::Event(Box::new(Event::LogStarted(LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from(r"C:\Logs\crash-1.log"),
            completed: 0,
            total: 2,
        }))),
    )));

    // Bottom bar renders live percentage and clickable Cancel button
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("4%").is_ok());
        sim.click("Cancel")
            .expect("Cancel button must be clickable while scan is active");
    });

    assert!(matches!(
        app.scan.active_scan_kind(),
        ActiveScanKind::CrashLogRunning { cancelling: true }
    ));
    assert!(app.active_cancellation().is_some_and(|c| c.is_cancelled()));

    // Button now renders disabled "Cancelling…"
    let mut verify = build_simulator(&app);
    assert!(verify.find("Cancelling…").is_ok());
}

#[test]
fn local_ignore_recovery_modal_renders_verbatim_content_omits_unavailable_decisions_and_exposes_copy_path()
 {
    let (_temp, mut app) = new_bootstrapped_app();
    let ignore_path = PathBuf::from(r"C:\CLASSIC\CLASSIC Data\CLASSIC Ignore.yaml");

    // Prompt where ResetToDefault is marked available = false alongside Rust's unavailability line
    let prompt = RecoveryPrompt {
        context_lines: vec![DisplayLine {
            severity: DisplaySeverity::Warning,
            segments: vec![
                DisplaySegment::Text("Local Ignore:"),
                DisplaySegment::Path(ignore_path.clone()),
            ],
        }],
        lines: vec![
            DisplayLine {
                severity: DisplaySeverity::Warning,
                segments: vec![DisplaySegment::Text(
                    "Your Local Ignore file is malformed, so this Crash Log Scan is paused until you choose how to continue.",
                )],
            },
            DisplayLine {
                severity: DisplaySeverity::Notice,
                segments: vec![DisplaySegment::Text(
                    "Reset To Default is unavailable: the selected Main YAML Data retains no usable default Local Ignore to publish.",
                )],
            },
        ],
        decisions: vec![
            RecoveryDecisionDescription {
                decision: LocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
                label: LocalIgnoreRecoveryDecision::ProceedWithoutIgnore.label(),
                description: vec![DisplaySegment::Text(
                    "Scan now with an empty ignore list. Your malformed Local Ignore file is left exactly as it is, and this choice applies to this scan only.",
                )],
                available: true,
            },
            RecoveryDecisionDescription {
                decision: LocalIgnoreRecoveryDecision::ResetToDefault,
                label: LocalIgnoreRecoveryDecision::ResetToDefault.label(),
                description: vec![DisplaySegment::Text(
                    "Back up your malformed Local Ignore file byte-exactly, replace it with the selected Main defaults, then scan.",
                )],
                available: false,
            },
        ],
    };

    app.active_modal = Some(ActiveModal::LocalIgnoreRecovery(
        LocalIgnoreRecoveryModalData {
            prompt,
            run_message: None,
        },
    ));

    let effects = interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Local Ignore Recovery Decision").is_ok());
        // Verbatim lines + unavailability notice rendered
        assert!(
            sim.find("Reset To Default is unavailable: the selected Main YAML Data retains no usable default Local Ignore to publish.")
                .is_ok()
        );
        // Available decision is offered
        assert!(
            sim.find(LocalIgnoreRecoveryDecision::ProceedWithoutIgnore.label())
                .is_ok()
        );
        // Unavailable decision MUST NOT be offered as a button
        assert!(
            sim.find(LocalIgnoreRecoveryDecision::ResetToDefault.label())
                .is_err(),
            "unavailable Reset To Default decision must be omitted"
        );
        // Clickable file: path + inline Copy Path + Copy Details + Cancel Scan
        assert!(sim.find(ignore_path.display().to_string()).is_ok());
        assert!(sim.find("Copy Details").is_ok());
        assert!(sim.find("Cancel Scan").is_ok());
        sim.click("Copy Path")
            .expect("inline Copy Path button must be clickable");
    });

    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::WriteClipboard { label, text, .. }
            if label == "Path" && text == &ignore_path.display().to_string()
    )));
}

#[test]
fn two_tier_scan_summary_auto_switches_when_clean_and_opens_modal_when_warnings_or_manual() {
    let (_temp, mut app) = new_bootstrapped_app();
    let report_path = PathBuf::from(r"C:\CLASSIC\Crash Logs\crash-1-AUTOSCAN.md");

    // Tier 1: Clean Completed + auto_switch_after_scan (default true) -> auto-switch to Results,
    // no modal opened, clickable View Scan Summary pill retained in bottom bar
    let clean_terminal = CrashLogScanTerminal {
        status: CrashLogScanRunStatus::Completed,
        total: 1,
        succeeded: 1,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        terminal_percent: 100.0,
        report_paths: vec![report_path.clone()],
        lines: vec![
            DisplayLine {
                severity: DisplaySeverity::Success,
                segments: vec![DisplaySegment::Label("completed")],
            },
            DisplayLine {
                severity: DisplaySeverity::Info,
                segments: vec![
                    DisplaySegment::Text("Report:"),
                    DisplaySegment::Path(report_path.clone()),
                ],
            },
        ],
        is_clean_completed: true,
    };

    app.reduce(Message::Scan(scan::Message::CrashLogScanStream(
        CrashLogScanStreamEvent::Completed(clean_terminal),
    )));
    assert_eq!(app.shell.active_workspace, Workspace::Results);
    assert!(app.active_modal.is_none());
    assert_eq!(app.session_new_reports_count(), 1);

    // Clicking View Scan Summary pill opens Scan Summary modal with Copy Summary & Open Results
    interact_and_reduce(&mut app, |sim| {
        sim.click("View Scan Summary")
            .expect("View Scan Summary pill must be clickable");
    });
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::ScanSummary(_))
    ));
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Scan Summary").is_ok());
        assert!(sim.find("Copy Summary").is_ok());
        assert!(sim.find("Open Results").is_ok());
        assert!(sim.find(report_path.display().to_string()).is_ok());
    }

    // Tier 2: When auto_switch_after_scan is disabled, even clean Completed opens Scan Summary modal
    let temp2 = TempDir::new().expect("temp dir");
    let opened = prepare_interactive_startup(temp2.path()).settings;
    if let classic_user_settings_core::UserSettingsUpdatePreview::Accepted(accepted) =
        opened.preview_update(UserSettingsUpdate::new().with_auto_switch_after_scan(false))
    {
        let _ = accepted.commit(temp2.path());
    }
    let settings2 = UserSettings::open(temp2.path());
    let mut app2 = App::new_for_testing(temp2.path().to_path_buf(), settings2);

    app2.reduce(Message::Scan(scan::Message::CrashLogScanStream(
        CrashLogScanStreamEvent::Completed(CrashLogScanTerminal {
            status: CrashLogScanRunStatus::Completed,
            total: 1,
            succeeded: 1,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            terminal_percent: 100.0,
            report_paths: vec![report_path],
            lines: vec![DisplayLine {
                severity: DisplaySeverity::Success,
                segments: vec![DisplaySegment::Label("completed")],
            }],
            is_clean_completed: true,
        }),
    )));
    assert_eq!(app2.shell.active_workspace, Workspace::Scan);
    assert!(matches!(
        app2.active_modal,
        Some(ActiveModal::ScanSummary(ScanSummaryData {
            has_reports: true,
            ..
        }))
    ));
}

#[test]
fn unified_game_setup_intake_modal_renders_proposals_xse_hint_and_emits_atomic_save() {
    let (_temp, mut app) = new_bootstrapped_app();

    let safe_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&safe_root).expect("target/tmp dir");
    let safe_temp = TempDir::new_in(&safe_root).expect("safe temp dir");
    let game_dir = safe_temp.path().join("Fallout4");
    let docs_dir = safe_temp.path().join("DocsFallout4");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::write(game_dir.join("f4se_loader.exe"), b"stub").unwrap();

    let intake_result = GameSetupIntakeResult {
        status: GameSetupIntakeStatus::Ready,
        game_id: GameId::Fallout4,
        paths: GameSetupResolvedPaths {
            game_root: Some(game_dir.clone()),
            docs_root: Some(docs_dir.clone()),
            game_exe_path: None,
            plugins_path: None,
        },
        path_updates: vec![
            GameSetupPathUpdate::new(GameSetupPathUpdateKind::GameRoot, game_dir.clone()),
            GameSetupPathUpdate::new(GameSetupPathUpdateKind::DocsRoot, docs_dir.clone()),
        ],
        version: GameSetupVersionFacts::default(),
        checks: Vec::new(),
        actions: Vec::new(),
        fatal_errors: Vec::new(),
        rendered_report: String::new(),
    };

    app.reduce(Message::StartupGameSetupIntakeFinished(Ok(intake_result)));
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::GameSetupIntake(
            GameSetupIntakeModalState { .. }
        ))
    ));

    let effects = interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Game Setup Intake").is_ok());
        assert!(sim.find("Detected").is_ok());
        assert!(
            sim.find("Expected XSE loader: f4se_loader.exe (F4SE) — found in selected folder")
                .is_ok()
        );
        assert!(sim.find("Skip for Now").is_ok());
        sim.click("Save Setup Paths")
            .expect("Save Setup Paths must be clickable when both paths are valid");
    });

    assert_eq!(
        effects,
        vec![Effect::SaveGameSetupIntakePaths {
            classic_root: app.classic_root.clone(),
            base_settings: Box::new(app.settings.clone()),
            game_root: game_dir.display().to_string(),
            docs_root: docs_dir.display().to_string(),
        }]
    );
}

#[test]
fn game_setup_summary_modal_renders_saved_and_write_failure_display_content() {
    let (_temp, mut app) = new_bootstrapped_app();
    let report_path =
        PathBuf::from(r"C:\CLASSIC\Game Setup Reports\GameFiles-2026-04-15-09-30-45.md");
    let saved_display = GameSetupScanDisplayContent {
        severity: GameSetupDisplaySeverity::Success,
        status: GameSetupIntakeStatus::Ready,
        status_label: "ready",
        requires_attention: false,
        total_checks: 3,
        passed_checks: 2,
        warning_checks: 1,
        failed_checks: 0,
        action_required_checks: 0,
        skipped_checks: 0,
        unsupported_checks: 0,
        headline: "Game Setup scan completed: 3 checks — GameFiles-2026-04-15-09-30-45.md"
            .to_string(),
        detail_lines: vec![
            "Status: ready".to_string(),
            "Checks: 3 total (2 passed, 1 warning, 0 failed)".to_string(),
            format!("Saved to: {}", report_path.display()),
        ],
        report_written: true,
        report_path: Some(report_path.clone()),
        report_filename: Some("GameFiles-2026-04-15-09-30-45.md".to_string()),
        write_error: None,
        report_body: "Game Setup Intake: Fallout4 (ready)\n[passed] game_path: ok\n".to_string(),
    };

    app.reduce(Message::Scan(scan::Message::GameFilesScanFinished(
        saved_display.clone(),
    )));
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::GameSetupSummary(_))
    ));
    assert_eq!(app.shell.bottom_status_text, saved_display.headline);

    let copy_effects = interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Game Setup Report").is_ok());
        assert!(sim.find(saved_display.headline.as_str()).is_ok());
        assert!(sim.find("Status: ready").is_ok());
        assert!(
            sim.find("Checks: 3 total (2 passed, 1 warning, 0 failed)")
                .is_ok()
        );
        assert!(sim.find(report_path.display().to_string()).is_ok());
        assert!(sim.find("Game Setup Intake: Fallout4 (ready)").is_ok());
        assert!(sim.find("Copy Summary").is_ok());
        assert!(sim.find("Open Folder").is_ok());
        assert!(sim.find("Open Report").is_ok());
        assert!(sim.find("Copy Path").is_ok());
        sim.click("Copy Summary")
            .expect("Copy Summary must be clickable");
    });
    assert!(copy_effects.iter().any(|e| matches!(
        e,
        Effect::WriteClipboard { label, text, .. }
            if label == "Summary"
                && text.contains(&saved_display.headline)
                && text.contains("[passed] game_path: ok")
    )));

    let copy_path_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Copy Path")
            .expect("Copy Path must be clickable when report was written");
    });
    assert!(copy_path_effects.iter().any(|e| matches!(
        e,
        Effect::WriteClipboard { label, text, .. }
            if label == "Path" && text == &report_path.display().to_string()
    )));

    let open_path_link_effects = interact_and_reduce(&mut app, |sim| {
        sim.click(report_path.display().to_string())
            .expect("Clickable report path link must open report");
    });
    assert_eq!(
        open_path_link_effects,
        vec![Effect::OpenPath(report_path.clone())]
    );

    let open_folder_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Open Folder")
            .expect("Open Folder must be clickable when report was written");
    });
    assert_eq!(
        open_folder_effects,
        vec![Effect::RevealPath(report_path.clone())]
    );

    let open_report_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Open Report")
            .expect("Open Report must be clickable when report was written");
    });
    assert_eq!(
        open_report_effects,
        vec![Effect::OpenPath(report_path.clone())]
    );

    // Dismissing leaves "View Game Setup Report" pill available without touching ScanSummaryData.
    interact_and_reduce(&mut app, |sim| {
        sim.click("Close").expect("Close must be clickable");
    });
    assert!(app.active_modal.is_none());
    assert!(app.scan.latest_scan_summary().is_none());
    interact_and_reduce(&mut app, |sim| {
        sim.click("View Game Setup Report")
            .expect("View Game Setup Report pill must reopen GameSetupSummary");
    });
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::GameSetupSummary(_))
    ));

    // Write-failure outcome still renders detail_lines, write_error notice, and report_body,
    // while omitting Open Folder / Open Report / Copy Path actions.
    let failed_write_display = GameSetupScanDisplayContent {
        severity: GameSetupDisplaySeverity::Warning,
        status: GameSetupIntakeStatus::Ready,
        status_label: "ready",
        requires_attention: false,
        total_checks: 1,
        passed_checks: 1,
        warning_checks: 0,
        failed_checks: 0,
        action_required_checks: 0,
        skipped_checks: 0,
        unsupported_checks: 0,
        headline: "Game Setup scan completed: 1 check — report not saved".to_string(),
        detail_lines: vec![
            "Status: ready".to_string(),
            "Checks: 1 total (1 passed, 0 warnings, 0 failed)".to_string(),
            "Could not save report: disk is read-only".to_string(),
        ],
        report_written: false,
        report_path: None,
        report_filename: None,
        write_error: Some("disk is read-only".to_string()),
        report_body: "Game Setup Intake: Fallout4 (ready)\n[passed] game_path: preserved\n"
            .to_string(),
    };
    app.reduce(Message::Scan(scan::Message::GameFilesScanFinished(
        failed_write_display.clone(),
    )));
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find(failed_write_display.headline.as_str()).is_ok());
        assert!(sim.find("Could not save report: disk is read-only").is_ok());
        assert!(sim.find("[passed] game_path: preserved").is_ok());
        assert!(sim.find("Copy Summary").is_ok());
        assert!(sim.find("Open Folder").is_err());
        assert!(sim.find("Open Report").is_err());
        assert!(sim.find("Copy Path").is_err());
    }
}
