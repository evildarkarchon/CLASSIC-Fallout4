//! Detached non-modal `Papyrus Monitor` OS window Display Layout.
//!
//! Renders the compact Variant A dark `2×3` monospace KPI tile grid (`Dumps`, `Stacks`,
//! `Warnings`, `Errors`, `Lines Processed`, `Dumps/Stacks`), live status readout (including
//! missing `documents_root` CTA, `"Waiting for Papyrus.0.log…"`, and `"Log rotated — counters
//! reset"`), and `Stop Monitoring` footer control.

use iced::widget::{Column, Space, button, column, container, row, text};
use iced::{Alignment, Color, Element, Length};

use crate::message::Message;
use crate::state::papyrus::{PapyrusMonitorStatus, PapyrusState};
use crate::state::results::format_system_time_utc;
use crate::theme::{self, palette};

/// Renders the detached `Papyrus Monitor` window view.
pub fn view_papyrus_window(papyrus: &PapyrusState) -> Element<'_, Message> {
    let (badge_label, badge_color, badge_style): (
        &'static str,
        Color,
        fn(&iced::Theme) -> container::Style,
    ) = match &papyrus.status {
        PapyrusMonitorStatus::NotConfigured => (
            "UNCONFIGURED",
            palette::SEVERITY_WARN,
            theme::warn_badge_container,
        ),
        PapyrusMonitorStatus::Waiting { .. } => (
            "WAITING",
            palette::SEVERITY_WARN,
            theme::warn_badge_container,
        ),
        PapyrusMonitorStatus::Monitoring {
            rotated_notice: true,
            ..
        } => (
            "ROTATED",
            palette::SEVERITY_WARN,
            theme::warn_badge_container,
        ),
        PapyrusMonitorStatus::Monitoring {
            rotated_notice: false,
            ..
        } => (
            "LIVE",
            palette::ACCENT_PRIMARY,
            theme::accent_badge_container,
        ),
        PapyrusMonitorStatus::Error { .. } => (
            "ERROR",
            palette::SEVERITY_DANGER,
            theme::danger_notice_container,
        ),
        PapyrusMonitorStatus::Idle => ("STOPPED", palette::TEXT_MUTED, theme::badge_container),
    };

    let header = row![
        text("Papyrus Monitor")
            .font(theme::INTER_BOLD)
            .size(16)
            .color(palette::TEXT_PRIMARY),
        Space::new().width(Length::Fill),
        container(
            text(badge_label)
                .font(theme::INTER_BOLD)
                .size(10)
                .color(badge_color),
        )
        .padding([2, 7])
        .style(badge_style),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let body: Element<'_, Message> = match &papyrus.status {
        PapyrusMonitorStatus::NotConfigured => view_unconfigured_state(),
        _ => view_telemetry_body(papyrus),
    };

    let footer = row![
        button(text("Stop Monitoring").font(theme::INTER_BOLD).size(12))
            .width(Length::Fill)
            .padding([8, 14])
            .style(theme::danger_button)
            .on_press(Message::PapyrusStopMonitoring),
    ]
    .width(Length::Fill);

    container(
        column![header, body, Space::new().height(Length::Fill), footer]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(16)
    .style(theme::canvas_container)
    .into()
}

