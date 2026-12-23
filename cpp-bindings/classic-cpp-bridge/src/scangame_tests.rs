use super::*;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn write_valid_fallout4_docs_inis(docs_root: &Path) {
    fs::write(docs_root.join("Fallout4.ini"), "[General]\n").expect("main ini");
    fs::write(docs_root.join("Fallout4Custom.ini"), "[Archive]\n").expect("custom ini");
    fs::write(docs_root.join("Fallout4Prefs.ini"), "[General]\n").expect("prefs ini");
}

fn safe_bridge_scangame_tempdir() -> TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("tmp-bridge-scangame-tests");
    fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(&base).unwrap()
}

#[test]
fn test_plan_first_run_game_setup_intake_short_circuits_non_eligible_and_valid_saved_paths() {
    // 1. BlockedUntrusted (malformed YAML) -> should_prompt == false, read-only.
    let malformed_root = safe_bridge_scangame_tempdir();
    let malformed_path = malformed_root.path().join("CLASSIC Settings.yaml");
    let malformed_bytes = b"CLASSIC_Settings: [\n";
    fs::write(&malformed_path, malformed_bytes).expect("malformed settings");

    let malformed_dto =
        plan_first_run_game_setup_intake(&malformed_root.path().display().to_string());
    assert!(!malformed_dto.should_prompt);
    assert!(malformed_dto.base_revision.is_empty());
    assert_eq!(
        fs::read(&malformed_path).expect("re-read malformed settings"),
        malformed_bytes
    );

    // 2. RequiresMigration (legacy unversioned YAML) -> should_prompt == false, read-only.
    let legacy_root = safe_bridge_scangame_tempdir();
    let legacy_path = legacy_root.path().join("CLASSIC Settings.yaml");
    let legacy_bytes = b"CLASSIC_Settings:\n  Managed Game: Fallout4\n";
    fs::write(&legacy_path, legacy_bytes).expect("legacy settings");

    let legacy_dto = plan_first_run_game_setup_intake(&legacy_root.path().display().to_string());
    assert!(!legacy_dto.should_prompt);
    assert!(legacy_dto.base_revision.is_empty());
    assert_eq!(
        fs::read(&legacy_path).expect("re-read legacy settings"),
        legacy_bytes
    );

    // 3. Eligible with valid saved Game & Documents dirs -> should_prompt == false, read-only.
    let valid_root = safe_bridge_scangame_tempdir();
    let game_root = valid_root.path().join("Fallout4");
    let docs_root = valid_root.path().join("Docs");
    fs::create_dir_all(&game_root).expect("game root");
    fs::create_dir_all(&docs_root).expect("docs root");
    write_valid_fallout4_docs_inis(&docs_root);
    let configured_exe = game_root.join("Fallout4Custom.exe");
    fs::write(&configured_exe, b"not a real pe").expect("configured exe");
    let settings = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Managed Game: Fallout4\n",
            "  Game Version: auto\n",
            "  Game Folder Path: '{}'\n",
            "  Game EXE Path: '{}'\n",
            "  Documents Folder Path: '{}'\n",
        ),
        game_root.display(),
        configured_exe.display(),
        docs_root.display(),
    );
    let settings_path = valid_root.path().join("CLASSIC Settings.yaml");
    fs::write(&settings_path, &settings).expect("User Settings fixture");

    let valid_dto = plan_first_run_game_setup_intake(&valid_root.path().display().to_string());
    assert!(!valid_dto.should_prompt);
    assert_eq!(
        fs::read(&settings_path).expect("re-read User Settings"),
        settings.as_bytes(),
        "single-pass intake planning must remain read-only"
    );
}

