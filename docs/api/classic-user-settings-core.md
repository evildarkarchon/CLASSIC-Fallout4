# `classic-user-settings-core` API Guide

Contributor-facing documentation for [`business-logic/classic-user-settings-core/`](../../business-logic/classic-user-settings-core).

## Purpose

`classic-user-settings-core` is the deep Rust owner for CLASSIC User Settings. [`UserSettings::open`](../../business-logic/classic-user-settings-core/src/document.rs) takes an explicit CLASSIC root and returns a typed snapshot without creating, moving, repairing, canonicalizing, or touching either supported source file. Interactive frontends call [`prepare_interactive_startup`](../../business-logic/classic-user-settings-core/src/interactive_startup.rs) once at launch for single-pass Silent Startup Migration and Silent Startup Bootstrap ([ADR-0016](../adr/0016-unified-interactive-user-settings-startup-and-commits.md)). [`UserSettings::plan_migration`](../../business-logic/classic-user-settings-core/src/migration.rs) derives a deterministic, reversible proposal from that retained snapshot without touching disk; callers explicitly apply an approved plan and may explicitly restore its verified retained backup. Post-consent behavioral saves use [`UserSettings::commit_update`](../../business-logic/classic-user-settings-core/src/commit.rs) (or [`UserSettings::commit_current_update`](../../business-logic/classic-user-settings-core/src/commit.rs) for one-shot non-interactive CLI flag writes), remembered presentation state uses [`UserSettings::commit_frontend_state_transition`](../../business-logic/classic-user-settings-core/src/commit.rs), and pure [`UserSettings::preview_update`](../../business-logic/classic-user-settings-core/src/update.rs), [`UserSettings::preview_bootstrap`](../../business-logic/classic-user-settings-core/src/update.rs), and [`AcceptedUserSettingsUpdate::commit`](../../business-logic/classic-user-settings-core/src/commit.rs) remain Rust-only building blocks.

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
- `diagnostics()` — ordered structured `Diagnostic` values (with private fields, `code()` / `message()` getters, and a public `#[must_use] Diagnostic::new(code, message)` constructor so downstream consumers and tests such as `classic-scan-presentation` via `classic_scan_launch::UserSettingsDiagnostic` can construct plain diagnostic values purely in memory without disk fixtures under [ADR-0033](../adr/0033-constructable-scan-presentation-metadata-records.md))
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

### Vocabulary Tokens for the document, option, and startup-log enums

`SourceLocation`, `DocumentClassification`, `CommitEligibility`, `PreferenceOrigin`, `MigrationChangeKind`, `GameVersionSelection`, `UpdateSource`, and `StartupLogLevel` implement the [Vocabulary naming contract](classic-vocabulary.md), so this crate owns both names for every variant: the frozen Vocabulary Token from `as_str()` and the reworkable Display Label from `label()` ([ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)).

| Enum | Vocabulary Tokens |
| --- | --- |
| `SourceLocation` | `canonical`, `legacy`, `missing` |
| `DocumentClassification` | `current`, `unversioned`, `older`, `newer_compatible`, `future_major`, `legacy_flat`, `malformed`, `missing` |
| `CommitEligibility` | `eligible`, `requires_migration`, `blocked_untrusted` |
| `PreferenceOrigin` | `document`, `default`, `degraded_fallback` |
| `GameVersionSelection` | `auto`, `Original`, `NextGen`, `AnniversaryEdition`, `VR` (labels: `Auto`, `Original`, `NextGen`, `AnniversaryEdition`, `VR`) |
| `UpdateSource` | `GitHub`, `Both` (labels: `GitHub`, `Both`) |
| `StartupLogLevel` | `info`, `warning` (labels: `Info`, `Warning`) |

The CXX bridge projects these rather than keeping its own tables: `user_settings_validation_metadata()` projects ordered `(token, label)` `UserSettingsOptionDto` lists from `GameVersionSelection::VARIANTS` and `UpdateSource::VARIANTS` for `classic-gui` and `classic-cli`, and `UserSettingsStartupLogEntryDto.level` projects `StartupLogLevel::as_str()`. The reverse-parse paths that reconstruct a review-only migration plan from a caller-supplied source-location token derive their accepted inputs from the same variant list, so the forward and reverse directions cannot disagree.

Changing a token is breaking for CXX bridge and frontend consumers; rewording a label is not. Document-state Display Labels (`SourceLocation`, `DocumentClassification`, `CommitEligibility`, `PreferenceOrigin`, `MigrationChangeKind`) stay Rust-only until a frontend renders them.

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

