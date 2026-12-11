# `classic-gui` Final Scan Run Progress Consumer

Contributor-facing documentation for how the active Qt frontend consumes the final Rust-owned Crash Log Scan Run contract through:

- [`classic-gui/src/workers/scanlaunch.cpp`](../../classic-gui/src/workers/scanlaunch.cpp)
- [`classic-gui/src/workers/scanworker.cpp`](../../classic-gui/src/workers/scanworker.cpp)
- [`classic-gui/src/workers/scanrunpresentation.cpp`](../../classic-gui/src/workers/scanrunpresentation.cpp)
- [`classic-gui/src/controllers/scancontroller.cpp`](../../classic-gui/src/controllers/scancontroller.cpp)
- [`classic-gui/src/app/localignorerecoveryprompt.cpp`](../../classic-gui/src/app/localignorerecoveryprompt.cpp)
- [`classic-gui/src/app/mainwindow.cpp`](../../classic-gui/src/app/mainwindow.cpp)

This page documents the active `ScanRunObserver` path, which is the GUI's only Crash Log Scan Run execution contract.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this page to understand:

- how Qt launches a Standard or Targeted scan through Rust's Crash Log Scan Launch
- where Rust-owned discovery, concurrency, and lifecycle events enter Qt
- how `GuiScanRunObserver` forwards bridge-computed `progress_percent` and serialized final-contract events into Qt signals
- how cancellation and terminal statuses become Qt signals
- which policies remain in Rust and which transformations are presentation-only

For the CXX observer contract, see [`classic-cpp-bridge-scan-progress-callback.md`](classic-cpp-bridge-scan-progress-callback.md). For discovery-ordered terminal results, see [`classic-gui-scan-result-ordering.md`](classic-gui-scan-result-ordering.md).

---

## Request Construction Boundary

The GUI builds no Crash Log Scan Run request itself (ADR-0009). `MainWindow::onScanCrashLogs()` checks only that an Installation Root was found, then calls `ScanController::startScan(installationRoot, targetedInputs)` with the dropped Targeted inputs, if any. It reads no saved scan setting, resolves no FCX folder, game executable, or XSE log, and refuses nothing: an FCX scan with a missing game or documents folder runs, and FCX setup validation reports the problem in the run's Crash Log Scan Setup Result, which reaches the user through the `SetupFailed` error dialog.

On the worker thread, `ScanWorker::doScan(...)` calls `classic::gui::launchScanRun(...)` ([`scanlaunch.cpp`](../../classic-gui/src/workers/scanlaunch.cpp)), the GUI's whole share of request building:

- no Targeted inputs calls `scan_run_launch_standard(installationRoot, overrides)`; Rust makes the Installation Root the Standard base folder, so a Standard scan looks in `<Installation Root>/Crash Logs` (plus the saved custom scan folder), the same place the CLI and TUI look. `MainWindow::readCrashLogsDir()` follows it, so the Results tab and Open Crash Logs watch that folder too
- one or more Targeted inputs calls `scan_run_launch_targeted(installationRoot, inputs, overrides)`, which scans exactly those inputs in order and has no Unsolved Logs capability
- the overrides DTO is value-initialised: the GUI has no per-run overrides, so Rust applies the saved User Settings (managed game, game version, Fallout 4 VR FormID row rule, concurrency, Unsolved Logs policy, and with FCX Mode on the FCX setup context including the XSE log) unchanged

Launching reads User Settings at the moment the scan starts, on the worker thread, so the scan uses what was last saved rather than the window's cached snapshot. A typed launch error (`scan_run_launch_error(...).has_error`, for example an XSE log location that cannot be inspected) ends the scan through `error` before any run starts. Otherwise the launch's diagnostics, which arrive as Rust-rendered Display Content lines (`ScanRunLaunchRequestDto.display_lines`), are laid out by `formatScanRunLaunchWarning(...)` and published once through `ScanWorker::launchWarning`; `ScanController` relays that as `scanWarning`, so a degraded User Settings document is reported in Rust's words while the scan goes ahead from defaults. The worker then takes the executable request with `scan_run_launch_request(...)`.

The worker starts exactly one operation and moves out its result envelope:

```cpp
auto operation = scan_run_contract_execute(*request, *m_cancellation, &observer,
                                           ScanRunObserverFailurePolicy::CancelRun);
auto execution = scan_run_contract_execution_take_result(*operation);
```

Rust owns discovery, Targeted rejection policy, effective-concurrency selection, scheduling, FCX setup evaluation, Autoscan Report persistence, Unsolved Logs finalization, cancellation admission seams, aggregate counts, and terminal ordering. Qt supplies facts and presents the resulting contract; it does not repeat those decisions.

The recovery flow is four steps on the worker thread: execute, check for a pending recovery, lay out the prompt, settle.

1. If `scan_run_contract_execution_has_pending_recovery(...)` is true, the run paused for Local Ignore recovery. `ScanWorker` publishes the retained malformed-file metadata and takes the pending recovery with `scan_run_contract_execution_take_pending_recovery(...)`.
2. If `scan_run_pending_recovery_cancellation_requested(...)` already reports the run cancelled, the worker does not prompt. The fact is read live from the run's own control, so a cancel that lands after the pause but before the prompt is seen.
3. Otherwise the worker synchronously asks `MainWindow` for one explicit choice through `ScanController`. `ScanController::makeLocalIgnoreRecoveryPrompt()` builds that handoff: the returned callable runs on the worker thread, marshals only the Qt-owned presentation across a `Qt::BlockingQueuedConnection`, and returns a typed choice. The operation, pending recovery, and observer remain live on the worker stack throughout, and every path that cannot reach a live controller resolves to `Cancel`.
4. The worker settles once with `scan_run_pending_recovery_settle(...)` and presents the settled envelope through the same terminal path. A settled run cannot pause again, because Rust's settled result carries no continuation.

The choice becomes the settlement through an exhaustive `switch` producing a `std::optional<ScanRunLocalIgnoreRecoveryDecision>`. A decision is passed as `ScanRunLocalIgnoreRecoverySettlement{true, decision}`. `Cancel` is *no decision* and is passed with `has_decision = false`: Rust cancels the run's own control and finishes it cancelled after discovery, touching nothing on disk, so the worker never cancels first and never picks a placeholder decision. The `optional` shape mirrors the Rust `Option` the settlement takes, because `LocalIgnoreRecoveryDecision` deliberately carries no abandonment variant. Keeping the `switch` exhaustive means a choice added later trips `-Wswitch` here rather than silently resolving to Proceed Without Ignore.

Every paused run is settled, never dropped. Each of these paths settles with no decision:

- a run already cancelled at the pause
- a worker constructed without a prompt, which is what a non-interactive caller looks like
- a prompt that throws; the worker settles first and then reports the exception through `error(...)`

None of them can make an implicit destructive choice.

The `gui.recovery-interaction` consumer obligation runs a real paused scan through `ScanWorker` for each settle scenario: `settle-proceed-without-ignore`, `settle-reset-to-default`, `settle-without-decision` (the prompt answers Cancel), and `settle-already-cancelled`, where the runner cancels the run after it paused but before the worker reads its pending recovery, and observes that the prompt is never shown, no decision is settled, and the run ends cancelled.

---

## Where Events Enter Qt

The `GuiScanRunObserver` class in [`scanworker.h`](../../classic-gui/src/workers/scanworker.h) / [`scanworker.cpp`](../../classic-gui/src/workers/scanworker.cpp) implements `classic::scanner::ScanRunObserver`.

The observer:

