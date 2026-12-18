# `classic-update-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-update-core/`](../../business-logic/classic-update-core).

Crate metadata:

- Crate: `classic-update-core`
- Description: `Pure Rust business logic for auto-update system`

This crate owns CLASSIC's deep first-party update interface ([ADR-0018](../adr/0018-deepened-first-party-update-channels.md)) covering both **App Update Notification** (payload-free binary release notifications with validated `https://` call-to-action URLs) and the **YAML Data Update Channel** (manual, user-reviewed check, apply gated by an immutable **YAML Data Update Approval**, and synchronous one-step rollback).

Async operations do not own or create a Tokio runtime. In this repository, callers run them on CLASSIC's single shared runtime from [`classic-shared-core`](classic-shared-core.md). Rollback and rollback-confirmation calls are synchronous local-only operations.

Reference: [`AGENTS.md`](../../AGENTS.md), [ADR-0018](../adr/0018-deepened-first-party-update-channels.md), [ADR-0019](../adr/0019-consolidate-durable-publication.md).

---

## Purpose And Scope

Use this crate when you need to:

- check **App Update Notification** for a newer CLASSIC binary release or deprecated client version without downloading binary assets
- check the **YAML Data Update Channel** for compatible updates against an explicit **Installation Root**
- apply user-reviewed **YAML Data** updates authorized by a **YAML Data Update Approval**
- synchronously roll back **YAML Data** updates by one `.prev` generation
- render Rust-owned **Display Content** and frozen **Vocabulary Tokens** for update status, confirmations, and errors across `classic-iced`, `classic-tui`, and `classic-cpp-bridge`
- exercise both channels against local HTTP servers and isolated temp caches through `UpdateChannel::custom(UpdateOverrides)` without mutating process environment variables
- verify publish-time manifest and cache-filename rules in `xtask` agreement tests via `classic_update_core::contract`

Do not use this crate for:

- owning or constructing a second Tokio runtime
- lenient Fallout/game-version parsing; this crate uses strict SemVer (`semver`) for binary release versions and `SchemaVersion` for YAML Data schema compatibility
- arbitrary third-party GitHub repository queries (`GithubClient` and generic multi-repo channel mechanics are crate-private under ADR-0018)
- downloading or installing CLASSIC binary executables (App Update Notification is strictly payload-free)
- selecting or loading **Installed YAML Data** directly (owned by [`classic-config-core`](classic-config-core.md))

---

## Module And API Map

The crate exposes four public modules (`channel`, `contract`, `display`, `error`) and re-exports the everyday runtime surface at the crate root. Internal mechanics (`clock`, `github`, `manifest_fetch`, `notification`, `notification_cache`, `yaml_update`) are `pub(crate)`.

### Root-level API (`classic_update_core::*`)

#### Tier 1 — Zero-setup production free functions

Production defaults own first-party repository coordinates (`evildarkarchon/CLASSIC-Fallout4`), tag prefixes (`app-notification-v`, `yaml-data-v`), canonical Pages URLs, an internally pooled `reqwest::Client` (`OnceLock`), disjoint OS local app-data caching, and opportunistic process `GITHUB_TOKEN` (no `dotenvy`).

- `pub async fn check_app_updates(installed_version: &str) -> AppUpdateCheck`
- `pub async fn check_yaml_data_updates(installation_root: &Path, enabled: bool) -> YamlDataCheck`
- `pub async fn apply_yaml_data_updates(installation_root: &Path, enabled: bool, approval: &YamlDataUpdateApproval) -> YamlDataApply`
- `pub fn rollback_yaml_data_updates() -> YamlDataRollback` *(synchronous — local disk I/O only)*
- `pub fn yaml_rollback_confirmation() -> YamlOperationConfirmation` *(synchronous)*

#### Tier 2 — Uniform process-env-free override seam (`channel`)

- `UpdateChannel` — custom channel handle constructed via `UpdateChannel::custom(overrides: UpdateOverrides) -> Result<Self>` (validates URLs and timeout `1ms..=300_000ms` upfront before any I/O; never reads `GITHUB_TOKEN` or OS cache env vars implicitly). Exposes the same four operations as Tier 1:
  - `pub async fn check_app_updates(&self, installed_version: &str) -> AppUpdateCheck`
  - `pub async fn check_yaml_data_updates(&self, installation_root: &Path, enabled: bool) -> YamlDataCheck`
  - `pub async fn apply_yaml_data_updates(&self, installation_root: &Path, enabled: bool, approval: &YamlDataUpdateApproval) -> YamlDataApply`
  - `pub fn rollback_yaml_data_updates(&self) -> YamlDataRollback` *(synchronous)*
