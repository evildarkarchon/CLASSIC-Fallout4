//! Domain-neutral YAML rules shared by every CLASSIC owner.
//!
//! This module is the single owner of CLASSIC's generic YAML behavior:
//!
//! - **Parsing and loading**: [`parse_yaml_content`] plus sync/async single-file,
//!   merged, and batch loaders ([`load_yaml_sync`], [`load_yaml_async`],
//!   [`load_yaml_merged_sync`], [`load_yaml_merged_async`],
//!   [`load_yaml_batch_sync`], [`load_yaml_batch_async`]).
//! - **Merging**: multi-document stream merging ([`merge_yaml_documents`]) and
//!   YAML 1.1 merge-key (`<<`) resolution ([`merge_keys`]).
//! - **Scalar validation**: the [`validators`] submodule's typed validation and
//!   coercion of string setting values.
//! - **Schema compatibility**: `schema_version` header extraction and
//!   `MAJOR.MINOR` compatibility checks ([`extract_schema_version`],
//!   [`schema_compat_check`]).
//! - **YAML-file operations and the path/mtime-aware cache**:
//!   [`YamlOperations`] parses, dumps, reads dot-path values, and loads files
//!   through [`YamlOperations::load_yaml_file`], which caches documents by
//!   path in one process-global store. That cache holds 128 entries, treats an
//!   entry as fresh only while the file's modification time has not advanced,
//!   counts a hit or miss on every load, supports single-path eviction via
//!   [`invalidate_yaml_cache_entry`], and keeps entry eviction
//!   ([`clear_global_yaml_cache`]) separate from counter resets
//!   ([`reset_yaml_cache_stats`]).
//!
//! CLASSIC-specific file identity (which YAML files exist and where they
//! live) is deliberately *not* here; it belongs to the domain owners that
//! consume these rules.
//!
//! # Errors
//!
//! Loading, parsing, and document merging report [`SettingsError`], whose
//! [`SettingsSource`] names either the failing path or a logical label.
//! Merge-key resolution and every [`YamlOperations`] method report
//! [`YamlError`]. Schema-header extraction
//! reports [`YamlSchemaError`].
//!
//! # Runtime
//!
//! The async loaders run on whatever Tokio runtime polls them; batch loading
//! spawns one task per file onto that runtime. CLASSIC callers reach these
//! through the shared runtime from [`crate::get_runtime`].
//!
//! # Example
//!
//! ```rust
//! use classic_shared_core::yaml::{merge_yaml_documents, parse_yaml_content};
//!
//! let docs = parse_yaml_content("inline", "a: 1\n---\nb: 2\n").unwrap();
//! let merged = merge_yaml_documents("inline", &docs).unwrap();
//! assert_eq!(merged["a"].as_i64(), Some(1));
//! assert_eq!(merged["b"].as_i64(), Some(2));
//! ```

mod accessors;
mod error;
mod file_cache;
mod loader;
mod merge;
mod operation_error;
mod operations;
mod schema_version;
pub mod validators;

pub use error::{Result, SettingsError, SettingsSource};
pub use file_cache::{
    YamlCacheStats, clear_global_yaml_cache, invalidate_yaml_cache_entry, reset_yaml_cache_stats,
    yaml_cache_stats,
};
pub use loader::{
    load_yaml_async, load_yaml_batch_async, load_yaml_batch_sync, load_yaml_merged_async,
    load_yaml_merged_sync, load_yaml_sync, parse_yaml_content,
};
pub use merge::{merge_keys, merge_yaml_documents};
pub use operation_error::YamlError;
pub use operations::YamlOperations;
pub use schema_version::{
    Compatibility, SCHEMA_VERSION_KEY, SchemaCompat, SchemaParseError, SchemaVersion,
    YamlSchemaError, extract_schema_version, schema_compat_check,
};

// Re-export the parsed YAML value type so callers can name results without
// taking their own yaml-rust2 dependency.
pub use yaml_rust2::Yaml;
