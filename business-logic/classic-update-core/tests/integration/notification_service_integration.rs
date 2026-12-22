//! Standalone integration tests for App Update Notification checks through
//! [`UpdateChannel::custom`] and [`UpdateOverrides::for_local_server`], covering
//! classification, Display Content, ETag/304 cache revalidation, Releases API
//! fallback, malformed/protocol-error fallbacks, timeout enforcement,
//! unsupported manifest versions, invalid installed versions, and unpublished
//! channels against local mock HTTP servers.

use classic_shared_core::get_runtime;
use classic_update_core::{
    AppUpdateOutcome, Classification, NotificationCacheOverride, UpdateChannel,
    UpdateDisplaySeverity, UpdateError, UpdateOverrides,
};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const VALID_MANIFEST_BODY: &str = r#"{"manifest_version":"1.0","release_tag":"v9.2.0","latest_version":"9.2.0","published_at":"2026-09-01T00:00:00Z","min_supported_version":"9.0.0","display":{"title":"Update available","body":"Fixture release notes","cta_url":"https://example.invalid/releases/v9.2.0"}}"#;
const FIXTURE_ETAG: &str = "\"fixture-v1\"";

fn channel_with_explicit_cache(base_url: &str, cache_dir: &Path, timeout_ms: u64) -> UpdateChannel {
    UpdateChannel::custom(
        UpdateOverrides::for_local_server(base_url)
            .with_notification_cache(NotificationCacheOverride::ExplicitDir(
                cache_dir.to_path_buf(),
            ))
            .with_timeout(Duration::from_millis(timeout_ms)),
    )
    .expect("custom channel should build")
}

fn cache_file_names(cache_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(cache_dir)
        .expect("cache dir should be readable")
        .map(|entry| {
            entry
                .expect("dir entry should be readable")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

fn assert_persisted_manifest_and_etag(cache_dir: &Path) {
    assert_eq!(
        cache_file_names(cache_dir),
        vec!["manifest-latest.json", "manifest.etag"]
    );
    assert_eq!(
        fs::read_to_string(cache_dir.join("manifest-latest.json")).unwrap(),
        VALID_MANIFEST_BODY
    );
    assert_eq!(
        fs::read_to_string(cache_dir.join("manifest.etag")).unwrap(),
        FIXTURE_ETAG
    );
}

#[test]
fn notification_available_classifies_builds_display_and_persists_cache() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(200)
            .with_header("etag", FIXTURE_ETAG)
            .with_body(VALID_MANIFEST_BODY)
            .create_async()
            .await;
        let api_mock = server
            .mock("GET", mockito::Matcher::Regex(r"^/repos/.*".into()))
            .expect(0)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let result = channel.check_app_updates("9.1.0").await;

        assert_eq!(result.outcome, AppUpdateOutcome::UpdateAvailable);
        assert!(result.error().is_none());
        assert_eq!(result.latest_version.as_deref(), Some("9.2.0"));
        assert_eq!(result.published_at.as_deref(), Some("2026-09-01T00:00:00Z"));
        assert_eq!(result.min_supported_version.as_deref(), Some("9.0.0"));
        assert_eq!(result.display.severity, UpdateDisplaySeverity::Notice);
        assert_eq!(
            result.display.classification,
            Some(Classification::UpdateAvailable)
        );
        assert_eq!(
            result.display.headline,
            "Update available: v9.2.0 — Update available"
        );
        assert_eq!(result.display.detail_lines, vec!["Fixture release notes"]);
        assert_eq!(
            result.display.cta_url.as_deref(),
            Some("https://example.invalid/releases/v9.2.0")
        );
        assert!(result.display.is_actionable);
        assert_persisted_manifest_and_etag(cache.path());

        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn notification_current_classifies_up_to_date_and_persists_cache() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(200)
            .with_header("etag", FIXTURE_ETAG)
            .with_body(VALID_MANIFEST_BODY)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let result = channel.check_app_updates("9.2.0").await;

        assert_eq!(result.outcome, AppUpdateOutcome::UpToDate);
        assert_eq!(result.latest_version.as_deref(), Some("9.2.0"));
        assert_eq!(result.display.severity, UpdateDisplaySeverity::Success);
        assert!(!result.display.is_actionable);
        assert_eq!(result.display.cta_url, None);
        assert_persisted_manifest_and_etag(cache.path());
        pages_mock.assert_async().await;
    });
}

