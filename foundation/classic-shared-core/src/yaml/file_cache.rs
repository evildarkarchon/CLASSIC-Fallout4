//! Process-global path/mtime-aware YAML-file cache.
//!
//! This cache backs [`YamlOperations::load_yaml_file`](super::YamlOperations::load_yaml_file).
//! It is keyed by file path, holds at most 128 parsed documents, and treats an
//! entry as fresh only while the file's modification time is no newer than the
//! cached one. Hits and misses are counted on every `load_yaml_file` call, and
//! clearing entries ([`clear_global_yaml_cache`]) stays separate from
//! resetting counters ([`reset_yaml_cache_stats`]).

use quick_cache::sync::Cache;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::SystemTime;
use yaml_rust2::Yaml;

/// Number of parsed documents the process-global YAML-file cache retains.
const YAML_FILE_CACHE_CAPACITY: usize = 128;

/// Process-global YAML-file cache store: its entries plus the hit/miss
/// counters that describe them.
pub(super) struct YamlFileCacheStore {
    /// Parsed documents keyed by the path they were loaded from.
    pub(super) entries: Cache<PathBuf, CachedYaml>,
    /// Cache hits since the last counter reset.
    pub(super) hits: AtomicU64,
    /// Cache misses since the last counter reset.
    pub(super) misses: AtomicU64,
}

impl YamlFileCacheStore {
    fn new() -> Self {
        Self {
            entries: Cache::new(YAML_FILE_CACHE_CAPACITY),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }

    fn stats(&self) -> YamlCacheStats {
        let hits = self.hits.load(Ordering::Relaxed);
        let misses = self.misses.load(Ordering::Relaxed);
        let total = hits + misses;

        YamlCacheStats {
            hits,
            misses,
            hit_rate: if total > 0 {
                hits as f64 / total as f64
            } else {
                0.0
            },
            size: self.entries.len(),
            capacity: usize::try_from(self.entries.capacity()).unwrap_or(usize::MAX),
        }
    }

    fn clear(&self) {
        self.entries.clear();
    }

    fn invalidate(&self, path: &Path) {
        let _ = self.entries.remove(path);
    }

    fn reset_stats(&self) {
        self.hits.store(0, Ordering::Relaxed);
        self.misses.store(0, Ordering::Relaxed);
    }
}

/// Process-global YAML-file cache.
///
/// NOTE: This is lazily initialized on first use to avoid deadlocks during module import.
/// The cache is thread-safe and uses `quick_cache` with a fixed 128-entry capacity.
static GLOBAL_YAML_CACHE: LazyLock<YamlFileCacheStore> = LazyLock::new(YamlFileCacheStore::new);

/// Borrow the process-global YAML-file cache store.
pub(super) fn global_store() -> &'static YamlFileCacheStore {
    &GLOBAL_YAML_CACHE
}

/// Cache performance statistics.
///
/// Provides insight into cache effectiveness via hit/miss tracking.
/// Use `yaml_cache_stats()` to retrieve current statistics.
///
/// # Example
///
/// ```rust
/// use classic_shared_core::yaml::yaml_cache_stats;
///
/// let stats = yaml_cache_stats();
/// println!("Hit rate: {:.2}%", stats.hit_rate * 100.0);
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct YamlCacheStats {
    /// Number of cache hits since last reset.
    pub hits: u64,
    /// Number of cache misses since last reset.
    pub misses: u64,
    /// Hit rate as a fraction (0.0 to 1.0).
    pub hit_rate: f64,
    /// Current number of entries in the cache.
    pub size: usize,
    /// Maximum number of entries the cache retains before evicting.
    pub capacity: usize,
}

/// Get current cache statistics.
///
/// Returns the current hit/miss counts, derived hit rate, entry count, and
/// capacity of the process-global YAML-file cache.
///
/// # Example
///
/// ```rust
/// use classic_shared_core::yaml::yaml_cache_stats;
///
/// let stats = yaml_cache_stats();
/// println!("Hits: {}, Misses: {}", stats.hits, stats.misses);
/// println!("Hit rate: {:.1}%", stats.hit_rate * 100.0);
/// ```
pub fn yaml_cache_stats() -> YamlCacheStats {
    GLOBAL_YAML_CACHE.stats()
}

/// Reset cache statistics.
///
/// Resets hit and miss counters to zero. Useful for testing or starting fresh
/// measurements. Never evicts cached entries.
///
/// # Example
///
/// ```rust
/// use classic_shared_core::yaml::{reset_yaml_cache_stats, yaml_cache_stats};
///
/// reset_yaml_cache_stats();
/// let stats = yaml_cache_stats();
/// assert_eq!(stats.hits, 0);
/// assert_eq!(stats.misses, 0);
/// ```
pub fn reset_yaml_cache_stats() {
    GLOBAL_YAML_CACHE.reset_stats();
}

/// A parsed YAML document cached alongside the file's last modification time.
#[derive(Clone)]
pub(super) struct CachedYaml {
    pub(super) data: Arc<Yaml>,
    pub(super) modified: SystemTime,
}

/// Clear the global YAML cache.
///
/// This function clears all cached YAML data. It's primarily useful for
/// testing to ensure clean state between test runs. It does not reset
/// hit/miss counters.
///
/// # Example
/// ```rust,no_run
/// use classic_shared_core::yaml::clear_global_yaml_cache;
///
/// // Clear all cached YAML files
/// clear_global_yaml_cache();
/// ```
pub fn clear_global_yaml_cache() {
    GLOBAL_YAML_CACHE.clear();
}

/// Evict a single path from the process-global YAML-file cache.
///
/// Callers that replace a cached YAML file outside [`YamlOperations`](super::YamlOperations)
/// (for example through Durable Publication) call this immediately after
/// publication so a subsequent [`YamlOperations::load_yaml_file`](super::YamlOperations::load_yaml_file)
/// within the same filesystem timestamp tick observes the new bytes.
///
/// Unrelated cached entries and hit/miss counters are left unchanged, and
/// evicting an uncached path is a no-op.
///
/// # Example
/// ```rust,no_run
/// use classic_shared_core::yaml::invalidate_yaml_cache_entry;
/// use std::path::Path;
///
/// invalidate_yaml_cache_entry(Path::new("CLASSIC Data/CLASSIC Fallout4 Local.yaml"));
/// ```
pub fn invalidate_yaml_cache_entry(path: &Path) {
    GLOBAL_YAML_CACHE.invalidate(path);
}

#[cfg(test)]
#[path = "file_cache_tests.rs"]
mod tests;
