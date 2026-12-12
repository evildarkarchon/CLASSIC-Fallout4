use std::time::Duration;

use classic_user_settings_core::{UserSettings, bootstrap_if_missing};
use tempfile::TempDir;

use crate::widgets::split_pane::{
    DEFAULT_SPLIT_WIDTH_PERCENT, MAX_SPLIT_WIDTH_PERCENT, MIN_SPLIT_WIDTH_PERCENT,
};

use super::*;

fn sample_report(dir: &Path, filename: &str, size_bytes: u64, secs: u64) -> DiscoveredReport {
    DiscoveredReport {
        filename: filename.to_string(),
        path: dir.join(filename),
        timestamp: classic_scanlog_core::report_discovery::parse_report_filename_timestamp(
            filename,
        ),
        size_bytes,
        modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
    }
}

#[test]
fn baseline_seeding_prevents_preexisting_reports_from_starting_new_and_tracks_mark_as_read() {
    let temp = TempDir::new().expect("temp dir");
    let dir_a = temp.path().join("Crash Logs");
    let dir_b = temp.path().join("Custom Logs");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let settings = UserSettings::published_defaults();
    let mut state = ResultsState::from_settings(&settings);

    // Initial discovery seeds dir_a baseline: pre-existing reports must NOT be NEW.
    let old_report = sample_report(&dir_a, "crash-2026-01-01-10-00-00-AUTOSCAN.md", 1024, 100);
    let _ = state.apply_discovered_reports(
        1,
        std::slice::from_ref(&dir_a),
        vec![old_report.clone()],
        false,
    );
    assert_eq!(state.unread_count(), 0);
    assert!(!state.is_report_new(&old_report.path));

    // Adding a second directory with pre-existing reports seeds dir_b without marking them NEW.
    let dir_b_old = sample_report(&dir_b, "crash-2026-01-01-09-00-00-AUTOSCAN.md", 2048, 90);
    let _ = state.apply_discovered_reports(
        2,
        &[dir_a.clone(), dir_b.clone()],
        vec![old_report.clone(), dir_b_old.clone()],
        false,
    );
    assert_eq!(state.unread_count(), 0);
    assert!(!state.is_report_new(&dir_b_old.path));

    // A newly added report in already-seeded dir_a gets NEW badge and increments unread count.
    let new_report_1 = sample_report(&dir_a, "crash-2026-01-02-12-00-00-AUTOSCAN.md", 3000, 200);
    let new_report_2 = sample_report(&dir_b, "crash-2026-01-02-13-00-00-AUTOSCAN.md", 3500, 210);
    let _ = state.apply_discovered_reports(
        3,
        &[dir_a.clone(), dir_b.clone()],
        vec![
            new_report_2.clone(),
            new_report_1.clone(),
            old_report.clone(),
            dir_b_old.clone(),
        ],
        false,
    );
    assert_eq!(state.unread_count(), 2);
    assert!(state.is_report_new(&new_report_1.path));
    assert!(state.is_report_new(&new_report_2.path));
    assert!(!state.is_report_new(&old_report.path));

    // Selecting/viewing a NEW report marks it read and decrements unread count.
    let (_path, gen1) = state.select_and_begin_load(new_report_2.path.clone());
    assert_eq!(gen1, 1);
    assert!(!state.is_report_new(&new_report_2.path));
    assert!(state.is_report_new(&new_report_1.path));
    assert_eq!(state.unread_count(), 1);

    // Viewing the second NEW report clears the last badge.
    let (_path, gen2) = state.select_and_begin_load(new_report_1.path.clone());
    assert_eq!(gen2, 2);
    assert!(!state.is_report_new(&new_report_1.path));
    assert_eq!(state.unread_count(), 0);
}

#[test]
fn load_generation_discards_stale_report_completions() {
    let settings = UserSettings::published_defaults();
    let mut state = ResultsState::from_settings(&settings);

    let path_a = PathBuf::from("report-a-AUTOSCAN.md");
    let path_b = PathBuf::from("report-b-AUTOSCAN.md");

    let (_, gen_a) = state.select_and_begin_load(path_a.clone());
    let (_, gen_b) = state.select_and_begin_load(path_b.clone());
    assert!(gen_b > gen_a);

    // Late completion for report A must be discarded completely.
    assert_eq!(
        state.apply_report_loaded(gen_a, path_a, Ok("# Stale Report A".to_string())),
        None
    );
    assert!(matches!(
        &state.viewer,
        ReportViewerState::Loading { path } if path == &path_b
    ));

    // Current completion for report B is accepted.
    assert_eq!(
        state.apply_report_loaded(gen_b, path_b.clone(), Ok("# Fresh Report B".to_string())),
        None
    );
    assert_eq!(state.loaded_raw_markdown(), Some("# Fresh Report B"));
}

