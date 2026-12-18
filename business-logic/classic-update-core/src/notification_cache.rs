//! Per-user App Update Notification cache directory resolver (crate-private).
//!
//! CLASSIC publishes a small JSON manifest describing the current published
//! binary release (see `docs/api/app-update-notification-delivery.md`) and
//! the client fetches it Pages-first with an ETag. The cached body and ETag
//! land under `<cache_root>/CLASSIC/app-notification/<owner>/<repo>/`,
//! structurally disjoint from both **Installation Root** and the YAML Data
//! cache (`<cache_root>/CLASSIC/yaml-cache`).
//!
//! # Location
//!
//! - **Windows** — `%LOCALAPPDATA%\CLASSIC\app-notification\<owner>\<repo>\`,
//!   falling back to `%APPDATA%\CLASSIC\app-notification\<owner>\<repo>\`
//!   when `LOCALAPPDATA` is not set.
//! - **Other targets (source portability)** —
//!   `${XDG_CACHE_HOME:-$HOME/.cache}/CLASSIC/app-notification/<owner>/<repo>/`.

use classic_shared_core::path_core::{PathError, user_cache_root_with_env};
use std::path::PathBuf;

/// The per-user cache subdirectory name, relative to the platform cache root.
const CACHE_SUBDIR: &str = "CLASSIC";

/// The notification-specific cache directory name inside [`CACHE_SUBDIR`].
/// Intentionally distinct from the `yaml-cache/` directory owned by
/// `classic-config-core` so the two caches remain structurally disjoint on disk.
const NOTIFICATION_CACHE_DIR: &str = "app-notification";

/// Defensive cap on owner/repo segment length.
const MAX_SEGMENT_LEN: usize = 100;

/// Resolve the absolute path of the per-user App Update Notification cache
/// directory using a caller-supplied environment lookup closure.
pub(crate) fn notification_cache_dir_with_env<F>(
    owner: &str,
    repo: &str,
    env: F,
) -> Result<PathBuf, PathError>
where
    F: Fn(&str) -> Option<String>,
{
    let owner = validate_segment("owner", owner)?;
    let repo = validate_segment("repo", repo)?;
    let root = cache_root(&env)?;
    Ok(root
        .join(CACHE_SUBDIR)
        .join(NOTIFICATION_CACHE_DIR)
        .join(owner)
        .join(repo))
}

/// Resolve the per-user App Update Notification cache directory and create it
/// (and parents) if missing. Idempotent.
pub(crate) fn ensure_notification_cache_dir_with_env<F>(
    owner: &str,
    repo: &str,
    env: F,
) -> Result<PathBuf, PathError>
where
    F: Fn(&str) -> Option<String>,
{
    let dir = notification_cache_dir_with_env(owner, repo, env)?;
    std::fs::create_dir_all(&dir).map_err(|source| PathError::IoError {
        path: dir.clone(),
        source,
    })?;
    Ok(dir)
}

/// Validate a single owner-or-repo path segment.
fn validate_segment<'a>(label: &str, segment: &'a str) -> Result<&'a str, PathError> {
    if segment.is_empty() {
        return Err(PathError::InvalidPath(format!(
            "notification cache {label} segment must not be empty"
        )));
    }
    if segment.len() > MAX_SEGMENT_LEN {
        return Err(PathError::InvalidPath(format!(
            "notification cache {label} segment exceeds {MAX_SEGMENT_LEN} characters: `{segment}`"
        )));
    }
    if segment == "." || segment == ".." {
        return Err(PathError::InvalidPath(format!(
            "notification cache {label} segment must not be a traversal segment: `{segment}`"
        )));
    }
    if !segment
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    {
        return Err(PathError::InvalidPath(format!(
            "notification cache {label} segment contains characters outside `A-Za-z0-9._-`: `{segment}`"
        )));
    }
    Ok(segment)
}

/// Resolve the shared OS cache root, wording a failure for this cache.
fn cache_root<F>(env: &F) -> Result<PathBuf, PathError>
where
    F: Fn(&str) -> Option<String>,
{
    user_cache_root_with_env(env).map_err(|missing| {
        PathError::InvalidPath(format!(
            "{missing}; cannot resolve notification cache directory"
        ))
    })
}

#[cfg(test)]
#[path = "notification_cache_tests.rs"]
mod tests;
