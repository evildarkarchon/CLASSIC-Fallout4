# `classic-cpp-bridge` Data Entry Points

Contributor-facing guide to the active data and Crash Log scanning APIs in
[`cpp-bindings/classic-cpp-bridge/`](../../cpp-bindings/classic-cpp-bridge).

The bridge is intentionally narrower than the Rust crates behind it. It maps
typed values and errors into CXX-compatible shapes while keeping business
decisions in Rust.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Ownership By Namespace

| Namespace | Bridge source | Responsibility |
|---|---|---|
| `classic::settings` | `src/settings.rs` | typed User Settings snapshots, single-pass interactive startup & silent migration (with core-owned `log_entries`), validation limits/options metadata & cross-platform absolute-path checking, unified post-consent and current-document commits, and frontend geometry transitions |
| `classic::config` | `src/config.rs` | Installation Root discovery, canonical missing-root formatting (`format_installation_root_not_found`), and Installed YAML Data Help popup loading |
| `classic::files` | `src/files.rs` | stateless game-target backup (`create_game_backup`, `restore_game_backup`, `remove_game_backup`, `prepare_open_backups_dir`; [ADR-0026](../adr/0026-deepen-stateless-game-target-backups.md)), stateful **Autoscan Report Catalog** (`CxxReportCatalog`), and encoding-aware report reading (delegating to `classic_scanlog_core::report_discovery`, [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md)) |
| `classic::links` | `src/links.rs` | curated Fallout 4 article projection (`curated_articles`) and total safe-link classification (`classify_safe_link`) delegating to `classic_web_core` ([ADR-0029](../adr/0029-collapse-web-and-message-core-seams.md); `classic::web` stays retired under ADR-0018) |
| `classic::markdown` | `src/markdown.rs` | Qt dark-theme HTML rendering via `pulldown-cmark` (delegating report Markdown normalization to `classic_scan_presentation::normalize_report_content`) |
| `classic::scanner` | `src/scanner.rs` | final tagged Crash Log Scan Run contract, the Crash Log Scan Launch that builds its requests, and Papyrus Monitor polling |
| `classic::update` | `src/update.rs` | first-party **App Update Notification** and **YAML Data Update Channel** operations projecting frozen **Vocabulary Tokens**, **Display Content**, and **YAML Data Update Approval** (ADR-0018) |

No bridge namespace owns a second copy of Rust policy. In particular, C++ does
not own complete-run discovery, adaptive scheduling, FCX state, report
persistence, failed-log movement, or terminal ordering.

---

## `classic::settings`

Typed User Settings entry points open an explicit CLASSIC root and project
Rust-owned snapshots and commit outcomes into DTOs. The important workflows are:

- open CLI-scoped typed Update Preferences (`user_settings_open_update_preferences`),
  returning the 6-field `UpdatePreferencesDto` (`update_check_enabled`,
  `update_check_origin`, `source_location`, `classification`,
  `commit_eligibility`, `diagnostics`) without copying raw YAML bytes across FFI,
  or open every GUI-consumed group from one revision-cohesive
  `GuiSettingsSnapshotDto` (`user_settings_open_gui_settings`) and read-only
  Rust-owned published defaults (`user_settings_gui_published_defaults`).
  `GuiSettingsSnapshotDto` keeps four consumer-slimmed nested groups with no
  unread `*_origin` provenance fields and hoists `classification`, `revision`,
  `commit_eligibility`, and `diagnostics` once at the snapshot root:
  - `update_preferences`: `GuiUpdatePreferencesDto { update_check_enabled, update_source }`
  - `crash_log_scan`: `CrashLogScanSettingsDto` (`fcx_mode`, `simplify_logs`,
    `show_statistics`, `formid_value_lookup`, Rust's game-aware
    `scan_formid_database_paths` projection without raw stored FormID maps,
    `move_unsolved_logs`, `has_unsolved_logs_destination`/`unsolved_logs_destination`,
    `has_custom_scan_input`/`custom_scan_input`, `game_version_selection`,
    `max_concurrent_scans`)
  - `game_setup`: `GameSetupSettingsDto` (`managed_game`,
    `has_game_root`/`game_root`, `has_game_executable`/`game_executable`,
    `has_documents_root`/`documents_root`, `has_mods_root`/`mods_root`, and
    `has_resolved_papyrus_log`/`resolved_papyrus_log` projecting the Rust-owned
    `GameSetupSettings::resolved_papyrus_log_path()` result per
    [ADR-0022](../adr/0022-deepen-papyrus-monitor-lifecycle-and-path-resolution.md))
  - `frontend_state`: `FrontendStateDto` (`auto_switch_after_scan`,
    `window_geometry` of `WindowGeometryDto { tab, maximized, width, height }`)
- run single-pass interactive User Settings startup (`user_settings_prepare_interactive_startup`,
  returning `InteractiveStartupSettingsDto { log_entries, snapshot }`) for `classic-gui`, or silent
  startup migration alone (`user_settings_migrate_if_required`, returning
  `UserSettingsAutomaticMigrationDto { log_entries }`) for non-interactive
  `classic-cli`, where `log_entries` is a `Vec<UserSettingsStartupLogEntryDto>` (`{ level, message }`
  with frozen `StartupLogLevel` tokens `"info"` / `"warning"`; [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md))
