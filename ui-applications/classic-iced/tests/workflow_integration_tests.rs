//! Core-backed async workflow integration tests running on `classic_shared_core::get_runtime()`.
//!
//! Exercises:
//! - End-to-end streamed Crash Log Scan Run (`run_crash_log_scan_stream` -> `App::reduce`),
//! - Malformed Local Ignore pause -> `take_pending_recovery` -> `Cancel` (`settle(None)`) without
//!   mutating malformed Local Ignore YAML, plus single-use `.take()` guard,
//! - Malformed Local Ignore pause -> `ProceedWithoutIgnore` and `ResetToDefault` settlements,
//! - Pre-cancelled pause auto-settling with `None` without opening the modal,
//! - Core-backed `GameSetupIntake::run` + `write_game_setup_report` writing
//!   `<Installation Root>/Crash Logs/GameFiles-*-AUTOSCAN.md`.

use std::path::{Path, PathBuf};

use classic_iced::app::{App, Effect};
use classic_iced::message::Message;
use classic_iced::state::modals::ActiveModal;
use classic_iced::state::scan::ActiveScanKind;
use classic_iced::state::shell::Workspace;
use classic_iced::workflows::game_files::{
    build_game_setup_intake, commit_user_settings_update_blocking,
    run_game_files_scan_and_write_report,
};
use classic_iced::workflows::results::{
    delete_report_blocking, discover_reports_blocking, load_and_normalize_report_blocking,
};
use classic_iced::workflows::scan::{
    CrashLogScanStreamEvent, run_crash_log_scan_stream, settle_pending_recovery_stream,
};
use classic_scan_launch::{CrashLogScanIntent, CrashLogScanLaunchOverrides};
use classic_scanlog_core::scan_run::contract::{
    Cancellation, CrashLogScanRunStatus, LocalIgnoreRecoveryDecision,
};
use classic_shared_core::get_runtime;
use classic_user_settings_core::{UserSettings, UserSettingsUpdate, bootstrap_if_missing};
use futures::StreamExt as _;
use tempfile::TempDir;

const FIXTURE_CRASH_LOG: &str =
    include_str!("../../../tests/fixtures/crash_log_scan_run/valid-crash.log");

fn write_minimal_installation(root: &Path, ignore_yaml: &str) -> PathBuf {
    let data_dir = root.join("CLASSIC Data");
    let db_dir = data_dir.join("databases");
    std::fs::create_dir_all(&db_dir).expect("databases dir");

    std::fs::write(
        db_dir.join("CLASSIC Main.yaml"),
        concat!(
            "schema_version: \"2.0\"\n",
            "CLASSIC_Info:\n",
            "  version: \"v9.1.0\"\n",
            "  version_date: \"2026-06-30\"\n",
            "  default_ignorefile: |\n",
            "    CLASSIC_Ignore_Fallout4:\n",
            "      - IgnoreThis.dll\n",
            "CLASSIC_Interface:\n",
            "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
            "catch_log_records:\n",
            "  - TESObjectREFR\n",
            "exclude_log_records:\n",
            "  - '(void*)'\n",
        ),
    )
    .expect("CLASSIC Main.yaml");

    std::fs::write(
        db_dir.join("CLASSIC Fallout4.yaml"),
        concat!(
            "schema_version: \"1.0\"\n",
            "Game_Info:\n",
            "  XSE_Acronym: \"F4SE\"\n",
            "  GameVersion: \"1.10.163\"\n",
            "  CRASHGEN_LatestVer: \"1.28.6\"\n",
            "  CRASHGEN_LogName: \"Buffout 4\"\n",
            "  Main_Root_Name: \"Fallout4\"\n",
            "Crashlog_Plugins_Exclude: []\n",
            "Crashlog_Records_Exclude: []\n",
            "Crashgen_Registry:\n",
            "  default:\n",
            "    display_section: \"\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
        ),
    )
    .expect("CLASSIC Fallout4.yaml");

    let ignore_path = data_dir.join("CLASSIC Ignore.yaml");
    std::fs::write(&ignore_path, ignore_yaml).expect("CLASSIC Ignore.yaml");

    let _ = bootstrap_if_missing(root);
    let log_dir = root.join("Crash Logs");
    std::fs::create_dir_all(&log_dir).expect("Crash Logs dir");
    let crash_log = log_dir.join("crash-2026-01-01-12-00-00.log");
    std::fs::write(&crash_log, FIXTURE_CRASH_LOG).expect("fixture crash log");
    crash_log
}

