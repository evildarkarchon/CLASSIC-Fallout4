# YAML Update Delivery

Contributor-facing reference for CLASSIC's YAML data update channel: how shippable YAML files are versioned, how the client discovers and installs newer copies from GitHub Releases, and how maintainers publish a new release.

This page describes the cross-crate YAML data update flow. For per-crate APIs, see the page for each owner crate:

- [`classic-shared-core`](classic-shared-core.md#schema-compatibility) (`yaml` module) — `SchemaVersion`, `SchemaCompat`, `extract_schema_version`, `schema_compat_check`
- [`classic-config-core`](classic-config-core.md) — config-owned `inspect_installed_yaml_data`, compatibility metadata, exact-byte identity, semantic validation, installed candidate policy, the per-user YAML cache location (`yaml_cache_dir`, `ensure_yaml_cache_dir`), and verified install / rollback (`install_atomic`, `rollback`; moved from `classic-file-io-core` in #248, returning config-owned `YamlInstallError` under [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md); read-path `self_heal` retired in ADR-0017)
- [`classic-durable-publication`](classic-durable-publication.md) — `install_verified` and `rollback_installed`, the shared durability sequences underneath `install_atomic` and `rollback`, plus the `.prev` rollback generation and the shared install lock
- [`classic-update-core`](classic-update-core.md) — deepened first-party interface ([ADR-0018](../adr/0018-deepened-first-party-update-channels.md)): Tier-1 `check_yaml_data_updates`, `apply_yaml_data_updates`, synchronous `rollback_yaml_data_updates`, and `yaml_rollback_confirmation`; Tier-2 `UpdateChannel::custom(UpdateOverrides)` for process-env-free test/mirror overrides; immutable `YamlDataUpdateApproval`; total outcome structs (`YamlDataCheck`, `YamlDataApply`, `YamlDataRollback`) carrying frozen **Vocabulary Tokens** and Rust-owned **Display Content**; plus narrow `classic_update_core::contract` publish-rule validators for `xtask`

---

## 1. The shippable-YAML contract

Every YAML file under `CLASSIC Data/databases/` that is intended to ship as a release asset is called a **shippable YAML**. Each one carries a root-level

```yaml
schema_version: "MAJOR.MINOR"
```

header. `MAJOR.MINOR` is a pair of non-negative integers matching the regex `^\d+\.\d+$`. The value is always a quoted string (unquoted `1.0` parses as a float, which the validator rejects).

The current shippable set:

| File | Governing client constant |
| --- | --- |
| `CLASSIC Data/databases/CLASSIC Main.yaml` | `classic_config_core::client_schemas::MAIN_YAML` |
| `CLASSIC Data/databases/CLASSIC Fallout4.yaml` | `classic_config_core::client_schemas::GAME_FALLOUT4_YAML` |

The authoritative list, plus per-file client-schema ranges, lives in [`CLASSIC Data/databases/client-schema-ranges.yaml`](../../CLASSIC%20Data/databases/client-schema-ranges.yaml). Adding a new shippable file requires adding an entry there.

### MAJOR / MINOR bump rules

- **MINOR bump** — the file added an optional key or value that existing clients can ignore. Existing client binaries remain compatible; the publisher may widen `max_client_schema` in `client-schema-ranges.yaml` to advertise that fact.
- **MAJOR bump** — the file removed, renamed, or reshaped a key an older client depended on. Existing client binaries stop accepting the file. Raising the client's `MAIN_YAML.accepted_major` / `GAME_FALLOUT4_YAML.accepted_major` constant is required before the new file is even parseable; contributors should bump both sides in the same change.
  - **Concrete example (2026-04):** `CLASSIC_Info.version` dropped the legacy `CLASSIC v` display prefix and became a bare SemVer string (`v9.1.0` instead of `CLASSIC v9.1.0`). The *shape* of an existing key's value changed, so `CLASSIC Main.yaml` bumped `schema_version` from `"1.0"` → `"2.0"` and `client_schemas::MAIN_YAML.accepted_major` bumped from 1 → 2 in the same commit. Full contract: [`classic-config-core-yaml-schema.md`](classic-config-core-yaml-schema.md).

Current additive history:

- `CLASSIC Main.yaml` `"2.0"` → `"2.1"` added optional `CLASSIC_Settings.Unsolved Logs Destination`.
- `"2.1"` → `"2.2"` expanded `CLASSIC_Info.default_settings` into the complete Rust-generated canonical User Settings mirror, including Game Setup and frontend namespaces. Older clients ignore the additive fields; the legacy template fields remain present.

Because both changes are additive, `client_schemas::MAIN_YAML` remains `SchemaCompat::new(2, 0)` while `client-schema-ranges.yaml` advertises the compatible 2.x publish range.

The drift guard (the `client_schemas` test in `classic-config-core`, run by `cargo test --workspace` in `ci-rust.yml`) fails CI whenever a checked-in YAML's `schema_version` MAJOR diverges from the governing constant's `accepted_major`, or when MINOR falls below `minimum_minor`. This catches either side drifting without the other.

The embedded default mirror has an independent content-freshness gate because the outer schema guard cannot inspect a literal scalar's settings semantics. `cargo run -p classic-user-settings-core --bin generate-user-settings-default-mirror -- --check` parses every canonical registered path and compares its exact generated text. The generator is the only supported way to edit that block; the Rust User Settings runtime never loads defaults from YAML Data.

---

## 2. Runtime flow (client side)

```
┌─────────────────────────────────────────────────────────────────────────┐
│ 1. check_yaml_data_updates(installation_root, enabled) -> YamlDataCheck:│
│      - honors `enabled == false` (short-circuits to Disabled; no I/O)   │
│      - rejects an empty Installation Root upfront before any I/O        │
│      - owns first-party repo coordinates, canonical Pages manifest URL, │
│        `yaml-data-v*` tag namespace, and shippable schema entries       │
│      - GET canonical Pages manifest URL (If-None-Match ETag)            │
│      - fallback: GET /repos/<owner>/<repo>/releases,                    │
│        filter tag prefix `yaml-data-v`, pick highest-sorted tag,        │
│        download that release's manifest.json asset.                     │
│      - config core inspects Installed Main/game independently at        │
│        `installation_root`, applying exact-byte compatibility +         │
│        semantic validation, updated/previous/bundled selection, and     │
│        diagnostics.                                                     │
│      - projects selected schema + sha256 into the internal classifier   │
│        so content identity (not schema_version) drives freshness.       │
│      - returns total `YamlDataCheck` (`outcome`, `display`, optional    │
│        `approval: YamlDataUpdateApproval`, and `.error()`).             │
├─────────────────────────────────────────────────────────────────────────┤
│ 2. apply_yaml_data_updates(installation_root, enabled, &approval)       │
│      -> YamlDataApply:                                                  │
│      - refuses if `enabled == false`                                    │
│        → `YamlApplyOutcome::Disabled` (`UpdateError::UpdateCheckDisabled`,│
│          no HTTP).                                                      │
│      - rejects an empty Installation Root upfront before any I/O.       │
│      - runs a fresh first-party check to reclassify.                    │
│      - compares manifest.release_tag vs approval.release_tag().         │
│        Mismatch → `YamlApplyOutcome::StaleApproval`                     │
│        (`UpdateError::DecisionStale`, no install).                      │
│      - verifies every approved file's SHA-256 still matches the live    │
│        manifest (`UpdateError::DecisionDigestStale` → `StaleApproval`). │
│      - installs only files approved in `approval` AND still marked      │
│        compatible by the fresh classifier. See §2b below.               │
├─────────────────────────────────────────────────────────────────────────┤
│ 3. rollback_yaml_data_updates() -> YamlDataRollback (synchronous):      │
│      - expands the Rust-owned first-party shippable target list         │
│      - swaps <cache>/<file> ↔ <cache>/<file>.prev per target on disk    │
│        (no Tokio runtime or network call)                               │
│      - returns total `YamlDataRollback` (`outcome`, `display`,          │
│        `.errors()`).                                                    │
└─────────────────────────────────────────────────────────────────────────┘
```

The lower-level generic channel functions (`check_yaml_update`,
`apply_yaml_update_with_decision`, `rollback_yaml_update`) and `GithubClient`
are crate-private (`pub(crate)`) under
[ADR-0018](../adr/0018-deepened-first-party-update-channels.md); the
approval-free `apply_yaml_update` entry point is retired outright. Tests and
alternate hosts use the uniform, process-env-free Tier-2 seam
`UpdateChannel::custom(UpdateOverrides)` (including
`UpdateOverrides::for_local_server(url).with_cache_root(dir)`), which supports
check, full local-HTTP asset downloads during apply, and synchronous rollback
against isolated temp caches without mutating process environment variables.

### 2a. Freshness model (content identity, not `schema_version`)

Internal manifest classification answers two independent questions per file:

1. **Is the file compatible?** — `schema_compat_check(manifest, client.accepted)` plus the manifest-published `min_client_schema` / `max_client_schema` bounds. Same rules as before.
2. **Is the file fresh?** — if the installed sha256 is known, a file is fresher iff `manifest.sha256 != installed_sha256`. First-party checks always receive that digest from config inspection of the same exact bytes used for schema and semantic validation.

This is what prevents the "data-only release ships but `schema_version` is unchanged" failure mode. A release that adds new crash suspects, mod conflicts, or FormID fixes produces a different sha256, so it is always detected as fresh. Conversely, a release that bumps `schema_version` without actually changing bytes (publisher quirk) short-circuits to UpToDate, because the installed and manifest sha are identical.

The compatibility and freshness checks are distinct — a file must pass both to be install-eligible.

### 2b. Reviewed-decision contract (**YAML Data Update Approval**)

Review-and-apply is two logical steps separated by an unbounded amount of time (the user reads the confirmation dialog, switches tabs, goes to lunch). Between those steps the published manifest can rotate to a new `release_tag`. A naive apply that re-fetches and installs whatever the live manifest currently advertises would silently install a release the user never saw.

`YamlDataUpdateApproval` (**YAML Data Update Approval**) closes that hole. Produced as `check.approval` from a prior `check_yaml_data_updates` result (or reconstituted at the CXX seam via `YamlDataUpdateApproval::try_from_parts(release_tag, files)`):

- `release_tag()` — the non-empty release tag the user reviewed on the confirmation dialog.
- `files()` — slice of `ApprovedYamlFile { name, sha256 }` enforcing unique Windows-normalized basenames, exclusion of **Local Ignore YAML Data** (`CLASSIC Ignore.yaml`), and 64-hex SHA-256 digests.
- `confirmation()` — produces the Rust-owned `YamlOperationConfirmation` (`title`, `summary`, `detail_lines`) presented before apply.

`apply_yaml_data_updates` enforces five gates in order:

1. `enabled == false` → `YamlApplyOutcome::Disabled` (`UpdateError::UpdateCheckDisabled`, no HTTP). Honors the `Update Check: false` setting end-to-end so a user that toggled the setting off between check and apply cannot still trigger a network install.
2. Empty `installation_root` → `YamlApplyOutcome::Failed` (no HTTP).
3. Fetch + classify the current manifest.
4. If the fresh manifest's `release_tag` differs from `approval.release_tag()` → `YamlApplyOutcome::StaleApproval` (`UpdateError::DecisionStale`, `display.requires_recheck == true`). Refuses to install a different release than the one the user confirmed.
5. If a fresh manifest entry keeps the same file name but advertises a different `sha256` than the approved `ApprovedYamlFile.sha256` → `YamlApplyOutcome::StaleApproval` (`UpdateError::DecisionDigestStale`, `display.requires_recheck == true`). Same tag plus same file name is not sufficient consent when the bytes changed.
6. Install only the intersection of `approval.files()` ∩ `fresh.compatible_files`. An approved file that is no longer in the current manifest's compatible set is reported as a failure requiring re-check rather than silently dropped.

CXX bridge contract (`classic::update`, [ADR-0018](../adr/0018-deepened-first-party-update-channels.md)):

- Native C++ bridge callers use `check_yaml_data_updates(installation_root, enabled)`, `apply_yaml_data_updates(installation_root, enabled, approval)`, `rollback_yaml_data_updates()`, and `yaml_data_rollback_confirmation()`. Both check and apply require an explicit **Installation Root** from the caller (obtained via `classic::config::locate_installation_root` at startup); `classic::update` performs no hidden process-wide root discovery.
- Every DTO carries frozen snake_case **Vocabulary Token** strings (`outcome`, `severity`), core-owned **Display Content** (`headline`, `detail_lines`, `compatible_files`, `incompatible_files`, `upgrade_notice`, `installed_lines`, `failed_lines`, `apply_confirmation`), `can_apply` / `requires_recheck` booleans, and paired `YamlApprovedFileDto { name, sha256 }` inside `YamlDataUpdateApprovalDto`. There are no numeric `TAG_*` discriminators and no `"decision stale:"` string-prefix parsing in C++.
- The native CLI exposes those operations as `--check-yaml-updates`, `--apply-yaml-updates`, and `--rollback-yaml-updates`. Check/apply first locate the **Installation Root** through `classic::config::locate_installation_root`; with no match they print "CLASSIC Data not found" and exit `2` before runtime, network, or install work. They then open typed `UpdatePreferencesDto` from that root, surface User Settings validation or migration diagnostics, and pass the explicit root and policy bit to `classic::update`, rendering Rust **Display Content** verbatim. Rollback is local-only and synchronous.
- The native GUI opens Update Check and the canonical `GitHub` / `Both` Update Source token as part of one revision-cohesive `GuiSettingsSnapshotDto`, writes edits through `user_settings_commit_update`, passes explicit **Installation Root** on check and apply, uses `check.apply_confirmation` and `yaml_data_rollback_confirmation()` for confirmation dialogs, and renders Rust **Display Content** verbatim.

**Local Ignore YAML Data** (`CLASSIC Ignore.yaml`) remains reserved user-owned state across every check, approval, install, and rollback path (rejected case-insensitively).

### Installation-root resolution

First-party checks and applies require an explicit **Installation Root** `&Path` argument (`check_yaml_data_updates(installation_root, enabled)` and `apply_yaml_data_updates(installation_root, enabled, &approval)`). Frontends resolve that root once through config's shared [`locate_installation_root`](classic-config-core.md#installation-root-location) (executable directory, CWD, executable parent, executable grandparent, `<executable-parent>/install`, then `<CWD>/install`) and pass it explicitly. An empty root is rejected upfront before any cache or network I/O. Config inspection resolves bundled candidates only beneath `<installation_root>/CLASSIC Data/databases` and resolves the per-user update cache through `classic-config-core` (or through `UpdateCacheOverride::user_cache_root` on `UpdateChannel::custom`).

### Inspection precedence

`classic_config_core::inspect_installed_yaml_data` independently selects Main and the typed game's registered data file:

1. canonical `<cache_dir>/<file>` when compatible and semantically usable;
2. `<cache_dir>/<file>.prev` only when canonical is absent, selected read-only;
3. `<installation_root>/CLASSIC Data/databases/<file>` as bundled fallback;
4. otherwise typed `NoUsableSource` with structured candidate diagnostics.

A present invalid canonical candidate never promotes or selects `.prev`. Rejected candidates are logged/returned but never deleted or rewritten. Inspection does not read Local Ignore YAML Data.

### Interrupted-install recovery inspection

If `<cache_dir>/<file>` is missing but `<cache_dir>/<file>.prev` exists, inspection may select the compatible, semantically valid previous bytes as recovery provenance. This check is side-effect-limited: it does not rename or promote the sibling. Explicit rollback remains updater-owned.

### Crash durability of the install

`install_atomic` opens the temp file and calls `sync_all()` before renaming it into `<cache_dir>/<file>`. Without this step, callers that wrote the temp file via async I/O (tokio's `write_all` + `flush`) would only drain user-space buffers; a power loss between the rename and the OS writeback could leave `<file>` existing with truncated bytes while absent-only `.prev` fallback could not recover from it (`.prev` is only consulted when the canonical target is missing, not when it is present but corrupt). The parent-directory fsync (Unix) commits rename metadata, not data — both fsyncs are needed for crash durability.

That sequence is implemented in [`classic-durable-publication`](classic-durable-publication.md)'s `install_verified`, not in `classic-config-core`. `install_atomic` (config-owned since #248, formerly `classic-file-io-core`) validates the same-directory precondition, calls into it, and maps its neutral failure onto `YamlInstallError` ([ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md)); the digest verification, the staged-file sync, the `.prev` rotation, and the install lock all live in the shared module. The error messages and on-disk layout are unchanged.

### Cache directory

`classic_config_core::yaml_cache_dir()` resolves to (config owns this location; it moved from `classic-path-core` in issue #246):

- Windows: `%LOCALAPPDATA%\CLASSIC\yaml-cache\` (fallback `%APPDATA%\CLASSIC\yaml-cache\`)
- Other targets (source portability only): `${XDG_CACHE_HOME:-$HOME/.cache}/CLASSIC/yaml-cache/`

`ensure_yaml_cache_dir()` creates the directory if missing. `yaml_cache_dir()` without creation is used by read paths.

Cached Pages manifest files (`manifest-latest.json` and `manifest.etag`) inside this directory are persisted by `classic-update-core` through [`classic-durable-publication`](classic-durable-publication.md) (`publish(..., &LockPolicy::none())`, [ADR-0019](../adr/0019-consolidate-durable-publication.md)) on a best-effort basis: publication errors and `Durability::Unknown` outcomes (explicitly consumed via `into_durability()`) log warnings without failing a valid check, and body-write failures clear any stale `manifest.etag`.

### Runtime and credentials

- All async work runs on the shared Tokio runtime from `classic_shared_core::get_runtime()`. No new runtimes are created anywhere in the subsystem.
- **No GitHub token is bundled with the client.** The Pages lookup is anonymous; release-asset downloads are anonymous; the API-fallback `GET /releases` is anonymous. An already-set `GITHUB_TOKEN` environment variable is honored opportunistically on the production Tier-1 default path for rate-limit headroom (without `dotenvy`), is never required, is never read by `UpdateChannel::custom` unless explicitly supplied in `UpdateOverrides.token`, and is never transmitted for the Pages or release-asset legs.
- `Update Check: false` in `CLASSIC Settings.yaml` short-circuits `check_yaml_data_updates` with `YamlCheckOutcome::Disabled` before any HTTP call.

---

## 3. Manifest format

Each `yaml-data-v*` release publishes a `manifest.json` asset with this shape (fields abridged; canonical schema defined in the `yaml-release-publishing` spec):

```json
{
  "manifest_version": 1,
  "release_tag": "yaml-data-v2026.04.17",
  "published_at": "2026-04-17T12:00:00Z",
  "files": [
    {
      "name": "CLASSIC Main.yaml",
      "schema_version": "1.3",
      "sha256": "…",
      "size_bytes": 12345,
      "min_client_schema": "1.0",
      "max_client_schema": "1.99",
      "download_url": "https://github.com/<owner>/<repo>/releases/download/yaml-data-v2026.04.17/CLASSIC%20Main.yaml"
    }
  ],
  "signatures": []
}
```

Rules enforced at manifest-generation time and at client-fetch time:

- `manifest_version` is `1`. Clients reject higher values as `ManifestUnsupportedVersion`.
- Every `download_url` is under `https://github.com/<owner>/<repo>/releases/download/<tag>/` with a URL-encoded asset name (e.g., spaces become `%20`). The client refuses any other host.
- `signatures` is an empty array in the Section 11 slice. Section 11a of the `yaml-update-delivery` change adds a Sigstore-bundle descriptor here after cosign signs the manifest; the Rust `SignatureDescriptor` DTO already accepts and parses that descriptor.

The authoritative runtime manifest URL is `https://<owner>.github.io/<repo>/yaml-data/manifest-latest.json` (GitHub Pages). The anonymous `GET /repos/<owner>/<repo>/releases` path is only used when Pages is unreachable.

---

## 4. Publish flow (maintainer side)

A YAML-data release is triggered by pushing a tag matching `yaml-data-v<YYYY>.<MM>.<DD>` (or `yaml-data-v<YYYY>.<MM>.<DD>.<N>` for same-day re-publishes). The workflow at [`.github/workflows/publish-yaml-data.yml`](../../.github/workflows/publish-yaml-data.yml) runs and:

1. **Validates** every `*.yaml` under `CLASSIC Data/databases/` (`cargo xtask yaml-data validate …`). A missing or malformed `schema_version` field, a `placement`/`bucket` disagreement, or any `client-schema-ranges.yaml` entry whose `files[].name` is not a client-installable cache basename (for example `NUL.yaml`, `CON.txt`, ADS/path-like names, or trailing-dot/space forms), fails the job before any release is created. The ranges entries must also satisfy the client's own rules: quoted `MAJOR.MINOR` bounds that `SchemaVersion` parses, `min_client_schema <= max_client_schema`, and no two names that collide on Windows. xtask mirrors those rules without linking the client crates, and dev-dependency agreement tests pin the mirror to `classic_update_core::contract::validate_yaml_cache_file_name`, `classic_update_core::contract::validate_yaml_data_manifest_json`, `classic_shared_core::yaml::SchemaVersion`, and `classic_config_core::client_schema_ranges::parse_client_schema_ranges`. The same validation runs on every pull request in the blocking `xtask-linux` job of `ci-rust.yml`.
2. **Stages checksums + manifest** (`cargo xtask yaml-data manifest …`). Copies each shippable YAML to the staging dir, writes a `<lowercase hex>\n` `.sha256` sidecar per file, generates `manifest.json` with `signatures: []`. The manifest bytes are fixed: keys in order, two-space indent, LF line endings, a trailing newline, and non-ASCII escaped as `\uXXXX`.
3. **Creates a DRAFT GitHub release** via `gh release create "$TAG" --draft --latest=false …` so the binary-release "latest" pointer is untouched and the assets are uploaded while the release is invisible to every client surface.
4. **Promotes the release to live as a PRERELEASE.** `gh release edit --draft=false --prerelease=true` flips the release into a state where anonymous asset downloads work (required for the next step) but the API-fallback client path cannot discover it — `fetch_from_releases_api` in `classic-update-core` calls `get_all_releases(include_drafts=false, include_prereleases=false)` and filters prereleases out.
5. **Verifies anonymous asset bytes** (`cargo xtask yaml-data verify-assets …`). Full unauthenticated `GET` on the release `manifest.json` asset and every `files[].download_url`, streaming SHA-256 compared to the staged manifest bytes or manifest entry `sha256`. A same-tag republish reuses the same release-asset URLs; reachability-only probes can pass while GitHub's CDN still serves stale bytes, so digest mismatches retry until the CDN catches up. Failure here keeps the release in its invisible prerelease state so API-fallback clients never observe a release whose manifest or file assets do not match the staged publish.
6. **Clears the prerelease flag** (`gh release edit --prerelease=false …`). Only at this point is the release discoverable via API fallback, and by now the manifest asset and every file asset URL are proven warm.
7. **Deploys the manifest to GitHub Pages** — checks out (or initializes) the `gh-pages` branch, writes `yaml-data/manifest-latest.json` and `yaml-data/manifest-<tag>.json`, commits, pushes. The YAML-data and app-notification publishers share the `publish-gh-pages-${{ github.repository }}` concurrency group so only one maintainer job mutates the branch at a time. If the push or smoke test fails, the workflow exits non-zero for maintainer follow-up, but the matching release is already visible to fallback clients before any Pages pointer can advance.
8. **Smoke-tests** `https://<owner>.github.io/<repo>/yaml-data/manifest-latest.json` via `cargo xtask yaml-data smoke-pages --expected-body-path …`, comparing the live Pages response bytes against the staged manifest (SHA-256). Same-tag republishes can keep the same `release_tag`, so tag-only smoke tests can pass before gh-pages propagates; strict-body mode retries for up to 180s to absorb Pages propagation lag.

### Local preflight validation

Run these checks locally when modifying shippable YAML databases under `CLASSIC Data/databases/`, `client-schema-ranges.yaml`, schema-version rules, or YAML publish tooling:

```powershell
cargo test -p classic-config-core --lib client_schema
cargo xtask yaml-data validate --databases-dir "CLASSIC Data/databases" --schema-ranges "CLASSIC Data/databases/client-schema-ranges.yaml"
cargo test -p xtask
```

Do not commit generated staging directories, manifest previews, or local `gh-pages` output. The blocking `xtask-linux` job in `ci-rust.yml` runs `cargo xtask yaml-data validate` on every pull request; `.github/workflows/publish-yaml-data.yml` runs only on pushed `yaml-data-v*` tags.

### One-time Pages setup (per repository)

GitHub Pages must be enabled for the repo with source = `gh-pages` branch, `/ (root)` folder. This is a manual setting in **Settings → Pages** that cannot be applied by the workflow itself. Once enabled it persists; document this in the repo's maintainer notes so a fresh fork doesn't silently break the smoke-test step on first publish.

### Secrets and permissions

The workflow uses only Actions-provided credentials:

- `GITHUB_TOKEN` (built in, minted per run, scoped to the repo) — used by `gh release create` and by the `gh-pages` push.
- `permissions: contents: write` — required to create releases and push to `gh-pages`.

No repository-level secret (`COSIGN_KEY`, `MINISIGN_KEY`, or similar) is referenced or required. **No GitHub token is ever bundled into shipped client binaries.**

---

## 5. Rollback and recovery

- **User-initiated first-party rollback** — synchronous `rollback_yaml_data_updates()` (or `UpdateChannel::rollback_yaml_data_updates()` under test cache overrides) expands the current first-party shippable **YAML Data** target list in Rust, swaps `<cache>/<file>` ↔ `<cache>/<file>.prev` per target, and returns a total `YamlDataRollback` (`outcome`, `display`, and `.errors()`). There is exactly one `.prev` generation per file; successive rollbacks return `YamlRollbackOutcome::NoPreviousVersion` after the first. Confirmation copy comes from `yaml_rollback_confirmation()`.
- **Interrupted install** — if power is lost between the two renames in `install_atomic`, config inspection can select the valid `.prev` bytes when canonical is absent. Update checks leave the sibling untouched; rollback/promotion remains an explicit updater action.
- **Checksum failure** — on sha256 mismatch during `install_atomic`, the temp file is deleted; the target and any existing `.prev` are untouched.
- **Rollback to bundled** — removing `<cache>/<file>` AND `<cache>/<file>.prev` forces the loader to fall back to the bundled copy on next load. Contributors generally should not recommend this to users since manual cache mutation is outside the atomic-install contract.
- **Publish smoke failure** — if the Pages smoke test fails after the release becomes fallback-discoverable, maintainers should inspect Pages propagation and the `gh-pages` commit. Because the prerelease flag was cleared before the Pages push, a later-propagating `manifest-latest.json` cannot point at a release hidden from API-fallback clients.

---

## 6. Where the code lives

| Concern | Path |
| --- | --- |
| `SchemaVersion` / `SchemaCompat` / `extract_schema_version` | [`foundation/classic-shared-core/src/yaml/schema_version.rs`](../../foundation/classic-shared-core/src/yaml/schema_version.rs) |
| `client_schemas::MAIN_YAML`, `client_schemas::GAME_FALLOUT4_YAML` | [`business-logic/classic-config-core/src/client_schemas.rs`](../../business-logic/classic-config-core/src/client_schemas.rs) |
| Installed YAML Data inspection, exact-byte identity, candidate diagnostics | [`business-logic/classic-config-core/src/installed_yaml_data.rs`](../../business-logic/classic-config-core/src/installed_yaml_data.rs) |
| `yaml_cache_dir`, `ensure_yaml_cache_dir` | [`business-logic/classic-config-core/src/yaml_cache.rs`](../../business-logic/classic-config-core/src/yaml_cache.rs) |
| `install_atomic`, `rollback` | [`business-logic/classic-config-core/src/atomic_install.rs`](../../business-logic/classic-config-core/src/atomic_install.rs) |
| `install_verified`, `rollback_installed` — the digest verification, staged-file sync, `.prev` rotation and rollback swap, and shared install lock underneath `install_atomic` and `rollback` | [`business-logic/classic-durable-publication/src/publication.rs`](../../business-logic/classic-durable-publication/src/publication.rs) |
| Deepened first-party update channels (`check_yaml_data_updates`, `apply_yaml_data_updates`, `rollback_yaml_data_updates`, `yaml_rollback_confirmation`, `UpdateChannel`, `UpdateOverrides`), `YamlDataUpdateApproval`, `contract` validators, and internal `yaml_update` mechanics | [`business-logic/classic-update-core/src/channel.rs`](../../business-logic/classic-update-core/src/channel.rs), [`business-logic/classic-update-core/src/yaml_update.rs`](../../business-logic/classic-update-core/src/yaml_update.rs), [`business-logic/classic-update-core/src/contract.rs`](../../business-logic/classic-update-core/src/contract.rs) |
| Structured **Display Content** for **App Update Notification** and **YAML Data Update Channel** (`AppNotificationDisplayContent`, `YamlCheckDisplayContent`, `YamlOperationConfirmation`, `YamlApplyDisplayContent`, `YamlRollbackDisplayContent`) | [`business-logic/classic-update-core/src/display.rs`](../../business-logic/classic-update-core/src/display.rs) |
| CXX bridge consumer-driven exports (`check_app_updates`, `check_yaml_data_updates`, `apply_yaml_data_updates`, `rollback_yaml_data_updates`, `yaml_data_rollback_confirmation`) | [`cpp-bindings/classic-cpp-bridge/src/update.rs`](../../cpp-bindings/classic-cpp-bridge/src/update.rs) |
| Typed CXX/Qt User Settings policy snapshot and atomic GUI edit seam | [`cpp-bindings/classic-cpp-bridge/src/settings.rs`](../../cpp-bindings/classic-cpp-bridge/src/settings.rs), [`classic-gui/src/core/guiusersettings.cpp`](../../classic-gui/src/core/guiusersettings.cpp) |
| Publish workflow | [`.github/workflows/publish-yaml-data.yml`](../../.github/workflows/publish-yaml-data.yml) |
| Publish tooling (`cargo xtask yaml-data`) | [`xtask/src/yaml_data.rs`](../../xtask/src/yaml_data.rs), [`xtask/src/publish/probe.rs`](../../xtask/src/publish/probe.rs), [`xtask/src/publish/pages.rs`](../../xtask/src/publish/pages.rs) (the Pages smoke test shared with `app-notification`) |
| `client-schema-ranges.yaml` loader | [`business-logic/classic-config-core/src/client_schema_ranges.rs`](../../business-logic/classic-config-core/src/client_schema_ranges.rs) |
| Drift guard | [`business-logic/classic-config-core/src/client_schemas_tests.rs`](../../business-logic/classic-config-core/src/client_schemas_tests.rs) |
| Shippable metadata | [`CLASSIC Data/databases/client-schema-ranges.yaml`](../../CLASSIC%20Data/databases/client-schema-ranges.yaml) |
