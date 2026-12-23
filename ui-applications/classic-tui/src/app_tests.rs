use super::{
    App, AsyncMessage, LastScanRun, Overlay, PapyrusMonitorStatus, TabIndex, open_url_default,
};
use crate::widgets::path_input::PathValidationState;
use classic_scan_presentation::DisplaySeverity;
use classic_scangame_core::{GameSetupDisplaySeverity, GameSetupScanDisplayContent};
use classic_scanlog_core::scan_run::contract::{
    Cancellation, Event as ScanRunEvent, LocalIgnoreRecoveryDecision, LogDisposition, LogEvent,
    ResumeError, RunResult, SettledRunResult,
};
use classic_scanlog_core::{
    CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource, CrashLogScanRunStatus,
    PapyrusPollEvent, PapyrusStats, ScanProgressPhase,
};
use classic_shared_core::get_runtime;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Opens a filesystem-backed TUI against one canonical User Settings document.
fn app_with_settings_yaml(yaml: &str) -> (tempfile::TempDir, App) {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), yaml).unwrap();
    let app = App::new_with_settings_root(root.path(), None);
    (root, app)
}

#[test]
fn custom_validation_marks_crash_logs_path_invalid() {
    let mut app = App::new_for_testing();
    let crash_logs = std::env::current_dir()
        .expect("current directory")
        .join("Crash Logs");
    app.custom_scan_input
        .set_value(crash_logs.to_string_lossy().to_string());

    assert_eq!(app.custom_validation_state(), PathValidationState::Invalid);
}

#[test]
fn startup_projects_paths_and_presentation_from_one_canonical_snapshot() {
    let (_root, app) = app_with_settings_yaml(
        r#"schema_version: "1.0"
CLASSIC_Settings:
  MODS Folder Path: 'D:/Mods'
  SCAN Custom Path: 'D:/Crash Logs'
UI:
  tui:
    active_tab: 2
    results_panel_width: 42
    sort_ascending: true
"#,
    );

    assert_eq!(app.staging_mods_input.value, "D:/Mods");
    assert_eq!(app.custom_scan_input.value, "D:/Crash Logs");
    assert_eq!(app.active_tab, TabIndex::Articles);
    assert_eq!(app.results.list_panel_width, 42);
    assert!(app.results.sort_ascending);
}

#[test]
fn explicit_path_save_preserves_unknown_settings_entries() {
    let (root, mut app) = app_with_settings_yaml(
        r#"schema_version: "1.0"
CLASSIC_Settings:
  MODS Folder Path: null
  SCAN Custom Path: null
ThirdPartyPlugin:
  retained: true
"#,
    );
    let mods = root.path().join("mods");
    std::fs::create_dir_all(&mods).unwrap();
    app.staging_mods_input
        .set_value(mods.to_string_lossy().to_string());

    app.save_paths_from_inputs().unwrap();

    let reopened = classic_user_settings_core::UserSettings::open(root.path());
    assert_eq!(
        reopened.game_setup_settings().mods_root(),
        Some(mods.to_string_lossy().as_ref())
    );
    let persisted = std::fs::read_to_string(root.path().join("CLASSIC Settings.yaml")).unwrap();
    assert!(persisted.contains("ThirdPartyPlugin"));
    assert!(persisted.contains("retained: true"));
}

#[test]
fn flat_settings_migrate_silently_and_invalid_values_use_existing_status_conventions() {
    let (flat_root, flat) = app_with_settings_yaml("fcx_mode: true\n");
    assert_eq!(
        flat.settings.commit_eligibility(),
        classic_user_settings_core::CommitEligibility::Eligible,
        "startup must apply the required migration"
    );
    assert!(flat.settings.crash_log_scan_settings().fcx_mode());
    // Silent: the status line is reserved for scan progress, and nothing prompts for the migration.
    assert_eq!(flat.scan_status, "Ready");
    assert!(!flat.settings_overlay_text().contains("igration"));
    assert!(
        flat_root
            .path()
            .join("CLASSIC Backup/User Settings/Migrations")
            .is_dir(),
        "the migration must still retain its verified backup"
    );

    let (_invalid_root, invalid) = app_with_settings_yaml(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Max Concurrent Scans: nope\n",
    );
    assert!(
        invalid
            .settings
            .diagnostics()
            .iter()
            .any(|diagnostic| { diagnostic.code() == "invalid_type_max_concurrent_scans" })
    );
}

#[test]
fn flat_settings_silent_startup_migration_projects_paths_and_retains_exact_backup() {
    let flat_yaml = r#"fcx_mode: true
show_formid_values: true
stat_logging: true
move_unsolved_logs: false
unsolved_logs_destination: C:/CLASSIC/Unsolved
simplify_logs: true
update_check: false
game_version: Original
update_source: github
auto_switch_to_results: false
auto_refresh_interval_ms: 2500
paths:
  ini_folder: C:/Users/Test/Documents/My Games/Fallout4
  scan_custom: D:/Crash Logs
  mods_folder: D:/Mod Staging
  game_root: E:/Games/Fallout 4
  docs_root: C:/Users/Test/Documents/My Games/Fallout4
formid_databases:
  Fallout4:
    - databases/Fallout4 FormIDs.db
"#;
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    std::fs::write(&settings_path, flat_yaml).unwrap();
    let before = std::fs::read(&settings_path).unwrap();

    let app = App::new_with_settings_root(root.path(), None);

    assert_eq!(app.staging_mods_input.value, "D:/Mod Staging");
    assert_eq!(app.custom_scan_input.value, "D:/Crash Logs");
    assert!(!app.settings_overlay_text().contains("igration"));
    assert_eq!(app.scan_status, "Ready");
    assert_eq!(
        app.settings.classification(),
        classic_user_settings_core::DocumentClassification::Current
    );
    assert!(app.settings.crash_log_scan_settings().fcx_mode());
    assert_ne!(
        std::fs::read(&settings_path).unwrap(),
        before,
        "silent startup migration must rewrite the flat settings document"
    );

    let backups_dir = root.path().join("CLASSIC Backup/User Settings/Migrations");
    let backup_matches_original = std::fs::read_dir(&backups_dir)
        .expect("migration backup directory should exist")
        .flatten()
        .any(|entry| std::fs::read(entry.path()).is_ok_and(|bytes| bytes == before));
    assert!(
        backup_matches_original,
        "silent startup migration must retain a byte-identical backup of the original flat document"
    );
}

#[test]
fn startup_silently_bootstraps_missing_settings_while_open_stays_read_only() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    let read_only = classic_user_settings_core::UserSettings::open(root.path());
    assert_eq!(
        read_only.classification(),
        classic_user_settings_core::DocumentClassification::Missing
    );
    assert!(
        !settings_path.exists(),
        "UserSettings::open on a missing document must remain strictly read-only"
    );

    let mut app = App::new_with_settings_root(root.path(), None);
    assert!(
        settings_path.exists(),
        "TUI startup must silently bootstrap a missing settings document (ADR-0016)"
    );
    assert_eq!(
        app.settings.classification(),
        classic_user_settings_core::DocumentClassification::Current
    );
    assert_eq!(
        app.settings.commit_eligibility(),
        classic_user_settings_core::CommitEligibility::Eligible
    );
    assert_eq!(app.scan_status, "Ready");

    let mods = root.path().join("bootstrap-mods");
    std::fs::create_dir_all(&mods).unwrap();
    let mods_text = mods.to_string_lossy().into_owned();
    app.staging_mods_input.set_value(mods_text.clone());

    app.save_paths_from_inputs()
        .expect("explicit save should update the silently bootstrapped settings document");

    assert_eq!(
        app.settings.game_setup_settings().mods_root(),
        Some(mods_text.as_str())
    );
    let reopened = classic_user_settings_core::UserSettings::open(root.path());
    assert_eq!(
        reopened.game_setup_settings().mods_root(),
        Some(mods_text.as_str())
    );
}

#[test]
fn explicit_save_bootstraps_missing_settings_without_creating_file_on_read() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    // Simulate a session whose snapshot stayed `Missing` (for example after startup bootstrap
    // failed on an unwritable root that later became writable) to verify the defensive
    // `Missing`-on-Save bootstrap-with-update stays intact (ADR-0016).
    let read_only = classic_user_settings_core::UserSettings::open(root.path());
    assert!(
        !settings_path.exists(),
        "opening User Settings on a missing document must not create the file on read"
    );
    let mut app = App::from_settings(
        root.path().to_path_buf(),
        None,
        read_only,
        true,
        super::open_url_noop,
        super::open_folder_noop,
        super::write_clipboard_noop,
    );

    let mods = root.path().join("bootstrap-mods");
    std::fs::create_dir_all(&mods).unwrap();
    let mods_text = mods.to_string_lossy().into_owned();
    app.staging_mods_input.set_value(mods_text.clone());

    app.save_paths_from_inputs()
        .expect("explicit save should bootstrap a missing settings document");

    assert!(settings_path.exists());
    assert_eq!(
        app.settings.game_setup_settings().mods_root(),
        Some(mods_text.as_str())
    );
    let reopened = classic_user_settings_core::UserSettings::open(root.path());
    assert_eq!(
        reopened.game_setup_settings().mods_root(),
        Some(mods_text.as_str())
    );
}

#[test]
fn startup_continues_with_in_memory_defaults_when_bootstrap_cannot_write() {
    let root = tempfile::tempdir().unwrap();
    let missing_root = root.path().join("nonexistent-unwritable-root");

    let app = App::new_with_settings_root(&missing_root, None);

    assert_eq!(
        app.settings.classification(),
        classic_user_settings_core::DocumentClassification::Missing
    );
    assert_eq!(
        app.settings.revision(),
        &classic_user_settings_core::Revision::Missing
    );
    assert_eq!(app.scan_status, "Ready");
    assert!(!missing_root.exists());
}

#[derive(Clone, Default)]
struct SharedLogBuffer(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl SharedLogBuffer {
    fn contents(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("log mutex")).into_owned()
    }
}

struct ThreadLocalLogWriter(Option<std::sync::Arc<std::sync::Mutex<Vec<u8>>>>);

impl std::io::Write for ThreadLocalLogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(buffer) = &self.0 {
            buffer.lock().expect("log mutex").extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct ThreadLocalLogMakeWriter;

thread_local! {
    static ACTIVE_LOG_BUFFER: std::cell::RefCell<Option<std::sync::Arc<std::sync::Mutex<Vec<u8>>>>> =
        const { std::cell::RefCell::new(None) };
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for ThreadLocalLogMakeWriter {
    type Writer = ThreadLocalLogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        ACTIVE_LOG_BUFFER.with(|slot| ThreadLocalLogWriter(slot.borrow().clone()))
    }
}

struct ActiveLogBufferGuard {
    previous: Option<std::sync::Arc<std::sync::Mutex<Vec<u8>>>>,
}

impl Drop for ActiveLogBufferGuard {
    fn drop(&mut self) {
        ACTIVE_LOG_BUFFER.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

fn ensure_test_tracing_subscriber() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        let subscriber = tracing_subscriber::fmt()
            .with_writer(ThreadLocalLogMakeWriter)
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .without_time()
            .finish();
        let _ = tracing::subscriber::set_global_default(subscriber);
    });
    // Refresh any callsite whose interest was cached against NoSubscriber by a
    // sibling test thread before `set_global_default` completed.
    tracing::callsite::rebuild_interest_cache();
}

fn capture_tracing<F: FnOnce() -> R, R>(action: F) -> (R, String) {
    ensure_test_tracing_subscriber();
    let buffer = SharedLogBuffer::default();
    let previous =
        ACTIVE_LOG_BUFFER.with(|slot| slot.borrow_mut().replace(std::sync::Arc::clone(&buffer.0)));
    let _guard = ActiveLogBufferGuard { previous };
    let result = action();
    (result, buffer.contents())
}

#[test]
fn startup_leaves_malformed_settings_untouched_and_continues_degraded() {
    let malformed = "CLASSIC_Settings:\n  FCX Mode: [unterminated\n";
    let (root, app) = app_with_settings_yaml(malformed);
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    assert_eq!(std::fs::read_to_string(&settings_path).unwrap(), malformed);
    assert_eq!(
        app.settings.commit_eligibility(),
        classic_user_settings_core::CommitEligibility::BlockedUntrusted
    );
    assert!(app.scan_status.contains("degraded"));
}

