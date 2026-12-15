//! Headless `iced_test::Simulator` UI tests for the Variant A Command Workbench shell,
//! navigation rail, `Help`/`About`/`Degraded User Settings` modals, modal focus/scroll/Escape
//! trapping, close-time `UI.iced` persistence, and CLI `--version`/`--help` probes.

mod common;

use std::process::Command;

use classic_iced::app::{App, Effect};
use classic_iced::message::Message;
use classic_iced::shell::modals::{ActiveModal, HelpModalContent};
use classic_iced::shell::state::{MainWindowGeometry, Workspace};
use classic_iced::shell::workflow::IcedStateTransition;
use classic_iced::startup::CLASSIC_APP_VERSION;
use classic_iced::workspaces::scan::ActiveScanKind;
use classic_user_settings_core::{UserSettings, bootstrap_if_missing};
use iced::{Event, Point, mouse};
use tempfile::TempDir;

use common::{build_simulator, interact_and_reduce};

fn new_bootstrapped_app() -> (TempDir, App) {
    let temp = TempDir::new().expect("temp dir should be created");
    let _ = bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());
    let app = App::new_for_testing(temp.path().to_path_buf(), settings);
    (temp, app)
}

#[test]
fn rail_navigation_switches_between_all_five_workspaces() {
    let (_temp, mut app) = new_bootstrapped_app();
    assert_eq!(app.shell.active_workspace, Workspace::Scan);

    for (label, expected_workspace, expected_heading) in [
        ("Results", Workspace::Results, "Results Viewer"),
        ("Backups", Workspace::Backups, "Backups Manager"),
        ("Articles", Workspace::Articles, "Curated Articles"),
        ("Settings", Workspace::Settings, "User Settings"),
        ("Scan", Workspace::Scan, "Scan Workbench"),
    ] {
        let effects = interact_and_reduce(&mut app, |sim| {
            sim.click(label)
                .unwrap_or_else(|err| panic!("clicking rail item `{label}` failed: {err}"));
        });
        assert!(effects.is_empty());
        assert_eq!(app.shell.active_workspace, expected_workspace);

        let mut verify = build_simulator(&app);
        assert!(
            verify.find(expected_heading).is_ok(),
            "expected workspace heading `{expected_heading}` after navigating to `{label}`"
        );
    }
}

#[test]
fn help_and_about_modals_open_render_and_dismiss_via_escape_and_backdrop() {
    let (_temp, mut app) = new_bootstrapped_app();

    // Open Help via left navigation rail
    let effects = interact_and_reduce(&mut app, |sim| {
        sim.click("Help").expect("Help button must be clickable");
    });
    assert_eq!(
        effects,
        vec![Effect::LoadHelpText {
            bundled_dir: app.classic_root.join("CLASSIC Data").join("databases"),
        }]
    );

    // Feed loaded help text and verify modal renders it while trapping background widgets
    app.reduce(Message::HelpLoaded(Ok(
        "PRESS THE *SCAN CRASH LOGS* BUTTON".to_string(),
    )));
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("CLASSIC Help").is_ok());
        assert!(sim.find("PRESS THE *SCAN CRASH LOGS* BUTTON").is_ok());
        // Focus/selector trap: background rail items must not be reachable while modal is open.
        assert!(
            sim.find("Backups").is_err(),
            "background rail items must be trapped behind the Help modal"
        );

        // Backdrop click dismisses Informational Help modal
        sim.point_at(Point::new(12.0, 12.0));
        let statuses = sim.simulate([
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
        assert_eq!(statuses[0], iced::event::Status::Captured);
    });
    assert!(app.active_modal.is_none());

    // Open About via left navigation rail and verify version, credits, GitHub, and Inter OFL notice
    interact_and_reduce(&mut app, |sim| {
        sim.click("About").expect("About button must be clickable");
    });
    assert!(matches!(app.active_modal, Some(ActiveModal::About)));
    {
        let mut sim = build_simulator(&app);
        assert!(sim.find("About CLASSIC").is_ok());
        assert!(sim.find(format!("Version {CLASSIC_APP_VERSION}")).is_ok());
        assert!(sim.find("Developed by evildarkarchon").is_ok());
        assert!(
            sim.find("https://github.com/evildarkarchon/CLASSIC-Fallout4")
                .is_ok()
        );
        assert!(sim.find("SIL Open Font License 1.1").is_ok());
    }
    // Global shortcut suppressed while modal is open
    app.reduce(Message::ShortcutOpenSettings);
    assert_eq!(app.shell.active_workspace, Workspace::Scan);

    // Escape dismisses About modal
    app.reduce(Message::ModalEscapePressed);
    assert!(app.active_modal.is_none());
}

