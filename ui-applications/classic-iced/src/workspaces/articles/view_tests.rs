use classic_web_core::validate_https_url;

use super::*;

/// Verifies `articles/view.rs` holds zero hardcoded URLs and consumes all 9 enriched
/// `CuratedArticle` entries directly from `classic-web-core`.
#[test]
fn articles_source_contains_zero_hardcoded_urls_and_covers_all_nine_core_entries() {
    let source = include_str!("view.rs");
    assert!(
        !source.contains("https://") && !source.contains("http://"),
        "workspaces/articles/view.rs must source all URLs strictly from classic-web-core::CuratedArticle"
    );

    let articles = curated_articles();
    assert_eq!(articles.len(), 9);
    for article in articles {
        assert!(!article.category.label().is_empty());
        assert!(!article.description.is_empty());
        assert!(!article.host.is_empty());
        assert!(
            validate_https_url(article.url).is_ok(),
            "core curated article `{}` must have a valid HTTPS URL",
            article.title
        );
    }

    // Smoke-check that the generic callback signature constructs an Element cleanly.
    let _element: Element<'_, String> = view(|url| url);
}