- `UpdateOverrides` — configuration struct with `releases_base_url: String`, `app_notification_pages_url: Option<String>`, `yaml_data_pages_url: Option<String>`, `asset_download_base_url: Option<String>` (production pins `https://github.com`; override permits local HTTP test servers for full apply downloads), `timeout: Duration`, `token: Option<String>`, and `cache: UpdateCacheOverride`. Builders: `Default`, `for_local_server`, `with_cache_root`, `with_notification_cache`, `without_cache`, `with_timeout`, `with_token`.
- `UpdateCacheOverride` — `{ user_cache_root: Option<PathBuf>, app_notification_cache: NotificationCacheOverride }`. Redirects `classic-config-core` inspection and YAML cache writes (`<root>/CLASSIC/yaml-cache`) via pure env closures across check, apply, and rollback without mutating process env vars.
- `NotificationCacheOverride` — `UnderUserCacheRoot`, `ExplicitDir(PathBuf)`, or `Disabled`.

#### Total outcome return structs

Every channel operation returns a total value instead of splitting `Result<Report, UpdateError>` from separate `describe_*` helpers. Callers branch on the `Copy` **Vocabulary Token** enum, render `display` verbatim (all display structs are `Clone + PartialEq + Eq` for direct MVU storage), and optionally inspect typed errors:

- `AppUpdateCheck` — `pub outcome: AppUpdateOutcome`, `pub display: AppNotificationDisplayContent`, `pub latest_version: Option<String>`, `pub published_at: Option<String>`, `pub min_supported_version: Option<String>`, and `pub fn error(&self) -> Option<&UpdateError>`.
- `YamlDataCheck` — `pub outcome: YamlCheckOutcome`, `pub display: YamlCheckDisplayContent`, `pub approval: Option<YamlDataUpdateApproval>`, and `pub fn error(&self) -> Option<&UpdateError>`.
- `YamlDataApply` — `pub outcome: YamlApplyOutcome`, `pub display: YamlApplyDisplayContent`, and `pub fn error(&self) -> Option<&UpdateError>`.
- `YamlDataRollback` — `pub outcome: YamlRollbackOutcome`, `pub display: YamlRollbackDisplayContent`, and `pub fn errors(&self) -> &[(String, UpdateError)]`.

#### YAML Data Update Approval

- `ApprovedYamlFile { pub name: String, pub sha256: String }`
- `YamlDataUpdateApproval` — immutable, review-bound record with private fields enforcing non-empty `release_tag`, non-empty unique Windows-normalized basenames, exclusion of **Local Ignore YAML Data** (`CLASSIC Ignore.yaml`), and 64-hex SHA-256 digests:
  - `YamlDataUpdateApproval::try_from_parts(release_tag: String, files: Vec<ApprovedYamlFile>) -> Result<Self>`
  - `release_tag(&self) -> &str`
  - `files(&self) -> &[ApprovedYamlFile]`
  - `len(&self) -> usize`, `is_empty(&self) -> bool`
  - `confirmation(&self) -> YamlOperationConfirmation`

#### Vocabulary enums

All six enums implement [`classic_vocabulary::Vocabulary`](classic-vocabulary.md) (frozen snake_case **Vocabulary Tokens** via `as_str()`, human-facing **Display Labels** via `label()` and `display_label()`, plus serde `snake_case`):

| Enum | Vocabulary Tokens |
| --- | --- |
| `Classification` | `up_to_date`, `update_available`, `deprecated_client`, `unknown`, `not_published` |
| `UpdateDisplaySeverity` | `info`, `notice`, `warning`, `failure`, `success` |
| `AppUpdateOutcome` | `up_to_date`, `update_available`, `deprecated_client`, `unknown`, `not_published`, `failed` (`classification(self) -> Option<Classification>`, `From<Classification>`) |
| `YamlCheckOutcome` | `disabled`, `up_to_date`, `update_available`, `unknown`, `failed` |
| `YamlApplyOutcome` | `installed`, `partial_failure`, `failed`, `no_changes`, `disabled`, `stale_approval` |
| `YamlRollbackOutcome` | `rolled_back`, `partial_failure`, `no_previous_version`, `failed` |

#### Display Content structs (`display` + root re-exports)

All structs derive `Clone + PartialEq + Eq`. The former 14 standalone `describe_*` functions are retired.

