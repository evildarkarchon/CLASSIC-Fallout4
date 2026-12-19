//! XSE Folder and XSE log resolution from an installation's recorded Game
//! Local facts and Installed YAML Data Version Registry.
//!
//! `classic-xse-core` owns XSE Folder derivation but must not depend on
//! `classic-config-core`, which owns the Game Local document and Installed YAML
//! Data selection. This module is the composing caller: it reads the facts and
//! Version Registry through config and hands XSE the plain paths and registry.
//! Setup, Crash Log collection (`classic-scanlog-core`), and Crash Log Scan
//! Launch all resolve through here.

use classic_config_core::{GameLocalFacts, load_installed_version_registry, read_game_local_facts};
use classic_version_registry_core::VersionRegistry;
use classic_xse_core::{
    XseGameLocalFacts, XseLogError, resolve_xse_folder_from_game_local_facts,
    resolve_xse_log_from_game_local_facts,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Load the installation's `VersionRegistry` from Installed YAML Data, falling
/// back fail-soft to [`VersionRegistry::embedded_arc`] (and logging a warning)
/// when no usable installed Main YAML Data is available.
#[must_use]
pub(crate) fn load_version_registry_or_embedded(installation_root: &Path) -> Arc<VersionRegistry> {
    match load_installed_version_registry(installation_root) {
        Ok(loaded) => loaded.into_registry(),
        Err(error) => {
            log::warn!(
                "Falling back to embedded Version Registry defaults for installation root {}: {error}",
                installation_root.display()
            );
            VersionRegistry::embedded_arc()
        }
    }
}

/// Resolve the XSE Folder for `game` from the installation at `installation_root`.
///
/// Reads **Game Local Facts** from `<installation_root>/CLASSIC Data` and loads
/// the installation's **Version Registry** from Installed YAML Data (falling
/// back fail-soft to compile-time embedded defaults when no usable Main YAML
/// Data exists on disk).
///
/// Precedence is the explicit `Game_Info.Docs_Folder_XSE`, then the folder
/// derived from `Game_Info.Root_Folder_Docs`, then the folder derived from
/// `configured_docs_root`, then platform documents discovery. Fail-soft: a
/// missing, malformed, or blank Game Local document only drops its facts, and
/// `None` means "no XSE Folder" rather than an error.
#[must_use]
pub fn resolve_xse_folder_for_scan(
    installation_root: impl AsRef<Path>,
    game: &str,
    selected_game_version: &str,
    configured_docs_root: Option<&Path>,
) -> Option<PathBuf> {
    let installation_root = installation_root.as_ref();
    let version_registry = load_version_registry_or_embedded(installation_root);
    resolve_xse_folder_for_scan_with_registry(
        installation_root,
        game,
        selected_game_version,
        configured_docs_root,
        &version_registry,
    )
}

/// Resolve the XSE Folder for `game` from the installation at `installation_root`
/// using an already-loaded [`VersionRegistry`].
///
/// Derives `<installation_root>/CLASSIC Data` internally for **Game Local Facts**
/// and avoids re-reading Installed YAML Data when the caller already holds a
/// snapshot or preloaded registry.
#[must_use]
pub fn resolve_xse_folder_for_scan_with_registry(
    installation_root: impl AsRef<Path>,
    game: &str,
    selected_game_version: &str,
    configured_docs_root: Option<&Path>,
    version_registry: &VersionRegistry,
) -> Option<PathBuf> {
    let yaml_dir_data = installation_root.as_ref().join("CLASSIC Data");
    let facts = read_game_local_facts(&yaml_dir_data, game);
    resolve_xse_folder_from_game_local_facts(
        &xse_game_local_facts(facts),
        game,
        selected_game_version,
        configured_docs_root,
        version_registry,
    )
}

/// Locate the XSE log for `game` and `selected_game_version` from the
/// installation at `installation_root`.
///
/// Reads **Game Local Facts** from `<installation_root>/CLASSIC Data` and loads
/// the installation's **Version Registry** from Installed YAML Data (falling
/// back fail-soft to compile-time embedded defaults when no usable Main YAML
/// Data exists on disk).
///
/// The log is looked for only in the XSE Folder [`resolve_xse_folder_for_scan`]
/// selects, under the selected version's Version Registry XSE log name, so
/// Fallout 4 VR gets its own `f4sevr.log`. See
/// [`classic_xse_core::resolve_xse_log_from_game_local_facts`] for the naming
/// and absence rules. Returns `Ok(None)` when no folder resolves or the folder
/// or log is missing; the Game Local document read stays fail-soft.
///
/// # Errors
///
/// Returns [`XseLogError::Inspect`] when the candidate log cannot be inspected
/// for a reason other than absence.
pub fn resolve_xse_log_for_scan(
    installation_root: impl AsRef<Path>,
    game: &str,
    selected_game_version: &str,
    configured_docs_root: Option<&Path>,
) -> Result<Option<PathBuf>, XseLogError> {
    let installation_root = installation_root.as_ref();
    let version_registry = load_version_registry_or_embedded(installation_root);
    resolve_xse_log_for_scan_with_registry(
        installation_root,
        game,
        selected_game_version,
        configured_docs_root,
        &version_registry,
    )
}

/// Locate the XSE log for `game` and `selected_game_version` from the
/// installation at `installation_root` using an already-loaded [`VersionRegistry`].
///
/// Derives `<installation_root>/CLASSIC Data` internally for **Game Local Facts**
/// and avoids re-reading Installed YAML Data when the caller already holds a
/// snapshot or preloaded registry.
///
/// # Errors
///
/// Returns [`XseLogError::Inspect`] when the candidate log cannot be inspected
/// for a reason other than absence.
pub fn resolve_xse_log_for_scan_with_registry(
    installation_root: impl AsRef<Path>,
    game: &str,
    selected_game_version: &str,
    configured_docs_root: Option<&Path>,
    version_registry: &VersionRegistry,
) -> Result<Option<PathBuf>, XseLogError> {
    let yaml_dir_data = installation_root.as_ref().join("CLASSIC Data");
    let facts = read_game_local_facts(&yaml_dir_data, game);
    resolve_xse_log_from_game_local_facts(
        &xse_game_local_facts(facts),
        game,
        selected_game_version,
        configured_docs_root,
        version_registry,
    )
}

/// Narrow config's Game Local facts to the two folders XSE consumes; the
/// game folder is irrelevant to XSE Folder resolution.
fn xse_game_local_facts(facts: GameLocalFacts) -> XseGameLocalFacts {
    XseGameLocalFacts {
        docs_folder_xse: facts.docs_folder_xse,
        root_folder_docs: facts.root_folder_docs,
    }
}

#[cfg(test)]
#[path = "xse_folder_tests.rs"]
mod tests;