#[test]
fn startup_migrates_legacy_location_before_bootstrap_and_logs_non_noop_outcomes() {
    let legacy_root = tempfile::tempdir().unwrap();
    let legacy_path = legacy_root
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Settings.yaml");
    std::fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
    std::fs::write(&legacy_path, "CLASSIC_Settings:\n  FCX Mode: true\n").unwrap();

    let (migrated_app, migrated_logs) =
        capture_tracing(|| App::new_with_settings_root(legacy_root.path(), None));
    assert!(migrated_app.settings.crash_log_scan_settings().fcx_mode());
    assert_eq!(
        migrated_app.settings.classification(),
        classic_user_settings_core::DocumentClassification::Current
    );
    assert_eq!(migrated_app.scan_status, "Ready");
    assert!(
        migrated_logs.contains("Migration"),
        "non-NotRequired migration must be logged via tracing: {migrated_logs}"
    );

    // Reopening the now-current canonical document must stay silent.
    let (current_app, current_logs) =
        capture_tracing(|| App::new_with_settings_root(legacy_root.path(), None));
    assert_eq!(
        current_app.settings.revision(),
        migrated_app.settings.revision()
    );
    assert!(
        current_logs.trim().is_empty(),
        "NotRequired startup outcomes must stay silent: {current_logs}"
    );

    // Bootstrapping a fresh root logs the bootstrap outcome without blocking startup.
    let fresh_root = tempfile::tempdir().unwrap();
    let (bootstrapped_app, bootstrap_logs) =
        capture_tracing(|| App::new_with_settings_root(fresh_root.path(), None));
    assert_eq!(
        bootstrapped_app.settings.classification(),
        classic_user_settings_core::DocumentClassification::Current
    );
    assert!(
        bootstrap_logs.contains("Bootstrap"),
        "non-NotRequired bootstrap must be logged via tracing: {bootstrap_logs}"
    );

    // Failed bootstrap on an unwritable root logs a warning without blocking startup.
    let missing_parent = tempfile::tempdir().unwrap();
    let unwritable_root = missing_parent.path().join("does-not-exist");
    let (failed_app, failed_logs) =
        capture_tracing(|| App::new_with_settings_root(&unwritable_root, None));
    assert_eq!(
        failed_app.settings.revision(),
        &classic_user_settings_core::Revision::Missing
    );
    assert!(
        failed_logs.contains("bootstrap") || failed_logs.contains("Bootstrap"),
        "failed startup bootstrap must be logged via tracing: {failed_logs}"
    );
}

#[test]
fn explicit_save_detects_concurrent_edit_reloads_latest_snapshot_and_allows_retry() {
    let (root, mut app) = app_with_settings_yaml(
        r#"schema_version: "1.0"
CLASSIC_Settings:
  FCX Mode: false
  MODS Folder Path: null
  SCAN Custom Path: null
"#,
    );
    let initial_revision = app.settings.revision().clone();
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    // Simulate another process editing User Settings concurrently.
    std::fs::write(
        &settings_path,
        r#"schema_version: "1.0"
CLASSIC_Settings:
  FCX Mode: true
  MODS Folder Path: null
  SCAN Custom Path: null
"#,
    )
    .unwrap();
    let external_revision = classic_user_settings_core::UserSettings::open(root.path())
        .revision()
        .clone();
    assert_ne!(initial_revision, external_revision);

    let mods = root.path().join("concurrent-mods");
    std::fs::create_dir_all(&mods).unwrap();
    let mods_text = mods.to_string_lossy().into_owned();
    app.staging_mods_input.set_value(mods_text.clone());

    let conflict_error = app
        .save_paths_from_inputs()
        .expect_err("stale save must report conflict instead of overwriting external edits");
    assert!(
        conflict_error.contains("changed in another process"),
        "unexpected conflict message: {conflict_error}"
    );
    assert_eq!(
        app.settings.revision(),
        &external_revision,
        "conflict must reload the latest snapshot so the user can review and retry"
    );
    assert!(
        app.settings.crash_log_scan_settings().fcx_mode(),
        "reloaded snapshot must reflect the concurrent external edit"
    );

    // Retrying now commits cleanly against the reloaded revision while preserving the external edit.
    app.save_paths_from_inputs()
        .expect("retry after conflict reload should commit cleanly");
    assert_ne!(app.settings.revision(), &external_revision);
    assert_eq!(
        app.settings.game_setup_settings().mods_root(),
        Some(mods_text.as_str())
    );
    assert!(app.settings.crash_log_scan_settings().fcx_mode());

    let reopened = classic_user_settings_core::UserSettings::open(root.path());
    assert_eq!(reopened.revision(), app.settings.revision());
    assert_eq!(
        reopened.game_setup_settings().mods_root(),
        Some(mods_text.as_str())
    );
    assert!(reopened.crash_log_scan_settings().fcx_mode());
}

#[test]
fn explicit_save_after_external_deletion_reports_conflict_and_reloads_missing() {
    let (root, mut app) = app_with_settings_yaml(
        r#"schema_version: "1.0"
CLASSIC_Settings:
  MODS Folder Path: null
"#,
    );
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    std::fs::remove_file(&settings_path).unwrap();

    let mods = root.path().join("recreated-mods");
    std::fs::create_dir_all(&mods).unwrap();
    let mods_text = mods.to_string_lossy().into_owned();
    app.staging_mods_input.set_value(mods_text.clone());

    let error = app
        .save_paths_from_inputs()
        .expect_err("external deletion must report conflict before bootstrapping");
    assert!(error.contains("changed in another process"));
    assert_eq!(
        app.settings.revision(),
        &classic_user_settings_core::Revision::Missing
    );
    assert!(
        !settings_path.exists(),
        "conflict on external deletion must not recreate the file"
    );

    // Explicit retry against the reloaded Missing revision defensively bootstraps with the paths.
    app.save_paths_from_inputs()
        .expect("retry against reloaded Missing revision should bootstrap with update");
    assert!(settings_path.exists());
    assert_eq!(
        app.settings.game_setup_settings().mods_root(),
        Some(mods_text.as_str())
    );
}

#[test]
fn presentation_state_transition_advances_held_revision_for_subsequent_explicit_save() {
    let (root, mut app) = app_with_settings_yaml(
        r#"schema_version: "1.0"
CLASSIC_Settings:
  MODS Folder Path: null
  SCAN Custom Path: null
UI:
  tui:
    active_tab: 0
    results_panel_width: 30
    sort_ascending: false
"#,
    );
    let initial_revision = app.settings.revision().clone();

    app.set_active_tab(TabIndex::Results);
    app.results_toggle_sort();
    let after_presentation_revision = app.settings.revision().clone();
    assert_ne!(
        after_presentation_revision, initial_revision,
        "presentation transition must update the session's held UserSettings snapshot"
    );

    let mods = root.path().join("after-tab-switch-mods");
    std::fs::create_dir_all(&mods).unwrap();
    let mods_text = mods.to_string_lossy().into_owned();
    app.staging_mods_input.set_value(mods_text.clone());

    app.save_paths_from_inputs()
        .expect("explicit Settings save must succeed against the revision advanced by presentation transition");

    let reopened = classic_user_settings_core::UserSettings::open(root.path());
    assert_eq!(reopened.revision(), app.settings.revision());
    assert_eq!(
        reopened.game_setup_settings().mods_root(),
        Some(mods_text.as_str())
    );
    assert_eq!(reopened.frontend_state().tui().active_tab(), 3);
    assert!(reopened.frontend_state().tui().sort_ascending());
}

#[test]
fn presentation_state_transition_retries_once_on_concurrent_edit_preserving_behavioral_settings() {
    let (root, mut app) = app_with_settings_yaml(
        r#"schema_version: "1.0"
CLASSIC_Settings:
  FCX Mode: false
UI:
  tui:
    active_tab: 0
    results_panel_width: 30
    sort_ascending: false
"#,
    );
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    // External process updates a behavioral setting while the TUI session holds the prior revision.
    std::fs::write(
        &settings_path,
        r#"schema_version: "1.0"
CLASSIC_Settings:
  FCX Mode: true
UI:
  tui:
    active_tab: 0
    results_panel_width: 30
    sort_ascending: false
"#,
    )
    .unwrap();

    app.set_active_tab(TabIndex::Results);
    assert_eq!(app.scan_status, "Ready");

    let reopened = classic_user_settings_core::UserSettings::open(root.path());
    assert_eq!(
        reopened.frontend_state().tui().active_tab(),
        3,
        "single conflict retry must persist the remembered TUI tab"
    );
    assert!(
        reopened.crash_log_scan_settings().fcx_mode(),
        "presentation transition retry must preserve concurrent behavioral edits"
    );
    assert_eq!(
        app.settings.revision(),
        reopened.revision(),
        "held snapshot must advance to the committed retry revision"
    );
    assert!(app.settings.crash_log_scan_settings().fcx_mode());
}

#[test]
fn presentation_state_persistence_does_not_auto_bootstrap_missing_settings() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("later-writable-root");

    // Startup on an unwritable/nonexistent root leaves the session on Revision::Missing.
    let mut app = App::new_with_settings_root(&root, None);
    assert_eq!(
        app.settings.revision(),
        &classic_user_settings_core::Revision::Missing
    );

    // Root later becomes writable, but tab switches, sort toggles, and shutdown persistence
    // must never auto-bootstrap CLASSIC Settings.yaml (ADR-0016).
    std::fs::create_dir_all(&root).unwrap();
    let settings_path = root.join("CLASSIC Settings.yaml");

    let ((), logs) = capture_tracing(|| {
        app.set_active_tab(TabIndex::Results);
        app.results_toggle_sort();
        app.persist_state();
    });

    assert!(
        !settings_path.exists(),
        "remembered presentation transitions must never auto-bootstrap a missing settings file"
    );
    assert_eq!(
        app.settings.revision(),
        &classic_user_settings_core::Revision::Missing
    );
    assert_eq!(
        app.scan_status, "Ready",
        "non-committed presentation transitions must log via tracing without clobbering scan_status"
    );
    assert!(
        logs.contains("Failed to save canonical TUI remembered state"),
        "non-committed presentation transition must be logged via tracing: {logs}"
    );

    // Explicit Settings save still triggers the defensive Missing-on-Save bootstrap-with-update.
    let mods = root.join("explicit-save-mods");
    std::fs::create_dir_all(&mods).unwrap();
    let mods_text = mods.to_string_lossy().into_owned();
    app.staging_mods_input.set_value(mods_text.clone());
    app.save_paths_from_inputs()
        .expect("explicit Settings save should still bootstrap a Missing settings document");
    assert!(settings_path.exists());
    assert_eq!(
        app.settings.game_setup_settings().mods_root(),
        Some(mods_text.as_str())
    );
}

#[test]
fn user_settings_scan_projection_maps_fallout4_and_vr_formid_databases_without_mutating_file() {
    let canonical_yaml = r#"schema_version: "1.0"
CLASSIC_Settings:
  Managed Game: Fallout 4
  Game Version: auto
  FormID Databases:
    Fallout4:
      - databases/Fallout4 FormIDs.db
"#;
    let (fo4_root, fo4_app) = app_with_settings_yaml(canonical_yaml);
    let fo4_settings_path = fo4_root.path().join("CLASSIC Settings.yaml");
    let fo4_before = std::fs::read(&fo4_settings_path).unwrap();

    let fo4_launch = fo4_app
        .prepare_crash_scan_launch(None)
        .expect("Fallout 4 launch projection should succeed");
    let fo4_config = fo4_launch.request().configuration();
    assert_eq!(fo4_config.game, classic_shared_core::GameId::Fallout4);
    assert_eq!(fo4_config.game_version, "auto");
    assert_eq!(
        fo4_config.scan_facts.formid_database_paths,
        vec![PathBuf::from("databases/Fallout4 FormIDs.db")]
    );
    assert!(fo4_launch.diagnostics().is_empty());
    assert_eq!(std::fs::read(&fo4_settings_path).unwrap(), fo4_before);

    let vr_yaml = r#"schema_version: "1.0"
CLASSIC_Settings:
  Managed Game: Fallout 4 VR
  Game Version: VR
  FormID Databases:
    Fallout4:
      - databases/Fallout4 FormIDs.db
      - databases/Shared Extra FormIDs.db
    Fallout4VR:
      - databases/Fallout4 FormIDs.db
      - databases/Legacy VR FormIDs.db
    Skyrim:
      - databases/Skyrim FormIDs.db
"#;
    let (vr_root, vr_app) = app_with_settings_yaml(vr_yaml);
    let vr_settings_path = vr_root.path().join("CLASSIC Settings.yaml");
    let vr_before = std::fs::read(&vr_settings_path).unwrap();

    let vr_launch = vr_app
        .prepare_crash_scan_launch(None)
        .expect("Fallout 4 VR launch projection should succeed");
    let vr_config = vr_launch.request().configuration();
    assert_eq!(vr_config.game, classic_shared_core::GameId::Fallout4VR);
    assert_eq!(
        vr_config.scan_facts.formid_database_paths,
        vec![
            PathBuf::from("databases/Fallout4 FormIDs.db"),
            PathBuf::from("databases/Shared Extra FormIDs.db"),
            PathBuf::from("databases/Legacy VR FormIDs.db"),
        ]
    );
    assert!(vr_launch.diagnostics().is_empty());
    assert_eq!(std::fs::read(&vr_settings_path).unwrap(), vr_before);
}

