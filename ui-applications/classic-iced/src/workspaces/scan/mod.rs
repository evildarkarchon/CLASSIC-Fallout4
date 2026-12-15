//! Deep vertical module for the `Scan` operational workbench.
//!
//! Owns all pure [`ScanState`], the four non-cloneable scan runtime handles
//! (`active_cancellation`, `pending_recovery`, `staged_recovery_settlement`,
//! `launch_diagnostics_buffer`), the pure [`ScanWorkspace::reduce`] state machine, ADR-0007
//! [`presentation`] rendering, [`view`] layout, and async [`workflow`] / [`game_files`] tasks.
//!
//! Never mutates sibling workspaces or global shell chrome directly; cross-workspace intents are
//! returned as [`ShellSignal`] values inside [`Outcome`].

use std::path::{Path, PathBuf};

use classic_scan_launch::{CrashLogScanIntent, CrashLogScanLaunchOverrides};
use classic_scan_presentation::{
    DisplayLine, DisplaySegment, DisplaySeverity, PendingRecoveryWithPrompt, ScanProgressTracker,
    render_event,
};
use classic_scanlog_core::scan_run::contract::{Cancellation, LocalIgnoreRecoveryDecision};
use classic_user_settings_core::{CommitEligibility, UserSettings};

use crate::shell::modals::{ActiveModal, LocalIgnoreRecoveryModalData, ScanSummaryData};
use crate::shell::signal::{SettingsUpdateSource, ShellSignal};

pub mod game_files;
pub mod presentation;
pub mod state;
pub mod view;
pub mod workflow;

pub use game_files::GameFilesScanOutcome;
pub use state::{
    ActiveScanKind, QueueNotice, ScanLocationField, ScanState, format_drop_acknowledgement,
};
pub use workflow::{CrashLogScanStreamEvent, CrashLogScanTerminal, OneShot};

/// Read-only context supplied by `App` into [`ScanWorkspace::reduce`].
#[derive(Debug, Clone, Copy)]
pub struct ScanContext<'a> {
    pub classic_root: &'a Path,
    pub settings: &'a UserSettings,
    pub yaml_update_in_flight: bool,
    pub backups_busy: bool,
    pub shutting_down: bool,
}

/// Scoped MVU messages owned by the `Scan` workspace.
#[derive(Debug, Clone)]
pub enum Message {
    // Quick actions & scan lifecycle controls
    OpenCrashLogsFolder,
    StartCrashLogScan,
    StartGameFilesScan,
    CancelActiveScan,
    OpenLatestScanSummary,
    OpenResultsFromSummary,

    // Scan Locations (`Staging Mods Folder` & `Custom Scan Folder`)
    StagingModsFolderChanged(String),
    StagingModsFolderSubmitted,
    BrowseStagingModsFolder,
    ClearStagingModsFolder,
    CustomScanFolderChanged(String),
    CustomScanFolderSubmitted,
    BrowseCustomScanFolder,
    ClearCustomScanFolder,
    LocationFolderPicked {
        field: ScanLocationField,
        path: Option<PathBuf>,
    },
    LocationPersisted {
        field: ScanLocationField,
        result: Result<Box<UserSettings>, String>,
    },

    // Targeted Crash Log Queue & drag-and-drop
    BrowseTargetedFiles,
    TargetedFilesPicked(Vec<PathBuf>),
    RemoveTargetedQueueItem(usize),
    ClearTargetedQueue,
    FileHovered,
    ClearHover,
    FileDropped(PathBuf),
    FlushDropAcknowledgement(u64),
    ClearQueueNotice(u64),

    // Crash Log Scan Run stream, Local Ignore Recovery, & Game Files scan
    CrashLogScanStream(CrashLogScanStreamEvent),
    SettleLocalIgnoreRecovery(Option<LocalIgnoreRecoveryDecision>),
    GameFilesScanFinished(Result<GameFilesScanOutcome, String>),
}

/// Pure side-effect intents emitted by [`ScanWorkspace::reduce`] and executed by
/// [`workflow::execute`].
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    PersistScanLocation {
        field: ScanLocationField,
        classic_root: PathBuf,
        base_settings: Box<UserSettings>,
        value: Option<String>,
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
    PickLocationFolder {
        field: ScanLocationField,
        title: String,
        initial_dir: Option<PathBuf>,
    },
    PickTargetedFiles {
        title: String,
        initial_dir: Option<PathBuf>,
    },
    ScheduleDropCoalesceFlush {
        generation: u64,
    },
    ScheduleQueueNoticeClear {
        generation: u64,
    },
}

