use super::*;
use std::fs;
use std::path::Path;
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
    assert_eq!(result.total_checks, 13);
    assert!(
        result
            .rendered_report
            .contains("[failed] texture_dimensions:")
    );
    assert!(
        result
            .rendered_report
            .contains("Data/Textures/armor/invalid_odd.dds (1023x511")
    );
    assert!(
        result
            .rendered_report
            .contains("Data/Textures/armor/invalid_mod2.dds (1022x512")
    );
    assert!(
        result
            .rendered_report
            .contains("Data/Mod - Textures.ba2 :: textures/mod/invalid_width.dds (1023x512")
    );
    assert!(!result.rendered_report.contains("valid_rect.dds"));
    assert!(!result.rendered_report.contains("valid_square.dds"));

    let written = fs::read_to_string(&result.report_path).expect("read report");
    assert!(written.contains("Data/Textures/armor/invalid_odd.dds (1023x511"));
    assert!(
        written.contains("Data/Mod - Textures.ba2 :: textures/mod/invalid_width.dds (1023x512")
    );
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
