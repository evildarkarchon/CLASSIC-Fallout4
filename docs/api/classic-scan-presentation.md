# classic-scan-presentation

`business-logic/classic-scan-presentation` decides **what a Crash Log Scan Run says** and **how its
live progress advances**. It turns a Crash Log Scan Run Result, a single run event, a run-wide
infrastructure failure, or a resume failure into an ordered sequence of display lines, and tracks
monotonic per-log phase-weighted progress through `ScanProgressTracker`. Each frontend decides only
**how it looks**.

`GLOSSARY.md` defines **Display Content** and **Display Layout**;
[`../adr/0007-rust-owns-crash-log-scan-run-display-content.md`](../adr/0007-rust-owns-crash-log-scan-run-display-content.md)
and [`../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md`](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)
record the decisions and supersede the ADR-0002 clause that assigned presentation to frontends.

## Status: every frontend renders from it; the CXX bridge carries it

`classic-tui` and `classic-iced` depend on this crate directly, with no FFI seam in the
way — calling the render functions plus the shared full plain-text and compact single-row
projection helpers (`DisplayLine::plain_text`, `DisplayLine::status_text`, `format_segments_plain`,
`format_lines_plain`, `format_event_status`, `format_headline`) without keeping local flatteners or
path-shortening fallbacks.

`classic-cli` consumes this crate across the CXX bridge. It never holds a `RunResult`, so
`classic-cpp-bridge` renders while the Rust value is live and carries the lines across as mirrored
data on the execution envelope and on every observed event, alongside pre-projected plain text
(`ScanRunDisplayLine::plain_text`, `ScanRunRecoveryDecisionDescription::description_plain`), which
`classic-cli` prints directly rather than re-flattening segments in C++. `cxx` cannot express a
payload-carrying Rust enum, so each segment also crosses flattened as a kind tag plus a text, a
path, and a count field. That flattening is documented under "Display Content on the envelope" in
[`classic-cpp-bridge-data-entrypoints.md`](classic-cpp-bridge-data-entrypoints.md), and the six kinds
are now frozen by the bridge DTO: adding one costs a change to that DTO and to every frontend
renderer.

`classic-gui` reuses the same bridge DTOs the CLI does. It reads Rust's pre-projected compact
single-row `ScanRunContractEvent::status_line` and `ScanRunContractExecutionResult::headline` on
its single-row `QProgressBar` (matching `classic-iced` and `classic-tui`, without stripping HTML
markup back to plain text) and renders the intact typed `ScanRunDisplaySegment` vectors into rich
text for dialogs: a severity becomes a colour, a `Count` emphasises its value beside Rust's noun,
and a `Path` becomes an actionable `file:` anchor, which is the whole reason a path stays typed as
a path rather than only plain text. See
[`classic-gui-scan-progress-consumer.md`](classic-gui-scan-progress-consumer.md).

The four native frontends between them show what "Rust names no colour" buys. The CLI maps severity
onto a choice of output stream and nothing else, so shared wording reaches a pipeable log without a
single escape sequence; the TUI and Iced GUI map the same severities onto their own themes; the Qt
GUI maps them onto hex colours from its dark theme and turns the paths into links. All four print
the same words.

The former Node and Python surfaces, which carried the same flattened lines to their own demo CLIs,
are retired ([ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)).

See
[`../implementation/scan_run_presentation_consolidation.md`](../implementation/scan_run_presentation_consolidation.md).

## Public surface

