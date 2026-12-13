//! Pure MVU state for the `Settings` workspace (`General`, `Scanning`, `Paths`, `Updates`),
//! ADR-0004 conflict/diagnostic presentation, payload-free App Update Notifications, and the
//! reviewed `YAML Data Update Channel`.

use std::path::{Path, PathBuf};

use classic_config_core::resolve_game_executable_name;
use classic_path_core::normalize_game_executable_path;
use classic_scanlog_core::custom_scan::validate_custom_scan_folder;
use classic_shared_core::GameId;
use classic_update_core::{
    AppNotificationDisplayContent, ApprovedUpdate, Classification, YamlApplyDisplayContent,
    YamlCheckDisplayContent, YamlRollbackDisplayContent, resolve_cta_url,
};
use classic_user_settings_core::{
    DocumentClassification, GameVersionSelection, Revision, UpdateSource, UserSettings,
    UserSettingsUpdate,
};
use iced::window;

use crate::state::shell::Workspace;

/// Maximum supported concurrency value accepted by `UserSettingsUpdate::with_max_concurrent_scans`.
pub const MAX_CONCURRENT_SCANS_LIMIT: u32 = 32;

/// Returns `true` when `settings` is a defensive in-memory `Missing` fallback (e.g., if startup
/// bootstrap failed on a previously read-only root) that must commit via `preview_bootstrap`.
#[must_use]
pub fn is_missing_settings_fallback(settings: &UserSettings) -> bool {
    matches!(settings.revision(), Revision::Missing)
        || settings.classification() == DocumentClassification::Missing
}

/// Sub-navigation sections inside the `Settings` workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    General,
    Scanning,
    Paths,
    Updates,
}

impl SettingsSection {
    /// Ordered vertical sub-navigation sections.
    pub const ALL: [Self; 4] = [Self::General, Self::Scanning, Self::Paths, Self::Updates];

    /// Display label rendered in the Settings vertical sub-navigation rail.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Scanning => "Scanning",
            Self::Paths => "Paths",
            Self::Updates => "Updates",
        }
    }
}

/// Ordered selectable game-version choices exposed in `Settings → General`.
pub const GAME_VERSION_OPTIONS: [GameVersionSelection; 5] = [
    GameVersionSelection::Auto,
    GameVersionSelection::Original,
    GameVersionSelection::NextGen,
    GameVersionSelection::AnniversaryEdition,
    GameVersionSelection::Vr,
];

/// Ordered selectable update-source choices exposed in `Settings → General`.
pub const UPDATE_SOURCE_OPTIONS: [UpdateSource; 2] = [UpdateSource::GitHub, UpdateSource::Both];

/// Human-facing label for a [`GameVersionSelection`] option.
#[must_use]
pub const fn game_version_label(selection: GameVersionSelection) -> &'static str {
    match selection {
        GameVersionSelection::Auto => "Auto",
        GameVersionSelection::Original => "Original",
        GameVersionSelection::NextGen => "NextGen",
        GameVersionSelection::AnniversaryEdition => "AnniversaryEdition",
        GameVersionSelection::Vr => "VR",
    }
}

/// Deferred navigation or window-close target held while the `Dirty Settings Guard` Decision
/// modal or an initiated `Save & Leave` commit is in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingSettingsLeave {
    Navigate(Workspace),
    CloseWindow(window::Id),
}

/// Editable behavioral User Settings form values (excluding `UI.iced`, `UI.window_geometry`,
/// `UI.tui`, and `UI.preferences.auto_refresh_interval_ms`, which remain untouched).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsDraft {
    // General
    pub managed_game: GameId,
    pub game_version_selection: GameVersionSelection,
    pub update_check: bool,
    pub update_source: UpdateSource,

    // Scanning
    pub fcx_mode: bool,
    pub simplify_logs: bool,
    pub show_statistics: bool,
    pub formid_value_lookup: bool,
    pub move_unsolved_logs: bool,
    pub unsolved_logs_destination: String,
    pub auto_switch_after_scan: bool,
    pub max_concurrent_scans: u32,

    // Paths
    pub game_root: String,
    pub game_executable: String,
    pub documents_root: String,
    pub mods_folder: String,
    pub custom_scan_folder: String,
    pub papyrus_log_path: String,
    pub formid_databases: Vec<String>,
}

impl SettingsDraft {
    /// Projects editable behavioral settings from an opened [`UserSettings`] snapshot.
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        let setup = settings.game_setup_settings();
        let scan = settings.crash_log_scan_settings();
        let update = settings.update_preferences();
        let prefs = settings.frontend_state().preferences();
        let managed_game = setup.managed_game();

