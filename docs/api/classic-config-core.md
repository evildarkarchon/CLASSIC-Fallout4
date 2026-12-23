# `classic-config-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-config-core/`](../../business-logic/classic-config-core).

Crate metadata:

- Crate: `classic-config-core`
- Description: `Pure Rust configuration loading business logic for CLASSIC`

This crate loads curated CLASSIC YAML Data and Game Local facts. Canonical persisted user choices for every maintained interface are owned exclusively by `classic-user-settings-core`.

Schema reference: [`classic-config-core-yaml-schema.md`](classic-config-core-yaml-schema.md).

It is a pure Rust business-logic crate. It does not own a runtime, UI, or FFI layer.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this crate when you need to:

- resolve standard CLASSIC YAML file locations
- load the three-file CLASSIC YAML dataset into a single Rust struct
- load three explicitly identified YAML Data files deterministically for tests and tooling
- apply version-registry-backed metadata fallbacks while building config data
- hand configuration data to higher layers such as scanlog orchestration or the CXX bridge
- load installed help popup text (`CLASSIC_Interface.help_popup_main`) through the single Installation Root selector
- install or roll back YAML Data in the per-user YAML cache

Do not use this crate for:

- UI-specific state management
- creating a Tokio runtime
- converting config data into CXX-bridge-specific wrapper types
- crash-log analysis itself
- locating, defaulting, validating, serializing, or persisting `CLASSIC Settings.yaml`

Those concerns live in related crates such as [`classic-scanlog-core`](../../business-logic/classic-scanlog-core) and [`classic-cpp-bridge`](../../cpp-bindings/classic-cpp-bridge).

---

## Module Map

### `yaml_cache`

The per-user YAML Data cache location (`CLASSIC/yaml-cache`), owned here as YAML file policy since issue #246 (formerly `classic-path-core`). Root re-exported.

- `yaml_cache_dir()` / `yaml_cache_dir_with_env(env)` - resolve without touching the filesystem
- `ensure_yaml_cache_dir()` / `ensure_yaml_cache_dir_with_env(env)` - resolve and create (idempotent)

### `atomic_install`

YAML Data install and one-step rollback over a `<target>.prev` rollback generation, owned here since issue #248 (formerly `classic-file-io-core`; read-path `self_heal` retired in ADR-0017). Root re-exported. See [YAML Data install and rollback](#yaml-data-install-and-rollback).

- `install_atomic` - digest-verified install of an already-downloaded file, preserving the replaced copy as `<target>.prev`
- `rollback` - swap `<target>` with `<target>.prev`, or promote `.prev` when the target is missing
- `InstallOutcome`, `RollbackOutcome` - the returned outcomes

### `game_local`

Read-only Game Local facts for optional per-installation path overrides (`persist_game_local_paths` retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md)).

- `GameLocalFacts` - the recorded `Game_Info` folders (`root_folder_game`, `root_folder_docs`, `docs_folder_xse`) as plain trimmed `Option<PathBuf>` values
- `read_game_local_facts(yaml_dir_data, game)` - fail-soft reader for `<yaml_dir_data>/CLASSIC {game} Local.yaml`
- `game_local_yaml_path(yaml_dir_data, game)` - the Game Local document path

### `installation_root`

