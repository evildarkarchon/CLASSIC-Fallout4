//! Internal async SQLite connection pool with sqlx (crate-private).
//!
//! Backs [`crate::FormIdValueLookup`] with:
//! - Built-in connection pooling with sqlx (read-only)
//! - Global connection-budget allocation across multiple database files
//! - TTL-based bounded caching with deterministic eviction and proactive cleanup
//! - Stable-shape `UNION ALL` batch query optimization and SQL template reuse
//! - Cached read-only `sqlite_schema` table-presence probing at pool open time

use dashmap::DashMap;
use futures::future::join_all;
use log::{debug, info, warn};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use thiserror::Error;

/// Default cache TTL for single-database lookup handles (5 minutes).
pub(crate) const DEFAULT_CACHE_TTL_SECS: u64 = 300;

/// Extended cache TTL for multi-database scan workloads (30 minutes).
pub(crate) const BATCH_CACHE_TTL_SECS: u64 = 1800;

/// Default maximum number of entries allowed in the query cache.
pub(crate) const DEFAULT_QUERY_CACHE_CAPACITY: usize = 20_000;

/// Minimum allowed query cache capacity.
pub(crate) const MIN_QUERY_CACHE_CAPACITY: usize = 1;

/// Maximum allowed query cache capacity.
pub(crate) const MAX_QUERY_CACHE_CAPACITY: usize = 1_000_000;

/// Default number of lookup operations before proactive cleanup is considered.
pub(crate) const DEFAULT_CACHE_CLEANUP_OP_THRESHOLD: u64 = 2048;

/// Minimum allowed cleanup operation threshold.
pub(crate) const MIN_CACHE_CLEANUP_OP_THRESHOLD: u64 = 1;

/// Maximum allowed cleanup operation threshold.
pub(crate) const MAX_CACHE_CLEANUP_OP_THRESHOLD: u64 = 100_000;

/// Default minimum cleanup interval in seconds.
pub(crate) const DEFAULT_CACHE_CLEANUP_INTERVAL_SECS: u64 = 30;

/// Minimum allowed proactive cleanup interval in seconds.
pub(crate) const MIN_CACHE_CLEANUP_INTERVAL_SECS: u64 = 1;

/// Maximum allowed proactive cleanup interval in seconds.
pub(crate) const MAX_CACHE_CLEANUP_INTERVAL_SECS: u64 = 300;

const STABLE_BATCH_BUCKETS: [usize; 8] = [8, 16, 32, 64, 128, 256, 512, 1024];
const MAX_STABLE_BATCH_BUCKET: usize = 1024;
const BULK_EVICTION_MIN_CAPACITY: usize = 4_096;
const BULK_EVICTION_DIVISOR: usize = 16;
const BULK_EVICTION_MIN_BATCH: usize = 256;
const BULK_EVICTION_MAX_BATCH: usize = 4_096;

/// Scan-workload query cache capacity owned internally by `FormIdValueLookup::sqlite_databases`.
const SCAN_WORKLOAD_CACHE_CAPACITY: usize = 30_000;
/// Scan-workload query cache TTL in seconds (`1800s`).
const SCAN_WORKLOAD_CACHE_TTL_SECS: u64 = BATCH_CACHE_TTL_SECS;
/// Scan-workload proactive cleanup operation threshold.
const SCAN_WORKLOAD_CLEANUP_THRESHOLD: u64 = 4_096;
/// Scan-workload proactive cleanup interval in seconds (`300s`).
const SCAN_WORKLOAD_CLEANUP_INTERVAL_SECS: u64 = 300;

/// Internal error type for SQLite pool initialization and strict query execution.
#[derive(Debug, Error)]
pub(crate) enum DatabaseError {
    /// Failed to open or initialize a database connection.
    #[error("Failed to open database: {0}")]
    OpenError(String),

    /// Query execution encountered an error.
    #[error("Query execution failed: {0}")]
    QueryError(String),

    /// SQLx library error occurred.
    #[error("Sqlx error: {0}")]
    SqlxError(#[from] sqlx::Error),

    /// Game table name failed SQL-identifier validation. The table name is
    /// interpolated directly into SQL strings (SQLite cannot bind identifiers
    /// as query parameters), so an unsafe value is rejected to prevent SQL
    /// injection rather than forwarded to `AssertSqlSafe`.
    #[error("Invalid game table identifier (rejected to prevent SQL injection): {0:?}")]
    InvalidTableIdentifier(String),
}

/// Cache entry with TTL support.
#[derive(Clone, Debug)]
pub(crate) struct CacheEntry {
    /// Cached value (database query result).
    pub(crate) value: String,
    /// Timestamp when this cache entry was created.
    pub(crate) created_at: Instant,
    /// Expiration timestamp for this cache entry.
    pub(crate) expires_at: Instant,
}

impl CacheEntry {
    /// Create a new cache entry with the given value and time-to-live duration.
    pub(crate) fn new(value: String, ttl: Duration) -> Self {
        let now = Instant::now();
        Self {
            value,
            created_at: now,
            expires_at: now + ttl,
        }
    }

    /// Check if this cache entry has expired.
    pub(crate) fn is_expired(&self) -> bool {
        Instant::now() > self.expires_at
    }
}

/// Optimized cache key using a pre-computed hash for faster lookups.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CacheKey {
    /// Pre-computed hash of (game_table, formid, plugin).
    hash: u64,
    /// Game table name for collision resolution.
    game_table: String,
    /// FormID for collision resolution.
    formid: String,
    /// Normalized lowercase plugin name for collision resolution.
    plugin: String,
}

