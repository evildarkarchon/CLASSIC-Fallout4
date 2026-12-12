//! Async workflows for the `Results` workspace: report discovery, encoding-aware loading +
//! CommonMark normalization, permanent file deletion, `https:` / `file:` link validation &
//! opening (with parent-folder fallback), directory watcher delegation, and multi-frame Markdown
//! chunk scheduling.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use classic_scan_presentation::normalize_report_content;
use classic_scanlog_core::report_discovery::{
    DiscoveredReport, discover_reports, read_report_file_sync,
};
use classic_user_settings_core::UserSettings;
use iced::{Subscription, Task};

use crate::state::results::normalized_path_key;
use crate::workflows::{desktop, watcher};

/// Classified safe link destination from a Results Markdown click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultsLinkTarget {
    Https(String),
    File(PathBuf),
}

/// Outcome of opening a local `file:` link via `open::that_detached`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOpenOutcome {
    OpenedTarget,
    OpenedParentFallback {
        missing_target: PathBuf,
        opened_parent: PathBuf,
    },
}

/// Collects deduplicated directories to scan for `*-AUTOSCAN.md` reports:
/// `<Installation Root>/Crash Logs`, any configured Custom Scan Folder (in-memory or saved), and
/// any parent directories of session-generated reports.
#[must_use]
pub fn collect_report_directories(
    classic_root: &Path,
    settings: &UserSettings,
    session_custom_scan_input: &str,
    extra_dirs: &[PathBuf],
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();

    let mut push_unique = |candidate: PathBuf| {
        if candidate.as_os_str().is_empty() {
            return;
        }
        let key = normalized_path_key(&candidate);
        if seen.insert(key) {
            dirs.push(candidate);
        }
    };

    push_unique(classic_root.join("Crash Logs"));

    let session_trimmed = session_custom_scan_input.trim();
    if !session_trimmed.is_empty() {
        let path = PathBuf::from(session_trimmed);
        if path.is_absolute() && path.is_dir() {
            push_unique(path);
        }
    }

    if let Some(saved_custom) = settings.crash_log_scan_settings().custom_scan_input() {
        let trimmed = saved_custom.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_absolute() && path.is_dir() {
                push_unique(path);
            }
        }
    }

    for extra in extra_dirs {
        push_unique(extra.clone());
    }

    dirs
}

/// Filters [`collect_report_directories`] to currently existing directories suitable for
/// `notify-debouncer-mini` watching.
#[must_use]
pub fn collect_watchable_directories(
    classic_root: &Path,
    settings: &UserSettings,
    session_custom_scan_input: &str,
    extra_dirs: &[PathBuf],
) -> Vec<PathBuf> {
    collect_report_directories(
        classic_root,
        settings,
        session_custom_scan_input,
        extra_dirs,
    )
    .into_iter()
    .filter(|dir| dir.is_dir())
    .collect()
}

/// Declarative directory watcher [`Subscription`] for the Results workspace (`500 ms` debounce,
/// `NonRecursive`, `EventKindMask::CORE`), returning `Subscription::none()` while any scan is in
/// progress so OS watcher threads stop cleanly during scans and resume afterward.
pub fn results_watcher_subscription(dirs: Vec<PathBuf>, paused: bool) -> Subscription<()> {
    watcher::watch_directories_subscription(dirs, paused)
}

/// Synchronously discovers `*-AUTOSCAN.md` reports newest-first across `dirs`.
#[must_use]
pub fn discover_reports_blocking(dirs: &[PathBuf]) -> Vec<DiscoveredReport> {
    discover_reports(dirs)
}

/// Dispatches non-blocking report discovery on a worker thread via `tokio::task::spawn_blocking`.
pub fn discover_reports_task<M, F>(dirs: Vec<PathBuf>, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Vec<PathBuf>, Vec<DiscoveredReport>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            let dirs_clone = dirs.clone();
            let reports =
                tokio::task::spawn_blocking(move || discover_reports_blocking(&dirs_clone))
                    .await
                    .unwrap_or_default();
            (dirs, reports)
        },
        move |(scanned_dirs, reports)| map(scanned_dirs, reports),
    )
}

/// Synchronously reads an Autoscan Report with encoding detection (UTF-8/BOM/Windows-1252) and
/// normalizes it for CommonMark parsing via `classic_scan_presentation::normalize_report_content`.
pub fn load_and_normalize_report_blocking(path: &Path) -> Result<String, String> {
    let raw = read_report_file_sync(path)
        .map_err(|err| format!("Failed to read `{}`: {err}", path.display()))?;
    Ok(normalize_report_content(&raw))
}

/// Dispatches encoding-aware report reading and CommonMark normalization via `spawn_blocking`.
pub fn load_report_task<M, F>(path: PathBuf, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<String, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || load_and_normalize_report_blocking(&path))
                .await
                .unwrap_or_else(|err| Err(format!("Report loader worker failed: {err}")))
        },
        map,
    )
}

/// Permanently deletes `path` via `std::fs::remove_file`.
pub fn delete_report_blocking(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path)
        .map_err(|err| format!("Failed to delete `{}`: {err}", path.display()))
}

/// Dispatches permanent report deletion via `spawn_blocking`.
pub fn delete_report_task<M, F>(path: PathBuf, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<(), String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || delete_report_blocking(&path))
                .await
                .unwrap_or_else(|err| Err(format!("Report delete worker failed: {err}")))
        },
        map,
    )
}

