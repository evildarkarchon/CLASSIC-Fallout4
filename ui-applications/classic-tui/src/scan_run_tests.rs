use super::{
    CANCEL_RECOVERY_CHOICE, LocalIgnoreRecoveryPrompt, PresentedLine, TerminalPresentation,
    describe_local_ignore_recovery, format_error, format_event, format_result, format_resume_error,
    join_presented,
};
use classic_config_core::YamlDataContentIdentity;
use classic_scan_presentation::{
    DisplayLine, DisplaySegment, RecoveryDecisionDescription, ScanProgressTracker, render_event,
    render_infrastructure_error, render_local_ignore_recovery, render_resume_error,
    render_run_result, render_setup_result,
};
use classic_scanlog_core::scan_run::contract::{
    Configuration, Event, InfrastructureError, InfrastructureErrorStage,
    LocalIgnoreRecoveryDecision, LocalIgnoreResetConflictError,
    LocalIgnoreResetDurabilityUnknownError, LocalIgnoreResetFailure, LocalIgnoreResetFailureStage,
    LogDisposition, LogEvent, LogFailure, LogFailureStage, LogResult, Options, Request,
    ResumeError, RunResult, SettledRunResult,
};
use classic_scanlog_core::{
    CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource, CrashLogScanFacts,
    CrashLogScanRejectedInput, CrashLogScanRunStatus, CrashLogScanSetupResult, GameSetupCheck,
    ScanProgressPhase, TargetedCrashLogScanSource,
};
use classic_shared_core::GameId;
use classic_shared_core::get_runtime;
use classic_vocabulary::Vocabulary;
use std::path::PathBuf;

const VALID_CRASH_LOG: &str =
    include_str!("../../../business-logic/classic-scanlog-core/benches/fixtures/crash-0DB9300.log");

/// Builds an executable request configuration from the tracked scan-run YAML corpus.
fn executable_configuration(max_concurrent: usize) -> Configuration {
    let fixture_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/crash_log_scan_run")
        .canonicalize()
        .expect("scan-run fixture root should resolve");

    Configuration {
        installation_root: fixture_root,
        game: GameId::Fallout4,
        game_version: "Original".to_string(),
        options: Options::new(false, false),
        scan_facts: CrashLogScanFacts::default(),
        max_concurrent: Some(max_concurrent),
    }
}

/// Independent test oracle for sentence-casing a Display Label on the status row.
fn expected_sentence_case(label: &str) -> String {
    let mut characters = label.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
        None => String::new(),
    }
}

