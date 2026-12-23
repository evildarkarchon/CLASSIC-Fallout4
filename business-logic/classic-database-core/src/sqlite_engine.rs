//! Internal run-scoped async SQLite engine backing [`crate::FormIdValueLookup`] (crate-private).
//!
//! Responsibilities:
//! - Open-time path deduplication (preserving caller first-seen order) and adaptive connection budget
//! - Filename-safe read-only SQLite pooling with one-shot `sqlite_schema` table-presence probing
//! - Immediate open-time closing of databases lacking `game_table` -> immutable active-pool slice
//! - Explicit `AtomicBool` closed-handle lifecycle guard
//! - Run-scoped `std::sync::RwLock`-guarded `O(1)` FIFO cache supporting negative-miss caching
//! - Pre-chunk deduplication, direct positional batch projection, and fixed 5-bucket SQL templates

use futures::future::join_all;
use log::{debug, warn};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;
use thiserror::Error;

use crate::formid_value_lookup::{FormIdValueLookupError, FormIdValueLookupOutcome, LookupKey};

/// Unified run-scoped query cache capacity (entries include both hits and negative misses).
const QUERY_CACHE_CAPACITY: usize = 30_000;

/// Maximum number of deduplicated uncached pairs queried in one `UNION ALL` SQL statement.
const MAX_BATCH_CHUNK_SIZE: usize = 128;

/// Reachable stable-shape `UNION ALL` batch buckets for SQLite prepared-statement reuse.
const STABLE_BATCH_BUCKETS: [usize; 5] = [8, 16, 32, 64, 128];

/// Fixed template slots: 5 exact-case buckets + 5 `COLLATE nocase` buckets.
const BATCH_TEMPLATE_SLOTS: usize = STABLE_BATCH_BUCKETS.len() * 2;

/// Internal error type for SQLite engine initialization and SQL query execution.
#[derive(Debug, Error)]
pub(crate) enum SqliteEngineError {
    /// Failed to open or probe a database connection.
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

struct ConnectionAllocator;

impl ConnectionAllocator {
    fn calculate_max_connections() -> usize {
        let cpus = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1);
        cpus.saturating_mul(4).clamp(8, 64)
    }

    fn derive_allocation(configured_budget: usize, db_paths: &[PathBuf]) -> Vec<(PathBuf, usize)> {
        if db_paths.is_empty() {
            return Vec::new();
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

        ordered_paths
            .into_iter()
            .enumerate()
            .map(|(idx, path)| (path, base + usize::from(idx < remainder)))
            .collect()
    }
}

/// Bounded `O(1)` FIFO cache storing both hits (`Some(value)`) and negative misses (`None`).
struct BoundedFifoCache {
    capacity: usize,
    entries: HashMap<LookupKey, Option<String>>,
    order: VecDeque<LookupKey>,
}

impl BoundedFifoCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&self, key: &LookupKey) -> Option<&Option<String>> {
        self.entries.get(key)
    }

    fn insert(&mut self, key: LookupKey, value: Option<String>) {
        if self.capacity == 0 {
            return;
        }

        if let Some(existing) = self.entries.get_mut(&key) {
            *existing = value;
            return;
        }

        while self.entries.len() >= self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }

        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }
}

