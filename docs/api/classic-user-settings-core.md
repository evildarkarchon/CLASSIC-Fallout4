# `classic-user-settings-core` API Guide

Contributor-facing documentation for [`business-logic/classic-user-settings-core/`](../../business-logic/classic-user-settings-core).

## Purpose

`classic-user-settings-core` is the deep Rust owner for CLASSIC User Settings. [`UserSettings::open`](../../business-logic/classic-user-settings-core/src/document.rs) takes an explicit CLASSIC root and returns a typed snapshot without creating, moving, repairing, canonicalizing, or touching either supported source file. [`UserSettings::plan_migration`](../../business-logic/classic-user-settings-core/src/migration.rs) derives a deterministic, reversible proposal from that retained snapshot without touching disk; callers explicitly apply an approved plan and may explicitly restore its verified retained backup. Callers separately validate a multi-field [`UserSettingsUpdate`](../../business-logic/classic-user-settings-core/src/update.rs) as a non-persisting preview, then explicitly commit its accepted artifact through the same conflict-safe persistence seam.

This crate is distinct from:

- `classic_shared_core::yaml`, which supplies generic YAML parsing, schema-version utilities, and `YamlOperations`
- `classic-config-core`, which supplies generic non-User-Settings YAML Data loading and does not locate or serialize User Settings
- YAML Data, which is curated application data rather than persisted user choices

## Published-default registry and compatibility mirror

[`src/default_settings.rs`](../../business-logic/classic-user-settings-core/src/default_settings.rs) is the single Rust authority for the current User Settings schema metadata, canonical paths and labels, published defaults, and default-file guidance. Typed open paths consume the same registry values used by the renderer, including Crash Log Scan, Game Setup, frontend defaults, and the compatibility `Update Source` selection. The registry keeps `INI Folder Path`, `Audio Notifications`, `Update Source`, and `Disable CLI Progress` in the generated compatibility mirror for older clients; `Update Source` is additionally exposed through typed reads and explicit User Settings Updates for maintained compatibility frontends.

`UserSettings::published_defaults()` projects those values as a read-only missing-source snapshot without probing the filesystem. Interface reset actions use this seam, so Qt and other wrappers do not duplicate Rust-owned default policy or create a document before the user confirms a commit.

`CLASSIC_Info.default_settings` in [`CLASSIC Main.yaml`](../../CLASSIC%20Data/databases/CLASSIC%20Main.yaml) is a checked-in generated compatibility mirror. Regenerate or verify it from the repository root with:

```powershell
cargo run -p classic-user-settings-core --bin generate-user-settings-default-mirror
cargo run -p classic-user-settings-core --bin generate-user-settings-default-mirror -- --check
```

Generation replaces only the literal-scalar body, preserves the outer YAML's newline convention and all surrounding bytes, and is byte-idempotent. `--check` first parses and semantically compares every canonical registered path and YAML value, then requires the checked-in text—including generated ordering and guidance—to match exactly. The crate's integration test runs this check against the real repository so Rust CI fails on drift.

The compatibility direction is deliberately one-way: registry → generated mirror. `UserSettings::open` never reads `CLASSIC Main.yaml` or `CLASSIC_Info.default_settings`; it still probes only the canonical and legacy User Settings documents below. Explicit bootstrap commits build their complete document directly from this registry, so the GUI no longer reads the compatibility mirror to create User Settings.

## Root-relative discovery

Open probes sources in this order:

1. `<CLASSIC root>/CLASSIC Settings.yaml` (`SourceLocation::Canonical`)
2. `<CLASSIC root>/CLASSIC Data/CLASSIC Settings.yaml` (`SourceLocation::Legacy`), but only when the canonical path is not found
3. no source (`SourceLocation::Missing`)

A canonical file that is unreadable or malformed still wins. Rust returns a degraded canonical view rather than silently falling through to a valid legacy file and bypassing an untrusted current source.

Open reads bytes directly and never uses `Path::exists()`, so permission failures are not collapsed into “missing.” Missing settings do not cause either a file or `CLASSIC Data` directory to be created.

## Snapshot model

`UserSettings` exposes:

- `source()` — selected location and path
- `classification()` — document/schema classification
- `schema_version()` — parsed `(major, minor)` when present and valid
- `revision()` — `Revision::ContentSha256` over exact source bytes, `Missing`, or `Unavailable`
- `update_preferences()` — typed `UpdatePreferences`
- `crash_log_scan_settings()` — typed `CrashLogScanSettings`
- `game_setup_settings()` — typed `GameSetupSettings`
- `frontend_state()` — typed, namespaced `FrontendState`
- `diagnostics()` — ordered structured `Diagnostic { code, message }` values
- `original_bytes()` — exact source content retained for later semantic preservation and byte-exact migration backups
- `commit_eligibility()` — `Eligible`, `RequiresMigration`, or `BlockedUntrusted`
- `plan_migration()` — `NotRequired`, a revision-anchored `UserSettingsMigrationPlan`, or structured unsupported diagnostics

Retaining exact bytes keeps unknown root and nested mappings, sequences, nulls, booleans, numbers, strings, and untouched invalid known values available to later User Settings Update commits. Semantic preservation does not promise to retain comments, quoting style, or whitespace after a future explicit commit.

### Revision token

`Revision` owns its own CXX-bridge-facing string form as an inherent pair:

- `Revision::token()` — `missing`, `unavailable`, or `sha256:` followed by the lowercase hex digest
- `Revision::from_token(token)` — the exact inverse, returning `None` for anything else

