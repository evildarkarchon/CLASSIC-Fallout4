//! Per-user single-instance enforcement and Windows named-pipe focus signaling.
//!
//! Uses pure-`std` `File::try_lock()` (stabilized in Rust 1.89, zero `unsafe`) on
//! `%LOCALAPPDATA%\classic\classic-iced\data\classic-iced.instance.lock`. On Windows, when a
//! second instance detects the lock is held, it connects to a per-user Windows named pipe
//! derived from the lock path so the primary instance restores and focuses its main window
//! while the second instance exits silently.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use iced::Subscription;
use sha2::{Digest, Sha256};

/// Filename of the per-user lock file inside `classic-iced`'s local data directory.
pub const INSTANCE_LOCK_FILENAME: &str = "classic-iced.instance.lock";

/// Single-line wire payload sent from a secondary launch to wake the primary window.
#[cfg(windows)]
const FOCUS_SIGNAL_PAYLOAD: &[u8] = b"FOCUS\n";

/// Returns `%LOCALAPPDATA%\classic\classic-iced\data` (or platform equivalent local data dir).
pub fn local_data_dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "classic", "classic-iced")
        .map(|dirs| dirs.data_local_dir().to_path_buf())
}

/// Returns the default per-user instance lock path.
pub fn default_lock_path() -> Option<PathBuf> {
    local_data_dir().map(|dir| dir.join(INSTANCE_LOCK_FILENAME))
}

/// Derives a deterministic, per-user Windows named-pipe path from `lock_path`.
///
/// Using a SHA-256 digest of the lock path scopes the pipe to the current user's local data
/// directory in production and isolates concurrent tests that use distinct temp directories.
pub fn pipe_name_for_lock_path(lock_path: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(lock_path.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    format!(r"\\.\pipe\classic-iced-focus-{hex}")
}

/// Exclusive handle proving this process owns the single-instance lock.
///
/// Dropping the guard closes the underlying file handle and automatically releases the OS lock.
#[derive(Debug)]
pub struct SingleInstanceGuard {
    _file: File,
    lock_path: PathBuf,
    pipe_name: String,
}

impl SingleInstanceGuard {
    /// Returns the lock file path held by this guard.
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }

    /// Returns the per-user named-pipe endpoint associated with this instance.
    pub fn pipe_name(&self) -> &str {
        &self.pipe_name
    }
}

/// Outcome of attempting to acquire the single-instance lock.
#[derive(Debug)]
pub enum AcquireOutcome {
    /// This process is the primary instance; keep the guard alive until process exit.
    Primary(SingleInstanceGuard),
    /// Another instance already holds the lock; includes the pipe name to signal it.
    AlreadyRunning {
        lock_path: PathBuf,
        pipe_name: String,
    },
}

/// Attempts to acquire the single-instance lock at `lock_path`.
pub fn acquire_at(lock_path: impl Into<PathBuf>) -> Result<AcquireOutcome, std::io::Error> {
    let lock_path = lock_path.into();
    if let Some(parent) = lock_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)?;

    let pipe_name = pipe_name_for_lock_path(&lock_path);

    match file.try_lock() {
        Ok(()) => Ok(AcquireOutcome::Primary(SingleInstanceGuard {
            _file: file,
            lock_path,
            pipe_name,
        })),
        Err(TryLockError::WouldBlock) => Ok(AcquireOutcome::AlreadyRunning {
            lock_path,
            pipe_name,
        }),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

/// Signals the running primary instance over its per-user Windows named pipe so it restores
/// and focuses its main window.
///
/// Uses synchronous `std::fs::OpenOptions` (zero `unsafe`, zero extra Tokio runtime) so
/// secondary launches never spin up async infrastructure before exiting.
#[cfg(windows)]
pub fn signal_primary_focus(pipe_name: &str) -> Result<(), std::io::Error> {
    use std::io::Write as _;
    use std::thread;
    use std::time::Duration;

    const ERROR_PIPE_BUSY: i32 = 231;
    const MAX_ATTEMPTS: usize = 10;

    let mut last_err = None;
    for attempt in 0..MAX_ATTEMPTS {
        match OpenOptions::new().write(true).open(pipe_name) {
            Ok(mut pipe) => {
                pipe.write_all(FOCUS_SIGNAL_PAYLOAD)?;
                pipe.flush()?;
                return Ok(());
            }
            Err(err)
                if err.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempt + 1 < MAX_ATTEMPTS =>
            {
                last_err = Some(err);
                thread::sleep(Duration::from_millis(50));
            }
            Err(err) => return Err(err),
        }
    }

    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "focus named pipe remained busy",
        )
    }))
}

