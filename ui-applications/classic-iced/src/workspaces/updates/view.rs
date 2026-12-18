//! Display Layout for both update surfaces owned by `workspaces::updates`:
//!
//! 1. [`view_app_update_banner`] / [`view_active_app_update_banner`]: the non-blocking shell-level
//!    App Update Notification banner rendered directly below the top context strip.
//! 2. [`view_updates_section`]: the `Settings → Updates` body (Application Updates + reviewed
//!    `YAML Data Update Channel`), injected into `settings::view` as an opaque slot.

use classic_update_core::{
    AppNotificationDisplayContent, UpdateDisplaySeverity, YamlApplyDisplayContent,
    YamlCheckDisplayContent, YamlRollbackDisplayContent,
};
use iced::widget::{Column, Space, button, column, container, row, rule, text};
use iced::{Alignment, Color, Element, Length};

use crate::theme::{self, palette};
use crate::workspaces::updates::{AppUpdateState, Message, UpdatesWorkspace, YamlDataOperation};

/// Renders the active shell-level App Update Notification banner when an `UpdateAvailable`
/// (not dismissed) or persistent `DeprecatedClient` notification is present.
#[must_use]
pub fn view_active_app_update_banner<'a>(
    workspace: &'a UpdatesWorkspace,
) -> Option<Element<'a, Message>> {
    workspace
        .app_update_banner_data()
        .map(|(display, dismissible)| view_app_update_banner(display, dismissible))
}

/// Non-blocking App Update Notification banner rendered beneath the top context strip.
///
/// Renders `classic-update-core`'s Display Content and pre-validated `https://` CTA:
/// dismissible for the session on `UpdateAvailable`, persistent warning on `DeprecatedClient`.
pub fn view_app_update_banner<'a>(
    display: &'a AppNotificationDisplayContent,
    dismissible: bool,
) -> Element<'a, Message> {
    let badge_color = if dismissible {
        palette::ACCENT_PRIMARY
    } else {
        palette::SEVERITY_WARN
    };

    let mut content = row![
        container(
            text(display.label)
                .font(theme::INTER_BOLD)
                .size(10)
                .color(badge_color),
        )
        .padding([2, 6])
        .style(if dismissible {
            theme::accent_badge_container
        } else {
            theme::warn_badge_container
        }),
        text(&display.headline)
            .font(theme::INTER)
            .size(12)
            .color(palette::TEXT_PRIMARY),
        Space::new().width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if let Some(cta_url) = AppUpdateState::actionable_cta_url(display) {
        content = content.push(
            button(text("Open Releases").font(theme::INTER_BOLD).size(12))
                .padding([4, 12])
                .style(if dismissible {
                    theme::primary_button
                } else {
                    theme::warn_button
                })
                .on_press(Message::OpenReleaseUrl(cta_url.to_string())),
        );
    }

    if dismissible {
        content = content.push(
            button(text("Dismiss").font(theme::INTER).size(12))
                .padding([4, 10])
                .style(theme::secondary_button)
                .on_press(Message::DismissAppUpdateBanner),
        );
    }

    container(content)
        .width(Length::Fill)
        .padding([8, 16])
        .style(if dismissible {
            theme::info_banner_container
        } else {
            theme::warn_banner_container
        })
        .into()
}