#[test]
fn targeted_scan_launch_preserves_exact_input_order_without_mutating_settings() {
    let (root, app) = app_with_settings_yaml(
        r#"schema_version: "1.0"
CLASSIC_Settings:
  Managed Game: Fallout 4
  Game Version: NextGen
  Max Concurrent Scans: 3
  FormID Databases:
    Fallout4:
      - databases/Fallout4 FormIDs.db
"#,
    );
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let before = std::fs::read(&settings_path).unwrap();
    let inputs = vec![root.path().join("b.log"), root.path().join("a folder")];

    let launch = app
        .prepare_crash_scan_launch(Some(inputs.clone()))
        .expect("targeted scan launch should succeed");

    let classic_scanlog_core::scan_run::contract::Request::Targeted(request) = launch.request()
    else {
        panic!("a TUI Targeted scan must produce a Targeted request");
    };
    assert_eq!(request.source().inputs, inputs);
    assert_eq!(
        request.configuration().game,
        classic_shared_core::GameId::Fallout4
    );
    assert_eq!(request.configuration().game_version, "NextGen");
    assert_eq!(std::fs::read(&settings_path).unwrap(), before);
}

#[test]
fn legacy_state_is_imported_only_by_the_explicit_settings_action() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("CLASSIC Settings.yaml"),
        "schema_version: \"1.0\"\nUI:\n  tui:\n    active_tab: 0\n",
    )
    .unwrap();
    let legacy_path = root.path().join("state.json");
    let legacy_bytes = br#"{"active_tab":3,"results_panel_width":42,"sort_ascending":true}"#;
    std::fs::write(&legacy_path, legacy_bytes).unwrap();
    let mut app = App::new_with_settings_root(root.path(), Some(legacy_path.clone()));

    assert_eq!(app.active_tab, TabIndex::MainOptions);
    assert!(app.scan_status.contains("available"));

    app.import_legacy_tui_state();

    assert_eq!(app.active_tab, TabIndex::Results);
    assert_eq!(app.results.list_panel_width, 42);
    assert!(app.results.sort_ascending);
    assert!(app.scan_status.contains("verified backup retained"));
    assert_eq!(std::fs::read(&legacy_path).unwrap(), legacy_bytes);
}

#[test]
fn crash_logs_nesting_check_handles_forward_slash_absolute_paths() {
    let root = tempfile::tempdir().unwrap();
    let nested = root.path().join("Crash Logs").join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    let mut app = App::new_with_settings_root(root.path(), None);
    let forward_slash_base = root.path().to_string_lossy().replace('\\', "/");
    app.custom_scan_input
        .set_value(format!("{forward_slash_base}/Crash Logs/nested"));

    assert_eq!(app.custom_validation_state(), PathValidationState::Invalid);
    assert_eq!(
        app.validated_custom_scan_input(),
        Err("Custom Scan Folder cannot be inside Crash Logs".to_string())
    );
}

#[test]
fn path_validation_and_result_discovery_use_the_apps_canonical_root() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("CLASSIC Settings.yaml"),
        "schema_version: \"1.0\"\n",
    )
    .unwrap();
    let nested = root.path().join("Crash Logs").join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(
        root.path()
            .join("Crash Logs")
            .join("crash-2025-01-01-AUTOSCAN.md"),
        "# Report",
    )
    .unwrap();
    std::fs::write(
        root.path().join("Crash Logs").join("notes.md"),
        "# Arbitrary markdown must be ignored",
    )
    .unwrap();
    let mut app = App::new_with_settings_root(root.path(), None);
    app.custom_scan_input
        .set_value(nested.to_string_lossy().to_string());

    assert_eq!(app.custom_validation_state(), PathValidationState::Invalid);
    app.refresh_results_reports();
    assert_eq!(app.results.catalog.entries().len(), 1);
    assert_eq!(
        app.results.catalog.entries()[0].filename,
        "crash-2025-01-01-AUTOSCAN.md"
    );
}

#[test]
fn scan_complete_with_errors_updates_status_message() {
    let mut app = App::new_for_testing();
    app.handle_async_message(AsyncMessage::ScanFinished(Box::new(Ok(RunResult::from(
        SettledRunResult {
            status: CrashLogScanRunStatus::Completed,
            discovery: None,
            setup: None,
            installed_yaml_data: None,
            effective_concurrency: Some(2),
            message: None,
            total: 3,
            succeeded: 2,
            failed: 1,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
            observer_delivery_failure: None,
        },
    )))));

    // Derived from the core Display Label rather than restated: the sentence is core's now, and a
    // literal here would be the fourth copy of it this consolidation exists to delete. Compared
    // case-insensitively because the status line is sentence-cased, which is this frontend's rule.
    assert!(
        app.scan_status.to_lowercase().contains(
            &classic_vocabulary::Vocabulary::label(CrashLogScanRunStatus::Completed).to_lowercase()
        ),
        "unexpected status: {}",
        app.scan_status
    );
    assert_eq!(app.scan_progress, 100.0);
    assert!(app.last_scan_run.is_some());
    assert!(app.status_clear_at.is_some());
}

/// Verifies decisions are inert when no run is paused, so a stray key press cannot settle twice.
#[test]
fn recovery_decisions_are_inert_without_a_pending_recovery() {
    let mut app = App::new_for_testing();
    let baseline = app.scan_status.clone();

    app.accept_local_ignore_recovery(LocalIgnoreRecoveryDecision::ResetToDefault);
    app.accept_local_ignore_recovery(LocalIgnoreRecoveryDecision::ProceedWithoutIgnore);
    app.cancel_local_ignore_recovery();

    assert!(!app.scan_in_progress);
    assert_eq!(app.scan_status, baseline);
    assert!(app.last_scan_run.is_none());
}

/// Verifies a typed settle failure is retained, presented, and never auto-cleared.
#[test]
fn recovery_settle_failure_is_retained_as_actionable_status() {
    let mut app = App::new_for_testing();
    app.scan_in_progress = true;
    app.scan_cancellation = Some(Cancellation::new());

    app.handle_async_message(AsyncMessage::ScanSettleFinished {
        decision: Some(LocalIgnoreRecoveryDecision::ResetToDefault),
        outcome: Box::new(Err(ResumeError::ContinuationConsumed)),
    });

    assert!(!app.scan_in_progress);
    assert!(app.scan_cancellation.is_none());
    assert!(app.status_clear_at.is_none());
    // The stable resume error code is deliberately gone from the prose. It is a machine-facing
    // identifier that belongs in structured output, and printing it here was the identifier-in-a-
    // sentence shape the display-label audits exist to catch.
    assert!(
        !app.scan_status.contains("scan_run_continuation_consumed"),
        "the stable code must not reach the status line: {}",
        app.scan_status
    );
    // What replaces it is core's own headline, derived here rather than restated: the run must
    // still tell the user what went wrong, or dropping the code would have cost information.
    let rendered =
        classic_scan_presentation::render_resume_error(&ResumeError::ContinuationConsumed);
    let headline = rendered
        .first()
        .expect("a resume failure always renders a headline");
    let classic_scan_presentation::DisplaySegment::Text(headline) = headline.segments[0] else {
        panic!("the headline opens on fixed core prose");
    };
    assert_eq!(app.scan_status, headline);
    assert_eq!(
        app.scan_status_severity(),
        Some(classic_scan_presentation::DisplaySeverity::Failure),
        "a failed recovery must be able to stand out through colour"
    );
    assert!(matches!(
        app.last_scan_run,
        Some(LastScanRun::RecoveryFailed(
            ResumeError::ContinuationConsumed
        ))
    ));
    // The typed failure is retained, so the overlay renders from it rather than from stored text.
    assert_eq!(
        app.scan_run_summary_text().lines().next(),
        Some(app.scan_status.as_str()),
        "the overlay and the status line must open on the same core line"
    );
}

/// Verifies the recovery overlay body is only offered while a run is actually paused.
#[test]
fn recovery_overlay_text_is_absent_without_a_paused_run() {
    let app = App::new_for_testing();

    assert_eq!(
        app.local_ignore_recovery_text(),
        "No Crash Log Scan Run is awaiting a Local Ignore recovery decision."
    );
    assert_ne!(app.active_overlay, Some(Overlay::LocalIgnoreRecovery));
}

#[test]
fn scan_run_event_updates_progress_from_the_final_contract() {
    let mut app = App::new_for_testing();
    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::LogFinished {
        log: LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from("Crash Logs/crash-01.log"),
            completed: 1,
            total: 4,
        },
        disposition: LogDisposition::Succeeded,
    }));
    assert_eq!(app.scan_progress, 25.0);

    let event = ScanRunEvent::LogFinished {
        log: LogEvent {
            discovery_index: 1,
            crash_log: PathBuf::from("Crash Logs/crash-02.log"),
            completed: 2,
            total: 4,
        },
        disposition: LogDisposition::Succeeded,
    };

    app.handle_async_message(AsyncMessage::ScanEvent(event));

    assert_eq!(app.scan_progress, 50.0);
    // The percentage prefix and the shortened path are this frontend's; the disposition is core's.
    assert!(app.scan_status.starts_with("50% - "));
    assert!(app.scan_status.contains("crash-02.log"));
    assert!(!app.scan_status.contains("Crash Logs/crash-02.log"));
    assert!(
        app.scan_status.to_lowercase().contains(
            &classic_vocabulary::Vocabulary::label(LogDisposition::Succeeded).to_lowercase()
        ),
        "unexpected status: {}",
        app.scan_status
    );
}

#[test]
fn concurrent_in_flight_scan_events_sum_progress_and_clear_pre_discovery_spinner() {
    let mut app = App::new_for_testing();
    // Pre-discovery indeterminate spinner sentinel stays intact until discovery arrives.
    app.scan_progress = -1.0;

    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::DiscoveryCompleted(
        CrashLogScanDiscoveryResult {
            source: CrashLogScanDiscoverySource::Targeted,
            accepted_logs: vec![
                PathBuf::from("Crash Logs/crash-01.log"),
                PathBuf::from("Crash Logs/crash-02.log"),
            ],
            rejected_inputs: Vec::new(),
            searched_locations: vec![PathBuf::from("Crash Logs")],
        },
    )));
    assert_eq!(app.scan_progress, 0.0);

    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::LogPhase {
        log: LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from("Crash Logs/crash-01.log"),
            completed: 0,
            total: 2,
        },
        phase: ScanProgressPhase::Parse,
    }));
    assert_eq!(app.scan_progress, 20.0);

    // Log 1 advances concurrently to Analyze while log 0 is still in Parse:
    // combined progress is (0.40 + 0.82) / 2 = 61.0%, not 41.0% from single-in-flight math.
    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::LogPhase {
        log: LogEvent {
            discovery_index: 1,
            crash_log: PathBuf::from("Crash Logs/crash-02.log"),
            completed: 0,
            total: 2,
        },
        phase: ScanProgressPhase::Analyze,
    }));
    assert_eq!(app.scan_progress, 61.0);
    assert!(app.scan_status.starts_with("61% - "));

    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::LogFinished {
        log: LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from("Crash Logs/crash-01.log"),
            completed: 1,
            total: 2,
        },
        disposition: LogDisposition::Succeeded,
    }));
    assert_eq!(app.scan_progress, 91.0);

    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::LogFinished {
        log: LogEvent {
            discovery_index: 1,
            crash_log: PathBuf::from("Crash Logs/crash-02.log"),
            completed: 2,
            total: 2,
        },
        disposition: LogDisposition::Succeeded,
    }));
    assert_eq!(app.scan_progress, 100.0);
}

