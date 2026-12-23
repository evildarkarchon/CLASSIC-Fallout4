# Cache Patterns in CLASSIC Rust Codebase

This document describes the different caching patterns used in the CLASSIC Rust codebase. Each pattern serves a specific use case, and this guide helps developers choose the appropriate pattern for new implementations.

## Overview

| Pattern | Crate | Key Type | Value Type | Invalidation | Use Case |
|---------|-------|----------|------------|--------------|----------|
| Typed FormID Lookup Cache | `classic-database-core` | `LookupKey` (`(formid, normalized_plugin)`) | `Option<String>` (hits + negative misses) | Bounded `30_000`-entry `O(1)` FIFO + explicit `clear_cache()` / `close()` | Run-scoped FormID DB lookups |

## Pattern Details

### 1. File Mod-Time Cache (YAML) *(Retired — ADR-0028)*

`classic-shared-core`'s former process-global path/mtime YAML-file cache (`yaml/file_cache.rs`, `GLOBAL_YAML_CACHE`, `YamlOperations::load_yaml_file`, `invalidate_yaml_cache_entry`, `yaml_cache_stats`, `reset_yaml_cache_stats`, `clear_global_yaml_cache`) retired under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md). `YamlOperations` is now strictly stateless and in-memory; `classic_config_core::read_game_local_facts` (its sole former production caller) reads **Game Local Facts** directly with `std::fs::read_to_string` + `YamlOperations::new().parse_yaml`, eliminating `quick_cache`, `tracing`, `serial_test`, and same-tick mtime staleness hazards.

---

### 2. Path Hash Cache *(Retired — ADR-0024)*

`classic-file-io-core`'s former freshness-blind process-global `HASH_CACHE` (`FileHasher::clear_cache()`) retired under [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md). `FileHasher::hash_file` now computes stateless 64 KB streaming SHA-256 directly from disk so out-of-band file modifications are always observed immediately.

---

### 3. Time Series Metrics *(Retired — ADR-0028)*

`classic-shared-core`'s former process-global rolling timing store (`performance_core`, `PerformanceMetrics`, `Timer`, `record_timing`, `get_summary`, `clear_metrics`) retired under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md) after its last external callers were removed. Benchmarking and profiling use Criterion (`scripts/bench/run_benchmarks.ps1`) and `dhat`/`flamegraph` (`docs/development/profiling_workflow.md`).

---

### 4. Typed FormID Lookup Cache *(Deepened — ADR-0032)*

**Location**: `business-logic/classic-database-core/src/sqlite_engine.rs` (key type `LookupKey` in `src/formid_value_lookup.rs`)

**Purpose**: Cache run-scoped FormID SQLite lookup hits and negative misses with explicit plugin-case normalization, zero TTL/background-cleanup overhead, and `O(1)` bounded FIFO eviction.

**Data Structure**:
```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LookupKey {
    formid: String,
    normalized_plugin: String, // normalized to lowercase
}

struct BoundedFifoCache {
    capacity: usize, // QUERY_CACHE_CAPACITY = 30_000
    entries: HashMap<LookupKey, Option<String>>,
    order: VecDeque<LookupKey>,
}

query_cache: RwLock<BoundedFifoCache>
```

**Normalization and Value Contract**:
- `plugin` is normalized once via `LookupKey::new(formid, plugin)` (lowercase) and shared across both the in-memory adapter and `SqliteEngine`.
- `game_table` is immutable per `FormIdValueLookup` handle and omitted from the key; `formid` remains exact-match.
- `Some(entry)` caches a validated non-blank `Found` value; `None` caches a `Missing` negative miss so repeated unresolved mod FormIDs across crash logs in the same scan run do not re-execute both exact and `COLLATE nocase` SQLite passes.
- Blank/whitespace `entry` rows (`malformed_result`) and SQL/operational errors (`operational_failure`) are validated before cache insertion and are never cached.
- Updating an existing key updates the value in place without pushing a duplicate entry into `order`, preserving `order.len() == entries.len()`.

**Performance Trade-offs**:
- **Benefit**: single read lock per `lookup_batch()` pre-check and at most one write lock when committing newly resolved entries (zero write lock on all-cached batches or errored batches).
- **Benefit**: `O(1)` FIFO eviction via `VecDeque::pop_front()` with no TTL timestamps, no proactive cleanup intervals, and no `O(N log N)` clone-and-sort eviction; retires `dashmap` workspace-wide ([ADR-0032](../adr/0032-deepen-formid-value-lookup-sqlite-engine.md)).
- **Benefit**: eliminates repeated `format!("{formid}:{plugin}")` allocations across single and batch lookup hot paths.
- **Cost**: cached negative misses stay cached until `clear_cache()` or `close()` (acceptable because `FormIdValueLookup` handles are run-scoped over read-only SQLite files).

**Example Usage**:
```rust
let key = LookupKey::new(formid, plugin);

let cached = {
    let cache = self.read_cache(); // RwLock::read with poison recovery; dropped before `.await`
    cache.get(&key).cloned()
};
```

