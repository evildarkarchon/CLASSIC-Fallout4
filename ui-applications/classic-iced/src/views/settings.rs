//! `Settings` workspace Display Layout (`General`, `Scanning`, `Paths`, `Updates`).
//!
//! Layout: left vertical sub-navigation (`172 px`) + scrollable detail pane + sticky bottom
//! action bar (`Reset to Defaults` left; sync/dirty status + `Discard` + `Save Settings` right).

use classic_config_core::resolve_game_executable_name;
use classic_shared_core::GameId;
use classic_update_core::{
    AppNotificationDisplayContent, UpdateDisplaySeverity, YamlApplyDisplayContent,
    YamlCheckDisplayContent, YamlRollbackDisplayContent,
};
use classic_user_settings_core::{CommitEligibility, Revision, UserSettings};
use iced::widget::{
    Column, Row, Space, button, checkbox, column, container, row, rule, scrollable, text,
    text_input,
};
use iced::{Alignment, Color, Element, Length};

use crate::message::Message;
use crate::state::settings::{
    AppUpdateState, GAME_VERSION_OPTIONS, MAX_CONCURRENT_SCANS_LIMIT, SettingsSection,
    SettingsState, UPDATE_SOURCE_OPTIONS, YamlDataOperation, game_version_label,
    is_missing_settings_fallback,
};
use crate::theme::{self, layout, palette};

const SETTINGS_SUBNAV_WIDTH: f32 = 172.0;

/// Renders the complete `Settings` workspace: sub-nav + scrollable body + sticky bottom footer.
pub fn view_settings_workspace<'a>(
    state: &'a SettingsState,
    settings: &'a UserSettings,
    scan_or_recovery_active: bool,
) -> Element<'a, Message> {
    let subnav = view_subnav(state.active_section);
    let detail_pane = view_detail_pane(state, settings, scan_or_recovery_active);
    let footer = view_sticky_footer(state, settings);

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
fn view_subnav(active_section: SettingsSection) -> Element<'static, Message> {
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
        let indicator: Element<'static, Message> = if active {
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
                .on_press(Message::SettingsSelectSection(section)),
        );
    }

    nav_col.into()
}

