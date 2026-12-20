# `classic-scanlog-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-scanlog-core/`](../../business-logic/classic-scanlog-core).

`classic-scanlog-core` owns two distinct kinds of behavior:

- independently useful Crash Log discovery, custom-scan policy, report discovery, Simplified Logs, Papyrus Monitor, and Focused Semantic Analyzer utilities
- the single complete Crash Log Scan Run use-case boundary in `scan_run::contract`

A new run always enters through `scan_run::contract::execute`. A run paused for
Local Ignore recovery is answered only by settling its `PendingRecovery`
(`RunResult::take_pending_recovery`, then `PendingRecovery::settle`). Discovery,
setup, intake, scheduling, analysis, Autoscan Report persistence, failed-log
accounting, and Standard-run Unsolved Logs finalization are internal parts of
that operation. They are not public lifecycle building blocks.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Complete Crash Log Scan Runs

The public use-case seam is:

```rust
scan_run::contract::execute(request, cancellation, observer, observer_failure_policy).await
```

It accepts one tagged request, a separate monotonic cancellation control, an
optional observer, and the [observer failure
policy](#observer-delivery-failure-policy). It returns either a meaningful
terminal `RunResult` or a typed run-wide `InfrastructureError`.

Malformed Local Ignore is a meaningful `LocalIgnoreRecoveryRequired` result.
That result privately retains a single-use continuation; callers reach it only
as a pending recovery and explicitly choose
`LocalIgnoreRecoveryDecision::ProceedWithoutIgnore` or
`LocalIgnoreRecoveryDecision::ResetToDefault`, or settle with no decision to
back out.

#### Pending and settled recovery (ADR-0009)

Settling a pending recovery is the only way to answer a paused run. The
separate `resume` and `abandon` entry points, the public
`CrashLogScanRunContinuation` type, the `RunResult::continuation` field, and
`PendingRecovery::continuation()` were removed (#282) with no deprecated
aliases; the Scan Run contract manifest's `forbiddenExports` asserts
their absence on every surface. `RunResult` has no
public continuation field (a compile-fail doctest pins it), so code outside this
crate builds a `RunResult` with `RunResult::from(SettledRunResult { .. })`.

- `RunResult::take_pending_recovery(&mut self) -> Option<PendingRecovery>` takes
  the continuation out of a paused result and returns `Some` exactly when the run
  paused. The rest of the result stays readable for rendering the pause.
- `PendingRecovery` bundles the single-use continuation, the paused run's own
  `Cancellation` (the control the caller passed to `execute`), the typed
  recovery facts (`installed_yaml_data()`, whose `local_ignore_reset_available`
  decides whether Reset To Default can be offered), and the retained discovered
  Crash Log count (`retained_log_count(&self) -> usize`, captured from
  `discovery.accepted_logs.len()` with fallback to `total` so presentation
  renders the exact retained-discovery count in the recovery prompt and resuming
  line). A recovery status with no continuation cannot be represented.
- `cancellation_requested()` reads that control live. When it is `true`, a
  frontend does not prompt: it settles with no decision.
- `settle(decision: Option<LocalIgnoreRecoveryDecision>, observer,
  observer_failure_policy).await` returns `Result<SettledRunResult, ResumeError>`. `Some(decision)` resumes the
  same discovered Crash Logs without rediscovery; Reset To Default is still the
  non-interruptible transaction. `None` is abandonment: it cancels the run's
  control, then claims the continuation with a decision the run never acts on,
  so no recovery is applied, nothing on disk is touched, and the caller receives
  the ordinary post-discovery `Cancelled` result described under
  [Cancellation contract](#cancellation-contract). `LocalIgnoreRecoveryDecision`
  deliberately has no abandonment variant — abandonment is the absence of a
  decision, not a third decision. `settle`
  borrows, so a sequential or concurrent replay, with or without a decision, is
  the typed `ResumeError::ContinuationConsumed`.
- `SettledRunResult` has `RunResult`'s fields minus the continuation, so a
  settled run cannot ask for a second recovery. Compile-fail doctests pin that.
  `From<SettledRunResult> for RunResult` lets the CXX bridge reuse one projection.

The recovery prompt is Display Content and is not part of `PendingRecovery`:
`classic-scan-presentation` bundles it as `PendingRecoveryWithPrompt` (see
[classic-scan-presentation.md](classic-scan-presentation.md)), keeping this
crate free of any dependency on the presentation crate.

There is no public prepared-run, orchestration, batch-lifecycle, direct
Autoscan Report writer, concurrency-policy helper, or process-global FCX
control. Callers that need a complete scan must not assemble those stages
themselves.

Internally, `scan_run` is organized as a strictly acyclic five-submodule DAG
(`types` + `intake` -> `executor` -> `engine` -> `contract`):
`scan_run/types.rs` (public data types, vocabulary enums, cancellation,
observer, and aliased upstream re-exports) and `scan_run/intake.rs`
(snapshot-only intake, `AnalysisConfig` building carrying the snapshot's
`Arc<VersionRegistry>`, FormID database path
resolution, and `Unsolved Logs Destination` validation) are private leaf
modules; `scan_run/executor.rs` depends one-way on `types` and `intake` and
defines one immutable per-run `ScanRunExecutor` owning Focused Semantic
Analyzer construction, per-log parsing via the crate-private
`crash_log_document` module (including Simplify Logs reformatting, Unsolved
Logs stack-trace detection, normalized 3-/4-part header game-version facts,
game-aware `[FF]` plugin-limit classification and Crashgen floor/exception
evaluation through the snapshot-owned `VersionRegistry`, and ASCII
case-insensitive GPU vendor extraction; see
[ADR-0021](../adr/0021-consolidate-crash-log-document-parsing.md) and
[ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md)), private
Autoscan Report Contribution collection, Autoscan Report Assembly and
persistence, Simplify Logs copy writing, and Standard-run Unsolved Logs
relocation directly into terminal `LogResult` values; `scan_run/engine.rs`
depends one-way on `types`, `intake`, and `executor` (coordinating discovery,
FCX setup anchored to the Installation Root's Installed Version Registry with
fail-soft embedded fallback, FormID lookup open/close lifecycle, scheduling,
and Local Ignore recovery continuation); and `scan_run/contract.rs` (`pub mod contract`)
re-exports `types` and exposes `PendingRecovery`, `RunResult`,
`SettledRunResult`, and the `execute*` entry points by delegating one-way to
`engine`. Crashgen version parsing and floor/exception evaluation live in
`classic-version-registry-core` (never re-exported from `classic-scanlog-core`),
and internal scan-run errors (`error::ScanLogError`) remain crate-private
implementation details.

### Request contract

`contract::Request` has exactly two intents:

- `Standard` discovers supported Crash Logs from configured sources and carries
  one Standard-only `UnsolvedLogsIntent`.
- `Targeted` resolves explicit candidate paths and reports accepted and rejected
  inputs in deterministic order. It has no Unsolved Logs movement capability.
  An input inside the installation's `Simplified Logs` folder is rejected, and
  a directory input's recursive search skips that folder's copies (see
  [Simplified Logs](#simplified-logs)).

Use the invariant-preserving factories:

- `Request::standard(configuration, source, unsolved_logs)`
- `Request::standard_with_fcx(configuration, source, unsolved_logs, setup_context)`
- `Request::targeted(configuration, source)`
- `Request::targeted_with_fcx(configuration, source, setup_context)`

The tagged representation makes Targeted movement unrepresentable. The FCX
factories require `CrashLogScanSetupContext`, so FCX cannot be enabled without
run-scoped setup facts.

`Configuration` contains the projected, already-accepted facts needed by Rust:
one CLASSIC installation root, a typed `GameId`, the selected game-version
mode, analysis options, FormID database paths, an optional configured Unsolved
Logs destination, and optional explicit concurrency. The scan module derives
installed YAML Data locations from the root; callers do not pass separate YAML
directories or parse a game string. The scan module does not open or persist
frontend User Settings. Crash Log Scan Launch (`classic-scan-launch`) projects
one accepted settings snapshot into this configuration.

Omitting concurrency selects Rust's adaptive value. A present zero is invalid
and returns `InfrastructureErrorStage::RequestValidation`. The selected value
is emitted once through `Event::EffectiveConcurrencySelected` and retained in
the terminal result.

### Cancellation contract

`contract::Cancellation` is separate from the request and is monotonic: it can
be requested and inspected, but not reset.

Cancellation is cooperative at Rust-owned safe seams:

- cancellation before discovery completes returns `CancelledBeforeDiscovery`
  and no discovery result
- once discovery completes, the complete discovery result is retained
- cancellation already requested before settling consumes the continuation and
  returns the normal post-discovery `Cancelled` result whatever the decision;
  `PendingRecovery::settle(None, ..)` is that behaviour named, requesting
  cancellation itself and leaving the control cancelled afterwards
- a pending recovery reports cancellation already requested on the run's own
  control, so a frontend can skip the prompt
- queued logs do not start after cancellation is observed
- an admitted log finishes analysis, report persistence, and applicable
  Unsolved Logs finalization before its terminal outcome is published

Terminal results distinguish completed work from
`LogDisposition::CancelledBeforeStart`; callers do not infer cancellation from
missing events or free-form text.

### Unsolved Crash Logs

A Crash Log is Unsolved when it has no stack trace of any form: both its
`PROBABLE CALL STACK:` frames and its raw `STACK:` dump are absent or blank.
A missing plugin list alone does not make a log Unsolved. The check runs right
after the log is read and parsed, before any analyzer, so an Unsolved log gets
no Autoscan Report. Its `LogResult` has `LogDisposition::Unsolved`, no
structured failures, and a `message` saying why. It is not a failure and is
counted in `RunResult::unsolved`, not `failed`.

A Standard run that moves Unsolved Logs moves Unsolved logs as it moves failed
ones, so later runs do not scan them again. If that move fails, the log becomes
`Failed` with an `UnsolvedLogsFinalization` failure. Targeted runs report the
disposition and leave the log in place.

### Observer and event contract

Observation is optional and non-controlling. `contract::Observer` receives
serialized calls in execution order for:

- `DiscoveryCompleted`
- `EffectiveConcurrencySelected`
- `LogQueued`
- `LogStarted`
- `LogPhase` with `Setup`, `Parse`, `Analyze`, or `Finalize`
- `LogFinished` with `Succeeded`, `Failed`, or `CancelledBeforeStart`

Log-scoped events carry a discovery index and path. Event order describes live
execution and may interleave across logs; it is not terminal result order.

### Observer delivery failure policy

Event delivery can fail. `Observer::on_event` returns
`Result<(), ObserverDeliveryFailure>`; a closure returning `()` is an observer
that always delivers, and a closure returning that `Result` can fail. The
caller chooses an `ObserverFailurePolicy` at execution and settling time —
`execute(request, &cancellation, observer, policy)` (and the scoped variants)
and `PendingRecovery::settle(decision, observer, policy)`:

- `ContinueRun` lets the run finish normally
- `CancelRun` requests cancellation on the run's own control at the first
  failed delivery, at the same safe seams as any other cancellation

Under either policy Rust delivers no further events to an observer once one
delivery failed, and reports the first failure as
`observer_delivery_failure: Option<ObserverDeliveryFailure>` on `RunResult`,
`SettledRunResult`, and `InfrastructureError` (a failure that preceded a
run-wide error is not lost). Frontends read "delivery failed" there instead of
tracking it in their observers.

A delivery failure **before** the run pauses for Local Ignore recovery makes
Rust abandon that recovery, under either policy: the frontend that would answer
the prompt has lost its view of the run. The run finishes cancelled after
discovery, `take_pending_recovery()` returns `None`, the run's own control is
left cancelled, and nothing on disk is touched — the continuation is never
dropped un-abandoned. With `CancelRun` the cancellation usually lands before
intake, so the run never pauses in the first place.

`settle(None, ..)` accepts the policy for symmetry, but it is moot there:
cancellation short-circuits abandonment ahead of every event.

### Terminal result and ordering

`RunResult` retains:

- `Completed`, `NoCrashLogsFound`, `SetupFailed`,
  `LocalIgnoreRecoveryRequired`,
  `CancelledBeforeDiscovery`, or `Cancelled`
- the complete discovery result when discovery finished
- the run-scoped FCX setup result (`CrashLogScanSetupResult`) when applicable, whose `status: GameSetupIntakeStatus`, `checks[i].kind: GameSetupCheckKind`, `checks[i].state: GameSetupCheckState`, `path_updates[i].kind: GameSetupPathUpdateKind`, `configuration_issues: Vec<ConfigIssue>` (directly carrying the unified `classic_scangame_core::ConfigIssue` with `file_path: PathBuf`, `section: String`, and `severity: IssueSeverity` rather than a duplicated scanlog-local struct), and `actions: Vec<GameSetupRequiredAction>` directly carry the typed [`classic-scangame-core`](classic-scangame-core.md#vocabulary-tokens-and-display-labels) types and Vocabulary enums (re-exported directly from `classic_scanlog_core` and `scan_run::contract`) rather than raw strings
- the selected Installed YAML Data metadata when intake was reached
- Rust-selected effective concurrency when selection occurred
- aggregate total, succeeded, failed, unsolved, and cancelled counts
- one `LogResult` per accepted log, always in discovery order

Each `LogResult` carries its discovery index, Crash Log path, optional Autoscan
Report path, disposition, all structured failures, movement state, timing, and
analysis counts. A failed log can retain more than one failure; do not collapse
analysis, report-write, and movement failures into one message.

`NoCrashLogsFound`, setup failure, cancellation, and per-log failures are
expected lifecycle data. They are not run-wide exceptions.

`LocalIgnoreRecoveryRequired` also retains completed discovery, setup data,
the exact selected Main/game snapshot, malformed Local Ignore identity and
diagnostics, and a private, process-local continuation offered only as a
`PendingRecovery`. The continuation is not cloneable or serializable. Its state
is atomically consumed, so sequential or concurrent replay of `settle` returns
`ResumeError::ContinuationConsumed` with stable kind
`scan_run_continuation_consumed`. A settled run never emits a second
`DiscoveryCompleted` event.

### Installed YAML Data intake

After discovery, the final operation loads Installed YAML Data once from the
configuration's installation root and typed game. Main and game candidates are
selected independently from updated, read-only previous, or bundled sources;
missing Local Ignore is generated from the exact selected Main defaults. The
ready immutable snapshot supplies both parsed analysis data and simplify-log
rules for the entire run. Scan execution never reopens selected Main, game, or
Local Ignore paths after accepting that snapshot.

`RunResult::installed_yaml_data` exposes stable run-level metadata: selected
Main/game schema, provenance and exact-byte identity, Local Ignore state and
identity, and structured fallback, validation, or generation
diagnostics. It is absent when initial execution did not reach intake. A
pre-settle cancellation also intentionally returns the ordinary
cancelled-after-discovery shape without recovery metadata, because the recovery
decision was never applied. These diagnostics are operational metadata and
never enter Autoscan Report text; equivalent accepted data therefore preserves
report bytes.

Ready runs expose `Existing` and `Generated`. A malformed file returns
`RecoveryRequired`; accepting Proceed Without Ignore resumes with
`ProceedWithoutIgnore` and an operation-scoped empty ignore list. Accepting
Reset To Default conflict-checks the retained malformed identity, verifies a
durable byte-exact backup, atomically publishes retained selected-Main defaults,
and resumes with `ResetToDefault`, reset diagnostics, and backup/replacement
metadata. The retained plan is consumed only at resume, so either decision
reuses the exact prepared intake and selected snapshot without rediscovery or
reselection. Changing Main/game files or creating a formerly missing Targeted
input while paused cannot change the resumed run.

#### Local Ignore YAML Data filtering scope

During a Crash Log Scan Run, the accepted **Local Ignore YAML Data** list
(`CLASSIC Ignore.yaml` → `YamlDataCore::ignore_list`, trimmed and
case-insensitive with empty/whitespace-only entries dropped so user formatting
cannot fail run initialization) applies to exactly two **Focused Semantic
Analyzers**:

- **Plugin Evidence** (`PluginEvidenceAnalyzer`): Local Ignore entries are
  combined with game **YAML Data**'s `Crashlog_Plugins_Exclude`, suppressing
  matching `.esm`/`.esp`/`.esl` plugins from call-stack plugin suspect results.
- **Mod Guidance** (`ModGuidanceAnalyzer::with_ignored_entries`): matching
  `.esm`/`.esp`/`.esl` plugins and `.dll` modules are excluded from conflict
  pairs, frequent-crash criteria, and solution criteria (while `exceptions`
  still inspect the full plugin list so ignoring a patch plugin does not
  re-enable already-patched guidance), and any important-mod entry whose
  `detect` token matches an ignored entry is omitted cleanly without
  misreporting an installed mod as missing or disrupting `exclude_when`
  exclusions.

The remaining four analyzers (**FormID Finding**, **Crash Suspect**, **Crashgen
Settings Analysis**, and **Named Record Finding**), load-order `plugin_count`,
`[FF]` plugin-limit classification, and **Game Setup Intake** (`classic-scangame-core`)
intentionally do not filter by **Local Ignore YAML Data**: FormIDs keep full
plugin-prefix attribution (matching `Crashlog_Plugins_Exclude`), crash
signatures and main-error DLL involvement remain visible, Crashgen settings
continue to validate against the actual loaded DLLs, and Game Setup Intake
validates installation files rather than Crash Log load orders.

`ProceedWithoutIgnore` uses an empty ignore list for the resumed run without
modifying the malformed file on disk; `ResetToDefault` refreshes the prepared
run's ignore list from the selected Main defaults before constructing the
per-run analyzers, so the reset defaults take effect immediately in the resumed
run's Autoscan Reports.

Cancellation already observed before Reset To Default begins performs no
backup, replacement, or analysis. Once the synchronous reset transaction has
begun, cancellation is not observed again until publication returns. A
successful transaction completes durably, then returns the ordinary
post-discovery `Cancelled` result without analysis when cancellation raced it. Reset
conflict, backup failure, replacement failure, and replacement durability
uncertainty are distinct typed `ResumeError` variants with stable codes and
applicable identities, paths, and publication stage metadata. Durability
uncertainty uses `local_ignore_reset_durability_unknown` and returns canonical
and verified-backup paths plus malformed, backup, and replacement identities;
it is never reported as a successful or cancelled run.

### Vocabulary Tokens and Display Labels

The Crash Log Scan Run contract exposes six Vocabulary enums in the
[Vocabulary naming contract](classic-vocabulary.md), in three groups.

**Three the run crate owns outright.** These concepts live here, so this crate
is the single definition site for both their token and their prose. There is no
counterpart anywhere else in the workspace returning the same strings.

| Enum | Vocabulary Tokens | Display Labels that are more than a respelling |
| --- | --- | --- |
| `LogDisposition` | `succeeded`, `failed`, `unsolved`, `cancelled_before_start` | — |
| `LogFailureStage` | `analysis`, `report_write`, `unsolved_logs_finalization` | `Unsolved Logs finalization` |
| `InfrastructureErrorStage` | `request_validation`, `discovery`, `intake`, `formid_database_access`, `initialization`, `internal_invariant` | `FormID database access`, `internal invariant validation` |

None of these three settles a wording conflict: the CLI, the GUI, and the TUI
already render exactly these phrases, so adopting them changes no shipped
output. The one gap they closed is the TUI's infrastructure stage, which
rendered the *token* — the frontend now renders these labels, converging on what
the other two already printed.

The right-hand column is what makes labels worth their own form. `Unsolved Logs`
and `FormID` are domain terms carrying glossary capitalization, and
`internal_invariant` names the thing rather than the failure — no mechanical
transform of a token could produce any of the three.

`InfrastructureErrorStage` also implements `Display`, which renders the
**token**, not the label. That is the form embedded in a rendered
`InfrastructureError` message and it is unchanged by this adoption.

**One scan-run-owned delegating twin.** `LocalIgnoreRunState` remains declared
by this crate because it is identity-plus-one over
`classic_config_core::LocalIgnoreYamlDataState`: `RecoveryRequired` has no
configuration counterpart, because a run can pause for a caller decision and a
stored snapshot cannot, so it supplies `recovery_required` and `recovery
required` locally while delegating every other variant (`existing`, `generated`,
`proceed_without_ignore`, `reset_to_default`) to `LocalIgnoreYamlDataState`.
Adding a variant to `LocalIgnoreYamlDataState` cannot pass silently: the
source-to-twin `match` stops compiling, and `assert_twin_vocabulary_conformance`
checks that every source variant is reachable from a twin variant.

**Two aliased upstream re-exports (plus the diagnostic struct).** Where the run
contract has an exact 1:1 identity with an upstream type, `scan_run::contract`
publishes an aliased `pub use` re-export of the authoritative upstream type
rather than defining a duplicating twin:

| Contract alias | Authoritative upstream type | Vocabulary Tokens |
| --- | --- | --- |
| `InstalledYamlDataRunDiagnosticKind` | `classic_config_core::InstalledYamlDataDiagnosticKind` | `cache_unavailable`, `missing`, `read`, `invalid_utf8`, `parse`, `invalid_schema`, `incompatible_schema`, `invalid_role_data`, `local_ignore_generated`, `local_ignore_reset` |
| `LocalIgnoreResetFailureStage` | `classic_durable_publication::PublicationStage` | `create`, `write`, `flush`, `sync`, `publish` |

`InstalledYamlDataRunDiagnostic` is likewise an aliased `pub use` of
`classic_config_core::InstalledYamlDataDiagnostic`.

Re-exporting directly carries the authoritative tokens and Display Labels in
without an intermediate translation layer: `Parse` reads as `parse failure`,
`Read` as `read failure`, `Generated` as `generated from selected Main
defaults`, and `LocalIgnoreReset` keeps the glossary capitalization in `Local
Ignore reset`. For `LocalIgnoreResetFailureStage`, aliasing `PublicationStage`
directly keeps `classic-durable-publication` as the single definition site of
the workspace's publication stage vocabulary, whose labels intentionally equal
their tokens (`create`, `write`, `flush`, `sync`, `publish`).

The C++ bridge exposes a Display Label projection only where a frontend reads
one, and today none of these six qualifies: every label reaches the frontends
inside a `Label` segment of a rendered display line. The consumer-driven bridge
trim removed five because no frontend called them, and
`scan_run_local_ignore_yaml_data_state_label` followed when the GUI dropped the
progress-row YAML Data suffix that was its last caller. (The former Node and
Python projections retired under [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md).)

Should a frontend need one again, the label crosses the CXX bridge as its own
entry point rather than being folded into a DTO string, because two of the three
frontends are C++ and a Qt view is not line-oriented — it wants the variant and
its label separately, for independently styled table columns.

Tokens are frozen and changing one is breaking; labels are presentation only and
may be reworded.

### Durable finalization

For an admitted log, Rust owns one durable unit:

1. analyze the accepted Crash Log, or find it Unsolved before any analyzer runs
2. persist its sibling `{stem}-AUTOSCAN.md` report when analysis produced one
3. when Simplify Logs is on and the log succeeded, write its
   [Simplified Logs](#simplified-logs) copy; a failed copy is logged as a
   warning and changes neither the disposition nor `failures`
4. for eligible Standard failures and Unsolved logs, finalize the configured
   Unsolved Logs move
5. emit `LogFinished`

Destination collision handling and partial filesystem failure reporting are
implemented once in Rust. Targeted requests never resolve or apply an Unsolved
Logs destination.

---

## Error Contract

`InfrastructureError` is reserved for failures that prevent a meaningful
terminal run result. It contains a stable stage, human-readable message, and an
optional relevant path.

Stable stages are:

- `RequestValidation`
- `Discovery`
- `Intake`
- `FormIdDatabaseAccess`
- `Initialization`
- `InternalInvariant`

Per-log durable failures use `LogFailureStage::{Analysis, ReportWrite,
UnsolvedLogsFinalization}` inside `RunResult`. See
[`error-contract.md`](error-contract.md) for the CXX projection.

Focused semantic analyzers use a separate shared `AnalyzerError` containing an
`AnalyzerKind`, stable `AnalyzerErrorCode`, and human-readable message. The
stable analyzer tokens are `crashgen_settings`, `crash_suspect`,
`mod_guidance`, `plugin_evidence`, `formid_finding`, and
`named_record_finding`. The first implemented codes are
`invalid_configuration`, `unsupported_configuration_version`,
`malformed_result`, and `operational_failure`.

Direct focused-analyzer callers receive this typed error unchanged through the
language-appropriate projection. During a complete run, failure to construct
the reusable analyzer set becomes a run-wide `Initialization` infrastructure
error before log scheduling. The private collector retries malformed or
operational FormID Value Lookup failures with lookup disabled because value
descriptions are optional report enrichment. Every other failure while
collecting one log becomes that log's `LogFailureStage::Analysis`, prevents a
partial Autoscan Report from being persisted, and does not convert successful
empty results into failures.

---

## Crash Log Collection And Targeted Input Resolution

The `log_collection` module is the discovery/intake area of this crate. It
moved here from `classic-file-io-core` (#254), so file I/O no longer depends on
XSE Folder resolution. A Crash Log Scan Run's Standard discovery builds a
`LogCollector` and its Targeted discovery calls into `log_collection` with
explicit cancellation; the public `LogCollector` and `resolve_targeted_inputs`
primitives stay available for direct Rust callers (the CXX bridge does not
expose them today). Calling them does not start, schedule, or finalize a run,
and never moves Unsolved Logs.

Root re-exports: `LogCollector`, `LogCollectionError`, `CRASH_LOG_PATTERN`
(`crash-*.log`), `CRASH_AUTOSCAN_PATTERN` (`crash-*-AUTOSCAN.md`),
`resolve_targeted_inputs`, `TargetedResolution`, and `RejectedInput`.
`log_collection::Result<T>` is `Result<T, LogCollectionError>` ([ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md)),
mapped into crate-internal `ScanLogError::LogCollectionError` with the same
`"File I/O error: {0}"` infrastructure-error prefix. There is no re-export from
`classic_file_io_core`; import these names from `classic_scanlog_core`.

### `LogCollector`

Construction and accessors:

- `LogCollector::new(base_folder, xse_folder, custom_folder)`
- `with_current_dir(xse_folder, custom_folder)`
- `crash_logs_dir()` (`<base>/Crash Logs`) and `pastebin_dir()` (`<base>/Crash Logs/Pastebin`)

*(The zero-caller `LogCollector::new_for_scan` constructor retired under [ADR-0023](../adr/0023-anchor-version-registry-to-installed-yaml-data.md) and is locked out in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`). Crash Log Scan Run Standard discovery derives the XSE Folder through `classic_scangame_core::resolve_xse_folder_for_scan` / `resolve_xse_folder_for_scan_with_registry` anchored to `installation_root` and passes it to `LogCollector::new`.)*

Workflow methods, all `async` and returning `Result<_, LogCollectionError>`:

- `move_from_base_folder() -> usize`
- `copy_from_xse_folder() -> usize`
- `collect_crash_logs() -> Vec<PathBuf>`
- `collect_all() -> Vec<PathBuf>`

`collect_all()` flow:

1. Ensure `Crash Logs/` and `Crash Logs/Pastebin/` exist.
2. Move `crash-*.log` and `crash-*-AUTOSCAN.md` from the base folder into `Crash Logs/`.
3. Copy `crash-*.log` from the optional XSE Folder into `Crash Logs/`.
4. Return all `crash-*.log` files found recursively under `Crash Logs/` plus the optional custom folder.

Behavior worth knowing:

- base-folder files are moved, and XSE Folder files copied, only when the destination path does not already exist; XSE originals are preserved
- the custom folder is searched with a non-recursive `crash-*.log` glob and is additive to XSE Folder import, never a replacement
- autoscan markdown is organized by `move_from_base_folder()`, but `collect_crash_logs()` returns only `.log` files and does not deduplicate across sources
- `Io(String)` carries formatted glob or directory-setup failures
- for complete Crash Log Scan Runs, crate-private cancellation-aware entry points take an explicit cancellation flag rather than task-local state and check only at safe boundaries between completed directory/file operations and enumeration entries; cancellation discards the accumulator and returns the zero/empty sentinel, which the scan-run engine distinguishes by reading the same monotonic `Cancellation` control; completed moves and copies are not rolled back

### `resolve_targeted_inputs`

`resolve_targeted_inputs(inputs: Vec<PathBuf>) -> TargetedResolution` resolves
explicit user-supplied file and directory paths for Targeted runs.

- `TargetedResolution { logs: Vec<PathBuf>, rejected: Vec<RejectedInput> }` - deduplicated accepted logs in first-seen order, plus rejected inputs
- `RejectedInput { path: PathBuf, reason: String }` - the original input and a human-readable reason; the run contract converts it into `CrashLogScanRejectedInput`

Behavior worth knowing:

- explicit regular file inputs are accepted directly regardless of file name
- directory inputs are searched recursively with `**/crash-*.log`
- paths are canonicalized for deduplication while preserving first-seen order
- non-existent paths, non-file/non-directory paths, unreadable paths, and directories without matches are rejected with specific reasons
- no directories are created and no files are moved or copied
- for complete Crash Log Scan Runs, the crate-private cancellation-aware variant takes an explicit cancellation flag, yields between recursive entries, discards partial accumulators on cancellation, and returns an empty resolution for the scan-run engine to discard
- this public function does not know the installation root, so it does not exclude `Simplified Logs`; a Crash Log Scan Run's Targeted discovery uses a crate-internal variant that excludes `Simplified Logs` and accepts the explicit cancellation control (see [Simplified Logs](#simplified-logs))

## Simplified Logs

Simplify Logs never rewrites a Crash Log. For each Crash Log a run with Simplify
Logs on analyzes successfully, the run writes the reformatted lines (`CLASSIC
Main.yaml` `exclude_log_records` matches removed, plugin load-order brackets
zero-padded) to `<installation root>/Simplified Logs/{stem}-simple{.ext}`, for
example `crash-2024-06-05-08-20-22-simple.log`. The folder is created on first
use, and a rescan of the same Crash Log replaces its copy.

The folder sits beside `Crash Logs/`, never inside it, because a copy's name
still matches `crash-*.log` and Standard discovery searches `Crash Logs/`
recursively. The run also keeps copies out of its other inputs:

- a Targeted input inside the folder is rejected with a reason naming
  `Simplified Logs`, and a Targeted directory search skips the folder's copies
- a Standard Custom Scan Folder inside the folder is skipped with a warning and
  is not listed in `searched_locations`

Empty and whitespace-only `exclude_log_records` entries are dropped when the
removal list is built (`str::contains("")` is always true, so one such entry
would remove every line).

Root re-exports, both from the `simplified_logs` module:

- `simplified_logs_directory(installation_root) -> PathBuf` - derives the
  folder path; touches no filesystem.
- `is_inside_simplified_logs(installation_root, path) -> bool` - compares
  canonical paths, so case, `..`, and junction differences do not hide the
  folder; `false` when either path does not exist. `validate_custom_scan_folder`
  calls it to reject Custom Scan Folders inside `Simplified Logs`.

## Autoscan Report Catalog And Reading

Under [ADR-0025](../adr/0025-autoscan-report-catalog-and-game-setup-report-separation.md), the
`report_discovery` module owns the session-scoped **Autoscan Report Catalog**, canonical size and
timestamp formatting, filename timestamp parsing, and encoding-aware reading via
`classic-file-io-core`.

Root re-exports: `AUTOSCAN_REPORT_SUFFIX` (`-AUTOSCAN.md`), `GAME_SETUP_REPORT_PREFIX`
(`GameFiles-`), `AutoscanReportCatalog`, `CatalogDirectories`, `CatalogEntry`,
`CatalogRefreshPlan`, `CatalogRefreshBatch`, `RefreshSummary`, `RefreshOutcome`, `RemoveOutcome`,
`SelectedReportStatus`, `ReportFilenameTimestamp`, `is_autoscan_report_filename`,
`parse_report_filename_timestamp`, `format_report_size`, `format_report_timestamp`,
`read_report_file`, and `read_report_file_sync`. Legacy `DiscoveredReport` and `discover_reports`
retired under ADR-0013 / ADR-0025 and are locked out in
`tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`).

- `is_autoscan_report_filename(filename) -> bool` — matches non-empty stems ending with
  `-AUTOSCAN.md` (ASCII case-insensitive) while explicitly excluding `GameFiles-` prefixes
  (ASCII case-insensitive) so neither new nor legacy **Game Setup Reports** enter Results.
- `parse_report_filename_timestamp(filename) -> Option<ReportFilenameTimestamp>` — parses
  calendar-validated dates and optional times with `-`, `_`, or `.` separators (`Display` renders
  `YYYY-MM-DD HH:MM:SS` or `YYYY-MM-DD`).
- `format_report_size(bytes) -> String` / `format_report_timestamp(filename_ts, modified) -> Option<String>` —
  canonical size (`B` / `{:.1} KB` / `{:.2} MB`) and timestamp (`filename timestamp` → UTC
  `modified` → `None`) formatting shared across all interactive frontends.
- `CatalogDirectories::for_installation_root(installation_root, custom_dirs)` / `from_paths(dirs)` —
  plain-path directory inputs keeping `classic-scanlog-core` free of `classic-user-settings-core`
  (ADR-0009).
- `AutoscanReportCatalog` — pure in-memory session state (zero UI-thread syscalls) with infallible
  synchronous `refresh(selected) -> RefreshSummary` for `classic-tui` and `CxxReportCatalog`, plus
  two-phase async `prepare_refresh() -> CatalogRefreshPlan` → `plan.execute() -> CatalogRefreshBatch`
  (in `tokio::task::spawn_blocking`) → `apply_refresh(batch, selected) -> RefreshOutcome` for
  `classic-iced`. Owns per-directory baseline seeding, `register_generated`, `mark_read`,
  `remove_deleted`, `watchable_directories`, whole-snapshot change detection, and selected-report
  overwrite/disappearance detection, sorting entries newest-first by `(modified, filename)`
  descending.
- `read_report_file(path).await` / `read_report_file_sync(path)` — reads report text with
  encoding detection via `classic-file-io-core` (UTF-8 including BOM, Windows-1252 fallback).

`classic-iced`, `classic-tui`, and `classic-cpp-bridge` (`CxxReportCatalog` + `read_report_file`
in `classic::files`) delegate to this module directly.

## Custom-Scan Folder Policy

The `custom_scan` module owns which folders a user may configure as the
custom-scan folder (an extra, additive Crash Log discovery root). It moved here
from `classic-path-core` (#254 follow-up); path core keeps only Game and
Documents path behavior and has no re-export. Scanlog depends on path core (path
core depends only on shared core), so the graph stays acyclic, and scanlog keeps
zero normal dependency on `classic-user-settings-core`.

Root re-exports: `CustomScanFolderError`, `validate_custom_scan_folder`,
`is_restricted_path`, `validate_custom_scan_path`, and
`validate_settings_paths`.

- `validate_custom_scan_folder(installation_root, path) -> Result<(), CustomScanFolderError>` —
  canonical frontend input and Settings-save boundary validator returning a typed
  `CustomScanFolderError` variant (`NotAbsolute`, `NotFound`, `NotADirectory`,
  `InsideCrashLogs`, `InsideSimplifiedLogs`, `RestrictedPath`). Compares canonical paths for
  `Crash Logs` and `Simplified Logs` containment so forward/back slashes, casing, `..`, and
  Windows junctions cannot bypass the guard. Launch-time ADR-0009 semantics in
  `classic-scan-launch` and `classic-cli` remain unchanged.
- `is_restricted_path(path) -> bool` - heuristic, case-insensitive substring
  checks against `windows`, `program files`, `program files (x86)`,
  `programdata`, `system32`, `syswow64`, and `appdata`; roots and very shallow
  paths (`parent().is_none()` or component count `<= 2`) are also restricted.
  It is string matching, not a canonicalized allow/deny policy.
- `validate_custom_scan_path(path)` - returns `classic_path_core::ValidationResult<()>`:
  `ValidationError::PathError(..)` when the path is missing or not a directory, otherwise
  `ValidationError::RestrictedPath(path)` (`Path is restricted for custom scans: <path>`)
  when `is_restricted_path` rejects it.
- `validate_settings_paths(game_path, docs_path, custom_scan_path, game_exe)` -
  the combined setup check: path core's
  `validate_game_and_documents_paths(game_path, docs_path, game_exe)` first,
  then `validate_custom_scan_path` when a custom-scan folder is given; returns
  the first `ValidationError`.

These helpers are synchronous and touch the filesystem. The Crash Log Scan Run
does not call them; `classic-tui` uses `validate_custom_scan_folder`, and the CXX
`classic::path::check_restricted_path` export delegates to `is_restricted_path` with
unchanged names.

---

## Independently Useful Public Utilities

The complete-run boundary does not absorb tools whose use-case is independent
of scan execution. These utilities do not discover logs, persist Autoscan
Reports, move failed logs, or select run concurrency.

Under [ADR-0021](../adr/0021-consolidate-crash-log-document-parsing.md),
standalone legacy parsing, segment-key, plugin-analyzer, FormID-utility,
pattern-matcher, crash-pattern, VR-log, record-scanner, GPU-detector, and
Rayon batch helpers were retired and locked out under `forbiddenExports` in
`tests/fixtures/crash_log_scan_run/manifest.json`; Crash Log document parsing,
`version`, and `ScanLogError` are crate-private.

### Focused analyzers

The six supported Focused Semantic Analyzers share one ownership contract: an
immutable reusable handle is built from owned YAML Data configuration, reads
one borrowed input per call, and returns one owned aggregate typed semantic
result ([ADR-0012](../adr/0012-focused-analyzers-borrow-per-call-facts.md)).
Each `*AnalysisInput<'a>` borrows the caller's Crash Log facts, so the scan
path hands every analyzer the same prepared evidence without copying it. Results preserve findings, counts, states, and authored
YAML Data guidance, but never expose report lines or presentation policy. A
completed no-match call returns an explicit empty result. There is no public
Autoscan Report Contribution enum; the aggregate collector is private because
only a complete Crash Log Scan Run needs to coordinate all six results.

- `CrashgenSettingsAnalyzer` is a complete semantic focused analyzer.
  Its fallible constructor validates typed Crashgen configuration and
  normalizes plugin predicate matcher state once. The immutable, cloneable
  handle accepts one borrowed `CrashgenSettingsAnalysisInput` (settings snapshot
  and installed modules by reference) and is `Send + Sync`.
- `CrashgenSettingsAnalysisResult` always represents completed analysis,
  including the explicit success case where both `expectation_outcomes` and
  `disabled_setting_notices` are empty. Outcomes preserve the YAML-authored
  rule id, expanded message and fix, kind, severity, and YAML-owned Autoscan
  Report Placement without carrying markdown or report lines. Universal
  `disabled_setting_notices` omit settings whose `(section, key)` was already
  validated as `OutcomeKind::Success` with `expected == "false"` (so settings
  such as X-Cell memory allocators are suppressed only when their conditional
  expectation rule applies).
- `CrashSuspectAnalyzer` validates and compiles owned main-error and stack rules
  during construction. Its immutable, cloneable `Send + Sync` handle accepts
  one borrowed `CrashSuspectAnalysisInput` containing main-error and call-stack
  evidence as `&str`.
- `CrashSuspectAnalysisResult` contains one `CrashSuspectFinding` for each
  matched main-error rule, matched stack rule, or DLL involvement notice. Rule
  findings retain authored ids, names, and severities; DLL involvement retains
  its typed kind. No finding carries markdown, padding widths, separators, or
  code-authored report prose, and a completed no-match analysis is an explicit
  empty result.
- `ModGuidanceAnalyzer` validates owned conflict, frequent-crash, solution,
  and important-mod configuration and compiles all literal matcher state during
  construction (`ModGuidanceAnalyzer::new`, or
  `ModGuidanceAnalyzer::with_ignored_entries` to supply case-insensitive
  ignored plugin/DLL names such as Local Ignore YAML Data). Its immutable,
  cloneable `Send + Sync` handle accepts one borrowed
  `ModGuidanceAnalysisInput` referencing the plugin load-order map, optional
  GPU facts, and XSE module names.
- `ModGuidanceAnalysisResult` preserves typed matched, missing, and GPU-mismatch
  state together with authored names, descriptions, optional fixes, links, warnings,
  and matched plugin ids. It carries no headings, group order, icons,
  separators, markdown, or report lines; completed no-match analysis is an
  explicit empty result. A conflict without an authored fix remains `None`, and
  Autoscan Report Assembly omits that remediation line.
- `PluginEvidenceAnalyzer` validates and normalizes owned plugin-ignore
  configuration during construction (in complete Crash Log Scan Runs, combining
  game YAML `Crashlog_Plugins_Exclude` with non-empty **Local Ignore YAML Data**
  entries). Its immutable, cloneable `Send + Sync`
  handle accepts one borrowed `PluginEvidenceAnalysisInput` containing a
  call-stack line slice and borrowed plugin identities in caller-provided casing.
- `PluginEvidenceAnalysisResult` contains normalized `PluginEvidence` identities
  with per-line occurrence counts in candidate order. It carries no report prose,
  markdown, headings, or sorting policy; completed no-match analysis is an
  explicit empty result.
- `NamedRecordFindingAnalyzer` validates owned target/ignore patterns and compiles
  both Aho-Corasick matchers during construction. Its immutable, cloneable
  `Send + Sync` handle borrows a slice of Crash Log lines, privately extracts
  `[RSP+` record tails and trimmed non-RSP lines, and returns distinct exact
  extracted records with checked occurrence counts in first-observed order.
- `NamedRecordFindingAnalysisResult` carries no report text or sorting policy;
  completed no-match analysis is an explicit empty result. Autoscan Report
  Assembly alone sorts findings and renders the legacy named-record prose.
- `FormIDFindingAnalyzer` borrows Crash Log lines and plugin/prefix facts
  (`FormIDPlugin<'a>`), privately extracts canonical FormIDs (excluding `FF*`
  dynamic IDs while retaining `00000000`), aggregates distinct canonical
  FormIDs with checked occurrence counts, resolves plugins (when a load order
  wrapped past the plugin limit gives one prefix to several plugins, the first
  claimant owns it; only an empty name or malformed prefix is
  `InvalidConfiguration`), and optionally enriches resolved findings through
  the opaque strict `FormIdValueLookup` facade. Its result retains unresolved
  identifiers and distinguishes lookup disabled, miss, and hit states without
  carrying report prose. Lookup misses are data; malformed replies and
  operational failures use the shared typed analyzer error.
- `CrashgenRegistry` (`CrashgenEntry`) inspects crashgen registry metadata
  without owning a run lifecycle.

### Report assembly

Autoscan Report rendering mechanics are private implementation details.
`ReportFragment`, `ReportComposer`, `ReportGenerator`, `StringPool`, and the
fragment-producing `SettingsValidator` facade are not public Rust or CXX bridge
contracts. Callers use semantic analyzers for focused work or the complete
Crash Log Scan Run contract for persisted reports.

The private contribution collector runs the applicable analyzers without
rendering. A present empty aggregate records completed analysis with no match;
absence records that prepared evidence did not admit the analysis. Any typed
analyzer failure aborts collection for that log instead of offering a partial
contribution set to assembly.

The private `AutoscanReportAssembler` is the sole owner of canonical
report-section order, grouping, sorting, headings, separators, padding, icons,
markdown, and code-authored prose. Its output includes header/version facts,
settings and preflight results, plugins, FormIDs, named records, suspects,
run-scoped FCX facts, and final guidance. Full scan persistence belongs
exclusively to the Rust-owned execution flow started by
`scan_run::contract::execute` and, after an expected recovery pause, completed
by `PendingRecovery::settle`.

Successful runs over identical Crash Log, YAML Data, scan facts, and options
must persist byte-identical Autoscan Reports. The public-seam regression test
[`autoscan_report_goldens.rs`](../../business-logic/classic-scanlog-core/tests/autoscan_report_goldens.rs)
compares persisted bytes against the immutable
[`autoscan_report_goldens`](../../tests/fixtures/autoscan_report_goldens/README.md)
corpus without calling private collector or formatting helpers. See
[ADR-0005](../adr/0005-semantic-autoscan-report-contributions.md).

### Papyrus Monitor

`PapyrusMonitor` (`PapyrusPollEvent`, `PapyrusStats`) is the sole public
**Papyrus Monitor** surface in `classic-scanlog-core::papyrus` (re-exported at
the crate root). It tails a managed game's `Papyrus.0.log` independently of any
**Crash Log Scan Run**:

- `PapyrusMonitor::new(log_path: PathBuf)` constructs a session for one resolved
  path (`log_path()` and `stats()` inspect the current path and counters).
- `PapyrusMonitor::poll_once(&mut self) -> Option<PapyrusPollEvent>` performs
  one synchronous poll step, opening the target file at most once per poll
  (`File::open` + `file.metadata()` on the open handle):
  - `PapyrusPollEvent::Waiting` — target file does not exist yet (emitted once
    until it appears) or was deleted while attached (resetting counters, cursor,
    and partial-line buffer).
  - `PapyrusPollEvent::Attached { stats }` — attached at EOF with zeroed
    counters when pre-existing on the first poll, or read from byte 0 when
    created after waiting.
  - `PapyrusPollEvent::Updated { stats }` — one or more complete `\n`-delimited
    lines appended since the prior poll; tracks exact raw-byte offsets across
    non-UTF-8 logs and buffers incomplete trailing bytes until `\n` arrives.
  - `PapyrusPollEvent::Rotated { stats }` — file shrank (`current_len <
    last_position`); counters, cursor, and partial-line buffer reset and the
    file is re-read from byte 0.
  - `PapyrusPollEvent::ReadError(String)` — non-fatal I/O failure inspecting or
    reading the file; prior attached state is preserved so later polls recover
    automatically once the file is readable.
  - `None` — no observable state change occurred.

`Papyrus.0.log` path resolution stays on
`classic_user_settings_core::GameSetupSettings::resolved_papyrus_log_path()` so
`classic-scanlog-core` keeps no normal dependency on `classic-user-settings-core`
([ADR-0009](../adr/0009-rust-owns-crash-log-scan-launch-and-settled-recovery.md)). The legacy
`PapyrusAnalyzer` type (including `analyze_to_string()` and raw-cursor helpers)
and `PapyrusError` were retired under
[ADR-0022](../adr/0022-deepen-papyrus-monitor-lifecycle-and-path-resolution.md)
and [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)
and are locked out in `tests/fixtures/crash_log_scan_run/manifest.json`
(`forbiddenExports`).

---

## Runtime And Concurrency

The crate does not create an asynchronous runtime. `contract::execute` is async
and must run on the shared Tokio runtime provided by
[`classic-shared-core`](../../foundation/classic-shared-core).

Scheduling, admission, observer serialization, and effective-concurrency
selection are private implementation details of the final run operation;
frontends and the CXX bridge do not own the runtime or reconstruct the
scheduling policy.

---

## CXX Bridge And Frontend Contract

CXX exposes a language-appropriate projection of the request, cancellation,
observer, result, and error contract. The CLI, GUI, and TUI construct requests
and present Rust-owned facts; they do not perform discovery, select concurrency, reset FCX state, write reports, or
move failed logs around the call.

The pending recovery and settling reach every surface, as one object bundling
the continuation, the rendered prompt, and whether cancellation was already
requested. Settling is the only way to answer a paused run on every surface:
the separate resume and abandon entry points (CXX
`scan_run_continuation_resume` / `scan_run_continuation_abandon`), the
continuation accessors
(`scan_run_contract_execution_has_continuation` /
`scan_run_contract_execution_take_continuation`), the opaque continuation
classes, and the optional `continuation` field on the run result were removed
with no deprecated aliases (#282). The Scan Run contract manifest's
`forbiddenExports` lists them for each owner's source, so the gate fails if
any reappears. Backing out is settling with no decision, so
no frontend writes a cancel-then-resume-with-a-placeholder sequence. CXX exposes
`ScanRunPendingRecovery` with
`scan_run_contract_execution_has_pending_recovery` /
`scan_run_contract_execution_take_pending_recovery`,
`scan_run_pending_recovery_prompt`,
`scan_run_pending_recovery_cancellation_requested`, and a synchronous
`scan_run_pending_recovery_settle` (no callback crosses the bridge). See
[classic-cpp-bridge-data-entrypoints.md](classic-cpp-bridge-data-entrypoints.md).

The TUI depends on this crate directly and settles (#279). On `ScanFinished` it
takes the pending recovery with `classic_scan_presentation::take_pending_recovery`
before rendering anything; a result with none is terminal. When
`cancellation_requested()` is already `true` it shows no overlay and settles
with no decision. Otherwise the non-blocking overlay draws the pending
recovery's own prompt, and the answer settles once on a spawned shared-runtime
task: `p` / `r` pass that decision, and `Esc`, `c`, or closing the overlay pass
none. The completion message `AsyncMessage::ScanSettleFinished` carries the
decision passed to settling and the `SettledRunResult`, so the TUI has no
second-recovery or missing-continuation branch left. Its observer returns
`ObserverDeliveryFailure` when the App's channel is closed, and both execution
and settling pass `ObserverFailurePolicy::CancelRun`; the TUI tracks no delivery
failure of its own.

The native CLI (`classic-cli/src/scan_run_cli.cpp`, #281) follows the
same flow: execute, check for a pending recovery, and when its run is already
cancelled settle with no decision without printing anything; otherwise print the
pending recovery's prompt lines, then settle with the chosen decision, or with no
decision when the user cancels. A non-interactive run reports the paused
envelope unsettled. Its "second recovery request" and "recovery without a
continuation" fatal branches are gone: the settled envelope cannot carry another
recovery.

The Qt GUI's `ScanWorker` settles the same way (#280), including when it has no
configured prompt, which settles with no decision and ends the run cancelled; see
[classic-gui-scan-progress-consumer.md](classic-gui-scan-progress-consumer.md).

The observer failure policy and the reported delivery failure reach every
surface (#278). CXX observers return `ScanRunObserverDelivery` from
`on_scan_run_event` instead of throwing, `scan_run_contract_execute` and
`scan_run_pending_recovery_settle` take a `ScanRunObserverFailurePolicy`, and
the execution envelope carries `has_observer_delivery_failure` /
`observer_delivery_failure_message`. The native CLI passes `CLI_SCAN_RUN_OBSERVER_FAILURE_POLICY` (`CancelRun`) to both
execute and settle, its observer only returns the failed delivery, and it warns
about the failure from the envelope's `has_observer_delivery_failure` rather
than from state of its own.

The Focused Semantic Analyzer cutover was deliberately breaking across Rust and
the CXX bridge. Retired report primitives and fragment-producing methods have no
deprecated aliases or forwarding facades; `forbiddenExports` checks enforce
their continued absence from source.

Contract integrity is pinned by
[`tests/fixtures/crash_log_scan_run/manifest.json`](../../tests/fixtures/crash_log_scan_run/manifest.json)
and enforced by `cargo xtask scan-run-contract` (blocking in `ci-rust.yml`),
which verifies:
- Rust enum variant inventory against `contractVariants`
- shared fixture completeness (`tests/fixtures/crash_log_scan_run/`)
- the never-exposed boundary (`forbiddenExports`) across Rust core and CXX bridge sources

---

## Example

```rust
use classic_scanlog_core::scan_run::contract::{
    self, Cancellation, Configuration, Options, Request,
};
use classic_scanlog_core::{
    CrashLogScanFacts, StandardCrashLogScanSource, StandardUnsolvedLogsIntent,
};
use classic_shared_core::GameId;
use std::path::PathBuf;

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let request = Request::standard(
    Configuration {
        installation_root: PathBuf::from("C:/CLASSIC"),
        game: GameId::Fallout4,
        game_version: "auto".to_string(),
        options: Options::new(false, false),
        scan_facts: CrashLogScanFacts {
            formid_database_paths: Vec::new(),
            unsolved_logs_destination: None,
        },
        max_concurrent: None,
    },
    StandardCrashLogScanSource {
        base_directory: PathBuf::from("C:/CLASSIC"),
        custom_scan_directory: None,
        configured_documents_root: None,
    },
    StandardUnsolvedLogsIntent::LeaveInPlace,
);

let cancellation = Cancellation::new();
let result = contract::execute(
    request,
    &cancellation,
    None,
    contract::ObserverFailurePolicy::ContinueRun,
)
.await?;
for log in result.logs {
    println!("{}: {:?}", log.crash_log.display(), log.disposition);
}
# Ok(())
# }
```

When a public contract type or variant changes, update the applicable CXX
projection, this page, the Scan Run contract manifest
(`tests/fixtures/crash_log_scan_run/manifest.json`), and unit/integration tests
in the same change.
