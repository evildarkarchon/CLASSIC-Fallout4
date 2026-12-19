# `classic-version-registry-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-version-registry-core/`](../../business-logic/classic-version-registry-core).

Crate metadata:

- Crate: `classic-version-registry-core`
- Description: `Pure Rust version registry for CLASSIC - game version detection and matching`

This crate is the Rust-side source of truth for known game versions, version matching, canonical game/mode and executable-name resolution, pure-Rust 3-/4-part Crash Log header version parsing, Crashgen floor/exception evaluation, and per-version metadata such as Address Library, XSE, and crashgen compatibility data ([ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md)).

There is no process-global CWD-probing singleton (`get_version_registry()` retired under ADR-0023). Callers construct immutable `VersionRegistry` snapshots directly from parsed Main YAML Data via `VersionRegistry::from_parsed_yaml(&yaml)` (owned by `InstalledYamlDataSnapshot`, `ExplicitYamlDataSnapshot`, and `InstalledVersionRegistry` in `classic-config-core`), or explicitly opt into compile-time defaults via `VersionRegistry::embedded()` / `VersionRegistry::embedded_arc()` when no Installation Root exists or as a fail-soft fallback.

It is a pure Rust business-logic crate. It does not own a UI surface, FFI layer, or Tokio runtime.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this crate when you need to:

- parse and strictly validate `Version_Registry` sections from already-parsed Main YAML Data (`VersionRegistry::from_parsed_yaml`)
- access compile-time embedded defaults explicitly when no Installation Root exists (`VersionRegistry::embedded`, `VersionRegistry::embedded_arc`)
- normalize game keys and `GameId` values (`Fallout4VR` → `"Fallout4"` + VR mode) and resolve version metadata or expected executable filenames (`resolve_version_info`, `resolve_executable_name`)
- look up known game versions by ID, exact version, or short name, or match a detected game version (including loose 3-/4-part Crash Log header versions via `GameVersion::parse_from_text` and `resolve_compatible_short_name`)
- evaluate Crashgen version headers against configured floors and `exact_match` exceptions (`CrashgenVersion`, `CrashgenVersionStatus`, `CrashgenVersionQuery`, `check_crashgen_version`)
- retrieve per-version metadata used by higher layers, including Address Library, XSE, and crashgen data

Do not use this crate for:

- loading arbitrary user config or scanlog YAML datasets
- performing crash-log analysis
- owning or creating a Tokio runtime
- exposing CXX-bridge-specific wrapper types

Those concerns live in related crates such as [`classic-config-core`](../../business-logic/classic-config-core), [`classic-scanlog-core`](../../business-logic/classic-scanlog-core), and [`classic-cpp-bridge`](../../cpp-bindings/classic-cpp-bridge).

---

## API Map

This crate does not expose its modules directly. `lib.rs` re-exports the public surface.

## Core registry API

- `VersionRegistry` - immutable registry snapshot constructed from parsed Main YAML (`from_parsed_yaml`) or compile-time embedded defaults (`embedded`, `embedded_arc`)

## Version, matching, and Crashgen types

- `GameVersion` - 4-component game version type used throughout the crate (strict `parse`, loose 3-/4-part `parse_from_text`, and `to_compact_string`)
- `VersionMatcher` - explicit matcher wrapper over a `VersionRegistry`
- `MatchResult` - result payload for a version match attempt
- `MatchConfidence` - `Exact`, `Range`, `Nearest`, `Default`, or `Unknown`
- `CrashgenVersion` - pure-Rust 3-part Crashgen version (`major.minor.patch`) with `parse`, `parse_or_default`, `to_tuple`, and `check_version_status_with_exceptions`
- `CrashgenVersionStatus` - `Valid`, `Outdated`, or `NoSupportedVersion`
- `CrashgenVersionQuery<'a>` - borrowed query parameters for `VersionRegistry::check_crashgen_version`

## Metadata models

- `VersionInfo` - complete metadata for one known game version
- `AddressLibraryConfig` and `AddressLibFormat` - Address Library metadata
- `XseConfig` - Script Extender metadata and optional script hashes
- `CrashgenConfig` - per-crashgen compatibility/config metadata
- `CompatibleRange` - inclusive version range used by version and crashgen matching
- `UnknownVersionHandling`, `UnknownVersionStrategy`, `LogLevel` - parsed registry config for unknown-version policy metadata

