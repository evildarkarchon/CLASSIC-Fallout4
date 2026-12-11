//! Private execution engine for Crash Log Scan Runs.
//!
//! Depends strictly one-way on `types` and `intake` (plus `test_support` under
//! `#[cfg(test)]`), operating directly on `types::Request`, `types::Event`,
//! `types::LogResult`, `types::SettledRunResult`, `types::InfrastructureError`,
//! and `types::Cancellation` without shadow structs or translation glue.

use super::intake::{CrashLogScanIntake, CrashLogScanOptions, ScanReadyAnalysis};
use super::types::{
    Cancellation, Configuration, CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource,
    CrashLogScanRejectedInput, CrashLogScanSetupCheck, CrashLogScanSetupContext,
    CrashLogScanSetupPathUpdate, CrashLogScanSetupResult, Event, InfrastructureError,
    InfrastructureErrorStage, InstalledYamlDataRunData, LocalIgnoreRecoveryDecision,
    LogDisposition, LogEvent, LogFailure, LogFailureStage, LogResult, Observer,
    ObserverDeliveryFailure, ObserverFailurePolicy, Request, ResumeError, RunStatus,
    SettledRunResult, StandardUnsolvedLogsIntent, project_local_ignore_reset_conflict,
    project_local_ignore_reset_error,
};
use crate::error::{Result, ScanLogError};
use crate::log_collection::{LogCollector, resolve_targeted_inputs_excluding_simplified_logs};
use crate::orchestrator::resolve_batch_concurrency;
use crate::report::autoscan_report_path;
use crate::simplified_logs::{is_inside_simplified_logs, simplified_logs_directory};
use crate::{AnalysisResult, ConfigIssue, OrchestratorCore, ScanProgressPhase};
#[cfg(test)]
use classic_config_core::{InstalledYamlDataLoadError, load_installed_yaml_data_with_env};
use classic_config_core::{
    InstalledYamlDataLoadOutcome, InstalledYamlDataLoadRequest, LocalIgnoreRecoveryPlan,
    LocalIgnoreResetOutcome, load_installed_yaml_data_in_version_registry_scope,
};
use classic_database_core::DatabasePool;
use classic_file_io_core::FileHashScope;
use classic_scangame_core::resolve_xse_folder_for_scan_in_scopes;
use classic_scangame_core::{
    ConfigFileCache, GameSetupCheckState, GameSetupIntake, GameSetupIntakeResult, ModIniScanner,
};
use classic_shared_core::yaml::YamlFileCacheScope;
use classic_version_registry_core::VersionRegistryScope;
use std::collections::VecDeque;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

#[cfg(test)]
use super::test_support::{InfrastructureFault, ScanRunTestHooks};

const CANCELLED_BY_USER_MESSAGE: &str = "Cancelled by user";

/// Delivers events to an optional observer under one [`ObserverFailurePolicy`].
///
/// Owns the "first failure wins, then stop delivering" rule so execution and settling cannot
/// drift apart on it.
struct ObserverDispatch<'observer, 'control> {
    observer: Option<&'observer mut dyn Observer>,
    policy: ObserverFailurePolicy,
    cancellation: &'control Cancellation,
    failure: Option<ObserverDeliveryFailure>,
}

impl<'observer, 'control> ObserverDispatch<'observer, 'control> {
    fn new(
        observer: Option<&'observer mut dyn Observer>,
        policy: ObserverFailurePolicy,
        cancellation: &'control Cancellation,
    ) -> Self {
        Self {
            observer,
            policy,
            cancellation,
            failure: None,
        }
    }

    /// Delivers `event` unless the observer is absent or has already failed.
    fn emit(&mut self, event: Event) {
        if self.failure.is_some() {
            return;
        }
        let Some(observer) = self.observer.as_deref_mut() else {
            return;
        };
        if let Err(failure) = observer.on_event(event) {
            self.failure = Some(failure);
            if self.policy == ObserverFailurePolicy::CancelRun {
                self.cancellation.cancel();
            }
        }
    }

    /// Returns the first delivery failure, if any.
    fn into_failure(self) -> Option<ObserverDeliveryFailure> {
        self.failure
    }
}

/// Prepared execution state shared by initial Ready runs and recovery continuations.
pub(super) struct PreparedRun {
    ready: ScanReadyAnalysis,
    discovery: CrashLogScanDiscoveryResult,
    setup: Option<Arc<CrashLogScanSetupResult>>,
    installed_yaml_data: InstalledYamlDataRunData,
    unsolved_logs: Option<StandardUnsolvedLogsIntent>,
    max_concurrent: Option<usize>,
    #[cfg(test)]
    test_hooks: ScanRunTestHooks,
}

/// Private state retained behind one opaque, process-local continuation.
pub(super) struct PreparedContinuation {
    recovery_plan: LocalIgnoreRecoveryPlan,
    prepared: PreparedRun,
}

/// Opaque, process-local, non-cloneable continuation for one paused scan run.
///
/// Crate-private: the only way to answer a paused run is `PendingRecovery::settle`, which owns
/// one of these. The separate resume and abandon entry points and the optional continuation field
/// that once exposed it were removed on every surface (ADR-0009).
pub(super) struct CrashLogScanRunContinuation {
    state: Mutex<Option<PreparedContinuation>>,
    /// The control of the run this continuation paused, which every claim runs under.
    run_cancellation: Cancellation,
}

impl fmt::Debug for CrashLogScanRunContinuation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let consumed = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_none();
        formatter
            .debug_struct("CrashLogScanRunContinuation")
            .field("consumed", &consumed)
            .finish_non_exhaustive()
    }
}

impl CrashLogScanRunContinuation {
    fn new(state: PreparedContinuation, run_cancellation: Cancellation) -> Self {
        Self {
            state: Mutex::new(Some(state)),
            run_cancellation,
        }
    }

    pub(super) const fn cancellation(&self) -> &Cancellation {
        &self.run_cancellation
    }

