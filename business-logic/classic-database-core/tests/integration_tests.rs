//! Integration tests for `classic-database-core`'s public `FormIdValueLookup` facade.
//!
//! These tests exercise the sole public crate seam against real SQLite databases,
//! multi-database candidate lists, strict error handling, batch ordering, concurrency,
//! cache clearing, and explicit async teardown.

// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use classic_database_core::{
    FormIdValueLookup, FormIdValueLookupEntry, FormIdValueLookupInMemoryReply,
    FormIdValueLookupOutcome,
};
use sqlx::sqlite::SqlitePoolOptions;
use std::io::Write;
use std::path::PathBuf;
use tempfile::NamedTempFile;

// ============================================================================
// Test Fixture Helpers
// ============================================================================

async fn create_raw_sqlite_fixture(statements: &[&str]) -> (NamedTempFile, PathBuf) {
    let temp_file = NamedTempFile::with_suffix(".db").expect("temporary SQLite file should open");
    let db_path = temp_file.path().to_path_buf();

    let conn_str = format!("sqlite://{}?mode=rwc", db_path.display());
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&conn_str)
        .await
        .expect("SQLite fixture connection should succeed");

    for statement in statements {
        sqlx::query(sqlx::AssertSqlSafe((*statement).to_string()))
            .execute(&pool)
            .await
            .expect("SQLite fixture setup statement should succeed");
    }

    pool.close().await;
    (temp_file, db_path)
}

async fn create_test_database(
    table_name: &str,
    entries: &[(&str, &str, &str)],
) -> (NamedTempFile, PathBuf) {
    let temp_file = NamedTempFile::with_suffix(".db").expect("temporary SQLite file should open");
    let db_path = temp_file.path().to_path_buf();

    let conn_str = format!("sqlite://{}?mode=rwc", db_path.display());
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&conn_str)
        .await
        .expect("SQLite fixture connection should succeed");

    let create_table_sql = format!(
        "CREATE TABLE IF NOT EXISTS {table_name} (
            formid TEXT NOT NULL,
            plugin TEXT NOT NULL,
            entry TEXT NOT NULL,
            PRIMARY KEY (formid, plugin)
        )"
    );
    sqlx::query(sqlx::AssertSqlSafe(create_table_sql.as_str()))
        .execute(&pool)
        .await
        .expect("table creation should succeed");

    for (formid, plugin, entry) in entries {
        let insert_sql =
            format!("INSERT OR REPLACE INTO {table_name} (formid, plugin, entry) VALUES (?, ?, ?)");
        sqlx::query(sqlx::AssertSqlSafe(insert_sql.as_str()))
            .bind(*formid)
            .bind(*plugin)
            .bind(*entry)
            .execute(&pool)
            .await
            .expect("fixture insert should succeed");
    }

    pool.close().await;
    (temp_file, db_path)
}

fn create_corrupt_sqlite_file() -> (NamedTempFile, PathBuf) {
    let mut temp_file = NamedTempFile::with_suffix(".db").expect("corrupt temp file should open");
    temp_file
        .write_all(b"corrupt non-sqlite payload")
        .expect("corrupt bytes should write");
    temp_file.flush().expect("corrupt file should flush");
    let path = temp_file.path().to_path_buf();
    (temp_file, path)
}

// ============================================================================
// Single-File `FormIdValueLookup::sqlite`
// ============================================================================

mod single_file_sqlite {
    use super::*;

    #[tokio::test]
    async fn resolves_hits_misses_and_case_insensitive_plugins() {
        let entries = [
            ("000001", "Fallout4.esm", "Base Game Record 1"),
            ("000002", "DLCCoast.esm", "Far Harbor Record 1"),
            ("000800", "TestMod.esp", "Mod Record 1"),
        ];
        let (_file, db_path) = create_test_database("Fallout4", &entries).await;

        let lookup = FormIdValueLookup::sqlite(db_path, "Fallout4".to_string())
            .await
            .expect("single-file sqlite lookup should open");

        assert_eq!(
            lookup
                .lookup("000001", "Fallout4.esm")
                .await
                .expect("exact hit should succeed"),
            FormIdValueLookupOutcome::Found("Base Game Record 1".to_string())
        );
        assert_eq!(
            lookup
                .lookup("000800", "TESTMOD.ESP")
                .await
                .expect("case-insensitive plugin hit should succeed"),
            FormIdValueLookupOutcome::Found("Mod Record 1".to_string())
        );
        assert_eq!(
            lookup
                .lookup("FFFFFF", "Missing.esp")
                .await
                .expect("miss should succeed as Missing"),
            FormIdValueLookupOutcome::Missing
        );

        lookup.close().await.expect("close should succeed");
    }

