use super::*;
use crate::channel::AppUpdateOutcome;
use crate::notification::{AppNotificationDisplay, DEFAULT_RELEASES_URL, NotificationStatus};
use crate::yaml_update::{
    ApprovedYamlFile, FileInstallOutcome, RejectedManifestFile, RollbackOutcome,
    YamlDataUpdateApproval, YamlManifest, YamlManifestFile, YamlUpdateReport, YamlUpdateStatus,
};
use crate::{Classification, UpdateError};

fn sample_notification(classification: Classification) -> NotificationStatus {
    NotificationStatus {
        classification,
        latest_version: "9.2.0".to_string(),
        published_at: "2026-05-01T12:00:00Z".to_string(),
        min_supported_version: None,
        display: None,
        parse_error: None,
    }
}

#[test]
fn app_notification_up_to_date_is_success_and_non_actionable() {
    let status = sample_notification(Classification::UpToDate);
    let content = describe_app_notification(&status);

    assert_eq!(content.severity, UpdateDisplaySeverity::Success);
    assert_eq!(content.outcome, AppUpdateOutcome::UpToDate);
    assert_eq!(content.classification, Some(Classification::UpToDate));
    assert_eq!(content.label, Classification::UpToDate.display_label());
    assert_eq!(content.headline, "You are up to date");
    assert!(content.detail_lines.is_empty());
    assert_eq!(content.cta_url, None);
    assert!(!content.is_actionable);
}

#[test]
fn app_notification_update_available_includes_title_body_and_validated_cta() {
    let mut status = sample_notification(Classification::UpdateAvailable);
    status.display = Some(AppNotificationDisplay {
        title: "  Security hotfix  ".to_string(),
        body: "  Fixes crash parser regression.  ".to_string(),
        cta_url: Some("https://example.invalid/releases/v9.2.0".to_string()),
    });

    let content = describe_app_notification(&status);

    assert_eq!(content.severity, UpdateDisplaySeverity::Notice);
    assert_eq!(content.outcome, AppUpdateOutcome::UpdateAvailable);
    assert_eq!(
        content.classification,
        Some(Classification::UpdateAvailable)
    );
    assert_eq!(
        content.label,
        Classification::UpdateAvailable.display_label()
    );
    assert_eq!(
        content.headline,
        "Update available: v9.2.0 — Security hotfix"
    );
    assert_eq!(content.detail_lines, vec!["Fixes crash parser regression."]);
    assert_eq!(
        content.cta_url.as_deref(),
        Some("https://example.invalid/releases/v9.2.0")
    );
    assert!(content.is_actionable);
}

#[test]
fn app_notification_update_available_falls_back_cta_and_handles_v_prefix() {
    let mut status = sample_notification(Classification::UpdateAvailable);
    status.latest_version = "v9.2.0".to_string();
    status.display = Some(AppNotificationDisplay {
        title: "   ".to_string(),
        body: String::new(),
        cta_url: Some("http://insecure.invalid/download".to_string()),
    });

    let content = describe_app_notification(&status);

    assert_eq!(content.headline, "Update available: v9.2.0");
    assert!(content.detail_lines.is_empty());
    assert_eq!(content.cta_url.as_deref(), Some(DEFAULT_RELEASES_URL));
    assert!(content.is_actionable);
}