`UpdatePreferences::update_source()` returns the typed `UpdateSource::GitHub` or `UpdateSource::Both` compatibility selection (implementing `classic_vocabulary::Vocabulary`), with provenance from `update_source_origin()`. Canonical and case-insensitive legacy spellings are accepted. Missing values use the published `GitHub` default; invalid or untrusted values also fall back to `GitHub` with `DegradedFallback` provenance and a structured diagnostic.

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

`GameVersionSelection` implements `classic_vocabulary::Vocabulary` (`VARIANTS`, canonical `as_str()`, and UI `label()`), keeping `auto` distinct from concrete Original, NextGen, Anniversary Edition, and VR selections while `GameVersionSelection::parse` continues accepting legacy `"Auto"` and `"AE"` read/CLI shorthand. Concurrency is valid from `0` through the exported `MAX_CONCURRENT_SCANS_MAX` (`32`). An Unsolved Logs Destination and a `SCAN Custom Path` / `Custom Scan Folder` value must be empty/null or pass the exported `is_absolute_user_path(&str) -> bool` helper (accepting native, Unix/Proton leading `/`, Windows drive `X:/` / `X:\`, and UNC `\\` / `//` spellings on every build platform; [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)). FormID database strings remain unresolved and unnormalized verbatim because Crash Log Scan preparation later resolves relative database paths against CLASSIC Data.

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

`GameSetupSettings::resolved_papyrus_log_path(&self) -> Option<PathBuf>` owns the single canonical **Papyrus Monitor** path-resolution rule ([ADR-0022](../adr/0022-deepen-papyrus-monitor-lifecycle-and-path-resolution.md)). It prefers a trimmed non-empty explicit `Papyrus Log Path` override (`papyrus_log()`), otherwise derives `<documents_root>/Logs/Script/Papyrus.0.log` from a trimmed non-empty effective `documents_root()`, and returns `None` when both are absent or whitespace-only. Keeping this method on `GameSetupSettings` shares one rule across `classic-iced`, `classic-tui`, and `classic-cpp-bridge` (which projects it on `GameSetupSettingsDto` as `has_resolved_papyrus_log` / `resolved_papyrus_log`) without reopening User Settings from disk and preserves ADR-0009's boundary keeping `classic-scanlog-core` free of a normal `classic-user-settings-core` dependency.

## Frontend state

`FrontendState` is a widget-independent projection of remembered presentation state. Rust owns the persisted value shapes, defaults, validation, provenance, and diagnostics; Qt and Ratatui keep control of widget sizing, rendering, and interaction behavior.

| Namespace | Typed values | Published and invalid fallback |
| --- | --- | --- |
| `UI.preferences` | `auto_switch_after_scan`, `auto_refresh_interval_ms` | `true`, `5000` ms |
| `UI.window_geometry.main_tab` | positive `u32` width/height, boolean maximized | `640 x 500`, not maximized |
| `UI.window_geometry.backups_tab` | positive `u32` width/height, boolean maximized | `750 x 580`, not maximized |
| `UI.window_geometry.articles_tab` | positive `u32` width/height, boolean maximized | `550 x 350`, not maximized |
| `UI.window_geometry.results_tab` | positive `u32` width/height, boolean maximized | `750 x 450`, not maximized |
| `UI.tui` | active tab `0..=TUI_ACTIVE_TAB_MAX` (`0..=3`), `u16` Results-panel width, boolean ascending sort | `0`, `30`, `false` |
| `UI.iced.main_window` | boolean maximized, positive `u32` width/height | not maximized, `1120 x 740` |
| `UI.iced.papyrus_window` | positive `u32` width/height | `420 x 360` |
| `UI.iced.results_zoom_percent` | `u16` in `ICED_RESULTS_ZOOM_PERCENT_MIN..=ICED_RESULTS_ZOOM_PERCENT_MAX` (`80..=200`) | `100` |
| `UI.iced.results_list_width_percent` | `u8` in `ICED_RESULTS_LIST_WIDTH_PERCENT_MIN..=ICED_RESULTS_LIST_WIDTH_PERCENT_MAX` (`20..=60`) | `30` |

These validation bounds (`MAX_CONCURRENT_SCANS_MAX`, `ICED_RESULTS_ZOOM_PERCENT_MIN`, `ICED_RESULTS_ZOOM_PERCENT_MAX`, `ICED_RESULTS_LIST_WIDTH_PERCENT_MIN`, `ICED_RESULTS_LIST_WIDTH_PERCENT_MAX`, and `TUI_ACTIVE_TAB_MAX`) are exported from crate root so `classic-iced`, `classic-tui`, and `classic::settings` never duplicate numeric limits ([ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)).

Every leaf has a matching `*_origin()` accessor (`FrontendState::iced()` returns `&IcedRememberedState`, exposing `main_window() -> &WindowGeometry`, `papyrus_window() -> &IcedWindowSize`, `results_zoom_percent()`, and `results_list_width_percent()`). A missing leaf uses `PreferenceOrigin::Default`; an invalid leaf uses the documented value with `DegradedFallback` while valid sibling leaves remain available. A malformed, unreadable, older-incompatible, or future-major document exposes the same presentation-safe values with `DegradedFallback` provenance. `UI.iced` is an additive sibling namespace inside `schema_version: "1.0"`, so existing `1.0` documents stay `Current` without migration churn and Qt/`classic-tui` commits preserve `UI.iced` losslessly via `original_bytes()`. No `(x, y)` window coordinates are persisted; `classic-iced` clamps restored dimensions to its own layout minimums. The Results-panel width in `UI.tui` deliberately accepts the full `u16` range, including zero, so the canonical representation can import the legacy TUI document without inventing a new widget constraint; a frontend may still clamp it while rendering.

`UI.preferences.auto_switch_after_scan` is canonical. The live GUI-era `CLASSIC_Settings.Auto Switch After Scan` label remains readable as a compatibility alias so the existing settings-dialog writer continues to affect later reads. When both booleans are valid and conflict, the canonical value wins and `canonical_alias_conflict_auto_switch_after_scan` is reported. The legacy flat `auto_switch_to_results` and `auto_refresh_interval_ms` fields are also projected for a later explicit migration.

Opening User Settings never probes or imports the retired TUI platform-config `state.json`; `UI.tui` is its canonical shared destination. `import_legacy_tui_state(classic_root, legacy_state_path)` is the explicit import seam available to every maintained interface. It validates the three known JSON leaves, publishes and verifies deterministic `<sha256>` content-addressed backups under `CLASSIC Backup/User Settings/TUI State Imports/` through [Durable Publication](classic-durable-publication.md)'s `publish_verified_backup(VerifiedBackup::content_addressed(...))` (both the legacy JSON source and, when present, the exact pre-import User Settings base), fails closed before touching live User Settings if either backup fails verification (`legacy_tui_state_backup_verify_failed` / `legacy_tui_state_settings_backup_verify_failed`) or reports unproven namespace durability (`legacy_tui_state_backup_temp_sync_failed` / `legacy_tui_state_settings_backup_temp_sync_failed`), rechecks both sources for conflicts, and then bootstraps or commits one all-or-nothing `UI.tui` transition. Migration-required and untrusted User Settings bases remain unchanged, conflicts never overwrite newer bytes, and the legacy source is left dormant in place. Unknown legacy JSON is retained in the exact backup. The applied receipt reports both backup paths and supports conflict-safe explicit restore to either the exact prior document or the prior missing state; all backups remain retained. Unknown `UI` namespaces and unknown entries within `preferences`, `window_geometry`, individual tab mappings, and `tui` remain in `original_bytes()` unchanged. Invalid known nodes are likewise retained rather than repaired during open.

Remembered presentation-state persistence for all three interactive frontends is split at compile time from behavioral [`UserSettingsUpdate`](../../business-logic/classic-user-settings-core/src/update.rs) writes ([ADR-0016](../adr/0016-unified-interactive-user-settings-startup-and-commits.md)). Callers construct a typed `FrontendStateTransition` — `GuiWindowGeometry { window, maximized, width, height }`, `Iced(IcedStateTransition)`, or `Tui(TuiRememberedStateTransition)` — and persist it through `UserSettings::commit_frontend_state_transition(classic_root, expected_revision, transition) -> Result<UserSettingsFrontendTransitionOutcome, UserSettingsCommitError>`.

`commit_frontend_state_transition` rejects an empty `IcedStateTransition` before touching disk (`iced_transition_requires_iced_fields`), validates all transition leaves together, retries at most once on concurrent conflict, never auto-bootstraps a `Missing` document (`update_base_requires_bootstrap`), preserves behavioral settings, sibling frontend namespaces, unknown entries, and compatibility aliases losslessly, and returns `UserSettingsFrontendTransitionOutcome::Committed { settings }` with the freshly reopened snapshot. On Qt GUI, `MainWindow::saveTabGeometry(...)` delegates through `GuiUserSettings::commitFrontendTransition(...)` and `classic::settings::user_settings_commit_frontend_geometry_transition(...)` into this seam; `UI.iced` and `UI.tui` transitions stay Rust-only under the consumer-driven bridge rule ([ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)).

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

For a matching plan, apply publishes and verifies the exact original bytes at a deterministic `<sha256>` content-addressed path under `<CLASSIC root>/CLASSIC Backup/User Settings/Migrations/` through [Durable Publication](classic-durable-publication.md)'s `publish_verified_backup(VerifiedBackup::content_addressed(...))`. When that path already exists (such as during a restore-then-reapply sequence), Durable Publication never overwrites or blindly trusts it: it synchronizes the backup's parent directory on Unix so durability is proven even on reuse, then rereads and byte-compares against the retained original, aborting with `migration_backup_verify_failed` without clobbering if the on-disk backup was tampered with. If backup durability is `Durability::Unknown`, apply fails closed with `migration_backup_sync_failed` before touching live User Settings. Only after the backup is verified and durable does apply atomically publish the approved proposed bytes at the canonical destination via `classic_durable_publication::publish`. Success is reported only after `UserSettings::open` returns the expected destination location, exact bytes, and SHA-256 revision. A post-publication verification failure restores the last accepted source before returning an error.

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

`migrate_if_required(classic_root) -> AutomaticMigrationOutcome` is the standalone entry point for the transition from a legacy document (flat `ClassicConfig` shape, unversioned nested shape, or the previous `CLASSIC Data/` location) to the canonical store (ADR-0011). Non-interactive `classic-cli` commands that resolve an Installation Root call it once before their first open so read-only CLI runs never bootstrap `CLASSIC Settings.yaml`. Interactive frontends (`classic-gui`, `classic-tui`, and `classic-iced`) run Silent Startup Migration and Silent Startup Bootstrap together through `prepare_interactive_startup` below ([ADR-0016](../adr/0016-unified-interactive-user-settings-startup-and-commits.md)).

It opens the document and acts only when `commit_eligibility()` is `RequiresMigration` and the plan is `required()`; it then runs the same `plan_migration()` + `apply()` path described above, so the verified content-addressed backup, conflict check, and post-publication rollback are unchanged. Missing documents are never created, and optional alias canonicalization of a current document is never applied silently. Outcomes:

- `NotRequired`: nothing was written
- `Applied(UserSettingsMigrationReceipt)`: published and reopened; the receipt names the retained backup
- `Unavailable(Vec<MigrationDiagnostic>)`: no trusted migration edge; nothing was written and the document stays read-only
- `Conflict { expected_revision, actual_revision }`: another process changed the document; nothing was written, and the next start retries
- `Failed(UserSettingsMigrationError)`: backup, publication, or verification failed; any publication was rolled back

Frontends log non-applied outcomes rather than surfacing them: the GUI status bar and TUI status line are reserved for scan progress. `UserSettings::open` and ordinary commits still never migrate.

## Single-pass interactive startup and silent startup bootstrap

`prepare_interactive_startup(classic_root) -> InteractiveStartupOutcome` is the sole public entry point for interactive startup migration and Silent Startup Bootstrap ([ADR-0016](../adr/0016-unified-interactive-user-settings-startup-and-commits.md)). The underlying `bootstrap_if_missing` helper is crate-internal (`pub(crate)`), enforcing migration-before-bootstrap ordering at compile time. All three interactive frontends (`classic-gui` via `classic::settings::user_settings_prepare_interactive_startup`, `classic-tui`, and `classic-iced`) call it once at launch without prompting; non-interactive `classic-cli` commands do not call it, and `UserSettings::open` remains strictly read-only.

`prepare_interactive_startup` opens User Settings once and returns `InteractiveStartupOutcome { settings, migration, bootstrap }`:

- On a current canonical document, it performs no writes and returns that snapshot directly (`NotRequired`, `NotRequired`).
- On a document with `CommitEligibility::RequiresMigration`, it runs Silent Startup Migration and skips bootstrap (`bootstrap: NotRequired`), reopening once on `Applied` or `Conflict` and returning the read-only snapshot on `Unavailable` or `Failed`.
- On `Revision::Missing`, it runs Silent Startup Bootstrap — publishing `preview_bootstrap(UserSettingsUpdate::default())` through the cross-process locked Durable Publication seam — reopening once on `Bootstrapped` or `Conflict` and returning in-memory `UserSettings::published_defaults()` (`Revision::Missing`) on `Failed`.
- On malformed, incompatible, or unreadable documents, it leaves disk untouched and returns the degraded snapshot.

`AutomaticBootstrapOutcome` variants:

- `NotRequired`: a canonical or legacy User Settings document already existed (or migration ran), so nothing was written
- `Bootstrapped { revision }`: a complete schema `1.0` document was durably published from the Rust-owned published-default registry
- `Conflict { expected_revision, actual_revision }`: another process created the document concurrently; nothing was overwritten, and `prepare_interactive_startup` reopens the winner
- `Failed(UserSettingsCommitError)`: locking, serialization, or publication failed (for example on a read-only Installation Root); callers log the failure and continue with the returned in-memory published defaults

`AutomaticMigrationOutcome`, `AutomaticBootstrapOutcome`, and `InteractiveStartupOutcome` each expose `startup_log_entries(&self) -> Vec<StartupLogEntry>` ([ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)), projecting core-owned `StartupLogEntry { level: StartupLogLevel::{Info, Warning}, message }` records in startup order (migration before bootstrap):

- `NotRequired` emits no entries.
- `Applied` and `Bootstrapped` each emit one `StartupLogLevel::Info` entry.
- `Unavailable` emits one `StartupLogLevel::Warning` entry per `[code]: message` diagnostic (or a fallback warning when empty), fixing `classic-iced`'s previously dropped `Unavailable` diagnostics.
- `Conflict` and `Failed` each emit one `StartupLogLevel::Warning` entry naming expected/actual revisions or `[code]: message`.

Frontends consume these projected entries directly without blocking startup or writing status-line text: `classic-tui` and `classic-iced` log both `Info` and `Warning` entries via `tracing`, `classic-gui` logs `Warning` entries via `qWarning()`, and `classic-cli` prints `Warning` entries to `stderr` only (preserving [ADR-0011](../adr/0011-silent-user-settings-migration.md) silence on `NotRequired` and `Applied`). If startup bootstrap failed on an unwritable Installation Root, an explicit post-consent Settings save still authorizes bootstrap-with-update by passing `&Revision::Missing` to `UserSettings::commit_update`.

## User Settings Update preview

`UserSettingsUpdate` is an explicit request builder covering Update Check, Update Source, Auto Switch After Scan, and every field in `CrashLogScanSettings` and `GameSetupSettings`. Remembered presentation state for Qt GUI geometry, `UI.tui`, and `UI.iced` is intentionally excluded from `UserSettingsUpdate` and lives on `FrontendStateTransition` instead ([ADR-0016](../adr/0016-unified-interactive-user-settings-startup-and-commits.md)). Pure `UserSettings::preview_update(update)` and `UserSettings::preview_bootstrap(update)` remain Rust-only building blocks (the stateless CXX preview exports were removed under ADR-0013 and ADR-0016). `UserSettings::preview_update(update)` performs no I/O and returns exactly one of:

- `UserSettingsUpdatePreview::Accepted(AcceptedUserSettingsUpdate)` when every requested field is valid
- `UserSettingsUpdatePreview::Rejected(Vec<UpdateDiagnostic>)` when the base snapshot is not commit-eligible or any requested field is invalid

An accepted preview is anchored to the opened `Revision` and contains only the requested canonical `UserSettingsUpdateField` values. Existing aliases, unknown entries, unrelated known-invalid values, and non-requested settings are never added as repair or normalization work.

A missing snapshot rejects ordinary `preview_update` with `update_base_requires_bootstrap`. First-run callers using the lower-level preview building block use `preview_bootstrap(update)`, which accepts only `Revision::Missing`, remains side-effect-free, and marks the accepted artifact to create a complete schema `1.0` document from the Rust-owned published-default registry. Any requested fields are then patched into that same one-shot bootstrap commit. Calling bootstrap preview for an existing or untrusted document returns `bootstrap_base_not_missing`.

Validation is all-or-nothing. The implementation checks every requested field in one pass and returns each field-specific `UpdateDiagnostic { field_path, code, message }`; otherwise-valid fields are not exposed as a partial preview.

`AcceptedUserSettingsUpdate::diagnostics()` carries non-rejecting effect diagnostics: effects the commit will have beyond the requested values, shown before the caller commits. It is empty for ordinary updates. Committing reports the same list on `UserSettingsCommitOutcome::Committed { revision, diagnostics }` and `UserSettingsUpdateCommitOutcome::Committed { settings, diagnostics }`.

`with_formid_databases_for_game(game, paths)` is the game-aware FormID database save, the write-side twin of `formid_databases_for_game`. Preview starts from the snapshot's saved mapping (or a whole mapping requested through `with_formid_databases` in the same update), replaces only the rows stored for `game`, and publishes the result as the one `FormID Databases` field. Fallout 4 VR rows are stored under `Fallout4`, and a legacy `Fallout4VR` key is removed with the `legacy_formid_databases_key_removed` effect diagnostic; every other game touches only its own key. `game` accepts the same identifiers as `with_managed_game`; an unsupported game is rejected with `invalid_enum_formid_databases_game` and an empty path with `invalid_value_formid_databases`. One update carries at most one save. See [`formid-settings-boundary.md`](formid-settings-boundary.md#game-aware-save-the-vr-save-rule).

## Conflict-safe commit

Interactive post-consent saves use `UserSettings::commit_update(classic_root, expected_revision, update) -> Result<UserSettingsUpdateCommitOutcome, UserSettingsCommitError>` ([ADR-0016](../adr/0016-unified-interactive-user-settings-startup-and-commits.md)):

- Returns `Err(commit_source_unavailable)` when disk is unreadable (`Revision::Unavailable`).
- Compares the observed disk revision against `expected_revision` **before** running field validation so any drift — external edit, deletion, creation, or corruption — returns `UserSettingsUpdateCommitOutcome::Conflict { expected_revision, actual_revision }` without creating a lock file.
- Authorizes bootstrap-with-update when both `expected_revision` and disk are `Revision::Missing`.
- Rejects invalid fields or matching `RequiresMigration` / `BlockedUntrusted` bases all-or-nothing (`UserSettingsUpdateCommitOutcome::Rejected { diagnostics }`) without creating a lock file.
- Acquires the exclusive cross-process lock on `CLASSIC Settings.yaml.commit.lock`, rechecks the exact-byte revision, publishes all accepted fields atomically, reopens the published document under the lock, and returns `UserSettingsUpdateCommitOutcome::Committed { settings, diagnostics }`.

One-shot non-interactive CLI flag writes with no prior displayed revision use `UserSettings::commit_current_update(classic_root, update) -> Result<UserSettingsUpdateCommitOutcome, UserSettingsCommitError>`. It opens User Settings once, bootstraps from published defaults when `Missing` or patches the current document when `Current`/`NewerCompatible`, rejects invalid fields or `RequiresMigration`/`BlockedUntrusted` bases without creating a lock file, detects mid-commit races under the lock as `Conflict`, and returns the freshly reopened snapshot on `Committed`.

The lower-level Rust-only building block `AcceptedUserSettingsUpdate::commit(classic_root)` performs the same preflight revision check, exclusive `CLASSIC Settings.yaml.commit.lock` recheck, and atomic publication, returning `UserSettingsCommitOutcome::Committed { revision, diagnostics }` or `UserSettingsCommitOutcome::Conflict { expected_revision, actual_revision }`.

Publication serializes the freshly reopened and semantically preserved YAML tree and hands the complete bytes to [Durable Publication](classic-durable-publication.md), which stages them in the canonical path's own directory, writes, flushes, synchronizes, and atomically publishes. A failure at any of those steps leaves the canonical path holding its prior content and removes the staging artifact; the shared module does not report a separate cleanup failure, so `commit_temp_cleanup_failed` remains part of the published vocabulary but is no longer emitted. The lock file is intentionally retained so deleting it cannot race another process opening the same coordination path. Directory metadata synchronization is performed where the platform exposes it; its outcome is deliberately not surfaced on this operation (see the durability note below). Comments, quoting, whitespace, and mapping order may change, but unknown structures, compatibility aliases, and untouched invalid known values remain semantically intact.

This crate carries no stage enum of its own: it uses [`classic_durable_publication::PublicationStage`](classic-durable-publication.md) directly and keeps only the projection from a stage onto the error code it publishes for that stage. That projection is the part it cannot share, because the shared vocabulary's terminal stage is `Publish` while the code published for it is `commit_replace_failed`. Every code below is preserved unchanged, including `commit_replace_failed` and the per-operation `*_replace_failed` codes derived from it; a test pins the terminal row on its own so it cannot be assumed symmetric with the other four.

Durable Publication always reports whether the published namespace entry reached the platform's durability barrier. Migration and legacy TUI state import backups fail closed before replacing live User Settings when `PublishedBackup::into_durability()` returns `Durability::Unknown` (using their existing `migration_backup_sync_failed`, `legacy_tui_state_backup_temp_sync_failed`, and `legacy_tui_state_settings_backup_temp_sync_failed` codes). Ordinary target replacements (commits, migration publishes, and restores) call `classic_durable_publication::publish` directly and explicitly name-discard target `Durability::Unknown` via `into_durability()`, because surfacing post-replacement uncertainty would add new stable codes to the C++ surface (tracked separately under #153).

Operational failures return `UserSettingsCommitError { code, message }`. Stable publication codes are `commit_lock_open_failed`, `commit_lock_failed`, `commit_source_unavailable`, `commit_parse_failed`, `commit_patch_failed`, `commit_serialize_failed`, `commit_temp_create_failed`, `commit_temp_write_failed`, `commit_temp_flush_failed`, `commit_temp_sync_failed`, `commit_replace_failed`, and `commit_temp_cleanup_failed`.

Validation and transition rejection codes include `invalid_enum_update_source`, `invalid_enum_managed_game`, `invalid_enum_game_version`, `invalid_enum_formid_databases_game`, `invalid_range_gui_geometry_width`, `invalid_range_gui_geometry_height`, `invalid_range_tui_active_tab`, `invalid_range_tui_results_panel_width`, `invalid_range_iced_main_window_width`, `invalid_range_iced_main_window_height`, `invalid_range_iced_papyrus_window_width`, `invalid_range_iced_papyrus_window_height`, `invalid_range_iced_results_zoom_percent`, `invalid_range_iced_results_list_width_percent`, `iced_transition_requires_iced_fields`, the `invalid_path_*` codes for every optional setup path, `invalid_value_formid_databases`, `invalid_path_unsolved_logs_destination`, `invalid_path_custom_scan_input`, `invalid_range_max_concurrent_scans`, `update_base_requires_bootstrap`, `bootstrap_base_not_missing`, and `update_base_not_commit_eligible`. The CXX bridge also returns `invalid_enum_gui_window` when a caller supplies an unknown stable tab token to `user_settings_commit_frontend_geometry_transition`.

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

- CXX: `classic::settings` exposes exactly what `classic-cli` and `classic-gui` call under [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md), [ADR-0016](../adr/0016-unified-interactive-user-settings-startup-and-commits.md), and [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md):
  - `user_settings_open_update_preferences(classic_root)` (narrow update-policy DTO for `classic-cli`)
  - `user_settings_migrate_if_required(classic_root)` (silent startup migration alone for non-interactive `classic-cli`, carrying core-owned `log_entries: Vec<UserSettingsStartupLogEntryDto>`)
  - `user_settings_prepare_interactive_startup(classic_root)` (single-pass migration + silent bootstrap + core-owned `log_entries` + cohesive `GuiSettingsSnapshotDto` on `InteractiveStartupSettingsDto` for `classic-gui`)
  - `user_settings_open_gui_settings(classic_root)` and `user_settings_gui_published_defaults()` (revision-cohesive GUI snapshot and read-only published defaults)
  - `user_settings_validation_metadata()` (core-owned `MAX_CONCURRENT_SCANS_MAX` plus ordered `(token, label)` `UserSettingsOptionDto` lists from `GameVersionSelection::VARIANTS` and `UpdateSource::VARIANTS`)
  - `user_settings_is_absolute_path(path)` (cross-platform absolute path validation delegating to `is_absolute_user_path`)
  - `user_settings_commit_update(classic_root, base_revision, update)` (revision-anchored post-consent commit where `"missing"` authorizes bootstrap-with-update)
  - `user_settings_commit_current(classic_root, update)` (one-shot non-interactive CLI flag write)
  - `user_settings_commit_frontend_geometry_transition(classic_root, base_revision, transition)` (replay-safe GUI window geometry transition delegating to `UserSettings::commit_frontend_state_transition`)

The stateless preview exports (`user_settings_preview_update`, `user_settings_preview_bootstrap`), `user_settings_commit_bootstrap`, subset openers (`user_settings_open_crash_log_scan_settings`, `user_settings_open_game_setup_settings`), `UserSettingsUpdatePreviewDto`, and `UserSettingsUpdateFieldDto` were removed with their last frontend callers ([ADR-0016](../adr/0016-unified-interactive-user-settings-startup-and-commits.md)), and `UserSettingsUpdateDto` carries only behavioral update fields. The plan/apply/restore migration exports (`user_settings_plan_migration`, `user_settings_apply_migration`, `user_settings_migration_apply_outcome`, `user_settings_restore_migration`) were removed when migration became silent (ADR-0011); the standalone frontend-state open, legacy TUI import, and in-memory plan reversal left the bridge in #309. All retired core capabilities remain Rust-only API. The former Node and Python surfaces retired ([ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)).

Every native CLI command that resolves an Installation Root first calls `user_settings_migrate_if_required` alone so read-only CLI runs never bootstrap `CLASSIC Settings.yaml`, printing only `level == "warning"` entries from `log_entries` to `stderr` (preserving ADR-0011 silence on `NotRequired` and `Applied`). CLI argument parsing (`classic-cli/src/cli_args.cpp`, linked into `classic-cli-bridge-lib` while keeping `classic-cli-tests` bridge-free) sources `--max-concurrent` bounds, `--game-version` options (preserving `--game-version AE` shorthand via Rust's `GameVersionSelection::parse` without manual C++ rewriting), and `--unsolved-logs-destination` absoluteness directly from `classic::settings::user_settings_validation_metadata()` and `user_settings_is_absolute_path()` at parse and `--help` time. Native CLI scan commands launch through Crash Log Scan Launch (`classic::scanner`), which opens User Settings read-only in Rust and selects configured FormID rows with `formid_databases_for_game`. The destination-setting CLI flag writes through `user_settings_commit_current`. Native CLI YAML Data and app-update checks open `user_settings_open_update_preferences` and honor its safety-adjusted policy; disabled/degraded reads preserve their established exit behavior while diagnostics remain actionable.

`classic-gui` owns a single Qt adapter (`GuiUserSettings`; `GameSetupUserSettings` was collapsed into it under ADR-0016). `MainWindow::loadInitialSettings()` calls `GuiUserSettings::prepareInteractiveStartup(...)` once at launch without a first-run creation modal, logs `level == "warning"` entries from `log_entries` silently via `qWarning()`, applies the returned cohesive `GuiUserSettingsSnapshot` through `applyLoadedSettings()`, warns if degraded, and restores initial tab geometry. Post-startup reloads triggered by `SignalHub::settingsChanged` (emitted once by `MainWindow::onShowSettings()` upon dialog acceptance) and accepted first-run Game Setup Intake commits (`MainWindow::checkFirstRunPaths()`) route through strictly read-only `MainWindow::reloadSettings()`, which calls `GuiUserSettings::open(...)` without re-running Silent Startup Migration / Silent Startup Bootstrap or resetting active window geometry, refreshes downstream widgets, Autoscan Report Catalog directories, and Papyrus Monitor via `applyLoadedSettings()`, and warns once if the reloaded document is degraded. `MainWindow::saveRememberedPath()` retains its targeted post-commit `GuiUserSettings::open(...)` snapshot refresh without disturbing text-field focus, and `MainWindow::onTogglePapyrusMonitor()` retains its fresh read-only `GuiUserSettings::open(...)` lookup. `SettingsDialog` populates its Game Version and Update Source combo boxes and `QSpinBox` concurrency upper bound from `GuiUserSettings::validationMetadata()` (removing the dead `"AE"` read alias) and validates Unsolved Logs Destination via `GuiUserSettings::isAbsoluteUserPath(...)`. First-run Game Setup Intake calls `classic::scangame::plan_first_run_game_setup_intake(...)` directly from `MainWindow::checkFirstRunPaths()` to drive its unified `GameSetupIntakeDialog`; settings-dialog saves, detected/manual Game Setup path saves, and remembered staging/custom-scan path saves all go through `GuiUserSettings::commit(...)` (`user_settings_commit_update`), while tab Frontend State Transitions go through `GuiUserSettings::commitFrontendTransition(...)` (`user_settings_commit_frontend_geometry_transition`).

`classic-tui` and `classic-iced` open that same revision-cohesive store directly in Rust. Both call `prepare_interactive_startup` once at launch (ADR-0016) and log every entry from `startup_log_entries()` via `tracing` (`StartupLogLevel::Info` at `info!`, `StartupLogLevel::Warning` at `warn!`) without blocking startup; `classic-iced` also consumes exported bounds constants, `Vocabulary` options, and `is_absolute_user_path` directly without local duplicates. Explicit post-consent saves call `UserSettings::commit_update` (retaining defensive `Revision::Missing` bootstrap-with-update when an Installation Root could not be written at startup), and remembered presentation-state saves (`UI.tui` and `UI.iced`) call `UserSettings::commit_frontend_state_transition` with bounded single-retry conflict handling and no auto-bootstrap of a missing document. `state.json` is never a runtime store after the cutover and is read only by the explicit verified `import_legacy_tui_state` action. No maintained frontend constructs or persists first-party User Settings through generic YAML operations.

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
