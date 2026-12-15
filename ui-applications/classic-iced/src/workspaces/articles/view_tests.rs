use super::*;

#[test]
fn articles_source_contains_zero_hardcoded_urls_and_covers_all_nine_core_entries() {
    let source = include_str!("view.rs");
    assert!(
        !source.contains("https://") && !source.contains("http://"),
        "workspaces/articles/view.rs must source all URLs strictly from classic-web-core::CuratedArticle"
    );

    let articles = curated_articles();
    assert_eq!(articles.len(), 9);
    for (idx, article) in articles.iter().enumerate() {
        let meta = article_presentation(idx);
        assert!(!meta.category.is_empty());
        assert!(!meta.description.is_empty());
        assert!(
            extract_domain(article.url).is_ok(),
            "core curated article `{}` must have a valid domain",
            article.title
        );
    }

    // Smoke-check that the generic callback signature constructs an Element cleanly.
    let _element: Element<'_, String> = view(|url| url);
}
