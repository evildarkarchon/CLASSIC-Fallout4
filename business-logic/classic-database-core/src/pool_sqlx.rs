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
use log::{debug, warn};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
    allocations: Vec<(PathBuf, usize)>,
}

struct ConnectionAllocator;

impl ConnectionAllocator {
    fn calculate_max_connections() -> usize {
        let cpus = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1);
        let optimal = cpus.saturating_mul(4); // 4 connections per CPU core for async I/O
        optimal.clamp(8, 64)
    }

    fn derive_allocation(
        configured_budget: usize,
        db_paths: &[PathBuf],
    ) -> ConnectionAllocationPlan {
        if db_paths.is_empty() {
            return ConnectionAllocationPlan {
                allocations: Vec::new(),
            };
        }

        let mut seen = HashSet::with_capacity(db_paths.len());
        let ordered_paths: Vec<PathBuf> = db_paths
            .iter()
            .filter(|path| seen.insert((*path).clone()))
            .cloned()
            .collect();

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

        ConnectionAllocationPlan { allocations }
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

    fn insert_with_eviction(&self, cache_key: CacheKey, value: String, cache_ttl: Duration) {
        self.entries
            .insert(cache_key, CacheEntry::new(value, cache_ttl));

        if self.entries.len() <= self.capacity {
            return;
        }

        self.evict_to_target(Self::preferred_eviction_target(self.capacity));
    }

    fn insert_many_with_eviction(&self, entries: Vec<(CacheKey, String)>, cache_ttl: Duration) {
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

        self.evict_to_target(Self::preferred_eviction_target(self.capacity));
    }

    fn evict_to_target(&self, target_size: usize) {
        if self.entries.len() <= target_size {
            return;
        }

        // Policy step 1: purge expired entries first in one pass.
        self.entries.retain(|_, value| !value.is_expired());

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
        }
    }

    fn maybe_run_proactive_cleanup(&self, operation_count: u64) {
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

        let _ = self.clear(true);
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

/// Crate-private async SQLite connection pool backing [`crate::FormIdValueLookup`].
pub(crate) struct DatabasePool {
    /// Immutable slice of opened pools confirmed to expose `game_table`.
    active_pools: Arc<[(PathBuf, SqlitePool)]>,
    /// Explicit closed-lifecycle flag shared across all clones via `Arc<DatabasePool>`.
    closed: AtomicBool,
    /// Query result cache, stable query templates, and cache policy.
    query_cache: QueryCache,
    /// Immutable active game table name (e.g., "Fallout4", "Skyrim").
    game_table: String,
}

impl DatabasePool {
    async fn open_with_cache_config(
        db_paths: Vec<PathBuf>,
        max_connections: Option<usize>,
        cache_config: QueryCacheConfig,
        game_table: String,
    ) -> Result<Self, DatabaseError> {
        Self::validate_table_identifier(&game_table)?;

        let configured_budget =
            max_connections.unwrap_or_else(ConnectionAllocator::calculate_max_connections);
        let plan = ConnectionAllocator::derive_allocation(configured_budget, &db_paths);

        let mut active_pools: Vec<(PathBuf, SqlitePool)> =
            Vec::with_capacity(plan.allocations.len());

        for (path, allocation) in &plan.allocations {
            let opts = SqliteConnectOptions::new()
                .filename(path)
                .synchronous(SqliteSynchronous::Normal)
                .read_only(true)
                .pragma("cache_size", "10000")
                .pragma("temp_store", "MEMORY")
                .pragma("mmap_size", "30000000");

            let pool = match SqlitePoolOptions::new()
                .max_connections(*allocation as u32)
                .min_connections(1)
                .acquire_timeout(Duration::from_secs(30))
                .connect_with(opts)
                .await
            {
                Ok(pool) => pool,
                Err(e) => {
                    for (_, pool) in active_pools {
                        pool.close().await;
                    }
                    return Err(DatabaseError::OpenError(format!("{:?}: {}", path, e)));
                }
            };

            let has_active_game_table = match probe_sqlite_table_exists(&pool, &game_table).await {
                Ok(exists) => exists,
                Err(e) => {
                    pool.close().await;
                    for (_, active_pool) in active_pools {
                        active_pool.close().await;
                    }
                    return Err(DatabaseError::OpenError(format!("{:?}: {}", path, e)));
                }
            };

            if has_active_game_table {
                debug!(
                    "Opened active SQLite pool for {:?} with allocation {}",
                    path, allocation
                );
                active_pools.push((path.clone(), pool));
            } else {
                debug!(
                    "Closing database {:?} immediately: active game table {:?} is absent",
                    path, game_table
                );
                pool.close().await;
            }
        }

        Ok(Self {
            active_pools: Arc::from(active_pools),
            closed: AtomicBool::new(false),
            query_cache: QueryCache::with_config(cache_config),
            game_table,
        })
    }

    /// Opens a database pool with default cache capacity and cleanup settings.
    pub(crate) async fn open(
        db_paths: Vec<PathBuf>,
        max_connections: Option<usize>,
        cache_ttl: Duration,
        game_table: String,
    ) -> Result<Self, DatabaseError> {
        Self::open_with_cache_config(
            db_paths,
            max_connections,
            QueryCacheConfig::default_with_ttl(cache_ttl),
            game_table,
        )
        .await
    }

    /// Opens a database pool configured with internal scan-workload defaults.
    pub(crate) async fn open_scan_workload(
        db_paths: Vec<PathBuf>,
        game_table: String,
    ) -> Result<Self, DatabaseError> {
        Self::open_with_cache_config(
            db_paths,
            None,
            QueryCacheConfig::scan_workload(),
            game_table,
        )
        .await
    }

    /// Queries one FormID while preserving every operational query failure.
    pub(crate) async fn get_entry_strict(
        &self,
        formid: &str,
        plugin: &str,
    ) -> Result<Option<String>, DatabaseError> {
        self.ensure_open()?;
        self.query_cache.maybe_run_proactive_cleanup(1);

        let game_table = self.game_table.as_str();
        Self::validate_table_identifier(game_table)?;

        let cache_key = CacheKey::new(game_table, formid, plugin);

        // Check cache first
        if let Some(entry) = self.query_cache.get_entry(&cache_key) {
            if !entry.is_expired() {
                debug!("Cache hit for FormID: {} Plugin: {}", formid, plugin);
                return Ok(Some(entry.value));
            } else {
                self.query_cache.remove_entry(&cache_key);
                debug!("Cache expired for FormID: {} Plugin: {}", formid, plugin);
            }
        }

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
        let pool_entries = self.active_pools_or_err()?;

        for (query_label, query) in [("exact", &exact_query), ("nocase", &nocase_query)] {
            for (db_path, pool) in pool_entries {
                match sqlx::query(sqlx::AssertSqlSafe(query.as_str()))
                    .bind(formid)
                    .bind(plugin)
                    .fetch_optional(pool)
                    .await
                {
                    Ok(Some(row)) => {
                        let value: String = row.try_get(0)?;
                        if !self.closed.load(Ordering::Acquire) {
                            let cache_ttl = self.query_cache.current_ttl();
                            self.query_cache.insert_with_eviction(
                                cache_key.clone(),
                                value.clone(),
                                cache_ttl,
                            );
                        }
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

    fn ensure_open(&self) -> Result<(), DatabaseError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(DatabaseError::QueryError(
                "FormID Value Lookup handle is closed".to_string(),
            ));
        }

        Ok(())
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

    /// Returns the immutable active-table pool slice, or fails strictly when no
    /// opened database exposes the active game table.
    fn active_pools_or_err(&self) -> Result<&[(PathBuf, SqlitePool)], DatabaseError> {
        if self.active_pools.is_empty() {
            return Err(DatabaseError::QueryError(format!(
                "no initialized database exposes active game table {:?}",
                self.game_table
            )));
        }

        Ok(&self.active_pools)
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

            // Preserve deterministic caller first-seen database precedence across
            // both returned results and cached entries.
            if !resolved_lookup_keys.insert(lookup_key) {
                continue;
            }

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
        if formid_plugin_pairs.is_empty() {
            return Ok(HashMap::new());
        }

        self.ensure_open()?;
        self.query_cache
            .maybe_run_proactive_cleanup(formid_plugin_pairs.len() as u64);

        let game_table = self.game_table.as_str();
        Self::validate_table_identifier(game_table)?;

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
                    continue;
                } else {
                    self.query_cache.remove_entry(&cache_key);
                }
            }

            uncached_pairs.push((formid.clone(), plugin.clone(), normalized_plugin));
        }

        if uncached_pairs.is_empty() {
            return Ok(results);
        }

        let cache_ttl = self.query_cache.current_ttl();
        let pool_entries = self.active_pools_or_err()?;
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

            let exact_query = self
                .query_cache
                .get_or_build_template(game_table, bucket_len, false);
            let exact_bindings: Vec<(String, String)> = padded_batch
                .iter()
                .map(|(formid, plugin, _)| (formid.clone(), plugin.clone()))
                .collect();
            let exact_rows = self
                .execute_parallel_batch_query(pool_entries, &exact_query, &exact_bindings)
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
                            pool_entries,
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

            if !self.closed.load(Ordering::Acquire) {
                self.query_cache
                    .insert_many_with_eviction(cache_inserts, cache_ttl);
            }
        }

        Ok(results)
    }

    /// Clear the query cache.
    pub(crate) fn clear_cache(&self, expired_only: bool) -> usize {
        self.query_cache.clear(expired_only)
    }

    /// Close all connections and clear caches.
    pub(crate) async fn close(&self) -> Result<(), DatabaseError> {
        self.closed.store(true, Ordering::Release);
        self.query_cache.clear_entries();

        for (db_path, pool) in self.active_pools.iter() {
            pool.close().await;
            debug!("Closed connection pool for {:?}", db_path);
        }

        Ok(())
    }
}

// Keep the repository's required sibling-test declaration intact under rustfmt.
#[rustfmt::skip]
#[cfg(test)] #[path = "pool_sqlx_tests.rs"] mod tests;
