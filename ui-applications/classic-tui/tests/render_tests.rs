use classic_scanlog_core::{PapyrusPollEvent, PapyrusStats};
use classic_tui::app::{App, AsyncMessage, TabIndex};
use classic_tui::tabs::main_tab::MainFocus;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

#[test]
fn main_tab_default_render_populates_click_areas() {
    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut app = App::new_for_testing();
    app.active_tab = TabIndex::MainOptions;

    terminal
        .draw(|frame| app.render(frame))
        .expect("draw frame");

    assert!(app.click_areas.main.scan_crash.width > 0);
    assert!(app.click_areas.main.scan_game.width > 0);
    assert!(app.click_areas.main.staging_input.width > 0);
    assert!(app.click_areas.main.custom_input.width > 0);
}

#[test]
fn main_tab_scan_in_progress_renders_cancel_label() {
    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut app = App::new_for_testing();
    app.active_tab = TabIndex::MainOptions;
    app.main_focus = MainFocus::ScanCrash;
    app.scan_in_progress = true;

    terminal
        .draw(|frame| app.render(frame))
        .expect("draw frame");

    let text = buffer_to_text(terminal.backend().buffer());
    assert!(text.contains("CANCEL"));
    assert!(text.contains("SCANNING..."));
}

#[test]
fn backup_tab_renders_table_and_open_button() {
    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut app = App::new_for_testing();
    app.active_tab = TabIndex::FileBackup;

    terminal
        .draw(|frame| app.render(frame))
        .expect("draw frame");

    let text = buffer_to_text(terminal.backend().buffer());
    assert!(text.contains("BACKUP / RESTORE / REMOVE"));
    assert!(text.contains("OPEN CLASSIC BACKUPS"));
}

#[test]
fn articles_tab_renders_grid_and_hint() {
    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut app = App::new_for_testing();
    app.active_tab = TabIndex::Articles;

    terminal
        .draw(|frame| app.render(frame))
        .expect("draw frame");

    let text = buffer_to_text(terminal.backend().buffer());
    assert!(text.contains("USEFUL RESOURCES & LINKS"));
    assert!(text.contains("BUFFOUT 4"));
    assert!(text.contains("Press Enter or click to open in browser"));
    assert!(app.click_areas.articles.cells[0].width > 0);
    assert!(app.click_areas.articles.cells[8].width > 0);
}

#[test]
fn results_tab_empty_state_renders_scan_button() {
    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut app = App::new_for_testing();
    app.active_tab = TabIndex::Results;

    terminal
        .draw(|frame| app.render(frame))
        .expect("draw frame");

    let text = buffer_to_text(terminal.backend().buffer());
    assert!(text.contains("No scan results"));
    assert!(text.contains("Run a scan to see results here"));
    assert!(text.contains("Scan Crash Logs"));
    assert!(app.click_areas.results.empty_scan_button.width > 0);
}

#[test]
fn papyrus_monitor_overlay_renders_unconfigured_notice_without_zero_counters() {
    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut app = App::new_for_testing();
    app.toggle_papyrus();

    terminal
        .draw(|frame| app.render(frame))
        .expect("draw frame");

    let text = buffer_to_text(terminal.backend().buffer());
    assert!(text.contains("Papyrus Monitor"));
    assert!(text.contains("Documents Folder"));
    assert!(text.contains("Papyrus Log Path"));
    assert!(text.contains("User Settings"));
    assert!(!text.contains("Dumps:"));
    assert!(!text.contains("Stacks:"));
    assert!(!text.contains("Lines Processed:"));
    assert!(!text.contains("Dumps/Stacks:"));
}

