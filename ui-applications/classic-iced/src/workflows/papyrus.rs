//! Declarative 1 s `Papyrus.0.log` polling subscription backed by `classic-scanlog-core`'s
//! [`PapyrusAnalyzer`] running via `tokio::time::interval` + `tokio::task::spawn_blocking` on
//! `SharedTokioExecutor`.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Duration;

use classic_scanlog_core::{PapyrusAnalyzer, PapyrusError, PapyrusStats};
use futures::Stream;
use iced::Subscription;

/// Polling cadence for live `Papyrus.0.log` monitoring (`1 s`).
pub const PAPYRUS_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Incremental events emitted by the detached `Papyrus Monitor` polling subscription.
#[derive(Debug, Clone, PartialEq)]
pub enum PapyrusPollEvent {
    /// Target `Papyrus.0.log` does not exist yet (or was removed while monitoring).
    Waiting,
    /// Successfully attached to `Papyrus.0.log` (initial open or auto-attach after waiting).
    Attached { stats: PapyrusStats },
    /// New lines appended to `Papyrus.0.log`.
    Updated { stats: PapyrusStats },
    /// File shrank / rotated — counters were reset and re-read from the start of the new log.
    Rotated { stats: PapyrusStats },
    /// Non-fatal I/O error inspecting or reading the file; polling continues.
    ReadError(String),
}

/// Stateful per-poll worker wrapping [`PapyrusAnalyzer`] with waiting, auto-attach, and
/// truncation/rotation detection.
pub struct PapyrusMonitorPoller {
    analyzer: PapyrusAnalyzer,
    attached: bool,
    was_waiting: bool,
    reported_waiting: bool,
    last_observed_len: u64,
}

impl PapyrusMonitorPoller {
    /// Creates a new poller targeting `log_path`.
    #[must_use]
    pub fn new(log_path: PathBuf) -> Self {
        Self {
            analyzer: PapyrusAnalyzer::new(log_path),
            attached: false,
            was_waiting: false,
            reported_waiting: false,
            last_observed_len: 0,
        }
    }

    /// Executes one blocking poll step against `Papyrus.0.log`.
    ///
    /// - When the file does not exist yet, emits [`PapyrusPollEvent::Waiting`] once and keeps
    ///   returning `None` until the file appears.
    /// - If the file already existed on first poll, attaches at EOF (`start_monitoring`) so prior
    ///   session history is ignored.
    /// - If the file appears after waiting, auto-attaches from byte 0 (`analyze_full`) so early
    ///   lines written on game launch are captured immediately.
    /// - When an attached file shrinks (`current_len < last_observed_len`), emits
    ///   [`PapyrusPollEvent::Rotated`] with reset counters.
    pub fn poll_once(&mut self) -> Option<PapyrusPollEvent> {
        if !self.attached {
            if !self.analyzer.log_exists() {
                self.was_waiting = true;
                if !self.reported_waiting {
                    self.reported_waiting = true;
                    return Some(PapyrusPollEvent::Waiting);
                }
                return None;
            }

            if self.was_waiting {
                match self.analyzer.analyze_full() {
                    Ok(stats) => {
                        self.attached = true;
                        self.reported_waiting = false;
                        self.last_observed_len = std::fs::metadata(self.analyzer.log_path())
                            .map(|m| m.len())
                            .unwrap_or(0);
                        return Some(PapyrusPollEvent::Attached { stats });
                    }
                    Err(PapyrusError::LogNotFound(_)) => {
                        return None;
                    }
                    Err(err) => return Some(PapyrusPollEvent::ReadError(err.to_string())),
                }
            }

            return match self.analyzer.start_monitoring() {
                Ok(()) => {
                    self.attached = true;
                    self.reported_waiting = false;
                    self.last_observed_len = std::fs::metadata(self.analyzer.log_path())
                        .map(|m| m.len())
                        .unwrap_or(0);
                    Some(PapyrusPollEvent::Attached {
                        stats: self.analyzer.stats().clone(),
                    })
                }
                Err(PapyrusError::LogNotFound(_)) => {
                    self.was_waiting = true;
                    self.reported_waiting = true;
                    Some(PapyrusPollEvent::Waiting)
                }
                Err(err) => Some(PapyrusPollEvent::ReadError(err.to_string())),
            };
        }

        let current_len = match std::fs::metadata(self.analyzer.log_path()) {
            Ok(meta) => meta.len(),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                self.attached = false;
                self.was_waiting = true;
                self.reported_waiting = true;
                self.last_observed_len = 0;
                self.analyzer.reset();
                return Some(PapyrusPollEvent::Waiting);
            }
            Err(err) => {
                return Some(PapyrusPollEvent::ReadError(format!(
                    "Failed to inspect Papyrus log: {err}"
                )));
            }
        };

        let truncated = current_len < self.last_observed_len;

        match self.analyzer.check_for_updates() {
            Ok(None) => None,
            Ok(Some((_new_lines, stats))) => {
                self.last_observed_len = std::fs::metadata(self.analyzer.log_path())
                    .map(|m| m.len())
                    .unwrap_or(current_len);
                if truncated {
                    Some(PapyrusPollEvent::Rotated { stats })
                } else {
                    Some(PapyrusPollEvent::Updated { stats })
                }
            }
            Err(PapyrusError::LogNotFound(_)) => {
                self.attached = false;
                self.was_waiting = true;
                self.reported_waiting = true;
                self.last_observed_len = 0;
                self.analyzer.reset();
                Some(PapyrusPollEvent::Waiting)
            }
            Err(err) => Some(PapyrusPollEvent::ReadError(err.to_string())),
        }
    }
}

#[derive(Hash)]
struct PapyrusPollKey(PathBuf);

/// Declarative Iced [`Subscription`] keyed by the resolved `Papyrus.0.log` path.
///
/// Returns [`Subscription::none`] whenever monitoring is inactive or unconfigured, stopping the
/// background polling loop cleanly on close or stop.
pub fn papyrus_monitor_subscription(log_path: Option<PathBuf>) -> Subscription<PapyrusPollEvent> {
    let Some(path) = log_path else {
        return Subscription::none();
    };
    Subscription::run_with(PapyrusPollKey(path), build_papyrus_stream)
}

fn build_papyrus_stream(key: &PapyrusPollKey) -> impl Stream<Item = PapyrusPollEvent> + use<> {
    let log_path = key.0.clone();
    iced::stream::channel(16, async move |mut sender| {
        use futures::SinkExt as _;

        let mut ticker = tokio::time::interval(PAPYRUS_POLL_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        let mut poller = Some(PapyrusMonitorPoller::new(log_path));

        loop {
            ticker.tick().await;
            let Some(current) = poller.take() else {
                break;
            };
            let Ok((returned, maybe_event)) = tokio::task::spawn_blocking(move || {
                let mut worker = current;
                let event = worker.poll_once();
                (worker, event)
            })
            .await
            else {
                break;
            };
            poller = Some(returned);

            if let Some(event) = maybe_event
                && sender.send(event).await.is_err()
            {
                break;
            }
        }
    })
}

#[cfg(test)]
#[path = "papyrus_tests.rs"]
mod tests;