#[test]
fn pause_and_settle_events_track_progress_without_second_discovery() {
    let mut app = App::new_for_testing();
    app.scan_progress = -1.0;

    // Initial run discovers 2 logs, then pauses for Local Ignore recovery (no continuation here,
    // so simulate the fresh post-pause settle state directly).
    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::DiscoveryCompleted(
        CrashLogScanDiscoveryResult {
            source: CrashLogScanDiscoverySource::Targeted,
            accepted_logs: vec![
                PathBuf::from("Crash Logs/crash-01.log"),
                PathBuf::from("Crash Logs/crash-02.log"),
            ],
            rejected_inputs: Vec::new(),
            searched_locations: vec![PathBuf::from("Crash Logs")],
        },
    )));
    assert_eq!(app.scan_progress, 0.0);

    // Terminal/paused transition resets tracker state; resuming starts at indeterminate `-1.0`.
    app.handle_async_message(AsyncMessage::ScanFinished(Box::new(Ok(RunResult::from(
        SettledRunResult {
            status: CrashLogScanRunStatus::LocalIgnoreRecoveryRequired,
            discovery: None,
            setup: None,
            installed_yaml_data: None,
            effective_concurrency: None,
            message: None,
            total: 2,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
            observer_delivery_failure: None,
        },
    )))));
    assert_eq!(app.scan_progress, 0.0);
    app.scan_progress = -1.0;

    // Settlement emits concurrency and per-log events without a second DiscoveryCompleted.
    app.handle_async_message(AsyncMessage::ScanEvent(
        ScanRunEvent::EffectiveConcurrencySelected {
            effective_concurrency: 2,
        },
    ));
    assert_eq!(app.scan_progress, 0.0);

    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::LogStarted(
        LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from("Crash Logs/crash-01.log"),
            completed: 0,
            total: 2,
        },
    )));
    assert_eq!(app.scan_progress, 4.0);

    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::LogPhase {
        log: LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from("Crash Logs/crash-01.log"),
            completed: 0,
            total: 2,
        },
        phase: ScanProgressPhase::Analyze,
    }));
    assert_eq!(app.scan_progress, 41.0);

    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::LogFinished {
        log: LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from("Crash Logs/crash-01.log"),
            completed: 1,
            total: 2,
        },
        disposition: LogDisposition::Succeeded,
    }));
    assert_eq!(app.scan_progress, 50.0);

    app.handle_async_message(AsyncMessage::ScanEvent(ScanRunEvent::LogFinished {
        log: LogEvent {
            discovery_index: 1,
            crash_log: PathBuf::from("Crash Logs/crash-02.log"),
            completed: 2,
            total: 2,
        },
        disposition: LogDisposition::Succeeded,
    }));
    assert_eq!(app.scan_progress, 100.0);
}

#[test]
fn active_scan_cancellation_uses_the_opaque_contract_control() {
    let mut app = App::new_for_testing();
    let cancellation = Cancellation::new();
    app.scan_in_progress = true;
    app.scan_cancellation = Some(cancellation.clone());

    app.start_or_cancel_crash_scan();

    assert!(cancellation.is_cancelled());
    assert_eq!(
        app.scan_status,
        "Cancellation requested; admitted logs will finish safely..."
    );
}

/// Opens a filesystem-backed TUI over an Installation Root that can actually run a scan.
///
/// The root carries the tracked scan-run YAML corpus under `CLASSIC Data`, so a launched Standard
/// scan reaches a real terminal result instead of failing at YAML intake.
///
/// The root lives under the working directory rather than the system temp folder because the
/// temp folder is a restricted custom scan location, which would mask the Crash Logs nesting rule.
fn app_with_installation(settings_yaml: &str) -> (tempfile::TempDir, App) {
    let root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/crash_log_scan_run/CLASSIC Data");
    for relative in [
        "CLASSIC Ignore.yaml",
        "databases/CLASSIC Main.yaml",
        "databases/CLASSIC Fallout4.yaml",
    ] {
        let destination = root.path().join("CLASSIC Data").join(relative);
        std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
        std::fs::copy(corpus.join(relative), destination).unwrap();
    }
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();
    let app = App::new_with_settings_root(root.path(), None);
    (root, app)
}

/// Drains the App's background messages until the launched run reports its outcome.
fn pump_until_scan_finished(app: &mut App) {
    loop {
        let message = classic_shared_core::get_runtime()
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(30), app.async_rx.recv()).await
            })
            .expect("the launched scan should finish within 30 seconds")
            .expect("the App channel should stay open while a scan runs");
        let finished = matches!(message, AsyncMessage::ScanFinished(_));
        app.handle_async_message(message);
        if finished {
            return;
        }
    }
}

/// A User Settings document the shared core classifies as needing migration: a flat
/// `CLASSIC_Settings` table without the canonical schema version.
const SETTINGS_NEEDING_MIGRATION: &str = "CLASSIC_Settings:\n  Managed Game: Fallout 4\n  Game Version: Original\n  Max Concurrent Scans: 2\n";

/// Makes a Standard scan of `root` see exactly one staged Crash Log and nothing from the host.
///
/// Stages the shared valid Crash Log in `<root>/Crash Logs`, then appends an empty, absolute
/// `Documents Folder Path` to the root's flat `CLASSIC_Settings` document. Without that saved
/// folder, Standard discovery finds this machine's real XSE folder through platform discovery and
/// copies its Crash Logs into the run, so the outcome would depend on whether the host has any.
/// Only valid for documents whose last top-level mapping is `CLASSIC_Settings`.
fn stage_one_crash_log_and_isolate_from_host_logs(root: &std::path::Path) {
    let crash_logs = root.join("Crash Logs");
    std::fs::create_dir_all(&crash_logs).unwrap();
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/crash_log_scan_run/valid-crash.log"),
        crash_logs.join("crash-tui-launch.log"),
    )
    .unwrap();
    let documents = root.join("Documents");
    std::fs::create_dir_all(&documents).unwrap();
    let settings_path = root.join("CLASSIC Settings.yaml");
    let mut settings = std::fs::read_to_string(&settings_path).unwrap();
    settings.push_str(&format!(
        "  Documents Folder Path: '{}'\n",
        documents.to_string_lossy()
    ));
    std::fs::write(&settings_path, settings).unwrap();
}

#[test]
fn standard_scan_runs_from_settings_needing_migration_and_shows_their_diagnostics() {
    let (root, mut app) = app_with_installation(SETTINGS_NEEDING_MIGRATION);
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    // Startup silently migrated the document, so put the unmigrated shape back: a scan must still
    // launch, read-only, from a document that needs migration (e.g. one whose migration failed).
    std::fs::write(&settings_path, SETTINGS_NEEDING_MIGRATION).unwrap();
    stage_one_crash_log_and_isolate_from_host_logs(root.path());
    let before = std::fs::read(&settings_path).unwrap();
    let opened = classic_user_settings_core::UserSettings::open(root.path());
    assert_eq!(
        opened.commit_eligibility(),
        classic_user_settings_core::CommitEligibility::RequiresMigration,
        "the fixture must be a document that needs migration"
    );

    app.start_or_cancel_crash_scan();
    assert!(
        app.scan_in_progress,
        "a pending migration must not block the scan: {}",
        app.scan_status
    );
    pump_until_scan_finished(&mut app);

    let Some(LastScanRun::Run(result)) = app.last_scan_run.as_ref() else {
        panic!("the scan should reach a terminal run result");
    };
    assert_eq!(result.status, CrashLogScanRunStatus::Completed);
    let summary = app.scan_run_summary_text();
    for diagnostic in opened.diagnostics() {
        assert!(
            summary.contains(diagnostic.message()),
            "the Last Scan overlay must show the User Settings diagnostic {:?}: {summary}",
            diagnostic.code()
        );
    }
    assert_eq!(
        std::fs::read(&settings_path).unwrap(),
        before,
        "starting a scan must not rewrite User Settings"
    );
}

#[test]
fn starting_a_scan_applies_typed_paths_for_that_run_without_saving_them() {
    // Auto-switching to Results persists the remembered tab, which is its own explicit update;
    // turning it off keeps this test about what starting a scan writes.
    let (root, mut app) = app_with_installation(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  SCAN Custom Path: null\n  MODS Folder Path: null\nUI:\n  preferences:\n    auto_switch_after_scan: false\n",
    );
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let before = std::fs::read(&settings_path).unwrap();
    // Temp folders can be restricted scan locations, so the typed folder lives under the
    // working directory like the other custom-path tests here.
    let custom_root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let custom_scan = custom_root.path().join("One-off Custom Scan");
    std::fs::create_dir_all(&custom_scan).unwrap();
    app.custom_scan_input
        .set_value(custom_scan.to_string_lossy().to_string());
    let mods = root.path().join("Typed Mods");
    std::fs::create_dir_all(&mods).unwrap();
    app.staging_mods_input
        .set_value(mods.to_string_lossy().to_string());

    let launch = app
        .prepare_crash_scan_launch(None)
        .expect("a Standard launch should be prepared");
    let classic_scanlog_core::scan_run::contract::Request::Standard(request) = launch.request()
    else {
        panic!("a Standard scan must launch a Standard request");
    };
    assert_eq!(
        request.source().custom_scan_directory.as_deref(),
        Some(custom_scan.as_path()),
        "the typed custom scan folder must apply to the run it starts"
    );

    app.start_or_cancel_crash_scan();
    pump_until_scan_finished(&mut app);

    assert_eq!(
        std::fs::read(&settings_path).unwrap(),
        before,
        "starting a scan must leave User Settings unchanged; saving paths is its own action"
    );
}

#[test]
fn a_cleared_custom_scan_input_scans_only_the_installation_root() {
    let saved = PathBuf::from("D:/Saved Crash Logs");
    let (root, mut app) = app_with_settings_yaml(&format!(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  SCAN Custom Path: '{}'\n",
        saved.display()
    ));
    // The input starts pre-filled from the saved custom scan folder.
    assert_eq!(app.custom_scan_input.value, "D:/Saved Crash Logs");

    app.custom_scan_input.set_value(String::new());
    let launch = app
        .prepare_crash_scan_launch(None)
        .expect("a Standard launch should be prepared");

    let classic_scanlog_core::scan_run::contract::Request::Standard(request) = launch.request()
    else {
        panic!("a Standard scan must launch a Standard request");
    };
    assert_eq!(request.source().base_directory, root.path());
    assert_eq!(
        request.source().custom_scan_directory,
        None,
        "clearing the custom scan folder must withhold the saved folder for this run"
    );
}

#[test]
fn a_rejected_custom_scan_folder_stops_the_scan_before_it_starts() {
    let (root, mut app) = app_with_installation("schema_version: \"1.0\"\n");
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let before = std::fs::read(&settings_path).unwrap();
    let nested = root.path().join("Crash Logs").join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    app.custom_scan_input
        .set_value(nested.to_string_lossy().to_string());

    app.start_or_cancel_crash_scan();

    assert!(!app.scan_in_progress);
    assert!(app.scan_cancellation.is_none());
    assert_eq!(
        app.scan_status,
        "Custom Scan Folder cannot be inside Crash Logs"
    );
    assert_eq!(std::fs::read(&settings_path).unwrap(), before);
}

#[test]
fn a_custom_scan_folder_inside_simplified_logs_stops_the_scan_before_it_starts() {
    let (root, mut app) = app_with_installation("schema_version: \"1.0\"\n");
    let simplified = root.path().join("Simplified Logs");
    std::fs::create_dir_all(&simplified).unwrap();
    app.custom_scan_input
        .set_value(simplified.to_string_lossy().to_string());

    assert_eq!(app.custom_validation_state(), PathValidationState::Invalid);
    app.start_or_cancel_crash_scan();

    assert!(!app.scan_in_progress);
    assert!(app.scan_cancellation.is_none());
    assert_eq!(
        app.scan_status,
        "Custom Scan Folder cannot be inside Simplified Logs"
    );
}

#[test]
fn scan_complete_switches_to_results_when_enabled() {
    let (_root, mut app) = app_with_settings_yaml(
        "schema_version: \"1.0\"\nUI:\n  preferences:\n    auto_switch_after_scan: true\n",
    );
    app.active_tab = TabIndex::MainOptions;

    app.handle_async_message(AsyncMessage::ScanFinished(Box::new(Ok(RunResult::from(
        SettledRunResult {
            status: CrashLogScanRunStatus::Completed,
            discovery: None,
            setup: None,
            installed_yaml_data: None,
            effective_concurrency: Some(1),
            message: None,
            total: 1,
            succeeded: 1,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
            observer_delivery_failure: None,
        },
    )))));

    assert!(matches!(app.active_tab, TabIndex::Results));
}

#[test]
fn articles_open_uses_url_opener_abstraction() {
    fn fail_open(_url: &str) -> Result<(), String> {
        Err("blocked".to_string())
    }

    let mut app = App::new_for_testing();
    app.set_url_opener(fail_open);
    app.articles_selected = 0;
    app.open_selected_article();

    assert!(
        app.scan_status
            .contains("Failed to open BUFFOUT 4 INSTALLATION")
    );
}

