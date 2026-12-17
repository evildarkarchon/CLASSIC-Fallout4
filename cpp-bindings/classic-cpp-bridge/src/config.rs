//! Configuration bridge for CXX FFI.
//!
//! Exposes the `classic_config_core` entry points the CLI and GUI call:
//! Installation Root discovery, Game Local YAML path persistence, and
//! Installed YAML Data Help popup loading (`CLASSIC_Interface.help_popup_main`).
//! Full scan YAML Data loading stays Rust-only behind the scan-run and settings surfaces.

use classic_config_core::{
    load_installed_help_popup_main, locate_installation_root as core_locate_installation_root,
    persist_game_local_paths,
};
use classic_shared_core::get_runtime;
use std::path::Path;

/// Load trimmed `CLASSIC_Interface.help_popup_main` prose from Installed YAML Data
/// anchored at `installation_root`.
///
/// Delegates to `classic_config_core::load_installed_help_popup_main`, preserving
/// `Updated -> absent-only read-only Previous -> Bundled` precedence and Main semantic
/// validation with no CWD fallback. Failures are returned as formatted strings for the
/// CXX `Result` contract.
fn load_help_popup_main(installation_root: &str) -> Result<String, String> {
    load_installed_help_popup_main(Path::new(installation_root))
        .map(|help| help.text().to_string())
        .map_err(|error| format!("{error}"))
}

/// Locate the Installation Root through config's one shared candidate search.
///
/// An empty `executable_dir` or `working_dir` means that input is unavailable and
/// skips only the candidates derived from it. Returns the matching root verbatim
/// (built from the caller's input), or an empty string when no candidate holds
/// `CLASSIC Data`; the caller owns its "CLASSIC Data not found" message.
fn locate_installation_root(executable_dir: &str, working_dir: &str) -> String {
    // CXX strings cannot express an optional borrowed path, so an empty string is "absent".
    let executable_dir = (!executable_dir.is_empty()).then(|| Path::new(executable_dir));
    let working_dir = (!working_dir.is_empty()).then(|| Path::new(working_dir));
    core_locate_installation_root(executable_dir, working_dir)
        .map(|root| root.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Persist optional game and documents paths through the standalone Game Local writer.
///
/// Empty path strings mean "leave this key unchanged". Failures are returned as
/// strings for the existing CXX `Result` contract.
fn save_local_yaml_paths(
    local_yaml_path: &str,
    game_root: &str,
    docs_root: &str,
) -> Result<(), String> {
    // CXX strings cannot express optional borrowed paths, so empty values retain
    // the established adapter meaning of "do not update this field".
    let game_root = (!game_root.is_empty()).then(|| Path::new(game_root));
    let docs_root = (!docs_root.is_empty()).then(|| Path::new(docs_root));

    get_runtime()
        .block_on(persist_game_local_paths(
            Path::new(local_yaml_path),
            game_root,
            docs_root,
        ))
        .map_err(|e| format!("{e}"))
}

#[cxx::bridge(namespace = "classic::config")]
mod ffi {
    extern "Rust" {
        fn save_local_yaml_paths(
            local_yaml_path: &str,
            game_root: &str,
            docs_root: &str,
        ) -> Result<()>;

        /// Installation Root from the executable folder and working
        /// directory: the first of the six documented candidates that
        /// holds `CLASSIC Data`. Empty input = that input is unavailable;
        /// empty result = no Installation Root (no fallback).
        fn locate_installation_root(executable_dir: &str, working_dir: &str) -> String;

        /// Trimmed `CLASSIC_Interface.help_popup_main` prose from Installed YAML Data
        /// anchored at `installation_root` (`Updated -> absent-only read-only Previous
        /// -> Bundled` precedence with no CWD fallback).
        fn load_help_popup_main(installation_root: &str) -> Result<String>;
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
