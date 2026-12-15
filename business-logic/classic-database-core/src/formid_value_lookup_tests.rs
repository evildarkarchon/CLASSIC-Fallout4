use crate::{
    DatabasePool, FormIdValueLookup, FormIdValueLookupEntry, FormIdValueLookupInMemoryReply,
    FormIdValueLookupOutcome,
};
use sqlx::sqlite::SqlitePoolOptions;
use std::sync::Arc;
use std::time::Duration;
use tempfile::NamedTempFile;

/// Creates a real SQLite fixture from trusted, static setup statements.
async fn create_sqlite_fixture_from_statements(
    statements: &[&str],
) -> (NamedTempFile, std::path::PathBuf) {
    let file = NamedTempFile::new().expect("temporary SQLite file should be created");
    let path = file.path().to_path_buf();
    let connection = format!("sqlite://{}?mode=rwc", path.display());
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&connection)
        .await
        .expect("SQLite fixture should open");
    for statement in statements {
        sqlx::query(sqlx::AssertSqlSafe((*statement).to_string()))
            .execute(&pool)
            .await
            .expect("SQLite fixture setup statement should succeed");
    }
    pool.close().await;
    (file, path)
}

/// Creates a real SQLite fixture with one canonical FormID value row.
async fn create_sqlite_fixture() -> (NamedTempFile, std::path::PathBuf) {
    create_sqlite_fixture_from_statements(&[
        "CREATE TABLE Fallout4 (formid TEXT NOT NULL, plugin TEXT NOT NULL, entry TEXT NOT NULL)",
        "INSERT INTO Fallout4 (formid, plugin, entry) \
         VALUES ('000804', 'SomeMod.esp', 'Railway Rifle')",
    ])
    .await
}

/// Creates a SQLite fixture whose table cannot satisfy a FormID value query.
async fn create_broken_sqlite_fixture() -> (NamedTempFile, std::path::PathBuf) {
    create_sqlite_fixture_from_statements(&[
        "CREATE TABLE Fallout4 (formid TEXT NOT NULL, plugin TEXT NOT NULL)",
    ])
    .await
}

/// Creates a SQLite fixture for a different supported game's FormID table.
async fn create_skyrim_sqlite_fixture() -> (NamedTempFile, std::path::PathBuf) {
    create_sqlite_fixture_from_statements(&[
        "CREATE TABLE Skyrim (formid TEXT NOT NULL, plugin TEXT NOT NULL, entry TEXT NOT NULL)",
    ])
    .await
}

#[test]
fn disabled_lookup_is_explicit_semantic_data() {
    let lookup = FormIdValueLookup::disabled();

    let outcome = classic_shared_core::get_runtime()
        .block_on(lookup.lookup("000800", "SomeMod.esp"))
        .expect("disabled lookup should complete successfully");

    assert_eq!(outcome, FormIdValueLookupOutcome::Disabled);
}

#[test]
fn in_memory_lookup_returns_an_owned_hit() {
    let lookup = FormIdValueLookup::in_memory(vec![FormIdValueLookupEntry::new(
        "000800",
        "SomeMod.esp",
        FormIdValueLookupInMemoryReply::Value(Some("Laser Musket".to_string())),
    )]);

    let outcome = classic_shared_core::get_runtime()
        .block_on(lookup.lookup("000800", "SOMEMOD.ESP"))
        .expect("in-memory hit should complete successfully");

    assert_eq!(
        outcome,
        FormIdValueLookupOutcome::Found("Laser Musket".to_string())
    );
}

#[test]
fn in_memory_lookup_returns_a_successful_miss_for_an_unknown_key() {
    let lookup = FormIdValueLookup::in_memory(Vec::new());

    let outcome = classic_shared_core::get_runtime()
        .block_on(lookup.lookup("000801", "SomeMod.esp"))
        .expect("in-memory miss should complete successfully");

    assert_eq!(outcome, FormIdValueLookupOutcome::Missing);
}

