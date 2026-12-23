//! Unit tests for `AutomaticMigrationOutcome::startup_log_entries`.

use super::*;
use crate::{StartupLogEntry, StartupLogLevel};

#[test]
fn not_required_emits_no_log_entries() {
    assert!(
        AutomaticMigrationOutcome::NotRequired
            .startup_log_entries()
            .is_empty()
    );
}

#[test]
fn applied_emits_single_info_entry() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("CLASSIC Settings.yaml"),
        "fcx_mode: true\nupdate_check: false\n",
    )
    .unwrap();

    let outcome = migrate_if_required(root.path());
    assert!(matches!(outcome, AutomaticMigrationOutcome::Applied(_)));

    assert_eq!(
        outcome.startup_log_entries(),
        vec![StartupLogEntry {
            level: StartupLogLevel::Info,
            message: "Silent Startup Migration migrated User Settings to canonical layout"
                .to_string(),
        }]
    );
}

#[test]
fn unavailable_emits_one_warning_per_diagnostic_with_code_and_message() {
    let outcome = AutomaticMigrationOutcome::Unavailable(vec![
        MigrationDiagnostic::new("unsupported_schema_version_gap", "schema 0.9 unsupported"),
        MigrationDiagnostic::new("migration_source_untrusted", "corrupt header"),
    ]);

    assert_eq!(
        outcome.startup_log_entries(),
        vec![
            StartupLogEntry {
                level: StartupLogLevel::Warning,
                message: "User Settings migration unavailable [unsupported_schema_version_gap]: schema 0.9 unsupported".to_string(),
            },
            StartupLogEntry {
                level: StartupLogLevel::Warning,
                message: "User Settings migration unavailable [migration_source_untrusted]: corrupt header".to_string(),
            },
        ]
    );
}

#[test]
fn unavailable_with_empty_diagnostics_emits_fallback_warning() {
    let outcome = AutomaticMigrationOutcome::Unavailable(Vec::new());

    assert_eq!(
        outcome.startup_log_entries(),
        vec![StartupLogEntry {
            level: StartupLogLevel::Warning,
            message: "User Settings migration unavailable; continuing read-only".to_string(),
        }]
    );
}

#[test]
fn conflict_emits_warning_naming_expected_and_actual_revisions() {
    let outcome = AutomaticMigrationOutcome::Conflict {
        expected_revision: Revision::Missing,
        actual_revision: Revision::Unavailable,
    };

    assert_eq!(
        outcome.startup_log_entries(),
        vec![StartupLogEntry {
            level: StartupLogLevel::Warning,
            message: "User Settings migration conflict (expected missing, found unavailable); migration will be retried on the next start".to_string(),
        }]
    );
}

#[test]
fn failed_emits_warning_with_error_code_and_message() {
    let outcome = AutomaticMigrationOutcome::Failed(UserSettingsMigrationError::new(
        "migration_backup_directory_failed",
        "could not create backup dir",
    ));

    assert_eq!(
        outcome.startup_log_entries(),
        vec![StartupLogEntry {
            level: StartupLogLevel::Warning,
            message: "User Settings migration failed [migration_backup_directory_failed]: could not create backup dir".to_string(),
        }]
    );
}