struct UniqueBatchEntry {
    key: LookupKey,
    slots: Vec<usize>,
    resolved: Option<String>,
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

/// Immutable run-scoped async SQLite engine backing [`crate::FormIdValueLookup`].
pub(crate) struct SqliteEngine {
    /// Immutable caller-ordered slice of opened pools confirmed to expose `game_table`.
    active_pools: Arc<[(PathBuf, SqlitePool)]>,
    /// Explicit closed-lifecycle flag shared across all clones via `Arc<SqliteEngine>`.
    closed: AtomicBool,
    /// Run-scoped bounded FIFO cache storing both hits (`Some`) and negative misses (`None`).
    cache: RwLock<BoundedFifoCache>,
    /// Immutable validated game table name (e.g. `"Fallout4"`, `"Skyrim"`).
    game_table: String,
    /// Prebuilt single-lookup SQL for exact-case plugin match.
    single_exact_sql: String,
    /// Prebuilt single-lookup SQL for `COLLATE nocase` plugin fallback.
    single_nocase_sql: String,
    /// Lazily initialized 5-bucket `UNION ALL` SQL templates (exact + `COLLATE nocase`).
    batch_templates: [OnceLock<String>; BATCH_TEMPLATE_SLOTS],
}

impl SqliteEngine {
    /// Validates that `table` is a safe unquoted SQLite identifier (`[A-Za-z_][A-Za-z0-9_]*`).
    pub(crate) fn validate_table_identifier(table: &str) -> Result<(), SqliteEngineError> {
        fn is_ident_char(ch: char) -> bool {
            ch.is_ascii_alphanumeric() || ch == '_'
        }

        let mut chars = table.chars();
        match chars.next() {
            Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
            _ => return Err(SqliteEngineError::InvalidTableIdentifier(table.to_string())),
        }
        if !chars.all(is_ident_char) {
            return Err(SqliteEngineError::InvalidTableIdentifier(table.to_string()));
        }
        Ok(())
    }

    /// Opens an immutable run-scoped SQLite engine over `db_paths` for `game_table`.
    pub(crate) async fn open(
        db_paths: Vec<PathBuf>,
        max_connections: Option<usize>,
        game_table: String,
    ) -> Result<Self, SqliteEngineError> {
        Self::validate_table_identifier(&game_table)?;

        let configured_budget =
            max_connections.unwrap_or_else(ConnectionAllocator::calculate_max_connections);
        let allocations = ConnectionAllocator::derive_allocation(configured_budget, &db_paths);

        let mut active_pools: Vec<(PathBuf, SqlitePool)> = Vec::with_capacity(allocations.len());

        for (path, allocation) in allocations {
            let opts = SqliteConnectOptions::new()
                .filename(&path)
                .synchronous(SqliteSynchronous::Normal)
                .read_only(true)
                .pragma("cache_size", "10000")
                .pragma("temp_store", "MEMORY")
                .pragma("mmap_size", "30000000");

            let pool = match SqlitePoolOptions::new()
                .max_connections(allocation as u32)
                .min_connections(1)
                .acquire_timeout(Duration::from_secs(30))
                .connect_with(opts)
                .await
            {
                Ok(pool) => pool,
                Err(error) => {
                    for (_, staged_pool) in active_pools {
                        staged_pool.close().await;
                    }
                    return Err(SqliteEngineError::OpenError(format!("{path:?}: {error}")));
                }
            };

            let has_active_game_table = match probe_sqlite_table_exists(&pool, &game_table).await {
                Ok(exists) => exists,
                Err(error) => {
                    pool.close().await;
                    for (_, staged_pool) in active_pools {
                        staged_pool.close().await;
                    }
                    return Err(SqliteEngineError::OpenError(format!("{path:?}: {error}")));
                }
            };

            if has_active_game_table {
                debug!("Opened active SQLite pool for {path:?} with allocation {allocation}");
                active_pools.push((path, pool));
            } else {
                debug!(
                    "Closing database {path:?} immediately: active game table {game_table:?} is absent"
                );
                pool.close().await;
            }
        }

        let single_exact_sql =
            format!("SELECT entry FROM {game_table} WHERE formid=? AND plugin=?");
        let single_nocase_sql =
            format!("SELECT entry FROM {game_table} WHERE formid=? AND plugin=? COLLATE nocase");

        Ok(Self {
            active_pools: Arc::from(active_pools),
            closed: AtomicBool::new(false),
            cache: RwLock::new(BoundedFifoCache::new(QUERY_CACHE_CAPACITY)),
            game_table,
            single_exact_sql,
            single_nocase_sql,
            batch_templates: std::array::from_fn(|_| OnceLock::new()),
        })
    }

    fn read_cache(&self) -> RwLockReadGuard<'_, BoundedFifoCache> {
        self.cache.read().unwrap_or_else(|poisoned| {
            warn!("FormID query cache read lock was poisoned - recovering");
            poisoned.into_inner()
        })
    }

