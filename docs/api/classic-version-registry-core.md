# `classic-version-registry-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-version-registry-core/`](../../business-logic/classic-version-registry-core).

Crate metadata:

- Crate: `classic-version-registry-core`
- Description: `Pure Rust version registry for CLASSIC - game version detection and matching`

This crate is the Rust-side source of truth for known game versions, `GameId`-native strict executable matching, VR row identity, cross-edition Address Library lookup, canonical game/mode and executable-name resolution, pure-Rust 3-/4-part Crash Log header version parsing, Crashgen floor/exception evaluation, and per-version metadata such as Address Library, XSE, and crashgen compatibility data ([ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md), [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md)).

There is no process-global CWD-probing singleton (`get_version_registry()` retired under ADR-0023). Callers construct immutable `VersionRegistry` snapshots directly from parsed Main YAML Data via `VersionRegistry::from_parsed_yaml(&yaml)` (owned by `InstalledYamlDataSnapshot`, `ExplicitYamlDataSnapshot`, and `InstalledVersionRegistry` in `classic-config-core`), or explicitly opt into compile-time defaults via `VersionRegistry::embedded()` / `VersionRegistry::embedded_arc()` when no Installation Root exists or as a fail-soft fallback.

It is a pure Rust business-logic crate. It does not own a UI surface, FFI layer, or Tokio runtime.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this crate when you need to:

- parse and strictly validate `Version_Registry` sections from already-parsed Main YAML Data (`VersionRegistry::from_parsed_yaml`)
- access compile-time embedded defaults explicitly when no Installation Root exists (`VersionRegistry::embedded`, `VersionRegistry::embedded_arc`)
- run `GameId`-native Game Setup queries: check whether a game has loaded versions (`has_versions_for_game`), strictly match a game executable by PE version, `compatible_range`, or SHA-256 `exe_hash` (`match_executable`), collect family-scoped Address Library filenames spanning VR and non-VR entries (`address_library_files`), and resolve a row's canonical `GameId` (`VersionInfo::game_id`)
- look up a version by ID (`get_by_id`) or resolve edition metadata, expected executable filenames, and compatible short names (`resolve_version_info`, `resolve_executable_name`, `resolve_compatible_short_name`)
- parse strict 3-/4-part version strings (`GameVersion::parse`) or loose Crash Log header versions (`GameVersion::parse_from_text`)
- evaluate Crashgen version headers against configured floors and `exact_match` exceptions (`CrashgenVersion`, `CrashgenVersionStatus`, `CrashgenVersionQuery`, `check_crashgen_version`)
- retrieve per-version metadata used by higher layers, including Address Library, XSE (`XseConfig::expected_version_for`), and crashgen data

Do not use this crate for:

- loading arbitrary user config or scanlog YAML datasets
- performing crash-log analysis
- owning or creating a Tokio runtime
- exposing CXX-bridge-specific wrapper types

Those concerns live in related crates such as [`classic-config-core`](../../business-logic/classic-config-core), [`classic-scanlog-core`](../../business-logic/classic-scanlog-core), and [`classic-cpp-bridge`](../../cpp-bindings/classic-cpp-bridge).

---

## API Map

This crate does not expose its modules directly. `lib.rs` re-exports the entire public surface.

### Core registry API

- `VersionRegistry` - immutable registry snapshot constructed from parsed Main YAML (`from_parsed_yaml`) or compile-time embedded defaults (`embedded`, `embedded_arc`)

### Version, matching, and Crashgen types

- `GameVersion` - 4-component game version type used throughout the crate (strict `parse`, loose 3-/4-part `parse_from_text`, and `to_compact_string`)
- `ExecutableMatch<'a>` - borrowed strict executable match payload (`version_info: &'a VersionInfo`, `confidence: ExecutableMatchConfidence`) returned by `VersionRegistry::match_executable`
- `ExecutableMatchConfidence` - `Exact` (exact PE version or SHA-256 `exe_hash`) or `Range` (`compatible_range` containment)
- `CrashgenVersion` - pure-Rust 3-part Crashgen version (`major.minor.patch`) with `parse`, `parse_or_default`, `to_tuple`, and `check_version_status_with_exceptions`
- `CrashgenVersionStatus` - `Valid`, `Outdated`, or `NoSupportedVersion`
- `CrashgenVersionQuery<'a>` - borrowed query parameters for `VersionRegistry::check_crashgen_version`

