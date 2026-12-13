//! Desktop integrations: external HTTPS URL launch, local path open, Windows Explorer
//! `/select` reveal, and retry-hardened `arboard` clipboard writes.
//!
//! Every blocking OS call is wrapped in `tokio::task::spawn_blocking` (running on
//! `SharedTokioExecutor`) so the UI thread never stalls.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use iced::{Task, window};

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

/// Opens a native OS folder picker via `rfd::AsyncFileDialog`, parented to `window_id` when
/// available through `iced::window::run`.
pub fn pick_folder_task<M, F>(
    window_id: Option<window::Id>,
    title: String,
    initial_dir: Option<PathBuf>,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Option<PathBuf>) -> M + Send + 'static,
{
    if let Some(id) = window_id {
        let mut map = Some(map);
        window::run(id, move |handle| {
            let mut dialog = rfd::AsyncFileDialog::new()
                .set_title(title)
                .set_parent(handle);
            if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
                dialog = dialog.set_directory(dir);
            }
            dialog
        })
        .then(move |dialog| match map.take() {
            Some(map) => Task::perform(
                async move { dialog.pick_folder().await.map(|fh| fh.path().to_path_buf()) },
                map,
            ),
            None => Task::none(),
        })
    } else {
        Task::perform(
            async move {
                let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
                if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
                    dialog = dialog.set_directory(dir);
                }
                dialog.pick_folder().await.map(|fh| fh.path().to_path_buf())
            },
            map,
        )
    }
}

/// Opens a native OS multi-file picker via `rfd::AsyncFileDialog`, parented to `window_id` when
/// available through `iced::window::run`, for staging Targeted Crash Log Queue inputs.
pub fn pick_targeted_files_task<M, F>(
    window_id: Option<window::Id>,
    title: String,
    initial_dir: Option<PathBuf>,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Vec<PathBuf>) -> M + Send + 'static,
{
    let build_dialog = move |mut dialog: rfd::AsyncFileDialog| {
        dialog = dialog
            .set_title(title)
            .add_filter("Crash Logs (*.log)", &["log"])
            .add_filter("All Files", &["*"]);
        if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        dialog
    };

    if let Some(id) = window_id {
        let mut map = Some(map);
        window::run(id, move |handle| {
            build_dialog(rfd::AsyncFileDialog::new().set_parent(handle))
        })
        .then(move |dialog| match map.take() {
            Some(map) => Task::perform(
                async move {
                    dialog
                        .pick_files()
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .map(|fh| fh.path().to_path_buf())
                        .collect()
                },
                map,
            ),
            None => Task::none(),
        })
    } else {
        Task::perform(
            async move {
                build_dialog(rfd::AsyncFileDialog::new())
                    .pick_files()
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|fh| fh.path().to_path_buf())
                    .collect()
            },
            map,
        )
    }
}

/// Opens a native OS single-file picker via `rfd::AsyncFileDialog`, parented to `window_id` when
/// available through `iced::window::run`.
pub fn pick_single_file_task<M, F>(
    window_id: Option<window::Id>,
    title: String,
    initial_dir: Option<PathBuf>,
    filter_name: &'static str,
    extensions: &'static [&'static str],
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Option<PathBuf>) -> M + Send + 'static,
{
    let build_dialog = move |mut dialog: rfd::AsyncFileDialog| {
        dialog = dialog
            .set_title(title)
            .add_filter(filter_name, extensions)
            .add_filter("All Files", &["*"]);
        if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        dialog
    };

    if let Some(id) = window_id {
        let mut map = Some(map);
        window::run(id, move |handle| {
            build_dialog(rfd::AsyncFileDialog::new().set_parent(handle))
        })
        .then(move |dialog| match map.take() {
            Some(map) => Task::perform(
                async move { dialog.pick_file().await.map(|fh| fh.path().to_path_buf()) },
                map,
            ),
            None => Task::none(),
        })
    } else {
        Task::perform(
            async move {
                build_dialog(rfd::AsyncFileDialog::new())
                    .pick_file()
                    .await
                    .map(|fh| fh.path().to_path_buf())
            },
            map,
        )
    }
}

/// Opens a native OS multi-file picker for additional FormID SQLite database files (`.db`, `.sqlite`).
pub fn pick_formid_databases_task<M, F>(
    window_id: Option<window::Id>,
    title: String,
    initial_dir: Option<PathBuf>,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: FnOnce(Vec<PathBuf>) -> M + Send + 'static,
{
    let build_dialog = move |mut dialog: rfd::AsyncFileDialog| {
        dialog = dialog
            .set_title(title)
            .add_filter("Database Files (*.db, *.sqlite)", &["db", "sqlite"])
            .add_filter("All Files", &["*"]);
        if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        dialog
    };

    if let Some(id) = window_id {
        let mut map = Some(map);
        window::run(id, move |handle| {
            build_dialog(rfd::AsyncFileDialog::new().set_parent(handle))
        })
        .then(move |dialog| match map.take() {
            Some(map) => Task::perform(
                async move {
                    dialog
                        .pick_files()
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .map(|fh| fh.path().to_path_buf())
                        .collect()
                },
                map,
            ),
            None => Task::none(),
        })
    } else {
        Task::perform(
            async move {
                build_dialog(rfd::AsyncFileDialog::new())
                    .pick_files()
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|fh| fh.path().to_path_buf())
                    .collect()
            },
            map,
        )
    }
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
