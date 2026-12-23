# `classic-cpp-bridge` Game Entry Points

Contributor-facing documentation for the active C++ bridge entry points in:

- [`cpp-bindings/classic-cpp-bridge/src/scangame.rs`](../../cpp-bindings/classic-cpp-bridge/src/scangame.rs)

This page documents the current consumer-driven CXX FFI surface that active C++
callers use for Game Setup workflows ([`cxx-bridge-policy.md`](cxx-bridge-policy.md), [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md), [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md), [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)).

`cpp-bindings/classic-cpp-bridge/src/xse.rs` (`classic::xse`) retired under ADR-0013 / ADR-0020 once XSE loader naming and XSE log lookup moved inside `classic-scangame-core`'s unified Game Setup workflow. `cpp-bindings/classic-cpp-bridge/src/path.rs` (`classic::path`) retired under ADR-0013 / ADR-0027 once `SettingsDialog` cut over to `classic::scangame::normalize_accepted_game_setup_paths` and `MainWindow` cut over to `classic::scanner::validate_custom_scan_folder`.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Current Bridge Ownership

### `src/scangame.rs` -> `classic::scangame`

Exposes the four Game Setup workflow operations `classic-gui` calls:

1. `plan_first_run_game_setup_intake(installation_root) -> FirstRunGameSetupIntakePlanDto`
   Opens **User Settings** read-only once at `installation_root`, short-circuits without running intake probing (`should_prompt: false`) whenever settings are not `CommitEligibility::Eligible`, and otherwise runs read-only **Game Setup Intake** and projects the unified first-run prompt plan (`should_prompt`, `base_revision`, `managed_game`, `game_display_name`, `selected_game_version`, `existing_game_executable`, `xse_name`, `xse_loader_name`, `xse_loader_found`, `game_root_input`, `game_root_proposed`, `game_root_error`, `docs_root_input`, `docs_root_proposed`, `docs_root_error`) for `classic-gui`'s unified `GameSetupIntakeDialog`. Never writes files or mutates settings.
2. `run_game_setup_scan_and_write_report(installation_root) -> GameSetupScanReportDto`
   Runs settings-backed intake plus cross-platform unpacked `.dds` and BA2 `DX10` texture dimension compliance scanning (`texture_dimensions` check listing every non-compliant or corrupt texture with its path/archive entry and observed `WxH` dimensions) and publishes the canonical hyphenated **Game Setup Report** (`<Installation Root>/Game Setup Reports/GameFiles-YYYY-MM-DD-HH-MM-SS.md`, per [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md)) via **Durable Publication**. Projects core's `GameSetupScanDisplayContent` (`severity`, `status_label`, `requires_attention`, `headline`, `detail_lines`, `total_checks`, `passed_checks`, `warning_checks`, `failed_checks`, `action_required_checks`, `skipped_checks`, `unsupported_checks`, `report_written`, `report_path`, `report_filename`, `write_error`, `report_body`), preserving intake diagnostics and `report_body` on write failure so `classic-gui` renders the completion status and dialog verbatim with Open Report / Open Folder actions.
3. `validate_game_setup_paths(game_id, check_game_root, game_root, check_docs_root, docs_root) -> GameSetupPathsValidationDto`
   Validates manually entered Game and/or Documents folders for `game_id` (existence, directory kind, restricted system/root path checks on **both** folders, and active-game XSE loader detection).
4. `normalize_accepted_game_setup_paths(game_id, selected_version, game_root, docs_root, existing_game_executable) -> AcceptedGameSetupPathsDto`
   Computes normalized `game_root`, `game_executable`, `documents_root`, and synchronized `ini_folder` prior to `classic-gui`'s explicit caller-consented `GuiUserSettings::commit` call.

---

## Retired Exports (ADR-0020, ADR-0027, & ADR-0035)

- `classic::scangame::run_game_setup_intake`, `GameSetupIntakeDto`, and `GameSetupPathUpdateDto` (ADR-0035) -> replaced by single-pass `classic::scangame::plan_first_run_game_setup_intake` (`FirstRunGameSetupIntakePlanDto`) driving `classic-gui`'s unified `GameSetupIntakeDialog`
- `classic::path::resolve_fallout4_exe_name` (`src/path.rs` deleted, ADR-0027) -> replaced by `classic::scangame::normalize_accepted_game_setup_paths` (removing `classic-gui/src/core/gamepathutils.h` and fixing multi-game Settings save)
- `classic::path::check_restricted_path` (`src/path.rs` deleted, ADR-0027) -> replaced by `classic::scanner::validate_custom_scan_folder`
- `classic::scangame::run_game_setup_intake_from_user_settings` -> replaced by `classic::scangame::plan_first_run_game_setup_intake` and `classic::scangame::run_game_setup_scan_and_write_report`
- `classic::xse::XseType`, `classic::xse::xse_get_loader_name`, `classic::xse::resolve_xse_log_for_scan` (`src/xse.rs` deleted) -> internalized inside `classic-scangame-core`'s Game Setup workflow
- `classic::files::write_file_string` -> retired once `classic-gui` switched to `run_game_setup_scan_and_write_report`
- `classic::config::save_local_yaml_paths` -> retired once **Game Local Facts** became strictly read-only

All retired symbols are locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`).
