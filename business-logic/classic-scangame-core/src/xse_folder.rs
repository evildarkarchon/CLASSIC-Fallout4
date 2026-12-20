//! XSE Folder and XSE log resolution from an installation's recorded Game
//! Local facts and Installed YAML Data Version Registry.
//!
//! Reads **Game Local Facts** directly from `classic-config-core` and derives
//! the XSE Folder and XSE log path against the active **Version Registry**
//! without an intermediate translation struct. Setup, Crash Log collection
//! (`classic-scanlog-core`), and Crash Log Scan Launch all resolve through here.

use crate::path_discovery::DocsPathFinder;
use crate::xse::{XseLogError, xse_folder_name};
use classic_config_core::{
    GameLocalFacts, load_installed_version_registry_or_embedded, read_game_local_facts,
};
use classic_version_registry_core::{VersionInfo, VersionRegistry};
use std::path::{Path, PathBuf};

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
    let version_registry = load_installed_version_registry_or_embedded(installation_root);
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
    resolve_xse_folder_from_facts(
        &facts,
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
/// Fallout 4 VR gets its own `f4sevr.log`. Returns `Ok(None)` when no folder
/// resolves or the folder or log is missing; the Game Local document read stays
/// fail-soft.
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
    let version_registry = load_installed_version_registry_or_embedded(installation_root);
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
    resolve_xse_log_from_facts(
        &facts,
        game,
        selected_game_version,
        configured_docs_root,
        version_registry,
    )
}

fn resolve_xse_folder_from_facts(
    game_local: &GameLocalFacts,
    game: &str,
    selected_game_version: &str,
    configured_docs_root: Option<&Path>,
    version_registry: &VersionRegistry,
) -> Option<PathBuf> {
    let version_info = version_registry.resolve_version_info(game, selected_game_version);
    xse_folder_for_version(game_local, configured_docs_root, version_info)
}

fn resolve_xse_log_from_facts(
    game_local: &GameLocalFacts,
    game: &str,
    selected_game_version: &str,
    configured_docs_root: Option<&Path>,
    version_registry: &VersionRegistry,
) -> Result<Option<PathBuf>, XseLogError> {
    let version_info = version_registry.resolve_version_info(game, selected_game_version);
    let Some(folder) = xse_folder_for_version(game_local, configured_docs_root, version_info)
    else {
        return Ok(None);
    };
    let Some(log_name) = version_info
        .and_then(|info| info.xse.as_ref())
        .and_then(|xse| xse_log_file_name(&xse.acronym))
    else {
        return Ok(None);
    };
    probe_xse_log(folder.join(log_name))
}

fn xse_log_file_name(acronym: &str) -> Option<String> {
    let acronym = acronym.trim();
    (!acronym.is_empty()).then(|| format!("{}.log", acronym.to_ascii_lowercase()))
}

fn probe_xse_log(path: PathBuf) -> Result<Option<PathBuf>, XseLogError> {
    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() => Ok(Some(path)),
        Ok(_) => Ok(None),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(source) => Err(XseLogError::Inspect { path, source }),
    }
}

fn xse_folder_for_version(
    game_local: &GameLocalFacts,
    configured_docs_root: Option<&Path>,
    version_info: Option<&VersionInfo>,
) -> Option<PathBuf> {
    if let Some(path) = game_local
        .docs_folder_xse
        .as_deref()
        .and_then(non_empty_path)
    {
        return Some(path.to_path_buf());
    }

    if let Some(docs_root) = game_local
        .root_folder_docs
        .as_deref()
        .and_then(non_empty_path)
        && let Some(path) = xse_folder_from_docs_root(docs_root, version_info)
    {
        return Some(path);
    }

    if let Some(docs_root) = configured_docs_root.and_then(non_empty_path)
        && let Some(path) = xse_folder_from_docs_root(docs_root, version_info)
    {
        return Some(path);
    }

    discover_xse_folder(version_info)
}

fn non_empty_path(path: &Path) -> Option<&Path> {
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

fn xse_folder_from_docs_root(
    docs_root: &Path,
    version_info: Option<&VersionInfo>,
) -> Option<PathBuf> {
    let folder = version_info
        .and_then(|info| info.xse.as_ref())
        .map(|xse| xse_folder_name(&xse.acronym))
        .filter(|acronym| !acronym.is_empty())?;

    Some(docs_root.join(folder))
}

fn docs_relative_path(docs_name: &str) -> String {
    // DocsPathFinder joins this string on Unix/Proton too, where backslash is a literal.
    format!("My Games/{docs_name}")
}

fn discover_xse_folder(version_info: Option<&VersionInfo>) -> Option<PathBuf> {
    let info = version_info?;
    if info.docs_name.trim().is_empty() {
        return None;
    }

    let relative_docs = docs_relative_path(&info.docs_name);
    let mut finder = DocsPathFinder::new(relative_docs);
    if info.steam_id != 0 {
        finder = finder.with_steam_app_id(info.steam_id);
    }

    let docs_root = finder.find_docs_path(None).ok()?;
    xse_folder_from_docs_root(&docs_root, Some(info))
}

#[cfg(test)]
#[path = "xse_folder_tests.rs"]
mod tests;
