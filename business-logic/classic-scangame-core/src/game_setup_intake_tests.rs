use super::*;
use classic_shared_core::version::pe_version::test_support::versioned_pe_bytes;
use classic_user_settings_core::{
    UserSettings, UserSettingsUpdate, UserSettingsUpdateField, UserSettingsUpdatePreview,
};
use classic_version_registry_core::VersionRegistry;
use classic_vocabulary::{Vocabulary, assert_vocabulary_conformance};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

fn setup_roots() -> (TempDir, PathBuf, PathBuf) {
    let temp = TempDir::new().expect("temp dir");
    let game_root = temp.path().join("Fallout4");
    let docs_root = temp.path().join("Docs");
    fs::create_dir_all(&game_root).expect("game root");
    fs::create_dir_all(&docs_root).expect("docs root");
    fs::write(game_root.join("Fallout4.exe"), b"not a real pe").expect("fake exe");
    (temp, game_root, docs_root)
}

fn write_valid_docs_inis(docs_root: &Path) {
    fs::write(docs_root.join("Fallout4.ini"), "[General]\n").expect("main ini");
    fs::write(docs_root.join("Fallout4Custom.ini"), "[Archive]\n").expect("custom ini");
    fs::write(docs_root.join("Fallout4Prefs.ini"), "[General]\n").expect("prefs ini");
}

#[test]
fn normalizes_game_setup_version_selection_aliases() {
    assert_eq!(normalize_game_setup_version_selection(""), "auto");
    assert_eq!(normalize_game_setup_version_selection("og"), "Original");
    assert_eq!(normalize_game_setup_version_selection("NG"), "NextGen");
    assert_eq!(
        normalize_game_setup_version_selection("Anniversary Edition"),
        "AnniversaryEdition"
    );
    assert_eq!(normalize_game_setup_version_selection("VR"), "VR");
    assert_eq!(normalize_game_setup_version_selection("nonsense"), "auto");
}

#[test]
fn game_setup_path_detection_treats_blank_values_as_missing() {
    assert_eq!(game_setup_needs_path_detection(None, None), (true, true));
    assert_eq!(
        game_setup_needs_path_detection(Some("C:/Games/Fallout4"), Some("")),
        (false, true)
    );
    assert_eq!(
        game_setup_needs_path_detection(Some("C:/Games/Fallout4"), Some("C:/Docs")),
        (false, false)
    );
}

#[test]
fn docs_relative_path_uses_proton_safe_separator() {
    assert_eq!(docs_relative_path("Fallout4"), "My Games/Fallout4");
    assert_eq!(docs_relative_path("Fallout4VR"), "My Games/Fallout4VR");
}

#[test]
fn optional_setup_fact_builders_preserve_paths_and_ignore_empty_values() {
    let intake = GameSetupIntake::new(GameId::Fallout4, "auto")
        .with_mods_root("D:/Mods")
        .with_custom_scan_input("D:/Crash Logs")
        .with_papyrus_log_path("C:/Logs/Papyrus.0.log");

    assert_eq!(intake.mods_root.as_deref(), Some(Path::new("D:/Mods")));
    assert_eq!(
        intake.custom_scan_input.as_deref(),
        Some(Path::new("D:/Crash Logs"))
    );
    assert_eq!(
        intake.papyrus_log_path.as_deref(),
        Some(Path::new("C:/Logs/Papyrus.0.log"))
    );

    let blank = GameSetupIntake::new(GameId::Fallout4, "auto")
        .with_mods_root("")
        .with_custom_scan_input("")
        .with_papyrus_log_path("");
    assert!(blank.mods_root.is_none());
    assert!(blank.custom_scan_input.is_none());
    assert!(blank.papyrus_log_path.is_none());
}

#[test]
fn from_user_settings_prepares_typed_facts_without_loading_or_writing() {
    let root = tempfile::tempdir().expect("temporary CLASSIC root");
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let content = concat!(
        "schema_version: \"1.0\"\n",
        "CLASSIC_Settings:\n",
        "  Managed Game: Fallout 4\n",
        "  Game Version: NextGen\n",
        "  Game Folder Path: 'C:/Games/Fallout 4'\n",
        "  Game EXE Path: 'C:/Games/Fallout 4/Fallout4Custom.exe'\n",
        "  Documents Folder Path: 'C:/Users/Test/Documents/My Games/Fallout4'\n",
        "  INI Folder Path: 'C:/ModOrganizer/profiles/Fallout 4'\n",
        "  MODS Folder Path: 'D:/Mods'\n",
        "  SCAN Custom Path: 'D:/Crash Logs'\n",
        "  Papyrus Log Path: 'C:/Logs/Papyrus.0.log'\n",
    );
    fs::write(&settings_path, content).expect("write User Settings fixture");
    let bytes_before = fs::read(&settings_path).expect("read fixture before preparation");
    let settings = UserSettings::open(root.path());

    let intake = GameSetupIntake::from_user_settings(settings.game_setup_settings());

    assert_eq!(intake.game_id, GameId::Fallout4);
    assert_eq!(intake.selected_game_version, "NextGen");
    assert_eq!(
        intake.game_root.as_deref(),
        Some(Path::new("C:/Games/Fallout 4"))
    );
    assert_eq!(
        intake.game_exe_path.as_deref(),
        Some(Path::new("C:/Games/Fallout 4/Fallout4Custom.exe"))
    );
    assert_eq!(
        intake.docs_root.as_deref(),
        Some(Path::new("C:/Users/Test/Documents/My Games/Fallout4"))
    );
    assert_eq!(intake.mods_root.as_deref(), Some(Path::new("D:/Mods")));
    assert_eq!(
        intake.custom_scan_input.as_deref(),
        Some(Path::new("D:/Crash Logs"))
    );
    assert_eq!(
        intake.papyrus_log_path.as_deref(),
        Some(Path::new("C:/Logs/Papyrus.0.log"))
    );
    assert_eq!(
        fs::read(settings_path).expect("read fixture after preparation"),
        bytes_before
    );
}