```rust
pub enum DisplaySeverity { Info, Notice, Warning, Failure, Success }

pub enum DisplaySegment {
    Text(&'static str),
    Label(&'static str),
    Count { value: u64, noun: &'static str },
    Path(PathBuf),
    Name(String),
    Emphasis(String),
}

pub struct DisplayLine {
    pub severity: DisplaySeverity,
    pub segments: Vec<DisplaySegment>,
}

impl DisplayLine {
    pub fn plain_text(&self) -> String;
    pub fn status_text(&self) -> String;
}

pub fn format_segments_plain(segments: &[DisplaySegment]) -> String;
pub fn format_lines_plain(lines: &[DisplayLine]) -> String;
pub fn format_event_status(lines: &[DisplayLine]) -> String;
pub fn format_headline(lines: &[DisplayLine]) -> String;

pub struct RecoveryPrompt {
    pub context_lines: Vec<DisplayLine>,
    pub lines: Vec<DisplayLine>,
    pub decisions: Vec<RecoveryDecisionDescription>,
}

pub struct RecoveryDecisionDescription {
    pub decision: LocalIgnoreRecoveryDecision,
    pub label: &'static str,
    pub description: Vec<DisplaySegment>,
    pub available: bool,
}

pub fn render_run_result(result: &RunResult) -> Vec<DisplayLine>;
pub fn render_setup_result(setup: &CrashLogScanSetupResult) -> Vec<DisplayLine>;
pub fn render_installed_yaml_data(data: &InstalledYamlDataRunData) -> Vec<DisplayLine>;
pub fn render_installed_yaml_data_warning(data: &InstalledYamlDataRunData) -> Vec<DisplayLine>;
pub fn render_event(event: &Event) -> Vec<DisplayLine>;
pub fn render_discovery_rejections(discovery: &CrashLogScanDiscoveryResult) -> Vec<DisplayLine>;
pub fn render_observer_delivery_failure(policy: ObserverFailurePolicy) -> DisplayLine;
pub fn render_infrastructure_error(error: &InfrastructureError) -> Vec<DisplayLine>;
pub fn render_resume_error(error: &ResumeError) -> Vec<DisplayLine>;
pub fn render_local_ignore_recovery(
    data: Option<&InstalledYamlDataRunData>,
    retained_logs: Option<usize>,
) -> RecoveryPrompt;
pub fn render_launch_diagnostics(diagnostics: &[CrashLogScanLaunchDiagnostic]) -> Vec<DisplayLine>;
pub fn render_launch_diagnostic(diagnostic: &CrashLogScanLaunchDiagnostic) -> DisplayLine;
pub fn normalize_report_content(source: &str) -> String;

pub struct ScanProgressTracker { /* ... */ }

impl ScanProgressTracker {
    pub fn new() -> Self;
    pub fn observe(&mut self, event: &Event) -> f64;
    pub fn progress_percent(&self) -> f64;
    pub fn total_logs(&self) -> usize;
    pub fn effective_concurrency(&self) -> Option<usize>;
    pub fn terminal_percent(result: &RunResult) -> f64;
}
```

All render entry points are pure over a borrowed value, so wording can be pinned without running a
scan; `ScanProgressTracker` is pure over observed contract events and terminal results, so progress
weighting is pinned once here too.

### Plain-text and compact single-row projection (ADR-0035)

Two canonical projection modes turn typed `DisplayLine` and `DisplaySegment` values into strings
without frontend-local flattening drift:

- **Full plain text** (`DisplayLine::plain_text`, `format_segments_plain`, `format_lines_plain`):
  renders `Text`, `Label`, `Name`, and `Emphasis` verbatim, `Count` as `"{value} {noun}"`, and
  `Path` whole and untruncated via `path.display()`, preserving exact casing and skipping empty
  segment payloads so no leading, trailing, or doubled spaces appear. `format_lines_plain` joins
  lines with `"\n"`.
- **Compact single-row status and headline** (`DisplayLine::status_text`, `format_event_status`,
  `format_headline`): shortens `Path` segments to their non-empty `file_name()` (falling back to
  `path.display()` whenever `file_name()` is absent or empty, eliminating `classic-tui`'s former
  `"unknown"` fallback), skips empty segment payloads, joins multiple non-empty event lines with
  `" - "` in `format_event_status`, and upper-cases the leading Unicode scalar value.
  `format_headline` projects the first line via `DisplayLine::status_text` (or `""` when empty).

Typed `DisplaySegment` records remain intact alongside these projections so rich-text consumers
(such as `classic-gui` clickable `file:` anchors and `classic-iced` styled rows) never lose
segment typing.

### FCX Mode setup Display Content

`render_setup_result` renders a `CrashLogScanSetupResult`'s structured typed FCX Mode fields using
the closed six-kind `DisplaySegment` taxonomy: top-level status (`GameSetupIntakeStatus`), optional
concise message, per-check state/kind/message and detail lines (`GameSetupCheckState`,
`GameSetupCheckKind`), proposed path updates (`GameSetupPathUpdateKind` + `Path`), configuration
issues (`IssueSeverity` + `Path` + optional `Name(section)` + `Name(setting)` + description/current/recommended),
required actions (`GameSetupRequiredAction`), and fatal errors.

