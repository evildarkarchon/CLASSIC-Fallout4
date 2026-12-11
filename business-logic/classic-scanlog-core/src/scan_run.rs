//! Crash Log Scan Run execution.
//!
//! This module owns the post-intake transaction for selected Crash Logs: analysis,
//! Autoscan Report writing, progress and cancellation semantics, failed-log accounting,
//! and optional Unsolved Logs relocation.

pub mod contract;

use crate::error::{Result, ScanLogError};
use crate::log_collection::{
    LogCollector, RejectedInput, resolve_targeted_inputs_excluding_simplified_logs,
};
use crate::orchestrator::resolve_batch_concurrency;
use crate::report::autoscan_report_path;
use crate::simplified_logs::{is_inside_simplified_logs, simplified_logs_directory};
use crate::{
    AnalysisResult, ConfigIssue, CrashLogScanFacts, CrashLogScanIntake, CrashLogScanOptions,
    OrchestratorCore, ScanProgressPhase, ScanReadyAnalysis,
};
#[cfg(test)]
use classic_config_core::{InstalledYamlDataLoadError, load_installed_yaml_data_with_env};
use classic_config_core::{
    InstalledYamlDataLoadOutcome, InstalledYamlDataLoadRequest, InstalledYamlDataSnapshot,
    LocalIgnoreRecoveryPlan, load_installed_yaml_data_in_version_registry_scope,
};
use classic_database_core::DatabasePool;
use classic_file_io_core::FileHashScope;
use classic_operation_context::scope_cancellation;
use classic_scangame_core::resolve_xse_folder_for_scan_in_scopes;
use classic_scangame_core::{
    ConfigFileCache, GameSetupCheckState, GameSetupIntake, GameSetupIntakeResult, ModIniScanner,
};
use classic_shared_core::GameId;
use classic_shared_core::yaml::YamlFileCacheScope;
use classic_version_registry_core::VersionRegistryScope;
use classic_vocabulary::Vocabulary;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

#[cfg(test)]
use self::test_support::{InfrastructureFault, ScanRunTestHooks};

const CANCELLED_BY_USER_MESSAGE: &str = "Cancelled by user";

/// Internal lifecycle events used to stream engine state into the final contract.
pub(super) enum CrashLogScanRunServiceEvent {
    /// Discovery completed with a retainable result.
    DiscoveryCompleted(CrashLogScanDiscoveryResult),
    /// Rust selected the effective concurrency for the discovered work volume.
    EffectiveConcurrencySelected(usize),
    /// Existing log-scoped progress event.
    Log(CrashLogScanRunEvent),
}

/// Stage-aware internal error used by the final contract.
pub(super) struct CrashLogScanRunServiceError {
    pub(super) stage: contract::InfrastructureErrorStage,
    pub(super) message: String,
    pub(super) path: Option<PathBuf>,
}

impl CrashLogScanRunServiceError {
    /// Captures the lifecycle stage and relevant path at the point an error occurs.
    fn new(
        stage: contract::InfrastructureErrorStage,
        path: Option<PathBuf>,
        source: ScanLogError,
    ) -> Self {
        Self {
            stage,
            message: source.to_string(),
            path,
        }
    }
}

/// Executes the internal engine while exposing complete lifecycle hooks to the final contract.
pub(super) async fn execute_service<F>(
    request: CrashLogScanRunServiceRequest,
    mut on_event: F,
) -> std::result::Result<CrashLogScanRunResult, CrashLogScanRunServiceError>
where
    F: FnMut(CrashLogScanRunServiceEvent),
{
    let discovery_path = discovery_relevant_path(&request.source);
    #[cfg(test)]
    if let Some(error) = request
        .test_hooks
        .infrastructure_failure(InfrastructureFault::Discovery)
    {
        return Err(CrashLogScanRunServiceError::new(
            contract::InfrastructureErrorStage::Discovery,
            discovery_path,
            error,
        ));
    }

    if cancellation_requested(request.cancellation.as_ref()) {
        return Ok(CrashLogScanRunResult::cancelled_before_discovery());
    }

    // File-I/O owns the discovery loops, while the unpublished task context
    // carries this run's control across that crate boundary without creating a
    // new binding-facing API or process-global cancellation state.
    let Some(discovery) =
        scope_cancellation(request.cancellation.clone(), discover_scan_source(&request))
            .await
            .map_err(|error| {
                CrashLogScanRunServiceError::new(
                    contract::InfrastructureErrorStage::Discovery,
                    discovery_path,
                    error,
                )
            })?
    else {
        return Ok(CrashLogScanRunResult::cancelled_before_discovery());
    };
    on_event(CrashLogScanRunServiceEvent::DiscoveryCompleted(
        discovery.clone(),
    ));
    if discovery.accepted_logs.is_empty() {
        return Ok(CrashLogScanRunResult::no_logs_found(discovery));
    }
    if cancellation_requested(request.cancellation.as_ref()) {
        return Ok(CrashLogScanRunResult::cancelled_after_discovery(discovery));
    }

    let intake_path = request
        .setup_context
        .as_ref()
        .and_then(|context| context.game_root.clone())
        .or_else(|| Some(request.installation_root.join("CLASSIC Data")));
    #[cfg(test)]
    if let Some(error) = request
        .test_hooks
        .infrastructure_failure(InfrastructureFault::Intake)
    {
        return Err(CrashLogScanRunServiceError::new(
            contract::InfrastructureErrorStage::Intake,
            intake_path,
            error,
        ));
    }
    let (setup, setup_failed) = evaluate_setup_for_scan(&request).map_err(|error| {
        CrashLogScanRunServiceError::new(
            contract::InfrastructureErrorStage::Intake,
            intake_path.clone(),
            error,
        )
    })?;
    if setup_failed {
        let message = setup
            .as_ref()
            .and_then(|setup| setup.message.clone())
            .unwrap_or_else(|| "Crash Log Scan setup failed".to_string());
        return Ok(CrashLogScanRunResult::setup_failed(
            discovery, setup, message,
        ));
    }

    let targeted_mode = matches!(&request.source, CrashLogScanSource::Targeted(_));
    let mut scan_facts = request.scan_facts.clone();
    if targeted_mode || !request.move_unsolved_logs {
        // Intake validates configured destinations eagerly, so omit this fact
        // when the accepted run intent guarantees relocation cannot occur.
        scan_facts.unsolved_logs_destination = None;
    }

    let load_request = InstalledYamlDataLoadRequest {
        installation_root: request.installation_root.clone(),
        game: request.game,
        selected_game_version: request.game_version.clone(),
    };
    let installed_yaml_data_path = request.installation_root.join("CLASSIC Data");
    #[cfg(test)]
    let installed_outcome = load_installed_yaml_data_for_run(
        load_request,
        &request.version_registry,
        &request.test_hooks,
    );
    #[cfg(not(test))]
    let installed_outcome =
        load_installed_yaml_data_in_version_registry_scope(load_request, &request.version_registry);
    let installed_outcome = installed_outcome.map_err(|error| {
        CrashLogScanRunServiceError::new(
            contract::InfrastructureErrorStage::Intake,
            Some(installed_yaml_data_path.clone()),
            ScanLogError::ConfigError(error.to_string()),
        )
    })?;

    match installed_outcome {
        InstalledYamlDataLoadOutcome::Ready(snapshot) => {
            let snapshot = Arc::new(snapshot);
            let installed_yaml_data = contract::InstalledYamlDataRunData::from_snapshot(&snapshot)
                .ok_or_else(|| {
                    CrashLogScanRunServiceError::new(
                        contract::InfrastructureErrorStage::InternalInvariant,
                        Some(installed_yaml_data_path.clone()),
                        ScanLogError::ConfigError(
                            "Ready Installed YAML Data contained unsupported scan metadata"
                                .to_string(),
                        ),
                    )
                })?;
            let ready = CrashLogScanIntake::from_installed_yaml_data(
                Arc::clone(&snapshot),
                request.installation_root.clone(),
                request.game_version.clone(),
                request.options,
            )
            .with_scan_facts(scan_facts)
            .with_version_registry_scope(request.version_registry.clone())
            .prepare()
            .await
            .map_err(|error| {
                CrashLogScanRunServiceError::new(
                    contract::InfrastructureErrorStage::Intake,
                    intake_path,
                    error,
                )
            })?;
            let prepared = prepare_scan_run_execution(
                &request,
                discovery,
                setup,
                ready,
                installed_yaml_data,
                targeted_mode,
            );
            execute_prepared_scan_run(prepared, request.cancellation.clone(), on_event).await
        }
        InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(recovery_plan) => {
            let installed_yaml_data = contract::InstalledYamlDataRunData::from_recovery_plan(
                &recovery_plan,
            )
            .ok_or_else(|| {
                CrashLogScanRunServiceError::new(
                    contract::InfrastructureErrorStage::InternalInvariant,
                    Some(installed_yaml_data_path),
                    ScanLogError::ConfigError(
                        "Local Ignore recovery contained unsupported scan metadata".to_string(),
                    ),
                )
            })?;
            let ready = CrashLogScanIntake::from_recovery_snapshot(
                recovery_plan.snapshot_for_scan_preparation(),
                request.installation_root.clone(),
                request.game_version.clone(),
                request.options,
            )
            .with_scan_facts(scan_facts)
            .with_version_registry_scope(request.version_registry.clone())
            .prepare()
            .await
            .map_err(|error| {
                CrashLogScanRunServiceError::new(
                    contract::InfrastructureErrorStage::Intake,
                    intake_path,
                    error,
                )
            })?;
            let prepared = prepare_scan_run_execution(
                &request,
                discovery,
                setup,
                ready,
                installed_yaml_data,
                targeted_mode,
            );
            let result_discovery = prepared.discovery.clone();
            let result_setup = prepared.setup.as_deref().cloned();
            let result_installed_yaml_data = prepared.installed_yaml_data.clone();
            let continuation = contract::CrashLogScanRunContinuation::new(
                PreparedCrashLogScanRunContinuation {
                    recovery_plan,
                    prepared,
                },
                contract::Cancellation::from_engine_flag(request.cancellation.clone()),
            );
            Ok(CrashLogScanRunResult::local_ignore_recovery_required(
                result_discovery,
                result_setup,
                result_installed_yaml_data,
                continuation,
            ))
        }
    }
}

