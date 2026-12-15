use super::*;
use classic_config_core::{
    InstalledYamlDataLoadOutcome, InstalledYamlDataLoadRequest, load_installed_yaml_data_with_env,
};
use classic_shared_core::GameId;
use tempfile::tempdir;

/// Write one isolated installed tree in the layout `load_installed_yaml_data`
/// resolves from a single installation root.
fn write_minimal_yaml_tree(data: &Path) {
    std::fs::create_dir_all(data.join("databases")).expect("database dir should be created");
    std::fs::write(
        data.join("databases").join("CLASSIC Main.yaml"),
        concat!(
            "schema_version: \"2.0\"\n",
            "CLASSIC_Info:\n",
            "  version: \"v9.1.0\"\n",
            "  version_date: \"2026-06-30\"\n",
            "CLASSIC_Interface:\n",
            "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
            "catch_log_records:\n",
            "  - TESObjectREFR\n",
            "exclude_log_records:\n",
            "  - '(void*)'\n",
            "  - 'Basic Render Driver'\n",
        ),
    )
    .expect("main YAML should be written");
    std::fs::write(
        data.join("databases").join("CLASSIC Fallout4.yaml"),
        concat!(
            "schema_version: \"1.0\"\n",
            "Game_Info:\n",
            "  XSE_Acronym: \"F4SE\"\n",
            "  GameVersion: \"1.10.163\"\n",
            "  CRASHGEN_LatestVer: \"1.28.6\"\n",
            "  CRASHGEN_LogName: \"Buffout 4\"\n",
            "  Main_Root_Name: \"Fallout4\"\n",
            "Crashlog_Plugins_Exclude:\n",
            "  - Fallout4.esm\n",
            "Crashlog_Records_Exclude:\n",
            "  - IgnoreMe\n",
            "Crashlog_Error_Check: []\n",
            "Crashlog_Stack_Check: []\n",
            "Mods_FREQ: []\n",
            "Mods_SOLU: []\n",
            "Crashgen_Registry:\n",
            "  default:\n",
            "    display_section: \"\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
            "  Buffout 4:\n",
            "    display_section: \"[Compatibility]\"\n",
            "    ignore_keys: []\n",
            "    checks:\n",
            "      - achievements\n",
        ),
    )
    .expect("game YAML should be written");
    // Installed Local Ignore lives under `CLASSIC Data/`, beside the databases
    // directory rather than at the installation root. Writing it anywhere else
    // makes selection treat it as absent and try to generate one.
    std::fs::write(
        data.join("CLASSIC Ignore.yaml"),
        "CLASSIC_Ignore_Fallout4:\n  - IgnoreThis.dll\n",
    )
    .expect("ignore YAML should be written");
}

/// Redirect the YAML update cache at an empty temporary root.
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

/// Select one Installed YAML Data Snapshot from `root` the way a production
/// scan run does.
fn installed_snapshot(root: &Path, selected_game_version: &str) -> Arc<InstalledYamlDataSnapshot> {
    let cache_root = root.join("isolated-yaml-cache");
    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: selected_game_version.to_string(),
        },
        isolated_cache_env(&cache_root),
    )
    .expect("fixture installation should select cleanly");

    match outcome {
        InstalledYamlDataLoadOutcome::Ready(snapshot) => Arc::new(snapshot),
        InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(_) => {
            panic!("fixture Local Ignore is well-formed and must not require recovery")
        }
    }
}

fn prepare_installed(root: &Path) -> Result<ScanReadyAnalysis> {
    CrashLogScanIntake::from_installed_yaml_data(
        installed_snapshot(root, "auto"),
        root,
        "auto",
        CrashLogScanOptions::default(),
    )
    .prepare()
}

#[test]
fn installed_snapshot_prepares_scan_ready_payload() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(&data);
    let options = CrashLogScanOptions::new(true, true, true);
    let scan_facts = CrashLogScanFacts {
        formid_database_paths: vec![PathBuf::from("databases/custom.db")],
        unsolved_logs_destination: None,
    };

    let ready = CrashLogScanIntake::from_installed_yaml_data(
        installed_snapshot(root, "auto"),
        root,
        "auto",
        options,
    )
    .with_scan_facts(scan_facts)
    .prepare()
    .expect("installed-snapshot intake should prepare");

    assert_eq!(ready.analysis_config().classic_version, "v9.1.0");
    assert_eq!(ready.analysis_config().xse_acronym, "F4SE");
    assert_eq!(ready.analysis_config().crashgen_name, "Buffout 4");
    assert!(
        !ready.analysis_config().crashgen_latest.is_empty(),
        "intake should resolve Crashgen metadata through registry or YAML fallback"
    );
    assert!(ready.analysis_config().show_formid_values);
    assert!(ready.analysis_config().fcx_mode);
    assert!(ready.analysis_config().simplify_logs);
    assert_eq!(
        ready.analysis_config().remove_list,
        vec!["(void*)".to_string(), "Basic Render Driver".to_string()]
    );
    assert!(ready.formid_readiness().is_enabled());
    assert_eq!(
        ready.formid_readiness().database_paths(),
        &[
            data.join("databases").join("Fallout4 FormIDs Main.db"),
            data.join("databases").join("FOLON FormIDs.db"),
            data.join("databases").join("custom.db"),
        ]
    );
    assert!(ready.should_initialize_formid_database());
    assert_eq!(ready.paths(), &CrashLogScanIntakePaths::new(root, &data));
    assert!(ready.unsolved_logs_destination().is_none());
}