### Metadata models

- `VersionInfo` - complete metadata for one known game version
- `AddressLibraryConfig` and `AddressLibFormat` - Address Library metadata
- `XseConfig` - Script Extender metadata, per-runtime XSE releases (`expected_version_for`), and optional script hashes
- `CrashgenConfig` - per-crashgen compatibility/config metadata (`is_compatible_with`)
- `CompatibleRange` - inclusive version range (`contains`) used by version and crashgen matching

### Error type

- `VersionRegistryError` - 2-variant typed error enum (`InvalidVersion`, `InvalidConfig`) used by `VersionRegistry::from_parsed_yaml()` and `GameVersion::parse()`

---

## Public API Surface

### `GameVersion`

`GameVersion` is the crate's basic 4-component version type.

Fields:

- `major`, `minor`, `patch`, `build`

Public methods and traits:

- `GameVersion::new(major, minor, patch, build)`
- `GameVersion::parse(s) -> Result<GameVersion, VersionRegistryError>`
- `GameVersion::parse_from_text(text) -> Option<GameVersion>` - pure-Rust loose extractor for 3- or 4-part game versions embedded in Crash Log header lines (e.g., `"Fallout 4 v1.10.163"`, `"Fallout 4 v1.11.191.1"`, `"Fallout 4 VR v1.2.72"`), preserving the 4th `build` component when present, defaulting to `0` for 3-part versions, and rejecting `0.0.0.0`
- `to_compact_string(&self) -> String` - formats as `major.minor.patch` when `build == 0`, or `major.minor.patch.build` otherwise
- `Display`, `FromStr`, `PartialEq`, `Eq`, `PartialOrd`, `Ord`, `Hash`, `Default`

Behavior worth knowing:

- `parse()` accepts either `major.minor.patch` or `major.minor.patch.build`; 3-part input gets `build = 0`
- `Display` always formats back to 4 parts; use `to_compact_string()` when 3-part display is needed for `build == 0`
- Nearest-match distance helpers (`semantic_distance`, `same_major`) are `pub(crate)` internals backing `VersionRegistry::check_crashgen_version`'s private 4-tier fallback ([ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md))

### `CrashgenVersion` and `CrashgenVersionStatus`

Pure-Rust Crashgen version parsing and floor/exception status evaluation (zero `regex` dependency; moved here from `classic-scanlog-core` under ADR-0023):

- `CrashgenVersion { major: u64, minor: u64, patch: u64 }`
  - `CrashgenVersion::new(major, minor, patch)`
  - `CrashgenVersion::parse(version_str) -> Option<CrashgenVersion>` - parses 2- or 3-part versions with optional `v`/`V` prefix and product headers such as `"Buffout 4 v1.30.2"` or `"Addictol v1.3.1 Feb 16 2026 08:02:06"`
  - `CrashgenVersion::parse_or_default(version_str) -> CrashgenVersion`
  - `to_tuple(&self) -> (u32, u32, u32)`
  - `check_version_status_with_exceptions(&self, floors: &[Self], exceptions: &[Self]) -> CrashgenVersionStatus`
- `CrashgenVersionStatus`: `Valid`, `Outdated`, `NoSupportedVersion`

### `VersionInfo`

`VersionInfo` is the main metadata container returned by registry lookups.

Public fields:

- identity and versioning: `id`, `game`, `is_vr`, `version`, `display_name`, `short_name`, `description`
- integration metadata: `docs_name`, `steam_id`, `address_library`, `xse`, `exe_hash`
- matching metadata: `compatible_range`, `priority`, `deprecated`
- crashgen metadata: `crashgen_versions`

Public methods:

- `executable_name(&self) -> Option<String>` - derives `<docs_name>.exe` from the trimmed `docs_name`, or `None` when blank
- `game_id(&self) -> Option<GameId>` - resolves the canonical `GameId` represented by this row, mapping Fallout 4 VR rows (including rows stored under `game: Fallout4` with `is_vr: true`, `docs_name: "Fallout4VR"`, or `id: "FO4_VR"`) to `GameId::Fallout4VR`, flat Fallout 4 rows to `GameId::Fallout4`, and returning `None` for unrecognized or blank game identifiers
- `is_compatible_with(&self, detected: &GameVersion) -> bool` - uses `compatible_range` when present, otherwise exact version equality
- `check_crashgen_version(&self, crashgen_version_str, crashgen_name, fallback_crashgen_name) -> (CrashgenVersion, CrashgenVersionStatus)` - evaluates a detected Crashgen header against this game version's floors and `exact_match` exceptions

Contributor notes:

- crashgen compatibility is finer-grained than version compatibility because each `CrashgenConfig` may also carry its own `compatible_range` (evaluated via `CrashgenConfig::is_compatible_with`)
- crashgen entries marked `exact_match` remain inspectable through `VersionInfo.crashgen_versions` and are partitioned privately inside `check_crashgen_version()` so legacy exception builds stay valid on exact match without lowering validation floors

### `VersionRegistry`

`VersionRegistry` (`#[derive(Debug)]`) is the main contributor-facing integration point.

Construction and embedded access:

- `VersionRegistry::from_parsed_yaml(yaml: &yaml_rust2::Yaml) -> Result<Option<Self>, VersionRegistryError>` - returns `Ok(None)` when the top-level `Version_Registry` key is absent, or strictly validates and builds a registry snapshot when present
- `VersionRegistry::embedded() -> &'static Self` - compile-time embedded `CLASSIC Main.yaml` defaults (never reads from disk or CWD)
- `VersionRegistry::embedded_arc() -> Arc<Self>` - cheap `Arc` clone sharing the same compile-time embedded snapshot as `embedded()`

Lookup and `GameId`-native Game Setup API (ADR-0034):

- `get_by_id(&self, id: &str) -> Option<&VersionInfo>`
- `has_versions_for_game(&self, game_id: GameId) -> bool` - data-driven across all `GameId` variants, partitioning Fallout 4 and Fallout 4 VR rows and honoring `unknown_version_handling.defaults` mappings when they point to a loaded entry
- `match_executable(&self, game_id: GameId, detected_version: Option<&GameVersion>, exe_hash: Option<&str>) -> Option<ExecutableMatch<'_>>` - strict executable matching (`Exact` PE version -> `compatible_range` as `Range` -> case-insensitive SHA-256 `exe_hash` as `Exact`). Never performs heuristic `Nearest` or `Default` fallback, so unrecognized executables return `None` and allow Game Setup Intake to trigger `ChooseGameVersion`. Callers can invoke it with PE version first (`exe_hash: None`) and hash lazily only on miss
- `address_library_files(&self, game_id: GameId) -> Vec<&str>` - returns deduplicated, non-empty Address Library filenames across `game_id`'s shared game family (including both flat Fallout 4 `.bin` and Fallout 4 VR `.csv` entries) so Game Setup Intake detects cross-edition Address Library mix-ups

Canonical resolution and Crashgen evaluation:

- `resolve_version_info(&self, main_root_name: &str, selected_game_version: &str) -> Option<&VersionInfo>` - resolves edition aliases (`Original`/`OG`, `NextGen`/`NG`, `AnniversaryEdition`/`AE`, `VR`), custom `short_name`/`id`, explicit version strings, and `auto`/blank defaults (including `"Fallout4VR"` + `"auto"` → `FO4_VR`, while explicit non-VR overrides like `("Fallout4VR", "Original")` resolve to `FO4_OG`)
- `resolve_executable_name(&self, game_id: GameId, selected_version: &str) -> String` - resolves `<docs_name>.exe` from `resolve_version_info`, falling back to `game_id.exe_name()`
- `resolve_compatible_short_name(&self, game: &str, detected: &GameVersion) -> Option<&str>` - normalizes `game` internally and returns the highest-priority compatible entry's `short_name`
- `check_crashgen_version(&self, query: &CrashgenVersionQuery<'_>) -> (CrashgenVersion, CrashgenVersionStatus)` - normalizes `query.game` internally, matches `query.detected_game_version` via a private 4-tier fallback (`Exact -> Range -> Nearest same-major with priority tie-break -> Default highest priority for game/mode`) with zero `VersionInfo` cloning, and delegates to `VersionInfo::check_crashgen_version`