#[test]
fn test_plan_first_run_game_setup_intake_projects_proposals_metadata_validation_and_saved_exe() {
    let root = safe_bridge_scangame_tempdir();
    let game_root = root.path().join("StarfieldGame");
    let docs_root = root.path().join("StarfieldDocs");
    fs::create_dir_all(&game_root).expect("game root");
    fs::create_dir_all(&docs_root).expect("docs root");
    let custom_exe = game_root.join("StarfieldCustom.exe");
    fs::write(&custom_exe, b"stub").expect("exe");
    fs::write(game_root.join("sfse_loader.exe"), b"stub").expect("sfse loader");

    let settings = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Managed Game: Starfield\n",
            "  Game Version: Original\n",
            "  Game EXE Path: '{}'\n",
            "  Documents Folder Path: '{}'\n",
        ),
        custom_exe.display(),
        docs_root.display(),
    );
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    fs::write(&settings_path, &settings).expect("settings");

    let dto = plan_first_run_game_setup_intake(&root.path().display().to_string());

    assert!(dto.should_prompt);
    assert!(!dto.base_revision.is_empty());
    assert_eq!(dto.managed_game, "Starfield");
    assert_eq!(dto.game_display_name, "Starfield");
    assert_eq!(dto.selected_game_version, "Original");
    assert_eq!(dto.existing_game_executable, custom_exe.to_string_lossy());
    assert_eq!(dto.xse_name, "SFSE");
    assert_eq!(dto.xse_loader_name, "sfse_loader.exe");
    assert!(dto.xse_loader_found);
    assert_eq!(dto.game_root_input, game_root.to_string_lossy());
    assert!(dto.game_root_proposed);
    assert!(dto.game_root_error.is_empty());
    assert_eq!(dto.docs_root_input, docs_root.to_string_lossy());
    assert!(!dto.docs_root_proposed);
    assert!(dto.docs_root_error.is_empty());
    assert_eq!(
        fs::read(&settings_path).expect("re-read settings"),
        settings.as_bytes()
    );
}

#[test]
fn test_plan_first_run_game_setup_intake_projects_initial_validation_errors() {
    let root = safe_bridge_scangame_tempdir();
    let game_root = root.path().join("Fallout4VR");
    let restricted_docs = root.path().join("AppData").join("Fallout4VR");
    fs::create_dir_all(&game_root).expect("game root");
    fs::create_dir_all(&restricted_docs).expect("restricted docs");
    fs::write(game_root.join("Fallout4VR.exe"), b"stub").expect("exe");

    let settings = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Managed Game: Fallout4VR\n",
            "  Game Version: VR\n",
            "  Game Folder Path: '{}'\n",
            "  Documents Folder Path: '{}'\n",
        ),
        game_root.display(),
        restricted_docs.display(),
    );
    fs::write(root.path().join("CLASSIC Settings.yaml"), &settings).expect("settings");

    // Non-existent docs_root would trigger prompt; also test missing game_root + restricted docs.
    let missing_game = root.path().join("MissingGame");
    let settings_missing = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Managed Game: Fallout4VR\n",
            "  Game Version: VR\n",
            "  Game Folder Path: '{}'\n",
            "  Documents Folder Path: '{}'\n",
        ),
        missing_game.display(),
        restricted_docs.display(),
    );
    fs::write(root.path().join("CLASSIC Settings.yaml"), &settings_missing)
        .expect("settings missing");

    let dto = plan_first_run_game_setup_intake(&root.path().display().to_string());
    assert!(dto.should_prompt);
    assert_eq!(dto.managed_game, "Fallout4VR");
    assert_eq!(dto.game_display_name, "Fallout 4 VR");
    assert_eq!(dto.xse_name, "F4SEVR");
    assert_eq!(dto.xse_loader_name, "f4sevr_loader.exe");
    assert!(!dto.xse_loader_found);
    assert!(!dto.docs_root_error.is_empty());
    assert!(dto.docs_root_error.contains("restricted"));
}