impl CacheKey {
    fn build_hash(game_table: &str, formid: &str, normalized_plugin: &str) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        let mut hasher = DefaultHasher::new();
        game_table.hash(&mut hasher);
        formid.hash(&mut hasher);
        normalized_plugin.hash(&mut hasher);
        hasher.finish()
    }

    /// Normalize plugin names for case-insensitive cache matching.
    pub(crate) fn normalize_plugin(plugin: &str) -> String {
        plugin.to_lowercase()
    }

    /// Create a key when the plugin component is already normalized.
    pub(crate) fn from_normalized_plugin(
        game_table: &str,
        formid: &str,
        normalized_plugin: &str,
    ) -> Self {
        Self {
            hash: Self::build_hash(game_table, formid, normalized_plugin),
            game_table: game_table.to_string(),
            formid: formid.to_string(),
            plugin: normalized_plugin.to_string(),
        }
    }

    /// Create a new cache key from components.
    pub(crate) fn new(game_table: &str, formid: &str, plugin: &str) -> Self {
        let normalized_plugin = Self::normalize_plugin(plugin);
        Self::from_normalized_plugin(game_table, formid, &normalized_plugin)
    }

    fn tie_break_key(&self) -> (&str, &str, &str) {
        (&self.game_table, &self.formid, &self.plugin)
    }
}

impl Hash for CacheKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash.hash(state);
    }
}

#[derive(Debug, Clone)]
struct ConnectionAllocationPlan {
    configured_budget: usize,
    effective_budget: usize,
    allocations: Vec<(PathBuf, usize)>,
}

struct ConnectionAllocator;

impl ConnectionAllocator {
    fn calculate_max_connections() -> usize {
        let cpus = num_cpus::get();
        let optimal = cpus * 4; // 4 connections per CPU core for async I/O
        optimal.clamp(8, 64)
    }

    fn derive_allocation(
        configured_budget: usize,
        db_paths: &[PathBuf],
    ) -> ConnectionAllocationPlan {
        if db_paths.is_empty() {
            return ConnectionAllocationPlan {
                configured_budget,
                effective_budget: 0,
                allocations: Vec::new(),
            };
        }

        let mut ordered_paths = db_paths.to_vec();
        ordered_paths.sort();
        ordered_paths.dedup();

        let active_count = ordered_paths.len();
        let effective_budget = configured_budget.max(active_count);
        let base = effective_budget / active_count;
        let remainder = effective_budget % active_count;

        let allocations = ordered_paths
            .into_iter()
            .enumerate()
            .map(|(idx, path)| {
                let allocation = base + usize::from(idx < remainder);
                (path, allocation)
            })
            .collect();

        ConnectionAllocationPlan {
            configured_budget,
            effective_budget,
            allocations,
        }
    }
}

#[derive(Default)]
struct PoolStatsInner {
    total_queries: AtomicU64,
    cache_hits: AtomicU64,
    cache_misses: AtomicU64,
    total_connections: AtomicU64,
    active_connections: AtomicU64,
    cache_evictions: AtomicU64,
    cleanup_runs: AtomicU64,
    cleanup_removed: AtomicU64,
    cleanup_elapsed_total_ns: AtomicU64,
    cleanup_elapsed_max_ns: AtomicU64,
    eviction_elapsed_total_ns: AtomicU64,
    eviction_elapsed_max_ns: AtomicU64,
    stable_shape_selections: AtomicU64,
    stable_shape_padding_pairs: AtomicU64,
    stable_shape_buckets: [AtomicU64; STABLE_BATCH_BUCKETS.len()],
}

#[derive(Clone)]
struct PoolStats {
    inner: Arc<PoolStatsInner>,
}

impl PoolStats {
    fn new() -> Self {
        Self {
            inner: Arc::new(PoolStatsInner::default()),
        }
    }

    fn increment_total_queries(&self, count: u64) {
        self.inner.total_queries.fetch_add(count, Ordering::Relaxed);
    }

    fn increment_cache_hits(&self, count: u64) {
        self.inner.cache_hits.fetch_add(count, Ordering::Relaxed);
    }

    fn increment_cache_misses(&self, count: u64) {
        self.inner.cache_misses.fetch_add(count, Ordering::Relaxed);
    }

    fn record_connection_created(&self) {
        self.inner.total_connections.fetch_add(1, Ordering::Relaxed);
    }

    fn set_active_connections(&self, count: u64) {
        self.inner
            .active_connections
            .store(count, Ordering::Relaxed);
    }

    fn active_connections(&self) -> u64 {
        self.inner.active_connections.load(Ordering::Relaxed)
    }

    fn total_queries(&self) -> u64 {
        self.inner.total_queries.load(Ordering::Relaxed)
    }

    fn record_elapsed_ns(total: &AtomicU64, max: &AtomicU64, elapsed: Duration) {
        let elapsed_ns = elapsed.as_nanos().min(u64::MAX as u128) as u64;
        total.fetch_add(elapsed_ns, Ordering::Relaxed);
        max.fetch_max(elapsed_ns, Ordering::Relaxed);
    }

    fn record_eviction_pass(&self, evicted: u64, elapsed: Duration) {
        if evicted > 0 {
            self.inner
                .cache_evictions
                .fetch_add(evicted, Ordering::Relaxed);
        }

        Self::record_elapsed_ns(
            &self.inner.eviction_elapsed_total_ns,
            &self.inner.eviction_elapsed_max_ns,
            elapsed,
        );
    }

