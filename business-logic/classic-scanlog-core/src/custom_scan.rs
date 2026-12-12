//! Custom-scan folder policy.
//!
//! The custom-scan folder is an extra Crash Log discovery root, so the rule
//! for which folders a user may point it at belongs to the Crash Log Scan Run
//! owner. This module decides restricted-path rejection and custom-scan path
//! validation, and composes path core's Game/Documents settings checks with
//! that policy for the combined settings-path check.
//!
//! The policy moved here from `classic-path-core` (#254 follow-up); path core
//! keeps only Game and Documents path behavior and does not re-export these
//! functions. Failures keep path core's typed
//! [`ValidationError`](classic_path_core::ValidationError) values — including
//! `RestrictedPath` and its message — so every binding error projection stays
//! the same.

use crate::simplified_logs::is_inside_simplified_logs;
use classic_path_core::{ValidationError, ValidationResult, validate_game_and_documents_paths};
use classic_shared_core::path_core::validate_is_directory;
use std::path::Path;

/// Typed rejection returned by [`validate_custom_scan_folder`] at frontend input and
/// Settings-save boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CustomScanFolderError {
    /// The supplied path is relative rather than absolute.
    #[error("Custom Scan Folder must be an absolute path")]
    NotAbsolute,
    /// The supplied path does not exist on disk.
    #[error("Custom Scan Folder does not exist")]
    NotFound,
    /// The supplied path exists on disk but is not a directory.
    #[error("Custom Scan Folder is not a directory")]
    NotADirectory,
    /// The supplied path sits inside a restricted system or root location.
    #[error("Path is restricted for custom scans")]
    RestrictedPath,
    /// The supplied path is or sits inside `<Installation Root>/Crash Logs`.
    #[error("Custom Scan Folder cannot be inside Crash Logs")]
    InsideCrashLogs,
    /// The supplied path is or sits inside `<Installation Root>/Simplified Logs`.
    #[error("Custom Scan Folder cannot be inside Simplified Logs")]
    InsideSimplifiedLogs,
}

/// Validates a Custom Scan Folder for frontend input and Settings-save boundaries.
///
/// Rejects relative paths, missing paths, non-directory paths, paths inside the
/// installation's `Crash Logs` or `Simplified Logs` folders, and restricted system or root
/// locations. Launch-time ADR-0009 semantics in `classic-scan-launch` are untouched.
///
/// # Errors
///
/// Returns a typed [`CustomScanFolderError`] describing why the folder cannot be used.
pub fn validate_custom_scan_folder(
    installation_root: &Path,
    path: &Path,
) -> Result<(), CustomScanFolderError> {
    if !path.is_absolute() {
        return Err(CustomScanFolderError::NotAbsolute);
    }
    if !path.exists() {
        return Err(CustomScanFolderError::NotFound);
    }
    if !path.is_dir() {
        return Err(CustomScanFolderError::NotADirectory);
    }
    if is_inside_crash_logs(installation_root, path) {
        return Err(CustomScanFolderError::InsideCrashLogs);
    }
    if is_inside_simplified_logs(installation_root, path) {
        return Err(CustomScanFolderError::InsideSimplifiedLogs);
    }
    if is_restricted_path(path) {
        return Err(CustomScanFolderError::RestrictedPath);
    }
    Ok(())
}

/// Returns whether `path` is `<installation_root>/Crash Logs` or sits inside it.
///
/// Both paths are canonicalized before comparison so letter case, forward/back slashes,
/// `..` segments, and junctions on Windows cannot disguise containment.
fn is_inside_crash_logs(installation_root: &Path, path: &Path) -> bool {
    let Ok(canonical_crash_logs) = installation_root.join("Crash Logs").canonicalize() else {
        return false;
    };
    path.canonicalize()
        .is_ok_and(|canonical| canonical.starts_with(&canonical_crash_logs))
}

