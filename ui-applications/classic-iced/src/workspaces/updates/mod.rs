//! `Updates` vertical module owning BOTH payload-free **App Update Notifications** and the
//! reviewed **`YAML Data Update Channel`**.
//!
//! Split cleanly out of `Settings` so update state, lock queries, workflows, and views (both the
//! shell-level release banner and the `Settings → Updates` section body) live in one cohesive
//! module without coupling `SettingsWorkspace` to update-channel machinery.

pub mod view;
pub mod workflow;

use std::path::{Path, PathBuf};

use classic_update_core::{
    AppNotificationDisplayContent, AppUpdateOutcome, YamlApplyDisplayContent,
    YamlCheckDisplayContent, YamlDataCheck, YamlDataUpdateApproval, YamlRollbackDisplayContent,
    yaml_rollback_confirmation,
};
use classic_user_settings_core::UserSettings;
use iced::Task;

use crate::shell::modals::{ActiveModal, DecisionKind};
use crate::shell::signal::ShellSignal;

/// Cloneable Display Content and optional review-bound approval produced by a
/// `YAML Data Update Channel` check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlCheckResult {
    pub display: YamlCheckDisplayContent,
    pub approval: Option<YamlDataUpdateApproval>,
}

impl From<YamlDataCheck> for YamlCheckResult {
    fn from(check: YamlDataCheck) -> Self {
        Self {
            display: check.display,
            approval: check.approval.filter(|approval| !approval.is_empty()),
        }
    }
}

/// Pure presentation state for payload-free App Update Notifications.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppUpdateState {
    pub checking: bool,
    pub latest_request_id: u64,
    pub last_is_manual: bool,
    pub latest_display: Option<AppNotificationDisplayContent>,
    pub banner_dismissed_for_session: bool,
}

impl AppUpdateState {
    /// Starts a new App Update Notification request and returns its monotonic request id.
    pub fn begin_check(&mut self, is_manual: bool) -> u64 {
        self.latest_request_id = self.latest_request_id.wrapping_add(1).max(1);
        self.checking = true;
        self.last_is_manual = is_manual;
        self.latest_request_id
    }

    /// Applies a completed App Update Notification display payload if `request_id` matches the
    /// latest issued request. Returns `true` when applied.
    pub fn finish_check(
        &mut self,
        request_id: u64,
        is_manual: bool,
        display: AppNotificationDisplayContent,
    ) -> bool {
        if request_id != self.latest_request_id {
            return false;
        }
        self.checking = false;
        self.last_is_manual = is_manual;
        self.latest_display = Some(display);
        true
    }

    /// Dismisses a dismissible `UpdateAvailable` banner for the remainder of the session.
    ///
    /// Has no effect on persistent `DeprecatedClient` warnings.
    pub fn dismiss_banner(&mut self) {
        if let Some(display) = &self.latest_display
            && display.outcome == AppUpdateOutcome::UpdateAvailable
        {
            self.banner_dismissed_for_session = true;
        }
    }

    /// Returns the banner Display Content and whether it may be dismissed for the session.
    ///
    /// - `DeprecatedClient`: always shown, `dismissible == false` (persistent warning).
    /// - `UpdateAvailable`: shown until dismissed for the session, `dismissible == true`.
    /// - All other outcomes or errors: `None` (no top banner).
    #[must_use]
    pub fn active_banner(&self) -> Option<(&AppNotificationDisplayContent, bool)> {
        let display = self.latest_display.as_ref()?;
        match display.outcome {
            AppUpdateOutcome::DeprecatedClient => Some((display, false)),
            AppUpdateOutcome::UpdateAvailable if !self.banner_dismissed_for_session => {
                Some((display, true))
            }
            _ => None,
        }
    }

    /// Returns the core-validated `https://` call-to-action URL when this notification is
    /// actionable.
    #[must_use]
    pub fn actionable_cta_url(display: &AppNotificationDisplayContent) -> Option<&str> {
        display
            .is_actionable
            .then_some(display.cta_url.as_deref())
            .flatten()
    }
}

