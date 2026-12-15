//! `Articles` workspace Display Layout: clean 3×3 card grid of the 9 curated Fallout 4
//! modding/support links sourced directly from `classic-web-core::CuratedArticle`.
//!
//! Zero URLs are duplicated in this module — every link target and host domain is derived
//! directly from [`classic_web_core::curated_articles`].

use classic_web_core::{CuratedArticle, curated_articles, extract_domain};
use iced::widget::{Column, Row, Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};

use crate::theme::{self, palette};

/// Presentation-only metadata layered onto each `CuratedArticle` entry (zero URLs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ArticlePresentationMeta {
    category: &'static str,
    description: &'static str,
}

fn article_presentation(index: usize) -> ArticlePresentationMeta {
    match index {
        0 => ArticlePresentationMeta {
            category: "GUIDE",
            description: "Step-by-step Buffout 4 installation and crash-logging setup.",
        },
        1 => ArticlePresentationMeta {
            category: "GUIDE",
            description: "Stability, INI configuration, and modding hygiene tips for Fallout 4.",
        },
        2 => ArticlePresentationMeta {
            category: "GUIDE",
            description: "Curated list of high-impact engine fixes and compatibility patches.",
        },
        3 => ArticlePresentationMeta {
            category: "MOD",
            description: "Buffout 4 engine fixes and crash log generator on Nexus Mods.",
        },
        4 => ArticlePresentationMeta {
            category: "MOD",
            description: "CLASSIC release page, changelog, and community posts on Nexus Mods.",
        },
        5 => ArticlePresentationMeta {
            category: "SOURCE",
            description: "CLASSIC source repository, issue tracker, and release downloads.",
        },
        6 => ArticlePresentationMeta {
            category: "TOOL",
            description: "Scan Fallout 4 texture archives for malformed or oversized DDS files.",
        },
        7 => ArticlePresentationMeta {
            category: "TOOL",
            description: "Safe INI configuration manager with Papyrus logging presets.",
        },
        8 => ArticlePresentationMeta {
            category: "TOOL",
            description: "Plugin management and Bashed Patch builder for Fallout 4.",
        },
        _ => ArticlePresentationMeta {
            category: "LINK",
            description: "External Fallout 4 modding resource.",
        },
    }
}

/// Renders the complete `Articles` workspace (`3×3` grid over `classic-web-core::curated_articles`).
///
/// Clicking any card invokes `on_open_url` with the article's canonical URL string.
pub fn view<'a, M: Clone + 'a>(on_open_url: impl Fn(String) -> M + Copy + 'a) -> Element<'a, M> {
    let articles = curated_articles();

    let page_header = column![
        text("Curated Articles")
            .font(theme::INTER_BOLD)
            .size(20)
            .color(palette::TEXT_PRIMARY),
        text(
            "Curated Fallout 4 modding guides, essential patches, and recommended community tools."
        )
        .font(theme::INTER)
        .size(12)
        .color(palette::TEXT_SECONDARY),
    ]
    .spacing(2)
    .width(Length::Fill);

    let mut grid = Column::new().spacing(14).width(Length::Fill);
    for (row_idx, chunk) in articles.chunks(3).enumerate() {
        let mut grid_row = Row::new().spacing(14).width(Length::Fill);
        for (col_idx, article) in chunk.iter().enumerate() {
            let index = row_idx * 3 + col_idx;
            grid_row = grid_row.push(view_article_card(index, *article, on_open_url));
        }
        grid = grid.push(grid_row);
    }

    column![
        page_header,
        scrollable(grid).width(Length::Fill).height(Length::Fill),
    ]
    .spacing(16)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// One clickable curated-article card inside the 3×3 grid.
fn view_article_card<'a, M: Clone + 'a>(
    index: usize,
    article: CuratedArticle,
    on_open_url: impl Fn(String) -> M,
) -> Element<'a, M> {
    let meta = article_presentation(index);
    let domain = extract_domain(article.url).unwrap_or_else(|_| "external".to_string());

    let category_badge = container(
        text(meta.category)
            .font(theme::INTER_BOLD)
            .size(10)
            .color(palette::ACCENT_LINK),
    )
    .padding([2, 7])
    .style(theme::badge_container);

    let top_row = row![
        category_badge,
        Space::new().width(Length::Fill),
        text("Open ↗")
            .font(theme::INTER_BOLD)
            .size(11)
            .color(palette::ACCENT_LINK),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let content = column![
        top_row,
        text(article.title)
            .font(theme::INTER_BOLD)
            .size(14)
            .color(palette::TEXT_PRIMARY),
        text(meta.description)
            .font(theme::INTER)
            .size(12)
            .color(palette::TEXT_SECONDARY),
        Space::new().height(Length::Fixed(6.0)),
        text(domain)
            .font(theme::MONOSPACE)
            .size(11)
            .color(palette::TEXT_MUTED),
    ]
    .spacing(8)
    .width(Length::Fill);

    button(content)
        .width(Length::FillPortion(1))
        .padding(16)
        .style(theme::article_card_button)
        .on_press(on_open_url(article.url.to_string()))
        .into()
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
