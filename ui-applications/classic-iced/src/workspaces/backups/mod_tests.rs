use classic_user_settings_core::{
    UserSettings, UserSettingsUpdate, UserSettingsUpdatePreview, bootstrap_if_missing,
};
use tempfile::TempDir;

use super::*;

fn settings_with_game_root(root: &Path, game_root: Option<&Path>) -> UserSettings {
    let _ = bootstrap_if_missing(root);
    let settings = UserSettings::open(root);
    if let Some(game_dir) = game_root {
        let UserSettingsUpdatePreview::Accepted(accepted) = settings.preview_update(
            UserSettingsUpdate::new().with_game_root(Some(game_dir.display().to_string())),
        ) else {
            panic!("expected accepted game_root update");
        };
        accepted.commit(root).expect("commit game_root");
        UserSettings::open(root)
    } else {
        settings
    }
}

fn ctx<'a>(
    classic_root: &'a Path,
    settings: &'a UserSettings,
    is_game_files_scan_active: bool,
    shutting_down: bool,
) -> BackupsContext<'a> {
    BackupsContext {
        classic_root,
        settings,
        is_game_files_scan_active,
        shutting_down,
    }
}

#[test]
fn target_metadata_covers_all_four_types_and_sources_patterns_from_core() {
    assert_eq!(BACKUP_TARGETS.len(), 4);
    for (idx, bt) in BACKUP_TARGETS.into_iter().enumerate() {
        assert_eq!(BackupsWorkspace::index_of(bt), idx);
        assert!(!backup_target_title(bt).is_empty());
        assert!(!backup_target_description(bt).is_empty());
        let summary = backup_tracked_files_summary(bt);
        for pattern in bt.file_patterns() {
            assert!(
                summary.contains(pattern),
                "summary `{summary}` should include core pattern `{pattern}`"
            );
        }
    }
}

#[test]
fn refresh_generation_discards_stale_completions_and_clear_resets_state() {
    let temp = TempDir::new().expect("temp dir");
    let settings = settings_with_game_root(temp.path(), None);
    let mut ws = BackupsWorkspace::new();
    let gen1 = ws.begin_refresh();
    let gen2 = ws.begin_refresh();
    assert!(ws.refreshing);

    let mut snaps = ws.targets.clone();
    snaps[0].exists = true;
    snaps[0].file_count = 3;

    // Stale generation 1 must be ignored via reduce.
    let stale = ws.reduce(
        Message::Refreshed {
            generation: gen1,
            snapshots: snaps.clone(),
        },
        ctx(temp.path(), &settings, false, false),
    );
    assert_eq!(stale, Outcome::empty());
    assert!(!ws.exists(BackupType::XSE));
    assert!(ws.refreshing);

    // Current generation 2 applies cleanly.
    let current = ws.reduce(
        Message::Refreshed {
            generation: gen2,
            snapshots: snaps,
        },
        ctx(temp.path(), &settings, false, false),
    );
    assert_eq!(current, Outcome::empty());
    assert!(ws.exists(BackupType::XSE));
    assert_eq!(ws.snapshot(BackupType::XSE).file_count, 3);
    assert!(!ws.refreshing);

    // Clearing snapshots resets every target and invalidates prior generations.
    ws.clear_snapshots();
    assert!(!ws.exists(BackupType::XSE));
    assert!(!ws.apply_refresh(gen2, ws.targets.clone()));
}

#[test]
fn valid_game_root_requires_existing_directory() {
    let temp = TempDir::new().expect("temp dir");
    let settings = settings_with_game_root(temp.path(), None);
    assert!(valid_game_root(&settings).is_none());

    // Non-existent configured path still returns None.
    let missing = temp.path().join("MissingGame");
    let reopened_missing = settings_with_game_root(temp.path(), Some(&missing));
    assert!(valid_game_root(&reopened_missing).is_none());

    // Creating the directory makes it valid.
    std::fs::create_dir_all(&missing).expect("create game dir");
    assert_eq!(valid_game_root(&reopened_missing), Some(missing));
}

