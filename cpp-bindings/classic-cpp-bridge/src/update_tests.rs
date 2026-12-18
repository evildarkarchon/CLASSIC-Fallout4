use super::*;
use classic_update_core::{
    Classification, YamlCompatibleFileSummary, YamlIncompatibleFileSummary,
    YamlRollbackFailureSummary,
};
use serial_test::serial;
use std::ffi::{OsStr, OsString};

const SAMPLE_SHA256_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SAMPLE_SHA256_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct EnvVarGuard {
    key: &'static str,
    previous: Option<OsString>,
}

impl EnvVarGuard {
    fn set(key: &'static str, value: impl AsRef<OsStr>) -> Self {
        let previous = std::env::var_os(key);
        // SAFETY: tests that use this guard are serialized with #[serial] and the
        // synchronous rollback entry point reads these variables before drop.
        unsafe { std::env::set_var(key, value) };
        Self { key, previous }
    }
}

impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        // SAFETY: see EnvVarGuard::set; restores process environment before the
        // next serialized test runs.
        unsafe {
            match &self.previous {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }
}

fn valid_approval_dto() -> ffi::YamlDataUpdateApprovalDto {
    ffi::YamlDataUpdateApprovalDto {
        release_tag: "yaml-data-v2026.07.18".to_string(),
        files: vec![ffi::YamlApprovedFileDto {
            name: "CLASSIC Main.yaml".to_string(),
            sha256: SAMPLE_SHA256_A.to_string(),
        }],
    }
}

// ---------------------------------------------------------------------------
// App Update Notification projection & entry point
// ---------------------------------------------------------------------------

#[test]
fn project_app_update_check_preserves_display_content_and_tokens() {
    let display = AppNotificationDisplayContent {
        severity: UpdateDisplaySeverity::Notice,
        outcome: AppUpdateOutcome::UpdateAvailable,
        classification: Some(Classification::UpdateAvailable),
        label: AppUpdateOutcome::UpdateAvailable.display_label(),
        headline: "Update available: v9.3.0 — Summer release".to_string(),
        detail_lines: vec!["Includes crash-log improvements.".to_string()],
        cta_url: Some("https://github.com/evildarkarchon/CLASSIC-Fallout4/releases".to_string()),
        is_actionable: true,
    };

    let dto = project_app_update_check(AppUpdateOutcome::UpdateAvailable, display);
    assert_eq!(dto.outcome, "update_available");
    assert_eq!(dto.severity, "notice");
    assert_eq!(dto.label, "Update available");
    assert_eq!(dto.headline, "Update available: v9.3.0 — Summer release");
    assert_eq!(
        dto.detail_lines,
        vec!["Includes crash-log improvements.".to_string()]
    );
    assert_eq!(
        dto.cta_url,
        "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases"
    );
    assert!(dto.is_actionable);
}

#[test]
fn project_app_update_check_clears_cta_url_when_not_actionable() {
    let display = AppNotificationDisplayContent {
        severity: UpdateDisplaySeverity::Success,
        outcome: AppUpdateOutcome::UpToDate,
        classification: Some(Classification::UpToDate),
        label: AppUpdateOutcome::UpToDate.display_label(),
        headline: "You are up to date".to_string(),
        detail_lines: Vec::new(),
        cta_url: Some("https://should-not-leak.example".to_string()),
        is_actionable: false,
    };

    let dto = project_app_update_check(AppUpdateOutcome::UpToDate, display);
    assert_eq!(dto.outcome, "up_to_date");
    assert_eq!(dto.severity, "success");
    assert_eq!(dto.label, "Up to date");
    assert!(dto.cta_url.is_empty());
    assert!(!dto.is_actionable);
}

