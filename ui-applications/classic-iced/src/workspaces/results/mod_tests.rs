use std::fs::FileTimes;
use std::time::{Duration, SystemTime};

use classic_user_settings_core::{
    ICED_RESULTS_LIST_WIDTH_PERCENT_MAX, ICED_RESULTS_LIST_WIDTH_PERCENT_MIN,
    ICED_RESULTS_ZOOM_PERCENT_MAX, ICED_RESULTS_ZOOM_PERCENT_MIN, UserSettings,
    prepare_interactive_startup,
};
use tempfile::TempDir;

use crate::widgets::split_pane::DEFAULT_SPLIT_WIDTH_PERCENT;

use super::*;

fn write_report(dir: &Path, filename: &str, body: &str, secs: u64) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(filename);
    std::fs::write(&path, body).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(
            FileTimes::new().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
        )
        .unwrap();
    path
}

fn discover_now(ws: &mut ResultsWorkspace, ctx: ResultsContext<'_>) -> Outcome {
    let Effect::DiscoverReports(plan) =
        ws.begin_discovery(ctx.classic_root, ctx.settings, ctx.custom_scan_folder)
    else {
        unreachable!();
    };
    ws.reduce(Message::Discovered(plan.execute()), ctx)
}

fn setup_results() -> (TempDir, UserSettings, ResultsWorkspace) {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;
    let ws = ResultsWorkspace::from_settings(&settings);
    (temp, settings, ws)
}

fn ctx<'a>(
    root: &'a Path,
    settings: &'a UserSettings,
    is_results_active: bool,
    watcher_paused: bool,
    shortcuts_enabled: bool,
) -> ResultsContext<'a> {
    ResultsContext {
        classic_root: root,
        settings,
        custom_scan_folder: "",
        is_results_active,
        watcher_paused,
        shortcuts_enabled,
    }
}

#[test]
fn select_report_marks_catalog_entry_read_and_emits_load_report() {
    let (temp, settings, mut ws) = setup_results();
    let dir_a = temp.path().join("Crash Logs");
    let old_path = write_report(&dir_a, "crash-2026-01-01-10-00-00-AUTOSCAN.md", "old", 100);

    let off_results = ctx(temp.path(), &settings, false, false, false);
    let _ = discover_now(&mut ws, off_results);
    assert_eq!(ws.unread_count(), 0);
    assert!(!ws.is_report_new(&old_path));

    let new_path = write_report(&dir_a, "crash-2026-01-02-12-00-00-AUTOSCAN.md", "new", 200);
    let _ = discover_now(&mut ws, off_results);
    assert_eq!(ws.unread_count(), 1);
    assert!(ws.is_report_new(&new_path));

    // Selecting a NEW report via reduce marks it read and emits LoadReport.
    let on_results = ctx(temp.path(), &settings, true, false, true);
    let sel = ws.reduce(Message::SelectReport(new_path.clone()), on_results);
    assert_eq!(
        sel.effects,
        vec![Effect::LoadReport {
            path: new_path.clone(),
            generation: 1,
        }]
    );
    assert!(!ws.is_report_new(&new_path));
    assert_eq!(ws.unread_count(), 0);
}

#[test]
fn load_generation_discards_stale_report_completions() {
    let (temp, settings, mut ws) = setup_results();
    let on_results = ctx(temp.path(), &settings, true, false, true);

    let path_a = PathBuf::from("report-a-AUTOSCAN.md");
    let path_b = PathBuf::from("report-b-AUTOSCAN.md");

    let _ = ws.reduce(Message::SelectReport(path_a.clone()), on_results);
    let gen_a = ws.load_generation;
    let _ = ws.reduce(Message::SelectReport(path_b.clone()), on_results);
    let gen_b = ws.load_generation;
    assert!(gen_b > gen_a);

    // Late completion for report A is discarded completely.
    assert_eq!(
        ws.reduce(
            Message::ReportLoaded {
                generation: gen_a,
                path: path_a,
                result: Ok("# Stale Report A".to_string()),
            },
            on_results,
        ),
        Outcome::empty()
    );
    assert!(matches!(
        &ws.viewer,
        ReportViewerState::Loading { path } if path == &path_b
    ));

    // Fresh completion for report B is accepted.
    assert_eq!(
        ws.reduce(
            Message::ReportLoaded {
                generation: gen_b,
                path: path_b,
                result: Ok("# Fresh Report B".to_string()),
            },
            on_results,
        ),
        Outcome::empty()
    );
    assert_eq!(ws.loaded_raw_markdown(), Some("# Fresh Report B"));
}

