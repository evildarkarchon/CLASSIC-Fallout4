//! Thin shell router for `classic-iced`: top-level MVU state, pure `App::reduce -> Vec<Effect>`,
//! thin `App::execute` delegating to workspace/shell workflows, subscriptions, and multi-window
//! view dispatch.

use std::path::{Path, PathBuf};
use std::time::Duration;

use classic_scan_presentation::PendingRecoveryWithPrompt;
use classic_scanlog_core::scan_run::contract::Cancellation;
use classic_user_settings_core::{
    CommitEligibility, IcedMainWindowTransition, IcedStateTransition, Revision, UserSettings,
};
use iced::keyboard::{
    self, Key,
    key::{Code, Named, Physical},
};
use iced::mouse;
use iced::widget::{image, operation};
use iced::{Element, Event, Size, Subscription, Task, Theme, event, window};

use crate::assets;
use crate::message::Message;
use crate::shell::desktop::{self, PickerRequest};
use crate::shell::modals::{
    ActiveModal, DecisionKind, GameSetupIntakeModalState, HelpModalContent,
    LocalIgnoreRecoveryModalData, PendingSettingsLeave,
};
use crate::shell::modals_view;
use crate::shell::signal::{SettingsSection, SettingsUpdateSource, ShellSignal};
use crate::shell::state::{
    MIN_MAIN_WINDOW_HEIGHT, MIN_MAIN_WINDOW_WIDTH, MainWindowGeometry, ShellState, Workspace,
};
use crate::shell::view as shell_view;
use crate::shell::workflow as shell_workflow;
use crate::single_instance;
use crate::theme;
use crate::widgets::modal::modal_overlay;
use crate::workspaces::backups::{self, BackupOperationKind, BackupsContext, BackupsWorkspace};
use crate::workspaces::papyrus::{self, PapyrusContext, PapyrusWorkspace};
use crate::workspaces::results::{self, ResultsContext, ResultsWorkspace};
use crate::workspaces::scan::{self, ScanContext, ScanWorkspace};
use crate::workspaces::settings::{self, SettingsContext, SettingsWorkspace};
use crate::workspaces::updates::{self, UpdatesContext, UpdatesWorkspace};

/// Duration `"Copied!"` feedback remains visible before auto-clearing.
const CLIPBOARD_FEEDBACK_CLEAR_DELAY: Duration = Duration::from_millis(1500);

/// Duration a brief non-blocking shell notice strip remains visible.
const SHELL_NOTICE_AUTO_CLEAR_DELAY: Duration = Duration::from_secs(5);

/// Identifies which folder input in the unified first-run `Game Setup Intake` modal opened a
/// native folder picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntakeFolderTarget {
    GameRoot,
    DocsRoot,
}

/// Pure side-effect intents emitted by [`App::reduce`] and executed by [`App::execute`].
///
/// Workspace-scoped intents are wrapped directly without flattening so unit and integration tests
/// can deterministically inspect exact shell and workspace side effects.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    // Scoped vertical workspace effects
    Scan(scan::Effect),
    Results(results::Effect),
    Settings(settings::Effect),
    Updates(updates::Effect),
    Backups(backups::Effect),
    Papyrus(papyrus::Effect),

    // Main window & shutdown lifecycle
    FocusMainWindow(window::Id),
    QueryWindowMaximized(window::Id),
    CollectCloseGeometry(window::Id),
    CollectAllCloseGeometry {
        main_id: window::Id,
        papyrus_id: window::Id,
    },
    PersistIcedState {
        classic_root: PathBuf,
        revision: Revision,
        transition: IcedStateTransition,
    },
    Exit,

    // Startup Game Setup Intake modal actions
    PickIntakeFolder {
        target: IntakeFolderTarget,
        window_id: Option<window::Id>,
        title: String,
        initial_dir: Option<PathBuf>,
    },
    SaveGameSetupIntakePaths {
        classic_root: PathBuf,
        base_settings: Box<UserSettings>,
        game_root: String,
        docs_root: String,
    },

    // Shell help, notices, desktop & focus actions
    LoadHelpText {
        classic_root: PathBuf,
    },
    ScheduleShellNoticeClear {
        generation: u64,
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
}

/// Root MVU state and thin shell router for the `classic-iced` daemon.
pub struct App {
    pub classic_root: PathBuf,
    pub settings: UserSettings,
    pub shell: ShellState,
    pub scan: ScanWorkspace,
    pub results: ResultsWorkspace,
    pub settings_ws: SettingsWorkspace,
    pub updates: UpdatesWorkspace,
    pub backups: BackupsWorkspace,
    pub papyrus: PapyrusWorkspace,
    pub active_modal: Option<ActiveModal>,
    saved_recovery_modal: Option<LocalIgnoreRecoveryModalData>,
    pub cached_help_text: Option<String>,
    focus_pipe_name: Option<String>,
    logo_handle: Option<image::Handle>,
}