#[test]
fn in_memory_lookup_rejects_a_malformed_reply_distinctly() {
    let lookup = FormIdValueLookup::in_memory(vec![FormIdValueLookupEntry::new(
        "000802",
        "SomeMod.esp",
        FormIdValueLookupInMemoryReply::Value(Some(" \t ".to_string())),
    )]);

    let error = classic_shared_core::get_runtime()
        .block_on(lookup.lookup("000802", "SomeMod.esp"))
        .expect_err("blank adapter reply must be rejected as malformed");

    assert_eq!(error.code(), "malformed_result");
    assert!(error.to_string().contains("000802:SomeMod.esp"));
}

#[test]
fn in_memory_lookup_propagates_an_operational_failure_distinctly() {
    let lookup = FormIdValueLookup::in_memory(vec![FormIdValueLookupEntry::new(
        "000803",
        "SomeMod.esp",
        FormIdValueLookupInMemoryReply::OperationalFailure("fixture offline".to_string()),
    )]);

    let error = classic_shared_core::get_runtime()
        .block_on(lookup.lookup("000803", "SomeMod.esp"))
        .expect_err("scripted operational failure must remain an error");

    assert_eq!(error.code(), "operational_failure");
    assert!(error.message().contains("fixture offline"));
}

#[test]
fn shared_pool_adapter_returns_sqlite_hits() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = create_sqlite_fixture().await;
        let pool = Arc::new(DatabasePool::new(
            Some(1),
            Duration::from_secs(60),
            "Fallout4".to_string(),
        ));
        pool.initialize(vec![path])
            .await
            .expect("shared pool should initialize");
        let lookup = FormIdValueLookup::shared_pool(Arc::clone(&pool));

        let outcome = lookup
            .lookup("000804", "SomeMod.esp")
            .await
            .expect("shared-pool lookup should succeed");

        assert_eq!(
            outcome,
            FormIdValueLookupOutcome::Found("Railway Rifle".to_string())
        );
        pool.close().await.expect("shared pool should close");
    });
}

#[test]
fn shared_pool_batch_skips_databases_without_the_active_game_table() {
    classic_shared_core::get_runtime().block_on(async {
        let (_fallout_file, fallout_path) = create_sqlite_fixture().await;
        let (_skyrim_file, skyrim_path) = create_skyrim_sqlite_fixture().await;
        let pool = Arc::new(DatabasePool::new(
            Some(2),
            Duration::from_secs(60),
            "Fallout4".to_string(),
        ));
        pool.initialize(vec![skyrim_path, fallout_path])
            .await
            .expect("mixed-game shared pool should initialize");
        let lookup = FormIdValueLookup::shared_pool(Arc::clone(&pool));

        let outcomes = lookup
            .lookup_batch(vec![
                ("000804".to_string(), "SomeMod.esp".to_string()),
                ("000899".to_string(), "SomeMod.esp".to_string()),
            ])
            .await
            .expect("databases without Fallout4 should not fail a Fallout4 batch lookup");

        assert_eq!(
            outcomes,
            vec![
                FormIdValueLookupOutcome::Found("Railway Rifle".to_string()),
                FormIdValueLookupOutcome::Missing,
            ]
        );
        pool.close().await.expect("shared pool should close");
    });
}

/// Ensures an all-wrong-game shared pool fails a strict batch lookup.
#[test]
fn shared_pool_batch_errors_when_every_database_lacks_the_active_game_table() {
    classic_shared_core::get_runtime().block_on(async {
        let (_skyrim_file, skyrim_path) = create_skyrim_sqlite_fixture().await;
        let pool = Arc::new(DatabasePool::new(
            Some(1),
            Duration::from_secs(60),
            "Fallout4".to_string(),
        ));
        pool.initialize(vec![skyrim_path])
            .await
            .expect("wrong-game shared pool should initialize before schema validation");
        let lookup = FormIdValueLookup::shared_pool(Arc::clone(&pool));

        let error = lookup
            .lookup_batch(vec![("000804".to_string(), "SomeMod.esp".to_string())])
            .await
            .expect_err("an all-mismatched shared pool must not report successful misses");

        assert_eq!(error.code(), "operational_failure");
        assert!(
            error
                .message()
                .contains("no initialized database exposes active game table \"Fallout4\"")
        );
        pool.close().await.expect("shared pool should close");
    });
}

