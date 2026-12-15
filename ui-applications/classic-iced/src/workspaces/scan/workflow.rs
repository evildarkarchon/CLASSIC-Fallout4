//! Streamed Crash Log Scan Run execution, single-use `PendingRecovery::settle` continuation,
//! Scan Locations persistence, desktop pickers, and timers executed on `SharedTokioExecutor`.

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use classic_scan_launch::{CrashLogScanIntent, CrashLogScanLaunchOverrides, prepare_launch};
use classic_scan_presentation::{
    DisplayLine, DisplaySeverity, PendingRecoveryWithPrompt, ScanProgressTracker,
    render_infrastructure_error, render_installed_yaml_data_warning, render_launch_diagnostics,
    render_observer_delivery_failure, render_resume_error, render_run_result, render_setup_result,
    take_pending_recovery,
};
use classic_scanlog_core::scan_run::contract::{
    Cancellation, CrashLogScanRunStatus, Event, LocalIgnoreRecoveryDecision, Observer,
    ObserverDeliveryFailure, ObserverFailurePolicy, RunResult, execute as execute_scan_run,
};
use classic_user_settings_core::{UserSettings, UserSettingsUpdate};
use futures::SinkExt as _;
use iced::{Task, window};

use crate::shell::desktop::{PickerRequest, pick_dialog_task};
use crate::shell::workflow::{commit_user_settings_update_task, delay_task};

use super::game_files;
use super::state::ScanLocationField;
use super::{Effect, Message, ScanWorkspace};

/// Idle window for coalescing burst OS `FileDropped` events into one acknowledgement strip.
pub const DROP_COALESCE_DELAY: Duration = Duration::from_millis(150);

/// Duration the non-blocking Targeted Queue acknowledgement strip remains visible.
pub const QUEUE_NOTICE_AUTO_CLEAR_DELAY: Duration = Duration::from_secs(5);

/// Single-use, `Clone`-able message transport for non-`Clone` continuations such as
/// [`PendingRecoveryWithPrompt`].
///
/// Cloning shares the same underlying `Option<T>`, so `.take()` succeeds at most once across the
/// entire process — preserving ADR-0009's single-use continuation invariant.
pub struct OneShot<T>(Arc<Mutex<Option<T>>>);

impl<T> OneShot<T> {
    /// Wraps `value` for one-shot extraction.
    #[must_use]
    pub fn new(value: T) -> Self {
        Self(Arc::new(Mutex::new(Some(value))))
    }

    /// Extracts the contained value once; every subsequent call returns `None`.
    pub fn take(&self) -> Option<T> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}

impl<T> Clone for OneShot<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> fmt::Debug for OneShot<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let present = self.0.lock().map(|guard| guard.is_some()).unwrap_or(false);
        f.debug_tuple("OneShot")
            .field(&if present { "<present>" } else { "<taken>" })
            .finish()
    }
}

/// Pure, cloneable terminal outcome projected from a completed [`RunResult`].
#[derive(Debug, Clone, PartialEq)]
pub struct CrashLogScanTerminal {
    pub status: CrashLogScanRunStatus,
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub unsolved: usize,
    pub cancelled: usize,
    pub terminal_percent: f32,
    pub report_paths: Vec<PathBuf>,
    pub lines: Vec<DisplayLine>,
    pub is_clean_completed: bool,
}

/// Streamed items emitted by [`run_crash_log_scan_stream`] and [`settle_pending_recovery_stream`].
#[derive(Debug, Clone)]
pub enum CrashLogScanStreamEvent {
    /// Diagnostics produced by `classic_scan_launch::prepare_launch` before execution started.
    LaunchDiagnostics(Vec<DisplayLine>),
    /// `prepare_launch` failed before a run could begin.
    LaunchFailed(String),
    /// Live Crash Log Scan Run progress event delivered from the observer channel.
    Event(Box<Event>),
    /// Run paused on malformed Local Ignore YAML Data and offered a single-use recovery bundle.
    RecoveryRequired {
        pending: OneShot<PendingRecoveryWithPrompt>,
        run_message: Option<String>,
    },
    /// Run reached a terminal [`RunResult`] (directly or after `PendingRecovery::settle`).
    Completed(CrashLogScanTerminal),
    /// Run failed with a core-rendered infrastructure or resume error.
    Failed { lines: Vec<DisplayLine> },
}

/// Unbounded-channel observer bridge that never stalls the scan engine under UI frame backpressure.
struct UnboundedChannelObserver {
    tx: tokio::sync::mpsc::UnboundedSender<Event>,
}

impl Observer for UnboundedChannelObserver {
    fn on_event(&mut self, event: Event) -> Result<(), ObserverDeliveryFailure> {
        self.tx
            .send(event)
            .map_err(|_| ObserverDeliveryFailure::new("UI scan event receiver closed"))
    }
}