#[test]
fn normal_reports_parse_in_one_chunked_pass_and_large_reports_slice_and_abort_on_generation_change()
{
    let settings = UserSettings::published_defaults();
    let mut state = ResultsState::from_settings(&settings);

    // 1. Normal report (~96 KB, <= 256 KB): parses completely in a single pass with zero pending ticks.
    let paragraph =
        "This is a realistic Autoscan Report diagnostic paragraph with **bold** and `inline`.\n\n";
    let normal_md = paragraph.repeat(1200);
    assert!(normal_md.len() > NORMAL_CHUNK_TARGET_BYTES);
    assert!(normal_md.len() <= LARGE_REPORT_THRESHOLD_BYTES);

    let (_, gen_normal) = state.select_and_begin_load(PathBuf::from("normal-AUTOSCAN.md"));
    let next_tick = state.apply_report_loaded(
        gen_normal,
        PathBuf::from("normal-AUTOSCAN.md"),
        Ok(normal_md.clone()),
    );
    assert_eq!(next_tick, None);
    assert!(!state.is_rendering_chunks());
    let ReportViewerState::Ready(view) = &state.viewer else {
        panic!("expected Ready viewer after normal report load");
    };
    assert_eq!(view.parsed_offset, normal_md.len());
    assert!(!view.content.items().is_empty());

    // 2. Anomalously large report (> 256 KB): parses incrementally across frame ticks.
    let large_md = paragraph.repeat(4500);
    assert!(large_md.len() > LARGE_REPORT_THRESHOLD_BYTES);

    let (_, gen_large) = state.select_and_begin_load(PathBuf::from("large-AUTOSCAN.md"));
    let mut tick = state.apply_report_loaded(
        gen_large,
        PathBuf::from("large-AUTOSCAN.md"),
        Ok(large_md.clone()),
    );
    assert_eq!(tick, Some(gen_large));
    assert!(state.is_rendering_chunks());

    let mut ticks = 0usize;
    while let Some(expected_gen) = tick {
        ticks += 1;
        tick = state.advance_markdown_chunk(expected_gen);
        assert!(ticks < 64, "chunk rendering should converge rapidly");
    }
    assert!(ticks >= 2, "large report should take multiple frame ticks");
    assert!(!state.is_rendering_chunks());
    let ReportViewerState::Ready(large_view) = &state.viewer else {
        panic!("expected Ready viewer after large report finishes");
    };
    assert_eq!(large_view.parsed_offset, large_md.len());

    // 3. Advancing load_generation mid-render aborts stale chunk ticks immediately.
    let (_, gen_large_2) = state.select_and_begin_load(PathBuf::from("large2-AUTOSCAN.md"));
    assert_eq!(
        state.apply_report_loaded(
            gen_large_2,
            PathBuf::from("large2-AUTOSCAN.md"),
            Ok(large_md),
        ),
        Some(gen_large_2)
    );
    assert!(state.is_rendering_chunks());

    let (_, gen_switch) = state.select_and_begin_load(PathBuf::from("other-AUTOSCAN.md"));
    assert!(gen_switch > gen_large_2);
    assert_eq!(state.advance_markdown_chunk(gen_large_2), None);
    assert!(!state.is_rendering_chunks());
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
    let temp = TempDir::new().expect("temp dir");
    let _ = bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());
    let mut state = ResultsState::from_settings(&settings);

    assert_eq!(state.zoom_percent, DEFAULT_RESULTS_ZOOM_PERCENT);
    assert_eq!(state.list_width_percent, DEFAULT_SPLIT_WIDTH_PERCENT);
    assert_eq!(state.changed_zoom_for_persist(&settings), None);
    assert_eq!(state.changed_list_width_for_persist(&settings), None);

    // Zoom clamping 80..=200 stepping by 10
    for _ in 0..5 {
        state.zoom_out();
    }
    assert_eq!(state.zoom_percent, MIN_RESULTS_ZOOM_PERCENT);
    for _ in 0..20 {
        state.zoom_in();
    }
    assert_eq!(state.zoom_percent, MAX_RESULTS_ZOOM_PERCENT);
    assert_eq!(
        state.changed_zoom_for_persist(&settings),
        Some(MAX_RESULTS_ZOOM_PERCENT)
    );

    state.zoom_reset();
    assert_eq!(state.zoom_percent, DEFAULT_RESULTS_ZOOM_PERCENT);
    assert_eq!(state.changed_zoom_for_persist(&settings), None);

    // Split width clamping 20..=60
    state.set_list_width_percent(5);
    assert_eq!(state.list_width_percent, MIN_SPLIT_WIDTH_PERCENT);
    assert_eq!(
        state.changed_list_width_for_persist(&settings),
        Some(MIN_SPLIT_WIDTH_PERCENT)
    );
    state.set_list_width_percent(95);
    assert_eq!(state.list_width_percent, MAX_SPLIT_WIDTH_PERCENT);

    // Missing / degraded settings must never request UI.iced persistence.
    let missing = UserSettings::published_defaults();
    assert_eq!(state.changed_list_width_for_persist(&missing), None);
}

