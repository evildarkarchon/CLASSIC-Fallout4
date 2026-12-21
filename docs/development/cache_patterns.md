# Cache Patterns in CLASSIC Rust Codebase

This document describes the different caching patterns used in the CLASSIC Rust codebase. Each pattern serves a specific use case, and this guide helps developers choose the appropriate pattern for new implementations.

## Overview

| Pattern | Crate | Key Type | Value Type | Invalidation | Use Case |
|---------|-------|----------|------------|--------------|----------|
| Typed FormID Lookup Cache | `classic-database-core` | `CacheKey` | `CacheEntry` | TTL + capacity eviction | FormID DB lookups |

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

### 4. Typed FormID Lookup Cache

**Location**: `business-logic/classic-database-core/src/pool_sqlx.rs`

**Purpose**: Cache FormID database lookups with explicit key normalization semantics and lower allocation pressure on hot paths.

**Data Structure**:
```rust
struct CacheKey {
    hash: u64,
    game_table: String,
    formid: String,
    plugin: String, // normalized to lowercase
}

query_cache: DashMap<CacheKey, CacheEntry>
```

**Normalization Contract**:
- `plugin` is normalized once via `CacheKey::normalize_plugin()` (lowercase) and then reused.
- `game_table` and `formid` are not normalized; they remain exact-match components.
- Equivalent cache keys require matching `game_table`, `formid`, and normalized `plugin`.
- Distinct non-equivalent components remain separate cache entries, even with hash collisions.

**Performance Trade-offs**:
- **Benefit**: avoids repeated `format!("{table}:{formid}:{plugin}")` churn in single/batch lookups.
- **Benefit**: avoids repeated `to_lowercase()` work inside tight loops by sharing normalization helpers.
- **Benefit**: precomputed `hash` reduces repeated hashing overhead during map operations.
- **Cost**: key storage keeps owned `String` components for collision-safe equality checks.

**Example Usage**:
```rust
let normalized = CacheKey::normalize_plugin(plugin);
let key = CacheKey::from_normalized_plugin(game_table, formid, &normalized);

if let Some(entry) = query_cache.get(&key) {
    // cache hit
}
```

---

## Choosing the Right Pattern

### Decision Tree

1. **Is the data a small config or metadata file read occasionally?**
   - Yes → Prefer stateless direct disk reads (no process-global cache; see [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md) and [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md))
   - No → Continue

2. **Is the data a hot-path database FormID lookup scoped to an owned handle?**
   - Yes → **Typed FormID Lookup Cache** (owned per handle with TTL + capacity eviction, never process-global)

### Quick Reference

| Scenario | Pattern |
|----------|---------|
| Cache FormID SQLite lookups on an owned handle | Typed FormID Lookup Cache |
| Read small config/YAML files or hash files | Direct stateless read (no process-global cache) |
| Benchmark or profile performance | Criterion / `dhat` / `flamegraph` (no runtime metrics store) |
---

## Implementation Guidelines

These guidelines govern the sole active caching pattern in CLASSIC: owned-handle, typed lookup caching (currently `QueryCache` inside `SqlxDatabasePool` in `classic-database-core`).

### Ownership and Lifecycle

- **Scope caches to an owned handle, never process-global state.** Keep the cache as a field on the owning type (for example `query_cache: QueryCache` on `SqlxDatabasePool`) so callers control lifetime, invalidation, and memory bounds without cross-operation staleness.
- **Do not introduce process-global `static` caches** for file reads, hashing, or runtime metrics; [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md) and [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md) retired all process-global stores in favor of stateless disk reads and offline profiling.

### Thread Safety

When an owned handle is shared across concurrent tasks, back the cache with `DashMap` (for example `Arc<DashMap<CacheKey, CacheEntry>>`):

```rust
// Look up a normalized typed key without holding shard guards across `.await`
let key = CacheKey::new(game_table, formid, plugin);
if let Some(entry) = query_cache.get_entry(&key) {
    if !entry.is_expired() {
        return Some(entry.value);
    }
    query_cache.remove_entry(&key);
}
```

- Avoid holding `DashMap` `Ref` / `RefMut` guards across `.await` points or while calling back into the same map, which can deadlock a shard.

### Memory Management and Invalidation

- Bound every cache with both **TTL expiration** and **capacity eviction** so long-lived handles cannot grow without bound.
- Prefer typed keys with pre-normalized components (such as `CacheKey` with lowercase `plugin` normalization) over ad-hoc formatted strings on hot paths.
- Expose an explicit instance-level `clear_cache(...)` method on the owning handle so callers can evict expired or all entries deterministically.

### Testing

Because caches are owned by handle instances rather than stored in process-global statics, each test constructs its own handle and runs safely in parallel with no global-state serialization. Unit tests live in a sibling `<stem>_tests.rs` file, not inline (see rule 11 in [`AGENTS.md`](../../AGENTS.md)).

In the parent source file (e.g. `src/pool_sqlx.rs`):

```rust
#[cfg(test)]
#[path = "pool_sqlx_tests.rs"]
mod tests;
```

In the sibling `src/pool_sqlx_tests.rs`:

```rust
use super::*;

#[test]
fn test_cache_eviction_and_clear() {
    let pool = test_pool_with_small_cache(); // Isolated per-test handle

    // Exercise key normalization, TTL expiration, capacity eviction, and clear_cache()...
    pool.clear_cache(false);
}
```

---

## Why Not Consolidate?

CLASSIC no longer has multiple active caching patterns to consolidate:

1. **Retired patterns were removed instead of consolidated**: The three former process-global stores—File Mod-Time Cache (YAML) and Time Series Metrics ([ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md)), and Path Hash Cache ([ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md))—were deleted outright rather than unified into a shared cache crate. Small YAML/config reads and file hashing belong as direct stateless disk I/O (avoiding freshness hazards, extra dependencies, and global test interference), while runtime performance measurement belongs in Criterion, `dhat`, and `flamegraph`.
2. **One domain-specific cache does not justify a generic layer**: The sole remaining cache—typed FormID lookup caching in `classic-database-core`—is tightly bound to SQLite pool handles, FormID/plugin key normalization, and TTL + capacity eviction. Extracting a generic caching abstraction into `classic-shared-core` would add indirection for a single consumer and reintroduce stateful infrastructure into a stateless foundation crate.