/// Projects a terminal [`RunResult`] (after [`take_pending_recovery`] has already been called)
/// into its ADR-0007 rendered Display Content and two-tier summary classification.
#[must_use]
pub fn project_terminal_run_result(result: &RunResult) -> CrashLogScanTerminal {
    let mut lines = render_run_result(result);

    if let Some(setup) = result.setup.as_ref() {
        lines.extend(render_setup_result(setup));
    }

    if result.observer_delivery_failure.is_some() {
        lines.push(render_observer_delivery_failure(
            ObserverFailurePolicy::CancelRun,
        ));
    }

    let report_paths: Vec<PathBuf> = result
        .logs
        .iter()
        .filter_map(|log| log.autoscan_report.clone())
        .collect();

    let has_warnings_or_errors = result.failed > 0
        || result.observer_delivery_failure.is_some()
        || lines.iter().any(|line| {
            matches!(
                line.severity,
                DisplaySeverity::Warning | DisplaySeverity::Failure
            )
        })
        || result
            .installed_yaml_data
            .as_ref()
            .is_some_and(|data| !render_installed_yaml_data_warning(data).is_empty());

    let is_clean_completed =
        result.status == CrashLogScanRunStatus::Completed && !has_warnings_or_errors;

    CrashLogScanTerminal {
        status: result.status,
        total: result.total,
        succeeded: result.succeeded,
        failed: result.failed,
        unsolved: result.unsolved,
        cancelled: result.cancelled,
        terminal_percent: ScanProgressTracker::terminal_percent(result) as f32,
        report_paths,
        lines,
        is_clean_completed,
    }
}

/// Streams a complete Crash Log Scan Run (`prepare_launch` in `spawn_blocking` -> `execute`
/// bridged with `tokio::sync::mpsc::unbounded_channel` + `tokio::select!`).
pub fn run_crash_log_scan_stream(
    classic_root: PathBuf,
    intent: CrashLogScanIntent,
    overrides: CrashLogScanLaunchOverrides,
    cancellation: Cancellation,
) -> impl futures::Stream<Item = CrashLogScanStreamEvent> {
    iced::stream::channel(64, async move |mut output| {
        let launch_outcome =
            tokio::task::spawn_blocking(move || prepare_launch(&classic_root, intent, &overrides))
                .await;

        let launch_request = match launch_outcome {
            Ok(Ok(req)) => req,
            Ok(Err(err)) => {
                let _ = output
                    .send(CrashLogScanStreamEvent::LaunchFailed(err.to_string()))
                    .await;
                return;
            }
            Err(join_err) => {
                let _ = output
                    .send(CrashLogScanStreamEvent::LaunchFailed(format!(
                        "Crash Log Scan Launch worker failed: {join_err}"
                    )))
                    .await;
                return;
            }
        };

        let (request, diagnostics) = launch_request.into_parts();
        if !diagnostics.is_empty() {
            let rendered = render_launch_diagnostics(&diagnostics);
            if output
                .send(CrashLogScanStreamEvent::LaunchDiagnostics(rendered))
                .await
                .is_err()
            {
                return;
            }
        }

        let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel::<Event>();
        let mut observer = UnboundedChannelObserver { tx: event_tx };
        let mut consumer_closed = false;

        let run_result = {
            let run_fut = execute_scan_run(
                request,
                &cancellation,
                Some(&mut observer),
                ObserverFailurePolicy::CancelRun,
            );
            tokio::pin!(run_fut);

            loop {
                tokio::select! {
                    biased;
                    maybe_event = event_rx.recv(), if !consumer_closed => {
                        if let Some(event) = maybe_event
                            && output
                                .send(CrashLogScanStreamEvent::Event(Box::new(event)))
                                .await
                                .is_err()
                        {
                            consumer_closed = true;
                            event_rx.close();
                        }
                    }
                    result = &mut run_fut => {
                        break result;
                    }
                }
            }
        };

        // Close sender and drain every buffered progress event BEFORE emitting the terminal item.
        drop(observer);
        if !consumer_closed {
            while let Some(event) = event_rx.recv().await {
                if output
                    .send(CrashLogScanStreamEvent::Event(Box::new(event)))
                    .await
                    .is_err()
                {
                    return;
                }
            }
        } else {
            return;
        }

        match run_result {
            Ok(mut result) => {
                // Contract rule: ALWAYS take_pending_recovery BEFORE rendering Display Content.
                if let Some(pending) = take_pending_recovery(&mut result) {
                    let _ = output
                        .send(CrashLogScanStreamEvent::RecoveryRequired {
                            pending: OneShot::new(pending),
                            run_message: result.message.clone(),
                        })
                        .await;
                } else {
                    let terminal = project_terminal_run_result(&result);
                    let _ = output
                        .send(CrashLogScanStreamEvent::Completed(terminal))
                        .await;
                }
            }
            Err(infra_err) => {
                let lines = render_infrastructure_error(&infra_err);
                let _ = output.send(CrashLogScanStreamEvent::Failed { lines }).await;
            }
        }
    })
}