The one Installation Root search and canonical missing-root error every frontend shares (#275, [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)).

- `locate_installation_root(executable_dir, working_dir)` - root-reexported locator returning the first of six candidates that holds `CLASSIC Data`, or `None`; see [Installation Root Location](#installation-root-location)
- `InstallationRootNotFound { executable_dir, working_dir }` - root-reexported `Display` + `std::error::Error` type with `format_for_app(app_name: &str) -> String` for the canonical "CLASSIC Data not found" message

### `yamldata`

Bulk YAML dataset loader for scanlog/business logic.

- `YamlDataCore` - combined view of Main/Game/Ignore YAML data
- `CrashgenEntryRaw` - raw per-crashgen registry entry extracted from merged game YAML
- `ConfigError` - typed errors for bulk YAML loading/parsing

*(The former registry-forwarding helpers `resolve_registry_version_info`, `resolve_game_executable_name`, and `format_registry_game_version` retired under [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md); callers use `VersionRegistry` and `GameVersion::to_compact_string` in [`classic-version-registry-core`](classic-version-registry-core.md) directly.)*

### `explicit_yaml_data`

Typed, mutation-free loading for caller-selected Main, game, and Local Ignore YAML Data files.

- `ExplicitYamlDataRequest` - the three exact paths, typed game identity, and existing game-version mode
- `ExplicitYamlDataSnapshot` - immutable parsed YAML Data backed by the exact retained source bytes
- `YamlDataContentIdentity` - SHA-256 and byte length derived from one retained file
- `GameDataRole` - the registered YAML Data role selected from `GameId`
- `ExplicitYamlDataRole` - Main, game, or Local Ignore error attribution
- `ExplicitYamlDataLoadError` - typed unsupported-game, read, decoding, parse, and role-validation failures
- `load_explicit_yaml_data()` - synchronous entry point for the deterministic explicit-file operation

### `installed_yaml_data`

Config-owned selection and immutable loading of Installed YAML Data.

- `InstalledYamlDataInspectionRequest` - one installation root plus typed game identity
- `InstalledYamlDataInspection` / `InspectedYamlDataFile` - independently selected Main/game provenance, schema, and exact-byte identity (`InspectedYamlDataFile::new` is a `pub const fn` value-record constructor under [ADR-0033](../adr/0033-constructable-scan-presentation-metadata-records.md); `InstalledYamlDataInspection` remains opaque)
- `InstalledYamlDataDiagnostic` / `InstalledYamlDataDiagnosticKind` - structured cache, rejected-candidate, and Local Ignore generation/recovery attribution (`InstalledYamlDataDiagnostic::new` is a `pub fn` value-record constructor under [ADR-0033](../adr/0033-constructable-scan-presentation-metadata-records.md))
- `InstalledYamlDataInspectionError` - typed unsupported-game or no-usable-source terminal failure
- `inspect_installed_yaml_data()` - production inspection entry point used by first-party update freshness
- `inspect_installed_yaml_data_with_env()` - deterministic Rust tooling seam for cache-environment injection
- `InstalledYamlDataLoadRequest` - one installation root, typed game identity, and separate game-version mode
- `InstalledYamlDataLoadOutcome::{Ready, LocalIgnoreRecoveryRequired}` - separates usable snapshots and expected malformed-Local-Ignore decisions from fatal failures
- `InstalledYamlDataSnapshot` - parsed Main/game data plus existing, generated, or operation-scoped-empty Local Ignore behavior backed by retained exact bytes
- `LocalIgnoreRecoveryPlan` - immutable retained selection/default/malformed-file proposal with a consuming, mutation-free `proceed_without_ignore()` decision
- `LocalIgnoreYamlDataState::{Existing, Generated, ProceedWithoutIgnore, ResetToDefault}` - distinguishes preserved user content, successful initialization, operation-scoped empty ignores, and accepted reset state
- `InstalledYamlDataLoadError` - typed fatal selection, I/O, default, publication, and parsed-data failures
- `load_installed_yaml_data()` - production installed snapshot entry point
- `load_installed_yaml_data_with_env()` - deterministic Rust test/tooling seam for cache-environment injection
- `InstalledHelpPopupMain` / `InstalledHelpPopupMainError` - trimmed `CLASSIC_Interface.help_popup_main` prose, provenance, and diagnostics
- `load_installed_help_popup_main()` - synchronous Installation Root-anchored help-text loader used by interactive frontends
- `load_installed_help_popup_main_with_env()` - deterministic Rust test/tooling seam for cache-environment injection
- `InstalledVersionRegistry` / `InstalledVersionRegistryError` - Main-only selected `Arc<VersionRegistry>` snapshot, provenance, and diagnostics ([ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md))
- `load_installed_version_registry()` - synchronous Installation Root-anchored Main-only **Version Registry** loader
- `load_installed_version_registry_with_env()` - deterministic Rust test/tooling seam for cache-environment injection
- `load_installed_version_registry_or_embedded()` - fail-soft helper that loads via `load_installed_version_registry()` and logs a warning before falling back to `VersionRegistry::embedded_arc()` when no usable Main YAML Data exists on disk; shared by the Game Setup workflow, Scan Launch, and Scan Run discovery/setup (which then pass `&VersionRegistry` explicitly to XSE Folder/log resolution under [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md))
- `load_installed_version_registry_with_env_or_embedded()` - deterministic Rust test/tooling seam for fail-soft cache-environment injection

### Vocabulary Tokens and Display Labels

`InstalledYamlDataProvenance`, `InstalledYamlDataDiagnosticKind`, and `LocalIgnoreYamlDataState` implement the [Vocabulary naming contract](classic-vocabulary.md), so this crate owns both names for every variant: the frozen Vocabulary Token from `as_str()` and the reworkable Display Label from `label()`.

| Enum | Vocabulary Tokens |
| --- | --- |
| `InstalledYamlDataProvenance` | `updated`, `previous`, `bundled` |
| `InstalledYamlDataDiagnosticKind` | `cache_unavailable`, `missing`, `read`, `invalid_utf8`, `parse`, `invalid_schema`, `incompatible_schema`, `invalid_role_data`, `local_ignore_generated`, `local_ignore_reset` |
| `LocalIgnoreYamlDataState` | `existing`, `generated`, `proceed_without_ignore`, `reset_to_default` |

`invalid_utf8` is the published spelling, not the `invalid_utf_8` a mechanical snake_case of the variant name would produce. The core adopted the strings already shipped rather than deriving them, because these tokens are parsed by consumers.

These were the first adopters whose Display Labels reached frontends. The former Node and Python surfaces retired ([ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)), and the CXX bridge currently exposes no standalone config-enum label accessors:

| Surface | Projection |
| --- | --- |
| CXX | None since the consumer-driven bridge trim (#308); Display Labels reach C++ frontends inside Rust-rendered `ScanRunDisplayLine` segments (`classic::scanner`). |

The label is separate from the variant rather than folded into a DTO string because a Qt frontend is not line-oriented: it renders the two in independently styled table columns.

Five variants settle a wording divergence. The CLI and GUI printed a terse form and the TUI printed a descriptive one; the descriptive form is canonical, because a frontend renders the label as a bare prefix before a message and `parse: <message>` does not tell a user it describes a failure while `parse failure: <message>` does.

| Variant | Display Label |
| --- | --- |
| `LocalIgnoreYamlDataState::Generated` | `generated from selected Main defaults` |
| `InstalledYamlDataDiagnosticKind::Parse` | `parse failure` |
| `InstalledYamlDataDiagnosticKind::Read` | `read failure` |
| `InstalledYamlDataDiagnosticKind::Missing` | `missing candidate` |
| `InstalledYamlDataDiagnosticKind::CacheUnavailable` | `update cache unavailable` |

`LocalIgnoreGenerated` and `LocalIgnoreReset` additionally carry glossary capitalization — `Local Ignore generated` and `Local Ignore reset`. No mechanical transform of a token could produce that capitalization, which is the reason the two forms are written out separately rather than one derived from the other.

`LocalIgnoreYamlDataState::ProceedWithoutIgnore` diverges too (`proceed without Ignore` on the C++ frontends, `proceeded without ignore entries` on the TUI) but is absent from the table above. The standing rule settles it — the descriptive form wins — and the TUI string is adopted verbatim rather than improved in passing, because the same wording is what the Crash Log Scan Run twin will later delegate to.

Changing a token is breaking for consumers; rewording a label is not. Labels never appear in the persisted Autoscan Report, only in frontend output.

### Re-exports from `lib.rs`

- crashgen rule-model types and evaluator from `crashgen_rules` (`crashgen_expectation_parser` and `RuleReportBucket` retired under [ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md))
- Installed YAML Data request/result/snapshot/provenance/diagnostic/error types and loading/inspection functions from `installed_yaml_data`
- `yaml_cache_dir`, `yaml_cache_dir_with_env`, `ensure_yaml_cache_dir`, `ensure_yaml_cache_dir_with_env` from `yaml_cache`
- `GameLocalFacts`, `read_game_local_facts`, `game_local_yaml_path` from `game_local` (`persist_game_local_paths` retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md))
- `InstallationRootNotFound`, `locate_installation_root` from `installation_root`
- `install_atomic`, `rollback`, `InstallOutcome`, `RollbackOutcome` from `atomic_install`

*(The zero-caller `get_runtime` re-export from `classic-shared-core` retired under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md); callers import `classic_shared_core::get_runtime` directly.)*

---

## Public API Surface

## Client Schema Ranges

The client schema ranges are config-owned file policy. The range values live in `client_schemas` (`MAIN_YAML`, `GAME_FALLOUT4_YAML`, and `shippable_schema_entries()` for the YAML Data Update Channel):

| File | Range |
| --- | --- |
| `CLASSIC Main.yaml` | `client_schemas::MAIN_YAML` |
| `CLASSIC Fallout4.yaml` (shared by `Fallout4` and `Fallout4VR`) | `client_schemas::GAME_FALLOUT4_YAML` |

No other crate declares a CLASSIC file's range. First-party YAML Data update checks take them from `shippable_schema_entries()`; generic update APIs that accept caller-built client schema entries are explicit-input seams, not a second declaration.

Historical note: the former `YamlSource` enum (which had replaced `classic_settings_core::YamlFile` in issue #246) was retired in issue #338 alongside `classic-registry-core`.

## YAML Cache Location

`yaml_cache_dir()` resolves the per-user directory where YAML Data updates are installed and where Installed YAML Data selection looks for update candidates:

- Windows: `%LOCALAPPDATA%\CLASSIC\yaml-cache\`, falling back to `%APPDATA%\CLASSIC\yaml-cache\`
- other targets (source portability): `${XDG_CACHE_HOME:-$HOME/.cache}/CLASSIC/yaml-cache/`

`ensure_yaml_cache_dir()` additionally creates it (idempotent). Both return `classic_shared_core::path_core::PathError`: `InvalidPath("<missing vars>; cannot resolve YAML cache directory")` when no cache root is set, and `IoError` when creation fails. The `_with_env(env)` forms take an environment-lookup closure for tests and tooling.

This location moved from `classic-path-core` in issue #246, so config no longer depends on path. The neutral OS cache root it builds on is `classic_shared_core::path_core::user_cache_root_with_env`. The app-notification cache stays in `classic-path-core` and is a disjoint sibling (`CLASSIC/app-notification/...`); `classic-update-core/tests/cache_locations_disjoint.rs` pins that disjointness. `classic-update-core` imports these functions from config.

## Game Local Facts

The Game Local document (`CLASSIC Data/CLASSIC {game} Local.yaml`) records per-installation folders under `Game_Info`. Config owns its location and keys.

`read_game_local_facts(yaml_dir_data: &Path, game: &str) -> GameLocalFacts` reads `game_local_yaml_path(yaml_dir_data, game)` and returns:

| Field | Key | Meaning |
| --- | --- | --- |
| `root_folder_game` | `Game_Info.Root_Folder_Game` | game installation folder |
| `root_folder_docs` | `Game_Info.Root_Folder_Docs` | the game's documents folder |
| `docs_folder_xse` | `Game_Info.Docs_Folder_XSE` | explicit XSE Folder override |

Each value is trimmed; an absent, non-string, or blank value is `None`. The reader is fail-soft: a missing, unreadable, or malformed document returns `GameLocalFacts::default()`, because these facts only refine path discovery. It reads the file directly with `std::fs::read_to_string` and parses it in memory via stateless `YamlOperations::new().parse_yaml(...)` (no process-global YAML file cache under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md)). `GameLocalFacts::from_yaml(&Yaml)` extracts the same facts from an already-loaded document.

`GameLocalFacts` carries no YAML and no policy, so callers consume its plain paths directly. [`classic_scangame_core::resolve_xse_folder_for_scan_with_registry`](classic-scangame-core.md#5-xse-folder-resolution) and `resolve_xse_log_for_scan_with_registry` read the facts here and combine `docs_folder_xse` and `root_folder_docs` with the caller's explicit `&VersionRegistry` ([ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md), [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md)).

**Game Local Facts** are strictly read-only optional overrides under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md): `persist_game_local_paths` and CXX `classic::config::save_local_yaml_paths` were retired so **User Settings** is the sole persisted path store.

## Installation Root Location

An **Installation Root** is the directory of one CLASSIC installation that holds its `CLASSIC Data`, User Settings, and Local Ignore YAML Data (see [`GLOSSARY.md`](../../GLOSSARY.md)). Config owns the `CLASSIC Data` layout beneath it, so it also owns the one search that finds it:

```rust
pub fn locate_installation_root(
    executable_dir: Option<&Path>,
    working_dir: Option<&Path>,
) -> Option<PathBuf>
```

The two process facts are **inputs**, so callers and tests choose where the search starts; the locator never reads `current_exe()` or the process working directory itself. It checks these candidates in order and returns the first one that contains a `CLASSIC Data` directory:

1. executable folder
2. working directory
3. executable parent
4. executable grandparent (how a development build in `target/<profile>` or `classic-gui/build` finds the repository root)
5. executable parent's `install` folder
6. working directory's `install` folder

There is no fallback: `None` means no Installation Root. When a frontend stops on `None`, it formats the canonical user-facing error through `InstallationRootNotFound` ([ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)):

```rust
pub struct InstallationRootNotFound {
    pub executable_dir: Option<PathBuf>,
    pub working_dir: Option<PathBuf>,
}

impl InstallationRootNotFound {
    pub fn format_for_app(&self, app_name: &str) -> String;
}
```

`InstallationRootNotFound` implements `Display` (delegating to `format_for_app("CLASSIC")`) and `std::error::Error`. `format_for_app` renders one canonical layout naming both search starts (`\n  Executable folder: ...\n  Working directory: ...`), renders absent or empty paths as `(unavailable)`, and falls back to `"CLASSIC"` when `app_name` is blank. An absent or empty input to `locate_installation_root` skips only the candidates derived from it (an empty path would otherwise silently mean the working directory); a `CLASSIC Data` *file* does not count. The search only inspects metadata, never writes, and returns a path built verbatim from the caller's input (no canonicalization).

Callers: the GUI (`MainWindow::findDataRoot()` passes `QCoreApplication::applicationDirPath()` and `QDir::currentPath()`, keeping its non-fatal startup when absent), the TUI (`classic_tui::state::locate_installation_root()`, returning `InstallationRootNotFound`), Iced (formatting through `InstallationRootNotFound::format_for_app`), update-core's first-party YAML Data check/apply when no explicit `installation_root` is supplied, and the native CLI (`classic-cli/src/installation_root.cpp` passes its `GetModuleFileNameW` folder and working directory for the scan, `--check-app-update`, `--check-yaml-updates`, and `--apply-yaml-updates` paths, formatting missing-root errors through `classic::config::format_installation_root_not_found("classic-cli", ...)` and exiting with status `2` before any scan, settings, or update work).

The C++ bridge exposes both operations as CXX `classic::config::locate_installation_root(executable_dir, working_dir) -> rust::String` (empty input = unavailable, empty result = not found) and `classic::config::format_installation_root_not_found(app_name, executable_dir, working_dir) -> rust::String`. Unit and integration tests in `classic-config-core`, `classic-cpp-bridge`, `classic-cli`, and `classic-gui` pin each candidate position, first-match-wins, the no-match result, and the canonical missing-root formatting.

## YAML Data install and rollback

Issue #248 moved YAML Data install and rollback here from `classic-file-io-core`, next to the YAML cache location they write into. Under [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md), both operations report config-owned `YamlInstallError` (root re-exported, preserving identical `Display` text) so `classic-config-core` and `classic-update-core` no longer depend on `classic-file-io-core`.

- `install_atomic(target, source_tmp, expected_sha256) -> Result<InstallOutcome, YamlInstallError>` - requires `source_tmp` in the same directory as `target` (`InvalidPath` otherwise) and to be a regular file (`NotFound` / `InvalidPath`). The durability sequence is [`classic-durable-publication`](classic-durable-publication.md)'s `install_verified`: it takes the `<target>.install.lock` lock, verifies the digest case-insensitively, deletes `source_tmp` and returns `ChecksumMismatch` on mismatch (target and any `.prev` untouched), synchronizes the staged bytes, rotates `<target>` to `<target>.prev`, and moves the staged file into place. `InstallOutcome` reports the target, whether a `.prev` was created, and the verified lowercase digest. Lock and rename failures are `WriteError`; an unreadable staged file is `IoError`.
- `rollback(target) -> Result<RollbackOutcome, YamlInstallError>` - delegates to [`classic-durable-publication`](classic-durable-publication.md)'s `rollback_installed` under the same `<target>.install.lock` lock policy: returns `NoPreviousVersion` without modifying disk when `<target>.prev` is absent, removes any stale `<target>.rollback.tmp` scratch file and swaps `<target>` ↔ `<target>.prev` when both exist (keeping one step available in the other direction), or promotes `.prev` when `target` is missing (interrupted-install recovery). Maps neutral publication errors onto `YamlInstallError` (`InvalidPath` when `target` has no parent directory; lock and move failures become `WriteError`), logs a warning and explicitly consumes `into_durability()` on `Durability::Unknown`, and keeps `RollbackOutcome` unchanged.

The `.prev` suffix, rollback swap mechanics, and install lock all come from Durable Publication, and `installed_yaml_data`'s read-only `.prev` fallback derives the path via `rollback_generation_path`, so `.prev` is defined in exactly one place workspace-wide. Local Ignore YAML Data never reaches `install_verified` or `rollback_installed`, which is what keeps ADR-0006's ban on `.prev` state for Local Ignore structural. The YAML Data Update Channel (`classic-update-core`) drives `install_atomic` and `rollback`; release and app-notification channels do not touch these operations. See [`yaml-update-delivery.md`](yaml-update-delivery.md).

Retired under [ADR-0017](../adr/0017-single-installed-yaml-data-selector.md):

- Read-path `.prev` mutation (`atomic_install::self_heal` and `SelfHealOutcome`) was deleted outright. `installed_yaml_data` reads `.prev` read-only when the canonical cache file is absent; only explicit `install_atomic` and `rollback` calls mutate cache generations.
- The legacy CWD-relative `generation` module (`FileGenerator`, `FileGeneratorConfig`, `generate_ignore_file`, `generate_local_yaml`) was deleted outright. Local Ignore initialization lives exclusively in `installed_yaml_data`'s Durable Publication flow, and Game Local persistence lives exclusively in `game_local`.

## Explicit YAML Data Loading

`load_explicit_yaml_data(request) -> Result<ExplicitYamlDataSnapshot, ExplicitYamlDataLoadError>` is the typed tooling and test seam for loading exactly three caller-selected files. It is deliberately separate from Installed YAML Data selection: the caller supplies each complete file identity rather than an installation root or positional directory vector.

`ExplicitYamlDataRequest` contains:

| Field | Meaning |
|---|---|
| `main_path: PathBuf` | exact Main YAML Data file |
| `game_path: PathBuf` | exact game YAML Data file |
| `ignore_path: PathBuf` | exact Local Ignore YAML Data file |
| `game: GameId` | typed game identity used to select a registered YAML Data role |
| `selected_game_version: String` | existing Version Registry selection mode; it affects metadata fallback, not file selection |

The current registered `GameDataRole` is `Fallout4`. Both `GameId::Fallout4` and `GameId::Fallout4VR` select that shared role, so they use `Fallout4`-keyed data such as `CLASSIC_Ignore_Fallout4`. `GameId::Skyrim` and `GameId::Starfield` have no registered YAML Data role in this client and return `ExplicitYamlDataLoadError::UnsupportedGame` before any requested path is read.

### Snapshot And Content Identity

`ExplicitYamlDataSnapshot` privately retains the exact bytes read for all three roles and exposes:

- `yaml_data() -> &YamlDataCore` - the combined model parsed and built from those retained bytes
- `game() -> GameId` - the caller's typed game identity
- `game_data_role() -> GameDataRole` - the registered role used for keyed parsing and validation
- `main_identity()`, `game_identity()`, and `ignore_identity()` - identities of the retained role bytes
- `version_registry() -> &Arc<VersionRegistry>` - immutable **Version Registry** built from the retained Main YAML document (or `VersionRegistry::embedded_arc()` when minimal fixtures omit `Version_Registry`; [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md))

Each `YamlDataContentIdentity` reports `sha256_hex()` and `byte_len()`; `from_bytes()` calculates the same canonical identity for already-owned exact bytes, including recovery-receipt projection. The loader reads each requested path once, then derives UTF-8 decoding, merged YAML, role validation, model construction, SHA-256, and byte length from the resulting owned bytes. Replacing or deleting a source path after loading therefore cannot change either the snapshot's parsed data or its identities.

The snapshot does not expose raw YAML documents or its retained byte buffers as general-purpose APIs. Consumers receive the typed `YamlDataCore` view and content identities rather than a path-backed live view.

### Explicit Role Validation

All three files must be valid UTF-8 YAML streams that satisfy the repository's multi-document merge rules. Main and game are shippable roles, so the loader extracts `schema_version` and checks it against config-owned `client_schemas::MAIN_YAML` or `client_schemas::GAME_FALLOUT4_YAML`; callers cannot supply a compatibility range.

After schema compatibility succeeds, the implemented semantic checks are:

- Main requires a `CLASSIC_Info` mapping whose non-empty string `version` satisfies the schema-2 release-SemVer shape: optional leading `v`/`V`, no `CLASSIC ` display prefix, prerelease suffix, or build metadata. Present `version_date`, Fallout 4 autoscan text, and `catch_log_records` values must retain the scalar or string-list shapes consumed by the typed model. Whenever a top-level `Version_Registry` key is present, it is validated strictly through `VersionRegistry::from_parsed_yaml()` (rejecting malformed sections with `InvalidRoleData` so broken **YAML Data Update Channel** releases fall back cleanly from `Updated` to `Bundled`); omitting `Version_Registry` stays valid for minimal scan/golden fixtures and resolves to `VersionRegistry::embedded_arc()` inside the snapshot ([ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md)).
- Game requires a `Game_Info` mapping with a non-empty string `Main_Root_Name`; after normalization to lowercase ASCII alphanumeric characters, that value must equal `fallout4` and identify the registered Fallout 4 data role. Every consumed scalar, string-list, `Mods_CONF`, `Mods_CORE`, `Mods_FREQ`, `Mods_SOLU`, `Crashlog_Error_Check`, `Crashlog_Stack_Check`, and `Crashgen_Registry` value (including nested `settings_rules` parsed directly from `&Yaml` without JSON translation) is validated and parsed in one single strict pass, rejecting empty `criteria.any`/`criteria.all`, empty `main_error_contains_any`, whitespace-only `exclude_when.plugin_any`, non-string mapping keys, and malformed settings rules rather than silently discarding or defaulting them ([ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md)). `Mods_CONF[].fix` is optional; omission becomes `None`, while a present value must be a non-empty string.
- Local Ignore requires `CLASSIC_Ignore_Fallout4` to be a sequence containing only strings. An empty sequence is valid; a missing key, scalar, mapping, null, or sequence containing a non-string is malformed.

The remaining keys are interpreted by `YamlDataCore` according to the schema and fallback rules below. Optional fields remain optional, but any consumed field that is present must have the strict shape and semantics expected by the typed model.

### No Installed Policy Or Mutation

Explicit loading performs no source selection beyond the three supplied paths. It never:

- resolves an installation layout, bundled-data directory, or platform cache
- consults or promotes a `.prev` cache sibling
- retries with a bundled, cached, or alternate file
- creates a missing Local Ignore file
- generates, repairs, resets, replaces, or backs up any selected file
- deletes or rewrites a rejected file

A missing or rejected explicit file is returned as a typed failure for that exact role and path. Installed selection, recovery, and fallback policy must not be reconstructed around this operation.

### `ExplicitYamlDataLoadError`

| Variant | Meaning |
|---|---|
| `UnsupportedGame { game }` | the typed game has no registered YAML Data role; no paths are read |
| `Read { role, path, source }` | the exact role path could not be read |
| `InvalidUtf8 { role, path, source }` | retained bytes are not valid UTF-8 |
| `Parse { role, path, message }` | the UTF-8 content is not a valid mergeable YAML stream |
| `InvalidRoleData { role, path, reason }` | parsed YAML fails schema compatibility or semantic role validation |

`ExplicitYamlDataRole::{Main, Game, LocalIgnore}` keeps file-specific failures attributable without parsing messages. `reason` and `message` are human-readable diagnostic details; callers should branch on the typed variant and role.

## Installed YAML Data Inspection

`inspect_installed_yaml_data(InstalledYamlDataInspectionRequest { installation_root, game })` is the side-effect-limited Installed YAML Data seam used by the first-party update channel. It inspects only update-eligible Main and selected-game YAML Data; it never reads, creates, repairs, or validates Local Ignore YAML Data.

Main and game select independently. For each role, config core tries the canonical per-user updated candidate first. A `.prev` sibling participates only when the canonical path is absent, and inspection reads it without promotion. A present canonical candidate that fails UTF-8, parsing, config-owned schema compatibility, or strict role validation is preserved, reported as a structured diagnostic, and followed by bundled fallback; it never causes `.prev` selection. If no usable candidate remains, `InstalledYamlDataInspectionError::NoUsableSource` identifies the failed role and retains the diagnostics. `UnsupportedGame` is returned before path or cache resolution; Fallout 4 VR maps to the shared Fallout 4 role.

Each `InspectedYamlDataFile` exposes its `InstalledYamlDataRole`, `InstalledYamlDataProvenance::{Updated, Previous, Bundled}`, compatible `SchemaVersion`, and `YamlDataContentIdentity`. Candidate bytes are read once, then UTF-8 decoding, YAML parsing, semantic validation, schema extraction, SHA-256, and byte length all use that same owned buffer. `InstalledYamlDataDiagnostic` supplies optional role/candidate/path attribution, a typed `InstalledYamlDataDiagnosticKind`, and an actionable message. Cache-root resolution failure is a structured `CacheUnavailable` diagnostic and leaves bundled data eligible.

Both metadata value records are publicly constructable in memory via `InspectedYamlDataFile::new(role, provenance, schema_version, identity)` (`#[must_use] pub const fn`) and `InstalledYamlDataDiagnostic::new(role, candidate, path, kind, message)` (`#[must_use] pub fn`), preserving private fields and all existing getters ([ADR-0033](../adr/0033-constructable-scan-presentation-metadata-records.md)). In contrast, `InstalledYamlDataInspection`, `InstalledYamlDataSnapshot`, `LocalIgnoreRecoveryPlan`, and `LocalIgnoreResetResult` remain strictly opaque and unforgeable ([ADR-0006](../adr/0006-rust-owns-installed-yaml-data.md)).

`inspect_installed_yaml_data_with_env` is the deterministic Rust test/tooling form. Its environment callback controls cache-root resolution without process-environment mutation; bundled paths still derive only from the explicit installation root.

## Installed YAML Data Loading

`load_installed_yaml_data(InstalledYamlDataLoadRequest { installation_root, game, selected_game_version })` loads an immutable runtime snapshot and initializes missing user-owned `CLASSIC Data/CLASSIC Ignore.yaml` when necessary. `game` selects the registered YAML Data role; the separate `selected_game_version` string retains its existing Version Registry metadata interpretation and does not affect file selection.

Main and game use the same private selector as [`inspect_installed_yaml_data`](#installed-yaml-data-inspection), including independent updated/previous/bundled precedence, config-owned compatibility, strict role validation, and structured fallback diagnostics. The selected bytes and parsed YAML documents are retained privately. Existing Local Ignore is read and retained byte-for-byte; valid content is used directly, while malformed content becomes expected recovery result data and is never rewritten automatically.

When Local Ignore is absent, config core extracts `CLASSIC_Info.default_ignorefile` from the already retained selected Main document (or adopts a legacy root-level `CLASSIC Ignore.yaml` when present). For defaults, the scalar must be a non-empty string whose embedded YAML parses and satisfies the selected Local Ignore role contract; this validation finishes before any staging file is created. Config core then publishes the complete bytes through [`classic_durable_publication::publish_if_absent`](classic-durable-publication.md) with `LockPolicy::none()`, reusing Durable Publication's same-directory staging, flush, sync, Unix `create_new` no-clobber fallback, and parent-directory durability reporting without creating `.prev` rollback state (ADR-0006). If another caller wins the publication race (`PublishIfAbsent::AlreadyExists`), its canonical file is preserved untouched. If `PublishIfAbsent::Published(publication)` reports `Durability::Unknown` via `into_durability()`, config core logs a warning and continues without aborting the load. Every caller rereads `CLASSIC Ignore.yaml` after the publish attempt, so parsing, identity, and the returned snapshot use the authoritative winner rather than a losing caller's default.

The successful publisher returns `LocalIgnoreYamlDataState::Generated` and appends a path-attributed `InstalledYamlDataDiagnosticKind::LocalIgnoreGenerated` diagnostic. Its role and candidate are absent because Local Ignore is not an update-eligible Main/game candidate. A concurrent loser returns `Existing` for the winner it reread and does not claim generation.

A valid installation returns `InstalledYamlDataLoadOutcome::Ready(InstalledYamlDataSnapshot)`. The snapshot exposes:

- the parsed `YamlDataCore` and requested typed game;
- the immutable `Arc<VersionRegistry>` built from the retained selected Main YAML document (or `VersionRegistry::embedded_arc()` when omitted) via `version_registry() -> &Arc<VersionRegistry>` ([ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md));
- the registered shared game-data role;
- Main and game provenance, schema versions, SHA-256 identities, and byte lengths through `main()` and `game_file()`;
- simplify-log removal entries parsed from the retained selected Main bytes through `simplify_remove_list()`, with empty and whitespace-only entries dropped;
- `LocalIgnoreYamlDataState::{Existing, Generated}` plus the exact authoritative Local Ignore SHA-256 identity and byte length (reset results additionally use `ResetToDefault`);
- structured cache, rejected-candidate, and Local Ignore generation/reset diagnostics.

Raw retained bytes and parsed YAML documents are not public APIs, and the snapshot's custom `Debug` output includes metadata only. Replacing any selected path after loading cannot change the snapshot's parsed data or identities.

`LocalIgnoreRecoveryPlan::snapshot_for_scan_preparation()` is a hidden,
workspace-only borrow used by `classic-scanlog-core`. It lets scan intake be
prepared before a user decision while leaving the consuming recovery plan
available for the later one-shot scan continuation. CXX bridge callers do not
use this seam, and it does not expose raw retained documents.

If retained Local Ignore bytes are invalid UTF-8, malformed YAML, or invalid for the selected game-data role, loading instead returns `InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(LocalIgnoreRecoveryPlan)`. The immutable plan retains the selected Main/game bytes and metadata, selected game-version mode, selected-Main default state, malformed path and exact-byte identity, and all selection plus malformed-content diagnostics. Valid defaults expose an identity; invalid or unavailable defaults remain explicitly unavailable for a future reset decision but never block the non-mutating Proceed Without Ignore path. Its custom `Debug` output exposes metadata only.

`LocalIgnoreRecoveryPlan::proceed_without_ignore()` consumes the plan and returns the already prepared snapshot without selection, rereads, generation, backup, or writes. The snapshot uses `LocalIgnoreYamlDataState::ProceedWithoutIgnore`, exposes the malformed installed identity for attribution, and supplies an empty `ignore_list` only to that in-memory operation. Main and game still come from the retained selection even if their paths changed while the caller decided. Because the malformed file is unchanged, a later installed load returns recovery required again.

`LocalIgnoreRecoveryPlan::reset_to_default()` is the consuming, synchronous reset decision and the explicit non-interruptible critical section used by later scan cancellation coordination. It acquires the config-owned installation-root `.classic-local-ignore-reset.lock` through [`classic_durable_publication::LockPolicy::at`](classic-durable-publication.md) (mapping `PublicationError::LockOpen` with `ErrorKind::NotFound` to `LocalIgnoreResetOutcome::Conflict` and other lock failures to `LocalIgnoreResetError::Lock`), rereads and byte-compares the canonical file with the malformed bytes retained by the plan, and returns `LocalIgnoreResetOutcome::Conflict` with expected/current identities when the file or its containing directory changed or disappeared. Conflict before backup publishes no backup or replacement. The zero-byte lock file is intentionally retained so concurrent processes never race lock-file deletion. Backup-directory creation and Unix ancestor-directory syncing remain owned by config core.

For an unchanged file, reset publishes the malformed bytes at a uniquely owned `CLASSIC Backup/YAML Data/Local Ignore/CLASSIC Ignore.yaml.<sha256>.<unique>.bak` path through [`classic_durable_publication::publish_verified_backup`](classic-durable-publication.md) with `VerifiedBackup::unique`. It synchronizes the complete staging file, uses a strict no-clobber durable final-name move (`fsync`-backed directory publication on Unix and write-through move on Windows), and rereads the owned backup for byte-exact verification; pre-existing regular files, symlinks, and directories are never reused as proof. It then stages and synchronizes the defaults retained from the selected Main snapshot, rechecks the canonical bytes immediately beside the publication boundary, and durably replaces the canonical path through rename plus directory `fsync` on Unix or a write-through replace move on Windows, without creating `.prev` rollback state. A late conflict retains the verified backup and returns its path. `LocalIgnoreResetResult` returns the reset-ready retained snapshot, canonical and backup paths, malformed/backup/replacement identities, `LocalIgnoreYamlDataState::ResetToDefault`, and an `InstalledYamlDataDiagnosticKind::LocalIgnoreReset` diagnostic. No Main, game, or default path is reselected or reopened.

`LocalIgnoreResetError` distinguishes unavailable retained defaults, lock/read/backup-directory failures, backup verification, and backup or replacement publication. Publication failures carry `LocalIgnoreResetPublicationStage::{Create, Write, Flush, Sync, Publish}` and occur before canonical replacement, so the malformed original remains authoritative while the verified backup may already exist. `ReplacementDurabilityUnknown` is a separate post-rename outcome: complete retained defaults are visible at the canonical path, but the Unix parent-directory durability barrier failed. It carries the canonical and verified-backup paths plus malformed, backup, and replacement identities so callers can recover without treating the operation as either a safe failure or a durable success.

`LocalIgnoreResetPublicationStage` is this crate's published *name* for the workspace's single stage vocabulary, [`classic_durable_publication::PublicationStage`](classic-durable-publication.md). This crate carries no stage definition of its own. Every variant, terminal `Publish` included, is spelled exactly as it always was, so the frozen CXX FFI enum and the Crash Log Scan Run contract's `LocalIgnoreResetFailureStage` alias of the same type are unchanged. The other caller of that vocabulary, `classic-user-settings-core`, names the same terminal stage `Replace`; the agreement here is therefore a fact about these two enums rather than a rule about callers, and a test pins it.

Aliasing rather than redeclaring does widen what this type offers by the shared type's own inherent API: `Hash`, `as_str()`, and `Display`. **`Display` and `Debug` do not render alike** — `as_str()`/`Display` produce the lowercase `"publish"` used for tokens, while `Debug` produces `Publish`. `LocalIgnoreResetError`'s messages interpolate `{stage:?}`, so they still read `at Publish`; a test pins that spelling precisely because a `{stage}` typo would now silently lowercase a published message rather than failing to compile. The CXX bridge does not derive its output from the widened surface.

`InstalledYamlDataLoadError::UnsupportedGame` is returned before cache or installation file access. `NoUsableSource { role, diagnostics }` identifies a required Main or game role after every allowed candidate is exhausted. Unrecoverable Local Ignore reads remain `LocalIgnoreRead`; malformed content is not a fatal error. `LocalIgnoreDefaultInvalid` rejects an unusable selected-Main template only when a missing Local Ignore must be generated; it does not replace a recovery-required outcome for an existing malformed file. `LocalIgnoreCreate` reports staging or no-clobber publication failure. `InvalidSelectedData` is retained on the error enum for compatibility; under single-pass strict role parsing ([ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md)), `YamlDataCore::from_parsed` assembly is infallible once Main, game, and Local Ignore records have been parsed, so malformed role data fails during candidate selection or Local Ignore recovery rather than final projection. No failure publishes a partial snapshot.

`load_installed_yaml_data_with_env` injects only cache-environment lookup for isolated tests and tooling. It never consults the developer's process cache when the caller supplies an isolated environment callback; bundled and Local Ignore paths always derive from the request's one installation root.

## Installed Help Popup Text

`load_installed_help_popup_main(installation_root: &Path) -> Result<InstalledHelpPopupMain, InstalledHelpPopupMainError>` (and its environment-injectable test twin `load_installed_help_popup_main_with_env`) loads `CLASSIC_Interface.help_popup_main` synchronously through the same **Installation Root** selector used by scans and update inspection ([ADR-0017](../adr/0017-single-installed-yaml-data-selector.md)):

- Candidate precedence is identical: `Updated` → absent-only read-only `Previous` (`.prev`, never promoted) → `Bundled` (`<installation_root>/CLASSIC Data/databases/CLASSIC Main.yaml`).
- Every candidate passes `client_schemas::MAIN_YAML` compatibility and single-pass strict Main role parsing (`yaml_role_parser::parse_main_yaml_strict`), plus a help-specific requirement that `CLASSIC_Interface.help_popup_main` is a non-empty string after trimming.
- A cached candidate lacking usable help text records an `InstalledYamlDataDiagnosticKind::InvalidRoleData` diagnostic, preserves the cache file untouched on disk, and falls back to `Bundled` without making help text a scan-blocking requirement.
- An empty `installation_root` or failure across every allowed candidate returns `InstalledHelpPopupMainError::NoUsableSource { diagnostics }`.
- `InstalledHelpPopupMain` exposes `text() -> &str`, `provenance() -> InstalledYamlDataProvenance`, and `diagnostics() -> &[InstalledYamlDataDiagnostic]`.

`classic-tui` and `classic-iced` call `load_installed_help_popup_main` directly via `spawn_blocking`, and `classic-gui` reaches it through `classic::config::load_help_popup_main(installation_root)`.

## Installed Version Registry (Main-Only Selector)

`load_installed_version_registry(installation_root: &Path) -> Result<InstalledVersionRegistry, InstalledVersionRegistryError>` (and its environment-injectable test twin `load_installed_version_registry_with_env`) loads an Installation Root's `Version_Registry` synchronously through the same Main-only selector pattern as `load_installed_help_popup_main*` ([ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md)):

- Candidate precedence is identical: `Updated` → absent-only read-only `Previous` (`.prev`, never promoted) → `Bundled` (`<installation_root>/CLASSIC Data/databases/CLASSIC Main.yaml`), with zero current-working-directory fallback.
- Every candidate passes `client_schemas::MAIN_YAML` compatibility and single-pass strict Main role parsing (`yaml_role_parser::parse_main_yaml_strict`), plus a requirement that `Version_Registry` is **present** (omitting `Version_Registry` records an `InstalledYamlDataDiagnosticKind::InvalidRoleData` diagnostic and falls back to the next candidate).
- An empty `installation_root` or failure across every allowed candidate returns `InstalledVersionRegistryError::NoUsableSource { diagnostics }`.
- `InstalledVersionRegistry` exposes `registry() -> &Arc<VersionRegistry>`, `into_registry(self) -> Arc<VersionRegistry>`, `provenance() -> InstalledYamlDataProvenance`, and `diagnostics() -> &[InstalledYamlDataDiagnostic]`.

`load_installed_version_registry_or_embedded(installation_root: &Path) -> Arc<VersionRegistry>` (and its environment-injectable test twin `load_installed_version_registry_with_env_or_embedded`) wrap this selector with shared fail-soft fallback to `VersionRegistry::embedded_arc()` (logging a warning on fallback). Consumed by `classic-scangame-core` (Game Setup workflow), `classic-scan-launch`, and `classic-scanlog-core` (discovery and FCX Mode setup); XSE Folder/log resolution takes an explicit `&VersionRegistry` under [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md).

## `YamlDataCore`

`YamlDataCore` is the main bulk-loaded configuration struct used by analysis-oriented code.

It combines values from:

- `CLASSIC Main.yaml`
- `CLASSIC {game}.yaml` (`Fallout4VR` uses `CLASSIC Fallout4.yaml`)
- `CLASSIC Ignore.yaml`

Representative field groups:

- CLASSIC metadata: `classic_version`, `classic_version_date`, `classic_records_list`
- game metadata: `game_root_name`, `game_version`, `xse_acronym`
- crashgen data: `crashgen_name`, `crashgen_latest_og`, `crashgen_ignore`, `crashgen_registry`
- warnings and UI text: `warn_noplugins`, `warn_outdated`, `autoscan_text`, and `mods_plugin_limit` (Main YAML `Mods_Warn.Mods_Plugin_Limit`, the Autoscan Report notice for a load order past the plugin limit)
- ignore lists: `game_ignore_plugins`, `game_ignore_records`, `ignore_list`
- suspect maps and mod DB maps stored as `IndexMap` to preserve YAML key order

Important methods:

- `from_yaml_content(main_content, game_content, ignore_content, game, selected_game_version) -> Result<YamlDataCore, ConfigError>`
- `get_crashgen_name(&self) -> &str`
- `get_crashgen_ignore(&self) -> &[String]`
- `get_game_root_name(&self) -> &str`

`YamlDataCore` owns the parsed shape of YAML Data; it does not decide which
files to read. There is no constructor that takes a directory list. Every
instance originates in one of the two owning operations above:

- `load_installed_yaml_data(request)` — the authoritative runtime path. It
  takes one installation root plus a typed `GameId` and applies compatibility,
  validation, fallback, Local Ignore generation, and recovery policy.
- `load_explicit_yaml_data(request)` — the mutation-free tooling and test path.
  It takes three complete file identities and applies no installation policy.

`from_yaml_content` remains for content-string tests. It reads no paths, so it
cannot reach installation layout, the update cache, or Local Ignore recovery.

## `CrashgenEntryRaw`

`CrashgenEntryRaw` is a transport struct for raw `Crashgen_Registry` data parsed from the game YAML.

Fields:

- `display_section: String`
- `ignore_keys: Vec<String>`
- `checks: Vec<String>` (deprecated inert compatibility metadata)
- `settings_rules_version: Option<u32>`
- `settings_rules: Option<CrashgenSettingsRules>`

This type is intentionally still raw. Downstream crates such as [`classic-scanlog-core`](../../business-logic/classic-scanlog-core) convert it into analysis-layer types. `settings_rules` carries Crashgen Expectations; `checks` is accepted for YAML compatibility but does not drive current scan-time behavior.

## `ConfigError`

Typed error enum used by `YamlDataCore::from_yaml_content`.

Variants:

- `ParseError { context, message }`
- `EmptyDocument(String)`

*(The unreachable `InvalidInput` and `IOError` variants retired under [ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md) and are locked out in `forbiddenExports`.)*

## Snapshot-Scoped Version Registry Backfill

Building a `YamlDataCore` (inside `load_installed_yaml_data`, `load_explicit_yaml_data`, or `YamlDataCore::from_yaml_content`) backfills crashgen name, latest crashgen version, XSE acronym, and game version from the snapshot's `VersionRegistry` (parsed from the same Main YAML document, or `VersionRegistry::embedded()` when `Version_Registry` is omitted), only when the game YAML sets `Game_Info.Main_Root_Name`.

The former crate-root registry-forwarding helpers (`resolve_registry_version_info`, `format_registry_game_version`, and `resolve_game_executable_name`) were deleted outright under [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md) and locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`). Callers now use `VersionRegistry::resolve_version_info`, `VersionRegistry::resolve_executable_name`, and `GameVersion::to_compact_string` in [`classic-version-registry-core`](classic-version-registry-core.md) directly against either an Installation Root snapshot or `VersionRegistry::embedded()`.

---

## Loading And Processing Flow

### Explicit YAML Data flow

1. Validate that the request's `GameId` has a registered `GameDataRole`; unsupported games fail before file I/O.
2. Read the exact Main, game, and Local Ignore paths once each synchronously via `std::fs::read`.
3. Retain each byte buffer and derive its SHA-256 and byte length.
4. Decode and merge each YAML stream from its retained bytes.
5. Enforce config-owned Main/game schema compatibility and run the single-pass strict role parsers (`ParsedMainYaml`, `ParsedGameYaml`, `ParsedIgnoreYaml`) across all three roles.
6. Assemble one `YamlDataCore` infallibly from the parsed role records (`YamlDataCore::from_parsed`) using the registered data key, caller-supplied game-version mode, and snapshot-owned `VersionRegistry`.
7. Return an immutable snapshot that owns the parsed model, registered role, retained bytes, and their identities.

## `YamlDataCore` flow

1. `load_installed_yaml_data`, `load_explicit_yaml_data`, and `YamlDataCore::from_yaml_content` parse and merge each YAML stream into a single mapping document.
2. The shared single-pass strict role parsers convert the merged `&Yaml` documents directly into typed `ParsedMainYaml`, `ParsedGameYaml` (including strict `&Yaml`-native `Crashgen_Registry` and `settings_rules`), and `ParsedIgnoreYaml` records without retaining raw `Yaml` ASTs or translating through `serde_json::Value` ([ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md)).
3. `YamlDataCore::from_parsed` assembles the combined model and applies metadata fallbacks from the snapshot's [`VersionRegistry`](classic-version-registry-core.md):
   - `crashgen_name`
   - `crashgen_latest_og`
   - `xse_acronym`
   - `game_version`
4. If `Game_Info.CRASHGEN_Ignore` is absent, `YamlDataCore::from_parsed` falls back to `Crashgen_Registry.<selected|default>.ignore_keys`.

The exact consumed keys and merge rules are documented in [`classic-config-core-yaml-schema.md`](classic-config-core-yaml-schema.md).

One subtle rule from the implementation: explicit values already present in `Game_Info` win over registry fallback values, and an explicit empty `Game_Info.CRASHGEN_Ignore: []` counts as configured so registry fallback does not run.

---

## Error Handling Model

The crate uses distinct error styles depending on API family.

### Explicit YAML Data

`load_explicit_yaml_data()` returns `ExplicitYamlDataLoadError`. It preserves the typed game or file role and exact requested path wherever applicable, and it separates filesystem, UTF-8, YAML parsing, and role-validation failures. Strict role-parsing failures are returned as `InvalidRoleData` attributed to the offending role and path. The loader does not hide a failed explicit source behind fallback.

## `YamlDataCore`

`YamlDataCore::from_yaml_content` returns `Result<YamlDataCore, ConfigError>`.

Use `ConfigError` when you need to distinguish:

- YAML syntax errors or strict structural/role validation failures (`ParseError { context, message }`)
- empty YAML documents (`EmptyDocument(String)`)

Malformed structured sections (including `Mods_CONF`, `Mods_CORE`, `Mods_FREQ`, `Mods_SOLU`, `Crashlog_Error_Check`, `Crashlog_Stack_Check`, and `Crashgen_Registry` / `settings_rules`) fail strictly with path-contextualized errors rather than being silently skipped or defaulted ([ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md)). Only `Mods_CONF` duplicate canonical pairs remain non-fatal deduplication with a warning log.

---

## Synchronous Execution And Runtime Notes

`classic-config-core` is fully synchronous and carries zero dependency on `tokio`, `anyhow`, or `serde_json` ([ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md); enforced by `tests/integration_tests/dependency_boundary.rs`).

- Every file-reading entry point (`load_installed_yaml_data`, `inspect_installed_yaml_data`, `load_installed_help_popup_main`, `load_installed_version_registry`, `load_explicit_yaml_data`, `read_game_local_facts`, `install_atomic`, `rollback`) is synchronous. Installed selection and Local Ignore reset are synchronous by design so the reset critical section cannot be interleaved.
- Callers executing on the shared Tokio runtime owned by [`classic-shared-core`](../../foundation/classic-shared-core) invoke blocking config operations via `spawn_blocking` when needed (for example interactive frontend help-text reads).
- The CXX bridge calls synchronous `classic-config-core` helpers directly without runtime hops.

---

## Related Crates And Integration Points

- [`classic-shared-core`](classic-shared-core.md) - `GameId`, OS cache root (`path_core`), and stateless in-memory YAML parsing (`parse_yaml_content`), document merging (`merge_yaml_documents`), stateless `YamlOperations`, and `schema_version` compatibility ([ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md); the former `classic-settings-core` re-export facade retired in issue #257)
- [`classic-durable-publication`](classic-durable-publication.md) - staging, verified backup, cross-process locking (`LockPolicy`), and atomic publish sequence for the Local Ignore reset critical section (backup location, conflict policy, and lock path stay in this crate), no-clobber `publish_if_absent` for missing Local Ignore creation, plus `install_verified`, `rollback_installed`, the `.prev` rollback generation, and the shared install lock underneath `install_atomic` and `rollback`
- [`classic-vocabulary`](classic-vocabulary.md) - the Vocabulary Token contract this crate implements for its Installed YAML Data and Local Ignore enums
- [`classic-version-registry-core`](../../business-logic/classic-version-registry-core) - version metadata and fallback resolution
- [`classic-update-core`](classic-update-core.md) - YAML Data Update Channel; drives `install_atomic` and `rollback` against the YAML cache location owned here
- [`classic-scanlog-core`](../../business-logic/classic-scanlog-core) - consumes `InstalledYamlDataSnapshot` (`YamlDataCore` and `CrashgenEntryRaw`) directly during Crash Log Scan Run execution, and evaluates the crashgen rule model through `CrashgenSettingsAnalyzer` ([ADR-0031](../adr/0031-collapse-scanlog-discovery-and-scan-run-middlemen.md))
- [`classic-cpp-bridge`](../../cpp-bindings/classic-cpp-bridge) - bridges `locate_installation_root` (`classic::config::locate_installation_root`), `InstallationRootNotFound::format_for_app` (`classic::config::format_installation_root_not_found`), and `load_installed_help_popup_main` (`classic::config::load_help_popup_main`) synchronously to C++ frontends (`save_local_yaml_paths` retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md))

In practice, `classic-config-core` is the data-loading layer between raw YAML files and higher-level analysis, frontend, and CXX bridge code.

---

## Usage Examples

### Load three exact tooling files

```rust
use classic_config_core::{ExplicitYamlDataRequest, load_explicit_yaml_data};
use classic_shared_core::GameId;
use std::path::PathBuf;

# fn example() -> Result<(), classic_config_core::ExplicitYamlDataLoadError> {
let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
    main_path: PathBuf::from("fixtures/CLASSIC Main.yaml"),
    game_path: PathBuf::from("fixtures/CLASSIC Fallout4.yaml"),
    ignore_path: PathBuf::from("fixtures/CLASSIC Ignore.yaml"),
    game: GameId::Fallout4VR,
    selected_game_version: "VR".to_string(),
})?;

assert_eq!(snapshot.yaml_data().classic_version, "9.1.0");
println!("Main SHA-256: {}", snapshot.main_identity().sha256_hex());
# Ok(())
# }
```

The paths may use arbitrary fixture or tooling filenames. Their basenames and directories do not participate in role selection; the request fields declare each role, and the document content must validate for that role.

### Load the three-file YAML dataset from an installation

Runtime callers name one installation root and a typed game. There is no
positional directory-vector entry point: layout resolution, candidate
selection, and Local Ignore policy all belong to this operation.

```rust
use classic_config_core::{InstalledYamlDataLoadOutcome, InstalledYamlDataLoadRequest, load_installed_yaml_data};
use classic_shared_core::GameId;
use std::path::PathBuf;

# fn example() -> Result<(), classic_config_core::InstalledYamlDataLoadError> {
let outcome = load_installed_yaml_data(InstalledYamlDataLoadRequest {
    installation_root: PathBuf::from("C:/CLASSIC"),
    game: GameId::Fallout4,
    selected_game_version: "auto".to_string(),
})?;

let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
    // Malformed Local Ignore is an expected outcome, not an error: the caller
    // must choose Proceed Without Ignore or Reset To Default.
    return Ok(());
};