#[test]
fn notification_deprecated_classifies_deprecated_client_with_actionable_cta() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(200)
            .with_header("etag", FIXTURE_ETAG)
            .with_body(VALID_MANIFEST_BODY)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let result = channel.check_app_updates("8.0.0").await;

        assert_eq!(result.outcome, AppUpdateOutcome::DeprecatedClient);
        assert_eq!(result.latest_version.as_deref(), Some("9.2.0"));
        assert_eq!(result.min_supported_version.as_deref(), Some("9.0.0"));
        assert_eq!(result.display.severity, UpdateDisplaySeverity::Warning);
        assert!(result.display.is_actionable);
        assert_eq!(
            result.display.cta_url.as_deref(),
            Some("https://example.invalid/releases/v9.2.0")
        );
        assert_persisted_manifest_and_etag(cache.path());
        pages_mock.assert_async().await;
    });
}

#[test]
fn notification_cache_revalidation_sends_if_none_match_and_reuses_body_on_304() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let first_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .match_header("if-none-match", mockito::Matcher::Missing)
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(200)
            .with_header("etag", FIXTURE_ETAG)
            .with_body(VALID_MANIFEST_BODY)
            .expect(1)
            .create_async()
            .await;
        let second_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .match_header("if-none-match", FIXTURE_ETAG)
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(304)
            .expect(1)
            .create_async()
            .await;
        let api_mock = server
            .mock("GET", mockito::Matcher::Regex(r"^/repos/.*".into()))
            .expect(0)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);

        let first = channel.check_app_updates("9.1.0").await;
        let second = channel.check_app_updates("9.1.0").await;

        assert_eq!(first.outcome, AppUpdateOutcome::UpdateAvailable);
        assert_eq!(second.outcome, AppUpdateOutcome::UpdateAvailable);
        assert_eq!(first.display, second.display);
        assert_persisted_manifest_and_etag(cache.path());
        first_mock.assert_async().await;
        second_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn notification_pages_outage_falls_back_to_releases_api_and_seeds_cache() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .with_status(503)
            .create_async()
            .await;
        let asset_url = format!("{}/assets/manifest.json", server.url());
        let releases_body = json!([{
            "tag_name": "app-notification-v9.2.0",
            "name": "Notification",
            "body": "",
            "prerelease": false,
            "draft": false,
            "html_url": "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/app-notification-v9.2.0",
            "assets": [{
                "name": "manifest.json",
                "size": VALID_MANIFEST_BODY.len(),
                "browser_download_url": asset_url,
                "content_type": "application/json",
                "download_count": 1
            }],
            "created_at": "2026-09-01T00:00:00Z",
            "published_at": "2026-09-01T00:00:00Z"
        }])
        .to_string();
        let api_mock = server
            .mock(
                "GET",
                mockito::Matcher::Regex(
                    r"^/repos/evildarkarchon/CLASSIC-Fallout4/releases.*".into(),
                ),
            )
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(releases_body)
            .create_async()
            .await;
        let asset_mock = server
            .mock("GET", "/assets/manifest.json")
            .with_status(200)
            .with_body(VALID_MANIFEST_BODY)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let result = channel.check_app_updates("9.1.0").await;

        assert_eq!(result.outcome, AppUpdateOutcome::UpdateAvailable);
        assert!(cache.path().join("fallback.marker").is_file());
        assert!(cache.path().join("manifest-latest.json").is_file());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
        asset_mock.assert_async().await;
    });
}