#[test]
fn project_app_update_check_maps_all_frozen_outcome_and_severity_tokens() {
    let cases = [
        (
            AppUpdateOutcome::UpToDate,
            UpdateDisplaySeverity::Success,
            "up_to_date",
            "success",
        ),
        (
            AppUpdateOutcome::UpdateAvailable,
            UpdateDisplaySeverity::Notice,
            "update_available",
            "notice",
        ),
        (
            AppUpdateOutcome::DeprecatedClient,
            UpdateDisplaySeverity::Warning,
            "deprecated_client",
            "warning",
        ),
        (
            AppUpdateOutcome::Unknown,
            UpdateDisplaySeverity::Warning,
            "unknown",
            "warning",
        ),
        (
            AppUpdateOutcome::NotPublished,
            UpdateDisplaySeverity::Info,
            "not_published",
            "info",
        ),
        (
            AppUpdateOutcome::Failed,
            UpdateDisplaySeverity::Failure,
            "failed",
            "failure",
        ),
    ];

    for (outcome, severity, expected_outcome, expected_severity) in cases {
        let dto = project_app_update_check(
            outcome,
            AppNotificationDisplayContent {
                severity,
                outcome,
                classification: outcome.classification(),
                label: outcome.display_label(),
                headline: format!("headline-{expected_outcome}"),
                detail_lines: Vec::new(),
                cta_url: None,
                is_actionable: false,
            },
        );
        assert_eq!(dto.outcome, expected_outcome);
        assert_eq!(dto.severity, expected_severity);
        assert_eq!(dto.label, outcome.display_label());
    }
}

#[test]
fn check_app_updates_rejects_invalid_semver_before_transport() {
    let dto = check_app_updates("not-a-semver");
    assert_eq!(dto.outcome, "failed");
    assert_eq!(dto.severity, "failure");
    assert_eq!(dto.label, AppUpdateOutcome::Failed.display_label());
    assert!(dto.headline.contains("not-a-semver"));
    assert!(dto.cta_url.is_empty());
    assert!(!dto.is_actionable);
}

// ---------------------------------------------------------------------------
// YAML Data Check projection & entry point
// ---------------------------------------------------------------------------

#[test]
fn project_yaml_data_check_bundles_approval_and_confirmation_when_can_apply() {
    let approval = YamlDataUpdateApproval::try_from_parts(
        "yaml-data-v2026.07.18".to_string(),
        vec![
            ApprovedYamlFile {
                name: "CLASSIC Main.yaml".to_string(),
                sha256: SAMPLE_SHA256_A.to_string(),
            },
            ApprovedYamlFile {
                name: "CLASSIC Fallout4.yaml".to_string(),
                sha256: SAMPLE_SHA256_B.to_string(),
            },
        ],
    )
    .expect("valid approval");
    let expected_confirmation = approval.confirmation();

    let display = YamlCheckDisplayContent {
        severity: UpdateDisplaySeverity::Notice,
        headline: "2 compatible YAML Data files available in release yaml-data-v2026.07.18."
            .to_string(),
        detail_lines: Vec::new(),
        release_tag: Some("yaml-data-v2026.07.18".to_string()),
        published_at: Some("2026-07-18T00:00:00Z".to_string()),
        compatible_files: vec![
            YamlCompatibleFileSummary {
                name: "CLASSIC Main.yaml".to_string(),
                schema_version: "2.2".to_string(),
                size_bytes: 1024,
                summary: "CLASSIC Main.yaml (schema 2.2, 1024 bytes)".to_string(),
            },
            YamlCompatibleFileSummary {
                name: "CLASSIC Fallout4.yaml".to_string(),
                schema_version: "2.2".to_string(),
                size_bytes: 2048,
                summary: "CLASSIC Fallout4.yaml (schema 2.2, 2048 bytes)".to_string(),
            },
        ],
        incompatible_files: vec![YamlIncompatibleFileSummary {
            name: "CLASSIC Future.yaml".to_string(),
            schema_version: "3.0".to_string(),
            reason: "incompatible MAJOR: file=3 client_accepted=2".to_string(),
            summary: "CLASSIC Future.yaml — incompatible MAJOR: file=3 client_accepted=2"
                .to_string(),
        }],
        upgrade_notice: Some(
            "Release yaml-data-v2026.07.18 also includes 1 incompatible file.".to_string(),
        ),
        can_apply: true,
    };

    let dto = project_yaml_data_check(YamlCheckOutcome::UpdateAvailable, display, Some(approval));
    assert_eq!(dto.outcome, "update_available");
    assert_eq!(dto.severity, "notice");
    assert_eq!(
        dto.headline,
        "2 compatible YAML Data files available in release yaml-data-v2026.07.18."
    );
    assert_eq!(
        dto.compatible_files,
        vec![
            "CLASSIC Main.yaml (schema 2.2, 1024 bytes)".to_string(),
            "CLASSIC Fallout4.yaml (schema 2.2, 2048 bytes)".to_string(),
        ]
    );
    assert_eq!(
        dto.incompatible_files,
        vec!["CLASSIC Future.yaml — incompatible MAJOR: file=3 client_accepted=2".to_string()]
    );
    assert_eq!(
        dto.upgrade_notice,
        "Release yaml-data-v2026.07.18 also includes 1 incompatible file."
    );
    assert!(dto.can_apply);
    assert_eq!(dto.approval.release_tag, "yaml-data-v2026.07.18");
    assert_eq!(dto.approval.files.len(), 2);
    assert_eq!(dto.approval.files[0].name, "CLASSIC Main.yaml");
    assert_eq!(dto.approval.files[0].sha256, SAMPLE_SHA256_A);
    assert_eq!(dto.approval.files[1].name, "CLASSIC Fallout4.yaml");
    assert_eq!(dto.approval.files[1].sha256, SAMPLE_SHA256_B);
    assert_eq!(dto.apply_confirmation.title, expected_confirmation.title);
    assert_eq!(
        dto.apply_confirmation.summary,
        expected_confirmation.summary
    );
    assert_eq!(
        dto.apply_confirmation.detail_lines,
        expected_confirmation.detail_lines
    );
}

