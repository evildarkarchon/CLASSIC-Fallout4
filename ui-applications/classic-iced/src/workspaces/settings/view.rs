//! `Settings` workspace Display Layout (`General`, `Scanning`, `Paths`, plus a caller-provided
//! `Updates` slot).
//!
//! Layout: left vertical sub-navigation (`172 px`) + scrollable detail pane + sticky bottom
//! action bar (`Reset to Defaults` left; sync/dirty status + `Discard` + `Save Settings` right).
//!
//! Deliberately carries **zero** dependency on `crate::workspaces::updates`: the `Updates` section
//! body is supplied lazily by the caller as an opaque `Element<'a, M>`.

use classic_user_settings_core::{
    CommitEligibility, GameVersionSelection, MAX_CONCURRENT_SCANS_MAX, Revision, UpdateSource,
    UserSettings,
};
use classic_version_registry_core::VersionRegistry;
use classic_vocabulary::Vocabulary;
use iced::widget::{
    Column, Row, Space, button, checkbox, column, container, row, rule, scrollable, text,
    text_input,
};
use iced::{Alignment, Element, Length};

use crate::shell::signal::SettingsSection;
use crate::shell::state::is_missing_settings_fallback;
use crate::theme::{self, layout, palette};
use crate::workspaces::settings::{
    FieldEdit, Message, SettingsFilePicker, SettingsFolderPicker, SettingsWorkspace,
};

const SETTINGS_SUBNAV_WIDTH: f32 = 172.0;