/// Renders the `Settings → Updates` section body (payload-free App Update Notifications +
/// reviewed `YAML Data Update Channel`).
pub fn view_updates_section<'a>(
    workspace: &'a UpdatesWorkspace,
    scan_or_recovery_active: bool,
) -> Element<'a, Message> {
    let app_updates = &workspace.app_updates;
    let yaml_updates = &workspace.yaml_updates;

    // 1. Application Updates (strictly payload-free notification check)
    let mut check_app_btn = button(
        text(if app_updates.checking {
            "Checking…"
        } else {
            "Check for Updates Now"
        })
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([7, 14])
    .style(theme::secondary_button);
    if !app_updates.checking {
        check_app_btn = check_app_btn.on_press(Message::CheckAppUpdatesManual);
    }

    let mut app_col = Column::new()
        .spacing(10)
        .push(
            text("Checks for new CLASSIC releases using payload-free manifests (never downloads or replaces binaries automatically). Startup checks follow General → Check for Updates on Startup.")
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        )
        .push(row![check_app_btn].align_y(Alignment::Center));

    if let Some(display) = &app_updates.latest_display {
        app_col = app_col.push(view_app_notification_card(display));
    }

    let app_card = updates_card("Application Updates", app_col);

    // 2. YAML Data Update Channel (Check -> inline review card -> confirmed Apply & Rollback)
    let mut yaml_col = Column::new().spacing(10).push(
        text("CLASSIC's crash-signature and mod-conflict YAML data evolves faster than binary releases. Run Check first to review compatible files before applying, or roll back to the previous cached copy.")
            .font(theme::INTER)
            .size(12)
            .color(palette::TEXT_SECONDARY),
    );

    if yaml_updates.operation.is_busy() {
        let op_text = match yaml_updates.operation {
            YamlDataOperation::Checking => {
                "Checking YAML Data Update Channel… Navigation and window close are locked until completion."
            }
            YamlDataOperation::Applying => {
                "Applying approved YAML Data updates… Navigation and window close are locked until completion."
            }
            YamlDataOperation::RollingBack => {
                "Rolling back YAML Data updates… Navigation and window close are locked until completion."
            }
            YamlDataOperation::Idle => "",
        };
        yaml_col = yaml_col.push(
            container(
                text(op_text)
                    .font(theme::INTER_BOLD)
                    .size(12)
                    .color(palette::SEVERITY_WARN),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(theme::notice_strip_container(true)),
        );
    } else if scan_or_recovery_active {
        yaml_col = yaml_col.push(
            container(
                text("A scan or recovery prompt is currently active — YAML Data Apply and Rollback are disabled until it finishes.")
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::SEVERITY_WARN),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(theme::notice_strip_container(true)),
        );
    }

    if let Some(notice) = &yaml_updates.lock_notice {
        yaml_col = yaml_col.push(
            container(
                text(notice)
                    .font(theme::INTER_BOLD)
                    .size(12)
                    .color(palette::SEVERITY_WARN),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(theme::notice_strip_container(true)),
        );
    }

    let mut check_yaml_btn = button(
        text(if yaml_updates.operation == YamlDataOperation::Checking {
            "Checking…"
        } else {
            "Check for Data Updates"
        })
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([7, 14])
    .style(theme::secondary_button);
    if yaml_updates.can_check() {
        check_yaml_btn = check_yaml_btn.on_press(Message::YamlDataCheck);
    }

    let mut apply_yaml_btn = button(
        text(if yaml_updates.operation == YamlDataOperation::Applying {
            "Applying…"
        } else {
            "Apply Data Updates"
        })
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([7, 14])
    .style(theme::primary_button);
    if yaml_updates.can_apply(scan_or_recovery_active) {
        apply_yaml_btn = apply_yaml_btn.on_press(Message::YamlDataRequestApply);
    }

    let mut rollback_yaml_btn = button(
        text(
            if yaml_updates.operation == YamlDataOperation::RollingBack {
                "Rolling back…"
            } else {
                "Rollback Data Update"
            },
        )
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([7, 14])
    .style(theme::danger_button);
    if yaml_updates.can_rollback(scan_or_recovery_active) {
        rollback_yaml_btn = rollback_yaml_btn.on_press(Message::YamlDataRequestRollback);
    }

    yaml_col = yaml_col.push(
        row![check_yaml_btn, apply_yaml_btn, rollback_yaml_btn]
            .spacing(8)
            .align_y(Alignment::Center),
    );

    if let Some(check) = &yaml_updates.check_display {
        yaml_col = yaml_col.push(view_yaml_review_card(check));
    }

    if let Some(apply) = &yaml_updates.apply_display {
        yaml_col = yaml_col.push(view_yaml_apply_card(apply));
    }

    if let Some(rollback) = &yaml_updates.rollback_display {
        yaml_col = yaml_col.push(view_yaml_rollback_card(rollback));
    }

    let yaml_card = updates_card("YAML Data Update Channel", yaml_col);

    column![app_card, yaml_card]
        .spacing(12)
        .width(Length::Fill)
        .into()
}

/// Renders structured Display Content from `classic-update-core` for App Update Notifications.
fn view_app_notification_card(display: &AppNotificationDisplayContent) -> Element<'_, Message> {
    let mut card_col = Column::new().spacing(6).width(Length::Fill);

    card_col = card_col.push(
        row![
            container(
                text(display.label)
                    .font(theme::INTER_BOLD)
                    .size(10)
                    .color(severity_color(display.severity)),
            )
            .padding([2, 6])
            .style(severity_badge_style(display.severity)),
            text(&display.headline)
                .font(theme::INTER_BOLD)
                .size(12)
                .color(palette::TEXT_PRIMARY),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );

    for detail in &display.detail_lines {
        card_col = card_col.push(
            text(detail)
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        );
    }

    if let Some(cta_url) = AppUpdateState::actionable_cta_url(display) {
        card_col = card_col.push(
            row![
                button(text("Open Releases Page").font(theme::INTER_BOLD).size(12))
                    .padding([5, 12])
                    .style(theme::secondary_button)
                    .on_press(Message::OpenReleaseUrl(cta_url.to_string())),
                text(cta_url)
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::ACCENT_LINK),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }

    container(card_col)
        .width(Length::Fill)
        .padding(10)
        .style(theme::inset_code_container)
        .into()
}

/// Renders the inline `YAML Data Update Channel` review card listing `release_tag`, each
/// compatible file, and any incompatible-file upgrade notice.
fn view_yaml_review_card(check: &YamlCheckDisplayContent) -> Element<'_, Message> {
    let mut col = Column::new().spacing(6).width(Length::Fill);

    let mut header = row![
        text(&check.headline)
            .font(theme::INTER_BOLD)
            .size(12)
            .color(severity_color(check.severity)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(tag) = &check.release_tag {
        header = header.push(
            container(
                text(tag)
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::ACCENT_PRIMARY),
            )
            .padding([2, 6])
            .style(theme::accent_badge_container),
        );
    }
    col = col.push(header);

    if let Some(published) = &check.published_at
        && !published.is_empty()
    {
        col = col.push(
            text(format!("Published: {published}"))
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::TEXT_MUTED),
        );
    }

    for line in &check.detail_lines {
        col = col.push(
            text(line)
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        );
    }

    if !check.compatible_files.is_empty() {
        col = col.push(
            text("Compatible files ready to install:")
                .font(theme::INTER_BOLD)
                .size(11)
                .color(palette::TEXT_SECONDARY),
        );
        for file in &check.compatible_files {
            col = col.push(
                text(format!("• {}", file.summary))
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::TEXT_PRIMARY),
            );
        }
    }

    if let Some(notice) = &check.upgrade_notice {
        col = col.push(
            container(
                text(notice)
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::SEVERITY_WARN),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(theme::notice_strip_container(true)),
        );
    }

    if !check.incompatible_files.is_empty() {
        col = col.push(
            text("Incompatible files skipped for this CLASSIC build:")
                .font(theme::INTER_BOLD)
                .size(11)
                .color(palette::SEVERITY_WARN),
        );
        for file in &check.incompatible_files {
            col = col.push(
                text(format!("• {}", file.summary))
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::TEXT_SECONDARY),
            );
        }
    }

    container(col)
        .width(Length::Fill)
        .padding(12)
        .style(theme::inset_code_container)
        .into()
}

/// Renders structured apply outcome lines from `classic-update-core`.
fn view_yaml_apply_card(apply: &YamlApplyDisplayContent) -> Element<'_, Message> {
    let mut col = Column::new().spacing(5).width(Length::Fill);
    col = col.push(
        text(&apply.headline)
            .font(theme::INTER_BOLD)
            .size(12)
            .color(severity_color(apply.severity)),
    );
    for line in &apply.detail_lines {
        col = col.push(
            text(line)
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        );
    }
    for line in &apply.installed_lines {
        col = col.push(
            text(format!("✓ {line}"))
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::ACCENT_PRIMARY),
        );
    }
    for line in &apply.failed_lines {
        col = col.push(
            text(format!("✕ {line}"))
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::SEVERITY_DANGER),
        );
    }

    container(col)
        .width(Length::Fill)
        .padding(10)
        .style(theme::inset_code_container)
        .into()
}