#[test]
fn from_missing_user_settings_still_builds_intake_for_path_detection() {
    let root = tempfile::tempdir().expect("temporary CLASSIC root");
    let settings = UserSettings::open(root.path());

    let intake = GameSetupIntake::from_user_settings(settings.game_setup_settings());

    assert_eq!(intake.game_id, GameId::Fallout4);
    assert_eq!(intake.selected_game_version, "auto");
    assert_eq!(intake.game_root, None);
    assert_eq!(intake.game_exe_path, None);
    assert_eq!(intake.docs_root, None);
    assert_eq!(intake.mods_root, None);
    assert_eq!(intake.custom_scan_input, None);
    assert_eq!(intake.papyrus_log_path, None);
    assert!(!root.path().join("CLASSIC Settings.yaml").exists());
}

#[test]
fn from_user_settings_does_not_resurrect_ini_alias_after_explicit_documents_clear() {
    let root = tempfile::tempdir().expect("temporary CLASSIC root");
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let content = concat!(
        "schema_version: \"1.0\"\n",
        "CLASSIC_Settings:\n",
        "  Documents Folder Path: null\n",
        "  INI Folder Path: 'D:/Stale Documents'\n",
    );
    fs::write(&settings_path, content).expect("write documents conflict fixture");
    let settings = UserSettings::open(root.path());

    let intake = GameSetupIntake::from_user_settings(settings.game_setup_settings());

    assert_eq!(intake.docs_root, None);
    assert_eq!(
        fs::read_to_string(settings_path).expect("read unchanged conflict fixture"),
        content
    );
}

#[test]
fn discovered_path_update_requires_caller_conversion_before_settings_preview() {
    let root = tempfile::tempdir().expect("temporary CLASSIC root");
    let game_root = root.path().join("Fallout 4");
    fs::create_dir(&game_root).expect("create game root");
    let game_executable = game_root.join("Fallout4.exe");
    fs::write(&game_executable, b"not a real PE").expect("write fake game executable");
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    let executable_setting = game_executable.to_string_lossy().replace('\\', "/");
    let content = format!(
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Managed Game: Fallout 4\n  Game Version: Original\n  Game EXE Path: '{executable_setting}'\n"
    );
    fs::write(&settings_path, &content).expect("write User Settings fixture");
    let bytes_before = fs::read(&settings_path).expect("read fixture before intake");
    let settings = UserSettings::open(root.path());

    let result = GameSetupIntake::from_user_settings(settings.game_setup_settings()).run();

    let discovered_game_root = result
        .path_updates
        .iter()
        .find(|update| update.kind == GameSetupPathUpdateKind::GameRoot)
        .expect("configured executable should discover its game root");
    assert_eq!(discovered_game_root.path, game_root);
    assert_eq!(settings.game_setup_settings().game_root(), None);
    assert_eq!(
        fs::read(&settings_path).expect("read after intake"),
        bytes_before
    );

    // Consent remains explicit: the caller selects a proposal and authors the update request.
    let proposed = UserSettingsUpdate::new().with_game_root(Some(
        discovered_game_root
            .path
            .to_str()
            .expect("temporary test path must be valid UTF-8")
            .to_string(),
    ));
    let UserSettingsUpdatePreview::Accepted(accepted) = settings.preview_update(proposed) else {
        panic!("selected discovered path should form a valid settings preview");
    };
    assert!(matches!(
        accepted.fields(),
        [UserSettingsUpdateField::GameRoot(Some(path))]
            if Path::new(path) == game_root.as_path()
    ));
    assert_eq!(
        fs::read(settings_path).expect("read after preview"),
        bytes_before
    );
}

#[test]
fn registry_auto_candidates_keep_fallout4_non_vr() {
    let candidates = registry_auto_candidates(VersionRegistry::embedded(), GameId::Fallout4);

    assert!(
        candidates.iter().any(|info| info.id == "FO4_OG"),
        "expected classic Fallout 4 candidates"
    );
    assert!(
        candidates.iter().all(|info| info.id != "FO4_VR"),
        "Fallout 4 auto detection must not include the VR registry entry"
    );
}

#[test]
fn registry_auto_candidates_prefer_fallout4vr_registry_identity() {
    let candidates = registry_auto_candidates(VersionRegistry::embedded(), GameId::Fallout4VR);

    assert_eq!(registry_game_names(GameId::Fallout4VR)[0], "Fallout4VR");
    assert!(
        candidates.iter().any(|info| info.id == "FO4_VR"),
        "expected the Fallout 4 VR registry entry"
    );
    assert!(
        candidates.iter().all(|info| info.id == "FO4_VR"),
        "Fallout 4 VR auto detection should only consider VR registry metadata"
    );
}

