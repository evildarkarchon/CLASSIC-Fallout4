//! Headless `iced_test::Simulator` UI integration tests for the `Results` workspace:
//! - Newest-first `*-AUTOSCAN.md` list, search filtering, `NEW` badge & rail counter lifecycle,
//! - Chunked Markdown rendering (`<= 256 KB` single-pass vs `> 256 KB` `"Rendering…"` status),
//! - `Copy Path`, `Copy All`, and hover fenced code-block `Copy` with `"Copied!"` only on `Ok(())`,
//! - Zoom controls (`80..=200%`), `Open Folder` Explorer `/select` reveal, link scheme warnings,
//! - Resizable split pane drag clamping (`20..=60%`) without per-tick disk persistence,
//! - Destructive `Delete` confirmation modal (`Cancel` default / Escape, `Delete Permanently`).

use crate::common;

use std::fs::FileTimes;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use classic_iced::app::{App, Effect};
use classic_iced::message::Message;
use classic_iced::shell::modals::{ActiveModal, DecisionKind, PendingSettingsLeave};
use classic_iced::shell::signal::SettingsSection;
use classic_iced::shell::state::Workspace;
use classic_iced::shell::workflow::commit_user_settings_update_blocking;
use classic_iced::theme::layout;
use classic_iced::widgets::split_pane::{DIVIDER_HANDLE_WIDTH, split_pane_widths};
use classic_iced::workspaces::backups::{self, BackupOperation, BackupTargetSnapshot};
use classic_iced::workspaces::papyrus;
use classic_iced::workspaces::results::{self, LARGE_REPORT_THRESHOLD_BYTES, ReportViewerState};
use classic_iced::workspaces::settings;
use classic_iced::workspaces::updates::{self, YamlCheckResult};
use classic_resource_core::{BackupType, OpenBackupsDir};
use classic_scanlog_core::{PapyrusPollEvent, PapyrusStats};
use classic_update_core::{
    AppNotificationDisplayContent, AppUpdateOutcome, ApprovedYamlFile, Classification,
    UpdateDisplaySeverity, YamlApplyDisplayContent, YamlCheckDisplayContent,
    YamlCompatibleFileSummary, YamlDataUpdateApproval, YamlIncompatibleFileSummary,
    YamlRollbackDisplayContent,
};
use classic_user_settings_core::{
    UserSettings, UserSettingsUpdate, UserSettingsUpdatePreview, prepare_interactive_startup,
};
use classic_web_core::curated_articles;
use iced::{Event, Point, Size, mouse, window};
use tempfile::TempDir;

use common::{
    DEFAULT_TEST_SIZE, build_simulator, build_simulator_for_window, interact_and_reduce,
    interact_and_reduce_for_window,
};

fn new_bootstrapped_app() -> (TempDir, App) {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;
    let app = App::new_for_testing(temp.path().to_path_buf(), settings);
    (temp, app)
}

fn write_report(dir: &Path, filename: &str, body: &str, secs: u64) -> PathBuf {
    std::fs::create_dir_all(dir).expect("create report dir");
    let path = dir.join(filename);
    std::fs::write(&path, body).expect("write report");
    std::fs::File::options()
        .write(true)
        .open(&path)
        .expect("open report")
        .set_times(
            FileTimes::new().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
        )
        .expect("set mtime");
    path
}

fn discover_now(app: &mut App) -> Vec<Effect> {
    let effects = app.reduce(Message::Results(results::Message::Refresh));
    let plan = effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Results(results::Effect::DiscoverReports(plan)) => Some(plan),
            _ => None,
        })
        .expect("Refresh should emit DiscoverReports");
    app.reduce(Message::Results(results::Message::Discovered(
        plan.execute(),
    )))
}

