# Game Setup Intake Workflow

Contributor-facing workflow notes for setup and install validation across:

- [`classic-scangame-core`](../../business-logic/classic-scangame-core) (absorbed `classic-path-core` and `classic-xse-core` under [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md); narrowed to flat crate-root exports with one blocking-pool hop and explicit-registry XSE seam under [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md))
- [`classic-user-settings-core`](../../business-logic/classic-user-settings-core)
- [`classic-version-registry-core`](../../business-logic/classic-version-registry-core)
- [`classic-durable-publication`](../../business-logic/classic-durable-publication)
- [`classic-file-io-core`](../../business-logic/classic-file-io-core)
- [`classic-shared-core`](../../foundation/classic-shared-core)

Reference: [`AGENTS.md`](../../AGENTS.md), [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md), [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md), [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md), [ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md), [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md).

---

## Purpose And Scope

**Game Setup Intake** prepares a supported game installation for setup validation. It resolves saved or detected paths, selects or detects the game version, reads **Version Registry** expectations, and returns typed **Game Setup Checks**, required actions, consent-gated **Game Setup Path Updates**, and rendered text.

It is strictly setup-only. It never mutates **User Settings**, never writes **Game Local Facts**, and does not run Crash Log analysis.

---

## Owning APIs (`classic-scangame-core`, flat crate-root exports)

### 1. Read-Only Core

- `GameSetupIntake::new(game_id, selected_game_version)` / `GameSetupIntake::from_user_settings(&GameSetupSettings)`
- `.with_version_registry(Arc<VersionRegistry>)` (defaults to `VersionRegistry::embedded()` when unset)
- `.run() -> GameSetupIntakeResult` (with inherent `.requires_attention(&self) -> bool`)
- Delegates `GameId`-native version availability (`VersionRegistry::has_versions_for_game`), strict executable matching (`VersionRegistry::match_executable`), cross-edition Address Library lookup (`VersionRegistry::address_library_files`), and VR row identity (`VersionInfo::game_id`) to `classic-version-registry-core` ([ADR-0034](../adr/0034-deepen-version-registry-matching-and-narrow-scangame-core.md)).
- Extracts PE version once during `auto` version detection, computes the SHA-256 hash lazily only on PE version miss/error, and reuses those probed results inside executable checks when `game_exe_path == auto_detection_exe_path`.
- Guarded structurally by `business-logic/classic-scangame-core/tests/integration/game_setup_intake_read_only.rs` so `game_setup_intake.rs` never writes files or opens/commits **User Settings**.

### 2. Unified Frontend Workflow

Interactive frontends (`classic-gui`, `classic-iced`, `classic-tui`) call one shared crate-root workflow surface rather than re-assembling XSE log hints, report writing, path validation, or accepted-path settings updates:

- **Unified first-run intake prompt planning (ADR-0035)**: `plan_first_run_game_setup_intake(result, settings) -> Option<GameSetupIntakePromptPlan>` and single-pass `plan_first_run_game_setup_intake_for_installation(installation_root) -> Option<PlannedFirstRunGameSetupIntake>` guard against untrusted or unmigrated **User Settings** (returning `None` before running intake probing whenever `settings.commit_eligibility() != CommitEligibility::Eligible`), decide whether to open a prompt (`path_updates` non-empty, `ChooseGamePath`/`ChooseDocumentsPath` required, or saved `game_root`/`documents_root` empty or not an existing directory), pre-fill both folders in `proposed -> resolved -> saved` order with initial `validate_game_setup_paths` status, and carry saved `game_executable` for accepted-path normalization. Both `classic-iced` and `classic-gui` (`GameSetupIntakeDialog`, synchronous at startup via `checkFirstRunPaths()`) render one unified prompt from this plan, requiring both folders to pass `validate_game_setup_paths` before Save is enabled and leaving Skip/Cancel non-destructive. `classic-tui` stays without a startup intake modal ([ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md)).
- **Startup / read-only intake**: `run_game_setup_intake_from_settings(installation_root, &GameSetupSettings)` and `run_game_setup_intake_for_installation(installation_root)` load the Installation Root's **Version Registry** via `classic_config_core::load_installed_version_registry_or_embedded(installation_root)` (falling back fail-soft to `VersionRegistry::embedded_arc()` when no usable Main YAML Data exists on disk), attach it to `GameSetupIntake::with_version_registry(...)`, and resolve the **XSE Folder** log hint explicitly via `resolve_xse_log_for_scan_with_registry`. If log inspection hits `XseLogError::Inspect`, intake still runs and records a non-fatal `Warning` on `GameSetupCheckKind::XseVersion`.
- **Scan + Game Setup Report persistence + completion Display Content**: `run_game_setup_scan_and_write_report(installation_root, settings)` (async) folds settings-backed intake, internal pure-Rust unpacked `.dds` (`Data/Textures/**`) and `DX10` `.ba2` (`Data/*.ba2`) texture dimension compliance scanning (listing every non-compliant non-multiple-of-4/zero/corrupt entry in the `texture_dimensions` check), and synchronous **Durable Publication** (`publish(..., &LockPolicy::none())` to `<Installation Root>/Game Setup Reports/GameFiles-YYYY-MM-DD-HH-MM-SS.md`, separated from **Autoscan Reports** and excluded from the **Autoscan Report Catalog** per [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md)) into a **single** `tokio::task::spawn_blocking` task without cloning `GameSetupIntakeResult`. On a task panic (`JoinError`), it returns a pure in-memory `GameSetupIntakeStatus::FatalError` result for `settings.managed_game()` with zero async-thread disk I/O and `report: Err(GameSetupReportError::TaskPanicked(...))`. Worker threads already off the UI thread (such as `classic-gui`'s `GameFilesWorker`) call `run_game_setup_scan_and_write_report_for_installation_sync(installation_root)`. Both entry points return `GameSetupScanOutcome { intake, report }`, whose `.display_content()` method produces structured `GameSetupScanDisplayContent` (with `GameSetupDisplaySeverity`, exact 6-state check counts, singularized headline, ordered `detail_lines`, and unified `report_body` from `intake.rendered_report` preserved on both save success and write failure) so `classic-iced`, `classic-tui`, and `classic-gui` render identical completion summaries without hand-authored prose.
- **Manual path validation & XSE loader metadata**: `validate_game_setup_paths(game, game_root, docs_root)`, `game_setup_xse_name(game)`, and `game_setup_xse_loader_name(game)` enforce existence, directory kind, and restricted-location checks (`classic_shared_core::path_core::is_restricted_system_path`) for **both** `game_root` and `docs_root` and report active-game XSE loader status.
- **Accepted-path User Settings Update assembly**: `normalize_accepted_game_setup_paths(...)` and `build_accepted_game_setup_paths_update(...)` normalize `game_executable` for the active game/version using `VersionRegistry::embedded().resolve_executable_name(...)` when `game_root` is accepted and sync `ini_folder` with `documents_root` when `docs_root` is accepted. Callers still obtain user consent and commit explicitly through `classic-user-settings-core` (ADR-0004). **Game Local Facts** (`CLASSIC <game> Local.yaml`) are read-only user overrides and are never written by setup.

---

## Flow Sketch

```text
classic-gui (via classic::scangame) / classic-iced / classic-tui
        |
        +--> classic-scangame-core (flat crate-root workflow)
                  |-- plans first-run prompt via plan_first_run_game_setup_intake* (short-circuits when not CommitEligibility::Eligible)
                  |-- loads Installation Root Version Registry via classic-config-core::load_installed_version_registry_or_embedded (fail-soft embedded fallback)
                  |-- resolves XSE log hint via resolve_xse_log_for_scan_with_registry (read-only Game Local Facts + explicit &VersionRegistry)
                  |-- runs read-only GameSetupIntake (path discovery, deepened VersionRegistry matching/Address Library lookup, single-pass PE + lazy FileHasher, documents INI, XSE)
                  |-- inside one spawn_blocking hop on full Game Files scans:
                  |     |-- scans unpacked DDS + BA2 DX10 texture dimensions (crate-internal texture compliance)
                  |     `-- publishes Game Setup Report synchronously via classic-durable-publication (zero-I/O TaskPanicked fallback on panic)
                  |-- projects structured completion Display Content via GameSetupScanOutcome::display_content() (preserving intake + report_body on write failure)
                  |-- validates manual paths via classic-shared-core::path_core::is_restricted_system_path
                  `-- builds accepted-path UserSettingsUpdate (game_executable + ini_folder sync)
```

---

## CXX Bridge Surface (`classic::scangame`)

`cpp-bindings/classic-cpp-bridge/src/scangame.rs` exposes exactly the four functions `classic-gui/src` calls (ADR-0013, ADR-0020, ADR-0035):

- `plan_first_run_game_setup_intake(installation_root) -> FirstRunGameSetupIntakePlanDto` (single-pass read-only planner replacing retired `run_game_setup_intake`, `GameSetupIntakeDto`, and `GameSetupPathUpdateDto`)
- `run_game_setup_scan_and_write_report(installation_root) -> GameSetupScanReportDto` (carries core-owned `GameSetupScanDisplayContent` fields + `report_body` on both save success and write failure)
- `validate_game_setup_paths(game_id, check_game_root, game_root, check_docs_root, docs_root) -> GameSetupPathsValidationDto`
- `normalize_accepted_game_setup_paths(game_id, selected_version, game_root, docs_root, existing_game_executable) -> AcceptedGameSetupPathsDto`

`classic::scangame::run_game_setup_intake` (`GameSetupIntakeDto`, `GameSetupPathUpdateDto`) retired under [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md) once `classic-gui` replaced its legacy prompt flow with the unified `GameSetupIntakeDialog`. `classic-cpp-bridge/src/xse.rs`, `classic::files::write_file_string`, and `classic::config::save_local_yaml_paths` were retired earlier under ADR-0020.