    fn record_cleanup_run(&self, removed: u64, elapsed: Duration) {
        Self::record_elapsed_ns(
            &self.inner.cleanup_elapsed_total_ns,
            &self.inner.cleanup_elapsed_max_ns,
            elapsed,
        );
        self.inner.cleanup_runs.fetch_add(1, Ordering::Relaxed);
        self.inner
            .cleanup_removed
            .fetch_add(removed, Ordering::Relaxed);
    }

    fn record_stable_shape_selection(&self, bucket_len: usize, padded_pairs: usize) {
        self.inner
            .stable_shape_selections
            .fetch_add(1, Ordering::Relaxed);
        if padded_pairs > 0 {
            self.inner
                .stable_shape_padding_pairs
                .fetch_add(padded_pairs as u64, Ordering::Relaxed);
        }

        if let Some(index) = STABLE_BATCH_BUCKETS
            .iter()
            .position(|&bucket| bucket == bucket_len)
        {
            self.inner.stable_shape_buckets[index].fetch_add(1, Ordering::Relaxed);
        }
    }

    fn maintenance_snapshot(&self) -> (u64, u64, u64, u64, u64) {
        (
            self.inner.cleanup_runs.load(Ordering::Relaxed),
            self.inner.cleanup_elapsed_total_ns.load(Ordering::Relaxed),
            self.inner.cleanup_elapsed_max_ns.load(Ordering::Relaxed),
            self.inner.eviction_elapsed_total_ns.load(Ordering::Relaxed),
            self.inner.eviction_elapsed_max_ns.load(Ordering::Relaxed),
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct QueryCacheConfig {
    ttl: Duration,
    capacity: usize,
    cleanup_threshold: u64,
    cleanup_interval: Duration,
}

impl QueryCacheConfig {
    fn default_with_ttl(ttl: Duration) -> Self {
        Self {
            ttl,
            capacity: DEFAULT_QUERY_CACHE_CAPACITY,
            cleanup_threshold: DEFAULT_CACHE_CLEANUP_OP_THRESHOLD,
            cleanup_interval: Duration::from_secs(DEFAULT_CACHE_CLEANUP_INTERVAL_SECS),
        }
    }

    fn scan_workload() -> Self {
        Self {
            ttl: Duration::from_secs(SCAN_WORKLOAD_CACHE_TTL_SECS),
            capacity: SCAN_WORKLOAD_CACHE_CAPACITY,
            cleanup_threshold: SCAN_WORKLOAD_CLEANUP_THRESHOLD,
            cleanup_interval: Duration::from_secs(SCAN_WORKLOAD_CLEANUP_INTERVAL_SECS),
        }
    }
}

#[derive(Clone)]
struct QueryCache {
    entries: Arc<DashMap<CacheKey, CacheEntry>>,
    templates: Arc<DashMap<(String, usize, bool), String>>,
    capacity: usize,
    cleanup_threshold: u64,
    cleanup_interval: Duration,
    ops_since_cleanup: Arc<AtomicU64>,
    last_cleanup_at: Arc<RwLock<Instant>>,
    ttl: Duration,
}

impl QueryCache {
    fn with_config(config: QueryCacheConfig) -> Self {
        Self {
            entries: Arc::new(DashMap::new()),
            templates: Arc::new(DashMap::new()),
            capacity: Self::clamp_capacity(config.capacity),
            cleanup_threshold: Self::clamp_cleanup_threshold(config.cleanup_threshold),
            cleanup_interval: Self::clamp_cleanup_interval(config.cleanup_interval),
            ops_since_cleanup: Arc::new(AtomicU64::new(0)),
            last_cleanup_at: Arc::new(RwLock::new(Instant::now())),
            ttl: config.ttl,
        }
    }

    fn clamp_capacity(capacity: usize) -> usize {
        capacity.clamp(MIN_QUERY_CACHE_CAPACITY, MAX_QUERY_CACHE_CAPACITY)
    }

    fn clamp_cleanup_threshold(threshold: u64) -> u64 {
        threshold.clamp(
            MIN_CACHE_CLEANUP_OP_THRESHOLD,
            MAX_CACHE_CLEANUP_OP_THRESHOLD,
        )
    }

    fn clamp_cleanup_interval(interval: Duration) -> Duration {
        interval.clamp(
            Duration::from_secs(MIN_CACHE_CLEANUP_INTERVAL_SECS),
            Duration::from_secs(MAX_CACHE_CLEANUP_INTERVAL_SECS),
        )
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn clear_entries(&self) {
        self.entries.clear();
    }

    fn get_entry(&self, cache_key: &CacheKey) -> Option<CacheEntry> {
        self.entries.get(cache_key).map(|entry| entry.clone())
    }

    fn remove_entry(&self, cache_key: &CacheKey) {
        self.entries.remove(cache_key);
    }

    fn current_ttl(&self) -> Duration {
        self.ttl
    }

    fn preferred_eviction_target(capacity: usize) -> usize {
        if capacity < BULK_EVICTION_MIN_CAPACITY {
            return capacity;
        }

        let bulk_window = (capacity / BULK_EVICTION_DIVISOR)
            .clamp(BULK_EVICTION_MIN_BATCH, BULK_EVICTION_MAX_BATCH);
        capacity.saturating_sub(bulk_window)
    }

    fn insert_with_eviction(
        &self,
        cache_key: CacheKey,
        value: String,
        cache_ttl: Duration,
        stats: &PoolStats,
    ) {
        self.entries
            .insert(cache_key, CacheEntry::new(value, cache_ttl));

        if self.entries.len() <= self.capacity {
            return;
        }

        self.evict_to_target(Self::preferred_eviction_target(self.capacity), stats);
    }

    fn insert_many_with_eviction(
        &self,
        entries: Vec<(CacheKey, String)>,
        cache_ttl: Duration,
        stats: &PoolStats,
    ) {
        if entries.is_empty() {
            return;
        }

        for (cache_key, value) in entries {
            self.entries
                .insert(cache_key, CacheEntry::new(value, cache_ttl));
        }

        if self.entries.len() <= self.capacity {
            return;
        }

        self.evict_to_target(Self::preferred_eviction_target(self.capacity), stats);
    }

    fn evict_to_target(&self, target_size: usize, stats: &PoolStats) {
        if self.entries.len() <= target_size {
            return;
        }

        let maintenance_start = Instant::now();
        let mut total_evicted = 0_u64;

        // Policy step 1: purge expired entries first in one pass.
        let before_expired_clear = self.entries.len();
        self.entries.retain(|_, value| !value.is_expired());
        let after_expired_clear = self.entries.len();
        total_evicted = total_evicted
            .saturating_add(before_expired_clear.saturating_sub(after_expired_clear) as u64);

        // Policy step 2: if still over target, evict oldest entries in bulk.
        while self.entries.len() > target_size {
            let overflow_count = self.entries.len().saturating_sub(target_size);
            if overflow_count == 0 {
                break;
            }

            // Tie-break by cache key for deterministic behavior.
            let mut eviction_candidates: Vec<(Instant, CacheKey)> = self
                .entries
                .iter()
                .map(|entry| (entry.value().created_at, entry.key().clone()))
                .collect();

            if eviction_candidates.is_empty() {
                break;
            }

            eviction_candidates.sort_unstable_by(|(left_at, left_key), (right_at, right_key)| {
                left_at
                    .cmp(right_at)
                    .then_with(|| left_key.tie_break_key().cmp(&right_key.tie_break_key()))
            });

            let mut removed_in_pass = 0_u64;
            for (_, key) in eviction_candidates.into_iter().take(overflow_count) {
                if self.entries.remove(&key).is_some() {
                    removed_in_pass += 1;
                }
            }

            if removed_in_pass == 0 {
                break;
            }

            total_evicted = total_evicted.saturating_add(removed_in_pass);
        }

        stats.record_eviction_pass(total_evicted, maintenance_start.elapsed());
    }

    fn maybe_run_proactive_cleanup(&self, operation_count: u64, stats: &PoolStats) {
        let updated_ops = self
            .ops_since_cleanup
            .fetch_add(operation_count, Ordering::Relaxed)
            .saturating_add(operation_count);

        if updated_ops < self.cleanup_threshold {
            return;
        }

        let elapsed_ok = {
            let last_cleanup = self.last_cleanup_at.read().unwrap_or_else(|poisoned| {
                warn!("last_cleanup_at lock was poisoned - recovering");
                poisoned.into_inner()
            });
            last_cleanup.elapsed() >= self.cleanup_interval
        };

        if !elapsed_ok {
            return;
        }

        let cleanup_start = Instant::now();
        let removed = self.clear(true) as u64;
        stats.record_cleanup_run(removed, cleanup_start.elapsed());
        self.ops_since_cleanup.store(0, Ordering::Relaxed);

        if let Ok(mut last_cleanup) = self.last_cleanup_at.write() {
            *last_cleanup = Instant::now();
        }
    }

    fn clear(&self, expired_only: bool) -> usize {
        let initial_size = self.entries.len();
        if expired_only {
            self.entries.retain(|_, v| !v.is_expired());
        } else {
            self.entries.clear();
        }
        initial_size - self.entries.len()
    }

    fn get_or_build_template(
        &self,
        game_table: &str,
        bucket_len: usize,
        case_insensitive: bool,
    ) -> String {
        let template_key = (game_table.to_string(), bucket_len, case_insensitive);

        if let Some(existing) = self.templates.get(&template_key) {
            return existing.clone();
        }

        let template =
            DatabasePool::build_union_all_query(game_table, bucket_len, case_insensitive);
        self.templates.insert(template_key, template.clone());
        template
    }
}

async fn probe_sqlite_table_exists(
    pool: &SqlitePool,
    game_table: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema \
         WHERE type = 'table' AND name = ? COLLATE NOCASE)",
    )
    .bind(game_table)
    .fetch_one(pool)
    .await
    .map(|exists| exists != 0)
}

#[derive(Clone)]
struct RegisteredPool {
    pool: SqlitePool,
    has_active_game_table: bool,
}

#[derive(Clone)]
struct PoolRegistry {
    pools: Arc<DashMap<PathBuf, RegisteredPool>>,
    configured_budget: usize,
}

impl PoolRegistry {
    fn new(configured_budget: usize) -> Self {
        Self {
            pools: Arc::new(DashMap::new()),
            configured_budget,
        }
    }

    fn pool_snapshots(&self) -> Vec<(PathBuf, SqlitePool)> {
        self.pools
            .iter()
            .map(|entry| (entry.key().clone(), entry.value().pool.clone()))
            .collect()
    }

    fn registered_pool_snapshots(&self) -> Vec<(PathBuf, RegisteredPool)> {
        self.pools
            .iter()
            .map(|entry| (entry.key().clone(), entry.value().clone()))
            .collect()
    }

    fn len(&self) -> usize {
        self.pools.len()
    }

    async fn close_active_pools(&self, stats: &PoolStats) {
        let existing_pools = self.pool_snapshots();

        for (db_path, pool) in existing_pools {
            pool.close().await;
            debug!("Closed connection pool for {:?}", db_path);
        }

        self.pools.clear();
        stats.set_active_connections(0);
    }

    async fn rebuild_allocated_pools(
        &self,
        db_paths: Vec<PathBuf>,
        active_game_table: &str,
        query_cache: &QueryCache,
        stats: &PoolStats,
    ) -> Result<(), DatabaseError> {
        let plan = ConnectionAllocator::derive_allocation(self.configured_budget, &db_paths);

        info!(
            "Applying global connection budget: configured={}, effective={}, active_pools={}",
            plan.configured_budget,
            plan.effective_budget,
            plan.allocations.len()
        );

        self.close_active_pools(stats).await;
        query_cache.clear_entries();

        if plan.allocations.is_empty() {
            return Ok(());
        }

        let mut staged_pools: Vec<(PathBuf, RegisteredPool, usize)> =
            Vec::with_capacity(plan.allocations.len());

        for (path, allocation) in &plan.allocations {
            let opts = match SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))
            {
                Ok(opts) => opts
                    .synchronous(SqliteSynchronous::Normal)
                    .read_only(true)
                    .pragma("cache_size", "10000")
                    .pragma("temp_store", "MEMORY")
                    .pragma("mmap_size", "30000000"),
                Err(e) => {
                    for (_, staged, _) in staged_pools {
                        staged.pool.close().await;
                    }
                    return Err(DatabaseError::OpenError(format!("{:?}: {}", path, e)));
                }
            };

            let pool = match SqlitePoolOptions::new()
                .max_connections(*allocation as u32)
                .min_connections(1)
                .acquire_timeout(Duration::from_secs(30))
                .connect_with(opts)
                .await
            {
                Ok(pool) => pool,
                Err(e) => {
                    for (_, staged, _) in staged_pools {
                        staged.pool.close().await;
                    }
                    return Err(DatabaseError::OpenError(format!("{:?}: {}", path, e)));
                }
            };

            let has_active_game_table =
                match probe_sqlite_table_exists(&pool, active_game_table).await {
                    Ok(exists) => exists,
                    Err(e) => {
                        pool.close().await;
                        for (_, staged, _) in staged_pools {
                            staged.pool.close().await;
                        }
                        return Err(DatabaseError::OpenError(format!("{:?}: {}", path, e)));
                    }
                };

            staged_pools.push((
                path.clone(),
                RegisteredPool {
                    pool,
                    has_active_game_table,
                },
                *allocation,
            ));
        }

        let active_count = staged_pools.len() as u64;

        for (path, registered, allocation) in staged_pools {
            self.pools.insert(path.clone(), registered);

            info!(
                "Created sqlx pool for {:?} with allocation {} (global budget mode)",
                path, allocation
            );
            stats.record_connection_created();
        }

        stats.set_active_connections(active_count);

        Ok(())
    }
}

