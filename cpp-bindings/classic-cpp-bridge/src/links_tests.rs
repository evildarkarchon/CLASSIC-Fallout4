use std::path::PathBuf;

use super::*;

/// Verifies `curated_articles` projects all 9 curated Fallout 4 articles with non-empty titles,
/// HTTPS URLs, and descriptions in canonical 3x3 row-major order.
#[test]
fn curated_articles_projects_all_nine_entries_with_descriptions() {
    let articles = curated_articles();
    assert_eq!(articles.len(), 9);

    assert_eq!(articles[0].title, "BUFFOUT 4 INSTALLATION");
    assert_eq!(
        articles[0].url,
        "https://www.nexusmods.com/fallout4/articles/3115"
    );
    assert_eq!(
        articles[0].description,
        "Step-by-step Buffout 4 installation and crash-logging setup."
    );

    assert_eq!(articles[5].title, "CLASSIC GITHUB");
    assert_eq!(
        articles[5].url,
        "https://github.com/evildarkarchon/CLASSIC-Fallout4"
    );
    assert_eq!(
        articles[5].description,
        "CLASSIC source repository, issue tracker, and release downloads."
    );

    assert_eq!(articles[8].title, "WRYE BASH");
    assert_eq!(
        articles[8].url,
        "https://www.nexusmods.com/fallout4/mods/20032"
    );
    assert_eq!(
        articles[8].description,
        "Plugin management and Bashed Patch builder for Fallout 4."
    );

    for article in &articles {
        assert!(!article.title.trim().is_empty());
        assert!(article.url.starts_with("https://"));
        assert!(!article.description.trim().is_empty());
    }
}

/// Verifies `classify_safe_link` projects canonicalized `https:` URLs to `SafeLinkKind::Https`.
#[test]
fn classify_safe_link_projects_https_targets() {
    let result = classify_safe_link("  HTTPS://GitHub.com/evildarkarchon/CLASSIC-Fallout4  ");
    assert_eq!(result.kind, ffi::SafeLinkKind::Https);
    assert_eq!(
        result.target,
        "https://github.com/evildarkarchon/CLASSIC-Fallout4"
    );
    assert!(result.error.is_empty());
}

/// Verifies `classify_safe_link` projects valid `file:` URIs to `SafeLinkKind::File` local paths.
#[test]
fn classify_safe_link_projects_file_targets() {
    let result = classify_safe_link("file:///C:/Users/Test%20User/crash-AUTOSCAN.md#summary");
    assert_eq!(result.kind, ffi::SafeLinkKind::File);
    assert_eq!(
        PathBuf::from(&result.target),
        PathBuf::from(r"C:\Users\Test User\crash-AUTOSCAN.md")
    );
    assert!(result.error.is_empty());
}

/// Verifies `classify_safe_link` projects unsafe schemes, malformed inputs, and root-only `file:`
/// URIs to `SafeLinkKind::Rejected` with an empty target and a non-empty error message.
#[test]
fn classify_safe_link_projects_rejected_links() {
    for rejected in [
        "",
        "   ",
        "http://www.nexusmods.com/fallout4/mods/56255",
        "javascript:alert(1)",
        "ms-msdt:/id PCWDiagnostic",
        "mailto:test@example.com",
        "relative/report.md",
        "file:///",
        "file:///C:/",
    ] {
        let result = classify_safe_link(rejected);
        assert_eq!(
            result.kind,
            ffi::SafeLinkKind::Rejected,
            "expected rejection for `{rejected}`"
        );
        assert!(
            result.target.is_empty(),
            "rejected `{rejected}` must leave target empty"
        );
        assert!(
            !result.error.trim().is_empty(),
            "rejected `{rejected}` must populate error"
        );
    }
}
