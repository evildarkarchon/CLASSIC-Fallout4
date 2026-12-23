use std::fs;
use std::path::PathBuf;

use classic_shared_core::GameId;
use classic_user_settings_core::{
    DocumentClassification, GameVersionSelection, UpdateSource, UserSettings, UserSettingsUpdate,
    UserSettingsUpdatePreview, prepare_interactive_startup,
};
use iced::window;
use tempfile::TempDir;

use crate::shell::modals::{ActiveModal, PendingSettingsLeave};
use crate::shell::signal::{SettingsSection, SettingsUpdateSource, ShellSignal};
use crate::shell::state::{Workspace, is_iced_state_persist_eligible};
use crate::shell::workflow::commit_user_settings_update_blocking;

use super::*;

fn bootstrapped_settings() -> (TempDir, UserSettings) {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;
    (temp, settings)
}

fn ctx<'a>(temp: &'a TempDir, settings: &'a UserSettings) -> SettingsContext<'a> {
    SettingsContext {
        classic_root: temp.path(),
        settings,
        main_window_id: Some(window::Id::unique()),
    }
}

#[test]
fn field_edit_funnel_maintains_invariants_clears_status_and_derives_dirty() {
    let (temp, settings) = bootstrapped_settings();
    let crash_logs = temp.path().join("Crash Logs");
    fs::create_dir_all(&crash_logs).expect("create Crash Logs");

    let mut ws = SettingsWorkspace::from_settings(&settings);
    ws.save_status_message = Some("Settings saved.".to_string());
    assert!(!ws.is_dirty());

    // Boolean edit clears save_status_message and derives is_dirty() == true.
    let _ = ws.reduce(
        Message::Edit(FieldEdit::FcxMode(true)),
        ctx(&temp, &settings),
    );
    assert!(ws.is_dirty());
    assert!(ws.save_status_message.is_none());

    // Reverting back to baseline automatically derives is_dirty() == false (no manual sync).
    let _ = ws.reduce(
        Message::Edit(FieldEdit::FcxMode(false)),
        ctx(&temp, &settings),
    );
    assert!(!ws.is_dirty());

    // MaxConcurrentScans clamps to MAX_CONCURRENT_SCANS_MAX.
    let _ = ws.reduce(
        Message::Edit(FieldEdit::MaxConcurrentScans(999)),
        ctx(&temp, &settings),
    );
    assert_eq!(ws.draft.max_concurrent_scans, MAX_CONCURRENT_SCANS_MAX);

    // Inline validation runs automatically on UnsolvedLogsDestination & CustomScanFolder edits.
    let _ = ws.reduce(
        Message::Edit(FieldEdit::UnsolvedLogsDestination(
            "relative/unsolved".to_string(),
        )),
        ctx(&temp, &settings),
    );
    assert!(ws.unsolved_logs_destination_error.is_some());

    let _ = ws.reduce(
        Message::Edit(FieldEdit::UnsolvedLogsDestination(String::new())),
        ctx(&temp, &settings),
    );
    assert!(ws.unsolved_logs_destination_error.is_none());

    let _ = ws.reduce(
        Message::Edit(FieldEdit::CustomScanFolder(
            crash_logs.display().to_string(),
        )),
        ctx(&temp, &settings),
    );
    assert!(ws.custom_scan_error.is_some());

    let _ = ws.reduce(
        Message::Edit(FieldEdit::CustomScanFolder(String::new())),
        ctx(&temp, &settings),
    );
    assert!(ws.custom_scan_error.is_none());

    // FormID add deduplicates and remove shrinks list cleanly.
    let _ = ws.reduce(
        Message::Edit(FieldEdit::AddFormIdDatabases(vec![
            PathBuf::from(r"C:\Data\a.db"),
            PathBuf::from(r"c:\data\a.db"),
            PathBuf::from(r"C:\Data\b.sqlite"),
        ])),
        ctx(&temp, &settings),
    );
    assert_eq!(ws.draft.formid_databases.len(), 2);

    let _ = ws.reduce(
        Message::Edit(FieldEdit::RemoveFormIdDatabase(0)),
        ctx(&temp, &settings),
    );
    assert_eq!(
        ws.draft.formid_databases,
        vec![r"C:\Data\b.sqlite".to_string()]
    );

    // ManagedGame switch reloads FormID list from saved settings for the new game.
    let _ = ws.reduce(
        Message::Edit(FieldEdit::ManagedGame(GameId::Fallout4VR)),
        ctx(&temp, &settings),
    );
    assert_eq!(ws.draft.managed_game, GameId::Fallout4VR);
    assert!(ws.draft.formid_databases.is_empty());

    // Other General/Scanning/Paths variants route through the same funnel.
    let _ = ws.reduce(
        Message::Edit(FieldEdit::GameVersion(GameVersionSelection::NextGen)),
        ctx(&temp, &settings),
    );
    let _ = ws.reduce(
        Message::Edit(FieldEdit::UpdateSource(UpdateSource::Both)),
        ctx(&temp, &settings),
    );
    assert_eq!(
        ws.draft.game_version_selection,
        GameVersionSelection::NextGen
    );
    assert_eq!(ws.draft.update_source, UpdateSource::Both);
}

