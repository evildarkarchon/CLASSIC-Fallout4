# `classic-vocabulary` Internal API Guide

Contributor-facing architecture notes for [`foundation/classic-vocabulary/`](../../foundation/classic-vocabulary).

This `publish = false` foundation crate owns the **Vocabulary naming contract**: the rule that the Rust core crate defining a domain concept also owns what that concept is called. It holds one trait, one token lookup, and one reusable conformance assertion. It does not own any enum, any casing convention, or any error shape.

## Why it exists

CLASSIC presents the same facts through three frontends and three binding surfaces. Before this contract, every one of those surfaces wrote its own strings for the same variant, and they had already diverged silently: each copy was independently exhaustive, so every compiler was satisfied, and the binding parity gates of the time compared symbol names and arity rather than values. A wrong string passed CI.

The fix is ownership, not another gate. One definition site, projected everywhere.

## Public workspace API

- `trait Vocabulary: Copy + 'static` — implemented by the core crate that owns a domain enum.
  - `const VARIANTS: &'static [Self]` — every variant, for exhaustive iteration by tests and adapters.
  - `fn as_str(self) -> &'static str` — the frozen adapter-facing **Vocabulary Token**, snake_case.
  - `fn label(self) -> &'static str` — the human-facing **Display Label**, glossary capitalization.
- `from_token<T: Vocabulary>(token: &str) -> Option<T>` — resolves the variant whose token is exactly `token`. A scan over `VARIANTS` rather than a reverse table, so the forward and parse directions cannot disagree.
- `display_label<T, U>(value: U, project: fn(T) -> U) -> &'static str` — resolves the Display Label for a value an adapter already projected, by running that adapter's *existing* forward projection over `VARIANTS`. Same reasoning as `from_token`, applied to a binding's mirror enum instead of a string: a reverse `match` would be a second variant mapping able to disagree with the forward one. Returns `""` for a value the projection cannot produce, so no adapter invents a label or borrows another variant's. It lives here rather than per-binding because nothing about it is surface-specific — the contrasting case was the retired Node binding's casing transform, which encoded a JavaScript identifier convention and therefore belonged to the surface that had the convention.
- `assert_vocabulary_conformance<T: Vocabulary>()` — the reusable conformance assertion, called once per adopting enum from that crate's sibling test module.
- `assert_twin_vocabulary_conformance<Twin, Source>(source_of, locally_owned_tokens)` — the same, for a **delegating twin**: an enum one crate declares so another crate's type does not leak into its contract, and which mirrors that other enum. Called *instead of* the plain assertion, since it runs the base contract first. `source_of` is the twin-to-source direction of the mapping, returning `None` for a variant the source has no counterpart for; `locally_owned_tokens` names exactly those. It additionally checks that every paired variant agrees with its counterpart on **both** forms, that the unpaired set is exactly the declared one in both directions, and that every *source* variant is reachable from some twin variant — the clause that catches a variant added to the source and not to the twin.

## The two stability guarantees

These are the whole point of carrying two forms rather than deriving one from the other.

- **Vocabulary Tokens are frozen.** They are parsed by binding consumers, so respelling one is a breaking change across all three surfaces at once. Adding a variant is additive; changing an existing token is not. Every consumer's code depends on the exact bytes.
- **Display Labels may be reworded freely.** They are presentation only and are never parsed. A wording fix reaches every frontend at once, which is why the labels live here rather than in each frontend.

Neither form is derived from the other. A mechanical transform turns `field_transition` into `Field transition` correctly, and turns `local_ignore_reset` into `Local ignore reset` — wrong, because the glossary capitalizes `Local Ignore` as a domain term. Deriving the label would therefore be right for the easy variants and quietly wrong for exactly the ones that name domain concepts.

## Contracts