#[test]
fn results_workspace_renders_list_search_filter_new_badge_mark_as_read_and_markdown() {
    let (temp, mut app) = new_bootstrapped_app();
    let crash_logs = temp.path().join("Crash Logs");

    let older_md = "# Older Autoscan Report\n\nEverything looked calm.\n";
    let newer_md = "# Newer Autoscan Report\n\nSuspect plugin: `BrokenMod.esp`\n\n```ini\nbEnableLogging=1\n```\n";

    let _older = write_report(
        &crash_logs,
        "crash-2026-01-01-10-00-00-AUTOSCAN.md",
        older_md,
        100,
    );

    // Seed baseline while on Scan -> pre-existing report must NOT be NEW.
    let _ = discover_now(&mut app);
    assert_eq!(app.session_new_reports_count(), 0);

    // A new report appears later in the session -> receives NEW badge and increments rail count.
    let newer_path = write_report(
        &crash_logs,
        "crash-2026-01-02-14-30-00-AUTOSCAN.md",
        newer_md,
        200,
    );
    let _ = discover_now(&mut app);
    assert_eq!(app.session_new_reports_count(), 1);
    assert!(app.results.is_report_new(&newer_path));

    // Switch to Results via left rail -> automatically selects newest session-new report and marks it read.
    let nav_effects = interact_and_reduce(&mut app, |sim| {
        assert!(
            sim.find("1").is_ok(),
            "rail badge should show 1 unread report"
        );
        sim.click("Results").expect("Results rail button");
    });
    assert_eq!(app.shell.active_workspace, Workspace::Results);
    assert_eq!(app.results.selected_path.as_ref(), Some(&newer_path));
    assert_eq!(app.session_new_reports_count(), 0);
    assert!(!app.results.is_report_new(&newer_path));

    let load_gen = nav_effects
        .iter()
        .find_map(|e| match e {
            Effect::Results(results::Effect::LoadReport { path, generation })
                if path == &newer_path =>
            {
                Some(*generation)
            }
            _ => None,
        })
        .expect("switching to Results should dispatch LoadReport for newest report");

    app.reduce(Message::Results(results::Message::ReportLoaded {
        generation: load_gen,
        path: newer_path,
        result: Ok(newer_md.to_string()),
    }));

    {
        let ReportViewerState::Ready(view) = &app.results.viewer else {
            panic!("expected Ready Markdown viewer after ReportLoaded");
        };
        assert_eq!(view.raw_markdown, newer_md);
        assert!(
            view.content.items().len() >= 3,
            "parsed Markdown should contain heading, paragraph, and fenced code block"
        );

        let mut sim = build_simulator(&app);
        assert!(sim.find("Results Viewer").is_ok());
        assert!(sim.find("crash-2026-01-02-14-30-00-AUTOSCAN.md").is_ok());
        assert!(sim.find("crash-2026-01-01-10-00-00-AUTOSCAN.md").is_ok());
        assert!(sim.find("ini").is_ok());
        assert!(sim.find("Copy").is_ok());
        // Render a tiny-skia frame to verify rich_text Markdown layout and draw succeed.
        sim.snapshot(&app.theme(app.main_window_id().unwrap()))
            .expect("tiny-skia snapshot of Results Markdown view should succeed");
    }

    // Search filter narrows list and Clear Filter restores it.
    app.reduce(Message::Results(results::Message::SearchChanged(
        "2026-01-01".to_string(),
    )));
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("crash-2026-01-01-10-00-00-AUTOSCAN.md").is_ok());
        assert!(sim.find("1/2").is_ok());
    }

    app.reduce(Message::Results(results::Message::SearchChanged(
        "no-such-report".to_string(),
    )));
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("No reports match \"no-such-report\"").is_ok());
        sim.click("Clear Filter")
            .expect("Clear Filter must be clickable");
    });
    assert!(app.results.search_query.is_empty());
}

