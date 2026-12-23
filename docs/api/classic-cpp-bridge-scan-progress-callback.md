# `classic::scanner` Crash Log Scan Run Observer Contract

Contributor-facing documentation for the final CXX observer declared in
[`cpp-bindings/classic-cpp-bridge/include/classic_cxx_bridge/scan_run_observer.h`](../../cpp-bindings/classic-cpp-bridge/include/classic_cxx_bridge/scan_run_observer.h)
and projected by
[`cpp-bindings/classic-cpp-bridge/src/scanner.rs`](../../cpp-bindings/classic-cpp-bridge/src/scanner.rs).

The CXX bridge exposes one complete scan operation:

```cpp
auto operation = scan_run_contract_execute(request, cancellation, observer,
                                           ScanRunObserverFailurePolicy::CancelRun);
auto execution = scan_run_contract_execution_take_result(*operation);
```

`operation` is Rust-owned because a recovery-required result may also retain a
non-cloneable `ScanRunPendingRecovery`. Take it with
`scan_run_contract_execution_take_pending_recovery` and settle it exactly once
with `scan_run_pending_recovery_settle(pending, settlement, observer, policy)`
(see `classic-cpp-bridge-data-entrypoints.md`); that is the only way to answer
the paused run.

With a decision, settling emits post-discovery events only. With no decision —
a user who backs out — it emits **nothing**: cancellation short-circuits ahead
of every stage that produces an event, which is also why nothing on disk is
touched. A frontend must therefore not treat "observed no event" as a delivery
failure on that path. The observer is the only callback involved; the recovery
decision itself never crosses the bridge as a callback.

There is no CXX batch-scan callback, orchestration object, prepared-run entry
point, resettable scan token, or direct report-writing operation. Native
frontends construct a tagged request through Crash Log Scan Launch and consume
the same Rust-owned lifecycle as `classic-tui`.

---

## Observer Declaration

```cpp
class ScanRunObserver {
public:
    virtual ~ScanRunObserver() = default;
    virtual ScanRunObserverDelivery on_scan_run_event(
        const ScanRunContractEvent& event) const noexcept = 0;
};

struct ScanRunObserverDelivery {  // shared CXX struct
    bool failed;
    rust::String message;
};
```

Pass `nullptr` when observation is not needed. A non-null observer must remain
alive for the synchronous CXX call. Rust serializes observer calls in execution
order; worker tasks do not call C++ concurrently.

The callback is `noexcept`; no exception may cross the CXX boundary. It reports
the outcome of each delivery by value instead: return `{}` when the event was
delivered and `{true, "why"}` when presentation or transport failed. Rust then
applies the `ScanRunObserverFailurePolicy` the caller passed to
`scan_run_contract_execute` or `scan_run_pending_recovery_settle`:

- `ContinueRun` lets the run finish
- `CancelRun` requests cancellation on the run's own control at the next safe
  seam

Either way Rust delivers no further events to that observer and reports the
first failure on the envelope as `has_observer_delivery_failure`,
`observer_delivery_failure_message` (a failure with an empty message gets a
generic one), and `observer_delivery_failure_display_lines` (rendered from
`render_observer_delivery_failure(policy)` so frontends share the exact
policy-matched warning; empty when no failure occurred). A failure before the run pauses for Local Ignore recovery makes
Rust abandon the recovery, so the envelope comes back cancelled with no pending
recovery and nothing written. An out-of-range policy throws before the run
starts.

---

## Event Shape

`ScanRunContractEvent.kind` selects the meaningful payload:

| Kind | Meaningful fields |
|---|---|
| `DiscoveryCompleted` | complete `discovery` result; `rejection_display_lines` when targeted inputs were rejected |
| `EffectiveConcurrencySelected` | `effective_concurrency` |
| `LogQueued` | `discovery_index`, `crash_log`, `completed`, `total` |
| `LogStarted` | `discovery_index`, `crash_log`, `completed`, `total` |
| `LogPhase` | log fields plus `phase` |
| `LogFinished` | log fields plus `disposition` |

