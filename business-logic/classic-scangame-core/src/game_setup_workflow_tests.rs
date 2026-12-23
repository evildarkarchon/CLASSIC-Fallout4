use super::*;
use crate::game_setup_intake::{
    GameSetupIntakeStatus, GameSetupResolvedPaths, GameSetupVersionFacts,
};
use classic_user_settings_core::{UserSettings, UserSettingsUpdate};
use tempfile::TempDir;

#[test]
fn xse_loader_name_matches_active_game() {
    assert_eq!(
        game_setup_xse_loader_name(GameId::Fallout4),
        "f4se_loader.exe"
    );
    assert_eq!(
        game_setup_xse_loader_name(GameId::Fallout4VR),
        "f4sevr_loader.exe"
    );
}

#[test]
fn validate_game_setup_paths_blocks_restricted_locations_for_both_roots() {
    // Place the temporary directory under `target/` rather than the OS temp dir,
    // because Windows `%TEMP%` lives under `AppData\Local\Temp` (a restricted location).
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("tmp-scangame-tests");
    std::fs::create_dir_all(&base).unwrap();
    let temp = tempfile::tempdir_in(&base).unwrap();
    let game_dir = temp.path().join("Fallout 4");
    let docs_dir = temp.path().join("My Games").join("Fallout4");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::write(game_dir.join("f4se_loader.exe"), b"stub").unwrap();

    let ok = validate_game_setup_paths(
        GameId::Fallout4,
        Some(game_dir.to_str().unwrap()),
        Some(docs_dir.to_str().unwrap()),
    );
    assert!(
        ok.is_valid(),
        "expected non-restricted test dirs to validate: {ok:?}"
    );
    assert_eq!(ok.xse_loader_name, "f4se_loader.exe");
    assert!(ok.xse_loader_found);

    // Restricted directory inside temp (contains "Program Files" / "AppData" segments).
    let restricted_game = temp.path().join("Program Files").join("Fallout 4");
    let restricted_docs = temp.path().join("AppData").join("Fallout4");
    std::fs::create_dir_all(&restricted_game).unwrap();
    std::fs::create_dir_all(&restricted_docs).unwrap();

    let blocked = validate_game_setup_paths(
        GameId::Fallout4VR,
        Some(restricted_game.to_str().unwrap()),
        Some(restricted_docs.to_str().unwrap()),
    );
    assert!(!blocked.is_valid());
    assert_eq!(blocked.xse_loader_name, "f4sevr_loader.exe");
    assert_eq!(
        blocked.game_root_error,
        Some(GameSetupPathFieldError::RestrictedLocation)
    );
    assert_eq!(
        blocked.docs_root_error,
        Some(GameSetupPathFieldError::RestrictedLocation)
    );
}

#[test]
fn validate_game_setup_paths_distinguishes_missing_and_non_directory_inputs() {
    let temp = TempDir::new().unwrap();
    let file_path = temp.path().join("file.txt");
    std::fs::write(&file_path, "not a directory").unwrap();

    let missing = validate_game_setup_paths(GameId::Fallout4, Some("   "), Some(""));
    assert_eq!(
        missing.game_root_error,
        Some(GameSetupPathFieldError::Missing)
    );
    assert_eq!(
        missing.docs_root_error,
        Some(GameSetupPathFieldError::Missing)
    );

    let not_dir =
        validate_game_setup_paths(GameId::Fallout4, Some(file_path.to_str().unwrap()), None);
    assert_eq!(
        not_dir.game_root_error,
        Some(GameSetupPathFieldError::NotDirectory)
    );
    assert_eq!(not_dir.docs_root_error, None);
}

