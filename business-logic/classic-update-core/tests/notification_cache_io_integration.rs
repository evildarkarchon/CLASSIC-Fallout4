//! Integration tests for App Update Notification cache-I/O error handling and
//! cache-override isolation through [`UpdateChannel::custom`].
//!
//! Zero process environment mutation: every test drives [`UpdateOverrides`]
//! directly with sandboxed temporary paths.

// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use classic_update_core::{
    AppUpdateOutcome, NotificationCacheOverride, UpdateChannel, UpdateError, UpdateOverrides,
};
use std::path::PathBuf;
use tempfile::TempDir;

#[tokio::test(flavor = "multi_thread")]
async fn cache_dir_creation_failure_under_user_cache_root_surfaces_as_notification_cache_io() {
    let tmp = TempDir::new().expect("tempdir");
    // Plant a regular file at `<tmp>/CLASSIC` so creating
    // `<tmp>/CLASSIC/app-notification/evildarkarchon/CLASSIC-Fallout4` fails with an I/O error.
    std::fs::write(tmp.path().join("CLASSIC"), b"not a directory").expect("plant blocking file");

    let channel = UpdateChannel::custom(
        UpdateOverrides::for_local_server("http://127.0.0.1:1").with_cache_root(tmp.path()),
    )
    .expect("custom channel should build");

    let result = channel.check_app_updates("9.2.0").await;
    assert_eq!(result.outcome, AppUpdateOutcome::Failed);
    assert!(!result.display.is_actionable);
    assert_eq!(result.display.cta_url, None);

    match result.error() {
        Some(UpdateError::NotificationCacheIo { path, source }) => {
            let expected_suffix = PathBuf::from("CLASSIC")
                .join("app-notification")
                .join("evildarkarchon")
                .join("CLASSIC-Fallout4");
            assert!(
                path.ends_with(&expected_suffix),
                "expected path to end with {expected_suffix:?}, got {path:?}",
            );
            assert!(
                !source.to_string().is_empty(),
                "io::Error must have a human-readable rendering",
            );
        }
        other => panic!("expected NotificationCacheIo, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_notification_cache_dir_blocked_by_file_surfaces_as_notification_cache_io() {
    let tmp = TempDir::new().expect("tempdir");
    let blocking_file = tmp.path().join("blocked-cache");
    std::fs::write(&blocking_file, b"not a directory").expect("plant blocking file");

    let channel = UpdateChannel::custom(
        UpdateOverrides::for_local_server("http://127.0.0.1:1").with_notification_cache(
            NotificationCacheOverride::ExplicitDir(blocking_file.clone()),
        ),
    )
    .expect("custom channel should build");

    let result = channel.check_app_updates("9.2.0").await;
    assert_eq!(result.outcome, AppUpdateOutcome::Failed);
    match result.error() {
        Some(UpdateError::NotificationCacheIo { path, source }) => {
            assert_eq!(path, &blocking_file);
            assert!(!source.to_string().is_empty());
        }
        other => panic!("expected NotificationCacheIo, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_installed_version_surfaces_before_cache_dir_creation_failure() {
    let tmp = TempDir::new().expect("tempdir");
    std::fs::write(tmp.path().join("CLASSIC"), b"not a directory").expect("plant blocking file");

    let channel = UpdateChannel::custom(
        UpdateOverrides::for_local_server("http://127.0.0.1:1").with_cache_root(tmp.path()),
    )
    .expect("custom channel should build");

    let result = channel.check_app_updates("not-a-semver").await;
    assert_eq!(result.outcome, AppUpdateOutcome::Failed);
    match result.error() {
        Some(UpdateError::NotificationInstalledVersionParse { input, .. }) => {
            assert_eq!(input, "not-a-semver");
        }
        Some(UpdateError::NotificationCacheIo { .. }) => {
            panic!("installed_version validation must run before cache materialization")
        }
        other => panic!("expected NotificationInstalledVersionParse, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unset_cache_root_degrades_to_no_cache_without_reading_process_env() {
    // `for_local_server` leaves `user_cache_root = None`, which degrades to
    // no-caching without reading OS cache env vars or failing with CacheIo.
    let mut server = mockito::Server::new_async().await;
    let pages_mock = server
        .mock("GET", "/app-notification/manifest-latest.json")
        .with_status(200)
        .with_header("etag", "\"v1\"")
        .with_body(
            r#"{"manifest_version":"1.0","release_tag":"v9.2.0","latest_version":"9.2.0","published_at":"2026-09-01T00:00:00Z"}"#,
        )
        .create_async()
        .await;

    let channel = UpdateChannel::custom(UpdateOverrides::for_local_server(server.url()))
        .expect("custom channel should build");

    let result = channel.check_app_updates("9.2.0").await;
    assert_eq!(result.outcome, AppUpdateOutcome::UpToDate);
    assert!(result.error().is_none());
    pages_mock.assert_async().await;
}
