//! Deep first-party update channel interface for CLASSIC's two update channels:
//!
//! 1. **App Update Notification** — payload-free binary release notification
//!    and validated `https://` CTA guidance.
//! 2. **YAML Data Update Channel** — user-reviewed check, apply, and
//!    synchronous one-step rollback for curated first-party YAML Data.
//!
//! Production callers use the zero-setup Tier-1 free functions
//! ([`check_app_updates`], [`check_yaml_data_updates`],
//! [`apply_yaml_data_updates`], [`rollback_yaml_data_updates`],
//! [`yaml_rollback_confirmation`]). Tests and mirror hosts use Tier-2
//! [`UpdateChannel::custom`] with [`UpdateOverrides`] — never mutating process
//! environment variables or reading ambient credentials.

use crate::display::{
    AppNotificationDisplayContent, YamlApplyDisplayContent, YamlCheckDisplayContent,
    YamlOperationConfirmation, YamlRollbackDisplayContent, describe_app_notification,
    describe_app_notification_error, describe_yaml_apply_error, describe_yaml_apply_report,
    describe_yaml_rollback_confirmation, describe_yaml_rollback_outcomes,
    describe_yaml_update_check_error, describe_yaml_update_status,
};
use crate::error::{Result, UpdateError};
use crate::github::{
    DEFAULT_API_TIMEOUT, DEFAULT_ASSET_DOWNLOAD_BASE_URL, DEFAULT_GITHUB_API_BASE_URL,
    FIRST_PARTY_OWNER, FIRST_PARTY_REPO, GithubClient,
};
use crate::notification::{
    Classification, NotificationStatus, build_app_notification_pages_url,
    check_app_notification_with, map_ensure_cache_result, validate_installed_version,
};
use crate::notification_cache::ensure_notification_cache_dir_with_env;
use crate::yaml_update::{
    YamlDataUpdateApproval, YamlUpdateStatus, apply_yaml_data_update_with_env,
    build_yaml_data_pages_url, check_yaml_data_update_with_env, rollback_yaml_data_update_with_env,
};
use classic_shared_core::path_core::non_empty_env_var;
use classic_vocabulary::Vocabulary;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Minimum allowed request timeout on [`UpdateOverrides`].
const MIN_OVERRIDE_TIMEOUT: Duration = Duration::from_millis(1);

/// Maximum allowed request timeout on [`UpdateOverrides`] (5 minutes).
const MAX_OVERRIDE_TIMEOUT: Duration = Duration::from_millis(300_000);

// ---------------------------------------------------------------------------
// Vocabulary outcome enums
// ---------------------------------------------------------------------------

/// Terminal outcome of an **App Update Notification** check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppUpdateOutcome {
    /// Installed version is `>=` the latest published version.
    UpToDate,
    /// A newer binary release is available.
    UpdateAvailable,
    /// Installed version is below `min_supported_version`.
    DeprecatedClient,
    /// Classification could not be determined from the manifest version.
    Unknown,
    /// No notification manifest exists on either Pages or Releases.
    NotPublished,
    /// Check failed due to invalid input, cache I/O, decode, or transport error.
    Failed,
}

impl Vocabulary for AppUpdateOutcome {
    const VARIANTS: &'static [Self] = &[
        Self::UpToDate,
        Self::UpdateAvailable,
        Self::DeprecatedClient,
        Self::Unknown,
        Self::NotPublished,
        Self::Failed,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::UpToDate => "up_to_date",
            Self::UpdateAvailable => "update_available",
            Self::DeprecatedClient => "deprecated_client",
            Self::Unknown => "unknown",
            Self::NotPublished => "not_published",
            Self::Failed => "failed",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::UpToDate => "Up to date",
            Self::UpdateAvailable => "Update available",
            Self::DeprecatedClient => "Client deprecated",
            Self::Unknown => "Unknown status",
            Self::NotPublished => "Not published",
            Self::Failed => "Update check failed",
        }
    }
}