#[test]
fn normal_reports_parse_in_one_chunked_pass_and_large_reports_slice_and_abort_on_generation_change()
{
    let (temp, settings, mut ws) = setup_results();
    let on_results = ctx(temp.path(), &settings, true, false, true);

    // 1. Normal report (~96 KB, <= 256 KB): parses completely in one pass.
    let paragraph =
        "This is a realistic Autoscan Report diagnostic paragraph with **bold** and `inline`.\n\n";
    let normal_md = paragraph.repeat(1200);
    assert!(normal_md.len() > NORMAL_CHUNK_TARGET_BYTES);
    assert!(normal_md.len() <= LARGE_REPORT_THRESHOLD_BYTES);

    let _ = ws.reduce(
        Message::SelectReport(PathBuf::from("normal-AUTOSCAN.md")),
        on_results,
    );
    let gen_normal = ws.load_generation;
    let out = ws.reduce(
        Message::ReportLoaded {
            generation: gen_normal,
            path: PathBuf::from("normal-AUTOSCAN.md"),
            result: Ok(normal_md.clone()),
        },
        on_results,
    );
    assert!(out.effects.is_empty());
    assert!(!ws.is_rendering_chunks());
    let ReportViewerState::Ready(view) = &ws.viewer else {
        panic!("expected Ready viewer after normal report load");
    };
    assert_eq!(view.parsed_offset, normal_md.len());

    // 2. Large report (> 256 KB): schedules incremental chunk ticks via reduce.
    let large_md = paragraph.repeat(4500);
    assert!(large_md.len() > LARGE_REPORT_THRESHOLD_BYTES);

    let _ = ws.reduce(
        Message::SelectReport(PathBuf::from("large-AUTOSCAN.md")),
        on_results,
    );
    let gen_large = ws.load_generation;
    let mut tick_out = ws.reduce(
        Message::ReportLoaded {
            generation: gen_large,
            path: PathBuf::from("large-AUTOSCAN.md"),
            result: Ok(large_md.clone()),
        },
        on_results,
    );
    assert_eq!(
        tick_out.effects,
        vec![Effect::ScheduleMarkdownChunkTick {
            generation: gen_large
        }]
    );
    assert!(ws.is_rendering_chunks());

    let mut ticks = 0usize;
    while let Some(Effect::ScheduleMarkdownChunkTick { generation }) = tick_out.effects.first() {
        ticks += 1;
        tick_out = ws.reduce(Message::RenderChunkTick(*generation), on_results);
        assert!(ticks < 64, "chunk rendering should converge rapidly");
    }
    assert!(ticks >= 2, "large report should take multiple frame ticks");
    assert!(!ws.is_rendering_chunks());

    // 3. Switching selection aborts stale chunk ticks immediately.
    let _ = ws.reduce(
        Message::SelectReport(PathBuf::from("large2-AUTOSCAN.md")),
        on_results,
    );
    let gen_large_2 = ws.load_generation;
    let _ = ws.reduce(
        Message::ReportLoaded {
            generation: gen_large_2,
            path: PathBuf::from("large2-AUTOSCAN.md"),
            result: Ok(large_md),
        },
        on_results,
    );
    assert!(ws.is_rendering_chunks());

    let _ = ws.reduce(
        Message::SelectReport(PathBuf::from("other-AUTOSCAN.md")),
        on_results,
    );
    assert_eq!(
        ws.reduce(Message::RenderChunkTick(gen_large_2), on_results),
        Outcome::empty()
    );
    assert!(!ws.is_rendering_chunks());
}

#[test]
fn chunk_boundary_handles_multibyte_utf8_and_fenced_code_blocks_safely() {
    let mut doc = String::new();
    doc.push_str("# Heading — 日本語テスト\n\n```text\n");
    for i in 0..400 {
        doc.push_str(&format!("frame {i}: 0xDEADBEEF — café\n\n"));
    }
    doc.push_str("```\n\nAfter fence paragraph.\n\n");

    let mut content = markdown::Content::new();
    let end = push_markdown_budget(&mut content, &doc, 0, doc.len());
    assert_eq!(end, doc.len());
    assert!(!content.items().is_empty());
}

