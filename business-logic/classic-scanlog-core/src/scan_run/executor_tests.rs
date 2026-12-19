use super::*;
use crate::crashgen_registry::CrashgenRegistry;
use crate::scan_run::intake::build_crashgen_registry;
use std::collections::HashMap;

fn test_analysis_config(game: &str, selected_game_version: &str) -> AnalysisConfig {
    let version_registry = classic_version_registry_core::VersionRegistry::embedded_arc();
    let selected_version = version_registry
        .resolve_version_info(game, selected_game_version)
        .cloned();
    AnalysisConfig {
        game: game.to_string(),
        selected_version,
        version_registry,
        crashgen_name: String::new(),
        crashgen_latest: String::new(),
        game_version: String::new(),
        game_version_vr: String::new(),
        classic_version: String::new(),
        ignore_plugins: Vec::new(),
        ignore_records: Vec::new(),
        ignore_list: Vec::new(),
        show_formid_values: false,
        fcx_mode: false,
        simplify_logs: false,
        remove_list: Vec::new(),
        plugin_limit_notice: String::new(),
        suspect_error_rules: Vec::new(),
        suspect_stack_rules: Vec::new(),
        mods_core: Vec::new(),
        mods_freq: Vec::new(),
        mods_conf: Vec::new(),
        mods_solu: Vec::new(),
        classic_records_list: Vec::new(),
        crashgen_registry: CrashgenRegistry::default(),
    }
}

fn test_executor(config: AnalysisConfig) -> ScanRunExecutor {
    ScanRunExecutor::new(
        config,
        None,
        FormIdValueLookup::disabled(),
        None,
        None,
        ScanRunTestHooks::default(),
    )
    .expect("test ScanRunExecutor should build")
}

#[test]
fn check_crashgen_version_for_detected_game_rejects_addictol_below_ae_floor() {
    let executor = test_executor(test_analysis_config("Fallout4", "auto"));

    let (_parsed, status) = executor.check_crashgen_version_for_detected_game_with_name(
        "Addictol v1.0.0 Feb 16 2026 08:02:06",
        Some(RegistryGameVersion::new(1, 11, 191, 0)),
        None,
    );

    assert_eq!(status, CrashgenVersionStatus::Outdated);
}

#[test]
fn check_crashgen_version_for_detected_game_rejects_buffout_below_og_floor() {
    let executor = test_executor(test_analysis_config("Fallout4", "auto"));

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
    let executor = test_executor(test_analysis_config("Fallout4VR", "auto"));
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
    let mut config = test_analysis_config("Fallout4", "auto");
    config.crashgen_name = "Buffout 4".to_string();
    let executor = test_executor(config);

    let xse_modules = HashSet::new();
    let resolved = executor
        .resolve_effective_crashgen_name("Addictol v1.0.0 Feb 16 2026 08:02:06", &xse_modules);

    assert_eq!(resolved, "Addictol");
}

#[test]
fn resolve_effective_crashgen_name_uses_module_fallback_when_header_missing() {
    let mut config = test_analysis_config("Fallout4", "auto");
    config.crashgen_name = "Buffout 4".to_string();
    let executor = test_executor(config);

    let mut xse_modules = HashSet::new();
    xse_modules.insert("addictol.dll".to_string());
    let resolved = executor.resolve_effective_crashgen_name("", &xse_modules);

    assert_eq!(resolved, "Addictol");
}

#[test]
fn resolve_effective_crashgen_name_falls_back_for_ambiguous_modules() {
    let mut config = test_analysis_config("Fallout4", "auto");
    config.crashgen_name = "Buffout 4".to_string();
    let executor = test_executor(config);

    let mut xse_modules = HashSet::new();
    xse_modules.insert("addictol.dll".to_string());
    xse_modules.insert("buffout4.dll".to_string());
    let resolved = executor.resolve_effective_crashgen_name("", &xse_modules);

    assert_eq!(resolved, "Buffout 4");
}

