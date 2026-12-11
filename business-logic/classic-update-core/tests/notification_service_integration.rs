//! Standalone integration tests for `check_app_notification_configured` covering
//! classification, ETag/304 cache revalidation, malformed/protocol-error fallbacks,
//! request timeout enforcement, unsupported manifest versions, invalid installed
//! versions, and unpublished notification channels against local mock HTTP servers.

use classic_shared_core::get_runtime;
use classic_update_core::{Classification, UpdateError, check_app_notification_configured};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const VALID_MANIFEST_BODY: &str = r#"{"manifest_version":"1.0","release_tag":"v9.2.0","latest_version":"9.2.0","published_at":"2026-09-01T00:00:00Z","min_supported_version":"9.0.0","display":{"title":"Update available","body":"Fixture release notes","cta_url":"https://example.invalid/releases/v9.2.0"}}"#;
const FIXTURE_ETAG: &str = "\"fixture-v1\"";

fn endpoint_config(api_base_url: &str, pages_url: &str, timeout_ms: u64) -> String {
    json!({
        "github_api_base_url": api_base_url,
        "notification_pages_url": pages_url,
        "timeout_ms": timeout_ms,
    })
    .to_string()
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
fn configured_notification_available_classifies_and_persists_cache() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/available/pages")
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(200)
            .with_header("etag", FIXTURE_ETAG)
            .with_body(VALID_MANIFEST_BODY)
            .create_async()
            .await;
        let api_mock = server
            .mock("GET", mockito::Matcher::Regex(r"^/api/.*".into()))
            .expect(0)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let config = endpoint_config(
            &format!("{}/api", server.url()),
            &format!("{}/available/pages", server.url()),
            3_000,
        );
        let status = check_app_notification_configured(
            "conformance",
            "updates",
            "9.1.0",
            &config,
            &cache.path().to_string_lossy(),
        )
        .await
        .expect("available notification check should succeed");

        assert_eq!(status.classification, Classification::UpdateAvailable);
        assert_eq!(status.latest_version, "9.2.0");
        assert_eq!(status.published_at, "2026-09-01T00:00:00Z");
        assert_eq!(status.min_supported_version.as_deref(), Some("9.0.0"));
        let display = status.display.expect("display metadata should be present");
        assert_eq!(display.title, "Update available");
        assert_eq!(display.body, "Fixture release notes");
        assert_eq!(
            display.cta_url.as_deref(),
            Some("https://example.invalid/releases/v9.2.0")
        );
        assert!(status.parse_error.is_none());
        assert_persisted_manifest_and_etag(cache.path());

        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn configured_notification_current_classifies_up_to_date_and_persists_cache() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/current/pages")
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(200)
            .with_header("etag", FIXTURE_ETAG)
            .with_body(VALID_MANIFEST_BODY)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let config = endpoint_config(
            &format!("{}/api", server.url()),
            &format!("{}/current/pages", server.url()),
            3_000,
        );
        let status = check_app_notification_configured(
            "conformance",
            "updates",
            "9.2.0",
            &config,
            &cache.path().to_string_lossy(),
        )
        .await
        .expect("up-to-date notification check should succeed");

        assert_eq!(status.classification, Classification::UpToDate);
        assert_eq!(status.latest_version, "9.2.0");
        assert!(status.parse_error.is_none());
        assert_persisted_manifest_and_etag(cache.path());
        pages_mock.assert_async().await;
    });
}

#[test]
fn configured_notification_deprecated_classifies_deprecated_client_and_persists_cache() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/deprecated/pages")
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(200)
            .with_header("etag", FIXTURE_ETAG)
            .with_body(VALID_MANIFEST_BODY)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let config = endpoint_config(
            &format!("{}/api", server.url()),
            &format!("{}/deprecated/pages", server.url()),
            3_000,
        );
        let status = check_app_notification_configured(
            "conformance",
            "updates",
            "8.0.0",
            &config,
            &cache.path().to_string_lossy(),
        )
        .await
        .expect("deprecated notification check should succeed");

        assert_eq!(status.classification, Classification::DeprecatedClient);
        assert_eq!(status.latest_version, "9.2.0");
        assert_eq!(status.min_supported_version.as_deref(), Some("9.0.0"));
        assert!(status.parse_error.is_none());
        assert_persisted_manifest_and_etag(cache.path());
        pages_mock.assert_async().await;
    });
}

