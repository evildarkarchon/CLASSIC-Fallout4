// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::super::YamlLoadError;
use crate::yaml_cache::ensure_yaml_cache_dir_with_env;
use classic_shared_core::yaml::clear_global_yaml_cache;
use serial_test::serial;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn env_map(entries: &[(&str, String)]) -> impl Fn(&str) -> Option<String> + Clone + use<> {
    let map: HashMap<String, String> = entries
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect();
    move |name| map.get(name).cloned()
}

fn resolve_cache_dir<F: Fn(&str) -> Option<String>>(env: F) -> PathBuf {
    ensure_yaml_cache_dir_with_env(env).unwrap()
}

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

fn platform_env(tmp: &Path) -> Vec<(&'static str, String)> {
    #[cfg(target_os = "windows")]
    {
        vec![("LOCALAPPDATA", tmp.to_string_lossy().into_owned())]
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![("XDG_CACHE_HOME", tmp.to_string_lossy().into_owned())]
    }
}

fn v2_0_help_payload(text: &str) -> String {
    format!("schema_version: \"2.0\"\nCLASSIC_Interface:\n  help_popup_main: |\n    {text}\n")
}

#[tokio::test]
#[serial]
async fn help_popup_main_loads_from_bundled_when_cache_absent() {
    clear_global_yaml_cache();
    let cache_root = tempdir().unwrap();
    let env_entries = platform_env(cache_root.path());
    let env = env_map(&env_entries);

    let bundled_dir = tempdir().unwrap();
    write(
        &bundled_dir.path().join("CLASSIC Main.yaml"),
        "schema_version: \"2.0\"\nCLASSIC_Interface:\n  help_popup_main: |\n    LINE ONE\n    LINE TWO\n",
    );

    let help = super::load_help_popup_main_with_env(Some(bundled_dir.path()), env)
        .await
        .expect("bundled schema-2.0 help_popup_main should load");
    assert_eq!(help, "LINE ONE\nLINE TWO");
}

#[tokio::test]
#[serial]
async fn help_popup_main_prefers_compatible_cache_over_bundled() {
    clear_global_yaml_cache();
    let cache_root = tempdir().unwrap();
    let env_entries = platform_env(cache_root.path());
    let env = env_map(&env_entries);

    let cache_dir = resolve_cache_dir(env.clone());
    write(
        &cache_dir.join("CLASSIC Main.yaml"),
        &v2_0_help_payload("CACHED HELP TEXT"),
    );

    let bundled_dir = tempdir().unwrap();
    write(
        &bundled_dir.path().join("CLASSIC Main.yaml"),
        &v2_0_help_payload("BUNDLED HELP TEXT"),
    );

    let help = super::load_help_popup_main_with_env(Some(bundled_dir.path()), env)
        .await
        .expect("compatible cache copy must win over bundled");
    assert_eq!(help, "CACHED HELP TEXT");
}

#[tokio::test]
#[serial]
async fn help_popup_main_rejects_incompatible_schema_and_falls_back_to_bundled() {
    clear_global_yaml_cache();
    let cache_root = tempdir().unwrap();
    let env_entries = platform_env(cache_root.path());
    let env = env_map(&env_entries);

    let cache_dir = resolve_cache_dir(env.clone());
    let cache_file = cache_dir.join("CLASSIC Main.yaml");
    write(
        &cache_file,
        "schema_version: \"1.2\"\nCLASSIC_Interface:\n  help_popup_main: STALE\n",
    );

    let bundled_dir = tempdir().unwrap();
    write(
        &bundled_dir.path().join("CLASSIC Main.yaml"),
        &v2_0_help_payload("BUNDLED V2 HELP"),
    );

    let help = super::load_help_popup_main_with_env(Some(bundled_dir.path()), env)
        .await
        .expect("incompatible cache must fall back to bundled");
    assert_eq!(help, "BUNDLED V2 HELP");
    assert!(cache_file.exists(), "rejected cache copy must be preserved");
}

