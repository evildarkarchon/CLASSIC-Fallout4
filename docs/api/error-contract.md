# Error Contract Conventions

Documents the C++ bridge error shape conventions for Rust error types as they cross the FFI boundary. These conventions are intentional design choices, not inconsistencies to fix.

Reference: [`AGENTS.md`](../../AGENTS.md).

Need an old-to-new path translation first? Use the shared [`workspace migration matrix`](../workspace-migration-matrix.md).

---

## Scope

The CXX bridge adapts Rust `Result<T, E>` errors into the idiom expected by `classic-cli` and `classic-gui`: `rust::Error` exceptions, typed result/error envelopes, and empty-string sentinels. The former Python and Node surfaces retired ([ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)).

### Shared focused-analyzer errors

All focused analyzers originate one Rust `AnalyzerError` shape with three
fields: stable `AnalyzerKind`, stable `AnalyzerErrorCode`, and a human-readable
message. `AnalyzerKind::as_str()` and `AnalyzerErrorCode::as_str()` are the only
machine-token source of truth. Crashgen Settings Analysis exposes
`crashgen_settings` with `invalid_configuration` or
`unsupported_configuration_version`; Crash Suspect Analysis exposes
`crash_suspect` with `invalid_configuration` for invalid rule or matcher state;
Mod Guidance Analysis exposes `mod_guidance` with `invalid_configuration` for
  invalid conflict, solution, important-mod, or matcher state; Plugin Evidence
  Analysis exposes `plugin_evidence` with `invalid_configuration` for invalid
  ignore configuration or matcher state; Named Record Finding Analysis exposes
  `named_record_finding` with `invalid_configuration` for invalid target/ignore
  configuration, matcher construction, or checked-count analysis failures;
  FormID Finding Analysis exposes `formid_finding` with
  `invalid_configuration` for invalid plugin/prefix facts, `malformed_result` for an
  invalid strict-lookup reply, or `operational_failure` for lookup execution.
  A lookup miss is successful result data and never an analyzer error.

- These six focused analyzers are Rust-only (`classic-scanlog-core`); no CXX bridge entry point exposes them ([`cxx-bridge-policy.md`](cxx-bridge-policy.md)).

An explicit empty semantic result is a successful focused analysis, not error
recovery. Direct focused calls return the typed `AnalyzerError`.
Within `scan_run::contract::execute`, failure to construct the reusable analyzer
set becomes the run-wide `Initialization` infrastructure stage before logs are
scheduled. FormID Value Lookup is the sole collection exception: malformed or
operational lookup failure is retried with lookup disabled so the report keeps
its FormID/plugin suspects without optional descriptions. Every other failure
while collecting one log becomes that log's `Analysis` failure, persists no
partial Autoscan Report, and does not stop other admitted logs from reaching
their own terminal outcomes. See
[ADR-0005](../adr/0005-semantic-autoscan-report-contributions.md).

### Strict FormID Value Lookup errors

`classic-database-core::FormIdValueLookupError` keeps a successful miss out of the error channel. Successful lookup data is `disabled`, `missing`, or `found`; failures use stable code `malformed_result` for blank backend values and `operational_failure` for initialization, absence of the active game table across all initialized databases, SQL execution, or row-decoding problems. Optional FormID/plugin context is absent for failures that occur before a lookup key is available.

- `FormIdValueLookup` is Rust-only (`classic-database-core`); the CXX bridge has no database module ([`cxx-bridge-policy.md`](cxx-bridge-policy.md)).

`FormIdValueLookup` is the sole public API of `classic-database-core` ([ADR-0015](../adr/0015-formid-value-lookup-owns-database-pool.md)); the underlying SQLite pool and legacy fail-soft query methods are private or retired.

---

## C++ (CXX Bridge)

