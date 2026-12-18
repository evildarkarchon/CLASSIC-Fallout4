//! Structured Display Content for CLASSIC's two update channels:
//!
//! 1. **App Update Notifications** — strictly payload-free release status and
//!    HTTPS CTA guidance (never binary auto-download or auto-update).
//! 2. **`YAML Data Update Channel`** — manual, user-reviewed `Check`, `Apply`,
//!    and `Rollback` status and summary content.
//!
//! Display Content decides wording, severity hints, and typed facts so frontends
//! (`classic-tui`, `classic-iced`, etc.) apply their own Display Layout without
//! duplicating prose or matching on [`crate::Classification`] to build strings.

use crate::channel::AppUpdateOutcome;
use crate::error::{Result, UpdateError};
use crate::notification::{Classification, NotificationStatus, resolve_cta_url};
use crate::yaml_update::{
    FileInstallOutcome, RejectedManifestFile, RollbackOutcome, YamlDataUpdateApproval,
    YamlManifestFile, YamlUpdateReport, YamlUpdateStatus,
};
use classic_vocabulary::Vocabulary;
use serde::{Deserialize, Serialize};

/// Severity hint for update-channel Display Content.
///
/// Frontends map this onto their own styling without naming colors or widgets
/// in core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateDisplaySeverity {
    /// Neutral informational state.
    Info,
    /// Noteworthy or actionable state that is not an error.
    Notice,
    /// Attention-requiring condition (deprecation, partial failure,
    /// incompatible files, or stale review decision).
    Warning,
    /// Operation failed.
    Failure,
    /// Check or operation completed cleanly.
    Success,
}

impl Vocabulary for UpdateDisplaySeverity {
    const VARIANTS: &'static [Self] = &[
        Self::Info,
        Self::Notice,
        Self::Warning,
        Self::Failure,
        Self::Success,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Notice => "notice",
            Self::Warning => "warning",
            Self::Failure => "failure",
            Self::Success => "success",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Notice => "Notice",
            Self::Warning => "Warning",
            Self::Failure => "Failure",
            Self::Success => "Success",
        }
    }
}

impl UpdateDisplaySeverity {
    /// Returns the human-facing Display Label for this severity.
    #[must_use]
    pub fn display_label(self) -> &'static str {
        Vocabulary::label(self)
    }
}

/// Structured Display Content for a payload-free App Update Notification check
/// outcome or error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppNotificationDisplayContent {
    /// Severity hint for frontend styling.
    pub severity: UpdateDisplaySeverity,
    /// Terminal outcome of the check (`AppUpdateOutcome::Failed` on error).
    pub outcome: AppUpdateOutcome,
    /// Underlying classification when the check produced a status; `None` for
    /// transport or validation errors.
    pub classification: Option<Classification>,
    /// Short human-facing Display Label (from [`AppUpdateOutcome::display_label`]).
    pub label: &'static str,
    /// Single-line status summary suitable for status bars, banners, or inline
    /// status rows.
    pub headline: String,
    /// Secondary detail lines (manifest body text, deprecation upgrade
    /// guidance, etc.).
    pub detail_lines: Vec<String>,
    /// Validated `https://` call-to-action URL populated if and only if
    /// `is_actionable` is `true` (`UpdateAvailable` and `DeprecatedClient`).
    /// Never triggers binary download or auto-update.
    pub cta_url: Option<String>,
    /// Whether this outcome invites the user to visit the releases page.
    pub is_actionable: bool,
}

