//! CLASSIC Version Registry Core - Pure Rust version management
//!
//! This crate provides game version detection, matching, canonical resolution,
//! Crash Log header version parsing, and Crashgen floor/exception evaluation as
//! pure Rust.
//!
//! ## Features
//!
//! - **Strict YAML Loading**: Parse and validate `Version_Registry` from parsed Main YAML Data
//! - **Explicit Embedded Defaults**: Compile-time embedded `CLASSIC Main.yaml` via
//!   [`VersionRegistry::embedded`] and [`VersionRegistry::embedded_arc`]
//! - **Version Lookup & Matching**: Resolve versions by ID, mode, short name, range, or distance
//! - **Crashgen Evaluation**: Pure-Rust `CrashgenVersion` parsing and floor/`exact_match` checks
//!
//! ## Architecture
//!
//! - Pure Rust with zero filesystem/CWD probing
//! - Immutable `VersionRegistry` snapshots owned by Installed/Explicit YAML Data
//! - Custom `GameVersion` type for 4-component versions (e.g., `1.10.163.0`)
//!
//! # Usage Example
//!
//! ```rust
//! use classic_version_registry_core::{GameVersion, VersionRegistry};
//!
//! // Explicit compile-time embedded defaults (when no Installation Root snapshot exists)
//! let registry = VersionRegistry::embedded();
//!
//! // Lookup by ID
//! if let Some(og) = registry.get_by_id("FO4_OG") {
//!     assert_eq!(og.version.to_compact_string(), "1.10.163");
//! }
//!
//! // Match unknown version
//! let detected = GameVersion::parse("1.10.500.0").unwrap();
//! let result = registry.match_version(&detected, "Fallout4", false);
//! assert!(result.should_warn());
//! ```

mod crashgen;
mod error;
mod fallout4_version;
mod matching;
mod models;
mod registry;
mod version;

// Re-export public API
pub use crashgen::{CrashgenVersion, CrashgenVersionStatus};
pub use error::VersionRegistryError;
pub use fallout4_version::*;
pub use matching::{MatchConfidence, MatchResult, VersionMatcher};
pub use models::{
    AddressLibFormat, AddressLibraryConfig, CompatibleRange, CrashgenConfig, LogLevel,
    UnknownVersionHandling, UnknownVersionStrategy, VersionInfo, XseConfig,
};
pub use registry::{VersionRegistry, get_version_registry};
pub use version::GameVersion;

/// Result type for version registry operations.
pub type Result<T> = std::result::Result<T, VersionRegistryError>;