#[test]
fn streamed_crash_log_scan_run_completes_writes_autoscan_report_and_updates_tracker() {
    let temp = TempDir::new().expect("temp dir");
    let crash_log = write_minimal_installation(
        temp.path(),
        "CLASSIC_Ignore_Fallout4:\n  - IgnoreThis.dll\n",
    );

    let settings = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), settings);
    app.scan.targeted_queue.push(crash_log.clone());

    let start_effects = app.reduce(Message::StartCrashLogScan);
    let (classic_root, intent, overrides) = start_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::RunCrashLogScan {
                classic_root,
                intent,
                overrides,
            } => Some((classic_root, intent, overrides)),
            _ => None,
        })
        .expect("StartCrashLogScan should emit Effect::RunCrashLogScan");
    let cancellation = app
        .active_cancellation()
        .cloned()
        .expect("active cancellation handle");

    let events: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(run_crash_log_scan_stream(
            classic_root,
            intent,
            overrides,
            cancellation,
        ));
        let mut collected = Vec::new();
        while let Some(ev) = stream.next().await {
            collected.push(ev);
        }
        collected
    });

    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, CrashLogScanStreamEvent::Event(_))),
        "stream should emit live progress events before completion"
    );

    for ev in events {
        app.reduce(Message::CrashLogScanStream(ev));
    }

    assert_eq!(app.scan.active_scan, ActiveScanKind::Idle);
    assert!(!app.shell.is_scanning);
    assert!(app.scan.progress_tracker.progress_percent() >= 100.0);
    assert_eq!(app.shell.session_new_reports_count, 1);
    assert_eq!(app.scan.latest_report_paths.len(), 1);
    assert!(app.scan.latest_report_paths[0].exists());
    assert!(app.scan.latest_scan_summary.is_some());
    // Clean Completed + default auto_switch_after_scan switches straight to Results
    assert_eq!(app.shell.active_workspace, Workspace::Results);
}

#[test]
fn malformed_local_ignore_pauses_and_cancel_settle_leaves_malformed_file_untouched() {
    let temp = TempDir::new().expect("temp dir");
    let malformed_bytes = "CLASSIC_Ignore_Fallout4: [unterminated\n";
    let crash_log = write_minimal_installation(temp.path(), malformed_bytes);
    let ignore_path = temp.path().join("CLASSIC Data").join("CLASSIC Ignore.yaml");

    let settings = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), settings);
    app.scan.targeted_queue.push(crash_log);
    let start_effects = app.reduce(Message::StartCrashLogScan);
    let (classic_root, intent, overrides) = start_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::RunCrashLogScan {
                classic_root,
                intent,
                overrides,
            } => Some((classic_root, intent, overrides)),
            _ => None,
        })
        .unwrap();
    let cancellation = app.active_cancellation().cloned().unwrap();

    let first_events: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(run_crash_log_scan_stream(
            classic_root,
            intent,
            overrides,
            cancellation,
        ));
        let mut out = Vec::new();
        while let Some(ev) = stream.next().await {
            out.push(ev);
        }
        out
    });

    for ev in first_events {
        app.reduce(Message::CrashLogScanStream(ev));
    }

    assert_eq!(
        app.scan.active_scan,
        ActiveScanKind::CrashLogRecoveryPending
    );
    assert!(app.has_pending_recovery());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::LocalIgnoreRecovery(_))
    ));

    // Pressing Escape on Local Ignore Recovery Decision settles with None once (single-use `.take()`)
    let settle_effects = app.reduce(Message::ModalEscapePressed);
    assert_eq!(
        settle_effects,
        vec![Effect::SettleLocalIgnoreRecovery { decision: None }]
    );
    assert!(!app.has_pending_recovery());

    // A second settlement attempt is a no-op because `.take()` already consumed the continuation
    assert!(
        app.reduce(Message::SettleLocalIgnoreRecovery(None))
            .is_empty()
    );

    let pending = app
        .take_staged_recovery_settlement()
        .expect("staged pending recovery should be ready for settle stream");
    let settled_events: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(settle_pending_recovery_stream(pending, None));
        let mut out = Vec::new();
        while let Some(ev) = stream.next().await {
            out.push(ev);
        }
        out
    });

    for ev in settled_events {
        app.reduce(Message::CrashLogScanStream(ev));
    }

    assert_eq!(app.scan.active_scan, ActiveScanKind::Idle);
    assert_eq!(
        std::fs::read_to_string(&ignore_path).unwrap(),
        malformed_bytes,
        "Cancel settlement must leave malformed Local Ignore YAML untouched"
    );
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::ScanSummary(_))
    ));
}

