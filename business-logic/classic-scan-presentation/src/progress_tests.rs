use super::ScanProgressTracker;
use classic_scanlog_core::scan_run::contract::{
    Event, LogDisposition, LogEvent, RunResult, SettledRunResult,
};
use classic_scanlog_core::{
    CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource, CrashLogScanRunStatus,
    ScanProgressPhase,
};
use std::path::PathBuf;

fn discovery_event(names: &[&str]) -> Event {
    Event::DiscoveryCompleted(CrashLogScanDiscoveryResult {
        source: CrashLogScanDiscoverySource::Targeted,
        accepted_logs: names
            .iter()
            .map(|name| PathBuf::from(format!("C:/Crash Logs/{name}")))
            .collect(),
        rejected_inputs: Vec::new(),
        searched_locations: vec![PathBuf::from("C:/Crash Logs")],
    })
}

fn log_event(discovery_index: usize, name: &str, completed: usize, total: usize) -> LogEvent {
    LogEvent {
        discovery_index,
        crash_log: PathBuf::from(format!("C:/Crash Logs/{name}")),
        completed,
        total,
    }
}

fn run_result_with_counts(
    status: CrashLogScanRunStatus,
    total: usize,
    succeeded: usize,
    failed: usize,
    unsolved: usize,
    cancelled: usize,
) -> RunResult {
    RunResult::from(SettledRunResult {
        status,
        discovery: None,
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: None,
        message: None,
        total,
        succeeded,
        failed,
        unsolved,
        cancelled,
        logs: Vec::new(),
        observer_delivery_failure: None,
    })
}

#[test]
fn canonical_two_log_progression_matches_expected_percentages() {
    let mut tracker = ScanProgressTracker::new();
    assert_eq!(tracker.progress_percent(), 0.0);
    assert_eq!(tracker.total_logs(), 0);
    assert_eq!(tracker.effective_concurrency(), None);

    assert_eq!(
        tracker.observe(&discovery_event(&["one.log", "two.log"])),
        0.0
    );
    assert_eq!(tracker.total_logs(), 2);
    assert_eq!(tracker.effective_concurrency(), None);

    assert_eq!(
        tracker.observe(&Event::EffectiveConcurrencySelected {
            effective_concurrency: 2,
        }),
        0.0
    );
    assert_eq!(tracker.effective_concurrency(), Some(2));

    let steps = [
        (Event::LogQueued(log_event(0, "one.log", 0, 2)), 0.0),
        (Event::LogStarted(log_event(0, "one.log", 0, 2)), 4.0),
        (
            Event::LogPhase {
                log: log_event(0, "one.log", 0, 2),
                phase: ScanProgressPhase::Analyze,
            },
            41.0,
        ),
        (
            Event::LogFinished {
                log: log_event(0, "one.log", 1, 2),
                disposition: LogDisposition::Succeeded,
            },
            50.0,
        ),
        (
            Event::LogFinished {
                log: log_event(1, "two.log", 2, 2),
                disposition: LogDisposition::Succeeded,
            },
            100.0,
        ),
    ];

    let observed: Vec<f64> = steps
        .iter()
        .map(|(event, _)| tracker.observe(event))
        .collect();
    let expected: Vec<f64> = steps.iter().map(|(_, pct)| *pct).collect();
    assert_eq!(observed, expected);
    assert_eq!(tracker.progress_percent(), 100.0);
}