#[test]
fn open_folder_resolves_game_backups_installation_fallback_or_unavailable_modal() {
    let temp = TempDir::new().expect("temp dir");
    let settings_unset = settings_with_game_root(temp.path(), None);
    let mut ws = BackupsWorkspace::from_settings(&settings_unset);

    // Neither game_root nor `<Installation Root>/CLASSIC Backup` exists -> BackupsFolderUnavailable modal.
    let unavail = ws.reduce(
        Message::OpenFolder,
        ctx(temp.path(), &settings_unset, false, false),
    );
    assert!(unavail.effects.is_empty());
    assert_eq!(
        unavail.signals,
        vec![ShellSignal::OpenModal(
            ActiveModal::BackupsFolderUnavailable
        )]
    );

    // ConfigureGameFolder jumps to Settings -> Paths.
    let nav = ws.reduce(
        Message::ConfigureGameFolder,
        ctx(temp.path(), &settings_unset, false, false),
    );
    assert!(nav.effects.is_empty());
    assert_eq!(
        nav.signals,
        vec![ShellSignal::OpenSettingsSection(SettingsSection::Paths)]
    );

    // Existing installation fallback `<Installation Root>/CLASSIC Backup` resolves when game_root is unset.
    let install_backup = temp.path().join("CLASSIC Backup");
    std::fs::create_dir_all(&install_backup).unwrap();
    let fallback = ws.reduce(
        Message::OpenFolder,
        ctx(temp.path(), &settings_unset, false, false),
    );
    assert_eq!(
        fallback.effects,
        vec![Effect::OpenBackupsDir(OpenBackupsDir::InstallationBackups(
            install_backup
        ))]
    );
    assert!(fallback.signals.is_empty());

    // Valid game_root resolves to `<game_root>/CLASSIC_Backups`.
    let game_dir = temp.path().join("Fallout4");
    std::fs::create_dir_all(&game_dir).unwrap();
    let settings_game = settings_with_game_root(temp.path(), Some(&game_dir));
    let game_open = ws.reduce(
        Message::OpenFolder,
        ctx(temp.path(), &settings_game, false, false),
    );
    assert_eq!(
        game_open.effects,
        vec![Effect::OpenBackupsDir(OpenBackupsDir::GameBackups(
            game_dir.join("CLASSIC_Backups")
        ))]
    );

    // OpenFolderFinished error surfaces in bottom status bar.
    let open_err = ws.reduce(
        Message::OpenFolderFinished(Err("shell open failed".to_string())),
        ctx(temp.path(), &settings_game, false, false),
    );
    assert!(open_err.effects.is_empty());
    assert_eq!(
        open_err.signals,
        vec![ShellSignal::SetBottomStatus(
            "shell open failed".to_string()
        )]
    );
}