#[test]
fn malformed_local_ignore_proceed_and_reset_settlements_complete_retained_scan() {
    // 1. ProceedWithoutIgnore: writes report and leaves malformed YAML untouched
    let temp_proceed = TempDir::new().expect("temp dir");
    let malformed = "CLASSIC_Ignore_Fallout4: [broken\n";
    let crash_log = write_minimal_installation(temp_proceed.path(), malformed);
    let ignore_path = temp_proceed
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");

    let first_events: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(run_crash_log_scan_stream(
            temp_proceed.path().to_path_buf(),
            CrashLogScanIntent::Targeted(vec![crash_log]),
            CrashLogScanLaunchOverrides::new(),
            Cancellation::new(),
        ));
        let mut out = Vec::new();
        while let Some(ev) = stream.next().await {
            out.push(ev);
        }
        out
    });

    let pending = first_events
        .into_iter()
        .find_map(|ev| match ev {
            CrashLogScanStreamEvent::RecoveryRequired { pending, .. } => pending.take(),
            _ => None,
        })
        .expect("run should pause for Local Ignore recovery");

    let settled: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(settle_pending_recovery_stream(
            pending,
            Some(LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
        ));
        let mut out = Vec::new();
        while let Some(ev) = stream.next().await {
            out.push(ev);
        }
        out
    });

    let terminal = settled
        .into_iter()
        .find_map(|ev| match ev {
            CrashLogScanStreamEvent::Completed(t) => Some(t),
            _ => None,
        })
        .expect("ProceedWithoutIgnore settlement should complete");
    assert_eq!(terminal.status, CrashLogScanRunStatus::Completed);
    assert_eq!(terminal.succeeded, 1);
    assert_eq!(std::fs::read_to_string(&ignore_path).unwrap(), malformed);

    // 2. ResetToDefault: backs up malformed YAML, replaces with defaults, and completes scan
    let temp_reset = TempDir::new().expect("temp dir");
    let crash_log_reset = write_minimal_installation(temp_reset.path(), malformed);
    let ignore_path_reset = temp_reset
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");

    let first_reset_events: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(run_crash_log_scan_stream(
            temp_reset.path().to_path_buf(),
            CrashLogScanIntent::Targeted(vec![crash_log_reset]),
            CrashLogScanLaunchOverrides::new(),
            Cancellation::new(),
        ));
        let mut out = Vec::new();
        while let Some(ev) = stream.next().await {
            out.push(ev);
        }
        out
    });

    let pending_reset = first_reset_events
        .into_iter()
        .find_map(|ev| match ev {
            CrashLogScanStreamEvent::RecoveryRequired { pending, .. } => pending.take(),
            _ => None,
        })
        .expect("run should pause for Local Ignore recovery");

    let settled_reset: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(settle_pending_recovery_stream(
            pending_reset,
            Some(LocalIgnoreRecoveryDecision::ResetToDefault),
        ));
        let mut out = Vec::new();
        while let Some(ev) = stream.next().await {
            out.push(ev);
        }
        out
    });

    let terminal_reset = settled_reset
        .into_iter()
        .find_map(|ev| match ev {
            CrashLogScanStreamEvent::Completed(t) => Some(t),
            _ => None,
        })
        .expect("ResetToDefault settlement should complete");
    assert_eq!(terminal_reset.status, CrashLogScanRunStatus::Completed);
    assert_eq!(terminal_reset.succeeded, 1);
    let repaired = std::fs::read_to_string(&ignore_path_reset).unwrap();
    assert!(
        repaired.contains("IgnoreThis.dll"),
        "ResetToDefault should replace malformed Local Ignore with selected Main defaults"
    );
}

