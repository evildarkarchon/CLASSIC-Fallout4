# App Update Notification Delivery

Contributor-facing reference for CLASSIC's binary-release notification channel: how clients learn that a new CLASSIC build is available, how the client-side pipeline resolves and caches the manifest, and how maintainers publish a new notification.

This page describes the cross-crate app-update notification flow. Companion to [`yaml-update-delivery.md`](yaml-update-delivery.md) — both channels share the same Pages-first + Releases-fallback mental model, but this one is deliberately payload-free (no SHA-256 checksums, no atomic install, no rollback).

For per-crate APIs:

- [`classic-update-core`](classic-update-core.md) — deepened first-party interface ([ADR-0018](../adr/0018-deepened-first-party-update-channels.md)): Tier-1 `check_app_updates(installed_version) -> AppUpdateCheck`, Tier-2 `UpdateChannel::custom(UpdateOverrides)`, `AppUpdateOutcome` / `Classification` + `Vocabulary`, `AppNotificationDisplayContent`, private relocated `notification_cache` (using `classic_shared_core::path_core::user_cache_root_with_env`), and `classic_update_core::contract::validate_app_notification_manifest_json` for `xtask` publish-agreement tests

---

## 1. The notification-manifest contract

A **notification manifest** is a small JSON document published by the maintainer every time a new CLASSIC binary release is announced. Every manifest carries:

| Field | Type | Required | Purpose |
| --- | --- | --- | --- |
| `manifest_version` | string (`MAJOR.MINOR`) | yes | Forward-compat gate; older clients reject a manifest whose MAJOR exceeds what they understand. Regex: `^\d+\.\d+$`. |
| `release_tag` | string | yes | The binary-release tag being advertised (e.g. `"v9.2.0"`). This is the tag a user installs — *not* the `app-notification-v*` tag that triggered the publish workflow. |
| `latest_version` | string (SemVer) | yes | SemVer string used for `installed < latest` comparison. |
| `published_at` | string (RFC 3339) | yes | UTC timestamp of publication. |
| `min_supported_version` | string (SemVer) | no | Minimum client SemVer still supported; when present, installed versions below this classify as `DeprecatedClient`. |
| `display.title` / `display.body` | string | no | Short free-form text for UI surfacing. |
| `display.cta_url` | string | no | Call-to-action URL (download page, changelog, …). MUST be `https://`. Both the publish validator and the runtime validator reject any other scheme so a typo'd or compromised manifest cannot downgrade users onto a cleartext destination at the moment they are being asked to fetch an update. |

The manifest is intentionally **payload-free**: no SHA-256 checksums, no download URLs for assets, no file install. The only "install" is the client remembering the manifest body and its ETag in a small cache directory.

Unknown fields are tolerated so a future manifest can add optional metadata without breaking older clients. Missing required fields surface as `UpdateError::NotificationDecode { field }` — see [`error-contract.md`](error-contract.md) for the CXX bridge error shape.

---

## 2. Runtime flow (client side)

Native CLI policy adds a read-only preflight before the network flow below. `--check-app-update` first locates the Installation Root through config's shared [`locate_installation_root`](classic-config-core.md#installation-root-location); with no match it prints "CLASSIC Data not found" and exits `2` without reading settings or touching the network. It passes that root to `classic-user-settings-core`, receives typed Update Preferences through `classic::settings::user_settings_open_update_preferences`, and stops before runtime/cache/network work when the safe value is disabled. Missing settings use the published default `true`; malformed, incompatible, unreadable, or invalid Update Check state fails closed to `false` with structured diagnostics. GUI and TUI consumer migration is handled by their dedicated User Settings tickets.

