use super::*;

fn default_options<'a>() -> ParseOptions<'a> {
    ParseOptions {
        simplify_logs: false,
        remove_list: &[],
        registry_game_id: "Fallout4",
        version_registry: VersionRegistry::embedded(),
        fallback_game_version: "1.10.163",
        fallback_game_version_vr: "1.2.72",
        fallback_crashgen_version: "1.38.1",
    }
}

#[test]
fn parses_anchor_first_sections_settings_modules_and_combined_crash_evidence() {
    let raw = [
        "Fallout 4 v1.11.191",
        "Addictol v1.0.0 Feb 16 2026 08:02:06",
        "[Patches]",
        "bThreads: true",
        "[Compatibility]",
        "Achievements: false",
        "\tSYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "  PROBABLE CALL STACK:",
        "stack frame 0",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "A: single-letter label stays in modules",
        "F4SE PLUGINS:",
        "Addictol.dll v1.0.0",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");

    let doc = parse(&raw, default_options());

    assert_eq!(
        doc.crashgen_settings.value_for("Patches", "bThreads"),
        Some("true")
    );
    assert_eq!(
        doc.crashgen_settings
            .value_for("Compatibility", "Achievements"),
        Some("false")
    );
    assert_eq!(
        doc.combined_crash_lines,
        vec![
            "stack frame 0".to_string(),
            "RAX 0x0".to_string(),
            "stack dump line".to_string(),
        ]
    );
    assert_eq!(
        doc.combined_crash_text,
        "stack frame 0\nRAX 0x0\nstack dump line"
    );
    assert!(doc.loaded_modules.contains("kernel32.dll"));
    assert!(doc.loaded_modules.contains("addictol.dll"));
    assert!(
        doc.loaded_modules
            .contains("a: single-letter label stays in modules")
    );
    assert!(!doc.loaded_modules.contains("f4se plugins:"));
}

#[test]
fn handles_bracket_and_unknown_all_caps_xse_subheaders_and_absent_sections() {
    let bracket_raw = [
        "MODULES:",
        "kernel32.dll v10.0",
        "[F4SE PLUGINS]",
        "Buffout4.dll v1.28.6",
    ]
    .join("\n");
    let bracket_doc = parse(&bracket_raw, default_options());
    assert!(bracket_doc.loaded_modules.contains("kernel32.dll"));
    assert!(bracket_doc.loaded_modules.contains("buffout4.dll"));
    assert!(!bracket_doc.loaded_modules.contains("[f4se plugins]"));
    assert!(bracket_doc.combined_crash_lines.is_empty());

    let custom_raw = [
        "[Patches]",
        "bThreads: true",
        "SYSTEM SPECS:",
        "CPU: Test",
        "MODULES:",
        "user32.dll v10.0",
        "NEWMOD PLUGINS:",
        "CustomPlugin.dll v2.0",
    ]
    .join("\n");
    let custom_doc = parse(&custom_raw, default_options());
    assert_eq!(
        custom_doc
            .crashgen_settings
            .value_for("Patches", "bThreads"),
        Some("true")
    );
    assert!(custom_doc.loaded_modules.contains("user32.dll"));
    assert!(custom_doc.loaded_modules.contains("customplugin.dll"));
    assert!(!custom_doc.loaded_modules.contains("newmod plugins:"));
}

#[test]
fn simplify_logs_filters_lines_zero_pads_plugin_brackets_and_protects_raw_stack_trace() {
    let raw = [
        "Fallout 4 v1.10.163",
        "Buffout 4 v1.37.0",
        "PROBABLE CALL STACK:",
        "    [0] Fallout4.exe+0733512",
        "    [ 1] (void*) noise",
        "PLUGINS:",
        "    [ 1] FirstMod.esp",
        "    [FE:  2] LightMod.esl",
    ]
    .join("\n");

    let remove_list = vec!["Fallout4.exe+".to_string(), "(void*)".to_string()];
    let doc = parse(
        &raw,
        ParseOptions {
            simplify_logs: true,
            remove_list: &remove_list,
            ..default_options()
        },
    );

    assert!(
        doc.has_stack_trace,
        "stack trace must be evaluated on raw unfiltered lines when Simplify Logs removes lines"
    );
    assert!(
        doc.combined_crash_lines.is_empty(),
        "filtered lines should still be removed from processed crash evidence"
    );
    assert!(
        doc.processed_lines
            .iter()
            .all(|line| !line.contains("Fallout4.exe+") && !line.contains("(void*)"))
    );
    assert!(
        doc.processed_lines
            .contains(&"    [01] FirstMod.esp".to_string())
    );
    assert!(
        doc.processed_lines
            .contains(&"    [FE:002] LightMod.esl".to_string())
    );
}

#[test]
fn stack_trace_detection_accepts_callstack_or_stack_dump_and_rejects_registers_or_blanks() {
    assert!(
        parse(
            "PROBABLE CALL STACK:\n    [0] Fallout4.exe+0733512\nMODULES:\n",
            default_options()
        )
        .has_stack_trace
    );
    assert!(
        parse(
            "REGISTERS:\n    RAX 0x0\nSTACK:\n    [RSP+0] 0x0\n",
            default_options()
        )
        .has_stack_trace
    );
    assert!(
        !parse(
            "PROBABLE CALL STACK:\n   \n\nMODULES:\n    Fallout4.exe\nREGISTERS:\n    RAX 0x0\n",
            default_options()
        )
        .has_stack_trace
    );
    assert!(
        !parse(
            "Fallout 4 v1.10.163\nBuffout 4 v1.31.1 Feb 28 2023 00:32:02\n",
            default_options()
        )
        .has_stack_trace
    );
}

#[test]
fn header_normalizes_leading_quotes_bom_and_pipe_across_initial_and_post_50_fallback() {
    let initial_raw = [
        "\u{FEFF}`Fallout 4 v1.11.191",
        "\"Addictol v1.0.0 Feb 16 2026 08:02:06",
        "\u{201C}Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\"| at 0x0 Fallout4.exe+0000000",
    ]
    .join("\n");

    let initial_doc = parse(&initial_raw, default_options());
    assert_eq!(initial_doc.header.game_version, "Fallout 4 v1.11.191");
    assert_eq!(
        initial_doc.header.parsed_game_version,
        Some(RegistryGameVersion::new(1, 11, 191, 0))
    );
    assert_eq!(
        initial_doc.header.crashgen_version,
        "Addictol v1.0.0 Feb 16 2026 08:02:06"
    );
    assert_eq!(initial_doc.header.parsed_crashgen_version, Some((1, 0, 0)));
    assert_eq!(
        initial_doc.header.main_error,
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\"\n at 0x0 Fallout4.exe+0000000"
    );

    // Put Unhandled exception past line 50 with leading quote noise and `|`.
    let mut late_lines = vec![
        "Fallout 4 VR v1.2.72".to_string(),
        "Buffout 4 v1.38.1".to_string(),
    ];
    for idx in 0..55 {
        late_lines.push(format!("Padding line {idx}"));
    }
    late_lines
        .push("  'Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\"| late frame".to_string());
    let late_doc = parse(&late_lines.join("\n"), default_options());

    assert_eq!(late_doc.header.game_version, "Fallout 4 VR v1.2.72");
    assert_eq!(
        late_doc.header.parsed_game_version,
        Some(RegistryGameVersion::new(1, 2, 72, 0))
    );
    assert_eq!(
        late_doc.header.main_error,
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\"\n late frame"
    );
}

#[test]
fn derives_fake_bot_compatible_mode_and_config_layout_from_header_and_modules() {
    let real_buffout_ae = [
        "Fallout 4 v1.11.191",
        "Buffout 4 v1.28.6",
        "MODULES:",
        "F4SE PLUGINS:",
        "Buffout4AE.dll v1.28.6",
    ]
    .join("\n");
    let ae_doc = parse(&real_buffout_ae, default_options());
    assert!(!ae_doc.fake_bot_compatible_mode);
    assert_eq!(ae_doc.config_layout, ConfigLayout::Og);

    let missing_buffout_dll = [
        "Fallout 4 v1.11.191",
        "Buffout 4 v1.28.6",
        "MODULES:",
        "F4SE PLUGINS:",
        "addictol.dll v1.1.0",
    ]
    .join("\n");
    assert!(parse(&missing_buffout_dll, default_options()).fake_bot_compatible_mode);

    let low_buffout_version = [
        "Fallout 4 v1.11.191",
        "Buffout 4 v1.1.0",
        "MODULES:",
        "F4SE PLUGINS:",
        "buffout4.dll v1.1.0",
    ]
    .join("\n");
    assert!(parse(&low_buffout_version, default_options()).fake_bot_compatible_mode);

    let vr_doc = parse("Fallout 4 VR v1.2.72\n", default_options());
    assert_eq!(vr_doc.config_layout, ConfigLayout::Og);

    let invalid_game_doc = parse("not a valid version line\n", default_options());
    assert_eq!(invalid_game_doc.config_layout, ConfigLayout::Unknown);
    assert_eq!(invalid_game_doc.header.parsed_game_version, None);
    assert_eq!(invalid_game_doc.header.parsed_crashgen_version, None);
}

#[test]
fn plugins_distinguishes_absent_none_from_present_empty_and_deduplicates_mixed_case() {
    let absent_doc = parse("PROBABLE CALL STACK:\n    [0] frame\n", default_options());
    assert!(absent_doc.plugins.is_none());
    assert_eq!(absent_doc.plugin_limit, PluginLimitStatus::NotPresent);

    let empty_section_doc = parse("PLUGINS:\n", default_options());
    assert!(empty_section_doc.plugins.is_none());

    let non_matching_lines_doc = parse("PLUGINS:\n    not a plugin line\n", default_options());
    assert_eq!(non_matching_lines_doc.plugins, Some(IndexMap::new()));

    let populated_raw = [
        "PLUGINS:",
        "    [00] Fallout4.esm",
        "    [01] MyMod.esp",
        "    [02] mymod.esp",
        "    [FE:001] LightMod.esl",
        "    [fe:002] lightmod.esl",
    ]
    .join("\n");
    let populated_doc = parse(&populated_raw, default_options());
    let plugins = populated_doc
        .plugins
        .expect("populated PLUGINS section should return Some");
    let entries: Vec<(&str, &str)> = plugins
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        entries,
        vec![
            ("Fallout4.esm", "00"),
            ("MyMod.esp", "01"),
            ("LightMod.esl", "FE001"),
        ]
    );
}

