use std::path::{Path, PathBuf};
use std::time::Duration;

use classic_scanlog_core::{PapyrusMonitor, PapyrusPollEvent, PapyrusStats};
use classic_shared_core::get_runtime;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::{App, AsyncMessage, Overlay};

/// Polling cadence for live `Papyrus.0.log` monitoring (`1 s`, with an immediate first tick).
pub const PAPYRUS_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Live lifecycle status displayed by `Overlay::PapyrusMonitor`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PapyrusMonitorStatus {
    /// Overlay is closed and polling is inactive.
    #[default]
    Idle,
    /// Neither `Documents Folder` nor an explicit `Papyrus Log Path` is configured in User Settings.
    NotConfigured,
    /// Waiting for `Papyrus.0.log` to appear or re-appear.
    Waiting,
    /// Attached to `Papyrus.0.log` and receiving live updates.
    Monitoring,
    /// `Papyrus.0.log` rotated or truncated; counters were reset.
    Rotated,
    /// Non-fatal I/O error inspecting or reading `Papyrus.0.log`.
    Error(String),
}

struct PapyrusMonitorTask {
    cancel_tx: watch::Sender<bool>,
    handle: JoinHandle<()>,
}

impl PapyrusMonitorTask {
    fn stop(self) {
        // Explicit drop runs `Drop::drop`, which sends the cancellation signal and aborts the task.
        drop(self);
    }
}

/// RAII owner for the active Papyrus Monitor polling task.
///
/// Dropping this handle (either explicitly via [`App::stop_papyrus_monitor`] or automatically when
/// [`App`] is dropped) immediately signals cancellation and aborts the spawned task.
impl Drop for PapyrusMonitorTask {
    fn drop(&mut self) {
        let _ = self.cancel_tx.send(true);
        self.handle.abort();
    }
}

#[derive(Default)]
pub(super) struct PapyrusMonitorState {
    session_seq: u64,
    active_session_id: Option<u64>,
    resolved_path: Option<PathBuf>,
    status: PapyrusMonitorStatus,
    stats: PapyrusStats,
    task: Option<PapyrusMonitorTask>,
}

impl App {
    /// Returns whether the Papyrus Monitor overlay is currently open.
    #[must_use]
    pub fn is_papyrus_monitor_active(&self) -> bool {
        matches!(self.active_overlay, Some(Overlay::PapyrusMonitor))
    }

    /// Returns whether a background Papyrus Monitor polling task is currently active.
    #[must_use]
    pub fn is_papyrus_polling(&self) -> bool {
        self.papyrus_monitor
            .task
            .as_ref()
            .is_some_and(|task| !task.handle.is_finished())
    }

    /// Returns the current Papyrus Monitor lifecycle status.
    #[must_use]
    pub fn papyrus_monitor_status(&self) -> &PapyrusMonitorStatus {
        &self.papyrus_monitor.status
    }

    /// Returns the resolved `Papyrus.0.log` path for the active monitor session, if configured.
    #[must_use]
    pub fn papyrus_monitor_path(&self) -> Option<&Path> {
        self.papyrus_monitor.resolved_path.as_deref()
    }

    /// Returns the latest collected [`PapyrusStats`] for the active monitor session.
    #[must_use]
    pub fn papyrus_monitor_stats(&self) -> &PapyrusStats {
        &self.papyrus_monitor.stats
    }

    /// Returns the active Papyrus Monitor session identifier, if a configured session is active.
    #[must_use]
    pub fn papyrus_monitor_session_id(&self) -> Option<u64> {
        self.papyrus_monitor.active_session_id
    }

    /// Toggles `Overlay::PapyrusMonitor`, starting or stopping live monitoring cleanly.
    pub fn toggle_papyrus(&mut self) {
        if matches!(self.active_overlay, Some(Overlay::PapyrusMonitor)) {
            self.close_overlay();
        } else {
            self.open_papyrus_monitor();
        }
    }