/// Inline `"Documents folder not configured"` state with a direct button focusing the main window
/// on `Settings → Paths`.
fn view_unconfigured_state<'a>() -> Element<'a, Message> {
    container(
        column![
            text("Documents folder not configured")
                .font(theme::INTER_BOLD)
                .size(14)
                .color(palette::SEVERITY_WARN),
            text(
                "Configure your Documents folder (or an explicit Papyrus Log Path) in Settings → Paths to monitor Papyrus.0.log."
            )
            .font(theme::INTER)
            .size(12)
            .color(palette::TEXT_SECONDARY),
            Space::new().height(Length::Fixed(4.0)),
            button(text("Open Settings → Paths").font(theme::INTER_BOLD).size(12))
                .padding([7, 14])
                .style(theme::primary_button)
                .on_press(Message::PapyrusOpenSettingsPaths),
        ]
        .spacing(8)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(14)
    .style(theme::surface_card_container)
    .into()
}

/// `2×3` monospace KPI tile grid + live status readout block.
fn view_telemetry_body(papyrus: &PapyrusState) -> Element<'_, Message> {
    let stats = &papyrus.stats;
    let ratio = format!("{:.2}", stats.dumps_to_stacks_ratio());

    let row_one = row![
        view_kpi_tile(
            "Dumps",
            stats.dumps.to_string(),
            if stats.dumps > 0 {
                palette::ACCENT_PRIMARY
            } else {
                palette::TEXT_PRIMARY
            },
        ),
        view_kpi_tile(
            "Stacks",
            stats.stacks.to_string(),
            if stats.stacks > 0 {
                palette::ACCENT_PRIMARY
            } else {
                palette::TEXT_PRIMARY
            },
        ),
        view_kpi_tile(
            "Warnings",
            stats.warnings.to_string(),
            if stats.warnings > 0 {
                palette::SEVERITY_WARN
            } else {
                palette::TEXT_PRIMARY
            },
        ),
    ]
    .spacing(8)
    .width(Length::Fill);

    let row_two = row![
        view_kpi_tile(
            "Errors",
            stats.errors.to_string(),
            if stats.errors > 0 {
                palette::SEVERITY_DANGER
            } else {
                palette::TEXT_PRIMARY
            },
        ),
        view_kpi_tile(
            "Lines Processed",
            stats.lines_processed.to_string(),
            palette::TEXT_PRIMARY,
        ),
        view_kpi_tile("Dumps/Stacks", ratio, palette::TEXT_PRIMARY),
    ]
    .spacing(8)
    .width(Length::Fill);

    let mut status_col = Column::new().spacing(4).width(Length::Fill);
    match &papyrus.status {
        PapyrusMonitorStatus::Waiting { expected_path } => {
            status_col = status_col
                .push(
                    text("Waiting for Papyrus.0.log…")
                        .font(theme::INTER_BOLD)
                        .size(12)
                        .color(palette::SEVERITY_WARN),
                )
                .push(
                    text(expected_path.display().to_string())
                        .font(theme::MONOSPACE)
                        .size(10)
                        .color(palette::TEXT_MUTED),
                )
                .push(
                    text("Ensure bEnableLogging=1 is set and launch the game.")
                        .font(theme::INTER)
                        .size(11)
                        .color(palette::TEXT_SECONDARY),
                );
        }
        PapyrusMonitorStatus::Monitoring {
            path,
            rotated_notice,
        } => {
            let (headline, color) = if *rotated_notice {
                ("Log rotated — counters reset", palette::SEVERITY_WARN)
            } else {
                ("Monitoring Papyrus.0.log", palette::ACCENT_PRIMARY)
            };
            status_col = status_col
                .push(text(headline).font(theme::INTER_BOLD).size(12).color(color))
                .push(
                    text(path.display().to_string())
                        .font(theme::MONOSPACE)
                        .size(10)
                        .color(palette::TEXT_MUTED),
                );
            if let Some(modified) = stats.last_modified {
                status_col = status_col.push(
                    text(format!("Updated: {}", format_system_time_utc(modified)))
                        .font(theme::MONOSPACE)
                        .size(10)
                        .color(palette::TEXT_SECONDARY),
                );
            }
        }
        PapyrusMonitorStatus::Error { path, message } => {
            status_col = status_col
                .push(
                    text(format!("Monitoring error: {message}"))
                        .font(theme::INTER_BOLD)
                        .size(11)
                        .color(palette::SEVERITY_DANGER),
                )
                .push(
                    text(path.display().to_string())
                        .font(theme::MONOSPACE)
                        .size(10)
                        .color(palette::TEXT_MUTED),
                );
        }
        PapyrusMonitorStatus::Idle | PapyrusMonitorStatus::NotConfigured => {}
    }

    let status_panel = container(status_col)
        .width(Length::Fill)
        .padding([10, 12])
        .style(theme::inset_code_container);

    column![row_one, row_two, status_panel]
        .spacing(10)
        .width(Length::Fill)
        .into()
}

/// One compact monospace KPI telemetry tile inside the 2×3 grid.
fn view_kpi_tile<'a>(
    label: &'static str,
    value: String,
    value_color: Color,
) -> Element<'a, Message> {
    container(
        column![
            text(label)
                .font(theme::INTER_BOLD)
                .size(10)
                .color(palette::TEXT_MUTED),
            text(value)
                .font(theme::MONOSPACE)
                .size(18)
                .color(value_color),
        ]
        .spacing(4)
        .width(Length::Fill),
    )
    .width(Length::FillPortion(1))
    .padding([10, 12])
    .style(theme::surface_card_container)
    .into()
}