#[test]
fn test_run_game_setup_scan_and_write_report_writes_canonical_hyphenated_report() {
    let root = TempDir::new().expect("temp dir");
    let result = run_game_setup_scan_and_write_report(&root.path().display().to_string());

    assert!(result.report_written, "error: {}", result.write_error);
    assert!(result.write_error.is_empty());
    assert!(result.report_filename.starts_with("GameFiles-"));
    assert!(result.report_filename.ends_with(".md"));
    assert!(!result.report_filename.ends_with("-AUTOSCAN.md"));
    assert!(!result.report_filename.contains('_'));
    let report_path = Path::new(&result.report_path);
    assert_eq!(
        report_path.parent(),
        Some(root.path().join("Game Setup Reports").as_path())
    );
    assert!(report_path.is_file());
    assert!(result.headline.starts_with("Game Setup scan completed: "));
    assert!(result.headline.ends_with(&result.report_filename));
    assert_eq!(
        result.passed_checks
            + result.warning_checks
            + result.failed_checks
            + result.action_required_checks
            + result.skipped_checks
            + result.unsupported_checks,
        result.total_checks
    );
    assert_eq!(result.detail_lines.len(), 3);
    assert_eq!(
        result.detail_lines[0],
        format!("Status: {}", result.status_label)
    );
    assert!(
        result.detail_lines[2].starts_with("Saved to: "),
        "unexpected save line: {:?}",
        result.detail_lines
    );
    assert!(result.report_body.contains("Game Setup Intake:"));
    assert!(!result.report_body.starts_with("# Game Files Scan Report"));
}

#[test]
fn test_run_game_setup_scan_and_write_report_reports_non_compliant_dds_and_ba2_textures() {
    use classic_scangame_core::test_support::{
        SyntheticBa2Entry, build_ba2_dx10, build_dds_header,
    };

    let root = TempDir::new().expect("temp dir");
    let game_root = root.path().join("Starfield");
    let docs_root = root.path().join("Docs");
    let textures_dir = game_root.join("Data").join("Textures").join("armor");
    fs::create_dir_all(&textures_dir).expect("textures dir");
    fs::create_dir_all(&docs_root).expect("docs dir");
    fs::write(game_root.join("Starfield.exe"), b"stub").expect("exe");
    fs::write(docs_root.join("Starfield.ini"), "[General]\n").expect("ini");

    fs::write(
        textures_dir.join("valid_rect.dds"),
        build_dds_header(1024, 512, false),
    )
    .expect("valid dds");
    fs::write(
        textures_dir.join("invalid_odd.dds"),
        build_dds_header(1023, 511, false),
    )
    .expect("invalid odd dds");
    fs::write(
        textures_dir.join("invalid_mod2.dds"),
        build_dds_header(1022, 512, false),
    )
    .expect("invalid mod2 dds");
    fs::write(
        game_root.join("Data").join("Mod - Textures.ba2"),
        build_ba2_dx10(
            7,
            &[
                SyntheticBa2Entry {
                    name: r"textures\mod\valid_square.dds",
                    width: 1024,
                    height: 1024,
                    chunk_count: 1,
                },
                SyntheticBa2Entry {
                    name: r"textures\mod\invalid_width.dds",
                    width: 1023,
                    height: 512,
                    chunk_count: 1,
                },
            ],
            true,
        ),
    )
    .expect("ba2");

    let settings = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Managed Game: Starfield\n",
            "  Game Version: Original\n",
            "  Game Folder Path: '{}'\n",
            "  Game EXE Path: '{}'\n",
            "  Documents Folder Path: '{}'\n",
        ),
        game_root.display(),
        game_root.join("Starfield.exe").display(),
        docs_root.display(),
    );
    fs::write(root.path().join("CLASSIC Settings.yaml"), settings).expect("settings");

    let result = run_game_setup_scan_and_write_report(&root.path().display().to_string());

    assert!(result.report_written, "error: {}", result.write_error);
    assert!(result.requires_attention);
    assert_eq!(result.severity, "warning");
    assert_eq!(result.total_checks, 13);
    assert_eq!(
        result.passed_checks
            + result.warning_checks
            + result.failed_checks
            + result.action_required_checks
            + result.skipped_checks
            + result.unsupported_checks,
        result.total_checks
    );
    assert!(result.failed_checks >= 1);
    assert!(result.headline.contains("13 checks (issues found)"));
    assert!(result.report_body.contains("[failed] texture_dimensions:"));
    assert!(
        result
            .report_body
            .contains("Data/Textures/armor/invalid_odd.dds (1023x511")
    );
    assert!(
        result
            .report_body
            .contains("Data/Textures/armor/invalid_mod2.dds (1022x512")
    );
    assert!(
        result
            .report_body
            .contains("Data/Mod - Textures.ba2 :: textures/mod/invalid_width.dds (1023x512")
    );
    assert!(!result.report_body.contains("valid_rect.dds"));
    assert!(!result.report_body.contains("valid_square.dds"));

    let written = fs::read_to_string(&result.report_path).expect("read report");
    assert!(written.starts_with("# Game Files Scan Report\n\n"));
    assert!(written.contains("Data/Textures/armor/invalid_odd.dds (1023x511"));
    assert!(
        written.contains("Data/Mod - Textures.ba2 :: textures/mod/invalid_width.dds (1023x512")
    );
}