    #[tokio::test]
    async fn rejects_missing_path_strictly() {
        let temp_dir = tempfile::tempdir().expect("temp dir should open");
        let missing_path = temp_dir.path().join("does-not-exist.db");

        let error = FormIdValueLookup::sqlite(missing_path, "Fallout4".to_string())
            .await
            .expect_err("single-file sqlite must fail strictly when path does not exist");

        assert_eq!(error.code(), "operational_failure");
        assert_eq!(error.formid(), None);
        assert_eq!(error.plugin(), None);
        assert!(error.message().contains("database file not found"));
    }

    #[tokio::test]
    async fn rejects_corrupt_file_strictly() {
        let (_file, corrupt_path) = create_corrupt_sqlite_file();

        let error = FormIdValueLookup::sqlite(corrupt_path, "Fallout4".to_string())
            .await
            .expect_err("single-file sqlite must fail strictly on corrupt file");

        assert_eq!(error.code(), "operational_failure");
        assert_eq!(error.formid(), None);
        assert_eq!(error.plugin(), None);
    }
}

// ============================================================================
// Multi-File `FormIdValueLookup::sqlite_databases`
// ============================================================================

mod multi_file_sqlite_databases {
    use super::*;

    #[tokio::test]
    async fn resolves_single_and_batch_across_multiple_databases() {
        let (_file1, db1_path) = create_test_database(
            "Fallout4",
            &[
                ("000101", "Fallout4.esm", "Main Entry 1"),
                ("000102", "Fallout4.esm", "Main Entry 2"),
            ],
        )
        .await;
        let (_file2, db2_path) = create_test_database(
            "Fallout4",
            &[
                ("000201", "LocalMod.esp", "Local Entry 1"),
                ("000202", "LocalMod.esp", "Local Entry 2"),
            ],
        )
        .await;

        let lookup =
            FormIdValueLookup::sqlite_databases(vec![db1_path, db2_path], "Fallout4".to_string())
                .await
                .expect("multi-database lookup should open");

        assert_eq!(
            lookup
                .lookup("000101", "Fallout4.esm")
                .await
                .expect("DB1 hit should succeed"),
            FormIdValueLookupOutcome::Found("Main Entry 1".to_string())
        );
        assert_eq!(
            lookup
                .lookup("000201", "localmod.esp")
                .await
                .expect("DB2 case-insensitive hit should succeed"),
            FormIdValueLookupOutcome::Found("Local Entry 1".to_string())
        );

        let outcomes = lookup
            .lookup_batch(vec![
                ("000102".to_string(), "Fallout4.esm".to_string()),
                ("000202".to_string(), "LOCALMOD.ESP".to_string()),
                ("999999".to_string(), "Missing.esp".to_string()),
            ])
            .await
            .expect("multi-DB batch lookup should succeed");

        assert_eq!(
            outcomes,
            vec![
                FormIdValueLookupOutcome::Found("Main Entry 2".to_string()),
                FormIdValueLookupOutcome::Found("Local Entry 2".to_string()),
                FormIdValueLookupOutcome::Missing,
            ]
        );

        lookup.close().await.expect("close should succeed");
    }

