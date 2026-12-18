// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::*;
use crate::display::UpdateDisplaySeverity;
use crate::yaml_update::ApprovedYamlFile;

#[test]
fn all_update_vocabulary_enums_conform() {
    classic_vocabulary::assert_vocabulary_conformance::<Classification>();
    classic_vocabulary::assert_vocabulary_conformance::<UpdateDisplaySeverity>();
    classic_vocabulary::assert_vocabulary_conformance::<AppUpdateOutcome>();
    classic_vocabulary::assert_vocabulary_conformance::<YamlCheckOutcome>();
    classic_vocabulary::assert_vocabulary_conformance::<YamlApplyOutcome>();
    classic_vocabulary::assert_vocabulary_conformance::<YamlRollbackOutcome>();
}

#[test]
fn vocabulary_tokens_match_frozen_contract() {
    assert_eq!(
        UpdateDisplaySeverity::VARIANTS
            .iter()
            .map(|v| v.as_str())
            .collect::<Vec<_>>(),
        vec!["info", "notice", "warning", "failure", "success"]
    );
    assert_eq!(
        AppUpdateOutcome::VARIANTS
            .iter()
            .map(|v| v.as_str())
            .collect::<Vec<_>>(),
        vec![
            "up_to_date",
            "update_available",
            "deprecated_client",
            "unknown",
            "not_published",
            "failed",
        ]
    );
    assert_eq!(
        YamlCheckOutcome::VARIANTS
            .iter()
            .map(|v| v.as_str())
            .collect::<Vec<_>>(),
        vec![
            "disabled",
            "up_to_date",
            "update_available",
            "unknown",
            "failed"
        ]
    );
    assert_eq!(
        YamlApplyOutcome::VARIANTS
            .iter()
            .map(|v| v.as_str())
            .collect::<Vec<_>>(),
        vec![
            "installed",
            "partial_failure",
            "failed",
            "no_changes",
            "disabled",
            "stale_approval",
        ]
    );
    assert_eq!(
        YamlRollbackOutcome::VARIANTS
            .iter()
            .map(|v| v.as_str())
            .collect::<Vec<_>>(),
        vec![
            "rolled_back",
            "partial_failure",
            "no_previous_version",
            "failed"
        ]
    );
}

#[test]
fn update_overrides_default_uses_production_without_credentials_or_cache() {
    let overrides = UpdateOverrides::default();
    assert_eq!(overrides.releases_base_url, "https://api.github.com");
    assert_eq!(overrides.app_notification_pages_url, None);
    assert_eq!(overrides.yaml_data_pages_url, None);
    assert_eq!(overrides.asset_download_base_url, None);
    assert_eq!(overrides.timeout, Duration::from_secs(30));
    assert_eq!(overrides.token, None);
    assert_eq!(overrides.cache.user_cache_root, None);
    assert_eq!(
        overrides.cache.app_notification_cache,
        NotificationCacheOverride::UnderUserCacheRoot
    );
    overrides.validate().expect("defaults must validate");
}

#[test]
fn update_overrides_for_local_server_redirects_all_endpoints_and_supports_builders() {
    let overrides = UpdateOverrides::for_local_server("http://127.0.0.1:4242/")
        .with_cache_root("/tmp/cache")
        .with_notification_cache(NotificationCacheOverride::ExplicitDir(PathBuf::from(
            "/tmp/notif",
        )))
        .with_timeout(Duration::from_millis(250))
        .with_token("ghp_test");

    assert_eq!(overrides.releases_base_url, "http://127.0.0.1:4242");
    assert_eq!(
        overrides.app_notification_pages_url.as_deref(),
        Some("http://127.0.0.1:4242/app-notification/manifest-latest.json")
    );
    assert_eq!(
        overrides.yaml_data_pages_url.as_deref(),
        Some("http://127.0.0.1:4242/yaml-data/manifest-latest.json")
    );
    assert_eq!(
        overrides.asset_download_base_url.as_deref(),
        Some("http://127.0.0.1:4242")
    );
    assert_eq!(
        overrides.cache.user_cache_root.as_deref(),
        Some(Path::new("/tmp/cache"))
    );
    assert_eq!(
        overrides.cache.app_notification_cache,
        NotificationCacheOverride::ExplicitDir(PathBuf::from("/tmp/notif"))
    );
    assert_eq!(overrides.timeout, Duration::from_millis(250));
    assert_eq!(overrides.token.as_deref(), Some("ghp_test"));

    let no_cache = overrides.without_cache();
    assert_eq!(no_cache.cache.user_cache_root, None);
    assert_eq!(
        no_cache.cache.app_notification_cache,
        NotificationCacheOverride::Disabled
    );
}