#[test]
fn plugin_limit_classification_is_game_and_version_aware() {
    let log_with_ff = |game_line: &str, crashgen_line: &str| {
        format!(
            "{game_line}\n{crashgen_line}\nPLUGINS:\n    [00] Fallout4.esm\n    [FF] Limit.esp\n"
        )
    };

    // No [FF] -> NotPresent
    let no_ff = parse(
        "Fallout 4 v1.10.163\nBuffout 4 v1.36.0\nPLUGINS:\n    [00] Fallout4.esm\n",
        default_options(),
    );
    assert_eq!(no_ff.plugin_limit, PluginLimitStatus::NotPresent);

    // OG -> Triggered
    assert_eq!(
        parse(
            &log_with_ff("Fallout 4 v1.10.163", "Buffout 4 v1.36.0"),
            default_options()
        )
        .plugin_limit,
        PluginLimitStatus::Triggered
    );

    // AE -> Triggered
    assert_eq!(
        parse(
            &log_with_ff("Fallout 4 v1.11.191", "Buffout 4 v1.36.0"),
            default_options()
        )
        .plugin_limit,
        PluginLimitStatus::Triggered
    );

    // VR under both Fallout4 and Fallout4VR -> Triggered
    for game_id in ["Fallout4", "Fallout4VR"] {
        assert_eq!(
            parse(
                &log_with_ff("Fallout 4 VR v1.2.72", "Buffout 4 v1.36.0"),
                ParseOptions {
                    registry_game_id: game_id,
                    ..default_options()
                }
            )
            .plugin_limit,
            PluginLimitStatus::Triggered,
            "VR [FF] should trigger under registry_game_id={game_id}"
        );
    }

    // Fallback VR string when header version is absent/unmatched -> Triggered
    assert_eq!(
        parse(
            "PLUGINS:\n    [FF] Limit.esp\n",
            ParseOptions {
                registry_game_id: "Fallout4VR",
                fallback_game_version: "custom-vr-tag",
                fallback_game_version_vr: "custom-vr-tag",
                fallback_crashgen_version: "1.36.0",
                ..default_options()
            }
        )
        .plugin_limit,
        PluginLimitStatus::Triggered
    );

    // Empty fallback VR string must NOT falsely match blank game version as VR
    assert_eq!(
        parse(
            "PLUGINS:\n    [FF] Limit.esp\n",
            ParseOptions {
                registry_game_id: "Fallout4",
                fallback_game_version: "",
                fallback_game_version_vr: "",
                fallback_crashgen_version: "",
                ..default_options()
            }
        )
        .plugin_limit,
        PluginLimitStatus::NotApplicable
    );

    // NG pre-1.37 -> DisabledForPre137Ng
    assert_eq!(
        parse(
            &log_with_ff("Fallout 4 v1.10.984", "Buffout 4 v1.36.0"),
            default_options()
        )
        .plugin_limit,
        PluginLimitStatus::DisabledForPre137Ng
    );

    // NG >= 1.37.0 -> NotApplicable (preserves non-triggering report parity)
    assert_eq!(
        parse(
            &log_with_ff("Fallout 4 v1.10.984", "Buffout 4 v1.37.0"),
            default_options()
        )
        .plugin_limit,
        PluginLimitStatus::NotApplicable
    );

    // Non-Fallout 4 games -> NotApplicable
    for non_fo4 in ["Skyrim", "Starfield"] {
        assert_eq!(
            parse(
                &log_with_ff("Skyrim Special Edition v1.6.1170", "Crash Logger v1.14.1"),
                ParseOptions {
                    registry_game_id: non_fo4,
                    fallback_game_version: "1.6.1170",
                    fallback_game_version_vr: "",
                    fallback_crashgen_version: "1.14.1",
                    ..default_options()
                }
            )
            .plugin_limit,
            PluginLimitStatus::NotApplicable,
            "non-FO4 game {non_fo4} should not trigger FO4 plugin limit"
        );
    }
}