#[test]
fn pre_cancelled_recovery_auto_settles_with_none_without_opening_modal() {
    let temp = TempDir::new().expect("temp dir");
    let crash_log = write_minimal_installation(temp.path(), "CLASSIC_Ignore_Fallout4: [broken\n");

    let first_events: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(run_crash_log_scan_stream(
            temp.path().to_path_buf(),
            CrashLogScanIntent::Targeted(vec![crash_log]),
            CrashLogScanLaunchOverrides::new(),
            Cancellation::new(),
        ));
        let mut out = Vec::new();
        while let Some(ev) = stream.next().await {
            out.push(ev);
        }
        out
    });

    let pending = first_events
        .into_iter()
        .find_map(|ev| match ev {
            CrashLogScanStreamEvent::RecoveryRequired { pending, .. } => pending.take(),
            _ => None,
        })
        .expect("paused run should yield pending recovery");

    // Simulate cancellation already requested on the run's control before UI handles the pause
    pending.recovery().cancellation().cancel();
    assert!(pending.cancellation_requested());

    let settings = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), settings);
    let effects = app.reduce(Message::CrashLogScanStream(
        CrashLogScanStreamEvent::RecoveryRequired {
            pending: classic_iced::workflows::scan::OneShot::new(pending),
            run_message: None,
        },
    ));

    assert!(
        app.active_modal.is_none(),
        "pre-cancelled recovery must not open the recovery modal"
    );
    assert_eq!(
        effects,
        vec![Effect::SettleLocalIgnoreRecovery { decision: None }]
    );
}

#[test]
fn close_requested_during_open_pending_recovery_drains_via_none_settlement_before_exiting() {
    let temp = TempDir::new().expect("temp dir");
    let malformed = "CLASSIC_Ignore_Fallout4: [broken\n";
    let crash_log = write_minimal_installation(temp.path(), malformed);
    let ignore_path = temp.path().join("CLASSIC Data").join("CLASSIC Ignore.yaml");

    let settings = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), settings);
    let id = app.main_window_id().unwrap();
    app.scan.targeted_queue.push(crash_log);
    let start_effects = app.reduce(Message::StartCrashLogScan);
    let (classic_root, intent, overrides) = start_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::RunCrashLogScan {
                classic_root,
                intent,
                overrides,
            } => Some((classic_root, intent, overrides)),
            _ => None,
        })
        .unwrap();
    let cancellation = app.active_cancellation().cloned().unwrap();

    let first_events: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(run_crash_log_scan_stream(
            classic_root,
            intent,
            overrides,
            cancellation,
        ));
        let mut out = Vec::new();
        while let Some(ev) = stream.next().await {
            out.push(ev);
        }
        out
    });
    for ev in first_events {
        app.reduce(Message::CrashLogScanStream(ev));
    }
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::LocalIgnoreRecovery(_))
    ));

    // CloseRequested opens Cancel Scan & Exit confirmation; Keep Running restores recovery modal
    assert!(app.reduce(Message::WindowCloseRequested(id)).is_empty());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision { .. })
    ));
    assert!(app.reduce(Message::CancelDecisionModal).is_empty());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::LocalIgnoreRecovery(_))
    ));

    // Confirming Cancel Scan & Exit enters ShuttingDown and settles PendingRecovery with None
    assert!(app.reduce(Message::WindowCloseRequested(id)).is_empty());
    let confirm_effects = app.reduce(Message::ConfirmDecisionModal);
    assert!(app.shell.shutting_down);
    assert_eq!(
        confirm_effects,
        vec![Effect::SettleLocalIgnoreRecovery { decision: None }]
    );

    let pending = app
        .take_staged_recovery_settlement()
        .expect("staged pending recovery for shutdown drain");
    let settled_events: Vec<CrashLogScanStreamEvent> = get_runtime().block_on(async {
        let mut stream = Box::pin(settle_pending_recovery_stream(pending, None));
        let mut out = Vec::new();
        while let Some(ev) = stream.next().await {
            out.push(ev);
        }
        out
    });

    let mut final_effects = Vec::new();
    for ev in settled_events {
        final_effects.extend(app.reduce(Message::CrashLogScanStream(ev)));
    }

    assert_eq!(final_effects, vec![Effect::CollectCloseGeometry(id)]);
    assert_eq!(std::fs::read_to_string(&ignore_path).unwrap(), malformed);
}