#[test]
fn local_pickers_emit_scoped_effects_and_apply_picked_paths_through_field_edit() {
    let (temp, settings) = bootstrapped_settings();
    let mut ws = SettingsWorkspace::from_settings(&settings);
    let context = ctx(&temp, &settings);

    let browse_folder = ws.reduce(
        Message::BrowseFolder(SettingsFolderPicker::GameRoot),
        context,
    );
    assert!(matches!(
        browse_folder.effects.as_slice(),
        [Effect::PickFolder {
            target: SettingsFolderPicker::GameRoot,
            ..
        }]
    ));

    let _ = ws.reduce(
        Message::FolderPicked {
            target: SettingsFolderPicker::GameRoot,
            path: Some(PathBuf::from(r"C:\Games\Fallout 4")),
        },
        context,
    );
    assert_eq!(ws.draft.game_root, r"C:\Games\Fallout 4");
    assert!(ws.is_dirty());

    let browse_file = ws.reduce(
        Message::BrowseFile(SettingsFilePicker::GameExecutable),
        context,
    );
    assert!(matches!(
        browse_file.effects.as_slice(),
        [Effect::PickFile {
            target: SettingsFilePicker::GameExecutable,
            initial_dir: Some(dir),
            ..
        }] if dir == &PathBuf::from(r"C:\Games\Fallout 4")
    ));

    let _ = ws.reduce(
        Message::FilePicked {
            target: SettingsFilePicker::GameExecutable,
            path: None,
        },
        context,
    );
    assert!(ws.draft.game_executable.is_empty());

    let browse_dbs = ws.reduce(Message::BrowseFormIdDatabases, context);
    assert!(matches!(
        browse_dbs.effects.as_slice(),
        [Effect::PickFormIdDatabases { .. }]
    ));

    let _ = ws.reduce(
        Message::FormIdDatabasesPicked(vec![PathBuf::from(r"C:\Data\extra.db")]),
        context,
    );
    assert_eq!(
        ws.draft.formid_databases,
        vec![r"C:\Data\extra.db".to_string()]
    );
}

#[test]
fn dirty_leave_supports_cancel_discard_and_save_and_leave() {
    let (temp, mut settings) = bootstrapped_settings();
    let mut ws = SettingsWorkspace::from_settings(&settings);
    let win_id = window::Id::unique();

    // Clean workspace bypasses guard modal and completes immediately.
    let clean_leave = ws.begin_dirty_leave(PendingSettingsLeave::Navigate(Workspace::Scan));
    assert_eq!(
        clean_leave.signals,
        vec![ShellSignal::CompletePendingSettingsLeave(
            PendingSettingsLeave::Navigate(Workspace::Scan)
        )]
    );

    // Dirty edit -> begin_dirty_leave opens DirtySettingsGuard modal.
    let _ = ws.reduce(
        Message::Edit(FieldEdit::FcxMode(true)),
        ctx(&temp, &settings),
    );
    let nav_target = PendingSettingsLeave::Navigate(Workspace::Scan);
    let dirty_leave = ws.begin_dirty_leave(nav_target);
    assert_eq!(
        dirty_leave.signals,
        vec![ShellSignal::OpenModal(ActiveModal::DirtySettingsGuard {
            target: nav_target
        })]
    );
    assert_eq!(ws.pending_leave, Some(nav_target));

    // Cancel preserves edits and clears pending_leave.
    ws.cancel_dirty_leave();
    assert!(ws.pending_leave.is_none());
    assert!(ws.is_dirty());
    assert!(ws.draft.fcx_mode);

    // Save & Leave via CloseWindow target commits settings and emits CompletePendingSettingsLeave.
    let close_target = PendingSettingsLeave::CloseWindow(win_id);
    let _ = ws.begin_dirty_leave(close_target);
    let save_outcome = ws.confirm_save_and_leave(ctx(&temp, &settings));
    assert_eq!(save_outcome.signals, vec![ShellSignal::CloseModal]);
    assert!(ws.is_saving());

    let (classic_root, base_settings, update) = save_outcome
        .effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::CommitSettings {
                classic_root,
                base_settings,
                update,
            } => Some((classic_root, base_settings, update)),
            _ => None,
        })
        .expect("expected CommitSettings effect");

    let commit_outcome =
        commit_user_settings_update_blocking(&classic_root, &base_settings, *update);
    let after_save = ws.reduce(Message::Saved(commit_outcome), ctx(&temp, &settings));
    assert!(!ws.is_saving());
    assert!(!ws.is_dirty());
    assert!(ws.pending_leave.is_none());

    let mut updated_settings = None;
    let mut completed_leave = None;
    for signal in after_save.signals {
        match signal {
            ShellSignal::UserSettingsUpdated {
                settings: next,
                source,
            } => {
                assert_eq!(source, SettingsUpdateSource::SettingsSave);
                updated_settings = Some(*next);
            }
            ShellSignal::CompletePendingSettingsLeave(target) => {
                completed_leave = Some(target);
            }
            _ => {}
        }
    }
    settings = updated_settings.expect("expected UserSettingsUpdated signal");
    assert!(settings.crash_log_scan_settings().fcx_mode());
    assert_eq!(completed_leave, Some(close_target));

    // Discard path reverts edits, closes modal, and completes navigation.
    let _ = ws.reduce(
        Message::Edit(FieldEdit::SimplifyLogs(true)),
        ctx(&temp, &settings),
    );
    assert!(ws.is_dirty());
    let results_target = PendingSettingsLeave::Navigate(Workspace::Results);
    let _ = ws.begin_dirty_leave(results_target);
    let discard_outcome = ws.confirm_discard_leave();
    assert!(!ws.is_dirty());
    assert!(!ws.draft.simplify_logs);
    assert_eq!(
        discard_outcome.signals,
        vec![
            ShellSignal::CloseModal,
            ShellSignal::CompletePendingSettingsLeave(results_target),
        ]
    );
}

