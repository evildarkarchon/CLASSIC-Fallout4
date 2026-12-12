//! Top-level MVU application state, pure `App::reduce -> Vec<Effect>`, thin `App::execute`,
//! subscriptions, and multi-window view dispatch.

use std::path::PathBuf;
use std::time::Duration;

use classic_scan_launch::{CrashLogScanIntent, CrashLogScanLaunchOverrides};
use classic_scan_presentation::{
    DisplayLine, DisplaySegment, DisplaySeverity, PendingRecoveryWithPrompt, ScanProgressTracker,
    render_event,
};
use classic_scanlog_core::scan_run::contract::{Cancellation, LocalIgnoreRecoveryDecision};
use classic_user_settings_core::{
    CommitEligibility, Revision, UserSettings, UserSettingsFrontendTransitionOutcome,
    UserSettingsUpdate,
};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse;
use iced::widget::{image, operation};
use iced::{Element, Event, Size, Subscription, Task, Theme, event, window};

use crate::assets;
use crate::message::{Message, ScanLocationField};
use crate::single_instance;
use crate::state::modals::{
    ActiveModal, DecisionKind, GameSetupIntakeModalState, HelpModalContent,
    LocalIgnoreRecoveryModalData,
};
use crate::state::scan::{ActiveScanKind, ScanState, ScanSummaryData};
use crate::state::shell::{
    MIN_MAIN_WINDOW_HEIGHT, MIN_MAIN_WINDOW_WIDTH, MainWindowGeometry, ShellState, Workspace,
};
use crate::theme;
use crate::views::{modals, scan_presentation, shell};
use crate::widgets::modal::modal_overlay;
use crate::workflows::{desktop, game_files, scan as scan_workflow, timers};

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
}

