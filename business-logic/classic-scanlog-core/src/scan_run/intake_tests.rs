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
    let readiness = ScanIntakeReadiness::prepare(
        root,
        "Fallout4",
        "auto",
        CrashLogScanOptions::default(),
        &CrashLogScanFacts::default(),
    )?;
    Ok(readiness.into_scan_ready(installed_snapshot(root, "auto")))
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

    let readiness = ScanIntakeReadiness::prepare(root, "Fallout4", "auto", options, &scan_facts)
        .expect("non-YAML readiness should prepare");
    let ready = readiness.into_scan_ready(installed_snapshot(root, "auto"));

    assert_eq!(ready.snapshot().yaml_data().classic_version, "v9.1.0");
    assert_eq!(ready.metadata().crashgen_name, "Buffout 4");
    assert!(
        !ready.metadata().crashgen_latest.is_empty(),
        "intake should resolve Crashgen metadata through registry or YAML fallback"
    );
    assert!(ready.metadata().options.show_formid_values);
    assert!(ready.metadata().options.fcx_mode);
    assert!(ready.metadata().options.simplify_logs);
    assert_eq!(
        ready.snapshot().simplify_remove_list(),
        &["(void*)".to_string(), "Basic Render Driver".to_string()]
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

    let original_ready = ScanIntakeReadiness::prepare(
        root,
        "Fallout4",
        "Original",
        options,
        &CrashLogScanFacts::default(),
    )
    .expect("Original readiness should prepare")
    .into_scan_ready(installed_snapshot(root, "Original"));
    let vr_ready = ScanIntakeReadiness::prepare(
        root,
        "Fallout4",
        "VR",
        options,
        &CrashLogScanFacts::default(),
    )
    .expect("VR readiness should prepare")
    .into_scan_ready(installed_snapshot(root, "VR"));

    assert_eq!(original_ready.metadata().game_version, "1.10.163");
    assert!(!original_ready.metadata().selected_version_is_vr);
    assert_eq!(vr_ready.metadata().game_version, "1.2.72");
    assert_eq!(vr_ready.metadata().game_version_vr, "1.2.72");
    assert!(vr_ready.metadata().selected_version_is_vr);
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
    let destination = root.join("custom unsolved logs");
    let readiness = ScanIntakeReadiness::prepare(
        root,
        "Fallout4",
        "auto",
        CrashLogScanOptions::default(),
        &CrashLogScanFacts {
            formid_database_paths: Vec::new(),
            unsolved_logs_destination: Some(destination.clone()),
        },
    )
    .expect("readiness should prepare");

    assert_eq!(
        readiness.unsolved_logs_destination.as_deref(),
        Some(destination.as_path())
    );
    assert!(!destination.exists());
}

#[test]
fn typed_relative_unsolved_logs_destination_fails_eager_readiness_without_yaml() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let error = ScanIntakeReadiness::prepare(
        root,
        "Fallout4",
        "auto",
        CrashLogScanOptions::default(),
        &CrashLogScanFacts {
            formid_database_paths: Vec::new(),
            unsolved_logs_destination: Some(PathBuf::from("relative/path")),
        },
    )
    .expect_err("relative destination should fail eagerly");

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
fn run_metadata_uses_registry_metadata_when_yaml_game_info_is_missing() {
    let mut yaml = make_yaml_data("v9.0.0");
    yaml.crashgen_name.clear();
    yaml.crashgen_latest_og.clear();
    yaml.xse_acronym.clear();
    yaml.game_version.clear();

    let registry = VersionRegistry::embedded_arc();
    let metadata = RunMetadata::resolve(
        &yaml,
        &registry,
        "Fallout4",
        "auto",
        CrashLogScanOptions::default(),
    );

    assert_eq!(metadata.crashgen_name, "Buffout 4");
    assert!(!metadata.crashgen_latest.is_empty());
    // Auto mode resolves to the configured registry default for Fallout4.
    assert_eq!(metadata.game_version, "1.11.221");
    assert_eq!(metadata.game_version_vr, "1.2.72");
    assert!(!metadata.selected_version_is_vr);
}

#[test]
fn run_metadata_falls_back_to_yaml_when_registry_has_no_matching_game() {
    let mut yaml = make_yaml_data("v9.0.0");
    yaml.game_root_name = "UnknownGame".to_string();
    yaml.crashgen_name = "Fallback Crashgen".to_string();
    yaml.crashgen_latest_og = "2.3.4".to_string();
    yaml.game_version = "1.9.9".to_string();

    let registry = VersionRegistry::embedded_arc();
    let metadata = RunMetadata::resolve(
        &yaml,
        &registry,
        "UnknownGame",
        "auto",
        CrashLogScanOptions::default(),
    );

    assert_eq!(metadata.game, "UnknownGame");
    assert!(!metadata.selected_version_is_vr);
    assert_eq!(metadata.crashgen_name, "Fallback Crashgen");
    assert_eq!(metadata.crashgen_latest, "2.3.4");
    assert_eq!(metadata.game_version, "1.9.9");
    assert!(metadata.game_version_vr.is_empty());
}

