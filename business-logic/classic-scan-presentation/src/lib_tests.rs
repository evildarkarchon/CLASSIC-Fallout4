//! Pins every item of the locked Display Content subset to an exact segment sequence.
//!
//! Wording is pinned here and only here. Per-frontend golden suites are deliberately not
//! used: they would assert the same wording four times, so one rewording would produce four
//! diffs and four chances to disagree — reintroducing, in the test layer, exactly the drift
//! this crate exists to remove. What a frontend must prove is narrower and belongs at the
//! audit seam it already has: that it did not reword what core handed it.
//!
//! No test here runs a scan. Every render function is pure over a borrowed contract value.

use super::{
    DisplayLine, DisplaySegment, DisplaySeverity, render_discovery_rejections, render_event,
    render_infrastructure_error, render_installed_yaml_data, render_installed_yaml_data_warning,
    render_launch_diagnostic, render_launch_diagnostics, render_local_ignore_recovery,
    render_observer_delivery_failure, render_resume_error, render_run_result, render_setup_result,
};
use crate::display::{
    BYTE, CONCURRENT_SCAN, CRASH_LOG, CountedNoun, DISCOVERED_CRASH_LOG, LOG, SEARCHED_LOCATION,
    TARGETED_INPUT,
};
use crate::recovery::render_resuming_line;
use classic_scan_launch::{
    CrashLogScanIntent, CrashLogScanLaunchDiagnostic, CrashLogScanLaunchOverrides,
    SavedGameSpecificValue, prepare_launch,
};
use classic_scanlog_core::scan_run::contract::{
    Event, InfrastructureError, InfrastructureErrorStage, InspectedYamlDataFile,
    InstalledYamlDataProvenance, InstalledYamlDataRole, InstalledYamlDataRunData,
    InstalledYamlDataRunDiagnostic, InstalledYamlDataRunDiagnosticKind,
    LocalIgnoreResetConflictError, LocalIgnoreResetDurabilityUnknownError, LocalIgnoreResetFailure,
    LocalIgnoreResetFailureStage, LocalIgnoreResetRunData, LocalIgnoreRunState, LogDisposition,
    LogEvent, LogFailure, LogFailureStage, LogResult, ObserverFailurePolicy, ResumeError,
    RunResult, RunStatus, SchemaVersion, SettledRunResult, YamlDataContentIdentity,
};
use classic_scanlog_core::{
    ConfigIssue, CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource,
    CrashLogScanRejectedInput, CrashLogScanSetupResult, GameSetupCheck, GameSetupCheckKind,
    GameSetupCheckState, GameSetupIntakeStatus, GameSetupPathUpdate, GameSetupPathUpdateKind,
    GameSetupRequiredAction, IssueSeverity, ScanProgressPhase,
};
use classic_shared_core::GameId;
use classic_vocabulary::Vocabulary;
use std::path::PathBuf;

use DisplaySegment::{Count, Emphasis, Label, Name, Path, Text};
use DisplaySeverity::{Failure, Info, Notice, Success, Warning};

/// Every noun this crate is allowed to count with.
///
/// The grammatical-number tests walk rendered output against this list, so a noun that
/// reaches a segment without appearing here fails rather than escaping — which is the one
/// gap the `CountedNoun` type cannot close on its own.
const COUNTED_NOUNS: &[CountedNoun] = &[
    LOG,
    CRASH_LOG,
    DISCOVERED_CRASH_LOG,
    TARGETED_INPUT,
    SEARCHED_LOCATION,
    CONCURRENT_SCAN,
    BYTE,
];

/// Returns the registered noun pair carrying `noun` in either grammatical number.
fn registered_noun(noun: &str) -> Option<CountedNoun> {
    COUNTED_NOUNS
        .iter()
        .copied()
        .find(|pair| pair.for_value(1) == noun || pair.for_value(2) == noun)
}

// -- fixtures ---------------------------------------------------------------------------

/// Builds an otherwise-empty run result carrying one terminal status.
fn run_result(status: RunStatus) -> RunResult {
    RunResult::from(SettledRunResult {
        status,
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
    })
}

/// Builds a per-log result with the given disposition and no failures.
fn log_result(disposition: LogDisposition) -> LogResult {
    LogResult {
        discovery_index: 2,
        crash_log: PathBuf::from("C:/logs/crash-2024.log"),
        autoscan_report: None,
        disposition,
        failures: Vec::new(),
        message: None,
        moved_to_unsolved_logs: false,
        processing_time_us: 0,
        processing_time_ms: 0,
        formid_count: 0,
        plugin_count: 0,
        suspect_count: 0,
    }
}

/// Builds the shared facts every log-scoped event carries.
fn log_event(total: usize) -> LogEvent {
    LogEvent {
        discovery_index: 2,
        crash_log: PathBuf::from("C:/logs/crash-2024.log"),
        completed: 2,
        total,
    }
}

/// Builds a discovery result with the given accepted, rejected, and searched counts.
fn discovery(accepted: usize, rejected: usize, searched: usize) -> CrashLogScanDiscoveryResult {
    CrashLogScanDiscoveryResult {
        source: CrashLogScanDiscoverySource::Targeted,
        accepted_logs: (0..accepted)
            .map(|index| PathBuf::from(format!("C:/logs/accepted-{index}.log")))
            .collect(),
        rejected_inputs: (0..rejected)
            .map(|index| CrashLogScanRejectedInput {
                path: PathBuf::from(format!("C:/logs/rejected-{index}.txt")),
                reason: "not a Crash Log".to_string(),
            })
            .collect(),
        searched_locations: (0..searched)
            .map(|index| PathBuf::from(format!("C:/logs/location-{index}")))
            .collect(),
    }
}

/// Builds a reset failure with a durable-publication stage.
fn reset_failure() -> LocalIgnoreResetFailure {
    LocalIgnoreResetFailure {
        path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml"),
        stage: Some(LocalIgnoreResetFailureStage::Write),
        message: "the replacement could not be written".to_string(),
    }
}

// -- terminal status prose --------------------------------------------------------------

/// Verifies a clean completion states the outcome and how much it scanned.
#[test]
fn terminal_status_pins_a_clean_completion() {
    let mut result = run_result(RunStatus::Completed);
    result.total = 5;
    result.succeeded = 5;

    assert_eq!(
        render_run_result(&result)[0],
        DisplayLine {
            severity: Success,
            segments: vec![
                Label("completed"),
                Text("-"),
                Count {
                    value: 5,
                    noun: "logs"
                },
                Text("scanned"),
            ],
        }
    );
}

/// Verifies a completion carrying failures or cancellations accounts for every discovered log.
///
/// The leading count says "discovered", not "scanned": `total` is what discovery accepted, and
/// a run that never started some of it did not scan all of it. Saying "5 logs scanned" beside
/// "1 log not started" would claim six logs out of five.
#[test]
fn terminal_status_pins_a_completion_with_failures() {
    let mut result = run_result(RunStatus::Completed);
    result.total = 5;
    result.succeeded = 2;
    result.failed = 2;
    result.cancelled = 1;

    assert_eq!(
        render_run_result(&result)[0],
        DisplayLine {
            severity: Warning,
            segments: vec![
                Label("completed"),
                Text("-"),
                Count {
                    value: 5,
                    noun: "logs"
                },
                Text("discovered,"),
                Count {
                    value: 2,
                    noun: "logs"
                },
                Text("failed and"),
                Count {
                    value: 1,
                    noun: "log"
                },
                Text("not started"),
            ],
        }
    );
}

/// Verifies the aggregate tally counts logs, matching the terminal status line's noun.
///
/// Both lines describe `result.failed`. Counting it as logs in one and as errors in the other
/// would have two adjacent lines of the same run describe one number differently — and a
/// failed log is one log, however many structured failures it carries.
#[test]
fn outcome_summary_pins_the_aggregate_tally() {
    let mut result = run_result(RunStatus::Completed);
    result.total = 7;
    result.succeeded = 1;
    result.failed = 2;
    result.unsolved = 3;
    result.cancelled = 1;

    assert_eq!(
        render_run_result(&result)[1],
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("Outcomes:"),
                Count {
                    value: 1,
                    noun: "log"
                },
                Text("succeeded,"),
                Count {
                    value: 2,
                    noun: "logs"
                },
                Text("failed,"),
                Count {
                    value: 3,
                    noun: "logs"
                },
                Text("unsolved,"),
                Count {
                    value: 1,
                    noun: "log"
                },
                Text("not started"),
            ],
        }
    );
}

/// Verifies a completion whose only shortfall is Unsolved logs names them instead of
/// claiming every log was scanned, since an Unsolved log is never analyzed.
#[test]
fn terminal_status_pins_a_completion_with_unsolved_logs() {
    let mut result = run_result(RunStatus::Completed);
    result.total = 5;
    result.succeeded = 3;
    result.unsolved = 2;

    assert_eq!(
        render_run_result(&result)[0],
        DisplayLine {
            severity: Notice,
            segments: vec![
                Label("completed"),
                Text("-"),
                Count {
                    value: 5,
                    noun: "logs"
                },
                Text("discovered,"),
                Count {
                    value: 2,
                    noun: "logs"
                },
                Text("unsolved"),
            ],
        }
    );
}

/// Verifies the discovery summary states its source and all three of its tallies.
#[test]
fn discovery_summary_pins_its_source_and_tallies() {
    let mut result = run_result(RunStatus::Completed);
    result.discovery = Some(discovery(1, 2, 3));

    assert_eq!(
        render_run_result(&result)[1],
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("Discovery:"),
                Text("targeted discovery"),
                Text("-"),
                Count {
                    value: 1,
                    noun: "crash log"
                },
                Text("accepted,"),
                Count {
                    value: 2,
                    noun: "targeted inputs"
                },
                Text("rejected,"),
                Count {
                    value: 3,
                    noun: "locations"
                },
                Text("searched"),
            ],
        }
    );
}

