use super::*;
use crate::scan_run::intake::CrashLogScanOptions;
use classic_config_core::{
    InstalledYamlDataLoadOutcome, InstalledYamlDataLoadRequest, load_installed_yaml_data_with_env,
};
use classic_shared_core::GameId;
use tempfile::tempdir;

const MINIMAL_MAIN_YAML: &str = concat!(
    "schema_version: \"2.0\"\n",
    "CLASSIC_Info:\n",
    "  version: \"v9.1.0\"\n",
    "  version_date: \"2026-06-30\"\n",
    "CLASSIC_Interface:\n",
    "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
);

const MINIMAL_GAME_YAML: &str = concat!(
    "schema_version: \"1.0\"\n",
    "Game_Info:\n",
    "  XSE_Acronym: \"F4SE\"\n",
    "  GameVersion: \"1.10.163\"\n",
    "  CRASHGEN_LatestVer: \"1.28.6\"\n",
    "  CRASHGEN_LogName: \"Buffout 4\"\n",
    "  Main_Root_Name: \"Fallout4\"\n",
    "Crashlog_Plugins_Exclude: []\n",
    "Crashlog_Records_Exclude: []\n",
    "Crashlog_Error_Check: []\n",
    "Crashlog_Stack_Check: []\n",
    "Mods_CONF: []\n",
    "Mods_CORE: []\n",
    "Mods_FREQ: []\n",
    "Mods_SOLU: []\n",
    "Crashgen_Registry:\n",
    "  default:\n",
    "    display_section: \"\"\n",
    "    ignore_keys: []\n",
    "    checks: []\n",
);

const MINIMAL_IGNORE_YAML: &str = "CLASSIC_Ignore_Fallout4: []\n";

fn isolated_cache_env(cache_root: &Path) -> impl Fn(&str) -> Option<String> + use<> {
    let cache_root = cache_root.to_string_lossy().into_owned();
    move |name| match name {
        #[cfg(target_os = "windows")]
        "LOCALAPPDATA" => Some(cache_root.clone()),
        #[cfg(not(target_os = "windows"))]
        "XDG_CACHE_HOME" => Some(cache_root.clone()),
        _ => None,
    }
}

fn build_test_snapshot(
    game: GameId,
    selected_game_version: &str,
    main_yaml: &str,
    game_yaml: &str,
    ignore_yaml: &str,
) -> Arc<InstalledYamlDataSnapshot> {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    std::fs::create_dir_all(data.join("databases")).expect("database dir should be created");
    std::fs::write(data.join("databases").join("CLASSIC Main.yaml"), main_yaml)
        .expect("main YAML should be written");
    std::fs::write(
        data.join("databases").join("CLASSIC Fallout4.yaml"),
        game_yaml,
    )
    .expect("game YAML should be written");
    std::fs::write(data.join("CLASSIC Ignore.yaml"), ignore_yaml)
        .expect("ignore YAML should be written");

    let cache_root = root.join("isolated-yaml-cache");
    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: root.to_path_buf(),
            game,
            selected_game_version: selected_game_version.to_string(),
        },
        isolated_cache_env(&cache_root),
    )
    .expect("fixture installation should select cleanly");

    match outcome {
        InstalledYamlDataLoadOutcome::Ready(snapshot) => Arc::new(snapshot),
        InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(_) => {
            panic!("fixture Local Ignore must not require recovery")
        }
    }
}

fn test_executor_for_snapshot(
    snapshot: Arc<InstalledYamlDataSnapshot>,
    selected_game_version: &str,
) -> ScanRunExecutor {
    let metadata = RunMetadata::from_snapshot(
        &snapshot,
        selected_game_version,
        CrashLogScanOptions::default(),
    );
    ScanRunExecutor::new(
        snapshot,
        metadata,
        None,
        FormIdValueLookup::disabled(),
        None,
        None,
        ScanRunTestHooks::default(),
    )
    .expect("test ScanRunExecutor should build")
}

