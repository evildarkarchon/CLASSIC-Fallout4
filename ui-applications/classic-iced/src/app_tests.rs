use tempfile::TempDir;

use super::*;

fn app_with_bootstrapped_settings() -> (TempDir, App) {
    let temp = TempDir::new().expect("temp dir should be created");
    let _ = classic_user_settings_core::bootstrap_if_missing(temp.path());
    let settings = UserSettings::open(temp.path());
    let app = App::new_for_testing(temp.path().to_path_buf(), settings);
    (temp, app)
}

#[test]
fn rail_navigation_and_shortcut_respect_modal_and_yaml_lock() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    assert_eq!(app.shell.active_workspace, Workspace::Scan);

    // Normal navigation
    let effects = app.reduce(Message::NavigateTo(Workspace::Results));
    assert!(effects.is_empty());
    assert_eq!(app.shell.active_workspace, Workspace::Results);

    // Global Ctrl+, opens Settings when idle and no modal is open
    app.reduce(Message::ShortcutOpenSettings);
    assert_eq!(app.shell.active_workspace, Workspace::Settings);

    // Opening a modal suppresses global workspace shortcuts
    app.reduce(Message::NavigateTo(Workspace::Scan));
    app.reduce(Message::OpenAbout);
    assert!(matches!(app.active_modal, Some(ActiveModal::About)));

    app.reduce(Message::ShortcutOpenSettings);
    assert_eq!(
        app.shell.active_workspace,
        Workspace::Scan,
        "global Ctrl+, shortcut must be suppressed while any modal is open"
    );

    // Escape dismisses the Informational About modal
    app.reduce(Message::ModalEscapePressed);
    assert!(app.active_modal.is_none());

    // YAML update lock blocks navigation and close
    app.shell.yaml_update_in_flight = true;
    app.reduce(Message::NavigateTo(Workspace::Backups));
    assert_eq!(app.shell.active_workspace, Workspace::Scan);
    let id = app.main_window_id().unwrap();
    let close_effects = app.reduce(Message::WindowCloseRequested(id));
    assert!(close_effects.is_empty());
    assert!(!app.shell.shutting_down);
}

#[test]
fn decision_modal_ignores_backdrop_click_and_maps_escape_to_safe_cancel() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    app.shell.is_scanning = true;
    let id = app.main_window_id().unwrap();

    // Close request while scanning opens a Decision modal instead of exiting.
    let effects = app.reduce(Message::WindowCloseRequested(id));
    assert!(effects.is_empty());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision { .. })
    ));
    assert!(!app.shell.shutting_down);

    // Backdrop click must NOT dismiss a Decision modal.
    app.reduce(Message::ModalBackdropClicked);
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Decision { .. })
    ));

    // Escape maps strictly to the safe cancel action (Keep Running, not Exit).
    let esc_effects = app.reduce(Message::ModalEscapePressed);
    assert!(esc_effects.is_empty());
    assert!(app.active_modal.is_none());
    assert!(!app.shell.shutting_down);
    assert!(app.shell.is_scanning);
}

#[test]
fn close_emits_persist_effect_only_when_geometry_changed_and_eligible() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let id = app.main_window_id().unwrap();

    // Unchanged geometry -> skips PersistIcedMainWindow and emits Exit directly.
    let req_effects = app.reduce(Message::WindowCloseRequested(id));
    assert_eq!(req_effects, vec![Effect::CollectCloseGeometry(id)]);

    let unchanged_geom = app.shell.persisted_main_window;
    let effects = app.reduce(Message::CloseGeometryCollected {
        maximized: unchanged_geom.maximized,
        width: unchanged_geom.width,
        height: unchanged_geom.height,
    });
    assert_eq!(effects, vec![Effect::Exit]);

    // Reset shutdown flag and simulate resized geometry -> emits PersistIcedMainWindow, then Exit.
    app.shell.shutting_down = false;
    let effects = app.reduce(Message::CloseGeometryCollected {
        maximized: false,
        width: 1360,
        height: 840,
    });
    assert_eq!(
        effects,
        vec![Effect::PersistIcedMainWindow {
            classic_root: app.classic_root.clone(),
            revision: app.settings.revision().clone(),
            maximized: false,
            width: 1360,
            height: 840,
        }]
    );

    let after_persist = app.reduce(Message::IcedStatePersisted(Ok(())));
    assert_eq!(after_persist, vec![Effect::Exit]);
}

#[test]
fn close_skips_persist_when_user_settings_are_degraded_or_missing() {
    let temp = TempDir::new().expect("temp dir");
    std::fs::write(temp.path().join("CLASSIC Settings.yaml"), "broken: [yaml").unwrap();
    let degraded = UserSettings::open(temp.path());
    let mut app = App::new_for_testing(temp.path().to_path_buf(), degraded);

    let effects = app.reduce(Message::CloseGeometryCollected {
        maximized: true,
        width: 1400,
        height: 900,
    });
    assert_eq!(
        effects,
        vec![Effect::Exit],
        "BlockedUntrusted UserSettings must skip UI.iced persistence on close"
    );
}

#[test]
fn help_modal_emits_load_effect_and_caches_loaded_text() {
    let (_temp, mut app) = app_with_bootstrapped_settings();

    let effects = app.reduce(Message::OpenHelp);
    assert_eq!(
        effects,
        vec![Effect::LoadHelpText {
            bundled_dir: app.classic_root.join("CLASSIC Data").join("databases"),
        }]
    );
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Help {
            content: HelpModalContent::Loading
        })
    ));

    app.reduce(Message::HelpLoaded(Ok("Help body text".to_string())));
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::Help {
            content: HelpModalContent::Loaded("Help body text".to_string())
        })
    );

    // Dismissing and re-opening serves cached help without re-emitting LoadHelpText.
    app.reduce(Message::DismissModal);
    let second_effects = app.reduce(Message::OpenHelp);
    assert!(second_effects.is_empty());
    assert_eq!(
        app.active_modal,
        Some(ActiveModal::Help {
            content: HelpModalContent::Loaded("Help body text".to_string())
        })
    );
}

#[test]
fn focus_main_window_message_emits_focus_effect() {
    let (_temp, mut app) = app_with_bootstrapped_settings();
    let id = app.main_window_id().unwrap();

    let effects = app.reduce(Message::FocusMainWindow);
    assert_eq!(effects, vec![Effect::FocusMainWindow(id)]);
}

#[test]
fn clipboard_feedback_reports_copied_only_on_ok_and_auto_clears() {
    let (_temp, mut app) = app_with_bootstrapped_settings();

    let effects = app.reduce(Message::CopyToClipboard {
        label: "Path".to_string(),
        text: r"C:\Games\CLASSIC Settings.yaml".to_string(),
    });
    assert_eq!(
        effects,
        vec![Effect::WriteClipboard {
            label: "Path".to_string(),
            text: r"C:\Games\CLASSIC Settings.yaml".to_string(),
            generation: 1,
        }]
    );

    let clear_effects = app.reduce(Message::ClipboardWritten {
        label: "Path".to_string(),
        generation: 1,
        result: Ok(()),
    });
    assert_eq!(
        clear_effects,
        vec![Effect::ScheduleClipboardClear { generation: 1 }]
    );
    assert_eq!(
        app.shell
            .clipboard_feedback
            .as_ref()
            .map(|f| f.message.as_str()),
        Some("Path copied!")
    );

    app.reduce(Message::ClearClipboardFeedback(1));
    assert!(app.shell.clipboard_feedback.is_none());
}