/// Verifies the four count-free statuses read as their Display Label alone.
///
/// This is what `CrashLogScanRunStatus` adopting the shared vocabulary bought: the six
/// outcomes are now named once, where every frontend previously invented its own prose.
#[test]
fn terminal_status_pins_the_label_only_outcomes() {
    let cases = [
        (RunStatus::NoCrashLogsFound, Notice, "no Crash Logs found"),
        (RunStatus::SetupFailed, Failure, "setup failed"),
        (
            RunStatus::LocalIgnoreRecoveryRequired,
            Warning,
            "Local Ignore recovery required",
        ),
        (
            RunStatus::CancelledBeforeDiscovery,
            Notice,
            "cancelled before discovery",
        ),
    ];

    for (status, severity, label) in cases {
        assert_eq!(
            render_run_result(&run_result(status))[0],
            DisplayLine {
                severity,
                segments: vec![Label(label)],
            },
            "unexpected terminal status line for {status:?}"
        );
    }
}

/// Verifies a post-discovery cancellation distinguishes finished work from work never started.
#[test]
fn terminal_status_pins_a_post_discovery_cancellation() {
    let mut result = run_result(RunStatus::Cancelled);
    result.total = 4;
    result.succeeded = 1;
    result.failed = 0;
    result.cancelled = 3;

    assert_eq!(
        render_run_result(&result)[0],
        DisplayLine {
            severity: Notice,
            segments: vec![
                Label("cancelled after discovery"),
                Text("-"),
                Count {
                    value: 1,
                    noun: "log"
                },
                Text("completed and"),
                Count {
                    value: 3,
                    noun: "logs"
                },
                Text("not started"),
            ],
        }
    );
}

// -- infrastructure error prose ---------------------------------------------------------

/// Verifies the failing stage reads as prose, never as its Vocabulary Token.
///
/// `formid_database_access` reaching a user was the original drift this whole effort
/// started from, so the stage that spells differently in its two forms is the one pinned.
#[test]
fn infrastructure_error_pins_its_prose_and_path() {
    let error = InfrastructureError {
        stage: InfrastructureErrorStage::FormIdDatabaseAccess,
        message: "the FormID database is locked".to_string(),
        path: Some(PathBuf::from("C:/CLASSIC/databases/Fallout4 FormIDs.db")),
        observer_delivery_failure: None,
    };

    assert_eq!(
        render_infrastructure_error(&error),
        vec![
            DisplayLine {
                severity: Failure,
                segments: vec![
                    Text("Crash Log Scan Run failed during"),
                    Label("FormID database access"),
                    Text("-"),
                    Emphasis("the FormID database is locked".to_string()),
                ],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Path:"),
                    Path(PathBuf::from("C:/CLASSIC/databases/Fallout4 FormIDs.db")),
                ],
            },
        ]
    );
}

/// Verifies an error without an attributable path omits the path line entirely.
#[test]
fn infrastructure_error_omits_an_absent_path() {
    let error = InfrastructureError {
        stage: InfrastructureErrorStage::InternalInvariant,
        message: "scheduling reached an impossible state".to_string(),
        path: None,
        observer_delivery_failure: None,
    };

    assert_eq!(
        render_infrastructure_error(&error),
        vec![DisplayLine {
            severity: Failure,
            segments: vec![
                Text("Crash Log Scan Run failed during"),
                Label("internal invariant validation"),
                Text("-"),
                Emphasis("scheduling reached an impossible state".to_string()),
            ],
        }]
    );
}

// -- resume error prose -----------------------------------------------------------------

/// Verifies replay is stated as prose rather than as its stable code.
#[test]
fn resume_error_pins_a_consumed_continuation() {
    assert_eq!(
        render_resume_error(&ResumeError::ContinuationConsumed),
        vec![
            DisplayLine {
                severity: Failure,
                segments: vec![Text(
                    "Crash Log Scan recovery failed - this recovery decision was already applied"
                )],
            },
            DisplayLine {
                severity: Notice,
                segments: vec![Text("Start the Crash Log Scan again to retry.")],
            },
        ]
    );
}

/// Verifies a reset conflict keeps both identities and says nothing was replaced.
#[test]
fn resume_error_pins_a_reset_conflict() {
    let conflict = LocalIgnoreResetConflictError {
        expected_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
        actual_identity: Some(YamlDataContentIdentity::from_bytes(b"repaired")),
        backup_path: Some(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml.bak")),
    };
    let expected_hex = conflict.expected_identity.sha256_hex();
    let actual_hex = YamlDataContentIdentity::from_bytes(b"repaired").sha256_hex();

    assert_eq!(
        render_resume_error(&ResumeError::LocalIgnoreResetConflict(conflict)),
        vec![
            DisplayLine {
                severity: Failure,
                segments: vec![Text(
                    "Crash Log Scan recovery failed - Local Ignore reset conflicted with the current file on disk"
                )],
            },
            DisplayLine {
                severity: Info,
                segments: vec![Text("Expected sha256"), Emphasis(expected_hex)],
            },
            DisplayLine {
                severity: Info,
                segments: vec![Text("Actual sha256"), Emphasis(actual_hex)],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Verified backup:"),
                    Path(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml.bak")),
                ],
            },
            DisplayLine {
                severity: Notice,
                segments: vec![Text("Your Local Ignore file was not replaced.")],
            },
        ]
    );
}

/// Verifies a file removed mid-decision reads as a refusal to overwrite, not a failed write.
#[test]
fn resume_error_pins_a_conflict_whose_file_vanished() {
    let conflict = LocalIgnoreResetConflictError {
        expected_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
        actual_identity: None,
        backup_path: None,
    };

    let lines = render_resume_error(&ResumeError::LocalIgnoreResetConflict(conflict));

    assert_eq!(
        lines[2],
        DisplayLine {
            severity: Notice,
            segments: vec![Text(
                "The malformed Local Ignore file was removed while you decided."
            )],
        }
    );
    assert_eq!(lines.len(), 4, "an absent backup must not produce a line");
}

/// Verifies backup and replacement failures are told apart by their headline.
///
/// The two carry the same payload type, so only the prose distinguishes "nothing was
/// touched" from "the repair started and did not finish".
#[test]
fn resume_error_pins_both_reset_failure_headlines() {
    let backup = render_resume_error(&ResumeError::LocalIgnoreResetBackupFailure(reset_failure()));
    let replacement = render_resume_error(&ResumeError::LocalIgnoreResetReplacementFailure(
        reset_failure(),
    ));

    assert_eq!(
        backup,
        vec![
            DisplayLine {
                severity: Failure,
                segments: vec![Text(
                    "Crash Log Scan recovery failed - Local Ignore could not be backed up before reset"
                )],
            },
            DisplayLine {
                severity: Failure,
                segments: vec![Emphasis("the replacement could not be written".to_string())],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Path:"),
                    Path(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml")),
                ],
            },
            DisplayLine {
                severity: Info,
                segments: vec![Text("Stage:"), Label("write")],
            },
        ]
    );
    assert_eq!(
        replacement[0],
        DisplayLine {
            severity: Failure,
            segments: vec![Text(
                "Crash Log Scan recovery failed - the Local Ignore defaults could not be published"
            )],
        }
    );
}

/// Verifies an unconfirmed-durability reset reads as a receipt, not as "nothing happened".
#[test]
fn resume_error_pins_unconfirmed_durability() {
    let failure = LocalIgnoreResetDurabilityUnknownError {
        path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml"),
        backup_path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml.bak"),
        malformed_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
        backup_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
        replacement_identity: YamlDataContentIdentity::from_bytes(b"defaults"),
        message: "the directory sync did not confirm".to_string(),
    };
    let malformed_hex = failure.malformed_identity.sha256_hex();
    let replacement_hex = failure.replacement_identity.sha256_hex();

    let lines = render_resume_error(&ResumeError::LocalIgnoreResetDurabilityUnknown(Box::new(
        failure,
    )));

    assert_eq!(
        lines,
        vec![
            DisplayLine {
                severity: Warning,
                segments: vec![Text(
                    "Local Ignore was reset, but the replacement is not confirmed durable"
                )],
            },
            DisplayLine {
                severity: Warning,
                segments: vec![Emphasis("the directory sync did not confirm".to_string())],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Path:"),
                    Path(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml")),
                ],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Verified backup:"),
                    Path(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml.bak")),
                ],
            },
            DisplayLine {
                severity: Info,
                segments: vec![Text("Malformed sha256"), Emphasis(malformed_hex.clone())],
            },
            DisplayLine {
                severity: Info,
                segments: vec![Text("Backup sha256"), Emphasis(malformed_hex)],
            },
            DisplayLine {
                severity: Info,
                segments: vec![Text("Replacement sha256"), Emphasis(replacement_hex)],
            },
        ]
    );
}

/// Verifies an infrastructure resume failure reuses the infrastructure prose beneath its own
/// headline, rather than restating the stage in a second sentence.
#[test]
fn resume_error_pins_an_infrastructure_failure() {
    let error = ResumeError::Infrastructure(InfrastructureError {
        stage: InfrastructureErrorStage::Intake,
        message: "intake could not reopen the snapshot".to_string(),
        path: None,
        observer_delivery_failure: None,
    });

    assert_eq!(
        render_resume_error(&error),
        vec![
            DisplayLine {
                severity: Failure,
                segments: vec![Text("Crash Log Scan recovery failed")],
            },
            DisplayLine {
                severity: Failure,
                segments: vec![
                    Text("Crash Log Scan Run failed during"),
                    Label("intake"),
                    Text("-"),
                    Emphasis("intake could not reopen the snapshot".to_string()),
                ],
            },
        ]
    );
}

// -- per-log outcome line ---------------------------------------------------------------

/// Verifies a successful log states its position, whole path, disposition, and report.
///
/// The path is carried whole. Truncating it to a filename is Display Layout, and a frontend
/// that wants to link to the Autoscan Report needs the path that reaches it.
#[test]
fn per_log_outcome_pins_a_success_with_a_report() {
    let mut result = run_result(RunStatus::Completed);
    let mut log = log_result(LogDisposition::Succeeded);
    log.autoscan_report = Some(PathBuf::from("C:/logs/crash-2024-AUTOSCAN.md"));
    log.moved_to_unsolved_logs = true;
    result.total = 1;
    result.succeeded = 1;
    result.logs = vec![log];

    let lines = render_run_result(&result);

    assert_eq!(
        lines[2],
        DisplayLine {
            severity: Success,
            segments: vec![
                Emphasis("3".to_string()),
                Text("-"),
                Path(PathBuf::from("C:/logs/crash-2024.log")),
                Text("-"),
                Label("succeeded"),
                Text("- report"),
                Path(PathBuf::from("C:/logs/crash-2024-AUTOSCAN.md")),
                Text("- moved to Unsolved Logs"),
            ],
        }
    );
}

/// Verifies a failed log states each structured failure by stage beneath its outcome line.
#[test]
fn per_log_outcome_pins_a_failure_and_its_stages() {
    let mut result = run_result(RunStatus::Completed);
    let mut log = log_result(LogDisposition::Failed);
    log.failures = vec![LogFailure {
        stage: LogFailureStage::UnsolvedLogsFinalization,
        message: "the destination directory is read-only".to_string(),
    }];
    result.total = 1;
    result.failed = 1;
    result.logs = vec![log];

    let lines = render_run_result(&result);

    assert_eq!(
        lines[2],
        DisplayLine {
            severity: Failure,
            segments: vec![
                Emphasis("3".to_string()),
                Text("-"),
                Path(PathBuf::from("C:/logs/crash-2024.log")),
                Text("-"),
                Label("failed"),
            ],
        }
    );
    assert_eq!(
        lines[3],
        DisplayLine {
            severity: Failure,
            segments: vec![
                Label("Unsolved Logs finalization"),
                Text("-"),
                Emphasis("the destination directory is read-only".to_string()),
            ],
        }
    );
}

/// Verifies a log carrying only a message states it, since nothing else would.
#[test]
fn per_log_outcome_states_a_message_without_structured_failures() {
    let mut result = run_result(RunStatus::Cancelled);
    let mut log = log_result(LogDisposition::CancelledBeforeStart);
    log.message = Some("cancelled before admission".to_string());
    result.total = 1;
    result.cancelled = 1;
    result.logs = vec![log];

    let lines = render_run_result(&result);

    assert_eq!(lines[2].severity, Notice);
    assert_eq!(
        lines[3],
        DisplayLine {
            severity: Notice,
            segments: vec![Emphasis("cancelled before admission".to_string())],
        }
    );
}

// -- Installed YAML Data block ----------------------------------------------------------

/// Builds an in-memory `InstalledYamlDataRunData` with clean bundled Main/game files and an
/// existing Local Ignore for presentation unit tests.
fn installed_yaml_data() -> InstalledYamlDataRunData {
    InstalledYamlDataRunData {
        main: InspectedYamlDataFile::new(
            InstalledYamlDataRole::Main,
            InstalledYamlDataProvenance::Bundled,
            SchemaVersion::new(9, 0),
            YamlDataContentIdentity::from_bytes(b"main bytes"),
        ),
        game_file: InspectedYamlDataFile::new(
            InstalledYamlDataRole::Game,
            InstalledYamlDataProvenance::Bundled,
            SchemaVersion::new(1, 0),
            YamlDataContentIdentity::from_bytes(b"game bytes"),
        ),
        local_ignore_state: LocalIgnoreRunState::Existing,
        local_ignore_identity: YamlDataContentIdentity::from_bytes(b"ignore"),
        diagnostics: Vec::new(),
        local_ignore_reset_available: false,
        local_ignore_reset: None,
    }
}

/// Verifies the block opens with its header.
#[test]
fn installed_yaml_data_pins_its_header() {
    let data = installed_yaml_data();
    let lines = render_installed_yaml_data(&data);

    assert_eq!(
        lines[0],
        DisplayLine {
            severity: Info,
            segments: vec![Text("Installed YAML Data")],
        }
    );
}

/// Verifies a selected YAML Data file states its role, provenance, schema, and identity.
#[test]
fn installed_yaml_data_pins_a_selected_file_line() {
    let data = installed_yaml_data();
    let lines = render_installed_yaml_data(&data);

    assert_eq!(
        lines[1],
        DisplayLine {
            severity: Info,
            segments: vec![
                // `Selected` leads so the role label is never line-initial. See
                // `a_selected_file_line_never_opens_on_its_role_label` for why that matters.
                Text("Selected"),
                Label("Main"),
                Text("YAML Data:"),
                Label("bundled"),
                Text("- schema"),
                Emphasis("9.0".to_string()),
                Text("- sha256"),
                Emphasis(data.main.identity().sha256_hex()),
                Text("-"),
                Count {
                    value: 10,
                    noun: "bytes",
                },
            ],
        }
    );
    assert_eq!(
        lines[2],
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("Selected"),
                Label("game"),
                Text("YAML Data:"),
                Label("bundled"),
                Text("- schema"),
                Emphasis("1.0".to_string()),
                Text("- sha256"),
                Emphasis(data.game_file.identity().sha256_hex()),
                Text("-"),
                Count {
                    value: 10,
                    noun: "bytes",
                },
            ],
        }
    );
}

