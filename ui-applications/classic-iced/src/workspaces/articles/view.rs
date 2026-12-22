//! `Articles` workspace Display Layout: clean 3×3 card grid of the 9 curated Fallout 4
//! modding/support links sourced directly from `classic-web-core::CuratedArticle`.
//!
//! Zero URLs, descriptions, categories, or host domains are duplicated in this module — every
//! card reads its data directly from [`classic_web_core::curated_articles`].

use classic_web_core::{CuratedArticle, curated_articles};
use iced::widget::{Column, Row, Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};

use crate::theme::{self, palette};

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
    for chunk in articles.chunks(3) {
        let mut grid_row = Row::new().spacing(14).width(Length::Fill);
        for article in chunk {
            grid_row = grid_row.push(view_article_card(*article, on_open_url));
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
    article: CuratedArticle,
    on_open_url: impl Fn(String) -> M,
) -> Element<'a, M> {
    let category_badge = container(
        text(article.category.label().to_ascii_uppercase())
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
        text(article.description)
            .font(theme::INTER)
            .size(12)
            .color(palette::TEXT_SECONDARY),
        Space::new().height(Length::Fixed(6.0)),
        text(article.host)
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
