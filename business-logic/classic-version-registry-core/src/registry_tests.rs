use std::sync::Arc;

use super::*;

fn create_test_registry() -> &'static VersionRegistry {
    VersionRegistry::embedded()
}

fn parse_yaml_doc(content: &str) -> yaml_rust2::Yaml {
    YamlOperations::new()
        .parse_yaml(content)
        .expect("test YAML should be syntactically valid")
}

fn registry_from_yaml(content: &str) -> VersionRegistry {
    let yaml = parse_yaml_doc(content);
    VersionRegistry::from_parsed_yaml(&yaml)
        .expect("test registry YAML should validate")
        .expect("test registry YAML should contain Version_Registry")
}

fn version_entry<'a>(registry: &'a VersionRegistry, id: &str) -> &'a VersionInfo {
    registry
        .get_by_id(id)
        .unwrap_or_else(|| panic!("{id} should exist"))
}

fn find_crashgen<'a>(
    info: &'a VersionInfo,
    description: &str,
    predicate: impl Fn(&CrashgenConfig) -> bool,
) -> &'a CrashgenConfig {
    info.crashgen_versions
        .iter()
        .find(|config| predicate(config))
        .unwrap_or_else(|| panic!("{description} should exist"))
}

#[test]
fn test_get_by_id() {
    let registry = create_test_registry();

    let og = registry.get_by_id("FO4_OG");
    assert!(og.is_some());
    assert_eq!(og.unwrap().short_name, "OG");

    let ng = registry.get_by_id("FO4_NG");
    assert!(ng.is_some());
    assert_eq!(ng.unwrap().short_name, "NG");

    let vr = registry.get_by_id("FO4_VR");
    assert!(vr.is_some());
    assert_eq!(vr.unwrap().short_name, "VR");

    let missing = registry.get_by_id("FO4_MISSING");
    assert!(missing.is_none());
}

#[test]
fn test_embedded_yaml_metadata_fields_are_populated() {
    let registry = create_test_registry();

    for (id, docs_name, steam_id) in [
        ("FO4_OG", "Fallout4", 377160),
        ("FO4_NG", "Fallout4", 377160),
        ("FO4_AE", "Fallout4", 377160),
        ("FO4_VR", "Fallout4VR", 611660),
    ] {
        let info = registry.get_by_id(id).expect("version entry");
        assert_eq!(info.docs_name.as_str(), docs_name);
        assert_eq!(info.steam_id, steam_id);

        let xse = info.xse.as_ref().expect("XSE metadata");
        assert!(!xse.full_name.is_empty(), "{id} XSE full name is empty");
        assert_eq!(xse.file_count, 29, "{id} XSE file count changed");

        for crashgen in &info.crashgen_versions {
            assert!(
                !crashgen.acronym.is_empty(),
                "{id} crashgen {} acronym is empty",
                crashgen.version
            );
            assert!(
                !crashgen.dll_file.is_empty(),
                "{id} crashgen {} DLL file is empty",
                crashgen.version
            );
        }
    }

    assert_eq!(
        registry
            .get_by_id("FO4_OG")
            .unwrap()
            .xse
            .as_ref()
            .unwrap()
            .script_hashes
            .len(),
        29
    );
    assert_eq!(
        registry
            .get_by_id("FO4_NG")
            .unwrap()
            .xse
            .as_ref()
            .unwrap()
            .script_hashes
            .len(),
        29
    );
    assert_eq!(
        registry
            .get_by_id("FO4_AE")
            .unwrap()
            .xse
            .as_ref()
            .unwrap()
            .script_hashes
            .len(),
        0
    );
    assert_eq!(
        registry
            .get_by_id("FO4_VR")
            .unwrap()
            .xse
            .as_ref()
            .unwrap()
            .script_hashes
            .len(),
        29
    );

    let og_info = version_entry(registry, "FO4_OG");
    let og_legacy = find_crashgen(og_info, "OG legacy crashgen", |config| {
        config.acronym == "BO4"
    });
    assert_eq!(og_legacy.acronym.as_str(), "BO4");
    assert_eq!(og_legacy.dll_file.as_str(), "buffout4.dll");

    let vr_info = version_entry(registry, "FO4_VR");
    let vr_crashgen = find_crashgen(vr_info, "VR crashgen", |config| config.acronym == "BO4 NG");
    assert_eq!(vr_crashgen.acronym.as_str(), "BO4 NG");
    assert_eq!(vr_crashgen.dll_file.as_str(), "buffout4.dll");
}

#[test]
fn test_internal_filtering_sorts_by_priority_and_filters_vr() {
    let registry = create_test_registry();

    let all = registry.get_all();
    assert_eq!(all.len(), 4); // OG, NG, AE, VR
    assert_eq!(all[0].id, "FO4_AE");

    let non_vr = registry.get_all_for_game("Fallout4", Some(false));
    assert_eq!(non_vr.len(), 3); // OG, NG, AE

    let vr = registry.get_all_for_game("Fallout4", Some(true));
    assert_eq!(vr.len(), 1);
    assert!(vr[0].is_vr);

    let all_fo4 = registry.get_all_for_game("Fallout4", None);
    assert_eq!(all_fo4.len(), 4);
}

// === YAML Parsing Tests for Crashgen ===

#[test]
fn test_parse_crashgen_versions_simple_string_list() {
    let registry = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_TEST
      game: Fallout4
      version: "1.10.163.0"
      crashgen_versions:
        - "1.28.6"
        - "1.37.0"
        - "2.0.0"
"#,
    );
    let parsed = &version_entry(&registry, "FO4_TEST").crashgen_versions;

    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0].version, "1.28.6");
    assert!(parsed[0].name.is_empty());
    assert!(parsed[0].description.is_empty());
    assert!(parsed[0].download_url.is_empty());
    assert!(parsed[0].compatible_range.is_none());
    assert_eq!(parsed[1].version, "1.37.0");
    assert_eq!(parsed[2].version, "2.0.0");
}

