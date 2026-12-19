//! Version handling for crash generator version comparison
//!
//! This module provides crate-internal version parsing and floor-based
//! comparison for crash generator versions (e.g., `"1.28.0"`, `"Buffout 4 v1.29.1"`).
//!
//! # Floor-based Version Checking
//!
//! `check_version_status_with_exceptions` treats configured crash generator
//! versions as minimum supported floors alongside optional exact-match
//! exceptions. A detected version at or above the lowest configured floor is
//! valid, allowing newer crash generators without a data-file update.

use regex::Regex;
use std::sync::LazyLock;

fn compile_static_regex(pattern: &str, name: &str) -> Regex {
    match Regex::new(pattern) {
        Ok(regex) => regex,
        Err(error) => panic!("invalid static regex {name}: {error}"),
    }
}

/// Status of a crash generator version relative to supported version floors.
///
/// This enum represents the result of checking a crash generator version
/// against supported versions for a specific game version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashgenVersionStatus {
    /// The version is supported by the configured version floor or exact exception.
    Valid,
    /// The version is older than the configured version floor.
    Outdated,
    /// No crash generator is supported for this game version.
    NoSupportedVersion,
}

/// Pattern to extract version numbers from strings like "Buffout 4 v1.28.0"
static VERSION_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| compile_static_regex(r"v?(\d+)\.(\d+)\.?(\d*)", "VERSION_PATTERN"));

/// Represents a crashgen version that can be compared.
///
/// Two `CrashgenVersion` instances are compared solely by their major, minor,
/// and patch version numbers, so `"Buffout 4 v1.28.6"` equals `"1.28.6"`.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CrashgenVersion {
    /// Major version number (e.g., 1 in "1.28.0")
    pub major: u64,
    /// Minor version number (e.g., 28 in "1.28.0")
    pub minor: u64,
    /// Patch version number (e.g., 0 in "1.28.0")
    pub patch: u64,
}

impl CrashgenVersion {
    /// Creates a new `CrashgenVersion` from numeric components.
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parses a version string into a `CrashgenVersion`.
    ///
    /// Handles standard `major.minor.patch`, optional `v` prefix, crashgen
    /// prefixes such as `"Buffout 4 v1.28.0"`, and missing patch components
    /// (`"1.28"` defaults patch to `0`).
    pub fn parse(version_str: &str) -> Option<Self> {
        let captures = VERSION_PATTERN.captures(version_str)?;
        let major = captures.get(1)?.as_str().parse().ok()?;
        let minor = captures.get(2)?.as_str().parse().ok()?;
        let patch = captures
            .get(3)
            .and_then(|m| {
                let s = m.as_str();
                if s.is_empty() { None } else { s.parse().ok() }
            })
            .unwrap_or(0);

        Some(Self {
            major,
            minor,
            patch,
        })
    }

    /// Converts to a tuple of `(major, minor, patch)` for Crashgen Expectation evaluation.
    pub fn to_tuple(&self) -> (u32, u32, u32) {
        (self.major as u32, self.minor as u32, self.patch as u32)
    }

    /// Checks version status using floor versions plus optional exact-match exceptions.
    ///
    /// Exception versions are valid only on exact equality and are excluded from floor
    /// computation. Floor versions behave as minimum supported versions: any detected
    /// version at or above the lowest floor is acceptable.
    pub fn check_version_status_with_exceptions(
        &self,
        floors: &[CrashgenVersion],
        exceptions: &[CrashgenVersion],
    ) -> CrashgenVersionStatus {
        if exceptions.iter().any(|exception| self == exception) {
            return CrashgenVersionStatus::Valid;
        }

        if floors.is_empty() && exceptions.is_empty() {
            return CrashgenVersionStatus::NoSupportedVersion;
        }

        match floors.iter().min() {
            Some(floor) if self >= floor => CrashgenVersionStatus::Valid,
            _ => CrashgenVersionStatus::Outdated,
        }
    }
}

impl std::fmt::Display for CrashgenVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Parses a version string into a `CrashgenVersion`, defaulting to `0.0.0` on parse failure.
pub fn crashgen_version_gen(version_str: &str) -> CrashgenVersion {
    CrashgenVersion::parse(version_str).unwrap_or_default()
}

/// Checks a version string against floor versions and exact-match exception versions.
pub fn check_crashgen_version_status_with_exceptions(
    detected_version: &str,
    floor_versions: &[&str],
    exception_versions: &[&str],
) -> CrashgenVersionStatus {
    let detected = crashgen_version_gen(detected_version);
    let floors: Vec<CrashgenVersion> = floor_versions
        .iter()
        .filter_map(|v| CrashgenVersion::parse(v))
        .collect();
    let exceptions: Vec<CrashgenVersion> = exception_versions
        .iter()
        .filter_map(|v| CrashgenVersion::parse(v))
        .collect();

    detected.check_version_status_with_exceptions(&floors, &exceptions)
}

/// Returns whether a crash log is using a fake Buffout 4 version for bot compatibility.
///
/// Addictol's bot-compatible mode can present itself as `Buffout 4` with a low semantic
/// version so legacy report bots continue parsing the log. Real Buffout 4 versions used by
/// CLASSIC start well above this threshold, so versions below `1.20.0` are treated as fake
/// and skip normal Buffout version/settings validation.
pub(crate) fn is_fake_bot_compatible_buffout_version(crashgen_version_str: &str) -> bool {
    let normalized = crashgen_version_str.to_ascii_lowercase();
    if !normalized.contains("buffout") {
        return false;
    }

    CrashgenVersion::parse(crashgen_version_str)
        .map(|version| version < CrashgenVersion::new(1, 20, 0))
        .unwrap_or(false)
}

#[cfg(test)]
#[path = "version_tests.rs"]
mod tests;