It deliberately ignores `CrashLogScanSetupResult::rendered_report`, which remains strictly for
persisted Autoscan Report Assembly so setup checks and required actions are never duplicated. It
also stays separate from `render_run_result` so each frontend keeps its own Display Layout over
setup placement (leading vs following in the CLI, logged on all statuses and appended to dialog
rich text only on `SetupFailed` in the GUI, grouped after run lines in the TUI).

### Standalone Installed YAML Data and actionable warnings

`render_installed_yaml_data` exposes the run-level Installed YAML Data block on its own (header,
selected Main and game files, Local Ignore state and identity, optional durable reset backup and
replacement lines, and diagnostics), sharing the single internal block renderer with
`render_run_result` so standalone callers and full run results stay byte-identical.

`render_installed_yaml_data_warning` owns the actionable-warning selection policy in Rust and
returns only the focused Installed YAML Data warning block — never discovery or per-log outcomes —
or an empty vector when nothing warrants interrupting the user:

- Returns empty for `RecoveryRequired` (handled by the recovery prompt).
- Excludes `LocalIgnoreGenerated` so clean first-run default generation stays silent.
- Under `ProceedWithoutIgnore` or `ResetToDefault`, excludes Local Ignore diagnostics (those with
  no Main/game role, including `LocalIgnoreReset`, because the durable backup and replacement lines
  already carry those facts with `Path` segments attached).
- Returns the focused warning block when any remaining degraded selection diagnostic exists or a
  durable Local Ignore reset occurred, preserving `Path` segments for durable backup and
  replacement files.

Whether and how to present the returned lines (for example, inside a modal dialog under a bold
section header) remains frontend Display Layout.

### Targeted discovery rejections and observer delivery failures

`render_discovery_rejections` renders detailed Targeted discovery refusals for warning dialogs:
it returns an empty vector when nothing was rejected, and otherwise emits the same `"Rejected N
targeted inputs"` notice line produced by `render_event` followed by one `Rejected: <Path> -
<Emphasis(reason)>` line per refused input (the exact line shape `render_run_result` uses). Keeping
this separate from `render_event` lets single-row live progress and status bars stay compact while
warning dialogs receive clickable `Path` segments.

`render_observer_delivery_failure` renders the policy-matched `Warning` line shown when scan
progress observer delivery fails: `ObserverFailurePolicy::CancelRun` states that safe cancellation
was requested, and `ObserverFailurePolicy::ContinueRun` states that the run continued without
further progress updates.

### Autoscan Report Markdown normalization

`normalize_report_content(source: &str) -> String` is a pure-`std` preprocessing step (zero
additional crate dependencies) for already-generated CLASSIC Autoscan Report Markdown before
feeding it to a CommonMark parser (such as `pulldown-cmark` in `classic-cpp-bridge` and
`classic-tui`, or future Iced Markdown viewers):

- Converts indented `-----` (or 3+ `-` with optional trailing whitespace) into unindented
  thematic breaks so CommonMark does not parse them as indented code blocks.
- Strips decorative `* text *` banner framing while preserving real bullet lists (`* Item`) and
  sub-items (`* - subitem *`) without panicking on empty `* *`.
- Inserts a blank line between a dash thematic break (`---`, `-----`, or 3+ `-`) and an
  immediately following `# `, `## `, or `### ` heading.

This preserves [ADR-0005](../adr/0005-semantic-autoscan-report-contributions.md): private
Autoscan Report Assembly stays inside `classic-scanlog-core`, and Qt-specific HTML/CSS rendering
(`markdown_to_html`) stays inside `classic-cpp-bridge`.

### Launch diagnostics

`render_launch_diagnostics` renders what a Crash Log Scan Launch reported
([`classic-scan-launch.md`](classic-scan-launch.md), ADR-0009), one line per diagnostic in launch
order. A User Settings diagnostic surfaced by the launch is a `Warning` line: the `User Settings`
Display Label, then its free-text message as `Emphasis`; its machine code stays on the typed
diagnostic. A saved value the game-differs rule withheld is a `Notice` line: the kind's Display Label
(`saved FCX Mode not applied`, …), then the scanned game and the managed game as `Name` segments; the
game-version line also says the version is detected automatically. The CXX bridge carries these lines
beside the typed diagnostics on its launch surface.

### The Local Ignore recovery prompt

