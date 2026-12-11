use super::*;
use serial_test::serial;
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use tempfile::{NamedTempFile, tempdir};

#[test]
#[serial]
fn test_hash_file_basic() -> Result<(), Box<dyn std::error::Error>> {
    FileHasher::clear_cache();

    // Create temp file with known content
    let mut temp_file = NamedTempFile::new()?;
    temp_file.write_all(b"Hello, World!")?;
    temp_file.flush()?;

    let hash = FileHasher::hash_file(temp_file.path())?;

    // Verify hash length (SHA256 = 64 hex chars)
    assert_eq!(hash.len(), 64);
    // Verify known SHA256 hash of "Hello, World!"
    assert_eq!(
        hash,
        "dffd6021bb2bd5b0af676290809ec3a53191dd81c7f70a4b28688a362182986f"
    );

    Ok(())
}

#[test]
#[serial]
fn test_hash_file_caching_and_clear_cache() -> Result<(), Box<dyn std::error::Error>> {
    FileHasher::clear_cache();

    let dir = tempdir()?;
    let file_path = dir.path().join("cached.bin");
    fs::write(&file_path, b"original content")?;

    // First call hashes and caches by path
    let hash1 = FileHasher::hash_file(&file_path)?;
    assert_eq!(hash1.len(), 64);

    // Overwrite file at same path: path-keyed cache still returns cached hash
    fs::write(&file_path, b"updated content")?;
    let hash2 = FileHasher::hash_file(&file_path)?;
    assert_eq!(hash1, hash2);

    // Clearing cache forces a fresh hash of the updated bytes
    FileHasher::clear_cache();
    let hash3 = FileHasher::hash_file(&file_path)?;
    assert_eq!(hash3.len(), 64);
    assert_ne!(hash1, hash3);

    Ok(())
}

#[test]
#[serial]
fn test_hash_nonexistent_file() {
    FileHasher::clear_cache();

    let result = FileHasher::hash_file(Path::new("nonexistent_file.txt"));
    assert!(result.is_err());
    assert!(matches!(result.unwrap_err(), FileIOError::NotFound(_)));
}

#[test]
#[serial]
fn test_hash_directory_returns_invalid_path() -> Result<(), Box<dyn std::error::Error>> {
    FileHasher::clear_cache();

    let dir = tempdir()?;
    let result = FileHasher::hash_file(dir.path());
    assert!(matches!(result, Err(FileIOError::InvalidPath(_))));

    Ok(())
}

#[test]
#[serial]
fn test_large_file_chunked_reading() -> Result<(), Box<dyn std::error::Error>> {
    FileHasher::clear_cache();

    // Create file larger than chunk size
    let mut temp_file = NamedTempFile::new()?;
    let data = vec![0u8; HASH_CHUNK_SIZE * 3]; // 3x chunk size
    temp_file.write_all(&data)?;
    temp_file.flush()?;

    let hash = FileHasher::hash_file(temp_file.path())?;

    // Verify hash was calculated successfully
    assert_eq!(hash.len(), 64);

    Ok(())
}

#[test]
#[serial]
fn test_hash_cache_bounded_eviction() -> Result<(), Box<dyn std::error::Error>> {
    FileHasher::clear_cache();

    let dir = tempdir()?;
    let mut entries = Vec::with_capacity(1025);

    for index in 0..1025 {
        let path = dir.path().join(format!("bounded-{index}.bin"));
        fs::write(&path, format!("bounded-cache-{index}"))?;
        let hash = FileHasher::hash_file(&path)?;
        entries.push((path, hash));
    }

    assert_eq!(HASH_CACHE.capacity(), 1024);
    assert!(HASH_CACHE.len() <= 1024);
    assert!(HASH_CACHE.len() < 1025);

    let distinct_hashes: HashSet<_> = entries.iter().map(|(_, hash)| hash.clone()).collect();
    assert_eq!(distinct_hashes.len(), 1025);

    // Overwrite every file and re-hash without clearing: because the cache is
    // bounded at 1024 entries, at least one entry must have been evicted and
    // recomputed, while cached entries still return their original digest.
    for (index, (path, _)) in entries.iter().enumerate() {
        fs::write(path, format!("rewritten-cache-{index}"))?;
    }

    let mut refreshed = 0usize;
    let mut cached = 0usize;
    for (path, original_hash) in &entries {
        let current_hash = FileHasher::hash_file(path)?;
        if current_hash == *original_hash {
            cached += 1;
        } else {
            refreshed += 1;
        }
    }
    assert!(refreshed >= 1, "expected at least one evicted entry");
    assert!(cached >= 1, "expected surviving cached entries");
    assert!(HASH_CACHE.len() <= 1024);

    Ok(())
}
