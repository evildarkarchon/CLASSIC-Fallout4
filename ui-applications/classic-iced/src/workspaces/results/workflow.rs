//! Async & filesystem workflows for the `Results` workspace: report discovery, encoding-aware
//! loading + CommonMark normalization, permanent file deletion, local `file:` link opening (with
//! parent-folder fallback), directory watcher delegation, multi-frame Markdown chunk scheduling,
//! and scoped [`execute`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use classic_scan_presentation::normalize_report_content;
use classic_scanlog_core::report_discovery::{
    CatalogRefreshBatch, CatalogRefreshPlan, read_report_file_sync,
};
use iced::widget::{Id, operation};
use iced::{Subscription, Task};

use crate::shell::workflow::delay_task;

use super::view::RESULTS_SEARCH_INPUT_ID;
use super::{Effect, Message, watcher};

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

/// Declarative directory watcher [`Subscription`] for the Results workspace (`500 ms` debounce,
/// `NonRecursive`, `EventKindMask::CORE`), returning `Subscription::none()` while any scan is in
/// progress so OS watcher threads stop cleanly during scans and resume afterward.
pub fn results_watcher_subscription(dirs: Vec<PathBuf>, paused: bool) -> Subscription<()> {
    watcher::watch_directories_subscription(dirs, paused)
}

/// Dispatches non-blocking catalog refresh on a worker thread via `tokio::task::spawn_blocking`.
pub fn refresh_catalog_task<M, F>(plan: CatalogRefreshPlan, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(CatalogRefreshBatch) -> M + Send + 'static,
{
    Task::perform(
        async move {
            let fallback = plan.clone();
            tokio::task::spawn_blocking(move || plan.execute())
                .await
                .unwrap_or_else(|_| fallback.execute())
        },
        map,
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
        Effect::DiscoverReports(plan) => refresh_catalog_task(plan, Message::Discovered),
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