impl App {
    /// Builds the initial `App` state and returns the startup task batch (main window open,
    /// non-blocking `Game Setup Intake` check when settings are not `BlockedUntrusted`, optional
    /// startup App Update Notification check, and initial Autoscan Report discovery).
    pub fn boot(
        classic_root: PathBuf,
        settings: UserSettings,
        focus_pipe_name: Option<String>,
    ) -> (Self, Task<Message>) {
        let mut shell_state = ShellState::from_settings(&settings);
        let scan_ws = ScanWorkspace::from_settings(&settings);
        let mut results_ws = ResultsWorkspace::from_settings(&settings);
        let settings_ws = SettingsWorkspace::from_settings(&settings);
        let mut updates_ws = UpdatesWorkspace::new();
        let backups_ws = BackupsWorkspace::from_settings(&settings);
        let papyrus_ws = PapyrusWorkspace::from_settings(&settings);

        let initial_window_settings = Self::build_main_window_settings(&shell_state);
        let (main_id, open_task) = window::open(initial_window_settings);
        shell_state.main_window_id = Some(main_id);

        let startup_intake_task =
            if settings.commit_eligibility() != CommitEligibility::BlockedUntrusted {
                scan::game_files::startup_game_setup_intake_task(
                    classic_root.clone(),
                    settings.game_setup_settings().clone(),
                    Message::StartupGameSetupIntakeFinished,
                )
            } else {
                Task::none()
            };

        let startup_update_task = updates_ws
            .boot_app_update_task(&settings)
            .map(Message::Updates);

        let initial_discovery =
            results_ws.begin_discovery(&classic_root, &settings, scan_ws.custom_scan_folder());
        let startup_discovery_task =
            results::workflow::execute(initial_discovery).map(Message::Results);

        let app = Self {
            classic_root,
            settings,
            shell: shell_state,
            scan: scan_ws,
            results: results_ws,
            settings_ws,
            updates: updates_ws,
            backups: backups_ws,
            papyrus: papyrus_ws,
            active_modal: None,
            saved_recovery_modal: None,
            cached_help_text: None,
            focus_pipe_name,
            logo_handle: assets::logo_image_handle(),
        };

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
    #[must_use]
    pub fn new_for_testing(classic_root: PathBuf, settings: UserSettings) -> Self {
        let mut shell = ShellState::from_settings(&settings);
        shell.main_window_id = Some(window::Id::unique());

        Self {
            classic_root,
            scan: ScanWorkspace::from_settings(&settings),
            results: ResultsWorkspace::from_settings(&settings),
            settings_ws: SettingsWorkspace::from_settings(&settings),
            updates: UpdatesWorkspace::new(),
            backups: BackupsWorkspace::from_settings(&settings),
            papyrus: PapyrusWorkspace::from_settings(&settings),
            shell,
            settings,
            active_modal: None,
            saved_recovery_modal: None,
            cached_help_text: None,
            focus_pipe_name: None,
            logo_handle: assets::logo_image_handle(),
        }
    }

    // -------------------------------------------------------------------------
    // Derived cross-workspace queries (zero mirrored flags on `ShellState`)
    // -------------------------------------------------------------------------

    /// Returns whether any scan or `PendingRecovery` is currently active.
    #[must_use]
    pub fn is_scan_or_recovery_active(&self) -> bool {
        self.scan.is_busy()
    }

    /// Returns whether a synchronous `Game Files` scan is currently running.
    #[must_use]
    pub fn is_game_files_scan_active(&self) -> bool {
        self.scan.is_game_files_scan_active()
    }

    /// Returns the unread session-new Autoscan Report count derived from [`ResultsWorkspace`].
    #[must_use]
    pub fn session_new_reports_count(&self) -> usize {
        self.results.unread_count()
    }

    /// Returns whether `Settings` currently has unsaved edits derived from [`SettingsWorkspace`].
    #[must_use]
    pub fn is_settings_dirty(&self) -> bool {
        self.settings_ws.is_dirty()
    }

    /// Returns whether a `YAML Data Update Channel` operation is currently in flight.
    #[must_use]
    pub fn is_yaml_update_in_flight(&self) -> bool {
        self.updates.is_yaml_update_in_flight()
    }

    /// Returns whether the detached `Papyrus Monitor` is actively polling.
    #[must_use]
    pub fn is_papyrus_active(&self) -> bool {
        self.papyrus.is_active()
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
        self.results.discovery_directories(
            &self.classic_root,
            &self.settings,
            self.scan.custom_scan_folder(),
        )
    }

    /// Returns existing directories currently watched by the Results filesystem watcher.
    #[must_use]
    pub fn results_watched_directories(&self) -> Vec<PathBuf> {
        self.results.watched_directories(
            &self.classic_root,
            &self.settings,
            self.scan.custom_scan_folder(),
        )
    }

    /// Constructs Iced `window::Settings` for the main window from restored `UI.iced` state.
    #[must_use]
    pub fn build_main_window_settings(shell: &ShellState) -> window::Settings {
        let clamped = MainWindowGeometry::clamped(
            shell.main_window_geometry.maximized,
            shell.main_window_geometry.width,
            shell.main_window_geometry.height,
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
    #[must_use]
    pub const fn main_window_id(&self) -> Option<window::Id> {
        self.shell.main_window_id
    }

    /// Returns the detached `Papyrus Monitor` window's Iced [`window::Id`], when open.
    #[must_use]
    pub const fn papyrus_window_id(&self) -> Option<window::Id> {
        self.papyrus.window_id()
    }

    /// Returns the active [`Cancellation`] handle for tests inspecting synchronous cancellation.
    #[must_use]
    pub fn active_cancellation(&self) -> Option<&Cancellation> {
        self.scan.active_cancellation()
    }

    /// Returns whether a single-use [`PendingRecoveryWithPrompt`] is currently held awaiting choice.
    #[must_use]
    pub fn has_pending_recovery(&self) -> bool {
        self.scan.has_pending_recovery()
    }

    /// Takes any staged [`PendingRecoveryWithPrompt`] queued for settlement (used by workflow
    /// integration tests).
    pub fn take_staged_recovery_settlement(&mut self) -> Option<PendingRecoveryWithPrompt> {
        self.scan.take_staged_recovery_settlement()
    }

    /// Returns the title for `window_id`.
    #[must_use]
    pub fn title(&self, window_id: window::Id) -> String {
        if self.papyrus.window_id() == Some(window_id) {
            self.papyrus.title().to_string()
        } else {
            format!("CLASSIC — {}", self.shell.active_workspace.label())
        }
    }

    /// Returns the custom Variant A — Command Workbench theme.
    #[must_use]
    pub fn theme(&self, _window_id: window::Id) -> Theme {
        theme::workbench_theme()
    }

    /// Centralized single point for applying any committed or reloaded [`UserSettings`] snapshot.
    ///
    /// Propagates the updated snapshot consistently to every workspace and emits
    /// `Results(DiscoverReports)` whenever `custom_scan_input` changed (including on
    /// `SettingsReload`) and `Backups(RefreshStatuses)` whenever `game_root` changed.
    pub fn apply_user_settings(
        &mut self,
        new_settings: UserSettings,
        source: SettingsUpdateSource,
    ) -> Vec<Effect> {
        self.apply_user_settings_inner(new_settings, source, false)
    }

    /// Pure state transition function routing messages to workspaces and returning explicit
    /// [`Effect`] intents.
    pub fn reduce(&mut self, message: Message) -> Vec<Effect> {
        match message {
            // ------------------------------------------------------------------
            // Scoped vertical workspace dispatch
            // ------------------------------------------------------------------
            Message::Scan(msg) => self.reduce_scan(msg),
            Message::Results(msg) => self.reduce_results(msg),
            Message::Settings(msg) => self.reduce_settings(msg),
            Message::Updates(msg) => self.reduce_updates(msg),
            Message::Backups(msg) => self.reduce_backups(msg),
            Message::Papyrus(msg) => self.reduce_papyrus(msg),

            // ------------------------------------------------------------------
            // Shell navigation & notices
            // ------------------------------------------------------------------
            Message::NavigateTo(workspace) => self.attempt_navigate(workspace),
            Message::OpenSettingsSection(section) => self.open_settings_section(section),
            Message::ClearShellNotice(generation) => {
                self.shell.clear_shell_notice_if_current(generation);
                Vec::new()
            }

            // ------------------------------------------------------------------
            // Unified first-run Game Setup Intake modal
            // ------------------------------------------------------------------
            Message::StartupGameSetupIntakeFinished(result) => {
                self.handle_startup_game_setup_intake_finished(result)
            }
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
                vec![Effect::PickIntakeFolder {
                    target: IntakeFolderTarget::GameRoot,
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
                vec![Effect::PickIntakeFolder {
                    target: IntakeFolderTarget::DocsRoot,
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
                    base_settings: Box::new(self.settings.clone()),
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
            Message::IntakeSetupPathsSaved(result) => match result {
                Ok(reopened) => {
                    if matches!(self.active_modal, Some(ActiveModal::GameSetupIntake(_))) {
                        self.active_modal = None;
                    }
                    self.apply_user_settings(*reopened, SettingsUpdateSource::GameSetupIntake)
                }
                Err(err) => {
                    if let Some(ActiveModal::GameSetupIntake(state)) = &mut self.active_modal {
                        state.saving = false;
                        state.save_error = Some(err);
                    }
                    Vec::new()
                }
            },

            // ------------------------------------------------------------------
            // Blocking modals (Informational & Decision tiers)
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
                vec![Effect::LoadHelpText {
                    classic_root: self.classic_root.clone(),
                }]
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
            Message::ModalEscapePressed => self.handle_modal_escape(),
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
            Message::ConfirmDecisionModal => self.handle_confirm_decision_modal(),
            Message::DirtyGuardStay => {
                self.active_modal = None;
                self.settings_ws.cancel_dirty_leave();
                Vec::new()
            }
            Message::DirtyGuardDiscard => {
                if self.settings_ws.pending_leave.is_none()
                    && let Some(ActiveModal::DirtySettingsGuard { target }) = self.active_modal
                {
                    self.settings_ws.pending_leave = Some(target);
                }
                let outcome = self.settings_ws.confirm_discard_leave();
                self.apply_settings_outcome(outcome)
            }
            Message::DirtyGuardSaveAndLeave => {
                if self.settings_ws.pending_leave.is_none()
                    && let Some(ActiveModal::DirtySettingsGuard { target }) = self.active_modal
                {
                    self.settings_ws.pending_leave = Some(target);
                }
                let ctx = SettingsContext {
                    classic_root: &self.classic_root,
                    settings: &self.settings,
                    main_window_id: self.shell.main_window_id,
                };
                let outcome = self.settings_ws.confirm_save_and_leave(ctx);
                self.apply_settings_outcome(outcome)
            }

            // ------------------------------------------------------------------
            // Focus traversal & global keyboard shortcuts
            // ------------------------------------------------------------------
            Message::FocusNextWidget => vec![Effect::FocusNextWidget],
            Message::FocusPreviousWidget => vec![Effect::FocusPreviousWidget],
            Message::ShortcutOpenSettings => {
                if self.active_modal.is_some() {
                    return Vec::new();
                }
                if self.is_yaml_update_in_flight() {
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

            // ------------------------------------------------------------------
            // Desktop actions (URLs, paths, Explorer reveal, clipboard)
            // ------------------------------------------------------------------
            Message::OpenExternalUrl(url) => vec![Effect::OpenExternalUrl(url)],
            Message::OpenPath(path) => vec![Effect::OpenPath(path)],
            Message::RevealPath(path) => vec![Effect::RevealPath(path)],
            Message::CopyToClipboard { label, text } => {
                let generation = self.shell.next_clipboard_generation();
                vec![Effect::WriteClipboard {
                    label,
                    text,
                    generation,
                }]
            }
            Message::ClipboardWritten {
                label,
                generation,
                result,
            } => {
                if let Err(err) = &result {
                    tracing::warn!(error = %err, "Clipboard write failed");
                }
                if self.shell.apply_clipboard_result(label, generation, result) {
                    vec![Effect::ScheduleClipboardClear { generation }]
                } else {
                    Vec::new()
                }
            }
            Message::ClearClipboardFeedback(generation) => {
                self.shell.clear_clipboard_feedback_if_current(generation);
                Vec::new()
            }
            Message::DesktopActionFinished(result) => {
                if let Err(err) = result {
                    tracing::warn!(error = %err, "Desktop shell action failed");
                    self.shell.set_bottom_status(err);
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
                if self.papyrus.window_id() == Some(id) {
                    return self.reduce_papyrus(papyrus::Message::WindowResized(size));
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
                {
                    return self.reduce_scan(scan::Message::FileHovered);
                }
                Vec::new()
            }
            Message::WindowFilesHoveredLeft(_)
            | Message::WindowUnfocused(_)
            | Message::WindowMousePressed => {
                self.scan.clear_hover();
                Vec::new()
            }
            Message::WindowFileDropped(id, path) => {
                self.scan.clear_hover();
                if self.shell.main_window_id != Some(id) || self.active_modal.is_some() {
                    return Vec::new();
                }
                if self.shell.active_workspace != Workspace::Scan {
                    let generation = self
                        .shell
                        .set_shell_notice("Switch to Scan to add targeted inputs.");
                    return vec![Effect::ScheduleShellNoticeClear { generation }];
                }
                self.reduce_scan(scan::Message::FileDropped(path))
            }
            Message::WindowCloseRequested(id) => {
                if self.papyrus.window_id() == Some(id) {
                    return self.reduce_papyrus(papyrus::Message::StopMonitoring);
                }
                if self.shell.main_window_id != Some(id) {
                    return Vec::new();
                }
                if self.is_yaml_update_in_flight() {
                    self.record_yaml_lock_notice(
                        "Cannot close while a YAML Data update is in progress.",
                    );
                    return Vec::new();
                }
                if self.shell.shutting_down {
                    return Vec::new();
                }
                if self.is_settings_dirty() {
                    let outcome = self
                        .settings_ws
                        .begin_dirty_leave(PendingSettingsLeave::CloseWindow(id));
                    return self.apply_settings_outcome(outcome);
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

    /// Thin imperative dispatcher delegating pure [`Effect`] intents to workspace/shell workflow
    /// executors. Contains zero direct async or blocking I/O.
    pub fn execute(&mut self, effect: Effect) -> Task<Message> {
        match effect {
            Effect::Scan(e) => scan::workflow::execute(
                &mut self.scan,
                &self.settings,
                self.shell.main_window_id,
                e,
            )
            .map(Message::Scan),
            Effect::Results(e) => results::workflow::execute(e).map(Message::Results),
            Effect::Settings(e) => settings::workflow::execute(e).map(Message::Settings),
            Effect::Updates(e) => updates::workflow::execute(e).map(Message::Updates),
            Effect::Backups(e) => backups::workflow::execute(e).map(Message::Backups),
            Effect::Papyrus(e) => papyrus::workflow::execute(e).map(Message::Papyrus),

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
            Effect::PersistIcedState {
                classic_root,
                revision,
                transition,
            } => shell_workflow::commit_iced_state_transition_task(
                classic_root,
                revision,
                transition,
                |result| Message::IcedStatePersisted(result.map(|_| ())),
            ),
            Effect::Exit => iced::exit(),

            Effect::PickIntakeFolder {
                target,
                window_id,
                title,
                initial_dir,
            } => desktop::pick_dialog_task(
                window_id,
                PickerRequest::folder(title, initial_dir),
                move |res| {
                    let picked = res.into_single();
                    match target {
                        IntakeFolderTarget::GameRoot => Message::IntakeGameRootPicked(picked),
                        IntakeFolderTarget::DocsRoot => Message::IntakeDocsRootPicked(picked),
                    }
                },
            ),
            Effect::SaveGameSetupIntakePaths {
                classic_root,
                base_settings,
                game_root,
                docs_root,
            } => {
                let setup = base_settings.game_setup_settings();
                let update = classic_scangame_core::build_accepted_game_setup_paths_update(
                    setup.managed_game(),
                    setup.game_version_selection().as_str(),
                    Some(Path::new(&game_root)),
                    Some(Path::new(&docs_root)),
                    setup.game_executable().map(Path::new),
                );
                shell_workflow::commit_user_settings_update_task(
                    classic_root,
                    *base_settings,
                    update,
                    |outcome| {
                        Message::IntakeSetupPathsSaved(outcome.into_simple_result().map(Box::new))
                    },
                )
            }

            Effect::LoadHelpText { classic_root } => {
                shell_workflow::load_help_text_task(classic_root, Message::HelpLoaded)
            }
            Effect::ScheduleShellNoticeClear { generation } => shell_workflow::delay_task(
                SHELL_NOTICE_AUTO_CLEAR_DELAY,
                Message::ClearShellNotice(generation),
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
            Effect::ScheduleClipboardClear { generation } => shell_workflow::delay_task(
                CLIPBOARD_FEEDBACK_CLEAR_DELAY,
                Message::ClearClipboardFeedback(generation),
            ),
            Effect::FocusNextWidget => operation::focus_next(),
            Effect::FocusPreviousWidget => operation::focus_previous(),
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
            ResultsWorkspace::watcher_subscription(watched_dirs, watcher_paused)
                .map(Message::Results),
            self.papyrus.subscription().map(Message::Papyrus),
            single_instance::focus_signal_subscription(self.focus_pipe_name.clone())
                .map(|()| Message::FocusMainWindow),
        ])
    }

    /// Renders the view for `window_id`.
    #[must_use]
    pub fn view(&self, window_id: window::Id) -> Element<'_, Message> {
        if self.papyrus.window_id() == Some(window_id) {
            return papyrus::view::view(&self.papyrus).map(Message::Papyrus);
        }

        let base = shell_view::view_shell(
            &self.shell,
            &self.scan,
            &self.results,
            &self.backups,
            &self.settings_ws,
            &self.updates,
            &self.papyrus,
            &self.settings,
            self.logo_handle.as_ref(),
        );

        if let Some(modal) = &self.active_modal {
            let card = modals_view::view_modal(
                modal,
                &self.settings,
                self.updates.app_updates(),
                self.logo_handle.as_ref(),
            );
            return modal_overlay(base, card, modal.tier(), Message::ModalBackdropClicked);
        }

        base
    }

    // -------------------------------------------------------------------------
    // Workspace reducer adapters & ShellSignal router
    // -------------------------------------------------------------------------

    fn reduce_scan(&mut self, msg: scan::Message) -> Vec<Effect> {
        let ctx = ScanContext {
            classic_root: &self.classic_root,
            settings: &self.settings,
            yaml_update_in_flight: self.updates.is_yaml_update_in_flight(),
            backups_busy: self.backups.is_busy(),
            shutting_down: self.shell.shutting_down,
        };
        let outcome = self.scan.reduce(msg, ctx);
        self.apply_scan_outcome(outcome)
    }

    fn apply_scan_outcome(&mut self, outcome: scan::Outcome) -> Vec<Effect> {
        let mut effects: Vec<Effect> = outcome.effects.into_iter().map(Effect::Scan).collect();
        effects.extend(self.dispatch_signals(outcome.signals));
        effects
    }

    fn reduce_results(&mut self, msg: results::Message) -> Vec<Effect> {
        let ctx = ResultsContext {
            classic_root: &self.classic_root,
            settings: &self.settings,
            custom_scan_folder: self.scan.custom_scan_folder(),
            is_results_active: self.shell.active_workspace == Workspace::Results,
            watcher_paused: self.scan.is_busy() || self.shell.shutting_down,
            shortcuts_enabled: self.active_modal.is_none()
                && self.shell.active_workspace == Workspace::Results,
        };
        let outcome = self.results.reduce(msg, ctx);
        let mut effects: Vec<Effect> = outcome.effects.into_iter().map(Effect::Results).collect();
        effects.extend(self.dispatch_signals(outcome.signals));
        effects
    }

    fn reduce_settings(&mut self, msg: settings::Message) -> Vec<Effect> {
        let ctx = SettingsContext {
            classic_root: &self.classic_root,
            settings: &self.settings,
            main_window_id: self.shell.main_window_id,
        };
        let outcome = self.settings_ws.reduce(msg, ctx);
        self.apply_settings_outcome(outcome)
    }

    fn apply_settings_outcome(&mut self, outcome: settings::Outcome) -> Vec<Effect> {
        let mut effects: Vec<Effect> = outcome.effects.into_iter().map(Effect::Settings).collect();
        effects.extend(self.dispatch_signals(outcome.signals));
        effects
    }

    fn reduce_updates(&mut self, msg: updates::Message) -> Vec<Effect> {
        let ctx = UpdatesContext {
            classic_root: &self.classic_root,
            update_check_enabled: self.settings.update_preferences().update_check(),
            is_scan_or_recovery_active: self.scan.is_busy(),
            shutting_down: self.shell.shutting_down,
        };
        let outcome = self.updates.reduce(msg, ctx);
        self.apply_updates_outcome(outcome)
    }

    fn apply_updates_outcome(&mut self, outcome: updates::Outcome) -> Vec<Effect> {
        let mut effects: Vec<Effect> = outcome.effects.into_iter().map(Effect::Updates).collect();
        effects.extend(self.dispatch_signals(outcome.signals));
        effects
    }

    fn reduce_backups(&mut self, msg: backups::Message) -> Vec<Effect> {
        let ctx = BackupsContext {
            classic_root: &self.classic_root,
            settings: &self.settings,
            is_game_files_scan_active: self.scan.is_game_files_scan_active(),
            shutting_down: self.shell.shutting_down,
        };
        let outcome = self.backups.reduce(msg, ctx);
        self.apply_backups_outcome(outcome)
    }

    fn apply_backups_outcome(&mut self, outcome: backups::Outcome) -> Vec<Effect> {
        let mut effects: Vec<Effect> = outcome.effects.into_iter().map(Effect::Backups).collect();
        effects.extend(self.dispatch_signals(outcome.signals));
        effects
    }

    fn reduce_papyrus(&mut self, msg: papyrus::Message) -> Vec<Effect> {
        let ctx = PapyrusContext {
            classic_root: &self.classic_root,
            settings: &self.settings,
            shutting_down: self.shell.shutting_down,
        };
        let outcome = self.papyrus.reduce(msg, ctx);
        let mut effects: Vec<Effect> = outcome.effects.into_iter().map(Effect::Papyrus).collect();
        effects.extend(self.dispatch_signals(outcome.signals));
        effects
    }

    /// Routes cross-workspace [`ShellSignal`]s returned by workspace reducers.
    fn dispatch_signals(&mut self, signals: Vec<ShellSignal>) -> Vec<Effect> {
        let mut effects = Vec::new();
        let skip_backup_refresh_on_leave = signals.iter().any(|sig| {
            matches!(
                sig,
                ShellSignal::CompletePendingSettingsLeave(
                    PendingSettingsLeave::CloseWindow(_)
                        | PendingSettingsLeave::Navigate(Workspace::Backups)
                )
            )
        });
        let mut discovered_reports_in_batch = false;
        let mut handled_backups_in_batch = false;

        for signal in signals {
            match signal {
                ShellSignal::Navigate(workspace) => {
                    effects.extend(self.attempt_navigate(workspace));
                }
                ShellSignal::OpenSettingsSection(section) => {
                    effects.extend(self.open_settings_section(section));
                }
                ShellSignal::CompletePendingSettingsLeave(target) => {
                    effects.extend(self.complete_pending_settings_leave(target));
                }
                ShellSignal::SetBottomStatus(text) => {
                    self.shell.set_bottom_status(text);
                }
                ShellSignal::ShowShellNotice(text) => {
                    let generation = self.shell.set_shell_notice(text);
                    effects.push(Effect::ScheduleShellNoticeClear { generation });
                }
                ShellSignal::CopyToClipboard { label, text } => {
                    let generation = self.shell.next_clipboard_generation();
                    effects.push(Effect::WriteClipboard {
                        label,
                        text,
                        generation,
                    });
                }
                ShellSignal::RecordYamlLockNotice(message) => {
                    self.record_yaml_lock_notice(message);
                }
                ShellSignal::OpenModal(modal) => {
                    self.open_modal(modal);
                }
                ShellSignal::OpenModalIfIdle(modal) => {
                    if self.active_modal.is_none() {
                        self.open_modal(modal);
                    }
                }
                ShellSignal::CloseModal => {
                    self.active_modal = None;
                }
                ShellSignal::RestoreSavedRecoveryModal => {
                    self.active_modal = self
                        .saved_recovery_modal
                        .take()
                        .map(ActiveModal::LocalIgnoreRecovery);
                }
                ShellSignal::OpenExternalUrl(url) => {
                    effects.push(Effect::OpenExternalUrl(url));
                }
                ShellSignal::OpenPath(path) => {
                    effects.push(Effect::OpenPath(path));
                }
                ShellSignal::RevealPath(path) => {
                    effects.push(Effect::RevealPath(path));
                }
                ShellSignal::UserSettingsUpdated { settings, source } => {
                    let propagated = self.apply_user_settings_inner(
                        *settings,
                        source,
                        skip_backup_refresh_on_leave,
                    );
                    if propagated.iter().any(|e| {
                        matches!(e, Effect::Results(results::Effect::DiscoverReports { .. }))
                    }) {
                        discovered_reports_in_batch = true;
                    }
                    handled_backups_in_batch = true;
                    effects.extend(propagated);
                }
                ShellSignal::ReportsProduced { paths, auto_select } => {
                    self.results.record_session_generated_reports(&paths);
                    if auto_select {
                        self.results.request_select_newest_new();
                    }
                }
                ShellSignal::OpenResultsForReports(expected_reports) => {
                    effects.extend(self.open_results_for_reports(&expected_reports));
                }
                ShellSignal::DiscoverReports => {
                    if !discovered_reports_in_batch {
                        effects.push(self.discover_reports_effect());
                        discovered_reports_in_batch = true;
                    }
                }
                ShellSignal::RefreshBackupStatuses => {
                    if !handled_backups_in_batch {
                        let outcome = self
                            .backups
                            .request_refresh(&self.settings, &self.classic_root);
                        effects.extend(outcome.effects.into_iter().map(Effect::Backups));
                        handled_backups_in_batch = true;
                    }
                }
                ShellSignal::AutoSwitchAfterScan => {
                    if !self.is_yaml_update_in_flight()
                        && !(self.shell.active_workspace == Workspace::Settings
                            && self.is_settings_dirty())
                    {
                        self.scan.clear_hover();
                        self.shell.active_workspace = Workspace::Results;
                    }
                }
                ShellSignal::ActiveWorkDrained => {
                    self.saved_recovery_modal = None;
                    effects.extend(self.finish_shutdown_now());
                }
                ShellSignal::FocusMainWindow => {
                    if let Some(main_id) = self.shell.main_window_id {
                        effects.push(Effect::FocusMainWindow(main_id));
                    }
                }
            }
        }

        effects
    }

    // -------------------------------------------------------------------------
    // Shell orchestration helpers
    // -------------------------------------------------------------------------

    fn apply_user_settings_inner(
        &mut self,
        new_settings: UserSettings,
        source: SettingsUpdateSource,
        skip_backup_refresh: bool,
    ) -> Vec<Effect> {
        let prev_custom_scan = self
            .settings
            .crash_log_scan_settings()
            .custom_scan_input()
            .map(str::to_string);
        let next_custom_scan = new_settings
            .crash_log_scan_settings()
            .custom_scan_input()
            .map(str::to_string);

        self.settings = new_settings;

        if !matches!(
            source,
            SettingsUpdateSource::SettingsSave | SettingsUpdateSource::SettingsReload
        ) {
            self.settings_ws.on_settings_updated(&self.settings, source);
        }
        if matches!(
            source,
            SettingsUpdateSource::SettingsSave | SettingsUpdateSource::SettingsReload
        ) {
            self.scan.sync_locations_from_settings(&self.settings);
        }
        self.papyrus.on_settings_updated(&self.settings);

        let mut effects = Vec::new();
        if prev_custom_scan != next_custom_scan {
            effects.push(self.discover_reports_effect());
        }
        if !skip_backup_refresh {
            let backups_outcome = self.backups.on_settings_updated(&self.settings);
            effects.extend(backups_outcome.effects.into_iter().map(Effect::Backups));
        }
        effects
    }

    fn open_modal(&mut self, modal: ActiveModal) {
        self.scan.clear_hover();
        self.active_modal = Some(modal);
    }

    fn record_yaml_lock_notice(&mut self, message: impl Into<String>) {
        let msg = message.into();
        self.shell.set_bottom_status(msg.clone());
        self.updates.record_lock_notice(msg);
    }

    fn discover_reports_effect(&mut self) -> Effect {
        Effect::Results(self.results.begin_discovery(
            &self.classic_root,
            &self.settings,
            self.scan.custom_scan_folder(),
        ))
    }

    fn open_settings_section(&mut self, section: SettingsSection) -> Vec<Effect> {
        if matches!(
            self.active_modal,
            Some(ActiveModal::BackupsFolderUnavailable)
        ) {
            self.active_modal = None;
        }
        if self.is_yaml_update_in_flight() && self.shell.active_workspace != Workspace::Settings {
            self.record_yaml_lock_notice(
                "Navigation is locked while a YAML Data update is in progress.",
            );
            return Vec::new();
        }
        self.settings_ws.set_active_section(section);
        self.attempt_navigate(Workspace::Settings)
    }

    fn attempt_navigate(&mut self, workspace: Workspace) -> Vec<Effect> {
        if self.is_yaml_update_in_flight() && workspace != self.shell.active_workspace {
            self.record_yaml_lock_notice(
                "Navigation is locked while a YAML Data update is in progress.",
            );
            return Vec::new();
        }
        if self.shell.active_workspace == Workspace::Settings
            && workspace != Workspace::Settings
            && self.is_settings_dirty()
        {
            let outcome = self
                .settings_ws
                .begin_dirty_leave(PendingSettingsLeave::Navigate(workspace));
            return self.apply_settings_outcome(outcome);
        }
        self.complete_navigate(workspace)
    }

    fn complete_navigate(&mut self, workspace: Workspace) -> Vec<Effect> {
        if workspace != self.shell.active_workspace {
            self.scan.clear_hover();
        }
        self.shell.active_workspace = workspace;
        match workspace {
            Workspace::Results => {
                let outcome = self.results.mark_visible_read_on_enter();
                let mut effects: Vec<Effect> =
                    outcome.effects.into_iter().map(Effect::Results).collect();
                effects.extend(self.dispatch_signals(outcome.signals));
                effects
            }
            Workspace::Backups => {
                let outcome = self
                    .backups
                    .request_refresh(&self.settings, &self.classic_root);
                self.apply_backups_outcome(outcome)
            }
            _ => Vec::new(),
        }
    }

    fn open_results_for_reports(&mut self, expected_reports: &[PathBuf]) -> Vec<Effect> {
        if self.is_yaml_update_in_flight() {
            self.record_yaml_lock_notice(
                "Navigation is locked while a YAML Data update is in progress.",
            );
            return Vec::new();
        }
        if self.shell.active_workspace == Workspace::Settings && self.is_settings_dirty() {
            let outcome = self
                .settings_ws
                .begin_dirty_leave(PendingSettingsLeave::Navigate(Workspace::Results));
            return self.apply_settings_outcome(outcome);
        }
        self.scan.clear_hover();
        self.shell.active_workspace = Workspace::Results;
        let outcome = self.results.request_open_reports(
            expected_reports,
            &self.classic_root,
            &self.settings,
            self.scan.custom_scan_folder(),
        );
        let mut effects: Vec<Effect> = outcome.effects.into_iter().map(Effect::Results).collect();
        effects.extend(self.dispatch_signals(outcome.signals));
        effects
    }

    fn complete_pending_settings_leave(&mut self, target: PendingSettingsLeave) -> Vec<Effect> {
        match target {
            PendingSettingsLeave::Navigate(workspace) => self.complete_navigate(workspace),
            PendingSettingsLeave::CloseWindow(id) => self.proceed_window_close(id),
        }
    }

    fn handle_modal_escape(&mut self) -> Vec<Effect> {
        match &self.active_modal {
            None => Vec::new(),
            Some(ActiveModal::LocalIgnoreRecovery(_)) => {
                self.saved_recovery_modal = None;
                self.reduce_scan(scan::Message::SettleLocalIgnoreRecovery(None))
            }
            Some(ActiveModal::GameSetupIntake(state)) => {
                if !state.saving {
                    self.active_modal = None;
                }
                Vec::new()
            }
            Some(ActiveModal::DirtySettingsGuard { .. }) => {
                self.active_modal = None;
                self.settings_ws.cancel_dirty_leave();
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
        }
    }

    fn handle_confirm_decision_modal(&mut self) -> Vec<Effect> {
        let Some(ActiveModal::Decision { kind, .. }) = self.active_modal.take() else {
            return Vec::new();
        };
        match kind {
            DecisionKind::CancelActiveWorkAndExit => {
                self.shell.shutting_down = true;
                self.saved_recovery_modal = None;
                let outcome = self.scan.begin_shutdown_drain();
                self.apply_scan_outcome(outcome)
            }
            DecisionKind::DeleteReport { path } => {
                self.reduce_results(results::Message::ConfirmDelete(path))
            }
            DecisionKind::ApplyYamlDataUpdates { approval } => {
                let ctx = UpdatesContext {
                    classic_root: &self.classic_root,
                    update_check_enabled: self.settings.update_preferences().update_check(),
                    is_scan_or_recovery_active: self.scan.is_busy(),
                    shutting_down: self.shell.shutting_down,
                };
                let outcome = self.updates.confirm_yaml_apply(approval, ctx);
                self.apply_updates_outcome(outcome)
            }
            DecisionKind::RollbackYamlDataUpdate => {
                let ctx = UpdatesContext {
                    classic_root: &self.classic_root,
                    update_check_enabled: self.settings.update_preferences().update_check(),
                    is_scan_or_recovery_active: self.scan.is_busy(),
                    shutting_down: self.shell.shutting_down,
                };
                let outcome = self.updates.confirm_yaml_rollback(ctx);
                self.apply_updates_outcome(outcome)
            }
            DecisionKind::OverwriteBackup { backup_type } => {
                let ctx = BackupsContext {
                    classic_root: &self.classic_root,
                    settings: &self.settings,
                    is_game_files_scan_active: self.scan.is_game_files_scan_active(),
                    shutting_down: self.shell.shutting_down,
                };
                let outcome =
                    self.backups
                        .confirm_operation(BackupOperationKind::Create, backup_type, ctx);
                self.apply_backups_outcome(outcome)
            }
            DecisionKind::RestoreBackup { backup_type } => {
                let ctx = BackupsContext {
                    classic_root: &self.classic_root,
                    settings: &self.settings,
                    is_game_files_scan_active: self.scan.is_game_files_scan_active(),
                    shutting_down: self.shell.shutting_down,
                };
                let outcome =
                    self.backups
                        .confirm_operation(BackupOperationKind::Restore, backup_type, ctx);
                self.apply_backups_outcome(outcome)
            }
            DecisionKind::RemoveBackup { backup_type } => {
                let ctx = BackupsContext {
                    classic_root: &self.classic_root,
                    settings: &self.settings,
                    is_game_files_scan_active: self.scan.is_game_files_scan_active(),
                    shutting_down: self.shell.shutting_down,
                };
                let outcome =
                    self.backups
                        .confirm_operation(BackupOperationKind::Remove, backup_type, ctx);
                self.apply_backups_outcome(outcome)
            }
        }
    }

    fn proceed_window_close(&mut self, id: window::Id) -> Vec<Effect> {
        if self.is_scan_or_recovery_active() {
            if let Some(ActiveModal::LocalIgnoreRecovery(data)) = self.active_modal.take() {
                self.saved_recovery_modal = Some(data);
            }
            let body = self.scan.shutdown_confirmation_body().to_string();
            self.open_modal(ActiveModal::Decision {
                kind: DecisionKind::CancelActiveWorkAndExit,
                title: "Cancel active scan and exit?".to_string(),
                body,
                confirm_label: "Cancel Scan & Exit".to_string(),
                cancel_label: "Keep Running".to_string(),
            });
            return Vec::new();
        }
        self.shell.shutting_down = true;
        self.papyrus.stop_for_shutdown();
        self.collect_shutdown_geometry_effects(id)
    }

    fn finish_shutdown_now(&mut self) -> Vec<Effect> {
        self.papyrus.stop_for_shutdown();
        match self.shell.main_window_id {
            Some(id) => self.collect_shutdown_geometry_effects(id),
            None => vec![Effect::Exit],
        }
    }

    fn collect_shutdown_geometry_effects(&self, main_id: window::Id) -> Vec<Effect> {
        if let Some(papyrus_id) = self.papyrus.window_id() {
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
            .then_some(IcedMainWindowTransition::from(final_geom));
        let papyrus_window = self
            .papyrus
            .persistable_window_size(&self.settings)
            .map(|size| (size.width, size.height));
        let (results_zoom_percent, results_list_width_percent) =
            self.results.persistable_zoom_and_split(&self.settings);

        let transition = IcedStateTransition {
            main_window,
            papyrus_window,
            results_zoom_percent,
            results_list_width_percent,
        };
        if transition.has_changes() {
            vec![Effect::PersistIcedState {
                classic_root: self.classic_root.clone(),
                revision: self.settings.revision().clone(),
                transition,
            }]
        } else {
            vec![Effect::Exit]
        }
    }

    fn handle_startup_game_setup_intake_finished(
        &mut self,
        result: Result<classic_scangame_core::GameSetupIntakeResult, String>,
    ) -> Vec<Effect> {
        if self.shell.shutting_down
            || self.settings.commit_eligibility() == CommitEligibility::BlockedUntrusted
            || self.active_modal.is_some()
        {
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

fn non_empty_path(value: &str) -> Option<PathBuf> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

/// Pure function pointer for `iced::event::listen_with` translating window drag-and-drop,
/// focus/mouse hover-clearing, and keyboard events into `Message`s (modal gating happens
/// deterministically in [`App::reduce`]).
fn handle_window_and_input_event(
    event: Event,
    status: event::Status,
    window_id: window::Id,
) -> Option<Message> {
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
                return Some(Message::Results(results::Message::ShortcutFocusSearch));
            }
            (Key::Character("=" | "+"), _)
            | (_, Physical::Code(Code::Equal | Code::NumpadAdd | Code::NumpadEqual)) => {
                return Some(Message::Results(results::Message::ShortcutZoomIn));
            }
            (Key::Character("-" | "_"), _)
            | (_, Physical::Code(Code::Minus | Code::NumpadSubtract)) => {
                return Some(Message::Results(results::Message::ShortcutZoomOut));
            }
            (Key::Character("0"), _) | (_, Physical::Code(Code::Digit0 | Code::Numpad0)) => {
                return Some(Message::Results(results::Message::ShortcutZoomReset));
            }
            _ => {}
        }
    }

    match key.as_ref() {
        Key::Named(Named::Escape) => Some(Message::ModalEscapePressed),
        Key::Named(Named::F5) if !modifiers.command() && !modifiers.alt() && !modifiers.shift() => {
            Some(Message::Results(results::Message::ShortcutRefresh))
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