impl AppUpdateOutcome {
    /// Returns the human-facing Display Label for this outcome.
    #[must_use]
    pub fn display_label(self) -> &'static str {
        Vocabulary::label(self)
    }

    /// Returns the underlying [`Classification`] when the check did not fail.
    #[must_use]
    pub fn classification(self) -> Option<Classification> {
        match self {
            Self::UpToDate => Some(Classification::UpToDate),
            Self::UpdateAvailable => Some(Classification::UpdateAvailable),
            Self::DeprecatedClient => Some(Classification::DeprecatedClient),
            Self::Unknown => Some(Classification::Unknown),
            Self::NotPublished => Some(Classification::NotPublished),
            Self::Failed => None,
        }
    }
}

impl From<Classification> for AppUpdateOutcome {
    fn from(value: Classification) -> Self {
        match value {
            Classification::UpToDate => Self::UpToDate,
            Classification::UpdateAvailable => Self::UpdateAvailable,
            Classification::DeprecatedClient => Self::DeprecatedClient,
            Classification::Unknown => Self::Unknown,
            Classification::NotPublished => Self::NotPublished,
        }
    }
}

/// Terminal outcome of a **YAML Data Update Channel** check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YamlCheckOutcome {
    /// Update checking is disabled in User Settings; no network or disk I/O occurred.
    Disabled,
    /// Installed YAML Data is current for this CLASSIC build.
    UpToDate,
    /// At least one compatible and fresher YAML Data file is available for review.
    UpdateAvailable,
    /// Manifest could not be classified (for example, unsupported `manifest_version`).
    Unknown,
    /// Check failed due to invalid input, inspection error, decode, or transport failure.
    Failed,
}

impl Vocabulary for YamlCheckOutcome {
    const VARIANTS: &'static [Self] = &[
        Self::Disabled,
        Self::UpToDate,
        Self::UpdateAvailable,
        Self::Unknown,
        Self::Failed,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::UpToDate => "up_to_date",
            Self::UpdateAvailable => "update_available",
            Self::Unknown => "unknown",
            Self::Failed => "failed",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::UpToDate => "Up to date",
            Self::UpdateAvailable => "Update available",
            Self::Unknown => "Unknown status",
            Self::Failed => "Check failed",
        }
    }
}

impl YamlCheckOutcome {
    /// Returns the human-facing Display Label for this outcome.
    #[must_use]
    pub fn display_label(self) -> &'static str {
        Vocabulary::label(self)
    }
}

/// Terminal outcome of applying a **YAML Data Update Approval**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YamlApplyOutcome {
    /// One or more approved files were installed cleanly with zero failures.
    Installed,
    /// Some approved files installed and others failed.
    PartialFailure,
    /// No files were installed and either every attempted file failed or a fatal error occurred.
    Failed,
    /// Apply succeeded with nothing left to install (already current or empty consent).
    NoChanges,
    /// Apply was refused because update checking is disabled.
    Disabled,
    /// The live release tag or an approved file's SHA-256 changed since review; re-check required.
    StaleApproval,
}

impl Vocabulary for YamlApplyOutcome {
    const VARIANTS: &'static [Self] = &[
        Self::Installed,
        Self::PartialFailure,
        Self::Failed,
        Self::NoChanges,
        Self::Disabled,
        Self::StaleApproval,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::PartialFailure => "partial_failure",
            Self::Failed => "failed",
            Self::NoChanges => "no_changes",
            Self::Disabled => "disabled",
            Self::StaleApproval => "stale_approval",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Installed => "Installed",
            Self::PartialFailure => "Partially installed",
            Self::Failed => "Apply failed",
            Self::NoChanges => "No changes",
            Self::Disabled => "Disabled",
            Self::StaleApproval => "Approval stale",
        }
    }
}

impl YamlApplyOutcome {
    /// Returns the human-facing Display Label for this outcome.
    #[must_use]
    pub fn display_label(self) -> &'static str {
        Vocabulary::label(self)
    }
}

