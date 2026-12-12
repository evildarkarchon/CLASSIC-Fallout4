//! Blocking modal sheet renderers (`Help`, `About`, `Degraded Settings Diagnostics`, and
//! `Decision` confirmation modals).

use classic_user_settings_core::UserSettings;
use classic_vocabulary::Vocabulary;
use iced::widget::{Column, Space, button, column, container, image, row, rule, scrollable, text};
use iced::{Alignment, Element, Length};

use crate::message::Message;
use crate::startup::CLASSIC_APP_VERSION;
use crate::state::modals::{ActiveModal, HelpModalContent};
use crate::theme::{self, palette};

const GITHUB_URL: &str = "https://github.com/evildarkarchon/CLASSIC-Fallout4";
const INTER_URL: &str = "https://rsms.me/inter/";
const SIL_OFL_URL: &str = "https://openfontlicense.org/";

/// Builds the modal card element for `modal` (to be hosted inside `widgets::modal::modal_overlay`).
pub fn view_modal<'a>(
    modal: &'a ActiveModal,
    settings: &'a UserSettings,
    logo_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    match modal {
        ActiveModal::Help { content } => view_help_modal(content),
        ActiveModal::About => view_about_modal(logo_handle),
        ActiveModal::DegradedSettingsDiagnostics => view_degraded_settings_modal(settings),
        ActiveModal::Decision {
            title,
            body,
            confirm_label,
            cancel_label,
            ..
        } => view_decision_modal(title, body, confirm_label, cancel_label),
    }
}

/// Formats structured diagnostics text for clipboard copy from the Degraded Settings modal.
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
fn view_about_modal<'a>(logo_handle: Option<&'a image::Handle>) -> Element<'a, Message> {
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

    let body = column![
        header_row,
        rule::horizontal(1).style(theme::subtle_rule),
        credits,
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

/// Renders a Decision / Confirmation modal (no backdrop dismiss, Escape maps to Cancel).
fn view_decision_modal<'a>(
    title: &'a str,
    body: &'a str,
    confirm_label: &'a str,
    cancel_label: &'a str,
) -> Element<'a, Message> {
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
                .style(theme::danger_button)
                .on_press(Message::ConfirmDecisionModal),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into(),
        480.0,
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