#[test]
fn shared_pool_adapter_never_converts_query_failure_to_a_miss() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = create_broken_sqlite_fixture().await;
        let pool = Arc::new(DatabasePool::new(
            Some(1),
            Duration::from_secs(60),
            "Fallout4".to_string(),
        ));
        pool.initialize(vec![path])
            .await
            .expect("shared pool should initialize before its malformed schema is queried");
        let lookup = FormIdValueLookup::shared_pool(Arc::clone(&pool));

        let error = lookup
            .lookup("000805", "SomeMod.esp")
            .await
            .expect_err("query failure must not be reported as a successful miss");

        assert_eq!(error.code(), "operational_failure");
        assert!(error.message().contains("no such column: entry"));
        pool.close().await.expect("shared pool should close");
    });
}

#[test]
fn owned_sqlite_adapter_returns_hits_without_a_private_runtime() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = create_sqlite_fixture().await;
        let lookup = FormIdValueLookup::sqlite(path, "Fallout4".to_string())
            .await
            .expect("owned SQLite adapter should initialize");

        let outcome = lookup
            .lookup("000804", "SomeMod.esp")
            .await
            .expect("owned SQLite lookup should succeed");

        assert_eq!(
            outcome,
            FormIdValueLookupOutcome::Found("Railway Rifle".to_string())
        );
    });
}

/// Ensures an owned wrong-game database fails a strict single lookup.
#[test]
fn owned_sqlite_adapter_errors_when_the_active_game_table_is_absent() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = create_skyrim_sqlite_fixture().await;
        let lookup = FormIdValueLookup::sqlite(path, "Fallout4".to_string())
            .await
            .expect("owned SQLite adapter should initialize before schema validation");

        let error = lookup
            .lookup("000804", "SomeMod.esp")
            .await
            .expect_err("a wrong-table owned adapter must not report a successful miss");

        assert_eq!(error.code(), "operational_failure");
        assert!(
            error
                .message()
                .contains("no initialized database exposes active game table \"Fallout4\"")
        );
    });
}

#[test]
fn owned_sqlite_batch_preserves_hit_and_miss_positions() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = create_sqlite_fixture().await;
        let lookup = FormIdValueLookup::sqlite(path, "Fallout4".to_string())
            .await
            .expect("owned SQLite adapter should initialize");

        let outcomes = lookup
            .lookup_batch(vec![
                ("000804".to_string(), "SomeMod.esp".to_string()),
                ("000899".to_string(), "SomeMod.esp".to_string()),
            ])
            .await
            .expect("owned SQLite batch should succeed");

        assert_eq!(
            outcomes,
            vec![
                FormIdValueLookupOutcome::Found("Railway Rifle".to_string()),
                FormIdValueLookupOutcome::Missing,
            ]
        );
    });
}

#[test]
fn strict_database_batch_never_returns_partial_misses_after_query_failure() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = create_broken_sqlite_fixture().await;
        let lookup = FormIdValueLookup::sqlite(path, "Fallout4".to_string())
            .await
            .expect("owned SQLite adapter should open before querying its malformed schema");

        let error = lookup
            .lookup_batch(vec![
                ("000805".to_string(), "SomeMod.esp".to_string()),
                ("000806".to_string(), "OtherMod.esp".to_string()),
            ])
            .await
            .expect_err("strict batch query failure must not become partial misses");

        assert_eq!(error.code(), "operational_failure");
        assert!(error.message().contains("no such column: entry"));
    });
}

#[test]
fn sqlite_adapter_rejects_a_missing_database_as_an_operational_failure() {
    let error = classic_shared_core::get_runtime()
        .block_on(FormIdValueLookup::sqlite(
            std::path::PathBuf::from("missing-formid-values.db"),
            "Fallout4".to_string(),
        ))
        .expect_err("missing SQLite database must not create an empty lookup adapter");

    assert_eq!(error.code(), "operational_failure");
    assert!(error.message().contains("database file not found"));
    assert_eq!(error.formid(), None);
}

