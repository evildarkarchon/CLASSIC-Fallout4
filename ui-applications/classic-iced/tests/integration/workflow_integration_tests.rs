//! Core-backed async workflow integration tests running on `classic_shared_core::get_runtime()`.
//!
//! Exercises:
//! - End-to-end streamed Crash Log Scan Run (`run_crash_log_scan_stream` -> `App::reduce`),
//! - Malformed Local Ignore pause -> `take_pending_recovery` -> `Cancel` (`settle(None)`) without
//!   mutating malformed Local Ignore YAML, plus single-use `.take()` guard,
//! - Malformed Local Ignore pause -> `ProceedWithoutIgnore` and `ResetToDefault` settlements,
//! - Pre-cancelled pause auto-settling with `None` without opening the modal,
//! - Core-backed `run_game_setup_scan_and_write_report` writing
//!   `<Installation Root>/Game Setup Reports/GameFiles-*.md`.

use std::path::{Path, PathBuf};

use classic_iced::app::{App, Effect};
use classic_iced::message::Message;
use classic_iced::shell::modals::ActiveModal;
use classic_iced::shell::state::Workspace;
use classic_iced::shell::workflow::commit_user_settings_update_blocking;
use classic_iced::workspaces::backups::{
    self, BackupOperation,
    workflow::{execute_backup_operation, open_backups_dir_blocking, query_all_backup_infos},
};
use classic_iced::workspaces::papyrus::{self, PapyrusMonitorStatus, PapyrusWindowSize};
use classic_iced::workspaces::results::{
    self,
    workflow::{delete_report_blocking, load_and_normalize_report_blocking},
};
use classic_iced::workspaces::scan::{
    self, ActiveScanKind, CrashLogScanStreamEvent, OneShot,
    game_files::run_game_files_scan_and_write_report,
    workflow::{run_crash_log_scan_stream, settle_pending_recovery_stream},
};
use classic_resource_core::{BackupType, OpenBackupsDir, resolve_open_backups_dir};
use classic_scan_launch::{CrashLogScanIntent, CrashLogScanLaunchOverrides};
use classic_scanlog_core::PapyrusMonitor;
use classic_scanlog_core::scan_run::contract::{
    Cancellation, CrashLogScanRunStatus, LocalIgnoreRecoveryDecision,
};
use classic_shared_core::get_runtime;
use classic_user_settings_core::{
    FrontendStateTransition, IcedStateTransition, UserSettings,
    UserSettingsFrontendTransitionOutcome, UserSettingsUpdate, UserSettingsUpdatePreview,
    prepare_interactive_startup,
};
use futures::StreamExt as _;
use iced::window;
use tempfile::TempDir;

