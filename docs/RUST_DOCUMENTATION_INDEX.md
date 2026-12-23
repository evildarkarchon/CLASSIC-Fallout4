# CLASSIC Rust Documentation Index

This index tracks Rust-centric documentation for the **active** CLASSIC architecture: C++ frontends + Rust core.

## Architecture Context

- Active frontends: [`classic-cli/`](../classic-cli), [`classic-gui/`](../classic-gui)
- Active workspace shell: repo root (`../Cargo.toml`, `../Cargo.lock`, `../.cargo/config.toml`)
- Active shared/runtime crates: [`foundation/`](../foundation)
- Active core: [`business-logic/`](../business-logic)
- Active bridge to native frontends: [`cpp-bindings/classic-cpp-bridge/`](../cpp-bindings/classic-cpp-bridge)
- Retired Python and Node bindings: removed from the repo (ADR-0013, in [`docs/adr/`](adr/))
- Active Rust TUI app: [`ui-applications/classic-tui/`](../ui-applications/classic-tui)
- Retired pure-Python runtime: removed from the repo; docs preserved under [`docs/archive/python-era/`](archive/python-era)

For contributor policy and canonical command expectations, see [`AGENTS.md`](../AGENTS.md).
For old-to-new workspace translations, see the [Workspace Migration Matrix](workspace-migration-matrix.md).

---

## Start Here

1. [`docs/architecture/ARCHITECTURE_OVERVIEW.md`](architecture/ARCHITECTURE_OVERVIEW.md) — current system architecture and runtime boundaries
2. [`docs/api/README.md`](api/README.md) — contributor-facing Rust API docs index for core crates
3. [`docs/api/QUICK_START.md`](api/QUICK_START.md) — practical setup/build/test flow
4. [`docs/development/RUST_INTEGRATION_GUIDE.md`](development/RUST_INTEGRATION_GUIDE.md) — integration surfaces and extension patterns
5. [`docs/testing/TESTING_GUIDE_INDEX.md`](testing/TESTING_GUIDE_INDEX.md) — testing matrix and CI alignment
6. [`docs/workspace-migration-matrix.md`](workspace-migration-matrix.md) — legacy `ClassicLib-rs/...` to repo-root workflow map

---

## Contributor API Guides

- [`docs/api/README.md`](api/README.md) — ordered index for contributor-facing crate guides
- [`docs/api/classic-shared-core.md`](api/classic-shared-core.md) — stateless foundation: single shared Tokio runtime (`get_runtime()`), `GameId`, minimal path primitives and OS cache root (`path_core`), and stateless in-memory YAML helpers (`yaml`) ([ADR-0028](adr/0028-slim-stateless-classic-shared-core.md))
- [`docs/api/classic-user-settings-core.md`](api/classic-user-settings-core.md) — typed, preservation-aware User Settings discovery, cohesive Update/Crash Log Scan/Game Setup/Frontend State groups, reversible migration plans, verified migration backups/restores, and non-persisting update previews
- [`docs/api/classic-version-registry-core.md`](api/classic-version-registry-core.md) — snapshot-scoped Version Registry, canonical game/mode and executable-name resolution, 3-/4-part header parsing, and Crashgen floor/exception evaluation (ADR-0023)
- [`docs/api/classic-web-core.md`](api/classic-web-core.md) — zero-internal-dependency curated Fallout 4 articles and `url::Url`-backed safe-link validation/classification ([ADR-0029](adr/0029-collapse-web-and-message-core-seams.md))
- [`docs/api/classic-update-core.md`](api/classic-update-core.md) — async GitHub release/update-check client and DTO layer
- [`docs/api/classic-config-core.md`](api/classic-config-core.md) — synchronous single-pass strict `&Yaml` Main/Game/Ignore YAML Data loading, the absorbed crashgen rule model, and Installation Root lookup ([ADR-0030](adr/0030-single-pass-yaml-data-parsing.md))
- [`docs/api/classic-path-core.md`](api/classic-path-core.md) — game-path, documents-path, custom-scan/settings validation, and cache-directory helpers
- [`docs/api/classic-xse-core.md`](api/classic-xse-core.md) — XSE loader/version detection helpers used by setup checks and the CXX bridge
- [`docs/api/game-setup-workflow.md`](api/game-setup-workflow.md) — cross-crate setup/install validation flow across path, XSE, scangame, and version registry crates
- [`docs/api/formid-settings-boundary.md`](api/formid-settings-boundary.md) — current split between config serialization and scan-time FormID DB path loading
- [`docs/api/classic-file-io-core.md`](api/classic-file-io-core.md) — shared file I/O, directory walking, hashing, and log helpers
- [`docs/api/classic-resource-core.md`](api/classic-resource-core.md) — lightweight resource classification, enumeration, and per-file validation helpers, plus game-target DDS rules and the version-labelled backup
- [`docs/api/classic-database-core.md`](api/classic-database-core.md) — strict `FormIdValueLookup` facade over the immutable, run-scoped async `SqliteEngine` ([ADR-0015](adr/0015-formid-value-lookup-owns-database-pool.md), [ADR-0032](adr/0032-deepen-formid-value-lookup-sqlite-engine.md))
- [`docs/api/formid-sqlite-conventions.md`](api/formid-sqlite-conventions.md) — current FormID fixture/schema/path conventions from source and tests
- [`docs/api/classic-scangame-core.md`](api/classic-scangame-core.md) — game-installation, archive, loose-file, and setup validation workflows
- [`docs/api/classic-cpp-bridge-game-entrypoints.md`](api/classic-cpp-bridge-game-entrypoints.md) — active C++ bridge entry points for path, XSE, and scangame workflows
- [`docs/api/classic-cpp-bridge-data-entrypoints.md`](api/classic-cpp-bridge-data-entrypoints.md) — active C++ bridge entry points for config, file I/O, database, and scanlog workflows
- [`docs/api/classic-cpp-bridge-scan-progress-callback.md`](api/classic-cpp-bridge-scan-progress-callback.md) — current `classic::scanner` batch progress callback contract and bridge-local event ordering
- [`docs/api/classic-gui-scan-progress-consumer.md`](api/classic-gui-scan-progress-consumer.md) — how the active Qt frontend consumes batch scan progress into visible progress and status state
- [`docs/api/classic-gui-scan-result-ordering.md`](api/classic-gui-scan-result-ordering.md) — how the active Qt frontend correlates completion-order batch results back to original rows with `input_index`
- [`docs/api/cxx-bridge-policy.md`](api/cxx-bridge-policy.md) — consumer-driven CXX bridge policy, gate rules, and Rust-crate to bridge module map
- [`docs/api/classic-scanlog-core.md`](api/classic-scanlog-core.md) — snapshot-backed Crash Log Scan Runs, private discovery/Simplified Logs/single-buffer report assembly, Focused Semantic Analyzers, Autoscan Report Catalog, custom-scan policy, and Papyrus Monitor ([ADR-0031](adr/0031-collapse-scanlog-discovery-and-scan-run-middlemen.md))

