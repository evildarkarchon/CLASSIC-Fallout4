# Repository gates

This page lists the repository checks that CI runs as direct, blocking steps.
The executable cross-adapter conformance engine and the Python and Node
bindings are retired (ADR-0013, in [`docs/adr/`](../adr/)). Every gate is a
Rust command: a `cargo xtask` subcommand, a crate-local cargo test, a native
C++ test audit, or clippy. The blocking umbrella workflow
[`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) invokes
`ci-rust.yml` and `ci-cpp.yml` at the same revision and verifies both
succeeded in its lightweight `CI` (`ci-pass`) summary job.

## Direct gates

| Check | Command (repo root) | CI step |
| --- | --- | --- |
| CXX bridge has no orphan exports | `cargo xtask cxx-bridge-gate` | `ci-cpp.yml`, job `cxx-bridge-gate` (`windows-latest`), step "Check for orphan CXX bridge exports" |
| User Settings exclusive ownership | `cargo xtask user-settings-ownership` | `ci-rust.yml`, job `lint`, step "Check User Settings exclusive ownership" |
| Crash Log Scan Run contract variants | `cargo xtask scan-run-contract` | `ci-rust.yml`, job `lint`, step "Validate Crash Log Scan Run variant coverage" |
| Opaque CXX map reachability | `cargo test -p classic-cpp-bridge --test opaque_map_read_only` | `ci-rust.yml`, job `test`, through `cargo test --workspace --release` |
| Bundled YAML Data schema version | `cargo test -p classic-config-core --lib client_schemas` | `ci-rust.yml`, job `test`, through `cargo test --workspace --release` |
| Single Tokio runtime | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | `ci-rust.yml`, job `lint`, step "Run clippy" |
| YAML Data publishes cleanly | `cargo xtask yaml-data validate --databases-dir "CLASSIC Data/databases" --schema-ranges "CLASSIC Data/databases/client-schema-ranges.yaml"` | `ci-rust.yml`, job `xtask-linux` (`ubuntu-latest`), step "Validate YAML Data" |
| App-notification source publishes cleanly | `cargo xtask app-notification validate --source "CLASSIC Data/app-notification.yaml"`, then `cargo xtask app-notification dry-run --workflow-tag app-notification-v0.0.0` | `ci-rust.yml`, job `xtask-linux` (`ubuntu-latest`), steps "Validate app-notification source" and "Dry-run app-notification publish" |
| A valid cached Documents path wins over platform discovery | `cargo test -p classic-scangame-core --lib path_discovery::docs_path` | `ci-rust.yml`, job `test`, through `cargo test --workspace --release` (the two tests are Windows-only; the job runs on `windows-latest`) |
| Frontends write no core-owned scan-run phrase or Display Label table (TUI) | `cargo test -p classic-tui --test shared_runtime_audit` | `ci-rust.yml`, job `test`, through `cargo test --workspace --release` |
| Frontends write no core-owned scan-run phrase or Display Label table (Iced GUI) | `cargo test -p classic-iced --test shared_runtime_audit` | `ci-rust.yml`, job `test`, through `cargo test --workspace --release` |
| Frontends write no core-owned scan-run phrase or Display Label table (CLI) | `classic-cli/build_cli.ps1 -Test` (the `[display-label][audit]` cases in `classic-cli-tests`) | `ci-cpp.yml`, job `cli-tests` (both compilers), step "Build and test CLI" |
| Frontends write no core-owned scan-run phrase or Display Label table (GUI) | `classic-gui/build_gui.ps1 -Test -CTestName classic-gui-test-display-label-audit` | `ci-cpp.yml`, job `gui-tests` (both compilers), step "Build and test GUI" |

The CXX bridge gate enforces the consumer-driven bridge: every bridge function
has a production caller in `classic-cli/src` or `classic-gui/src`, and every
exported type is reached by a surviving function. A finding names the orphan
export, for example `orphan-export: function classic::<module>::<name> has no
caller in classic-cli/src or classic-gui/src`. It is source-only, so its job has
no `needs:` and runs in parallel with `cli-tests` and `gui-tests`; the build
wrappers do not call it. Missing exports are caught by the CLI and GUI
production builds instead. Rules and matcher details:
[`cxx-bridge-policy.md`](../api/cxx-bridge-policy.md#gate).

The User Settings ownership gate keeps User Settings with one Rust owner,
`classic-user-settings-core`. It audits production `.rs`, `.cpp`, `.h` and
`.hpp` files under `foundation`, `business-logic`, `cpp-bindings`,
`classic-cli`, `classic-gui` and `ui-applications`, skipping test, build and
dependency directories and `*_tests.rs` files. It fails on a raw
`CLASSIC_Settings` key outside the owner, on a returning `ClassicConfig`,
`PathConfig` or generic YAML `Settings` variant, and on runtime reads of the
`default_settings` compatibility mirror outside its generator. Comments are
ignored and string literals are audited. `cargo xtask user-settings-ownership
--help` lists the rules.

The scan-run contract gate reads
`tests/fixtures/crash_log_scan_run/manifest.json` and reports every finding in
one run. The manifest's `contractVariants` must match the Rust enums it names
(parsed with `syn`), the Reset To Default and failure fixtures must be
complete, and no `forbiddenExports` symbol (the ADR-0005 never-exposed
boundary) may appear in its source file.

The cached Documents path test pins the installation-discovery source boundary
(#297): `DocsPathFinder::find_docs_path` returns a valid cached path before it
runs the non-injectable platform discovery, and falls back to discovery when
the cached path is invalid.
`valid_cached_docs_path_wins_over_a_discoverable_platform_path` and
`invalid_cached_docs_path_falls_back_to_platform_discovery` in
`business-logic/classic-scangame-core/src/path_discovery/docs_path_tests.rs` are Windows-only,
because the registry Documents folder is the one discovery result every host
is guaranteed to have.

The core-owned phrase audits keep Crash Log Scan Run prose and Display Labels
with the Rust crates that own them. Each frontend has one source audit:
`ui-applications/classic-tui/tests/shared_runtime_audit.rs`,
`ui-applications/classic-iced/tests/shared_runtime_audit.rs`,
`classic-cli/tests/test_display_label_audit.cpp` and
`classic-gui/tests/test_display_label_audit.cpp`. All four read the one shared
deny-list, `business-logic/classic-scan-presentation/core-owned-phrases.txt`,
and fail when a frontend source string literal contains a listed phrase, when a
frontend turns an audited enum into its own naming table, or when the audit's
declared source list falls behind the directory it covers. The TUI and Iced GUI
audits also pin the single shared Tokio runtime for their workflows (with the
Iced audit additionally verifying `Cargo.toml` omits `iced/tokio` and
`iced/thread-pool`).

## Tools that are not gates

| Tool | Command (repo root) | CI step |
| --- | --- | --- |
| Criterion post-processing (tail percentiles, old baseline cleanup) | `cargo xtask bench percentiles`, `cargo xtask bench cleanup [--keep <n>] [--execute]` | None. It is a local benchmarking aid with no CI home; no workflow runs it |

`cargo xtask bench` post-processes local Criterion output and never fails a
build on a performance result. Usage is in
[`profiling_workflow.md`](profiling_workflow.md).