#[test]
fn sqlite_adapter_rejects_invalid_game_table_identifiers_upfront() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = create_sqlite_fixture().await;

        for invalid_table in [
            "",
            "Fallout 4",
            "1Fallout4",
            "Fallout4; DROP TABLE Fallout4--",
            "Fallout-4",
        ] {
            let error = FormIdValueLookup::sqlite(path.clone(), invalid_table.to_string())
                .await
                .expect_err("invalid SQLite table identifier must fail upfront");

            assert_eq!(error.code(), "operational_failure");
            assert_eq!(error.formid(), None);
            assert_eq!(error.plugin(), None);
            assert!(
                error.message().contains("Invalid game table identifier"),
                "expected invalid table identifier diagnostic for {invalid_table:?}, got: {}",
                error.message()
            );
        }
    });
}

/// Creates a second Fallout4 SQLite fixture with a distinct FormID row.
async fn create_second_sqlite_fixture() -> (NamedTempFile, std::path::PathBuf) {
    create_sqlite_fixture_from_statements(&[
        "CREATE TABLE Fallout4 (formid TEXT NOT NULL, plugin TEXT NOT NULL, entry TEXT NOT NULL)",
        "INSERT INTO Fallout4 (formid, plugin, entry) \
         VALUES ('000805', 'LocalMod.esp', 'Gauss Rifle')",
    ])
    .await
}

/// Creates a corrupt non-SQLite file on disk.
fn create_corrupt_sqlite_fixture() -> (NamedTempFile, std::path::PathBuf) {
    use std::io::Write;

    let mut file = NamedTempFile::new().expect("temporary corrupt file should be created");
    file.write_all(b"not a valid sqlite database header")
        .expect("corrupt bytes should be written");
    file.flush().expect("corrupt file should flush");
    let path = file.path().to_path_buf();
    (file, path)
}

#[test]
fn sqlite_databases_rejects_invalid_game_table_identifiers_upfront() {
    classic_shared_core::get_runtime().block_on(async {
        for invalid_table in ["", "Fallout 4", "1Fallout4", "x; DROP TABLE y--"] {
            let error = FormIdValueLookup::sqlite_databases(Vec::new(), invalid_table.to_string())
                .await
                .expect_err("invalid game_table must fail upfront even when paths are empty");

            assert_eq!(error.code(), "operational_failure");
            assert_eq!(error.formid(), None);
            assert_eq!(error.plugin(), None);
            assert!(
                error.message().contains("Invalid game table identifier"),
                "expected invalid table identifier diagnostic for {invalid_table:?}, got: {}",
                error.message()
            );
        }
    });
}

#[test]
fn sqlite_databases_returns_disabled_when_zero_candidate_files_exist() {
    classic_shared_core::get_runtime().block_on(async {
        let temp_dir = tempfile::tempdir().expect("temp dir should be created");
        let missing_a = temp_dir.path().join("missing-main.db");
        let missing_b = temp_dir.path().join("missing-local.db");

        let from_missing =
            FormIdValueLookup::sqlite_databases(vec![missing_a, missing_b], "Fallout4".to_string())
                .await
                .expect("all-missing candidates should return a disabled lookup");
        assert_eq!(
            from_missing
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("disabled lookup should succeed"),
            FormIdValueLookupOutcome::Disabled
        );
        assert_eq!(
            from_missing
                .lookup_batch(vec![("000804".to_string(), "SomeMod.esp".to_string())])
                .await
                .expect("disabled batch lookup should succeed"),
            vec![FormIdValueLookupOutcome::Disabled]
        );

        let from_empty = FormIdValueLookup::sqlite_databases(Vec::new(), "Fallout4".to_string())
            .await
            .expect("empty candidates should return a disabled lookup");
        assert_eq!(
            from_empty
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("disabled lookup should succeed"),
            FormIdValueLookupOutcome::Disabled
        );
    });
}

