//! Silent, startup-time application of a required User Settings migration.
//!
//! Frontends call [`migrate_if_required`] once, before they first open User Settings, so a
//! document in a legacy shape or location transitions to the canonical store without asking the
//! user anything. The transition reuses the explicit plan/apply pipeline unchanged: the original
//! bytes are retained as a verified backup before publication, and a failed publication is rolled
//! back by the core. Ordinary [`UserSettings::open`] calls and commits still never migrate.

use crate::{
    CommitEligibility, MigrationDiagnostic, MigrationPlanningOutcome, Revision, StartupLogEntry,
    UserSettings, UserSettingsMigrationApplyOutcome, UserSettingsMigrationError,
    UserSettingsMigrationReceipt,
};
use std::path::Path;

/// Result of silently applying a required User Settings migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutomaticMigrationOutcome {
    /// The document is missing, current, or only eligible for optional canonicalization, so
    /// nothing was written.
    NotRequired,
    /// The required migration was published and reopened; the receipt names the verified backup.
    Applied(UserSettingsMigrationReceipt),
    /// The document requires migration but no trusted migration edge exists, so it stays
    /// read-only and nothing was written.
    Unavailable(Vec<MigrationDiagnostic>),
    /// Another process changed the document between planning and publication, so nothing was
    /// written. The next startup retries against the new revision.
    Conflict {
        /// Revision the migration was planned against.
        expected_revision: Revision,
        /// Revision found after acquiring cross-process coordination.
        actual_revision: Revision,
    },
    /// Backup, publication, or verification failed; the core rolled back any publication.
    Failed(UserSettingsMigrationError),
}

impl AutomaticMigrationOutcome {
    /// Projects structured log entries describing this Silent Startup Migration outcome.
    ///
    /// - `NotRequired` emits no entries.
    /// - `Applied` emits one `Info` entry.
    /// - `Unavailable` emits one `Warning` per `[code]: message` diagnostic, or a fallback
    ///   `Warning` if no diagnostics were recorded.
    /// - `Conflict` and `Failed` each emit one `Warning` entry.
    #[must_use]
    pub fn startup_log_entries(&self) -> Vec<StartupLogEntry> {
        match self {
            Self::NotRequired => Vec::new(),
            Self::Applied(_) => vec![StartupLogEntry::info(
                "Silent Startup Migration migrated User Settings to canonical layout",
            )],
            Self::Unavailable(diagnostics) if diagnostics.is_empty() => {
                vec![StartupLogEntry::warning(
                    "User Settings migration unavailable; continuing read-only",
                )]
            }
            Self::Unavailable(diagnostics) => diagnostics
                .iter()
                .map(|diagnostic| {
                    StartupLogEntry::warning(format!(
                        "User Settings migration unavailable [{}]: {}",
                        diagnostic.code(),
                        diagnostic.message()
                    ))
                })
                .collect(),
            Self::Conflict {
                expected_revision,
                actual_revision,
            } => vec![StartupLogEntry::warning(format!(
                "User Settings migration conflict (expected {}, found {}); migration will be retried on the next start",
                expected_revision.token(),
                actual_revision.token()
            ))],
            Self::Failed(error) => vec![StartupLogEntry::warning(format!(
                "User Settings migration failed [{}]: {}",
                error.code(),
                error.message()
            ))],
        }
    }
}

/// Applies the required User Settings migration at `classic_root`, if there is one.
///
/// Only documents whose commit eligibility is [`CommitEligibility::RequiresMigration`] are
/// touched; optional alias canonicalization of an already-current document is left for an
/// explicit plan. Every outcome other than [`AutomaticMigrationOutcome::Applied`] leaves the
/// filesystem as it was, so callers may report non-applied outcomes as diagnostics and continue
/// with an ordinary open.
pub fn migrate_if_required(classic_root: impl AsRef<Path>) -> AutomaticMigrationOutcome {
    let classic_root = classic_root.as_ref();
    let settings = UserSettings::open(classic_root);
    migrate_opened_if_required(classic_root, &settings)
}

/// Applies the required User Settings migration against an already-opened [`UserSettings`]
/// snapshot.
pub(crate) fn migrate_opened_if_required(
    classic_root: &Path,
    settings: &UserSettings,
) -> AutomaticMigrationOutcome {
    if settings.commit_eligibility() != CommitEligibility::RequiresMigration {
        return AutomaticMigrationOutcome::NotRequired;
    }
    let plan = match settings.plan_migration() {
        MigrationPlanningOutcome::Planned(plan) if plan.required() => plan,
        // An optional-only plan cannot clear a migration requirement; treat it like no plan.
        MigrationPlanningOutcome::Planned(_) | MigrationPlanningOutcome::NotRequired => {
            return AutomaticMigrationOutcome::NotRequired;
        }
        MigrationPlanningOutcome::Unsupported(diagnostics) => {
            return AutomaticMigrationOutcome::Unavailable(diagnostics);
        }
    };
    match plan.apply(classic_root) {
        Ok(UserSettingsMigrationApplyOutcome::Applied(receipt)) => {
            AutomaticMigrationOutcome::Applied(receipt)
        }
        Ok(UserSettingsMigrationApplyOutcome::Conflict {
            expected_revision,
            actual_revision,
        }) => AutomaticMigrationOutcome::Conflict {
            expected_revision,
            actual_revision,
        },
        Err(error) => AutomaticMigrationOutcome::Failed(error),
    }
}

#[cfg(test)]
#[path = "automatic_migration_tests.rs"]
mod tests;
