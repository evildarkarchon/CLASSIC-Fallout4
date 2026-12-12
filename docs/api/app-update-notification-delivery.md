# App Update Notification Delivery

Contributor-facing reference for CLASSIC's binary-release notification channel: how clients learn that a new CLASSIC build is available, how the client-side pipeline resolves and caches the manifest, and how maintainers publish a new notification.

This page describes the cross-crate app-update notification flow. Companion to [`yaml-update-delivery.md`](yaml-update-delivery.md) — both channels share the same Pages-first + Releases-fallback mental model, but this one is deliberately payload-free (no SHA-256 checksums, no atomic install, no rollback).

For per-crate APIs:

- [`classic-update-core`](classic-update-core.md) — `notification` module (`AppNotificationManifest`, `Classification` + `Vocabulary`, `DEFAULT_RELEASES_URL`, `resolve_cta_url`, `NotificationStatus`, `check_app_notification`) and `display` module (`AppNotificationDisplayContent`, `describe_app_notification`, `describe_app_notification_error`)
- [`classic-path-core`](classic-path-core.md) — `notification_cache_dir`, `ensure_notification_cache_dir`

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
│ check_app_notification(owner, repo, installed_version):           │
│   1. GET https://<owner>.github.io/<repo>/app-notification/       │
│      manifest-latest.json (Pages, sends If-None-Match when a      │
│      cached ETag exists).                                         │
│   2. On 200/304: parse, validate, classify. On success, clear     │
│      any stale fallback marker so the body is Pages-authoritative │
│      again.                                                       │
│   3. On manifest_version MAJOR > client max: surface              │
│      `ManifestUnsupportedVersion` directly — short-circuit past   │
│      the Releases fallback (same-schema asset would fail there).  │
│   4. On other Pages failure: if a fresh fallback cache exists     │
│      (marker present + body valid + within TTL), classify from    │
│      cache and skip the Releases API — avoids rate-limit thrash   │
│      during prolonged Pages outages. Otherwise hit Releases.      │
│      Pages 404 is carried as NotFound so absence can be            │
│      distinguished from a Pages outage.                           │
│   5. Releases fallback: list releases filtered by the             │
│      `app-notification-v*` prefix, newest tag, download           │
│      `manifest.json`, parse, validate, classify, and seed the     │
│      Pages cache (body + fallback marker, ETag cleared). Typed    │
│      schema and validation rejections propagate directly.          │
│   6. If Pages reports NotFound and Releases also finds no         │
│      `app-notification-v*` release, purge the fallback cache      │
│      (marker + body + ETag) and return NotPublished, so a later   │
│      Pages outage cannot resurrect the unpublished manifest. A    │
│      matching release missing `manifest.json` is a broken publish │
│      and remains a fetch failure.                                 │
│   7. Returns NotificationStatus { classification, latest_version, │
│      published_at, min_supported_version?, display?, parse_error? │
│      }.                                                           │
└───────────────────────────────────────────────────────────────────┘
```

### Classification outcomes

Produced by `classic_update_core::notification::classify(installed, &manifest)`, except `NotPublished`, which is produced by the Pages/Releases fetch orchestrator when no manifest exists on either channel:

| Classification | Vocabulary Token | Display Label | When | Caller SHOULD |
| --- | --- | --- | --- | --- |
| `UpToDate` | `up_to_date` | `Up to date` | `installed >= latest_version` (covers CI pre-release builds "ahead of latest") | Report current; no user action needed. |
| `UpdateAvailable` | `update_available` | `Update available` | `installed < latest_version` AND not deprecated | Surface display payload if present; open `resolve_cta_url(cta_url)` if user chooses. |
| `DeprecatedClient` | `deprecated_client` | `Client deprecated` | `installed < min_supported_version` | Warn the user; recommend upgrade to `latest_version` via `resolve_cta_url(cta_url)`. |
| `Unknown` | `unknown` | `Unknown status` | Direct `classify` callers pass an installed version or manifest `latest_version` that fails SemVer parse. Public `check_app_notification()` validates those inputs first and raises typed errors instead of returning `Unknown` for them. | Surface `parse_error`; do NOT silently treat as `UpToDate`. |
| `NotPublished` | `not_published` | `Not published` | Pages returned `404 Not Found` and the Releases fallback found no matching `app-notification-v*` release. Manifest fields and `parse_error` are empty/absent. A matching notification release missing `manifest.json` is a broken publish and remains an error. | Treat as a benign success, not `UpToDate` and not an error; silent/background checks should not interrupt the user. |

`Classification` implements [`classic_vocabulary::Vocabulary`](classic-vocabulary.md) and exposes `Classification::display_label()`. Pure Rust frontends (`classic-tui`, and future `classic-iced`) render update outcomes via `classic_update_core::describe_app_notification` / `describe_app_notification_error*` and validate CTA links through `classic_update_core::resolve_cta_url` (which rejects any non-`https://` scheme and falls back to `DEFAULT_RELEASES_URL`) rather than writing local `Classification` naming tables or prose.

### Cache layout

Cache files live under the platform cache directory via
`classic_path_core::notification_cache_dir(owner, repo)`. The resolver is
namespaced by GitHub `<owner>/<repo>` so a check against repo A cannot
seed repo B's manifest body, ETag, or fallback marker. Owner and repo
segments are validated against the GitHub-allowed character set
(`A-Za-z0-9._-`); any segment containing path separators, traversal
markers (`.`/`..`), whitespace, or characters outside that set is
rejected with a typed `PathError::InvalidPath`. Pre-namespacing caches at
the unscoped `.../app-notification/` location are deliberately ignored
rather than migrated — they are throwaway per-user state and the next
successful check repopulates the new namespaced location.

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