    /// Opens `Overlay::PapyrusMonitor`, resolves the `Papyrus.0.log` path from User Settings, and
    /// spawns a 1 s polling task on the shared Tokio runtime when configured.
    pub fn open_papyrus_monitor(&mut self) {
        self.stop_papyrus_monitor();
        self.active_overlay = Some(Overlay::PapyrusMonitor);

        let Some(log_path) = self
            .settings
            .game_setup_settings()
            .resolved_papyrus_log_path()
        else {
            self.papyrus_monitor.status = PapyrusMonitorStatus::NotConfigured;
            return;
        };

        self.papyrus_monitor.session_seq = self.papyrus_monitor.session_seq.wrapping_add(1);
        let session_id = self.papyrus_monitor.session_seq;
        self.papyrus_monitor.active_session_id = Some(session_id);
        self.papyrus_monitor.resolved_path = Some(log_path.clone());
        self.papyrus_monitor.status = PapyrusMonitorStatus::Waiting;
        self.papyrus_monitor.stats = PapyrusStats::new();

        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let tx = self.async_tx.clone();
        let handle = get_runtime().spawn(async move {
            let mut ticker = tokio::time::interval(PAPYRUS_POLL_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            let mut monitor = Some(PapyrusMonitor::new(log_path));

            loop {
                tokio::select! {
                    biased;
                    changed = cancel_rx.changed() => {
                        if changed.is_err() || *cancel_rx.borrow() {
                            break;
                        }
                    }
                    _ = ticker.tick() => {}
                }

                if *cancel_rx.borrow() {
                    break;
                }

                let Some(current) = monitor.take() else {
                    break;
                };
                let Ok((returned, maybe_event)) = tokio::task::spawn_blocking(move || {
                    let mut active_monitor = current;
                    let event = active_monitor.poll_once();
                    (active_monitor, event)
                })
                .await
                else {
                    break;
                };
                monitor = Some(returned);

                if *cancel_rx.borrow() {
                    break;
                }

                if let Some(event) = maybe_event
                    && tx
                        .send(AsyncMessage::PapyrusPollEvent { session_id, event })
                        .is_err()
                {
                    break;
                }
            }
        });

        self.papyrus_monitor.task = Some(PapyrusMonitorTask { cancel_tx, handle });
    }

    /// Applies one [`PapyrusPollEvent`] from the background polling task when it belongs to the
    /// active session.
    pub(super) fn apply_papyrus_poll_event(&mut self, session_id: u64, event: PapyrusPollEvent) {
        if self.papyrus_monitor.active_session_id != Some(session_id) {
            return;
        }

        match event {
            PapyrusPollEvent::Waiting => {
                self.papyrus_monitor.stats = PapyrusStats::new();
                self.papyrus_monitor.status = PapyrusMonitorStatus::Waiting;
            }
            PapyrusPollEvent::Attached { stats } | PapyrusPollEvent::Updated { stats } => {
                self.papyrus_monitor.stats = stats;
                self.papyrus_monitor.status = PapyrusMonitorStatus::Monitoring;
            }
            PapyrusPollEvent::Rotated { stats } => {
                self.papyrus_monitor.stats = stats;
                self.papyrus_monitor.status = PapyrusMonitorStatus::Rotated;
            }
            PapyrusPollEvent::ReadError(message) => {
                self.papyrus_monitor.status = PapyrusMonitorStatus::Error(message);
            }
        }
    }

    /// Cancels and aborts any active Papyrus Monitor polling task and resets active monitor state.
    pub fn stop_papyrus_monitor(&mut self) {
        if let Some(task) = self.papyrus_monitor.task.take() {
            task.stop();
        }
        self.papyrus_monitor.active_session_id = None;
        self.papyrus_monitor.resolved_path = None;
        self.papyrus_monitor.status = PapyrusMonitorStatus::Idle;
        self.papyrus_monitor.stats = PapyrusStats::new();
    }
}