/// Produce structured Display Content for a payload-free App Update
/// Notification status.
#[must_use]
pub(crate) fn describe_app_notification(
    status: &NotificationStatus,
) -> AppNotificationDisplayContent {
    let outcome = AppUpdateOutcome::from(status.classification);
    let label = outcome.display_label();
    let display_title = status
        .display
        .as_ref()
        .map(|display| display.title.trim())
        .filter(|title| !title.is_empty());
    let display_body = status
        .display
        .as_ref()
        .map(|display| display.body.trim())
        .filter(|body| !body.is_empty());
    let display_cta = status
        .display
        .as_ref()
        .and_then(|display| display.cta_url.as_deref());

    match status.classification {
        Classification::UpToDate => AppNotificationDisplayContent {
            severity: UpdateDisplaySeverity::Success,
            outcome,
            classification: Some(Classification::UpToDate),
            label,
            headline: "You are up to date".to_string(),
            detail_lines: Vec::new(),
            cta_url: None,
            is_actionable: false,
        },
        Classification::UpdateAvailable => {
            let latest = format_version_tag(&status.latest_version);
            let headline = match display_title {
                Some(title) => format!("Update available: {latest} — {title}"),
                None => format!("Update available: {latest}"),
            };
            let detail_lines = display_body
                .map(|body| vec![body.to_string()])
                .unwrap_or_default();
            AppNotificationDisplayContent {
                severity: UpdateDisplaySeverity::Notice,
                outcome,
                classification: Some(Classification::UpdateAvailable),
                label,
                headline,
                detail_lines,
                cta_url: Some(resolve_cta_url(display_cta)),
                is_actionable: true,
            }
        }
        Classification::DeprecatedClient => {
            let latest = format_version_tag(&status.latest_version);
            let min = status
                .min_supported_version
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(format_version_tag);
            let (headline, guidance) = match min {
                Some(min_tag) => (
                    format!("Client deprecated (min {min_tag}); upgrade to {latest}"),
                    format!(
                        "This CLASSIC build is below the minimum supported version ({min_tag}). Upgrade to {latest} to continue receiving support."
                    ),
                ),
                None => (
                    format!("Client deprecated; upgrade to {latest}"),
                    format!(
                        "This CLASSIC build is no longer supported. Upgrade to {latest} to continue receiving support."
                    ),
                ),
            };
            let mut detail_lines = vec![guidance];
            if let Some(title) = display_title {
                detail_lines.push(title.to_string());
            }
            if let Some(body) = display_body {
                detail_lines.push(body.to_string());
            }
            AppNotificationDisplayContent {
                severity: UpdateDisplaySeverity::Warning,
                outcome,
                classification: Some(Classification::DeprecatedClient),
                label,
                headline,
                detail_lines,
                cta_url: Some(resolve_cta_url(display_cta)),
                is_actionable: true,
            }
        }
        Classification::Unknown => {
            let headline = match status
                .parse_error
                .as_deref()
                .map(str::trim)
                .filter(|detail| !detail.is_empty())
            {
                Some(detail) => format!("Update check returned unknown status: {detail}"),
                None => "Update check returned unknown status".to_string(),
            };
            AppNotificationDisplayContent {
                severity: UpdateDisplaySeverity::Warning,
                outcome,
                classification: Some(Classification::Unknown),
                label,
                headline,
                detail_lines: Vec::new(),
                cta_url: None,
                is_actionable: false,
            }
        }
        Classification::NotPublished => AppNotificationDisplayContent {
            severity: UpdateDisplaySeverity::Info,
            outcome,
            classification: Some(Classification::NotPublished),
            label,
            headline: "No update information available".to_string(),
            detail_lines: Vec::new(),
            cta_url: None,
            is_actionable: false,
        },
    }
}

/// Produce structured Display Content for a typed App Update Notification
/// check error.
#[must_use]
pub(crate) fn describe_app_notification_error(
    error: &UpdateError,
) -> AppNotificationDisplayContent {
    describe_app_notification_error_message(&error.to_string())
}

/// Produce structured Display Content for an App Update Notification check
/// error message when a caller already flattened the error string.
#[must_use]
pub(crate) fn describe_app_notification_error_message(
    message: &str,
) -> AppNotificationDisplayContent {
    let detail = non_empty_or(message, "unknown error");
    AppNotificationDisplayContent {
        severity: UpdateDisplaySeverity::Failure,
        outcome: AppUpdateOutcome::Failed,
        classification: None,
        label: AppUpdateOutcome::Failed.display_label(),
        headline: format!("Update check failed: {detail}"),
        detail_lines: Vec::new(),
        cta_url: None,
        is_actionable: false,
    }
}

