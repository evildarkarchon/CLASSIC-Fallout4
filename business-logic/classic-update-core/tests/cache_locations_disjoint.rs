//! End-to-end proof that the YAML Data Update Channel cache and the App Update
//! Notification cache land in structurally disjoint sibling directories under
//! the user cache root (and both are disjoint from the Installation Root).

// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use classic_update_core::{AppUpdateOutcome, UpdateChannel, UpdateOverrides, YamlCheckOutcome};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const FIRST_PARTY_MAIN: &str = r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.2.0"
  version_date: "2026-07-17"
CLASSIC_Interface:
  autoscan_text_Fallout4: "Bundled autoscan"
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

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn yaml_data_and_notification_caches_are_disjoint_siblings_on_disk() {
    let installation = TempDir::new().expect("installation root");
    let bundled = installation.path().join("CLASSIC Data").join("databases");
    write(
        &bundled.join("CLASSIC Main.yaml"),
        FIRST_PARTY_MAIN.as_bytes(),
    );
    write(
        &bundled.join("CLASSIC Fallout4.yaml"),
        FIRST_PARTY_GAME.as_bytes(),
    );

    let cache_root = TempDir::new().expect("cache root");
    let mut server = mockito::Server::new_async().await;

    let app_mock = server
        .mock("GET", "/app-notification/manifest-latest.json")
        .with_status(200)
        .with_header("etag", "\"app-v1\"")
        .with_body(
            r#"{"manifest_version":"1.0","release_tag":"v9.3.0","latest_version":"9.3.0","published_at":"2026-09-01T00:00:00Z"}"#,
        )
        .create_async()
        .await;

    let yaml_manifest = format!(
        r#"{{
  "manifest_version": 1,
  "release_tag": "yaml-data-v2026.09.01",
  "published_at": "2026-09-01T00:00:00Z",
  "files": [{{
    "name": "CLASSIC Main.yaml",
    "schema_version": "2.0",
    "sha256": "{}",
    "size_bytes": 10,
    "download_url": "{}/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.09.01/CLASSIC%20Main.yaml"
  }}]
}}"#,
        "a".repeat(64),
        server.url(),
    );
    let yaml_mock = server
        .mock("GET", "/yaml-data/manifest-latest.json")
        .with_status(200)
        .with_header("etag", "\"yaml-v1\"")
        .with_body(yaml_manifest)
        .create_async()
        .await;

    let channel = UpdateChannel::custom(
        UpdateOverrides::for_local_server(server.url()).with_cache_root(cache_root.path()),
    )
    .expect("custom channel should build");

    let app = channel.check_app_updates("9.2.0").await;
    assert_eq!(app.outcome, AppUpdateOutcome::UpdateAvailable);

    let yaml = channel
        .check_yaml_data_updates(installation.path(), true)
        .await;
    assert_eq!(yaml.outcome, YamlCheckOutcome::UpdateAvailable);

    app_mock.assert_async().await;
    yaml_mock.assert_async().await;

    let yaml_dir = cache_root.path().join("CLASSIC").join("yaml-cache");
    let notif_dir = cache_root
        .path()
        .join("CLASSIC")
        .join("app-notification")
        .join("evildarkarchon")
        .join("CLASSIC-Fallout4");

    assert!(!notif_dir.starts_with(&yaml_dir));
    assert!(!yaml_dir.starts_with(&notif_dir));
    assert!(!notif_dir.starts_with(installation.path()));
    assert!(!yaml_dir.starts_with(installation.path()));

    assert!(yaml_dir.join("manifest-latest.json").is_file());
    assert!(yaml_dir.join("manifest.etag").is_file());
    assert!(notif_dir.join("manifest-latest.json").is_file());
    assert!(notif_dir.join("manifest.etag").is_file());

    // Clearing one cache directory must not disturb the other.
    fs::remove_dir_all(&yaml_dir).expect("remove yaml cache");
    assert!(notif_dir.join("manifest-latest.json").is_file());
    assert!(notif_dir.join("manifest.etag").is_file());
}