#[test]
fn conflict_stops_pending_leave_records_revisions_and_reloads_latest() {
    let (temp, settings) = bootstrapped_settings();
    let mut ws = SettingsWorkspace::from_settings(&settings);

    let _ = ws.reduce(
        Message::Edit(FieldEdit::SimplifyLogs(true)),
        ctx(&temp, &settings),
    );

    // Concurrent external edit on disk before Save.
    let external = UserSettings::open(temp.path());
    let UserSettingsUpdatePreview::Accepted(accepted) =
        external.preview_update(UserSettingsUpdate::new().with_fcx_mode(true))
    else {
        panic!("expected accepted external preview");
    };
    accepted.commit(temp.path()).expect("external commit");

    let _ = ws.begin_dirty_leave(PendingSettingsLeave::Navigate(Workspace::Scan));
    let save_outcome = ws.confirm_save_and_leave(ctx(&temp, &settings));
    let (classic_root, base_settings, update) = save_outcome
        .effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::CommitSettings {
                classic_root,
                base_settings,
                update,
            } => Some((classic_root, base_settings, update)),
            _ => None,
        })
        .expect("CommitSettings effect");

    let commit_outcome =
        commit_user_settings_update_blocking(&classic_root, &base_settings, *update);
    let after_conflict = ws.reduce(Message::Saved(commit_outcome), ctx(&temp, &settings));
    assert!(after_conflict.effects.is_empty());
    assert!(
        after_conflict.signals.is_empty(),
        "conflict must not complete leave or emit UserSettingsUpdated"
    );
    assert!(ws.conflict.is_some());
    assert!(ws.pending_leave.is_none());
    assert!(ws.draft.simplify_logs);

    // Reload Latest emits ReloadSettings and replaces draft/baseline cleanly.
    let reload_outcome = ws.reduce(Message::ReloadLatest, ctx(&temp, &settings));
    assert!(ws.is_reloading());
    assert_eq!(
        reload_outcome.effects,
        vec![Effect::ReloadSettings {
            classic_root: temp.path().to_path_buf(),
        }]
    );

    let latest = UserSettings::open(temp.path());
    let reloaded = ws.reduce(
        Message::Reloaded(Ok(Box::new(latest))),
        ctx(&temp, &settings),
    );
    assert!(!ws.is_reloading());
    assert!(ws.conflict.is_none());
    assert!(!ws.is_dirty());
    assert!(ws.draft.fcx_mode);
    assert!(!ws.draft.simplify_logs);
    assert!(reloaded.signals.iter().any(|signal| matches!(
        signal,
        ShellSignal::UserSettingsUpdated {
            source: SettingsUpdateSource::SettingsReload,
            ..
        }
    )));
}