#[test]
fn detects_gpu_vendor_ascii_case_insensitively_from_gpu_1_only() {
    for (line, expected_vendor, expected_str) in [
        ("GPU #1: AMD Radeon RX 7900 XTX", GpuVendor::Amd, "amd"),
        ("GPU #1: amd radeon rx 6800", GpuVendor::Amd, "amd"),
        (
            "GPU #1: NVIDIA GeForce RTX 4090",
            GpuVendor::Nvidia,
            "nvidia",
        ),
        (
            "GPU #1: Nvidia GeForce RTX 3080",
            GpuVendor::Nvidia,
            "nvidia",
        ),
        ("GPU #1: Intel UHD Graphics 630", GpuVendor::Intel, "intel"),
        ("GPU #1: INTEL Arc A770", GpuVendor::Intel, "intel"),
    ] {
        let raw = format!("SYSTEM SPECS:\n    {line}\n");
        let doc = parse(&raw, default_options());
        assert_eq!(doc.gpu_vendor, Some(expected_vendor), "line: {line}");
        assert_eq!(doc.gpu_vendor.map(GpuVendor::as_str), Some(expected_str));
    }

    let gpu_2_only = parse(
        "SYSTEM SPECS:\n    GPU #2: NVIDIA GeForce RTX 4090\n",
        default_options(),
    );
    assert_eq!(gpu_2_only.gpu_vendor, None);

    let unknown_gpu = parse(
        "SYSTEM SPECS:\n    GPU #1: Microsoft Basic Render Driver\n",
        default_options(),
    );
    assert_eq!(unknown_gpu.gpu_vendor, None);
}