#[test]
fn game_files_scan_writes_autoscan_report_and_atomic_setup_path_commit_persists() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());

    let game_dir = temp.path().join("FakeGame");
    let docs_dir = temp.path().join("FakeDocs");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();

    // Atomic UserSettings commit for Game Setup Intake paths
    let initial = UserSettings::open(temp.path());
    let committed = commit_user_settings_update_blocking(
        temp.path(),
        initial.revision(),
        UserSettingsUpdate::new()
            .with_game_root(Some(game_dir.display().to_string()))
            .with_documents_root(Some(docs_dir.display().to_string())),
    )
    .expect("atomic Game Setup Intake commit should succeed");

    assert_eq!(
        committed.game_setup_settings().game_root(),
        Some(game_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        committed.game_setup_settings().documents_root(),
        Some(docs_dir.to_string_lossy().as_ref())
    );

    // Run Game Files scan + report write on shared Tokio runtime
    let intake = build_game_setup_intake(temp.path(), &committed);
    let outcome = get_runtime()
        .block_on(run_game_files_scan_and_write_report(
            temp.path().to_path_buf(),
            intake,
        ))
        .expect("Game Files scan should write report");

    assert!(outcome.report.path.exists());
    assert!(outcome.report.filename.starts_with("GameFiles-"));
    assert!(outcome.report.filename.ends_with("-AUTOSCAN.md"));
    assert_eq!(
        outcome.report.path.parent(),
        Some(temp.path().join("Crash Logs").as_path())
    );
    let on_disk = std::fs::read_to_string(&outcome.report.path).unwrap();
    assert!(on_disk.contains("# Game Files Scan Report"));
}