fn minimal_executor(game: GameId, selected_game_version: &str) -> ScanRunExecutor {
    let snapshot = build_test_snapshot(
        game,
        selected_game_version,
        MINIMAL_MAIN_YAML,
        MINIMAL_GAME_YAML,
        MINIMAL_IGNORE_YAML,
    );
    test_executor_for_snapshot(snapshot, selected_game_version)
}

#[test]
fn check_crashgen_version_for_detected_game_rejects_addictol_below_ae_floor() {
    let executor = minimal_executor(GameId::Fallout4, "auto");

    let (_parsed, status) = executor.check_crashgen_version_for_detected_game_with_name(
        "Addictol v1.0.0 Feb 16 2026 08:02:06",
        Some(RegistryGameVersion::new(1, 11, 191, 0)),
        None,
    );

    assert_eq!(status, CrashgenVersionStatus::Outdated);
}

#[test]
fn check_crashgen_version_for_detected_game_rejects_buffout_below_og_floor() {
    let executor = minimal_executor(GameId::Fallout4, "auto");

    let (_parsed, status) = executor.check_crashgen_version_for_detected_game_with_name(
        "Buffout 4 v1.3.1",
        Some(RegistryGameVersion::new(1, 10, 163, 0)),
        None,
    );

    assert_eq!(status, CrashgenVersionStatus::Outdated);
}

#[test]
fn check_crashgen_version_normalizes_fallout4vr_to_fo4_vr_registry_entry() {
    // Under Fallout4VR + "auto", selected_version is None or non-VR if resolved
    // without VR override; normalizing "Fallout4VR" -> ("Fallout4", is_vr=true)
    // must match FO4_VR (Buffout floor 1.38.1, no 1.28.6 OG exception).
    let executor = minimal_executor(GameId::Fallout4VR, "auto");
    let vr_version = Some(RegistryGameVersion::new(1, 2, 72, 0));

    let (_parsed, valid_status) = executor.check_crashgen_version_for_detected_game_with_name(
        "Buffout 4 v1.38.1",
        vr_version,
        Some("Buffout 4"),
    );
    assert_eq!(valid_status, CrashgenVersionStatus::Valid);

    let (_parsed, outdated_status) = executor.check_crashgen_version_for_detected_game_with_name(
        "Buffout 4 v1.28.6",
        vr_version,
        Some("Buffout 4"),
    );
    assert_eq!(outdated_status, CrashgenVersionStatus::Outdated);
}

#[test]
fn resolve_effective_crashgen_name_prefers_addictol_header() {
    let executor = minimal_executor(GameId::Fallout4, "auto");

    let xse_modules = HashSet::new();
    let resolved = executor
        .resolve_effective_crashgen_name("Addictol v1.0.0 Feb 16 2026 08:02:06", &xse_modules);

    assert_eq!(resolved, "Addictol");
}

#[test]
fn resolve_effective_crashgen_name_uses_module_fallback_when_header_missing() {
    let executor = minimal_executor(GameId::Fallout4, "auto");

    let mut xse_modules = HashSet::new();
    xse_modules.insert("addictol.dll".to_string());
    let resolved = executor.resolve_effective_crashgen_name("", &xse_modules);

    assert_eq!(resolved, "Addictol");
}

#[test]
fn resolve_effective_crashgen_name_falls_back_for_ambiguous_modules() {
    let executor = minimal_executor(GameId::Fallout4, "auto");

    let mut xse_modules = HashSet::new();
    xse_modules.insert("addictol.dll".to_string());
    xse_modules.insert("buffout4.dll".to_string());
    let resolved = executor.resolve_effective_crashgen_name("", &xse_modules);

    assert_eq!(resolved, "Buffout 4");
}