#[test]
fn results_copy_all_copy_path_and_hover_code_block_copy_show_copied_only_on_ok() {
    let (temp, mut app) = new_bootstrapped_app();
    let crash_logs = temp.path().join("Crash Logs");
    let raw_md = "# Code Block Test\n\n```text\nEXCEPTION_ACCESS_VIOLATION\n```\n";
    let report_path = write_report(
        &crash_logs,
        "crash-2026-02-01-08-00-00-AUTOSCAN.md",
        raw_md,
        100,
    );

    app.reduce(Message::NavigateTo(Workspace::Results));
    let load_effects = discover_now(&mut app);
    let load_gen = load_effects
        .iter()
        .find_map(|e| match e {
            Effect::Results(results::Effect::LoadReport { generation, .. }) => Some(*generation),
            _ => None,
        })
        .expect("LoadReport effect");
    app.reduce(Message::Results(results::Message::ReportLoaded {
        generation: load_gen,
        path: report_path.clone(),
        result: Ok(raw_md.to_string()),
    }));

    // 1. Copy Path emits WriteClipboard with exact path.
    let copy_path_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Copy Path").expect("Copy Path button");
    });
    assert!(copy_path_effects.iter().any(|e| matches!(
        e,
        Effect::WriteClipboard { label, text, .. }
            if label == "Path" && text == &report_path.display().to_string()
    )));

    // 2. Copy All emits WriteClipboard with raw normalized Markdown.
    let copy_all_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Copy All").expect("Copy All button");
    });
    let copy_gen = copy_all_effects
        .iter()
        .find_map(|e| match e {
            Effect::WriteClipboard {
                label,
                text,
                generation,
            } if label == "Report" && text == raw_md => Some(*generation),
            _ => None,
        })
        .expect("Copy All should write raw normalized Markdown");

    // Before arboard responds Ok(()), "Copied!" is NOT displayed.
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Copied!").is_err());
    }

    // On arboard Ok(()), "Copied!" displays and schedules auto-clear.
    let clear_effects = app.reduce(Message::ClipboardWritten {
        label: "Report".to_string(),
        generation: copy_gen,
        result: Ok(()),
    });
    assert_eq!(
        clear_effects,
        vec![Effect::ScheduleClipboardClear {
            generation: copy_gen
        }]
    );
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Copied!").is_ok());
    }

    // On arboard Err(...), "Copied!" is NOT displayed and inline error notice renders instead.
    let next_gen = app.shell.clipboard_generation + 1;
    app.shell.clipboard_generation = next_gen;
    app.reduce(Message::ClipboardWritten {
        label: "Report".to_string(),
        generation: next_gen,
        result: Err("Clipboard locked by another process".to_string()),
    });
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Copied!").is_err());
        assert!(sim.find("Clipboard locked by another process").is_ok());
    }

    // 3. Hovering over the fenced code block reveals its hover `Copy` button and copies the code.
    let code_copy_effects = interact_and_reduce(&mut app, |sim| {
        let copy_target = sim
            .find("Copy")
            .expect("hover Copy button should exist inside fenced code block");
        let hover_pos = copy_target
            .visible_bounds()
            .expect("visible Copy button bounds")
            .center();
        // Move pointer over the fenced code block first so `hover()` activates the overlay layer.
        sim.point_at(hover_pos);
        let _ = sim.simulate([
            Event::Mouse(mouse::Event::CursorMoved {
                position: hover_pos,
            }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    });
    assert!(code_copy_effects.iter().any(|e| matches!(
        e,
        Effect::WriteClipboard { label, text, .. }
            if label == "Code Block" && text.contains("EXCEPTION_ACCESS_VIOLATION")
    )));
}

#[test]
fn results_zoom_controls_open_folder_and_delete_modal_lifecycle() {
    let (temp, mut app) = new_bootstrapped_app();
    let crash_logs = temp.path().join("Crash Logs");

    let r1 = write_report(
        &crash_logs,
        "crash-2026-03-02-12-00-00-AUTOSCAN.md",
        "# Newer Report\n",
        200,
    );
    let r2 = write_report(
        &crash_logs,
        "crash-2026-03-01-12-00-00-AUTOSCAN.md",
        "# Adjacent Report\n",
        100,
    );

    app.reduce(Message::NavigateTo(Workspace::Results));
    let _ = discover_now(&mut app);
    app.reduce(Message::Results(results::Message::ReportLoaded {
        generation: app.results.load_generation,
        path: r1.clone(),
        result: Ok("# Newer Report\n".to_string()),
    }));

    // Zoom +, -, Reset
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("100%").is_ok());
        sim.click("+").expect("+ zoom button");
    });
    assert_eq!(app.results.zoom_percent, 110);
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("110%").is_ok());
        sim.click("Reset").expect("Reset zoom button");
    });
    assert_eq!(app.results.zoom_percent, 100);
    interact_and_reduce(&mut app, |sim| {
        sim.click("-").expect("- zoom button");
    });
    assert_eq!(app.results.zoom_percent, 90);

    // Open Folder emits RevealPath for the active report
    let open_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Open Folder").expect("Open Folder button");
    });
    assert_eq!(open_effects, vec![Effect::RevealPath(r1.clone())]);

    // Delete opens Decision modal (Cancel default, Delete Permanently destructive button)
    interact_and_reduce(&mut app, |sim| {
        sim.click("Delete").expect("Delete button");
    });
    assert!(matches!(
        &app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::DeleteReport { path },
            ..
        }) if path == &r1
    ));

    // Backdrop click does NOT dismiss Delete modal; Escape cancels cleanly.
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Delete Autoscan Report?").is_ok());
        assert!(sim.find("Delete Permanently").is_ok());
        assert!(sim.find("Cancel").is_ok());
        sim.point_at(Point::new(12.0, 12.0));
        let _ = sim.simulate([
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    });
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision { .. })
    ));

    app.reduce(Message::ModalEscapePressed);
    assert!(app.active_modal.is_none());
    assert_eq!(app.results.selected_path.as_ref(), Some(&r1));

    // Re-open Delete modal and click Delete Permanently -> emits Effect::DeleteReport.
    interact_and_reduce(&mut app, |sim| {
        sim.click("Delete").expect("Delete button");
    });
    let confirm_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Delete Permanently")
            .expect("Delete Permanently button");
    });
    assert_eq!(
        confirm_effects,
        vec![Effect::Results(results::Effect::DeleteReport {
            path: r1.clone()
        })]
    );
    assert!(app.active_modal.is_none());

    // Completing deletion selects adjacent report r2 and triggers LoadReport + DiscoverReports.
    let deleted_effects = app.reduce(Message::Results(results::Message::ReportDeleted {
        path: r1,
        result: Ok(()),
    }));
    assert_eq!(app.results.selected_path.as_ref(), Some(&r2));
    assert!(deleted_effects.iter().any(|e| matches!(
        e,
        Effect::Results(results::Effect::LoadReport { path, .. }) if path == &r2
    )));
    assert!(
        deleted_effects
            .iter()
            .any(|e| matches!(e, Effect::Results(results::Effect::DiscoverReports(_))))
    );

    // Deleting the final remaining report clears selection to empty state.
    let final_deleted = app.reduce(Message::Results(results::Message::ReportDeleted {
        path: r2,
        result: Ok(()),
    }));
    assert!(app.results.selected_path.is_none());
    assert!(matches!(app.results.viewer, ReportViewerState::Empty));
    assert!(
        !final_deleted
            .iter()
            .any(|e| matches!(e, Effect::Results(results::Effect::LoadReport { .. })))
    );
    let mut empty_sim = build_simulator(&app);
    assert!(empty_sim.find("No Autoscan Reports found").is_ok());
}

