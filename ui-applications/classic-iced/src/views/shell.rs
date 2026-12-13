//! Variant A — Command Workbench persistent desktop shell chrome.
//!
//! Renders the 196 px left navigation rail, compact top context strip, conditional persistent
//! amber `Degraded User Settings` banner, active workspace content area (`Scan` workbench live in
//! PR 6; remaining workspaces in PRs 7–9), and dedicated bottom scan status/progress bar chrome.

use classic_update_core::AppNotificationDisplayContent;
use classic_user_settings_core::{CommitEligibility, UserSettings};
use iced::widget::{
    Column, Row, Space, button, column, container, image, progress_bar, row, rule, text,
};
use iced::{Alignment, Element, Length};

use crate::message::Message;
use crate::startup::CLASSIC_APP_VERSION;
use crate::state::results::ResultsState;
use crate::state::scan::ScanState;
use crate::state::settings::{AppUpdateState, SettingsState};
use crate::state::shell::{ShellState, Workspace};
use crate::theme::{self, layout, palette};
use crate::views::{results as results_view, scan as scan_view, settings as settings_view};

/// Renders the complete persistent desktop shell (without modal overlays).
pub fn view_shell<'a>(
    shell: &'a ShellState,
    scan: &'a ScanState,
    results: &'a ResultsState,
    settings_state: &'a SettingsState,
    settings: &'a UserSettings,
    scan_or_recovery_active: bool,
    logo_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let rail = view_navigation_rail(shell, logo_handle);

    let top_strip = view_top_context_strip(shell, settings_state, settings);

    let mut center_col = Column::new().width(Length::Fill).height(Length::Fill);
    center_col = center_col.push(top_strip);

    if let Some((display, dismissible)) = settings_state.app_updates.active_banner() {
        center_col = center_col.push(view_app_update_banner(display, dismissible));
    }

    if settings.commit_eligibility() == CommitEligibility::BlockedUntrusted {
        center_col = center_col.push(view_degraded_settings_banner(settings));
    }

    let workspace_body: Element<'a, Message> = match shell.active_workspace {
        Workspace::Scan => scan_view::view_scan_workspace(shell, scan, settings),
        Workspace::Results => results_view::view_results_workspace(shell, results),
        Workspace::Settings => settings_view::view_settings_workspace(
            settings_state,
            settings,
            scan_or_recovery_active,
        ),
        other => view_workspace_placeholder(other),
    };

    center_col = center_col.push(
        container(workspace_body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(20)
            .style(theme::canvas_container),
    );

    center_col = center_col.push(view_bottom_status_bar(shell, scan));

    row![rail, center_col]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Fixed `196 px` left navigation rail (`Scan`, `Results`, `Backups`, `Articles` + bottom
/// `Settings`, `Help`, `About`) with `3 px` left Pip-Boy green active-accent bar.
fn view_navigation_rail<'a>(
    shell: &'a ShellState,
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
        let disabled = shell.yaml_update_in_flight && !active;

        let badge: Option<Element<'a, Message>> = match workspace {
            Workspace::Scan if shell.is_scanning => Some(
                container(text("●").size(10).color(palette::ACCENT_PRIMARY))
                    .padding([0, 4])
                    .into(),
            ),
            Workspace::Results if shell.session_new_reports_count > 0 => Some(
                container(
                    text(shell.session_new_reports_count.to_string())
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
    let settings_badge: Option<Element<'a, Message>> = shell.settings_dirty.then(|| {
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
            (!shell.yaml_update_in_flight || settings_active)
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
    shell: &'a ShellState,
    settings_state: &'a SettingsState,
    settings: &'a UserSettings,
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
    if !shell.yaml_update_in_flight {
        game_pill = game_pill.on_press(Message::TopStripGameClicked);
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

    let papyrus_label = if shell.papyrus_active {
        "Papyrus Monitor: Active"
    } else {
        "Papyrus Monitor"
    };
    let papyrus_pill = button(text(papyrus_label).font(theme::INTER).size(12).color(
        if shell.papyrus_active {
            palette::ACCENT_PRIMARY
        } else {
            palette::TEXT_PRIMARY
        },
    ))
    .padding([5, 10])
    .style(theme::pill_button)
    .on_press(Message::TopStripPapyrusClicked);

    let mut check_updates_btn = button(
        text(if settings_state.app_updates.checking {
            "Checking…"
        } else {
            "Check Updates"
        })
        .font(theme::INTER)
        .size(12),
    )
    .padding([5, 10])
    .style(theme::pill_button);
    if !settings_state.app_updates.checking {
        check_updates_btn = check_updates_btn.on_press(Message::TopStripCheckUpdatesClicked);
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

/// Non-blocking App Update Notification banner rendered beneath the top context strip.
///
/// Renders `classic-update-core`'s Display Content and `resolve_cta_url`-validated `https://` CTA:
/// dismissible for the session on `UpdateAvailable`, persistent warning on `Deprecated`.
fn view_app_update_banner<'a>(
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

    if let Some(cta_url) = AppUpdateState::validated_cta_url(display) {
        content = content.push(
            button(text("Open Releases").font(theme::INTER_BOLD).size(12))
                .padding([4, 12])
                .style(if dismissible {
                    theme::primary_button
                } else {
                    theme::warn_button
                })
                .on_press(Message::OpenExternalUrl(cta_url)),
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

/// Placeholder workspace view for PR 5 (replaced with full workspaces in PRs 6–9).
fn view_workspace_placeholder(workspace: Workspace) -> Element<'static, Message> {
    let (heading, subtitle) = match workspace {
        Workspace::Scan => (
            "Scan Workbench",
            "Crash Log Scan Run, Game Files Scan, and Targeted Crash Log Queue will land in PR 6.",
        ),
        Workspace::Results => (
            "Results Viewer",
            "Resizable Autoscan Report list, search filter, and Markdown viewer will land in PR 7.",
        ),
        Workspace::Backups => (
            "Backups Manager",
            "Script Extender (XSE), ReShade, Vulkan, and ENB backup cards will land in PR 8.",
        ),
        Workspace::Articles => (
            "Curated Articles",
            "Curated Fallout 4 modding guides and reference links will land in PR 8.",
        ),
        Workspace::Settings => (
            "User Settings",
            "General, Scanning, Paths, and Updates settings panels will land in PR 9.",
        ),
    };

    container(
        column![
            text(heading)
                .font(theme::INTER_BOLD)
                .size(20)
                .color(palette::TEXT_PRIMARY),
            text(subtitle)
                .font(theme::INTER)
                .size(13)
                .color(palette::TEXT_SECONDARY),
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .padding(20)
    .style(theme::surface_card_container)
    .into()
}

/// Dedicated bottom scan status/progress bar chrome.
fn view_bottom_status_bar<'a>(shell: &'a ShellState, scan: &'a ScanState) -> Element<'a, Message> {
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

    if scan.active_scan.is_busy() {
        if let Some(percent) = scan.progress_percent {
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

        if scan.active_scan.shows_cancel_button() {
            let cancelling = scan.active_scan.is_cancelling();
            let cancel_label = if cancelling {
                "Cancelling…"
            } else {
                "Cancel"
            };
            let mut cancel_btn = button(text(cancel_label).font(theme::INTER_BOLD).size(11))
                .padding([4, 12])
                .style(theme::danger_button);
            if !cancelling {
                cancel_btn = cancel_btn.on_press(Message::CancelActiveScan);
            }
            bar = bar.push(cancel_btn);
        }
    } else if scan.latest_scan_summary.is_some() {
        bar = bar.push(
            button(text("View Scan Summary").font(theme::INTER_BOLD).size(11))
                .padding([4, 10])
                .style(theme::pill_button)
                .on_press(Message::OpenLatestScanSummary),
        );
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