/// Terminal outcome of rolling back first-party YAML Data files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YamlRollbackOutcome {
    /// At least one file was restored to its previous copy with zero failures.
    RolledBack,
    /// At least one file was restored and at least one file failed.
    PartialFailure,
    /// No file had a `.prev` copy to restore and no errors occurred.
    NoPreviousVersion,
    /// No file was restored and at least one file failed to roll back.
    Failed,
}

impl Vocabulary for YamlRollbackOutcome {
    const VARIANTS: &'static [Self] = &[
        Self::RolledBack,
        Self::PartialFailure,
        Self::NoPreviousVersion,
        Self::Failed,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::RolledBack => "rolled_back",
            Self::PartialFailure => "partial_failure",
            Self::NoPreviousVersion => "no_previous_version",
            Self::Failed => "failed",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::RolledBack => "Rolled back",
            Self::PartialFailure => "Partially rolled back",
            Self::NoPreviousVersion => "No previous version",
            Self::Failed => "Rollback failed",
        }
    }
}

impl YamlRollbackOutcome {
    /// Returns the human-facing Display Label for this outcome.
    #[must_use]
    pub fn display_label(self) -> &'static str {
        Vocabulary::label(self)
    }
}

// ---------------------------------------------------------------------------
// Total return types
// ---------------------------------------------------------------------------

/// Total result of an **App Update Notification** check.
#[derive(Debug)]
pub struct AppUpdateCheck {
    /// Terminal outcome for programmatic branching and bridge projection.
    pub outcome: AppUpdateOutcome,
    /// Structured Display Content ready for verbatim frontend rendering.
    pub display: AppNotificationDisplayContent,
    /// Latest binary version advertised by the manifest, when available.
    pub latest_version: Option<String>,
    /// RFC 3339 publication timestamp from the manifest, when available.
    pub published_at: Option<String>,
    /// Minimum supported client version from the manifest, when specified.
    pub min_supported_version: Option<String>,
    error: Option<UpdateError>,
}

impl AppUpdateCheck {
    /// Returns the typed underlying failure when `outcome == AppUpdateOutcome::Failed`.
    #[must_use]
    pub fn error(&self) -> Option<&UpdateError> {
        self.error.as_ref()
    }

    fn from_status(status: NotificationStatus) -> Self {
        let outcome = AppUpdateOutcome::from(status.classification);
        let display = describe_app_notification(&status);
        let latest_version = (!status.latest_version.is_empty()).then_some(status.latest_version);
        let published_at = (!status.published_at.is_empty()).then_some(status.published_at);
        Self {
            outcome,
            display,
            latest_version,
            published_at,
            min_supported_version: status.min_supported_version,
            error: None,
        }
    }

    fn from_error(err: UpdateError) -> Self {
        let display = describe_app_notification_error(&err);
        Self {
            outcome: AppUpdateOutcome::Failed,
            display,
            latest_version: None,
            published_at: None,
            min_supported_version: None,
            error: Some(err),
        }
    }
}

/// Total result of a **YAML Data Update Channel** check.
#[derive(Debug)]
pub struct YamlDataCheck {
    /// Terminal outcome for programmatic branching and bridge projection.
    pub outcome: YamlCheckOutcome,
    /// Structured Display Content ready for verbatim frontend rendering.
    pub display: YamlCheckDisplayContent,
    /// Immutable review-bound approval when compatible updates are available.
    pub approval: Option<YamlDataUpdateApproval>,
    error: Option<UpdateError>,
}

impl YamlDataCheck {
    /// Returns the typed underlying failure when `outcome == YamlCheckOutcome::Failed`.
    #[must_use]
    pub fn error(&self) -> Option<&UpdateError> {
        self.error.as_ref()
    }

    fn from_status(status: YamlUpdateStatus) -> Self {
        let approval = YamlDataUpdateApproval::from_status(&status);
        let display = describe_yaml_update_status(&status);
        let outcome = match status {
            YamlUpdateStatus::Disabled => YamlCheckOutcome::Disabled,
            YamlUpdateStatus::UpToDate { .. } => YamlCheckOutcome::UpToDate,
            YamlUpdateStatus::UpdateAvailable { .. } => YamlCheckOutcome::UpdateAvailable,
            YamlUpdateStatus::Unknown { .. } => YamlCheckOutcome::Unknown,
        };
        Self {
            outcome,
            display,
            approval,
            error: None,
        }
    }

