use super::*;
use classic_shared_core::get_runtime;
use classic_version_registry_core::get_version_registry;
use classic_vocabulary::assert_vocabulary_conformance;
use tempfile::tempdir;

const FIXTURE_LOG_SMALL: &str = include_str!("../benches/fixtures/crash-0DB9300.log");
const FIXTURE_LOG_LARGE: &str = include_str!("../benches/fixtures/crash-2022-06-05-12-58-02.log");
const ADDICTOL_AE_GAME_VERSION_HEADER: &str = "Fallout 4 v1.11.191";

fn make_fixture_orchestrator() -> OrchestratorCore {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    config.crashgen_latest = "1.26.2".to_string();
    config.game_version = "1.10.163".to_string();
    config.game_version_vr = "1.2.72".to_string();
    config.xse_acronym = "F4SE".to_string();
    OrchestratorCore::new(config).expect("fixture orchestrator should build")
}

struct FixtureLog {
    _temp: tempfile::TempDir,
    path: String,
}

fn write_fixture_log(filename: &str, contents: &str) -> FixtureLog {
    let temp = tempdir().expect("tempdir should succeed");
    let log_path = temp.path().join(filename);
    std::fs::write(&log_path, contents).expect("fixture log write should succeed");
    FixtureLog {
        _temp: temp,
        path: log_path.to_string_lossy().to_string(),
    }
}

fn addictol_version_newer_than_ae_registry_floor() -> String {
    let match_result = get_version_registry().match_version(
        &classic_version_registry_core::GameVersion::new(1, 11, 191, 0),
        "Fallout4",
        false,
    );
    let version_info = match_result
        .version_info
        .as_ref()
        .expect("Fallout 4 AE registry entry should exist");
    let floor = OrchestratorCore::crashgen_configs_for_name(version_info, "Addictol")
        .into_iter()
        .filter(|config| !config.exact_match)
        .filter_map(|config| crate::version::CrashgenVersion::parse(&config.version))
        .min()
        .expect("Addictol should have an AE registry floor");

    format!("{}.{}.{}", floor.major, floor.minor, floor.patch + 1)
}

fn make_yaml_data(classic_version: &str) -> classic_config_core::YamlDataCore {
    classic_config_core::YamlDataCore {
        classic_game_hints: Vec::new(),
        classic_records_list: Vec::new(),
        classic_version: classic_version.to_string(),
        classic_version_date: String::new(),
        crashgen_name: "Buffout 4".to_string(),
        crashgen_latest_og: String::new(),
        crashgen_ignore: Vec::new(),
        warn_noplugins: String::new(),
        warn_outdated: String::new(),
        mods_plugin_limit: String::new(),
        xse_acronym: "F4SE".to_string(),
        game_ignore_plugins: Vec::new(),
        game_ignore_records: Vec::new(),
        ignore_list: Vec::new(),
        suspect_error_rules: Vec::new(),
        suspect_stack_rules: Vec::new(),
        game_mods_conf: Vec::new(),
        game_mods_core: Vec::new(),
        game_mods_freq: Vec::new(),
        game_mods_solu: Vec::new(),
        autoscan_text: String::new(),
        game_version: String::new(),
        game_root_name: "Fallout4".to_string(),
        crashgen_registry: std::collections::HashMap::new(),
    }
}

fn build_orchestrator_with_structured_mods_solu(mods_solu_yaml: &str) -> OrchestratorCore {
    let main_yaml = concat!(
        "CLASSIC_Info:\n",
        "  version: \"7.31.0\"\n",
        "  version_date: \"2024-01-15\"\n",
        "CLASSIC_Interface:\n",
        "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
    );
    let game_yaml = format!(
        concat!(
            "Game_Info:\n",
            "  XSE_Acronym: \"F4SE\"\n",
            "  GameVersion: \"1.10.163\"\n",
            "  CRASHGEN_LatestVer: \"1.28.6\"\n",
            "  CRASHGEN_LogName: \"Buffout 4\"\n",
            "  Main_Root_Name: \"Fallout4\"\n",
            "{}"
        ),
        mods_solu_yaml
    );
    let ignore_yaml = "CLASSIC_Ignore_Fallout4: []\n";
    let yaml = classic_config_core::YamlDataCore::from_yaml_content(
        main_yaml,
        &game_yaml,
        ignore_yaml,
        "Fallout4".to_string(),
        "auto".to_string(),
    )
    .expect("structured Mods_SOLU yaml should load");
    let config = build_analysis_config_from_yaml(
        &yaml,
        "Fallout4",
        "auto",
        false,
        false,
        false,
        Vec::new(),
        &VersionRegistryScope::default_scope(),
    );

    OrchestratorCore::new(config).expect("orchestrator should build")
}

fn structured_mods_solu_log(plugins: &[(&str, &str)]) -> String {
    let mut lines = vec![
        "Fallout 4 v1.11.191".to_string(),
        "Buffout 4 v1.28.6".to_string(),
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000"
            .to_string(),
        String::new(),
        "PROBABLE CALL STACK:".to_string(),
        "stack frame".to_string(),
        "MODULES:".to_string(),
        "kernel32.dll v10.0.0".to_string(),
        "F4SE PLUGINS:".to_string(),
        "buffout4.dll v1.28.6".to_string(),
        "PLUGINS:".to_string(),
    ];

    lines.extend(
        plugins
            .iter()
            .map(|(plugin_id, plugin_name)| format!("[{plugin_id}] {plugin_name}")),
    );

    lines.extend([
        "REGISTERS:".to_string(),
        "RAX 0x0".to_string(),
        "STACK:".to_string(),
        "stack dump line".to_string(),
    ]);

    lines.join("\n")
}

