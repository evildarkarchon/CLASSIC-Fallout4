# `classic-file-io-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-file-io-core/`](../../business-logic/classic-file-io-core).

Crate metadata:

- Crate: `classic-file-io-core`
- Description: `Pure Rust file I/O operations for CLASSIC`

This crate is the shared Rust file-system utility layer for CLASSIC business-logic crates. It combines async text and byte I/O, directory walking, and hash utilities in one crate.

YAML Data install and rollback (`install_atomic`, `rollback`, `InstallOutcome`, `RollbackOutcome`) moved to [`classic-config-core`](classic-config-core.md#yaml-data-install-and-rollback) (#248; read-path `self_heal` and the legacy CWD-relative `generation` module were subsequently retired under [ADR-0017](../adr/0017-single-installed-yaml-data-selector.md)). The old `classic_file_io_core::atomic_install` and `classic_file_io_core::generation` modules and their root re-exports are gone, with no forwarding re-export: config depends on file I/O, so a re-export would close a dependency cycle. Rust callers import `install_atomic` and `rollback` from `classic_config_core` (root or `atomic_install` module). The moved APIs still return this crate's `FileIOError`, so error codes and CXX bridge projections are unchanged. With that path gone, this crate no longer depends on `classic-durable-publication`.

The game-target backup (`BackupManager`, `BackupType`, `BackupInfo`) and game-file operations (`GameFilesManager`, `FileOperation`, `FileOperationResult`) moved to [`classic-resource-core`](classic-resource-core.md#game-target-backup-and-game-file-operations) (#250). The old `classic_file_io_core::backup` and `classic_file_io_core::game_files` modules and their root re-exports are gone, with no forwarding re-export: resource depends on file I/O, so a re-export would close a dependency cycle. Rust callers import the same names from `classic_resource_core`. The moved APIs still report failures as this crate's `FileIOError`.

Crash Log collection (`LogCollector`, `CRASH_LOG_PATTERN`, `CRASH_AUTOSCAN_PATTERN`) and Targeted input resolution (`resolve_targeted_inputs`, `TargetedResolution`, `RejectedInput`) moved to [`classic-scanlog-core`](classic-scanlog-core.md#crash-log-collection-and-targeted-input-resolution) (#254). The old `classic_file_io_core::log_collection` module and its root re-exports are gone, with no forwarding re-export: scanlog depends on file I/O, so a re-export would close a dependency cycle. Rust callers import the same names from `classic_scanlog_core`. The moved APIs still report filesystem failures as this crate's `FileIOError`.

Unwired DDS header parsing (`dds::DDSHeader`, `FileIOCore::read_dds_header*`, `FileIOError::DDSError`, and `classic-resource-core::dds::DDSAnalyzer`) retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md); cross-platform multiple-of-4 unpacked DDS and BA2 `DX10` texture compliance now lives in [`classic-scangame-core`](classic-scangame-core.md#3-texture-dimension-compliance-texture_compliance) (`#420`).

It is a pure Rust business-logic crate. It does not own a UI surface, CXX bridge layer, or Tokio runtime.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this crate when you need to:

- read or write text and bytes with CLASSIC's shared file-I/O helpers
- batch-read or batch-write files with bounded async concurrency
- walk directories or normalize cached path values
- hash files or compare file similarity

Do not use this crate for:

- creating or owning a Tokio runtime
- YAML schema parsing or config modeling
- scanlog analysis logic
- Crash Log collection or Targeted input resolution (owned by `classic-scanlog-core`)
- YAML Data install/rollback or Local Ignore / Game Local YAML management (owned by `classic-config-core`)
- game-target backup or game-file backup/restore/remove operations (owned by `classic-resource-core`)
- database lookup logic
- CXX-bridge-specific wrapper APIs

Those concerns live in related crates such as [`classic-config-core`](../../business-logic/classic-config-core), [`classic-scanlog-core`](../../business-logic/classic-scanlog-core), and [`classic-database-core`](../../business-logic/classic-database-core).

---

## Module Map

This crate exposes public modules directly and also re-exports the main integration types from `src/lib.rs`.

### `core`

General file-I/O entry point.

- `FileIOCore` - main async/sync file helper with caches, encoding detection, path caching, and batch APIs

### `error`

Shared file-I/O error model.

- `FileIOError` - typed error enum used by most crate APIs
- `error::Result<T>` - module-local alias for `Result<T, FileIOError>`

### `encoding`

Text decoding support.

- `EncodingDetector` - UTF-8/BOM-first detector with Windows-1252 fallback

### `hash`

File hashing helpers.

- `FileHasher` - SHA256 hashing with a process-global bounded cache (`hash_file`, `clear_cache`)


### `similarity`

Text-file similarity helpers.

- `calculate_similarity()` - file-backed LCS ratio
- `similarity_ratio()` - in-memory string ratio

---

## Public API Surface

## `FileIOCore`

`FileIOCore` is the main contributor-facing integration type for general file work.

Construction:

- `FileIOCore::new(encoding, errors, cache_size, max_concurrent_io)`
- `FileIOCore::default()` -> `FileIOCore::new("utf-8", "ignore", 100, 50)`

Core text and byte I/O:

- `read_file(path) -> Result<String, FileIOError>`
- `write_file(path, content) -> Result<(), FileIOError>`
- `read_lines(path) -> Result<Vec<String>, FileIOError>`
- `stream_lines(path)` and `stream_lines_sync(path)`
- `read_bytes(path) -> Result<Vec<u8>, FileIOError>`
- `write_lines(path, lines) -> Result<(), FileIOError>`
- `write_bytes(path, content) -> Result<(), FileIOError>`
- `append_file(path, content) -> Result<(), FileIOError>`

Traversal, metadata, and cache helpers:

- `clear_cache()`
- `file_exists(path) -> bool`
- `get_file_size(path) -> Option<u64>`
- `is_directory(path) -> bool`
- `metadata_cache_size() -> usize`
- `walk_directory(path, pattern, max_depth) -> Result<Vec<PathBuf>, FileIOError>`
- `ensure_path(path) -> Arc<PathBuf>`

Batch I/O:

- `read_multiple_files(paths) -> Vec<(PathBuf, Result<String, FileIOError>)>`
- `write_multiple_files(files) -> Vec<(PathBuf, Result<(), FileIOError>)>`

Behavior worth knowing from the source:

- `read_file()` checks the instance-local read cache first and does not validate mtimes, so external file changes are invisible until the caller clears that `FileIOCore` instance's cache or writes through the same instance.
- `read_file()` always delegates to `read_file_mmap()`, which uses regular async reads below 1 MB and `MmapOptions::map_copy_read_only()` at 1 MB or above.
- `write_file()` does not create parent directories; `write_bytes()`, `append_file()`, and `write_multiple_files()` do.
- `write_file()` invalidates both metadata and text-read cache entries for that path; `write_bytes()` invalidates only metadata cache entries.
- `walk_directory()` filters by file name only, not full path, and silently skips traversal entries that `walkdir` returns as errors.
- `read_multiple_files()` and `write_multiple_files()` use `buffer_unordered()`, so result order is not guaranteed to match input order.
- `ensure_path()` caches by the exact input string, not by canonicalized filesystem identity.

## `FileIOError`

`FileIOError` is the shared public error enum for most crate APIs.

Variants:

- `IoError(std::io::Error)`
- `EncodingError(String)`
- `NotFound(String)`
- `InvalidPath(String)`
- `JoinError(tokio::task::JoinError)`
- `CacheError(String)`
- `Io(String)`
- `WriteError { path, source }`
- `CreateDirectoryError { path, source }`

Contributor notes:

- `IoError` is the common path for plain `tokio::fs` and `std::fs` failures converted through `#[from]`.
- `EncodingError` is returned by text reads when decoding reports errors and the `FileIOCore` instance was configured with `default_errors != "ignore"`.
- `InvalidPath` is used both for malformed paths and for invalid regex patterns passed to `walk_directory()`.
- `Io(String)` is used by scanlog core's `LogCollector` for formatted glob or directory-setup failures rather than as a wrapped `std::io::Error`; Crash Log collection kept this error type when it moved so CXX bridge error projections stay unchanged.

## `EncodingDetector`

`EncodingDetector` is intentionally simple.

- `new()` and `Default`
- `detect(bytes) -> &'static Encoding`
- `detect_name(bytes) -> String`

Semantics visible in source:

- a UTF-8 BOM forces UTF-8
- otherwise the detector tries UTF-8 decode first
- invalid UTF-8 falls back to Windows-1252

Source-observed limitation:

- `FileIOCore::new()` stores a `default_encoding`, but current read paths visibly consult the detector, not the configured default encoding string.

## `FileHasher`

`FileHasher` exposes SHA256 file hashing backed by a single private process-global bounded `quick_cache` store.

- `hash_file(path) -> Result<String, FileIOError>`
- `clear_cache()`

Contributor notes:

- the process-global `FileHasher` cache is keyed only by `PathBuf`
- the hash cache is bounded to 1024 entries through `quick_cache::sync::Cache`
- the implementation does not compare mtimes or file size before returning a cached hash
- callers that hash mutable files should call `FileHasher::clear_cache()` explicitly when freshness matters
- bounded `quick_cache` eviction is used rather than strict LRU victim order

## Similarity helpers

Similarity helpers:

- `calculate_similarity(path1, path2) -> Result<f64, std::io::Error>`
- `similarity_ratio(text1, text2) -> f64`

The similarity ratio uses a line-based LCS formula matching the source comments: `(2 * lcs_len) / (len_a + len_b)`.

---

## File Read, Decode, And Traversal Flow

The main source-visible `FileIOCore` text-read flow is:

1. Call `read_file(path)`.
2. The instance-local `quick_cache` read cache is checked by exact `PathBuf` key.
3. On cache miss, the crate caches metadata when possible.
4. `read_file_mmap(path)` chooses the read strategy:
   - files smaller than 1 MB -> `read_file_with_encoding()` using `tokio::fs::read`
   - files at or above 1 MB -> `memmap2::MmapOptions::map_copy_read_only()`
5. Encoding detection runs over the bytes:
   - UTF-8 BOM -> UTF-8
   - otherwise valid UTF-8 -> UTF-8
   - otherwise -> Windows-1252
6. If decoding reports errors and `default_errors != "ignore"`, the call returns `FileIOError::EncodingError`.
7. On success, decoded text is inserted into the read cache and returned.

Important implications:

- the current implementation does not validate that a cached text entry still matches the on-disk file
- Phase 6 treats `map_copy_read_only()` as this repo's safer snapshot-style mitigation for large-file reads, while still keeping the existing decode/error contract and the upstream `unsafe` constructor boundary in mind
- callers that need a fresh on-disk snapshot should clear caches explicitly before re-reading

Directory traversal flow for `walk_directory()`:

1. Build a `WalkDir` over the requested root, with optional `max_depth`.
2. Compile the optional regex once.
3. Skip traversal errors with `filter_map(|e| e.ok())`.
4. Keep only file entries.
5. If a regex was provided, match it against the file name only.
6. Return collected `PathBuf` values.

---

## Error Handling Model

The crate uses a few different error styles depending on API family.

## `Result<_, FileIOError>` APIs

Most operational APIs use `FileIOError`, including:

- `FileIOCore`
- `FileHasher`

`FileIOError` is also the error type of APIs that moved out of this crate and kept it so CXX bridge error projections stay unchanged: scanlog core's Crash Log collection, resource core's `BackupManager` and `GameFilesManager`, and config core's YAML Data install and rollback.

## Fail-soft APIs

Several APIs intentionally avoid failing the entire batch:

- `walk_directory()` skips per-entry traversal errors instead of surfacing them

## Non-`FileIOError` APIs

- `calculate_similarity()` returns `std::io::Result<f64>`

That split matters for contributors: this crate mixes strict top-level I/O errors with intentionally tolerant batch helpers. New APIs should be explicit about which style they follow.

---

## Async, Runtime, And Concurrency Notes

This crate exposes async APIs but does not create its own runtime.

- async entry points include most of `FileIOCore`
- synchronous helpers still exist where they fit better, including `walk_directory()`, `stream_lines_sync()`, `FileHasher`, and similarity helpers
- the crate depends on Tokio but does not construct or export a runtime; Crash Log collection and its cancellation handling live in `classic-scanlog-core`
- that matches the repo rule that runtime ownership stays outside low-level crates and should remain compatible with the shared CLASSIC runtime model

Concurrency and caching patterns visible in source:

- `FileIOCore` uses separate semaphores for batch reads and batch writes
- text reads use `quick_cache::sync::Cache<PathBuf, String>`
- metadata and path caches use `DashMap`
- `read_multiple_files()` and `write_multiple_files()` use adaptive `buffer_unordered()` concurrency
- `FileHasher` uses a single private process-global bounded `quick_cache` store; `FileIOCore` caches are per-handle but shared across clones because the internals live behind `Arc`

Contributor rule: keep runtime ownership outside this crate. If you add new async work here, do not introduce a second independent Tokio runtime.

---

## Important Dependencies And Related Crates

Important direct dependencies:

- `tokio` and `futures` - async file operations and bounded batch concurrency
- `memmap2` - large-file memory-mapped reads
- `quick_cache`, `dashmap`, and `parking_lot` - caching and shared-state primitives
- `walkdir` - directory traversal
- `encoding_rs` - UTF-8 and Windows-1252 decoding
- `sha2` - SHA256 hashing

Related CLASSIC crates:

- [`classic-scanlog-core`](../../business-logic/classic-scanlog-core) - downstream consumer of `FileIOCore` for reading crash logs and writing `-AUTOSCAN.md` reports, and owner of Crash Log collection and Targeted input resolution
- [`classic-scangame-core`](../../business-logic/classic-scangame-core) - downstream consumer of `FileHasher` for executable and XSE script hashing in Game Setup Intake
- [`classic-config-core`](classic-config-core.md) - downstream owner of YAML Data install and rollback, which return this crate's `FileIOError`
- [`classic-resource-core`](classic-resource-core.md) - downstream owner of the game-target backup and game-file operations, which return this crate's `FileIOError`

Source-observed notes:

- The crate has no `classic-shared-core` dependency (removed in #340).
- The crate has no `classic-xse-core` or `classic-durable-publication` dependency; `tests/dependency_boundary.rs` guards that inward boundary.

---

## Usage Example

This example follows the real public API and shows the common contributor path: use `FileIOCore` for cache-aware reads and `walk_directory()` for file discovery.

```rust
use classic_file_io_core::FileIOCore;
use std::path::{Path, PathBuf};

# async fn example() -> Result<(), classic_file_io_core::FileIOError> {
let file_io = FileIOCore::default();

let logs = file_io.walk_directory(
    Path::new("Crash Logs"),
    Some(r"^crash-.*\.log$"),
    Some(2),
)?;

let batch = file_io
    .read_multiple_files(logs.into_iter().take(3).collect::<Vec<PathBuf>>())
    .await;

for (path, result) in batch {
    match result {
        Ok(content) => println!("{} -> {} bytes", path.display(), content.len()),
        Err(err) => eprintln!("{} -> {err}", path.display()),
    }
}

# Ok(())
# }
```

If the caller needs a guaranteed fresh read after out-of-band file changes, call `file_io.clear_cache().await` before re-reading.

---

## Contributor Notes And Known Limits

- The public API is a mix of direct modules plus root-level re-exports; adding or removing exports in `src/lib.rs` changes the contributor-facing surface.
- `FileIOCore` caches are freshness-blind today. They do not compare mtimes or file contents before returning cached text or DDS headers.
- `FileHasher` has the same freshness limitation; the cache key is only the path.
- `default_encoding` is stored in `FileIOCore`, but current read logic visibly relies on automatic detection instead of using that configured encoding as an override.
- `write_file()` does not create parent directories even though some other write helpers do.
- `walk_directory()` can hide unreadable-entry problems because it drops traversal errors.
- `calculate_similarity()` is text-oriented and uses lossy UTF-8 conversion, so it is not a binary diff API.

If you extend this crate, update this document when you change:

- `src/lib.rs` re-exports or public modules
- cache invalidation or freshness rules
- file-read decoding behavior or mmap thresholds
- batch ordering or concurrency behavior
