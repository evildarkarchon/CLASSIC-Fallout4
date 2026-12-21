//! Generic directory validation and restricted-system-path primitives.
//!
//! Domain-specific game/documents discovery and custom-scan folder policy live
//! in `classic-scangame-core` and `classic-scanlog-core`, building on these
//! neutral primitives.

use super::error::PathError;
use std::path::Path;

/// Validate that a path exists and is a directory.
///
/// # Arguments
///
/// * `path` - The path to validate
///
/// # Returns
///
/// `Ok(())` if the path exists and is a directory, or a [`PathError`] if it
/// does not exist ([`PathError::NotFound`]) or is not a directory
/// ([`PathError::NotADirectory`]).
pub fn validate_is_directory(path: &Path) -> Result<(), PathError> {
    if !path.exists() {
        return Err(PathError::NotFound(path.to_path_buf()));
    }

    if !path.is_dir() {
        return Err(PathError::NotADirectory(path.to_path_buf()));
    }
    Ok(())
}

/// Returns `true` when `path` points at a restricted Windows system folder
/// (such as `Windows`, `Program Files`, `ProgramData`, `System32`, `SysWOW64`,
/// or `AppData`) or a filesystem/drive root directory.
///
/// Shared by Game Setup manual-path validation (`classic-scangame-core`) and
/// custom-scan folder policy (`classic-scanlog-core`).
#[must_use]
pub fn is_restricted_system_path(path: &Path) -> bool {
    let path_str = path.to_string_lossy().to_lowercase();

    const RESTRICTED_PATTERNS: &[&str] = &[
        "windows",
        "program files",
        "program files (x86)",
        "programdata",
        "system32",
        "syswow64",
        "appdata",
    ];

    if RESTRICTED_PATTERNS
        .iter()
        .any(|pattern| path_str.contains(pattern))
    {
        return true;
    }

    // Reject root directories (e.g., C:\, D:\, /)
    path.parent().is_none() || path.components().count() <= 2
}

#[cfg(test)]
#[path = "validation_tests.rs"]
mod tests;
