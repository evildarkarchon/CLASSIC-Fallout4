//! Narrow publish-agreement validation contract for repository tooling (`xtask`).
//!
//! All validators in this module are pinned internally to the first-party
//! `evildarkarchon/CLASSIC-Fallout4` coordinates and tag namespaces so publish
//! tooling tests can prove agreement with client rules without exposing
//! internal manifest DTOs, generic channel runners, or HTTP machinery.

use crate::error::Result;
use crate::github::{FIRST_PARTY_OWNER, FIRST_PARTY_REPO};
use crate::notification::{parse_notification_manifest, validate_notification_manifest};
use crate::yaml_update::{
    YAML_DATA_TAG_PREFIX, parse_manifest, validate_cache_file_name, validate_manifest,
    validate_release_tag_prefix,
};

/// Parse and validate raw JSON bytes for a first-party **App Update Notification**
/// manifest against all client-side structural and safety rules.
///
/// # Errors
///
/// Returns [`crate::UpdateError`] if the JSON fails to parse, is missing
/// required fields, carries an unsupported `manifest_version` major, violates
/// `min_supported_version <= latest_version`, or supplies a non-HTTPS `cta_url`.
pub fn validate_app_notification_manifest_json(bytes: &[u8]) -> Result<()> {
    let manifest = parse_notification_manifest(bytes)?;
    validate_notification_manifest(&manifest)
}

/// Parse and validate raw JSON bytes for a first-party **YAML Data Update Channel**
/// manifest against all client-side structural, tag-prefix, duplicate-name, and
/// canonical first-party release-asset URL rules.
///
/// # Errors
///
/// Returns [`crate::UpdateError`] if the JSON fails to parse or violates any
/// client manifest invariant for `evildarkarchon/CLASSIC-Fallout4` under the
/// `yaml-data-v` tag namespace.
pub fn validate_yaml_data_manifest_json(bytes: &[u8]) -> Result<()> {
    let manifest = parse_manifest(bytes)?;
    validate_manifest(&manifest, FIRST_PARTY_OWNER, FIRST_PARTY_REPO)?;
    validate_release_tag_prefix(&manifest.release_tag, YAML_DATA_TAG_PREFIX)
}

/// Validate that `name` is an acceptable plain basename for the per-user YAML Data
/// cache directory.
///
/// Rejects empty strings, `.` / `..`, path separators, NTFS alternate data stream
/// colons, embedded NUL bytes, trailing spaces or dots, rooted/multi-component
/// paths, and reserved Windows DOS device stems (`NUL`, `CON`, `COM1`..`COM9`,
/// `LPT1`..`LPT9`).
///
/// # Errors
///
/// Returns [`crate::UpdateError::ManifestInvalid`] naming the rejected file name.
pub fn validate_yaml_cache_file_name(name: &str) -> Result<()> {
    validate_cache_file_name(name)
}

#[cfg(test)]
#[path = "contract_tests.rs"]
mod tests;