    /// Atomically claims this continuation and resumes the retained run once.
    ///
    /// Runs under the paused run's own control. Cancellation is checked after the one-shot claim
    /// but before the recovery plan is consumed, so a cancelled resume returns the normal
    /// cancelled-after-discovery result without analysis. Reset To Default then runs as one
    /// synchronous non-interruptible transaction; cancellation observed after that transaction
    /// returns the same normal cancelled result after preserving its durable backup and
    /// replacement.
    ///
    /// # Errors
    ///
    /// Returns [`ResumeError::ContinuationConsumed`] for sequential or concurrent replay, a typed
    /// Local Ignore reset conflict/backup/replacement failure, or [`ResumeError::Infrastructure`]
    /// when the resumed run cannot produce a terminal result.
    pub(super) async fn resume(
        &self,
        decision: LocalIgnoreRecoveryDecision,
        observer: Option<&mut dyn Observer>,
        observer_failure_policy: ObserverFailurePolicy,
    ) -> std::result::Result<SettledRunResult, ResumeError> {
        let cancellation = &self.run_cancellation;
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .ok_or(ResumeError::ContinuationConsumed)?;

        if cancellation.is_cancelled() {
            return Ok(cancelled_after_discovery(state.prepared.discovery, None));
        }

        let PreparedContinuation {
            recovery_plan,
            mut prepared,
        } = state;
        let (snapshot, installed_yaml_data, reset_completed) = match decision {
            LocalIgnoreRecoveryDecision::ProceedWithoutIgnore => {
                let snapshot = recovery_plan.proceed_without_ignore();
                let installed_yaml_data = InstalledYamlDataRunData::from_snapshot(&snapshot);
                (snapshot, installed_yaml_data, false)
            }
            LocalIgnoreRecoveryDecision::ResetToDefault => {
                #[cfg(test)]
                prepared
                    .test_hooks
                    .enter_local_ignore_reset_critical_section();
                match recovery_plan.reset_to_default() {
                    Ok(LocalIgnoreResetOutcome::Reset(reset)) => {
                        let installed_yaml_data =
                            InstalledYamlDataRunData::from_reset_result(&reset);
                        (reset.into_snapshot(), installed_yaml_data, true)
                    }
                    Ok(LocalIgnoreResetOutcome::Conflict(conflict)) => {
                        return Err(ResumeError::LocalIgnoreResetConflict(
                            project_local_ignore_reset_conflict(conflict),
                        ));
                    }
                    Err(error) => {
                        return Err(project_local_ignore_reset_error(error));
                    }
                }
            }
        };

        if reset_completed && cancellation.is_cancelled() {
            // Cancellation won the race, but the reset transaction had already completed: the
            // malformed `CLASSIC Ignore.yaml` is replaced on disk and its byte-exact backup exists.
            // Carry the reset receipt into the cancelled result so frontends can still tell the
            // user what changed and where the backup went.
            return Ok(cancelled_after_discovery(
                prepared.discovery,
                Some(installed_yaml_data),
            ));
        }

        let snapshot = Arc::new(snapshot);
        prepared
            .ready
            .apply_recovered_installed_yaml_data_snapshot(snapshot);
        prepared.installed_yaml_data = installed_yaml_data;

        let mut dispatch = ObserverDispatch::new(observer, observer_failure_policy, cancellation);
        let run_outcome = execute_prepared_scan_run(prepared, cancellation, &mut dispatch).await;
        let observer_delivery_failure = dispatch.into_failure();
        let mut result = run_outcome.map_err(|error| {
            ResumeError::Infrastructure(
                error.with_observer_delivery_failure(observer_delivery_failure.clone()),
            )
        })?;
        result.observer_delivery_failure = observer_delivery_failure;
        Ok(result)
    }

    /// Abandons this paused Crash Log Scan Run without performing any recovery.
    ///
    /// Requests cancellation on the run's own control, then claims the continuation with a
    /// placeholder decision that is never applied because cancellation short-circuits ahead
    /// of every recovery stage.
    pub(super) async fn abandon(
        &self,
        observer: Option<&mut dyn Observer>,
    ) -> std::result::Result<SettledRunResult, ResumeError> {
        self.run_cancellation.cancel();
        self.resume(
            LocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
            observer,
            ObserverFailurePolicy::ContinueRun,
        )
        .await
    }
}

/// Shared execution implementation for the public contract and its request-scoped test harness.
#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_inner(
    request: Request,
    version_registry: VersionRegistryScope,
    file_hash: FileHashScope,
    yaml_file_cache: YamlFileCacheScope,
    cancellation: &Cancellation,
    observer: Option<&mut dyn Observer>,
    observer_failure_policy: ObserverFailurePolicy,
    #[cfg(test)] test_hooks: ScanRunTestHooks,
) -> std::result::Result<(SettledRunResult, Option<CrashLogScanRunContinuation>), InfrastructureError>
{
    #[cfg(test)]
    if let Some(error) = test_hooks.infrastructure_failure(InfrastructureFault::RequestValidation) {
        return Err(InfrastructureError::request_validation(
            error.to_string(),
            None,
        ));
    }

    if request.configuration().max_concurrent == Some(0) {
        return Err(InfrastructureError::request_validation(
            "max_concurrent must be greater than zero when supplied",
            None,
        ));
    }

    let mut dispatch = ObserverDispatch::new(observer, observer_failure_policy, cancellation);
    let outcome = execute_validated(
        request,
        version_registry,
        file_hash,
        yaml_file_cache,
        cancellation,
        &mut dispatch,
        #[cfg(test)]
        test_hooks,
    )
    .await;
    let observer_delivery_failure = dispatch.into_failure();
    let (mut result, mut continuation) = outcome
        .map_err(|error| error.with_observer_delivery_failure(observer_delivery_failure.clone()))?;
    result.observer_delivery_failure = observer_delivery_failure;

    if result.observer_delivery_failure.is_some()
        && let Some(paused_continuation) = continuation.take()
    {
        let abandoned =
            abandon_after_delivery_failure(paused_continuation, result.observer_delivery_failure)
                .await?;
        return Ok((abandoned, None));
    }

    Ok((result, continuation))
}

