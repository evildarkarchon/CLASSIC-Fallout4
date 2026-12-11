//! Standalone TUI integration tests for Crash Log Scan Run display content delivery,
//! line ordering, severity styling categories, and lifecycle cancellation boundaries.

use classic_scan_presentation::{DisplayLine, DisplaySegment, DisplaySeverity, render_run_result};
use classic_scanlog_core::scan_run::contract::{
    self, Cancellation, Configuration, Event, InfrastructureError, InfrastructureErrorStage,
    LogDisposition, ObserverFailurePolicy, Options, Request, RunResult,
};
use classic_scanlog_core::{
    CrashLogScanFacts, CrashLogScanRunStatus, StandardCrashLogScanSource,
    StandardUnsolvedLogsIntent, TargetedCrashLogScanSource,
};
use classic_shared_core::{GameId, get_runtime};
use classic_tui::PresentedLine;
use classic_tui::app::{App, AsyncMessage, LastScanRun, Overlay};
use classic_tui::theme;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::{TempDir, tempdir};

const MAIN_YAML: &str = r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.1.0"
  version_date: "2026-07-15"
  default_ignorefile: |
    CLASSIC_Ignore_Fallout4: []
CLASSIC_Interface:
  autoscan_text_Fallout4: "Autoscan Fallout 4"
catch_log_records:
  - LAND
exclude_log_records:
  - "(void*)"
"#;

const GAME_YAML: &str = r#"schema_version: "1.0"
Game_Info:
  XSE_Acronym: F4SE
  GameVersion: "1.10.163"
  GameVersionNEW: "1.10.984"
  CRASHGEN_LatestVer: "1.37.0"
  CRASHGEN_LogName: "Buffout 4"
  Main_Root_Name: Fallout4
Warnings_CRASHGEN:
  Warn_NOPlugins: "No plugins found"
  Warn_Outdated: Outdated
Crashlog_Plugins_Exclude: []
Crashlog_Records_Exclude: []
Crashlog_Error_Check: []
Crashlog_Stack_Check: []
Mods_CONF: []
Mods_CORE: []
Mods_FREQ: []
Mods_SOLU: []
"#;

const VALID_LOCAL_IGNORE: &str = "CLASSIC_Ignore_Fallout4: []\n";
const MALFORMED_LOCAL_IGNORE: &str = "CLASSIC_Ignore_Fallout4: [unterminated\n";

const VALID_CRASH_LOG: &str = r#"Fallout 4 v1.10.163
Buffout 4 v1.28.6

Unhandled exception "EXCEPTION_ACCESS_VIOLATION" at 0x7FF6EF4C3512 Fallout4.exe+0733512

[Compatibility]
Achievements: true
MemoryManager: false
F4EE: false

SYSTEM SPECS:
    OS: Microsoft Windows 11 Pro
    CPU: AMD Ryzen 7 7800X3D
    GPU #1: Nvidia RTX 4070

PROBABLE CALL STACK:
    [0] Fallout4.exe+0733512

MODULES:
    Fallout4.exe v1.10.163.0

PLUGINS:
    [00] Fallout4.esm
    [01] DLCRobot.esm
    [02] DLCworkshop01.esm
    [03] Unofficial Fallout 4 Patch.esp
"#;

#[derive(Clone, Copy, Eq, PartialEq)]
enum CancellationBoundary {
    BeforeDiscovery,
    OnFirstLogQueued,
    OnFirstLogStarted,
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent directory should be created");
    }
    fs::write(path, content).expect("fixture file should be written");
}

fn materialize_installation(local_ignore: &str) -> TempDir {
    let temp = tempdir().expect("isolated installation root should be created");
    write_file(
        &temp.path().join("CLASSIC Data/databases/CLASSIC Main.yaml"),
        MAIN_YAML,
    );
    write_file(
        &temp
            .path()
            .join("CLASSIC Data/databases/CLASSIC Fallout4.yaml"),
        GAME_YAML,
    );
    write_file(
        &temp.path().join("CLASSIC Data/CLASSIC Ignore.yaml"),
        local_ignore,
    );
    temp
}

