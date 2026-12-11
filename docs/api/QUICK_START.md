# CLASSIC Quick Start (Contributor)

This quick start reflects the active CLASSIC architecture: **C++ frontends + Rust core**.

## 1) Prerequisites (Windows-focused)

- Visual Studio with C++ Desktop workload (MSVC; optional LLVM clang-cl/lld-link components for clang-cl builds)
- `VCPKG_ROOT` configured (example: `C:\vcpkg`)
- CMake 3.25+
- Ninja
- Rust toolchain (`cargo`)
- PowerShell 7 (`pwsh`)
- Qt 6 (for GUI builds)

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## 2) Clone and bootstrap

```powershell
git clone https://github.com/evildarkarchon/CLASSIC-Fallout4.git
cd CLASSIC-Fallout4
```

If you plan to run CLI integration tests using fixture submodules:

```powershell
git submodule update --init --recursive
```

---

## 3) Build active applications

### Build CLI

```powershell
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Compiler clang-cl
```

### Build GUI

```powershell
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Compiler clang-cl
```

Use these scripts instead of ad-hoc CMake commands so VS environment detection and preset wiring remain consistent. With `-Compiler clang-cl`, the scripts keep the MSVC ABI target while routing Cargo `cc-rs`/`cxx_build` bridge glue through clang-cl too.

---

## 4) Run tests

### C++ tests (preferred path)

```powershell
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test -Compiler clang-cl
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test -Compiler clang-cl
```

CLI integration tests (requires built CLI binary):

```powershell
pwsh -ExecutionPolicy Bypass -File classic-cli/test_cli.ps1
```

### Rust tests and quality checks

```powershell
cargo test --workspace
cargo test --workspace -- --nocapture

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

---

## 5) Rust workspace development

```powershell
cargo build --workspace
cargo build --workspace --release
```

Core domain work belongs under [`business-logic/`](../../business-logic).

If you are translating older instructions that still mention `ClassicLib-rs/...`, use the shared [`workspace migration matrix`](../workspace-migration-matrix.md) instead of guessing the repo-root replacement.

---

## 6) Repository gates

The former Python and Node wrappers and the executable conformance engine are retired ([ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)). The checks CI runs as direct steps are listed in [Repository gates](../development/repository-gates.md); repository tooling is `cargo xtask` (`cargo xtask --help`).

---

## 7) CI mapping

- [`ci.yml`](../../.github/workflows/ci.yml): umbrella workflow running `ci-rust.yml` and `ci-cpp.yml` with a lightweight `ubuntu-latest` summary job (`CI`)
- [`ci-cpp.yml`](../../.github/workflows/ci-cpp.yml): `cxx-bridge-gate` plus C++ CLI/GUI build + test for MSVC and clang-cl. GUI CI uses prebuilt Qt with the `ci-system-qt` presets; local/default GUI presets remain vcpkg-first.
- [`ci-rust.yml`](../../.github/workflows/ci-rust.yml): Rust lint (`user-settings-ownership`, `scan-run-contract`, Clippy), build, test, and `xtask-linux` publish validation

---

## 8) Scope boundary: retired Python

- Retired Python and Node wrappers: removed from the repo ([ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md)); the Python repository tooling was ported to `cargo xtask` and removed
- Retired pure-Python runtime: removed from the repo; docs preserved under [`docs/archive/python-era/`](../archive/python-era)

Do not treat legacy Python runtime paths as the default contributor flow unless the task is explicitly migration/legacy support.

