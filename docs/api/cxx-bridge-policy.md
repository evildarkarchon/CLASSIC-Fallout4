# CXX Bridge Policy

Reference: [`AGENTS.md`](../../AGENTS.md) rules 3 and 4, [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md).

The C++ bridge (`cpp-bindings/classic-cpp-bridge/`, CXX) is the sole native FFI
surface serving `classic-cli` and `classic-gui` (`classic-tui` links the Rust
core crates directly). The former Python and Node bindings retired
([ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)),
and with them both the one-tier parity policy and the executable conformance
engine. This page states what the CXX bridge exposes now (across 11 active
bridge modules), what it never exposes, how workspace Rust crates map onto
bridge modules, and the gate that enforces the consumer-driven rule.

---

## Definitions

- **Production caller:** code under `classic-cli/src` or `classic-gui/src`
  that calls a bridge export. Callers in C++ unit tests, CLI integration tests,
  and benches are not production callers.
- **Consumer-driven bridge:** a CXX bridge that exposes exactly what production
  callers use. It grows and shrinks with `classic-cli` and `classic-gui`, not
  with the Rust core.
- **Orphan export:** a bridge function with no production caller, or a shared
  struct, enum, or opaque type that no surviving function's signature or fields
  reach. `cargo xtask cxx-bridge-gate` fails on any orphan export.

---

## The consumer-driven rule

The CXX bridge exposes exactly what `classic-cli` and `classic-gui` production
code calls.

- **Add an export in the same change as its first production call site.**
  Nothing is exported ahead of need, not even for a frontend change that is
  "coming next".
- **Remove an export in the same change as its last production call.** A change
  that deletes the last caller also deletes the export.
- **One frontend's call is enough.** An export that only the CLI or only the GUI
  calls survives the same as a shared one. The two frontends do not need a
  common surface.
- **There is no "coherent API" exception.** Lopsided pairs are fine: the bridge
  keeps `log_warning` without the other log levels. A sibling comes back the
  day a frontend calls it.
- **Types follow functions.** A struct, enum, or opaque type is exported only
  while a surviving export's signature or fields reach it.
- **A core change updates the bridge only where a frontend consumes the
  affected capability.** Business logic never moves into the bridge to
  compensate. Public Rust API in a `-core` crate that has no bridge caller stays
  Rust API; it does not need a bridge entry.

A removed export takes all of its bridge code with it: the `#[cxx::bridge]`
declaration, the Rust shim, DTO conversion code that only it uses, and its
cases in the module's sibling `*_tests.rs`. Conversion helpers shared with
surviving exports stay. A C++ test whose only subject is the removed export is
deleted; a test that reached production behavior through it is rewritten onto
the production path.

---

## The never-exposed rule

Some things are never exposed, even when a frontend asks. Under
[ADR-0005](../adr/0005-semantic-autoscan-report-contributions.md) the bridge
exposes no private contribution collector, no Autoscan Report Assembly, no
report primitives, and no fragment-producing compatibility aliases. Frontends
render Display Content and never assemble reports, so a request for one of
these is a design error, not a reason to export. This boundary does not depend
on demand. The Scan Run contract manifest's `forbiddenExports`
(`tests/fixtures/crash_log_scan_run/manifest.json`) asserts that removed and
forbidden names stay absent from the Rust core and bridge source.

## Display Labels

A Display Label crosses the CXX bridge only when a frontend renders it. Adopting
the `Vocabulary` trait (see [`classic-vocabulary`](classic-vocabulary.md)) on a
core enum adds no bridge entry; a label projection is added in the same change
as the frontend code that displays it, like any other export.

---

## Rust-Crate to `classic-cpp-bridge` Module Reference

The CXX bridge compiles behind `#[cfg(windows)]` in
[`cpp-bindings/classic-cpp-bridge/src/lib.rs`](../../cpp-bindings/classic-cpp-bridge/src/lib.rs)
and produces a static library linked into `classic-cli` and `classic-gui`. It
uses CXX shared structs for DTOs, opaque Rust types behind `Box` pointers, and
`runtime_support::block_on()` on the shared Tokio runtime for async-to-sync
calls.

Current exposure across all 15 workspace foundation and business-logic crates
plus the bridge-local logging and Markdown adapters (11 bridge modules total):

