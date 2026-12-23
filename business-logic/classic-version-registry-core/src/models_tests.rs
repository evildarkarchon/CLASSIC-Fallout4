use super::*;

#[test]
fn test_address_lib_format() {
    assert_eq!(
        "bin".parse::<AddressLibFormat>().unwrap(),
        AddressLibFormat::Bin
    );
    assert_eq!(
        "csv".parse::<AddressLibFormat>().unwrap(),
        AddressLibFormat::Csv
    );
    assert_eq!(
        "CSV".parse::<AddressLibFormat>().unwrap(),
        AddressLibFormat::Csv
    );
    assert_eq!(
        "unknown".parse::<AddressLibFormat>().unwrap(),
        AddressLibFormat::Bin
    );
}

#[test]
fn test_compatible_range() {
    let range = CompatibleRange::from_strings("1.10.163.0", "1.10.163.999").unwrap();

    assert!(range.contains(&GameVersion::parse("1.10.163.0").unwrap()));
    assert!(range.contains(&GameVersion::parse("1.10.163.500").unwrap()));
    assert!(range.contains(&GameVersion::parse("1.10.163.999").unwrap()));
    assert!(!range.contains(&GameVersion::parse("1.10.164.0").unwrap()));
    assert!(!range.contains(&GameVersion::parse("1.10.162.0").unwrap()));
}

#[test]
fn compatible_range_rejects_inverted_bounds() {
    let err = CompatibleRange::from_strings("1.10.984.0", "1.10.163.0")
        .expect_err("min > max must be rejected");
    assert!(matches!(err, crate::VersionRegistryError::InvalidConfig(_)));
}

fn make_crashgen_config(
    version: &str,
    name: &str,
    acronym: &str,
    compatible_range: Option<CompatibleRange>,
    exact_match: bool,
) -> CrashgenConfig {
    CrashgenConfig {
        version: version.to_string(),
        name: name.to_string(),
        acronym: acronym.to_string(),
        dll_file: "buffout4.dll".to_string(),
        description: String::new(),
        download_url: String::new(),
        compatible_range,
        exact_match,
    }
}

#[test]
fn test_crashgen_config_is_compatible_with_no_range() {
    let config = make_crashgen_config("1.37.0", "", "", None, false);

    // Without a range, all versions are compatible
    assert!(config.is_compatible_with(&GameVersion::parse("1.10.163.0").unwrap()));
    assert!(config.is_compatible_with(&GameVersion::parse("1.10.984.0").unwrap()));
    assert!(config.is_compatible_with(&GameVersion::parse("99.99.99.99").unwrap()));
}

#[test]
fn test_crashgen_config_is_compatible_with_range() {
    let range = CompatibleRange::from_strings("1.10.163.0", "1.10.163.999").unwrap();
    let config = make_crashgen_config("1.28.6", "Buffout 4", "BO4", Some(range), false);

    // Within range
    assert!(config.is_compatible_with(&GameVersion::parse("1.10.163.0").unwrap()));
    assert!(config.is_compatible_with(&GameVersion::parse("1.10.163.500").unwrap()));
    assert!(config.is_compatible_with(&GameVersion::parse("1.10.163.999").unwrap()));

    // Outside range
    assert!(!config.is_compatible_with(&GameVersion::parse("1.10.984.0").unwrap()));
    assert!(!config.is_compatible_with(&GameVersion::parse("1.10.162.0").unwrap()));
}

// === VersionInfo crashgen evaluation tests ===

fn create_test_version_info_with_crashgens() -> VersionInfo {
    let og_range = CompatibleRange::from_strings("1.10.163.0", "1.10.163.999").unwrap();

    VersionInfo {
        id: "TEST_VERSION".to_string(),
        game: "Fallout4".to_string(),
        is_vr: false,
        version: GameVersion::new(1, 10, 163, 0),
        display_name: "Test Version".to_string(),
        short_name: "TEST".to_string(),
        description: "Test version for unit tests".to_string(),
        docs_name: "Fallout4".to_string(),
        steam_id: 377160,
        address_library: None,
        xse: None,
        compatible_range: None,
        priority: 100,
        deprecated: false,
        exe_hash: None,
        crashgen_versions: vec![
            make_crashgen_config("1.28.6", "Buffout 4", "BO4", Some(og_range), true),
            make_crashgen_config("1.37.0", "Buffout 4", "BO4 NG", None, false),
        ],
    }
}