`render_local_ignore_recovery` is the one entry point that produces something other than a bare line
sequence, because the one interactive surface a run has needs the decisions named as well as
described.

**Availability travels attached to the decision it describes**, not as a separate flag beside the
prompt. That is what closes a confirmed gap by construction: a frontend cannot offer an unavailable
decision without ignoring data placed directly in its hands. Before this, `local_ignore_reset_available`
was a fact each frontend had to remember to consult, and two of them did not — they offered Reset To
Default unconditionally, and choosing it spent the one-shot continuation on a guaranteed failure,
leaving the user with no scan, no repair, and no second attempt. Any frontend consuming this prompt
gets the same protection.

`decisions` is built by walking `LocalIgnoreRecoveryDecision::VARIANTS`, so the list can neither
offer a decision the contract will refuse nor omit one it accepts, and the two exhaustive `match`es
behind it stop the crate compiling if a third variant is ever added.

**Proceed Without Ignore is never unavailable.** It needs nothing from the installation — the ignore
list is simply empty for this operation — so no run can withdraw it. That the two answers differ is
exactly why availability is a per-decision field rather than one flag.

**`context_lines` and `lines` make the prompt self-contained.** `context_lines` carries the
focused Installed YAML Data block rendered via `render_installed_yaml_data` whenever
`InstalledYamlDataRunData` is present (and is empty otherwise), so CLI, GUI, and TUI show only the
malformed-file facts needed to decide rather than dumping the entire paused `RunResult` (including
zeroed outcome tallies and searched directories). `lines` holds the pause statement, the
Rust-pluralized retained-discovery line (`Retained discovery: <Count(crash log / crash logs)> will
be scanned once you decide.`) whenever `retained_logs` is supplied, and a `Notice` explaining any
decision being withheld. That unavailability line is a prompt line rather than part of the
withheld decision's `description`, because a description says what a decision *does* and stays true
whether or not this run can honor it.

**Backing out is not a decision.** `LocalIgnoreRecoveryDecision` has exactly two variants by design;
abandonment is spelled as the *absence* of a decision and reaches the contract by settling a pending
recovery with no decision, the one abandonment operation. The cancel affordance and its wording stay
each frontend's.

**The argument is optional** because a caller holding `RunResult::installed_yaml_data` holds an
`Option` and must do something when it is absent. All three native frontends independently decided
the same thing — a run that reported nothing has not reported a denial, so withdrawing an option on
silence would regress the behaviour that shipped before the fact existed — and each wrote that rule
for itself. Taking the `Option` here makes it one rule rather than three.

### Live scan progress

`ScanProgressTracker` owns the canonical monotonic per-log phase-weighted progress model so
frontends never duplicate phase weights or under-count concurrent in-flight Crash Logs:

- **Canonical rank and weight ladder:** `LogQueued` (`0.00`), `LogStarted` (`0.08`), `Setup`
  (`0.15`), `Parse` (`0.40`), `Analyze` (`0.82`), `Finalize` (`0.95`), and `LogFinished` (`1.00`
  across every terminal log disposition, including failed and Unsolved Logs).
- **Concurrent per-log tracking and monotonic clamping:** per-log stage state is keyed by
  `discovery_index` and only accepts same-or-higher rank transitions, suppressing late or
  out-of-order phase regressions. Overall progress sums all tracked per-log contributions divided
  by `total_logs` and clamps monotonically via `max`.
- **Pause-to-settle continuity:** `total_logs` initializes from `DiscoveryCompleted` and lazily
  seeds from `log.total` whenever `total_logs == 0`, so a fresh tracker created for post-discovery
  Local Ignore recovery settlement advances smoothly from `0%` across retained Crash Logs even
  though discovery is not emitted a second time.
- **Terminal completion:** `ScanProgressTracker::terminal_percent(&RunResult)` computes
  `(succeeded + failed + unsolved) / total * 100.0`, returning `0.0` when `total == 0`.

Frontend Display Layout around progress — such as `classic-tui`'s `-1.0` pre-discovery
indeterminate spinner sentinel, status-line formatting, and gauge widget styling — stays in each
frontend.

### The segment taxonomy is closed

Six kinds, fixed for this version. Each addition touches the C++ bridge DTO and every frontend
renderer, so growth must be a deliberate decision rather than incidental. `Name` carries a domain entity that is not a
filesystem path; launch diagnostics are its first emitter, naming games by their display names. It
was declared before any render path used it so that kind did not have to be bolted on later.