| Rust Crate / Source | CXX Bridge Module (`cpp-bindings/classic-cpp-bridge/src/`) | Namespace & Current Surface |
| --- | --- | --- |
| `classic-shared-core` | [`runtime.rs`](../../cpp-bindings/classic-cpp-bridge/src/runtime.rs), [`shared.rs`](../../cpp-bindings/classic-cpp-bridge/src/shared.rs) | `classic::runtime` (`init_runtime`, `shutdown_runtime`), `classic::shared` (`GameId`, `game_id_as_str`). Stateless `yaml` (`YamlOps` and `yaml_ops_*` were retired from `classic::settings` under [ADR-0017](../adr/0017-single-installed-yaml-data-selector.md) and [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)) and minimal `path_core` stay Rust-only (`performance_core`, `strings_core`, `errors`, `version`, and the process-global YAML file cache retired under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md)). |
| `classic-vocabulary` | None (workspace-internal) | No dedicated module; used inside `scangame.rs`, `scanner/launch.rs`, `settings.rs`, and `update.rs` to project core-owned Vocabulary Tokens and Display Labels. |
| `classic-durable-publication` | None (workspace-internal) | No CXX surface; consumed internally by `classic-config-core`, `classic-user-settings-core`, `classic-update-core`, and `classic-scangame-core` ([ADR-0019](../adr/0019-consolidate-durable-publication.md), [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md)). |
| `classic-user-settings-core` | [`settings.rs`](../../cpp-bindings/classic-cpp-bridge/src/settings.rs) | `classic::settings` (`user_settings_open_update_preferences`, `user_settings_migrate_if_required`, `user_settings_prepare_interactive_startup`, `user_settings_open_gui_settings`, `user_settings_gui_published_defaults`, `user_settings_validation_metadata`, `user_settings_is_absolute_path`, `user_settings_commit_update`, `user_settings_commit_current`, `user_settings_commit_frontend_geometry_transition`). `user_settings_open_update_preferences` returns the 6-field CLI `UpdatePreferencesDto` (`update_check_origin` is the sole preference origin field on the settings bridge); `GuiSettingsSnapshotDto` embeds four consumer-slimmed nested groups (`GuiUpdatePreferencesDto { update_check_enabled, update_source }`, `CrashLogScanSettingsDto` with Rust's game-aware `scan_formid_database_paths` projection, `GameSetupSettingsDto` with `has_resolved_papyrus_log` / `resolved_papyrus_log` per [ADR-0022](../adr/0022-deepen-papyrus-monitor-lifecycle-and-path-resolution.md), and `FrontendStateDto` with `auto_switch_after_scan` and `WindowGeometryDto { tab, maximized, width, height }`) with no unread `*_origin` fields and hoists `classification`, `revision`, `commit_eligibility`, and `diagnostics` once at the snapshot root. Startup DTOs (`UserSettingsAutomaticMigrationDto { log_entries }` and `InteractiveStartupSettingsDto { log_entries, snapshot }` carrying `log_entries: Vec<UserSettingsStartupLogEntryDto>` without unread `status`/`diagnostics`/`migration_status`/`migration_diagnostics`/`bootstrap_status`/`bootstrap_diagnostics`/`migration_backup_path`/`bootstrap_revision` mirrors), `UserSettingsValidationMetadataDto` (`max_concurrent_scans_max` + `UserSettingsOptionDto { token, label }` vectors from `Vocabulary`), `user_settings_is_absolute_path` (delegating to `is_absolute_user_path`), the shared `UserSettingsUpdateDto` (the 18 actively written fields, with game-aware FormID saves only), `UserSettingsUpdateDiagnosticDto { field_path, code, message }` (empty `field_path` denotes absent), and `UserSettingsCommitResultDto { status, expected_revision, actual_revision, diagnostics }` omit all unread conformance-era fields ([ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)). All 13 retired conformance-era fields (`original_content`, `has_original_content`, `has_schema_version`, `schema_major`, `schema_minor`, `tui_active_tab`, `tui_results_panel_width`, `tui_sort_ascending`, `auto_refresh_interval_ms`, `formid_database_games`, `formid_database_paths`, `has_formid_databases`, `has_managed_game`) are locked in `forbiddenExports`. Also opened read-only by `scangame.rs` and `scanner/launch.rs`. |
| `classic-config-core` | [`config.rs`](../../cpp-bindings/classic-cpp-bridge/src/config.rs) | `classic::config` (`locate_installation_root`, `format_installation_root_not_found`, `load_help_popup_main`; [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)). `save_local_yaml_paths` retired once **Game Local Facts** became strictly read-only ([ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md)); legacy registry-forwarding helpers (`resolve_registry_version_info`, `format_registry_game_version`, `resolve_game_executable_name`) retired under [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md). Full Explicit/Installed YAML Data loaders (including `load_installed_version_registry*`) stay Rust-only (frontends observe Installed YAML Data through `classic::scanner`, and `classic-gui` loads Help prose through `classic::config::load_help_popup_main` under [ADR-0017](../adr/0017-single-installed-yaml-data-selector.md)). |
| `classic-version-registry-core` | None (Rust-only under ADR-0027) | Snapshot-scoped registry queries and stateless `VersionRegistry::embedded().resolve_executable_name(...)` stay Rust-only (`classic::path::resolve_fallout4_exe_name` retired under [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md) once `SettingsDialog` moved to `classic::scangame::normalize_accepted_game_setup_paths`). |
| `classic-web-core` | [`links.rs`](../../cpp-bindings/classic-cpp-bridge/src/links.rs) | `classic::links` (`curated_articles`, `classify_safe_link`, `CuratedArticleDto`, `SafeLinkKind`, `ClassifiedLinkDto`) consumed by `classic-gui`'s Articles tab and `MarkdownViewer` safe-link guard ([ADR-0029](../adr/0029-collapse-web-and-message-core-seams.md)). `web.rs` (`pub mod web`, `classic::web::web_get_user_agent`) remains permanently retired and locked in `forbiddenExports` under [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md) / [ADR-0018](../adr/0018-deepened-first-party-update-channels.md); `validate_https_url`, `ArticleCategory`, and `CuratedArticle.host` stay Rust-only. |
| `classic-update-core` | [`update.rs`](../../cpp-bindings/classic-cpp-bridge/src/update.rs) | `classic::update` (`check_app_updates`, `check_yaml_data_updates`, `apply_yaml_data_updates`, `rollback_yaml_data_updates`, `yaml_data_rollback_confirmation`) projecting frozen Vocabulary Tokens, Display Content, and `YamlDataUpdateApprovalDto` ([ADR-0018](../adr/0018-deepened-first-party-update-channels.md)). `UpdateChannel::custom(UpdateOverrides)` and `classic_update_core::contract` validators stay Rust-only. |
| `classic-file-io-core` | None directly | Rust-only stateless text I/O (`read_text_file`, `read_text_file_sync`, `write_text_file`), `EncodingDetector`, and stateless `FileHasher` ([ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md)). `classic::files::write_file_string` retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md); `CxxReportCatalog` (`report_catalog_*`) and `read_report_file` in [`files.rs`](../../cpp-bindings/classic-cpp-bridge/src/files.rs) delegate to `classic-scanlog-core::report_discovery` ([ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md)). |
| `classic-resource-core` | None dedicated | Stateless game-target backup and folder preparation exposed through [`files.rs`](../../cpp-bindings/classic-cpp-bridge/src/files.rs) (`create_game_backup`, `restore_game_backup`, `remove_game_backup`, `prepare_open_backups_dir`; [ADR-0026](../adr/0026-deepen-stateless-game-target-backups.md)). `CxxBackupManager`, `backup_manager_*`, `VersionBackupManager`, and zero-caller resource classification retired under ADR-0013 / ADR-0026; zero-caller `GameFilesManager` retired under ADR-0013 / [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md). |
| `classic-database-core` | None | Rust-only (strict owned `FormIdValueLookup`); Crash Log Scan Runs receive FormID database paths through [`scanner.rs`](../../cpp-bindings/classic-cpp-bridge/src/scanner.rs). |
| `classic-scangame-core` | [`scangame.rs`](../../cpp-bindings/classic-cpp-bridge/src/scangame.rs) | `classic::scangame` (`plan_first_run_game_setup_intake`, `run_game_setup_scan_and_write_report`, `validate_game_setup_paths`, `normalize_accepted_game_setup_paths`) under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md), [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md), and [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md) (retiring `run_game_setup_intake`, `GameSetupIntakeDto`, and `GameSetupPathUpdateDto` into `forbiddenExports`; absorbing retired `classic-path-core` and `classic-xse-core`; `xse.rs` retired under ADR-0020 and `path.rs` retired under ADR-0027). Fallible **FCX Mode** checks (`check_fcx_config_issues`), `resolve_xse_folder_for_scan_with_registry` / `resolve_xse_log_for_scan_with_registry`, and `normalize_game_executable_path` stay Rust-only. |
| `classic-scanlog-core` | [`scanner.rs`](../../cpp-bindings/classic-cpp-bridge/src/scanner.rs) | `classic::scanner` (complete Crash Log Scan Run contract, pending recovery settling, observer callback, cancellation, the two-function Papyrus Monitor seam `CxxPapyrusMonitor` / `papyrus_monitor_new` / `papyrus_monitor_poll` per [ADR-0022](../adr/0022-deepen-papyrus-monitor-lifecycle-and-path-resolution.md), and `validate_custom_scan_folder` per [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md)); stateful **Autoscan Report Catalog** (`CxxReportCatalog`, `report_catalog_*`) and encoding-aware `read_report_file` exposed via [`files.rs`](../../cpp-bindings/classic-cpp-bridge/src/files.rs) (legacy `discover_report_files` retired under [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md)). Focused semantic analyzers (`ADR-0005`, `ADR-0012`), standalone parsers, and collectors stay Rust-only. |
| `classic-scan-presentation` | None dedicated | Rendered inline inside [`scanner.rs`](../../cpp-bindings/classic-cpp-bridge/src/scanner.rs) (`scanner/contract.rs`, `scanner/launch.rs`) into mirrored `ScanRunDisplayLine` sequences (carrying both typed `segments` and pre-projected `plain_text`), `ScanRunRecoveryPrompt` (with pre-projected `description_plain`), `ScanRunContractEvent::status_line`, `ScanRunContractExecutionResult::headline`, and `progress_percent` while the Rust result/event is live ([ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)); `normalize_report_content` is called inline by [`markdown.rs`](../../cpp-bindings/classic-cpp-bridge/src/markdown.rs). |
| `classic-scan-launch` | None dedicated | Exposed through [`scanner.rs`](../../cpp-bindings/classic-cpp-bridge/src/scanner.rs) (`scanner/launch.rs` in `classic::scanner`: `scan_run_launch_standard`, `scan_run_launch_targeted`, `scan_run_launch_error`, `scan_run_launch_view`, `scan_run_launch_request`). |
| Bridge-local logging adapter | [`message.rs`](../../cpp-bindings/classic-cpp-bridge/src/message.rs) | `classic::message` (`init_logging` via `env_logger` honoring `RUST_LOG` with `"info"` default, `log_warning` via `log::warn!`). `classic-message-core` and the Python-era startup binding-contract helpers retired under [ADR-0029](../adr/0029-collapse-web-and-message-core-seams.md). |
| Bridge-local Markdown renderer | [`markdown.rs`](../../cpp-bindings/classic-cpp-bridge/src/markdown.rs) | `classic::markdown` (`markdown_to_html` via `pulldown-cmark` for Qt dark-theme report rendering, delegating report normalization to `classic-scan-presentation::normalize_report_content`). |