let yaml = snapshot.yaml_data();
println!("CLASSIC version: {}", yaml.classic_version);
println!("Crashgen: {}", yaml.get_crashgen_name());
println!("Game root name: {}", yaml.get_game_root_name());
# Ok(())
# }
```

Layout resolved from that installation root:

```text
C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml
C:/CLASSIC/CLASSIC Data/databases/CLASSIC Main.yaml
C:/CLASSIC/CLASSIC Data/databases/CLASSIC Fallout4.yaml
```

Fallout 4 VR selects the shared `CLASSIC Fallout4.yaml` game file. An
unregistered game returns a typed unsupported-game error rather than
constructing a filename from an arbitrary string.

## Contributor Notes And Known Limits

- `YamlDataCore` is a broad data container with many public fields; consumers often read fields directly instead of going through accessor methods.
- The source documents a 15-30x speedup claim for parallel loading, but this page does not restate that as a benchmark guarantee.
- the stable YAML shape contract now lives in [`classic-config-core-yaml-schema.md`](classic-config-core-yaml-schema.md)

If you extend the crate, update this document when you change:

- exported types or re-exports
- explicit request, snapshot, identity, role-validation, or mutation-free behavior
- the installation layout `load_installed_yaml_data` resolves
- fallback precedence between YAML and version registry data
- runtime assumptions
- behavior that frontends or the CXX bridge depend on

---

## Crashgen rule model

The crashgen rule model lives in `classic-config-core::crashgen_rules` (module `src/crashgen_rules.rs`, absorbed from the former `classic-crashgen-settings-core` crate in v9.1.0 Phase 2). `lib.rs` re-exports the full rule-model surface via `pub use crashgen_rules::*;`, so downstream callers use the flat `classic_config_core::` path.

This section defines the shared Rust rule model used for crashgen settings validation and documents the core evaluator that higher layers call. It is pure business-logic code with no YAML loading, report formatting, UI, FFI, or Tokio runtime ownership — those concerns live in the config loaders, scanlog/scangame orchestrators, and the CXX bridge. The model is the sole behavioral source for per-crashgen expectations; legacy `Crashgen_Registry.*.checks` metadata and scanlog `CheckId` routing are not behavioral inputs.

### Purpose and scope

Use the crashgen rule model when you need to:

- represent crashgen settings rules as typed Rust data
- evaluate those rules against installed plugins, section-aware settings, config layout facts, and optional crashgen version data
- share one rule model across config loading, scanlog analysis, and TOML/config validation
- build or transform `CrashgenSettingsRules` values in tests or registry builders

Do not use this module for parsing TOML settings files, formatting final autoscan reports, deciding game-version family ownership for scan-time config building, or creating a Tokio runtime. Those live in sibling modules and the [`classic-scanlog-core`](classic-scanlog-core.md) / [`classic-scangame-core`](classic-scangame-core.md) crates.

### Rule model types

- `CrashgenSettingsRules` - top-level rules block with `version`, `preflight`, and `checks`
- `CrashgenSettingsSnapshot` - section-aware setting values used by rule evaluation
- `PreflightRule` and `PreflightAction` - early rules that emit notices/issues before setting checks run
- `CheckRule` - one setting expectation with target metadata, predicate, and messages
- `RuleTarget` - section/key/value-type metadata for a setting check
- `RuleMessages` - fail/fix/pass message templates
- `Predicate` - condition tree used by both preflight and check rules
- `ExpectedValue` and `TargetValueType` - typed expectation model

### Evaluation types

- `EvaluationContext` - caller-provided facts used during evaluation
- `EvaluationOutcome` - one emitted notice, issue, or success
- `EvaluationResult` - ordered outcomes plus `skip_remaining`
- `OutcomeKind` - `Notice`, `Issue`, or `Success`

### Supporting enums

- `RuleSeverity` - `Info`, `Warning`, `Error`
- `PreflightActionKind` - `NoticeAndSkipRemaining`, `Notice`, `Issue`
- `ConfigLayout` - `Og`, `Vr`, `Unknown`
- `AutoscanReportPlacement` - `Settings` (default) or `ErrorInformation` (promoted destination)

*(The deprecated `RuleReportBucket` alias retired under [ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md).)*

### Main function

- `evaluate_rules(rules, context) -> EvaluationResult`

### Crashgen Expectation Parser

Under [ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md), the **Crashgen Expectation Parser** lives crate-internally inside `crashgen_registry_yaml::parse_crashgen_registry(&Yaml)` and parses `Crashgen_Registry.*.settings_rules` directly from `&yaml_rust2::Yaml` in a single strict pass (the former `crashgen_expectation_parser` module, `parse_crashgen_expectations`, `CrashgenExpectationParseResult`, `CrashgenExpectationParseDiagnostic`, and lossy `yaml_to_json` carrier translation were retired).

Parser behavior is strict and fail-fast: non-string mapping keys, wrong types, missing required fields, and invalid values fail with `Crashgen_Registry.<name>.settings_rules...` path context rather than being silently skipped or defaulted. `settings_rules.version` wins over the sibling `settings_rules_version`, which in turn wins over default `1`; invalid versions fail strictly.

Canonical YAML Data field names are `placement` for Autoscan Report Placement and `target.type` for target value type; compatibility aliases `bucket` and `target.value_type` remain accepted under [ADR-0003](../adr/0003-autoscan-report-placement-yaml-data.md). Precedence is valid canonical key first, then valid compatibility alias when the canonical key is absent, then the default (`AutoscanReportPlacement::Settings` / `TargetValueType::Bool`) when both are absent. Any present key with an invalid or wrong-typed value fails fast rather than falling back silently.

### `CrashgenSettingsRules`

Top-level model shared between config loading and validation layers. Fields:

- `version: u32`
- `preflight: Vec<PreflightRule>`
- `checks: Vec<CheckRule>`

The module does not interpret `version` beyond storing it — today it is schema metadata carried from upstream loaders.

### `Predicate`

Condition tree used to decide whether a rule applies. Variants:

- `Always`
- `PluginAny(Vec<String>)`
- `ConfigLayoutIs(ConfigLayout)`
- `CrashgenVersionLt((u32, u32, u32))`
- `All(Vec<Predicate>)`
- `Any(Vec<Predicate>)`
- `Not(Box<Predicate>)`

Source-visible behavior:

- `PluginAny` compares against `EvaluationContext.installed_plugins` after trimming and lowercasing the predicate entries at evaluation time
- `ConfigLayoutIs` is strict equality against the caller-provided `ConfigLayout`
- `CrashgenVersionLt` returns `false` when `crashgen_version` is `None`, so callers that cannot provide a real detected version safely skip version-gated rules
- `All`, `Any`, and `Not` compose recursively

### `EvaluationContext`

The only input to the evaluator besides the rules. Fields:

- `crashgen_name: String`
- `display_section: String`
- `installed_plugins: HashSet<String>`
- `settings: CrashgenSettingsSnapshot`
- `config_layout: ConfigLayout`
- `crashgen_version: Option<(u32, u32, u32)>`

Contributor notes:

- `installed_plugins` is expected to contain lowercase DLL/plugin names; downstream callers such as scanlog build it that way
- `settings` is section-aware; `evaluate_rules()` looks up by `RuleTarget.section` and `RuleTarget.key`
- `CrashgenSettingsSnapshot` normalizes section names by trimming whitespace, accepting either `Compatibility` or `[Compatibility]`, and comparing case-insensitively after removing one bracket pair
- setting keys are trimmed but otherwise exact and case-sensitive
- `final_settings()` iterates in Crash Log order: unscoped settings first, then each section and its keys in first-appearance order, with a replaced value keeping its key's original position. Disabled Setting Notices follow this order, so it is what makes an Autoscan Report reproducible across runs
- unscoped settings do not satisfy sectioned Crashgen Expectations; missing targeted sections or settings produce no outcome

### `PreflightRule` and `PreflightAction`

Preflight rules run before check rules. Fields:

- `PreflightRule`: `id`, `when`, `action`
- `PreflightAction`: `kind`, `bucket`, `severity`, `message`, `fix`

`PreflightAction.bucket` is a deprecated compatibility field name that carries an `AutoscanReportPlacement` value. New YAML Data payloads should call this concept `placement`; the Rust field name stays `bucket` for one transition.

`AutoscanReportPlacement` meanings:

- `Settings` - default settings-related destination used by ordinary checks and preflight notices
- `ErrorInformation` - promoted destination for notices or issues that callers want to render under `Error Information`

`PreflightActionKind` meanings:

- `NoticeAndSkipRemaining` - emit a notice and stop before all remaining checks
- `Notice` - emit a notice and continue
- `Issue` - emit an issue and continue

### `CheckRule`

Models one expected setting value. Fields: `id`, `target: RuleTarget`, `when: Predicate`, `expect: ExpectedValue`, `messages: RuleMessages`, `severity: RuleSeverity`.

Important behavior:

- a check rule only runs when its predicate is true
- if the target key is missing from `context.settings`, the rule is skipped silently
- a failed expectation emits an `Issue`
- a passing expectation emits a `Success` only when `messages.pass` is present

### `ExpectedValue`, `TargetValueType`, and value matching

Supported expected values: `ExpectedValue::Bool(bool)`, `ExpectedValue::Int(i64)`, `ExpectedValue::String(String)`, `ExpectedValue::Any`.

Supported target types: `TargetValueType::Bool`, `TargetValueType::Int`, `TargetValueType::String`.

Matching behavior from `value_matches()`:

- bool parsing accepts `true/1/yes/on` and `false/0/no/off`
- int parsing trims and parses as `i64`
- string comparisons compare trimmed current values to the expected string
- `ExpectedValue::Any` (authored as `expect.any: true`) matches any valid value for `target.value_type` (valid bool, valid `i64`, or non-empty trimmed string)
- if `target.value_type` and `expect` differ, the evaluator still falls back to matching on the `ExpectedValue` variant instead of erroring

### `EvaluationOutcome` and `EvaluationResult`

`EvaluationOutcome` is the emitted result unit. Fields: `id`, `kind`, `bucket`, `severity`, `message`, `fix`, `section`, `setting`, `expected`, `actual`. `EvaluationOutcome.bucket` is the same deprecated compatibility field name carrying an `AutoscanReportPlacement` value.

`EvaluationResult` contains:

- `outcomes: Vec<EvaluationOutcome>` in evaluation order
- `skip_remaining: bool`

There is no separate summary or error channel. Callers interpret `outcomes` directly.

### Parse helpers on enums

- `RuleSeverity::parse(&str) -> Option<RuleSeverity>`
- `ConfigLayout::parse(&str) -> Option<ConfigLayout>`
- `TargetValueType::parse(&str) -> Option<TargetValueType>`
- `PreflightActionKind::parse(&str) -> Option<PreflightActionKind>`
- `AutoscanReportPlacement::parse(&str) -> Option<AutoscanReportPlacement>`

These return `None` for unsupported strings. Useful in loaders and parsers, but they do not report detailed parse errors.

### Rule evaluation flow

The source-visible evaluation order:

1. Start with an empty `EvaluationResult`.
2. Evaluate all `preflight` rules in declaration order.
3. For each matching preflight rule: render `message` and optional `fix`, emit a `Notice` or `Issue` outcome based on `PreflightActionKind`, copy `PreflightAction.bucket` / Autoscan Report Placement into the emitted `EvaluationOutcome`.
4. If a preflight action is `NoticeAndSkipRemaining`, set `skip_remaining = true` and return immediately.
5. Evaluate all `checks` in declaration order.
6. For each matching check rule: look up `context.settings[rule.target.key]`, skip the rule if the key is absent, compare the current value to `expect`, emit an `Issue` on mismatch, emit a `Success` on match only when `messages.pass` exists, emit `AutoscanReportPlacement::Settings` for those check outcomes.
7. Return the ordered `EvaluationResult`.

Template rendering is intentionally small in scope. `apply_template()` only replaces `{crashgen_name}`, `{display_section}`, and `{setting}`. If `display_section` is empty, the evaluator substitutes `[Compatibility]`.

### Error handling model for the rule evaluator and parser

The rule evaluator does not expose a dedicated error enum and `evaluate_rules()` is intentionally infallible. Contributor-facing implications:

- enum parse helpers return `Option<_>`, not `Result<_>`
- malformed or incomplete Crashgen Expectation payloads are rejected strictly with path-contextualized errors during single-pass `&Yaml` parsing inside `classic-config-core` ([ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md)) rather than filtered or defaulted
- missing settings do not produce an evaluator error; the corresponding check is skipped
- unsupported template tokens remain unchanged because only three placeholders are recognized

Structural validation of rule definitions belongs to the internal `&Yaml` Crashgen Expectation Parser in `crashgen_registry_yaml.rs`, not the evaluator.

### Current ownership boundaries

The rule model is shared infrastructure. It owns the typed rule model and evaluator, but not the higher-level meaning of every fact.

`ConfigLayout` still includes `Vr`, and the evaluator fully supports `Predicate::ConfigLayoutIs(ConfigLayout::Vr)`. Current source-backed usage differs by downstream crate:

- in [`classic-scanlog-core`](classic-scanlog-core.md), `crash_log_document::parse` currently sets `ConfigLayout::Og` when a detected game version parses and `ConfigLayout::Unknown` otherwise; it does not use `Vr` as the primary OG/VR selector
- scanlog currently treats `ConfigLayout` mostly as a coarse valid/invalid fact for settings evaluation
- OG/VR selection for scanlog is handled earlier during Version Registry-backed config building, not inside this evaluator
- in [`classic-scangame-core`](classic-scangame-core.md), TOML validation still infers `Og` vs `Vr` from the config file path and passes that fact into `EvaluationContext`

Keep `Vr` support intact unless the downstream callers and rule schema are changed together.

### YAML ownership for the rule schema

- `classic-config-core` (this crate) parses `Crashgen_Registry.*.settings_rules` directly from `&yaml_rust2::Yaml` into `CrashgenSettingsRules` via `CrashgenEntryRaw`; those rules, not deprecated `checks`, drive scanlog/scangame validation
- keep the rule-model module focused on typed evaluation, not CXX bridge wrappers or TOML settings parsing

### Rule-model usage example

```rust
use classic_config_core::{
    AutoscanReportPlacement,
    CheckRule, ConfigLayout, CrashgenSettingsRules, CrashgenSettingsSnapshot,
    EvaluationContext, ExpectedValue, Predicate, PreflightAction, PreflightActionKind,
    PreflightRule, RuleMessages, RuleSeverity, RuleTarget, TargetValueType, evaluate_rules,
};
use std::collections::HashSet;

