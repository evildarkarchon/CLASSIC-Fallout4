//! Desktop integrations: external HTTPS URL launch, local path open, Windows Explorer
//! `/select` reveal, retry-hardened `arboard` clipboard writes, and a unified parameterized
//! native OS file/folder picker adapter.
//!
//! Every blocking OS call is wrapped in `tokio::task::spawn_blocking` (running on
//! `SharedTokioExecutor`) so the UI thread never stalls.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;
use std::thread;
use std::time::Duration;

use iced::{Task, window};

/// File extension filter attached to a native file-picker dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFilter {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

impl FileFilter {
    /// Standard catch-all filter appended after domain-specific extension filters.
    pub const ALL_FILES: Self = Self {
        name: "All Files",
        extensions: &["*"],
    };
}

/// Selection mode for a native OS file or folder dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    /// Select a single directory (`rfd::AsyncFileDialog::pick_folder`).
    Folder,
    /// Select a single file (`rfd::AsyncFileDialog::pick_file`).
    SingleFile,
    /// Select one or more files (`rfd::AsyncFileDialog::pick_files`).
    MultipleFiles,
}

/// Parameterized request describing a native OS file or folder picker dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerRequest {
    pub kind: PickerKind,
    pub title: String,
    pub initial_dir: Option<PathBuf>,
    pub filters: Vec<FileFilter>,
}

impl PickerRequest {
    /// Builds a folder-picker request.
    #[must_use]
    pub fn folder(title: impl Into<String>, initial_dir: Option<PathBuf>) -> Self {
        Self {
            kind: PickerKind::Folder,
            title: title.into(),
            initial_dir,
            filters: Vec::new(),
        }
    }

    /// Builds a single-file picker request with a primary extension filter plus `All Files`.
    #[must_use]
    pub fn single_file(
        title: impl Into<String>,
        initial_dir: Option<PathBuf>,
        filter_name: &'static str,
        extensions: &'static [&'static str],
    ) -> Self {
        Self {
            kind: PickerKind::SingleFile,
            title: title.into(),
            initial_dir,
            filters: vec![
                FileFilter {
                    name: filter_name,
                    extensions,
                },
                FileFilter::ALL_FILES,
            ],
        }
    }

    /// Builds a multi-file picker request with a primary extension filter plus `All Files`.
    #[must_use]
    pub fn multiple_files(
        title: impl Into<String>,
        initial_dir: Option<PathBuf>,
        filter_name: &'static str,
        extensions: &'static [&'static str],
    ) -> Self {
        Self {
            kind: PickerKind::MultipleFiles,
            title: title.into(),
            initial_dir,
            filters: vec![
                FileFilter {
                    name: filter_name,
                    extensions,
                },
                FileFilter::ALL_FILES,
            ],
        }
    }

    /// Appends an additional [`FileFilter`] to the dialog request.
    #[must_use]
    pub fn with_filter(mut self, filter: FileFilter) -> Self {
        self.filters.push(filter);
        self
    }
}

/// Outcome produced by [`pick_dialog_task`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerResult {
    /// Selected folder or single file (`None` when the user cancelled).
    Single(Option<PathBuf>),
    /// Selected files for a multi-file picker (empty when the user cancelled).
    Multiple(Vec<PathBuf>),
}

impl PickerResult {
    /// Extracts a single selected path (`None` if cancelled or empty).
    #[must_use]
    pub fn into_single(self) -> Option<PathBuf> {
        match self {
            Self::Single(path) => path,
            Self::Multiple(mut paths) => {
                if paths.is_empty() {
                    None
                } else {
                    Some(paths.swap_remove(0))
                }
            }
        }
    }

    /// Extracts all selected paths (empty if cancelled).
    #[must_use]
    pub fn into_multiple(self) -> Vec<PathBuf> {
        match self {
            Self::Single(path) => path.into_iter().collect(),
            Self::Multiple(paths) => paths,
        }
    }
}

/// Validates that a remote URL uses the `https://` scheme before passing it to the OS shell.
pub fn validate_https_url(url: &str) -> Result<&str, String> {
    let trimmed = url.trim();
    if trimmed.len() <= "https://".len() {
        return Err(format!(
            "Refused to open empty or malformed URL: `{trimmed}`"
        ));
    }
    let Some(prefix) = trimmed.get(..8) else {
        return Err(format!("Refused to open non-HTTPS URL: `{trimmed}`"));
    };
    if !prefix.eq_ignore_ascii_case("https://") {
        return Err(format!(
            "Refused to open non-HTTPS URL scheme (expected https://): `{trimmed}`"
        ));
    }
    Ok(trimmed)
}

/// Opens a validated `https://` URL in the user's default browser via `open::that_detached`
/// (`shellexecute-on-windows`).
pub fn open_https_url_blocking(url: &str) -> Result<(), String> {
    let validated = validate_https_url(url)?;
    open::that_detached(validated).map_err(|err| format!("Failed to open `{validated}`: {err}"))
}

/// Opens a local file or folder directly via `open::that_detached`, falling back to its existing
/// parent directory if the target itself does not exist.
pub fn open_path_blocking(path: &Path) -> Result<(), String> {
    if path.exists() {
        return open::that_detached(path)
            .map_err(|err| format!("Failed to open `{}`: {err}", path.display()));
    }
    if let Some(parent) = path.parent()
        && parent.exists()
    {
        return open::that_detached(parent)
            .map_err(|err| format!("Failed to open parent folder `{}`: {err}", parent.display()));
    }
    Err(format!("Path does not exist: `{}`", path.display()))
}