/// Prepared execution state shared by initial Ready runs and recovery continuations.
pub(super) struct PreparedCrashLogScanRun {
    ready: ScanReadyAnalysis,
    discovery: CrashLogScanDiscoveryResult,
    setup: Option<Arc<CrashLogScanSetupResult>>,
    installed_yaml_data: contract::InstalledYamlDataRunData,
    intent: CrashLogScanRunIntent,
    max_concurrent: Option<usize>,
    preserve_order: bool,
    #[cfg(test)]
    test_hooks: ScanRunTestHooks,
}

/// Private state retained behind one opaque, process-local continuation.
pub(super) struct PreparedCrashLogScanRunContinuation {
    pub(super) recovery_plan: LocalIgnoreRecoveryPlan,
    pub(super) prepared: PreparedCrashLogScanRun,
}

/// Finishes request-specific preparation without starting database access or analysis.
fn prepare_scan_run_execution(
    request: &CrashLogScanRunServiceRequest,
    discovery: CrashLogScanDiscoveryResult,
    setup: Option<CrashLogScanSetupResult>,
    ready: ScanReadyAnalysis,
    installed_yaml_data: contract::InstalledYamlDataRunData,
    targeted_mode: bool,
) -> PreparedCrashLogScanRun {
    let configured_unsolved_logs_destination = ready
        .unsolved_logs_destination()
        .map(std::path::Path::to_path_buf);
    let intent = CrashLogScanRunIntent::from_configured_flags(
        targeted_mode,
        request.move_unsolved_logs,
        configured_unsolved_logs_destination,
    );
    PreparedCrashLogScanRun {
        ready,
        discovery,
        setup: setup.map(Arc::new),
        installed_yaml_data,
        intent,
        max_concurrent: request.max_concurrent,
        preserve_order: request.preserve_order,
        #[cfg(test)]
        test_hooks: request.test_hooks.clone(),
    }
}

/// Applies a completed recovery snapshot and resumes the already prepared run.
pub(super) async fn resume_prepared_scan_run<F>(
    mut prepared: PreparedCrashLogScanRun,
    snapshot: InstalledYamlDataSnapshot,
    installed_yaml_data: contract::InstalledYamlDataRunData,
    cancellation: Arc<AtomicBool>,
    on_event: F,
) -> std::result::Result<CrashLogScanRunResult, CrashLogScanRunServiceError>
where
    F: FnMut(CrashLogScanRunServiceEvent),
{
    let snapshot = Arc::new(snapshot);
    prepared
        .ready
        .apply_recovered_installed_yaml_data_snapshot(Arc::clone(&snapshot));
    prepared.installed_yaml_data = installed_yaml_data;
    execute_prepared_scan_run(prepared, Some(cancellation), on_event).await
}

/// Runs database access, scheduling, analysis, and durable finalization from prepared intake.
async fn execute_prepared_scan_run<F>(
    prepared: PreparedCrashLogScanRun,
    cancellation: Option<Arc<AtomicBool>>,
    mut on_event: F,
) -> std::result::Result<CrashLogScanRunResult, CrashLogScanRunServiceError>
where
    F: FnMut(CrashLogScanRunServiceEvent),
{
    let PreparedCrashLogScanRun {
        ready,
        discovery,
        setup,
        installed_yaml_data,
        intent,
        max_concurrent,
        preserve_order,
        #[cfg(test)]
        test_hooks,
    } = prepared;
    let database_path = ready.formid_readiness().database_paths().first().cloned();
    #[cfg(test)]
    if let Some(error) =
        test_hooks.infrastructure_failure(InfrastructureFault::FormIdDatabaseAccess)
    {
        return Err(service_execution_error(error, database_path));
    }
    #[cfg(test)]
    if let Some(error) = test_hooks.infrastructure_failure(InfrastructureFault::Initialization) {
        return Err(service_execution_error(error, database_path));
    }

    let effective_concurrency = resolve_batch_concurrency(
        discovery.accepted_logs.len(),
        normalize_scan_run_concurrency(max_concurrent),
    )
    .min(discovery.accepted_logs.len());
    on_event(CrashLogScanRunServiceEvent::EffectiveConcurrencySelected(
        effective_concurrency,
    ));

    let setup_snapshot = setup;
    let run = CrashLogScanRun::with_setup(ready, setup_snapshot.clone());
    #[cfg(test)]
    let run = run.with_test_hooks(test_hooks.clone());
    let mut result = run
        .run_scheduled(
            discovery.accepted_logs.clone(),
            intent,
            effective_concurrency,
            cancellation,
            preserve_order,
            |event| on_event(CrashLogScanRunServiceEvent::Log(event)),
        )
        .await
        .map_err(|error| service_execution_error(error, database_path.clone()))?;

    #[cfg(test)]
    if let Some(error) = test_hooks.infrastructure_failure(InfrastructureFault::InternalInvariant) {
        return Err(service_execution_error(error, database_path));
    }
    result.discovery = Some(discovery);
    result.setup = setup_snapshot.as_deref().cloned();
    result.installed_yaml_data = Some(installed_yaml_data);
    Ok(result)
}