#[test]
fn zoom_and_split_clamping_and_close_persistence_eligibility() {
    let (temp, settings, mut ws) = setup_results();
    let on_results = ctx(temp.path(), &settings, true, false, true);

    assert_eq!(ws.zoom_percent, DEFAULT_RESULTS_ZOOM_PERCENT);
    assert_eq!(ws.list_width_percent, DEFAULT_SPLIT_WIDTH_PERCENT);
    assert_eq!(ws.persistable_zoom_and_split(&settings), (None, None));

    // Zoom clamping 80..=200 stepping by 10; zero disk effects on tick
    for _ in 0..5 {
        assert_eq!(ws.reduce(Message::ZoomOut, on_results), Outcome::empty());
    }
    assert_eq!(ws.zoom_percent, ICED_RESULTS_ZOOM_PERCENT_MIN);
    for _ in 0..20 {
        assert_eq!(ws.reduce(Message::ZoomIn, on_results), Outcome::empty());
    }
    assert_eq!(ws.zoom_percent, ICED_RESULTS_ZOOM_PERCENT_MAX);

    // Split width clamping 20..=60; zero disk effects on drag tick
    assert_eq!(
        ws.reduce(Message::SplitResized(5), on_results),
        Outcome::empty()
    );
    assert_eq!(ws.list_width_percent, ICED_RESULTS_LIST_WIDTH_PERCENT_MIN);
    assert_eq!(
        ws.persistable_zoom_and_split(&settings),
        (
            Some(ICED_RESULTS_ZOOM_PERCENT_MAX),
            Some(ICED_RESULTS_LIST_WIDTH_PERCENT_MIN)
        )
    );

    ws.reduce(Message::SplitResized(95), on_results);
    assert_eq!(ws.list_width_percent, ICED_RESULTS_LIST_WIDTH_PERCENT_MAX);

    ws.reduce(Message::ZoomReset, on_results);
    assert_eq!(ws.zoom_percent, DEFAULT_RESULTS_ZOOM_PERCENT);
    assert_eq!(
        ws.persistable_zoom_and_split(&settings),
        (None, Some(ICED_RESULTS_LIST_WIDTH_PERCENT_MAX))
    );

    // Missing / degraded settings never request UI.iced persistence.
    let missing = UserSettings::published_defaults();
    assert_eq!(ws.persistable_zoom_and_split(&missing), (None, None));
}

#[test]
fn delete_request_confirmation_and_adjacent_selection_flow() {
    let (temp, settings, mut ws) = setup_results();
    let dir = temp.path().join("Crash Logs");
    let on_results = ctx(temp.path(), &settings, true, false, true);

    let r1 = write_report(&dir, "crash-2026-01-03-AUTOSCAN.md", "r1", 300);
    let r2 = write_report(&dir, "crash-2026-01-02-AUTOSCAN.md", "r2", 200);
    let r3 = write_report(&dir, "crash-2026-01-01-AUTOSCAN.md", "r3", 100);

    let _ = discover_now(&mut ws, on_results);
    assert_eq!(ws.selected_path.as_ref(), Some(&r1));

    // RequestDelete emits DecisionKind::DeleteReport modal signal
    let req = ws.reduce(Message::RequestDelete, on_results);
    assert!(matches!(
        req.signals.as_slice(),
        [ShellSignal::OpenModal(ActiveModal::Decision {
            kind: DecisionKind::DeleteReport { path },
            ..
        })] if path == &r1
    ));

    // ConfirmDelete emits Effect::DeleteReport
    assert_eq!(
        ws.reduce(Message::ConfirmDelete(r1.clone()), on_results),
        Outcome::effect(Effect::DeleteReport { path: r1.clone() })
    );

    // ReportDeleted selects adjacent r2 and triggers discovery
    let del1 = ws.reduce(
        Message::ReportDeleted {
            path: r1,
            result: Ok(()),
        },
        on_results,
    );
    assert_eq!(ws.selected_path.as_ref(), Some(&r2));
    assert!(del1.effects.iter().any(|e| matches!(
        e,
        Effect::LoadReport { path, .. } if path == &r2
    )));
    assert!(
        del1.effects
            .iter()
            .any(|e| matches!(e, Effect::DiscoverReports(_)))
    );

    // Select last (r3) and delete it -> selects previous (r2)
    ws.reduce(Message::SelectReport(r3.clone()), on_results);
    let _ = ws.reduce(
        Message::ReportDeleted {
            path: r3,
            result: Ok(()),
        },
        on_results,
    );
    assert_eq!(ws.selected_path.as_ref(), Some(&r2));

    // Delete final remaining report -> empty state
    let _ = ws.reduce(
        Message::ReportDeleted {
            path: r2,
            result: Ok(()),
        },
        on_results,
    );
    assert!(ws.selected_path.is_none());
    assert!(matches!(ws.viewer, ReportViewerState::Empty));
}

