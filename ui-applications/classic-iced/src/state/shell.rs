//! Persistent desktop shell state, navigation destinations, and `UI.iced` geometry tracking.

use classic_user_settings_core::{
    CommitEligibility, DocumentClassification, Revision, UserSettings,
};
use iced::window;

/// Minimum logical width for the main window (enforced on restore and resize).
pub const MIN_MAIN_WINDOW_WIDTH: u32 = 900;
/// Minimum logical height for the main window (enforced on restore and resize).
pub const MIN_MAIN_WINDOW_HEIGHT: u32 = 600;
/// Default logical width for the main window.
pub const DEFAULT_MAIN_WINDOW_WIDTH: u32 = 1120;
/// Default logical height for the main window.
pub const DEFAULT_MAIN_WINDOW_HEIGHT: u32 = 740;

/// Returns whether `UserSettings` is eligible for close-time `UI.iced` persistence.
///
/// Skips persistence when the document is non-eligible (`BlockedUntrusted`, `RequiresMigration`,
/// `Missing`, or `Missing` / `Unavailable` revision).
#[must_use]
pub fn is_iced_state_persist_eligible(settings: &UserSettings) -> bool {
    settings.commit_eligibility() == CommitEligibility::Eligible
        && settings.classification() != DocumentClassification::Missing
        && !matches!(
            settings.revision(),
            Revision::Missing | Revision::Unavailable
        )
}

/// Primary workspace destinations hosted in the left navigation rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Workspace {
    Scan,
    Results,
    Backups,
    Articles,
    Settings,
}

impl Workspace {
    /// Primary top-section workspaces in left-rail order.
    pub const PRIMARY: [Self; 4] = [Self::Scan, Self::Results, Self::Backups, Self::Articles];

    /// Display title rendered in the left navigation rail and workspace header.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Scan => "Scan",
            Self::Results => "Results",
            Self::Backups => "Backups",
            Self::Articles => "Articles",
            Self::Settings => "Settings",
        }
    }
}

/// Persisted/tracked main-window geometry under `UI.iced.main_window`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainWindowGeometry {
    pub maximized: bool,
    pub width: u32,
    pub height: u32,
}

impl MainWindowGeometry {
    /// Clamps `width` and `height` to at least `900×600`.
    pub fn clamped(maximized: bool, width: u32, height: u32) -> Self {
        Self {
            maximized,
            width: width.max(MIN_MAIN_WINDOW_WIDTH),
            height: height.max(MIN_MAIN_WINDOW_HEIGHT),
        }
    }

    /// Projects the initial main-window geometry from `UserSettings`, clamping to `>= 900×600`.
    pub fn from_settings(settings: &UserSettings) -> Self {
        let geom = settings.frontend_state().iced().main_window();
        Self::clamped(geom.maximized(), geom.width(), geom.height())
    }
}

/// Non-blocking clipboard write outcome shown briefly in the shell footer/modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFeedback {
    pub generation: u64,
    pub label: String,
    pub is_error: bool,
    pub message: String,
}

/// Non-blocking shell notice shown briefly in the bottom bar (e.g. dropping files on a non-Scan
/// workspace).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellNotice {
    pub generation: u64,
    pub message: String,
}

/// Top-level shell state owned by `App`.
#[derive(Debug, Clone)]
pub struct ShellState {
    pub active_workspace: Workspace,
    pub main_window_id: Option<window::Id>,
    pub main_window_maximized: bool,
    pub main_window_normal_size: (u32, u32),
    pub persisted_main_window: MainWindowGeometry,
    pub shutting_down: bool,
    pub is_scanning: bool,
    pub session_new_reports_count: usize,
    pub settings_dirty: bool,
    pub yaml_update_in_flight: bool,
    pub papyrus_active: bool,
    pub bottom_status_text: String,
    pub clipboard_generation: u64,
    pub clipboard_feedback: Option<ClipboardFeedback>,
    pub shell_notice_generation: u64,
    pub shell_notice: Option<ShellNotice>,
}

impl ShellState {
    /// Initializes shell chrome state from the opened `UserSettings`.
    ///
    /// Notice `bottom_status_text` intentionally starts empty/idle — Silent Startup Migration
    /// (ADR-0011) and Silent Startup Bootstrap (ADR-0014) never write to the bottom status bar.
    pub fn from_settings(settings: &UserSettings) -> Self {
        let initial = MainWindowGeometry::from_settings(settings);
        Self {
            active_workspace: Workspace::Scan,
            main_window_id: None,
            main_window_maximized: initial.maximized,
            main_window_normal_size: (initial.width, initial.height),
            persisted_main_window: initial,
            shutting_down: false,
            is_scanning: false,
            session_new_reports_count: 0,
            settings_dirty: false,
            yaml_update_in_flight: false,
            papyrus_active: false,
            bottom_status_text: "Ready".to_string(),
            clipboard_generation: 0,
            clipboard_feedback: None,
            shell_notice_generation: 0,
            shell_notice: None,
        }
    }

    /// Sets a brief non-blocking shell notice and returns its generation token for auto-clear.
    pub fn set_shell_notice(&mut self, message: impl Into<String>) -> u64 {
        self.shell_notice_generation = self.shell_notice_generation.wrapping_add(1);
        self.shell_notice = Some(ShellNotice {
            generation: self.shell_notice_generation,
            message: message.into(),
        });
        self.shell_notice_generation
    }

    /// Clears the shell notice only when `generation` matches the active notice.
    pub fn clear_shell_notice_if_current(&mut self, generation: u64) {
        if self
            .shell_notice
            .as_ref()
            .is_some_and(|notice| notice.generation == generation)
        {
            self.shell_notice = None;
        }
    }

    /// Updates tracked normal-state dimensions when the window is not maximized.
    pub fn record_resized(&mut self, width: f32, height: f32) {
        if self.main_window_maximized {
            return;
        }
        let clamped = MainWindowGeometry::clamped(
            false,
            width.round().max(0.0) as u32,
            height.round().max(0.0) as u32,
        );
        self.main_window_normal_size = (clamped.width, clamped.height);
    }

    /// Records the observed maximized state from `window::is_maximized`.
    pub fn record_maximized(&mut self, maximized: bool) {
        self.main_window_maximized = maximized;
    }

    /// Computes the final main-window geometry snapshot to persist at close time.
    ///
    /// When the window is closing while maximized, preserves the last normal-state dimensions so
    /// un-maximizing on the next launch restores the user's normal window size.
    pub fn resolve_close_geometry(
        &mut self,
        maximized: bool,
        observed_width: u32,
        observed_height: u32,
    ) -> MainWindowGeometry {
        self.main_window_maximized = maximized;
        if !maximized {
            let clamped = MainWindowGeometry::clamped(false, observed_width, observed_height);
            self.main_window_normal_size = (clamped.width, clamped.height);
        }
        MainWindowGeometry {
            maximized: self.main_window_maximized,
            width: self.main_window_normal_size.0,
            height: self.main_window_normal_size.1,
        }
    }

    /// Returns whether `final_geometry` should be persisted via `commit_iced_state_transition`.
    ///
    /// Skips persistence when the document is non-eligible (`BlockedUntrusted`,
    /// `RequiresMigration`, `Missing` / `Unavailable` revision) or when the geometry has not
    /// changed since startup/last persist.
    pub fn should_persist_main_window(
        &self,
        settings: &UserSettings,
        final_geometry: MainWindowGeometry,
    ) -> bool {
        if !is_iced_state_persist_eligible(settings) {
            return false;
        }
        final_geometry != self.persisted_main_window
    }
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