- query core-owned validation limits, ordered `Vocabulary` option lists, and cross-platform
  absolute-path validation (`user_settings_validation_metadata() -> UserSettingsValidationMetadataDto`
  carrying `max_concurrent_scans_max` and `game_version_options` / `update_source_options` of
  `UserSettingsOptionDto { token, label }`, plus `user_settings_is_absolute_path(path) -> bool`;
  [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)) for
  `classic-gui`'s `SettingsDialog` and `classic-cli`'s CLI11 parser (`classic-cli-bridge-lib`)
- validate and commit a revision-anchored post-consent update
  (`user_settings_commit_update`, where `"missing"` authorizes bootstrap-with-update)
  or a one-shot non-interactive CLI flag write (`user_settings_commit_current`), both sharing
  the slimmed `UserSettingsUpdateDto` (the 18 actively written fields: `update_check`,
  `update_source`, `auto_switch_after_scan`, `game_version_selection`, `game_root`,
  `game_executable`, `documents_root`, `ini_folder`, `mods_folder`, `fcx_mode`,
  `simplify_logs`, `show_statistics`, `formid_value_lookup`, game-aware `formid_database_save`,
  `move_unsolved_logs`, `unsolved_logs_destination`, `custom_scan_input`, and
  `max_concurrent_scans`) and returning `UserSettingsCommitResultDto { status,
  expected_revision, actual_revision, diagnostics }` with
  `UserSettingsUpdateDiagnosticDto { field_path, code, message }` (where an empty `field_path`
  denotes a commit-level diagnostic without a specific field path)
- commit one replay-safe GUI window geometry transition with a single Rust-owned
  conflict retry (`user_settings_commit_frontend_geometry_transition`)

Stateless preview exports (`user_settings_preview_update`, `user_settings_preview_bootstrap`),
`user_settings_commit_bootstrap`, subset openers (`user_settings_open_crash_log_scan_settings`,
`user_settings_open_game_setup_settings`), `UserSettingsUpdatePreviewDto`, and
`UserSettingsUpdateFieldDto` were retired under ADR-0013 and ADR-0016; pure
`preview_update` / `preview_bootstrap` stay Rust-only in `classic-user-settings-core`.
All 13 retired conformance-era fields across `UpdatePreferencesDto`, `FrontendStateDto`,
`CrashLogScanSettingsDto`, and `UserSettingsUpdateDto` (`original_content`,
`has_original_content`, `has_schema_version`, `schema_major`, `schema_minor`,
`tui_active_tab`, `tui_results_panel_width`, `tui_sort_ascending`,
`auto_refresh_interval_ms`, `formid_database_games`, `formid_database_paths`,
`has_formid_databases`, `has_managed_game`) were retired from `classic::settings` under
ADR-0013 and are locked out in `tests/fixtures/crash_log_scan_run/manifest.json`
(`forbiddenExports`). Additional unread startup, commit, and diagnostic fields
(`backup_path`, `migration_backup_path`, `bootstrap_revision`, `status` and
`diagnostics` on `UserSettingsAutomaticMigrationDto`, `migration_status`,
`migration_diagnostics`, `bootstrap_status`, and `bootstrap_diagnostics` on
`InteractiveStartupSettingsDto`, `has_papyrus_log_path`,
`has_field_path`, and `UserSettingsCommitResultDto::revision`) were also retired from the
DTOs under ADR-0013 without `forbiddenExports` entries.

The bridge never interprets raw first-party User Settings key paths. Unknown
content is preserved by the Rust owner, and operational failures retain stable
core error codes in the CXX error message.