#[test]
fn selected_game_version_resolution_flows_through_intake() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(&data);
    let options = CrashLogScanOptions::default();

    let original_ready = CrashLogScanIntake::from_installed_yaml_data(
        installed_snapshot(root, "Original"),
        root,
        "Original",
        options,
    )
    .prepare()
    .expect("Original intake should prepare");
    let vr_ready = CrashLogScanIntake::from_installed_yaml_data(
        installed_snapshot(root, "VR"),
        root,
        "VR",
        options,
    )
    .prepare()
    .expect("VR intake should prepare");

    assert_eq!(original_ready.analysis_config().game_version, "1.10.163");
    assert_eq!(vr_ready.analysis_config().game_version, "1.2.72");
    assert_eq!(vr_ready.analysis_config().game_version_vr, "1.2.72");
}

#[test]
fn missing_unsolved_logs_destination_produces_no_configured_destination() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(&data);

    let ready = prepare_installed(root).expect("intake should prepare");

    assert!(ready.unsolved_logs_destination().is_none());
}

#[test]
fn malformed_user_settings_is_not_opened_during_intake() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(&data);
    std::fs::write(root.join("CLASSIC Settings.yaml"), "CLASSIC_Settings: [\n")
        .expect("settings YAML should be written");

    let ready = prepare_installed(root).expect("intake should prepare fail-soft");

    assert!(ready.unsolved_logs_destination().is_none());
}

#[test]
fn typed_absolute_unsolved_logs_destination_is_stored_without_existing() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    let destination = root.join("custom unsolved logs");
    write_minimal_yaml_tree(&data);
    let ready = CrashLogScanIntake::from_installed_yaml_data(
        installed_snapshot(root, "auto"),
        root,
        "auto",
        CrashLogScanOptions::default(),
    )
    .with_scan_facts(CrashLogScanFacts {
        formid_database_paths: Vec::new(),
        unsolved_logs_destination: Some(destination.clone()),
    })
    .prepare()
    .expect("intake should prepare");

    assert_eq!(
        ready.unsolved_logs_destination(),
        Some(destination.as_path())
    );
    assert!(!destination.exists());
}

#[test]
fn typed_relative_unsolved_logs_destination_fails_setup() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(&data);
    let result = CrashLogScanIntake::from_installed_yaml_data(
        installed_snapshot(root, "auto"),
        root,
        "auto",
        CrashLogScanOptions::default(),
    )
    .with_scan_facts(CrashLogScanFacts {
        formid_database_paths: Vec::new(),
        unsolved_logs_destination: Some(PathBuf::from("relative/path")),
    })
    .prepare();
    let error = match result {
        Ok(_) => panic!("relative destination should fail"),
        Err(error) => error,
    };

    assert!(matches!(error, crate::error::ScanLogError::InvalidInput(_)));
}

#[test]
fn resolve_formid_database_paths_preserves_existing_order_and_dedupes() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    std::fs::create_dir_all(data.join("databases")).expect("database dir should be created");
    let custom = data.join("databases").join("custom.db");

    let paths = resolve_formid_database_paths(
        &data,
        "Fallout4",
        &[
            PathBuf::from("databases/FOLON FormIDs.db"),
            PathBuf::from("databases/custom.db"),
        ],
    );
    let main = data.join("databases").join("Fallout4 FormIDs Main.db");
    let folon = data.join("databases").join("FOLON FormIDs.db");

    assert_eq!(paths, vec![main, folon, custom]);
}

#[test]
fn fallout4_vr_uses_the_shared_fallout4_formid_databases() {
    let data_dir = PathBuf::from("C:/CLASSIC/CLASSIC Data");

    assert_eq!(
        resolve_formid_database_paths(&data_dir, "Fallout4VR", &[]),
        vec![
            data_dir.join("databases").join("Fallout4 FormIDs Main.db"),
            data_dir.join("databases").join("FOLON FormIDs.db"),
        ]
    );
}

#[test]
fn short_scan_cache_profile_applies_database_pool_knobs() {
    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), "Fallout4".to_string());

    SHORT_SCAN_CACHE_PROFILE.apply_to_pool(&pool);

    assert_eq!(
        pool.get_cache_capacity(),
        SHORT_SCAN_CACHE_PROFILE.cache_capacity
    );
    assert_eq!(
        pool.get_cache_ttl(),
        Duration::from_secs(SHORT_SCAN_CACHE_PROFILE.cache_ttl_secs)
    );
    assert_eq!(
        pool.get_cache_cleanup_threshold(),
        SHORT_SCAN_CACHE_PROFILE.cleanup_threshold
    );
    assert_eq!(
        pool.get_cache_cleanup_interval(),
        Duration::from_secs(SHORT_SCAN_CACHE_PROFILE.cleanup_interval_secs)
    );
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

#[test]
fn build_analysis_config_does_not_double_prefix_classic_version() {
    let yaml = make_yaml_data("v9.0.0");

    let config =
        build_analysis_config_from_yaml(&yaml, "Fallout4", "auto", false, false, false, Vec::new());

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

    let config =
        build_analysis_config_from_yaml(&yaml, "Fallout4", "auto", false, false, false, Vec::new());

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
    );
    let spaced_config = build_analysis_config_from_yaml(
        &spaced_yaml,
        "Fallout 4",
        "auto",
        false,
        false,
        false,
        Vec::new(),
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