#[test]
fn accepted_game_setup_paths_normalizes_exe_and_syncs_ini_folder() {
    let temp = TempDir::new().unwrap();
    let game_dir = temp.path().join("Fallout 4");
    let docs_dir = temp.path().join("My Games").join("Fallout4");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();

    let accepted = normalize_accepted_game_setup_paths(
        GameId::Fallout4,
        "auto",
        Some(&game_dir),
        Some(&docs_dir),
        None,
    );
    assert_eq!(
        accepted.game_root.as_deref(),
        Some(game_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        accepted.game_executable.as_deref(),
        Some(game_dir.join("Fallout4.exe").to_string_lossy().as_ref())
    );
    assert_eq!(
        accepted.documents_root.as_deref(),
        Some(docs_dir.to_string_lossy().as_ref())
    );
    assert_eq!(accepted.ini_folder, accepted.documents_root);

    // VR resolves Fallout4VR.exe under game_root.
    let vr_accepted =
        normalize_accepted_game_setup_paths(GameId::Fallout4VR, "VR", Some(&game_dir), None, None);
    assert_eq!(
        vr_accepted.game_executable.as_deref(),
        Some(game_dir.join("Fallout4VR.exe").to_string_lossy().as_ref())
    );
    assert_eq!(vr_accepted.documents_root, None);
    assert_eq!(vr_accepted.ini_folder, None);
}

#[test]
fn build_accepted_game_setup_paths_update_eliminates_ini_folder_alias_conflict() {
    let root = TempDir::new().unwrap();
    let game_dir = root.path().join("Game");
    let old_docs = root.path().join("OldDocs");
    let new_docs = root.path().join("NewDocs");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&old_docs).unwrap();
    std::fs::create_dir_all(&new_docs).unwrap();

    // Seed User Settings with an existing INI Folder Path.
    let initial = UserSettings::open(root.path());
    let seed = UserSettingsUpdate::new()
        .with_documents_root(Some(old_docs.to_string_lossy().into_owned()))
        .with_ini_folder(Some(old_docs.to_string_lossy().into_owned()));
    let _ = UserSettings::commit_update(root.path(), initial.revision(), seed).unwrap();

    // Apply accepted paths via the shared workflow builder.
    let reopened = UserSettings::open(root.path());
    let update = build_accepted_game_setup_paths_update(
        GameId::Fallout4,
        "auto",
        Some(&game_dir),
        Some(&new_docs),
        None,
    );
    let _ = UserSettings::commit_update(root.path(), reopened.revision(), update).unwrap();

    // Reopening must produce no canonical_alias_conflict_ini_folder diagnostic
    // and must carry both the normalized game executable and updated docs root.
    let after = UserSettings::open(root.path());
    assert!(
        !after
            .diagnostics()
            .iter()
            .any(|d| d.code() == "canonical_alias_conflict_ini_folder"),
        "expected ini_folder sync to prevent canonical alias conflict; diagnostics: {:?}",
        after.diagnostics()
    );
    assert_eq!(
        after.game_setup_settings().game_executable(),
        Some(game_dir.join("Fallout4.exe").to_string_lossy().as_ref())
    );
    assert_eq!(
        after.game_setup_settings().documents_root(),
        Some(new_docs.to_string_lossy().as_ref())
    );
}

#[test]
fn run_game_setup_scan_and_write_report_for_installation_sync_publishes_report() {
    let root = TempDir::new().unwrap();
    let outcome = run_game_setup_scan_and_write_report_for_installation_sync(root.path());
    let written = outcome
        .report
        .expect("report write should succeed for writable installation root");
    assert!(written.path.is_file());
    assert_eq!(
        written.path.parent(),
        Some(root.path().join("Game Setup Reports").as_path())
    );
    assert!(written.filename.starts_with("GameFiles-"));
    assert!(written.filename.ends_with(".md"));
    assert!(!written.filename.ends_with("-AUTOSCAN.md"));
    // Canonical hyphenated timestamp (YYYY-MM-DD-HH-MM-SS), never underscore.
    assert!(!written.filename.contains('_'));
    assert_eq!(written.total_checks, outcome.intake.total_checks());
    assert_eq!(
        written.requires_attention,
        outcome.intake.requires_attention()
    );
}

