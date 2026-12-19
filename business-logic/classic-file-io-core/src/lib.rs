//! CLASSIC File I/O Core - Pure Rust stateless text I/O, encoding, and hashing primitives.
//!
//! This crate provides focused, zero-internal-dependency file utilities for CLASSIC:
//! - Stateless encoding-aware text reading and UTF-8 writing ([`text`]), hiding
//!   large-file copy-on-write memory mapping internally
//! - UTF-8/BOM-first encoding detection with Windows-1252 fallback ([`encoding`])
//! - Stateless chunked SHA-256 file hashing ([`hash`])
//! - Narrow file-operation error reporting ([`error`])
//!
//! Higher-level domain policies live in their owning crates:
//! - YAML Data install/rollback and Local Ignore management live in `classic-config-core`
//! - Game-target backups live in `classic-resource-core`
//! - Crash Log collection and Targeted input resolution live in `classic-scanlog-core`

pub mod encoding;
pub mod error;
pub mod hash;
pub mod text;

pub use encoding::EncodingDetector;
pub use error::FileIOError;
pub use hash::FileHasher;
pub use text::{read_text_file, read_text_file_sync, write_text_file};
