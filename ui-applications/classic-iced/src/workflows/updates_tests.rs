use std::path::Path;

use classic_update_core::{
    AppNotificationDisplay, Classification, DEFAULT_RELEASES_URL, NotificationStatus,
    RejectedManifestFile, UpdateDisplaySeverity, UpdateError, YamlManifest, YamlManifestFile,
    YamlUpdateStatus,
};

use super::*;

#[test]
fn describe_app_notification_result_maps_success_and_error_with_https_cta() {
    let status = NotificationStatus {
        classification: Classification::UpdateAvailable,
        latest_version: "9.3.0".to_string(),
        published_at: "2026-12-12T00:00:00Z".to_string(),
        min_supported_version: None,
        display: Some(AppNotificationDisplay {
            title: "Winter release".to_string(),
            body: "Performance updates.".to_string(),
            cta_url: Some(
                "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/v9.3.0"
                    .to_string(),
            ),
        }),
        parse_error: None,
    };
    let ok_display = describe_app_notification_result(Ok(status));
    assert_eq!(ok_display.severity, UpdateDisplaySeverity::Notice);
    assert!(ok_display.is_actionable);
    assert_eq!(
        ok_display.cta_url.as_deref(),
        Some("https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/v9.3.0")
    );

    // Non-HTTPS CTA falls back cleanly to DEFAULT_RELEASES_URL via classic-update-core.
    let bad_cta_status = NotificationStatus {
        classification: Classification::DeprecatedClient,
        latest_version: "10.0.0".to_string(),
        published_at: "2026-12-12T00:00:00Z".to_string(),
        min_supported_version: Some("9.5.0".to_string()),
        display: Some(AppNotificationDisplay {
            title: String::new(),
            body: String::new(),
            cta_url: Some("javascript:alert(1)".to_string()),
        }),
        parse_error: None,
    };
    let deprecated_display = describe_app_notification_result(Ok(bad_cta_status));
    assert_eq!(deprecated_display.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(
        deprecated_display.cta_url.as_deref(),
        Some(DEFAULT_RELEASES_URL)
    );

    let err_display =
        describe_app_notification_result(Err(UpdateError::Generic("network offline".to_string())));
    assert_eq!(err_display.severity, UpdateDisplaySeverity::Failure);
    assert!(err_display.classification.is_none());
    assert!(err_display.headline.contains("network offline"));
}

#[test]
fn describe_yaml_check_result_extracts_approved_decision_and_upgrade_notice() {
    let manifest = YamlManifest {
        manifest_version: 1,
        release_tag: "yaml-data-v2026.12.12".to_string(),
        published_at: "2026-12-12T12:00:00Z".to_string(),
        files: Vec::new(),
        signatures: Vec::new(),
    };
    let compat_file = YamlManifestFile {
        name: "CLASSIC Main.yaml".to_string(),
        schema_version: "1.0".to_string(),
        min_client_schema: None,
        max_client_schema: None,
        sha256: "b".repeat(64),
        size_bytes: 2048,
        download_url: "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.12.12/CLASSIC.Main.yaml".to_string(),
    };
    let incompat_file = YamlManifestFile {
        name: "CLASSIC Fallout4.yaml".to_string(),
        schema_version: "2.0".to_string(),
        min_client_schema: None,
        max_client_schema: None,
        sha256: "c".repeat(64),
        size_bytes: 4096,
        download_url: "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.12.12/CLASSIC.Fallout4.yaml".to_string(),
    };

    let outcome = describe_yaml_check_result(Ok(YamlUpdateStatus::UpdateAvailable {
        manifest,
        compatible_files: vec![compat_file],
        incompatible_files: vec![RejectedManifestFile {
            file: incompat_file,
            reason: "schema 2.0 exceeds client maximum 1.9".to_string(),
        }],
    }));

    assert!(outcome.display.can_apply);
    assert_eq!(
        outcome.display.release_tag.as_deref(),
        Some("yaml-data-v2026.12.12")
    );
    assert_eq!(outcome.display.compatible_files.len(), 1);
    assert!(outcome.display.upgrade_notice.is_some());
    let approved = outcome.approved.expect("should capture ApprovedUpdate");
    assert_eq!(approved.release_tag, "yaml-data-v2026.12.12");
    assert_eq!(approved.file_names, vec!["CLASSIC Main.yaml".to_string()]);
    assert_eq!(approved.file_sha256, vec!["b".repeat(64)]);

    let disabled = describe_yaml_check_result(Ok(YamlUpdateStatus::Disabled));
    assert!(!disabled.display.can_apply);
    assert!(disabled.approved.is_none());
}

#[test]
fn build_yaml_update_config_anchors_bundled_databases_directory() {
    let root = Path::new(r"C:\CLASSIC");
    let cfg = build_yaml_update_config(root, true);
    assert!(cfg.enabled);
    assert_eq!(
        cfg.bundled_yaml_dir.as_deref(),
        Some(Path::new(r"C:\CLASSIC\CLASSIC Data\databases"))
    );

    let disabled = build_yaml_update_config(root, false);
    assert!(!disabled.enabled);
}
