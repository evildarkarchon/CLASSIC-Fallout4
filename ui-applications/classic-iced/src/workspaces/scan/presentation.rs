//! ADR-0007 Display Content -> Iced Display Layout renderer.
//!
//! Renders `classic_scan_presentation`'s [`DisplayLine`]s verbatim in segment order:
//! - Never reorders segments within a line.
//! - Never calls `Vocabulary::label()` for labels already supplied in [`DisplaySegment::Label`].
//! - Never re-decides [`DisplaySegment::Count`] pluralization (`"{value} {noun}"`).
//! - Renders [`DisplaySegment::Path`] as a clickable `file:` link paired with an inline
//!   **`Copy Path`** button via caller-supplied message constructors.

use std::path::PathBuf;

use classic_scan_presentation::{
    DisplayLine, DisplaySegment, DisplaySeverity, format_segments_plain,
};
use iced::widget::{Column, Row, button, text};
use iced::{Alignment, Color, Element, Length};

use crate::theme::{self, palette};

/// Maps a core [`DisplaySeverity`] to its Variant A — Command Workbench foreground color.
#[must_use]
pub const fn severity_color(severity: DisplaySeverity) -> Color {
    match severity {
        DisplaySeverity::Info => palette::TEXT_SECONDARY,
        DisplaySeverity::Notice => palette::ACCENT_LINK,
        DisplaySeverity::Warning => palette::SEVERITY_WARN,
        DisplaySeverity::Failure => palette::SEVERITY_DANGER,
        DisplaySeverity::Success => palette::ACCENT_PRIMARY,
    }
}

/// Renders a sequence of [`DisplayLine`]s as an Iced [`Column`], turning every
/// [`DisplaySegment::Path`] into a clickable `file:` link paired with an inline **`Copy Path`**
/// button while preserving core's exact segment order.
pub fn view_display_lines<'a, M>(
    lines: &'a [DisplayLine],
    on_open_path: impl Fn(PathBuf) -> M + Copy + 'a,
    on_copy_path: impl Fn(String, String) -> M + Copy + 'a,
) -> Element<'a, M>
where
    M: Clone + 'a,
{
    let mut col = Column::new().spacing(6).width(Length::Fill);
    for line in lines {
        col = col.push(view_display_line(line, on_open_path, on_copy_path));
    }
    col.into()
}

/// Renders one [`DisplayLine`] verbatim.
pub fn view_display_line<'a, M>(
    line: &'a DisplayLine,
    on_open_path: impl Fn(PathBuf) -> M + Copy + 'a,
    on_copy_path: impl Fn(String, String) -> M + Copy + 'a,
) -> Element<'a, M>
where
    M: Clone + 'a,
{
    let color = severity_color(line.severity);
    let has_path = line
        .segments
        .iter()
        .any(|seg| matches!(seg, DisplaySegment::Path(_)));

    if !has_path {
        return text(line.plain_text())
            .font(theme::INTER)
            .size(12)
            .color(color)
            .into();
    }

    // Group contiguous non-path segments around each Path segment so reading order is strictly
    // preserved and every path is both clickable (`on_open_path`) and copyable (`on_copy_path`).
    let mut children: Vec<Element<'a, M>> = Vec::new();
    let mut run_start: Option<usize> = None;

    let flush_text = |items: &mut Vec<Element<'a, M>>, start: &mut Option<usize>, end: usize| {
        if let Some(from) = start.take() {
            let chunk = format_segments_plain(&line.segments[from..end]);
            if !chunk.is_empty() {
                items.push(text(chunk).font(theme::INTER).size(12).color(color).into());
            }
        }
    };

    for (index, segment) in line.segments.iter().enumerate() {
        match segment {
            DisplaySegment::Path(path) => {
                flush_text(&mut children, &mut run_start, index);
                let path_str = path.display().to_string();
                let open_link = button(text(path_str.clone()).font(theme::MONOSPACE).size(11))
                    .padding([1, 2])
                    .style(theme::link_button)
                    .on_press(on_open_path(path.clone()));
                let copy_btn = button(text("Copy Path").font(theme::INTER).size(10))
                    .padding([2, 6])
                    .style(theme::secondary_button)
                    .on_press(on_copy_path("Path".to_string(), path_str));
                children.push(open_link.into());
                children.push(copy_btn.into());
            }
            _ => {
                run_start.get_or_insert(index);
            }
        }
    }
    flush_text(&mut children, &mut run_start, line.segments.len());

    Row::with_children(children)
        .spacing(6)
        .align_y(Alignment::Center)
        .wrap()
        .into()
}

#[cfg(test)]
#[path = "presentation_tests.rs"]
mod tests;
