//! `Results` workspace Display Layout: resizable split pane (`20..=60%`), searchable newest-first
//! `*-AUTOSCAN.md` list with `NEW` badges, top metadata/toolbar band (`Copy Path`, `Copy All`,
//! zoom `80..=200%`, `"Rendering…"` status), and custom `iced::widget::markdown::Viewer` with
//! explicit `Inter` typography, bold headings, and hover `Copy` buttons on fenced code blocks.

use classic_scanlog_core::report_discovery::DiscoveredReport;
use iced::widget::{
    Column, Id, Space, button, column, container, hover, markdown, rich_text, row, rule,
    scrollable, text, text_input,
};
use iced::{Alignment, Element, Length, Pixels, border, padding};

use crate::message::Message;
use crate::state::results::{
    DEFAULT_RESULTS_ZOOM_PERCENT, MAX_RESULTS_ZOOM_PERCENT, MIN_RESULTS_ZOOM_PERCENT,
    ReportViewerState, ResultsState, clamp_zoom_percent, format_file_size, format_report_timestamp,
    normalized_path_key,
};
use crate::state::shell::ShellState;
use crate::theme::{self, palette};
use crate::widgets::split_pane::split_pane;

/// Stable widget ID for the Results search filter input (focused by `Ctrl+F`).
pub const RESULTS_SEARCH_INPUT_ID: &str = "results-search-input";

/// Base prose pixel size at `100%` zoom.
const BASE_MARKDOWN_TEXT_PX: f32 = 14.0;

/// Builds [`markdown::Settings`] with explicit bundled `Inter` font, Command Workbench colors,
/// and zoom scaling (`80..=200%`).
#[must_use]
pub fn markdown_settings(zoom_percent: u16) -> markdown::Settings {
    let clamped = clamp_zoom_percent(zoom_percent);
    let scale = f32::from(clamped) / 100.0;
    let base = BASE_MARKDOWN_TEXT_PX * scale;

    let style = markdown::Style {
        font: theme::INTER,
        inline_code_highlight: markdown::Highlight {
            background: palette::BG_INPUT.into(),
            border: border::rounded(4),
        },
        inline_code_padding: padding::left(3).right(3),
        inline_code_color: palette::TEXT_PRIMARY,
        inline_code_font: theme::MONOSPACE,
        code_block_font: theme::MONOSPACE,
        link_color: palette::ACCENT_LINK,
    };

    markdown::Settings {
        text_size: Pixels(base),
        h1_size: Pixels(base * 1.75),
        h2_size: Pixels(base * 1.45),
        h3_size: Pixels(base * 1.25),
        h4_size: Pixels(base * 1.1),
        h5_size: Pixels(base),
        h6_size: Pixels(base),
        code_size: Pixels((base * 0.9).max(10.0)),
        spacing: Pixels(base * 0.75),
        style,
    }
}

/// Custom `iced::widget::markdown::Viewer` providing bold `Inter` headings, Command Workbench
/// rules, verbatim link click forwarding, and a hover **`Copy`** button on fenced code blocks.
struct ClassicMarkdownViewer;

impl<'a> markdown::Viewer<'a, Message> for ClassicMarkdownViewer {
    fn on_link_click(url: markdown::Uri) -> Message {
        Message::ResultsLinkClicked(url)
    }

    fn heading(
        &self,
        settings: markdown::Settings,
        level: &'a markdown::HeadingLevel,
        text: &'a markdown::Text,
        index: usize,
    ) -> Element<'a, Message> {
        let mut heading_style = settings.style;
        heading_style.font = theme::INTER_BOLD;
        markdown::heading(
            markdown::Settings {
                style: heading_style,
                ..settings
            },
            level,
            text,
            index,
            Self::on_link_click,
        )
    }

    fn code_block(
        &self,
        settings: markdown::Settings,
        language: Option<&'a str>,
        code: &'a str,
        lines: &'a [markdown::Text],
    ) -> Element<'a, Message> {
        let code_lines = column(lines.iter().map(|line| {
            rich_text(line.spans(settings.style))
                .on_link_click(Self::on_link_click)
                .font(settings.style.code_block_font)
                .size(settings.code_size)
                .into()
        }))
        .spacing(2);

        let mut block_col = Column::new().spacing(4).width(Length::Fill);
        if let Some(lang) = language.filter(|l| !l.trim().is_empty()) {
            block_col = block_col.push(
                text(lang)
                    .font(theme::MONOSPACE)
                    .size(10)
                    .color(palette::TEXT_MUTED),
            );
        }
        block_col = block_col.push(scrollable(container(code_lines).padding([4, 2])).direction(
            scrollable::Direction::Horizontal(
                scrollable::Scrollbar::default().width(6).scroller_width(6),
            ),
        ));

        let base = container(block_col)
            .width(Length::Fill)
            .padding(12)
            .style(theme::inset_code_container);

        let copy_overlay = container(
            button(text("Copy").font(theme::INTER_BOLD).size(11))
                .padding([3, 10])
                .style(theme::pill_button)
                .on_press(Message::CopyToClipboard {
                    label: "Code Block".to_string(),
                    text: code.to_string(),
                }),
        )
        .width(Length::Fill)
        .align_x(Alignment::End)
        .padding([6, 8]);

        hover(base, copy_overlay)
    }

    fn rule(&self, _settings: markdown::Settings) -> Element<'a, Message> {
        rule::horizontal(1).style(theme::subtle_rule).into()
    }
}