#[test]
fn sqlite_databases_skips_missing_candidates_and_resolves_across_existing_databases() {
    classic_shared_core::get_runtime().block_on(async {
        let temp_dir = tempfile::tempdir().expect("temp dir should be created");
        let missing_path = temp_dir.path().join("does-not-exist.db");
        let (_file1, path1) = create_sqlite_fixture().await;
        let (_file2, path2) = create_second_sqlite_fixture().await;

        let lookup = FormIdValueLookup::sqlite_databases(
            vec![missing_path, path1, path2],
            "Fallout4".to_string(),
        )
        .await
        .expect("mixed missing and existing candidates should open existing databases");

        assert_eq!(
            lookup
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("first database hit should succeed"),
            FormIdValueLookupOutcome::Found("Railway Rifle".to_string())
        );
        assert_eq!(
            lookup
                .lookup("000805", "LocalMod.esp")
                .await
                .expect("second database hit should succeed"),
            FormIdValueLookupOutcome::Found("Gauss Rifle".to_string())
        );

        let batch = lookup
            .lookup_batch(vec![
                ("000804".to_string(), "SomeMod.esp".to_string()),
                ("000805".to_string(), "LOCALMOD.ESP".to_string()),
                ("000999".to_string(), "SomeMod.esp".to_string()),
            ])
            .await
            .expect("multi-database batch lookup should succeed");
        assert_eq!(
            batch,
            vec![
                FormIdValueLookupOutcome::Found("Railway Rifle".to_string()),
                FormIdValueLookupOutcome::Found("Gauss Rifle".to_string()),
                FormIdValueLookupOutcome::Missing,
            ]
        );
    });
}

#[test]
fn sqlite_databases_fails_strictly_when_an_existing_candidate_fails_to_open() {
    classic_shared_core::get_runtime().block_on(async {
        let (_valid_file, valid_path) = create_sqlite_fixture().await;
        let (_corrupt_file, corrupt_path) = create_corrupt_sqlite_fixture();

        let error = FormIdValueLookup::sqlite_databases(
            vec![valid_path, corrupt_path],
            "Fallout4".to_string(),
        )
        .await
        .expect_err("corrupt existing SQLite candidate must fail strictly");

        assert_eq!(error.code(), "operational_failure");
        assert_eq!(error.formid(), None);
        assert_eq!(error.plugin(), None);
    });
}

#[test]
fn sqlite_databases_ignores_other_game_pools_when_an_active_table_pool_exists() {
    classic_shared_core::get_runtime().block_on(async {
        let (_fallout_file, fallout_path) = create_sqlite_fixture().await;
        let (_skyrim_file, skyrim_path) = create_skyrim_sqlite_fixture().await;

        let lookup = FormIdValueLookup::sqlite_databases(
            vec![skyrim_path, fallout_path],
            "Fallout4".to_string(),
        )
        .await
        .expect("mixed-game databases should open");

        assert_eq!(
            lookup
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("single lookup should ignore other-game pool"),
            FormIdValueLookupOutcome::Found("Railway Rifle".to_string())
        );
        assert_eq!(
            lookup
                .lookup_batch(vec![
                    ("000804".to_string(), "SomeMod.esp".to_string()),
                    ("000999".to_string(), "SomeMod.esp".to_string()),
                ])
                .await
                .expect("batch lookup should ignore other-game pool"),
            vec![
                FormIdValueLookupOutcome::Found("Railway Rifle".to_string()),
                FormIdValueLookupOutcome::Missing,
            ]
        );
    });
}

#[test]
fn sqlite_databases_errors_when_zero_opened_pools_expose_the_active_game_table() {
    classic_shared_core::get_runtime().block_on(async {
        let (_skyrim_a, skyrim_path_a) = create_skyrim_sqlite_fixture().await;
        let (_skyrim_b, skyrim_path_b) = create_skyrim_sqlite_fixture().await;

        let lookup = FormIdValueLookup::sqlite_databases(
            vec![skyrim_path_a, skyrim_path_b],
            "Fallout4".to_string(),
        )
        .await
        .expect("wrong-game databases should open before strict query-time table enforcement");

        let single_error = lookup
            .lookup("000804", "SomeMod.esp")
            .await
            .expect_err("single lookup must fail when zero opened pools expose active game table");
        assert_eq!(single_error.code(), "operational_failure");
        assert!(
            single_error
                .message()
                .contains("no initialized database exposes active game table \"Fallout4\"")
        );

        let batch_error = lookup
            .lookup_batch(vec![("000804".to_string(), "SomeMod.esp".to_string())])
            .await
            .expect_err("batch lookup must fail when zero opened pools expose active game table");
        assert_eq!(batch_error.code(), "operational_failure");
        assert!(
            batch_error
                .message()
                .contains("no initialized database exposes active game table \"Fallout4\"")
        );
    });
}

