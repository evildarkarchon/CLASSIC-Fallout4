# `classic-cpp-bridge` Game Entry Points

Contributor-facing documentation for the active C++ bridge entry points in:

- [`cpp-bindings/classic-cpp-bridge/src/path.rs`](../../cpp-bindings/classic-cpp-bridge/src/path.rs)
- [`cpp-bindings/classic-cpp-bridge/src/scangame.rs`](../../cpp-bindings/classic-cpp-bridge/src/scangame.rs)

This page documents the current consumer-driven CXX FFI surface that active C++
callers use for game-path dialogs and Game Setup workflows ([`cxx-bridge-policy.md`](cxx-bridge-policy.md), [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md)).

`cpp-bindings/classic-cpp-bridge/src/xse.rs` (`classic::xse`) retired under ADR-0013 / ADR-0020 once XSE loader naming and XSE log lookup moved inside `classic-scangame-core`'s unified Game Setup workflow.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Current Bridge Ownership

### `src/path.rs` -> `classic::path`

Exposes the two path helpers still called outside Game Setup (by `SettingsDialog` and `MainWindow` custom-scan folder validation):

- `resolve_fallout4_exe_name(selected_game_version) -> String`: delegates directly to `classic_version_registry_core::VersionRegistry::embedded().resolve_executable_name(GameId::Fallout4, selected_game_version)` (stateless embedded defaults with no Installation Root; [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md))
- `check_restricted_path(path) -> bool`: forwards to `classic_scanlog_core::is_restricted_path()` (backed by `classic_path_core::is_restricted_system_path`)

### `src/scangame.rs` -> `classic::scangame`

Exposes the four Game Setup workflow operations `classic-gui` calls:

1. `run_game_setup_intake(installation_root) -> GameSetupIntakeDto`
   Opens **User Settings** read-only at `installation_root`, resolves the **XSE Folder** log hint internally, runs read-only **Game Setup Intake**, and returns checks summary, `requires_attention`, `xse_loader_name` (for the active game), resolved paths, ordered typed path proposals, and rendered text. Never writes files or mutates settings.
2. `run_game_setup_scan_and_write_report(installation_root) -> GameSetupScanReportDto`
   Runs the same settings-backed intake plus cross-platform unpacked `.dds` and BA2 `DX10` texture dimension compliance scanning (`texture_dimensions` check listing every non-compliant or corrupt texture with its path/archive entry and observed `WxH` dimensions) and publishes the canonical hyphenated **Game Setup Report** (`<Installation Root>/Game Setup Reports/GameFiles-YYYY-MM-DD-HH-MM-SS.md`, per [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md)) via **Durable Publication**. Returns `rendered_report`, `requires_attention`, `total_checks`, `report_written`, `report_path`, `report_filename`, and `write_error` so `classic-gui` displays the report in its completion dialog with Open Report / Open Folder actions.
3. `validate_game_setup_paths(game_id, check_game_root, game_root, check_docs_root, docs_root) -> GameSetupPathsValidationDto`
   Validates manually entered Game and/or Documents folders for `game_id` (existence, directory kind, restricted system/root path checks on **both** folders, and active-game XSE loader detection).
4. `normalize_accepted_game_setup_paths(game_id, selected_version, game_root, docs_root, existing_game_executable) -> AcceptedGameSetupPathsDto`
   Computes normalized `game_root`, `game_executable`, `documents_root`, and synchronized `ini_folder` prior to `classic-gui`'s explicit caller-consented `GuiUserSettings::commit` call.

---

## Retired Exports (ADR-0020)

- `classic::scangame::run_game_setup_intake_from_user_settings` -> replaced by `classic::scangame::run_game_setup_intake` and `classic::scangame::run_game_setup_scan_and_write_report`
- `classic::xse::XseType`, `classic::xse::xse_get_loader_name`, `classic::xse::resolve_xse_log_for_scan` (`src/xse.rs` deleted) -> internalized inside `classic-scangame-core::game_setup_workflow`
- `classic::files::write_file_string` -> retired once `classic-gui` switched to `run_game_setup_scan_and_write_report`
- `classic::config::save_local_yaml_paths` -> retired once **Game Local Facts** became strictly read-only

All retired symbols are locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`).
