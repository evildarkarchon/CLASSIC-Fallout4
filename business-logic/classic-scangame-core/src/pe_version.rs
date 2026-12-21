//! Internal PE file-version extraction and loose version parsing.
//!
//! Absorbed from `classic-shared-core` under ADR-0028 as crate-private
//! internals for Game Setup Intake and XSE binary version detection.

use semver::Version;
use std::path::Path;
use thiserror::Error;

/// Version parsing errors for loose version strings.
#[derive(Error, Debug)]
pub(crate) enum VersionError {
    /// Failed to parse version string.
    #[error("Invalid version string: {0}")]
    ParseError(String),

    /// Version string is empty.
    #[error("Version string is empty")]
    EmptyVersion,

    /// Invalid version format.
    #[error("Invalid version format: {0}")]
    InvalidFormat(String),
}

/// Parse a loose version string into a `semver::Version`.
///
/// Accepts formats such as:
/// - `"1.10.163"` -> `Version::new(1, 10, 163)`
/// - `"1.10.163.0"` -> `Version::new(1, 10, 163)` (4th component ignored)
/// - `"v1.10.163"` / `"V1.10.163"` -> `Version::new(1, 10, 163)`
/// - `"1.10"` -> `Version::new(1, 10, 0)`
pub(crate) fn parse_version(version_str: &str) -> Result<Version, VersionError> {
    if version_str.is_empty() {
        return Err(VersionError::EmptyVersion);
    }

    let cleaned = version_str
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V');

    let parts: Vec<&str> = cleaned.split('.').collect();

    if parts.len() < 2 {
        return Err(VersionError::InvalidFormat(format!(
            "Version must have at least major.minor: {version_str}"
        )));
    }

    let major = parts[0]
        .parse::<u64>()
        .map_err(|_| VersionError::ParseError(format!("Invalid major version: {}", parts[0])))?;

    let minor = parts[1]
        .parse::<u64>()
        .map_err(|_| VersionError::ParseError(format!("Invalid minor version: {}", parts[1])))?;

    let patch = if parts.len() >= 3 {
        parts[2]
            .parse::<u64>()
            .map_err(|_| VersionError::ParseError(format!("Invalid patch version: {}", parts[2])))?
    } else {
        0
    };

    Ok(Version::new(major, minor, patch))
}

/// Errors that can occur during PE version extraction.
#[derive(Error, Debug)]
pub(crate) enum PeVersionError {
    /// Failed to read the PE file from disk.
    #[error("Failed to read PE file '{path}': {source}")]
    IoError {
        /// The path that could not be read.
        path: std::path::PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },

    /// The file is not a valid PE file.
    #[error("Not a valid PE file: {0}")]
    InvalidPe(String),

    /// No version information found in the PE file.
    #[error("No version information found in PE file: {0}")]
    NoVersionInfo(std::path::PathBuf),

    /// The path does not point to a valid executable.
    #[error("Invalid executable path: {0}")]
    InvalidPath(std::path::PathBuf),
}

/// Result type for PE version operations.
pub(crate) type PeVersionResult<T> = Result<T, PeVersionError>;

/// Check if a path points to a valid executable or DLL file.
///
/// Validates that:
/// - The path exists
/// - The path is a file
/// - The extension is `.exe` or `.dll` (case-insensitive)
#[must_use]
pub(crate) fn is_valid_executable_path(path: &Path) -> bool {
    if !path.exists() || !path.is_file() {
        return false;
    }

    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => {
            let lower = ext.to_lowercase();
            lower == "exe" || lower == "dll"
        }
        None => false,
    }
}

/// Extract the file version from a PE file's `VS_VERSIONINFO` resource.
///
/// Reads the PE file and extracts the `VS_FIXEDFILEINFO` structure from the
/// version resource. The version is returned as a 4-part tuple matching the
/// Windows `FILEVERSION` format: `(major, minor, patch, build)`.
pub(crate) fn extract_pe_version(path: &Path) -> PeVersionResult<(u16, u16, u16, u16)> {
    if !is_valid_executable_path(path) {
        return Err(PeVersionError::InvalidPath(path.to_path_buf()));
    }

    let file_data = std::fs::read(path).map_err(|e| PeVersionError::IoError {
        path: path.to_path_buf(),
        source: e,
    })?;

    // Parse as PE file (handles both PE32 and PE64 automatically)
    let pe = pelite::PeFile::from_bytes(&file_data)
        .map_err(|e| PeVersionError::InvalidPe(format!("{}: {}", path.display(), e)))?;

    // The Wrap type's resources() method unifies PE32/PE64 into a common Resources type
    let resources = pe.resources().map_err(|e| {
        PeVersionError::InvalidPe(format!("No resources in {}: {}", path.display(), e))
    })?;

    let version_info = resources
        .version_info()
        .map_err(|_| PeVersionError::NoVersionInfo(path.to_path_buf()))?;

    let fixed = version_info
        .fixed()
        .ok_or_else(|| PeVersionError::NoVersionInfo(path.to_path_buf()))?;

    Ok((
        fixed.dwFileVersion.Major,
        fixed.dwFileVersion.Minor,
        fixed.dwFileVersion.Patch,
        fixed.dwFileVersion.Build,
    ))
}

#[cfg(test)]
#[path = "pe_version_test_support.rs"]
pub(crate) mod test_support;

#[cfg(test)]
#[path = "pe_version_tests.rs"]
mod tests;
