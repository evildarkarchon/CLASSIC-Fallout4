# `classic-scangame-core` API Guide

Contributor-facing guide to [`business-logic/classic-scangame-core`](../../business-logic/classic-scangame-core).

Reference: [`AGENTS.md`](../../AGENTS.md), [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md), [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md), [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md), [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md).

---

## Purpose And Scope

`classic-scangame-core` is the pure-Rust business-logic owner of:

- **Game Setup Intake**: read-only path detection, deepened **Version Registry** delegation (`has_versions_for_game`, `match_executable`, `address_library_files`, `VersionInfo::game_id`), single-pass executable probing (lazy SHA-256 hashing on PE version miss and PE/hash reuse across auto-detection and executable checks), documents/XSE/Address Library checks, required actions, and consent-gated `GameSetupPathUpdate` proposals
- **Game Setup Workflow & First-Run Intake Planning**: unified orchestration for interactive frontends (`classic-gui` via `classic-cpp-bridge`, `classic-iced`, `classic-tui`) combining settings-backed intake, unified first-run prompt planning (`plan_first_run_game_setup_intake` and single-pass `plan_first_run_game_setup_intake_for_installation` guarded by `CommitEligibility::Eligible`), explicit-registry **XSE Folder** log resolution, internal unpacked DDS and BA2 `DX10` texture dimension compliance during `SCAN GAME FILES`, single blocking-pool hop canonical **Game Setup Report** publishing (with a pure in-memory `TaskPanicked` fallback on `JoinError`), active-game XSE loader metadata, manual Game/Documents path validation (including restricted-location checks on both folders), and caller-consented accepted-path **User Settings Update** assembly (`game_executable` normalization + `ini_folder` sync)
- **Game Setup Report & Completion Display Content**: internal `# Game Files Scan Report` Markdown assembly and synchronous **Durable Publication** persistence (`<Installation Root>/Game Setup Reports/GameFiles-YYYY-MM-DD-HH-MM-SS.md`, separated from **Autoscan Reports** per [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md)), exposing `WrittenGameSetupReport`, `GameSetupReportError`, `GameSetupIntakeResult::requires_attention(&self)`, and core-owned completion Display Content (`GameSetupScanOutcome::display_content(&self) -> GameSetupScanDisplayContent`, `GameSetupDisplaySeverity`) per [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)
- **Texture Dimension Compliance**: crate-internal cross-platform pure-Rust header readers for unpacked `.dds` textures and Bethesda BA2 `DX10` archives (versions 1, 2, 3, 7, and 8; zero C++ / `directxtex` / `ba2` dependencies), validating that every texture's width and height are non-zero multiples of 4 without requiring square textures, with synthetic fixture builders gated at crate root under `#[cfg(feature = "test-support")] pub mod test_support`
- **XSE Folder & Log Resolution**: explicit-registry **XSE Folder** and XSE log resolution directly from read-only **Game Local Facts** (`classic-config-core`) and a caller-supplied `&VersionRegistry`, with absorbed internal XSE metadata and game/documents path discovery (`classic-xse-core` and `classic-path-core` retired under [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md); implicit-loading twins retired under [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md))
- **FCX Mode Configuration Checks** (`check_fcx_config_issues`, `ConfigIssue`, `IssueSeverity`, `FcxConfigError`): one fallible entry point hiding private `config_cache` and `mod_ini` internals

Legacy zero-caller modules (`orchestrator`, `game_report`, `crashgen_orchestrator`, `toml`, `enb`, `logs`, `wrye`, `xse`, `config`, `integrity`, `ba2`, `unpacked`, `IniValidator`, `ScanGameError`) were retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md), and all six remaining internal modules (`game_setup_intake`, `game_setup_report`, `game_setup_workflow`, `ini`, `texture_compliance`, `xse_folder`) became `pub(crate)` under [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md). All retired modules and symbols are locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`).

---

## Public Surface

All production items are imported strictly from flat crate-root re-exports (`classic_scangame_core::*`). No production submodule is `pub mod`. The sole optional submodule is crate-root `#[cfg(feature = "test-support")] pub mod test_support` for downstream `[dev-dependencies]` tests.

### 1. Read-Only Game Setup Intake

`GameSetupIntake` never opens, mutates, or persists **User Settings** and never writes to disk (structurally enforced by `tests/integration/game_setup_intake_read_only.rs`):