    #[tokio::test]
    async fn skips_missing_candidates_and_returns_disabled_when_empty() {
        let temp_dir = tempfile::tempdir().expect("temp dir should open");
        let missing_a = temp_dir.path().join("missing-main.db");
        let missing_b = temp_dir.path().join("missing-local.db");

        // All missing -> Disabled
        let disabled_from_missing = FormIdValueLookup::sqlite_databases(
            vec![missing_a.clone(), missing_b],
            "Fallout4".to_string(),
        )
        .await
        .expect("all-missing candidates should return Disabled lookup");
        assert_eq!(
            disabled_from_missing
                .lookup("000101", "Fallout4.esm")
                .await
                .expect("disabled lookup should succeed"),
            FormIdValueLookupOutcome::Disabled
        );
        assert_eq!(
            disabled_from_missing
                .lookup_batch(vec![("000101".to_string(), "Fallout4.esm".to_string())])
                .await
                .expect("disabled batch lookup should succeed"),
            vec![FormIdValueLookupOutcome::Disabled]
        );

        // Empty list -> Disabled
        let disabled_from_empty =
            FormIdValueLookup::sqlite_databases(Vec::new(), "Fallout4".to_string())
                .await
                .expect("empty candidate list should return Disabled lookup");
        assert_eq!(
            disabled_from_empty
                .lookup("000101", "Fallout4.esm")
                .await
                .expect("disabled lookup should succeed"),
            FormIdValueLookupOutcome::Disabled
        );

        // Missing + existing -> skips missing and resolves from existing
        let (_file, existing_path) =
            create_test_database("Fallout4", &[("000301", "Live.esp", "Live Entry")]).await;
        let mixed = FormIdValueLookup::sqlite_databases(
            vec![missing_a, existing_path],
            "Fallout4".to_string(),
        )
        .await
        .expect("mixed missing/existing candidates should open existing database");

        assert_eq!(
            mixed
                .lookup("000301", "Live.esp")
                .await
                .expect("existing DB lookup should succeed"),
            FormIdValueLookupOutcome::Found("Live Entry".to_string())
        );

        mixed.close().await.expect("close should succeed");
    }

    #[tokio::test]
    async fn fails_strictly_when_existing_candidate_is_corrupt() {
        let (_valid_file, valid_path) =
            create_test_database("Fallout4", &[("000401", "Valid.esp", "Valid Entry")]).await;
        let (_corrupt_file, corrupt_path) = create_corrupt_sqlite_file();

        let error = FormIdValueLookup::sqlite_databases(
            vec![valid_path, corrupt_path],
            "Fallout4".to_string(),
        )
        .await
        .expect_err("corrupt existing candidate must fail initialization strictly");

        assert_eq!(error.code(), "operational_failure");
        assert_eq!(error.formid(), None);
        assert_eq!(error.plugin(), None);
    }
}

// ============================================================================
// Upfront Table Validation & Cached Table Presence
// ============================================================================

mod table_validation_and_presence {
    use super::*;

    #[tokio::test]
    async fn validates_table_identifier_upfront_in_sqlite_and_sqlite_databases() {
        let (_file, db_path) =
            create_test_database("Fallout4", &[("000001", "Fallout4.esm", "Entry")]).await;

        for invalid_table in [
            "",
            "Fallout 4",
            "Fallout-4",
            "1Fallout4",
            "Fallout4; DROP TABLE Fallout4--",
        ] {
            let single_err = FormIdValueLookup::sqlite(db_path.clone(), invalid_table.to_string())
                .await
                .expect_err("sqlite must reject invalid table identifier upfront");
            assert_eq!(single_err.code(), "operational_failure");
            assert_eq!(single_err.formid(), None);
            assert!(
                single_err
                    .message()
                    .contains("Invalid game table identifier")
            );

            let multi_err =
                FormIdValueLookup::sqlite_databases(Vec::new(), invalid_table.to_string())
                    .await
                    .expect_err("sqlite_databases must reject invalid table identifier upfront");
            assert_eq!(multi_err.code(), "operational_failure");
            assert_eq!(multi_err.formid(), None);
            assert!(
                multi_err
                    .message()
                    .contains("Invalid game table identifier")
            );
        }
    }