/// Renders the complete `Results` workspace inside the persistent Command Workbench shell.
pub fn view_results_workspace<'a>(
    shell: &'a ShellState,
    results: &'a ResultsState,
) -> Element<'a, Message> {
    let left_pane = view_report_list_pane(results);
    let right_pane = view_report_viewer_pane(shell, results);

    split_pane(
        left_pane,
        right_pane,
        results.list_width_percent,
        Message::ResultsSplitResized,
    )
}

/// Left split pane: header, `Ctrl+F` search filter, `Refresh` / `Open Folder` / `Delete` toolbar,
/// and newest-first `*-AUTOSCAN.md` list.
fn view_report_list_pane(results: &ResultsState) -> Element<'_, Message> {
    let filtered = results.filtered_reports();
    let total = results.reports.len();
    let count_label = if results.search_query.trim().is_empty() {
        format!("{total}")
    } else {
        format!("{}/{total}", filtered.len())
    };

    let header = row![
        text("Results Viewer")
            .font(theme::INTER_BOLD)
            .size(16)
            .color(palette::TEXT_PRIMARY),
        Space::new().width(Length::Fill),
        container(
            text(count_label)
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::TEXT_SECONDARY),
        )
        .padding([2, 7])
        .style(theme::badge_container),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let search_input = text_input("Filter reports… (Ctrl+F)", &results.search_query)
        .id(Id::new(RESULTS_SEARCH_INPUT_ID))
        .font(theme::INTER)
        .size(12)
        .padding([6, 10])
        .width(Length::Fill)
        .style(theme::workbench_text_input(false))
        .on_input(Message::ResultsSearchChanged);

    let mut search_row = row![search_input]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill);
    if !results.search_query.is_empty() {
        search_row = search_row.push(
            button(text("×").font(theme::INTER_BOLD).size(12))
                .padding([5, 9])
                .style(theme::secondary_button)
                .on_press(Message::ResultsClearSearch),
        );
    }

    let has_selection = results.selected_path.is_some();
    let mut delete_btn = button(text("Delete").font(theme::INTER_BOLD).size(11))
        .padding([5, 10])
        .style(theme::danger_button);
    if has_selection {
        delete_btn = delete_btn.on_press(Message::ResultsRequestDelete);
    }

    let toolbar = row![
        button(text("Refresh").font(theme::INTER).size(11))
            .padding([5, 10])
            .style(theme::secondary_button)
            .on_press(Message::ResultsRefresh),
        button(text("Open Folder").font(theme::INTER).size(11))
            .padding([5, 10])
            .style(theme::secondary_button)
            .on_press(Message::ResultsOpenFolder),
        Space::new().width(Length::Fill),
        delete_btn,
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let selected_key = results.selected_path.as_deref().map(normalized_path_key);

    let list_body: Element<'_, Message> = if results.reports.is_empty() {
        container(
            column![
                text("No Autoscan Reports found")
                    .font(theme::INTER_BOLD)
                    .size(13)
                    .color(palette::TEXT_PRIMARY),
                text("Run a Crash Log Scan Run or Game Files scan to generate reports.")
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::TEXT_MUTED),
            ]
            .spacing(6),
        )
        .width(Length::Fill)
        .padding(14)
        .into()
    } else if filtered.is_empty() {
        container(
            column![
                text(format!(
                    "No reports match \"{}\"",
                    results.search_query.trim()
                ))
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
                button(text("Clear Filter").font(theme::INTER_BOLD).size(11))
                    .padding([4, 10])
                    .style(theme::secondary_button)
                    .on_press(Message::ResultsClearSearch),
            ]
            .spacing(8),
        )
        .width(Length::Fill)
        .padding(14)
        .into()
    } else {
        let mut items = Column::new().spacing(6).width(Length::Fill);
        for report in filtered {
            let is_selected = selected_key
                .as_deref()
                .is_some_and(|key| key == normalized_path_key(&report.path));
            let is_new = results.is_report_new(&report.path);
            items = items.push(view_report_list_row(report, is_selected, is_new));
        }
        scrollable(items)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };

    container(
        column![
            header,
            search_row,
            toolbar,
            rule::horizontal(1).style(theme::subtle_rule),
            list_body,
        ]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(12)
    .style(theme::surface_card_container)
    .into()
}

