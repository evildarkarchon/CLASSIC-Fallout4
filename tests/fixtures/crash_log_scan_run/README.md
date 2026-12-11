# Crash Log Scan Run shared fixture

This immutable corpus is copied into a temporary directory by Rust and C++
tests. `manifest.json` owns the normalized Standard and Targeted
expectations, the source-checked contract-variant inventory, and the
`forbiddenExports` (ADR-0005 never-exposed boundary) checks validated by
`cargo xtask scan-run-contract`.

The Installed YAML Data fixture also owns the malformed Local Ignore recovery
corpus. Its Reset To Default expectations cover retained Main/game selection,
single-use continuation resume, typed conflict, operational failures,
pre-reset and post-critical-section cancellation, byte-exact backup bytes, reset
diagnostics, and byte-identical Autoscan Report content across Rust and C++.

The failure fixtures also cover deterministic public failure seams:
request validation, Standard discovery, Installed YAML Data intake, Autoscan
Report persistence, Unsolved Logs finalization, and FormID database access
(`unreadable-formid-database.db` is installed as the Main FormID database while
FormID values are requested), as well as `no_crash_logs_found`, `setup_failed`,
and moving `unsolved-crash.log` (header-only, no stack trace) to a custom
Unsolved Logs folder. FormID lookup failures during analysis fall back to
disabled lookup by contract, so they never produce an analysis-stage failure;
their byte-exact report evidence lives in `tests/fixtures/autoscan_report_goldens/`.

`malformed-local-ignore.yaml` is the malformed Local Ignore input fixture used
by recovery tests to verify paused results, post-pause conflict detection, and
single-use continuation replay rejection.

Tests compare paths relative to their temporary root and ignore processing
timings and exact concurrent event interleavings. They compare discovery,
effective concurrency, discovery-order terminal outcomes, structured failures,
and durable artifact existence. Targeted runs additionally assert that no
`Unsolved Logs` directory is created.