fn make_xse_config(
    acronym: &str,
    compatible_version: &str,
    loader: &str,
    file_count: u32,
) -> XseConfig {
    XseConfig {
        acronym: acronym.to_string(),
        full_name: acronym.to_string(),
        compatible_version: compatible_version.to_string(),
        runtime_versions: Vec::new(),
        loader: loader.to_string(),
        file_count,
        script_hashes: Vec::new(),
    }
}

fn ae_style_xse_config() -> XseConfig {
    make_xse_config("F4SE", "0.7.8", "f4se_loader.exe", 29).with_runtime_versions(vec![
        // Deliberately out of order: the builder sorts by runtime.
        (GameVersion::parse("1.11.240").unwrap(), "0.7.9".to_string()),
        (GameVersion::parse("1.11.221").unwrap(), "0.7.8".to_string()),
    ])
}

#[test]
fn xse_expected_version_selects_the_release_for_the_installed_runtime() {
    let xse = ae_style_xse_config();

    // The build component never affects the match.
    let runtime = GameVersion::parse("1.11.240.0").unwrap();
    assert_eq!(xse.expected_version_for(Some(&runtime)), Some("0.7.9"));
    let runtime = GameVersion::parse("1.11.221.7").unwrap();
    assert_eq!(xse.expected_version_for(Some(&runtime)), Some("0.7.8"));

    let runtimes: Vec<String> = xse
        .runtime_versions
        .iter()
        .map(|(runtime, _)| runtime.to_string())
        .collect();
    assert_eq!(runtimes, ["1.11.221.0", "1.11.240.0"]);
}

#[test]
fn xse_expected_version_has_no_answer_for_an_unlisted_runtime() {
    // A newer runtime the registry has not recorded yet must not be compared
    // against an older runtime's release.
    let runtime = GameVersion::parse("1.11.250.0").unwrap();
    assert_eq!(
        ae_style_xse_config().expected_version_for(Some(&runtime)),
        None
    );
}

#[test]
fn xse_expected_version_falls_back_to_compatible_version() {
    // Unknown runtime (unreadable executable) on a multi-runtime entry.
    assert_eq!(
        ae_style_xse_config().expected_version_for(None),
        Some("0.7.8")
    );

    // Single-runtime entries list no runtimes and always use compatible_version.
    let og = make_xse_config("F4SE", "0.6.23", "f4se_loader.exe", 29);
    let runtime = GameVersion::parse("1.10.163.0").unwrap();
    assert_eq!(og.expected_version_for(Some(&runtime)), Some("0.6.23"));
    assert_eq!(og.expected_version_for(None), Some("0.6.23"));
}