/// Renders one newest-first Autoscan Report row with filename, optional `NEW` badge, timestamp,
/// and formatted file size.
fn view_report_list_row(
    report: &DiscoveredReport,
    selected: bool,
    is_new: bool,
) -> Element<'_, Message> {
    let mut title_row = row![
        text(&report.filename)
            .font(if selected {
                theme::INTER_BOLD
            } else {
                theme::INTER
            })
            .size(12)
            .color(palette::TEXT_PRIMARY),
        Space::new().width(Length::Fill),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if is_new {
        title_row = title_row.push(
            container(
                text("NEW")
                    .font(theme::INTER_BOLD)
                    .size(9)
                    .color(palette::ACCENT_PRIMARY),
            )
            .padding([1, 5])
            .style(theme::accent_badge_container),
        );
    }

    let meta_row = row![
        text(format_report_timestamp(report))
            .font(theme::MONOSPACE)
            .size(10)
            .color(palette::TEXT_MUTED),
        text("·").size(10).color(palette::TEXT_MUTED),
        text(format_file_size(report.size_bytes))
            .font(theme::MONOSPACE)
            .size(10)
            .color(palette::TEXT_SECONDARY),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    button(column![title_row, meta_row].spacing(4).width(Length::Fill))
        .width(Length::Fill)
        .padding([8, 10])
        .style(theme::results_list_item_button(selected))
        .on_press(Message::ResultsSelectReport(report.path.clone()))
        .into()
}

/// Right split pane: single top metadata & toolbar band (`filename`, date, size, `Copy Path`,
/// `Copy All`, zoom controls, `"Rendering…"` indicator), inline feedback strip, and scrollable
/// Markdown sheet.
fn view_report_viewer_pane<'a>(
    shell: &'a ShellState,
    results: &'a ResultsState,
) -> Element<'a, Message> {
    let selected_report = results.selected_report();
    let active_filename = selected_report.map(|r| r.filename.clone()).or_else(|| {
        results.selected_path.as_ref().and_then(|p| {
            p.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
    });

    let mut left_meta = Column::new().spacing(2);
    if let Some(filename) = active_filename {
        let mut title_line = row![
            text(filename)
                .font(theme::INTER_BOLD)
                .size(14)
                .color(palette::TEXT_PRIMARY),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        if results.is_rendering_chunks() {
            title_line = title_line.push(
                container(
                    text("Rendering…")
                        .font(theme::INTER_BOLD)
                        .size(10)
                        .color(palette::ACCENT_PRIMARY),
                )
                .padding([2, 6])
                .style(theme::accent_badge_container),
            );
        }

        left_meta = left_meta.push(title_line);

        let mut details = row![].spacing(8).align_y(Alignment::Center);
        if let Some(report) = selected_report {
            details = details
                .push(
                    text(format_report_timestamp(report))
                        .font(theme::MONOSPACE)
                        .size(11)
                        .color(palette::TEXT_MUTED),
                )
                .push(text("·").size(11).color(palette::TEXT_MUTED))
                .push(
                    text(format_file_size(report.size_bytes))
                        .font(theme::MONOSPACE)
                        .size(11)
                        .color(palette::TEXT_SECONDARY),
                );
        }
        details = details.push(
            button(text("Copy Path").font(theme::INTER).size(11))
                .padding([2, 8])
                .style(theme::pill_button)
                .on_press(Message::ResultsCopyPath),
        );
        left_meta = left_meta.push(details);
    } else {
        left_meta = left_meta
            .push(
                text("No Report Selected")
                    .font(theme::INTER_BOLD)
                    .size(14)
                    .color(palette::TEXT_PRIMARY),
            )
            .push(
                text("Select an Autoscan Report from the left list to inspect it.")
                    .font(theme::INTER)
                    .size(11)
                    .color(palette::TEXT_MUTED),
            );
    }

    let mut copy_all_btn = button(text("Copy All").font(theme::INTER_BOLD).size(11))
        .padding([5, 11])
        .style(theme::secondary_button);
    if results.loaded_raw_markdown().is_some() {
        copy_all_btn = copy_all_btn.on_press(Message::ResultsCopyAll);
    }

    let zoom = results.zoom_percent;
    let mut zoom_out_btn = button(text("-").font(theme::MONOSPACE).size(12))
        .padding([4, 9])
        .style(theme::pill_button);
    if zoom > MIN_RESULTS_ZOOM_PERCENT {
        zoom_out_btn = zoom_out_btn.on_press(Message::ResultsZoomOut);
    }

    let mut zoom_in_btn = button(text("+").font(theme::MONOSPACE).size(12))
        .padding([4, 9])
        .style(theme::pill_button);
    if zoom < MAX_RESULTS_ZOOM_PERCENT {
        zoom_in_btn = zoom_in_btn.on_press(Message::ResultsZoomIn);
    }

    let mut zoom_reset_btn = button(text("Reset").font(theme::INTER).size(11))
        .padding([4, 9])
        .style(theme::pill_button);
    if zoom != DEFAULT_RESULTS_ZOOM_PERCENT {
        zoom_reset_btn = zoom_reset_btn.on_press(Message::ResultsZoomReset);
    }

    let mut right_actions = row![].spacing(6).align_y(Alignment::Center);

    if let Some(fb) = &shell.clipboard_feedback
        && !fb.is_error
    {
        right_actions = right_actions.push(
            container(
                text("Copied!")
                    .font(theme::INTER_BOLD)
                    .size(11)
                    .color(palette::ACCENT_PRIMARY),
            )
            .padding([3, 8])
            .style(theme::accent_badge_container),
        );
    }

    right_actions = right_actions
        .push(copy_all_btn)
        .push(zoom_out_btn)
        .push(
            text(format!("{zoom}%"))
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::TEXT_SECONDARY),
        )
        .push(zoom_in_btn)
        .push(zoom_reset_btn);

    let header_band = container(
        row![left_meta, Space::new().width(Length::Fill), right_actions]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([10, 14]);

    let mut pane_col = Column::new()
        .width(Length::Fill)
        .height(Length::Fill)
        .push(header_band)
        .push(rule::horizontal(1).style(theme::subtle_rule));

    if let Some(fb) = &shell.clipboard_feedback
        && fb.is_error
    {
        pane_col = pane_col.push(
            container(
                text(&fb.message)
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::SEVERITY_DANGER),
            )
            .width(Length::Fill)
            .padding([8, 14])
            .style(theme::danger_notice_container),
        );
    }

    if let Some(notice) = &results.notice {
        pane_col = pane_col.push(
            container(text(&notice.message).font(theme::INTER).size(12).color(
                if notice.is_warning {
                    palette::SEVERITY_WARN
                } else {
                    palette::ACCENT_PRIMARY
                },
            ))
            .width(Length::Fill)
            .padding([8, 14])
            .style(theme::notice_strip_container(notice.is_warning)),
        );
    }

    let body: Element<'a, Message> = match &results.viewer {
        ReportViewerState::Empty => container(
            text("Select an Autoscan Report to view its Markdown analysis.")
                .font(theme::INTER)
                .size(13)
                .color(palette::TEXT_MUTED),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(24)
        .into(),
        ReportViewerState::Loading { .. } => container(
            text("Loading report…")
                .font(theme::INTER)
                .size(13)
                .color(palette::TEXT_SECONDARY),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(24)
        .into(),
        ReportViewerState::Error { message, .. } => container(
            container(
                text(message)
                    .font(theme::MONOSPACE)
                    .size(12)
                    .color(palette::SEVERITY_DANGER),
            )
            .width(Length::Fill)
            .padding(14)
            .style(theme::inset_code_container),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(18)
        .into(),
        ReportViewerState::Ready(view) => {
            let settings = markdown_settings(results.zoom_percent);
            let rendered =
                markdown::view_with(view.content.items(), settings, &ClassicMarkdownViewer);
            scrollable(container(rendered).width(Length::Fill).padding(20))
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        }
    };

    pane_col = pane_col.push(body);

    container(pane_col)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::surface_card_container)
        .into()
}

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;
