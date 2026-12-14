//! `Backups` workspace Display Layout: 2×2 grid of game-target backup cards (`Script Extender
//! (XSE)`, `ReShade`, `Vulkan`, `ENB`), inline missing-`game_root` callout jumping to
//! `Settings → Paths`, and `Open CLASSIC Backups` header action.

use classic_resource_core::BackupType;
use classic_user_settings_core::UserSettings;
use iced::widget::{Column, Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};

use crate::message::Message;
use crate::state::backups::{
    BackupOperationKind, BackupTargetSnapshot, BackupsState, backup_target_description,
    backup_target_title, backup_tracked_files_summary, valid_game_root,
};
use crate::theme::{self, palette};

/// Renders the complete `Backups` workspace.
pub fn view_backups_workspace<'a>(
    backups: &'a BackupsState,
    settings: &'a UserSettings,
    game_files_scan_active: bool,
) -> Element<'a, Message> {
    let game_root = valid_game_root(settings);
    let game_root_valid = game_root.is_some();

    let page_header = row![
        column![
            text("Backups Manager")
                .font(theme::INTER_BOLD)
                .size(20)
                .color(palette::TEXT_PRIMARY),
            text("Create, restore, or remove game-folder snapshots under CLASSIC_Backups.")
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        ]
        .spacing(2),
        Space::new().width(Length::Fill),
        button(text("Open CLASSIC Backups").font(theme::INTER).size(12))
            .padding([6, 12])
            .style(theme::secondary_button)
            .on_press(Message::BackupsOpenFolder),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut content = Column::new().spacing(14).width(Length::Fill);

    if !game_root_valid {
        content = content.push(view_missing_game_root_callout());
    }

    if game_files_scan_active {
        content = content.push(
            container(
                text("Backup actions are disabled while a Game Files scan is in progress.")
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::SEVERITY_WARN),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(theme::notice_strip_container(true)),
        );
    }

    if let Some(notice) = &backups.notice {
        let (style, text_color): (fn(&iced::Theme) -> container::Style, iced::Color) =
            if notice.is_error {
                (theme::danger_notice_container, palette::SEVERITY_DANGER)
            } else {
                (theme::info_banner_container, palette::ACCENT_PRIMARY)
            };
        content = content.push(
            container(
                text(&notice.message)
                    .font(theme::INTER)
                    .size(12)
                    .color(text_color),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(style),
        );
    }

    let actions_locked = !game_root_valid || backups.is_busy() || game_files_scan_active;

    let top_row = row![
        view_backup_card(
            backups.snapshot(BackupType::XSE),
            backups,
            game_root_valid,
            actions_locked,
        ),
        view_backup_card(
            backups.snapshot(BackupType::ReShade),
            backups,
            game_root_valid,
            actions_locked,
        ),
    ]
    .spacing(14)
    .width(Length::Fill);

    let bottom_row = row![
        view_backup_card(
            backups.snapshot(BackupType::Vulkan),
            backups,
            game_root_valid,
            actions_locked,
        ),
        view_backup_card(
            backups.snapshot(BackupType::ENB),
            backups,
            game_root_valid,
            actions_locked,
        ),
    ]
    .spacing(14)
    .width(Length::Fill);

    content = content.push(top_row).push(bottom_row);

    column![
        page_header,
        scrollable(content).width(Length::Fill).height(Length::Fill),
    ]
    .spacing(16)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Inline warning callout displayed when `game_root` is unset or does not exist on disk.
fn view_missing_game_root_callout<'a>() -> Element<'a, Message> {
    container(
        row![
            column![
                text("Game Folder Not Configured")
                    .font(theme::INTER_BOLD)
                    .size(13)
                    .color(palette::SEVERITY_WARN),
                text("Set a valid Game Installation Folder in Settings → Paths to manage backups.")
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            ]
            .spacing(2),
            Space::new().width(Length::Fill),
            button(
                text("Configure Game Folder")
                    .font(theme::INTER_BOLD)
                    .size(12)
            )
            .padding([6, 12])
            .style(theme::warn_button)
            .on_press(Message::OpenSettingsPaths),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([12, 14])
    .style(theme::warn_banner_container)
    .into()
}

/// One game-target backup card inside the 2×2 grid.
fn view_backup_card<'a>(
    snapshot: &'a BackupTargetSnapshot,
    backups: &'a BackupsState,
    game_root_valid: bool,
    actions_locked: bool,
) -> Element<'a, Message> {
    let backup_type = snapshot.backup_type;
    let title = backup_target_title(backup_type);
    let description = backup_target_description(backup_type);
    let patterns_summary = backup_tracked_files_summary(backup_type);

    let (badge_label, badge_color, badge_style): (
        &'static str,
        iced::Color,
        fn(&iced::Theme) -> container::Style,
    ) = if !game_root_valid {
        ("UNAVAILABLE", palette::TEXT_MUTED, theme::badge_container)
    } else if backups.refreshing && !snapshot.exists && snapshot.backup_dir.is_none() {
        ("CHECKING…", palette::TEXT_SECONDARY, theme::badge_container)
    } else if snapshot.exists {
        (
            "BACKED UP",
            palette::ACCENT_PRIMARY,
            theme::accent_badge_container,
        )
    } else {
        (
            "NOT BACKED UP",
            palette::TEXT_SECONDARY,
            theme::badge_container,
        )
    };

    let header = row![
        text(title)
            .font(theme::INTER_BOLD)
            .size(15)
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

    let tracked_files_box = container(
        column![
            text("TRACKED FILES")
                .font(theme::INTER_BOLD)
                .size(10)
                .color(palette::TEXT_MUTED),
            text(patterns_summary)
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::TEXT_PRIMARY),
        ]
        .spacing(3),
    )
    .width(Length::Fill)
    .padding([8, 10])
    .style(theme::inset_code_container);

    let snapshot_line: Element<'a, Message> = if let Some(err) = &snapshot.query_error {
        text(format!("Status check failed: {err}"))
            .font(theme::MONOSPACE)
            .size(11)
            .color(palette::SEVERITY_DANGER)
            .into()
    } else if snapshot.exists {
        let ts = snapshot
            .last_snapshot
            .as_deref()
            .unwrap_or("Unknown timestamp");
        let files_word = if snapshot.file_count == 1 {
            "file"
        } else {
            "files"
        };
        text(format!(
            "Last snapshot: {ts} · {} {files_word}",
            snapshot.file_count
        ))
        .font(theme::MONOSPACE)
        .size(11)
        .color(palette::TEXT_SECONDARY)
        .into()
    } else {
        text("Last snapshot: None")
            .font(theme::MONOSPACE)
            .size(11)
            .color(palette::TEXT_MUTED)
            .into()
    };

    let is_this_creating = backups
        .active_operation
        .is_some_and(|op| op.backup_type == backup_type && op.kind == BackupOperationKind::Create);
    let is_this_restoring = backups
        .active_operation
        .is_some_and(|op| op.backup_type == backup_type && op.kind == BackupOperationKind::Restore);
    let is_this_removing = backups
        .active_operation
        .is_some_and(|op| op.backup_type == backup_type && op.kind == BackupOperationKind::Remove);

    let mut backup_btn = button(
        text(if is_this_creating {
            "Backing up…"
        } else {
            "Backup"
        })
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([6, 12])
    .style(theme::primary_button);
    if !actions_locked {
        backup_btn = backup_btn.on_press(Message::BackupsRequestCreate(backup_type));
    }

    let can_restore_or_remove = !actions_locked && snapshot.exists;

    let mut restore_btn = button(
        text(if is_this_restoring {
            "Restoring…"
        } else {
            "Restore"
        })
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([6, 12])
    .style(theme::secondary_button);
    if can_restore_or_remove {
        restore_btn = restore_btn.on_press(Message::BackupsRequestRestore(backup_type));
    }

    let mut remove_btn = button(
        text(if is_this_removing {
            "Removing…"
        } else {
            "Remove"
        })
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([6, 12])
    .style(theme::danger_button);
    if can_restore_or_remove {
        remove_btn = remove_btn.on_press(Message::BackupsRequestRemove(backup_type));
    }

    let footer = row![
        backup_btn,
        restore_btn,
        Space::new().width(Length::Fill),
        remove_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(
        column![
            header,
            text(description)
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
            tracked_files_box,
            snapshot_line,
            Space::new().height(Length::Fixed(4.0)),
            footer,
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .width(Length::FillPortion(1))
    .padding(16)
    .style(theme::surface_card_container)
    .into()
}