/// Pure return bundle of [`ScanWorkspace::reduce`] and [`ScanWorkspace::begin_shutdown_drain`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    pub effects: Vec<Effect>,
    pub signals: Vec<ShellSignal>,
}

impl Outcome {
    /// Returns an empty [`Outcome`] with no effects or shell signals.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Returns an [`Outcome`] carrying one workspace [`Effect`].
    #[must_use]
    pub fn effect(effect: Effect) -> Self {
        Self {
            effects: vec![effect],
            signals: Vec::new(),
        }
    }

    /// Returns an [`Outcome`] carrying one [`ShellSignal`].
    #[must_use]
    pub fn signal(signal: ShellSignal) -> Self {
        Self {
            effects: Vec::new(),
            signals: vec![signal],
        }
    }
}

/// Stateful `Scan` workspace owning both pure presentation state ([`ScanState`]) and the four
/// non-cloneable ADR-0009 runtime scan handles.
pub struct ScanWorkspace {
    pub state: ScanState,

    // Non-cloneable runtime workflow handles kept out of pure presentation state (ADR-0009).
    active_cancellation: Option<Cancellation>,
    pending_recovery: Option<PendingRecoveryWithPrompt>,
    staged_recovery_settlement: Option<PendingRecoveryWithPrompt>,
    launch_diagnostics_buffer: Vec<DisplayLine>,
}

