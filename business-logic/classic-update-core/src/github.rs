//! Crate-private GitHub Releases API client and shared HTTP connection pool.
//!
//! Production update checks share one process-wide [`reqwest::Client`] via
//! [`OnceLock`] and opportunistically attach `$GITHUB_TOKEN` (never reading
//! `.env` files). Custom channels created via [`crate::UpdateChannel::custom`]
//! build a dedicated pooled client with explicit timeout/token and never read
//! process environment variables.

use crate::error::{Result, UpdateError};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::sync::{Once, OnceLock};
use std::time::Duration;

/// Canonical first-party GitHub repository owner.
pub(crate) const FIRST_PARTY_OWNER: &str = "evildarkarchon";

/// Canonical first-party GitHub repository name.
pub(crate) const FIRST_PARTY_REPO: &str = "CLASSIC-Fallout4";

/// Production GitHub API base URL.
pub(crate) const DEFAULT_GITHUB_API_BASE_URL: &str = "https://api.github.com";

/// Production GitHub release-asset download base URL.
pub(crate) const DEFAULT_ASSET_DOWNLOAD_BASE_URL: &str = "https://github.com";

/// Default per-request API timeout duration (30 seconds).
pub(crate) const DEFAULT_API_TIMEOUT: Duration = Duration::from_secs(30);

/// Environment variable name for opportunistic production GitHub authentication.
const GITHUB_TOKEN_ENV: &str = "GITHUB_TOKEN";

/// Process-wide pooled HTTP client shared by zero-setup production calls.
static SHARED_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

/// Ensures rustls uses the workspace's `ring` crypto provider once per process.
/// Required when `reqwest` uses `rustls-no-provider`.
fn ensure_rustls_crypto_provider() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn build_http_client(timeout: Duration) -> Result<Client> {
    ensure_rustls_crypto_provider();
    Ok(Client::builder()
        .timeout(timeout)
        .user_agent(format!("CLASSIC-Update/{}", env!("CARGO_PKG_VERSION")))
        .build()?)
}

fn shared_http_client() -> Result<Client> {
    if let Some(client) = SHARED_HTTP_CLIENT.get() {
        return Ok(client.clone());
    }
    let built = build_http_client(DEFAULT_API_TIMEOUT)?;
    Ok(SHARED_HTTP_CLIENT.get_or_init(|| built).clone())
}

/// GitHub release information returned by `/repos/{owner}/{repo}/releases`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GithubRelease {
    /// Release tag name (e.g., `"yaml-data-v2026.07.18"`).
    pub tag_name: String,

    /// Release name/title.
    #[serde(default)]
    pub name: String,

    /// Release notes in Markdown format.
    #[serde(default)]
    pub body: String,

    /// Whether this is a pre-release.
    #[serde(default)]
    pub prerelease: bool,

    /// Whether this is a draft release.
    #[serde(default)]
    pub draft: bool,

    /// URL to the release page.
    #[serde(default)]
    pub html_url: String,

    /// Release assets (downloadable files).
    #[serde(default)]
    pub assets: Vec<GithubAsset>,

    /// Release creation timestamp.
    #[serde(default)]
    pub created_at: String,

    /// Release publication timestamp.
    #[serde(default)]
    pub published_at: Option<String>,
}

/// GitHub release asset (downloadable file).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GithubAsset {
    /// Asset name.
    pub name: String,

    /// Asset size in bytes.
    #[serde(default)]
    pub size: u64,

    /// Download URL.
    pub browser_download_url: String,

    /// MIME type.
    #[serde(default)]
    pub content_type: String,

    /// Download count.
    #[serde(default)]
    pub download_count: u64,
}

/// Internal GitHub Releases client pinned to one repository and endpoint config.
#[derive(Debug, Clone)]
pub(crate) struct GithubClient {
    owner: String,
    repo: String,
    client: Client,
    base_url: String,
    asset_download_base_url: String,
    request_timeout: Duration,
    /// Optional authentication token for increased rate limits.
    token: Option<String>,
}

impl GithubClient {
    /// Page size for `/releases` pagination (GitHub max is 100).
    const RELEASES_PER_PAGE: u32 = 100;

    /// Upper bound on pages walked by `get_all_releases` (1,000 releases max).
    const MAX_RELEASES_PAGES: u32 = 10;