        Self {
            managed_game,
            game_version_selection: setup.game_version_selection(),
            update_check: update.update_check(),
            update_source: update.update_source(),
            fcx_mode: scan.fcx_mode(),
            simplify_logs: scan.simplify_logs(),
            show_statistics: scan.show_statistics(),
            formid_value_lookup: scan.formid_value_lookup(),
            move_unsolved_logs: scan.move_unsolved_logs(),
            unsolved_logs_destination: scan
                .unsolved_logs_destination()
                .unwrap_or_default()
                .to_string(),
            auto_switch_after_scan: prefs.auto_switch_after_scan(),
            max_concurrent_scans: scan.max_concurrent_scans().min(MAX_CONCURRENT_SCANS_LIMIT),
            game_root: setup.game_root().unwrap_or_default().to_string(),
            game_executable: setup.game_executable().unwrap_or_default().to_string(),
            documents_root: setup.documents_root().unwrap_or_default().to_string(),
            mods_folder: setup.mods_root().unwrap_or_default().to_string(),
            custom_scan_folder: scan.custom_scan_input().unwrap_or_default().to_string(),
            papyrus_log_path: setup.papyrus_log().unwrap_or_default().to_string(),
            formid_databases: scan
                .formid_databases_for_game(managed_game)
                .into_iter()
                .map(str::to_string)
                .collect(),
        }
    }

    /// Returns Rust-owned published defaults for editable behavioral settings only, leaving
    /// `UI.iced`, `UI.window_geometry`, `UI.tui`, and `UI.preferences.auto_refresh_interval_ms`
    /// completely outside the draft.
    #[must_use]
    pub fn published_defaults() -> Self {
        Self::from_settings(&UserSettings::published_defaults())
    }

    /// Builds a scoped [`UserSettingsUpdate`] covering only editable behavioral settings plus
    /// `UI.preferences.auto_switch_after_scan`, normalizing the game executable path through
    /// `classic-path-core` + `classic-config-core`.
    #[must_use]
    pub fn to_user_settings_update(&self) -> UserSettingsUpdate {
        let game_root = trimmed_non_empty(&self.game_root);
        let raw_exe = trimmed_non_empty(&self.game_executable);
        let fallback_exe_name =
            resolve_game_executable_name(self.managed_game, self.game_version_selection.as_str());
        let normalized_exe = normalize_game_executable_path(
            raw_exe.as_deref().map(Path::new),
            game_root.as_deref().map(Path::new),
            &fallback_exe_name,
        )
        .map(|p| p.display().to_string());

        let documents_root = trimmed_non_empty(&self.documents_root);
        let formid_rows: Vec<String> = self
            .formid_databases
            .iter()
            .filter_map(|row| trimmed_non_empty(row))
            .collect();

        UserSettingsUpdate::new()
            .with_managed_game(self.managed_game.as_str())
            .with_game_version_selection(self.game_version_selection.as_str())
            .with_update_check(self.update_check)
            .with_update_source(self.update_source.as_str())
            .with_fcx_mode(self.fcx_mode)
            .with_simplify_logs(self.simplify_logs)
            .with_show_statistics(self.show_statistics)
            .with_formid_value_lookup(self.formid_value_lookup)
            .with_move_unsolved_logs(self.move_unsolved_logs)
            .with_unsolved_logs_destination(trimmed_non_empty(&self.unsolved_logs_destination))
            .with_auto_switch_after_scan(self.auto_switch_after_scan)
            .with_max_concurrent_scans(i64::from(
                self.max_concurrent_scans.min(MAX_CONCURRENT_SCANS_LIMIT),
            ))
            .with_game_root(game_root)
            .with_game_executable(normalized_exe)
            .with_documents_root(documents_root.clone())
            .with_ini_folder(documents_root)
            .with_mods_folder(trimmed_non_empty(&self.mods_folder))
            .with_custom_scan_input(trimmed_non_empty(&self.custom_scan_folder))
            .with_papyrus_log_path(trimmed_non_empty(&self.papyrus_log_path))
            .with_formid_databases_for_game(self.managed_game.as_str(), formid_rows)
    }
}

/// Optimistic-concurrency conflict recorded when `AcceptedUserSettingsUpdate::commit` returns
/// `UserSettingsCommitOutcome::Conflict`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsConflict {
    pub expected_revision: Revision,
    pub actual_revision: Revision,
}

/// Pure presentation state for payload-free App Update Notifications.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppUpdateState {
    pub checking: bool,
    pub latest_request_id: u64,
    pub last_is_manual: bool,
    pub latest_display: Option<AppNotificationDisplayContent>,
    pub banner_dismissed_for_session: bool,
}

impl AppUpdateState {
    /// Starts a new App Update Notification request and returns its monotonic request id.
    pub fn begin_check(&mut self, is_manual: bool) -> u64 {
        self.latest_request_id = self.latest_request_id.wrapping_add(1).max(1);
        self.checking = true;
        self.last_is_manual = is_manual;
        self.latest_request_id
    }

