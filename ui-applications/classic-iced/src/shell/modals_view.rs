//! Blocking modal sheet renderers (`Help`, `About`, `Degraded Settings Diagnostics`,
//! `Backups Folder Unavailable`, `Scan Summary`, `Local Ignore Recovery Decision`, unified
//! `Game Setup Intake`, `Dirty Settings Guard`, and `Decision` confirmation modals).

use classic_scangame_core::{GameSetupDisplaySeverity, GameSetupScanDisplayContent};
use classic_user_settings_core::UserSettings;
use classic_vocabulary::Vocabulary;
use iced::widget::{
    Column, Space, button, column, container, image, row, rule, scrollable, text, text_input,
};
use iced::{Alignment, Color, Element, Length};

use crate::message::Message;
use crate::shell::modals::{
    ActiveModal, DecisionKind, GameSetupIntakeModalState, HelpModalContent,
    LocalIgnoreRecoveryModalData, PendingSettingsLeave, ScanSummaryData,
};
use crate::shell::signal::SettingsSection;
use crate::startup::CLASSIC_APP_VERSION;
use crate::theme::{self, palette};
use crate::workspaces::scan::{Message as ScanMessage, presentation as scan_presentation};
use crate::workspaces::updates::{AppUpdateState, Message as UpdatesMessage};

const GITHUB_URL: &str = "https://github.com/evildarkarchon/CLASSIC-Fallout4";
const INTER_URL: &str = "https://rsms.me/inter/";
const SIL_OFL_URL: &str = "https://openfontlicense.org/";

/// Builds the modal card element for `modal` (to be hosted inside `widgets::modal::modal_overlay`).
pub fn view_modal<'a>(
    modal: &'a ActiveModal,
    settings: &'a UserSettings,
    app_updates: &'a AppUpdateState,
    logo_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    match modal {
        ActiveModal::Help { content } => view_help_modal(content),
        ActiveModal::About => view_about_modal(app_updates, logo_handle),
        ActiveModal::DegradedSettingsDiagnostics => view_degraded_settings_modal(settings),
        ActiveModal::BackupsFolderUnavailable => view_backups_folder_unavailable_modal(),
        ActiveModal::ScanSummary(summary) => view_scan_summary_modal(summary),
        ActiveModal::GameSetupSummary(display) => view_game_setup_summary_modal(display),
        ActiveModal::LocalIgnoreRecovery(data) => view_local_ignore_recovery_modal(data),
        ActiveModal::GameSetupIntake(state) => view_game_setup_intake_modal(state),
        ActiveModal::DirtySettingsGuard { target } => view_dirty_settings_guard_modal(*target),
        ActiveModal::Decision {
            kind,
            title,
            body,
            confirm_label,
            cancel_label,
        } => view_decision_modal(kind, title, body, confirm_label, cancel_label),
    }
}

/// Formats structured diagnostics text for clipboard copy from the Degraded Settings modal.
#[must_use]
pub fn format_degraded_diagnostics_text(settings: &UserSettings) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "Classification: {}",
        settings.classification().label()
    ));
    lines.push(format!(
        "Commit Eligibility: {}",
        settings.commit_eligibility().label()
    ));
    lines.push(format!(
        "Source Location: {}",
        settings.source().location().label()
    ));
    if let Some(path) = settings.source().path() {
        lines.push(format!("File Path: {}", path.display()));
    }
    if settings.diagnostics().is_empty() {
        lines.push("Diagnostics: (none)".to_string());
    } else {
        lines.push("Diagnostics:".to_string());
        for diag in settings.diagnostics() {
            lines.push(format!("  [{}] {}", diag.code(), diag.message()));
        }
    }
    lines.join("\n")
}

