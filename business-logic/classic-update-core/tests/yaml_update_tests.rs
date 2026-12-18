//! End-to-end integration tests for the first-party YAML Data Update Channel
//! through [`UpdateChannel::custom`] and [`UpdateOverrides::for_local_server`].
//!
//! Zero process environment mutation (`std::env::set_var` / `temp_env`): every
//! test drives a local mockito server and sandboxed temporary directories for
//! both the Installation Root and user cache root.

// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use classic_file_io_core::FileHasher;
use classic_update_core::{
    ApprovedYamlFile, UpdateChannel, UpdateDisplaySeverity, UpdateError, UpdateOverrides,
    YamlApplyOutcome, YamlCheckOutcome, YamlDataUpdateApproval, YamlRollbackOutcome,
};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const FIRST_PARTY_MAIN: &str = r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.1.0"
  version_date: "2026-07-17"
CLASSIC_Interface:
  autoscan_text_Fallout4: "Bundled autoscan"
catch_log_records: []
"#;

const FIRST_PARTY_MAIN_V2: &str = r#"schema_version: "2.1"
CLASSIC_Info:
  version: "9.2.0"
  version_date: "2026-07-18"
CLASSIC_Interface:
  autoscan_text_Fallout4: "Updated autoscan v2"
catch_log_records: []
"#;

const FIRST_PARTY_GAME: &str = r#"schema_version: "1.0"
Game_Info:
  Main_Root_Name: "Fallout 4"
  XSE_Acronym: "F4SE"
  GameVersion: "1.10.163"
Crashlog_Error_Check: []
Crashlog_Stack_Check: []
Mods_FREQ: []
Mods_SOLU: []
"#;

const FIRST_PARTY_GAME_V2: &str = r#"schema_version: "1.1"
Game_Info:
  Main_Root_Name: "Fallout 4"
  XSE_Acronym: "F4SE"
  GameVersion: "1.10.984"
Crashlog_Error_Check: []
Crashlog_Stack_Check: []
Mods_FREQ: []
Mods_SOLU: []
"#;

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

fn bundled_dir(installation_root: &Path) -> PathBuf {
    installation_root.join("CLASSIC Data").join("databases")
}

fn yaml_cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("CLASSIC").join("yaml-cache")
}

fn write_bundled_install(installation_root: &Path) {
    let dir = bundled_dir(installation_root);
    write(&dir.join("CLASSIC Main.yaml"), FIRST_PARTY_MAIN.as_bytes());
    write(
        &dir.join("CLASSIC Fallout4.yaml"),
        FIRST_PARTY_GAME.as_bytes(),
    );
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("blob");
    fs::write(&path, bytes).unwrap();
    FileHasher::hash_file(&path).unwrap()
}

fn asset_download_url(server_base: &str, tag: &str, encoded_name: &str) -> String {
    format!(
        "{}/evildarkarchon/CLASSIC-Fallout4/releases/download/{tag}/{encoded_name}",
        server_base.trim_end_matches('/')
    )
}

fn single_file_manifest(
    server_base: &str,
    tag: &str,
    name: &str,
    encoded_name: &str,
    schema_version: &str,
    sha256: &str,
    size_bytes: usize,
) -> String {
    json!({
        "manifest_version": 1,
        "release_tag": tag,
        "published_at": "2026-07-18T12:00:00Z",
        "files": [{
            "name": name,
            "schema_version": schema_version,
            "sha256": sha256,
            "size_bytes": size_bytes,
            "download_url": asset_download_url(server_base, tag, encoded_name),
        }]
    })
    .to_string()
}

fn channel_for(server_base: &str, cache_root: &Path) -> UpdateChannel {
    UpdateChannel::custom(
        UpdateOverrides::for_local_server(server_base).with_cache_root(cache_root),
    )
    .expect("custom channel should build")
}