/// Crate-private async SQLite connection pool backing [`crate::FormIdValueLookup`].
#[derive(Clone)]
pub(crate) struct DatabasePool {
    /// Connection pools and global connection-budget policy.
    registry: PoolRegistry,
    /// Query result cache, stable query templates, and cache policy.
    query_cache: QueryCache,
    /// Shared counters used for close diagnostics and internal unit tests.
    stats: PoolStats,
    /// Immutable active game table name (e.g., "Fallout4", "Skyrim").
    game_table: String,
}

impl DatabasePool {
    fn with_cache_config(
        max_connections: Option<usize>,
        cache_config: QueryCacheConfig,
        game_table: String,
    ) -> Self {
        let max_conn =
            max_connections.unwrap_or_else(ConnectionAllocator::calculate_max_connections);

        info!(
            "Initializing async DatabasePool (sqlx) with max_connections={}, cache_ttl={:?}, game_table={}",
            max_conn, cache_config.ttl, game_table
        );

        Self {
            registry: PoolRegistry::new(max_conn),
            query_cache: QueryCache::with_config(cache_config),
            stats: PoolStats::new(),
            game_table,
        }
    }

    /// Creates a new database pool with default cache capacity and cleanup settings.
    pub(crate) fn new(
        max_connections: Option<usize>,
        cache_ttl: Duration,
        game_table: String,
    ) -> Self {
        Self::with_cache_config(
            max_connections,
            QueryCacheConfig::default_with_ttl(cache_ttl),
            game_table,
        )
    }

