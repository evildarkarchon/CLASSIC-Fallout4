//! Headless `iced_test::Simulator` UI integration tests for the `Results` workspace:
//! - Newest-first `*-AUTOSCAN.md` list, search filtering, `NEW` badge & rail counter lifecycle,
//! - Chunked Markdown rendering (`<= 256 KB` single-pass vs `> 256 KB` `"Rendering…"` status),
//! - `Copy Path`, `Copy All`, and hover fenced code-block `Copy` with `"Copied!"` only on `Ok(())`,
//! - Zoom controls (`80..=200%`), `Open Folder` Explorer `/select` reveal, link scheme warnings,
//! - Resizable split pane drag clamping (`20..=60%`) without per-tick disk persistence,
//! - Destructive `Delete` confirmation modal (`Cancel` default / Escape, `Delete Permanently`).

mod common;

use std::path::Path;
use std::time::{Duration, SystemTime};

use classic_iced::app::{App, Effect};
use classic_iced::message::Message;
use classic_iced::state::modals::{ActiveModal, DecisionKind};
use classic_iced::state::results::{LARGE_REPORT_THRESHOLD_BYTES, ReportViewerState};
use classic_iced::state::shell::Workspace;
use classic_iced::theme::layout;
use classic_iced::widgets::split_pane::{DIVIDER_HANDLE_WIDTH, split_pane_widths};
use classic_scanlog_core::report_discovery::{DiscoveredReport, parse_report_filename_timestamp};
use classic_user_settings_core::{UserSettings, bootstrap_if_missing};
use iced::{Event, Point, mouse};
use tempfile::TempDir;

use common::{DEFAULT_TEST_SIZE, build_simulator, interact_and_reduce};

fn new_bootstrapped_app() -> (TempDir, App) {
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());
    let app = App::new_for_testing(temp.path().to_path_buf(), settings);
    (temp, app)
}

fn make_report(dir: &Path, filename: &str, body: &str, secs: u64) -> DiscoveredReport {
    std::fs::create_dir_all(dir).expect("create report dir");
    let path = dir.join(filename);
    std::fs::write(&path, body).expect("write report");
    DiscoveredReport {
        filename: filename.to_string(),
        path,
        timestamp: parse_report_filename_timestamp(filename),
        size_bytes: body.len() as u64,
        modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
    }
}

