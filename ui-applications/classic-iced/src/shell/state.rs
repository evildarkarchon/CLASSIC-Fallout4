//! Persistent desktop shell state, navigation destinations, `UI.iced` geometry tracking,
//! and shared pure formatting/eligibility predicates.
//!
//! Shell state deliberately holds **no mirrored workspace flags** — active scan status,
//! unread report count, dirty Settings state, YAML Data update lock, and Papyrus Monitor
//! lifecycle are derived directly from their owning workspaces.

use std::time::SystemTime;

use classic_user_settings_core::{
    CommitEligibility, DocumentClassification, IcedMainWindowTransition, Revision, UserSettings,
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

/// Returns whether `User Settings` is eligible for close-time `UI.iced` persistence.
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

/// Returns `true` when `settings` is a defensive in-memory `Missing` fallback (e.g., if startup
/// bootstrap failed on a previously read-only `Installation Root`) whose explicit save authorizes
/// bootstrap-with-update via `UserSettings::commit_update` (ADR-0016).
#[must_use]
pub fn is_missing_settings_fallback(settings: &UserSettings) -> bool {
    matches!(settings.revision(), Revision::Missing)
        || settings.classification() == DocumentClassification::Missing
}

/// Formats a [`SystemTime`] as `YYYY-MM-DD HH:MM:SS UTC` using pure-`std` Gregorian calendar math.
#[must_use]
pub fn format_system_time_utc(time: SystemTime) -> String {
    let Ok(duration) = time.duration_since(SystemTime::UNIX_EPOCH) else {
        return "Unknown date".to_string();
    };
    let total_secs = duration.as_secs();
    let days = (total_secs / 86_400) as i64;
    let secs_of_day = total_secs % 86_400;
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (proleptic Gregorian calendar, UTC).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }

    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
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
    #[must_use]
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
///
/// While `maximized` is `true`, `width` and `height` retain the last normal-state dimensions so
/// un-maximizing on the next launch restores the user's normal window size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainWindowGeometry {
    pub maximized: bool,
    pub width: u32,
    pub height: u32,
}

impl MainWindowGeometry {
    /// Clamps `width` and `height` to at least `900×600`.
    #[must_use]
    pub fn clamped(maximized: bool, width: u32, height: u32) -> Self {
        Self {
            maximized,
            width: width.max(MIN_MAIN_WINDOW_WIDTH),
            height: height.max(MIN_MAIN_WINDOW_HEIGHT),
        }
    }

    /// Projects the initial main-window geometry from `User Settings`, clamping to `>= 900×600`.
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        let geom = settings.frontend_state().iced().main_window();
        Self::clamped(geom.maximized(), geom.width(), geom.height())
    }
}

impl From<MainWindowGeometry> for IcedMainWindowTransition {
    fn from(geom: MainWindowGeometry) -> Self {
        Self {
            maximized: geom.maximized,
            width: geom.width,
            height: geom.height,
        }
    }
}

/// Non-blocking clipboard write outcome shown briefly in the shell footer and Results header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFeedback {
    pub generation: u64,
    pub label: String,
    pub is_error: bool,
    pub message: String,
}

/// Non-blocking shell notice shown briefly in the bottom bar (e.g., dropping files on a non-Scan
/// workspace).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellNotice {
    pub generation: u64,
    pub message: String,
}

/// Top-level shell chrome state owned by `App`.
///
/// Contains only genuine shell-owned state — never mirrors workspace flags.
#[derive(Debug, Clone)]
pub struct ShellState {
    pub active_workspace: Workspace,
    pub main_window_id: Option<window::Id>,
    pub main_window_geometry: MainWindowGeometry,
    pub persisted_main_window: MainWindowGeometry,
    pub shutting_down: bool,
    pub bottom_status_text: String,
    pub clipboard_generation: u64,
    pub clipboard_feedback: Option<ClipboardFeedback>,
    pub shell_notice_generation: u64,
    pub shell_notice: Option<ShellNotice>,
}

impl ShellState {
    /// Initializes shell chrome state from the opened `User Settings`.
    ///
    /// Notice `bottom_status_text` intentionally starts idle — Silent Startup Migration
    /// (ADR-0011) and Silent Startup Bootstrap (ADR-0016) never write to the bottom status bar.
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        let initial = MainWindowGeometry::from_settings(settings);
        Self {
            active_workspace: Workspace::Scan,
            main_window_id: None,
            main_window_geometry: initial,
            persisted_main_window: initial,
            shutting_down: false,
            bottom_status_text: "Ready".to_string(),
            clipboard_generation: 0,
            clipboard_feedback: None,
            shell_notice_generation: 0,
            shell_notice: None,
        }
    }

    /// Updates the persistent bottom status bar message.
    pub fn set_bottom_status(&mut self, message: impl Into<String>) {
        self.bottom_status_text = message.into();
    }

    /// Advances and returns the monotonic clipboard feedback generation token.
    pub fn next_clipboard_generation(&mut self) -> u64 {
        self.clipboard_generation = self.clipboard_generation.wrapping_add(1);
        self.clipboard_generation
    }

    /// Applies a completed clipboard write result when `generation` matches the latest write.
    ///
    /// Returns `true` when applied (so the caller should schedule auto-clear), or `false` if stale.
    pub fn apply_clipboard_result(
        &mut self,
        label: String,
        generation: u64,
        result: Result<(), String>,
    ) -> bool {
        if generation != self.clipboard_generation {
            return false;
        }
        self.clipboard_feedback = Some(match result {
            Ok(()) => ClipboardFeedback {
                generation,
                message: format!("{label} copied!"),
                label,
                is_error: false,
            },
            Err(err) => ClipboardFeedback {
                generation,
                label,
                is_error: true,
                message: err,
            },
        });
        true
    }

    /// Clears clipboard feedback only when `generation` matches the active feedback.
    pub fn clear_clipboard_feedback_if_current(&mut self, generation: u64) {
        if self
            .clipboard_feedback
            .as_ref()
            .is_some_and(|fb| fb.generation == generation)
        {
            self.clipboard_feedback = None;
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
        if self.main_window_geometry.maximized {
            return;
        }
        self.main_window_geometry = MainWindowGeometry::clamped(
            false,
            width.round().max(0.0) as u32,
            height.round().max(0.0) as u32,
        );
    }

    /// Records the observed maximized state from `window::is_maximized`.
    pub fn record_maximized(&mut self, maximized: bool) {
        self.main_window_geometry.maximized = maximized;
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
        self.main_window_geometry.maximized = maximized;
        if !maximized {
            let clamped = MainWindowGeometry::clamped(false, observed_width, observed_height);
            self.main_window_geometry.width = clamped.width;
            self.main_window_geometry.height = clamped.height;
        }
        self.main_window_geometry
    }

    /// Returns whether `final_geometry` should be persisted via `commit_frontend_state_transition`.
    ///
    /// Skips persistence when the document is non-eligible (`BlockedUntrusted`,
    /// `RequiresMigration`, `Missing` / `Unavailable` revision) or when the geometry has not
    /// changed since startup/last persist.
    #[must_use]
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
#[path = "state_tests.rs"]
mod tests;
