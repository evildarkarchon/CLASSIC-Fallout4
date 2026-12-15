# FormID Value Lookup owns the SQLite pool and retires the public DatabasePool API

`classic-database-core` exposes only the strict `FormIdValueLookup` facade (plus its outcome, error, and in-memory reply types). `DatabasePool`, `DatabaseError`, `PoolStatistics`, `CacheKey`, `CacheEntry`, the cache tuning constants, `FormIdValueLookup::shared_pool`, and the legacy fail-soft query path are private or removed. `classic-scanlog-core` is the sole active workspace consumer, and previously had to reach past `FormIdValueLookup` to construct `DatabasePool`, apply a scan-side `ShortScanCacheProfile`, and wrap the pool back into `FormIdValueLookup::shared_pool`.

Multi-database **Crash Log Scan Runs** open through `FormIdValueLookup::sqlite_databases(database_paths, game_table)`, which owns the scan-workload cache and adaptive connection-budget defaults internally, validates the table identifier upfront, skips missing candidate files with a warning, and returns `Ok(FormIdValueLookup::disabled())` when zero candidate files exist on disk while still failing with `operational_failure` if any existing file fails to open. Single-file `FormIdValueLookup::sqlite(database_path, game_table)` stays strictly fail-on-missing for direct callers and tests. Read-only table presence is cached once when each pool opens instead of re-probing `sqlite_schema` on every cache-missing query; `FormIdValueLookup::close()` provides explicit async teardown at run end, and `FormIdValueLookup::clear_cache()` supports cold-vs-warm benchmarking under default Cargo features without exposing pool internals.

## Considered options

- **Keep `DatabasePool` and legacy fail-soft queries public alongside `FormIdValueLookup`.** Rejected: zero callers outside `classic-scanlog-core` use `DatabasePool`, two public tiers force scan execution to own cache and pool plumbing, and fail-soft queries collapse SQL failures into misses in contradiction to the strict **FormID Value Lookup** contract (ADR-0005).
- **Make `sqlite_databases` return an error when zero candidate files exist on disk.** Rejected: **Crash Log Scan Intake** always assembles built-in candidate paths alongside configured paths, and installations without FormID databases must complete scans without failing `FormIdDatabaseAccess` startup or paying a per-log `operational_failure` retry loop.
- **Gate `DatabasePool` behind a `bench-internals` Cargo feature instead of adding `FormIdValueLookup::clear_cache()`.** Rejected: `required-features` on benchmarks causes plain `cargo test --workspace --all-targets` to skip compiling them and complicates `scripts/bench/run_benchmarks.ps1`, whereas `clear_cache()` leaks no pool types or tuning knobs.

## Consequences

- `classic-scanlog-core` deletes `ShortScanCacheProfile` and all direct `DatabasePool` setup; `cpp-bindings/classic-cpp-bridge` drops its unused `classic-database-core` dependency.
- `classic-database-core/tests/integration_tests.rs`, `business-logic/classic-database-core/benches/database_benchmarks.rs`, and `business-logic/classic-scanlog-core/benches/scanlog_benchmarks.rs` target `FormIdValueLookup` directly.
- Direct **FormID Finding** analyzer callers still receive strict `AnalyzerError` when opened databases lack the active game table or fail queries, and the private collector's disabled-lookup retry exception (ADR-0005) stays unchanged.
