use std::collections::HashSet;

use url::Url;

use super::*;

/// Verifies every `ArticleCategory` variant returns its canonical title-case display label.
#[test]
fn article_category_labels_match_canonical_names() {
    assert_eq!(ArticleCategory::Guide.label(), "Guide");
    assert_eq!(ArticleCategory::Mod.label(), "Mod");
    assert_eq!(ArticleCategory::Source.label(), "Source");
    assert_eq!(ArticleCategory::Tool.label(), "Tool");
}

/// Verifies all 9 curated articles keep canonical 3x3 row-major order, unique HTTPS URLs,
/// non-empty metadata, and static `host` strings matching parsed URL hosts.
#[test]
fn curated_articles_preserve_canonical_order_and_metadata_invariants() {
    let articles = curated_articles();
    assert_eq!(articles, &CURATED_ARTICLES);
    assert_eq!(articles.len(), 9);

    let expected_titles_and_categories = [
        ("BUFFOUT 4 INSTALLATION", ArticleCategory::Guide),
        ("FALLOUT 4 SETUP TIPS", ArticleCategory::Guide),
        ("IMPORTANT PATCHES LIST", ArticleCategory::Guide),
        ("BUFFOUT 4 NEXUS", ArticleCategory::Mod),
        ("CLASSIC NEXUS", ArticleCategory::Mod),
        ("CLASSIC GITHUB", ArticleCategory::Source),
        ("DDS TEXTURE SCANNER", ArticleCategory::Tool),
        ("BETHINI PIE", ArticleCategory::Tool),
        ("WRYE BASH", ArticleCategory::Tool),
    ];

    let mut seen_urls = HashSet::new();
    for (article, (expected_title, expected_category)) in
        articles.iter().zip(expected_titles_and_categories)
    {
        assert_eq!(article.title, expected_title);
        assert_eq!(article.category, expected_category);
        assert!(!article.category.label().is_empty());
        assert!(!article.description.trim().is_empty());
        assert!(!article.host.trim().is_empty());

        let parsed = Url::parse(article.url)
            .unwrap_or_else(|err| panic!("curated URL `{}` failed to parse: {err}", article.url));
        assert_eq!(parsed.scheme(), "https");
        assert_eq!(
            parsed.host_str(),
            Some(article.host),
            "static host `{}` must match parsed host for `{}`",
            article.host,
            article.title
        );
        assert!(
            seen_urls.insert(article.url),
            "duplicate curated URL detected: `{}`",
            article.url
        );
    }
}

/// Verifies every curated article URL is already in canonical normalized HTTPS form.
#[test]
fn curated_article_urls_pass_validate_https_url_without_mutation() {
    for article in curated_articles() {
        assert_eq!(
            validate_https_url(article.url),
            Ok(article.url.to_string()),
            "curated article `{}` URL must be canonical HTTPS",
            article.title
        );
    }
}

/// Verifies `validate_https_url` trims whitespace, canonicalizes mixed-case schemes/hosts,
/// and accepts valid HTTPS URLs with paths, ports, queries, and fragments.
#[test]
fn validate_https_url_accepts_and_canonicalizes_valid_https_urls() {
    assert_eq!(
        validate_https_url("https://github.com/evildarkarchon/CLASSIC-Fallout4"),
        Ok("https://github.com/evildarkarchon/CLASSIC-Fallout4".to_string())
    );
    assert_eq!(
        validate_https_url("  HTTPS://rsms.me/inter/  "),
        Ok("https://rsms.me/inter/".to_string())
    );
    assert_eq!(
        validate_https_url("  HtTpS://WWW.NexusMods.com/fallout4/mods/56255?tab=files#top  "),
        Ok("https://www.nexusmods.com/fallout4/mods/56255?tab=files#top".to_string())
    );
}

/// Verifies `validate_https_url` rejects empty inputs, malformed URLs, missing hosts,
/// relative paths, and all non-HTTPS schemes with typed `LinkError` variants.
#[test]
fn validate_https_url_rejects_empty_malformed_and_non_https_inputs() {
    assert_eq!(validate_https_url(""), Err(LinkError::Empty));
    assert_eq!(validate_https_url("   \t\n "), Err(LinkError::Empty));

    for invalid in ["https://", "not a url", "relative/path.md", "://missing"] {
        assert!(
            matches!(
                validate_https_url(invalid),
                Err(LinkError::InvalidUrl { .. })
            ),
            "expected InvalidUrl for `{invalid}`, got {:?}",
            validate_https_url(invalid)
        );
    }

    for unsupported in [
        "http://example.com",
        "ftp://example.com/file.zip",
        "file:///C:/Windows/System32/cmd.exe",
        "javascript:alert(1)",
        "mailto:user@example.com",
        "ms-msdt:/id/PCWDiagnostic",
        "data:text/html,<script>alert(1)</script>",
    ] {
        assert!(
            matches!(
                validate_https_url(unsupported),
                Err(LinkError::UnsupportedScheme { .. })
            ),
            "expected UnsupportedScheme for `{unsupported}`, got {:?}",
            validate_https_url(unsupported)
        );
    }
}