// ---------------------------------------------------------------------------
// Disabled short-circuit & Installation Root inspection
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn disabled_check_and_apply_short_circuit_without_http_or_disk_io() {
    let channel = UpdateChannel::custom(UpdateOverrides::for_local_server("http://127.0.0.1:1"))
        .expect("channel builds");
    let approval = YamlDataUpdateApproval::try_from_parts(
        "yaml-data-v2026.07.18".to_string(),
        vec![ApprovedYamlFile {
            name: "CLASSIC Main.yaml".to_string(),
            sha256: "a".repeat(64),
        }],
    )
    .unwrap();

    let check = channel
        .check_yaml_data_updates(Path::new("/nonexistent/root"), false)
        .await;
    assert_eq!(check.outcome, YamlCheckOutcome::Disabled);
    assert!(check.approval.is_none());
    assert!(check.error().is_none());
    assert!(!check.display.can_apply);

    let apply = channel
        .apply_yaml_data_updates(Path::new("/nonexistent/root"), false, &approval)
        .await;
    assert_eq!(apply.outcome, YamlApplyOutcome::Disabled);
    assert!(matches!(
        apply.error(),
        Some(UpdateError::UpdateCheckDisabled)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn check_uses_installed_cache_and_bundled_fallback_digests_and_ignores_corrupt_cache() {
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());
    let bundled_main_sha = sha256_bytes(FIRST_PARTY_MAIN.as_bytes());
    let updated_main_sha = sha256_bytes(FIRST_PARTY_MAIN_V2.as_bytes());

    let mut server = mockito::Server::new_async().await;
    let channel = channel_for(&server.url(), cache_root.path());

    // 1. Bundled Main matches manifest -> UpToDate.
    let m1 = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_body(single_file_manifest(
            &server.url(),
            "yaml-data-v2026.07.18",
            "CLASSIC Main.yaml",
            "CLASSIC%20Main.yaml",
            "2.0",
            &bundled_main_sha,
            FIRST_PARTY_MAIN.len(),
        ))
        .expect(1)
        .create_async()
        .await;
    let check1 = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;
    assert_eq!(check1.outcome, YamlCheckOutcome::UpToDate);
    assert!(check1.approval.is_none());
    m1.assert_async().await;

    // 2. Installed valid cache copy matches manifest -> UpToDate.
    write(
        &yaml_cache_dir(cache_root.path()).join("CLASSIC Main.yaml"),
        FIRST_PARTY_MAIN_V2.as_bytes(),
    );
    let m2 = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_body(single_file_manifest(
            &server.url(),
            "yaml-data-v2026.07.18",
            "CLASSIC Main.yaml",
            "CLASSIC%20Main.yaml",
            "2.1",
            &updated_main_sha,
            FIRST_PARTY_MAIN_V2.len(),
        ))
        .expect(1)
        .create_async()
        .await;
    let check2 = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;
    assert_eq!(check2.outcome, YamlCheckOutcome::UpToDate);
    m2.assert_async().await;

    // 3. Corrupt canonical cache falls back to bundled digest (does not promote .prev).
    write(
        &yaml_cache_dir(cache_root.path()).join("CLASSIC Main.yaml"),
        b"schema_version: [invalid",
    );
    write(
        &yaml_cache_dir(cache_root.path()).join("CLASSIC Main.yaml.prev"),
        FIRST_PARTY_MAIN_V2.as_bytes(),
    );
    let m3 = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_body(single_file_manifest(
            &server.url(),
            "yaml-data-v2026.07.18",
            "CLASSIC Main.yaml",
            "CLASSIC%20Main.yaml",
            "2.0",
            &bundled_main_sha,
            FIRST_PARTY_MAIN.len(),
        ))
        .expect(1)
        .create_async()
        .await;
    let check3 = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;
    assert_eq!(check3.outcome, YamlCheckOutcome::UpToDate);
    m3.assert_async().await;

    // 4. Without cache (`without_cache()`), check ignores any cache dir and uses bundled digest.
    let no_cache_channel =
        UpdateChannel::custom(UpdateOverrides::for_local_server(server.url()).without_cache())
            .unwrap();
    let m4 = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_body(single_file_manifest(
            &server.url(),
            "yaml-data-v2026.07.18",
            "CLASSIC Main.yaml",
            "CLASSIC%20Main.yaml",
            "2.0",
            &bundled_main_sha,
            FIRST_PARTY_MAIN.len(),
        ))
        .expect(1)
        .create_async()
        .await;
    let check4 = no_cache_channel
        .check_yaml_data_updates(installation.path(), true)
        .await;
    assert_eq!(check4.outcome, YamlCheckOutcome::UpToDate);
    m4.assert_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn check_does_not_peel_legacy_databases_subdir_hint() {
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());
    let channel = channel_for("http://127.0.0.1:1", cache_root.path());

    let result = channel
        .check_yaml_data_updates(&bundled_dir(installation.path()), true)
        .await;
    assert_eq!(result.outcome, YamlCheckOutcome::Failed);
    assert!(
        result
            .error()
            .expect("error present")
            .to_string()
            .contains("Installed YAML Data inspection failed")
    );
}

// ---------------------------------------------------------------------------
// Pages ETag/304, Releases API fallback, pagination, and numeric tag ordering
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn pages_etag_304_and_corrupt_cache_fallback_to_releases_api() {
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());
    let mut server = mockito::Server::new_async().await;

    let body = single_file_manifest(
        &server.url(),
        "yaml-data-v2026.07.18",
        "CLASSIC Main.yaml",
        "CLASSIC%20Main.yaml",
        "2.1",
        &sha256_bytes(FIRST_PARTY_MAIN_V2.as_bytes()),
        FIRST_PARTY_MAIN_V2.len(),
    );

    let first_pages = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .match_header("if-none-match", mockito::Matcher::Missing)
        .with_status(200)
        .with_header("etag", "\"yaml-etag-1\"")
        .with_body(body.clone())
        .expect(1)
        .create_async()
        .await;
    let second_pages = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .match_header("if-none-match", "\"yaml-etag-1\"")
        .with_status(304)
        .expect(1)
        .create_async()
        .await;

    let channel = channel_for(&server.url(), cache_root.path());
    let first = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;
    let second = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;

    assert_eq!(first.outcome, YamlCheckOutcome::UpdateAvailable);
    assert_eq!(second.outcome, YamlCheckOutcome::UpdateAvailable);
    assert_eq!(first.display, second.display);
    first_pages.assert_async().await;
    second_pages.assert_async().await;

    // Now corrupt cached manifest body so 304 falls back to Releases API.
    write(
        &yaml_cache_dir(cache_root.path()).join("manifest-latest.json"),
        b"{not valid json",
    );
    let third_pages = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .match_header("if-none-match", "\"yaml-etag-1\"")
        .with_status(304)
        .expect(1)
        .create_async()
        .await;

    let manifest_asset_url = format!("{}/fallback/manifest.json", server.url());
    let releases = json!([
        {
            "tag_name": "v9.2.0",
            "prerelease": false,
            "draft": false,
            "assets": []
        },
        {
            "tag_name": "yaml-data-v2026.07.18.9",
            "prerelease": false,
            "draft": false,
            "assets": [{
                "name": "manifest.json",
                "browser_download_url": format!("{}/fallback/older.json", server.url())
            }]
        },
        {
            "tag_name": "yaml-data-v2026.07.18.10",
            "prerelease": false,
            "draft": false,
            "assets": [{
                "name": "manifest.json",
                "browser_download_url": manifest_asset_url
            }]
        },
        {
            "tag_name": "yaml-data-v2026.07.18.11",
            "prerelease": true,
            "draft": false,
            "assets": [{
                "name": "manifest.json",
                "browser_download_url": format!("{}/fallback/prerelease.json", server.url())
            }]
        }
    ])
    .to_string();

    let api_mock = server
        .mock(
            "GET",
            mockito::Matcher::Regex(
                r"^/repos/evildarkarchon/CLASSIC-Fallout4/releases\?per_page=100&page=1$".into(),
            ),
        )
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(releases)
        .expect(1)
        .create_async()
        .await;

    let body_v10 = single_file_manifest(
        &server.url(),
        "yaml-data-v2026.07.18.10",
        "CLASSIC Main.yaml",
        "CLASSIC%20Main.yaml",
        "2.1",
        &sha256_bytes(FIRST_PARTY_MAIN_V2.as_bytes()),
        FIRST_PARTY_MAIN_V2.len(),
    );
    let asset_mock = server
        .mock("GET", "/fallback/manifest.json")
        .with_status(200)
        .with_body(body_v10)
        .expect(1)
        .create_async()
        .await;

    let third = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;
    assert_eq!(third.outcome, YamlCheckOutcome::UpdateAvailable);
    assert_eq!(
        third.display.release_tag.as_deref(),
        Some("yaml-data-v2026.07.18.10")
    );
    third_pages.assert_async().await;
    api_mock.assert_async().await;
    asset_mock.assert_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unsupported_manifest_version_maps_to_unknown_and_short_circuits_api() {
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());
    let mut server = mockito::Server::new_async().await;

    let pages_mock = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_body(
            json!({
                "manifest_version": 99,
                "release_tag": "yaml-data-v2026.07.18",
                "published_at": "2026-07-18T12:00:00Z",
                "files": []
            })
            .to_string(),
        )
        .create_async()
        .await;
    let api_mock = server
        .mock("GET", mockito::Matcher::Regex(r"^/repos/.*".into()))
        .expect(0)
        .create_async()
        .await;

    let channel = channel_for(&server.url(), cache_root.path());
    let result = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;

    assert_eq!(result.outcome, YamlCheckOutcome::Unknown);
    assert!(result.approval.is_none());
    assert!(result.error().is_none());
    assert_eq!(result.display.severity, UpdateDisplaySeverity::Warning);
    assert!(result.display.headline.contains("manifest_version 99"));
    pages_mock.assert_async().await;
    api_mock.assert_async().await;
}

// ---------------------------------------------------------------------------
// Full end-to-end lifecycle: Check -> Approval -> Apply (local HTTP download) -> Rollback
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn full_check_approve_apply_download_install_and_rollback_lifecycle() {
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());

    // Pre-populate an older cached Main copy so apply creates a `.prev` sibling.
    let cache = yaml_cache_dir(cache_root.path());
    write(
        &cache.join("CLASSIC Main.yaml"),
        FIRST_PARTY_MAIN.as_bytes(),
    );

    let mut server = mockito::Server::new_async().await;
    let main_sha = sha256_bytes(FIRST_PARTY_MAIN_V2.as_bytes());
    let game_sha = sha256_bytes(FIRST_PARTY_GAME_V2.as_bytes());
    let tag = "yaml-data-v2026.07.19";

    let manifest_body = json!({
        "manifest_version": 1,
        "release_tag": tag,
        "published_at": "2026-07-19T12:00:00Z",
        "files": [
            {
                "name": "CLASSIC Main.yaml",
                "schema_version": "2.1",
                "sha256": main_sha,
                "size_bytes": FIRST_PARTY_MAIN_V2.len(),
                "download_url": asset_download_url(&server.url(), tag, "CLASSIC%20Main.yaml")
            },
            {
                "name": "CLASSIC Fallout4.yaml",
                "schema_version": "1.1",
                "sha256": game_sha,
                "size_bytes": FIRST_PARTY_GAME_V2.len(),
                "download_url": asset_download_url(&server.url(), tag, "CLASSIC%20Fallout4.yaml")
            },
            {
                "name": "CLASSIC Ignore.yaml",
                "schema_version": "1.0",
                "sha256": "f".repeat(64),
                "size_bytes": 12,
                "download_url": asset_download_url(&server.url(), tag, "CLASSIC%20Ignore.yaml")
            }
        ]
    })
    .to_string();

    let pages_mock = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_body(manifest_body)
        .expect(3) // Check + Apply + Post-apply Check
        .create_async()
        .await;
    let main_dl = server
        .mock(
            "GET",
            "/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.07.19/CLASSIC%20Main.yaml",
        )
        .with_status(200)
        .with_body(FIRST_PARTY_MAIN_V2)
        .expect(1)
        .create_async()
        .await;
    let game_dl = server
        .mock(
            "GET",
            "/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.07.19/CLASSIC%20Fallout4.yaml",
        )
        .with_status(200)
        .with_body(FIRST_PARTY_GAME_V2)
        .expect(1)
        .create_async()
        .await;

    let channel = channel_for(&server.url(), cache_root.path());

    // 1. Check -> UpdateAvailable with approval for the 2 shippable files (Ignore rejected).
    let check = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;
    assert_eq!(check.outcome, YamlCheckOutcome::UpdateAvailable);
    assert!(check.display.can_apply);
    assert_eq!(check.display.compatible_files.len(), 2);
    assert_eq!(check.display.incompatible_files.len(), 1);
    assert_eq!(
        check.display.incompatible_files[0].name,
        "CLASSIC Ignore.yaml"
    );

    let approval = check.approval.expect("UpdateAvailable must yield approval");
    assert_eq!(approval.release_tag(), tag);
    assert_eq!(approval.len(), 2);
    let confirm = approval.confirmation();
    assert_eq!(confirm.title, "Apply YAML Data Updates");
    assert!(confirm.summary.contains("2 approved YAML Data files"));

    // 2. Apply -> downloads both files from local HTTP server, verifies SHA-256, installs atomically.
    let applied = channel
        .apply_yaml_data_updates(installation.path(), true, &approval)
        .await;
    assert_eq!(applied.outcome, YamlApplyOutcome::Installed);
    assert!(applied.error().is_none());
    assert_eq!(applied.display.severity, UpdateDisplaySeverity::Success);
    assert_eq!(applied.display.installed_count, 2);
    assert_eq!(applied.display.failed_count, 0);
    assert_eq!(
        fs::read_to_string(cache.join("CLASSIC Main.yaml")).unwrap(),
        FIRST_PARTY_MAIN_V2
    );
    assert_eq!(
        fs::read_to_string(cache.join("CLASSIC Main.yaml.prev")).unwrap(),
        FIRST_PARTY_MAIN
    );
    assert_eq!(
        fs::read_to_string(cache.join("CLASSIC Fallout4.yaml")).unwrap(),
        FIRST_PARTY_GAME_V2
    );

    // 3. Post-apply check -> UpToDate (content digests now match live manifest!).
    let recheck = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;
    assert_eq!(recheck.outcome, YamlCheckOutcome::UpToDate);
    assert!(recheck.approval.is_none());

    // 4. Synchronous rollback -> restores previous Main copy, reports no-previous for Game.
    let rolled_back = channel.rollback_yaml_data_updates();
    assert_eq!(rolled_back.outcome, YamlRollbackOutcome::RolledBack);
    assert_eq!(rolled_back.display.rolled_back, vec!["CLASSIC Main.yaml"]);
    assert_eq!(
        rolled_back.display.no_previous_version,
        vec!["CLASSIC Fallout4.yaml"]
    );
    assert_eq!(
        fs::read_to_string(cache.join("CLASSIC Main.yaml")).unwrap(),
        FIRST_PARTY_MAIN
    );

    pages_mock.assert_async().await;
    main_dl.assert_async().await;
    game_dl.assert_async().await;
}