/// Renders the complete `Settings` workspace: sub-nav + scrollable body + sticky bottom footer.
///
/// The `Settings → Updates` body is rendered lazily via `updates_section` so `settings::view`
/// remains completely decoupled from `workspaces::updates`.
pub fn view_settings_workspace<'a, M, F>(
    workspace: &'a SettingsWorkspace,
    settings: &'a UserSettings,
    updates_section: impl FnOnce() -> Element<'a, M>,
    map_message: F,
) -> Element<'a, M>
where
    M: 'a,
    F: Fn(Message) -> M + Copy + 'a,
{
    let subnav = view_subnav(workspace.active_section()).map(map_message);
    let detail_pane = view_detail_pane(workspace, settings, updates_section, map_message);
    let footer = view_sticky_footer(workspace, settings).map(map_message);

    let main_split = row![
        subnav,
        rule::vertical(1).style(theme::subtle_rule),
        detail_pane,
    ]
    .spacing(16)
    .width(Length::Fill)
    .height(Length::Fill);

    column![
        main_split,
        rule::horizontal(1).style(theme::subtle_rule),
        footer,
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Vertical left sub-navigation (`General`, `Scanning`, `Paths`, `Updates`).
fn view_subnav<'a>(active_section: SettingsSection) -> Element<'a, Message> {
    let mut nav_col = Column::new()
        .spacing(4)
        .width(Length::Fixed(SETTINGS_SUBNAV_WIDTH))
        .push(
            text("User Settings")
                .font(theme::INTER_BOLD)
                .size(16)
                .color(palette::TEXT_PRIMARY),
        )
        .push(
            text("SECTIONS")
                .font(theme::INTER_BOLD)
                .size(10)
                .color(palette::TEXT_MUTED),
        )
        .push(Space::new().height(Length::Fixed(4.0)));

    for section in SettingsSection::ALL {
        let active = section == active_section;
        let indicator: Element<'a, Message> = if active {
            container(Space::new().width(Length::Fixed(layout::RAIL_ACTIVE_BAR_WIDTH)))
                .height(Length::Fixed(16.0))
                .style(theme::rail_active_bar_container)
                .into()
        } else {
            Space::new()
                .width(Length::Fixed(layout::RAIL_ACTIVE_BAR_WIDTH))
                .height(Length::Fixed(16.0))
                .into()
        };

        let content = row![
            indicator,
            text(section.label())
                .font(if active {
                    theme::INTER_BOLD
                } else {
                    theme::INTER
                })
                .size(13),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        nav_col = nav_col.push(
            button(content)
                .width(Length::Fill)
                .padding([8, 10])
                .style(theme::rail_item_button(active))
                .on_press(Message::SelectSection(section)),
        );
    }

    nav_col.into()
}

/// Scrollable right-hand detail pane with inline status/conflict banners and active section body.
fn view_detail_pane<'a, M, F>(
    workspace: &'a SettingsWorkspace,
    settings: &'a UserSettings,
    updates_section: impl FnOnce() -> Element<'a, M>,
    map_message: F,
) -> Element<'a, M>
where
    M: 'a,
    F: Fn(Message) -> M + Copy + 'a,
{
    let active_section = workspace.active_section();

    let mut content = Column::new()
        .spacing(14)
        .width(Length::Fill)
        .padding(iced::Padding {
            top: 0.0,
            right: 12.0,
            bottom: 8.0,
            left: 0.0,
        });

    content = content.push(
        column![
            text(active_section.label())
                .font(theme::INTER_BOLD)
                .size(18)
                .color(palette::TEXT_PRIMARY),
            text(section_subtitle(active_section))
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        ]
        .spacing(3),
    );

    if settings.commit_eligibility() == CommitEligibility::BlockedUntrusted {
        content = content.push(view_blocked_untrusted_notice(workspace.reloading).map(map_message));
    }

    if let Some(conflict) = &workspace.conflict {
        content = content.push(
            view_conflict_banner(
                &conflict.expected_revision,
                &conflict.actual_revision,
                workspace.reloading,
            )
            .map(map_message),
        );
    }

    if !workspace.rejection_diagnostics.is_empty() {
        let mut diag_col = Column::new().spacing(4).push(
            text("Settings update rejected:")
                .font(theme::INTER_BOLD)
                .size(12)
                .color(palette::SEVERITY_DANGER),
        );
        for line in &workspace.rejection_diagnostics {
            diag_col = diag_col.push(
                text(line)
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::TEXT_PRIMARY),
            );
        }
        content = content.push(
            container(diag_col)
                .width(Length::Fill)
                .padding(10)
                .style(theme::danger_notice_container),
        );
    }

    if let Some(err) = &workspace.save_error {
        content = content.push(
            container(
                text(err)
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::SEVERITY_DANGER),
            )
            .width(Length::Fill)
            .padding(10)
            .style(theme::danger_notice_container),
        );
    }

    if !workspace.commit_diagnostics.is_empty() {
        let mut diag_col = Column::new().spacing(4).push(
            text("Settings saved with additional effect diagnostics:")
                .font(theme::INTER_BOLD)
                .size(12)
                .color(palette::SEVERITY_WARN),
        );
        for line in &workspace.commit_diagnostics {
            diag_col = diag_col.push(
                text(line)
                    .font(theme::MONOSPACE)
                    .size(11)
                    .color(palette::TEXT_PRIMARY),
            );
        }
        content = content.push(
            container(diag_col)
                .width(Length::Fill)
                .padding(10)
                .style(theme::notice_strip_container(true)),
        );
    }

    if let Some(msg) = &workspace.save_status_message {
        content = content.push(
            container(
                text(msg)
                    .font(theme::INTER)
                    .size(12)
                    .color(palette::ACCENT_PRIMARY),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(theme::notice_strip_container(false)),
        );
    }

    let section_body: Element<'a, M> = match active_section {
        SettingsSection::General => view_general_section(workspace).map(map_message),
        SettingsSection::Scanning => view_scanning_section(workspace).map(map_message),
        SettingsSection::Paths => view_paths_section(workspace).map(map_message),
        SettingsSection::Updates => updates_section(),
    };
    content = content.push(section_body);

    scrollable(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn section_subtitle(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::General => "Game version mode and startup update preferences.",
        SettingsSection::Scanning => {
            "Crash log analysis flags, unsolved log handling, and concurrency."
        }
        SettingsSection::Paths => {
            "Game installation, Documents/INI, mods, custom scan, and FormID database paths."
        }
        SettingsSection::Updates => {
            "Payload-free App Update Notifications and reviewed YAML Data Update Channel."
        }
    }
}

