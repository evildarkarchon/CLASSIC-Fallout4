# FormID SQLite Schema And Path Conventions

Contributor-facing notes for creating, loading, and debugging FormID SQLite databases in current CLASSIC source.

This page is narrower than the full crate guides in [`classic-database-core.md`](classic-database-core.md), [`classic-config-core.md`](classic-config-core.md), and [`classic-scanlog-core.md`](classic-scanlog-core.md). It focuses on the concrete schema, path, and lookup assumptions contributors need when building fixtures or tracing missing FormID descriptions. For the separate settings-shape boundary between config serialization and scan startup, see [`formid-settings-boundary.md`](formid-settings-boundary.md).

Reference: [`AGENTS.md`](../../AGENTS.md), [ADR-0015](../adr/0015-formid-value-lookup-owns-database-pool.md).

---

## Purpose And Scope

Use this page when you need to:

- create SQLite fixtures for `classic-database-core` or downstream scanlog tests
- understand which table and columns current Rust code expects
- trace how multiple FormID database files are assembled at scan startup
- debug why a `(formid, plugin)` lookup did or did not resolve

This page documents behavior visible in active source today. Where the repo only implies behavior, the text calls that out as implementation-defined rather than a stable contract.

---

## Current SQLite Lookup Shape

`classic-database-core` does not ship migrations or a schema builder, but its source and tests make the current lookup shape clear.

Expected table shape:

- table name: caller-provided game table such as `Fallout4` or `Skyrim` (matched case-insensitively in `sqlite_schema` when each pool opens)
- required columns: `formid`, `plugin`, `entry`
- current query code reads all three columns as `String`

The test fixture shape used in both crate-local and integration tests is:

```sql
CREATE TABLE IF NOT EXISTS Fallout4 (
    formid TEXT NOT NULL,
    plugin TEXT NOT NULL,
    entry TEXT NOT NULL,
    PRIMARY KEY (formid, plugin)
)
```

Source-backed notes:

- `FormIdValueLookup::lookup()` issues `SELECT entry FROM {table} WHERE formid=? AND plugin=?`, then retries with `COLLATE nocase` on `plugin`
- `FormIdValueLookup::lookup_batch()` issues repeated `SELECT formid, plugin, entry FROM {table} WHERE formid=? AND plugin=?` clauses joined by `UNION ALL` (using stable bucket padding), then runs the same `COLLATE nocase` fallback for unresolved pairs
- current code is optimized around `(formid, plugin)` lookups; the composite primary key used in tests matches that access pattern
- all SQLite queries behind `FormIdValueLookup` are strictly checked: SQL and row-decoding failures surface as `FormIdValueLookupError` (`code() == "operational_failure"`), and blank/whitespace `entry` text surfaces as `malformed_result`

Implementation-defined caveat:

- table presence is probed once in `sqlite_schema` when each read-only pool opens, but column layout (`formid`, `plugin`, `entry`) is not validated until a query runs; a table missing the `entry` column fails strictly on the first query

---

## Lookup Keys And Matching Rules

At the database-core layer, the lookup key is `(table, formid, plugin)` where `table` is fixed when constructing `FormIdValueLookup`.

Current matching behavior:

- `formid` is matched exactly as passed
- `plugin` is tried twice: exact case first, then `COLLATE nocase`
- internal cache keys normalize `plugin` to lowercase, so `Fallout4.esm` and `FALLOUT4.ESM` share cache entries
- `FormIdValueLookup::lookup_batch()` returns a positional `Vec<FormIdValueLookupOutcome>` with one outcome (`Disabled`, `Missing`, or `Found(String)`) per input pair

Important downstream detail from [`business-logic/classic-scanlog-core/src/formid_finding_analyzer.rs`](../../business-logic/classic-scanlog-core/src/formid_finding_analyzer.rs): scanlog does not query the full raw crash-log FormID. It strips the load-order prefix first.