## Error type

- `VersionRegistryError` - typed error enum used by parsing/loading internals and `GameVersion::parse()`

---

## Public API Surface

## `GameVersion`

`GameVersion` is the crate's basic version type.

Fields:

- `major`, `minor`, `patch`, `build`

Important methods and traits:

- `GameVersion::new(major, minor, patch, build)`
- `GameVersion::parse(s) -> Result<GameVersion, VersionRegistryError>`
- `GameVersion::parse_from_text(text) -> Option<GameVersion>` - pure-Rust loose extractor for 3- or 4-part game versions embedded in Crash Log header lines (e.g., `"Fallout 4 v1.10.163"`, `"Fallout 4 v1.11.191.1"`, `"Fallout 4 VR v1.2.72"`), preserving the 4th `build` component when present, defaulting to `0` for 3-part versions, and rejecting `0.0.0.0`
- `to_compact_string(&self) -> String` - formats as `major.minor.patch` when `build == 0`, or `major.minor.patch.build` otherwise
- `semantic_distance(&self, other) -> u64`
- `same_major(&self, other) -> bool`
- `Display`, `FromStr`, `Ord`, `Hash`, `Default`

Behavior worth knowing:

- `parse()` accepts either `major.minor.patch` or `major.minor.patch.build`; 3-part input gets `build = 0`
- `Display` always formats back to 4 parts; use `to_compact_string()` when 3-part display is needed for `build == 0`
- `semantic_distance()` ignores build differences and weights major/minor/patch as `1_000_000 / 1_000 / 1`

## `CrashgenVersion` and `CrashgenVersionStatus`

Pure-Rust Crashgen version parsing and floor/exception status evaluation (zero `regex` dependency; moved here from `classic-scanlog-core` under ADR-0023):

- `CrashgenVersion { major: u64, minor: u64, patch: u64 }`
  - `CrashgenVersion::new(major, minor, patch)`
  - `CrashgenVersion::parse(version_str) -> Option<CrashgenVersion>` - parses 2- or 3-part versions with optional `v`/`V` prefix and product headers such as `"Buffout 4 v1.30.2"` or `"Addictol v1.3.1 Feb 16 2026 08:02:06"`
  - `CrashgenVersion::parse_or_default(version_str) -> CrashgenVersion`
  - `to_tuple(&self) -> (u32, u32, u32)`
  - `check_version_status_with_exceptions(&self, floors: &[Self], exceptions: &[Self]) -> CrashgenVersionStatus`
- `CrashgenVersionStatus`: `Valid`, `Outdated`, `NoSupportedVersion`

## `VersionInfo`

`VersionInfo` is the main metadata container returned by registry lookups.

Important fields include:

- identity and versioning: `id`, `game`, `is_vr`, `version`, `display_name`, `short_name`
- integration metadata: `docs_name`, `steam_id`, `address_library`, `xse`, `exe_hash`
- matching metadata: `compatible_range`, `priority`, `deprecated`
- crashgen metadata: `crashgen_versions`

Important methods:

- `version_string() -> String`
- `executable_name() -> Option<String>` - derives `<docs_name>.exe` from the trimmed `docs_name`, or `None` when blank
- `is_compatible_with(detected) -> bool`
- `get_crashgen_version_strings() -> Vec<&str>` returns non-`exact_match` crashgen versions
  suitable for floor-based validation
- `get_crashgen_for_version(crashgen_version) -> Option<&CrashgenConfig>`
- `get_compatible_crashgens(game_version) -> Vec<&CrashgenConfig>`
- `infer_crashgen_name(crashgen_version_str) -> Option<&str>` - infers the matching Crashgen product name from a header string (e.g., `"Buffout 4"`, `"Addictol"`)
- `crashgen_configs_for_name(crashgen_name) -> Vec<&CrashgenConfig>` - filters configured Crashgen entries for one product name
- `partition_crashgen_versions(crashgen_name) -> (Vec<CrashgenVersion>, Vec<CrashgenVersion>)` - splits floor versions from `exact_match` exceptions
- `check_crashgen_version(crashgen_version_str, crashgen_name, fallback_crashgen_name) -> (CrashgenVersion, CrashgenVersionStatus)` - evaluates a detected Crashgen header against this game version's floors and `exact_match` exceptions