    fn from_error(err: UpdateError) -> Self {
        let display = describe_yaml_update_check_error(&err);
        Self {
            outcome: YamlCheckOutcome::Failed,
            display,
            approval: None,
            error: Some(err),
        }
    }
}

/// Total result of applying a **YAML Data Update Approval**.
#[derive(Debug)]
pub struct YamlDataApply {
    /// Terminal outcome for programmatic branching and bridge projection.
    pub outcome: YamlApplyOutcome,
    /// Structured Display Content ready for verbatim frontend rendering.
    pub display: YamlApplyDisplayContent,
    error: Option<UpdateError>,
}

impl YamlDataApply {
    /// Returns the typed underlying failure when apply stopped before or outside
    /// per-file installation (`Disabled`, `StaleApproval`, or `Failed`).
    #[must_use]
    pub fn error(&self) -> Option<&UpdateError> {
        self.error.as_ref()
    }

    fn from_result(result: Result<crate::yaml_update::YamlUpdateReport>) -> Self {
        match result {
            Ok(report) => {
                let display = describe_yaml_apply_report(&report);
                let outcome = match (display.installed_count, display.failed_count) {
                    (installed, 0) if installed > 0 => YamlApplyOutcome::Installed,
                    (installed, failed) if installed > 0 && failed > 0 => {
                        YamlApplyOutcome::PartialFailure
                    }
                    (0, failed) if failed > 0 => YamlApplyOutcome::Failed,
                    _ => YamlApplyOutcome::NoChanges,
                };
                Self {
                    outcome,
                    display,
                    error: None,
                }
            }
            Err(err) => {
                let display = describe_yaml_apply_error(&err);
                let outcome = match err {
                    UpdateError::UpdateCheckDisabled => YamlApplyOutcome::Disabled,
                    UpdateError::DecisionStale { .. } | UpdateError::DecisionDigestStale { .. } => {
                        YamlApplyOutcome::StaleApproval
                    }
                    _ => YamlApplyOutcome::Failed,
                };
                Self {
                    outcome,
                    display,
                    error: Some(err),
                }
            }
        }
    }
}

/// Total result of rolling back first-party YAML Data files.
#[derive(Debug)]
pub struct YamlDataRollback {
    /// Terminal outcome for programmatic branching and bridge projection.
    pub outcome: YamlRollbackOutcome,
    /// Structured Display Content ready for verbatim frontend rendering.
    pub display: YamlRollbackDisplayContent,
    errors: Vec<(String, UpdateError)>,
}

impl YamlDataRollback {
    /// Returns the per-file errors for targets that failed to roll back.
    #[must_use]
    pub fn errors(&self) -> &[(String, UpdateError)] {
        &self.errors
    }

    fn from_outcomes(outcomes: Vec<(String, Result<crate::yaml_update::RollbackOutcome>)>) -> Self {
        let display = describe_yaml_rollback_outcomes(&outcomes);
        let outcome = match (display.rolled_back.len(), display.failed.len()) {
            (restored, 0) if restored > 0 => YamlRollbackOutcome::RolledBack,
            (restored, failures) if restored > 0 && failures > 0 => {
                YamlRollbackOutcome::PartialFailure
            }
            (0, failures) if failures > 0 => YamlRollbackOutcome::Failed,
            _ => YamlRollbackOutcome::NoPreviousVersion,
        };
        let errors = outcomes
            .into_iter()
            .filter_map(|(name, res)| res.err().map(|err| (name, err)))
            .collect();
        Self {
            outcome,
            display,
            errors,
        }
    }
}

// ---------------------------------------------------------------------------
// Tier-2 override seam
// ---------------------------------------------------------------------------