    #[tokio::test]
    async fn cached_table_presence_across_multi_game_databases() {
        let (_fo4_file, fo4_path) =
            create_test_database("Fallout4", &[("000501", "Fallout4.esm", "FO4 Record")]).await;
        let (_skyrim_file, skyrim_path) =
            create_test_database("Skyrim", &[("000502", "Skyrim.esm", "Skyrim Record")]).await;

        // Mixed Fallout4 + Skyrim DBs -> Fallout4 succeeds, skipping Skyrim pool
        let mixed = FormIdValueLookup::sqlite_databases(
            vec![skyrim_path.clone(), fo4_path],
            "Fallout4".to_string(),
        )
        .await
        .expect("mixed-game databases should open");

        assert_eq!(
            mixed
                .lookup("000501", "Fallout4.esm")
                .await
                .expect("single lookup should succeed using matching pool"),
            FormIdValueLookupOutcome::Found("FO4 Record".to_string())
        );
        assert_eq!(
            mixed
                .lookup_batch(vec![
                    ("000501".to_string(), "Fallout4.esm".to_string()),
                    ("000502".to_string(), "Skyrim.esm".to_string()),
                ])
                .await
                .expect("batch lookup should ignore other-game pool"),
            vec![
                FormIdValueLookupOutcome::Found("FO4 Record".to_string()),
                FormIdValueLookupOutcome::Missing,
            ]
        );
        mixed.close().await.expect("close should succeed");

        // Skyrim-only DB queried for Fallout4 -> strict operational_failure
        let wrong_game =
            FormIdValueLookup::sqlite_databases(vec![skyrim_path.clone()], "Fallout4".to_string())
                .await
                .expect("wrong-game database opens before strict query enforcement");

        let single_err = wrong_game
            .lookup("000501", "Fallout4.esm")
            .await
            .expect_err("missing active game table across all pools must fail strictly");
        assert_eq!(single_err.code(), "operational_failure");
        assert!(
            single_err
                .message()
                .contains("no initialized database exposes active game table \"Fallout4\"")
        );

        let batch_err = wrong_game
            .lookup_batch(vec![("000501".to_string(), "Fallout4.esm".to_string())])
            .await
            .expect_err("batch must fail strictly when no pool exposes active game table");
        assert_eq!(batch_err.code(), "operational_failure");

        // Mutating SQLite externally after open does not trigger per-query sqlite_schema re-probe
        let rw_conn = format!("sqlite://{}?mode=rw", skyrim_path.display());
        let rw_pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&rw_conn)
            .await
            .expect("external rw connection should open");
        sqlx::query(
            "CREATE TABLE Fallout4 (formid TEXT NOT NULL, plugin TEXT NOT NULL, entry TEXT NOT NULL)",
        )
        .execute(&rw_pool)
        .await
        .expect("external table creation should succeed");
        sqlx::query(
            "INSERT INTO Fallout4 (formid, plugin, entry) VALUES ('000501', 'Fallout4.esm', 'Late Row')",
        )
        .execute(&rw_pool)
        .await
        .expect("external insert should succeed");
        rw_pool.close().await;

        let cached_err = wrong_game
            .lookup("000501", "Fallout4.esm")
            .await
            .expect_err("cached absent table presence must not re-probe sqlite_schema");
        assert_eq!(cached_err.code(), "operational_failure");

        wrong_game.close().await.expect("close should succeed");
    }
}

// ============================================================================
// Strict Error Semantics (`malformed_result` & `operational_failure`)
// ============================================================================

mod strict_errors {
    use super::*;

    #[tokio::test]
    async fn blank_sqlite_entry_returns_malformed_result_on_single_and_batch() {
        let (_file, db_path) = create_test_database(
            "Fallout4",
            &[
                ("000601", "Valid.esp", "Valid Value"),
                ("000602", "Blank.esp", "   \t  "),
            ],
        )
        .await;

        let lookup = FormIdValueLookup::sqlite(db_path, "Fallout4".to_string())
            .await
            .expect("sqlite lookup should open");

        let single_err = lookup
            .lookup("000602", "Blank.esp")
            .await
            .expect_err("blank SQLite entry must fail with malformed_result");
        assert_eq!(single_err.code(), "malformed_result");
        assert_eq!(single_err.formid(), Some("000602"));
        assert_eq!(single_err.plugin(), Some("Blank.esp"));

        let batch_err = lookup
            .lookup_batch(vec![
                ("000601".to_string(), "Valid.esp".to_string()),
                ("000602".to_string(), "Blank.esp".to_string()),
            ])
            .await
            .expect_err("batch containing a blank entry must fail the whole batch");
        assert_eq!(batch_err.code(), "malformed_result");
        assert_eq!(batch_err.formid(), Some("000602"));
        assert_eq!(batch_err.plugin(), Some("Blank.esp"));

        lookup.close().await.expect("close should succeed");
    }

