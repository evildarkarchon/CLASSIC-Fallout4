use super::parse_crashgen_registry;
use crate::{
    AutoscanReportPlacement, ConfigLayout, ExpectedValue, Predicate, PreflightActionKind,
    RuleSeverity, TargetValueType,
};
use classic_shared_core::yaml::{merge_yaml_documents, parse_yaml_content};
use std::collections::HashSet;
use yaml_rust2::Yaml;

fn parse_yaml_document(yaml_content: &str) -> Yaml {
    let docs = parse_yaml_content("memory://crashgen_registry", yaml_content).unwrap();
    merge_yaml_documents("memory://crashgen_registry", &docs).unwrap()
}

#[test]
fn test_parse_crashgen_registry_parses_valid_entry() {
    let game_data = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    display_section: "[Compatibility]"
    ignore_keys:
      - "Achievements"
      - "MemoryManager"
    checks:
      - "achievements"
      - "memory_management"
"#,
    );

    let registry = parse_crashgen_registry(&game_data).expect("valid registry should parse");
    let entry = registry.get("crash-og").expect("missing crash-og entry");

    assert_eq!(entry.display_section, "[Compatibility]");
    assert_eq!(
        entry.ignore_keys,
        vec!["Achievements".to_string(), "MemoryManager".to_string()]
    );
    assert_eq!(
        entry.checks,
        vec!["achievements".to_string(), "memory_management".to_string()]
    );
    assert_eq!(entry.settings_rules_version, None);
    assert!(entry.settings_rules.is_none());
}

#[test]
fn test_parse_crashgen_registry_rejects_non_string_keys_and_non_mapping_entries() {
    let non_string_key = parse_yaml_document(
        r#"
Crashgen_Registry:
  valid:
    display_section: "[Valid]"
  123:
    display_section: "[InvalidKey]"
"#,
    );
    let key_error = parse_crashgen_registry(&non_string_key)
        .expect_err("non-string Crashgen_Registry key must fail strictly");
    assert!(key_error.contains("Crashgen_Registry"));

    let non_mapping_entry = parse_yaml_document(
        r#"
Crashgen_Registry:
  malformed_entry: "not-a-mapping"
"#,
    );
    let entry_error = parse_crashgen_registry(&non_mapping_entry)
        .expect_err("non-mapping Crashgen_Registry entry must fail strictly");
    assert!(entry_error.contains("Crashgen_Registry.malformed_entry"));
}

#[test]
fn test_parse_crashgen_registry_rejects_non_array_list_fields() {
    let game_data = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    display_section: "[Compatibility]"
    ignore_keys: "not-an-array"
"#,
    );

    let error = parse_crashgen_registry(&game_data)
        .expect_err("non-sequence ignore_keys must fail strictly");
    assert!(error.contains("Crashgen_Registry.crash-og.ignore_keys"));
}

#[test]
fn test_parse_crashgen_registry_rejects_mixed_array_item_types() {
    let game_data = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    ignore_keys:
      - "AchievementWarnings"
      - 42
"#,
    );

    let error = parse_crashgen_registry(&game_data)
        .expect_err("non-string ignore_keys item must fail strictly");
    assert!(error.contains("Crashgen_Registry.crash-og.ignore_keys"));
}

