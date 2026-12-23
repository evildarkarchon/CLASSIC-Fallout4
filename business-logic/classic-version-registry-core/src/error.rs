//! Error types for the version registry.
//!
//! This module defines the error types that can occur during version registry
//! operations, including version parsing and YAML configuration validation.

use thiserror::Error;

/// Errors that can occur during version registry operations.
#[derive(Debug, Error)]
pub enum VersionRegistryError {
    /// Failed to parse a version string.
    ///
    /// The string could not be parsed as a valid 3- or 4-component version.
    /// Expected format: "major.minor.patch" or "major.minor.patch.build" (e.g., "1.10.163.0").
    #[error("Invalid version string: {0}")]
    InvalidVersion(String),

    /// Invalid configuration data in YAML.
    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
}