#[allow(clippy::too_many_arguments)]
async fn execute_validated(
    request: Request,
    version_registry: VersionRegistryScope,
    file_hash: FileHashScope,
    yaml_file_cache: YamlFileCacheScope,
    cancellation: &Cancellation,
    dispatch: &mut ObserverDispatch<'_, '_>,
    #[cfg(test)] test_hooks: ScanRunTestHooks,
) -> std::result::Result<(SettledRunResult, Option<CrashLogScanRunContinuation>), InfrastructureError>
{
    let discovery_path = discovery_relevant_path(&request);
    #[cfg(test)]
    if let Some(error) = test_hooks.infrastructure_failure(InfrastructureFault::Discovery) {
        return Err(InfrastructureError::new(
            InfrastructureErrorStage::Discovery,
            discovery_path,
            error.to_string(),
        ));
    }

    if cancellation.is_cancelled() {
        return Ok((cancelled_before_discovery(), None));
    }

    let Some(discovery) =
        discover_scan_source(&request, &version_registry, &yaml_file_cache, cancellation)
            .await
            .map_err(|error| {
                InfrastructureError::new(
                    InfrastructureErrorStage::Discovery,
                    discovery_path,
                    error.to_string(),
                )
            })?
    else {
        return Ok((cancelled_before_discovery(), None));
    };

    dispatch.emit(Event::DiscoveryCompleted(discovery.clone()));
    if discovery.accepted_logs.is_empty() {
        return Ok((no_logs_found(discovery), None));
    }
    if cancellation.is_cancelled() {
        return Ok((cancelled_after_discovery(discovery, None), None));
    }

    let (configuration, setup_context, unsolved_logs) = match request {
        Request::Standard(standard) => (
            standard.configuration,
            standard.setup.into_context(),
            Some(standard.unsolved_logs),
        ),
        Request::Targeted(targeted) => {
            (targeted.configuration, targeted.setup.into_context(), None)
        }
    };

    let fcx_mode = setup_context.is_some();
    let intake_path = setup_context
        .as_ref()
        .and_then(|context| context.game_root.clone())
        .or_else(|| Some(configuration.installation_root.join("CLASSIC Data")));
    #[cfg(test)]
    if let Some(error) = test_hooks.infrastructure_failure(InfrastructureFault::Intake) {
        return Err(InfrastructureError::new(
            InfrastructureErrorStage::Intake,
            intake_path,
            error.to_string(),
        ));
    }

    let (setup, setup_failed) = evaluate_setup_for_scan(
        &configuration,
        fcx_mode,
        setup_context.as_ref(),
        &file_hash,
        &version_registry,
    )
    .map_err(|error| {
        InfrastructureError::new(
            InfrastructureErrorStage::Intake,
            intake_path.clone(),
            error.to_string(),
        )
    })?;
    if setup_failed {
        let message = setup
            .as_ref()
            .and_then(|setup| setup.message.clone())
            .unwrap_or_else(|| "Crash Log Scan setup failed".to_string());
        return Ok((setup_failed_result(discovery, setup, message), None));
    }

    let mut scan_facts = configuration.scan_facts;
    match &unsolved_logs {
        Some(StandardUnsolvedLogsIntent::MoveToCustom(path)) => {
            scan_facts.unsolved_logs_destination = Some(path.clone());
        }
        Some(StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault) => {}
        Some(StandardUnsolvedLogsIntent::LeaveInPlace) | None => {
            // Intake validates configured destinations eagerly, so omit this fact
            // when the accepted run intent guarantees relocation cannot occur.
            scan_facts.unsolved_logs_destination = None;
        }
    }

    let options = CrashLogScanOptions::new(
        configuration.options.show_formid_values,
        fcx_mode,
        configuration.options.simplify_logs,
    );
    let load_request = InstalledYamlDataLoadRequest {
        installation_root: configuration.installation_root.clone(),
        game: configuration.game,
        selected_game_version: configuration.game_version.clone(),
    };
    let installed_yaml_data_path = configuration.installation_root.join("CLASSIC Data");
    #[cfg(test)]
    let installed_outcome =
        load_installed_yaml_data_for_run(load_request, &version_registry, &test_hooks);
    #[cfg(not(test))]
    let installed_outcome =
        load_installed_yaml_data_in_version_registry_scope(load_request, &version_registry);
    let installed_outcome = installed_outcome.map_err(|error| {
        InfrastructureError::new(
            InfrastructureErrorStage::Intake,
            Some(installed_yaml_data_path),
            ScanLogError::ConfigError(error.to_string()).to_string(),
        )
    })?;

    match installed_outcome {
        InstalledYamlDataLoadOutcome::Ready(snapshot) => {
            let snapshot = Arc::new(snapshot);
            let installed_yaml_data = InstalledYamlDataRunData::from_snapshot(&snapshot);
            let ready = CrashLogScanIntake::from_installed_yaml_data(
                snapshot,
                configuration.installation_root,
                configuration.game_version,
                options,
            )
            .with_scan_facts(scan_facts)
            .with_version_registry_scope(version_registry)
            .prepare()
            .map_err(|error| {
                InfrastructureError::new(
                    InfrastructureErrorStage::Intake,
                    intake_path,
                    error.to_string(),
                )
            })?;
            let prepared = PreparedRun {
                ready,
                discovery,
                setup: setup.map(Arc::new),
                installed_yaml_data,
                unsolved_logs,
                max_concurrent: configuration.max_concurrent,
                #[cfg(test)]
                test_hooks,
            };
            let result = execute_prepared_scan_run(prepared, cancellation, dispatch).await?;
            Ok((result, None))
        }
        InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(recovery_plan) => {
            let installed_yaml_data = InstalledYamlDataRunData::from_recovery_plan(&recovery_plan);
            let ready = CrashLogScanIntake::from_recovery_snapshot(
                recovery_plan.snapshot_for_scan_preparation(),
                configuration.installation_root,
                configuration.game_version,
                options,
            )
            .with_scan_facts(scan_facts)
            .with_version_registry_scope(version_registry)
            .prepare()
            .map_err(|error| {
                InfrastructureError::new(
                    InfrastructureErrorStage::Intake,
                    intake_path,
                    error.to_string(),
                )
            })?;
            let prepared = PreparedRun {
                ready,
                discovery,
                setup: setup.map(Arc::new),
                installed_yaml_data,
                unsolved_logs,
                max_concurrent: configuration.max_concurrent,
                #[cfg(test)]
                test_hooks,
            };
            let paused = local_ignore_recovery_required_result(
                prepared.discovery.clone(),
                prepared.setup.as_deref().cloned(),
                prepared.installed_yaml_data.clone(),
            );
            let continuation = CrashLogScanRunContinuation::new(
                PreparedContinuation {
                    recovery_plan,
                    prepared,
                },
                cancellation.clone(),
            );
            Ok((paused, Some(continuation)))
        }
    }
}

/// Abandons a pending recovery whose run already failed to deliver an observer event.
///
/// The frontend that would answer the recovery prompt has lost its view of the run, so leaving
/// the continuation for it risks the continuation being dropped un-abandoned. Rust settles it
/// without a decision instead: the run's own control is cancelled and the run finishes cancelled
/// after discovery with no filesystem work, under either [`ObserverFailurePolicy`].
async fn abandon_after_delivery_failure(
    continuation: CrashLogScanRunContinuation,
    observer_delivery_failure: Option<ObserverDeliveryFailure>,
) -> std::result::Result<SettledRunResult, InfrastructureError> {
    let mut abandoned = continuation.abandon(None).await.map_err(|error| {
        InfrastructureError::new(
            InfrastructureErrorStage::InternalInvariant,
            None,
            format!("abandoning a pending recovery after observer delivery failed: {error}"),
        )
        .with_observer_delivery_failure(observer_delivery_failure.clone())
    })?;
    abandoned.observer_delivery_failure = observer_delivery_failure;
    Ok(abandoned)
}

/// Runs database access, scheduling, analysis, and durable finalization from prepared intake.
async fn execute_prepared_scan_run(
    prepared: PreparedRun,
    cancellation: &Cancellation,
    dispatch: &mut ObserverDispatch<'_, '_>,
) -> std::result::Result<SettledRunResult, InfrastructureError> {
    let PreparedRun {
        ready,
        discovery,
        setup,
        installed_yaml_data,
        unsolved_logs,
        max_concurrent,
        #[cfg(test)]
        test_hooks,
    } = prepared;
    let database_path = ready.formid_readiness().database_paths().first().cloned();
    #[cfg(test)]
    if let Some(error) =
        test_hooks.infrastructure_failure(InfrastructureFault::FormIdDatabaseAccess)
    {
        return Err(execution_error(error, database_path));
    }
    #[cfg(test)]
    if let Some(error) = test_hooks.infrastructure_failure(InfrastructureFault::Initialization) {
        return Err(execution_error(error, database_path));
    }

    let effective_concurrency = resolve_batch_concurrency(
        discovery.accepted_logs.len(),
        normalize_scan_run_concurrency(max_concurrent),
    )
    .min(discovery.accepted_logs.len());
    dispatch.emit(Event::EffectiveConcurrencySelected {
        effective_concurrency,
    });

    let logs = run_scheduled(
        &ready,
        setup.clone(),
        discovery.accepted_logs.clone(),
        unsolved_logs.as_ref(),
        effective_concurrency,
        cancellation,
        dispatch,
        #[cfg(test)]
        &test_hooks,
    )
    .await
    .map_err(|error| execution_error(error, database_path.clone()))?;

    #[cfg(test)]
    if let Some(error) = test_hooks.infrastructure_failure(InfrastructureFault::InternalInvariant) {
        return Err(execution_error(error, database_path));
    }

    Ok(settled_from_logs(
        discovery,
        setup.as_deref().cloned(),
        installed_yaml_data,
        effective_concurrency,
        logs,
    ))
}