- `AppNotificationDisplayContent` — `severity`, `outcome`, `classification`, `label`, `headline`, `detail_lines`, `cta_url` (`Some(validated https:// URL)` iff `is_actionable`), `is_actionable`
- `YamlCheckDisplayContent`, `YamlCompatibleFileSummary`, `YamlIncompatibleFileSummary`
- `YamlOperationConfirmation` (`title`, `summary`, `detail_lines`)
- `YamlApplyDisplayContent` (`severity`, `outcome`, `headline`, `detail_lines`, `installed_lines`, `failed_lines`, `requires_recheck`)
- `YamlRollbackDisplayContent`, `YamlRollbackFailureSummary`

#### Error & metadata

- `UpdateError` — crate-wide error enum (re-exported from `error`)
- `Result<T>` — `std::result::Result<T, UpdateError>`
- `VERSION` — crate package version from Cargo metadata (`env!("CARGO_PKG_VERSION")`)

### Public submodule: `contract`

Narrow Rust-only publish-rule validators pinned internally to first-party repository coordinates, exposed solely so `xtask` dev-dependency agreement tests verify publisher/client parity without re-exposing internal manifest structs or HTTP clients:

- `classic_update_core::contract::validate_app_notification_manifest_json(bytes: &[u8]) -> Result<()>`
- `classic_update_core::contract::validate_yaml_data_manifest_json(bytes: &[u8]) -> Result<()>`
- `classic_update_core::contract::validate_yaml_cache_file_name(name: &str) -> Result<()>`

---

## Error Handling Model

`UpdateError` covers transport, validation, manifest, staleness, and cache failures:

- Client/HTTP/parsing: `ClientBuild(reqwest::Error)`, `HttpError(reqwest::Error)`, `JsonError(serde_json::Error)`, `VersionError(semver::Error)`, `UrlError(url::ParseError)`, `GithubError(String)`, `RateLimitExceeded(Option<std::time::Duration>)`, `NotFound(String)`, `Timeout`, `Generic(String)`
- YAML Data manifest & apply gates: `ManifestInvalid { reason }`, `ManifestUnsupportedVersion { found, max_supported }`, `ChecksumMismatch { file, expected, actual }`, `UpdateCheckDisabled`, `DecisionStale { approved, manifest }`, `DecisionDigestStale { release_tag, file, approved_sha256, manifest_sha256 }`
- App Update Notification (design D-05): `NotificationFetchFailed { pages_error, releases_error }`, `NotificationDecode { field }`, `NotificationInstalledVersionParse { input, source }`, `NotificationCacheIo { path, source }`

For Tier-1 and Tier-2 operations, operational errors are folded into the returned total outcome struct (`outcome == *::Failed`, `*::Disabled`, or `*::StaleApproval`) alongside Rust-authored `display` content and retained for typed inspection via `.error()` / `.errors()`. `UpdateChannel::custom(overrides)` and `YamlDataUpdateApproval::try_from_parts(...)` return `Result<Self>` directly because configuration and approval-invariant failures precede any operation.

See [`error-contract.md`](error-contract.md) for the CXX bridge projection.

---

## Cache Locality, Credentials, And Runtime

- **Disjoint OS caches:** **App Update Notification** caching (`notification_cache`, relocated privately from `classic-path-core` under ADR-0018) stores `manifest-latest.json`, `manifest.etag`, and `fallback.marker` under `<user_cache_root>/CLASSIC/app-notification/evildarkarchon/CLASSIC-Fallout4`, structurally disjoint from **Installation Root** and the **YAML Data** cache (`<user_cache_root>/CLASSIC/yaml-cache`, owned by `classic-config-core`).
- **Best-effort Durable Publication for manifest caches ([ADR-0019](../adr/0019-consolidate-durable-publication.md)):** `manifest-latest.json`, `manifest.etag`, and `fallback.marker` writes for both **App Update Notification** and the **YAML Data Update Channel** route through `classic_durable_publication::publish(..., &LockPolicy::none())` with no on-disk lock files. Persistence remains strictly best-effort: publication errors and `Durability::Unknown` outcomes (explicitly consumed via `Publication::into_durability()`) log warnings without failing valid update checks, and body-write failures preserve stale-ETag and fallback-marker cleanup.
- **Explicit Installation Root:** `check_yaml_data_updates` and `apply_yaml_data_updates` require an explicit `&Path` **Installation Root** and reject an empty root upfront (after the `enabled == false` short-circuit) before any I/O.
- **Credentials & env hygiene:** `dotenvy` is removed. Production Tier-1 reads `GITHUB_TOKEN` opportunistically for GitHub Releases fallback headroom (never transmitted to Pages or release-asset downloads). `UpdateChannel::custom` never reads `GITHUB_TOKEN` or OS cache env vars unless explicitly configured in `UpdateOverrides`.
- **Single shared runtime:** Async operations run on callers' shared Tokio runtime (`classic_shared_core::get_runtime()`). `rollback_yaml_data_updates` and `yaml_rollback_confirmation` are synchronous and perform no network or runtime work.