#[test]
fn executable_hash_matching_uses_registry_candidates() {
    let temp = TempDir::new().expect("temp dir");
    let exe_path = temp.path().join("Fallout4VR.exe");
    fs::write(&exe_path, b"registered by hash").expect("fake exe");
    let exe_hash = classic_file_io_core::FileHasher::hash_file(&exe_path).expect("hash fake exe");
    let candidate = VersionInfo {
        id: "FO4_VR".to_string(),
        game: "Fallout4VR".to_string(),
        is_vr: true,
        version: RegistryGameVersion::new(1, 2, 72, 0),
        display_name: "Fallout 4 VR".to_string(),
        short_name: "VR".to_string(),
        description: "Virtual Reality version".to_string(),
        docs_name: "Fallout4VR".to_string(),
        steam_id: 611660,
        address_library: None,
        xse: None,
        compatible_range: None,
        priority: 100,
        deprecated: false,
        exe_hash: Some(exe_hash),
        crashgen_versions: Vec::new(),
    };
    let mut facts = GameSetupVersionFacts::default();

    let matched =
        detect_registry_info_from_exe(&exe_path, &[candidate], &mut facts).expect("hash match");

    assert_eq!(matched.id, "FO4_VR");
    assert_eq!(facts.match_confidence.as_deref(), Some("exact"));
}

#[test]
fn explicit_vr_selection_from_fallout4_uses_vr_executable_docs_and_xse() {
    let temp = TempDir::new().expect("temp dir");
    let game_root = temp.path().join("Fallout4VR");
    let docs_root = temp.path().join("Docs").join("Fallout4VR");
    fs::create_dir_all(&game_root).expect("game root");
    fs::create_dir_all(&docs_root).expect("docs root");
    fs::write(game_root.join("Fallout4VR.exe"), b"not a real pe").expect("fake vr exe");
    fs::write(
        game_root.join("f4sevr_loader.exe"),
        versioned_pe_bytes((0, 0, 6, 20)),
    )
    .expect("vr loader");
    // Real installs name the runtime DLL after the game version it targets.
    fs::write(
        game_root.join("f4sevr_1_2_72.dll"),
        versioned_pe_bytes((0, 0, 6, 20)),
    )
    .expect("vr runtime dll");

    let result = GameSetupIntake::new(GameId::Fallout4, "VR")
        .with_game_root(&game_root)
        .with_docs_root(&docs_root)
        .run();

    assert_eq!(result.status, GameSetupIntakeStatus::Ready);
    assert!(
        !result
            .actions
            .contains(&GameSetupRequiredAction::ChooseGamePath)
    );
    let expected_exe = game_root.join("Fallout4VR.exe");
    assert_eq!(
        result.paths.game_exe_path.as_deref(),
        Some(expected_exe.as_path())
    );
    assert_eq!(result.version.registry_id.as_deref(), Some("FO4_VR"));
    // F4SEVR runtime plugins live under the shared F4SE folder (XSE core's rule).
    let expected_plugins = game_root.join("Data").join("F4SE").join("Plugins");
    assert_eq!(
        result.paths.plugins_path.as_deref(),
        Some(expected_plugins.as_path())
    );

    let xse_loader = result
        .checks
        .iter()
        .find(|check| check.kind == GameSetupCheckKind::XseLoader)
        .expect("xse loader check");
    assert_eq!(xse_loader.state, GameSetupCheckState::Passed);
    assert!(xse_loader.message.contains("F4SEVR loader is installed."));

    let xse_version = result
        .checks
        .iter()
        .find(|check| check.kind == GameSetupCheckKind::XseVersion)
        .expect("xse version check");
    assert_eq!(xse_version.state, GameSetupCheckState::Passed);
    assert!(
        xse_version
            .message
            .contains("Detected F4SEVR version 0.6.20")
    );

    let documents = result
        .checks
        .iter()
        .find(|check| check.kind == GameSetupCheckKind::DocumentsFolder)
        .expect("documents check");
    assert!(
        documents
            .details
            .iter()
            .any(|detail| detail.contains("Fallout4VR.ini")),
        "VR selections should validate Fallout4VR INI names"
    );
}

#[test]
fn intake_returns_ready_diagnostics_for_explicit_paths() {
    let (_temp, game_root, docs_root) = setup_roots();
    let result = GameSetupIntake::new(GameId::Fallout4, "Original")
        .with_game_root(&game_root)
        .with_docs_root(&docs_root)
        .run();

    assert_eq!(result.status, GameSetupIntakeStatus::Ready);
    assert_eq!(result.paths.game_root.as_deref(), Some(game_root.as_path()));
    assert_eq!(result.paths.docs_root.as_deref(), Some(docs_root.as_path()));
    assert!(result.path_updates.is_empty());
    assert!(
        result
            .checks
            .iter()
            .any(|check| check.kind == GameSetupCheckKind::ExecutableHash)
    );
    assert!(result.rendered_report.contains("Game Setup Intake"));
}

#[test]
fn auto_without_registry_match_requests_version_choice() {
    let (_temp, game_root, docs_root) = setup_roots();
    let result = GameSetupIntake::new(GameId::Fallout4, "auto")
        .with_game_root(&game_root)
        .with_docs_root(&docs_root)
        .run();

    assert_eq!(result.status, GameSetupIntakeStatus::ActionRequired);
    assert!(
        result
            .actions
            .contains(&GameSetupRequiredAction::ChooseGameVersion)
    );
}

