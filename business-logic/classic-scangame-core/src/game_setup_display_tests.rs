use super::*;
use crate::game_setup_intake::{
    GameSetupCheck, GameSetupCheckKind, GameSetupIntakeResult, GameSetupResolvedPaths,
    GameSetupVersionFacts,
};
use crate::game_setup_report::{GameSetupReportError, WrittenGameSetupReport};
use crate::game_setup_workflow::run_game_setup_scan_and_write_report_for_installation_sync;
use classic_shared_core::GameId;
use classic_vocabulary::{Vocabulary, assert_vocabulary_conformance};
use tempfile::TempDir;

fn synthetic_intake(
    status: GameSetupIntakeStatus,
    checks: Vec<GameSetupCheck>,
    fatal_errors: Vec<String>,
) -> GameSetupIntakeResult {
    let mut intake = GameSetupIntakeResult {
        status,
        game_id: GameId::Fallout4,
        paths: GameSetupResolvedPaths::default(),
        path_updates: Vec::new(),
        version: GameSetupVersionFacts {
            requested: "auto".to_string(),
            selected: "auto".to_string(),
            ..GameSetupVersionFacts::default()
        },
        checks,
        actions: Vec::new(),
        fatal_errors,
        rendered_report: String::new(),
    };
    intake.rendered_report = intake.render_report();
    intake
}

fn synthetic_written(
    intake: &GameSetupIntakeResult,
    filename: &str,
    path: PathBuf,
) -> WrittenGameSetupReport {
    WrittenGameSetupReport {
        path,
        filename: filename.to_string(),
        content: format!("# Game Files Scan Report\n\n{}", intake.rendered_report),
        requires_attention: intake.requires_attention(),
        total_checks: intake.total_checks(),
    }
}

#[test]
fn game_setup_display_severity_satisfies_vocabulary_contract() {
    assert_vocabulary_conformance::<GameSetupDisplaySeverity>();
    assert_eq!(GameSetupDisplaySeverity::VARIANTS.len(), 5);
    assert_eq!(
        GameSetupDisplaySeverity::VARIANTS
            .iter()
            .map(|v| v.as_str())
            .collect::<Vec<_>>(),
        vec!["info", "notice", "warning", "failure", "success"]
    );
    assert_eq!(
        GameSetupDisplaySeverity::VARIANTS
            .iter()
            .map(|v| v.label())
            .collect::<Vec<_>>(),
        vec!["Info", "Notice", "Warning", "Failure", "Success"]
    );
    assert_eq!(GameSetupDisplaySeverity::Warning.display_label(), "Warning");
}

#[test]
fn display_content_counts_all_six_check_states_with_failed_strictly_matching_failed_state() {
    let checks = vec![
        GameSetupCheck::new(
            GameSetupCheckKind::GamePath,
            GameSetupCheckState::Passed,
            "ok",
        ),
        GameSetupCheck::new(
            GameSetupCheckKind::DocumentsPath,
            GameSetupCheckState::Passed,
            "ok2",
        ),
        GameSetupCheck::new(
            GameSetupCheckKind::XseLoader,
            GameSetupCheckState::Warning,
            "warn",
        ),
        GameSetupCheck::new(
            GameSetupCheckKind::ExecutableHash,
            GameSetupCheckState::Failed,
            "fail",
        ),
        GameSetupCheck::new(
            GameSetupCheckKind::RegistryMetadata,
            GameSetupCheckState::ActionRequired,
            "choose version",
        ),
        GameSetupCheck::new(
            GameSetupCheckKind::AddressLibrary,
            GameSetupCheckState::Skipped,
            "skipped 1",
        ),
        GameSetupCheck::new(
            GameSetupCheckKind::XseScriptHashes,
            GameSetupCheckState::Skipped,
            "skipped 2",
        ),
        GameSetupCheck::new(
            GameSetupCheckKind::XseVersion,
            GameSetupCheckState::Unsupported,
            "unsupported",
        ),
    ];
    let intake = synthetic_intake(GameSetupIntakeStatus::ActionRequired, checks, Vec::new());
    let path = PathBuf::from(r"C:\CLASSIC\Game Setup Reports\GameFiles-2026-04-15-09-30-45.md");
    let written = synthetic_written(&intake, "GameFiles-2026-04-15-09-30-45.md", path.clone());
    let expected_body = intake.rendered_report.clone();

    let outcome = GameSetupScanOutcome {
        intake,
        report: Ok(written),
    };
    let display = outcome.display_content();

    assert_eq!(display.severity, GameSetupDisplaySeverity::Warning);
    assert_eq!(display.status, GameSetupIntakeStatus::ActionRequired);
    assert_eq!(display.status_label, "action required");
    assert!(display.requires_attention);
    assert_eq!(display.total_checks, 8);
    assert_eq!(display.passed_checks, 2);
    assert_eq!(display.warning_checks, 1);
    assert_eq!(display.failed_checks, 1);
    assert_eq!(display.action_required_checks, 1);
    assert_eq!(display.skipped_checks, 2);
    assert_eq!(display.unsupported_checks, 1);
    assert_eq!(
        display.passed_checks
            + display.warning_checks
            + display.failed_checks
            + display.action_required_checks
            + display.skipped_checks
            + display.unsupported_checks,
        display.total_checks
    );
    assert_eq!(
        display.headline,
        "Game Setup scan completed: 8 checks (issues found) — GameFiles-2026-04-15-09-30-45.md"
    );
    assert_eq!(
        display.detail_lines,
        vec![
            "Status: action required".to_string(),
            "Checks: 8 total (2 passed, 1 warning, 1 failed, 1 action required, 2 skipped, 1 unsupported)"
                .to_string(),
            format!("Saved to: {}", path.display()),
        ]
    );
    assert!(display.report_written);
    assert_eq!(display.report_path.as_ref(), Some(&path));
    assert_eq!(
        display.report_filename.as_deref(),
        Some("GameFiles-2026-04-15-09-30-45.md")
    );
    assert_eq!(display.write_error, None);
    assert_eq!(display.report_body, expected_body);
    assert!(!display.report_body.starts_with("# Game Files Scan Report"));
}

