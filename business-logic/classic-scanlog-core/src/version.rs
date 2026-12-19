//! Crash Log-specific Crashgen version heuristics.
//!
//! General Crashgen version parsing and floor/exception evaluation live in
//! `classic-version-registry-core`. This module retains only Addictol's
//! fake bot-compatible Buffout 4 header heuristic.

use classic_version_registry_core::CrashgenVersion;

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