Fields unrelated to the selected tag contain bridge defaults and must be
ignored.

Progress phases are `Setup`, `Parse`, `Analyze`, and `Finalize`. Finished
dispositions are `Succeeded`, `Failed`, `Unsolved`, and `CancelledBeforeStart`.
`Unsolved` (a log with no stack trace) is not a failure; the terminal result
counts it in `unsolved`, apart from `failed`.

`display_lines`, `status_line`, and `progress_percent` are the three fields the tag does not
select: every event kind populates all three inline on the observer callback before the event
crosses the bridge.

- `progress_percent` (`f64`, in `0.0..=100.0`) is computed inline by a
  `classic_scan_presentation::ScanProgressTracker` owned by `CxxObserverAdapter`
  for both `scan_run_contract_execute` and `scan_run_pending_recovery_settle`.
  Because `ScanProgressTracker` lazily seeds its total from `log.total` when no
  `DiscoveryCompleted` arrives, post-discovery settlement events advance
  monotonically from `0.0` to `100.0` without carrying a tracker handle across
  FFI. Frontends read `event.progress_percent` directly rather than duplicating
  phase-weight tables in C++.
- `display_lines` carries what this event *says*, in Rust's words, already
  rendered inline before the event crossed the bridge (each `ScanRunDisplayLine`
  carrying both typed `segments` and pre-projected `plain_text`) — there is no
  later opportunity, because the C++ observer receives a projected copy and
  never holds the Rust event.
- `status_line` (`String`) carries the compact single-row status projection
  computed inline via `classic_scan_presentation::format_event_status(&display_lines)`
  (filename-shortened paths falling back to the full path when no filename
  exists, multi-line events joined with `" - "`, and leading sentence-casing;
  [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)),
  which `classic-gui` displays directly on its `QProgressBar` without flattening
  in C++.

A single event can produce more than one line. A `DiscoveryCompleted` that
refused some of its targeted inputs states the refusal count separately in
`display_lines` (so single-row live progress and status bars stay compact), and
additionally populates `rejection_display_lines` from
`render_discovery_rejections` with the `"Rejected N targeted inputs"` notice
line followed by one `Rejected: <Path> - <Emphasis(reason)>` line per refusal
for warning dialogs with clickable paths. `rejection_display_lines` is empty on
all other event kinds and when no targeted inputs were rejected.

An observer that shows only some event kinds omits whole lines, which the
frontend contract allows; rewording the ones it keeps is what it may not do. `classic-cli`
omits `LogQueued` and `LogPhase` for exactly this reason — its progress display
already covers both.

The line and segment shape, the six segment kinds, and the rules a consumer must
follow are documented once, under "Display Content on the envelope" in
[`classic-cpp-bridge-data-entrypoints.md`](classic-cpp-bridge-data-entrypoints.md).
The same `ScanRunDisplayLine` type is used here.

`discovery_index` refers to the accepted-log sequence emitted by
`DiscoveryCompleted`. It is not necessarily the original Targeted input index:
directories may expand, duplicates may collapse, and unsupported inputs may be
rejected during discovery.

---

## Ordering Guarantees

Observer delivery and terminal results intentionally describe different
orders:

- events are serialized in actual execution order and may interleave across
  admitted logs
- each log's lifecycle is monotonic from queued through finished
- `LogFinished` is not emitted until analysis, Autoscan Report persistence, and
  applicable Unsolved Logs finalization resolve
- terminal `result.logs` is always sorted by discovery order

Consumers use `discovery_index` for live per-log correlation and use the
terminal vector directly for deterministic summaries. They do not reconstruct
terminal ordering from callback arrival order.

---

## Discovery And Concurrency

`DiscoveryCompleted` is the authoritative source for accepted logs, Targeted
rejections, source intent, and searched locations. Frontends initialize totals
from its accepted-log count rather than from a caller-collected list.

`EffectiveConcurrencySelected` reports Rust's admission limit after discovery.
The same value is retained in the terminal result. Native callers do not select
an adaptive worker count locally.