/// Concatenates one display line's segments the way the adapter contract requires.
///
/// Written out here rather than reused from the module under test on purpose: an assertion that
/// called the same helper the code calls would pass no matter what that helper did. This is the
/// contract stated a second time, in a place a rewrite of the first cannot reach.
fn expected_text(line: &DisplayLine) -> String {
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

/// Asserts that presented lines carry core's lines, in order, with neither words nor order changed.
///
/// `presented` may be longer than `rendered`: [`format_result`] groups the FCX Mode setup
/// projection in after the rendered lines, and that projection is deliberately still this
/// frontend's. What must hold is that every line core produced arrives unrewritten, in core's
/// order, at the front.
fn assert_renders_core_lines(presented: &[PresentedLine], rendered: &[DisplayLine]) {
    assert!(
        presented.len() >= rendered.len(),
        "every core line must reach the overlay: {} presented, {} rendered",
        presented.len(),
        rendered.len()
    );
    for (index, line) in rendered.iter().enumerate() {
        assert_eq!(
            presented[index].text,
            expected_text(line),
            "line {index} was reworded or its segments reordered"
        );
        assert_eq!(
            presented[index].severity, line.severity,
            "line {index} lost the severity core gave it"
        );
    }
}

/// Returns the overlay body as one plain-text block.
fn details_of(presentation: &TerminalPresentation) -> String {
    join_presented(&presentation.details)
}

fn log_result(index: usize, name: &str, disposition: LogDisposition) -> LogResult {
    LogResult {
        discovery_index: index,
        crash_log: PathBuf::from(format!("C:/Crash Logs/{name}")),
        autoscan_report: (disposition == LogDisposition::Succeeded)
            .then(|| PathBuf::from(format!("C:/Crash Logs/{name}-AUTOSCAN.md"))),
        disposition,
        failures: Vec::new(),
        message: None,
        moved_to_unsolved_logs: false,
        processing_time_us: 1_000,
        processing_time_ms: 1,
        formid_count: 1,
        plugin_count: 2,
        suspect_count: 3,
    }
}

/// Builds a mixed-outcome result rich enough to exercise every segment kind a run emits.
fn mixed_outcome_result() -> RunResult {
    let succeeded = log_result(0, "first.log", LogDisposition::Succeeded);
    let mut failed = log_result(1, "second.log", LogDisposition::Failed);
    failed.failures = vec![
        LogFailure {
            stage: LogFailureStage::Analysis,
            message: "analysis failed".to_string(),
        },
        LogFailure {
            stage: LogFailureStage::ReportWrite,
            message: "report write failed".to_string(),
        },
    ];
    let cancelled = log_result(2, "third.log", LogDisposition::CancelledBeforeStart);

    RunResult::from(SettledRunResult {
        status: CrashLogScanRunStatus::Completed,
        discovery: Some(CrashLogScanDiscoveryResult {
            source: CrashLogScanDiscoverySource::Targeted,
            accepted_logs: vec![
                succeeded.crash_log.clone(),
                failed.crash_log.clone(),
                cancelled.crash_log.clone(),
            ],
            rejected_inputs: vec![CrashLogScanRejectedInput {
                path: PathBuf::from("C:/Selected/not-a-log.txt"),
                reason: "unsupported file".to_string(),
            }],
            searched_locations: vec![PathBuf::from("C:/Selected")],
        }),
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: Some(2),
        message: None,
        total: 3,
        succeeded: 1,
        failed: 1,
        unsolved: 0,
        cancelled: 1,
        logs: vec![succeeded, failed, cancelled],
        observer_delivery_failure: None,
    })
}

// ---------------------------------------------------------------------------
// Renderer conformance
//
// These do not pin wording. Wording is pinned once, in `classic-scan-presentation`, and asserting
// it again here would mean one rewording produced two diffs and two chances to disagree — the drift
// this consolidation removes, reintroduced in the test layer. What these prove is narrower: that
// the TUI renders what it was handed rather than rewriting it.
// ---------------------------------------------------------------------------

#[test]
fn a_run_result_renders_cores_lines_in_cores_order() {
    let result = mixed_outcome_result();

    assert_renders_core_lines(&format_result(&result).details, &render_run_result(&result));
}

#[test]
fn an_infrastructure_error_renders_cores_lines_in_cores_order() {
    let error = InfrastructureError {
        stage: InfrastructureErrorStage::Intake,
        message: "intake could not be prepared".to_string(),
        path: Some(PathBuf::from("C:/CLASSIC/CLASSIC Data")),
        observer_delivery_failure: None,
    };

    assert_renders_core_lines(
        &format_error(&error).details,
        &render_infrastructure_error(&error),
    );
}

/// Covers every resume failure category, because each renders a different line shape.
#[test]
fn every_resume_failure_renders_cores_lines_in_cores_order() {
    let identity = YamlDataContentIdentity::from_bytes(b"malformed");
    let errors = [
        ResumeError::ContinuationConsumed,
        ResumeError::LocalIgnoreResetConflict(LocalIgnoreResetConflictError {
            expected_identity: identity.clone(),
            actual_identity: Some(YamlDataContentIdentity::from_bytes(b"repaired")),
            backup_path: Some(PathBuf::from(
                "C:/CLASSIC/CLASSIC Backup/CLASSIC Ignore.yaml",
            )),
        }),
        // The removed-file conflict is a distinct branch: an absent current identity is a refusal
        // to overwrite rather than a failed write, and it renders its own line.
        ResumeError::LocalIgnoreResetConflict(LocalIgnoreResetConflictError {
            expected_identity: identity.clone(),
            actual_identity: None,
            backup_path: None,
        }),
        ResumeError::LocalIgnoreResetBackupFailure(LocalIgnoreResetFailure {
            path: PathBuf::from("C:/CLASSIC/CLASSIC Backup"),
            stage: None,
            message: "backup directory could not be created".to_string(),
        }),
        ResumeError::LocalIgnoreResetReplacementFailure(LocalIgnoreResetFailure {
            path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"),
            stage: Some(LocalIgnoreResetFailureStage::Publish),
            message: "staged replacement could not be published".to_string(),
        }),
        ResumeError::LocalIgnoreResetDurabilityUnknown(Box::new(
            LocalIgnoreResetDurabilityUnknownError {
                path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"),
                backup_path: PathBuf::from("C:/CLASSIC/CLASSIC Backup/CLASSIC Ignore.yaml"),
                malformed_identity: identity.clone(),
                backup_identity: identity.clone(),
                replacement_identity: YamlDataContentIdentity::from_bytes(b"defaults"),
                message: "directory durability could not be confirmed".to_string(),
            },
        )),
        ResumeError::Infrastructure(InfrastructureError {
            stage: InfrastructureErrorStage::Intake,
            message: "intake could not be prepared".to_string(),
            path: Some(PathBuf::from("C:/CLASSIC/CLASSIC Data")),
            observer_delivery_failure: None,
        }),
    ];

    for error in errors {
        assert_renders_core_lines(
            &format_resume_error(&error).details,
            &render_resume_error(&error),
        );
    }
}

#[test]
fn an_event_renders_cores_lines_in_cores_order() {
    let event = Event::DiscoveryCompleted(CrashLogScanDiscoveryResult {
        source: CrashLogScanDiscoverySource::Targeted,
        accepted_logs: vec![PathBuf::from("C:/Crash Logs/crash-01.log")],
        rejected_inputs: vec![CrashLogScanRejectedInput {
            path: PathBuf::from("C:/Selected/readme.txt"),
            reason: "unsupported file".to_string(),
        }],
        searched_locations: vec![PathBuf::from("C:/Selected")],
    });

    // A discovery that rejected an input renders two lines. The status line is one row, so it
    // groups them — but in core's order, and with neither line reworded.
    let rendered = render_event(&event);
    assert_eq!(
        rendered.len(),
        2,
        "this fixture must exercise the two-line shape"
    );
    // Compared case-insensitively rather than by slicing the first character off, because the
    // status row is sentence-cased and a byte slice would panic the day that character is not
    // one byte wide.
    let mut tracker = ScanProgressTracker::new();
    let status = format_event(&event, &mut tracker).status.to_lowercase();
    let accepted = status
        .find(&expected_text(&rendered[0]).to_lowercase())
        .expect("the acceptance line must reach the status row");
    let rejected = status
        .find(&expected_text(&rendered[1]).to_lowercase())
        .expect("the rejection line must reach the status row");
    assert!(
        accepted < rejected,
        "the status row must keep core's line order: {status}"
    );
}

/// Verifies a count reaches the user with the noun core already agreed with its value.
///
/// The point of the assertion is the *pair*: a run of one Crash Log and a run of two are rendered
/// through the same code path, so a frontend that re-derived the noun — or reused a `plural` helper
/// with its arguments the wrong way round — fails one half or the other.
#[test]
fn a_count_prints_the_noun_core_resolved_for_its_value() {
    // Assigned rather than struct-updated: a run result's continuation is private, so no
    // literal outside the core crate can name or copy it.
    let mut one = mixed_outcome_result();
    one.logs = vec![log_result(0, "only.log", LogDisposition::Succeeded)];
    one.total = 1;
    one.succeeded = 1;
    let singular = details_of(&format_result(&one));
    assert!(
        singular.contains("1 log") && !singular.contains("1 logs"),
        "a single Crash Log must not read as a plural: {singular}"
    );

    let many = details_of(&format_result(&mixed_outcome_result()));
    assert!(
        many.contains("3 logs"),
        "a three-log run must read as a plural: {many}"
    );

    // Structural half: every count core emitted reaches the overlay as its value then its noun,
    // with nothing between them and no other form of the word substituted.
    for line in render_run_result(&one) {
        for segment in &line.segments {
            if let DisplaySegment::Count { value, noun } = segment {
                assert!(
                    singular.contains(&format!("{value} {noun}")),
                    "a count reached the overlay without core's noun: {value} {noun}"
                );
            }
        }
    }
}

/// Verifies the two path treatments are the deliberate Display Layout split they claim to be.
#[test]
fn a_path_is_whole_in_the_overlay_and_shortened_in_the_status_row() {
    let result = mixed_outcome_result();
    let presentation = format_result(&result);

    assert!(
        details_of(&presentation).contains("C:/Crash Logs/first.log"),
        "the overlay must keep the whole path a frontend would link to"
    );

    let event = Event::LogStarted(LogEvent {
        discovery_index: 0,
        crash_log: PathBuf::from("C:/Crash Logs/crash-01.log"),
        completed: 0,
        total: 2,
    });
    let mut tracker = ScanProgressTracker::new();
    let status = format_event(&event, &mut tracker).status;
    assert!(
        status.contains("crash-01.log") && !status.contains("C:/Crash Logs/crash-01.log"),
        "one absolute path fills the status row; it is shortened there: {status}"
    );
}

/// Verifies a path without a final filename component falls back to the full path rather than
/// printing `"unknown"`, and empty segment payloads never introduce stray spaces.
#[test]
fn path_without_file_name_falls_back_to_full_path_instead_of_unknown() {
    for raw in ["/", "C:/", ".."] {
        let event = Event::LogStarted(LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from(raw),
            completed: 0,
            total: 1,
        });
        let mut tracker = ScanProgressTracker::new();
        let status = format_event(&event, &mut tracker).status;
        assert!(
            status.contains(&format!("Scanning {raw} - 1 of 1 log")),
            "status row must fall back to full path `{raw}`, got: {status}"
        );
        assert!(
            !status.contains("unknown"),
            "status row must never fall back to \"unknown\": {status}"
        );
    }

    let line_with_empty = DisplayLine {
        severity: classic_scan_presentation::DisplaySeverity::Info,
        segments: vec![
            DisplaySegment::Text(""),
            DisplaySegment::Text("scanning"),
            DisplaySegment::Emphasis(String::new()),
            DisplaySegment::Path(PathBuf::from("/")),
            DisplaySegment::Text(""),
        ],
    };
    let status = super::format_status_line(&line_with_empty);
    assert_eq!(status.text, "Scanning /");
}