### Severity is not colour

`DisplaySeverity` says how gravely a line should read. Core never names a colour, a text attribute,
or a widget. A TUI may map `Failure` to red, a CLI may map every severity to plain text, and both are
correct.

## Core never interpolates

Counts, paths, and names stay typed segment payloads and are never spliced into a sentence. A
`Count` arrives with its singular or plural noun already resolved, so no frontend re-decides
pluralization and no user reads "1 logs".

Agreement is structural rather than remembered: a renderer names a noun *pair* and cannot pick
between its forms — only the value does. That is what removes the duplicated
`plural(count, "log", "logs")` helper each frontend wrote for itself, along with every future chance
for one of them to pass the arguments the wrong way round.

This is also what keeps translation from being a rewrite later. CLASSIC stays single-language; the
crate builds no message catalogue, no locale plumbing, and no runtime language selection.

## Take the pending recovery out before rendering

A `RunResult` is not clonable — a paused run privately retains a one-shot Crash Log Scan Run
Continuation, reachable only as its pending recovery. Every entry point therefore borrows, and every
caller must take the pending recovery out of the result **before** rendering:

```rust
let pending = take_pending_recovery(&mut result);
let lines = render_run_result(&result);
```

Rendering first and taking the pending recovery afterwards borrows the result across the mutation and
will not compile. All three native frontends already sequence it this way; documenting it makes the
ordering a contract rather than a coincidence.

## The pending recovery a frontend receives

```rust
pub fn take_pending_recovery(result: &mut RunResult) -> Option<PendingRecoveryWithPrompt>;

impl PendingRecoveryWithPrompt {
    pub fn new(recovery: PendingRecovery) -> Self;
    pub fn prompt(&self) -> &RecoveryPrompt;
    pub fn resuming_line(&self) -> DisplayLine;
    pub fn cancellation_requested(&self) -> bool;
    pub fn recovery(&self) -> &PendingRecovery;
    pub async fn settle(
        &self,
        decision: Option<LocalIgnoreRecoveryDecision>,
        observer: Option<&mut dyn Observer>,
        observer_failure_policy: ObserverFailurePolicy,
    ) -> Result<SettledRunResult, ResumeError>;
}
```

`PendingRecovery` captures `retained_log_count` from the paused run's discovery when taken from a
`RunResult`. `PendingRecoveryWithPrompt::new` passes both `recovery.installed_yaml_data()` and
`Some(recovery.retained_log_count())` into `render_local_ignore_recovery`, so every frontend's
pending recovery carries both the focused `context_lines` and the retained-discovery line in
`lines`. Rust-direct consumers (such as `classic-tui`) also call
`PendingRecoveryWithPrompt::resuming_line()` for the post-decision resuming status row
(`Resuming <Count(discovered crash log / discovered crash logs)>`); it is intentionally not
exported on the C++ bridge under the consumer-driven bridge rule.

