# `classic-version-registry-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-version-registry-core/`](../../business-logic/classic-version-registry-core).

Crate metadata:

- Crate: `classic-version-registry-core`
- Description: `Pure Rust version registry for CLASSIC - game version detection and matching`

This crate is the Rust-side source of truth for known game versions, version matching, and per-version metadata such as Address Library, XSE, and crashgen compatibility data.

Every registry snapshot sits behind a `VersionRegistryScope` handle. The unscoped accessors read one process default scope, which is what Rust and CXX callers have always observed; a caller that needs isolation selects its own scope (see [Version Registry Scopes](#version-registry-scopes)).

It is a pure Rust business-logic crate. It does not own a UI surface, FFI layer, or Tokio runtime.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this crate when you need to:

- look up known game versions by ID, exact version, or short name
- keep an independent, lazily taken registry snapshot per caller-selected scope
- match a detected game version to the nearest supported registry entry
- distinguish non-VR and VR version families
- retrieve per-version metadata used by higher layers, including Address Library, XSE, and crashgen data
- access registry-backed defaults that downstream crates use for OG/NG/AE/VR selection and metadata fallback

Do not use this crate for:

- loading arbitrary user config or scanlog YAML datasets
- performing crash-log analysis
- owning or creating a Tokio runtime
- exposing binding-specific wrapper types

Those concerns live in related crates such as [`classic-config-core`](../../business-logic/classic-config-core), [`classic-scanlog-core`](../../business-logic/classic-scanlog-core), and [`classic-cpp-bridge`](../../cpp-bindings/classic-cpp-bridge).

---

## API Map

This crate does not expose its modules directly. `lib.rs` re-exports the public surface.

## Core registry API

- `VersionRegistry` - one immutable registry snapshot for lookup, filtering, and matching
- `VersionRegistryScope` - opaque handle to one lazily taken snapshot; `default_scope()` backs the unscoped accessor
- `get_version_registry()` - convenience accessor for the process default scope's snapshot

## Version and matching types

- `Fallout4Version` - contributor-facing Fallout 4 version-family enum backed by Version Registry lookups
- `GameVersion` - 4-component game version type used throughout the crate
- `VersionMatcher` - explicit matcher wrapper over a `VersionRegistry`
- `MatchResult` - result payload for a version match attempt
- `MatchConfidence` - `Exact`, `Range`, `Nearest`, `Default`, or `Unknown`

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

## `Fallout4Version`

`Fallout4Version` is the crate's contributor-facing enum for Fallout 4 release families.

Variants:

- `Original`
- `NextGen`
- `AnniversaryEdition`
- `Vr`

Important methods and traits:

- `registry_id() -> &'static str`
- `version_info_in(&VersionRegistry) -> Option<&VersionInfo>`
- `is_vr() -> bool`
- `is_standard() -> bool`
- `exe_name() -> &'static str`
- `docs_folder_name() -> &'static str`
- `steam_app_id() -> u32`
- `game_version() -> GameVersion`
- `game_version_in(&VersionRegistry) -> GameVersion`
- `xse_acronym() -> &'static str`
- `xse_acronym_in(&VersionRegistry) -> &'static str`
- `display_name() -> &'static str`
- `display_name_in(&VersionRegistry) -> &'static str`
- `short_name() -> &'static str`
- `as_str() -> &'static str`
- `all() -> [Fallout4Version; 4]`
- `Serialize`, `Deserialize`, `Default`, `Display`, `FromStr`, `Clone`, `Copy`, `Hash`

Behavior worth knowing:

- each `*_in(registry)` method answers from the caller's snapshot (for example `scope.registry()`) and borrows from it; the unscoped form is the same method applied to the default snapshot
- `game_version()` depends on a registry entry being available (falling back to `0.0.0.0` when absent)
- `exe_name()`, `docs_folder_name()`, and `steam_app_id()` are still convenience mappings derived from VR/non-VR status rather than registry YAML
- `FromStr` accepts the contributor-facing aliases `og`, `ng`, `ae`, `vr`, `auto`, and the documented version-string shortcuts

## `GameVersion`

`GameVersion` is the crate's basic version type.

Fields:

- `major`, `minor`, `patch`, `build`

Important methods and traits:

- `GameVersion::new(major, minor, patch, build)`
- `GameVersion::parse(s) -> Result<GameVersion, VersionRegistryError>`
- `semantic_distance(&self, other) -> u64`
- `same_major(&self, other) -> bool`
- `Display`, `FromStr`, `Ord`, `Hash`, `Default`

Behavior worth knowing:

- `parse()` accepts either `major.minor.patch` or `major.minor.patch.build`; 3-part input gets `build = 0`
- `Display` always formats back to 4 parts
- `semantic_distance()` ignores build differences and weights major/minor/patch as `1_000_000 / 1_000 / 1`

## `VersionInfo`

`VersionInfo` is the main metadata container returned by registry lookups.

Important fields include:

- identity and versioning: `id`, `game`, `is_vr`, `version`, `display_name`, `short_name`
- integration metadata: `docs_name`, `steam_id`, `address_library`, `xse`, `exe_hash`
- matching metadata: `compatible_range`, `priority`, `deprecated`
- crashgen metadata: `crashgen_versions`

Important methods:

- `version_string() -> String`
- `is_compatible_with(detected) -> bool`
- `get_crashgen_version_strings() -> Vec<&str>` returns non-`exact_match` crashgen versions
  suitable for floor-based validation
- `get_crashgen_for_version(crashgen_version) -> Option<&CrashgenConfig>`
- `get_compatible_crashgens(game_version) -> Vec<&CrashgenConfig>`

Contributor notes:

- `is_compatible_with()` uses `compatible_range` when present, otherwise exact version equality
- crashgen compatibility is finer-grained than version compatibility because each `CrashgenConfig` may also carry its own `compatible_range`
- crashgen entries marked `exact_match` remain available through `VersionInfo.crashgen_versions`,
  `VersionInfo::get_crashgen_for_version()`, and `VersionRegistry::get_crashgen_versions()`, but
  are excluded from `get_crashgen_version_strings()` so legacy exception builds do not lower
  validation floors

## `VersionRegistry`

`VersionRegistry` is the main contributor-facing integration point.

Important lookup methods:

- `get_by_id(id) -> Option<&VersionInfo>`
- `get_by_version(version) -> Option<&VersionInfo>`
- `get_by_short_name(short_name) -> Option<&VersionInfo>`

Important filtering methods:

- `get_all() -> Vec<&VersionInfo>`
- `get_all_for_game(game, is_vr) -> Vec<&VersionInfo>`

Important matching/helpers:

- `match_version(detected, game, is_vr) -> MatchResult`
- `unknown_version_handling() -> &UnknownVersionHandling`

Crashgen-specific helpers:

- `get_crashgen_versions(id) -> Vec<&CrashgenConfig>`
- `get_crashgen_version_strings(id) -> Vec<&str>` returns non-`exact_match` crashgen versions
  suitable for floor-based validation
- `get_crashgen_for_version(id, crashgen_version) -> Option<&CrashgenConfig>`

Behavior worth knowing from the source:

- every snapshot is taken lazily, on the first `VersionRegistryScope::registry()` call for its scope; `get_version_registry()` reads the process default scope
- initialization tries runtime YAML first, then falls back to the embedded copy of `CLASSIC Main.yaml`
- `get_all()` and `get_all_for_game()` sort by `priority` descending
- `get_by_short_name()` compares `short_name` exactly; it is not case-insensitive

## Version Registry Scopes

`VersionRegistryScope` is an opaque, `Send + Sync + 'static` handle to one registry snapshot.

- `VersionRegistryScope::default_scope()` - the process default scope behind `get_version_registry()`
- `VersionRegistryScope::new_isolated()` - a scope whose snapshot is shared with no other scope
- `registry(&self) -> &VersionRegistry` - the scope's snapshot, taken now if this is the first use
- `Clone` shares the snapshot; `==` is true exactly when two handles name the same snapshot

Snapshot rules:

- **Lazy.** Creating a handle loads nothing. The first `registry()` call searches the relative `CLASSIC Main.yaml` locations against the working directory at that moment, then falls back to the embedded YAML.
- **Stable.** After the first use the snapshot is immutable: later working-directory or file changes never reload it, and there is no reset operation.
- **Isolated.** A scope never reads another scope's snapshot, including the default one. The snapshot load reads and parses `CLASSIC Main.yaml` directly rather than through the shared path/mtime YAML-file cache: a scope loads its file once, so that cache would save nothing, and going through it would add entries to and move the counters of the YAML cache scope another owner uses, and could hand a scope first used from one root another root's cached parse of the same relative path.
- **Explicit.** Nothing selects a scope through thread-local or ambient state. Callers hold a handle and pass it, or move it into async or blocking work, which keeps naming the same snapshot on any worker thread.

Scoped entry points in downstream owners take either a snapshot (`&VersionRegistry`, the `*_in` helpers) for pure lookups or a `&VersionRegistryScope` for workflows, so a workflow that never needs registry data never takes the snapshot:

- [`classic-config-core`](classic-config-core.md): `resolve_registry_version_info_in()`, `YamlDataCore::from_yaml_content_in_version_registry_scope()`, `load_installed_yaml_data_in_version_registry_scope()`, `load_explicit_yaml_data_in_version_registry_scope()`
- [`classic-xse-core`](classic-xse-core.md): `resolve_xse_folder_from_game_local_facts_in_version_registry_scope()`
- [`classic-scangame-core`](classic-scangame-core.md): `resolve_xse_folder_for_scan_in_version_registry_scope()`, `AddressLibInfo::*_in()`, `XseChecker::with_version_registry_scope()`, `GameSetupIntake::run_in_scopes()`, `GameScanOrchestrator::with_version_registry_scope()`
- [`classic-scanlog-core`](classic-scanlog-core.md): `PluginAnalyzer::with_version_registry_scope()`, `scan_run::contract::execute_in_version_registry_scope()`, `scan_run::contract::execute_in_scopes()`

Rust and CXX callers keep using the unscoped paths and therefore the default scope. A caller that holds its own isolated scope and passes it at entry or object construction keeps the snapshot of its own first use. (The retired Python facades were the callers this was built for after they merged into one native library in #259; see ADR-0010.)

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

The source-visible flow is:

1. Call `get_version_registry()` (the default scope), or `registry()` on a `VersionRegistryScope`.
2. On that scope's first use, it tries to load `CLASSIC Main.yaml` from one of these paths, resolved against the current working directory:
   - `CLASSIC Data/databases/CLASSIC Main.yaml`
   - `databases/CLASSIC Main.yaml`
   - `CLASSIC Main.yaml`
3. If loading succeeds, it reads `Version_Registry.versions` and optionally `Version_Registry.unknown_version_handling`.
4. If runtime YAML loading fails or no valid entries are parsed, the crate parses the checked-in `CLASSIC Data/databases/CLASSIC Main.yaml` embedded at compile time.
5. Matching then proceeds in this order:
   - exact version lookup
   - `compatible_range` match
   - nearest same-major match by `semantic_distance()`
   - default fallback to the highest-priority version for that game/mode
   - `Unknown` if nothing matches

One important integration detail: downstream crates use this registry as the source of OG/NG/AE/VR metadata selection. In current scanlog flow, `ConfigLayout` is no longer the OG/VR selector; scanlog treats it as a coarse valid/invalid gate while version-family selection is resolved earlier from Version Registry-backed config building.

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

Fallback rules visible in source:

- invalid or missing `compatible_range` values are ignored with `.ok()` rather than failing the whole entry
- structured crashgen entries without `version` are skipped
- invalid runtime YAML causes a scope's first use to take the embedded `CLASSIC Main.yaml` fallback
- if runtime YAML omits `Version_Registry.unknown_version_handling`, the embedded `CLASSIC Main.yaml` fallback supplies that section
- if the embedded `CLASSIC Main.yaml` fallback is invalid or omits required registry sections, initialization fails fast because the checked-in source-of-truth file no longer matches the parser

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
- public registry access through `get_version_registry()` does not expose runtime YAML initialization failure because it falls back to embedded YAML
- runtime YAML parsing failures matter mainly to internal initialization logic and tests; production callers usually observe embedded fallback behavior instead of an error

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

- [`classic-shared-core`](classic-shared-core.md#generic-yaml-yaml) - YAML loading and extraction (`YamlOperations`) used during registry initialization (historical note: formerly reached through `classic-settings-core`, which absorbed the former `classic-yaml-core` crate in v9.1.0 Phase 1 and retired in issue #257)
- [`classic-config-core`](../../business-logic/classic-config-core) - resolves registry-backed version metadata for config building and fallback values
- [`classic-scanlog-core`](../../business-logic/classic-scanlog-core) - consumes registry-backed version data when building analysis configuration
- [`classic-cpp-bridge`](../../cpp-bindings/classic-cpp-bridge) - exposes registry lookups to C++ frontends

In practice, this crate sits upstream of config-building and scanlog-analysis decisions.

---

## Usage Example

This example follows the real public API and mirrors the crate docs.

```rust
use classic_version_registry_core::{GameVersion, get_version_registry};

let registry = get_version_registry();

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

## Contributor Notes And Known Limits

- The public API is entirely re-export based; adding or removing re-exports in `src/lib.rs` changes the crate surface.
- YAML loading functions such as `load_from_yaml()` and YAML parsing helpers in `registry.rs` are internal, not public extension points.
- The embedded fallback is Fallout 4-specific today because `CLASSIC Main.yaml` currently owns Fallout 4 registry data, even though some APIs are named generically by `game`.
- `unknown_version_handling.defaults` is used by downstream config code, but the core matcher itself does not currently honor `strategy` or `log_level` as behavioral switches.
- A scope's snapshot depends on the working directory at its first use. Callers that need a predictable snapshot should take it (call `registry()`) while the intended root is current.

If you extend this crate, update this document when you change:

- re-exports in `src/lib.rs`
- the scope snapshot rules
- version matching order or priority rules
- YAML schema expectations for `Version_Registry`
- embedded fallback behavior or unknown-version defaults
- the relationship between Version Registry, config building, and scanlog OG/VR selection