- receives `ScanRunContractEvent` values serially in execution order
- is stateless — Rust computes monotonic per-log phase-weighted `progress_percent` inline in `classic-cpp-bridge` via `classic_scan_presentation::ScanProgressTracker`
- forwards `event.progress_percent` (cast to `float` at Qt's signal boundary) alongside Rust-owned discovery totals, effective concurrency, and completed/total counts as worker Qt signals from the synchronous worker-thread call
- is `noexcept`, catches every Qt-side presentation exception, and returns a failed `ScanRunObserverDelivery`; it records nothing and cancels nothing itself

Observer delivery is non-controlling. A presentation failure does not become a Rust scan failure and no exception crosses CXX. `ScanWorker` executes and settles with `ScanRunObserverFailurePolicy::CancelRun`, so Rust itself cancels at the first failed delivery, stops delivering, reports it on the envelope (`has_observer_delivery_failure`), and abandons a pending recovery the failure preceded instead of handing it back. The worker reads that envelope fact, from the settled envelope when the run paused, and emits an adapter-local error instead of presenting a possibly incomplete event stream as a successful run. It keeps no delivery-failure state of its own.

The worker owns one monotonic `ScanRunCancellation`. `requestCancel()` calls `scan_run_cancellation_cancel(...)`; the GUI does not poll or decide which queued work may still start.

---

## Event-To-Signal Mapping

### `DiscoveryCompleted`

`GuiScanRunObserver` reads `total = static_cast<int>(event.discovery.accepted_logs.size())` and `percent = static_cast<float>(event.progress_percent)` directly from the event. The worker then emits:

- `discoveryCompleted(total, rejectionWarning, reportDirectories)`
- `progress(percent, status)`
- `progressDetailed(percent, status, 0, total)`

`formatScanRunRejections(...)` renders Rust-supplied `event.rejection_display_lines` as rich text with clickable `file:` anchors without reapplying rejection policy. `scanRunReportDirectories(...)` derives case-insensitively de-duplicated directories from the Rust-accepted logs.

`ScanController` receives discovery through a `Qt::BlockingQueuedConnection`, then emits `scanDiscovered`, optional `scanWarning`, and `scanReportDirectoriesResolved`. This lets the UI install report-directory watching and session baselines before the worker continues into report-producing scan work.

### `EffectiveConcurrencySelected`

`GuiScanRunObserver` forwards `static_cast<int>(event.effective_concurrency)` and `static_cast<float>(event.progress_percent)`. The worker emits:

- `effectiveConcurrencySelected(...)`
- `progress(...)`
- `progressDetailed(...)`

The value is informational: Qt reports the exact Rust-selected admission limit and does not select or adjust concurrency itself.

### Per-log events

`LogQueued`, `LogStarted`, `LogPhase`, and `LogFinished` forward `static_cast<float>(event.progress_percent)`, `eventStatus(event)`, `static_cast<int>(event.completed)`, and `static_cast<int>(event.total)` through both progress signals.

Status presentation is no longer event-aware, because it is no longer this frontend's to compose. `eventStatus(...)` renders `ScanRunContractEvent::display_lines`, which `classic-cpp-bridge` populates inline on the observer callback — before the event reaches C++, because this process receives a projected copy and never holds the Rust event. Every event kind renders, including the two the GUI used to phrase itself.

What remains this frontend's is the shape rather than the words: the progress row is a single `QProgressBar` format string, so an event that produced more than one line (a discovery that also states a rejection) is joined onto one line with ` - `.

The correlation key is `event.discovery_index`. `event.completed` and `event.total` remain Rust-owned lifecycle snapshots forwarded through `progressDetailed(...)`.

The observer does not turn `LogFinished.disposition` into success/error UI state. Structured disposition and failure-stage presentation happens from the terminal execution result after the call returns.

---

## Bridge-Computed Progress Pass-Through

Qt keeps no C++ progress model or phase-weight table. `classic-scan-presentation`'s `ScanProgressTracker` owns the canonical monotonic per-log rank and weight ladder (see [`classic-scan-presentation.md`](classic-scan-presentation.md)), and `classic-cpp-bridge` stamps `ScanRunContractEvent::progress_percent` inline on every observed event across both initial execution and post-pause recovery settlement.

`GuiScanRunObserver` casts `event.progress_percent` to `float` at Qt's signal boundary and forwards it unchanged:

- interleaved serialized events advance per-log contributions in Rust keyed by `discovery_index`
- late lower-rank events cannot regress `progress_percent`
- failed, Unsolved, and succeeded `LogFinished` events all contribute full work (`1.00`)
- post-pause settlement lazily seeds `total` from `log.total` inside the bridge's `ScanProgressTracker` so resumed scans advance smoothly from `0%` to `100%` without carrying tracker state across FFI
- visible percent is a Rust-computed phase-weighted progress value, while `completed`/`total` remain separate Rust lifecycle counts

---

## Controller And Main-Window Flow

`ScanController` never receives a raw bridge event. It relays presentation-ready worker signals:

- `scanDiscovered(total)`
- `scanConcurrencySelected(concurrency)`
- `scanProgress(percent, status, completed, total)`
- `scanLogScanned(discoveryIndex, success, path)`
- `scanFinished(...)`, `scanNoLogsFound(...)`, `scanCancelled(...)`, or `scanError(...)`
- `scanWarning(...)` and `scanReportDirectoriesResolved(...)`

`MainWindow::onCrashScanProgress(...)` updates its displayed count monotonically from structured completed/total values, then formats percent, elapsed time, counts, and event status. `onCrashScanDiscovered(...)` initializes the accepted-log total. The main window does not infer a log count from percentage and does not see raw observer tags.

`SignalHub` receives only coarse lifecycle presentation: start, two-field progress, completion, no-logs, cancellation, and error. Final-contract discovery indices and typed terminal data stay on the worker/controller path.

---

## Terminal Presentation And Cancellation

After `scan_run_contract_execute(...)` returns an opaque operation and the
worker moves its result through `scan_run_contract_execution_take_result(...)`,
`presentScanRunExecution(...)` maps the typed envelope into
`ScanRunTerminalPresentation` without flattening distinct lifecycle states.

Terminal mapping:

- `Completed` emits an explicit `100% / Complete` progress update, whose completed count includes Unsolved logs, and `finished(total, succeeded, failed)`
- `CancelledBeforeDiscovery` emits `cancelled(...)` and has no discovery payload
- `Cancelled` emits `cancelled(...)` with completed and not-started counts
- `NoCrashLogsFound` emits the dedicated `noLogsFound(...)` signal with searched locations when available; the controller relays `scanNoLogsFound(...)`, and MainWindow restores idle state without presenting an error dialog
- `SetupFailed` emits `error(...)` with structured setup details
- `LocalIgnoreRecoveryRequired` calls `promptLocalIgnoreRecoveryChoice(parent, recovery)`, a warning prompt whose buttons are built from `recovery.decisions` — one per decision, labelled with Rust's Display Label — plus a Cancel this frontend owns. `recovery.message` is the paused run rendered as rich text rather than a sentence about it, because Rust exposes the Installed YAML Data block this decision is about only as part of the rendered run — the same call the native CLI and the TUI made. `recovery.prompt` is Rust's own question, and each decision's `description` says what choosing it will do; the dialog writes neither. What stays the GUI's: that this is a modal dialog, that the descriptions sit under the question rather than on the buttons, and Cancel's affordance and wording. The dialog sets `Qt::TextBrowserInteraction` so the paths it shows can be opened. The worker settles the pending recovery with the chosen decision, or with no decision for Cancel, so Rust returns the ordinary cancelled lifecycle without touching Local Ignore. Cancel is both the default and the escape button, so Return, Escape, and closing the window are all non-destructive
  - `ScanRunLocalIgnoreRecoveryPresentation` is projected by `presentScanRunExecution` on the **worker thread**, from `execution.recovery_prompt` behind `has_recovery_prompt`. It holds only Qt-owned copies and no `rust::Box`, which is what makes the `Qt::BlockingQueuedConnection` hop in `ScanController::makeLocalIgnoreRecoveryPrompt` legal — the bridged envelope cannot cross that hop and cannot be re-rendered on the far side
  - A decision whose `available` is false gets no button. Settling claims the single-use continuation before validating the decision and then fails with a typed reset error: nothing on disk changes, but the run cannot be retried without starting over. Availability travels *on* the decision rather than as a separate flag, which is what makes offering an unavailable one impossible without ignoring a field already in hand — the shape that replaced `offersLocalIgnoreResetToDefault`, whose "silence is not a denial" rule now lives once in Rust's `render_local_ignore_recovery`. Why a decision is missing is stated among `recovery.prompt`'s lines, so the dialog explains no absence of its own
  - The window stays responsive throughout. `BlockingQueuedConnection` parks the *worker* thread while `QMessageBox::exec()` runs a *nested* loop on the GUI thread rather than suspending it; `classic-gui/tests/test_recoverypromptnonblocking.cpp` pins that with heartbeat, repaint, and input probes
- typed continuation replay and Local Ignore reset conflict/backup/replacement errors emit `error(...)`; the stable code stays on `resume_error.code` for a consumer to match on and is deliberately absent from the rendered sentences, because a code is machine-facing identity rather than prose
- a typed infrastructure error emits `error(...)` with the rendered failure block; the typed stage and path stay on `error` for a consumer

The three terminal signals that carry prose — `cancelled(...)`, `noLogsFound(...)`, and `error(...)` — carry the run rendered as **rich text**, because every one of them ends in a `QMessageBox`. `MainWindow::showScanRunMessage(...)` sets `Qt::TextBrowserInteraction` so a run's `Path` segments stay selectable and open from the dialog; `scanRunStatusLine(...)` reduces the same block to its leading line for the progress row, which is a single plain format string and can hold nothing more. Both are Display Layout: the words are identical to the ones the native CLI and the TUI print.

Cancellation after discovery does not interrupt admitted work. Rust finishes durable report/movement handling for admitted logs, prevents later admissions at safe seams, and returns non-started accepted logs as `CancelledBeforeStart`. The worker skips those entries when emitting `logScanned(...)`.

The presentation layer projects:

- the envelope's `display_lines` into Qt-owned `ScanRunDisplayLinePresentation` values, plus the same sequence rendered as plain text (`message`) and as rich text (`richText`). One field covers all three payloads, because `scan_run_contract_execute` and `scan_run_pending_recovery_settle` return the same envelope and the lines describe whichever payload the presence flags select
- the envelope's `setup_display_lines` (rendered by `classic_scan_presentation::render_setup_result`) into Qt-owned `ScanRunDisplayLinePresentation` values (`setupDisplayLines`) plus plain text (`setupDetails`) logged by `ScanWorker` on every status; on `SetupFailed` only, `setupDisplayLines` are also appended as rich text (preserving severity colours and clickable `file:` anchors for `Path` segments) to `richText` so the failure dialog stays complete while non-setup modal dialogs stay uncluttered
- optional Installed YAML Data presence plus selected Main/game role, provenance, schema, SHA-256 and byte length; `Existing`, `Generated`, `RecoveryRequired`, or `ProceedWithoutIgnore` Local Ignore state and exact identity; whether Reset To Default can succeed for this run; and diagnostic role/candidate/path/kind/message context
- per-log `Succeeded`, `Failed`, `Unsolved`, and `CancelledBeforeStart` dispositions
- Autoscan Report paths and movement state
- discovery-ordered terminal logs and Rust-owned aggregate counts

Structured per-log failures are **not** projected into strings any more. Rust renders one display line per failure beneath the log's outcome, so a `<stage>: <message>` list built here would be the same sentence written twice in two places able to disagree. `ScanWorker` logs the whole rendered run once instead of composing its own per-log warnings.

For completed or cancelled work, report directories are also derived from terminal Autoscan Report paths and emitted through `reportDirectoriesResolved(...)` when non-empty.

When intake metadata is present, `ScanWorker` emits the Qt-owned snapshot through
`installedYamlDataResolved(...)` before terminal lifecycle signals can destroy
the worker. `ScanController` relays it as `scanInstalledYamlDataResolved(...)`, and
MainWindow uses it only to raise the run-level warning below. It does **not**
retain the snapshot or append selected provenance/schema and Local Ignore state
to the terminal status: the progress row reports operation progress, and that
selection is diagnostic detail. The former `installedYamlDataStatusSuffix()`
was the last place this frontend called a bridge label accessor directly; with
it gone, the GUI calls none. MainWindow no longer logs identities or
diagnostics itself — `ScanWorker` logs the rendered run, which carries the
Installed YAML Data block in the words every frontend uses. Recovery first
publishes the malformed-file identity, then successful continuation publishes
the final `ProceedWithoutIgnore` or `ResetToDefault` snapshot and durable reset
metadata before its terminal lifecycle signal.

`formatInstalledYamlDataWarning(...)` then aggregates that snapshot into at most
one run-level warning, which `MainWindow::onScanInstalledYamlDataResolved(...)`
hands to `onScanWarning(...)` — the same presentation Targeted discovery
rejections reach through `ScanController::scanWarning`.

What that warning *says* is no longer this frontend's. Its body is the run's
rendered lines under a GUI-owned section header, carried on
`ScanRunInstalledYamlDataPresentation::runDisplayLines`. It carries the whole run
rather than the Installed YAML Data block alone because Rust exposes that block
only as part of `render_run_result`, and selecting it back out by position would
be a structural assumption about a sequence that deliberately carries no
structure — the same call the native CLI and the TUI made for their recovery
prompts.

Which lines the dialog withholds is still deliberately selective, and still this
frontend's, because omitting whole lines is what an adapter may do. A withheld
line is recognised by the diagnostic message it carries as its `Emphasis`
payload, a value this frontend already holds a typed copy of and compares rather
than parses:

- degraded selection diagnostics (cache unavailable, missing, read, invalid
  UTF-8, parse, invalid/incompatible schema, invalid role data) are shown with
  their role, candidate provenance, and path, all of which Rust already renders
  onto the diagnostic's line
- a durable Local Ignore reset is shown with its byte-exact backup location and
  identity, because that is the only way a user recovers the replaced edits.
  Those are Rust's `Local Ignore backup:` and `Local Ignore replacement:` lines,
  and their paths are actionable in the dialog
- `LocalIgnoreGenerated` is excluded: generating an absent Local Ignore file from
  the selected Main defaults is an expected successful path, so a clean first run
  never interrupts the user
- the pre-decision `RecoveryRequired` snapshot is excluded, because the choice
  dialog is that snapshot's presentation; warning there would double-report the
  problem and interrupt the user before they can answer
- once the run state is `ProceedWithoutIgnore` or `ResetToDefault`, Local Ignore
  diagnostics are excluded as well. Rust attributes a role to Main and game
  selection diagnostics but not to Local Ignore ones, so the absent role is what
  separates the two. Both decisions leave the original diagnostic in the resumed
  snapshot — `ProceedWithoutIgnore` leaves the malformed file in place entirely —
  and re-reporting it would warn about a question the user just answered. A reset
  still warns, because its durable backup location is information the dialog
  could not have given
- the `LocalIgnoreReset` diagnostic line itself is withheld under those same two
  states, because the backup and replacement lines beside it say the same thing
  with the paths attached

These diagnostics are run-level only. Nothing in this path contributes to
Autoscan Report content.

---

## What Current Tests Assert

What a launch builds is pinned in Rust and by the `crash-log-scan-launch` conformance family; the GUI's `gui.scan-launch` consumer obligation (run by `run_gui_consumer_conformance.ps1 -Family crash-log-scan-launch`) observes `launchScanRun` itself: the Installation Root as Standard base folder, dropped inputs becoming a Targeted intent in order, an FCX launch with missing saved folders still launching, and degraded settings producing warning lines. [`test_scanworker_launch.cpp`](../../classic-gui/tests/test_scanworker_launch.cpp) runs real scans through the worker: a Standard scan discovers Crash Logs under the Installation Root, an FCX scan with missing folders runs and reports its Crash Log Scan Setup Result instead of being refused, and launch diagnostics are published as a warning while the run continues.

[`classic_gui_consumer_conformance.cpp`](../../classic-gui/tests/conformance/classic_gui_consumer_conformance.cpp) exercises `gui.model-updates` by driving `GuiScanRunObserver` on a real `ScanWorker` and asserting exact pass-through of bridge-supplied `progress_percent`, `total`, `completed`, and `effective_concurrency`. [`test_scanworker_launch.cpp`](../../classic-gui/tests/test_scanworker_launch.cpp) additionally verifies real end-to-end monotonic bridge-computed progress across intermediate phases. Phase-weight arithmetic and monotonic rank rules are pinned once in Rust (`classic-scan-presentation` and `classic-cpp-bridge` unit tests).

[`test_scanrunpresentation.cpp`](../../classic-gui/tests/test_scanrunpresentation.cpp) verifies paired Targeted rejections, report-directory de-duplication, discovery-ordered typed dispositions and failure stages, every expected lifecycle status including Local Ignore Recovery Required, complete FCX setup presentation including configuration-issue current/recommended values, Installed YAML Data presence/identity/generated-Ignore diagnostics, consumed-resume and structured reset/infrastructure error preservation, and invalid-envelope handling. It additionally pins the canonical Display Label for **every** variant of the five enums the presentation layer renders one for — Local Ignore state, Installed YAML Data provenance and diagnostic kind, infrastructure error stage, and Local Ignore reset failure stage. Quoting those strings as literals is deliberate: it is how a wording the Rust core settled is held across the binding boundary, so a core-side reword surfaces as a decision rather than as silently changed GUI output.

[`test_display_label_audit.cpp`](../../classic-gui/tests/test_display_label_audit.cpp) is the structural half of the same guarantee. It reads `classic-gui/src/` as text and asserts that no GUI source turns an audited enum into a string literal, counting occurrences rather than naming functions so a table written into an already-audited file is caught without anyone extending the test. It also asserts that the six rendered labels are still fetched from their bridge accessors, and carries a meta-test that fails when its own hand-written file list falls behind `src/`. Per-log disposition is audited negatively but not positively: the GUI renders no label for it, by the decision recorded at `presentLog`.

[`test_scanworker_cancellation.cpp`](../../classic-gui/tests/test_scanworker_cancellation.cpp) verifies monotonic/idempotent cancellation, that cancellation requested before execution reaches Rust's `CancelledBeforeDiscovery` lifecycle rather than a generic error, that a completed shared-fixture run publishes typed Installed YAML Data with exact identities, and all three malformed Local Ignore choices. Reset preserves malformed bytes in a verified backup and finishes the same scan, Proceed Without Ignore finishes without changing the file, and Cancel emits the ordinary cancelled lifecycle without backup or mutation. It also pins the paths that settle with no decision. A run cancelled at the pause never prompts and ends cancelled. A worker with no configured prompt ends cancelled. A prompt that throws fails the run. A progress view that throws mid-scan ends the run through Rust's cancel-run policy without prompting. Each leaves the malformed file and the backup directory untouched.

[`test_scancontroller_recovery.cpp`](../../classic-gui/tests/test_scancontroller_recovery.cpp) exercises `makeLocalIgnoreRecoveryPrompt()` across a real worker thread: an unconfigured controller answers `Cancel`, each configured decision round-trips with its message, a worker-thread request is answered on the controller's thread while the caller blocks, and a destroyed controller degrades to `Cancel` rather than replaying its old answer.

[`test_localignorerecoveryprompt.cpp`](../../classic-gui/tests/test_localignorerecoveryprompt.cpp) drives the real modal dialog. It asserts that exactly the three choices are offered, that each button returns its typed decision, and that closing the window, Escape, and Return all resolve to `Cancel` so no keystroke can authorize a durable reset.

[`test_scan_settings_wiring.cpp`](../../classic-gui/tests/test_scan_settings_wiring.cpp) pins the worker publication, controller relay, and MainWindow retention/user-visible status wiring by source inspection. It no longer inspects the recovery flow: the three behavior tests above own that ground at runtime.

---

## Source-Backed Limits And Caveats

- Observer delivery is serialized but occurs during the synchronous worker-thread call; it is not a UI-thread callback guarantee.
- Status text follows serialized execution-event order, which may interleave across discovered logs.
- `discovery_index` identifies Rust's accepted discovery sequence. It is not necessarily an index into the user's original Targeted input list because inputs may expand, de-duplicate, or be rejected during discovery.
- `LogFinished` reaches the observer only after per-log report writing and applicable movement are final, but Qt waits for the terminal result to present success/failure details.
- `MainWindow::onCrashLogScanned(...)` currently uses notifications as a count increment and ignores their index, success, and path arguments.
- The worker emits an explicit final `100%` update only for `Completed`; cancellation and error terminals restore UI state through their distinct signals.
- No GUI layer resets cancellation or reads process-global FCX state; both capabilities are absent from the shipped scan contract.

---

## Contributor Rule Of Thumb

- Change request policy in Rust's Crash Log Scan Launch, not by adding GUI flag combinations or GUI-side settings reads.
- When final observer tags or fields change, update the bridge observer documentation, `GuiScanRunObserver`, presentation/conformance tests, and this page together.
- Debug totals and accepted paths from `DiscoveryCompleted`; debug concurrency from `EffectiveConcurrencySelected`; debug success/failure details from the terminal execution result.
- Do not add a second progress DTO, caller-input correlation, completion-order result reconstruction, GUI discovery, or GUI-owned durable finalization to this flow.