    /// Creates a database pool configured with internal scan-workload defaults.
    pub(crate) fn new_scan_workload(game_table: String) -> Self {
        Self::with_cache_config(None, QueryCacheConfig::scan_workload(), game_table)
    }

    /// Initialize database connections for given paths.
    pub(crate) async fn initialize(&self, db_paths: Vec<PathBuf>) -> Result<(), DatabaseError> {
        info!(
            "Initializing sqlx pools for {} requested database files",
            db_paths.len()
        );

        self.registry
            .rebuild_allocated_pools(db_paths, &self.game_table, &self.query_cache, &self.stats)
            .await
    }

    /// Queries one FormID while preserving every operational query failure.
    pub(crate) async fn get_entry_strict(
        &self,
        formid: &str,
        plugin: &str,
    ) -> Result<Option<String>, DatabaseError> {
        self.query_cache.maybe_run_proactive_cleanup(1, &self.stats);

        let game_table = self.game_table.as_str();
        Self::validate_table_identifier(game_table)?;

        let cache_key = CacheKey::new(game_table, formid, plugin);

        // Check cache first
        if let Some(entry) = self.query_cache.get_entry(&cache_key) {
            if !entry.is_expired() {
                self.stats.increment_cache_hits(1);
                self.stats.increment_total_queries(1);
                debug!("Cache hit for FormID: {} Plugin: {}", formid, plugin);
                return Ok(Some(entry.value));
            } else {
                // Expired entry: evict and fall through — counted as a cache miss below.
                self.query_cache.remove_entry(&cache_key);
                debug!("Cache expired for FormID: {} Plugin: {}", formid, plugin);
            }
        }

        // Covers both cold-miss and expired-miss paths.
        self.stats.increment_cache_misses(1);
        self.stats.increment_total_queries(1);

        // Stage 1: exact-case plugin match for full composite-index utilization.
        // Stage 2: case-insensitive fallback for compatibility with mismatched plugin casing.
        let exact_query = format!(
            "SELECT entry FROM {} WHERE formid=? AND plugin=?",
            game_table
        );
        let nocase_query = format!(
            "SELECT entry FROM {} WHERE formid=? AND plugin=? COLLATE nocase",
            game_table
        );
        let pool_entries = self.queryable_pool_snapshots()?;

        for (query_label, query) in [("exact", &exact_query), ("nocase", &nocase_query)] {
            for (db_path, pool) in &pool_entries {
                match sqlx::query(sqlx::AssertSqlSafe(query.as_str()))
                    .bind(formid)
                    .bind(plugin)
                    .fetch_optional(pool)
                    .await
                {
                    Ok(Some(row)) => {
                        let value: String = row.try_get(0)?;
                        let cache_ttl = self.query_cache.current_ttl();
                        self.query_cache.insert_with_eviction(
                            cache_key.clone(),
                            value.clone(),
                            cache_ttl,
                            &self.stats,
                        );
                        debug!(
                            "Found FormID {} in database {:?} via {} query",
                            formid, db_path, query_label
                        );
                        return Ok(Some(value));
                    }
                    Ok(None) => continue,
                    Err(e) => {
                        return Err(DatabaseError::QueryError(format!(
                            "{} query in {:?}: {}",
                            query_label, db_path, e
                        )));
                    }
                }
            }
        }

        debug!("FormID {} not found in any database", formid);
        Ok(None)
    }

