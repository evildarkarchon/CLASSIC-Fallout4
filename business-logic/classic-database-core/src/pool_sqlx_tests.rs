// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::*;
use tempfile::NamedTempFile;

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

    let opts = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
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

#[test]
fn test_adaptive_connection_budget_within_bounds() {
    let value = ConnectionAllocator::calculate_max_connections();
    assert!(
        (8..=64).contains(&value),
        "max_connections should be clamped between 8 and 64, got {}",
        value
    );
}

#[test]
fn test_global_budget_distribution_multi_db() {
    let paths = vec![
        PathBuf::from("z.db"),
        PathBuf::from("a.db"),
        PathBuf::from("m.db"),
        PathBuf::from("z.db"),
    ];
    let plan = ConnectionAllocator::derive_allocation(8, &paths);
    assert_eq!(
        plan.allocations,
        vec![
            (PathBuf::from("z.db"), 3),
            (PathBuf::from("a.db"), 3),
            (PathBuf::from("m.db"), 2),
        ]
    );
}

#[test]
fn test_low_budget_clamp_distribution() {
    let paths = vec![
        PathBuf::from("a.db"),
        PathBuf::from("b.db"),
        PathBuf::from("c.db"),
    ];
    let plan = ConnectionAllocator::derive_allocation(2, &paths);
    let allocations: Vec<usize> = plan.allocations.iter().map(|(_, n)| *n).collect();
    assert_eq!(allocations, vec![1, 1, 1]);
}