    /// Construct the first-party production client backed by the process-wide
    /// pooled HTTP client, opportunistically reading `$GITHUB_TOKEN` (never `.env`).
    pub(crate) fn production() -> Result<Self> {
        let token = std::env::var(GITHUB_TOKEN_ENV)
            .ok()
            .filter(|t| !t.is_empty());
        let client = shared_http_client()?;

        Ok(Self {
            owner: FIRST_PARTY_OWNER.to_string(),
            repo: FIRST_PARTY_REPO.to_string(),
            client,
            base_url: DEFAULT_GITHUB_API_BASE_URL.to_string(),
            asset_download_base_url: DEFAULT_ASSET_DOWNLOAD_BASE_URL.to_string(),
            request_timeout: DEFAULT_API_TIMEOUT,
            token,
        })
    }

    /// Construct a custom client with explicit endpoints, timeout, and optional
    /// token. Never reads process environment variables.
    pub(crate) fn custom(
        owner: impl Into<String>,
        repo: impl Into<String>,
        base_url: impl Into<String>,
        asset_download_base_url: impl Into<String>,
        timeout: Duration,
        token: Option<String>,
    ) -> Result<Self> {
        let client = build_http_client(timeout)?;
        Ok(Self {
            owner: owner.into(),
            repo: repo.into(),
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            asset_download_base_url: asset_download_base_url
                .into()
                .trim_end_matches('/')
                .to_string(),
            request_timeout: timeout,
            token: token.filter(|t| !t.is_empty()),
        })
    }

    /// Cap per-channel timeouts by the caller's configured request budget.
    pub(crate) fn capped_timeout(&self, channel_timeout: Duration) -> Duration {
        self.request_timeout.min(channel_timeout)
    }

    /// Returns the underlying connection-pooled `reqwest::Client`.
    pub(crate) fn http_client(&self) -> &Client {
        &self.client
    }

    /// Returns the optional bearer token configured for this client.
    pub(crate) fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// Returns the configured release-asset download base URL (no trailing slash).
    pub(crate) fn asset_download_base_url(&self) -> &str {
        &self.asset_download_base_url
    }

    /// Gets the repository owner.
    pub(crate) fn owner(&self) -> &str {
        &self.owner
    }

    /// Gets the repository name.
    pub(crate) fn repo(&self) -> &str {
        &self.repo
    }

    /// Builds a request with optional authentication headers.
    fn build_request(&self, url: &str) -> reqwest::RequestBuilder {
        let mut request = self.client.get(url);
        if let Some(ref token) = self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        request
    }

    /// Gets all releases for the repository, walking up to `MAX_RELEASES_PAGES`
    /// pages of `RELEASES_PER_PAGE` entries.
    pub(crate) async fn get_all_releases(
        &self,
        include_prereleases: bool,
        include_drafts: bool,
    ) -> Result<Vec<GithubRelease>> {
        let base_path = format!(
            "{}/repos/{}/{}/releases",
            self.base_url, self.owner, self.repo
        );

        let mut all: Vec<GithubRelease> = Vec::new();
        for page in 1..=Self::MAX_RELEASES_PAGES {
            let url = format!(
                "{}?per_page={}&page={}",
                base_path,
                Self::RELEASES_PER_PAGE,
                page
            );

            let response = self
                .build_request(&url)
                .send()
                .await
                .map_err(UpdateError::HttpError)?;

            let page_releases: Vec<GithubRelease> = match response.status() {
                reqwest::StatusCode::OK => response.json().await.map_err(UpdateError::HttpError)?,
                reqwest::StatusCode::FORBIDDEN => {
                    return Err(UpdateError::RateLimitExceeded(None));
                }
                status => {
                    return Err(UpdateError::GithubError(format!(
                        "API returned status {status}"
                    )));
                }
            };

            let page_len = page_releases.len();
            all.extend(page_releases);

            if page_len < Self::RELEASES_PER_PAGE as usize {
                break;
            }
        }

        all.retain(|r| (include_prereleases || !r.prerelease) && (include_drafts || !r.draft));

        Ok(all)
    }
}

#[cfg(test)]
#[path = "github_tests.rs"]
mod tests;
