//! Stateless SHA-256 file hashing utilities for integrity verification.
//!
//! Computes lowercase hexadecimal SHA-256 digests directly from disk in 64 KB
//! chunks without any process-global cache, so out-of-band file modifications
//! (such as patching or downgrading a game executable) are always observed.

use crate::error::FileIOError;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

/// Optimal chunk size for reading files during hashing (64 KB).
const HASH_CHUNK_SIZE: usize = 64 * 1024;

/// Stateless SHA-256 file hashing utility.
pub struct FileHasher;

impl FileHasher {
    /// Calculates the lowercase hexadecimal SHA-256 hash of a file directly from disk.
    ///
    /// Reads the file in 64 KB chunks for bounded memory usage and never serves
    /// stale cached digests.
    ///
    /// # Errors
    ///
    /// Returns [`FileIOError`] if:
    /// - `path` does not exist ([`FileIOError::NotFound`])
    /// - `path` is not a regular file ([`FileIOError::InvalidPath`])
    /// - reading fails ([`FileIOError::IoError`])
    pub fn hash_file(path: &Path) -> Result<String, FileIOError> {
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

    fn calculate_sha256(path: &Path) -> Result<String, FileIOError> {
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