/// Verifies severity is mapped rather than reworded, and that failures are distinguishable.
#[test]
fn severity_reaches_the_frontend_without_changing_a_word() {
    let result = mixed_outcome_result();
    let presentation = format_result(&result);
    let rendered = render_run_result(&result);

    // The per-log lines carry the three dispositions, so a mixed run exercises the whole range a
    // terminal result can produce.
    let severities: Vec<_> = presentation
        .details
        .iter()
        .take(rendered.len())
        .map(|line| line.severity)
        .collect();
    assert!(
        severities.contains(&classic_scan_presentation::DisplaySeverity::Failure),
        "a failed Crash Log must reach the frontend marked as a failure"
    );
    assert!(
        severities.contains(&classic_scan_presentation::DisplaySeverity::Success),
        "a succeeded Crash Log must reach the frontend marked as a success"
    );

    // Colour is this frontend's answer to severity, and it is the only thing that differs between
    // a failure line and a success line: the words are core's either way.
    assert_ne!(
        crate::theme::severity_color(classic_scan_presentation::DisplaySeverity::Failure),
        crate::theme::severity_color(classic_scan_presentation::DisplaySeverity::Success),
        "a failure must be distinguishable from a success without rewording either"
    );
}

/// Verifies FCX Mode setup lines are rendered via `render_setup_result` after core run lines,
/// preserving exact text and severities and never duplicating `rendered_report`.
#[test]
fn setup_display_lines_are_rendered_through_core_without_raw_markdown_report() {
    let mut result = mixed_outcome_result();
    let setup = CrashLogScanSetupResult {
        status: classic_scanlog_core::GameSetupIntakeStatus::ActionRequired,
        checks: vec![GameSetupCheck {
            kind: classic_scanlog_core::GameSetupCheckKind::GamePath,
            state: classic_scanlog_core::GameSetupCheckState::Failed,
            message: "Game root is missing".to_string(),
            details: vec!["Expected Fallout4.exe".to_string()],
        }],
        path_updates: Vec::new(),
        configuration_issues: Vec::new(),
        actions: vec![classic_scanlog_core::GameSetupRequiredAction::ChooseGamePath],
        fatal_errors: Vec::new(),
        message: Some("Configure paths before scanning".to_string()),
        rendered_report: "# Duplicate Raw Markdown Setup Report".to_string(),
    };
    let expected_run = render_run_result(&result);
    let expected_setup = render_setup_result(&setup);
    result.setup = Some(setup);

    let presentation = format_result(&result);
    let expected_all: Vec<_> = expected_run.into_iter().chain(expected_setup).collect();
    assert_eq!(presentation.details.len(), expected_all.len());
    assert_renders_core_lines(&presentation.details, &expected_all);

    let details = details_of(&presentation);
    assert!(
        !details.contains("Duplicate Raw Markdown Setup Report"),
        "raw markdown rendered_report must never be duplicated into TUI setup details: {details}"
    );
}

