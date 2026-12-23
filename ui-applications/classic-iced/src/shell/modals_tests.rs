use std::path::PathBuf;

use classic_scan_presentation::render_local_ignore_recovery;
use classic_scangame_core::{
    GameSetupDisplaySeverity, GameSetupIntakeResult, GameSetupIntakeStatus, GameSetupPathUpdate,
    GameSetupPathUpdateKind, GameSetupResolvedPaths, GameSetupScanDisplayContent,
    GameSetupVersionFacts,
};
use classic_shared_core::GameId;
use classic_user_settings_core::prepare_interactive_startup;
use tempfile::TempDir;

use super::*;

#[test]
fn informational_modals_dismiss_on_backdrop_and_decision_modals_do_not() {
    let help = ActiveModal::Help {
        content: HelpModalContent::Loading,
    };
    let about = ActiveModal::About;
    let degraded = ActiveModal::DegradedSettingsDiagnostics;
    let backups_unavailable = ActiveModal::BackupsFolderUnavailable;
    let summary = ActiveModal::ScanSummary(ScanSummaryData {
        title: "Scan Summary".to_string(),
        headline: "Completed".to_string(),
        lines: Vec::new(),
        has_reports: false,
        report_paths: Vec::new(),
    });
    let game_setup_summary = ActiveModal::GameSetupSummary(GameSetupScanDisplayContent {
        severity: GameSetupDisplaySeverity::Success,
        status: GameSetupIntakeStatus::Ready,
        status_label: "ready",
        requires_attention: false,
        total_checks: 1,
        passed_checks: 1,
        warning_checks: 0,
        failed_checks: 0,
        action_required_checks: 0,
        skipped_checks: 0,
        unsupported_checks: 0,
        headline: "Game Setup scan completed: 1 check — GameFiles-2026-04-15-09-30-45.md"
            .to_string(),
        detail_lines: vec!["Status: ready".to_string()],
        report_written: true,
        report_path: Some(PathBuf::from(
            r"C:\CLASSIC\Game Setup Reports\GameFiles-2026-04-15-09-30-45.md",
        )),
        report_filename: Some("GameFiles-2026-04-15-09-30-45.md".to_string()),
        write_error: None,
        report_body: "Game Setup Intake: Fallout4 (ready)\n".to_string(),
    });
    let recovery = ActiveModal::LocalIgnoreRecovery(LocalIgnoreRecoveryModalData {
        prompt: render_local_ignore_recovery(None, Some(2)),
        run_message: None,
    });
    let dirty_guard = ActiveModal::DirtySettingsGuard {
        target: PendingSettingsLeave::Navigate(Workspace::Scan),
    };
    let decision = ActiveModal::Decision {
        kind: DecisionKind::CancelActiveWorkAndExit,
        title: "Cancel active scan?".to_string(),
        body: "A scan is currently running.".to_string(),
        confirm_label: "Cancel Scan & Exit".to_string(),
        cancel_label: "Keep Running".to_string(),
    };

    assert_eq!(help.tier(), ModalTier::Informational);
    assert!(help.dismisses_on_backdrop());

    assert_eq!(about.tier(), ModalTier::Informational);
    assert!(about.dismisses_on_backdrop());

    assert_eq!(degraded.tier(), ModalTier::Informational);
    assert!(degraded.dismisses_on_backdrop());

    assert_eq!(backups_unavailable.tier(), ModalTier::Informational);
    assert!(backups_unavailable.dismisses_on_backdrop());

    assert_eq!(summary.tier(), ModalTier::Informational);
    assert!(summary.dismisses_on_backdrop());

    assert_eq!(game_setup_summary.tier(), ModalTier::Informational);
    assert!(game_setup_summary.dismisses_on_backdrop());

    assert_eq!(recovery.tier(), ModalTier::Decision);
    assert!(!recovery.dismisses_on_backdrop());

    assert_eq!(dirty_guard.tier(), ModalTier::Decision);
    assert!(!dirty_guard.dismisses_on_backdrop());

    assert_eq!(decision.tier(), ModalTier::Decision);
    assert!(!decision.dismisses_on_backdrop());
}

#[test]
fn game_setup_intake_modal_prefills_proposals_validates_restricted_paths_and_detects_xse() {
    let temp = TempDir::new().expect("temp dir");
    let settings = prepare_interactive_startup(temp.path()).settings;

    // Create test folders under repo target/tmp so they are outside AppData on Windows.
    let safe_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&safe_root).expect("target/tmp dir");
    let safe_temp = TempDir::new_in(&safe_root).expect("safe temp dir");
    let game_dir = safe_temp.path().join("Fallout4");
    let docs_dir = safe_temp.path().join("Documents_FO4");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::write(game_dir.join("f4se_loader.exe"), b"fake").unwrap();

    let intake_result = GameSetupIntakeResult {
        status: GameSetupIntakeStatus::Ready,
        game_id: GameId::Fallout4,
        paths: GameSetupResolvedPaths {
            game_root: Some(game_dir.clone()),
            docs_root: Some(docs_dir.clone()),
            game_exe_path: None,
            plugins_path: None,
        },
        path_updates: vec![
            GameSetupPathUpdate::new(GameSetupPathUpdateKind::GameRoot, game_dir.clone()),
            GameSetupPathUpdate::new(GameSetupPathUpdateKind::DocsRoot, docs_dir.clone()),
        ],
        version: GameSetupVersionFacts::default(),
        checks: Vec::new(),
        actions: Vec::new(),
        fatal_errors: Vec::new(),
        rendered_report: String::new(),
    };

    let mut modal = GameSetupIntakeModalState::from_intake_result(&intake_result, &settings)
        .expect("modal should open when path_updates is non-empty");
    assert!(modal.game_root_proposed);
    assert!(modal.docs_root_proposed);
    assert_eq!(modal.expected_xse_name, "F4SE");
    assert_eq!(modal.expected_xse_loader, "f4se_loader.exe");
    assert!(modal.xse_loader_found);
    assert!(modal.can_save());

    // Restricted path is rejected inline
    let restricted = if cfg!(windows) { r"C:\Windows" } else { "/" };
    modal.game_root_input = restricted.to_string();
    modal.revalidate();
    assert!(modal.game_root_error.is_some());
    assert!(!modal.can_save());

    // Modal tier is Decision (no backdrop dismiss)
    assert_eq!(
        ActiveModal::GameSetupIntake(modal).tier(),
        ModalTier::Decision
    );
}