When `fallback.marker` is present and its mtime is within TTL, a subsequent Pages outage re-uses the cached body instead of hitting the Releases API. Past TTL, the next outage re-fetches via Releases and re-seeds both the body and the marker. A successful Pages fetch removes the marker so the body is treated as Pages-authoritative again.

---

## 3. Error contract (CXX bridge)

The C++ bridge propagates the single unified `UpdateError` family (design decision D-05) with notification-specific variants `NotificationFetchFailed`, `NotificationDecode`, `NotificationInstalledVersionParse`, `NotificationCacheIo`. The notification path can also surface shared manifest-validation variants: `ManifestInvalid` when a fetched notification manifest violates cross-field invariants, and `ManifestUnsupportedVersion` when it advertises a newer `manifest_version` major. The shape it exposes follows the established bridge idiom:

| Surface | Error shape |
| --- | --- |
| C++ (CXX) | `NotificationStatusDto { classification = "error", error_message = "<Display>", …empty-string sentinels… }` |

Absence is not a failure: Pages `404 Not Found` plus no matching Releases manifest returns `Ok(NotificationStatus { classification: NotPublished, .. })`. CXX/GUI/CLI use the success string `"not_published"`. It represents a benign outcome and MUST NOT be surfaced as an exception, rejected promise, stderr line, non-zero exit, or warning dialog.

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

### Local dry run

Maintainers can exercise the publish ordering without pushing an `app-notification-v*` tag:

```powershell
cargo xtask app-notification dry-run --workflow-tag app-notification-v9.2.0
```

The dry run validates the workflow tag before reading the source artifact, validates [`CLASSIC Data/app-notification.yaml`](../../CLASSIC%20Data/app-notification.yaml), resolves `published_at` the way the workflow does (`--published-at`, else the local tag's tagger or commit date, else the current UTC time unless `--require-existing-tag` is set), generates the same `manifest.json` bytes as the workflow, stages a local `releases/download/<tag>/manifest.json`, and stages `gh-pages/app-notification/manifest-latest.json` plus `manifest-<tag>.json` under the reported output directory (`--work-dir`, or a preserved temp directory). It then serves those files from localhost and runs the `verify-asset` and `smoke-pages` checks in-process against the staged bytes.

Use `--simulate-release-asset-mismatch` to prove a stale release asset fails before Pages staging, or `--simulate-pages-mismatch` to prove a stale Pages payload fails before the live workflow would clear the prerelease flag. The dry run never creates, edits, deletes, or publishes a GitHub Release, and it never pushes `gh-pages`.

### Rollback

The notification channel is stateless beyond the ETag file, so rollback is trivial:

- *Client side:* delete `<platform-cache>/CLASSIC/app-notification/` and rerun the check.
- *Server side:* delete the `app-notification-v<tag>` release and revert the `gh-pages` commit. The next valid notification publish replaces `manifest-latest.json` atomically (the commit is a single file-change).

No database state, no `.prev` swap, no per-file rollback is required (and none is provided by design).

---

## 5. Relation to the binary-release update check

The notification channel **replaces** the old `GithubClient::get_latest_release` + `has_update` pathway on user-facing surfaces (TUI, CLI `--check-app-update`, GUI `CHECK UPDATES` button + Settings dialog). The old `GithubClient` surface is retained as `#[deprecated]` for compat-only diagnostic tooling; it no longer drives any user-visible update check.

For the native CLI, notification delivery is downstream of typed User Settings policy: a disabled or untrusted Update Check preference never enters the notification channel. This policy gate is separate from notification classifications such as `NotPublished`; disabled means no fetch was attempted, while `NotPublished` is a benign result after both publish channels report absence.

---

## See also

- [`classic-update-core.md`](classic-update-core.md) — full `notification` module surface.
- [`yaml-update-delivery.md`](yaml-update-delivery.md) — the adjacent (payload-carrying) YAML data delivery channel.
- [`error-contract.md`](error-contract.md) — CXX bridge error shape conventions.


## Supported endpoint configuration

Hosts using GitHub-compatible mirrors or an explicit notification manifest can call
`check_app_notification_configured(owner, repo, installed_version, config_json, cache_dir)`.
It is Rust API only: the CXX bridge does not export it, because no frontend calls it
(#309). Return DTOs and typed failure conventions are identical to the default
notification check. All parsing, validation, fallback,
classification, and cache persistence remain in Rust.

`config_json` is a JSON object with optional `github_api_base_url` (default
`https://api.github.com`), `notification_pages_url` (default repository GitHub Pages
manifest), `timeout_ms` (default 30000, inclusive range 1–300000), and `token`
(default null). Unknown fields are rejected. URLs must use HTTP or HTTPS and cannot
contain embedded credentials or fragments. The GitHub API root omits `/repos/...`.
The token is explicit; this operation never loads dotenv or ambient `GITHUB_TOKEN`.
Pages requests retain their 5-second cap and also honor a shorter configured timeout.
Existing default entry points retain their endpoint and credential behavior.

An empty cache directory disables cache reads and writes. A nonempty directory is
caller-owned storage for the existing manifest body, ETag, and fallback marker;
cache behavior is otherwise unchanged. Configuration failures precede network I/O.
Rust callers may construct `UpdateEndpointConfig` directly and use
`GithubClient::with_endpoint_config` when reusing a client for release operations.