    /// Validate that `table` is a safe unquoted SQLite identifier.
    ///
    /// The active game table name is interpolated directly into SQL strings
    /// because SQLite does not support binding identifiers (table/column
    /// names) as query parameters — only values are bound via `.bind(...)`.
    /// Restricting the name to `[A-Za-z_][A-Za-z0-9_]*` before it reaches
    /// `AssertSqlSafe` prevents SQL injection.
    pub(crate) fn validate_table_identifier(table: &str) -> Result<(), DatabaseError> {
        fn is_ident_char(ch: char) -> bool {
            ch.is_ascii_alphanumeric() || ch == '_'
        }

        let mut chars = table.chars();
        match chars.next() {
            Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
            _ => return Err(DatabaseError::InvalidTableIdentifier(table.to_string())),
        }
        if !chars.all(is_ident_char) {
            return Err(DatabaseError::InvalidTableIdentifier(table.to_string()));
        }
        Ok(())
    }

    /// Build a UNION ALL query for better index utilization.
    fn build_union_all_query(game_table: &str, batch_len: usize, case_insensitive: bool) -> String {
        if batch_len == 0 {
            return String::new();
        }

        let per_select_size = 80 + game_table.len();
        let union_size = 11; // " UNION ALL "
        let estimated_size = batch_len * per_select_size + (batch_len - 1) * union_size;

        let mut query = String::with_capacity(estimated_size);

        for i in 0..batch_len {
            if i > 0 {
                query.push_str(" UNION ALL ");
            }
            query.push_str("SELECT formid, plugin, entry FROM ");
            query.push_str(game_table);
            query.push_str(" WHERE formid=? AND plugin=?");
            if case_insensitive {
                query.push_str(" COLLATE nocase");
            }
        }

        query
    }

    fn select_stable_bucket_len(actual_len: usize) -> usize {
        if actual_len == 0 {
            return 0;
        }

        for bucket in STABLE_BATCH_BUCKETS {
            if actual_len <= bucket {
                return bucket;
            }
        }

        MAX_STABLE_BATCH_BUCKET
    }

    fn pad_batch_to_bucket(
        batch: &[(String, String, String)],
        bucket_len: usize,
    ) -> Vec<(String, String, String)> {
        if batch.is_empty() || batch.len() >= bucket_len {
            return batch.to_vec();
        }

        let mut padded = Vec::with_capacity(bucket_len);
        padded.extend(batch.iter().cloned());

        let pad_needed = bucket_len.saturating_sub(batch.len());
        let Some(pad_source) = batch.last().cloned() else {
            return batch.to_vec();
        };
        for _ in 0..pad_needed {
            padded.push(pad_source.clone());
        }

        padded
    }

