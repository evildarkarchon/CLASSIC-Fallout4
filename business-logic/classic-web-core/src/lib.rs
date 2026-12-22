//! Curated Fallout 4 modding links and safe URI classification for CLASSIC.
//!
//! This crate owns:
//!
//! - The single-sourced table of 9 curated Fallout 4 modding and support resources
//!   ([`ArticleCategory`], [`CuratedArticle`], [`CURATED_ARTICLES`], [`curated_articles`]).
//! - Safe URI validation and classification backed by `url::Url`
//!   ([`SafeLinkTarget`], [`LinkError`], [`validate_https_url`], [`classify_safe_link`]).

use std::path::{Path, PathBuf};

use thiserror::Error;
use url::Url;

// ============================================================================
// Safe Link Validation & Classification
// ============================================================================

/// Classified safe destination parsed from a user-activated link URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafeLinkTarget {
    /// Canonicalized `https:` URL with a valid host.
    Https(String),
    /// Resolved local filesystem path from a valid `file:` URI.
    File(PathBuf),
}

/// Error returned when a link URI fails safety validation or classification.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// The supplied URI string was empty or contained only whitespace.
    #[error("Refused to open empty link")]
    Empty,
    /// The supplied string could not be parsed as an absolute URI.
    #[error("Invalid link URL `{input}`: {source}")]
    InvalidUrl {
        /// Trimmed input string that failed parsing.
        input: String,
        /// Underlying parser failure.
        #[source]
        source: url::ParseError,
    },
    /// The URI used a scheme not allowed by the active link policy.
    #[error("Unsupported link scheme `{scheme}` in `{input}`")]
    UnsupportedScheme {
        /// Parsed lowercase URI scheme.
        scheme: String,
        /// Trimmed input string.
        input: String,
    },
    /// An `https:` URL did not include a valid host.
    #[error("HTTPS URL `{input}` is missing a host")]
    MissingHost {
        /// Trimmed input string.
        input: String,
    },
    /// A `file:` URI could not be converted into a non-empty, non-root local filesystem path.
    #[error("Invalid file: URI path `{input}`")]
    InvalidFilePath {
        /// Trimmed input string.
        input: String,
    },
}

fn parse_trimmed_url(raw: &str) -> Result<(&str, Url), LinkError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(LinkError::Empty);
    }

    let parsed = Url::parse(trimmed).map_err(|source| LinkError::InvalidUrl {
        input: trimmed.to_string(),
        source,
    })?;

    Ok((trimmed, parsed))
}

fn finalize_https_url(trimmed: &str, parsed: Url) -> Result<String, LinkError> {
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(LinkError::MissingHost {
            input: trimmed.to_string(),
        });
    }

    Ok(parsed.into())
}

/// Parses and validates an external `https:` URL, returning its canonical normalized form.
///
/// Leading and trailing whitespace is trimmed prior to parsing with `url::Url::parse`.
/// Only the `https` scheme with a non-empty host is accepted.
///
/// # Errors
///
/// Returns [`LinkError::Empty`] for empty or whitespace-only input, [`LinkError::InvalidUrl`]
/// for malformed or relative inputs, [`LinkError::UnsupportedScheme`] for any scheme other
/// than `https`, or [`LinkError::MissingHost`] when the parsed URL lacks a host.
pub fn validate_https_url(raw: &str) -> Result<String, LinkError> {
    let (trimmed, parsed) = parse_trimmed_url(raw)?;

    if parsed.scheme() != "https" {
        return Err(LinkError::UnsupportedScheme {
            scheme: parsed.scheme().to_string(),
            input: trimmed.to_string(),
        });
    }

    finalize_https_url(trimmed, parsed)
}

/// Classifies a URI into a safe external `https:` URL or a resolved local `file:` path.
///
/// `https:` links are canonicalized and must include a non-empty host. `file:` links are
/// resolved via `url::Url::to_file_path()` (handling percent-decoding, `localhost`,
/// query/fragment stripping, Windows drive letters, and Windows UNC paths) while rejecting
/// empty and root-only paths on all platforms. All other schemes and relative inputs are
/// rejected.
///
/// # Errors
///
/// Returns [`LinkError::Empty`] for empty or whitespace-only input, [`LinkError::InvalidUrl`]
/// for malformed or relative inputs, [`LinkError::UnsupportedScheme`] for schemes other than
/// `https` and `file`, [`LinkError::MissingHost`] for hostless `https:` URLs, or
/// [`LinkError::InvalidFilePath`] for empty, root-only, or unresolvable `file:` URIs.
pub fn classify_safe_link(raw: &str) -> Result<SafeLinkTarget, LinkError> {
    let (trimmed, parsed) = parse_trimmed_url(raw)?;

    match parsed.scheme() {
        "https" => finalize_https_url(trimmed, parsed).map(SafeLinkTarget::Https),
        "file" => {
            let Ok(path) = parsed.to_file_path() else {
                return Err(LinkError::InvalidFilePath {
                    input: trimmed.to_string(),
                });
            };
            if path.as_os_str().is_empty() || path == Path::new("/") || path.parent().is_none() {
                return Err(LinkError::InvalidFilePath {
                    input: trimmed.to_string(),
                });
            }
            Ok(SafeLinkTarget::File(path))
        }
        other => Err(LinkError::UnsupportedScheme {
            scheme: other.to_string(),
            input: trimmed.to_string(),
        }),
    }
}

