//! Unit tests for `InteractiveStartupOutcome::startup_log_entries`.

use super::*;
use crate::{MigrationDiagnostic, StartupLogEntry, StartupLogLevel, UserSettingsCommitError};

#[test]
fn combines_migration_and_bootstrap_entries_in_startup_order() {
    let outcome = InteractiveStartupOutcome {
        settings: UserSettings::published_defaults(),
        migration: AutomaticMigrationOutcome::Unavailable(vec![
            MigrationDiagnostic::new("diag_one", "first reason"),
            MigrationDiagnostic::new("diag_two", "second reason"),
        ]),
        bootstrap: AutomaticBootstrapOutcome::Failed(UserSettingsCommitError::new(
            "commit_publish_failed",
            "read-only root",
        )),
    };

    assert_eq!(
        outcome.startup_log_entries(),
        vec![
            StartupLogEntry {
                level: StartupLogLevel::Warning,
                message: "User Settings migration unavailable [diag_one]: first reason".to_string(),
            },
            StartupLogEntry {
                level: StartupLogLevel::Warning,
                message: "User Settings migration unavailable [diag_two]: second reason"
                    .to_string(),
            },
            StartupLogEntry {
                level: StartupLogLevel::Warning,
                message: "User Settings bootstrap failed [commit_publish_failed]: read-only root; continuing with in-memory published defaults".to_string(),
            },
        ]
    );
}

#[test]
fn prepare_interactive_startup_emits_expected_entries_across_real_roots() {
    let root = tempfile::tempdir().unwrap();

    // Fresh root bootstraps with one Info entry.
    let first = prepare_interactive_startup(root.path());
    assert_eq!(
        first.startup_log_entries(),
        vec![StartupLogEntry {
            level: StartupLogLevel::Info,
            message: "Silent Startup Bootstrap created canonical CLASSIC Settings.yaml".to_string(),
        }]
    );

    // Second startup on current canonical document emits nothing.
    let second = prepare_interactive_startup(root.path());
    assert!(second.startup_log_entries().is_empty());

    // Unwritable missing root emits one Warning entry for failed bootstrap.
    let unwritable = root.path().join("missing-subdir");
    let failed = prepare_interactive_startup(&unwritable);
    let entries = failed.startup_log_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].level, StartupLogLevel::Warning);
    assert!(
        entries[0]
            .message
            .starts_with("User Settings bootstrap failed ["),
        "unexpected failed bootstrap message: {}",
        entries[0].message
    );
}
