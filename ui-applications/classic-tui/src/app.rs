use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use classic_config_core::load_help_popup_main_with_bundled_dir;
use classic_resource_core::BackupType;
use classic_scan_launch::{
    CrashLogScanIntent, CrashLogScanLaunchError, CrashLogScanLaunchOverrides,
    CrashLogScanLaunchRequest, prepare_launch,
};
use classic_scan_presentation::{
    DisplaySeverity, PendingRecoveryWithPrompt, ScanProgressTracker, take_pending_recovery,
};
use classic_scangame_core::{
    GameSetupIntake, WrittenGameSetupReport, resolve_xse_log_for_scan, write_game_setup_report,
};
use classic_scanlog_core::scan_run::contract::{
    self as scan_run_contract, Cancellation, Event as ScanRunEvent, InfrastructureError,
    LocalIgnoreRecoveryDecision, ObserverDeliveryFailure, ObserverFailurePolicy, ResumeError,
    RunResult, SettledRunResult,
};
use classic_scanlog_core::validate_custom_scan_folder;
use classic_shared_core::get_runtime;
use classic_update_core::{AppNotificationDisplayContent, NotificationStatus};
use classic_user_settings_core::{
    AutomaticBootstrapOutcome, AutomaticMigrationOutcome, CommitEligibility,
    FrontendStateTransition, LegacyTuiStateImportOutcome, TuiRememberedStateTransition,
    UserSettings, UserSettingsFrontendTransitionOutcome, UserSettingsUpdate,
    UserSettingsUpdateCommitOutcome, import_legacy_tui_state, prepare_interactive_startup,
};
use classic_web_core::CURATED_ARTICLES;
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::layout::Rect;
use tokio::sync::mpsc;

mod backup_workflow;
mod results_workflow;
mod update_workflow;

use crate::results_markdown::MarkdownLink;
use crate::scan_run::{
    LocalIgnoreRecoveryPrompt, PresentedLine, describe_local_ignore_recovery, format_error,
    format_event, format_launch_diagnostics, format_result, format_resume_error,
    format_status_line, join_presented,
};
use crate::state::{
    InstallationRootNotFound, legacy_tui_state_file_path, locate_installation_root,
};
use crate::tabs::articles_tab::ArticlesClickAreas;
use crate::tabs::backup_tab::BackupClickAreas;
use crate::tabs::main_tab::{MainClickAreas, MainFocus};
use crate::tabs::results_tab::ResultsClickAreas;
use crate::widgets::path_input::PathValidationState;

const STATUS_CLEAR_SECONDS: u64 = 5;
pub const BACKUP_TYPES: [BackupType; 4] = [
    BackupType::XSE,
    BackupType::ReShade,
    BackupType::Vulkan,
    BackupType::ENB,
];

/// Builds the observer that forwards Crash Log Scan Run events to the App's message channel.
///
/// A closed channel means the App that would present the events is gone. That is reported to Rust
/// as an observer delivery failure, and the `ObserverFailurePolicy::CancelRun` every caller passes
/// lets Rust decide what it does to the run: Rust cancels, stops delivering, and abandons any
/// Local Ignore recovery the run would otherwise pause on. The TUI keeps no delivery-failure state
/// of its own, and with the App gone there is no one left to show the reported failure to.
fn forward_scan_run_events(
    tx: mpsc::UnboundedSender<AsyncMessage>,
) -> impl FnMut(ScanRunEvent) -> Result<(), ObserverDeliveryFailure> + Send {
    move |event| {
        tx.send(AsyncMessage::ScanEvent(event))
            .map_err(|_| ObserverDeliveryFailure::new("the TUI progress channel is closed"))
    }
}

/// Settles a paused run whose result could not reach the App, so its recovery is not left dangling.
///
/// The App's channel closed between the run's last event and its result, so nothing will ever
/// answer the question. Settling with no decision is the contract's one abandonment operation: the
/// run ends cancelled after discovery with no filesystem work, instead of its pending recovery
/// being dropped unsettled. Any other undelivered outcome needs nothing further.
async fn settle_undelivered_pause(message: AsyncMessage) {
    let AsyncMessage::ScanFinished(outcome) = message else {
        return;
    };
    let Ok(mut result) = *outcome else {
        return;
    };
    if let Some(recovery) = take_pending_recovery(&mut result) {
        // There is no App left to report the settled outcome to, so it is deliberately discarded.
        let _ = recovery
            .settle(None, None, ObserverFailurePolicy::CancelRun)
            .await;
    }
}

/// Returns whether a run finished normally with at least one Crash Log to show for it.
///
/// The Results tab is worth switching to only when there is something in it, so a completed run
/// that discovered nothing does not pull the user away from what they were doing.
fn completed_with_scanned_logs(result: &RunResult) -> bool {
    result.status == classic_scanlog_core::CrashLogScanRunStatus::Completed && result.total > 0
}

fn open_url_default(url: &str) -> Result<(), String> {
    open::that(url).map_err(|error| error.to_string())
}

fn open_url_noop(_url: &str) -> Result<(), String> {
    Ok(())
}

fn open_folder_default(path: &Path) -> Result<(), String> {
    open::that(path).map_err(|error| error.to_string())
}