#[test]
fn single_log_ladder_pins_every_canonical_stage_weight() {
    let mut tracker = ScanProgressTracker::new();
    tracker.observe(&discovery_event(&["only.log"]));

    let stages = [
        (Event::LogQueued(log_event(0, "only.log", 0, 1)), 0.0),
        (Event::LogStarted(log_event(0, "only.log", 0, 1)), 8.0),
        (
            Event::LogPhase {
                log: log_event(0, "only.log", 0, 1),
                phase: ScanProgressPhase::Setup,
            },
            15.0,
        ),
        (
            Event::LogPhase {
                log: log_event(0, "only.log", 0, 1),
                phase: ScanProgressPhase::Parse,
            },
            40.0,
        ),
        (
            Event::LogPhase {
                log: log_event(0, "only.log", 0, 1),
                phase: ScanProgressPhase::Analyze,
            },
            82.0,
        ),
        (
            Event::LogPhase {
                log: log_event(0, "only.log", 0, 1),
                phase: ScanProgressPhase::Finalize,
            },
            95.0,
        ),
        (
            Event::LogFinished {
                log: log_event(0, "only.log", 1, 1),
                disposition: LogDisposition::Succeeded,
            },
            100.0,
        ),
    ];

    for (event, expected) in stages {
        let actual = tracker.observe(&event);
        assert_eq!(
            actual, expected,
            "unexpected stage percentage for {event:?}"
        );
    }
}

#[test]
fn concurrent_in_flight_logs_sum_across_discovery_indices() {
    let mut tracker = ScanProgressTracker::new();
    tracker.observe(&discovery_event(&["one.log", "two.log"]));

    // Log 0 reaches Parse (0.40) while log 1 reaches Analyze (0.82):
    // combined work is (0.40 + 0.82) / 2 = 61.0%.
    assert_eq!(
        tracker.observe(&Event::LogPhase {
            log: log_event(0, "one.log", 0, 2),
            phase: ScanProgressPhase::Parse,
        }),
        20.0
    );
    assert_eq!(
        tracker.observe(&Event::LogPhase {
            log: log_event(1, "two.log", 0, 2),
            phase: ScanProgressPhase::Analyze,
        }),
        61.0
    );
    // Log 0 finishes (1.00) while log 1 remains in Analyze (0.82):
    // combined work is (1.00 + 0.82) / 2 = 91.0%.
    assert_eq!(
        tracker.observe(&Event::LogFinished {
            log: log_event(0, "one.log", 1, 2),
            disposition: LogDisposition::Succeeded,
        }),
        91.0
    );
    assert_eq!(
        tracker.observe(&Event::LogFinished {
            log: log_event(1, "two.log", 2, 2),
            disposition: LogDisposition::Succeeded,
        }),
        100.0
    );
}

#[test]
fn late_and_out_of_order_phase_events_never_regress_progress() {
    let mut tracker = ScanProgressTracker::new();
    tracker.observe(&discovery_event(&["one.log", "two.log"]));

    let analyzed = tracker.observe(&Event::LogPhase {
        log: log_event(0, "one.log", 0, 2),
        phase: ScanProgressPhase::Analyze,
    });
    assert_eq!(analyzed, 41.0);

    // A late Parse or LogStarted for log 0 must not regress log 0 or the aggregate.
    assert_eq!(
        tracker.observe(&Event::LogPhase {
            log: log_event(0, "one.log", 0, 2),
            phase: ScanProgressPhase::Parse,
        }),
        41.0
    );
    assert_eq!(
        tracker.observe(&Event::LogStarted(log_event(0, "one.log", 0, 2))),
        41.0
    );

    // Finish log 0, then replay an earlier phase for log 0 while log 1 advances.
    assert_eq!(
        tracker.observe(&Event::LogFinished {
            log: log_event(0, "one.log", 1, 2),
            disposition: LogDisposition::Succeeded,
        }),
        50.0
    );
    assert_eq!(
        tracker.observe(&Event::LogPhase {
            log: log_event(0, "one.log", 0, 2),
            phase: ScanProgressPhase::Setup,
        }),
        50.0
    );
    // Log 1 advancing to Parse must still build on log 0's full 1.00 completion weight (70.0%),
    // proving the late Setup did not downgrade log 0's stored stage either.
    assert_eq!(
        tracker.observe(&Event::LogPhase {
            log: log_event(1, "two.log", 1, 2),
            phase: ScanProgressPhase::Parse,
        }),
        70.0
    );
}