#[test]
fn handle_report_deleted_selects_adjacent_report_or_empty_state() {
    let temp = TempDir::new().expect("temp dir");
    let dir = temp.path().join("Crash Logs");
    std::fs::create_dir_all(&dir).unwrap();

    let r1 = sample_report(&dir, "crash-2026-01-03-AUTOSCAN.md", 100, 300);
    let r2 = sample_report(&dir, "crash-2026-01-02-AUTOSCAN.md", 100, 200);
    let r3 = sample_report(&dir, "crash-2026-01-01-AUTOSCAN.md", 100, 100);

    let settings = UserSettings::published_defaults();
    let mut state = ResultsState::from_settings(&settings);
    let _ = state.apply_discovered_reports(
        1,
        std::slice::from_ref(&dir),
        vec![r1.clone(), r2.clone(), r3.clone()],
        true,
    );
    assert_eq!(state.selected_path.as_ref(), Some(&r1.path));

    // Delete first -> selects second (same index 0).
    let next = state.handle_report_deleted(&r1.path);
    assert_eq!(next.map(|(p, _)| p), Some(r2.path.clone()));
    assert_eq!(state.selected_path.as_ref(), Some(&r2.path));

    // Select last (r3) and delete it -> selects previous (r2).
    let _ = state.select_and_begin_load(r3.path.clone());
    let next_after_last = state.handle_report_deleted(&r3.path);
    assert_eq!(next_after_last.map(|(p, _)| p), Some(r2.path.clone()));

    // Delete final remaining report -> empty state.
    let next_empty = state.handle_report_deleted(&r2.path);
    assert!(next_empty.is_none());
    assert!(state.selected_path.is_none());
    assert!(matches!(state.viewer, ReportViewerState::Empty));
}

#[test]
fn format_report_timestamp_formats_system_time_fallback_when_filename_lacks_date() {
    let dir = PathBuf::from("Crash Logs");
    // 2026-01-01 00:00:00 UTC = 1_767_225_600 seconds since Unix epoch.
    let no_date_report = sample_report(&dir, "custom-AUTOSCAN.md", 512, 1_767_225_600);
    assert!(no_date_report.timestamp.is_none());
    assert_eq!(
        format_report_timestamp(&no_date_report),
        "2026-01-01 00:00:00 UTC"
    );

    let dated_report = sample_report(&dir, "crash-2026-03-15-08-30-45-AUTOSCAN.md", 512, 0);
    assert_eq!(
        format_report_timestamp(&dated_report),
        "2026-03-15 08:30:45"
    );
}

#[test]
fn overwritten_selected_new_report_stays_unread_while_off_results_until_viewed() {
    let temp = TempDir::new().expect("temp dir");
    let dir = temp.path().join("Crash Logs");
    std::fs::create_dir_all(&dir).unwrap();

    let report_v1 = sample_report(&dir, "crash-2026-01-01-10-00-00-AUTOSCAN.md", 100, 100);
    let settings = UserSettings::published_defaults();
    let mut state = ResultsState::from_settings(&settings);

    // User initially views report_v1 on Results.
    let _ = state.apply_discovered_reports(
        1,
        std::slice::from_ref(&dir),
        vec![report_v1.clone()],
        true,
    );
    assert_eq!(state.selected_path.as_ref(), Some(&report_v1.path));
    assert_eq!(state.unread_count(), 0);

    // User switches away to Scan and re-scans, overwriting the same report file.
    state.record_session_generated_reports(std::slice::from_ref(&report_v1.path));
    assert_eq!(state.unread_count(), 1);

    let report_v2 = sample_report(&dir, "crash-2026-01-01-10-00-00-AUTOSCAN.md", 250, 200);
    let reload = state.apply_discovered_reports(
        2,
        std::slice::from_ref(&dir),
        vec![report_v2.clone()],
        false,
    );
    assert!(reload.is_some(), "signature change should trigger reload");
    assert!(
        state.is_report_new(&report_v2.path),
        "overwritten report must stay NEW while user is off Results"
    );
    assert_eq!(state.unread_count(), 1);

    // Once the user navigates back to Results, mark_selected_read clears its NEW badge.
    assert!(state.mark_selected_read());
    assert!(!state.is_report_new(&report_v2.path));
    assert_eq!(state.unread_count(), 0);
}