const FIXTURE_CRASH_LOG: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/crash_log_scan_run/valid-crash.log"
));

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

    let _ = prepare_interactive_startup(root);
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
    app.scan.state.targeted_queue.push(crash_log.clone());

    let start_effects = app.reduce(Message::Scan(scan::Message::StartCrashLogScan));
    let (classic_root, intent, overrides) = start_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Scan(scan::Effect::RunCrashLogScan {
                classic_root,
                intent,
                overrides,
            }) => Some((classic_root, intent, overrides)),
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
        app.reduce(Message::Scan(scan::Message::CrashLogScanStream(ev)));
    }

    assert_eq!(app.scan.active_scan_kind(), ActiveScanKind::Idle);
    assert!(!app.is_scan_or_recovery_active());
    assert!(app.scan.state.progress_tracker.progress_percent() >= 100.0);
    assert_eq!(app.session_new_reports_count(), 1);
    assert_eq!(app.scan.latest_report_paths().len(), 1);
    assert!(app.scan.latest_report_paths()[0].exists());
    assert!(app.scan.latest_scan_summary().is_some());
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
    app.scan.state.targeted_queue.push(crash_log);
    let start_effects = app.reduce(Message::Scan(scan::Message::StartCrashLogScan));
    let (classic_root, intent, overrides) = start_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Scan(scan::Effect::RunCrashLogScan {
                classic_root,
                intent,
                overrides,
            }) => Some((classic_root, intent, overrides)),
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
        app.reduce(Message::Scan(scan::Message::CrashLogScanStream(ev)));
    }

    assert_eq!(
        app.scan.active_scan_kind(),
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
        vec![Effect::Scan(scan::Effect::SettleLocalIgnoreRecovery {
            decision: None
        })]
    );
    assert!(!app.has_pending_recovery());

    // A second settlement attempt is a no-op because `.take()` already consumed the continuation
    assert!(
        app.reduce(Message::Scan(scan::Message::SettleLocalIgnoreRecovery(
            None
        )))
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
        app.reduce(Message::Scan(scan::Message::CrashLogScanStream(ev)));
    }

    assert_eq!(app.scan.active_scan_kind(), ActiveScanKind::Idle);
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
    let effects = app.reduce(Message::Scan(scan::Message::CrashLogScanStream(
        CrashLogScanStreamEvent::RecoveryRequired {
            pending: OneShot::new(pending),
            run_message: None,
        },
    )));

    assert!(
        app.active_modal.is_none(),
        "pre-cancelled recovery must not open the recovery modal"
    );
    assert_eq!(
        effects,
        vec![Effect::Scan(scan::Effect::SettleLocalIgnoreRecovery {
            decision: None
        })]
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
    app.scan.state.targeted_queue.push(crash_log);
    let start_effects = app.reduce(Message::Scan(scan::Message::StartCrashLogScan));
    let (classic_root, intent, overrides) = start_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Scan(scan::Effect::RunCrashLogScan {
                classic_root,
                intent,
                overrides,
            }) => Some((classic_root, intent, overrides)),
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
        app.reduce(Message::Scan(scan::Message::CrashLogScanStream(ev)));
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
        vec![Effect::Scan(scan::Effect::SettleLocalIgnoreRecovery {
            decision: None
        })]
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
        final_effects.extend(app.reduce(Message::Scan(scan::Message::CrashLogScanStream(ev))));
    }

    assert_eq!(final_effects, vec![Effect::CollectCloseGeometry(id)]);
    assert_eq!(std::fs::read_to_string(&ignore_path).unwrap(), malformed);
}

