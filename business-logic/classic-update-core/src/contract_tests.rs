use super::*;
use crate::UpdateError;

#[test]
fn validates_first_party_app_notification_manifest_json() {
    let valid = br#"{
        "manifest_version": "1.0",
        "release_tag": "v9.2.0",
        "latest_version": "9.2.0",
        "published_at": "2026-06-02T12:34:56Z",
        "min_supported_version": "9.0.0",
        "display": {
            "title": "Update available",
            "body": "Release notes",
            "cta_url": "https://example.invalid/releases/v9.2.0"
        }
    }"#;
    validate_app_notification_manifest_json(valid).expect("valid notification manifest");

    let bad_cta = br#"{
        "manifest_version": "1.0",
        "release_tag": "v9.2.0",
        "latest_version": "9.2.0",
        "published_at": "2026-06-02T12:34:56Z",
        "display": {
            "title": "Update",
            "body": "Notes",
            "cta_url": "http://example.invalid/insecure"
        }
    }"#;
    assert!(matches!(
        validate_app_notification_manifest_json(bad_cta),
        Err(UpdateError::NotificationDecode { field }) if field == "display.cta_url"
    ));
}

#[test]
fn validates_first_party_yaml_data_manifest_json() {
    let valid = format!(
        r#"{{
            "manifest_version": 1,
            "release_tag": "yaml-data-v2026.10.11",
            "published_at": "2026-10-12T04:01:31Z",
            "files": [{{
                "name": "CLASSIC Main.yaml",
                "schema_version": "2.2",
                "sha256": "{}",
                "size_bytes": 33,
                "download_url": "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.10.11/CLASSIC%20Main.yaml"
            }}],
            "signatures": []
        }}"#,
        "a".repeat(64)
    );
    validate_yaml_data_manifest_json(valid.as_bytes()).expect("valid first-party yaml manifest");

    let wrong_repo = valid.replace("evildarkarchon/CLASSIC-Fallout4", "other/repo");
    assert!(matches!(
        validate_yaml_data_manifest_json(wrong_repo.as_bytes()),
        Err(UpdateError::ManifestInvalid { .. })
    ));

    let wrong_prefix = valid.replace("yaml-data-v2026.10.11", "v2026.10.11");
    assert!(matches!(
        validate_yaml_data_manifest_json(wrong_prefix.as_bytes()),
        Err(UpdateError::ManifestInvalid { .. })
    ));
}

#[test]
fn validates_yaml_cache_file_names() {
    validate_yaml_cache_file_name("CLASSIC Main.yaml").expect("valid basename");
    assert!(matches!(
        validate_yaml_cache_file_name("../escape.yaml"),
        Err(UpdateError::ManifestInvalid { .. })
    ));
    assert!(matches!(
        validate_yaml_cache_file_name("NUL.yaml"),
        Err(UpdateError::ManifestInvalid { .. })
    ));
}
