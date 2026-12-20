//! Linux Steam/Proton path lookups for documents discovery.

#![cfg_attr(target_os = "windows", allow(dead_code))]

use super::{DocsPathError, DocsPathResult};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn get_home_directory() -> DocsPathResult<PathBuf> {
    dirs::home_dir().ok_or(DocsPathError::NotFound)
}

pub(crate) fn parse_steam_library_vdf(game_steam_id: u32) -> DocsPathResult<PathBuf> {
    let home = get_home_directory()?;
    let vdf_path = home.join(".local/share/Steam/steamapps/libraryfolders.vdf");

    if !vdf_path.exists() {
        return Err(DocsPathError::SteamLibraryNotFound(vdf_path));
    }

    let content = fs::read_to_string(&vdf_path).map_err(DocsPathError::IoError)?;
    parse_vdf_content(&content, game_steam_id)
}

fn parse_vdf_content(content: &str, game_steam_id: u32) -> DocsPathResult<PathBuf> {
    let game_id_str = game_steam_id.to_string();
    let mut current_library_path: Option<String> = None;
    let mut in_apps_section = false;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with("\"path\"")
            && let Some(path) = extract_vdf_value(trimmed)
        {
            current_library_path = Some(path);
        }

        if trimmed.starts_with("\"apps\"") {
            in_apps_section = true;
            continue;
        }

        if in_apps_section && trimmed == "}" {
            in_apps_section = false;
            current_library_path = None;
            continue;
        }

        if in_apps_section
            && trimmed.starts_with(&format!("\"{game_id_str}\""))
            && let Some(path) = current_library_path
        {
            return Ok(PathBuf::from(path));
        }
    }

    Err(DocsPathError::GameNotInSteamLibrary(game_steam_id))
}

fn extract_vdf_value(line: &str) -> Option<String> {
    let parts: Vec<&str> = line.split('"').collect();
    if parts.len() >= 4 {
        Some(parts[3].to_string())
    } else {
        None
    }
}

pub(crate) fn construct_proton_docs_path(
    library_path: &Path,
    game_steam_id: u32,
    docs_name: &str,
) -> PathBuf {
    library_path
        .join("steamapps/compatdata")
        .join(game_steam_id.to_string())
        .join("pfx/drive_c/users/steamuser/My Documents")
        .join(docs_name)
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