- regular plugins: first 2 hex characters are treated as the plugin prefix
- light plugins: first 5 hex characters (`FE` plus 3-digit light index) are treated as the plugin prefix
- the remaining suffix is what gets passed to `FormIdValueLookup::lookup()` / `lookup_batch()`

Grounded example from current scanlog behavior:

- crash log FormID `02000800` with plugin prefix `02 -> SomeMod.esp`
- database lookup pair becomes `(000800, SomeMod.esp)`

That suffix-only rule is not a generic `classic-database-core` requirement. It is the current `classic-scanlog-core` integration behavior.

---

## Table Selection And Validation Rules

Each `FormIdValueLookup` handle binds one immutable game table name at construction time:

- `FormIdValueLookup::sqlite(database_path, game_table)` and `FormIdValueLookup::sqlite_databases(database_paths, game_table)` validate `game_table` upfront against the safe unquoted SQLite identifier grammar `[A-Za-z_][A-Za-z0-9_]*`
- unsafe names (empty strings, spaces, digits-first, quotes, semicolons, or SQL injection payloads) are rejected immediately with `FormIdValueLookupError` (`code() == "operational_failure"`) before any database file is opened
- when each read-only SQLite pool opens, `classic-database-core` probes `sqlite_schema` once (`WHERE type = 'table' AND name = ? COLLATE NOCASE`) and caches whether that pool exposes `game_table`
- during queries, pools belonging to other supported games (cached presence `false`) are skipped; if zero opened pools expose `game_table`, queries fail strictly with `operational_failure`

---

## How Multiple Database Paths Are Configured

`classic-user-settings-core` exclusively owns the persisted per-game path map at `CLASSIC_Settings.FormID Databases`. Maintained frontends select the active game's ordered strings via Crash Log Scan Launch (`formid_databases_for_game`) and pass them into scan startup as explicit `CrashLogScanFacts`; scan-time code does not reopen or interpret User Settings.

## Active scan-time path assembly in `classic-scanlog-core`

Rust-owned Crash Log Scan Intake in [`business-logic/classic-scanlog-core/src/scan_run/intake.rs`](../../business-logic/classic-scanlog-core/src/scan_run/intake.rs) (`resolve_formid_database_paths`) receives the caller-projected configured entries via `CrashLogScanFacts.formid_database_paths` and assembles candidate paths in this order:

1. main DB: `CLASSIC Data/databases/{game-data-identity} FormIDs Main.db` (`Fallout4VR` shares `Fallout4 FormIDs Main.db`)
2. hardcoded extras from `hardcoded_formid_db_relpaths(game)`
3. caller-projected configured entries from `CrashLogScanFacts.formid_database_paths`
4. de-duplicate normalized paths while preserving first occurrence

Current hardcoded extras:

- `Fallout4` and `Fallout4VR` automatically add `databases/FOLON FormIDs.db`
- other games currently add no hardcoded extra DBs

This means an explicitly empty user list for `Fallout4` still resolves to:

- `CLASSIC Data/databases/Fallout4 FormIDs Main.db`
- `CLASSIC Data/databases/FOLON FormIDs.db`

---

## Path Resolution Rules

Current scan-time path handling in `classic-scanlog-core` intake:

- user-configured absolute DB paths are used as-is after normalization
- user-configured relative DB paths are resolved against `yaml_dir_data` (the `CLASSIC Data` directory), not the User Settings directory or repo root
- path normalization is component-based (`path.components().collect()`), mainly for de-duplication and path-shape cleanup

Grounded example:

```yaml
CLASSIC_Settings:
  FormID Databases:
    Fallout4:
      - databases/FOLON FormIDs.db
      - databases/custom.db
```

With `yaml_dir_data = <root>/CLASSIC Data`, intake resolves that to:

- `<root>/CLASSIC Data/databases/Fallout4 FormIDs Main.db`
- `<root>/CLASSIC Data/databases/FOLON FormIDs.db`
- `<root>/CLASSIC Data/databases/custom.db`

Source-backed caveats:

- de-duplication is path-based, not content-based
- normalization does not canonicalize case or resolve symlinks
- existence is not checked during intake path assembly
- missing files are skipped later by `FormIdValueLookup::sqlite_databases()` with a warning; if zero candidate files exist on disk, `sqlite_databases()` returns `Ok(FormIdValueLookup::disabled())` instead of failing startup

---

## How Downstream Code Uses The Databases

The active Rust path in `classic-scanlog-core` is:

1. A final-contract request supplies typed scan facts; Crash Log Scan Intake builds the private analysis configuration and resolves candidate DB file paths.
2. If `show_formid_values` is `true`, the scan-run engine opens `FormIdValueLookup::sqlite_databases(resolved_paths, game)` (or uses `FormIdValueLookup::disabled()` when `show_formid_values` is `false`).
3. Existing corrupt or unopenable SQLite files fail run-wide with `InfrastructureErrorStage::FormIdDatabaseAccess`. Missing candidate files are skipped cleanly, and installations with zero candidate files on disk receive a `Disabled` handle.
4. `FormIDFindingAnalyzer::analyze()` batches resolved `(formid_suffix, plugin)` pairs through `FormIdValueLookup::lookup_batch()`.
5. Report lines include the description only when a lookup returns `FormIdValueLookupOutcome::Found(_)`. (During complete-run collection, a per-log lookup error triggers the single documented disabled-lookup retry fallback in [ADR-0005](../adr/0005-semantic-autoscan-report-contributions.md) so FormID suspects are preserved without descriptions.)
6. After all per-log tasks join (including on cancellation), the scan-run engine deterministically awaits `FormIdValueLookup::close().await`.

---

## Limits And Non-Contract Behavior

These details are visible in source today, but contributors should treat them carefully:

- cross-database precedence is not a documented contract; the first row encountered wins
- because internal lookups iterate `DashMap` pool entries, contributors should not rely on a stable precedence order between separate DB files when duplicate `(formid, plugin)` rows exist
- internal pool setup sorts and de-duplicates existing database paths for connection-allocation planning, but lookup iteration order should still be treated as implementation-defined
- single-file `FormIdValueLookup::sqlite()` fails strictly on a missing path; multi-file `FormIdValueLookup::sqlite_databases()` skips missing paths with a warning and returns `Disabled` when zero candidate files exist
- a genuine no-row result returns `FormIdValueLookupOutcome::Missing` only when at least one opened pool exposes the active game table; a closed handle, a pool set containing only other game tables, or any SQL/decode error returns `operational_failure`
- table presence is cached once when each read-only pool opens; external schema changes after opening are not re-probed
- scan-time DB opening uses read-only SQLite connections with `synchronous=NORMAL`, `cache_size=10000`, `temp_store=MEMORY`, and `mmap_size=30000000`

Practical fixture rule: if you need deterministic tests across multiple DB files, avoid storing the same `(formid, plugin)` in more than one database unless the test is explicitly about duplicate handling.

---

## Fixture Checklist

When building a new FormID fixture, use this checklist:

- create a table whose name matches the `game_table` passed to `FormIdValueLookup::sqlite()` or `FormIdValueLookup::sqlite_databases()` (must match `[A-Za-z_][A-Za-z0-9_]*`)
- include `formid TEXT`, `plugin TEXT`, and `entry TEXT` (non-blank `entry` values unless testing `malformed_result`)
- prefer a composite primary key on `(formid, plugin)` to match current query/index assumptions
- store the same `plugin` spelling you expect from the caller, even though runtime has a `nocase` fallback
- for scanlog-driven tests, store the FormID suffix that remains after load-order prefix stripping, not the full crash-log value
- if testing multi-DB behavior, remember that missing files are skipped, all-missing returns `Disabled`, and duplicate row precedence is not a stable contract

---

## Related Docs

- [`classic-database-core.md`](classic-database-core.md) - public `FormIdValueLookup` API, strict error model, and internal pool/cache flow
- [`classic-config-core.md`](classic-config-core.md) - runtime config and YAML loading surface
- [`classic-scanlog-core.md`](classic-scanlog-core.md) - downstream scan pipeline and FormID analysis path