/// Verifies the Local Ignore line states how the file entered the run, and warns on recovery.
#[test]
fn installed_yaml_data_pins_the_local_ignore_line() {
    let identity = YamlDataContentIdentity::from_bytes(b"x");

    let mut recovery_data = installed_yaml_data();
    recovery_data.local_ignore_state = LocalIgnoreRunState::RecoveryRequired;
    recovery_data.local_ignore_identity = identity.clone();
    assert_eq!(
        render_installed_yaml_data(&recovery_data)[3],
        DisplayLine {
            severity: Warning,
            segments: vec![
                Text("Local Ignore:"),
                Label("recovery required"),
                Text("- sha256"),
                Emphasis(identity.sha256_hex()),
                Text("-"),
                Count {
                    value: 1,
                    noun: "byte",
                },
            ],
        }
    );

    let mut existing_data = installed_yaml_data();
    existing_data.local_ignore_state = LocalIgnoreRunState::Existing;
    existing_data.local_ignore_identity = identity;
    assert_eq!(render_installed_yaml_data(&existing_data)[3].severity, Info);
}

/// Verifies a completed reset reports where the user's original bytes went.
#[test]
fn installed_yaml_data_pins_the_reset_receipt_lines() {
    let reset = LocalIgnoreResetRunData {
        local_ignore_path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml"),
        backup_path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml.bak"),
        malformed_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
        backup_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
        replacement_identity: YamlDataContentIdentity::from_bytes(b"defaults"),
    };
    let mut data = installed_yaml_data();
    data.local_ignore_state = LocalIgnoreRunState::ResetToDefault;
    data.local_ignore_reset = Some(reset.clone());

    let lines = render_installed_yaml_data(&data);
    assert_eq!(
        &lines[4..6],
        &[
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Local Ignore backup:"),
                    Path(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml.bak")),
                    Text("- sha256"),
                    Emphasis(reset.backup_identity.sha256_hex()),
                ],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Local Ignore replacement:"),
                    Path(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml")),
                    Text("- sha256"),
                    Emphasis(reset.replacement_identity.sha256_hex()),
                ],
            },
        ]
    );
}

/// Verifies a diagnostic states its category and message, then only the context it has.
#[test]
fn installed_yaml_data_pins_a_diagnostic_line() {
    let path = PathBuf::from("C:/CLASSIC/CLASSIC Data/databases/CLASSIC Fallout4.yaml");
    let mut data = installed_yaml_data();
    data.diagnostics.push(InstalledYamlDataRunDiagnostic::new(
        Some(InstalledYamlDataRole::Game),
        Some(InstalledYamlDataProvenance::Updated),
        Some(path.clone()),
        InstalledYamlDataRunDiagnosticKind::IncompatibleSchema,
        "schema 10.0 is newer than this client understands",
    ));

    let lines = render_installed_yaml_data(&data);
    assert_eq!(
        lines[4],
        DisplayLine {
            severity: Warning,
            segments: vec![
                Label("incompatible schema"),
                Text("-"),
                Emphasis("schema 10.0 is newer than this client understands".to_string()),
                Text("- role"),
                Label("game"),
                Text("- candidate"),
                Label("updated"),
                Text("- path"),
                Path(path),
            ],
        }
    );
}

/// Verifies a context-free diagnostic renders exactly three segments.
#[test]
fn installed_yaml_data_omits_absent_diagnostic_context() {
    let mut data = installed_yaml_data();
    data.diagnostics.push(InstalledYamlDataRunDiagnostic::new(
        None,
        None,
        None,
        InstalledYamlDataRunDiagnosticKind::LocalIgnoreGenerated,
        "Local Ignore was generated from Main defaults",
    ));

    let line = &render_installed_yaml_data(&data)[4];
    assert_eq!(
        line,
        &DisplayLine {
            severity: Notice,
            segments: vec![
                Label("Local Ignore generated"),
                Text("-"),
                Emphasis("Local Ignore was generated from Main defaults".to_string()),
            ],
        }
    );
}