fn format_version_tag(version: &str) -> String {
    let trimmed = version.trim();
    let bare = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    if bare.is_empty() {
        "unknown".to_string()
    } else {
        format!("v{bare}")
    }
}

fn non_empty_or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}

// ---------------------------------------------------------------------------
// YAML Data Update Channel Display Content
// ---------------------------------------------------------------------------

/// Display summary for one install-eligible file in a `YAML Data Update Channel`
/// review card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlCompatibleFileSummary {
    /// Canonical YAML Data file name (e.g. `"CLASSIC Main.yaml"`).
    pub name: String,
    /// Advertised `MAJOR.MINOR` schema version.
    pub schema_version: String,
    /// Advisory file size in bytes.
    pub size_bytes: u64,
    /// Single-line human-readable summary for review lists.
    pub summary: String,
}

/// Display summary for one incompatible or unknown file skipped during check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlIncompatibleFileSummary {
    /// Canonical file name advertised by the manifest.
    pub name: String,
    /// Advertised `MAJOR.MINOR` schema version.
    pub schema_version: String,
    /// Diagnostic reason the file cannot be installed by this client build.
    pub reason: String,
    /// Single-line human-readable summary for review lists.
    pub summary: String,
}

/// Structured Display Content for a `YAML Data Update Channel` check outcome
/// or error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlCheckDisplayContent {
    /// Severity hint for frontend styling.
    pub severity: UpdateDisplaySeverity,
    /// Concise primary status line.
    pub headline: String,
    /// Secondary detail or guidance lines.
    pub detail_lines: Vec<String>,
    /// Manifest release tag when a manifest was fetched.
    pub release_tag: Option<String>,
    /// Manifest publication timestamp when a manifest was fetched.
    pub published_at: Option<String>,
    /// Install-eligible files awaiting user review before `Apply`.
    pub compatible_files: Vec<YamlCompatibleFileSummary>,
    /// Manifest files skipped as incompatible or unknown to this build.
    pub incompatible_files: Vec<YamlIncompatibleFileSummary>,
    /// Upgrade notice surfaced whenever incompatible files exist in the release.
    pub upgrade_notice: Option<String>,
    /// Whether the user can review and proceed to `Apply` from this check.
    pub can_apply: bool,
}

/// Structured confirmation copy for user-reviewed YAML Data `Apply` and
/// `Rollback` prompts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlOperationConfirmation {
    /// Prompt heading.
    pub title: &'static str,
    /// Primary confirmation question naming scope and counts.
    pub summary: String,
    /// Supporting detail lines (rollback retention, approved file names, etc.).
    pub detail_lines: Vec<String>,
}

/// Structured Display Content for a `YAML Data Update Channel` apply report or
/// error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlApplyDisplayContent {
    /// Severity hint for frontend styling.
    pub severity: UpdateDisplaySeverity,
    /// Concise outcome headline.
    pub headline: String,
    /// Secondary guidance or error detail lines.
    pub detail_lines: Vec<String>,
    /// Per-file lines for installed files.
    pub installed_lines: Vec<String>,
    /// Per-file lines for failed files.
    pub failed_lines: Vec<String>,
    /// Number of files installed.
    pub installed_count: usize,
    /// Number of files that failed to install.
    pub failed_count: usize,
    /// Whether the user must re-run Check before retrying Apply (for example,
    /// when a reviewed release tag or digest became stale).
    pub requires_recheck: bool,
}

/// Per-file failure entry in a YAML Data rollback summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlRollbackFailureSummary {
    /// Canonical YAML Data file name that failed to roll back.
    pub file_name: String,
    /// Underlying failure diagnostic.
    pub reason: String,
}

