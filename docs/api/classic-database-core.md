# `classic-database-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-database-core/`](../../business-logic/classic-database-core).

Crate metadata:

- Crate: `classic-database-core`
- Description: `Pure Rust database operations for CLASSIC`

This crate is the Rust-side FormID Value Lookup layer for CLASSIC. It exposes a single strict, owned [`FormIdValueLookup`](#formidvaluelookup) facade over crate-private async SQLite connection pools, bounded TTL caching, and multi-database query flow for consumers that need entry text for `(formid, plugin)` pairs (see [ADR-0015](../adr/0015-formid-value-lookup-owns-database-pool.md)).

It is a pure Rust business-logic crate. It does not own a UI surface, CXX bridge layer, or Tokio runtime.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this crate when you need to:

- open one or more SQLite FormID databases for read-heavy lookup workloads through `FormIdValueLookup`
- look up a single `(formid, plugin)` pair or batch many pairs with strict error semantics
- supply deterministic, callback-free in-memory lookup replies or an explicit disabled lookup handle in tests and analyzers
- clear cached lookup results or explicitly close underlying SQLite pools at run end

Do not use this crate for:

- creating or owning a Tokio runtime
- general-purpose SQL write workflows
- schema migration tooling
- CXX-bridge-specific wrapper APIs (the CXX bridge has no database module and no `classic-database-core` dependency)
- crash-log analysis itself

Those concerns live in downstream crates such as [`classic-scanlog-core`](../../business-logic/classic-scanlog-core).

---

## API Map

This crate does not expose modules directly. `src/lib.rs` publicly re-exports exactly five items from the internal `formid_value_lookup` module:

- `FormIdValueLookup` - opaque cloneable facade over disabled, deterministic in-memory, single-file SQLite, and multi-database SQLite backends
- `FormIdValueLookupOutcome` - successful `Disabled`, `Missing`, or `Found(String)` semantic outcome
- `FormIdValueLookupError` - typed `malformed_result` or `operational_failure` with optional `(formid, plugin)` context
- `FormIdValueLookupEntry` - one owned `(formid, plugin, reply)` entry for the in-memory adapter
- `FormIdValueLookupInMemoryReply` - `Value(Option<String>)` or `OperationalFailure(String)` deterministic reply

All SQLite pooling, cache entry/key types, cache tuning constants, internal error variants, and pool statistics live in the crate-private `pool_sqlx` module and are not part of the public API (ADR-0015).

---

## Public API Surface

### `FormIdValueLookup`

`FormIdValueLookup` is the sole public interface for callers that must not conflate absence with failure. Backend selection stays private behind one immutable, cloneable (`Clone + Send + Sync`) handle:

Constructors:

- `FormIdValueLookup::disabled()` (also `Default::default()`) records that lookup was intentionally not performed
- `FormIdValueLookup::in_memory(entries: Vec<FormIdValueLookupEntry>)` owns deterministic hit, miss, malformed-value, and operational-failure replies without accepting callbacks (plugin matching is case-insensitive)
- `FormIdValueLookup::sqlite(database_path: PathBuf, game_table: String) -> Result<Self, FormIdValueLookupError>` asynchronously opens one owned read-only SQLite database on the caller's current async runtime; validates `game_table` upfront and strictly fails with `operational_failure` if the file is missing or cannot be opened
- `FormIdValueLookup::sqlite_databases(database_paths: Vec<PathBuf>, game_table: String) -> Result<Self, FormIdValueLookupError>` asynchronously opens a multi-database scan lookup using internal scan-workload caching and adaptive connection-budget defaults; validates `game_table` upfront, logs and skips missing candidate files, returns `Ok(FormIdValueLookup::disabled())` when zero candidate files exist on disk, and fails strictly with `operational_failure` if any existing file cannot be opened

Lookup and lifecycle methods:

- `lookup(&self, formid: &str, plugin: &str) -> Result<FormIdValueLookupOutcome, FormIdValueLookupError>` resolves one `(formid, plugin)` pair
- `lookup_batch(&self, pairs: Vec<(String, String)>) -> Result<Vec<FormIdValueLookupOutcome>, FormIdValueLookupError>` preserves input order and returns one positional outcome per pair with all-or-error semantics
- `clear_cache(&self)` clears cached query results while keeping underlying SQLite pools open (no-op on `disabled` and `in_memory` handles)
- `close(&self) -> Result<(), FormIdValueLookupError>` asynchronously closes underlying SQLite connection pools and clears cached entries; idempotent on SQLite-backed handles and a no-op on `disabled` and `in_memory` handles

All facade inputs and outputs are owned, so callers receive opaque handles and typed data rather than callbacks. The CXX bridge does not expose this facade; it has no database module.

### `FormIdValueLookupOutcome`

Successful semantic outcomes returned by `lookup()` and `lookup_batch()`:

- `Disabled` - lookup was explicitly disabled (including `sqlite_databases` when zero candidate files exist on disk)
- `Missing` - the adapter completed successfully without finding a matching value
- `Found(String)` - the adapter returned a non-blank owned FormID description

### `FormIdValueLookupError`

Typed failure returned by constructors, queries, and `close()`:

- `code(&self) -> &'static str` - stable machine-readable token:
  - `"malformed_result"` - adapter returned a blank/whitespace-only value
  - `"operational_failure"` - initialization failure, invalid table identifier, absence of the active game table across all opened databases, SQL execution/decoding error, query after `close()`, or scripted in-memory operational failure
- `formid(&self) -> Option<&str>` - associated FormID suffix when a lookup had started (`None` for initialization and close errors)
- `plugin(&self) -> Option<&str>` - associated plugin name when a lookup had started (`None` for initialization and close errors)
- `message(&self) -> &str` - human-readable diagnostic (also used by `Display`)

### `FormIdValueLookupEntry` and `FormIdValueLookupInMemoryReply`

Deterministic owned inputs for `FormIdValueLookup::in_memory(...)`:

- `FormIdValueLookupEntry::new(formid, plugin, reply)` constructs one entry with case-normalized plugin matching
- `FormIdValueLookupInMemoryReply::Value(Some(text))` yields `Found(text)` (or `malformed_result` if `text.trim().is_empty()`)
- `FormIdValueLookupInMemoryReply::Value(None)` yields `Missing`
- `FormIdValueLookupInMemoryReply::OperationalFailure(detail)` yields `operational_failure`

---

## Internal Pool, Caching, And Query Flow

The crate-private `pool_sqlx` engine implements SQLite access behind `FormIdValueLookup`:

1. `FormIdValueLookup::sqlite` or `FormIdValueLookup::sqlite_databases` validates `game_table` upfront before touching the filesystem or opening pools.
2. For `sqlite`, a missing file returns `operational_failure` immediately; the single pool opens with a 1-connection budget and a 5-minute cache TTL.
3. For `sqlite_databases`, missing candidate paths are skipped with a warning; if none remain, `FormIdValueLookup::disabled()` is returned. Otherwise, remaining paths are sorted/deduplicated for deterministic connection-budget allocation using internal scan-workload defaults (adaptive global budget `(num_cpus * 4).clamp(8, 64)`, 30-minute cache TTL, 30,000-entry cache capacity, 4,096-op / 300-second proactive cleanup).
4. Each database file gets its own read-only `sqlx::SqlitePool` (`synchronous=NORMAL`, `temp_store=MEMORY`, `cache_size=10000`, `mmap_size=30000000`), and `sqlite_schema` is probed **once at open time** to cache whether the active game table exists in that database.
5. `lookup()` and `lookup_batch()` serve cache hits first, then query only opened pools whose cached table-presence metadata confirms the active game table exists.
6. Callers await `close().await` deterministically when the lookup handle is no longer needed.

### Connection-budget model

Inside the private pool engine, the connection budget is global across all opened database files in one handle:

- if there are `N` opened database files, the configured global budget is split deterministically across the sorted unique path set
- the effective budget is clamped upward to at least `N`, so every active pool receives at least one connection

### Single lookup flow

On a SQLite-backed handle, `lookup(formid, plugin)` does the following:

1. maybe run proactive expired-entry cache cleanup
2. check the in-memory cache using a case-normalized plugin key
3. on cache miss, select opened pools whose cached open-time probe confirmed `game_table` exists (failing strictly if none does)
4. query each eligible pool with exact plugin case first, then fall back to `COLLATE nocase`
5. cache the first found value, reject blank values as `malformed_result`, and return `Ok(FormIdValueLookupOutcome::Found(entry))`
6. if no eligible database returns a row, return `Ok(FormIdValueLookupOutcome::Missing)`

### Batch lookup flow

On a SQLite-backed handle, `lookup_batch(pairs)` adds batch optimization while preserving positional order:

1. short-circuit empty inputs to `Ok(Vec::new())`
2. pre-check the cache for every requested pair
3. chunk remaining uncached pairs using the internal batch size (`128`)
4. round each chunk up to a stable bucket shape (`8`, `16`, `32`, `64`, `128`, `256`, `512`, `1024`) by padding with duplicate pairs so SQLite prepared-statement/SQL templates stay stable
5. reuse cached `UNION ALL` SQL templates for `(game_table, bucket_len, case_insensitive)`
6. query all eligible pools in parallel with `futures::future::join_all` (exact-case pass first, then `COLLATE nocase` only for unresolved keys)
7. cache found values with bounded-capacity bulk eviction (purging expired entries first, then deterministic oldest-first eviction)
8. project results back into input order, returning `malformed_result` if any matched value is blank

### Table identifier validation

SQLite does not support parameter placeholders for identifiers (table or column names), so the immutable `game_table` name is interpolated into the generated SQL statements while all `(formid, plugin)` values remain bound via `.bind(...)`.

To prevent SQL injection, `FormIdValueLookup::sqlite()` and `FormIdValueLookup::sqlite_databases()` validate `game_table` upfront against `[A-Za-z_][A-Za-z0-9_]*` (non-empty ASCII letters/underscore/digits, not starting with a digit) before any pool is opened or SQL is constructed. Unsafe names — such as empty strings, spaces, punctuation, quotes, semicolons, or `x; DROP TABLE y--` — are rejected with `FormIdValueLookupError` (`code() == "operational_failure"`).

### Expected SQLite shape

The crate does not expose a schema builder, but queries expect a table named `<game_table>` (matched case-insensitively during open-time `sqlite_schema` probing) with at least:

- `formid TEXT`
- `plugin TEXT`
- `entry TEXT`

Test and benchmark fixtures use a composite primary key on `(formid, plugin)`, matching the exact-case fast path.

---

## Error Handling Model

`FormIdValueLookup` is strictly typed and never converts SQL or decode failures into misses:

- **Initialization failures**: invalid `game_table` identifiers, missing file in `sqlite()`, corrupt/unopenable existing files in `sqlite()` or `sqlite_databases()` return `Err(FormIdValueLookupError)` with `code() == "operational_failure"` and `formid() == None`, `plugin() == None`.
- **Missing candidates in multi-database scan setup**: `sqlite_databases()` skips nonexistent candidate paths with a warning and returns `Ok(FormIdValueLookup::disabled())` when zero candidate files exist on disk, avoiding false startup failures or per-log error loops on installations without FormID DBs.
- **Query failures**: absence of the active game table across all opened pools, SQL execution errors (e.g., missing column), row-decoding errors, or queries after `close()` return `Err(FormIdValueLookupError)` with `code() == "operational_failure"`.
- **Malformed results**: blank or whitespace-only `entry` text from SQLite or `in_memory` returns `Err(FormIdValueLookupError)` with `code() == "malformed_result"`.
- **All-or-error batches**: any operational failure or malformed value in `lookup_batch()` fails the entire batch call so callers never observe partial misses.

---

## Async, Runtime, And Concurrency Notes

This crate exposes async APIs but does not create its own Tokio runtime.

- async entry points: `FormIdValueLookup::sqlite()`, `FormIdValueLookup::sqlite_databases()`, `lookup()`, `lookup_batch()`, and `close()`
- production code uses `sqlx` async pools and queries directly without `spawn_blocking()`
- runtime ownership stays in higher layers, consistent with the shared-runtime rule in [`AGENTS.md`](../../AGENTS.md)

Concurrency and caching notes:

- `FormIdValueLookup` is `Clone + Send + Sync`; clones share the same underlying SQLite pools and query cache via `Arc`
- internal caches and pool maps use concurrent primitives (`DashMap`, atomics, `Arc`, `RwLock`)
- batch queries execute across eligible database files in parallel with `futures::future::join_all`
- single-entry lookups iterate pool-by-pool
- cache maintenance is hybrid: lazy expiration on read, proactive threshold + interval cleanup, and bounded-capacity bulk eviction

---

## Related Crates And Integration Points

- [`classic-scanlog-core`](../../business-logic/classic-scanlog-core) - sole active downstream consumer; opens `FormIdValueLookup::sqlite_databases()` per scan run when FormID value resolution is enabled, runs `FormIDFindingAnalyzer` against it, and awaits `close()` deterministically after per-log tasks join
- [`classic-shared-core`](../../foundation/classic-shared-core) - `[dev-dependencies]` only (ADR-0028): shared Tokio runtime used by unit tests and Criterion benchmarks; `classic-database-core` carries no normal `[dependencies]` edge on `classic-shared-core`

`classic-cpp-bridge` does not depend on `classic-database-core` and exposes no database module.

---

## Usage Example

```rust
use classic_database_core::{FormIdValueLookup, FormIdValueLookupOutcome};
use std::path::PathBuf;

# async fn example() -> Result<(), classic_database_core::FormIdValueLookupError> {
let lookup = FormIdValueLookup::sqlite_databases(
    vec![
        PathBuf::from("C:/CLASSIC/CLASSIC Data/databases/Fallout4 FormIDs Main.db"),
        PathBuf::from("C:/CLASSIC/CLASSIC Data/databases/Fallout4 FormIDs Local.db"),
    ],
    "Fallout4".to_string(),
)
.await?;

match lookup.lookup("00003C", "Fallout4.esm").await? {
    FormIdValueLookupOutcome::Found(entry) => println!("Found entry: {entry}"),
    FormIdValueLookupOutcome::Missing => println!("No entry found"),
    FormIdValueLookupOutcome::Disabled => println!("Lookup disabled (no databases on disk)"),
}

let outcomes = lookup
    .lookup_batch(vec![
        ("00003C".to_string(), "Fallout4.esm".to_string()),
        ("000800".to_string(), "SomeMod.esp".to_string()),
    ])
    .await?;

println!("Resolved {} positional outcomes", outcomes.len());

lookup.close().await?;
# Ok(())
# }
```

---

## Contributor Notes And Known Limits

- The public API is strictly the five re-exports in `src/lib.rs` (ADR-0015). Keep pool internals, tuning knobs, and statistics crate-private in `src/pool_sqlx.rs`.
- `game_table` is immutable for the lifetime of a `FormIdValueLookup` handle and validated upfront in `sqlite()` and `sqlite_databases()`.
- Read-only table presence is probed once per opened pool in `sqlite_schema` and cached for the handle's lifetime; runtime schema mutations on an already-open read-only file are intentionally not re-probed.
- Cross-database duplicate resolution is not a stable priority contract: when duplicate `(formid, plugin)` rows exist across separate DB files, the first match returned wins.
- `clear_cache()` exists primarily for cold-vs-warm benchmarking and testing under default Cargo features without leaking internal pool types.
- The crate depends on `tokio`, but runtime construction belongs in higher layers, not here.

If you extend this crate, update this document when you change:

- re-exports in `src/lib.rs`
- `FormIdValueLookup` constructors, outcomes, or error codes
- internal scan-workload cache or connection-budget defaults
- expected SQLite table shape or cached table-presence rules
- integration assumptions used by [`classic-scanlog-core`](../../business-logic/classic-scanlog-core)
