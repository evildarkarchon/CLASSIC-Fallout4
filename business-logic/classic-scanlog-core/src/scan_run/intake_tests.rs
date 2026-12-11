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