let rules = CrashgenSettingsRules {
    version: 1,
    preflight: vec![PreflightRule {
        id: "addictol_skip".to_string(),
        when: Predicate::PluginAny(vec!["addictol.dll".to_string()]),
        action: PreflightAction {
            kind: PreflightActionKind::NoticeAndSkipRemaining,
            bucket: AutoscanReportPlacement::ErrorInformation,
            severity: RuleSeverity::Info,
            message: "Addictol detected - skipping {crashgen_name} checks".to_string(),
            fix: None,
        },
    }],
    checks: vec![CheckRule {
        id: "f4ee_enabled".to_string(),
        target: RuleTarget {
            section: "Compatibility".to_string(),
            key: "F4EE".to_string(),
            value_type: TargetValueType::Bool,
        },
        when: Predicate::PluginAny(vec!["f4ee.dll".to_string()]),
        expect: ExpectedValue::Bool(true),
        messages: RuleMessages {
            fail: "{setting} is disabled".to_string(),
            fix: Some("Enable the compatibility toggle.".to_string()),
            pass: Some("{setting} is enabled".to_string()),
        },
        severity: RuleSeverity::Warning,
    }],
};

let mut installed_plugins = HashSet::new();
installed_plugins.insert("f4ee.dll".to_string());

let mut settings = CrashgenSettingsSnapshot::new();
settings.insert("Compatibility", "F4EE", "false".to_string());

