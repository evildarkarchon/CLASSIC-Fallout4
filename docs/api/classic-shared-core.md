# `classic-shared-core` API Guide

Contributor-facing API documentation for [`foundation/classic-shared-core/`](../../foundation/classic-shared-core).

Crate metadata:

- Crate: `classic-shared-core`
- Description: `Stateless pure Rust foundation for CLASSIC - shared Tokio runtime, GameId, minimal path primitives, and generic YAML helpers`

This crate is the minimal, stateless foundation layer under the active Rust business-logic crates, the CXX bridge, and UI applications ([ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md)). Its primary job is enforcing CLASSIC's single shared Tokio runtime model (`get_runtime()`), alongside shared game identity (`GameId`), minimal OS/path primitives (`path_core`), and domain-neutral in-memory YAML helpers (`yaml`).

Unlike the business-logic `*-core` crates, this crate is intentionally cross-cutting and carries only four normal runtime dependencies (`tokio`, `thiserror`, `serde`, `yaml-rust2`, plus optional `dhat` for heap-profiling `yaml_benchmarks`). A structural test (`tests/dependency_boundary.rs`) pins this boundary.

Reference: [`AGENTS.md`](../../AGENTS.md), [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md).

---

## Purpose And Scope

Use this crate when you need to:

- run async Rust code through CLASSIC's single shared Tokio runtime (`get_runtime()`)
- identify a supported CLASSIC game (`GameId`) across core crates, frontends, and the CXX bridge
- validate a directory path (`validate_is_directory`), check restricted Windows system/root paths (`is_restricted_system_path`), carry the shared `PathError` vocabulary, or resolve the per-user OS cache root (`path_core`)
- parse, merge, serialize, dot-path access, or `schema_version`-check generic YAML in memory (`yaml`)

Do not use this crate for:

- domain-specific YAML Data, Game Local, User Settings, scanlog, database, or file-I/O business logic
- deciding whether a version is a *known* game or script-extender version (that is Version Registry policy in [`classic-version-registry-core`](classic-version-registry-core.md)) or parsing PE file versions (crate-internal to [`classic-scangame-core`](classic-scangame-core.md))
- process-global file caches, rolling timing stores, string interning, or catch-all foundation error enums (all retired under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md))
- creating a second Tokio runtime for a crate, the CXX bridge, or a UI surface

Those higher-level concerns live in related crates such as [`classic-config-core`](../../business-logic/classic-config-core), [`classic-user-settings-core`](../../business-logic/classic-user-settings-core), [`classic-file-io-core`](../../business-logic/classic-file-io-core), [`classic-database-core`](../../business-logic/classic-database-core), [`classic-scangame-core`](../../business-logic/classic-scangame-core), and [`classic-scanlog-core`](../../business-logic/classic-scanlog-core).

---

## Module And API Map

This crate exposes a small root-level API and two public modules.

### Root-level API

- `get_runtime() -> &'static tokio::runtime::Runtime` - the shared runtime entry point used across CLASSIC
- `GameId` - shared supported-game enum used across setup, web, config, scanlog, and CXX bridge flows

### Public modules

#### `path_core`

- directory and system-path primitives: `validate_is_directory`, `is_restricted_system_path`
- shared path error vocabulary: `PathError` (`NotFound`, `NotADirectory`, `IoError`, `InvalidPath`)
- OS cache root: `user_cache_root()`, `user_cache_root_with_env()`, `non_empty_env_var()`, `CacheRootUnavailable`