/// Non-Windows fallback: named-pipe focus signaling is Windows-only.
#[cfg(not(windows))]
pub fn signal_primary_focus(_pipe_name: &str) -> Result<(), std::io::Error> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "named-pipe focus signaling is only supported on Windows",
    ))
}

/// Creates an Iced [`Subscription`] that listens on `pipe_name` for secondary-launch focus
/// signals and emits `()` whenever a valid signal arrives.
#[cfg(windows)]
pub fn focus_signal_subscription(pipe_name: Option<String>) -> Subscription<()> {
    let Some(pipe_name) = pipe_name else {
        return Subscription::none();
    };

    Subscription::run_with(pipe_name, |name| {
        let pipe_name = name.clone();
        iced::stream::channel(8, async move |mut sender| {
            use futures::SinkExt as _;
            use tokio::io::AsyncReadExt as _;
            use tokio::net::windows::named_pipe::ServerOptions;

            let mut server = match ServerOptions::new()
                .first_pipe_instance(true)
                .create(&pipe_name)
            {
                Ok(server) => server,
                Err(first_err) => match ServerOptions::new().create(&pipe_name) {
                    Ok(server) => server,
                    Err(err) => {
                        tracing::warn!(
                            pipe = %pipe_name,
                            first_error = %first_err,
                            error = %err,
                            "Failed to create single-instance focus named pipe; focus signaling disabled"
                        );
                        futures::future::pending::<()>().await;
                        return;
                    }
                },
            };

            loop {
                if let Err(err) = server.connect().await {
                    tracing::warn!(pipe = %pipe_name, error = %err, "Focus named pipe accept failed");
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    match ServerOptions::new().create(&pipe_name) {
                        Ok(next) => {
                            server = next;
                            continue;
                        }
                        Err(recreate_err) => {
                            tracing::warn!(
                                pipe = %pipe_name,
                                error = %recreate_err,
                                "Could not recreate focus named pipe"
                            );
                            futures::future::pending::<()>().await;
                            return;
                        }
                    }
                }

                let mut connected = server;
                // Prepare the next listening instance immediately so back-to-back launches succeed.
                server = match ServerOptions::new().create(&pipe_name) {
                    Ok(next) => next,
                    Err(err) => {
                        tracing::warn!(
                            pipe = %pipe_name,
                            error = %err,
                            "Failed to recreate focus named pipe listener"
                        );
                        futures::future::pending::<()>().await;
                        return;
                    }
                };

                let mut buf = [0u8; 64];
                match connected.read(&mut buf).await {
                    Ok(n) if n > 0 => {
                        let text = std::str::from_utf8(&buf[..n]).unwrap_or("");
                        if text.trim() == "FOCUS" {
                            let _ = sender.send(()).await;
                        }
                    }
                    Ok(_) => {
                        // A bare connect/close also indicates a secondary launch wakeup.
                        let _ = sender.send(()).await;
                    }
                    Err(err) => {
                        tracing::debug!(pipe = %pipe_name, error = %err, "Focus pipe read error");
                    }
                }
            }
        })
    })
}

/// Non-Windows stub for [`focus_signal_subscription`].
#[cfg(not(windows))]
pub fn focus_signal_subscription(_pipe_name: Option<String>) -> Subscription<()> {
    Subscription::none()
}

#[cfg(test)]
#[path = "single_instance_tests.rs"]
mod tests;
