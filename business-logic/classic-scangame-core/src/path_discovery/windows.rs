//! Windows registry path lookups for game installation and Documents folders.

use super::{DocsPathError, DocsPathResult, GamePathError, GamePathResult};
use std::path::PathBuf;
use winreg::RegKey;
use winreg::enums::*;

pub(crate) fn query_game_registry(
    game_name: &str,
    vr_suffix: &str,
    try_gog: bool,
) -> GamePathResult<PathBuf> {
    let registry_path =
        format!("SOFTWARE\\WOW6432Node\\Bethesda Softworks\\{game_name}{vr_suffix}");
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    if let Ok(path) = query_registry_path(&hklm, &registry_path, "installed path") {
        return Ok(path);
    }

    if try_gog && game_name == "Fallout4" {
        let gog_path = "SOFTWARE\\WOW6432Node\\GOG.com\\Games\\1998527297";
        if let Ok(path) = query_registry_path(&hklm, gog_path, "path") {
            return Ok(path);
        }
    }

    Err(GamePathError::RegistryNotFound)
}

pub(crate) fn get_documents_path() -> DocsPathResult<PathBuf> {
    let registry_path = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Shell Folders";
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    query_registry_path(&hkcu, registry_path, "Personal")
        .map_err(|e| DocsPathError::RegistryError(e.to_string()))
}

fn query_registry_path(hkey: &RegKey, path: &str, value_name: &str) -> GamePathResult<PathBuf> {
    let key = hkey
        .open_subkey_with_flags(path, KEY_READ)
        .map_err(|e| GamePathError::RegistryError(format!("Failed to open key '{path}': {e}")))?;

    let value: String = key.get_value(value_name).map_err(|e| {
        GamePathError::RegistryError(format!(
            "Failed to read value '{value_name}' from '{path}': {e}"
        ))
    })?;

    Ok(PathBuf::from(value))
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
