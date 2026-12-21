# FormID Settings Boundary

Contributor-facing notes for the FormID database boundary between typed [`classic-user-settings-core`](../../business-logic/classic-user-settings-core) and explicit scan-time facts in [`classic-scanlog-core`](../../business-logic/classic-scanlog-core), consumed by the maintained frontends.

This page is intentionally narrow. It documents the active source-backed boundary contributors hit when tracing why configured FormID database paths do or do not affect scan startup.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this page when you need to:

- understand the canonical typed User Settings shape
- understand which settings shape active scan startup consumes through Crash Log Scan Intake today
- trace how GUI, CLI, TUI, and CXX bridge surfaces fit into that split
- debug why a FormID database path saved through one surface does not show up during scanning

This page describes behavior visible in active Rust and C++-facing source today. It does not propose a future migration plan.

---

## Current Boundary At A Glance

There are two active representations for per-game FormID database paths: the canonical persisted typed User Settings map and the selected game's explicit scan-startup facts.

## `classic-user-settings-core` representation

[`business-logic/classic-user-settings-core/src/scan_settings.rs`](../../business-logic/classic-user-settings-core/src/scan_settings.rs) defines:

- `CrashLogScanSettings::formid_databases() -> &BTreeMap<String, Vec<String>>`
- canonical YAML key: `CLASSIC_Settings.FormID Databases`
- shape: game-name map from each game to zero or more unnormalized path strings
- missing or untrusted values: an empty map with `PreferenceOrigin::Default` or `DegradedFallback`

The typed read path retains relative strings exactly; Crash Log Scan preparation remains responsible for resolving them against CLASSIC Data. `UserSettingsUpdate::with_formid_databases(...)` can validate a replacement mapping as part of an all-or-nothing, non-persisting preview. It does not save the mapping.

### Game-aware scan read (the VR read rule)

`CrashLogScanSettings::formid_databases_for_game(game: GameId) -> Vec<&str>` is the only scan-selection read of that map. Frontends never pick rows out of `formid_databases()` for a scan, and none keeps its own game-to-key mapping. Crash Log Scan Launch ([`classic-scan-launch.md`](classic-scan-launch.md)) uses the same read for the scanned game when it builds a request, so a launched request carries exactly these rows.

- **Fallout 4 VR** shares the Fallout 4 corpus, as it already does for the Main database and YAML Data. Reading for `Fallout4VR` returns the `Fallout4` rows followed by any legacy `Fallout4VR` rows, de-duplicated with the first occurrence kept. Older documents that saved VR rows under `Fallout4VR` keep working.
- **Every other game** (`Fallout4`, `Skyrim`, `Starfield`) reads exactly the rows saved under its own key, with no de-duplication. A Fallout 4 (non-VR) scan never reads `Fallout4VR` rows, so it sees exactly the rows it saw before this rule.
- The raw keyed map stays readable through `formid_databases()`, and the stored document shape is unchanged. The write side is the game-aware save below.

The C++ bridge exposes the same rule as a precomputed per-game projection taken from one snapshot, so it cannot drift from the raw map:

| Surface | Field | Shape |
| --- | --- | --- |
| CXX | `CrashLogScanSettingsDto::scan_formid_database_paths` | `FormIdDatabasePathDto { game, path }` rows grouped in supported-game order |

Games whose scan reads no rows are absent. `classic-user-settings-core` (`tests/scan_settings_behavior.rs`, `tests/formid_database_save_behavior.rs`) and `classic-cpp-bridge` (`src/settings_tests.rs`) pin Fallout 4-only, shared+legacy VR (with de-duplication), and legacy-only VR reads.

### Game-aware save (the VR save rule)

`UserSettingsUpdate::with_formid_databases_for_game(game, paths)` is the only way a frontend saves one game's rows; none rewrites the raw map by its own game key.

- **Fallout 4 VR**: the rows are stored under `Fallout4` and a legacy `Fallout4VR` key is removed. The removal is never silent: it is reported as `legacy_formid_databases_key_removed` (field `/CLASSIC_Settings/FormID Databases`) on `AcceptedUserSettingsUpdate::diagnostics()` in Rust previews, and on `UserSettingsCommitOutcome::Committed { diagnostics, .. }` / `UserSettingsUpdateCommitOutcome::Committed { diagnostics, .. }`.
- **Every other game** replaces only its own key; every other game's rows, including legacy `Fallout4VR` rows, are preserved.
- The save publishes the complete resulting mapping as the one accepted `FormID Databases` field, anchored to the base revision, so the stored document shape is unchanged.

| Surface | Save request | Effect diagnostics |
| --- | --- | --- |
| CXX | `UserSettingsUpdateDto::has_formid_database_save`, `formid_database_save_game`, `formid_database_save_paths` | `UserSettingsCommitResultDto::diagnostics` when committed |

