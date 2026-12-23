//! Pure MVU state for the `Scan` operational workbench, Targeted Crash Log Queue,
//! `Custom Scan Folder` / `Staging Mods Folder` validation, and live scan progress tracking.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use classic_scan_presentation::ScanProgressTracker;
use classic_scangame_core::GameSetupScanDisplayContent;
use classic_scanlog_core::custom_scan::validate_custom_scan_folder;
use classic_user_settings_core::UserSettings;

pub use crate::shell::modals::ScanSummaryData;

/// Which `Scan Locations` field triggered a folder picker or persistence commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScanLocationField {
    StagingModsFolder,
    CustomScanFolder,
}

/// Lifecycle state of the mutually exclusive scan execution slot.
///
/// At most one scan (`Crash Log Scan Run`, including paused `PendingRecovery` and settlement,
/// OR a synchronous `Game Files` scan) may run at any time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveScanKind {
    #[default]
    Idle,
    CrashLogRunning {
        cancelling: bool,
    },
    CrashLogRecoveryPending,
    CrashLogSettling {
        cancelling: bool,
    },
    GameFilesRunning,
}

impl ActiveScanKind {
    /// Returns `true` when any scan or pending recovery continuation is currently active.
    #[must_use]
    pub const fn is_busy(self) -> bool {
        !matches!(self, Self::Idle)
    }

    /// Returns `true` when an inline cooperative `Cancel` button should be displayed in the
    /// bottom scan bar.
    #[must_use]
    pub const fn shows_cancel_button(self) -> bool {
        matches!(
            self,
            Self::CrashLogRunning { .. } | Self::CrashLogSettling { .. }
        )
    }

    /// Returns `true` when cooperative cancellation has already been requested for the active run.
    #[must_use]
    pub const fn is_cancelling(self) -> bool {
        matches!(
            self,
            Self::CrashLogRunning { cancelling: true }
                | Self::CrashLogSettling { cancelling: true }
        )
    }
}

/// Non-blocking inline acknowledgement strip displayed inside the Targeted Crash Log Queue panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueNotice {
    pub generation: u64,
    pub message: String,
    pub is_warning: bool,
}

/// Pure presentation and validation state owned by [`super::ScanWorkspace`].
#[derive(Debug, Clone)]
pub struct ScanState {
    pub staging_mods_folder: String,
    pub staging_mods_session_only: bool,
    pub staging_mods_error: Option<String>,

    pub custom_scan_folder: String,
    pub custom_scan_error: Option<String>,
    pub custom_scan_session_only: bool,

    pub targeted_queue: Vec<PathBuf>,
    pub is_file_hovered: bool,
    pub drop_burst_added: usize,
    pub drop_burst_duplicates: usize,
    pub drop_coalesce_generation: u64,
    pub queue_notice_generation: u64,
    pub queue_notice: Option<QueueNotice>,

    pub active_scan: ActiveScanKind,
    pub progress_tracker: ScanProgressTracker,
    pub progress_percent: Option<f32>,
    pub latest_scan_summary: Option<ScanSummaryData>,
    pub latest_game_setup_summary: Option<GameSetupScanDisplayContent>,
    pub latest_report_paths: Vec<PathBuf>,
}