- `VARIANTS` lists every variant exactly once. Nothing at runtime can verify that completeness — no Rust construct reports how many variants an enum has — so treat the constant as part of the variant definition. Adopting enums pin `VARIANTS.len()` in their own sibling test so that adding a variant lands a contributor on the line that says so.
- Tokens and labels are non-empty, and each form is unique *within* an enum. Uniqueness is deliberately not workspace-wide: two unrelated enums may each have a `missing` variant, and the owning type disambiguates them.
- `as_str` and `label` are written as exhaustive `match` expressions. That exhaustiveness is the enforcement mechanism — a contributor adding a variant cannot ship it without supplying both forms, because the crate will not compile.
- This crate is workspace-internal and has no C++ surface. It deliberately has no bridge module. Only the enums cross a binding seam; the trait never does.

## Adopting an enum

1. Implement `Vocabulary` in the core crate that owns the enum, next to its definition.
2. Call `assert_vocabulary_conformance::<YourEnum>()` from that module's sibling test file, and pin `VARIANTS.len()` alongside it.
3. Replace each binding's hand-written token function with `kind.as_str()`, and each parse counterpart with `classic_vocabulary::from_token`.
4. Build and test the consuming frontends through their wrappers (`classic-cli/build_cli.ps1 -Test`, `classic-gui/build_gui.ps1 -Test`). Replacing a hand-written token function must not change a single token byte; a changed token means the projection is wrong.

   An enum a frontend renders also needs a Display Label projection on the bridge. That projection is a new bridge export, so it lands in the same change as the frontend call that renders it.

## Current adopters

### From [`classic-user-settings-core`](classic-user-settings-core.md)

None of these five is rendered by a frontend, so no Display Label of theirs crosses a binding seam. That kept the parity cost at zero for every adoption up to and including them.

| Enum | Notes |
| --- | --- |
| `MigrationChangeKind` | The tracer. Chosen first because its token on the since-retired Node surface had already diverged to camelCase, so it exercised that surface's casing transform for real. |
| `SourceLocation` | Every token is a single word. Its reverse-parse path on the CXX surface derives from `VARIANTS`. |
| `DocumentClassification` | Three multi-word tokens (`newer_compatible`, `future_major`, `legacy_flat`). |
| `CommitEligibility` | Two multi-word tokens (`requires_migration`, `blocked_untrusted`). |
| `PreferenceOrigin` | One multi-word token reaches JavaScript as `degradedFallback`. Projected at more call sites than any other adopter, since every typed preference carries one. |

Two of the four later adopters are reachable exhaustively through a binding-safe constructor (`DocumentClassification` through the legacy-import outcome, `SourceLocation` through a review-only migration plan), so their per-binding projection tests drive the real conversion functions. `CommitEligibility` and `PreferenceOrigin` only exist inside a `UserSettings` that was opened from a real document; rather than add a test-only constructor for a path production never takes, their exhaustive check sits at the pure projection rule instead. After adoption there is no per-enum projection code left for a production path to exercise differently, so the two seams cover the same ground.

### From [`classic-config-core`](classic-config-core.md)

These three are the first adopters whose Display Labels cross a binding seam, and the first adoption that moved the parity baselines of the time. Each surface gained a label projection, so those moved baselines were expected churn rather than a defect — the opposite of the rule that applied to the User Settings enums.

| Enum | Notes |
| --- | --- |
| `InstalledYamlDataProvenance` | Every label equals its own token. All three frontends already rendered exactly `updated`, `previous`, and `bundled`, and inventing prose to force a difference would make the labels worse. The contract permits this: the two forms are governed separately, not required to differ. |
| `InstalledYamlDataDiagnosticKind` | Four labels settle a CLI/GUI-versus-TUI wording divergence in favor of the descriptive form. Two more carry glossary capitalization (`Local Ignore generated`, `Local Ignore reset`) — the exemplar of why a label cannot be derived from its token. |
| `LocalIgnoreYamlDataState` | `generated` becomes `generated from selected Main defaults`. Python published its tokens from a match inlined in the snapshot getter rather than a named table, so adopting the contract deleted the getter's body rather than a helper. |
| `InstalledYamlDataRole` | The one adopter whose two forms differ by **case alone**, and the only one that had a `Display` impl but no token method. `Display` rendered `Main` and `game` while Python and Node each published `main` and `game` from their own tables — so the type already carried both forms, unlabelled, and disagreeing. Adoption names them: token `main`/`game`, label `Main`/`game`. |