    #[tokio::test]
    async fn malformed_schema_returns_operational_failure_without_partial_misses() {
        let (_file, broken_path) = create_raw_sqlite_fixture(&[
            "CREATE TABLE Fallout4 (formid TEXT NOT NULL, plugin TEXT NOT NULL)",
        ])
        .await;

        let lookup = FormIdValueLookup::sqlite(broken_path, "Fallout4".to_string())
            .await
            .expect("broken-schema DB opens before query");

        let single_err = lookup
            .lookup("000701", "Broken.esp")
            .await
            .expect_err("missing column must fail with operational_failure");
        assert_eq!(single_err.code(), "operational_failure");
        assert_eq!(single_err.formid(), Some("000701"));
        assert_eq!(single_err.plugin(), Some("Broken.esp"));
        assert!(single_err.message().contains("no such column: entry"));

        let batch_err = lookup
            .lookup_batch(vec![
                ("000701".to_string(), "Broken.esp".to_string()),
                ("000702".to_string(), "Broken.esp".to_string()),
            ])
            .await
            .expect_err("broken-schema batch must fail all-or-error");
        assert_eq!(batch_err.code(), "operational_failure");
        assert!(batch_err.message().contains("no such column: entry"));

        lookup.close().await.expect("close should succeed");
    }

    #[tokio::test]
    async fn in_memory_adapter_preserves_malformed_and_operational_errors() {
        let lookup = FormIdValueLookup::in_memory(vec![
            FormIdValueLookupEntry::new(
                "000801",
                "Mod.esp",
                FormIdValueLookupInMemoryReply::Value(Some("Laser Rifle".to_string())),
            ),
            FormIdValueLookupEntry::new(
                "000802",
                "Mod.esp",
                FormIdValueLookupInMemoryReply::Value(Some("  ".to_string())),
            ),
            FormIdValueLookupEntry::new(
                "000803",
                "Mod.esp",
                FormIdValueLookupInMemoryReply::OperationalFailure("offline".to_string()),
            ),
        ]);

        assert_eq!(
            lookup.lookup("000801", "MOD.ESP").await.unwrap(),
            FormIdValueLookupOutcome::Found("Laser Rifle".to_string())
        );
        assert_eq!(
            lookup.lookup("000899", "Mod.esp").await.unwrap(),
            FormIdValueLookupOutcome::Missing
        );
        assert_eq!(
            lookup.lookup("000802", "Mod.esp").await.unwrap_err().code(),
            "malformed_result"
        );
        assert_eq!(
            lookup.lookup("000803", "Mod.esp").await.unwrap_err().code(),
            "operational_failure"
        );
    }
}

// ============================================================================
// Batch Ordering
// ============================================================================

mod batch_ordering {
    use super::*;

    #[tokio::test]
    async fn lookup_batch_preserves_positional_order_across_chunks_duplicates_and_misses() {
        // Populate 140 rows (> internal 128-pair chunk size) across two DBs.
        let entries1: Vec<(String, String, String)> = (0..100)
            .map(|i| {
                (
                    format!("B1_{i:04}"),
                    "Primary.esp".to_string(),
                    format!("Primary Entry {i}"),
                )
            })
            .collect();
        let entries1_refs: Vec<(&str, &str, &str)> = entries1
            .iter()
            .map(|(f, p, e)| (f.as_str(), p.as_str(), e.as_str()))
            .collect();
        let (_file1, db1_path) = create_test_database("Fallout4", &entries1_refs).await;

        let entries2: Vec<(String, String, String)> = (100..140)
            .map(|i| {
                (
                    format!("B2_{i:04}"),
                    "Secondary.esp".to_string(),
                    format!("Secondary Entry {i}"),
                )
            })
            .collect();
        let entries2_refs: Vec<(&str, &str, &str)> = entries2
            .iter()
            .map(|(f, p, e)| (f.as_str(), p.as_str(), e.as_str()))
            .collect();
        let (_file2, db2_path) = create_test_database("Fallout4", &entries2_refs).await;

        let lookup =
            FormIdValueLookup::sqlite_databases(vec![db1_path, db2_path], "Fallout4".to_string())
                .await
                .expect("multi-DB lookup should open");

        // Empty batch returns empty Vec.
        assert_eq!(
            lookup
                .lookup_batch(Vec::new())
                .await
                .expect("empty batch should succeed"),
            Vec::new()
        );

        // Interleave hits (both exact and mixed case), misses, and duplicate pairs > 128 total.
        let mut request = Vec::new();
        let mut expected = Vec::new();
        for i in 0..140 {
            if i % 7 == 0 {
                request.push((format!("MISS_{i:04}"), "Absent.esp".to_string()));
                expected.push(FormIdValueLookupOutcome::Missing);
            }
            if i < 100 {
                let plugin = if i % 2 == 0 {
                    "Primary.esp"
                } else {
                    "PRIMARY.ESP"
                };
                request.push((format!("B1_{i:04}"), plugin.to_string()));
                expected.push(FormIdValueLookupOutcome::Found(format!(
                    "Primary Entry {i}"
                )));
            } else {
                request.push((format!("B2_{i:04}"), "secondary.esp".to_string()));
                expected.push(FormIdValueLookupOutcome::Found(format!(
                    "Secondary Entry {i}"
                )));
            }
        }
        // Append duplicate entries with differing plugin case at the end.
        request.push(("B1_0000".to_string(), "primary.esp".to_string()));
        expected.push(FormIdValueLookupOutcome::Found(
            "Primary Entry 0".to_string(),
        ));
        request.push(("B1_0000".to_string(), "PRIMARY.ESP".to_string()));
        expected.push(FormIdValueLookupOutcome::Found(
            "Primary Entry 0".to_string(),
        ));

        let outcomes = lookup
            .lookup_batch(request)
            .await
            .expect("multi-chunk batch lookup should succeed");

        assert_eq!(outcomes, expected);
        lookup.close().await.expect("close should succeed");
    }
}