#[test]
fn large_report_displays_rendering_indicator_and_split_pane_drag_clamps_without_persisting() {
    let (temp, mut app) = new_bootstrapped_app();
    let crash_logs = temp.path().join("Crash Logs");

    let large_md =
        "Diagnostic entry paragraph with **emphasis** and `0x00000001` details.\n\n".repeat(4500);
    assert!(large_md.len() > LARGE_REPORT_THRESHOLD_BYTES);

    let report_path = write_report(
        &crash_logs,
        "crash-2026-04-01-12-00-00-AUTOSCAN.md",
        &large_md,
        300,
    );

    app.reduce(Message::NavigateTo(Workspace::Results));
    let _ = discover_now(&mut app);

    let load_gen = app.results.load_generation;
    let first_tick = app.reduce(Message::Results(results::Message::ReportLoaded {
        generation: load_gen,
        path: report_path,
        result: Ok(large_md),
    }));
    assert_eq!(
        first_tick,
        vec![Effect::Results(
            results::Effect::ScheduleMarkdownChunkTick {
                generation: load_gen
            }
        )]
    );
    assert!(app.results.is_rendering_chunks());

    // Header band displays subtle "Rendering…" status while chunks remain.
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Rendering…").is_ok());
    }

    // Drain remaining chunk ticks until complete -> "Rendering…" clears.
    while app.results.is_rendering_chunks() {
        let _ = app.reduce(Message::Results(results::Message::RenderChunkTick(
            load_gen,
        )));
    }
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Rendering…").is_err());
    }

    // Drag the horizontal split-pane divider from 30% toward the right edge -> clamps to 60%
    // with zero disk persistence effects emitted during dragging.
    let workspace_x = layout::RAIL_WIDTH + 20.0;
    let workspace_width = DEFAULT_TEST_SIZE.width - layout::RAIL_WIDTH - 40.0;
    let (left_w, _, _) = split_pane_widths(workspace_width, app.results.list_width_percent);
    let divider_center_x = workspace_x + left_w + DIVIDER_HANDLE_WIDTH * 0.5;
    let drag_y = layout::TOP_STRIP_HEIGHT + 160.0;

    let drag_effects = interact_and_reduce(&mut app, |sim| {
        sim.point_at(Point::new(divider_center_x, drag_y));
        let _ = sim.simulate([
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(workspace_x + workspace_width * 0.85, drag_y),
            }),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    });
    assert!(
        drag_effects.is_empty(),
        "dragging split pane must never persist to disk on drag ticks"
    );
    assert_eq!(app.results.list_width_percent, 60);
}

#[test]
fn settings_workspace_subnav_dirty_guard_conflict_banner_and_save_workflow() {
    let (temp, mut app) = new_bootstrapped_app();

    // Clicking the top context strip game/version pill jumps directly to Settings -> General.
    interact_and_reduce(&mut app, |sim| {
        sim.click("Fallout 4")
            .expect("top strip game pill must be clickable");
    });
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert_eq!(app.settings_ws.active_section(), SettingsSection::General);

    // Switch through Scanning -> Paths -> Updates sub-nav sections.
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Managed Game").is_err());
        assert!(sim.find("Game Version").is_ok());
        assert!(sim.find("Reset to Defaults").is_ok());
        assert!(sim.find("Save Settings").is_ok());
        sim.click("Scanning").expect("Scanning sub-nav button");
    });
    assert_eq!(app.settings_ws.active_section(), SettingsSection::Scanning);

    // Toggle FCX Mode -> marks dirty, shows "Unsaved changes" footer status and rail dirty dot.
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Auto Switch to Results After Scan").is_ok());
        sim.click("FCX Mode").expect("FCX Mode checkbox");
    });
    assert!(app.settings_ws.draft.fcx_mode);
    assert!(app.is_settings_dirty());
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Unsaved changes").is_ok());
    }

    // Attempting to click Scan on the left rail opens the Dirty Settings Guard modal.
    interact_and_reduce(&mut app, |sim| {
        sim.click("Scan").expect("Scan rail button");
    });
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::DirtySettingsGuard {
            target: PendingSettingsLeave::Navigate(Workspace::Scan)
        })
    );

    // Backdrop click does NOT dismiss Dirty Settings Guard; Stay button keeps user on Settings.
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Unsaved Settings Changes").is_ok());
        assert!(sim.find("Save & Leave").is_ok());
        assert!(sim.find("Discard").is_ok());
        assert!(sim.find("Stay").is_ok());
        sim.point_at(Point::new(12.0, 12.0));
        let _ = sim.simulate([
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    });
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::DirtySettingsGuard { .. })
    ));
    interact_and_reduce(&mut app, |sim| {
        sim.click("Stay").expect("Stay button");
    });
    assert!(app.active_modal.is_none());
    assert_eq!(app.shell.active_workspace, Workspace::Settings);

    // Simulate external disk edit -> clicking Save Settings surfaces Conflict banner + Reload Latest Settings.
    let external = UserSettings::open(temp.path());
    let UserSettingsUpdatePreview::Accepted(accepted) =
        external.preview_update(UserSettingsUpdate::new().with_simplify_logs(true))
    else {
        panic!("expected accepted external update");
    };
    accepted.commit(temp.path()).expect("external commit");

    let save_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Save Settings").expect("Save Settings button");
    });
    let (classic_root, base_settings, update) = save_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Settings(settings::Effect::CommitSettings {
                classic_root,
                base_settings,
                update,
            }) => Some((classic_root, base_settings, update)),
            _ => None,
        })
        .expect("Save Settings should emit CommitSettings");
    let conflict = commit_user_settings_update_blocking(&classic_root, &base_settings, *update);
    app.reduce(Message::Settings(settings::Message::Saved(conflict)));

    let reload_effects = interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Settings Conflict Detected").is_ok());
        assert!(sim.find("Reload Latest Settings").is_ok());
        sim.click("Reload Latest Settings")
            .expect("Reload Latest Settings button");
    });
    assert!(matches!(
        reload_effects.as_slice(),
        [Effect::Settings(settings::Effect::ReloadSettings { .. })]
    ));
    app.reduce(Message::Settings(settings::Message::Reloaded(Ok(
        Box::new(UserSettings::open(temp.path())),
    ))));
    assert!(!app.is_settings_dirty());
    assert!(app.settings_ws.draft.simplify_logs);

    // Switch to Paths and verify inline Custom Scan Folder validation renders on invalid input.
    interact_and_reduce(&mut app, |sim| {
        sim.click("Paths").expect("Paths sub-nav button");
    });
    assert_eq!(app.settings_ws.active_section(), SettingsSection::Paths);
    app.reduce(Message::Settings(settings::Message::Edit(
        settings::FieldEdit::CustomScanFolder("relative/invalid".to_string()),
    )));
    {
        let mut sim = build_simulator(&app);
        assert!(
            sim.find("Custom Scan Folder must be an absolute path")
                .is_ok()
        );
        sim.snapshot(&app.theme(app.main_window_id().unwrap()))
            .expect("tiny-skia snapshot of Settings Paths view should succeed");
    }
}

