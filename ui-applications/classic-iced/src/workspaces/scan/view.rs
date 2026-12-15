//! `Scan` operational workbench Display Layout (`~58% / 42%` asymmetric 2-column split).
//!
//! - Page header with `Open Crash Logs Folder` quick action.
//! - Left column (`58%`): split action deck (`Crash Log Scan Run` primary hero card +
//!   `Game Files Scan` secondary card) above the `Scan Locations` panel (`Staging Mods Folder`
//!   + `Custom Scan Folder` with inline validation errors and `"Session only"` hints).
//! - Right column (`42%`): full-height `Targeted Crash Log Queue` drop zone widget.

use classic_user_settings_core::{CommitEligibility, UserSettings};
use iced::widget::{Column, Space, button, column, container, row, text, text_input};
use iced::{Alignment, Element, Length};

use crate::theme::{self, palette};
use crate::widgets::drop_zone::{DropZoneProps, view_targeted_drop_zone};

use super::state::ScanState;
use super::{Message, ScanWorkspace};

/// Renders the full `Scan` workspace, producing scoped [`Message`] values.
pub fn view<'a>(
    workspace: &'a ScanWorkspace,
    settings: &'a UserSettings,
    yaml_update_in_flight: bool,
    shutting_down: bool,
) -> Element<'a, Message> {
    let scan = &workspace.state;
    let busy = workspace.is_busy() || yaml_update_in_flight || shutting_down;
    let fcx_mode = settings.crash_log_scan_settings().fcx_mode();
    let is_eligible = settings.commit_eligibility() == CommitEligibility::Eligible;

    let page_header = row![
        column![
            text("Scan Workbench")
                .font(theme::INTER_BOLD)
                .size(20)
                .color(palette::TEXT_PRIMARY),
            text("Run Crash Log scans, verify game files, or stage targeted logs.")
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        ]
        .spacing(2),
        Space::new().width(Length::Fill),
        button(text("Open Crash Logs Folder").font(theme::INTER).size(12))
            .padding([6, 12])
            .style(theme::secondary_button)
            .on_press(Message::OpenCrashLogsFolder),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let action_deck = row![
        view_crash_log_hero_card(scan, busy),
        view_game_files_card(busy),
    ]
    .spacing(14)
    .width(Length::Fill);

    let locations_panel = view_scan_locations_panel(scan, is_eligible, busy);

    let left_col = column![action_deck, locations_panel]
        .spacing(14)
        .width(Length::FillPortion(58))
        .height(Length::Fill);

    let right_col = container(view_targeted_drop_zone(DropZoneProps {
        targeted_queue: &scan.targeted_queue,
        is_file_hovered: scan.is_file_hovered,
        queue_notice: scan
            .queue_notice
            .as_ref()
            .map(|notice| (notice.message.as_str(), notice.is_warning)),
        fcx_mode,
        disabled: busy,
        on_browse: Message::BrowseTargetedFiles,
        on_clear: Message::ClearTargetedQueue,
        on_remove: Message::RemoveTargetedQueueItem,
    }))
    .width(Length::FillPortion(42))
    .height(Length::Fill);

    let columns = row![left_col, right_col]
        .spacing(16)
        .width(Length::Fill)
        .height(Length::Fill);

    column![page_header, columns]
        .spacing(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Primary hero card (`Crash Log Scan Run`) with Pip-Boy green accent border and adaptive CTA.
fn view_crash_log_hero_card(scan: &ScanState, busy: bool) -> Element<'_, Message> {
    let queue_len = scan.targeted_queue.len();
    let (cta_label, subtitle) = if queue_len == 0 {
        (
            "Scan Crash Logs".to_string(),
            "Standard mode: scans default folders plus Custom Scan Folder.".to_string(),
        )
    } else if queue_len == 1 {
        (
            "Scan 1 Targeted Item".to_string(),
            "Targeted mode: scans the queued item directly (ignores Custom Scan Folder)."
                .to_string(),
        )
    } else {
        (
            format!("Scan {queue_len} Targeted Items"),
            format!(
                "Targeted mode: scans {queue_len} queued items directly (ignores Custom Scan Folder)."
            ),
        )
    };

    let mut cta_btn = button(text(cta_label).font(theme::INTER_BOLD).size(13))
        .width(Length::Fill)
        .padding([10, 14])
        .style(theme::primary_button);
    if !busy {
        cta_btn = cta_btn.on_press(Message::StartCrashLogScan);
    }

    container(
        column![
            text("Crash Log Scan Run")
                .font(theme::INTER_BOLD)
                .size(15)
                .color(palette::TEXT_PRIMARY),
            text(subtitle)
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
            Space::new().height(Length::Fixed(6.0)),
            cta_btn,
        ]
        .spacing(8)
        .width(Length::Fill),
    )
    .width(Length::FillPortion(56))
    .padding(16)
    .style(theme::accent_card_container)
    .into()
}

/// Secondary action card (`Game Files Scan`).
fn view_game_files_card(busy: bool) -> Element<'static, Message> {
    let mut scan_btn = button(text("Scan Game Files").font(theme::INTER_BOLD).size(13))
        .width(Length::Fill)
        .padding([10, 14])
        .style(theme::secondary_button);
    if !busy {
        scan_btn = scan_btn.on_press(Message::StartGameFilesScan);
    }

    container(
        column![
            text("Game Files Scan")
                .font(theme::INTER_BOLD)
                .size(15)
                .color(palette::TEXT_PRIMARY),
            text("Check game executable, Documents INI setup, and XSE integrity.")
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
            Space::new().height(Length::Fixed(6.0)),
            scan_btn,
        ]
        .spacing(8)
        .width(Length::Fill),
    )
    .width(Length::FillPortion(44))
    .padding(16)
    .style(theme::surface_card_container)
    .into()
}