let context = EvaluationContext {
    crashgen_name: "Buffout 4".to_string(),
    display_section: "[Compatibility]".to_string(),
    installed_plugins,
    settings,
    config_layout: ConfigLayout::Og,
    crashgen_version: Some((1, 28, 6)),
};

let result = evaluate_rules(&rules, &context);

assert!(!result.skip_remaining);
assert_eq!(result.outcomes.len(), 1);
assert_eq!(result.outcomes[0].message, "F4EE is disabled");
```

Note the import path: the types come from `classic_config_core::`, not the former `classic_crashgen_settings_core::` path.

### Rule-model contributor notes and known limits

- The rule-model public surface is whatever stays `pub` in `src/crashgen_rules.rs` and is re-exported from `lib.rs`; there are no facade modules or selective re-exports.
- The evaluator is synchronous and runtime-agnostic.
- Rule lookup uses both `RuleTarget.section` and `RuleTarget.key`; section-scoped settings with the same key name do not collide.
- `CrashgenVersionLt` treats a missing crashgen version as non-matching so local-file scans do not apply version-gated advice without evidence.
- Only `{crashgen_name}`, `{display_section}`, and `{setting}` are recognized in message templates.
- There is no built-in loader validation API; schema validation currently happens upstream inside the same crate.
- `classic-scanlog-core` still consumes this rule model even though its current `ConfigLayout` use is mostly `Og` vs `Unknown`.

If you extend the rule model, update this section when you change:

- public types or enum variants in `src/crashgen_rules.rs`
- accepted Crashgen Expectation field names or compatibility aliases in `src/crashgen_registry_yaml.rs`
- predicate semantics or evaluation order
- value-coercion rules in `value_matches()`
- template placeholder behavior
- `ConfigLayout` ownership expectations across config, scanlog, and scangame layers

## Shippable schema metadata

The `client_schemas` module owns the accepted schema ranges for first-party
shippable YAML files:

- `MAIN_YAML` — accepted range for `CLASSIC Main.yaml`
- `GAME_FALLOUT4_YAML` — accepted range for `CLASSIC Fallout4.yaml`
- `shippable_schema_entries()` — returns `ShippableSchemaEntry { file_name, accepted }`
  for the current first-party shippable set, pairing each canonical file name
  with its governing `SchemaCompat`

The entry carries a **file name only**, never a resolvable bundled or cache
path. Selection is owned by `installed_yaml_data`, so handing update callers a
path here would let them reopen an Installed YAML Data candidate under their
own policy.

`classic-update-core` consumes `shippable_schema_entries()` for the first-party
YAML Data Update Channel so native callers do not duplicate the file list or
schema ranges. If a new first-party shippable YAML file is added, update this
metadata and the schema drift guard together.

### Client schema ranges loader (Rust-only)

`client_schema_ranges` loads `CLASSIC Data/databases/client-schema-ranges.yaml`,
the publish metadata that pairs each shippable file name with the
`[min_client_schema, max_client_schema]` range advertised in the YAML Data
`manifest.json`:

- `load_client_schema_ranges(path)` / `parse_client_schema_ranges(text)` return
  `Vec<ClientSchemaRange { name, client_schemas_const, min_client_schema,
  max_client_schema }>` in file order, with both bounds parsed as
  `SchemaVersion`
- the first violation is returned as `ClientSchemaRangesError`: not exactly one
  YAML document, no top-level `files` list, an entry that is not a mapping or
  has no string `name`, a non-string `client_schemas_const`, a missing or
  unquoted bound, a bound `SchemaVersion` refuses, or `min > max`

The cache-basename and duplicate-name rules for `name` belong to
`classic-update-core` (`yaml_update::validate_cache_file_name`). The schema drift
guard reads the ranges through this loader, and the `cargo xtask yaml-data`
publish tooling mirrors its rules, pinned by an agreement test. The loader is not
on the C++ bridge.

### Retirement of the former `shippable` module tree

Under [ADR-0017](../adr/0017-single-installed-yaml-data-selector.md) (tightening [ADR-0006](../adr/0006-rust-owns-installed-yaml-data.md)), the former crate-private `shippable` module tree (`loader`, `main_version`, `main_help`) and all of its re-exports (`CandidateRejection`, `YamlLoadError`, `MainYamlVersionError`, `MainYamlHelpError`, `load_main_yaml_version*`, `load_help_popup_main*`) were deleted outright with no deprecated shims:

- `installed_yaml_data` is the sole on-disk selector for **Installed YAML Data** across the workspace, including [`load_installed_help_popup_main`](#installed-help-popup-text) for help popup prose.
- Release-SemVer shape validation for `CLASSIC_Info.version` (`validate_release_semver_shape`) lives privately inside the crate-internal `yaml_role_parser` module for single-pass strict Main role parsing.
- `client_schemas::shippable_schema_entries()` declares canonical first-party filenames directly without `ShippableFile`.
- `cargo xtask scan-run-contract`'s `forbiddenExports` audit locks out the retired `shippable`, `generation`, and `self_heal` symbols (`pub mod shippable`, `load_shippable_yaml`, `load_shippable_yaml_with_env`, `ShippableFile`, `LoadedShippable`, `LoadSource`, `load_main_yaml_version`, `load_help_popup_main_with_bundled_dir`, `YamlLoadError`, `FileGenerator`, and `self_heal`) so they cannot reappear on `classic-config-core`.

### Retirement of legacy registry-forwarding helpers (ADR-0023)

Under [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md), `resolve_registry_version_info`, `format_registry_game_version`, and `resolve_game_executable_name` were deleted from `yamldata` and `classic-config-core`'s crate root and locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`). All canonical game-key normalization, version lookup, compact formatting, and executable-name resolution now live directly on `VersionRegistry` and `GameVersion` in [`classic-version-registry-core`](classic-version-registry-core.md).

