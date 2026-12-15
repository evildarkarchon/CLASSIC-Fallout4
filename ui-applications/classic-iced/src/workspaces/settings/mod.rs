//! `Settings` vertical workspace module (`General`, `Scanning`, `Paths`, plus a decoupled slot
//! for `Updates`).
//!
//! Owns **only** `User Settings` editing, section navigation, derived dirty tracking (never a
//! mirrored shell boolean), inline validation, ADR-0004 optimistic-concurrency conflict/reload
//! handling, local OS file/folder pickers, and the `Dirty Settings Guard` leave flow.
//!
//! App Update Notifications and the `YAML Data Update Channel` live separately in
//! `crate::workspaces::updates`.

pub mod draft;
pub mod view;
pub mod workflow;

use std::path::{Path, PathBuf};

use classic_scanlog_core::custom_scan::validate_custom_scan_folder;
use classic_user_settings_core::{CommitEligibility, Revision, UserSettings, UserSettingsUpdate};
use iced::{Task, window};

use crate::shell::modals::{ActiveModal, PendingSettingsLeave};
use crate::shell::signal::{SettingsSection, SettingsUpdateSource, ShellSignal};
use crate::shell::state::{Workspace, is_missing_settings_fallback};
use crate::shell::workflow::{UserSettingsCommitOutcome, format_update_diagnostic};

pub use draft::{
    FieldEdit, GAME_VERSION_OPTIONS, MAX_CONCURRENT_SCANS_LIMIT, SettingsDraft, SettingsFilePicker,
    SettingsFolderPicker, UPDATE_SOURCE_OPTIONS, game_version_label,
};

/// Optimistic-concurrency conflict recorded when `AcceptedUserSettingsUpdate::commit` returns
/// `UserSettingsCommitOutcome::Conflict`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsConflict {
    pub expected_revision: Revision,
    pub actual_revision: Revision,
}

/// Read-only shell context passed to [`SettingsWorkspace::reduce`] and
/// [`SettingsWorkspace::confirm_save_and_leave`].
#[derive(Debug, Clone, Copy)]
pub struct SettingsContext<'a> {
    pub classic_root: &'a Path,
    pub settings: &'a UserSettings,
    pub main_window_id: Option<window::Id>,
}

/// Scoped messages handled by [`SettingsWorkspace::reduce`].
#[derive(Debug, Clone)]
pub enum Message {
    SelectSection(SettingsSection),
    Edit(FieldEdit),
    BrowseFolder(SettingsFolderPicker),
    FolderPicked {
        target: SettingsFolderPicker,
        path: Option<PathBuf>,
    },
    BrowseFile(SettingsFilePicker),
    FilePicked {
        target: SettingsFilePicker,
        path: Option<PathBuf>,
    },
    BrowseFormIdDatabases,
    FormIdDatabasesPicked(Vec<PathBuf>),
    ResetToDefaults,
    Discard,
    Save,
    Saved(UserSettingsCommitOutcome),
    ReloadLatest,
    Reloaded(Result<Box<UserSettings>, String>),
    OpenDegradedDetails,
}

/// Pure side-effect intents emitted by [`SettingsWorkspace::reduce`] and executed by
/// [`workflow::execute`].
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    PickFolder {
        target: SettingsFolderPicker,
        window_id: Option<window::Id>,
        title: String,
        initial_dir: Option<PathBuf>,
    },
    PickFile {
        target: SettingsFilePicker,
        window_id: Option<window::Id>,
        title: String,
        initial_dir: Option<PathBuf>,
        filter_name: &'static str,
        extensions: &'static [&'static str],
    },
    PickFormIdDatabases {
        window_id: Option<window::Id>,
        title: String,
        initial_dir: Option<PathBuf>,
    },
    CommitSettings {
        classic_root: PathBuf,
        base_settings: Box<UserSettings>,
        update: Box<UserSettingsUpdate>,
    },
    ReloadSettings {
        classic_root: PathBuf,
    },
}