    fn write_cache(&self) -> RwLockWriteGuard<'_, BoundedFifoCache> {
        self.cache.write().unwrap_or_else(|poisoned| {
            warn!("FormID query cache write lock was poisoned - recovering");
            poisoned.into_inner()
        })
    }

    fn ensure_open(&self, formid: &str, plugin: &str) -> Result<(), FormIdValueLookupError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(FormIdValueLookupError::operational_failure(
                formid,
                plugin,
                "FormID Value Lookup handle is closed",
            ));
        }

        Ok(())
    }

    fn active_pools_or_err(
        &self,
        formid: &str,
        plugin: &str,
    ) -> Result<&[(PathBuf, SqlitePool)], FormIdValueLookupError> {
        if self.active_pools.is_empty() {
            return Err(FormIdValueLookupError::operational_failure(
                formid,
                plugin,
                format!(
                    "no initialized database exposes active game table {:?}",
                    self.game_table
                ),
            ));
        }

        Ok(&self.active_pools)
    }

    fn build_union_all_query(game_table: &str, batch_len: usize, case_insensitive: bool) -> String {
        if batch_len == 0 {
            return String::new();
        }

        let per_select_size = 80 + game_table.len();
        let union_size = 11; // " UNION ALL "
        let estimated_size = batch_len * per_select_size + (batch_len - 1) * union_size;

        let mut query = String::with_capacity(estimated_size);

        for idx in 0..batch_len {
            if idx > 0 {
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

        MAX_BATCH_CHUNK_SIZE
    }

    fn pad_batch_to_bucket<T: Clone>(batch: &[T], bucket_len: usize) -> Vec<T> {
        if batch.is_empty() || batch.len() >= bucket_len {
            return batch.to_vec();
        }

        let mut padded = Vec::with_capacity(bucket_len);
        padded.extend_from_slice(batch);
        if let Some(pad_source) = batch.last() {
            padded.resize(bucket_len, pad_source.clone());
        }
        padded
    }

    fn batch_template(&self, bucket_len: usize, case_insensitive: bool) -> &str {
        let bucket_idx = STABLE_BATCH_BUCKETS
            .iter()
            .position(|&bucket| bucket == bucket_len)
            .expect("bucket_len must be one of STABLE_BATCH_BUCKETS");
        let slot = bucket_idx
            + if case_insensitive {
                STABLE_BATCH_BUCKETS.len()
            } else {
                0
            };
        self.batch_templates[slot]
            .get_or_init(|| {
                Self::build_union_all_query(&self.game_table, bucket_len, case_insensitive)
            })
            .as_str()
    }

    async fn execute_parallel_batch_query(
        pool_entries: &[(PathBuf, SqlitePool)],
        query: &str,
        bindings: &[(&str, &str)],
    ) -> Result<Vec<Vec<(String, String, String)>>, SqliteEngineError> {
        let query_futures = pool_entries.iter().map(|(db_path, pool)| async move {
            let mut sqlx_query = sqlx::query(sqlx::AssertSqlSafe(query));
            for &(formid, plugin) in bindings {
                sqlx_query = sqlx_query.bind(formid).bind(plugin);
            }

            let rows = sqlx_query.fetch_all(pool).await.map_err(|error| {
                SqliteEngineError::QueryError(format!("batch query in {db_path:?}: {error}"))
            })?;

            let mut per_db_rows = Vec::with_capacity(rows.len());
            for row in rows {
                let formid = row.try_get::<String, _>(0)?;
                let plugin = row.try_get::<String, _>(1)?;
                let entry = row.try_get::<String, _>(2)?;
                per_db_rows.push((formid, plugin, entry));
            }
            Ok::<_, SqliteEngineError>(per_db_rows)
        });

        let mut results = Vec::with_capacity(pool_entries.len());
        for per_db_result in join_all(query_futures).await {
            results.push(per_db_result?);
        }
        Ok(results)
    }

    fn merge_batch_rows(
        per_db_batches: Vec<Vec<(String, String, String)>>,
        pairs: &[(String, String)],
        unique_map: &HashMap<LookupKey, usize>,
        unique_uncached: &mut [UniqueBatchEntry],
    ) -> Result<(), FormIdValueLookupError> {
        for per_db_rows in per_db_batches {
            for (db_formid, db_plugin, entry) in per_db_rows {
                let key = LookupKey::new(&db_formid, &db_plugin);
                let Some(&unique_idx) = unique_map.get(&key) else {
                    warn!("No original key found for database result: {db_formid}:{db_plugin}");
                    continue;
                };

                let target = &mut unique_uncached[unique_idx];
                if target.resolved.is_some() {
                    continue;
                }

                if entry.trim().is_empty() {
                    let first_slot = target.slots[0];
                    return Err(FormIdValueLookupError::malformed_result(
                        &pairs[first_slot].0,
                        &pairs[first_slot].1,
                    ));
                }

                target.resolved = Some(entry);
            }
        }

        Ok(())
    }

    /// Resolves one FormID/plugin pair with strict error and blank-value semantics.
    pub(crate) async fn lookup(
        &self,
        formid: &str,
        plugin: &str,
    ) -> Result<FormIdValueLookupOutcome, FormIdValueLookupError> {
        self.ensure_open(formid, plugin)?;

        let cache_key = LookupKey::new(formid, plugin);

        {
            let cache = self.read_cache();
            if let Some(cached) = cache.get(&cache_key) {
                return Ok(match cached {
                    Some(value) => FormIdValueLookupOutcome::Found(value.clone()),
                    None => FormIdValueLookupOutcome::Missing,
                });
            }
        }

        let pool_entries = self.active_pools_or_err(formid, plugin)?;

        for (query_label, query) in [
            ("exact", self.single_exact_sql.as_str()),
            ("nocase", self.single_nocase_sql.as_str()),
        ] {
            for (db_path, pool) in pool_entries {
                let row = sqlx::query(sqlx::AssertSqlSafe(query))
                    .bind(formid)
                    .bind(plugin)
                    .fetch_optional(pool)
                    .await
                    .map_err(|error| {
                        FormIdValueLookupError::operational_failure(
                            formid,
                            plugin,
                            format!("{query_label} query in {db_path:?}: {error}"),
                        )
                    })?;

                if let Some(row) = row {
                    let value: String = row.try_get(0).map_err(|error| {
                        FormIdValueLookupError::operational_failure(
                            formid,
                            plugin,
                            error.to_string(),
                        )
                    })?;

                    if value.trim().is_empty() {
                        return Err(FormIdValueLookupError::malformed_result(formid, plugin));
                    }

                    {
                        let mut cache = self.write_cache();
                        if !self.closed.load(Ordering::Acquire) {
                            cache.insert(cache_key, Some(value.clone()));
                        }
                    }

                    debug!("Found FormID {formid} in database {db_path:?} via {query_label} query");
                    return Ok(FormIdValueLookupOutcome::Found(value));
                }
            }
        }

        {
            let mut cache = self.write_cache();
            if !self.closed.load(Ordering::Acquire) {
                cache.insert(cache_key, None);
            }
        }

        debug!("FormID {formid} not found in any database");
        Ok(FormIdValueLookupOutcome::Missing)
    }

    /// Resolves a batch directly into positional outcomes with pre-chunk deduplication.
    pub(crate) async fn lookup_batch(
        &self,
        pairs: Vec<(String, String)>,
    ) -> Result<Vec<FormIdValueLookupOutcome>, FormIdValueLookupError> {
        if pairs.is_empty() {
            return Ok(Vec::new());
        }

        self.ensure_open(&pairs[0].0, &pairs[0].1)?;

        let mut outcomes = vec![FormIdValueLookupOutcome::Missing; pairs.len()];
        let mut unique_uncached: Vec<UniqueBatchEntry> = Vec::new();
        let mut unique_map: HashMap<LookupKey, usize> = HashMap::new();

        {
            let cache = self.read_cache();
            for (slot, (formid, plugin)) in pairs.iter().enumerate() {
                let key = LookupKey::new(formid, plugin);
                if let Some(cached) = cache.get(&key) {
                    outcomes[slot] = match cached {
                        Some(value) => FormIdValueLookupOutcome::Found(value.clone()),
                        None => FormIdValueLookupOutcome::Missing,
                    };
                    continue;
                }

                if let Some(&existing_idx) = unique_map.get(&key) {
                    unique_uncached[existing_idx].slots.push(slot);
                } else {
                    let next_idx = unique_uncached.len();
                    unique_map.insert(key.clone(), next_idx);
                    unique_uncached.push(UniqueBatchEntry {
                        key,
                        slots: vec![slot],
                        resolved: None,
                    });
                }
            }
        }

        if unique_uncached.is_empty() {
            return Ok(outcomes);
        }

        let pool_entries = self.active_pools_or_err(&pairs[0].0, &pairs[0].1)?;

        for chunk_start in (0..unique_uncached.len()).step_by(MAX_BATCH_CHUNK_SIZE) {
            let chunk_end = (chunk_start + MAX_BATCH_CHUNK_SIZE).min(unique_uncached.len());

            let exact_pairs: Vec<(&str, &str)> = unique_uncached[chunk_start..chunk_end]
                .iter()
                .map(|entry| {
                    let slot = entry.slots[0];
                    (pairs[slot].0.as_str(), pairs[slot].1.as_str())
                })
                .collect();
            let exact_bucket_len = Self::select_stable_bucket_len(exact_pairs.len());
            let padded_exact = Self::pad_batch_to_bucket(&exact_pairs, exact_bucket_len);
            let exact_query = self.batch_template(exact_bucket_len, false);

            let exact_rows =
                Self::execute_parallel_batch_query(pool_entries, exact_query, &padded_exact)
                    .await
                    .map_err(|error| {
                        FormIdValueLookupError::operational_failure(
                            &pairs[0].0,
                            &pairs[0].1,
                            error.to_string(),
                        )
                    })?;
            Self::merge_batch_rows(exact_rows, &pairs, &unique_map, &mut unique_uncached)?;

            let unresolved_pairs: Vec<(&str, &str)> = unique_uncached[chunk_start..chunk_end]
                .iter()
                .filter(|entry| entry.resolved.is_none())
                .map(|entry| {
                    let slot = entry.slots[0];
                    (pairs[slot].0.as_str(), pairs[slot].1.as_str())
                })
                .collect();

            if !unresolved_pairs.is_empty() {
                let nocase_bucket_len = Self::select_stable_bucket_len(unresolved_pairs.len());
                let padded_nocase = Self::pad_batch_to_bucket(&unresolved_pairs, nocase_bucket_len);
                let nocase_query = self.batch_template(nocase_bucket_len, true);

                let nocase_rows =
                    Self::execute_parallel_batch_query(pool_entries, nocase_query, &padded_nocase)
                        .await
                        .map_err(|error| {
                            FormIdValueLookupError::operational_failure(
                                &pairs[0].0,
                                &pairs[0].1,
                                error.to_string(),
                            )
                        })?;
                Self::merge_batch_rows(nocase_rows, &pairs, &unique_map, &mut unique_uncached)?;
            }
        }

        for entry in &unique_uncached {
            if let Some(value) = &entry.resolved {
                for &slot in &entry.slots {
                    outcomes[slot] = FormIdValueLookupOutcome::Found(value.clone());
                }
            }
        }

        {
            let mut cache = self.write_cache();
            if !self.closed.load(Ordering::Acquire) {
                for entry in unique_uncached {
                    cache.insert(entry.key, entry.resolved);
                }
            }
        }

        Ok(outcomes)
    }

    /// Evicts all cached hits and negative misses while keeping SQLite pools open.
    pub(crate) fn clear_cache(&self) {
        self.write_cache().clear();
    }

    /// Marks the engine closed, clears the cache, and idempotently closes all SQLite pools.
    pub(crate) async fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.write_cache().clear();

        for (db_path, pool) in self.active_pools.iter() {
            pool.close().await;
            debug!("Closed connection pool for {db_path:?}");
        }
    }
}

// Keep the repository's required sibling-test declaration intact under rustfmt.
#[rustfmt::skip]
#[cfg(test)] #[path = "sqlite_engine_tests.rs"] mod tests;