`observer_failure_policy` is passed straight through to `PendingRecovery::settle`; see the
[observer delivery failure policy](classic-scanlog-core.md#observer-delivery-failure-policy).

ADR-0009 gives a paused run one pending-recovery object: the single-use continuation, the recovery
prompt already rendered as Display Content, and whether cancellation was already requested. The
scanlog core crate owns the mechanics in `PendingRecovery` but cannot render the prompt, because it
must never depend on this crate. `take_pending_recovery` is the bundling step: it takes the contract's
pending recovery out of a paused result (the same take-before-render ordering as above) and renders
its prompt once with `render_local_ignore_recovery`, so the prompt always agrees with what settling
can honour, including whether Reset To Default is available.

When `cancellation_requested()` is `true`, do not prompt: settle with no decision. `settle(None, ..)`
is abandonment, not a third decision. The CXX bridge projects this bundle as its pending-recovery
object, which is the only way it answers a paused run: the separate resume and abandon surfaces and
the run result's continuation field were removed (#282). `tests/pending_recovery.rs` pins the
prompt against
`render_local_ignore_recovery`, with and without retained defaults.

## Rules a frontend must follow

1. Concatenate a line's segments in order, applying per-kind styling. Never reorder within a line.
2. Reorder, group, or omit whole lines freely.
3. Never call `Vocabulary::label()` for anything already carried in a `DisplaySegment::Label`. Direct
   label calls stay correct only where the frontend renders a domain enum outside a display line.
4. Never re-decide a `Count`'s noun. Print `value`, then `noun`.
5. Keep Vocabulary Tokens in structured, machine-readable output. Display Content is for humans and
   never appears in a payload a consumer matches on.
6. Never offer a `RecoveryDecisionDescription` whose `available` is false. The fact travels attached
   to the decision precisely so honouring it takes no separate lookup.

## Locked versus free

**Locked** — byte-identical everywhere, pinned by the tests in `src/lib_tests.rs`,
`src/display_tests.rs`, `src/recovery_tests.rs`, and `src/progress_tests.rs`: terminal status
prose, FCX Mode setup lines, infrastructure error prose, resume error prose, the per-log outcome
line, the Installed YAML Data block, the per-event progress line, Targeted discovery rejection
lines, observer delivery failure warnings, the Local Ignore recovery decision descriptions, the
launch diagnostic lines, the full plain-text and compact single-row status/headline projections,
and the canonical phase-weighted progress ladder.

**Free, and expected to differ** — line ordering and grouping, section headers, colour and emphasis
mapping, wrapping, widget choice, collapsibility, pre-discovery indeterminate spinner sentinels,
and whether a section is shown at all. A CLI's bracketed letters and a TUI's key hints are Display
Layout, and so is the affordance beside a recovery decision — a button, a key, a menu letter. The
description next to it is not.

Two consequences worth naming, because they look like omissions:

- **Paths travel whole in typed segments.** The per-log outcome line's `DisplaySegment::Path`
  carries the full Crash Log path, not its filename, so rich-text frontends can link to the file or
  Autoscan Report. Single-row status bars and headlines use the core compact projection
  (`DisplayLine::status_text`, `format_event_status`, `format_headline`) rather than rolling their
  own filename truncation.
- **Line-initial `Label` segments remain lowercase inside typed segments.** A progress line led by
  a `Label` carries the lowercase participle (`parsing`, `cancelled before start`) from
  `classic-vocabulary`. Full plain-text projection preserves that exact casing; compact single-row
  projection (`status_text`, `format_event_status`, `format_headline`) sentence-cases the leading
  character once in core so every frontend's status row agrees.

## What this crate does not render

- **The resume error's stable code.** `ResumeErrorKind` is token-only by decision: it is an error
  code, not prose, and labelling it invites rendering a code where a sentence belongs. Each resume
  category is instead distinguished by prose, because the distinctions are what a user acts on.

## Dependencies and direction

Depends strictly on `classic-scanlog-core`, `classic-scan-launch` (whose diagnostics it renders),
and `classic-vocabulary`, one way only
([ADR-0033](../adr/0033-constructable-scan-presentation-metadata-records.md)). Neither
`classic-scanlog-core` nor `classic-scan-launch` gains a dependency on this crate.

It remains a separate crate rather than a module inside `classic-scanlog-core` even now that
`classic-scanlog-core`'s internal `scan_run` layout has been refactored into a strictly acyclic
module DAG: being a separate crate makes the one-way edge something Cargo enforces rather than
something a reviewer has to notice.

`classic-config-core` and `classic-user-settings-core` are excluded from both `[dependencies]` and
`[dev-dependencies]`, enforced by `tests/dependency_boundary.rs`. For the same reason, structured
**Game Setup Report** completion Display Content (`GameSetupScanDisplayContent`) lives in
[`classic-scangame-core`](classic-scangame-core.md) under [ADR-0035](../adr/0035-centralize-display-projection-game-setup-and-settings-rules.md)
rather than adding a `classic-scangame-core` dependency here. Because
`classic-scanlog-core::scan_run::contract` re-exports the Installed YAML Data metadata value types
(`InspectedYamlDataFile`, `InstalledYamlDataRole`, `InstalledYamlDataProvenance`,
`YamlDataContentIdentity`, `SchemaVersion`) and `classic-scan-launch` re-exports
`UserSettingsDiagnostic`, this crate renders and tests both surfaces directly through its existing
upstream contracts without reaching below them. `tempfile` and `temp-env` stay strictly in
`[dev-dependencies]` for `tests/pending_recovery.rs`.

## What a frontend looks like

`classic-tui` and `classic-iced` are the direct Rust worked examples.
`ui-applications/classic-tui/src/scan_run.rs` delegates full overlay lines to
`DisplayLine::plain_text` and single-row status/headline text to `format_event_status` /
`format_headline` (eliminating its former `"unknown"` path fallback and local segment flatteners),
groups `render_setup_result` lines in after the rendered run lines, renders its Local Ignore
recovery overlay from `RecoveryPrompt::context_lines` and `RecoveryPrompt::lines` and its
post-decision status row from `PendingRecoveryWithPrompt::resuming_line()`, and hands the severity
through to `theme::severity_color`. `ui-applications/classic-iced/src/workspaces/scan/presentation.rs`
likewise delegates plain-text, status-row, and headline formatting directly to
`classic-scan-presentation`. Neither composes a sentence about a run or keeps a local `plural`
helper.

Its handling of severity on the shared status row is worth copying. That row is written from around
sixty places, most of them nothing to do with a scan run and carrying no severity, so the TUI stores
the severity paired with the exact text it applied to and drops it the moment anything else writes
there. A frontend with a similar shared status area gets the same problem, and pairing solves it
without asking every unrelated write site to clear a flag.

Its `classic-vocabulary` edge moved to `[dev-dependencies]`, which is the clearest single signal
that the migration worked: no non-test code in that crate calls `label()` any more, because every
label it shows now arrives inside a `DisplaySegment::Label`. The tests still call it, to prove the
label rather than the token is what a user reads.

Its rendering test is deliberately thin: that presented lines carry core's lines in core's order
with neither words nor severities changed, that a count prints core's noun, and that the two path
treatments are the split they claim to be. It does not restate a single sentence pinned here.

## CXX bridge surface

The C++ bridge carries this surface to `classic-cli` and `classic-gui` (the former Node and Python
surfaces retired under [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)).
Display Content is rendered **before** it crosses the FFI seam and travels as mirrored data,
because a `RunResult` cannot be held across one. Each `ScanRunDisplayLine` carries both its typed
`segments` vector (flattened to a kind tag plus a text, a path, and a count field, with unused
fields empty and `Count`'s text carrying the core-resolved noun) and pre-projected `plain_text`
(`DisplayLine::plain_text`), while each `ScanRunRecoveryDecisionDescription` carries both typed
`description` segments and pre-projected `description_plain` (`format_segments_plain`).
`classic-cli` prints `plain_text` and `description_plain` directly with zero C++ segment
flattening, while `classic-gui` uses the typed `segments` for rich-text styling and clickable
`file:` anchors and reads pre-projected `status_line` / `headline` on its single-row progress bar.

The bridge has one execution envelope with presence flags, so a single `display_lines` on it covers
the run result, the infrastructure error, and the resume error, accompanied by pre-projected
`headline` (`format_headline(&display_lines)`). Beside `display_lines`, the
envelope carries `setup_display_lines` populated from `render_setup_result` whenever `result.setup`
is present (and empty otherwise) — retiring the four display-only FCX setup DTOs
(`ScanRunContractSetupResult`, `ScanRunSetupCheckDto`, `ScanRunSetupPathUpdateDto`, `FcxIssueDto`)
and `has_setup`/`setup` from the bridge under the consumer-driven rule. The same envelope also carries
`installed_yaml_data_warning_lines` populated from `render_installed_yaml_data_warning` whenever
`result.installed_yaml_data` is present (and empty otherwise), so C++ frontends render actionable
Installed YAML Data warnings directly without filtering whole-run display lines. When
`has_observer_delivery_failure` is true, the envelope also carries
`observer_delivery_failure_display_lines` rendered for the caller's
`ScanRunObserverFailurePolicy` (empty otherwise).

Events carry `display_lines` and pre-projected `status_line` (`format_event_status(&display_lines)`)
too, and `DiscoveryCompleted` additionally populates `rejection_display_lines` from
`render_discovery_rejections` when targeted inputs were rejected (keeping `display_lines` and
`status_line` compact for single-row progress/status bars). Launches carry
`ScanRunLaunchRequestDto.display_lines` with one line per launch diagnostic, in the same order as
the typed `diagnostics` beside it.

The recovery prompt rides the same seam and is rendered under the same rule — while the Rust value
is live — but only for a run whose status is Local Ignore Recovery Required, which is exactly when
the execution offers a pending recovery to answer with. Every other run carries no prompt rather than an
empty one, so a consumer cannot mistake "nothing to ask" for "ask with no options". The bridge
carries `has_recovery_prompt` beside a `ScanRunRecoveryPrompt`, because `cxx` has no optional
struct — the same presence-flag convention `has_local_ignore_reset` already uses.

The bridge also offers the same prompt through its pending-recovery object, which is what a settling
frontend reads: `scan_run_pending_recovery_prompt`. It is the same rendering as the envelope's
prompt, taken from the bundle described above.

A decision's `description` is an ordinary segment list, flattened exactly as the lines beside it
are, so a consumer renders one with the renderer it already has. The `decision` itself crosses as
the bridge's existing recovery-decision enum rather than as a token, so a consumer answers with
precisely the value it was offered instead of mapping a string back.

The severity and the segment kind cross as C++ enums. Parity is the flattening beneath the tag, not
the tag's spelling.

## Testing

```powershell
cargo test -p classic-scan-presentation
```

Rust unit tests live in sibling `*_tests.rs` modules (`src/lib_tests.rs`, `src/display_tests.rs`,
`src/recovery_tests.rs`, `src/progress_tests.rs`, and `src/report_markdown_tests.rs`), declared
from their parent files with `#[cfg(test)] #[path = "<name>_tests.rs"] mod tests;`.

Wording is pinned once, here. Per-frontend golden suites are deliberately not used: they would assert
the same wording four times, so one rewording would produce four diffs and four chances to disagree —
reintroducing, in the test layer, exactly the drift this crate exists to remove. What a frontend must
prove is narrower and belongs at the display-label audit seam it already has: that it did not reword
what core handed it.

Beyond one exact-sequence test per locked item, four tests guard the crate's invariants:

- No fixed-prose segment payload carries a placeholder character, so core cannot quietly go back to
  interpolating (`fixed_prose_never_carries_a_placeholder`).
- A selected Installed YAML Data file line never opens on its role label
  (`a_selected_file_line_never_opens_on_its_role_label`).
- Every `Count`'s noun agrees with its value's grammatical number (`every_count_agrees_with_its_value`).
- Every registered noun reaches the test corpus in **both** grammatical numbers, so a fixture that
  stops covering the singular fails loudly instead of leaving the agreement test checking nothing
  (`the_corpus_exercises_every_noun_in_both_numbers`).

Under [ADR-0033](../adr/0033-constructable-scan-presentation-metadata-records.md), all six
formerly `pub(crate)` test-only helpers (`render_installed_yaml_data_header`,
`render_yaml_data_file`, `render_local_ignore`, `render_local_ignore_reset`,
`render_installed_yaml_data_diagnostic`, and `render_recovery_prompt`) are private; only
`recovery::render_resuming_line` remains `pub(crate)` because `pending.rs` calls it in production
and `PendingRecovery` stays opaque. Every unit test in `src/lib_tests.rs`, `src/display_tests.rs`, `src/recovery_tests.rs`,
`src/progress_tests.rs`, and `src/report_markdown_tests.rs` (including `rendered_corpus()`) crosses
the public Display Content interface purely in memory — constructing `InstalledYamlDataRunData` and
`CrashLogScanLaunchDiagnostic::UserSettings` via `InspectedYamlDataFile::new`,
`InstalledYamlDataRunDiagnostic::new`, `SchemaVersion::new`, `YamlDataContentIdentity::from_bytes`,
and `UserSettingsDiagnostic::new` — with zero disk I/O, zero `tempfile` or `temp-env` usage, and
zero Durable Publication.

Two integration test files complement the pure unit tests:

- `tests/pending_recovery.rs` remains the sole on-disk integration test suite (keeping `tempfile`
  and `temp-env` strictly in `[dev-dependencies]`) because verifying `PendingRecoveryWithPrompt`
  end-to-end legitimately requires a real paused Crash Log Scan Run holding an unforgeable
  single-use continuation.
- `tests/dependency_boundary.rs` locks the crate's `[dependencies]` strictly to
  `classic-scanlog-core`, `classic-scan-launch`, and `classic-vocabulary`, forbids
  `classic-config-core` and `classic-user-settings-core` across all dependency tables, and asserts
  that `src/*_tests.rs` unit-test modules contain zero `tempfile` or `temp-env` usage.