#[test]
fn test_parse_crashgen_versions_structured_format() {
    let registry = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_TEST
      game: Fallout4
      version: "1.10.163.0"
      crashgen_versions:
        - version: "1.28.6"
          name: "Buffout 4"
          description: "Legacy version for OG"
          download_url: "https://www.nexusmods.com/fallout4/mods/47359"
        - version: "1.37.0"
          name: "Buffout 4 NG"
          description: "NG-compatible version"
          download_url: "https://www.nexusmods.com/fallout4/mods/64880"
"#,
    );
    let parsed = &version_entry(&registry, "FO4_TEST").crashgen_versions;

    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].version, "1.28.6");
    assert_eq!(parsed[0].name, "Buffout 4");
    assert_eq!(parsed[0].description, "Legacy version for OG");
    assert_eq!(
        parsed[0].download_url,
        "https://www.nexusmods.com/fallout4/mods/47359"
    );
    assert!(parsed[0].compatible_range.is_none());

    assert_eq!(parsed[1].version, "1.37.0");
    assert_eq!(parsed[1].name, "Buffout 4 NG");
    assert_eq!(parsed[1].description, "NG-compatible version");
    assert_eq!(
        parsed[1].download_url,
        "https://www.nexusmods.com/fallout4/mods/64880"
    );
    assert!(parsed[1].compatible_range.is_none());
}

#[test]
fn test_parse_crashgen_versions_structured_with_compatible_range() {
    let registry = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_TEST
      game: Fallout4
      version: "1.10.163.0"
      crashgen_versions:
        - version: "1.28.6"
          name: "Buffout 4"
          description: "Legacy version for OG"
          download_url: "https://www.nexusmods.com/fallout4/mods/47359"
          compatible_range:
            min: "1.10.163.0"
            max: "1.10.163.999"
        - version: "1.37.0"
          name: "Buffout 4 NG"
          description: "NG-compatible version"
          download_url: "https://www.nexusmods.com/fallout4/mods/64880"
"#,
    );
    let parsed = &version_entry(&registry, "FO4_TEST").crashgen_versions;

    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].version, "1.28.6");
    let range = parsed[0].compatible_range.as_ref().unwrap();
    assert_eq!(range.min_version, GameVersion::new(1, 10, 163, 0));
    assert_eq!(range.max_version, GameVersion::new(1, 10, 163, 999));
    assert!(parsed[1].compatible_range.is_none());
}

#[test]
fn test_parse_crashgen_versions_empty_array() {
    let registry = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_TEST
      game: Fallout4
      version: "1.10.163.0"
      crashgen_versions: []
"#,
    );
    assert!(
        version_entry(&registry, "FO4_TEST")
            .crashgen_versions
            .is_empty()
    );
}

#[test]
fn test_parse_crashgen_versions_missing_field() {
    let registry = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_TEST
      game: Fallout4
      version: "1.10.163.0"
"#,
    );
    assert!(
        version_entry(&registry, "FO4_TEST")
            .crashgen_versions
            .is_empty()
    );
}

#[test]
fn test_parse_crashgen_versions_mixed_format() {
    let registry = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_TEST
      game: Fallout4
      version: "1.10.163.0"
      crashgen_versions:
        - "1.28.6"
        - version: "1.37.0"
          name: "Buffout 4 NG"
          description: "NG-compatible version"
          download_url: "https://www.nexusmods.com/fallout4/mods/64880"
"#,
    );
    let parsed = &version_entry(&registry, "FO4_TEST").crashgen_versions;

    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].version, "1.28.6");
    assert!(parsed[0].name.is_empty());
    assert_eq!(parsed[1].version, "1.37.0");
    assert_eq!(parsed[1].name, "Buffout 4 NG");
}

#[test]
fn test_parse_crashgen_versions_structured_partial_fields() {
    let registry = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_TEST
      game: Fallout4
      version: "1.10.163.0"
      crashgen_versions:
        - version: "1.28.6"
          name: "Buffout 4"
        - version: "1.37.0"
          download_url: "https://example.com"
"#,
    );
    let parsed = &version_entry(&registry, "FO4_TEST").crashgen_versions;

    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].version, "1.28.6");
    assert_eq!(parsed[0].name, "Buffout 4");
    assert!(parsed[0].description.is_empty());
    assert!(parsed[0].download_url.is_empty());
    assert_eq!(parsed[1].version, "1.37.0");
    assert!(parsed[1].name.is_empty());
    assert_eq!(parsed[1].download_url, "https://example.com");
}

// === Full Version YAML Parsing with Crashgen ===

#[test]
fn test_parse_version_yaml_with_crashgen() {
    let registry = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: "FO4_TEST"
      game: "Fallout4"
      version: "1.10.163.0"
      display_name: "Test Version"
      short_name: "TEST"
      description: "Test version"
      crashgen_versions:
        - version: "1.28.6"
          name: "Buffout 4"
          description: "Legacy version"
          download_url: "https://example.com/buffout4"
        - version: "1.37.0"
          name: "Buffout 4 NG"
          description: "NG version"
          download_url: "https://example.com/buffout4ng"
"#,
    );
    let version_info = version_entry(&registry, "FO4_TEST");

    assert_eq!(version_info.id, "FO4_TEST");
    assert_eq!(version_info.crashgen_versions.len(), 2);
    assert_eq!(version_info.crashgen_versions[0].version, "1.28.6");
    assert_eq!(version_info.crashgen_versions[0].name, "Buffout 4");
    assert_eq!(version_info.crashgen_versions[1].version, "1.37.0");
    assert_eq!(version_info.crashgen_versions[1].name, "Buffout 4 NG");
}

#[test]
fn test_parse_version_yaml_without_crashgen() {
    let registry = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: "FO4_TEST"
      game: "Fallout4"
      version: "1.10.163.0"
      display_name: "Test Version"
      short_name: "TEST"
      description: "Test version"
"#,
    );
    let version_info = version_entry(&registry, "FO4_TEST");

    assert_eq!(version_info.id, "FO4_TEST");
    assert!(version_info.crashgen_versions.is_empty());
}

#[test]
fn test_crashgen_config_metadata_from_embedded_yaml() {
    let registry = create_test_registry();

    // Verify OG crashgen configs have proper metadata
    let og = version_entry(registry, "FO4_OG");
    assert!(!og.crashgen_versions.is_empty());

    // Buffout 4 (legacy)
    let b4 = find_crashgen(og, "OG exact-match Buffout", |config| {
        config.name == "Buffout 4" && config.exact_match
    });
    assert!(!b4.description.is_empty());
    assert!(!b4.download_url.is_empty());

    // Buffout 4 NG (name matches log output, description identifies as NG)
    let b4ng = find_crashgen(og, "OG floor Buffout", |config| {
        config.name == "Buffout 4" && !config.exact_match
    });
    assert!(!b4ng.description.is_empty());
    assert!(!b4ng.download_url.is_empty());
}