/// Structured Display Content for a `YAML Data Update Channel` rollback batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlRollbackDisplayContent {
    /// Severity hint for frontend styling.
    pub severity: UpdateDisplaySeverity,
    /// Concise outcome headline.
    pub headline: String,
    /// Ordered per-file summary lines (rolled back, no previous version, failed).
    pub detail_lines: Vec<String>,
    /// Files restored to their previous cached copy.
    pub rolled_back: Vec<String>,
    /// Files that had no `.prev` copy to restore.
    pub no_previous_version: Vec<String>,
    /// Files whose rollback failed.
    pub failed: Vec<YamlRollbackFailureSummary>,
}

/// Produce structured Display Content for a `YAML Data Update Channel` check
/// outcome.
#[must_use]
pub(crate) fn describe_yaml_update_status(status: &YamlUpdateStatus) -> YamlCheckDisplayContent {
    match status {
        YamlUpdateStatus::Disabled => YamlCheckDisplayContent {
            severity: UpdateDisplaySeverity::Notice,
            headline: "YAML Data update check is disabled in User Settings.".to_string(),
            detail_lines: vec![
                "Enable \"Check for Updates on Startup\" in User Settings to check for YAML Data updates."
                    .to_string(),
            ],
            release_tag: None,
            published_at: None,
            compatible_files: Vec::new(),
            incompatible_files: Vec::new(),
            upgrade_notice: None,
            can_apply: false,
        },
        YamlUpdateStatus::UpdateAvailable {
            manifest,
            compatible_files,
            incompatible_files,
        } => {
            let compatible = compatible_files
                .iter()
                .map(summarize_compatible_file)
                .collect::<Vec<_>>();
            let incompatible = incompatible_files
                .iter()
                .map(summarize_incompatible_file)
                .collect::<Vec<_>>();
            let headline = format!(
                "{} available in release {}.",
                counted(
                    compatible.len() as u64,
                    "compatible YAML Data file",
                    "compatible YAML Data files"
                ),
                manifest.release_tag
            );
            let upgrade_notice = (!incompatible.is_empty()).then(|| {
                format!(
                    "Release {} also includes {} that this CLASSIC build cannot install. Upgrade CLASSIC to consume the newer YAML Data.",
                    manifest.release_tag,
                    counted(
                        incompatible.len() as u64,
                        "incompatible file",
                        "incompatible files"
                    )
                )
            });
            let can_apply = !compatible.is_empty();
            YamlCheckDisplayContent {
                severity: UpdateDisplaySeverity::Notice,
                headline,
                detail_lines: Vec::new(),
                release_tag: Some(manifest.release_tag.clone()),
                published_at: Some(manifest.published_at.clone()),
                compatible_files: compatible,
                incompatible_files: incompatible,
                upgrade_notice,
                can_apply,
            }
        }
        YamlUpdateStatus::UpToDate {
            manifest,
            incompatible_files,
        } => {
            let incompatible = incompatible_files
                .iter()
                .map(summarize_incompatible_file)
                .collect::<Vec<_>>();
            if incompatible.is_empty() {
                YamlCheckDisplayContent {
                    severity: UpdateDisplaySeverity::Success,
                    headline: format!(
                        "Installed YAML Data is up to date (release {}).",
                        manifest.release_tag
                    ),
                    detail_lines: Vec::new(),
                    release_tag: Some(manifest.release_tag.clone()),
                    published_at: Some(manifest.published_at.clone()),
                    compatible_files: Vec::new(),
                    incompatible_files: Vec::new(),
                    upgrade_notice: None,
                    can_apply: false,
                }
            } else {
                YamlCheckDisplayContent {
                    severity: UpdateDisplaySeverity::Warning,
                    headline: format!(
                        "Installed YAML Data is current for this CLASSIC build, but release {} advertises {}.",
                        manifest.release_tag,
                        counted(
                            incompatible.len() as u64,
                            "incompatible file",
                            "incompatible files"
                        )
                    ),
                    detail_lines: Vec::new(),
                    release_tag: Some(manifest.release_tag.clone()),
                    published_at: Some(manifest.published_at.clone()),
                    compatible_files: Vec::new(),
                    incompatible_files: incompatible,
                    upgrade_notice: Some(
                        "Upgrade CLASSIC to consume the newer YAML Data.".to_string(),
                    ),
                    can_apply: false,
                }
            }
        }
        YamlUpdateStatus::Unknown { reason } => {
            let trimmed = reason.trim();
            let headline = if trimmed.is_empty() {
                "YAML Data update status is unknown.".to_string()
            } else {
                format!("YAML Data update status is unknown: {trimmed}")
            };
            YamlCheckDisplayContent {
                severity: UpdateDisplaySeverity::Warning,
                headline,
                detail_lines: Vec::new(),
                release_tag: None,
                published_at: None,
                compatible_files: Vec::new(),
                incompatible_files: Vec::new(),
                upgrade_notice: None,
                can_apply: false,
            }
        }
    }
}

