//! Editable `User Settings` form draft, single-funnel [`FieldEdit`] union, local picker targets,
//! and pure projection to/from `classic-user-settings-core`.

use std::path::{Path, PathBuf};

use classic_path_core::normalize_game_executable_path;
use classic_shared_core::GameId;
use classic_user_settings_core::{
    GameVersionSelection, UpdateSource, UserSettings, UserSettingsUpdate,
};
use classic_version_registry_core::VersionRegistry;

/// Maximum supported concurrency value accepted by `UserSettingsUpdate::with_max_concurrent_scans`.
pub const MAX_CONCURRENT_SCANS_LIMIT: u32 = 32;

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

/// Identifies a Settings folder-picker field executed locally through `shell::desktop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsFolderPicker {
    UnsolvedLogsDestination,
    GameRoot,
    DocumentsRoot,
    ModsFolder,
    CustomScanFolder,
}

impl SettingsFolderPicker {
    /// Dialog window title shown by the native OS folder picker.
    #[must_use]
    pub const fn dialog_title(self) -> &'static str {
        match self {
            Self::UnsolvedLogsDestination => "Select Unsolved Logs Destination",
            Self::GameRoot => "Select Game Installation Folder",
            Self::DocumentsRoot => "Select Documents / INI Folder",
            Self::ModsFolder => "Select Staging Mods Folder",
            Self::CustomScanFolder => "Select Custom Scan Folder",
        }
    }

    /// Resolves the best starting directory from the current [`SettingsDraft`].
    #[must_use]
    pub fn initial_dir(self, draft: &SettingsDraft) -> Option<PathBuf> {
        let raw = match self {
            Self::UnsolvedLogsDestination => &draft.unsolved_logs_destination,
            Self::GameRoot => &draft.game_root,
            Self::DocumentsRoot => &draft.documents_root,
            Self::ModsFolder => &draft.mods_folder,
            Self::CustomScanFolder => &draft.custom_scan_folder,
        };
        non_empty_path(raw)
    }

    /// Converts a picked folder path into the corresponding [`FieldEdit`].
    #[must_use]
    pub fn into_field_edit(self, path: PathBuf) -> FieldEdit {
        let rendered = path.display().to_string();
        match self {
            Self::UnsolvedLogsDestination => FieldEdit::UnsolvedLogsDestination(rendered),
            Self::GameRoot => FieldEdit::GameRoot(rendered),
            Self::DocumentsRoot => FieldEdit::DocumentsRoot(rendered),
            Self::ModsFolder => FieldEdit::ModsFolder(rendered),
            Self::CustomScanFolder => FieldEdit::CustomScanFolder(rendered),
        }
    }
}

/// Identifies a Settings single-file picker field executed locally through `shell::desktop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsFilePicker {
    GameExecutable,
    PapyrusLogPath,
}

impl SettingsFilePicker {
    /// Dialog window title shown by the native OS file picker.
    #[must_use]
    pub const fn dialog_title(self) -> &'static str {
        match self {
            Self::GameExecutable => "Select Game Executable",
            Self::PapyrusLogPath => "Select Papyrus Log File",
        }
    }

    /// Primary file extension filter label and extensions for this picker target.
    #[must_use]
    pub const fn file_filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::GameExecutable => ("Executables (*.exe)", &["exe"]),
            Self::PapyrusLogPath => ("Log Files (*.log)", &["log"]),
        }
    }

    /// Resolves the best starting directory from the current [`SettingsDraft`].
    #[must_use]
    pub fn initial_dir(self, draft: &SettingsDraft) -> Option<PathBuf> {
        match self {
            Self::GameExecutable => non_empty_path(&draft.game_executable)
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .or_else(|| non_empty_path(&draft.game_root)),
            Self::PapyrusLogPath => non_empty_path(&draft.papyrus_log_path)
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .or_else(|| non_empty_path(&draft.documents_root)),
        }
    }

    /// Converts a picked file path into the corresponding [`FieldEdit`].
    #[must_use]
    pub fn into_field_edit(self, path: PathBuf) -> FieldEdit {
        let rendered = path.display().to_string();
        match self {
            Self::GameExecutable => FieldEdit::GameExecutable(rendered),
            Self::PapyrusLogPath => FieldEdit::PapyrusLogPath(rendered),
        }
    }
}

/// Single collapsed edit union for every editable field inside [`SettingsDraft`].
///
/// Funneling all text edits, toggles, option pills, clear buttons, picker selections, and FormID
/// list mutations through one [`crate::workspaces::settings::Message::Edit`] variant guarantees
/// that inline validation, clamping, and `save_status_message` clearing stay consistent in one
/// place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldEdit {
    ManagedGame(GameId),
    GameVersion(GameVersionSelection),
    UpdateCheck(bool),
    UpdateSource(UpdateSource),
    FcxMode(bool),
    SimplifyLogs(bool),
    ShowStatistics(bool),
    FormIdValueLookup(bool),
    MoveUnsolvedLogs(bool),
    UnsolvedLogsDestination(String),
    AutoSwitchAfterScan(bool),
    MaxConcurrentScans(u32),
    GameRoot(String),
    GameExecutable(String),
    DocumentsRoot(String),
    ModsFolder(String),
    CustomScanFolder(String),
    PapyrusLogPath(String),
    AddFormIdDatabases(Vec<PathBuf>),
    RemoveFormIdDatabase(usize),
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
    /// `classic-path-core` + `classic-version-registry-core`.
    #[must_use]
    pub fn to_user_settings_update(&self) -> UserSettingsUpdate {
        let game_root = trimmed_non_empty(&self.game_root);
        let raw_exe = trimmed_non_empty(&self.game_executable);
        let fallback_exe_name = VersionRegistry::embedded()
            .resolve_executable_name(self.managed_game, self.game_version_selection.as_str());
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

    /// Adds unique FormID database paths to the current draft list (case-insensitive dedup).
    ///
    /// Returns `true` when at least one new entry was appended.
    pub fn add_formid_databases(&mut self, paths: Vec<PathBuf>) -> bool {
        let mut added = false;
        for path in paths {
            let rendered = path.display().to_string();
            let trimmed = rendered.trim();
            if trimmed.is_empty() {
                continue;
            }
            let already_present = self
                .formid_databases
                .iter()
                .any(|existing| existing.trim().eq_ignore_ascii_case(trimmed));
            if !already_present {
                self.formid_databases.push(trimmed.to_string());
                added = true;
            }
        }
        added
    }

    /// Removes the FormID database path at `index`, returning `true` if an entry was removed.
    pub fn remove_formid_database(&mut self, index: usize) -> bool {
        if index < self.formid_databases.len() {
            self.formid_databases.remove(index);
            true
        } else {
            false
        }
    }
}

/// Returns `Some(trimmed)` when `value` contains non-whitespace characters.
#[must_use]
pub(crate) fn trimmed_non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Converts a non-empty trimmed path string into a [`PathBuf`].
#[must_use]
pub(crate) fn non_empty_path(value: &str) -> Option<PathBuf> {
    trimmed_non_empty(value).map(PathBuf::from)
}

#[cfg(test)]
#[path = "draft_tests.rs"]
mod tests;
