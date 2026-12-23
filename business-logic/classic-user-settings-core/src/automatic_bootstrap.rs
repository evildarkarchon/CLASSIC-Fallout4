//! Silent, startup-time creation of a missing canonical User Settings document (ADR-0016).
//!
//! Invoked internally by [`crate::prepare_interactive_startup`] after Silent Startup Migration so
//! a fresh installation gets a complete `schema_version: "1.0"` `CLASSIC Settings.yaml` from the
//! Rust-owned published-default registry without prompting the user. Ordinary
//! [`UserSettings::open`] calls remain strictly read-only, and existing, legacy, or degraded
//! files are never overwritten.

use crate::{
    Revision, StartupLogEntry, UserSettings, UserSettingsCommitError, UserSettingsCommitOutcome,
    UserSettingsUpdate, UserSettingsUpdatePreview,
};
use std::path::Path;

/// Result of silently bootstrapping a missing User Settings document at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutomaticBootstrapOutcome {
    /// A canonical or legacy User Settings document already exists (current, migration-required,
    /// malformed, or unreadable), so nothing was written.
    NotRequired,
    /// No User Settings document existed, so a complete schema `1.0` document was durably
    /// published from the Rust-owned published-default registry at the returned revision.
    Bootstrapped {
        /// SHA-256 revision of the newly published document.
        revision: Revision,
    },
    /// Another process created a User Settings document before publication, so nothing was
    /// overwritten. Callers may log this conflict and proceed to [`UserSettings::open`].
    Conflict {
        /// Expected missing revision observed before publication.
        expected_revision: Revision,
        /// Revision found after acquiring cross-process coordination.
        actual_revision: Revision,
    },
    /// Cross-process locking, serialization, or durable publication failed (for example, on a
    /// read-only Installation Root). Callers may log the failure and continue with in-memory
    /// published defaults.
    Failed(UserSettingsCommitError),
}

impl AutomaticBootstrapOutcome {
    /// Projects structured log entries describing this Silent Startup Bootstrap outcome.
    ///
    /// - `NotRequired` emits no entries.
    /// - `Bootstrapped` emits one `Info` entry.
    /// - `Conflict` and `Failed` each emit one `Warning` entry.
    #[must_use]
    pub fn startup_log_entries(&self) -> Vec<StartupLogEntry> {
        match self {
            Self::NotRequired => Vec::new(),
            Self::Bootstrapped { .. } => vec![StartupLogEntry::info(
                "Silent Startup Bootstrap created canonical CLASSIC Settings.yaml",
            )],
            Self::Conflict {
                expected_revision,
                actual_revision,
            } => vec![StartupLogEntry::warning(format!(
                "User Settings bootstrap conflict (expected {}, found {}); opening latest User Settings",
                expected_revision.token(),
                actual_revision.token()
            ))],
            Self::Failed(error) => vec![StartupLogEntry::warning(format!(
                "User Settings bootstrap failed [{}]: {}; continuing with in-memory published defaults",
                error.code(),
                error.message()
            ))],
        }
    }
}

/// Silently creates `<classic_root>/CLASSIC Settings.yaml` when an already-opened
/// [`UserSettings`] snapshot reports [`Revision::Missing`].
///
/// Crate-internal under ADR-0016 so [`crate::prepare_interactive_startup`] is the sole public
/// entry point for Silent Startup Bootstrap and enforces migration-before-bootstrap ordering at
/// compile time:
/// - Keeps [`UserSettings::open`] strictly read-only.
/// - Acts only when `settings.revision()` is [`Revision::Missing`].
/// - Publishes `preview_bootstrap(UserSettingsUpdate::default())` through the cross-process
///   locked durable publication seam.
/// - Never overwrites existing, legacy-location, migration-required, malformed, or unreadable
///   documents.
/// - Returns [`AutomaticBootstrapOutcome::Conflict`] if another process creates the document
///   concurrently, and [`AutomaticBootstrapOutcome::Failed`] on I/O or permission failures so
///   callers can log and proceed without blocking startup.
pub(crate) fn bootstrap_if_missing(
    classic_root: &Path,
    settings: &UserSettings,
) -> AutomaticBootstrapOutcome {
    if !matches!(settings.revision(), Revision::Missing) {
        return AutomaticBootstrapOutcome::NotRequired;
    }
    let accepted = match settings.preview_bootstrap(UserSettingsUpdate::default()) {
        UserSettingsUpdatePreview::Accepted(accepted) => accepted,
        UserSettingsUpdatePreview::Rejected(_) => {
            // `settings.revision()` is `Revision::Missing` and `UserSettingsUpdate::default()`
            // requests no fields, so preview cannot reject; guarding defensively keeps startup
            // panic-free.
            return AutomaticBootstrapOutcome::NotRequired;
        }
    };
    match accepted.commit(classic_root) {
        Ok(UserSettingsCommitOutcome::Committed { revision, .. }) => {
            AutomaticBootstrapOutcome::Bootstrapped { revision }
        }
        Ok(UserSettingsCommitOutcome::Conflict {
            expected_revision,
            actual_revision,
        }) => AutomaticBootstrapOutcome::Conflict {
            expected_revision,
            actual_revision,
        },
        Err(error) => AutomaticBootstrapOutcome::Failed(error),
    }
}

#[cfg(test)]
#[path = "automatic_bootstrap_tests.rs"]
mod tests;