/// Renders the Informational `Help` modal populated from `classic-config-core`'s `help_popup_main`.
fn view_help_modal(content: &HelpModalContent) -> Element<'_, Message> {
    let body: Element<'_, Message> = match content {
        HelpModalContent::Loading => text("Loading help content…")
            .font(theme::INTER)
            .size(13)
            .color(palette::TEXT_SECONDARY)
            .into(),
        HelpModalContent::Loaded(help_text) => scrollable(
            container(
                text(help_text)
                    .font(theme::INTER)
                    .size(13)
                    .color(palette::TEXT_PRIMARY),
            )
            .width(Length::Fill)
            .padding([4, 8]),
        )
        .height(Length::Fixed(340.0))
        .into(),
        HelpModalContent::Error(err) => container(
            text(format!("Unable to load help text: {err}"))
                .font(theme::MONOSPACE)
                .size(12)
                .color(palette::SEVERITY_DANGER),
        )
        .width(Length::Fill)
        .padding(12)
        .style(theme::inset_code_container)
        .into(),
    };

    modal_frame(
        "CLASSIC Help",
        Some("Guidance from CLASSIC Main.yaml"),
        body,
        row![
            Space::new().width(Length::Fill),
            button(text("Close").font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(theme::secondary_button)
                .on_press(Message::DismissModal),
        ]
        .align_y(Alignment::Center)
        .into(),
        620.0,
    )
}

