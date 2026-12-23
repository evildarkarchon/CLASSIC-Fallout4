//! CLASSIC Version Registry Core - Pure Rust version management
//!
//! This crate provides game version detection, `GameId`-native strict executable
//! matching, canonical resolution, Crash Log header version parsing, and
//! Crashgen floor/exception evaluation as pure Rust.
//!
//! ## Features
//!
//! - **Strict YAML Loading**: Parse and validate `Version_Registry` from parsed Main YAML Data
//! - **Explicit Embedded Defaults**: Compile-time embedded `CLASSIC Main.yaml` via
//!   [`VersionRegistry::embedded`] and [`VersionRegistry::embedded_arc`]
//! - **`GameId`-Native Setup Matching**: Strict PE-version, `compatible_range`, and SHA-256
//!   executable matching via [`VersionRegistry::match_executable`], family-scoped Address Library
//!   lookup via [`VersionRegistry::address_library_files`], and [`VersionInfo::game_id`]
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
//! use classic_shared_core::GameId;
//! use classic_version_registry_core::{ExecutableMatchConfidence, GameVersion, VersionRegistry};
//!
//! // Explicit compile-time embedded defaults (when no Installation Root snapshot exists)
//! let registry = VersionRegistry::embedded();
//!
//! // Lookup by ID
//! if let Some(og) = registry.get_by_id("FO4_OG") {
//!     assert_eq!(og.version.to_compact_string(), "1.10.163");
//! }
//!
//! // Strictly match a Fallout 4 executable version
//! let detected = GameVersion::parse("1.10.163.0").unwrap();
//! let matched = registry
//!     .match_executable(GameId::Fallout4, Some(&detected), None)
//!     .unwrap();
//! assert_eq!(matched.version_info.id, "FO4_OG");
//! assert_eq!(matched.confidence, ExecutableMatchConfidence::Exact);
//! ```

mod crashgen;
mod error;
mod models;
mod registry;
mod version;

// Re-export public API
pub use crashgen::{CrashgenVersion, CrashgenVersionStatus};
pub use error::VersionRegistryError;
pub use models::{
    AddressLibFormat, AddressLibraryConfig, CompatibleRange, CrashgenConfig, VersionInfo, XseConfig,
};
pub use registry::{
    CrashgenVersionQuery, ExecutableMatch, ExecutableMatchConfidence, VersionRegistry,
};
pub use version::GameVersion;