#[test]
fn run_metadata_resolves_registry_metadata_for_spaced_game_and_root_name() {
    let mut yaml = make_yaml_data("v9.0.0");
    yaml.game_root_name = "Fallout 4".to_string();
    yaml.crashgen_name.clear();
    yaml.crashgen_latest_og.clear();
    yaml.xse_acronym.clear();
    yaml.game_version.clear();

    let registry = VersionRegistry::embedded_arc();
    let metadata = RunMetadata::resolve(
        &yaml,
        &registry,
        "Fallout 4",
        "auto",
        CrashLogScanOptions::default(),
    );

    assert_eq!(metadata.crashgen_name, "Buffout 4");
    assert_eq!(metadata.game_version, "1.11.221");
    assert_eq!(metadata.game_version_vr, "1.2.72");
}

#[test]
fn run_metadata_resolves_identical_metadata_for_spaced_and_compact_names() {
    let mut compact_yaml = make_yaml_data("v9.0.0");
    compact_yaml.crashgen_name.clear();
    compact_yaml.crashgen_latest_og.clear();
    compact_yaml.xse_acronym.clear();
    compact_yaml.game_version.clear();

    let mut spaced_yaml = compact_yaml.clone();
    spaced_yaml.game_root_name = "Fallout 4".to_string();

    let registry = VersionRegistry::embedded_arc();
    let compact_metadata = RunMetadata::resolve(
        &compact_yaml,
        &registry,
        "Fallout4",
        "auto",
        CrashLogScanOptions::default(),
    );
    let spaced_metadata = RunMetadata::resolve(
        &spaced_yaml,
        &registry,
        "Fallout 4",
        "auto",
        CrashLogScanOptions::default(),
    );

    assert_eq!(
        spaced_metadata.crashgen_name,
        compact_metadata.crashgen_name
    );
    assert_eq!(
        spaced_metadata.crashgen_latest,
        compact_metadata.crashgen_latest
    );
    assert_eq!(spaced_metadata.game_version, compact_metadata.game_version);
    assert_eq!(
        spaced_metadata.game_version_vr,
        compact_metadata.game_version_vr
    );
}

#[test]
fn installed_snapshot_anchors_scan_ready_to_snapshot_version_registry() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(&data);
    std::fs::write(
        data.join("databases").join("CLASSIC Main.yaml"),
        concat!(
            "schema_version: \"2.0\"\n",
            "CLASSIC_Info:\n",
            "  version: \"v9.2.0\"\n",
            "  version_date: \"2026-07-01\"\n",
            "  default_ignorefile: |\n",
            "    CLASSIC_Ignore_Fallout4:\n",
            "      - DefaultIgnored.esp\n",
            "CLASSIC_Interface:\n",
            "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
            "catch_log_records:\n",
            "  - TESObjectREFR\n",
            "exclude_log_records:\n",
            "  - '(void*)'\n",
            "Version_Registry:\n",
            "  schema_version: \"1.0\"\n",
            "  versions:\n",
            "    - id: \"FO4_CUSTOM\"\n",
            "      game: \"Fallout4\"\n",
            "      is_vr: false\n",
            "      version: \"1.12.500.2\"\n",
            "      display_name: \"Fallout 4 Custom\"\n",
            "      short_name: \"AE\"\n",
            "      docs_name: \"Fallout4\"\n",
            "      steam_id: 377160\n",
            "      priority: 300\n",
            "      crashgen_versions:\n",
            "        - version: \"2.5.0\"\n",
            "          name: \"Custom Crashgen\"\n",
            "          acronym: \"CCG\"\n",
            "    - id: \"FO4_VR_CUSTOM\"\n",
            "      game: \"Fallout4\"\n",
            "      is_vr: true\n",
            "      version: \"1.3.80.0\"\n",
            "      display_name: \"Fallout 4 VR Custom\"\n",
            "      short_name: \"VR\"\n",
            "      docs_name: \"Fallout4VR\"\n",
            "      steam_id: 611660\n",
            "      priority: 100\n",
            "  unknown_version_handling:\n",
            "    strategy: \"nearest_match\"\n",
            "    defaults:\n",
            "      Fallout4: \"FO4_CUSTOM\"\n",
            "      Fallout4VR: \"FO4_VR_CUSTOM\"\n",
        ),
    )
    .expect("custom main YAML should be written");

    let snapshot = installed_snapshot(root, "auto");
    let ready = ScanIntakeReadiness::prepare(
        root,
        "Fallout4",
        "auto",
        CrashLogScanOptions::default(),
        &CrashLogScanFacts::default(),
    )
    .expect("readiness should prepare")
    .into_scan_ready(Arc::clone(&snapshot));

    assert!(Arc::ptr_eq(ready.snapshot(), &snapshot));
    assert!(Arc::ptr_eq(
        ready.snapshot().version_registry(),
        snapshot.version_registry(),
    ));
    assert_eq!(ready.metadata().game_version, "1.12.500.2");
    assert_eq!(ready.metadata().game_version_vr, "1.3.80");
    assert_eq!(ready.metadata().crashgen_name, "Custom Crashgen");
    assert_eq!(ready.metadata().crashgen_latest, "2.5.0");
}