`InstalledYamlDataRole`'s `Display` now renders its **Display Label**, which is the opposite of what `InfrastructureErrorStage` does and is deliberate. Every consumer of that `Display` splices it into a sentence a person reads — the `no usable Installed YAML Data source for {role}` load errors, and `parse_candidate`'s parse and empty-file labels — so routing it through `as_str` would have silently downcased `Main` in shipped prose. The asymmetric capitalization is the point rather than an oversight: `Main` names the global Main YAML Data, a glossary domain term, while `game` is the ordinary adjective in *selected-game YAML Data*. The Qt GUI writes `Game` from a ternary of its own in the same diagnostic position where the TUI prints this label, so the two frontends disagree here today; adoption does not fix that on its own, because the bridge exposes no role label accessor yet, but it gives the fix somewhere to come from.

Adopting these also deleted two Python restatements of the same vocabulary — `classic-config-py` and `classic-scanlog-py` each wrote out the provenance tokens — and replaced `classic-config-py`'s copy of the five durable-publication stage tokens with delegation to the crate that owns them.

The CXX label projections resolve a variant through the shared `display_label`, which runs that surface's *existing* forward projection over `VARIANTS` rather than matching on the binding-side enum. A reverse `match` would be a second variant mapping that could disagree with the forward one; derived from it, the two cannot. This is the same reasoning `from_token` applies to strings.

### From [`classic-durable-publication`](classic-durable-publication.md)

One enum, and the only adopter that is itself a workspace-internal crate with no binding surface. It adopts the contract because downstream contracts publish it under their own aliases and frontends render its labels.

| Enum | Notes |
| --- | --- |
| `PublicationStage` | Every label equals its own token, for the same reason as `InstalledYamlDataProvenance`: all three frontends already render exactly `create`, `write`, `flush`, `sync`, and `publish` for a reset publication failure, and these name ordinary steps rather than domain terms. A test pins the equality so that a contributor who wants prose has to read why first. Its inherent `as_str` was replaced by the trait method, and `Display` now renders through it. |

This is the crate that documents itself as *the* stage vocabulary for the whole workspace. Before this adoption two mirrors — `classic-config-py`'s Python token table and the Crash Log Scan Run contract's `LocalIgnoreResetFailureStage` — each restated the five strings, which made the claim untrue. `classic-config-py` retired with ADR-0010, and the Crash Log Scan Run contract now re-exports `PublicationStage` directly under the `LocalIgnoreResetFailureStage` alias rather than defining a separate type.

### From [`classic-scanlog-core`](classic-scanlog-core.md)

Seven enums defined here, in three groups — plus two identity aliases (`InstalledYamlDataRunDiagnosticKind` -> `classic_config_core::InstalledYamlDataDiagnosticKind` and `LocalIgnoreResetFailureStage` -> `classic_durable_publication::PublicationStage`, alongside `InstalledYamlDataRunDiagnostic` -> `classic_config_core::InstalledYamlDataDiagnostic`) re-exported directly from their authoritative upstream owners rather than duplicated as nominal twins.

One is a **delegating twin**. `LocalIgnoreRunState` stays declared here because it extends `classic_config_core::LocalIgnoreYamlDataState` with a scan-run-only state, and delegates every shared variant rather than restating its token or label.

| Enum | Notes |
| --- | --- |
| `LocalIgnoreRunState` | Identity-plus-one over `LocalIgnoreYamlDataState`. `RecoveryRequired` has no configuration counterpart — a run can pause for a caller decision and a stored snapshot cannot — so it supplies `recovery_required` and `recovery required` locally. Its inherent `as_str` was replaced by the trait method rather than kept alongside it. |

The asymmetry is asserted rather than assumed: `assert_twin_vocabulary_conformance` is told which tokens are locally owned and checks that set in both directions, so a twin that quietly stopped delegating a variant reads as a failure and not as one more locally owned variant.

