// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::*;
use tempfile::NamedTempFile;

// =========================================================================
// Test-Only Inspection Types & Helpers
// =========================================================================

#[derive(Default, Debug, Clone)]
struct PoolStatistics {
    total_queries: u64,
    cache_hits: u64,
    cache_misses: u64,
    total_connections: u64,
    active_connections: u64,
    cache_evictions: u64,
    cleanup_runs: u64,
    cleanup_removed: u64,
    cleanup_elapsed_total_ns: u64,
    cleanup_elapsed_max_ns: u64,
    eviction_elapsed_total_ns: u64,
    eviction_elapsed_max_ns: u64,
    configured_connection_budget: u64,
    effective_connection_budget: u64,
    active_pool_count: u64,
    min_pool_allocation: u64,
    max_pool_allocation: u64,
    allocation_spread: u64,
    stable_shape_selections: u64,
    stable_shape_padding_pairs: u64,
    stable_shape_bucket_8: u64,
    stable_shape_bucket_16: u64,
    stable_shape_bucket_32: u64,
    stable_shape_bucket_64: u64,
    stable_shape_bucket_128: u64,
    stable_shape_bucket_256: u64,
    stable_shape_bucket_512: u64,
    stable_shape_bucket_1024: u64,
}

trait DatabasePoolTestExt {
    fn pool_registry_strong_count(&self) -> usize;
    fn shares_pool_registry_with(&self, other: &Self) -> bool;
    fn insert_cache_entry(&self, cache_key: CacheKey, entry: CacheEntry);
    fn cache_contains_key(&self, cache_key: &CacheKey) -> bool;
    fn insert_with_eviction(&self, cache_key: CacheKey, value: String, cache_ttl: Duration);
    fn maybe_run_proactive_cleanup(&self, operation_count: u64);
    fn query_template_cache_size(&self) -> usize;
    fn cached_table_presence(&self, path: &std::path::Path) -> Option<bool>;
    fn is_available(&self) -> bool;
    fn cache_size(&self) -> usize;
    fn get_stats(&self) -> Result<PoolStatistics, DatabaseError>;
}

impl DatabasePoolTestExt for DatabasePool {
    fn pool_registry_strong_count(&self) -> usize {
        Arc::strong_count(&self.registry.pools)
    }

    fn shares_pool_registry_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.registry.pools, &other.registry.pools)
    }

    fn insert_cache_entry(&self, cache_key: CacheKey, entry: CacheEntry) {
        self.query_cache.entries.insert(cache_key, entry);
    }

    fn cache_contains_key(&self, cache_key: &CacheKey) -> bool {
        self.query_cache.entries.contains_key(cache_key)
    }

    fn insert_with_eviction(&self, cache_key: CacheKey, value: String, cache_ttl: Duration) {
        self.query_cache
            .insert_with_eviction(cache_key, value, cache_ttl, &self.stats);
    }

    fn maybe_run_proactive_cleanup(&self, operation_count: u64) {
        self.query_cache
            .maybe_run_proactive_cleanup(operation_count, &self.stats);
    }

    fn query_template_cache_size(&self) -> usize {
        self.query_cache.templates.len()
    }

    fn cached_table_presence(&self, path: &std::path::Path) -> Option<bool> {
        self.registry
            .pools
            .get(path)
            .map(|entry| entry.has_active_game_table)
    }

    fn is_available(&self) -> bool {
        !self.registry.pools.is_empty()
    }

    fn cache_size(&self) -> usize {
        self.query_cache.len()
    }

    fn get_stats(&self) -> Result<PoolStatistics, DatabaseError> {
        let allocations: Vec<u64> = self
            .registry
            .pools
            .iter()
            .map(|entry| u64::from(entry.value().pool.options().get_max_connections()))
            .collect();
        let active_pool_count = allocations.len() as u64;
        let effective_connection_budget: u64 = allocations.iter().copied().sum();
        let min_pool_allocation = allocations.iter().copied().min().unwrap_or(0);
        let max_pool_allocation = allocations.iter().copied().max().unwrap_or(0);
        let allocation_spread = max_pool_allocation.saturating_sub(min_pool_allocation);
        let inner = &self.stats.inner;

        Ok(PoolStatistics {
            total_queries: inner.total_queries.load(Ordering::Relaxed),
            cache_hits: inner.cache_hits.load(Ordering::Relaxed),
            cache_misses: inner.cache_misses.load(Ordering::Relaxed),
            total_connections: inner.total_connections.load(Ordering::Relaxed),
            active_connections: inner.active_connections.load(Ordering::Relaxed),
            cache_evictions: inner.cache_evictions.load(Ordering::Relaxed),
            cleanup_runs: inner.cleanup_runs.load(Ordering::Relaxed),
            cleanup_removed: inner.cleanup_removed.load(Ordering::Relaxed),
            cleanup_elapsed_total_ns: inner.cleanup_elapsed_total_ns.load(Ordering::Relaxed),
            cleanup_elapsed_max_ns: inner.cleanup_elapsed_max_ns.load(Ordering::Relaxed),
            eviction_elapsed_total_ns: inner.eviction_elapsed_total_ns.load(Ordering::Relaxed),
            eviction_elapsed_max_ns: inner.eviction_elapsed_max_ns.load(Ordering::Relaxed),
            configured_connection_budget: self.registry.configured_budget as u64,
            effective_connection_budget,
            active_pool_count,
            min_pool_allocation,
            max_pool_allocation,
            allocation_spread,
            stable_shape_selections: inner.stable_shape_selections.load(Ordering::Relaxed),
            stable_shape_padding_pairs: inner.stable_shape_padding_pairs.load(Ordering::Relaxed),
            stable_shape_bucket_8: inner.stable_shape_buckets[0].load(Ordering::Relaxed),
            stable_shape_bucket_16: inner.stable_shape_buckets[1].load(Ordering::Relaxed),
            stable_shape_bucket_32: inner.stable_shape_buckets[2].load(Ordering::Relaxed),
            stable_shape_bucket_64: inner.stable_shape_buckets[3].load(Ordering::Relaxed),
            stable_shape_bucket_128: inner.stable_shape_buckets[4].load(Ordering::Relaxed),
            stable_shape_bucket_256: inner.stable_shape_buckets[5].load(Ordering::Relaxed),
            stable_shape_bucket_512: inner.stable_shape_buckets[6].load(Ordering::Relaxed),
            stable_shape_bucket_1024: inner.stable_shape_buckets[7].load(Ordering::Relaxed),
        })
    }
}

