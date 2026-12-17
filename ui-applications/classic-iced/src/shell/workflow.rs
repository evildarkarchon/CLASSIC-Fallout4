//! Shared shell workflows executed on CLASSIC's single shared Tokio runtime through
//! `SharedTokioExecutor`:
//!
//! - Unified ADR-0016 `User Settings` post-consent commit (`UserSettings::commit_update`)
//!   and read-only reload with zero silent replay.
//! - Scoped `UI.iced` presentation-state persistence (`UserSettings::commit_frontend_state_transition`).
//! - Canonical `Help` popup text loading from `classic-config-core`.
//! - Shared-runtime timer helpers (`interval_subscription`, `delay_task`) replacing `iced::time`.

use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::time::Duration;

use classic_config_core::{InstalledHelpPopupMainError, load_installed_help_popup_main};
use classic_user_settings_core::{
    FrontendStateTransition, IcedStateTransition, Revision, UpdateDiagnostic, UserSettings,
    UserSettingsFrontendTransitionOutcome, UserSettingsUpdate,
    UserSettingsUpdateCommitOutcome as CoreUpdateCommitOutcome,
};
use classic_vocabulary::Vocabulary;
use iced::{Subscription, Task};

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
/// replay via [`UserSettings::commit_update`] (ADR-0016).
///
/// When `base_settings` carries [`Revision::Missing`] (for example, if startup bootstrap failed on
/// a previously read-only `Installation Root`), `UserSettings::commit_update` authorizes
/// bootstrap-with-update atomically and returns the reopened canonical snapshot so subsequent
/// `UI.iced` closes become persist-eligible.
#[must_use]
pub fn commit_user_settings_update_blocking(
    classic_root: &Path,
    base_settings: &UserSettings,
    update: UserSettingsUpdate,
) -> UserSettingsCommitOutcome {
    match UserSettings::commit_update(classic_root, base_settings.revision(), update) {
        Ok(CoreUpdateCommitOutcome::Committed {
            settings,
            diagnostics,
        }) => {
            let revision = settings.revision().clone();
            UserSettingsCommitOutcome::Committed {
                reopened: settings,
                revision,
                diagnostics,
            }
        }
        Ok(CoreUpdateCommitOutcome::Rejected { diagnostics }) => {
            UserSettingsCommitOutcome::Rejected { diagnostics }
        }
        Ok(CoreUpdateCommitOutcome::Conflict {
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

/// Atomically persists a scoped `UI.iced` presentation-state transition via
/// [`UserSettings::commit_frontend_state_transition`] without mutating behavioral `User Settings`.
///
/// Returns the freshly reopened [`UserSettings`] snapshot from the core commit outcome so callers
/// that stay open (such as closing the detached `Papyrus Monitor` window while the main window
/// stays open) observe the new revision directly.
pub fn commit_iced_state_transition_blocking(
    classic_root: &Path,
    revision: &Revision,
    transition: IcedStateTransition,
) -> Result<UserSettings, String> {
    match UserSettings::commit_frontend_state_transition(
        classic_root,
        revision,
        FrontendStateTransition::Iced(transition),
    ) {
        Ok(UserSettingsFrontendTransitionOutcome::Committed { settings }) => Ok(*settings),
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
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<UserSettings, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                commit_iced_state_transition_blocking(&classic_root, &revision, transition)
            })
            .await
            .unwrap_or_else(|err| Err(format!("UI.iced persistence worker failed: {err}")))
        },
        map,
    )
}

/// Formats an [`InstalledHelpPopupMainError`] into a readable UI message derived from its
/// structured diagnostics.
#[must_use]
pub fn format_help_load_error(error: &InstalledHelpPopupMainError) -> String {
    match error {
        InstalledHelpPopupMainError::NoUsableSource { diagnostics } => {
            if diagnostics.is_empty() {
                return error.to_string();
            }
            let detail = diagnostics
                .iter()
                .map(|diagnostic| {
                    let kind = diagnostic.kind().label();
                    match (diagnostic.candidate(), diagnostic.path()) {
                        (Some(candidate), Some(path)) => format!(
                            "{} ({}): {}: {}",
                            candidate.label(),
                            path.display(),
                            kind,
                            diagnostic.message()
                        ),
                        (Some(candidate), None) => {
                            format!("{}: {}: {}", candidate.label(), kind, diagnostic.message())
                        }
                        (None, Some(path)) => {
                            format!("{} ({}): {}", path.display(), kind, diagnostic.message())
                        }
                        (None, None) => format!("{}: {}", kind, diagnostic.message()),
                    }
                })
                .collect::<Vec<_>>()
                .join("; ");
            format!("Failed to load CLASSIC Help text: {detail}")
        }
    }
}

/// Loads the canonical `Help` popup text synchronously from `classic-config-core` using
/// `classic_root` (the Installation Root).
pub fn load_help_text_blocking(classic_root: &Path) -> Result<String, String> {
    load_installed_help_popup_main(classic_root)
        .map(|loaded| loaded.text().to_owned())
        .map_err(|err| format_help_load_error(&err))
}

/// Loads the canonical `Help` popup text from `classic-config-core` on a blocking worker thread
/// using `classic_root` (the Installation Root).
pub fn load_help_text_task<M, F>(classic_root: PathBuf, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<String, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || load_help_text_blocking(&classic_root))
                .await
                .unwrap_or_else(|err| Err(format!("Help text load worker failed: {err}")))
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