The raw `YamlOps` handle (`yaml_ops_new`, `yaml_ops_load_file`,
`yaml_ops_get_string`) was retired from `classic::settings` under
[ADR-0017](../adr/0017-single-installed-yaml-data-selector.md) and
[ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)
once `classic-gui`'s Help button moved onto
`classic::config::load_help_popup_main`; those four symbols are locked out in
`tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`). YAML
setters, validators, the legacy TUI import, and in-memory plan reversal left the
bridge earlier with no frontend caller (#309) and remain Rust API; the generic
logical-key settings cache was retired in #339.

### Frontend projection into scan requests

Native frontends do not build scan requests from settings themselves: they call
the Crash Log Scan Launch (below), which opens User Settings read-only and
returns an executable request plus a read-only view of what it decided.

---

## `classic::config`

The namespace exposes the three configuration entry points the native frontends
call (consumer-driven bridge, ADR-0013,
[ADR-0017](../adr/0017-single-installed-yaml-data-selector.md),
[ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md), and
[ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)):

- `locate_installation_root(executable_dir, working_dir) -> String` runs
  config's one shared
  [Installation Root search](classic-config-core.md#installation-root-location).
  An empty input means that input is unavailable; an empty result means no
  Installation Root was found. The CLI and GUI both call it at startup.
- `format_installation_root_not_found(app_name, executable_dir, working_dir) -> String`
  delegates to `classic_config_core::InstallationRootNotFound::format_for_app`,
  rendering the canonical "CLASSIC Data not found" message naming both search
  starts (with empty inputs formatted as `(unavailable)`). `classic-cli` calls
  it when `locate_installation_root` returns empty (`classic-gui` keeps its
  non-fatal startup).
- `load_help_popup_main(installation_root) -> Result<String>` delegates to
  `classic_config_core::load_installed_help_popup_main`, selecting
  `CLASSIC Main.yaml` with the same `Updated -> absent-only read-only Previous
  -> Bundled` precedence and full Main semantic validation as scans and update
  inspection (with no CWD fallback). Returns trimmed non-empty
  `CLASSIC_Interface.help_popup_main` prose or a formatted `rust::Error`.
  `classic-gui` calls it from its Help button handler.

`save_local_yaml_paths` retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md) once **Game Local Facts** became strictly read-only.

Full YAML Data loading (Explicit, Installed, and Local Ignore recovery loading),
the `YamlData` getters, and the Display Label resolvers for the configuration
enums stay Rust-only: no frontend production code calls them. Native scan
frontends reach full Installed YAML Data only through the Crash Log Scan Run,
whose result carries the selected-file metadata and its own Display Labels (see
[Scan-run Display Labels](#scan-run-display-labels)), while `classic-gui`'s Help
popup reaches Installed YAML Data exclusively through
`classic::config::load_help_popup_main`.

For the YAML schema and directory contract, see
[`classic-config-core-yaml-schema.md`](classic-config-core-yaml-schema.md).

---

## `classic::files`

The files namespace contains the filesystem operations the GUI calls:

- stateless game-target backup and Open Backups folder preparation (`create_game_backup`, `restore_game_backup`, `remove_game_backup`, `prepare_open_backups_dir`), delegating directly to `classic_resource_core::backup` ([ADR-0026](../adr/0026-deepen-stateless-game-target-backups.md); `CxxBackupManager` and `backup_manager_*` retired under ADR-0013 / ADR-0026)
- encoding-aware `read_report_file(...)` (`write_file_string` retired under
  [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md) once Game
  Setup Report persistence moved into `classic::scangame`)
- stateful **Autoscan Report Catalog** (`CxxReportCatalog`: `report_catalog_new`, `report_catalog_set_directories`, `report_catalog_refresh`, `report_catalog_mark_read`, `report_catalog_remove_deleted`) delegating to `classic_scanlog_core::AutoscanReportCatalog` ([ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md))

These helpers do not provide a direct Autoscan Report writer for scan results.
Autoscan Report path derivation and persistence for a complete run belong to
`classic::scanner::scan_run_contract_execute(...)`. Hash-cache controls,
game-file groups, Crash Log collection, targeted-input resolution, file
similarity, and the former shallow `discover_report_files(dir) -> Vec<String>`
export retired with no frontend caller (#309, ADR-0025).

`report_catalog_refresh(catalog, selected_path)` returns `ReportCatalogRefreshDto`
with canonically sorted **Autoscan Report** entries (`path`, `filename`,
`display_timestamp`, `display_size`, `is_new` — excluding **Game Setup Reports**),
existing `watchable_directories`, and `selected_overwritten` / `selected_disappeared`
flags. `read_report_file(...)` delegates to `classic_scanlog_core::read_report_file`.

---

## `classic::links`

Under [ADR-0029](../adr/0029-collapse-web-and-message-core-seams.md) and
[ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md),
`classic::links` exposes strictly the two consumer-driven entry points backing
`classic-gui`'s Articles tab and `MarkdownViewer` safe-link guard while keeping
retired `classic::web` (`pub mod web`, `web_get_user_agent`) locked in
`forbiddenExports`:

- `curated_articles() -> Vec<CuratedArticleDto>` — projects the 9 curated
  Fallout 4 articles from `classic_web_core::curated_articles()` as
  `CuratedArticleDto { title, url, description }` (omitting unread `host` and
  `category` fields).
- `classify_safe_link(uri: &str) -> ClassifiedLinkDto` — total return value
  `ClassifiedLinkDto { kind: SafeLinkKind, target, error }` over
  `classic_web_core::classify_safe_link`, returning `SafeLinkKind::Https` with
  canonical URL in `target`, `SafeLinkKind::File` with resolved local path in
  `target`, or `SafeLinkKind::Rejected` with empty `target` and non-empty
  `error`.

---

## `classic::markdown`

`markdown_to_html(markdown)` keeps Qt `QTextBrowser` HTML/CSS generation in the bridge while
delegating pure-`std` report normalization to
`classic_scan_presentation::normalize_report_content` with unchanged CXX signatures.

---

## `classic::update`

Under [ADR-0018](../adr/0018-deepened-first-party-update-channels.md) and
[ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md),
`classic::update` exposes the five consumer-driven entry points backing
`classic-cli` and `classic-gui`:

- `check_app_updates(installed_version) -> AppUpdateCheckDto` — payload-free
  **App Update Notification** check on the shared Tokio runtime. Returns frozen
  **Vocabulary Tokens** (`outcome`, `severity`), core-owned **Display Content**
  (`label`, `headline`, `detail_lines`), and a pre-validated `https://`
  `cta_url` (empty whenever `is_actionable` is false).
- `check_yaml_data_updates(installation_root, enabled) -> YamlDataCheckDto` —
  first-party **YAML Data Update Channel** check on the shared Tokio runtime
  anchored to an explicit **Installation Root**. Projects `outcome`,
  `severity`, `headline`, `detail_lines`, `compatible_files`,
  `incompatible_files`, `upgrade_notice`, `can_apply`, and — when `can_apply`
  is true — the paired `approval` (`YamlDataUpdateApprovalDto`) and
  `apply_confirmation` (`YamlOperationConfirmationDto`).
- `apply_yaml_data_updates(installation_root, enabled, approval) -> YamlDataApplyDto` —
  reconstitutes `YamlDataUpdateApproval::try_from_parts(...)` (projecting a
  `failed` Display Content DTO if malformed), then runs the user-reviewed
  install on the shared Tokio runtime with explicit **Installation Root**.
  Returns `outcome`, `severity`, `headline`, `detail_lines`,
  `installed_lines`, `failed_lines`, and `requires_recheck`.
- `rollback_yaml_data_updates() -> YamlDataRollbackDto` — synchronous
  local-only rollback across the Rust-owned shippable target list (no Tokio
  runtime call). Returns `outcome`, `severity`, `headline`, and `detail_lines`.
- `yaml_data_rollback_confirmation() -> YamlOperationConfirmationDto` —
  synchronous Rust-owned rollback confirmation copy (`title`, `summary`,
  `detail_lines`).

Every DTO uses frozen snake_case **Vocabulary Token** strings from
`classic_vocabulary::Vocabulary::as_str()` (`outcome`, `severity`) and verbatim
Rust **Display Content** (extending [ADR-0007](../adr/0007-rust-owns-crash-log-scan-run-display-content.md)):
there are no numeric `TAG_*` discriminators, no bridge-authored prose or error
prefixes, no parallel approval vectors (`YamlApprovedFileDto { name, sha256 }`
pairs each approved file with its SHA-256), and no hidden Installation Root
discovery inside `classic::update`. C++ frontends render the Display Content
verbatim as thin **Display Layout** adapters.

The legacy update exports (`check_app_notification`, `yaml_data_check_update`,
`yaml_data_apply_update`, `yaml_data_rollback_update`, `NotificationStatusDto`,
`YamlUpdateStatusDto`) and `classic::web` (`web.rs` / `web_get_user_agent`)
were retired under ADR-0018 and ADR-0013 and are locked out in
`tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`). See
[`yaml-update-delivery.md`](yaml-update-delivery.md) and
[`app-update-notification-delivery.md`](app-update-notification-delivery.md) for
the full delivery contracts.

---

## `classic::scanner` Final Crash Log Scan Run

The focused semantic analyzers (Crash Suspect, Crashgen Settings, Mod Guidance,
Plugin Evidence, Named Record Finding, FormID Finding) left the bridge with no
frontend caller (#309). A complete run reaches all of them through the Rust
scan pipeline; there is no per-analyzer CXX entry point.

### Complete-run entry point

The only public complete-run flow starts through an opaque operation:

```cpp
auto operation = scan_run_contract_execute(request, cancellation, observer,
                                           ScanRunObserverFailurePolicy::CancelRun);
auto execution = scan_run_contract_execution_take_result(*operation);
```

It forwards to `classic_scanlog_core::scan_run::contract::execute(...)` on the
repository shared Tokio runtime. An expected malformed Local Ignore result
leaves a pending recovery beside the moved result; settling it is the only way
to answer the paused run. The bridge has no public orchestration object,
single-log analysis executor, batch lifecycle, reconstructable prepared-run
executor, resettable scan token, process-global FCX control, or direct report
writer.

The separate `scan_run_continuation_resume(...)` and
`scan_run_continuation_abandon(...)` entry points, the
`scan_run_contract_execution_has_continuation(...)` /
`scan_run_contract_execution_take_continuation(...)` accessors, and the opaque
`ScanRunContinuation` type were removed (#282) with no deprecated aliases. The
Scan Run contract manifest's `forbiddenExports` lists them for the bridge
source, so the gate fails if any reappears.

### Pending recovery and settling (ADR-0009)

A paused run offers its recovery as one **pending recovery**.

```cpp
auto operation = scan_run_contract_execute(request, cancellation, observer, policy);
auto execution = scan_run_contract_execution_take_result(*operation);
if (scan_run_contract_execution_has_pending_recovery(*operation)) {
    auto pending = scan_run_contract_execution_take_pending_recovery(*operation);
    ScanRunLocalIgnoreRecoverySettlement settlement{};  // has_decision = false: abandon
    if (!scan_run_pending_recovery_cancellation_requested(*pending)) {
        auto prompt = scan_run_pending_recovery_prompt(*pending);
        // ...ask the user; set has_decision/decision from the chosen description...
    }
    auto settled = scan_run_pending_recovery_settle(*pending, settlement, observer, policy);
}
```

| Function | Contract |
|---|---|
| `scan_run_contract_execution_has_pending_recovery(execution)` | True exactly when the run paused and the pending recovery has not been taken |
| `scan_run_contract_execution_take_pending_recovery(execution)` | Moves the opaque `ScanRunPendingRecovery` out; throws when the run did not pause or it was already taken |
| `scan_run_pending_recovery_prompt(pending)` | The `ScanRunRecoveryPrompt` Rust rendered for the pause, identical to the envelope's `recovery_prompt`, including Reset To Default availability |
| `scan_run_pending_recovery_cancellation_requested(pending)` | Read live from the control passed to `scan_run_contract_execute`; when true, do not prompt and settle with no decision |
| `scan_run_pending_recovery_settle(pending, settlement, observer, policy)` | Settles once, synchronously, applying the observer failure policy; returns the ordinary `ScanRunContractExecutionResult` |

`ScanRunLocalIgnoreRecoverySettlement { has_decision, decision }` is the
bridge's spelling of an optional Local Ignore Recovery Decision: `decision` is
read only when `has_decision` is true. With a decision, settling resumes the
same discovered Crash Logs without rediscovery, Reset To Default still running
as one non-interruptible transaction. With none, Rust cancels the run's own
control and finishes cancelled after discovery with no filesystem work; that is
abandonment, not a third decision, and it is what a frontend whose user backs
out passes — never cancelling first and then picking a placeholder decision.
No callback crosses the bridge for the decision: the frontend prompts on
whatever thread it already uses and settles afterwards.

The settled envelope is a shared struct, so it cannot carry a continuation or a
pending recovery; `has_recovery_prompt` is always false on it. A second settle,
with or without a decision, arrives as `has_resume_error` with code
`scan_run_continuation_consumed`. Settle throws only for an out-of-range
`decision` while `has_decision` is true, or an out-of-range policy, rejected
before anything is claimed.

### Scan-run Display Labels

The scanner bridge exports no scan-run Display Label entry points. Every
scan-run Display Label reaches the frontends inside a `Label` segment of a
Rust-rendered display line, so frontends never label a run-contract enum
themselves.

Five label entry points left the bridge with their last frontend caller
(#309). The last two, `scan_run_installed_yaml_data_provenance_label` and
`scan_run_local_ignore_yaml_data_state_label`, served only the GUI's one-row
YAML Data suffix on the progress bar; that suffix was removed as diagnostic
detail, and the exports went with it. The shared enums themselves stay on the
bridge as DTO fields: branch on the enum, never on rendered text.

A frontend that grows a surface with no room for a rendered line, and so must
label an enum outside a display line, restores a dedicated entry point in the
same change rather than mapping variants to words itself. Each frontend's
`tests/test_display_label_audit.cpp` asserts that none of the seven accessor
names is called, so a reintroduced call is caught.

### Requests

`ScanRunRequest` is an opaque Rust-owned value. Frontends obtain it only from
the Crash Log Scan Launch below (`scan_run_launch_request`); the bridge exports
no request constructors (#309), so the valid request matrix — Targeted requests
carry no movement policy, FCX requests carry run-scoped setup facts — is
enforced entirely in Rust.

`ScanRunConfigurationDto` (read back through the launch view) contains one
`installation_root`, a typed `GameId`, the selected game-version mode, non-FCX
analysis options, configured FormID database paths, an optional configured
Unsolved Logs destination, and optional explicit concurrency. CXX optionals use
`has_*` plus the corresponding value. Absent concurrency selects adaptively;
present zero reaches Rust as a typed `RequestValidation` infrastructure error.

### Crash Log Scan Launch

Rust builds every request from saved User Settings and per-run overrides
([`classic-scan-launch.md`](classic-scan-launch.md), ADR-0009). Launch opens
User Settings read-only and never writes them; both C++ frontends launch every
Crash Log Scan this way.

- `scan_run_launch_standard(installation_root, overrides)` and
  `scan_run_launch_targeted(installation_root, inputs, overrides)` return an
  opaque `ScanRunLaunch`. They throw only for unrepresentable input: a blank
  root or scan path, an unknown game-version token, or an out-of-range
  `ScanRunGameId`.
- `scan_run_launch_error(launch)` returns `ScanRunLaunchErrorDto`;
  `has_error` is authoritative and `kind` is `TargetedWithoutInputs` or
  `XseLogInspect` (FCX Mode on and the XSE log location could not be
  inspected, not mere absence).
- `scan_run_launch_view(launch)` returns `ScanRunLaunchRequestDto`, which
  reuses `ScanRunConfigurationDto`, `ScanRunStandardSourceDto`,
  `ScanRunTargetedSourceDto` and `ScanRunSetupContextDto` filled with what the
  launch decided, plus `intent`, `unsolved_logs`, `fcx_enabled`,
  `diagnostics` (`ScanRunLaunchDiagnosticDto`: `kind`, `code`, `message`), and
  `display_lines` (`ScanRunDisplayLine`, one per diagnostic in the same order,
  rendered by the scan presentation module). `ScanRunLaunchDiagnosticKind` is
  `UserSettings` or one of the game-differs kinds `GameVersionNotApplied`,
  `FcxModeNotApplied`, `CustomScanFolderNotApplied`, `SetupFoldersNotApplied`,
  whose `code` is the kind's snake_case token.
  Fields that do not apply to the intent are empty placeholders.
- `scan_run_launch_request(launch)` returns an executable `ScanRunRequest`
  copy for `scan_run_contract_execute`.

`ScanRunLaunchOverridesDto` uses `has_*` presence flags. A present
`max_concurrent` of zero requests adaptive concurrency and so overrides a saved
limit, unlike `ScanRunConfigurationDto`, where present zero is a request
validation error. `show_formid_values`, `simplify_logs` and `fcx_mode` are
supplied-as-on. `no_scan_path` supplies "no custom scan folder", withholding a
saved custom scan folder for the run; launching throws when it is combined with
`has_scan_path`. With FCX Mode on, by saved setting or `fcx_mode`, the view's
`setup_context` carries the game folder, documents folder, game executable and
XSE log that Rust resolved; the GUI's own executable normalization and XSE log
lookup are no longer needed once it launches through here.
`view` and `request` throw when the launch failed; check the error first.

### Cancellation

`ScanRunCancellation` is monotonic and opaque:

- `scan_run_cancellation_new()`
- `scan_run_cancellation_cancel(...)`
- `scan_run_cancellation_is_cancelled(...)`

It has no reset. Rust checks it at safe admission seams. Cancellation before
discovery yields no discovery result; after discovery, accepted work remains
known, queued logs do not start, and admitted logs finish durable finalization.

### Observation

Pass `nullptr` for no observer or a live `ScanRunObserver` from
`include/classic_cxx_bridge/scan_run_observer.h`. Calls are serialized in
execution order and cover discovery, effective concurrency, queued, started,
phase, and finished events.

The callback is `noexcept` and returns a `ScanRunObserverDelivery`: `{}` for
a delivered event, `{true, message}` for a failed one. No exception crosses the
bridge. `scan_run_contract_execute` and `scan_run_pending_recovery_settle` take
a `ScanRunObserverFailurePolicy` — `ContinueRun` or `CancelRun` — that decides
whether Rust cancels the run at the first failed delivery; out-of-range values
throw before anything runs. Under either policy Rust stops delivering to that
observer, and the envelope reports the failure in
`has_observer_delivery_failure` / `observer_delivery_failure_message` along
with policy-matched `observer_delivery_failure_display_lines` (rendered from
`render_observer_delivery_failure(policy)`, empty when no failure occurred), so
a frontend no longer tracks or rephrases it locally. A failure before the run pauses
for Local Ignore recovery makes Rust abandon the recovery: the envelope is
cancelled after discovery, `scan_run_contract_execution_has_pending_recovery`
is false, and nothing on disk changed.

See
[`classic-cpp-bridge-scan-progress-callback.md`](classic-cpp-bridge-scan-progress-callback.md)
for the complete event and ordering contract.

### Result and error envelope

The opaque operation owns one `ScanRunContractExecutionResult`; callers move it
out with `scan_run_contract_execution_take_result(...)`. Exactly one of
`has_result`, `has_error`, and `has_resume_error` is true for a populated
envelope. Initial expected recovery remains result data. Replay of a consumed
continuation and reset conflict/backup/replacement failures or durability
uncertainty set `has_resume_error` with stable kinds and codes; the reset
variants also retain expected/current identities, optional verified backup
path, applicable path/publication stage, or the complete durability recovery
receipt. Failures reached by otherwise valid settled execution
continue to use the typed infrastructure envelope.

The result retains:

- typed lifecycle status
- optional complete discovery result (FCX Mode setup details cross as Display Content on the execution envelope's `setup_display_lines` rather than display-only setup DTOs)
- optional Installed YAML Data metadata when intake was reached
- optional Rust-selected effective concurrency
- aggregate counts
- per-log outcomes in discovery order

Each log retains its typed disposition, every applicable `Analysis`,
`ReportWrite`, and `UnsolvedLogsFinalization` failure, optional report path,
movement state, timing, and analysis counts.

Installed YAML Data metadata contains the selected Main/game role,
provenance, schema and exact-byte identity; Local Ignore state and identity;
and structured role/candidate/path/kind/message diagnostics. The DTO uses
`has_installed_yaml_data` for intake presence. The bridge maps only Rust-owned
facts; diagnostics never become Autoscan Report text. The run inventory covers
`Existing`, `Generated`, `RecoveryRequired`, `ProceedWithoutIgnore`, and
`ResetToDefault`. A
recovery result retains the malformed identity and structured diagnostic while
its process-local, non-cloneable pending recovery owns prepared intake and the
exact selected snapshot. Settling does not rediscover inputs or reselect YAML
Data. A successful Reset To Default settlement projects the durable backup metadata and
`LocalIgnoreReset` diagnostic. Pre-reset cancellation performs no filesystem
work; cancellation after the reset transaction begins is observed only after
the durable backup and replacement complete and returns normal cancelled result
data without analysis.

The infrastructure error retains one of the six stable stages, its message, and
an optional relevant path. Expected no-logs, setup, Local Ignore recovery,
cancellation, and per-log failure states remain result data.

Paths use the repository's established lossy UTF-8 CXX string conversion.
Optional output fields use explicit presence flags so absence is not conflated
with an empty string or zero.

### Display Content on the envelope

The envelope also carries `display_lines` and pre-projected `headline`: what the
run *says*, in Rust's words, for whichever payload the presence flags select.
`headline` is pre-projected by `classic_scan_presentation::format_headline`
(compact single-row leading line with filename-shortened paths and leading
sentence-casing, empty when no payload is present;
[ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)),
so `classic-gui` displays it directly on its `QProgressBar` without stripping
HTML markup. `scan_run_contract_execute` and `scan_run_pending_recovery_settle`
both return this same envelope type, so one field pair covers the initial run, a
settled run, and an abandoned run alike, and it is populated for a result, an
infrastructure error, and a resume error equally. An abandoned run is an ordinary
cancelled one, so it describes itself here like any other; a frontend never has
to write the cancellation sentence. When `has_observer_delivery_failure` is
true, `observer_delivery_failure_display_lines` carries the Rust-rendered
warning matched to the caller's `ScanRunObserverFailurePolicy` (empty otherwise).
A moved-from envelope leaves it empty, as it does every other field.

Beside `display_lines`, the envelope carries `setup_display_lines`: FCX Mode
setup Display Content rendered by `classic_scan_presentation::render_setup_result`
whenever `result.setup` is present, and empty for non-FCX runs and error/empty
envelopes. The four display-only FCX setup DTOs (`ScanRunContractSetupResult`,
`ScanRunSetupCheckDto`, `ScanRunSetupPathUpdateDto`, and `FcxIssueDto`) and
`has_setup`/`setup` on `ScanRunContractRunResult` were retired under the
consumer-driven bridge rule (#330); `CrashLogScanSetupResult::rendered_report`
stays strictly inside Rust Autoscan Report Assembly.

The envelope also carries `installed_yaml_data_warning_lines`:
the focused actionable Installed YAML Data warning block rendered by
`classic_scan_presentation::render_installed_yaml_data_warning` when
`result.installed_yaml_data` is present, and empty when nothing in the Installed
YAML Data snapshot warrants interrupting the user (clean runs,
`RecoveryRequired`, clean first-run `LocalIgnoreGenerated`,
`ProceedWithoutIgnore` without concurrent Main/game degradation, and
error/empty envelopes). Structured `result.installed_yaml_data`
(`ScanRunInstalledYamlDataRunDataDto`) stays intact on the result for
non-display metadata consumers.

Rendering happens on the Rust side while the run value is still live, because
C++ receives a projected copy and cannot render from the Rust value later. The
pending recovery is taken out of the result before the result is rendered; that
ordering is load-bearing, not incidental, since the render entry point borrows.

`display_lines` is human-facing and is not a surface to match on. The typed
fields beside it stay the machine-facing contract — including
`resume_error.code`, which the rendered sentence deliberately omits because a
stable error code is identity rather than prose.

Each `ScanRunDisplayLine` carries a `ScanRunDisplaySeverity` — `Info`, `Notice`,
`Warning`, `Failure`, or `Success` — an ordered list of typed `segments`, and
Rust's pre-projected full plain text `plain_text`
(`classic_scan_presentation::DisplayLine::plain_text`, untruncated paths, exact
casing, empty segment payloads skipped). Rust names no colour, no text
attribute, and no widget; a frontend maps severity onto its own styling, or onto
nothing.

CXX cannot express a payload-carrying Rust enum, so each `ScanRunDisplaySegment`
crosses flattened as a `ScanRunDisplaySegmentKind` tag plus three payload fields,
with the fields the kind does not use left empty:

| `kind` | `text` | `path` | `count` |
|---|---|---|---|
| `Text` | fixed Rust-owned prose | empty | 0 |
| `Label` | a Display Label | empty | 0 |
| `Count` | the noun, already agreeing with `count` | empty | the value |
| `Path` | empty | the path, whole | 0 |
| `Name` | a domain entity name | empty | 0 |
| `Emphasis` | a value set apart from the prose | empty | 0 |

The taxonomy is fixed at six kinds for its first version, because each addition
touches this DTO and every frontend renderer.

A rich-text consuming frontend (`classic-gui`) concatenates a line's `segments`
in order and never reorders within a line; a plain-text consumer (`classic-cli`)
reads `line.plain_text` directly without re-flattening segments in C++. Any
frontend may reorder, group, or omit whole lines, must not re-label anything
already carried in a `Label` segment, and must not re-decide a `Count`'s noun —
print `count`, then `text`.

See [`classic-scan-presentation.md`](classic-scan-presentation.md) for the Rust
owner of this content.

### The Local Ignore recovery prompt on the envelope

`has_recovery_prompt` and `recovery_prompt` carry what to ask a user whose Local
Ignore is malformed, and which answers this run can honor. The flag is true only
when `result.status` is `LocalIgnoreRecoveryRequired`, which is also exactly when
the execution offers a pending recovery — so a run with nothing to ask
carries no prompt rather than an empty one. It follows the presence-flag
convention `has_local_ignore_reset` already uses, because CXX has no optional
struct.

`ScanRunRecoveryPrompt` is three vectors:

| Field | Contents |
|---|---|
| `context_lines` | Focused Installed YAML Data block for the paused run, rendered via `render_installed_yaml_data` when available (without zeroed outcome tallies or searched directories), as ordinary `ScanRunDisplayLine`s |
| `lines` | Why the run paused, the Rust-pluralized retained-discovery count (when discovery completed), and any unavailability notice, as ordinary `ScanRunDisplayLine`s |
| `decisions` | One `ScanRunRecoveryDecisionDescription` per decision the continuation contract accepts |

Populated identically on both the execution envelope (`recovery_prompt`) and
`scan_run_pending_recovery_prompt`. Rust-only `PendingRecoveryWithPrompt::resuming_line()` is not
exported on the C++ bridge under the consumer-driven bridge rule because no C++ frontend calls it.

Each `ScanRunRecoveryDecisionDescription` carries the
`ScanRunLocalIgnoreRecoveryDecision` to hand back to
`scan_run_pending_recovery_settle`, its Display Label, a `description` flattened
exactly as any other segment list, pre-projected `description_plain`
(`classic_scan_presentation::format_segments_plain`, consumed directly by
`classic-cli`), and `available`.

**A frontend must not offer a decision whose `available` is false.** The fact
travels on the decision rather than beside the prompt precisely so honouring it
takes no separate lookup — the shape that closed a confirmed gap, where
`local_ignore_reset_available` sat on the Installed YAML Data DTO and neither C++
frontend read it. Rust still fails safely and touches nothing on disk if one is
offered anyway, but the attempt spends the one-shot continuation, so the user is
left with no scan, no repair, and no second attempt.

Proceed Without Ignore is never unavailable; it needs nothing from the
installation. Only Reset To Default can be withdrawn.

Backing out appears nowhere in `decisions`.
`ScanRunLocalIgnoreRecoveryDecision` has exactly two variants by design, and
abandonment is spelled as the absence of a decision when settling through
`scan_run_pending_recovery_settle`. The affordance beside a description — a
bracketed letter, a key hint, a button — is the frontend's, as is the order it
presents them in. The description itself is not.

---

## Papyrus Monitor

`classic::scanner` exposes a thin two-function **Papyrus Monitor** seam over
`classic_scanlog_core::PapyrusMonitor`
([ADR-0022](../adr/0022-deepen-papyrus-monitor-lifecycle-and-path-resolution.md)):

- `papyrus_monitor_new(log_path: &str) -> Box<CxxPapyrusMonitor>` creates an
  opaque stateful monitor for a resolved `Papyrus.0.log` path (owned via RAII
  `rust::Box<CxxPapyrusMonitor>` inside `classic-gui`'s `PapyrusWorker`).
- `papyrus_monitor_poll(monitor: &mut CxxPapyrusMonitor) -> PapyrusPollStepDto`
  runs one synchronous poll step and returns a typed `PapyrusPollStepDto`
  carrying `kind: PapyrusPollEventKind` (`NoChange`, `Waiting`, `Attached`,
  `Updated`, `Rotated`, or `ReadError`), `stats: PapyrusStatsDto`, and
  `error_message: String` (populated for non-fatal `ReadError` instead of
  swallowing read failures).

**Papyrus Monitor** polling is independent of the **Crash Log Scan Run**
lifecycle. The legacy five-symbol analyzer seam (`CxxPapyrusAnalyzer`,
`papyrus_analyzer_new`, `papyrus_start_monitoring`, `papyrus_check_updates`,
`papyrus_log_exists`) was retired under
[ADR-0022](../adr/0022-deepen-papyrus-monitor-lifecycle-and-path-resolution.md)
and [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)
and locked out in `tests/fixtures/crash_log_scan_run/manifest.json`
(`forbiddenExports`). The pure crash-log helpers (`detect_vr_log`,
`detect_crash_pattern`, `classify_crash_pattern`) and the older Papyrus
full-analysis and reset entry points left the bridge earlier with no frontend
caller (#309).

#### Custom Scan Folder Validation (`classic::scanner`, ADR-0027)

- `validate_custom_scan_folder(installation_root: &str, path: &str) -> CustomScanFolderValidationDto`
  delegates to `classic_scanlog_core::validate_custom_scan_folder`, enforcing
  all six rules (absolute path, exists, directory, outside `Crash Logs`,
  outside `Simplified Logs`, and outside restricted system/root locations) and
  returning `{ is_valid: bool, error_message: String }`. Replaces the retired
  `classic::path::check_restricted_path` export
  ([ADR-0027](../adr/0027-collapse-game-path-xse-and-custom-scan-seams.md)).

---

## Error And DTO Conventions

The bridge uses four adaptation patterns:

1. opaque Rust values for invariant-preserving requests, controls, and review
   artifacts
2. flattened DTOs with explicit presence flags for optional fields
3. CXX `Result<T>`/`rust::Error` for operational failures where no meaningful
   result can be represented
4. documented fail-soft primitives only on older narrow data helpers where an
   empty string/vector is the established contract

The final scan operation deliberately uses a typed result/error envelope rather
than fail-soft sentinels. See [`error-contract.md`](error-contract.md).

---

## Debugging Checklist

For a complete scan:

1. confirm the frontend built one tagged `ScanRunRequest`
2. inspect `DiscoveryCompleted` for accepted/rejected paths and totals
3. inspect `EffectiveConcurrencySelected` rather than calculating a native
   worker count
4. correlate live events by `discovery_index`
5. inspect terminal logs directly in discovery order
6. use structured per-log failure and infrastructure stage fields and
   Rust-rendered `setup_display_lines` instead of parsing messages

For data helpers, debug the owning namespace first. Do not work around a final
scan result by invoking generic file or collector helpers around the execution
call; that would recreate lifecycle policy outside Rust.

---

## Contributor Rule Of Thumb

- Add complete scan behavior to the Rust final contract, then map it exhaustively
  through CXX.
- Keep request construction invariant-preserving and frontends presentation-only.
- Keep independent file, parser, database, and Papyrus utilities independent;
  do not turn them into alternate scan execution paths.
- When the scan contract changes, update exhaustive CXX tests, the shared
  contract manifest (`tests/fixtures/crash_log_scan_run/manifest.json`),
  frontend consumers, and these docs in the same change.
