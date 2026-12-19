use super::*;
use crate::crashgen_registry::CrashgenRegistry;
use crate::scan_run::intake::build_crashgen_registry;
use std::collections::HashMap;

fn test_analysis_config(game: &str, selected_game_version: &str) -> AnalysisConfig {
    let selected_version =
        classic_config_core::resolve_registry_version_info(game, selected_game_version);
    AnalysisConfig {
        game: game.to_string(),
        selected_version,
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

    assert_eq!(status, crate::version::CrashgenVersionStatus::Outdated);
}

#[test]
fn check_crashgen_version_for_detected_game_rejects_buffout_below_og_floor() {
    let executor = test_executor(test_analysis_config("Fallout4", "auto"));

    let (_parsed, status) = executor.check_crashgen_version_for_detected_game_with_name(
        "Buffout 4 v1.3.1",
        Some(RegistryGameVersion::new(1, 10, 163, 0)),
        None,
    );

    assert_eq!(status, crate::version::CrashgenVersionStatus::Outdated);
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
    assert_eq!(valid_status, crate::version::CrashgenVersionStatus::Valid);

    let (_parsed, outdated_status) = executor.check_crashgen_version_for_detected_game_with_name(
        "Buffout 4 v1.28.6",
        vr_version,
        Some("Buffout 4"),
    );
    assert_eq!(
        outdated_status,
        crate::version::CrashgenVersionStatus::Outdated
    );
}

#[test]
fn crashgen_configs_for_name_filters_mixed_generator_entries() {
    let version_info = classic_version_registry_core::VersionInfo {
        id: "FO4_TEST".to_string(),
        game: "Fallout4".to_string(),
        is_vr: false,
        version: classic_version_registry_core::GameVersion::new(1, 10, 984, 0),
        display_name: "Test".to_string(),
        short_name: "TEST".to_string(),
        description: String::new(),
        docs_name: "Fallout4".to_string(),
        steam_id: 377160,
        address_library: None,
        xse: None,
        compatible_range: None,
        priority: 100,
        deprecated: false,
        exe_hash: None,
        crashgen_versions: vec![
            classic_version_registry_core::CrashgenConfig::new(
                "1.38.1",
                "Buffout 4",
                "BO4",
                "buffout4.dll",
                "Buffout floor",
                "https://example.invalid/buffout",
            ),
            classic_version_registry_core::CrashgenConfig::new(
                "1.3.0",
                "Addictol",
                "Addictol",
                "addictol.dll",
                "Addictol floor",
                "https://example.invalid/addictol",
            ),
        ],
    };

    let buffout_versions: Vec<&str> =
        ScanRunExecutor::crashgen_configs_for_name(&version_info, "Buffout 4")
            .into_iter()
            .map(|config| config.version.as_str())
            .collect();
    let addictol_versions: Vec<&str> =
        ScanRunExecutor::crashgen_configs_for_name(&version_info, "Addictol")
            .into_iter()
            .map(|config| config.version.as_str())
            .collect();

    assert_eq!(buffout_versions, vec!["1.38.1"]);
    assert_eq!(addictol_versions, vec!["1.3.0"]);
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
