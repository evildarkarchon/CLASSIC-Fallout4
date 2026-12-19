use super::*;
use std::fs;
use std::io::Write;
use tempfile::{NamedTempFile, tempdir};

#[test]
fn test_hash_file_basic() -> Result<(), Box<dyn std::error::Error>> {
    let mut temp_file = NamedTempFile::new()?;
    temp_file.write_all(b"Hello, World!")?;
    temp_file.flush()?;

    let hash = FileHasher::hash_file(temp_file.path())?;

    assert_eq!(hash.len(), 64);
    assert_eq!(
        hash,
        "dffd6021bb2bd5b0af676290809ec3a53191dd81c7f70a4b28688a362182986f"
    );

    Ok(())
}

#[test]
fn test_hash_file_is_stateless_and_reflects_overwrites_immediately()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let file_path = dir.path().join("mutable.bin");
    fs::write(&file_path, b"original content")?;

    let hash1 = FileHasher::hash_file(&file_path)?;
    assert_eq!(hash1.len(), 64);

    // Overwrite file at the same path: stateless hashing must immediately observe new bytes.
    fs::write(&file_path, b"updated content")?;
    let hash2 = FileHasher::hash_file(&file_path)?;
    assert_eq!(hash2.len(), 64);
    assert_ne!(hash1, hash2);

    Ok(())
}

#[test]
fn test_hash_nonexistent_file() {
    let result = FileHasher::hash_file(Path::new("nonexistent_file.txt"));
    assert!(matches!(result, Err(FileIOError::NotFound(_))));
}

#[test]
fn test_hash_directory_returns_invalid_path() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let result = FileHasher::hash_file(dir.path());
    assert!(matches!(result, Err(FileIOError::InvalidPath(_))));

    Ok(())
}

#[test]
fn test_large_file_chunked_reading() -> Result<(), Box<dyn std::error::Error>> {
    let mut temp_file = NamedTempFile::new()?;
    let data = vec![0u8; HASH_CHUNK_SIZE * 3];
    temp_file.write_all(&data)?;
    temp_file.flush()?;

    let hash = FileHasher::hash_file(temp_file.path())?;
    assert_eq!(hash.len(), 64);

    Ok(())
}