#[test]
fn test_og_legacy_buffout_exact_match_flag() {
    let registry = create_test_registry();
    let og = version_entry(registry, "FO4_OG");

    let legacy = find_crashgen(og, "OG legacy Buffout", |config| config.acronym == "BO4");
    assert!(legacy.exact_match);

    let ng = find_crashgen(og, "OG NG Buffout", |config| config.acronym == "BO4 NG");
    assert!(!ng.exact_match);

    // Exact-match exception (1.28.6) is valid while 1.30.0 (between exception and floor) is outdated.
    assert_eq!(
        og.check_crashgen_version("Buffout 4 v1.28.6", None, None).1,
        CrashgenVersionStatus::Valid
    );
    assert_eq!(
        og.check_crashgen_version("Buffout 4 v1.30.0", None, None).1,
        CrashgenVersionStatus::Outdated
    );
    assert_eq!(
        og.check_crashgen_version("Buffout 4 v1.38.1", None, None).1,
        CrashgenVersionStatus::Valid
    );
}

#[test]
fn embedded_and_embedded_arc_share_one_compile_time_snapshot_and_implement_debug() {
    let borrowed = VersionRegistry::embedded();
    let shared = VersionRegistry::embedded_arc();
    let shared_again = VersionRegistry::embedded_arc();

    assert!(Arc::ptr_eq(&shared, &shared_again));
    assert!(std::ptr::eq(borrowed, Arc::as_ptr(&shared)));
    assert!(format!("{borrowed:?}").contains("VersionRegistry"));
}

#[test]
fn from_parsed_yaml_returns_none_when_version_registry_key_is_absent() {
    let yaml = parse_yaml_doc(
        r#"
CLASSIC_Info:
  version: "9.2.0"
"#,
    );
    let parsed = VersionRegistry::from_parsed_yaml(&yaml)
        .expect("omitted Version_Registry must succeed with None");
    assert!(parsed.is_none());
}

#[test]
fn from_parsed_yaml_falls_back_to_embedded_defaults_and_tolerates_legacy_keys() {
    // Omitted unknown_version_handling falls back to embedded defaults (Fallout4 -> FO4_AE),
    // which wins over FO4_OG's higher priority when resolving ("Fallout4", "auto").
    let omitted = registry_from_yaml(
        r#"
Version_Registry:
  schema_version: "2.0"
  future_top_level_key: true
  versions:
    - id: FO4_OG
      game: Fallout4
      is_vr: false
      version: "1.10.163.0"
      short_name: OG
      docs_name: Fallout4
      priority: 500
      future_entry_key: "ignored"
      crashgen_versions:
        - version: "2.0.0"
          name: "Addictol"
          future_crashgen_key: 42
    - id: FO4_AE
      game: Fallout4
      is_vr: false
      version: "1.11.221.0"
      short_name: AE
      docs_name: Fallout4
      priority: 100
"#,
    );

    assert_eq!(
        omitted
            .resolve_version_info("Fallout4", "auto")
            .map(|info| info.id.as_str()),
        Some("FO4_AE")
    );

    // Present unknown_version_handling silently tolerates legacy strategy/log_level keys
    // while applying explicit defaults.
    let with_legacy_keys = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_OG
      game: Fallout4
      is_vr: false
      version: "1.10.163.0"
      short_name: OG
      docs_name: Fallout4
      priority: 100
    - id: FO4_AE
      game: Fallout4
      is_vr: false
      version: "1.11.221.0"
      short_name: AE
      docs_name: Fallout4
      priority: 300
  unknown_version_handling:
    strategy: strict
    log_level: error
    future_unknown_handling_key: "ignored"
    defaults:
      Fallout4: FO4_OG
"#,
    );

    assert_eq!(
        with_legacy_keys
            .resolve_version_info("Fallout4", "auto")
            .map(|info| info.id.as_str()),
        Some("FO4_OG")
    );
}

#[test]
fn from_parsed_yaml_strictly_rejects_malformed_sections_and_entries() {
    let invalid_cases = [
        ("non-mapping Version_Registry", "Version_Registry: []"),
        ("null Version_Registry", "Version_Registry:"),
        (
            "missing versions key",
            "Version_Registry:\n  schema_version: '1.0'\n",
        ),
        (
            "non-sequence versions",
            "Version_Registry:\n  versions: 'bad'\n",
        ),
        ("empty versions", "Version_Registry:\n  versions: []\n"),
        (
            "non-mapping version entry",
            "Version_Registry:\n  versions:\n    - 'not-a-map'\n",
        ),
        (
            "missing version id",
            "Version_Registry:\n  versions:\n    - game: Fallout4\n      version: '1.10.163.0'\n",
        ),
        (
            "blank version id",
            "Version_Registry:\n  versions:\n    - id: '   '\n      game: Fallout4\n      version: '1.10.163.0'\n",
        ),
        (
            "duplicate version id",
            "Version_Registry:\n  versions:\n    - id: FO4_DUP\n      version: '1.10.163.0'\n    - id: FO4_DUP\n      version: '1.10.984.0'\n",
        ),
        (
            "invalid version string",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: 'not-a-version'\n",
        ),
        (
            "non-mapping compatible_range on version",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: '1.10.163.0'\n      compatible_range: '1.10.163.0'\n",
        ),
        (
            "invalid compatible_range bounds on version",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: '1.10.163.0'\n      compatible_range:\n        min: 'bad'\n        max: '1.10.163.999'\n",
        ),
        (
            "inverted compatible_range on version",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: '1.10.163.0'\n      compatible_range:\n        min: '1.10.984.0'\n        max: '1.10.163.0'\n",
        ),
        (
            "non-sequence crashgen_versions",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: '1.10.163.0'\n      crashgen_versions: 'not-a-list'\n",
        ),
        (
            "non-string non-mapping crashgen item",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: '1.10.163.0'\n      crashgen_versions:\n        - 123\n",
        ),
        (
            "empty string crashgen item",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: '1.10.163.0'\n      crashgen_versions:\n        - '   '\n",
        ),
        (
            "structured crashgen item missing version",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: '1.10.163.0'\n      crashgen_versions:\n        - name: 'Buffout 4'\n",
        ),
        (
            "structured crashgen item with malformed compatible_range",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: '1.10.163.0'\n      crashgen_versions:\n        - version: '1.28.6'\n          compatible_range:\n            min: 'invalid'\n            max: '1.10.163.999'\n",
        ),
        (
            "structured crashgen item with inverted compatible_range",
            "Version_Registry:\n  versions:\n    - id: FO4_BAD\n      version: '1.10.163.0'\n      crashgen_versions:\n        - version: '1.28.6'\n          compatible_range:\n            min: '1.10.984.0'\n            max: '1.10.163.0'\n",
        ),
        (
            "non-mapping unknown_version_handling",
            "Version_Registry:\n  versions:\n    - id: FO4_OK\n      version: '1.10.163.0'\n  unknown_version_handling: 'nearest_match'\n",
        ),
        (
            "sequence unknown_version_handling",
            "Version_Registry:\n  versions:\n    - id: FO4_OK\n      version: '1.10.163.0'\n  unknown_version_handling: []\n",
        ),
        (
            "null unknown_version_handling",
            "Version_Registry:\n  versions:\n    - id: FO4_OK\n      version: '1.10.163.0'\n  unknown_version_handling:\n",
        ),
    ];

    for (label, content) in invalid_cases {
        let yaml = parse_yaml_doc(content);
        let result = VersionRegistry::from_parsed_yaml(&yaml);
        assert!(
            result.is_err(),
            "expected strict validation failure for case: {label}"
        );
    }
}

