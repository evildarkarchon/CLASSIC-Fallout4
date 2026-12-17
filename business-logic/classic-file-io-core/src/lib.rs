//! CLASSIC File I/O Core - Pure Rust file operations
//!
//! This crate provides the core file I/O operations for CLASSIC as pure Rust.
//! It is used directly by Rust applications (CLI/TUI) and through the C++ bridge.
//!
//! ## Features
//! - Async file operations with Tokio
//! - Memory-mapped file support
//! - DDS header parsing
//! - Parallel directory traversal
//! - Multi-level caching
//! - Encoding detection
//! - SHA256 file hashing with caching
//!
//! YAML Data install and rollback, Local Ignore initialization, and Game Local
//! persistence are owned by `classic-config-core` (#248, ADR-0017).

pub mod core;
pub mod dds;
pub mod encoding;
pub mod error;
pub mod hash;
pub mod similarity;

// YAML Data install and rollback (`install_atomic`, `rollback`, and their
// outcomes), Local Ignore initialization (`installed_yaml_data`), and Game
// Local persistence (`game_local`) are owned by classic-config-core (#248,
// ADR-0017). No re-export here: config depends on file I/O, so a re-export
// would close a dependency cycle.
// The game-target backup (`BackupManager`, `BackupType`, `BackupInfo`) and
// game-file operations (`GameFilesManager`, `FileOperation`,
// `FileOperationResult`) are owned by classic-resource-core (#250). No
// re-export here: resource depends on file I/O, so a re-export would close a
// dependency cycle.
pub use core::FileIOCore;
pub use dds::DDSHeader;
// Game-target DDS rules (DDSAnalyzer, GameTarget, DDSIssue) are owned by
// classic-resource-core (#249). No re-export here: resource core depends on
// file I/O, so a re-export would close a dependency cycle.
pub use encoding::EncodingDetector;
pub use error::FileIOError;
pub use hash::FileHasher;
// Crash Log collection and Targeted input resolution are owned by
// classic-scanlog-core (#254). No re-export here: scanlog depends on file I/O,
// so a re-export would close a dependency cycle.
pub use similarity::{calculate_similarity, similarity_ratio};