/// Active `YAML Data Update Channel` background operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum YamlDataOperation {
    #[default]
    Idle,
    Checking,
    Applying,
    RollingBack,
}

impl YamlDataOperation {
    /// Returns `true` whenever a YAML Data check, apply, or rollback is currently running.
    #[must_use]
    pub const fn is_busy(self) -> bool {
        !matches!(self, Self::Idle)
    }
}

/// Pure presentation state for the reviewed `YAML Data Update Channel` inside `Settings → Updates`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YamlDataUpdateState {
    pub operation: YamlDataOperation,
    pub check_display: Option<YamlCheckDisplayContent>,
    pub approval: Option<YamlDataUpdateApproval>,
    pub apply_display: Option<YamlApplyDisplayContent>,
    pub rollback_display: Option<YamlRollbackDisplayContent>,
    pub lock_notice: Option<String>,
}

impl YamlDataUpdateState {
    /// Returns `true` when `Check for Data Updates` can be started.
    #[must_use]
    pub const fn can_check(&self) -> bool {
        !self.operation.is_busy()
    }

    /// Returns `true` when `Apply Data Updates` can be opened for confirmation (requires a
    /// reviewed decision with at least one compatible file, no active YAML operation, and no
    /// active scan or `PendingRecovery`).
    #[must_use]
    pub fn can_apply(&self, scan_or_recovery_active: bool) -> bool {
        !self.operation.is_busy()
            && !scan_or_recovery_active
            && self
                .approval
                .as_ref()
                .is_some_and(|approval| !approval.is_empty())
    }

    /// Returns `true` when `Rollback Data Update` can be opened for confirmation.
    #[must_use]
    pub const fn can_rollback(&self, scan_or_recovery_active: bool) -> bool {
        !self.operation.is_busy() && !scan_or_recovery_active
    }
}

/// Read-only shell context passed to [`UpdatesWorkspace::reduce`],
/// [`UpdatesWorkspace::confirm_yaml_apply`], and [`UpdatesWorkspace::confirm_yaml_rollback`].
#[derive(Debug, Clone, Copy)]
pub struct UpdatesContext<'a> {
    pub classic_root: &'a Path,
    pub update_check_enabled: bool,
    pub is_scan_or_recovery_active: bool,
    pub shutting_down: bool,
}

/// Scoped messages handled by [`UpdatesWorkspace::reduce`].
#[derive(Debug, Clone)]
pub enum Message {
    CheckAppUpdatesManual,
    AppUpdatesChecked {
        request_id: u64,
        is_manual: bool,
        display: AppNotificationDisplayContent,
    },
    DismissAppUpdateBanner,
    OpenReleaseUrl(String),
    YamlDataCheck,
    YamlDataChecked(YamlCheckResult),
    YamlDataRequestApply,
    YamlDataApplied(YamlApplyDisplayContent),
    YamlDataRequestRollback,
    YamlDataRolledBack(YamlRollbackDisplayContent),
}

/// Pure side-effect intents emitted by [`UpdatesWorkspace`] and executed by [`workflow::execute`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    CheckAppUpdates {
        request_id: u64,
        is_manual: bool,
    },
    CheckYamlDataUpdates {
        classic_root: PathBuf,
        enabled: bool,
    },
    ApplyYamlDataUpdates {
        classic_root: PathBuf,
        enabled: bool,
        approval: YamlDataUpdateApproval,
    },
    RollbackYamlDataUpdate,
}

/// Combined local side effects and cross-workspace [`ShellSignal`]s returned by
/// [`UpdatesWorkspace`] transitions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub effects: Vec<Effect>,
    pub signals: Vec<ShellSignal>,
}

impl Outcome {
    /// Returns an empty outcome with no effects or signals.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            effects: Vec::new(),
            signals: Vec::new(),
        }
    }

    /// Creates an outcome carrying a single [`ShellSignal`].
    #[must_use]
    pub fn signal(signal: ShellSignal) -> Self {
        Self {
            effects: Vec::new(),
            signals: vec![signal],
        }
    }
}

