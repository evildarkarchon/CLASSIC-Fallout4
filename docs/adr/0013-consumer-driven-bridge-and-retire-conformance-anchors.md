# Consumer-driven CXX bridge, Rust xtask tooling, and retiring conformance anchors

Python and Node bindings stay retired (`archive/python-node-bindings` preserves the last tree that contained them), and business logic stays in Rust (ADR-0002, ADR-0004, ADR-0006, ADR-0007, ADR-0009). With only the native CXX bridge left serving `classic-cli` and `classic-gui`, the executable cross-adapter conformance engine (`cargo xtask conformance`, `tests/conformance/`, its Rust, CXX, and frontend receipt runners, and its CI verdict plumbing) and ADR-0008 are now fully retired and deleted from the repository. Behavioral coverage lives directly in standalone Cargo, Catch2, and QTest suites rather than a cross-adapter parity harness, and zero-caller Rust crates, modules, or APIs are no longer anchored by conformance packs.

The CXX bridge remains strictly consumer-driven. It exposes only what production code in `classic-cli/src` and `classic-gui/src` calls (tests and benchmarks do not count). An export lands with its first production call site and leaves with its last, with no "coherent API" exception for unused siblings. `cargo xtask cxx-bridge-gate` enforces this with zero waivers, and the never-exposed boundary from ADR-0005 still holds independently of demand.

Repository tooling stays in the repo-root `xtask` Rust crate (`cargo xtask <command>`), linking no CLASSIC product crate at run time so it builds quickly and runs cleanly on Ubuntu publish runners without a Linux build of the core. Publish validators keep mirrored rule tables proven by dev-dependency agreement tests, and publish jobs build `xtask` from scratch with no cache.

## Considered Options

- **Keep the executable conformance engine and every Rust-only scenario pack alive after retiring Python and Node bindings.** We did this in the former ADR-0010, and dropped it because cross-adapter conformance existed to hold multiple language runtimes to one contract; with Python and Node gone, Rust-only packs became the sole anchor keeping dead crates, caches, and write-only bridge calls alive.
- **Keep the CXX bridge at full core parity for coherence.** Rejected: consumer-driven exports keep the bridge surface small, every export has a live caller, and a missing sibling can be added the day a frontend calls it.
- **Let `xtask` link product crates directly.** Rejected: that would pull Tokio, reqwest, and Windows-gated crates into cold `cargo xtask` runs and force publish workflows onto an unproven Linux build of the core.

## Consequences

This replaces the former ADR-0010 (deleted; Git history keeps it) and completes the full retirement and deletion of ADR-0008 and the executable conformance engine (`cargo xtask conformance`, scenario packs, conformance runners, and `ci-binding-compliance.yml`, replaced by `.github/workflows/ci.yml`). Surviving repository gates (`cargo xtask cxx-bridge-gate`, `cargo xtask user-settings-ownership`, and `cargo xtask scan-run-contract`) run directly in `ci-rust.yml` and `ci-cpp.yml`. Ownership decisions in ADR-0002, ADR-0004, ADR-0005, ADR-0006, ADR-0007, and ADR-0009 are unchanged.