#[test]
fn configured_game_exe_path_allows_non_default_executable_under_root() {
    let temp = TempDir::new().expect("temp dir");
    let game_root = temp.path().join("Fallout4");
    let docs_root = temp.path().join("Docs");
    fs::create_dir_all(&game_root).expect("game root");
    fs::create_dir_all(&docs_root).expect("docs root");
    write_valid_docs_inis(&docs_root);
    let configured_exe = game_root.join("Fallout4Custom.exe");
    fs::write(&configured_exe, b"not a real pe").expect("configured exe");
    fs::write(game_root.join("f4se_loader.exe"), b"loader").expect("loader");

    let result = GameSetupIntake::new(GameId::Fallout4, "auto")
        .with_game_root(&game_root)
        .with_game_exe_path(&configured_exe)
        .with_docs_root(&docs_root)
        .run();

    assert_eq!(result.status, GameSetupIntakeStatus::ActionRequired);
    assert!(!result.has_errors());
    assert_eq!(result.paths.game_root.as_deref(), Some(game_root.as_path()));
    assert_eq!(
        result.paths.game_exe_path.as_deref(),
        Some(configured_exe.as_path())
    );
    assert!(
        !result
            .actions
            .contains(&GameSetupRequiredAction::ChooseGamePath)
    );
    assert!(
        result
            .actions
            .contains(&GameSetupRequiredAction::ChooseGameVersion)
    );
}

#[test]
fn configured_game_exe_path_outside_resolved_root_falls_back_to_root_executable() {
    let temp = TempDir::new().expect("temp dir");
    let game_root = temp.path().join("Fallout4");
    let unrelated_root = temp.path().join("OtherFallout4");
    let docs_root = temp.path().join("Docs");
    fs::create_dir_all(&game_root).expect("game root");
    fs::create_dir_all(&unrelated_root).expect("unrelated game root");
    fs::create_dir_all(&docs_root).expect("docs root");
    write_valid_docs_inis(&docs_root);
    let root_exe = game_root.join("Fallout4.exe");
    let unrelated_exe = unrelated_root.join("Fallout4.exe");
    fs::write(&root_exe, b"resolved root executable").expect("root exe");
    fs::write(&unrelated_exe, b"unrelated executable").expect("unrelated exe");

    let result = GameSetupIntake::new(GameId::Fallout4, "Original")
        .with_game_root(&game_root)
        .with_game_exe_path(&unrelated_exe)
        .with_docs_root(&docs_root)
        .run();

    assert_eq!(result.paths.game_root.as_deref(), Some(game_root.as_path()));
    assert_eq!(
        result.paths.game_exe_path.as_deref(),
        Some(root_exe.as_path())
    );
}

#[test]
fn unsupported_game_id_returns_registry_diagnostic() {
    let (_temp, game_root, docs_root) = setup_roots();
    fs::write(game_root.join("Starfield.exe"), b"fake").expect("fake starfield exe");

    let result = GameSetupIntake::new(GameId::Starfield, "auto")
        .with_game_root(&game_root)
        .with_docs_root(&docs_root)
        .run();

    assert!(
        result.checks.iter().any(|check| {
            check.kind == GameSetupCheckKind::RegistryMetadata
                && check.state == GameSetupCheckState::Unsupported
        }),
        "expected unsupported registry metadata diagnostic"
    );
}

#[test]
fn complete_xse_checks_use_registry_expectations() {
    let (_temp, game_root, docs_root) = setup_roots();
    fs::write(
        game_root.join("f4se_loader.exe"),
        versioned_pe_bytes((0, 0, 6, 23)),
    )
    .expect("loader");
    // Real installs name the runtime DLL after the game version it targets.
    fs::write(
        game_root.join("f4se_1_10_163.dll"),
        versioned_pe_bytes((0, 0, 6, 23)),
    )
    .expect("runtime dll");
    let plugins = game_root.join("Data").join("F4SE").join("Plugins");
    fs::create_dir_all(&plugins).expect("plugins");
    fs::write(plugins.join("version-1-10-163-0.bin"), b"address lib").expect("address lib");

    let result = GameSetupIntake::new(GameId::Fallout4, "Original")
        .with_game_root(&game_root)
        .with_docs_root(&docs_root)
        .run();

    assert!(
        result.checks.iter().any(|check| {
            check.kind == GameSetupCheckKind::XseVersion
                && check.state == GameSetupCheckState::Passed
        }),
        "expected XSE version to pass"
    );
    assert!(
        result.checks.iter().any(|check| {
            check.kind == GameSetupCheckKind::XseLoaderVersion
                && check.state == GameSetupCheckState::Passed
        }),
        "expected XSE loader version to pass"
    );
    assert!(
        result.checks.iter().any(|check| {
            check.kind == GameSetupCheckKind::AddressLibrary
                && check.state == GameSetupCheckState::Passed
        }),
        "expected Address Library to pass"
    );
    assert!(
        result.checks.iter().any(|check| {
            check.kind == GameSetupCheckKind::XseScriptHashes
                && check.state == GameSetupCheckState::Failed
        }),
        "expected script hashes to fail because scripts are absent"
    );
}

/// The XSE version check and the loader version sanity check from one run.
struct AeXseChecks {
    version: GameSetupCheck,
    loader_version: GameSetupCheck,
}

/// A four-part PE file version, as stamped by `versioned_pe_bytes`.
type PeVersion = (u16, u16, u16, u16);
/// A runtime DLL to install: `(game runtime major.minor.patch, its PE version)`.
type RuntimeDll = ((u32, u32, u32), PeVersion);