/// Policy for locating the **App Update Notification** cache directory under
/// [`UpdateOverrides`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NotificationCacheOverride {
    /// Derive `<user_cache_root>/CLASSIC/app-notification/evildarkarchon/CLASSIC-Fallout4`.
    /// When `user_cache_root` is `None`, caching degrades to disabled without
    /// reading OS cache environment variables.
    #[default]
    UnderUserCacheRoot,
    /// Store the App Update Notification cache directly in this directory.
    ExplicitDir(PathBuf),
    /// Disable App Update Notification disk caching completely.
    Disabled,
}

/// Cache location overrides for [`UpdateChannel::custom`].
///
/// Custom channels never read process environment variables (`LOCALAPPDATA`,
/// `APPDATA`, `XDG_CACHE_HOME`, `HOME`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpdateCacheOverride {
    /// Synthetic OS cache root used for YAML Data cache (`<root>/CLASSIC/yaml-cache`)
    /// and, when [`Self::app_notification_cache`] is
    /// [`NotificationCacheOverride::UnderUserCacheRoot`], for App Update Notification
    /// caching.
    pub user_cache_root: Option<PathBuf>,
    /// Override policy for the App Update Notification cache directory.
    pub app_notification_cache: NotificationCacheOverride,
}

/// Explicit endpoint, timeout, credential, and cache overrides for
/// [`UpdateChannel::custom`].
///
/// Process environment variables (`GITHUB_TOKEN` and OS cache roots) are never
/// read when constructing or driving a custom [`UpdateChannel`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateOverrides {
    /// GitHub-compatible Releases API base URL (without `/repos/...`).
    pub releases_base_url: String,
    /// Optional override for the App Update Notification Pages manifest URL.
    pub app_notification_pages_url: Option<String>,
    /// Optional override for the YAML Data Pages manifest URL.
    pub yaml_data_pages_url: Option<String>,
    /// Optional override for the release-asset download base URL.
    /// Production pins `https://github.com`; setting this enables local HTTP
    /// server downloads during end-to-end YAML Data apply tests.
    pub asset_download_base_url: Option<String>,
    /// Request timeout budget (`1ms..=300_000ms`; Pages also caps at `5s`).
    pub timeout: Duration,
    /// Optional explicit bearer token; `None` never reads `$GITHUB_TOKEN`.
    pub token: Option<String>,
    /// Cache root and notification cache directory overrides.
    pub cache: UpdateCacheOverride,
}

impl Default for UpdateOverrides {
    fn default() -> Self {
        Self {
            releases_base_url: DEFAULT_GITHUB_API_BASE_URL.to_string(),
            app_notification_pages_url: None,
            yaml_data_pages_url: None,
            asset_download_base_url: None,
            timeout: DEFAULT_API_TIMEOUT,
            token: None,
            cache: UpdateCacheOverride::default(),
        }
    }
}

impl UpdateOverrides {
    /// Convenience builder redirecting Releases API, both Pages manifest URLs,
    /// and YAML Data asset downloads to a local HTTP test server at `base_url`.
    ///
    /// Leaves cache root unset (`None`, never reading OS cache env vars) and
    /// `token` unset (`None`, never reading `$GITHUB_TOKEN`). Chain
    /// [`.with_cache_root`](Self::with_cache_root) or
    /// [`.with_notification_cache`](Self::with_notification_cache) to enable
    /// sandboxed disk caching.
    #[must_use]
    pub fn for_local_server(base_url: impl Into<String>) -> Self {
        let raw = base_url.into();
        let trimmed = raw.trim_end_matches('/');
        Self {
            releases_base_url: trimmed.to_string(),
            app_notification_pages_url: Some(format!(
                "{trimmed}/app-notification/manifest-latest.json"
            )),
            yaml_data_pages_url: Some(format!("{trimmed}/yaml-data/manifest-latest.json")),
            asset_download_base_url: Some(trimmed.to_string()),
            timeout: DEFAULT_API_TIMEOUT,
            token: None,
            cache: UpdateCacheOverride::default(),
        }
    }

    /// Set a synthetic user cache root used across check, apply, and rollback.
    #[must_use]
    pub fn with_cache_root(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cache.user_cache_root = Some(dir.into());
        self
    }

