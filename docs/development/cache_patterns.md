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

### Thread Safety

All cache patterns use `DashMap` for lock-free concurrent access. Key considerations:

```rust
// DashMap iteration is safe during concurrent modifications
for entry in CACHE.iter() {
    let key = entry.key();
    let value = entry.value();
    // Process...
}

// Entry API for conditional updates
CACHE.entry(key.to_string())
    .and_modify(|v| v.push(new_value))
    .or_insert_with(|| vec![new_value]);
```

### Memory Management

- Use `Arc<T>` for shared ownership of cached values
- Consider capacity hints for expected load:
  ```rust
  DashMap::with_capacity(256)
  ```
- Implement `clear_*()` functions for testing and memory management

### Lazy Initialization

Use `once_cell::sync::Lazy` or `std::sync::LazyLock` for static caches:

```rust
// once_cell (works on stable Rust)
static CACHE: Lazy<DashMap<K, V>> = Lazy::new(DashMap::new);

// std::sync::LazyLock (Rust 1.80+)
static CACHE: LazyLock<DashMap<K, V>> = LazyLock::new(DashMap::new);
```

### Testing

Always provide cache clearing for test isolation. Unit tests live in a sibling
`<stem>_tests.rs` file, not inline (see rule 11 in
[`AGENTS.md`](../../AGENTS.md)).

In the parent source file (e.g. `src/my_cache.rs`):

```rust
#[cfg(test)]
#[path = "my_cache_tests.rs"]
mod tests;
```

In the sibling `src/my_cache_tests.rs`:

```rust
use super::*;
use serial_test::serial;

#[test]
#[serial] // Prevents concurrent test interference with global state
fn test_cache_operation() {
    clear_cache(); // Start clean

    // Test code...

    clear_cache(); // Clean up
}
```

---

## Why Not Consolidate?

These cache patterns serve different purposes and have different requirements:

1. **Different invalidation strategies**: Mod-time vs manual vs TTL
2. **Different value types**: Typed vs dynamic vs time series
3. **Different access patterns**: Single lookup vs batch vs iteration
4. **Domain-specific APIs**: Each pattern provides domain-appropriate methods

Forcing consolidation would either:
- Create an overly complex generic cache that's harder to use
- Lose type safety and domain-specific optimizations
- Require excessive configuration for simple use cases

Instead, each pattern is optimized for its specific use case while following consistent conventions (DashMap, thread safety, clear functions, test isolation).
