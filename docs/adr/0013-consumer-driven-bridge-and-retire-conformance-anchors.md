# Consumer-driven CXX bridge, Rust xtask tooling, and retiring conformance anchors

Python and Node bindings stay retired (`archive/python-node-bindings` preserves the last tree that contained them), and business logic stays in Rust (ADR-0002, ADR-0004, ADR-0006, ADR-0007, ADR-0009). With only one native binding surface left, the executable cross-adapter conformance engine is obsolete and deprecated for retirement: Rust-only conformance packs no longer anchor zero-caller Rust crates, modules, or APIs, and may be deleted together with the dead surfaces they cover without keeping a parity harness alive.

The CXX bridge remains strictly consumer-driven. It exposes only what production code in `classic-cli/src` and `classic-gui/src` calls (tests, benchmarks, and conformance runners do not count). An export lands with its first production call site and leaves with its last, with no "coherent API" exception for unused siblings. `cargo xtask cxx-bridge-gate` enforces this with zero waivers, and the never-exposed boundary from ADR-0005 still holds independently of demand.

Repository tooling stays in the repo-root `xtask` Rust crate (`cargo xtask <command>`), linking no CLASSIC product crate at run time so it builds quickly and runs cleanly on Ubuntu publish runners without a Linux build of the core. Publish validators keep mirrored rule tables proven by dev-dependency agreement tests, and publish jobs build `xtask` from scratch with no cache.

## Considered Options

- **Keep the executable conformance engine and every Rust-only scenario pack alive after retiring Python and Node bindings.** We did this in the former ADR-0010, and dropped it because cross-adapter conformance exists to hold multiple binding families to one contract; with Python and Node gone, Rust-only packs became the sole anchor keeping dead crates, caches, and write-only bridge calls alive.
- **Keep the CXX bridge at full core parity for coherence.** Rejected: consumer-driven exports keep the bridge surface small, every export has a live caller, and a missing sibling can be added the day a frontend calls it.
- **Let `xtask` link product crates directly.** Rejected: that would pull Tokio, reqwest, and Windows-gated crates into cold `cargo xtask` runs and force publish workflows onto an unproven Linux build of the core.

## Consequences

This replaces the former ADR-0010 (deleted; Git history keeps it) and deprecates ADR-0008 pending full removal of the conformance engine from the repository. Until that retirement lands, individual Rust-only conformance packs and their runner hooks are retired alongside any dead Rust APIs they anchored rather than blocking cleanup. Ownership decisions in ADR-0002, ADR-0004, ADR-0005, ADR-0006, ADR-0007, and ADR-0009 are unchanged.