#[test]
fn display_content_singularizes_single_check_and_never_claims_passed_for_non_passing_states() {
    let single_check_intake = synthetic_intake(
        GameSetupIntakeStatus::Ready,
        vec![GameSetupCheck::new(
            GameSetupCheckKind::GamePath,
            GameSetupCheckState::Passed,
            "ok",
        )],
        Vec::new(),
    );
    let path = PathBuf::from("/tmp/Game Setup Reports/GameFiles-2026-04-15-10-00-00.md");
    let written = synthetic_written(
        &single_check_intake,
        "GameFiles-2026-04-15-10-00-00.md",
        path.clone(),
    );
    let single_display = GameSetupScanOutcome {
        intake: single_check_intake,
        report: Ok(written),
    }
    .display_content();

    assert_eq!(single_display.severity, GameSetupDisplaySeverity::Success);
    assert!(!single_display.requires_attention);
    assert_eq!(
        single_display.headline,
        "Game Setup scan completed: 1 check — GameFiles-2026-04-15-10-00-00.md"
    );
    assert_eq!(
        single_display.detail_lines,
        vec![
            "Status: ready".to_string(),
            "Checks: 1 total (1 passed, 0 warnings, 0 failed)".to_string(),
            format!("Saved to: {}", path.display()),
        ]
    );

    // Non-passing states with `!requires_attention` must never claim "passed" in headline.
    let mixed_non_attention = synthetic_intake(
        GameSetupIntakeStatus::Ready,
        vec![
            GameSetupCheck::new(
                GameSetupCheckKind::GamePath,
                GameSetupCheckState::Warning,
                "warning only",
            ),
            GameSetupCheck::new(
                GameSetupCheckKind::AddressLibrary,
                GameSetupCheckState::Skipped,
                "skipped",
            ),
            GameSetupCheck::new(
                GameSetupCheckKind::XseVersion,
                GameSetupCheckState::Unsupported,
                "unsupported",
            ),
        ],
        Vec::new(),
    );
    let written_mixed = synthetic_written(
        &mixed_non_attention,
        "GameFiles-2026-04-15-10-01-00.md",
        path.clone(),
    );
    let mixed_display = GameSetupScanOutcome {
        intake: mixed_non_attention,
        report: Ok(written_mixed),
    }
    .display_content();

    assert_eq!(mixed_display.severity, GameSetupDisplaySeverity::Success);
    assert!(!mixed_display.requires_attention);
    assert_eq!(
        mixed_display.headline,
        "Game Setup scan completed: 3 checks — GameFiles-2026-04-15-10-01-00.md"
    );
    assert!(!mixed_display.headline.contains("passed"));
    assert_eq!(
        mixed_display.detail_lines[1],
        "Checks: 3 total (0 passed, 1 warning, 0 failed, 1 skipped, 1 unsupported)"
    );
}

#[test]
fn display_content_preserves_intake_and_report_body_when_write_fails() {
    let intake = synthetic_intake(
        GameSetupIntakeStatus::Ready,
        vec![
            GameSetupCheck::new(
                GameSetupCheckKind::GamePath,
                GameSetupCheckState::Passed,
                "ok",
            ),
            GameSetupCheck::new(
                GameSetupCheckKind::DocumentsFolder,
                GameSetupCheckState::Warning,
                "minor warning",
            ),
        ],
        Vec::new(),
    );
    let expected_body = intake.rendered_report.clone();
    let error = GameSetupReportError::CreateDirectory {
        path: PathBuf::from("/readonly/Game Setup Reports"),
        source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "permission denied"),
    };
    let expected_error = error.to_string();

    let display = GameSetupScanOutcome {
        intake,
        report: Err(error),
    }
    .display_content();

    assert_eq!(display.severity, GameSetupDisplaySeverity::Warning);
    assert!(!display.requires_attention);
    assert!(!display.report_written);
    assert_eq!(display.report_path, None);
    assert_eq!(display.report_filename, None);
    assert_eq!(
        display.write_error.as_deref(),
        Some(expected_error.as_str())
    );
    assert_eq!(
        display.headline,
        "Game Setup scan completed: 2 checks — report not saved"
    );
    assert_eq!(
        display.detail_lines,
        vec![
            "Status: ready".to_string(),
            "Checks: 2 total (1 passed, 1 warning, 0 failed)".to_string(),
            format!("Could not save report: {expected_error}"),
        ]
    );
    assert_eq!(display.report_body, expected_body);
}