#[test]
fn watcher_pause_shortcuts_links_clipboard_and_open_folder_signals() {
    let (temp, settings, mut ws) = setup_results();

    // Watcher paused suppresses DirectoryChanged; active triggers DiscoverReports
    let paused = ctx(temp.path(), &settings, true, true, true);
    assert_eq!(
        ws.reduce(Message::DirectoryChanged, paused),
        Outcome::empty()
    );

    let active = ctx(temp.path(), &settings, true, false, true);
    assert!(matches!(
        ws.reduce(Message::DirectoryChanged, active)
            .effects
            .as_slice(),
        [Effect::DiscoverReports(_)]
    ));

    // Shortcuts suppressed when shortcuts_enabled == false
    let disabled = ctx(temp.path(), &settings, false, false, false);
    assert_eq!(
        ws.reduce(Message::ShortcutFocusSearch, disabled),
        Outcome::empty()
    );
    assert_eq!(
        ws.reduce(Message::ShortcutRefresh, disabled),
        Outcome::empty()
    );
    ws.reduce(Message::ShortcutZoomIn, disabled);
    assert_eq!(ws.zoom_percent, 100);

    // Shortcuts active when enabled
    assert_eq!(
        ws.reduce(Message::ShortcutFocusSearch, active),
        Outcome::effect(Effect::FocusSearchInput)
    );
    assert!(matches!(
        ws.reduce(Message::ShortcutRefresh, active)
            .effects
            .as_slice(),
        [Effect::DiscoverReports(_)]
    ));
    ws.reduce(Message::ShortcutZoomIn, active);
    assert_eq!(ws.zoom_percent, 110);
    ws.reduce(Message::ShortcutZoomOut, active);
    assert_eq!(ws.zoom_percent, 100);

    // OpenFolder with no selection opens Crash Logs; with selection reveals selected file
    assert_eq!(
        ws.reduce(Message::OpenFolder, active),
        Outcome::signal(ShellSignal::OpenPath(temp.path().join("Crash Logs")))
    );
    let report = temp.path().join("Crash Logs").join("crash-AUTOSCAN.md");
    ws.reduce(Message::SelectReport(report.clone()), active);
    assert_eq!(
        ws.reduce(Message::OpenFolder, active),
        Outcome::signal(ShellSignal::RevealPath(report.clone()))
    );

    // Clipboard signals (CopyPath, CopyAll, CopyCodeBlock)
    assert_eq!(
        ws.reduce(Message::CopyPath, active),
        Outcome::signal(ShellSignal::CopyToClipboard {
            label: "Path".to_string(),
            text: report.display().to_string(),
        })
    );
    let load_gen = ws.load_generation;
    ws.reduce(
        Message::ReportLoaded {
            generation: load_gen,
            path: report,
            result: Ok("# Body".to_string()),
        },
        active,
    );
    assert_eq!(
        ws.reduce(Message::CopyAll, active),
        Outcome::signal(ShellSignal::CopyToClipboard {
            label: "Report".to_string(),
            text: "# Body".to_string(),
        })
    );
    assert_eq!(
        ws.reduce(Message::CopyCodeBlock("let x = 1;".to_string()), active),
        Outcome::signal(ShellSignal::CopyToClipboard {
            label: "Code Block".to_string(),
            text: "let x = 1;".to_string(),
        })
    );

    // Link classification & parent-folder fallback notice
    assert_eq!(
        ws.reduce(
            Message::LinkClicked("https://www.nexusmods.com/fallout4".to_string()),
            active
        ),
        Outcome::signal(ShellSignal::OpenExternalUrl(
            "https://www.nexusmods.com/fallout4".to_string()
        ))
    );
    assert_eq!(
        ws.reduce(
            Message::LinkClicked(
                "  HTTPS://github.com/evildarkarchon/CLASSIC-Fallout4  ".to_string()
            ),
            active
        ),
        Outcome::signal(ShellSignal::OpenExternalUrl(
            "https://github.com/evildarkarchon/CLASSIC-Fallout4".to_string()
        ))
    );
    assert!(matches!(
        ws.reduce(
            Message::LinkClicked("file:///C:/Logs/crash.log".to_string()),
            active
        )
        .effects
        .as_slice(),
        [Effect::OpenFileLink(_)]
    ));
    let rejected = ws.reduce(
        Message::LinkClicked("javascript:alert(1)".to_string()),
        active,
    );
    assert!(matches!(
        rejected.effects.as_slice(),
        [Effect::ScheduleNoticeClear { .. }]
    ));
    assert!(ws.notice.as_ref().is_some_and(|n| n.is_warning));

    let fallback = ws.reduce(
        Message::FileLinkOpened(Ok(FileOpenOutcome::OpenedParentFallback {
            missing_target: PathBuf::from(r"C:\Logs\deleted.log"),
            opened_parent: PathBuf::from(r"C:\Logs"),
        })),
        active,
    );
    assert!(matches!(
        fallback.effects.as_slice(),
        [Effect::ScheduleNoticeClear { .. }]
    ));
    assert!(
        ws.notice
            .as_ref()
            .is_some_and(|n| n.message.contains("opened parent folder"))
    );
}

