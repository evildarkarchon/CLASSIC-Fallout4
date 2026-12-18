//! First-party update channels bridge for CXX FFI (ADR-0018).
//!
//! Exposes the five consumer-driven `classic::update` entry points consumed by
//! `classic-cli` and `classic-gui`:
//!
//! - **App Update Notification** — [`ffi::check_app_updates`]
//! - **YAML Data Update Channel** — [`ffi::check_yaml_data_updates`],
//!   [`ffi::apply_yaml_data_updates`], [`ffi::rollback_yaml_data_updates`], and
//!   [`ffi::yaml_data_rollback_confirmation`]
//!
//! Every DTO projects frozen **Vocabulary Tokens** (`classic_vocabulary::Vocabulary::as_str`)
//! and core-owned **Display Content** verbatim without bridge-authored prose or
//! numeric tag discriminators. Async core operations execute on the single shared
//! Tokio runtime via [`crate::runtime_support::block_on`]; synchronous rollback
//! and confirmation calls execute directly without touching the runtime.

use crate::runtime_support::block_on;
use classic_update_core::{
    AppNotificationDisplayContent, AppUpdateCheck, AppUpdateOutcome, ApprovedYamlFile,
    UpdateDisplaySeverity, UpdateError, YamlApplyDisplayContent, YamlApplyOutcome,
    YamlCheckDisplayContent, YamlCheckOutcome, YamlDataApply, YamlDataCheck, YamlDataRollback,
    YamlDataUpdateApproval, YamlOperationConfirmation, YamlRollbackDisplayContent,
    YamlRollbackOutcome, apply_yaml_data_updates as core_apply_yaml_data_updates,
    check_app_updates as core_check_app_updates,
    check_yaml_data_updates as core_check_yaml_data_updates,
    rollback_yaml_data_updates as core_rollback_yaml_data_updates,
    yaml_rollback_confirmation as core_yaml_rollback_confirmation,
};
use classic_vocabulary::Vocabulary;
use std::path::Path;

// ---------------------------------------------------------------------------
// Projection helpers
// ---------------------------------------------------------------------------

fn empty_approval_dto() -> ffi::YamlDataUpdateApprovalDto {
    ffi::YamlDataUpdateApprovalDto {
        release_tag: String::new(),
        files: Vec::new(),
    }
}

fn empty_confirmation_dto() -> ffi::YamlOperationConfirmationDto {
    ffi::YamlOperationConfirmationDto {
        title: String::new(),
        summary: String::new(),
        detail_lines: Vec::new(),
    }
}

fn approval_to_dto(approval: &YamlDataUpdateApproval) -> ffi::YamlDataUpdateApprovalDto {
    ffi::YamlDataUpdateApprovalDto {
        release_tag: approval.release_tag().to_string(),
        files: approval
            .files()
            .iter()
            .map(|file| ffi::YamlApprovedFileDto {
                name: file.name.clone(),
                sha256: file.sha256.clone(),
            })
            .collect(),
    }
}

fn approval_from_dto(
    dto: &ffi::YamlDataUpdateApprovalDto,
) -> classic_update_core::Result<YamlDataUpdateApproval> {
    let files = dto
        .files
        .iter()
        .map(|file| ApprovedYamlFile {
            name: file.name.clone(),
            sha256: file.sha256.clone(),
        })
        .collect();
    YamlDataUpdateApproval::try_from_parts(dto.release_tag.clone(), files)
}

fn confirmation_to_dto(
    confirmation: YamlOperationConfirmation,
) -> ffi::YamlOperationConfirmationDto {
    ffi::YamlOperationConfirmationDto {
        title: confirmation.title.to_string(),
        summary: confirmation.summary,
        detail_lines: confirmation.detail_lines,
    }
}