// =========================================================================
// Test Helper Functions
// =========================================================================

/// Create a temporary SQLite database with test table and sample data.
///
/// Returns the temp file handle (which keeps the file alive) and the path.
async fn create_test_database(
    table_name: &str,
    entries: &[(&str, &str, &str)], // (formid, plugin, entry)
) -> Result<(NamedTempFile, PathBuf), DatabaseError> {
    let temp_file =
        NamedTempFile::with_suffix(".db").map_err(|e| DatabaseError::OpenError(e.to_string()))?;
    let db_path = temp_file.path().to_path_buf();

    let conn_str = format!("sqlite://{}?mode=rwc", db_path.display());
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&conn_str)
        .await
        .map_err(|e| DatabaseError::OpenError(e.to_string()))?;

    let create_table_sql = format!(
        "CREATE TABLE IF NOT EXISTS {} (
            formid TEXT NOT NULL,
            plugin TEXT NOT NULL,
            entry TEXT NOT NULL,
            PRIMARY KEY (formid, plugin)
        )",
        table_name
    );
    sqlx::query(sqlx::AssertSqlSafe(create_table_sql.as_str()))
        .execute(&pool)
        .await
        .map_err(|e| DatabaseError::QueryError(e.to_string()))?;

    for (formid, plugin, entry) in entries {
        let insert_sql = format!(
            "INSERT OR REPLACE INTO {} (formid, plugin, entry) VALUES (?, ?, ?)",
            table_name
        );
        sqlx::query(sqlx::AssertSqlSafe(insert_sql.as_str()))
            .bind(*formid)
            .bind(*plugin)
            .bind(*entry)
            .execute(&pool)
            .await
            .map_err(|e| DatabaseError::QueryError(e.to_string()))?;
    }

    pool.close().await;
    Ok((temp_file, db_path))
}

// =========================================================================
// Pool Lifecycle & Connection Budget Allocation Tests
// =========================================================================

/// Test that Arc::strong_count correctly tracks clones of DatabasePool.
#[test]
fn test_database_pool_clone_arc_count() {
    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), "TestGame".to_string());

    assert_eq!(pool.pool_registry_strong_count(), 1);

    let clone1 = pool.clone();
    assert_eq!(pool.pool_registry_strong_count(), 2);
    assert!(pool.shares_pool_registry_with(&clone1));

    let clone2 = pool.clone();
    assert_eq!(pool.pool_registry_strong_count(), 3);

    drop(clone1);
    assert_eq!(pool.pool_registry_strong_count(), 2);

    drop(clone2);
    assert_eq!(pool.pool_registry_strong_count(), 1);
}

/// Test pool creation with default adaptive connection budget.
#[test]
fn test_pool_creation_default_connections() {
    let pool = DatabasePool::new(None, Duration::from_secs(300), "Fallout4".to_string());

    let value = pool.registry.configured_budget;
    assert!(
        (8..=64).contains(&value),
        "max_connections should be clamped between 8 and 64, got {}",
        value
    );
}

/// Test pool creation with custom connection budget and immutable table name.
#[test]
fn test_pool_creation_custom_connections() {
    let pool = DatabasePool::new(Some(16), Duration::from_secs(600), "Skyrim".to_string());

    assert_eq!(pool.registry.configured_budget, 16);
    assert_eq!(pool.game_table, "Skyrim");
}

/// Test pool creation with empty cache and no initial connections.
#[test]
fn test_pool_creation_cache_initialized() {
    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), "TestGame".to_string());

    assert_eq!(pool.cache_size(), 0);
    assert!(!pool.is_available());
}