/// Loads Installed YAML Data with a request-scoped cache environment for deterministic tests.
#[cfg(test)]
fn load_installed_yaml_data_for_run(
    request: InstalledYamlDataLoadRequest,
    version_registry: &VersionRegistryScope,
    hooks: &ScanRunTestHooks,
) -> std::result::Result<InstalledYamlDataLoadOutcome, InstalledYamlDataLoadError> {
    let Some(cache_root) = hooks.yaml_cache_root() else {
        return load_installed_yaml_data_in_version_registry_scope(request, version_registry);
    };
    let cache_root = cache_root.to_string_lossy().into_owned();
    load_installed_yaml_data_with_env(request, move |name| match name {
        #[cfg(target_os = "windows")]
        "LOCALAPPDATA" => Some(cache_root.clone()),
        #[cfg(not(target_os = "windows"))]
        "XDG_CACHE_HOME" => Some(cache_root.clone()),
        _ => None,
    })
}

/// Returns the most useful path for a failure while discovering the requested source.
fn discovery_relevant_path(request: &Request) -> Option<PathBuf> {
    match request {
        Request::Standard(standard) => Some(standard.source.base_directory.clone()),
        Request::Targeted(targeted) => targeted.source.inputs.first().cloned(),
    }
}

/// Classifies failures after intake at the exact execution boundary that produced them.
fn execution_error(error: ScanLogError, database_path: Option<PathBuf>) -> InfrastructureError {
    let (stage, path) = match &error {
        ScanLogError::InvalidInput(_) | ScanLogError::ValidationError(_) => {
            (InfrastructureErrorStage::RequestValidation, None)
        }
        ScanLogError::DatabaseError(_) => (
            InfrastructureErrorStage::FormIdDatabaseAccess,
            database_path,
        ),
        ScanLogError::Internal(_) => (InfrastructureErrorStage::InternalInvariant, None),
        ScanLogError::IoError(_)
        | ScanLogError::FileIOError(_)
        | ScanLogError::ConfigError(_)
        | ScanLogError::ParseError(_)
        | ScanLogError::InvalidFormID(_)
        | ScanLogError::AnalysisError(_)
        | ScanLogError::RegexError(_)
        | ScanLogError::PatternError(_)
        | ScanLogError::ReportError(_)
        | ScanLogError::GpuError(_) => (InfrastructureErrorStage::Initialization, None),
    };
    InfrastructureError::new(stage, path, error.to_string())
}

/// One phase notification produced by an admitted single-log analysis.
struct ScheduledLogPhase {
    discovery_index: usize,
    crash_log: PathBuf,
    phase: ScanProgressPhase,
}

/// Internal engine for one admitted log's analysis and durable finalization.
///
/// Holds shared ownership rather than borrows so each admitted log can run as its
/// own `'static` blocking task (audit S5): parsing and every analyzer are synchronous
/// between awaits, so polling all logs from one task confined that CPU work to the
/// single thread driving the run.
#[derive(Clone)]
struct SingleLogAnalysisEngine {
    orchestrator: Arc<OrchestratorCore>,
    unsolved_logs_destination: Option<Arc<Path>>,
    /// Where Simplify Logs copies go; `None` when Simplify Logs is off.
    simplified_logs_directory: Option<Arc<Path>>,
    #[cfg(test)]
    test_hooks: Arc<ScanRunTestHooks>,
}

impl SingleLogAnalysisEngine {
    /// Analyzes and finalizes one admitted Crash Log without consulting cancellation again.
    async fn analyze_and_finalize(
        self,
        discovery_index: usize,
        crash_log: PathBuf,
        phase_tx: mpsc::UnboundedSender<ScheduledLogPhase>,
    ) -> LogResult {
        let log_path = crash_log.to_string_lossy().to_string();
        #[cfg(test)]
        if let Some(delay) = self.test_hooks.analysis_delay(discovery_index) {
            tokio::time::sleep(delay).await;
        }
        #[cfg(test)]
        let injected_result = self
            .test_hooks
            .analysis_failure(discovery_index)
            .map(|message| AnalysisResult::failure(log_path.clone(), message.to_string()));
        #[cfg(not(test))]
        let injected_result: Option<AnalysisResult> = None;
        let result = if let Some(result) = injected_result {
            result
        } else {
            match self
                .orchestrator
                .process_log_with_progress(log_path.clone(), |phase| {
                    let _ = phase_tx.send(ScheduledLogPhase {
                        discovery_index,
                        crash_log: crash_log.clone(),
                        phase,
                    });
                })
                .await
            {
                Ok(result) => result,
                Err(error) => AnalysisResult::failure(log_path, error.to_string()),
            }
        };

        finalize_log_outcome(
            discovery_index,
            result,
            self.unsolved_logs_destination.as_deref(),
            self.simplified_logs_directory.as_deref(),
            &self.orchestrator,
            #[cfg(test)]
            &self.test_hooks,
        )
        .await
    }
}

/// Runs the scan-run-owned scheduler over the single-log engine, returning results
/// in mandatory discovery order.
#[allow(clippy::too_many_arguments)]
async fn run_scheduled(
    ready: &ScanReadyAnalysis,
    setup: Option<Arc<CrashLogScanSetupResult>>,
    logs: Vec<PathBuf>,
    unsolved_logs: Option<&StandardUnsolvedLogsIntent>,
    effective_concurrency: usize,
    cancellation: &Cancellation,
    dispatch: &mut ObserverDispatch<'_, '_>,
    #[cfg(test)] test_hooks: &ScanRunTestHooks,
) -> Result<Vec<LogResult>> {
    if ready.analysis_config().fcx_mode && setup.is_none() {
        return Err(ScanLogError::ValidationError(
            "FCX-enabled Crash Log Scan Runs require run-scoped setup facts; use the final scan_run contract"
                .to_string(),
        ));
    }

    if logs.is_empty() {
        return Ok(Vec::new());
    }

    let unsolved_logs_destination = resolve_unsolved_logs_destination(ready, unsolved_logs);
    let simplified_logs_directory = ready
        .analysis_config()
        .simplify_logs
        .then(|| simplified_logs_directory(&ready.paths().yaml_dir_root));

    let mut orchestrator = Arc::new(build_orchestrator(ready, setup).await?);
    let engine = SingleLogAnalysisEngine {
        orchestrator: Arc::clone(&orchestrator),
        unsolved_logs_destination: unsolved_logs_destination.map(Arc::from),
        simplified_logs_directory: simplified_logs_directory.map(Arc::from),
        #[cfg(test)]
        test_hooks: Arc::new(test_hooks.clone()),
    };
    let mut outcomes =
        schedule_logs(engine, logs, effective_concurrency, cancellation, dispatch).await;
    // schedule_logs consumes the engine and joins every per-log task before
    // returning, so the engine clones they held are gone and this is the last
    // reference again.
    Arc::get_mut(&mut orchestrator)
        .expect("every per-log task should have released the orchestrator")
        .async_exit()
        .await?;

    // Discovery order is mandatory in the final result contract.
    outcomes.sort_by_key(|outcome| outcome.discovery_index);
    Ok(outcomes)
}