Contributor notes:

- `is_compatible_with()` uses `compatible_range` when present, otherwise exact version equality
- crashgen compatibility is finer-grained than version compatibility because each `CrashgenConfig` may also carry its own `compatible_range`
- crashgen entries marked `exact_match` remain available through `VersionInfo.crashgen_versions`,
  `VersionInfo::get_crashgen_for_version()`, and `VersionRegistry::get_crashgen_versions()`, but
  are excluded from `get_crashgen_version_strings()` so legacy exception builds do not lower
  validation floors

## `VersionRegistry`

`VersionRegistry` (`#[derive(Debug)]`) is the main contributor-facing integration point.

Construction and embedded access:

- `VersionRegistry::from_parsed_yaml(yaml: &yaml_rust2::Yaml) -> Result<Option<Self>, VersionRegistryError>` - returns `Ok(None)` when the top-level `Version_Registry` key is absent, or strictly validates and builds a registry snapshot when present
- `VersionRegistry::embedded() -> &'static Self` - compile-time embedded `CLASSIC Main.yaml` defaults (never reads from disk or CWD)
- `VersionRegistry::embedded_arc() -> Arc<Self>` - cheap `Arc` clone sharing the same compile-time embedded snapshot as `embedded()`

Important lookup and filtering methods:

- `get_by_id(id) -> Option<&VersionInfo>`
- `get_by_version(version) -> Option<&VersionInfo>`
- `get_by_short_name(short_name) -> Option<&VersionInfo>`
- `get_all() -> Vec<&VersionInfo>`
- `get_all_for_game(game, is_vr) -> Vec<&VersionInfo>`

Canonical resolution and matching helpers:

- `VersionRegistry::normalize_game_key(game: &str) -> (&str, bool)` - normalizes `"Fallout4VR"` / `"Fallout 4 VR"` to `("Fallout4", true)` and `"Fallout4"` / `"Fallout 4"` to `("Fallout4", false)`
- `VersionRegistry::normalize_game_id(game_id: GameId) -> (&'static str, bool)` - maps `GameId::Fallout4VR` to `("Fallout4", true)`
- `resolve_version_info(main_root_name, selected_game_version) -> Option<&VersionInfo>` - resolves edition aliases (`Original`/`OG`, `NextGen`/`NG`, `AnniversaryEdition`/`AE`, `VR`), custom `short_name`/`id`, explicit version strings, and `auto`/blank defaults (including `"Fallout4VR"` + `"auto"` → `FO4_VR`, while explicit non-VR overrides like `("Fallout4VR", "Original")` resolve to `FO4_OG`)
- `resolve_executable_name(game_id, selected_version) -> String` - resolves `<docs_name>.exe` from `resolve_version_info`, falling back to `game_id.exe_name()`
- `resolve_compatible_short_name(game, detected) -> Option<&str>` - normalizes `game` and finds the highest-priority compatible entry's `short_name`
- `match_version(detected, game, is_vr) -> MatchResult`
- `unknown_version_handling() -> &UnknownVersionHandling`

Crashgen-specific helpers:

- `get_crashgen_versions(id) -> Vec<&CrashgenConfig>`
- `get_crashgen_version_strings(id) -> Vec<&str>` returns non-`exact_match` crashgen versions
  suitable for floor-based validation
- `get_crashgen_for_version(id, crashgen_version) -> Option<&CrashgenConfig>`
- `check_crashgen_version(&CrashgenVersionQuery<'_>) -> (CrashgenVersion, CrashgenVersionStatus)` - normalizes `query.game`, matches `query.detected_game_version`, and delegates to `VersionInfo::check_crashgen_version`

Behavior worth knowing from the source:

- `VersionRegistry` performs zero filesystem or current-working-directory probing
- `VersionRegistry::embedded()` / `embedded_arc()` parse the checked-in `CLASSIC Main.yaml` once into a private `OnceLock<Arc<VersionRegistry>>`
- `get_all()` and `get_all_for_game()` sort by `priority` descending
- `get_by_short_name()` compares `short_name` exactly; it is not case-insensitive (use `resolve_version_info()` for case-insensitive alias/short-name resolution)