#[tokio::test]
async fn test_pool_open_with_file() {
    let table_name = "TestTable";
    let entries = [("12345678", "TestPlugin.esp", "Test Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await
    .expect("opening valid SQLite file should succeed");

    assert_eq!(pool.active_pools.len(), 1);
    pool.close().await.unwrap();
}

#[tokio::test]
async fn test_pool_close_and_cleanup() {
    let table_name = "CloseTable";
    let entries = [("11111111", "Close.esp", "Close Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await
    .unwrap();

    let _ = pool
        .get_entry_strict("11111111", "Close.esp")
        .await
        .unwrap();
    assert!(!pool.query_cache.entries.is_empty());

    pool.close().await.unwrap();
    assert!(pool.query_cache.entries.is_empty());
}

// =========================================================================
// Caching, Eviction & Proactive Cleanup Tests
// =========================================================================

#[test]
fn test_cache_entry_creation() {
    let entry = CacheEntry::new("test_value".to_string(), Duration::from_secs(60));
    assert_eq!(entry.value, "test_value");
    assert!(!entry.is_expired());
}

#[test]
fn test_cache_entry_expiration() {
    let entry = CacheEntry::new("test_value".to_string(), Duration::from_millis(1));
    std::thread::sleep(Duration::from_millis(10));
    assert!(entry.is_expired());
}

#[test]
fn test_cache_key_creation() {
    let key = CacheKey::new("Fallout4", "12345678", "TestMod.esp");
    assert_eq!(key.game_table, "Fallout4");
    assert_eq!(key.formid, "12345678");
    assert_eq!(key.plugin, "testmod.esp");
}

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

#[tokio::test]
async fn test_cache_clear_all() {
    let table_name = "ClearAllTable";
    let entries = [
        ("00000001", "Test1.esp", "Entry 1"),
        ("00000002", "Test2.esp", "Entry 2"),
    ];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_secs(300),
        table_name.to_string(),
    )
    .await
    .unwrap();

    let _ = pool.get_entry_strict("00000001", "Test1.esp").await.unwrap();
    let _ = pool.get_entry_strict("00000002", "Test2.esp").await.unwrap();
    assert!(pool.query_cache.entries.len() >= 2);

    let removed = pool.clear_cache(false);
    assert!(removed >= 2);
    assert!(pool.query_cache.entries.is_empty());

    pool.close().await.unwrap();
}

#[test]
fn test_cache_clear_expired_only() {
    let cache = QueryCache::with_config(QueryCacheConfig::default_with_ttl(Duration::from_secs(
        300,
    )));

    let expired_key = CacheKey::new("TestTable", "expired", "plugin");
    let fresh_key = CacheKey::new("TestTable", "fresh", "plugin");

    cache.entries.insert(
        expired_key,
        CacheEntry::new("expired_value".to_string(), Duration::from_millis(1)),
    );
    cache.entries.insert(
        fresh_key.clone(),
        CacheEntry::new("fresh_value".to_string(), Duration::from_secs(300)),
    );

    std::thread::sleep(Duration::from_millis(10));

    assert_eq!(cache.entries.len(), 2);

    let removed = cache.clear(true);
    assert_eq!(removed, 1);
    assert_eq!(cache.entries.len(), 1);
    assert!(cache.entries.contains_key(&fresh_key));
}

#[tokio::test]
async fn test_cache_ttl_expiration_with_short_ttl() {
    let table_name = "TtlTable";
    let entries = [("TTLTEST1", "Ttl.esp", "TTL Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_millis(10),
        table_name.to_string(),
    )
    .await
    .unwrap();

    let _ = pool.get_entry_strict("TTLTEST1", "Ttl.esp").await.unwrap();
    assert_eq!(pool.query_cache.entries.len(), 1);

    std::thread::sleep(Duration::from_millis(20));

    let removed = pool.clear_cache(true);
    assert_eq!(removed, 1);
    assert!(pool.query_cache.entries.is_empty());

    pool.close().await.unwrap();
}

#[test]
fn test_cache_eviction_deterministic_oldest_first() {
    let cache = QueryCache::with_config(QueryCacheConfig {
        capacity: 2,
        ..QueryCacheConfig::default_with_ttl(Duration::from_secs(300))
    });

    cache.insert_with_eviction(
        CacheKey::new("TestTable", "00000001", "plugin.esp"),
        "Entry 1".to_string(),
        Duration::from_secs(300),
    );
    cache.insert_with_eviction(
        CacheKey::new("TestTable", "00000002", "plugin.esp"),
        "Entry 2".to_string(),
        Duration::from_secs(300),
    );
    cache.insert_with_eviction(
        CacheKey::new("TestTable", "00000003", "plugin.esp"),
        "Entry 3".to_string(),
        Duration::from_secs(300),
    );

    assert_eq!(cache.entries.len(), 2);
    assert!(
        !cache
            .entries
            .contains_key(&CacheKey::new("TestTable", "00000001", "plugin.esp"))
    );
    assert!(
        cache
            .entries
            .contains_key(&CacheKey::new("TestTable", "00000002", "plugin.esp"))
    );
    assert!(
        cache
            .entries
            .contains_key(&CacheKey::new("TestTable", "00000003", "plugin.esp"))
    );
}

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

    let pool = DatabasePool::open_with_cache_config(
        vec![db_path],
        Some(4),
        QueryCacheConfig {
            capacity: 5,
            ..QueryCacheConfig::default_with_ttl(Duration::from_secs(300))
        },
        table_name.to_string(),
    )
    .await
    .unwrap();

    for (formid, plugin, _) in &entries {
        let _ = pool.get_entry_strict(formid, plugin).await.unwrap();
    }

    assert!(pool.query_cache.entries.len() <= 5);

    pool.close().await.unwrap();
}

#[test]
fn test_preferred_eviction_target_for_large_capacity() {
    assert_eq!(QueryCache::preferred_eviction_target(2048), 2048);
    assert_eq!(QueryCache::preferred_eviction_target(30_000), 28_125);
}

// =========================================================================
// Strict Query, Stable Batch Bucket & SQL Template Tests
// =========================================================================

#[tokio::test]
async fn test_formid_lookup_hit() {
    let table_name = "LookupTable";
    let entries = [(
        "ABCD1234",
        "TestMod.esp",
        "This is a test entry for FormID lookup",
    )];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await
    .unwrap();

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

#[tokio::test]
async fn test_formid_lookup_miss() {
    let table_name = "MissTable";
    let entries = [("11111111", "Existing.esp", "Existing Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await
    .unwrap();

    let result = pool
        .get_entry_strict("99999999", "NonExistent.esp")
        .await
        .unwrap();
    assert_eq!(result, None);

    pool.close().await.unwrap();
}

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

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await
    .unwrap();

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

#[tokio::test]
async fn test_batch_query_case_insensitive_plugin() {
    let table_name = "CaseTable";
    let entries = [("CASE0001", "TestMod.esp", "Case Test Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await
    .unwrap();

    let pairs = vec![("CASE0001".to_string(), "TESTMOD.ESP".to_string())];
    let results = pool.get_entries_batch_strict(pairs, 100).await.unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(
        results.get("CASE0001:TESTMOD.ESP"),
        Some(&"Case Test Entry".to_string())
    );

    pool.close().await.unwrap();
}

#[tokio::test]
async fn test_batch_query_empty_input() {
    let pool = DatabasePool::open(
        Vec::new(),
        Some(4),
        Duration::from_secs(60),
        "TestTable".to_string(),
    )
    .await
    .unwrap();
    let results = pool.get_entries_batch_strict(vec![], 100).await.unwrap();
    assert!(results.is_empty());
}

#[tokio::test]
async fn test_batch_query_mixed_hit_miss_preserves_output_keys() {
    let table_name = "MixedMappingTable";
    let entries = [("MIX0001", "Mix.esp", "Mixed Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await
    .unwrap();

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
    let cache = QueryCache::with_config(QueryCacheConfig::default_with_ttl(Duration::from_secs(
        60,
    )));
    let first = cache.get_or_build_template("Fallout4", 16, false);
    let second = cache.get_or_build_template("Fallout4", 16, false);
    let third = cache.get_or_build_template("Skyrim", 16, false);
    let fourth = cache.get_or_build_template("Fallout4", 16, true);

    assert_eq!(first, second);
    assert_ne!(first, third);
    assert_ne!(first, fourth);
    assert_eq!(cache.templates.len(), 3);
}

// =========================================================================
// Strict Error Handling & Lifecycle Edge Cases
// =========================================================================

#[tokio::test]
async fn test_open_missing_database_file() {
    let result = DatabasePool::open(
        vec![PathBuf::from("/nonexistent/path/database.db")],
        Some(4),
        Duration::from_secs(60),
        "TestTable".to_string(),
    )
    .await;

    assert!(matches!(result, Err(DatabaseError::OpenError(_))));
}

#[tokio::test]
async fn test_open_fails_strictly_when_one_candidate_vanishes() {
    let table_name = "VanishTable";
    let entries = [("12345678", "TestPlugin.esp", "Test Entry")];
    let (_temp_file, valid_path) = create_test_database(table_name, &entries).await.unwrap();
    let missing_path = PathBuf::from("/nonexistent/path/vanished.db");

    let result = DatabasePool::open(
        vec![valid_path, missing_path],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await;

    assert!(matches!(result, Err(DatabaseError::OpenError(_))));
}

#[tokio::test]
async fn test_strict_query_on_closed_pool_errors() {
    let table_name = "ClosedTable";
    let entries = [("CLOSED01", "Closed.esp", "Closed Entry")];
    let (_temp_file, db_path) = create_test_database(table_name, &entries).await.unwrap();

    let pool = DatabasePool::open(
        vec![db_path],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await
    .unwrap();
    pool.close().await.unwrap();

    let result = pool.get_entry_strict("CLOSED01", "Closed.esp").await;
    assert!(matches!(result, Err(DatabaseError::QueryError(_))));
}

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

    let pool = DatabasePool::open(
        vec![db_path1, db_path2],
        Some(4),
        Duration::from_secs(60),
        table_name.to_string(),
    )
    .await
    .unwrap();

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

#[test]
fn test_scan_workload_cache_config_defaults() {
    let config = QueryCacheConfig::scan_workload();
    assert_eq!(config.capacity, 30_000);
    assert_eq!(config.ttl, Duration::from_secs(1800));
    assert_eq!(config.cleanup_threshold, 4_096);
    assert_eq!(config.cleanup_interval, Duration::from_secs(300));
}