// ---------------------------------------------------------------------------
// Display Layout the TUI still owns
// ---------------------------------------------------------------------------

/// Verifies `format_event` drives core's `ScanProgressTracker` through the canonical lifecycle.
#[test]
fn event_progress_weighting_advances_the_gauge_by_lifecycle_step() {
    let first_log = PathBuf::from("C:/Crash Logs/crash-01.log");
    let second_log = PathBuf::from("C:/Crash Logs/crash-02.log");
    let log = |index, path: &PathBuf, completed| LogEvent {
        discovery_index: index,
        crash_log: path.clone(),
        completed,
        total: 2,
    };
    let mut tracker = ScanProgressTracker::new();
    let cases = [
        (
            Event::DiscoveryCompleted(CrashLogScanDiscoveryResult {
                source: CrashLogScanDiscoverySource::Targeted,
                accepted_logs: vec![first_log.clone(), second_log.clone()],
                rejected_inputs: Vec::new(),
                searched_locations: vec![PathBuf::from("C:/Selected")],
            }),
            0.0,
        ),
        (
            Event::EffectiveConcurrencySelected {
                effective_concurrency: 2,
            },
            0.0,
        ),
        (Event::LogQueued(log(0, &first_log, 0)), 0.0),
        (Event::LogStarted(log(0, &first_log, 0)), 4.0),
        (
            Event::LogPhase {
                log: log(0, &first_log, 0),
                phase: ScanProgressPhase::Analyze,
            },
            41.0,
        ),
        (
            Event::LogFinished {
                log: log(0, &first_log, 1),
                disposition: LogDisposition::Succeeded,
            },
            50.0,
        ),
        (
            Event::LogFinished {
                log: log(1, &second_log, 2),
                disposition: LogDisposition::Succeeded,
            },
            100.0,
        ),
    ];

    for (event, expected_percent) in cases {
        assert_eq!(format_event(&event, &mut tracker).percent, expected_percent);
    }
}

/// Verifies only log-scoped events lead their status row with a percentage.
///
/// A discovery and a concurrency selection report no completed work, so a percentage beside them
/// would claim progress the run has not made.
#[test]
fn only_log_scoped_events_lead_the_status_row_with_progress() {
    let mut tracker = ScanProgressTracker::new();
    let log_event = Event::LogStarted(LogEvent {
        discovery_index: 0,
        crash_log: PathBuf::from("C:/Crash Logs/crash-01.log"),
        completed: 0,
        total: 2,
    });
    assert!(
        format_event(&log_event, &mut tracker)
            .status
            .starts_with("4% - ")
    );

    let concurrency = Event::EffectiveConcurrencySelected {
        effective_concurrency: 2,
    };
    let status = format_event(&concurrency, &mut tracker).status;
    assert!(
        !status.contains('%'),
        "a concurrency selection reports no progress: {status}"
    );
}

