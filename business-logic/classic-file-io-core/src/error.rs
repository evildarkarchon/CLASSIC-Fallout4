//! File I/O error types emitted by `classic-file-io-core` primitives.

use thiserror::Error;

/// Errors returned by `classic-file-io-core`'s text I/O and hashing primitives.
#[derive(Debug, Error)]
pub enum FileIOError {
    /// Standard I/O error occurred.
    #[error("I/O error: {0}")]
    IoError(#[from] std::io::Error),

    /// Requested file does not exist.
    #[error("File not found: {0}")]
    NotFound(String),

    /// File path is malformed or does not point to a regular file.
    #[error("Invalid path: {0}")]
    InvalidPath(String),
}

/// Result type alias for `classic-file-io-core` operations.
pub type Result<T> = std::result::Result<T, FileIOError>;
