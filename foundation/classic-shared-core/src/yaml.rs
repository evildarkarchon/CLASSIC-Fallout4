//! Domain-neutral, stateless in-memory YAML rules shared by every CLASSIC owner.
//!
//! This module is the single owner of CLASSIC's generic YAML behavior:
//!
//! - **In-memory parsing**: [`parse_yaml_content`] parses a YAML string into a
//!   document stream with a logical source label.
//! - **Multi-document merging**: [`merge_yaml_documents`] merges a sequence of
//!   YAML mappings into one document.
//! - **Schema compatibility**: `schema_version` header extraction and
//!   `MAJOR.MINOR` compatibility checks ([`extract_schema_version`],
//!   [`schema_compat_check`]).
//! - **Stateless document operations**: [`YamlOperations`] parses, serializes,
//!   and reads or updates dot-path values in memory without filesystem I/O or
//!   process-global caches.
//!
//! CLASSIC-specific file identity (which YAML files exist, where they live,
//! and how they are read or published) is deliberately *not* here; it belongs
//! to the domain owners that consume these rules.
//!
//! # Errors
//!
//! Content parsing and document merging report [`SettingsError`], carrying a
//! logical `source: String` label. [`YamlOperations`] methods report
//! [`YamlError`]. Schema-header extraction reports [`YamlSchemaError`].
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
mod loader;
mod merge;
mod operation_error;
mod operations;
mod schema_version;

pub use error::SettingsError;
pub use loader::parse_yaml_content;
pub use merge::merge_yaml_documents;
pub use operation_error::YamlError;
pub use operations::YamlOperations;
pub use schema_version::{
    Compatibility, SchemaCompat, SchemaParseError, SchemaVersion, YamlSchemaError,
    extract_schema_version, schema_compat_check,
};

// Re-export the parsed YAML value type so callers can name results without
// taking their own yaml-rust2 dependency.
pub use yaml_rust2::Yaml;