#[test]
fn test_parse_crashgen_registry_parses_settings_rules() {
    let game_data = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules_version: 2
    settings_rules:
      preflight:
        - id: addictol_skip
          when:
            plugin_any: ["addictol.dll"]
          action:
            kind: notice_and_skip_remaining
            bucket: error_information
            severity: info
            message: "skip"
      checks:
        - id: achievements
          target:
            section: "Patches"
            key: "Achievements"
            type: "bool"
          when:
            plugin_any: ["achievements.dll"]
          expect:
            equals: false
          messages:
            fail: "bad"
            fix: "fix"
            pass: "ok"
          severity: warning
"#,
    );

    let registry = parse_crashgen_registry(&game_data).expect("valid settings_rules should parse");
    let entry = registry.get("crash-og").expect("missing crash-og entry");
    assert_eq!(entry.settings_rules_version, Some(2));
    let rules = entry
        .settings_rules
        .as_ref()
        .expect("expected parsed settings rules");
    assert_eq!(rules.version, 2);
    assert_eq!(rules.preflight.len(), 1);
    assert_eq!(rules.checks.len(), 1);
    assert_eq!(
        rules.preflight[0].action.bucket,
        AutoscanReportPlacement::ErrorInformation
    );
    assert_eq!(rules.checks[0].target.key, "Achievements");
}

#[test]
fn test_parse_crashgen_registry_prefers_placement_over_bucket() {
    let game_data = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: placement_wins
          action:
            kind: notice
            placement: settings
            bucket: error_information
            severity: info
            message: "placement wins"
"#,
    );

    let registry = parse_crashgen_registry(&game_data).expect("valid placement should parse");
    let rules = registry
        .get("crash-og")
        .and_then(|entry| entry.settings_rules.as_ref())
        .expect("expected parsed settings rules");

    assert_eq!(
        rules.preflight[0].action.bucket,
        AutoscanReportPlacement::Settings
    );
}

#[test]
fn test_parse_crashgen_registry_rejects_invalid_placement_even_when_bucket_is_valid() {
    let game_data = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: bucket_fallback
          action:
            kind: notice
            placement: definitely_not_a_placement
            bucket: error_information
            severity: info
            message: "bucket fallback"
"#,
    );

    let error = parse_crashgen_registry(&game_data)
        .expect_err("invalid placement must fail strictly rather than falling back to bucket");
    assert!(
        error.contains("Crashgen_Registry.crash-og.settings_rules.preflight[0].action.placement")
    );
}

#[test]
fn test_parse_crashgen_registry_rejects_invalid_placement_and_bucket() {
    let game_data = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: default_settings
          action:
            kind: notice
            placement: not_valid
            bucket: also_not_valid
            severity: info
            message: "default settings"
"#,
    );

    let error = parse_crashgen_registry(&game_data)
        .expect_err("invalid placement and bucket must fail strictly");
    assert!(
        error.contains("Crashgen_Registry.crash-og.settings_rules.preflight[0].action.placement")
    );
}

#[test]
fn test_parse_crashgen_registry_settings_rules_default_version_when_missing() {
    let game_data = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: addictol_skip
          when:
            plugin_any: ["addictol.dll"]
          action:
            kind: notice_and_skip_remaining
            severity: info
            message: "skip"
"#,
    );

    let registry = parse_crashgen_registry(&game_data).expect("default version should parse");
    let entry = registry.get("crash-og").expect("missing crash-og entry");
    assert_eq!(entry.settings_rules_version, None);
    let rules = entry
        .settings_rules
        .as_ref()
        .expect("expected parsed settings rules");
    assert_eq!(rules.version, 1);
    assert_eq!(rules.preflight.len(), 1);
    assert_eq!(
        rules.preflight[0].action.bucket,
        AutoscanReportPlacement::Settings
    );
    assert!(rules.checks.is_empty());
}