#[test]
fn sqlite_databases_caches_table_presence_at_initialization_instead_of_reprobing() {
    classic_shared_core::get_runtime().block_on(async {
        let (_skyrim_file, db_path) = create_skyrim_sqlite_fixture().await;

        // Open while only `Skyrim` exists; cached presence for `Fallout4` must be `false`.
        let lookup =
            FormIdValueLookup::sqlite_databases(vec![db_path.clone()], "Fallout4".to_string())
                .await
                .expect("read-only database should open");

        // Mutate the SQLite file via an external read-write connection after open.
        // Because read-only table presence is probed once at open and cached,
        // subsequent queries must NOT re-probe `sqlite_schema` and discover the new table.
        let rw_conn = format!("sqlite://{}?mode=rw", db_path.display());
        let rw_pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&rw_conn)
            .await
            .expect("external read-write connection should open");
        sqlx::query(
            "CREATE TABLE Fallout4 (formid TEXT NOT NULL, plugin TEXT NOT NULL, entry TEXT NOT NULL)",
        )
        .execute(&rw_pool)
        .await
        .expect("external table creation should succeed");
        sqlx::query(
            "INSERT INTO Fallout4 (formid, plugin, entry) VALUES ('000804', 'SomeMod.esp', 'Railway Rifle')",
        )
        .execute(&rw_pool)
        .await
        .expect("external row insert should succeed");
        rw_pool.close().await;

        let error = lookup
            .lookup("000804", "SomeMod.esp")
            .await
            .expect_err("cached absent table presence must not re-probe sqlite_schema per query");
        assert_eq!(error.code(), "operational_failure");
        assert!(
            error
                .message()
                .contains("no initialized database exposes active game table \"Fallout4\"")
        );

        let batch_error = lookup
            .lookup_batch(vec![("000804".to_string(), "SomeMod.esp".to_string())])
            .await
            .expect_err(
                "cached absent table presence must not re-probe sqlite_schema on batch queries",
            );
        assert_eq!(batch_error.code(), "operational_failure");
        assert!(
            batch_error
                .message()
                .contains("no initialized database exposes active game table \"Fallout4\"")
        );

        lookup.close().await.expect("lookup should close cleanly");
    });
}

#[test]
fn close_and_clear_cache_are_no_ops_for_disabled_and_in_memory_lookups() {
    classic_shared_core::get_runtime().block_on(async {
        let disabled = FormIdValueLookup::disabled();
        disabled.clear_cache();
        disabled
            .close()
            .await
            .expect("close should be a no-op for disabled lookup");
        assert_eq!(
            disabled
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("disabled lookup should still return Disabled after close"),
            FormIdValueLookupOutcome::Disabled
        );

        let in_memory = FormIdValueLookup::in_memory(vec![FormIdValueLookupEntry::new(
            "000804",
            "SomeMod.esp",
            FormIdValueLookupInMemoryReply::Value(Some("Laser Musket".to_string())),
        )]);
        in_memory.clear_cache();
        in_memory
            .close()
            .await
            .expect("close should be a no-op for in-memory lookup");
        assert_eq!(
            in_memory
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("in-memory lookup should preserve replies after clear_cache and close"),
            FormIdValueLookupOutcome::Found("Laser Musket".to_string())
        );
    });
}

#[test]
fn close_closes_underlying_sqlite_pools_and_is_idempotent() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = create_sqlite_fixture().await;
        let lookup = FormIdValueLookup::sqlite_databases(vec![path], "Fallout4".to_string())
            .await
            .expect("multi-database lookup should open");
        let cloned = lookup.clone();

        assert_eq!(
            lookup
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("lookup before close should succeed"),
            FormIdValueLookupOutcome::Found("Railway Rifle".to_string())
        );

        lookup.close().await.expect("first close should succeed");
        lookup
            .close()
            .await
            .expect("repeated close should be idempotent");

        let error = cloned
            .lookup("000804", "SomeMod.esp")
            .await
            .expect_err("lookup after close must fail strictly rather than returning a miss");
        assert_eq!(error.code(), "operational_failure");
    });
}