/// Renders the Informational `About` modal (`CLASSIC.ico`, version, credits, GitHub link, and
/// Inter SIL Open Font License 1.1 notice).
fn view_about_modal<'a>(
    app_updates: &'a AppUpdateState,
    logo_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let mut header_row = row![].spacing(14).align_y(Alignment::Center);
    if let Some(handle) = logo_handle {
        header_row = header_row.push(
            image(handle.clone())
                .width(Length::Fixed(52.0))
                .height(Length::Fixed(52.0)),
        );
    }
    header_row = header_row.push(
        column![
            text("CLASSIC")
                .font(theme::INTER_BOLD)
                .size(20)
                .color(palette::TEXT_PRIMARY),
            text("Crash Log Auto Scanner & Setup Integrity Checker")
                .font(theme::INTER)
                .size(13)
                .color(palette::TEXT_SECONDARY),
            text(format!("Version {CLASSIC_APP_VERSION}"))
                .font(theme::MONOSPACE)
                .size(12)
                .color(palette::ACCENT_PRIMARY),
        ]
        .spacing(2),
    );

    let credits = column![
        text("Developed by evildarkarchon")
            .font(theme::INTER)
            .size(13)
            .color(palette::TEXT_PRIMARY),
        text("Based on the original CLASSIC by Poet")
            .font(theme::INTER)
            .size(13)
            .color(palette::TEXT_SECONDARY),
        text("Special credits to wxMichael, kittivelae, and AtomicFallout757")
            .font(theme::INTER)
            .size(13)
            .color(palette::TEXT_SECONDARY),
        button(text(GITHUB_URL).font(theme::MONOSPACE).size(12))
            .padding([4, 0])
            .style(theme::link_button)
            .on_press(Message::OpenExternalUrl(GITHUB_URL.to_string())),
    ]
    .spacing(4);

    let font_notice = container(
        column![
            text("Typography Attribution")
                .font(theme::INTER_BOLD)
                .size(12)
                .color(palette::TEXT_PRIMARY),
            text(
                "UI font: Inter by Rasmus Andersson, licensed under the SIL Open Font License 1.1."
            )
            .font(theme::INTER)
            .size(12)
            .color(palette::TEXT_SECONDARY),
            row![
                button(text("Inter Typeface").font(theme::INTER).size(12))
                    .padding([2, 0])
                    .style(theme::link_button)
                    .on_press(Message::OpenExternalUrl(INTER_URL.to_string())),
                text("·").size(12).color(palette::TEXT_MUTED),
                button(
                    text("SIL Open Font License 1.1")
                        .font(theme::INTER)
                        .size(12)
                )
                .padding([2, 0])
                .style(theme::link_button)
                .on_press(Message::OpenExternalUrl(SIL_OFL_URL.to_string())),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(4),
    )
    .width(Length::Fill)
    .padding(12)
    .style(theme::inset_code_container);

    let mut check_updates_btn = button(
        text(if app_updates.checking {
            "Checking…"
        } else {
            "Check for Updates"
        })
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([6, 14])
    .style(theme::secondary_button);
    if !app_updates.checking {
        check_updates_btn =
            check_updates_btn.on_press(Message::Updates(UpdatesMessage::CheckAppUpdatesManual));
    }

    let mut updates_col = Column::new().spacing(6).push(
        row![
            text("Updates")
                .font(theme::INTER_BOLD)
                .size(12)
                .color(palette::TEXT_PRIMARY),
            Space::new().width(Length::Fill),
            check_updates_btn,
        ]
        .align_y(Alignment::Center),
    );
    if let Some(display) = &app_updates.latest_display {
        updates_col = updates_col.push(
            text(&display.headline)
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        );
        if let Some(cta_url) = AppUpdateState::actionable_cta_url(display) {
            updates_col = updates_col.push(
                button(text("Open Releases").font(theme::INTER_BOLD).size(12))
                    .padding([4, 10])
                    .style(theme::link_button)
                    .on_press(Message::OpenExternalUrl(cta_url.to_string())),
            );
        }
    }

    let updates_box = container(updates_col)
        .width(Length::Fill)
        .padding(10)
        .style(theme::inset_code_container);

    let body = column![
        header_row,
        rule::horizontal(1).style(theme::subtle_rule),
        credits,
        updates_box,
        font_notice,
    ]
    .spacing(14);

    modal_frame(
        "About CLASSIC",
        None,
        body.into(),
        row![
            Space::new().width(Length::Fill),
            button(text("Close").font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(theme::secondary_button)
                .on_press(Message::DismissModal),
        ]
        .align_y(Alignment::Center)
        .into(),
        520.0,
    )
}

/// Renders the Informational `Degraded User Settings` diagnostics modal (`Open Folder`,
/// `Copy Path`, `[code] message` list, and `Copy Diagnostics`).
fn view_degraded_settings_modal(settings: &UserSettings) -> Element<'_, Message> {
    let classification_label = settings.classification().label();
    let eligibility_label = settings.commit_eligibility().label();
    let source_path = settings.source().path();

    let mut path_section = Column::new().spacing(6);
    path_section = path_section.push(
        text("Settings File")
            .font(theme::INTER_BOLD)
            .size(12)
            .color(palette::TEXT_SECONDARY),
    );

    if let Some(path) = source_path {
        let path_str = path.display().to_string();
        let path_box = container(
            text(path_str.clone())
                .font(theme::MONOSPACE)
                .size(12)
                .color(palette::TEXT_PRIMARY),
        )
        .width(Length::Fill)
        .padding([8, 10])
        .style(theme::inset_code_container);

        let path_actions = row![
            button(text("Open Folder").font(theme::INTER).size(12))
                .padding([5, 12])
                .style(theme::secondary_button)
                .on_press(Message::RevealPath(path.to_path_buf())),
            button(text("Copy Path").font(theme::INTER).size(12))
                .padding([5, 12])
                .style(theme::secondary_button)
                .on_press(Message::CopyToClipboard {
                    label: "Path".to_string(),
                    text: path_str,
                }),
        ]
        .spacing(8);

        path_section = path_section.push(path_box).push(path_actions);
    } else {
        path_section = path_section.push(
            text("(No User Settings file path available)")
                .font(theme::MONOSPACE)
                .size(12)
                .color(palette::TEXT_MUTED),
        );
    }

    let mut diag_list = Column::new().spacing(6);
    if settings.diagnostics().is_empty() {
        diag_list = diag_list.push(
            text("No structured diagnostics were reported.")
                .font(theme::MONOSPACE)
                .size(12)
                .color(palette::TEXT_MUTED),
        );
    } else {
        for diag in settings.diagnostics() {
            diag_list = diag_list.push(
                text(format!("[{}] {}", diag.code(), diag.message()))
                    .font(theme::MONOSPACE)
                    .size(12)
                    .color(palette::TEXT_PRIMARY),
            );
        }
    }

    let diagnostics_panel = container(scrollable(diag_list).height(Length::Fixed(160.0)))
        .width(Length::Fill)
        .padding(10)
        .style(theme::inset_code_container);

    let summary_row = row![
        container(
            text(classification_label)
                .font(theme::INTER_BOLD)
                .size(11)
                .color(palette::SEVERITY_WARN),
        )
        .padding([3, 8])
        .style(theme::warn_badge_container),
        text(eligibility_label)
            .font(theme::INTER)
            .size(12)
            .color(palette::TEXT_SECONDARY),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let body = column![
        summary_row,
        path_section,
        text("Diagnostics")
            .font(theme::INTER_BOLD)
            .size(12)
            .color(palette::TEXT_SECONDARY),
        diagnostics_panel,
    ]
    .spacing(12);

    let full_diagnostics = format_degraded_diagnostics_text(settings);

    modal_frame(
        "Degraded User Settings Diagnostics",
        Some("Read-only fallback mode — fix or replace the file to re-enable saving"),
        body.into(),
        row![
            button(text("Copy Diagnostics").font(theme::INTER).size(12))
                .padding([7, 14])
                .style(theme::secondary_button)
                .on_press(Message::CopyToClipboard {
                    label: "Diagnostics".to_string(),
                    text: full_diagnostics,
                }),
            Space::new().width(Length::Fill),
            button(text("Close").font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(theme::secondary_button)
                .on_press(Message::DismissModal),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into(),
        600.0,
    )
}

/// Renders the Informational `Scan Summary` modal verbatim from ADR-0007 `DisplayLine`s with
/// clickable `file:` links, `Copy Summary`, and `Open Results` (when reports exist).
fn view_scan_summary_modal(summary: &ScanSummaryData) -> Element<'_, Message> {
    let lines_panel = container(
        scrollable(
            container(scan_presentation::view_display_lines(
                &summary.lines,
                Message::OpenPath,
                |label, text| Message::CopyToClipboard { label, text },
            ))
            .width(Length::Fill)
            .padding([4, 6]),
        )
        .height(Length::Fixed(320.0)),
    )
    .width(Length::Fill)
    .padding(10)
    .style(theme::inset_code_container);

    let plain_summary = scan_presentation::format_lines_plain(&summary.lines);

    let mut footer = row![
        button(text("Copy Summary").font(theme::INTER).size(12))
            .padding([7, 14])
            .style(theme::secondary_button)
            .on_press(Message::CopyToClipboard {
                label: "Summary".to_string(),
                text: plain_summary,
            }),
        Space::new().width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if summary.has_reports {
        footer = footer.push(
            button(text("Open Results").font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(theme::primary_button)
                .on_press(Message::Scan(ScanMessage::OpenResultsFromSummary)),
        );
    }

    footer = footer.push(
        button(text("Close").font(theme::INTER_BOLD).size(13))
            .padding([7, 16])
            .style(theme::secondary_button)
            .on_press(Message::DismissModal),
    );

    modal_frame(
        &summary.title,
        Some(&summary.headline),
        lines_panel.into(),
        footer.into(),
        680.0,
    )
}

/// Maps `classic-scangame-core`'s [`GameSetupDisplaySeverity`] to Command Workbench palette color.
const fn game_setup_severity_color(severity: GameSetupDisplaySeverity) -> Color {
    match severity {
        GameSetupDisplaySeverity::Info => palette::TEXT_SECONDARY,
        GameSetupDisplaySeverity::Notice => palette::ACCENT_LINK,
        GameSetupDisplaySeverity::Warning => palette::SEVERITY_WARN,
        GameSetupDisplaySeverity::Failure => palette::SEVERITY_DANGER,
        GameSetupDisplaySeverity::Success => palette::ACCENT_PRIMARY,
    }
}

/// Formats complete plain-text summary for clipboard copy from the `Game Setup Report` modal.
#[must_use]
pub fn format_game_setup_summary_text(display: &GameSetupScanDisplayContent) -> String {
    let mut sections = Vec::new();
    if !display.headline.is_empty() {
        sections.push(display.headline.clone());
    }
    if !display.detail_lines.is_empty() {
        sections.push(display.detail_lines.join("\n"));
    }
    let body = display.report_body.trim_end();
    if !body.is_empty() {
        sections.push(body.to_string());
    }
    sections.join("\n\n")
}

/// Renders the dedicated Informational `Game Setup Report` completion modal directly from
/// `classic-scangame-core`'s [`GameSetupScanDisplayContent`] (ADR-0035).
fn view_game_setup_summary_modal(display: &GameSetupScanDisplayContent) -> Element<'_, Message> {
    let mut body = Column::new().spacing(10).width(Length::Fill);

    body = body.push(
        text(&display.headline)
            .font(theme::INTER_BOLD)
            .size(13)
            .color(game_setup_severity_color(display.severity)),
    );

    if !display.detail_lines.is_empty() {
        let mut details = Column::new().spacing(4).width(Length::Fill);
        for line in &display.detail_lines {
            details = details.push(
                text(line)
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            );
        }
        body = body.push(details);
    }

    if display.report_written
        && let Some(path) = &display.report_path
    {
        let path_str = path.display().to_string();
        body = body.push(
            row![
                button(text(path_str.clone()).font(theme::MONOSPACE).size(11))
                    .padding([1, 2])
                    .style(theme::link_button)
                    .on_press(Message::OpenPath(path.clone())),
                button(text("Copy Path").font(theme::INTER).size(10))
                    .padding([2, 6])
                    .style(theme::secondary_button)
                    .on_press(Message::CopyToClipboard {
                        label: "Path".to_string(),
                        text: path_str,
                    }),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .wrap(),
        );
    } else if let Some(write_error) = &display.write_error {
        let (notice_color, notice_style): (Color, fn(&iced::Theme) -> container::Style) =
            if display.severity == GameSetupDisplaySeverity::Failure {
                (palette::SEVERITY_DANGER, theme::danger_notice_container)
            } else {
                (palette::SEVERITY_WARN, theme::warn_badge_container)
            };
        body = body.push(
            container(
                text(write_error)
                    .font(theme::INTER)
                    .size(12)
                    .color(notice_color),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(notice_style),
        );
    }

    let mut report_lines = Column::new().spacing(2).width(Length::Fill);
    let trimmed_body = display.report_body.trim_end();
    if trimmed_body.is_empty() {
        report_lines = report_lines.push(
            text("No report content available.")
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::TEXT_MUTED),
        );
    } else {
        for line in trimmed_body.lines() {
            report_lines = report_lines.push(
                text(line)
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::TEXT_PRIMARY),
            );
        }
    }
    body = body.push(
        container(
            scrollable(container(report_lines).width(Length::Fill).padding([4, 6]))
                .height(Length::Fixed(260.0)),
        )
        .width(Length::Fill)
        .padding(10)
        .style(theme::inset_code_container),
    );

    let plain_summary = format_game_setup_summary_text(display);
    let mut footer = row![
        button(text("Copy Summary").font(theme::INTER).size(12))
            .padding([7, 14])
            .style(theme::secondary_button)
            .on_press(Message::CopyToClipboard {
                label: "Summary".to_string(),
                text: plain_summary,
            }),
        Space::new().width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if display.report_written
        && let Some(path) = &display.report_path
    {
        footer = footer
            .push(
                button(text("Open Folder").font(theme::INTER).size(12))
                    .padding([7, 14])
                    .style(theme::secondary_button)
                    .on_press(Message::RevealPath(path.clone())),
            )
            .push(
                button(text("Open Report").font(theme::INTER_BOLD).size(13))
                    .padding([7, 16])
                    .style(theme::primary_button)
                    .on_press(Message::OpenPath(path.clone())),
            );
    }

    footer = footer.push(
        button(text("Close").font(theme::INTER_BOLD).size(13))
            .padding([7, 16])
            .style(theme::secondary_button)
            .on_press(Message::DismissModal),
    );

    modal_frame("Game Setup Report", None, body.into(), footer.into(), 680.0)
}

/// Formats complete plain-text details for clipboard copy from the `Local Ignore Recovery
/// Decision` modal.
#[must_use]
pub fn format_recovery_details_text(data: &LocalIgnoreRecoveryModalData) -> String {
    let mut sections = Vec::new();
    if let Some(msg) = &data.run_message {
        sections.push(msg.clone());
    }
    if !data.prompt.lines.is_empty() {
        sections.push(scan_presentation::format_lines_plain(&data.prompt.lines));
    }
    if !data.prompt.context_lines.is_empty() {
        sections.push(scan_presentation::format_lines_plain(
            &data.prompt.context_lines,
        ));
    }
    sections.join("\n\n")
}

/// Renders the blocking Decision-tier `Local Ignore Recovery Decision` modal (ADR-0007 / ADR-0009).
///
/// Renders `prompt.lines` and `prompt.context_lines` verbatim (with clickable `file:` links +
/// inline `Copy Path`), renders **only** `available == true` decisions, and binds safe default /
/// Escape to `Cancel Scan` (`settle(None)`).
fn view_local_ignore_recovery_modal(data: &LocalIgnoreRecoveryModalData) -> Element<'_, Message> {
    let mut body = Column::new().spacing(12).width(Length::Fill);

    body = body.push(scan_presentation::view_display_lines(
        &data.prompt.lines,
        Message::OpenPath,
        |label, text| Message::CopyToClipboard { label, text },
    ));

    let mut decisions_col = Column::new().spacing(8).width(Length::Fill);
    for desc in data.prompt.decisions.iter().filter(|d| d.available) {
        let description_text = scan_presentation::flatten_segments(&desc.description, true);
        let choice_card = container(
            column![
                button(text(desc.label).font(theme::INTER_BOLD).size(13))
                    .padding([7, 14])
                    .style(theme::secondary_button)
                    .on_press(Message::Scan(ScanMessage::SettleLocalIgnoreRecovery(Some(
                        desc.decision
                    )))),
                text(description_text)
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            ]
            .spacing(6)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding(10)
        .style(theme::file_chip_container);

        decisions_col = decisions_col.push(choice_card);
    }
    body = body.push(decisions_col);

    if !data.prompt.context_lines.is_empty() {
        body = body.push(
            text("Installed YAML Data")
                .font(theme::INTER_BOLD)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        );
        body = body.push(
            container(
                scrollable(
                    container(scan_presentation::view_display_lines(
                        &data.prompt.context_lines,
                        Message::OpenPath,
                        |label, text| Message::CopyToClipboard { label, text },
                    ))
                    .width(Length::Fill)
                    .padding([4, 6]),
                )
                .height(Length::Fixed(180.0)),
            )
            .width(Length::Fill)
            .padding(10)
            .style(theme::inset_code_container),
        );
    }

    let details_text = format_recovery_details_text(data);

    let footer = row![
        button(text("Copy Details").font(theme::INTER).size(12))
            .padding([7, 14])
            .style(theme::secondary_button)
            .on_press(Message::CopyToClipboard {
                label: "Recovery Details".to_string(),
                text: details_text,
            }),
        Space::new().width(Length::Fill),
        button(text("Cancel Scan").font(theme::INTER_BOLD).size(13))
            .padding([7, 16])
            .style(theme::danger_button)
            .on_press(Message::Scan(ScanMessage::SettleLocalIgnoreRecovery(None))),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    modal_frame(
        "Local Ignore Recovery Decision",
        data.run_message.as_deref(),
        body.into(),
        footer.into(),
        680.0,
    )
}

/// Renders the unified blocking first-run `Game Setup Intake` modal.
///
/// Combines pre-filled detected `Game Setup Path Update` proposals with missing/invalid Game and
/// Documents folder inputs, inline existence + restricted-path validation, and the expected XSE
/// loader hint from `classic-scangame-core`.
fn view_game_setup_intake_modal(state: &GameSetupIntakeModalState) -> Element<'_, Message> {
    // Game Folder section
    let mut game_label_row = row![
        text("Game Folder")
            .font(theme::INTER_BOLD)
            .size(12)
            .color(palette::TEXT_PRIMARY),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if state.game_root_proposed {
        game_label_row = game_label_row.push(
            container(
                text("Detected")
                    .font(theme::INTER_BOLD)
                    .size(10)
                    .color(palette::ACCENT_PRIMARY),
            )
            .padding([2, 6])
            .style(theme::accent_badge_container),
        );
    }

    let mut game_input = text_input(
        "Select your game installation folder…",
        &state.game_root_input,
    )
    .font(theme::MONOSPACE)
    .size(12)
    .padding([7, 10])
    .width(Length::Fill)
    .style(theme::workbench_text_input(state.game_root_error.is_some()));
    if !state.saving {
        game_input = game_input.on_input(Message::IntakeGameRootChanged);
    }

    let mut game_browse = button(text("Browse…").font(theme::INTER).size(12))
        .padding([7, 12])
        .style(theme::secondary_button);
    if !state.saving {
        game_browse = game_browse.on_press(Message::IntakeBrowseGameRoot);
    }

    let mut game_block = Column::new()
        .spacing(6)
        .width(Length::Fill)
        .push(game_label_row)
        .push(
            row![game_input, game_browse]
                .spacing(8)
                .align_y(Alignment::Center),
        );

    if let Some(err) = &state.game_root_error {
        game_block = game_block.push(
            text(err)
                .font(theme::INTER)
                .size(11)
                .color(palette::SEVERITY_DANGER),
        );
    }

    let xse_hint_text = if state.xse_loader_found {
        format!(
            "Expected XSE loader: {} ({}) — found in selected folder",
            state.expected_xse_loader, state.expected_xse_name
        )
    } else {
        format!(
            "Expected XSE loader: {} ({})",
            state.expected_xse_loader, state.expected_xse_name
        )
    };
    game_block = game_block.push(text(xse_hint_text).font(theme::MONOSPACE).size(11).color(
        if state.xse_loader_found {
            palette::ACCENT_PRIMARY
        } else {
            palette::TEXT_MUTED
        },
    ));

    // Documents Folder section
    let mut docs_label_row = row![
        text("Documents Folder")
            .font(theme::INTER_BOLD)
            .size(12)
            .color(palette::TEXT_PRIMARY),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if state.docs_root_proposed {
        docs_label_row = docs_label_row.push(
            container(
                text("Detected")
                    .font(theme::INTER_BOLD)
                    .size(10)
                    .color(palette::ACCENT_PRIMARY),
            )
            .padding([2, 6])
            .style(theme::accent_badge_container),
        );
    }

    let mut docs_input = text_input(
        "Select your Documents / INI folder (My Games)…",
        &state.docs_root_input,
    )
    .font(theme::MONOSPACE)
    .size(12)
    .padding([7, 10])
    .width(Length::Fill)
    .style(theme::workbench_text_input(state.docs_root_error.is_some()));
    if !state.saving {
        docs_input = docs_input.on_input(Message::IntakeDocsRootChanged);
    }

    let mut docs_browse = button(text("Browse…").font(theme::INTER).size(12))
        .padding([7, 12])
        .style(theme::secondary_button);
    if !state.saving {
        docs_browse = docs_browse.on_press(Message::IntakeBrowseDocsRoot);
    }

    let mut docs_block = Column::new()
        .spacing(6)
        .width(Length::Fill)
        .push(docs_label_row)
        .push(
            row![docs_input, docs_browse]
                .spacing(8)
                .align_y(Alignment::Center),
        );

    if let Some(err) = &state.docs_root_error {
        docs_block = docs_block.push(
            text(err)
                .font(theme::INTER)
                .size(11)
                .color(palette::SEVERITY_DANGER),
        );
    }

    let mut body = column![
        text(format!(
            "Configure the {} Game and Documents folders so FCX Mode, Backups, and Game Files scans can locate your installation.",
            state.game_display_name
        ))
        .font(theme::INTER)
        .size(12)
        .color(palette::TEXT_SECONDARY),
        game_block,
        docs_block,
    ]
    .spacing(14)
    .width(Length::Fill);

    if let Some(err) = &state.save_error {
        body = body.push(
            container(
                text(err)
                    .font(theme::INTER)
                    .size(11)
                    .color(palette::SEVERITY_DANGER),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(theme::inset_code_container),
        );
    }

    let mut skip_btn = button(text("Skip for Now").font(theme::INTER_BOLD).size(13))
        .padding([7, 16])
        .style(theme::secondary_button);
    if !state.saving {
        skip_btn = skip_btn.on_press(Message::IntakeSkipForNow);
    }

    let save_label = if state.saving {
        "Saving…"
    } else {
        "Save Setup Paths"
    };
    let mut save_btn = button(text(save_label).font(theme::INTER_BOLD).size(13))
        .padding([7, 16])
        .style(theme::primary_button);
    if state.can_save() {
        save_btn = save_btn.on_press(Message::IntakeSaveSetupPaths);
    }

    let footer = row![Space::new().width(Length::Fill), skip_btn, save_btn]
        .spacing(10)
        .align_y(Alignment::Center);

    modal_frame(
        "Game Setup Intake",
        Some("Confirm detected setup paths or select missing folders"),
        body.into(),
        footer.into(),
        620.0,
    )
}

/// Renders the Decision-tier `Dirty Settings Guard` modal (`Save & Leave` / `Discard` / `Stay`,
/// Escape → `Stay`, no backdrop dismiss).
fn view_dirty_settings_guard_modal(target: PendingSettingsLeave) -> Element<'static, Message> {
    let detail = match target {
        PendingSettingsLeave::Navigate(workspace) => format!(
            "You have unsaved changes in Settings. Save before switching to {}, discard your edits, or stay in Settings.",
            workspace.label()
        ),
        PendingSettingsLeave::CloseWindow(_) => {
            "You have unsaved changes in Settings. Save before exiting, discard your edits, or stay in Settings."
                .to_string()
        }
    };

    modal_frame(
        "Unsaved Settings Changes",
        None,
        text(detail)
            .font(theme::INTER)
            .size(13)
            .color(palette::TEXT_SECONDARY)
            .into(),
        row![
            Space::new().width(Length::Fill),
            button(text("Stay").font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(theme::secondary_button)
                .on_press(Message::DirtyGuardStay),
            button(text("Discard").font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(theme::danger_button)
                .on_press(Message::DirtyGuardDiscard),
            button(text("Save & Leave").font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(theme::primary_button)
                .on_press(Message::DirtyGuardSaveAndLeave),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into(),
        520.0,
    )
}

/// Renders a Decision / Confirmation modal (no backdrop dismiss, Escape maps to Cancel).
fn view_decision_modal<'a>(
    kind: &'a DecisionKind,
    title: &'a str,
    body: &'a str,
    confirm_label: &'a str,
    cancel_label: &'a str,
) -> Element<'a, Message> {
    let confirm_style = match kind {
        DecisionKind::ApplyYamlDataUpdates { .. } => theme::primary_button,
        DecisionKind::OverwriteBackup { .. } | DecisionKind::RestoreBackup { .. } => {
            theme::warn_button
        }
        DecisionKind::CancelActiveWorkAndExit
        | DecisionKind::DeleteReport { .. }
        | DecisionKind::RollbackYamlDataUpdate
        | DecisionKind::RemoveBackup { .. } => theme::danger_button,
    };

    modal_frame(
        title,
        None,
        text(body)
            .font(theme::INTER)
            .size(13)
            .color(palette::TEXT_SECONDARY)
            .into(),
        row![
            Space::new().width(Length::Fill),
            button(text(cancel_label).font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(theme::secondary_button)
                .on_press(Message::CancelDecisionModal),
            button(text(confirm_label).font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(confirm_style)
                .on_press(Message::ConfirmDecisionModal),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into(),
        500.0,
    )
}

/// Renders the Informational modal when `Open CLASSIC Backups` resolves to `None`, offering a
/// direct jump to `Settings → Paths`.
fn view_backups_folder_unavailable_modal() -> Element<'static, Message> {
    let body = column![
        text(
            "CLASSIC could not locate a backups directory because no valid Game Folder is configured and no existing CLASSIC Backup directory was found."
        )
        .font(theme::INTER)
        .size(13)
        .color(palette::TEXT_SECONDARY),
        text(
            "Configure your Game Installation Folder in Settings → Paths to create and open <Game Folder>/CLASSIC_Backups."
        )
        .font(theme::INTER)
        .size(12)
        .color(palette::TEXT_MUTED),
    ]
    .spacing(8);

    modal_frame(
        "CLASSIC Backups Folder Unavailable",
        None,
        body.into(),
        row![
            Space::new().width(Length::Fill),
            button(text("Close").font(theme::INTER_BOLD).size(13))
                .padding([7, 16])
                .style(theme::secondary_button)
                .on_press(Message::DismissModal),
            button(
                text("Open Settings → Paths")
                    .font(theme::INTER_BOLD)
                    .size(13)
            )
            .padding([7, 16])
            .style(theme::primary_button)
            .on_press(Message::OpenSettingsSection(SettingsSection::Paths)),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into(),
        520.0,
    )
}

/// Shared Command Workbench modal sheet chrome: header, body, and `#0E1116` footer strip.
fn modal_frame<'a>(
    title: &'a str,
    subtitle: Option<&'a str>,
    body: Element<'a, Message>,
    footer: Element<'a, Message>,
    width: f32,
) -> Element<'a, Message> {
    let mut header = Column::new().spacing(2).push(
        text(title)
            .font(theme::INTER_BOLD)
            .size(16)
            .color(palette::TEXT_PRIMARY),
    );
    if let Some(sub) = subtitle {
        header = header.push(
            text(sub)
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        );
    }

    let card = column![
        container(header).width(Length::Fill).padding([16, 20]),
        rule::horizontal(1).style(theme::subtle_rule),
        container(body).width(Length::Fill).padding([16, 20]),
        container(footer)
            .width(Length::Fill)
            .padding([12, 20])
            .style(theme::modal_footer_container),
    ]
    .width(Length::Fixed(width));

    container(card).style(theme::modal_card_container).into()
}