/// Scrollable right-hand detail pane with inline status/conflict banners and active section body.
fn view_detail_pane<'a>(
    state: &'a SettingsState,
    settings: &'a UserSettings,
    scan_or_recovery_active: bool,
) -> Element<'a, Message> {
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
            text(state.active_section.label())
                .font(theme::INTER_BOLD)
                .size(18)
                .color(palette::TEXT_PRIMARY),
            text(section_subtitle(state.active_section))
                .font(theme::INTER)
                .size(12)
                .color(palette::TEXT_SECONDARY),
        ]
        .spacing(3),
    );

    if settings.commit_eligibility() == CommitEligibility::BlockedUntrusted {
        content = content.push(view_blocked_untrusted_notice(state.reloading));
    }

    if let Some(conflict) = &state.conflict {
        content = content.push(view_conflict_banner(
            &conflict.expected_revision,
            &conflict.actual_revision,
            state.reloading,
        ));
    }

    if !state.rejection_diagnostics.is_empty() {
        let mut diag_col = Column::new().spacing(4).push(
            text("Settings update rejected:")
                .font(theme::INTER_BOLD)
                .size(12)
                .color(palette::SEVERITY_DANGER),
        );
        for line in &state.rejection_diagnostics {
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

    if let Some(err) = &state.save_error {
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

    if !state.commit_diagnostics.is_empty() {
        let mut diag_col = Column::new().spacing(4).push(
            text("Settings saved with additional effect diagnostics:")
                .font(theme::INTER_BOLD)
                .size(12)
                .color(palette::SEVERITY_WARN),
        );
        for line in &state.commit_diagnostics {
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

    if let Some(msg) = &state.save_status_message {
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

    let section_body = match state.active_section {
        SettingsSection::General => view_general_section(state),
        SettingsSection::Scanning => view_scanning_section(state),
        SettingsSection::Paths => view_paths_section(state),
        SettingsSection::Updates => view_updates_section(state, scan_or_recovery_active),
    };
    content = content.push(section_body);

    scrollable(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn section_subtitle(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::General => {
            "Managed game target, version mode, and startup update preferences."
        }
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

fn view_blocked_untrusted_notice(reloading: bool) -> Element<'static, Message> {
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
        reload_btn = reload_btn.on_press(Message::SettingsReloadLatest);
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
                .on_press(Message::OpenDegradedSettingsDetails),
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
fn view_conflict_banner(
    expected: &Revision,
    actual: &Revision,
    reloading: bool,
) -> Element<'static, Message> {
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
        reload_btn = reload_btn.on_press(Message::SettingsReloadLatest);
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
fn view_general_section(state: &SettingsState) -> Element<'_, Message> {
    let locked = state.saving || state.reloading;

    let mut game_buttons = Row::new().spacing(8).align_y(Alignment::Center);
    for game in GameId::all() {
        let selected = state.draft.managed_game == game;
        let mut btn = button(text(game.display_name()).font(theme::INTER_BOLD).size(12))
            .padding([6, 12])
            .style(theme::option_pill_button(selected));
        if !locked {
            btn = btn.on_press(Message::SettingsManagedGameChanged(game));
        }
        game_buttons = game_buttons.push(btn);
    }

    let mut version_buttons = Row::new().spacing(8).align_y(Alignment::Center);
    for version in GAME_VERSION_OPTIONS {
        let selected = state.draft.game_version_selection == version;
        let mut btn = button(
            text(game_version_label(version))
                .font(theme::INTER_BOLD)
                .size(12),
        )
        .padding([6, 12])
        .style(theme::option_pill_button(selected));
        if !locked {
            btn = btn.on_press(Message::SettingsGameVersionChanged(version));
        }
        version_buttons = version_buttons.push(btn);
    }

    let game_card = settings_card(
        "Game Configuration",
        column![
            field_label("Managed Game", "Select the Bethesda game CLASSIC manages."),
            game_buttons,
            Space::new().height(Length::Fixed(6.0)),
            field_label(
                "Game Version",
                "Auto detects your installed binary version at scan time."
            ),
            version_buttons,
        ]
        .spacing(8),
    );

    let mut update_source_buttons = Row::new().spacing(8).align_y(Alignment::Center);
    for source in UPDATE_SOURCE_OPTIONS {
        let selected = state.draft.update_source == source;
        let mut btn = button(text(source.as_str()).font(theme::INTER_BOLD).size(12))
            .padding([6, 12])
            .style(theme::option_pill_button(selected));
        if !locked {
            btn = btn.on_press(Message::SettingsUpdateSourceChanged(source));
        }
        update_source_buttons = update_source_buttons.push(btn);
    }

    let update_check_toggle = settings_checkbox(
        "Check for Updates on Startup",
        state.draft.update_check,
        !locked,
        Message::SettingsUpdateCheckToggled,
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
fn view_scanning_section(state: &SettingsState) -> Element<'_, Message> {
    let locked = state.saving || state.reloading;
    let draft = &state.draft;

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
        dec_btn = dec_btn.on_press(Message::SettingsMaxConcurrentScansChanged(
            concurrency_val.saturating_sub(1),
        ));
    }

    let mut inc_btn = button(text("+").font(theme::INTER_BOLD).size(13))
        .padding([4, 12])
        .style(theme::secondary_button);
    if !locked && concurrency_val < MAX_CONCURRENT_SCANS_LIMIT {
        inc_btn = inc_btn.on_press(Message::SettingsMaxConcurrentScansChanged(
            (concurrency_val + 1).min(MAX_CONCURRENT_SCANS_LIMIT),
        ));
    }

    let mut auto_btn = button(text("Auto (0)").font(theme::INTER).size(12))
        .padding([4, 10])
        .style(theme::secondary_button);
    if !locked && concurrency_val != 0 {
        auto_btn = auto_btn.on_press(Message::SettingsMaxConcurrentScansChanged(0));
    }

    let behavior_card = settings_card(
        "Crash Log Scan Behavior",
        column![
            settings_checkbox(
                "FCX Mode",
                draft.fcx_mode,
                !locked,
                Message::SettingsFcxModeToggled,
            ),
            text("Enable File Check eXtended local integrity checks for your own game installation.")
                .font(theme::INTER)
                .size(11)
                .color(palette::TEXT_SECONDARY),
            settings_checkbox(
                "Simplify Logs",
                draft.simplify_logs,
                !locked,
                Message::SettingsSimplifyLogsToggled,
            ),
            text("Write a -simple copy with redundant lines removed to Simplified Logs without altering originals.")
                .font(theme::INTER)
                .size(11)
                .color(palette::TEXT_SECONDARY),
            settings_checkbox(
                "Show Scan Statistics",
                draft.show_statistics,
                !locked,
                Message::SettingsShowStatisticsToggled,
            ),
            settings_checkbox(
                "Show FormID Values",
                draft.formid_value_lookup,
                !locked,
                Message::SettingsFormIdLookupToggled,
            ),
            settings_checkbox(
                "Auto Switch to Results After Scan",
                draft.auto_switch_after_scan,
                !locked,
                Message::SettingsAutoSwitchAfterScanToggled,
            ),
            Space::new().height(Length::Fixed(4.0)),
            field_label(
                "Max Concurrent Scans",
                "0 selects adaptive CPU-based concurrency (range 0–32)."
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
                Message::SettingsMoveUnsolvedLogsToggled,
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
                state.unsolved_logs_destination_error.as_deref(),
                !locked,
                Message::SettingsUnsolvedLogsDestChanged,
                Message::SettingsBrowseUnsolvedLogsDest,
                Message::SettingsClearUnsolvedLogsDest,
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
fn view_paths_section(state: &SettingsState) -> Element<'_, Message> {
    let locked = state.saving || state.reloading;
    let draft = &state.draft;

    let expected_exe =
        resolve_game_executable_name(draft.managed_game, draft.game_version_selection.as_str());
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
                Message::SettingsGameRootChanged,
                Message::SettingsBrowseGameRoot,
                Message::SettingsClearGameRoot,
            ),
            path_field(
                "Game Executable",
                &exe_hint,
                &draft.game_executable,
                "Optional path to game executable…",
                None,
                !locked,
                Message::SettingsGameExecutableChanged,
                Message::SettingsBrowseGameExecutable,
                Message::SettingsClearGameExecutable,
            ),
            path_field(
                "Documents / INI Folder",
                "Absolute path to your game Documents folder (My Games). Leave empty for auto-detect.",
                &draft.documents_root,
                "Leave empty for auto-detect…",
                None,
                !locked,
                Message::SettingsDocumentsRootChanged,
                Message::SettingsBrowseDocumentsRoot,
                Message::SettingsClearDocumentsRoot,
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
                Message::SettingsModsFolderChanged,
                Message::SettingsBrowseModsFolder,
                Message::SettingsClearModsFolder,
            ),
            path_field(
                "Custom Scan Folder",
                "Optional extra absolute folder scanned for Crash Logs (validated inline).",
                &draft.custom_scan_folder,
                "Leave empty for default Crash Logs discovery…",
                state.custom_scan_error.as_deref(),
                !locked,
                Message::SettingsCustomScanFolderChanged,
                Message::SettingsBrowseCustomScanFolder,
                Message::SettingsClearCustomScanFolder,
            ),
            path_field(
                "Papyrus Log Path",
                "Optional explicit path to Papyrus.0.log (leave empty to derive from Documents Folder).",
                &draft.papyrus_log_path,
                "Leave empty to derive from Documents Folder…",
                None,
                !locked,
                Message::SettingsPapyrusLogPathChanged,
                Message::SettingsBrowsePapyrusLogPath,
                Message::SettingsClearPapyrusLogPath,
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
                remove_btn = remove_btn.on_press(Message::SettingsRemoveFormIdDatabase(idx));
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
        add_db_btn = add_db_btn.on_press(Message::SettingsAddFormIdDatabases);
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

/// `Settings → Updates` panel (payload-free App Update Notifications + reviewed YAML Data Update Channel).
fn view_updates_section<'a>(
    state: &'a SettingsState,
    scan_or_recovery_active: bool,
) -> Element<'a, Message> {
    let app_updates = &state.app_updates;
    let yaml_updates = &state.yaml_updates;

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

    let app_card = settings_card("Application Updates", app_col);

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

    let yaml_card = settings_card("YAML Data Update Channel", yaml_col);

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

    if let Some(cta_url) = AppUpdateState::validated_cta_url(display) {
        card_col = card_col.push(
            row![
                button(text("Open Releases Page").font(theme::INTER_BOLD).size(12))
                    .padding([5, 12])
                    .style(theme::secondary_button)
                    .on_press(Message::OpenExternalUrl(cta_url.clone())),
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

/// Sticky bottom action bar (`Reset to Defaults` left; dirty/sync status + `Discard` + `Save Settings` right).
fn view_sticky_footer<'a>(
    state: &'a SettingsState,
    settings: &'a UserSettings,
) -> Element<'a, Message> {
    let is_dirty = state.is_dirty();
    let locked = state.saving || state.reloading;
    let is_missing_fallback = is_missing_settings_fallback(settings);
    let blocked_untrusted = settings.commit_eligibility() == CommitEligibility::BlockedUntrusted;

    let mut reset_btn = button(text("Reset to Defaults").font(theme::INTER).size(12))
        .padding([7, 14])
        .style(theme::secondary_button);
    if !locked {
        reset_btn = reset_btn.on_press(Message::SettingsResetToDefaults);
    }

    let (sync_text, sync_color) = if state.saving {
        ("Saving…", palette::ACCENT_PRIMARY)
    } else if state.reloading {
        ("Reloading…", palette::ACCENT_LINK)
    } else if state.conflict.is_some() {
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
        discard_btn = discard_btn.on_press(Message::SettingsDiscard);
    }

    let save_label = if state.saving {
        "Saving…"
    } else {
        "Save Settings"
    };
    let mut save_btn = button(text(save_label).font(theme::INTER_BOLD).size(12))
        .padding([7, 16])
        .style(theme::primary_button);
    if !locked && !blocked_untrusted && (is_dirty || is_missing_fallback) {
        save_btn = save_btn.on_press(Message::SettingsSave);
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

fn field_label<'a>(title: &'a str, help: &'a str) -> Element<'a, Message> {
    column![
        text(title)
            .font(theme::INTER_BOLD)
            .size(12)
            .color(palette::TEXT_PRIMARY),
        text(help)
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