#[test]
fn app_update_banner_and_yaml_data_update_channel_review_confirm_and_rollback_ui() {
    let (_temp, mut app) = new_bootstrapped_app();

    // 1. UpdateAvailable banner renders Display Content + validated HTTPS CTA + Dismiss button.
    let req = app.updates.app_updates.begin_check(false);
    let update_available = AppNotificationDisplayContent {
        severity: UpdateDisplaySeverity::Notice,
        outcome: AppUpdateOutcome::UpdateAvailable,
        classification: Some(Classification::UpdateAvailable),
        label: AppUpdateOutcome::UpdateAvailable.display_label(),
        headline: "Update available: v9.5.0 — Holiday Update".to_string(),
        detail_lines: vec!["Fresh crash patterns.".to_string()],
        cta_url: Some(
            "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/v9.5.0".to_string(),
        ),
        is_actionable: true,
    };
    app.reduce(Message::Updates(updates::Message::AppUpdatesChecked {
        request_id: req,
        is_manual: false,
        display: update_available,
    }));

    let open_url_effects = interact_and_reduce(&mut app, |sim| {
        assert!(
            sim.find("Update available: v9.5.0 — Holiday Update")
                .is_ok()
        );
        assert!(sim.find("Dismiss").is_ok());
        sim.click("Open Releases")
            .expect("Open Releases CTA button");
    });
    assert_eq!(
        open_url_effects,
        vec![Effect::OpenExternalUrl(
            "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/v9.5.0".to_string()
        )]
    );

    interact_and_reduce(&mut app, |sim| {
        sim.click("Dismiss").expect("Dismiss banner button");
    });
    {
        let mut sim = build_simulator(&app);
        assert!(
            sim.find("Update available: v9.5.0 — Holiday Update")
                .is_err()
        );
    }

    // 2. DeprecatedClient banner stays persistent with NO Dismiss button.
    let req2 = app.updates.app_updates.begin_check(true);
    let deprecated = AppNotificationDisplayContent {
        severity: UpdateDisplaySeverity::Warning,
        outcome: AppUpdateOutcome::DeprecatedClient,
        classification: Some(Classification::DeprecatedClient),
        label: AppUpdateOutcome::DeprecatedClient.display_label(),
        headline: "Client deprecated (min v9.8.0); upgrade to v10.0.0".to_string(),
        detail_lines: vec![
            "This CLASSIC build is below the minimum supported version (v9.8.0). Upgrade to v10.0.0 to continue receiving support.".to_string(),
        ],
        cta_url: Some("https://github.com/evildarkarchon/CLASSIC-Fallout4/releases".to_string()),
        is_actionable: true,
    };
    app.reduce(Message::Updates(updates::Message::AppUpdatesChecked {
        request_id: req2,
        is_manual: true,
        display: deprecated,
    }));
    {
        let mut sim = build_simulator(&app);
        assert!(
            sim.find("Client deprecated (min v9.8.0); upgrade to v10.0.0")
                .is_ok()
        );
        assert!(sim.find("Open Releases").is_ok());
        assert!(sim.find("Dismiss").is_err());
    }

    // 3. Navigate to Settings -> Updates and run YAML Data Check -> Review -> Confirm Apply -> Rollback.
    app.reduce(Message::NavigateTo(Workspace::Settings));
    interact_and_reduce(&mut app, |sim| {
        sim.click("Updates").expect("Updates sub-nav button");
    });
    assert_eq!(app.settings_ws.active_section(), SettingsSection::Updates);

    let check_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Check for Data Updates")
            .expect("Check for Data Updates button");
    });
    assert!(matches!(
        check_effects.as_slice(),
        [Effect::Updates(
            updates::Effect::CheckYamlDataUpdates { .. }
        )]
    ));
    assert!(app.is_yaml_update_in_flight());

    // Complete Check with compatible + incompatible files -> renders inline review card.
    let approval = YamlDataUpdateApproval::try_from_parts(
        "yaml-data-v2026.12.12".to_string(),
        vec![ApprovedYamlFile {
            name: "CLASSIC Main.yaml".to_string(),
            sha256: "e".repeat(64),
        }],
    )
    .expect("valid approval");
    app.reduce(Message::Updates(updates::Message::YamlDataChecked(
        YamlCheckResult {
            display: YamlCheckDisplayContent {
                severity: UpdateDisplaySeverity::Notice,
                headline: "1 compatible YAML Data file available in release yaml-data-v2026.12.12."
                    .to_string(),
                detail_lines: Vec::new(),
                release_tag: Some("yaml-data-v2026.12.12".to_string()),
                published_at: Some("2026-12-12T10:00:00Z".to_string()),
                compatible_files: vec![YamlCompatibleFileSummary {
                    name: "CLASSIC Main.yaml".to_string(),
                    schema_version: "1.0".to_string(),
                    size_bytes: 2048,
                    summary: "CLASSIC Main.yaml (schema 1.0, 2048 bytes)".to_string(),
                }],
                incompatible_files: vec![YamlIncompatibleFileSummary {
                    name: "CLASSIC Fallout4.yaml".to_string(),
                    schema_version: "2.0".to_string(),
                    reason: "requires newer CLASSIC build".to_string(),
                    summary: "CLASSIC Fallout4.yaml — requires newer CLASSIC build".to_string(),
                }],
                upgrade_notice: Some(
                    "Release yaml-data-v2026.12.12 also includes 1 incompatible file that this CLASSIC build cannot install. Upgrade CLASSIC to consume the newer YAML Data."
                        .to_string(),
                ),
                can_apply: true,
            },
            approval: Some(approval),
        },
    )));

    // Verify inline review card renders release_tag, compatible file, and upgrade notice, then click Apply.
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("yaml-data-v2026.12.12").is_ok());
        assert!(
            sim.find("• CLASSIC Main.yaml (schema 1.0, 2048 bytes)")
                .is_ok()
        );
        assert!(
            sim.find("Release yaml-data-v2026.12.12 also includes 1 incompatible file that this CLASSIC build cannot install. Upgrade CLASSIC to consume the newer YAML Data.")
                .is_ok()
        );
        sim.click("Apply Data Updates")
            .expect("Apply Data Updates button");
    });
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::ApplyYamlDataUpdates { .. },
            ..
        })
    ));

    // Confirm Apply in Decision modal -> emits ApplyYamlDataUpdates.
    let apply_effects = interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Apply YAML Data Updates").is_ok());
        assert!(sim.find("Cancel").is_ok());
        sim.click("Apply Data Updates")
            .expect("Confirm Apply Data Updates button");
    });
    assert!(matches!(
        apply_effects.as_slice(),
        [Effect::Updates(
            updates::Effect::ApplyYamlDataUpdates { .. }
        )]
    ));

    app.reduce(Message::Updates(updates::Message::YamlDataApplied(
        YamlApplyDisplayContent {
            severity: UpdateDisplaySeverity::Success,
            headline: "Installed 1 YAML Data file. Previous copies are retained for rollback."
                .to_string(),
            detail_lines: Vec::new(),
            installed_lines: vec![
                "CLASSIC Main.yaml (schema 1.0, previous copy retained)".to_string(),
            ],
            failed_lines: Vec::new(),
            installed_count: 1,
            failed_count: 0,
            requires_recheck: false,
        },
    )));

    // Request Rollback -> opens Decision modal -> Confirm -> renders per-file rollback summary inline.
    interact_and_reduce(&mut app, |sim| {
        assert!(
            sim.find("✓ CLASSIC Main.yaml (schema 1.0, previous copy retained)")
                .is_ok()
        );
        sim.click("Rollback Data Update")
            .expect("Rollback Data Update button");
    });
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::RollbackYamlDataUpdate,
            ..
        })
    ));

    let rollback_effects = interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Rollback YAML Data Update").is_ok());
        sim.click("Rollback Data Update")
            .expect("Confirm Rollback Data Update button");
    });
    assert_eq!(
        rollback_effects,
        vec![Effect::Updates(updates::Effect::RollbackYamlDataUpdate)]
    );

    app.reduce(Message::Updates(updates::Message::YamlDataRolledBack(
        YamlRollbackDisplayContent {
            severity: UpdateDisplaySeverity::Success,
            headline: "Rolled back 1 YAML Data file.".to_string(),
            detail_lines: vec!["Rolled back CLASSIC Main.yaml.".to_string()],
            rolled_back: vec!["CLASSIC Main.yaml".to_string()],
            no_previous_version: Vec::new(),
            failed: Vec::new(),
        },
    )));

    {
        let mut final_sim = build_simulator(&app);
        assert!(final_sim.find("Rolled back 1 YAML Data file.").is_ok());
        assert!(final_sim.find("• Rolled back CLASSIC Main.yaml.").is_ok());
        final_sim
            .snapshot(&app.theme(app.main_window_id().unwrap()))
            .expect("tiny-skia snapshot of Settings Updates view should succeed");
    }

    // 4. About modal also exposes a manual Check for Updates trigger.
    app.reduce(Message::OpenAbout);
    let about_update_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Check for Updates")
            .expect("Check for Updates button in About modal");
    });
    assert!(matches!(
        about_update_effects.as_slice(),
        [Effect::Updates(updates::Effect::CheckAppUpdates {
            is_manual: true,
            ..
        })]
    ));
}