#[test]
fn semantic_settings_analyzer_routes_to_addictol_rules_and_avoids_scaffold() {
    use classic_config_core::{
        AutoscanReportPlacement, CrashgenSettingsRules, Predicate, PreflightAction,
        PreflightActionKind, PreflightRule, RuleSeverity,
    };

    let mut raw_registry: HashMap<String, classic_config_core::CrashgenEntryRaw> = HashMap::new();
    raw_registry.insert(
        "Buffout 4".to_string(),
        classic_config_core::CrashgenEntryRaw {
            display_section: "[Compatibility]".to_string(),
            ignore_keys: vec![],
            checks: vec![],
            settings_rules_version: None,
            settings_rules: None,
        },
    );
    raw_registry.insert(
        "Addictol".to_string(),
        classic_config_core::CrashgenEntryRaw {
            display_section: "[Patches]".to_string(),
            ignore_keys: vec![],
            checks: vec![],
            settings_rules_version: Some(1),
            settings_rules: Some(CrashgenSettingsRules {
                version: 1,
                preflight: vec![PreflightRule {
                    id: "addictol_active".to_string(),
                    when: Predicate::Always,
                    action: PreflightAction {
                        kind: PreflightActionKind::Notice,
                        bucket: AutoscanReportPlacement::Settings,
                        severity: RuleSeverity::Info,
                        message: "Addictol rules active".to_string(),
                        fix: None,
                    },
                }],
                checks: vec![],
            }),
        },
    );
    raw_registry.insert(
        "default".to_string(),
        classic_config_core::CrashgenEntryRaw {
            display_section: String::new(),
            ignore_keys: vec![],
            checks: vec![],
            settings_rules_version: None,
            settings_rules: None,
        },
    );

    let mut config = test_analysis_config("Fallout4", "auto");
    config.crashgen_name = "Buffout 4".to_string();
    config.crashgen_registry = build_crashgen_registry(&raw_registry);
    let executor = test_executor(config);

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
    use classic_config_core::{
        CoreModEntry, ModConflictEntry, ModSolutionCriteria, ModSolutionEntry,
    };
    use indexmap::IndexMap;

    let mut config = test_analysis_config("Fallout4", "auto");
    config.ignore_plugins = vec!["Fallout4.esm".to_string()];
    config.ignore_list = vec![
        String::new(),
        "   ".to_string(),
        "  IgnoredPlugin.esp  ".to_string(),
        "IgnoredCore.dll".to_string(),
    ];
    config.mods_conf = vec![ModConflictEntry {
        mod_a: "IgnoredPlugin".to_string(),
        mod_b: "KeptPlugin".to_string(),
        name_a: "Ignored Plugin".to_string(),
        name_b: "Kept Plugin".to_string(),
        description: "Conflict suppressed by Local Ignore".to_string(),
        fix: None,
        link: None,
    }];
    config.mods_solu = vec![ModSolutionEntry {
        id: "kept-solution".to_string(),
        criteria: ModSolutionCriteria::Any(vec!["KeptPlugin.esp".to_string()]),
        exceptions: Vec::new(),
        name: "Kept Solution".to_string(),
        description: "Remains active when not ignored".to_string(),
    }];
    config.mods_core = vec![CoreModEntry {
        detect: "IgnoredCore.dll".to_string(),
        name: "Ignored Core".to_string(),
        description: "Suppressed by Local Ignore".to_string(),
        gpu: None,
        gpu_mismatch_warning: None,
        exclude_when: None,
    }];

    let executor = test_executor(config);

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
fn check_crashgen_version_delegates_to_config_snapshot_version_registry() {
    let custom_yaml = concat!(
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
    let parsed_yaml = classic_shared_core::yaml::YamlOperations::new()
        .parse_yaml(custom_yaml)
        .expect("custom YAML should parse");
    let custom_registry = Arc::new(
        classic_version_registry_core::VersionRegistry::from_parsed_yaml(&parsed_yaml)
            .expect("custom Version_Registry should validate")
            .expect("custom Version_Registry should be present"),
    );

    let mut config = test_analysis_config("Fallout4", "OG");
    config.version_registry = custom_registry;
    let executor = test_executor(config);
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