    /// Override the App Update Notification cache directory policy independently.
    #[must_use]
    pub fn with_notification_cache(mut self, policy: NotificationCacheOverride) -> Self {
        self.cache.app_notification_cache = policy;
        self
    }

    /// Disable both YAML cache root lookup and App Update Notification caching.
    #[must_use]
    pub fn without_cache(mut self) -> Self {
        self.cache = UpdateCacheOverride {
            user_cache_root: None,
            app_notification_cache: NotificationCacheOverride::Disabled,
        };
        self
    }

    /// Override the per-request timeout budget (`1ms..=300_000ms`).
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Set an explicit bearer token (never inferred from process environment).
    #[must_use]
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    fn validate(&self) -> Result<()> {
        if self.timeout < MIN_OVERRIDE_TIMEOUT || self.timeout > MAX_OVERRIDE_TIMEOUT {
            return Err(UpdateError::Generic(
                "timeout must be between 1ms and 300000ms".into(),
            ));
        }
        validate_override_url(&self.releases_base_url, true)?;
        if let Some(ref url) = self.app_notification_pages_url {
            validate_override_url(url, false)?;
        }
        if let Some(ref url) = self.yaml_data_pages_url {
            validate_override_url(url, false)?;
        }
        if let Some(ref url) = self.asset_download_base_url {
            validate_override_url(url, true)?;
        }
        Ok(())
    }
}

fn validate_override_url(value: &str, reject_query: bool) -> Result<()> {
    let url = url::Url::parse(value)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || (reject_query && url.query().is_some())
    {
        return Err(UpdateError::Generic(
            "update endpoints require an HTTP(S) URL without embedded credentials or fragment"
                .into(),
        ));
    }
    Ok(())
}

/// Configured first-party update channel covering both **App Update Notification**
/// and the **YAML Data Update Channel**.
///
/// Production callers should prefer the zero-setup Tier-1 free functions
/// ([`check_app_updates`], [`check_yaml_data_updates`],
/// [`apply_yaml_data_updates`], [`rollback_yaml_data_updates`]). Construct an
/// `UpdateChannel` via [`UpdateChannel::custom`] for local HTTP test servers or
/// controlled mirrors without touching process environment variables.
#[derive(Debug, Clone)]
pub struct UpdateChannel {
    client: GithubClient,
    app_notification_pages_url: String,
    yaml_data_pages_url: String,
    cache: UpdateCacheOverride,
}

impl UpdateChannel {
    /// Construct a custom channel from explicit [`UpdateOverrides`].
    ///
    /// Validates all URLs and the timeout (`1ms..=300_000ms`) before performing
    /// any I/O. Never reads `GITHUB_TOKEN` or OS cache environment variables.
    ///
    /// # Errors
    ///
    /// Returns [`UpdateError`] if any configured URL or timeout is invalid, or
    /// if the underlying HTTP client fails to initialize.
    pub fn custom(overrides: UpdateOverrides) -> Result<Self> {
        overrides.validate()?;
        let asset_base = overrides
            .asset_download_base_url
            .unwrap_or_else(|| DEFAULT_ASSET_DOWNLOAD_BASE_URL.to_string());
        let client = GithubClient::custom(
            FIRST_PARTY_OWNER,
            FIRST_PARTY_REPO,
            overrides.releases_base_url,
            asset_base,
            overrides.timeout,
            overrides.token,
        )?;
        let app_notification_pages_url = overrides
            .app_notification_pages_url
            .unwrap_or_else(|| build_app_notification_pages_url(&client));
        let yaml_data_pages_url = overrides
            .yaml_data_pages_url
            .unwrap_or_else(|| build_yaml_data_pages_url(&client));
        Ok(Self {
            client,
            app_notification_pages_url,
            yaml_data_pages_url,
            cache: overrides.cache,
        })
    }

