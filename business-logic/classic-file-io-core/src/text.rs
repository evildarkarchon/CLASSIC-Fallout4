//! Stateless encoding-aware text file reading and UTF-8 writing.
//!
//! Files smaller than 1 MB are read directly into memory; files at or above 1 MB
//! use `memmap2::MmapOptions::map_copy_read_only()` internally as a conservative
//! copy-on-write snapshot view. Both paths share [`crate::encoding::decode_text_bytes`]
//! so UTF-8 BOM stripping and Windows-1252 fallback behave identically regardless
//! of file size.

use crate::encoding::decode_text_bytes;
use crate::error::FileIOError;
use memmap2::MmapOptions;
use std::fs::File;
use std::path::Path;

/// Threshold at or above which text reads use copy-on-write read-only mmap (1 MB).
pub(crate) const MMAP_THRESHOLD: u64 = 1_024 * 1_024;

/// Asynchronously reads a text file with automatic UTF-8/BOM detection and Windows-1252 fallback.
///
/// Files below 1 MB are read with `tokio::fs::read`; files at or above 1 MB are
/// read via copy-on-write read-only memory mapping on a blocking worker thread.
/// Any leading UTF-8 BOM is stripped consistently across both paths.
///
/// # Errors
///
/// Returns [`FileIOError::IoError`] if the file cannot be opened, stat'd, mapped, or read.
pub async fn read_text_file(path: &Path) -> Result<String, FileIOError> {
    let file_size = tokio::fs::metadata(path).await?.len();
    if file_size < MMAP_THRESHOLD {
        let bytes = tokio::fs::read(path).await?;
        return Ok(decode_text_bytes(&bytes));
    }

    let owned_path = path.to_path_buf();
    tokio::task::spawn_blocking(move || read_text_file_mmap_sync(&owned_path))
        .await
        .map_err(|err| {
            FileIOError::IoError(std::io::Error::other(format!(
                "text file read task failed: {err}"
            )))
        })?
}

/// Synchronously reads a text file with automatic UTF-8/BOM detection and Windows-1252 fallback.
///
/// Uses the same 1 MB copy-on-write mmap threshold and unified decoder as [`read_text_file`].
///
/// # Errors
///
/// Returns [`FileIOError::IoError`] if the file cannot be opened, stat'd, mapped, or read.
pub fn read_text_file_sync(path: &Path) -> Result<String, FileIOError> {
    let file_size = std::fs::metadata(path)?.len();
    if file_size < MMAP_THRESHOLD {
        let bytes = std::fs::read(path)?;
        return Ok(decode_text_bytes(&bytes));
    }

    read_text_file_mmap_sync(path)
}

/// Asynchronously writes UTF-8 text to `path`, replacing any existing file.
///
/// Does not create missing parent directories; callers own directory setup.
///
/// # Errors
///
/// Returns [`FileIOError::IoError`] if the file cannot be written.
pub async fn write_text_file(path: &Path, content: &str) -> Result<(), FileIOError> {
    tokio::fs::write(path, content.as_bytes()).await?;
    Ok(())
}

/// Reads and decodes a file using a copy-on-write read-only memory map.
#[allow(unsafe_code)]
fn read_text_file_mmap_sync(path: &Path) -> Result<String, FileIOError> {
    let file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Ok(String::new());
    }

    // Safety: We expose only read access, hold the open `File` handle for the
    // full lifetime of the mapping, and use `map_copy_read_only()` to avoid
    // shared mutable views.
    let mmap = unsafe { MmapOptions::new().map_copy_read_only(&file)? };
    Ok(decode_text_bytes(&mmap))
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
