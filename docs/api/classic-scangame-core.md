# `classic-scangame-core` API Guide

Contributor-facing guide to [`business-logic/classic-scangame-core`](../../business-logic/classic-scangame-core).

Reference: [`AGENTS.md`](../../AGENTS.md), [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md), [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md).

---

## Purpose And Scope

`classic-scangame-core` is the pure-Rust business-logic owner of:

- **Game Setup Intake** (`game_setup_intake`): read-only path detection, version-registry lookup, executable/documents/XSE/Address Library checks, required actions, and consent-gated `GameSetupPathUpdate` proposals
- **Game Setup Workflow** (`game_setup_workflow`): unified orchestration for interactive frontends (`classic-gui` via `classic-cpp-bridge`, `classic-iced`, `classic-tui`) combining settings-backed intake, internal **XSE Folder** log resolution, unpacked DDS and BA2 `DX10` texture dimension compliance during `SCAN GAME FILES`, canonical **Game Setup Report** publishing, active-game XSE loader metadata, manual Game/Documents path validation (including restricted-location checks on both folders), and caller-consented accepted-path **User Settings Update** assembly (`game_executable` normalization + `ini_folder` sync)
- **Game Setup Report** (`game_setup_report`): canonical `# Game Files Scan Report` Markdown assembly and **Durable Publication** persistence (`<Installation Root>/Game Setup Reports/GameFiles-YYYY-MM-DD-HH-MM-SS.md`, separated from **Autoscan Reports** per [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md))
- **Texture Dimension Compliance** (`texture_compliance`): cross-platform pure-Rust header readers for unpacked `.dds` textures and Bethesda BA2 `DX10` archives (versions 1, 2, 3, 7, and 8; zero C++ / `directxtex` / `ba2` dependencies), validating that every texture's width and height are non-zero multiples of 4 without requiring square textures
- **XSE Folder & Log Resolution** (`xse_folder`): resolving **XSE Folder** and XSE log paths directly from read-only **Game Local Facts** (`classic-config-core`) and the active **Version Registry**, with absorbed internal XSE metadata and game/documents path discovery (`classic-xse-core` and `classic-path-core` retired under [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md))
- **FCX Mode Configuration Checks** (`check_fcx_config_issues`, `ConfigIssue`, `IssueSeverity`, `FcxConfigError`): one fallible entry point hiding private `config_cache` and `mod_ini` internals

Legacy zero-caller modules (`orchestrator`, `game_report`, `crashgen_orchestrator`, `toml`, `enb`, `logs`, `wrye`, `xse`, `config`, `integrity`, `ba2`, `unpacked`, `IniValidator`, `ScanGameError`) were retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md) and locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`). Cross-platform multiple-of-4 texture dimension compliance (`#420`) is implemented in `texture_compliance` and wired into `run_game_setup_scan_and_write_report*`.

---

## Public Surface

### 1. Read-Only Game Setup Intake (`game_setup_intake`)

`GameSetupIntake` never opens, mutates, or persists **User Settings** and never writes to disk (structurally enforced by `tests/game_setup_intake_read_only.rs`):

- `GameSetupIntake::new(game_id, selected_game_version)`
- `GameSetupIntake::from_user_settings(&GameSetupSettings)`
- `.with_game_root(...)`, `.with_game_exe_path(...)`, `.with_docs_root(...)`, `.with_mods_root(...)`, `.with_custom_scan_input(...)`, `.with_papyrus_log_path(...)`, `.with_xse_log_path(...)`, `.with_version_registry(Arc<VersionRegistry>)` (defaults to `VersionRegistry::embedded()` when unset; [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md))
- `.run() -> GameSetupIntakeResult`
- `game_setup_needs_path_detection(game_path, docs_path)`
- `normalize_game_setup_version_selection(value)`

Vocabulary enums (all implementing `classic_vocabulary::Vocabulary`):

- `GameSetupIntakeStatus` (`ready`, `action_required`, `fatal_error`)
- `GameSetupCheckKind` (`game_path`, `documents_path`, `registry_metadata`, `executable_version`, `executable_hash`, `installation_location`, `documents_folder`, `xse_loader`, `xse_version`, `xse_loader_version`, `address_library`, `xse_script_hashes`, `texture_dimensions`)
- `GameSetupCheckState` (`passed`, `failed`, `warning`, `skipped`, `unsupported`, `action_required`)
- `GameSetupRequiredAction` (`choose_game_path`, `choose_documents_path`, `choose_game_version`)
- `GameSetupPathUpdateKind` (`game_root`, `docs_root`)

### 2. Unified Game Setup Workflow (`game_setup_workflow`)

Interactive frontends call the workflow surface instead of re-assembling settings open, XSE log lookup, report writing, loader naming, restricted-path validation, and accepted-path `UserSettingsUpdate` construction:

- `run_game_setup_intake_from_settings(installation_root, &GameSetupSettings) -> GameSetupIntakeResult`
- `run_game_setup_intake_for_installation(installation_root) -> GameSetupIntakeResult`
- `run_game_setup_scan_and_write_report(installation_root, GameSetupSettings) -> GameSetupScanOutcome` (async)
- `run_game_setup_scan_and_write_report_for_installation(installation_root) -> GameSetupScanOutcome` (async)
- `run_game_setup_scan_and_write_report_for_installation_sync(installation_root) -> GameSetupScanOutcome`
- `game_setup_xse_name(game: GameId) -> &'static str`
- `game_setup_xse_loader_name(game: GameId) -> &'static str`
- `normalize_game_executable_path(saved_exe, game_root, fallback_exe_name) -> Option<PathBuf>`
- `validate_game_setup_paths(game: GameId, game_root: Option<&str>, docs_root: Option<&str>) -> GameSetupPathsValidation`
- `normalize_accepted_game_setup_paths(game, selected_version, game_root, docs_root, existing_game_executable) -> AcceptedGameSetupPaths`
- `build_accepted_game_setup_paths_update(game, selected_version, game_root, docs_root, existing_game_executable) -> UserSettingsUpdate`

Key contracts:

- **Installed Version Registry anchoring (ADR-0023)**: `run_game_setup_intake_from_settings` (and every workflow entry point that delegates to it) loads the Installation Root's **Version Registry** via `classic_config_core::load_installed_version_registry_or_embedded(installation_root)` (falling back fail-soft to `VersionRegistry::embedded_arc()` when no usable Main YAML Data exists on disk), passes it into `GameSetupIntake::with_version_registry(...)` and `resolve_xse_log_for_scan_with_registry(...)`, so **YAML Data Update Channel** updates to `xse.runtime_versions`, `exe_hash`, `address_library`, and XSE metadata take effect immediately without rebuilding. Stateless helpers without an Installation Root (`normalize_accepted_game_setup_paths`, `build_accepted_game_setup_paths_update`) resolve executable names explicitly through `VersionRegistry::embedded().resolve_executable_name(...)`.
- **Internal XSE log resolution**: when `resolve_xse_log_for_scan_with_registry` returns `Err(XseLogError::Inspect { path, source })`, intake stays non-fatal and appends a `Warning` `GameSetupCheck` on `GameSetupCheckKind::XseVersion` (reflected in `rendered_report`) rather than swallowing the failure.
- **Texture dimension compliance on full Game Files scans**: `run_game_setup_scan_and_write_report*` runs `scan_game_textures` on the resolved `game_root` (appending `GameSetupCheckKind::TextureDimensions` with every non-compliant unpacked `.dds` and BA2 `DX10` entry to `intake.checks` and `rendered_report`, or `Skipped` when `game_root` is unresolved). Startup `run_game_setup_intake*` stays fast and omits the filesystem texture scan.
- **Accepted-path updates**: supplying `game_root` always normalizes `game_executable` for the active game/version; supplying `docs_root` always mirrors `documents_root` to `ini_folder` to prevent `canonical_alias_conflict_ini_folder`. Neither helper opens or persists **User Settings** (ADR-0004).
- **Restricted-path validation**: `validate_game_setup_paths` delegates to `classic_shared_core::path_core::is_restricted_system_path` for **both** `game_root` and `docs_root` and reports XSE loader presence for the active game.

### 3. Texture Dimension Compliance (`texture_compliance`)

Pure-Rust, cross-platform header inspection for unpacked `.dds` textures and Bethesda BA2 `DX10` archives without `ba2` or `directxtex`:

- `TextureDimensions { width, height }` (`is_compliant()` requires `width > 0 && height > 0 && width % 4 == 0 && height % 4 == 0`; non-square textures such as `1024x512` are valid, while `1023x511`, `1023x512`, `1022x512`, and zero axes are invalid)
- `read_dds_dimensions_from_bytes(&[u8])` / `read_dds_dimensions(&Path) -> Result<TextureDimensions, TextureHeaderError>` (validates `"DDS "` magic, `dwSize == 124`, `ddspf.dwSize == 32`, and 148-byte length when `DX10` FourCC is present; reads only header bytes)
- `read_ba2_dx10_entries_from_reader(&mut R)` / `read_ba2_dx10_entries(&Path) -> Result<Ba2Inspection, TextureHeaderError>` (supports BA2 versions `1`, `2`, `3`, `7`, and `8`; skips `GNRL`/`GNMF` archives cleanly as `Ba2Inspection::NonTextureArchive`; validates `chunk_hdr_len == 24`, chunk sentinels `0xBAAD_F00D`, and bounds before allocation without decompressing chunk payloads)
- `scan_game_textures(game_root: &Path) -> TextureComplianceReport` (scans `<game_root>/Data/Textures/**/*.dds` and `<game_root>/Data/*.ba2` case-insensitively, sorts findings deterministically, and converts to `GameSetupCheckKind::TextureDimensions` via `TextureComplianceReport::to_game_setup_check()`)
- `TextureSource`, `TextureComplianceIssueKind`, `TextureComplianceFinding` (`format_report_line()`), `TextureComplianceReport`, `Ba2Inspection`, `Ba2TextureEntry`, `TextureHeaderError`
- Optional Cargo feature `test-support` (for `[dev-dependencies]` only) exposes `texture_compliance::test_support` synthetic DDS and BA2 `DX10` fixture builders.