#[test]
fn game_setup_intake_modal_returns_none_when_settings_are_not_commit_eligible() {
    use classic_user_settings_core::{CommitEligibility, UserSettings};

    let safe_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&safe_root).expect("target/tmp dir");
    let safe_temp = TempDir::new_in(&safe_root).expect("safe temp dir");
    let game_dir = safe_temp.path().join("Fallout4");
    let docs_dir = safe_temp.path().join("Documents_FO4");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();

    let intake_result = GameSetupIntakeResult {
        status: GameSetupIntakeStatus::Ready,
        game_id: GameId::Fallout4,
        paths: GameSetupResolvedPaths {
            game_root: Some(game_dir.clone()),
            docs_root: Some(docs_dir.clone()),
            game_exe_path: None,
            plugins_path: None,
        },
        path_updates: vec![GameSetupPathUpdate::new(
            GameSetupPathUpdateKind::GameRoot,
            game_dir,
        )],
        version: GameSetupVersionFacts::default(),
        checks: Vec::new(),
        actions: Vec::new(),
        fatal_errors: Vec::new(),
        rendered_report: String::new(),
    };

    // BlockedUntrusted (malformed YAML) -> None
    let blocked_root = TempDir::new_in(&safe_root).expect("blocked temp dir");
    std::fs::write(
        blocked_root.path().join("CLASSIC Settings.yaml"),
        "CLASSIC_Settings: [\n",
    )
    .unwrap();
    let blocked = UserSettings::open(blocked_root.path());
    assert_eq!(
        blocked.commit_eligibility(),
        CommitEligibility::BlockedUntrusted
    );
    assert_eq!(
        GameSetupIntakeModalState::from_intake_result(&intake_result, &blocked),
        None
    );

    // RequiresMigration (unversioned legacy YAML) -> None
    let legacy_root = TempDir::new_in(&safe_root).expect("legacy temp dir");
    std::fs::write(
        legacy_root.path().join("CLASSIC Settings.yaml"),
        "CLASSIC_Settings:\n  Managed Game: Fallout4\n",
    )
    .unwrap();
    let legacy = UserSettings::open(legacy_root.path());
    assert_eq!(
        legacy.commit_eligibility(),
        CommitEligibility::RequiresMigration
    );
    assert_eq!(
        GameSetupIntakeModalState::from_intake_result(&intake_result, &legacy),
        None
    );
}

#[test]
fn game_setup_intake_modal_gates_save_until_both_folders_pass_live_validation() {
    use classic_scangame_core::GameSetupRequiredAction;
    use classic_user_settings_core::UserSettings;

    let safe_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&safe_root).expect("target/tmp dir");
    let safe_temp = TempDir::new_in(&safe_root).expect("safe temp dir");
    let game_dir = safe_temp.path().join("Fallout4");
    let docs_dir = safe_temp.path().join("Docs");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();

    // Saved settings with valid game folder and missing documents folder.
    let settings_root = TempDir::new_in(&safe_root).expect("settings temp dir");
    std::fs::write(
        settings_root.path().join("CLASSIC Settings.yaml"),
        format!(
            concat!(
                "schema_version: \"1.0\"\n",
                "CLASSIC_Settings:\n",
                "  Managed Game: Fallout4\n",
                "  Game Folder Path: '{}'\n",
            ),
            game_dir.display(),
        ),
    )
    .unwrap();
    let settings = UserSettings::open(settings_root.path());

    let intake_result = GameSetupIntakeResult {
        status: GameSetupIntakeStatus::ActionRequired,
        game_id: GameId::Fallout4,
        paths: GameSetupResolvedPaths {
            game_root: Some(game_dir.clone()),
            docs_root: None,
            game_exe_path: None,
            plugins_path: None,
        },
        path_updates: Vec::new(),
        version: GameSetupVersionFacts::default(),
        checks: Vec::new(),
        actions: vec![GameSetupRequiredAction::ChooseDocumentsPath],
        fatal_errors: Vec::new(),
        rendered_report: String::new(),
    };

    let mut modal = GameSetupIntakeModalState::from_intake_result(&intake_result, &settings)
        .expect("missing documents folder should open intake modal");
    assert_eq!(modal.game_root_input, game_dir.to_string_lossy());
    assert!(!modal.game_root_proposed);
    assert!(modal.game_root_error.is_none());
    assert!(modal.docs_root_input.is_empty());
    assert!(modal.docs_root_error.is_some());
    assert!(
        !modal.can_save(),
        "Save must remain disabled while Documents folder is invalid"
    );

    // Providing a valid Documents folder enables Save.
    modal.docs_root_input = docs_dir.to_string_lossy().into_owned();
    modal.revalidate();
    assert!(modal.docs_root_error.is_none());
    assert!(modal.can_save());
}