#[test]
fn link_clicked_routes_canonical_https_file_links_and_rejects_unsafe_schemes() {
    let (temp, settings, mut ws) = setup_results();
    let active = ctx(temp.path(), &settings, true, false, true);

    assert_eq!(
        ws.reduce(
            Message::LinkClicked("https://www.nexusmods.com/fallout4".to_string()),
            active
        ),
        Outcome::signal(ShellSignal::OpenExternalUrl(
            "https://www.nexusmods.com/fallout4".to_string()
        ))
    );
    assert_eq!(
        ws.reduce(
            Message::LinkClicked(
                "  HTTPS://github.com/evildarkarchon/CLASSIC-Fallout4  ".to_string()
            ),
            active
        ),
        Outcome::signal(ShellSignal::OpenExternalUrl(
            "https://github.com/evildarkarchon/CLASSIC-Fallout4".to_string()
        ))
    );

    #[cfg(windows)]
    {
        for (raw_uri, expected_path) in [
            (
                "file:///C:/Users/Test%20User/crash-AUTOSCAN.md",
                PathBuf::from(r"C:\Users\Test User\crash-AUTOSCAN.md"),
            ),
            (
                "FILE://localhost/D:/Fallout%204/Logs/crash.log",
                PathBuf::from(r"D:\Fallout 4\Logs\crash.log"),
            ),
            (
                "file://fileserver/share/report.md",
                PathBuf::from(r"\\fileserver\share\report.md"),
            ),
        ] {
            assert_eq!(
                ws.reduce(Message::LinkClicked(raw_uri.to_string()), active),
                Outcome::effect(Effect::OpenFileLink(expected_path)),
                "expected `{raw_uri}` to emit Effect::OpenFileLink with resolved path"
            );
        }
    }

    #[cfg(not(windows))]
    {
        assert_eq!(
            ws.reduce(
                Message::LinkClicked("file:///tmp/Test%20User/crash-AUTOSCAN.md".to_string()),
                active
            ),
            Outcome::effect(Effect::OpenFileLink(PathBuf::from(
                "/tmp/Test User/crash-AUTOSCAN.md"
            )))
        );
    }

    for rejected in [
        "",
        "   ",
        "http://example.com",
        "ftp://example.com/file.zip",
        "javascript:alert(1)",
        "mailto:user@example.com",
        "ms-msdt:/id/PCWDiagnostic",
        "data:text/html,<script>alert(1)</script>",
        "file://",
        "file:///",
        "https://",
        "relative/path.md",
    ] {
        ws.notice = None;
        let outcome = ws.reduce(Message::LinkClicked(rejected.to_string()), active);
        assert!(
            outcome.signals.is_empty(),
            "rejected URI `{rejected}` must not emit shell signals"
        );
        assert!(
            matches!(
                outcome.effects.as_slice(),
                [Effect::ScheduleNoticeClear { .. }]
            ),
            "rejected URI `{rejected}` must schedule a warning notice clear"
        );
        assert!(
            ws.notice
                .as_ref()
                .is_some_and(|n| n.is_warning && !n.message.is_empty()),
            "rejected URI `{rejected}` must set a non-empty warning notice"
        );
    }
}