/// Pure side-effect intents emitted by [`App::reduce`] and executed by [`App::execute`].
///
/// Keeping side effects as inspectable data lets unit tests deterministically assert exact
/// workflow, desktop, window, and persistence intents without opaque `Task`s or OS popups.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    FocusMainWindow(window::Id),
    QueryWindowMaximized(window::Id),
    CollectCloseGeometry(window::Id),
    PersistIcedMainWindow {
        classic_root: PathBuf,
        revision: Revision,
        maximized: bool,
        width: u32,
        height: u32,
    },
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
    ScheduleDropCoalesceFlush {
        generation: u64,
    },
    ScheduleQueueNoticeClear {
        generation: u64,
    },
    ScheduleShellNoticeClear {
        generation: u64,
    },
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

        let mut app = Self {
            classic_root,
            settings,
            shell: shell_state,
            scan: scan_state,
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
            ]),
        )
    }

    /// Constructs an `App` for headless unit and `iced_test::Simulator` tests without spawning
    /// OS windows, background startup tasks, or binding named pipes.
    pub fn new_for_testing(classic_root: PathBuf, settings: UserSettings) -> Self {
        let mut shell_state = ShellState::from_settings(&settings);
        shell_state.main_window_id = Some(window::Id::unique());
        let scan_state = ScanState::from_settings(&settings);

        Self {
            classic_root,
            settings,
            shell: shell_state,
            scan: scan_state,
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

    /// Returns the main window's Iced [`window::Id`].
    pub fn main_window_id(&self) -> Option<window::Id> {
        self.shell.main_window_id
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
    pub fn title(&self, _window_id: window::Id) -> String {
        format!("CLASSIC — {}", self.shell.active_workspace.label())
    }

    /// Returns the custom Variant A — Command Workbench theme.
    pub fn theme(&self, _window_id: window::Id) -> Theme {
        theme::workbench_theme()
    }

    /// Pure state transition function returning explicit [`Effect`] intents.
    pub fn reduce(&mut self, message: Message) -> Vec<Effect> {
        match message {
            Message::NavigateTo(workspace) => {
                if self.shell.yaml_update_in_flight && workspace != self.shell.active_workspace {
                    self.shell.bottom_status_text =
                        "Navigation is locked while a YAML Data update is in progress.".to_string();
                    return Vec::new();
                }
                if workspace != self.shell.active_workspace {
                    self.scan.clear_hover();
                }
                self.shell.active_workspace = workspace;
                Vec::new()
            }
            Message::TopStripGameClicked | Message::TopStripCheckUpdatesClicked => {
                if !self.shell.yaml_update_in_flight {
                    self.scan.clear_hover();
                    self.shell.active_workspace = Workspace::Settings;
                }
                Vec::new()
            }
            Message::TopStripPapyrusClicked => {
                self.shell.papyrus_active = !self.shell.papyrus_active;
                Vec::new()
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
                        match field {
                            ScanLocationField::StagingModsFolder => {
                                self.scan.staging_mods_session_only = false;
                                self.scan.staging_mods_error = None;
                            }
                            ScanLocationField::CustomScanFolder => {
                                self.scan.custom_scan_session_only = false;
                                self.scan.custom_scan_error = None;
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
                if !self.shell.yaml_update_in_flight {
                    self.shell.active_workspace = Workspace::Results;
                }
                Vec::new()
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
                        self.settings = reopened;
                        if matches!(self.active_modal, Some(ActiveModal::GameSetupIntake(_))) {
                            self.active_modal = None;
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
                }
            }

            // ------------------------------------------------------------------
            // Focus traversal & global keyboard shortcuts
            // ------------------------------------------------------------------
            Message::FocusNextWidget => vec![Effect::FocusNextWidget],
            Message::FocusPreviousWidget => vec![Effect::FocusPreviousWidget],
            Message::ShortcutOpenSettings => {
                // Global workspace shortcuts are suppressed whenever any blocking modal is open.
                if self.active_modal.is_some() || self.shell.yaml_update_in_flight {
                    return Vec::new();
                }
                self.scan.clear_hover();
                self.shell.active_workspace = Workspace::Settings;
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
                if self.shell.main_window_id != Some(id) {
                    return Vec::new();
                }
                if self.shell.yaml_update_in_flight {
                    self.shell.bottom_status_text =
                        "Cannot close while a YAML Data update is in progress.".to_string();
                    return Vec::new();
                }
                if self.shell.shutting_down {
                    return Vec::new();
                }
                if self.shell.is_scanning
                    || self.scan.active_scan.is_busy()
                    || self.pending_recovery.is_some()
                {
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
                vec![Effect::CollectCloseGeometry(id)]
            }
            Message::CloseGeometryCollected {
                maximized,
                width,
                height,
            } => {
                let final_geom = self.shell.resolve_close_geometry(maximized, width, height);
                if self
                    .shell
                    .should_persist_main_window(&self.settings, final_geom)
                {
                    vec![Effect::PersistIcedMainWindow {
                        classic_root: self.classic_root.clone(),
                        revision: self.settings.revision().clone(),
                        maximized: final_geom.maximized,
                        width: final_geom.width,
                        height: final_geom.height,
                    }]
                } else {
                    vec![Effect::Exit]
                }
            }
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
            Effect::QueryWindowMaximized(id) => window::is_maximized(id)
                .map(move |maximized| Message::WindowMaximizedObserved(id, maximized)),
            Effect::CollectCloseGeometry(id) => window::is_maximized(id).then(move |maximized| {
                window::size(id).map(move |size| Message::CloseGeometryCollected {
                    maximized,
                    width: size.width.round().max(0.0) as u32,
                    height: size.height.round().max(0.0) as u32,
                })
            }),
            Effect::PersistIcedMainWindow {
                classic_root,
                revision,
                maximized,
                width,
                height,
            } => Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let update = UserSettingsUpdate::new()
                            .with_iced_main_window(maximized, width, height);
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
    /// single-instance pipe).
    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window::resize_events().map(|(id, size)| Message::WindowResized(id, size)),
            window::close_requests().map(Message::WindowCloseRequested),
            event::listen_with(handle_window_and_input_event),
            single_instance::focus_signal_subscription(self.focus_pipe_name.clone())
                .map(|()| Message::FocusMainWindow),
        ])
    }

    /// Renders the view for `window_id`.
    pub fn view(&self, _window_id: window::Id) -> Element<'_, Message> {
        let base = shell::view_shell(
            &self.shell,
            &self.scan,
            &self.settings,
            self.logo_handle.as_ref(),
        );

        if let Some(modal) = &self.active_modal {
            let card = modals::view_modal(modal, &self.settings, self.logo_handle.as_ref());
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

    fn finish_shutdown_now(&self) -> Vec<Effect> {
        match self.shell.main_window_id {
            Some(id) => vec![Effect::CollectCloseGeometry(id)],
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
        if self.scan.active_scan.is_busy()
            || self.shell.yaml_update_in_flight
            || self.shell.shutting_down
        {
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
        if self.scan.active_scan.is_busy()
            || self.shell.yaml_update_in_flight
            || self.shell.shutting_down
        {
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
                    self.shell.session_new_reports_count += terminal.report_paths.len();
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
                    if !self.shell.yaml_update_in_flight {
                        self.scan.clear_hover();
                        self.shell.active_workspace = Workspace::Results;
                    }
                    return Vec::new();
                }

                self.open_modal(ActiveModal::ScanSummary(summary));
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
                self.shell.session_new_reports_count += 1;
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
                    if !self.shell.yaml_update_in_flight {
                        self.scan.clear_hover();
                        self.shell.active_workspace = Workspace::Results;
                    }
                    return Vec::new();
                }

                self.open_modal(ActiveModal::ScanSummary(summary));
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

    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };

    match key.as_ref() {
        Key::Named(Named::Escape) => Some(Message::ModalEscapePressed),
        Key::Named(Named::Tab) => {
            if modifiers.shift() {
                Some(Message::FocusPreviousWidget)
            } else {
                Some(Message::FocusNextWidget)
            }
        }
        Key::Character(",") if modifiers.command() && !modifiers.alt() => {
            Some(Message::ShortcutOpenSettings)
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