---

## Rust Workspace Documentation

### Core architecture and implementation

- [`docs/development/rust_workspace_architecture.md`](development/rust_workspace_architecture.md)
- [`docs/rust/rust_architecture.md`](rust/rust_architecture.md)
- [`docs/rust/rust_modules_detailed.md`](rust/rust_modules_detailed.md)
- [`docs/rust/rust_parser_module.md`](rust/rust_parser_module.md)

### Runtime and async model

- [`docs/development/async_development_guide.md`](development/async_development_guide.md)
- [`docs/rust/rust_async_pattern.md`](rust/rust_async_pattern.md)

### Development and troubleshooting

- [`docs/rust/development_with_rust.md`](rust/development_with_rust.md)
- [`docs/development/RUST_INTEGRATION_GUIDE.md`](development/RUST_INTEGRATION_GUIDE.md)

### Performance and benchmarking

- [`docs/archive/python-era/performance_monitoring.md`](archive/python-era/performance_monitoring.md) (archived; written for the retired Python-facing acceleration model)
- [`docs/performance/rust_db_benchmark_baseline.md`](performance/rust_db_benchmark_baseline.md)
- [`docs/archive/performance_optimization_complete.md`](archive/performance_optimization_complete.md) (archived historical report)

---

## Canonical Build/Test Commands (Rust)

```powershell
cargo build --workspace
cargo build --workspace --release

cargo test --workspace
cargo test --workspace -- --nocapture

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

Need legacy path or artifact translations as well? Start with the [Workspace Migration Matrix](workspace-migration-matrix.md).

---

## CI Mapping

- Blocking umbrella workflow: [`ci.yml`](../.github/workflows/ci.yml)
- Rust quality/build/test pipeline: [`ci-rust.yml`](../.github/workflows/ci-rust.yml)
- C++ frontend build/test pipeline that consumes Rust artifacts: [`ci-cpp.yml`](../.github/workflows/ci-cpp.yml)

---

## Historical/Transition Note

Older documents may still discuss hybrid Python-runtime execution or fallback-heavy flows. Treat those as historical unless they are explicitly aligned with:

1. Current active architecture (`classic-cli` + `classic-gui` + repo-root Rust workspace layers)
2. The C++ bridge (`cpp-bindings/classic-cpp-bridge`); the Python and Node bindings are retired (ADR-0013)
3. Retired pure-Python runtime scope (see `docs/archive/python-era/`)

> Migration note: a historical `ClassicLib-rs/...` mention is not live workspace guidance; translate it through the [Workspace Migration Matrix](workspace-migration-matrix.md).