#[test]
fn backups_workspace_renders_2x2_cards_missing_game_root_callout_modals_and_open_backups() {
    let (temp, mut app) = new_bootstrapped_app();

    // 1. Navigate to Backups while game_root is unset -> inline callout + Open Backups modal.
    interact_and_reduce(&mut app, |sim| {
        sim.click("Backups").expect("Backups rail button");
    });
    assert_eq!(app.shell.active_workspace, Workspace::Backups);

    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Backups Manager").is_ok());
        assert!(sim.find("Game Folder Not Configured").is_ok());
        assert!(sim.find("Configure Game Folder").is_ok());
        assert!(sim.find("Script Extender (XSE)").is_ok());
        assert!(sim.find("ReShade").is_ok());
        assert!(sim.find("Vulkan").is_ok());
        assert!(sim.find("ENB").is_ok());
        assert!(sim.find(BackupType::XSE.file_patterns().join(", ")).is_ok());
        assert!(sim.find("Open CLASSIC Backups").is_ok());
    }

    // Open CLASSIC Backups when unresolved opens modal with direct Open Settings -> Paths action.
    interact_and_reduce(&mut app, |sim| {
        sim.click("Open CLASSIC Backups")
            .expect("Open CLASSIC Backups header button");
    });
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::BackupsFolderUnavailable)
    );
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("CLASSIC Backups Folder Unavailable").is_ok());
        sim.click("Open Settings → Paths")
            .expect("Open Settings -> Paths modal CTA");
    });
    assert!(app.active_modal.is_none());
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert_eq!(app.settings_ws.active_section(), SettingsSection::Paths);

    // Inline Configure Game Folder callout also routes directly to Settings -> Paths.
    app.reduce(Message::NavigateTo(Workspace::Backups));
    interact_and_reduce(&mut app, |sim| {
        sim.click("Configure Game Folder")
            .expect("Configure Game Folder callout button");
    });
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert_eq!(app.settings_ws.active_section(), SettingsSection::Paths);

    // 2. Configure valid game_root and return to Backups.
    let game_dir = temp.path().join("Fallout4");
    std::fs::create_dir_all(&game_dir).unwrap();
    let UserSettingsUpdatePreview::Accepted(accepted) = app.settings.preview_update(
        UserSettingsUpdate::new().with_game_root(Some(game_dir.display().to_string())),
    ) else {
        panic!("expected accepted game_root update");
    };
    accepted.commit(temp.path()).unwrap();
    app.settings = UserSettings::open(temp.path());

    let enter_effects = app.reduce(Message::NavigateTo(Workspace::Backups));
    let refresh_gen = enter_effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Backups(backups::Effect::RefreshStatuses { generation, .. }) => {
                Some(generation)
            }
            _ => None,
        })
        .expect("entering Backups with valid game_root must refresh backup infos");

    let mut snapshots = [
        BackupTargetSnapshot::empty(BackupType::XSE),
        BackupTargetSnapshot::empty(BackupType::ReShade),
        BackupTargetSnapshot::empty(BackupType::Vulkan),
        BackupTargetSnapshot::empty(BackupType::ENB),
    ];
    snapshots[0].exists = true;
    snapshots[0].file_count = 3;
    snapshots[0].last_snapshot = Some("2026-12-12 19:00:00".to_string());
    app.reduce(Message::Backups(backups::Message::Refreshed {
        generation: refresh_gen,
        snapshots,
    }));

    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Game Folder Not Configured").is_err());
        assert!(sim.find("BACKED UP").is_ok());
        assert!(sim.find("NOT BACKED UP").is_ok());
        assert!(
            sim.find("Last snapshot: 2026-12-12 19:00:00 · 3 files")
                .is_ok()
        );
        sim.snapshot(&app.theme(app.main_window_id().unwrap()))
            .expect("tiny-skia snapshot of Backups 2x2 grid should succeed");
    }

    // Open CLASSIC Backups now resolves to `<game_root>/CLASSIC_Backups`.
    let open_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Open CLASSIC Backups")
            .expect("Open CLASSIC Backups button");
    });
    assert_eq!(
        open_effects,
        vec![Effect::Backups(backups::Effect::OpenBackupsDir(
            OpenBackupsDir::GameBackups(game_dir.join("CLASSIC_Backups"))
        ))]
    );

    // Existing XSE snapshot -> clicking Backup opens Overwrite Decision modal; backdrop does not dismiss.
    interact_and_reduce(&mut app, |sim| {
        sim.click("Backup").expect("XSE Backup button");
    });
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::OverwriteBackup {
                backup_type: BackupType::XSE
            },
            ..
        })
    ));
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Overwrite Script Extender (XSE) Backup?").is_ok());
        assert!(sim.find("Overwrite Backup").is_ok());
        assert!(sim.find("Cancel").is_ok());
        sim.point_at(Point::new(12.0, 12.0));
        let _ = sim.simulate([
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    });
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision { .. })
    ));
    app.reduce(Message::ModalEscapePressed);
    assert!(app.active_modal.is_none());

    // Clicking Remove opens destructive Remove confirmation modal and Confirm runs Remove.
    interact_and_reduce(&mut app, |sim| {
        sim.click("Remove").expect("XSE Remove button");
    });
    let remove_effects = interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Remove Script Extender (XSE) Backup?").is_ok());
        sim.click("Remove Permanently")
            .expect("Confirm Remove Permanently button");
    });
    assert_eq!(
        remove_effects,
        vec![Effect::Backups(backups::Effect::RunOperation {
            game_root: game_dir,
            backup_type: BackupType::XSE,
            kind: BackupOperation::Remove,
        })]
    );
}