#[test]
fn semantic_settings_analyzer_routes_to_addictol_rules_and_avoids_scaffold() {
    let game_yaml = concat!(
        "schema_version: \"1.0\"\n",
        "Game_Info:\n",
        "  XSE_Acronym: \"F4SE\"\n",
        "  GameVersion: \"1.10.163\"\n",
        "  CRASHGEN_LatestVer: \"1.28.6\"\n",
        "  CRASHGEN_LogName: \"Buffout 4\"\n",
        "  Main_Root_Name: \"Fallout4\"\n",
        "Crashlog_Plugins_Exclude: []\n",
        "Crashlog_Records_Exclude: []\n",
        "Crashlog_Error_Check: []\n",
        "Crashlog_Stack_Check: []\n",
        "Mods_CONF: []\n",
        "Mods_CORE: []\n",
        "Mods_FREQ: []\n",
        "Mods_SOLU: []\n",
        "Crashgen_Registry:\n",
        "  Buffout 4:\n",
        "    display_section: \"[Compatibility]\"\n",
        "    ignore_keys: []\n",
        "    checks: []\n",
        "  Addictol:\n",
        "    display_section: \"[Patches]\"\n",
        "    ignore_keys: []\n",
        "    checks: []\n",
        "    settings_rules_version: 1\n",
        "    settings_rules:\n",
        "      preflight:\n",
        "        - id: addictol_active\n",
        "          action:\n",
        "            kind: notice\n",
        "            placement: settings\n",
        "            severity: info\n",
        "            message: \"Addictol rules active\"\n",
        "      checks: []\n",
        "  default:\n",
        "    display_section: \"\"\n",
        "    ignore_keys: []\n",
        "    checks: []\n",
    );

    let snapshot = build_test_snapshot(
        GameId::Fallout4,
        "auto",
        MINIMAL_MAIN_YAML,
        game_yaml,
        MINIMAL_IGNORE_YAML,
    );
    let executor = test_executor_for_snapshot(snapshot, "auto");

    let mut xse_modules = HashSet::new();
    xse_modules.insert("addictol.dll".to_string());
    let effective_name = executor
        .resolve_effective_crashgen_name("Addictol v1.0.0 Feb 16 2026 08:02:06", &xse_modules);
    assert_eq!(effective_name, "Addictol");

    let analyzer = executor.crashgen_settings_analyzer(&effective_name);
    let analysis = analyzer
        .analyze(crate::CrashgenSettingsAnalysisInput {
            settings: &classic_config_core::CrashgenSettingsSnapshot::new(),
            installed_plugins: &xse_modules,
            crashgen_version: None,
            config_layout: classic_config_core::ConfigLayout::Unknown,
        })
        .unwrap();

    assert!(
        analysis
            .expectation_outcomes
            .iter()
            .any(|outcome| outcome.message.contains("Addictol rules active"))
    );
    assert!(
        !analysis
            .expectation_outcomes
            .iter()
            .any(|outcome| outcome.message.contains("scaffold (rules pending)"))
    );
}