/// Complete state slice and pure reducer for both update channels.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdatesWorkspace {
    pub app_updates: AppUpdateState,
    pub yaml_updates: YamlDataUpdateState,
}

impl UpdatesWorkspace {
    /// Creates an idle `UpdatesWorkspace`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` whenever a YAML Data check, apply, or rollback is in flight (authoritative
    /// source of truth for the shell navigation/close/scan lock — no mirrored flag in `ShellState`).
    #[must_use]
    pub const fn is_yaml_update_in_flight(&self) -> bool {
        self.yaml_updates.operation.is_busy()
    }

    /// Returns `true` while an App Update Notification check is currently in flight.
    #[must_use]
    pub const fn is_app_check_in_flight(&self) -> bool {
        self.app_updates.checking
    }

    /// Returns the active shell-level App Update Notification banner data and dismissibility flag.
    #[must_use]
    pub fn app_update_banner_data(&self) -> Option<(&AppNotificationDisplayContent, bool)> {
        self.app_updates.active_banner()
    }

    /// Read-only access to App Update Notification state (for shell chrome and the `About` modal).
    #[must_use]
    pub const fn app_updates(&self) -> &AppUpdateState {
        &self.app_updates
    }

    /// Read-only access to YAML Data Update Channel state.
    #[must_use]
    pub const fn yaml_updates(&self) -> &YamlDataUpdateState {
        &self.yaml_updates
    }

    /// Records an inline lock notice inside `Settings → Updates` (for example, when shell
    /// navigation, window close, or a scan start is blocked while a YAML Data operation runs).
    pub fn record_lock_notice(&mut self, message: impl Into<String>) {
        self.yaml_updates.lock_notice = Some(message.into());
    }

    /// Clears any active inline YAML Data lock notice.
    pub fn clear_lock_notice(&mut self) {
        self.yaml_updates.lock_notice = None;
    }

    /// Purely initiates the startup App Update Notification check when
    /// `UserSettings::update_preferences().update_check()` is enabled.
    #[must_use]
    pub fn begin_startup_app_update_check(&mut self, settings: &UserSettings) -> Option<Effect> {
        if !settings.update_preferences().update_check() {
            return None;
        }
        let request_id = self.app_updates.begin_check(false);
        Some(Effect::CheckAppUpdates {
            request_id,
            is_manual: false,
        })
    }

    /// Starts the non-blocking startup App Update Notification check task for `App::boot` when
    /// enabled in `UserSettings`; returns `Task::none()` when startup update checks are disabled.
    pub fn boot_app_update_task(&mut self, settings: &UserSettings) -> Task<Message> {
        match self.begin_startup_app_update_check(settings) {
            Some(effect) => workflow::execute(effect),
            None => Task::none(),
        }
    }

    /// Executes a user-confirmed `ApplyYamlDataUpdates` decision from the blocking confirmation
    /// modal.
    #[must_use]
    pub fn confirm_yaml_apply(
        &mut self,
        approval: YamlDataUpdateApproval,
        ctx: UpdatesContext<'_>,
    ) -> Outcome {
        if ctx.shutting_down {
            return Outcome::empty();
        }
        if ctx.is_scan_or_recovery_active {
            let msg = "Cannot apply YAML Data updates while a scan or recovery prompt is active."
                .to_string();
            self.record_lock_notice(msg.clone());
            return Outcome::signal(ShellSignal::SetBottomStatus(msg));
        }
        if self.is_yaml_update_in_flight() {
            return Outcome::empty();
        }

        self.yaml_updates.lock_notice = None;
        self.yaml_updates.rollback_display = None;
        self.yaml_updates.operation = YamlDataOperation::Applying;
        let status = format!("Applying YAML Data updates ({})…", approval.release_tag());

        Outcome {
            effects: vec![Effect::ApplyYamlDataUpdates {
                classic_root: ctx.classic_root.to_path_buf(),
                enabled: ctx.update_check_enabled,
                approval,
            }],
            signals: vec![ShellSignal::SetBottomStatus(status)],
        }
    }