/// Renders structured per-file rollback summary lines from `classic-update-core`.
fn view_yaml_rollback_card(rollback: &YamlRollbackDisplayContent) -> Element<'_, Message> {
    let mut col = Column::new().spacing(5).width(Length::Fill);
    col = col.push(
        text(&rollback.headline)
            .font(theme::INTER_BOLD)
            .size(12)
            .color(severity_color(rollback.severity)),
    );
    for line in &rollback.detail_lines {
        col = col.push(
            text(format!("• {line}"))
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::TEXT_PRIMARY),
        );
    }

    container(col)
        .width(Length::Fill)
        .padding(10)
        .style(theme::inset_code_container)
        .into()
}

fn updates_card<'a>(title: &str, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(
        column![
            text(title.to_string())
                .font(theme::INTER_BOLD)
                .size(14)
                .color(palette::TEXT_PRIMARY),
            rule::horizontal(1).style(theme::subtle_rule),
            body.into(),
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(14)
    .style(theme::surface_card_container)
    .into()
}

fn severity_color(severity: UpdateDisplaySeverity) -> Color {
    match severity {
        UpdateDisplaySeverity::Success => palette::ACCENT_PRIMARY,
        UpdateDisplaySeverity::Notice => palette::ACCENT_LINK,
        UpdateDisplaySeverity::Warning => palette::SEVERITY_WARN,
        UpdateDisplaySeverity::Failure => palette::SEVERITY_DANGER,
        UpdateDisplaySeverity::Info => palette::TEXT_SECONDARY,
    }
}

fn severity_badge_style(severity: UpdateDisplaySeverity) -> fn(&iced::Theme) -> container::Style {
    match severity {
        UpdateDisplaySeverity::Success => theme::accent_badge_container,
        UpdateDisplaySeverity::Warning => theme::warn_badge_container,
        UpdateDisplaySeverity::Failure => theme::danger_notice_container,
        UpdateDisplaySeverity::Notice | UpdateDisplaySeverity::Info => theme::badge_container,
    }
}
