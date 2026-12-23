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
fn format_installation_root_not_found_bridge_renders_present_and_unavailable_paths() {
    assert_eq!(
        format_installation_root_not_found(
            "classic-cli",
            "C:/Tools/CLASSIC/bin",
            "C:/Users/player"
        ),
        "CLASSIC Data not found. Run classic-cli from the CLASSIC installation folder, or place it next to the CLASSIC Data folder.\n  Executable folder: C:/Tools/CLASSIC/bin\n  Working directory: C:/Users/player"
    );
    assert_eq!(
        format_installation_root_not_found("classic-cli", "", "C:/Users/player"),
        "CLASSIC Data not found. Run classic-cli from the CLASSIC installation folder, or place it next to the CLASSIC Data folder.\n  Executable folder: (unavailable)\n  Working directory: C:/Users/player"
    );
    assert_eq!(
        format_installation_root_not_found("classic-cli", "", ""),
        "CLASSIC Data not found. Run classic-cli from the CLASSIC installation folder, or place it next to the CLASSIC Data folder.\n  Executable folder: (unavailable)\n  Working directory: (unavailable)"
    );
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
