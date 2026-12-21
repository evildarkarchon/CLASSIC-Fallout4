//! Error type for the generic path and cache-root primitives.
//!
//! [`PathError`] provides a domain-neutral error vocabulary shared by path
//! discovery, cache directory resolution, and directory validation callers,
//! with stable `Display` formatting across the workspace.

use std::path::PathBuf;
use thiserror::Error;

/// General path operation errors.
#[derive(Error, Debug)]
pub enum PathError {
    /// Path does not exist in filesystem.
    #[error("Path does not exist: {0}")]
    NotFound(PathBuf),

    /// Path is not a directory when one was expected.
    #[error("Path is not a directory: {0}")]
    NotADirectory(PathBuf),

    /// I/O error occurred.
    #[error("I/O error for path {path}: {source}")]
    IoError {
        /// The path where the I/O error occurred.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },

    /// Invalid path format or characters.
    #[error("Invalid path: {0}")]
    InvalidPath(String),
}