#[test]
fn build_analysis_config_does_not_double_prefix_classic_version() {
    let yaml = make_yaml_data("v9.0.0");

    let config = build_analysis_config_from_yaml(
        &yaml,
        "Fallout4",
        "auto",
        false,
        false,
        false,
        Vec::new(),
        &VersionRegistryScope::default_scope(),
    );

    assert_eq!(config.classic_version, "v9.0.0");
}

#[test]
fn build_analysis_config_uses_registry_metadata_when_yaml_game_info_is_missing() {
    let mut yaml = make_yaml_data("v9.0.0");
    yaml.crashgen_name.clear();
    yaml.crashgen_latest_og.clear();
    yaml.xse_acronym.clear();
    yaml.game_version.clear();
    yaml.crashgen_registry.insert(
        "Buffout 4".to_string(),
        classic_config_core::CrashgenEntryRaw {
            display_section: "[Compatibility]".to_string(),
            ignore_keys: vec![],
            checks: vec!["achievements".to_string()],
            settings_rules_version: None,
            settings_rules: None,
        },
    );
    yaml.crashgen_registry.insert(
        "default".to_string(),
        classic_config_core::CrashgenEntryRaw {
            display_section: String::new(),
            ignore_keys: vec![],
            checks: vec![],
            settings_rules_version: None,
            settings_rules: None,
        },
    );

    let config = build_analysis_config_from_yaml(
        &yaml,
        "Fallout4",
        "auto",
        false,
        false,
        false,
        Vec::new(),
        &VersionRegistryScope::default_scope(),
    );

    assert_eq!(config.crashgen_name, "Buffout 4");
    assert!(!config.crashgen_latest.is_empty());
    assert_eq!(config.xse_acronym, "F4SE");
    // Auto mode resolves to the configured registry default for Fallout4.
    assert_eq!(config.game_version, "1.11.221");
    assert_eq!(config.game_version_vr, "1.2.72");
    assert_eq!(
        config
            .crashgen_registry
            .lookup(&config.crashgen_name)
            .display_section,
        "[Compatibility]"
    );
}

#[test]
fn build_analysis_config_resolves_registry_metadata_for_spaced_game_and_root_name() {
    let mut yaml = make_yaml_data("v9.0.0");
    yaml.game_root_name = "Fallout 4".to_string();
    yaml.crashgen_name.clear();
    yaml.crashgen_latest_og.clear();
    yaml.xse_acronym.clear();
    yaml.game_version.clear();

    let config = build_analysis_config_from_yaml(
        &yaml,
        "Fallout 4",
        "auto",
        false,
        false,
        false,
        Vec::new(),
        &VersionRegistryScope::default_scope(),
    );

    assert_eq!(config.crashgen_name, "Buffout 4");
    assert_eq!(config.game_version, "1.11.221");
    assert_eq!(config.game_version_vr, "1.2.72");
}

#[test]
fn build_analysis_config_resolves_identical_metadata_for_spaced_and_compact_names() {
    let mut compact_yaml = make_yaml_data("v9.0.0");
    compact_yaml.crashgen_name.clear();
    compact_yaml.crashgen_latest_og.clear();
    compact_yaml.xse_acronym.clear();
    compact_yaml.game_version.clear();

    let mut spaced_yaml = compact_yaml.clone();
    spaced_yaml.game_root_name = "Fallout 4".to_string();

    let compact_config = build_analysis_config_from_yaml(
        &compact_yaml,
        "Fallout4",
        "auto",
        false,
        false,
        false,
        Vec::new(),
        &VersionRegistryScope::default_scope(),
    );
    let spaced_config = build_analysis_config_from_yaml(
        &spaced_yaml,
        "Fallout 4",
        "auto",
        false,
        false,
        false,
        Vec::new(),
        &VersionRegistryScope::default_scope(),
    );

    assert_eq!(spaced_config.crashgen_name, compact_config.crashgen_name);
    assert_eq!(
        spaced_config.crashgen_latest,
        compact_config.crashgen_latest
    );
    assert_eq!(spaced_config.xse_acronym, compact_config.xse_acronym);
    assert_eq!(spaced_config.game_version, compact_config.game_version);
    assert_eq!(
        spaced_config.game_version_vr,
        compact_config.game_version_vr
    );
}

#[test]
fn orchestrator_plugin_limit_matches_vr_version_from_built_config() {
    let mut yaml = make_yaml_data("v9.0.0");
    yaml.game_ignore_plugins.push("Fallout4.esm".to_string());

    let config = build_analysis_config_from_yaml(
        &yaml,
        "Fallout4",
        "auto",
        false,
        false,
        false,
        Vec::new(),
        &VersionRegistryScope::default_scope(),
    );
    let orchestrator = OrchestratorCore::new(config).unwrap();
    let analyzer = orchestrator.plugin_analyzer.as_ref().unwrap();

    let segment = vec!["[FF] PluginLimit.esp".to_string()];
    let (triggered, disabled) = analyzer
        .check_plugin_limit(&segment, "1.2.72", "1.36.0")
        .unwrap();

    assert!(triggered);
    assert!(!disabled);
}

#[test]
fn check_crashgen_version_for_detected_game_rejects_addictol_below_ae_floor() {
    let config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let (_parsed, status) = orchestrator.check_crashgen_version_for_detected_game(
        "Addictol v1.0.0 Feb 16 2026 08:02:06",
        "Fallout 4 v1.11.191",
    );

    assert_eq!(status, crate::version::CrashgenVersionStatus::Outdated);
}