/// Loads Installed YAML Data with a request-scoped cache environment for deterministic tests.
///
/// Without a cache-root hook this is the production scoped load. With one, the
/// injected-environment loader reads the process default Version Registry
/// snapshot; no hook-driven test depends on a non-default snapshot.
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
fn discovery_relevant_path(source: &CrashLogScanSource) -> Option<PathBuf> {
    match source {
        CrashLogScanSource::Standard(source) => Some(source.base_directory.clone()),
        CrashLogScanSource::Targeted(source) => source.inputs.first().cloned(),
    }
}

/// Classifies failures after intake at the exact execution boundary that produced them.
fn service_execution_error(
    error: ScanLogError,
    database_path: Option<PathBuf>,
) -> CrashLogScanRunServiceError {
    let (stage, path) = match &error {
        ScanLogError::InvalidInput(_) | ScanLogError::ValidationError(_) => {
            (contract::InfrastructureErrorStage::RequestValidation, None)
        }
        ScanLogError::DatabaseError(_) => (
            contract::InfrastructureErrorStage::FormIdDatabaseAccess,
            database_path,
        ),
        ScanLogError::Internal(_) => (contract::InfrastructureErrorStage::InternalInvariant, None),
        ScanLogError::IoError(_)
        | ScanLogError::FileIOError(_)
        | ScanLogError::ConfigError(_)
        | ScanLogError::ParseError(_)
        | ScanLogError::InvalidFormID(_)
        | ScanLogError::AnalysisError(_)
        | ScanLogError::RegexError(_)
        | ScanLogError::PatternError(_)
        | ScanLogError::ReportError(_)
        | ScanLogError::GpuError(_) => (contract::InfrastructureErrorStage::Initialization, None),
    };
    CrashLogScanRunServiceError::new(stage, path, error)
}

/// Internal request consumed by the final contract's execution engine.
pub(crate) struct CrashLogScanRunServiceRequest {
    /// Root of the installation whose Installed YAML Data should be selected.
    pub installation_root: PathBuf,
    /// Typed game identity used by Installed YAML Data selection.
    pub game: GameId,
    /// Selected game-version mode.
    pub game_version: String,
    /// Scan options used by Crash Log Scan Intake.
    pub options: CrashLogScanOptions,
    /// Typed source to discover accepted Crash Logs from.
    pub source: CrashLogScanSource,
    /// Explicit setup facts supplied by adapters when FCX Mode is enabled.
    pub setup_context: Option<CrashLogScanSetupContext>,
    /// Whether failed Standard runs move logs and reports to Unsolved Logs.
    pub move_unsolved_logs: bool,
    /// Typed User Settings facts supplied by the caller's settings adapter.
    pub scan_facts: CrashLogScanFacts,
    /// Optional maximum number of concurrently processed Crash Logs.
    pub max_concurrent: Option<usize>,
    /// Optional cooperative cancellation flag.
    pub cancellation: Option<Arc<AtomicBool>>,
    /// Return log outcomes in input order instead of completion order.
    pub preserve_order: bool,
    /// Version Registry scope every stage of this run reads: XSE Folder
    /// discovery, FCX setup, Installed YAML Data metadata, analysis
    /// configuration, and per-log analysis (also after a resume).
    pub version_registry: VersionRegistryScope,
    /// File-hash scope the FCX Game Setup Intake step hashes the game
    /// executable and XSE scripts through. Unscoped runs use the process
    /// default; a binding facade passes its own isolated scope so its run
    /// never reads, fills, or counts another facade's hash cache. A
    /// continuation keeps the whole request, so `resume` keeps this scope too.
    pub file_hash: FileHashScope,
    /// Path/mtime YAML-file cache scope Standard discovery reads the Game
    /// Local document through when it derives the XSE Folder. Unscoped runs
    /// use the process default; a binding facade passes its own isolated
    /// scope so another facade's YAML cache clear cannot evict its entries.
    pub yaml_file_cache: YamlFileCacheScope,
    /// Request-scoped deterministic hooks used only by internal behavior tests.
    #[cfg(test)]
    pub(crate) test_hooks: ScanRunTestHooks,
}

/// Internal source projection used by the final tagged request.
#[derive(Clone, Debug)]
pub(crate) enum CrashLogScanSource {
    /// Standard discovery from CLASSIC's normal scan locations.
    Standard(StandardCrashLogScanSource),
    /// Targeted discovery from explicit user-selected paths.
    Targeted(TargetedCrashLogScanSource),
}

/// Standard Crash Log Scan Run discovery request.
#[derive(Clone, Debug)]
pub struct StandardCrashLogScanSource {
    /// Base directory where `Crash Logs/` and `Crash Logs/Pastebin/` are managed.
    pub base_directory: PathBuf,
    /// Optional custom scan directory. It is additive and non-recursive.
    pub custom_scan_directory: Option<PathBuf>,
    /// Optional configured documents root used to resolve the game XSE folder.
    pub configured_documents_root: Option<PathBuf>,
}

/// Targeted Crash Log Scan Run discovery request.
#[derive(Clone, Debug)]
pub struct TargetedCrashLogScanSource {
    /// User-selected file or directory inputs.
    pub inputs: Vec<PathBuf>,
}

/// Explicit setup facts supplied to a Crash Log Scan Run when FCX Mode is enabled.
#[derive(Clone, Debug, Default)]
pub struct CrashLogScanSetupContext {
    /// Saved or caller-provided game installation root.
    pub game_root: Option<PathBuf>,
    /// Saved or caller-provided documents root.
    pub docs_root: Option<PathBuf>,
    /// Saved or caller-provided game executable path.
    pub game_exe_path: Option<PathBuf>,
    /// Optional XSE log path used as a game-root detection hint.
    pub xse_log_path: Option<PathBuf>,
}

/// Lifecycle status for a complete Crash Log Scan Run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrashLogScanRunStatus {
    /// The run reached the end, even if one or more per-log outcomes failed.
    Completed,
    /// Discovery completed and found no accepted Crash Logs.
    NoCrashLogsFound,
    /// FCX setup validation required caller action before analysis could start.
    SetupFailed,
    /// Malformed Local Ignore YAML Data requires an explicit caller decision.
    LocalIgnoreRecoveryRequired,
    /// Cancellation was requested before discovery began.
    CancelledBeforeDiscovery,
    /// Cancellation was requested after accepted Crash Logs were known.
    Cancelled,
}