#[test]
fn test_crashgen_config_download_urls() {
    let registry = create_test_registry();

    // Verify download URLs are proper Nexus links
    if let Some(og) = registry.get_by_id("FO4_OG") {
        for config in &og.crashgen_versions {
            assert!(
                config
                    .download_url
                    .starts_with("https://www.nexusmods.com/"),
                "Download URL should be a Nexus link: {}",
                config.download_url
            );
        }
    }

    if let Some(vr) = registry.get_by_id("FO4_VR") {
        for config in &vr.crashgen_versions {
            assert!(
                config
                    .download_url
                    .starts_with("https://www.nexusmods.com/"),
                "VR Download URL should be a Nexus link: {}",
                config.download_url
            );
        }
    }
}

#[test]
fn shipped_ae_entry_records_one_f4se_release_per_runtime() {
    let registry = create_test_registry();
    let xse = version_entry(registry, "FO4_AE")
        .xse
        .as_ref()
        .expect("AE xse section");

    let pairs: Vec<(String, &str)> = xse
        .runtime_versions
        .iter()
        .map(|(runtime, release)| (runtime.to_string(), release.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("1.11.137.0".to_string(), "0.7.4"),
            ("1.11.159.0".to_string(), "0.7.5"),
            ("1.11.169.0".to_string(), "0.7.6"),
            ("1.11.191.0".to_string(), "0.7.7"),
            ("1.11.221.0".to_string(), "0.7.8"),
            ("1.11.240.0".to_string(), "0.7.9"),
        ]
    );

    // Single-runtime entries keep relying on compatible_version alone.
    for id in ["FO4_OG", "FO4_NG", "FO4_VR"] {
        let xse = version_entry(registry, id)
            .xse
            .as_ref()
            .expect("xse section");
        assert!(xse.runtime_versions.is_empty(), "{id}");
    }
}

#[test]
fn runtime_versions_parsing_drops_unparseable_rows() {
    let yaml = r#"
Version_Registry:
  versions:
    - id: TEST
      game: Fallout4
      version: "1.11.240.0"
      xse:
        acronym: F4SE
        compatible_version: "0.7.9"
        runtime_versions:
          "1.11.240": " 0.7.9 "
          "not-a-runtime": "0.7.8"
          "1.11.221": ""
"#;
    let registry = registry_from_yaml(yaml);
    let xse = version_entry(&registry, "TEST").xse.as_ref().expect("xse");

    assert_eq!(xse.runtime_versions.len(), 1);
    assert_eq!(xse.runtime_versions[0].0.to_string(), "1.11.240.0");
    assert_eq!(xse.runtime_versions[0].1, "0.7.9");
}

#[test]
fn normalizes_canonical_game_keys() {
    assert_eq!(
        VersionRegistry::normalize_game_key("Fallout4"),
        ("Fallout4", false)
    );
    assert_eq!(
        VersionRegistry::normalize_game_key("Fallout 4"),
        ("Fallout4", false)
    );
    assert_eq!(
        VersionRegistry::normalize_game_key("Fallout4VR"),
        ("Fallout4", true)
    );
    assert_eq!(
        VersionRegistry::normalize_game_key("Fallout 4 VR"),
        ("Fallout4", true)
    );
    assert_eq!(
        VersionRegistry::normalize_game_key(" Skyrim "),
        ("Skyrim", false)
    );
}

#[test]
fn resolve_version_info_handles_defaults_modes_vr_override_and_custom_entries() {
    let registry = VersionRegistry::embedded();

    assert_eq!(
        registry
            .resolve_version_info("Fallout4", "auto")
            .map(|v| v.id.as_str()),
        Some("FO4_AE")
    );
    assert_eq!(
        registry
            .resolve_version_info("Fallout 4", "")
            .map(|v| v.id.as_str()),
        Some("FO4_AE")
    );
    assert_eq!(
        registry
            .resolve_version_info("Fallout4", "Original")
            .map(|v| v.id.as_str()),
        Some("FO4_OG")
    );
    assert_eq!(
        registry
            .resolve_version_info("Fallout4", "next-gen")
            .map(|v| v.id.as_str()),
        Some("FO4_NG")
    );
    assert_eq!(
        registry
            .resolve_version_info("Fallout4", "Anniversary")
            .map(|v| v.id.as_str()),
        Some("FO4_AE")
    );
    assert_eq!(
        registry
            .resolve_version_info("Fallout4", "VR")
            .map(|v| v.id.as_str()),
        Some("FO4_VR")
    );
    assert_eq!(
        registry
            .resolve_version_info("Fallout4VR", "auto")
            .map(|v| v.id.as_str()),
        Some("FO4_VR")
    );
    assert_eq!(
        registry
            .resolve_version_info("Fallout4VR", "")
            .map(|v| v.id.as_str()),
        Some("FO4_VR")
    );
    assert_eq!(
        registry
            .resolve_version_info("Fallout4VR", "VR")
            .map(|v| v.id.as_str()),
        Some("FO4_VR")
    );
    // Explicit non-VR override on Fallout4VR must resolve to OG.
    assert_eq!(
        registry
            .resolve_version_info("Fallout4VR", "Original")
            .map(|v| v.id.as_str()),
        Some("FO4_OG")
    );
    // Explicit version strings also resolve cleanly.
    assert_eq!(
        registry
            .resolve_version_info("Fallout4", "1.10.163")
            .map(|v| v.id.as_str()),
        Some("FO4_OG")
    );
    assert_eq!(
        registry
            .resolve_version_info("Fallout4", "1.2.72")
            .map(|v| v.id.as_str()),
        Some("FO4_VR")
    );

    // Unsupported games, blank roots, and unrecognized selections return None.
    assert!(registry.resolve_version_info("", "auto").is_none());
    assert!(registry.resolve_version_info("Unknown", "auto").is_none());
    assert!(registry.resolve_version_info("Skyrim", "auto").is_none());
    assert!(
        registry
            .resolve_version_info("Fallout4", "bogus-mode")
            .is_none()
    );

    // Custom YAML registry entry resolves by short_name/id as well.
    let custom = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_NEXT
      game: Fallout4
      is_vr: false
      version: "1.12.5.0"
      short_name: NEXT
      docs_name: CustomFallout4
"#,
    );
    assert_eq!(
        custom
            .resolve_version_info("Fallout4", "NEXT")
            .map(|v| v.id.as_str()),
        Some("FO4_NEXT")
    );
    assert_eq!(
        custom
            .resolve_version_info("Fallout4", "auto")
            .map(|v| v.id.as_str()),
        Some("FO4_NEXT")
    );
}