---

## Important Dependencies And Related Crates

Direct workspace dependencies:

- [`classic-config-core`](classic-config-core.md) — Installed YAML Data inspection, schema ranges, YAML cache directory, and atomic install / rollback
- [`classic-durable-publication`](classic-durable-publication.md) — crash-safe best-effort `publish(..., &LockPolicy::none())` for `manifest-latest.json`, `manifest.etag`, and `fallback.marker` ([ADR-0019](../adr/0019-consolidate-durable-publication.md))
- [`classic-shared-core`](classic-shared-core.md) — OS cache root (`path_core::user_cache_root_with_env`) and `SchemaVersion` / `SchemaCompat`
- [`classic-vocabulary`](classic-vocabulary.md) — `Vocabulary` trait implemented by all six outcome/severity enums

Note: `classic-update-core` no longer depends on `classic-path-core` or `dotenvy` (ADR-0018).

Related consumers:

- [`ui-applications/classic-iced`](../../ui-applications/classic-iced) and [`ui-applications/classic-tui`](../../ui-applications/classic-tui) — direct Rust consumers of Tier-1 free functions and **Display Content**
- [`cpp-bindings/classic-cpp-bridge/src/update.rs`](../../cpp-bindings/classic-cpp-bridge/src/update.rs) — thin five-export `classic::update` adapter for `classic-cli` and `classic-gui`
- [`xtask`](../../xtask) — dev-dependency publish-rule agreement tests against `classic_update_core::contract::*`

---

## Usage Example

```rust,no_run
use std::path::Path;
use classic_update_core::{
    AppUpdateOutcome, apply_yaml_data_updates, check_app_updates, check_yaml_data_updates,
    rollback_yaml_data_updates,
};

# async fn example() {
let app = check_app_updates("9.2.0").await;
if app.outcome == AppUpdateOutcome::UpdateAvailable {
    println!("{}", app.display.headline);
    if let Some(url) = &app.display.cta_url {
        println!("See: {url}");
    }
}

let root = Path::new("/path/to/CLASSIC");
let check = check_yaml_data_updates(root, true).await;
if let Some(approval) = check.approval {
    let confirmation = approval.confirmation();
    println!("{}: {}", confirmation.title, confirmation.summary);
    let applied = apply_yaml_data_updates(root, true, &approval).await;
    println!("{}", applied.display.headline);
}

let rolled_back = rollback_yaml_data_updates();
println!("{}", rolled_back.display.headline);
# }
```

For local HTTP tests without touching ambient environment variables or OS caches:

```rust,no_run
use std::path::Path;
use classic_update_core::{UpdateChannel, UpdateOverrides};

# async fn test_example(server_url: &str, temp_cache: &Path, install_root: &Path) -> classic_update_core::Result<()> {
let channel = UpdateChannel::custom(
    UpdateOverrides::for_local_server(server_url).with_cache_root(temp_cache),
)?;
let check = channel.check_yaml_data_updates(install_root, true).await;
println!("outcome={:?}", check.outcome);
# Ok(())
# }
```

---

## Retired Exports (ADR-0018)

The following legacy public symbols are retired or made crate-private (`tests/fixtures/crash_log_scan_run/manifest.json` locks them out of `src/lib.rs`):

- `GithubClient` (and deprecated `get_latest_release` / `has_update`), `GithubRelease`, `GithubAsset` — crate-private or removed
- `check_yaml_update`, `apply_yaml_update`, `apply_yaml_update_with_decision`, `rollback_yaml_update` — crate-private or removed (generic seam retired from public interface)
- `check_app_notification`, `check_app_notification_with`, `check_app_notification_with_env`, `check_app_notification_configured` — replaced by `check_app_updates` and `UpdateChannel::custom`
- `UpdateCheckConfig`, `ApprovedUpdate` — replaced by explicit `(installation_root, enabled)` arguments and immutable `YamlDataUpdateApproval`
- Standalone `describe_*` helpers — folded directly into total outcome structs (`AppUpdateCheck`, `YamlDataCheck`, `YamlDataApply`, `YamlDataRollback`) and `YamlDataUpdateApproval::confirmation()` / `yaml_rollback_confirmation()`
