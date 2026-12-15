//! Async & filesystem workflows for the `Results` workspace: report discovery, encoding-aware
//! loading + CommonMark normalization, permanent file deletion, local `file:` link opening (with
//! parent-folder fallback), directory watcher delegation, multi-frame Markdown chunk scheduling,
//! and scoped [`execute`].

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use classic_scan_presentation::normalize_report_content;
use classic_scanlog_core::report_discovery::{
    DiscoveredReport, discover_reports, read_report_file_sync,
};
use classic_user_settings_core::UserSettings;
use iced::widget::{Id, operation};
use iced::{Subscription, Task};

use crate::shell::workflow::delay_task;

use super::view::RESULTS_SEARCH_INPUT_ID;
use super::{Effect, Message, normalized_path_key, watcher};

pub use super::{ResultsLinkTarget, classify_results_link, parse_file_uri};

/// Duration a non-blocking inline Results notice remains visible before auto-clearing.
pub const RESULTS_NOTICE_AUTO_CLEAR_DELAY: Duration = Duration::from_secs(5);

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

    let mut push_if_existing_abs_dir = |raw: &str| {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_absolute() && path.is_dir() {
                push_unique(path);
            }
        }
    };

    push_if_existing_abs_dir(session_custom_scan_input);
    if let Some(saved_custom) = settings.crash_log_scan_settings().custom_scan_input() {
        push_if_existing_abs_dir(saved_custom);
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

/// Executes a single pure [`Effect`] emitted by [`super::ResultsWorkspace::reduce`], returning
/// an Iced [`Task`] scoped to [`Message`].
pub fn execute(effect: Effect) -> Task<Message> {
    match effect {
        Effect::DiscoverReports { generation, dirs } => {
            discover_reports_task(dirs, move |scanned_dirs, reports| Message::Discovered {
                generation,
                scanned_dirs,
                reports,
            })
        }
        Effect::LoadReport { path, generation } => {
            let path_clone = path.clone();
            load_report_task(path, move |result| Message::ReportLoaded {
                generation,
                path: path_clone,
                result,
            })
        }
        Effect::ScheduleMarkdownChunkTick { generation } => {
            schedule_markdown_chunk_tick(generation, Message::RenderChunkTick)
        }
        Effect::DeleteReport { path } => {
            let path_clone = path.clone();
            delete_report_task(path, move |result| Message::ReportDeleted {
                path: path_clone,
                result,
            })
        }
        Effect::OpenFileLink(path) => open_file_link_task(path, Message::FileLinkOpened),
        Effect::ScheduleNoticeClear { generation } => delay_task(
            RESULTS_NOTICE_AUTO_CLEAR_DELAY,
            Message::ClearNotice(generation),
        ),
        Effect::FocusSearchInput => operation::focus(Id::new(RESULTS_SEARCH_INPUT_ID)),
    }
}

#[cfg(test)]
#[path = "workflow_tests.rs"]
mod tests;