fn project_app_update_check(
    outcome: AppUpdateOutcome,
    display: AppNotificationDisplayContent,
) -> ffi::AppUpdateCheckDto {
    let cta_url = if display.is_actionable {
        display.cta_url.unwrap_or_default()
    } else {
        String::new()
    };

    ffi::AppUpdateCheckDto {
        outcome: outcome.as_str().to_string(),
        severity: display.severity.as_str().to_string(),
        label: display.label.to_string(),
        headline: display.headline,
        detail_lines: display.detail_lines,
        cta_url,
        is_actionable: display.is_actionable,
    }
}

fn app_update_check_to_dto(check: AppUpdateCheck) -> ffi::AppUpdateCheckDto {
    project_app_update_check(check.outcome, check.display)
}

fn project_yaml_data_check(
    outcome: YamlCheckOutcome,
    display: YamlCheckDisplayContent,
    approval: Option<YamlDataUpdateApproval>,
) -> ffi::YamlDataCheckDto {
    let (can_apply, approval_dto, apply_confirmation) = match (display.can_apply, approval) {
        (true, Some(approval)) => {
            let confirmation = approval.confirmation();
            (
                true,
                approval_to_dto(&approval),
                confirmation_to_dto(confirmation),
            )
        }
        _ => (false, empty_approval_dto(), empty_confirmation_dto()),
    };

    ffi::YamlDataCheckDto {
        outcome: outcome.as_str().to_string(),
        severity: display.severity.as_str().to_string(),
        headline: display.headline,
        detail_lines: display.detail_lines,
        compatible_files: display
            .compatible_files
            .into_iter()
            .map(|file| file.summary)
            .collect(),
        incompatible_files: display
            .incompatible_files
            .into_iter()
            .map(|file| file.summary)
            .collect(),
        upgrade_notice: display.upgrade_notice.unwrap_or_default(),
        can_apply,
        approval: approval_dto,
        apply_confirmation,
    }
}

fn yaml_data_check_to_dto(check: YamlDataCheck) -> ffi::YamlDataCheckDto {
    project_yaml_data_check(check.outcome, check.display, check.approval)
}

fn project_yaml_data_apply(
    outcome: YamlApplyOutcome,
    display: YamlApplyDisplayContent,
) -> ffi::YamlDataApplyDto {
    ffi::YamlDataApplyDto {
        outcome: outcome.as_str().to_string(),
        severity: display.severity.as_str().to_string(),
        headline: display.headline,
        detail_lines: display.detail_lines,
        installed_lines: display.installed_lines,
        failed_lines: display.failed_lines,
        requires_recheck: display.requires_recheck,
    }
}

fn yaml_data_apply_to_dto(apply: YamlDataApply) -> ffi::YamlDataApplyDto {
    project_yaml_data_apply(apply.outcome, apply.display)
}

fn yaml_apply_malformed_approval_dto(error: &UpdateError) -> ffi::YamlDataApplyDto {
    ffi::YamlDataApplyDto {
        outcome: YamlApplyOutcome::Failed.as_str().to_string(),
        severity: UpdateDisplaySeverity::Failure.as_str().to_string(),
        headline: error.to_string(),
        detail_lines: Vec::new(),
        installed_lines: Vec::new(),
        failed_lines: Vec::new(),
        requires_recheck: false,
    }
}

fn project_yaml_data_rollback(
    outcome: YamlRollbackOutcome,
    display: YamlRollbackDisplayContent,
) -> ffi::YamlDataRollbackDto {
    ffi::YamlDataRollbackDto {
        outcome: outcome.as_str().to_string(),
        severity: display.severity.as_str().to_string(),
        headline: display.headline,
        detail_lines: display.detail_lines,
    }
}

fn yaml_data_rollback_to_dto(rollback: YamlDataRollback) -> ffi::YamlDataRollbackDto {
    project_yaml_data_rollback(rollback.outcome, rollback.display)
}

// ---------------------------------------------------------------------------
// CXX entry points
// ---------------------------------------------------------------------------

fn check_app_updates(installed_version: &str) -> ffi::AppUpdateCheckDto {
    let check = block_on(core_check_app_updates(installed_version));
    app_update_check_to_dto(check)
}

