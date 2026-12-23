//! Pure in-memory unit tests for canonical `DisplayLine` plain-text and compact single-row
//! status/headline projections (ADR-0035).

use std::path::PathBuf;

use crate::{
    DisplayLine, DisplaySegment, DisplaySeverity, format_event_status, format_headline,
    format_lines_plain, format_segments_plain, render_event, render_infrastructure_error,
    render_local_ignore_recovery, render_resume_error, render_run_result,
};
use classic_scanlog_core::scan_run::contract::{
    Event, InfrastructureError, InfrastructureErrorStage, LogDisposition, LogEvent, LogResult,
    ResumeError, RunResult, RunStatus, SettledRunResult,
};
use classic_scanlog_core::{
    CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource, CrashLogScanRejectedInput,
    ScanProgressPhase,
};

use DisplaySegment::{Count, Emphasis, Label, Name, Path, Text};
use DisplaySeverity::{Info, Notice, Success, Warning};

#[test]
fn plain_text_renders_all_six_segment_kinds_in_order_with_untruncated_paths_and_exact_casing() {
    let line = DisplayLine {
        severity: Info,
        segments: vec![
            Text("processed"),
            Label("succeeded"),
            Count {
                value: 1,
                noun: "crash log",
            },
            Path(PathBuf::from("C:/Games/Fallout 4/Crash Logs/crash-01.log")),
            Name("Fallout4".to_string()),
            Emphasis("verified".to_string()),
        ],
    };

    assert_eq!(
        line.plain_text(),
        "processed succeeded 1 crash log C:/Games/Fallout 4/Crash Logs/crash-01.log Fallout4 verified"
    );
    assert_eq!(
        format_segments_plain(&line.segments),
        "processed succeeded 1 crash log C:/Games/Fallout 4/Crash Logs/crash-01.log Fallout4 verified"
    );
}

#[test]
fn plain_text_skips_empty_segment_payloads_without_leading_trailing_or_doubled_spaces() {
    let segments = vec![
        Text(""),
        Label(""),
        Text("Lead:"),
        Name(String::new()),
        Emphasis(String::new()),
        Path(PathBuf::new()),
        Count {
            value: 3,
            noun: "logs",
        },
        Text(""),
        Emphasis("detail".to_string()),
        Label(""),
        Path(PathBuf::new()),
    ];

    let line = DisplayLine {
        severity: Warning,
        segments: segments.clone(),
    };

    assert_eq!(format_segments_plain(&segments), "Lead: 3 logs detail");
    assert_eq!(line.plain_text(), "Lead: 3 logs detail");

    let all_empty = DisplayLine {
        severity: Info,
        segments: vec![
            Text(""),
            Label(""),
            Name(String::new()),
            Emphasis(String::new()),
            Path(PathBuf::new()),
        ],
    };
    assert_eq!(all_empty.plain_text(), "");
}

#[test]
fn format_lines_plain_joins_lines_with_newlines_and_handles_empty_slice() {
    assert_eq!(format_lines_plain(&[]), "");

    let lines = vec![
        DisplayLine {
            severity: Success,
            segments: vec![
                Label("completed"),
                Text("-"),
                Count {
                    value: 2,
                    noun: "logs",
                },
                Text("scanned"),
            ],
        },
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("Path:"),
                Path(PathBuf::from("C:/CLASSIC/Crash Logs/crash-1.log")),
            ],
        },
    ];

    assert_eq!(
        format_lines_plain(&lines),
        "completed - 2 logs scanned\nPath: C:/CLASSIC/Crash Logs/crash-1.log"
    );
}

#[test]
fn status_text_shortens_paths_to_filename_and_sentence_cases_leading_character() {
    let line = DisplayLine {
        severity: Info,
        segments: vec![
            Label("analyzing"),
            Path(PathBuf::from("C:/CLASSIC/Crash Logs/crash-2026-01.log")),
            Text("-"),
            Emphasis("1".to_string()),
            Text("of"),
            Count {
                value: 4,
                noun: "logs",
            },
        ],
    };

    assert_eq!(
        line.status_text(),
        "Analyzing crash-2026-01.log - 1 of 4 logs"
    );

    let unicode = DisplayLine {
        severity: Info,
        segments: vec![Emphasis("über scan".to_string())],
    };
    assert_eq!(unicode.status_text(), "Über scan");

    let empty = DisplayLine {
        severity: Info,
        segments: vec![Text(""), Path(PathBuf::new())],
    };
    assert_eq!(empty.status_text(), "");
}

#[test]
fn status_text_falls_back_to_full_path_when_file_name_is_absent_or_empty() {
    for raw in ["/", "C:/", ".."] {
        let line = DisplayLine {
            severity: Info,
            segments: vec![Text("scanning"), Path(PathBuf::from(raw))],
        };
        let status = line.status_text();
        assert_eq!(status, format!("Scanning {raw}"));
        assert!(
            !status.contains("unknown"),
            "compact projection must fall back to full path rather than \"unknown\": {status}"
        );
    }

    let empty_path_line = DisplayLine {
        severity: Info,
        segments: vec![Text("scanning"), Path(PathBuf::new()), Text("now")],
    };
    assert_eq!(empty_path_line.status_text(), "Scanning now");
}