#[test]
fn results_discovery_normalization_deletion_and_close_time_ui_iced_persistence_workflow() {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());

    let crash_logs = temp.path().join("Crash Logs");
    let custom_dir = temp.path().join("Custom Scan");
    std::fs::create_dir_all(&crash_logs).unwrap();
    std::fs::create_dir_all(&custom_dir).unwrap();

    // Pre-existing report in Crash Logs + non-report Markdown file that must be ignored.
    let old_report = crash_logs.join("crash-2026-01-01-09-00-00-AUTOSCAN.md");
    std::fs::write(
        &old_report,
        "    -----\n### Existing Report\n* **OLD FINDING** *\n",
    )
    .unwrap();
    std::fs::write(crash_logs.join("README.md"), "# Ignored non-autoscan file").unwrap();

    let settings = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), settings);

    // 1. Initial discovery seeds baseline (pre-existing report is NOT NEW).
    let dirs = vec![crash_logs.clone(), custom_dir.clone()];
    let initial = discover_reports_blocking(&dirs);
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].filename, "crash-2026-01-01-09-00-00-AUTOSCAN.md");

    app.reduce(Message::ResultsDiscovered {
        generation: 1,
        scanned_dirs: dirs.clone(),
        reports: initial,
    });
    assert_eq!(app.shell.session_new_reports_count, 0);
    assert!(!app.results.is_report_new(&old_report));

    // 2. Write a new Windows-1252 Autoscan Report in custom_dir -> watcher/refresh marks it NEW.
    let new_report = custom_dir.join("crash-2026-06-15-18-45-00-AUTOSCAN.md");
    let mut w1252 = Vec::new();
    w1252.extend_from_slice(b"    -----\n### New Report\n* **SUSPECTS DETECTED!** *\nModder");
    w1252.push(0x92);
    w1252.extend_from_slice(b"s note\n");
    std::fs::write(&new_report, &w1252).unwrap();

    let refreshed = discover_reports_blocking(&dirs);
    assert_eq!(refreshed.len(), 2);

    app.reduce(Message::ResultsDiscovered {
        generation: 2,
        scanned_dirs: dirs.clone(),
        reports: refreshed,
    });
    assert_eq!(app.shell.session_new_reports_count, 1);
    assert!(app.results.is_report_new(&new_report));

    // 3. Selecting the new report marks it read, loads & normalizes it cleanly.
    let select_effects = app.reduce(Message::ResultsSelectReport(new_report.clone()));
    assert_eq!(app.shell.session_new_reports_count, 0);
    assert!(!app.results.is_report_new(&new_report));

    let load_gen = select_effects
        .iter()
        .find_map(|e| match e {
            Effect::LoadReport { path, generation } if path == &new_report => Some(*generation),
            _ => None,
        })
        .expect("selecting report should emit LoadReport");

    let normalized = load_and_normalize_report_blocking(&new_report)
        .expect("Windows-1252 report should load and normalize");
    assert!(normalized.contains("-----\n\n### New Report"));
    assert!(normalized.contains("**SUSPECTS DETECTED!**"));
    assert!(normalized.contains("Modder\u{2019}s note"));

    app.reduce(Message::ResultsReportLoaded {
        generation: load_gen,
        path: new_report.clone(),
        result: Ok(normalized.clone()),
    });
    assert_eq!(app.results.loaded_raw_markdown(), Some(normalized.as_str()));

    // 4. Permanent Delete removes file on disk and selects adjacent remaining report.
    delete_report_blocking(&new_report).expect("delete_report_blocking should remove file");
    assert!(!new_report.exists());
    app.reduce(Message::ResultsReportDeleted {
        path: new_report,
        result: Ok(()),
    });
    assert_eq!(app.results.selected_path.as_ref(), Some(&old_report));

    // 5. Close-time UI.iced persistence saves results_zoom_percent and results_list_width_percent
    //    and reloads cleanly on reopen without touching other settings.
    app.reduce(Message::ResultsZoomIn);
    app.reduce(Message::ResultsZoomIn);
    app.reduce(Message::ResultsSplitResized(44));
    let initial_geom = app.shell.persisted_main_window;
    let close_effects = app.reduce(Message::CloseGeometryCollected {
        maximized: initial_geom.maximized,
        width: initial_geom.width,
        height: initial_geom.height,
    });
    let (zoom, width) = close_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::PersistIcedState {
                results_zoom_percent: Some(z),
                results_list_width_percent: Some(w),
                ..
            } => Some((z, w)),
            _ => None,
        })
        .expect("CloseGeometryCollected should emit PersistIcedState for zoom & split width");

    let outcome = UserSettings::commit_iced_state_transition(
        temp.path(),
        app.settings.revision(),
        UserSettingsUpdate::new()
            .with_iced_results_zoom_percent(zoom)
            .with_iced_results_list_width_percent(width),
    )
    .expect("commit_iced_state_transition should succeed");
    assert!(matches!(
        outcome,
        classic_user_settings_core::UserSettingsFrontendTransitionOutcome::Committed { .. }
    ));

    let reopened = UserSettings::open(temp.path());
    assert_eq!(reopened.frontend_state().iced().results_zoom_percent(), 120);
    assert_eq!(
        reopened
            .frontend_state()
            .iced()
            .results_list_width_percent(),
        44
    );
}