impl Vocabulary for CrashLogScanRunStatus {
    const VARIANTS: &'static [Self] = &[
        Self::Completed,
        Self::NoCrashLogsFound,
        Self::SetupFailed,
        Self::LocalIgnoreRecoveryRequired,
        Self::CancelledBeforeDiscovery,
        Self::Cancelled,
    ];

    /// These tokens are frozen and are the exact strings the inherent `as_str`
    /// this trait method replaced already published. Every binding surface
    /// projects them, and `classic-cli`'s scan-run contract test pins them as
    /// manifest identifiers, so respelling one is a breaking change on all three
    /// surfaces at once.
    fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::NoCrashLogsFound => "no_crash_logs_found",
            Self::SetupFailed => "setup_failed",
            Self::LocalIgnoreRecoveryRequired => "local_ignore_recovery_required",
            Self::CancelledBeforeDiscovery => "cancelled_before_discovery",
            Self::Cancelled => "cancelled",
        }
    }

    /// The prose `GLOSSARY.md` already uses to define this concept, rather than
    /// wording invented here: *completed, no Crash Logs found, Local Ignore
    /// recovery required, setup failed, cancelled before discovery, or cancelled
    /// after discovery*.
    ///
    /// Two labels could not have been derived from their tokens. `no Crash Logs
    /// found` capitalizes `Crash Log` as the glossary domain term it is, and
    /// `Cancelled` reads as `cancelled after discovery` rather than as the bare
    /// `cancelled` its token spells — the word alone does not distinguish it from
    /// `CancelledBeforeDiscovery`, and telling the two apart is the whole reason
    /// this enum carries both.
    fn label(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::NoCrashLogsFound => "no Crash Logs found",
            Self::SetupFailed => "setup failed",
            Self::LocalIgnoreRecoveryRequired => "Local Ignore recovery required",
            Self::CancelledBeforeDiscovery => "cancelled before discovery",
            Self::Cancelled => "cancelled after discovery",
        }
    }
}

/// Source kind recorded by Crash Log Scan Discovery Result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrashLogScanDiscoverySource {
    /// Standard discovery from normal scan locations.
    Standard,
    /// Targeted discovery from explicit user-selected paths.
    Targeted,
}

impl CrashLogScanDiscoverySource {
    /// Returns the stable adapter-facing source identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Targeted => "targeted",
        }
    }
}

/// Structured discovery data for a Crash Log Scan Run.
#[derive(Clone, Debug)]
pub struct CrashLogScanDiscoveryResult {
    /// Source kind that produced the discovery result.
    pub source: CrashLogScanDiscoverySource,
    /// Accepted Crash Logs in discovery order.
    pub accepted_logs: Vec<PathBuf>,
    /// Targeted inputs rejected during discovery.
    pub rejected_inputs: Vec<CrashLogScanRejectedInput>,
    /// Locations or inputs searched during discovery.
    pub searched_locations: Vec<PathBuf>,
}

/// Targeted input that did not resolve to an accepted Crash Log.
#[derive(Clone, Debug)]
pub struct CrashLogScanRejectedInput {
    /// Original path supplied by the user.
    pub path: PathBuf,
    /// Human-readable rejection reason.
    pub reason: String,
}

impl From<RejectedInput> for CrashLogScanRejectedInput {
    fn from(value: RejectedInput) -> Self {
        Self {
            path: value.path,
            reason: value.reason,
        }
    }
}

/// Structured setup validation data attached to a Crash Log Scan Run Result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrashLogScanSetupResult {
    /// Adapter-facing setup status identifier.
    pub status: String,
    /// Typed setup checks.
    pub checks: Vec<CrashLogScanSetupCheck>,
    /// Proposed path updates that callers may persist.
    pub path_updates: Vec<CrashLogScanSetupPathUpdate>,
    /// Read-only FCX configuration issues detected from game files.
    pub configuration_issues: Vec<ConfigIssue>,
    /// User actions required before setup can complete.
    pub actions: Vec<String>,
    /// Fatal setup errors.
    pub fatal_errors: Vec<String>,
    /// Optional concise message for adapters.
    pub message: Option<String>,
    /// Canonical setup report text.
    pub rendered_report: String,
}

/// One typed setup check attached to a Crash Log Scan Setup Result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrashLogScanSetupCheck {
    /// Stable check kind identifier.
    pub kind: String,
    /// Stable check state identifier.
    pub state: String,
    /// Short human-readable summary.
    pub message: String,
    /// Optional detail lines.
    pub details: Vec<String>,
}

/// Proposed setup path update.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrashLogScanSetupPathUpdate {
    /// Stable path kind, currently `game_root` or `docs_root`.
    pub kind: String,
    /// Proposed path value.
    pub path: PathBuf,
}

/// Crate-private execution engine after Crash Log Scan Intake.
#[derive(Clone)]
pub(crate) struct CrashLogScanRun {
    ready: ScanReadyAnalysis,
    setup: Option<Arc<CrashLogScanSetupResult>>,
    #[cfg(test)]
    test_hooks: ScanRunTestHooks,
}