#[test]
fn format_event_status_and_format_headline_cover_single_multi_and_empty_lines() {
    assert_eq!(format_event_status(&[]), "");
    assert_eq!(format_headline(&[]), "");

    let lines = vec![
        DisplayLine {
            severity: Info,
            segments: vec![
                Label("completed"),
                Text("at"),
                Path(PathBuf::from("C:/Logs/crash-1.log")),
            ],
        },
        DisplayLine {
            severity: Notice,
            segments: vec![Text(""), Text("extra detail"), Text("")],
        },
    ];

    assert_eq!(format_headline(&lines), "Completed at crash-1.log");
    assert_eq!(
        format_event_status(&lines),
        "Completed at crash-1.log - extra detail"
    );

    // An empty intermediate line must not produce stray " - " separators.
    let with_empty_line = vec![
        DisplayLine {
            severity: Info,
            segments: vec![Text("")],
        },
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("discovered"),
                Count {
                    value: 1,
                    noun: "log",
                },
            ],
        },
    ];
    assert_eq!(format_event_status(&with_empty_line), "Discovered 1 log");
}

#[test]
fn projections_work_across_real_rendered_scan_presentation_outputs() {
    let log = LogEvent {
        discovery_index: 0,
        crash_log: PathBuf::from("C:/CLASSIC/Crash Logs/crash-live.log"),
        completed: 0,
        total: 2,
    };
    let phase_lines = render_event(&Event::LogPhase {
        log: log.clone(),
        phase: ScanProgressPhase::Analyze,
    });
    assert_eq!(
        format_event_status(&phase_lines),
        "Analyzing crash-live.log - 1 of 2 logs"
    );
    assert_eq!(
        format_lines_plain(&phase_lines),
        "analyzing C:/CLASSIC/Crash Logs/crash-live.log - 1 of 2 logs"
    );

    let discovery_lines = render_event(&Event::DiscoveryCompleted(CrashLogScanDiscoveryResult {
        source: CrashLogScanDiscoverySource::Targeted,
        accepted_logs: vec![PathBuf::from("C:/CLASSIC/Crash Logs/crash-live.log")],
        rejected_inputs: vec![CrashLogScanRejectedInput {
            path: PathBuf::from("C:/picked/readme.txt"),
            reason: "unsupported".to_string(),
        }],
        searched_locations: Vec::new(),
    }));
    assert_eq!(
        format_event_status(&discovery_lines),
        "Discovered 1 crash log - Rejected 1 targeted input"
    );

    let run = RunResult::from(SettledRunResult {
        status: RunStatus::Completed,
        discovery: None,
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: None,
        message: None,
        total: 1,
        succeeded: 1,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: vec![LogResult {
            discovery_index: 0,
            crash_log: PathBuf::from("C:/CLASSIC/Crash Logs/crash-live.log"),
            autoscan_report: Some(PathBuf::from(
                "C:/CLASSIC/Crash Logs/crash-live-AUTOSCAN.md",
            )),
            disposition: LogDisposition::Succeeded,
            failures: Vec::new(),
            message: None,
            moved_to_unsolved_logs: false,
            processing_time_us: 0,
            processing_time_ms: 0,
            formid_count: 0,
            plugin_count: 0,
            suspect_count: 0,
        }],
        observer_delivery_failure: None,
    });
    let run_lines = render_run_result(&run);
    assert_eq!(format_headline(&run_lines), "Completed - 1 log scanned");
    assert_eq!(run_lines[0].plain_text(), "completed - 1 log scanned");
    assert!(
        format_lines_plain(&run_lines).contains("C:/CLASSIC/Crash Logs/crash-live-AUTOSCAN.md")
    );

    let infra = InfrastructureError {
        stage: InfrastructureErrorStage::FormIdDatabaseAccess,
        message: "database locked".to_string(),
        path: Some(PathBuf::from("C:/CLASSIC/databases/Fallout4.db")),
        observer_delivery_failure: None,
    };
    let infra_lines = render_infrastructure_error(&infra);
    assert_eq!(
        format_headline(&infra_lines),
        "Crash Log Scan Run failed during FormID database access - database locked"
    );
    assert_eq!(
        format_lines_plain(&infra_lines),
        "Crash Log Scan Run failed during FormID database access - database locked\nPath: C:/CLASSIC/databases/Fallout4.db"
    );

    let resume_lines = render_resume_error(&ResumeError::ContinuationConsumed);
    assert_eq!(
        format_headline(&resume_lines),
        "Crash Log Scan recovery failed - this recovery decision was already applied"
    );

    let prompt = render_local_ignore_recovery(None, Some(2));
    assert_eq!(
        format_segments_plain(&prompt.decisions[0].description),
        "Scan now with an empty ignore list. Your malformed Local Ignore file is left exactly as it is, and this choice applies to this scan only."
    );
}