/// Check if a path is restricted for custom scans.
///
/// Restricted paths include:
/// - Game installation directory
/// - Documents folder
/// - System directories
/// - Root directories
///
/// This prevents users from accidentally scanning sensitive or system directories.
///
/// # Arguments
///
/// * `path` - The path to check
///
/// # Returns
///
/// `true` if the path is restricted, `false` if it's safe for custom scans.
///
/// # Examples
///
/// ```rust
/// use classic_scanlog_core::is_restricted_path;
/// use std::path::Path;
///
/// let safe_path = Path::new("C:\\Users\\Name\\Downloads\\Mods");
/// assert!(!is_restricted_path(&safe_path));
///
/// let restricted = Path::new("C:\\Windows");
/// assert!(is_restricted_path(&restricted));
/// ```
pub fn is_restricted_path(path: &Path) -> bool {
    let path_str = path.to_string_lossy().to_lowercase();

    // Check for system directories
    let restricted_patterns = [
        "windows",
        "program files",
        "program files (x86)",
        "programdata",
        "system32",
        "syswow64",
        "appdata",
    ];

    for pattern in &restricted_patterns {
        if path_str.contains(pattern) {
            return true;
        }
    }

    // Check if it's a root directory (e.g., C:\, D:\, /)
    path.parent().is_none() || path.components().count() <= 2
}

/// Validate a custom scan path.
///
/// Ensures the path exists, is a directory, and is not restricted.
///
/// # Arguments
///
/// * `path` - The path to validate for custom scanning
///
/// # Returns
///
/// `Ok(())` if valid for custom scanning, or a `ValidationError` if not:
/// `PathError` when the path is missing or not a directory, otherwise
/// `RestrictedPath` when [`is_restricted_path`] rejects it.
///
/// # Examples
///
/// ```rust,no_run
/// use classic_scanlog_core::validate_custom_scan_path;
/// use std::path::Path;
///
/// let scan_path = Path::new("C:\\Users\\Name\\Downloads\\Mods");
/// validate_custom_scan_path(scan_path)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn validate_custom_scan_path(path: &Path) -> ValidationResult<()> {
    validate_is_directory(path)?;

    if is_restricted_path(path) {
        return Err(ValidationError::RestrictedPath(path.to_path_buf()));
    }

    Ok(())
}

/// Validate all common settings paths.
///
/// This function validates, in order:
/// - Game root path (with game executable) and Documents path, through
///   `classic_path_core::validate_game_and_documents_paths`
/// - Custom scan path (if set), through [`validate_custom_scan_path`]
///
/// **Note**: This function requires external configuration to get the actual paths
/// and settings. In the Rust-only context, you'd pass these as parameters. When
/// called from Python, the Python layer handles loading settings from YAML.
///
/// # Arguments
///
/// * `game_path` - Game installation path to validate
/// * `docs_path` - Documents folder path to validate
/// * `custom_scan_path` - Optional custom scan path
/// * `game_exe` - Game executable name (e.g., "Fallout4.exe")
///
/// # Returns
///
/// `Ok(())` if all paths are valid, or the first `ValidationError` encountered.
///
/// # Examples
///
/// ```rust,no_run
/// use classic_scanlog_core::validate_settings_paths;
/// use std::path::PathBuf;
///
/// let game = PathBuf::from("C:\\Games\\Fallout4");
/// let docs = PathBuf::from("C:\\Users\\Name\\Documents\\My Games\\Fallout4");
/// validate_settings_paths(&game, &docs, None, "Fallout4.exe")?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn validate_settings_paths(
    game_path: &Path,
    docs_path: &Path,
    custom_scan_path: Option<&Path>,
    game_exe: &str,
) -> ValidationResult<()> {
    // Game and Documents rules stay with path core and run first, so their
    // failures keep precedence over the custom-scan policy as before the move.
    validate_game_and_documents_paths(game_path, docs_path, game_exe)?;

    // Validate custom scan path if set
    if let Some(scan_path) = custom_scan_path {
        validate_custom_scan_path(scan_path)?;
    }

    Ok(())
}

#[cfg(test)]
#[path = "custom_scan_tests.rs"]
mod tests;