#[test]
fn clear_cache_evicts_cached_sqlite_entries_for_subsequent_lookups() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, db_path) = create_sqlite_fixture().await;
        let lookup =
            FormIdValueLookup::sqlite_databases(vec![db_path.clone()], "Fallout4".to_string())
                .await
                .expect("multi-database lookup should open");

        // Warm the cache with the original row value.
        assert_eq!(
            lookup
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("initial lookup should succeed"),
            FormIdValueLookupOutcome::Found("Railway Rifle".to_string())
        );

        // Update the underlying row via an external connection.
        let rw_conn = format!("sqlite://{}?mode=rw", db_path.display());
        let rw_pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&rw_conn)
            .await
            .expect("external read-write connection should open");
        sqlx::query(
            "UPDATE Fallout4 SET entry = 'Updated Railway Rifle' \
             WHERE formid = '000804' AND plugin = 'SomeMod.esp'",
        )
        .execute(&rw_pool)
        .await
        .expect("external update should succeed");
        rw_pool.close().await;

        // Before clear_cache(), the cached value is served without hitting SQLite.
        assert_eq!(
            lookup
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("warm cached lookup should succeed"),
            FormIdValueLookupOutcome::Found("Railway Rifle".to_string())
        );

        // After clear_cache(), the lookup re-queries SQLite and observes the fresh row.
        lookup.clear_cache();
        assert_eq!(
            lookup
                .lookup("000804", "SomeMod.esp")
                .await
                .expect("cold lookup after clear_cache should succeed"),
            FormIdValueLookupOutcome::Found("Updated Railway Rifle".to_string())
        );

        lookup.close().await.expect("lookup should close cleanly");
    });
}

#[test]
fn sqlite_and_sqlite_databases_fail_strictly_on_unopenable_existing_paths() {
    classic_shared_core::get_runtime().block_on(async {
        let (_corrupt_file, corrupt_path) = create_corrupt_sqlite_fixture();
        let single_error = FormIdValueLookup::sqlite(corrupt_path, "Fallout4".to_string())
            .await
            .expect_err("single-file sqlite must fail on corrupt database");
        assert_eq!(single_error.code(), "operational_failure");
        assert_eq!(single_error.formid(), None);

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let dir_error = FormIdValueLookup::sqlite_databases(
            vec![dir.path().to_path_buf()],
            "Fallout4".to_string(),
        )
        .await
        .expect_err("existing directory path must fail strictly in sqlite_databases");
        assert_eq!(dir_error.code(), "operational_failure");
        assert_eq!(dir_error.formid(), None);
    });
}

#[test]
fn sqlite_databases_matches_table_presence_case_insensitively() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = create_sqlite_fixture_from_statements(&[
            "CREATE TABLE fallout4 (formid TEXT NOT NULL, plugin TEXT NOT NULL, entry TEXT NOT NULL)",
            "INSERT INTO fallout4 (formid, plugin, entry) \
             VALUES ('000810', 'CaseMod.esp', 'Plasma Rifle')",
        ])
        .await;

        let lookup = FormIdValueLookup::sqlite_databases(vec![path], "Fallout4".to_string())
            .await
            .expect("case-different table should open");

        assert_eq!(
            lookup
                .lookup("000810", "CaseMod.esp")
                .await
                .expect("lookup against lowercase table should succeed"),
            FormIdValueLookupOutcome::Found("Plasma Rifle".to_string())
        );
        lookup.close().await.expect("lookup should close cleanly");
    });
}

#[test]
fn lookup_handle_is_cloneable_send_and_sync_for_concurrent_reuse() {
    fn assert_clone_send_sync<T: Clone + Send + Sync>() {}

    assert_clone_send_sync::<FormIdValueLookup>();
}
