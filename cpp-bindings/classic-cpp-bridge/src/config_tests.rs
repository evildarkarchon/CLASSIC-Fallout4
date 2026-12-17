use super::*;
use serial_test::serial;
use std::ffi::{OsStr, OsString};
use tempfile::tempdir;

struct EnvVarGuard {
    key: &'static str,
    previous: Option<OsString>,
}

impl EnvVarGuard {
    fn set(key: &'static str, value: impl AsRef<OsStr>) -> Self {
        let previous = std::env::var_os(key);
        // SAFETY: tests using this guard are marked `#[serial]` and read these
        // environment variables synchronously before the guard drops.
        unsafe { std::env::set_var(key, value) };
        Self { key, previous }
    }
}

impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        // SAFETY: see `EnvVarGuard::set`.
        unsafe {
            match &self.previous {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }
}

#[test]
fn test_save_local_yaml_paths_creates_file() {
    let temp = tempdir().expect("failed to create temp dir");
    let local_yaml_path = temp
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Fallout4 Local.yaml");

    save_local_yaml_paths(
        &local_yaml_path.to_string_lossy(),
        "C:/Games/Fallout4",
        "C:/Users/Test/Documents/My Games/Fallout4",
    )
    .expect("save_local_yaml_paths should succeed");

    let yaml = classic_shared_core::yaml::YamlOperations::new()
        .load_yaml_file(&local_yaml_path)
        .expect("load local yaml");
    assert_eq!(
        yaml["Game_Info"]["Root_Folder_Game"].as_str(),
        Some("C:/Games/Fallout4")
    );
    assert_eq!(
        yaml["Game_Info"]["Root_Folder_Docs"].as_str(),
        Some("C:/Users/Test/Documents/My Games/Fallout4")
    );
}

#[test]
fn test_save_local_yaml_paths_preserves_empty_adapter_field() {
    let temp = tempdir().expect("failed to create temp dir");
    let local_yaml_path = temp
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Fallout4 Local.yaml");

    std::fs::create_dir_all(local_yaml_path.parent().expect("local YAML parent"))
        .expect("create local YAML parent");
    std::fs::write(
        &local_yaml_path,
        concat!(
            "Game_Info:\n",
            "  Root_Folder_Docs: C:/Users/Test/Documents/Existing\n",
            "  Docs_Folder_XSE: C:/Users/Test/Documents/Existing/F4SE\n",
        ),
    )
    .expect("seed local YAML");

    save_local_yaml_paths(&local_yaml_path.to_string_lossy(), "D:/Games/Fallout4", "")
        .expect("save_local_yaml_paths should preserve an unset docs path");

    let yaml = classic_shared_core::yaml::YamlOperations::new()
        .load_yaml_file(&local_yaml_path)
        .expect("load local YAML");
    assert_eq!(
        yaml["Game_Info"]["Root_Folder_Game"].as_str(),
        Some("D:/Games/Fallout4")
    );
    assert_eq!(
        yaml["Game_Info"]["Root_Folder_Docs"].as_str(),
        Some("C:/Users/Test/Documents/Existing")
    );
    assert_eq!(
        yaml["Game_Info"]["Docs_Folder_XSE"].as_str(),
        Some("C:/Users/Test/Documents/Existing/F4SE")
    );
}

#[test]
/// Empty strings stand for an absent input and for "no Installation Root" at the CXX boundary.
fn installation_root_bridge_uses_empty_strings_for_absent_inputs_and_no_match() {
    let layout = tempdir().unwrap();
    let executable_dir = layout.path().join("build").join("bin");
    let working_dir = layout.path().join("work");
    std::fs::create_dir_all(&executable_dir).unwrap();
    std::fs::create_dir_all(&working_dir).unwrap();
    let executable = executable_dir.to_str().unwrap();
    let working = working_dir.to_str().unwrap();

    assert_eq!(locate_installation_root(executable, working), "");

    // The grandparent (a development build output folder's repository root) is candidate 4.
    std::fs::create_dir(layout.path().join("CLASSIC Data")).unwrap();
    assert_eq!(
        locate_installation_root(executable, working),
        layout.path().to_str().unwrap()
    );

    // An empty executable folder skips every executable-derived candidate.
    assert_eq!(locate_installation_root("", working), "");

    std::fs::create_dir(working_dir.join("CLASSIC Data")).unwrap();
    assert_eq!(locate_installation_root("", working), working);
}

#[test]
#[serial]
fn load_help_popup_main_returns_trimmed_prose_for_valid_installation_root() {
    let cache_root = tempdir().expect("create isolated cache root");
    let _local_app_data = EnvVarGuard::set("LOCALAPPDATA", cache_root.path());
    let _xdg_cache_home = EnvVarGuard::set("XDG_CACHE_HOME", cache_root.path());

    let install_root = tempdir().expect("create installation root");
    let databases_dir = install_root.path().join("CLASSIC Data").join("databases");
    std::fs::create_dir_all(&databases_dir).expect("create databases dir");
    std::fs::write(
        databases_dir.join("CLASSIC Main.yaml"),
        concat!(
            "schema_version: \"2.2\"\n",
            "CLASSIC_Info:\n",
            "  version: v9.2.0\n",
            "CLASSIC_Interface:\n",
            "  help_popup_main: \"  Line one\\n  Line two  \\n\"\n",
        ),
    )
    .expect("write CLASSIC Main.yaml");

    let text = load_help_popup_main(install_root.path().to_str().expect("utf8 root"))
        .expect("load_help_popup_main should succeed for valid Installation Root");
    assert_eq!(text, "Line one\n  Line two");
}

#[test]
#[serial]
fn load_help_popup_main_errors_on_empty_or_missing_installation_root() {
    let cache_root = tempdir().expect("create isolated cache root");
    let _local_app_data = EnvVarGuard::set("LOCALAPPDATA", cache_root.path());
    let _xdg_cache_home = EnvVarGuard::set("XDG_CACHE_HOME", cache_root.path());

    let empty_err =
        load_help_popup_main("").expect_err("empty Installation Root should return an error");
    assert!(
        !empty_err.is_empty(),
        "empty Installation Root error should carry diagnostic text"
    );

    let missing_root = tempdir().expect("create empty installation root");
    let missing_err = load_help_popup_main(missing_root.path().to_str().expect("utf8 root"))
        .expect_err("missing CLASSIC Main.yaml should return an error");
    assert!(
        !missing_err.is_empty(),
        "missing Installation Root error should carry diagnostic text"
    );
}