- `GameSetupIntake::new(game_id, selected_game_version)`
- `GameSetupIntake::from_user_settings(&GameSetupSettings)`
- `.with_game_root(...)`, `.with_game_exe_path(...)`, `.with_docs_root(...)`, `.with_mods_root(...)`, `.with_custom_scan_input(...)`, `.with_papyrus_log_path(...)`, `.with_xse_log_path(...)`, `.with_version_registry(Arc<VersionRegistry>)` (defaults to `VersionRegistry::embedded()` when unset; [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md))
- `.run() -> GameSetupIntakeResult`
- `GameSetupIntakeResult` methods: `.has_errors()`, `.requires_attention()`, `.total_checks()`, `.failed_checks()`, `.render_report()`
- Supporting data types: `GameSetupCheck`, `GameSetupPathUpdate`, `GameSetupResolvedPaths`, `GameSetupVersionFacts`

Key behavior under [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md):

- **Deepened Version Registry delegation**: checks version coverage with `VersionRegistry::has_versions_for_game`, matches executables strictly via `VersionRegistry::match_executable` (PE version first; lazy SHA-256 hash only on PE version miss or unreadable PE), detects cross-edition Address Library mix-ups via `VersionRegistry::address_library_files`, and resolves VR row identity via `VersionInfo::game_id`.
- **Single-pass executable probing**: when `game_exe_path == auto_detection_exe_path`, the PE version and optional SHA-256 hash computed during `auto` version detection are reused directly by executable checks instead of re-reading or re-hashing the ~60 MB game executable.

Vocabulary enums (all implementing `classic_vocabulary::Vocabulary`):

- `GameSetupIntakeStatus` (`ready`, `action_required`, `fatal_error`)
- `GameSetupCheckKind` (`game_path`, `documents_path`, `registry_metadata`, `executable_version`, `executable_hash`, `installation_location`, `documents_folder`, `xse_loader`, `xse_version`, `xse_loader_version`, `address_library`, `xse_script_hashes`, `texture_dimensions`)
- `GameSetupCheckState` (`passed`, `failed`, `warning`, `skipped`, `unsupported`, `action_required`)
- `GameSetupRequiredAction` (`choose_game_path`, `choose_documents_path`, `choose_game_version`)
- `GameSetupPathUpdateKind` (`game_root`, `docs_root`)
- `GameSetupDisplaySeverity` (`info`, `notice`, `warning`, `failure`, `success`, with `display_label()`)

### 2. Unified Game Setup Workflow & First-Run Intake Planning

Interactive frontends call the crate-root workflow surface instead of re-assembling settings open, first-run prompt planning, XSE log lookup, report writing, loader naming, restricted-path validation, and accepted-path `UserSettingsUpdate` construction:

- `plan_first_run_game_setup_intake(result: &GameSetupIntakeResult, settings: &UserSettings) -> Option<GameSetupIntakePromptPlan>`
- `plan_first_run_game_setup_intake_for_installation(installation_root: &Path) -> Option<PlannedFirstRunGameSetupIntake>`
- `run_game_setup_intake_from_settings(installation_root, &GameSetupSettings) -> GameSetupIntakeResult`
- `run_game_setup_intake_for_installation(installation_root) -> GameSetupIntakeResult`
- `run_game_setup_scan_and_write_report(installation_root, GameSetupSettings) -> GameSetupScanOutcome` (async)
- `run_game_setup_scan_and_write_report_for_installation_sync(installation_root) -> GameSetupScanOutcome`
- `game_setup_xse_name(game: GameId) -> &'static str`
- `game_setup_xse_loader_name(game: GameId) -> &'static str`
- `normalize_game_executable_path(saved_exe, game_root, fallback_exe_name) -> Option<PathBuf>`
- `validate_game_setup_paths(game: GameId, game_root: Option<&str>, docs_root: Option<&str>) -> GameSetupPathsValidation`
- `normalize_accepted_game_setup_paths(game, selected_version, game_root, docs_root, existing_game_executable) -> AcceptedGameSetupPaths`
- `build_accepted_game_setup_paths_update(game, selected_version, game_root, docs_root, existing_game_executable) -> UserSettingsUpdate`
- Supporting types: `GameSetupScanOutcome`, `GameSetupIntakePromptPlan`, `PlannedFirstRunGameSetupIntake`, `GameSetupPathsValidation`, `GameSetupPathFieldError`, `AcceptedGameSetupPaths`

Key contracts:

- **Unified first-run prompt planning (ADR-0035)**: `plan_first_run_game_setup_intake` returns `None` whenever `settings.commit_eligibility() != CommitEligibility::Eligible` (covering both `BlockedUntrusted` and unmigrated `RequiresMigration`), or when both saved folders exist as directories and intake produced neither `path_updates` nor `ChooseGamePath` / `ChooseDocumentsPath` actions. Otherwise it pre-fills both folders in `proposed -> resolved -> saved` priority, records `game_root_proposed` / `docs_root_proposed`, runs initial `validate_game_setup_paths`, and carries saved `settings.game_setup_settings().game_executable()` for accepted-path normalization. `plan_first_run_game_setup_intake_for_installation` opens **User Settings** read-only once, short-circuits immediately before running intake probing whenever settings are not commit-eligible, and returns `PlannedFirstRunGameSetupIntake { base_revision, selected_game_version, plan }`. Both `classic-iced` and `classic-gui` (via `classic::scangame::plan_first_run_game_setup_intake`) drive one unified intake modal/dialog from this plan, enabling Save only when both folders pass `validate_game_setup_paths` and keeping Skip/Cancel non-destructive.

- **Installed Version Registry anchoring (ADR-0023)**: `run_game_setup_intake_from_settings` (and every workflow entry point that delegates to it) loads the Installation Root's **Version Registry** via `classic_config_core::load_installed_version_registry_or_embedded(installation_root)` (falling back fail-soft to `VersionRegistry::embedded_arc()` when no usable Main YAML Data exists on disk) and threads it into `GameSetupIntake::with_version_registry(...)` and `resolve_xse_log_for_scan_with_registry(...)`, so **YAML Data Update Channel** updates to `xse.runtime_versions`, `exe_hash`, `address_library`, and XSE metadata take effect immediately without rebuilding. Stateless helpers without an Installation Root (`normalize_accepted_game_setup_paths`, `build_accepted_game_setup_paths_update`) resolve executable names explicitly through `VersionRegistry::embedded().resolve_executable_name(...)`.
- **Single blocking-pool hop and zero-I/O panic fallback (ADR-0034)**: `run_game_setup_scan_and_write_report` runs settings-backed intake, internal texture dimension compliance scanning, and synchronous **Durable Publication** inside **one** `tokio::task::spawn_blocking` task without cloning `GameSetupIntakeResult`. If the blocking worker task panics (`JoinError`), it constructs a pure in-memory `GameSetupIntakeStatus::FatalError` result for `settings.managed_game()` with zero async-thread disk I/O and returns `report: Err(GameSetupReportError::TaskPanicked(...))`.
- **Internal XSE log resolution**: when `resolve_xse_log_for_scan_with_registry` returns `Err(XseLogError::Inspect { path, source })`, intake stays non-fatal and appends a `Warning` `GameSetupCheck` on `GameSetupCheckKind::XseVersion` (reflected in `rendered_report`) rather than swallowing the failure.
- **Texture dimension compliance on full Game Files scans**: `run_game_setup_scan_and_write_report` and `run_game_setup_scan_and_write_report_for_installation_sync` run the internal texture compliance scanner on the resolved `game_root` (appending `GameSetupCheckKind::TextureDimensions` with every non-compliant unpacked `.dds` and BA2 `DX10` entry to `intake.checks` and `rendered_report`, or `Skipped` when `game_root` is unresolved). Startup `run_game_setup_intake*` stays fast and omits the filesystem texture scan.
- **Accepted-path updates**: supplying `game_root` always normalizes `game_executable` for the active game/version; supplying `docs_root` always mirrors `documents_root` to `ini_folder` to prevent `canonical_alias_conflict_ini_folder`. Neither helper opens or persists **User Settings** (ADR-0004).
- **Restricted-path validation**: `validate_game_setup_paths` delegates to `classic_shared_core::path_core::is_restricted_system_path` for **both** `game_root` and `docs_root` and reports XSE loader presence for the active game.

### 3. Texture Dimension Compliance

Pure-Rust, cross-platform header inspection for unpacked `.dds` textures (`<game_root>/Data/Textures/**/*.dds`) and Bethesda BA2 `DX10` archives (`<game_root>/Data/*.ba2`, versions `1`, `2`, `3`, `7`, and `8`, skipping `GNRL`/`GNMF` archives cleanly without decompressing chunk payloads) runs crate-internally inside `run_game_setup_scan_and_write_report` and `run_game_setup_scan_and_write_report_for_installation_sync`:

- Validates that every texture's width and height are non-zero multiples of 4 (`width > 0 && height > 0 && width % 4 == 0 && height % 4 == 0`; non-square textures such as `1024x512` are valid, while `1023x511`, `1023x512`, `1022x512`, and zero axes are invalid) and reports corrupt headers/archives deterministically under `GameSetupCheckKind::TextureDimensions`.
- All 13 production types and functions are crate-internal (`pub(crate)` / private) under [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md), with checked-in fixture tests colocated in `src/texture_compliance_tests.rs`.
- Optional Cargo feature `test-support` (for `[dev-dependencies]` only) exposes crate-root `classic_scangame_core::test_support` (`SyntheticBa2Entry`, `build_dds_header`, `build_ba2_dx10`) for downstream test suites (`classic-cpp-bridge`, `classic-tui`, `classic-iced`).

### 4. Game Setup Report Persistence & Completion Display Content

Public crate-root surface:

- `WrittenGameSetupReport` (`path`, `filename`, `content`, `requires_attention`, `total_checks`)
- `GameSetupReportError` (`CreateDirectory`, `WriteReport`, `TaskPanicked`)
- `GameSetupIntakeResult::requires_attention(&self) -> bool` (inherent method on `GameSetupIntakeResult`)
- `GameSetupDisplaySeverity` (`Info`, `Notice`, `Warning`, `Failure`, `Success`; implements `Vocabulary` and exposes `display_label()`)
- `GameSetupScanDisplayContent` and `GameSetupScanOutcome::display_content(&self) -> GameSetupScanDisplayContent` ([ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md))

`GameSetupScanOutcome::display_content(&self)` mirrors [ADR-0018](../adr/0018-deepened-first-party-update-channels.md)'s domain-owned structured **Display Content** pattern (preserving `classic-scan-presentation`'s locked [ADR-0033](../adr/0033-constructable-scan-presentation-metadata-records.md) dependency set):

- Preserves `outcome.intake` diagnostics and `report_body` (`intake.rendered_report`) even when **Durable Publication** fails (`report_written: false`, `write_error: Some(...)`), while the saved `.md` file retains its `# Game Files Scan Report` Markdown header.
- Reports exact 6-state **Game Setup Check** counts (`total_checks`, `passed_checks`, `warning_checks`, `failed_checks` strictly matching `GameSetupCheckState::Failed`, `action_required_checks`, `skipped_checks`, `unsupported_checks`).
- Singularizes `"1 check"` vs `"N checks"` and `"1 warning"` vs `"N warnings"`, never claims `"passed"` when non-passing states exist, and emits `GameSetupDisplaySeverity::Failure` with `"Game Setup scan failed: <fatal error>"` on `GameSetupIntakeStatus::FatalError` (including `TaskPanicked`).
- Emits ordered `detail_lines` (status label, check breakdown summing to `total_checks` with non-zero `action required`/`skipped`/`unsupported`, and `Saved to: <path>` or `Could not save report: <err>`) consumed across `classic-iced` (`ActiveModal::GameSetupSummary`), `classic-tui` (`Overlay::GameSetupReport` + `scan_status`), and `classic-gui` (via `classic::scangame::GameSetupScanReportDto`).

Report directory derivation (`<Installation Root>/Game Setup Reports`), canonical hyphenated filename formatting (`GameFiles-YYYY-MM-DD-HH-MM-SS.md`, excluded from the **Autoscan Report Catalog** per [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md)), `# Game Files Scan Report` Markdown assembly, and synchronous **Durable Publication** (`classic_durable_publication::publish(..., &LockPolicy::none())`, logging a warning on `Durability::Unknown` and consuming `into_durability()`) are crate-internal under [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md).

### 5. XSE Folder Resolution

- `resolve_xse_folder_for_scan_with_registry(installation_root, game, selected_game_version, configured_docs_root, version_registry) -> Option<PathBuf>`
- `resolve_xse_log_for_scan_with_registry(installation_root, game, selected_game_version, configured_docs_root, version_registry) -> Result<Option<PathBuf>, XseLogError>`
- `XseLogError` (absorbed from retired `classic-xse-core` under ADR-0027)

Anchored to `installation_root` and an explicit caller-supplied `&VersionRegistry` ([ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md), [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md), [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md)): derives `<installation_root>/CLASSIC Data` internally to read optional read-only **Game Local Facts** directly through `classic_config_core::read_game_local_facts`, never reloads Installed YAML Data on its own, and resolves XSE Folder and log paths internally with no `XseGameLocalFacts` translation shim.

### 6. Fallible FCX Mode Configuration Checks