#[test]
fn results_workspace_renders_list_search_filter_new_badge_mark_as_read_and_markdown() {
    let (temp, mut app) = new_bootstrapped_app();
    let crash_logs = temp.path().join("Crash Logs");

    let older_md = "# Older Autoscan Report\n\nEverything looked calm.\n";
    let newer_md = "# Newer Autoscan Report\n\nSuspect plugin: `BrokenMod.esp`\n\n```ini\nbEnableLogging=1\n```\n";

    let older = make_report(
        &crash_logs,
        "crash-2026-01-01-10-00-00-AUTOSCAN.md",
        older_md,
        100,
    );

    // Seed baseline while on Scan -> pre-existing report must NOT be NEW.
    app.reduce(Message::ResultsDiscovered {
        generation: 1,
        scanned_dirs: vec![crash_logs.clone()],
        reports: vec![older.clone()],
    });
    assert_eq!(app.shell.session_new_reports_count, 0);

    // A new report appears later in the session -> receives NEW badge and increments rail count.
    let newer = make_report(
        &crash_logs,
        "crash-2026-01-02-14-30-00-AUTOSCAN.md",
        newer_md,
        200,
    );
    app.reduce(Message::ResultsDiscovered {
        generation: 2,
        scanned_dirs: vec![crash_logs.clone()],
        reports: vec![newer.clone(), older.clone()],
    });
    assert_eq!(app.shell.session_new_reports_count, 1);
    assert!(app.results.is_report_new(&newer.path));

    // Switch to Results via left rail -> automatically selects newest session-new report and marks it read.
    let nav_effects = interact_and_reduce(&mut app, |sim| {
        assert!(
            sim.find("1").is_ok(),
            "rail badge should show 1 unread report"
        );
        sim.click("Results").expect("Results rail button");
    });
    assert_eq!(app.shell.active_workspace, Workspace::Results);
    assert_eq!(app.results.selected_path.as_ref(), Some(&newer.path));
    assert_eq!(app.shell.session_new_reports_count, 0);
    assert!(!app.results.is_report_new(&newer.path));

    let load_gen = nav_effects
        .iter()
        .find_map(|e| match e {
            Effect::LoadReport { path, generation } if path == &newer.path => Some(*generation),
            _ => None,
        })
        .expect("switching to Results should dispatch LoadReport for newest report");

    app.reduce(Message::ResultsReportLoaded {
        generation: load_gen,
        path: newer.path.clone(),
        result: Ok(newer_md.to_string()),
    });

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
    app.reduce(Message::ResultsSearchChanged("2026-01-01".to_string()));
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("crash-2026-01-01-10-00-00-AUTOSCAN.md").is_ok());
        assert!(sim.find("1/2").is_ok());
    }

    app.reduce(Message::ResultsSearchChanged("no-such-report".to_string()));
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
    let report = make_report(
        &crash_logs,
        "crash-2026-02-01-08-00-00-AUTOSCAN.md",
        raw_md,
        100,
    );

    app.reduce(Message::NavigateTo(Workspace::Results));
    let load_effects = app.reduce(Message::ResultsDiscovered {
        generation: 1,
        scanned_dirs: vec![crash_logs],
        reports: vec![report.clone()],
    });
    let load_gen = load_effects
        .iter()
        .find_map(|e| match e {
            Effect::LoadReport { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("LoadReport effect");
    app.reduce(Message::ResultsReportLoaded {
        generation: load_gen,
        path: report.path.clone(),
        result: Ok(raw_md.to_string()),
    });

    // 1. Copy Path emits WriteClipboard with exact path.
    let copy_path_effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Copy Path").expect("Copy Path button");
    });
    assert!(copy_path_effects.iter().any(|e| matches!(
        e,
        Effect::WriteClipboard { label, text, .. }
            if label == "Path" && text == &report.path.display().to_string()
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

    let r1 = make_report(
        &crash_logs,
        "crash-2026-03-02-12-00-00-AUTOSCAN.md",
        "# Newer Report\n",
        200,
    );
    let r2 = make_report(
        &crash_logs,
        "crash-2026-03-01-12-00-00-AUTOSCAN.md",
        "# Adjacent Report\n",
        100,
    );

    app.reduce(Message::NavigateTo(Workspace::Results));
    app.reduce(Message::ResultsDiscovered {
        generation: 1,
        scanned_dirs: vec![crash_logs],
        reports: vec![r1.clone(), r2.clone()],
    });
    app.reduce(Message::ResultsReportLoaded {
        generation: app.results.load_generation,
        path: r1.path.clone(),
        result: Ok("# Newer Report\n".to_string()),
    });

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
    assert_eq!(open_effects, vec![Effect::RevealPath(r1.path.clone())]);

    // Delete opens Decision modal (Cancel default, Delete Permanently destructive button)
    interact_and_reduce(&mut app, |sim| {
        sim.click("Delete").expect("Delete button");
    });
    assert!(matches!(
        &app.active_modal,
        Some(ActiveModal::Decision {
            kind: DecisionKind::DeleteReport { path },
            ..
        }) if path == &r1.path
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
    assert_eq!(app.results.selected_path.as_ref(), Some(&r1.path));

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
        vec![Effect::DeleteReport {
            path: r1.path.clone()
        }]
    );
    assert!(app.active_modal.is_none());

    // Completing deletion selects adjacent report r2 and triggers LoadReport + DiscoverReports.
    let deleted_effects = app.reduce(Message::ResultsReportDeleted {
        path: r1.path.clone(),
        result: Ok(()),
    });
    assert_eq!(app.results.selected_path.as_ref(), Some(&r2.path));
    assert!(deleted_effects.iter().any(|e| matches!(
        e,
        Effect::LoadReport { path, .. } if path == &r2.path
    )));
    assert!(
        deleted_effects
            .iter()
            .any(|e| matches!(e, Effect::DiscoverReports { .. }))
    );

    // Deleting the final remaining report clears selection to empty state.
    let final_deleted = app.reduce(Message::ResultsReportDeleted {
        path: r2.path.clone(),
        result: Ok(()),
    });
    assert!(app.results.selected_path.is_none());
    assert!(matches!(app.results.viewer, ReportViewerState::Empty));
    assert!(
        !final_deleted
            .iter()
            .any(|e| matches!(e, Effect::LoadReport { .. }))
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

    let report = make_report(
        &crash_logs,
        "crash-2026-04-01-12-00-00-AUTOSCAN.md",
        &large_md,
        300,
    );

    app.reduce(Message::NavigateTo(Workspace::Results));
    app.reduce(Message::ResultsDiscovered {
        generation: 1,
        scanned_dirs: vec![crash_logs],
        reports: vec![report.clone()],
    });

    let load_gen = app.results.load_generation;
    let first_tick = app.reduce(Message::ResultsReportLoaded {
        generation: load_gen,
        path: report.path.clone(),
        result: Ok(large_md),
    });
    assert_eq!(
        first_tick,
        vec![Effect::ScheduleMarkdownChunkTick {
            generation: load_gen
        }]
    );
    assert!(app.results.is_rendering_chunks());

    // Header band displays subtle "Rendering…" status while chunks remain.
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("Rendering…").is_ok());
    }

    // Drain remaining chunk ticks until complete -> "Rendering…" clears.
    while app.results.is_rendering_chunks() {
        let _ = app.reduce(Message::ResultsRenderChunkTick(load_gen));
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