    /// Executes a user-confirmed `RollbackYamlDataUpdate` decision from the blocking confirmation
    /// modal.
    #[must_use]
    pub fn confirm_yaml_rollback(&mut self, ctx: UpdatesContext<'_>) -> Outcome {
        if ctx.shutting_down {
            return Outcome::empty();
        }
        if ctx.is_scan_or_recovery_active {
            let msg =
                "Cannot roll back YAML Data updates while a scan or recovery prompt is active."
                    .to_string();
            self.record_lock_notice(msg.clone());
            return Outcome::signal(ShellSignal::SetBottomStatus(msg));
        }
        if self.is_yaml_update_in_flight() {
            return Outcome::empty();
        }

        self.yaml_updates.lock_notice = None;
        self.yaml_updates.apply_display = None;
        self.yaml_updates.operation = YamlDataOperation::RollingBack;

        Outcome {
            effects: vec![Effect::RollbackYamlDataUpdate],
            signals: vec![ShellSignal::SetBottomStatus(
                "Rolling back YAML Data update…".to_string(),
            )],
        }
    }

    /// Pure MVU reducer for both App Update Notifications and the `YAML Data Update Channel`.
    #[must_use]
    pub fn reduce(&mut self, message: Message, ctx: UpdatesContext<'_>) -> Outcome {
        match message {
            Message::CheckAppUpdatesManual => self.trigger_manual_app_update_check(ctx),
            Message::AppUpdatesChecked {
                request_id,
                is_manual,
                display,
            } => {
                if !self
                    .app_updates
                    .finish_check(request_id, is_manual, display.clone())
                {
                    return Outcome::empty();
                }
                if is_manual {
                    if display.outcome == AppUpdateOutcome::Failed {
                        let headline = &display.headline;
                        tracing::warn!(
                            headline = %headline,
                            "Manual App Update Notification check failed"
                        );
                    }
                    Outcome::signal(ShellSignal::SetBottomStatus(display.headline))
                } else {
                    if display.outcome == AppUpdateOutcome::Failed {
                        let headline = &display.headline;
                        tracing::warn!(
                            headline = %headline,
                            "Startup App Update Notification check failed"
                        );
                    }
                    Outcome::empty()
                }
            }
            Message::DismissAppUpdateBanner => {
                self.app_updates.dismiss_banner();
                Outcome::empty()
            }
            Message::OpenReleaseUrl(url) => Outcome::signal(ShellSignal::OpenExternalUrl(url)),
            Message::YamlDataCheck => self.begin_yaml_data_check(ctx),
            Message::YamlDataChecked(result) => {
                self.yaml_updates.operation = YamlDataOperation::Idle;
                self.yaml_updates.lock_notice = None;
                let headline = result.display.headline.clone();
                self.yaml_updates.check_display = Some(result.display);
                self.yaml_updates.approval = result.approval;
                Outcome::signal(ShellSignal::SetBottomStatus(headline))
            }
            Message::YamlDataRequestApply => self.request_yaml_data_apply_confirmation(ctx),
            Message::YamlDataApplied(display) => {
                self.yaml_updates.operation = YamlDataOperation::Idle;
                self.yaml_updates.lock_notice = None;
                self.yaml_updates.approval = None;
                let headline = display.headline.clone();
                self.yaml_updates.apply_display = Some(display);
                Outcome::signal(ShellSignal::SetBottomStatus(headline))
            }
            Message::YamlDataRequestRollback => self.request_yaml_data_rollback_confirmation(ctx),
            Message::YamlDataRolledBack(display) => {
                self.yaml_updates.operation = YamlDataOperation::Idle;
                self.yaml_updates.lock_notice = None;
                self.yaml_updates.approval = None;
                let headline = display.headline.clone();
                self.yaml_updates.rollback_display = Some(display);
                Outcome::signal(ShellSignal::SetBottomStatus(headline))
            }
        }
    }