    /// Check the payload-free **App Update Notification** channel for
    /// `installed_version`.
    pub async fn check_app_updates(&self, installed_version: &str) -> AppUpdateCheck {
        if let Err(err) = validate_installed_version(installed_version) {
            return AppUpdateCheck::from_error(err);
        }

        let cache_dir = match self.prepare_notification_cache_dir() {
            Ok(dir) => dir,
            Err(err) => return AppUpdateCheck::from_error(err),
        };

        match check_app_notification_with(
            &self.client,
            &self.app_notification_pages_url,
            cache_dir.as_deref(),
            installed_version,
        )
        .await
        {
            Ok(status) => AppUpdateCheck::from_status(status),
            Err(err) => AppUpdateCheck::from_error(err),
        }
    }

    /// Check the **YAML Data Update Channel** for `installation_root`.
    ///
    /// Short-circuits with [`YamlCheckOutcome::Disabled`] when `enabled == false`
    /// without any I/O, and rejects an empty `installation_root` upfront before I/O.
    pub async fn check_yaml_data_updates(
        &self,
        installation_root: &Path,
        enabled: bool,
    ) -> YamlDataCheck {
        let env = synthetic_cache_env(self.cache.user_cache_root.as_deref());
        match check_yaml_data_update_with_env(
            &self.client,
            &self.yaml_data_pages_url,
            installation_root,
            enabled,
            &env,
        )
        .await
        {
            Ok(status) => YamlDataCheck::from_status(status),
            Err(err) => YamlDataCheck::from_error(err),
        }
    }

    /// Apply a user-reviewed [`YamlDataUpdateApproval`] for `installation_root`.
    ///
    /// Short-circuits with [`YamlApplyOutcome::Disabled`] when `enabled == false`
    /// without any I/O, and rejects an empty `installation_root` upfront before I/O.
    pub async fn apply_yaml_data_updates(
        &self,
        installation_root: &Path,
        enabled: bool,
        approval: &YamlDataUpdateApproval,
    ) -> YamlDataApply {
        let env = synthetic_cache_env(self.cache.user_cache_root.as_deref());
        let result = apply_yaml_data_update_with_env(
            &self.client,
            &self.yaml_data_pages_url,
            installation_root,
            enabled,
            approval,
            &env,
        )
        .await;
        YamlDataApply::from_result(result)
    }

    /// Synchronously roll back every first-party shippable YAML Data file to its
    /// retained `.prev` copy.
    #[must_use]
    pub fn rollback_yaml_data_updates(&self) -> YamlDataRollback {
        let env = synthetic_cache_env(self.cache.user_cache_root.as_deref());
        let outcomes = rollback_yaml_data_update_with_env(&env);
        YamlDataRollback::from_outcomes(outcomes)
    }

    fn prepare_notification_cache_dir(&self) -> Result<Option<PathBuf>> {
        match &self.cache.app_notification_cache {
            NotificationCacheOverride::Disabled => Ok(None),
            NotificationCacheOverride::ExplicitDir(dir) => {
                std::fs::create_dir_all(dir).map_err(|source| {
                    UpdateError::NotificationCacheIo {
                        path: dir.clone(),
                        source,
                    }
                })?;
                Ok(Some(dir.clone()))
            }
            NotificationCacheOverride::UnderUserCacheRoot => {
                let env = synthetic_cache_env(self.cache.user_cache_root.as_deref());
                map_ensure_cache_result(ensure_notification_cache_dir_with_env(
                    self.client.owner(),
                    self.client.repo(),
                    env,
                ))
            }
        }
    }
}

