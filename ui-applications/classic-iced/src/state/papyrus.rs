//! Detached `Papyrus Monitor` window state: `UI.iced.papyrus_window` geometry tracking,
//! `Papyrus.0.log` path resolution, waiting/attached/rotated status transitions, and live
//! [`PapyrusStats`] projection.

use std::path::PathBuf;

use classic_scanlog_core::PapyrusStats;
use classic_user_settings_core::UserSettings;
use iced::window;

use crate::state::shell::is_iced_state_persist_eligible;
use crate::workflows::papyrus::PapyrusPollEvent;

/// Minimum logical width for the detached Papyrus Monitor window (`380 px`).
pub const MIN_PAPYRUS_WINDOW_WIDTH: u32 = 380;
/// Minimum logical height for the detached Papyrus Monitor window (`320 px`).
pub const MIN_PAPYRUS_WINDOW_HEIGHT: u32 = 320;
/// Default logical width for the detached Papyrus Monitor window (`420 px`).
pub const DEFAULT_PAPYRUS_WINDOW_WIDTH: u32 = 420;
/// Default logical height for the detached Papyrus Monitor window (`360 px`).
pub const DEFAULT_PAPYRUS_WINDOW_HEIGHT: u32 = 360;

/// Persisted/tracked detached Papyrus Monitor window dimensions under `UI.iced.papyrus_window`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PapyrusWindowSize {
    pub width: u32,
    pub height: u32,
}

impl PapyrusWindowSize {
    /// Clamps `width` and `height` to at least `380×320`.
    #[must_use]
    pub fn clamped(width: u32, height: u32) -> Self {
        Self {
            width: width.max(MIN_PAPYRUS_WINDOW_WIDTH),
            height: height.max(MIN_PAPYRUS_WINDOW_HEIGHT),
        }
    }

    /// Projects the initial Papyrus Monitor window size from `UserSettings`, clamped to `>= 380×320`.
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        let size = settings.frontend_state().iced().papyrus_window();
        Self::clamped(size.width(), size.height())
    }
}

/// Resolves the target `Papyrus.0.log` path from typed [`UserSettings`].
///
/// Prefers an explicit `Papyrus Log Path` override when configured; otherwise derives
/// `<documents_root>/Logs/Script/Papyrus.0.log`. Returns `None` when neither is set.
#[must_use]
pub fn resolve_papyrus_log_path(settings: &UserSettings) -> Option<PathBuf> {
    let setup = settings.game_setup_settings();
    if let Some(explicit) = setup.papyrus_log().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(explicit));
    }
    let docs = setup
        .documents_root()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some(
        PathBuf::from(docs)
            .join("Logs")
            .join("Script")
            .join("Papyrus.0.log"),
    )
}

/// Live monitoring status displayed inside the detached `Papyrus Monitor` window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PapyrusMonitorStatus {
    /// Window is closed and polling is inactive.
    Idle,
    /// Neither `documents_root` nor an explicit `Papyrus Log Path` is configured.
    NotConfigured,
    /// Target `Papyrus.0.log` does not exist yet; polling continues every 1 s until it appears.
    Waiting { expected_path: PathBuf },
    /// Attached to `Papyrus.0.log` and tracking live updates.
    Monitoring { path: PathBuf, rotated_notice: bool },
    /// Non-fatal I/O error reading `Papyrus.0.log`; polling continues every 1 s.
    Error { path: PathBuf, message: String },
}

/// Complete UI-thread state for the detached `Papyrus Monitor` OS window.
#[derive(Debug, Clone)]
pub struct PapyrusState {
    pub window_id: Option<window::Id>,
    pub opening: bool,
    pub active: bool,
    pub current_size: PapyrusWindowSize,
    pub persisted_size: PapyrusWindowSize,
    pub resolved_log_path: Option<PathBuf>,
    pub status: PapyrusMonitorStatus,
    pub stats: PapyrusStats,
}