fn view_blocked_untrusted_notice<'a>(reloading: bool) -> Element<'a, Message> {
    let mut reload_btn = button(
        text(if reloading {
            "Reloading…"
        } else {
            "Reload Latest Settings"
        })
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([5, 12])
    .style(theme::secondary_button);
    if !reloading {
        reload_btn = reload_btn.on_press(Message::ReloadLatest);
    }

    container(
        row![
            text("User Settings are in read-only degraded mode. Repair CLASSIC Settings.yaml on disk, then reload to re-enable saving.")
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_PRIMARY)
                .width(Length::Fill),
            button(text("Details").font(theme::INTER_BOLD).size(12))
                .padding([5, 12])
                .style(theme::warn_button)
                .on_press(Message::OpenDegradedDetails),
            reload_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(10)
    .style(theme::notice_strip_container(true))
    .into()
}

/// Inline optimistic-concurrency conflict banner naming expected and actual revisions with an
/// explicit `Reload Latest Settings` recovery button.
fn view_conflict_banner<'a>(
    expected: &Revision,
    actual: &Revision,
    reloading: bool,
) -> Element<'a, Message> {
    let expected_token = expected.token();
    let actual_token = actual.token();

    let mut reload_btn = button(
        text(if reloading {
            "Reloading…"
        } else {
            "Reload Latest Settings"
        })
        .font(theme::INTER_BOLD)
        .size(12),
    )
    .padding([6, 14])
    .style(theme::warn_button);
    if !reloading {
        reload_btn = reload_btn.on_press(Message::ReloadLatest);
    }

    container(
        column![
            row![
                text("Settings Conflict Detected")
                    .font(theme::INTER_BOLD)
                    .size(13)
                    .color(palette::SEVERITY_WARN),
                Space::new().width(Length::Fill),
                reload_btn,
            ]
            .align_y(Alignment::Center),
            text("CLASSIC Settings.yaml changed on disk since these settings were loaded. Your edits were not overwritten.")
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_PRIMARY),
            text(format!("Expected revision: {expected_token}"))
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::TEXT_SECONDARY),
            text(format!("Found revision:    {actual_token}"))
                .font(theme::MONOSPACE)
                .size(11)
                .color(palette::TEXT_SECONDARY),
        ]
        .spacing(4)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(12)
    .style(theme::notice_strip_container(true))
    .into()
}

/// `Settings → General` panel.
fn view_general_section(workspace: &SettingsWorkspace) -> Element<'_, Message> {
    let locked = workspace.saving || workspace.reloading;

    let mut version_buttons = Row::new().spacing(8).align_y(Alignment::Center);
    for &version in GameVersionSelection::VARIANTS {
        let selected = workspace.draft.game_version_selection == version;
        let mut btn = button(text(version.label()).font(theme::INTER_BOLD).size(12))
            .padding([6, 12])
            .style(theme::option_pill_button(selected));
        if !locked {
            btn = btn.on_press(Message::Edit(FieldEdit::GameVersion(version)));
        }
        version_buttons = version_buttons.push(btn);
    }

    // Managed Game selector is hidden while only Fallout 4 is supported;
    // `SettingsDraft::managed_game` and `FieldEdit::ManagedGame` remain wired for
    // future multi-game support.
    let game_card = settings_card(
        "Game Configuration",
        column![
            field_label(
                "Game Version",
                "Auto detects your installed binary version at scan time."
            ),
            version_buttons,
        ]
        .spacing(8),
    );

    let mut update_source_buttons = Row::new().spacing(8).align_y(Alignment::Center);
    for &source in UpdateSource::VARIANTS {
        let selected = workspace.draft.update_source == source;
        let mut btn = button(text(source.label()).font(theme::INTER_BOLD).size(12))
            .padding([6, 12])
            .style(theme::option_pill_button(selected));
        if !locked {
            btn = btn.on_press(Message::Edit(FieldEdit::UpdateSource(source)));
        }
        update_source_buttons = update_source_buttons.push(btn);
    }

    let update_check_toggle = settings_checkbox(
        "Check for Updates on Startup",
        workspace.draft.update_check,
        !locked,
        |enabled| Message::Edit(FieldEdit::UpdateCheck(enabled)),
    );

    let updates_pref_card = settings_card(
        "Update Preferences",
        column![
            update_check_toggle,
            text("Performs a non-blocking, payload-free release notification check on startup and enables manual YAML Data Update Channel checks.")
                .font(theme::INTER)
                .size(11)
                .color(palette::TEXT_SECONDARY),
            Space::new().height(Length::Fixed(6.0)),
            field_label(
                "Update Source",
                "Compatibility source preference stored in User Settings."
            ),
            update_source_buttons,
        ]
        .spacing(8),
    );

    column![game_card, updates_pref_card]
        .spacing(12)
        .width(Length::Fill)
        .into()
}