#[test]
fn executor_drops_blank_local_ignore_entries_and_wires_active_ignores() {
    use indexmap::IndexMap;

    let game_yaml = concat!(
        "schema_version: \"1.0\"\n",
        "Game_Info:\n",
        "  XSE_Acronym: \"F4SE\"\n",
        "  GameVersion: \"1.10.163\"\n",
        "  CRASHGEN_LatestVer: \"1.28.6\"\n",
        "  CRASHGEN_LogName: \"Buffout 4\"\n",
        "  Main_Root_Name: \"Fallout4\"\n",
        "Crashlog_Plugins_Exclude:\n",
        "  - Fallout4.esm\n",
        "Crashlog_Records_Exclude: []\n",
        "Crashlog_Error_Check: []\n",
        "Crashlog_Stack_Check: []\n",
        "Mods_CONF:\n",
        "  - mod_a: IgnoredPlugin\n",
        "    mod_b: KeptPlugin\n",
        "    name_a: Ignored Plugin\n",
        "    name_b: Kept Plugin\n",
        "    description: \"Conflict suppressed by Local Ignore\"\n",
        "Mods_CORE:\n",
        "  - detect: IgnoredCore.dll\n",
        "    name: Ignored Core\n",
        "    description: \"Suppressed by Local Ignore\"\n",
        "Mods_FREQ: []\n",
        "Mods_SOLU:\n",
        "  - id: kept-solution\n",
        "    criteria:\n",
        "      any: [KeptPlugin.esp]\n",
        "    name: Kept Solution\n",
        "    description: \"Remains active when not ignored\"\n",
        "Crashgen_Registry:\n",
        "  default:\n",
        "    display_section: \"\"\n",
        "    ignore_keys: []\n",
        "    checks: []\n",
    );
    let ignore_yaml = concat!(
        "CLASSIC_Ignore_Fallout4:\n",
        "  - \"\"\n",
        "  - \"   \"\n",
        "  - \"  IgnoredPlugin.esp  \"\n",
        "  - \"IgnoredCore.dll\"\n",
    );

    let snapshot = build_test_snapshot(
        GameId::Fallout4,
        "auto",
        MINIMAL_MAIN_YAML,
        game_yaml,
        ignore_yaml,
    );
    let executor = test_executor_for_snapshot(snapshot, "auto");

    let call_stack = vec![
        "[0] Fallout4.esm".to_string(),
        "[1] IgnoredPlugin.esp".to_string(),
        "[2] KeptPlugin.esp".to_string(),
    ];
    let plugin_evidence = executor
        .plugin_evidence_analyzer
        .analyze(crate::PluginEvidenceAnalysisInput {
            call_stack: &call_stack,
            plugins: vec!["Fallout4.esm", "IgnoredPlugin.esp", "KeptPlugin.esp"],
        })
        .expect("Plugin Evidence analysis should succeed");
    assert_eq!(
        plugin_evidence
            .evidence
            .iter()
            .map(|entry| entry.plugin.as_str())
            .collect::<Vec<_>>(),
        vec!["keptplugin.esp"]
    );

    let plugins = IndexMap::from([
        ("IgnoredPlugin.esp".to_string(), "01".to_string()),
        ("KeptPlugin.esp".to_string(), "02".to_string()),
    ]);
    let xse_modules = HashSet::from(["ignoredcore.dll".to_string()]);
    let mod_guidance = executor
        .mod_guidance_analyzer
        .analyze(crate::ModGuidanceAnalysisInput {
            plugins: &plugins,
            user_gpu: Some("amd"),
            xse_modules: &xse_modules,
        })
        .expect("Mod Guidance analysis should succeed");
    assert!(mod_guidance.conflicts.is_empty());
    assert!(mod_guidance.important_mods.is_empty());
    assert_eq!(mod_guidance.solutions.len(), 1);
    assert_eq!(mod_guidance.solutions[0].id, "kept-solution");
}

#[test]
fn check_crashgen_version_delegates_to_snapshot_version_registry() {
    let custom_main_yaml = concat!(
        "schema_version: \"2.0\"\n",
        "CLASSIC_Info:\n",
        "  version: \"v9.1.0\"\n",
        "  version_date: \"2026-06-30\"\n",
        "CLASSIC_Interface:\n",
        "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
        "Version_Registry:\n",
        "  schema_version: \"1.0\"\n",
        "  versions:\n",
        "    - id: \"FO4_OG\"\n",
        "      game: \"Fallout4\"\n",
        "      is_vr: false\n",
        "      version: \"1.10.163.0\"\n",
        "      display_name: \"Fallout 4 Original\"\n",
        "      short_name: \"OG\"\n",
        "      docs_name: \"Fallout4\"\n",
        "      steam_id: 377160\n",
        "      priority: 100\n",
        "      crashgen_versions:\n",
        "        - version: \"1.45.0\"\n",
        "          name: \"Buffout 4\"\n",
        "          acronym: \"BO4\"\n",
        "        - version: \"1.28.6\"\n",
        "          name: \"Buffout 4\"\n",
        "          acronym: \"BO4\"\n",
        "          exact_match: true\n",
        "        - version: \"1.9.0\"\n",
        "          name: \"Addictol\"\n",
        "          acronym: \"Addictol\"\n",
    );

    let snapshot = build_test_snapshot(
        GameId::Fallout4,
        "OG",
        custom_main_yaml,
        MINIMAL_GAME_YAML,
        MINIMAL_IGNORE_YAML,
    );
    let executor = test_executor_for_snapshot(snapshot, "OG");
    let og_version = Some(RegistryGameVersion::new(1, 10, 163, 0));

    // Raised Buffout 4 floor (1.45.0) rejects 1.38.1 (which embedded defaults accept)
    let (_parsed, outdated_buffout) = executor.check_crashgen_version_for_detected_game_with_name(
        "Buffout 4 v1.38.1",
        og_version,
        None,
    );
    assert_eq!(outdated_buffout, CrashgenVersionStatus::Outdated);

    // Exact-match legacy exception stays valid
    let (_parsed, exception_buffout) = executor.check_crashgen_version_for_detected_game_with_name(
        "Buffout 4 v1.28.6",
        og_version,
        None,
    );
    assert_eq!(exception_buffout, CrashgenVersionStatus::Valid);

    // New Buffout 4 floor is valid
    let (_parsed, current_buffout) = executor.check_crashgen_version_for_detected_game_with_name(
        "Buffout 4 v1.45.0",
        og_version,
        None,
    );
    assert_eq!(current_buffout, CrashgenVersionStatus::Valid);

    // Raised Addictol floor (1.9.0) filters independently from Buffout 4
    let (_parsed, outdated_addictol) = executor.check_crashgen_version_for_detected_game_with_name(
        "Addictol v1.3.1 Feb 16 2026 08:02:06",
        og_version,
        None,
    );
    assert_eq!(outdated_addictol, CrashgenVersionStatus::Outdated);

    let (_parsed, valid_addictol) = executor.check_crashgen_version_for_detected_game_with_name(
        "Addictol v1.9.0 Feb 16 2026 08:02:06",
        og_version,
        None,
    );
    assert_eq!(valid_addictol, CrashgenVersionStatus::Valid);
}