    /// Returns initialized database pools whose cached read-only `sqlite_schema`
    /// probe confirmed the active game table exists.
    ///
    /// Databases for other supported games are ignored without hiding failures
    /// from databases that expose the active table. Fails strictly when no
    /// initialized database exposes the active table.
    fn queryable_pool_snapshots(&self) -> Result<Vec<(PathBuf, SqlitePool)>, DatabaseError> {
        let registered_entries = self.registry.registered_pool_snapshots();
        let mut queryable_pools = Vec::with_capacity(registered_entries.len());

        for (db_path, entry) in registered_entries {
            if entry.has_active_game_table {
                queryable_pools.push((db_path, entry.pool));
            } else {
                debug!(
                    "Skipping database {:?} without active game table {:?}",
                    db_path, self.game_table
                );
            }
        }

        if queryable_pools.is_empty() {
            return Err(DatabaseError::QueryError(format!(
                "no initialized database exposes active game table {:?}",
                self.game_table
            )));
        }

        Ok(queryable_pools)
    }

    /// Executes one strict batch query in parallel against preselected database pools.
    async fn execute_parallel_batch_query(
        &self,
        pool_entries: &[(PathBuf, SqlitePool)],
        query: &str,
        bindings: &[(String, String)],
    ) -> Result<Vec<(String, String, String)>, DatabaseError> {
        let query_futures: Vec<_> = pool_entries
            .iter()
            .cloned()
            .map(|(db_path, pool)| {
                let query_clone = query.to_string();
                let bindings_clone = bindings.to_vec();

                async move {
                    let mut sqlx_query = sqlx::query(sqlx::AssertSqlSafe(query_clone.as_str()));
                    for (formid, plugin) in &bindings_clone {
                        sqlx_query = sqlx_query.bind(formid).bind(plugin);
                    }

                    match sqlx_query.fetch_all(&pool).await {
                        Ok(rows) => {
                            let mut batch_results = Vec::with_capacity(rows.len());
                            for row in rows {
                                let formid = row.try_get::<String, _>(0)?;
                                let plugin = row.try_get::<String, _>(1)?;
                                let entry_val = row.try_get::<String, _>(2)?;
                                batch_results.push((formid, plugin, entry_val));
                            }
                            Ok(batch_results)
                        }
                        Err(e) => Err(DatabaseError::QueryError(format!(
                            "batch query in {:?}: {}",
                            db_path, e
                        ))),
                    }
                }
            })
            .collect();

        let mut merged_results = Vec::new();
        for per_db_results in join_all(query_futures).await {
            let mut per_db_results = per_db_results?;
            merged_results.append(&mut per_db_results);
        }

        Ok(merged_results)
    }

    fn merge_batch_rows(
        game_table: &str,
        rows: Vec<(String, String, String)>,
        original_key_lookup: &HashMap<(String, String), Vec<(String, String)>>,
        resolved_lookup_keys: &mut HashSet<(String, String)>,
        cache_inserts: &mut Vec<(CacheKey, String)>,
        results: &mut HashMap<String, String>,
    ) {
        for (db_formid, db_plugin, entry) in rows {
            let lookup_key = (db_formid.clone(), CacheKey::normalize_plugin(&db_plugin));
            let original_pairs = match original_key_lookup.get(&lookup_key) {
                Some(pairs) => pairs,
                None => {
                    warn!(
                        "No original key found for database result: {}:{}",
                        db_formid, db_plugin
                    );
                    continue;
                }
            };

            resolved_lookup_keys.insert(lookup_key.clone());
            cache_inserts.push((
                CacheKey::new(game_table, &db_formid, &db_plugin),
                entry.clone(),
            ));

            for original_pair in original_pairs {
                let result_key = format!("{}:{}", original_pair.0, original_pair.1);
                if let std::collections::hash_map::Entry::Vacant(e) = results.entry(result_key) {
                    e.insert(entry.clone());
                }
            }
        }
    }

