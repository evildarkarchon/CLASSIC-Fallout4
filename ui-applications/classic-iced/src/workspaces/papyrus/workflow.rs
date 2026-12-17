//! Detached `Papyrus Monitor` workflows: declarative 1 s `Papyrus.0.log` polling subscription
//! backed by `classic-scanlog-core`'s [`PapyrusAnalyzer`] on `SharedTokioExecutor`, detached
//! window creation/focus/close tasks, and close-time `UI.iced.papyrus_window` persistence via
//! [`crate::shell::workflow::commit_iced_state_transition_task`].

use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Duration;

use classic_scanlog_core::{PapyrusAnalyzer, PapyrusError};
use classic_user_settings_core::IcedStateTransition;
use futures::Stream;
use iced::{Size, Subscription, Task, window};

use crate::assets;
use crate::shell::workflow::commit_iced_state_transition_task;

use super::{
    Effect, MIN_PAPYRUS_WINDOW_HEIGHT, MIN_PAPYRUS_WINDOW_WIDTH, Message, PapyrusPollEvent,
    PapyrusWindowSize,
};

/// Polling cadence for live `Papyrus.0.log` monitoring (`1 s`).
pub const PAPYRUS_POLL_INTERVAL: Duration = Duration::from_secs(1);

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

/// Constructs Iced [`window::Settings`] for the detached `Papyrus Monitor` OS window.
#[must_use]
pub fn build_papyrus_window_settings(size: PapyrusWindowSize) -> window::Settings {
    let clamped = PapyrusWindowSize::clamped(size.width, size.height);
    window::Settings {
        size: Size::new(clamped.width as f32, clamped.height as f32),
        min_size: Some(Size::new(
            MIN_PAPYRUS_WINDOW_WIDTH as f32,
            MIN_PAPYRUS_WINDOW_HEIGHT as f32,
        )),
        icon: assets::window_icon(),
        exit_on_close_request: false,
        resizable: true,
        ..window::Settings::default()
    }
}

/// Executes a scoped [`Effect`] from `PapyrusWorkspace` into an Iced [`Task<Message>`].
pub fn execute(effect: Effect) -> Task<Message> {
    match effect {
        Effect::OpenWindow { width, height } => {
            let (_id, open_task) = window::open(build_papyrus_window_settings(PapyrusWindowSize {
                width,
                height,
            }));
            open_task.map(Message::WindowOpened)
        }
        Effect::FocusWindow(id) => {
            Task::batch([window::minimize(id, false), window::gain_focus(id)])
        }
        Effect::CloseWindow(id) => window::close(id),
        Effect::CollectCloseGeometry(id) => {
            window::size(id).map(move |size| Message::CloseGeometryCollected {
                window_id: id,
                width: size.width.round().max(0.0) as u32,
                height: size.height.round().max(0.0) as u32,
            })
        }
        Effect::PersistWindowSize {
            classic_root,
            revision,
            size,
        } => {
            let transition = IcedStateTransition {
                papyrus_window: Some((size.width, size.height)),
                ..IcedStateTransition::default()
            };
            commit_iced_state_transition_task(
                classic_root,
                revision,
                transition,
                true,
                move |result| Message::WindowSizePersisted {
                    size,
                    result: result.map(|opt| opt.map(Box::new)),
                },
            )
        }
    }
}

#[cfg(test)]
#[path = "workflow_tests.rs"]
mod tests;
