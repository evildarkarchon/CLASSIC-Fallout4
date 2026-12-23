//! Variant A — Command Workbench persistent desktop shell chrome.
//!
//! Renders the 196 px left navigation rail, compact top context strip, conditional App Update
//! Notification banner, conditional persistent amber `Degraded User Settings` banner, active
//! workspace content area (`Scan`, `Results`, `Backups`, `Articles`, `Settings`), and dedicated
//! bottom scan status/progress bar chrome.
//!
//! All workspace badges and lock indicators are derived directly from the owning workspaces —
//! zero mirrored booleans or counters live on [`ShellState`].

use classic_user_settings_core::{CommitEligibility, UserSettings};
use iced::widget::{
    Column, Row, Space, button, column, container, image, progress_bar, row, rule, text,
};
use iced::{Alignment, Element, Length};

use crate::message::Message;
use crate::shell::signal::SettingsSection;
use crate::shell::state::{ShellState, Workspace};
use crate::startup::CLASSIC_APP_VERSION;
use crate::theme::{self, layout, palette};
use crate::workspaces::{
    articles, backups, papyrus, results, scan, settings as settings_ws, updates,
};

/// Renders the complete persistent desktop shell (without modal overlays).
#[allow(clippy::too_many_arguments)]
pub fn view_shell<'a>(
    shell: &'a ShellState,
    scan_ws: &'a scan::ScanWorkspace,
    results_ws: &'a results::ResultsWorkspace,
    backups_ws: &'a backups::BackupsWorkspace,
    settings_workspace: &'a settings_ws::SettingsWorkspace,
    updates_ws: &'a updates::UpdatesWorkspace,
    papyrus_ws: &'a papyrus::PapyrusWorkspace,
    settings: &'a UserSettings,
    logo_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let yaml_update_in_flight = updates_ws.is_yaml_update_in_flight();
    let scan_or_recovery_active = scan_ws.is_busy();

    let rail = view_navigation_rail(
        shell,
        scan_or_recovery_active,
        results_ws.unread_count(),
        settings_workspace.is_dirty(),
        yaml_update_in_flight,
        logo_handle,
    );

    let top_strip = view_top_context_strip(
        updates_ws,
        papyrus_ws.is_active(),
        settings,
        yaml_update_in_flight,
    );

    let mut center_col = Column::new().width(Length::Fill).height(Length::Fill);
    center_col = center_col.push(top_strip);

    if let Some(banner) = updates::view::view_active_app_update_banner(updates_ws) {
        center_col = center_col.push(banner.map(Message::Updates));
    }

    if settings.commit_eligibility() == CommitEligibility::BlockedUntrusted {
        center_col = center_col.push(view_degraded_settings_banner(settings));
    }

    let workspace_body: Element<'a, Message> = match shell.active_workspace {
        Workspace::Scan => scan::view::view(
            scan_ws,
            settings,
            yaml_update_in_flight,
            shell.shutting_down,
        )
        .map(Message::Scan),
        Workspace::Results => {
            results::view::view(results_ws, shell.clipboard_feedback.as_ref()).map(Message::Results)
        }
        Workspace::Backups => {
            backups::view::view(backups_ws, settings, scan_ws.is_game_files_scan_active())
                .map(Message::Backups)
        }
        Workspace::Articles => articles::view(Message::OpenExternalUrl),
        Workspace::Settings => settings_ws::view::view_settings_workspace(
            settings_workspace,
            settings,
            || {
                updates::view::view_updates_section(updates_ws, scan_or_recovery_active)
                    .map(Message::Updates)
            },
            Message::Settings,
        ),
    };

    center_col = center_col.push(
        container(workspace_body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(20)
            .style(theme::canvas_container),
    );

    center_col = center_col.push(view_bottom_status_bar(shell, scan_ws));

    row![rail, center_col]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Fixed `196 px` left navigation rail (`Scan`, `Results`, `Backups`, `Articles` + bottom
/// `Settings`, `Help`, `About`) with `3 px` left Pip-Boy green active-accent bar.
fn view_navigation_rail<'a>(
    shell: &'a ShellState,
    is_scanning: bool,
    unread_reports: usize,
    settings_dirty: bool,
    yaml_update_in_flight: bool,
    logo_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let brand_header = {
        let mut header_row = Row::new().spacing(10).align_y(Alignment::Center);
        if let Some(handle) = logo_handle {
            header_row = header_row.push(
                image(handle.clone())
                    .width(Length::Fixed(26.0))
                    .height(Length::Fixed(26.0)),
            );
        }
        header_row = header_row.push(
            column![
                text("CLASSIC")
                    .font(theme::INTER_BOLD)
                    .size(15)
                    .color(palette::TEXT_PRIMARY),
                text(format!("v{CLASSIC_APP_VERSION}"))
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::TEXT_MUTED),
            ]
            .spacing(1),
        );

        container(header_row).width(Length::Fill).padding([14, 14])
    };

    let section_label = container(
        text("WORKSPACES")
            .font(theme::INTER_BOLD)
            .size(10)
            .color(palette::TEXT_MUTED),
    )
    .padding([6, 14]);

    let mut primary_nav = Column::new().spacing(4).padding([0, 8]);
    for workspace in Workspace::PRIMARY {
        let active = shell.active_workspace == workspace;
        let disabled = yaml_update_in_flight && !active;

        let badge: Option<Element<'a, Message>> = match workspace {
            Workspace::Scan if is_scanning => Some(
                container(text("●").size(10).color(palette::ACCENT_PRIMARY))
                    .padding([0, 4])
                    .into(),
            ),
            Workspace::Results if unread_reports > 0 => Some(
                container(
                    text(unread_reports.to_string())
                        .font(theme::MONOSPACE)
                        .size(11)
                        .color(palette::ACCENT_PRIMARY),
                )
                .padding([1, 6])
                .style(theme::accent_badge_container)
                .into(),
            ),
            _ => None,
        };

        primary_nav = primary_nav.push(view_rail_item(
            workspace.label(),
            active,
            badge,
            (!disabled).then_some(Message::NavigateTo(workspace)),
        ));
    }

    let settings_active = shell.active_workspace == Workspace::Settings;
    let settings_badge: Option<Element<'a, Message>> = settings_dirty.then(|| {
        container(text("●").size(10).color(palette::SEVERITY_WARN))
            .padding([0, 4])
            .into()
    });

    let utility_nav = column![
        container(
            text("UTILITIES")
                .font(theme::INTER_BOLD)
                .size(10)
                .color(palette::TEXT_MUTED),
        )
        .padding([6, 6]),
        view_rail_item(
            Workspace::Settings.label(),
            settings_active,
            settings_badge,
            (!yaml_update_in_flight || settings_active)
                .then_some(Message::NavigateTo(Workspace::Settings)),
        ),
        view_rail_item("Help", false, None, Some(Message::OpenHelp)),
        view_rail_item("About", false, None, Some(Message::OpenAbout)),
    ]
    .spacing(4)
    .padding([8, 8]);

    container(
        column![
            brand_header,
            rule::horizontal(1).style(theme::subtle_rule),
            section_label,
            primary_nav,
            Space::new().height(Length::Fill),
            rule::horizontal(1).style(theme::subtle_rule),
            utility_nav,
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fixed(layout::RAIL_WIDTH))
    .height(Length::Fill)
    .style(theme::rail_container)
    .into()
}