#[test]
fn game_setup_scan_and_write_report_includes_texture_compliance_while_startup_intake_stays_fast() {
    use crate::test_support::{SyntheticBa2Entry, build_ba2_dx10, build_dds_header};

    let root = TempDir::new().unwrap();
    let game_dir = root.path().join("StarfieldGame");
    let docs_dir = root.path().join("StarfieldDocs");
    let textures_dir = game_dir.join("Data").join("Textures").join("props");
    std::fs::create_dir_all(&textures_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::write(game_dir.join("Starfield.exe"), b"stub").unwrap();
    std::fs::write(docs_dir.join("Starfield.ini"), "[General]\n").unwrap();
    std::fs::write(docs_dir.join("StarfieldPrefs.ini"), "[General]\n").unwrap();
    std::fs::write(
        docs_dir.join("StarfieldCustom.ini"),
        "[Archive]\nbInvalidateOlderFiles=1\nsResourceDataDirsFinal=\n",
    )
    .unwrap();

    // Seed compliant + non-compliant unpacked DDS textures and a BA2 DX10 archive.
    std::fs::write(
        textures_dir.join("valid_rect.dds"),
        build_dds_header(1024, 512, false),
    )
    .unwrap();
    std::fs::write(
        textures_dir.join("invalid_odd.dds"),
        build_dds_header(1023, 511, false),
    )
    .unwrap();
    std::fs::write(
        textures_dir.join("invalid_mod2.dds"),
        build_dds_header(1022, 512, false),
    )
    .unwrap();
    std::fs::write(
        game_dir.join("Data").join("CustomMod - Textures.ba2"),
        build_ba2_dx10(
            7,
            &[
                SyntheticBa2Entry {
                    name: r"textures\custom\ok.dds",
                    width: 1024,
                    height: 1024,
                    chunk_count: 1,
                },
                SyntheticBa2Entry {
                    name: r"textures\custom\bad_width.dds",
                    width: 1023,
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
        ),
        game_dir.display(),
        game_dir.join("Starfield.exe").display(),
        docs_dir.display(),
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    // Fast startup intake must NOT run the full texture scan.
    let startup_intake = run_game_setup_intake_for_installation(root.path());
    assert!(
        !startup_intake
            .checks
            .iter()
            .any(|check| check.kind == GameSetupCheckKind::TextureDimensions),
        "startup intake should stay fast and omit full texture dimension scan"
    );

    // Full Game Files scan-and-write MUST scan unpacked DDS + BA2 DX10 and list every violation.
    let outcome = run_game_setup_scan_and_write_report_for_installation_sync(root.path());

    let texture_check = outcome
        .intake
        .checks
        .iter()
        .find(|check| check.kind == GameSetupCheckKind::TextureDimensions)
        .expect("scan outcome should include texture_dimensions check");
    assert_eq!(texture_check.state, GameSetupCheckState::Failed);
    assert_eq!(texture_check.details.len(), 3);
    assert!(
        texture_check
            .message
            .contains("3 texture dimension compliance issues (2 unpacked DDS, 1 BA2 DX10)")
    );

    let written = outcome.report.expect("report write should succeed");
    let markdown = std::fs::read_to_string(&written.path).unwrap();
    assert!(markdown.contains("[failed] texture_dimensions:"));
    assert!(markdown.contains("Data/Textures/props/invalid_odd.dds (1023x511"));
    assert!(markdown.contains("Data/Textures/props/invalid_mod2.dds (1022x512"));
    assert!(
        markdown
            .contains("Data/CustomMod - Textures.ba2 :: textures/custom/bad_width.dds (1023x512")
    );
    assert!(!markdown.contains("valid_rect.dds"));
    assert!(!markdown.contains("textures/custom/ok.dds"));
}

#[test]
fn game_setup_scan_and_write_report_passes_texture_check_when_all_textures_compliant() {
    use crate::test_support::{SyntheticBa2Entry, build_ba2_dx10, build_dds_header};

    let root = TempDir::new().unwrap();
    let game_dir = root.path().join("StarfieldGame");
    let docs_dir = root.path().join("StarfieldDocs");
    let textures_dir = game_dir.join("Data").join("Textures");
    std::fs::create_dir_all(&textures_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::write(game_dir.join("Starfield.exe"), b"stub").unwrap();
    std::fs::write(
        textures_dir.join("ok_rect.dds"),
        build_dds_header(1024, 512, false),
    )
    .unwrap();
    std::fs::write(
        game_dir.join("Data").join("Clean - Textures.ba2"),
        build_ba2_dx10(
            8,
            &[SyntheticBa2Entry {
                name: r"textures\ok_square.dds",
                width: 1024,
                height: 1024,
                chunk_count: 1,
            }],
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
        ),
        game_dir.display(),
        game_dir.join("Starfield.exe").display(),
        docs_dir.display(),
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    let settings = UserSettings::open(root.path())
        .game_setup_settings()
        .clone();
    let outcome = classic_shared_core::get_runtime()
        .block_on(run_game_setup_scan_and_write_report(root.path(), settings));
    let texture_check = outcome
        .intake
        .checks
        .iter()
        .find(|check| check.kind == GameSetupCheckKind::TextureDimensions)
        .expect("scan outcome should include texture_dimensions check");
    assert_eq!(texture_check.state, GameSetupCheckState::Passed);
    assert!(texture_check.details.is_empty());

    let written = outcome.report.expect("report write should succeed");
    assert!(written.path.is_file());
    assert_eq!(
        written.path.parent(),
        Some(root.path().join("Game Setup Reports").as_path())
    );
    assert!(written.content.contains("[passed] texture_dimensions:"));
}

#[test]
fn run_game_setup_scan_and_write_report_panic_returns_in_memory_fatal_error_without_disk_io() {
    let outcome =
        classic_shared_core::get_runtime().block_on(run_game_setup_scan_and_write_report_with(
            GameId::Fallout4VR,
            "VR".to_string(),
            || -> GameSetupScanOutcome {
                panic!("simulated worker panic");
            },
        ));

    assert_eq!(outcome.intake.status, GameSetupIntakeStatus::FatalError);
    assert_eq!(outcome.intake.game_id, GameId::Fallout4VR);
    assert_eq!(outcome.intake.paths, GameSetupResolvedPaths::default());
    assert!(outcome.intake.path_updates.is_empty());
    assert_eq!(
        outcome.intake.version,
        GameSetupVersionFacts {
            requested: "VR".to_string(),
            selected: "VR".to_string(),
            ..GameSetupVersionFacts::default()
        }
    );
    assert!(outcome.intake.checks.is_empty());
    assert!(outcome.intake.actions.is_empty());
    assert!(outcome.intake.has_errors());
    assert!(outcome.intake.requires_attention());
    assert_eq!(outcome.intake.fatal_errors.len(), 1);
    assert!(
        outcome.intake.fatal_errors[0].contains("Game Setup scan task panicked:"),
        "unexpected fatal error: {:?}",
        outcome.intake.fatal_errors
    );
    assert!(
        outcome.intake.fatal_errors[0].contains("simulated worker panic"),
        "expected panic payload in fatal error: {:?}",
        outcome.intake.fatal_errors
    );
    assert_eq!(
        outcome.intake.rendered_report,
        outcome.intake.render_report()
    );
    assert!(
        outcome
            .intake
            .rendered_report
            .contains("Game Setup Intake: Fallout4VR (fatal_error)")
    );

    let display = outcome.display_content();
    assert_eq!(display.severity, crate::GameSetupDisplaySeverity::Failure);
    assert_eq!(display.status, GameSetupIntakeStatus::FatalError);
    assert_eq!(display.status_label, "fatal error");
    assert!(
        display
            .headline
            .starts_with("Game Setup scan failed: Game Setup scan task panicked:"),
        "unexpected panic display headline: {}",
        display.headline
    );
    assert!(display.headline.contains("simulated worker panic"));
    assert_eq!(display.report_body, outcome.intake.rendered_report);
    assert!(!display.report_written);

    let err = outcome
        .report
        .expect_err("panicked worker must return Err(GameSetupReportError::TaskPanicked)");
    assert!(
        matches!(&err, GameSetupReportError::TaskPanicked(detail) if detail.contains("simulated worker panic")),
        "expected TaskPanicked with panic detail, got: {err:?}"
    );
    assert!(err.to_string().contains("Game Setup scan task panicked:"));
}

#[test]
fn run_game_setup_intake_for_installation_uses_installed_main_yaml_version_registry() {
    use crate::pe_version::test_support::versioned_pe_bytes;
    use classic_file_io_core::FileHasher;

    let root = TempDir::new().unwrap();
    let game_dir = root.path().join("Fallout4");
    let docs_dir = root.path().join("Docs");
    let plugins_dir = game_dir.join("Data").join("F4SE").join("Plugins");
    let databases_dir = root.path().join("CLASSIC Data").join("databases");
    std::fs::create_dir_all(&plugins_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::create_dir_all(&databases_dir).unwrap();

    std::fs::write(docs_dir.join("Fallout4.ini"), "[General]\n").unwrap();
    std::fs::write(docs_dir.join("Fallout4Prefs.ini"), "[General]\n").unwrap();
    std::fs::write(docs_dir.join("Fallout4Custom.ini"), "[Archive]\n").unwrap();

    let exe_path = game_dir.join("Fallout4.exe");
    std::fs::write(&exe_path, versioned_pe_bytes((1, 11, 888, 0))).unwrap();
    let exe_hash = FileHasher::hash_file(&exe_path).unwrap();
    std::fs::write(
        game_dir.join("f4se_loader.exe"),
        versioned_pe_bytes((0, 0, 7, 88)),
    )
    .unwrap();
    std::fs::write(
        game_dir.join("f4se_1_11_888.dll"),
        versioned_pe_bytes((0, 0, 7, 88)),
    )
    .unwrap();
    std::fs::write(plugins_dir.join("version-1-11-888-0.bin"), b"addrlib").unwrap();

    let custom_main_yaml = format!(
        r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.2.0"
  version_date: "2026-07-17"
CLASSIC_Interface:
  autoscan_text_Fallout4: "Custom workflow test"
catch_log_records: []
Version_Registry:
  schema_version: "1.0"
  versions:
    - id: "FO4_AE"
      game: "Fallout4"
      is_vr: false
      version: "1.11.888.0"
      display_name: "Fallout 4 Installed Custom AE"
      short_name: "AE"
      description: "Custom installed AE entry"
      docs_name: "Fallout4"
      steam_id: 377160
      exe_hash: "{exe_hash}"
      address_library:
        filename: "version-1-11-888-0.bin"
        format: "ae_bin"
        nexus_url: "https://example.invalid"
      xse:
        acronym: "F4SE"
        full_name: "Fallout 4 Script Extender"
        compatible_version: "0.7.88"
        runtime_versions:
          "1.11.888": "0.7.88"
        loader: "f4se_loader.exe"
        file_count: 1
      compatible_range:
        min: "1.11.800.0"
        max: "1.11.999.0"
      priority: 300
      deprecated: false
  unknown_version_handling:
    strategy: "nearest_match"
    defaults:
      Fallout4: "FO4_AE"
    log_level: "warning"
"#
    );
    std::fs::write(databases_dir.join("CLASSIC Main.yaml"), custom_main_yaml).unwrap();

    let settings_yaml = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Managed Game: Fallout 4\n",
            "  Game Version: auto\n",
            "  Game Folder Path: '{}'\n",
            "  Documents Folder Path: '{}'\n",
        ),
        game_dir.display(),
        docs_dir.display(),
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    let intake = run_game_setup_intake_for_installation(root.path());
    assert_eq!(intake.status, GameSetupIntakeStatus::Ready);
    assert_eq!(
        intake.version.registry_display_name.as_deref(),
        Some("Fallout 4 Installed Custom AE")
    );
    for kind in [
        GameSetupCheckKind::ExecutableVersion,
        GameSetupCheckKind::ExecutableHash,
        GameSetupCheckKind::XseVersion,
        GameSetupCheckKind::XseLoaderVersion,
        GameSetupCheckKind::AddressLibrary,
    ] {
        let check = intake
            .checks
            .iter()
            .find(|check| check.kind == kind)
            .unwrap_or_else(|| panic!("missing check {kind:?}"));
        assert_eq!(
            check.state,
            GameSetupCheckState::Passed,
            "expected {kind:?} to pass from installed Main YAML; got {check:?}"
        );
    }

    let outcome = run_game_setup_scan_and_write_report_for_installation_sync(root.path());
    assert_eq!(
        outcome.intake.version.registry_display_name.as_deref(),
        Some("Fallout 4 Installed Custom AE")
    );
    assert!(outcome.report.is_ok());
}

#[test]
fn run_game_setup_intake_from_settings_resolves_xse_log_hint_from_installed_main_yaml() {
    let root = TempDir::new().unwrap();
    let game_dir = root.path().join("Fallout4");
    let docs_dir = root.path().join("Docs");
    let databases_dir = root.path().join("CLASSIC Data").join("databases");
    let xse_docs_dir = docs_dir.join("F4SE_CUSTOM");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&xse_docs_dir).unwrap();
    std::fs::create_dir_all(&databases_dir).unwrap();

    let exe_path = game_dir.join("Fallout4Custom.exe");
    std::fs::write(&exe_path, b"stub").unwrap();
    let plugin_dir = game_dir.join("Data").join("F4SE_CUSTOM").join("Plugins");
    std::fs::write(
        xse_docs_dir.join("f4se_custom.log"),
        format!("plugin directory = {}\n", plugin_dir.display()),
    )
    .unwrap();

    let custom_main_yaml = r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.2.0"
  version_date: "2026-07-17"
CLASSIC_Interface:
  autoscan_text_Fallout4: "Custom XSE log hint test"
catch_log_records: []
Version_Registry:
  schema_version: "1.0"
  versions:
    - id: "FO4_OG"
      game: "Fallout4"
      is_vr: false
      version: "1.10.163.0"
      display_name: "Fallout 4 Custom XSE"
      short_name: "OG"
      description: "Custom XSE acronym"
      docs_name: "Fallout4Custom"
      steam_id: 377160
      exe_hash: null
      xse:
        acronym: "F4SE_CUSTOM"
        full_name: "Custom Script Extender"
        compatible_version: "0.6.23"
        loader: "f4se_loader.exe"
        file_count: 1
      priority: 100
      deprecated: false
  unknown_version_handling:
    strategy: "nearest_match"
    defaults:
      Fallout4: "FO4_OG"
    log_level: "warning"
"#;
    std::fs::write(databases_dir.join("CLASSIC Main.yaml"), custom_main_yaml).unwrap();

    // Save only Documents Folder Path (no Game Folder Path) so intake must discover
    // game_root from the XSE log hint resolved via the installed Main YAML's custom acronym.
    let settings_yaml = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Managed Game: Fallout 4\n",
            "  Game Version: Original\n",
            "  Documents Folder Path: '{}'\n",
        ),
        docs_dir.display(),
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    let intake = run_game_setup_intake_for_installation(root.path());
    assert_eq!(intake.paths.game_root.as_deref(), Some(game_dir.as_path()));
}

#[test]
fn run_game_setup_intake_falls_back_fail_soft_to_embedded_when_installed_main_yaml_is_unusable() {
    use crate::pe_version::test_support::versioned_pe_bytes;

    let root = TempDir::new().unwrap();
    let game_dir = root.path().join("Fallout4");
    let docs_dir = root.path().join("Docs");
    let databases_dir = root.path().join("CLASSIC Data").join("databases");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::create_dir_all(&databases_dir).unwrap();
    std::fs::write(
        game_dir.join("Fallout4.exe"),
        versioned_pe_bytes((1, 10, 163, 0)),
    )
    .unwrap();
    std::fs::write(
        databases_dir.join("CLASSIC Main.yaml"),
        "schema_version: \"2.0\"\nCLASSIC_Info:\n  version: \"9.2.0\"\nVersion_Registry:\n  versions: []\n",
    )
    .unwrap();

    let settings_yaml = format!(
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Managed Game: Fallout 4\n",
            "  Game Version: auto\n",
            "  Game Folder Path: '{}'\n",
            "  Documents Folder Path: '{}'\n",
        ),
        game_dir.display(),
        docs_dir.display(),
    );
    std::fs::write(root.path().join("CLASSIC Settings.yaml"), settings_yaml).unwrap();

    let intake = run_game_setup_intake_for_installation(root.path());
    assert_eq!(intake.version.registry_id.as_deref(), Some("FO4_OG"));
}

#[test]
fn normalize_accepted_game_setup_paths_normalizes_fallout4vr_auto_and_explicit_selections() {
    let temp = TempDir::new().unwrap();
    let game_dir = temp.path().join("Fallout 4 VR");
    std::fs::create_dir_all(&game_dir).unwrap();

    let vr_auto = normalize_accepted_game_setup_paths(
        GameId::Fallout4VR,
        "auto",
        Some(&game_dir),
        None,
        None,
    );
    assert_eq!(
        vr_auto.game_executable.as_deref(),
        Some(game_dir.join("Fallout4VR.exe").to_string_lossy().as_ref())
    );

    let vr_explicit_og = normalize_accepted_game_setup_paths(
        GameId::Fallout4VR,
        "Original",
        Some(&game_dir),
        None,
        None,
    );
    assert_eq!(
        vr_explicit_og.game_executable.as_deref(),
        Some(game_dir.join("Fallout4.exe").to_string_lossy().as_ref())
    );
}