#[test]
fn missing_fallback_save_bootstraps_even_without_dirty_edits_and_enables_iced_persist() {
    let temp = TempDir::new().expect("temp dir");
    let missing = UserSettings::open(temp.path());
    assert_eq!(missing.classification(), DocumentClassification::Missing);
    assert!(!is_iced_state_persist_eligible(&missing));

    let mut ws = SettingsWorkspace::from_settings(&missing);
    assert!(!ws.is_dirty());

    // Saving a Missing fallback is allowed even when draft == baseline.
    let save_outcome = ws.reduce(Message::Save, ctx(&temp, &missing));
    let (classic_root, base_settings, update) = save_outcome
        .effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::CommitSettings {
                classic_root,
                base_settings,
                update,
            } => Some((classic_root, base_settings, update)),
            _ => None,
        })
        .expect("CommitSettings effect for missing fallback");

    let commit_outcome =
        commit_user_settings_update_blocking(&classic_root, &base_settings, *update);
    let after_save = ws.reduce(Message::Saved(commit_outcome), ctx(&temp, &missing));
    let reopened = after_save
        .signals
        .into_iter()
        .find_map(|signal| match signal {
            ShellSignal::UserSettingsUpdated { settings, .. } => Some(*settings),
            _ => None,
        })
        .expect("expected UserSettingsUpdated signal");
    assert!(is_iced_state_persist_eligible(&reopened));
}

#[test]
fn on_settings_updated_syncs_clean_workspace_and_preserves_dirty_edits() {
    let (temp, settings) = bootstrapped_settings();
    let mut ws = SettingsWorkspace::from_settings(&settings);

    // Mutate disk externally to simulate another workspace (e.g. ScanLocation) committing.
    let UserSettingsUpdatePreview::Accepted(accepted) = settings
        .preview_update(UserSettingsUpdate::new().with_mods_folder(Some(r"D:\Mods".into())))
    else {
        panic!("expected accepted preview");
    };
    accepted.commit(temp.path()).expect("commit");
    let updated = UserSettings::open(temp.path());

    // Clean workspace adopts updated settings.
    ws.on_settings_updated(&updated, SettingsUpdateSource::ScanLocation);
    assert_eq!(ws.draft.mods_folder, r"D:\Mods");
    assert!(!ws.is_dirty());

    // Dirty workspace preserves user edits on external update.
    let _ = ws.reduce(
        Message::Edit(FieldEdit::FcxMode(true)),
        ctx(&temp, &updated),
    );
    assert!(ws.is_dirty());
    ws.on_settings_updated(&settings, SettingsUpdateSource::PapyrusClose);
    assert!(ws.draft.fcx_mode);
    assert_eq!(ws.draft.mods_folder, r"D:\Mods");
}

#[test]
fn section_navigation_and_open_degraded_details_signal_work() {
    let (temp, settings) = bootstrapped_settings();
    let mut ws = SettingsWorkspace::from_settings(&settings);
    assert_eq!(ws.active_section(), SettingsSection::General);

    ws.set_active_section(SettingsSection::Paths);
    assert_eq!(ws.active_section(), SettingsSection::Paths);

    let _ = ws.reduce(
        Message::SelectSection(SettingsSection::Updates),
        ctx(&temp, &settings),
    );
    assert_eq!(ws.active_section(), SettingsSection::Updates);

    let degraded = ws.reduce(Message::OpenDegradedDetails, ctx(&temp, &settings));
    assert_eq!(
        degraded.signals,
        vec![ShellSignal::OpenModal(
            ActiveModal::DegradedSettingsDiagnostics
        )]
    );
}

#[test]
fn unsolved_logs_destination_inline_validation_accepts_unix_proton_windows_and_unc_paths() {
    let (temp, settings) = bootstrapped_settings();
    let mut ws = SettingsWorkspace::from_settings(&settings);

    for accepted in [
        "/home/deck/.local/share/Steam/steamapps/compatdata/377160/pfx/drive_c/Unsolved",
        "C:/CLASSIC/Unsolved",
        r"D:\CLASSIC\Unsolved",
        r"\\fileserver\classic\Unsolved",
        "//fileserver/classic/Unsolved",
    ] {
        let _ = ws.reduce(
            Message::Edit(FieldEdit::UnsolvedLogsDestination(accepted.to_string())),
            ctx(&temp, &settings),
        );
        assert!(
            ws.unsolved_logs_destination_error.is_none(),
            "expected {accepted:?} to pass inline Unsolved Logs Destination validation, got {:?}",
            ws.unsolved_logs_destination_error
        );
    }

    for rejected in ["relative/unsolved", "./unsolved", "C:relative", r"\rooted"] {
        let _ = ws.reduce(
            Message::Edit(FieldEdit::UnsolvedLogsDestination(rejected.to_string())),
            ctx(&temp, &settings),
        );
        assert!(
            ws.unsolved_logs_destination_error.is_some(),
            "expected {rejected:?} to fail inline Unsolved Logs Destination validation"
        );
    }
}
