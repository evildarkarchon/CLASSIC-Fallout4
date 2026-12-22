# `classic-web-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-web-core/`](../../business-logic/classic-web-core).

Crate metadata:

- Crate: `classic-web-core`
- Description: `Curated Fallout 4 links and safe URI classification for CLASSIC`

`classic-web-core` is a lean, zero-internal-dependency pure-Rust crate that owns CLASSIC's single-sourced table of curated Fallout 4 modding/support articles and CLASSIC's shared `url::Url`-backed safe-link validation and classification policy ([ADR-0029](../adr/0029-collapse-web-and-message-core-seams.md)). It performs no HTTP requests and owns no async runtime state.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this crate when you need to:

- read the single-sourced list of 9 curated Fallout 4 modding and support resources (`ArticleCategory`, `CuratedArticle`, `CURATED_ARTICLES`, `curated_articles()`) with their static `title`, `url`, `host`, `category`, and `description`
- validate and canonicalize external `https:` URLs before passing them to an OS shell (`validate_https_url`)
- classify user-activated links (such as Autoscan Report Markdown links) into either a canonical `https:` URL or a resolved local `file:` filesystem path while rejecting unsafe schemes, relative paths, and empty or root-only `file:` URIs (`classify_safe_link`)

Do not use this crate for:

- making HTTP requests or managing network clients (use `classic-update-core` for first-party update channels)
- opening URLs or local files in the OS shell (shell dispatch stays in frontends)
- storing frontend-specific presentation styling (for example, uppercase badge casing or layout grids remain frontend **Display Layout**)

Note on CXX bridge status: `cpp-bindings/classic-cpp-bridge/src/links.rs` exposes the consumer-driven `classic::links` surface (`curated_articles` and `classify_safe_link`) for `classic-gui`'s Articles tab and `MarkdownViewer` safe-link guard ([ADR-0029](../adr/0029-collapse-web-and-message-core-seams.md)). `classic::web` (`pub mod web`, `web.rs`, `web_get_user_agent`) remains permanently retired and locked in `forbiddenExports` under [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md) and [ADR-0018](../adr/0018-deepened-first-party-update-channels.md).

---

## Module And API Map

The entire public surface lives at the crate root (`src/lib.rs`); there are no public submodules.

### Safe-link types and functions

- `SafeLinkTarget` — classified safe destination (`Https(String)` or `File(PathBuf)`)
- `LinkError` — typed `thiserror::Error` for link validation and classification failures
- `validate_https_url(raw: &str) -> Result<String, LinkError>` — validates and canonicalizes an `https:` URL with a non-empty host
- `classify_safe_link(raw: &str) -> Result<SafeLinkTarget, LinkError>` — classifies a URI as `SafeLinkTarget::Https` or `SafeLinkTarget::File`

### Curated article types, constants, and functions

- `ArticleCategory` — typed semantic category (`Guide`, `Mod`, `Source`, `Tool`) with `pub const fn label(self) -> &'static str`
- `CuratedArticle` — `Copy` static record `{ title, url, host, category, description }`
- `CURATED_ARTICLES` — static `[CuratedArticle; 9]` array in canonical 3×3 row-major order
- `curated_articles() -> &'static [CuratedArticle; 9]` — `const` accessor for `CURATED_ARTICLES`

---

## Public API Surface

### `SafeLinkTarget`

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafeLinkTarget {
    Https(String),
    File(PathBuf),
}
```

- `Https(String)` carries the canonical normalized URL returned by `url::Url` (lowercased scheme and host, whitespace trimmed).
- `File(PathBuf)` carries a resolved local filesystem path produced by `url::Url::to_file_path()`.

### `LinkError`

```rust
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum LinkError {
    Empty,
    InvalidUrl { input: String, source: url::ParseError },
    UnsupportedScheme { scheme: String, input: String },
    MissingHost { input: String },
    InvalidFilePath { input: String },
}
```

Behavior:

- `Empty` — input is empty or whitespace-only.
- `InvalidUrl` — `url::Url::parse` failed (for example, malformed syntax, `https://`, or relative paths such as `relative/path.md`).
- `UnsupportedScheme` — parsed scheme is not permitted (`validate_https_url` allows only `https`; `classify_safe_link` allows only `https` and `file`). Rejects `http:`, `ftp:`, `javascript:`, `mailto:`, `ms-msdt:`, `data:`, and all other schemes.
- `MissingHost` — an `https:` URL parsed without a non-empty host.
- `InvalidFilePath` — a `file:` URI failed `to_file_path()` conversion or resolved to an empty or root-only path (such as `file://`, `file:///`, `file://localhost/`, or a Windows drive root `file:///C:/`).

### `validate_https_url(raw: &str) -> Result<String, LinkError>`

Trims leading/trailing whitespace, parses with `url::Url::parse`, requires the `https` scheme and a non-empty host, and returns the canonical normalized URL string (for example, `"  HTTPS://rsms.me/inter/  "` normalizes to `"https://rsms.me/inter/"`).

### `classify_safe_link(raw: &str) -> Result<SafeLinkTarget, LinkError>`

Trims whitespace, parses with `url::Url::parse`, and dispatches by scheme:

- `https` -> enforces a non-empty host and returns `SafeLinkTarget::Https(canonical_url)`.
- `file` -> resolves via `url::Url::to_file_path()`, handling percent-decoding, `localhost`, query/fragment stripping, Windows drive letters (`file:///C:/...` -> `C:\...`), and Windows UNC paths (`file://server/share/file.md` -> `\\server\share\file.md`), while explicitly rejecting empty and root-only paths on all platforms.
- Any other scheme -> returns `LinkError::UnsupportedScheme`.