    /// Executes an Updates [`Effect`] on the shared Tokio runtime via [`workflow::execute`].
    pub fn execute(effect: Effect) -> Task<Message> {
        workflow::execute(effect)
    }

    // -------------------------------------------------------------------------
    // Internal pure reducer helpers
    // -------------------------------------------------------------------------

    fn trigger_manual_app_update_check(&mut self, ctx: UpdatesContext<'_>) -> Outcome {
        if self.app_updates.checking || ctx.shutting_down {
            return Outcome::empty();
        }
        let request_id = self.app_updates.begin_check(true);
        Outcome {
            effects: vec![Effect::CheckAppUpdates {
                request_id,
                is_manual: true,
            }],
            signals: vec![ShellSignal::SetBottomStatus(
                "Checking for CLASSIC updates…".to_string(),
            )],
        }
    }

    fn begin_yaml_data_check(&mut self, ctx: UpdatesContext<'_>) -> Outcome {
        if !self.yaml_updates.can_check() || ctx.shutting_down {
            return Outcome::empty();
        }
        self.yaml_updates.approval = None;
        self.yaml_updates.apply_display = None;
        self.yaml_updates.rollback_display = None;
        self.yaml_updates.lock_notice = None;
        self.yaml_updates.operation = YamlDataOperation::Checking;

        Outcome {
            effects: vec![Effect::CheckYamlDataUpdates {
                classic_root: ctx.classic_root.to_path_buf(),
                enabled: ctx.update_check_enabled,
            }],
            signals: vec![ShellSignal::SetBottomStatus(
                "Checking YAML Data Update Channel…".to_string(),
            )],
        }
    }

    fn request_yaml_data_apply_confirmation(&mut self, ctx: UpdatesContext<'_>) -> Outcome {
        if ctx.shutting_down {
            return Outcome::empty();
        }
        if ctx.is_scan_or_recovery_active {
            let msg = "Cannot apply YAML Data updates while a scan or recovery prompt is active."
                .to_string();
            self.record_lock_notice(msg.clone());
            return Outcome::signal(ShellSignal::SetBottomStatus(msg));
        }
        if !self.yaml_updates.can_apply(false) {
            return Outcome::empty();
        }
        let Some(approval) = self.yaml_updates.approval.clone() else {
            return Outcome::empty();
        };

        let confirm = approval.confirmation();
        let mut body_parts = vec![confirm.summary];
        for line in confirm.detail_lines {
            body_parts.push(line);
        }

        Outcome::signal(ShellSignal::OpenModal(ActiveModal::Decision {
            kind: DecisionKind::ApplyYamlDataUpdates { approval },
            title: confirm.title.to_string(),
            body: body_parts.join("\n\n"),
            confirm_label: "Apply Data Updates".to_string(),
            cancel_label: "Cancel".to_string(),
        }))
    }

    fn request_yaml_data_rollback_confirmation(&mut self, ctx: UpdatesContext<'_>) -> Outcome {
        if ctx.shutting_down {
            return Outcome::empty();
        }
        if ctx.is_scan_or_recovery_active {
            let msg =
                "Cannot roll back YAML Data updates while a scan or recovery prompt is active."
                    .to_string();
            self.record_lock_notice(msg.clone());
            return Outcome::signal(ShellSignal::SetBottomStatus(msg));
        }
        if !self.yaml_updates.can_rollback(false) {
            return Outcome::empty();
        }

        let confirm = yaml_rollback_confirmation();
        let mut body_parts = vec![confirm.summary];
        for line in confirm.detail_lines {
            body_parts.push(line);
        }

        Outcome::signal(ShellSignal::OpenModal(ActiveModal::Decision {
            kind: DecisionKind::RollbackYamlDataUpdate,
            title: confirm.title.to_string(),
            body: body_parts.join("\n\n"),
            confirm_label: "Rollback Data Update".to_string(),
            cancel_label: "Cancel".to_string(),
        }))
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