## `MatchResult` and `MatchConfidence`

`MatchResult` captures the outcome of `match_version()`.

Fields:

- `version_info: Option<VersionInfo>`
- `confidence: MatchConfidence`
- `detected: GameVersion`
- `message: String`

Useful helpers:

- `is_exact()`
- `is_fallback()`
- `should_warn()`
- `is_valid()`

Confidence meanings:

- `Exact` - exact version entry found
- `Range` - version matched an entry's `compatible_range`
- `Nearest` - same-major nearest fallback by semantic distance
- `Default` - highest-priority fallback for the selected game/mode
- `Unknown` - no match found

## Metadata model constructors

The model types expose constructor helpers that are useful in tests, defaults, and future registry builders:

- `AddressLibraryConfig::new(...)`
- `XseConfig::new(...)`
- `XseConfig::with_script_hashes(...)`
- `XseConfig::with_runtime_versions(pairs)` - attaches per-runtime XSE releases, sorted by runtime
- `CompatibleRange::new(...)`

`XseConfig::expected_version_for(runtime: Option<&GameVersion>) -> Option<&str>` resolves the XSE release the registry expects for the installed game runtime. Script extenders ship one release per game runtime, so an entry whose `compatible_range` spans several runtimes lists each one in `runtime_versions`:

- a runtime listed in `runtime_versions` (matched on `major.minor.patch`; build ignored) returns its own release
- an empty `runtime_versions`, or a `None` runtime (the game executable's version was unreadable), returns `compatible_version`
- a runtime missing from a non-empty `runtime_versions` returns `None`. Game Setup Intake reports that as `Unsupported` instead of comparing against another runtime's release
- `CompatibleRange::from_strings(...)`
- `CrashgenConfig::new(...)`
- `CrashgenConfig::with_range(...)`
- `CrashgenConfig::from_version_string(...)`
- `UnknownVersionHandling::new(...)`

---

## Registry Loading And Matching Flow

The source-visible flow under [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md) is:

1. **Snapshot-owned (Installation Root / Explicit YAML Data)**: `classic-config-core` parses Main YAML Data once, validates any present `Version_Registry` section strictly with `VersionRegistry::from_parsed_yaml(&yaml)`, and stores one immutable `Arc<VersionRegistry>` on `InstalledYamlDataSnapshot` and `ExplicitYamlDataSnapshot` (falling back to `VersionRegistry::embedded_arc()` only when `Version_Registry` is omitted from minimal test fixtures).
2. **Main-only Installation Root selector**: outside full scan snapshots, `classic_config_core::load_installed_version_registry(installation_root)` selects Main YAML Data (`Updated → absent-only read-only Previous → Bundled`) requiring a present `Version_Registry` section, and `classic_config_core::load_installed_version_registry_or_embedded(installation_root)` provides the shared fail-soft fallback to `VersionRegistry::embedded_arc()` used by Game Setup Intake, Scan Launch, XSE Folder resolution, and Scan Run setup/discovery.
3. **Stateless embedded callers**: callers with no Installation Root (such as `classic-iced` Settings draft/view executable hints and `classic::path::resolve_fallout4_exe_name`) call `VersionRegistry::embedded()` explicitly.
4. Matching then proceeds in this order:
   - exact version lookup
   - `compatible_range` match
   - nearest same-major match by `semantic_distance()`
   - default fallback to the highest-priority version for that game/mode
   - `Unknown` if nothing matches

One important integration detail: downstream crates use this registry as the source of OG/NG/AE/VR metadata selection. In current scanlog flow, `ConfigLayout` is no longer the OG/VR selector; scanlog treats it as a coarse valid/invalid gate while version-family selection is resolved earlier from the snapshot's `VersionRegistry`.

---

## YAML Shape And Fallback Behavior

The crate's YAML loader is internal, but the expected source shape is visible from `registry.rs`.

Contributor-relevant keys for each `Version_Registry.versions[]` entry include:

- `id`, `game`, `version`, `display_name`, `short_name`, `description`
- `docs_name`, `steam_id`, `priority`, `is_vr`, `deprecated`, `exe_hash`
- `address_library.{filename, format, nexus_url}`
- `xse.{acronym, full_name, compatible_version, loader, file_count, script_hashes}`
- optional `xse.runtime_versions`: a map of quoted game runtime (`"1.11.240"`) to quoted XSE release (`"0.7.9"`). Rows with an unparseable runtime or an empty release are dropped. The key is additive: CLASSIC builds that predate it ignore it and keep reading `compatible_version`, so published YAML stays readable by older releases
- `compatible_range.{min, max}`
- `crashgen_versions`

`crashgen_versions` supports two formats:

- simple strings like `"1.38.1"`
- structured objects with fields such as `version`, `name`, `acronym`, `dll_file`, `description`, `download_url`, optional `compatible_range`, and optional `exact_match`

Strict validation and fallback rules in `VersionRegistry::from_parsed_yaml`:

- when the top-level `Version_Registry` key is **absent**, returns `Ok(None)` so minimal Main YAML fixtures remain valid (and snapshots fall back to `VersionRegistry::embedded_arc()`)
- when `Version_Registry` is **present**, rejects with `VersionRegistryError::InvalidConfig` or `InvalidVersion` if:
  - `Version_Registry` is not a mapping
  - `versions` is missing, empty, or not a sequence
  - any version entry is not a mapping, lacks a non-empty `id` or valid `version`, or duplicates an `id`
  - any present `compatible_range` (on a version entry or structured crashgen entry) is not a mapping, fails parsing, or has `min > max`
  - any present `crashgen_versions` is not a sequence, or any item is neither a non-empty string nor a mapping with a non-empty `version`
  - any present `unknown_version_handling` is not a mapping
- omitted `unknown_version_handling` falls back to `VersionRegistry::embedded()`'s handling; `xse.runtime_versions` remains lenient/additive; optional/null `exe_hash` and omitted optional sections stay accepted; unknown extra keys are ignored for forward compatibility
- if the compile-time embedded `CLASSIC Main.yaml` fallback is invalid or omits required registry sections, `VersionRegistry::embedded()` fails fast because the checked-in source-of-truth file no longer matches the parser

The embedded YAML fallback inherits these notable priorities/defaults from `CLASSIC Main.yaml`:

- `FO4_AE` has the highest non-VR priority and therefore becomes the default non-VR fallback
- `Fallout4 -> FO4_AE` and `Fallout4VR -> FO4_VR` are the YAML-owned unknown-version defaults

---

## Error Handling Model

Public parsing/loading errors use `VersionRegistryError`.

Variants:

- `InvalidVersion(String)`
- `NotFound(String)`
- `YamlError(classic_shared_core::yaml::YamlError)` (the `YamlError` type was relocated from the former ``yaml-core`` into `classic-settings-core` during v9.1.0 Phase 1 and is now owned by `classic_shared_core::yaml`; the `classic_settings_core` path ended when that crate retired in issue #257)
- `InvalidConfig(String)`

What contributors should know:

- `GameVersion::parse()` returns `InvalidVersion` for malformed version strings
- `VersionRegistry::from_parsed_yaml()` surfaces strict validation failures (`InvalidConfig` / `InvalidVersion`), which `classic-config-core` maps to `InvalidRoleData` so malformed **YAML Data Update Channel** releases fall back cleanly from `Updated` to `Bundled`
- `VersionRegistry::embedded()` and `VersionRegistry::embedded_arc()` are infallible after parsing the compile-time checked-in `CLASSIC Main.yaml`

Source-observed limitation:

- `UnknownVersionHandling.strategy` and `log_level` are parsed and exposed, but `VersionMatcher::match_version()` does not currently switch behavior based on those fields; it always uses the built-in exact/range/nearest/default flow

---

## Async And Runtime Notes

This crate is synchronous.

- It does not expose async APIs.
- It does not construct a Tokio runtime.
- Registry initialization uses synchronous YAML loading through [`classic_shared_core::yaml`](classic-shared-core.md#generic-yaml-yaml) (historical note: that surface came from the former `classic-yaml-core` crate by way of the now-retired `classic-settings-core`).
- This fits the repo rule that runtime ownership stays in shared higher layers rather than inside business-logic crates.

Contributor rule: if you extend this crate, keep it runtime-agnostic and compatible with the shared-runtime assumptions used elsewhere in CLASSIC.

---

## Related Crates And Integration Points

- [`classic-shared-core`](classic-shared-core.md#generic-yaml-yaml) - `GameId` and `YamlOperations` used during YAML extraction
- [`classic-config-core`](classic-config-core.md) - validates `Version_Registry` inside `validate_main`, owns `Arc<VersionRegistry>` on `InstalledYamlDataSnapshot` and `ExplicitYamlDataSnapshot`, and exposes `load_installed_version_registry*`
- [`classic-xse-core`](classic-xse-core.md) - consumes `&VersionRegistry` directly in `resolve_xse_*_from_game_local_facts`
- [`classic-scangame-core`](classic-scangame-core.md) and [`classic-scan-launch`](classic-scan-launch.md) - load Installation Root registries via `classic-config-core` (fail-soft to `embedded()`) for Game Setup Intake, XSE resolution, and FCX launch context
- [`classic-scanlog-core`](classic-scanlog-core.md) - threads the snapshot-owned `VersionRegistry` through scan intake, `crash_log_document::parse`, and Crashgen floor/exception checks
- [`classic-cpp-bridge`](classic-cpp-bridge-game-entrypoints.md) and `classic-iced` - call `VersionRegistry::embedded().resolve_executable_name(...)` directly for stateless executable hints

In practice, this crate sits upstream of config-building, game-setup, XSE, launch, and scanlog-analysis decisions.

---

## Usage Example

This example follows the real public API and mirrors the crate docs.

```rust
use classic_version_registry_core::{GameVersion, VersionRegistry};

// Explicit compile-time embedded defaults (or use snapshot.version_registry() in Installation Root flows)
let registry = VersionRegistry::embedded();

let detected = GameVersion::parse("1.10.500.0")?;
let matched = registry.match_version(&detected, "Fallout4", false);

println!("Detected: {}", matched.detected);
println!("Confidence: {:?}", matched.confidence);
println!("Message: {}", matched.message);

if let Some(info) = &matched.version_info {
    println!("Matched ID: {}", info.id);
    println!("Display: {}", info.display_name);

    for crashgen in info.get_compatible_crashgens(Some(&detected)) {
        println!("Crashgen {} -> {}", crashgen.name, crashgen.version);
    }
}

# Ok::<(), classic_version_registry_core::VersionRegistryError>(())
```

On the embedded YAML fallback, `1.10.500.0` resolves to the `FO4_OG` entry as the nearest same-major non-VR match.

---

## Retired Symbols (ADR-0023)

Under [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md) and [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md), the following legacy symbols were deleted outright with no forwarding shims and locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`, enforced by `cargo xtask scan-run-contract`):

- `get_version_registry` (and private CWD-probing `try_load_from_yaml`) — replaced by snapshot-owned `VersionRegistry` and explicit `VersionRegistry::embedded()` / `embedded_arc()`
- `get_default_versions`, `get_default_unknown_handling` (`defaults.rs`) — dead shims removed
- `Fallout4Version` (`fallout4_version.rs`) — replaced by `VersionRegistry::resolve_version_info` and `VersionInfo` metadata

---

## Contributor Notes And Known Limits

- The public API is entirely re-export based; adding or removing re-exports in `src/lib.rs` changes the crate surface.
- The crate performs zero filesystem or CWD I/O; Installation Root selection belongs exclusively in `classic-config-core::installed_yaml_data`.
- The embedded fallback is Fallout 4-specific today because `CLASSIC Main.yaml` currently owns Fallout 4 registry data, even though some APIs are named generically by `game`.
- `unknown_version_handling.defaults` is used by `resolve_version_info()`, but the core `VersionMatcher` itself does not currently honor `strategy` or `log_level` as behavioral switches.

If you extend this crate, update this document when you change:

- re-exports in `src/lib.rs`
- strict validation rules in `VersionRegistry::from_parsed_yaml()`
- version matching, canonical resolution, or Crashgen floor/exception evaluation rules
- YAML schema expectations for `Version_Registry`
- embedded fallback behavior or unknown-version defaults
- the relationship between Version Registry, config snapshots, setup/XSE, and scanlog analysis