/// Run AE setup intake with a game executable, F4SE loader and optional runtime
/// DLLs stamped with the given PE versions. Each DLL is named after the runtime
/// it targets.
fn ae_xse_checks(
    exe_version: PeVersion,
    loader_version: PeVersion,
    runtime_dlls: &[RuntimeDll],
) -> AeXseChecks {
    let (_temp, game_root, docs_root) = setup_roots();
    fs::write(
        game_root.join("Fallout4.exe"),
        versioned_pe_bytes(exe_version),
    )
    .expect("exe");
    fs::write(
        game_root.join("f4se_loader.exe"),
        versioned_pe_bytes(loader_version),
    )
    .expect("loader");
    for ((major, minor, patch), dll_version) in runtime_dlls {
        fs::write(
            game_root.join(XseType::F4se.runtime_dll_name(*major, *minor, *patch)),
            versioned_pe_bytes(*dll_version),
        )
        .expect("runtime dll");
    }

    let result = GameSetupIntake::new(GameId::Fallout4, "AnniversaryEdition")
        .with_game_root(&game_root)
        .with_docs_root(&docs_root)
        .run();

    let find = |kind| {
        result
            .checks
            .iter()
            .find(|check| check.kind == kind)
            .cloned()
            .expect("check present")
    };
    AeXseChecks {
        version: find(GameSetupCheckKind::XseVersion),
        loader_version: find(GameSetupCheckKind::XseLoaderVersion),
    }
}

#[test]
fn ae_xse_version_reads_the_runtime_dll_for_the_installed_runtime() {
    // A real 0.7.9 install, with a leftover 0.7.8 DLL for an older runtime that
    // must not be consulted.
    let checks = ae_xse_checks(
        (1, 11, 240, 0),
        (0, 0, 7, 9),
        &[((1, 11, 240), (0, 0, 7, 9)), ((1, 11, 221), (0, 0, 7, 8))],
    );
    assert_eq!(checks.version.state, GameSetupCheckState::Passed);
    assert_eq!(
        checks.version.message,
        "Detected F4SE version 0.7.9 in f4se_1_11_240.dll; expected 0.7.9 for game runtime 1.11.240."
    );
    assert_eq!(checks.loader_version.state, GameSetupCheckState::Passed);
    assert_eq!(
        checks.loader_version.message,
        "F4SE loader version 0.7.9 is the release for game runtime 1.11.240."
    );

    // 0.7.8 is the release for 1.11.221.
    let checks = ae_xse_checks(
        (1, 11, 221, 0),
        (0, 0, 7, 8),
        &[((1, 11, 221), (0, 0, 7, 8))],
    );
    assert_eq!(checks.version.state, GameSetupCheckState::Passed);
    assert_eq!(checks.loader_version.state, GameSetupCheckState::Passed);
}

#[test]
fn ae_xse_version_fails_when_the_runtime_has_no_dll() {
    // A 0.7.8 install cannot run 1.11.240: it ships no f4se_1_11_240.dll.
    let checks = ae_xse_checks(
        (1, 11, 240, 0),
        (0, 0, 7, 8),
        &[((1, 11, 221), (0, 0, 7, 8))],
    );
    assert_eq!(checks.version.state, GameSetupCheckState::Failed);
    assert!(
        checks
            .version
            .message
            .contains("runtime DLL f4se_1_11_240.dll was not found"),
        "{}",
        checks.version.message
    );
    // The loader is still checked against the release for the runtime.
    assert_eq!(checks.loader_version.state, GameSetupCheckState::Failed);
    assert!(
        checks.loader_version.message.contains("is not 0.7.9"),
        "{}",
        checks.loader_version.message
    );
}

#[test]
fn ae_xse_loader_version_fails_when_the_loader_is_from_another_release() {
    // Partial update: the runtime DLL is right but the loader was left behind.
    let checks = ae_xse_checks(
        (1, 11, 240, 0),
        (0, 0, 7, 8),
        &[((1, 11, 240), (0, 0, 7, 9))],
    );
    assert_eq!(checks.version.state, GameSetupCheckState::Passed);
    assert_eq!(checks.loader_version.state, GameSetupCheckState::Failed);
    assert_eq!(
        checks.loader_version.message,
        "F4SE loader version 0.7.8 is not 0.7.9, the release for game runtime 1.11.240; \
         reinstall F4SE 0.7.9 so the loader and runtime DLL come from the same release."
    );
}

#[test]
fn ae_xse_checks_for_an_unrecorded_runtime_fall_back_to_the_runtime_dll() {
    // A runtime inside AE's compatible_range with no recorded F4SE release.
    let checks = ae_xse_checks(
        (1, 11, 250, 0),
        (0, 0, 7, 10),
        &[((1, 11, 250), (0, 0, 7, 10))],
    );
    assert_eq!(checks.version.state, GameSetupCheckState::Unsupported);
    assert!(
        checks
            .version
            .message
            .contains("records no F4SE release for game runtime 1.11.250"),
        "{}",
        checks.version.message
    );
    // With no registry release, the loader must at least match the runtime DLL.
    assert_eq!(checks.loader_version.state, GameSetupCheckState::Passed);
    assert_eq!(
        checks.loader_version.message,
        "F4SE loader version 0.7.10 matches f4se_1_11_250.dll."
    );

    let checks = ae_xse_checks(
        (1, 11, 250, 0),
        (0, 0, 7, 9),
        &[((1, 11, 250), (0, 0, 7, 10))],
    );
    assert_eq!(checks.loader_version.state, GameSetupCheckState::Failed);
    assert!(
        checks
            .loader_version
            .message
            .contains("does not match f4se_1_11_250.dll version 0.7.10"),
        "{}",
        checks.loader_version.message
    );
}