/// Verifies `classify_safe_link` accepts and canonicalizes `https:` links.
#[test]
fn classify_safe_link_accepts_and_canonicalizes_https_links() {
    assert_eq!(
        classify_safe_link("https://www.nexusmods.com/fallout4"),
        Ok(SafeLinkTarget::Https(
            "https://www.nexusmods.com/fallout4".to_string()
        ))
    );
    assert_eq!(
        classify_safe_link("  HTTPS://github.com/evildarkarchon/CLASSIC-Fallout4  "),
        Ok(SafeLinkTarget::Https(
            "https://github.com/evildarkarchon/CLASSIC-Fallout4".to_string()
        ))
    );
}

/// Verifies `classify_safe_link` resolves valid `file:` URIs (percent-decoding, `localhost`,
/// query/fragment stripping, Windows drive letters, and Windows UNC paths) into `PathBuf`.
#[test]
fn classify_safe_link_resolves_valid_file_uris() {
    #[cfg(windows)]
    {
        assert_eq!(
            classify_safe_link("file:///C:/Users/Test%20User/crash-AUTOSCAN.md"),
            Ok(SafeLinkTarget::File(PathBuf::from(
                r"C:\Users\Test User\crash-AUTOSCAN.md"
            )))
        );
        assert_eq!(
            classify_safe_link("FILE://localhost/D:/Fallout%204/Logs/crash.log"),
            Ok(SafeLinkTarget::File(PathBuf::from(
                r"D:\Fallout 4\Logs\crash.log"
            )))
        );
        assert_eq!(
            classify_safe_link("file://fileserver/share/report.md"),
            Ok(SafeLinkTarget::File(PathBuf::from(
                r"\\fileserver\share\report.md"
            )))
        );
        assert_eq!(
            classify_safe_link(
                "  file:///C:/Users/Test%20User/crash-AUTOSCAN.md?line=42#summary  "
            ),
            Ok(SafeLinkTarget::File(PathBuf::from(
                r"C:\Users\Test User\crash-AUTOSCAN.md"
            )))
        );
    }

    #[cfg(not(windows))]
    {
        assert_eq!(
            classify_safe_link("file:///tmp/Test%20User/crash-AUTOSCAN.md"),
            Ok(SafeLinkTarget::File(PathBuf::from(
                "/tmp/Test User/crash-AUTOSCAN.md"
            )))
        );
        assert_eq!(
            classify_safe_link("FILE://localhost/var/log/Fallout%204/crash.log?line=42#summary"),
            Ok(SafeLinkTarget::File(PathBuf::from(
                "/var/log/Fallout 4/crash.log"
            )))
        );
    }
}

/// Verifies `classify_safe_link` rejects empty/root-only `file:` URIs, malformed or relative
/// inputs, and all schemes other than `https:` and `file:`.
#[test]
fn classify_safe_link_rejects_empty_root_file_and_unsafe_schemes() {
    assert_eq!(classify_safe_link(""), Err(LinkError::Empty));
    assert_eq!(classify_safe_link("   "), Err(LinkError::Empty));

    for invalid_file in [
        "file://",
        "file:///",
        "file://localhost/",
        "file://localhost",
    ] {
        assert!(
            matches!(
                classify_safe_link(invalid_file),
                Err(LinkError::InvalidFilePath { .. })
            ),
            "expected InvalidFilePath for `{invalid_file}`, got {:?}",
            classify_safe_link(invalid_file)
        );
    }

    #[cfg(windows)]
    {
        assert!(
            matches!(
                classify_safe_link("file:///C:/"),
                Err(LinkError::InvalidFilePath { .. })
            ),
            "expected InvalidFilePath for Windows drive root, got {:?}",
            classify_safe_link("file:///C:/")
        );
    }

    for invalid_url in ["https://", "relative/path.md", "not a url"] {
        assert!(
            matches!(
                classify_safe_link(invalid_url),
                Err(LinkError::InvalidUrl { .. })
            ),
            "expected InvalidUrl for `{invalid_url}`, got {:?}",
            classify_safe_link(invalid_url)
        );
    }

    for unsupported in [
        "http://example.com",
        "ftp://example.com/file.zip",
        "javascript:alert(1)",
        "mailto:user@example.com",
        "ms-msdt:/id/PCWDiagnostic",
        "data:text/html,<script>alert(1)</script>",
    ] {
        assert!(
            matches!(
                classify_safe_link(unsupported),
                Err(LinkError::UnsupportedScheme { .. })
            ),
            "expected UnsupportedScheme for `{unsupported}`, got {:?}",
            classify_safe_link(unsupported)
        );
    }
}