#[test]
fn project_yaml_data_check_leaves_approval_and_confirmation_empty_when_cannot_apply() {
    let display = YamlCheckDisplayContent {
        severity: UpdateDisplaySeverity::Warning,
        headline: "Installed YAML Data is current for this CLASSIC build, but release yaml-data-v2026.07.18 advertises 1 incompatible file.".to_string(),
        detail_lines: Vec::new(),
        release_tag: Some("yaml-data-v2026.07.18".to_string()),
        published_at: Some("2026-07-18T00:00:00Z".to_string()),
        compatible_files: Vec::new(),
        incompatible_files: vec![YamlIncompatibleFileSummary {
            name: "CLASSIC Future.yaml".to_string(),
            schema_version: "3.0".to_string(),
            reason: "incompatible MAJOR".to_string(),
            summary: "CLASSIC Future.yaml — incompatible MAJOR".to_string(),
        }],
        upgrade_notice: Some("Upgrade CLASSIC to consume the newer YAML Data.".to_string()),
        can_apply: false,
    };

    let dto = project_yaml_data_check(YamlCheckOutcome::UpToDate, display, None);
    assert_eq!(dto.outcome, "up_to_date");
    assert_eq!(dto.severity, "warning");
    assert!(!dto.can_apply);
    assert!(dto.approval.release_tag.is_empty());
    assert!(dto.approval.files.is_empty());
    assert!(dto.apply_confirmation.title.is_empty());
    assert!(dto.apply_confirmation.summary.is_empty());
    assert!(dto.apply_confirmation.detail_lines.is_empty());
    assert_eq!(
        dto.upgrade_notice,
        "Upgrade CLASSIC to consume the newer YAML Data."
    );
}

#[test]
fn check_yaml_data_updates_disabled_short_circuits_without_io() {
    let dto = check_yaml_data_updates("", false);
    assert_eq!(dto.outcome, "disabled");
    assert_eq!(dto.severity, "notice");
    assert!(!dto.headline.is_empty());
    assert!(!dto.detail_lines.is_empty());
    assert!(!dto.can_apply);
    assert!(dto.compatible_files.is_empty());
    assert!(dto.incompatible_files.is_empty());
    assert!(dto.upgrade_notice.is_empty());
    assert!(dto.approval.release_tag.is_empty());
    assert!(dto.approval.files.is_empty());
    assert!(dto.apply_confirmation.title.is_empty());
}

#[test]
fn check_yaml_data_updates_rejects_empty_installation_root_before_io() {
    let dto = check_yaml_data_updates("", true);
    assert_eq!(dto.outcome, "failed");
    assert_eq!(dto.severity, "failure");
    assert!(dto.headline.contains("installation_root"));
    assert!(!dto.can_apply);
}

// ---------------------------------------------------------------------------
// YAML Data Apply projection, approval reconstitution & entry point
// ---------------------------------------------------------------------------