#[test]
fn shipped_fallout4_yaml_carries_required_crashgen_expectations() {
    let yaml_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("CLASSIC Data")
        .join("databases")
        .join("CLASSIC Fallout4.yaml");
    let yaml_content = std::fs::read_to_string(&yaml_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", yaml_path.display()));
    let game_data = parse_yaml_document(&yaml_content);

    let registry =
        parse_crashgen_registry(&game_data).expect("shipped Fallout 4 YAML should parse");

    let buffout = registry
        .get("Buffout 4")
        .expect("Buffout 4 registry entry must exist");
    assert!(
        !buffout.checks.is_empty(),
        "deprecated checks metadata should still be accepted from shipped YAML"
    );
    let buffout_rules = buffout
        .settings_rules
        .as_ref()
        .expect("Buffout 4 must carry Crashgen Expectations");
    let rule_ids: HashSet<&str> = buffout_rules
        .checks
        .iter()
        .map(|rule| rule.id.as_str())
        .collect();
    for required_id in [
        "achievements_conflict",
        "achievements_default",
        "memory_manager_xcell",
        "memory_manager_default",
        "havok_xcell",
        "bstexture_xcell",
        "scaleform_xcell",
        "smallblock_xcell",
        "archive_limit",
        "looksmenu_f4ee",
    ] {
        assert!(
            rule_ids.contains(required_id),
            "Buffout 4 settings_rules missing {required_id}"
        );
    }

    let addictol = registry
        .get("Addictol")
        .expect("Addictol registry entry must exist");
    let addictol_rules = addictol
        .settings_rules
        .as_ref()
        .expect("Addictol must carry a Crashgen Expectations block");
    assert!(
        !addictol_rules.preflight.is_empty(),
        "Addictol compatibility guidance should live in preflight expectations"
    );
    assert!(addictol_rules.checks.is_empty());

    let default = registry
        .get("default")
        .expect("default registry entry must exist");
    let default_rules = default
        .settings_rules
        .as_ref()
        .expect("default must carry an explicit empty Crashgen Expectations block");
    assert!(default_rules.preflight.is_empty());
    assert!(default_rules.checks.is_empty());
}

#[test]
fn shipped_fallout4_yaml_evaluates_buffout_achievements_and_memory_manager_defaults() {
    use crate::{
        ConfigLayout, CrashgenSettingsSnapshot, EvaluationContext, OutcomeKind, evaluate_rules,
    };

    let yaml_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("CLASSIC Data")
        .join("databases")
        .join("CLASSIC Fallout4.yaml");
    let yaml_content = std::fs::read_to_string(&yaml_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", yaml_path.display()));
    let game_data = parse_yaml_document(&yaml_content);
    let registry =
        parse_crashgen_registry(&game_data).expect("shipped Fallout 4 YAML should parse");
    let buffout_rules = registry
        .get("Buffout 4")
        .and_then(|entry| entry.settings_rules.as_ref())
        .expect("Buffout 4 settings_rules must exist");

    // Without Achievements mods or X-Cell/Baka ScrapHeap: both defaults emit pass outcomes.
    let mut settings = CrashgenSettingsSnapshot::new();
    settings.insert("Patches", "Achievements", "true");
    settings.insert("Patches", "MemoryManager", "true");
    let result = evaluate_rules(
        buffout_rules,
        &EvaluationContext {
            crashgen_name: "Buffout 4".to_string(),
            display_section: "[Compatibility]".to_string(),
            installed_plugins: HashSet::new(),
            settings,
            config_layout: ConfigLayout::Og,
            crashgen_version: Some((1, 28, 6)),
        },
    );
    let achievements = result
        .outcomes
        .iter()
        .find(|outcome| outcome.id == "achievements_default")
        .expect("achievements_default should emit without achievements mods");
    assert_eq!(achievements.kind, OutcomeKind::Success);
    assert_eq!(
        achievements.message,
        "Achievements parameter is correctly configured in your Buffout 4 settings!"
    );

    let memory = result
        .outcomes
        .iter()
        .find(|outcome| outcome.id == "memory_manager_default")
        .expect("memory_manager_default should emit without X-Cell");
    assert_eq!(memory.kind, OutcomeKind::Success);
    assert_eq!(
        memory.message,
        "Memory Manager parameter is correctly configured in your Buffout 4 settings!"
    );

    // Without Achievements mods, Achievements = false still passes; MemoryManager = false warns
    // even if obsolete bakascrapheap.dll is installed (alongside its preflight redundancy error).
    let mut disabled_settings = CrashgenSettingsSnapshot::new();
    disabled_settings.insert("Patches", "Achievements", "false");
    disabled_settings.insert("Patches", "MemoryManager", "false");
    let disabled_result = evaluate_rules(
        buffout_rules,
        &EvaluationContext {
            crashgen_name: "Buffout 4".to_string(),
            display_section: "[Compatibility]".to_string(),
            installed_plugins: HashSet::from(["bakascrapheap.dll".to_string()]),
            settings: disabled_settings,
            config_layout: ConfigLayout::Og,
            crashgen_version: Some((1, 28, 6)),
        },
    );
    assert!(
        disabled_result
            .outcomes
            .iter()
            .any(|outcome| outcome.id == "bakascrapheap_redundant_buffout"
                && outcome.kind == OutcomeKind::Issue),
        "bakascrapheap_redundant_buffout should flag obsolete Baka ScrapHeap"
    );
    let achievements_false = disabled_result
        .outcomes
        .iter()
        .find(|outcome| outcome.id == "achievements_default")
        .expect("achievements_default should emit when Achievements is false");
    assert_eq!(achievements_false.kind, OutcomeKind::Success);

    let memory_false = disabled_result
        .outcomes
        .iter()
        .find(|outcome| outcome.id == "memory_manager_default")
        .expect("memory_manager_default should emit when MemoryManager is false without X-Cell");
    assert_eq!(memory_false.kind, OutcomeKind::Issue);
}

#[test]
fn test_parse_crashgen_registry_placement_and_bucket_alias_precedence_is_strict() {
    // Absent placement falls back to valid bucket.
    let bucket_only = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: bucket_only
          action:
            bucket: error_information
            message: "bucket only"
"#,
    );
    let registry = parse_crashgen_registry(&bucket_only).expect("valid bucket alias should parse");
    let rules = registry["crash-og"].settings_rules.as_ref().unwrap();
    assert_eq!(
        rules.preflight[0].action.bucket,
        AutoscanReportPlacement::ErrorInformation
    );

    // Absent placement and bucket defaults to Settings.
    let neither = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: default_placement
          action:
            message: "default"
"#,
    );
    let registry = parse_crashgen_registry(&neither).expect("absent aliases should default");
    let rules = registry["crash-og"].settings_rules.as_ref().unwrap();
    assert_eq!(
        rules.preflight[0].action.bucket,
        AutoscanReportPlacement::Settings
    );

    // Invalid bucket fails strictly even when placement is valid.
    let invalid_bucket_with_valid_placement = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: bad_bucket
          action:
            placement: settings
            bucket: not_valid
            message: "bad bucket"
"#,
    );
    let error = parse_crashgen_registry(&invalid_bucket_with_valid_placement)
        .expect_err("invalid bucket must fail even when placement is valid");
    assert!(error.contains("Crashgen_Registry.crash-og.settings_rules.preflight[0].action.bucket"));

    // Non-string placement fails strictly.
    let non_string_placement = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: numeric_placement
          action:
            placement: 42
            bucket: error_information
            message: "bad type"
