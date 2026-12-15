//! ADR-0007 Display Content -> Iced Display Layout renderer.
//!
//! Renders `classic_scan_presentation`'s [`DisplayLine`]s verbatim in segment order:
//! - Never reorders segments within a line.
//! - Never calls `Vocabulary::label()` for labels already supplied in [`DisplaySegment::Label`].
//! - Never re-decides [`DisplaySegment::Count`] pluralization (`"{value} {noun}"`).
//! - Renders [`DisplaySegment::Path`] as a clickable `file:` link paired with an inline
//!   **`Copy Path`** button via caller-supplied message constructors.

use std::path::PathBuf;

use classic_scan_presentation::{DisplayLine, DisplaySegment, DisplaySeverity};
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

/// Concatenates one [`DisplayLine`]'s segments in core's exact order into plain text.
#[must_use]
pub fn flatten_line(line: &DisplayLine, full_paths: bool) -> String {
    flatten_segments(&line.segments, full_paths)
}

/// Concatenates a bare slice of [`DisplaySegment`]s in core's exact order into plain text.
#[must_use]
pub fn flatten_segments(segments: &[DisplaySegment], full_paths: bool) -> String {
    segments
        .iter()
        .map(|segment| segment_text(segment, full_paths))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Flattens a slice of [`DisplayLine`]s into a multi-line plain-text block (for `Copy Summary`
/// and `Copy Details`).
#[must_use]
pub fn format_lines_plain(lines: &[DisplayLine]) -> String {
    lines
        .iter()
        .map(|line| flatten_line(line, true))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Collapses rendered event lines onto a single bottom-bar progress status row using filenames
/// for paths.
#[must_use]
pub fn format_event_status(lines: &[DisplayLine]) -> String {
    let joined = lines
        .iter()
        .map(|line| flatten_line(line, false))
        .collect::<Vec<_>>()
        .join(" - ");
    sentence_case(&joined)
}

/// Extracts the leading single-row headline from a rendered result or failure for the bottom bar.
#[must_use]
pub fn format_headline(lines: &[DisplayLine]) -> String {
    lines
        .first()
        .map(|line| sentence_case(&flatten_line(line, false)))
        .unwrap_or_default()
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
        let content = flatten_line(line, true);
        return text(content)
            .font(theme::INTER)
            .size(12)
            .color(color)
            .into();
    }

    // Group contiguous non-path segments around each Path segment so reading order is strictly
    // preserved and every path is both clickable (`on_open_path`) and copyable (`on_copy_path`).
    let mut children: Vec<Element<'a, M>> = Vec::new();
    let mut text_run: Vec<String> = Vec::new();

    let flush_text = |items: &mut Vec<Element<'a, M>>, run: &mut Vec<String>| {
        if !run.is_empty() {
            let chunk = run.join(" ");
            run.clear();
            items.push(text(chunk).font(theme::INTER).size(12).color(color).into());
        }
    };

    for segment in &line.segments {
        match segment {
            DisplaySegment::Path(path) => {
                flush_text(&mut children, &mut text_run);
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
            other => {
                text_run.push(segment_text(other, true));
            }
        }
    }
    flush_text(&mut children, &mut text_run);

    Row::with_children(children)
        .spacing(6)
        .align_y(Alignment::Center)
        .wrap()
        .into()
}

fn segment_text(segment: &DisplaySegment, full_paths: bool) -> String {
    match segment {
        DisplaySegment::Text(text) | DisplaySegment::Label(text) => (*text).to_string(),
        DisplaySegment::Count { value, noun } => format!("{value} {noun}"),
        DisplaySegment::Path(path) => {
            if full_paths {
                path.display().to_string()
            } else {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| path.display().to_string())
            }
        }
        DisplaySegment::Name(name) | DisplaySegment::Emphasis(name) => name.clone(),
    }
}

fn sentence_case(input: &str) -> String {
    let mut chars = input.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(input.len());
    out.extend(first.to_uppercase());
    out.push_str(chars.as_str());
    out
}

#[cfg(test)]
#[path = "presentation_tests.rs"]
mod tests;
