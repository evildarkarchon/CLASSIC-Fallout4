# CLASSIC (Crash Log Auto Scanner & Setup Integrity Checker)

## Overview

CLASSIC analyzes crash logs and game/mod setups for Bethesda titles (currently Fallout 4, with Skyrim support in progress). It provides detailed diagnostics and remediation guidance across hundreds of automated checks.

As of the current codebase, CLASSIC is a **native C++ + Rust application**:

- **GUI:** `classic-gui/` (Qt 6, C++)
- **Rust Iced GUI:** `ui-applications/classic-iced/` (pure-Rust Iced desktop GUI)
- **CLI:** `classic-cli/` (C++)
- **Rust workspace shell:** repository root (`Cargo.toml`, `Cargo.lock`, `.cargo/config.toml`)
- **Shared/runtime crates:** `foundation/`
- **Business logic crates:** `business-logic/`
- **C++ ↔ Rust bridge:** `cpp-bindings/classic-cpp-bridge/`
- **Rust TUI app:** `ui-applications/classic-tui/`
- **Repository tooling:** `xtask/` (`cargo xtask <command>`)

Rust owns typed, preservation-aware User Settings, including widget-independent frontend preferences, GUI geometry, a canonical TUI remembered-state namespace (`UI.tui`), and an Iced desktop remembered-state namespace (`UI.iced`). Game Setup Intake can be prepared from an already-opened typed settings group, while discovered paths remain caller-reviewed proposals and are never persisted by intake itself.

See the [Workspace Migration Matrix](docs/workspace-migration-matrix.md) for old-to-new command, path, and artifact translations.

The Python and Node bindings and the executable conformance engine are retired (ADR-0013, in [`docs/adr/`](docs/adr/)). Behavioral coverage lives in standalone Cargo, Catch2, and QTest suites; [Repository gates](docs/development/repository-gates.md) lists the static and contract checks CI runs directly (`cargo xtask cxx-bridge-gate`, `cargo xtask user-settings-ownership`, and `cargo xtask scan-run-contract`).

For older historical context, see [CLASSIC - Readme.pdf](CLASSIC%20-%20Readme.pdf).

Nexus Mods: <https://www.nexusmods.com/fallout4/mods/56255>

---

## Requirements

### Fallout 4

