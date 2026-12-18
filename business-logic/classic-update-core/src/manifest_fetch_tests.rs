// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::*;
use crate::github::GithubClient;
use serde::Deserialize;
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// read_etag
// ---------------------------------------------------------------------------

#[test]
fn read_etag_returns_none_for_missing_file() {
    let tmp = TempDir::new().unwrap();
    assert!(read_etag(&tmp.path().join("does-not-exist.etag")).is_none());
}

#[test]
fn read_etag_returns_none_for_empty_file() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("manifest.etag");
    std::fs::write(&path, "").unwrap();
    assert!(read_etag(&path).is_none());
}

#[test]
fn read_etag_returns_none_for_whitespace_only_file() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("manifest.etag");
    std::fs::write(&path, "   \n\t  ").unwrap();
    assert!(read_etag(&path).is_none());
}

#[test]
fn read_etag_trims_whitespace() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("manifest.etag");
    std::fs::write(&path, "  \"W/abc\"  \n").unwrap();
    assert_eq!(read_etag(&path).unwrap(), "\"W/abc\"");
}

// ---------------------------------------------------------------------------
// try_pages: cold cache, warm cache 200, warm cache 304 (task 2.4)
// ---------------------------------------------------------------------------
//
// Uses a minimal test-only manifest type (`TestManifest`) so the helper
// tests don't depend on the YAML or notification DTOs. This keeps the
// suite scoped to the Pages-fetch plumbing: conditional-GET headers,
// cache persistence, 304 cached-body reuse, and error classification.

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct TestManifest {
    id: String,
}

fn parse_test(bytes: &[u8]) -> Result<TestManifest> {
    serde_json::from_slice::<TestManifest>(bytes).map_err(UpdateError::JsonError)
}

fn validate_test_accept_all(_m: &TestManifest) -> Result<()> {
    Ok(())
}

fn validate_test_require_id_abc(m: &TestManifest) -> Result<()> {
    if m.id != "abc" {
        return Err(UpdateError::ManifestInvalid {
            reason: format!("unexpected id `{}`", m.id),
        });
    }
    Ok(())
}