- `check_fcx_config_issues(game_root: &Path, game: GameId) -> Result<Vec<ConfigIssue>, FcxConfigError>`
- `ConfigIssue`, `IssueSeverity` (implements `Vocabulary`: `error`, `warning`, `info`), `FcxConfigError`

`ConfigFileCache` and mod-INI traversal internals stay `pub(crate)`. `check_fcx_config_issues` validates `game_root` existence and readability up front, checks the Fallout 4 / Fallout 4 VR mod `.ini` rules (`espexplorer.ini`, `epo.ini`, `f4ee.ini`, `highfpsphysicsfix.ini`) with `chardetng` encoding detection, ignores unrelated unreadable directories or malformed non-target `.ini` files, and propagates real root-access, read, and parse failures on inspected target `.ini` files as typed `FcxConfigError` values.

---

## Retired Exports (ADR-0020, ADR-0027, & ADR-0034)

Locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`, enforced by `cargo xtask scan-run-contract`):

- **ADR-0020**: legacy zero-caller modules and symbols (`GameScanOrchestrator`, `detect_config_issues`, `ConfigFileCache`, `ModIniScanner`, `BA2Scanner`, `UnpackedScanner`, `EnbChecker`, `WryeBashParser`, `CrashgenChecker`, `GameIntegrityChecker`, `IniValidator`, `ConfigDuplicateDetector`, `LogProcessor`, `XseChecker`, `ScanReportBuilder`, `ScanGameError`)
- **ADR-0027**: `XseGameLocalFacts` and `xse_game_local_facts` (alongside retired crates `classic-path-core` and `classic-xse-core`)
- **ADR-0034**:
  - Public submodule declarations `pub mod game_setup_intake`, `pub mod game_setup_report`, `pub mod game_setup_workflow`, `pub mod ini`, `pub mod texture_compliance`, `pub mod xse_folder` (now `pub(crate)`), plus `texture_compliance::test_support` (moved to crate-root `#[cfg(feature = "test-support")] pub mod test_support`)
  - Zero-caller crate-root exports: `VERSION`, `game_setup_needs_path_detection`, public `normalize_game_setup_version_selection` (now private), and async `run_game_setup_scan_and_write_report_for_installation`
  - Internalized/retired report exports: `GAME_SETUP_REPORTS_DIR_NAME`, `game_setup_reports_dir`, `game_setup_report_filename`, `assemble_game_setup_report_markdown`, async `write_game_setup_report`, async `write_game_setup_report_at`, public `write_game_setup_report_sync` (now `pub(crate)`), public `write_game_setup_report_at_sync`, and free `requires_attention` (use `GameSetupIntakeResult::requires_attention(&self)`)
  - Internalized `texture_compliance` production exports: `Ba2Inspection`, `Ba2TextureEntry`, `TextureComplianceFinding`, `TextureComplianceIssueKind`, `TextureComplianceReport`, `TextureDimensions`, `TextureHeaderError`, `TextureSource`, `read_ba2_dx10_entries`, `read_ba2_dx10_entries_from_reader`, `read_dds_dimensions`, `read_dds_dimensions_from_bytes`, `scan_game_textures`
  - Implicit-loading XSE twins: `resolve_xse_folder_for_scan`, `resolve_xse_log_for_scan` (use `*_with_registry` with an explicit `&VersionRegistry`)

---

## Downstream Consumers

- [`classic-scanlog-core`](classic-scanlog-core.md): calls `GameSetupIntake`, `resolve_xse_folder_for_scan_with_registry`, and `check_fcx_config_issues` during **FCX Mode** Crash Log Scan Runs
- [`classic-scan-launch`](classic-scan-launch.md): calls `resolve_xse_log_for_scan_with_registry` and `normalize_game_executable_path` when building `CrashLogScanSetupContext`
- [`classic-cpp-bridge`](classic-cpp-bridge-game-entrypoints.md): exposes `plan_first_run_game_setup_intake`, `run_game_setup_scan_and_write_report`, `validate_game_setup_paths`, and `normalize_accepted_game_setup_paths` under `classic::scangame` for `classic-gui` (retiring `run_game_setup_intake`, `GameSetupIntakeDto`, and `GameSetupPathUpdateDto` under [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md), and using `classic_scangame_core::test_support` in dev-only tests)
- `classic-iced` and `classic-tui`: call the crate-root workflow, planner (`classic-iced`), and `display_content()` functions directly (and use `classic_scangame_core::test_support` in dev-only tests)
