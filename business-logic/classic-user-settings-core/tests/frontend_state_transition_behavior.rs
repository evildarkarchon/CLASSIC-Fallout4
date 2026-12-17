//! Behavioral checks for compile-time-scoped Frontend State Transitions (ADR-0016).

use classic_shared_core::yaml::{Yaml, parse_yaml_content};
use classic_user_settings_core::{
    FrontendStateTransition, GuiWindow, IcedMainWindowTransition, IcedStateTransition, Revision,
    TuiRememberedStateTransition, UserSettings, UserSettingsFrontendTransitionOutcome,
    UserSettingsUpdate, UserSettingsUpdateCommitOutcome,
};
use std::path::Path;

/// Parses the single YAML document at `path` for semantic comparisons.
fn parsed_document(path: &Path) -> Yaml {
    let content = std::fs::read_to_string(path).unwrap();
    let mut documents = parse_yaml_content(path.display().to_string(), &content).unwrap();
    assert_eq!(documents.len(), 1);
    documents.remove(0)
}

/// Writes a full current 1.0 document containing behavioral, GUI, TUI, Iced, alias, and unknown entries.
fn write_rich_settings(path: &Path) {
    std::fs::write(
        path,
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Update Check: true\n",
            "  Custom Scan Folder: D:/LegacyCustom\n",
            "UI:\n",
            "  preferences:\n",
            "    auto_switch_after_scan: false\n",
            "  window_geometry:\n",
            "    main_tab:\n",
            "      maximized: false\n",
            "      width: 640\n",
            "      height: 500\n",
            "  tui:\n",
            "    active_tab: 0\n",
            "    results_panel_width: 30\n",
            "    sort_ascending: false\n",
            "  iced:\n",
            "    papyrus_window:\n",
            "      width: 480\n",
            "      height: 390\n",
            "  community_frontend:\n",
            "    theme: amber\n",
        ),
    )
    .unwrap();
}