If cancellation prevents discovery completion, neither event is emitted and the
terminal status is `CancelledBeforeDiscovery`. Once discovery completes, that
complete result remains available even if later work is cancelled.

---

## Cancellation And Durable Boundaries

`ScanRunCancellation` is opaque and monotonic. It has `new`, `cancel`, and
`is_cancelled` operations and no reset.

Rust checks cancellation before admitting queued logs. An admitted log is not
interrupted between analysis and durable finalization. A queued accepted log
that never starts appears in the terminal result as `CancelledBeforeStart` and
may receive a corresponding finished event, but never a started event.

---

## Terminal Data And Errors

`ScanRunContractExecutionResult` is an explicit result/error envelope. Initial
execution sets exactly one of `has_result` and `has_error`. Resume sets exactly
one of `has_result`, `has_error`, and `has_resume_error`; the last distinguishes
`ContinuationConsumed`, reset conflict, reset backup failure, reset replacement
failure, and replacement durability uncertainty with stable codes and
applicable structured metadata. Durability uncertainty includes canonical and
verified-backup paths plus malformed, backup, and replacement identities.

The result retains lifecycle status, optional discovery and setup data,
optional Installed YAML Data metadata, optional effective concurrency,
aggregate counts, and discovery-ordered log results. Installed metadata records
the independently selected Main/game provenance and identity, Local Ignore
state and identity, and structured fallback/generation diagnostics from the
single immutable run snapshot. Recovery-required results retain completed
discovery plus `RecoveryRequired` metadata beside the opaque pending recovery.
Proceed Without Ignore reuses that exact snapshot and projects
`ProceedWithoutIgnore` without reopening files or mutating the malformed
Ignore. Reset To Default reuses the same retained selection, publishes the
config-owned durable repair, and projects `ResetToDefault`, backup metadata, and
the `LocalIgnoreReset` diagnostic. Per-log failures preserve `Analysis`,
`ReportWrite`, and `UnsolvedLogsFinalization` as structured data.

The error side is reserved for run-wide infrastructure failures and preserves
the stable stage, message, and optional path. Expected no-logs, setup,
cancellation, and per-log failure states remain result data.

---

## Active Consumers

The native CLI and Qt GUI implement this observer contract. Both initialize
from discovery and effective-concurrency events, forward bridge-computed
`progress_percent` directly without maintaining C++ phase-weight models, and
present typed terminal outcomes after execution returns.

The native CLI feeds `event.progress_percent` into `ProgressDisplay` across
live events (including `LogPhase`) while keeping `(done/total)` lifecycle
counts beside the bar and omitting `LogQueued` and `LogPhase` from durable
stdout lines. Its observer reports a presentation failure only by returning a
failed `ScanRunObserverDelivery`; it neither cancels nor records the failure.
The native CLI executes and settles under `CancelRun`
(`CLI_SCAN_RUN_OBSERVER_FAILURE_POLICY`) and prints its warning from the
envelope's `observer_delivery_failure_display_lines` when
`has_observer_delivery_failure` is true. The Qt GUI's stateless
`GuiScanRunObserver` forwards `event.progress_percent` (cast to `float` at Qt's
signal boundary) and pre-projected `event.status_line` alongside Rust-owned
discovery totals, effective concurrency, and completed/total counts; renders
the same `observer_delivery_failure_display_lines` as rich text; and renders
`DiscoveryCompleted`'s `rejection_display_lines` as rich text with clickable
`file:` anchors while keeping its live status bar compact from `event.status_line`.

See:

- [`classic-gui-scan-progress-consumer.md`](classic-gui-scan-progress-consumer.md)
- [`classic-gui-scan-result-ordering.md`](classic-gui-scan-result-ordering.md)
- [`classic-cpp-bridge-data-entrypoints.md`](classic-cpp-bridge-data-entrypoints.md)

When an event tag or field changes, update the Rust contract, CXX enum/DTO
mapping, observer consumers, exhaustive mapping tests, shared contract
manifest, and these pages together.
