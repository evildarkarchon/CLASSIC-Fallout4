//! Silent, startup-time creation of a missing canonical User Settings document (ADR-0014).
//!
//! Interactive frontends call [`bootstrap_if_missing`] once, right after
//! [`crate::migrate_if_required`] and before their first [`UserSettings::open`], so a fresh
//! installation gets a complete `schema_version: "1.0"` `CLASSIC Settings.yaml` from the
//! Rust-owned published-default registry without prompting the user. Ordinary
//! [`UserSettings::open`] calls remain strictly read-only, and existing, legacy, or degraded
//! files are never overwritten.

use crate::{
    Revision, UserSettings, UserSettingsCommitError, UserSettingsCommitOutcome, UserSettingsUpdate,
    UserSettingsUpdatePreview,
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

/// Silently creates `<classic_root>/CLASSIC Settings.yaml` when no User Settings document exists.
///
/// Mirrors [`crate::migrate_if_required`] under ADR-0014:
/// - Keeps [`UserSettings::open`] strictly read-only.
/// - Acts only when `UserSettings::open(classic_root)` observes [`Revision::Missing`].
/// - Publishes `preview_bootstrap(UserSettingsUpdate::default())` through the cross-process
///   locked durable publication seam.
/// - Never overwrites existing, legacy-location, migration-required, malformed, or unreadable
///   documents.
/// - Returns [`AutomaticBootstrapOutcome::Conflict`] if another process creates the document
///   concurrently, and [`AutomaticBootstrapOutcome::Failed`] on I/O or permission failures so
///   callers can log and proceed without blocking startup.
pub fn bootstrap_if_missing(classic_root: impl AsRef<Path>) -> AutomaticBootstrapOutcome {
    let classic_root = classic_root.as_ref();
    let settings = UserSettings::open(classic_root);
    bootstrap_opened_if_missing(classic_root, &settings)
}

/// Runs Silent Startup Bootstrap against an already-opened [`UserSettings`] snapshot.
pub(crate) fn bootstrap_opened_if_missing(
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