    /// Applies a completed App Update Notification display payload if `request_id` matches the
    /// latest issued request. Returns `true` when applied.
    pub fn finish_check(
        &mut self,
        request_id: u64,
        is_manual: bool,
        display: AppNotificationDisplayContent,
    ) -> bool {
        if request_id != self.latest_request_id {
            return false;
        }
        self.checking = false;
        self.last_is_manual = is_manual;
        self.latest_display = Some(display);
        true
    }

    /// Dismisses a dismissible `UpdateAvailable` banner for the remainder of the session.
    ///
    /// Has no effect on persistent `DeprecatedClient` warnings.
    pub fn dismiss_banner(&mut self) {
        if let Some(display) = &self.latest_display
            && matches!(
                display.classification,
                Some(Classification::UpdateAvailable)
            )
        {
            self.banner_dismissed_for_session = true;
        }
    }

    /// Returns the banner Display Content and whether it may be dismissed for the session.
    ///
    /// - `DeprecatedClient`: always shown, `dismissible == false` (persistent warning).
    /// - `UpdateAvailable`: shown until dismissed for the session, `dismissible == true`.
    /// - All other classifications or errors: `None` (no top banner).
    #[must_use]
    pub fn active_banner(&self) -> Option<(&AppNotificationDisplayContent, bool)> {
        let display = self.latest_display.as_ref()?;
        match display.classification {
            Some(Classification::DeprecatedClient) => Some((display, false)),
            Some(Classification::UpdateAvailable) if !self.banner_dismissed_for_session => {
                Some((display, true))
            }
            _ => None,
        }
    }

    /// Resolves and validates an actionable CTA URL through `classic-update-core::resolve_cta_url`
    /// so only safe `https://` release links are ever opened.
    #[must_use]
    pub fn validated_cta_url(display: &AppNotificationDisplayContent) -> Option<String> {
        if !display.is_actionable && display.cta_url.is_none() {
            return None;
        }
        Some(resolve_cta_url(display.cta_url.as_deref()))
    }
}

/// Active `YAML Data Update Channel` background operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum YamlDataOperation {
    #[default]
    Idle,
    Checking,
    Applying,
    RollingBack,
}

impl YamlDataOperation {
    /// Returns `true` whenever a YAML Data check, apply, or rollback is currently running.
    #[must_use]
    pub const fn is_busy(self) -> bool {
        !matches!(self, Self::Idle)
    }
}

/// Pure presentation state for the reviewed `YAML Data Update Channel` inside `Settings → Updates`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YamlDataUpdateState {
    pub operation: YamlDataOperation,
    pub check_display: Option<YamlCheckDisplayContent>,
    pub approved_update: Option<ApprovedUpdate>,
    pub apply_display: Option<YamlApplyDisplayContent>,
    pub rollback_display: Option<YamlRollbackDisplayContent>,
    pub lock_notice: Option<String>,
}

impl YamlDataUpdateState {
    /// Returns `true` when `Check for Data Updates` can be started.
    #[must_use]
    pub const fn can_check(&self) -> bool {
        !self.operation.is_busy()
    }

    /// Returns `true` when `Apply Data Updates` can be opened for confirmation (requires a
    /// reviewed decision with at least one compatible file, no active YAML operation, and no
    /// active scan or `PendingRecovery`).
    #[must_use]
    pub fn can_apply(&self, scan_or_recovery_active: bool) -> bool {
        !self.operation.is_busy()
            && !scan_or_recovery_active
            && self
                .approved_update
                .as_ref()
                .is_some_and(|approved| !approved.file_names.is_empty())
    }

    /// Returns `true` when `Rollback Data Update` can be opened for confirmation.
    #[must_use]
    pub const fn can_rollback(&self, scan_or_recovery_active: bool) -> bool {
        !self.operation.is_busy() && !scan_or_recovery_active
    }
}

/// Complete state slice for the `Settings` workspace and both update channels.
#[derive(Debug, Clone)]
pub struct SettingsState {
    pub active_section: SettingsSection,
    pub draft: SettingsDraft,
    pub baseline: SettingsDraft,
    pub custom_scan_error: Option<String>,
    pub unsolved_logs_destination_error: Option<String>,
    pub saving: bool,
    pub reloading: bool,
    pub conflict: Option<SettingsConflict>,
    pub rejection_diagnostics: Vec<String>,
    pub commit_diagnostics: Vec<String>,
    pub save_status_message: Option<String>,
    pub save_error: Option<String>,
    pub pending_leave: Option<PendingSettingsLeave>,
    pub app_updates: AppUpdateState,
    pub yaml_updates: YamlDataUpdateState,
}