### 4. Game Setup Report Persistence (`game_setup_report`)

- `GAME_SETUP_REPORTS_DIR_NAME` (`"Game Setup Reports"`) and `game_setup_reports_dir(installation_root) -> PathBuf`
- `requires_attention(&GameSetupIntakeResult) -> bool` (also `GameSetupIntakeResult::requires_attention(&self)`)
- `game_setup_report_filename(timestamp) -> String` -> `GameFiles-YYYY-MM-DD-HH-MM-SS.md` (hyphenated, no `-AUTOSCAN.md` suffix, excluded from the **Autoscan Report Catalog** per [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md))
- `assemble_game_setup_report_markdown(result, timestamp) -> String`
- `write_game_setup_report(installation_root, result)` / `write_game_setup_report_at(...)` (async)
- `write_game_setup_report_sync(installation_root, result)` / `write_game_setup_report_at_sync(...)`
- `WrittenGameSetupReport`, `GameSetupReportError`

Reports publish through `classic_durable_publication::publish(..., &LockPolicy::none())` (logging a warning on `Durability::Unknown` and consuming `into_durability()`), leaving no lock files or temp siblings in `<Installation Root>/Game Setup Reports`.

### 5. XSE Folder Resolution (`xse_folder`)

- `resolve_xse_folder_for_scan(installation_root, game, selected_game_version, configured_docs_root) -> Option<PathBuf>`
- `resolve_xse_folder_for_scan_with_registry(installation_root, game, selected_game_version, configured_docs_root, version_registry) -> Option<PathBuf>`
- `resolve_xse_log_for_scan(installation_root, game, selected_game_version, configured_docs_root) -> Result<Option<PathBuf>, XseLogError>`
- `resolve_xse_log_for_scan_with_registry(installation_root, game, selected_game_version, configured_docs_root, version_registry) -> Result<Option<PathBuf>, XseLogError>`
- Exports `XseLogError` directly (absorbed from retired `classic-xse-core` under ADR-0027).

Anchored to `installation_root` ([ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md), [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md)): derives `<installation_root>/CLASSIC Data` internally to read optional read-only **Game Local Facts** directly through `classic_config_core::read_game_local_facts`, loads the Installation Root's **Version Registry** via `classic_config_core::load_installed_version_registry_or_embedded` (falling back fail-soft to `VersionRegistry::embedded_arc()` when no usable Main YAML Data exists on disk; or reuses the caller's `&VersionRegistry` in the `*_with_registry` helpers), and resolves XSE Folder and log paths internally with no `XseGameLocalFacts` translation shim.

### 6. Fallible FCX Mode Configuration Checks (`mod_ini`, `ini`)

- `check_fcx_config_issues(game_root: &Path, game: GameId) -> Result<Vec<ConfigIssue>, FcxConfigError>`
- `ConfigIssue`, `IssueSeverity` (implements `Vocabulary`: `error`, `warning`, `info`), `FcxConfigError`

`ConfigFileCache` and mod-INI traversal internals stay `pub(crate)`. `check_fcx_config_issues` validates `game_root` existence and readability up front, checks the Fallout 4 / Fallout 4 VR mod `.ini` rules (`espexplorer.ini`, `epo.ini`, `f4ee.ini`, `highfpsphysicsfix.ini`) with `chardetng` encoding detection, ignores unrelated unreadable directories or malformed non-target `.ini` files, and propagates real root-access, read, and parse failures on inspected target `.ini` files as typed `FcxConfigError` values.

---

## Downstream Consumers

- [`classic-scanlog-core`](classic-scanlog-core.md): calls `GameSetupIntake`, `resolve_xse_folder_for_scan`, and `check_fcx_config_issues` during **FCX Mode** Crash Log Scan Runs
- [`classic-scan-launch`](classic-scan-launch.md): calls `resolve_xse_log_for_scan_with_registry` and `normalize_game_executable_path` when building `CrashLogScanSetupContext`
- [`classic-cpp-bridge`](classic-cpp-bridge-game-entrypoints.md): exposes `run_game_setup_intake`, `run_game_setup_scan_and_write_report`, `validate_game_setup_paths`, and `normalize_accepted_game_setup_paths` under `classic::scangame` for `classic-gui`
- `classic-iced` and `classic-tui`: call `game_setup_workflow` directly