#[test]
fn results_filter_is_case_insensitive() {
    let root = tempfile::tempdir().unwrap();
    let crash_logs = root.path().join("Crash Logs");
    std::fs::create_dir_all(&crash_logs).unwrap();
    std::fs::write(crash_logs.join("Crash-Alpha-AUTOSCAN.md"), "# A").unwrap();
    std::fs::write(crash_logs.join("other-beta-AUTOSCAN.md"), "# B").unwrap();

    let mut app = App::new_with_settings_root(root.path(), None);
    app.refresh_results_reports_with_status(false);
    app.results.search_query = "crash".to_string();

    app.apply_results_filter_sort();

    assert_eq!(app.results.filtered_indices.len(), 1);
    let index = app.results.filtered_indices[0];
    assert_eq!(
        app.results.catalog.entries()[index].filename,
        "Crash-Alpha-AUTOSCAN.md"
    );
}

#[test]
fn results_refresh_preserves_selected_path_when_still_present() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("classic-tui-results-preserve-{unique}"));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let file_a = dir.join("preserve-a-AUTOSCAN.md");
    let file_b = dir.join("preserve-b-AUTOSCAN.md");
    std::fs::write(&file_a, "# A").expect("write a");
    std::fs::write(&file_b, "# B").expect("write b");

    let canonical_dir = dir.to_string_lossy().replace('\\', "/");
    let settings = format!(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  SCAN Custom Path: '{canonical_dir}'\n"
    );
    let (_root, mut app) = app_with_settings_yaml(&settings);
    app.active_tab = TabIndex::Results;
    app.results.search_query = "preserve-".to_string();
    app.refresh_results_reports_with_status(false);

    let selected = app
        .results
        .filtered_indices
        .iter()
        .enumerate()
        .find(|(_, index)| {
            app.results.catalog.entries()[**index]
                .filename
                .contains("preserve-b")
        })
        .map(|(i, _)| i)
        .expect("selected row");
    app.results_select_filtered_index(selected);
    let selected_path = app
        .results
        .selected_report_path
        .clone()
        .expect("path selected");

    let file_c = dir.join("preserve-c-AUTOSCAN.md");
    std::fs::write(&file_c, "# C").expect("write c");
    app.refresh_results_reports_with_status(false);

    assert_eq!(app.results.selected_report_path, Some(selected_path));
}

#[test]
fn poll_results_refreshes_when_snapshot_changes() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("classic-tui-results-poll-{unique}"));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    std::fs::write(dir.join("poll-a-AUTOSCAN.md"), "# A").expect("write a");

    let canonical_dir = dir.to_string_lossy().replace('\\', "/");
    let settings = format!(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  SCAN Custom Path: '{canonical_dir}'\nUI:\n  preferences:\n    auto_refresh_interval_ms: 1\n"
    );
    let (_root, mut app) = app_with_settings_yaml(&settings);
    app.active_tab = TabIndex::Results;
    app.results.search_query = "poll-".to_string();
    app.refresh_results_reports_with_status(false);
    let before = app.results.filtered_indices.len();

    std::fs::write(dir.join("poll-b-AUTOSCAN.md"), "# B").expect("write b");
    app.results.last_poll_at = Some(Instant::now() - Duration::from_secs(3));
    app.poll_results_if_due();

    let after = app.results.filtered_indices.len();
    assert!(after > before);
}

const EXPECTED_DEFAULT_RELEASES_URL: &str =
    "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/latest";

fn check_app_updates_from_local_manifest(
    installed_version: &str,
    pages_status_and_body: Option<(&str, &str)>,
    releases_status_and_body: (&str, &str),
) -> classic_update_core::AppUpdateCheck {
    use classic_update_core::{UpdateChannel, UpdateOverrides};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let pages_reply = pages_status_and_body.map(|(s, b)| (s.to_string(), b.to_string()));
    let releases_reply = (
        releases_status_and_body.0.to_string(),
        releases_status_and_body.1.to_string(),
    );

    get_runtime().block_on(async move {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback test listener");
        let addr = listener.local_addr().expect("local addr");
        let server = tokio::spawn(async move {
            // Serve up to 2 requests (Pages manifest, then optional Releases fallback).
            for _ in 0..2 {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (status, body) = if first_line.contains("/app-notification/manifest-latest.json")
                {
                    pages_reply
                        .as_ref()
                        .map(|(s, b)| (s.as_str(), b.as_str()))
                        .unwrap_or(("404 Not Found", ""))
                } else {
                    (releases_reply.0.as_str(), releases_reply.1.as_str())
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        let channel = UpdateChannel::custom(
            UpdateOverrides::for_local_server(format!("http://{addr}")).without_cache(),
        )
        .expect("custom local channel");
        let check = channel.check_app_updates(installed_version).await;
        server.abort();
        check
    })
}

#[test]
fn update_result_ok_update_available_stores_check_and_formats_message() {
    use classic_update_core::{AppUpdateOutcome, Classification};

    let manifest = r#"{
        "manifest_version": "1.0",
        "release_tag": "v9.2.0",
        "latest_version": "9.2.0",
        "published_at": "2026-05-01T12:00:00Z",
        "display": {
            "title": "Security hotfix",
            "body": "Fixes CVE-1234.",
            "cta_url": "https://example.test/releases"
        }
    }"#;
    let check = check_app_updates_from_local_manifest(
        "9.1.0",
        Some(("200 OK", manifest)),
        ("404 Not Found", "[]"),
    );

    let mut app = App::new_for_testing();
    app.update_checking = true;
    app.handle_async_message(AsyncMessage::UpdateResult(Box::new(check)));

    assert_eq!(
        app.scan_status, "Update available: v9.2.0 — Security hotfix",
        "status bar should carry classification + title"
    );
    assert!(!app.update_checking, "update_checking should be cleared");
    let stored = app
        .last_update_check
        .as_ref()
        .expect("total AppUpdateCheck should persist on the App");
    assert_eq!(stored.outcome, AppUpdateOutcome::UpdateAvailable);
    assert_eq!(stored.latest_version.as_deref(), Some("9.2.0"));
    assert_eq!(
        stored.display.classification,
        Some(Classification::UpdateAvailable)
    );
    assert!(app.status_clear_at.is_some());
}

#[test]
fn update_result_ok_up_to_date_formats_message() {
    let manifest = r#"{
        "manifest_version": "1.0",
        "release_tag": "v9.1.0",
        "latest_version": "9.1.0",
        "published_at": "2026-03-01T00:00:00Z"
    }"#;
    let check = check_app_updates_from_local_manifest(
        "9.1.0",
        Some(("200 OK", manifest)),
        ("404 Not Found", "[]"),
    );

    let mut app = App::new_for_testing();
    app.handle_async_message(AsyncMessage::UpdateResult(Box::new(check)));

    assert_eq!(app.scan_status, "You are up to date");
}

#[test]
fn update_result_ok_not_published_formats_benign_message() {
    use classic_update_core::AppUpdateOutcome;

    let check = check_app_updates_from_local_manifest("9.1.0", None, ("200 OK", "[]"));

    let mut app = App::new_for_testing();
    app.update_checking = true;
    app.handle_async_message(AsyncMessage::UpdateResult(Box::new(check)));

    assert_eq!(app.scan_status, "No update information available");
    assert!(!app.scan_status.contains("failed"));
    assert!(!app.update_checking);
    let stored = app
        .last_update_check
        .as_ref()
        .expect("NotPublished check should persist on App");
    assert_eq!(stored.outcome, AppUpdateOutcome::NotPublished);
}

#[test]
fn update_result_failed_formats_failure_and_retains_typed_error() {
    use classic_update_core::{AppUpdateOutcome, UpdateDisplaySeverity, check_app_updates};

    // Blank installed_version fails validation cleanly without network I/O.
    let check = get_runtime().block_on(check_app_updates("   "));

    let mut app = App::new_for_testing();
    app.handle_async_message(AsyncMessage::UpdateResult(Box::new(check)));

    assert!(
        app.scan_status.starts_with("Update check failed: "),
        "failed outcome should surface core failure headline, got: {}",
        app.scan_status
    );
    let stored = app
        .last_update_check
        .as_ref()
        .expect("failed check should retain total AppUpdateCheck");
    assert_eq!(stored.outcome, AppUpdateOutcome::Failed);
    assert!(stored.error().is_some());
    let display = app
        .last_update_display
        .as_ref()
        .expect("error branch should populate structured display content");
    assert_eq!(display.severity, UpdateDisplaySeverity::Failure);
    assert_eq!(display.outcome, AppUpdateOutcome::Failed);
    assert_eq!(display.classification, None);
    assert_eq!(display.cta_url, None);
}

#[test]
fn update_result_deprecated_client_adopts_core_display_content_and_cta_fallback() {
    use classic_update_core::{AppUpdateOutcome, Classification, UpdateDisplaySeverity};

    let manifest = r#"{
        "manifest_version": "1.0",
        "release_tag": "v9.2.0",
        "latest_version": "9.2.0",
        "published_at": "2026-05-01T12:00:00Z",
        "min_supported_version": "9.0.0",
        "display": {
            "title": "Upgrade required",
            "body": "Old builds are no longer supported."
        }
    }"#;
    let check = check_app_updates_from_local_manifest(
        "8.5.0",
        Some(("200 OK", manifest)),
        ("404 Not Found", "[]"),
    );

    let mut app = App::new_for_testing();
    app.handle_async_message(AsyncMessage::UpdateResult(Box::new(check)));

    assert_eq!(
        app.scan_status,
        "Client deprecated (min v9.0.0); upgrade to v9.2.0"
    );
    let display = app
        .last_update_display
        .as_ref()
        .expect("display content should be retained");
    assert_eq!(display.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(display.outcome, AppUpdateOutcome::DeprecatedClient);
    assert_eq!(
        display.label,
        Classification::DeprecatedClient.display_label()
    );
    assert_eq!(
        display.detail_lines,
        vec![
            "This CLASSIC build is below the minimum supported version (v9.0.0). Upgrade to v9.2.0 to continue receiving support.",
            "Upgrade required",
            "Old builds are no longer supported.",
        ]
    );
    assert_eq!(
        display.cta_url.as_deref(),
        Some(EXPECTED_DEFAULT_RELEASES_URL)
    );
}

#[test]
fn update_result_display_preserves_valid_https_cta_and_omits_cta_when_not_actionable() {
    let mut app = App::new_for_testing();
    assert!(app.last_update_display.is_none());

    let available_manifest = r#"{
        "manifest_version": "1.0",
        "release_tag": "v9.2.0",
        "latest_version": "9.2.0",
        "published_at": "2026-05-01T12:00:00Z",
        "display": {
            "title": "Release",
            "body": "",
            "cta_url": "https://example.invalid/releases/v9.2.0"
        }
    }"#;
    let available = check_app_updates_from_local_manifest(
        "9.1.0",
        Some(("200 OK", available_manifest)),
        ("404 Not Found", "[]"),
    );
    app.handle_async_message(AsyncMessage::UpdateResult(Box::new(available)));
    assert_eq!(
        app.last_update_display
            .as_ref()
            .and_then(|display| display.cta_url.as_deref()),
        Some("https://example.invalid/releases/v9.2.0")
    );

    let fallback_manifest = r#"{
        "manifest_version": "1.0",
        "release_tag": "v9.2.0",
        "latest_version": "9.2.0",
        "published_at": "2026-05-01T12:00:00Z"
    }"#;
    let fallback = check_app_updates_from_local_manifest(
        "9.1.0",
        Some(("200 OK", fallback_manifest)),
        ("404 Not Found", "[]"),
    );
    app.handle_async_message(AsyncMessage::UpdateResult(Box::new(fallback)));
    assert_eq!(
        app.last_update_display
            .as_ref()
            .and_then(|display| display.cta_url.as_deref()),
        Some(EXPECTED_DEFAULT_RELEASES_URL)
    );

    let up_to_date = check_app_updates_from_local_manifest(
        "9.2.0",
        Some(("200 OK", fallback_manifest)),
        ("404 Not Found", "[]"),
    );
    app.handle_async_message(AsyncMessage::UpdateResult(Box::new(up_to_date)));
    assert_eq!(
        app.last_update_display
            .as_ref()
            .and_then(|display| display.cta_url.as_deref()),
        None
    );
}