#[test]
fn game_files_scan_writes_autoscan_report_and_atomic_setup_path_commit_persists() {
    let temp = TempDir::new().expect("temp dir");
    let initial = prepare_interactive_startup(temp.path()).settings;

    let game_dir = temp.path().join("FakeGame");
    let docs_dir = temp.path().join("FakeDocs");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();

    // Atomic UserSettings commit for Game Setup Intake paths via the shared workflow builder
    let setup = initial.game_setup_settings();
    let update = classic_scangame_core::build_accepted_game_setup_paths_update(
        setup.managed_game(),
        setup.game_version_selection().as_str(),
        Some(&game_dir),
        Some(&docs_dir),
        setup.game_executable().map(std::path::Path::new),
    );
    let committed = commit_user_settings_update_blocking(temp.path(), &initial, update)
        .into_simple_result()
        .expect("atomic Game Setup Intake commit should succeed");

    assert_eq!(
        committed.game_setup_settings().game_root(),
        Some(game_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        committed.game_setup_settings().game_executable(),
        Some(game_dir.join("Fallout4.exe").to_string_lossy().as_ref())
    );
    assert_eq!(
        committed.game_setup_settings().documents_root(),
        Some(docs_dir.to_string_lossy().as_ref())
    );

    // Run Game Files scan + report write on shared Tokio runtime
    let display = get_runtime().block_on(run_game_files_scan_and_write_report(
        temp.path().to_path_buf(),
        committed.game_setup_settings().clone(),
    ));

    assert!(display.report_written, "error: {:?}", display.write_error);
    let report_path = display.report_path.as_ref().expect("report path");
    let report_filename = display.report_filename.as_deref().expect("report filename");
    assert!(report_path.exists());
    assert!(report_filename.starts_with("GameFiles-"));
    assert!(report_filename.ends_with(".md"));
    assert!(!report_filename.ends_with("-AUTOSCAN.md"));
    assert_eq!(
        report_path.parent(),
        Some(temp.path().join("Game Setup Reports").as_path())
    );
    assert!(display.headline.starts_with("Game Setup scan completed: "));
    assert!(display.report_body.contains("Game Setup Intake:"));
    assert!(!display.report_body.starts_with("# Game Files Scan Report"));
    let on_disk = std::fs::read_to_string(report_path).unwrap();
    assert!(on_disk.contains("# Game Files Scan Report"));
}

#[test]
fn game_files_scan_reports_non_compliant_unpacked_dds_and_ba2_dx10_textures() {
    use classic_scangame_core::test_support::{
        SyntheticBa2Entry, build_ba2_dx10, build_dds_header,
    };

    let temp = TempDir::new().expect("temp dir");
    let game_dir = temp.path().join("FakeGame");
    let docs_dir = temp.path().join("FakeDocs");
    let textures_dir = game_dir.join("Data").join("Textures").join("props");
    std::fs::create_dir_all(&textures_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::write(game_dir.join("Fallout4.exe"), b"stub").unwrap();
    std::fs::write(
        textures_dir.join("valid_rect.dds"),
        build_dds_header(1024, 512, false),
    )
    .unwrap();
    std::fs::write(
        textures_dir.join("bad_mod2.dds"),
        build_dds_header(1022, 512, false),
    )
    .unwrap();
    std::fs::write(
        game_dir.join("Data").join("Mod - Textures.ba2"),
        build_ba2_dx10(
            7,
            &[
                SyntheticBa2Entry {
                    name: r"textures\mod\ok_square.dds",
                    width: 1024,
                    height: 1024,
                    chunk_count: 1,
                },
                SyntheticBa2Entry {
                    name: r"textures\mod\bad_both.dds",
                    width: 1023,
                    height: 511,
                    chunk_count: 1,
                },
            ],
            true,
        ),
    )
    .unwrap();

    let initial = prepare_interactive_startup(temp.path()).settings;
    let setup = initial.game_setup_settings();
    let update = classic_scangame_core::build_accepted_game_setup_paths_update(
        setup.managed_game(),
        setup.game_version_selection().as_str(),
        Some(&game_dir),
        Some(&docs_dir),
        None,
    );
    let committed = commit_user_settings_update_blocking(temp.path(), &initial, update)
        .into_simple_result()
        .expect("commit should succeed");

    let display = get_runtime().block_on(run_game_files_scan_and_write_report(
        temp.path().to_path_buf(),
        committed.game_setup_settings().clone(),
    ));

    assert!(display.report_written, "error: {:?}", display.write_error);
    assert!(display.failed_checks >= 1);
    assert!(display.requires_attention);
    assert!(display.report_body.contains("[failed] texture_dimensions:"));
    let on_disk = std::fs::read_to_string(display.report_path.as_ref().unwrap()).unwrap();
    assert!(on_disk.contains("# Game Files Scan Report"));
    assert!(on_disk.contains("[failed] texture_dimensions:"));
    assert!(on_disk.contains("Data/Textures/props/bad_mod2.dds (1022x512"));
    assert!(on_disk.contains("Data/Mod - Textures.ba2 :: textures/mod/bad_both.dds (1023x511"));
    assert!(!on_disk.contains("valid_rect.dds"));
    assert!(!on_disk.contains("ok_square.dds"));
}

#[test]
fn results_discovery_normalization_deletion_and_close_time_ui_iced_persistence_workflow() {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;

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

    let mut app = App::new_for_testing(temp.path().to_path_buf(), settings);
    app.results.catalog.add_extra_directory(custom_dir.clone());

    let run_refresh = |app: &mut App| {
        let effects = app.reduce(Message::Results(results::Message::Refresh));
        let plan = effects
            .into_iter()
            .find_map(|e| match e {
                Effect::Results(results::Effect::DiscoverReports(plan)) => Some(plan),
                _ => None,
            })
            .expect("Refresh should emit DiscoverReports");
        app.reduce(Message::Results(results::Message::Discovered(
            plan.execute(),
        )));
    };

    // 1. Initial discovery seeds baseline (pre-existing report is NOT NEW).
    run_refresh(&mut app);
    assert_eq!(app.results.catalog.entries().len(), 1);
    assert_eq!(
        app.results.catalog.entries()[0].filename,
        "crash-2026-01-01-09-00-00-AUTOSCAN.md"
    );
    assert_eq!(app.session_new_reports_count(), 0);
    assert!(!app.results.is_report_new(&old_report));

    // 2. Write a new Windows-1252 Autoscan Report in custom_dir -> watcher/refresh marks it NEW.
    let new_report = custom_dir.join("crash-2026-06-15-18-45-00-AUTOSCAN.md");
    let mut w1252 = Vec::new();
    w1252.extend_from_slice(b"    -----\n### New Report\n* **SUSPECTS DETECTED!** *\nModder");
    w1252.push(0x92);
    w1252.extend_from_slice(b"s note\n");
    std::fs::write(&new_report, &w1252).unwrap();

    run_refresh(&mut app);
    assert_eq!(app.results.catalog.entries().len(), 2);
    assert_eq!(app.session_new_reports_count(), 1);
    assert!(app.results.is_report_new(&new_report));

    // 3. Selecting the new report marks it read, loads & normalizes it cleanly.
    let select_effects = app.reduce(Message::Results(results::Message::SelectReport(
        new_report.clone(),
    )));
    assert_eq!(app.session_new_reports_count(), 0);
    assert!(!app.results.is_report_new(&new_report));

    let load_gen = select_effects
        .iter()
        .find_map(|e| match e {
            Effect::Results(results::Effect::LoadReport { path, generation })
                if path == &new_report =>
            {
                Some(*generation)
            }
            _ => None,
        })
        .expect("selecting report should emit LoadReport");

    let normalized = load_and_normalize_report_blocking(&new_report)
        .expect("Windows-1252 report should load and normalize");
    assert!(normalized.contains("-----\n\n### New Report"));
    assert!(normalized.contains("**SUSPECTS DETECTED!**"));
    assert!(normalized.contains("Modder\u{2019}s note"));

    app.reduce(Message::Results(results::Message::ReportLoaded {
        generation: load_gen,
        path: new_report.clone(),
        result: Ok(normalized.clone()),
    }));
    assert_eq!(app.results.loaded_raw_markdown(), Some(normalized.as_str()));

    // 4. Permanent Delete removes file on disk and selects adjacent remaining report.
    delete_report_blocking(&new_report).expect("delete_report_blocking should remove file");
    assert!(!new_report.exists());
    app.reduce(Message::Results(results::Message::ReportDeleted {
        path: new_report,
        result: Ok(()),
    }));
    assert_eq!(app.results.selected_path.as_ref(), Some(&old_report));

    // 5. Close-time UI.iced persistence saves results_zoom_percent and results_list_width_percent
    //    and reloads cleanly on reopen without touching other settings.
    app.reduce(Message::Results(results::Message::ZoomIn));
    app.reduce(Message::Results(results::Message::ZoomIn));
    app.reduce(Message::Results(results::Message::SplitResized(44)));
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
                transition:
                    IcedStateTransition {
                        results_zoom_percent: Some(z),
                        results_list_width_percent: Some(w),
                        ..
                    },
                ..
            } => Some((z, w)),
            _ => None,
        })
        .expect("CloseGeometryCollected should emit PersistIcedState for zoom & split width");

    let outcome = UserSettings::commit_frontend_state_transition(
        temp.path(),
        app.settings.revision(),
        FrontendStateTransition::Iced(IcedStateTransition {
            results_zoom_percent: Some(zoom),
            results_list_width_percent: Some(width),
            ..IcedStateTransition::default()
        }),
    )
    .expect("commit_frontend_state_transition should succeed");
    let UserSettingsFrontendTransitionOutcome::Committed { settings: reopened } = outcome else {
        panic!("expected Committed outcome, got {outcome:?}");
    };
    assert_eq!(reopened.frontend_state().iced().results_zoom_percent(), 120);
    assert_eq!(
        reopened
            .frontend_state()
            .iced()
            .results_list_width_percent(),
        44
    );
}