#[test]
fn confirmation_modals_mutual_exclusion_and_operation_completion_lifecycle() {
    let temp = TempDir::new().expect("temp dir");
    let game_dir = temp.path().join("Fallout4");
    std::fs::create_dir_all(&game_dir).unwrap();
    let settings_unset = settings_with_game_root(temp.path(), None);
    let mut ws = BackupsWorkspace::from_settings(&settings_unset);

    // 1. Unset game_root: request_refresh clears snapshots; mutations are ignored.
    assert_eq!(
        ws.request_refresh(&settings_unset, temp.path()),
        Outcome::empty()
    );
    assert_eq!(
        ws.reduce(
            Message::RequestCreate(BackupType::XSE),
            ctx(temp.path(), &settings_unset, false, false),
        ),
        Outcome::empty()
    );

    // 2. Updating settings with valid game_root triggers a status refresh; unrelated update is no-op.
    let settings_valid = settings_with_game_root(temp.path(), Some(&game_dir));
    let updated = ws.on_settings_updated(&settings_valid);
    assert!(matches!(
        updated.effects.as_slice(),
        [Effect::RefreshStatuses { game_root, .. }] if game_root == &game_dir
    ));
    assert_eq!(ws.on_settings_updated(&settings_valid), Outcome::empty());

    // 3. First-time Backup runs directly without a confirmation modal.
    let created = ws.reduce(
        Message::RequestCreate(BackupType::XSE),
        ctx(temp.path(), &settings_valid, false, false),
    );
    assert_eq!(
        created.effects,
        vec![Effect::RunOperation {
            game_root: game_dir.clone(),
            backup_type: BackupType::XSE,
            kind: BackupOperationKind::Create,
        }]
    );
    assert_eq!(
        created.signals,
        vec![ShellSignal::SetBottomStatus(
            "Backing up Script Extender (XSE) backup…".to_string()
        )]
    );
    assert!(ws.is_busy());

    // Mutual exclusion: second backup action blocked while busy.
    assert_eq!(
        ws.reduce(
            Message::RequestCreate(BackupType::ReShade),
            ctx(temp.path(), &settings_valid, false, false),
        ),
        Outcome::empty()
    );

    // Finish Create with XSE snapshot existing.
    let mut snapshots = ws.targets.clone();
    snapshots[0].exists = true;
    snapshots[0].file_count = 2;
    snapshots[0].last_snapshot = Some("2026-12-12 18:00:00".to_string());
    let finished = ws.reduce(
        Message::OperationFinished(BackupOperationOutcome {
            backup_type: BackupType::XSE,
            kind: BackupOperationKind::Create,
            result: Ok("Script Extender (XSE) backup created (2 files).".to_string()),
            refreshed_snapshots: snapshots,
        }),
        ctx(temp.path(), &settings_valid, false, false),
    );
    assert!(!ws.is_busy());
    assert!(ws.exists(BackupType::XSE));
    assert_eq!(
        finished.signals,
        vec![ShellSignal::SetBottomStatus(
            "Script Extender (XSE) backup created (2 files).".to_string()
        )]
    );
    assert_eq!(
        ws.notice,
        Some(BackupNotice {
            is_error: false,
            message: "Script Extender (XSE) backup created (2 files).".to_string(),
        })
    );

    // 4. Existing snapshot -> Backup emits OverwriteBackup Decision modal.
    let overwrite_prompt = ws.reduce(
        Message::RequestCreate(BackupType::XSE),
        ctx(temp.path(), &settings_valid, false, false),
    );
    assert!(overwrite_prompt.effects.is_empty());
    assert!(matches!(
        overwrite_prompt.signals.as_slice(),
        [ShellSignal::OpenModal(ActiveModal::Decision {
            kind: DecisionKind::OverwriteBackup {
                backup_type: BackupType::XSE
            },
            ..
        })]
    ));

    // 5. Restore & Remove emit Decision confirmation modals; confirm_operation dispatches mutation.
    let restore_prompt = ws.reduce(
        Message::RequestRestore(BackupType::XSE),
        ctx(temp.path(), &settings_valid, false, false),
    );
    assert!(matches!(
        restore_prompt.signals.as_slice(),
        [ShellSignal::OpenModal(ActiveModal::Decision {
            kind: DecisionKind::RestoreBackup {
                backup_type: BackupType::XSE
            },
            ..
        })]
    ));
    let restore_confirmed = ws.confirm_operation(
        BackupOperationKind::Restore,
        BackupType::XSE,
        ctx(temp.path(), &settings_valid, false, false),
    );
    assert_eq!(
        restore_confirmed.effects,
        vec![Effect::RunOperation {
            game_root: game_dir.clone(),
            backup_type: BackupType::XSE,
            kind: BackupOperationKind::Restore,
        }]
    );
    ws.active_operation = None;

    let remove_prompt = ws.reduce(
        Message::RequestRemove(BackupType::XSE),
        ctx(temp.path(), &settings_valid, false, false),
    );
    assert!(matches!(
        remove_prompt.signals.as_slice(),
        [ShellSignal::OpenModal(ActiveModal::Decision {
            kind: DecisionKind::RemoveBackup {
                backup_type: BackupType::XSE
            },
            ..
        })]
    ));
    let remove_confirmed = ws.confirm_operation(
        BackupOperationKind::Remove,
        BackupType::XSE,
        ctx(temp.path(), &settings_valid, false, false),
    );
    assert_eq!(
        remove_confirmed.effects,
        vec![Effect::RunOperation {
            game_root: game_dir,
            backup_type: BackupType::XSE,
            kind: BackupOperationKind::Remove,
        }]
    );
    ws.active_operation = None;

    // 6. Backup actions are blocked during Game Files scan or shutdown.
    assert_eq!(
        ws.reduce(
            Message::RequestRemove(BackupType::XSE),
            ctx(temp.path(), &settings_valid, true, false),
        ),
        Outcome::empty()
    );
    assert_eq!(
        ws.reduce(
            Message::RequestRemove(BackupType::XSE),
            ctx(temp.path(), &settings_valid, false, true),
        ),
        Outcome::empty()
    );
}