#[test]
fn open_backups_folder_creates_game_backups_dir_when_game_root_is_valid() {
    static OPENED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    fn record(path: &Path) -> Result<(), String> {
        *OPENED.lock().unwrap() = Some(path.to_path_buf());
        Ok(())
    }

    let temp = tempfile::tempdir().unwrap();
    let install_root = temp.path().join("CLASSIC");
    let game_root = temp.path().join("Fallout4");
    std::fs::create_dir_all(&install_root).unwrap();
    std::fs::create_dir_all(&game_root).unwrap();

    let game_root_yaml = game_root.to_string_lossy().replace('\\', "/");
    std::fs::write(
        install_root.join("CLASSIC Settings.yaml"),
        format!(
            "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Game Folder Path: '{game_root_yaml}'\n"
        ),
    )
    .unwrap();

    *OPENED.lock().unwrap() = None;
    let mut app = App::new_with_settings_root(&install_root, None);
    app.set_folder_opener(record);

    app.open_backups_folder();

    let expected = game_root.join("CLASSIC_Backups");
    assert!(
        expected.is_dir(),
        "game CLASSIC_Backups should be created on demand"
    );
    assert_eq!(OPENED.lock().unwrap().as_deref(), Some(expected.as_path()));
    assert_eq!(app.scan_status, "Opened CLASSIC backups folder");
}

#[test]
fn open_backups_folder_falls_back_to_existing_installation_backup_without_creating_classic_backups()
{
    static OPENED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    fn record(path: &Path) -> Result<(), String> {
        *OPENED.lock().unwrap() = Some(path.to_path_buf());
        Ok(())
    }

    let temp = tempfile::tempdir().unwrap();
    let install_root = temp.path().join("CLASSIC");
    let existing_backup = install_root.join("CLASSIC Backup");
    std::fs::create_dir_all(&existing_backup).unwrap();

    *OPENED.lock().unwrap() = None;
    let mut app = App::new_with_settings_root(&install_root, None);
    app.set_folder_opener(record);

    app.open_backups_folder();

    assert_eq!(
        OPENED.lock().unwrap().as_deref(),
        Some(existing_backup.as_path())
    );
    assert!(
        !install_root.join("CLASSIC_Backups").exists(),
        "must never create <Installation Root>/CLASSIC_Backups"
    );
}

#[test]
fn open_backups_folder_prompts_when_game_root_missing_and_no_install_backup_exists() {
    static OPENED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    fn record(path: &Path) -> Result<(), String> {
        *OPENED.lock().unwrap() = Some(path.to_path_buf());
        Ok(())
    }

    let temp = tempfile::tempdir().unwrap();
    let install_root = temp.path().join("CLASSIC");
    std::fs::create_dir_all(&install_root).unwrap();

    *OPENED.lock().unwrap() = None;
    let mut app = App::new_with_settings_root(&install_root, None);
    app.set_folder_opener(record);

    app.open_backups_folder();

    assert_eq!(*OPENED.lock().unwrap(), None);
    assert!(app.scan_status.contains("Game Folder"));
    assert!(
        !install_root.join("CLASSIC_Backups").exists(),
        "must never create <Installation Root>/CLASSIC_Backups"
    );
}

#[test]
fn backup_create_rejects_unset_game_root_and_never_targets_installation_root() {
    let temp = tempfile::tempdir().unwrap();
    let install_root = temp.path().join("CLASSIC");
    std::fs::create_dir_all(&install_root).unwrap();
    // Place an XSE-like file inside Installation Root to prove it is never backed up.
    std::fs::write(install_root.join("f4se_loader.exe"), b"decoy").unwrap();

    let mut app = App::new_with_settings_root(&install_root, None);
    app.backup_create_selected();

    assert!(app.scan_status.contains("Game Folder"));
    assert!(
        !install_root.join("CLASSIC_Backups").exists(),
        "backup must never write <Installation Root>/CLASSIC_Backups when game_root is unset"
    );
}

#[test]
fn open_help_overlay_loads_help_popup_main_from_installed_yaml_data() {
    let temp = tempfile::tempdir().unwrap();
    let databases = temp.path().join("CLASSIC Data").join("databases");
    std::fs::create_dir_all(&databases).unwrap();
    std::fs::write(
        databases.join("CLASSIC Main.yaml"),
        "schema_version: \"2.0\"\nCLASSIC_Info:\n  version: \"9.1.0\"\nCLASSIC_Interface:\n  help_popup_main: |\n    HELP BODY FROM CORE\n",
    )
    .unwrap();

    let mut app = App::new_with_settings_root(temp.path(), None);
    app.open_help_overlay();
    assert_eq!(app.active_overlay, Some(Overlay::Help));

    let message = get_runtime()
        .block_on(async { tokio::time::timeout(Duration::from_secs(5), app.async_rx.recv()).await })
        .expect("help popup load should complete promptly")
        .expect("help popup channel should deliver a message");
    app.handle_async_message(message);

    let loaded = app
        .help_popup_main
        .as_deref()
        .expect("help_popup_main should be populated from Installed YAML Data");
    assert!(!loaded.trim().is_empty());
    assert!(app.help_overlay_text().contains(loaded));
}

#[test]
fn open_help_overlay_preserves_shortcuts_fallback_when_help_text_is_unavailable() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = App::new_with_settings_root(temp.path(), None);
    app.open_help_overlay();
    assert_eq!(app.active_overlay, Some(Overlay::Help));

    app.handle_async_message(AsyncMessage::HelpPopupLoaded(None));
    assert!(app.help_popup_main.is_none());
    let text = app.help_overlay_text();
    assert!(text.contains("F5: Crash Scan"));
    assert!(text.contains("Esc: Close"));
}

#[test]
fn results_loads_windows_1252_report_with_encoding_detection() {
    let root = tempfile::tempdir().unwrap();
    let crash_logs = root.path().join("Crash Logs");
    std::fs::create_dir_all(&crash_logs).unwrap();
    std::fs::write(
        crash_logs.join("crash-2025-05-01-12-00-00-AUTOSCAN.md"),
        b"# Report \x97 caf\xe9",
    )
    .unwrap();

    let mut app = App::new_with_settings_root(root.path(), None);
    app.refresh_results_reports();

    assert_eq!(app.results.catalog.entries().len(), 1);
    assert_eq!(
        app.results.catalog.entries()[0]
            .display_timestamp
            .as_deref(),
        Some("2025-05-01 12:00:00")
    );
    assert_eq!(app.results.selected_report_content, "# Report — café");
}

#[test]
fn start_game_files_scan_writes_report_and_opens_game_setup_overlay_without_polluting_results() {
    let (root, mut app) = app_with_settings_yaml(
        "schema_version: \"1.0\"\nUI:\n  preferences:\n    auto_switch_after_scan: true\n",
    );

    app.start_game_files_scan();
    assert!(app.scan_in_progress);

    let message = get_runtime()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(10), app.async_rx.recv()).await
        })
        .expect("game files scan should finish promptly")
        .expect("game files scan channel should deliver a result");
    app.handle_async_message(message);

    assert!(!app.scan_in_progress);
    assert_eq!(app.active_overlay, Some(Overlay::GameSetupReport));
    assert_ne!(app.active_tab, TabIndex::Results);
    app.refresh_results_reports_with_status(false);
    assert!(
        app.results.catalog.entries().is_empty(),
        "Game Setup Reports must never appear in the Autoscan Report Catalog"
    );
    let display = app
        .game_setup_report_overlay
        .as_ref()
        .expect("Game Setup completion Display Content should populate overlay");
    assert_eq!(app.scan_status, display.headline);
    assert!(
        app.scan_status.starts_with("Game Setup scan completed:"),
        "unexpected status: {}",
        app.scan_status
    );
    assert!(display.report_written);
    let filename = display
        .report_filename
        .as_deref()
        .expect("report filename populated");
    assert!(filename.starts_with("GameFiles-"));
    assert!(filename.ends_with(".md"));
    assert!(!filename.ends_with("-AUTOSCAN.md"));
    let saved_path = display.report_path.as_ref().expect("report path populated");
    assert!(saved_path.starts_with(root.path().join("Game Setup Reports")));
    // Saved Markdown file retains its `# Game Files Scan Report` header while in-app overlay
    // renders unified `intake.rendered_report` (`display.report_body`).
    let on_disk = std::fs::read_to_string(saved_path).expect("saved report readable");
    assert!(on_disk.starts_with("# Game Files Scan Report\n\n"));
    assert!(display.report_body.contains("Game Setup Intake:"));
    assert!(!display.report_body.starts_with("# Game Files Scan Report"));
}

#[test]
fn start_game_files_scan_preserves_display_content_and_opens_overlay_on_write_failure() {
    let (root, mut app) = app_with_settings_yaml(
        "schema_version: \"1.0\"\nUI:\n  preferences:\n    auto_switch_after_scan: false\n",
    );
    // Block `<root>/Game Setup Reports` directory creation with a regular file.
    std::fs::write(root.path().join("Game Setup Reports"), b"blocker").unwrap();

    app.start_game_files_scan();
    let message = get_runtime()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(10), app.async_rx.recv()).await
        })
        .expect("game files scan should finish promptly")
        .expect("game files scan channel should deliver a result");
    app.handle_async_message(message);

    assert!(!app.scan_in_progress);
    assert_eq!(app.active_overlay, Some(Overlay::GameSetupReport));
    let display = app
        .game_setup_report_overlay
        .as_ref()
        .expect("Game Setup completion Display Content must be retained on write failure");
    assert!(!display.report_written);
    assert_eq!(display.severity, GameSetupDisplaySeverity::Warning);
    assert!(display.write_error.is_some());
    assert_eq!(app.scan_status, display.headline);
    assert!(app.scan_status.ends_with(" — report not saved"));
    assert_eq!(app.scan_status_severity(), Some(DisplaySeverity::Warning));
    assert!(display.total_checks > 0);
    assert!(display.report_body.contains("Game Setup Intake:"));

    // Render the overlay into a TestBackend and verify core summary lines + report_body appear.
    let backend = ratatui::backend::TestBackend::new(110, 32);
    let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| app.render(frame))
        .expect("overlay should render");
    let rendered: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(rendered.contains("Game Setup scan completed:"));
    assert!(rendered.contains("Could not save report:"));
    assert!(rendered.contains("Game Setup Intake:"));
}

#[test]
fn game_files_scan_fatal_error_sets_failure_severity_headline_and_opens_overlay() {
    let (_root, mut app) = app_with_settings_yaml("schema_version: \"1.0\"\n");
    let fatal_display = GameSetupScanDisplayContent {
        severity: GameSetupDisplaySeverity::Failure,
        status: classic_scangame_core::GameSetupIntakeStatus::FatalError,
        status_label: "fatal error",
        requires_attention: true,
        total_checks: 0,
        passed_checks: 0,
        warning_checks: 0,
        failed_checks: 0,
        action_required_checks: 0,
        skipped_checks: 0,
        unsupported_checks: 0,
        headline: "Game Setup scan failed: worker panicked".to_string(),
        detail_lines: vec![
            "Status: fatal error".to_string(),
            "Checks: 0 total (0 passed, 0 warnings, 0 failed)".to_string(),
            "Could not save report: worker panicked".to_string(),
        ],
        report_written: false,
        report_path: None,
        report_filename: None,
        write_error: Some("worker panicked".to_string()),
        report_body: "Game Setup Intake: Fallout4 (fatal_error)\n".to_string(),
    };

    app.handle_async_message(AsyncMessage::GameFilesScanFinished(Box::new(
        fatal_display.clone(),
    )));

    assert!(!app.scan_in_progress);
    assert_eq!(app.scan_progress, 0.0);
    assert_eq!(app.scan_status, fatal_display.headline);
    assert_eq!(app.scan_status_severity(), Some(DisplaySeverity::Failure));
    assert_eq!(app.active_overlay, Some(Overlay::GameSetupReport));
    assert_eq!(app.game_setup_report_overlay.as_ref(), Some(&fatal_display));
}