fn tokenless_client(base_url: &str) -> GithubClient {
    GithubClient::with_base_url("owner", "repo", base_url, None).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_cold_cache_persists_body_and_etag() {
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());
    let body = r#"{"id": "abc"}"#;

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_header("etag", "\"W/abc\"")
        .with_body(body)
        .create_async()
        .await;

    let cache_dir = TempDir::new().unwrap();
    let client = tokenless_client(&server.url());
    let manifest = try_pages(
        &client,
        &pages_url,
        Some(cache_dir.path()),
        parse_test,
        validate_test_accept_all,
    )
    .await
    .expect("cold fetch succeeds");

    assert_eq!(manifest.id, "abc");
    mock.assert_async().await;
    // Cache files are written with the shared filenames.
    let cached_body =
        std::fs::read_to_string(cache_dir.path().join(CACHED_MANIFEST_FILENAME)).unwrap();
    assert!(cached_body.contains("\"id\""));
    let cached_etag = std::fs::read_to_string(cache_dir.path().join(ETAG_FILENAME)).unwrap();
    assert_eq!(cached_etag, "\"W/abc\"");
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_warm_cache_304_reuses_cached_body() {
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());

    // Pre-populate the cache as if a prior 200 had run.
    let cache_dir = TempDir::new().unwrap();
    std::fs::write(
        cache_dir.path().join(CACHED_MANIFEST_FILENAME),
        r#"{"id": "cached"}"#,
    )
    .unwrap();
    std::fs::write(cache_dir.path().join(ETAG_FILENAME), b"\"W/prior\"").unwrap();

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .match_header("if-none-match", "\"W/prior\"")
        .with_status(304)
        .create_async()
        .await;

    let client = tokenless_client(&server.url());
    let manifest = try_pages(
        &client,
        &pages_url,
        Some(cache_dir.path()),
        parse_test,
        validate_test_accept_all,
    )
    .await
    .expect("304 path returns cached body");

    assert_eq!(
        manifest.id, "cached",
        "304 must reuse the pre-populated body"
    );
    mock.assert_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_warm_cache_200_overwrites_cached_body_and_etag() {
    // Server replies 200 with a new body + new ETag. Tests that the
    // helper (a) does send If-None-Match with the existing ETag and
    // (b) updates cache files atomically on the new 200 response.
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());

    let cache_dir = TempDir::new().unwrap();
    std::fs::write(
        cache_dir.path().join(CACHED_MANIFEST_FILENAME),
        r#"{"id": "old"}"#,
    )
    .unwrap();
    std::fs::write(cache_dir.path().join(ETAG_FILENAME), b"\"W/old\"").unwrap();

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .match_header("if-none-match", "\"W/old\"")
        .with_status(200)
        .with_header("etag", "\"W/new\"")
        .with_body(r#"{"id": "new"}"#)
        .create_async()
        .await;

    let client = tokenless_client(&server.url());
    let manifest = try_pages(
        &client,
        &pages_url,
        Some(cache_dir.path()),
        parse_test,
        validate_test_accept_all,
    )
    .await
    .expect("200 refresh succeeds");

    assert_eq!(manifest.id, "new");
    mock.assert_async().await;

    let cached_body =
        std::fs::read_to_string(cache_dir.path().join(CACHED_MANIFEST_FILENAME)).unwrap();
    assert!(
        cached_body.contains("\"new\""),
        "cache body must be refreshed"
    );
    let cached_etag = std::fs::read_to_string(cache_dir.path().join(ETAG_FILENAME)).unwrap();
    assert_eq!(cached_etag, "\"W/new\"", "etag must be refreshed");
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_none_cache_dir_does_not_write_files() {
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .with_status(200)
        .with_header("etag", "\"W/abc\"")
        .with_body(r#"{"id": "abc"}"#)
        .create_async()
        .await;

    let client = tokenless_client(&server.url());
    let manifest = try_pages(
        &client,
        &pages_url,
        None,
        parse_test,
        validate_test_accept_all,
    )
    .await
    .expect("fetch succeeds without cache");

    assert_eq!(manifest.id, "abc");
    mock.assert_async().await;
    // No cache dir means we never write any files — nothing to assert
    // beyond "did not panic, did not return Err".
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_5xx_classifies_as_transport_error() {
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .with_status(500)
        .with_body("boom")
        .create_async()
        .await;

    let cache_dir = TempDir::new().unwrap();
    let client = tokenless_client(&server.url());
    let err = try_pages(
        &client,
        &pages_url,
        Some(cache_dir.path()),
        parse_test,
        validate_test_accept_all,
    )
    .await
    .expect_err("5xx must error");

    assert!(
        matches!(err, PagesError::Transport(_)),
        "5xx must classify as Transport (retryable to Releases)"
    );
    mock.assert_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_404_classifies_as_transport_not_found() {
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .with_status(404)
        .with_body("missing")
        .create_async()
        .await;

    let cache_dir = TempDir::new().unwrap();
    let client = tokenless_client(&server.url());
    let err = try_pages(
        &client,
        &pages_url,
        Some(cache_dir.path()),
        parse_test,
        validate_test_accept_all,
    )
    .await
    .expect_err("404 must error");

    match err {
        PagesError::Transport(UpdateError::NotFound(message)) => {
            assert!(message.contains("pages GET returned 404 Not Found"));
            assert!(message.contains("manifest absent"));
        }
        PagesError::Transport(UpdateError::GithubError(message)) => {
            panic!("404 must not map to GithubError: {message}");
        }
        other => panic!("expected Transport(NotFound), got {other:?}"),
    }
    mock.assert_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_valid_json_failing_validator_returns_invalid_error() {
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .with_status(200)
        .with_header("etag", "\"W/abc\"")
        .with_body(r#"{"id": "wrong"}"#)
        .create_async()
        .await;

    let cache_dir = TempDir::new().unwrap();
    let client = tokenless_client(&server.url());
    let err = try_pages(
        &client,
        &pages_url,
        Some(cache_dir.path()),
        parse_test,
        validate_test_require_id_abc,
    )
    .await
    .expect_err("failing validator must error");

    assert!(
        matches!(err, PagesError::Invalid(_)),
        "ManifestInvalid must classify as Invalid (retryable to Releases)"
    );
    mock.assert_async().await;

    // Crucially: validator ran BEFORE cache write, so no cache files landed.
    assert!(
        !cache_dir.path().join(CACHED_MANIFEST_FILENAME).exists(),
        "failing validator must prevent cache write"
    );
    assert!(!cache_dir.path().join(ETAG_FILENAME).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_body_write_failure_clears_stale_etag_and_does_not_persist_new_one() {
    // Regression: Codex adversarial-review finding on non-atomic cache
    // persistence. On a 200 response where the body write fails, the
    // helper MUST NOT leave the new ETag on disk and MUST clear any
    // stale ETag there — otherwise a subsequent request would carry
    // `If-None-Match: <new>` (or `<stale>`) and a `304` would silently
    // reuse bytes we never persisted.
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .with_status(200)
        .with_header("etag", "\"W/new\"")
        .with_body(r#"{"id": "new"}"#)
        .create_async()
        .await;

    let cache_dir = TempDir::new().unwrap();
    // Pre-existing stale ETag as if a prior successful fetch had run.
    std::fs::write(cache_dir.path().join(ETAG_FILENAME), b"\"W/stale\"").unwrap();
    // Force body-write failure cross-platform: create a directory at
    // the body path so the temp-file + rename step cannot install a
    // regular file over it (Windows: access denied; POSIX: EISDIR /
    // ENOTEMPTY on rename).
    std::fs::create_dir_all(cache_dir.path().join(CACHED_MANIFEST_FILENAME)).unwrap();

    let client = tokenless_client(&server.url());
    let manifest = try_pages(
        &client,
        &pages_url,
        Some(cache_dir.path()),
        parse_test,
        validate_test_accept_all,
    )
    .await
    .expect("in-memory classification must succeed even when the cache write fails");

    assert_eq!(manifest.id, "new");
    mock.assert_async().await;

    // Stale ETag must be cleared so a future If-None-Match cannot take
    // a 304 against bytes we never persisted.
    assert!(
        !cache_dir.path().join(ETAG_FILENAME).exists(),
        "body-write failure must clear any stale ETag on disk",
    );
    // No staging or lock artifacts may remain after a failed publication:
    // the only entry left in the cache directory must be the planted
    // blocking directory at `manifest-latest.json`.
    let remaining: Vec<_> = std::fs::read_dir(cache_dir.path())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        remaining,
        vec![CACHED_MANIFEST_FILENAME.to_string()],
        "failed body publish must leave no orphan staging or lock files, found: {remaining:?}",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_etag_publish_failure_does_not_fail_update_check_or_leave_orphans() {
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .with_status(200)
        .with_header("etag", "\"W/new\"")
        .with_body(r#"{"id": "new"}"#)
        .create_async()
        .await;

    let cache_dir = TempDir::new().unwrap();
    // Plant a directory at `manifest.etag` so publishing the ETag fails
    // cross-platform while body publication still succeeds.
    std::fs::create_dir_all(cache_dir.path().join(ETAG_FILENAME)).unwrap();

    let client = tokenless_client(&server.url());
    let manifest = try_pages(
        &client,
        &pages_url,
        Some(cache_dir.path()),
        parse_test,
        validate_test_accept_all,
    )
    .await
    .expect("ETag persistence failure must not fail a valid manifest fetch");

    assert_eq!(manifest.id, "new");
    mock.assert_async().await;

    let cached_body =
        std::fs::read_to_string(cache_dir.path().join(CACHED_MANIFEST_FILENAME)).unwrap();
    assert_eq!(cached_body, r#"{"id": "new"}"#);

    let mut remaining: Vec<_> = std::fs::read_dir(cache_dir.path())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    remaining.sort();
    assert_eq!(
        remaining,
        vec![
            CACHED_MANIFEST_FILENAME.to_string(),
            ETAG_FILENAME.to_string(),
        ],
        "failed ETag publish must leave no orphan staging or lock files, found: {remaining:?}",
    );
}

#[test]
fn publish_cache_file_publishes_and_replaces_without_lock_or_staging_artifacts() {
    let tmp = TempDir::new().unwrap();
    for (filename, initial, replacement) in [
        (
            CACHED_MANIFEST_FILENAME,
            b"{\"id\":\"older-longer-payload\"}".as_slice(),
            b"{\"id\":\"new\"}".as_slice(),
        ),
        (
            ETAG_FILENAME,
            b"\"W/older-etag\"".as_slice(),
            b"\"W/new\"".as_slice(),
        ),
        ("fallback.marker", b"stale".as_slice(), b"".as_slice()),
    ] {
        let target = tmp.path().join(filename);
        assert!(publish_cache_file(&target, initial, filename));
        assert_eq!(std::fs::read(&target).unwrap(), initial);

        assert!(publish_cache_file(&target, replacement, filename));
        assert_eq!(std::fs::read(&target).unwrap(), replacement);
    }

    let mut entries: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        vec![
            "fallback.marker".to_string(),
            CACHED_MANIFEST_FILENAME.to_string(),
            ETAG_FILENAME.to_string(),
        ],
        "LockPolicy::none() must leave no lock files or staging files behind, found: {entries:?}",
    );
}

#[test]
fn durability_unknown_is_consumed_best_effort_without_panicking() {
    let target = Path::new("manifest-latest.json");
    log_durability_warning(
        target,
        "cached manifest body",
        classic_durable_publication::Durability::Unknown(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "simulated directory sync failure",
        )),
    );
    log_durability_warning(
        target,
        "cached manifest body",
        classic_durable_publication::Durability::Durable,
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn publish_cache_file_survives_concurrent_writers_for_body_etag_and_marker() {
    // Two concurrent writers targeting each manifest cache artifact via
    // Durable Publication (`LockPolicy::none()`) must never produce torn or
    // mixed bytes and must leave zero orphan staging or lock files behind.
    let cases: [(&str, Vec<u8>, Vec<u8>); 3] = [
        (CACHED_MANIFEST_FILENAME, vec![b'A'; 4096], vec![b'B'; 4096]),
        (
            ETAG_FILENAME,
            format!("\"W/{}\"", "a".repeat(256)).into_bytes(),
            format!("\"W/{}\"", "b".repeat(256)).into_bytes(),
        ),
        ("fallback.marker", Vec::new(), Vec::new()),
    ];

    for (filename, payload_a, payload_b) in cases {
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join(filename);

        let target_a = target.clone();
        let bytes_a = payload_a.clone();
        let label_a = filename.to_string();
        let target_b = target.clone();
        let bytes_b = payload_b.clone();
        let label_b = filename.to_string();
        let (r_a, r_b) = tokio::join!(
            tokio::task::spawn_blocking(move || publish_cache_file(&target_a, &bytes_a, &label_a)),
            tokio::task::spawn_blocking(move || publish_cache_file(&target_b, &bytes_b, &label_b)),
        );
        let ok_a = r_a.unwrap();
        let ok_b = r_b.unwrap();
        assert!(
            ok_a || ok_b,
            "at least one concurrent writer must publish {filename}",
        );

        let persisted =
            std::fs::read(&target).expect("target must exist after concurrent publications");
        assert!(
            persisted == payload_a || persisted == payload_b,
            "final {filename} must equal one complete input payload, got {} bytes",
            persisted.len(),
        );

        let entries: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            entries,
            vec![filename.to_string()],
            "concurrent writers for {filename} must leave no staging or lock files, found: {entries:?}",
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn try_pages_304_with_corrupt_cached_body_returns_invalid_error() {
    // 304 requires a working cache body. A corrupt cached body classifies
    // as Invalid so the caller falls back to the Releases API rather than
    // silently returning bad data.
    let mut server = mockito::Server::new_async().await;
    let pages_url = format!("{}/test-channel/manifest-latest.json", server.url());

    let cache_dir = TempDir::new().unwrap();
    std::fs::write(cache_dir.path().join(CACHED_MANIFEST_FILENAME), b"not-json").unwrap();
    std::fs::write(cache_dir.path().join(ETAG_FILENAME), b"\"W/x\"").unwrap();

    let mock = server
        .mock("GET", "/test-channel/manifest-latest.json")
        .match_header("if-none-match", "\"W/x\"")
        .with_status(304)
        .create_async()
        .await;

    let client = tokenless_client(&server.url());
    let err = try_pages(
        &client,
        &pages_url,
        Some(cache_dir.path()),
        parse_test,
        validate_test_accept_all,
    )
    .await
    .expect_err("corrupt cached body on 304 must error");

    assert!(
        matches!(err, PagesError::Invalid(_)),
        "JsonError from cached body must classify as Invalid"
    );
    mock.assert_async().await;
}