```
┌───────────────────────────────────────────────────────────────────┐
│ check_app_updates(installed_version) -> AppUpdateCheck:           │
│   1. Uses internal pooled HTTP client and first-party coordinates │
│      (`evildarkarchon/CLASSIC-Fallout4`).                         │
│   2. GET https://evildarkarchon.github.io/CLASSIC-Fallout4/       │
│      app-notification/manifest-latest.json (Pages, sends          │
│      If-None-Match when a cached ETag exists).                    │
│   3. On 200/304: parse, validate, classify. On success, clear     │
│      any stale fallback marker so the body is Pages-authoritative │
│      again.                                                       │
│   4. On manifest_version MAJOR > client max: fold                 │
│      `ManifestUnsupportedVersion` directly into `Failed` —        │
│      short-circuit past the Releases fallback (same-schema asset  │
│      would fail there).                                           │
│   5. On other Pages failure: if a fresh fallback cache exists     │
│      (marker present + body valid + within 6h TTL), classify from │
│      cache and skip the Releases API — avoids rate-limit thrash   │
│      during prolonged Pages outages. Otherwise hit Releases.      │
│      Pages 404 is carried as NotFound so absence can be           │
│      distinguished from a Pages outage.                           │
│   6. Releases fallback: list releases filtered by the             │
│      `app-notification-v*` prefix, newest tag, download           │
│      `manifest.json`, parse, validate, classify, and seed the     │
│      Pages cache (body + fallback marker, ETag cleared). Typed    │
│      schema and validation rejections propagate directly.         │
│   7. If Pages reports NotFound and Releases also finds no         │
│      `app-notification-v*` release, purge the fallback cache      │
│      (marker + body + ETag) and return `NotPublished`, so a later │
│      Pages outage cannot resurrect the unpublished manifest. A    │
│      matching release missing `manifest.json` is a broken publish │
│      and remains a fetch failure.                                 │
│   8. Returns total `AppUpdateCheck { outcome, display,            │
│      latest_version?, published_at?, min_supported_version? }`    │
│      plus `.error() -> Option<&UpdateError>`.                     │
└───────────────────────────────────────────────────────────────────┘
```

### Classification and outcome values

Internal classification produces `Classification`, lifted into `AppUpdateOutcome` (which adds `Failed` for operational/decode/parse failures):

| Outcome / Classification | Vocabulary Token | Display Label | When | Caller SHOULD |
| --- | --- | --- | --- | --- |
| `UpToDate` | `up_to_date` | `Up to date` | `installed >= latest_version` (covers CI pre-release builds "ahead of latest") | Render `display` verbatim; no user action needed. |
| `UpdateAvailable` | `update_available` | `Update available` | `installed < latest_version` AND not deprecated | Render `display` verbatim; open pre-validated `display.cta_url` if user chooses. |
| `DeprecatedClient` | `deprecated_client` | `Client deprecated` | `installed < min_supported_version` | Render `display` verbatim; recommend upgrade via pre-validated `display.cta_url`. |
| `Unknown` | `unknown` | `Unknown status` | Version classification cannot establish ordering | Render `display` verbatim; do NOT silently treat as `UpToDate`. |
| `NotPublished` | `not_published` | `Not published` | Pages returned `404 Not Found` and the Releases fallback found no matching `app-notification-v*` release. A matching notification release missing `manifest.json` is a broken publish and returns `Failed`. | Treat as a benign success, not `UpToDate` and not an error; silent/background checks should not interrupt the user. |
| `Failed` (`AppUpdateOutcome` only) | `failed` | `Update check failed` | Network, cache I/O, manifest decode/version, or installed-version parse error (`.error()` is `Some(&UpdateError)`) | Render `display` verbatim; surface non-zero exit in CLI or failure status in UI. |

Both `Classification` and `AppUpdateOutcome` implement [`classic_vocabulary::Vocabulary`](classic-vocabulary.md) and expose `display_label()`. Every frontend (`classic-iced`, `classic-tui`, `classic-cli`, and `classic-gui` via `classic::update::check_app_updates`) consumes `AppNotificationDisplayContent` directly, where `cta_url` is already `https://`-validated (falling back to the canonical GitHub Releases URL) and populated iff `is_actionable` is true.

### Cache layout