#[test]
fn app_notification_deprecated_client_is_warning_with_upgrade_guidance_and_cta() {
    let mut status = sample_notification(Classification::DeprecatedClient);
    status.min_supported_version = Some("9.0.0".to_string());
    status.display = Some(AppNotificationDisplay {
        title: "Legacy builds retired".to_string(),
        body: "Please upgrade to keep YAML compatibility.".to_string(),
        cta_url: None,
    });

    let content = describe_app_notification(&status);

    assert_eq!(content.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(content.outcome, AppUpdateOutcome::DeprecatedClient);
    assert_eq!(
        content.classification,
        Some(Classification::DeprecatedClient)
    );
    assert_eq!(
        content.label,
        Classification::DeprecatedClient.display_label()
    );
    assert_eq!(
        content.headline,
        "Client deprecated (min v9.0.0); upgrade to v9.2.0"
    );
    assert_eq!(
        content.detail_lines,
        vec![
            "This CLASSIC build is below the minimum supported version (v9.0.0). Upgrade to v9.2.0 to continue receiving support.",
            "Legacy builds retired",
            "Please upgrade to keep YAML compatibility.",
        ]
    );
    assert_eq!(content.cta_url.as_deref(), Some(DEFAULT_RELEASES_URL));
    assert!(content.is_actionable);
}

#[test]
fn app_notification_deprecated_client_without_min_version_avoids_vunknown() {
    let status = sample_notification(Classification::DeprecatedClient);
    let content = describe_app_notification(&status);

    assert_eq!(content.headline, "Client deprecated; upgrade to v9.2.0");
    assert_eq!(
        content.detail_lines,
        vec![
            "This CLASSIC build is no longer supported. Upgrade to v9.2.0 to continue receiving support."
        ]
    );
    assert_eq!(content.cta_url.as_deref(), Some(DEFAULT_RELEASES_URL));
    assert!(content.is_actionable);
}

#[test]
fn app_notification_unknown_surfaces_parse_error_when_present() {
    let mut status = sample_notification(Classification::Unknown);
    status.parse_error = Some("invalid semver".to_string());

    let content = describe_app_notification(&status);

    assert_eq!(content.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(content.outcome, AppUpdateOutcome::Unknown);
    assert_eq!(content.classification, Some(Classification::Unknown));
    assert_eq!(content.label, Classification::Unknown.display_label());
    assert_eq!(
        content.headline,
        "Update check returned unknown status: invalid semver"
    );
    assert_eq!(content.cta_url, None);
    assert!(!content.is_actionable);

    status.parse_error = None;
    assert_eq!(
        describe_app_notification(&status).headline,
        "Update check returned unknown status"
    );
}

#[test]
fn app_notification_not_published_is_benign_info() {
    let status = NotificationStatus {
        classification: Classification::NotPublished,
        latest_version: String::new(),
        published_at: String::new(),
        min_supported_version: None,
        display: None,
        parse_error: None,
    };

    let content = describe_app_notification(&status);

    assert_eq!(content.severity, UpdateDisplaySeverity::Info);
    assert_eq!(content.outcome, AppUpdateOutcome::NotPublished);
    assert_eq!(content.classification, Some(Classification::NotPublished));
    assert_eq!(content.label, Classification::NotPublished.display_label());
    assert_eq!(content.headline, "No update information available");
    assert!(content.detail_lines.is_empty());
    assert_eq!(content.cta_url, None);
    assert!(!content.is_actionable);
}

#[test]
fn app_notification_error_formats_typed_error_and_blank_message() {
    let err = UpdateError::Timeout;
    let typed = describe_app_notification_error(&err);
    assert_eq!(typed.severity, UpdateDisplaySeverity::Failure);
    assert_eq!(typed.outcome, AppUpdateOutcome::Failed);
    assert_eq!(typed.classification, None);
    assert_eq!(typed.label, "Update check failed");
    assert_eq!(typed.headline, "Update check failed: Network timeout");
    assert_eq!(typed.cta_url, None);
    assert!(!typed.is_actionable);

    let blank = describe_app_notification_error_message("   ");
    assert_eq!(blank.headline, "Update check failed: unknown error");
}

fn sample_yaml_file(name: &str, schema_version: &str, size_bytes: u64) -> YamlManifestFile {
    YamlManifestFile {
        name: name.to_string(),
        schema_version: schema_version.to_string(),
        sha256: "a".repeat(64),
        size_bytes,
        min_client_schema: None,
        max_client_schema: None,
        download_url: format!(
            "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.05.01/{name}"
        ),
    }
}

fn sample_yaml_manifest(files: Vec<YamlManifestFile>) -> YamlManifest {
    YamlManifest {
        manifest_version: 1,
        release_tag: "yaml-data-v2026.05.01".to_string(),
        published_at: "2026-05-01T12:00:00Z".to_string(),
        files,
        signatures: Vec::new(),
    }
}

#[test]
fn yaml_check_disabled_guides_user_to_user_settings() {
    let content = describe_yaml_update_status(&YamlUpdateStatus::Disabled);

    assert_eq!(content.severity, UpdateDisplaySeverity::Notice);
    assert_eq!(
        content.headline,
        "YAML Data update check is disabled in User Settings."
    );
    assert_eq!(
        content.detail_lines,
        vec![
            "Enable \"Check for Updates on Startup\" in User Settings to check for YAML Data updates."
        ]
    );
    assert_eq!(content.release_tag, None);
    assert!(content.compatible_files.is_empty());
    assert!(content.incompatible_files.is_empty());
    assert_eq!(content.upgrade_notice, None);
    assert!(!content.can_apply);
}

#[test]
fn yaml_check_update_available_summarizes_compatible_and_incompatible_files() {
    let main_file = sample_yaml_file("CLASSIC Main.yaml", "2.2", 1);
    let future_file = sample_yaml_file("CLASSIC Fallout4.yaml", "3.0", 4096);
    let status = YamlUpdateStatus::UpdateAvailable {
        manifest: sample_yaml_manifest(vec![main_file.clone(), future_file.clone()]),
        compatible_files: vec![main_file],
        incompatible_files: vec![RejectedManifestFile {
            file: future_file,
            reason: "incompatible MAJOR: file=3 client_accepted=2".to_string(),
        }],
    };

    let content = describe_yaml_update_status(&status);

    assert_eq!(content.severity, UpdateDisplaySeverity::Notice);
    assert_eq!(
        content.headline,
        "1 compatible YAML Data file available in release yaml-data-v2026.05.01."
    );
    assert_eq!(
        content.release_tag.as_deref(),
        Some("yaml-data-v2026.05.01")
    );
    assert_eq!(
        content.published_at.as_deref(),
        Some("2026-05-01T12:00:00Z")
    );
    assert_eq!(content.compatible_files.len(), 1);
    assert_eq!(
        content.compatible_files[0].summary,
        "CLASSIC Main.yaml (schema 2.2, 1 byte)"
    );
    assert_eq!(content.incompatible_files.len(), 1);
    assert_eq!(
        content.incompatible_files[0].summary,
        "CLASSIC Fallout4.yaml — incompatible MAJOR: file=3 client_accepted=2"
    );
    assert_eq!(
        content.upgrade_notice.as_deref(),
        Some(
            "Release yaml-data-v2026.05.01 also includes 1 incompatible file that this CLASSIC build cannot install. Upgrade CLASSIC to consume the newer YAML Data."
        )
    );
    assert!(content.can_apply);
}

#[test]
fn yaml_check_up_to_date_distinguishes_clean_vs_incompatible_upgrade_notice() {
    let clean = YamlUpdateStatus::UpToDate {
        manifest: sample_yaml_manifest(vec![sample_yaml_file("CLASSIC Main.yaml", "2.2", 120)]),
        incompatible_files: Vec::new(),
    };
    let clean_content = describe_yaml_update_status(&clean);
    assert_eq!(clean_content.severity, UpdateDisplaySeverity::Success);
    assert_eq!(
        clean_content.headline,
        "Installed YAML Data is up to date (release yaml-data-v2026.05.01)."
    );
    assert_eq!(clean_content.upgrade_notice, None);
    assert!(!clean_content.can_apply);

    let future_a = sample_yaml_file("CLASSIC Main.yaml", "3.0", 200);
    let future_b = sample_yaml_file("CLASSIC Fallout4.yaml", "3.0", 300);
    let blocked = YamlUpdateStatus::UpToDate {
        manifest: sample_yaml_manifest(vec![future_a.clone(), future_b.clone()]),
        incompatible_files: vec![
            RejectedManifestFile {
                file: future_a,
                reason: "incompatible MAJOR: file=3 client_accepted=2".to_string(),
            },
            RejectedManifestFile {
                file: future_b,
                reason: "incompatible MAJOR: file=3 client_accepted=2".to_string(),
            },
        ],
    };
    let blocked_content = describe_yaml_update_status(&blocked);
    assert_eq!(blocked_content.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(
        blocked_content.headline,
        "Installed YAML Data is current for this CLASSIC build, but release yaml-data-v2026.05.01 advertises 2 incompatible files."
    );
    assert_eq!(
        blocked_content.upgrade_notice.as_deref(),
        Some("Upgrade CLASSIC to consume the newer YAML Data.")
    );
    assert_eq!(blocked_content.incompatible_files.len(), 2);
    assert!(!blocked_content.can_apply);
}

#[test]
fn yaml_check_unknown_and_error_produce_structured_diagnostics() {
    let unknown = describe_yaml_update_status(&YamlUpdateStatus::Unknown {
        reason: "manifest_version 2 not supported".to_string(),
    });
    assert_eq!(unknown.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(
        unknown.headline,
        "YAML Data update status is unknown: manifest_version 2 not supported"
    );
    assert!(!unknown.can_apply);

    let blank_unknown = describe_yaml_update_status(&YamlUpdateStatus::Unknown {
        reason: "  ".to_string(),
    });
    assert_eq!(
        blank_unknown.headline,
        "YAML Data update status is unknown."
    );

    let err = describe_yaml_update_check_error(&UpdateError::Timeout);
    assert_eq!(err.severity, UpdateDisplaySeverity::Failure);
    assert_eq!(
        err.headline,
        "YAML Data update check failed: Network timeout"
    );
    assert!(!err.can_apply);

    let blank_err = describe_yaml_update_check_error_message("");
    assert_eq!(
        blank_err.headline,
        "YAML Data update check failed: unknown error"
    );
}

#[test]
fn yaml_confirmation_copy_names_release_count_and_rollback_retention() {
    let approved = YamlDataUpdateApproval::try_from_parts(
        "yaml-data-v2026.05.01".to_string(),
        vec![
            ApprovedYamlFile {
                name: "CLASSIC Main.yaml".to_string(),
                sha256: "a".repeat(64),
            },
            ApprovedYamlFile {
                name: "CLASSIC Fallout4.yaml".to_string(),
                sha256: "b".repeat(64),
            },
        ],
    )
    .expect("approval should build");
    let apply_confirm = approved.confirmation();
    assert_eq!(apply_confirm.title, "Apply YAML Data Updates");
    assert_eq!(
        apply_confirm.summary,
        "Download and install 2 approved YAML Data files from release yaml-data-v2026.05.01?"
    );
    assert_eq!(
        apply_confirm.detail_lines,
        vec![
            "Previously installed copies are retained for one-step rollback.",
            "CLASSIC Main.yaml",
            "CLASSIC Fallout4.yaml",
        ]
    );

    let rollback_confirm = describe_yaml_rollback_confirmation();
    assert_eq!(rollback_confirm.title, "Rollback YAML Data Update");
    assert_eq!(
        rollback_confirm.summary,
        "Restore the previously installed copy of each updated YAML Data file?"
    );
    assert_eq!(
        rollback_confirm.detail_lines,
        vec!["Each rolled-back file swaps out its current cached copy for the previous version."]
    );
}

#[test]
fn yaml_apply_report_covers_success_partial_failure_and_noop() {
    let ok_report = YamlUpdateReport {
        installed: vec![FileInstallOutcome::Installed {
            name: "CLASSIC Main.yaml".to_string(),
            schema_version: "2.2".to_string(),
            created_prev: true,
        }],
        failed: Vec::new(),
    };
    let ok = describe_yaml_apply_report(&ok_report);
    assert_eq!(ok.severity, UpdateDisplaySeverity::Success);
    assert_eq!(
        ok.headline,
        "Installed 1 YAML Data file. Previous copies are retained for rollback."
    );
    assert_eq!(
        ok.installed_lines,
        vec!["CLASSIC Main.yaml (schema 2.2, previous copy retained)"]
    );
    assert!(ok.failed_lines.is_empty());
    assert_eq!(ok.installed_count, 1);
    assert_eq!(ok.failed_count, 0);
    assert!(!ok.requires_recheck);

    let partial_report = YamlUpdateReport {
        installed: vec![FileInstallOutcome::Installed {
            name: "CLASSIC Main.yaml".to_string(),
            schema_version: "2.2".to_string(),
            created_prev: false,
        }],
        failed: vec![FileInstallOutcome::Failed {
            name: "CLASSIC Fallout4.yaml".to_string(),
            reason: "sha256 mismatch".to_string(),
        }],
    };
    let partial = describe_yaml_apply_report(&partial_report);
    assert_eq!(partial.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(partial.headline, "Installed 1 YAML Data file; 1 failed.");
    assert_eq!(
        partial.installed_lines,
        vec!["CLASSIC Main.yaml (schema 2.2)"]
    );
    assert_eq!(
        partial.failed_lines,
        vec!["CLASSIC Fallout4.yaml: sha256 mismatch"]
    );

    let all_failed = describe_yaml_apply_report(&YamlUpdateReport {
        installed: Vec::new(),
        failed: vec![FileInstallOutcome::Failed {
            name: "CLASSIC Main.yaml".to_string(),
            reason: "download failed".to_string(),
        }],
    });
    assert_eq!(all_failed.severity, UpdateDisplaySeverity::Failure);
    assert_eq!(
        all_failed.headline,
        "No YAML Data files were installed (1 failed)."
    );

    let empty = describe_yaml_apply_report(&YamlUpdateReport::default());
    assert_eq!(empty.severity, UpdateDisplaySeverity::Info);
    assert_eq!(
        empty.headline,
        "No compatible YAML Data updates were installed."
    );
}

#[test]
fn yaml_apply_error_distinguishes_disabled_stale_and_transport_errors() {
    let disabled = describe_yaml_apply_error(&UpdateError::UpdateCheckDisabled);
    assert_eq!(disabled.severity, UpdateDisplaySeverity::Notice);
    assert_eq!(
        disabled.headline,
        "YAML Data update apply refused: Update Check is disabled in User Settings."
    );
    assert!(!disabled.requires_recheck);

    let stale = describe_yaml_apply_error(&UpdateError::DecisionStale {
        approved: "yaml-data-v2026.05.01".to_string(),
        manifest: "yaml-data-v2026.05.02".to_string(),
    });
    assert_eq!(stale.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(
        stale.headline,
        "Approved YAML Data release yaml-data-v2026.05.01 is stale; live release is yaml-data-v2026.05.02."
    );
    assert!(stale.requires_recheck);

    let digest_stale = describe_yaml_apply_error(&UpdateError::DecisionDigestStale {
        release_tag: "yaml-data-v2026.05.01".to_string(),
        file: "CLASSIC Main.yaml".to_string(),
        approved_sha256: "a".repeat(64),
        manifest_sha256: "b".repeat(64),
    });
    assert_eq!(digest_stale.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(
        digest_stale.headline,
        "Approved file CLASSIC Main.yaml in release yaml-data-v2026.05.01 changed since review."
    );
    assert!(digest_stale.requires_recheck);

    let generic = describe_yaml_apply_error(&UpdateError::Timeout);
    assert_eq!(generic.severity, UpdateDisplaySeverity::Failure);
    assert_eq!(
        generic.headline,
        "YAML Data update apply failed: Network timeout"
    );
    assert!(!generic.requires_recheck);
}

#[test]
fn yaml_rollback_outcomes_summarize_per_file_restored_missing_and_failed() {
    let mixed = describe_yaml_rollback_outcomes(&[
        (
            "CLASSIC Main.yaml".to_string(),
            Ok(RollbackOutcome::RolledBack {
                file_name: "CLASSIC Main.yaml".to_string(),
            }),
        ),
        (
            "CLASSIC Fallout4.yaml".to_string(),
            Ok(RollbackOutcome::NoPreviousVersion {
                file_name: "CLASSIC Fallout4.yaml".to_string(),
            }),
        ),
    ]);
    assert_eq!(mixed.severity, UpdateDisplaySeverity::Success);
    assert_eq!(
        mixed.headline,
        "Rolled back 1 YAML Data file; 1 had no previous version."
    );
    assert_eq!(mixed.rolled_back, vec!["CLASSIC Main.yaml"]);
    assert_eq!(mixed.no_previous_version, vec!["CLASSIC Fallout4.yaml"]);
    assert!(mixed.failed.is_empty());
    assert_eq!(
        mixed.detail_lines,
        vec![
            "Rolled back CLASSIC Main.yaml.",
            "No previous version for CLASSIC Fallout4.yaml.",
        ]
    );

    let partial_fail = describe_yaml_rollback_outcomes(&[
        (
            "CLASSIC Main.yaml".to_string(),
            Ok(RollbackOutcome::RolledBack {
                file_name: "CLASSIC Main.yaml".to_string(),
            }),
        ),
        (
            "CLASSIC Fallout4.yaml".to_string(),
            Err(UpdateError::Generic("permission denied".to_string())),
        ),
    ]);
    assert_eq!(partial_fail.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(
        partial_fail.headline,
        "Rolled back 1 YAML Data file; 1 failed."
    );
    assert_eq!(partial_fail.failed.len(), 1);
    assert_eq!(partial_fail.failed[0].file_name, "CLASSIC Fallout4.yaml");
    assert_eq!(
        partial_fail.detail_lines[1],
        "Failed to roll back CLASSIC Fallout4.yaml: Update error: permission denied"
    );

    let all_no_prev = describe_yaml_rollback_outcomes(&[(
        "CLASSIC Main.yaml".to_string(),
        Ok(RollbackOutcome::NoPreviousVersion {
            file_name: "CLASSIC Main.yaml".to_string(),
        }),
    )]);
    assert_eq!(all_no_prev.severity, UpdateDisplaySeverity::Info);
    assert_eq!(
        all_no_prev.headline,
        "No previous YAML Data version available to roll back."
    );

    let empty = describe_yaml_rollback_outcomes(&[]);
    assert_eq!(empty.severity, UpdateDisplaySeverity::Info);
    assert_eq!(
        empty.headline,
        "YAML Data rollback completed with no changes."
    );
}