/// Test pool initialization with valid database file.
#[tokio::test]
async fn test_pool_initialization_with_file() {
    let table_name = "TestTable";
    let entries = [("12345678", "TestPlugin.esp", "Test Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    let result = pool.initialize(vec![db_path]).await;

    assert!(result.is_ok(), "Initialization should succeed: {result:?}");
    assert!(pool.is_available());
    pool.close().await.unwrap();
}

/// Test pool statistics tracking across strict queries.
#[tokio::test]
async fn test_pool_statistics_tracking() {
    let table_name = "StatsTable";
    let entries = [("AABBCCDD", "Stats.esp", "Stats Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let stats = pool.get_stats().unwrap();
    assert_eq!(stats.total_queries, 0);
    assert_eq!(stats.cache_hits, 0);
    assert_eq!(stats.cache_misses, 0);
    assert_eq!(stats.cache_evictions, 0);
    assert_eq!(stats.cleanup_runs, 0);
    assert_eq!(stats.cleanup_removed, 0);
    assert_eq!(stats.cleanup_elapsed_total_ns, 0);
    assert_eq!(stats.cleanup_elapsed_max_ns, 0);
    assert_eq!(stats.eviction_elapsed_total_ns, 0);
    assert_eq!(stats.eviction_elapsed_max_ns, 0);

    let value = pool
        .get_entry_strict("AABBCCDD", "Stats.esp")
        .await
        .unwrap();
    assert_eq!(value, Some("Stats Entry".to_string()));

    let stats_after = pool.get_stats().unwrap();
    assert_eq!(stats_after.total_queries, 1);
    assert_eq!(stats_after.cache_misses, 1);
    assert_eq!(stats_after.cache_evictions, 0);
    assert_eq!(stats_after.cleanup_runs, 0);
    assert_eq!(stats_after.cleanup_removed, 0);

    pool.close().await.unwrap();
}

/// Test pool close and cleanup.
#[tokio::test]
async fn test_pool_close_and_cleanup() {
    let table_name = "CloseTable";
    let entries = [("11111111", "Close.esp", "Close Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let _ = pool
        .get_entry_strict("11111111", "Close.esp")
        .await
        .unwrap();
    assert!(pool.cache_size() > 0);

    pool.close().await.unwrap();
    assert!(!pool.is_available());
    assert_eq!(pool.cache_size(), 0);
}

/// Test global budget distribution with deterministic split across multiple DBs.
#[tokio::test]
async fn test_global_budget_distribution_multi_db() {
    let table_name = "BudgetTable";
    let entries = [("BUDGET01", "Budget.esp", "Budget Entry")];
    let (_temp_file1, db_path1) = create_test_database(table_name, &entries).await.unwrap();
    let (_temp_file2, db_path2) = create_test_database(table_name, &entries).await.unwrap();
    let (_temp_file3, db_path3) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(8), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path1, db_path2, db_path3])
        .await
        .unwrap();

    let stats = pool.get_stats().unwrap();
    assert_eq!(stats.configured_connection_budget, 8);
    assert_eq!(stats.effective_connection_budget, 8);
    assert_eq!(stats.active_pool_count, 3);
    assert_eq!(stats.min_pool_allocation, 2);
    assert_eq!(stats.max_pool_allocation, 3);
    assert_eq!(stats.allocation_spread, 1);

    pool.close().await.unwrap();
}

/// Test low-budget clamp keeps allocations non-zero per active DB.
#[tokio::test]
async fn test_low_budget_clamp_distribution() {
    let table_name = "LowBudgetTable";
    let entries = [("LOWBUD01", "Budget.esp", "Budget Entry")];
    let (_temp_file1, db_path1) = create_test_database(table_name, &entries).await.unwrap();
    let (_temp_file2, db_path2) = create_test_database(table_name, &entries).await.unwrap();
    let (_temp_file3, db_path3) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(2), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path1, db_path2, db_path3])
        .await
        .unwrap();

    let stats = pool.get_stats().unwrap();
    assert_eq!(stats.configured_connection_budget, 2);
    assert_eq!(stats.effective_connection_budget, 3);
    assert_eq!(stats.active_pool_count, 3);
    assert_eq!(stats.min_pool_allocation, 1);
    assert_eq!(stats.max_pool_allocation, 1);
    assert_eq!(stats.allocation_spread, 0);

    pool.close().await.unwrap();
}

// =========================================================================
// Caching, Eviction & Proactive Cleanup Tests
// =========================================================================

/// Test CacheEntry creation and expiration.
#[test]
fn test_cache_entry_creation() {
    let entry = CacheEntry::new("test_value".to_string(), Duration::from_secs(60));
    assert_eq!(entry.value, "test_value");
    assert!(!entry.is_expired());
}

/// Test CacheEntry expiration after TTL.
#[test]
fn test_cache_entry_expiration() {
    let entry = CacheEntry::new("test_value".to_string(), Duration::from_millis(1));
    std::thread::sleep(Duration::from_millis(10));
    assert!(entry.is_expired());
}

/// Test CacheKey creation and lowercase plugin normalization.
#[test]
fn test_cache_key_creation() {
    let key = CacheKey::new("Fallout4", "12345678", "TestMod.esp");
    assert_eq!(key.game_table, "Fallout4");
    assert_eq!(key.formid, "12345678");
    assert_eq!(key.plugin, "testmod.esp");
}

/// Test CacheKey case-insensitive plugin matching.
#[test]
fn test_cache_key_case_insensitive_plugin() {
    let key1 = CacheKey::new("Fallout4", "12345678", "TestMod.ESP");
    let key2 = CacheKey::new("Fallout4", "12345678", "testmod.esp");
    let key3 = CacheKey::new("Fallout4", "12345678", "TESTMOD.ESP");

    assert_eq!(key1.plugin, key2.plugin);
    assert_eq!(key2.plugin, key3.plugin);
    assert_eq!(key1.hash, key2.hash);
    assert_eq!(key2.hash, key3.hash);
    assert_eq!(key1, key2);
    assert_eq!(key2, key3);
}

/// Test CacheKey distinctness for non-equivalent components.
#[test]
fn test_cache_key_distinct_components_are_not_equal() {
    let base = CacheKey::new("Fallout4", "12345678", "TestMod.esp");
    let different_table = CacheKey::new("Skyrim", "12345678", "TestMod.esp");
    let different_formid = CacheKey::new("Fallout4", "87654321", "TestMod.esp");
    let different_plugin = CacheKey::new("Fallout4", "12345678", "OtherMod.esp");

    assert_ne!(base, different_table);
    assert_ne!(base, different_formid);
    assert_ne!(base, different_plugin);
}

/// Test cache hit on second strict lookup.
#[tokio::test]
async fn test_cache_hit_on_second_lookup() {
    let table_name = "CacheHitTable";
    let entries = [("DEADBEEF", "CacheTest.esp", "Cache Test Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(300), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let result1 = pool
        .get_entry_strict("DEADBEEF", "CacheTest.esp")
        .await
        .unwrap();
    assert_eq!(result1, Some("Cache Test Entry".to_string()));

    let stats1 = pool.get_stats().unwrap();
    assert_eq!(stats1.cache_misses, 1);
    assert_eq!(stats1.cache_hits, 0);

    let result2 = pool
        .get_entry_strict("DEADBEEF", "CacheTest.esp")
        .await
        .unwrap();
    assert_eq!(result2, Some("Cache Test Entry".to_string()));

    let stats2 = pool.get_stats().unwrap();
    assert_eq!(stats2.cache_hits, 1);

    pool.close().await.unwrap();
}

/// Verify equivalent hit/miss behavior between single and batch strict lookups.
#[tokio::test]
async fn test_single_and_batch_cache_hit_miss_parity() {
    let table_name = "SingleBatchParityTable";
    let entries = [("PARITY01", "ParityCase.esp", "Parity Value")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let single_pool = DatabasePool::new(Some(4), Duration::from_secs(300), table_name.to_string());
    single_pool.initialize(vec![db_path.clone()]).await.unwrap();
    assert_eq!(
        single_pool
            .get_entry_strict("PARITY01", "ParityCase.esp")
            .await
            .unwrap(),
        Some("Parity Value".to_string())
    );
    assert_eq!(
        single_pool
            .get_entry_strict("PARITY01", "PARITYCASE.ESP")
            .await
            .unwrap(),
        Some("Parity Value".to_string())
    );

    let single_stats = single_pool.get_stats().unwrap();
    assert_eq!(single_stats.cache_misses, 1);
    assert_eq!(single_stats.cache_hits, 1);
    single_pool.close().await.unwrap();

    let batch_pool = DatabasePool::new(Some(4), Duration::from_secs(300), table_name.to_string());
    batch_pool.initialize(vec![db_path]).await.unwrap();

    let first_batch = batch_pool
        .get_entries_batch_strict(
            vec![("PARITY01".to_string(), "ParityCase.esp".to_string())],
            100,
        )
        .await
        .unwrap();
    assert_eq!(
        first_batch.get("PARITY01:ParityCase.esp"),
        Some(&"Parity Value".to_string())
    );

    let second_batch = batch_pool
        .get_entries_batch_strict(
            vec![("PARITY01".to_string(), "PARITYCASE.ESP".to_string())],
            100,
        )
        .await
        .unwrap();
    assert_eq!(
        second_batch.get("PARITY01:PARITYCASE.ESP"),
        Some(&"Parity Value".to_string())
    );

    let batch_stats = batch_pool.get_stats().unwrap();
    assert_eq!(batch_stats.cache_misses, 1);
    assert_eq!(batch_stats.cache_hits, 1);
    batch_pool.close().await.unwrap();
}

/// Test cache clear with expired_only=false.
#[tokio::test]
async fn test_cache_clear_all() {
    let table_name = "ClearAllTable";
    let entries = [
        ("00000001", "Test1.esp", "Entry 1"),
        ("00000002", "Test2.esp", "Entry 2"),
    ];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(300), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let _ = pool.get_entry_strict("00000001", "Test1.esp").await.unwrap();
    let _ = pool.get_entry_strict("00000002", "Test2.esp").await.unwrap();
    assert!(pool.cache_size() >= 2);

    let removed = pool.clear_cache(false);
    assert!(removed >= 2);
    assert_eq!(pool.cache_size(), 0);

    pool.close().await.unwrap();
}

/// Test cache clear with expired_only=true.
#[tokio::test]
async fn test_cache_clear_expired_only() {
    let pool = DatabasePool::new(Some(4), Duration::from_secs(300), "TestTable".to_string());

    let expired_key = CacheKey::new("TestTable", "expired", "plugin");
    let fresh_key = CacheKey::new("TestTable", "fresh", "plugin");

    pool.insert_cache_entry(
        expired_key,
        CacheEntry::new("expired_value".to_string(), Duration::from_millis(1)),
    );
    pool.insert_cache_entry(
        fresh_key.clone(),
        CacheEntry::new("fresh_value".to_string(), Duration::from_secs(300)),
    );

    std::thread::sleep(Duration::from_millis(10));

    assert_eq!(pool.cache_size(), 2);

    let removed = pool.clear_cache(true);
    assert_eq!(removed, 1);
    assert_eq!(pool.cache_size(), 1);
    assert!(pool.cache_contains_key(&fresh_key));
}

/// Test short cache TTL expires cached lookup entries.
#[tokio::test]
async fn test_cache_ttl_expiration_with_short_ttl() {
    let table_name = "TtlTable";
    let entries = [("TTLTEST1", "Ttl.esp", "TTL Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_millis(10), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let _ = pool.get_entry_strict("TTLTEST1", "Ttl.esp").await.unwrap();
    assert_eq!(pool.cache_size(), 1);

    std::thread::sleep(Duration::from_millis(20));

    let removed = pool.clear_cache(true);
    assert_eq!(removed, 1);
    assert_eq!(pool.cache_size(), 0);

    pool.close().await.unwrap();
}

/// Test deterministic oldest-first eviction when cache exceeds capacity.
#[test]
fn test_cache_eviction_deterministic_oldest_first() {
    let pool = DatabasePool::with_cache_config(
        Some(4),
        QueryCacheConfig {
            capacity: 2,
            ..QueryCacheConfig::default_with_ttl(Duration::from_secs(300))
        },
        "TestTable".to_string(),
    );

    pool.insert_with_eviction(
        CacheKey::new("TestTable", "00000001", "plugin.esp"),
        "Entry 1".to_string(),
        Duration::from_secs(300),
    );
    pool.insert_with_eviction(
        CacheKey::new("TestTable", "00000002", "plugin.esp"),
        "Entry 2".to_string(),
        Duration::from_secs(300),
    );
    pool.insert_with_eviction(
        CacheKey::new("TestTable", "00000003", "plugin.esp"),
        "Entry 3".to_string(),
        Duration::from_secs(300),
    );

    assert_eq!(pool.cache_size(), 2);
    assert!(!pool.cache_contains_key(&CacheKey::new("TestTable", "00000001", "plugin.esp")));
    assert!(pool.cache_contains_key(&CacheKey::new("TestTable", "00000002", "plugin.esp")));
    assert!(pool.cache_contains_key(&CacheKey::new("TestTable", "00000003", "plugin.esp")));

    let stats = pool.get_stats().unwrap();
    assert_eq!(stats.cache_evictions, 1);
}

/// Test capacity bound enforcement under sustained inserts.
#[tokio::test]
async fn test_cache_capacity_bound_under_sustained_inserts() {
    let table_name = "CapacityTable";
    let entries: Vec<_> = (0..20)
        .map(|i| {
            (
                format!("CAP{:06}", i),
                "Cap.esp".to_string(),
                format!("Entry {}", i),
            )
        })
        .collect();
    let entries_refs: Vec<(&str, &str, &str)> = entries
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    let (_temp_file, db_path) = create_test_database(table_name, &entries_refs)
        .await
        .unwrap();

    let pool = DatabasePool::with_cache_config(
        Some(4),
        QueryCacheConfig {
            capacity: 5,
            ..QueryCacheConfig::default_with_ttl(Duration::from_secs(300))
        },
        table_name.to_string(),
    );
    pool.initialize(vec![db_path]).await.unwrap();

    for (formid, plugin, _) in &entries {
        let _ = pool.get_entry_strict(formid, plugin).await.unwrap();
    }

    assert!(pool.cache_size() <= 5);

    let stats = pool.get_stats().unwrap();
    assert!(stats.cache_evictions >= 15);

    pool.close().await.unwrap();
}

/// Test hybrid proactive cleanup trigger uses threshold and interval gate.
#[test]
fn test_hybrid_proactive_cleanup_threshold_and_interval() {
    let pool = DatabasePool::with_cache_config(
        Some(4),
        QueryCacheConfig {
            cleanup_threshold: 3,
            cleanup_interval: Duration::from_secs(1),
            ..QueryCacheConfig::default_with_ttl(Duration::from_secs(300))
        },
        "TestTable".to_string(),
    );

    pool.insert_cache_entry(
        CacheKey::new("TestTable", "expired1", "plugin"),
        CacheEntry::new("expired1".to_string(), Duration::from_millis(1)),
    );
    pool.insert_cache_entry(
        CacheKey::new("TestTable", "expired2", "plugin"),
        CacheEntry::new("expired2".to_string(), Duration::from_millis(1)),
    );
    std::thread::sleep(Duration::from_millis(10));

    // Below threshold: should not run.
    pool.maybe_run_proactive_cleanup(2);
    assert_eq!(pool.get_stats().unwrap().cleanup_runs, 0);

    // Meets threshold but interval gate has not elapsed yet.
    pool.maybe_run_proactive_cleanup(1);
    assert_eq!(pool.get_stats().unwrap().cleanup_runs, 0);

    // Once interval elapsed, cleanup should execute and remove expired entries.
    std::thread::sleep(Duration::from_millis(1_100));
    pool.maybe_run_proactive_cleanup(1);
    let stats_after = pool.get_stats().unwrap();
    assert_eq!(stats_after.cleanup_runs, 1);
    assert!(stats_after.cleanup_removed >= 2);
    assert!(stats_after.cleanup_elapsed_total_ns > 0);
    assert!(stats_after.cleanup_elapsed_max_ns > 0);
}

#[test]
fn test_preferred_eviction_target_for_large_capacity() {
    assert_eq!(QueryCache::preferred_eviction_target(2048), 2048);
    assert_eq!(QueryCache::preferred_eviction_target(30_000), 28_125);
}

// =========================================================================
// Strict Query, Stable Batch Bucket & SQL Template Tests
// =========================================================================

/// Test get_entry_strict returns correct value for existing FormID.
#[tokio::test]
async fn test_formid_lookup_hit() {
    let table_name = "LookupTable";
    let entries = [(
        "ABCD1234",
        "TestMod.esp",
        "This is a test entry for FormID lookup",
    )];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let result = pool
        .get_entry_strict("ABCD1234", "TestMod.esp")
        .await
        .unwrap();
    assert_eq!(
        result,
        Some("This is a test entry for FormID lookup".to_string())
    );

    pool.close().await.unwrap();
}

/// Test get_entry_strict returns None for non-existent FormID.
#[tokio::test]
async fn test_formid_lookup_miss() {
    let table_name = "MissTable";
    let entries = [("11111111", "Existing.esp", "Existing Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let result = pool
        .get_entry_strict("99999999", "NonExistent.esp")
        .await
        .unwrap();
    assert_eq!(result, None);

    pool.close().await.unwrap();
}

/// Test strict batch FormID query.
#[tokio::test]
async fn test_batch_formid_query() {
    let table_name = "BatchTable";
    let entries = [
        ("BATCH001", "Batch.esp", "Entry 1"),
        ("BATCH002", "Batch.esp", "Entry 2"),
        ("BATCH003", "Batch.esp", "Entry 3"),
        ("BATCH004", "OtherMod.esp", "Entry 4"),
    ];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let pairs = vec![
        ("BATCH001".to_string(), "Batch.esp".to_string()),
        ("BATCH002".to_string(), "Batch.esp".to_string()),
        ("BATCH003".to_string(), "Batch.esp".to_string()),
        ("BATCH004".to_string(), "OtherMod.esp".to_string()),
        ("NOTEXIST".to_string(), "Missing.esp".to_string()),
    ];

    let results = pool.get_entries_batch_strict(pairs, 100).await.unwrap();

    assert_eq!(results.len(), 4);
    assert_eq!(
        results.get("BATCH001:Batch.esp"),
        Some(&"Entry 1".to_string())
    );
    assert_eq!(
        results.get("BATCH002:Batch.esp"),
        Some(&"Entry 2".to_string())
    );
    assert_eq!(
        results.get("BATCH003:Batch.esp"),
        Some(&"Entry 3".to_string())
    );
    assert_eq!(
        results.get("BATCH004:OtherMod.esp"),
        Some(&"Entry 4".to_string())
    );
    assert_eq!(results.get("NOTEXIST:Missing.esp"), None);

    pool.close().await.unwrap();
}

/// Test batch query with case-insensitive plugin matching.
#[tokio::test]
async fn test_batch_query_case_insensitive_plugin() {
    let table_name = "CaseTable";
    let entries = [("CASE0001", "TestMod.esp", "Case Test Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let pairs = vec![("CASE0001".to_string(), "TESTMOD.ESP".to_string())];
    let results = pool.get_entries_batch_strict(pairs, 100).await.unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(
        results.get("CASE0001:TESTMOD.ESP"),
        Some(&"Case Test Entry".to_string())
    );

    pool.close().await.unwrap();
}

/// Test batch query with empty input.
#[tokio::test]
async fn test_batch_query_empty_input() {
    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), "TestTable".to_string());
    let results = pool.get_entries_batch_strict(vec![], 100).await.unwrap();
    assert!(results.is_empty());
}

/// Test stable-shape padding for partial/final chunks.
#[tokio::test]
async fn test_batch_query_partial_final_chunk_padding_stats() {
    let table_name = "StablePaddingTable";
    let entries: Vec<_> = (0..17)
        .map(|i| {
            (
                format!("PAD{:04}", i),
                "Stable.esp".to_string(),
                format!("Stable Entry {}", i),
            )
        })
        .collect();
    let entries_refs: Vec<(&str, &str, &str)> = entries
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    let (_temp_file, db_path) = create_test_database(table_name, &entries_refs)
        .await
        .unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let pairs: Vec<(String, String)> = entries
        .iter()
        .map(|(formid, plugin, _)| (formid.clone(), plugin.clone()))
        .collect();
    let results = pool.get_entries_batch_strict(pairs, 10).await.unwrap();
    assert_eq!(results.len(), 17);

    let stats = pool.get_stats().unwrap();
    assert_eq!(stats.stable_shape_selections, 2);
    assert_eq!(stats.stable_shape_bucket_16, 1);
    assert_eq!(stats.stable_shape_bucket_8, 1);
    assert_eq!(stats.stable_shape_padding_pairs, 7);

    pool.close().await.unwrap();
}

/// Test mixed hit/miss mapping preserves caller-visible output keys.
#[tokio::test]
async fn test_batch_query_mixed_hit_miss_preserves_output_keys() {
    let table_name = "MixedMappingTable";
    let entries = [("MIX0001", "Mix.esp", "Mixed Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();

    let pairs = vec![
        ("MIX0001".to_string(), "MIX.ESP".to_string()),
        ("MIX0001".to_string(), "mix.esp".to_string()),
        ("MISSING".to_string(), "Mix.esp".to_string()),
    ];
    let results = pool.get_entries_batch_strict(pairs, 10).await.unwrap();

    assert_eq!(results.len(), 2);
    assert_eq!(
        results.get("MIX0001:MIX.ESP"),
        Some(&"Mixed Entry".to_string())
    );
    assert_eq!(
        results.get("MIX0001:mix.esp"),
        Some(&"Mixed Entry".to_string())
    );
    assert!(!results.contains_key("MISSING:Mix.esp"));

    pool.close().await.unwrap();
}

/// Test UNION ALL query builder.
#[test]
fn test_build_union_all_query() {
    let query_empty = DatabasePool::build_union_all_query("TestTable", 0, false);
    assert!(query_empty.is_empty());

    let query_single = DatabasePool::build_union_all_query("Fallout4", 1, false);
    assert!(query_single.contains("SELECT formid, plugin, entry FROM Fallout4"));
    assert!(!query_single.contains("UNION ALL"));
    assert!(!query_single.contains("COLLATE nocase"));

    let query_multi = DatabasePool::build_union_all_query("Skyrim", 3, true);
    assert_eq!(query_multi.matches("UNION ALL").count(), 2);
    assert!(query_multi.contains("SELECT formid, plugin, entry FROM Skyrim"));
    assert!(query_multi.contains("COLLATE nocase"));
}

/// Game table names must be safe unquoted SQLite identifiers because they are
/// interpolated into SQL strings.
#[test]
fn test_validate_table_identifier() {
    let valid = [
        "Fallout4",
        "Skyrim",
        "FalloutNewVegas",
        "TestGame",
        "_underscore_first",
        "a",
        "A1_b2_C3",
    ];
    for name in valid {
        assert!(
            DatabasePool::validate_table_identifier(name).is_ok(),
            "expected {name:?} to be accepted as a table identifier"
        );
    }

    let invalid = [
        "",
        " ",
        "Fallout 4",
        "Fallout-4",
        "1starts_with_digit",
        "has;semicolon",
        "x; DROP TABLE y--",
        "quoted\"name",
        "dot.table",
        "weird`char",
        "table(",
    ];
    for name in invalid {
        let err = DatabasePool::validate_table_identifier(name);
        assert!(
            matches!(err, Err(DatabaseError::InvalidTableIdentifier(ref got)) if got == name),
            "expected {name:?} to be rejected with InvalidTableIdentifier, got {err:?}"
        );
    }
}

#[test]
fn test_select_stable_bucket_len_boundaries() {
    assert_eq!(DatabasePool::select_stable_bucket_len(0), 0);
    assert_eq!(DatabasePool::select_stable_bucket_len(7), 8);
    assert_eq!(DatabasePool::select_stable_bucket_len(8), 8);
    assert_eq!(DatabasePool::select_stable_bucket_len(9), 16);
    assert_eq!(DatabasePool::select_stable_bucket_len(15), 16);
    assert_eq!(DatabasePool::select_stable_bucket_len(16), 16);
    assert_eq!(DatabasePool::select_stable_bucket_len(17), 32);
    assert_eq!(DatabasePool::select_stable_bucket_len(31), 32);
    assert_eq!(DatabasePool::select_stable_bucket_len(32), 32);
    assert_eq!(DatabasePool::select_stable_bucket_len(33), 64);
    assert_eq!(DatabasePool::select_stable_bucket_len(63), 64);
    assert_eq!(DatabasePool::select_stable_bucket_len(64), 64);
    assert_eq!(DatabasePool::select_stable_bucket_len(65), 128);
    assert_eq!(DatabasePool::select_stable_bucket_len(127), 128);
    assert_eq!(DatabasePool::select_stable_bucket_len(128), 128);
    assert_eq!(DatabasePool::select_stable_bucket_len(129), 256);
    assert_eq!(DatabasePool::select_stable_bucket_len(255), 256);
    assert_eq!(DatabasePool::select_stable_bucket_len(256), 256);
    assert_eq!(DatabasePool::select_stable_bucket_len(257), 512);
    assert_eq!(DatabasePool::select_stable_bucket_len(511), 512);
    assert_eq!(DatabasePool::select_stable_bucket_len(512), 512);
    assert_eq!(DatabasePool::select_stable_bucket_len(513), 1024);
    assert_eq!(DatabasePool::select_stable_bucket_len(1023), 1024);
    assert_eq!(DatabasePool::select_stable_bucket_len(1024), 1024);
    assert_eq!(DatabasePool::select_stable_bucket_len(1025), 1024);
}

#[test]
fn test_pad_batch_to_bucket_partial_chunk() {
    let batch = vec![
        (
            "PAD0001".to_string(),
            "Pad.esp".to_string(),
            "pad.esp".to_string(),
        ),
        (
            "PAD0002".to_string(),
            "Pad.esp".to_string(),
            "pad.esp".to_string(),
        ),
        (
            "PAD0003".to_string(),
            "Pad.esp".to_string(),
            "pad.esp".to_string(),
        ),
    ];

    let padded = DatabasePool::pad_batch_to_bucket(&batch, 8);
    assert_eq!(padded.len(), 8);
    assert_eq!(padded[0], batch[0]);
    assert_eq!(padded[1], batch[1]);
    assert_eq!(padded[2], batch[2]);
    assert_eq!(padded.last(), Some(&batch[2]));
}

#[test]
fn test_query_template_reuse_by_bucket_and_table() {
    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), "TestTable".to_string());
    let first = pool
        .query_cache
        .get_or_build_template("Fallout4", 16, false);
    let second = pool
        .query_cache
        .get_or_build_template("Fallout4", 16, false);
    let third = pool.query_cache.get_or_build_template("Skyrim", 16, false);
    let fourth = pool.query_cache.get_or_build_template("Fallout4", 16, true);

    assert_eq!(first, second);
    assert_ne!(first, third);
    assert_ne!(first, fourth);
    assert_eq!(pool.query_template_cache_size(), 3);
}

// =========================================================================
// Strict Error Handling & Lifecycle Edge Cases
// =========================================================================

/// Test initialization fails strictly on missing or vanished database files.
#[tokio::test]
async fn test_init_missing_database_file() {
    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), "TestTable".to_string());
    let result = pool
        .initialize(vec![PathBuf::from("/nonexistent/path/database.db")])
        .await;

    assert!(matches!(result, Err(DatabaseError::OpenError(_))));
    assert!(!pool.is_available());
}

/// Test initialization fails strictly and leaves no partial pools when one path vanishes.
#[tokio::test]
async fn test_init_fails_strictly_when_one_candidate_vanishes() {
    let table_name = "VanishTable";
    let entries = [("12345678", "TestPlugin.esp", "Test Entry")];
    let (_temp_file, valid_path) = create_test_database(table_name, &entries).await.unwrap();
    let missing_path = PathBuf::from("/nonexistent/path/vanished.db");

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    let result = pool.initialize(vec![valid_path, missing_path]).await;

    assert!(matches!(result, Err(DatabaseError::OpenError(_))));
    assert!(!pool.is_available());
}

/// Test strict query on uninitialized pool fails rather than returning None.
#[tokio::test]
async fn test_strict_query_on_uninitialized_pool_errors() {
    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), "TestTable".to_string());

    let result = pool.get_entry_strict("12345678", "Test.esp").await;
    assert!(matches!(result, Err(DatabaseError::QueryError(_))));
}

/// Test strict query after pool close fails rather than returning None.
#[tokio::test]
async fn test_strict_query_on_closed_pool_errors() {
    let table_name = "ClosedTable";
    let entries = [("CLOSED01", "Closed.esp", "Closed Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path]).await.unwrap();
    pool.close().await.unwrap();

    let result = pool.get_entry_strict("CLOSED01", "Closed.esp").await;
    assert!(matches!(result, Err(DatabaseError::QueryError(_))));
}

// =========================================================================
// Constants, Error Types, Multi-DB & Cached Table Presence Tests
// =========================================================================

/// Test internal tuning constant values and ordering.
#[test]
fn test_ttl_constants() {
    assert_eq!(DEFAULT_CACHE_TTL_SECS, 300);
    assert_eq!(BATCH_CACHE_TTL_SECS, 1800);
    assert_eq!(DEFAULT_QUERY_CACHE_CAPACITY, 20_000);
    assert_eq!(MIN_QUERY_CACHE_CAPACITY, 1);
    assert_eq!(DEFAULT_CACHE_CLEANUP_OP_THRESHOLD, 2048);
    assert_eq!(DEFAULT_CACHE_CLEANUP_INTERVAL_SECS, 30);

    const _: () = assert!(DEFAULT_CACHE_TTL_SECS < BATCH_CACHE_TTL_SECS);
    const _: () = assert!(MIN_QUERY_CACHE_CAPACITY < DEFAULT_QUERY_CACHE_CAPACITY);
    const _: () = assert!(DEFAULT_QUERY_CACHE_CAPACITY < MAX_QUERY_CACHE_CAPACITY);
    const _: () = assert!(MIN_CACHE_CLEANUP_OP_THRESHOLD < DEFAULT_CACHE_CLEANUP_OP_THRESHOLD);
    const _: () = assert!(DEFAULT_CACHE_CLEANUP_OP_THRESHOLD < MAX_CACHE_CLEANUP_OP_THRESHOLD);
    const _: () = assert!(MIN_CACHE_CLEANUP_INTERVAL_SECS < DEFAULT_CACHE_CLEANUP_INTERVAL_SECS);
    const _: () = assert!(DEFAULT_CACHE_CLEANUP_INTERVAL_SECS < MAX_CACHE_CLEANUP_INTERVAL_SECS);
}

/// Test DatabaseError display strings.
#[test]
fn test_database_error_display() {
    let open_err = DatabaseError::OpenError("connection failed".to_string());
    assert!(open_err.to_string().contains("Failed to open database"));

    let query_err = DatabaseError::QueryError("syntax error".to_string());
    assert!(query_err.to_string().contains("Query execution failed"));

    let invalid_table = DatabaseError::InvalidTableIdentifier("bad table".to_string());
    assert!(
        invalid_table
            .to_string()
            .contains("Invalid game table identifier")
    );
}

/// Test PoolStatistics default and clone.
#[test]
fn test_pool_statistics_default_and_clone() {
    let stats = PoolStatistics::default();
    assert_eq!(stats.total_queries, 0);
    assert_eq!(stats.cache_hits, 0);
    assert_eq!(stats.cache_misses, 0);
    assert_eq!(stats.total_connections, 0);
    assert_eq!(stats.active_connections, 0);
    assert_eq!(stats.cache_evictions, 0);
    assert_eq!(stats.cleanup_runs, 0);
    assert_eq!(stats.cleanup_removed, 0);
    assert_eq!(stats.cleanup_elapsed_total_ns, 0);
    assert_eq!(stats.cleanup_elapsed_max_ns, 0);
    assert_eq!(stats.eviction_elapsed_total_ns, 0);
    assert_eq!(stats.eviction_elapsed_max_ns, 0);
    assert_eq!(stats.configured_connection_budget, 0);
    assert_eq!(stats.effective_connection_budget, 0);
    assert_eq!(stats.active_pool_count, 0);
    assert_eq!(stats.min_pool_allocation, 0);
    assert_eq!(stats.max_pool_allocation, 0);
    assert_eq!(stats.allocation_spread, 0);
    assert_eq!(stats.stable_shape_selections, 0);
    assert_eq!(stats.stable_shape_padding_pairs, 0);
    assert_eq!(stats.stable_shape_bucket_8, 0);
    assert_eq!(stats.stable_shape_bucket_16, 0);
    assert_eq!(stats.stable_shape_bucket_32, 0);
    assert_eq!(stats.stable_shape_bucket_64, 0);
    assert_eq!(stats.stable_shape_bucket_128, 0);
    assert_eq!(stats.stable_shape_bucket_256, 0);
    assert_eq!(stats.stable_shape_bucket_512, 0);
    assert_eq!(stats.stable_shape_bucket_1024, 0);

    let populated = PoolStatistics {
        total_queries: 100,
        cache_hits: 75,
        cache_evictions: 2,
        ..Default::default()
    };
    let cloned = populated.clone();
    assert_eq!(cloned.total_queries, 100);
    assert_eq!(cloned.cache_hits, 75);
    assert_eq!(cloned.cache_evictions, 2);
}

/// Test querying across multiple database files.
#[tokio::test]
async fn test_multi_database_query() {
    let table_name = "MultiTable";

    let entries1 = [
        ("MULTI001", "Multi.esp", "Entry from DB1"),
        ("MULTI002", "Multi.esp", "Entry 2 from DB1"),
    ];
    let (_temp_file1, db_path1) = create_test_database(table_name, &entries1).await.unwrap();

    let entries2 = [
        ("MULTI003", "Multi.esp", "Entry from DB2"),
        ("MULTI004", "Multi.esp", "Entry 2 from DB2"),
    ];
    let (_temp_file2, db_path2) = create_test_database(table_name, &entries2).await.unwrap();

    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), table_name.to_string());
    pool.initialize(vec![db_path1, db_path2]).await.unwrap();

    assert_eq!(
        pool.get_entry_strict("MULTI001", "Multi.esp")
            .await
            .unwrap(),
        Some("Entry from DB1".to_string())
    );
    assert_eq!(
        pool.get_entry_strict("MULTI003", "Multi.esp")
            .await
            .unwrap(),
        Some("Entry from DB2".to_string())
    );

    pool.close().await.unwrap();
}

/// Verify internal scan-workload defaults match the multi-database scan contract.
#[test]
fn test_scan_workload_pool_defaults() {
    let pool = DatabasePool::new_scan_workload("Fallout4".to_string());
    let expected_budget = (num_cpus::get() * 4).clamp(8, 64);

    assert_eq!(pool.registry.configured_budget, expected_budget);
    assert_eq!(pool.query_cache.capacity, 30_000);
    assert_eq!(pool.query_cache.ttl, Duration::from_secs(1800));
    assert_eq!(pool.query_cache.cleanup_threshold, 4_096);
    assert_eq!(pool.query_cache.cleanup_interval, Duration::from_secs(300));
    assert_eq!(pool.game_table, "Fallout4");
}

/// Verify read-only sqlite_schema table presence is cached per pool during initialize().
#[tokio::test]
async fn test_cached_table_presence_recorded_on_initialize() {
    let (_fo4_file, fo4_path) =
        create_test_database("Fallout4", &[("00000001", "Fallout4.esm", "Test")])
            .await
            .unwrap();
    let (_skyrim_file, skyrim_path) =
        create_test_database("Skyrim", &[("00000002", "Skyrim.esm", "Dragon")])
            .await
            .unwrap();

    let pool = DatabasePool::new_scan_workload("Fallout4".to_string());
    pool.initialize(vec![fo4_path.clone(), skyrim_path.clone()])
        .await
        .unwrap();

    assert_eq!(pool.cached_table_presence(&fo4_path), Some(true));
    assert_eq!(pool.cached_table_presence(&skyrim_path), Some(false));

    pool.close().await.unwrap();
    assert_eq!(pool.cached_table_presence(&fo4_path), None);
}