#[test]
fn resolve_executable_name_preserves_vr_auto_and_explicit_non_vr_override() {
    use classic_shared_core::GameId;

    let registry = VersionRegistry::embedded();

    assert_eq!(
        registry.resolve_executable_name(GameId::Fallout4VR, "auto"),
        "Fallout4VR.exe"
    );
    assert_eq!(
        registry.resolve_executable_name(GameId::Fallout4VR, ""),
        "Fallout4VR.exe"
    );
    assert_eq!(
        registry.resolve_executable_name(GameId::Fallout4VR, "VR"),
        "Fallout4VR.exe"
    );
    assert_eq!(
        registry.resolve_executable_name(GameId::Fallout4VR, "Original"),
        "Fallout4.exe"
    );

    assert_eq!(
        registry.resolve_executable_name(GameId::Fallout4, "auto"),
        "Fallout4.exe"
    );
    assert_eq!(
        registry.resolve_executable_name(GameId::Fallout4, "Original"),
        "Fallout4.exe"
    );
    assert_eq!(
        registry.resolve_executable_name(GameId::Fallout4, "NextGen"),
        "Fallout4.exe"
    );
    assert_eq!(
        registry.resolve_executable_name(GameId::Fallout4, "AnniversaryEdition"),
        "Fallout4.exe"
    );
    assert_eq!(
        registry.resolve_executable_name(GameId::Fallout4, "VR"),
        "Fallout4VR.exe"
    );

    assert_eq!(
        registry.resolve_executable_name(GameId::Skyrim, "auto"),
        "SkyrimSE.exe"
    );
    assert_eq!(
        registry.resolve_executable_name(GameId::Starfield, "auto"),
        "Starfield.exe"
    );

    // Custom docs_name overrides executable name; blank docs_name falls back to GameId.
    let custom = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_CUSTOM
      game: Fallout4
      is_vr: false
      version: "1.12.0.0"
      short_name: OG
      docs_name: CustomFO4
    - id: FO4_BLANK_DOCS
      game: Fallout4
      is_vr: false
      version: "1.12.1.0"
      short_name: NG
      docs_name: ""
"#,
    );
    assert_eq!(
        custom.resolve_executable_name(GameId::Fallout4, "Original"),
        "CustomFO4.exe"
    );
    assert_eq!(
        custom.resolve_executable_name(GameId::Fallout4, "NextGen"),
        "Fallout4.exe"
    );
}

#[test]
fn resolve_compatible_short_name_matches_ranges_and_normalizes_fallout4vr() {
    let registry = VersionRegistry::embedded();

    assert_eq!(
        registry.resolve_compatible_short_name("Fallout4", &GameVersion::new(1, 10, 163, 0)),
        Some("OG")
    );
    assert_eq!(
        registry.resolve_compatible_short_name("Fallout4", &GameVersion::new(1, 10, 163, 1)),
        Some("OG")
    );
    assert_eq!(
        registry.resolve_compatible_short_name("Fallout4", &GameVersion::new(1, 10, 984, 0)),
        Some("NG")
    );
    assert_eq!(
        registry.resolve_compatible_short_name("Fallout4", &GameVersion::new(1, 11, 191, 0)),
        Some("AE")
    );
    assert_eq!(
        registry.resolve_compatible_short_name("Fallout4", &GameVersion::new(1, 2, 72, 0)),
        Some("VR")
    );
    assert_eq!(
        registry.resolve_compatible_short_name("Fallout4VR", &GameVersion::new(1, 2, 72, 0)),
        Some("VR")
    );
    assert_eq!(
        registry.resolve_compatible_short_name("Fallout4", &GameVersion::new(2, 0, 0, 0)),
        None
    );
    assert_eq!(
        registry.resolve_compatible_short_name("Skyrim", &GameVersion::new(1, 10, 163, 0)),
        None
    );
}