"#,
    );
    let error = parse_crashgen_registry(&non_string_placement)
        .expect_err("non-string placement must fail strictly");
    assert!(
        error.contains("Crashgen_Registry.crash-og.settings_rules.preflight[0].action.placement")
    );
}

#[test]
fn test_parse_crashgen_registry_target_type_and_value_type_alias_precedence_is_strict() {
    let valid_cases = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: type_overrides_value_type
          target:
            section: Patches
            key: Count
            type: int
            value_type: string
          expect:
            equals: 42
          messages:
            fail: "bad"
        - id: value_type_fallback
          target:
            section: Compatibility
            key: Mode
            value_type: string
          expect:
            equals: "Enabled"
          messages:
            fail: "bad"
        - id: default_bool
          target:
            section: Patches
            key: Achievements
          expect:
            equals: true
          messages:
            fail: "bad"
"#,
    );
    let registry = parse_crashgen_registry(&valid_cases).expect("valid target types should parse");
    let checks = &registry["crash-og"].settings_rules.as_ref().unwrap().checks;
    assert_eq!(checks[0].target.value_type, TargetValueType::Int);
    assert_eq!(checks[1].target.value_type, TargetValueType::String);
    assert_eq!(checks[2].target.value_type, TargetValueType::Bool);

    // Invalid `type` fails strictly even when `value_type` is valid.
    let invalid_type = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: bad_type
          target:
            section: Compatibility
            key: Mode
            type: not_valid
            value_type: string
          expect:
            equals: "Enabled"
          messages:
            fail: "bad"