#[test]
fn project_yaml_data_apply_maps_stale_approval_and_requires_recheck() {
    let display = YamlApplyDisplayContent {
        severity: UpdateDisplaySeverity::Warning,
        headline: "Approved YAML Data release yaml-data-v1 is stale; live release is yaml-data-v2."
            .to_string(),
        detail_lines: vec![
            "Run \"Check for Data Updates\" again to review the latest release before applying."
                .to_string(),
        ],
        installed_lines: Vec::new(),
        failed_lines: Vec::new(),
        installed_count: 0,
        failed_count: 0,
        requires_recheck: true,
    };

    let dto = project_yaml_data_apply(YamlApplyOutcome::StaleApproval, display);
    assert_eq!(dto.outcome, "stale_approval");
    assert_eq!(dto.severity, "warning");
    assert!(dto.headline.contains("yaml-data-v1"));
    assert_eq!(dto.detail_lines.len(), 1);
    assert!(dto.installed_lines.is_empty());
    assert!(dto.failed_lines.is_empty());
    assert!(dto.requires_recheck);
}

#[test]
fn project_yaml_data_apply_preserves_installed_and_failed_lines() {
    let display = YamlApplyDisplayContent {
        severity: UpdateDisplaySeverity::Warning,
        headline: "Installed 1 YAML Data file; 1 failed.".to_string(),
        detail_lines: Vec::new(),
        installed_lines: vec!["CLASSIC Main.yaml (schema 2.2, previous copy retained)".to_string()],
        failed_lines: vec!["CLASSIC Fallout4.yaml: SHA-256 mismatch".to_string()],
        installed_count: 1,
        failed_count: 1,
        requires_recheck: false,
    };

    let dto = project_yaml_data_apply(YamlApplyOutcome::PartialFailure, display);
    assert_eq!(dto.outcome, "partial_failure");
    assert_eq!(dto.severity, "warning");
    assert_eq!(dto.headline, "Installed 1 YAML Data file; 1 failed.");
    assert_eq!(
        dto.installed_lines,
        vec!["CLASSIC Main.yaml (schema 2.2, previous copy retained)".to_string()]
    );
    assert_eq!(
        dto.failed_lines,
        vec!["CLASSIC Fallout4.yaml: SHA-256 mismatch".to_string()]
    );
    assert!(!dto.requires_recheck);
}

#[test]
fn apply_yaml_data_updates_short_circuits_when_disabled() {
    let approval = valid_approval_dto();
    let dto = apply_yaml_data_updates("C:/CLASSIC", false, &approval);

    assert_eq!(dto.outcome, "disabled");
    assert_eq!(dto.severity, "notice");
    assert!(!dto.headline.is_empty());
    assert!(!dto.detail_lines.is_empty());
    assert!(dto.installed_lines.is_empty());
    assert!(dto.failed_lines.is_empty());
    assert!(!dto.requires_recheck);
}

#[test]
fn apply_yaml_data_updates_rejects_empty_installation_root_before_io() {
    let approval = valid_approval_dto();
    let dto = apply_yaml_data_updates("", true, &approval);

    assert_eq!(dto.outcome, "failed");
    assert_eq!(dto.severity, "failure");
    assert!(dto.headline.contains("installation_root"));
    assert!(dto.installed_lines.is_empty());
    assert!(dto.failed_lines.is_empty());
    assert!(!dto.requires_recheck);
}