The GUI Settings dialog lists `GuiCrashLogScanSettings::scanFormIdDatabases` for the managed game (so a VR user with legacy rows sees the merged list), saves through `GuiUserSettingsChanges::formIdDatabaseSave`, and shows any committed effect diagnostics in an information box. `classic-user-settings-core/tests/formid_database_save_behavior.rs` and `classic-gui/tests/test_settingsdialog_behavior.cpp` pin VR legacy-key removal, other-game preservation, and non-VR saves keeping legacy VR rows.

## Scan-startup intake representation

[`business-logic/classic-scanlog-core/src/scan_run/intake.rs`](../../business-logic/classic-scanlog-core/src/scan_run/intake.rs) accepts:

- `CrashLogScanFacts.formid_database_paths: Vec<PathBuf>`
- one caller-projected path list for the selected game
- relative or absolute paths without any User Settings document/key knowledge

Important contributor takeaway:

- the typed map is the only persisted representation
- `classic-user-settings-core` owns the typed canonical projection and the game-aware scan read; both native frontends (CLI and GUI) launch through Crash Log Scan Launch, which opens User Settings read-only in Rust and selects the scanned game's rows with `formid_databases_for_game`
- `classic-cpp-bridge` converts the request vector into `CrashLogScanFacts`; scanlog-core owns path resolution, built-in ordering, and de-duplication

---

## What Crash Log Scan Intake Reads At Scan Startup Today

Both the native CLI and the native GUI launch through Crash Log Scan Launch ([`classic-scan-launch.md`](classic-scan-launch.md)), which opens User Settings read-only in Rust when the scan starts and selects the effective game's rows via `formid_databases_for_game`; the GUI's cohesive `GuiSettingsSnapshotDto` keeps the same Rust-selected projection (`GuiCrashLogScanSettings::scanFormIdDatabases`) only for the Settings dialog. Crash Log Scan Launch builds the explicit `CrashLogScanFacts`, and the Rust-owned Crash Log Scan Run attaches those facts to `CrashLogScanIntake::from_installed_yaml_data(...).prepare()`. Intake receives the immutable snapshot selected once from the request's installation root and typed game and does not reopen selected Main, game, or Local Ignore paths.

Current path assembly order is:

1. main DB: `<yaml_dir_data>/databases/{game-data-identity} FormIDs Main.db` (`Fallout4VR` shares `Fallout4 FormIDs Main.db`)
2. hardcoded extras from `hardcoded_formid_db_relpaths(game)`
3. caller-projected configured paths from `CrashLogScanFacts.formid_database_paths`
4. de-duplicate normalized paths while preserving first occurrence

Current hardcoded extras:

- `Fallout4` -> `databases/FOLON FormIDs.db`
- `Fallout4VR` -> `databases/FOLON FormIDs.db`
- other games -> none

Current typed-facts details:

- Crash Log Scan Intake never opens or persists User Settings
- both native CLI and native GUI scan launches get paths from Rust-owned Crash Log Scan Launch (`formid_databases_for_game`), while the GUI Settings dialog reads the same Rust-selected projection from the cohesive `GuiSettingsSnapshotDto`; neither scan-launch path uses generic YAML operations
- relative configured paths are resolved against `yaml_dir_data` (`CLASSIC Data`)
- absolute configured paths are used as-is after normalization
- existence is not checked during path assembly

Grounded canonical User Settings shape projected by both native frontends:

```yaml
CLASSIC_Settings:
  FormID Databases:
    Fallout4:
      - databases/FOLON FormIDs.db
      - databases/custom.db
```

With `yaml_dir_data = <root>/CLASSIC Data`, the bridge resolves that to:

- `<root>/CLASSIC Data/databases/Fallout4 FormIDs Main.db`
- `<root>/CLASSIC Data/databases/FOLON FormIDs.db`
- `<root>/CLASSIC Data/databases/custom.db`

Intake and bridge tests cover contributor-relevant cases:

- an empty typed path list still yields main DB plus hardcoded `FOLON FormIDs.db`
- a configured entry that duplicates the hardcoded FOLON path is removed by de-duplication
- a sentinel User Settings document with values that would fail the old raw reader is not opened by intake
- the GUI request-builder behavior test forwards both relative and absolute configured FormID rows from one typed launch object without opening User Settings
- a final-contract request with no configured FormID rows still executes with
  the built-in database paths selected by Rust-owned intake

---

## Where The CXX Bridge And Frontends Fit

The active repo surfaces are split across this same boundary.

## Retired flat settings facade

No frontend or CXX bridge module exposes a flat settings facade. The C++ bridge's inspection and scan-start paths use the canonical typed User Settings group. (The former Node and Python wrappers retired with [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md).)

## Surfaces that expose typed User Settings FormID databases