"#,
    );
    let error = parse_crashgen_registry(&invalid_type)
        .expect_err("invalid target.type must fail strictly even when value_type is valid");
    assert!(error.contains("Crashgen_Registry.crash-og.settings_rules.checks[0].target.type"));

    // Invalid `value_type` fails strictly even when `type` is valid.
    let invalid_value_type = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: bad_value_type
          target:
            section: Compatibility
            key: Mode
            type: string
            value_type: not_valid
          expect:
            equals: "Enabled"
          messages:
            fail: "bad"
"#,
    );
    let error = parse_crashgen_registry(&invalid_value_type)
        .expect_err("invalid target.value_type must fail strictly even when type is valid");
    assert!(
        error.contains("Crashgen_Registry.crash-og.settings_rules.checks[0].target.value_type")
    );
}

#[test]
fn test_parse_crashgen_registry_parses_all_predicate_forms_and_expected_values() {
    let game_data = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      version: 2
      preflight:
        - id: compound_predicate
          when:
            all:
              - plugin_any: ["Addictol.DLL", "Buffout4.dll"]
              - any:
                  - config_layout_is: og
                  - config_layout_is: vr
                  - config_layout_is: unknown
              - not:
                  crashgen_version_lt: "1.28.6"
          action:
            kind: issue
            placement: error_information
            severity: error
            message: "conflict"
            fix: "resolve"
      checks:
        - id: bool_check
          target: { section: Patches, key: Achievements, type: bool }
          expect: { equals: false }
          messages: { fail: "bad", fix: "fix", pass: "ok" }
          severity: info
        - id: int_check
          target: { section: Limits, key: MaxStdIO, type: int }
          expect: { equals: 2048 }
          messages: { fail: "bad" }
        - id: string_check
          target: { section: Mode, key: Name, type: string }
          expect: { equals: "Default" }
          messages: { fail: "bad" }
        - id: any_check
          target: { section: Patches, key: MemoryManager, type: bool }
          expect: { any: true }
          messages: { fail: "bad", pass: "ok" }
"#,
    );

    let registry = parse_crashgen_registry(&game_data).expect("all predicate/expect forms valid");
    let rules = registry["crash-og"].settings_rules.as_ref().unwrap();
    assert_eq!(rules.version, 2);
    assert_eq!(rules.preflight.len(), 1);
    assert_eq!(rules.preflight[0].action.kind, PreflightActionKind::Issue);
    assert_eq!(rules.preflight[0].action.severity, RuleSeverity::Error);
    assert_eq!(rules.preflight[0].action.fix.as_deref(), Some("resolve"));
    assert_eq!(
        rules.preflight[0].when,
        Predicate::All(vec![
            Predicate::PluginAny(vec!["addictol.dll".to_string(), "buffout4.dll".to_string()]),
            Predicate::Any(vec![
                Predicate::ConfigLayoutIs(ConfigLayout::Og),
                Predicate::ConfigLayoutIs(ConfigLayout::Vr),
                Predicate::ConfigLayoutIs(ConfigLayout::Unknown),
            ]),
            Predicate::Not(Box::new(Predicate::CrashgenVersionLt((1, 28, 6)))),
        ])
    );

    assert_eq!(rules.checks.len(), 4);
    assert_eq!(rules.checks[0].expect, ExpectedValue::Bool(false));
    assert_eq!(rules.checks[0].severity, RuleSeverity::Info);
    assert_eq!(rules.checks[0].messages.fix.as_deref(), Some("fix"));
    assert_eq!(rules.checks[0].messages.pass.as_deref(), Some("ok"));
    assert_eq!(rules.checks[1].expect, ExpectedValue::Int(2048));
    assert_eq!(rules.checks[1].severity, RuleSeverity::Warning);
    assert_eq!(
        rules.checks[2].expect,
        ExpectedValue::String("Default".to_string())
    );
    assert_eq!(rules.checks[3].expect, ExpectedValue::Any);
}