fn open_folder_noop(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn write_clipboard_default(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    clipboard
        .set_text(text.to_string())
        .map_err(|error| error.to_string())
}

fn write_clipboard_noop(_text: &str) -> Result<(), String> {
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabIndex {
    MainOptions = 0,
    FileBackup = 1,
    Articles = 2,
    Results = 3,
}

impl TabIndex {
    pub const NAMES: [&'static str; 4] = ["Main Options", "File Backup", "Articles", "Results"];

    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::FileBackup,
            2 => Self::Articles,
            3 => Self::Results,
            _ => Self::MainOptions,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Overlay {
    About,
    Help,
    Settings,
    ScanSummary,
    ConfirmRemoveBackup(BackupType),
    ConfirmDeleteReport(String),
    /// A Crash Log Scan Run paused for an explicit Local Ignore recovery decision.
    ///
    /// This variant is intentionally payload-free. `Overlay` is cloned on every key press, so the
    /// non-cloneable pending recovery lives in [`App::pending_local_ignore_recovery`] instead.
    LocalIgnoreRecovery,
}

/// Non-cloneable owner of one Crash Log Scan Run paused on Local Ignore recovery.
///
/// The pending recovery Rust handed back with the paused run (its single-use continuation, the
/// run's own cancellation control, and its rendered prompt) lives here and is never embedded in
/// `Overlay` or any other cloneable or serializable presentation state. Answering moves the whole
/// value out, which is what makes it single-use at the TUI seam as well as inside Rust.
pub struct PendingLocalIgnoreRecovery {
    /// The pending recovery, settled exactly once with the user's decision or with none.
    recovery: PendingRecoveryWithPrompt,
    /// Cloneable facts the overlay renders while awaiting a decision.
    prompt: LocalIgnoreRecoveryPrompt,
}

/// Retained outcome of the most recent Crash Log Scan Run, including a settled run.
#[derive(Debug)]
pub enum LastScanRun {
    /// One Crash Log Scan Run result, whether terminal or paused for a recovery decision.
    ///
    /// Boxed because `RunResult` dwarfs the two typed failure variants.
    Run(Box<RunResult>),
    /// A run-wide typed infrastructure failure.
    Failed(InfrastructureError),
    /// A typed failure raised while settling a Local Ignore pending recovery.
    RecoveryFailed(ResumeError),
}

#[derive(Default)]
pub struct ClickAreas {
    pub tab_areas: Vec<(TabIndex, Rect)>,
    pub main: MainClickAreas,
    pub backup: BackupClickAreas,
    pub articles: ArticlesClickAreas,
    pub results: ResultsClickAreas,
}

#[derive(Clone)]
pub struct ReportEntry {
    pub filename: String,
    pub path: PathBuf,
    pub timestamp: String,
    pub size_label: String,
    pub size_bytes: u64,
    pub modified: Option<SystemTime>,
    pub modified_unix_ms: u128,
}

impl ReportEntry {
    pub fn new(filename: String, path: PathBuf, timestamp: String, size_label: String) -> Self {
        Self {
            filename,
            path,
            timestamp,
            size_label,
            size_bytes: 0,
            modified: None,
            modified_unix_ms: 0,
        }
    }

    #[cfg(test)]
    pub fn new_for_test(filename: &str) -> Self {
        Self {
            filename: filename.to_string(),
            path: PathBuf::from(filename),
            timestamp: String::new(),
            size_label: "1.0 KB".to_string(),
            size_bytes: 0,
            modified: None,
            modified_unix_ms: 0,
        }
    }
}

pub struct ResultsState {
    pub reports: Vec<ReportEntry>,
    pub filtered_indices: Vec<usize>,
    pub search_query: String,
    pub sort_ascending: bool,
    pub selected_filtered: Option<usize>,
    pub selected_report_content: String,
    pub selected_report_path: Option<PathBuf>,
    pub rendered_lines: Vec<ratatui::text::Line<'static>>,
    pub rendered_links: Vec<MarkdownLink>,
    pub active_link_index: Option<usize>,
    pub scroll_offset: usize,
    pub viewport_height: usize,
    pub total_lines: usize,
    pub focus: ResultsFocus,
    pub list_panel_width: u16,
    pub has_results: bool,
    pub last_poll_at: Option<Instant>,
    pub last_snapshot_hash: u64,
}

impl Default for ResultsState {
    fn default() -> Self {
        Self {
            reports: Vec::new(),
            filtered_indices: Vec::new(),
            search_query: String::new(),
            sort_ascending: false,
            selected_filtered: None,
            selected_report_content: String::new(),
            selected_report_path: None,
            rendered_lines: Vec::new(),
            rendered_links: Vec::new(),
            active_link_index: None,
            scroll_offset: 0,
            viewport_height: 0,
            total_lines: 0,
            focus: ResultsFocus::List,
            list_panel_width: 30,
            has_results: false,
            last_poll_at: None,
            last_snapshot_hash: 0,
        }
    }
}

#[derive(Default)]
pub struct InputState {
    pub value: String,
    pub cursor: usize,
}

impl InputState {
    pub fn set_value(&mut self, value: String) {
        self.value = value;
        self.cursor = self.value.chars().count();
    }

    pub fn insert_char(&mut self, ch: char) {
        let mut chars: Vec<char> = self.value.chars().collect();
        chars.insert(self.cursor, ch);
        self.value = chars.into_iter().collect();
        self.cursor += 1;
    }

    pub fn insert_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.insert_char(ch);
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let mut chars: Vec<char> = self.value.chars().collect();
        chars.remove(self.cursor - 1);
        self.value = chars.into_iter().collect();
        self.cursor -= 1;
    }

    pub fn delete(&mut self) {
        let mut chars: Vec<char> = self.value.chars().collect();
        if self.cursor >= chars.len() {
            return;
        }
        chars.remove(self.cursor);
        self.value = chars.into_iter().collect();
    }

    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        let len = self.value.chars().count();
        if self.cursor < len {
            self.cursor += 1;
        }
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.value.chars().count();
    }
}

pub enum AsyncMessage {
    ScanEvent(ScanRunEvent),
    ScanFinished(Box<Result<RunResult, InfrastructureError>>),
    /// Terminal outcome of settling a Local Ignore pending recovery.
    ScanSettleFinished {
        /// The decision the settle worker passed to Rust; `None` settled with no decision.
        decision: Option<LocalIgnoreRecoveryDecision>,
        /// The settled run, or the typed failure settling reported.
        outcome: Box<Result<SettledRunResult, ResumeError>>,
    },
    UpdateResult(Result<NotificationStatus, String>),
    BackupStatuses([bool; 4]),
    BackupComplete(String),
    BackupError(String),
    HelpPopupLoaded(Option<String>),
    GameFilesScanFinished(Result<WrittenGameSetupReport, String>),
}

pub type UrlOpener = fn(&str) -> Result<(), String>;
pub type FolderOpener = fn(&Path) -> Result<(), String>;
pub type ClipboardWriter = fn(&str) -> Result<(), String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultsFocus {
    List,
    Viewer,
}

pub struct App {
    pub active_tab: TabIndex,
    pub active_overlay: Option<Overlay>,

    pub staging_mods_input: InputState,
    pub custom_scan_input: InputState,
    pub main_focus: MainFocus,
    pub backup_selected_row: usize,
    pub backup_exists: [bool; 4],
    pub articles_selected: usize,
    pub results: ResultsState,

    pub scan_in_progress: bool,
    pub scan_progress: f64,
    scan_progress_tracker: ScanProgressTracker,
    pub scan_status: String,
    /// The severity core gave the status row, paired with the exact text it applied to.
    ///
    /// Paired rather than stored alone because `scan_status` is written from around sixty places,
    /// and all but a handful — backup outcomes, clipboard results, settings migrations — have
    /// nothing to do with a Crash Log Scan Run and no severity to offer. Keeping the text beside
    /// the severity means any of those writes silently invalidates it, so a failed run's red cannot
    /// bleed onto the unrelated message that replaced it. The invariant holds by construction
    /// instead of by sixty call sites remembering to clear a flag.
    scan_status_severity: Option<(String, DisplaySeverity)>,
    pub scan_summary_scroll: u16,
    /// Scroll offset for the Help overlay when `help_popup_main` spans multiple lines.
    pub help_scroll: u16,
    /// Cached `CLASSIC_Interface.help_popup_main` text loaded from Installed YAML Data.
    pub help_popup_main: Option<String>,
    /// Scroll offset for the recovery overlay, so long diagnostics stay reachable on any terminal.
    pub local_ignore_recovery_scroll: u16,
    pub status_clear_at: Option<Instant>,
    pub update_checking: bool,
    pub last_update_notification: Option<NotificationStatus>,
    pub last_update_display: Option<AppNotificationDisplayContent>,
    pub papyrus_active: bool,
    pub pending_backup_remove: Option<BackupType>,
    pub pending_delete_report: Option<PathBuf>,

    pub should_quit: bool,
    pub click_areas: ClickAreas,
    pub tick_count: usize,

    /// Revision-cohesive view of the shared canonical User Settings store.
    pub settings: UserSettings,
    /// Explicit root against which the canonical store is opened and committed.
    pub classic_root: PathBuf,
    legacy_tui_state_path: Option<PathBuf>,
    settings_persistence_enabled: bool,

    pub async_tx: mpsc::UnboundedSender<AsyncMessage>,
    pub async_rx: mpsc::UnboundedReceiver<AsyncMessage>,
    pub scan_cancellation: Option<Cancellation>,
    pub last_scan_run: Option<LastScanRun>,
    /// Launch diagnostics of the run currently in flight, already laid out as display lines.
    ///
    /// Held apart from [`Self::last_scan_launch_diagnostics`] until the run reports back, so the
    /// Last Scan overlay never pairs a new launch's diagnostics with the previous run's result.
    scan_launch_diagnostics: Vec<PresentedLine>,
    /// Launch diagnostics of the run [`Self::last_scan_run`] retains, shown above its result.
    last_scan_launch_diagnostics: Vec<PresentedLine>,
    /// Pending-recovery-owning state for a run paused on Local Ignore recovery, if any.
    pub pending_local_ignore_recovery: Option<PendingLocalIgnoreRecovery>,

    pub url_opener: UrlOpener,
    pub folder_opener: FolderOpener,
    pub clipboard_writer: ClipboardWriter,
}

impl App {
    /// Opens the shared canonical User Settings store for the normal TUI process.
    ///
    /// The store lives under the Installation Root located from this process's executable folder
    /// and working directory. `App` deliberately has no `Default`: without an Installation Root
    /// there is no installation to open, and the caller must show the returned error instead.
    ///
    /// # Errors
    ///
    /// Returns [`InstallationRootNotFound`] when no candidate folder holds `CLASSIC Data`.
    pub fn new() -> Result<Self, InstallationRootNotFound> {
        Ok(Self::new_with_settings_root(
            locate_installation_root()?,
            legacy_tui_state_file_path(),
        ))
    }

    /// Opens the TUI against an explicit CLASSIC root and optional legacy import source.
    ///
    /// This constructor is the filesystem seam used by focused tests and embedders. It runs
    /// single-pass [`prepare_interactive_startup`] (ADR-0016), applying Silent Startup Migration
    /// before Silent Startup Bootstrap when absent; non-`NotRequired` outcomes are logged via
    /// `tracing` only so startup is never blocked. The legacy path is never read automatically; it
    /// is retained only for an explicit Settings action.
    pub fn new_with_settings_root(
        classic_root: impl Into<PathBuf>,
        legacy_tui_state_path: Option<PathBuf>,
    ) -> Self {
        let classic_root = classic_root.into();
        let startup = prepare_interactive_startup(&classic_root);
        log_automatic_migration(&startup.migration);
        log_automatic_bootstrap(&startup.bootstrap);
        Self::from_settings(
            classic_root,
            legacy_tui_state_path,
            startup.settings,
            true,
            open_url_default,
            open_folder_default,
            write_clipboard_default,
        )
    }

    /// Builds an isolated default-backed TUI without enabling filesystem persistence.
    pub fn new_for_testing() -> Self {
        Self::from_settings(
            PathBuf::new(),
            None,
            UserSettings::published_defaults(),
            false,
            open_url_noop,
            open_folder_noop,
            write_clipboard_noop,
        )
    }

    /// Projects one cohesive User Settings snapshot into TUI input and presentation state.
    fn from_settings(
        classic_root: PathBuf,
        legacy_tui_state_path: Option<PathBuf>,
        settings: UserSettings,
        settings_persistence_enabled: bool,
        url_opener: UrlOpener,
        folder_opener: FolderOpener,
        clipboard_writer: ClipboardWriter,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();

        let mut staging_mods_input = InputState::default();
        let mut custom_scan_input = InputState::default();

        if let Some(path) = settings.game_setup_settings().mods_root() {
            staging_mods_input.set_value(path.to_string());
        }
        if let Some(path) = settings.crash_log_scan_settings().custom_scan_input() {
            custom_scan_input.set_value(path.to_string());
        }

        let remembered = settings.frontend_state().tui();
        let remembered_active_tab = remembered.active_tab();
        let remembered_panel_width = remembered.results_panel_width();
        let remembered_sort_ascending = remembered.sort_ascending();
        let initial_status = settings_status(&settings, legacy_tui_state_path.as_deref());

        let mut app = Self {
            active_tab: TabIndex::from_index(remembered_active_tab as usize),
            active_overlay: None,
            staging_mods_input,
            custom_scan_input,
            main_focus: MainFocus::StagingInput,
            backup_selected_row: 0,
            backup_exists: [false; 4],
            articles_selected: 0,
            results: ResultsState::default(),
            scan_in_progress: false,
            scan_progress: 0.0,
            scan_progress_tracker: ScanProgressTracker::new(),
            scan_status: initial_status,
            // The startup status is this frontend's own, so it carries no core severity.
            scan_status_severity: None,
            scan_summary_scroll: 0,
            help_scroll: 0,
            help_popup_main: None,
            local_ignore_recovery_scroll: 0,
            status_clear_at: None,
            update_checking: false,
            last_update_notification: None,
            last_update_display: None,
            papyrus_active: false,
            pending_backup_remove: None,
            pending_delete_report: None,
            should_quit: false,
            click_areas: ClickAreas::default(),
            tick_count: 0,
            settings,
            classic_root,
            legacy_tui_state_path,
            settings_persistence_enabled,
            async_tx: tx,
            async_rx: rx,
            scan_cancellation: None,
            last_scan_run: None,
            scan_launch_diagnostics: Vec::new(),
            last_scan_launch_diagnostics: Vec::new(),
            pending_local_ignore_recovery: None,
            url_opener,
            folder_opener,
            clipboard_writer,
        };

        app.results.list_panel_width = remembered_panel_width;
        app.results.sort_ascending = remembered_sort_ascending;

        if matches!(app.active_tab, TabIndex::FileBackup) {
            app.refresh_backup_statuses();
        }
        if matches!(app.active_tab, TabIndex::Results) {
            app.refresh_results_reports_with_status(false);
        }

        app
    }

    pub fn run<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> color_eyre::Result<()>
    where
        <B as Backend>::Error: std::error::Error + Send + Sync + 'static,
    {
        while !self.should_quit {
            terminal.draw(|frame| self.render(frame))?;

            while let Ok(message) = self.async_rx.try_recv() {
                self.handle_async_message(message);
            }

            if crossterm::event::poll(Duration::from_millis(16))? {
                let event = crossterm::event::read()?;
                self.handle_event(event);
            }

            self.tick();
        }

        self.persist_state();
        Ok(())
    }

    pub fn tick(&mut self) {
        self.tick_count = self.tick_count.wrapping_add(1);
        if let Some(clear_at) = self.status_clear_at
            && Instant::now() >= clear_at
        {
            self.scan_status = "Ready".to_string();
            self.reset_scan_progress(0.0);
            self.status_clear_at = None;
        }

        if matches!(self.active_tab, TabIndex::Results) {
            self.poll_results_if_due();
        }
    }

    /// Applies one background workflow message to the TUI's retained presentation state.
    ///
    /// Crash Log Scan Run events update live progress, while terminal results and typed
    /// infrastructure errors remain available through the Last Scan overlay.
    pub fn handle_async_message(&mut self, message: AsyncMessage) {
        match message {
            AsyncMessage::ScanEvent(event) => {
                let presentation = format_event(&event, &mut self.scan_progress_tracker);
                self.scan_progress = presentation.percent;
                self.set_scan_status(presentation.status, presentation.severity);
            }
            AsyncMessage::ScanFinished(outcome) => {
                self.scan_in_progress = false;
                // A paused run settles under the control its pending recovery carries, so the
                // App's own handle on this run is done either way.
                self.scan_cancellation = None;
                // The run whose launch produced these diagnostics is the one being retained now.
                // A settled run keeps them, because settling continues the same launch.
                self.last_scan_launch_diagnostics =
                    std::mem::take(&mut self.scan_launch_diagnostics);
                match *outcome {
                    // The pending recovery is taken before anything renders: rendering borrows
                    // the result, and the presentation crate makes that ordering a contract so no
                    // adapter discovers it as a borrow error later.
                    Ok(mut result) => match take_pending_recovery(&mut result) {
                        // Local Ignore recovery is an expected pause, not a finished run.
                        Some(recovery) => self.begin_local_ignore_recovery(recovery, result),
                        None => self.apply_terminal_run_result(result),
                    },
                    Err(error) => {
                        let presentation = format_error(&error);
                        self.reset_scan_progress(presentation.percent);
                        self.set_scan_status(presentation.status, presentation.severity);
                        self.status_clear_at =
                            Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
                        self.last_scan_run = Some(LastScanRun::Failed(error));
                    }
                }
            }
            AsyncMessage::ScanSettleFinished { outcome, .. } => {
                self.scan_in_progress = false;
                self.scan_cancellation = None;
                match *outcome {
                    // A settled result carries no continuation, so it is always terminal.
                    Ok(settled) => self.apply_terminal_run_result(settled.into()),
                    Err(error) => {
                        let presentation = format_resume_error(&error);
                        self.reset_scan_progress(presentation.percent);
                        self.set_scan_status(presentation.status, presentation.severity);
                        // Typed recovery failures stay actionable; they never silently expire.
                        self.status_clear_at = None;
                        self.last_scan_run = Some(LastScanRun::RecoveryFailed(error));
                    }
                }
            }
            AsyncMessage::UpdateResult(result) => {
                self.apply_update_result(result);
            }
            AsyncMessage::BackupStatuses(statuses) => {
                self.backup_exists = statuses;
            }
            AsyncMessage::BackupComplete(message) => {
                self.scan_status = message;
                self.status_clear_at =
                    Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
            }
            AsyncMessage::BackupError(message) => {
                self.scan_status = message;
                self.status_clear_at =
                    Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
            }
            AsyncMessage::HelpPopupLoaded(text) => {
                if text.is_some() {
                    self.help_popup_main = text;
                }
            }
            AsyncMessage::GameFilesScanFinished(outcome) => {
                self.scan_in_progress = false;
                match outcome {
                    Ok(written) => {
                        self.reset_scan_progress(100.0);
                        self.scan_status = if written.requires_attention {
                            format!(
                                "Game files scan completed: {} checks (issues found) — {}",
                                written.total_checks, written.filename
                            )
                        } else {
                            format!(
                                "Game files scan completed: {} checks — {}",
                                written.total_checks, written.filename
                            )
                        };
                        self.status_clear_at =
                            Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
                        self.refresh_results_reports_with_status(false);
                        if let Some((pos, _)) = self
                            .results
                            .filtered_indices
                            .iter()
                            .enumerate()
                            .find(|(_, idx)| self.results.reports[**idx].path == written.path)
                        {
                            self.results_select_filtered_index(pos);
                        }
                        if self
                            .settings
                            .frontend_state()
                            .preferences()
                            .auto_switch_after_scan()
                        {
                            self.set_active_tab(TabIndex::Results);
                        }
                    }
                    Err(error) => {
                        self.reset_scan_progress(0.0);
                        self.scan_status = format!("Game files scan failed: {error}");
                        self.status_clear_at =
                            Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
                    }
                }
            }
        }
    }

    /// Resets live progress tracking to a fresh tracker and sets the displayed scan progress.
    fn reset_scan_progress(&mut self, percent: f64) {
        self.scan_progress = percent;
        self.scan_progress_tracker = ScanProgressTracker::new();
    }

    /// Applies one meaningful terminal run result to retained TUI presentation state.
    ///
    /// Shared by an initial run and a settled one so both present identical Rust-owned facts.
    fn apply_terminal_run_result(&mut self, mut result: RunResult) {
        // The pending recovery comes out before anything renders. A terminal result carries none
        // in practice, but the ordering is the presentation crate's documented contract rather
        // than a property of this call site: rendering borrows the result, so a later take would
        // borrow it across the mutation. Dropping it also keeps the retained `LastScanRun` free of
        // a resumable handle no terminal outcome will ever claim.
        drop(result.take_pending_recovery());
        let presentation = format_result(&result);
        self.reset_scan_progress(presentation.percent);
        self.set_scan_status(presentation.status, presentation.severity);
        let should_switch_to_results = completed_with_scanned_logs(&result);
        self.status_clear_at = Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
        if self
            .settings
            .frontend_state()
            .preferences()
            .auto_switch_after_scan()
            && should_switch_to_results
        {
            self.set_active_tab(TabIndex::Results);
        }
        self.last_scan_run = Some(LastScanRun::Run(Box::new(result)));
    }

    /// Holds a paused run's pending recovery and asks the user how to settle it.
    ///
    /// The overlay shows the pending recovery's own prompt, and the summary overlay keeps the rest
    /// of the typed result. A pending recovery that reports its run already cancelled is settled at
    /// once with no decision and no overlay.
    fn begin_local_ignore_recovery(
        &mut self,
        recovery: PendingRecoveryWithPrompt,
        result: RunResult,
    ) {
        let prompt = describe_local_ignore_recovery(&result, recovery.prompt());
        let already_cancelled = recovery.cancellation_requested();
        self.reset_scan_progress(0.0);
        self.local_ignore_recovery_scroll = 0;
        self.pending_local_ignore_recovery = Some(PendingLocalIgnoreRecovery {
            recovery,
            prompt: prompt.clone(),
        });
        self.last_scan_run = Some(LastScanRun::Run(Box::new(result)));

        if already_cancelled {
            // Cancellation requested before the question is asked already decided this run, and
            // Rust says so through the pending recovery. Never offer a destructive choice to a user
            // who is on their way out; settle with no decision, which ends the run cancelled.
            self.settle_local_ignore_recovery(None);
            return;
        }

        // A paused run is a question rather than a failure, which is the severity core gives the
        // status itself; it is named here because the prompt is this frontend's until the recovery
        // prompt renderer lands.
        self.set_scan_status(prompt.status_line(), DisplaySeverity::Warning);
        // No auto-clear: the question stays visible until the user answers it.
        self.status_clear_at = None;
        self.active_overlay = Some(Overlay::LocalIgnoreRecovery);
    }

    /// Returns whether the pending recovery can actually satisfy one recovery decision.
    ///
    /// Answered from the description core attached to that decision, so a key handler gates on the
    /// same fact the overlay drew its choice line from. Asking per decision rather than about Reset
    /// To Default alone is what makes a third decision, if one is ever added, arrive already gated
    /// instead of silently ungated.
    ///
    /// False with no pending recovery at all, which is the safe answer for a key handler: there is
    /// nothing to accept.
    #[must_use]
    pub fn local_ignore_decision_available(&self, decision: LocalIgnoreRecoveryDecision) -> bool {
        self.pending_local_ignore_recovery
            .as_ref()
            .is_some_and(|pending| pending.prompt.decision_available(decision))
    }

    /// Accepts one explicit Rust-defined Local Ignore recovery decision and settles the paused run.
    pub fn accept_local_ignore_recovery(&mut self, decision: LocalIgnoreRecoveryDecision) {
        self.settle_local_ignore_recovery(Some(decision));
    }

    /// Dismisses the recovery question without mutating Local Ignore or analyzing any Crash Log.
    ///
    /// Settles the pending recovery with no decision, which is Rust's one abandonment operation:
    /// no backup, replacement, or analysis can happen, and the run returns its ordinary cancelled
    /// result.
    pub fn cancel_local_ignore_recovery(&mut self) {
        self.settle_local_ignore_recovery(None);
    }

    /// Settles the pending recovery exactly once on the shared Rust runtime.
    ///
    /// `decision` is passed to Rust unchanged: `Some` applies that Local Ignore Recovery Decision
    /// and `None` settles with no decision, because abandonment is not a third decision. The
    /// settle runs as a spawned task that reports back through [`AsyncMessage::ScanSettleFinished`],
    /// so no shared-runtime worker thread ever waits on the user.
    ///
    /// Taking the pending state first means a second key press finds nothing to settle, which
    /// matches the pending recovery's own single-use contract instead of relying on the overlay
    /// closing in time. Does nothing when no run is paused.
    fn settle_local_ignore_recovery(&mut self, decision: Option<LocalIgnoreRecoveryDecision>) {
        let Some(PendingLocalIgnoreRecovery { recovery, .. }) =
            self.pending_local_ignore_recovery.take()
        else {
            return;
        };

        self.active_overlay = None;
        self.scan_in_progress = true;
        self.reset_scan_progress(-1.0);
        match decision {
            Some(_) => {
                let resuming = format_status_line(&recovery.resuming_line());
                self.set_scan_status(resuming.text, resuming.severity);
            }
            None => {
                self.scan_status = "Cancelling; Local Ignore will not be modified...".to_string();
            }
        }
        self.status_clear_at = None;
        // The paused run's own control, so the scan-cancel key still reaches the settling run.
        self.scan_cancellation = Some(recovery.recovery().cancellation().clone());

        let tx = self.async_tx.clone();
        get_runtime().spawn(async move {
            let mut observer = forward_scan_run_events(tx.clone());
            let outcome = recovery
                .settle(
                    decision,
                    Some(&mut observer),
                    ObserverFailurePolicy::CancelRun,
                )
                .await;
            // A settled run carries no continuation, so if the App is gone nothing is left
            // dangling and the outcome has no one to reach.
            let _ = tx.send(AsyncMessage::ScanSettleFinished {
                decision,
                outcome: Box::new(outcome),
            });
        });
    }

    /// Returns the recovery overlay body, including the expected outcome of every offered decision.
    pub fn local_ignore_recovery_lines(&self) -> Vec<PresentedLine> {
        self.pending_local_ignore_recovery.as_ref().map_or_else(
            || {
                vec![PresentedLine {
                    severity: classic_scan_presentation::DisplaySeverity::Info,
                    text: "No Crash Log Scan Run is awaiting a Local Ignore recovery decision."
                        .to_string(),
                }]
            },
            |pending| pending.prompt.overlay_lines(),
        )
    }

    /// Returns [`Self::local_ignore_recovery_lines`] as plain text, for callers that draw no styling.
    pub fn local_ignore_recovery_text(&self) -> String {
        join_presented(&self.local_ignore_recovery_lines())
    }

    /// Validates the editable path fields and commits them as one canonical settings update.
    ///
    /// Validation failures leave both the in-memory snapshot and shared settings file unchanged.
    pub fn save_paths_from_inputs(&mut self) -> Result<(), String> {
        let staging = self.staging_mods_input.value.trim();
        let mods_folder = if staging.is_empty() {
            None
        } else {
            Some(staging.to_string())
        };

        let custom_scan_input = self
            .validated_custom_scan_input()?
            .map(|path| path.to_string_lossy().into_owned());

        let update = UserSettingsUpdate::new()
            .with_mods_folder(mods_folder)
            .with_custom_scan_input(custom_scan_input);
        self.commit_settings_update(update)
    }

    /// Returns the typed custom scan folder, or `None` when the input is blank.
    ///
    /// Shared by the explicit path save and by scan start, so a folder one of them rejects the
    /// other rejects too.
    ///
    /// # Errors
    ///
    /// Returns the status-line message for a folder that is not a usable directory, is a
    /// restricted location, or sits inside this installation's `Crash Logs` or
    /// `Simplified Logs` folder.
    fn validated_custom_scan_input(&self) -> Result<Option<PathBuf>, String> {
        let custom = self.custom_scan_input.value.trim();
        if custom.is_empty() {
            return Ok(None);
        }
        let custom_path = PathBuf::from(custom);
        validate_custom_scan_folder(&self.classic_root, &custom_path)
            .map_err(|err| err.to_string())?;
        Ok(Some(custom_path))
    }

    /// Validates and commits one explicit all-or-nothing update to the shared settings store.
    ///
    /// Delegates to [`UserSettings::commit_update`] against the held revision (ADR-0016), which
    /// authorizes a defensive bootstrap-with-update when both the held revision and disk are
    /// `Revision::Missing` while keeping migration-required and untrusted snapshots read-only.
    fn commit_settings_update(&mut self, update: UserSettingsUpdate) -> Result<(), String> {
        if !self.settings_persistence_enabled {
            return Ok(());
        }
        match UserSettings::commit_update(&self.classic_root, self.settings.revision(), update)
            .map_err(|error| format!("User Settings save failed: {error}"))?
        {
            UserSettingsUpdateCommitOutcome::Committed { settings, .. } => {
                self.settings = *settings;
                Ok(())
            }
            UserSettingsUpdateCommitOutcome::Rejected { diagnostics } => {
                Err(format_update_diagnostics(&diagnostics))
            }
            UserSettingsUpdateCommitOutcome::Conflict { .. } => {
                self.settings = UserSettings::open(&self.classic_root);
                Err(
                    "User Settings changed in another process; review the latest values and retry"
                        .to_string(),
                )
            }
        }
    }

    /// Explicitly imports the dormant legacy TUI state into the shared canonical store.
    pub fn import_legacy_tui_state(&mut self) {
        let Some(legacy_path) = self.legacy_tui_state_path.clone() else {
            self.scan_status = "No legacy TUI state path is available".to_string();
            return;
        };
        let outcome = import_legacy_tui_state(&self.classic_root, &legacy_path);
        match outcome {
            Ok(LegacyTuiStateImportOutcome::Applied(receipt)) => {
                self.settings = UserSettings::open(&self.classic_root);
                let remembered = self.settings.frontend_state().tui();
                self.active_tab = TabIndex::from_index(remembered.active_tab() as usize);
                self.results.list_panel_width = remembered.results_panel_width();
                self.results.sort_ascending = remembered.sort_ascending();
                self.scan_status = format!(
                    "Legacy TUI state imported; verified backup retained at {}",
                    receipt.backup_path().display()
                );
            }
            Ok(LegacyTuiStateImportOutcome::NoLegacySource) => {
                self.scan_status = "No legacy TUI state was found".to_string();
            }
            Ok(LegacyTuiStateImportOutcome::RequiresSettingsMigration { .. }) => {
                self.scan_status =
                    "User Settings could not be updated to the current format; restart CLASSIC, then retry the legacy TUI state import"
                        .to_string();
            }
            Ok(LegacyTuiStateImportOutcome::UntrustedSettingsBase { .. }) => {
                self.scan_status =
                    "Legacy TUI state cannot be imported into degraded User Settings".to_string();
            }
            Ok(LegacyTuiStateImportOutcome::SettingsConflict { .. }) => {
                self.settings = UserSettings::open(&self.classic_root);
                self.scan_status =
                    "User Settings changed in another process; legacy state was not imported"
                        .to_string();
            }
            Ok(LegacyTuiStateImportOutcome::LegacySourceConflict { .. }) => {
                self.scan_status =
                    "Legacy TUI state changed during import; review it and retry".to_string();
            }
            Err(error) => {
                self.scan_status = format!("Legacy TUI state import failed: {error}");
            }
        }
        self.status_clear_at = None;
    }

    /// Returns migration, degraded-read, and legacy-import guidance for the Settings overlay.
    pub fn settings_overlay_text(&self) -> String {
        let mut lines = Vec::new();
        match self.settings.commit_eligibility() {
            // Only reachable when the silent startup migration failed; its cause is in the log.
            CommitEligibility::RequiresMigration => lines.push(
                "User Settings could not be updated to the current format and are read-only. \
                 CLASSIC retries on the next start."
                    .to_string(),
            ),
            CommitEligibility::BlockedUntrusted => {
                lines.push("User Settings are degraded and read-only.".to_string())
            }
            CommitEligibility::Eligible => {
                lines.push("Shared canonical User Settings are ready.".to_string())
            }
        }
        if self
            .legacy_tui_state_path
            .as_deref()
            .is_some_and(Path::exists)
        {
            lines.push(
                "Legacy TUI state is available. Press I to import it explicitly.".to_string(),
            );
        }
        for diagnostic in self.settings.diagnostics().iter().take(3) {
            lines.push(format!("{}: {}", diagnostic.code(), diagnostic.message()));
        }
        lines.push("Press Esc to close.".to_string());
        lines.join("\n\n")
    }

    /// Starts a Standard Crash Log Scan through Crash Log Scan Launch, or cancels the active scan.
    ///
    /// The typed custom scan folder applies to this run only and is never saved here: saving the
    /// path inputs is its own explicit User Settings Update. A typed folder the explicit save
    /// would reject stops the scan before it starts, with the same message.
    pub fn start_or_cancel_crash_scan(&mut self) {
        if self.scan_in_progress {
            if let Some(cancellation) = &self.scan_cancellation {
                cancellation.cancel();
                self.scan_status =
                    "Cancellation requested; admitted logs will finish safely...".to_string();
            }
            return;
        }

        if let Err(error) = self.validated_custom_scan_input() {
            self.scan_status = error;
            self.status_clear_at = None;
            return;
        }

        self.start_crash_scan(None);
    }

    /// Starts a Targeted Crash Log Scan Run for explicit user-selected paths.
    ///
    /// This preserves the final contract's Targeted tag and cannot express Unsolved Logs movement.
    pub fn start_targeted_crash_scan(&mut self, inputs: Vec<PathBuf>) {
        if self.scan_in_progress {
            self.scan_status = "A scan is already in progress".to_string();
            return;
        }

        self.start_crash_scan(Some(inputs));
    }

    /// Prepares the Crash Log Scan Launch a scan started now would execute, without running it.
    ///
    /// `None` asks for a Standard scan and `Some` for a Targeted scan of exactly those inputs.
    /// Launch opens User Settings read-only under the Installation Root, so a document that needs
    /// migration or is untrusted still produces a request, plus diagnostics. The typed custom scan
    /// folder is passed as a per-run override for a Standard scan; it is passed as typed, and
    /// [`Self::start_or_cancel_crash_scan`] is what refuses a folder the TUI rejects.
    ///
    /// The input starts pre-filled from the saved custom scan folder, so it is the authority for
    /// the run: a blank input supplies "no custom scan folder", which withholds the saved folder
    /// and scans only the Installation Root's normal locations. The typed mods folder shapes no
    /// Crash Log Scan Run request, so it is not passed at all.
    ///
    /// Public so tests and callers can observe the exact request a scan would run.
    ///
    /// # Errors
    ///
    /// Returns the typed [`CrashLogScanLaunchError`] when Launch cannot form a request.
    pub fn prepare_crash_scan_launch(
        &self,
        targeted_inputs: Option<Vec<PathBuf>>,
    ) -> Result<CrashLogScanLaunchRequest, CrashLogScanLaunchError> {
        let mut overrides = CrashLogScanLaunchOverrides::new();
        let intent = match targeted_inputs {
            Some(inputs) => CrashLogScanIntent::Targeted(inputs),
            None => {
                let typed = self.custom_scan_input.value.trim();
                overrides = if typed.is_empty() {
                    overrides.with_no_scan_path()
                } else {
                    overrides.with_scan_path(typed)
                };
                CrashLogScanIntent::Standard
            }
        };
        prepare_launch(&self.classic_root, intent, &overrides)
    }

    /// Launches one Crash Log Scan through Crash Log Scan Launch on the shared Rust runtime.
    ///
    /// The request is prepared before any work is spawned, from one read of User Settings, so
    /// concurrent settings changes cannot produce a request assembled from multiple revisions.
    fn start_crash_scan(&mut self, targeted_inputs: Option<Vec<PathBuf>>) {
        let launch = match self.prepare_crash_scan_launch(targeted_inputs) {
            Ok(launch) => launch,
            Err(error) => {
                // Launch errors are caller input or operational failures it cannot decide past;
                // the message is Rust's own, and it stays until the user acts on it.
                self.scan_status = format!("Crash Log Scan could not start: {error}");
                self.status_clear_at = None;
                return;
            }
        };
        let (request, diagnostics) = launch.into_parts();
        self.scan_launch_diagnostics = format_launch_diagnostics(&diagnostics);

        self.scan_in_progress = true;
        self.reset_scan_progress(-1.0);
        self.scan_status = "Discovering crash logs...".to_string();
        self.status_clear_at = None;

        let tx = self.async_tx.clone();
        let cancellation = Cancellation::new();
        self.scan_cancellation = Some(cancellation.clone());

        get_runtime().spawn(async move {
            let mut observer = forward_scan_run_events(tx.clone());
            let result = scan_run_contract::execute(
                request,
                &cancellation,
                Some(&mut observer),
                ObserverFailurePolicy::CancelRun,
            )
            .await;
            if let Err(mpsc::error::SendError(undelivered)) =
                tx.send(AsyncMessage::ScanFinished(Box::new(result)))
            {
                settle_undelivered_pause(undelivered).await;
            }
        });
    }

    /// Runs Game Setup Intake and writes its canonical `GameFiles-*-AUTOSCAN.md` report into
    /// `<Installation Root>/Crash Logs` on the shared Rust runtime.
    pub fn start_game_files_scan(&mut self) {
        if self.scan_in_progress {
            self.scan_status = "A scan is already in progress".to_string();
            return;
        }
        if self.classic_root.as_os_str().is_empty() {
            self.scan_status =
                "Game files scan failed: Installation Root is unavailable".to_string();
            self.status_clear_at = Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
            return;
        }

        let game_setup = self.settings.game_setup_settings();
        let mut intake = GameSetupIntake::from_user_settings(game_setup);
        let classic_root = self.classic_root.clone();
        let yaml_dir_data = classic_root.join("CLASSIC Data");
        let managed_game = game_setup.managed_game();
        let selected_version = game_setup.game_version_selection().as_str().to_string();
        let docs_root = game_setup.documents_root().map(PathBuf::from);

        self.scan_in_progress = true;
        self.reset_scan_progress(-1.0);
        self.scan_status = "Scanning game files...".to_string();
        self.status_clear_at = None;

        let tx = self.async_tx.clone();
        get_runtime().spawn(async move {
            let outcome = async move {
                let intake_result = tokio::task::spawn_blocking(move || {
                    if let Ok(Some(xse_log)) = resolve_xse_log_for_scan(
                        &yaml_dir_data,
                        managed_game.as_str(),
                        &selected_version,
                        docs_root.as_deref(),
                    ) {
                        intake = intake.with_xse_log_path(xse_log);
                    }
                    intake.run()
                })
                .await
                .map_err(|error| format!("Game files scan task failed: {error}"))?;

                write_game_setup_report(&classic_root, &intake_result)
                    .await
                    .map_err(|error| error.to_string())
            }
            .await;

            let _ = tx.send(AsyncMessage::GameFilesScanFinished(outcome));
        });
    }

    pub fn toggle_papyrus(&mut self) {
        self.papyrus_active = !self.papyrus_active;
        self.scan_status = if self.papyrus_active {
            "Papyrus monitoring enabled".to_string()
        } else {
            "Papyrus monitoring disabled".to_string()
        };
        self.status_clear_at = Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
    }

    pub fn open_crash_logs_folder(&mut self) {
        let path = self.classic_root.join("Crash Logs");
        if let Err(error) = std::fs::create_dir_all(&path) {
            self.scan_status = format!("Failed to prepare Crash Logs folder: {error}");
            return;
        }

        match open::that(path) {
            Ok(_) => {
                self.scan_status = "Opened Crash Logs folder".to_string();
                self.status_clear_at =
                    Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
            }
            Err(error) => {
                self.scan_status = format!("Failed to open Crash Logs folder: {error}");
            }
        }
    }

    pub fn close_overlay(&mut self) {
        if self.pending_local_ignore_recovery.is_some() {
            // Dismissing this overlay is itself an answer, not a passive close. Settle with no
            // decision so the paused run returns its ordinary cancelled result instead of its
            // pending recovery being dropped unsettled.
            self.cancel_local_ignore_recovery();
            return;
        }
        self.active_overlay = None;
        self.pending_backup_remove = None;
        self.pending_delete_report = None;
    }

    pub fn set_active_tab(&mut self, tab: TabIndex) {
        self.active_tab = tab;
        if matches!(tab, TabIndex::FileBackup) {
            self.refresh_backup_statuses();
        }
        if matches!(tab, TabIndex::Results) {
            self.refresh_results_reports_with_status(false);
        }
        self.persist_state();
    }

    pub fn set_url_opener(&mut self, opener: UrlOpener) {
        self.url_opener = opener;
    }

    pub fn set_folder_opener(&mut self, opener: FolderOpener) {
        self.folder_opener = opener;
    }

    pub fn set_clipboard_writer(&mut self, writer: ClipboardWriter) {
        self.clipboard_writer = writer;
    }

    /// Opens the Help overlay and loads `CLASSIC_Interface.help_popup_main` from
    /// Installed YAML Data on the shared runtime if not yet cached.
    pub fn open_help_overlay(&mut self) {
        self.help_scroll = 0;
        self.active_overlay = Some(Overlay::Help);
        if self.help_popup_main.is_some() || self.classic_root.as_os_str().is_empty() {
            return;
        }
        let bundled_dir = self.classic_root.join("CLASSIC Data").join("databases");
        let tx = self.async_tx.clone();
        get_runtime().spawn(async move {
            let text = load_help_popup_main_with_bundled_dir(Some(&bundled_dir))
                .await
                .ok();
            let _ = tx.send(AsyncMessage::HelpPopupLoaded(text));
        });
    }

    /// Returns the Help overlay body combining Installed YAML Data help prose and TUI shortcuts.
    pub fn help_overlay_text(&self) -> String {
        let shortcuts = "F5: Crash Scan | F6: Game Scan | F7: Papyrus | F8: Last Scan\n\
                         Ctrl+O: Settings | 1-4: Switch Tabs | Q: Quit\n\
                         Tab/Shift+Tab: Focus navigation | Up/Down: Scroll | Esc: Close";
        match self.help_popup_main.as_deref() {
            Some(content) => format!("{content}\n\n{shortcuts}"),
            None => shortcuts.to_string(),
        }
    }

    pub fn articles_move_left(&mut self) {
        let row = self.articles_selected / 3;
        let col = self.articles_selected % 3;
        let next_col = if col == 0 { 2 } else { col - 1 };
        self.articles_selected = row * 3 + next_col;
    }

    pub fn articles_move_right(&mut self) {
        let row = self.articles_selected / 3;
        let col = self.articles_selected % 3;
        let next_col = if col == 2 { 0 } else { col + 1 };
        self.articles_selected = row * 3 + next_col;
    }

    pub fn articles_move_up(&mut self) {
        let row = self.articles_selected / 3;
        let col = self.articles_selected % 3;
        let next_row = if row == 0 { 2 } else { row - 1 };
        self.articles_selected = next_row * 3 + col;
    }

    pub fn articles_move_down(&mut self) {
        let row = self.articles_selected / 3;
        let col = self.articles_selected % 3;
        let next_row = if row == 2 { 0 } else { row + 1 };
        self.articles_selected = next_row * 3 + col;
    }

    pub fn open_selected_article(&mut self) {
        self.open_article(self.articles_selected);
    }

    pub fn select_article(&mut self, index: usize) {
        self.articles_selected = index.min(CURATED_ARTICLES.len().saturating_sub(1));
    }

    pub fn staging_validation_state(&self) -> PathValidationState {
        let trimmed = self.staging_mods_input.value.trim();
        if trimmed.is_empty() {
            return PathValidationState::Default;
        }
        let path = Path::new(trimmed);
        if path.is_dir() {
            PathValidationState::Valid
        } else {
            PathValidationState::Invalid
        }
    }

    pub fn custom_validation_state(&self) -> PathValidationState {
        let trimmed = self.custom_scan_input.value.trim();
        if trimmed.is_empty() {
            return PathValidationState::Valid;
        }

        let path = Path::new(trimmed);
        if validate_custom_scan_folder(&self.classic_root, path).is_err() {
            PathValidationState::Invalid
        } else {
            PathValidationState::Valid
        }
    }

    /// Persists remembered presentation state through one replay-safe Frontend State Transition
    /// (ADR-0016).
    ///
    /// Advances the held `UserSettings` snapshot on `Committed` so subsequent explicit saves
    /// observe the new revision. Non-committed outcomes (including `Revision::Missing`, which never
    /// auto-bootstraps `CLASSIC Settings.yaml`) are logged via `tracing` without blocking exit or
    /// clobbering `scan_status`.
    pub fn persist_state(&mut self) {
        if let Err(error) = self.persist_state_update() {
            tracing::warn!("Failed to save canonical TUI remembered state: {error}");
        }
    }

    /// Commits the complete TUI remembered-state transition used by navigation and shutdown saves.
    fn persist_state_update(&mut self) -> Result<(), String> {
        if !self.settings_persistence_enabled {
            return Ok(());
        }
        let transition = FrontendStateTransition::Tui(TuiRememberedStateTransition {
            active_tab: self.active_tab as i64,
            results_panel_width: i64::from(self.results.list_panel_width),
            sort_ascending: self.results.sort_ascending,
        });
        match UserSettings::commit_frontend_state_transition(
            &self.classic_root,
            self.settings.revision(),
            transition,
        )
        .map_err(|error| format!("User Settings presentation save failed: {error}"))?
        {
            UserSettingsFrontendTransitionOutcome::Committed { settings, .. } => {
                self.settings = *settings;
                Ok(())
            }
            UserSettingsFrontendTransitionOutcome::Rejected { diagnostics } => {
                Err(format_update_diagnostics(&diagnostics))
            }
            UserSettingsFrontendTransitionOutcome::Conflict { .. } => Err(
                "User Settings changed concurrently after retry; remembered TUI state was skipped"
                    .to_string(),
            ),
        }
    }

    /// Sets the status row from a core-rendered presentation, keeping its severity beside it.
    fn set_scan_status(&mut self, status: String, severity: DisplaySeverity) {
        self.scan_status_severity = Some((status.clone(), severity));
        self.scan_status = status;
    }

    /// Returns the severity core gave the status row, if a Crash Log Scan Run is what wrote it.
    ///
    /// `None` once anything else has written `scan_status`, which is the whole point of storing the
    /// text alongside: an unrelated message inherits no colour from the run before it.
    #[must_use]
    pub fn scan_status_severity(&self) -> Option<DisplaySeverity> {
        self.scan_status_severity
            .as_ref()
            .filter(|(text, _)| *text == self.scan_status)
            .map(|(_, severity)| *severity)
    }

    /// Returns the retained terminal scan presentation shown by the Last Scan overlay.
    ///
    /// Rendered on demand from the retained typed result rather than stored as text, so the overlay
    /// always reflects what core says about that run today. The result's continuation was already
    /// taken out before it was retained, so nothing here can be borrowing across a move.
    ///
    /// The launch diagnostics of that run come first, as core rendered them: they describe the
    /// settings the run was launched from, which is context for everything the result says.
    pub fn scan_run_summary_lines(&self) -> Vec<PresentedLine> {
        let run_lines = match self.last_scan_run.as_ref() {
            Some(LastScanRun::Run(result)) => format_result(result).details,
            Some(LastScanRun::Failed(error)) => format_error(error).details,
            Some(LastScanRun::RecoveryFailed(error)) => format_resume_error(error).details,
            // Not a statement about a run, so there is nothing for core to own here.
            None => {
                return vec![PresentedLine {
                    severity: classic_scan_presentation::DisplaySeverity::Info,
                    text: "No Crash Log Scan Run has completed yet.".to_string(),
                }];
            }
        };
        self.last_scan_launch_diagnostics
            .iter()
            .cloned()
            .chain(run_lines)
            .collect()
    }

    /// Returns [`Self::scan_run_summary_lines`] as plain text, for callers that draw no styling.
    pub fn scan_run_summary_text(&self) -> String {
        join_presented(&self.scan_run_summary_lines())
    }

    fn open_article(&mut self, index: usize) {
        if let Some(article) = CURATED_ARTICLES.get(index) {
            match (self.url_opener)(article.url) {
                Ok(()) => {
                    self.scan_status = format!("Opened {}", article.title);
                }
                Err(error) => {
                    self.scan_status = format!("Failed to open {}: {error}", article.title);
                }
            }
            self.status_clear_at = Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
        }
    }
}

/// Logs non-`NotRequired` Silent Startup Migration outcomes via `tracing`.
///
/// Migration outcomes never reach the status line: it is reserved for scan progress, and a
/// document left unmigrated is explained in the Settings overlay instead.
fn log_automatic_migration(outcome: &AutomaticMigrationOutcome) {
    match outcome {
        AutomaticMigrationOutcome::NotRequired => {}
        AutomaticMigrationOutcome::Applied(_) => {
            tracing::info!("Silent Startup Migration migrated User Settings to canonical layout");
        }
        AutomaticMigrationOutcome::Unavailable(diagnostics) => {
            for diagnostic in diagnostics {
                tracing::warn!(
                    "User Settings could not be migrated [{}]: {}",
                    diagnostic.code(),
                    diagnostic.message()
                );
            }
        }
        AutomaticMigrationOutcome::Conflict { .. } => tracing::warn!(
            "User Settings changed in another process during migration; it will be retried on the next start"
        ),
        AutomaticMigrationOutcome::Failed(error) => {
            tracing::warn!("User Settings migration failed: {error}");
        }
    }
}

/// Logs non-`NotRequired` Silent Startup Bootstrap outcomes via `tracing`.
///
/// Bootstrap outcomes never reach the status line: it is reserved for scan progress, and on an
/// unwritable Installation Root the TUI continues with in-memory published defaults (ADR-0016).
fn log_automatic_bootstrap(outcome: &AutomaticBootstrapOutcome) {
    match outcome {
        AutomaticBootstrapOutcome::NotRequired => {}
        AutomaticBootstrapOutcome::Bootstrapped { .. } => {
            tracing::info!("Silent Startup Bootstrap created canonical CLASSIC Settings.yaml");
        }
        AutomaticBootstrapOutcome::Conflict { .. } => tracing::warn!(
            "User Settings was created in another process during startup bootstrap; opening the latest document"
        ),
        AutomaticBootstrapOutcome::Failed(error) => {
            tracing::warn!("User Settings startup bootstrap failed: {error}");
        }
    }
}

/// Builds the startup status presented through the existing TUI status convention.
fn settings_status(settings: &UserSettings, legacy_state_path: Option<&Path>) -> String {
    if settings.commit_eligibility() == CommitEligibility::BlockedUntrusted {
        return settings.diagnostics().first().map_or_else(
            || "User Settings are degraded and read-only".to_string(),
            |diagnostic| format!("User Settings degraded: {}", diagnostic.message()),
        );
    }
    if legacy_state_path.is_some_and(Path::exists) {
        return "Legacy TUI state is available — open Settings with Ctrl+O to import".to_string();
    }
    "Ready".to_string()
}

/// Formats an all-or-nothing update rejection for the single-line status convention.
fn format_update_diagnostics(
    diagnostics: &[classic_user_settings_core::UpdateDiagnostic],
) -> String {
    diagnostics.first().map_or_else(
        || "User Settings update was rejected".to_string(),
        |diagnostic| format!("User Settings update rejected: {}", diagnostic.message()),
    )
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