### `ArticleCategory` and `CuratedArticle`

`ArticleCategory` (`Debug, Clone, Copy, PartialEq, Eq, Hash`) defines four semantic categories with title-case labels via `pub const fn label(self) -> &'static str`:

- `ArticleCategory::Guide` -> `"Guide"`
- `ArticleCategory::Mod` -> `"Mod"`
- `ArticleCategory::Source` -> `"Source"`
- `ArticleCategory::Tool` -> `"Tool"`

Frontends apply any case transformation needed by their own **Display Layout** (for example, `classic-iced` renders uppercase pill badges via `article.category.label().to_ascii_uppercase()`).

`CuratedArticle` (`Debug, Clone, Copy, PartialEq, Eq, Hash`) holds static metadata for each resource:

- `title: &'static str`
- `url: &'static str`
- `host: &'static str`
- `category: ArticleCategory`
- `description: &'static str`

`CURATED_ARTICLES` and `curated_articles()` expose the 9 curated Fallout 4 modding and support resources in canonical 3×3 row-major order:

| # | Title | Category | Host | URL |
|---|---|---|---|---|
| 1 | `BUFFOUT 4 INSTALLATION` | `Guide` | `www.nexusmods.com` | `https://www.nexusmods.com/fallout4/articles/3115` |
| 2 | `FALLOUT 4 SETUP TIPS` | `Guide` | `www.nexusmods.com` | `https://www.nexusmods.com/fallout4/articles/4141` |
| 3 | `IMPORTANT PATCHES LIST` | `Guide` | `www.nexusmods.com` | `https://www.nexusmods.com/fallout4/articles/3769` |
| 4 | `BUFFOUT 4 NEXUS` | `Mod` | `www.nexusmods.com` | `https://www.nexusmods.com/fallout4/mods/47359` |
| 5 | `CLASSIC NEXUS` | `Mod` | `www.nexusmods.com` | `https://www.nexusmods.com/fallout4/mods/56255` |
| 6 | `CLASSIC GITHUB` | `Source` | `github.com` | `https://github.com/evildarkarchon/CLASSIC-Fallout4` |
| 7 | `DDS TEXTURE SCANNER` | `Tool` | `www.nexusmods.com` | `https://www.nexusmods.com/fallout4/mods/71588` |
| 8 | `BETHINI PIE` | `Tool` | `www.nexusmods.com` | `https://www.nexusmods.com/site/mods/631` |
| 9 | `WRYE BASH` | `Tool` | `www.nexusmods.com` | `https://www.nexusmods.com/fallout4/mods/20032` |

---

## Dependencies And Consumers

Direct dependencies (zero internal workspace dependencies):

- `url` (workspace) — WHATWG URL parsing, canonicalization, and `file:` URI to `PathBuf` resolution
- `thiserror` (workspace) — `LinkError` derive and display formatting

Current consumers:

- `cpp-bindings/classic-cpp-bridge` (`classic::links` in `src/links.rs`) — exposes `curated_articles()` (`CuratedArticleDto { title, url, description }`) and `classify_safe_link(uri)` (`ClassifiedLinkDto { kind: SafeLinkKind, target, error }`) for `classic-gui`'s Articles tab and `MarkdownViewer` link guard
- `ui-applications/classic-iced` — consumes `curated_articles()` (with `category`, `description`, and `host`) for the Articles workspace, `validate_https_url` for desktop URL launching, and `classify_safe_link` / `SafeLinkTarget` for Results Markdown links
- `ui-applications/classic-tui` — consumes `CURATED_ARTICLES` for the Articles tab, `validate_https_url` for `open_url_default`, and `classify_safe_link` / `SafeLinkTarget` for **Autoscan Report** Markdown link routing (`results_open_link_index`)

---

## Retired Legacy Surface (ADR-0029)

Under [ADR-0029](../adr/0029-collapse-web-and-message-core-seams.md), the zero-caller legacy helper surface (`WebError`, `WebResult`, `CLASSIC_VERSION`, `USER_AGENT_PREFIX`, `get_user_agent`, `get_user_agent_with_suffix`, `validate_url`, `is_valid_url`, `extract_domain`, `ModSite`, `join_url`, `build_url_with_query`) and unused dependencies (`classic-shared-core`, `anyhow`, `serde`, `serde_json`) were retired and locked in `tests/fixtures/crash_log_scan_run/manifest.json` (`forbiddenExports`).

---

## Usage Example

```rust
use classic_web_core::{
    SafeLinkTarget,
    classify_safe_link,
    curated_articles,
    validate_https_url,
};

let articles = curated_articles();
assert_eq!(articles.len(), 9);
assert_eq!(articles[0].category.label(), "Guide");

let normalized = validate_https_url("  HTTPS://rsms.me/inter/  ")?;
assert_eq!(normalized, "https://rsms.me/inter/");

match classify_safe_link(articles[5].url)? {
    SafeLinkTarget::Https(url) => assert_eq!(url, articles[5].url),
    SafeLinkTarget::File(_) => unreachable!(),
}

# Ok::<(), classic_web_core::LinkError>(())
```

---

## Contributor Notes

- Keep `CURATED_ARTICLES` in canonical 3×3 row-major order; unit tests enforce non-empty metadata, canonical `https:` URLs, unique URLs, and agreement between each static `host` field and `Url::parse(url).host_str()`.
- Never reintroduce any of the 12 retired symbols (even in comments inside `src/lib.rs`), as `cargo xtask scan-run-contract` guards `forbiddenExports`.
- Update this guide whenever `CuratedArticle`, `ArticleCategory`, `SafeLinkTarget`, `LinkError`, or safe-link validation rules change.