/// One phase notification produced by an admitted single-log analysis.
struct ScheduledLogPhase {
    input_index: usize,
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
        input_index: usize,
        crash_log: PathBuf,
        phase_tx: mpsc::UnboundedSender<ScheduledLogPhase>,
    ) -> CrashLogScanRunLogOutcome {
        let log_path = crash_log.to_string_lossy().to_string();
        #[cfg(test)]
        if let Some(delay) = self.test_hooks.analysis_delay(input_index) {
            tokio::time::sleep(delay).await;
        }
        #[cfg(test)]
        let injected_result = self
            .test_hooks
            .analysis_failure(input_index)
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
                        input_index,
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
            input_index,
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

impl CrashLogScanRun {
    /// Creates a run whose immutable FCX setup result is shared with every log analysis.
    fn with_setup(ready: ScanReadyAnalysis, setup: Option<Arc<CrashLogScanSetupResult>>) -> Self {
        Self {
            ready,
            setup,
            #[cfg(test)]
            test_hooks: ScanRunTestHooks::default(),
        }
    }

    #[cfg(test)]
    /// Attaches request-scoped deterministic hooks without exposing them publicly.
    fn with_test_hooks(mut self, test_hooks: ScanRunTestHooks) -> Self {
        self.test_hooks = test_hooks;
        self
    }

    /// Runs the final contract's scan-run-owned scheduler over the single-log engine.
    ///
    /// Effective concurrency is selected by the caller exactly once. Cancellation is
    /// checked only before admission; once `Started` is published, the engine runs
    /// through report persistence and applicable Unsolved Logs finalization.
    async fn run_scheduled<F>(
        &self,
        logs: Vec<PathBuf>,
        intent: CrashLogScanRunIntent,
        effective_concurrency: usize,
        cancellation: Option<Arc<AtomicBool>>,
        preserve_order: bool,
        mut on_event: F,
    ) -> Result<CrashLogScanRunResult>
    where
        F: FnMut(CrashLogScanRunEvent),
    {
        self.validate_run_scoped_setup()?;

        let total = logs.len();
        if total == 0 {
            return Ok(CrashLogScanRunResult::empty());
        }

        let unsolved_logs_destination = resolve_unsolved_logs_destination(&self.ready, &intent)?;
        // Copies go under the installation root. In-memory intake has no root, so it
        // has nowhere to put them and writes none.
        let simplified_logs_directory = if self.ready.analysis_config().simplify_logs {
            self.ready
                .paths()
                .map(|paths| simplified_logs_directory(&paths.yaml_dir_root))
        } else {
            None
        };
        let mut orchestrator = Arc::new(self.build_orchestrator().await?);
        let engine = SingleLogAnalysisEngine {
            orchestrator: Arc::clone(&orchestrator),
            unsolved_logs_destination: unsolved_logs_destination.map(Arc::from),
            simplified_logs_directory: simplified_logs_directory.map(Arc::from),
            #[cfg(test)]
            test_hooks: Arc::new(self.test_hooks.clone()),
        };
        let mut outcomes = schedule_logs(
            engine,
            logs,
            effective_concurrency,
            cancellation.as_ref(),
            &mut on_event,
        )
        .await;
        // schedule_logs consumes the engine and joins every per-log task before
        // returning, so the engine clones they held are gone and this is the last
        // reference again.
        Arc::get_mut(&mut orchestrator)
            .expect("every per-log task should have released the orchestrator")
            .async_exit()
            .await?;

        if preserve_order {
            outcomes.sort_by_key(|outcome| outcome.input_index);
        }
        Ok(CrashLogScanRunResult::from_outcomes(outcomes))
    }

    /// Rejects FCX execution when no immutable run-owned setup snapshot is attached.
    fn validate_run_scoped_setup(&self) -> Result<()> {
        if self.ready.analysis_config().fcx_mode && self.setup.is_none() {
            return Err(ScanLogError::ValidationError(
                "FCX-enabled Crash Log Scan Runs require run-scoped setup facts; use the final scan_run contract"
                    .to_string(),
            ));
        }
        Ok(())
    }

    async fn build_orchestrator(&self) -> Result<OrchestratorCore> {
        let mut orchestrator = OrchestratorCore::new(self.ready.analysis_config().clone())?;
        orchestrator.set_scan_run_setup(self.setup.clone());

        if self.ready.should_initialize_formid_database() {
            let cache_profile = self.ready.cache_profile();
            let pool = Arc::new(DatabasePool::new(
                None,
                Duration::from_secs(cache_profile.cache_ttl_secs),
                self.ready.analysis_config().game.clone(),
            ));
            cache_profile.apply_to_pool(&pool);
            pool.initialize(self.ready.formid_readiness().database_paths.clone())
                .await
                .map_err(|error| ScanLogError::DatabaseError(error.to_string()))?;
            orchestrator.attach_database_pool(pool)?;
        }

        orchestrator.async_enter(None).await?;
        Ok(orchestrator)
    }
}

/// Schedules discovered logs and serializes every observer call from one execution pump.
///
/// Takes the per-log `engine` by value and drops it before returning, after every
/// per-log task has been joined, so the caller again holds the only orchestrator
/// reference.
async fn schedule_logs<F>(
    engine: SingleLogAnalysisEngine,
    logs: Vec<PathBuf>,
    effective_concurrency: usize,
    cancellation: Option<&Arc<AtomicBool>>,
    on_event: &mut F,
) -> Vec<CrashLogScanRunLogOutcome>
where
    F: FnMut(CrashLogScanRunEvent),
{
    let total = logs.len();

    for (input_index, crash_log) in logs.iter().enumerate() {
        on_event(CrashLogScanRunEvent {
            input_index,
            crash_log: crash_log.clone(),
            kind: CrashLogScanRunEventKind::Queued,
            phase: ScanProgressPhase::Setup,
            completed: 0,
            total,
            disposition: None,
        });
    }

    let (phase_tx, mut phase_rx) = mpsc::unbounded_channel::<ScheduledLogPhase>();
    let mut pending = logs.into_iter().enumerate().collect::<VecDeque<_>>();
    // Each admitted log runs on its own blocking-pool thread, driven there by
    // `Handle::block_on`, while this function stays the single ordered observer pump
    // (ADR-0002). Polling every log from this one task confined all synchronous
    // parse and analyzer work to one thread (audit S5: about x2 at 16 logs in
    // flight, versus about x6 once logs are spread across threads, as measured by
    // `benches/scan_run_throughput.rs`). The blocking pool rather than
    // `tokio::spawn` keeps those multi-millisecond synchronous stretches off the
    // shared runtime's async workers, which other CLASSIC work (sqlx FormID lookups,
    // frontend tasks) still needs; the inner awaits are still serviced by the
    // runtime's I/O and timer drivers. Blocking tasks cannot be aborted, so if this
    // future is dropped an admitted log still runs to completion in the background,
    // which matches ADR-0002's rule that an admitted log finishes atomically.
    let runtime = tokio::runtime::Handle::current();
    let mut admitted = JoinSet::<CrashLogScanRunLogOutcome>::new();
    let mut outcomes = Vec::with_capacity(total);
    let mut completed = 0usize;

    loop {
        while admitted.len() < effective_concurrency {
            if cancellation_requested(cancellation) {
                break;
            }
            let Some((input_index, crash_log)) = pending.pop_front() else {
                break;
            };

            // The successful cancellation check above is the admission boundary.
            // Started publishes that decision; cancellation requested by this callback
            // applies to later queued logs, while this log remains admitted.
            on_event(CrashLogScanRunEvent {
                input_index,
                crash_log: crash_log.clone(),
                kind: CrashLogScanRunEventKind::Started,
                phase: ScanProgressPhase::Setup,
                completed,
                total,
                disposition: None,
            });
            let runtime = runtime.clone();
            let analysis =
                engine
                    .clone()
                    .analyze_and_finalize(input_index, crash_log, phase_tx.clone());
            admitted.spawn_blocking(move || runtime.block_on(analysis));
        }

        if admitted.is_empty() {
            break;
        }

        tokio::select! {
            biased;
            maybe_phase = phase_rx.recv() => {
                if let Some(phase) = maybe_phase {
                    emit_scheduled_phase(on_event, phase, completed, total);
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
                    emit_scheduled_phase(on_event, phase, completed, total);
                }
                completed += 1;
                on_event(outcome.terminal_event(completed, total));
                outcomes.push(outcome);
            }
        }
    }

    while let Ok(phase) = phase_rx.try_recv() {
        emit_scheduled_phase(on_event, phase, completed, total);
    }
    for (input_index, crash_log) in pending {
        let outcome = cancelled_log_outcome(input_index, crash_log);
        completed += 1;
        on_event(outcome.terminal_event(completed, total));
        outcomes.push(outcome);
    }

    outcomes
}

/// Internal normalized Crash Log Scan Run intent.
pub(crate) enum CrashLogScanRunIntent {
    /// A Standard Crash Log Scan Run may move failed logs to Unsolved Logs.
    Standard(StandardCrashLogScanRunIntent),
    /// A Targeted Crash Log Scan Run never moves failed logs to Unsolved Logs.
    Targeted,
}

impl CrashLogScanRunIntent {
    /// Normalizes final-contract request facts for the internal scheduler.
    ///
    /// The public tagged request has already ruled out invalid combinations. This
    /// projection derives the scheduler's Standard/Targeted movement behavior:
    ///
    /// - Targeted mode always wins over any movement flags.
    /// - `move_unsolved_logs == false` means [`StandardUnsolvedLogsIntent::LeaveInPlace`]
    ///   and the destination is ignored.
    /// - Move with an explicit destination means [`StandardUnsolvedLogsIntent::MoveToCustom`].
    /// - Move without a destination means [`StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault`].
    ///
    /// Absolute-path validation remains at the run boundary; this projection is infallible.
    #[must_use]
    pub(crate) fn from_configured_flags(
        targeted_mode: bool,
        move_unsolved_logs: bool,
        unsolved_logs_destination: Option<PathBuf>,
    ) -> Self {
        if targeted_mode {
            return CrashLogScanRunIntent::Targeted;
        }

        let unsolved_logs = if !move_unsolved_logs {
            StandardUnsolvedLogsIntent::LeaveInPlace
        } else if let Some(destination) = unsolved_logs_destination {
            StandardUnsolvedLogsIntent::MoveToCustom(destination)
        } else {
            StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault
        };

        CrashLogScanRunIntent::Standard(StandardCrashLogScanRunIntent { unsolved_logs })
    }
}

/// Internal Standard-run movement intent.
pub(crate) struct StandardCrashLogScanRunIntent {
    /// Unsolved Logs intent for failed Crash Logs and related Autoscan Reports.
    pub unsolved_logs: StandardUnsolvedLogsIntent,
}

/// Standard Crash Log Scan Run Unsolved Logs intent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StandardUnsolvedLogsIntent {
    /// Leave failed Crash Logs and Autoscan Reports in place.
    LeaveInPlace,
    /// Move failed Crash Logs and Autoscan Reports to the configured destination, or canonical default.
    MoveToConfiguredOrDefault,
    /// Move failed Crash Logs and Autoscan Reports to the provided absolute directory.
    MoveToCustom(PathBuf),
}