/// Verifies a status row opens on a capital, which is this frontend's sentence position.
///
/// Core labels a phase as a lower-case participle precisely so a frontend can place it anywhere;
/// upper-casing it here is a capitalization rule, not a second copy of the word.
#[test]
fn the_status_row_is_sentence_cased() {
    let mut tracker = ScanProgressTracker::new();
    let status = format_event(
        &Event::LogPhase {
            log: LogEvent {
                discovery_index: 0,
                crash_log: PathBuf::from("C:/Crash Logs/crash-01.log"),
                completed: 0,
                total: 2,
            },
            phase: ScanProgressPhase::Analyze,
        },
        &mut tracker,
    )
    .status;

    assert!(status.contains(&expected_sentence_case(ScanProgressPhase::Analyze.label())));
}

/// Verifies the gauge reports completed work rather than discovered work.
#[test]
fn a_terminal_result_reports_completed_work_as_its_percentage() {
    // Two of three logs reached a terminal outcome; the third was never started.
    assert_eq!(
        format_result(&mixed_outcome_result()).percent,
        (2.0_f64 / 3.0) * 100.0
    );

    let empty = RunResult::from(SettledRunResult {
        status: CrashLogScanRunStatus::CancelledBeforeDiscovery,
        discovery: None,
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: None,
        message: None,
        total: 0,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    });
    assert_eq!(format_result(&empty).percent, 0.0);
    assert_eq!(format_error(&intake_error()).percent, 0.0);
    assert_eq!(
        format_resume_error(&ResumeError::ContinuationConsumed).percent,
        0.0
    );
}

fn intake_error() -> InfrastructureError {
    InfrastructureError {
        stage: InfrastructureErrorStage::Intake,
        message: "the run could not continue".to_string(),
        path: None,
        observer_delivery_failure: None,
    }
}

/// Verifies the per-log lines stay in discovery order, which is the order core emits them in.
#[test]
fn per_log_lines_stay_in_discovery_order() {
    let details = details_of(&format_result(&mixed_outcome_result()));
    let first = details.find("C:/Crash Logs/first.log").unwrap();
    let second = details.find("C:/Crash Logs/second.log").unwrap();
    let third = details.find("C:/Crash Logs/third.log").unwrap();

    assert!(first < second && second < third);
}

// ---------------------------------------------------------------------------
// Display Label audit, runtime half
// ---------------------------------------------------------------------------

/// Verifies every scan progress phase reaches the user as its core Display Label.
///
/// Exhaustive rather than sampled, for the reason the single-phase case above is not enough: that
/// case pins `Analyze` alone, so the four participles this frontend used to keep in a table of its
/// own could have been replaced by three wrong words and one right one without the suite noticing.
///
/// Derived from the core rather than from a literal table, so a pass means agreement with the
/// owning crate instead of a matching restatement of it. The negative half asserts the Vocabulary
/// Token is absent: a progress line reading `analyze crash-01.log` would be an identifier standing
/// in for prose.
#[test]
fn every_scan_progress_phase_renders_its_display_label() {
    for phase in <ScanProgressPhase as Vocabulary>::VARIANTS.iter().copied() {
        let mut tracker = ScanProgressTracker::new();
        let presentation = format_event(
            &Event::LogPhase {
                log: LogEvent {
                    discovery_index: 0,
                    crash_log: PathBuf::from("C:/Crash Logs/crash-01.log"),
                    completed: 0,
                    total: 2,
                },
                phase,
            },
            &mut tracker,
        );

        // Sentence-initial in the status line, which is this frontend's capitalization rule rather
        // than part of the phase's name. Calling `sentence_case` rather than reimplementing it
        // keeps that rule single-sourced for the same reason the words themselves are.
        let expected = expected_sentence_case(phase.label());
        assert!(
            presentation.status.contains(&expected),
            "the status line for {phase:?} should name the Display Label: {}",
            presentation.status
        );
        assert!(
            !presentation.status.contains(Vocabulary::as_str(phase)),
            "the status line for {phase:?} still carries its Vocabulary Token: {}",
            presentation.status
        );
    }
}

/// Verifies every infrastructure stage reaches the user as prose rather than as its identifier.
///
/// Exhaustive over `VARIANTS` and derived from the core rather than from a literal table. The
/// negative half is what carries the weight: for the three stages whose two forms differ it asserts
/// the Vocabulary Token is *absent*, because a frontend printing `formid_database_access`
/// mid-sentence is leaking an identifier into a message meant to be read.
#[test]
fn every_infrastructure_stage_renders_its_display_label() {
    for stage in <InfrastructureErrorStage as Vocabulary>::VARIANTS
        .iter()
        .copied()
    {
        let presentation = format_error(&InfrastructureError {
            stage,
            message: "the run could not continue".to_string(),
            path: None,
            observer_delivery_failure: None,
        });
        let details = details_of(&presentation);

        let label = stage.label();
        assert!(
            presentation.status.contains(label),
            "the status line for {stage:?} should name the Display Label: {}",
            presentation.status
        );
        assert!(
            details.contains(label),
            "the overlay for {stage:?} should name the Display Label: {details}"
        );

        let token = Vocabulary::as_str(stage);
        if token != label {
            assert!(
                !presentation.status.contains(token),
                "the status line for {stage:?} still carries the token `{token}`: {}",
                presentation.status
            );
            assert!(
                !details.contains(token),
                "the overlay for {stage:?} still carries the token `{token}`: {details}"
            );
        }
    }
}

