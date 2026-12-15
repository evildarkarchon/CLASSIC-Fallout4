use super::*;
use crate::crashgen_registry::CrashgenRegistry;
use crate::scan_run::intake::build_crashgen_registry;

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
        "Fallout 4 v1.11.191",
        None,
    );

    assert_eq!(status, crate::version::CrashgenVersionStatus::Outdated);
}

#[test]
fn check_crashgen_version_for_detected_game_rejects_buffout_below_og_floor() {
    let executor = test_executor(test_analysis_config("Fallout4", "auto"));

    let (_parsed, status) = executor.check_crashgen_version_for_detected_game_with_name(
        "Buffout 4 v1.3.1",
        "Fallout 4 v1.10.163",
        None,
    );

    assert_eq!(status, crate::version::CrashgenVersionStatus::Outdated);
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
fn fake_bot_mode_treats_buffout4ae_dll_as_real_buffout() {
    let mut xse_modules = HashSet::new();
    xse_modules.insert("buffout4ae.dll".to_string());

    assert!(
        !ScanRunExecutor::is_fake_bot_compatible_mode("Buffout 4 v1.28.6", &xse_modules),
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
fn derive_config_layout_returns_og_for_valid_non_vr_version() {
    let executor = test_executor(test_analysis_config("Fallout4", "auto"));

    let layout = executor.derive_scanlog_config_layout("Fallout 4 v1.10.163");
    assert_eq!(layout, classic_config_core::ConfigLayout::Og);
}

#[test]
fn derive_config_layout_returns_og_for_valid_vr_version() {
    let executor = test_executor(test_analysis_config("Fallout4", "VR"));

    let layout = executor.derive_scanlog_config_layout("Fallout 4 VR v1.2.72");
    assert_eq!(layout, classic_config_core::ConfigLayout::Og);
}

#[test]
fn derive_config_layout_returns_unknown_for_invalid_header_version() {
    let executor = test_executor(test_analysis_config("Fallout4", "auto"));

    let layout = executor.derive_scanlog_config_layout("not a valid version line");
    assert_eq!(layout, classic_config_core::ConfigLayout::Unknown);
}

/// Parses raw log text into the named segment map the executor works from.
fn segments_of(text: &str) -> HashMap<String, Vec<Arc<str>>> {
    let lines: Vec<Arc<str>> = text.lines().map(Arc::from).collect();
    LogParser::new(None)
        .expect("parser should build")
        .parse_all_sections_arc(&lines)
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
