# `classic-file-io-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-file-io-core/`](../../business-logic/classic-file-io-core).

Crate metadata:

- Crate: `classic-file-io-core`
- Description: `Pure Rust stateless text I/O, encoding detection, and SHA-256 hashing primitives for CLASSIC`

This crate is CLASSIC's lean, zero-internal-dependency file-primitive leaf crate ([ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md)). It provides stateless encoding-aware text file reading and UTF-8 writing, UTF-8/Windows-1252 encoding detection, and stateless streaming SHA-256 file hashing.

Historical module retirements and moves:

- YAML Data install and rollback (`install_atomic`, `rollback`, `InstallOutcome`, `RollbackOutcome`) moved to [`classic-config-core`](classic-config-core.md#yaml-data-install-and-rollback) (#248; read-path `self_heal` and CWD-relative `generation` retired under [ADR-0017](../adr/0017-single-installed-yaml-data-selector.md)) and report config-owned `YamlInstallError` under [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md), severing `classic-config-core` and `classic-update-core` from this crate.
- Game-target backup (`BackupManager`, `BackupType`, `BackupInfo`) moved to [`classic-resource-core`](classic-resource-core.md#backup---game-target-backup) (#250) and reports resource-owned `BackupError` under [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md), severing `classic-resource-core` from this crate; zero-caller `game_files` retired under ADR-0013 / ADR-0024.
- Crash Log discovery and Targeted input resolution moved to [`classic-scanlog-core`](classic-scanlog-core.md#crash-log-discovery-and-targeted-input-resolution) (#254) and were later consolidated into crate-private `scan_run::discovery` under [ADR-0031](../adr/0031-collapse-scanlog-discovery-and-scan-run-middlemen.md), retiring public `log_collection` and `LogCollectionError` (refining [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md)).
- Unwired DDS header parsing (`dds::DDSHeader`) retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md); texture dimension compliance lives in [`classic-scangame-core`](classic-scangame-core.md#3-texture-dimension-compliance) (`#420`, [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md)).
- Stateful `FileIOCore` (caches, dual semaphores, batch/traversal methods), zero-caller `similarity` (`calculate_similarity`, `similarity_ratio`), and `FileHasher`'s freshness-blind process-global cache (`HASH_CACHE`, `clear_cache()`) retired under [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md) and are locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`).

It is a pure Rust leaf crate with zero internal `classic-*` dependencies. It does not own a UI surface, CXX bridge layer, caches, or Tokio runtime.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this crate when you need to:

- read text files (async or sync) with UTF-8/BOM stripping and Windows-1252 fallback (using copy-on-write read-only mmap internally at `>= 1 MB`)
- write UTF-8 text files asynchronously
- detect UTF-8 vs Windows-1252 encoding from raw bytes
- compute stateless streaming SHA-256 file hashes

Do not use this crate for:

- creating or owning a Tokio runtime
- crash-safe atomic publication or locking (owned by [`classic-durable-publication`](classic-durable-publication.md))
- YAML Data loading, install/rollback, or Local Ignore management (owned by [`classic-config-core`](classic-config-core.md))
- Crash Log collection or Targeted input resolution (owned by [`classic-scanlog-core`](classic-scanlog-core.md))
- game-target backup operations (owned by [`classic-resource-core`](classic-resource-core.md))
- database lookup logic or CXX-bridge wrapper APIs

---

## Module Map

This crate exposes four small public modules and re-exports every top-level entry point from `src/lib.rs`:

- `text`: `read_text_file`, `read_text_file_sync`, `write_text_file`
- `encoding`: `EncodingDetector`
- `hash`: `FileHasher`
- `error`: `FileIOError`, `error::Result<T>`

---

## Public API Surface

### `text` — Stateless Text I/O

- `read_text_file(path: &Path) -> Result<String, FileIOError>` (`async`)
- `read_text_file_sync(path: &Path) -> Result<String, FileIOError>` (sync)
- `write_text_file(path: &Path, content: &str) -> Result<(), FileIOError>` (`async`)

Behavior:

- **Stateless**: every read observes current bytes on disk with zero hidden cache state.
- **Unified `< 1 MB` and `>= 1 MB` decoding**:
  - Below `1 MB`: `tokio::fs::read` (async) or `std::fs::read` (sync).
  - At or above `1 MB`: `memmap2::MmapOptions::map_copy_read_only()` hidden internally (offloaded via `tokio::task::spawn_blocking` in `read_text_file`), preserving the Phase 6 large-file mitigation (`tests/mmap_variant_parity.rs`, `phase6_mmap_variants`).
  - Both paths share one internal byte decoder: full-slice `std::str::from_utf8` fast path stripping any leading UTF-8 BOM (`\u{FEFF}`); UTF-8 BOM followed by invalid bytes decodes lossily as UTF-8 with BOM stripped; non-BOM invalid UTF-8 decodes as Windows-1252.
- `write_text_file` writes UTF-8 bytes directly via `tokio::fs::write` and does not create missing parent directories.

### `EncodingDetector`

- `EncodingDetector::new()` and `Default`
- `detect(&self, bytes: &[u8]) -> &'static Encoding`
- `detect_name(&self, bytes: &[u8]) -> String`

Checks for a UTF-8 BOM (`0xEF 0xBB 0xBF`) or valid full-slice UTF-8 (`std::str::from_utf8(bytes).is_ok()`), falling back to `WINDOWS_1252`.

### `FileHasher`

- `FileHasher::hash_file(path: &Path) -> Result<String, FileIOError>`

Streams the file in 64 KB chunks via `sha2::Sha256` and returns the 64-character lowercase hexadecimal digest. Completely stateless: no process-global cache, so out-of-band file updates are always observed immediately. Returns `FileIOError::NotFound` if absent, `FileIOError::InvalidPath` if not a regular file, or `FileIOError::IoError` on read failure.

### `FileIOError`

Narrowed to the three variants this crate's primitives actually emit:

- `IoError(#[from] std::io::Error)`
- `NotFound(String)`
- `InvalidPath(String)`

---

## Dependencies And Downstream Consumers

Direct dependencies (`Cargo.toml`):

- `encoding_rs` — UTF-8 / Windows-1252 decoding
- `memmap2` — copy-on-write read-only mmap for `>= 1 MB` text reads (the crate's sole `unsafe` scope, guarded by `unsafe_code = "warn"` and documented safety invariants)
- `sha2` — streaming SHA-256 hashing
- `thiserror` — `FileIOError`
- `tokio` (`features = ["fs", "rt"]`) — async file reads/writes and blocking mmap offload (no runtime owned)

Active downstream workspace consumers:

- [`classic-scanlog-core`](classic-scanlog-core.md) — uses `read_text_file`, `read_text_file_sync`, and `write_text_file` for **Crash Log** reading, **Autoscan Report** / **Simplified Logs** writing, and `read_report_file*`
- [`classic-scangame-core`](classic-scangame-core.md) — uses `FileHasher::hash_file` in **Game Setup Intake**

`classic-config-core`, `classic-update-core`, and `classic-resource-core` have zero dependency on `classic-file-io-core` (enforced by Cargo manifest boundary tests in `tests/dependency_boundary.rs`).