/// Build a pure, zero-env lookup closure backed exclusively by an optional
/// synthetic cache root directory. Never reads process environment variables.
fn synthetic_cache_env(root: Option<&Path>) -> impl Fn(&str) -> Option<String> + use<> {
    let root_string = root.map(|path| path.to_string_lossy().into_owned());
    move |key: &str| {
        let value = root_string.as_ref()?;
        match key {
            "LOCALAPPDATA" | "APPDATA" | "XDG_CACHE_HOME" | "HOME" => Some(value.clone()),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Tier-1 zero-setup production defaults
// ---------------------------------------------------------------------------

/// Check the first-party payload-free **App Update Notification** channel using
/// production endpoints, a shared pooled HTTP client, opportunistic
/// `$GITHUB_TOKEN` auth, and OS local app-data caching.
pub async fn check_app_updates(installed_version: &str) -> AppUpdateCheck {
    if let Err(err) = validate_installed_version(installed_version) {
        return AppUpdateCheck::from_error(err);
    }

    let client = match GithubClient::production() {
        Ok(client) => client,
        Err(err) => return AppUpdateCheck::from_error(err),
    };

    let cache_dir = match map_ensure_cache_result(ensure_notification_cache_dir_with_env(
        client.owner(),
        client.repo(),
        non_empty_env_var,
    )) {
        Ok(dir) => dir,
        Err(err) => return AppUpdateCheck::from_error(err),
    };

    let pages_url = build_app_notification_pages_url(&client);
    match check_app_notification_with(&client, &pages_url, cache_dir.as_deref(), installed_version)
        .await
    {
        Ok(status) => AppUpdateCheck::from_status(status),
        Err(err) => AppUpdateCheck::from_error(err),
    }
}

/// Check the first-party **YAML Data Update Channel** for `installation_root`
/// using production endpoints, a shared pooled HTTP client, and OS cache storage.
///
/// Short-circuits with [`YamlCheckOutcome::Disabled`] when `enabled == false`
/// without any I/O, and rejects an empty `installation_root` upfront before I/O.
pub async fn check_yaml_data_updates(installation_root: &Path, enabled: bool) -> YamlDataCheck {
    if !enabled {
        return YamlDataCheck::from_status(YamlUpdateStatus::Disabled);
    }
    if installation_root.as_os_str().is_empty() {
        return YamlDataCheck::from_error(UpdateError::Generic(
            "installation_root must not be empty".to_string(),
        ));
    }

    let client = match GithubClient::production() {
        Ok(client) => client,
        Err(err) => return YamlDataCheck::from_error(err),
    };

    let pages_url = build_yaml_data_pages_url(&client);
    match check_yaml_data_update_with_env(
        &client,
        &pages_url,
        installation_root,
        enabled,
        &non_empty_env_var,
    )
    .await
    {
        Ok(status) => YamlDataCheck::from_status(status),
        Err(err) => YamlDataCheck::from_error(err),
    }
}

/// Apply a user-reviewed [`YamlDataUpdateApproval`] for `installation_root`
/// against the first-party **YAML Data Update Channel**.
///
/// Short-circuits with [`YamlApplyOutcome::Disabled`] when `enabled == false`
/// without any I/O, and rejects an empty `installation_root` upfront before I/O.
pub async fn apply_yaml_data_updates(
    installation_root: &Path,
    enabled: bool,
    approval: &YamlDataUpdateApproval,
) -> YamlDataApply {
    if !enabled {
        return YamlDataApply::from_result(Err(UpdateError::UpdateCheckDisabled));
    }
    if installation_root.as_os_str().is_empty() {
        return YamlDataApply::from_result(Err(UpdateError::Generic(
            "installation_root must not be empty".to_string(),
        )));
    }

    let client = match GithubClient::production() {
        Ok(client) => client,
        Err(err) => return YamlDataApply::from_result(Err(err)),
    };

    let pages_url = build_yaml_data_pages_url(&client);
    let result = apply_yaml_data_update_with_env(
        &client,
        &pages_url,
        installation_root,
        enabled,
        approval,
        &non_empty_env_var,
    )
    .await;
    YamlDataApply::from_result(result)
}

/// Synchronously roll back every first-party shippable YAML Data file to its
/// retained `.prev` copy in the per-user YAML Data cache directory.
#[must_use]
pub fn rollback_yaml_data_updates() -> YamlDataRollback {
    let outcomes = rollback_yaml_data_update_with_env(&non_empty_env_var);
    YamlDataRollback::from_outcomes(outcomes)
}

/// Produce confirmation prompt Display Content for rolling back updated YAML Data.
#[must_use]
pub fn yaml_rollback_confirmation() -> YamlOperationConfirmation {
    describe_yaml_rollback_confirmation()
}

#[cfg(test)]
#[path = "channel_tests.rs"]
mod tests;
