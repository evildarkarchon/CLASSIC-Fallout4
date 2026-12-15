//! Targeted Crash Log Queue drop zone widget (`~42%` right column on the `Scan` workbench).
//!
//! Displays drag-and-drop hover feedback, `Add Files…` / `Clear` actions, staged file/folder chips
//! with per-item remove buttons, the coalesced non-blocking acknowledgement strip, and the footer
//! Mode / FCX Mode status readout.

use std::path::{Path, PathBuf};

use iced::widget::{Column, Space, button, column, container, row, rule, scrollable, text};
use iced::{Alignment, Element, Length};

use crate::theme::{self, palette};

/// Decoupled presentation props and message callbacks for [`view_targeted_drop_zone`].
pub struct DropZoneProps<'a, M> {
    pub targeted_queue: &'a [PathBuf],
    pub is_file_hovered: bool,
    pub queue_notice: Option<(&'a str, bool)>,
    pub fcx_mode: bool,
    pub disabled: bool,
    pub on_browse: M,
    pub on_clear: M,
    pub on_remove: fn(usize) -> M,
}

/// Renders the full-height `Targeted Crash Log Queue` drop zone panel.
pub fn view_targeted_drop_zone<'a, M: Clone + 'a>(props: DropZoneProps<'a, M>) -> Element<'a, M> {
    let queue_len = props.targeted_queue.len();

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
    if !props.disabled {
        add_btn = add_btn.on_press(props.on_browse);
    }

    let mut actions_row = row![add_btn]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    if queue_len > 0 {
        let mut clear_btn = button(text("Clear").font(theme::INTER).size(12))
            .padding([5, 10])
            .style(theme::danger_button);
        if !props.disabled {
            clear_btn = clear_btn.on_press(props.on_clear);
        }
        actions_row = actions_row.push(clear_btn);
    }

    let header = column![title_row, actions_row]
        .spacing(8)
        .width(Length::Fill);

    let interior: Element<'a, M> = if props.targeted_queue.is_empty() {
        let title = if props.is_file_hovered {
            "Release to add targeted Crash Logs"
        } else {
            "Drop Crash Log files or folders here"
        };
        let subtitle = if props.is_file_hovered {
            "Local files and folders will be staged for a Targeted Crash Log Scan Run."
        } else {
            "Or click Add Files… to queue specific logs. Drag-and-drop works whenever Scan is active."
        };

        container(
            column![
                text(title)
                    .font(theme::INTER_BOLD)
                    .size(13)
                    .color(if props.is_file_hovered {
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
        for (idx, path) in props.targeted_queue.iter().enumerate() {
            chips = chips.push(view_staged_chip(idx, path, props.disabled, props.on_remove));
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
        .style(theme::drop_zone_container(props.is_file_hovered));

    let mut body = column![header, drop_area]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some((message, is_warning)) = props.queue_notice {
        body = body.push(
            container(
                text(message)
                    .font(theme::INTER_BOLD)
                    .size(11)
                    .color(if is_warning {
                        palette::SEVERITY_WARN
                    } else {
                        palette::ACCENT_PRIMARY
                    }),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(theme::notice_strip_container(is_warning)),
        );
    }

    let mode_text = format_queue_mode_label(queue_len);
    let fcx_text = if props.fcx_mode {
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
            .color(if props.fcx_mode {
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
fn view_staged_chip<'a, M: Clone + 'a>(
    index: usize,
    path: &'a Path,
    disabled: bool,
    on_remove: fn(usize) -> M,
) -> Element<'a, M> {
    let display_name = chip_display_name(path);
    let full_path = path.display().to_string();

    let mut remove_btn = button(text("×").font(theme::INTER_BOLD).size(13))
        .padding([2, 8])
        .style(theme::secondary_button);
    if !disabled {
        remove_btn = remove_btn.on_press(on_remove(index));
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
