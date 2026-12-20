//! Internal game and documents path discovery plus game-executable normalization.
//!
//! Absorbed from the retired `classic-path-core` crate so Game Setup Intake,
//! XSE Folder discovery, and Crash Log Scan Launch share one domain owner
//! without a separate single-caller path crate.

pub(crate) mod docs_path;
pub(crate) mod game_path;
pub(crate) mod linux;
#[cfg(target_os = "windows")]
pub(crate) mod windows;

pub(crate) use docs_path::DocsPathFinder;
pub(crate) use game_path::GamePathFinder;
pub use game_path::normalize_game_executable_path;

use classic_shared_core::path_core::PathError;
use std::path::PathBuf;
use thiserror::Error;

/// Internal errors reported by game installation path discovery.
#[derive(Error, Debug)]
pub(crate) enum GamePathError {
    /// Game not found by any detection method.
    #[error("Game installation not found via any detection method")]
    NotFound,

    /// Game not found in Windows registry.
    #[cfg(target_os = "windows")]
    #[error("Game installation not found in Windows registry")]
    RegistryNotFound,

    /// Registry query failed.
    #[cfg(target_os = "windows")]
    #[error("Failed to query Windows registry: {0}")]
    RegistryError(String),

    /// XSE log file not found.
    #[error("XSE log file not found: {0}")]
    XseLogNotFound(PathBuf),

    /// Failed to read XSE log file.
    #[error("Failed to read XSE log file '{path}': {source}")]
    XseLogReadError {
        path: PathBuf,
        source: std::io::Error,
    },

    /// Failed to parse XSE log file.
    #[error("Failed to parse XSE log: {0}")]
    XseLogParseError(String),

    /// Game path validation failed.
    #[error("Game path validation failed: {0}")]
    ValidationFailed(String),
}

/// Internal errors reported by documents folder discovery.
#[derive(Error, Debug)]
pub(crate) enum DocsPathError {
    /// Documents folder not found via any detection method.
    #[error("Documents folder not found")]
    NotFound,

    /// Windows registry query failed.
    #[cfg(target_os = "windows")]
    #[error("Failed to query Windows registry for documents path: {0}")]
    RegistryError(String),

    /// Steam library VDF file not found.
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    #[error("Steam library VDF file not found: {0}")]
    SteamLibraryNotFound(PathBuf),

    /// Game not found in Steam library.
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    #[error("Game (Steam ID: {0}) not found in Steam library")]
    GameNotInSteamLibrary(u32),

    /// General path error.
    #[error(transparent)]
    PathError(#[from] PathError),

    /// I/O error.
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    #[error(transparent)]
    IoError(#[from] std::io::Error),
}

pub(crate) type GamePathResult<T> = Result<T, GamePathError>;
pub(crate) type DocsPathResult<T> = Result<T, DocsPathError>;
