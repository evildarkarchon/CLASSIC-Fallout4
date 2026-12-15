//! Debounced filesystem watching subscription backed by `notify-debouncer-mini`.
//!
//! Used by the `Results` workspace to watch Autoscan Report directories (`NonRecursive`,
//! `500 ms` debounce, `EventKindMask::CORE`) and automatically tear down OS watcher threads
//! whenever a scan or shutdown drain is active by returning `Subscription::none()`.

use std::path::PathBuf;
use std::time::Duration;

use iced::Subscription;
use notify_debouncer_mini::notify::{self, EventKindMask, RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{Config, DebounceEventResult, DebouncedEventBatch, new_debouncer_opt};

/// Default debounce window for filesystem change notifications (`500 ms`).
pub const DEFAULT_DEBOUNCE_WINDOW: Duration = Duration::from_millis(500);

/// Creates a declarative Iced [`Subscription`] watching `dirs` (non-recursively) and emitting
/// `()` whenever a debounced change batch or `Rescan` arrives.
///
/// Returns `Subscription::none()` when `paused` is true or `dirs` is empty so OS watcher threads
/// stop cleanly during active scans.
pub fn watch_directories_subscription(dirs: Vec<PathBuf>, paused: bool) -> Subscription<()> {
    if paused || dirs.is_empty() {
        return Subscription::none();
    }

    Subscription::run_with(dirs, |dirs| {
        let dirs = dirs.clone();
        iced::stream::channel(8, async move |mut sender| {
            use futures::SinkExt as _;

            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DebounceEventResult>();
            let notify_config = notify::Config::default().with_event_kinds(EventKindMask::CORE);
            let debouncer_config = Config::default()
                .with_timeout(DEFAULT_DEBOUNCE_WINDOW)
                .with_notify_config(notify_config);

            let mut debouncer = match new_debouncer_opt::<_, RecommendedWatcher>(
                debouncer_config,
                move |res: DebounceEventResult| {
                    let _ = tx.send(res);
                },
            ) {
                Ok(debouncer) => debouncer,
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to initialize directory watcher");
                    futures::future::pending::<()>().await;
                    return;
                }
            };

            for dir in &dirs {
                if let Err(err) = debouncer.watcher().watch(dir, RecursiveMode::NonRecursive) {
                    tracing::warn!(
                        dir = %dir.display(),
                        error = %err,
                        "Failed to watch directory"
                    );
                }
            }

            while let Some(result) = rx.recv().await {
                match result {
                    Ok(DebouncedEventBatch::Events(events)) if !events.is_empty() => {
                        if sender.send(()).await.is_err() {
                            break;
                        }
                    }
                    Ok(DebouncedEventBatch::Rescan) => {
                        if sender.send(()).await.is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!(error = %err, "Directory watcher reported an error");
                    }
                }
            }

            drop(debouncer);
        })
    })
}

#[cfg(test)]
#[path = "watcher_tests.rs"]
mod tests;
