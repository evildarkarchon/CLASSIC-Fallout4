//! Explicit ADR-0004 `UserSettings` commit (`preview_update`/`preview_bootstrap` + `commit`)
//! and reload workflows executed on `SharedTokioExecutor` via `tokio::task::spawn_blocking`.
//!
//! Deliberately performs **no silent replay**: optimistic-concurrency conflicts return
//! [`SettingsCommitOutcome::Conflict`] with the expected and actual revisions so the UI can
//! prompt the user to reload rather than silently overwriting concurrent edits.

use std::path::{Path, PathBuf};

use classic_user_settings_core::{
    Revision, UpdateDiagnostic, UserSettings, UserSettingsCommitOutcome, UserSettingsUpdate,
    UserSettingsUpdatePreview,
};
use iced::Task;

use crate::state::settings::is_missing_settings_fallback;

/// Structured outcome of an explicit `Settings` save commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsCommitOutcome {
    /// Update was accepted and atomically committed; carries the freshly reopened snapshot and
    /// any non-rejecting effect diagnostics (such as legacy `Fallout4VR` FormID key removal).
    Committed {
        reopened: Box<UserSettings>,
        revision: Revision,
        diagnostics: Vec<UpdateDiagnostic>,
    },
    /// Disk changed after the held snapshot was opened; disk was left untouched.
    Conflict {
        expected_revision: Revision,
        actual_revision: Revision,
    },
    /// All-or-nothing preview rejected the update with structured field/preview diagnostics.
    Rejected { diagnostics: Vec<UpdateDiagnostic> },
    /// Operational failure (lock, I/O, worker join, etc.).
    Failed(String),
}

/// Validates and commits `update` strictly against `base_settings` with zero silent replay.
///
/// When `base_settings` is a defensive `Missing` fallback (for example, if startup bootstrap
/// failed on a previously read-only root), uses `preview_bootstrap` + `commit` and reopens the
/// newly created canonical document so subsequent `UI.iced` closes become persist-eligible.
#[must_use]
pub fn commit_settings_blocking(
    classic_root: &Path,
    base_settings: &UserSettings,
    update: UserSettingsUpdate,
) -> SettingsCommitOutcome {
    let preview = if is_missing_settings_fallback(base_settings) {
        base_settings.preview_bootstrap(update)
    } else {
        base_settings.preview_update(update)
    };

    let accepted = match preview {
        UserSettingsUpdatePreview::Accepted(accepted) => accepted,
        UserSettingsUpdatePreview::Rejected(diagnostics) => {
            return SettingsCommitOutcome::Rejected { diagnostics };
        }
    };

    match accepted.commit(classic_root) {
        Ok(UserSettingsCommitOutcome::Committed {
            revision,
            diagnostics,
        }) => {
            let reopened = UserSettings::open(classic_root);
            SettingsCommitOutcome::Committed {
                reopened: Box::new(reopened),
                revision,
                diagnostics,
            }
        }
        Ok(UserSettingsCommitOutcome::Conflict {
            expected_revision,
            actual_revision,
        }) => SettingsCommitOutcome::Conflict {
            expected_revision,
            actual_revision,
        },
        Err(err) => SettingsCommitOutcome::Failed(err.to_string()),
    }
}

/// Dispatches an explicit ADR-0004 `Settings` commit via `Task::perform(spawn_blocking(...))`.
pub fn commit_settings_task<M, F>(
    classic_root: PathBuf,
    base_settings: UserSettings,
    update: UserSettingsUpdate,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(SettingsCommitOutcome) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                commit_settings_blocking(&classic_root, &base_settings, update)
            })
            .await
            .unwrap_or_else(|err| {
                SettingsCommitOutcome::Failed(format!("Settings commit worker failed: {err}"))
            })
        },
        map,
    )
}

/// Dispatches a non-blocking read-only reload of `UserSettings::open` on a blocking worker thread.
pub fn reload_settings_task<M, F>(classic_root: PathBuf, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<UserSettings, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || UserSettings::open(&classic_root))
                .await
                .map_err(|err| format!("Settings reload worker failed: {err}"))
        },
        map,
    )
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