/// Verifies `render_installed_yaml_data` exposes the standalone block in canonical order and
/// produces the exact same sequence embedded by `render_run_result`.
#[test]
fn render_installed_yaml_data_matches_run_result_embedded_block() {
    let main_cache_path = PathBuf::from("C:/Cache/CLASSIC/CLASSIC Main.yaml");
    let reset = LocalIgnoreResetRunData {
        local_ignore_path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"),
        backup_path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml.bak"),
        malformed_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
        backup_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
        replacement_identity: YamlDataContentIdentity::from_bytes(b"defaults"),
    };
    let mut data = installed_yaml_data();
    data.local_ignore_state = LocalIgnoreRunState::ResetToDefault;
    data.local_ignore_identity = reset.replacement_identity.clone();
    data.local_ignore_reset = Some(reset.clone());
    data.diagnostics = vec![
        InstalledYamlDataRunDiagnostic::new(
            Some(InstalledYamlDataRole::Main),
            Some(InstalledYamlDataProvenance::Updated),
            Some(main_cache_path.clone()),
            InstalledYamlDataRunDiagnosticKind::IncompatibleSchema,
            "updated Main schema 99.0 is incompatible",
        ),
        InstalledYamlDataRunDiagnostic::new(
            None,
            None,
            Some(reset.local_ignore_path.clone()),
            InstalledYamlDataRunDiagnosticKind::LocalIgnoreReset,
            "Local Ignore was reset to Main defaults",
        ),
    ];

    let standalone = render_installed_yaml_data(&data);
    let expected = vec![
        DisplayLine {
            severity: Info,
            segments: vec![Text("Installed YAML Data")],
        },
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("Selected"),
                Label("Main"),
                Text("YAML Data:"),
                Label("bundled"),
                Text("- schema"),
                Emphasis("9.0".to_string()),
                Text("- sha256"),
                Emphasis(data.main.identity().sha256_hex()),
                Text("-"),
                Count {
                    value: 10,
                    noun: "bytes",
                },
            ],
        },
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("Selected"),
                Label("game"),
                Text("YAML Data:"),
                Label("bundled"),
                Text("- schema"),
                Emphasis("1.0".to_string()),
                Text("- sha256"),
                Emphasis(data.game_file.identity().sha256_hex()),
                Text("-"),
                Count {
                    value: 10,
                    noun: "bytes",
                },
            ],
        },
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("Local Ignore:"),
                Label("reset to default"),
                Text("- sha256"),
                Emphasis(reset.replacement_identity.sha256_hex()),
                Text("-"),
                Count {
                    value: 8,
                    noun: "bytes",
                },
            ],
        },
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("Local Ignore backup:"),
                Path(reset.backup_path.clone()),
                Text("- sha256"),
                Emphasis(reset.backup_identity.sha256_hex()),
            ],
        },
        DisplayLine {
            severity: Info,
            segments: vec![
                Text("Local Ignore replacement:"),
                Path(reset.local_ignore_path.clone()),
                Text("- sha256"),
                Emphasis(reset.replacement_identity.sha256_hex()),
            ],
        },
        DisplayLine {
            severity: Warning,
            segments: vec![
                Label("incompatible schema"),
                Text("-"),
                Emphasis("updated Main schema 99.0 is incompatible".to_string()),
                Text("- role"),
                Label("Main"),
                Text("- candidate"),
                Label("updated"),
                Text("- path"),
                Path(main_cache_path),
            ],
        },
        DisplayLine {
            severity: Notice,
            segments: vec![
                Label("Local Ignore reset"),
                Text("-"),
                Emphasis("Local Ignore was reset to Main defaults".to_string()),
                Text("- path"),
                Path(reset.local_ignore_path),
            ],
        },
    ];
    assert_eq!(standalone, expected);

    // `render_run_result` embeds the exact same block between terminal status and outcomes.
    let mut result = run_result(RunStatus::Completed);
    result.installed_yaml_data = Some(data);
    let full = render_run_result(&result);
    assert_eq!(&full[1..1 + standalone.len()], standalone.as_slice());
}