---

## Choosing the Right Pattern

### Decision Tree

1. **Is the data a small config or metadata file read occasionally?**
   - Yes → Prefer stateless direct disk reads (no process-global cache; see [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md) and [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md))
   - No → Continue

2. **Is the data a hot-path database FormID lookup scoped to an owned run-scoped handle?**
   - Yes → **Typed FormID Lookup Cache** (owned per handle with bounded `RwLock` FIFO hit + negative-miss caching, never process-global)

### Quick Reference

| Scenario | Pattern |
|----------|---------|
| Cache FormID SQLite lookups on an owned handle | Typed FormID Lookup Cache |
| Read small config/YAML files or hash files | Direct stateless read (no process-global cache) |
| Benchmark or profile performance | Criterion / `dhat` / `flamegraph` (no runtime metrics store) |
---

## Implementation Guidelines

These guidelines govern the sole active caching pattern in CLASSIC: owned-handle, typed lookup caching (currently `BoundedFifoCache` behind `std::sync::RwLock` inside `SqliteEngine` in `classic-database-core`; see [ADR-0032](../adr/0032-deepen-formid-value-lookup-sqlite-engine.md)).

### Ownership and Lifecycle

- **Scope caches to an owned handle, never process-global state.** Keep the cache as a field on the owning type (for example `query_cache: RwLock<BoundedFifoCache>` on `SqliteEngine`) so callers control lifetime, invalidation, and memory bounds without cross-operation staleness.
- **Do not introduce process-global `static` caches** for file reads, hashing, or runtime metrics; [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md) and [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md) retired all process-global stores in favor of stateless disk reads and offline profiling.

### Thread Safety

When an owned read-heavy handle is shared across concurrent tasks, back the cache with `std::sync::RwLock` over a bounded `HashMap` + `VecDeque` ring with poison recovery:

```rust
fn read_cache(&self) -> RwLockReadGuard<'_, BoundedFifoCache> {
    self.query_cache
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
```

- **Never hold `std::sync::RwLockReadGuard` / `RwLockWriteGuard` across `.await` points.** Scope lock acquisition to short synchronous blocks (one read lock per batch pre-check; one write lock only when committing new entries).
- Prefer `std::sync::RwLock` over third-party sharded maps like `DashMap` when the enclosing engine is otherwise immutable and batch operations can amortize lock acquisition.

### Memory Management and Invalidation

- Bound every run-scoped cache with a fixed capacity and `O(1)` FIFO eviction (`QUERY_CACHE_CAPACITY = 30_000`) rather than TTL clocks or `O(N log N)` full-map scans.
- Validate query results before caching so malformed/blank entries and operational failures never poison the cache.
- Prefer typed keys with pre-normalized components (such as `LookupKey` with lowercase `plugin` normalization) over ad-hoc formatted strings on hot paths.
- Expose an explicit instance-level `clear_cache()` method (and clear on `close()`) so callers can evict both hits and negative misses deterministically.

### Testing

Because caches are owned by handle instances rather than stored in process-global statics, each test constructs its own handle and runs safely in parallel with no global-state serialization. Behavioral contracts (negative-miss caching, `clear_cache()` refresh, blank-value non-caching, post-close failure) are tested through the public `FormIdValueLookup` facade, while compact pure FIFO bounds live in a sibling `<stem>_tests.rs` file, not inline (see rule 11 in [`AGENTS.md`](../../AGENTS.md)).

In the parent source file (e.g. `src/sqlite_engine.rs`):

```rust
#[rustfmt::skip]
#[cfg(test)] #[path = "sqlite_engine_tests.rs"] mod tests;
```

In the sibling `src/sqlite_engine_tests.rs`:

```rust
use super::*;

#[test]
fn bounded_fifo_cache_evicts_oldest_in_order_handles_updates_and_clears() {
    let mut cache = BoundedFifoCache::new(3);
    // Exercise FIFO eviction, negative misses (None), in-place updates, and clear()...
    cache.clear();
}
```

---

## Why Not Consolidate?

CLASSIC no longer has multiple active caching patterns to consolidate:

1. **Retired patterns were removed instead of consolidated**: The three former process-global stores—File Mod-Time Cache (YAML) and Time Series Metrics ([ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md)), and Path Hash Cache ([ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md))—were deleted outright rather than unified into a shared cache crate. Small YAML/config reads and file hashing belong as direct stateless disk I/O (avoiding freshness hazards, extra dependencies, and global test interference), while runtime performance measurement belongs in Criterion, `dhat`, and `flamegraph`.
2. **One domain-specific cache does not justify a generic layer**: The sole remaining cache—run-scoped typed FormID lookup caching in `classic-database-core`—is tightly bound to immutable `SqliteEngine` handles, `(formid, normalized_plugin)` key normalization, negative-miss semantics, and bounded `O(1)` FIFO eviction. Extracting a generic caching abstraction into `classic-shared-core` would add indirection for a single consumer and reintroduce stateful infrastructure into a stateless foundation crate.