impl SettingsState {
    /// Initializes Settings workspace state from the opened [`UserSettings`] snapshot.
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        let draft = SettingsDraft::from_settings(settings);
        Self {
            active_section: SettingsSection::General,
            baseline: draft.clone(),
            draft,
            custom_scan_error: None,
            unsolved_logs_destination_error: None,
            saving: false,
            reloading: false,
            conflict: None,
            rejection_diagnostics: Vec::new(),
            commit_diagnostics: Vec::new(),
            save_status_message: None,
            save_error: None,
            pending_leave: None,
            app_updates: AppUpdateState::default(),
            yaml_updates: YamlDataUpdateState::default(),
        }
    }

    /// Returns `true` when any editable Settings control differs from the opened baseline.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.draft != self.baseline
    }

    /// Refreshes both `baseline` and `draft` from a newly opened/committed [`UserSettings`]
    /// snapshot, clearing transient save errors, rejection diagnostics, and conflict state.
    pub fn sync_from_settings(&mut self, settings: &UserSettings) {
        let fresh = SettingsDraft::from_settings(settings);
        self.baseline = fresh.clone();
        self.draft = fresh;
        self.custom_scan_error = None;
        self.unsolved_logs_destination_error = None;
        self.conflict = None;
        self.rejection_diagnostics.clear();
        self.save_error = None;
    }

    /// Reverts all unsaved edits back to `baseline`.
    pub fn discard_edits(&mut self) {
        self.draft = self.baseline.clone();
        self.custom_scan_error = None;
        self.unsolved_logs_destination_error = None;
        self.rejection_diagnostics.clear();
        self.save_error = None;
        self.save_status_message = None;
    }

    /// Loads `UserSettings::published_defaults()` ONLY into the editable Settings draft, leaving
    /// `UI.iced`, `UI.window_geometry`, `UI.tui`, and `UI.preferences.auto_refresh_interval_ms`
    /// untouched. Remains non-persistent until the user explicitly clicks `Save Settings`.
    pub fn reset_to_published_defaults(&mut self) {
        self.draft = SettingsDraft::published_defaults();
        self.custom_scan_error = None;
        self.unsolved_logs_destination_error = None;
        self.rejection_diagnostics.clear();
        self.save_error = None;
        self.save_status_message = Some(
            "Loaded published defaults into form — click Save Settings to persist.".to_string(),
        );
    }

    /// Validates `Custom Scan Folder` inline via `classic-scanlog-core::custom_scan::validate_custom_scan_folder`.
    pub fn validate_custom_scan_inline(&mut self, classic_root: &Path) -> bool {
        let trimmed = self.draft.custom_scan_folder.trim();
        if trimmed.is_empty() {
            self.custom_scan_error = None;
            return true;
        }
        match validate_custom_scan_folder(classic_root, Path::new(trimmed)) {
            Ok(()) => {
                self.custom_scan_error = None;
                true
            }
            Err(err) => {
                self.custom_scan_error = Some(err.to_string());
                false
            }
        }
    }

    /// Validates `Unsolved Logs Destination` inline (empty = canonical default; non-empty must be
    /// an absolute path).
    pub fn validate_unsolved_logs_destination_inline(&mut self) -> bool {
        let trimmed = self.draft.unsolved_logs_destination.trim();
        if trimmed.is_empty() {
            self.unsolved_logs_destination_error = None;
            return true;
        }
        if !Path::new(trimmed).is_absolute() {
            self.unsolved_logs_destination_error =
                Some("Unsolved Logs Destination must be an absolute path.".to_string());
            return false;
        }
        self.unsolved_logs_destination_error = None;
        true
    }

    /// Runs all inline validations prior to committing Settings.
    pub fn validate_before_save(&mut self, classic_root: &Path) -> bool {
        let custom_ok = self.validate_custom_scan_inline(classic_root);
        let unsolved_ok = self.validate_unsolved_logs_destination_inline();
        custom_ok && unsolved_ok
    }

    /// Adds unique FormID database paths to the current draft list (case-insensitive dedup).
    pub fn add_formid_databases(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            let rendered = path.display().to_string();
            let trimmed = rendered.trim();
            if trimmed.is_empty() {
                continue;
            }
            let already_present = self
                .draft
                .formid_databases
                .iter()
                .any(|existing| existing.trim().eq_ignore_ascii_case(trimmed));
            if !already_present {
                self.draft.formid_databases.push(trimmed.to_string());
            }
        }
    }

    /// Removes the FormID database path at `index`, if present.
    pub fn remove_formid_database(&mut self, index: usize) {
        if index < self.draft.formid_databases.len() {
            self.draft.formid_databases.remove(index);
        }
    }
}

fn trimmed_non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