/// Produce structured Display Content for a typed YAML Data update check error.
#[must_use]
pub(crate) fn describe_yaml_update_check_error(error: &UpdateError) -> YamlCheckDisplayContent {
    describe_yaml_update_check_error_message(&error.to_string())
}

/// Produce structured Display Content for a YAML Data update check error
/// message.
#[must_use]
pub(crate) fn describe_yaml_update_check_error_message(message: &str) -> YamlCheckDisplayContent {
    let detail = non_empty_or(message, "unknown error");
    YamlCheckDisplayContent {
        severity: UpdateDisplaySeverity::Failure,
        headline: format!("YAML Data update check failed: {detail}"),
        detail_lines: Vec::new(),
        release_tag: None,
        published_at: None,
        compatible_files: Vec::new(),
        incompatible_files: Vec::new(),
        upgrade_notice: None,
        can_apply: false,
    }
}

/// Produce confirmation prompt copy before applying a user-reviewed
/// [`YamlDataUpdateApproval`].
#[must_use]
pub(crate) fn describe_yaml_apply_confirmation(
    approval: &YamlDataUpdateApproval,
) -> YamlOperationConfirmation {
    let mut detail_lines = Vec::with_capacity(1 + approval.len());
    detail_lines
        .push("Previously installed copies are retained for one-step rollback.".to_string());
    detail_lines.extend(approval.files().iter().map(|file| file.name.clone()));

    YamlOperationConfirmation {
        title: "Apply YAML Data Updates",
        summary: format!(
            "Download and install {} from release {}?",
            counted(
                approval.len() as u64,
                "approved YAML Data file",
                "approved YAML Data files"
            ),
            approval.release_tag()
        ),
        detail_lines,
    }
}

/// Produce confirmation prompt copy before rolling back updated YAML Data.
#[must_use]
pub(crate) fn describe_yaml_rollback_confirmation() -> YamlOperationConfirmation {
    YamlOperationConfirmation {
        title: "Rollback YAML Data Update",
        summary: "Restore the previously installed copy of each updated YAML Data file?"
            .to_string(),
        detail_lines: vec![
            "Each rolled-back file swaps out its current cached copy for the previous version."
                .to_string(),
        ],
    }
}

