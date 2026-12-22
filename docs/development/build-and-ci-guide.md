# Build, Test, And CI Guide

This guide collects CLASSIC's active local build, test, validation, CI workflow, and platform-portability references. Always-on architecture and repository rules live in [`AGENTS.md`](../../AGENTS.md); CI-enforced static and contract gates live in [`repository-gates.md`](repository-gates.md).

---

## Command Picker

| Touched surface | Local checks to consider | Artifacts or docs to consider |
| --- | --- | --- |
| Rust-only crates | `cargo fmt`, `cargo clippy`, focused `cargo test` (set `$env:ICED_TEST_BACKEND = "tiny-skia"` for full workspace tests) | Affected [`docs/api/`](../api/README.md) pages for public contracts |
| `classic-cli/` or `classic-gui/` | PowerShell wrappers in [Native C++ Wrappers](#native-c-wrappers) | Packaging/install output only when requested |
| `cpp-bindings/classic-cpp-bridge/` or Rust APIs exposed through C++ | `cargo xtask cxx-bridge-gate`, then CLI/GUI wrapper tests for changed consumers | [`docs/api/cxx-bridge-policy.md`](../api/cxx-bridge-policy.md) and affected [`docs/api/`](../api/README.md) pages |
| Repository gates or `xtask/` tooling | `cargo test -p xtask`, plus `cargo xtask cxx-bridge-gate`, `user-settings-ownership`, and `scan-run-contract` | [`repository-gates.md`](repository-gates.md) |
| `CLASSIC Data/databases/` or schema-version behavior | `classic-config-core` schema-version test and YAML publish validator (see [`yaml-update-delivery.md`](../api/yaml-update-delivery.md#local-preflight-validation)) | [`docs/api/yaml-update-delivery.md`](../api/yaml-update-delivery.md) for loader, manifest, or delivery contract changes |
| `CLASSIC Data/app-notification.yaml` or notification publish tooling | Notification source validator, dry-run harness, and publish-tool tests (see [`app-update-notification-delivery.md`](../api/app-update-notification-delivery.md#local-preflight-and-dry-run)) | [`docs/api/app-update-notification-delivery.md`](../api/app-update-notification-delivery.md) and affected update/path/error API docs |
| Linux or cloud validation | Rust-only subsets and source-only gates first | Note any skipped Windows/MSVC-native checks explicitly |

---

## Native C++ Wrappers

Run from the repo root. The wrappers initialize the Visual Studio developer shell, configure CMake/Ninja, and support `-Compiler clang-cl` while keeping the MSVC ABI (also directing Cargo `cc-rs`/`cxx_build` bridge glue compilation to clang-cl). `-Package` implies `-Install` for both wrappers.

The two wrappers do **not** take the same parameters. Passing a parameter the other wrapper lacks fails with `"parameter cannot be found"`:

| Parameter | `classic-cli/build_cli.ps1` | `classic-gui/build_gui.ps1` |
| --- | --- | --- |
| `-Clean`, `-Test`, `-Debug`, `-Install`, `-Package`, `-Compiler` | yes | yes |
| `-TestOnly` | yes | yes |
| `-CTestName`, `-CTestArgs` | yes | yes |
| `-IntegrationTestName` | yes | **no** |
| `-Preset`, `-TestTimeoutSec` | **no** | yes |

### Common invocations

```powershell
# Build (MSVC default or clang-cl with MSVC ABI)
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Compiler clang-cl
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Compiler clang-cl

# Build plus all tests
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test

# Selected tests (CLI supports CTest and integration scenario filters; GUI supports CTest filters only)
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test -CTestName "ThreadPool executes all enqueued tasks"
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test -IntegrationTestName help,version
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test -CTestName classic-gui-test-scan-settings-wiring

# Reuse a completed build in the same checkout without reconfiguring or rebuilding
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test -TestOnly -CTestName "ThreadPool executes all enqueued tasks"
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test -TestOnly -CTestName classic-gui-test-scan-settings-wiring

# Clean rebuild, install, or package
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Clean
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Clean
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Install
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Install
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Package
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Package
```

### Wrapper notes

- Never run C++ tests by invoking test binaries or raw `ctest` directly (`AGENTS.md` rule 9).
- `-TestOnly` verifies the completed build marker's compiler, preset, and Git revision before running the wrapper's selected tests; it skips configure and build. Run a normal build/test through the matching wrapper first.
- Both wrappers run CTest in parallel (`--parallel <ProcessorCount>`) unless `-CTestArgs` explicitly passes `-j`/`--parallel`. `classic-gui` links all 21 Qt Test suites into two runner executables (`classic-gui-unit-tests` and `classic-gui-bridge-tests`) while preserving every individual `classic-gui-test-*` CTest name and per-suite process isolation.
- Native CI (`ci-cpp.yml`) fetches the pinned Corrosion source once in its `corrosion-source` job and reuses that archive via `CLASSIC_CORROSION_SOURCE_DIR` across compiler jobs; ordinary local builds retain FetchContent (`GIT_SHALLOW TRUE`).
- CLI integration scenarios read crash-log fixtures from the tracked `sample_logs/FO4` directory.

---

## Rust Workspace Commands

Common workspace checks from the repo root:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
$env:ICED_TEST_BACKEND = "tiny-skia"
cargo test --workspace
cargo test -p classic-scanlog-core
cargo build --workspace
cargo build --workspace --release
```

Repository tooling lives in the `xtask/` crate (`cargo xtask --help`); its test suite runs with `cargo test -p xtask`. For the direct CI repository gates (`cxx-bridge-gate`, `user-settings-ownership`, `scan-run-contract`, and crate/frontend audits), see [`repository-gates.md`](repository-gates.md) and [`../api/cxx-bridge-policy.md`](../api/cxx-bridge-policy.md).

---

## Data And Notification Publish Preflights

- **YAML Data (`yaml-data-v*`):** see [Local preflight validation](../api/yaml-update-delivery.md#local-preflight-validation) in [`yaml-update-delivery.md`](../api/yaml-update-delivery.md).
- **App Update Notification (`app-notification-v*`):** see [Local preflight and dry run](../api/app-update-notification-delivery.md#local-preflight-and-dry-run) in [`app-update-notification-delivery.md`](../api/app-update-notification-delivery.md).

---

## CI Workflows And Platform Notes

### Primary workflows

| Workflow | Purpose |
| --- | --- |
| [`ci.yml`](../../.github/workflows/ci.yml) | Blocking umbrella: calls `ci-rust.yml` and `ci-cpp.yml` at the same revision, then verifies both succeeded in the lightweight `CI` (`ci-pass`) summary job |
| [`ci-cpp.yml`](../../.github/workflows/ci-cpp.yml) | CXX bridge gate (`cargo xtask cxx-bridge-gate`, orphan exports) plus CLI and GUI build/test pipeline on Windows for both MSVC and clang-cl |
| [`ci-rust.yml`](../../.github/workflows/ci-rust.yml) | Rust lint (including `cargo xtask user-settings-ownership`, `cargo xtask scan-run-contract`, and Clippy), build, test, and `xtask-linux` publish validation |
| [`publish-yaml-data.yml`](../../.github/workflows/publish-yaml-data.yml) | Maintainer YAML-data release workflow for pushed `yaml-data-v*` tags |
| [`publish-app-notification.yml`](../../.github/workflows/publish-app-notification.yml) | Maintainer app-update notification workflow for pushed `app-notification-v*` tags |

### Platform constraints

- `classic-cli/` and `classic-gui/` are Windows-focused native surfaces and require an MSVC-compatible toolchain.
- The CXX bridge gate (`cargo xtask cxx-bridge-gate`), YAML publish validator (`cargo xtask yaml-data validate`), and app-notification validator/dry-run (`cargo xtask app-notification validate | dry-run`) are source-only and do not require MSVC.
- Some Rust workspace paths pull Windows-oriented dependencies through archive/DirectX-related crates; on Linux or generic cloud runners, prefer focused Rust subsets plus source-only gates unless full portability is the point of the task.