#[test]
fn version_info_infers_filters_and_partitions_mixed_crashgens() {
    let mut info = create_test_version_info_with_crashgens();
    info.crashgen_versions.push(make_crashgen_config(
        "1.7.0", "Addictol", "Addictol", None, false,
    ));

    // Inference matches display name or acronym case-insensitively.
    assert_eq!(
        info.infer_crashgen_name("Buffout 4 v1.28.6"),
        Some("Buffout 4")
    );
    assert_eq!(
        info.infer_crashgen_name("BO4 NG v1.37.0"),
        Some("Buffout 4")
    );
    assert_eq!(
        info.infer_crashgen_name("Addictol v1.7.0 Feb 16 2026"),
        Some("Addictol")
    );
    assert_eq!(info.infer_crashgen_name("UnknownLogger v1.0.0"), None);

    // Filtering by name or acronym isolates that product; unknown/blank falls back to all.
    let buffout_configs = info.crashgen_configs_for_name("Buffout 4");
    assert_eq!(buffout_configs.len(), 2);
    let addictol_configs = info.crashgen_configs_for_name("addictol");
    assert_eq!(addictol_configs.len(), 1);
    assert_eq!(info.crashgen_configs_for_name("").len(), 3);
    assert_eq!(info.crashgen_configs_for_name("Other").len(), 3);

    // Partitioning separates floor versions from exact_match exceptions.
    let (floors, exceptions) = info.partition_crashgen_versions(Some("Buffout 4"));
    assert_eq!(floors, vec![CrashgenVersion::new(1, 37, 0)]);
    assert_eq!(exceptions, vec![CrashgenVersion::new(1, 28, 6)]);

    // Fallback crashgen name applies when explicit name is absent and header has no product label.
    let (_, status) = info.check_crashgen_version("v1.5.0", None, Some("Addictol"));
    assert_eq!(status, CrashgenVersionStatus::Outdated);
    let (_, status) = info.check_crashgen_version("v1.7.0", None, Some("Addictol"));
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn version_info_executable_name_derives_trimmed_docs_name_or_none() {
    let mut info = VersionInfo {
        id: "FO4_CUSTOM".to_string(),
        game: "Fallout4".to_string(),
        is_vr: false,
        version: GameVersion::new(1, 10, 163, 0),
        display_name: "Custom".to_string(),
        short_name: "CUSTOM".to_string(),
        description: String::new(),
        docs_name: "  Fallout4Custom  ".to_string(),
        steam_id: 377160,
        address_library: None,
        xse: None,
        compatible_range: None,
        priority: 100,
        deprecated: false,
        exe_hash: None,
        crashgen_versions: Vec::new(),
    };

    assert_eq!(
        info.executable_name().as_deref(),
        Some("Fallout4Custom.exe")
    );

    info.docs_name = "   ".to_string();
    assert_eq!(info.executable_name(), None);
}

#[test]
fn version_info_game_id_resolves_vr_and_non_vr_identities() {
    use classic_shared_core::GameId;

    let make_info = |id: &str, game: &str, is_vr: bool, docs_name: &str| VersionInfo {
        id: id.to_string(),
        game: game.to_string(),
        is_vr,
        version: GameVersion::new(1, 0, 0, 0),
        display_name: String::new(),
        short_name: String::new(),
        description: String::new(),
        docs_name: docs_name.to_string(),
        steam_id: 0,
        address_library: None,
        xse: None,
        compatible_range: None,
        priority: 100,
        deprecated: false,
        exe_hash: None,
        crashgen_versions: Vec::new(),
    };

    // Standard flat Fallout 4 entries (with or without spacing)
    assert_eq!(
        make_info("FO4_OG", "Fallout4", false, "Fallout4").game_id(),
        Some(GameId::Fallout4)
    );
    assert_eq!(
        make_info("FO4_SPACED", "Fallout 4", false, "Fallout4").game_id(),
        Some(GameId::Fallout4)
    );

    // Fallout 4 VR identified by explicit game name, is_vr flag, docs_name, or FO4_VR id
    assert_eq!(
        make_info("FO4_VR", "Fallout4", true, "Fallout4VR").game_id(),
        Some(GameId::Fallout4VR)
    );
    assert_eq!(
        make_info("FO4_VR_BY_GAME", "Fallout4VR", false, "Fallout4").game_id(),
        Some(GameId::Fallout4VR)
    );
    assert_eq!(
        make_info("FO4_VR_BY_SPACED_GAME", "Fallout 4 VR", false, "").game_id(),
        Some(GameId::Fallout4VR)
    );
    assert_eq!(
        make_info("FO4_VR_BY_DOCS", "Fallout4", false, "Fallout4VR").game_id(),
        Some(GameId::Fallout4VR)
    );
    assert_eq!(
        make_info("FO4_VR", "Fallout4", false, "").game_id(),
        Some(GameId::Fallout4VR)
    );

    // Other supported GameId variants and unknown/blank values
    assert_eq!(
        make_info("SKYRIM_SE", "Skyrim", false, "Skyrim Special Edition").game_id(),
        Some(GameId::Skyrim)
    );
    assert_eq!(
        make_info("SF_1", "Starfield", false, "Starfield").game_id(),
        Some(GameId::Starfield)
    );
    assert_eq!(
        make_info("UNK", "Oblivion", false, "Oblivion").game_id(),
        None
    );
    assert_eq!(make_info("BLANK", "   ", false, "").game_id(), None);
}