#[test]
fn game_setup_intake_status_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<GameSetupIntakeStatus>();
    assert_eq!(GameSetupIntakeStatus::VARIANTS.len(), 3);

    assert_eq!(GameSetupIntakeStatus::Ready.as_str(), "ready");
    assert_eq!(
        GameSetupIntakeStatus::ActionRequired.as_str(),
        "action_required"
    );
    assert_eq!(GameSetupIntakeStatus::FatalError.as_str(), "fatal_error");

    assert_eq!(GameSetupIntakeStatus::Ready.label(), "ready");
    assert_eq!(
        GameSetupIntakeStatus::ActionRequired.label(),
        "action required"
    );
    assert_eq!(GameSetupIntakeStatus::FatalError.label(), "fatal error");
}

#[test]
fn game_setup_check_state_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<GameSetupCheckState>();
    assert_eq!(GameSetupCheckState::VARIANTS.len(), 6);

    assert_eq!(GameSetupCheckState::Passed.as_str(), "passed");
    assert_eq!(GameSetupCheckState::Failed.as_str(), "failed");
    assert_eq!(GameSetupCheckState::Warning.as_str(), "warning");
    assert_eq!(GameSetupCheckState::Skipped.as_str(), "skipped");
    assert_eq!(GameSetupCheckState::Unsupported.as_str(), "unsupported");
    assert_eq!(
        GameSetupCheckState::ActionRequired.as_str(),
        "action_required"
    );

    assert_eq!(GameSetupCheckState::Passed.label(), "passed");
    assert_eq!(GameSetupCheckState::Failed.label(), "failed");
    assert_eq!(GameSetupCheckState::Warning.label(), "warning");
    assert_eq!(GameSetupCheckState::Skipped.label(), "skipped");
    assert_eq!(GameSetupCheckState::Unsupported.label(), "unsupported");
    assert_eq!(
        GameSetupCheckState::ActionRequired.label(),
        "action required"
    );
}

#[test]
fn game_setup_check_kind_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<GameSetupCheckKind>();
    assert_eq!(GameSetupCheckKind::VARIANTS.len(), 13);

    assert_eq!(GameSetupCheckKind::GamePath.as_str(), "game_path");
    assert_eq!(GameSetupCheckKind::DocumentsPath.as_str(), "documents_path");
    assert_eq!(
        GameSetupCheckKind::RegistryMetadata.as_str(),
        "registry_metadata"
    );
    assert_eq!(
        GameSetupCheckKind::ExecutableVersion.as_str(),
        "executable_version"
    );
    assert_eq!(
        GameSetupCheckKind::ExecutableHash.as_str(),
        "executable_hash"
    );
    assert_eq!(
        GameSetupCheckKind::InstallationLocation.as_str(),
        "installation_location"
    );
    assert_eq!(
        GameSetupCheckKind::DocumentsFolder.as_str(),
        "documents_folder"
    );
    assert_eq!(GameSetupCheckKind::XseLoader.as_str(), "xse_loader");
    assert_eq!(GameSetupCheckKind::XseVersion.as_str(), "xse_version");
    assert_eq!(
        GameSetupCheckKind::XseLoaderVersion.as_str(),
        "xse_loader_version"
    );
    assert_eq!(
        GameSetupCheckKind::AddressLibrary.as_str(),
        "address_library"
    );
    assert_eq!(
        GameSetupCheckKind::XseScriptHashes.as_str(),
        "xse_script_hashes"
    );
    assert_eq!(
        GameSetupCheckKind::TextureDimensions.as_str(),
        "texture_dimensions"
    );

    assert_eq!(GameSetupCheckKind::GamePath.label(), "game path");
    assert_eq!(GameSetupCheckKind::DocumentsPath.label(), "documents path");
    assert_eq!(
        GameSetupCheckKind::RegistryMetadata.label(),
        "Version Registry metadata"
    );
    assert_eq!(
        GameSetupCheckKind::ExecutableVersion.label(),
        "executable version"
    );
    assert_eq!(
        GameSetupCheckKind::ExecutableHash.label(),
        "executable hash"
    );
    assert_eq!(
        GameSetupCheckKind::InstallationLocation.label(),
        "installation location"
    );
    assert_eq!(
        GameSetupCheckKind::DocumentsFolder.label(),
        "documents folder"
    );
    assert_eq!(GameSetupCheckKind::XseLoader.label(), "XSE loader");
    assert_eq!(GameSetupCheckKind::XseVersion.label(), "XSE version");
    assert_eq!(
        GameSetupCheckKind::XseLoaderVersion.label(),
        "XSE loader version"
    );
    assert_eq!(
        GameSetupCheckKind::AddressLibrary.label(),
        "Address Library"
    );
    assert_eq!(
        GameSetupCheckKind::XseScriptHashes.label(),
        "XSE script hashes"
    );
    assert_eq!(
        GameSetupCheckKind::TextureDimensions.label(),
        "texture dimensions"
    );
}

#[test]
fn game_setup_required_action_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<GameSetupRequiredAction>();
    assert_eq!(GameSetupRequiredAction::VARIANTS.len(), 3);

    assert_eq!(
        GameSetupRequiredAction::ChooseGamePath.as_str(),
        "choose_game_path"
    );
    assert_eq!(
        GameSetupRequiredAction::ChooseDocumentsPath.as_str(),
        "choose_documents_path"
    );
    assert_eq!(
        GameSetupRequiredAction::ChooseGameVersion.as_str(),
        "choose_game_version"
    );

    assert_eq!(
        GameSetupRequiredAction::ChooseGamePath.label(),
        "choose game path"
    );
    assert_eq!(
        GameSetupRequiredAction::ChooseDocumentsPath.label(),
        "choose documents path"
    );
    assert_eq!(
        GameSetupRequiredAction::ChooseGameVersion.label(),
        "choose game version"
    );
}

