//! Shared shell workflows executed on CLASSIC's single shared Tokio runtime through
//! `SharedTokioExecutor`:
//!
//! - Unified ADR-0004 `User Settings` commit (`preview_update` / `preview_bootstrap` + `commit`)
//!   and read-only reload with zero silent replay.
//! - Scoped `UI.iced` presentation-state persistence (`commit_iced_state_transition`).
//! - Canonical `Help` popup text loading from `classic-config-core`.
//! - Shared-runtime timer helpers (`interval_subscription`, `delay_task`) replacing `iced::time`.

use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::time::Duration;

use classic_user_settings_core::{
    Revision, UpdateDiagnostic, UserSettings, UserSettingsCommitOutcome as CoreCommitOutcome,
    UserSettingsFrontendTransitionOutcome, UserSettingsUpdate, UserSettingsUpdatePreview,
};
use iced::{Subscription, Task};

use crate::shell::state::{MainWindowGeometry, is_missing_settings_fallback};

/// Structured outcome of an explicit ADR-0004 `User Settings` commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserSettingsCommitOutcome {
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

impl UserSettingsCommitOutcome {
    /// Collapses the structured outcome into `Result<UserSettings, String>` for lightweight
    /// callers (such as Scan Locations and `Game Setup Intake`) that display a concise inline
    /// error rather than dedicated conflict/diagnostic panels.
    pub fn into_simple_result(self) -> Result<UserSettings, String> {
        match self {
            Self::Committed { reopened, .. } => Ok(*reopened),
            Self::Conflict { .. } => Err(
                "User Settings changed on disk since they were loaded; reload before saving."
                    .to_string(),
            ),
            Self::Rejected { diagnostics } => {
                let detail = format_update_diagnostics(&diagnostics);
                Err(format!("User Settings update rejected: {detail}"))
            }
            Self::Failed(err) => Err(err),
        }
    }
}

/// Formats a single [`UpdateDiagnostic`] for consistent presentation across Settings and shell
/// workflows.
#[must_use]
pub fn format_update_diagnostic(diagnostic: &UpdateDiagnostic) -> String {
    format!("[{}] {}", diagnostic.code(), diagnostic.message())
}

/// Formats a slice of [`UpdateDiagnostic`] entries as a semicolon-delimited detail string.
#[must_use]
pub fn format_update_diagnostics(diagnostics: &[UpdateDiagnostic]) -> String {
    diagnostics
        .iter()
        .map(format_update_diagnostic)
        .collect::<Vec<_>>()
        .join("; ")
}

/// Validates and atomically commits `update` strictly against `base_settings` with zero silent
/// replay.
///
/// When `base_settings` is a defensive `Missing` fallback (for example, if startup bootstrap
/// failed on a previously read-only `Installation Root`), uses `preview_bootstrap` + `commit`
/// and reopens the newly created canonical document so subsequent `UI.iced` closes become
/// persist-eligible.
#[must_use]
pub fn commit_user_settings_update_blocking(
    classic_root: &Path,
    base_settings: &UserSettings,
    update: UserSettingsUpdate,
) -> UserSettingsCommitOutcome {
    let preview = if is_missing_settings_fallback(base_settings) {
        base_settings.preview_bootstrap(update)
    } else {
        base_settings.preview_update(update)
    };

    let accepted = match preview {
        UserSettingsUpdatePreview::Accepted(accepted) => accepted,
        UserSettingsUpdatePreview::Rejected(diagnostics) => {
            return UserSettingsCommitOutcome::Rejected { diagnostics };
        }
    };

    match accepted.commit(classic_root) {
        Ok(CoreCommitOutcome::Committed {
            revision,
            diagnostics,
        }) => {
            let reopened = UserSettings::open(classic_root);
            UserSettingsCommitOutcome::Committed {
                reopened: Box::new(reopened),
                revision,
                diagnostics,
            }
        }
        Ok(CoreCommitOutcome::Conflict {
            expected_revision,
            actual_revision,
        }) => UserSettingsCommitOutcome::Conflict {
            expected_revision,
            actual_revision,
        },
        Err(err) => UserSettingsCommitOutcome::Failed(err.to_string()),
    }
}

/// Dispatches an explicit ADR-0004 `User Settings` commit via `Task::perform(spawn_blocking(...))`.
pub fn commit_user_settings_update_task<M, F>(
    classic_root: PathBuf,
    base_settings: UserSettings,
    update: UserSettingsUpdate,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(UserSettingsCommitOutcome) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                commit_user_settings_update_blocking(&classic_root, &base_settings, update)
            })
            .await
            .unwrap_or_else(|err| {
                UserSettingsCommitOutcome::Failed(format!(
                    "User Settings commit worker failed: {err}"
                ))
            })
        },
        map,
    )
}

/// Performs a read-only reload of `User Settings` from `classic_root`.
#[must_use]
pub fn reload_user_settings_blocking(classic_root: &Path) -> UserSettings {
    UserSettings::open(classic_root)
}

/// Dispatches a non-blocking read-only reload of `User Settings` on a blocking worker thread.
pub fn reload_user_settings_task<M, F>(classic_root: PathBuf, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<UserSettings, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || reload_user_settings_blocking(&classic_root))
                .await
                .map_err(|err| format!("User Settings reload worker failed: {err}"))
        },
        map,
    )
}