/// Verifies every terminal run status reaches the user as prose rather than as its identifier.
///
/// This is the site the shared runtime audit deferred `CrashLogScanRunStatus` for. The detail block
/// used to open on `Run status: <token>`; the status line used to be a sentence this frontend wrote
/// per variant. Both are now one Display Label inside a segment core owns.
#[test]
fn every_terminal_run_status_renders_its_display_label() {
    for status in <CrashLogScanRunStatus as Vocabulary>::VARIANTS
        .iter()
        .copied()
    {
        let mut result = mixed_outcome_result();
        result.status = status;
        let presentation = format_result(&result);
        let details = details_of(&presentation);

        let label = status.label();
        assert!(
            presentation.status.contains(&expected_sentence_case(label)),
            "the status line for {status:?} should name the Display Label: {}",
            presentation.status
        );

        // Scoped to the tokens a substring search can actually distinguish from prose. `Cancelled`
        // spells its token `cancelled` and its label `cancelled after discovery`, so the token is a
        // prefix of its own label and searching for it can only ever find the label. An underscore
        // is the shape that cannot appear in a sentence, which is exactly the leak worth catching:
        // a user reading `local_ignore_recovery_required` is reading an identifier.
        let token = Vocabulary::as_str(status);
        if token.contains('_') {
            assert!(
                !details.contains(token),
                "the overlay for {status:?} still carries the token `{token}`: {details}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Local Ignore recovery prompt
//
// Still this frontend's prose: the recovery prompt renderer lands with the gated recovery phase.
// ---------------------------------------------------------------------------

/// Renders the prompt a pending recovery for `result` would carry.
///
/// A pending recovery cannot be fabricated, so these layout tests render its prompt the way the
/// presentation crate does when it bundles one: from the paused run's Installed YAML Data.
fn recovery_prompt_for(result: &RunResult) -> classic_scan_presentation::RecoveryPrompt {
    render_local_ignore_recovery(
        result.installed_yaml_data.as_ref(),
        result
            .discovery
            .as_ref()
            .map(|discovery| discovery.accepted_logs.len()),
    )
}

/// Builds a paused-run projection carrying retained discovery but no fabricated continuation.
fn paused_recovery_result(message: Option<&str>) -> RunResult {
    RunResult::from(SettledRunResult {
        status: CrashLogScanRunStatus::LocalIgnoreRecoveryRequired,
        discovery: Some(CrashLogScanDiscoveryResult {
            source: CrashLogScanDiscoverySource::Standard,
            accepted_logs: vec![
                PathBuf::from("C:/Crash Logs/crash-one.log"),
                PathBuf::from("C:/Crash Logs/crash-two.log"),
            ],
            rejected_inputs: Vec::new(),
            searched_locations: vec![PathBuf::from("C:/Crash Logs")],
        }),
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: None,
        message: message.map(str::to_string),
        total: 2,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    })
}

/// Verifies the recovery overlay offers both Rust-defined decisions and a non-mutating cancel.
///
/// The decision wording is asserted against `render_local_ignore_recovery` rather than restated
/// here, so this pins that the overlay *renders core* rather than re-pinning sentences the
/// presentation crate already pins once. What is restated is only what stays this frontend's own:
/// the bracketed keys and the cancel line.
#[test]
fn recovery_prompt_offers_both_decisions_and_a_non_mutating_cancel() {
    let result = paused_recovery_result(Some("Local Ignore recovery is required"));

    let core = recovery_prompt_for(&result);
    let prompt = describe_local_ignore_recovery(&result, &core);
    let text = join_presented(&prompt.overlay_lines());

    assert_eq!(
        prompt.message.as_deref(),
        Some("Local Ignore recovery is required")
    );
    assert!(text.contains("Retained discovery: 2 crash logs will be scanned once you decide."));
    assert!(!text.contains("Outcomes:"));
    assert!(!text.contains("Searched:"));
    assert!(text.contains(CANCEL_RECOVERY_CHOICE));

    assert_eq!(core.decisions.len(), 2);
    for description in &core.decisions {
        assert!(
            description.available,
            "a run that reported no Installed YAML Data withdraws nothing"
        );
        // The label and every word of the description come from core; only the key is the TUI's.
        assert!(
            text.contains(description.label),
            "the overlay must name the decision as core does: {}",
            description.label
        );
        for segment in &description.description {
            let DisplaySegment::Text(sentence) = segment else {
                panic!("a decision description is fixed core-owned prose: {segment:?}");
            };
            assert!(
                text.contains(sentence),
                "the overlay must state what the decision does, in core's words: {sentence}"
            );
        }
    }
    assert!(text.contains("[P] Proceed Without Ignore"));
    assert!(text.contains("[R] Reset To Default"));
}

/// Verifies the recovery overlay carries core's focused context below the choices, not the full run.
#[test]
fn recovery_prompt_carries_focused_context_lines_below_choices() {
    let result = paused_recovery_result(Some("Local Ignore recovery is required"));
    let mut core = recovery_prompt_for(&result);
    core.context_lines = vec![classic_scan_presentation::DisplayLine {
        severity: classic_scan_presentation::DisplaySeverity::Info,
        segments: vec![DisplaySegment::Text("Installed YAML Data")],
    }];
    let prompt = describe_local_ignore_recovery(&result, &core);

    assert_renders_core_lines(&prompt.context_lines, &core.context_lines);
    assert_renders_core_lines(&prompt.prompt_lines, &core.lines);
    // The focused context sits below the choices, because a choice the user cannot see is not a
    // choice they were offered and every line here wraps.
    let text = join_presented(&prompt.overlay_lines());
    assert!(text.find(CANCEL_RECOVERY_CHOICE) < text.find(&prompt.context_lines[0].text));
    assert!(!text.contains("Outcomes:"));
    assert!(!text.contains("Searched:"));
}

/// Verifies an unavailable Reset To Default is withheld from the overlay and from the key map.
///
/// Constructed directly rather than through `describe_local_ignore_recovery`, because
/// `InspectedYamlDataFile` exposes no public constructor and a paused-run fixture therefore cannot
/// carry Installed YAML Data. The presentation rule is what changed, so that is what is pinned.
///
/// Both halves are asserted together on purpose. The overlay and the key map now read the same
/// `available` field on the same description, and this is the test that would fail if one of them
/// ever went back to reading a fact of its own.
#[test]
fn recovery_prompt_omits_reset_when_the_contract_says_it_cannot_succeed() {
    let prompt = LocalIgnoreRecoveryPrompt {
        message: Some("Local Ignore recovery is required".to_string()),
        context_lines: Vec::new(),
        prompt_lines: Vec::from([PresentedLine {
            severity: classic_scan_presentation::DisplaySeverity::Notice,
            text: "Reset To Default is unavailable: the selected Main YAML Data retains no usable \
                   default Local Ignore to publish."
                .to_string(),
        }]),
        decisions: Vec::from([
            RecoveryDecisionDescription {
                decision: LocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
                label: "Proceed Without Ignore",
                description: Vec::from([DisplaySegment::Text(
                    "Scan now with an empty ignore list.",
                )]),
                available: true,
            },
            RecoveryDecisionDescription {
                decision: LocalIgnoreRecoveryDecision::ResetToDefault,
                label: "Reset To Default",
                description: Vec::from([DisplaySegment::Text("Back up your malformed file.")]),
                available: false,
            },
        ]),
    };

    let text = join_presented(&prompt.overlay_lines());

    assert!(text.contains("[P] Proceed Without Ignore"));
    assert!(text.contains(CANCEL_RECOVERY_CHOICE));
    assert!(
        !text.contains("[R] Reset To Default"),
        "an impossible choice must not be advertised, got:\n{text}"
    );
    assert!(
        text.contains("Reset To Default is unavailable"),
        "the omission must be explained rather than left as a silent gap, got:\n{text}"
    );
    assert!(
        !prompt.decision_available(LocalIgnoreRecoveryDecision::ResetToDefault),
        "the key map must be gated on the same description the overlay drew from"
    );
    assert!(prompt.decision_available(LocalIgnoreRecoveryDecision::ProceedWithoutIgnore));
}

/// Verifies a paused run without a Rust message still explains why a decision is needed.
///
/// When `result.message` is absent, the status row falls back to core's first prompt line rather
/// than a locally invented fallback sentence.
#[test]
fn recovery_prompt_explains_a_paused_run_that_carried_no_message() {
    let result = paused_recovery_result(None);
    let core = recovery_prompt_for(&result);
    let prompt = describe_local_ignore_recovery(&result, &core);

    assert_eq!(prompt.message, None);
    let status = prompt.status_line();
    assert_eq!(status, prompt.prompt_lines[0].text);
    let text = join_presented(&prompt.overlay_lines());
    assert!(
        text.contains(&prompt.prompt_lines[0].text),
        "the overlay must open on core's pause statement: {text}"
    );
}

/// Verifies the overlay opens on core's question and restates nothing of its own above it.
///
/// The headline this frontend used to write is gone. What opens the body now is core's own prompt
/// line, which is not a fourth copy of the pause: it is the one wording every frontend shows, and
/// it is the only one that frames the question. What this pins is that the frontend adds nothing
/// ahead of it — a locally written headline reappearing above core's is the regression.
#[test]
fn recovery_prompt_does_not_restate_the_run_message_above_the_choices() {
    let result = paused_recovery_result(Some("Local Ignore recovery is required"));
    let core = recovery_prompt_for(&result);
    let prompt = describe_local_ignore_recovery(&result, &core);
    let lines = prompt.overlay_lines();

    assert!(!core.lines.is_empty());
    assert_renders_core_lines(&lines[..core.lines.len()], &core.lines);
    let before_choices = lines
        .iter()
        .take_while(|line| !line.text.starts_with("[P] "))
        .filter(|line| line.text.contains("Local Ignore recovery is required"))
        .count();
    assert_eq!(
        before_choices, 0,
        "the run message must not be restated above the choices"
    );
}

// ---------------------------------------------------------------------------
// End-to-end through the real contract
// ---------------------------------------------------------------------------

#[test]
fn public_contract_cancellation_before_and_after_discovery_flows_through_tui_projection() {
    let temp = tempfile::tempdir().expect("tempdir should succeed");
    let target = temp.path().join("crash-selected.log");
    std::fs::write(&target, VALID_CRASH_LOG).expect("fixture log should be written");

    let before_cancellation = classic_scanlog_core::scan_run::contract::Cancellation::new();
    before_cancellation.cancel();
    let before_request = Request::targeted(
        executable_configuration(1),
        TargetedCrashLogScanSource {
            inputs: vec![target.clone()],
        },
    );
    let before = get_runtime()
        .block_on(classic_scanlog_core::scan_run::contract::execute(
            before_request,
            &before_cancellation,
            None,
            classic_scanlog_core::scan_run::contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("pre-discovery cancellation should be expected result data");

    assert_eq!(
        before.status,
        CrashLogScanRunStatus::CancelledBeforeDiscovery
    );
    assert!(before.discovery.is_none());
    assert_renders_core_lines(&format_result(&before).details, &render_run_result(&before));

    let after_cancellation = classic_scanlog_core::scan_run::contract::Cancellation::new();
    let observer_cancellation = after_cancellation.clone();
    let after_request = Request::targeted(
        executable_configuration(1),
        TargetedCrashLogScanSource {
            inputs: vec![target.clone()],
        },
    );
    let mut event_statuses = Vec::new();
    let mut tracker = ScanProgressTracker::new();
    let after = {
        let mut observer = |event| {
            event_statuses.push(format_event(&event, &mut tracker).status);
            if matches!(event, Event::DiscoveryCompleted(_)) {
                observer_cancellation.cancel();
            }
        };
        get_runtime()
            .block_on(classic_scanlog_core::scan_run::contract::execute(
                after_request,
                &after_cancellation,
                Some(&mut observer),
                classic_scanlog_core::scan_run::contract::ObserverFailurePolicy::ContinueRun,
            ))
            .expect("post-discovery cancellation should be expected result data")
    };

    assert_eq!(after.status, CrashLogScanRunStatus::Cancelled);
    assert_eq!(
        after
            .discovery
            .as_ref()
            .expect("discovery should be retained")
            .accepted_logs,
        vec![target]
    );
    assert!(after.effective_concurrency.is_none());
    assert_eq!(after.cancelled, 1);
    assert_eq!(
        after.logs[0].disposition,
        LogDisposition::CancelledBeforeStart
    );
    // A single accepted Crash Log, so the noun must be singular wherever discovery is counted.
    assert!(
        event_statuses
            .iter()
            .any(|status| status.contains("1 crash log") && !status.contains("1 crash logs"))
    );
}

#[test]
fn public_contract_cancellation_after_admission_retains_durable_tui_outcomes() {
    let temp = tempfile::tempdir().expect("tempdir should succeed");
    let first = temp.path().join("crash-admitted.log");
    let second = temp.path().join("crash-queued.log");
    std::fs::write(&first, VALID_CRASH_LOG).expect("first fixture log should be written");
    std::fs::write(&second, VALID_CRASH_LOG).expect("second fixture log should be written");
    let request = Request::targeted(
        executable_configuration(1),
        TargetedCrashLogScanSource {
            inputs: vec![first, second],
        },
    );
    let cancellation = classic_scanlog_core::scan_run::contract::Cancellation::new();
    let observer_cancellation = cancellation.clone();
    let mut event_statuses = Vec::new();
    let mut tracker = ScanProgressTracker::new();
    let result = {
        let mut observer = |event| {
            event_statuses.push(format_event(&event, &mut tracker).status);
            if matches!(event, Event::LogStarted(_)) {
                observer_cancellation.cancel();
            }
        };
        get_runtime()
            .block_on(classic_scanlog_core::scan_run::contract::execute(
                request,
                &cancellation,
                Some(&mut observer),
                classic_scanlog_core::scan_run::contract::ObserverFailurePolicy::ContinueRun,
            ))
            .expect("admitted cancellation should be expected result data")
    };

    assert_eq!(result.status, CrashLogScanRunStatus::Cancelled);
    assert_eq!(result.succeeded, 1);
    assert_eq!(result.cancelled, 1);
    assert_eq!(result.logs[0].disposition, LogDisposition::Succeeded);
    assert!(
        result.logs[0]
            .autoscan_report
            .as_ref()
            .is_some_and(|report| report.exists()),
        "the admitted log must finish durable report persistence"
    );
    assert_eq!(
        result.logs[1].disposition,
        LogDisposition::CancelledBeforeStart
    );
    assert!(
        event_statuses
            .iter()
            .any(|status| status.contains("crash-admitted.log"))
    );

    let details = details_of(&format_result(&result));
    assert!(details.contains("crash-admitted.log"));
    assert!(details.contains("crash-queued.log"));
    assert_renders_core_lines(&format_result(&result).details, &render_run_result(&result));
}