#[test]
fn start_game_files_scan_lists_non_compliant_unpacked_dds_and_ba2_dx10_textures_in_report() {
    use classic_scangame_core::test_support::{
        SyntheticBa2Entry, build_ba2_dx10, build_dds_header,
    };

    let root = tempfile::tempdir().expect("temp dir");
    let game_dir = root.path().join("StarfieldGame");
    let docs_dir = root.path().join("StarfieldDocs");
    let textures_dir = game_dir.join("Data").join("Textures").join("armor");
    std::fs::create_dir_all(&textures_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::write(game_dir.join("Starfield.exe"), b"stub").unwrap();
    std::fs::write(
        textures_dir.join("valid_rect.dds"),
        build_dds_header(1024, 512, false),
    )
    .unwrap();
    std::fs::write(
        textures_dir.join("bad_width.dds"),
        build_dds_header(1023, 512, false),
    )
    .unwrap();
    std::fs::write(
        game_dir.join("Data").join("Pack - Textures.ba2"),
        build_ba2_dx10(
            1,
            &[
                SyntheticBa2Entry {
                    name: r"textures\pack\ok_square.dds",
                    width: 1024,
                    height: 1024,
                    chunk_count: 1,
                },
                SyntheticBa2Entry {
                    name: r"textures\pack\bad_mod2.dds",
                    width: 1022,
                    height: 512,
                    chunk_count: 1,
                },
            ],
            true,
        ),
    )
    .unwrap();

    let settings_yaml = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Managed Game: Starfield\n",
            "  Game Version: Original\n",
            "  Game Folder Path: '{}'\n",
            "  Game EXE Path: '{}'\n",
            "  Documents Folder Path: '{}'\n",
            "UI:\n",
            "  preferences:\n",
            "    auto_switch_after_scan: false\n",
        ),
        game_dir.display(),
        game_dir.join("Starfield.exe").display(),
        docs_dir.display(),
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    let mut app = App::new_with_settings_root(root.path(), None);
    app.start_game_files_scan();

    let message = get_runtime()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(10), app.async_rx.recv()).await
        })
        .expect("game files scan should finish promptly")
        .expect("game files scan channel should deliver a result");
    app.handle_async_message(message);

    assert!(!app.scan_in_progress);
    assert!(
        app.scan_status.contains("(issues found)"),
        "expected issues-found status, got: {}",
        app.scan_status
    );
    assert_eq!(app.active_overlay, Some(Overlay::GameSetupReport));
    assert!(app.results.catalog.entries().is_empty());
    let content = &app
        .game_setup_report_overlay
        .as_ref()
        .expect("Game Setup Report overlay populated")
        .report_body;
    assert!(content.contains("[failed] texture_dimensions:"));
    assert!(content.contains("Data/Textures/armor/bad_width.dds (1023x512"));
    assert!(content.contains("Data/Pack - Textures.ba2 :: textures/pack/bad_mod2.dds (1022x512"));
    assert!(!content.contains("valid_rect.dds"));
    assert!(!content.contains("ok_square.dds"));
}