#[test]
fn test_run_game_setup_scan_and_write_report_preserves_intake_diagnostics_on_write_failure() {
    let root = TempDir::new().expect("temp dir");
    fs::write(root.path().join("Game Setup Reports"), b"file blocks dir").expect("blocker");

    let result = run_game_setup_scan_and_write_report(&root.path().display().to_string());

    assert!(!result.report_written);
    assert_eq!(result.severity, "warning");
    assert!(result.report_path.is_empty());
    assert!(result.report_filename.is_empty());
    assert!(!result.write_error.is_empty());
    assert!(result.headline.ends_with(" — report not saved"));
    assert!(result.total_checks > 0);
    assert_eq!(
        result.passed_checks
            + result.warning_checks
            + result.failed_checks
            + result.action_required_checks
            + result.skipped_checks
            + result.unsupported_checks,
        result.total_checks
    );
    assert!(
        result
            .detail_lines
            .last()
            .is_some_and(|line| line.starts_with("Could not save report: "))
    );
    assert!(result.report_body.contains("Game Setup Intake:"));
}

#[test]
fn test_game_setup_scan_outcome_to_dto_projects_six_states_and_fatal_error() {
    use classic_scangame_core::{
        GameSetupCheck, GameSetupCheckKind, GameSetupCheckState, GameSetupIntakeResult,
        GameSetupIntakeStatus, GameSetupReportError, GameSetupResolvedPaths, GameSetupScanOutcome,
        GameSetupVersionFacts, WrittenGameSetupReport,
    };

    let mut intake = GameSetupIntakeResult {
        status: GameSetupIntakeStatus::ActionRequired,
        game_id: GameId::Fallout4,
        paths: GameSetupResolvedPaths::default(),
        path_updates: Vec::new(),
        version: GameSetupVersionFacts::default(),
        checks: vec![
            GameSetupCheck::new(
                GameSetupCheckKind::GamePath,
                GameSetupCheckState::Passed,
                "p",
            ),
            GameSetupCheck::new(
                GameSetupCheckKind::DocumentsPath,
                GameSetupCheckState::Warning,
                "w",
            ),
            GameSetupCheck::new(
                GameSetupCheckKind::ExecutableHash,
                GameSetupCheckState::Failed,
                "f",
            ),
            GameSetupCheck::new(
                GameSetupCheckKind::RegistryMetadata,
                GameSetupCheckState::ActionRequired,
                "a",
            ),
            GameSetupCheck::new(
                GameSetupCheckKind::AddressLibrary,
                GameSetupCheckState::Skipped,
                "s",
            ),
            GameSetupCheck::new(
                GameSetupCheckKind::XseVersion,
                GameSetupCheckState::Unsupported,
                "u",
            ),
        ],
        actions: Vec::new(),
        fatal_errors: Vec::new(),
        rendered_report: String::new(),
    };
    intake.rendered_report = intake.render_report();
    let expected_body = intake.rendered_report.clone();

    let dto = game_setup_scan_outcome_to_dto(GameSetupScanOutcome {
        report: Ok(WrittenGameSetupReport {
            path: PathBuf::from(r"C:\CLASSIC\Game Setup Reports\GameFiles-2026-04-15-09-30-45.md"),
            filename: "GameFiles-2026-04-15-09-30-45.md".to_string(),
            content: "# Game Files Scan Report\n".to_string(),
            requires_attention: intake.requires_attention(),
            total_checks: intake.total_checks(),
        }),
        intake,
    });
    assert_eq!(dto.severity, "warning");
    assert_eq!(dto.status_label, "action required");
    assert_eq!(dto.total_checks, 6);
    assert_eq!(dto.passed_checks, 1);
    assert_eq!(dto.warning_checks, 1);
    assert_eq!(dto.failed_checks, 1);
    assert_eq!(dto.action_required_checks, 1);
    assert_eq!(dto.skipped_checks, 1);
    assert_eq!(dto.unsupported_checks, 1);
    assert_eq!(dto.report_body, expected_body);

    let mut fatal = GameSetupIntakeResult {
        status: GameSetupIntakeStatus::FatalError,
        game_id: GameId::Fallout4VR,
        paths: GameSetupResolvedPaths::default(),
        path_updates: Vec::new(),
        version: GameSetupVersionFacts::default(),
        checks: Vec::new(),
        actions: Vec::new(),
        fatal_errors: vec!["worker panicked".to_string()],
        rendered_report: String::new(),
    };
    fatal.rendered_report = fatal.render_report();
    let fatal_dto = game_setup_scan_outcome_to_dto(GameSetupScanOutcome {
        intake: fatal,
        report: Err(GameSetupReportError::TaskPanicked("boom".to_string())),
    });
    assert_eq!(fatal_dto.severity, "failure");
    assert_eq!(fatal_dto.status_label, "fatal error");
    assert_eq!(
        fatal_dto.headline,
        "Game Setup scan failed: worker panicked"
    );
    assert!(!fatal_dto.report_written);
    assert!(fatal_dto.write_error.contains("boom"));
}