fn raw_crashgen_entry(
    display_section: &str,
    ignore_keys: &[&str],
) -> classic_config_core::CrashgenEntryRaw {
    classic_config_core::CrashgenEntryRaw {
        display_section: display_section.to_string(),
        ignore_keys: ignore_keys.iter().map(|key| (*key).to_string()).collect(),
        checks: Vec::new(),
        settings_rules_version: None,
        settings_rules: None,
    }
}

fn sample_raw_crashgen_registry() -> HashMap<String, classic_config_core::CrashgenEntryRaw> {
    HashMap::from([
        (
            "Buffout 4".to_string(),
            raw_crashgen_entry(
                "[Compatibility]",
                &["F4EE", "WaitForDebugger", "Achievements"],
            ),
        ),
        ("Addictol".to_string(), raw_crashgen_entry("[Patches]", &[])),
        (
            "default".to_string(),
            raw_crashgen_entry("[Fallback]", &["DefaultIgnoredKey"]),
        ),
    ])
}

#[test]
fn lookup_crashgen_entry_matches_known_case_insensitive_and_whitespace_normalized_names() {
    let raw = sample_raw_crashgen_registry();

    for query in [
        "Buffout 4",
        "buffout 4",
        "BUFFOUT 4",
        "buffout4",
        " Buffout  4 ",
        "BUFFOUT\t4",
    ] {
        let entry = lookup_crashgen_entry(&raw, query);
        assert_eq!(entry.display_section, "[Compatibility]", "query={query:?}");
        assert!(entry.ignore_keys.contains("F4EE"), "query={query:?}");
        assert!(entry.settings_rules.is_none(), "query={query:?}");
    }

    let addictol = lookup_crashgen_entry(&raw, "Addictol");
    assert_eq!(addictol.display_section, "[Patches]");
    assert!(addictol.ignore_keys.is_empty());
}

#[test]
fn lookup_crashgen_entry_falls_back_to_default_entry_or_empty_default() {
    let raw_with_default = sample_raw_crashgen_registry();
    for query in ["SomethingUnknown", "", "   "] {
        let entry = lookup_crashgen_entry(&raw_with_default, query);
        assert_eq!(entry.display_section, "[Fallback]", "query={query:?}");
        assert!(
            entry.ignore_keys.contains("DefaultIgnoredKey"),
            "query={query:?}"
        );
    }

    let mut raw_without_default = sample_raw_crashgen_registry();
    raw_without_default.remove("default");
    let empty_default = lookup_crashgen_entry(&raw_without_default, "SomethingUnknown");
    assert!(empty_default.display_section.is_empty());
    assert!(empty_default.ignore_keys.is_empty());
    assert!(empty_default.settings_rules.is_none());
}