#[test]
fn gui_iced_and_tui_transitions_commit_reopen_snapshot_and_preserve_behavioral_fields() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("CLASSIC Settings.yaml");
    write_rich_settings(&path);
    let initial = UserSettings::open(root.path());

    // 1. Qt GUI geometry transition
    let gui_outcome = UserSettings::commit_frontend_state_transition(
        root.path(),
        initial.revision(),
        FrontendStateTransition::GuiWindowGeometry {
            window: GuiWindow::Results,
            maximized: true,
            width: 1280,
            height: 720,
        },
    )
    .unwrap();
    let UserSettingsFrontendTransitionOutcome::Committed {
        settings: after_gui,
        revision: gui_rev,
    } = gui_outcome
    else {
        panic!("valid GUI geometry transition must commit: {gui_outcome:?}");
    };
    assert_eq!(after_gui.revision(), &gui_rev);
    assert_eq!(
        after_gui.revision(),
        UserSettings::open(root.path()).revision()
    );
    let results_geom = after_gui.frontend_state().window_geometry().results_tab();
    assert!(results_geom.maximized());
    assert_eq!((results_geom.width(), results_geom.height()), (1280, 720));

    // 2. Iced transition (using the advanced revision from after_gui)
    let iced_transition = IcedStateTransition {
        main_window: Some(IcedMainWindowTransition {
            maximized: true,
            width: 1440,
            height: 900,
        }),
        results_zoom_percent: Some(125),
        results_list_width_percent: Some(40),
        ..IcedStateTransition::default()
    };
    assert!(iced_transition.has_changes());
    let iced_outcome = UserSettings::commit_frontend_state_transition(
        root.path(),
        after_gui.revision(),
        FrontendStateTransition::Iced(iced_transition),
    )
    .unwrap();
    let UserSettingsFrontendTransitionOutcome::Committed {
        settings: after_iced,
        revision: iced_rev,
    } = iced_outcome
    else {
        panic!("valid Iced transition must commit: {iced_outcome:?}");
    };
    assert_eq!(after_iced.revision(), &iced_rev);
    assert_eq!(
        after_iced.revision(),
        UserSettings::open(root.path()).revision()
    );
    let iced = after_iced.frontend_state().iced();
    assert!(iced.main_window().maximized());
    assert_eq!(
        (iced.main_window().width(), iced.main_window().height()),
        (1440, 900)
    );
    // Untouched papyrus_window survives losslessly.
    assert_eq!(
        (
            iced.papyrus_window().width(),
            iced.papyrus_window().height()
        ),
        (480, 390)
    );
    assert_eq!(iced.results_zoom_percent(), 125);
    assert_eq!(iced.results_list_width_percent(), 40);

    // 3. TUI remembered-state transition (using the advanced revision from after_iced)
    let tui_outcome = UserSettings::commit_frontend_state_transition(
        root.path(),
        after_iced.revision(),
        FrontendStateTransition::Tui(TuiRememberedStateTransition {
            active_tab: 2,
            results_panel_width: 44,
            sort_ascending: true,
        }),
    )
    .unwrap();
    let UserSettingsFrontendTransitionOutcome::Committed {
        settings: after_tui,
        revision: tui_rev,
    } = tui_outcome
    else {
        panic!("valid TUI transition must commit: {tui_outcome:?}");
    };
    assert_eq!(after_tui.revision(), &tui_rev);
    assert_eq!(
        after_tui.revision(),
        UserSettings::open(root.path()).revision()
    );
    assert_eq!(after_tui.frontend_state().tui().active_tab(), 2);
    assert_eq!(after_tui.frontend_state().tui().results_panel_width(), 44);
    assert!(after_tui.frontend_state().tui().sort_ascending());

    // Behavioral settings, sibling frontend namespaces, compatibility aliases, and unknown YAML all survived.
    assert!(after_tui.update_preferences().update_check());
    assert!(
        !after_tui
            .frontend_state()
            .preferences()
            .auto_switch_after_scan()
    );
    assert_eq!(
        after_tui
            .frontend_state()
            .window_geometry()
            .results_tab()
            .width(),
        1280
    );
    assert_eq!(
        after_tui.frontend_state().iced().results_zoom_percent(),
        125
    );
    let raw = parsed_document(&path);
    assert_eq!(
        raw["CLASSIC_Settings"]["Custom Scan Folder"],
        Yaml::String("D:/LegacyCustom".to_string())
    );
    assert_eq!(
        raw["UI"]["community_frontend"]["theme"],
        Yaml::String("amber".to_string())
    );
}

#[test]
fn single_conflict_retry_succeeds_without_losing_concurrent_behavioral_edit() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("CLASSIC Settings.yaml");
    write_rich_settings(&path);
    let stale_snapshot = UserSettings::open(root.path());

    // Advance disk via a concurrent behavioral commit.
    let concurrent = UserSettings::commit_update(
        root.path(),
        stale_snapshot.revision(),
        UserSettingsUpdate::new()
            .with_update_check(false)
            .with_simplify_logs(true),
    )
    .unwrap();
    assert!(matches!(
        concurrent,
        UserSettingsUpdateCommitOutcome::Committed { .. }
    ));

    // Commit a TUI transition using the stale revision; it must replay once and preserve both edits.
    let outcome = UserSettings::commit_frontend_state_transition(
        root.path(),
        stale_snapshot.revision(),
        FrontendStateTransition::Tui(TuiRememberedStateTransition {
            active_tab: 3,
            results_panel_width: 50,
            sort_ascending: true,
        }),
    )
    .unwrap();
    let UserSettingsFrontendTransitionOutcome::Committed { settings, revision } = outcome else {
        panic!("single conflict retry must succeed: {outcome:?}");
    };
    assert_eq!(settings.revision(), &revision);
    assert!(!settings.update_preferences().update_check());
    assert!(settings.crash_log_scan_settings().simplify_logs());
    assert_eq!(settings.frontend_state().tui().active_tab(), 3);
    assert_eq!(settings.frontend_state().tui().results_panel_width(), 50);
    assert!(settings.frontend_state().tui().sort_ascending());
}

