//! TUI adapter paths for the shared canonical User Settings store.

use std::path::{Path, PathBuf};

pub use classic_config_core::InstallationRootNotFound;
use directories::ProjectDirs;

/// Formats the canonical "CLASSIC Data not found" message for `classic-tui`.
pub fn format_installation_root_not_found(not_found: &InstallationRootNotFound) -> String {
    not_found.format_for_app("classic-tui")
}

/// Locates the Installation Root used by every canonical User Settings operation.
///
/// The TUI resolves User Settings, YAML Data and Crash Logs relative to this one root, so a run
/// never splits across installations. The search itself is config's shared locator, fed with this
/// process's executable folder and working directory, so the TUI agrees with the GUI and
/// update-core and still finds the repository root from a `target/<profile>` build output folder.
///
/// # Errors
///
/// Returns [`InstallationRootNotFound`] when no candidate holds `CLASSIC Data`. There is
/// deliberately no fallback folder: opening settings somewhere else would silently create a
/// second, empty installation.
pub fn locate_installation_root() -> Result<PathBuf, InstallationRootNotFound> {
    let executable_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let working_dir = std::env::current_dir().ok();

    classic_config_core::locate_installation_root(executable_dir.as_deref(), working_dir.as_deref())
        .ok_or(InstallationRootNotFound {
            executable_dir,
            working_dir,
        })
}

/// Returns the former TUI-only remembered-state path, when the platform exposes one.
///
/// This path is an import source only. Production reads and saves always use the shared
/// `CLASSIC Settings.yaml` store owned by `classic-user-settings-core`.
pub fn legacy_tui_state_file_path() -> Option<PathBuf> {
    ProjectDirs::from("com", "classic", "classic-tui")
        .map(|dirs| dirs.config_dir().join("state.json"))
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
