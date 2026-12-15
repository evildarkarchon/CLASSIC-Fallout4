use classic_scanlog_core::scan_run::contract::{RunResult, RunStatus, SettledRunResult};

use super::*;

#[test]
fn oneshot_yields_value_exactly_once_even_after_clone() {
    let original = OneShot::new(42usize);
    let cloned = original.clone();

    assert_eq!(original.take(), Some(42));
    assert_eq!(original.take(), None);
    assert_eq!(cloned.take(), None);
}

#[test]
fn project_terminal_run_result_distinguishes_clean_completed_from_non_clean_outcomes() {
    let clean = RunResult::from(SettledRunResult {
        status: RunStatus::Completed,
        discovery: None,
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: Some(2),
        message: None,
        total: 1,
        succeeded: 1,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    });
    let projected_clean = project_terminal_run_result(&clean);
    assert!(projected_clean.is_clean_completed);
    assert_eq!(projected_clean.terminal_percent, 100.0);

    let no_logs = RunResult::from(SettledRunResult {
        status: RunStatus::NoCrashLogsFound,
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
    let projected_no_logs = project_terminal_run_result(&no_logs);
    assert!(!projected_no_logs.is_clean_completed);

    let failed = RunResult::from(SettledRunResult {
        status: RunStatus::Completed,
        discovery: None,
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: Some(1),
        message: None,
        total: 1,
        succeeded: 0,
        failed: 1,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    });
    let projected_failed = project_terminal_run_result(&failed);
    assert!(!projected_failed.is_clean_completed);
}
