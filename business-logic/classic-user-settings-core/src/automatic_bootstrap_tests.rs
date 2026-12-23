//! Unit tests for `AutomaticBootstrapOutcome::startup_log_entries`.

use super::*;
use crate::{StartupLogEntry, StartupLogLevel};

#[test]
fn not_required_emits_no_log_entries() {
    assert!(
        AutomaticBootstrapOutcome::NotRequired
            .startup_log_entries()
            .is_empty()
    );
}

#[test]
fn bootstrapped_emits_single_info_entry() {
    let outcome = AutomaticBootstrapOutcome::Bootstrapped {
        revision: Revision::Missing,
    };

    assert_eq!(
        outcome.startup_log_entries(),
        vec![StartupLogEntry {
            level: StartupLogLevel::Info,
            message: "Silent Startup Bootstrap created canonical CLASSIC Settings.yaml".to_string(),
        }]
    );
}

#[test]
fn conflict_emits_warning_naming_expected_and_actual_revisions() {
    let outcome = AutomaticBootstrapOutcome::Conflict {
        expected_revision: Revision::Missing,
        actual_revision: Revision::Unavailable,
    };

    assert_eq!(
        outcome.startup_log_entries(),
        vec![StartupLogEntry {
            level: StartupLogLevel::Warning,
            message: "User Settings bootstrap conflict (expected missing, found unavailable); opening latest User Settings".to_string(),
        }]
    );
}

#[test]
fn failed_emits_warning_with_error_code_and_message() {
    let outcome = AutomaticBootstrapOutcome::Failed(UserSettingsCommitError::new(
        "commit_lock_open_failed",
        "access denied",
    ));

    assert_eq!(
        outcome.startup_log_entries(),
        vec![StartupLogEntry {
            level: StartupLogLevel::Warning,
            message: "User Settings bootstrap failed [commit_lock_open_failed]: access denied; continuing with in-memory published defaults".to_string(),
        }]
    );
}