#[test]
fn update_channel_custom_validates_timeout_and_urls_before_io() {
    assert!(
        UpdateChannel::custom(UpdateOverrides::default().with_timeout(Duration::ZERO)).is_err()
    );
    assert!(
        UpdateChannel::custom(
            UpdateOverrides::default().with_timeout(Duration::from_nanos(500_000))
        )
        .is_err()
    );
    assert!(
        UpdateChannel::custom(
            UpdateOverrides::default().with_timeout(Duration::from_millis(300_001))
        )
        .is_err()
    );
    assert!(
        UpdateChannel::custom(UpdateOverrides::default().with_timeout(Duration::from_millis(1)))
            .is_ok()
    );
    assert!(
        UpdateChannel::custom(
            UpdateOverrides::default().with_timeout(Duration::from_millis(300_000))
        )
        .is_ok()
    );

    let bad_schemes = [
        "file:///tmp/manifest",
        "ftp://example.invalid/api",
        "http://user:secret@localhost/api",
        "http://localhost/api#frag",
        "not-a-url",
    ];
    for bad in bad_schemes {
        let overrides = UpdateOverrides {
            releases_base_url: bad.to_string(),
            ..Default::default()
        };
        assert!(
            UpdateChannel::custom(overrides).is_err(),
            "releases_base_url {bad:?} must be rejected"
        );

        let overrides = UpdateOverrides {
            app_notification_pages_url: Some(bad.to_string()),
            ..Default::default()
        };
        assert!(
            UpdateChannel::custom(overrides).is_err(),
            "app_notification_pages_url {bad:?} must be rejected"
        );

        let overrides = UpdateOverrides {
            yaml_data_pages_url: Some(bad.to_string()),
            ..Default::default()
        };
        assert!(
            UpdateChannel::custom(overrides).is_err(),
            "yaml_data_pages_url {bad:?} must be rejected"
        );

        let overrides = UpdateOverrides {
            asset_download_base_url: Some(bad.to_string()),
            ..Default::default()
        };
        assert!(
            UpdateChannel::custom(overrides).is_err(),
            "asset_download_base_url {bad:?} must be rejected"
        );
    }

    let query_base = UpdateOverrides {
        releases_base_url: "http://127.0.0.1:8080?x=1".to_string(),
        ..Default::default()
    };
    assert!(UpdateChannel::custom(query_base).is_err());

    let query_asset = UpdateOverrides {
        asset_download_base_url: Some("http://127.0.0.1:8080?x=1".to_string()),
        ..Default::default()
    };
    assert!(UpdateChannel::custom(query_asset).is_err());
}

#[test]
fn pages_timeout_honors_shorter_custom_budget() {
    let channel = UpdateChannel::custom(
        UpdateOverrides::for_local_server("http://127.0.0.1:1")
            .with_timeout(Duration::from_millis(25)),
    )
    .unwrap();
    assert_eq!(
        channel.client.capped_timeout(Duration::from_secs(5)),
        Duration::from_millis(25)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn empty_installation_root_fails_upfront_after_disabled_short_circuit() {
    let channel = UpdateChannel::custom(UpdateOverrides::for_local_server("http://127.0.0.1:1"))
        .expect("channel builds");
    let approval = YamlDataUpdateApproval::try_from_parts(
        "yaml-data-v2026.07.18".to_string(),
        vec![ApprovedYamlFile {
            name: "CLASSIC Main.yaml".to_string(),
            sha256: "a".repeat(64),
        }],
    )
    .expect("approval builds");

    // Disabled wins before empty installation_root check (both Tier 1 and Tier 2).
    let disabled_check = channel.check_yaml_data_updates(Path::new(""), false).await;
    assert_eq!(disabled_check.outcome, YamlCheckOutcome::Disabled);
    assert!(disabled_check.error().is_none());

    let disabled_check_t1 = check_yaml_data_updates(Path::new(""), false).await;
    assert_eq!(disabled_check_t1.outcome, YamlCheckOutcome::Disabled);

    let disabled_apply = channel
        .apply_yaml_data_updates(Path::new(""), false, &approval)
        .await;
    assert_eq!(disabled_apply.outcome, YamlApplyOutcome::Disabled);
    assert!(matches!(
        disabled_apply.error(),
        Some(UpdateError::UpdateCheckDisabled)
    ));

    let disabled_apply_t1 = apply_yaml_data_updates(Path::new(""), false, &approval).await;
    assert_eq!(disabled_apply_t1.outcome, YamlApplyOutcome::Disabled);

    // Enabled + empty installation_root fails upfront without touching network or disk.
    let empty_check = channel.check_yaml_data_updates(Path::new(""), true).await;
    assert_eq!(empty_check.outcome, YamlCheckOutcome::Failed);
    assert!(empty_check.approval.is_none());
    assert!(
        empty_check
            .error()
            .expect("empty root must carry typed error")
            .to_string()
            .contains("installation_root must not be empty")
    );

    let empty_check_t1 = check_yaml_data_updates(Path::new(""), true).await;
    assert_eq!(empty_check_t1.outcome, YamlCheckOutcome::Failed);

    let empty_apply = channel
        .apply_yaml_data_updates(Path::new(""), true, &approval)
        .await;
    assert_eq!(empty_apply.outcome, YamlApplyOutcome::Failed);
    assert!(
        empty_apply
            .error()
            .expect("empty root must carry typed error")
            .to_string()
            .contains("installation_root must not be empty")
    );

    let empty_apply_t1 = apply_yaml_data_updates(Path::new(""), true, &approval).await;
    assert_eq!(empty_apply_t1.outcome, YamlApplyOutcome::Failed);
}

#[test]
fn yaml_rollback_confirmation_produces_expected_copy() {
    let confirm = yaml_rollback_confirmation();
    assert_eq!(confirm.title, "Rollback YAML Data Update");
    assert!(confirm.summary.contains("Restore"));
    assert_eq!(confirm.detail_lines.len(), 1);
}