/// Verifies clean runs, clean first-run `LocalIgnoreGenerated`, and `RecoveryRequired` produce no
/// actionable Installed YAML Data warning lines.
#[test]
fn render_installed_yaml_data_warning_is_empty_for_clean_generated_and_recovery_required() {
    let clean = installed_yaml_data();
    assert!(clean.diagnostics.is_empty());
    assert!(render_installed_yaml_data_warning(&clean).is_empty());

    let mut generated = installed_yaml_data();
    generated.local_ignore_state = LocalIgnoreRunState::Generated;
    generated
        .diagnostics
        .push(InstalledYamlDataRunDiagnostic::new(
            None,
            None,
            Some(PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml")),
            InstalledYamlDataRunDiagnosticKind::LocalIgnoreGenerated,
            "Local Ignore was generated from Main defaults",
        ));
    assert!(render_installed_yaml_data_warning(&generated).is_empty());

    let mut paused = installed_yaml_data();
    paused.local_ignore_state = LocalIgnoreRunState::RecoveryRequired;
    paused.local_ignore_reset_available = true;
    paused.diagnostics = vec![
        InstalledYamlDataRunDiagnostic::new(
            Some(InstalledYamlDataRole::Main),
            Some(InstalledYamlDataProvenance::Updated),
            Some(PathBuf::from("C:/Cache/CLASSIC/CLASSIC Main.yaml")),
            InstalledYamlDataRunDiagnosticKind::IncompatibleSchema,
            "updated Main schema 99.0 is incompatible",
        ),
        InstalledYamlDataRunDiagnostic::new(
            None,
            None,
            Some(PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml")),
            InstalledYamlDataRunDiagnosticKind::Parse,
            "Local Ignore YAML is malformed",
        ),
    ];
    assert!(render_installed_yaml_data_warning(&paused).is_empty());
}

/// Verifies degraded Main or game fallback produces the focused Installed YAML Data warning block
/// and still excludes expected `LocalIgnoreGenerated` diagnostics.
#[test]
fn render_installed_yaml_data_warning_reports_degraded_selection_and_excludes_generated_ignore() {
    let mut main_data = installed_yaml_data();
    main_data
        .diagnostics
        .push(InstalledYamlDataRunDiagnostic::new(
            Some(InstalledYamlDataRole::Main),
            Some(InstalledYamlDataProvenance::Updated),
            Some(PathBuf::from("C:/Cache/CLASSIC/CLASSIC Main.yaml")),
            InstalledYamlDataRunDiagnosticKind::IncompatibleSchema,
            "updated Main schema 99.0 is incompatible",
        ));
    assert_eq!(
        render_installed_yaml_data_warning(&main_data),
        render_installed_yaml_data(&main_data)
    );

    let game_cache_path = PathBuf::from("C:/Cache/CLASSIC/CLASSIC Fallout4.yaml");
    let mut game_data = installed_yaml_data();
    game_data.local_ignore_state = LocalIgnoreRunState::Generated;
    game_data.diagnostics = vec![
        InstalledYamlDataRunDiagnostic::new(
            Some(InstalledYamlDataRole::Game),
            Some(InstalledYamlDataProvenance::Updated),
            Some(game_cache_path.clone()),
            InstalledYamlDataRunDiagnosticKind::IncompatibleSchema,
            "updated game schema 99.0 is incompatible",
        ),
        InstalledYamlDataRunDiagnostic::new(
            None,
            None,
            Some(PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml")),
            InstalledYamlDataRunDiagnosticKind::LocalIgnoreGenerated,
            "Local Ignore was generated from Main defaults",
        ),
    ];

    let warning = render_installed_yaml_data_warning(&game_data);
    let full = render_installed_yaml_data(&game_data);
    assert_eq!(warning.len(), 5);
    assert_eq!(&warning[..4], &full[..4]);
    assert_eq!(
        warning[4],
        DisplayLine {
            severity: Warning,
            segments: vec![
                Label("incompatible schema"),
                Text("-"),
                Emphasis("updated game schema 99.0 is incompatible".to_string()),
                Text("- role"),
                Label("game"),
                Text("- candidate"),
                Label("updated"),
                Text("- path"),
                Path(game_cache_path),
            ],
        }
    );
}

/// Verifies `ProceedWithoutIgnore` stays silent when only Local Ignore had diagnostics, and warns
/// only about concurrent Main/game degradation without restating the answered Local Ignore error.
#[test]
fn render_installed_yaml_data_warning_respects_proceed_without_ignore() {
    let mut proceeded_clean = installed_yaml_data();
    proceeded_clean.local_ignore_state = LocalIgnoreRunState::ProceedWithoutIgnore;
    proceeded_clean.diagnostics = vec![InstalledYamlDataRunDiagnostic::new(
        None,
        None,
        Some(PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml")),
        InstalledYamlDataRunDiagnosticKind::Parse,
        "Local Ignore YAML is malformed",
    )];
    assert!(render_installed_yaml_data_warning(&proceeded_clean).is_empty());

    let game_cache_path = PathBuf::from("C:/Cache/CLASSIC/CLASSIC Fallout4.yaml");
    let mut proceeded_degraded = proceeded_clean;
    proceeded_degraded
        .diagnostics
        .push(InstalledYamlDataRunDiagnostic::new(
            Some(InstalledYamlDataRole::Game),
            Some(InstalledYamlDataProvenance::Updated),
            Some(game_cache_path.clone()),
            InstalledYamlDataRunDiagnosticKind::IncompatibleSchema,
            "updated game schema 99.0 is incompatible",
        ));

    let warning = render_installed_yaml_data_warning(&proceeded_degraded);
    let full = render_installed_yaml_data(&proceeded_degraded);
    assert_eq!(warning.len(), 5);
    assert_eq!(&warning[..4], &full[..4]);
    assert_eq!(
        warning[4],
        DisplayLine {
            severity: Warning,
            segments: vec![
                Label("incompatible schema"),
                Text("-"),
                Emphasis("updated game schema 99.0 is incompatible".to_string()),
                Text("- role"),
                Label("game"),
                Text("- candidate"),
                Label("updated"),
                Text("- path"),
                Path(game_cache_path),
            ],
        }
    );
}

/// Verifies `ResetToDefault` always emits the warning block with clickable backup and replacement
/// `Path` segments, excludes resolved Local Ignore diagnostics (including `LocalIgnoreReset`),
/// and retains any concurrent Main/game fallback diagnostic.
#[test]
fn render_installed_yaml_data_warning_emits_durable_reset_paths_without_restating_local_ignore() {
    let main_cache_path = PathBuf::from("C:/Cache/CLASSIC/CLASSIC Main.yaml");
    for include_main_degradation in [false, true] {
        let reset = LocalIgnoreResetRunData {
            local_ignore_path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"),
            backup_path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml.bak"),
            malformed_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
            backup_identity: YamlDataContentIdentity::from_bytes(b"malformed"),
            replacement_identity: YamlDataContentIdentity::from_bytes(b"defaults"),
        };
        let mut data = installed_yaml_data();
        data.local_ignore_state = LocalIgnoreRunState::ResetToDefault;
        data.local_ignore_identity = reset.replacement_identity.clone();
        data.local_ignore_reset = Some(reset.clone());
        data.diagnostics = vec![
            InstalledYamlDataRunDiagnostic::new(
                None,
                None,
                Some(reset.local_ignore_path.clone()),
                InstalledYamlDataRunDiagnosticKind::Parse,
                "Local Ignore YAML was malformed before reset",
            ),
            InstalledYamlDataRunDiagnostic::new(
                None,
                None,
                Some(reset.local_ignore_path.clone()),
                InstalledYamlDataRunDiagnosticKind::LocalIgnoreReset,
                "Local Ignore was reset to Main defaults",
            ),
        ];
        if include_main_degradation {
            data.diagnostics.push(InstalledYamlDataRunDiagnostic::new(
                Some(InstalledYamlDataRole::Main),
                Some(InstalledYamlDataProvenance::Updated),
                Some(main_cache_path.clone()),
                InstalledYamlDataRunDiagnosticKind::IncompatibleSchema,
                "updated Main schema 99.0 is incompatible",
            ));
        }

        let warning = render_installed_yaml_data_warning(&data);
        let full = render_installed_yaml_data(&data);
        let expected_extra = usize::from(include_main_degradation);
        // Header + Main + game + Local Ignore + 2 durable reset lines + any Main/game diagnostics.
        assert_eq!(warning.len(), 6 + expected_extra);
        assert_eq!(&warning[..6], &full[..6]);
        assert!(warning[4].segments.contains(&Path(reset.backup_path)));
        assert!(warning[5].segments.contains(&Path(reset.local_ignore_path)));
        if include_main_degradation {
            assert_eq!(
                warning[6],
                DisplayLine {
                    severity: Warning,
                    segments: vec![
                        Label("incompatible schema"),
                        Text("-"),
                        Emphasis("updated Main schema 99.0 is incompatible".to_string()),
                        Text("- role"),
                        Label("Main"),
                        Text("- candidate"),
                        Label("updated"),
                        Text("- path"),
                        Path(main_cache_path.clone()),
                    ],
                }
            );
        }
    }
}

// -- per-event progress line ------------------------------------------------------------

/// Verifies each log-scoped event states its action, path, and position in the run.
///
/// The two lifecycle steps with no enum behind them use fixed prose; the phase and the
/// disposition use their Display Labels. All four read as lowercase participles, so a
/// frontend that upper-cases a line-initial word applies one rule rather than two.
#[test]
fn per_event_progress_pins_every_log_scoped_event() {
    let log = log_event(12);
    let position = vec![
        Text("-"),
        Emphasis("3".to_string()),
        Text("of"),
        Count {
            value: 12,
            noun: "logs",
        },
    ];
    let cases = [
        (Event::LogQueued(log.clone()), Text("queued"), Info),
        (Event::LogStarted(log.clone()), Text("scanning"), Info),
        (
            Event::LogPhase {
                log: log.clone(),
                phase: ScanProgressPhase::Analyze,
            },
            Label("analyzing"),
            Info,
        ),
        (
            Event::LogFinished {
                log: log.clone(),
                disposition: LogDisposition::CancelledBeforeStart,
            },
            Label("cancelled before start"),
            Notice,
        ),
    ];

    for (event, action, severity) in cases {
        let mut segments = vec![action, Path(PathBuf::from("C:/logs/crash-2024.log"))];
        segments.extend(position.clone());

        assert_eq!(
            render_event(&event),
            vec![DisplayLine { severity, segments }],
            "unexpected progress line for {event:?}"
        );
    }
}

/// Verifies a discovery event states acceptance and rejection on separate lines.
///
/// Two lines rather than one parenthetical, so a frontend can style or suppress the
/// rejection without losing the acceptance count. Grouping them back together is Display
/// Layout.
#[test]
fn per_event_progress_pins_discovery_completion() {
    assert_eq!(
        render_event(&Event::DiscoveryCompleted(discovery(1, 2, 0))),
        vec![
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Discovered"),
                    Count {
                        value: 1,
                        noun: "crash log"
                    },
                ],
            },
            DisplayLine {
                severity: Notice,
                segments: vec![
                    Text("Rejected"),
                    Count {
                        value: 2,
                        noun: "targeted inputs"
                    },
                ],
            },
        ]
    );
}

/// Verifies a discovery that rejected nothing produces no rejection line.
#[test]
fn per_event_progress_omits_an_empty_rejection_line() {
    assert_eq!(
        render_event(&Event::DiscoveryCompleted(discovery(3, 0, 0))).len(),
        1
    );
}

/// Verifies the selected concurrency is stated as a count with its own noun.
#[test]
fn per_event_progress_pins_selected_concurrency() {
    assert_eq!(
        render_event(&Event::EffectiveConcurrencySelected {
            effective_concurrency: 1
        }),
        vec![DisplayLine {
            severity: Info,
            segments: vec![
                Text("Selected"),
                Count {
                    value: 1,
                    noun: "concurrent scan"
                },
            ],
        }]
    );
}

// -- targeted discovery rejections ------------------------------------------------------

/// Verifies a discovery with no rejected targeted inputs produces no rejection detail lines.
#[test]
fn discovery_rejections_return_empty_when_nothing_was_rejected() {
    assert!(render_discovery_rejections(&discovery(3, 0, 1)).is_empty());
}

/// Verifies a single rejected targeted input resolves the singular noun and preserves Path + Emphasis.
#[test]
fn discovery_rejections_pin_a_single_refusal() {
    assert_eq!(
        render_discovery_rejections(&discovery(1, 1, 0)),
        vec![
            DisplayLine {
                severity: Notice,
                segments: vec![
                    Text("Rejected"),
                    Count {
                        value: 1,
                        noun: "targeted input"
                    },
                ],
            },
            DisplayLine {
                severity: Notice,
                segments: vec![
                    Text("Rejected:"),
                    Path(PathBuf::from("C:/logs/rejected-0.txt")),
                    Text("-"),
                    Emphasis("not a Crash Log".to_string()),
                ],
            },
        ]
    );
}

/// Verifies multiple rejected targeted inputs resolve the plural noun and list every refusal in order.
#[test]
fn discovery_rejections_pin_multiple_refusals() {
    assert_eq!(
        render_discovery_rejections(&discovery(2, 2, 0)),
        vec![
            DisplayLine {
                severity: Notice,
                segments: vec![
                    Text("Rejected"),
                    Count {
                        value: 2,
                        noun: "targeted inputs"
                    },
                ],
            },
            DisplayLine {
                severity: Notice,
                segments: vec![
                    Text("Rejected:"),
                    Path(PathBuf::from("C:/logs/rejected-0.txt")),
                    Text("-"),
                    Emphasis("not a Crash Log".to_string()),
                ],
            },
            DisplayLine {
                severity: Notice,
                segments: vec![
                    Text("Rejected:"),
                    Path(PathBuf::from("C:/logs/rejected-1.txt")),
                    Text("-"),
                    Emphasis("not a Crash Log".to_string()),
                ],
            },
        ]
    );
}

// -- observer delivery failure ----------------------------------------------------------

/// Verifies both observer failure policies produce distinct Warning lines stating what happened.
#[test]
fn observer_delivery_failure_pins_both_policies() {
    assert_eq!(
        render_observer_delivery_failure(ObserverFailurePolicy::CancelRun),
        DisplayLine {
            severity: Warning,
            segments: vec![Text(
                "Scan progress delivery failed; safe cancellation was requested."
            )],
        }
    );
    assert_eq!(
        render_observer_delivery_failure(ObserverFailurePolicy::ContinueRun),
        DisplayLine {
            severity: Warning,
            segments: vec![Text(
                "Scan progress delivery failed; the run continued without further progress updates."
            )],
        }
    );
}

// -- FCX Mode setup result --------------------------------------------------------------

/// Builds a minimal setup result with only the top-level status populated.
fn empty_setup(status: GameSetupIntakeStatus) -> CrashLogScanSetupResult {
    CrashLogScanSetupResult {
        status,
        checks: Vec::new(),
        path_updates: Vec::new(),
        configuration_issues: Vec::new(),
        actions: Vec::new(),
        fatal_errors: Vec::new(),
        message: None,
        rendered_report: String::new(),
    }
}

/// Pins header severity, optional concise message severity, and omission of `rendered_report`
/// across all three `GameSetupIntakeStatus` variants.
#[test]
fn setup_result_pins_status_headers_optional_messages_and_ignores_rendered_report() {
    let cases = [
        (GameSetupIntakeStatus::Ready, Info, "ready", Notice),
        (
            GameSetupIntakeStatus::ActionRequired,
            Warning,
            "action required",
            Notice,
        ),
        (
            GameSetupIntakeStatus::FatalError,
            Failure,
            "fatal error",
            Failure,
        ),
    ];

    assert_eq!(cases.len(), GameSetupIntakeStatus::VARIANTS.len());
    for (status, header_severity, expected_label, message_severity) in cases {
        let mut without_message = empty_setup(status);
        without_message.rendered_report = "# Raw Autoscan Setup Report\n- duplicate".to_string();
        assert_eq!(
            render_setup_result(&without_message),
            vec![DisplayLine {
                severity: header_severity,
                segments: vec![Text("FCX setup:"), Label(expected_label)],
            }]
        );

        let mut with_message = empty_setup(status);
        with_message.message = Some("Concise setup note".to_string());
        with_message.rendered_report = "# Raw Autoscan Setup Report\n- duplicate".to_string();
        assert_eq!(
            render_setup_result(&with_message),
            vec![
                DisplayLine {
                    severity: header_severity,
                    segments: vec![Text("FCX setup:"), Label(expected_label)],
                },
                DisplayLine {
                    severity: message_severity,
                    segments: vec![Emphasis("Concise setup note".to_string())],
                },
            ]
        );
    }
}

/// Pins every `GameSetupCheckState` severity and label, every `GameSetupCheckKind` glossary
/// Display Label, and per-check detail lines.
#[test]
fn setup_result_pins_all_check_states_kinds_and_details() {
    let state_cases = [
        (GameSetupCheckState::Passed, Success, "passed"),
        (GameSetupCheckState::Failed, Failure, "failed"),
        (GameSetupCheckState::Warning, Warning, "warning"),
        (GameSetupCheckState::Skipped, Notice, "skipped"),
        (GameSetupCheckState::Unsupported, Notice, "unsupported"),
        (
            GameSetupCheckState::ActionRequired,
            Warning,
            "action required",
        ),
    ];
    assert_eq!(state_cases.len(), GameSetupCheckState::VARIANTS.len());

    let mut state_setup = empty_setup(GameSetupIntakeStatus::ActionRequired);
    state_setup.checks = state_cases
        .iter()
        .enumerate()
        .map(|(index, (state, _, _))| GameSetupCheck {
            kind: GameSetupCheckKind::GamePath,
            state: *state,
            message: format!("state check {index}"),
            details: if index == 1 {
                vec!["first detail".to_string(), "second detail".to_string()]
            } else {
                Vec::new()
            },
        })
        .collect();

    let mut expected_state_lines = vec![DisplayLine {
        severity: Warning,
        segments: vec![Text("FCX setup:"), Label("action required")],
    }];
    for (index, (_, severity, state_label)) in state_cases.iter().enumerate() {
        expected_state_lines.push(DisplayLine {
            severity: *severity,
            segments: vec![
                Label(state_label),
                Text("-"),
                Label("game path"),
                Text("-"),
                Emphasis(format!("state check {index}")),
            ],
        });
        if index == 1 {
            expected_state_lines.push(DisplayLine {
                severity: Info,
                segments: vec![Emphasis("first detail".to_string())],
            });
            expected_state_lines.push(DisplayLine {
                severity: Info,
                segments: vec![Emphasis("second detail".to_string())],
            });
        }
    }
    assert_eq!(render_setup_result(&state_setup), expected_state_lines);

    let kind_cases = [
        (GameSetupCheckKind::GamePath, "game path"),
        (GameSetupCheckKind::DocumentsPath, "documents path"),
        (
            GameSetupCheckKind::RegistryMetadata,
            "Version Registry metadata",
        ),
        (GameSetupCheckKind::ExecutableVersion, "executable version"),
        (GameSetupCheckKind::ExecutableHash, "executable hash"),
        (
            GameSetupCheckKind::InstallationLocation,
            "installation location",
        ),
        (GameSetupCheckKind::DocumentsFolder, "documents folder"),
        (GameSetupCheckKind::XseLoader, "XSE loader"),
        (GameSetupCheckKind::XseVersion, "XSE version"),
        (GameSetupCheckKind::XseLoaderVersion, "XSE loader version"),
        (GameSetupCheckKind::AddressLibrary, "Address Library"),
        (GameSetupCheckKind::XseScriptHashes, "XSE script hashes"),
        (GameSetupCheckKind::TextureDimensions, "texture dimensions"),
    ];
    assert_eq!(kind_cases.len(), GameSetupCheckKind::VARIANTS.len());

    let mut kind_setup = empty_setup(GameSetupIntakeStatus::Ready);
    kind_setup.checks = kind_cases
        .iter()
        .map(|(kind, _)| GameSetupCheck {
            kind: *kind,
            state: GameSetupCheckState::Passed,
            message: "ok".to_string(),
            details: Vec::new(),
        })
        .collect();

    let mut expected_kind_lines = vec![DisplayLine {
        severity: Info,
        segments: vec![Text("FCX setup:"), Label("ready")],
    }];
    for (_, kind_label) in kind_cases {
        expected_kind_lines.push(DisplayLine {
            severity: Success,
            segments: vec![
                Label("passed"),
                Text("-"),
                Label(kind_label),
                Text("-"),
                Emphasis("ok".to_string()),
            ],
        });
    }
    assert_eq!(render_setup_result(&kind_setup), expected_kind_lines);
}

/// Pins proposed path updates, configuration issues (with and without sections across all
/// severities), required actions, and fatal errors — verifying paths cross as `Path` segments.
#[test]
fn setup_result_pins_path_updates_config_issues_actions_and_fatal_errors() {
    let update_cases = [
        (
            GameSetupPathUpdateKind::GameRoot,
            "game folder",
            "C:/Games/Fallout 4",
        ),
        (
            GameSetupPathUpdateKind::DocsRoot,
            "documents folder",
            "C:/Users/Test/Documents/My Games/Fallout4",
        ),
    ];
    assert_eq!(update_cases.len(), GameSetupPathUpdateKind::VARIANTS.len());

    let severity_cases = [
        (IssueSeverity::Error, Failure, "error"),
        (IssueSeverity::Warning, Warning, "warning"),
        (IssueSeverity::Info, Info, "info"),
    ];
    assert_eq!(severity_cases.len(), IssueSeverity::VARIANTS.len());

    let action_cases = [
        (GameSetupRequiredAction::ChooseGamePath, "choose game path"),
        (
            GameSetupRequiredAction::ChooseDocumentsPath,
            "choose documents path",
        ),
        (
            GameSetupRequiredAction::ChooseGameVersion,
            "choose game version",
        ),
    ];
    assert_eq!(action_cases.len(), GameSetupRequiredAction::VARIANTS.len());

    let setup = CrashLogScanSetupResult {
        status: GameSetupIntakeStatus::ActionRequired,
        checks: Vec::new(),
        path_updates: update_cases
            .iter()
            .map(|(kind, _, path)| GameSetupPathUpdate {
                kind: *kind,
                path: PathBuf::from(path),
            })
            .collect(),
        configuration_issues: vec![
            ConfigIssue {
                file_path: PathBuf::from(
                    "C:/Users/Test/Documents/My Games/Fallout4/Fallout4Custom.ini",
                ),
                section: "Display".to_string(),
                setting: "iPresentInterval".to_string(),
                current_value: "1".to_string(),
                recommended_value: "0".to_string(),
                description: "Disable VSync".to_string(),
                severity: IssueSeverity::Error,
            },
            ConfigIssue {
                file_path: PathBuf::from("C:/Games/Fallout 4/Data/F4SE/Plugins/Buffout4.toml"),
                section: String::new(),
                setting: "MemoryManager".to_string(),
                current_value: "false".to_string(),
                recommended_value: "true".to_string(),
                description: "Enable memory manager".to_string(),
                severity: IssueSeverity::Warning,
            },
            ConfigIssue {
                file_path: PathBuf::from(
                    "C:/Users/Test/Documents/My Games/Fallout4/Fallout4Prefs.ini",
                ),
                section: "Launcher".to_string(),
                setting: "bEnableFileSelection".to_string(),
                current_value: "0".to_string(),
                recommended_value: "1".to_string(),
                description: "Allow loose files".to_string(),
                severity: IssueSeverity::Info,
            },
            ConfigIssue {
                file_path: PathBuf::from("C:/Games/Fallout 4/Data/WhitespaceSection.ini"),
                section: "   ".to_string(),
                setting: "bExample".to_string(),
                current_value: "0".to_string(),
                recommended_value: "1".to_string(),
                description: "Skip blank section".to_string(),
                severity: IssueSeverity::Info,
            },
        ],
        actions: action_cases.iter().map(|(action, _)| *action).collect(),
        fatal_errors: vec![
            "Registry lookup failed".to_string(),
            "Unable to inspect executable".to_string(),
        ],
        message: None,
        rendered_report: "## Should Never Be Rendered".to_string(),
    };

    assert_eq!(
        render_setup_result(&setup),
        vec![
            DisplayLine {
                severity: Warning,
                segments: vec![Text("FCX setup:"), Label("action required")],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Proposed"),
                    Label("game folder"),
                    Text("path:"),
                    Path(PathBuf::from("C:/Games/Fallout 4")),
                ],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Text("Proposed"),
                    Label("documents folder"),
                    Text("path:"),
                    Path(PathBuf::from("C:/Users/Test/Documents/My Games/Fallout4")),
                ],
            },
            DisplayLine {
                severity: Failure,
                segments: vec![
                    Label("error"),
                    Text("-"),
                    Path(PathBuf::from(
                        "C:/Users/Test/Documents/My Games/Fallout4/Fallout4Custom.ini"
                    )),
                    Text("section"),
                    Name("Display".to_string()),
                    Text("setting"),
                    Name("iPresentInterval".to_string()),
                    Text("-"),
                    Emphasis("Disable VSync".to_string()),
                    Text("current:"),
                    Emphasis("1".to_string()),
                    Text("recommended:"),
                    Emphasis("0".to_string()),
                ],
            },
            DisplayLine {
                severity: Warning,
                segments: vec![
                    Label("warning"),
                    Text("-"),
                    Path(PathBuf::from(
                        "C:/Games/Fallout 4/Data/F4SE/Plugins/Buffout4.toml"
                    )),
                    Text("setting"),
                    Name("MemoryManager".to_string()),
                    Text("-"),
                    Emphasis("Enable memory manager".to_string()),
                    Text("current:"),
                    Emphasis("false".to_string()),
                    Text("recommended:"),
                    Emphasis("true".to_string()),
                ],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Label("info"),
                    Text("-"),
                    Path(PathBuf::from(
                        "C:/Users/Test/Documents/My Games/Fallout4/Fallout4Prefs.ini"
                    )),
                    Text("section"),
                    Name("Launcher".to_string()),
                    Text("setting"),
                    Name("bEnableFileSelection".to_string()),
                    Text("-"),
                    Emphasis("Allow loose files".to_string()),
                    Text("current:"),
                    Emphasis("0".to_string()),
                    Text("recommended:"),
                    Emphasis("1".to_string()),
                ],
            },
            DisplayLine {
                severity: Info,
                segments: vec![
                    Label("info"),
                    Text("-"),
                    Path(PathBuf::from(
                        "C:/Games/Fallout 4/Data/WhitespaceSection.ini"
                    )),
                    Text("setting"),
                    Name("bExample".to_string()),
                    Text("-"),
                    Emphasis("Skip blank section".to_string()),
                    Text("current:"),
                    Emphasis("0".to_string()),
                    Text("recommended:"),
                    Emphasis("1".to_string()),
                ],
            },
            DisplayLine {
                severity: Warning,
                segments: vec![Text("Required action:"), Label("choose game path")],
            },
            DisplayLine {
                severity: Warning,
                segments: vec![Text("Required action:"), Label("choose documents path")],
            },
            DisplayLine {
                severity: Warning,
                segments: vec![Text("Required action:"), Label("choose game version")],
            },
            DisplayLine {
                severity: Failure,
                segments: vec![
                    Text("Setup error:"),
                    Emphasis("Registry lookup failed".to_string()),
                ],
            },
            DisplayLine {
                severity: Failure,
                segments: vec![
                    Text("Setup error:"),
                    Emphasis("Unable to inspect executable".to_string()),
                ],
            },
        ]
    );
}

