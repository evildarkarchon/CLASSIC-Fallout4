# `classic-database-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-database-core/`](../../business-logic/classic-database-core).

Crate metadata:

- Crate: `classic-database-core`
- Description: `Pure Rust database operations for CLASSIC`

This crate is the Rust-side FormID Value Lookup layer for CLASSIC. It exposes a single strict, owned [`FormIdValueLookup`](#formidvaluelookup) facade over a crate-private, immutable, run-scoped async SQLite engine (`SqliteEngine`) with bounded FIFO hit/negative-miss caching and deterministic caller-order multi-database query flow for consumers that need entry text for `(formid, plugin)` pairs (see [ADR-0015](../adr/0015-formid-value-lookup-owns-database-pool.md) and [ADR-0032](../adr/0032-deepen-formid-value-lookup-sqlite-engine.md)).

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

All SQLite pooling, bounded FIFO caching, SQL template caching, and internal error variants live in the crate-private `sqlite_engine` module (`SqliteEngine`) and are not part of the public API (ADR-0015, ADR-0032).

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
- `clear_cache(&self)` clears all cached hits and negative misses while keeping underlying SQLite pools open (no-op on `disabled` and `in_memory` handles)
- `close(&self) -> Result<(), FormIdValueLookupError>` marks the handle closed, clears cached entries, and idempotently closes underlying SQLite connection pools; subsequent queries on any clone fail immediately with a closed-handle `operational_failure` (no-op on `disabled` and `in_memory` handles)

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

The crate-private `sqlite_engine` module (`SqliteEngine`) implements run-scoped SQLite access behind `FormIdValueLookup` (ADR-0032):

1. `FormIdValueLookup::sqlite` or `FormIdValueLookup::sqlite_databases` validates `game_table` upfront before touching the filesystem or opening pools.
2. For `sqlite`, a missing file returns `operational_failure` immediately; the single pool opens with a 1-connection budget.
3. For `sqlite_databases`, missing candidate paths are skipped with a warning; if none remain, `FormIdValueLookup::disabled()` is returned. Otherwise, remaining paths are deduplicated while **preserving caller first-seen order** (matching `classic-scanlog-core` intake's `Main -> FOLON -> custom` order) and assigned an adaptive global connection budget `(std::thread::available_parallelism() * 4).clamp(8, 64)`.
4. Each database file opens read-only via `SqliteConnectOptions::new().filename(path)` (avoiding URI-escaping bugs on paths containing `?` or `#`) with `synchronous=NORMAL`, `temp_store=MEMORY`, `cache_size=10000`, and `mmap_size=30000000`, and `sqlite_schema` is probed **once at open time** to check whether `game_table` exists.
5. Any opened pool lacking `game_table` is closed immediately during open so zero idle connections or OS file handles remain to wrong-game databases. Surviving pools are stored in an immutable `Arc<[(PathBuf, SqlitePool)]>` in caller first-seen order. When zero opened databases expose `game_table`, open still returns `Ok(FormIdValueLookup)` backed by an empty slice (`Arc<[]>`) so queries fail strictly with `operational_failure` without re-probing `sqlite_schema` (preserving ADR-0015 and ADR-0005 per-log disabled-lookup retry).
6. Closed state is tracked by an explicit `AtomicBool`: `close().await` marks the handle closed, clears the cache, and idempotently closes every active pool so subsequent single or non-empty batch queries on any clone fail immediately with a clear closed-handle `operational_failure`.

### Connection-budget model

Inside `SqliteEngine`, the connection budget is global across all opened database files in one handle:

- if there are `N` unique existing database files, the configured global budget (`1` for `sqlite()`, `(available_parallelism * 4).clamp(8, 64)` for `sqlite_databases()`) is split deterministically across the caller-ordered deduplicated path list
- the effective budget is clamped upward to at least `N`, so every pool receives at least one connection

### Run-scoped bounded FIFO cache with negative caching

Each `SqliteEngine` owns a single `30_000`-entry `std::sync::RwLock`-guarded `O(1)` FIFO cache (`HashMap<LookupKey, Option<String>>` + `VecDeque<LookupKey>`) with no TTL expiration, timestamps, or background cleanup:

- keys are `(formid, normalized_plugin)` (`LookupKey`); `game_table` is immutable per handle and omitted from the key
- values are `Option<String>`: `Some(entry)` caches `Found` hits and `None` caches `Missing` negative misses for the handle's lifetime (both evicted by `clear_cache()` and `close()`)
- blank/whitespace values (`malformed_result`) and SQL/operational errors (`operational_failure`) are validated before cache insertion and are never cached

### Single lookup flow

On a SQLite-backed handle, `lookup(formid, plugin)` does the following:

1. check the `AtomicBool` closed guard first; if closed, return a closed-handle `operational_failure` immediately without reading the cache
2. check the `RwLock` FIFO cache under a short read lock using `LookupKey::new(formid, plugin)` (returning `Found` or cached `Missing` on hit)
3. ensure the immutable active-pool slice is non-empty (failing strictly with `operational_failure` naming `game_table` if empty)
4. query active pools in caller first-seen order using prebuilt exact-case SQL first, then prebuilt `COLLATE nocase` SQL
5. if a row is found, reject blank/whitespace text as `malformed_result` without touching the cache; otherwise insert `Some(entry)` under a short write lock and return `Ok(FormIdValueLookupOutcome::Found(entry))`
6. if no active database returns a row, insert `None` (negative miss) under a short write lock and return `Ok(FormIdValueLookupOutcome::Missing)`

### Batch lookup flow

On a SQLite-backed handle, `lookup_batch(pairs)` preserves positional order while avoiding redundant queries and allocations:

1. short-circuit empty inputs to `Ok(Vec::new())`
2. check the `AtomicBool` closed guard; if closed, return a closed-handle `operational_failure`
3. acquire **one read lock** to pre-check the cache for every input pair and deduplicate remaining uncached `(formid, normalized_plugin)` pairs before chunking
4. if any uncached unique pairs remain, ensure the active-pool slice is non-empty
5. chunk deduplicated uncached pairs into slices of at most `128` and round each chunk up to one of the five reachable stable-shape buckets (`8`, `16`, `32`, `64`, `128`) by padding with the chunk's final pair
6. reuse lazily initialized `UNION ALL` SQL templates from a fixed `[OnceLock<String>; 10]` (5 exact-case buckets + 5 `COLLATE nocase` buckets)
7. query all active pools in parallel with `futures::future::join_all` (exact-case pass first, then `COLLATE nocase` only for still-unresolved unique keys), merging in caller first-seen slice order with first-match-wins and validating blank values immediately as `malformed_result` with exact caller `(formid, plugin)` attribution
8. project resolved outcomes directly into the positional `Vec<FormIdValueLookupOutcome>` and commit all newly resolved hits and negative misses under **one write lock** (skipped if closed or if any chunk errored)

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

- `FormIdValueLookup` is `Clone + Send + Sync`; clones share the same immutable `SqliteEngine` (active-pool slice, closed guard, templates, and query cache) via `Arc`
- active pools are stored in an immutable `Arc<[(PathBuf, SqlitePool)]>`, closed state uses an `AtomicBool`, batch SQL templates use `[OnceLock<String>; 10]`, and the bounded FIFO cache uses `std::sync::RwLock` (never held across `.await`)
- batch queries execute across active database files in parallel with `futures::future::join_all` and merge results in deterministic caller first-seen order
- single-entry lookups iterate active pools in caller first-seen order
- cache eviction is strictly `O(1)` FIFO at the `30_000`-entry cap (caching both hits and negative misses) with explicit `clear_cache()` and `close()` invalidation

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

- The public API is strictly the five re-exports in `src/lib.rs` (ADR-0015). Keep `SqliteEngine` internals crate-private in `src/sqlite_engine.rs` (ADR-0032).
- `game_table` is immutable for the lifetime of a `FormIdValueLookup` handle and validated upfront in `sqlite()` and `sqlite_databases()`.
- Read-only table presence is probed once per opened pool in `sqlite_schema`; pools lacking `game_table` are closed immediately during open, and runtime schema mutations on an already-open read-only file are intentionally not re-probed.
- Cross-database duplicate resolution is deterministic: when duplicate `(formid, plugin)` rows exist across separate DB files, the earliest database in caller first-seen order (`Main -> FOLON -> custom` in scanlog intake) wins.
- `clear_cache()` evicts both cached hits and cached negative misses, and exists primarily for cold-vs-warm benchmarking and testing under default Cargo features without leaking internal engine types.
- Runtime `[dependencies]` are strictly `{ sqlx, futures, thiserror, log }` (`sqlx` carries `runtime-tokio`); `tokio` and `classic-shared-core` live in `[dev-dependencies]` only, and runtime construction belongs in higher layers, not here.

If you extend this crate, update this document when you change:

- re-exports in `src/lib.rs`
- `FormIdValueLookup` constructors, outcomes, or error codes
- internal scan-workload cache or connection-budget defaults
- expected SQLite table shape or cached table-presence rules
- integration assumptions used by [`classic-scanlog-core`](../../business-logic/classic-scanlog-core)