async fn build_orchestrator(
    ready: &ScanReadyAnalysis,
    setup: Option<Arc<CrashLogScanSetupResult>>,
) -> Result<OrchestratorCore> {
    let mut orchestrator = OrchestratorCore::new(ready.analysis_config().clone())?;
    orchestrator.set_scan_run_setup(setup);

    if ready.should_initialize_formid_database() {
        let cache_profile = ready.cache_profile();
        let pool = Arc::new(DatabasePool::new(
            None,
            Duration::from_secs(cache_profile.cache_ttl_secs),
            ready.analysis_config().game.clone(),
        ));
        cache_profile.apply_to_pool(&pool);
        pool.initialize(ready.formid_readiness().database_paths.clone())
            .await
            .map_err(|error| ScanLogError::DatabaseError(error.to_string()))?;
        orchestrator.attach_database_pool(pool)?;
    }

    orchestrator.async_enter(None).await?;
    Ok(orchestrator)
}

/// Schedules discovered logs and serializes every observer call from one execution pump.
///
/// Takes the per-log `engine` by value and drops it before returning, after every
/// per-log task has been joined, so the caller again holds the only orchestrator
/// reference.
async fn schedule_logs(
    engine: SingleLogAnalysisEngine,
    logs: Vec<PathBuf>,
    effective_concurrency: usize,
    cancellation: &Cancellation,
    dispatch: &mut ObserverDispatch<'_, '_>,
) -> Vec<LogResult> {
    let total = logs.len();

    for (discovery_index, crash_log) in logs.iter().enumerate() {
        dispatch.emit(Event::LogQueued(LogEvent {
            discovery_index,
            crash_log: crash_log.clone(),
            completed: 0,
            total,
        }));
    }

    let (phase_tx, mut phase_rx) = mpsc::unbounded_channel::<ScheduledLogPhase>();
    let mut pending = logs.into_iter().enumerate().collect::<VecDeque<_>>();
    // Each admitted log runs on its own blocking-pool thread, driven there by
    // `Handle::block_on`, while this function stays the single ordered observer pump
    // (ADR-0002). Blocking tasks cannot be aborted, so if this future is dropped an
    // admitted log still runs to completion in the background, matching ADR-0002's
    // rule that an admitted log finishes atomically.
    let runtime = tokio::runtime::Handle::current();
    let mut admitted = JoinSet::<LogResult>::new();
    let mut outcomes = Vec::with_capacity(total);
    let mut completed = 0usize;

    loop {
        while admitted.len() < effective_concurrency {
            if cancellation.is_cancelled() {
                break;
            }
            let Some((discovery_index, crash_log)) = pending.pop_front() else {
                break;
            };

            // The successful cancellation check above is the admission boundary.
            // LogStarted publishes that decision; cancellation requested by this callback
            // applies to later queued logs, while this log remains admitted.
            dispatch.emit(Event::LogStarted(LogEvent {
                discovery_index,
                crash_log: crash_log.clone(),
                completed,
                total,
            }));
            let runtime = runtime.clone();
            let analysis =
                engine
                    .clone()
                    .analyze_and_finalize(discovery_index, crash_log, phase_tx.clone());
            admitted.spawn_blocking(move || runtime.block_on(analysis));
        }

        if admitted.is_empty() {
            break;
        }

        tokio::select! {
            biased;
            maybe_phase = phase_rx.recv() => {
                if let Some(phase) = maybe_phase {
                    emit_scheduled_phase(dispatch, phase, completed, total);
                }
            }
            maybe_outcome = admitted.join_next() => {
                let Some(joined) = maybe_outcome else {
                    break;
                };
                let outcome = match joined {
                    Ok(outcome) => outcome,
                    // Re-raise a per-log panic on the pump so callers observe the same
                    // unwind they did when the future was polled inline.
                    Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
                    // Nothing aborts these tasks, and blocking tasks cannot be aborted anyway.
                    Err(error) => unreachable!("per-log tasks are never aborted: {error}"),
                };
                while let Ok(phase) = phase_rx.try_recv() {
                    emit_scheduled_phase(dispatch, phase, completed, total);
                }
                completed += 1;
                dispatch.emit(log_finished_event(&outcome, completed, total));
                outcomes.push(outcome);
            }
        }
    }

    while let Ok(phase) = phase_rx.try_recv() {
        emit_scheduled_phase(dispatch, phase, completed, total);
    }
    for (discovery_index, crash_log) in pending {
        let outcome = cancelled_log_result(discovery_index, crash_log);
        completed += 1;
        dispatch.emit(log_finished_event(&outcome, completed, total));
        outcomes.push(outcome);
    }

    outcomes
}

fn emit_scheduled_phase(
    dispatch: &mut ObserverDispatch<'_, '_>,
    phase: ScheduledLogPhase,
    completed: usize,
    total: usize,
) {
    dispatch.emit(Event::LogPhase {
        log: LogEvent {
            discovery_index: phase.discovery_index,
            crash_log: phase.crash_log,
            completed,
            total,
        },
        phase: phase.phase,
    });
}

fn log_finished_event(result: &LogResult, completed: usize, total: usize) -> Event {
    Event::LogFinished {
        log: LogEvent {
            discovery_index: result.discovery_index,
            crash_log: result.crash_log.clone(),
            completed,
            total,
        },
        disposition: result.disposition,
    }
}

