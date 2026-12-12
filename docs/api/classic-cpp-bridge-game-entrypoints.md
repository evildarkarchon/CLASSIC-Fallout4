# `classic-cpp-bridge` Game Entry Points

Contributor-facing documentation for the active C++ bridge entry points in:

- [`cpp-bindings/classic-cpp-bridge/src/path.rs`](../../cpp-bindings/classic-cpp-bridge/src/path.rs)
- [`cpp-bindings/classic-cpp-bridge/src/xse.rs`](../../cpp-bindings/classic-cpp-bridge/src/xse.rs)
- [`cpp-bindings/classic-cpp-bridge/src/scangame.rs`](../../cpp-bindings/classic-cpp-bridge/src/scangame.rs)

This page documents the current consumer-driven CXX FFI surface that active C++
callers use for game-path dialogs, XSE loader/log lookup, and setup-time checks.

It is intentionally about the bridge surface that exists in source today
([`cxx-bridge-policy.md`](cxx-bridge-policy.md)). It does **not** imply that
the bridge exposes every capability of the underlying Rust crates.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this page when you need to understand:

- which bridge file owns which `classic::*` C++ namespace
- which Rust business-logic crate each exported function actually calls
- where the bridge returns structured DTOs versus simple fail-soft primitives
- where the C++ bridge narrows or leaves lower-level Rust APIs Rust-only
- how to debug contributor issues that appear in `classic-gui` or `classic-cli`
  but originate in Rust path, registry, XSE, or setup code

For crate-level behavior, see:

- [`classic-path-core.md`](classic-path-core.md)
- [`classic-xse-core.md`](classic-xse-core.md)
- [`classic-scangame-core.md`](classic-scangame-core.md)
- [`classic-version-registry-core.md`](classic-version-registry-core.md)
- [`classic-shared-core.md`](classic-shared-core.md#loose-versions-and-pe-helpers-version)
- [`game-setup-workflow.md`](game-setup-workflow.md)

---

## Current Bridge Ownership

## `src/path.rs` -> `classic::path`

This file exposes the two path helpers the GUI's game-path dialogs call:

- `resolve_fallout4_exe_name(selected_game_version) -> String`
- `check_restricted_path(path) -> bool`

The rest of `classic-path-core` (game/documents auto-detection, validation, INI
checks) and `classic-resource-core`'s version-labelled backup helpers stay
Rust-only under the consumer-driven bridge rule because no C++ production code
calls them.

## `src/xse.rs` -> `classic::xse`

This file exposes the typed `XseType` enum and the two XSE helpers the GUI calls:

- `xse_get_loader_name(t: XseType) -> String`
- `resolve_xse_log_for_scan(yaml_dir_data, game, selected_game_version, configured_docs_root) -> Result<String>`

The rest of `classic-xse-core` (loader presence checks, PE version detection,
and XSE Folder derivation) stays Rust-only until a C++ frontend calls it. The
former `src/game.rs` (`classic::game`) module was removed in the consumer-driven
bridge trim (#307).

## `src/scangame.rs` -> `classic::scangame`

This file exposes Game Setup Intake, the only scangame capability the GUI calls:

- `run_game_setup_intake_from_user_settings(classic_root, xse_log_path) -> GameSetupIntakeDto`

Game Setup Intake is setup-only. The per-checker ENB, crashgen, BA2, Wrye, INI,
and integrity entry points were removed in the consumer-driven trim (#308)
because no frontend called them; those checks stay Rust-only in
`classic-scangame-core`.

---

## FFI Surface By File

## `classic::path` entry points

### `resolve_fallout4_exe_name(selected_game_version) -> String`

Delegates to `classic_config_core::resolve_game_executable_name(GameId::Fallout4, selected_game_version)`,
which resolves `<info.docs_name>.exe` from the Version Registry and falls back
to `"Fallout4.exe"` when no entry matches.

### `check_restricted_path(path) -> bool`

Forwards to `classic_scanlog_core::is_restricted_path()` (the custom-scan
folder policy moved from `classic-path-core` to scanlog core in the #254
follow-up; the bridge name and `classic::path` namespace are unchanged).

Important boundary:

- this is the custom-scan restriction heuristic owned by `classic-scanlog-core`
- it is substring- and depth-based, not a canonicalized Windows policy check

---

## `classic::xse` entry points

### `XseType` and `xse_get_loader_name(t: XseType) -> String`

Maps the shared `XseType` enum (`F4SE`, `F4SEVR`, `SKSE`, `SKSE64`, `SKSEVR`,
`SFSE`) to `classic_xse_core::XseType::loader_name()`. Unknown sentinel
discriminants default to `F4SE`.

### `resolve_xse_log_for_scan(yaml_dir_data, game, selected_game_version, configured_docs_root) -> Result<String>`

Forwards to `classic_scangame_core::resolve_xse_log_for_scan()` (#283). It
replaced the GUI's own `f4se.log`/`f4sevr.log` probe, so no frontend names XSE
log files.

Current behavior:

- looks for the log only in the XSE Folder that `resolve_xse_folder_for_scan`
  would return, under the selected version's Version Registry XSE log name;
  Fallout 4 VR has its own `f4sevr.log` in the shared `F4SE` folder
- returns the existing log path, or `""` when no XSE Folder resolves or the
  folder or log is missing
- an empty `configured_docs_root` means none (`None`)
- throws `rust::Error` (message `cannot inspect XSE log ...`) when the log
  cannot be inspected for a reason other than absence; the GUI logs it and
  continues without the hint

Bridge narrowing:

- `configured_docs_root = ""` is treated as `None`
- the C++ side gets no reason for missing or unreadable Local.yaml, unknown
  game/version, or documents discovery failure

---

## `classic::scangame` entry points

### `run_game_setup_intake_from_user_settings(classic_root, xse_log_path) -> GameSetupIntakeDto`

This is the sole CXX Game Setup Intake entry point. Rust opens `UserSettings`
read-only, builds `GameSetupIntake` with `from_user_settings(...)`, optionally
adds the XSE-log detection hint, and returns rendered report text, summary
counts, resolved paths, and ordered typed path proposals. Opening and running
intake never creates, migrates, or updates User Settings; returned path
proposals still require caller consent and one later explicit update commit.

---

## Current DTO And Error Pattern

The active game bridge modules use three patterns:

## 1. Primitive and sentinel string / bool returns

- `resolve_fallout4_exe_name` falls back to `"Fallout4.exe"` when no Version
  Registry entry resolves
- `check_restricted_path` returns a plain `bool`
- `resolve_xse_log_for_scan` returns `""` when no log is found, and throws
  `rust::Error` only on operational inspection failures

## 2. Rendered text plus typed setup DTOs

`classic::scangame::run_game_setup_intake_from_user_settings()` returns
Rust-rendered report text, summary counts, the resolved executable, and ordered
typed path proposals for caller review. UTF-8-representable paths cross
exactly; other native paths use the CXX bridge's established lossy string
transport. Returning a proposal does not preview or persist User Settings.

---

## Where The Bridge Narrows The Rust APIs

## `src/path.rs`

- exposes only the two helpers GUI dialogs call (`resolve_fallout4_exe_name`
  and `check_restricted_path`)
- leaves `GamePathFinder`, `DocsPathFinder`, `DocumentsChecker`, and INI
  validation Rust-only (reached indirectly through `GameSetupIntake` and
  `classic-scan-launch`)

## `src/xse.rs`

- exposes typed loader naming and XSE log lookup, leaving loader presence
  probes, PE version extraction, and Address Library validation Rust-only

## `src/scangame.rs`

- exposes Game Setup Intake as the setup-time bridge surface
- exposes no ENB, crashgen, BA2, Wrye, INI, or integrity checker entry points
- does not expose `GameScanOrchestrator` or full mod-scan orchestration through
  CXX

---

## Contributor Debugging Notes

## Path and XSE flow

When game-path dialog behavior or XSE log hints look wrong:

1. verify `resolve_fallout4_exe_name` receives the expected version selection
   token
2. remember `check_restricted_path()` reflects the heuristic
   `classic-scanlog-core` custom-scan restriction rules, including shallow-path
   rejection
3. remember `resolve_xse_log_for_scan()` returns `""` for absence and throws
   `rust::Error` only when inspecting the candidate path fails operationally

## Game Setup Intake flow

When `run_game_setup_intake_from_user_settings()` output looks wrong:

1. check the `status`, `has_errors`, check counts, action count, and proposed
   path updates before reading the rendered report text
2. inspect the typed User Settings Game Setup group and its origins
3. confirm the supplied CLASSIC root selects the intended document
4. debug `classic-scangame-core::game_setup_intake` before adding bridge-side
   setup logic; individual typed checks are intentionally not exported through
   CXX

---

## Contributor Rule Of Thumb

- Keep new exports consumer-driven ([`cxx-bridge-policy.md`](cxx-bridge-policy.md)):
  add a bridge entry point in `src/path.rs`, `src/xse.rs`, or `src/scangame.rs`
  only in the same change as its first production caller in `classic-cli/src`
  or `classic-gui/src`.
- For setup-time intake diagnostics from typed User Settings, start with
  `run_game_setup_intake_from_user_settings()` in `src/scangame.rs`.
- If you need richer Rust behavior than the bridge exposes, change the bridge
  intentionally and document the new boundary in this file and the crate-level
  docs in the same change.