/// Internal result assembled before final-contract projection.
pub(crate) struct CrashLogScanRunResult {
    /// Lifecycle status for the run as a whole.
    pub status: CrashLogScanRunStatus,
    /// Discovery details when the high-level facade owns discovery.
    pub discovery: Option<CrashLogScanDiscoveryResult>,
    /// Setup details when FCX setup validation was requested.
    pub setup: Option<CrashLogScanSetupResult>,
    /// Installed YAML Data selected for analysis after discovery and setup.
    pub installed_yaml_data: Option<contract::InstalledYamlDataRunData>,
    /// Opaque one-shot continuation when Local Ignore recovery pauses this run.
    pub continuation: Option<contract::CrashLogScanRunContinuation>,
    /// Optional concise run-level message.
    pub message: Option<String>,
    /// Total selected Crash Logs.
    pub total: usize,
    /// Number of successfully scanned Crash Logs with written Autoscan Reports when present.
    pub succeeded: usize,
    /// Number of failed Crash Logs, excluding cancelled entries.
    pub failed: usize,
    /// Number of Unsolved Crash Logs: no stack trace, so no analysis and no report.
    pub unsolved: usize,
    /// Number of Crash Logs cancelled before analysis started.
    pub cancelled: usize,
    /// Per-log outcomes.
    pub logs: Vec<CrashLogScanRunLogOutcome>,
}

impl CrashLogScanRunResult {
    fn empty() -> Self {
        Self {
            status: CrashLogScanRunStatus::NoCrashLogsFound,
            discovery: None,
            setup: None,
            installed_yaml_data: None,
            continuation: None,
            message: Some("No crash logs found".to_string()),
            total: 0,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
        }
    }

    fn from_outcomes(logs: Vec<CrashLogScanRunLogOutcome>) -> Self {
        let total = logs.len();
        let succeeded = logs
            .iter()
            .filter(|outcome| outcome.outcome == CrashLogScanOutcome::Succeeded)
            .count();
        let cancelled = logs
            .iter()
            .filter(|outcome| outcome.outcome == CrashLogScanOutcome::CancelledBeforeStart)
            .count();
        let unsolved = logs
            .iter()
            .filter(|outcome| outcome.outcome == CrashLogScanOutcome::Unsolved)
            .count();
        let failed = total.saturating_sub(succeeded + unsolved + cancelled);

        Self {
            status: if cancelled > 0 {
                CrashLogScanRunStatus::Cancelled
            } else {
                CrashLogScanRunStatus::Completed
            },
            discovery: None,
            setup: None,
            installed_yaml_data: None,
            continuation: None,
            message: None,
            total,
            succeeded,
            failed,
            unsolved,
            cancelled,
            logs,
        }
    }

    fn cancelled_before_discovery() -> Self {
        Self {
            status: CrashLogScanRunStatus::CancelledBeforeDiscovery,
            discovery: None,
            setup: None,
            installed_yaml_data: None,
            continuation: None,
            message: Some("Cancelled before crash log discovery".to_string()),
            total: 0,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
        }
    }

    /// Builds a terminal cancellation result after discovery committed but
    /// before any accepted Crash Log entered execution.
    fn cancelled_after_discovery(discovery: CrashLogScanDiscoveryResult) -> Self {
        let logs = discovery
            .accepted_logs
            .iter()
            .enumerate()
            .map(|(input_index, crash_log)| CrashLogScanRunLogOutcome {
                input_index,
                crash_log: crash_log.clone(),
                autoscan_report: None,
                outcome: CrashLogScanOutcome::CancelledBeforeStart,
                moved_to_unsolved_logs: false,
                analysis_error: None,
                report_write_error: None,
                unsolved_logs_finalization_error: None,
                error: Some(CANCELLED_BY_USER_MESSAGE.to_string()),
                processing_time_us: 0,
                processing_time_ms: 0,
                formid_count: 0,
                plugin_count: 0,
                suspect_count: 0,
            })
            .collect::<Vec<_>>();
        let total = logs.len();

        Self {
            status: CrashLogScanRunStatus::Cancelled,
            discovery: Some(discovery),
            setup: None,
            installed_yaml_data: None,
            continuation: None,
            message: Some("Cancelled after crash log discovery".to_string()),
            total,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: total,
            logs,
        }
    }

    fn no_logs_found(discovery: CrashLogScanDiscoveryResult) -> Self {
        Self {
            status: CrashLogScanRunStatus::NoCrashLogsFound,
            discovery: Some(discovery),
            setup: None,
            installed_yaml_data: None,
            continuation: None,
            message: Some("No crash logs found".to_string()),
            total: 0,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
        }
    }

    fn setup_failed(
        discovery: CrashLogScanDiscoveryResult,
        setup: Option<CrashLogScanSetupResult>,
        message: String,
    ) -> Self {
        let total = discovery.accepted_logs.len();
        Self {
            status: CrashLogScanRunStatus::SetupFailed,
            discovery: Some(discovery),
            setup,
            installed_yaml_data: None,
            continuation: None,
            message: Some(message),
            total,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
        }
    }

    /// Builds the expected pause result after discovery and prepared intake are retained.
    fn local_ignore_recovery_required(
        discovery: CrashLogScanDiscoveryResult,
        setup: Option<CrashLogScanSetupResult>,
        installed_yaml_data: contract::InstalledYamlDataRunData,
        continuation: contract::CrashLogScanRunContinuation,
    ) -> Self {
        let total = discovery.accepted_logs.len();
        Self {
            status: CrashLogScanRunStatus::LocalIgnoreRecoveryRequired,
            discovery: Some(discovery),
            setup,
            installed_yaml_data: Some(installed_yaml_data),
            continuation: Some(continuation),
            message: Some("Local Ignore recovery is required".to_string()),
            total,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
        }
    }
}