#[test]
fn display_content_emits_failure_severity_and_headline_for_fatal_error_and_fallback() {
    let fatal_intake = GameSetupIntakeResult::fatal_error(
        GameId::Fallout4VR,
        "VR",
        "Game Setup scan task panicked: simulated panic".to_string(),
    );
    let expected_body = fatal_intake.rendered_report.clone();
    let fatal_display = GameSetupScanOutcome {
        intake: fatal_intake,
        report: Err(GameSetupReportError::TaskPanicked(
            "simulated panic".to_string(),
        )),
    }
    .display_content();

    assert_eq!(fatal_display.severity, GameSetupDisplaySeverity::Failure);
    assert_eq!(fatal_display.status, GameSetupIntakeStatus::FatalError);
    assert_eq!(fatal_display.status_label, "fatal error");
    assert!(fatal_display.requires_attention);
    assert_eq!(
        fatal_display.headline,
        "Game Setup scan failed: Game Setup scan task panicked: simulated panic"
    );
    assert_eq!(fatal_display.report_body, expected_body);
    assert!(!fatal_display.report_written);
    assert!(
        fatal_display
            .write_error
            .as_deref()
            .is_some_and(|e| e.contains("simulated panic"))
    );

    // Empty `fatal_errors` uses safe generic fallback rather than trailing colon.
    let empty_fatal = synthetic_intake(GameSetupIntakeStatus::FatalError, Vec::new(), Vec::new());
    let fallback_display = GameSetupScanOutcome {
        intake: empty_fatal,
        report: Err(GameSetupReportError::TaskPanicked("boom".to_string())),
    }
    .display_content();
    assert_eq!(fallback_display.severity, GameSetupDisplaySeverity::Failure);
    assert!(
        fallback_display
            .headline
            .starts_with("Game Setup scan failed: ")
    );
    assert!(fallback_display.headline.len() > "Game Setup scan failed: ".len());
}

#[test]
fn real_tempdir_scan_and_write_preserves_markdown_file_header_and_handles_write_failure() {
    // 1. Writable installation root: saved file keeps `# Game Files Scan Report` header while
    //    `display.report_body` uses unified `intake.rendered_report`.
    let writable_root = TempDir::new().expect("writable temp dir");
    let ok_outcome =
        run_game_setup_scan_and_write_report_for_installation_sync(writable_root.path());
    let ok_display = ok_outcome.display_content();

    assert!(ok_display.report_written);
    let saved_path = ok_display
        .report_path
        .as_ref()
        .expect("saved path should be populated");
    let on_disk = std::fs::read_to_string(saved_path).expect("saved report readable");
    assert!(on_disk.starts_with("# Game Files Scan Report\n\n"));
    assert_eq!(ok_display.report_body, ok_outcome.intake.rendered_report);
    assert!(
        !ok_display
            .report_body
            .starts_with("# Game Files Scan Report")
    );
    assert!(
        ok_display
            .headline
            .starts_with("Game Setup scan completed: ")
    );
    assert!(
        ok_display
            .headline
            .ends_with(ok_display.report_filename.as_deref().unwrap())
    );

    // 2. Blocked installation root: placing a regular file where `Game Setup Reports` directory
    //    belongs forces Durable Publication / directory creation to fail while keeping intake intact.
    let blocked_root = TempDir::new().expect("blocked temp dir");
    std::fs::write(blocked_root.path().join("Game Setup Reports"), b"blocker").unwrap();
    let fail_outcome =
        run_game_setup_scan_and_write_report_for_installation_sync(blocked_root.path());
    let fail_display = fail_outcome.display_content();

    assert!(!fail_display.report_written);
    assert_eq!(fail_display.severity, GameSetupDisplaySeverity::Warning);
    assert_eq!(fail_display.report_path, None);
    assert_eq!(fail_display.report_filename, None);
    assert!(fail_display.write_error.is_some());
    assert!(fail_display.headline.ends_with(" — report not saved"));
    assert!(fail_display.total_checks > 0);
    assert_eq!(
        fail_display.report_body,
        fail_outcome.intake.rendered_report
    );
    assert!(fail_display.report_body.contains("Game Setup Intake:"));
    assert!(
        fail_display
            .detail_lines
            .last()
            .is_some_and(|line| line.starts_with("Could not save report: "))
    );
}
