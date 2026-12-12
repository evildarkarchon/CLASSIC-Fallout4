//! Targeted Crash Log Queue drop zone widget (`~42%` right column on the `Scan` workbench).
//!
//! Displays drag-and-drop hover feedback, `Add Files…` / `Clear` actions, staged file/folder chips
//! with per-item remove buttons, the coalesced non-blocking acknowledgement strip, and the footer
//! Mode / FCX Mode status readout.

use std::path::Path;

use iced::widget::{Column, Space, button, column, container, row, rule, scrollable, text};
use iced::{Alignment, Element, Length};

use crate::message::Message;
use crate::state::scan::ScanState;
use crate::theme::{self, palette};

/// Renders the full-height `Targeted Crash Log Queue` drop zone panel.
pub fn view_targeted_drop_zone<'a>(
    scan: &'a ScanState,
    fcx_mode: bool,
    disabled: bool,
) -> Element<'a, Message> {
    let queue_len = scan.targeted_queue.len();

    let mut title_row = row![
        text("Targeted Crash Log Queue")
            .font(theme::INTER_BOLD)
            .size(14)
            .color(palette::TEXT_PRIMARY),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if queue_len > 0 {
        title_row = title_row.push(
            container(
                text(queue_len.to_string())
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::ACCENT_PRIMARY),
            )
            .padding([2, 7])
            .style(theme::accent_badge_container),
        );
    }

    let mut add_btn = button(text("Add Files…").font(theme::INTER_BOLD).size(12))
        .padding([5, 11])
        .style(theme::secondary_button);
    if !disabled {
        add_btn = add_btn.on_press(Message::BrowseTargetedFiles);
    }

    let mut actions_row = row![add_btn]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    if queue_len > 0 {
        let mut clear_btn = button(text("Clear").font(theme::INTER).size(12))
            .padding([5, 10])
            .style(theme::danger_button);
        if !disabled {
            clear_btn = clear_btn.on_press(Message::ClearTargetedQueue);
        }
        actions_row = actions_row.push(clear_btn);
    }

    let header = column![title_row, actions_row]
        .spacing(8)
        .width(Length::Fill);

    let interior: Element<'a, Message> = if scan.targeted_queue.is_empty() {
        let title = if scan.is_file_hovered {
            "Release to add targeted Crash Logs"
        } else {
            "Drop Crash Log files or folders here"
        };
        let subtitle = if scan.is_file_hovered {
            "Local files and folders will be staged for a Targeted Crash Log Scan Run."
        } else {
            "Or click Add Files… to queue specific logs. Drag-and-drop works whenever Scan is active."
        };

        container(
            column![
                text(title)
                    .font(theme::INTER_BOLD)
                    .size(13)
                    .color(if scan.is_file_hovered {
                        palette::ACCENT_PRIMARY
                    } else {
                        palette::TEXT_PRIMARY
                    }),
                text(subtitle)
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding(16)
        .into()
    } else {
        let mut chips = Column::new().spacing(6).width(Length::Fill);
        for (idx, path) in scan.targeted_queue.iter().enumerate() {
            chips = chips.push(view_staged_chip(idx, path, disabled));
        }

        scrollable(container(chips).width(Length::Fill).padding([2, 4]))
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };

    let drop_area = container(interior)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(10)
        .style(theme::drop_zone_container(scan.is_file_hovered));

    let mut body = column![header, drop_area]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(notice) = &scan.queue_notice {
        body = body.push(
            container(
                text(&notice.message)
                    .font(theme::INTER_BOLD)
                    .size(11)
                    .color(if notice.is_warning {
                        palette::SEVERITY_WARN
                    } else {
                        palette::ACCENT_PRIMARY
                    }),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(theme::notice_strip_container(notice.is_warning)),
        );
    }

    let mode_text = format_queue_mode_label(queue_len);
    let fcx_text = if fcx_mode {
        "FCX Mode: On"
    } else {
        "FCX Mode: Off"
    };

    let footer = row![
        text(mode_text)
            .font(theme::MONOSPACE)
            .size(11)
            .color(if queue_len > 0 {
                palette::ACCENT_PRIMARY
            } else {
                palette::TEXT_SECONDARY
            }),
        Space::new().width(Length::Fill),
        text(fcx_text)
            .font(theme::MONOSPACE)
            .size(11)
            .color(if fcx_mode {
                palette::ACCENT_PRIMARY
            } else {
                palette::TEXT_MUTED
            }),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    body = body
        .push(rule::horizontal(1).style(theme::subtle_rule))
        .push(footer);

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(14)
        .style(theme::surface_card_container)
        .into()
}

/// Renders one staged targeted file/folder chip with filename, full path subtitle, and remove `×`.
fn view_staged_chip<'a>(index: usize, path: &'a Path, disabled: bool) -> Element<'a, Message> {
    let display_name = chip_display_name(path);
    let full_path = path.display().to_string();

    let mut remove_btn = button(text("×").font(theme::INTER_BOLD).size(13))
        .padding([2, 8])
        .style(theme::secondary_button);
    if !disabled {
        remove_btn = remove_btn.on_press(Message::RemoveTargetedQueueItem(index));
    }

    container(
        row![
            column![
                text(display_name)
                    .font(theme::INTER_BOLD)
                    .size(12)
                    .color(palette::TEXT_PRIMARY),
                text(full_path)
                    .font(theme::MONOSPACE)
                    .size(10)
                    .color(palette::TEXT_MUTED),
            ]
            .spacing(2)
            .width(Length::Fill),
            remove_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([7, 10])
    .style(theme::file_chip_container)
    .into()
}

/// Formats the footer Mode readout string for the Targeted Crash Log Queue panel.
#[must_use]
pub fn format_queue_mode_label(queue_len: usize) -> String {
    if queue_len == 0 {
        "Mode: Standard".to_string()
    } else {
        format!("Mode: Targeted ({queue_len})")
    }
}

/// Extracts a readable primary label for a staged chip (file/folder name with full path fallback).
#[must_use]
pub fn chip_display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
#[path = "drop_zone_tests.rs"]
mod tests;