// ============================================================================
// Concurrent Cloned Access, `clear_cache()`, and `close()`
// ============================================================================

mod concurrency_and_lifecycle {
    use super::*;

    #[tokio::test]
    async fn concurrent_cloned_handles_serve_single_and_batch_queries() {
        let entries: Vec<(String, String, String)> = (0..40)
            .map(|i| {
                (
                    format!("CONC{i:04}"),
                    "Concurrent.esp".to_string(),
                    format!("Concurrent Entry {i}"),
                )
            })
            .collect();
        let entries_refs: Vec<(&str, &str, &str)> = entries
            .iter()
            .map(|(f, p, e)| (f.as_str(), p.as_str(), e.as_str()))
            .collect();
        let (_file, db_path) = create_test_database("Fallout4", &entries_refs).await;

        let lookup = FormIdValueLookup::sqlite_databases(vec![db_path], "Fallout4".to_string())
            .await
            .expect("lookup should open");

        let mut handles = Vec::new();
        for task_id in 0..4 {
            let cloned = lookup.clone();
            handles.push(tokio::spawn(async move {
                // Concurrent single lookups
                for step in 0..10 {
                    let idx = (task_id * 10 + step) % 40;
                    let formid = format!("CONC{idx:04}");
                    let outcome = cloned
                        .lookup(&formid, "Concurrent.esp")
                        .await
                        .expect("concurrent single lookup should succeed");
                    assert_eq!(
                        outcome,
                        FormIdValueLookupOutcome::Found(format!("Concurrent Entry {idx}"))
                    );
                }

                // Concurrent batch lookup
                let pairs: Vec<(String, String)> = (0..10)
                    .map(|step| {
                        let idx = (task_id * 10 + step) % 40;
                        (format!("CONC{idx:04}"), "CONCURRENT.ESP".to_string())
                    })
                    .collect();
                let batch_outcomes = cloned
                    .lookup_batch(pairs)
                    .await
                    .expect("concurrent batch lookup should succeed");
                assert_eq!(batch_outcomes.len(), 10);
                for (step, outcome) in batch_outcomes.into_iter().enumerate() {
                    let idx = (task_id * 10 + step) % 40;
                    assert_eq!(
                        outcome,
                        FormIdValueLookupOutcome::Found(format!("Concurrent Entry {idx}"))
                    );
                }
            }));
        }

        for handle in handles {
            handle.await.expect("concurrent task should join cleanly");
        }

        lookup.close().await.expect("close should succeed");
    }