fn check_yaml_data_updates(installation_root: &str, enabled: bool) -> ffi::YamlDataCheckDto {
    let check = block_on(core_check_yaml_data_updates(
        Path::new(installation_root),
        enabled,
    ));
    yaml_data_check_to_dto(check)
}

fn apply_yaml_data_updates(
    installation_root: &str,
    enabled: bool,
    approval: &ffi::YamlDataUpdateApprovalDto,
) -> ffi::YamlDataApplyDto {
    let approval = match approval_from_dto(approval) {
        Ok(approval) => approval,
        Err(error) => return yaml_apply_malformed_approval_dto(&error),
    };
    let apply = block_on(core_apply_yaml_data_updates(
        Path::new(installation_root),
        enabled,
        &approval,
    ));
    yaml_data_apply_to_dto(apply)
}

fn rollback_yaml_data_updates() -> ffi::YamlDataRollbackDto {
    let rollback = core_rollback_yaml_data_updates();
    yaml_data_rollback_to_dto(rollback)
}

fn yaml_data_rollback_confirmation() -> ffi::YamlOperationConfirmationDto {
    confirmation_to_dto(core_yaml_rollback_confirmation())
}

// ---------------------------------------------------------------------------
// CXX bridge block
// ---------------------------------------------------------------------------

#[cxx::bridge(namespace = "classic::update")]
mod ffi {
    /// One approved YAML Data file `(name, sha256)` entry bound to a
    /// [`YamlDataUpdateApprovalDto`].
    struct YamlApprovedFileDto {
        /// Canonical YAML Data file name (e.g. `"CLASSIC Main.yaml"`).
        name: String,
        /// Hex-encoded SHA-256 digest of the approved file bytes.
        sha256: String,
    }

    /// Review-bound approval captured from [`check_yaml_data_updates`] and
    /// passed back verbatim to [`apply_yaml_data_updates`].
    ///
    /// Empty (`release_tag` empty, `files` empty) whenever `can_apply` is `false`.
    struct YamlDataUpdateApprovalDto {
        /// Reviewed manifest release tag (e.g. `"yaml-data-v2026.07.18"`).
        release_tag: String,
        /// Paired `(name, sha256)` entries approved for installation.
        files: Vec<YamlApprovedFileDto>,
    }

    /// Core-owned confirmation prompt Display Content for YAML Data Apply and
    /// Rollback prompts.
    struct YamlOperationConfirmationDto {
        /// Prompt heading.
        title: String,
        /// Primary confirmation question naming scope and counts.
        summary: String,
        /// Supporting detail lines (rollback retention, approved file names, etc.).
        detail_lines: Vec<String>,
    }

    /// Projected result of [`check_app_updates`].
    struct AppUpdateCheckDto {
        /// Frozen `AppUpdateOutcome` Vocabulary Token:
        /// `"up_to_date"`, `"update_available"`, `"deprecated_client"`,
        /// `"unknown"`, `"not_published"`, or `"failed"`.
        outcome: String,
        /// Frozen `UpdateDisplaySeverity` Vocabulary Token:
        /// `"info"`, `"notice"`, `"warning"`, `"failure"`, or `"success"`.
        severity: String,
        /// Core-owned Display Label for `outcome`.
        label: String,
        /// Single-line status summary ready for verbatim rendering.
        headline: String,
        /// Secondary detail/guidance lines ready for verbatim rendering.
        detail_lines: Vec<String>,
        /// Pre-validated `https://` call-to-action URL; empty when `!is_actionable`.
        cta_url: String,
        /// Whether this outcome invites the user to open `cta_url`.
        is_actionable: bool,
    }