#[tokio::test]
#[serial]
async fn help_popup_main_retries_bundled_when_cache_is_structurally_missing_key() {
    clear_global_yaml_cache();
    let cache_root = tempdir().unwrap();
    let env_entries = platform_env(cache_root.path());
    let env = env_map(&env_entries);

    let cache_dir = resolve_cache_dir(env.clone());
    let cache_file = cache_dir.join("CLASSIC Main.yaml");
    write(
        &cache_file,
        "schema_version: \"2.0\"\nCLASSIC_Interface:\n  other: 1\n",
    );

    let bundled_dir = tempdir().unwrap();
    write(
        &bundled_dir.path().join("CLASSIC Main.yaml"),
        &v2_0_help_payload("BUNDLED FALLBACK HELP"),
    );

    let help = super::load_help_popup_main_with_env(Some(bundled_dir.path()), env)
        .await
        .expect("structurally incomplete cache must fall back to bundled");
    assert_eq!(help, "BUNDLED FALLBACK HELP");
    assert!(cache_file.exists(), "rejected cache copy must be preserved");
}

#[tokio::test]
#[serial]
async fn help_popup_main_reports_typed_structural_errors_from_bundled() {
    clear_global_yaml_cache();
    let cache_root = tempdir().unwrap();
    let env_entries = platform_env(cache_root.path());
    let env = env_map(&env_entries);

    let missing_dir = tempdir().unwrap();
    write(
        &missing_dir.path().join("CLASSIC Main.yaml"),
        "schema_version: \"2.0\"\n",
    );
    let err = super::load_help_popup_main_with_env(Some(missing_dir.path()), env.clone())
        .await
        .expect_err("missing CLASSIC_Interface should fail");
    assert!(matches!(
        err,
        super::MainYamlHelpError::HelpKeyMissing { .. }
    ));

    let empty_dir = tempdir().unwrap();
    write(
        &empty_dir.path().join("CLASSIC Main.yaml"),
        "schema_version: \"2.0\"\nCLASSIC_Interface:\n  help_popup_main: \"   \"\n",
    );
    let err = super::load_help_popup_main_with_env(Some(empty_dir.path()), env.clone())
        .await
        .expect_err("blank help_popup_main should fail");
    assert!(matches!(err, super::MainYamlHelpError::HelpEmpty { .. }));

    let non_string_dir = tempdir().unwrap();
    write(
        &non_string_dir.path().join("CLASSIC Main.yaml"),
        "schema_version: \"2.0\"\nCLASSIC_Interface:\n  help_popup_main:\n    - one\n    - two\n",
    );
    let err = super::load_help_popup_main_with_env(Some(non_string_dir.path()), env.clone())
        .await
        .expect_err("non-string help_popup_main should fail");
    assert!(matches!(
        err,
        super::MainYamlHelpError::HelpNotString { .. }
    ));

    let bad_schema_dir = tempdir().unwrap();
    write(
        &bad_schema_dir.path().join("CLASSIC Main.yaml"),
        "schema_version: \"1.2\"\nCLASSIC_Interface:\n  help_popup_main: OLD\n",
    );
    let err = super::load_help_popup_main_with_env(Some(bad_schema_dir.path()), env)
        .await
        .expect_err("schema 1.2 bundled should fail");
    assert!(matches!(
        err,
        super::MainYamlHelpError::Load(YamlLoadError::NoCompatibleSource { .. })
    ));
}

#[tokio::test]
#[serial]
async fn help_popup_main_loads_real_shipped_main_yaml() {
    clear_global_yaml_cache();
    let cache_root = tempdir().unwrap();
    let env_entries = platform_env(cache_root.path());
    let env = env_map(&env_entries);

    let bundled_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CLASSIC Data/databases");
    let help = super::load_help_popup_main_with_env(Some(&bundled_dir), env)
        .await
        .expect("shipped CLASSIC Main.yaml must provide help_popup_main");
    assert!(help.contains("SCAN CRASH LOGS"));
}