#[test]
fn degraded_user_settings_banner_opens_diagnostics_modal_and_emits_copy_effect() {
    let temp = TempDir::new().expect("temp dir should be created");
    std::fs::write(temp.path().join("CLASSIC Settings.yaml"), "invalid: [yaml")
        .expect("write malformed settings");
    let settings = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), settings);

    // Banner and Details button must be present
    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("DEGRADED").is_ok());
        sim.click("Details")
            .expect("Details button on degraded banner must be clickable");
    });
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::DegradedSettingsDiagnostics)
    ));

    // Diagnostics modal must show classification Display Label, Open Folder, Copy Path, Copy Diagnostics
    let effects = interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Degraded User Settings Diagnostics").is_ok());
        assert!(sim.find("Malformed document").is_ok());
        assert!(sim.find("Open Folder").is_ok());
        assert!(sim.find("Copy Path").is_ok());
        sim.click("Copy Diagnostics")
            .expect("Copy Diagnostics must be clickable");
    });

    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            Effect::WriteClipboard { label, text, .. }
                if label == "Diagnostics" && text.contains("Malformed document")
        )),
        "clicking Copy Diagnostics should emit WriteClipboard with classification label, got: {effects:?}"
    );
}

#[test]
fn decision_modal_traps_backdrop_and_wheel_scroll_and_escape_cancels_safely() {
    let (_temp, mut app) = new_bootstrapped_app();
    app.scan.state.active_scan = ActiveScanKind::CrashLogRunning { cancelling: false };
    let id = app.main_window_id().unwrap();

    // Closing while scanning opens a Decision modal
    let effects = app.reduce(Message::WindowCloseRequested(id));
    assert!(effects.is_empty());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision { .. })
    ));

    interact_and_reduce(&mut app, |sim| {
        assert!(sim.find("Cancel Scan & Exit").is_ok());
        assert!(sim.find("Keep Running").is_ok());
        // Background shell controls are trapped behind the modal
        assert!(sim.find("Results").is_err());

        // Wheel scroll over backdrop is captured
        sim.point_at(Point::new(15.0, 15.0));
        let scroll_status = sim.simulate([Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: -5.0 },
        })]);
        assert_eq!(scroll_status, vec![iced::event::Status::Captured]);

        // Backdrop click must NOT dismiss Decision modal
        let click_status = sim.simulate([
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
        assert_eq!(click_status[0], iced::event::Status::Captured);
    });
    assert!(
        matches!(app.active_modal, Some(ActiveModal::Decision { .. })),
        "Decision modal must remain open after backdrop click"
    );

    // Escape maps strictly to safe Cancel (Keep Running)
    let esc_effects = app.reduce(Message::ModalEscapePressed);
    assert!(esc_effects.is_empty());
    assert!(app.active_modal.is_none());
    assert!(!app.shell.shutting_down);
    assert!(app.is_scan_or_recovery_active());
}

#[test]
fn close_time_ui_iced_effect_emission_and_noop_skip() {
    let (_temp, mut app) = new_bootstrapped_app();
    let id = app.main_window_id().unwrap();

    // Case 1: Unchanged geometry skips persistence and exits directly
    assert_eq!(
        app.reduce(Message::WindowCloseRequested(id)),
        vec![Effect::CollectCloseGeometry(id)]
    );
    let initial = app.shell.persisted_main_window;
    assert_eq!(
        app.reduce(Message::CloseGeometryCollected {
            maximized: initial.maximized,
            width: initial.width,
            height: initial.height,
        }),
        vec![Effect::Exit]
    );

    // Case 2: Changed geometry emits PersistIcedState then Exit
    app.shell.shutting_down = false;
    assert_eq!(
        app.reduce(Message::CloseGeometryCollected {
            maximized: true,
            width: 1440,
            height: 900,
        }),
        vec![Effect::PersistIcedState {
            classic_root: app.classic_root.clone(),
            revision: app.settings.revision().clone(),
            transition: IcedStateTransition {
                main_window: Some(MainWindowGeometry {
                    maximized: true,
                    width: initial.width,
                    height: initial.height,
                }),
                papyrus_window: None,
                results_zoom_percent: None,
                results_list_width_percent: None,
            },
        }]
    );
    assert_eq!(
        app.reduce(Message::IcedStatePersisted(Ok(()))),
        vec![Effect::Exit]
    );
}

#[test]
fn cli_version_and_help_probes_exit_cleanly_without_gui_or_lock() {
    let bin = env!("CARGO_BIN_EXE_classic-iced");

    let version_out = Command::new(bin)
        .arg("--version")
        .output()
        .expect("classic-iced --version should execute");
    assert!(version_out.status.success());
    let stdout = String::from_utf8_lossy(&version_out.stdout);
    assert!(
        stdout.contains(CLASSIC_APP_VERSION),
        "expected version output to contain {CLASSIC_APP_VERSION}, got: {stdout}"
    );

    let help_out = Command::new(bin)
        .arg("--help")
        .output()
        .expect("classic-iced --help should execute");
    assert!(help_out.status.success());
    let help_stdout = String::from_utf8_lossy(&help_out.stdout);
    assert!(help_stdout.contains("--version"));
    assert!(help_stdout.contains("--help"));
}

#[test]
fn help_modal_error_state_renders_diagnostic() {
    let (_temp, mut app) = new_bootstrapped_app();
    app.active_modal = Some(ActiveModal::Help {
        content: HelpModalContent::Error("missing CLASSIC Main.yaml".to_string()),
    });
    let mut sim = build_simulator(&app);
    assert!(
        sim.find("Unable to load help text: missing CLASSIC Main.yaml")
            .is_ok()
    );
}