/// Scoped `UI.iced` presentation-state patch persisted via `UserSettings::commit_iced_state_transition`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IcedStateTransition {
    pub main_window: Option<MainWindowGeometry>,
    pub papyrus_window: Option<(u32, u32)>,
    pub results_zoom_percent: Option<u16>,
    pub results_list_width_percent: Option<u8>,
}

impl IcedStateTransition {
    /// Returns `true` when at least one `UI.iced` field is populated.
    #[must_use]
    pub const fn has_changes(&self) -> bool {
        self.main_window.is_some()
            || self.papyrus_window.is_some()
            || self.results_zoom_percent.is_some()
            || self.results_list_width_percent.is_some()
    }

    /// Converts this transition into a scoped [`UserSettingsUpdate`] touching only `UI.iced.*`.
    #[must_use]
    pub fn to_user_settings_update(&self) -> UserSettingsUpdate {
        let mut update = UserSettingsUpdate::new();
        if let Some(geom) = self.main_window {
            update = update.with_iced_main_window(geom.maximized, geom.width, geom.height);
        }
        if let Some((width, height)) = self.papyrus_window {
            update = update.with_iced_papyrus_window(width, height);
        }
        if let Some(zoom) = self.results_zoom_percent {
            update = update.with_iced_results_zoom_percent(zoom);
        }
        if let Some(list_width) = self.results_list_width_percent {
            update = update.with_iced_results_list_width_percent(list_width);
        }
        update
    }
}

/// Atomically persists a scoped `UI.iced` presentation-state transition without mutating
/// behavioral `User Settings`.
///
/// When `reopen_on_commit` is `true` (for example, when closing the detached `Papyrus Monitor`
/// window while the main window stays open), reopens and returns the updated [`UserSettings`]
/// snapshot so subsequent commits observe the new revision.
pub fn commit_iced_state_transition_blocking(
    classic_root: &Path,
    revision: &Revision,
    transition: IcedStateTransition,
    reopen_on_commit: bool,
) -> Result<Option<UserSettings>, String> {
    let update = transition.to_user_settings_update();
    match UserSettings::commit_iced_state_transition(classic_root, revision, update) {
        Ok(UserSettingsFrontendTransitionOutcome::Committed { .. }) => {
            if reopen_on_commit {
                Ok(Some(UserSettings::open(classic_root)))
            } else {
                Ok(None)
            }
        }
        Ok(UserSettingsFrontendTransitionOutcome::Conflict { .. }) => {
            Err("UI.iced persistence skipped due to concurrent settings edit".to_string())
        }
        Ok(UserSettingsFrontendTransitionOutcome::Rejected { diagnostics }) => {
            let detail = format_update_diagnostics(&diagnostics);
            Err(format!("UI.iced transition rejected: {detail}"))
        }
        Err(err) => Err(err.to_string()),
    }
}

/// Dispatches [`commit_iced_state_transition_blocking`] on a blocking worker thread.
pub fn commit_iced_state_transition_task<M, F>(
    classic_root: PathBuf,
    revision: Revision,
    transition: IcedStateTransition,
    reopen_on_commit: bool,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<Option<UserSettings>, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                commit_iced_state_transition_blocking(
                    &classic_root,
                    &revision,
                    transition,
                    reopen_on_commit,
                )
            })
            .await
            .unwrap_or_else(|err| Err(format!("UI.iced persistence worker failed: {err}")))
        },
        map,
    )
}

/// Loads the canonical `Help` popup text from `classic-config-core` using `bundled_dir`
/// (`<Installation Root>/CLASSIC Data/databases`).
pub fn load_help_text_task<M, F>(bundled_dir: PathBuf, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<String, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            classic_config_core::load_help_popup_main_with_bundled_dir(Some(&bundled_dir))
                .await
                .map_err(|err| err.to_string())
        },
        map,
    )
}

/// Creates a periodic [`Subscription`] ticking every `period` on `SharedTokioExecutor`.
///
/// The first immediate tick of `tokio::time::interval` is consumed so the first emitted `()`
/// arrives after one full `period`. Callers map `()` to their domain message with a
/// non-capturing closure (`.map(|()| Message::Tick)`).
pub fn interval_subscription<K>(key: K, period: Duration) -> Subscription<()>
where
    K: Hash + Clone + Send + Sync + 'static,
{
    Subscription::run_with((key, period), |(_key, period)| {
        let period = *period;
        iced::stream::channel(4, async move |mut sender| {
            use futures::SinkExt as _;

            let mut ticker = tokio::time::interval(period);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // Skip the immediate t=0 tick so callers observe regular period-spaced ticks.
            ticker.tick().await;

            loop {
                ticker.tick().await;
                if sender.send(()).await.is_err() {
                    break;
                }
            }
        })
    })
}

/// Creates a one-shot delayed [`Task`] that sleeps for `delay` on `SharedTokioExecutor` before
/// producing `message`.
pub fn delay_task<M>(delay: Duration, message: M) -> Task<M>
where
    M: Send + 'static,
{
    Task::perform(
        async move {
            tokio::time::sleep(delay).await;
        },
        move |()| message,
    )
}

#[cfg(test)]
#[path = "workflow_tests.rs"]
mod tests;