#[test]
fn check_crashgen_version_for_detected_game_rejects_buffout_below_og_floor() {
    let config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let (_parsed, status) = orchestrator
        .check_crashgen_version_for_detected_game("Buffout 4 v1.3.1", "Fallout 4 v1.10.163");

    assert_eq!(status, crate::version::CrashgenVersionStatus::Outdated);
}

#[test]
fn process_log_accepts_addictol_versions_newer_than_registry_floor() {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    let orchestrator = OrchestratorCore::new(config).unwrap();
    let addictol_version = addictol_version_newer_than_ae_registry_floor();
    let addictol_header = format!("Addictol v{addictol_version} Feb 16 2026 08:02:06");
    let addictol_module = format!("addictol.dll v{addictol_version}");

    let log_contents = [
        ADDICTOL_AE_GAME_VERSION_HEADER,
        addictol_header.as_str(),
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        addictol_module.as_str(),
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");
    let fixture = write_fixture_log("addictol-newer-than-floor.log", &log_contents);

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("addictol fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(report_text.contains("✅ *You have a valid version of Addictol!*"));
    assert!(!report_text.contains("OUTDATED"));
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
        OrchestratorCore::crashgen_configs_for_name(&version_info, "Buffout 4")
            .into_iter()
            .map(|config| config.version.as_str())
            .collect();
    let addictol_versions: Vec<&str> =
        OrchestratorCore::crashgen_configs_for_name(&version_info, "Addictol")
            .into_iter()
            .map(|config| config.version.as_str())
            .collect();

    assert_eq!(buffout_versions, vec!["1.38.1"]);
    assert_eq!(addictol_versions, vec!["1.3.0"]);
}

#[test]
fn process_log_marks_og_legacy_buffout_1286_valid() {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let log_contents = [
        "Fallout 4 v1.10.163",
        "Buffout 4 v1.28.6",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Compatibility]",
        "Achievements: true",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "buffout4.dll v1.28.6",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");
    let fixture = write_fixture_log("buffout-og-legacy-valid.log", &log_contents);

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("OG legacy Buffout fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(report_text.contains("✅ *You have a valid version of Buffout 4!*"));
}

#[test]
fn process_log_marks_og_midrange_buffout_outdated() {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    let orchestrator = OrchestratorCore::new(config).unwrap();

    for version in ["1.30.0", "1.37.0"] {
        let log_contents = [
            "Fallout 4 v1.10.163",
            &format!("Buffout 4 v{version}"),
            "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
            "",
            "[Compatibility]",
            "Achievements: true",
            "SYSTEM SPECS:",
            "GPU #1: NVIDIA GeForce RTX 4090",
            "PROBABLE CALL STACK:",
            "stack frame",
            "MODULES:",
            "kernel32.dll v10.0.0",
            "F4SE PLUGINS:",
            &format!("buffout4.dll v{version}"),
            "PLUGINS:",
            "[00] Fallout4.esm",
            "REGISTERS:",
            "RAX 0x0",
            "STACK:",
            "stack dump line",
        ]
        .join("\n");
        let fixture =
            write_fixture_log(&format!("buffout-og-outdated-{version}.log"), &log_contents);

        let result = get_runtime()
            .block_on(orchestrator.process_log(fixture.path.clone()))
            .expect("OG outdated Buffout fixture should process");
        let report_text = result.report_lines.join("");

        assert!(result.success, "Buffout {version} should still process");
        assert!(
            report_text.contains("***❌ WARNING: YOUR Buffout 4 IS OUTDATED!"),
            "Buffout {version} on OG should be outdated"
        );
    }
}

#[test]
fn process_log_does_not_validate_old_buffout_against_addictol_floor() {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let log_contents = [
        "Fallout 4 v1.10.984",
        "Buffout 4 v1.30.0",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Compatibility]",
        "Achievements: true",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "buffout4.dll v1.30.0",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");
    let fixture = write_fixture_log("buffout-older-than-own-floor.log", &log_contents);

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("buffout fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(report_text.contains("***❌ WARNING: YOUR Buffout 4 IS OUTDATED!"));
}

#[test]
fn resolve_effective_crashgen_name_prefers_addictol_header() {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let xse_modules = HashSet::new();
    let resolved = orchestrator
        .resolve_effective_crashgen_name("Addictol v1.0.0 Feb 16 2026 08:02:06", &xse_modules);

    assert_eq!(resolved, "Addictol");
}

#[test]
fn resolve_effective_crashgen_name_uses_module_fallback_when_header_missing() {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let mut xse_modules = HashSet::new();
    xse_modules.insert("addictol.dll".to_string());
    let resolved = orchestrator.resolve_effective_crashgen_name("", &xse_modules);

    assert_eq!(resolved, "Addictol");
}

#[test]
fn extract_module_names_accepts_chained_borrowed_iterators() {
    let mods = ["kernel32.dll v10.0.0", "user32.dll v10.0.0"];
    let xse = ["addictol.dll v1.0.0"];

    let extracted = extract_module_names(mods.iter().chain(xse.iter()));

    assert_eq!(extracted.len(), 3);
    assert!(extracted.contains("kernel32.dll"));
    assert!(extracted.contains("user32.dll"));
    assert!(extracted.contains("addictol.dll"));
}

#[test]
fn scan_analysis_context_builds_from_arc_sections() {
    let parser = LogParser::new(None).unwrap();
    let processed_lines = vec![
        "[Compatibility]".to_string(),
        "Achievements: true".to_string(),
        "[Patches]".to_string(),
        "Achievements: false".to_string(),
        "SYSTEM SPECS:".to_string(),
        "GPU #1: NVIDIA GeForce RTX 4090".to_string(),
        "PROBABLE CALL STACK:".to_string(),
        "stack frame".to_string(),
        "MODULES:".to_string(),
        "kernel32.dll v10.0.0".to_string(),
        "F4SE PLUGINS:".to_string(),
        "addictol.dll v1.0.0".to_string(),
        "PLUGINS:".to_string(),
        "[00] Fallout4.esm".to_string(),
        "REGISTERS:".to_string(),
        "RAX 0x0".to_string(),
        "STACK:".to_string(),
        "stack dump line".to_string(),
    ];
    let arc_lines: Vec<Arc<str>> = processed_lines
        .iter()
        .map(|line| Arc::from(line.as_str()))
        .collect();
    let segments = parser.parse_all_sections_arc(&arc_lines);

    let context = ScanAnalysisContext::from_sections(&segments);

    // Segment derivation leaves the line copy to `from_processed_lines` (audit S8).
    assert!(context.processed_lines.is_empty());
    assert_eq!(
        context.combined_crash_lines,
        vec![
            "stack frame".to_string(),
            "RAX 0x0".to_string(),
            "stack dump line".to_string(),
        ]
    );
    assert_eq!(context.plugin_lines, vec!["[00] Fallout4.esm".to_string()]);
    assert_eq!(
        context.system_segment_lines,
        vec!["GPU #1: NVIDIA GeForce RTX 4090".to_string()]
    );
    assert_eq!(
        context
            .crashgen_settings
            .value_for("Compatibility", "Achievements"),
        Some("true")
    );
    assert_eq!(
        context
            .crashgen_settings
            .value_for("Patches", "Achievements"),
        Some("false")
    );
    assert!(context.xse_modules_for_settings.contains("kernel32.dll"));
    assert!(context.xse_modules_for_settings.contains("addictol.dll"));
}

#[test]
fn resolve_effective_crashgen_name_falls_back_for_ambiguous_modules() {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let mut xse_modules = HashSet::new();
    xse_modules.insert("addictol.dll".to_string());
    xse_modules.insert("buffout4.dll".to_string());
    let resolved = orchestrator.resolve_effective_crashgen_name("", &xse_modules);

    assert_eq!(resolved, "Buffout 4");
}

#[test]
fn fake_bot_mode_treats_buffout4ae_dll_as_real_buffout() {
    let mut xse_modules = HashSet::new();
    xse_modules.insert("buffout4ae.dll".to_string());

    assert!(
        !OrchestratorCore::is_fake_bot_compatible_mode("Buffout 4 v1.28.6", &xse_modules),
        "buffout4ae.dll should count as a real Buffout module"
    );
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

    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    config.crashgen_registry = build_crashgen_registry(&raw_registry);
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let mut xse_modules = HashSet::new();
    xse_modules.insert("addictol.dll".to_string());
    let effective_name = orchestrator
        .resolve_effective_crashgen_name("Addictol v1.0.0 Feb 16 2026 08:02:06", &xse_modules);
    assert_eq!(effective_name, "Addictol");

    let analyzer = OrchestratorCore::crashgen_settings_analyzer_for_name(
        &orchestrator.config,
        &effective_name,
    )
    .unwrap();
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
fn process_log_promotes_placement_compatibility_notice_into_error_information() {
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
                    id: "buffout_addictol_incompatible".to_string(),
                    when: Predicate::All(vec![
                        Predicate::PluginAny(vec!["addictol.dll".to_string()]),
                        Predicate::PluginAny(vec!["buffout4.dll".to_string()]),
                    ]),
                    action: PreflightAction {
                        kind: PreflightActionKind::NoticeAndSkipRemaining,
                        bucket: AutoscanReportPlacement::ErrorInformation,
                        severity: RuleSeverity::Warning,
                        message: "{crashgen_name} and Buffout 4 are incompatible, remove one to avoid crashes.".to_string(),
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

    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    config.crashgen_registry = build_crashgen_registry(&raw_registry);
    let orchestrator = OrchestratorCore::new(config).unwrap();
    let addictol_version = addictol_version_newer_than_ae_registry_floor();
    let addictol_header = format!("Addictol v{addictol_version} Feb 16 2026 08:02:06");
    let addictol_module = format!("addictol.dll v{addictol_version}");

    let log_contents = [
        ADDICTOL_AE_GAME_VERSION_HEADER,
        addictol_header.as_str(),
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Patches]",
        "bThreads: true",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        addictol_module.as_str(),
        "buffout4.dll v1.28.6",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");
    let fixture = write_fixture_log("placement-addictol.log", &log_contents);

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("bucketed fixture should process");
    let report_text = result.report_lines.join("");

    let status_line = "✅ *You have a valid version of Addictol!*";
    let compatibility_notice =
        "**# ⚠️ NOTICE : Addictol and Buffout 4 are incompatible, remove one to avoid crashes. #**";
    let suspect_header = "### Checking for Known Crash Messages, Errors and Suspects";

    assert!(result.success);
    assert!(report_text.contains("### Error Information"));
    assert!(report_text.contains(status_line));
    assert!(report_text.contains(compatibility_notice));
    assert!(!report_text.contains("### Checking for Settings-related Issues"));

    let status_index = report_text.find(status_line).unwrap();
    let notice_index = report_text.find(compatibility_notice).unwrap();
    let suspect_index = report_text.find(suspect_header).unwrap();
    assert!(status_index < notice_index);
    assert!(notice_index < suspect_index);
}

#[test]
fn process_log_skips_fake_bot_compatible_buffout_version_and_settings_checks() {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let log_contents = [
        "Fallout 4 v1.11.191",
        "Buffout 4 v1.1.0",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Compatibility]",
        "Achievements: true",
        "MemoryManager: true",
        "ArchiveLimit: false",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "fake-buffout.dll v1.0.0",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");
    let fixture = write_fixture_log("fake-bot-compatible.log", &log_contents);

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("fake bot-compatible fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(report_text.contains("Bot Compatible Mode"));
    assert!(
        report_text.contains("Version and Settings checks are disabled"),
        "report should explain why checks were skipped"
    );
    assert!(
        !report_text.contains("OUTDATED"),
        "fake bot-compatible logs should not emit outdated-version warnings"
    );
    assert!(
        !report_text.contains("### Checking for Settings-related Issues"),
        "fake bot-compatible logs should skip settings validation"
    );
}

#[test]
fn process_log_skips_checks_when_buffout_header_lacks_buffout_module() {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let log_contents = [
        "Fallout 4 v1.11.191",
        "Buffout 4 v1.28.6",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Compatibility]",
        "Achievements: true",
        "MemoryManager: true",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "addictol.dll v1.1.0",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");
    let fixture = write_fixture_log(
        "fake-bot-compatible-missing-buffout-module.log",
        &log_contents,
    );

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("missing buffout module fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(
        report_text.contains("Bot Compatible Mode"),
        "logs claiming Buffout 4 without buffout4.dll should be treated as bot-compatible"
    );
    assert!(
        !report_text.contains("### Checking for Settings-related Issues"),
        "missing buffout4.dll should suppress settings validation for fake Buffout logs"
    );
}

#[test]
fn derive_config_layout_returns_og_for_valid_non_vr_version() {
    let config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let layout = orchestrator.derive_scanlog_config_layout("Fallout 4 v1.10.163");
    assert_eq!(layout, classic_config_core::ConfigLayout::Og);
}

#[test]
fn derive_config_layout_returns_og_for_valid_vr_version() {
    let config = AnalysisConfig::new("Fallout4".to_string(), "VR".to_string());
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let layout = orchestrator.derive_scanlog_config_layout("Fallout 4 VR v1.2.72");
    assert_eq!(layout, classic_config_core::ConfigLayout::Og);
}

#[test]
fn derive_config_layout_returns_unknown_for_invalid_header_version() {
    let config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    let orchestrator = OrchestratorCore::new(config).unwrap();

    let layout = orchestrator.derive_scanlog_config_layout("not a valid version line");
    assert_eq!(layout, classic_config_core::ConfigLayout::Unknown);
}

/// Builds a Crash Log with the given header lines, optional stack frame, and plugin entries.
fn crash_log_text(
    game: &str,
    crashgen: &str,
    stack_frame: Option<&str>,
    plugins: &[&str],
) -> String {
    let mut text = format!(
        "{game}\n{crashgen}\n\nUnhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x7FF6EF4C3512 Fallout4.exe+0733512\n\n"
    );
    if let Some(frame) = stack_frame {
        text.push_str(&format!("PROBABLE CALL STACK:\n    {frame}\n\n"));
    }
    text.push_str("MODULES:\n    Fallout4.exe v1.10.163.0\n\nPLUGINS:\n");
    for plugin in plugins {
        text.push_str(&format!("    {plugin}\n"));
    }
    text
}

/// Parses raw log text into the named segment map the orchestrator works from.
fn segments_of(text: &str) -> HashMap<String, Vec<Arc<str>>> {
    let lines: Vec<Arc<str>> = text.lines().map(Arc::from).collect();
    LogParser::new(None)
        .expect("parser should build")
        .parse_all_sections_arc(&lines)
}

const PLUGIN_LIMIT_NOTICE: &str = "PLUGIN LIMIT NOTICE FOR TESTS";

/// Fixture orchestrator that also carries an authored plugin-limit notice.
fn make_plugin_limit_orchestrator() -> OrchestratorCore {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    config.crashgen_latest = "1.26.2".to_string();
    config.game_version = "1.10.163".to_string();
    config.game_version_vr = "1.2.72".to_string();
    config.xse_acronym = "F4SE".to_string();
    config.plugin_limit_notice = PLUGIN_LIMIT_NOTICE.to_string();
    OrchestratorCore::new(config).expect("plugin-limit orchestrator should build")
}

#[test]
fn stack_trace_detection_accepts_either_trace_and_nothing_else() {
    assert!(segments_have_stack_trace(&segments_of(
        "PROBABLE CALL STACK:\n    [0] Fallout4.exe+0733512\nMODULES:\n"
    )));
    assert!(segments_have_stack_trace(&segments_of(
        "REGISTERS:\n    RAX 0x0\nSTACK:\n    [RSP+0] 0x0\n"
    )));
    // A header with nothing under it, or registers alone, is not a stack trace.
    assert!(!segments_have_stack_trace(&segments_of(
        "PROBABLE CALL STACK:\n   \n\nMODULES:\n    Fallout4.exe\nREGISTERS:\n    RAX 0x0\n"
    )));
    assert!(!segments_have_stack_trace(&segments_of(
        "Fallout 4 v1.10.163\nBuffout 4 v1.31.1 Feb 28 2023 00:32:02\n"
    )));
}

#[test]
fn log_without_stack_trace_is_unsolved_and_gets_no_report() {
    let orchestrator = make_fixture_orchestrator();
    // The real corpus shape: crashgen wrote its two header lines and nothing else.
    let fixture = write_fixture_log(
        "crash-header-only.log",
        "Fallout 4 v1.10.163\nBuffout 4 v1.31.1 Feb 28 2023 00:32:02\n",
    );

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("an Unsolved log is a result, not an error");

    assert!(result.unsolved);
    assert!(!result.success);
    assert!(result.report_lines.is_empty());
    assert_eq!(
        result.error.as_deref(),
        Some(UNSOLVED_NO_STACK_TRACE_MESSAGE)
    );
}

#[test]
fn missing_plugin_list_alone_does_not_make_a_log_unsolved() {
    let orchestrator = make_fixture_orchestrator();
    let fixture = write_fixture_log(
        "crash-no-plugins.log",
        &crash_log_text(
            "Fallout 4 v1.10.163",
            "Buffout 4 v1.37.0",
            Some("[0] Fallout4.exe+0733512"),
            &[],
        ),
    );

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("log should process");

    assert!(result.success, "{:?}", result.error);
    assert!(!result.unsolved);
    assert!(!result.report_lines.is_empty());
}

#[test]
fn simplify_logs_rules_cannot_make_an_intact_log_unsolved() {
    // A removal rule matching every stack frame empties the filtered call stack; the log
    // on disk still has its trace, so it must be analyzed, not treated as Unsolved.
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    config.game_version = "1.10.163".to_string();
    config.simplify_logs = true;
    config.remove_list = vec!["Fallout4.exe+".to_string()];
    let orchestrator = OrchestratorCore::new(config).expect("orchestrator should build");
    let fixture = write_fixture_log(
        "crash-simplified-stack.log",
        &crash_log_text(
            "Fallout 4 v1.10.163",
            "Buffout 4 v1.37.0",
            Some("[0] Fallout4.exe+0733512"),
            &["[00] Fallout4.esm"],
        ),
    );

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("log should process");

    assert!(!result.unsolved, "{:?}", result.error);
    assert!(result.success, "{:?}", result.error);
}

#[test]
fn plugin_limit_notice_leads_the_plugin_section_for_an_og_log() {
    let orchestrator = make_plugin_limit_orchestrator();
    let fixture = write_fixture_log(
        "crash-plugin-limit.log",
        &crash_log_text(
            "Fallout 4 v1.10.163",
            "Buffout 4 v1.37.0",
            Some("[0] Fallout4.exe+0733512"),
            &[
                "[00] Fallout4.esm",
                "[FE] FullPlugin.esp",
                "[FF] LastPlugin.esp",
            ],
        ),
    );

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("log should process");
    let report = result.report_lines.concat();

    let section = report
        .find("Checking for Plugin-related Errors")
        .expect("plugin section should be rendered");
    let notice = report
        .find(PLUGIN_LIMIT_NOTICE)
        .expect("plugin-limit notice should be rendered");
    assert!(
        notice > section,
        "notice should sit inside the plugin section"
    );
    assert_eq!(report.matches(PLUGIN_LIMIT_NOTICE).count(), 1);
}

#[test]
fn plugin_limit_uses_the_logs_own_versions_not_the_configured_game() {
    // The orchestrator is configured for OG, where [FF] means the limit was hit. This log
    // was written by NG with a pre-1.37 Buffout, whose [FF] does not, so no notice.
    let orchestrator = make_plugin_limit_orchestrator();
    let fixture = write_fixture_log(
        "crash-ng-ff.log",
        &crash_log_text(
            "Fallout 4 v1.10.984",
            "Buffout 4 v1.36.0",
            Some("[0] Fallout4.exe+0733512"),
            &["[00] Fallout4.esm", "[FF] LastPlugin.esp"],
        ),
    );

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("log should process");

    assert!(result.success, "{:?}", result.error);
    assert!(!result.report_lines.concat().contains(PLUGIN_LIMIT_NOTICE));
}

#[test]
fn process_log_with_progress_reports_monotonic_phases_for_fixture() {
    let orchestrator = make_fixture_orchestrator();
    let fixture = write_fixture_log("progress-fixture.log", FIXTURE_LOG_SMALL);
    let mut phases = Vec::new();

    let result = get_runtime().block_on(orchestrator.process_log_with_progress(
        fixture.path.clone(),
        |phase| {
            phases.push(phase);
        },
    ));

    let result = result.expect("fixture processing should succeed");
    assert!(result.success);
    assert_eq!(
        phases,
        vec![
            ScanProgressPhase::Setup,
            ScanProgressPhase::Parse,
            ScanProgressPhase::Analyze,
            ScanProgressPhase::Finalize,
        ]
    );
}

#[test]
fn process_log_missing_fixture_returns_error_after_setup_phase() {
    let orchestrator = make_fixture_orchestrator();
    let mut phases = Vec::new();

    let result = get_runtime().block_on(
        orchestrator.process_log_with_progress("missing-fixture.log".to_string(), |phase| {
            phases.push(phase)
        }),
    );

    assert!(result.is_err());
    assert_eq!(phases, vec![ScanProgressPhase::Setup]);
}

#[test]
fn process_log_large_fixture_preserves_basic_report_shape() {
    let orchestrator = make_fixture_orchestrator();
    let fixture = write_fixture_log("heavy-fixture.log", FIXTURE_LOG_LARGE);

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("large fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(report_text.contains("Generated by CLASSIC"));
    assert!(report_text.contains("Checking for Known Crash Messages, Errors and Suspects"));
    assert!(report_text.contains("### End of Report"));
}

#[test]
fn process_log_ignores_legacy_mods_opc2_yaml_entries() {
    let main_yaml = concat!(
        "CLASSIC_Info:\n",
        "  version: \"7.31.0\"\n",
        "  version_date: \"2024-01-15\"\n",
        "CLASSIC_Interface:\n",
        "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
    );
    let game_yaml = concat!(
        "Game_Info:\n",
        "  XSE_Acronym: \"F4SE\"\n",
        "  GameVersion: \"1.10.163\"\n",
        "  CRASHGEN_LatestVer: \"1.28.6\"\n",
        "  CRASHGEN_LogName: \"Buffout 4\"\n",
        "  Main_Root_Name: \"Fallout4\"\n",
        "Mods_OPC2:\n",
        "  OpcMod: \"OPC2 mod\"\n",
    );
    let ignore_yaml = "CLASSIC_Ignore_Fallout4: []\n";
    let yaml = classic_config_core::YamlDataCore::from_yaml_content(
        main_yaml,
        game_yaml,
        ignore_yaml,
        "Fallout4".to_string(),
        "auto".to_string(),
    )
    .expect("yaml fixture should load");
    let config = build_analysis_config_from_yaml(
        &yaml,
        "Fallout4",
        "auto",
        false,
        false,
        false,
        Vec::new(),
        &VersionRegistryScope::default_scope(),
    );
    let orchestrator = OrchestratorCore::new(config).expect("orchestrator should build");

    let log_contents = [
        "Fallout 4 v1.11.191",
        "Buffout 4 v1.28.6",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "buffout4.dll v1.28.6",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "[01] OpcMod.esp",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");
    let fixture = write_fixture_log("legacy-opc2.log", &log_contents);

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(
        !report_text.contains(
            "### Checking For Mods That Are Outdated, Redundant, or Have Community Patches"
        )
    );
}

/// Builds the fixture orchestrator with Simplify Logs set and `(void*)` as the only removal entry.
fn make_simplifying_orchestrator(simplify_logs: bool) -> OrchestratorCore {
    let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    config.crashgen_name = "Buffout 4".to_string();
    config.crashgen_latest = "1.26.2".to_string();
    config.game_version = "1.10.163".to_string();
    config.game_version_vr = "1.2.72".to_string();
    config.xse_acronym = "F4SE".to_string();
    config.simplify_logs = simplify_logs;
    config.remove_list = vec!["(void*)".to_string()];
    OrchestratorCore::new(config).expect("simplifying orchestrator should build")
}

#[test]
fn process_log_carries_simplified_lines_only_when_simplify_logs_is_on() {
    assert!(
        FIXTURE_LOG_SMALL.contains("(void*)"),
        "the fixture must contain a line Simplify Logs removes"
    );
    let fixture = write_fixture_log("crash-simplify.log", FIXTURE_LOG_SMALL);

    let simplified = get_runtime()
        .block_on(make_simplifying_orchestrator(true).process_log(fixture.path.clone()))
        .expect("fixture should process with Simplify Logs on");
    let plain = get_runtime()
        .block_on(make_simplifying_orchestrator(false).process_log(fixture.path.clone()))
        .expect("fixture should process with Simplify Logs off");

    let lines = simplified
        .simplified_log_lines
        .as_ref()
        .expect("Simplify Logs on should carry the reformatted lines");
    assert!(!lines.is_empty());
    assert!(lines.iter().all(|line| !line.contains("(void*)")));
    assert!(plain.simplified_log_lines.is_none());
    assert_eq!(
        std::fs::read_to_string(&fixture.path).expect("fixture should stay readable"),
        FIXTURE_LOG_SMALL,
        "analysis must never rewrite the Crash Log"
    );
}

#[test]
fn process_log_renders_structured_mods_solu_any_matches() {
    let orchestrator = build_orchestrator_with_structured_mods_solu(concat!(
        "Mods_SOLU:\n",
        "  - id: high-resolution-dlc\n",
        "    criteria:\n",
        "      any:\n",
        "        - DLCUltraHighResolution\n",
        "        - HighResPack\n",
        "    name: High Resolution DLC\n",
        "    description: |\n",
        "      Disable the official texture pack.\n",
        "      It causes crashes and stutter.\n"
    ));
    let log_contents = structured_mods_solu_log(&[("01", "DLCUltraHighResolution.esp")]);
    let processed_lines = orchestrator
        .reformat_crash_data_inline(&log_contents.lines().map(str::to_string).collect::<Vec<_>>());
    let context = ScanAnalysisContext::from_processed_lines(&orchestrator.parser, processed_lines);
    assert!(
        !context.plugin_lines.is_empty(),
        "plugin segment should not be empty"
    );

    let analyzer = orchestrator
        .plugin_analyzer
        .as_ref()
        .expect("orchestrator should have a plugin analyzer");
    let (plugins, _limit_triggered, _limit_disabled) = analyzer
        .loadorder_scan_log(
            &context.plugin_lines,
            Some(orchestrator.config.game_version.as_str()),
            Some(orchestrator.config.crashgen_latest.as_str()),
        )
        .expect("plugin analyzer should parse the fixture plugins");
    assert_eq!(
        plugins.get("DLCUltraHighResolution.esp"),
        Some(&"01".to_string())
    );
    let fixture = write_fixture_log("mods-solu-any.log", &log_contents);

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(report_text.contains("### Checking For Mods That HAVE SOLUTIONS"));
    assert!(report_text.contains("FOUND : [01] High Resolution DLC"));
    assert!(report_text.contains("Disable the official texture pack."));
    assert!(report_text.contains("It causes crashes and stutter."));
}

#[test]
fn process_log_requires_all_structured_mods_solu_criteria() {
    let orchestrator = build_orchestrator_with_structured_mods_solu(concat!(
        "Mods_SOLU:\n",
        "  - id: bodyslide-patch\n",
        "    criteria:\n",
        "      all:\n",
        "        - LooksMenu\n",
        "        - CBBE\n",
        "    name: BodySlide Patch\n",
        "    description: |\n",
        "      Install the compatibility patch.\n"
    ));
    let fixture = write_fixture_log(
        "mods-solu-all.log",
        &structured_mods_solu_log(&[("02", "LooksMenu.esp")]),
    );

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(!report_text.contains("BodySlide Patch"));
    assert!(!report_text.contains("### Checking For Mods That HAVE SOLUTIONS"));
}

#[test]
fn process_log_suppresses_structured_mods_solu_exceptions() {
    let orchestrator = build_orchestrator_with_structured_mods_solu(concat!(
        "Mods_SOLU:\n",
        "  - id: ebf-redux\n",
        "    criteria:\n",
        "      any:\n",
        "        - EveryonesBestFriend\n",
        "    exceptions:\n",
        "      - UFO4P\n",
        "    name: Everyone's Best Friend\n",
        "    description: |\n",
        "      Install the compatibility patch.\n"
    ));
    let fixture = write_fixture_log(
        "mods-solu-exception.log",
        &structured_mods_solu_log(&[("03", "EveryonesBestFriend.esp"), ("04", "UFO4P.esp")]),
    );

    let result = get_runtime()
        .block_on(orchestrator.process_log(fixture.path.clone()))
        .expect("fixture should process");
    let report_text = result.report_lines.join("");

    assert!(result.success);
    assert!(!report_text.contains("Everyone's Best Friend"));
    assert!(!report_text.contains("### Checking For Mods That HAVE SOLUTIONS"));
}

// --- Vocabulary naming contract -------------------------------------------
//
// These sit in the owning module because they assert what only the owner can:
// that the names this module now owns satisfy the contract, and that the frozen
// tokens are the exact bytes the bindings already published. Every per-binding
// assertion about these strings derives its expectation from here.

#[test]
fn scan_progress_phase_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<ScanProgressPhase>();
}

#[test]
fn every_scan_progress_phase_variant_is_listed_for_iteration() {
    // Nothing at runtime can observe whether `VARIANTS` is complete, so adding a
    // phase must land a contributor on a line that says so. This count is also
    // the arity every binding's exhaustive projection test iterates.
    assert_eq!(ScanProgressPhase::VARIANTS.len(), 4);
}

#[test]
fn scan_progress_phase_tokens_are_the_frozen_published_spelling() {
    // This enum never had a token method, so these are not a respelling of one -
    // they are the exact strings the Python and Node surfaces (since retired)
    // published from two separate hand-written tables, adopted here so those
    // tables could be deleted without moving a byte on either surface. A change
    // to any arm below is a breaking change to every binding consumer.
    assert_eq!(ScanProgressPhase::Setup.as_str(), "setup");
    assert_eq!(ScanProgressPhase::Parse.as_str(), "parse");
    assert_eq!(ScanProgressPhase::Analyze.as_str(), "analyze");
    assert_eq!(ScanProgressPhase::Finalize.as_str(), "finalize");
}

#[test]
fn every_scan_progress_phase_label_stays_distinct_from_its_token() {
    // The per-variant shape of `every_infrastructure_stage_renders_its_display
    // _label` in the TUI, exhaustive over `VARIANTS` rather than over a literal
    // table, so a phase added later is covered from the day it lands.
    //
    // Every variant's two forms differ here, and they have to: the token names
    // the phase as a noun for a machine, the label describes work in flight for
    // a person. A label that had collapsed back onto its token would mean a
    // progress line reading `parse crash.log`, which is the identifier-in-prose
    // leak this contract exists to prevent.
    for phase in ScanProgressPhase::VARIANTS.iter().copied() {
        let token = Vocabulary::as_str(phase);
        let label = phase.label();
        assert_ne!(
            label, token,
            "the Display Label for {phase:?} is still its Vocabulary Token"
        );
        assert!(
            !label.contains('_'),
            "Display Label `{label}` looks like a Vocabulary Token"
        );
    }
}

#[test]
fn the_scan_progress_phase_labels_are_the_participle_form() {
    // The wording decision this module is the arbiter of, pinned exactly because
    // it is a settled decision rather than free prose. This is the widest of the
    // four divergences the adoption closes: the TUI renders these four as
    // participles and the Qt GUI renders `setup`, `parse`, `analysis`,
    // `finalization`. The participle wins because it is the only form that reads
    // grammatically in the progress sentence both frontends build around it.
    assert_eq!(ScanProgressPhase::Setup.label(), "preparing");
    assert_eq!(ScanProgressPhase::Parse.label(), "parsing");
    assert_eq!(ScanProgressPhase::Analyze.label(), "analyzing");
    assert_eq!(ScanProgressPhase::Finalize.label(), "finalizing");
}