/// `Settings → Scanning` panel.
fn view_scanning_section(workspace: &SettingsWorkspace) -> Element<'_, Message> {
    let locked = workspace.saving || workspace.reloading;
    let draft = &workspace.draft;

    let concurrency_val = draft.max_concurrent_scans;
    let concurrency_text = if concurrency_val == 0 {
        "0 (Auto)".to_string()
    } else {
        concurrency_val.to_string()
    };

    let mut dec_btn = button(text("-").font(theme::INTER_BOLD).size(13))
        .padding([4, 12])
        .style(theme::secondary_button);
    if !locked && concurrency_val > 0 {
        dec_btn = dec_btn.on_press(Message::Edit(FieldEdit::MaxConcurrentScans(
            concurrency_val.saturating_sub(1),
        )));
    }

    let mut inc_btn = button(text("+").font(theme::INTER_BOLD).size(13))
        .padding([4, 12])
        .style(theme::secondary_button);
    if !locked && concurrency_val < MAX_CONCURRENT_SCANS_MAX {
        inc_btn = inc_btn.on_press(Message::Edit(FieldEdit::MaxConcurrentScans(
            (concurrency_val + 1).min(MAX_CONCURRENT_SCANS_MAX),
        )));
    }

    let mut auto_btn = button(text("Auto (0)").font(theme::INTER).size(12))
        .padding([4, 10])
        .style(theme::secondary_button);
    if !locked && concurrency_val != 0 {
        auto_btn = auto_btn.on_press(Message::Edit(FieldEdit::MaxConcurrentScans(0)));
    }

    let behavior_card = settings_card(
        "Crash Log Scan Behavior",
        column![
            settings_checkbox("FCX Mode", draft.fcx_mode, !locked, |v| {
                Message::Edit(FieldEdit::FcxMode(v))
            }),
            text("Enable File Check eXtended local integrity checks for your own game installation.")
                .font(theme::INTER)
                .size(11)
                .color(palette::TEXT_SECONDARY),
            settings_checkbox("Simplify Logs", draft.simplify_logs, !locked, |v| {
                Message::Edit(FieldEdit::SimplifyLogs(v))
            }),
            text("Write a -simple copy with redundant lines removed to Simplified Logs without altering originals.")
                .font(theme::INTER)
                .size(11)
                .color(palette::TEXT_SECONDARY),
            settings_checkbox(
                "Show Scan Statistics",
                draft.show_statistics,
                !locked,
                |v| Message::Edit(FieldEdit::ShowStatistics(v)),
            ),
            settings_checkbox(
                "Show FormID Values",
                draft.formid_value_lookup,
                !locked,
                |v| Message::Edit(FieldEdit::FormIdValueLookup(v)),
            ),
            settings_checkbox(
                "Auto Switch to Results After Scan",
                draft.auto_switch_after_scan,
                !locked,
                |v| Message::Edit(FieldEdit::AutoSwitchAfterScan(v)),
            ),
            Space::new().height(Length::Fixed(4.0)),
            field_label(
                "Max Concurrent Scans",
                &format!(
                    "0 selects adaptive CPU-based concurrency (range 0–{MAX_CONCURRENT_SCANS_MAX})."
                ),
            ),
            row![
                dec_btn,
                container(
                    text(concurrency_text)
                        .font(theme::MONOSPACE)
                        .size(12)
                        .color(palette::TEXT_PRIMARY)
                )
                .padding([5, 14])
                .style(theme::inset_code_container),
                inc_btn,
                auto_btn,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(8),
    );

    let unsolved_card = settings_card(
        "Unsolved Logs",
        column![
            settings_checkbox(
                "Move Unsolved Logs",
                draft.move_unsolved_logs,
                !locked,
                |v| Message::Edit(FieldEdit::MoveUnsolvedLogs(v)),
            ),
            text("Move unsolved Crash Logs and their Autoscan Reports after Standard scans.")
                .font(theme::INTER)
                .size(11)
                .color(palette::TEXT_SECONDARY),
            path_field(
                "Unsolved Logs Destination",
                "Optional absolute folder. Leave empty to use CLASSIC Backup/Unsolved Logs.",
                &draft.unsolved_logs_destination,
                "Leave empty for canonical destination…",
                workspace.unsolved_logs_destination_error.as_deref(),
                !locked,
                |v| Message::Edit(FieldEdit::UnsolvedLogsDestination(v)),
                Message::BrowseFolder(SettingsFolderPicker::UnsolvedLogsDestination),
                Message::Edit(FieldEdit::UnsolvedLogsDestination(String::new())),
            ),
        ]
        .spacing(8),
    );

    column![behavior_card, unsolved_card]
        .spacing(12)
        .width(Length::Fill)
        .into()
}

/// `Settings → Paths` panel.
fn view_paths_section(workspace: &SettingsWorkspace) -> Element<'_, Message> {
    let locked = workspace.saving || workspace.reloading;
    let draft = &workspace.draft;

    let expected_exe = VersionRegistry::embedded()
        .resolve_executable_name(draft.managed_game, draft.game_version_selection.as_str());
    let exe_hint = format!(
        "Optional executable override. Normalized against Game Folder on save (default: {expected_exe})."
    );

    let game_paths_card = settings_card(
        "Game & Documents Folders",
        column![
            path_field(
                "Game Folder",
                "Absolute path to your managed game installation directory.",
                &draft.game_root,
                "Path to game installation folder…",
                None,
                !locked,
                |v| Message::Edit(FieldEdit::GameRoot(v)),
                Message::BrowseFolder(SettingsFolderPicker::GameRoot),
                Message::Edit(FieldEdit::GameRoot(String::new())),
            ),
            path_field(
                "Game Executable",
                &exe_hint,
                &draft.game_executable,
                "Optional path to game executable…",
                None,
                !locked,
                |v| Message::Edit(FieldEdit::GameExecutable(v)),
                Message::BrowseFile(SettingsFilePicker::GameExecutable),
                Message::Edit(FieldEdit::GameExecutable(String::new())),
            ),
            path_field(
                "Documents / INI Folder",
                "Absolute path to your game Documents folder (My Games). Leave empty for auto-detect.",
                &draft.documents_root,
                "Leave empty for auto-detect…",
                None,
                !locked,
                |v| Message::Edit(FieldEdit::DocumentsRoot(v)),
                Message::BrowseFolder(SettingsFolderPicker::DocumentsRoot),
                Message::Edit(FieldEdit::DocumentsRoot(String::new())),
            ),
        ]
        .spacing(12),
    );

    let scan_paths_card = settings_card(
        "Scan, Mod & Telemetry Paths",
        column![
            path_field(
                "Staging Mods Folder",
                "Optional path to your mod manager staging or extracted mods folder.",
                &draft.mods_folder,
                "Leave empty if unused…",
                None,
                !locked,
                |v| Message::Edit(FieldEdit::ModsFolder(v)),
                Message::BrowseFolder(SettingsFolderPicker::ModsFolder),
                Message::Edit(FieldEdit::ModsFolder(String::new())),
            ),
            path_field(
                "Custom Scan Folder",
                "Optional extra absolute folder scanned for Crash Logs (validated inline).",
                &draft.custom_scan_folder,
                "Leave empty for default Crash Logs discovery…",
                workspace.custom_scan_error.as_deref(),
                !locked,
                |v| Message::Edit(FieldEdit::CustomScanFolder(v)),
                Message::BrowseFolder(SettingsFolderPicker::CustomScanFolder),
                Message::Edit(FieldEdit::CustomScanFolder(String::new())),
            ),
            path_field(
                "Papyrus Log Path",
                "Optional explicit path to Papyrus.0.log (leave empty to derive from Documents Folder).",
                &draft.papyrus_log_path,
                "Leave empty to derive from Documents Folder…",
                None,
                !locked,
                |v| Message::Edit(FieldEdit::PapyrusLogPath(v)),
                Message::BrowseFile(SettingsFilePicker::PapyrusLogPath),
                Message::Edit(FieldEdit::PapyrusLogPath(String::new())),
            ),
        ]
        .spacing(12),
    );

    let mut formid_rows = Column::new().spacing(6).width(Length::Fill);
    if draft.formid_databases.is_empty() {
        formid_rows = formid_rows.push(
            text("No additional FormID databases configured (the built-in database is always included).")
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_MUTED),
        );
    } else {
        for (idx, path) in draft.formid_databases.iter().enumerate() {
            let mut remove_btn = button(text("Remove").font(theme::INTER).size(11))
                .padding([4, 10])
                .style(theme::danger_button);
            if !locked {
                remove_btn =
                    remove_btn.on_press(Message::Edit(FieldEdit::RemoveFormIdDatabase(idx)));
            }
            formid_rows = formid_rows.push(
                container(
                    row![
                        text(path)
                            .font(theme::MONOSPACE)
                            .size(11)
                            .color(palette::TEXT_PRIMARY)
                            .width(Length::Fill),
                        remove_btn,
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([6, 10])
                .style(theme::file_chip_container),
            );
        }
    }

    let mut add_db_btn = button(text("Add Database…").font(theme::INTER_BOLD).size(12))
        .padding([6, 12])
        .style(theme::secondary_button);
    if !locked {
        add_db_btn = add_db_btn.on_press(Message::BrowseFormIdDatabases);
    }

    let formid_card = settings_card(
        &format!(
            "Additional FormID Databases ({})",
            draft.managed_game.display_name()
        ),
        column![
            text("The built-in database is always included. Add extra .db / .sqlite databases here if needed.")
                .font(theme::INTER)
                .size(11)
                .color(palette::TEXT_SECONDARY),
            formid_rows,
            row![add_db_btn].align_y(Alignment::Center),
        ]
        .spacing(8),
    );

    column![game_paths_card, scan_paths_card, formid_card]
        .spacing(12)
        .width(Length::Fill)
        .into()
}

/// Sticky bottom action bar (`Reset to Defaults` left; dirty/sync status + `Discard` + `Save Settings` right).
fn view_sticky_footer<'a>(
    workspace: &'a SettingsWorkspace,
    settings: &'a UserSettings,
) -> Element<'a, Message> {
    let is_dirty = workspace.is_dirty();
    let locked = workspace.saving || workspace.reloading;
    let is_missing_fallback = is_missing_settings_fallback(settings);
    let blocked_untrusted = settings.commit_eligibility() == CommitEligibility::BlockedUntrusted;

    let mut reset_btn = button(text("Reset to Defaults").font(theme::INTER).size(12))
        .padding([7, 14])
        .style(theme::secondary_button);
    if !locked {
        reset_btn = reset_btn.on_press(Message::ResetToDefaults);
    }

    let (sync_text, sync_color) = if workspace.saving {
        ("Saving…", palette::ACCENT_PRIMARY)
    } else if workspace.reloading {
        ("Reloading…", palette::ACCENT_LINK)
    } else if workspace.conflict.is_some() {
        ("Conflict — reload required", palette::SEVERITY_WARN)
    } else if blocked_untrusted {
        ("Read-only (Degraded)", palette::SEVERITY_WARN)
    } else if is_dirty {
        ("Unsaved changes", palette::SEVERITY_WARN)
    } else if is_missing_fallback {
        ("Not yet saved to disk", palette::TEXT_SECONDARY)
    } else {
        ("Synced", palette::TEXT_MUTED)
    };

    let mut discard_btn = button(text("Discard").font(theme::INTER_BOLD).size(12))
        .padding([7, 14])
        .style(theme::secondary_button);
    if is_dirty && !locked {
        discard_btn = discard_btn.on_press(Message::Discard);
    }

    let save_label = if workspace.saving {
        "Saving…"
    } else {
        "Save Settings"
    };
    let mut save_btn = button(text(save_label).font(theme::INTER_BOLD).size(12))
        .padding([7, 16])
        .style(theme::primary_button);
    if !locked && !blocked_untrusted && (is_dirty || is_missing_fallback) {
        save_btn = save_btn.on_press(Message::Save);
    }

    row![
        reset_btn,
        Space::new().width(Length::Fill),
        text(sync_text)
            .font(theme::INTER_BOLD)
            .size(12)
            .color(sync_color),
        discard_btn,
        save_btn,
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn settings_card<'a>(title: &str, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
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

fn field_label<'a>(title: &'a str, help: &str) -> Element<'a, Message> {
    column![
        text(title)
            .font(theme::INTER_BOLD)
            .size(12)
            .color(palette::TEXT_PRIMARY),
        text(help.to_string())
            .font(theme::INTER)
            .size(11)
            .color(palette::TEXT_SECONDARY),
    ]
    .spacing(2)
    .into()
}