The complete Crash Log Scan Run entry is intentionally more strongly typed
than the general bridge convention. `scan_run_contract_execute(...)` returns a
Rust-owned execution operation; callers move out its
`ScanRunContractExecutionResult`. Initial execution sets exactly one of
`has_result` and `has_error`. Settling a pending recovery may instead set
`has_resume_error` to consumed-continuation, reset-conflict, reset-backup, or
reset-replacement variants with stable codes and applicable identity/path/stage
metadata. Its `ScanRunContractInfrastructureError` preserves the
stable stage (`RequestValidation`, `Discovery`, `Intake`,
`FormIdDatabaseAccess`, `Initialization`, or `InternalInvariant`), message, and
optional relevant path. Expected lifecycle states and per-log failures stay in
the terminal result and do not throw. This envelope is required because a CXX
`Result<T>` would flatten the typed core infrastructure error into
`rust::Error` text and discard stage/path data.

`scan_run_pending_recovery_settle(...)` (ADR-0009) returns that same envelope
directly rather than an execution operation, and so cannot hand back a second
continuation or pending recovery. A replay, with or without a decision, sets
`has_resume_error` with code `scan_run_continuation_consumed`. Settling with no
decision narrows it to that one case: cancellation short-circuits ahead of every
stage that produces a reset or infrastructure failure. It is the only recovery
entry point; the separate `scan_run_continuation_resume(...)` /
`scan_run_continuation_abandon(...)` were removed (#282).

It is declared `Result<_>` only because it must reject an out-of-range
`ScanRunLocalIgnoreRecoveryDecision` (when `has_decision` is true) or
`ScanRunObserverFailurePolicy` before anything is claimed. On this bridge a CXX
`Result` means "an argument may be unrepresentable", not "the operation may
fail" — operational failure always travels in the typed envelope.
`scan_run_contract_execution_take_pending_recovery(...)` throws when the run did
not pause or the pending recovery was already taken.

**Pattern:** `rust::Error` exceptions for hard failures, empty-string sentinels for fail-soft returns.

**Example 1 -- empty-string sentinel:** `locate_installation_root()` in [`cpp-bindings/classic-cpp-bridge/src/config.rs`](../../cpp-bindings/classic-cpp-bridge/src/config.rs) returns `""` when no candidate holds `CLASSIC Data`, and `resolve_xse_log_for_scan()` in [`cpp-bindings/classic-cpp-bridge/src/xse.rs`](../../cpp-bindings/classic-cpp-bridge/src/xse.rs) returns `""` when no XSE log exists, because Qt callers check `.isEmpty()` rather than catching exceptions.

**Example 2 -- launch-input `rust::Error`:** `scan_run_launch_standard(...)` and `scan_run_launch_targeted(...)` in [`cpp-bindings/classic-cpp-bridge/src/scanner.rs`](../../cpp-bindings/classic-cpp-bridge/src/scanner.rs) return CXX `Result` errors when caller inputs cannot be represented (for example, blank paths or an out-of-range game discriminant). Once construction succeeds, launch refusals use `ScanRunLaunchErrorDto` and complete-run infrastructure failures use the typed execution envelope above.

---

## Explicit YAML Data load errors (`typed-mutation-free-explicit-yaml-data`)

`classic_config_core::load_explicit_yaml_data` keeps unsupported games and every file role attributable without message parsing. Its stable core variants are `UnsupportedGame`, `Read`, `InvalidUtf8`, `Parse`, and `InvalidRoleData`.

| Surface | Failure shape |
| --- | --- |
| C++ (CXX) | Not exposed since the consumer-driven bridge trim (#308): no frontend called the explicit loader. |

The Rust core owns role selection, validation, and error classification. Callers must not respond to an explicit-file failure by silently selecting installed, cached, bundled, or generated data.

---

## Installed YAML Data inspection errors (`unified-installed-yaml-data-inspection`)

`classic_config_core::inspect_installed_yaml_data` returns `UnsupportedGame` before filesystem inspection or `NoUsableSource { role, diagnostics }` after exhausting the allowed candidates for a required role. Non-terminal candidate failures remain structured diagnostics with optional role, provenance, and path plus a typed stable kind. Rust uses enum variants such as `InvalidRoleData`; the stable snake-case token is `invalid_role_data`.

| Surface | Failure shape |
| --- | --- |
| C++ (CXX) | Not exposed since the consumer-driven bridge trim (#308): no frontend called the inspection flow. |

Rejected candidates are diagnostic evidence only: frontends do not promote, repair, rewrite, or remove them.

### Installed YAML Data loading outcomes and errors

`classic_config_core::load_installed_yaml_data` returns `InstalledYamlDataLoadOutcome::Ready` for a valid installation with existing Local Ignore YAML Data or after atomic generation from strictly validated selected-Main defaults. Existing Local Ignore bytes that are invalid UTF-8, malformed YAML, or invalid for the selected role return `InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired`; this is expected result data, not an error. The retained plan's `proceed_without_ignore()` path returns an operation-scoped empty ignore list without filesystem mutation. Its consuming `reset_to_default()` path returns `LocalIgnoreResetOutcome::Reset` after verified backup and atomic replacement, or typed `Conflict` when current bytes no longer match the plan.

Fatal Rust errors preserve `UnsupportedGame` and `NoUsableSource { role, diagnostics }` as direct typed variants rather than wrapping inspection errors. `LocalIgnoreRead` identifies unrecoverable filesystem access, `LocalIgnoreDefaultInvalid` fails before generation when a missing Local Ignore has unusable selected-Main defaults, `LocalIgnoreCreate` covers staging/sync/no-clobber publication, and `InvalidSelectedData` covers failure to build the final parsed view. Invalid defaults never turn an existing malformed Local Ignore into a fatal result because Proceed Without Ignore does not use them.

| Surface | Failure shape |
| --- | --- |
| C++ (CXX) | Not exposed directly since the consumer-driven bridge trim (#308). Native frontends observe Installed YAML Data loading only through the Crash Log Scan Run envelope (`classic::scanner`). |

Reset operational errors are separate from fatal loading errors. Rust `LocalIgnoreResetError` distinguishes unavailable retained defaults, lock/read/backup-directory failures, backup verification, and backup or replacement publication. Publication variants carry `LocalIgnoreResetPublicationStage::{Create, Write, Flush, Sync, Publish}` and occur before canonical replacement, so the malformed original remains authoritative; replacement failures may leave the already verified backup in place. CXX carries the reset outcome and its stable metadata on the scan-run envelope (`has_local_ignore_reset` and the reset failure stage). Conflict is expected outcome data, not an exception. A post-rename Unix directory-sync failure instead becomes `ReplacementDurabilityUnknown` / `replacement_durability_unknown`: defaults are visible, durability is unconfirmed, and callers receive canonical and verified-backup paths plus malformed, backup, and replacement identities.

---

## Installed Main help-text errors (`load_installed_help_popup_main`)

`classic_config_core::load_installed_help_popup_main` loads `CLASSIC_Interface.help_popup_main` through the single **Installation Root** selector ([ADR-0017](../adr/0017-single-installed-yaml-data-selector.md)). When no allowed candidate supplies usable help prose (or `installation_root` is empty), it returns `InstalledHelpPopupMainError::NoUsableSource { diagnostics }`, carrying the accumulated `InstalledYamlDataDiagnostic` entries (including `InstalledYamlDataDiagnosticKind::InvalidRoleData` when a candidate is missing or has a blank/non-string `help_popup_main`). The former `shippable` readers (`load_main_yaml_version*` / `MainYamlVersionError` and `load_help_popup_main*` / `MainYamlHelpError`) were retired outright under ADR-0017.

| Surface | Failure shape |
| --- | --- |
| C++ (CXX) | `classic::config::load_help_popup_main(installation_root)` returns trimmed help prose or throws `rust::Error` formatted from `InstalledHelpPopupMainError`. |

Callers MUST NOT fall back to a raw YAML read on failure — that bypasses cache precedence, schema gating, and semantic validation. Cross-crate background: [`classic-config-core.md`](classic-config-core.md#installed-help-popup-text).

---

## User Settings commit errors (`conflict-safe-user-settings-commit`)

A stale content revision and a validation rejection are normal commit outcomes rather than operational errors. Operational lock, reopen, parse, serialization, flush, replacement, or cleanup failures retain the stable `classic_user_settings_core::UserSettingsCommitError::code()` token while adapting to C++'s hard-error convention.

| Surface | Expected outcome and operational error shape |
| --- | --- |
| C++ (CXX) | `user_settings_commit_update(...)`, `user_settings_commit_current(...)`, and `user_settings_commit_frontend_geometry_transition(...)` return `Result<UserSettingsCommitResultDto>` with `committed`, `conflict`, or `rejected`; operational failures throw `rust::Error` whose message begins with the stable core code. |

The CXX request shims parse the supplied revision token (when applicable) and delegate directly to `classic-user-settings-core`'s revision-checked commit seams (`UserSettings::commit_update`, `UserSettings::commit_current_update`, and `UserSettings::commit_frontend_state_transition`), keeping all revision comparison, validation, and locked publication in Rust (ADR-0016).

---

## User Settings migration persistence errors (`apply-and-restore-user-settings-migration`)

Stale apply and restore revisions are normal conflict outcomes, not operational errors. Backup creation/reread verification, atomic publication, reopen verification, rollback, receipt-root mismatch, and restore failures retain the stable `classic_user_settings_core::UserSettingsMigrationError::code()` token.

| Surface | Expected outcome and operational error shape |
| --- | --- |
| C++ (CXX) | `user_settings_migrate_if_required(...)` and `user_settings_prepare_interactive_startup(...)` never throw: they report `not_required`, `applied`, `unavailable`, `conflict`, or `failed` for migration (and `not_required`, `bootstrapped`, `conflict`, or `failed` for startup bootstrap), carrying the stable core error `code()` as the diagnostic code on `failed`. Restore has no CXX entry point. |

The CXX bridge plans and applies entirely inside Rust, so no caller-owned DTO bytes are ever published. A reversed in-memory plan is review data and cannot substitute for the verified receipt required by restore.

---

## Timing sample errors

`classic_shared_core::performance_core::TimingError` rejects a timing or byte record before any metric changes: no operation entry is created and no existing counter moves. Its stable `code()` tokens are `timing_sample_not_finite` (NaN or ±infinity), `timing_sample_negative` (below zero; `-0.0` is accepted as zero), `timing_sample_out_of_range` (above `u64::MAX` nanoseconds), and `timing_counter_overflow` (the operation's sample count, accumulated duration, or byte total would wrap).

The CXX bridge does not project these errors today: the `classic::perf` module had no CLI or GUI production caller and was removed (#307). A projection added later must surface `TimingError::coded_message()`, so the text before the first `": "` is always the token.

A dropped timer cannot raise; an overflowing drop record is logged and skipped rather than wrapped. Branch on the token, not on the rest of the message.

---

## First-party update channel outcomes and errors (ADR-0018)

Both **App Update Notification** and the **YAML Data Update Channel** return total outcome values from `classic-update-core` (`AppUpdateCheck`, `YamlDataCheck`, `YamlDataApply`, `YamlDataRollback`) backed by `UpdateError` (inspectable in Rust via `.error()` / `.errors()`). Operational failures (`NotificationFetchFailed`, `NotificationDecode`, `NotificationInstalledVersionParse`, `NotificationCacheIo`, `ManifestInvalid`, `ManifestUnsupportedVersion`, `ChecksumMismatch`, `UpdateCheckDisabled`, `DecisionStale`, `DecisionDigestStale`, HTTP/timeout errors) are projected onto frozen snake_case **Vocabulary Tokens** alongside Rust-owned **Display Content** rather than thrown as `rust::Error` exceptions or encoded as string-prefix conventions.

Absence on **App Update Notification** (Pages `404 Not Found` plus no matching `app-notification-v*` release) is a benign success (`AppUpdateOutcome::NotPublished` / `"not_published"`), never `"failed"`.

| CXX export (`classic::update`) | Shape on operational failure / refusal |
| --- | --- |
| `check_app_updates(installed_version)` | `AppUpdateCheckDto { outcome: "failed", severity: "failure", label, headline, detail_lines, cta_url: "", is_actionable: false }` (benign absence uses `outcome: "not_published"`, `severity: "info"`, `is_actionable: false`) |
| `check_yaml_data_updates(installation_root, enabled)` | `YamlDataCheckDto { outcome: "failed" \| "disabled", severity, headline, detail_lines, can_apply: false, ... }` |
| `apply_yaml_data_updates(installation_root, enabled, approval)` | `YamlDataApplyDto { outcome: "failed" \| "partial_failure" \| "disabled" \| "stale_approval", severity, headline, detail_lines, installed_lines, failed_lines, requires_recheck }` (malformed `approval` reconstituted via `YamlDataUpdateApproval::try_from_parts` projects `outcome: "failed"` without throwing) |
| `rollback_yaml_data_updates()` | `YamlDataRollbackDto { outcome: "failed" \| "partial_failure" \| "no_previous_version", severity, headline, detail_lines }` |

C++ frontends branch solely on the frozen `outcome` / `severity` **Vocabulary Tokens** and boolean flags (`is_actionable`, `can_apply`, `requires_recheck`), never on rendered text or legacy error-string prefixes. See [`cpp-bindings/classic-cpp-bridge/src/update.rs`](../../cpp-bindings/classic-cpp-bridge/src/update.rs), [`app-update-notification-delivery.md`](app-update-notification-delivery.md), and [`yaml-update-delivery.md`](yaml-update-delivery.md).

---

## Papyrus Monitor poll errors (ADR-0022)

`classic_scanlog_core::PapyrusMonitor::poll_once()` returns `Option<PapyrusPollEvent>`. Missing-file transitions (`ErrorKind::NotFound`) emit `PapyrusPollEvent::Waiting` rather than an error, while any other open, metadata, directory-target, seek, or read I/O failure is treated as non-fatal and emitted as `Some(PapyrusPollEvent::ReadError(String))` without destroying valid attached state so subsequent polls recover automatically once the file is readable.

| Surface | Failure shape |
| --- | --- |
| C++ (CXX, `classic::scanner`) | `papyrus_monitor_new(log_path)` and `papyrus_monitor_poll(monitor)` never throw for poll I/O failures. `papyrus_monitor_poll` returns the non-throwing typed poll-error DTO envelope `PapyrusPollStepDto { kind: PapyrusPollEventKind::ReadError, error_message, stats }`, carrying the non-empty `error_message` alongside the monitor's current last-known `stats` (`PapyrusStatsDto`) rather than throwing `rust::Error` or swallowing read failures. |

C++ frontends branch on `kind` (`PapyrusPollEventKind`), display `error_message` on `ReadError`, and keep their polling timer active so monitoring recovers automatically. See [`classic-cpp-bridge-data-entrypoints.md`](classic-cpp-bridge-data-entrypoints.md#papyrus-monitor), [`classic-scanlog-core.md`](classic-scanlog-core.md), and [ADR-0022](../adr/0022-deepen-papyrus-monitor-lifecycle-and-path-resolution.md).

---

## Why The Bridge Uses Sentinels

**C++ uses empty-string sentinels** because Qt callers (`classic-gui/`) are written to check `.isEmpty()` and display "not found" UI. Changing to exceptions would break existing call sites and require rewriting the GUI error handling flow.

The project's Out of Scope section explicitly excluded standardizing these shapes: "Intentional design -- Qt fail-soft callers depend on empty-string sentinel return."

---

## Conversion Helper Reference

### C++

No dedicated error-conversion helper functions. Each bridge function uses `block_on()` with an inline `match` on `Result`. Errors either propagate as `rust::Error` exceptions or return sentinel values.