#[test]
fn articles_workspace_renders_3x3_curated_grid_from_core_and_opens_https_urls() {
    let (_temp, mut app) = new_bootstrapped_app();

    interact_and_reduce(&mut app, |sim| {
        sim.click("Articles").expect("Articles rail button");
    });
    assert_eq!(app.shell.active_workspace, Workspace::Articles);

    let articles = curated_articles();
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Curated Articles").is_ok());
        for article in articles {
            assert!(
                sim.find(article.title).is_ok(),
                "Articles grid must render core title `{}`",
                article.title
            );
            assert!(
                sim.find(article.description).is_ok(),
                "Articles grid must render core description for `{}`",
                article.title
            );
            assert!(
                sim.find(article.host).is_ok(),
                "Articles grid must render core host `{}` for `{}`",
                article.host,
                article.title
            );
            let badge = article.category.label().to_ascii_uppercase();
            assert!(
                sim.find(badge.as_str()).is_ok(),
                "Articles grid must render category badge `{badge}` for `{}`",
                article.title
            );
        }
        sim.snapshot(&app.theme(app.main_window_id().unwrap()))
            .expect("tiny-skia snapshot of Articles 3x3 grid should succeed");
    }

    // Clicking curated article cards dispatches exact HTTPS URLs from classic-web-core.
    for index in [0usize, 5, 8] {
        let article = articles[index];
        let effects = interact_and_reduce(&mut app, |sim| {
            sim.click(article.title)
                .unwrap_or_else(|err| panic!("clicking `{}` failed: {err}", article.title));
        });
        assert_eq!(
            effects,
            vec![Effect::OpenExternalUrl(article.url.to_string())]
        );
    }
}