#[test]
fn game_setup_path_update_kind_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<GameSetupPathUpdateKind>();
    assert_eq!(GameSetupPathUpdateKind::VARIANTS.len(), 2);

    assert_eq!(GameSetupPathUpdateKind::GameRoot.as_str(), "game_root");
    assert_eq!(GameSetupPathUpdateKind::DocsRoot.as_str(), "docs_root");

    assert_eq!(GameSetupPathUpdateKind::GameRoot.label(), "game folder");
    assert_eq!(
        GameSetupPathUpdateKind::DocsRoot.label(),
        "documents folder"
    );
}

#[test]
fn with_version_registry_uses_injected_runtime_versions_exe_hash_and_address_library() {
    let temp = TempDir::new().expect("temp dir");
    let game_root = temp.path().join("Fallout4");
    let docs_root = temp.path().join("Docs");
    let plugins_dir = game_root.join("Data").join("F4SE").join("Plugins");
    fs::create_dir_all(&plugins_dir).expect("plugins dir");
    fs::create_dir_all(&docs_root).expect("docs root");
    write_valid_docs_inis(&docs_root);

    let exe_path = game_root.join("Fallout4.exe");
    fs::write(&exe_path, versioned_pe_bytes((1, 11, 777, 0))).expect("write exe");
    let exe_hash = FileHasher::hash_file(&exe_path).expect("hash exe");

    fs::write(
        game_root.join("f4se_loader.exe"),
        versioned_pe_bytes((0, 0, 7, 99)),
    )
    .expect("write loader");
    fs::write(
        game_root.join("f4se_1_11_777.dll"),
        versioned_pe_bytes((0, 0, 7, 99)),
    )
    .expect("write runtime dll");
    fs::write(plugins_dir.join("version-1-11-777-0.bin"), b"addrlib").expect("write addrlib");

    let custom_yaml = format!(
        r#"Version_Registry:
  schema_version: "1.0"
  versions:
    - id: "FO4_AE"
      game: "Fallout4"
      is_vr: false
      version: "1.11.777.0"
      display_name: "Fallout 4 Custom AE"
      short_name: "AE"
      description: "Custom AE test entry"
      docs_name: "Fallout4"
      steam_id: 377160
      exe_hash: "{exe_hash}"
      address_library:
        filename: "version-1-11-777-0.bin"
        format: "ae_bin"
        nexus_url: "https://example.invalid"
      xse:
        acronym: "F4SE"
        full_name: "Fallout 4 Script Extender"
        compatible_version: "0.7.99"
        runtime_versions:
          "1.11.777": "0.7.99"
        loader: "f4se_loader.exe"
        file_count: 1
      compatible_range:
        min: "1.11.700.0"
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
    let parsed = classic_shared_core::yaml::YamlOperations::new()
        .parse_yaml(&custom_yaml)
        .expect("parse custom registry");
    let custom_registry = Arc::new(
        VersionRegistry::from_parsed_yaml(&parsed)
            .expect("valid custom registry")
            .expect("registry present"),
    );

    let result = GameSetupIntake::new(GameId::Fallout4, "auto")
        .with_game_root(&game_root)
        .with_docs_root(&docs_root)
        .with_version_registry(custom_registry)
        .run();

    assert_eq!(result.status, GameSetupIntakeStatus::Ready);
    assert_eq!(result.version.registry_id.as_deref(), Some("FO4_AE"));
    assert_eq!(
        result.version.registry_display_name.as_deref(),
        Some("Fallout 4 Custom AE")
    );
    for kind in [
        GameSetupCheckKind::RegistryMetadata,
        GameSetupCheckKind::ExecutableVersion,
        GameSetupCheckKind::ExecutableHash,
        GameSetupCheckKind::XseLoader,
        GameSetupCheckKind::XseVersion,
        GameSetupCheckKind::XseLoaderVersion,
        GameSetupCheckKind::AddressLibrary,
    ] {
        let check = result
            .checks
            .iter()
            .find(|check| check.kind == kind)
            .unwrap_or_else(|| panic!("missing check {kind:?}"));
        assert_eq!(
            check.state,
            GameSetupCheckState::Passed,
            "expected {kind:?} to pass with custom registry; got {check:?}"
        );
    }
}

#[test]
fn with_version_registry_uses_injected_executable_name_for_fallback_resolution() {
    let temp = TempDir::new().expect("temp dir");
    let game_root = temp.path().join("Fallout4");
    let docs_root = temp.path().join("Docs");
    fs::create_dir_all(&game_root).expect("game root");
    fs::create_dir_all(&docs_root).expect("docs root");
    write_valid_docs_inis(&docs_root);

    let custom_exe = game_root.join("Fallout4Custom.exe");
    fs::write(&custom_exe, versioned_pe_bytes((1, 10, 163, 0))).expect("write custom exe");

    let custom_yaml = r#"Version_Registry:
  schema_version: "1.0"
  versions:
    - id: "FO4_OG"
      game: "Fallout4"
      is_vr: false
      version: "1.10.163.0"
      display_name: "Fallout 4 Custom Exe"
      short_name: "OG"
      description: "Custom executable name"
      docs_name: "Fallout4Custom"
      steam_id: 377160
      exe_hash: null
      priority: 100
      deprecated: false
  unknown_version_handling:
    strategy: "nearest_match"
    defaults:
      Fallout4: "FO4_OG"
    log_level: "warning"
"#;
    let parsed = classic_shared_core::yaml::YamlOperations::new()
        .parse_yaml(custom_yaml)
        .expect("parse custom registry");
    let custom_registry = Arc::new(
        VersionRegistry::from_parsed_yaml(&parsed)
            .expect("valid custom registry")
            .expect("registry present"),
    );

    let result = GameSetupIntake::new(GameId::Fallout4, "auto")
        .with_game_root(&game_root)
        .with_docs_root(&docs_root)
        .with_version_registry(custom_registry)
        .run();

    assert_eq!(result.paths.game_exe_path, Some(custom_exe));
    let exe_check = result
        .checks
        .iter()
        .find(|check| check.kind == GameSetupCheckKind::ExecutableVersion)
        .expect("executable version check");
    assert_eq!(exe_check.state, GameSetupCheckState::Passed);
}

#[test]
fn with_version_registry_auto_fallback_exe_path_matches_custom_default_when_version_unmatched() {
    let custom_yaml = r#"Version_Registry:
  schema_version: "1.0"
  versions:
    - id: "FO4_OG"
      game: "Fallout4"
      is_vr: false
      version: "1.10.163.0"
      display_name: "Fallout 4 Custom Exe"
      short_name: "OG"
      description: "Custom executable name"
      docs_name: "Fallout4Custom"
      steam_id: 377160
      exe_hash: null
      priority: 100
      deprecated: false
  unknown_version_handling:
    strategy: "nearest_match"
    defaults:
      Fallout4: "FO4_OG"
    log_level: "warning"
"#;
    let parsed = classic_shared_core::yaml::YamlOperations::new()
        .parse_yaml(custom_yaml)
        .expect("parse custom registry");
    let custom_registry = Arc::new(
        VersionRegistry::from_parsed_yaml(&parsed)
            .expect("valid custom registry")
            .expect("registry present"),
    );

    // Case 1: direct resolve_game_exe_path when VersionInfo is None and no exe exists on disk.
    let missing_temp = TempDir::new().expect("temp dir");
    let missing_game_root = missing_temp.path().join("Fallout4");
    fs::create_dir_all(&missing_game_root).expect("game root");
    let missing_intake = GameSetupIntake::new(GameId::Fallout4, "auto")
        .with_game_root(&missing_game_root)
        .with_version_registry(Arc::clone(&custom_registry));
    let expected_missing_exe = missing_game_root.join("Fallout4Custom.exe");
    assert_eq!(
        resolve_game_exe_path(
            &missing_intake,
            Some(&missing_game_root),
            None,
            &custom_registry.resolve_executable_name(GameId::Fallout4, "auto"),
        ),
        Some(expected_missing_exe),
        "resolve_game_exe_path must use fallback_exe_name when VersionInfo is None"
    );

    // Case 2: end-to-end auto run when executable at custom fallback path has an unrecognized version.
    let unknown_temp = TempDir::new().expect("temp dir");
    let unknown_game_root = unknown_temp.path().join("Fallout4");
    let unknown_docs_root = unknown_temp.path().join("Docs");
    fs::create_dir_all(&unknown_game_root).expect("game root");
    fs::create_dir_all(&unknown_docs_root).expect("docs root");
    write_valid_docs_inis(&unknown_docs_root);

    let unknown_custom_exe = unknown_game_root.join("Fallout4Custom.exe");
    fs::write(&unknown_custom_exe, versioned_pe_bytes((9, 9, 9, 0)))
        .expect("write unrecognized custom exe");

    let unknown_result = GameSetupIntake::new(GameId::Fallout4, "auto")
        .with_game_root(&unknown_game_root)
        .with_docs_root(&unknown_docs_root)
        .with_version_registry(Arc::clone(&custom_registry))
        .run();

    assert_eq!(unknown_result.version.registry_id, None);
    assert_eq!(
        unknown_result.version.detected_exe_version.as_deref(),
        Some("9.9.9.0")
    );
    assert_eq!(unknown_result.paths.game_exe_path, Some(unknown_custom_exe));
    let unknown_exe_check = unknown_result
        .checks
        .iter()
        .find(|check| check.kind == GameSetupCheckKind::ExecutableVersion)
        .expect("executable version check");
    assert_eq!(unknown_exe_check.state, GameSetupCheckState::Unsupported);

    // Case 3: end-to-end auto run when executable at custom fallback path is non-PE / unreadable.
    let unreadable_temp = TempDir::new().expect("temp dir");
    let unreadable_game_root = unreadable_temp.path().join("Fallout4");
    let unreadable_docs_root = unreadable_temp.path().join("Docs");
    fs::create_dir_all(&unreadable_game_root).expect("game root");
    fs::create_dir_all(&unreadable_docs_root).expect("docs root");
    write_valid_docs_inis(&unreadable_docs_root);

    let unreadable_custom_exe = unreadable_game_root.join("Fallout4Custom.exe");
    fs::write(&unreadable_custom_exe, b"not-a-valid-pe").expect("write non-PE custom exe");

    let unreadable_result = GameSetupIntake::new(GameId::Fallout4, "auto")
        .with_game_root(&unreadable_game_root)
        .with_docs_root(&unreadable_docs_root)
        .with_version_registry(custom_registry)
        .run();

    assert_eq!(unreadable_result.version.registry_id, None);
    assert_eq!(
        unreadable_result.paths.game_exe_path,
        Some(unreadable_custom_exe)
    );
    let unreadable_exe_check = unreadable_result
        .checks
        .iter()
        .find(|check| check.kind == GameSetupCheckKind::ExecutableVersion)
        .expect("executable version check");
    assert_eq!(unreadable_exe_check.state, GameSetupCheckState::Warning);
}
