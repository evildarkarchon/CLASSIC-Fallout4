use super::*;
use crate::game_setup_intake::{
    GameSetupCheck, GameSetupCheckKind, GameSetupCheckState, GameSetupRequiredAction,
    GameSetupResolvedPaths, GameSetupVersionFacts,
};
use chrono::TimeZone;
use classic_shared_core::GameId;
use tempfile::TempDir;

fn sample_result(
    status: GameSetupIntakeStatus,
    checks: Vec<GameSetupCheck>,
    actions: Vec<GameSetupRequiredAction>,
    fatal_errors: Vec<String>,
) -> GameSetupIntakeResult {
    let mut result = GameSetupIntakeResult {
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
        actions,
        fatal_errors,
        rendered_report: String::new(),
    };
    result.rendered_report = result.render_report();
    result
}

fn fixed_local_timestamp() -> DateTime<Local> {
    Local
        .with_ymd_and_hms(2026, 4, 15, 9, 30, 45)
        .single()
        .expect("fixed local timestamp should be unambiguous")
}

#[test]
fn requires_attention_triggers_on_errors_non_ready_status_or_required_actions() {
    let clean = sample_result(
        GameSetupIntakeStatus::Ready,
        vec![GameSetupCheck::new(
            GameSetupCheckKind::GamePath,
            GameSetupCheckState::Passed,
            "Resolved game root.",
        )],
        Vec::new(),
        Vec::new(),
    );
    assert!(!requires_attention(&clean));
    assert!(!clean.requires_attention());

    let with_failed_check = sample_result(
        GameSetupIntakeStatus::Ready,
        vec![GameSetupCheck::new(
            GameSetupCheckKind::XseLoader,
            GameSetupCheckState::Failed,
            "Loader missing.",
        )],
        Vec::new(),
        Vec::new(),
    );
    assert!(requires_attention(&with_failed_check));

    let with_fatal_error = sample_result(
        GameSetupIntakeStatus::Ready,
        Vec::new(),
        Vec::new(),
        vec!["Internal failure".to_string()],
    );
    assert!(requires_attention(&with_fatal_error));

    let action_required_status = sample_result(
        GameSetupIntakeStatus::ActionRequired,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    assert!(requires_attention(&action_required_status));

    let with_action = sample_result(
        GameSetupIntakeStatus::Ready,
        Vec::new(),
        vec![GameSetupRequiredAction::ChooseGamePath],
        Vec::new(),
    );
    assert!(requires_attention(&with_action));
}

#[test]
fn filename_uses_canonical_hyphenated_markdown_pattern_without_autoscan_suffix() {
    let filename = game_setup_report_filename(fixed_local_timestamp());
    assert_eq!(filename, "GameFiles-2026-04-15-09-30-45.md");
}

#[test]
fn assemble_markdown_includes_header_date_checks_status_and_rendered_body() {
    let ts = fixed_local_timestamp();
    let clean = sample_result(
        GameSetupIntakeStatus::Ready,
        vec![GameSetupCheck::new(
            GameSetupCheckKind::GamePath,
            GameSetupCheckState::Passed,
            "Resolved game root.",
        )],
        Vec::new(),
        Vec::new(),
    );
    let clean_md = assemble_game_setup_report_markdown(&clean, ts);
    assert!(clean_md.starts_with("# Game Files Scan Report\n\n"));
    assert!(clean_md.contains("**Date**: 2026-04-15T09:30:45\n"));
    assert!(clean_md.contains("**Checks**: 1\n"));
    assert!(clean_md.contains("**Status**: All Clear\n\n---\n\n"));
    assert!(clean_md.contains("Game Setup Intake: Fallout4 (ready)"));
    assert!(clean_md.ends_with('\n'));
    assert!(!clean_md.ends_with("\n\n"));

    let with_issue = sample_result(
        GameSetupIntakeStatus::ActionRequired,
        vec![GameSetupCheck::new(
            GameSetupCheckKind::GamePath,
            GameSetupCheckState::ActionRequired,
            "Missing game path.",
        )],
        vec![GameSetupRequiredAction::ChooseGamePath],
        Vec::new(),
    );
    let issue_md = assemble_game_setup_report_markdown(&with_issue, ts);
    assert!(issue_md.contains("**Status**: Issues Found\n"));
}

#[test]
fn write_game_setup_report_creates_game_setup_reports_dir_and_writes_markdown_via_durable_publication()
 {
    let root = TempDir::new().unwrap();
    let ts = fixed_local_timestamp();
    let result = sample_result(
        GameSetupIntakeStatus::Ready,
        vec![GameSetupCheck::new(
            GameSetupCheckKind::GamePath,
            GameSetupCheckState::Passed,
            "Resolved game root.",
        )],
        Vec::new(),
        Vec::new(),
    );

    let written = classic_shared_core::get_runtime()
        .block_on(write_game_setup_report_at(root.path(), &result, ts))
        .expect("report write should succeed");

    let expected_path = root
        .path()
        .join("Game Setup Reports")
        .join("GameFiles-2026-04-15-09-30-45.md");
    assert_eq!(written.path, expected_path);
    assert_eq!(written.filename, "GameFiles-2026-04-15-09-30-45.md");
    assert!(!written.requires_attention);
    assert_eq!(written.total_checks, 1);
    assert_eq!(
        std::fs::read_to_string(&expected_path).unwrap(),
        written.content
    );
    // Durable Publication with LockPolicy::none leaves no lock or temp siblings behind.
    let mut entries: Vec<_> = std::fs::read_dir(root.path().join("Game Setup Reports"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    assert_eq!(entries, vec!["GameFiles-2026-04-15-09-30-45.md"]);
    assert!(!root.path().join("Crash Logs").exists());
}
