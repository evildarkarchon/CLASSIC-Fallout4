//! Curated articles and safe-link classification bridge for CXX FFI.
//!
//! Thin adapter over [`classic_web_core`] exposing the curated Fallout 4 resource
//! table and safe URI classification for `classic-gui`.

use classic_web_core::{
    SafeLinkTarget, classify_safe_link as core_classify_safe_link,
    curated_articles as core_curated_articles,
};

fn curated_articles() -> Vec<ffi::CuratedArticleDto> {
    core_curated_articles()
        .iter()
        .map(|article| ffi::CuratedArticleDto {
            title: article.title.to_string(),
            url: article.url.to_string(),
            description: article.description.to_string(),
        })
        .collect()
}

fn classify_safe_link(uri: &str) -> ffi::ClassifiedLinkDto {
    match core_classify_safe_link(uri) {
        Ok(SafeLinkTarget::Https(url)) => ffi::ClassifiedLinkDto {
            kind: ffi::SafeLinkKind::Https,
            target: url,
            error: String::new(),
        },
        Ok(SafeLinkTarget::File(path)) => ffi::ClassifiedLinkDto {
            kind: ffi::SafeLinkKind::File,
            target: path.to_string_lossy().into_owned(),
            error: String::new(),
        },
        Err(err) => ffi::ClassifiedLinkDto {
            kind: ffi::SafeLinkKind::Rejected,
            target: String::new(),
            error: err.to_string(),
        },
    }
}

#[cxx::bridge(namespace = "classic::links")]
mod ffi {
    #[derive(Debug)]
    struct CuratedArticleDto {
        title: String,
        url: String,
        description: String,
    }

    #[derive(Debug)]
    #[repr(u8)]
    enum SafeLinkKind {
        Https = 0,
        File = 1,
        Rejected = 2,
    }

    #[derive(Debug)]
    struct ClassifiedLinkDto {
        kind: SafeLinkKind,
        target: String,
        error: String,
    }

    extern "Rust" {
        fn curated_articles() -> Vec<CuratedArticleDto>;
        fn classify_safe_link(uri: &str) -> ClassifiedLinkDto;
    }
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
