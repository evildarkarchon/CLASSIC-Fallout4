//! Detached `Papyrus Monitor` vertical workspace: `UI.iced.papyrus_window` geometry tracking,
//! `Papyrus.0.log` path resolution, waiting/attached/rotated status transitions, live
//! [`PapyrusStats`] projection, scoped MVU reducer, 1 s polling workflow, and 2×3 KPI window view.

pub mod view;
pub mod workflow;

use std::path::{Path, PathBuf};

use classic_scanlog_core::PapyrusStats;
use classic_user_settings_core::{Revision, UserSettings};
use iced::{Size, Subscription, window};

use crate::shell::signal::{SettingsSection, SettingsUpdateSource, ShellSignal};
use crate::shell::state::is_iced_state_persist_eligible;

/// Window title rendered on the detached `Papyrus Monitor` OS window.
pub const PAPYRUS_WINDOW_TITLE: &str = "CLASSIC — Papyrus Monitor";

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

/// Read-only shell context supplied to [`PapyrusWorkspace::reduce`].
#[derive(Debug, Clone, Copy)]
pub struct PapyrusContext<'a> {
    pub classic_root: &'a Path,
    pub settings: &'a UserSettings,
    pub shutting_down: bool,
}

/// Scoped MVU messages owned by the detached `Papyrus Monitor` workspace.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    OpenOrFocus,
    WindowOpened(window::Id),
    WindowResized(Size),
    PollEvent(PapyrusPollEvent),
    StopMonitoring,
    OpenSettingsPaths,
    CloseGeometryCollected {
        window_id: window::Id,
        width: u32,
        height: u32,
    },
    WindowSizePersisted {
        size: PapyrusWindowSize,
        result: Result<Option<Box<UserSettings>>, String>,
    },
}

/// Pure side-effect intents emitted by [`PapyrusWorkspace`] and executed by [`workflow::execute`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    OpenWindow {
        width: u32,
        height: u32,
    },
    FocusWindow(window::Id),
    CloseWindow(window::Id),
    CollectCloseGeometry(window::Id),
    PersistWindowSize {
        classic_root: PathBuf,
        revision: Revision,
        size: PapyrusWindowSize,
    },
}

/// Combined effects and cross-workspace shell signals returned by [`PapyrusWorkspace`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub effects: Vec<Effect>,
    pub signals: Vec<ShellSignal>,
}

impl Outcome {
    /// Creates an empty outcome carrying neither effects nor shell signals.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            effects: Vec::new(),
            signals: Vec::new(),
        }
    }

    /// Creates an outcome carrying a single workspace [`Effect`].
    #[must_use]
    pub fn with_effect(effect: Effect) -> Self {
        Self {
            effects: vec![effect],
            signals: Vec::new(),
        }
    }

    /// Creates an outcome carrying a single [`ShellSignal`].
    #[must_use]
    pub fn with_signal(signal: ShellSignal) -> Self {
        Self {
            effects: Vec::new(),
            signals: vec![signal],
        }
    }
}

/// Complete UI-thread state and pure reducer for the detached `Papyrus Monitor` OS window.
#[derive(Debug, Clone)]
pub struct PapyrusWorkspace {
    pub window_id: Option<window::Id>,
    pub opening: bool,
    pub active: bool,
    pub current_size: PapyrusWindowSize,
    pub persisted_size: PapyrusWindowSize,
    pub resolved_log_path: Option<PathBuf>,
    pub status: PapyrusMonitorStatus,
    pub stats: PapyrusStats,
}

impl PapyrusWorkspace {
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

    /// Returns whether live Papyrus monitoring is currently active.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Returns `true` when the secondary window is either open or waiting on `window::open`.
    #[must_use]
    pub const fn is_open_or_opening(&self) -> bool {
        self.window_id.is_some() || self.opening
    }

    /// Returns the detached `Papyrus Monitor` window's Iced [`window::Id`], when open.
    #[must_use]
    pub const fn window_id(&self) -> Option<window::Id> {
        self.window_id
    }

