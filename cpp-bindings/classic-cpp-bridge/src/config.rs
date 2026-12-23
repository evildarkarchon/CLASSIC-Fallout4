//! Configuration bridge for CXX FFI.
//!
//! Exposes the `classic_config_core` entry points the CLI and GUI call:
//! Installation Root discovery and Installed YAML Data Help popup loading
//! (`CLASSIC_Interface.help_popup_main`).
//! Full scan YAML Data loading stays Rust-only behind the scan-run and settings surfaces,
//! and Game Local Facts stay strictly read-only (ADR-0020).

use classic_config_core::{
    InstallationRootNotFound, load_installed_help_popup_main,
    locate_installation_root as core_locate_installation_root,
};
use std::path::{Path, PathBuf};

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
/// `CLASSIC Data`; callers format missing-root copy through
/// [`format_installation_root_not_found`].
fn locate_installation_root(executable_dir: &str, working_dir: &str) -> String {
    // CXX strings cannot express an optional borrowed path, so an empty string is "absent".
    let executable_dir = (!executable_dir.is_empty()).then(|| Path::new(executable_dir));
    let working_dir = (!working_dir.is_empty()).then(|| Path::new(working_dir));
    core_locate_installation_root(executable_dir, working_dir)
        .map(|root| root.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Formats the canonical "CLASSIC Data not found" message for `app_name` from the
/// executable folder and working directory.
///
/// Empty `executable_dir` or `working_dir` inputs denote unavailable process facts and
/// render as `(unavailable)`.
fn format_installation_root_not_found(
    app_name: &str,
    executable_dir: &str,
    working_dir: &str,
) -> String {
    let not_found = InstallationRootNotFound {
        executable_dir: (!executable_dir.is_empty()).then(|| PathBuf::from(executable_dir)),
        working_dir: (!working_dir.is_empty()).then(|| PathBuf::from(working_dir)),
    };
    not_found.format_for_app(app_name)
}

#[cxx::bridge(namespace = "classic::config")]
mod ffi {
    extern "Rust" {
        /// Installation Root from the executable folder and working
        /// directory: the first of the six documented candidates that
        /// holds `CLASSIC Data`. Empty input = that input is unavailable;
        /// empty result = no Installation Root (no fallback).
        fn locate_installation_root(executable_dir: &str, working_dir: &str) -> String;

        /// Canonical "CLASSIC Data not found" message for `app_name` naming both search
        /// starts. Empty `executable_dir` or `working_dir` renders as `(unavailable)`.
        fn format_installation_root_not_found(
            app_name: &str,
            executable_dir: &str,
            working_dir: &str,
        ) -> String;

        /// Trimmed `CLASSIC_Interface.help_popup_main` prose from Installed YAML Data
        /// anchored at `installation_root` (`Updated -> absent-only read-only Previous
        /// -> Bundled` precedence with no CWD fallback).
        fn load_help_popup_main(installation_root: &str) -> Result<String>;
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