#[test]
fn check_crashgen_version_enforces_floors_exact_match_inference_and_vr_normalization() {
    let registry = VersionRegistry::embedded();
    let og = GameVersion::new(1, 10, 163, 0);
    let ae = GameVersion::new(1, 11, 191, 0);
    let vr = GameVersion::new(1, 2, 72, 0);

    // OG Buffout legacy exact_match exception (1.28.6) is valid, 1.30.0 / 1.3.1 are outdated, 1.38.1+ valid.
    assert_eq!(
        registry
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Fallout4",
                is_vr: false,
                detected_game_version: Some(&og),
                crashgen_version: "Buffout 4 v1.28.6",
                crashgen_name: None,
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::Valid
    );
    assert_eq!(
        registry
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Fallout4",
                is_vr: false,
                detected_game_version: Some(&og),
                crashgen_version: "Buffout 4 v1.30.0",
                crashgen_name: None,
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::Outdated
    );
    assert_eq!(
        registry
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Fallout4",
                is_vr: false,
                detected_game_version: Some(&og),
                crashgen_version: "Buffout 4 v1.3.1",
                crashgen_name: None,
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::Outdated
    );
    assert_eq!(
        registry
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Fallout4",
                is_vr: false,
                detected_game_version: Some(&og),
                crashgen_version: "Buffout 4 v1.38.1",
                crashgen_name: None,
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::Valid
    );

    // AE Addictol product-name inference rejects below AE Addictol floor and accepts at/above floor.
    let (parsed, status) = registry.check_crashgen_version(&CrashgenVersionQuery {
        game: "Fallout4",
        is_vr: false,
        detected_game_version: Some(&ae),
        crashgen_version: "Addictol v1.0.0 Feb 16 2026 08:02:06",
        crashgen_name: None,
        fallback_crashgen_name: None,
    });
    assert_eq!(parsed, CrashgenVersion::new(1, 0, 0));
    assert_eq!(status, CrashgenVersionStatus::Outdated);

    let (parsed, status) = registry.check_crashgen_version(&CrashgenVersionQuery {
        game: "Fallout4",
        is_vr: false,
        detected_game_version: Some(&ae),
        crashgen_version: "Addictol v1.7.0 Feb 16 2026 08:02:06",
        crashgen_name: None,
        fallback_crashgen_name: None,
    });
    assert_eq!(parsed, CrashgenVersion::new(1, 7, 0));
    assert_eq!(status, CrashgenVersionStatus::Valid);

    // Fallout4VR normalization matches FO4_VR (Buffout floor 1.38.1, NO 1.28.6 OG exception).
    assert_eq!(
        registry
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Fallout4VR",
                is_vr: false,
                detected_game_version: Some(&vr),
                crashgen_version: "Buffout 4 v1.38.1",
                crashgen_name: Some("Buffout 4"),
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::Valid
    );
    assert_eq!(
        registry
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Fallout4VR",
                is_vr: false,
                detected_game_version: Some(&vr),
                crashgen_version: "Buffout 4 v1.28.6",
                crashgen_name: Some("Buffout 4"),
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::Outdated
    );

    // Missing detected game version or unknown game yields NoSupportedVersion.
    assert_eq!(
        registry
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Fallout4",
                is_vr: false,
                detected_game_version: None,
                crashgen_version: "Buffout 4 v1.38.1",
                crashgen_name: None,
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::NoSupportedVersion
    );
    assert_eq!(
        registry
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Skyrim",
                is_vr: false,
                detected_game_version: Some(&og),
                crashgen_version: "Buffout 4 v1.38.1",
                crashgen_name: None,
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::NoSupportedVersion
    );

    // Raised floor in a custom YAML registry immediately governs validity without global state.
    let custom = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_OG
      game: Fallout4
      is_vr: false
      version: "1.10.163.0"
      short_name: OG
      crashgen_versions:
        - version: "2.0.0"
          name: "Buffout 4"
          acronym: "BO4 NG"
"#,
    );
    assert_eq!(
        custom
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Fallout4",
                is_vr: false,
                detected_game_version: Some(&og),
                crashgen_version: "Buffout 4 v1.38.1",
                crashgen_name: None,
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::Outdated
    );
    assert_eq!(
        custom
            .check_crashgen_version(&CrashgenVersionQuery {
                game: "Fallout4",
                is_vr: false,
                detected_game_version: Some(&og),
                crashgen_version: "Buffout 4 v2.0.0",
                crashgen_name: None,
                fallback_crashgen_name: None,
            })
            .1,
        CrashgenVersionStatus::Valid
    );
}

#[test]
fn has_versions_for_game_evaluates_all_game_ids_vr_partitioning_and_defaults() {
    let embedded = VersionRegistry::embedded();
    assert!(embedded.has_versions_for_game(GameId::Fallout4));
    assert!(embedded.has_versions_for_game(GameId::Fallout4VR));
    assert!(!embedded.has_versions_for_game(GameId::Skyrim));
    assert!(!embedded.has_versions_for_game(GameId::Starfield));

    // Only non-VR Fallout 4 entries: omitted unknown_version_handling falls back to embedded
    // defaults (which reference FO4_VR), but absent FO4_VR must NOT falsely claim Fallout4VR.
    let flat_only = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_OG
      game: Fallout4
      is_vr: false
      version: "1.10.163.0"
      docs_name: Fallout4
"#,
    );
    assert!(flat_only.has_versions_for_game(GameId::Fallout4));
    assert!(!flat_only.has_versions_for_game(GameId::Fallout4VR));
    assert!(!flat_only.has_versions_for_game(GameId::Skyrim));
    assert!(!flat_only.has_versions_for_game(GameId::Starfield));

    // Custom YAML defining Skyrim and Starfield dynamically enables those GameId variants.
    let skyrim_starfield = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: SKYRIM_AE
      game: Skyrim
      version: "1.6.1170.0"
      docs_name: "Skyrim Special Edition"
    - id: SF_LATEST
      game: Starfield
      version: "1.14.70.0"
      docs_name: Starfield
"#,
    );
    assert!(!skyrim_starfield.has_versions_for_game(GameId::Fallout4));
    assert!(!skyrim_starfield.has_versions_for_game(GameId::Fallout4VR));
    assert!(skyrim_starfield.has_versions_for_game(GameId::Skyrim));
    assert!(skyrim_starfield.has_versions_for_game(GameId::Starfield));

    // Defaults mapping an existing entry enables that GameId, while a dangling default does not.
    let via_default = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: CUSTOM_VR_ROW
      game: Fallout4
      is_vr: false
      version: "1.2.72.0"
      docs_name: CustomDocs
  unknown_version_handling:
    defaults:
      Fallout4VR: CUSTOM_VR_ROW
      Starfield: MISSING_ROW
"#,
    );
    assert!(via_default.has_versions_for_game(GameId::Fallout4VR));
    assert!(!via_default.has_versions_for_game(GameId::Starfield));
}