fn configuration(root: &Path, max_concurrent: usize) -> Configuration {
    Configuration {
        installation_root: root.to_path_buf(),
        game: GameId::Fallout4,
        game_version: "auto".to_string(),
        options: Options::new(false, false),
        scan_facts: CrashLogScanFacts::default(),
        max_concurrent: Some(max_concurrent),
    }
}

fn execute_standard_happy_path() -> (TempDir, RunResult) {
    let temp = materialize_installation(VALID_LOCAL_IGNORE);
    for name in ["crash-01.log", "crash-02.log"] {
        write_file(
            &temp.path().join("Standard/Crash Logs").join(name),
            VALID_CRASH_LOG,
        );
    }
    fs::create_dir_all(temp.path().join("Documents")).expect("documents dir should be created");

    let request = Request::standard(
        configuration(temp.path(), 4),
        StandardCrashLogScanSource {
            base_directory: temp.path().join("Standard"),
            custom_scan_directory: None,
            configured_documents_root: Some(temp.path().join("Documents")),
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
    );
    let cancellation = Cancellation::new();
    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            None,
            ObserverFailurePolicy::ContinueRun,
        ))
        .expect("standard scan should succeed");
    assert_eq!(result.status, CrashLogScanRunStatus::Completed);
    (temp, result)
}