#[test]
fn papyrus_monitor_overlay_renders_live_status_path_and_six_metrics() {
    let root = tempfile::tempdir().expect("temp dir");
    let log_path = root
        .path()
        .join("MyDocs")
        .join("Logs")
        .join("Script")
        .join("Papyrus.0.log");
    let settings_yaml = format!(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Documents Folder Path: '{}'\n",
        root.path().join("MyDocs").display()
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    let backend = TestBackend::new(110, 32);
    let mut terminal = Terminal::new(backend).expect("terminal");
    let mut app = App::new_with_settings_root(root.path(), None);
    app.open_papyrus_monitor();
    let session_id = app
        .papyrus_monitor_session_id()
        .expect("configured session should have an ID");

    // 1. Waiting state with resolved path
    terminal
        .draw(|frame| app.render(frame))
        .expect("draw waiting frame");
    let waiting_text = buffer_to_text(terminal.backend().buffer());
    assert!(waiting_text.contains("Papyrus Monitor"));
    assert!(waiting_text.contains("Waiting"));
    assert!(waiting_text.contains("Papyrus.0.log"));
    assert!(waiting_text.contains("Dumps:"));
    assert!(waiting_text.contains("Stacks:"));
    assert!(waiting_text.contains("Warnings:"));
    assert!(waiting_text.contains("Errors:"));
    assert!(waiting_text.contains("Lines Processed:"));
    assert!(waiting_text.contains("Dumps/Stacks:"));

    // 2. Monitoring state with live KPI values
    app.handle_async_message(AsyncMessage::PapyrusPollEvent {
        session_id,
        event: PapyrusPollEvent::Updated {
            stats: PapyrusStats {
                dumps: 3,
                stacks: 4,
                warnings: 7,
                errors: 2,
                last_modified: None,
                lines_processed: 42,
            },
        },
    });
    terminal
        .draw(|frame| app.render(frame))
        .expect("draw monitoring frame");
    let monitoring_text = buffer_to_text(terminal.backend().buffer());
    assert!(monitoring_text.contains("Monitoring"));
    assert!(monitoring_text.contains(&log_path.display().to_string()));
    assert!(monitoring_text.contains("Dumps:") && monitoring_text.contains("3"));
    assert!(monitoring_text.contains("Stacks:") && monitoring_text.contains("4"));
    assert!(monitoring_text.contains("Warnings:") && monitoring_text.contains("7"));
    assert!(monitoring_text.contains("Errors:") && monitoring_text.contains("2"));
    assert!(monitoring_text.contains("Lines Processed:") && monitoring_text.contains("42"));
    assert!(monitoring_text.contains("Dumps/Stacks:") && monitoring_text.contains("0.75"));

    // 3. Rotated state with reset counters
    app.handle_async_message(AsyncMessage::PapyrusPollEvent {
        session_id,
        event: PapyrusPollEvent::Rotated {
            stats: PapyrusStats {
                dumps: 0,
                stacks: 1,
                warnings: 0,
                errors: 0,
                last_modified: None,
                lines_processed: 1,
            },
        },
    });
    terminal
        .draw(|frame| app.render(frame))
        .expect("draw rotated frame");
    let rotated_text = buffer_to_text(terminal.backend().buffer());
    assert!(rotated_text.contains("Rotated"));
    assert!(!rotated_text.contains("42"));
    assert!(rotated_text.contains("0.00"));

    // 4. Non-fatal Error state showing error text
    app.handle_async_message(AsyncMessage::PapyrusPollEvent {
        session_id,
        event: PapyrusPollEvent::ReadError("disk read failed".to_string()),
    });
    terminal
        .draw(|frame| app.render(frame))
        .expect("draw error frame");
    let error_text = buffer_to_text(terminal.backend().buffer());
    assert!(error_text.contains("Error"));
    assert!(error_text.contains("disk read failed"));

    // 5. Return to Waiting resets counters back to zero
    app.handle_async_message(AsyncMessage::PapyrusPollEvent {
        session_id,
        event: PapyrusPollEvent::Waiting,
    });
    terminal
        .draw(|frame| app.render(frame))
        .expect("draw return-to-waiting frame");
    let waiting_again = buffer_to_text(terminal.backend().buffer());
    assert!(waiting_again.contains("Waiting"));
    assert!(!waiting_again.contains("disk read failed"));

    app.close_overlay();
}

fn buffer_to_text(buffer: &Buffer) -> String {
    let mut text = String::new();
    let area = buffer.area;
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            text.push_str(buffer[(x, y)].symbol());
        }
        text.push('\n');
    }
    text
}
