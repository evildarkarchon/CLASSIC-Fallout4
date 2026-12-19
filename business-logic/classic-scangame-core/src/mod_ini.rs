//! Fallible FCX Mode mod-INI configuration issue checks (ADR-0020).
//!
//! Hides `ConfigFileCache` and mod-INI traversal internals behind one fallible
//! interface [`check_fcx_config_issues`] that propagates root-access failures
//! and read/parse errors on inspected mod `.ini` files instead of silently
//! swallowing them.

use std::path::{Path, PathBuf};

use classic_shared_core::GameId;
use thiserror::Error;

use crate::config_cache::ConfigFileCache;
use crate::ini::{ConfigIssue, IssueSeverity};

/// Errors returned by [`check_fcx_config_issues`].
#[derive(Debug, Error)]
pub enum FcxConfigError {
    /// The supplied game root directory does not exist.
    #[error("Game root directory not found: {}", .0.display())]
    GameRootNotFound(PathBuf),

    /// The supplied game root exists but cannot be opened as a directory.
    #[error("Failed to access game root directory {}: {source}", path.display())]
    GameRootAccess {
        /// Game root path that could not be accessed.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },

    /// A targeted mod INI file could not be read from disk.
    #[error("Failed to read mod INI file {}: {source}", path.display())]
    ReadFile {
        /// Mod INI path that failed to read.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },

    /// A targeted mod INI file could not be parsed.
    #[error("Failed to parse mod INI file {}: {message}", path.display())]
    ParseIni {
        /// Mod INI path that failed to parse.
        path: PathBuf,
        /// Parser diagnostic message.
        message: String,
    },
}

/// Checks FCX Mode mod-INI configuration issues under `game_root` for `game`.
///
/// Validates `game_root` existence and readability up front, inspects the known
/// mod `.ini` files for `game` (`espexplorer.ini`, `epo.ini`, `f4ee.ini`, and
/// `highfpsphysicsfix.ini` for Fallout 4 / Fallout 4 VR), and propagates real
/// root-access, read, and parse failures on inspected mod `.ini` files as
/// [`FcxConfigError`].
///
/// # Errors
///
/// Returns [`FcxConfigError`] if `game_root` is missing or unreadable, or if a
/// discovered target mod `.ini` file fails to read or parse.
pub fn check_fcx_config_issues(
    game_root: &Path,
    game: GameId,
) -> Result<Vec<ConfigIssue>, FcxConfigError> {
    let mut cache = ConfigFileCache::new(game_root)?;
    if !matches!(game, GameId::Fallout4 | GameId::Fallout4VR) {
        return Ok(Vec::new());
    }
    detect_fallout4_mod_issues(&mut cache)
}

fn detect_fallout4_mod_issues(
    cache: &mut ConfigFileCache,
) -> Result<Vec<ConfigIssue>, FcxConfigError> {
    let mut issues = Vec::new();

    // ESPExplorer hotkey check
    if cache.contains("espexplorer.ini")
        && let Some(issue) = cache.detect_issue(
            "espexplorer.ini",
            "General",
            "HotKey",
            "0x79",
            "Hotkey is commented out and won't work. Change to hex code 0x79 for F10.",
            |val| val.contains("; F10"),
            IssueSeverity::Warning,
        )?
    {
        issues.push(issue);
    }

    // EPO particle count check
    if cache.contains("epo.ini")
        && let Some(issue) = cache.detect_issue(
            "epo.ini",
            "Particles",
            "iMaxDesired",
            "5000",
            "High particle count can cause performance issues and crashes.",
            |val| val.trim().parse::<i64>().is_ok_and(|v| v > 5000),
            IssueSeverity::Warning,
        )?
    {
        issues.push(issue);
    }

    // F4EE settings checks
    if cache.contains("f4ee.ini") {
        if let Some(issue) = cache.detect_issue(
            "f4ee.ini",
            "CharGen",
            "bUnlockHeadParts",
            "1",
            "Head parts are locked. Set to 1 to unlock all head parts.",
            |val| val.trim() == "0",
            IssueSeverity::Warning,
        )? {
            issues.push(issue);
        }

        if let Some(issue) = cache.detect_issue(
            "f4ee.ini",
            "CharGen",
            "bUnlockTints",
            "1",
            "Face tints are locked. Set to 1 to unlock all face tints.",
            |val| val.trim() == "0",
            IssueSeverity::Warning,
        )? {
            issues.push(issue);
        }
    }

    // High FPS Physics Fix loading screen FPS check
    if cache.contains("highfpsphysicsfix.ini")
        && let Some(issue) = cache.detect_issue(
            "highfpsphysicsfix.ini",
            "Limiter",
            "LoadingScreenFPS",
            "600.0",
            "Loading screen FPS is too low. Increase to 600.0 to prevent physics issues.",
            |val| val.trim().parse::<f64>().is_ok_and(|v| v < 600.0),
            IssueSeverity::Warning,
        )?
    {
        issues.push(issue);
    }

    Ok(issues)
}

#[cfg(test)]
#[path = "mod_ini_tests.rs"]
mod tests;