impl PapyrusState {
    /// Initializes detached Papyrus Monitor state from opened `UserSettings`.
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        let initial_size = PapyrusWindowSize::from_settings(settings);
        Self {
            window_id: None,
            opening: false,
            active: false,
            current_size: initial_size,
            persisted_size: initial_size,
            resolved_log_path: resolve_papyrus_log_path(settings),
            status: PapyrusMonitorStatus::Idle,
            stats: PapyrusStats::new(),
        }
    }

    /// Returns `true` when the secondary window is either open or waiting on `window::open`.
    #[must_use]
    pub const fn is_open_or_opening(&self) -> bool {
        self.window_id.is_some() || self.opening
    }

    /// Returns the active `Papyrus.0.log` subscription key while monitoring is active.
    #[must_use]
    pub fn active_poll_path(&self) -> Option<PathBuf> {
        self.active
            .then(|| self.resolved_log_path.clone())
            .flatten()
    }

    /// Transitions state to opening/active using the latest `UserSettings` path resolution and
    /// returns the clamped window dimensions to pass to `window::open`.
    pub fn begin_open(&mut self, settings: &UserSettings) -> PapyrusWindowSize {
        self.opening = true;
        self.active = true;
        self.stats = PapyrusStats::new();
        self.resolved_log_path = resolve_papyrus_log_path(settings);
        self.status = match &self.resolved_log_path {
            Some(path) => PapyrusMonitorStatus::Waiting {
                expected_path: path.clone(),
            },
            None => PapyrusMonitorStatus::NotConfigured,
        };
        self.current_size
    }

    /// Records the OS [`window::Id`] assigned by `window::open`.
    pub fn on_window_opened(&mut self, id: window::Id) {
        self.opening = false;
        self.window_id = Some(id);
    }

    /// Refreshes the resolved `Papyrus.0.log` path after `Settings` or startup intake commits.
    ///
    /// When the resolved path changes while the monitor is open, resets counters and updates
    /// status immediately so `Subscription::run_with` re-keys cleanly onto the new path.
    pub fn sync_from_settings(&mut self, settings: &UserSettings) {
        let next_path = resolve_papyrus_log_path(settings);
        if next_path == self.resolved_log_path {
            return;
        }
        self.resolved_log_path = next_path.clone();
        if self.active {
            self.stats = PapyrusStats::new();
            self.status = match next_path {
                Some(path) => PapyrusMonitorStatus::Waiting {
                    expected_path: path,
                },
                None => PapyrusMonitorStatus::NotConfigured,
            };
        }
    }

    /// Applies one incremental event emitted by the 1 s `PapyrusMonitorPoller` subscription.
    pub fn apply_poll_event(&mut self, event: PapyrusPollEvent) {
        if !self.active {
            return;
        }
        let Some(path) = self.resolved_log_path.clone() else {
            self.status = PapyrusMonitorStatus::NotConfigured;
            return;
        };

        match event {
            PapyrusPollEvent::Waiting => {
                if matches!(self.status, PapyrusMonitorStatus::Monitoring { .. }) {
                    self.stats = PapyrusStats::new();
                }
                self.status = PapyrusMonitorStatus::Waiting {
                    expected_path: path,
                };
            }
            PapyrusPollEvent::Attached { stats } => {
                self.stats = stats;
                self.status = PapyrusMonitorStatus::Monitoring {
                    path,
                    rotated_notice: false,
                };
            }
            PapyrusPollEvent::Updated { stats } => {
                self.stats = stats;
                self.status = PapyrusMonitorStatus::Monitoring {
                    path,
                    rotated_notice: false,
                };
            }
            PapyrusPollEvent::Rotated { stats } => {
                self.stats = stats;
                self.status = PapyrusMonitorStatus::Monitoring {
                    path,
                    rotated_notice: true,
                };
            }
            PapyrusPollEvent::ReadError(message) => {
                self.status = PapyrusMonitorStatus::Error { path, message };
            }
        }
    }

    /// Stops polling immediately (subscription drops on the next frame).
    pub fn stop_monitoring(&mut self) {
        self.active = false;
        self.opening = false;
        self.status = PapyrusMonitorStatus::Idle;
    }

    /// Updates tracked window dimensions when the Papyrus Monitor window is resized.
    pub fn record_resized(&mut self, width: f32, height: f32) {
        self.current_size = PapyrusWindowSize::clamped(
            width.round().max(0.0) as u32,
            height.round().max(0.0) as u32,
        );
    }

    /// Records the final observed integer dimensions on close (clamped to `>= 380×320`).
    pub fn record_close_size(&mut self, width: u32, height: u32) {
        self.current_size = PapyrusWindowSize::clamped(width, height);
    }

    /// Returns `Some(size)` when `UI.iced.papyrus_window` should be persisted on close.
    ///
    /// Skips persistence when `UserSettings` is non-eligible or when the window size has not
    /// changed since startup or last persist.
    #[must_use]
    pub fn changed_size_for_persist(&self, settings: &UserSettings) -> Option<PapyrusWindowSize> {
        if !is_iced_state_persist_eligible(settings) {
            return None;
        }
        (self.current_size != self.persisted_size).then_some(self.current_size)
    }

    /// Updates the persisted baseline after a successful `commit_iced_state_transition`.
    pub fn mark_persisted(&mut self, size: PapyrusWindowSize) {
        self.persisted_size = size;
    }
}

#[cfg(test)]
#[path = "papyrus_tests.rs"]
mod tests;
