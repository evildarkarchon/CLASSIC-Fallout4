//! File hashing utilities for integrity verification.
//!
//! This module provides SHA256 hashing functionality with:
//! - Chunked reading for memory efficiency
//! - Bounded process-global path-keyed result caching
//! - Comprehensive error handling
//!
//! ## Performance
//! - 3-5x faster than Python hashlib implementation
//! - Optimized 64KB chunk size for I/O throughput
//!
//! ## Example
//! ```rust,no_run
//! use classic_file_io_core::hash::FileHasher;
//! use std::path::Path;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let hash = FileHasher::hash_file(Path::new("game.exe"))?;
//! println!("SHA256: {}", hash);
//! # Ok(())
//! # }
//! ```

use crate::error::FileIOError;
use quick_cache::sync::Cache;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use tracing::debug;

/// Optimal chunk size for reading files during hashing (64KB).
/// This balances memory usage with I/O throughput.
const HASH_CHUNK_SIZE: usize = 64 * 1024;

/// Maximum number of cached hashes in the process-global store.
const HASH_CACHE_CAPACITY: usize = 1024;

/// Process-global bounded hash cache keyed by the path the caller passed.
static HASH_CACHE: LazyLock<Cache<PathBuf, String>> =
    LazyLock::new(|| Cache::new(HASH_CACHE_CAPACITY));

/// File hashing utility for integrity verification.
///
/// Provides SHA256 hashing backed by a single private process-global bounded
/// `quick_cache` store (1024-entry capacity, keyed by path).
pub struct FileHasher;

impl FileHasher {
    /// Calculate SHA256 hash of a file with caching.
    ///
    /// This function reads the file in 64KB chunks for memory efficiency
    /// and caches successful results by path in the process-global bounded
    /// hash cache.
    ///
    /// # Arguments
    /// * `path` - Path to the file to hash
    ///
    /// # Returns
    /// Lowercase hexadecimal SHA256 hash string (64 characters)
    ///
    /// # Errors
    /// Returns `FileIOError` if:
    /// - File does not exist
    /// - Path is not a file
    /// - File cannot be read (permissions)
    /// - I/O error during reading
    ///
    /// # Example
    /// ```rust,no_run
    /// # use classic_file_io_core::hash::FileHasher;
    /// # use std::path::Path;
    /// let hash = FileHasher::hash_file(Path::new("data.bin"))?;
    /// assert_eq!(hash.len(), 64); // SHA256 is 256 bits = 64 hex chars
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn hash_file(path: &Path) -> Result<String, FileIOError> {
        if let Some(cached_hash) = HASH_CACHE.get(path) {
            debug!("Cache hit for hash: {}", path.display());
            return Ok(cached_hash);
        }

        let hash = Self::hash_file_uncached(path)?;

        HASH_CACHE.insert(path.to_path_buf(), hash.clone());
        debug!("Cached hash for: {}", path.display());

        Ok(hash)
    }

    /// Clear the process-global hash cache.
    ///
    /// Useful for testing or when files are known to have changed.
    ///
    /// # Example
    /// ```rust
    /// # use classic_file_io_core::hash::FileHasher;
    /// FileHasher::clear_cache();
    /// ```
    pub fn clear_cache() {
        HASH_CACHE.clear();
        debug!("Hash cache cleared");
    }

    /// Calculate SHA256 for a file without mutating the cache.
    fn hash_file_uncached(path: &Path) -> Result<String, FileIOError> {
        Self::validate_hash_target(path)?;
        Self::calculate_sha256(path)
    }

    fn validate_hash_target(path: &Path) -> Result<(), FileIOError> {
        if !path.exists() {
            return Err(FileIOError::NotFound(path.display().to_string()));
        }

        if !path.is_file() {
            return Err(FileIOError::InvalidPath(format!(
                "Path is not a file: {}",
                path.display()
            )));
        }

        Ok(())
    }

    /// Calculate SHA256 hash without caching (internal implementation).
    ///
    /// Reads file in chunks to handle large files efficiently.
    fn calculate_sha256(path: &Path) -> Result<String, FileIOError> {
        // File::open and read errors automatically convert to IoError via #[from]
        let file = File::open(path)?;

        let mut reader = BufReader::with_capacity(HASH_CHUNK_SIZE, file);
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; HASH_CHUNK_SIZE];

        loop {
            let bytes_read = reader.read(&mut buffer)?;

            if bytes_read == 0 {
                break;
            }

            hasher.update(&buffer[..bytes_read]);
        }

        let result = hasher.finalize();
        Ok(encode_hex(result.as_ref()))
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
#[path = "hash_tests.rs"]
mod tests;