Detailed entry-point guides: [`classic-cpp-bridge-data-entrypoints.md`](classic-cpp-bridge-data-entrypoints.md), [`classic-cpp-bridge-game-entrypoints.md`](classic-cpp-bridge-game-entrypoints.md), [`classic-cpp-bridge-scan-progress-callback.md`](classic-cpp-bridge-scan-progress-callback.md), and [`error-contract.md`](error-contract.md).

---

## Gate

```powershell
cargo xtask cxx-bridge-gate
```

| | |
| --- | --- |
| Invariant | No orphan exports: every bridge function has a production caller, and every exported type is reached by a surviving function. |
| CI home | `ci-cpp.yml`, job `cxx-bridge-gate` (`windows-latest`), blocking, in parallel with `cli-tests` and `gui-tests`. The build wrappers do not call it. |
| Output | `OK: <summary>` on stdout and exit 0 on a pass. Otherwise one `path:line: rule: message` line per finding on stderr, naming the export (for example `orphan-export: function classic::message::log_debug has no caller in classic-cli/src or classic-gui/src`), then a summary, and exit 1. |

How it works:

- It parses every `#[cxx::bridge]` module in `cpp-bindings/classic-cpp-bridge/src`
  with `syn` and takes each module's namespace from the attribute's
  `namespace = "..."` argument. `extern "C++"` items (for example the scan-run
  observer callbacks the frontends implement) are not checked, but the types
  their signatures name count as reached.