#[test]
fn match_executable_applies_strict_pe_range_and_hash_matching_with_vr_partitioning() {
    let embedded = VersionRegistry::embedded();

    // Exact PE version matches for Fallout 4 and Fallout 4 VR
    let og = embedded
        .match_executable(
            GameId::Fallout4,
            Some(&GameVersion::new(1, 10, 163, 0)),
            None,
        )
        .expect("FO4_OG exact match");
    assert_eq!(og.version_info.id, "FO4_OG");
    assert_eq!(og.confidence, ExecutableMatchConfidence::Exact);

    let ng = embedded
        .match_executable(
            GameId::Fallout4,
            Some(&GameVersion::new(1, 10, 984, 0)),
            None,
        )
        .expect("FO4_NG exact match");
    assert_eq!(ng.version_info.id, "FO4_NG");
    assert_eq!(ng.confidence, ExecutableMatchConfidence::Exact);

    let vr = embedded
        .match_executable(
            GameId::Fallout4VR,
            Some(&GameVersion::new(1, 2, 72, 0)),
            None,
        )
        .expect("FO4_VR exact match");
    assert_eq!(vr.version_info.id, "FO4_VR");
    assert_eq!(vr.confidence, ExecutableMatchConfidence::Exact);

    // Compatible range PE matches
    let ae_range = embedded
        .match_executable(
            GameId::Fallout4,
            Some(&GameVersion::new(1, 11, 191, 0)),
            None,
        )
        .expect("FO4_AE range match");
    assert_eq!(ae_range.version_info.id, "FO4_AE");
    assert_eq!(ae_range.confidence, ExecutableMatchConfidence::Range);

    let og_range = embedded
        .match_executable(
            GameId::Fallout4,
            Some(&GameVersion::new(1, 10, 163, 500)),
            None,
        )
        .expect("FO4_OG range match");
    assert_eq!(og_range.version_info.id, "FO4_OG");
    assert_eq!(og_range.confidence, ExecutableMatchConfidence::Range);

    // Strict refusal: never falls back to Nearest or Default
    assert!(
        embedded
            .match_executable(
                GameId::Fallout4,
                Some(&GameVersion::new(1, 10, 500, 0)),
                None,
            )
            .is_none()
    );
    assert!(
        embedded
            .match_executable(GameId::Fallout4, Some(&GameVersion::new(2, 0, 0, 0)), None)
            .is_none()
    );

    // Strict Fallout 4 vs Fallout 4 VR partitioning
    assert!(
        embedded
            .match_executable(GameId::Fallout4, Some(&GameVersion::new(1, 2, 72, 0)), None)
            .is_none()
    );
    assert!(
        embedded
            .match_executable(
                GameId::Fallout4VR,
                Some(&GameVersion::new(1, 10, 163, 0)),
                None,
            )
            .is_none()
    );

    // Case-insensitive SHA-256 hash match when PE is absent AND as fallback after PE miss
    let og_hash_upper = embedded
        .get_by_id("FO4_OG")
        .and_then(|info| info.exe_hash.as_deref())
        .expect("FO4_OG exe_hash")
        .to_ascii_uppercase();
    let hash_only = embedded
        .match_executable(GameId::Fallout4, None, Some(&og_hash_upper))
        .expect("hash-only match");
    assert_eq!(hash_only.version_info.id, "FO4_OG");
    assert_eq!(hash_only.confidence, ExecutableMatchConfidence::Exact);

    let hash_after_pe_miss = embedded
        .match_executable(
            GameId::Fallout4,
            Some(&GameVersion::new(9, 9, 9, 0)),
            Some(&og_hash_upper),
        )
        .expect("hash fallback after unrecognized PE version");
    assert_eq!(hash_after_pe_miss.version_info.id, "FO4_OG");
    assert_eq!(
        hash_after_pe_miss.confidence,
        ExecutableMatchConfidence::Exact
    );

    // VR game_id must not match flat Fallout 4 exe_hash
    assert!(
        embedded
            .match_executable(GameId::Fallout4VR, None, Some(&og_hash_upper))
            .is_none()
    );

    // Blank hash or missing inputs return None
    assert!(
        embedded
            .match_executable(GameId::Fallout4, None, Some("   "))
            .is_none()
    );
    assert!(
        embedded
            .match_executable(GameId::Fallout4, None, None)
            .is_none()
    );
}

#[test]
fn match_executable_supports_custom_skyrim_starfield_and_priority_ordering() {
    let custom = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: SKYRIM_LOW
      game: Skyrim
      version: "1.6.640.0"
      compatible_range:
        min: "1.6.0.0"
        max: "1.6.9999.0"
      priority: 100
      exe_hash: "aaaa1111"
    - id: SKYRIM_HIGH
      game: Skyrim
      version: "1.6.1170.0"
      compatible_range:
        min: "1.6.1000.0"
        max: "1.6.9999.0"
      priority: 300
      exe_hash: "bbbb2222"
    - id: SF_MAIN
      game: Starfield
      version: "1.14.70.0"
      compatible_range:
        min: "1.14.0.0"
        max: "1.14.999.0"
      priority: 200
      exe_hash: "cccc3333"
"#,
    );

    // Overlapping compatible_range picks higher-priority Skyrim entry
    let skyrim_range = custom
        .match_executable(GameId::Skyrim, Some(&GameVersion::new(1, 6, 1200, 0)), None)
        .expect("Skyrim range match");
    assert_eq!(skyrim_range.version_info.id, "SKYRIM_HIGH");
    assert_eq!(skyrim_range.confidence, ExecutableMatchConfidence::Range);

    // Exact match wins over higher-priority entry's overlapping range
    let skyrim_exact = custom
        .match_executable(GameId::Skyrim, Some(&GameVersion::new(1, 6, 640, 0)), None)
        .expect("Skyrim exact match");
    assert_eq!(skyrim_exact.version_info.id, "SKYRIM_LOW");
    assert_eq!(skyrim_exact.confidence, ExecutableMatchConfidence::Exact);

    // Starfield hash fallback after unrecognized PE version
    let sf_hash = custom
        .match_executable(
            GameId::Starfield,
            Some(&GameVersion::new(9, 0, 0, 0)),
            Some("CCCC3333"),
        )
        .expect("Starfield hash match");
    assert_eq!(sf_hash.version_info.id, "SF_MAIN");
    assert_eq!(sf_hash.confidence, ExecutableMatchConfidence::Exact);
}

