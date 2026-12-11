# Rust Integration Guide

This guide describes how Rust integrates into the current CLASSIC codebase, where **C++ frontends consume Rust core services**.

## 1. Integration Model (Current)

### Active runtime architecture

- Native C++ CLI: [`classic-cli/`](../../classic-cli)
- Native C++ GUI: [`classic-gui/`](../../classic-gui)
- Rust core/business logic: [`business-logic/`](../../business-logic) and [`foundation/`](../../foundation)
- C++ ↔ Rust bridge crate: [`cpp-bindings/classic-cpp-bridge/`](../../cpp-bindings/classic-cpp-bridge)

### Retired language bindings

The Python and Node bindings retired under ADR-0013 (in [`docs/adr/`](../adr/)); the consumer-driven CXX bridge is the only native integration layer.

### Deprecated runtime scope

The legacy Python runtime and orchestration layer has been removed from the repo; its documentation is preserved under [`docs/archive/python-era/`](../archive/python-era).

---

## 2. Rust Workspace Layers

### Layer 1: Foundation

- Path: [`foundation/`](../../foundation)
- Purpose: shared runtime, common utilities, shared error/infra primitives

### Layer 2: Business logic (`*-core` crates)

- Path: [`business-logic/`](../../business-logic)
- Purpose: pure Rust domain logic; no CXX bridge or FFI coupling in core crates

### Layer 3: CXX bridge

- C++ bridge: [`cpp-bindings/classic-cpp-bridge/`](../../cpp-bindings/classic-cpp-bridge)

---

## 3. Key Integration Rules

1. **ONE RUNTIME RULE**
   - Use shared runtime facilities from Rust core/foundation.
   - Do not create independent Tokio runtime islands.

2. **Layer separation**
   - Keep business/domain behavior in `*-core` crates.
   - Keep FFI marshaling concerns in the CXX bridge crate.

3. **Native apps consume bridge APIs, not ad-hoc FFI**
   - Route C++ integration through [`classic-cpp-bridge`](../../cpp-bindings/classic-cpp-bridge).

4. **Python scope distinction**
   - Retired: the Python and Node bindings (ADR-0013)
   - Removed: the Python app runtime entrypoints/orchestration (docs under [`docs/archive/python-era/`](../archive/python-era))

---

## 4. Canonical Build and Test Commands

### C++ build/test (recommended wrappers)

```powershell
pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1

pwsh -ExecutionPolicy Bypass -File classic-cli/build_cli.ps1 -Test
pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test
```

### Rust build/test/lint

```powershell
cargo build --workspace
cargo build --workspace --release

cargo test --workspace
cargo test --workspace -- --nocapture

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## 5. CI Contract

- [`ci.yml`](../../.github/workflows/ci.yml): blocking umbrella calling `ci-rust.yml` and `ci-cpp.yml` with a lightweight `CI` summary job (`ci-pass`)
- [`ci-cpp.yml`](../../.github/workflows/ci-cpp.yml): CXX bridge gate plus C++ apps + CTest pipeline for MSVC and clang-cl
- [`ci-rust.yml`](../../.github/workflows/ci-rust.yml): rustfmt, clippy, repository gates, build, tests, and `xtask-linux` publish validation

When changing build/test instructions in docs, ensure this guide remains consistent with these workflows and [`AGENTS.md`](../../AGENTS.md).

---

## 6. Typical Contributor Workflows

### A) C++ frontend change

1. Modify files in [`classic-cli/`](../../classic-cli) and/or [`classic-gui/`](../../classic-gui)
2. Build using wrapper scripts
3. Run script-driven CTest via `-Test`

### B) Rust core change

1. Modify crates in [`business-logic/`](../../business-logic)
2. Run Rust format/lint/tests
3. Rebuild C++ frontend if bridge-exposed behavior changed

### C) Bridge/API surface change

1. Update Rust core + [`classic-cpp-bridge`](../../cpp-bindings/classic-cpp-bridge)
2. Update C++ call sites as needed
3. Run C++ and Rust checks

## 7. Transition Note

Historical docs may still describe Python runtime orchestration as the default app path. Treat those references as archival context unless they explicitly target migration/legacy support work.