Cache storage is owned privately by `classic-update-core` (`notification_cache`, relocated from `classic-path-core` under [ADR-0018](../adr/0018-deepened-first-party-update-channels.md)) and resolves its OS root through `classic_shared_core::path_core::user_cache_root_with_env()`. The path is namespaced by `<owner>/<repo>` (`evildarkarchon/CLASSIC-Fallout4`) with segment validation against the GitHub-allowed character set (`A-Za-z0-9._-`). Pre-namespacing caches at the unscoped `.../app-notification/` location are deliberately ignored rather than migrated — they are throwaway per-user state and the next successful check repopulates the namespaced location.

```
<platform-cache>/CLASSIC/app-notification/<owner>/<repo>/
├── manifest-latest.json   # most recent 200 OK body OR fallback-seeded body
├── manifest.etag          # server-provided ETag (Pages path only)
└── fallback.marker        # present only when the body was seeded via the
                           # Releases-API fallback; its mtime drives the
                           # fallback-reuse TTL (6h). Cleared on any
                           # successful Pages fetch.
```

The cache is disjoint from the YAML-update cache (`<platform-cache>/CLASSIC/yaml-cache/`) so wiping one never affects the other. Cache corruption self-heals: on decode failure the client discards the cache and refetches.

All three cache files (`manifest-latest.json`, `manifest.etag`, and `fallback.marker`) are written through [`classic-durable-publication`](classic-durable-publication.md) (`publish(..., &LockPolicy::none())`, [ADR-0019](../adr/0019-consolidate-durable-publication.md)) with no lock files on disk. Cache writes are best-effort: publication errors and `Durability::Unknown` outcomes (explicitly consumed via `into_durability()`) log warnings without failing a valid check, and body-write failures still clear any stale `manifest.etag` or `fallback.marker`.

When `fallback.marker` is present and its mtime is within TTL, a subsequent Pages outage re-uses the cached body instead of hitting the Releases API. Past TTL, the next outage re-fetches via Releases and re-seeds both the body and the marker. A successful Pages fetch removes the marker so the body is treated as Pages-authoritative again.

---

## 3. Error contract (CXX bridge)

`classic::update::check_app_updates(installed_version)` never throws; it projects the total `AppUpdateCheck` onto `AppUpdateCheckDto` carrying frozen **Vocabulary Tokens** (`outcome`, `severity`) and core-owned **Display Content** (`label`, `headline`, `detail_lines`, `cta_url`, `is_actionable`). Underlying `UpdateError` variants (`NotificationFetchFailed`, `NotificationDecode`, `NotificationInstalledVersionParse`, `NotificationCacheIo`, `ManifestInvalid`, `ManifestUnsupportedVersion`) all map to `outcome == "failed"` with `severity == "failure"` and Rust-authored headline/detail lines.

| Surface | Failure shape |
| --- | --- |
| C++ (CXX) | `AppUpdateCheckDto { outcome = "failed", severity = "failure", label = "Update check failed", headline = ..., detail_lines = ..., cta_url = "", is_actionable = false }` |

Absence is not a failure: Pages `404 Not Found` plus no matching Releases manifest returns `AppUpdateOutcome::NotPublished` (`outcome == "not_published"`, `severity == "info"`, `is_actionable == false`). It represents a benign outcome and MUST NOT be surfaced as an exception, stderr line, non-zero exit, or warning dialog.

Full precedent + examples: [`error-contract.md`](error-contract.md).

---

## 4. Maintainer publish workflow

The maintainer workflow is [`.github/workflows/publish-app-notification.yml`](../../.github/workflows/publish-app-notification.yml). Trigger surface is narrow by spec:

- Trigger: `push` of a tag matching `app-notification-v*` (e.g. `app-notification-v9.2.0`); the workflow then rejects any tag that does not match the stricter `app-notification-v<SEMVER>` shape before release or Pages publish steps run.
- **No** `pull_request` trigger. **No** `workflow_dispatch` inputs that mutate content.