#[test]
fn second_concurrent_conflict_during_retry_returns_conflict_without_overwriting() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("CLASSIC Settings.yaml");
    write_rich_settings(&path);
    let initial_rev = UserSettings::open(root.path()).revision().clone();

    // First concurrent edit advances disk to rev_1 so Attempt 1 hits Conflict and triggers Attempt 2.
    std::fs::write(
        &path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: false\n",
    )
    .unwrap();
    let rev_1 = UserSettings::open(root.path()).revision().clone();

    // Hold the commit lock so Attempt 2 opens rev_1, previews against rev_1, and blocks on the lock.
    let lock_path = root.path().join("CLASSIC Settings.yaml.commit.lock");
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    lock_file.lock().unwrap();

    let root_path = root.path().to_path_buf();
    let expected = initial_rev.clone();
    let started = std::sync::Arc::new(std::sync::Barrier::new(2));
    let worker_started = std::sync::Arc::clone(&started);
    let worker = std::thread::spawn(move || {
        worker_started.wait();
        UserSettings::commit_frontend_state_transition(
            &root_path,
            &expected,
            FrontendStateTransition::GuiWindowGeometry {
                window: GuiWindow::Main,
                maximized: true,
                width: 1200,
                height: 800,
            },
        )
        .unwrap()
    });

    // Wait for the worker thread to start, then give Attempt 1 (Conflict) + Attempt 2 (open rev_1,
    // block on held commit lock) a brief window before advancing disk a second time.
    started.wait();
    std::thread::sleep(std::time::Duration::from_millis(100));
    std::fs::write(
        &path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: false\n  FCX Mode: true\n",
    )
    .unwrap();
    let rev_2 = UserSettings::open(root.path()).revision().clone();
    drop(lock_file);

    let outcome = worker.join().unwrap();
    assert_eq!(
        outcome,
        UserSettingsFrontendTransitionOutcome::Conflict {
            expected_revision: rev_1,
            actual_revision: rev_2.clone(),
        }
    );
    let final_settings = UserSettings::open(root.path());
    assert_eq!(final_settings.revision(), &rev_2);
    assert!(final_settings.crash_log_scan_settings().fcx_mode());
    assert!(
        !final_settings
            .frontend_state()
            .window_geometry()
            .main_tab()
            .maximized()
    );
}

#[test]
fn missing_document_is_never_auto_bootstrapped_by_any_frontend_state_transition() {
    let transitions = [
        FrontendStateTransition::GuiWindowGeometry {
            window: GuiWindow::Main,
            maximized: true,
            width: 1024,
            height: 768,
        },
        FrontendStateTransition::Iced(IcedStateTransition {
            papyrus_window: Some((500, 400)),
            ..IcedStateTransition::default()
        }),
        FrontendStateTransition::Tui(TuiRememberedStateTransition {
            active_tab: 1,
            results_panel_width: 35,
            sort_ascending: true,
        }),
    ];

    for transition in transitions {
        let root = tempfile::tempdir().unwrap();
        let outcome = UserSettings::commit_frontend_state_transition(
            root.path(),
            &Revision::Missing,
            transition,
        )
        .unwrap();
        let UserSettingsFrontendTransitionOutcome::Rejected { diagnostics } = outcome else {
            panic!("missing document must be rejected without bootstrapping: {outcome:?}");
        };
        assert_eq!(diagnostics[0].code(), "update_base_requires_bootstrap");
        assert!(!root.path().join("CLASSIC Settings.yaml").exists());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }
}