- It scans the `.cpp`, `.h`, and `.hpp` files under `classic-cli/src` and
  `classic-gui/src`, with comments and string literals blanked. It accepts
  exactly two reference forms: `classic::<module>::name`, and `<alias>::name`
  after `namespace <alias> = classic::<module>;`. Any other reference to a
  bridge namespace, such as `using namespace classic::<module>;` or
  `using classic::<module>::name;`, fails as an unsupported reference form.
- It checks one direction only. A missing export is caught by the CLI and GUI
  production builds, which must pass on MSVC and clang-cl.
- There is no baseline and no waiver list. If production code reaches an export
  in a way the matcher cannot see, the matcher is widened in a reviewed change.

The gate is source-only and needs no MSVC toolchain. It is listed with the other
repository checks in [repository gates](../development/repository-gates.md).

---

## Adding or removing an export

1. **Implement the behavior in the Rust core crate.** Business logic stays in
   Rust (`AGENTS.md` rule 2).
2. **Add the bridge entry** in `cpp-bindings/classic-cpp-bridge/src/`: a CXX
   shared struct for a DTO, an opaque type for stateful handles, and
   `block_on()` for async work on the shared runtime.
3. **Call it from `classic-cli/src` or `classic-gui/src` in the same change**,
   using `classic::<module>::name` or a namespace alias.