/// Internal per-log outcome assembled before final-contract projection.
pub(crate) struct CrashLogScanRunLogOutcome {
    /// Stable index in the adapter-selected Crash Log list.
    pub input_index: usize,
    /// Crash Log path selected for this entry.
    pub crash_log: PathBuf,
    /// Autoscan Report path when one was successfully written.
    pub autoscan_report: Option<PathBuf>,
    /// Outcome kind.
    pub outcome: CrashLogScanOutcome,
    /// Whether the Crash Log or Autoscan Report was moved to Unsolved Logs.
    pub moved_to_unsolved_logs: bool,
    /// Structured analysis failure message, excluding cancellation.
    pub analysis_error: Option<String>,
    /// Structured Autoscan Report persistence failure message.
    pub report_write_error: Option<String>,
    /// Structured Unsolved Logs finalization failure message.
    pub unsolved_logs_finalization_error: Option<String>,
    /// Error message for failed or cancelled outcomes.
    pub error: Option<String>,
    /// Processing time in microseconds.
    pub processing_time_us: u64,
    /// Processing time in milliseconds.
    pub processing_time_ms: u64,
    /// Number of FormIDs found.
    pub formid_count: usize,
    /// Number of plugins detected.
    pub plugin_count: usize,
    /// Number of suspect patterns matched.
    pub suspect_count: usize,
}

impl CrashLogScanRunLogOutcome {
    fn terminal_event(&self, completed: usize, total: usize) -> CrashLogScanRunEvent {
        CrashLogScanRunEvent {
            input_index: self.input_index,
            crash_log: self.crash_log.clone(),
            kind: if self.outcome == CrashLogScanOutcome::Succeeded {
                CrashLogScanRunEventKind::Completed
            } else {
                CrashLogScanRunEventKind::Failed
            },
            phase: ScanProgressPhase::Finalize,
            completed,
            total,
            disposition: Some(match self.outcome {
                CrashLogScanOutcome::Succeeded => contract::LogDisposition::Succeeded,
                CrashLogScanOutcome::Failed => contract::LogDisposition::Failed,
                CrashLogScanOutcome::Unsolved => contract::LogDisposition::Unsolved,
                CrashLogScanOutcome::CancelledBeforeStart => {
                    contract::LogDisposition::CancelledBeforeStart
                }
            }),
        }
    }
}

/// Internal per-log outcome kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CrashLogScanOutcome {
    /// Analysis completed and required Autoscan Report work succeeded.
    Succeeded,
    /// Analysis, Autoscan Report writing, or Unsolved Logs movement failed.
    Failed,
    /// The Crash Log has no stack trace of any form, so it was not analyzed and has no
    /// Autoscan Report. Nothing failed; a failed Unsolved Logs move turns it into `Failed`.
    Unsolved,
    /// Cancellation was requested before this Crash Log started analysis.
    CancelledBeforeStart,
}

/// Internal progress event projected into the final contract's event variants.
pub(crate) struct CrashLogScanRunEvent {
    /// Stable index in the adapter-selected Crash Log list.
    pub input_index: usize,
    /// Crash Log path associated with the event.
    pub crash_log: PathBuf,
    /// Event kind.
    pub kind: CrashLogScanRunEventKind,
    /// Coarse scan progress phase.
    pub phase: ScanProgressPhase,
    /// Number of completed Crash Logs at event time.
    pub completed: usize,
    /// Total selected Crash Logs.
    pub total: usize,
    /// Final contract disposition for terminal events.
    pub disposition: Option<contract::LogDisposition>,
}

/// Internal Crash Log Scan Run progress event kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CrashLogScanRunEventKind {
    /// The Crash Log has been accepted into the run.
    Queued,
    /// The Crash Log has started processing.
    Started,
    /// The Crash Log reported a coarse analysis phase.
    Phase,
    /// The Crash Log completed successfully.
    Completed,
    /// The Crash Log failed, was Unsolved, or was cancelled.
    Failed,
}

/// Completes report persistence, the Simplified Logs copy, and applicable Unsolved Logs
/// movement for one admitted log.
///
/// This function never consults cancellation. It returns only after durable finalization
/// resolves. Unsolved Logs destinations are claimed atomically, so overlapping runs cannot
/// overwrite one another before their terminal events are published.
///
/// `simplified_logs_directory` is `Some` only when Simplify Logs is on. A log that
/// succeeded then gets its copy written there; a failed copy is logged as a warning and
/// leaves the outcome unchanged.
async fn finalize_log_outcome(
    input_index: usize,
    result: AnalysisResult,
    unsolved_logs_destination: Option<&Path>,
    simplified_logs_directory: Option<&Path>,
    orchestrator: &OrchestratorCore,
    #[cfg(test)] test_hooks: &ScanRunTestHooks,
) -> CrashLogScanRunLogOutcome {
    let crash_log = PathBuf::from(result.log_path.clone());
    let mut outcome = outcome_from_analysis(&result);
    let mut error = result.error.clone();
    let analysis_error = if outcome == CrashLogScanOutcome::Failed {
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
                outcome = CrashLogScanOutcome::Failed;
                let message = write_error.to_string();
                report_write_error = Some(message.clone());
                error = Some(message);
            }
        }
    }

    // The copy is a convenience, not part of the durable unit. Failing the log over it
    // would send a Crash Log that scanned fine to Unsolved Logs, so a failed copy is
    // only logged.
    if outcome == CrashLogScanOutcome::Succeeded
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
        outcome,
        CrashLogScanOutcome::Failed | CrashLogScanOutcome::Unsolved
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
            outcome = CrashLogScanOutcome::Failed;
            unsolved_logs_finalization_error = Some(move_error.clone());
            error = Some(match error {
                Some(existing) => format!("{existing}; {move_error}"),
                None => move_error,
            });
        }
    }

    CrashLogScanRunLogOutcome {
        input_index,
        crash_log,
        autoscan_report,
        outcome,
        moved_to_unsolved_logs,
        analysis_error,
        report_write_error,
        unsolved_logs_finalization_error,
        error,
        processing_time_us: result.processing_time_us,
        processing_time_ms: result.processing_time_ms,
        formid_count: result.formid_count,
        plugin_count: result.plugin_count,
        suspect_count: result.suspect_count,
    }
}

/// Emits one admitted log's phase through the scheduler's single observer pump.
fn emit_scheduled_phase<F>(
    on_event: &mut F,
    phase: ScheduledLogPhase,
    completed: usize,
    total: usize,
) where
    F: FnMut(CrashLogScanRunEvent),
{
    on_event(CrashLogScanRunEvent {
        input_index: phase.input_index,
        crash_log: phase.crash_log,
        kind: CrashLogScanRunEventKind::Phase,
        phase: phase.phase,
        completed,
        total,
        disposition: None,
    });
}