    /// Projected result of [`check_yaml_data_updates`].
    struct YamlDataCheckDto {
        /// Frozen `YamlCheckOutcome` Vocabulary Token:
        /// `"disabled"`, `"up_to_date"`, `"update_available"`, `"unknown"`, or `"failed"`.
        outcome: String,
        /// Frozen `UpdateDisplaySeverity` Vocabulary Token:
        /// `"info"`, `"notice"`, `"warning"`, `"failure"`, or `"success"`.
        severity: String,
        /// Concise primary status line ready for verbatim rendering.
        headline: String,
        /// Secondary detail or guidance lines.
        detail_lines: Vec<String>,
        /// Single-line summaries for compatible install-eligible files.
        compatible_files: Vec<String>,
        /// Single-line summaries for incompatible or unknown files skipped by this build.
        incompatible_files: Vec<String>,
        /// Upgrade notice surfaced when incompatible files exist; empty otherwise.
        upgrade_notice: String,
        /// Whether compatible updates are ready to apply (`approval` and
        /// `apply_confirmation` are populated iff `true`).
        can_apply: bool,
        /// Review-bound approval ready for [`apply_yaml_data_updates`];
        /// empty when `!can_apply`.
        approval: YamlDataUpdateApprovalDto,
        /// Confirmation prompt copy for Apply; empty when `!can_apply`.
        apply_confirmation: YamlOperationConfirmationDto,
    }

    /// Projected result of [`apply_yaml_data_updates`].
    struct YamlDataApplyDto {
        /// Frozen `YamlApplyOutcome` Vocabulary Token:
        /// `"installed"`, `"partial_failure"`, `"failed"`, `"no_changes"`,
        /// `"disabled"`, or `"stale_approval"`.
        outcome: String,
        /// Frozen `UpdateDisplaySeverity` Vocabulary Token:
        /// `"info"`, `"notice"`, `"warning"`, `"failure"`, or `"success"`.
        severity: String,
        /// Concise outcome headline ready for verbatim rendering.
        headline: String,
        /// Secondary guidance or error detail lines.
        detail_lines: Vec<String>,
        /// Per-file display lines for installed files.
        installed_lines: Vec<String>,
        /// Per-file display lines for failed files.
        failed_lines: Vec<String>,
        /// Whether the caller must re-run check before retrying apply
        /// (for example, on `"stale_approval"`).
        requires_recheck: bool,
    }

    /// Projected result of [`rollback_yaml_data_updates`].
    struct YamlDataRollbackDto {
        /// Frozen `YamlRollbackOutcome` Vocabulary Token:
        /// `"rolled_back"`, `"partial_failure"`, `"no_previous_version"`, or `"failed"`.
        outcome: String,
        /// Frozen `UpdateDisplaySeverity` Vocabulary Token:
        /// `"info"`, `"notice"`, `"warning"`, `"failure"`, or `"success"`.
        severity: String,
        /// Concise outcome headline ready for verbatim rendering.
        headline: String,
        /// Ordered per-file summary lines (rolled back, no previous version, failed).
        detail_lines: Vec<String>,
    }

    extern "Rust" {
        /// Check the first-party payload-free **App Update Notification** channel
        /// for `installed_version`.
        fn check_app_updates(installed_version: &str) -> AppUpdateCheckDto;

        /// Check the first-party **YAML Data Update Channel** for an explicit
        /// `installation_root` and `enabled` flag.
        fn check_yaml_data_updates(installation_root: &str, enabled: bool) -> YamlDataCheckDto;

        /// Apply a user-reviewed [`YamlDataUpdateApprovalDto`] for an explicit
        /// `installation_root` and `enabled` flag.
        fn apply_yaml_data_updates(
            installation_root: &str,
            enabled: bool,
            approval: &YamlDataUpdateApprovalDto,
        ) -> YamlDataApplyDto;

        /// Synchronously roll back every first-party shippable YAML Data file to
        /// its retained `.prev` copy.
        fn rollback_yaml_data_updates() -> YamlDataRollbackDto;

        /// Produce core-owned confirmation prompt Display Content for rolling
        /// back updated YAML Data.
        fn yaml_data_rollback_confirmation() -> YamlOperationConfirmationDto;
    }
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