/// Combined local side effects and cross-workspace [`ShellSignal`]s returned by
/// [`SettingsWorkspace`] transitions.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    pub effects: Vec<Effect>,
    pub signals: Vec<ShellSignal>,
}

impl Outcome {
    /// Returns an empty outcome with no effects or signals.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            effects: Vec::new(),
            signals: Vec::new(),
        }
    }

    /// Creates an outcome carrying a single local [`Effect`].
    #[must_use]
    pub fn effect(effect: Effect) -> Self {
        Self {
            effects: vec![effect],
            signals: Vec::new(),
        }
    }

    /// Creates an outcome carrying a single [`ShellSignal`].
    #[must_use]
    pub fn signal(signal: ShellSignal) -> Self {
        Self {
            effects: Vec::new(),
            signals: vec![signal],
        }
    }

    /// Appends another [`Outcome`] into `self`, preserving signal and effect ordering.
    pub fn extend(&mut self, other: Self) {
        self.effects.extend(other.effects);
        self.signals.extend(other.signals);
    }
}

/// Complete state slice and pure reducer for the `Settings` workspace.
#[derive(Debug, Clone)]
pub struct SettingsWorkspace {
    active_section: SettingsSection,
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
}

impl SettingsWorkspace {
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
        }
    }

    /// Returns `true` when any editable Settings control differs from the opened baseline.
    ///
    /// Derived directly from `self.draft != self.baseline` with zero manual dirty-flag sync.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.draft != self.baseline
    }

    /// Returns `true` while an explicit `Save Settings` commit is in flight.
    #[must_use]
    pub const fn is_saving(&self) -> bool {
        self.saving
    }

    /// Returns `true` while a `Reload Latest Settings` read is in flight.
    #[must_use]
    pub const fn is_reloading(&self) -> bool {
        self.reloading
    }

    /// Returns the currently selected Settings sub-navigation section.
    #[must_use]
    pub const fn active_section(&self) -> SettingsSection {
        self.active_section
    }

    /// Switches the active Settings sub-navigation section.
    pub fn set_active_section(&mut self, section: SettingsSection) {
        self.active_section = section;
    }

    /// Synchronizes the Settings workspace when another workflow commits or reloads
    /// [`UserSettings`].
    ///
    /// Preserves unsaved edits if the user currently has dirty draft changes; otherwise updates
    /// both `baseline` and `draft` cleanly without clearing `save_status_message` or
    /// `commit_diagnostics`.
    pub fn on_settings_updated(&mut self, settings: &UserSettings, _source: SettingsUpdateSource) {
        if !self.is_dirty() {
            self.sync_from_settings(settings);
        }
    }

    /// Initiates the `Dirty Settings Guard` flow for a deferred navigation or window close.
    ///
    /// If the workspace is not dirty, immediately emits
    /// [`ShellSignal::CompletePendingSettingsLeave`] without opening a modal.
    #[must_use]
    pub fn begin_dirty_leave(&mut self, target: PendingSettingsLeave) -> Outcome {
        if !self.is_dirty() {
            return Outcome::signal(ShellSignal::CompletePendingSettingsLeave(target));
        }
        self.pending_leave = Some(target);
        Outcome::signal(ShellSignal::OpenModal(ActiveModal::DirtySettingsGuard {
            target,
        }))
    }

    /// Discards unsaved edits, closes the `Dirty Settings Guard` modal, and completes any armed
    /// [`PendingSettingsLeave`].
    #[must_use]
    pub fn confirm_discard_leave(&mut self) -> Outcome {
        let target = self.pending_leave.take();
        self.discard_edits();
        let mut outcome = Outcome::signal(ShellSignal::CloseModal);
        if let Some(target) = target {
            outcome
                .signals
                .push(ShellSignal::CompletePendingSettingsLeave(target));
        }
        outcome
    }

    /// Closes the `Dirty Settings Guard` modal and begins saving settings before completing the
    /// armed [`PendingSettingsLeave`].
    #[must_use]
    pub fn confirm_save_and_leave(&mut self, ctx: SettingsContext<'_>) -> Outcome {
        let mut outcome = Outcome::signal(ShellSignal::CloseModal);
        outcome.extend(self.begin_save(ctx));
        outcome
    }

    /// Cancels an active `Dirty Settings Guard` leave request (`Stay` / Escape), preserving draft
    /// edits.
    pub fn cancel_dirty_leave(&mut self) {
        self.pending_leave = None;
    }

    /// Pure MVU reducer for all Settings workspace messages.
    #[must_use]
    pub fn reduce(&mut self, message: Message, ctx: SettingsContext<'_>) -> Outcome {
        match message {
            Message::SelectSection(section) => {
                self.active_section = section;
                Outcome::empty()
            }
            Message::Edit(edit) => {
                self.apply_field_edit(edit, ctx);
                Outcome::empty()
            }
            Message::BrowseFolder(target) => {
                if self.saving || self.reloading {
                    return Outcome::empty();
                }
                Outcome::effect(Effect::PickFolder {
                    target,
                    window_id: ctx.main_window_id,
                    title: target.dialog_title().to_string(),
                    initial_dir: target.initial_dir(&self.draft),
                })
            }
            Message::FolderPicked { target, path } => {
                if let Some(path) = path {
                    self.apply_field_edit(target.into_field_edit(path), ctx);
                }
                Outcome::empty()
            }
            Message::BrowseFile(target) => {
                if self.saving || self.reloading {
                    return Outcome::empty();
                }
                let (filter_name, extensions) = target.file_filter();
                Outcome::effect(Effect::PickFile {
                    target,
                    window_id: ctx.main_window_id,
                    title: target.dialog_title().to_string(),
                    initial_dir: target.initial_dir(&self.draft),
                    filter_name,
                    extensions,
                })
            }
            Message::FilePicked { target, path } => {
                if let Some(path) = path {
                    self.apply_field_edit(target.into_field_edit(path), ctx);
                }
                Outcome::empty()
            }
            Message::BrowseFormIdDatabases => {
                if self.saving || self.reloading {
                    return Outcome::empty();
                }
                let initial_dir = Some(ctx.classic_root.join("CLASSIC Data").join("databases"));
                Outcome::effect(Effect::PickFormIdDatabases {
                    window_id: ctx.main_window_id,
                    title: "Select Additional FormID Databases".to_string(),
                    initial_dir,
                })
            }
            Message::FormIdDatabasesPicked(paths) => {
                if !paths.is_empty() {
                    self.apply_field_edit(FieldEdit::AddFormIdDatabases(paths), ctx);
                }
                Outcome::empty()
            }
            Message::ResetToDefaults => {
                if !self.saving && !self.reloading {
                    self.reset_to_published_defaults();
                }
                Outcome::empty()
            }
            Message::Discard => {
                if !self.saving && !self.reloading {
                    self.discard_edits();
                }
                Outcome::empty()
            }
            Message::Save => self.begin_save(ctx),
            Message::Saved(outcome) => self.handle_saved(outcome, ctx),
            Message::ReloadLatest => {
                if self.saving || self.reloading {
                    return Outcome::empty();
                }
                self.reloading = true;
                self.save_error = None;
                self.save_status_message = None;
                Outcome::effect(Effect::ReloadSettings {
                    classic_root: ctx.classic_root.to_path_buf(),
                })
            }
            Message::Reloaded(result) => self.handle_reloaded(result, ctx),
            Message::OpenDegradedDetails => Outcome::signal(ShellSignal::OpenModal(
                ActiveModal::DegradedSettingsDiagnostics,
            )),
        }
    }

    /// Executes a local Settings [`Effect`] on the shared Tokio runtime via [`workflow::execute`].
    pub fn execute(effect: Effect) -> Task<Message> {
        workflow::execute(effect)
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

    /// Validates `Custom Scan Folder` inline via
    /// `classic-scanlog-core::custom_scan::validate_custom_scan_folder`.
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

    // -------------------------------------------------------------------------
    // Internal pure reducer helpers
    // -------------------------------------------------------------------------

    /// Single invariant funnel for every [`FieldEdit`] mutation.
    fn apply_field_edit(&mut self, edit: FieldEdit, ctx: SettingsContext<'_>) {
        if self.saving || self.reloading {
            return;
        }

        match edit {
            FieldEdit::ManagedGame(game) => {
                if self.draft.managed_game == game {
                    return;
                }
                self.draft.managed_game = game;
                self.draft.formid_databases = ctx
                    .settings
                    .crash_log_scan_settings()
                    .formid_databases_for_game(game)
                    .into_iter()
                    .map(str::to_string)
                    .collect();
            }
            FieldEdit::GameVersion(version) => {
                self.draft.game_version_selection = version;
            }
            FieldEdit::UpdateCheck(enabled) => {
                self.draft.update_check = enabled;
            }
            FieldEdit::UpdateSource(source) => {
                self.draft.update_source = source;
            }
            FieldEdit::FcxMode(enabled) => {
                self.draft.fcx_mode = enabled;
            }
            FieldEdit::SimplifyLogs(enabled) => {
                self.draft.simplify_logs = enabled;
            }
            FieldEdit::ShowStatistics(enabled) => {
                self.draft.show_statistics = enabled;
            }
            FieldEdit::FormIdValueLookup(enabled) => {
                self.draft.formid_value_lookup = enabled;
            }
            FieldEdit::MoveUnsolvedLogs(enabled) => {
                self.draft.move_unsolved_logs = enabled;
            }
            FieldEdit::UnsolvedLogsDestination(value) => {
                self.draft.unsolved_logs_destination = value;
                self.validate_unsolved_logs_destination_inline();
            }
            FieldEdit::AutoSwitchAfterScan(enabled) => {
                self.draft.auto_switch_after_scan = enabled;
            }
            FieldEdit::MaxConcurrentScans(value) => {
                self.draft.max_concurrent_scans = value.min(MAX_CONCURRENT_SCANS_LIMIT);
            }
            FieldEdit::GameRoot(value) => {
                self.draft.game_root = value;
            }
            FieldEdit::GameExecutable(value) => {
                self.draft.game_executable = value;
            }
            FieldEdit::DocumentsRoot(value) => {
                self.draft.documents_root = value;
            }
            FieldEdit::ModsFolder(value) => {
                self.draft.mods_folder = value;
            }
            FieldEdit::CustomScanFolder(value) => {
                self.draft.custom_scan_folder = value;
                self.validate_custom_scan_inline(ctx.classic_root);
            }
            FieldEdit::PapyrusLogPath(value) => {
                self.draft.papyrus_log_path = value;
            }
            FieldEdit::AddFormIdDatabases(paths) => {
                if paths.is_empty() {
                    return;
                }
                self.draft.add_formid_databases(paths);
            }
            FieldEdit::RemoveFormIdDatabase(index) => {
                if !self.draft.remove_formid_database(index) {
                    return;
                }
            }
        }

        self.save_status_message = None;
    }

    fn begin_save(&mut self, ctx: SettingsContext<'_>) -> Outcome {
        if self.saving || self.reloading {
            return Outcome::empty();
        }
        if ctx.settings.commit_eligibility() == CommitEligibility::BlockedUntrusted {
            self.pending_leave = None;
            self.save_error = Some(
                "User Settings are in degraded read-only mode. Repair CLASSIC Settings.yaml and reload before saving."
                    .to_string(),
            );
            return Outcome::empty();
        }

        let is_missing_fallback = is_missing_settings_fallback(ctx.settings);
        if !self.is_dirty() && !is_missing_fallback {
            if let Some(target) = self.pending_leave.take() {
                return Outcome::signal(ShellSignal::CompletePendingSettingsLeave(target));
            }
            return Outcome::empty();
        }

        if !self.validate_before_save(ctx.classic_root) {
            self.pending_leave = None;
            return Outcome::empty();
        }

        self.saving = true;
        self.conflict = None;
        self.rejection_diagnostics.clear();
        self.save_error = None;
        self.save_status_message = None;

        let update = self.draft.to_user_settings_update();
        Outcome::effect(Effect::CommitSettings {
            classic_root: ctx.classic_root.to_path_buf(),
            base_settings: Box::new(ctx.settings.clone()),
            update: Box::new(update),
        })
    }

    fn handle_saved(
        &mut self,
        outcome: UserSettingsCommitOutcome,
        ctx: SettingsContext<'_>,
    ) -> Outcome {
        self.saving = false;
        match outcome {
            UserSettingsCommitOutcome::Committed {
                reopened,
                revision: _,
                diagnostics,
            } => {
                let previous_custom_scan = ctx
                    .settings
                    .crash_log_scan_settings()
                    .custom_scan_input()
                    .map(str::to_string);
                let next_custom_scan = reopened
                    .crash_log_scan_settings()
                    .custom_scan_input()
                    .map(str::to_string);
                let previous_game_root = ctx
                    .settings
                    .game_setup_settings()
                    .game_root()
                    .map(str::to_string);
                let next_game_root = reopened
                    .game_setup_settings()
                    .game_root()
                    .map(str::to_string);

                self.sync_from_settings(&reopened);
                self.commit_diagnostics =
                    diagnostics.iter().map(format_update_diagnostic).collect();
                self.save_status_message = Some("Settings saved.".to_string());

                let pending_leave = self.pending_leave.take();
                let leaving_to_close =
                    matches!(pending_leave, Some(PendingSettingsLeave::CloseWindow(_)));
                let leaving_to_backups = matches!(
                    pending_leave,
                    Some(PendingSettingsLeave::Navigate(Workspace::Backups))
                );

                let mut signals = vec![ShellSignal::UserSettingsUpdated {
                    settings: reopened,
                    source: SettingsUpdateSource::SettingsSave,
                }];
                if previous_custom_scan != next_custom_scan {
                    signals.push(ShellSignal::DiscoverReports);
                }
                if previous_game_root != next_game_root && !leaving_to_close && !leaving_to_backups
                {
                    signals.push(ShellSignal::RefreshBackupStatuses);
                }
                if let Some(target) = pending_leave {
                    signals.push(ShellSignal::CompletePendingSettingsLeave(target));
                }

                Outcome {
                    effects: Vec::new(),
                    signals,
                }
            }
            UserSettingsCommitOutcome::Conflict {
                expected_revision,
                actual_revision,
            } => {
                self.pending_leave = None;
                self.commit_diagnostics.clear();
                self.save_status_message = None;
                self.conflict = Some(SettingsConflict {
                    expected_revision,
                    actual_revision,
                });
                Outcome::empty()
            }
            UserSettingsCommitOutcome::Rejected { diagnostics } => {
                self.pending_leave = None;
                self.rejection_diagnostics =
                    diagnostics.iter().map(format_update_diagnostic).collect();
                Outcome::empty()
            }
            UserSettingsCommitOutcome::Failed(err) => {
                self.pending_leave = None;
                self.save_error = Some(err);
                Outcome::empty()
            }
        }
    }

    fn handle_reloaded(
        &mut self,
        result: Result<Box<UserSettings>, String>,
        ctx: SettingsContext<'_>,
    ) -> Outcome {
        self.reloading = false;
        match result {
            Ok(reopened) => {
                let prev_game_root = ctx
                    .settings
                    .game_setup_settings()
                    .game_root()
                    .map(str::to_string);
                let next_game_root = reopened
                    .game_setup_settings()
                    .game_root()
                    .map(str::to_string);

                self.sync_from_settings(&reopened);
                self.commit_diagnostics.clear();
                self.save_status_message = Some("Reloaded latest settings from disk.".to_string());

                let mut signals = vec![ShellSignal::UserSettingsUpdated {
                    settings: reopened,
                    source: SettingsUpdateSource::SettingsReload,
                }];
                if prev_game_root != next_game_root {
                    signals.push(ShellSignal::RefreshBackupStatuses);
                }

                Outcome {
                    effects: Vec::new(),
                    signals,
                }
            }
            Err(err) => {
                self.save_error = Some(err);
                Outcome::empty()
            }
        }
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