[*Detailed Buffout 4 installation instructions*](https://www.nexusmods.com/fallout4/articles/3115)

- [Fallout 4 Script Extender](https://www.nexusmods.com/fallout4/mods/42147?tab=files)
- [Address Library for F4SE Plugins](https://www.nexusmods.com/fallout4/mods/47327?tab=files)
- [Buffout 4 NG](https://www.nexusmods.com/fallout4/mods/64880?tab=files) (OG/NG/VR), [Buffout 4](https://www.nexusmods.com/fallout4/mods/47359) (OG), or [Addictol](https://www.nexusmods.com/fallout4/mods/84214) (OG/NG/AE)
- [BSArch](https://www.nexusmods.com/newvegas/mods/64745?tab=files) (required for some file scan workflows)

### Skyrim (work in progress)

- [Skyrim Script Extender](https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files)
- [Address Library for SKSE Plugins](https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files)
- [Crash Logger SSE AE VR - PDB support](https://www.nexusmods.com/skyrimspecialedition/mods/59818?tab=files)
- [BSArch](https://www.nexusmods.com/newvegas/mods/64745?tab=files)

---

## Installation

### Option 1 (Recommended): Download prebuilt release

1. Open the [latest release](https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/latest)
2. Download the `.7z` archive from **Assets**
3. Extract with [7-Zip](https://www.7-zip.org/)
4. Run:
   - `CLASSIC.exe` for GUI
   - `classic-cli.exe` for CLI

Release bundles include `CLASSIC Data/` and required runtime files.

### Option 2: Build from source (Windows)

#### Prerequisites

- Visual Studio with C++ Desktop workload (MSVC toolchain; optional LLVM clang-cl/lld-link components for clang-cl builds)
- [vcpkg](https://vcpkg.io/)
- `VCPKG_ROOT` environment variable configured (example: `C:\vcpkg`)
- Rust toolchain (`cargo`)
- CMake 3.25+
- Ninja
- Qt 6 (for GUI, installed with vcpkg)

#### Build CLI

```powershell
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Compiler clang-cl
```

The clang-cl option keeps the MSVC ABI target but also directs Cargo `cc-rs`/`cxx_build` bridge glue compilation to use clang-cl instead of the default `cl.exe`.

#### Build GUI

```powershell
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Compiler clang-cl
```

#### Build with tests

```powershell
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test -Compiler clang-cl
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test -Compiler clang-cl

# Selected C++ tests through the wrappers
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test -CTestName "ThreadPool executes all enqueued tasks"
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test -IntegrationTestName help,version
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test -CTestName classic-gui-test-scan-settings-wiring
```

CLI integration tests use crash-log fixtures from `sample_logs/FO4` (git submodule). Initialize submodules before running tests:

```powershell
git submodule update --init --recursive
```

---

## Development quick reference

### Rust workspace (repo root)

```powershell
cargo build --workspace
$env:ICED_TEST_BACKEND = "tiny-skia"
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

### Repository gates quick reference

```powershell
# From repo root
cargo xtask cxx-bridge-gate
cargo xtask user-settings-ownership
cargo xtask scan-run-contract
```

See [Repository gates](docs/development/repository-gates.md) for where each command runs in CI.

Need the full old-to-new mapping? Start with the [Workspace Migration Matrix](docs/workspace-migration-matrix.md).

### C++ apps

```powershell
# CLI
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Compiler clang-cl

# GUI
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Compiler clang-cl
```

Use the build scripts instead of raw CMake commands, raw `ctest`, or direct test executable launches so VS Dev Shell and C++ test environment setup stay correct.
When `-Compiler clang-cl` is selected, the scripts also pass clang-cl to Cargo `cc-rs` build scripts for the CXX bridge glue.

---

## CI

GitHub Actions workflows:

- `ci.yml` - Blocking umbrella workflow calling `ci-rust.yml` and `ci-cpp.yml` at the same revision with a lightweight `CI` summary job (`ci-pass`)
- `ci-cpp.yml` - CXX bridge gate (`cargo xtask cxx-bridge-gate`) plus C++ CLI/GUI build and test pipeline on `windows-latest` for MSVC and clang-cl
- `ci-rust.yml` - Rust format/lint (including `cargo xtask user-settings-ownership` and `cargo xtask scan-run-contract`), build, test, and `xtask-linux` publish validation
- `publish-yaml-data.yml` - YAML Data (`yaml-data-v*`) publish workflow
- `publish-app-notification.yml` - App-update notification (`app-notification-v*`) publish workflow

The checks CI runs as direct steps are listed in [Repository gates](docs/development/repository-gates.md).

---

## Repository layout

- `classic-cli/` — C++ command-line scanner
- `classic-gui/` — C++ Qt 6 desktop GUI
- `foundation/` — shared runtime and support crates
- `business-logic/` — Rust business logic crates
- `cpp-bindings/classic-cpp-bridge/` — C++ bridge into Rust
- `ui-applications/classic-tui/` — Rust TUI app
- `ui-applications/classic-iced/` — Rust Iced desktop GUI app
- `xtask/` — Rust repository tooling, run as `cargo xtask <command>`
- `CLASSIC Data/` — runtime data, databases, help, graphics

---

## Contributing

1. Keep C++ changes in `classic-cli/` or `classic-gui/` focused and testable.
2. Keep core logic in Rust crates under `business-logic/`.
3. Run relevant C++/Rust checks before opening a PR.
4. Keep docs aligned with architecture changes (especially this README and `AGENTS.md`).

> Migration note: older docs may still mention `ClassicLib-rs/...`; treat those as historical only and use the [Workspace Migration Matrix](docs/workspace-migration-matrix.md) for the live repo-root contract.
