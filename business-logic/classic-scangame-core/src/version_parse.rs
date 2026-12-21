//! Internal loose version string parsing.
//!
//! Absorbed from `classic-shared-core` under ADR-0028 as a crate-private
//! internal for Game Setup Intake version comparisons.

use semver::Version;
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

#[cfg(test)]
#[path = "version_parse_tests.rs"]
mod tests;