#[test]
fn address_library_files_spans_shared_family_deduplicates_and_skips_blank_names() {
    let embedded = VersionRegistry::embedded();
    let fo4_files = embedded.address_library_files(GameId::Fallout4);
    let fo4_vr_files = embedded.address_library_files(GameId::Fallout4VR);

    assert_eq!(fo4_files, fo4_vr_files);
    assert_eq!(
        fo4_files,
        vec![
            "version-1-11-191-0.bin",
            "version-1-10-984-0.bin",
            "version-1-10-163-0.bin",
            "version-1-2-72-0.csv",
        ]
    );
    assert!(embedded.address_library_files(GameId::Skyrim).is_empty());
    assert!(embedded.address_library_files(GameId::Starfield).is_empty());

    // Custom YAML: deduplicates repeated filenames, ignores blank filenames, spans explicit
    // `game: Fallout4VR` rows across the Fallout4 family, and isolates Skyrim.
    let custom = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_A
      game: Fallout4
      version: "1.10.163.0"
      priority: 300
      address_library:
        filename: "version-shared.bin"
        format: "bin"
    - id: FO4_B
      game: Fallout4
      version: "1.10.984.0"
      priority: 200
      address_library:
        filename: "version-shared.bin"
        format: "bin"
    - id: FO4_BLANK
      game: Fallout4
      version: "1.11.0.0"
      priority: 150
      address_library:
        filename: "   "
        format: "bin"
    - id: FO4_VR_CUSTOM
      game: Fallout4VR
      is_vr: true
      version: "1.2.72.0"
      priority: 100
      address_library:
        filename: "version-vr.csv"
        format: "csv"
    - id: SKYRIM_AE
      game: Skyrim
      version: "1.6.1170.0"
      priority: 100
      address_library:
        filename: "versionlib-1-6-1170-0.bin"
        format: "bin"
"#,
    );

    assert_eq!(
        custom.address_library_files(GameId::Fallout4),
        vec!["version-shared.bin", "version-vr.csv"]
    );
    assert_eq!(
        custom.address_library_files(GameId::Fallout4VR),
        vec!["version-shared.bin", "version-vr.csv"]
    );
    assert_eq!(
        custom.address_library_files(GameId::Skyrim),
        vec!["versionlib-1-6-1170-0.bin"]
    );
    assert!(custom.address_library_files(GameId::Starfield).is_empty());
}

#[test]
fn check_crashgen_version_four_tier_fallback_covers_exact_range_nearest_vr_and_default() {
    let embedded = VersionRegistry::embedded();
    let eval = |registry: &VersionRegistry,
                game: &str,
                is_vr: bool,
                detected: GameVersion,
                crashgen_version: &str| {
        registry
            .check_crashgen_version(&CrashgenVersionQuery {
                game,
                is_vr,
                detected_game_version: Some(&detected),
                crashgen_version,
                crashgen_name: None,
                fallback_crashgen_name: None,
            })
            .1
    };

    // Tier 1 (Exact): OG (1.10.163.0), NG (1.10.984.0), VR (1.2.72.0 via is_vr or Fallout4VR)
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(1, 10, 163, 0),
            "Buffout 4 v1.28.6"
        ),
        CrashgenVersionStatus::Valid
    );
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(1, 10, 984, 0),
            "Buffout 4 v1.28.6"
        ),
        CrashgenVersionStatus::Outdated
    );
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(1, 10, 984, 0),
            "Buffout 4 v1.38.1"
        ),
        CrashgenVersionStatus::Valid
    );
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            true,
            GameVersion::new(1, 2, 72, 0),
            "Buffout 4 v1.28.6"
        ),
        CrashgenVersionStatus::Outdated
    );
    assert_eq!(
        eval(
            embedded,
            "Fallout4VR",
            false,
            GameVersion::new(1, 2, 72, 0),
            "Buffout 4 v1.38.1"
        ),
        CrashgenVersionStatus::Valid
    );

    // Tier 2 (Range): 1.11.500.0 falls inside FO4_AE's compatible_range (Buffout floor 1.7.1)
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(1, 11, 500, 0),
            "Buffout 4 v1.7.1"
        ),
        CrashgenVersionStatus::Valid
    );
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(1, 11, 500, 0),
            "Buffout 4 v1.7.0"
        ),
        CrashgenVersionStatus::Outdated
    );

    // Tier 3 (Nearest same-major):
    // 1.10.500.0 is closer to FO4_OG (dist 337) than FO4_NG (dist 484) -> OG exception 1.28.6 is Valid.
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(1, 10, 500, 0),
            "Buffout 4 v1.28.6"
        ),
        CrashgenVersionStatus::Valid
    );
    // 1.10.800.0 is closer to FO4_NG (dist 184) than FO4_OG (dist 637) -> NG has no 1.28.6 exception.
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(1, 10, 800, 0),
            "Buffout 4 v1.28.6"
        ),
        CrashgenVersionStatus::Outdated
    );
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(1, 10, 800, 0),
            "Buffout 4 v1.38.1"
        ),
        CrashgenVersionStatus::Valid
    );

    // Tier 3 tie-break: equidistant same-major candidates prefer higher priority.
    let equidistant = registry_from_yaml(
        r#"
Version_Registry:
  versions:
    - id: FO4_LOWER
      game: Fallout4
      is_vr: false
      version: "1.10.100.0"
      priority: 100
      crashgen_versions:
        - version: "1.5.0"
          name: "Buffout 4"
    - id: FO4_HIGHER
      game: Fallout4
      is_vr: false
      version: "1.10.300.0"
      priority: 200
      crashgen_versions:
        - version: "2.0.0"
          name: "Buffout 4"
"#,
    );
    // 1.10.200.0 is distance 100 from both; FO4_HIGHER (floor 2.0.0) must win.
    assert_eq!(
        eval(
            &equidistant,
            "Fallout4",
            false,
            GameVersion::new(1, 10, 200, 0),
            "Buffout 4 v1.6.0"
        ),
        CrashgenVersionStatus::Outdated
    );
    assert_eq!(
        eval(
            &equidistant,
            "Fallout4",
            false,
            GameVersion::new(1, 10, 200, 0),
            "Buffout 4 v2.0.0"
        ),
        CrashgenVersionStatus::Valid
    );

    // VR mode isolation: OG version 1.10.163.0 with is_vr = true must fall back to FO4_VR, never FO4_OG.
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            true,
            GameVersion::new(1, 10, 163, 0),
            "Buffout 4 v1.28.6"
        ),
        CrashgenVersionStatus::Outdated
    );
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            true,
            GameVersion::new(1, 10, 163, 0),
            "Buffout 4 v1.38.1"
        ),
        CrashgenVersionStatus::Valid
    );

    // Tier 4 (Default): major-version mismatch 2.0.0.0 falls back to highest-priority entry (FO4_AE,
    // whose Buffout floor is 1.7.1, whereas OG/NG require 1.38.1).
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(2, 0, 0, 0),
            "Buffout 4 v1.7.1"
        ),
        CrashgenVersionStatus::Valid
    );
    assert_eq!(
        eval(
            embedded,
            "Fallout4",
            false,
            GameVersion::new(2, 0, 0, 0),
            "Buffout 4 v1.7.0"
        ),
        CrashgenVersionStatus::Outdated
    );
}