/// Produce structured Display Content for a completed YAML Data apply report.
#[must_use]
pub(crate) fn describe_yaml_apply_report(report: &YamlUpdateReport) -> YamlApplyDisplayContent {
    let mut installed_lines = Vec::with_capacity(report.installed.len());
    let mut failed_lines = Vec::with_capacity(report.failed.len());

    for outcome in report.installed.iter().chain(&report.failed) {
        match outcome {
            FileInstallOutcome::Installed {
                name,
                schema_version,
                created_prev,
            } => {
                let line = if *created_prev {
                    format!("{name} (schema {schema_version}, previous copy retained)")
                } else {
                    format!("{name} (schema {schema_version})")
                };
                installed_lines.push(line);
            }
            FileInstallOutcome::Failed { name, reason } => {
                failed_lines.push(format!("{name}: {}", non_empty_or(reason, "unknown error")));
            }
        }
    }

    let installed_count = installed_lines.len();
    let failed_count = failed_lines.len();

    let (severity, headline) = match (installed_count, failed_count) {
        (installed, 0) if installed > 0 => (
            UpdateDisplaySeverity::Success,
            format!(
                "Installed {}. Previous copies are retained for rollback.",
                counted(installed as u64, "YAML Data file", "YAML Data files")
            ),
        ),
        (installed, failed) if installed > 0 && failed > 0 => (
            UpdateDisplaySeverity::Warning,
            format!(
                "Installed {}; {failed} failed.",
                counted(installed as u64, "YAML Data file", "YAML Data files")
            ),
        ),
        (0, failed) if failed > 0 => (
            UpdateDisplaySeverity::Failure,
            format!("No YAML Data files were installed ({failed} failed)."),
        ),
        _ => (
            UpdateDisplaySeverity::Info,
            "No compatible YAML Data updates were installed.".to_string(),
        ),
    };

    YamlApplyDisplayContent {
        severity,
        headline,
        detail_lines: Vec::new(),
        installed_lines,
        failed_lines,
        installed_count,
        failed_count,
        requires_recheck: false,
    }
}

/// Produce structured Display Content for a typed YAML Data apply error.
#[must_use]
pub(crate) fn describe_yaml_apply_error(error: &UpdateError) -> YamlApplyDisplayContent {
    match error {
        UpdateError::UpdateCheckDisabled => YamlApplyDisplayContent {
            severity: UpdateDisplaySeverity::Notice,
            headline: "YAML Data update apply refused: Update Check is disabled in User Settings."
                .to_string(),
            detail_lines: vec![
                "Enable \"Check for Updates on Startup\" in User Settings and try again."
                    .to_string(),
            ],
            installed_lines: Vec::new(),
            failed_lines: Vec::new(),
            installed_count: 0,
            failed_count: 0,
            requires_recheck: false,
        },
        UpdateError::DecisionStale { approved, manifest } => YamlApplyDisplayContent {
            severity: UpdateDisplaySeverity::Warning,
            headline: format!(
                "Approved YAML Data release {approved} is stale; live release is {manifest}."
            ),
            detail_lines: vec![
                "Run \"Check for Data Updates\" again to review the latest release before applying."
                    .to_string(),
            ],
            installed_lines: Vec::new(),
            failed_lines: Vec::new(),
            installed_count: 0,
            failed_count: 0,
            requires_recheck: true,
        },
        UpdateError::DecisionDigestStale {
            release_tag, file, ..
        } => YamlApplyDisplayContent {
            severity: UpdateDisplaySeverity::Warning,
            headline: format!(
                "Approved file {file} in release {release_tag} changed since review."
            ),
            detail_lines: vec![
                "Run \"Check for Data Updates\" again to review the updated file before applying."
                    .to_string(),
            ],
            installed_lines: Vec::new(),
            failed_lines: Vec::new(),
            installed_count: 0,
            failed_count: 0,
            requires_recheck: true,
        },
        other => describe_yaml_apply_error_message(&other.to_string()),
    }
}

/// Produce structured Display Content for a flattened YAML Data apply error
/// message.
#[must_use]
pub(crate) fn describe_yaml_apply_error_message(message: &str) -> YamlApplyDisplayContent {
    let detail = non_empty_or(message, "unknown error");
    YamlApplyDisplayContent {
        severity: UpdateDisplaySeverity::Failure,
        headline: format!("YAML Data update apply failed: {detail}"),
        detail_lines: Vec::new(),
        installed_lines: Vec::new(),
        failed_lines: Vec::new(),
        installed_count: 0,
        failed_count: 0,
        requires_recheck: false,
    }
}