/// Builds the ordered per-log failure list from independently captured stage errors.
pub(super) fn collect_log_failures(
    analysis_error: Option<String>,
    report_write_error: Option<String>,
    unsolved_logs_finalization_error: Option<String>,
) -> Vec<LogFailure> {
    [
        analysis_error.map(|message| LogFailure {
            stage: LogFailureStage::Analysis,
            message,
        }),
        report_write_error.map(|message| LogFailure {
            stage: LogFailureStage::ReportWrite,
            message,
        }),
        unsolved_logs_finalization_error.map(|message| LogFailure {
            stage: LogFailureStage::UnsolvedLogsFinalization,
            message,
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Completes report persistence, the Simplified Logs copy, and applicable Unsolved Logs
/// movement for one admitted log.
///
/// This function never consults cancellation. It returns only after durable finalization
/// resolves. Unsolved Logs destinations are claimed atomically, so overlapping runs cannot
/// overwrite one another before their terminal events are published.
async fn finalize_log_outcome(
    discovery_index: usize,
    result: AnalysisResult,
    unsolved_logs_destination: Option<&Path>,
    simplified_logs_directory: Option<&Path>,
    orchestrator: &OrchestratorCore,
    #[cfg(test)] test_hooks: &ScanRunTestHooks,
) -> LogResult {
    let crash_log = PathBuf::from(result.log_path.clone());
    let mut disposition = disposition_from_analysis(&result);
    let mut message = result.error.clone();
    let analysis_error = if disposition == LogDisposition::Failed {
        result.error.clone()
    } else {
        None
    };
    let mut autoscan_report = None;
    let mut report_write_error = None;

    if result.success && !result.report_lines.is_empty() {
        match orchestrator
            .write_autoscan_report(&crash_log, &result.report_lines)
            .await
        {
            Ok(path) => autoscan_report = Some(path),
            Err(write_error) => {
                disposition = LogDisposition::Failed;
                let text = write_error.to_string();
                report_write_error = Some(text.clone());
                message = Some(text);
            }
        }
    }

    // The copy is a convenience, not part of the durable unit. Failing the log over it
    // would send a Crash Log that scanned fine to Unsolved Logs, so a failed copy is
    // only logged.
    if disposition == LogDisposition::Succeeded
        && let Some(directory) = simplified_logs_directory
        && let Some(lines) = result.simplified_log_lines.as_deref()
        && let Err(copy_error) = orchestrator
            .write_simplified_log(directory, &crash_log, lines)
            .await
    {
        tracing::warn!(
            "Simplify Logs could not write a copy of {}: {}",
            crash_log.display(),
            copy_error
        );
    }

    let mut moved_to_unsolved_logs = false;
    let mut unsolved_logs_finalization_error = None;
    if matches!(
        disposition,
        LogDisposition::Failed | LogDisposition::Unsolved
    ) && let Some(directory) = unsolved_logs_destination
    {
        let finalization = move_unsolved_artifacts(
            &crash_log,
            directory,
            #[cfg(test)]
            test_hooks,
        )
        .await;
        moved_to_unsolved_logs = finalization.moved_any;
        if let Some(move_error) = finalization.error {
            // A move that went wrong is a real failure, so an Unsolved log reports it as
            // Failed rather than hiding a filesystem error behind a non-error disposition.
            disposition = LogDisposition::Failed;
            unsolved_logs_finalization_error = Some(move_error.clone());
            message = Some(match message {
                Some(existing) => format!("{existing}; {move_error}"),
                None => move_error,
            });
        }
    }

    let failures = collect_log_failures(
        analysis_error,
        report_write_error,
        unsolved_logs_finalization_error,
    );

    LogResult {
        discovery_index,
        crash_log,
        autoscan_report,
        disposition,
        failures,
        message,
        moved_to_unsolved_logs,
        processing_time_us: result.processing_time_us,
        processing_time_ms: result.processing_time_ms,
        formid_count: result.formid_count,
        plugin_count: result.plugin_count,
        suspect_count: result.suspect_count,
    }
}

/// Builds the terminal non-start result for a discovered log left in the queue.
fn cancelled_log_result(discovery_index: usize, crash_log: PathBuf) -> LogResult {
    LogResult {
        discovery_index,
        crash_log,
        autoscan_report: None,
        disposition: LogDisposition::CancelledBeforeStart,
        failures: Vec::new(),
        message: Some(CANCELLED_BY_USER_MESSAGE.to_string()),
        moved_to_unsolved_logs: false,
        processing_time_us: 0,
        processing_time_ms: 0,
        formid_count: 0,
        plugin_count: 0,
        suspect_count: 0,
    }
}

fn settled_from_logs(
    discovery: CrashLogScanDiscoveryResult,
    setup: Option<CrashLogScanSetupResult>,
    installed_yaml_data: InstalledYamlDataRunData,
    effective_concurrency: usize,
    logs: Vec<LogResult>,
) -> SettledRunResult {
    let total = logs.len();
    let succeeded = logs
        .iter()
        .filter(|log| log.disposition == LogDisposition::Succeeded)
        .count();
    let cancelled = logs
        .iter()
        .filter(|log| log.disposition == LogDisposition::CancelledBeforeStart)
        .count();
    let unsolved = logs
        .iter()
        .filter(|log| log.disposition == LogDisposition::Unsolved)
        .count();
    let failed = total.saturating_sub(succeeded + unsolved + cancelled);

    SettledRunResult {
        status: if cancelled > 0 {
            RunStatus::Cancelled
        } else {
            RunStatus::Completed
        },
        discovery: Some(discovery),
        setup,
        installed_yaml_data: Some(installed_yaml_data),
        effective_concurrency: Some(effective_concurrency),
        message: None,
        total,
        succeeded,
        failed,
        unsolved,
        cancelled,
        logs,
        observer_delivery_failure: None,
    }
}

fn cancelled_before_discovery() -> SettledRunResult {
    SettledRunResult {
        status: RunStatus::CancelledBeforeDiscovery,
        discovery: None,
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: None,
        message: Some("Cancelled before crash log discovery".to_string()),
        total: 0,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    }
}

fn cancelled_after_discovery(
    discovery: CrashLogScanDiscoveryResult,
    installed_yaml_data: Option<InstalledYamlDataRunData>,
) -> SettledRunResult {
    let logs = discovery
        .accepted_logs
        .iter()
        .enumerate()
        .map(|(discovery_index, crash_log)| {
            cancelled_log_result(discovery_index, crash_log.clone())
        })
        .collect::<Vec<_>>();
    let total = logs.len();

    SettledRunResult {
        status: RunStatus::Cancelled,
        discovery: Some(discovery),
        setup: None,
        installed_yaml_data,
        effective_concurrency: None,
        message: Some("Cancelled after crash log discovery".to_string()),
        total,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: total,
        logs,
        observer_delivery_failure: None,
    }
}

fn no_logs_found(discovery: CrashLogScanDiscoveryResult) -> SettledRunResult {
    SettledRunResult {
        status: RunStatus::NoCrashLogsFound,
        discovery: Some(discovery),
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: None,
        message: Some("No crash logs found".to_string()),
        total: 0,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    }
}

fn setup_failed_result(
    discovery: CrashLogScanDiscoveryResult,
    setup: Option<CrashLogScanSetupResult>,
    message: String,
) -> SettledRunResult {
    let total = discovery.accepted_logs.len();
    SettledRunResult {
        status: RunStatus::SetupFailed,
        discovery: Some(discovery),
        setup,
        installed_yaml_data: None,
        effective_concurrency: None,
        message: Some(message),
        total,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    }
}

fn local_ignore_recovery_required_result(
    discovery: CrashLogScanDiscoveryResult,
    setup: Option<CrashLogScanSetupResult>,
    installed_yaml_data: InstalledYamlDataRunData,
) -> SettledRunResult {
    let total = discovery.accepted_logs.len();
    SettledRunResult {
        status: RunStatus::LocalIgnoreRecoveryRequired,
        discovery: Some(discovery),
        setup,
        installed_yaml_data: Some(installed_yaml_data),
        effective_concurrency: None,
        message: Some("Local Ignore recovery is required".to_string()),
        total,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    }
}

/// Folds the scan-run `max_concurrent` sentinel: `Some(0)` becomes `None`
/// (adaptive default), matching `None`. Any other value is preserved.
fn normalize_scan_run_concurrency(max_concurrent: Option<usize>) -> Option<usize> {
    max_concurrent.filter(|value| *value != 0)
}

fn disposition_from_analysis(result: &AnalysisResult) -> LogDisposition {
    if result.success {
        LogDisposition::Succeeded
    } else if result.unsolved {
        LogDisposition::Unsolved
    } else if result.error.as_deref() == Some(CANCELLED_BY_USER_MESSAGE) {
        LogDisposition::CancelledBeforeStart
    } else {
        LogDisposition::Failed
    }
}

/// Discovers the complete accepted Crash Log set, returning `None` when
/// cancellation wins before the discovery result is committed.
async fn discover_scan_source(
    request: &Request,
    version_registry: &VersionRegistryScope,
    yaml_file_cache: &YamlFileCacheScope,
    cancellation: &Cancellation,
) -> Result<Option<CrashLogScanDiscoveryResult>> {
    match request {
        Request::Standard(standard) => {
            let configuration = &standard.configuration;
            let source = &standard.source;
            let yaml_dir_data = configuration.installation_root.join("CLASSIC Data");
            let xse_folder = resolve_xse_folder_for_scan_in_scopes(
                &yaml_dir_data,
                configuration.game.as_str(),
                &configuration.game_version,
                source.configured_documents_root.as_deref(),
                version_registry,
                yaml_file_cache,
            );
            // Simplified Logs holds `-simple` copies whose names still match `crash-*.log`.
            // Scanning that folder would analyze each copy as a new Crash Log and
            // simplify it again, so a Custom Scan Folder there is skipped (audit S7).
            let custom_scan_directory = source.custom_scan_directory.clone().filter(|directory| {
                let inside = is_inside_simplified_logs(&configuration.installation_root, directory);
                if inside {
                    tracing::warn!(
                        "Skipping Custom Scan Folder {}: it is inside Simplified Logs",
                        directory.display()
                    );
                }
                !inside
            });
            let collector = LogCollector::new(
                source.base_directory.clone(),
                xse_folder,
                custom_scan_directory.clone(),
            );
            let Some(logs) = collector
                .collect_all_with_cancellation(Some(cancellation.flag()))
                .await?
            else {
                return Ok(None);
            };
            if cancellation.is_cancelled() {
                return Ok(None);
            }

            let mut searched_locations = vec![
                source.base_directory.clone(),
                source.base_directory.join("Crash Logs"),
            ];
            if let Some(custom) = custom_scan_directory {
                searched_locations.push(custom);
            }
            if let Some(docs) = &source.configured_documents_root {
                searched_locations.push(docs.clone());
            }

            Ok(Some(CrashLogScanDiscoveryResult {
                source: CrashLogScanDiscoverySource::Standard,
                accepted_logs: logs,
                rejected_inputs: Vec::new(),
                searched_locations,
            }))
        }
        Request::Targeted(targeted) => {
            let Some(resolution) = resolve_targeted_inputs_excluding_simplified_logs(
                targeted.source.inputs.clone(),
                &targeted.configuration.installation_root,
                Some(cancellation.flag()),
            )
            .await
            else {
                return Ok(None);
            };
            if cancellation.is_cancelled() {
                return Ok(None);
            }

            Ok(Some(CrashLogScanDiscoveryResult {
                source: CrashLogScanDiscoverySource::Targeted,
                accepted_logs: resolution.logs,
                rejected_inputs: resolution
                    .rejected
                    .into_iter()
                    .map(CrashLogScanRejectedInput::from)
                    .collect(),
                searched_locations: targeted.source.inputs.clone(),
            }))
        }
    }
}

fn evaluate_setup_for_scan(
    configuration: &Configuration,
    fcx_mode: bool,
    setup_context: Option<&CrashLogScanSetupContext>,
    file_hash: &FileHashScope,
    version_registry: &VersionRegistryScope,
) -> Result<(Option<CrashLogScanSetupResult>, bool)> {
    if !fcx_mode {
        return Ok((None, false));
    }

    let Some(context) = setup_context else {
        let setup = setup_missing_context("FCX Mode requires Crash Log Scan Setup Context");
        return Ok((Some(setup), true));
    };

    let mut intake = GameSetupIntake::new(configuration.game, &configuration.game_version);
    if let Some(path) = &context.game_root {
        intake = intake.with_game_root(path);
    }
    if let Some(path) = &context.docs_root {
        intake = intake.with_docs_root(path);
    }
    if let Some(path) = &context.game_exe_path {
        intake = intake.with_game_exe_path(path);
    }
    if let Some(path) = &context.xse_log_path {
        intake = intake.with_xse_log_path(path);
    }

    // FCX setup hashes through this run's file-hash scope and reads this run's
    // Version Registry scope; unscoped runs carry the process defaults for both.
    let game_setup = intake.run_in_scopes(file_hash, version_registry);
    let configuration_issues = detect_setup_configuration_issues(
        game_setup.paths.game_root.as_deref(),
        context.game_root.as_deref(),
        configuration.game.as_str(),
    )?;
    let setup = setup_from_game_setup(game_setup, configuration_issues);
    let setup_failed = setup
        .checks
        .iter()
        .any(|check| check.state == GameSetupCheckState::ActionRequired.as_str())
        || !setup.actions.is_empty()
        || !setup.fatal_errors.is_empty();

    Ok((Some(setup), setup_failed))
}

/// Selects the setup-validated game root while retaining the configured root as a failure fallback.
pub(super) fn configuration_issue_scan_root<'a>(
    resolved_game_root: Option<&'a Path>,
    configured_game_root: Option<&'a Path>,
) -> Option<&'a Path> {
    resolved_game_root.or(configured_game_root)
}

/// Detects setup configuration issues under the resolved root, or the configured fallback.
pub(super) fn detect_setup_configuration_issues(
    resolved_game_root: Option<&Path>,
    configured_game_root: Option<&Path>,
    game_name: &str,
) -> Result<Vec<ConfigIssue>> {
    configuration_issue_scan_root(resolved_game_root, configured_game_root)
        .map(|game_root| detect_config_issues_for_scan(game_root, game_name))
        .transpose()
        .map(Option::unwrap_or_default)
}

/// Detects FCX configuration issues without collapsing scanner failures into an empty result.
fn detect_config_issues_for_scan(game_root: &Path, game_name: &str) -> Result<Vec<ConfigIssue>> {
    let mut cache = ConfigFileCache::new(game_root, &[]).map_err(|error| {
        ScanLogError::ConfigError(format!(
            "Failed to prepare FCX configuration issues scan for {}: {error}",
            game_root.display()
        ))
    })?;
    let result = ModIniScanner::scan_with_cache(&mut cache, game_name).map_err(|error| {
        ScanLogError::ConfigError(format!(
            "Failed to detect FCX configuration issues under {}: {error}",
            game_root.display()
        ))
    })?;
    Ok(result
        .issues
        .into_iter()
        .map(scangame_issue_to_scanlog_issue)
        .collect())
}

fn setup_missing_context(message: impl Into<String>) -> CrashLogScanSetupResult {
    let message = message.into();
    CrashLogScanSetupResult {
        status: "action_required".to_string(),
        checks: Vec::new(),
        path_updates: Vec::new(),
        configuration_issues: Vec::new(),
        actions: vec!["provide_setup_context".to_string()],
        fatal_errors: Vec::new(),
        message: Some(message.clone()),
        rendered_report: message,
    }
}

fn setup_from_game_setup(
    value: GameSetupIntakeResult,
    configuration_issues: Vec<ConfigIssue>,
) -> CrashLogScanSetupResult {
    let message = if value.actions.is_empty() && value.fatal_errors.is_empty() {
        None
    } else if !value.fatal_errors.is_empty() {
        Some("Game setup validation failed".to_string())
    } else {
        Some("Game setup requires additional input".to_string())
    };

    CrashLogScanSetupResult {
        status: value.status.as_str().to_string(),
        checks: value
            .checks
            .into_iter()
            .map(|check| CrashLogScanSetupCheck {
                kind: check.kind.as_str().to_string(),
                state: check.state.as_str().to_string(),
                message: check.message,
                details: check.details,
            })
            .collect(),
        path_updates: value
            .path_updates
            .into_iter()
            .map(|update| CrashLogScanSetupPathUpdate {
                kind: update.kind,
                path: update.path,
            })
            .collect(),
        configuration_issues,
        actions: value
            .actions
            .into_iter()
            .map(|action| action.as_str().to_string())
            .collect(),
        fatal_errors: value.fatal_errors,
        message,
        rendered_report: value.rendered_report,
    }
}

fn scangame_issue_to_scanlog_issue(issue: classic_scangame_core::ConfigIssue) -> ConfigIssue {
    ConfigIssue::new(
        issue.file_path.display().to_string(),
        Some(issue.section),
        issue.setting,
        issue.current_value,
        issue.recommended_value,
        issue.description,
        match issue.severity {
            classic_scangame_core::IssueSeverity::Error => "error",
            classic_scangame_core::IssueSeverity::Warning => "warning",
            classic_scangame_core::IssueSeverity::Info => "info",
        }
        .to_string(),
    )
}

fn resolve_unsolved_logs_destination(
    ready: &ScanReadyAnalysis,
    unsolved_logs: Option<&StandardUnsolvedLogsIntent>,
) -> Option<PathBuf> {
    match unsolved_logs {
        None | Some(StandardUnsolvedLogsIntent::LeaveInPlace) => None,
        Some(
            StandardUnsolvedLogsIntent::MoveToCustom(_)
            | StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault,
        ) => Some(
            ready
                .unsolved_logs_destination()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| ready.paths().canonical_unsolved_logs_destination()),
        ),
    }
}

/// Complete best-effort movement state for both a Crash Log and its Autoscan Report.
struct UnsolvedLogsFinalization {
    moved_any: bool,
    error: Option<String>,
}

/// Attempts both artifacts and retains partial success if either move fails.
async fn move_unsolved_artifacts(
    log_path: &Path,
    destination_dir: &Path,
    #[cfg(test)] test_hooks: &ScanRunTestHooks,
) -> UnsolvedLogsFinalization {
    let autoscan_path = autoscan_report_path(log_path);
    let mut moved_any = false;
    let mut errors = Vec::new();

    for source in [log_path, autoscan_path.as_path()] {
        #[cfg(test)]
        if let Some(message) = test_hooks.movement_failure() {
            errors.push(message);
            continue;
        }

        match move_file_if_exists(source, destination_dir).await {
            Ok(moved) => {
                moved_any |= moved;
                #[cfg(test)]
                if moved {
                    test_hooks.record_movement_success();
                }
            }
            Err(error) => errors.push(error.to_string()),
        }
    }

    UnsolvedLogsFinalization {
        moved_any,
        error: (!errors.is_empty()).then(|| errors.join("; ")),
    }
}

/// Copies one existing artifact into an atomically claimed destination, syncs it, then deletes
/// the source. Failures remove the incomplete claim on a best-effort basis and retain the source.
async fn move_file_if_exists(source: &Path, destination_dir: &Path) -> Result<bool> {
    match tokio::fs::metadata(source).await {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(ScanLogError::IoError(error)),
    }

    tokio::fs::create_dir_all(destination_dir).await?;
    let file_name = source.file_name().ok_or_else(|| {
        ScanLogError::InvalidInput(format!(
            "Cannot move path without file name: {}",
            source.display()
        ))
    })?;
    let destination = destination_dir.join(file_name);
    if source == destination {
        return Ok(false);
    }

    let mut source_file = tokio::fs::File::open(source).await?;
    let (destination, mut destination_file) = claim_available_destination(destination).await?;
    if let Err(error) = tokio::io::copy(&mut source_file, &mut destination_file).await {
        drop(destination_file);
        cleanup_incomplete_destination(&destination).await;
        return Err(ScanLogError::IoError(error));
    }
    if let Err(error) = destination_file.sync_all().await {
        drop(destination_file);
        cleanup_incomplete_destination(&destination).await;
        return Err(ScanLogError::IoError(error));
    }
    drop(destination_file);
    drop(source_file);

    if let Err(error) = tokio::fs::remove_file(source).await {
        cleanup_incomplete_destination(&destination).await;
        return Err(ScanLogError::IoError(error));
    }
    Ok(true)
}

/// Atomically reserves the first collision-safe destination without replacing existing data.
async fn claim_available_destination(destination: PathBuf) -> Result<(PathBuf, tokio::fs::File)> {
    let parent = destination.parent().unwrap_or_else(|| Path::new(""));
    let stem = destination
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_else(|| "artifact".into());
    let extension = destination
        .extension()
        .map(|extension| extension.to_string_lossy());

    for suffix in 0usize.. {
        let candidate = if suffix == 0 {
            destination.clone()
        } else {
            let candidate_name = match extension.as_ref() {
                Some(extension) if !extension.is_empty() => {
                    format!("{stem}-{suffix}.{extension}")
                }
                _ => format!("{stem}-{suffix}"),
            };
            parent.join(candidate_name)
        };
        match tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
            .await
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(ScanLogError::IoError(error)),
        }
    }

    Err(ScanLogError::Internal(format!(
        "Could not find available Unsolved Logs destination for {}",
        destination.display()
    )))
}

/// Removes a destination claim when copying cannot complete, preserving the source artifact.
async fn cleanup_incomplete_destination(destination: &Path) {
    // The originating I/O failure is more useful than a secondary best-effort cleanup error.
    let _ = tokio::fs::remove_file(destination).await;
}