Behavior worth knowing from the source:

- `VersionRegistry` performs zero filesystem or current-working-directory probing
- `VersionRegistry::embedded()` / `embedded_arc()` parse the checked-in `CLASSIC Main.yaml` once into a private `OnceLock<Arc<VersionRegistry>>`
- Candidate iteration sorts deterministically by `(priority descending, id ascending)`

### `ExecutableMatch` and `ExecutableMatchConfidence`

Returned by `VersionRegistry::match_executable`:

- `ExecutableMatch<'a> { pub version_info: &'a VersionInfo, pub confidence: ExecutableMatchConfidence }`
- `ExecutableMatchConfidence`:
  - `Exact` - matched an entry's exact `version` or case-insensitive SHA-256 `exe_hash`
  - `Range` - matched an entry's `compatible_range`

### Metadata model methods

Surviving public methods on metadata models:

- `XseConfig::expected_version_for(&self, runtime: Option<&GameVersion>) -> Option<&str>` - resolves the XSE release the registry expects for the installed game runtime. Script extenders ship one release per game runtime, so an entry whose `compatible_range` spans several runtimes lists each one in `runtime_versions`:
  - a runtime listed in `runtime_versions` (matched on `major.minor.patch`; build ignored) returns its own release
  - an empty `runtime_versions`, or a `None` runtime (the game executable's version was unreadable), returns `compatible_version`
  - a runtime missing from a non-empty `runtime_versions` returns `None`. Game Setup Intake reports that as `Unsupported` instead of comparing against another runtime's release
- `CompatibleRange::contains(&self, version: &GameVersion) -> bool` - inclusive `min_version <= version <= max_version` check
- `CrashgenConfig::is_compatible_with(&self, game_version: &GameVersion) -> bool` - returns `true` when `compatible_range` is `None` or contains `game_version`

---

## Registry Loading And Matching Flow

The source-visible flow under [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md) and [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md) is:

1. **Snapshot-owned (Installation Root / Explicit YAML Data)**: `classic-config-core` parses Main YAML Data once, validates any present `Version_Registry` section strictly with `VersionRegistry::from_parsed_yaml(&yaml)`, and stores one immutable `Arc<VersionRegistry>` on `InstalledYamlDataSnapshot` and `ExplicitYamlDataSnapshot` (falling back to `VersionRegistry::embedded_arc()` only when `Version_Registry` is omitted from minimal test fixtures).
2. **Main-only Installation Root selector**: outside full scan snapshots, `classic_config_core::load_installed_version_registry(installation_root)` selects Main YAML Data (`Updated → absent-only read-only Previous → Bundled`) requiring a present `Version_Registry` section, and `classic_config_core::load_installed_version_registry_or_embedded(installation_root)` provides the shared fail-soft fallback to `VersionRegistry::embedded_arc()` used by the Game Setup workflow, Scan Launch, and Scan Run setup/discovery (which then pass `&VersionRegistry` explicitly to XSE Folder/log resolution).
3. **Stateless embedded callers**: callers with no Installation Root (such as `classic-iced` Settings view executable hints and `classic_scangame_core::normalize_accepted_game_setup_paths`) call `VersionRegistry::embedded()` explicitly.
4. **Two distinct matching policies** (ADR-0034):
   - **Strict executable matching (`VersionRegistry::match_executable`)** for Game Setup Intake: `Exact` PE version → `compatible_range` (`Range`) → case-insensitive SHA-256 `exe_hash` (`Exact`), returning `None` on miss so unrecognized executables trigger `ChooseGameVersion`.
   - **Private 4-tier Crashgen fallback** inside `VersionRegistry::check_crashgen_version`: `Exact` → `compatible_range` → nearest same-major match by internal `semantic_distance()` (ties broken by higher `priority`, then `id`) → highest-priority default for the game/mode, so newly released game patches still evaluate Crashgen version floors cleanly before YAML updates ship.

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
- when `unknown_version_handling` is a mapping, `VersionRegistry` parses only `defaults` and silently tolerates legacy `strategy` and `log_level` keys in shipped `CLASSIC Main.yaml` for compatibility with older **YAML Data Update Channel** clients ([ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md))
- omitted `unknown_version_handling` falls back to `VersionRegistry::embedded()`'s default mappings; `xse.runtime_versions` remains lenient/additive; optional/null `exe_hash` and omitted optional sections stay accepted; unknown extra keys are ignored for forward compatibility
- if the compile-time embedded `CLASSIC Main.yaml` fallback is invalid or omits required registry sections, `VersionRegistry::embedded()` fails fast because the checked-in source-of-truth file no longer matches the parser

The embedded YAML fallback inherits these notable priorities/defaults from `CLASSIC Main.yaml`:

- `FO4_AE` has the highest non-VR priority and therefore becomes the default non-VR fallback
- `Fallout4 -> FO4_AE` and `Fallout4VR -> FO4_VR` are the YAML-owned default version mappings

---

## Error Handling Model

Public parsing/loading errors use `VersionRegistryError` (2 variants; `NotFound`, `YamlError`, and crate-root `pub type Result<T>` retired under ADR-0034):

- `InvalidVersion(String)`
- `InvalidConfig(String)`

What contributors should know:

- `GameVersion::parse()` returns `InvalidVersion` for malformed version strings
- `VersionRegistry::from_parsed_yaml()` surfaces strict validation failures (`InvalidConfig` / `InvalidVersion`), which `classic-config-core` maps to `InvalidRoleData` so malformed **YAML Data Update Channel** releases fall back cleanly from `Updated` to `Bundled`
- `VersionRegistry::embedded()` and `VersionRegistry::embedded_arc()` are infallible after parsing the compile-time checked-in `CLASSIC Main.yaml`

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

- [`classic-shared-core`](classic-shared-core.md#generic-yaml-yaml) - `GameId` and `YamlOperations` used during YAML extraction and `GameId`-native matching
- [`classic-config-core`](classic-config-core.md) - validates `Version_Registry` during single-pass strict Main YAML Data parsing, owns `Arc<VersionRegistry>` on `InstalledYamlDataSnapshot` and `ExplicitYamlDataSnapshot`, and exposes `load_installed_version_registry*`
- [`classic-scangame-core`](classic-scangame-core.md) and [`classic-scan-launch`](classic-scan-launch.md) - load Installation Root registries via `classic-config-core` (fail-soft to `embedded()`) and thread `&VersionRegistry` explicitly into `GameSetupIntake`, `resolve_xse_log_for_scan_with_registry`, and FCX launch context
- [`classic-scanlog-core`](classic-scanlog-core.md) - threads the snapshot-owned `VersionRegistry` through scan intake, `resolve_xse_folder_for_scan_with_registry`, `crash_log_document::parse`, and Crashgen floor/exception checks
- `classic-iced` - calls `VersionRegistry::embedded().resolve_executable_name(...)` for stateless Settings view executable hints

In practice, this crate sits upstream of config-building, game-setup, XSE, launch, and scanlog-analysis decisions.

---

## Usage Example

This example follows the real public API and mirrors the crate docs.

```rust
use classic_shared_core::GameId;
use classic_version_registry_core::{
    CrashgenVersionQuery, ExecutableMatchConfidence, GameVersion, VersionRegistry,
};

// Explicit compile-time embedded defaults (or use snapshot.version_registry() in Installation Root flows)
let registry = VersionRegistry::embedded();

// Strict GameId-native executable matching for Game Setup Intake
let detected = GameVersion::parse("1.10.163.0")?;
let matched = registry
    .match_executable(GameId::Fallout4, Some(&detected), None)
    .expect("FO4_OG matches 1.10.163.0");
assert_eq!(matched.version_info.id, "FO4_OG");
assert_eq!(matched.confidence, ExecutableMatchConfidence::Exact);

// Crashgen floor/exception evaluation (uses private 4-tier fallback for unrecognized patches)
let patched = GameVersion::parse("1.10.500.0")?;
let (version, status) = registry.check_crashgen_version(&CrashgenVersionQuery {
    game: "Fallout4",
    is_vr: false,
    detected_game_version: Some(&patched),
    crashgen_version: "Buffout 4 v1.28.6",
    crashgen_name: None,
    fallback_crashgen_name: Some("Buffout 4"),
});
println!("Crashgen {version} -> {status:?}");

# Ok::<(), classic_version_registry_core::VersionRegistryError>(())
```

---

## Retired Symbols (ADR-0023 & ADR-0034)

Under [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md), [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md), and [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md), the following symbols were deleted or internalized with no forwarding shims and locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`, enforced by `cargo xtask scan-run-contract`):

- **ADR-0023**:
  - `get_version_registry` (and private CWD-probing `try_load_from_yaml`) — replaced by snapshot-owned `VersionRegistry` and explicit `VersionRegistry::embedded()` / `embedded_arc()`
  - `get_default_versions`, `get_default_unknown_handling` (`defaults.rs`) — dead shims removed
  - `Fallout4Version` (`fallout4_version.rs`) — replaced by `VersionRegistry::resolve_version_info` and `VersionInfo` metadata
- **ADR-0034**:
  - `src/matching.rs` (`VersionMatcher`, `MatchResult`, `MatchConfidence`) and `VersionRegistry::match_version` — replaced by `VersionRegistry::match_executable` (`ExecutableMatch`, `ExecutableMatchConfidence`) for strict setup matching and a private borrowed-reference 4-tier fallback inside `check_crashgen_version`
  - `UnknownVersionHandling`, `UnknownVersionStrategy`, `LogLevel`, and `VersionRegistry::unknown_version_handling()` — retired dead policy enums while retaining strict mapping validation and `defaults` parsing on `unknown_version_handling`
  - `VersionRegistryError::{NotFound, YamlError}` and crate-root `pub type Result<T>` — retired unconstructed variants and unused alias
  - Zero-caller query and model helpers deleted or internalized: `VersionRegistry::{get_by_version, get_by_short_name, get_all, get_all_for_game, get_crashgen_versions, get_crashgen_version_strings, get_crashgen_for_version, normalize_game_key, normalize_game_id}`, `GameVersion::{semantic_distance, same_major}` (now `pub(crate)`), `AddressLibFormat::extension`, unused model constructors (`::new`, `with_script_hashes`, `with_range`, `from_version_string`; `XseConfig::with_runtime_versions` and `CompatibleRange::from_strings` now `pub(crate)`), and `VersionInfo::{version_string, get_crashgen_version_strings, get_crashgen_for_version, get_compatible_crashgens, infer_crashgen_name, crashgen_configs_for_name, partition_crashgen_versions}`

---

## Contributor Notes And Known Limits

- The public API is entirely re-export based; adding or removing re-exports in `src/lib.rs` changes the crate surface.
- The crate performs zero filesystem or CWD I/O; Installation Root selection belongs exclusively in `classic-config-core::installed_yaml_data`.
- The embedded fallback is Fallout 4-specific today because `CLASSIC Main.yaml` currently owns Fallout 4 registry data, even though `has_versions_for_game`, `match_executable`, and `address_library_files` evaluate all `GameId` variants dynamically from loaded entries.
- `unknown_version_handling.defaults` drives `resolve_version_info()` defaults and default-key game membership; legacy `strategy` and `log_level` keys in shipped `CLASSIC Main.yaml` remain tolerated on parse for older **YAML Data Update Channel** clients without carrying dead Rust policy enums.

If you extend this crate, update this document when you change:

- re-exports in `src/lib.rs`
- strict validation rules in `VersionRegistry::from_parsed_yaml()`
- strict executable matching, canonical resolution, or Crashgen floor/exception evaluation rules
- YAML schema expectations for `Version_Registry`
- embedded fallback behavior or default version mappings
- the relationship between Version Registry, config snapshots, setup/XSE, and scanlog analysis