/// Reveals `path` in Windows Explorer (`explorer.exe /select,"<path>"` using
/// `CommandExt::raw_arg`) when `path` is an existing file, falling back to opening the parent
/// directory on missing targets, Explorer launch failure, or non-Windows platforms.
#[cfg(windows)]
pub fn reveal_path_blocking(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt as _;

    if path.is_dir() {
        return open::that_detached(path)
            .map_err(|err| format!("Failed to open folder `{}`: {err}", path.display()));
    }

    if path.exists() {
        let native = path.display().to_string();
        let arg = format!("/select,\"{native}\"");
        match Command::new("explorer.exe").raw_arg(arg).spawn() {
            Ok(_) => return Ok(()),
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "explorer.exe /select failed; falling back to opening parent directory"
                );
            }
        }
    }

    if let Some(parent) = path.parent()
        && parent.exists()
    {
        return open::that_detached(parent)
            .map_err(|err| format!("Failed to open parent folder `{}`: {err}", parent.display()));
    }

    Err(format!("Path does not exist: `{}`", path.display()))
}

/// Non-Windows fallback for [`reveal_path_blocking`]: opens the directory (or parent directory).
#[cfg(not(windows))]
pub fn reveal_path_blocking(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        return open::that_detached(path)
            .map_err(|err| format!("Failed to open folder `{}`: {err}", path.display()));
    }
    if let Some(parent) = path.parent()
        && parent.exists()
    {
        return open::that_detached(parent)
            .map_err(|err| format!("Failed to open parent folder `{}`: {err}", parent.display()));
    }
    Err(format!("Path does not exist: `{}`", path.display()))
}

/// Writes `text` to the system clipboard via `arboard`, retrying up to 5 times with 5 ms pauses
/// to absorb transient Windows clipboard lock contention.
pub fn write_clipboard_blocking(text: &str) -> Result<(), String> {
    const MAX_ATTEMPTS: usize = 5;
    const RETRY_DELAY: Duration = Duration::from_millis(5);

    let mut last_error = String::new();
    for attempt in 0..MAX_ATTEMPTS {
        match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_error = err.to_string();
                if attempt + 1 < MAX_ATTEMPTS {
                    thread::sleep(RETRY_DELAY);
                }
            }
        }
    }
    Err(format!("Failed to write to clipboard: {last_error}"))
}

/// Dispatches an external `https://` URL launch on a blocking worker thread.
pub fn open_https_url_task<M, F>(url: String, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<(), String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || open_https_url_blocking(&url))
                .await
                .unwrap_or_else(|err| Err(format!("URL launch worker failed: {err}")))
        },
        map,
    )
}

/// Dispatches opening a local file or directory on a blocking worker thread.
pub fn open_path_task<M, F>(path: PathBuf, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<(), String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || open_path_blocking(&path))
                .await
                .unwrap_or_else(|err| Err(format!("Path open worker failed: {err}")))
        },
        map,
    )
}

/// Dispatches revealing a path in the OS file manager on a blocking worker thread.
pub fn reveal_path_task<M, F>(path: PathBuf, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<(), String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || reveal_path_blocking(&path))
                .await
                .unwrap_or_else(|err| Err(format!("Reveal path worker failed: {err}")))
        },
        map,
    )
}

/// Dispatches an `arboard` clipboard write on a blocking worker thread.
pub fn write_clipboard_task<M, F>(text: String, map: F) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Result<(), String>) -> M + Send + 'static,
{
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || write_clipboard_blocking(&text))
                .await
                .unwrap_or_else(|err| Err(format!("Clipboard worker failed: {err}")))
        },
        map,
    )
}

/// Opens a native OS file or folder picker via `rfd::AsyncFileDialog`, parented to `window_id`
/// when available through `iced::window::run`.
///
/// Workspaces call this single parameterized adapter directly with their own message mapper,
/// eliminating global picker-target lookup tables in `App`.
pub fn pick_dialog_task<M, F>(
    window_id: Option<window::Id>,
    request: PickerRequest,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(PickerResult) -> M + Send + 'static,
{
    let PickerRequest {
        kind,
        title,
        initial_dir,
        filters,
    } = request;

    if let Some(id) = window_id {
        let mut map = Some(map);
        window::run(id, move |handle| {
            configure_dialog(
                rfd::AsyncFileDialog::new().set_parent(handle),
                title,
                initial_dir,
                filters,
            )
        })
        .then(move |dialog| match map.take() {
            Some(map) => Task::perform(run_dialog(dialog, kind), map),
            None => Task::none(),
        })
    } else {
        Task::perform(
            async move {
                let dialog =
                    configure_dialog(rfd::AsyncFileDialog::new(), title, initial_dir, filters);
                run_dialog(dialog, kind).await
            },
            map,
        )
    }
}

fn configure_dialog(
    mut dialog: rfd::AsyncFileDialog,
    title: String,
    initial_dir: Option<PathBuf>,
    filters: Vec<FileFilter>,
) -> rfd::AsyncFileDialog {
    dialog = dialog.set_title(title);
    for filter in filters {
        dialog = dialog.add_filter(filter.name, filter.extensions);
    }
    if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog
}

async fn run_dialog(dialog: rfd::AsyncFileDialog, kind: PickerKind) -> PickerResult {
    match kind {
        PickerKind::Folder => {
            PickerResult::Single(dialog.pick_folder().await.map(|fh| fh.path().to_path_buf()))
        }
        PickerKind::SingleFile => {
            PickerResult::Single(dialog.pick_file().await.map(|fh| fh.path().to_path_buf()))
        }
        PickerKind::MultipleFiles => PickerResult::Multiple(
            dialog
                .pick_files()
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|fh| fh.path().to_path_buf())
                .collect(),
        ),
    }
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