### Source artifact

The workflow reads its inputs from [`CLASSIC Data/app-notification.yaml`](../../CLASSIC%20Data/app-notification.yaml) (analogous to `client-schema-ranges.yaml` for yaml-data). Maintainers edit this file in the same PR that cuts the binary release and tag it `app-notification-v<SEMVER>` when the release is ready to be announced.

### Workflow stages

1. **Validate workflow tag** — `cargo xtask app-notification validate --workflow-tag "$TAG"` rejects malformed `app-notification-v*` prefix matches such as `app-notification-vnext` before any release or Pages publish work runs.
2. **Validate source** — `cargo xtask app-notification validate --source "$SOURCE_ARTIFACT"` rejects malformed source fields (missing `release_tag`, unparseable `latest_version`, non-RFC3339 `published_at`, `min_supported_version` above `latest_version`, typo'd display keys, non-HTTPS `display.cta_url`). The same validation, plus a full dry run, runs on every pull request in the blocking `xtask-linux` job of `ci-rust.yml`.
3. **Generate** — `cargo xtask app-notification manifest` projects the validated source into `manifest.json`, substituting the tag's UTC publication timestamp when the source leaves `published_at: null`. The bytes are fixed: keys in the client's field order, two-space indent, non-ASCII written as UTF-8, LF line endings and a trailing newline. There is no `.sha256` sidecar.
4. **Draft release** — `gh release create --draft --latest=false` uploads `manifest.json` as the sole asset. `--latest=false` is applied at every `gh release edit` point so the repo's `latest` pointer stays on the most recent `v*` binary release (spec scenario "Latest pointer preserved").
5. **Promote to prerelease** — `gh release edit --draft=false --prerelease=true` makes the asset URL anonymously reachable (draft asset URLs 404 anonymously). `fetch_via_releases_fallback` passes `include_prereleases=false` to `get_all_releases`, so no API-fallback client sees the release yet.
6. **Anonymous-reachability probe** — `cargo xtask app-notification verify-asset --expected-body-path …` fetches the asset URL anonymously with a retry budget and requires the body's SHA-256 to match the staged `manifest.json`, so a same-tag rerun cannot pass against a stale CDN copy. Closes the Codex-reviewed race window where a client could discover the release before the CDN has warmed the asset URL.
7. **Pages deploy** — writes `app-notification/manifest-latest.json` and `app-notification/manifest-<tag>.json` to `gh-pages`. The `app-notification/` path is disjoint from `yaml-data/`, and both publish workflows share the `publish-gh-pages-${{ github.repository }}` concurrency group so only one maintainer job mutates the branch at a time. Runs while the release is still a prerelease so a Pages failure cannot leave the Releases-API fallback advertising a tag Pages does not serve.
8. **Pages smoke-test** — `cargo xtask app-notification smoke-pages --pages-path app-notification/manifest-latest.json` (also the default `--pages-path`); compares the live Pages response body against the staged `manifest.json` so notification-only republishes cannot pass against an older payload.
9. **Clear prerelease flag** — `gh release edit --prerelease=false --latest=false` runs LAST, only after Pages has been proven to serve the new tag. Only now does the release become visible to `fetch_via_releases_fallback`. Running this step last keeps the Pages-first and Releases-API fallback channels on the same tag at every instant: a failure of step 7 or 8 leaves the release as a prerelease (invisible to fallback) while Pages-first clients still read the previous `manifest-latest.json`.

### Local preflight and dry run

Run these checks locally when modifying `CLASSIC Data/app-notification.yaml`, notification manifest semantics, or app-notification publish tooling (without pushing an `app-notification-v*` tag):

```powershell
cargo xtask app-notification validate --source "CLASSIC Data/app-notification.yaml"
$publishedAt = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
cargo xtask app-notification manifest --source "CLASSIC Data/app-notification.yaml" --output "$env:TEMP\classic-app-notification-manifest.json" --published-at $publishedAt
cargo xtask app-notification dry-run --workflow-tag app-notification-v<VERSION> --published-at $publishedAt
cargo test -p xtask --test app_notification
```

Do not commit generated manifest previews or local `gh-pages` output. In `CLASSIC Data/app-notification.yaml`, `release_tag` is the advertised binary `v*` release, not the `app-notification-v*` workflow tag, and every `gh release` operation must preserve `--latest=false` so GitHub's latest release pointer stays on binary releases.

The dry run validates the workflow tag before reading the source artifact, validates [`CLASSIC Data/app-notification.yaml`](../../CLASSIC%20Data/app-notification.yaml), resolves `published_at` the way the workflow does (`--published-at`, else the local tag's tagger or commit date, else the current UTC time unless `--require-existing-tag` is set), generates the same `manifest.json` bytes as the workflow, stages a local `releases/download/<tag>/manifest.json`, and stages `gh-pages/app-notification/manifest-latest.json` plus `manifest-<tag>.json` under the reported output directory (`--work-dir`, or a preserved temp directory). It then serves those files from localhost and runs the `verify-asset` and `smoke-pages` checks in-process against the staged bytes.

Use `--simulate-release-asset-mismatch` to prove a stale release asset fails before Pages staging, or `--simulate-pages-mismatch` to prove a stale Pages payload fails before the live workflow would clear the prerelease flag. The dry run never creates, edits, deletes, or publishes a GitHub Release, and it never pushes `gh-pages`.

### Rollback

The notification channel is stateless beyond the ETag file, so rollback is trivial:

- *Client side:* delete `<platform-cache>/CLASSIC/app-notification/` and rerun the check.
- *Server side:* delete the `app-notification-v<tag>` release and revert the `gh-pages` commit. The next valid notification publish replaces `manifest-latest.json` atomically (the commit is a single file-change).

No database state, no `.prev` swap, no per-file rollback is required (and none is provided by design).

---

## 5. Relation to the legacy binary-release check

The notification channel replaced the old `GithubClient::get_latest_release` + `has_update` pathway on every user-facing surface (`classic-iced`, `classic-tui`, `classic-cli`, and `classic-gui`). Under [ADR-0018](../adr/0018-deepened-first-party-update-channels.md), `GithubClient` moved crate-private and those deprecated methods were retired outright.

For the native CLI, notification delivery is downstream of typed User Settings policy: a disabled or untrusted Update Check preference never enters the notification channel. This policy gate is separate from notification outcomes such as `NotPublished`; disabled means no fetch was attempted, while `NotPublished` is a benign result after both publish channels report absence.

---

## See also

- [`classic-update-core.md`](classic-update-core.md) — full two-tier `classic-update-core` interface.
- [`yaml-update-delivery.md`](yaml-update-delivery.md) — the adjacent (payload-carrying) YAML Data Update Channel.
- [`error-contract.md`](error-contract.md) — CXX bridge error shape conventions.

---

## Custom endpoint & cache overrides (`UpdateChannel::custom`)

The former `check_app_notification_configured` and `UpdateEndpointConfig` exports were retired under [ADR-0018](../adr/0018-deepened-first-party-update-channels.md) in favor of the uniform Tier-2 seam `UpdateChannel::custom(UpdateOverrides)` (Rust-only; not exported on the CXX bridge under ADR-0013).

`UpdateOverrides` accepts explicit `releases_base_url` (default `https://api.github.com`), optional `app_notification_pages_url`, `timeout` (`1ms..=300_000ms`, default 30s; Pages requests cap at 5s and honor shorter timeouts), explicit `token` (`None` by default; `UpdateChannel::custom` never reads `dotenvy` or ambient `GITHUB_TOKEN`), and `UpdateCacheOverride { user_cache_root, app_notification_cache: NotificationCacheOverride }` (`UnderUserCacheRoot`, `ExplicitDir(PathBuf)`, or `Disabled`). URL and timeout validation run eagerly inside `UpdateChannel::custom` before any network or cache I/O.