    /// Returns the detached window title string.
    #[must_use]
    pub const fn title(&self) -> &'static str {
        PAPYRUS_WINDOW_TITLE
    }

    /// Returns the active `Papyrus.0.log` subscription key while monitoring is active.
    #[must_use]
    pub fn active_poll_path(&self) -> Option<PathBuf> {
        self.active
            .then(|| self.resolved_log_path.clone())
            .flatten()
    }

    /// Returns the declarative 1 s `Papyrus.0.log` polling [`Subscription`] mapped to [`Message`].
    pub fn subscription(&self) -> Subscription<Message> {
        workflow::papyrus_monitor_subscription(self.active_poll_path()).map(Message::PollEvent)
    }

    /// Refreshes the resolved `Papyrus.0.log` path after `Settings` or startup intake commits.
    ///
    /// When the resolved path changes while the monitor is open, resets counters and updates
    /// status immediately so `Subscription::run_with` re-keys cleanly onto the new path.
    pub fn on_settings_updated(&mut self, settings: &UserSettings) {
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

    /// Stops polling immediately during main-window shutdown while retaining `window_id` so the
    /// shell can still collect the detached window's final geometry before exiting.
    pub fn stop_for_shutdown(&mut self) {
        self.stop_monitoring();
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
    pub fn persistable_window_size(&self, settings: &UserSettings) -> Option<PapyrusWindowSize> {
        if !is_iced_state_persist_eligible(settings) {
            return None;
        }
        (self.current_size != self.persisted_size).then_some(self.current_size)
    }

    /// Updates the persisted baseline after a successful `commit_frontend_state_transition`.
    pub fn mark_persisted(&mut self, size: PapyrusWindowSize) {
        self.persisted_size = size;
    }

    /// Pure MVU reducer for all detached `Papyrus Monitor` messages.
    pub fn reduce(&mut self, msg: Message, ctx: PapyrusContext<'_>) -> Outcome {
        match msg {
            Message::OpenOrFocus => {
                if ctx.shutting_down {
                    return Outcome::empty();
                }
                if let Some(papyrus_id) = self.window_id {
                    return Outcome::with_effect(Effect::FocusWindow(papyrus_id));
                }
                if self.opening {
                    return Outcome::empty();
                }
                let size = self.begin_open(ctx.settings);
                Outcome::with_effect(Effect::OpenWindow {
                    width: size.width,
                    height: size.height,
                })
            }
            Message::WindowOpened(id) => {
                if self.active && !ctx.shutting_down {
                    self.on_window_opened(id);
                    Outcome::empty()
                } else {
                    self.opening = false;
                    Outcome::with_effect(Effect::CloseWindow(id))
                }
            }
            Message::WindowResized(size) => {
                self.record_resized(size.width, size.height);
                Outcome::empty()
            }
            Message::PollEvent(event) => {
                self.apply_poll_event(event);
                Outcome::empty()
            }
            Message::StopMonitoring => {
                self.stop_monitoring();
                if let Some(papyrus_id) = self.window_id {
                    Outcome::with_effect(Effect::CollectCloseGeometry(papyrus_id))
                } else {
                    Outcome::empty()
                }
            }
            Message::OpenSettingsPaths => Outcome {
                effects: Vec::new(),
                signals: vec![
                    ShellSignal::OpenSettingsSection(SettingsSection::Paths),
                    ShellSignal::FocusMainWindow,
                ],
            },
            Message::CloseGeometryCollected {
                window_id,
                width,
                height,
            } => {
                self.record_close_size(width, height);
                if self.window_id == Some(window_id) {
                    self.window_id = None;
                }
                let mut effects = vec![Effect::CloseWindow(window_id)];
                if let Some(size) = self.persistable_window_size(ctx.settings) {
                    effects.push(Effect::PersistWindowSize {
                        classic_root: ctx.classic_root.to_path_buf(),
                        revision: ctx.settings.revision().clone(),
                        size,
                    });
                }
                Outcome {
                    effects,
                    signals: Vec::new(),
                }
            }
            Message::WindowSizePersisted { size, result } => {
                match result {
                    Ok(maybe_reopened) => {
                        self.mark_persisted(size);
                        if let Some(reopened) = maybe_reopened {
                            return Outcome::with_signal(ShellSignal::UserSettingsUpdated {
                                settings: reopened,
                                source: SettingsUpdateSource::PapyrusClose,
                            });
                        }
                    }
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            "Failed to persist UI.iced.papyrus_window on Papyrus window close"
                        );
                    }
                }
                Outcome::empty()
            }
        }
    }

    fn begin_open(&mut self, settings: &UserSettings) -> PapyrusWindowSize {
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

    fn on_window_opened(&mut self, id: window::Id) {
        self.opening = false;
        self.window_id = Some(id);
    }

    fn apply_poll_event(&mut self, event: PapyrusPollEvent) {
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

    fn stop_monitoring(&mut self) {
        self.active = false;
        self.opening = false;
        self.status = PapyrusMonitorStatus::Idle;
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