#[test]
fn recovery_settlement_attaches_concrete_snapshot_and_retains_version_registry() {
    let temp = tempdir().expect("tempdir should be created");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(&data);
    std::fs::write(
        data.join("databases").join("CLASSIC Main.yaml"),
        concat!(
            "schema_version: \"2.0\"\n",
            "CLASSIC_Info:\n",
            "  version: \"v9.2.0\"\n",
            "  version_date: \"2026-07-01\"\n",
            "  default_ignorefile: |\n",
            "    CLASSIC_Ignore_Fallout4:\n",
            "      - DefaultIgnored.esp\n",
            "CLASSIC_Interface:\n",
            "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
            "Version_Registry:\n",
            "  schema_version: \"1.0\"\n",
            "  versions:\n",
            "    - id: \"FO4_CUSTOM\"\n",
            "      game: \"Fallout4\"\n",
            "      is_vr: false\n",
            "      version: \"1.12.500.0\"\n",
            "      display_name: \"Fallout 4 Custom\"\n",
            "      short_name: \"AE\"\n",
            "      docs_name: \"Fallout4\"\n",
            "      steam_id: 377160\n",
            "      priority: 300\n",
            "      crashgen_versions:\n",
            "        - version: \"2.5.0\"\n",
            "          name: \"Buffout 4\"\n",
            "          acronym: \"BO4\"\n",
            "  unknown_version_handling:\n",
            "    strategy: \"nearest_match\"\n",
            "    defaults:\n",
            "      Fallout4: \"FO4_CUSTOM\"\n",
        ),
    )
    .expect("custom main YAML should be written");
    std::fs::write(data.join("CLASSIC Ignore.yaml"), ":\n  - [unterminated\n")
        .expect("malformed ignore YAML should be written");

    let cache_root = root.join("isolated-yaml-cache");
    let load_plan = || {
        let outcome = load_installed_yaml_data_with_env(
            InstalledYamlDataLoadRequest {
                installation_root: root.to_path_buf(),
                game: GameId::Fallout4,
                selected_game_version: "auto".to_string(),
            },
            isolated_cache_env(&cache_root),
        )
        .expect("malformed Local Ignore should produce recovery plan");
        match outcome {
            InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) => plan,
            InstalledYamlDataLoadOutcome::Ready(_) => {
                panic!("malformed Local Ignore must require recovery")
            }
        }
    };

    // Proceed Without Ignore keeps the exact same Arc<VersionRegistry> and empty ignore list
    let plan_proceed = load_plan();
    let initial_registry_proceed = Arc::clone(
        plan_proceed
            .snapshot_for_scan_preparation()
            .version_registry(),
    );
    let readiness_proceed = ScanIntakeReadiness::prepare(
        root,
        "Fallout4",
        "auto",
        CrashLogScanOptions::default(),
        &CrashLogScanFacts::default(),
    )
    .expect("readiness should prepare");
    let proceed_snapshot = Arc::new(plan_proceed.proceed_without_ignore());
    let ready_proceed = readiness_proceed.into_scan_ready(Arc::clone(&proceed_snapshot));
    assert!(Arc::ptr_eq(ready_proceed.snapshot(), &proceed_snapshot));
    assert!(Arc::ptr_eq(
        ready_proceed.snapshot().version_registry(),
        &initial_registry_proceed,
    ));
    assert!(ready_proceed.snapshot().yaml_data().ignore_list.is_empty());

    // Reset To Default keeps the exact same Arc<VersionRegistry> and restores default ignore list
    let plan_reset = load_plan();
    let initial_registry_reset = Arc::clone(
        plan_reset
            .snapshot_for_scan_preparation()
            .version_registry(),
    );
    let readiness_reset = ScanIntakeReadiness::prepare(
        root,
        "Fallout4",
        "auto",
        CrashLogScanOptions::default(),
        &CrashLogScanFacts::default(),
    )
    .expect("readiness should prepare");
    let reset_snapshot = match plan_reset.reset_to_default().expect("reset should succeed") {
        classic_config_core::LocalIgnoreResetOutcome::Reset(reset) => {
            Arc::new(reset.into_snapshot())
        }
        classic_config_core::LocalIgnoreResetOutcome::Conflict(_) => {
            panic!("reset should not conflict")
        }
    };
    let ready_reset = readiness_reset.into_scan_ready(Arc::clone(&reset_snapshot));
    assert!(Arc::ptr_eq(ready_reset.snapshot(), &reset_snapshot));
    assert!(Arc::ptr_eq(
        ready_reset.snapshot().version_registry(),
        &initial_registry_reset,
    ));
    assert_eq!(
        ready_reset.snapshot().yaml_data().ignore_list,
        vec!["DefaultIgnored.esp".to_string()]
    );
}