// ---------------------------------------------------------------------------
// Apply safety gates: checksum mismatch, stale release tag, digest drift, empty consent
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn apply_partial_failure_on_checksum_mismatch_keeps_good_file_and_reports_failed_file() {
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());

    let mut server = mockito::Server::new_async().await;
    let tag = "yaml-data-v2026.07.20";
    let main_sha = sha256_bytes(FIRST_PARTY_MAIN_V2.as_bytes());
    let game_sha = sha256_bytes(FIRST_PARTY_GAME_V2.as_bytes());

    let manifest_body = json!({
        "manifest_version": 1,
        "release_tag": tag,
        "published_at": "2026-07-20T12:00:00Z",
        "files": [
            {
                "name": "CLASSIC Main.yaml",
                "schema_version": "2.1",
                "sha256": main_sha,
                "size_bytes": FIRST_PARTY_MAIN_V2.len(),
                "download_url": asset_download_url(&server.url(), tag, "CLASSIC%20Main.yaml")
            },
            {
                "name": "CLASSIC Fallout4.yaml",
                "schema_version": "1.1",
                "sha256": game_sha,
                "size_bytes": FIRST_PARTY_GAME_V2.len(),
                "download_url": asset_download_url(&server.url(), tag, "CLASSIC%20Fallout4.yaml")
            }
        ]
    })
    .to_string();

    let _pages = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_body(manifest_body)
        .create_async()
        .await;
    let _main_dl = server
        .mock(
            "GET",
            "/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.07.20/CLASSIC%20Main.yaml",
        )
        .with_status(200)
        .with_body(FIRST_PARTY_MAIN_V2)
        .create_async()
        .await;
    // Serve tampered bytes for Fallout4.yaml so SHA-256 verification fails.
    let _game_dl = server
        .mock(
            "GET",
            "/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.07.20/CLASSIC%20Fallout4.yaml",
        )
        .with_status(200)
        .with_body("tampered bytes")
        .create_async()
        .await;

    let channel = channel_for(&server.url(), cache_root.path());
    let approval = channel
        .check_yaml_data_updates(installation.path(), true)
        .await
        .approval
        .expect("approval present");

    let applied = channel
        .apply_yaml_data_updates(installation.path(), true, &approval)
        .await;

    assert_eq!(applied.outcome, YamlApplyOutcome::PartialFailure);
    assert_eq!(applied.display.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(applied.display.installed_count, 1);
    assert_eq!(applied.display.failed_count, 1);
    assert!(applied.display.failed_lines[0].contains("sha256 mismatch"));
    assert!(
        yaml_cache_dir(cache_root.path())
            .join("CLASSIC Main.yaml")
            .is_file()
    );
    assert!(
        !yaml_cache_dir(cache_root.path())
            .join("CLASSIC Fallout4.yaml")
            .exists()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn apply_rejects_stale_release_tag_and_same_tag_digest_drift() {
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());

    let mut server = mockito::Server::new_async().await;
    let live_tag = "yaml-data-v2026.07.21";
    let live_sha = sha256_bytes(FIRST_PARTY_MAIN_V2.as_bytes());
    let _pages = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_body(single_file_manifest(
            &server.url(),
            live_tag,
            "CLASSIC Main.yaml",
            "CLASSIC%20Main.yaml",
            "2.1",
            &live_sha,
            FIRST_PARTY_MAIN_V2.len(),
        ))
        .create_async()
        .await;

    let channel = channel_for(&server.url(), cache_root.path());

    // 1. Stale release tag -> StaleApproval + requires_recheck.
    let stale_tag_approval = YamlDataUpdateApproval::try_from_parts(
        "yaml-data-v2026.07.01".to_string(),
        vec![ApprovedYamlFile {
            name: "CLASSIC Main.yaml".to_string(),
            sha256: live_sha.clone(),
        }],
    )
    .unwrap();
    let res_tag = channel
        .apply_yaml_data_updates(installation.path(), true, &stale_tag_approval)
        .await;
    assert_eq!(res_tag.outcome, YamlApplyOutcome::StaleApproval);
    assert!(res_tag.display.requires_recheck);
    assert!(matches!(
        res_tag.error(),
        Some(UpdateError::DecisionStale { approved, manifest })
            if approved == "yaml-data-v2026.07.01" && manifest == live_tag
    ));

    // 2. Same release tag, drifted digest -> StaleApproval + requires_recheck.
    let drifted_digest = "e".repeat(64);
    let stale_digest_approval = YamlDataUpdateApproval::try_from_parts(
        live_tag.to_string(),
        vec![ApprovedYamlFile {
            name: "CLASSIC Main.yaml".to_string(),
            sha256: drifted_digest.clone(),
        }],
    )
    .unwrap();
    let res_digest = channel
        .apply_yaml_data_updates(installation.path(), true, &stale_digest_approval)
        .await;
    assert_eq!(res_digest.outcome, YamlApplyOutcome::StaleApproval);
    assert!(res_digest.display.requires_recheck);
    assert!(matches!(
        res_digest.error(),
        Some(UpdateError::DecisionDigestStale { file, approved_sha256, manifest_sha256, .. })
            if file == "CLASSIC Main.yaml"
                && approved_sha256 == &drifted_digest
                && manifest_sha256 == &live_sha
    ));

    // 3. Empty consent for matching tag -> NoChanges (zero downloads).
    let empty_approval =
        YamlDataUpdateApproval::try_from_parts(live_tag.to_string(), Vec::new()).unwrap();
    assert!(empty_approval.is_empty());
    let res_empty = channel
        .apply_yaml_data_updates(installation.path(), true, &empty_approval)
        .await;
    assert_eq!(res_empty.outcome, YamlApplyOutcome::NoChanges);
    assert!(res_empty.error().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn apply_reports_vanished_approved_file_as_failed_and_already_current_as_no_changes() {
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());
    let bundled_main_sha = sha256_bytes(FIRST_PARTY_MAIN.as_bytes());

    let mut server = mockito::Server::new_async().await;
    let tag = "yaml-data-v2026.07.22";
    let _pages = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_body(single_file_manifest(
            &server.url(),
            tag,
            "CLASSIC Main.yaml",
            "CLASSIC%20Main.yaml",
            "2.0",
            &bundled_main_sha,
            FIRST_PARTY_MAIN.len(),
        ))
        .create_async()
        .await;

    let channel = channel_for(&server.url(), cache_root.path());

    // Already-current approved file -> truthful NoChanges.
    let current_approval = YamlDataUpdateApproval::try_from_parts(
        tag.to_string(),
        vec![ApprovedYamlFile {
            name: "CLASSIC Main.yaml".to_string(),
            sha256: bundled_main_sha,
        }],
    )
    .unwrap();
    let res_current = channel
        .apply_yaml_data_updates(installation.path(), true, &current_approval)
        .await;
    assert_eq!(res_current.outcome, YamlApplyOutcome::NoChanges);

    // Approved file vanished from manifest -> Failed with re-check reason.
    let vanished_approval = YamlDataUpdateApproval::try_from_parts(
        tag.to_string(),
        vec![ApprovedYamlFile {
            name: "CLASSIC Fallout4.yaml".to_string(),
            sha256: "b".repeat(64),
        }],
    )
    .unwrap();
    let res_vanished = channel
        .apply_yaml_data_updates(installation.path(), true, &vanished_approval)
        .await;
    assert_eq!(res_vanished.outcome, YamlApplyOutcome::Failed);
    assert_eq!(res_vanished.display.failed_count, 1);
    assert!(res_vanished.display.failed_lines[0].contains("no longer present"));
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_yaml_checks_publish_manifest_body_and_etag_without_orphans_or_locks() {
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());
    let mut server = mockito::Server::new_async().await;

    let body = single_file_manifest(
        &server.url(),
        "yaml-data-v2026.07.25",
        "CLASSIC Main.yaml",
        "CLASSIC%20Main.yaml",
        "2.1",
        &sha256_bytes(FIRST_PARTY_MAIN_V2.as_bytes()),
        FIRST_PARTY_MAIN_V2.len(),
    );
    let pages_mock = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_header("etag", "\"yaml-concurrent-v1\"")
        .with_body(body.clone())
        .expect_at_least(2)
        .create_async()
        .await;

    let channel_a = channel_for(&server.url(), cache_root.path());
    let channel_b = channel_for(&server.url(), cache_root.path());

    let (res_a, res_b) = tokio::join!(
        channel_a.check_yaml_data_updates(installation.path(), true),
        channel_b.check_yaml_data_updates(installation.path(), true),
    );

    assert_eq!(res_a.outcome, YamlCheckOutcome::UpdateAvailable);
    assert_eq!(res_b.outcome, YamlCheckOutcome::UpdateAvailable);
    assert!(res_a.error().is_none());
    assert!(res_b.error().is_none());

    let cache_dir = yaml_cache_dir(cache_root.path());
    let mut names: Vec<String> = fs::read_dir(&cache_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "manifest-latest.json".to_string(),
            "manifest.etag".to_string(),
        ],
        "YAML manifest cache must contain only body and ETag with no staging or lock files, found: {names:?}",
    );
    assert_eq!(
        fs::read_to_string(cache_dir.join("manifest-latest.json")).unwrap(),
        body,
    );
    assert_eq!(
        fs::read_to_string(cache_dir.join("manifest.etag")).unwrap(),
        "\"yaml-concurrent-v1\"",
    );
    pages_mock.assert_async().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn yaml_check_succeeds_best_effort_when_manifest_cache_body_is_blocked_and_clears_stale_etag()
{
    let installation = TempDir::new().unwrap();
    let cache_root = TempDir::new().unwrap();
    write_bundled_install(installation.path());

    let cache_dir = yaml_cache_dir(cache_root.path());
    fs::create_dir_all(cache_dir.join("manifest-latest.json")).unwrap();
    write(&cache_dir.join("manifest.etag"), b"\"yaml-stale-etag\"");

    let mut server = mockito::Server::new_async().await;
    let body = single_file_manifest(
        &server.url(),
        "yaml-data-v2026.07.26",
        "CLASSIC Main.yaml",
        "CLASSIC%20Main.yaml",
        "2.1",
        &sha256_bytes(FIRST_PARTY_MAIN_V2.as_bytes()),
        FIRST_PARTY_MAIN_V2.len(),
    );
    let pages_mock = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_header("etag", "\"yaml-new-etag\"")
        .with_body(body)
        .expect(1)
        .create_async()
        .await;

    let channel = channel_for(&server.url(), cache_root.path());
    let check = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;

    assert_eq!(check.outcome, YamlCheckOutcome::UpdateAvailable);
    assert!(check.error().is_none());
    assert!(
        !cache_dir.join("manifest.etag").exists(),
        "body-write failure must clear stale YAML manifest ETag",
    );

    let names: Vec<String> = fs::read_dir(&cache_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        vec!["manifest-latest.json".to_string()],
        "blocked YAML manifest body publish must leave no orphan staging or lock files, found: {names:?}",
    );
    pages_mock.assert_async().await;
}