Every revision string published by the CXX surface is this token verbatim, and every caller-supplied base revision it accepts is parsed by this function. The format is frozen: changing it changes the CXX bridge contract.

`Revision` is deliberately outside the `Vocabulary` naming contract that the finite User Settings enums implement. It carries a content-digest data variant, so it has no finite variant list and its token is built at runtime rather than being a static string.

Parsing is case-insensitive over the hex digits and rejects any non-ASCII encoded segment, so a caller-supplied string can never split a character boundary at the CXX bridge seam.

### Vocabulary Tokens for the document enums

`SourceLocation`, `DocumentClassification`, `CommitEligibility`, and `PreferenceOrigin` implement the [Vocabulary naming contract](classic-vocabulary.md) alongside `MigrationChangeKind`, so this crate owns both names for every variant: the frozen Vocabulary Token from `as_str()` and the reworkable Display Label from `label()`.

| Enum | Vocabulary Tokens |
| --- | --- |
| `SourceLocation` | `canonical`, `legacy`, `missing` |
| `DocumentClassification` | `current`, `unversioned`, `older`, `newer_compatible`, `future_major`, `legacy_flat`, `malformed`, `missing` |
| `CommitEligibility` | `eligible`, `requires_migration`, `blocked_untrusted` |
| `PreferenceOrigin` | `document`, `default`, `degraded_fallback` |

The CXX bridge projects these rather than keeping its own tables, and publishes the canonical snake_case spelling unchanged. The reverse-parse paths that reconstruct a review-only migration plan from a caller-supplied source-location token derive their accepted inputs from the same variant list, so the forward and reverse directions cannot disagree.

Changing a token is breaking for CXX bridge and frontend consumers; rewording a label is not. No frontend renders these Display Labels yet, so none of them crosses the CXX bridge seam — they exist because the contract requires every variant to have one, which is what stops a new variant from shipping with nothing to render.

## Document classifications and trust

The current schema is `1.0`.

| Classification | Meaning | Typed read | Commit eligibility |
| --- | --- | --- | --- |
| `Missing` | neither supported path exists | published defaults | `Eligible` |
| `Current` | version `1.0` nested document | known values with per-setting validation | `Eligible` |
| `NewerCompatible` | same major, higher minor (`1.x`) | additive fields tolerated; unknown content retained | `Eligible` |
| `Unversioned` | recognized nested document without `schema_version` | known values projected | `RequiresMigration` |
| `LegacyFlat` | recognized flat `ClassicConfig` shape | known legacy values projected | `RequiresMigration` |
| `Older` | schema major older than `1` | degraded safe fallbacks | `BlockedUntrusted` |
| `FutureMajor` | schema major newer than `1` | degraded safe fallbacks | `BlockedUntrusted` |
| `Malformed` | unreadable, invalid UTF-8/YAML/schema, or wrong document count | degraded safe fallbacks | `BlockedUntrusted` |

The Rust API publishes `CURRENT_USER_SETTINGS_SCHEMA_VERSION` as an explicit `UserSettingsSchemaVersion { major, minor }`. There are currently no supported older versioned schema edges: recognized unversioned nested documents and the flat `ClassicConfig` shape are supported legacy origins, while an explicit `0.x` document returns `unsupported_schema_version_gap`. Same-major newer documents retain their installed minor version and are never downgraded.

Legacy-location documents also require migration even when their content is otherwise understood.

## Update Preferences policy

`UpdatePreferences::update_check()` is already safety-adjusted for consumers:

| Input | Value | `PreferenceOrigin` |
| --- | --- | --- |
| valid boolean in a trusted document | document value | `Document` |
| missing document or absent setting | published default `true` | `Default` |
| invalid setting value | fail-closed `false` | `DegradedFallback` |
| malformed, unreadable, older-incompatible, or future-major document | fail-closed `false` | `DegradedFallback` |

The default and degraded fallback are intentionally different. A first-run user with no document receives the published default, while a source that may contain an unreadable opt-out never enables network access.

`UpdatePreferences::update_source()` returns the typed `UpdateSource::GitHub` or `UpdateSource::Both` compatibility selection, with provenance from `update_source_origin()`. Canonical and case-insensitive legacy spellings are accepted. Missing values use the published `GitHub` default; invalid or untrusted values also fall back to `GitHub` with `DegradedFallback` provenance and a structured diagnostic.

## Crash Log Scan settings

`CrashLogScanSettings` projects the persisted choices needed to prepare a Crash Log Scan Run without loading or changing User Settings downstream. Every getter has a matching `*_origin()` accessor so consumers can distinguish a valid document value, a published default, and a safety-oriented fallback.

| Canonical YAML label | Typed getter | Published default | Invalid or untrusted fallback |
| --- | --- | --- | --- |
| `Game Version` | `game_version_selection()` | `GameVersionSelection::Auto` | `Auto` |
| `FCX Mode` | `fcx_mode()` | `false` | `false` |
| `Simplify Logs` | `simplify_logs()` | `false` | `false` |
| `Show Statistics` | `show_statistics()` | `false` | `false` |
| `Show FormID Values` | `formid_value_lookup()` | `false` | `false` |
| `FormID Databases` | `formid_databases()` | empty game map | empty game map |
| `Move Unsolved Logs` | `move_unsolved_logs()` | `true` | `false` |
| `Unsolved Logs Destination` | `unsolved_logs_destination()` | `None` | `None` |
| `SCAN Custom Path` | `custom_scan_input()` | `None` | `None` |
| `Max Concurrent Scans` | `max_concurrent_scans()` | `0` (adaptive) | `0` |