The CXX `classic::settings` bridge exposes only the Rust-selected game-aware scan projection (`CrashLogScanSettingsDto::scan_formid_database_paths`) inside `GuiSettingsSnapshotDto`, without raw stored FormID maps or preference origins. Its commit bridge validates game-aware saves (`UserSettingsUpdateDto::has_formid_database_save`, `formid_database_save_game`, `formid_database_save_paths`) all-or-nothing in Rust before writing; raw replacement-map write fields were retired under ADR-0013 and locked in `forbiddenExports`. The native CLI launches through Crash Log Scan Launch ([`classic-scan-launch.md`](classic-scan-launch.md)), which opens User Settings read-only in Rust and selects the scanned game's rows with `formid_databases_for_game`, including the Fallout 4 VR read rule. The native GUI consumes the aggregate `GuiSettingsSnapshotDto`, whose four settings groups come from one source revision. The Rust TUI and `classic-iced` launch through Crash Log Scan Launch (`classic_scan_launch::prepare_launch`), which calls `formid_databases_for_game` for the scanned game, so no frontend selects rows itself. Every maintained frontend takes the scanned game's rows from the Rust read and projects explicit `CrashLogScanFacts`; scanlog core never opens a settings document.

## Native GUI typed edit and scan-launch surface

[`classic-gui/src/core/guiusersettings.cpp`](../../classic-gui/src/core/guiusersettings.cpp) is the Qt-facing wrapper for the cohesive CXX snapshot. [`classic-gui/src/app/settingsdialog.cpp`](../../classic-gui/src/app/settingsdialog.cpp) loads the additional-database list from the snapshot's Rust-selected `scanFormIdDatabases` rows for the managed game and submits the edited list as one game-aware save (`formIdDatabaseSave`) through the revision-aware User Settings Update seam; it never reads or writes the raw map by the managed game's key.

Contributor-visible GUI details:

- the list is still labeled `Additional FormID Databases`
- helper text still says the built-in database is always included
- accepting the dialog validates and commits FormID rows with every other selected setting as one atomic revision-anchored update
- cancel performs no update; rejection writes nothing; a stale revision reports a conflict and preserves the newer document
- the preservation-aware Rust patch retains unknown keys, unrelated known-invalid values, and other games' FormID lists
- a committed save that removed a legacy `Fallout4VR` key shows the `legacy_formid_databases_key_removed` diagnostic in a `Settings Saved` information box

A GUI Crash Log Scan does not read FormID rows from the snapshot at all. [`classic-gui/src/workers/scanlaunch.cpp`](../../classic-gui/src/workers/scanlaunch.cpp) launches through Rust's Crash Log Scan Launch with the Installation Root and no overrides, and the launch selects the scanned game's rows with `formid_databases_for_game` (see [`classic-scan-launch.md`](classic-scan-launch.md)). Neither path reads `CLASSIC_Settings.FormID Databases.{game}` through generic YAML operations.

---

## Why This Matters When Debugging Missing DB Paths

The typed-snapshot-to-explicit-facts handoff is the main place to inspect when a saved FormID DB path does not affect a scan.

Common failure patterns:

- a path accepted by the GUI appears under `CLASSIC_Settings.FormID Databases.{game}`; a GUI scan reads it through Crash Log Scan Launch, which reopens User Settings read-only when the scan starts
- a relative path may look correct in YAML but resolves under `yaml_dir_data` (`CLASSIC Data`), not relative to the settings file itself
- a missing DB file may not fail scan startup loudly because `FormIdValueLookup::sqlite_databases()` later skips nonexistent files with a warning (and returns a disabled lookup if none exist) instead of a hard error

Practical debugging rule:

- if the problem is "scan did not load my extra DB," inspect the typed snapshot and the frontend's selected `formid_database_paths` rows, then verify the path resolves under `CLASSIC Data` for relative entries
- for a Fallout 4 VR scan, remember the read rule: rows saved under `Fallout4` apply, followed by any legacy `Fallout4VR` rows; a Fallout 4 scan never reads `Fallout4VR` rows

---

## Limits And Caveats

These details are source-backed today and matter for contributors, but they should not be treated as an implied future design.

- `classic-scanlog-core` intake has no User Settings discovery or raw-key behavior; callers must provide configured paths explicitly
- both native CLI and native GUI scan launches go through Rust-owned Crash Log Scan Launch (while the GUI Settings dialog consumes the cohesive `GuiSettingsSnapshotDto`); every frontend projects `CrashLogScanFacts` from the game-aware Rust read
- intake path normalization uses `path.components().collect()`; it does not canonicalize case or resolve symlinks
- intake de-duplication is path-based, not content-based
- missing files are filtered later by [`classic-database-core`](../../business-logic/classic-database-core) during `FormIdValueLookup::sqlite_databases()`, not during settings parsing
- for `Fallout4` and `Fallout4VR`, the hardcoded `FOLON FormIDs.db` path is included even when the user list is empty

---

## Related Docs

- [`classic-user-settings-core.md`](classic-user-settings-core.md) - typed canonical User Settings projection and update preview
- [`classic-scanlog-core.md`](classic-scanlog-core.md) - Crash Log Scan Intake and downstream analysis
- [`classic-database-core.md`](classic-database-core.md) - database pool initialization and missing-file behavior
- [`formid-sqlite-conventions.md`](formid-sqlite-conventions.md) - broader fixture, schema, lookup, and path rules for FormID DB work