#[test]
fn backups_end_to_end_create_restore_remove_and_open_backups_dir_resolution() {
    let temp = TempDir::new().expect("temp dir");
    let initial = prepare_interactive_startup(temp.path()).settings;

    let game_dir = temp.path().join("Fallout4");
    std::fs::create_dir_all(&game_dir).unwrap();
    let xse_file = game_dir.join("f4se_1_10_163.dll");
    std::fs::write(&xse_file, b"v1-f4se-payload").unwrap();

    // Configure game_root via UserSettings
    let UserSettingsUpdatePreview::Accepted(accepted) = initial.preview_update(
        UserSettingsUpdate::new().with_game_root(Some(game_dir.display().to_string())),
    ) else {
        panic!("expected accepted game_root update");
    };
    accepted.commit(temp.path()).unwrap();

    let settings = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), settings);

    // Entering Backups triggers RefreshBackupStatuses -> queries all 4 targets via BackupManager
    let enter_effects = app.reduce(Message::NavigateTo(Workspace::Backups));
    let (root, refresh_gen) = enter_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Backups(backups::Effect::RefreshStatuses {
                game_root,
                generation,
            }) => Some((game_root, generation)),
            _ => None,
        })
        .expect("RefreshBackupStatuses expected");

    let initial_snaps = get_runtime().block_on(query_all_backup_infos(root.clone()));
    app.reduce(Message::Backups(backups::Message::Refreshed {
        generation: refresh_gen,
        snapshots: initial_snaps,
    }));
    assert!(!app.backups.exists(BackupType::XSE));

    // First-time Create runs directly and backs up f4se_1_10_163.dll
    let create_effects = app.reduce(Message::Backups(backups::Message::RequestCreate(
        BackupType::XSE,
    )));
    assert!(matches!(
        create_effects.as_slice(),
        [Effect::Backups(backups::Effect::RunOperation {
            backup_type: BackupType::XSE,
            kind: BackupOperation::Create,
            ..
        })]
    ));
    let created = get_runtime().block_on(execute_backup_operation(
        root.clone(),
        BackupType::XSE,
        BackupOperation::Create,
    ));
    assert!(created.result.is_ok());
    app.reduce(Message::Backups(backups::Message::OperationFinished(
        created,
    )));
    assert!(app.backups.exists(BackupType::XSE));

    // Mutate file on disk, then confirm Restore modal and execute Restore
    std::fs::write(&xse_file, b"modified-by-user").unwrap();
    assert!(
        app.reduce(Message::Backups(backups::Message::RequestRestore(
            BackupType::XSE
        )))
        .is_empty()
    );
    let restore_effects = app.reduce(Message::ConfirmDecisionModal);
    assert!(matches!(
        restore_effects.as_slice(),
        [Effect::Backups(backups::Effect::RunOperation {
            backup_type: BackupType::XSE,
            kind: BackupOperation::Restore,
            ..
        })]
    ));
    let restored = get_runtime().block_on(execute_backup_operation(
        root.clone(),
        BackupType::XSE,
        BackupOperation::Restore,
    ));
    assert!(restored.result.is_ok());
    app.reduce(Message::Backups(backups::Message::OperationFinished(
        restored,
    )));
    assert_eq!(std::fs::read(&xse_file).unwrap(), b"v1-f4se-payload");

    // Confirm Remove modal and execute Remove
    assert!(
        app.reduce(Message::Backups(backups::Message::RequestRemove(
            BackupType::XSE
        )))
        .is_empty()
    );
    let _ = app.reduce(Message::ConfirmDecisionModal);
    let removed = get_runtime().block_on(execute_backup_operation(
        root,
        BackupType::XSE,
        BackupOperation::Remove,
    ));
    assert!(removed.result.is_ok());
    app.reduce(Message::Backups(backups::Message::OperationFinished(
        removed,
    )));
    assert!(!app.backups.exists(BackupType::XSE));

    // Verify resolve_open_backups_dir resolves `<game_root>/CLASSIC_Backups` and respects None when unset
    let resolved = resolve_open_backups_dir(Some(&game_dir), Some(temp.path()));
    assert_eq!(
        resolved,
        Some(OpenBackupsDir::GameBackups(
            game_dir.join("CLASSIC_Backups")
        ))
    );
    assert_eq!(resolve_open_backups_dir(None, Some(temp.path())), None);
    let _ = open_backups_dir_blocking; // confirm blocking helper is exported and callable
}