### Single-pass strict parsing and retired exports (ADR-0030)

Under [ADR-0030](../adr/0030-single-pass-yaml-data-parsing.md), YAML Data validation, parsing, and Crashgen Expectation interpretation were unified into a single strict `&yaml_rust2::Yaml` pass, `load_explicit_yaml_data` became synchronous (`std::fs::read`), and `classic-config-core` dropped `serde_json`, `tokio`, and `anyhow`. The deleted `crashgen_expectation_parser` module (`parse_crashgen_expectations`, `CrashgenExpectationParseResult`, `CrashgenExpectationParseDiagnostic`), `yaml_to_json`, deprecated `RuleReportBucket`, and unreachable `ConfigError::{InvalidInput, IOError}` variants are locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`).

### Constructable metadata value records (ADR-0033)

Under [ADR-0033](../adr/0033-constructable-scan-presentation-metadata-records.md), `InspectedYamlDataFile::new` (`pub const fn`) and `InstalledYamlDataDiagnostic::new` (`pub fn`) allow downstream consumers and presentation tests (reached through `classic-scanlog-core::scan_run::contract` re-exports) to assemble plain cloned Installed YAML Data metadata values purely in memory without touching disk or Durable Publication. Private fields and existing getters are unchanged, and capability-bearing types (`InstalledYamlDataInspection`, `InstalledYamlDataSnapshot`, `LocalIgnoreRecoveryPlan`, `LocalIgnoreResetResult`) remain strictly opaque and unforgeable.