`GameVersionSelection` keeps `auto` distinct from concrete Original, NextGen, Anniversary Edition, and VR selections. Concurrency is valid from `0` through `32`. An Unsolved Logs Destination and a `SCAN Custom Path` / `Custom Scan Folder` value must be empty/null or absolute; Windows drive and UNC spellings remain accepted on every build platform. FormID database strings remain unresolved and unnormalized because Crash Log Scan preparation later resolves relative database paths against CLASSIC Data.

`formid_databases_for_game(game: GameId) -> Vec<&str>` is the game-aware read every frontend uses to select the FormID rows for a scan. Fallout 4 VR shares the Fallout 4 corpus: it reads the `Fallout4` rows followed by any legacy `Fallout4VR` rows, de-duplicated in first-occurrence order. Every other game reads exactly its own key. `formid_databases()` stays available for editing and inspection; neither the stored shape nor the raw map changes. The CXX bridge publishes the same read as a per-game projection (`scan_formid_database_paths`); see [`formid-settings-boundary.md`](formid-settings-boundary.md#game-aware-scan-read-the-vr-read-rule).

The published `SCAN Custom Path` label is canonical. The GUI-era `Custom Scan Folder` alias remains readable for compatibility. When both values are valid and conflict, the canonical value wins, `canonical_alias_conflict_custom_scan_folder` is reported, and both original nodes remain retained. An alias-only document is projected without being rewritten.

## Game Setup settings

`GameSetupSettings` projects the saved facts needed to prepare Game Setup Intake without making intake load or persist User Settings. It contains the managed `GameId`, the shared `GameVersionSelection`, and the following optional path strings:

| User Settings label | Typed getter | Legacy flat migration source |
| --- | --- | --- |
| `Game Folder Path` | `game_root()` | `paths.game_root` |
| `Game EXE Path` | `game_executable()` | none |
| `Documents Folder Path` | `documents_root()` (effective canonical value) | `paths.docs_root` |
| `INI Folder Path` | `ini_folder()` (typed compatibility-alias value) | `paths.ini_folder` |
| `MODS Folder Path` | `mods_root()` | `paths.mods_folder` |
| `SCAN Custom Path` | `custom_scan_input()` | `paths.scan_custom` |
| `Papyrus Log Path` | `papyrus_log()` | none |

Every getter has a matching `*_origin()` accessor. Missing settings use Fallout 4, `GameVersionSelection::Auto`, and absent paths as published defaults. An untrusted document exposes the same safe values with `DegradedFallback` provenance. `Managed Game` accepts the supported human-facing labels and stable `GameId` spellings.

Paths are validated lexically without existence checks. Native, Windows drive, UNC, Unix, and Proton spellings are accepted on every build platform and retained exactly as persisted; opening never rewrites separators. `Documents Folder Path` is canonical and `INI Folder Path` is its compatibility alias. The effective `documents_root()` getter applies precedence before intake is built; a valid canonical null or empty value therefore remains an explicit clear and cannot resurrect a stale INI alias. `ini_folder()` still exposes the separately typed alias fact for transitional consumers.

The published `Documents Folder Path`, `MODS Folder Path`, and `SCAN Custom Path` labels take precedence over their `INI Folder Path`, `Staging Mods Folder`, and `Custom Scan Folder` compatibility aliases. Two valid conflicting document paths report `canonical_alias_conflict_ini_folder`; mods and custom-scan conflicts report their corresponding codes. An invalid canonical value may fall back to a valid alias while retaining the canonical-field diagnostic; alias nodes are never rewritten by open or ordinary update preview.

## Frontend state

`FrontendState` is a widget-independent projection of remembered presentation state. Rust owns the persisted value shapes, defaults, validation, provenance, and diagnostics; Qt and Ratatui keep control of widget sizing, rendering, and interaction behavior.

| Namespace | Typed values | Published and invalid fallback |
| --- | --- | --- |
| `UI.preferences` | `auto_switch_after_scan`, `auto_refresh_interval_ms` | `true`, `5000` ms |
| `UI.window_geometry.main_tab` | positive `u32` width/height, boolean maximized | `640 x 500`, not maximized |
| `UI.window_geometry.backups_tab` | positive `u32` width/height, boolean maximized | `750 x 580`, not maximized |
| `UI.window_geometry.articles_tab` | positive `u32` width/height, boolean maximized | `550 x 350`, not maximized |
| `UI.window_geometry.results_tab` | positive `u32` width/height, boolean maximized | `750 x 450`, not maximized |
| `UI.tui` | active tab `0..=3`, `u16` Results-panel width, boolean ascending sort | `0`, `30`, `false` |
| `UI.iced.main_window` | boolean maximized, positive `u32` width/height | not maximized, `1120 x 740` |
| `UI.iced.papyrus_window` | positive `u32` width/height | `420 x 360` |
| `UI.iced.results_zoom_percent` | `u16` in `80..=200` | `100` |
| `UI.iced.results_list_width_percent` | `u8` in `20..=60` | `30` |

Every leaf has a matching `*_origin()` accessor (`FrontendState::iced()` returns `&IcedRememberedState`, exposing `main_window() -> &WindowGeometry`, `papyrus_window() -> &IcedWindowSize`, `results_zoom_percent()`, and `results_list_width_percent()`). A missing leaf uses `PreferenceOrigin::Default`; an invalid leaf uses the documented value with `DegradedFallback` while valid sibling leaves remain available. A malformed, unreadable, older-incompatible, or future-major document exposes the same presentation-safe values with `DegradedFallback` provenance. `UI.iced` is an additive sibling namespace inside `schema_version: "1.0"`, so existing `1.0` documents stay `Current` without migration churn and Qt/`classic-tui` commits preserve `UI.iced` losslessly via `original_bytes()`. No `(x, y)` window coordinates are persisted; `classic-iced` clamps restored dimensions to its own layout minimums. The Results-panel width in `UI.tui` deliberately accepts the full `u16` range, including zero, so the canonical representation can import the legacy TUI document without inventing a new widget constraint; a frontend may still clamp it while rendering.

`UI.preferences.auto_switch_after_scan` is canonical. The live GUI-era `CLASSIC_Settings.Auto Switch After Scan` label remains readable as a compatibility alias so the existing settings-dialog writer continues to affect later reads. When both booleans are valid and conflict, the canonical value wins and `canonical_alias_conflict_auto_switch_after_scan` is reported. The legacy flat `auto_switch_to_results` and `auto_refresh_interval_ms` fields are also projected for a later explicit migration.

Opening User Settings never probes or imports the retired TUI platform-config `state.json`; `UI.tui` is its canonical shared destination. `import_legacy_tui_state(classic_root, legacy_state_path)` is the explicit import seam available to every maintained interface. It validates the three known JSON leaves, retains and rereads a byte-exact content-addressed source backup under `CLASSIC Backup/User Settings/TUI State Imports/`, retains the exact existing settings base when present, then bootstraps or commits one all-or-nothing `UI.tui` transition. Migration-required and untrusted User Settings bases remain unchanged, conflicts never overwrite newer bytes, and the legacy source is left dormant in place. Unknown legacy JSON is retained in the exact backup. The applied receipt reports both backup paths and supports conflict-safe explicit restore to either the exact prior document or the prior missing state; all backups remain retained. Unknown `UI` namespaces and unknown entries within `preferences`, `window_geometry`, individual tab mappings, and `tui` remain in `original_bytes()` unchanged. Invalid known nodes are likewise retained rather than repaired during open.

The maintained Qt geometry path consumes the revision-cohesive GUI snapshot. `MainWindow::saveTabGeometry(...)` records an accepted frontend-state transition through a typed `GuiWindow` update, and `restoreTabGeometry(...)` reads the same snapshot without reopening or interpreting raw keys. `UserSettings::commit_frontend_geometry_transition(...)` owns the one explicit reopen/re-preview retry for a stale automatic geometry save; the thin `GuiUserSettings::commitFrontendTransition(...)` wrapper refreshes the caller's snapshot after success. Rejection or a second conflict is surfaced in GUI status instead of overwriting a newer revision.

`UserSettings::commit_iced_state_transition(classic_root, expected_revision, update)` mirrors that replay-safe seam for `classic-iced`. It accepts only updates that carry at least one `UI.iced.*` field and zero non-`UI.iced` fields (rejecting mixed or empty requests with `iced_transition_disallows_non_iced_fields` or `iced_transition_requires_iced_fields` before touching disk), retries at most once on concurrent conflict, never auto-bootstraps a `Missing` document, and preserves `CLASSIC_Settings.*`, `UI.preferences.*`, `UI.window_geometry.*`, `UI.tui.*`, and unknown entries losslessly. Because `UI.iced` is Rust-only under the consumer-driven bridge rule, it is not exposed on the CXX bridge.

## User Settings Migration Plan

`UserSettings::plan_migration()` operates only on the opened snapshot's retained bytes and revision. It performs no filesystem reads after open and never creates directories, writes or relocates documents, changes timestamps, or creates backups. Applying and restoring a caller-approved plan are separate explicit persistence operations.

The planning outcome is one of:

- `NotRequired` for missing settings, canonical current documents, and same-major newer documents with no explicit cleanup to propose
- `Planned(UserSettingsMigrationPlan)` for the previous location, recognized unversioned nested documents, the flat `ClassicConfig` shape, or optional explicit alias/value canonicalization
- `Unsupported(Vec<MigrationDiagnostic>)` for malformed/unreadable sources, future-major documents, and older version gaps with no registered transition

A plan reports whether migration is required before ordinary commits, its base `Revision`, source and target `MigrationEndpoint` values, ordered `MigrationChange` rows, exact original bytes, and deterministic proposed bytes. `reverse_in_memory()` swaps endpoints and byte payloads and reverses the ordered changes without I/O; it is a review tool, not a restore credential. Callers may reconstruct this review data through the plan's standard `From` conversion so reversal remains core-owned. Such reconstructed plans are deliberately unattested and `apply()` rejects them; only a plan produced by `UserSettings::plan_migration()` can authorize persistence.

Required plans target `<CLASSIC root>/CLASSIC Settings.yaml`. Unversioned and flat inputs target schema `1.0`; a legacy-location document that already carries a supported `1.x` schema retains that version. Flat planning maps every characterized leaf to the golden nested document. Optional plans canonicalize known key aliases (`Staging Mods Folder`, `Custom Scan Folder`, and GUI-era `Auto Switch After Scan`) and recognized enum spellings without changing ordinary open or commit behavior. The transitional `INI Folder Path` fact remains preserved because the current flat golden contract still carries both INI and Documents paths.

Stable migration-planning diagnostics are `unsupported_schema_version_gap`, `future_major_schema_read_only`, `migration_source_untrusted`, `migration_source_unavailable`, and `migration_plan_failed`.

`MigrationChangeKind` implements the [Vocabulary naming contract](classic-vocabulary.md), so this crate owns both names for every change category: the frozen Vocabulary Token from `as_str()` and the reworkable Display Label from `label()`. The tokens are `location_transition`, `schema_version_transition`, `field_transition`, `alias_canonicalization`, and `known_value_canonicalization`; the CXX bridge does not project them since the CXX plan/apply/restore surface was replaced by silent startup migration. Changing a token is breaking for consumers; rewording a label is not.

## Apply, verified backup, and restore

`UserSettingsMigrationPlan::apply(classic_root)` is the only core operation that begins a migration. It holds the same persistent `CLASSIC Settings.yaml.commit.lock` used by accepted User Settings Updates, reopens the selected source, and compares both its exact-byte revision and location before creating any backup. A stale plan returns `UserSettingsMigrationApplyOutcome::Conflict { expected_revision, actual_revision }`; it creates no backup and performs no publication.

For a matching plan, apply durably publishes the exact original bytes to a content-addressed file under `<CLASSIC root>/CLASSIC Backup/User Settings/Migrations/` and rereads it byte-for-byte. Only then does it atomically publish the approved proposed bytes at the canonical destination. Backup paths are content-addressed and therefore stable across invocations rather than unique per publication: republishing the same original bytes reuses the same backup file as an ordinary replacement. Success is reported only after `UserSettings::open` returns the expected destination location, exact bytes, and SHA-256 revision. A post-publication verification failure restores the last accepted source before returning an error.

`UserSettingsMigrationApplyOutcome::Applied` carries an opaque `UserSettingsMigrationReceipt`. Its getters report the concrete source, destination, and backup paths; source and target version/location endpoints; verified backup revision; and reopened published revision. The receipt is bound to the CLASSIC root that produced those paths and is the only restore credential.

`UserSettingsMigrationReceipt::restore(classic_root)` reacquires the same lock, refuses a migrated revision conflict, rereads and verifies the retained backup, and restores it through the same durable atomic publisher. Canonical-to-canonical restore republishes the backup over the current document. For a legacy-to-canonical migration, restore also verifies the dormant legacy source has not changed, republishes the verified bytes there, retires the canonical winner, and reopens from the legacy location. The retained backup is never deleted. A stale document or legacy source returns `UserSettingsMigrationRestoreOutcome::Conflict` rather than overwriting newer bytes.

Operational apply/restore failures return `UserSettingsMigrationError { code, message }`. Stable code families are:

- `migration_plan_unattested` / `migration_plan_direction_unsupported`
- `migration_lock_open_failed` / `migration_lock_failed`
- `migration_backup_directory_failed`, `migration_backup_{create,write,flush,sync,replace,cleanup,verify}_failed`
- `migration_publish_{create,write,flush,sync,replace,cleanup}_failed`
- `migration_reopen_verify_failed`, `migration_rollback_failed`, and `migration_rollback_verify_failed`
- `migration_restore_root_mismatch`, `migration_restore_source_unavailable`, and `migration_restore_source_read_failed`
- `migration_restore_backup_read_failed` / `migration_restore_backup_verify_failed`
- `migration_restore_{create,write,flush,sync,replace,cleanup}_failed`
- `migration_restore_remove_destination_failed`, `migration_restore_reopen_verify_failed`, `migration_restore_rollback_failed`, and `migration_restore_rollback_verify_failed`

The `*_cleanup_failed` members of those families derive from `commit_temp_cleanup_failed` and, like it, remain published but are no longer emitted: staging cleanup moved into [Durable Publication](classic-durable-publication.md), which removes its own artifact best-effort and reports no separate cleanup failure. The `*_replace_failed` members are unaffected — they map the shared module's terminal `Publish` stage, which keeps this crate's `Replace` name.

Backup, publication, verification, or restore interruption leaves the last accepted active document intact. A successfully created backup may remain after a later publication failure because it is a valid recovery artifact, not temporary state.

## Silent startup migration

`migrate_if_required(classic_root) -> AutomaticMigrationOutcome` is the frontend entry point for the transition from a legacy document (flat `ClassicConfig` shape, unversioned nested shape, or the previous `CLASSIC Data/` location) to the canonical store. Every frontend (GUI, TUI, and each CLI command that resolves an Installation Root) calls it once before it first opens User Settings, and presents nothing to the user (ADR-0011).

It opens the document and acts only when `commit_eligibility()` is `RequiresMigration` and the plan is `required()`; it then runs the same `plan_migration()` + `apply()` path described above, so the verified content-addressed backup, conflict check, and post-publication rollback are unchanged. Missing documents are never created, and optional alias canonicalization of a current document is never applied silently. Outcomes:

- `NotRequired`: nothing was written
- `Applied(UserSettingsMigrationReceipt)`: published and reopened; the receipt names the retained backup
- `Unavailable(Vec<MigrationDiagnostic>)`: no trusted migration edge; nothing was written and the document stays read-only
- `Conflict { expected_revision, actual_revision }`: another process changed the document; nothing was written, and the next start retries
- `Failed(UserSettingsMigrationError)`: backup, publication, or verification failed; any publication was rolled back

Frontends log non-applied outcomes rather than surfacing them: the GUI status bar and TUI status line are reserved for scan progress. `UserSettings::open` and ordinary commits still never migrate.

## Silent startup bootstrap

`bootstrap_if_missing(classic_root) -> AutomaticBootstrapOutcome` is the interactive frontend entry point for creating a missing canonical `CLASSIC Settings.yaml` at startup without prompting (ADR-0014). Interactive Rust frontends (`classic-tui` and `classic-iced`) call it once right after `migrate_if_required(classic_root)` and before their first `UserSettings::open`. Read-only CLI commands do not call it, and `UserSettings::open` remains strictly read-only.

It acts only when `UserSettings::open` reports `Revision::Missing`, publishing `preview_bootstrap(UserSettingsUpdate::default())` through the cross-process locked Durable Publication seam. Existing canonical, legacy-location, migration-required, malformed, incompatible, and unreadable files are never overwritten. Outcomes:

- `NotRequired`: a canonical or legacy User Settings document already existed, so nothing was written
- `Bootstrapped { revision }`: a complete schema `1.0` document was durably published from the Rust-owned published-default registry
- `Conflict { expected_revision, actual_revision }`: another process created the document concurrently; nothing was overwritten, and callers proceed to `UserSettings::open`
- `Failed(UserSettingsCommitError)`: locking, serialization, or publication failed (for example on a read-only Installation Root); callers log the failure and continue with in-memory published defaults

Interactive frontends log `Conflict` and `Failed` outcomes via `tracing` without blocking startup or writing status-line text, and keep their defensive `Missing`-on-Save `preview_bootstrap` fallback for sessions whose Installation Root could not be written at startup. `bootstrap_if_missing` is Rust-only; no CXX bridge export is added until a C++ frontend consumes it.

## User Settings Update preview

`UserSettingsUpdate` is an explicit request builder covering Update Check, Update Source, Auto Switch After Scan, typed `GuiWindow` geometry transitions, one complete TUI remembered-state transition, composable `UI.iced` presentation-state transitions (`with_iced_main_window`, `with_iced_papyrus_window`, `with_iced_results_zoom_percent`, `with_iced_results_list_width_percent`), and every field in `CrashLogScanSettings` and `GameSetupSettings`. `UserSettings::preview_update(update)` performs no I/O and returns exactly one of:

- `UserSettingsUpdatePreview::Accepted(AcceptedUserSettingsUpdate)` when every requested field is valid
- `UserSettingsUpdatePreview::Rejected(Vec<UpdateDiagnostic>)` when the base snapshot is not commit-eligible or any requested field is invalid

An accepted preview is anchored to the opened `Revision` and contains only the requested canonical `UserSettingsUpdateField` values. `with_window_geometry(window, maximized, width, height)` expands one accepted window transition into the canonical maximized, width, and height fields; dimensions must be positive `u32` values after validation. `with_tui_remembered_state(active_tab, results_panel_width, sort_ascending)` expands one complete transition into `/UI/tui/active_tab`, `/UI/tui/results_panel_width`, and `/UI/tui/sort_ascending`; the tab must be `0..=3` and width must fit `u16`, including zero. Existing aliases, unknown entries, unrelated known-invalid values, and non-requested settings are never added as repair or normalization work.

A missing snapshot rejects ordinary `preview_update` with `update_base_requires_bootstrap`. First-run callers must use `preview_bootstrap(update)`, which accepts only `Revision::Missing`, remains side-effect-free, and marks the accepted artifact to create a complete schema `1.0` document from the Rust-owned published-default registry. Any requested fields are then patched into that same one-shot bootstrap commit. Calling bootstrap preview for an existing or untrusted document returns `bootstrap_base_not_missing`.

Validation is all-or-nothing. The implementation checks every requested field in one pass and returns each field-specific `UpdateDiagnostic { field_path, code, message }`; otherwise-valid fields are not exposed as a partial preview. The accepted preview is the only Rust artifact that can enter the commit workflow.

`AcceptedUserSettingsUpdate::diagnostics()` carries non-rejecting effect diagnostics: effects the commit will have beyond the requested values, shown before the caller commits. It is empty for ordinary updates. Committing reports the same list on `UserSettingsCommitOutcome::Committed { revision, diagnostics }`.

`with_formid_databases_for_game(game, paths)` is the game-aware FormID database save, the write-side twin of `formid_databases_for_game`. Preview starts from the snapshot's saved mapping (or a whole mapping requested through `with_formid_databases` in the same update), replaces only the rows stored for `game`, and publishes the result as the one `FormID Databases` field. Fallout 4 VR rows are stored under `Fallout4`, and a legacy `Fallout4VR` key is removed with the `legacy_formid_databases_key_removed` effect diagnostic; every other game touches only its own key. `game` accepts the same identifiers as `with_managed_game`; an unsupported game is rejected with `invalid_enum_formid_databases_game` and an empty path with `invalid_value_formid_databases`. One update carries at most one save. See [`formid-settings-boundary.md`](formid-settings-boundary.md#game-aware-save-the-vr-save-rule).

## Conflict-safe commit

`AcceptedUserSettingsUpdate::commit(classic_root)` first checks the current exact-byte SHA-256 `Revision` against the preview revision. An already-stale request returns `UserSettingsCommitOutcome::Conflict { expected_revision, actual_revision }` without creating a lock file or changing the newer document. Otherwise it acquires the exclusive cross-process lock on the persistent `CLASSIC Settings.yaml.commit.lock` sibling, reopens the canonical document, and repeats the revision check before any patch or publication. This second check protects against an edit arriving after the preflight; a conflict at this boundary may retain the coordination lock. A matching revision patches only the accepted canonical fields and returns `Committed { revision, diagnostics }`, where `diagnostics` repeats the accepted preview's effect diagnostics; rejected previews never produce an accepted artifact and therefore cannot call this operation. The early no-write conflict behavior matches the stateless CXX commit seam.

Publication serializes the freshly reopened and semantically preserved YAML tree and hands the complete bytes to [Durable Publication](classic-durable-publication.md), which stages them in the canonical path's own directory, writes, flushes, synchronizes, and atomically publishes. A failure at any of those steps leaves the canonical path holding its prior content and removes the staging artifact; the shared module does not report a separate cleanup failure, so `commit_temp_cleanup_failed` remains part of the published vocabulary but is no longer emitted. The lock file is intentionally retained so deleting it cannot race another process opening the same coordination path. Directory metadata synchronization is performed where the platform exposes it; its outcome is deliberately not surfaced on this operation (see the durability note below). Comments, quoting, whitespace, and mapping order may change, but unknown structures, compatibility aliases, and untouched invalid known values remain semantically intact.

This crate carries no stage enum of its own: it uses [`classic_durable_publication::PublicationStage`](classic-durable-publication.md) directly and keeps only the projection from a stage onto the error code it publishes for that stage. That projection is the part it cannot share, because the shared vocabulary's terminal stage is `Publish` while the code published for it is `commit_replace_failed`. Every code below is preserved unchanged, including `commit_replace_failed` and the per-operation `*_replace_failed` codes derived from it; a test pins the terminal row on its own so it cannot be assumed symmetric with the other four.

Durable Publication always reports whether the published namespace entry reached the platform's durability barrier. This operation discards that outcome, because surfacing it would add new stable codes to the C++ surface. The signal was equally discarded before the module was adopted; it is now discarded in a named expression rather than by omitting a check.

Operational failures return `UserSettingsCommitError { code, message }`. Stable publication codes are `commit_lock_open_failed`, `commit_lock_failed`, `commit_source_unavailable`, `commit_parse_failed`, `commit_patch_failed`, `commit_serialize_failed`, `commit_temp_create_failed`, `commit_temp_write_failed`, `commit_temp_flush_failed`, `commit_temp_sync_failed`, `commit_replace_failed`, and `commit_temp_cleanup_failed`.

Preview-specific rejection codes include `invalid_enum_update_source`, `invalid_enum_game_version`, `invalid_range_gui_geometry_width`, `invalid_range_gui_geometry_height`, `invalid_range_iced_main_window_width`, `invalid_range_iced_main_window_height`, `invalid_range_iced_papyrus_window_width`, `invalid_range_iced_papyrus_window_height`, `invalid_range_iced_results_zoom_percent`, `invalid_range_iced_results_list_width_percent`, `iced_transition_disallows_non_iced_fields`, `iced_transition_requires_iced_fields`, the `invalid_path_*` codes for every optional setup path, `invalid_value_formid_databases`, `invalid_path_unsolved_logs_destination`, `invalid_path_custom_scan_input`, `invalid_range_max_concurrent_scans`, `update_base_requires_bootstrap`, `bootstrap_base_not_missing`, and `update_base_not_commit_eligible`. The CXX bridge also returns `invalid_enum_gui_window` when a caller supplies an unknown stable tab token.

Stable diagnostic codes currently include:

- `migration_required_previous_location`
- `migration_required_unversioned_document`
- `migration_required_flat_classic_config`
- `invalid_type_update_check`
- `invalid_enum_managed_game`
- `invalid_enum_game_version`
- `invalid_type_game_root` / `invalid_path_game_root`
- `invalid_type_game_executable` / `invalid_path_game_executable`
- `invalid_type_documents_root` / `invalid_path_documents_root`
- `invalid_type_ini_folder` / `invalid_path_ini_folder`
- `invalid_type_mods_folder` / `invalid_path_mods_folder`
- `invalid_type_papyrus_log` / `invalid_path_papyrus_log`
- `invalid_type_fcx_mode`
- `invalid_type_simplify_logs`
- `invalid_type_show_statistics`
- `invalid_type_show_formid_values`
- `invalid_type_formid_databases`
- `invalid_type_move_unsolved_logs`
- `invalid_type_unsolved_logs_destination`
- `invalid_path_unsolved_logs_destination`
- `invalid_type_custom_scan_input`
- `invalid_path_custom_scan_input`
- `invalid_type_max_concurrent_scans`
- `invalid_range_max_concurrent_scans`
- `invalid_value_formid_databases`
- `canonical_alias_conflict_ini_folder`
- `canonical_alias_conflict_mods_folder`
- `canonical_alias_conflict_custom_scan_folder`
- `canonical_alias_conflict_auto_switch_after_scan`
- `invalid_type_frontend_state`
- `invalid_type_frontend_preferences`
- `invalid_type_frontend_auto_switch_after_scan`
- `invalid_type_frontend_auto_refresh_interval_ms` / `invalid_range_frontend_auto_refresh_interval_ms`
- `invalid_type_gui_window_geometry` / `invalid_type_gui_geometry_tab`
- `invalid_type_gui_geometry_width` / `invalid_range_gui_geometry_width`
- `invalid_type_gui_geometry_height` / `invalid_range_gui_geometry_height`
- `invalid_type_gui_geometry_maximized`
- `invalid_type_tui_remembered_state`
- `invalid_type_tui_active_tab` / `invalid_range_tui_active_tab`
- `invalid_type_tui_results_panel_width` / `invalid_range_tui_results_panel_width`
- `invalid_type_tui_sort_ascending`
- `invalid_type_iced_remembered_state`
- `invalid_type_iced_main_window` / `invalid_type_iced_papyrus_window`
- `invalid_type_iced_main_window_maximized`
- `invalid_type_iced_main_window_width` / `invalid_range_iced_main_window_width`
- `invalid_type_iced_main_window_height` / `invalid_range_iced_main_window_height`
- `invalid_type_iced_papyrus_window_width` / `invalid_range_iced_papyrus_window_width`
- `invalid_type_iced_papyrus_window_height` / `invalid_range_iced_papyrus_window_height`
- `invalid_type_iced_results_zoom_percent` / `invalid_range_iced_results_zoom_percent`
- `invalid_type_iced_results_list_width_percent` / `invalid_range_iced_results_list_width_percent`
- `malformed_document`
- `unreadable_document`
- `invalid_schema_version`
- `unsupported_older_schema`
- `unsupported_future_major_schema`
- `commit_blocked_untrusted_document`

## CXX bridge and native frontend surfaces

- CXX: `classic::settings::user_settings_open_update_preferences(classic_root)` retains the narrow update-policy DTO; `user_settings_open_crash_log_scan_settings(classic_root)` and `user_settings_open_game_setup_settings(classic_root)` expose cohesive consumer groups, and `user_settings_open_gui_settings(classic_root)` opens every GUI-consumed group, frontend state included, from one revision. `UserSettingsUpdateDto` carries complete GUI geometry and TUI remembered-state transitions. `user_settings_preview_update(...)` / `user_settings_commit_update(...)` and their bootstrap variants own ordinary persistence. The standalone frontend-state open, the legacy TUI import, and in-memory plan reversal left the bridge with no frontend caller (#309).

The CXX bridge exposes migration only as `user_settings_migrate_if_required(classic_root)`, a thin wrapper over `migrate_if_required` that flattens the outcome into `UserSettingsAutomaticMigrationDto` (`status` of `not_required`, `applied`, `unavailable`, `conflict`, or `failed`; the backup path for `applied`; structured diagnostics otherwise). The plan/apply/restore exports (`user_settings_plan_migration`, `user_settings_apply_migration`, `user_settings_migration_apply_outcome`, `user_settings_restore_migration`) and their DTOs were removed with their last frontend caller when the transition became silent (ADR-0011); the core plan, apply, and receipt-authorized restore remain Rust-only. The former Node and Python surfaces retired ([ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)).

The native CLI scan path opens `CrashLogScanSettingsDto` and `GameSetupSettingsDto`, reports structured validation/migration diagnostics, and projects their safety-adjusted values into explicit Crash Log Scan facts. Parser-presence bits distinguish explicit `--game`, `--game-version`, and `--max-concurrent` overrides from CLI defaults; enable-only scan flags are additive. Configured FormID rows come from the Rust-selected `scan_formid_database_paths` projection for the effective game, so the CLI holds no Fallout 4 VR key mapping of its own. Configured FormID rows, custom scan input, setup paths, and Unsolved Logs policy therefore reach scan intake without any raw User Settings read downstream.

The destination-setting scan action uses the CXX preview/commit seam and reopens the typed snapshot after a successful commit. Every native CLI command that resolves an Installation Root first applies the silent startup migration, printing diagnostics to stderr only when it cannot run. The native CLI YAML Data and app-update checks both open Update Preferences and honor its safety-adjusted policy; disabled/degraded reads preserve their established exit behavior while diagnostics remain actionable. The GUI Game Setup path opens the typed group without writing, silently applies a required migration before its first open (logging, never presenting, a migration that cannot run), offers explicit bootstrap, runs intake from that group, and commits all caller-accepted detected and manual paths as one revision-anchored update. A successful startup-path commit immediately refreshes the cohesive GUI snapshot consumed by same-session scans. Staging and custom-scan actions select only the path changed by that user action and commit against the displayed GUI revision. GUI geometry read/write uses the cohesive typed GUI snapshot and update bridge.

The native TUI opens that same revision-cohesive store directly. Crash Log Scan and Game Setup facts, path inputs, backup roots, result discovery/refresh policy, automatic Results switching, and remembered presentation state all come from the typed groups. The TUI applies silent startup migration and silent startup bootstrap (ADR-0014) before its first open and logs, rather than reports, any migration or bootstrap outcome that cannot run; the Settings overlay explains read-only migration/untrusted states, while explicit saves retain a defensive `Missing`-on-Save `preview_bootstrap` fallback for unwritable roots. Path and presentation saves use explicit all-or-nothing updates and reopen after success; degraded reads, invalid values, import failures, and revision conflicts use the existing status/Settings-overlay conventions. `state.json` is never a runtime store after the cutover and is read only by the explicit verified import action. No maintained frontend constructs or persists first-party User Settings through generic YAML operations.

## Validation

Focused checks:

```powershell
cargo test -p classic-user-settings-core
cargo test -p classic-user-settings-core --test migration_planning_behavior
cargo test -p classic-user-settings-core --test migration_persistence_behavior
cargo test -p classic-user-settings-core --test compatibility_contract
cargo test -p classic-cpp-bridge test_user_settings_frontend_state_bridge
cargo xtask user-settings-ownership
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test -CTestName "App update honors disabled typed User Settings before checking the network,App update fails closed for malformed User Settings"
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test -CTestName classic-gui-test-mainwindow-geometry
```

The compatibility source of truth remains [`tests/fixtures/user_settings_compatibility/expectations.json`](../../tests/fixtures/user_settings_compatibility/expectations.json), with its contract guard and public-interface behavioral coverage owned by this crate. The checked-in fixtures cover canonical, alias-only, conflicting-alias, invalid-known-value, and unknown-entry documents. `cargo xtask user-settings-ownership` ([repository gates](../development/repository-gates.md)) enforces exclusive Rust ownership of User Settings policy as a blocking gate in `ci-rust.yml`.