    /// Performs an optimized strict batch lookup without converting query/decode failures to misses.
    pub(crate) async fn get_entries_batch_strict(
        &self,
        formid_plugin_pairs: Vec<(String, String)>,
        batch_size: usize,
    ) -> Result<HashMap<String, String>, DatabaseError> {
        self.query_cache
            .maybe_run_proactive_cleanup(formid_plugin_pairs.len() as u64, &self.stats);

        let game_table = self.game_table.as_str();
        Self::validate_table_identifier(game_table)?;

        info!(
            "Starting optimized batch lookup for {} FormID/plugin pairs (parallel + UNION ALL)",
            formid_plugin_pairs.len()
        );

        let mut results: HashMap<String, String> = HashMap::new();
        let mut uncached_pairs: Vec<(String, String, String)> = Vec::new();

        for (formid, plugin) in &formid_plugin_pairs {
            let normalized_plugin = CacheKey::normalize_plugin(plugin);
            let cache_key =
                CacheKey::from_normalized_plugin(game_table, formid, &normalized_plugin);

            if let Some(entry) = self.query_cache.get_entry(&cache_key) {
                if !entry.is_expired() {
                    let result_key = format!("{}:{}", formid, plugin);
                    results.insert(result_key, entry.value);
                    self.stats.increment_cache_hits(1);
                    continue;
                } else {
                    self.query_cache.remove_entry(&cache_key);
                }
            }

            uncached_pairs.push((formid.clone(), plugin.clone(), normalized_plugin));
            self.stats.increment_cache_misses(1);
        }

        self.stats
            .increment_total_queries(formid_plugin_pairs.len() as u64);

        if uncached_pairs.is_empty() {
            return Ok(results);
        }

        let cache_ttl = self.query_cache.current_ttl();
        let pool_entries = self.queryable_pool_snapshots()?;
        let effective_batch_size = batch_size.clamp(1, MAX_STABLE_BATCH_BUCKET);

        for batch in uncached_pairs.chunks(effective_batch_size) {
            let mut original_key_lookup: HashMap<(String, String), Vec<(String, String)>> =
                HashMap::new();
            for (fid, plug, normalized_plugin) in batch {
                let normalized_key = (fid.clone(), normalized_plugin.clone());
                original_key_lookup
                    .entry(normalized_key)
                    .or_default()
                    .push((fid.clone(), plug.clone()));
            }

            let bucket_len = Self::select_stable_bucket_len(batch.len());
            let padded_batch = Self::pad_batch_to_bucket(batch, bucket_len);
            self.stats
                .record_stable_shape_selection(bucket_len, bucket_len.saturating_sub(batch.len()));

            let exact_query = self
                .query_cache
                .get_or_build_template(game_table, bucket_len, false);
            let exact_bindings: Vec<(String, String)> = padded_batch
                .iter()
                .map(|(formid, plugin, _)| (formid.clone(), plugin.clone()))
                .collect();
            let exact_rows = self
                .execute_parallel_batch_query(&pool_entries, &exact_query, &exact_bindings)
                .await?;

            let mut resolved_lookup_keys: HashSet<(String, String)> = HashSet::new();
            let mut cache_inserts: Vec<(CacheKey, String)> = Vec::new();
            Self::merge_batch_rows(
                game_table,
                exact_rows,
                &original_key_lookup,
                &mut resolved_lookup_keys,
                &mut cache_inserts,
                &mut results,
            );

            if resolved_lookup_keys.len() < original_key_lookup.len() {
                let unresolved_pairs: Vec<(String, String, String)> = original_key_lookup
                    .iter()
                    .filter(|(lookup_key, _)| !resolved_lookup_keys.contains(*lookup_key))
                    .filter_map(|((formid, normalized_plugin), originals)| {
                        originals.first().map(|(_, plugin)| {
                            (formid.clone(), plugin.clone(), normalized_plugin.clone())
                        })
                    })
                    .collect();

                if !unresolved_pairs.is_empty() {
                    let fallback_bucket_len =
                        Self::select_stable_bucket_len(unresolved_pairs.len());
                    let padded_fallback =
                        Self::pad_batch_to_bucket(&unresolved_pairs, fallback_bucket_len);
                    self.stats.record_stable_shape_selection(
                        fallback_bucket_len,
                        fallback_bucket_len.saturating_sub(unresolved_pairs.len()),
                    );

                    let fallback_query = self.query_cache.get_or_build_template(
                        game_table,
                        fallback_bucket_len,
                        true,
                    );
                    let fallback_bindings: Vec<(String, String)> = padded_fallback
                        .iter()
                        .map(|(formid, plugin, _)| (formid.clone(), plugin.clone()))
                        .collect();
                    let fallback_rows = self
                        .execute_parallel_batch_query(
                            &pool_entries,
                            &fallback_query,
                            &fallback_bindings,
                        )
                        .await?;
                    Self::merge_batch_rows(
                        game_table,
                        fallback_rows,
                        &original_key_lookup,
                        &mut resolved_lookup_keys,
                        &mut cache_inserts,
                        &mut results,
                    );
                }
            }

            self.query_cache
                .insert_many_with_eviction(cache_inserts, cache_ttl, &self.stats);
        }

        info!(
            "Optimized batch lookup completed: found {}/{} entries",
            results.len(),
            formid_plugin_pairs.len()
        );

        Ok(results)
    }

    /// Clear the query cache.
    pub(crate) fn clear_cache(&self, expired_only: bool) -> usize {
        self.query_cache.clear(expired_only)
    }

    /// Close all connections and clear caches.
    pub(crate) async fn close(&self) -> Result<(), DatabaseError> {
        let pool_count = self.registry.len();
        let cache_size = self.query_cache.len();

        let active_before = self.stats.active_connections();
        let total_queries = self.stats.total_queries();
        let (cleanup_runs, cleanup_ns_total, cleanup_ns_max, eviction_ns_total, eviction_ns_max) =
            self.stats.maintenance_snapshot();

        info!(
            "Closing all database connections: {} pool(s), {} cached queries, {} active connection(s)",
            pool_count, cache_size, active_before
        );

        // Clear query result cache but keep reusable SQL templates.
        self.query_cache.clear_entries();

        // Close all pools and clear tracked connection metadata.
        self.registry.close_active_pools(&self.stats).await;

        info!(
            "Database pool closed successfully. Total queries processed: {}",
            total_queries
        );
        info!(
            "Database maintenance timings: cleanup_runs={}, cleanup_total_ms={:.3}, cleanup_max_ms={:.3}, eviction_total_ms={:.3}, eviction_max_ms={:.3}",
            cleanup_runs,
            cleanup_ns_total as f64 / 1_000_000.0,
            cleanup_ns_max as f64 / 1_000_000.0,
            eviction_ns_total as f64 / 1_000_000.0,
            eviction_ns_max as f64 / 1_000_000.0
        );

        Ok(())
    }
}

// Keep the repository's required sibling-test declaration intact under rustfmt.
#[rustfmt::skip]
#[cfg(test)] #[path = "pool_sqlx_tests.rs"] mod tests;