#[test]
fn test_parse_crashgen_registry_version_inheritance_and_validation() {
    // Explicit settings_rules.version overrides sibling settings_rules_version.
    let explicit_override = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules_version: 2
    settings_rules:
      version: "5"
      preflight: []
      checks: []
"#,
    );
    let registry =
        parse_crashgen_registry(&explicit_override).expect("string version should parse");
    assert_eq!(registry["crash-og"].settings_rules_version, Some(2));
    assert_eq!(
        registry["crash-og"]
            .settings_rules
            .as_ref()
            .unwrap()
            .version,
        5
    );

    // Sibling numeric string version is inherited when settings_rules.version is absent.
    let sibling_string = parse_yaml_document(
        r#"
Crashgen_Registry:
  crash-og:
    settings_rules_version: "4"
    settings_rules:
      preflight: []
      checks: []
"#,
    );
    let registry =
        parse_crashgen_registry(&sibling_string).expect("sibling version should inherit");
    assert_eq!(registry["crash-og"].settings_rules_version, Some(4));
    assert_eq!(
        registry["crash-og"]
            .settings_rules
            .as_ref()
            .unwrap()
            .version,
        4
    );

    // Negative or non-numeric versions fail strictly.
    for (label, yaml, expected_path) in [
        (
            "negative sibling version",
            "Crashgen_Registry:\n  crash-og:\n    settings_rules_version: -1\n",
            "Crashgen_Registry.crash-og.settings_rules_version",
        ),
        (
            "invalid nested version string",
            "Crashgen_Registry:\n  crash-og:\n    settings_rules:\n      version: \"abc\"\n",
            "Crashgen_Registry.crash-og.settings_rules.version",
        ),
        (
            "boolean nested version",
            "Crashgen_Registry:\n  crash-og:\n    settings_rules:\n      version: true\n",
            "Crashgen_Registry.crash-og.settings_rules.version",
        ),
    ] {
        let doc = parse_yaml_document(yaml);
        let error =
            parse_crashgen_registry(&doc).expect_err(&format!("{label} must fail strictly"));
        assert!(
            error.contains(expected_path),
            "{label}: expected path `{expected_path}` in `{error}`"
        );
    }
}