impl ScanState {
    /// Initializes `ScanState` from the opened `UserSettings`.
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        Self {
            staging_mods_folder: settings
                .game_setup_settings()
                .mods_root()
                .unwrap_or_default()
                .to_string(),
            staging_mods_session_only: false,
            staging_mods_error: None,
            custom_scan_folder: settings
                .crash_log_scan_settings()
                .custom_scan_input()
                .unwrap_or_default()
                .to_string(),
            custom_scan_error: None,
            custom_scan_session_only: false,
            targeted_queue: Vec::new(),
            is_file_hovered: false,
            drop_burst_added: 0,
            drop_burst_duplicates: 0,
            drop_coalesce_generation: 0,
            queue_notice_generation: 0,
            queue_notice: None,
            active_scan: ActiveScanKind::Idle,
            progress_tracker: ScanProgressTracker::new(),
            progress_percent: None,
            latest_scan_summary: None,
            latest_game_setup_summary: None,
            latest_report_paths: Vec::new(),
        }
    }

    /// Synchronizes `Staging Mods Folder` and `Custom Scan Folder` inputs from a freshly saved or
    /// reloaded [`UserSettings`] snapshot, clearing session-only hints and stale inline errors.
    pub fn sync_locations_from_settings(&mut self, settings: &UserSettings) {
        self.staging_mods_folder = settings
            .game_setup_settings()
            .mods_root()
            .unwrap_or_default()
            .to_string();
        self.staging_mods_session_only = false;
        self.staging_mods_error = None;
        self.custom_scan_folder = settings
            .crash_log_scan_settings()
            .custom_scan_input()
            .unwrap_or_default()
            .to_string();
        self.custom_scan_session_only = false;
        self.custom_scan_error = None;
    }

    /// Returns `true` when at least one targeted input is queued (Targeted mode).
    #[must_use]
    pub fn is_targeted_mode(&self) -> bool {
        !self.targeted_queue.is_empty()
    }

    /// Clears the drag-and-drop hover highlight flag.
    pub fn clear_hover(&mut self) {
        self.is_file_hovered = false;
    }

    /// Enqueues targeted file/folder paths, deduplicating case-insensitively on Windows.
    ///
    /// Returns `(added_count, duplicates_skipped)`.
    pub fn enqueue_targeted_paths<I>(&mut self, paths: I) -> (usize, usize)
    where
        I: IntoIterator<Item = PathBuf>,
    {
        let mut seen: HashSet<String> = self
            .targeted_queue
            .iter()
            .map(|p| normalize_dedup_key(p))
            .collect();

        let mut added = 0usize;
        let mut duplicates = 0usize;

        for path in paths {
            if path.as_os_str().is_empty() {
                continue;
            }
            let key = normalize_dedup_key(&path);
            if seen.insert(key) {
                self.targeted_queue.push(path);
                added += 1;
            } else {
                duplicates += 1;
            }
        }

        (added, duplicates)
    }

    /// Records a single OS `FileDropped` event into the active coalescing burst window and
    /// returns the new coalesce generation to schedule a `~150 ms` flush timer.
    pub fn record_dropped_path(&mut self, path: PathBuf) -> u64 {
        self.is_file_hovered = false;
        let (added, duplicates) = self.enqueue_targeted_paths([path]);
        self.drop_burst_added += added;
        self.drop_burst_duplicates += duplicates;
        self.drop_coalesce_generation = self.drop_coalesce_generation.wrapping_add(1);
        self.drop_coalesce_generation
    }

    /// Flushes the accumulated drop burst when `generation` matches the latest burst event.
    ///
    /// Returns `Some(notice_generation)` when an acknowledgement strip was populated and should
    /// schedule a `~5 s` auto-clear timer.
    pub fn flush_drop_burst(&mut self, generation: u64) -> Option<u64> {
        if generation != self.drop_coalesce_generation {
            return None;
        }
        let added = self.drop_burst_added;
        let duplicates = self.drop_burst_duplicates;
        self.drop_burst_added = 0;
        self.drop_burst_duplicates = 0;

        if added == 0 && duplicates == 0 {
            return None;
        }

        let message = format_drop_acknowledgement(added, duplicates);
        Some(self.set_queue_notice(message, false))
    }

    /// Sets the Targeted Queue inline acknowledgement strip and returns its generation token.
    pub fn set_queue_notice(&mut self, message: String, is_warning: bool) -> u64 {
        self.queue_notice_generation = self.queue_notice_generation.wrapping_add(1);
        self.queue_notice = Some(QueueNotice {
            generation: self.queue_notice_generation,
            message,
            is_warning,
        });
        self.queue_notice_generation
    }

    /// Clears the Targeted Queue acknowledgement strip only if `generation` is still current.
    pub fn clear_queue_notice_if_current(&mut self, generation: u64) {
        if self
            .queue_notice
            .as_ref()
            .is_some_and(|notice| notice.generation == generation)
        {
            self.queue_notice = None;
        }
    }

    /// Removes one staged item by index.
    pub fn remove_targeted_item(&mut self, index: usize) {
        if index < self.targeted_queue.len() {
            self.targeted_queue.remove(index);
        }
    }

    /// Clears all staged targeted inputs and dismisses any active drop acknowledgement strip.
    pub fn clear_targeted_queue(&mut self) {
        self.targeted_queue.clear();
        self.drop_burst_added = 0;
        self.drop_burst_duplicates = 0;
        self.queue_notice = None;
    }

    /// Validates `self.custom_scan_folder` via
    /// `classic_scanlog_core::custom_scan::validate_custom_scan_folder`.
    ///
    /// Never wipes invalid text: preserves `self.custom_scan_folder` as typed and records the
    /// inline red error in `self.custom_scan_error`.
    pub fn validate_custom_scan(&mut self, classic_root: &Path) -> Result<Option<PathBuf>, String> {
        let trimmed = self.custom_scan_folder.trim();
        if trimmed.is_empty() {
            self.custom_scan_error = None;
            return Ok(None);
        }
        let candidate = Path::new(trimmed);
        match validate_custom_scan_folder(classic_root, candidate) {
            Ok(()) => {
                self.custom_scan_error = None;
                Ok(Some(candidate.to_path_buf()))
            }
            Err(err) => {
                let message = err.to_string();
                self.custom_scan_error = Some(message.clone());
                Err(message)
            }
        }
    }
}

/// Formats the coalesced drop/picker acknowledgement strip text.
#[must_use]
pub fn format_drop_acknowledgement(added: usize, duplicates: usize) -> String {
    let item_word = if added == 1 { "item" } else { "items" };
    if duplicates == 0 {
        format!("Added {added} {item_word}")
    } else {
        let dup_word = if duplicates == 1 {
            "duplicate"
        } else {
            "duplicates"
        };
        format!("Added {added} {item_word} ({duplicates} {dup_word} skipped)")
    }
}

/// Produces the deduplication key for a path (case-insensitive with slash normalization on
/// Windows; exact lossy string on non-Windows platforms).
#[must_use]
pub fn normalize_dedup_key(path: &Path) -> String {
    normalize_dedup_key_with_case_folding(path, cfg!(windows))
}

/// Testable helper backing [`normalize_dedup_key`].
#[must_use]
pub fn normalize_dedup_key_with_case_folding(path: &Path, case_insensitive: bool) -> String {
    let raw = path.to_string_lossy();
    if case_insensitive {
        raw.replace('/', "\\").to_lowercase()
    } else {
        raw.into_owned()
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