#[test]
fn apply_yaml_data_updates_projects_malformed_approval_without_bridge_prefixes() {
    let malformed_cases = [
        ffi::YamlDataUpdateApprovalDto {
            release_tag: "   ".to_string(),
            files: vec![ffi::YamlApprovedFileDto {
                name: "CLASSIC Main.yaml".to_string(),
                sha256: SAMPLE_SHA256_A.to_string(),
            }],
        },
        ffi::YamlDataUpdateApprovalDto {
            release_tag: "yaml-data-v2026.07.18".to_string(),
            files: vec![ffi::YamlApprovedFileDto {
                name: "../CLASSIC Main.yaml".to_string(),
                sha256: SAMPLE_SHA256_A.to_string(),
            }],
        },
        ffi::YamlDataUpdateApprovalDto {
            release_tag: "yaml-data-v2026.07.18".to_string(),
            files: vec![ffi::YamlApprovedFileDto {
                name: "CLASSIC Ignore.yaml".to_string(),
                sha256: SAMPLE_SHA256_A.to_string(),
            }],
        },
        ffi::YamlDataUpdateApprovalDto {
            release_tag: "yaml-data-v2026.07.18".to_string(),
            files: vec![ffi::YamlApprovedFileDto {
                name: "CLASSIC Main.yaml".to_string(),
                sha256: "not-64-hex".to_string(),
            }],
        },
        ffi::YamlDataUpdateApprovalDto {
            release_tag: "yaml-data-v2026.07.18".to_string(),
            files: vec![
                ffi::YamlApprovedFileDto {
                    name: "CLASSIC Main.yaml".to_string(),
                    sha256: SAMPLE_SHA256_A.to_string(),
                },
                ffi::YamlApprovedFileDto {
                    name: "classic main.yaml".to_string(),
                    sha256: SAMPLE_SHA256_B.to_string(),
                },
            ],
        },
    ];

    for malformed in &malformed_cases {
        let expected_error = approval_from_dto(malformed)
            .expect_err("case must be rejected by core")
            .to_string();
        let dto = apply_yaml_data_updates("C:/CLASSIC", true, malformed);

        assert_eq!(dto.outcome, "failed");
        assert_eq!(dto.severity, "failure");
        assert_eq!(dto.headline, expected_error);
        assert!(dto.detail_lines.is_empty());
        assert!(dto.installed_lines.is_empty());
        assert!(dto.failed_lines.is_empty());
        assert!(!dto.requires_recheck);
    }
}

// ---------------------------------------------------------------------------
// YAML Data Rollback & confirmation
// ---------------------------------------------------------------------------

#[test]
fn project_yaml_data_rollback_preserves_tokens_and_detail_lines() {
    let display = YamlRollbackDisplayContent {
        severity: UpdateDisplaySeverity::Warning,
        headline: "Rolled back 1 YAML Data file; 1 failed.".to_string(),
        detail_lines: vec![
            "Rolled back CLASSIC Main.yaml.".to_string(),
            "Failed to roll back CLASSIC Fallout4.yaml: permission denied".to_string(),
        ],
        rolled_back: vec!["CLASSIC Main.yaml".to_string()],
        no_previous_version: Vec::new(),
        failed: vec![YamlRollbackFailureSummary {
            file_name: "CLASSIC Fallout4.yaml".to_string(),
            reason: "permission denied".to_string(),
        }],
    };

    let dto = project_yaml_data_rollback(YamlRollbackOutcome::PartialFailure, display);
    assert_eq!(dto.outcome, "partial_failure");
    assert_eq!(dto.severity, "warning");
    assert_eq!(dto.headline, "Rolled back 1 YAML Data file; 1 failed.");
    assert_eq!(
        dto.detail_lines,
        vec![
            "Rolled back CLASSIC Main.yaml.".to_string(),
            "Failed to roll back CLASSIC Fallout4.yaml: permission denied".to_string(),
        ]
    );
}

#[test]
#[serial]
fn rollback_yaml_data_updates_reports_first_party_targets_synchronously() {
    let cache_root = tempfile::TempDir::new().unwrap();
    let _local_app_data = EnvVarGuard::set("LOCALAPPDATA", cache_root.path());
    let _app_data = EnvVarGuard::set("APPDATA", cache_root.path());
    let _xdg_cache_home = EnvVarGuard::set("XDG_CACHE_HOME", cache_root.path());
    let _home = EnvVarGuard::set("HOME", cache_root.path());

    let dto = rollback_yaml_data_updates();
    assert_eq!(dto.outcome, "no_previous_version");
    assert_eq!(dto.severity, "info");
    assert!(!dto.headline.is_empty());
    assert!(
        dto.detail_lines
            .iter()
            .any(|line| line.contains("CLASSIC Main.yaml")),
        "rollback detail_lines must mention CLASSIC Main.yaml, got {:?}",
        dto.detail_lines
    );
    assert!(
        dto.detail_lines
            .iter()
            .any(|line| line.contains("CLASSIC Fallout4.yaml")),
        "rollback detail_lines must mention CLASSIC Fallout4.yaml, got {:?}",
        dto.detail_lines
    );
}

#[test]
fn yaml_data_rollback_confirmation_projects_core_copy_verbatim() {
    let core = core_yaml_rollback_confirmation();
    let dto = yaml_data_rollback_confirmation();

    assert_eq!(dto.title, core.title);
    assert_eq!(dto.summary, core.summary);
    assert_eq!(dto.detail_lines, core.detail_lines);
}