/// Builds the terminal non-start outcome for a discovered log left in the queue.
fn cancelled_log_outcome(input_index: usize, crash_log: PathBuf) -> CrashLogScanRunLogOutcome {
    CrashLogScanRunLogOutcome {
        input_index,
        crash_log,
        autoscan_report: None,
        outcome: CrashLogScanOutcome::CancelledBeforeStart,
        moved_to_unsolved_logs: false,
        analysis_error: None,
        report_write_error: None,
        unsolved_logs_finalization_error: None,
        error: Some(CANCELLED_BY_USER_MESSAGE.to_string()),
        processing_time_us: 0,
        processing_time_ms: 0,
        formid_count: 0,
        plugin_count: 0,
        suspect_count: 0,
    }
}

/// Folds the scan-run `max_concurrent` sentinel: `Some(0)` becomes `None`
/// (adaptive default), matching `None`. Any other value is preserved.
fn normalize_scan_run_concurrency(max_concurrent: Option<usize>) -> Option<usize> {
    max_concurrent.filter(|value| *value != 0)
}

fn outcome_from_analysis(result: &AnalysisResult) -> CrashLogScanOutcome {
    if result.success {
        CrashLogScanOutcome::Succeeded
    } else if result.unsolved {
        CrashLogScanOutcome::Unsolved
    } else if result.error.as_deref() == Some(CANCELLED_BY_USER_MESSAGE) {
        CrashLogScanOutcome::CancelledBeforeStart
    } else {
        CrashLogScanOutcome::Failed
    }
}

/// Discovers the complete accepted Crash Log set, returning `None` when
/// cancellation wins before the discovery result is committed.
///
/// # Errors
///
/// Returns an error when Standard directory setup, file organization, or
/// enumeration fails. Targeted path rejections remain structured result data.
async fn discover_scan_source(
    request: &CrashLogScanRunServiceRequest,
) -> Result<Option<CrashLogScanDiscoveryResult>> {
    match &request.source {
        CrashLogScanSource::Standard(source) => {
            let yaml_dir_data = request.installation_root.join("CLASSIC Data");
            // Same composition as `LogCollector::new_for_scan`, but the XSE
            // Folder is derived from this run's Version Registry scope, and its
            // Game Local document is read through this run's YAML-file cache
            // scope, rather than the process defaults.
            let xse_folder = resolve_xse_folder_for_scan_in_scopes(
                &yaml_dir_data,
                request.game.as_str(),
                &request.game_version,
                source.configured_documents_root.as_deref(),
                &request.version_registry,
                &request.yaml_file_cache,
            );
            // Simplified Logs holds `-simple` copies whose names still match `crash-*.log`.
            // Scanning that folder would analyze each copy as a new Crash Log and
            // simplify it again, so a Custom Scan Folder there is skipped (audit S7).
            let custom_scan_directory = source.custom_scan_directory.clone().filter(|directory| {
                let inside = is_inside_simplified_logs(&request.installation_root, directory);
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
            let logs = collector.collect_all().await?;
            if cancellation_requested(request.cancellation.as_ref()) {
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
        CrashLogScanSource::Targeted(source) => {
            let resolution = resolve_targeted_inputs_excluding_simplified_logs(
                source.inputs.clone(),
                &request.installation_root,
            )
            .await;
            if cancellation_requested(request.cancellation.as_ref()) {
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
                searched_locations: source.inputs.clone(),
            }))
        }
    }
}

fn evaluate_setup_for_scan(
    request: &CrashLogScanRunServiceRequest,
) -> Result<(Option<CrashLogScanSetupResult>, bool)> {
    if !request.options.fcx_mode {
        return Ok((None, false));
    }

    let Some(context) = request.setup_context.as_ref() else {
        let setup = CrashLogScanSetupResult::missing_context(
            "FCX Mode requires Crash Log Scan Setup Context",
        );
        return Ok((Some(setup), true));
    };

    let mut intake = GameSetupIntake::new(request.game, &request.game_version);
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
    let game_setup = intake.run_in_scopes(&request.file_hash, &request.version_registry);
    let configuration_issues = detect_setup_configuration_issues(
        game_setup.paths.game_root.as_deref(),
        context.game_root.as_deref(),
        request.game.as_str(),
    )?;
    let setup = CrashLogScanSetupResult::from_game_setup(game_setup, configuration_issues);
    let setup_failed = setup
        .checks
        .iter()
        .any(|check| check.state == GameSetupCheckState::ActionRequired.as_str())
        || !setup.actions.is_empty()
        || !setup.fatal_errors.is_empty();

    Ok((Some(setup), setup_failed))
}

/// Selects the setup-validated game root while retaining the configured root as a failure fallback.
fn configuration_issue_scan_root<'a>(
    resolved_game_root: Option<&'a Path>,
    configured_game_root: Option<&'a Path>,
) -> Option<&'a Path> {
    resolved_game_root.or(configured_game_root)
}

/// Detects setup configuration issues under the resolved root, or the configured fallback.
fn detect_setup_configuration_issues(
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

impl CrashLogScanSetupResult {
    fn missing_context(message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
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

    fn from_game_setup(
        value: GameSetupIntakeResult,
        configuration_issues: Vec<ConfigIssue>,
    ) -> Self {
        let message = if value.actions.is_empty() && value.fatal_errors.is_empty() {
            None
        } else if !value.fatal_errors.is_empty() {
            Some("Game setup validation failed".to_string())
        } else {
            Some("Game setup requires additional input".to_string())
        };

        Self {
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

fn cancellation_requested(cancellation: Option<&Arc<AtomicBool>>) -> bool {
    cancellation.is_some_and(|flag| flag.load(Ordering::Acquire))
}

fn resolve_unsolved_logs_destination(
    ready: &ScanReadyAnalysis,
    intent: &CrashLogScanRunIntent,
) -> Result<Option<PathBuf>> {
    match intent {
        CrashLogScanRunIntent::Targeted => Ok(None),
        CrashLogScanRunIntent::Standard(StandardCrashLogScanRunIntent {
                                            unsolved_logs: StandardUnsolvedLogsIntent::LeaveInPlace,
                                        }) => Ok(None),
        CrashLogScanRunIntent::Standard(StandardCrashLogScanRunIntent {
                                            unsolved_logs: StandardUnsolvedLogsIntent::MoveToCustom(destination),
                                        }) => {
            if destination.is_absolute() {
                Ok(Some(destination.clone()))
            } else {
                Err(ScanLogError::InvalidInput(format!(
                    "Unsolved Logs Destination must be an absolute path: {}",
                    destination.display()
                )))
            }
        }
        CrashLogScanRunIntent::Standard(StandardCrashLogScanRunIntent {
                                            unsolved_logs: StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault,
                                        }) => ready
            .unsolved_logs_destination()
            .map(|destination| Ok(Some(destination.to_path_buf())))
            .unwrap_or_else(|| {
                ready
                    .paths()
                    .map(|paths| Ok(Some(paths.canonical_unsolved_logs_destination())))
                    .unwrap_or_else(|| {
                        Err(ScanLogError::InvalidInput(
                            "Unsolved Logs Destination requires path-backed intake or a custom absolute destination"
                                .to_string(),
                        ))
                    })
            }),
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

#[cfg(test)]
#[path = "scan_run_test_support.rs"]
mod test_support;

#[cfg(test)]
#[path = "scan_run_tests.rs"]
mod tests;
