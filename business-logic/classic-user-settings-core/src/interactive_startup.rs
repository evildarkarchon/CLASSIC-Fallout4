//! Single-pass interactive User Settings startup (ADR-0016).
//!
//! Interactive frontends (`classic-gui`, `classic-tui`, and `classic-iced`) call
//! [`prepare_interactive_startup`] once at launch. It enforces Silent Startup Migration before
//! Silent Startup Bootstrap and returns the opened [`UserSettings`] snapshot together with both
//! outcomes for silent logging, reading disk once on a normal current canonical document while
//! keeping [`UserSettings::open`] strictly read-only.

use crate::automatic_bootstrap::bootstrap_if_missing;
use crate::automatic_migration::migrate_opened_if_required;
use crate::{
    AutomaticBootstrapOutcome, AutomaticMigrationOutcome, CommitEligibility, Revision,
    StartupLogEntry, UserSettings,
};
use std::path::Path;

/// Result of preparing User Settings for an interactive frontend in one pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractiveStartupOutcome {
    /// Final opened User Settings snapshot after any silent startup migration or bootstrap.
    pub settings: UserSettings,
    /// Outcome of Silent Startup Migration (always evaluated before bootstrap).
    pub migration: AutomaticMigrationOutcome,
    /// Outcome of Silent Startup Bootstrap (skipped when migration was required or a file existed).
    pub bootstrap: AutomaticBootstrapOutcome,
}

impl InteractiveStartupOutcome {
    /// Projects structured log entries for both Silent Startup Migration and Silent Startup
    /// Bootstrap in startup execution order (migration before bootstrap).
    #[must_use]
    pub fn startup_log_entries(&self) -> Vec<StartupLogEntry> {
        let mut entries = self.migration.startup_log_entries();
        entries.extend(self.bootstrap.startup_log_entries());
        entries
    }
}

/// Prepares User Settings for an interactive frontend in one pass (ADR-0016).
///
/// Opens User Settings once and returns the resulting snapshot together with the
/// Silent Startup Migration and Silent Startup Bootstrap outcomes for silent logging:
/// - On a current canonical document, performs no writes and returns that snapshot directly.
/// - On a document requiring migration, runs Silent Startup Migration and skips Silent Startup
///   Bootstrap, reopening once on `Applied` or `Conflict` and returning the read-only snapshot on
///   `Unavailable` or `Failed`.
/// - On a missing document, runs Silent Startup Bootstrap, reopening once on `Bootstrapped` or
///   `Conflict` and returning in-memory published defaults on `Failed`.
/// - On malformed, older, future-major, or unreadable documents, leaves disk untouched and
///   returns the degraded snapshot.
pub fn prepare_interactive_startup(classic_root: impl AsRef<Path>) -> InteractiveStartupOutcome {
    let classic_root = classic_root.as_ref();
    let settings = UserSettings::open(classic_root);
    if settings.commit_eligibility() == CommitEligibility::RequiresMigration {
        let migration = migrate_opened_if_required(classic_root, &settings);
        let final_settings = match migration {
            AutomaticMigrationOutcome::Applied(_) | AutomaticMigrationOutcome::Conflict { .. } => {
                UserSettings::open(classic_root)
            }
            AutomaticMigrationOutcome::Unavailable(_)
            | AutomaticMigrationOutcome::Failed(_)
            | AutomaticMigrationOutcome::NotRequired => settings,
        };
        return InteractiveStartupOutcome {
            settings: final_settings,
            migration,
            bootstrap: AutomaticBootstrapOutcome::NotRequired,
        };
    }

    if matches!(settings.revision(), Revision::Missing) {
        let bootstrap = bootstrap_if_missing(classic_root, &settings);
        let final_settings = match bootstrap {
            AutomaticBootstrapOutcome::Bootstrapped { .. }
            | AutomaticBootstrapOutcome::Conflict { .. } => UserSettings::open(classic_root),
            AutomaticBootstrapOutcome::Failed(_) | AutomaticBootstrapOutcome::NotRequired => {
                settings
            }
        };
        return InteractiveStartupOutcome {
            settings: final_settings,
            migration: AutomaticMigrationOutcome::NotRequired,
            bootstrap,
        };
    }

    InteractiveStartupOutcome {
        settings,
        migration: AutomaticMigrationOutcome::NotRequired,
        bootstrap: AutomaticBootstrapOutcome::NotRequired,
    }
}

#[cfg(test)]
#[path = "interactive_startup_tests.rs"]
mod tests;