/// Yields briefly on `SharedTokioExecutor` before advancing the next `~128 KB` Markdown chunk of
/// a `> 256 KB` report.
pub fn schedule_markdown_chunk_tick<M>(
    generation: u64,
    map: impl FnOnce(u64) -> M + Send + 'static,
) -> Task<M>
where
    M: Send + 'static,
{
    Task::perform(
        async move {
            tokio::time::sleep(Duration::from_millis(1)).await;
        },
        move |()| map(generation),
    )
}

/// Classifies a Markdown link URI into a safe `https:` URL or local `file:` path, rejecting all
/// other URI schemes (`http:`, `javascript:`, `ms-msdt:`, `ftp:`, etc.).
pub fn classify_results_link(uri: &str) -> Result<ResultsLinkTarget, String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err("Refused to open empty link.".to_string());
    }

    if let Some(prefix) = trimmed.get(..8)
        && prefix.eq_ignore_ascii_case("https://")
    {
        let validated = desktop::validate_https_url(trimmed)?;
        return Ok(ResultsLinkTarget::Https(validated.to_string()));
    }

    if let Some(prefix) = trimmed.get(..5)
        && prefix.eq_ignore_ascii_case("file:")
    {
        let path = parse_file_uri(trimmed)?;
        return Ok(ResultsLinkTarget::File(path));
    }

    Err(format!(
        "Refused to open unsupported link scheme (only https: and file: links are allowed): `{trimmed}`"
    ))
}

/// Parses a `file:` URI into a local [`PathBuf`], handling percent-decoding, `localhost`,
/// Windows drive letters (`/C:/...` -> `C:\...`), and Windows UNC paths (`file://server/share/...`).
pub fn parse_file_uri(uri: &str) -> Result<PathBuf, String> {
    let trimmed = uri.trim();
    let Some(rest) = trimmed
        .get(..5)
        .filter(|prefix| prefix.eq_ignore_ascii_case("file:"))
        .map(|_| &trimmed[5..])
    else {
        return Err(format!("Not a file: URI: `{trimmed}`"));
    };

    // Strip optional query / fragment suffix.
    let without_suffix = rest.split(['?', '#']).next().unwrap_or(rest);

    let raw_path = if let Some(after_slashes) = without_suffix.strip_prefix("//") {
        if let Some(after_localhost) = after_slashes
            .get(..10)
            .filter(|s| s.eq_ignore_ascii_case("localhost/"))
            .map(|_| &after_slashes[9..])
        {
            after_localhost.to_string()
        } else if after_slashes.starts_with('/') {
            after_slashes.to_string()
        } else if !after_slashes.is_empty() {
            // UNC authority (e.g. file://server/share/file.md)
            #[cfg(windows)]
            {
                let decoded = percent_decode(after_slashes)?;
                let unc = format!(r"\\{}", decoded.replace('/', r"\"));
                if unc.trim_matches('\\').is_empty() {
                    return Err(format!("Malformed empty file: URI: `{trimmed}`"));
                }
                return Ok(PathBuf::from(unc));
            }
            #[cfg(not(windows))]
            {
                format!("/{after_slashes}")
            }
        } else {
            return Err(format!("Malformed empty file: URI: `{trimmed}`"));
        }
    } else {
        without_suffix.to_string()
    };

    let decoded = percent_decode(&raw_path)?;
    if decoded.is_empty() || decoded == "/" {
        return Err(format!("Malformed empty file: URI: `{trimmed}`"));
    }

    #[cfg(windows)]
    {
        let normalized = strip_leading_slash_for_windows_drive(&decoded).replace('/', r"\");
        if normalized.is_empty() {
            return Err(format!("Malformed empty file: URI: `{trimmed}`"));
        }
        Ok(PathBuf::from(normalized))
    }
    #[cfg(not(windows))]
    {
        Ok(PathBuf::from(decoded))
    }
}

#[cfg(windows)]
fn strip_leading_slash_for_windows_drive(path: &str) -> &str {
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        &path[1..]
    } else {
        path
    }
}

fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).map_err(|_| format!("Invalid UTF-8 in file: URI path `{input}`"))
}

const fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Opens a local `file:` link target via `open::that_detached`, falling back to opening its
/// existing parent directory when the target does not exist and reporting the fallback cleanly.
pub fn open_file_link_blocking(path: &Path) -> Result<FileOpenOutcome, String> {
    if path.exists() {
        open::that_detached(path)
            .map_err(|err| format!("Failed to open `{}`: {err}", path.display()))?;
        return Ok(FileOpenOutcome::OpenedTarget);
    }

    if let Some(parent) = path.parent()
        && parent.exists()
    {
        open::that_detached(parent)
            .map_err(|err| format!("Failed to open parent folder `{}`: {err}", parent.display()))?;
        return Ok(FileOpenOutcome::OpenedParentFallback {
            missing_target: path.to_path_buf(),
            opened_parent: parent.to_path_buf(),
        });
    }

    Err(format!("Path does not exist: `{}`", path.display()))
}

/// Dispatches opening a local `file:` link target on a blocking worker thread.
pub fn open_file_link_task<M, F>(path: PathBuf, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<FileOpenOutcome, String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || open_file_link_blocking(&path))
                .await
                .unwrap_or_else(|err| Err(format!("File link worker failed: {err}")))
        },
        map,
    )
}

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;
