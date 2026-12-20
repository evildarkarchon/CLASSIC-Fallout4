//! Game installation path detection and executable-path normalization.

use super::{GamePathError, GamePathResult};
use classic_shared_core::path_core::validate_is_directory;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[cfg(target_os = "windows")]
use super::windows::query_game_registry;

/// Game path finder with multi-strategy detection:
/// cached path -> Windows registry -> XSE log plugin-directory line.
pub(crate) struct GamePathFinder {
    game_exe: String,
    xse_loader: Option<String>,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    game_name: String,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    is_vr: bool,
}

impl GamePathFinder {
    pub(crate) fn new<S1, S2, S3>(
        game_exe: S1,
        xse_loader: Option<S2>,
        game_name: S3,
        is_vr: bool,
    ) -> Self
    where
        S1: Into<String>,
        S2: Into<String>,
        S3: Into<String>,
    {
        Self {
            game_exe: game_exe.into(),
            xse_loader: xse_loader.map(Into::into),
            game_name: game_name.into(),
            is_vr,
        }
    }

    pub(crate) fn find_game_path(
        &self,
        cached_path: Option<&Path>,
        xse_log_path: Option<&Path>,
    ) -> GamePathResult<PathBuf> {
        // Strategy 1: Try cached path
        if let Some(path) = cached_path
            && self.validate_game_path(path).is_ok()
        {
            return Ok(path.to_path_buf());
        }

        // Strategy 2: Try registry (Windows only)
        #[cfg(target_os = "windows")]
        {
            if let Ok(path) = self.find_via_registry() {
                return Ok(path);
            }
        }

        // Strategy 3: Try XSE log parsing
        if let Some(log_path) = xse_log_path
            && let Ok(path) = self.find_via_xse_log(log_path)
        {
            return Ok(path);
        }

        Err(GamePathError::NotFound)
    }

    #[cfg(target_os = "windows")]
    fn find_via_registry(&self) -> GamePathResult<PathBuf> {
        let vr_suffix = if self.is_vr { " VR" } else { "" };
        let try_gog = self.game_name == "Fallout4";

        let path = query_game_registry(&self.game_name, vr_suffix, try_gog)?;
        self.validate_game_path(&path)?;
        Ok(path)
    }

    pub(crate) fn find_via_xse_log(&self, log_path: &Path) -> GamePathResult<PathBuf> {
        let game_path = parse_xse_log(log_path)?;
        self.validate_game_path(&game_path)?;
        Ok(game_path)
    }

    pub(crate) fn validate_game_path(&self, path: &Path) -> GamePathResult<()> {
        validate_is_directory(path).map_err(|e| GamePathError::ValidationFailed(e.to_string()))?;

        let mut required_files = vec![self.game_exe.as_str()];
        if let Some(ref loader) = self.xse_loader {
            required_files.push(loader.as_str());
        }

        for file_name in required_files {
            if !path.join(file_name).exists() {
                return Err(GamePathError::ValidationFailed(format!(
                    "Required file '{file_name}' not found in path: {}",
                    path.display()
                )));
            }
        }

        Ok(())
    }
}

/// Parse an XSE log file to extract the game installation directory from its
/// `plugin directory = ...` line.
pub(crate) fn parse_xse_log(log_path: &Path) -> GamePathResult<PathBuf> {
    if !log_path.exists() {
        return Err(GamePathError::XseLogNotFound(log_path.to_path_buf()));
    }

    let content = fs::read_to_string(log_path).map_err(|e| GamePathError::XseLogReadError {
        path: log_path.to_path_buf(),
        source: e,
    })?;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("plugin directory = ") || trimmed.starts_with("plugin directory=") {
            let Some(pos) = trimmed.find('=') else {
                continue;
            };
            let path_str = trimmed[pos + 1..].trim().trim_matches('"');
            let mut path = PathBuf::from(path_str);

            // Go up from Plugins -> F4SE -> Data -> Game Root
            for _ in 0..3 {
                if !path.pop() {
                    return Err(GamePathError::XseLogParseError(
                        "Could not extract game root from plugin directory path".to_string(),
                    ));
                }
            }

            return Ok(path);
        }
    }

    Err(GamePathError::XseLogParseError(
        "Could not find 'plugin directory' line in XSE log".to_string(),
    ))
}

/// Normalize a saved game executable path against the selected game root.
///
/// - When `game_root` is `None`, returns `saved_exe` unchanged.
/// - When `game_root` is `Some(root)`, preserves `saved_exe` only if it is an
///   existing file (`is_file()`) whose parent directory matches `root` (via
///   canonicalization when both directories canonicalize, falling back to
///   case-insensitive, separator-agnostic lexical comparison).
/// - Otherwise returns `Some(root.join(fallback_exe_name))`.
#[must_use]
pub fn normalize_game_executable_path(
    saved_exe: Option<&Path>,
    game_root: Option<&Path>,
    fallback_exe_name: &str,
) -> Option<PathBuf> {
    let Some(game_root) = game_root else {
        return saved_exe.map(Path::to_path_buf);
    };

    if let Some(saved_exe) = saved_exe
        && saved_exe.is_file()
        && saved_exe
            .parent()
            .is_some_and(|parent| folders_match(parent, game_root))
    {
        return Some(saved_exe.to_path_buf());
    }

    Some(game_root.join(fallback_exe_name))
}

fn folders_match(left: &Path, right: &Path) -> bool {
    if let (Ok(left_canon), Ok(right_canon)) = (left.canonicalize(), right.canonicalize()) {
        return left_canon == right_canon;
    }

    lexical_folder_parts(left) == lexical_folder_parts(right)
}

fn lexical_folder_parts(path: &Path) -> Vec<String> {
    let mut parts: Vec<(bool, String)> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(parts.last(), Some((true, _))) {
                    parts.pop();
                } else {
                    parts.push((false, "..".to_string()));
                }
            }
            Component::Normal(segment) => {
                parts.push((true, segment.to_string_lossy().to_lowercase()));
            }
            other => {
                parts.push((false, other.as_os_str().to_string_lossy().to_lowercase()));
            }
        }
    }

    parts.into_iter().map(|(_, part)| part).collect()
}

#[cfg(test)]
#[path = "game_path_tests.rs"]
mod tests;