/// Produce structured Display Content for per-file YAML Data rollback outcomes.
#[must_use]
pub(crate) fn describe_yaml_rollback_outcomes(
    outcomes: &[(String, Result<RollbackOutcome>)],
) -> YamlRollbackDisplayContent {
    let mut rolled_back = Vec::new();
    let mut no_previous_version = Vec::new();
    let mut failed = Vec::new();
    let mut detail_lines = Vec::with_capacity(outcomes.len());

    for (requested_name, outcome) in outcomes {
        match outcome {
            Ok(RollbackOutcome::RolledBack { file_name }) => {
                detail_lines.push(format!("Rolled back {file_name}."));
                rolled_back.push(file_name.clone());
            }
            Ok(RollbackOutcome::NoPreviousVersion { file_name }) => {
                detail_lines.push(format!("No previous version for {file_name}."));
                no_previous_version.push(file_name.clone());
            }
            Err(error) => {
                let reason = error.to_string();
                detail_lines.push(format!("Failed to roll back {requested_name}: {reason}"));
                failed.push(YamlRollbackFailureSummary {
                    file_name: requested_name.clone(),
                    reason,
                });
            }
        }
    }

    let (severity, headline) = match (rolled_back.len(), no_previous_version.len(), failed.len()) {
        (restored, 0, 0) if restored > 0 => (
            UpdateDisplaySeverity::Success,
            format!(
                "Rolled back {}.",
                counted(restored as u64, "YAML Data file", "YAML Data files")
            ),
        ),
        (restored, skipped, 0) if restored > 0 && skipped > 0 => (
            UpdateDisplaySeverity::Success,
            format!(
                "Rolled back {}; {skipped} had no previous version.",
                counted(restored as u64, "YAML Data file", "YAML Data files")
            ),
        ),
        (restored, _, failures) if restored > 0 && failures > 0 => (
            UpdateDisplaySeverity::Warning,
            format!(
                "Rolled back {}; {failures} failed.",
                counted(restored as u64, "YAML Data file", "YAML Data files")
            ),
        ),
        (0, _, failures) if failures > 0 => (
            UpdateDisplaySeverity::Failure,
            format!(
                "YAML Data rollback failed for {}.",
                counted(failures as u64, "file", "files")
            ),
        ),
        (0, skipped, 0) if skipped > 0 => (
            UpdateDisplaySeverity::Info,
            "No previous YAML Data version available to roll back.".to_string(),
        ),
        _ => (
            UpdateDisplaySeverity::Info,
            "YAML Data rollback completed with no changes.".to_string(),
        ),
    };

    YamlRollbackDisplayContent {
        severity,
        headline,
        detail_lines,
        rolled_back,
        no_previous_version,
        failed,
    }
}

fn summarize_compatible_file(file: &YamlManifestFile) -> YamlCompatibleFileSummary {
    let summary = format!(
        "{} (schema {}, {})",
        file.name,
        file.schema_version,
        counted(file.size_bytes, "byte", "bytes")
    );
    YamlCompatibleFileSummary {
        name: file.name.clone(),
        schema_version: file.schema_version.clone(),
        size_bytes: file.size_bytes,
        summary,
    }
}

fn summarize_incompatible_file(rejected: &RejectedManifestFile) -> YamlIncompatibleFileSummary {
    let reason = non_empty_or(&rejected.reason, "incompatible with this CLASSIC build").to_string();
    let summary = format!("{} — {reason}", rejected.file.name);
    YamlIncompatibleFileSummary {
        name: rejected.file.name.clone(),
        schema_version: rejected.file.schema_version.clone(),
        reason,
        summary,
    }
}

fn counted(value: u64, singular: &'static str, plural: &'static str) -> String {
    let noun = if value == 1 { singular } else { plural };
    format!("{value} {noun}")
}

#[cfg(test)]
#[path = "display_tests.rs"]
mod tests;