/// Streams settling a paused [`PendingRecoveryWithPrompt`] once with `decision` (or `None` to
/// abandon cleanly without touching malformed Local Ignore YAML).
pub fn settle_pending_recovery_stream(
    pending: PendingRecoveryWithPrompt,
    decision: Option<LocalIgnoreRecoveryDecision>,
) -> impl futures::Stream<Item = CrashLogScanStreamEvent> {
    iced::stream::channel(64, async move |mut output| {
        let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel::<Event>();
        let mut observer = UnboundedChannelObserver { tx: event_tx };
        let mut consumer_closed = false;

        let settle_result = {
            let settle_fut = pending.settle(
                decision,
                Some(&mut observer),
                ObserverFailurePolicy::CancelRun,
            );
            tokio::pin!(settle_fut);

            loop {
                tokio::select! {
                    biased;
                    maybe_event = event_rx.recv(), if !consumer_closed => {
                        if let Some(event) = maybe_event
                            && output
                                .send(CrashLogScanStreamEvent::Event(Box::new(event)))
                                .await
                                .is_err()
                        {
                            consumer_closed = true;
                            event_rx.close();
                        }
                    }
                    result = &mut settle_fut => {
                        break result;
                    }
                }
            }
        };

        // Drain all buffered events before emitting the settled terminal result.
        drop(observer);
        if !consumer_closed {
            while let Some(event) = event_rx.recv().await {
                if output
                    .send(CrashLogScanStreamEvent::Event(Box::new(event)))
                    .await
                    .is_err()
                {
                    return;
                }
            }
        } else {
            return;
        }

        match settle_result {
            Ok(settled) => {
                let run_result = RunResult::from(settled);
                let terminal = project_terminal_run_result(&run_result);
                let _ = output
                    .send(CrashLogScanStreamEvent::Completed(terminal))
                    .await;
            }
            Err(resume_err) => {
                let lines = render_resume_error(&resume_err);
                let _ = output.send(CrashLogScanStreamEvent::Failed { lines }).await;
            }
        }
    })
}

/// Builds an Iced [`Task::run`] driving [`run_crash_log_scan_stream`].
pub fn crash_log_scan_task<M, F>(
    classic_root: PathBuf,
    intent: CrashLogScanIntent,
    overrides: CrashLogScanLaunchOverrides,
    cancellation: Cancellation,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: Fn(CrashLogScanStreamEvent) -> M + Send + 'static,
{
    Task::run(
        run_crash_log_scan_stream(classic_root, intent, overrides, cancellation),
        map,
    )
}

/// Builds an Iced [`Task::run`] driving [`settle_pending_recovery_stream`].
pub fn settle_pending_recovery_task<M, F>(
    pending: PendingRecoveryWithPrompt,
    decision: Option<LocalIgnoreRecoveryDecision>,
    map: F,
) -> Task<M>
where
    M: Send + 'static,
    F: Fn(CrashLogScanStreamEvent) -> M + Send + 'static,
{
    Task::run(settle_pending_recovery_stream(pending, decision), map)
}

/// Executes a single pure [`Effect`] emitted by [`ScanWorkspace::reduce`], returning an Iced
/// [`Task`] scoped to [`Message`].
pub fn execute(
    workspace: &mut ScanWorkspace,
    settings: &UserSettings,
    window_id: Option<window::Id>,
    effect: Effect,
) -> Task<Message> {
    match effect {
        Effect::PersistScanLocation {
            field,
            classic_root,
            base_settings,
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
            commit_user_settings_update_task(classic_root, *base_settings, update, move |outcome| {
                Message::LocationPersisted {
                    field,
                    result: outcome.into_simple_result().map(Box::new),
                }
            })
        }
        Effect::RunCrashLogScan {
            classic_root,
            intent,
            overrides,
        } => {
            let cancellation = workspace.active_cancellation().cloned().unwrap_or_default();
            crash_log_scan_task(
                classic_root,
                intent,
                overrides,
                cancellation,
                Message::CrashLogScanStream,
            )
        }
        Effect::SettleLocalIgnoreRecovery { decision } => {
            let Some(pending) = workspace.take_staged_recovery_settlement() else {
                return Task::none();
            };
            settle_pending_recovery_task(pending, decision, Message::CrashLogScanStream)
        }
        Effect::RunGameFilesScan { classic_root } => {
            let intake = game_files::build_game_setup_intake(&classic_root, settings);
            game_files::game_files_scan_task(classic_root, intake, Message::GameFilesScanFinished)
        }
        Effect::PickLocationFolder {
            field,
            title,
            initial_dir,
        } => pick_dialog_task(
            window_id,
            PickerRequest::folder(title, initial_dir),
            move |result| Message::LocationFolderPicked {
                field,
                path: result.into_single(),
            },
        ),
        Effect::PickTargetedFiles { title, initial_dir } => pick_dialog_task(
            window_id,
            PickerRequest::multiple_files(title, initial_dir, "Crash Logs (*.log)", &["log"]),
            |result| Message::TargetedFilesPicked(result.into_multiple()),
        ),
        Effect::ScheduleDropCoalesceFlush { generation } => delay_task(
            DROP_COALESCE_DELAY,
            Message::FlushDropAcknowledgement(generation),
        ),
        Effect::ScheduleQueueNoticeClear { generation } => delay_task(
            QUEUE_NOTICE_AUTO_CLEAR_DELAY,
            Message::ClearQueueNotice(generation),
        ),
    }
}

#[cfg(test)]
#[path = "workflow_tests.rs"]
mod tests;