Rust cannot invert a `match`, so the twin carries both halves of its mapping as separate functions, and a round-trip test pins them against each other. That is the one place a twin could still go wrong that no single-direction check would see: a variant delegating to the *wrong* counterpart inherits the wrong prose while both halves stay exhaustive.

Three the run crate **owns outright**. Nothing mirrors them, so the plain `assert_vocabulary_conformance` is the whole check and the labels are authored here rather than inherited.

| Enum | Notes |
| --- | --- |
| `LogDisposition` | Three variants. The only label that differs from its token does so by the word separator alone. |
| `LogFailureStage` | Three variants. `Unsolved Logs finalization` keeps the glossary capitalization of a domain term — the case that shows why a label is not derivable from a token. |
| `InfrastructureErrorStage` | Six variants. `FormID database access` capitalizes a domain term and `internal invariant validation` reads as the failure rather than the noun. Its `Display` impl renders the **token**, not the label, and is unchanged. |

Three more the run crate owns outright, adopted later so that the scan-run presentation work has Display Labels to put inside a display segment. Nothing about their tokens moved, and no new label entry point was added to the C++ bridge or the since-retired Node and Python surfaces — the new labels are meant to reach frontends inside display segments, so no surface gained a label projection and no coverage registry moved.

Two of the three did move a baseline, for an unrelated reason: consolidating which code produces an already-published value is not publishing a new one (the former binding parity policy's rule for inherent methods, retired with that policy; see [`cxx-bridge-policy.md`](cxx-bridge-policy.md)). `CrashLogScanRunStatus` and `LocalIgnoreRecoveryDecision` each had an inherent `pub const fn as_str`, which the trait method replaced. Inherent entries were visible to the Node and Python surface parsers of the time where trait-impl members were not, so deleting the two moved only those parsers' surface baselines while the published CXX contract stayed byte-identical — which is what distinguishes consolidating who produces an already-published string from publishing a new one.

| Enum | Notes |
| --- | --- |
| `CrashLogScanRunStatus` | Six variants, and the last major scan-run concept with no Display Label at all — which is why every frontend invented its own prose for the same six outcomes. Every label is the wording `GLOSSARY.md` already uses to define the concept, so this records a decision the glossary had made rather than making a new one. Two could not have been derived: `no Crash Logs found` capitalizes a domain term, and `Cancelled` reads as `cancelled after discovery`, because the bare word its token spells does not distinguish it from `CancelledBeforeDiscovery` — and telling those two apart is the whole reason both variants exist. Its inherent `as_str` was replaced by the trait method rather than kept alongside it. |
| `ScanProgressPhase` | Four variants, and the widest wording divergence of the four: the TUI rendered `Preparing`/`Parsing`/`Analyzing`/`Finalizing` and the Qt GUI renders `setup`/`parse`/`analysis`/`finalization` — verb stems for the first two and nouns for the last two. The participle wins because it is the only form that reads grammatically in the progress sentence both frontends build around it. Like `InstalledYamlDataRole`, this type had no token method at all; the four tokens are the strings Python and Node already published from separate hand-written tables. |
| `LocalIgnoreRecoveryDecision` | Two variants. Deliberately **not** a delegating twin of `LocalIgnoreYamlDataState`, which spells two of its tokens identically: a shared spelling is not a shared concept, one being a caller's choice and the other a stored file's condition, and their labels do diverge — `Reset To Default` against `reset to default`. Title Case here rather than the sentence case its neighbours use, because these two name the decisions themselves, as the glossary does where it defines a Local Ignore Reset Result in terms of *accepting Reset To Default*. All three interactive frontends say roughly this and none agree; following the glossary rather than any one frontend is what makes it a decision instead of a vote. Its inherent `as_str` was replaced by the trait method. |

`ResumeErrorKind` sits beside these three and is **token-only by decision**, not by oversight. It is a stable error *code* — `scan_run_continuation_consumed` is what a consumer matches on — rather than a name for something a person reads, and labelling it invites a frontend to render that code where a sentence belongs. What a person should read when a resume fails is Display Content composed from the whole error: its kind, its stage, and its path. It therefore keeps its inherent `as_str`, because there is no `label` to pair with it, and the reason is recorded on the type so a contributor adding the impl reads it first.

Adopting the first six deleted every remaining hand-written token table in `classic-scanlog-py` — including the run status and reset stage projections, which the parent issue had not counted — and replaced the remaining hardcoded expectation arrays in the Node and Python projection tests with `VARIANTS` loops.

### From [`classic-scangame-core`](classic-scangame-core.md)

Six enums covering Game Setup Intake and FCX configuration issues, adopted so setup diagnostics and `CrashLogScanSetupResult` carry typed vocabulary values rather than raw strings. Every existing `as_str()` Vocabulary Token stays strictly frozen and byte-identical; `GameSetupIntakeStatus`, `GameSetupCheckState`, `GameSetupCheckKind`, and `GameSetupRequiredAction` replaced their inherent `as_str` methods with `Vocabulary::as_str`.

| Enum | Notes |
| --- | --- |
| `GameSetupIntakeStatus` | Three variants (`ready`, `action_required`, `fatal_error`). Display Labels: `ready`, `action required`, `fatal error`. |
| `GameSetupCheckState` | Six variants (`passed`, `failed`, `warning`, `skipped`, `unsupported`, `action_required`). Display Labels match the single-word tokens and expand `action_required` to `action required`. |
| `GameSetupCheckKind` | Twelve variants (`game_path` through `xse_script_hashes`). Glossary-capitalized Display Labels preserve domain terms that cannot be derived mechanically: `Version Registry metadata`, `XSE loader`, `XSE version`, `XSE loader version`, `Address Library`, and `XSE script hashes`. |
| `GameSetupRequiredAction` | Three variants (`choose_game_path`, `choose_documents_path`, `choose_game_version`). Display Labels: `choose game path`, `choose documents path`, `choose game version`. |
| `GameSetupPathUpdateKind` | Two variants (`GameRoot` -> `game_root` / `game folder`, `DocsRoot` -> `docs_root` / `documents folder`). Replaces raw string path update kinds on `GameSetupPathUpdate` and `CrashLogScanSetupPathUpdate`, while `classic::scangame` continues to project `.as_str()` byte-identically. |
| `IssueSeverity` | Three variants (`error`, `warning`, `info`). Display Labels equal their tokens (`error`, `warning`, `info`), matching ordinary lowercase prose for configuration issues; scan-run `ConfigIssue::severity` now carries this enum directly. |

## Testing

Expected values are derived from the core wherever the thing under test is a projection of the core. A test that restated the vocabulary would be another copy that can drift, and would pass just as happily against a binding that had already diverged. The one legitimate restatement is in the owning crate, where the literal token strings *are* the specification of the frozen identifiers.

A frontend gets a **source audit** rather than a behavior test, because the failure mode is invisible to behavior: a newly written duplicate table produces correct strings on the day it is written and only diverges later, so it is behaviorally perfect at exactly the moment it should be rejected. All three exist — `classic-cli/tests/test_display_label_audit.cpp`, `classic-gui/tests/test_display_label_audit.cpp`, and the naming-table half of `ui-applications/classic-tui/tests/shared_runtime_audit.rs` — each reading its own frontend's sources and asserting that no file matches on one of the rendered enums and returns a string literal, catching the `match`/`switch` form, the single-line expression form, and the shape-based form together. The two C++ audits cover seven enums; the TUI's covers ten, having gained `ScanProgressPhase` and `InstalledYamlDataRole` with the scan-run adoption and `CrashLogScanRunStatus` when it adopted `classic-scan-presentation`.

Two properties are load-bearing. They come from the shared-runtime half of `ui-applications/classic-tui/tests/shared_runtime_audit.rs`, which established the shape and which the naming-table half now reuses in the same file. They count occurrences rather than naming functions, so a table added to an already-audited file is caught without anyone remembering to extend the audit. And each carries a meta-test that fails when its own file list goes stale — all three versions compare the declared list against a recursive directory listing, since a naming table is likelier to appear in a new file than an old one. A third case in the two C++ audits asserts the bridge label accessors are still *called*, so deleting a call site reads as a frontend that stopped saying what happened rather than as compliance.

The GUI audit is a port of the CLI's rather than a rewrite, but three differences are deliberate and matter to anyone porting it further. The shape-based detector's return-type allowlist gains `QString`; without it that detector — the only one that survives a `using` alias, a lookup container, or a bare `default:` return — matches nothing in a Qt frontend, since every label-shaped function there returns `QString` and never `std::string`. The `switch`-arm and single-line detectors look for a quote *after* a `return` rather than the adjacent `return "`, because a Qt table reads `return QStringLiteral("analysis");`. And offenders are accumulated into one assertion instead of one per file, because Qt Test has no non-fatal check to play the role Catch2's `CHECK` plays in the CLI version.

The GUI audits per-log disposition negatively but not positively, which is the one asymmetry between the two. The CLI renders a disposition label; the GUI has no disposition line at all, mapping the three variants onto booleans that select control flow and feed counts. Requiring the accessor there would have forced a results-view column into existence to justify the test. Keeping the enum in the negative half costs nothing and means a contributor who later adds that column cannot fill it with a table.

The TUI audit lives inside the file the other two were ported from rather than in a new one, and four things about it differ. It carries no positive half: the TUI links the core crates directly, so a Display Label reaches it as a plain `label()` method call with no accessor symbol to look for, and the behavior it would prove is already asserted by `src/scan_run_tests.rs` and `tests/local_ignore_recovery_tests.rs` against real rendered output. It audits the whole of `src/` rather than the modules that render a scan run today, because a hand-written subset would leave the next renderer unaudited from the day it lands. Its arm detector bounds a `match` arm by the next arm naming the same enum, since Rust arms have no `case` label to scan for. And it resolves `use path::Enum as Alias;` the way the GUI resolves C++ `using` aliases, plus rejects `use path::Enum::*;` outright — a Rust rename leaves no trace of the original spelling at the use site, and a variant glob would hide every later table from all three detectors.

That last point matters more here than in either C++ frontend, because the TUI barely names these enums in `src/` at all — `label()` resolves through the trait, so no type needs to be in scope, and for seven of the nine no type is. Every detector therefore runs over sources that mention almost nothing, and a broken detector would be nearly indistinguishable from a compliant frontend. The Rust audit answers that with two self-tests that feed each detector a synthetic naming table and a synthetic non-table, proving it can both fire and stay quiet. A frontend porting this audit further should carry those across: the C++ versions do not have them, and their green is worth less for it.

### The sentence-template detector and its deny-list

The naming half of each audit proves a frontend keeps no table of Display Labels. Once every frontend renders `classic-scan-presentation`'s display lines, there is a second and narrower thing each must prove: **that it did not reword what it was given.** A centralized vocabulary that stops at names is exactly how this drifted the first time — the names were pulled into one place and the sentences around them were left to each frontend, so the sentences drifted instead.

All three audits therefore carry a **sentence-template detector**: no frontend source may write a phrase from a shared deny-list. The list lives in one file, [`business-logic/classic-scan-presentation/core-owned-phrases.txt`](../../business-logic/classic-scan-presentation/core-owned-phrases.txt), read by every audit at run time. That is the whole point of it being a file: a deny-list duplicated per frontend would put back into the *test* layer the many-copies drift the presentation crate exists to delete, and forgetting one copy would leave a phrase unenforced in precisely the frontend nobody was watching.

**The detector is deliberately narrow, and that is a decision rather than an unfinished state.** A general "no format strings in a frontend" rule was considered and rejected as unworkably noisy: a frontend legitimately composes a great deal of text that is Display Layout — section headers, key hints, button labels, the GUI's own status-bar phrasing — so such a rule would bury real findings in false positives and get switched off. Scoping to a deny-list keeps every finding real.

**Adding core-owned prose means extending the list.** Nothing derives the file automatically, because not every entry is a `DisplaySegment::Text` literal: some are Display Labels resolved through this crate, and some are retired frontend-local sentences that must never come back. A phrase belongs on the list when all three hold — it states something about a Crash Log Scan Run that a user reads; it is distinctive enough that a frontend could not write it by accident; and removing it from every frontend is work that has already landed. That third condition is why this detector shipped only after all four render migrations: a deny-list of core-owned phrases fails against any frontend still composing its own prose. The file's own header carries the same rules, so a contributor editing `render.rs` finds them beside it.

Matching is a plain case-sensitive substring test over the **string literals** in each source. Entries are **phrases, not whole sentences**, so `format!("Crash Log Scan Run failed during {}", …)` is caught as readily as a verbatim paste — a reworded copy is still a copy, and matching a phrase catches it through every language's placeholder syntax without the detector having to understand any of them.

That the source-scanning audits extract literals rather than merely stripping comments is worth recording, because they did the weaker thing first and it was wrong. Searching comment-stripped *code* meant an entry that could also be spelled as code matched it: `succeeded,` is core-owned prose from `render_outcome_summary`, and it appears character for character in the Qt GUI's own `emit finished(terminal.succeeded, terminal.failed, …)`. The first attempt to enforce that phrase failed the GUI audit on a line that says nothing to a user. The temporary patch was a rule that every entry contain a space; the actual fix was to read only literals, where no identifier can appear, which removes the whole class of false positive and puts them in line with the retired Python audit, which read literals off the AST for the same reason. Literals are newline-separated so two adjacent ones cannot fuse into a phrase neither contains. No constraint on an entry's shape is asserted any more, and each audit records why the old one went. Comments are excluded for the reason the CXX parity gate's name scan was fixed — a comment describing the drift is not the drift, and these audits' own headers quote the phrases they forbid.

Each audit also carries the two guards that keep the detector from becoming decorative. One asserts the shared file is readable and non-empty, because the detector loops over the list and a mislocated file would assert nothing while still reporting green. The other feeds the detector the drift it exists to catch alongside a compliant rendering loop, proving it can both fire and stay quiet — the same proof the TUI's naming detectors carry, and needed for the same reason: no frontend writes these phrases now, so a broken detector and a compliant frontend look identical from the audit's side. The C++ ports handle raw string literals and a `//` inside a string, both of which occur in `classic-gui/src/`; without either, a phrase written after a path or URL on the same line would silently leave the audited text.

Per-frontend golden wording suites are deliberately **not** added. They would assert the same wording four times, so one rewording would produce four diffs and four chances to disagree — reintroducing, in the test layer, exactly the drift this removes. They also could not honestly assert identical output, since each frontend legitimately injects its own styling. Wording is pinned exactly once, in `business-logic/classic-scan-presentation/src/lib_tests.rs`.

**The Qt GUI's status bar was the last surface composing its own sentence about a run**, and the shape of that fix is the general one. It read `Scan completed: %1 logs scanned in %2s (%3 succeeded, %4 failed)`, built from the three counts `ScanWorker::finished` carried — and it re-derived the plural of "logs", so a one-log run said "1 logs" there while every other frontend said "1 log". The cause was upstream of the window: `finished(int, int, int)` was the one terminal signal carrying no words, so the window had nothing to state the outcome with. Giving it the same rendered run the other three terminal signals already carry let the slot collapse onto the shape `onScanCancelled` had used all along — the run states its own outcome, and the window adds only the elapsed time, measured from a clock Rust does not carry. (It also used to append an Installed YAML Data suffix; that was removed as diagnostic detail that does not belong on a progress row, and the rendered run already carries it to the log.) The counts stay on the signal because consumers key on them as data; they are no longer the raw material for prose.

Until that landed, `succeeded,` could not be enforced anywhere: the shared list is read by every audit at once, so a phrase one frontend still writes fails that frontend rather than protecting the others. It lived as a named supplement in the Python CLI's audit — which had enforced it before the shared file existed and must not quietly lose that — and moved into the shared file when the status bar migrated. That sequence is the honest encoding of a phrase enforceable in some frontends but not yet all. A general exemption mechanism in the shared file would let anything be excused without anyone reading why.

**The roster shrank without a detector changing.** The Node demo CLI and the Python CLI carried audits of their own until those bindings retired (ADR-0010, in [`docs/adr/`](../adr/)). The roster went from five audits to three without a single detector changing, which is the property the shared file was chosen for.

Two adopters are **deferred rather than absent**, named in `DEFERRED_ENUMS` beside the audited list with the reason each cannot be added yet, and held there by a meta-test that plays the role the recursive directory listing plays for the source lists — it asserts every newly adopted enum is either audited or explicitly deferred, and that nothing sits in both lists. `CrashLogScanRunStatus` is still composed into count-bearing sentences in `scan_run.rs` such as `Scanned 5 logs (2 errors, 1 cancelled)`; those are Display Content that no label can express on its own, so they move to the presentation crate rather than to a `label()` call, and rewriting them early would reword shipped output ahead of that work. `LocalIgnoreRecoveryDecision` has no table in that frontend at all — every match on it selects control flow — and trips only the arm detector's documented over-read, where a final arm with no successor runs to the end of the enclosing item and swallows an unrelated literal. Listing them as data rather than as a comment is what makes the omission something a test can check: moving either name across deletes it from one list and adds it to the other, and the meta-test is what says both have to change together.

`InfrastructureErrorStage` was the last surface still rendering a Vocabulary Token where prose belongs, and the TUI now renders its Display Label in both the status line and the failure overlay. Three stages change wording — `request validation`, `FormID database access`, `internal invariant validation` — and all three converge on what the CLI and the GUI already print, so this closes a divergence rather than opening one. The token still appears inside `InfrastructureError`'s own `Display`, which the run contract composes as `<token>: <message>`; that string is the error's stable rendering and is deliberately left alone.

Its coverage is the cautionary tale of this adoption in miniature. The TUI had one test naming an infrastructure stage, and it used `Intake` — whose token and label are the same word — so the suite stayed green for as long as the frontend printed identifiers. `every_infrastructure_stage_renders_its_display_label` replaces that with an exhaustive loop over `VARIANTS` whose load-bearing half is negative: for each stage where the two forms differ, it asserts the *token* is absent. An assertion that only checks the label is present passes just as happily against a frontend rendering both.

`ScanProgressPhase` is the one enum in the scan-run adoption where a frontend had something to adopt, and it got the same treatment for the same reason. The TUI kept the four participles in a table of its own; they now resolve through `label()`, with the core deliberately labelling the lower-case form so that the sentence-initial capitalization stays where it belongs — a rule this frontend already owned for a per-log disposition. The output is byte-identical, which is what makes it a prefactor. `every_scan_progress_phase_renders_its_display_label` is the exhaustive counterpart to the one existing case, which pinned `Analyze` alone and would have stayed green against three wrong words and one right one.

Each newly adopted enum also carries a per-variant test in its owning crate asserting how its two forms relate, rather than a blanket rule in either direction. A blanket "every label differs from its token" would be wrong — `CrashLogScanRunStatus::Completed` and `InstalledYamlDataRole::Game` legitimately share both forms — and a blanket "none does" would be vacuous. Pinning which variants are which is what makes a later collapse of the two forms fail on the line that says so.

Test files are deliberately out of the audited set. They legitimately quote settled Display Labels, and `classic-cli/tests/test_scan_run_contract.cpp` keeps a table of Vocabulary Tokens, which are frozen manifest identifiers rather than prose. In the TUI that exclusion covers the sibling `*_tests.rs` modules, which the recursive listing skips by name.

A source audit is only half of what a frontend needs, and the GUI is the evidence. When it adopted these labels it was shipping six stale wordings, and its whole Qt suite was green over all six, because the only labels any test named were ones all three frontends already agreed about — the assertions were structurally incapable of catching the drift nearest to them. `classic-gui/tests/test_scanrunpresentation.cpp` therefore pins every variant of every enum the GUI renders a label for. A frontend adopting this contract should expect to add that coverage rather than assume its existing output assertions already carry it.