#[test]
fn test_parse_crashgen_registry_rejects_non_string_mapping_keys_and_malformed_fields() {
    let cases = [
        (
            "non-string key in entry mapping",
            r#"
Crashgen_Registry:
  crash-og:
    123: bad
"#,
            "Crashgen_Registry.crash-og",
        ),
        (
            "non-string key in settings_rules root",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      123: bad
"#,
            "Crashgen_Registry.crash-og.settings_rules",
        ),
        (
            "non-string key in preflight rule",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: p1
          42: bad
          action:
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0]",
        ),
        (
            "non-string key in action mapping",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: p1
          action:
            true: bad
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].action",
        ),
        (
            "non-string key in predicate mapping",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: p1
          when:
            99: bad
          action:
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].when",
        ),
        (
            "non-string key in check target",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: c1
          target:
            section: Patches
            key: Achievements
            10: bad
          expect: { equals: false }
          messages: { fail: "bad" }
"#,
            "Crashgen_Registry.crash-og.settings_rules.checks[0].target",
        ),
        (
            "non-string key in expect mapping",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: c1
          target: { section: Patches, key: Achievements }
          expect:
            equals: false
            10: bad
          messages: { fail: "bad" }
"#,
            "Crashgen_Registry.crash-og.settings_rules.checks[0].expect",
        ),
        (
            "non-string key in messages mapping",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: c1
          target: { section: Patches, key: Achievements }
          expect: { equals: false }
          messages:
            fail: "bad"
            10: bad
"#,
            "Crashgen_Registry.crash-og.settings_rules.checks[0].messages",
        ),
        (
            "non-mapping settings_rules",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules: ["not", "a", "mapping"]
"#,
            "Crashgen_Registry.crash-og.settings_rules",
        ),
        (
            "missing preflight action",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: missing_action
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].action",
        ),
        (
            "invalid preflight action kind",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: bad_kind
          action:
            kind: not_valid
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].action.kind",
        ),
        (
            "unrecognized predicate operator",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: bad_when
          when:
            unknown: true
          action:
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].when",
        ),
        (
            "multiple predicate operators in one mapping",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: multi_when
          when:
            plugin_any: ["a.dll"]
            config_layout_is: og
          action:
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].when",
        ),
        (
            "empty predicate mapping",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: empty_when
          when: {}
          action:
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].when",
        ),
        (
            "non-string plugin_any item",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: bad_plugin
          when:
            plugin_any: ["ok.dll", 42]
          action:
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].when.plugin_any[1]",
        ),
        (
            "invalid config_layout_is",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: bad_layout
          when:
            config_layout_is: ae
          action:
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].when.config_layout_is",
        ),
        (
            "invalid crashgen_version_lt",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      preflight:
        - id: bad_version
          when:
            crashgen_version_lt: "1.28"
          action:
            message: "msg"
"#,
            "Crashgen_Registry.crash-og.settings_rules.preflight[0].when.crashgen_version_lt",
        ),
        (
            "expect.any false rejected",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: bad_any
          target: { section: Patches, key: Achievements, type: bool }
          expect: { any: false }
          messages: { fail: "invalid" }
"#,
            "Crashgen_Registry.crash-og.settings_rules.checks[0].expect.any",
        ),
        (
            "expect.equals float rejected",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: float_equals
          target: { section: Patches, key: Scale, type: int }
          expect: { equals: 1.5 }
          messages: { fail: "invalid" }
"#,
            "Crashgen_Registry.crash-og.settings_rules.checks[0].expect.equals",
        ),
        (
            "missing check expect",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: missing_expect
          target: { section: Patches, key: Achievements }
          messages: { fail: "bad" }
"#,
            "Crashgen_Registry.crash-og.settings_rules.checks[0].expect",
        ),
        (
            "missing check messages.fail",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: missing_fail
          target: { section: Patches, key: Achievements }
          expect: { equals: false }
          messages: { pass: "ok" }
"#,
            "Crashgen_Registry.crash-og.settings_rules.checks[0].messages.fail",
        ),
        (
            "non-string optional messages.pass",
            r#"
Crashgen_Registry:
  crash-og:
    settings_rules:
      checks:
        - id: bad_pass
          target: { section: Patches, key: Achievements }
          expect: { equals: false }
          messages: { fail: "bad", pass: 123 }
"#,
            "Crashgen_Registry.crash-og.settings_rules.checks[0].messages.pass",
        ),
    ];

    for (label, yaml, expected_path) in cases {
        let doc = parse_yaml_document(yaml);
        let error =
            parse_crashgen_registry(&doc).expect_err(&format!("{label} must fail strictly"));
        assert!(
            error.contains(expected_path),
            "{label}: expected path `{expected_path}` in `{error}`"
        );
    }
}