#[test]
fn papyrus_monitor_end_to_end_waiting_attach_rotation_and_ui_iced_persistence() {
    use std::io::Write as _;

    let temp = TempDir::new().expect("temp dir");
    let initial = prepare_interactive_startup(temp.path()).settings;

    let docs_dir = temp.path().join("Documents");
    let script_logs = docs_dir.join("Logs").join("Script");
    std::fs::create_dir_all(&script_logs).unwrap();
    let papyrus_log = script_logs.join("Papyrus.0.log");

    // Configure documents_root via UserSettings
    let UserSettingsUpdatePreview::Accepted(accepted) = initial.preview_update(
        UserSettingsUpdate::new().with_documents_root(Some(docs_dir.display().to_string())),
    ) else {
        panic!("expected accepted documents_root update");
    };
    accepted.commit(temp.path()).unwrap();

    let settings = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), settings);

    // Open detached Papyrus Monitor window before Papyrus.0.log exists
    let open_effects = app.reduce(Message::Papyrus(papyrus::Message::OpenOrFocus));
    assert!(matches!(
        open_effects.as_slice(),
        [Effect::Papyrus(papyrus::Effect::OpenWindow {
            width: 420,
            height: 360
        })]
    ));
    let papyrus_id = window::Id::unique();
    app.reduce(Message::Papyrus(papyrus::Message::WindowOpened(papyrus_id)));
    let poll_path = app
        .papyrus
        .active_poll_path()
        .expect("Papyrus poll path should resolve from documents_root");
    assert_eq!(poll_path, papyrus_log);

    // Drive real PapyrusMonitor against filesystem
    let mut monitor = PapyrusMonitor::new(poll_path);
    if let Some(ev) = monitor.poll_once() {
        app.reduce(Message::Papyrus(papyrus::Message::PollEvent(ev)));
    }
    assert!(matches!(
        app.papyrus.status,
        PapyrusMonitorStatus::Waiting { .. }
    ));

    // Create Papyrus.0.log -> auto-attaches and parses lines
    std::fs::write(
        &papyrus_log,
        "[12/12/2026 - 08:00:00PM] Dumping Stacks\n\
         [12/12/2026 - 08:00:01PM] warning: script lag\n",
    )
    .unwrap();
    let ev = monitor.poll_once().expect("should emit Attached");
    app.reduce(Message::Papyrus(papyrus::Message::PollEvent(ev)));
    assert_eq!(app.papyrus.stats.dumps, 1);
    assert_eq!(app.papyrus.stats.warnings, 1);
    assert!(matches!(
        app.papyrus.status,
        PapyrusMonitorStatus::Monitoring {
            rotated_notice: false,
            ..
        }
    ));

    // Append new lines -> Updated
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&papyrus_log)
            .unwrap();
        writeln!(f, "[12/12/2026 - 08:00:02PM] Dumping Stack").unwrap();
        writeln!(f, "[12/12/2026 - 08:00:03PM] error: broken quest").unwrap();
    }
    let ev2 = monitor.poll_once().expect("should emit Updated");
    app.reduce(Message::Papyrus(papyrus::Message::PollEvent(ev2)));
    assert_eq!(app.papyrus.stats.stacks, 1);
    assert_eq!(app.papyrus.stats.errors, 1);
    assert_eq!(app.papyrus.stats.lines_processed, 4);

    // Truncate / rotate -> Rotated with reset counters
    std::fs::write(&papyrus_log, "[12/12/2026 - 08:05:00PM] error: restart\n").unwrap();
    let ev3 = monitor.poll_once().expect("should emit Rotated");
    app.reduce(Message::Papyrus(papyrus::Message::PollEvent(ev3)));
    assert_eq!(app.papyrus.stats.dumps, 0);
    assert_eq!(app.papyrus.stats.errors, 1);
    assert!(matches!(
        app.papyrus.status,
        PapyrusMonitorStatus::Monitoring {
            rotated_notice: true,
            ..
        }
    ));

    // Close Papyrus window with resized dimensions -> persists UI.iced.papyrus_window on disk
    let _ = app.reduce(Message::WindowCloseRequested(papyrus_id));
    let close_effects = app.reduce(Message::Papyrus(papyrus::Message::CloseGeometryCollected {
        window_id: papyrus_id,
        width: 480,
        height: 400,
    }));
    let persisted_size = close_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Papyrus(papyrus::Effect::PersistWindowSize { size, .. }) => Some(size),
            _ => None,
        })
        .expect("Papyrus window close must emit PersistWindowSize when resized");
    assert_eq!(
        persisted_size,
        PapyrusWindowSize {
            width: 480,
            height: 400
        }
    );

    let outcome = UserSettings::commit_frontend_state_transition(
        temp.path(),
        app.settings.revision(),
        FrontendStateTransition::Iced(IcedStateTransition {
            papyrus_window: Some((persisted_size.width, persisted_size.height)),
            ..IcedStateTransition::default()
        }),
    )
    .expect("commit_frontend_state_transition for papyrus_window should succeed");
    let UserSettingsFrontendTransitionOutcome::Committed { settings: reopened } = outcome else {
        panic!("expected Committed outcome, got {outcome:?}");
    };
    assert_eq!(
        reopened.frontend_state().iced().papyrus_window().width(),
        480
    );
    assert_eq!(
        reopened.frontend_state().iced().papyrus_window().height(),
        400
    );
}