// ============================================================================
// Curated Articles
// ============================================================================

/// Semantic category for a curated Fallout 4 modding or support resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArticleCategory {
    /// Setup, installation, or patching guide.
    Guide,
    /// Fallout 4 mod page.
    Mod,
    /// Source code repository.
    Source,
    /// Modding or configuration utility.
    Tool,
}

impl ArticleCategory {
    /// Returns the title-case display label for this category.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Guide => "Guide",
            Self::Mod => "Mod",
            Self::Source => "Source",
            Self::Tool => "Tool",
        }
    }
}

/// One curated Fallout 4 modding or support resource link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CuratedArticle {
    /// Short display title for the resource link.
    pub title: &'static str,
    /// Validated HTTPS URL for the resource.
    pub url: &'static str,
    /// Host domain of the resource URL.
    pub host: &'static str,
    /// Semantic category of the resource.
    pub category: ArticleCategory,
    /// Concise human-readable description of the resource.
    pub description: &'static str,
}

/// Curated Fallout 4 modding and support resource links in canonical 3x3 row-major order.
pub const CURATED_ARTICLES: [CuratedArticle; 9] = [
    CuratedArticle {
        title: "BUFFOUT 4 INSTALLATION",
        url: "https://www.nexusmods.com/fallout4/articles/3115",
        host: "www.nexusmods.com",
        category: ArticleCategory::Guide,
        description: "Step-by-step Buffout 4 installation and crash-logging setup.",
    },
    CuratedArticle {
        title: "FALLOUT 4 SETUP TIPS",
        url: "https://www.nexusmods.com/fallout4/articles/4141",
        host: "www.nexusmods.com",
        category: ArticleCategory::Guide,
        description: "Stability, INI configuration, and modding hygiene tips for Fallout 4.",
    },
    CuratedArticle {
        title: "IMPORTANT PATCHES LIST",
        url: "https://www.nexusmods.com/fallout4/articles/3769",
        host: "www.nexusmods.com",
        category: ArticleCategory::Guide,
        description: "Curated list of high-impact engine fixes and compatibility patches.",
    },
    CuratedArticle {
        title: "BUFFOUT 4 NEXUS",
        url: "https://www.nexusmods.com/fallout4/mods/47359",
        host: "www.nexusmods.com",
        category: ArticleCategory::Mod,
        description: "Buffout 4 engine fixes and crash log generator on Nexus Mods.",
    },
    CuratedArticle {
        title: "CLASSIC NEXUS",
        url: "https://www.nexusmods.com/fallout4/mods/56255",
        host: "www.nexusmods.com",
        category: ArticleCategory::Mod,
        description: "CLASSIC release page, changelog, and community posts on Nexus Mods.",
    },
    CuratedArticle {
        title: "CLASSIC GITHUB",
        url: "https://github.com/evildarkarchon/CLASSIC-Fallout4",
        host: "github.com",
        category: ArticleCategory::Source,
        description: "CLASSIC source repository, issue tracker, and release downloads.",
    },
    CuratedArticle {
        title: "DDS TEXTURE SCANNER",
        url: "https://www.nexusmods.com/fallout4/mods/71588",
        host: "www.nexusmods.com",
        category: ArticleCategory::Tool,
        description: "Scan Fallout 4 texture archives for malformed or oversized DDS files.",
    },
    CuratedArticle {
        title: "BETHINI PIE",
        url: "https://www.nexusmods.com/site/mods/631",
        host: "www.nexusmods.com",
        category: ArticleCategory::Tool,
        description: "Safe INI configuration manager with Papyrus logging presets.",
    },
    CuratedArticle {
        title: "WRYE BASH",
        url: "https://www.nexusmods.com/fallout4/mods/20032",
        host: "www.nexusmods.com",
        category: ArticleCategory::Tool,
        description: "Plugin management and Bashed Patch builder for Fallout 4.",
    },
];

/// Return the curated Fallout 4 modding and support articles in canonical order.
#[must_use]
pub const fn curated_articles() -> &'static [CuratedArticle; 9] {
    &CURATED_ARTICLES
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