See [Minimal path primitives (`path_core`)](#minimal-path-primitives-path_core).

#### `yaml`

The sole owner of domain-neutral, stateless in-memory YAML rules. See [Generic YAML (`yaml`)](#generic-yaml-yaml).

- in-memory parsing and multi-document merging: `parse_yaml_content`, `merge_yaml_documents`
- stateless zero-sized document handle: `YamlOperations` (8 methods: `parse_yaml`, `dump_yaml`, `get_setting`, `set_setting`, `set_settings_batch`, `get_string_value`, `get_vec_value`, `get_hashmap_value`)
- schema compatibility: `SchemaVersion`, `SchemaParseError`, `SchemaCompat`, `Compatibility`, `schema_compat_check`, `extract_schema_version`, `YamlSchemaError`
- errors and value type: `SettingsError`, `YamlError`, and `Yaml` (re-export of `yaml_rust2::Yaml`)

Important layout note: `path_core` and `yaml` are public modules; their items are not re-exported from `src/lib.rs`. Callers use module paths such as `classic_shared_core::path_core::PathError` or `classic_shared_core::yaml::YamlOperations`.

---

## Public API Surface

## `GameId`

`GameId` is the shared game-identity enum used across the workspace.

Variants:

- `Fallout4`
- `Fallout4VR`
- `Skyrim`
- `Starfield`

Important methods and traits:

- `as_str() -> &'static str`
- `display_name() -> &'static str` - Rust-owned user-facing names: `Fallout 4`, `Fallout 4 VR`, `Skyrim`, and `Starfield`
- `exe_name() -> &'static str`
- `is_vr() -> bool`
- `all() -> [GameId; 4]`
- `Display`, `FromStr`, `Serialize`, `Deserialize`, `Clone`, `Copy`, `PartialEq`, `Eq`, `Hash`

Behavior worth knowing:

- `exe_name()` returns the default executable name per supported game (`Fallout4.exe`, `Fallout4VR.exe`, `SkyrimSE.exe`, `Starfield.exe`)
- Callers that need the user-facing display name use `display_name()` rather than restating it; stable serialization tokens come from `as_str()`
- `is_vr()` is only `true` for `Fallout4VR`
- `FromStr` is exact and case-sensitive; it accepts only the variant names shown above

## `get_runtime()`

`get_runtime()` is the most important integration API in this crate.

- returns a reference to a lazily initialized global multi-threaded Tokio runtime
- is the supported path for `.block_on(...)`, `.spawn(...)`, or `.handle().clone()` in higher layers
- is the single runtime used throughout the CXX bridge, frontends, and async business-logic integration in this repo

Behavior visible in `src/lib.rs`:

- the runtime is created once through a crate-private `LazyLock<Runtime>` (`RUNTIME`)
- the builder is `tokio::runtime::Builder::new_multi_thread()`
- worker thread count defaults to `std::thread::available_parallelism()`, falling back to `4` if detection fails
- I/O and time drivers are enabled and worker threads are named `"tokio-worker"`
- `#[allow(clippy::disallowed_methods)]` applies only at this single construction site; the workspace `clippy.toml` disallows constructing Tokio runtimes anywhere else

Contributor rule: do not add another runtime to downstream crates when `get_runtime()` is available. Callers import `classic_shared_core::get_runtime` directly (`classic-config-core` no longer re-exports `get_runtime`).

## Minimal path primitives (`path_core`)

`path_core` owns CLASSIC's minimal, domain-neutral path checks and per-user OS cache-root resolution. Under [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md), `classic-path-core` retired into `classic-scangame-core` and `is_restricted_system_path` moved here so `classic-scangame-core` and `classic-scanlog-core` share it cleanly. Under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md), `PathHandler`, `PathResult`, unused `PathError` variants, and the 13 zero-caller validation/permission/drive/read-only helpers were retired.

### Directory and restricted-system checks

- `validate_is_directory(path: &Path) -> Result<(), PathError>` - returns `PathError::NotFound` if the path does not exist, `PathError::NotADirectory` if it exists and is not a directory, or `Ok(())`
- `is_restricted_system_path(path: &Path) -> bool` - returns `true` for restricted Windows system folders (`Windows`, `Program Files`, `Program Files (x86)`, `ProgramData`, `System32`, `SysWOW64`, `AppData`) or filesystem/drive roots (`parent().is_none()` or component count `<= 2`)

### `PathError`

`PathError` provides a stable `Display` vocabulary shared by path discovery, cache directory resolution, and directory validation callers:

- `NotFound(PathBuf)` - `Path does not exist: {0}`
- `NotADirectory(PathBuf)` - `Path is not a directory: {0}`
- `IoError { path: PathBuf, source: std::io::Error }` - `I/O error for path {path}: {source}`
- `InvalidPath(String)` - `Invalid path: {0}`

### OS cache root

- `user_cache_root_with_env(env) -> Result<PathBuf, CacheRootUnavailable>` - `%LOCALAPPDATA%`, then `%APPDATA%` on Windows; `$XDG_CACHE_HOME`, then `$HOME/.cache` elsewhere. Pure resolution; nothing is created.
- `user_cache_root() -> Result<PathBuf, CacheRootUnavailable>` - the same, reading the process environment through `non_empty_env_var()`
- `non_empty_env_var(name: &str) -> Option<String>` - treats unset *and* empty variables as absent so an empty `%LOCALAPPDATA%` falls through to the next candidate
- `CacheRootUnavailable` displays as `neither LOCALAPPDATA nor APPDATA is set` (or the Unix pair). Cache owners (`classic-config-core`, `classic-update-core`) join their own `CLASSIC/<cache>` subdirectories and append their own context.

## Generic YAML (`yaml`)

`classic_shared_core::yaml` is the single owner of CLASSIC's domain-neutral, stateless in-memory YAML rules. The generic rules moved here from the retired `classic-settings-core` crate in issues #239–#240/#257. Under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md), the process-global path/mtime YAML-file cache (`file_cache` / `load_yaml_file`) and zero-caller file loaders, `merge_keys`, `validators`, `SettingsSource`, and `yaml::Result` were retired so the entire module is purely in-memory and stateless.

CLASSIC-specific YAML Data and Game Local policies live in [`classic-config-core`](classic-config-core.md), and User Settings live in [`classic-user-settings-core`](classic-user-settings-core.md).

### Module map

- `parse_yaml_content(source: impl Into<String>, content: &str) -> Result<Vec<Yaml>, SettingsError>` - parses YAML from an in-memory string into all documents in the stream, tagging parse failures with the logical `source` label
- `merge_yaml_documents(source: impl Into<String>, docs: &[Yaml]) -> Result<Yaml, SettingsError>` - reduces a `Vec<Yaml>` stream into one merged mapping
- `SettingsError` - error type for `parse_yaml_content` and `merge_yaml_documents`
- `YamlOperations` - zero-sized stateless handle for single-document parsing, serialization, and dot-path access
- `YamlError` - error type for `YamlOperations` methods
- schema compatibility: `SchemaVersion`, `SchemaParseError`, `SchemaCompat`, `Compatibility`, `schema_compat_check`, `extract_schema_version`, `YamlSchemaError`
- `Yaml` - re-export of `yaml_rust2::Yaml` so callers can name parsed values without taking a direct `yaml-rust2` dependency

All submodules (`accessors`, `error`, `loader`, `merge`, `operation_error`, `operations`, `schema_version`) are private; their public items are reachable only through `classic_shared_core::yaml::*`.

### `SettingsError`

Variants (carrying a plain logical `source: String` label):

- `YamlParseError { source: String, message: String }` - YAML syntax failure
- `EmptyDocument { source: String }` - empty YAML stream or stream where every document is `BadValue`
- `InvalidYamlStructure { source: String, index: usize, found: String }` - merge-time failure when any document (zero-based `index`) is not a mapping

### Multi-document parsing and merging

- `parse_yaml_content(source, content)` preserves every document in a multi-document stream and returns `SettingsError::YamlParseError` on syntax failure.
- `merge_yaml_documents(source, docs)` requires every document to be a `Yaml::Hash`, merges nested mappings recursively, replaces sequences/scalars/type-conflict values with the later document's value, and returns `SettingsError::EmptyDocument` or `SettingsError::InvalidYamlStructure` on invalid input.

### `YamlOperations`

`YamlOperations` is a zero-sized stateless handle (`Debug`, `Clone`, `Copy`, `Default`) for single-document in-memory parsing, serialization, and dot-path access. It performs no filesystem I/O and holds no process-global cache.

Construction:

- `YamlOperations::new()` / `YamlOperations::default()`

Parsing and serialization:

- `parse_yaml(&self, content: &str) -> Result<Yaml, YamlError>` - parses a YAML string and returns the first document (`EmptyDocument` if none)
- `dump_yaml(&self, yaml: &Yaml) -> Result<String, YamlError>` - serializes a `Yaml` value to a YAML string

Nested dot-path access:

- `get_setting(&self, yaml: &Yaml, key_path: &str) -> Option<Yaml>`
- `set_setting(&self, yaml: &Yaml, key_path: &str, value: Yaml) -> Result<Yaml, YamlError>`
- `set_settings_batch(&self, yaml: &Yaml, settings: &[(&str, Yaml)]) -> Result<Yaml, YamlError>`

Typed extraction helpers:

- `get_string_value(&self, data: &Yaml, key_path: &str, default: &str) -> String`
- `get_vec_value(&self, data: &Yaml, key_path: &str) -> Vec<String>`
- `get_hashmap_value(&self, data: &Yaml, key_path: &str) -> HashMap<String, String>`

Behavior worth knowing:

- `parse_yaml()` always returns only the first YAML document from multi-document input (unlike `parse_yaml_content`, which preserves all documents).
- Dot-path traversal only walks `Yaml::Hash` nodes; array indexing is not supported.
- `get_setting()` clones and returns the final `Yaml` value.
- `set_setting()` creates missing intermediate hashes and replaces a non-hash intermediate node with a new hash to complete the requested path. Empty or whitespace-only paths return `YamlError::InvalidKeyPath`.
- Typed extraction helpers are intentionally lossy: they return defaults or silently skip non-string items and type mismatches instead of raising errors.

### `YamlError`

Variants:

- `ParseError(String)` - YAML parsing failure
- `SerializeError(String)` - YAML serialization failure
- `EmptyDocument` - input contained no YAML documents
- `InvalidKeyPath(String)` - empty or invalid dot-path in `set_setting` / `set_settings_batch`

### Schema compatibility

- `SchemaVersion { major, minor }` parses from a strict `"MAJOR.MINOR"` string (`FromStr`) and displays the same way; ordering is major-then-minor
- `SchemaParseError`: `MissingSeparator`, `TooManyComponents`, `EmptyComponent`, `NonDigitComponent`, `ComponentOverflow`
- `extract_schema_version(doc)` reads the root `"schema_version"` key. A missing or null key is `YamlSchemaError::Missing`; an unquoted number, an integer, or another non-string value is `YamlSchemaError::Malformed`. `YamlSchemaError::with_file(label)` attaches a file label to `Malformed` and leaves `Missing` unchanged.
- `SchemaCompat::new(accepted_major, minimum_minor)` describes what a client accepts; `schema_compat_check(&version, &compat)` returns `Compatibility::Compatible`, `IncompatibleMajor { file_major, client_accepted_major }`, or `IncompatibleMinor { file_minor, client_minimum_minor }`.

Per-file schema ranges (which CLASSIC file accepts which range) are domain policy owned by [`classic-config-core`](classic-config-core.md#client-schema-ranges).

### C++ bridge surface

`classic_shared_core::yaml` and `classic_shared_core::path_core` are Rust-only. The CXX bridge exposes only `classic::runtime` (`init_runtime`, `shutdown_runtime`) and `classic::shared` (`GameId`, `game_id_as_str`). See [`cxx-bridge-policy.md`](cxx-bridge-policy.md).

---

## Shared Runtime And Async Flow

This crate is the foundation for the repo's ONE RUNTIME RULE:

1. A caller calls `classic_shared_core::get_runtime()`.
2. The crate-private `LazyLock<Runtime>` initializes on first use with a multi-threaded Tokio builder (`enable_io`, `enable_time`, worker threads = `available_parallelism()` or `4`, thread name `"tokio-worker"`).
3. Higher-level crates do one of three things with that runtime:
   - `block_on(...)` from sync CXX bridge / CLI / test entry points
   - `spawn(...)` or `spawn_blocking(...)` from already-running Rust / UI code
   - `handle().clone()` for task handoff patterns
4. Async business-logic crates such as `classic-config-core`, `classic-file-io-core`, `classic-database-core`, `classic-update-core`, and `classic-scanlog-core` run on that shared runtime instead of creating their own.

In-repo examples:

- [`cpp-bindings/classic-cpp-bridge/src/runtime.rs`](../../cpp-bindings/classic-cpp-bridge/src/runtime.rs) and `runtime_support::block_on(...)` drive async Rust on the shared runtime
- [`ui-applications/classic-tui/src/app.rs`](../../ui-applications/classic-tui/src/app.rs) uses `get_runtime().spawn(...)`

---

## Error Handling Model

`classic-shared-core` does not define a catch-all workspace error enum (`ClassicError` retired under ADR-0028). Instead, each domain owns its own focused typed error:

- `path_core::PathError` and `path_core::CacheRootUnavailable` for minimal path and OS cache-root primitives
- `yaml::SettingsError`, `yaml::YamlError`, `yaml::SchemaParseError`, and `yaml::YamlSchemaError` for in-memory YAML parsing, serialization, dot-path access, and schema compatibility
- Higher-level crates define their own domain errors (`ConfigError` / `YamlInstallError`, `FileIOError`, `BackupError`, `FormIdValueLookupError`, `UpdateError`, `AnalyzerError`, `LogCollectionError`, etc.)

---

## Feature Flags

From [`foundation/classic-shared-core/Cargo.toml`](../../foundation/classic-shared-core/Cargo.toml):

- `default = []` - no optional dependencies enabled
- `dhat-heap = ["dep:dhat"]` - enables optional `dhat` solely for heap profiling in `benches/yaml_benchmarks.rs` (`scripts/profile/run_dhat.ps1 -Crate classic-shared-core -Bench -BenchTarget yaml_benchmarks`). The library itself never references `dhat`.

---

## Direct Dependencies And Boundary Guard

Normal `[dependencies]` are pinned by `foundation/classic-shared-core/tests/dependency_boundary.rs` to strictly:

- `tokio` - single shared multi-threaded Tokio runtime
- `thiserror` - derive macros for `PathError`, `CacheRootUnavailable`, `YamlError`, and schema errors
- `serde` - `Serialize` / `Deserialize` derives on `GameId`
- `yaml-rust2` - pure-Rust YAML 1.2 parsing, emission, and the re-exported `yaml::Yaml` value type
- `dhat` (optional, behind `dhat-heap` for `yaml_benchmarks` only)

Related CLASSIC crates:

- [`classic-config-core`](../../business-logic/classic-config-core), [`classic-user-settings-core`](../../business-logic/classic-user-settings-core), [`classic-version-registry-core`](../../business-logic/classic-version-registry-core), [`classic-update-core`](../../business-logic/classic-update-core), [`classic-scangame-core`](../../business-logic/classic-scangame-core), [`classic-scanlog-core`](../../business-logic/classic-scanlog-core) - consume `GameId`, `path_core`, and/or stateless `yaml`
- [`classic-database-core`](../../business-logic/classic-database-core) - depends on `classic-shared-core` only in `[dev-dependencies]` (for unit tests and Criterion benchmarks)
- [`classic-cpp-bridge`](../../cpp-bindings/classic-cpp-bridge), [`ui-applications/classic-tui`](../../ui-applications/classic-tui), [`ui-applications/classic-iced`](../../ui-applications/classic-iced) - drive async Rust through `get_runtime()` and share `GameId`

---

## Retired Surface (ADR-0028)

Under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md), the following former modules, types, and features were removed from `classic-shared-core` and locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`):

- `performance_core` (`PerformanceMetrics`, `Timer`, `TimingError`, etc.) — retired with zero production callers
- `strings_core` (`StringProcessor`, `StringOperation`) — retired with zero callers
- `errors` (`ClassicError`, `ClassicResult`, `IntoClassicError`, `classic_error!`) — retired with zero external callers
- public `RuntimeConfig` — retired; default builder parameters are inlined inside `RUNTIME`
- `path_core::PathHandler`, `PathResult`, `PathError::{NotAFile, PermissionDenied}`, and 13 zero-caller validation/permission/drive/read-only helpers — retired
- `yaml` file cache (`file_cache`, `GLOBAL_YAML_CACHE`, `YamlOperations::load_yaml_file`, `invalidate_yaml_cache_entry`, `yaml_cache_stats`, `reset_yaml_cache_stats`, `clear_global_yaml_cache`), sync/async file loaders (`load_yaml_*`), `merge_keys`, `yaml::validators`, `SettingsSource`, `yaml::Result`, and public `SCHEMA_VERSION_KEY` — retired
- `version` and `version::pe_version` (plus the `test-support` feature flag) — `extract_pe_version` (with `#[cfg(test)] versioned_pe_bytes`) and loose `parse_version` relocated as `pub(crate)` internals inside [`classic-scangame-core`](classic-scangame-core.md), their sole consumer; the remaining zero-caller regex/version helpers retired

---

## Usage Examples

### Run async work on the shared runtime

```rust
use classic_shared_core::get_runtime;

let contents = get_runtime().block_on(async {
    tokio::fs::read_to_string("CLASSIC Settings.yaml").await
})?;

println!("Loaded {} bytes", contents.len());
# Ok::<(), std::io::Error>(())
```

### Parse and merge in-memory YAML

```rust
use classic_shared_core::yaml::{YamlOperations, merge_yaml_documents, parse_yaml_content};

let docs = parse_yaml_content("inline", "section:\n  key: value\n")?;
let merged = merge_yaml_documents("inline", &docs)?;

let ops = YamlOperations::new();
assert_eq!(ops.get_string_value(&merged, "section.key", ""), "value");
# Ok::<(), classic_shared_core::yaml::SettingsError>(())
```

---

## Contributor Notes

- `get_runtime()` is the sole public runtime entry point; `RUNTIME` itself is crate-private.
- `path_core` and `yaml` are public modules, not root-level re-exports.
- Keep `classic-shared-core` strictly stateless and free of domain policy or process-global caches.

If you extend this crate, update this document and verify `tests/dependency_boundary.rs` when you change:

- root-level exports in `src/lib.rs`
- the shared runtime contract or initialization behavior
- `path_core` primitives, `PathError` variants, or OS cache-root resolution
- `yaml` parsing, merging, `YamlOperations`, `SettingsError`, `YamlError`, or `schema_version` compatibility
- feature flags or direct dependencies in `Cargo.toml`
