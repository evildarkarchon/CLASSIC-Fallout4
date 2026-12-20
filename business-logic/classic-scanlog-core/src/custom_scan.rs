//! Custom-scan folder policy.
//!
//! The custom-scan folder is an extra Crash Log discovery root, so the rule
//! for which folders a user may point it at belongs to the Crash Log Scan Run
//! owner. Every interactive frontend (`classic-gui` via `classic::scanner`,
//! `classic-iced`, and `classic-tui`) validates Custom Scan Folder inputs
//! through [`validate_custom_scan_folder`].

use crate::simplified_logs::{is_inside_child_dir, is_inside_simplified_logs};
use classic_shared_core::path_core::is_restricted_system_path;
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
    if is_inside_child_dir(installation_root, "Crash Logs", path) {
        return Err(CustomScanFolderError::InsideCrashLogs);
    }
    if is_inside_simplified_logs(installation_root, path) {
        return Err(CustomScanFolderError::InsideSimplifiedLogs);
    }
    if is_restricted_system_path(path) {
        return Err(CustomScanFolderError::RestrictedPath);
    }
    Ok(())
}

#[cfg(test)]
#[path = "custom_scan_tests.rs"]
mod tests;
