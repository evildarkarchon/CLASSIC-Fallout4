//! CLASSIC File I/O Core - Pure Rust file operations
//!
//! This crate provides the core file I/O operations for CLASSIC as pure Rust.
//! It is used directly by Rust applications (CLI/TUI) and through the C++ bridge.
//!
//! ## Features
//! - Async file operations with Tokio
//! - Memory-mapped file support
//! - Parallel directory traversal
//! - Multi-level caching
//! - Encoding detection
//! - SHA256 file hashing with caching
//!
//! YAML Data install and rollback and Local Ignore initialization are owned by
//! `classic-config-core` (#248, ADR-0017).

pub mod core;
pub mod encoding;
pub mod error;
pub mod hash;
pub mod similarity;

// YAML Data install and rollback (`install_atomic`, `rollback`, and their
// outcomes) and Local Ignore initialization (`installed_yaml_data`) are owned
// by classic-config-core (#248, ADR-0017). No re-export here: config depends
// on file I/O, so a re-export would close a dependency cycle.
// The game-target backup (`BackupManager`, `BackupType`, `BackupInfo`) and
// game-file operations (`GameFilesManager`, `FileOperation`,
// `FileOperationResult`) are owned by classic-resource-core (#250). No
// re-export here: resource depends on file I/O, so a re-export would close a
// dependency cycle.
pub use core::FileIOCore;
pub use encoding::EncodingDetector;
pub use error::FileIOError;
pub use hash::FileHasher;
// Crash Log collection and Targeted input resolution are owned by
// classic-scanlog-core (#254). No re-export here: scanlog depends on file I/O,
// so a re-export would close a dependency cycle.
pub use similarity::{calculate_similarity, similarity_ratio};
