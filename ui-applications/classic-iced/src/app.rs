//! Top-level MVU application state, pure `App::reduce -> Vec<Effect>`, thin `App::execute`,
//! subscriptions, and multi-window view dispatch.

use std::path::{Path, PathBuf};
use std::time::Duration;

use classic_resource_core::{BackupType, OpenBackupsDir, resolve_open_backups_dir};
use classic_scan_launch::{CrashLogScanIntent, CrashLogScanLaunchOverrides};
use classic_scan_presentation::{
    DisplayLine, DisplaySegment, DisplaySeverity, PendingRecoveryWithPrompt, ScanProgressTracker,
    render_event,
};
use classic_scanlog_core::scan_run::contract::{Cancellation, LocalIgnoreRecoveryDecision};
use classic_update_core::{
    ApprovedUpdate, describe_yaml_apply_confirmation, describe_yaml_rollback_confirmation,
};
use classic_user_settings_core::{
    CommitEligibility, Revision, UserSettings, UserSettingsFrontendTransitionOutcome,
    UserSettingsUpdate,
};
use iced::keyboard::{
    self, Key,
    key::{Code, Named, Physical},
};
use iced::mouse;
use iced::widget::{Id, image, operation};
use iced::{Element, Event, Size, Subscription, Task, Theme, event, window};

use crate::assets;
use crate::message::{Message, ScanLocationField};
use crate::single_instance;
use crate::state::backups::{
    ActiveBackupOperation, BackupOperationKind, BackupsState, backup_target_title, valid_game_root,
};
use crate::state::modals::{
    ActiveModal, DecisionKind, GameSetupIntakeModalState, HelpModalContent,
    LocalIgnoreRecoveryModalData,
};
use crate::state::papyrus::{
    MIN_PAPYRUS_WINDOW_HEIGHT, MIN_PAPYRUS_WINDOW_WIDTH, PapyrusState, PapyrusWindowSize,
};
use crate::state::results::ResultsState;
use crate::state::scan::{ActiveScanKind, ScanState, ScanSummaryData};
use crate::state::settings::{
    MAX_CONCURRENT_SCANS_LIMIT, PendingSettingsLeave, SettingsConflict, SettingsSection,
    SettingsState, YamlDataOperation, is_missing_settings_fallback,
};
use crate::state::shell::{
    MIN_MAIN_WINDOW_HEIGHT, MIN_MAIN_WINDOW_WIDTH, MainWindowGeometry, ShellState, Workspace,
};
use crate::theme;
use crate::views::{modals, papyrus_window, results as results_view, scan_presentation, shell};
use crate::widgets::modal::modal_overlay;
use crate::workflows::{
    backups as backups_workflow, desktop, game_files, papyrus as papyrus_workflow,
    results as results_workflow, scan as scan_workflow, settings as settings_workflow, timers,
    updates as updates_workflow,
};

/// Duration `"Copied!"` feedback remains visible before auto-clearing.
const CLIPBOARD_FEEDBACK_CLEAR_DELAY: Duration = Duration::from_millis(1500);

/// Idle window for coalescing burst OS `FileDropped` events into one acknowledgement strip.
const DROP_COALESCE_DELAY: Duration = Duration::from_millis(150);

/// Duration the non-blocking drop acknowledgement / shell notice strip remains visible.
const NOTICE_AUTO_CLEAR_DELAY: Duration = Duration::from_secs(5);

/// Identifies which UI field launched a native folder picker dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderPickerTarget {
    StagingModsFolder,
    CustomScanFolder,
    IntakeGameRoot,
    IntakeDocsRoot,
    SettingsUnsolvedLogsDest,
    SettingsGameRoot,
    SettingsDocumentsRoot,
    SettingsModsFolder,
    SettingsCustomScanFolder,
}

/// Identifies which Settings field launched a native single-file picker dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SingleFilePickerTarget {
    SettingsGameExecutable,
    SettingsPapyrusLogPath,
}

/// Pure side-effect intents emitted by [`App::reduce`] and executed by [`App::execute`].
///
/// Keeping side effects as inspectable data lets unit tests deterministically assert exact
/// workflow, desktop, window, and persistence intents without opaque `Task`s or OS popups.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    FocusMainWindow(window::Id),
    FocusPapyrusWindow(window::Id),
    OpenPapyrusWindow {
        width: u32,
        height: u32,
    },
    CloseWindow(window::Id),
    QueryWindowMaximized(window::Id),
    CollectCloseGeometry(window::Id),
    CollectAllCloseGeometry {
        main_id: window::Id,
        papyrus_id: window::Id,
    },
    CollectPapyrusCloseGeometry(window::Id),
    PersistIcedState {
        classic_root: PathBuf,
        revision: Revision,
        main_window: Option<MainWindowGeometry>,
        papyrus_window: Option<PapyrusWindowSize>,
        results_zoom_percent: Option<u16>,
        results_list_width_percent: Option<u8>,
    },
    PersistPapyrusWindowSize {
        classic_root: PathBuf,
        revision: Revision,
        size: PapyrusWindowSize,
    },
    RefreshBackupStatuses {
        game_root: PathBuf,
        generation: u64,
    },
    RunBackupOperation {
        game_root: PathBuf,
        backup_type: BackupType,
        kind: BackupOperationKind,
    },
    OpenBackupsDir(OpenBackupsDir),
    PersistScanLocation {
        field: ScanLocationField,
        classic_root: PathBuf,
        revision: Revision,
        value: Option<String>,
    },
    SaveGameSetupIntakePaths {
        classic_root: PathBuf,
        revision: Revision,
        game_root: String,
        docs_root: String,
    },
    RunCrashLogScan {
        classic_root: PathBuf,
        intent: CrashLogScanIntent,
        overrides: CrashLogScanLaunchOverrides,
    },
    SettleLocalIgnoreRecovery {
        decision: Option<LocalIgnoreRecoveryDecision>,
    },
    RunGameFilesScan {
        classic_root: PathBuf,
    },
    PickFolder {
        target: FolderPickerTarget,
        window_id: Option<window::Id>,
        title: String,
        initial_dir: Option<PathBuf>,
    },
    PickTargetedFiles {
        window_id: Option<window::Id>,
        title: String,
        initial_dir: Option<PathBuf>,
    },
    PickSingleFile {
        target: SingleFilePickerTarget,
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
    CheckAppUpdates {
        request_id: u64,
        is_manual: bool,
    },
    CheckYamlDataUpdates {
        classic_root: PathBuf,
        enabled: bool,
    },
    ApplyYamlDataUpdates {
        classic_root: PathBuf,
        enabled: bool,
        approved: ApprovedUpdate,
    },
    RollbackYamlDataUpdate,
    ScheduleDropCoalesceFlush {
        generation: u64,
    },
    ScheduleQueueNoticeClear {
        generation: u64,
    },
    ScheduleShellNoticeClear {
        generation: u64,
    },
    ScheduleResultsNoticeClear {
        generation: u64,
    },
    DiscoverReports {
        generation: u64,
        dirs: Vec<PathBuf>,
    },
    LoadReport {
        path: PathBuf,
        generation: u64,
    },
    ScheduleMarkdownChunkTick {
        generation: u64,
    },
    DeleteReport {
        path: PathBuf,
    },
    OpenFileLink(PathBuf),
    FocusResultsSearch,
    LoadHelpText {
        bundled_dir: PathBuf,
    },
    OpenExternalUrl(String),
    OpenPath(PathBuf),
    RevealPath(PathBuf),
    WriteClipboard {
        label: String,
        text: String,
        generation: u64,
    },
    ScheduleClipboardClear {
        generation: u64,
    },
    FocusNextWidget,
    FocusPreviousWidget,
    Exit,
}

/// Root MVU state for the `classic-iced` daemon.
pub struct App {
    pub classic_root: PathBuf,
    pub settings: UserSettings,
    pub shell: ShellState,
    pub scan: ScanState,
    pub results: ResultsState,
    pub backups: BackupsState,
    pub papyrus: PapyrusState,
    pub settings_state: SettingsState,
    pub active_modal: Option<ActiveModal>,
    pub cached_help_text: Option<String>,
    focus_pipe_name: Option<String>,
    logo_handle: Option<image::Handle>,

    // Non-cloneable runtime workflow handles kept out of pure presentation state (ADR-0009).
    active_cancellation: Option<Cancellation>,
    pending_recovery: Option<PendingRecoveryWithPrompt>,
    staged_recovery_settlement: Option<PendingRecoveryWithPrompt>,
    saved_recovery_modal: Option<LocalIgnoreRecoveryModalData>,
    launch_diagnostics_buffer: Vec<DisplayLine>,
}

impl App {
    /// Builds the initial `App` state and returns the `window::open` task (plus the async
    /// startup `GameSetupIntake` task when `UserSettings` is not `BlockedUntrusted`).
    pub fn boot(
        classic_root: PathBuf,
        settings: UserSettings,
        focus_pipe_name: Option<String>,
    ) -> (Self, Task<Message>) {
        let shell_state = ShellState::from_settings(&settings);
        let scan_state = ScanState::from_settings(&settings);
        let mut results_state = ResultsState::from_settings(&settings);
        let backups_state = BackupsState::new();
        let papyrus_state = PapyrusState::from_settings(&settings);
        let mut settings_state = SettingsState::from_settings(&settings);
        let initial_window_settings = Self::build_main_window_settings(&shell_state);

        let (main_id, open_task) = window::open(initial_window_settings);

        let startup_intake_task =
            if settings.commit_eligibility() != CommitEligibility::BlockedUntrusted {
                let intake = game_files::build_game_setup_intake(&classic_root, &settings);
                game_files::startup_game_setup_intake_task(
                    intake,
                    Message::StartupGameSetupIntakeFinished,
                )
            } else {
                Task::none()
            };

        let startup_update_task = if settings.update_preferences().update_check() {
            let request_id = settings_state.app_updates.begin_check(false);
            updates_workflow::check_app_updates_task(
                request_id,
                false,
                |request_id, is_manual, display| Message::AppUpdatesChecked {
                    request_id,
                    is_manual,
                    display,
                },
            )
        } else {
            Task::none()
        };

        let initial_discovery_gen = results_state.next_discovery_generation();
        let initial_dirs = results_workflow::collect_report_directories(
            &classic_root,
            &settings,
            &scan_state.custom_scan_folder,
            results_state.extra_report_dirs(),
        );
        let startup_discovery_task =
            results_workflow::discover_reports_task(initial_dirs, move |scanned_dirs, reports| {
                Message::ResultsDiscovered {
                    generation: initial_discovery_gen,
                    scanned_dirs,
                    reports,
                }
            });

        let mut app = Self {
            classic_root,
            settings,
            shell: shell_state,
            scan: scan_state,
            results: results_state,
            backups: backups_state,
            papyrus: papyrus_state,
            settings_state,
            active_modal: None,
            cached_help_text: None,
            focus_pipe_name,
            logo_handle: assets::logo_image_handle(),
            active_cancellation: None,
            pending_recovery: None,
            staged_recovery_settlement: None,
            saved_recovery_modal: None,
            launch_diagnostics_buffer: Vec::new(),
        };
        app.shell.main_window_id = Some(main_id);

        (
            app,
            Task::batch([
                open_task.map(Message::MainWindowOpened),
                startup_intake_task,
                startup_update_task,
                startup_discovery_task,
            ]),
        )
    }

    /// Constructs an `App` for headless unit and `iced_test::Simulator` tests without spawning
    /// OS windows, background startup tasks, or binding named pipes.
    pub fn new_for_testing(classic_root: PathBuf, settings: UserSettings) -> Self {
        let mut shell_state = ShellState::from_settings(&settings);
        shell_state.main_window_id = Some(window::Id::unique());
        let scan_state = ScanState::from_settings(&settings);
        let results_state = ResultsState::from_settings(&settings);
        let backups_state = BackupsState::new();
        let papyrus_state = PapyrusState::from_settings(&settings);
        let settings_state = SettingsState::from_settings(&settings);

        Self {
            classic_root,
            settings,
            shell: shell_state,
            scan: scan_state,
            results: results_state,
            backups: backups_state,
            papyrus: papyrus_state,
            settings_state,
            active_modal: None,
            cached_help_text: None,
            focus_pipe_name: None,
            logo_handle: assets::logo_image_handle(),
            active_cancellation: None,
            pending_recovery: None,
            staged_recovery_settlement: None,
            saved_recovery_modal: None,
            launch_diagnostics_buffer: Vec::new(),
        }
    }

    /// Returns whether any scan or `PendingRecovery` is currently active.
    #[must_use]
    pub fn is_scan_or_recovery_active(&self) -> bool {
        self.shell.is_scanning || self.scan.active_scan.is_busy() || self.pending_recovery.is_some()
    }

    /// Returns whether a synchronous `Game Files` scan is currently running.
    #[must_use]
    pub fn is_game_files_scan_active(&self) -> bool {
        matches!(self.scan.active_scan, ActiveScanKind::GameFilesRunning)
    }

    /// Returns whether the Results directory watcher subscription is currently paused (true while
    /// any scan, pending recovery, or shutdown drain is active).
    #[must_use]
    pub fn results_watcher_paused(&self) -> bool {
        self.is_scan_or_recovery_active() || self.shell.shutting_down
    }

    /// Returns all directories currently scanned for Autoscan Reports.
    #[must_use]
    pub fn results_discovery_directories(&self) -> Vec<PathBuf> {
        results_workflow::collect_report_directories(
            &self.classic_root,
            &self.settings,
            &self.scan.custom_scan_folder,
            self.results.extra_report_dirs(),
        )
    }

    /// Returns existing directories currently watched by the Results `notify-debouncer-mini`
    /// subscription.
    #[must_use]
    pub fn results_watched_directories(&self) -> Vec<PathBuf> {
        results_workflow::collect_watchable_directories(
            &self.classic_root,
            &self.settings,
            &self.scan.custom_scan_folder,
            self.results.extra_report_dirs(),
        )
    }

    /// Constructs Iced `window::Settings` for the main window from restored `UI.iced` state.
    pub fn build_main_window_settings(shell: &ShellState) -> window::Settings {
        let clamped = MainWindowGeometry::clamped(
            shell.main_window_maximized,
            shell.main_window_normal_size.0,
            shell.main_window_normal_size.1,
        );
        window::Settings {
            size: Size::new(clamped.width as f32, clamped.height as f32),
            min_size: Some(Size::new(
                MIN_MAIN_WINDOW_WIDTH as f32,
                MIN_MAIN_WINDOW_HEIGHT as f32,
            )),
            maximized: clamped.maximized,
            icon: assets::window_icon(),
            exit_on_close_request: false,
            ..window::Settings::default()
        }
    }

    /// Constructs Iced `window::Settings` for the detached `Papyrus Monitor` OS window.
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

    /// Returns the main window's Iced [`window::Id`].
    pub fn main_window_id(&self) -> Option<window::Id> {
        self.shell.main_window_id
    }

    /// Returns the detached `Papyrus Monitor` window's Iced [`window::Id`], when open.
    pub fn papyrus_window_id(&self) -> Option<window::Id> {
        self.papyrus.window_id
    }

    /// Returns the active [`Cancellation`] handle for tests inspecting synchronous cancellation.
    pub fn active_cancellation(&self) -> Option<&Cancellation> {
        self.active_cancellation.as_ref()
    }

    /// Returns whether a single-use [`PendingRecoveryWithPrompt`] is currently held awaiting choice.
    pub fn has_pending_recovery(&self) -> bool {
        self.pending_recovery.is_some()
    }