4. **Run the checks:** `cargo xtask cxx-bridge-gate`, then
   `classic-cli/build_cli.ps1 -Test` and `classic-gui/build_gui.ps1 -Test` for
   the changed consumers.

To remove an export, delete the last production call and the bridge code listed
under the consumer-driven rule together, then run the same checks.

For an older `ClassicLib-rs/...` instruction, use the
[`workspace migration matrix`](../workspace-migration-matrix.md).

---

## Reference

- [`AGENTS.md`](../../AGENTS.md) -- rules 3 and 4
- [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md) -- consumer-driven CXX bridge and retired conformance anchors
- [ADR-0017](../adr/0017-single-installed-yaml-data-selector.md) -- single Installation Root selector for Installed YAML Data, `load_help_popup_main`, and retirement of `YamlOps`
- [ADR-0018](../adr/0018-deepened-first-party-update-channels.md) -- deepened first-party update channels, five-export `classic::update` Display Content projection, and retirement of `classic::web` (`web.rs`)
- [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md) -- deepened `classic-scangame-core` Game Setup workflow and fallible FCX Mode checks, strictly read-only Game Local Facts, and retirement of `classic::xse` (`xse.rs`), `classic::files::write_file_string`, and `classic::config::save_local_yaml_paths`
- [ADR-0022](../adr/0022-deepen-papyrus-monitor-lifecycle-and-path-resolution.md) -- deepened **Papyrus Monitor** lifecycle (`PapyrusMonitor` + `PapyrusPollEvent` + `PapyrusStats`), `GameSetupSettings::resolved_papyrus_log_path()` projected on `GameSetupSettingsDto`, two-function `classic::scanner` Papyrus seam, and retirement of `PapyrusAnalyzer`, `PapyrusError`, and the five legacy CXX Papyrus exports
- [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md) -- snapshot-scoped **Version Registry** anchored to Installed YAML Data, Main-only `load_installed_version_registry*`, explicit `VersionRegistry::embedded()`, and retirement of legacy registry/config/log-collection shims locked in `forbiddenExports`
- [ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md) -- retirement of `classic-path-core`, `classic-xse-core`, `classic::path` (`path.rs`), and `gamepathutils.h`; `classic::scanner::validate_custom_scan_folder` added and `SettingsDialog` cut over to `classic::scangame::normalize_accepted_game_setup_paths`
- [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md) -- slimming `classic-shared-core` to a stateless foundation (`get_runtime()`, `GameId`, minimal `path_core`, stateless `yaml`), retiring the process-global YAML cache and zero-caller foundation modules, and locking retired symbols in `forbiddenExports`
- [ADR-0029](../adr/0029-collapse-web-and-message-core-seams.md) -- retiring `classic-message-core` and Python-era startup binding-contract events into a bridge-local `classic::message` adapter (`init_logging`, `log_warning`), collapsing `classic-web-core` to curated articles and safe-URI classification, and exposing `classic::links` (`links.rs`) for `classic-gui` while keeping `pub mod web` / `web_get_user_agent` locked in `forbiddenExports`
- [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md) -- pre-projecting `plain_text`/`description_plain`/`status_line`/`headline` on `classic::scanner`, replacing `classic::scangame::run_game_setup_intake` (`GameSetupIntakeDto`, `GameSetupPathUpdateDto`, locked in `forbiddenExports`) with single-pass `plan_first_run_game_setup_intake` and structured `GameSetupScanReportDto` Display Content, adding `classic::settings::user_settings_validation_metadata` / `user_settings_is_absolute_path` / startup `log_entries`, and adding `classic::config::format_installation_root_not_found`
- [`../development/repository-gates.md`](../development/repository-gates.md) -- repository gates and CI mapping