#[test]
fn empty_iced_transition_rejects_before_disk_io_and_invalid_values_reject_all_or_nothing() {
    let empty = IcedStateTransition::default();
    assert!(!empty.has_changes());

    // Even on an unreadable root (where disk I/O would return Err(commit_source_unavailable)),
    // an empty IcedStateTransition must reject before touching disk.
    let unreadable_root = tempfile::tempdir().unwrap();
    std::fs::create_dir(unreadable_root.path().join("CLASSIC Settings.yaml")).unwrap();
    let empty_outcome = UserSettings::commit_frontend_state_transition(
        unreadable_root.path(),
        &Revision::Missing,
        FrontendStateTransition::Iced(empty),
    )
    .unwrap();
    let UserSettingsFrontendTransitionOutcome::Rejected { diagnostics } = empty_outcome else {
        panic!("empty IcedStateTransition must reject before disk I/O: {empty_outcome:?}");
    };
    assert_eq!(
        diagnostics[0].code(),
        "iced_transition_requires_iced_fields"
    );

    // Non-empty transition on unreadable root returns Err(commit_source_unavailable).
    let unavailable_err = UserSettings::commit_frontend_state_transition(
        unreadable_root.path(),
        &Revision::Missing,
        FrontendStateTransition::Tui(TuiRememberedStateTransition {
            active_tab: 0,
            results_panel_width: 30,
            sort_ascending: false,
        }),
    )
    .expect_err("non-empty transition on unreadable root must return commit_source_unavailable");
    assert_eq!(unavailable_err.code(), "commit_source_unavailable");

    // Invalid GUI, TUI, and Iced transition ranges reject in one pass without writing or creating a lock file.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("CLASSIC Settings.yaml");
    write_rich_settings(&path);
    let before = std::fs::read(&path).unwrap();
    let opened = UserSettings::open(root.path());

    let bad_gui = UserSettings::commit_frontend_state_transition(
        root.path(),
        opened.revision(),
        FrontendStateTransition::GuiWindowGeometry {
            window: GuiWindow::Main,
            maximized: false,
            width: 0,
            height: -1,
        },
    )
    .unwrap();
    let UserSettingsFrontendTransitionOutcome::Rejected { diagnostics } = bad_gui else {
        panic!("non-positive GUI dimensions must reject: {bad_gui:?}");
    };
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| (d.field_path(), d.code()))
            .collect::<Vec<_>>(),
        vec![
            (
                Some("/UI/window_geometry/main_tab/width"),
                "invalid_range_gui_geometry_width",
            ),
            (
                Some("/UI/window_geometry/main_tab/height"),
                "invalid_range_gui_geometry_height",
            ),
        ]
    );

    let bad_tui = UserSettings::commit_frontend_state_transition(
        root.path(),
        opened.revision(),
        FrontendStateTransition::Tui(TuiRememberedStateTransition {
            active_tab: 4,
            results_panel_width: i64::from(u16::MAX) + 1,
            sort_ascending: true,
        }),
    )
    .unwrap();
    let UserSettingsFrontendTransitionOutcome::Rejected { diagnostics } = bad_tui else {
        panic!("out-of-range TUI transition must reject: {bad_tui:?}");
    };
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| (d.field_path(), d.code()))
            .collect::<Vec<_>>(),
        vec![
            (Some("/UI/tui/active_tab"), "invalid_range_tui_active_tab"),
            (
                Some("/UI/tui/results_panel_width"),
                "invalid_range_tui_results_panel_width",
            ),
        ]
    );

    let bad_iced = UserSettings::commit_frontend_state_transition(
        root.path(),
        opened.revision(),
        FrontendStateTransition::Iced(IcedStateTransition {
            main_window: Some(IcedMainWindowTransition {
                maximized: false,
                width: 0,
                height: 0,
            }),
            papyrus_window: Some((0, 0)),
            results_zoom_percent: Some(79),
            results_list_width_percent: Some(61),
        }),
    )
    .unwrap();
    let UserSettingsFrontendTransitionOutcome::Rejected { diagnostics } = bad_iced else {
        panic!("out-of-range Iced transition must reject: {bad_iced:?}");
    };
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| (d.field_path(), d.code()))
            .collect::<Vec<_>>(),
        vec![
            (
                Some("/UI/iced/main_window/width"),
                "invalid_range_iced_main_window_width",
            ),
            (
                Some("/UI/iced/main_window/height"),
                "invalid_range_iced_main_window_height",
            ),
            (
                Some("/UI/iced/papyrus_window/width"),
                "invalid_range_iced_papyrus_window_width",
            ),
            (
                Some("/UI/iced/papyrus_window/height"),
                "invalid_range_iced_papyrus_window_height",
            ),
            (
                Some("/UI/iced/results_zoom_percent"),
                "invalid_range_iced_results_zoom_percent",
            ),
            (
                Some("/UI/iced/results_list_width_percent"),
                "invalid_range_iced_results_list_width_percent",
            ),
        ]
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
}