fn flatten_line(line: &DisplayLine) -> String {
    line.segments
        .iter()
        .map(|segment| match segment {
            DisplaySegment::Text(text) | DisplaySegment::Label(text) => (*text).to_string(),
            DisplaySegment::Count { value, noun } => format!("{value} {noun}"),
            DisplaySegment::Path(path) => path.display().to_string(),
            DisplaySegment::Name(name) | DisplaySegment::Emphasis(name) => name.clone(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn find_rendered_line_color(buffer: &Buffer, text: &str) -> Option<Color> {
    let symbols = text
        .chars()
        .take(72)
        .map(|value| value.to_string())
        .collect::<Vec<_>>();
    let area = buffer.area;
    if symbols.is_empty() || symbols.len() > usize::from(area.width) {
        return None;
    }
    let last_x = area.width - symbols.len() as u16;
    for y in area.y..area.y + area.height {
        for relative_x in 0..=last_x {
            let x = area.x + relative_x;
            if symbols
                .iter()
                .enumerate()
                .all(|(offset, symbol)| buffer[(x + offset as u16, y)].symbol() == symbol)
            {
                return Some(buffer[(x, y)].fg);
            }
        }
    }
    None
}

fn assert_rendered_severity_color(
    app: &mut App,
    overlay: Overlay,
    lines: &[PresentedLine],
    severity: DisplaySeverity,
) {
    let (line_index, line) = lines
        .iter()
        .enumerate()
        .find(|(_, line)| line.severity == severity)
        .unwrap_or_else(|| panic!("fixture omitted {severity:?} severity"));

    match overlay {
        Overlay::ScanSummary => app.scan_summary_scroll = line_index as u16,
        Overlay::LocalIgnoreRecovery => app.local_ignore_recovery_scroll = line_index as u16,
        other => panic!("unexpected overlay for severity assertion: {other:?}"),
    }
    app.active_overlay = Some(overlay);

    let backend = TestBackend::new(160, 60);
    let mut terminal = Terminal::new(backend).expect("test terminal should be created");
    terminal
        .draw(|frame| app.render(frame))
        .expect("overlay should draw");

    let rendered_fg = find_rendered_line_color(terminal.backend().buffer(), &line.text)
        .unwrap_or_else(|| panic!("rendered overlay omitted expected line {:?}", line.text));
    assert_eq!(
        rendered_fg,
        theme::severity_color(severity),
        "rendered foreground color for {severity:?} line {:?} should match theme palette",
        line.text
    );
}

#[test]
fn standard_scan_delivers_all_core_display_lines_in_order_with_typed_paths_and_counts() {
    let (_temp, result) = execute_standard_happy_path();
    let source = render_run_result(&result);
    assert!(
        !source.is_empty(),
        "a completed Standard scan must emit Display Content lines"
    );

    let mut app = App::new_for_testing();
    app.handle_async_message(AsyncMessage::ScanFinished(Box::new(Ok(result))));
    let delivered = app.scan_run_summary_lines();

    assert_eq!(
        delivered.len(),
        source.len(),
        "TUI must deliver every core Display Content line without dropping or inventing lines"
    );

    let mut saw_typed_path = false;
    let mut saw_typed_count = false;
    for (index, (presented, expected)) in delivered.iter().zip(source.iter()).enumerate() {
        assert_eq!(
            presented.severity, expected.severity,
            "line {index} lost core severity"
        );
        assert_eq!(
            presented.text,
            flatten_line(expected),
            "line {index} lost core wording, segment order, full path, or typed count"
        );
        for segment in &expected.segments {
            match segment {
                DisplaySegment::Path(path) => {
                    saw_typed_path = true;
                    assert!(
                        presented.text.contains(&path.display().to_string()),
                        "line {index} must retain full path segment"
                    );
                }
                DisplaySegment::Count { value, noun } => {
                    saw_typed_count = true;
                    assert!(
                        presented.text.contains(&format!("{value} {noun}")),
                        "line {index} must retain typed count segment"
                    );
                }
                _ => {}
            }
        }
    }

    assert!(
        saw_typed_path,
        "Standard scan should exercise Path segments"
    );
    assert!(
        saw_typed_count,
        "Standard scan should exercise Count segments"
    );
}

#[test]
fn scan_overlays_render_every_core_severity_category_with_theme_colors() {
    let (_standard_temp, standard_result) = execute_standard_happy_path();
    let mut standard_app = App::new_for_testing();
    standard_app.handle_async_message(AsyncMessage::ScanFinished(Box::new(Ok(standard_result))));
    let standard_lines = standard_app.scan_run_summary_lines();

    let recovery_temp = materialize_installation(MALFORMED_LOCAL_IGNORE);
    let recovery_log = recovery_temp.path().join("Recovery/crash.log");
    let missing_log = recovery_temp.path().join("Recovery/missing.log");
    write_file(&recovery_log, VALID_CRASH_LOG);
    let paused = get_runtime()
        .block_on(contract::execute(
            Request::targeted(
                configuration(recovery_temp.path(), 1),
                TargetedCrashLogScanSource {
                    inputs: vec![recovery_log, missing_log],
                },
            ),
            &Cancellation::new(),
            None,
            ObserverFailurePolicy::ContinueRun,
        ))
        .expect("malformed Local Ignore should pause");
    let mut recovery_app = App::new_for_testing();
    recovery_app.handle_async_message(AsyncMessage::ScanFinished(Box::new(Ok(paused))));
    let recovery_summary_lines = recovery_app.scan_run_summary_lines();
    let recovery_lines = recovery_app.local_ignore_recovery_lines();

    let mut failure_app = App::new_for_testing();
    failure_app.handle_async_message(AsyncMessage::ScanFinished(Box::new(Err(
        InfrastructureError {
            stage: InfrastructureErrorStage::Intake,
            message: "intake failed for severity check".to_string(),
            path: None,
            observer_delivery_failure: None,
        },
    ))));
    let failure_lines = failure_app.scan_run_summary_lines();

    assert_rendered_severity_color(
        &mut standard_app,
        Overlay::ScanSummary,
        &standard_lines,
        DisplaySeverity::Info,
    );
    assert_rendered_severity_color(
        &mut recovery_app,
        Overlay::ScanSummary,
        &recovery_summary_lines,
        DisplaySeverity::Notice,
    );
    assert_rendered_severity_color(
        &mut recovery_app,
        Overlay::LocalIgnoreRecovery,
        &recovery_lines,
        DisplaySeverity::Warning,
    );
    assert_rendered_severity_color(
        &mut failure_app,
        Overlay::ScanSummary,
        &failure_lines,
        DisplaySeverity::Failure,
    );
    assert_rendered_severity_color(
        &mut standard_app,
        Overlay::ScanSummary,
        &standard_lines,
        DisplaySeverity::Success,
    );
}

fn run_app_cancellation_boundary(boundary: CancellationBoundary) -> RunResult {
    let temp = materialize_installation(VALID_LOCAL_IGNORE);
    let logs: Vec<PathBuf> = [1, 2]
        .into_iter()
        .map(|ordinal| {
            let path = temp
                .path()
                .join(format!("Lifecycle/crash-cancel-{ordinal:02}.log"));
            write_file(&path, VALID_CRASH_LOG);
            path
        })
        .collect();

    let request = Request::targeted(
        configuration(temp.path(), 1),
        TargetedCrashLogScanSource { inputs: logs },
    );
    let cancellation = Cancellation::new();
    let mut app = App::new_for_testing();
    app.scan_in_progress = true;
    app.scan_cancellation = Some(cancellation.clone());

    let mut triggered = false;
    if boundary == CancellationBoundary::BeforeDiscovery {
        app.start_or_cancel_crash_scan();
        triggered = true;
    }

    let result = {
        let mut observer = |event: Event| {
            let trigger_now = !triggered
                && match boundary {
                    CancellationBoundary::BeforeDiscovery => false,
                    CancellationBoundary::OnFirstLogQueued => matches!(event, Event::LogQueued(_)),
                    CancellationBoundary::OnFirstLogStarted => {
                        matches!(event, Event::LogStarted(_))
                    }
                };
            app.handle_async_message(AsyncMessage::ScanEvent(event));
            if trigger_now {
                app.start_or_cancel_crash_scan();
                triggered = true;
            }
        };
        get_runtime()
            .block_on(contract::execute(
                request,
                &cancellation,
                Some(&mut observer),
                ObserverFailurePolicy::ContinueRun,
            ))
            .expect("cancellation should produce expected RunResult data")
    };

    assert!(triggered, "cancellation trigger should have fired");
    app.handle_async_message(AsyncMessage::ScanFinished(Box::new(Ok(result))));
    match app.last_scan_run {
        Some(LastScanRun::Run(retained)) => *retained,
        other => panic!("expected retained RunResult, got {other:?}"),
    }
}

#[test]
fn cancellation_at_before_discovery_queued_and_started_boundaries_flows_through_app() {
    let pre = run_app_cancellation_boundary(CancellationBoundary::BeforeDiscovery);
    assert_eq!(pre.status, CrashLogScanRunStatus::CancelledBeforeDiscovery);
    assert_eq!((pre.succeeded, pre.failed, pre.cancelled), (0, 0, 0));
    assert!(pre.logs.is_empty());

    let queued = run_app_cancellation_boundary(CancellationBoundary::OnFirstLogQueued);
    assert_eq!(queued.status, CrashLogScanRunStatus::Cancelled);
    assert_eq!(
        (queued.succeeded, queued.failed, queued.cancelled),
        (0, 0, 2)
    );
    assert_eq!(
        queued
            .logs
            .iter()
            .map(|log| log.disposition)
            .collect::<Vec<_>>(),
        vec![
            LogDisposition::CancelledBeforeStart,
            LogDisposition::CancelledBeforeStart,
        ]
    );

    let admitted = run_app_cancellation_boundary(CancellationBoundary::OnFirstLogStarted);
    assert_eq!(admitted.status, CrashLogScanRunStatus::Cancelled);
    assert_eq!(
        (admitted.succeeded, admitted.failed, admitted.cancelled),
        (1, 0, 1)
    );
    assert_eq!(
        admitted
            .logs
            .iter()
            .map(|log| log.disposition)
            .collect::<Vec<_>>(),
        vec![
            LogDisposition::Succeeded,
            LogDisposition::CancelledBeforeStart,
        ]
    );
}