#[test]
fn test_validate_and_normalize_game_setup_paths_enforce_restricted_docs_and_sync_ini_folder() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("tmp-bridge-scangame-tests");
    fs::create_dir_all(&base).unwrap();
    let temp = tempfile::tempdir_in(&base).unwrap();

    let game_dir = temp.path().join("Fallout 4 VR");
    let docs_dir = temp.path().join("My Games").join("Fallout4VR");
    let restricted_docs = temp.path().join("AppData").join("Fallout4VR");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&docs_dir).unwrap();
    fs::create_dir_all(&restricted_docs).unwrap();

    let ok = validate_game_setup_paths(
        "Fallout4VR",
        true,
        &game_dir.to_string_lossy(),
        true,
        &docs_dir.to_string_lossy(),
    );
    assert!(ok.is_valid);
    assert_eq!(ok.xse_loader_name, "f4sevr_loader.exe");
    assert!(ok.game_root_error.is_empty());
    assert!(ok.docs_root_error.is_empty());

    let blocked = validate_game_setup_paths(
        "Fallout4VR",
        true,
        &game_dir.to_string_lossy(),
        true,
        &restricted_docs.to_string_lossy(),
    );
    assert!(!blocked.is_valid);
    assert!(blocked.game_root_error.is_empty());
    assert!(blocked.docs_root_error.contains("restricted"));

    let normalized = normalize_accepted_game_setup_paths(
        "Fallout4VR",
        "VR",
        &game_dir.to_string_lossy(),
        &docs_dir.to_string_lossy(),
        "",
    );
    assert_eq!(normalized.game_root, game_dir.to_string_lossy());
    assert_eq!(
        normalized.game_executable,
        game_dir.join("Fallout4VR.exe").to_string_lossy()
    );
    assert_eq!(normalized.documents_root, docs_dir.to_string_lossy());
    assert_eq!(normalized.ini_folder, docs_dir.to_string_lossy());
}
