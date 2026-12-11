//! Parse, dump, and path/mtime-cached file I/O operations.

use super::YamlError;
use super::file_cache::{CachedYaml, global_store};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tracing::trace;
use yaml_rust2::{Yaml, YamlEmitter, YamlLoader};

/// Zero-sized handle for YAML parsing, serialization, dot-path access, and
/// path/mtime-cached file I/O.
///
/// File loads ([`Self::load_yaml_file`]) and atomic saves
/// ([`Self::save_yaml_file`]) always read, populate, and invalidate the
/// process-global path/mtime YAML-file cache.
///
/// # Example
/// ```rust
/// use classic_shared_core::yaml::YamlOperations;
///
/// let yaml_ops = YamlOperations::new();
/// let doc = yaml_ops.parse_yaml("key: value").unwrap();
/// assert_eq!(yaml_ops.get_string_value(&doc, "key", ""), "value");
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct YamlOperations;

impl YamlOperations {
    /// Creates a new `YamlOperations` handle.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Parses a YAML string and returns the first YAML document found.
    ///
    /// # Errors
    ///
    /// Returns:
    /// * [`YamlError::ParseError`] if the YAML parser fails.
    /// * [`YamlError::EmptyDocument`] if the input contains no YAML documents.
    #[must_use = "parsing may fail; handle the Result"]
    pub fn parse_yaml(&self, content: &str) -> Result<Yaml, YamlError> {
        let docs =
            YamlLoader::load_from_str(content).map_err(|e| YamlError::ParseError(e.to_string()))?;

        docs.first().cloned().ok_or(YamlError::EmptyDocument)
    }

    /// Serializes the given `Yaml` data structure into a YAML-formatted `String`.
    ///
    /// # Errors
    ///
    /// Returns [`YamlError::SerializeError`] if serialization fails.
    #[must_use = "serialization may fail; handle the Result"]
    pub fn dump_yaml(&self, yaml: &Yaml) -> Result<String, YamlError> {
        let mut out_str = String::new();
        let mut emitter = YamlEmitter::new(&mut out_str);

        emitter
            .dump(yaml)
            .map_err(|e| YamlError::SerializeError(e.to_string()))?;

        Ok(out_str)
    }

    /// Loads a YAML file from `path`, caching the parsed document in the
    /// process-global path/mtime-aware cache.
    ///
    /// Returns the cached document when an entry exists for `path` and the
    /// file's modification time is no newer than the cached entry. Otherwise
    /// reads and parses the file, refreshes the cache entry, and records a
    /// cache miss.
    ///
    /// # Errors
    ///
    /// Returns [`YamlError::IoError`], [`YamlError::ParseError`], or
    /// [`YamlError::EmptyDocument`].
    #[must_use = "file loading may fail; handle the Result"]
    pub fn load_yaml_file(&self, path: &Path) -> Result<Yaml, YamlError> {
        let file_path = path.to_path_buf();
        let store = global_store();

        // Check cache first
        if let Some(cached) = store.entries.get(&file_path) {
            // Check if file has been modified
            if let Ok(metadata) = std::fs::metadata(&file_path)
                && let Ok(modified) = metadata.modified()
            {
                if modified <= cached.modified {
                    // Cache is still valid - record hit
                    store.hits.fetch_add(1, Ordering::Relaxed);
                    trace!(cache = "yaml", path = %file_path.display(), "cache hit");
                    return Ok((*cached.data).clone());
                }

                let _ = store.entries.remove(&file_path);
            }
        }

        // Cache miss (either not cached or file modified)
        store.misses.fetch_add(1, Ordering::Relaxed);
        trace!(cache = "yaml", path = %file_path.display(), "cache miss");

        // Read and parse file
        let content = std::fs::read_to_string(&file_path)?;

        let docs = YamlLoader::load_from_str(&content)
            .map_err(|e| YamlError::ParseError(e.to_string()))?;

        let yaml = docs.first().cloned().ok_or(YamlError::EmptyDocument)?;

        // Update cache
        if let Ok(metadata) = std::fs::metadata(&file_path)
            && let Ok(modified) = metadata.modified()
        {
            store.entries.insert(
                file_path,
                CachedYaml {
                    data: Arc::new(yaml.clone()),
                    modified,
                },
            );
        }

        Ok(yaml)
    }

    /// Saves a given YAML structure to a file atomically via a `.yaml.tmp`
    /// sibling and invalidates the process-global cache entry for `path`.
    ///
    /// # Errors
    ///
    /// Returns [`YamlError::SerializeError`] or [`YamlError::IoError`].
    #[must_use = "file saving may fail; handle the Result"]
    pub fn save_yaml_file(&self, path: &Path, yaml: &Yaml) -> Result<(), YamlError> {
        // Serialize
        let yaml_str = self.dump_yaml(yaml)?;

        let file_path = path.to_path_buf();
        let temp_path = file_path.with_extension("yaml.tmp");

        // Write to temp file first (atomic write pattern)
        std::fs::write(&temp_path, yaml_str.as_bytes())?;

        // Rename temp file to target (atomic on most filesystems)
        std::fs::rename(&temp_path, &file_path)?;

        // Invalidate cache entry
        global_store().entries.remove(&file_path);

        Ok(())
    }
}

#[cfg(test)]
#[path = "operations_tests.rs"]
mod tests;