#[test]
fn configured_notification_cache_revalidation_sends_if_none_match_and_reuses_body_on_304() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let first_mock = server
            .mock("GET", "/revalidate/pages")
            .match_header("if-none-match", mockito::Matcher::Missing)
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(200)
            .with_header("etag", FIXTURE_ETAG)
            .with_body(VALID_MANIFEST_BODY)
            .expect(1)
            .create_async()
            .await;
        let second_mock = server
            .mock("GET", "/revalidate/pages")
            .match_header("if-none-match", FIXTURE_ETAG)
            .match_header("authorization", mockito::Matcher::Missing)
            .with_status(304)
            .expect(1)
            .create_async()
            .await;
        let api_mock = server
            .mock("GET", mockito::Matcher::Regex(r"^/api/.*".into()))
            .expect(0)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let config = endpoint_config(
            &format!("{}/api", server.url()),
            &format!("{}/revalidate/pages", server.url()),
            3_000,
        );
        let cache_str = cache.path().to_string_lossy().into_owned();

        let first = check_app_notification_configured(
            "conformance",
            "updates",
            "9.1.0",
            &config,
            &cache_str,
        )
        .await
        .expect("initial 200 fetch should succeed");
        let second = check_app_notification_configured(
            "conformance",
            "updates",
            "9.1.0",
            &config,
            &cache_str,
        )
        .await
        .expect("conditional 304 revalidation should reuse cached manifest");

        assert_eq!(first, second);
        assert_eq!(second.classification, Classification::UpdateAvailable);
        assert_persisted_manifest_and_etag(cache.path());
        first_mock.assert_async().await;
        second_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn configured_notification_malformed_pages_falls_back_to_api_and_surfaces_fetch_failed() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/malformed/pages")
            .with_status(200)
            .with_body("{broken")
            .create_async()
            .await;
        let api_mock = server
            .mock(
                "GET",
                mockito::Matcher::Regex(
                    r"^/malformed/api/repos/conformance/updates/releases.*".into(),
                ),
            )
            .with_status(503)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let config = endpoint_config(
            &format!("{}/malformed/api", server.url()),
            &format!("{}/malformed/pages", server.url()),
            3_000,
        );
        let err = check_app_notification_configured(
            "conformance",
            "updates",
            "9.1.0",
            &config,
            &cache.path().to_string_lossy(),
        )
        .await
        .expect_err("malformed pages plus 503 API must return fetch failure");

        assert!(
            matches!(err, UpdateError::NotificationFetchFailed { .. }),
            "expected NotificationFetchFailed, got {err:?}"
        );
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn configured_notification_protocol_error_on_both_legs_surfaces_fetch_failed() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/protocol/pages")
            .with_status(503)
            .create_async()
            .await;
        let api_mock = server
            .mock(
                "GET",
                mockito::Matcher::Regex(
                    r"^/protocol/api/repos/conformance/updates/releases.*".into(),
                ),
            )
            .with_status(503)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let config = endpoint_config(
            &format!("{}/protocol/api", server.url()),
            &format!("{}/protocol/pages", server.url()),
            3_000,
        );
        let err = check_app_notification_configured(
            "conformance",
            "updates",
            "9.1.0",
            &config,
            &cache.path().to_string_lossy(),
        )
        .await
        .expect_err("503 on both legs must return fetch failure");

        assert!(
            matches!(err, UpdateError::NotificationFetchFailed { .. }),
            "expected NotificationFetchFailed, got {err:?}"
        );
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn configured_notification_timeout_on_stalling_pages_and_api_surfaces_fetch_failed() {
    get_runtime().block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("loopback listener should bind");
        let addr = listener.local_addr().expect("listener address");
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

        // Hold accepted sockets open without sending any response bytes until shutdown,
        // forcing both the Pages and Releases API legs to hit the configured `timeout_ms`.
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
        let config = endpoint_config(
            &format!("http://{addr}/timeout/api"),
            &format!("http://{addr}/timeout/pages"),
            150,
        );

        let started = Instant::now();
        let err = check_app_notification_configured(
            "conformance",
            "updates",
            "9.1.0",
            &config,
            &cache.path().to_string_lossy(),
        )
        .await
        .expect_err("stalling pages and API legs must time out");
        let elapsed = started.elapsed();

        let _ = shutdown_tx.send(());
        let _ = server_task.await;

        assert!(
            matches!(err, UpdateError::NotificationFetchFailed { .. }),
            "expected NotificationFetchFailed on timeout, got {err:?}"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "configured 150ms timeout should prevent waiting for the default 30s timeout (took {elapsed:?})"
        );
        assert!(cache_file_names(cache.path()).is_empty());
    });
}