impl ScanWorkspace {
    /// Initializes `ScanWorkspace` from the opened [`UserSettings`].
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        Self {
            state: ScanState::from_settings(settings),
            active_cancellation: None,
            pending_recovery: None,
            staged_recovery_settlement: None,
            launch_diagnostics_buffer: Vec::new(),
        }
    }

    /// Returns whether any scan or `PendingRecovery` continuation is currently active.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.state.active_scan.is_busy() || self.pending_recovery.is_some()
    }

    /// Returns whether a single-use [`PendingRecoveryWithPrompt`] is currently awaiting a user
    /// decision.
    #[must_use]
    pub fn has_pending_recovery(&self) -> bool {
        self.pending_recovery.is_some()
    }

    /// Returns whether a synchronous `Game Files` scan is currently running.
    #[must_use]
    pub fn is_game_files_scan_active(&self) -> bool {
        matches!(self.state.active_scan, ActiveScanKind::GameFilesRunning)
    }

    /// Returns the active [`ActiveScanKind`] for shell chrome rendering.
    #[must_use]
    pub fn active_scan_kind(&self) -> ActiveScanKind {
        self.state.active_scan
    }

    /// Returns the active scan progress percentage (`0.0..=100.0`) when known.
    #[must_use]
    pub fn progress_percent(&self) -> Option<f32> {
        self.state.progress_percent
    }

    /// Returns the most recently retained terminal scan summary, if any.
    #[must_use]
    pub fn latest_scan_summary(&self) -> Option<&ScanSummaryData> {
        self.state.latest_scan_summary.as_ref()
    }

    /// Returns the report paths generated by the most recent scan, if any.
    #[must_use]
    pub fn latest_report_paths(&self) -> &[PathBuf] {
        &self.state.latest_report_paths
    }

    /// Returns the current `Custom Scan Folder` input value (used by `Results` discovery/watching).
    #[must_use]
    pub fn custom_scan_folder(&self) -> &str {
        &self.state.custom_scan_folder
    }

    /// Clears the drag-and-drop hover highlight flag.
    pub fn clear_hover(&mut self) {
        self.state.clear_hover();
    }

    /// Synchronizes `Staging Mods Folder` and `Custom Scan Folder` from freshly saved or reloaded
    /// [`UserSettings`].
    pub fn sync_locations_from_settings(&mut self, settings: &UserSettings) {
        self.state.sync_locations_from_settings(settings);
    }

    /// Returns the active [`Cancellation`] handle for workflow execution and cancellation tests.
    #[must_use]
    pub fn active_cancellation(&self) -> Option<&Cancellation> {
        self.active_cancellation.as_ref()
    }

    /// Stages a [`PendingRecoveryWithPrompt`] for single-use settlement execution.
    pub fn stage_recovery_settlement(&mut self, pending: PendingRecoveryWithPrompt) {
        self.staged_recovery_settlement = Some(pending);
    }

    /// Takes any staged [`PendingRecoveryWithPrompt`] queued for settlement (used by
    /// [`workflow::execute`] and workflow integration tests).
    pub fn take_staged_recovery_settlement(&mut self) -> Option<PendingRecoveryWithPrompt> {
        self.staged_recovery_settlement.take()
    }

    /// Returns the confirmation body copy describing how active scan work will drain on exit.
    #[must_use]
    pub fn shutdown_confirmation_body(&self) -> &'static str {
        match self.state.active_scan {
            ActiveScanKind::GameFilesRunning => {
                "A Game Files scan is currently running. Confirming will wait for the report write to finish cleanly before exiting."
            }
            ActiveScanKind::CrashLogRecoveryPending => {
                "A Crash Log Scan Run is paused awaiting a Local Ignore recovery decision. Confirming will cancel the scan without modifying Local Ignore and exit."
            }
            _ => "A scan is currently running. Confirming will cancel it cleanly before exiting.",
        }
    }

    /// Initiates graceful cancellation / drain of any active scan or paused recovery during
    /// application shutdown.
    ///
    /// Emits [`ShellSignal::ActiveWorkDrained`] immediately when no active work remains.
    pub fn begin_shutdown_drain(&mut self) -> Outcome {
        match self.state.active_scan {
            ActiveScanKind::CrashLogRunning { .. } => {
                if let Some(cancel) = &self.active_cancellation {
                    cancel.cancel();
                }
                self.state.active_scan = ActiveScanKind::CrashLogRunning { cancelling: true };
                Outcome::signal(ShellSignal::SetBottomStatus(
                    "Cancelling scan before exiting…".to_string(),
                ))
            }
            ActiveScanKind::CrashLogSettling { .. } => {
                if let Some(cancel) = &self.active_cancellation {
                    cancel.cancel();
                }
                self.state.active_scan = ActiveScanKind::CrashLogSettling { cancelling: true };
                Outcome::signal(ShellSignal::SetBottomStatus(
                    "Cancelling scan before exiting…".to_string(),
                ))
            }
            ActiveScanKind::CrashLogRecoveryPending => {
                if let Some(pending) = self.pending_recovery.take() {
                    self.active_cancellation = Some(pending.recovery().cancellation().clone());
                    self.stage_recovery_settlement(pending);
                    self.state.active_scan = ActiveScanKind::CrashLogSettling { cancelling: true };
                    Outcome {
                        effects: vec![Effect::SettleLocalIgnoreRecovery { decision: None }],
                        signals: vec![ShellSignal::SetBottomStatus(
                            "Cancelling paused scan before exiting…".to_string(),
                        )],
                    }
                } else {
                    self.state.active_scan = ActiveScanKind::Idle;
                    Outcome::signal(ShellSignal::ActiveWorkDrained)
                }
            }
            ActiveScanKind::GameFilesRunning => {
                // Never abort synchronous Game Files spawn_blocking mid-write; wait for clean completion.
                Outcome::signal(ShellSignal::SetBottomStatus(
                    "Waiting for Game Files report to finish before exiting…".to_string(),
                ))
            }
            ActiveScanKind::Idle => Outcome::signal(ShellSignal::ActiveWorkDrained),
        }
    }

    /// Pure state transition function for all `Scan` workspace interactions and workflow events.
    pub fn reduce(&mut self, msg: Message, ctx: ScanContext<'_>) -> Outcome {
        match msg {
            Message::OpenCrashLogsFolder => {
                Outcome::signal(ShellSignal::OpenPath(ctx.classic_root.join("Crash Logs")))
            }

            // ------------------------------------------------------------------
            // Scan Locations (`Staging Mods Folder` & `Custom Scan Folder`)
            // ------------------------------------------------------------------
            Message::StagingModsFolderChanged(value) => {
                self.state.staging_mods_folder = value;
                self.state.staging_mods_error = None;
                Outcome::empty()
            }
            Message::StagingModsFolderSubmitted => self.apply_staging_mods_folder_edit(ctx),
            Message::BrowseStagingModsFolder => Outcome::effect(Effect::PickLocationFolder {
                field: ScanLocationField::StagingModsFolder,
                title: "Select Staging Mods Folder".to_string(),
                initial_dir: non_empty_path(&self.state.staging_mods_folder),
            }),
            Message::ClearStagingModsFolder => {
                self.state.staging_mods_folder.clear();
                self.state.staging_mods_error = None;
                self.apply_staging_mods_folder_edit(ctx)
            }

            Message::CustomScanFolderChanged(value) => {
                self.state.custom_scan_folder = value;
                // Clear validation error softly while typing without wiping input.
                self.state.custom_scan_error = None;
                Outcome::empty()
            }
            Message::CustomScanFolderSubmitted => self.validate_and_apply_custom_scan_folder(ctx),
            Message::BrowseCustomScanFolder => Outcome::effect(Effect::PickLocationFolder {
                field: ScanLocationField::CustomScanFolder,
                title: "Select Custom Scan Folder".to_string(),
                initial_dir: non_empty_path(&self.state.custom_scan_folder),
            }),
            Message::ClearCustomScanFolder => {
                self.state.custom_scan_folder.clear();
                self.state.custom_scan_error = None;
                self.validate_and_apply_custom_scan_folder(ctx)
            }

            Message::LocationFolderPicked {
                field,
                path: Some(path),
            } => match field {
                ScanLocationField::StagingModsFolder => {
                    self.state.staging_mods_folder = path.display().to_string();
                    self.state.staging_mods_error = None;
                    self.apply_staging_mods_folder_edit(ctx)
                }
                ScanLocationField::CustomScanFolder => {
                    self.state.custom_scan_folder = path.display().to_string();
                    self.validate_and_apply_custom_scan_folder(ctx)
                }
            },
            Message::LocationFolderPicked { path: None, .. } => Outcome::empty(),

            Message::LocationPersisted { field, result } => match result {
                Ok(reopened) => {
                    let mut signals = vec![ShellSignal::UserSettingsUpdated {
                        settings: reopened,
                        source: SettingsUpdateSource::ScanLocation,
                    }];
                    match field {
                        ScanLocationField::StagingModsFolder => {
                            self.state.staging_mods_session_only = false;
                            self.state.staging_mods_error = None;
                        }
                        ScanLocationField::CustomScanFolder => {
                            self.state.custom_scan_session_only = false;
                            self.state.custom_scan_error = None;
                            signals.push(ShellSignal::DiscoverReports);
                        }
                    }
                    Outcome {
                        effects: Vec::new(),
                        signals,
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to persist Scan Location setting");
                    match field {
                        ScanLocationField::StagingModsFolder => {
                            self.state.staging_mods_error = Some(err);
                        }
                        ScanLocationField::CustomScanFolder => {
                            self.state.custom_scan_error = Some(err);
                        }
                    }
                    Outcome::empty()
                }
            },

            // ------------------------------------------------------------------
            // Targeted Crash Log Queue & drag-and-drop
            // ------------------------------------------------------------------
            Message::BrowseTargetedFiles => {
                let initial = non_empty_path(&self.state.custom_scan_folder)
                    .or_else(|| Some(ctx.classic_root.join("Crash Logs")));
                Outcome::effect(Effect::PickTargetedFiles {
                    title: "Add Targeted Crash Logs".to_string(),
                    initial_dir: initial,
                })
            }
            Message::TargetedFilesPicked(paths) => {
                if paths.is_empty() || self.is_busy() {
                    return Outcome::empty();
                }
                let (added, duplicates) = self.state.enqueue_targeted_paths(paths);
                if added == 0 && duplicates == 0 {
                    return Outcome::empty();
                }
                let msg = format_drop_acknowledgement(added, duplicates);
                let generation = self.state.set_queue_notice(msg, false);
                Outcome::effect(Effect::ScheduleQueueNoticeClear { generation })
            }
            Message::RemoveTargetedQueueItem(index) => {
                if !self.is_busy() {
                    self.state.remove_targeted_item(index);
                }
                Outcome::empty()
            }
            Message::ClearTargetedQueue => {
                if !self.is_busy() {
                    self.state.clear_targeted_queue();
                }
                Outcome::empty()
            }
            Message::FileHovered => {
                if !self.is_busy() && !ctx.shutting_down {
                    self.state.is_file_hovered = true;
                }
                Outcome::empty()
            }
            Message::ClearHover => {
                self.state.clear_hover();
                Outcome::empty()
            }
            Message::FileDropped(path) => {
                self.state.clear_hover();
                if self.is_busy() || ctx.shutting_down {
                    return Outcome::empty();
                }
                let generation = self.state.record_dropped_path(path);
                Outcome::effect(Effect::ScheduleDropCoalesceFlush { generation })
            }
            Message::FlushDropAcknowledgement(generation) => {
                if let Some(notice_gen) = self.state.flush_drop_burst(generation) {
                    return Outcome::effect(Effect::ScheduleQueueNoticeClear {
                        generation: notice_gen,
                    });
                }
                Outcome::empty()
            }
            Message::ClearQueueNotice(generation) => {
                self.state.clear_queue_notice_if_current(generation);
                Outcome::empty()
            }

            // ------------------------------------------------------------------
            // Crash Log Scan Run, PendingRecovery & Game Files scan workflows
            // ------------------------------------------------------------------
            Message::StartCrashLogScan => self.start_crash_log_scan(ctx),
            Message::StartGameFilesScan => self.start_game_files_scan(ctx),
            Message::CancelActiveScan => self.cancel_active_scan(),
            Message::OpenLatestScanSummary => {
                if let Some(summary) = self.state.latest_scan_summary.clone() {
                    Outcome::signal(ShellSignal::OpenModal(ActiveModal::ScanSummary(summary)))
                } else {
                    Outcome::empty()
                }
            }
            Message::OpenResultsFromSummary => {
                self.state.clear_hover();
                Outcome {
                    effects: Vec::new(),
                    signals: vec![
                        ShellSignal::CloseModal,
                        ShellSignal::OpenResultsForReports(self.state.latest_report_paths.clone()),
                    ],
                }
            }
            Message::CrashLogScanStream(stream_event) => {
                self.handle_scan_stream_event(stream_event, ctx)
            }
            Message::SettleLocalIgnoreRecovery(decision) => {
                self.settle_local_ignore_recovery(decision)
            }
            Message::GameFilesScanFinished(result) => {
                self.handle_game_files_scan_finished(result, ctx)
            }
        }
    }

    // -------------------------------------------------------------------------
    // Internal pure reducer helpers
    // -------------------------------------------------------------------------

    fn apply_staging_mods_folder_edit(&mut self, ctx: ScanContext<'_>) -> Outcome {
        let value = trimmed_non_empty(&self.state.staging_mods_folder);
        if ctx.settings.commit_eligibility() == CommitEligibility::Eligible {
            self.state.staging_mods_session_only = false;
            if value.as_deref() != ctx.settings.game_setup_settings().mods_root() {
                return Outcome::effect(Effect::PersistScanLocation {
                    field: ScanLocationField::StagingModsFolder,
                    classic_root: ctx.classic_root.to_path_buf(),
                    base_settings: Box::new(ctx.settings.clone()),
                    value,
                });
            }
        } else {
            self.state.staging_mods_session_only = true;
        }
        Outcome::empty()
    }

    fn validate_and_apply_custom_scan_folder(&mut self, ctx: ScanContext<'_>) -> Outcome {
        let valid_opt = match self.state.validate_custom_scan(ctx.classic_root) {
            Ok(opt) => opt,
            Err(_) => return Outcome::empty(),
        };
        let value = valid_opt.map(|p| p.display().to_string());
        if ctx.settings.commit_eligibility() == CommitEligibility::Eligible {
            self.state.custom_scan_session_only = false;
            if value.as_deref() != ctx.settings.crash_log_scan_settings().custom_scan_input() {
                return Outcome::effect(Effect::PersistScanLocation {
                    field: ScanLocationField::CustomScanFolder,
                    classic_root: ctx.classic_root.to_path_buf(),
                    base_settings: Box::new(ctx.settings.clone()),
                    value,
                });
            }
        } else {
            self.state.custom_scan_session_only = true;
        }
        Outcome::empty()
    }

    fn start_crash_log_scan(&mut self, ctx: ScanContext<'_>) -> Outcome {
        if ctx.yaml_update_in_flight {
            return Outcome::signal(ShellSignal::RecordYamlLockNotice(
                "Cannot start a scan while a YAML Data update is in progress.".to_string(),
            ));
        }
        if self.is_busy() || ctx.shutting_down {
            return Outcome::empty();
        }

        let mut effects = Vec::new();
        let (intent, overrides) = if self.state.is_targeted_mode() {
            // Targeted scans ignore Custom Scan Folder even if its input is currently invalid.
            (
                CrashLogScanIntent::Targeted(self.state.targeted_queue.clone()),
                CrashLogScanLaunchOverrides::new(),
            )
        } else {
            let valid_opt = match self.state.validate_custom_scan(ctx.classic_root) {
                Ok(opt) => opt,
                Err(_) => return Outcome::empty(),
            };

            let mut overrides = CrashLogScanLaunchOverrides::new();
            let valid_str = valid_opt.as_ref().map(|p| p.display().to_string());
            let saved_custom = ctx.settings.crash_log_scan_settings().custom_scan_input();

            if let Some(path) = valid_opt {
                overrides = overrides.with_scan_path(path);
            } else if saved_custom.is_some() {
                overrides = overrides.with_no_scan_path();
            }

            if valid_str.as_deref() != saved_custom {
                if ctx.settings.commit_eligibility() == CommitEligibility::Eligible {
                    self.state.custom_scan_session_only = false;
                    effects.push(Effect::PersistScanLocation {
                        field: ScanLocationField::CustomScanFolder,
                        classic_root: ctx.classic_root.to_path_buf(),
                        base_settings: Box::new(ctx.settings.clone()),
                        value: valid_str,
                    });
                } else {
                    self.state.custom_scan_session_only = true;
                }
            }

            (CrashLogScanIntent::Standard, overrides)
        };

        // Also persist an edited Staging Mods Folder if Eligible and modified without pressing
        // Enter (avoiding concurrent revision-conflict commits when CustomScanFolder already
        // queued a commit).
        let staging_val = trimmed_non_empty(&self.state.staging_mods_folder);
        if staging_val.as_deref() != ctx.settings.game_setup_settings().mods_root() {
            if ctx.settings.commit_eligibility() == CommitEligibility::Eligible {
                self.state.staging_mods_session_only = false;
                if effects.is_empty() {
                    effects.push(Effect::PersistScanLocation {
                        field: ScanLocationField::StagingModsFolder,
                        classic_root: ctx.classic_root.to_path_buf(),
                        base_settings: Box::new(ctx.settings.clone()),
                        value: staging_val,
                    });
                }
            } else {
                self.state.staging_mods_session_only = true;
            }
        }

        self.state.clear_hover();
        self.state.queue_notice = None;
        self.state.progress_tracker = ScanProgressTracker::new();
        self.state.progress_percent = None;
        self.launch_diagnostics_buffer.clear();
        self.active_cancellation = Some(Cancellation::new());
        self.state.active_scan = ActiveScanKind::CrashLogRunning { cancelling: false };

        effects.push(Effect::RunCrashLogScan {
            classic_root: ctx.classic_root.to_path_buf(),
            intent,
            overrides,
        });

        Outcome {
            effects,
            signals: vec![ShellSignal::SetBottomStatus(
                "Starting Crash Log Scan Run…".to_string(),
            )],
        }
    }

    fn start_game_files_scan(&mut self, ctx: ScanContext<'_>) -> Outcome {
        if ctx.yaml_update_in_flight {
            return Outcome::signal(ShellSignal::RecordYamlLockNotice(
                "Cannot start a scan while a YAML Data update is in progress.".to_string(),
            ));
        }
        if ctx.backups_busy {
            return Outcome::signal(ShellSignal::SetBottomStatus(
                "Cannot start a Game Files scan while a backup operation is in progress."
                    .to_string(),
            ));
        }
        if self.is_busy() || ctx.shutting_down {
            return Outcome::empty();
        }

        self.state.clear_hover();
        self.state.progress_percent = None;
        self.state.active_scan = ActiveScanKind::GameFilesRunning;

        Outcome {
            effects: vec![Effect::RunGameFilesScan {
                classic_root: ctx.classic_root.to_path_buf(),
            }],
            signals: vec![ShellSignal::SetBottomStatus(
                "Running Game Files scan…".to_string(),
            )],
        }
    }

    fn cancel_active_scan(&mut self) -> Outcome {
        match self.state.active_scan {
            ActiveScanKind::CrashLogRunning { cancelling: false } => {
                if let Some(cancel) = &self.active_cancellation {
                    cancel.cancel();
                }
                self.state.active_scan = ActiveScanKind::CrashLogRunning { cancelling: true };
                Outcome::signal(ShellSignal::SetBottomStatus("Cancelling scan…".to_string()))
            }
            ActiveScanKind::CrashLogSettling { cancelling: false } => {
                if let Some(cancel) = &self.active_cancellation {
                    cancel.cancel();
                }
                self.state.active_scan = ActiveScanKind::CrashLogSettling { cancelling: true };
                Outcome::signal(ShellSignal::SetBottomStatus("Cancelling scan…".to_string()))
            }
            _ => Outcome::empty(),
        }
    }

    fn handle_scan_stream_event(
        &mut self,
        stream_event: CrashLogScanStreamEvent,
        ctx: ScanContext<'_>,
    ) -> Outcome {
        match stream_event {
            CrashLogScanStreamEvent::LaunchDiagnostics(lines) => {
                self.launch_diagnostics_buffer.extend(lines);
                Outcome::empty()
            }
            CrashLogScanStreamEvent::LaunchFailed(err) => {
                self.active_cancellation = None;
                self.pending_recovery = None;
                self.state.active_scan = ActiveScanKind::Idle;
                self.state.progress_percent = None;

                let mut signals = vec![ShellSignal::SetBottomStatus(err.clone())];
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
                self.state.latest_scan_summary = Some(summary.clone());

                if ctx.shutting_down {
                    signals.push(ShellSignal::ActiveWorkDrained);
                } else {
                    signals.push(ShellSignal::OpenModal(ActiveModal::ScanSummary(summary)));
                }
                Outcome {
                    effects: Vec::new(),
                    signals,
                }
            }
            CrashLogScanStreamEvent::Event(boxed_event) => {
                let percent = self.state.progress_tracker.observe(&boxed_event);
                if self.state.progress_tracker.total_logs() > 0 {
                    self.state.progress_percent = Some(percent as f32);
                }
                let rendered = render_event(&boxed_event);
                if !self.state.active_scan.is_cancelling() && !ctx.shutting_down {
                    let status = presentation::format_event_status(&rendered);
                    if !status.is_empty() {
                        return Outcome::signal(ShellSignal::SetBottomStatus(status));
                    }
                }
                Outcome::empty()
            }
            CrashLogScanStreamEvent::RecoveryRequired {
                pending,
                run_message,
            } => {
                let Some(pending) = pending.take() else {
                    return Outcome::empty();
                };

                // Contract rule: if cancellation was already requested (or we are draining to
                // exit), auto-settle immediately with `None` without opening the recovery modal.
                if pending.cancellation_requested() || ctx.shutting_down {
                    self.active_cancellation = Some(pending.recovery().cancellation().clone());
                    self.stage_recovery_settlement(pending);
                    self.state.active_scan = ActiveScanKind::CrashLogSettling { cancelling: true };
                    return Outcome::effect(Effect::SettleLocalIgnoreRecovery { decision: None });
                }

                self.active_cancellation = Some(pending.recovery().cancellation().clone());
                let prompt = pending.prompt().clone();
                let status_line = run_message
                    .clone()
                    .unwrap_or_else(|| presentation::format_headline(&prompt.lines));
                self.pending_recovery = Some(pending);
                self.state.active_scan = ActiveScanKind::CrashLogRecoveryPending;

                let mut signals = Vec::new();
                if !status_line.is_empty() {
                    signals.push(ShellSignal::SetBottomStatus(status_line));
                }
                signals.push(ShellSignal::OpenModal(ActiveModal::LocalIgnoreRecovery(
                    LocalIgnoreRecoveryModalData {
                        prompt,
                        run_message,
                    },
                )));
                Outcome {
                    effects: Vec::new(),
                    signals,
                }
            }
            CrashLogScanStreamEvent::Completed(terminal) => {
                self.active_cancellation = None;
                self.pending_recovery = None;
                self.state.active_scan = ActiveScanKind::Idle;
                self.state.progress_percent = None;

                let mut all_lines = std::mem::take(&mut self.launch_diagnostics_buffer);
                all_lines.extend(terminal.lines);

                let headline = presentation::format_headline(&all_lines);
                let has_reports = !terminal.report_paths.is_empty();
                if has_reports {
                    self.state.latest_report_paths = terminal.report_paths.clone();
                }

                let summary = ScanSummaryData {
                    title: "Scan Summary".to_string(),
                    headline: headline.clone(),
                    lines: all_lines,
                    has_reports,
                    report_paths: terminal.report_paths,
                };
                self.state.latest_scan_summary = Some(summary.clone());

                let mut signals = Vec::new();
                if !headline.is_empty() {
                    signals.push(ShellSignal::SetBottomStatus(headline));
                }

                if ctx.shutting_down {
                    signals.push(ShellSignal::ActiveWorkDrained);
                    return Outcome {
                        effects: Vec::new(),
                        signals,
                    };
                }

                let auto_switch = terminal.is_clean_completed
                    && ctx
                        .settings
                        .frontend_state()
                        .preferences()
                        .auto_switch_after_scan();

                if has_reports {
                    signals.push(ShellSignal::ReportsProduced {
                        paths: summary.report_paths.clone(),
                        auto_select: auto_switch,
                    });
                }

                if auto_switch {
                    signals.push(ShellSignal::AutoSwitchAfterScan);
                    if has_reports {
                        signals.push(ShellSignal::DiscoverReports);
                    }
                } else {
                    signals.push(ShellSignal::OpenModal(ActiveModal::ScanSummary(summary)));
                    if has_reports {
                        signals.push(ShellSignal::DiscoverReports);
                    }
                }

                Outcome {
                    effects: Vec::new(),
                    signals,
                }
            }
            CrashLogScanStreamEvent::Failed { lines } => {
                self.active_cancellation = None;
                self.pending_recovery = None;
                self.state.active_scan = ActiveScanKind::Idle;
                self.state.progress_percent = None;

                let mut all_lines = std::mem::take(&mut self.launch_diagnostics_buffer);
                all_lines.extend(lines);
                let headline = presentation::format_headline(&all_lines);

                let summary = ScanSummaryData {
                    title: "Scan Summary".to_string(),
                    headline: headline.clone(),
                    lines: all_lines,
                    has_reports: false,
                    report_paths: Vec::new(),
                };
                self.state.latest_scan_summary = Some(summary.clone());

                let mut signals = Vec::new();
                if !headline.is_empty() {
                    signals.push(ShellSignal::SetBottomStatus(headline));
                }

                if ctx.shutting_down {
                    signals.push(ShellSignal::ActiveWorkDrained);
                } else {
                    signals.push(ShellSignal::OpenModal(ActiveModal::ScanSummary(summary)));
                }
                Outcome {
                    effects: Vec::new(),
                    signals,
                }
            }
        }
    }

    fn settle_local_ignore_recovery(
        &mut self,
        decision: Option<LocalIgnoreRecoveryDecision>,
    ) -> Outcome {
        // Fail closed if the caller somehow dispatched an unavailable decision.
        if let Some(chosen) = decision
            && let Some(pending) = self.pending_recovery.as_ref()
            && !pending
                .prompt()
                .decisions
                .iter()
                .any(|d| d.decision == chosen && d.available)
        {
            return Outcome::empty();
        }

        // Single-use `.take()` guarantees the continuation can never be settled twice.
        let Some(pending) = self.pending_recovery.take() else {
            return Outcome::empty();
        };

        self.active_cancellation = Some(pending.recovery().cancellation().clone());

        let cancelling = decision.is_none();
        let status = if cancelling {
            "Cancelling scan…".to_string()
        } else {
            presentation::format_headline(&[pending.resuming_line()])
        };

        self.stage_recovery_settlement(pending);
        self.state.active_scan = ActiveScanKind::CrashLogSettling { cancelling };

        Outcome {
            effects: vec![Effect::SettleLocalIgnoreRecovery { decision }],
            signals: vec![
                ShellSignal::CloseModal,
                ShellSignal::SetBottomStatus(status),
            ],
        }
    }

    fn handle_game_files_scan_finished(
        &mut self,
        result: Result<GameFilesScanOutcome, String>,
        ctx: ScanContext<'_>,
    ) -> Outcome {
        self.state.active_scan = ActiveScanKind::Idle;
        self.state.progress_percent = None;

        if ctx.shutting_down {
            return Outcome::signal(ShellSignal::ActiveWorkDrained);
        }

        match result {
            Ok(outcome) => {
                self.state.latest_report_paths = vec![outcome.report.path.clone()];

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
                    report_paths: vec![outcome.report.path.clone()],
                };
                self.state.latest_scan_summary = Some(summary.clone());

                let auto_switch = !outcome.report.requires_attention
                    && ctx
                        .settings
                        .frontend_state()
                        .preferences()
                        .auto_switch_after_scan();

                let mut signals = vec![
                    ShellSignal::SetBottomStatus(headline),
                    ShellSignal::ReportsProduced {
                        paths: vec![outcome.report.path],
                        auto_select: auto_switch,
                    },
                ];

                if auto_switch {
                    signals.push(ShellSignal::AutoSwitchAfterScan);
                } else {
                    signals.push(ShellSignal::OpenModal(ActiveModal::ScanSummary(summary)));
                }
                signals.push(ShellSignal::DiscoverReports);

                Outcome {
                    effects: Vec::new(),
                    signals,
                }
            }
            Err(err) => {
                let summary = ScanSummaryData {
                    title: "Game Files Scan Summary".to_string(),
                    headline: err.clone(),
                    lines: vec![DisplayLine {
                        severity: DisplaySeverity::Failure,
                        segments: vec![DisplaySegment::Emphasis(err.clone())],
                    }],
                    has_reports: false,
                    report_paths: Vec::new(),
                };
                self.state.latest_scan_summary = Some(summary.clone());

                Outcome {
                    effects: Vec::new(),
                    signals: vec![
                        ShellSignal::SetBottomStatus(err),
                        ShellSignal::OpenModal(ActiveModal::ScanSummary(summary)),
                    ],
                }
            }
        }
    }
}

fn trimmed_non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn non_empty_path(value: &str) -> Option<PathBuf> {
    trimmed_non_empty(value).map(PathBuf::from)
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