#[test]
fn projects_parsed_crash_log_to_collection_input() {
    let raw = [
        "Fallout 4 v1.10.163",
        "Buffout 4 v1.28.6",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0001",
        "[Patches]",
        "MemoryManager: true",
        "SYSTEM SPECS:",
        "    GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "    [0] Fallout4.exe+0733512",
        "MODULES:",
        "    Buffout4.dll v1.28.6",
        "PLUGINS:",
        "    [00] Fallout4.esm",
    ]
    .join("\n");

    let doc = parse(&raw, default_options());
    let input = doc.as_collection_input();

    assert_eq!(
        input
            .crashgen_settings
            .value_for("Patches", "MemoryManager"),
        Some("true")
    );
    assert!(input.xse_modules.contains("buffout4.dll"));
    assert_eq!(input.crashgen_version, Some((1, 28, 6)));
    assert_eq!(input.config_layout, ConfigLayout::Og);
    assert!(!input.fake_bot_compatible_mode);
    assert_eq!(
        input.main_error,
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0001"
    );
    assert_eq!(input.combined_crash_lines, &doc.combined_crash_lines);
    assert_eq!(input.combined_crash_text, doc.combined_crash_text.as_str());
    assert_eq!(input.gpu_vendor, Some("nvidia"));
    assert_eq!(
        input
            .plugins
            .and_then(|plugins| plugins.get("Fallout4.esm"))
            .map(String::as_str),
        Some("00")
    );
}