#[test]
fn terminal_failed_and_unsolved_logs_contribute_full_completion_weight() {
    let mut tracker = ScanProgressTracker::new();
    tracker.observe(&discovery_event(&["failed.log", "unsolved.log"]));

    assert_eq!(
        tracker.observe(&Event::LogFinished {
            log: log_event(0, "failed.log", 1, 2),
            disposition: LogDisposition::Failed,
        }),
        50.0
    );
    assert_eq!(
        tracker.observe(&Event::LogFinished {
            log: log_event(1, "unsolved.log", 2, 2),
            disposition: LogDisposition::Unsolved,
        }),
        100.0
    );
}

#[test]
fn lazy_total_seeding_tracks_settled_runs_without_second_discovery() {
    // A fresh tracker created for post-discovery Local Ignore recovery settlement never observes
    // `DiscoveryCompleted`, only `EffectiveConcurrencySelected` and per-log events carrying
    // `log.total`.
    let mut tracker = ScanProgressTracker::new();
    assert_eq!(tracker.total_logs(), 0);

    assert_eq!(
        tracker.observe(&Event::EffectiveConcurrencySelected {
            effective_concurrency: 2,
        }),
        0.0
    );
    assert_eq!(tracker.total_logs(), 0);
    assert_eq!(tracker.effective_concurrency(), Some(2));

    assert_eq!(
        tracker.observe(&Event::LogQueued(log_event(0, "retained-1.log", 0, 2))),
        0.0
    );
    assert_eq!(tracker.total_logs(), 2);

    assert_eq!(
        tracker.observe(&Event::LogStarted(log_event(0, "retained-1.log", 0, 2))),
        4.0
    );
    assert_eq!(
        tracker.observe(&Event::LogPhase {
            log: log_event(0, "retained-1.log", 0, 2),
            phase: ScanProgressPhase::Analyze,
        }),
        41.0
    );
    assert_eq!(
        tracker.observe(&Event::LogFinished {
            log: log_event(0, "retained-1.log", 1, 2),
            disposition: LogDisposition::Succeeded,
        }),
        50.0
    );
    assert_eq!(
        tracker.observe(&Event::LogFinished {
            log: log_event(1, "retained-2.log", 2, 2),
            disposition: LogDisposition::Succeeded,
        }),
        100.0
    );
}

#[test]
fn zero_total_events_stay_at_zero_percent() {
    let mut tracker = ScanProgressTracker::new();
    assert_eq!(tracker.observe(&discovery_event(&[])), 0.0);
    assert_eq!(tracker.total_logs(), 0);
    assert_eq!(
        tracker.observe(&Event::LogStarted(log_event(0, "empty.log", 0, 0))),
        0.0
    );
    assert_eq!(tracker.progress_percent(), 0.0);
}

#[test]
fn terminal_percent_counts_succeeded_failed_and_unsolved_against_total() {
    let all_done = run_result_with_counts(CrashLogScanRunStatus::Completed, 4, 2, 1, 1, 0);
    assert_eq!(ScanProgressTracker::terminal_percent(&all_done), 100.0);

    let partial_cancelled = run_result_with_counts(CrashLogScanRunStatus::Cancelled, 3, 1, 1, 0, 1);
    assert_eq!(
        ScanProgressTracker::terminal_percent(&partial_cancelled),
        (2.0_f64 / 3.0) * 100.0
    );

    let none_processed = run_result_with_counts(CrashLogScanRunStatus::Cancelled, 3, 0, 0, 0, 3);
    assert_eq!(ScanProgressTracker::terminal_percent(&none_processed), 0.0);

    let zero_total = run_result_with_counts(CrashLogScanRunStatus::NoCrashLogsFound, 0, 0, 0, 0, 0);
    assert_eq!(ScanProgressTracker::terminal_percent(&zero_total), 0.0);
}