#[test]
fn notification_malformed_pages_falls_back_to_api_and_surfaces_fetch_failed() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .with_status(200)
            .with_body("{broken")
            .create_async()
            .await;
        let api_mock = server
            .mock(
                "GET",
                mockito::Matcher::Regex(
                    r"^/repos/evildarkarchon/CLASSIC-Fallout4/releases.*".into(),
                ),
            )
            .with_status(503)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let result = channel.check_app_updates("9.1.0").await;

        assert_eq!(result.outcome, AppUpdateOutcome::Failed);
        assert_eq!(result.display.severity, UpdateDisplaySeverity::Failure);
        assert!(
            matches!(
                result.error(),
                Some(UpdateError::NotificationFetchFailed { .. })
            ),
            "expected NotificationFetchFailed, got {:?}",
            result.error()
        );
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn notification_protocol_error_on_both_legs_surfaces_fetch_failed() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .with_status(503)
            .create_async()
            .await;
        let api_mock = server
            .mock(
                "GET",
                mockito::Matcher::Regex(
                    r"^/repos/evildarkarchon/CLASSIC-Fallout4/releases.*".into(),
                ),
            )
            .with_status(503)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let result = channel.check_app_updates("9.1.0").await;

        assert_eq!(result.outcome, AppUpdateOutcome::Failed);
        assert!(matches!(
            result.error(),
            Some(UpdateError::NotificationFetchFailed { .. })
        ));
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn notification_timeout_on_stalling_pages_and_api_surfaces_fetch_failed() {
    get_runtime().block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("loopback listener should bind");
        let addr = listener.local_addr().expect("listener address");
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

        let server_task = tokio::spawn(async move {
            let mut held_sockets = Vec::new();
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    accepted = listener.accept() => {
                        if let Ok((stream, _)) = accepted {
                            held_sockets.push(stream);
                        } else {
                            break;
                        }
                    }
                }
            }
            drop(held_sockets);
        });

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&format!("http://{addr}"), cache.path(), 150);

        let started = Instant::now();
        let result = channel.check_app_updates("9.1.0").await;
        let elapsed = started.elapsed();

        let _ = shutdown_tx.send(());
        let _ = server_task.await;

        assert_eq!(result.outcome, AppUpdateOutcome::Failed);
        assert!(
            matches!(
                result.error(),
                Some(UpdateError::NotificationFetchFailed { .. })
            ),
            "expected NotificationFetchFailed on timeout, got {:?}",
            result.error()
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "configured 150ms timeout should prevent waiting for default 30s (took {elapsed:?})"
        );
        assert!(cache_file_names(cache.path()).is_empty());
    });
}