#[test]
fn header_preserves_four_part_game_version_build_component() {
    let doc = parse(
        "Fallout 4 v1.11.221.4\nBuffout 4 v1.38.1\n",
        default_options(),
    );

    assert_eq!(
        doc.header.parsed_game_version,
        Some(RegistryGameVersion::new(1, 11, 221, 4))
    );
}

#[test]
fn plugin_limit_classification_uses_supplied_version_registry() {
    let yaml_text = concat!(
        "Version_Registry:\n",
        "  schema_version: \"1.0\"\n",
        "  versions:\n",
        "    - id: \"FO4_FUTURE_AE\"\n",
        "      game: \"Fallout4\"\n",
        "      is_vr: false\n",
        "      version: \"1.12.500.0\"\n",
        "      display_name: \"Fallout 4 Future AE\"\n",
        "      short_name: \"AE\"\n",
        "      docs_name: \"Fallout4\"\n",
        "      steam_id: 377160\n",
        "      compatible_range:\n",
        "        min: \"1.12.500.0\"\n",
        "        max: \"1.12.599.9\"\n",
        "      priority: 300\n",
        "    - id: \"FO4_FUTURE_NG\"\n",
        "      game: \"Fallout4\"\n",
        "      is_vr: false\n",
        "      version: \"1.12.600.0\"\n",
        "      display_name: \"Fallout 4 Future NG\"\n",
        "      short_name: \"NG\"\n",
        "      docs_name: \"Fallout4\"\n",
        "      steam_id: 377160\n",
        "      compatible_range:\n",
        "        min: \"1.12.600.0\"\n",
        "        max: \"1.12.699.9\"\n",
        "      priority: 200\n",
    );
    let parsed_yaml = classic_shared_core::yaml::YamlOperations::new()
        .parse_yaml(yaml_text)
        .expect("custom Version_Registry YAML should parse");
    let custom_registry = VersionRegistry::from_parsed_yaml(&parsed_yaml)
        .expect("custom Version_Registry should validate")
        .expect("custom Version_Registry should be present");

    let custom_options = ParseOptions {
        version_registry: &custom_registry,
        ..default_options()
    };

    let future_ae_log = "Fallout 4 v1.12.500.3\nBuffout 4 v1.38.1\nPLUGINS:\n    [00] Fallout4.esm\n    [FF] Limit.esp\n";
    let ae_doc = parse(future_ae_log, custom_options);
    assert_eq!(
        ae_doc.header.parsed_game_version,
        Some(RegistryGameVersion::new(1, 12, 500, 3))
    );
    assert_eq!(ae_doc.plugin_limit, PluginLimitStatus::Triggered);

    // Same log under embedded defaults does not recognize 1.12.500.3
    assert_eq!(
        parse(future_ae_log, default_options()).plugin_limit,
        PluginLimitStatus::NotApplicable
    );

    // Custom NG range preserves pre-1.37 vs >= 1.37 semantics
    let future_ng_pre_137 =
        "Fallout 4 v1.12.600.0\nBuffout 4 v1.36.0\nPLUGINS:\n    [FF] Limit.esp\n";
    assert_eq!(
        parse(future_ng_pre_137, custom_options).plugin_limit,
        PluginLimitStatus::DisabledForPre137Ng
    );

    let future_ng_137 = "Fallout 4 v1.12.600.0\nBuffout 4 v1.37.0\nPLUGINS:\n    [FF] Limit.esp\n";
    assert_eq!(
        parse(future_ng_137, custom_options).plugin_limit,
        PluginLimitStatus::NotApplicable
    );
}
