use super::*;

impl GithubClient {
    /// Test convenience constructor targeting a mock base URL with no token.
    pub(crate) fn with_base_url(
        owner: impl Into<String>,
        repo: impl Into<String>,
        base_url: impl Into<String>,
        token: Option<String>,
    ) -> Result<Self> {
        Self::custom(
            owner,
            repo,
            base_url,
            DEFAULT_ASSET_DOWNLOAD_BASE_URL,
            DEFAULT_API_TIMEOUT,
            token,
        )
    }
}

#[test]
fn production_client_pins_first_party_coordinates_and_base_urls() {
    let client = GithubClient::production().expect("production client should build");
    assert_eq!(client.owner(), FIRST_PARTY_OWNER);
    assert_eq!(client.repo(), FIRST_PARTY_REPO);
    assert_eq!(client.base_url, DEFAULT_GITHUB_API_BASE_URL);
    assert_eq!(
        client.asset_download_base_url(),
        DEFAULT_ASSET_DOWNLOAD_BASE_URL
    );
    assert_eq!(client.request_timeout, DEFAULT_API_TIMEOUT);
}

#[test]
fn custom_client_filters_empty_token_and_trims_trailing_slashes() {
    let client = GithubClient::custom(
        "owner",
        "repo",
        "http://127.0.0.1:8080/",
        "http://127.0.0.1:8080///",
        Duration::from_millis(250),
        Some(String::new()),
    )
    .expect("custom client should build");

    assert_eq!(client.owner(), "owner");
    assert_eq!(client.repo(), "repo");
    assert_eq!(client.base_url, "http://127.0.0.1:8080");
    assert_eq!(client.asset_download_base_url(), "http://127.0.0.1:8080");
    assert_eq!(client.token(), None);
    assert_eq!(
        client.capped_timeout(Duration::from_secs(5)),
        Duration::from_millis(250)
    );
}

#[test]
fn custom_client_preserves_explicit_non_empty_token() {
    let client = GithubClient::custom(
        "owner",
        "repo",
        "http://127.0.0.1:8080",
        "http://127.0.0.1:8080",
        Duration::from_secs(10),
        Some("ghp_explicit".to_string()),
    )
    .expect("custom client should build");

    assert_eq!(client.token(), Some("ghp_explicit"));
    assert_eq!(
        client.capped_timeout(Duration::from_secs(5)),
        Duration::from_secs(5)
    );
}

#[test]
fn github_release_deserializes_with_assets_and_null_published_at() {
    let json = r#"{
        "tag_name": "yaml-data-v2026.07.18",
        "name": "YAML Data",
        "body": "Notes",
        "prerelease": false,
        "draft": false,
        "html_url": "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/yaml-data-v2026.07.18",
        "assets": [
            {
                "name": "manifest.json",
                "size": 1000,
                "browser_download_url": "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/download/yaml-data-v2026.07.18/manifest.json",
                "content_type": "application/json",
                "download_count": 42
            }
        ],
        "created_at": "2026-07-18T00:00:00Z",
        "published_at": null
    }"#;

    let release: GithubRelease = serde_json::from_str(json).unwrap();
    assert_eq!(release.tag_name, "yaml-data-v2026.07.18");
    assert!(release.published_at.is_none());
    assert_eq!(release.assets.len(), 1);
    assert_eq!(release.assets[0].name, "manifest.json");
}