/// One labeled left-rail navigation button with an optional `3 px` Pip-Boy green left indicator
/// bar when active.
fn view_rail_item<'a>(
    label: &'static str,
    active: bool,
    trailing_badge: Option<Element<'a, Message>>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let indicator: Element<'a, Message> = if active {
        container(Space::new().width(Length::Fixed(layout::RAIL_ACTIVE_BAR_WIDTH)))
            .height(Length::Fixed(18.0))
            .style(theme::rail_active_bar_container)
            .into()
    } else {
        Space::new()
            .width(Length::Fixed(layout::RAIL_ACTIVE_BAR_WIDTH))
            .height(Length::Fixed(18.0))
            .into()
    };

    let mut content = row![
        indicator,
        text(label)
            .font(if active {
                theme::INTER_BOLD
            } else {
                theme::INTER
            })
            .size(13),
        Space::new().width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(badge) = trailing_badge {
        content = content.push(badge);
    }

    let mut btn = button(content)
        .width(Length::Fill)
        .padding([8, 10])
        .style(theme::rail_item_button(active));

    if let Some(msg) = on_press {
        btn = btn.on_press(msg);
    }

    btn.into()
}

/// Compact top context strip displaying active game/version pill, conditional `FCX MODE` badge,
/// `Papyrus Monitor` toggle pill, and `Check Updates` trigger.
fn view_top_context_strip<'a>(
    updates_ws: &'a updates::UpdatesWorkspace,
    papyrus_active: bool,
    settings: &'a UserSettings,
    yaml_update_in_flight: bool,
) -> Element<'a, Message> {
    let game_name = settings.game_setup_settings().managed_game().display_name();
    let version_token = settings
        .game_setup_settings()
        .game_version_selection()
        .as_str()
        .to_ascii_uppercase();

    let mut game_pill = button(
        row![
            text(game_name)
                .font(theme::INTER_BOLD)
                .size(12)
                .color(palette::TEXT_PRIMARY),
            text("·").size(12).color(palette::TEXT_MUTED),
            text(version_token)
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::TEXT_SECONDARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([5, 10])
    .style(theme::pill_button);
    if !yaml_update_in_flight {
        game_pill = game_pill.on_press(Message::OpenSettingsSection(SettingsSection::General));
    }

    let mut left_group = Row::new()
        .spacing(8)
        .align_y(Alignment::Center)
        .push(game_pill);

    if settings.crash_log_scan_settings().fcx_mode() {
        left_group = left_group.push(
            container(
                text("FCX MODE")
                    .font(theme::INTER_BOLD)
                    .size(11)
                    .color(palette::ACCENT_PRIMARY),
            )
            .padding([4, 8])
            .style(theme::accent_badge_container),
        );
    }

    let papyrus_label = if papyrus_active {
        "Papyrus Monitor: Active"
    } else {
        "Papyrus Monitor"
    };
    let papyrus_pill = button(text(papyrus_label).font(theme::INTER).size(12).color(
        if papyrus_active {
            palette::ACCENT_PRIMARY
        } else {
            palette::TEXT_PRIMARY
        },
    ))
    .padding([5, 10])
    .style(theme::pill_button)
    .on_press(Message::Papyrus(papyrus::Message::OpenOrFocus));

    let checking_updates = updates_ws.is_app_check_in_flight();
    let mut check_updates_btn = button(
        text(if checking_updates {
            "Checking…"
        } else {
            "Check Updates"
        })
        .font(theme::INTER)
        .size(12),
    )
    .padding([5, 10])
    .style(theme::pill_button);
    if !checking_updates {
        check_updates_btn =
            check_updates_btn.on_press(Message::Updates(updates::Message::CheckAppUpdatesManual));
    }

    let strip = row![
        left_group,
        Space::new().width(Length::Fill),
        papyrus_pill,
        check_updates_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(strip)
        .width(Length::Fill)
        .height(Length::Fixed(layout::TOP_STRIP_HEIGHT))
        .padding([0, 16])
        .align_y(Alignment::Center)
        .style(theme::chrome_bar_container)
        .into()
}

/// Persistent amber banner rendered directly below the top context strip whenever
/// `UserSettings` is `CommitEligibility::BlockedUntrusted`.
fn view_degraded_settings_banner(settings: &UserSettings) -> Element<'_, Message> {
    let diag_count = settings.diagnostics().len();
    let summary = format!(
        "Degraded User Settings: running with safe read-only fallbacks ({diag_count} diagnostic{}).",
        if diag_count == 1 { "" } else { "s" }
    );

    let content = row![
        container(
            text("DEGRADED")
                .font(theme::INTER_BOLD)
                .size(10)
                .color(palette::SEVERITY_WARN),
        )
        .padding([2, 6])
        .style(theme::warn_badge_container),
        text(summary)
            .font(theme::INTER)
            .size(12)
            .color(palette::TEXT_PRIMARY),
        Space::new().width(Length::Fill),
        button(text("Details").font(theme::INTER_BOLD).size(12))
            .padding([4, 12])
            .style(theme::warn_button)
            .on_press(Message::OpenDegradedSettingsDetails),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(content)
        .width(Length::Fill)
        .padding([8, 16])
        .style(theme::warn_banner_container)
        .into()
}

/// Dedicated bottom scan status/progress bar chrome.
fn view_bottom_status_bar<'a>(
    shell: &'a ShellState,
    scan_ws: &'a scan::ScanWorkspace,
) -> Element<'a, Message> {
    let mut bar = row![
        text(&shell.bottom_status_text)
            .font(theme::INTER)
            .size(12)
            .color(palette::TEXT_SECONDARY),
        Space::new().width(Length::Fill),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if let Some(notice) = &shell.shell_notice {
        bar = bar.push(
            text(&notice.message)
                .font(theme::INTER_BOLD)
                .size(11)
                .color(palette::SEVERITY_WARN),
        );
    }

    let active_scan = scan_ws.active_scan_kind();
    if active_scan.is_busy() {
        if let Some(percent) = scan_ws.progress_percent() {
            let clamped = percent.clamp(0.0, 100.0);
            bar = bar.push(
                progress_bar(0.0..=100.0, clamped)
                    .length(Length::Fixed(140.0))
                    .girth(Length::Fixed(8.0))
                    .style(theme::scan_progress_bar),
            );
            bar = bar.push(
                text(format!("{clamped:.0}%"))
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::ACCENT_PRIMARY),
            );
        }

        if active_scan.shows_cancel_button() {
            let cancelling = active_scan.is_cancelling();
            let cancel_label = if cancelling {
                "Cancelling…"
            } else {
                "Cancel"
            };
            let mut cancel_btn = button(text(cancel_label).font(theme::INTER_BOLD).size(11))
                .padding([4, 12])
                .style(theme::danger_button);
            if !cancelling {
                cancel_btn = cancel_btn.on_press(Message::Scan(scan::Message::CancelActiveScan));
            }
            bar = bar.push(cancel_btn);
        }
    } else {
        if scan_ws.latest_game_setup_summary().is_some() {
            bar = bar.push(
                button(
                    text("View Game Setup Report")
                        .font(theme::INTER_BOLD)
                        .size(11),
                )
                .padding([4, 10])
                .style(theme::pill_button)
                .on_press(Message::Scan(scan::Message::OpenLatestGameSetupSummary)),
            );
        }
        if scan_ws.latest_scan_summary().is_some() {
            bar = bar.push(
                button(text("View Scan Summary").font(theme::INTER_BOLD).size(11))
                    .padding([4, 10])
                    .style(theme::pill_button)
                    .on_press(Message::Scan(scan::Message::OpenLatestScanSummary)),
            );
        }
    }

    if let Some(feedback) = &shell.clipboard_feedback {
        let color = if feedback.is_error {
            palette::SEVERITY_DANGER
        } else {
            palette::ACCENT_PRIMARY
        };
        bar = bar.push(
            text(&feedback.message)
                .font(theme::INTER_BOLD)
                .size(12)
                .color(color),
        );
    }

    container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(layout::BOTTOM_BAR_HEIGHT))
        .padding([0, 16])
        .align_y(Alignment::Center)
        .style(theme::chrome_bar_container)
        .into()
}