#[test]
fn request_open_reports_waits_for_unlisted_newest_report_before_selecting() {
    let (temp, settings, mut ws) = setup_results();
    let dir = temp.path().join("Crash Logs");
    std::fs::create_dir_all(&dir).unwrap();

    let off_results = ctx(temp.path(), &settings, false, false, false);
    // Seed empty Crash Logs baseline first.
    let _ = discover_now(&mut ws, off_results);

    let older_new = write_report(&dir, "crash-2026-01-01-10-00-00-AUTOSCAN.md", "older", 100);
    let _ = discover_now(&mut ws, off_results);
    assert_eq!(ws.unread_count(), 1);

    // Write & register latest_new before discovery arrives.
    let latest_new = write_report(&dir, "crash-2026-01-02-12-00-00-AUTOSCAN.md", "latest", 200);
    ws.record_session_generated_reports(std::slice::from_ref(&latest_new));
    assert_eq!(ws.unread_count(), 2);

    let open_out = ws.request_open_reports(
        std::slice::from_ref(&latest_new),
        temp.path(),
        &settings,
        "",
    );
    let plan = open_out
        .effects
        .into_iter()
        .find_map(|e| match e {
            Effect::DiscoverReports(plan) => Some(plan),
            _ => None,
        })
        .expect("request_open_reports should dispatch DiscoverReports");
    assert_ne!(
        ws.selected_path.as_ref(),
        Some(&older_new),
        "must not prematurely select older unread report before latest discovery returns"
    );

    let on_results = ctx(temp.path(), &settings, true, false, true);
    let load_out = ws.reduce(Message::Discovered(plan.execute()), on_results);
    assert_eq!(ws.selected_path.as_ref(), Some(&latest_new));
    assert!(!ws.is_report_new(&latest_new));
    assert!(ws.is_report_new(&older_new));
    assert_eq!(ws.unread_count(), 1);
    assert!(load_out.effects.iter().any(|e| matches!(
        e,
        Effect::LoadReport { path, .. } if path == &latest_new
    )));
}

#[test]
fn overwritten_selected_new_report_stays_unread_while_off_results_until_enter() {
    let (temp, settings, mut ws) = setup_results();
    let dir = temp.path().join("Crash Logs");

    let report_path = write_report(&dir, "crash-2026-01-01-10-00-00-AUTOSCAN.md", "v1", 100);
    let on_results = ctx(temp.path(), &settings, true, false, true);
    let off_results = ctx(temp.path(), &settings, false, false, false);

    let _ = discover_now(&mut ws, on_results);
    assert_eq!(ws.unread_count(), 0);

    ws.record_session_generated_reports(std::slice::from_ref(&report_path));
    assert_eq!(ws.unread_count(), 1);

    let _ = write_report(
        &dir,
        "crash-2026-01-01-10-00-00-AUTOSCAN.md",
        "v2 overwritten content",
        200,
    );
    let reload = discover_now(&mut ws, off_results);
    assert!(matches!(
        reload.effects.as_slice(),
        [Effect::LoadReport { .. }]
    ));
    assert!(ws.is_report_new(&report_path));
    assert_eq!(ws.unread_count(), 1);

    // Entering Results marks the currently visible report read.
    let _ = ws.mark_visible_read_on_enter();
    assert!(!ws.is_report_new(&report_path));
    assert_eq!(ws.unread_count(), 0);
}