#[test]
fn notification_unsupported_manifest_version_short_circuits_api() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let unsupported = VALID_MANIFEST_BODY.replace("\"1.0\"", "\"2.0\"");
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .with_status(200)
            .with_body(unsupported)
            .create_async()
            .await;
        let api_mock = server
            .mock("GET", mockito::Matcher::Regex(r"^/repos/.*".into()))
            .expect(0)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let result = channel.check_app_updates("9.1.0").await;

        assert_eq!(result.outcome, AppUpdateOutcome::Failed);
        assert!(matches!(
            result.error(),
            Some(UpdateError::ManifestUnsupportedVersion { .. })
        ));
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn notification_invalid_installed_version_fails_before_network() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .expect(0)
            .create_async()
            .await;
        let api_mock = server
            .mock("GET", mockito::Matcher::Regex(r"^/repos/.*".into()))
            .expect(0)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let result = channel.check_app_updates("bad").await;

        assert_eq!(result.outcome, AppUpdateOutcome::Failed);
        assert!(matches!(
            result.error(),
            Some(UpdateError::NotificationInstalledVersionParse { .. })
        ));
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn notification_absent_pages_404_and_empty_releases_returns_not_published() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .with_status(404)
            .create_async()
            .await;
        let api_mock = server
            .mock(
                "GET",
                mockito::Matcher::Regex(
                    r"^/repos/evildarkarchon/CLASSIC-Fallout4/releases.*".into(),
                ),
            )
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body("[]")
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let result = channel.check_app_updates("9.1.0").await;

        assert_eq!(result.outcome, AppUpdateOutcome::NotPublished);
        assert!(result.error().is_none());
        assert_eq!(result.latest_version, None);
        assert_eq!(result.published_at, None);
        assert_eq!(result.min_supported_version, None);
        assert_eq!(result.display.severity, UpdateDisplaySeverity::Info);
        assert_eq!(
            result.display.classification,
            Some(Classification::NotPublished)
        );
        assert!(!result.display.is_actionable);
        assert_eq!(result.display.cta_url, None);
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn notification_concurrent_pages_checks_publish_body_and_etag_without_orphans_or_locks() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .with_status(200)
            .with_header("etag", FIXTURE_ETAG)
            .with_body(VALID_MANIFEST_BODY)
            .expect_at_least(2)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let channel_a = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let channel_b = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);

        let (res_a, res_b) = tokio::join!(
            channel_a.check_app_updates("9.1.0"),
            channel_b.check_app_updates("9.1.0"),
        );

        assert_eq!(res_a.outcome, AppUpdateOutcome::UpdateAvailable);
        assert_eq!(res_b.outcome, AppUpdateOutcome::UpdateAvailable);
        assert!(res_a.error().is_none());
        assert!(res_b.error().is_none());
        assert_persisted_manifest_and_etag(cache.path());
        pages_mock.assert_async().await;
    });
}

#[test]
fn notification_concurrent_fallback_checks_publish_body_and_marker_without_orphans_or_locks() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/app-notification/manifest-latest.json")
            .with_status(503)
            .expect_at_least(2)
            .create_async()
            .await;
        let asset_url = format!("{}/assets/manifest.json", server.url());
        let releases_body = json!([{
            "tag_name": "app-notification-v9.2.0",
            "name": "Notification",
            "body": "",
            "prerelease": false,
            "draft": false,
            "html_url": "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/app-notification-v9.2.0",
            "assets": [{
                "name": "manifest.json",
                "size": VALID_MANIFEST_BODY.len(),
                "browser_download_url": asset_url,
                "content_type": "application/json",
                "download_count": 1
            }],
            "created_at": "2026-09-01T00:00:00Z",
            "published_at": "2026-09-01T00:00:00Z"
        }])
        .to_string();
        let _api_mock = server
            .mock(
                "GET",
                mockito::Matcher::Regex(
                    r"^/repos/evildarkarchon/CLASSIC-Fallout4/releases.*".into(),
                ),
            )
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(releases_body)
            .expect_at_least(1)
            .create_async()
            .await;
        let _asset_mock = server
            .mock("GET", "/assets/manifest.json")
            .with_status(200)
            .with_body(VALID_MANIFEST_BODY)
            .expect_at_least(1)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        // Plant a stale ETag to prove concurrent fallback clears it.
        fs::write(cache.path().join("manifest.etag"), b"\"stale-etag\"").unwrap();

        let channel_a = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);
        let channel_b = channel_with_explicit_cache(&server.url(), cache.path(), 3_000);

        let (res_a, res_b) = tokio::join!(
            channel_a.check_app_updates("9.1.0"),
            channel_b.check_app_updates("9.1.0"),
        );

        assert_eq!(res_a.outcome, AppUpdateOutcome::UpdateAvailable);
        assert_eq!(res_b.outcome, AppUpdateOutcome::UpdateAvailable);
        assert_eq!(
            cache_file_names(cache.path()),
            vec!["fallback.marker", "manifest-latest.json"],
        );
        assert_eq!(
            fs::read_to_string(cache.path().join("manifest-latest.json")).unwrap(),
            VALID_MANIFEST_BODY,
        );
        assert_eq!(fs::read(cache.path().join("fallback.marker")).unwrap(), b"");
        pages_mock.assert_async().await;
    });
}