#[test]
fn detached_papyrus_monitor_window_renders_unconfigured_waiting_live_kpis_rotation_and_stop() {
    let (temp, mut app) = new_bootstrapped_app();
    let main_id = app.main_window_id().unwrap();

    // 1. Open Papyrus Monitor from top context strip pill when documents_root is unset.
    let open_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Papyrus Monitor")
            .expect("top context strip Papyrus Monitor pill");
    });
    assert!(matches!(
        open_effects.as_slice(),
        [Effect::Papyrus(papyrus::Effect::OpenWindow {
            width: 420,
            height: 360
        })]
    ));

    let papyrus_id = window::Id::unique();
    app.reduce(Message::Papyrus(papyrus::Message::WindowOpened(papyrus_id)));
    let papyrus_size = Size::new(420.0, 360.0);

    // Unconfigured state shows "Documents folder not configured" + Open Settings -> Paths CTA.
    let jump_effects = interact_and_reduce_for_window(&mut app, papyrus_id, papyrus_size, |sim| {
        assert!(sim.find("Documents folder not configured").is_ok());
        assert!(sim.find("Stop Monitoring").is_ok());
        sim.click("Open Settings → Paths")
            .expect("Open Settings -> Paths CTA inside Papyrus window");
    });
    assert_eq!(app.shell.active_workspace, Workspace::Settings);
    assert_eq!(app.settings_ws.active_section(), SettingsSection::Paths);
    assert_eq!(jump_effects, vec![Effect::FocusMainWindow(main_id)]);

    // 2. Configure documents_root -> Papyrus window transitions to Waiting for Papyrus.0.log…
    let docs_dir = temp.path().join("MyDocs");
    std::fs::create_dir_all(&docs_dir).unwrap();
    let UserSettingsUpdatePreview::Accepted(accepted) = app.settings.preview_update(
        UserSettingsUpdate::new().with_documents_root(Some(docs_dir.display().to_string())),
    ) else {
        panic!("expected accepted documents_root update");
    };
    accepted.commit(temp.path()).unwrap();
    let reopened = UserSettings::open(temp.path());
    app.reduce(Message::Settings(settings::Message::Reloaded(Ok(
        Box::new(reopened),
    ))));

    {
        let mut sim = build_simulator_for_window(&app, papyrus_id, papyrus_size);
        assert!(sim.find("Waiting for Papyrus.0.log…").is_ok());
        assert!(
            sim.find("Ensure bEnableLogging=1 is set and launch the game.")
                .is_ok()
        );
        assert!(sim.find("Dumps").is_ok());
        assert!(sim.find("Stacks").is_ok());
        assert!(sim.find("Warnings").is_ok());
        assert!(sim.find("Errors").is_ok());
        assert!(sim.find("Lines Processed").is_ok());
        assert!(sim.find("Dumps/Stacks").is_ok());
        sim.snapshot(&app.theme(papyrus_id))
            .expect("tiny-skia snapshot of Papyrus waiting view should succeed");
    }

    // 3. Feed live Attached/Updated stats and verify KPI counters & ratio render cleanly.
    app.reduce(Message::Papyrus(papyrus::Message::PollEvent(
        PapyrusPollEvent::Attached {
            stats: PapyrusStats {
                dumps: 3,
                stacks: 6,
                warnings: 12,
                errors: 2,
                last_modified: None,
                lines_processed: 48,
            },
        },
    )));
    {
        let mut sim = build_simulator_for_window(&app, papyrus_id, Size::new(380.0, 320.0));
        assert!(sim.find("LIVE").is_ok());
        assert!(sim.find("Monitoring Papyrus.0.log").is_ok());
        assert!(sim.find("0.50").is_ok());
        assert!(sim.find("48").is_ok());
        sim.snapshot(&app.theme(papyrus_id))
            .expect("tiny-skia snapshot of Papyrus live KPI view at min 380x320 should succeed");
    }

    // 4. Feed Rotated event -> displays "Log rotated — counters reset".
    app.reduce(Message::Papyrus(papyrus::Message::PollEvent(
        PapyrusPollEvent::Rotated {
            stats: PapyrusStats::new(),
        },
    )));
    {
        let mut sim = build_simulator_for_window(&app, papyrus_id, papyrus_size);
        assert!(sim.find("Log rotated — counters reset").is_ok());
    }

    // 5. Clicking Stop Monitoring stops polling and collects geometry for close & persistence.
    let stop_effects = interact_and_reduce_for_window(&mut app, papyrus_id, papyrus_size, |sim| {
        sim.click("Stop Monitoring")
            .expect("Stop Monitoring button inside Papyrus window");
    });
    assert!(!app.papyrus.active);
    assert!(!app.is_papyrus_active());
    assert_eq!(
        stop_effects,
        vec![Effect::Papyrus(papyrus::Effect::CollectCloseGeometry(
            papyrus_id
        ))]
    );
}