    #[tokio::test]
    async fn clear_cache_forces_fresh_sqlite_read_and_is_noop_on_non_sqlite() {
        let (_file, db_path) =
            create_test_database("Fallout4", &[("000901", "Cache.esp", "Original Entry")]).await;

        let lookup =
            FormIdValueLookup::sqlite_databases(vec![db_path.clone()], "Fallout4".to_string())
                .await
                .expect("lookup should open");

        // Warm cache
        assert_eq!(
            lookup
                .lookup("000901", "Cache.esp")
                .await
                .expect("initial lookup should succeed"),
            FormIdValueLookupOutcome::Found("Original Entry".to_string())
        );

        // Update SQLite row externally
        let rw_conn = format!("sqlite://{}?mode=rw", db_path.display());
        let rw_pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&rw_conn)
            .await
            .expect("external rw connection should open");
        sqlx::query(
            "UPDATE Fallout4 SET entry = 'Refreshed Entry' \
             WHERE formid = '000901' AND plugin = 'Cache.esp'",
        )
        .execute(&rw_pool)
        .await
        .expect("external update should succeed");
        rw_pool.close().await;

        // Cached value still returned before clear_cache()
        assert_eq!(
            lookup
                .lookup("000901", "Cache.esp")
                .await
                .expect("warm lookup should succeed"),
            FormIdValueLookupOutcome::Found("Original Entry".to_string())
        );

        // clear_cache() forces a fresh SQLite read
        lookup.clear_cache();
        assert_eq!(
            lookup
                .lookup("000901", "Cache.esp")
                .await
                .expect("cold lookup after clear_cache should succeed"),
            FormIdValueLookupOutcome::Found("Refreshed Entry".to_string())
        );

        lookup.close().await.expect("close should succeed");

        // No-op on Disabled and InMemory
        let disabled = FormIdValueLookup::disabled();
        disabled.clear_cache();
        assert_eq!(
            disabled.lookup("000901", "Cache.esp").await.unwrap(),
            FormIdValueLookupOutcome::Disabled
        );

        let in_memory = FormIdValueLookup::in_memory(vec![FormIdValueLookupEntry::new(
            "000901",
            "Cache.esp",
            FormIdValueLookupInMemoryReply::Value(Some("InMemory Entry".to_string())),
        )]);
        in_memory.clear_cache();
        assert_eq!(
            in_memory.lookup("000901", "Cache.esp").await.unwrap(),
            FormIdValueLookupOutcome::Found("InMemory Entry".to_string())
        );
    }

    #[tokio::test]
    async fn close_is_idempotent_stops_queries_across_clones_and_is_noop_on_non_sqlite() {
        let (_file, db_path) =
            create_test_database("Fallout4", &[("000902", "Close.esp", "Close Entry")]).await;

        let lookup = FormIdValueLookup::sqlite(db_path, "Fallout4".to_string())
            .await
            .expect("lookup should open");
        let cloned = lookup.clone();

        assert_eq!(
            lookup
                .lookup("000902", "Close.esp")
                .await
                .expect("lookup before close should succeed"),
            FormIdValueLookupOutcome::Found("Close Entry".to_string())
        );

        lookup.close().await.expect("first close should succeed");
        lookup.close().await.expect("second close should succeed");

        let single_err = cloned
            .lookup("000902", "Close.esp")
            .await
            .expect_err("single lookup after close must fail strictly");
        assert_eq!(single_err.code(), "operational_failure");

        let batch_err = cloned
            .lookup_batch(vec![("000902".to_string(), "Close.esp".to_string())])
            .await
            .expect_err("batch lookup after close must fail strictly");
        assert_eq!(batch_err.code(), "operational_failure");

        // No-op on Disabled and InMemory
        let disabled = FormIdValueLookup::disabled();
        disabled
            .close()
            .await
            .expect("disabled close should succeed");
        assert_eq!(
            disabled.lookup("000902", "Close.esp").await.unwrap(),
            FormIdValueLookupOutcome::Disabled
        );

        let in_memory = FormIdValueLookup::in_memory(vec![FormIdValueLookupEntry::new(
            "000902",
            "Close.esp",
            FormIdValueLookupInMemoryReply::Value(Some("Stable".to_string())),
        )]);
        in_memory
            .close()
            .await
            .expect("in-memory close should succeed");
        assert_eq!(
            in_memory.lookup("000902", "Close.esp").await.unwrap(),
            FormIdValueLookupOutcome::Found("Stable".to_string())
        );
    }
}