#[test]
fn configured_notification_unsupported_manifest_version_short_circuits_api() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let unsupported = VALID_MANIFEST_BODY.replace("\"1.0\"", "\"2.0\"");
        let pages_mock = server
            .mock("GET", "/unsupported/pages")
            .with_status(200)
            .with_body(unsupported)
            .create_async()
            .await;
        let api_mock = server
            .mock(
                "GET",
                mockito::Matcher::Regex(r"^/unsupported/api/.*".into()),
            )
            .expect(0)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let config = endpoint_config(
            &format!("{}/unsupported/api", server.url()),
            &format!("{}/unsupported/pages", server.url()),
            3_000,
        );
        let err = check_app_notification_configured(
            "conformance",
            "updates",
            "9.1.0",
            &config,
            &cache.path().to_string_lossy(),
        )
        .await
        .expect_err("unsupported manifest major version must fail");

        assert!(
            matches!(err, UpdateError::ManifestUnsupportedVersion { .. }),
            "expected ManifestUnsupportedVersion, got {err:?}"
        );
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn configured_notification_invalid_installed_version_fails_before_network() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/invalid/pages")
            .expect(0)
            .create_async()
            .await;
        let api_mock = server
            .mock("GET", mockito::Matcher::Regex(r"^/invalid/api/.*".into()))
            .expect(0)
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let config = endpoint_config(
            &format!("{}/invalid/api", server.url()),
            &format!("{}/invalid/pages", server.url()),
            3_000,
        );
        let err = check_app_notification_configured(
            "conformance",
            "updates",
            "bad",
            &config,
            &cache.path().to_string_lossy(),
        )
        .await
        .expect_err("invalid installed version must fail before any HTTP call");

        assert!(
            matches!(err, UpdateError::NotificationInstalledVersionParse { .. }),
            "expected NotificationInstalledVersionParse, got {err:?}"
        );
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}

#[test]
fn configured_notification_absent_pages_404_and_empty_releases_returns_not_published() {
    get_runtime().block_on(async {
        let mut server = mockito::Server::new_async().await;
        let pages_mock = server
            .mock("GET", "/absent/pages")
            .with_status(404)
            .create_async()
            .await;
        let api_mock = server
            .mock(
                "GET",
                mockito::Matcher::Regex(
                    r"^/absent/api/repos/conformance/updates/releases.*".into(),
                ),
            )
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body("[]")
            .create_async()
            .await;

        let cache = TempDir::new().unwrap();
        let config = endpoint_config(
            &format!("{}/absent/api", server.url()),
            &format!("{}/absent/pages", server.url()),
            3_000,
        );
        let status = check_app_notification_configured(
            "conformance",
            "updates",
            "9.1.0",
            &config,
            &cache.path().to_string_lossy(),
        )
        .await
        .expect("404 pages + empty releases should classify as NotPublished");

        assert_eq!(status.classification, Classification::NotPublished);
        assert!(status.latest_version.is_empty());
        assert!(status.published_at.is_empty());
        assert!(status.min_supported_version.is_none());
        assert!(status.display.is_none());
        assert!(status.parse_error.is_none());
        assert!(cache_file_names(cache.path()).is_empty());
        pages_mock.assert_async().await;
        api_mock.assert_async().await;
    });
}