// -- launch diagnostics -----------------------------------------------------------------

/// Builds the game-differs diagnostic for `value`, scanning Fallout 4 VR while Fallout 4 is
/// the managed game.
fn not_applied(value: SavedGameSpecificValue) -> CrashLogScanLaunchDiagnostic {
    CrashLogScanLaunchDiagnostic::SavedValueNotApplied {
        value,
        managed_game: GameId::Fallout4,
        target_game: GameId::Fallout4VR,
    }
}

/// Returns the User Settings diagnostics a launch surfaces for a malformed document.
///
/// User Settings diagnostics have no public constructor, so the fixture is a real launch
/// against a temporary Installation Root rather than a hand-built value.
fn malformed_settings_launch_diagnostics() -> Vec<CrashLogScanLaunchDiagnostic> {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("CLASSIC Settings.yaml"),
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Broken Sequence: [one, two\n",
    )
    .unwrap();
    prepare_launch(
        root.path(),
        CrashLogScanIntent::Standard,
        &CrashLogScanLaunchOverrides::new(),
    )
    .unwrap()
    .diagnostics()
    .to_vec()
}

/// Pins the game-differs line for each saved value, including the game version's fallback.
#[test]
fn launch_diagnostic_pins_each_saved_value_not_applied() {
    let tail = |label: &'static str| {
        vec![
            Label(label),
            Text("- this scan targets"),
            DisplaySegment::Name("Fallout 4 VR".to_string()),
            Text("but saved settings belong to the managed game"),
            DisplaySegment::Name("Fallout 4".to_string()),
        ]
    };
    let mut game_version = tail("saved game version not applied");
    game_version.push(Text("- the game version is detected automatically"));

    assert_eq!(
        render_launch_diagnostics(&[
            not_applied(SavedGameSpecificValue::GameVersion),
            not_applied(SavedGameSpecificValue::FcxMode),
            not_applied(SavedGameSpecificValue::CustomScanFolder),
            not_applied(SavedGameSpecificValue::SetupFolders),
        ]),
        vec![
            DisplayLine {
                severity: Notice,
                segments: game_version,
            },
            DisplayLine {
                severity: Notice,
                segments: tail("saved FCX Mode not applied"),
            },
            DisplayLine {
                severity: Notice,
                segments: tail("saved custom scan folder not applied"),
            },
            DisplayLine {
                severity: Notice,
                segments: tail("saved setup folders not applied"),
            },
        ]
    );
}