/// `Scan Locations` panel (`Staging Mods Folder` + `Custom Scan Folder`).
fn view_scan_locations_panel<'a>(
    scan: &'a ScanState,
    is_eligible: bool,
    busy: bool,
) -> Element<'a, Message> {
    let mut header = row![
        text("Scan Locations")
            .font(theme::INTER_BOLD)
            .size(14)
            .color(palette::TEXT_PRIMARY),
        Space::new().width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !is_eligible {
        header = header.push(
            text("Session only")
                .font(theme::INTER_ITALIC)
                .size(11)
                .color(palette::SEVERITY_WARN),
        );
    }

    // Staging Mods Folder row
    let mut staging_label_row = row![
        text("Staging Mods Folder")
            .font(theme::INTER_BOLD)
            .size(12)
            .color(palette::TEXT_SECONDARY),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if scan.staging_mods_session_only {
        staging_label_row = staging_label_row.push(
            text("Session only")
                .font(theme::INTER_ITALIC)
                .size(11)
                .color(palette::SEVERITY_WARN),
        );
    }

    let mut staging_input =
        text_input("Optional mods / staging folder…", &scan.staging_mods_folder)
            .font(theme::MONOSPACE)
            .size(12)
            .padding([7, 10])
            .width(Length::Fill)
            .style(theme::workbench_text_input(
                scan.staging_mods_error.is_some(),
            ));
    if !busy {
        staging_input = staging_input
            .on_input(Message::StagingModsFolderChanged)
            .on_submit(Message::StagingModsFolderSubmitted);
    }

    let mut staging_browse = button(text("Browse…").font(theme::INTER).size(12))
        .padding([7, 12])
        .style(theme::secondary_button);
    if !busy {
        staging_browse = staging_browse.on_press(Message::BrowseStagingModsFolder);
    }

    let mut staging_row = row![staging_input, staging_browse]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    if !scan.staging_mods_folder.trim().is_empty() {
        let mut clear_btn = button(text("Clear").font(theme::INTER).size(12))
            .padding([7, 10])
            .style(theme::secondary_button);
        if !busy {
            clear_btn = clear_btn.on_press(Message::ClearStagingModsFolder);
        }
        staging_row = staging_row.push(clear_btn);
    }

    let mut staging_block = Column::new()
        .spacing(6)
        .width(Length::Fill)
        .push(staging_label_row)
        .push(staging_row);

    if let Some(err) = &scan.staging_mods_error {
        staging_block = staging_block.push(
            text(err)
                .font(theme::INTER)
                .size(11)
                .color(palette::SEVERITY_DANGER),
        );
    }

    // Custom Scan Folder row
    let mut custom_label_row = row![
        text("Custom Scan Folder")
            .font(theme::INTER_BOLD)
            .size(12)
            .color(palette::TEXT_SECONDARY),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if scan.custom_scan_session_only {
        custom_label_row = custom_label_row.push(
            text("Session only")
                .font(theme::INTER_ITALIC)
                .size(11)
                .color(palette::SEVERITY_WARN),
        );
    }

    if scan.is_targeted_mode() {
        custom_label_row = custom_label_row.push(
            text("(ignored during Targeted scans)")
                .font(theme::INTER_ITALIC)
                .size(11)
                .color(palette::TEXT_MUTED),
        );
    }

    let mut custom_input = text_input(
        "Optional extra folder for Standard scans…",
        &scan.custom_scan_folder,
    )
    .font(theme::MONOSPACE)
    .size(12)
    .padding([7, 10])
    .width(Length::Fill)
    .style(theme::workbench_text_input(
        scan.custom_scan_error.is_some(),
    ));
    if !busy {
        custom_input = custom_input
            .on_input(Message::CustomScanFolderChanged)
            .on_submit(Message::CustomScanFolderSubmitted);
    }

    let mut custom_browse = button(text("Browse…").font(theme::INTER).size(12))
        .padding([7, 12])
        .style(theme::secondary_button);
    if !busy {
        custom_browse = custom_browse.on_press(Message::BrowseCustomScanFolder);
    }

    let mut custom_row = row![custom_input, custom_browse]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    if !scan.custom_scan_folder.trim().is_empty() {
        let mut clear_btn = button(text("Clear").font(theme::INTER).size(12))
            .padding([7, 10])
            .style(theme::secondary_button);
        if !busy {
            clear_btn = clear_btn.on_press(Message::ClearCustomScanFolder);
        }
        custom_row = custom_row.push(clear_btn);
    }

    let mut custom_block = Column::new()
        .spacing(6)
        .width(Length::Fill)
        .push(custom_label_row)
        .push(custom_row);

    if let Some(err) = &scan.custom_scan_error {
        custom_block = custom_block.push(
            text(err)
                .font(theme::INTER)
                .size(11)
                .color(palette::SEVERITY_DANGER),
        );
    }

    container(
        column![header, staging_block, custom_block]
            .spacing(14)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(16)
    .style(theme::surface_card_container)
    .into()
}