    /// Takes any staged [`PendingRecoveryWithPrompt`] queued for settlement (used by `execute`
    /// and testable in workflow integration tests).
    pub fn take_staged_recovery_settlement(&mut self) -> Option<PendingRecoveryWithPrompt> {
        self.staged_recovery_settlement.take()
    }

    /// Returns the title for `window_id`.
    pub fn title(&self, window_id: window::Id) -> String {
        if self.papyrus.window_id == Some(window_id) {
            "CLASSIC — Papyrus Monitor".to_string()
        } else {
            format!("CLASSIC — {}", self.shell.active_workspace.label())
        }
    }

    /// Returns the custom Variant A — Command Workbench theme.
    pub fn theme(&self, _window_id: window::Id) -> Theme {
        theme::workbench_theme()
    }

    /// Pure state transition function returning explicit [`Effect`] intents.
    pub fn reduce(&mut self, message: Message) -> Vec<Effect> {
        match message {
            Message::NavigateTo(workspace) => self.attempt_navigate(workspace),
            Message::OpenSettingsPaths => {
                if matches!(
                    self.active_modal,
                    Some(ActiveModal::BackupsFolderUnavailable)
                ) {
                    self.active_modal = None;
                }
                if self.shell.yaml_update_in_flight
                    && self.shell.active_workspace != Workspace::Settings
                {
                    self.record_yaml_lock_notice(
                        "Navigation is locked while a YAML Data update is in progress.",
                    );
                    return Vec::new();
                }
                self.settings_state.active_section = SettingsSection::Paths;
                self.attempt_navigate(Workspace::Settings)
            }
            Message::TopStripGameClicked => {
                if self.shell.yaml_update_in_flight
                    && self.shell.active_workspace != Workspace::Settings
                {
                    self.record_yaml_lock_notice(
                        "Navigation is locked while a YAML Data update is in progress.",
                    );
                    return Vec::new();
                }
                self.settings_state.active_section = SettingsSection::General;
                self.attempt_navigate(Workspace::Settings)
            }
            Message::TopStripCheckUpdatesClicked => self.trigger_manual_app_update_check(),
            Message::TopStripPapyrusClicked => {
                if let Some(papyrus_id) = self.papyrus.window_id {
                    return vec![Effect::FocusPapyrusWindow(papyrus_id)];
                }
                if self.papyrus.opening {
                    return Vec::new();
                }
                let size = self.papyrus.begin_open(&self.settings);
                self.shell.papyrus_active = true;
                vec![Effect::OpenPapyrusWindow {
                    width: size.width,
                    height: size.height,
                }]
            }
            Message::ClearShellNotice(generation) => {
                self.shell.clear_shell_notice_if_current(generation);
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Scan workspace quick actions, locations & Targeted Queue
            // ------------------------------------------------------------------
            Message::OpenCrashLogsFolder => {
                vec![Effect::OpenPath(self.classic_root.join("Crash Logs"))]
            }
            Message::StagingModsFolderChanged(value) => {
                self.scan.staging_mods_folder = value;
                self.scan.staging_mods_error = None;
                Vec::new()
            }
            Message::StagingModsFolderSubmitted => self.apply_staging_mods_folder_edit(),
            Message::BrowseStagingModsFolder => {
                let initial = non_empty_path(&self.scan.staging_mods_folder);
                vec![Effect::PickFolder {
                    target: FolderPickerTarget::StagingModsFolder,
                    window_id: self.shell.main_window_id,
                    title: "Select Staging Mods Folder".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::StagingModsFolderPicked(Some(path)) => {
                self.scan.staging_mods_folder = path.display().to_string();
                self.scan.staging_mods_error = None;
                self.apply_staging_mods_folder_edit()
            }
            Message::StagingModsFolderPicked(None) => Vec::new(),
            Message::ClearStagingModsFolder => {
                self.scan.staging_mods_folder.clear();
                self.scan.staging_mods_error = None;
                self.apply_staging_mods_folder_edit()
            }

            Message::CustomScanFolderChanged(value) => {
                self.scan.custom_scan_folder = value;
                // Clear validation error softly while typing without wiping input.
                self.scan.custom_scan_error = None;
                Vec::new()
            }
            Message::CustomScanFolderSubmitted => self.validate_and_apply_custom_scan_folder(),
            Message::BrowseCustomScanFolder => {
                let initial = non_empty_path(&self.scan.custom_scan_folder);
                vec![Effect::PickFolder {
                    target: FolderPickerTarget::CustomScanFolder,
                    window_id: self.shell.main_window_id,
                    title: "Select Custom Scan Folder".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::CustomScanFolderPicked(Some(path)) => {
                self.scan.custom_scan_folder = path.display().to_string();
                self.validate_and_apply_custom_scan_folder()
            }
            Message::CustomScanFolderPicked(None) => Vec::new(),
            Message::ClearCustomScanFolder => {
                self.scan.custom_scan_folder.clear();
                self.scan.custom_scan_error = None;
                self.validate_and_apply_custom_scan_folder()
            }
            Message::ScanLocationPersisted { field, result } => {
                match result {
                    Ok(reopened) => {
                        self.settings = reopened;
                        if !self.settings_state.is_dirty() {
                            self.settings_state.sync_from_settings(&self.settings);
                            self.sync_settings_dirty_flag();
                        }
                        match field {
                            ScanLocationField::StagingModsFolder => {
                                self.scan.staging_mods_session_only = false;
                                self.scan.staging_mods_error = None;
                            }
                            ScanLocationField::CustomScanFolder => {
                                self.scan.custom_scan_session_only = false;
                                self.scan.custom_scan_error = None;
                                return vec![self.discover_reports_effect()];
                            }
                        }
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "Failed to persist Scan Location setting");
                        match field {
                            ScanLocationField::StagingModsFolder => {
                                self.scan.staging_mods_error = Some(err);
                            }
                            ScanLocationField::CustomScanFolder => {
                                self.scan.custom_scan_error = Some(err);
                            }
                        }
                    }
                }
                Vec::new()
            }

            Message::BrowseTargetedFiles => {
                let initial = non_empty_path(&self.scan.custom_scan_folder)
                    .or_else(|| Some(self.classic_root.join("Crash Logs")));
                vec![Effect::PickTargetedFiles {
                    window_id: self.shell.main_window_id,
                    title: "Add Targeted Crash Logs".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::TargetedFilesPicked(paths) => {
                if paths.is_empty() || self.scan.active_scan.is_busy() {
                    return Vec::new();
                }
                let (added, duplicates) = self.scan.enqueue_targeted_paths(paths);
                if added == 0 && duplicates == 0 {
                    return Vec::new();
                }
                let msg = crate::state::scan::format_drop_acknowledgement(added, duplicates);
                let generation = self.scan.set_queue_notice(msg, false);
                vec![Effect::ScheduleQueueNoticeClear { generation }]
            }
            Message::RemoveTargetedQueueItem(index) => {
                if !self.scan.active_scan.is_busy() {
                    self.scan.remove_targeted_item(index);
                }
                Vec::new()
            }
            Message::ClearTargetedQueue => {
                if !self.scan.active_scan.is_busy() {
                    self.scan.clear_targeted_queue();
                }
                Vec::new()
            }
            Message::FlushDropAcknowledgement(generation) => {
                if let Some(notice_gen) = self.scan.flush_drop_burst(generation) {
                    return vec![Effect::ScheduleQueueNoticeClear {
                        generation: notice_gen,
                    }];
                }
                Vec::new()
            }
            Message::ClearQueueNotice(generation) => {
                self.scan.clear_queue_notice_if_current(generation);
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Crash Log Scan Run, PendingRecovery & Game Files scan workflows
            // ------------------------------------------------------------------
            Message::StartCrashLogScan => self.start_crash_log_scan(),
            Message::StartGameFilesScan => self.start_game_files_scan(),
            Message::CancelActiveScan => self.cancel_active_scan(),
            Message::OpenLatestScanSummary => {
                if let Some(summary) = self.scan.latest_scan_summary.clone() {
                    self.open_modal(ActiveModal::ScanSummary(summary));
                }
                Vec::new()
            }
            Message::OpenResultsFromSummary => {
                self.active_modal = None;
                self.scan.clear_hover();
                if self.shell.yaml_update_in_flight {
                    self.record_yaml_lock_notice(
                        "Navigation is locked while a YAML Data update is in progress.",
                    );
                    return Vec::new();
                }
                if self.shell.active_workspace == Workspace::Settings
                    && self.settings_state.is_dirty()
                {
                    self.open_modal(ActiveModal::DirtySettingsGuard {
                        target: PendingSettingsLeave::Navigate(Workspace::Results),
                    });
                    return Vec::new();
                }
                self.shell.active_workspace = Workspace::Results;
                self.results.request_select_newest_new();
                let mut effects = Vec::new();
                // Only select immediately if the latest scan's reports are already in the list;
                // otherwise keep `pending_select_newest_new` armed so the refreshed discovery batch
                // selects the truly newest session-new report instead of an older unread one.
                if self
                    .results
                    .contains_all_reports(&self.scan.latest_report_paths)
                    && let Some((path, generation)) =
                        self.results.select_newest_session_report(false)
                {
                    self.shell.session_new_reports_count = self.results.unread_count();
                    effects.push(Effect::LoadReport { path, generation });
                }
                effects.push(self.discover_reports_effect());
                effects
            }
            Message::CrashLogScanStream(stream_event) => {
                self.handle_scan_stream_event(stream_event)
            }
            Message::SettleLocalIgnoreRecovery(decision) => {
                self.settle_local_ignore_recovery(decision)
            }
            Message::GameFilesScanFinished(result) => self.handle_game_files_scan_finished(result),
            Message::StartupGameSetupIntakeFinished(result) => {
                self.handle_startup_game_setup_intake_finished(result)
            }

            // ------------------------------------------------------------------
            // Unified first-run Game Setup Intake modal
            // ------------------------------------------------------------------
            Message::IntakeGameRootChanged(value) => {
                if let Some(ActiveModal::GameSetupIntake(state)) = &mut self.active_modal {
                    state.game_root_input = value;
                    state.game_root_proposed = false;
                    state.save_error = None;
                    state.revalidate();
                }
                Vec::new()
            }
            Message::IntakeBrowseGameRoot => {
                let initial = match &self.active_modal {
                    Some(ActiveModal::GameSetupIntake(state)) => {
                        non_empty_path(&state.game_root_input)
                    }
                    _ => None,
                };
                vec![Effect::PickFolder {
                    target: FolderPickerTarget::IntakeGameRoot,
                    window_id: self.shell.main_window_id,
                    title: "Select Game Installation Folder".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::IntakeGameRootPicked(Some(path)) => {
                if let Some(ActiveModal::GameSetupIntake(state)) = &mut self.active_modal {
                    state.game_root_input = path.display().to_string();
                    state.game_root_proposed = false;
                    state.save_error = None;
                    state.revalidate();
                }
                Vec::new()
            }
            Message::IntakeGameRootPicked(None) => Vec::new(),
            Message::IntakeDocsRootChanged(value) => {
                if let Some(ActiveModal::GameSetupIntake(state)) = &mut self.active_modal {
                    state.docs_root_input = value;
                    state.docs_root_proposed = false;
                    state.save_error = None;
                    state.revalidate();
                }
                Vec::new()
            }
            Message::IntakeBrowseDocsRoot => {
                let initial = match &self.active_modal {
                    Some(ActiveModal::GameSetupIntake(state)) => {
                        non_empty_path(&state.docs_root_input)
                    }
                    _ => None,
                };
                vec![Effect::PickFolder {
                    target: FolderPickerTarget::IntakeDocsRoot,
                    window_id: self.shell.main_window_id,
                    title: "Select Documents / INI Folder".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::IntakeDocsRootPicked(Some(path)) => {
                if let Some(ActiveModal::GameSetupIntake(state)) = &mut self.active_modal {
                    state.docs_root_input = path.display().to_string();
                    state.docs_root_proposed = false;
                    state.save_error = None;
                    state.revalidate();
                }
                Vec::new()
            }
            Message::IntakeDocsRootPicked(None) => Vec::new(),
            Message::IntakeSaveSetupPaths => {
                let Some(ActiveModal::GameSetupIntake(state)) = &mut self.active_modal else {
                    return Vec::new();
                };
                state.revalidate();
                if !state.can_save() {
                    return Vec::new();
                }
                state.saving = true;
                state.save_error = None;
                let game_root = state.game_root_input.trim().to_string();
                let docs_root = state.docs_root_input.trim().to_string();
                vec![Effect::SaveGameSetupIntakePaths {
                    classic_root: self.classic_root.clone(),
                    revision: self.settings.revision().clone(),
                    game_root,
                    docs_root,
                }]
            }
            Message::IntakeSkipForNow => {
                if let Some(ActiveModal::GameSetupIntake(state)) = &self.active_modal
                    && !state.saving
                {
                    self.active_modal = None;
                }
                Vec::new()
            }
            Message::IntakeSetupPathsSaved(result) => {
                match result {
                    Ok(reopened) => {
                        let prev_game_root = self
                            .settings
                            .game_setup_settings()
                            .game_root()
                            .map(str::to_string);
                        let next_game_root = reopened
                            .game_setup_settings()
                            .game_root()
                            .map(str::to_string);
                        self.settings = reopened;
                        if !self.settings_state.is_dirty() {
                            self.settings_state.sync_from_settings(&self.settings);
                            self.sync_settings_dirty_flag();
                        }
                        self.papyrus.sync_from_settings(&self.settings);
                        if matches!(self.active_modal, Some(ActiveModal::GameSetupIntake(_))) {
                            self.active_modal = None;
                        }
                        if prev_game_root != next_game_root {
                            return self.refresh_backups_for_current_game_root();
                        }
                    }
                    Err(err) => {
                        if let Some(ActiveModal::GameSetupIntake(state)) = &mut self.active_modal {
                            state.saving = false;
                            state.save_error = Some(err);
                        }
                    }
                }
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Modals (Informational & Decision tiers)
            // ------------------------------------------------------------------
            Message::OpenHelp => {
                if let Some(cached) = self.cached_help_text.clone() {
                    self.open_modal(ActiveModal::Help {
                        content: HelpModalContent::Loaded(cached),
                    });
                    return Vec::new();
                }
                self.open_modal(ActiveModal::Help {
                    content: HelpModalContent::Loading,
                });
                let bundled_dir = self.classic_root.join("CLASSIC Data").join("databases");
                vec![Effect::LoadHelpText { bundled_dir }]
            }
            Message::HelpLoaded(result) => {
                match result {
                    Ok(text) => {
                        self.cached_help_text = Some(text.clone());
                        if matches!(self.active_modal, Some(ActiveModal::Help { .. })) {
                            self.active_modal = Some(ActiveModal::Help {
                                content: HelpModalContent::Loaded(text),
                            });
                        }
                    }
                    Err(err) => {
                        if matches!(self.active_modal, Some(ActiveModal::Help { .. })) {
                            self.active_modal = Some(ActiveModal::Help {
                                content: HelpModalContent::Error(err),
                            });
                        }
                    }
                }
                Vec::new()
            }
            Message::OpenAbout => {
                self.open_modal(ActiveModal::About);
                Vec::new()
            }
            Message::OpenDegradedSettingsDetails => {
                self.open_modal(ActiveModal::DegradedSettingsDiagnostics);
                Vec::new()
            }
            Message::DismissModal => {
                self.active_modal = None;
                Vec::new()
            }
            Message::ModalBackdropClicked => {
                if self
                    .active_modal
                    .as_ref()
                    .is_some_and(ActiveModal::dismisses_on_backdrop)
                {
                    self.active_modal = None;
                }
                Vec::new()
            }
            Message::ModalEscapePressed => match &self.active_modal {
                None => Vec::new(),
                Some(ActiveModal::LocalIgnoreRecovery(_)) => {
                    // Escape on Local Ignore Recovery Decision maps strictly to safe `Cancel Scan`
                    // (`settle(None)`), leaving malformed Local Ignore untouched.
                    self.settle_local_ignore_recovery(None)
                }
                Some(ActiveModal::GameSetupIntake(state)) => {
                    if !state.saving {
                        self.active_modal = None;
                    }
                    Vec::new()
                }
                Some(ActiveModal::DirtySettingsGuard { .. }) => {
                    self.active_modal = None;
                    self.settings_state.pending_leave = None;
                    Vec::new()
                }
                Some(ActiveModal::Decision {
                    kind: DecisionKind::CancelActiveWorkAndExit,
                    ..
                }) => {
                    self.active_modal = self
                        .saved_recovery_modal
                        .take()
                        .map(ActiveModal::LocalIgnoreRecovery);
                    Vec::new()
                }
                Some(_) => {
                    self.active_modal = None;
                    Vec::new()
                }
            },
            Message::CancelDecisionModal => {
                if matches!(
                    self.active_modal,
                    Some(ActiveModal::Decision {
                        kind: DecisionKind::CancelActiveWorkAndExit,
                        ..
                    })
                ) {
                    self.active_modal = self
                        .saved_recovery_modal
                        .take()
                        .map(ActiveModal::LocalIgnoreRecovery);
                } else if matches!(self.active_modal, Some(ActiveModal::Decision { .. })) {
                    self.active_modal = None;
                }
                Vec::new()
            }
            Message::ConfirmDecisionModal => {
                let Some(ActiveModal::Decision { kind, .. }) = self.active_modal.take() else {
                    return Vec::new();
                };
                match kind {
                    DecisionKind::CancelActiveWorkAndExit => self.begin_shutdown_drain(),
                    DecisionKind::DeleteReport { path } => vec![Effect::DeleteReport { path }],
                    DecisionKind::ApplyYamlDataUpdates { approved } => {
                        self.begin_yaml_data_apply(approved)
                    }
                    DecisionKind::RollbackYamlDataUpdate => self.begin_yaml_data_rollback(),
                    DecisionKind::OverwriteBackup { backup_type } => {
                        self.begin_backup_operation(backup_type, BackupOperationKind::Create)
                    }
                    DecisionKind::RestoreBackup { backup_type } => {
                        self.begin_backup_operation(backup_type, BackupOperationKind::Restore)
                    }
                    DecisionKind::RemoveBackup { backup_type } => {
                        self.begin_backup_operation(backup_type, BackupOperationKind::Remove)
                    }
                }
            }

            // ------------------------------------------------------------------
            // Results workspace
            // ------------------------------------------------------------------
            Message::ResultsSearchChanged(query) => {
                self.results.search_query = query;
                Vec::new()
            }
            Message::ResultsClearSearch => {
                self.results.search_query.clear();
                Vec::new()
            }
            Message::ResultsSelectReport(path) => {
                let (path, generation) = self.results.select_and_begin_load(path);
                self.shell.session_new_reports_count = self.results.unread_count();
                vec![Effect::LoadReport { path, generation }]
            }
            Message::ResultsRefresh => vec![self.discover_reports_effect()],
            Message::ResultsDirectoryChanged => {
                if self.results_watcher_paused() {
                    return Vec::new();
                }
                vec![self.discover_reports_effect()]
            }
            Message::ResultsDiscovered {
                generation,
                scanned_dirs,
                reports,
            } => {
                let is_results_active = self.shell.active_workspace == Workspace::Results;
                let load = self.results.apply_discovered_reports(
                    generation,
                    &scanned_dirs,
                    reports,
                    is_results_active,
                );
                self.shell.session_new_reports_count = self.results.unread_count();
                load.map(|(path, load_gen)| {
                    vec![Effect::LoadReport {
                        path,
                        generation: load_gen,
                    }]
                })
                .unwrap_or_default()
            }
            Message::ResultsReportLoaded {
                generation,
                path,
                result,
            } => self
                .results
                .apply_report_loaded(generation, path, result)
                .map(|chunk_gen| {
                    vec![Effect::ScheduleMarkdownChunkTick {
                        generation: chunk_gen,
                    }]
                })
                .unwrap_or_default(),
            Message::ResultsRenderChunkTick(generation) => self
                .results
                .advance_markdown_chunk(generation)
                .map(|chunk_gen| {
                    vec![Effect::ScheduleMarkdownChunkTick {
                        generation: chunk_gen,
                    }]
                })
                .unwrap_or_default(),
            Message::ResultsSplitResized(percent) => {
                self.results.set_list_width_percent(percent);
                Vec::new()
            }
            Message::ResultsZoomIn => {
                self.results.zoom_in();
                Vec::new()
            }
            Message::ResultsZoomOut => {
                self.results.zoom_out();
                Vec::new()
            }
            Message::ResultsZoomReset => {
                self.results.zoom_reset();
                Vec::new()
            }
            Message::ResultsOpenFolder => {
                if let Some(path) = self.results.selected_path.clone() {
                    vec![Effect::RevealPath(path)]
                } else {
                    vec![Effect::OpenPath(self.classic_root.join("Crash Logs"))]
                }
            }
            Message::ResultsCopyPath => {
                let Some(path) = self.results.selected_path.as_ref() else {
                    return Vec::new();
                };
                self.shell.clipboard_generation = self.shell.clipboard_generation.wrapping_add(1);
                vec![Effect::WriteClipboard {
                    label: "Path".to_string(),
                    text: path.display().to_string(),
                    generation: self.shell.clipboard_generation,
                }]
            }
            Message::ResultsCopyAll => {
                let Some(raw) = self.results.loaded_raw_markdown() else {
                    return Vec::new();
                };
                self.shell.clipboard_generation = self.shell.clipboard_generation.wrapping_add(1);
                vec![Effect::WriteClipboard {
                    label: "Report".to_string(),
                    text: raw.to_string(),
                    generation: self.shell.clipboard_generation,
                }]
            }
            Message::ResultsRequestDelete => {
                let Some(path) = self.results.selected_path.clone() else {
                    return Vec::new();
                };
                let filename = self
                    .results
                    .selected_report()
                    .map(|report| report.filename.clone())
                    .unwrap_or_else(|| {
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string())
                    });
                self.open_modal(ActiveModal::Decision {
                    kind: DecisionKind::DeleteReport { path },
                    title: "Delete Autoscan Report?".to_string(),
                    body: format!("Permanently delete \"{filename}\"? This cannot be undone."),
                    confirm_label: "Delete Permanently".to_string(),
                    cancel_label: "Cancel".to_string(),
                });
                Vec::new()
            }
            Message::ResultsReportDeleted { path, result } => match result {
                Ok(()) => {
                    let next_load = self.results.handle_report_deleted(&path);
                    self.shell.session_new_reports_count = self.results.unread_count();
                    let mut effects = Vec::new();
                    if let Some((next_path, generation)) = next_load {
                        effects.push(Effect::LoadReport {
                            path: next_path,
                            generation,
                        });
                    }
                    effects.push(self.discover_reports_effect());
                    effects
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to delete Autoscan Report");
                    let generation = self.results.set_notice(err, true);
                    vec![Effect::ScheduleResultsNoticeClear { generation }]
                }
            },
            Message::ResultsLinkClicked(uri) => {
                match results_workflow::classify_results_link(&uri) {
                    Ok(results_workflow::ResultsLinkTarget::Https(url)) => {
                        vec![Effect::OpenExternalUrl(url)]
                    }
                    Ok(results_workflow::ResultsLinkTarget::File(path)) => {
                        vec![Effect::OpenFileLink(path)]
                    }
                    Err(warning) => {
                        let generation = self.results.set_notice(warning, true);
                        vec![Effect::ScheduleResultsNoticeClear { generation }]
                    }
                }
            }
            Message::ResultsFileLinkOpened(result) => match result {
                Ok(results_workflow::FileOpenOutcome::OpenedTarget) => Vec::new(),
                Ok(results_workflow::FileOpenOutcome::OpenedParentFallback {
                    missing_target,
                    opened_parent,
                }) => {
                    let target_name = missing_target
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| missing_target.display().to_string());
                    let msg = format!(
                        "Target \"{target_name}\" not found — opened parent folder: {}",
                        opened_parent.display()
                    );
                    let generation = self.results.set_notice(msg, true);
                    vec![Effect::ScheduleResultsNoticeClear { generation }]
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to open file: link");
                    let generation = self.results.set_notice(err, true);
                    vec![Effect::ScheduleResultsNoticeClear { generation }]
                }
            },
            Message::ClearResultsNotice(generation) => {
                self.results.clear_notice_if_current(generation);
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Settings workspace (`General`, `Scanning`, `Paths`, `Updates`)
            // ------------------------------------------------------------------
            Message::SettingsSelectSection(section) => {
                self.settings_state.active_section = section;
                Vec::new()
            }
            Message::SettingsManagedGameChanged(game) => {
                if self.settings_state.draft.managed_game != game {
                    self.settings_state.draft.managed_game = game;
                    self.settings_state.draft.formid_databases = self
                        .settings
                        .crash_log_scan_settings()
                        .formid_databases_for_game(game)
                        .into_iter()
                        .map(str::to_string)
                        .collect();
                    self.settings_state.save_status_message = None;
                    self.sync_settings_dirty_flag();
                }
                Vec::new()
            }
            Message::SettingsGameVersionChanged(version) => {
                self.settings_state.draft.game_version_selection = version;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsUpdateCheckToggled(enabled) => {
                self.settings_state.draft.update_check = enabled;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsUpdateSourceChanged(source) => {
                self.settings_state.draft.update_source = source;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsFcxModeToggled(enabled) => {
                self.settings_state.draft.fcx_mode = enabled;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsSimplifyLogsToggled(enabled) => {
                self.settings_state.draft.simplify_logs = enabled;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsShowStatisticsToggled(enabled) => {
                self.settings_state.draft.show_statistics = enabled;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsFormIdLookupToggled(enabled) => {
                self.settings_state.draft.formid_value_lookup = enabled;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsMoveUnsolvedLogsToggled(enabled) => {
                self.settings_state.draft.move_unsolved_logs = enabled;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsUnsolvedLogsDestChanged(value) => {
                self.settings_state.draft.unsolved_logs_destination = value;
                self.settings_state
                    .validate_unsolved_logs_destination_inline();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsBrowseUnsolvedLogsDest => {
                let initial = non_empty_path(&self.settings_state.draft.unsolved_logs_destination);
                vec![Effect::PickFolder {
                    target: FolderPickerTarget::SettingsUnsolvedLogsDest,
                    window_id: self.shell.main_window_id,
                    title: "Select Unsolved Logs Destination".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::SettingsUnsolvedLogsDestPicked(Some(path)) => {
                self.settings_state.draft.unsolved_logs_destination = path.display().to_string();
                self.settings_state
                    .validate_unsolved_logs_destination_inline();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsUnsolvedLogsDestPicked(None) => Vec::new(),
            Message::SettingsClearUnsolvedLogsDest => {
                self.settings_state.draft.unsolved_logs_destination.clear();
                self.settings_state.unsolved_logs_destination_error = None;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsAutoSwitchAfterScanToggled(enabled) => {
                self.settings_state.draft.auto_switch_after_scan = enabled;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsMaxConcurrentScansChanged(value) => {
                self.settings_state.draft.max_concurrent_scans =
                    value.min(MAX_CONCURRENT_SCANS_LIMIT);
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsGameRootChanged(value) => {
                self.settings_state.draft.game_root = value;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsBrowseGameRoot => {
                let initial = non_empty_path(&self.settings_state.draft.game_root);
                vec![Effect::PickFolder {
                    target: FolderPickerTarget::SettingsGameRoot,
                    window_id: self.shell.main_window_id,
                    title: "Select Game Installation Folder".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::SettingsGameRootPicked(Some(path)) => {
                self.settings_state.draft.game_root = path.display().to_string();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsGameRootPicked(None) => Vec::new(),
            Message::SettingsClearGameRoot => {
                self.settings_state.draft.game_root.clear();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsGameExecutableChanged(value) => {
                self.settings_state.draft.game_executable = value;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsBrowseGameExecutable => {
                let initial = non_empty_path(&self.settings_state.draft.game_executable)
                    .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
                    .or_else(|| non_empty_path(&self.settings_state.draft.game_root));
                vec![Effect::PickSingleFile {
                    target: SingleFilePickerTarget::SettingsGameExecutable,
                    window_id: self.shell.main_window_id,
                    title: "Select Game Executable".to_string(),
                    initial_dir: initial,
                    filter_name: "Executables (*.exe)",
                    extensions: &["exe"],
                }]
            }
            Message::SettingsGameExecutablePicked(Some(path)) => {
                self.settings_state.draft.game_executable = path.display().to_string();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsGameExecutablePicked(None) => Vec::new(),
            Message::SettingsClearGameExecutable => {
                self.settings_state.draft.game_executable.clear();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsDocumentsRootChanged(value) => {
                self.settings_state.draft.documents_root = value;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsBrowseDocumentsRoot => {
                let initial = non_empty_path(&self.settings_state.draft.documents_root);
                vec![Effect::PickFolder {
                    target: FolderPickerTarget::SettingsDocumentsRoot,
                    window_id: self.shell.main_window_id,
                    title: "Select Documents / INI Folder".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::SettingsDocumentsRootPicked(Some(path)) => {
                self.settings_state.draft.documents_root = path.display().to_string();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsDocumentsRootPicked(None) => Vec::new(),
            Message::SettingsClearDocumentsRoot => {
                self.settings_state.draft.documents_root.clear();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsModsFolderChanged(value) => {
                self.settings_state.draft.mods_folder = value;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsBrowseModsFolder => {
                let initial = non_empty_path(&self.settings_state.draft.mods_folder);
                vec![Effect::PickFolder {
                    target: FolderPickerTarget::SettingsModsFolder,
                    window_id: self.shell.main_window_id,
                    title: "Select Staging Mods Folder".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::SettingsModsFolderPicked(Some(path)) => {
                self.settings_state.draft.mods_folder = path.display().to_string();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsModsFolderPicked(None) => Vec::new(),
            Message::SettingsClearModsFolder => {
                self.settings_state.draft.mods_folder.clear();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsCustomScanFolderChanged(value) => {
                self.settings_state.draft.custom_scan_folder = value;
                self.settings_state
                    .validate_custom_scan_inline(&self.classic_root);
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsBrowseCustomScanFolder => {
                let initial = non_empty_path(&self.settings_state.draft.custom_scan_folder);
                vec![Effect::PickFolder {
                    target: FolderPickerTarget::SettingsCustomScanFolder,
                    window_id: self.shell.main_window_id,
                    title: "Select Custom Scan Folder".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::SettingsCustomScanFolderPicked(Some(path)) => {
                self.settings_state.draft.custom_scan_folder = path.display().to_string();
                self.settings_state
                    .validate_custom_scan_inline(&self.classic_root);
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsCustomScanFolderPicked(None) => Vec::new(),
            Message::SettingsClearCustomScanFolder => {
                self.settings_state.draft.custom_scan_folder.clear();
                self.settings_state.custom_scan_error = None;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsPapyrusLogPathChanged(value) => {
                self.settings_state.draft.papyrus_log_path = value;
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsBrowsePapyrusLogPath => {
                let initial = non_empty_path(&self.settings_state.draft.papyrus_log_path)
                    .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
                    .or_else(|| non_empty_path(&self.settings_state.draft.documents_root));
                vec![Effect::PickSingleFile {
                    target: SingleFilePickerTarget::SettingsPapyrusLogPath,
                    window_id: self.shell.main_window_id,
                    title: "Select Papyrus Log File".to_string(),
                    initial_dir: initial,
                    filter_name: "Log Files (*.log)",
                    extensions: &["log"],
                }]
            }
            Message::SettingsPapyrusLogPathPicked(Some(path)) => {
                self.settings_state.draft.papyrus_log_path = path.display().to_string();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsPapyrusLogPathPicked(None) => Vec::new(),
            Message::SettingsClearPapyrusLogPath => {
                self.settings_state.draft.papyrus_log_path.clear();
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsAddFormIdDatabases => {
                let initial = Some(self.classic_root.join("CLASSIC Data").join("databases"));
                vec![Effect::PickFormIdDatabases {
                    window_id: self.shell.main_window_id,
                    title: "Select Additional FormID Databases".to_string(),
                    initial_dir: initial,
                }]
            }
            Message::SettingsFormIdDatabasesPicked(paths) => {
                if !paths.is_empty() {
                    self.settings_state.add_formid_databases(paths);
                    self.settings_state.save_status_message = None;
                    self.sync_settings_dirty_flag();
                }
                Vec::new()
            }
            Message::SettingsRemoveFormIdDatabase(index) => {
                self.settings_state.remove_formid_database(index);
                self.settings_state.save_status_message = None;
                self.sync_settings_dirty_flag();
                Vec::new()
            }
            Message::SettingsResetToDefaults => {
                if !self.settings_state.saving && !self.settings_state.reloading {
                    self.settings_state.reset_to_published_defaults();
                    self.sync_settings_dirty_flag();
                }
                Vec::new()
            }
            Message::SettingsDiscard => {
                if !self.settings_state.saving && !self.settings_state.reloading {
                    self.settings_state.discard_edits();
                    self.sync_settings_dirty_flag();
                }
                Vec::new()
            }
            Message::SettingsSave => self.begin_settings_save(),
            Message::SettingsSaved(outcome) => self.handle_settings_saved(outcome),
            Message::SettingsReloadLatest => {
                if self.settings_state.saving || self.settings_state.reloading {
                    return Vec::new();
                }
                self.settings_state.reloading = true;
                self.settings_state.save_error = None;
                self.settings_state.save_status_message = None;
                vec![Effect::ReloadSettings {
                    classic_root: self.classic_root.clone(),
                }]
            }
            Message::SettingsReloaded(result) => {
                self.settings_state.reloading = false;
                match result {
                    Ok(reopened) => {
                        let prev_game_root = self
                            .settings
                            .game_setup_settings()
                            .game_root()
                            .map(str::to_string);
                        let next_game_root = reopened
                            .game_setup_settings()
                            .game_root()
                            .map(str::to_string);
                        self.settings = reopened;
                        self.settings_state.sync_from_settings(&self.settings);
                        self.settings_state.commit_diagnostics.clear();
                        self.settings_state.save_status_message =
                            Some("Reloaded latest settings from disk.".to_string());
                        self.sync_settings_dirty_flag();
                        self.sync_scan_locations_from_settings();
                        self.papyrus.sync_from_settings(&self.settings);
                        if prev_game_root != next_game_root {
                            return self.refresh_backups_for_current_game_root();
                        }
                    }
                    Err(err) => {
                        self.settings_state.save_error = Some(err);
                    }
                }
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Dirty Settings Guard Decision modal
            // ------------------------------------------------------------------
            Message::DirtyGuardStay => {
                self.active_modal = None;
                self.settings_state.pending_leave = None;
                Vec::new()
            }
            Message::DirtyGuardDiscard => {
                let target = match self.active_modal.take() {
                    Some(ActiveModal::DirtySettingsGuard { target }) => Some(target),
                    other => {
                        self.active_modal = other;
                        None
                    }
                };
                self.settings_state.discard_edits();
                self.settings_state.pending_leave = None;
                self.sync_settings_dirty_flag();
                if let Some(target) = target {
                    self.complete_pending_settings_leave(target)
                } else {
                    Vec::new()
                }
            }
            Message::DirtyGuardSaveAndLeave => {
                let target = match self.active_modal.take() {
                    Some(ActiveModal::DirtySettingsGuard { target }) => Some(target),
                    other => {
                        self.active_modal = other;
                        None
                    }
                };
                self.settings_state.pending_leave = target;
                self.begin_settings_save()
            }

            // ------------------------------------------------------------------
            // App Update Notifications & YAML Data Update Channel
            // ------------------------------------------------------------------
            Message::CheckAppUpdatesManual => self.trigger_manual_app_update_check(),
            Message::AppUpdatesChecked {
                request_id,
                is_manual,
                display,
            } => {
                if !self.settings_state.app_updates.finish_check(
                    request_id,
                    is_manual,
                    display.clone(),
                ) {
                    return Vec::new();
                }
                if is_manual {
                    self.shell.bottom_status_text = display.headline.clone();
                    if display.classification.is_none() {
                        let headline = &display.headline;
                        tracing::warn!(
                            headline = %headline,
                            "Manual App Update Notification check failed"
                        );
                    }
                } else if display.classification.is_none() {
                    let headline = &display.headline;
                    tracing::warn!(
                        headline = %headline,
                        "Startup App Update Notification check failed"
                    );
                }
                Vec::new()
            }
            Message::DismissAppUpdateBanner => {
                self.settings_state.app_updates.dismiss_banner();
                Vec::new()
            }
            Message::YamlDataCheck => self.begin_yaml_data_check(),
            Message::YamlDataChecked(outcome) => {
                self.settings_state.yaml_updates.operation = YamlDataOperation::Idle;
                self.shell.yaml_update_in_flight = false;
                self.settings_state.yaml_updates.lock_notice = None;
                self.shell.bottom_status_text = outcome.display.headline.clone();
                self.settings_state.yaml_updates.check_display = Some(outcome.display);
                self.settings_state.yaml_updates.approved_update = outcome.approved;
                Vec::new()
            }
            Message::YamlDataRequestApply => self.request_yaml_data_apply_confirmation(),
            Message::YamlDataApplied(display) => {
                self.settings_state.yaml_updates.operation = YamlDataOperation::Idle;
                self.shell.yaml_update_in_flight = false;
                self.settings_state.yaml_updates.lock_notice = None;
                self.settings_state.yaml_updates.approved_update = None;
                self.shell.bottom_status_text = display.headline.clone();
                self.settings_state.yaml_updates.apply_display = Some(display);
                Vec::new()
            }
            Message::YamlDataRequestRollback => self.request_yaml_data_rollback_confirmation(),
            Message::YamlDataRolledBack(display) => {
                self.settings_state.yaml_updates.operation = YamlDataOperation::Idle;
                self.shell.yaml_update_in_flight = false;
                self.settings_state.yaml_updates.lock_notice = None;
                self.settings_state.yaml_updates.approved_update = None;
                self.shell.bottom_status_text = display.headline.clone();
                self.settings_state.yaml_updates.rollback_display = Some(display);
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Backups workspace
            // ------------------------------------------------------------------
            Message::BackupsOpenFolder => {
                let configured_game_root = self
                    .settings
                    .game_setup_settings()
                    .game_root()
                    .map(Path::new);
                if let Some(target) =
                    resolve_open_backups_dir(configured_game_root, Some(&self.classic_root))
                {
                    vec![Effect::OpenBackupsDir(target)]
                } else {
                    self.open_modal(ActiveModal::BackupsFolderUnavailable);
                    Vec::new()
                }
            }
            Message::BackupsRefreshed {
                generation,
                snapshots,
            } => {
                self.backups.apply_refresh(generation, snapshots);
                Vec::new()
            }
            Message::BackupsRequestCreate(backup_type) => self.request_backup_create(backup_type),
            Message::BackupsRequestRestore(backup_type) => self.request_backup_restore(backup_type),
            Message::BackupsRequestRemove(backup_type) => self.request_backup_remove(backup_type),
            Message::BackupsOperationFinished(outcome) => {
                self.handle_backup_operation_finished(outcome)
            }

            // ------------------------------------------------------------------
            // Detached Papyrus Monitor window
            // ------------------------------------------------------------------
            Message::PapyrusWindowOpened(id) => {
                if self.papyrus.active && !self.shell.shutting_down {
                    self.papyrus.on_window_opened(id);
                    Vec::new()
                } else {
                    self.papyrus.opening = false;
                    vec![Effect::CloseWindow(id)]
                }
            }
            Message::PapyrusPollEvent(event) => {
                self.papyrus.apply_poll_event(event);
                Vec::new()
            }
            Message::PapyrusStopMonitoring => self.request_stop_papyrus_monitor(),
            Message::PapyrusOpenSettingsPaths => {
                let mut effects = Vec::new();
                if self.shell.yaml_update_in_flight
                    && self.shell.active_workspace != Workspace::Settings
                {
                    self.record_yaml_lock_notice(
                        "Navigation is locked while a YAML Data update is in progress.",
                    );
                } else {
                    self.settings_state.active_section = SettingsSection::Paths;
                    effects.extend(self.attempt_navigate(Workspace::Settings));
                }
                if let Some(main_id) = self.shell.main_window_id {
                    effects.push(Effect::FocusMainWindow(main_id));
                }
                effects
            }
            Message::PapyrusCloseGeometryCollected {
                window_id,
                width,
                height,
            } => {
                self.papyrus.record_close_size(width, height);
                if self.papyrus.window_id == Some(window_id) {
                    self.papyrus.window_id = None;
                }
                let mut effects = vec![Effect::CloseWindow(window_id)];
                if let Some(size) = self.papyrus.changed_size_for_persist(&self.settings) {
                    effects.push(Effect::PersistPapyrusWindowSize {
                        classic_root: self.classic_root.clone(),
                        revision: self.settings.revision().clone(),
                        size,
                    });
                }
                effects
            }
            Message::PapyrusWindowSizePersisted { size, result } => {
                match result {
                    Ok(maybe_reopened) => {
                        self.papyrus.mark_persisted(size);
                        if let Some(reopened) = maybe_reopened {
                            self.settings = reopened;
                            if !self.settings_state.is_dirty() {
                                self.settings_state.sync_from_settings(&self.settings);
                                self.sync_settings_dirty_flag();
                            }
                        }
                    }
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            "Failed to persist UI.iced.papyrus_window on Papyrus window close"
                        );
                    }
                }
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Focus traversal & global keyboard shortcuts
            // ------------------------------------------------------------------
            Message::FocusNextWidget => vec![Effect::FocusNextWidget],
            Message::FocusPreviousWidget => vec![Effect::FocusPreviousWidget],
            Message::ShortcutOpenSettings => {
                // Global workspace shortcuts are suppressed whenever any blocking modal is open.
                if self.active_modal.is_some() {
                    return Vec::new();
                }
                if self.shell.yaml_update_in_flight {
                    if self.shell.active_workspace != Workspace::Settings {
                        self.record_yaml_lock_notice(
                            "Navigation is locked while a YAML Data update is in progress.",
                        );
                    }
                    return Vec::new();
                }
                self.scan.clear_hover();
                self.shell.active_workspace = Workspace::Settings;
                Vec::new()
            }
            Message::ShortcutResultsFocusSearch => {
                if !self.results_shortcuts_enabled() {
                    return Vec::new();
                }
                vec![Effect::FocusResultsSearch]
            }
            Message::ShortcutResultsRefresh => {
                if !self.results_shortcuts_enabled() {
                    return Vec::new();
                }
                vec![self.discover_reports_effect()]
            }
            Message::ShortcutResultsZoomIn => {
                if !self.results_shortcuts_enabled() {
                    return Vec::new();
                }
                self.results.zoom_in();
                Vec::new()
            }
            Message::ShortcutResultsZoomOut => {
                if !self.results_shortcuts_enabled() {
                    return Vec::new();
                }
                self.results.zoom_out();
                Vec::new()
            }
            Message::ShortcutResultsZoomReset => {
                if !self.results_shortcuts_enabled() {
                    return Vec::new();
                }
                self.results.zoom_reset();
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Desktop actions (URLs, paths, Explorer reveal, clipboard)
            // ------------------------------------------------------------------
            Message::OpenExternalUrl(url) => vec![Effect::OpenExternalUrl(url)],
            Message::OpenPath(path) => vec![Effect::OpenPath(path)],
            Message::RevealPath(path) => vec![Effect::RevealPath(path)],
            Message::CopyToClipboard { label, text } => {
                self.shell.clipboard_generation = self.shell.clipboard_generation.wrapping_add(1);
                vec![Effect::WriteClipboard {
                    label,
                    text,
                    generation: self.shell.clipboard_generation,
                }]
            }
            Message::ClipboardWritten {
                label,
                generation,
                result,
            } => {
                if generation != self.shell.clipboard_generation {
                    return Vec::new();
                }
                match result {
                    Ok(()) => {
                        self.shell.clipboard_feedback =
                            Some(crate::state::shell::ClipboardFeedback {
                                generation,
                                label: label.clone(),
                                is_error: false,
                                message: format!("{label} copied!"),
                            });
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "Clipboard write failed");
                        self.shell.clipboard_feedback =
                            Some(crate::state::shell::ClipboardFeedback {
                                generation,
                                label,
                                is_error: true,
                                message: err,
                            });
                    }
                }
                vec![Effect::ScheduleClipboardClear { generation }]
            }
            Message::ClearClipboardFeedback(generation) => {
                if self
                    .shell
                    .clipboard_feedback
                    .as_ref()
                    .is_some_and(|fb| fb.generation == generation)
                {
                    self.shell.clipboard_feedback = None;
                }
                Vec::new()
            }
            Message::DesktopActionFinished(result) => {
                if let Err(err) = result {
                    tracing::warn!(error = %err, "Desktop shell action failed");
                    self.shell.bottom_status_text = err;
                }
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Window lifecycle, drag-and-drop & single-instance focus signaling
            // ------------------------------------------------------------------
            Message::MainWindowOpened(id) => {
                self.shell.main_window_id = Some(id);
                Vec::new()
            }
            Message::WindowResized(id, size) => {
                if self.shell.main_window_id == Some(id) {
                    self.shell.record_resized(size.width, size.height);
                    return vec![Effect::QueryWindowMaximized(id)];
                }
                if self.papyrus.window_id == Some(id) {
                    self.papyrus.record_resized(size.width, size.height);
                }
                Vec::new()
            }
            Message::WindowMaximizedObserved(id, maximized) => {
                if self.shell.main_window_id == Some(id) {
                    self.shell.record_maximized(maximized);
                }
                Vec::new()
            }
            Message::WindowFileHovered(id) => {
                if self.shell.main_window_id == Some(id)
                    && self.shell.active_workspace == Workspace::Scan
                    && self.active_modal.is_none()
                    && !self.scan.active_scan.is_busy()
                {
                    self.scan.is_file_hovered = true;
                }
                Vec::new()
            }
            Message::WindowFilesHoveredLeft(_id) => {
                self.scan.clear_hover();
                Vec::new()
            }
            Message::WindowUnfocused(_id) => {
                self.scan.clear_hover();
                Vec::new()
            }
            Message::WindowMousePressed => {
                self.scan.clear_hover();
                Vec::new()
            }
            Message::WindowFileDropped(id, path) => {
                self.scan.clear_hover();
                if self.shell.main_window_id != Some(id) {
                    return Vec::new();
                }
                if self.active_modal.is_some() {
                    return Vec::new();
                }
                if self.shell.active_workspace != Workspace::Scan {
                    let generation = self
                        .shell
                        .set_shell_notice("Switch to Scan to add targeted inputs.");
                    return vec![Effect::ScheduleShellNoticeClear { generation }];
                }
                if self.scan.active_scan.is_busy() {
                    return Vec::new();
                }
                let generation = self.scan.record_dropped_path(path);
                vec![Effect::ScheduleDropCoalesceFlush { generation }]
            }
            Message::WindowCloseRequested(id) => {
                if self.papyrus.window_id == Some(id) {
                    return self.request_stop_papyrus_monitor();
                }
                if self.shell.main_window_id != Some(id) {
                    return Vec::new();
                }
                if self.shell.yaml_update_in_flight {
                    self.record_yaml_lock_notice(
                        "Cannot close while a YAML Data update is in progress.",
                    );
                    return Vec::new();
                }
                if self.shell.shutting_down {
                    return Vec::new();
                }
                if self.settings_state.is_dirty() {
                    self.open_modal(ActiveModal::DirtySettingsGuard {
                        target: PendingSettingsLeave::CloseWindow(id),
                    });
                    return Vec::new();
                }
                self.proceed_window_close(id)
            }
            Message::CloseGeometryCollected {
                maximized,
                width,
                height,
            } => self.collect_and_persist_close_state(maximized, width, height, None),
            Message::CloseAllGeometryCollected {
                maximized,
                width,
                height,
                papyrus_width,
                papyrus_height,
            } => self.collect_and_persist_close_state(
                maximized,
                width,
                height,
                Some((papyrus_width, papyrus_height)),
            ),
            Message::IcedStatePersisted(result) => {
                if let Err(err) = result {
                    tracing::warn!(error = %err, "Failed to persist UI.iced window geometry on close");
                }
                vec![Effect::Exit]
            }
            Message::FocusMainWindow => match self.shell.main_window_id {
                Some(id) => vec![Effect::FocusMainWindow(id)],
                None => Vec::new(),
            },
        }
    }

    /// Thin imperative shell converting pure [`Effect`] values into Iced [`Task`]s.
    pub fn execute(&mut self, effect: Effect) -> Task<Message> {
        match effect {
            Effect::FocusMainWindow(id) => {
                Task::batch([window::minimize(id, false), window::gain_focus(id)])
            }
            Effect::FocusPapyrusWindow(id) => {
                Task::batch([window::minimize(id, false), window::gain_focus(id)])
            }
            Effect::OpenPapyrusWindow { width, height } => {
                let (_id, open_task) =
                    window::open(Self::build_papyrus_window_settings(PapyrusWindowSize {
                        width,
                        height,
                    }));
                open_task.map(Message::PapyrusWindowOpened)
            }
            Effect::CloseWindow(id) => window::close(id),
            Effect::QueryWindowMaximized(id) => window::is_maximized(id)
                .map(move |maximized| Message::WindowMaximizedObserved(id, maximized)),
            Effect::CollectCloseGeometry(id) => window::is_maximized(id).then(move |maximized| {
                window::size(id).map(move |size| Message::CloseGeometryCollected {
                    maximized,
                    width: size.width.round().max(0.0) as u32,
                    height: size.height.round().max(0.0) as u32,
                })
            }),
            Effect::CollectAllCloseGeometry {
                main_id,
                papyrus_id,
            } => window::is_maximized(main_id).then(move |maximized| {
                window::size(main_id).then(move |main_size| {
                    window::size(papyrus_id).map(move |papyrus_size| {
                        Message::CloseAllGeometryCollected {
                            maximized,
                            width: main_size.width.round().max(0.0) as u32,
                            height: main_size.height.round().max(0.0) as u32,
                            papyrus_width: papyrus_size.width.round().max(0.0) as u32,
                            papyrus_height: papyrus_size.height.round().max(0.0) as u32,
                        }
                    })
                })
            }),
            Effect::CollectPapyrusCloseGeometry(id) => {
                window::size(id).map(move |size| Message::PapyrusCloseGeometryCollected {
                    window_id: id,
                    width: size.width.round().max(0.0) as u32,
                    height: size.height.round().max(0.0) as u32,
                })
            }
            Effect::PersistIcedState {
                classic_root,
                revision,
                main_window,
                papyrus_window,
                results_zoom_percent,
                results_list_width_percent,
            } => Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let mut update = UserSettingsUpdate::new();
                        if let Some(geom) = main_window {
                            update = update.with_iced_main_window(
                                geom.maximized,
                                geom.width,
                                geom.height,
                            );
                        }
                        if let Some(pw) = papyrus_window {
                            update = update.with_iced_papyrus_window(pw.width, pw.height);
                        }
                        if let Some(zoom) = results_zoom_percent {
                            update = update.with_iced_results_zoom_percent(zoom);
                        }
                        if let Some(list_width) = results_list_width_percent {
                            update = update.with_iced_results_list_width_percent(list_width);
                        }
                        match UserSettings::commit_iced_state_transition(
                            &classic_root,
                            &revision,
                            update,
                        ) {
                            Ok(UserSettingsFrontendTransitionOutcome::Committed { .. }) => Ok(()),
                            Ok(UserSettingsFrontendTransitionOutcome::Conflict { .. }) => Err(
                                "UI.iced persistence skipped due to concurrent settings edit"
                                    .to_string(),
                            ),
                            Ok(UserSettingsFrontendTransitionOutcome::Rejected { diagnostics }) => {
                                let detail = diagnostics
                                    .into_iter()
                                    .map(|d| format!("[{}] {}", d.code(), d.message()))
                                    .collect::<Vec<_>>()
                                    .join("; ");
                                Err(format!("UI.iced transition rejected: {detail}"))
                            }
                            Err(err) => Err(err.to_string()),
                        }
                    })
                    .await
                    .unwrap_or_else(|err| Err(format!("UI.iced persistence worker failed: {err}")))
                },
                Message::IcedStatePersisted,
            ),
            Effect::PersistPapyrusWindowSize {
                classic_root,
                revision,
                size,
            } => Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let update =
                            UserSettingsUpdate::new().with_iced_papyrus_window(size.width, size.height);
                        match UserSettings::commit_iced_state_transition(
                            &classic_root,
                            &revision,
                            update,
                        ) {
                            Ok(UserSettingsFrontendTransitionOutcome::Committed { .. }) => {
                                Ok(Some(UserSettings::open(&classic_root)))
                            }
                            Ok(UserSettingsFrontendTransitionOutcome::Conflict { .. }) => Err(
                                "Papyrus window geometry persistence skipped due to concurrent settings edit"
                                    .to_string(),
                            ),
                            Ok(UserSettingsFrontendTransitionOutcome::Rejected { diagnostics }) => {
                                let detail = diagnostics
                                    .into_iter()
                                    .map(|d| format!("[{}] {}", d.code(), d.message()))
                                    .collect::<Vec<_>>()
                                    .join("; ");
                                Err(format!("Papyrus window geometry transition rejected: {detail}"))
                            }
                            Err(err) => Err(err.to_string()),
                        }
                    })
                    .await
                    .unwrap_or_else(|err| {
                        Err(format!("Papyrus window persistence worker failed: {err}"))
                    })
                },
                move |result| Message::PapyrusWindowSizePersisted { size, result },
            ),
            Effect::RefreshBackupStatuses {
                game_root,
                generation,
            } => backups_workflow::refresh_backup_infos_task(
                game_root,
                generation,
                |generation, snapshots| Message::BackupsRefreshed {
                    generation,
                    snapshots,
                },
            ),
            Effect::RunBackupOperation {
                game_root,
                backup_type,
                kind,
            } => backups_workflow::run_backup_operation_task(
                game_root,
                backup_type,
                kind,
                Message::BackupsOperationFinished,
            ),
            Effect::OpenBackupsDir(target) => {
                backups_workflow::open_backups_dir_task(target, Message::DesktopActionFinished)
            }
            Effect::PersistScanLocation {
                field,
                classic_root,
                revision,
                value,
            } => {
                let update = match field {
                    ScanLocationField::StagingModsFolder => {
                        UserSettingsUpdate::new().with_mods_folder(value)
                    }
                    ScanLocationField::CustomScanFolder => {
                        UserSettingsUpdate::new().with_custom_scan_input(value)
                    }
                };
                game_files::commit_user_settings_update_task(
                    classic_root,
                    revision,
                    update,
                    move |result| Message::ScanLocationPersisted { field, result },
                )
            }
            Effect::SaveGameSetupIntakePaths {
                classic_root,
                revision,
                game_root,
                docs_root,
            } => {
                let update = UserSettingsUpdate::new()
                    .with_game_root(Some(game_root))
                    .with_documents_root(Some(docs_root));
                game_files::commit_user_settings_update_task(
                    classic_root,
                    revision,
                    update,
                    Message::IntakeSetupPathsSaved,
                )
            }
            Effect::RunCrashLogScan {
                classic_root,
                intent,
                overrides,
            } => {
                let cancellation = self.active_cancellation.clone().unwrap_or_default();
                scan_workflow::crash_log_scan_task(
                    classic_root,
                    intent,
                    overrides,
                    cancellation,
                    Message::CrashLogScanStream,
                )
            }
            Effect::SettleLocalIgnoreRecovery { decision } => {
                let Some(pending) = self.staged_recovery_settlement.take() else {
                    return Task::none();
                };
                scan_workflow::settle_pending_recovery_task(
                    pending,
                    decision,
                    Message::CrashLogScanStream,
                )
            }
            Effect::RunGameFilesScan { classic_root } => {
                let intake = game_files::build_game_setup_intake(&classic_root, &self.settings);
                game_files::game_files_scan_task(
                    classic_root,
                    intake,
                    Message::GameFilesScanFinished,
                )
            }
            Effect::PickFolder {
                target,
                window_id,
                title,
                initial_dir,
            } => {
                desktop::pick_folder_task(window_id, title, initial_dir, move |picked| match target
                {
                    FolderPickerTarget::StagingModsFolder => {
                        Message::StagingModsFolderPicked(picked)
                    }
                    FolderPickerTarget::CustomScanFolder => Message::CustomScanFolderPicked(picked),
                    FolderPickerTarget::IntakeGameRoot => Message::IntakeGameRootPicked(picked),
                    FolderPickerTarget::IntakeDocsRoot => Message::IntakeDocsRootPicked(picked),
                    FolderPickerTarget::SettingsUnsolvedLogsDest => {
                        Message::SettingsUnsolvedLogsDestPicked(picked)
                    }
                    FolderPickerTarget::SettingsGameRoot => Message::SettingsGameRootPicked(picked),
                    FolderPickerTarget::SettingsDocumentsRoot => {
                        Message::SettingsDocumentsRootPicked(picked)
                    }
                    FolderPickerTarget::SettingsModsFolder => {
                        Message::SettingsModsFolderPicked(picked)
                    }
                    FolderPickerTarget::SettingsCustomScanFolder => {
                        Message::SettingsCustomScanFolderPicked(picked)
                    }
                })
            }
            Effect::PickTargetedFiles {
                window_id,
                title,
                initial_dir,
            } => desktop::pick_targeted_files_task(
                window_id,
                title,
                initial_dir,
                Message::TargetedFilesPicked,
            ),
            Effect::PickSingleFile {
                target,
                window_id,
                title,
                initial_dir,
                filter_name,
                extensions,
            } => desktop::pick_single_file_task(
                window_id,
                title,
                initial_dir,
                filter_name,
                extensions,
                move |picked| match target {
                    SingleFilePickerTarget::SettingsGameExecutable => {
                        Message::SettingsGameExecutablePicked(picked)
                    }
                    SingleFilePickerTarget::SettingsPapyrusLogPath => {
                        Message::SettingsPapyrusLogPathPicked(picked)
                    }
                },
            ),
            Effect::PickFormIdDatabases {
                window_id,
                title,
                initial_dir,
            } => desktop::pick_formid_databases_task(
                window_id,
                title,
                initial_dir,
                Message::SettingsFormIdDatabasesPicked,
            ),
            Effect::CommitSettings {
                classic_root,
                base_settings,
                update,
            } => settings_workflow::commit_settings_task(
                classic_root,
                *base_settings,
                *update,
                Message::SettingsSaved,
            ),
            Effect::ReloadSettings { classic_root } => {
                settings_workflow::reload_settings_task(classic_root, Message::SettingsReloaded)
            }
            Effect::CheckAppUpdates {
                request_id,
                is_manual,
            } => updates_workflow::check_app_updates_task(
                request_id,
                is_manual,
                |request_id, is_manual, display| Message::AppUpdatesChecked {
                    request_id,
                    is_manual,
                    display,
                },
            ),
            Effect::CheckYamlDataUpdates {
                classic_root,
                enabled,
            } => updates_workflow::check_yaml_data_task(
                classic_root,
                enabled,
                Message::YamlDataChecked,
            ),
            Effect::ApplyYamlDataUpdates {
                classic_root,
                enabled,
                approved,
            } => updates_workflow::apply_yaml_data_task(
                classic_root,
                enabled,
                approved,
                Message::YamlDataApplied,
            ),
            Effect::RollbackYamlDataUpdate => {
                updates_workflow::rollback_yaml_data_task(Message::YamlDataRolledBack)
            }
            Effect::ScheduleDropCoalesceFlush { generation } => timers::delay_task(
                DROP_COALESCE_DELAY,
                Message::FlushDropAcknowledgement(generation),
            ),
            Effect::ScheduleQueueNoticeClear { generation } => timers::delay_task(
                NOTICE_AUTO_CLEAR_DELAY,
                Message::ClearQueueNotice(generation),
            ),
            Effect::ScheduleShellNoticeClear { generation } => timers::delay_task(
                NOTICE_AUTO_CLEAR_DELAY,
                Message::ClearShellNotice(generation),
            ),
            Effect::ScheduleResultsNoticeClear { generation } => timers::delay_task(
                NOTICE_AUTO_CLEAR_DELAY,
                Message::ClearResultsNotice(generation),
            ),
            Effect::DiscoverReports { generation, dirs } => {
                results_workflow::discover_reports_task(dirs, move |scanned_dirs, reports| {
                    Message::ResultsDiscovered {
                        generation,
                        scanned_dirs,
                        reports,
                    }
                })
            }
            Effect::LoadReport { path, generation } => {
                let path_clone = path.clone();
                results_workflow::load_report_task(path, move |result| {
                    Message::ResultsReportLoaded {
                        generation,
                        path: path_clone,
                        result,
                    }
                })
            }
            Effect::ScheduleMarkdownChunkTick { generation } => {
                results_workflow::schedule_markdown_chunk_tick(
                    generation,
                    Message::ResultsRenderChunkTick,
                )
            }
            Effect::DeleteReport { path } => {
                let path_clone = path.clone();
                results_workflow::delete_report_task(path, move |result| {
                    Message::ResultsReportDeleted {
                        path: path_clone,
                        result,
                    }
                })
            }
            Effect::OpenFileLink(path) => {
                results_workflow::open_file_link_task(path, Message::ResultsFileLinkOpened)
            }
            Effect::FocusResultsSearch => {
                operation::focus(Id::new(results_view::RESULTS_SEARCH_INPUT_ID))
            }
            Effect::LoadHelpText { bundled_dir } => Task::perform(
                async move {
                    classic_config_core::load_help_popup_main_with_bundled_dir(Some(&bundled_dir))
                        .await
                        .map_err(|err| err.to_string())
                },
                Message::HelpLoaded,
            ),
            Effect::OpenExternalUrl(url) => {
                desktop::open_https_url_task(url, Message::DesktopActionFinished)
            }
            Effect::OpenPath(path) => desktop::open_path_task(path, Message::DesktopActionFinished),
            Effect::RevealPath(path) => {
                desktop::reveal_path_task(path, Message::DesktopActionFinished)
            }
            Effect::WriteClipboard {
                label,
                text,
                generation,
            } => desktop::write_clipboard_task(text, move |result| Message::ClipboardWritten {
                label,
                generation,
                result,
            }),
            Effect::ScheduleClipboardClear { generation } => timers::delay_task(
                CLIPBOARD_FEEDBACK_CLEAR_DELAY,
                Message::ClearClipboardFeedback(generation),
            ),
            Effect::FocusNextWidget => operation::focus_next(),
            Effect::FocusPreviousWidget => operation::focus_previous(),
            Effect::Exit => iced::exit(),
        }
    }

    /// Iced MVU update hook: runs pure [`App::reduce`] and batches the resulting [`Effect`] tasks.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let effects = self.reduce(message);
        if effects.is_empty() {
            return Task::none();
        }
        Task::batch(effects.into_iter().map(|effect| self.execute(effect)))
    }

    /// Active runtime subscriptions (window events, drag-and-drop, keyboard shortcuts,
    /// Results filesystem watcher paused during active scans, detached Papyrus Monitor poller,
    /// and single-instance pipe).
    pub fn subscription(&self) -> Subscription<Message> {
        let watcher_paused = self.results_watcher_paused();
        let watched_dirs = self.results_watched_directories();

        Subscription::batch([
            window::resize_events().map(|(id, size)| Message::WindowResized(id, size)),
            window::close_requests().map(Message::WindowCloseRequested),
            event::listen_with(handle_window_and_input_event),
            results_workflow::results_watcher_subscription(watched_dirs, watcher_paused)
                .map(|()| Message::ResultsDirectoryChanged),
            papyrus_workflow::papyrus_monitor_subscription(self.papyrus.active_poll_path())
                .map(Message::PapyrusPollEvent),
            single_instance::focus_signal_subscription(self.focus_pipe_name.clone())
                .map(|()| Message::FocusMainWindow),
        ])
    }

    /// Renders the view for `window_id`.
    pub fn view(&self, window_id: window::Id) -> Element<'_, Message> {
        if self.papyrus.window_id == Some(window_id) {
            return papyrus_window::view_papyrus_window(&self.papyrus);
        }

        let base = shell::view_shell(
            &self.shell,
            &self.scan,
            &self.results,
            &self.backups,
            &self.settings_state,
            &self.settings,
            self.is_scan_or_recovery_active(),
            self.is_game_files_scan_active(),
            self.logo_handle.as_ref(),
        );

        if let Some(modal) = &self.active_modal {
            let card = modals::view_modal(
                modal,
                &self.settings,
                &self.settings_state.app_updates,
                self.logo_handle.as_ref(),
            );
            return modal_overlay(base, card, modal.tier(), Message::ModalBackdropClicked);
        }

        base
    }

    // -------------------------------------------------------------------------
    // Internal pure reducer helpers
    // -------------------------------------------------------------------------

    fn open_modal(&mut self, modal: ActiveModal) {
        self.scan.clear_hover();
        self.active_modal = Some(modal);
    }

    fn sync_settings_dirty_flag(&mut self) {
        self.shell.settings_dirty = self.settings_state.is_dirty();
    }

    fn sync_scan_locations_from_settings(&mut self) {
        self.scan.staging_mods_folder = self
            .settings
            .game_setup_settings()
            .mods_root()
            .unwrap_or_default()
            .to_string();
        self.scan.staging_mods_session_only = false;
        self.scan.staging_mods_error = None;
        self.scan.custom_scan_folder = self
            .settings
            .crash_log_scan_settings()
            .custom_scan_input()
            .unwrap_or_default()
            .to_string();
        self.scan.custom_scan_session_only = false;
        self.scan.custom_scan_error = None;
    }

    fn record_yaml_lock_notice(&mut self, message: impl Into<String>) {
        let msg = message.into();
        self.shell.bottom_status_text = msg.clone();
        self.settings_state.yaml_updates.lock_notice = Some(msg);
    }

    fn attempt_navigate(&mut self, workspace: Workspace) -> Vec<Effect> {
        if self.shell.yaml_update_in_flight && workspace != self.shell.active_workspace {
            self.record_yaml_lock_notice(
                "Navigation is locked while a YAML Data update is in progress.",
            );
            return Vec::new();
        }
        if self.shell.active_workspace == Workspace::Settings
            && workspace != Workspace::Settings
            && self.settings_state.is_dirty()
        {
            self.open_modal(ActiveModal::DirtySettingsGuard {
                target: PendingSettingsLeave::Navigate(workspace),
            });
            return Vec::new();
        }
        self.complete_navigate(workspace)
    }

    fn complete_navigate(&mut self, workspace: Workspace) -> Vec<Effect> {
        if workspace != self.shell.active_workspace {
            self.scan.clear_hover();
        }
        self.shell.active_workspace = workspace;
        if workspace == Workspace::Results {
            if self.results.selected_path.is_none()
                && let Some((path, generation)) = self.results.select_newest_session_report(true)
            {
                self.shell.session_new_reports_count = self.results.unread_count();
                return vec![Effect::LoadReport { path, generation }];
            }
            if self.results.mark_selected_read() {
                self.shell.session_new_reports_count = self.results.unread_count();
            }
        }
        if workspace == Workspace::Backups {
            return self.refresh_backups_for_current_game_root();
        }
        Vec::new()
    }

    fn proceed_window_close(&mut self, id: window::Id) -> Vec<Effect> {
        if self.is_scan_or_recovery_active() {
            if let Some(ActiveModal::LocalIgnoreRecovery(data)) = self.active_modal.take() {
                self.saved_recovery_modal = Some(data);
            }
            let body = match self.scan.active_scan {
                ActiveScanKind::GameFilesRunning => {
                    "A Game Files scan is currently running. Confirming will wait for the report write to finish cleanly before exiting."
                }
                ActiveScanKind::CrashLogRecoveryPending => {
                    "A Crash Log Scan Run is paused awaiting a Local Ignore recovery decision. Confirming will cancel the scan without modifying Local Ignore and exit."
                }
                _ => {
                    "A scan is currently running. Confirming will cancel it cleanly before exiting."
                }
            };
            self.open_modal(ActiveModal::Decision {
                kind: DecisionKind::CancelActiveWorkAndExit,
                title: "Cancel active scan and exit?".to_string(),
                body: body.to_string(),
                confirm_label: "Cancel Scan & Exit".to_string(),
                cancel_label: "Keep Running".to_string(),
            });
            return Vec::new();
        }
        self.shell.shutting_down = true;
        self.papyrus.stop_monitoring();
        self.shell.papyrus_active = false;
        self.collect_shutdown_geometry_effects(id)
    }

    fn complete_pending_settings_leave(&mut self, target: PendingSettingsLeave) -> Vec<Effect> {
        match target {
            PendingSettingsLeave::Navigate(workspace) => self.complete_navigate(workspace),
            PendingSettingsLeave::CloseWindow(id) => self.proceed_window_close(id),
        }
    }

    fn begin_settings_save(&mut self) -> Vec<Effect> {
        if self.settings_state.saving || self.settings_state.reloading {
            return Vec::new();
        }
        if self.settings.commit_eligibility() == CommitEligibility::BlockedUntrusted {
            self.settings_state.pending_leave = None;
            self.settings_state.save_error = Some(
                "User Settings are in degraded read-only mode. Repair CLASSIC Settings.yaml and reload before saving."
                    .to_string(),
            );
            return Vec::new();
        }

        let is_missing_fallback = is_missing_settings_fallback(&self.settings);
        if !self.settings_state.is_dirty() && !is_missing_fallback {
            if let Some(target) = self.settings_state.pending_leave.take() {
                return self.complete_pending_settings_leave(target);
            }
            return Vec::new();
        }

        if !self.settings_state.validate_before_save(&self.classic_root) {
            self.settings_state.pending_leave = None;
            return Vec::new();
        }

        self.settings_state.saving = true;
        self.settings_state.conflict = None;
        self.settings_state.rejection_diagnostics.clear();
        self.settings_state.save_error = None;
        self.settings_state.save_status_message = None;

        let update = self.settings_state.draft.to_user_settings_update();
        vec![Effect::CommitSettings {
            classic_root: self.classic_root.clone(),
            base_settings: Box::new(self.settings.clone()),
            update: Box::new(update),
        }]
    }

    fn handle_settings_saved(
        &mut self,
        outcome: settings_workflow::SettingsCommitOutcome,
    ) -> Vec<Effect> {
        self.settings_state.saving = false;
        match outcome {
            settings_workflow::SettingsCommitOutcome::Committed {
                reopened,
                revision: _,
                diagnostics,
            } => {
                let previous_custom_scan = self
                    .settings
                    .crash_log_scan_settings()
                    .custom_scan_input()
                    .map(str::to_string);
                let next_custom_scan = reopened
                    .crash_log_scan_settings()
                    .custom_scan_input()
                    .map(str::to_string);
                let previous_game_root = self
                    .settings
                    .game_setup_settings()
                    .game_root()
                    .map(str::to_string);
                let next_game_root = reopened
                    .game_setup_settings()
                    .game_root()
                    .map(str::to_string);

                self.settings = *reopened;
                self.settings_state.sync_from_settings(&self.settings);
                self.sync_settings_dirty_flag();
                self.sync_scan_locations_from_settings();
                self.papyrus.sync_from_settings(&self.settings);

                self.settings_state.commit_diagnostics = diagnostics
                    .into_iter()
                    .map(|diag| format!("[{}] {}", diag.code(), diag.message()))
                    .collect();
                self.settings_state.save_status_message = Some("Settings saved.".to_string());

                let mut effects = Vec::new();
                if previous_custom_scan != next_custom_scan {
                    effects.push(self.discover_reports_effect());
                }
                let pending_leave = self.settings_state.pending_leave.take();
                let leaving_to_close =
                    matches!(pending_leave, Some(PendingSettingsLeave::CloseWindow(_)));
                let leaving_to_backups = matches!(
                    pending_leave,
                    Some(PendingSettingsLeave::Navigate(Workspace::Backups))
                );
                if previous_game_root != next_game_root && !leaving_to_close && !leaving_to_backups
                {
                    effects.extend(self.refresh_backups_for_current_game_root());
                }
                if let Some(target) = pending_leave {
                    effects.extend(self.complete_pending_settings_leave(target));
                }
                effects
            }
            settings_workflow::SettingsCommitOutcome::Conflict {
                expected_revision,
                actual_revision,
            } => {
                self.settings_state.pending_leave = None;
                self.settings_state.commit_diagnostics.clear();
                self.settings_state.save_status_message = None;
                self.settings_state.conflict = Some(SettingsConflict {
                    expected_revision,
                    actual_revision,
                });
                Vec::new()
            }
            settings_workflow::SettingsCommitOutcome::Rejected { diagnostics } => {
                self.settings_state.pending_leave = None;
                self.settings_state.rejection_diagnostics = diagnostics
                    .into_iter()
                    .map(|diag| format!("[{}] {}", diag.code(), diag.message()))
                    .collect();
                Vec::new()
            }
            settings_workflow::SettingsCommitOutcome::Failed(err) => {
                self.settings_state.pending_leave = None;
                self.settings_state.save_error = Some(err);
                Vec::new()
            }
        }
    }

    fn trigger_manual_app_update_check(&mut self) -> Vec<Effect> {
        if self.settings_state.app_updates.checking {
            return Vec::new();
        }
        let request_id = self.settings_state.app_updates.begin_check(true);
        self.shell.bottom_status_text = "Checking for CLASSIC updates…".to_string();
        vec![Effect::CheckAppUpdates {
            request_id,
            is_manual: true,
        }]
    }

    fn begin_yaml_data_check(&mut self) -> Vec<Effect> {
        if !self.settings_state.yaml_updates.can_check() {
            return Vec::new();
        }
        self.settings_state.yaml_updates.approved_update = None;
        self.settings_state.yaml_updates.apply_display = None;
        self.settings_state.yaml_updates.rollback_display = None;
        self.settings_state.yaml_updates.lock_notice = None;
        self.settings_state.yaml_updates.operation = YamlDataOperation::Checking;
        self.shell.yaml_update_in_flight = true;
        self.shell.bottom_status_text = "Checking YAML Data Update Channel…".to_string();

        vec![Effect::CheckYamlDataUpdates {
            classic_root: self.classic_root.clone(),
            enabled: self.settings.update_preferences().update_check(),
        }]
    }

    fn request_yaml_data_apply_confirmation(&mut self) -> Vec<Effect> {
        if self.is_scan_or_recovery_active() {
            self.record_yaml_lock_notice(
                "Cannot apply YAML Data updates while a scan or recovery prompt is active.",
            );
            return Vec::new();
        }
        if !self.settings_state.yaml_updates.can_apply(false) {
            return Vec::new();
        }
        let Some(approved) = self.settings_state.yaml_updates.approved_update.clone() else {
            return Vec::new();
        };

        let confirm = describe_yaml_apply_confirmation(&approved);
        let mut body_parts = vec![confirm.summary];
        for line in confirm.detail_lines {
            body_parts.push(line);
        }

        self.open_modal(ActiveModal::Decision {
            kind: DecisionKind::ApplyYamlDataUpdates { approved },
            title: confirm.title.to_string(),
            body: body_parts.join("\n\n"),
            confirm_label: "Apply Data Updates".to_string(),
            cancel_label: "Cancel".to_string(),
        });
        Vec::new()
    }

    fn begin_yaml_data_apply(&mut self, approved: ApprovedUpdate) -> Vec<Effect> {
        if self.is_scan_or_recovery_active() {
            self.record_yaml_lock_notice(
                "Cannot apply YAML Data updates while a scan or recovery prompt is active.",
            );
            return Vec::new();
        }
        if self.shell.yaml_update_in_flight {
            return Vec::new();
        }
        self.settings_state.yaml_updates.lock_notice = None;
        self.settings_state.yaml_updates.rollback_display = None;
        self.settings_state.yaml_updates.operation = YamlDataOperation::Applying;
        self.shell.yaml_update_in_flight = true;
        self.shell.bottom_status_text =
            format!("Applying YAML Data updates ({})…", approved.release_tag);

        vec![Effect::ApplyYamlDataUpdates {
            classic_root: self.classic_root.clone(),
            enabled: self.settings.update_preferences().update_check(),
            approved,
        }]
    }

    fn request_yaml_data_rollback_confirmation(&mut self) -> Vec<Effect> {
        if self.is_scan_or_recovery_active() {
            self.record_yaml_lock_notice(
                "Cannot roll back YAML Data updates while a scan or recovery prompt is active.",
            );
            return Vec::new();
        }
        if !self.settings_state.yaml_updates.can_rollback(false) {
            return Vec::new();
        }

        let confirm = describe_yaml_rollback_confirmation();
        let mut body_parts = vec![confirm.summary];
        for line in confirm.detail_lines {
            body_parts.push(line);
        }

        self.open_modal(ActiveModal::Decision {
            kind: DecisionKind::RollbackYamlDataUpdate,
            title: confirm.title.to_string(),
            body: body_parts.join("\n\n"),
            confirm_label: "Rollback Data Update".to_string(),
            cancel_label: "Cancel".to_string(),
        });
        Vec::new()
    }

    fn begin_yaml_data_rollback(&mut self) -> Vec<Effect> {
        if self.is_scan_or_recovery_active() {
            self.record_yaml_lock_notice(
                "Cannot roll back YAML Data updates while a scan or recovery prompt is active.",
            );
            return Vec::new();
        }
        if self.shell.yaml_update_in_flight {
            return Vec::new();
        }
        self.settings_state.yaml_updates.lock_notice = None;
        self.settings_state.yaml_updates.apply_display = None;
        self.settings_state.yaml_updates.operation = YamlDataOperation::RollingBack;
        self.shell.yaml_update_in_flight = true;
        self.shell.bottom_status_text = "Rolling back YAML Data update…".to_string();

        vec![Effect::RollbackYamlDataUpdate]
    }

    fn results_shortcuts_enabled(&self) -> bool {
        self.active_modal.is_none() && self.shell.active_workspace == Workspace::Results
    }

    fn discover_reports_effect(&mut self) -> Effect {
        let generation = self.results.next_discovery_generation();
        let dirs = self.results_discovery_directories();
        Effect::DiscoverReports { generation, dirs }
    }

    fn collect_shutdown_geometry_effects(&self, main_id: window::Id) -> Vec<Effect> {
        if let Some(papyrus_id) = self.papyrus.window_id {
            vec![Effect::CollectAllCloseGeometry {
                main_id,
                papyrus_id,
            }]
        } else {
            vec![Effect::CollectCloseGeometry(main_id)]
        }
    }

    fn collect_and_persist_close_state(
        &mut self,
        maximized: bool,
        width: u32,
        height: u32,
        papyrus_size: Option<(u32, u32)>,
    ) -> Vec<Effect> {
        if let Some((pw, ph)) = papyrus_size {
            self.papyrus.record_close_size(pw, ph);
        }
        let final_geom = self.shell.resolve_close_geometry(maximized, width, height);
        let main_window = self
            .shell
            .should_persist_main_window(&self.settings, final_geom)
            .then_some(final_geom);
        let papyrus_window = self.papyrus.changed_size_for_persist(&self.settings);
        let results_zoom_percent = self.results.changed_zoom_for_persist(&self.settings);
        let results_list_width_percent =
            self.results.changed_list_width_for_persist(&self.settings);

        if main_window.is_some()
            || papyrus_window.is_some()
            || results_zoom_percent.is_some()
            || results_list_width_percent.is_some()
        {
            vec![Effect::PersistIcedState {
                classic_root: self.classic_root.clone(),
                revision: self.settings.revision().clone(),
                main_window,
                papyrus_window,
                results_zoom_percent,
                results_list_width_percent,
            }]
        } else {
            vec![Effect::Exit]
        }
    }

    fn request_stop_papyrus_monitor(&mut self) -> Vec<Effect> {
        self.papyrus.stop_monitoring();
        self.shell.papyrus_active = false;
        if let Some(papyrus_id) = self.papyrus.window_id {
            vec![Effect::CollectPapyrusCloseGeometry(papyrus_id)]
        } else {
            Vec::new()
        }
    }

    fn refresh_backups_for_current_game_root(&mut self) -> Vec<Effect> {
        if let Some(game_root) = valid_game_root(&self.settings) {
            let generation = self.backups.begin_refresh();
            vec![Effect::RefreshBackupStatuses {
                game_root,
                generation,
            }]
        } else {
            self.backups.clear_snapshots();
            Vec::new()
        }
    }

    fn can_run_backup_mutation(&self) -> bool {
        !self.backups.is_busy()
            && !self.is_game_files_scan_active()
            && !self.shell.shutting_down
            && valid_game_root(&self.settings).is_some()
    }

    fn request_backup_create(&mut self, backup_type: BackupType) -> Vec<Effect> {
        if !self.can_run_backup_mutation() {
            return Vec::new();
        }
        if self.backups.exists(backup_type) {
            let title = backup_target_title(backup_type);
            self.open_modal(ActiveModal::Decision {
                kind: DecisionKind::OverwriteBackup { backup_type },
                title: format!("Overwrite {title} Backup?"),
                body: format!(
                    "A {title} backup snapshot already exists. Creating a new backup will replace the existing snapshot."
                ),
                confirm_label: "Overwrite Backup".to_string(),
                cancel_label: "Cancel".to_string(),
            });
            return Vec::new();
        }
        self.begin_backup_operation(backup_type, BackupOperationKind::Create)
    }

    fn request_backup_restore(&mut self, backup_type: BackupType) -> Vec<Effect> {
        if !self.can_run_backup_mutation() || !self.backups.exists(backup_type) {
            return Vec::new();
        }
        let title = backup_target_title(backup_type);
        self.open_modal(ActiveModal::Decision {
            kind: DecisionKind::RestoreBackup { backup_type },
            title: format!("Restore {title} Backup?"),
            body: format!(
                "Restoring {title} will overwrite matching files in your game installation folder with the saved backup snapshot."
            ),
            confirm_label: "Restore Files".to_string(),
            cancel_label: "Cancel".to_string(),
        });
        Vec::new()
    }

    fn request_backup_remove(&mut self, backup_type: BackupType) -> Vec<Effect> {
        if !self.can_run_backup_mutation() || !self.backups.exists(backup_type) {
            return Vec::new();
        }
        let title = backup_target_title(backup_type);
        self.open_modal(ActiveModal::Decision {
            kind: DecisionKind::RemoveBackup { backup_type },
            title: format!("Remove {title} Backup?"),
            body: format!(
                "Permanently delete the saved {title} backup snapshot? This cannot be undone."
            ),
            confirm_label: "Remove Permanently".to_string(),
            cancel_label: "Cancel".to_string(),
        });
        Vec::new()
    }

    fn begin_backup_operation(
        &mut self,
        backup_type: BackupType,
        kind: BackupOperationKind,
    ) -> Vec<Effect> {
        if !self.can_run_backup_mutation() {
            return Vec::new();
        }
        let Some(game_root) = valid_game_root(&self.settings) else {
            return Vec::new();
        };
        let title = backup_target_title(backup_type);
        self.backups.active_operation = Some(ActiveBackupOperation { backup_type, kind });
        self.backups.notice = None;
        self.shell.bottom_status_text = format!("{} {title} backup…", kind.in_progress_verb());
        vec![Effect::RunBackupOperation {
            game_root,
            backup_type,
            kind,
        }]
    }

    fn handle_backup_operation_finished(
        &mut self,
        outcome: backups_workflow::BackupOperationOutcome,
    ) -> Vec<Effect> {
        self.backups.active_operation = None;
        self.backups.refreshing = false;
        self.backups.refresh_generation = self.backups.refresh_generation.wrapping_add(1);
        self.backups.targets = outcome.refreshed_snapshots;
        match outcome.result {
            Ok(msg) => {
                self.backups.set_notice(msg.clone(), false);
                self.shell.bottom_status_text = msg;
            }
            Err(err) => {
                tracing::warn!(
                    backup_type = ?outcome.backup_type,
                    kind = ?outcome.kind,
                    error = %err,
                    "BackupManager operation failed"
                );
                self.backups.set_notice(err.clone(), true);
                self.shell.bottom_status_text = err;
            }
        }
        Vec::new()
    }

    fn finish_shutdown_now(&mut self) -> Vec<Effect> {
        self.papyrus.stop_monitoring();
        self.shell.papyrus_active = false;
        match self.shell.main_window_id {
            Some(id) => self.collect_shutdown_geometry_effects(id),
            None => vec![Effect::Exit],
        }
    }

    fn begin_shutdown_drain(&mut self) -> Vec<Effect> {
        self.shell.shutting_down = true;
        self.saved_recovery_modal = None;

        match self.scan.active_scan {
            ActiveScanKind::CrashLogRunning { .. } => {
                if let Some(cancel) = &self.active_cancellation {
                    cancel.cancel();
                }
                self.scan.active_scan = ActiveScanKind::CrashLogRunning { cancelling: true };
                self.shell.bottom_status_text = "Cancelling scan before exiting…".to_string();
                Vec::new()
            }
            ActiveScanKind::CrashLogSettling { .. } => {
                if let Some(cancel) = &self.active_cancellation {
                    cancel.cancel();
                }
                self.scan.active_scan = ActiveScanKind::CrashLogSettling { cancelling: true };
                self.shell.bottom_status_text = "Cancelling scan before exiting…".to_string();
                Vec::new()
            }
            ActiveScanKind::CrashLogRecoveryPending => {
                if let Some(pending) = self.pending_recovery.take() {
                    self.active_cancellation = Some(pending.recovery().cancellation().clone());
                    self.staged_recovery_settlement = Some(pending);
                    self.scan.active_scan = ActiveScanKind::CrashLogSettling { cancelling: true };
                    self.shell.bottom_status_text =
                        "Cancelling paused scan before exiting…".to_string();
                    vec![Effect::SettleLocalIgnoreRecovery { decision: None }]
                } else {
                    self.scan.active_scan = ActiveScanKind::Idle;
                    self.shell.is_scanning = false;
                    self.finish_shutdown_now()
                }
            }
            ActiveScanKind::GameFilesRunning => {
                // Never abort synchronous Game Files spawn_blocking mid-write; wait for clean completion.
                self.shell.bottom_status_text =
                    "Waiting for Game Files report to finish before exiting…".to_string();
                Vec::new()
            }
            ActiveScanKind::Idle => {
                self.shell.is_scanning = false;
                self.finish_shutdown_now()
            }
        }
    }

    fn apply_staging_mods_folder_edit(&mut self) -> Vec<Effect> {
        let value = trimmed_non_empty(&self.scan.staging_mods_folder);
        if self.settings.commit_eligibility() == CommitEligibility::Eligible {
            self.scan.staging_mods_session_only = false;
            if value.as_deref() != self.settings.game_setup_settings().mods_root() {
                return vec![Effect::PersistScanLocation {
                    field: ScanLocationField::StagingModsFolder,
                    classic_root: self.classic_root.clone(),
                    revision: self.settings.revision().clone(),
                    value,
                }];
            }
        } else {
            self.scan.staging_mods_session_only = true;
        }
        Vec::new()
    }

    fn validate_and_apply_custom_scan_folder(&mut self) -> Vec<Effect> {
        let valid_opt = match self.scan.validate_custom_scan(&self.classic_root) {
            Ok(opt) => opt,
            Err(_) => return Vec::new(),
        };
        let value = valid_opt.map(|p| p.display().to_string());
        if self.settings.commit_eligibility() == CommitEligibility::Eligible {
            self.scan.custom_scan_session_only = false;
            if value.as_deref() != self.settings.crash_log_scan_settings().custom_scan_input() {
                return vec![Effect::PersistScanLocation {
                    field: ScanLocationField::CustomScanFolder,
                    classic_root: self.classic_root.clone(),
                    revision: self.settings.revision().clone(),
                    value,
                }];
            }
        } else {
            self.scan.custom_scan_session_only = true;
        }
        Vec::new()
    }

    fn start_crash_log_scan(&mut self) -> Vec<Effect> {
        if self.shell.yaml_update_in_flight {
            self.record_yaml_lock_notice(
                "Cannot start a scan while a YAML Data update is in progress.",
            );
            return Vec::new();
        }
        if self.scan.active_scan.is_busy() || self.shell.shutting_down {
            return Vec::new();
        }

        let mut effects = Vec::new();
        let (intent, overrides) = if self.scan.is_targeted_mode() {
            // Targeted scans ignore Custom Scan Folder even if its input is currently invalid.
            (
                CrashLogScanIntent::Targeted(self.scan.targeted_queue.clone()),
                CrashLogScanLaunchOverrides::new(),
            )
        } else {
            let valid_opt = match self.scan.validate_custom_scan(&self.classic_root) {
                Ok(opt) => opt,
                Err(_) => return Vec::new(),
            };

            let mut overrides = CrashLogScanLaunchOverrides::new();
            let valid_str = valid_opt.as_ref().map(|p| p.display().to_string());
            let saved_custom = self.settings.crash_log_scan_settings().custom_scan_input();

            if let Some(path) = valid_opt {
                overrides = overrides.with_scan_path(path);
            } else if saved_custom.is_some() {
                overrides = overrides.with_no_scan_path();
            }

            if valid_str.as_deref() != saved_custom {
                if self.settings.commit_eligibility() == CommitEligibility::Eligible {
                    self.scan.custom_scan_session_only = false;
                    effects.push(Effect::PersistScanLocation {
                        field: ScanLocationField::CustomScanFolder,
                        classic_root: self.classic_root.clone(),
                        revision: self.settings.revision().clone(),
                        value: valid_str,
                    });
                } else {
                    self.scan.custom_scan_session_only = true;
                }
            }

            (CrashLogScanIntent::Standard, overrides)
        };

        // Also persist an edited Staging Mods Folder if Eligible and modified without pressing Enter.
        let staging_val = trimmed_non_empty(&self.scan.staging_mods_folder);
        if staging_val.as_deref() != self.settings.game_setup_settings().mods_root() {
            if self.settings.commit_eligibility() == CommitEligibility::Eligible {
                self.scan.staging_mods_session_only = false;
                if effects.is_empty() {
                    effects.push(Effect::PersistScanLocation {
                        field: ScanLocationField::StagingModsFolder,
                        classic_root: self.classic_root.clone(),
                        revision: self.settings.revision().clone(),
                        value: staging_val,
                    });
                }
            } else {
                self.scan.staging_mods_session_only = true;
            }
        }

        self.scan.clear_hover();
        self.scan.queue_notice = None;
        self.scan.progress_tracker = ScanProgressTracker::new();
        self.scan.progress_percent = None;
        self.launch_diagnostics_buffer.clear();
        self.active_cancellation = Some(Cancellation::new());
        self.scan.active_scan = ActiveScanKind::CrashLogRunning { cancelling: false };
        self.shell.is_scanning = true;
        self.shell.bottom_status_text = "Starting Crash Log Scan Run…".to_string();

        effects.push(Effect::RunCrashLogScan {
            classic_root: self.classic_root.clone(),
            intent,
            overrides,
        });
        effects
    }

    fn start_game_files_scan(&mut self) -> Vec<Effect> {
        if self.shell.yaml_update_in_flight {
            self.record_yaml_lock_notice(
                "Cannot start a scan while a YAML Data update is in progress.",
            );
            return Vec::new();
        }
        if self.backups.is_busy() {
            self.shell.bottom_status_text =
                "Cannot start a Game Files scan while a backup operation is in progress."
                    .to_string();
            return Vec::new();
        }
        if self.scan.active_scan.is_busy() || self.shell.shutting_down {
            return Vec::new();
        }

        self.scan.clear_hover();
        self.scan.progress_percent = None;
        self.scan.active_scan = ActiveScanKind::GameFilesRunning;
        self.shell.is_scanning = true;
        self.shell.bottom_status_text = "Running Game Files scan…".to_string();

        vec![Effect::RunGameFilesScan {
            classic_root: self.classic_root.clone(),
        }]
    }

    fn cancel_active_scan(&mut self) -> Vec<Effect> {
        match self.scan.active_scan {
            ActiveScanKind::CrashLogRunning { cancelling: false } => {
                if let Some(cancel) = &self.active_cancellation {
                    cancel.cancel();
                }
                self.scan.active_scan = ActiveScanKind::CrashLogRunning { cancelling: true };
                self.shell.bottom_status_text = "Cancelling scan…".to_string();
            }
            ActiveScanKind::CrashLogSettling { cancelling: false } => {
                if let Some(cancel) = &self.active_cancellation {
                    cancel.cancel();
                }
                self.scan.active_scan = ActiveScanKind::CrashLogSettling { cancelling: true };
                self.shell.bottom_status_text = "Cancelling scan…".to_string();
            }
            _ => {}
        }
        Vec::new()
    }

    fn handle_scan_stream_event(
        &mut self,
        stream_event: scan_workflow::CrashLogScanStreamEvent,
    ) -> Vec<Effect> {
        match stream_event {
            scan_workflow::CrashLogScanStreamEvent::LaunchDiagnostics(lines) => {
                self.launch_diagnostics_buffer.extend(lines);
                Vec::new()
            }
            scan_workflow::CrashLogScanStreamEvent::LaunchFailed(err) => {
                self.active_cancellation = None;
                self.pending_recovery = None;
                self.saved_recovery_modal = None;
                self.scan.active_scan = ActiveScanKind::Idle;
                self.scan.progress_percent = None;
                self.shell.is_scanning = false;
                self.shell.bottom_status_text = err.clone();

                let summary = ScanSummaryData {
                    title: "Scan Summary".to_string(),
                    headline: err.clone(),
                    lines: vec![DisplayLine {
                        severity: DisplaySeverity::Failure,
                        segments: vec![DisplaySegment::Emphasis(err)],
                    }],
                    has_reports: false,
                    report_paths: Vec::new(),
                };
                self.scan.latest_scan_summary = Some(summary.clone());

                if self.shell.shutting_down {
                    return self.finish_shutdown_now();
                }
                self.open_modal(ActiveModal::ScanSummary(summary));
                Vec::new()
            }
            scan_workflow::CrashLogScanStreamEvent::Event(boxed_event) => {
                let percent = self.scan.progress_tracker.observe(&boxed_event);
                if self.scan.progress_tracker.total_logs() > 0 {
                    self.scan.progress_percent = Some(percent as f32);
                }
                let rendered = render_event(&boxed_event);
                if !self.scan.active_scan.is_cancelling() && !self.shell.shutting_down {
                    let status = scan_presentation::format_event_status(&rendered);
                    if !status.is_empty() {
                        self.shell.bottom_status_text = status;
                    }
                }
                Vec::new()
            }
            scan_workflow::CrashLogScanStreamEvent::RecoveryRequired {
                pending,
                run_message,
            } => {
                let Some(pending) = pending.take() else {
                    return Vec::new();
                };

                // Contract rule: if cancellation was already requested (or we are draining to
                // exit), auto-settle immediately with `None` without opening the recovery modal.
                if pending.cancellation_requested() || self.shell.shutting_down {
                    self.active_cancellation = Some(pending.recovery().cancellation().clone());
                    self.staged_recovery_settlement = Some(pending);
                    self.scan.active_scan = ActiveScanKind::CrashLogSettling { cancelling: true };
                    self.shell.is_scanning = true;
                    return vec![Effect::SettleLocalIgnoreRecovery { decision: None }];
                }

                self.active_cancellation = Some(pending.recovery().cancellation().clone());
                let prompt = pending.prompt().clone();
                let status_line = run_message
                    .clone()
                    .unwrap_or_else(|| scan_presentation::format_headline(&prompt.lines));
                self.pending_recovery = Some(pending);
                self.scan.active_scan = ActiveScanKind::CrashLogRecoveryPending;
                self.shell.is_scanning = true;
                if !status_line.is_empty() {
                    self.shell.bottom_status_text = status_line;
                }
                self.open_modal(ActiveModal::LocalIgnoreRecovery(
                    LocalIgnoreRecoveryModalData {
                        prompt,
                        run_message,
                    },
                ));
                Vec::new()
            }
            scan_workflow::CrashLogScanStreamEvent::Completed(terminal) => {
                self.active_cancellation = None;
                self.pending_recovery = None;
                self.saved_recovery_modal = None;
                self.scan.active_scan = ActiveScanKind::Idle;
                self.scan.progress_percent = None;
                self.shell.is_scanning = false;

                let mut all_lines = std::mem::take(&mut self.launch_diagnostics_buffer);
                all_lines.extend(terminal.lines);

                let headline = scan_presentation::format_headline(&all_lines);
                let has_reports = !terminal.report_paths.is_empty();
                if has_reports {
                    self.results
                        .record_session_generated_reports(&terminal.report_paths);
                    self.shell.session_new_reports_count = self.results.unread_count();
                    self.scan.latest_report_paths = terminal.report_paths.clone();
                }

                let summary = ScanSummaryData {
                    title: "Scan Summary".to_string(),
                    headline: headline.clone(),
                    lines: all_lines,
                    has_reports,
                    report_paths: terminal.report_paths,
                };
                self.scan.latest_scan_summary = Some(summary.clone());
                if !headline.is_empty() {
                    self.shell.bottom_status_text = headline;
                }

                if self.shell.shutting_down {
                    return self.finish_shutdown_now();
                }

                if terminal.is_clean_completed
                    && self
                        .settings
                        .frontend_state()
                        .preferences()
                        .auto_switch_after_scan()
                {
                    if !self.shell.yaml_update_in_flight
                        && !(self.shell.active_workspace == Workspace::Settings
                            && self.settings_state.is_dirty())
                    {
                        self.scan.clear_hover();
                        self.shell.active_workspace = Workspace::Results;
                    }
                    if has_reports {
                        self.results.request_select_newest_new();
                        return vec![self.discover_reports_effect()];
                    }
                    return Vec::new();
                }

                self.open_modal(ActiveModal::ScanSummary(summary));
                if has_reports {
                    return vec![self.discover_reports_effect()];
                }
                Vec::new()
            }
            scan_workflow::CrashLogScanStreamEvent::Failed { lines } => {
                self.active_cancellation = None;
                self.pending_recovery = None;
                self.saved_recovery_modal = None;
                self.scan.active_scan = ActiveScanKind::Idle;
                self.scan.progress_percent = None;
                self.shell.is_scanning = false;

                let mut all_lines = std::mem::take(&mut self.launch_diagnostics_buffer);
                all_lines.extend(lines);
                let headline = scan_presentation::format_headline(&all_lines);

                let summary = ScanSummaryData {
                    title: "Scan Summary".to_string(),
                    headline: headline.clone(),
                    lines: all_lines,
                    has_reports: false,
                    report_paths: Vec::new(),
                };
                self.scan.latest_scan_summary = Some(summary.clone());
                if !headline.is_empty() {
                    self.shell.bottom_status_text = headline;
                }

                if self.shell.shutting_down {
                    return self.finish_shutdown_now();
                }

                self.open_modal(ActiveModal::ScanSummary(summary));
                Vec::new()
            }
        }
    }

    fn settle_local_ignore_recovery(
        &mut self,
        decision: Option<LocalIgnoreRecoveryDecision>,
    ) -> Vec<Effect> {
        // Fail closed if the caller somehow dispatched an unavailable decision.
        if let Some(chosen) = decision
            && let Some(pending) = self.pending_recovery.as_ref()
            && !pending
                .prompt()
                .decisions
                .iter()
                .any(|d| d.decision == chosen && d.available)
        {
            return Vec::new();
        }

        // Single-use `.take()` guarantees the continuation can never be settled twice.
        let Some(pending) = self.pending_recovery.take() else {
            return Vec::new();
        };

        self.active_modal = None;
        self.saved_recovery_modal = None;
        self.active_cancellation = Some(pending.recovery().cancellation().clone());

        let cancelling = decision.is_none();
        if cancelling {
            self.shell.bottom_status_text = "Cancelling scan…".to_string();
        } else {
            self.shell.bottom_status_text =
                scan_presentation::format_headline(&[pending.resuming_line()]);
        }

        self.staged_recovery_settlement = Some(pending);
        self.scan.active_scan = ActiveScanKind::CrashLogSettling { cancelling };
        self.shell.is_scanning = true;

        vec![Effect::SettleLocalIgnoreRecovery { decision }]
    }

    fn handle_game_files_scan_finished(
        &mut self,
        result: Result<game_files::GameFilesScanOutcome, String>,
    ) -> Vec<Effect> {
        self.scan.active_scan = ActiveScanKind::Idle;
        self.scan.progress_percent = None;
        self.shell.is_scanning = false;

        if self.shell.shutting_down {
            return self.finish_shutdown_now();
        }

        match result {
            Ok(outcome) => {
                self.results
                    .record_session_generated_reports(std::slice::from_ref(&outcome.report.path));
                self.shell.session_new_reports_count = self.results.unread_count();
                self.scan.latest_report_paths = vec![outcome.report.path.clone()];

                let headline = if outcome.report.requires_attention {
                    format!(
                        "Game Files scan finished ({} checks — attention required)",
                        outcome.report.total_checks
                    )
                } else {
                    format!(
                        "Game Files scan complete ({} checks passed)",
                        outcome.report.total_checks
                    )
                };

                let lines = vec![
                    DisplayLine {
                        severity: if outcome.report.requires_attention {
                            DisplaySeverity::Warning
                        } else {
                            DisplaySeverity::Success
                        },
                        segments: vec![
                            DisplaySegment::Text("Game Files scan status:"),
                            DisplaySegment::Label(outcome.status_label),
                        ],
                    },
                    DisplayLine {
                        severity: DisplaySeverity::Info,
                        segments: vec![
                            DisplaySegment::Text("Checks:"),
                            DisplaySegment::Emphasis(format!(
                                "{} total ({} passed, {} warnings, {} failed)",
                                outcome.report.total_checks,
                                outcome.passed_checks,
                                outcome.warning_checks,
                                outcome.failed_checks
                            )),
                        ],
                    },
                    DisplayLine {
                        severity: DisplaySeverity::Info,
                        segments: vec![
                            DisplaySegment::Text("Report written to:"),
                            DisplaySegment::Path(outcome.report.path.clone()),
                        ],
                    },
                ];

                let summary = ScanSummaryData {
                    title: "Game Files Scan Summary".to_string(),
                    headline: headline.clone(),
                    lines,
                    has_reports: true,
                    report_paths: vec![outcome.report.path],
                };
                self.scan.latest_scan_summary = Some(summary.clone());
                self.shell.bottom_status_text = headline;

                if !outcome.report.requires_attention
                    && self
                        .settings
                        .frontend_state()
                        .preferences()
                        .auto_switch_after_scan()
                {
                    if !self.shell.yaml_update_in_flight
                        && !(self.shell.active_workspace == Workspace::Settings
                            && self.settings_state.is_dirty())
                    {
                        self.scan.clear_hover();
                        self.shell.active_workspace = Workspace::Results;
                    }
                    self.results.request_select_newest_new();
                    return vec![self.discover_reports_effect()];
                }

                self.open_modal(ActiveModal::ScanSummary(summary));
                return vec![self.discover_reports_effect()];
            }
            Err(err) => {
                self.shell.bottom_status_text = err.clone();
                let summary = ScanSummaryData {
                    title: "Game Files Scan Summary".to_string(),
                    headline: err.clone(),
                    lines: vec![DisplayLine {
                        severity: DisplaySeverity::Failure,
                        segments: vec![DisplaySegment::Emphasis(err)],
                    }],
                    has_reports: false,
                    report_paths: Vec::new(),
                };
                self.scan.latest_scan_summary = Some(summary.clone());
                self.open_modal(ActiveModal::ScanSummary(summary));
            }
        }

        Vec::new()
    }

    fn handle_startup_game_setup_intake_finished(
        &mut self,
        result: Result<classic_scangame_core::GameSetupIntakeResult, String>,
    ) -> Vec<Effect> {
        if self.shell.shutting_down
            || self.settings.commit_eligibility() == CommitEligibility::BlockedUntrusted
        {
            return Vec::new();
        }
        // Never interrupt another already-open modal (such as Recovery or Cancel-Exit).
        if self.active_modal.is_some() {
            return Vec::new();
        }
        match result {
            Ok(intake_result) => {
                if let Some(modal_state) =
                    GameSetupIntakeModalState::from_intake_result(&intake_result, &self.settings)
                {
                    self.open_modal(ActiveModal::GameSetupIntake(modal_state));
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "Startup Game Setup Intake failed");
            }
        }
        Vec::new()
    }
}

fn trimmed_non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn non_empty_path(value: &str) -> Option<PathBuf> {
    trimmed_non_empty(value).map(PathBuf::from)
}

/// Pure function pointer for `iced::event::listen_with` translating window drag-and-drop,
/// focus/mouse hover-clearing, and keyboard events into `Message`s (modal gating happens
/// deterministically in [`App::reduce`]).
fn handle_window_and_input_event(
    event: Event,
    status: event::Status,
    window_id: window::Id,
) -> Option<Message> {
    // Window drag-and-drop & mouse-press hover-clear triggers must fire even when a child widget
    // captured the pointer click so Windows drag-and-drop highlight can never remain stuck.
    match &event {
        Event::Window(window::Event::FileHovered(_)) => {
            return Some(Message::WindowFileHovered(window_id));
        }
        Event::Window(window::Event::FilesHoveredLeft) => {
            return Some(Message::WindowFilesHoveredLeft(window_id));
        }
        Event::Window(window::Event::FileDropped(path)) => {
            return Some(Message::WindowFileDropped(window_id, path.clone()));
        }
        Event::Window(window::Event::Unfocused) => {
            return Some(Message::WindowUnfocused(window_id));
        }
        Event::Mouse(mouse::Event::ButtonPressed(_)) => {
            return Some(Message::WindowMousePressed);
        }
        _ => {}
    }

    if status == event::Status::Captured {
        return None;
    }

    let Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        ..
    }) = event
    else {
        return None;
    };

    if modifiers.command() && !modifiers.alt() {
        match (key.as_ref(), physical_key) {
            (Key::Character(","), _) => return Some(Message::ShortcutOpenSettings),
            (Key::Character(c), _) if c.eq_ignore_ascii_case("f") => {
                return Some(Message::ShortcutResultsFocusSearch);
            }
            (Key::Character("=" | "+"), _)
            | (_, Physical::Code(Code::Equal | Code::NumpadAdd | Code::NumpadEqual)) => {
                return Some(Message::ShortcutResultsZoomIn);
            }
            (Key::Character("-" | "_"), _)
            | (_, Physical::Code(Code::Minus | Code::NumpadSubtract)) => {
                return Some(Message::ShortcutResultsZoomOut);
            }
            (Key::Character("0"), _) | (_, Physical::Code(Code::Digit0 | Code::Numpad0)) => {
                return Some(Message::ShortcutResultsZoomReset);
            }
            _ => {}
        }
    }

    match key.as_ref() {
        Key::Named(Named::Escape) => Some(Message::ModalEscapePressed),
        Key::Named(Named::F5) if !modifiers.command() && !modifiers.alt() && !modifiers.shift() => {
            Some(Message::ShortcutResultsRefresh)
        }
        Key::Named(Named::Tab) => {
            if modifiers.shift() {
                Some(Message::FocusPreviousWidget)
            } else {
                Some(Message::FocusNextWidget)
            }
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