/// Pins a User Settings diagnostic surfaced by a launch: its message, never its code.
#[test]
fn launch_diagnostic_pins_a_user_settings_diagnostic() {
    let diagnostics = malformed_settings_launch_diagnostics();
    let CrashLogScanLaunchDiagnostic::UserSettings(first) = &diagnostics[0] else {
        panic!("a malformed document reports User Settings diagnostics first");
    };

    assert_eq!(
        render_launch_diagnostic(&diagnostics[0]),
        DisplayLine {
            severity: Warning,
            segments: vec![
                Label("User Settings"),
                Text("-"),
                Emphasis(first.message().to_string()),
            ],
        }
    );
    // One line per diagnostic, in launch order.
    assert_eq!(
        render_launch_diagnostics(&diagnostics).len(),
        diagnostics.len()
    );
}

// -- crate-wide invariants --------------------------------------------------------------

/// Renders every path this crate has, so the invariant tests below see all of its output.
///
/// Values are chosen to exercise both grammatical numbers: each count appears somewhere with
/// a value of one and somewhere with a value that is not one.
fn rendered_corpus() -> Vec<DisplayLine> {
    let mut lines = Vec::new();

    for status in [
        RunStatus::Completed,
        RunStatus::NoCrashLogsFound,
        RunStatus::SetupFailed,
        RunStatus::LocalIgnoreRecoveryRequired,
        RunStatus::CancelledBeforeDiscovery,
        RunStatus::Cancelled,
    ] {
        for (total, succeeded, failed, cancelled) in [(1, 1, 0, 0), (3, 1, 1, 1), (5, 2, 2, 1)] {
            let mut result = run_result(status);
            result.total = total;
            // The `(3, 1, 1, 1)` case is what renders a singular error count; without it the
            // grammatical-number test would never see `1 error`.
            result.succeeded = succeeded;
            result.failed = failed;
            result.cancelled = cancelled;
            result.message = Some("a run-level message".to_string());
            result.effective_concurrency = Some(if total == 1 { 1 } else { 4 });
            result.discovery = Some(discovery(total, cancelled, total));
            result.logs = [
                LogDisposition::Succeeded,
                LogDisposition::Failed,
                LogDisposition::CancelledBeforeStart,
            ]
            .into_iter()
            .map(|disposition| {
                let mut log = log_result(disposition);
                log.autoscan_report = Some(PathBuf::from("C:/logs/report.md"));
                log.moved_to_unsolved_logs = true;
                log.message = Some("a log-level message".to_string());
                log.failures = vec![LogFailure {
                    stage: LogFailureStage::Analysis,
                    message: "analysis failed".to_string(),
                }];
                log
            })
            .collect();
            lines.extend(render_run_result(&result));

            // A log carrying no structured failure takes the message branch instead.
            let mut bare = run_result(status);
            bare.logs = vec![log_result(LogDisposition::Failed)];
            lines.extend(render_run_result(&bare));
        }
    }

    for total in [1, 12] {
        let log = log_event(total);
        for event in [
            Event::LogQueued(log.clone()),
            Event::LogStarted(log.clone()),
            Event::LogFinished {
                log: log.clone(),
                disposition: LogDisposition::Succeeded,
            },
        ] {
            lines.extend(render_event(&event));
        }
        for phase in [
            ScanProgressPhase::Setup,
            ScanProgressPhase::Parse,
            ScanProgressPhase::Analyze,
            ScanProgressPhase::Finalize,
        ] {
            lines.extend(render_event(&Event::LogPhase {
                log: log.clone(),
                phase,
            }));
        }
        lines.extend(render_event(&Event::EffectiveConcurrencySelected {
            effective_concurrency: total,
        }));
        lines.extend(render_event(&Event::DiscoveryCompleted(discovery(
            total, total, total,
        ))));
    }

    for stage in [
        InfrastructureErrorStage::RequestValidation,
        InfrastructureErrorStage::Discovery,
        InfrastructureErrorStage::Intake,
        InfrastructureErrorStage::FormIdDatabaseAccess,
        InfrastructureErrorStage::Initialization,
        InfrastructureErrorStage::InternalInvariant,
    ] {
        for path in [None, Some(PathBuf::from("C:/CLASSIC/data"))] {
            lines.extend(render_infrastructure_error(&InfrastructureError {
                stage,
                message: "a diagnostic".to_string(),
                path,
                observer_delivery_failure: None,
            }));
        }
    }

    let identity = YamlDataContentIdentity::from_bytes(b"contents");
    for error in [
        ResumeError::ContinuationConsumed,
        ResumeError::LocalIgnoreResetConflict(LocalIgnoreResetConflictError {
            expected_identity: identity.clone(),
            actual_identity: Some(identity.clone()),
            backup_path: Some(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml.bak")),
        }),
        ResumeError::LocalIgnoreResetConflict(LocalIgnoreResetConflictError {
            expected_identity: identity.clone(),
            actual_identity: None,
            backup_path: None,
        }),
        ResumeError::LocalIgnoreResetBackupFailure(reset_failure()),
        ResumeError::LocalIgnoreResetReplacementFailure(LocalIgnoreResetFailure {
            path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml"),
            stage: None,
            message: "no stage was reached".to_string(),
        }),
        ResumeError::LocalIgnoreResetDurabilityUnknown(Box::new(
            LocalIgnoreResetDurabilityUnknownError {
                path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml"),
                backup_path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml.bak"),
                malformed_identity: identity.clone(),
                backup_identity: identity.clone(),
                replacement_identity: identity.clone(),
                message: "durability unconfirmed".to_string(),
            },
        )),
        ResumeError::Infrastructure(InfrastructureError {
            stage: InfrastructureErrorStage::Discovery,
            message: "a diagnostic".to_string(),
            path: None,
            observer_delivery_failure: None,
        }),
    ] {
        lines.extend(render_resume_error(&error));
    }

    // The Installed YAML Data block, exercised through `render_run_result`,
    // `render_installed_yaml_data`, and `render_installed_yaml_data_warning` purely in memory.
    let all_diagnostics: Vec<InstalledYamlDataRunDiagnostic> = [
        InstalledYamlDataRunDiagnosticKind::CacheUnavailable,
        InstalledYamlDataRunDiagnosticKind::Missing,
        InstalledYamlDataRunDiagnosticKind::Read,
        InstalledYamlDataRunDiagnosticKind::InvalidUtf8,
        InstalledYamlDataRunDiagnosticKind::Parse,
        InstalledYamlDataRunDiagnosticKind::InvalidSchema,
        InstalledYamlDataRunDiagnosticKind::IncompatibleSchema,
        InstalledYamlDataRunDiagnosticKind::InvalidRoleData,
        InstalledYamlDataRunDiagnosticKind::LocalIgnoreGenerated,
        InstalledYamlDataRunDiagnosticKind::LocalIgnoreReset,
    ]
    .into_iter()
    .flat_map(|kind| {
        [
            InstalledYamlDataRunDiagnostic::new(
                Some(InstalledYamlDataRole::Main),
                Some(InstalledYamlDataProvenance::Bundled),
                Some(PathBuf::from("C:/CLASSIC/main.yaml")),
                kind,
                "a diagnostic",
            ),
            InstalledYamlDataRunDiagnostic::new(None, None, None, kind, "a diagnostic"),
        ]
    })
    .collect();
    let reset_receipt = LocalIgnoreResetRunData {
        local_ignore_path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml"),
        backup_path: PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml.bak"),
        malformed_identity: identity.clone(),
        backup_identity: identity.clone(),
        replacement_identity: identity,
    };

    for provenance in [
        InstalledYamlDataProvenance::Updated,
        InstalledYamlDataProvenance::Previous,
        InstalledYamlDataProvenance::Bundled,
    ] {
        for bytes in [b"x".as_slice(), b"longer contents".as_slice()] {
            let file_identity = YamlDataContentIdentity::from_bytes(bytes);
            let mut data = installed_yaml_data();
            data.main = InspectedYamlDataFile::new(
                InstalledYamlDataRole::Main,
                provenance,
                SchemaVersion::new(9, 0),
                file_identity.clone(),
            );
            data.game_file = InspectedYamlDataFile::new(
                InstalledYamlDataRole::Game,
                provenance,
                SchemaVersion::new(9, 0),
                file_identity,
            );
            lines.extend(render_installed_yaml_data(&data));
        }
    }
    for state in [
        LocalIgnoreRunState::Existing,
        LocalIgnoreRunState::Generated,
        LocalIgnoreRunState::RecoveryRequired,
        LocalIgnoreRunState::ProceedWithoutIgnore,
        LocalIgnoreRunState::ResetToDefault,
    ] {
        for bytes in [b"x".as_slice(), b"longer contents".as_slice()] {
            let mut data = installed_yaml_data();
            data.local_ignore_state = state;
            data.local_ignore_identity = YamlDataContentIdentity::from_bytes(bytes);
            data.diagnostics = all_diagnostics.clone();
            if state == LocalIgnoreRunState::ResetToDefault {
                data.local_ignore_reset = Some(reset_receipt.clone());
            }
            lines.extend(render_installed_yaml_data(&data));
            lines.extend(render_installed_yaml_data_warning(&data));
        }
    }
    let mut embedded_run = run_result(RunStatus::Completed);
    let mut embedded_data = installed_yaml_data();
    embedded_data.local_ignore_state = LocalIgnoreRunState::ResetToDefault;
    embedded_data.local_ignore_reset = Some(reset_receipt);
    embedded_data.diagnostics = all_diagnostics;
    embedded_run.installed_yaml_data = Some(embedded_data);
    lines.extend(render_run_result(&embedded_run));

    // The Local Ignore recovery prompt, in every shape it takes. Its decision descriptions
    // are segment lists rather than lines, so they are wrapped as lines here: the invariant
    // tests below read segments, and prose reaching a user through a description must be held
    // to the same rule as prose reaching one through a line.
    //
    // The wording itself is pinned in `recovery_tests.rs`, beside the module that renders it.
    // What this adds is coverage by the crate-wide invariants, which no per-module test file
    // can give it — a description that grew a placeholder or a re-derived plural would escape
    // every check in this crate if the prompt were absent from this corpus.
    let mut prompts = vec![render_local_ignore_recovery(None, None)];
    for reset_available in [true, false] {
        let mut paused = installed_yaml_data();
        paused.local_ignore_state = LocalIgnoreRunState::RecoveryRequired;
        paused.local_ignore_reset_available = reset_available;
        paused.diagnostics.push(InstalledYamlDataRunDiagnostic::new(
            None,
            None,
            Some(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml")),
            InstalledYamlDataRunDiagnosticKind::Parse,
            "a diagnostic",
        ));
        for retained_logs in [None, Some(1), Some(2)] {
            prompts.push(render_local_ignore_recovery(Some(&paused), retained_logs));
        }
    }
    for prompt in prompts {
        lines.extend(prompt.context_lines);
        lines.extend(prompt.lines);
        lines.extend(prompt.decisions.into_iter().map(|description| DisplayLine {
            severity: Notice,
            segments: description.description,
        }));
    }
    for retained_logs in [1, 2] {
        lines.push(render_resuming_line(retained_logs));
    }

    for value in [
        SavedGameSpecificValue::GameVersion,
        SavedGameSpecificValue::FcxMode,
        SavedGameSpecificValue::CustomScanFolder,
        SavedGameSpecificValue::SetupFolders,
    ] {
        lines.push(render_launch_diagnostic(&not_applied(value)));
    }
    lines.extend(render_launch_diagnostics(
        &malformed_settings_launch_diagnostics(),
    ));

    for rejected in [0, 1, 2] {
        lines.extend(render_discovery_rejections(&discovery(1, rejected, 0)));
    }
    for policy in [
        ObserverFailurePolicy::CancelRun,
        ObserverFailurePolicy::ContinueRun,
    ] {
        lines.push(render_observer_delivery_failure(policy));
    }

    for &status in GameSetupIntakeStatus::VARIANTS {
        let mut setup = empty_setup(status);
        setup.message = Some("a setup message".to_string());
        setup.checks = GameSetupCheckState::VARIANTS
            .iter()
            .zip(GameSetupCheckKind::VARIANTS.iter().cycle())
            .map(|(&state, &kind)| GameSetupCheck {
                kind,
                state,
                message: "a check message".to_string(),
                details: vec!["a check detail".to_string()],
            })
            .collect();
        setup.path_updates = GameSetupPathUpdateKind::VARIANTS
            .iter()
            .map(|&kind| GameSetupPathUpdate {
                kind,
                path: PathBuf::from("C:/Games/Fallout 4"),
            })
            .collect();
        setup.configuration_issues = IssueSeverity::VARIANTS
            .iter()
            .enumerate()
            .map(|(index, &severity)| ConfigIssue {
                file_path: PathBuf::from("C:/Games/Fallout 4/Fallout4.ini"),
                section: if index % 2 == 0 {
                    "Display".to_string()
                } else {
                    String::new()
                },
                setting: "iPresentInterval".to_string(),
                current_value: "1".to_string(),
                recommended_value: "0".to_string(),
                description: "Disable VSync".to_string(),
                severity,
            })
            .collect();
        setup.actions = GameSetupRequiredAction::VARIANTS.to_vec();
        setup.fatal_errors = vec!["a fatal setup error".to_string()];
        setup.rendered_report = "# raw markdown report".to_string();
        lines.extend(render_setup_result(&setup));
    }

    lines
}

/// Verifies no fixed-prose segment carries a placeholder character.
///
/// A placeholder in core-owned prose would mean core had gone back to interpolating, which
/// is the practice that produced the duplicated pluralization helpers this crate replaces.
/// Counts, paths, and names travel as their own segments precisely so no sentence has a hole
/// in it for an adapter to fill.
#[test]
fn fixed_prose_never_carries_a_placeholder() {
    const PLACEHOLDERS: [char; 4] = ['{', '}', '%', '$'];

    for line in rendered_corpus() {
        for segment in line.segments {
            let prose = match segment {
                Text(text) | Label(text) => text,
                Count { .. } | Path(_) | DisplaySegment::Name(_) | Emphasis(_) => continue,
            };
            assert!(
                !prose.contains(PLACEHOLDERS),
                "fixed prose {prose:?} carries a placeholder character"
            );
        }
    }
}

/// Verifies the selected-file line never opens on the role's Display Label.
///
/// `InstalledYamlDataRole`'s label is asymmetric on purpose: `Main` names a glossary domain
/// term and `game` is the ordinary adjective in "selected-game YAML Data". That is correct
/// where the label was designed to appear — mid-sentence, as in
/// `no usable Installed YAML Data source for game` — and wrong at the start of a line, where
/// `game YAML Data: bundled …` sitting under `Main YAML Data: bundled …` reads as a
/// capitalization bug rather than as the distinction it is.
///
/// Deliberately narrow. A general "no line opens on a lowercase label" rule would be wrong:
/// the per-event progress lines open on lowercase participles by design, so that a frontend
/// which upper-cases a line-initial word applies one rule to all four rather than
/// compensating for two shapes.
#[test]
fn a_selected_file_line_never_opens_on_its_role_label() {
    let data = installed_yaml_data();
    let lines = render_installed_yaml_data(&data);

    for (role, line) in [
        (InstalledYamlDataRole::Main, &lines[1]),
        (InstalledYamlDataRole::Game, &lines[2]),
    ] {
        assert_eq!(
            line.segments.first(),
            Some(&Text("Selected")),
            "the {role:?} line opens on something other than fixed prose"
        );
    }
}

/// Verifies every count's noun agrees with its value's grammatical number.
///
/// This is what stops a run reporting "1 logs". Agreement is already structural — a renderer
/// names a noun pair and never picks between its forms — so this test guards the seam that
/// structure cannot: a noun reaching a segment without being registered as a pair at all.
#[test]
fn every_count_agrees_with_its_value() {
    let mut counted = 0_usize;

    for line in rendered_corpus() {
        for segment in line.segments {
            let DisplaySegment::Count { value, noun } = segment else {
                continue;
            };
            let pair = registered_noun(noun)
                .unwrap_or_else(|| panic!("{noun:?} is not a registered counted noun"));
            assert_eq!(
                noun,
                pair.for_value(value),
                "{value} does not agree with the noun {noun:?}"
            );
            counted += 1;
        }
    }

    assert!(counted > 0, "the corpus rendered no counts to check");
}

/// Verifies every registered noun reaches the corpus in both grammatical numbers.
///
/// The agreement test above can only check the counts it is shown, so a noun the corpus
/// never renders in the singular would let it pass while checking nothing about the form a
/// user is most likely to notice. This is the test that fails when a fixture stops covering
/// a form — or when a noun is registered and then never counted with at all.
#[test]
fn the_corpus_exercises_every_noun_in_both_numbers() {
    let mut seen: Vec<&'static str> = Vec::new();
    for line in rendered_corpus() {
        for segment in line.segments {
            if let DisplaySegment::Count { noun, .. } = segment {
                seen.push(noun);
            }
        }
    }

    for noun in COUNTED_NOUNS {
        let singular = noun.for_value(1);
        let plural = noun.for_value(2);
        assert!(
            seen.contains(&singular),
            "no fixture renders {singular:?} in the singular"
        );
        assert!(
            seen.contains(&plural),
            "no fixture renders {plural:?} in the plural"
        );
    }
}