#[test]
fn papyrus_monitor_resolves_documents_folder_and_streams_immediate_waiting_then_attached() {
    let root = tempfile::tempdir().expect("temp dir");
    let docs_dir = root.path().join("MyDocs");
    std::fs::create_dir_all(&docs_dir).unwrap();
    let expected_log = docs_dir.join("Logs").join("Script").join("Papyrus.0.log");

    let settings_yaml = format!(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Documents Folder Path: '{}'\n",
        docs_dir.display()
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    let mut app = App::new_with_settings_root(root.path(), None);
    app.toggle_papyrus();

    assert_eq!(app.active_overlay, Some(Overlay::PapyrusMonitor));
    assert!(app.is_papyrus_polling());
    assert_eq!(app.papyrus_monitor_path(), Some(expected_log.as_path()));

    // Immediate first tick emits Waiting well before the 1 s interval.
    let first = get_runtime()
        .block_on(async {
            tokio::time::timeout(Duration::from_millis(500), app.async_rx.recv()).await
        })
        .expect("immediate first poll tick should deliver Waiting")
        .expect("channel should stay open");
    app.handle_async_message(first);
    assert_eq!(app.papyrus_monitor_status(), &PapyrusMonitorStatus::Waiting);

    // Creating Papyrus.0.log after waiting triggers auto-attach from byte 0 on the next tick.
    std::fs::create_dir_all(expected_log.parent().unwrap()).unwrap();
    std::fs::write(
        &expected_log,
        concat!(
            "[01/01/2026 - 12:00:00AM] Dumping Stacks\n",
            "[01/01/2026 - 12:00:01AM] Dumping Stack 1\n",
            "[01/01/2026 - 12:00:02AM] Dumping Stack 2\n",
            "[01/01/2026 - 12:00:03AM] warning: minor issue\n",
            "[01/01/2026 - 12:00:04AM] error: script fault\n",
        ),
    )
    .unwrap();

    let second = get_runtime()
        .block_on(async { tokio::time::timeout(Duration::from_secs(3), app.async_rx.recv()).await })
        .expect("next 1 s tick should attach to newly created Papyrus.0.log")
        .expect("channel should stay open");
    app.handle_async_message(second);

    assert_eq!(
        app.papyrus_monitor_status(),
        &PapyrusMonitorStatus::Monitoring
    );
    assert_eq!(app.papyrus_monitor_stats().dumps, 1);
    assert_eq!(app.papyrus_monitor_stats().stacks, 2);
    assert_eq!(app.papyrus_monitor_stats().warnings, 1);
    assert_eq!(app.papyrus_monitor_stats().errors, 1);
    assert_eq!(app.papyrus_monitor_stats().lines_processed, 5);
    assert!((app.papyrus_monitor_stats().dumps_to_stacks_ratio() - 0.5).abs() < 1e-9);

    app.close_overlay();
}

#[test]
fn papyrus_monitor_explicit_path_wins_handles_rotation_waiting_error_and_ignores_stale_session() {
    let root = tempfile::tempdir().expect("temp dir");
    let docs_dir = root.path().join("MyDocs");
    let explicit_log = root.path().join("CustomLogs").join("Papyrus.0.log");
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::create_dir_all(explicit_log.parent().unwrap()).unwrap();
    std::fs::write(&explicit_log, "[01/01/2026] existing line\n").unwrap();

    let settings_yaml = format!(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Documents Folder Path: '{}'\n  Papyrus Log Path: '{}'\n",
        docs_dir.display(),
        explicit_log.display()
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    let mut app = App::new_with_settings_root(root.path(), None);
    app.open_papyrus_monitor();
    assert_eq!(app.papyrus_monitor_path(), Some(explicit_log.as_path()));
    let session_id = app
        .papyrus_monitor_session_id()
        .expect("configured session should have an ID");

    // Immediate first tick attaches at EOF of pre-existing log.
    let first = get_runtime()
        .block_on(async {
            tokio::time::timeout(Duration::from_millis(500), app.async_rx.recv()).await
        })
        .expect("immediate first tick should deliver Attached")
        .expect("channel should stay open");
    app.handle_async_message(first);
    assert_eq!(
        app.papyrus_monitor_status(),
        &PapyrusMonitorStatus::Monitoring
    );

    // Live update sets counters.
    let updated_stats = PapyrusStats {
        dumps: 3,
        stacks: 6,
        warnings: 2,
        errors: 1,
        last_modified: None,
        lines_processed: 12,
    };
    app.handle_async_message(AsyncMessage::PapyrusPollEvent {
        session_id,
        event: PapyrusPollEvent::Updated {
            stats: updated_stats.clone(),
        },
    });
    assert_eq!(
        app.papyrus_monitor_status(),
        &PapyrusMonitorStatus::Monitoring
    );
    assert_eq!(app.papyrus_monitor_stats(), &updated_stats);

    // Stale event from a different session ID is completely ignored.
    app.handle_async_message(AsyncMessage::PapyrusPollEvent {
        session_id: session_id.wrapping_sub(1),
        event: PapyrusPollEvent::Waiting,
    });
    assert_eq!(
        app.papyrus_monitor_status(),
        &PapyrusMonitorStatus::Monitoring
    );
    assert_eq!(app.papyrus_monitor_stats(), &updated_stats);

    // Rotation resets counters to the rotated snapshot and sets Rotated status.
    let rotated_stats = PapyrusStats {
        dumps: 0,
        stacks: 1,
        warnings: 0,
        errors: 0,
        last_modified: None,
        lines_processed: 1,
    };
    app.handle_async_message(AsyncMessage::PapyrusPollEvent {
        session_id,
        event: PapyrusPollEvent::Rotated {
            stats: rotated_stats.clone(),
        },
    });
    assert_eq!(app.papyrus_monitor_status(), &PapyrusMonitorStatus::Rotated);
    assert_eq!(app.papyrus_monitor_stats(), &rotated_stats);

    // Non-fatal ReadError surfaces the message while preserving counters.
    app.handle_async_message(AsyncMessage::PapyrusPollEvent {
        session_id,
        event: PapyrusPollEvent::ReadError("access denied".to_string()),
    });
    assert_eq!(
        app.papyrus_monitor_status(),
        &PapyrusMonitorStatus::Error("access denied".to_string())
    );
    assert_eq!(app.papyrus_monitor_stats(), &rotated_stats);

    // Returning to Waiting resets counters back to zero.
    app.handle_async_message(AsyncMessage::PapyrusPollEvent {
        session_id,
        event: PapyrusPollEvent::Waiting,
    });
    assert_eq!(app.papyrus_monitor_status(), &PapyrusMonitorStatus::Waiting);
    assert_eq!(app.papyrus_monitor_stats(), &PapyrusStats::default());

    app.close_overlay();
}

#[test]
fn dropping_app_immediately_cancels_active_papyrus_polling_task() {
    let root = tempfile::tempdir().expect("temp dir");
    let log_path = root.path().join("Logs").join("Papyrus.0.log");
    std::fs::create_dir_all(log_path.parent().unwrap()).unwrap();
    std::fs::write(&log_path, "[01/01/2026] init\n").unwrap();

    let settings_yaml = format!(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Papyrus Log Path: '{}'\n",
        log_path.display()
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    let mut app = App::new_with_settings_root(root.path(), None);
    app.open_papyrus_monitor();
    assert!(app.is_papyrus_polling());

    // Wait for the immediate first tick so the polling task is confirmed running and now parked on
    // its 1 s interval.
    let _first = get_runtime()
        .block_on(async {
            tokio::time::timeout(Duration::from_millis(500), app.async_rx.recv()).await
        })
        .expect("immediate tick should arrive")
        .expect("channel should stay open");

    // Extract the real receiver before dropping `App`. Once `App` drops, its own `async_tx` is
    // dropped and ONLY the polling task holds a sender clone; `Drop` must cancel/abort that task
    // immediately so the channel closes well before the 1 s poll interval.
    let (_dummy_tx, dummy_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut observed_rx = std::mem::replace(&mut app.async_rx, dummy_rx);
    drop(app);

    let closed = get_runtime()
        .block_on(async {
            tokio::time::timeout(Duration::from_millis(300), observed_rx.recv()).await
        })
        .expect("polling task must stop promptly on Drop instead of waiting for the 1 s tick");
    assert!(
        closed.is_none(),
        "no further messages should be delivered after App drops"
    );
}

/// Builds a test `App` with one rendered Markdown link in the Results viewer.
fn app_with_single_results_link(url: &str) -> App {
    let mut app = App::new_for_testing();
    app.active_tab = TabIndex::Results;
    app.results.rendered_lines = vec![ratatui::text::Line::from("link")];
    app.results.total_lines = 1;
    app.results.rendered_links = vec![crate::results_markdown::MarkdownLink {
        index: 0,
        line_index: 0,
        start_col: 0,
        end_col: 4,
        url: url.to_string(),
        label: "link".to_string(),
    }];
    app
}

/// Recorded `url_opener` and `folder_opener` invocations captured on the current test thread.
#[derive(Default)]
struct LinkOpenerSpyCalls {
    urls: Vec<String>,
    folders: Vec<PathBuf>,
}

thread_local! {
    static LINK_OPENER_SPY: std::cell::RefCell<LinkOpenerSpyCalls> =
        std::cell::RefCell::new(LinkOpenerSpyCalls::default());
}

fn record_url_call(url: &str) -> Result<(), String> {
    LINK_OPENER_SPY.with(|spy| spy.borrow_mut().urls.push(url.to_string()));
    Ok(())
}

fn record_folder_call(path: &Path) -> Result<(), String> {
    LINK_OPENER_SPY.with(|spy| spy.borrow_mut().folders.push(path.to_path_buf()));
    Ok(())
}

/// Builds a test `App` with one rendered Markdown link wired to the thread-local opener spy,
/// clearing any previously recorded calls on the current thread.
fn app_with_spied_results_link(url: &str) -> App {
    LINK_OPENER_SPY.with(|spy| {
        let mut spy = spy.borrow_mut();
        spy.urls.clear();
        spy.folders.clear();
    });
    let mut app = app_with_single_results_link(url);
    app.set_url_opener(record_url_call);
    app.set_folder_opener(record_folder_call);
    app
}

/// Takes the `(url_calls, folder_calls)` captured by the thread-local opener spy.
fn take_spied_link_calls() -> (Vec<String>, Vec<PathBuf>) {
    LINK_OPENER_SPY.with(|spy| {
        let mut spy = spy.borrow_mut();
        (
            std::mem::take(&mut spy.urls),
            std::mem::take(&mut spy.folders),
        )
    })
}

/// Verifies that `results_open_link_index` classifies and canonicalizes `https:` links
/// before routing them to `url_opener`, leaving `folder_opener` uncalled.
#[test]
fn results_open_link_index_routes_canonical_https_to_url_opener() {
    let mut app = app_with_spied_results_link("  HTTPS://Example.COM/Fallout4/Guide  ");

    app.results_open_link_index(0);

    let (opened_urls, opened_paths) = take_spied_link_calls();
    assert_eq!(
        opened_urls,
        vec!["https://example.com/Fallout4/Guide".to_string()]
    );
    assert!(opened_paths.is_empty());
    assert_eq!(
        app.scan_status,
        "Opened link: https://example.com/Fallout4/Guide"
    );
}

/// Verifies that a `url_opener` error on a valid `https:` link is reported in `scan_status`.
#[test]
fn results_open_link_index_reports_url_opener_failure() {
    fn fail_url(_url: &str) -> Result<(), String> {
        Err("browser unavailable".to_string())
    }

    let mut app = app_with_single_results_link("https://www.nexusmods.com/fallout4");
    app.set_url_opener(fail_url);

    app.results_open_link_index(0);

    assert_eq!(app.scan_status, "Failed to open link: browser unavailable");
}

/// Verifies that unsafe schemes, malformed `file:` URIs, root-only `file:///`, empty strings,
/// and relative paths invoke neither opener and surface the rejection reason in `scan_status`.
#[test]
fn results_open_link_index_rejects_unsafe_and_malformed_links() {
    let cases: &[(&str, &str)] = &[
        ("http://example.com/guide", "Unsupported link scheme `http`"),
        (
            "ftp://example.com/archive.zip",
            "Unsupported link scheme `ftp`",
        ),
        (
            "javascript:alert(1)",
            "Unsupported link scheme `javascript`",
        ),
        (
            "mailto:support@example.com",
            "Unsupported link scheme `mailto`",
        ),
        (
            "ms-msdt:/id%20PCWDiagnostic",
            "Unsupported link scheme `ms-msdt`",
        ),
        (
            "data:text/html,<h1>x</h1>",
            "Unsupported link scheme `data`",
        ),
        ("file://", "Invalid file: URI path"),
        ("file:///", "Invalid file: URI path"),
        ("relative/path/report.md", "Invalid link URL"),
        ("   ", "Refused to open empty link"),
    ];

    for (raw_uri, expected_fragment) in cases {
        let mut app = app_with_spied_results_link(raw_uri);

        app.results_open_link_index(0);

        let (url_calls, folder_calls) = take_spied_link_calls();
        assert!(
            url_calls.is_empty(),
            "url_opener must not be called for rejected URI `{raw_uri}`"
        );
        assert!(
            folder_calls.is_empty(),
            "folder_opener must not be called for rejected URI `{raw_uri}`"
        );
        assert!(
            app.scan_status.contains(expected_fragment),
            "expected scan_status for `{raw_uri}` to contain `{expected_fragment}`, got: `{}`",
            app.scan_status
        );
    }
}

/// Encodes a local filesystem path as a percent-encoded `file:///` URI for link-routing tests.
fn path_to_file_uri(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(normalized.len() + 16);
    encoded.push_str("file://");
    if !normalized.starts_with('/') {
        encoded.push('/');
    }
    for byte in normalized.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                encoded.push(*byte as char);
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(&mut encoded, "%{byte:02X}");
            }
        }
    }
    encoded
}

/// Verifies that an existing `file:` link (including percent-encoded spaces) is decoded and
/// routed to `folder_opener` without calling `url_opener`.
#[test]
fn results_open_link_index_routes_existing_file_link_to_folder_opener() {
    let temp = tempfile::tempdir().unwrap();
    let logs_dir = temp.path().join("Fallout 4 Logs");
    std::fs::create_dir_all(&logs_dir).unwrap();
    let report_file = logs_dir.join("crash report-AUTOSCAN.md");
    std::fs::write(&report_file, "# Crash Report").unwrap();

    let uri = path_to_file_uri(&report_file);
    let mut app = app_with_spied_results_link(&uri);

    app.results_open_link_index(0);

    let (url_calls, folder_calls) = take_spied_link_calls();
    assert!(url_calls.is_empty());
    assert_eq!(folder_calls, vec![report_file.clone()]);
    assert_eq!(
        app.scan_status,
        format!("Opened file: {}", report_file.display())
    );
}

/// Verifies that a missing `file:` target whose parent directory exists falls back to opening
/// the parent directory via `folder_opener` and reports the fallback in `scan_status`.
#[test]
fn results_open_link_index_falls_back_to_existing_parent_for_missing_file_link() {
    let temp = tempfile::tempdir().unwrap();
    let parent_dir = temp.path().join("Crash Logs");
    std::fs::create_dir_all(&parent_dir).unwrap();
    let missing_file = parent_dir.join("deleted-report-AUTOSCAN.md");

    let uri = path_to_file_uri(&missing_file);
    let mut app = app_with_spied_results_link(&uri);

    app.results_open_link_index(0);

    let (url_calls, folder_calls) = take_spied_link_calls();
    assert!(url_calls.is_empty());
    assert_eq!(folder_calls, vec![parent_dir.clone()]);
    assert_eq!(
        app.scan_status,
        format!(
            "Target \"deleted-report-AUTOSCAN.md\" not found — opened parent folder: {}",
            parent_dir.display()
        )
    );
}

/// Verifies that a missing `file:` target whose parent directory also does not exist invokes
/// neither opener and reports a clear missing-path error in `scan_status`.
#[test]
fn results_open_link_index_reports_missing_path_when_target_and_parent_are_absent() {
    let temp = tempfile::tempdir().unwrap();
    let missing_file = temp
        .path()
        .join("nonexistent-dir")
        .join("missing-report-AUTOSCAN.md");

    let uri = path_to_file_uri(&missing_file);
    let mut app = app_with_spied_results_link(&uri);

    app.results_open_link_index(0);

    let (url_calls, folder_calls) = take_spied_link_calls();
    assert!(url_calls.is_empty());
    assert!(folder_calls.is_empty());
    assert_eq!(
        app.scan_status,
        format!("Path does not exist: `{}`", missing_file.display())
    );
}

/// Verifies that a `folder_opener` failure on a `file:` link (direct target or parent fallback)
/// surfaces a clear error in `scan_status`.
#[test]
fn results_open_link_index_reports_folder_opener_failure_for_file_links() {
    fn fail_folder(_path: &Path) -> Result<(), String> {
        Err("shell denied".to_string())
    }

    let temp = tempfile::tempdir().unwrap();
    let existing_file = temp.path().join("report.md");
    std::fs::write(&existing_file, "# Report").unwrap();

    let mut app = app_with_single_results_link(&path_to_file_uri(&existing_file));
    app.set_folder_opener(fail_folder);
    app.results_open_link_index(0);
    assert_eq!(
        app.scan_status,
        format!("Failed to open `{}`: shell denied", existing_file.display())
    );

    let missing_file = temp.path().join("absent.md");
    let mut app_fallback = app_with_single_results_link(&path_to_file_uri(&missing_file));
    app_fallback.set_folder_opener(fail_folder);
    app_fallback.results_open_link_index(0);
    assert_eq!(
        app_fallback.scan_status,
        format!(
            "Failed to open parent folder `{}`: shell denied",
            temp.path().display()
        )
    );
}

/// Verifies that `open_url_default` rejects non-HTTPS, hostless, empty, and malformed inputs
/// via `classic_web_core::validate_https_url` before ever invoking `open::that`.
#[test]
fn open_url_default_rejects_non_https_and_malformed_inputs_before_open() {
    let cases: &[(&str, &str)] = &[
        ("http://example.com", "Unsupported link scheme `http`"),
        (
            "ftp://example.com/file.zip",
            "Unsupported link scheme `ftp`",
        ),
        (
            "javascript:alert(1)",
            "Unsupported link scheme `javascript`",
        ),
        (
            "mailto:user@example.com",
            "Unsupported link scheme `mailto`",
        ),
        (
            "ms-msdt:/id%20PCWDiagnostic",
            "Unsupported link scheme `ms-msdt`",
        ),
        ("data:text/plain,hello", "Unsupported link scheme `data`"),
        (
            "file:///C:/Windows/System32/calc.exe",
            "Unsupported link scheme `file`",
        ),
        ("   ", "Refused to open empty link"),
        ("relative/path.html", "Invalid link URL"),
        ("https://", "Invalid link URL"),
        ("https://:8080/path", "Invalid link URL"),
        ("://missing-scheme", "Invalid link URL"),
    ];

    for (raw_url, expected_fragment) in cases {
        let error = open_url_default(raw_url)
            .expect_err(&format!("open_url_default must reject `{raw_url}`"));
        assert!(
            error.contains(expected_fragment),
            "expected error for `{raw_url}` to contain `{expected_fragment}`, got: `{error}`"
        );
    }
}

#[test]
fn startup_log_entries_emit_info_and_warning_via_tracing() {
    use classic_user_settings_core::{
        AutomaticBootstrapOutcome, AutomaticMigrationOutcome, MigrationPlanningOutcome, Revision,
        UserSettings,
    };
    use std::io;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct SharedBuf(Arc<Mutex<Vec<u8>>>);

    struct GuardWriter(Arc<Mutex<Vec<u8>>>);

    impl io::Write for GuardWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedBuf {
        type Writer = GuardWriter;

        fn make_writer(&'a self) -> Self::Writer {
            GuardWriter(Arc::clone(&self.0))
        }
    }

    let older_root = tempfile::tempdir().unwrap();
    std::fs::write(
        older_root.path().join("CLASSIC Settings.yaml"),
        "schema_version: \"0.5\"\nCLASSIC_Settings:\n  FCX Mode: true\n",
    )
    .unwrap();
    let MigrationPlanningOutcome::Unsupported(diagnostics) =
        UserSettings::open(older_root.path()).plan_migration()
    else {
        panic!("older schema must produce Unsupported diagnostics");
    };

    let buffer = SharedBuf::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(buffer.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();

    tracing::subscriber::with_default(subscriber, || {
        super::log_startup_entries(
            &AutomaticBootstrapOutcome::Bootstrapped {
                revision: Revision::Missing,
            }
            .startup_log_entries(),
        );
        super::log_startup_entries(
            &AutomaticMigrationOutcome::Unavailable(diagnostics).startup_log_entries(),
        );
        super::log_startup_entries(
            &AutomaticMigrationOutcome::Unavailable(Vec::new()).startup_log_entries(),
        );
    });

    let captured = String::from_utf8(buffer.0.lock().unwrap().clone()).expect("utf8 logs");
    assert!(
        captured.contains("INFO")
            && captured
                .contains("Silent Startup Bootstrap created canonical CLASSIC Settings.yaml"),
        "expected Bootstrapped to log at INFO: {captured}"
    );
    assert!(
        captured.contains("WARN")
            && captured
                .contains("User Settings migration unavailable [unsupported_schema_version_gap]:"),
        "expected Unavailable [code]: message diagnostic at WARN: {captured}"
    );
    assert!(
        captured.contains("WARN")
            && captured.contains("User Settings migration unavailable; continuing read-only"),
        "expected empty Unavailable fallback at WARN: {captured}"
    );
}

#[test]
fn tab_index_bounds_and_game_setup_severity_mapping_stay_single_sourced() {
    assert_eq!(
        TabIndex::NAMES.len(),
        usize::from(classic_user_settings_core::TUI_ACTIVE_TAB_MAX) + 1
    );
    assert_eq!(TabIndex::from_index(0), TabIndex::MainOptions);
    assert_eq!(TabIndex::from_index(1), TabIndex::FileBackup);
    assert_eq!(TabIndex::from_index(2), TabIndex::Articles);
    assert_eq!(
        TabIndex::from_index(usize::from(classic_user_settings_core::TUI_ACTIVE_TAB_MAX)),
        TabIndex::Results
    );
    assert_eq!(
        TabIndex::from_index(usize::from(classic_user_settings_core::TUI_ACTIVE_TAB_MAX) + 1),
        TabIndex::MainOptions
    );

    for severity in [
        GameSetupDisplaySeverity::Info,
        GameSetupDisplaySeverity::Notice,
        GameSetupDisplaySeverity::Warning,
        GameSetupDisplaySeverity::Failure,
        GameSetupDisplaySeverity::Success,
    ] {
        assert_eq!(
            crate::theme::game_setup_severity_color(severity),
            crate::theme::severity_color(crate::theme::game_setup_to_display_severity(severity))
        );
    }
}