fn settings_checkbox<'a, F>(
    label: &'a str,
    checked: bool,
    enabled: bool,
    on_toggle: F,
) -> Element<'a, Message>
where
    F: Fn(bool) -> Message + 'a,
{
    let mut cb = checkbox(checked)
        .label(label)
        .font(theme::INTER_BOLD)
        .text_size(12)
        .style(theme::workbench_checkbox);
    if enabled {
        cb = cb.on_toggle(on_toggle);
    }
    cb.into()
}

#[allow(clippy::too_many_arguments)]
fn path_field<'a, F>(
    title: &'a str,
    help: &str,
    value: &'a str,
    placeholder: &'a str,
    error: Option<&'a str>,
    enabled: bool,
    on_input: F,
    on_browse: Message,
    on_clear: Message,
) -> Element<'a, Message>
where
    F: Fn(String) -> Message + 'a,
{
    let mut input = text_input(placeholder, value)
        .font(theme::MONOSPACE)
        .size(12)
        .padding([7, 10])
        .width(Length::Fill)
        .style(theme::workbench_text_input(error.is_some()));
    if enabled {
        input = input.on_input(on_input);
    }

    let mut browse_btn = button(text("Browse…").font(theme::INTER).size(12))
        .padding([7, 12])
        .style(theme::secondary_button);
    if enabled {
        browse_btn = browse_btn.on_press(on_browse);
    }

    let mut clear_btn = button(text("Clear").font(theme::INTER).size(12))
        .padding([7, 10])
        .style(theme::secondary_button);
    if enabled && !value.is_empty() {
        clear_btn = clear_btn.on_press(on_clear);
    }

    let mut col = Column::new()
        .spacing(5)
        .width(Length::Fill)
        .push(
            column![
                text(title)
                    .font(theme::INTER_BOLD)
                    .size(12)
                    .color(palette::TEXT_PRIMARY),
                text(help.to_string())
                    .font(theme::INTER)
                    .size(11)
                    .color(palette::TEXT_SECONDARY),
            ]
            .spacing(2),
        )
        .push(
            row![input, browse_btn, clear_btn]
                .spacing(8)
                .align_y(Alignment::Center),
        );

    if let Some(err) = error {
        col = col.push(
            text(err)
                .font(theme::INTER)
                .size(11)
                .color(palette::SEVERITY_DANGER),
        );
    }

    col.into()
}
