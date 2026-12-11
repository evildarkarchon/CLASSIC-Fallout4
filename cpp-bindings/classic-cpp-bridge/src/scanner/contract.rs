use crate::runtime_support::block_on;
use classic_config_core::{
    InspectedYamlDataFile, InstalledYamlDataProvenance, InstalledYamlDataRole,
    YamlDataContentIdentity,
};
use classic_scan_presentation::{
    DisplayLine, DisplaySegment, DisplaySeverity, PendingRecoveryWithPrompt, RecoveryPrompt,
    ScanProgressTracker, render_discovery_rejections, render_event, render_infrastructure_error,
    render_installed_yaml_data_warning, render_local_ignore_recovery,
    render_observer_delivery_failure, render_resume_error, render_run_result,
    take_pending_recovery,
};
use classic_scanlog_core::scan_run::contract;
use classic_scanlog_core::{
    ConfigIssue as CoreFcxConfigIssue, CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource,
    CrashLogScanRunStatus, CrashLogScanSetupResult, ScanProgressPhase,
};
use classic_shared_core::GameId;
use classic_vocabulary::Vocabulary;
use std::path::PathBuf;

use super::ffi;

/// Opaque invariant-preserving request for the final Crash Log Scan Run contract.
pub(crate) struct ScanRunRequest {
    inner: contract::Request,
}

impl ScanRunRequest {
    /// Wraps a request the Crash Log Scan Launch already built, so it executes unchanged.
    pub(super) fn from_core(inner: contract::Request) -> Self {
        Self { inner }
    }
}

/// Opaque cooperative cancellation control for the final contract.
pub(crate) struct ScanRunCancellation {
    inner: contract::Cancellation,
}

/// Opaque execution operation that owns a DTO envelope and an optional pending recovery.
///
/// A paused run is answered only by settling its pending recovery; the separate resume and
/// abandon entry points and the continuation accessors were removed (ADR-0009).
pub(crate) struct ScanRunContractExecution {
    result: ffi::ScanRunContractExecutionResult,
    pending_recovery: Option<ScanRunPendingRecovery>,
}

/// A paused run's pending recovery: the prompt to show, whether cancellation was already
/// requested, and the one settlement the run accepts.
pub(crate) struct ScanRunPendingRecovery {
    inner: PendingRecoveryWithPrompt,
}

/// Creates an uncancelled, monotonic control for one final-contract run.
pub(crate) fn scan_run_cancellation_new() -> Box<ScanRunCancellation> {
    Box::new(ScanRunCancellation {
        inner: contract::Cancellation::new(),
    })
}

/// Requests cooperative cancellation at the next Rust-owned safe seam.
pub(crate) fn scan_run_cancellation_cancel(cancellation: &ScanRunCancellation) {
    cancellation.inner.cancel();
}

/// Returns whether cancellation has been requested for this control.
pub(crate) fn scan_run_cancellation_is_cancelled(cancellation: &ScanRunCancellation) -> bool {
    cancellation.inner.is_cancelled()
}

/// Executes one final-contract request with an optional serialized C++ observer.
///
/// Passing a null observer disables observation. Infrastructure failures are
/// returned in the typed execution envelope rather than flattened into a CXX exception.
/// A failed observer delivery is applied under `observer_failure_policy` by Rust and
/// reported in the envelope.
///
/// Returns an error only for an out-of-range policy, rejected before the run starts.
///
/// # Safety
///
/// A non-null `observer` must point to a live `ScanRunObserver` for the entire
/// synchronous call and must not throw from `on_scan_run_event`.
pub(crate) unsafe fn scan_run_contract_execute(
    request: &ScanRunRequest,
    cancellation: &ScanRunCancellation,
    observer: *const ffi::ScanRunObserver,
    observer_failure_policy: ffi::ScanRunObserverFailurePolicy,
) -> Result<Box<ScanRunContractExecution>, String> {
    let policy = map_observer_failure_policy(observer_failure_policy)?;
    // SAFETY: the caller contract requires a non-null pointer to stay live for
    // this synchronous invocation; null explicitly means observation is disabled.
    let observer = unsafe { observer.as_ref() };
    Ok(Box::new(execute_with_observer(
        request,
        cancellation,
        observer,
        policy,
    )))
}

fn execute_with_observer<S: ScanRunEventSink + ?Sized>(
    request: &ScanRunRequest,
    cancellation: &ScanRunCancellation,
    observer: Option<&S>,
    policy: contract::ObserverFailurePolicy,
) -> ScanRunContractExecution {
    let result = match observer {
        Some(observer) => {
            let mut adapter = CxxObserverAdapter::new(observer);
            block_on(contract::execute(
                request.inner.clone(),
                &cancellation.inner,
                Some(&mut adapter),
                policy,
            ))
        }
        None => block_on(contract::execute(
            request.inner.clone(),
            &cancellation.inner,
            None,
            policy,
        )),
    };

    execution_from_initial_result(result, policy)
}

/// Moves the DTO envelope out while leaving an ignored default behind.
pub(crate) fn scan_run_contract_execution_take_result(
    execution: &mut ScanRunContractExecution,
) -> ffi::ScanRunContractExecutionResult {
    std::mem::replace(&mut execution.result, empty_execution_result_dto())
}

/// Returns whether the operation still offers a pending recovery to settle.
pub(crate) fn scan_run_contract_execution_has_pending_recovery(
    execution: &ScanRunContractExecution,
) -> bool {
    execution.pending_recovery.is_some()
}

/// Moves the pending recovery out of its initial execution operation.
///
/// Returns an error when the run did not pause, or when the pending recovery was already taken.
pub(crate) fn scan_run_contract_execution_take_pending_recovery(
    execution: &mut ScanRunContractExecution,
) -> Result<Box<ScanRunPendingRecovery>, String> {
    execution
        .pending_recovery
        .take()
        .map(Box::new)
        .ok_or_else(|| "scan run execution has no pending recovery".to_string())
}

/// Returns the recovery prompt Rust rendered for this pending recovery.
pub(crate) fn scan_run_pending_recovery_prompt(
    pending: &ScanRunPendingRecovery,
) -> ffi::ScanRunRecoveryPrompt {
    recovery_prompt_to_dto(pending.inner.prompt())
}

/// Returns whether cancellation of the paused run was already requested.
///
/// Read live from the control the caller handed to `scan_run_contract_execute`. When true, a
/// frontend must not prompt; it settles with no decision.
pub(crate) fn scan_run_pending_recovery_cancellation_requested(
    pending: &ScanRunPendingRecovery,
) -> bool {
    pending.inner.cancellation_requested()
}

/// Settles the paused run once, synchronously, with an optional Local Ignore Recovery Decision.
///
/// `settlement.has_decision == false` abandons the run: Rust cancels the run's own control and
/// finishes cancelled after discovery with no filesystem work. The result is the ordinary
/// execution envelope, which is a shared struct and so can never carry a continuation or a
/// pending recovery; that is what makes a second recovery request unrepresentable here. Replay
/// is projected into the typed consumed-continuation resume-error envelope.
///
/// Returns an error only for an out-of-range decision or policy, rejected before anything is
/// claimed.
///
/// # Safety
///
/// A non-null `observer` must point to a live `ScanRunObserver` for this synchronous call.
pub(crate) unsafe fn scan_run_pending_recovery_settle(
    pending: &ScanRunPendingRecovery,
    settlement: ffi::ScanRunLocalIgnoreRecoverySettlement,
    observer: *const ffi::ScanRunObserver,
    observer_failure_policy: ffi::ScanRunObserverFailurePolicy,
) -> Result<ffi::ScanRunContractExecutionResult, String> {
    let policy = map_observer_failure_policy(observer_failure_policy)?;
    // SAFETY: the caller contract requires a non-null pointer to stay live for
    // this synchronous invocation; null explicitly means observation is disabled.
    let observer = unsafe { observer.as_ref() };
    // `decision` is meaningful only beside `has_decision`, as with every other `has_` pair on
    // this bridge, so an out-of-range value is rejected only when a decision is claimed.
    let decision = if settlement.has_decision {
        Some(map_local_ignore_recovery_decision(settlement.decision)?)
    } else {
        None
    };
    Ok(settle_with_observer(pending, decision, observer, policy))
}

fn settle_with_observer<S: ScanRunEventSink + ?Sized>(
    pending: &ScanRunPendingRecovery,
    decision: Option<contract::LocalIgnoreRecoveryDecision>,
    observer: Option<&S>,
    policy: contract::ObserverFailurePolicy,
) -> ffi::ScanRunContractExecutionResult {
    let result = match observer {
        Some(observer) => {
            let mut adapter = CxxObserverAdapter::new(observer);
            block_on(pending.inner.settle(decision, Some(&mut adapter), policy))
        }
        None => block_on(pending.inner.settle(decision, None, policy)),
    };

    // Widened back into a run result only to share the one projection; it has no continuation.
    execution_result_from_settled(result.map(contract::RunResult::from), policy)
}

fn execution_from_initial_result(
    result: Result<contract::RunResult, contract::InfrastructureError>,
    policy: contract::ObserverFailurePolicy,
) -> ScanRunContractExecution {
    match result {
        // The pending recovery is taken out of the result before the result is projected, and
        // therefore before it is rendered. That ordering is load-bearing rather than
        // incidental: `render_run_result` borrows the result, so taking the pending recovery
        // out afterwards would borrow across the mutation and not compile.
        Ok(mut result) => {
            // Taken through the presentation crate so the pending recovery carries the prompt
            // it rendered.
            let pending = take_pending_recovery(&mut result);
            ScanRunContractExecution {
                pending_recovery: pending.map(|inner| ScanRunPendingRecovery { inner }),
                result: success_execution_result_dto(result, policy),
            }
        }
        Err(error) => ScanRunContractExecution {
            result: infrastructure_execution_result_dto(error, policy),
            pending_recovery: None,
        },
    }
}

/// Projects one settlement outcome into the shared execution envelope.
///
/// Infrastructure failures use the infrastructure payload; every other settle failure,
/// including the consumed-continuation replay, uses the typed resume-error payload.
fn execution_result_from_settled(
    result: Result<contract::RunResult, contract::ResumeError>,
    policy: contract::ObserverFailurePolicy,
) -> ffi::ScanRunContractExecutionResult {
    match result {
        Ok(result) => success_execution_result_dto(result, policy),
        Err(contract::ResumeError::Infrastructure(error)) => {
            infrastructure_execution_result_dto(error, policy)
        }
        Err(error) => ffi::ScanRunContractExecutionResult {
            has_result: false,
            result: empty_run_result_dto(),
            has_error: false,
            error: empty_infrastructure_error_dto(),
            has_resume_error: true,
            // Rendered before `resume_error_to_dto` consumes the error. The rendered lines
            // deliberately omit the stable resume error code that `code` still carries: the
            // code is machine-facing identity for a consumer to match on, and a sentence is
            // not where it belongs.
            display_lines: display_lines_to_dto(&render_resume_error(&error)),
            installed_yaml_data_warning_lines: Vec::new(),
            resume_error: resume_error_to_dto(error),
            // A resume that failed is not waiting on a decision; it already had one.
            has_recovery_prompt: false,
            recovery_prompt: empty_recovery_prompt_dto(),
            // Every non-infrastructure resume error is decided before any event is delivered,
            // so no delivery can have failed yet.
            has_observer_delivery_failure: false,
            observer_delivery_failure_message: String::new(),
            observer_delivery_failure_display_lines: Vec::new(),
        },
    }
}

fn success_execution_result_dto(
    mut result: contract::RunResult,
    policy: contract::ObserverFailurePolicy,
) -> ffi::ScanRunContractExecutionResult {
    let (
        has_observer_delivery_failure,
        observer_delivery_failure_message,
        observer_delivery_failure_display_lines,
    ) = observer_delivery_failure_to_dto(result.observer_delivery_failure.take(), policy);
    // Rendered from the borrowed result before `run_result_to_dto` consumes it. The
    // caller has already taken the pending recovery out, which is what makes the borrow legal.
    let display_lines = display_lines_to_dto(&render_run_result(&result));
    let installed_yaml_data_warning_lines = result
        .installed_yaml_data
        .as_ref()
        .map(render_installed_yaml_data_warning)
        .map(|lines| display_lines_to_dto(&lines))
        .unwrap_or_default();
    // Rendered only for the one status that pauses for an answer. Every other status has
    // nothing to ask, and a prompt attached to a finished run would invite a frontend to show
    // one. This is also exactly when the execution offers a pending recovery to answer with.
    let has_recovery_prompt = result.status == contract::RunStatus::LocalIgnoreRecoveryRequired;
    let recovery_prompt = if has_recovery_prompt {
        recovery_prompt_to_dto(&render_local_ignore_recovery(
            result.installed_yaml_data.as_ref(),
        ))
    } else {
        empty_recovery_prompt_dto()
    };
    ffi::ScanRunContractExecutionResult {
        has_result: true,
        result: run_result_to_dto(result),
        has_error: false,
        error: empty_infrastructure_error_dto(),
        has_resume_error: false,
        resume_error: empty_resume_error_dto(),
        display_lines,
        installed_yaml_data_warning_lines,
        has_recovery_prompt,
        recovery_prompt,
        has_observer_delivery_failure,
        observer_delivery_failure_message,
        observer_delivery_failure_display_lines,
    }
}

fn infrastructure_execution_result_dto(
    mut error: contract::InfrastructureError,
    policy: contract::ObserverFailurePolicy,
) -> ffi::ScanRunContractExecutionResult {
    let display_lines = display_lines_to_dto(&render_infrastructure_error(&error));
    let (
        has_observer_delivery_failure,
        observer_delivery_failure_message,
        observer_delivery_failure_display_lines,
    ) = observer_delivery_failure_to_dto(error.observer_delivery_failure.take(), policy);
    ffi::ScanRunContractExecutionResult {
        has_result: false,
        result: empty_run_result_dto(),
        has_error: true,
        error: infrastructure_error_to_dto(error),
        has_resume_error: false,
        resume_error: empty_resume_error_dto(),
        display_lines,
        installed_yaml_data_warning_lines: Vec::new(),
        // A run that failed run-wide never reached a decision to pause on.
        has_recovery_prompt: false,
        recovery_prompt: empty_recovery_prompt_dto(),
        has_observer_delivery_failure,
        observer_delivery_failure_message,
        observer_delivery_failure_display_lines,
    }
}

/// Flattens the Rust-reported delivery failure into the envelope's `has_` pair and rendered line.
fn observer_delivery_failure_to_dto(
    failure: Option<contract::ObserverDeliveryFailure>,
    policy: contract::ObserverFailurePolicy,
) -> (bool, String, Vec<ffi::ScanRunDisplayLine>) {
    failure.map_or_else(
        || (false, String::new(), Vec::new()),
        |failure| {
            (
                true,
                failure.message,
                display_lines_to_dto(&[render_observer_delivery_failure(policy)]),
            )
        },
    )
}

/// Flattens rendered Display Content into the CXX mirror types.
///
/// `cxx` cannot express a Rust enum carrying payloads, so each segment crosses as a kind
/// tag plus one field per payload shape. Fields the kind does not use stay empty rather
/// than carrying a sentinel, because an empty string is what a C++ consumer already reads
/// as "not present" everywhere else in this bridge.
pub(super) fn display_lines_to_dto(lines: &[DisplayLine]) -> Vec<ffi::ScanRunDisplayLine> {
    lines
        .iter()
        .map(|line| ffi::ScanRunDisplayLine {
            severity: map_display_severity(line.severity),
            segments: line.segments.iter().map(display_segment_to_dto).collect(),
        })
        .collect()
}

/// Flattens one typed segment, filling exactly the fields its kind selects.
fn display_segment_to_dto(segment: &DisplaySegment) -> ffi::ScanRunDisplaySegment {
    let mut dto = ffi::ScanRunDisplaySegment {
        kind: ffi::ScanRunDisplaySegmentKind::Text,
        text: String::new(),
        path: String::new(),
        count: 0,
    };
    match segment {
        DisplaySegment::Text(text) => {
            // Assigned rather than left to the initializer's default, so reordering the fields
            // above cannot silently relabel a `Text` segment as some other kind.
            dto.kind = ffi::ScanRunDisplaySegmentKind::Text;
            dto.text = (*text).to_string();
        }
        DisplaySegment::Label(label) => {
            dto.kind = ffi::ScanRunDisplaySegmentKind::Label;
            dto.text = (*label).to_string();
        }
        DisplaySegment::Count { value, noun } => {
            dto.kind = ffi::ScanRunDisplaySegmentKind::Count;
            // The noun rides in `text` already agreeing with `value`. An adapter prints the
            // two side by side; it never re-decides the form.
            dto.text = (*noun).to_string();
            dto.count = *value;
        }
        DisplaySegment::Path(path) => {
            dto.kind = ffi::ScanRunDisplaySegmentKind::Path;
            dto.path = path.to_string_lossy().into_owned();
        }
        DisplaySegment::Name(name) => {
            dto.kind = ffi::ScanRunDisplaySegmentKind::Name;
            dto.text = name.clone();
        }
        DisplaySegment::Emphasis(value) => {
            dto.kind = ffi::ScanRunDisplaySegmentKind::Emphasis;
            dto.text = value.clone();
        }
    }
    dto
}

/// Flattens a rendered Local Ignore recovery prompt into the CXX mirror types.
///
/// The decision descriptions cross as ordinary segment lists, the same flattening the lines
/// beside them use, so a C++ consumer reads a description with the renderer it already has.
fn recovery_prompt_to_dto(prompt: &RecoveryPrompt) -> ffi::ScanRunRecoveryPrompt {
    ffi::ScanRunRecoveryPrompt {
        lines: display_lines_to_dto(&prompt.lines),
        decisions: prompt
            .decisions
            .iter()
            .map(|description| ffi::ScanRunRecoveryDecisionDescription {
                decision: map_local_ignore_recovery_decision_to_dto(description.decision),
                label: description.label.to_string(),
                description: description
                    .description
                    .iter()
                    .map(display_segment_to_dto)
                    .collect(),
                available: description.available,
            })
            .collect(),
    }
}

/// Maps a Rust-owned recovery decision onto its CXX twin.
///
/// The outbound half of the mapping whose inbound half is
/// [`map_local_ignore_recovery_decision`]. Written separately because Rust cannot invert a
/// `match`, and exhaustive so that a third variant added to the contract stops this from
/// compiling rather than silently describing itself as one of the two that exist.
fn map_local_ignore_recovery_decision_to_dto(
    value: contract::LocalIgnoreRecoveryDecision,
) -> ffi::ScanRunLocalIgnoreRecoveryDecision {
    match value {
        contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore => {
            ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore
        }
        contract::LocalIgnoreRecoveryDecision::ResetToDefault => {
            ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault
        }
    }
}

/// Builds the prompt an envelope carries when it is not waiting on a decision.
fn empty_recovery_prompt_dto() -> ffi::ScanRunRecoveryPrompt {
    ffi::ScanRunRecoveryPrompt {
        lines: Vec::new(),
        decisions: Vec::new(),
    }
}

/// Maps how gravely a line should read onto its scanner-local CXX twin.
///
/// Exhaustive rather than numeric: the two enumerations agree on discriminants today, but a
/// `match` is what makes them keep agreeing when either one gains a variant.
fn map_display_severity(value: DisplaySeverity) -> ffi::ScanRunDisplaySeverity {
    match value {
        DisplaySeverity::Info => ffi::ScanRunDisplaySeverity::Info,
        DisplaySeverity::Notice => ffi::ScanRunDisplaySeverity::Notice,
        DisplaySeverity::Warning => ffi::ScanRunDisplaySeverity::Warning,
        DisplaySeverity::Failure => ffi::ScanRunDisplaySeverity::Failure,
        DisplaySeverity::Success => ffi::ScanRunDisplaySeverity::Success,
    }
}

/// Receives one projected `ScanRunContractEvent` DTO.
///
/// Production code delivers to `ffi::ScanRunObserver`; tests substitute an in-process sink to
/// exercise `CxxObserverAdapter` and its `ScanProgressTracker` across real execute and settle runs.
trait ScanRunEventSink {
    fn deliver_scan_run_event(
        &self,
        event: &ffi::ScanRunContractEvent,
    ) -> ffi::ScanRunObserverDelivery;
}

impl ScanRunEventSink for ffi::ScanRunObserver {
    fn deliver_scan_run_event(
        &self,
        event: &ffi::ScanRunContractEvent,
    ) -> ffi::ScanRunObserverDelivery {
        self.on_scan_run_event(event)
    }
}

struct CxxObserverAdapter<'a, S: ScanRunEventSink + ?Sized = ffi::ScanRunObserver> {
    observer: &'a S,
    progress: ScanProgressTracker,
}

impl<'a, S: ScanRunEventSink + ?Sized> CxxObserverAdapter<'a, S> {
    fn new(observer: &'a S) -> Self {
        Self {
            observer,
            progress: ScanProgressTracker::new(),
        }
    }
}

// The final core serializes observer calls. The C++ object is borrowed for the
// blocking execution and its noexcept method may be called from that execution context.
unsafe impl<S: ScanRunEventSink + ?Sized> Send for CxxObserverAdapter<'_, S> {}

impl<S: ScanRunEventSink + ?Sized> contract::Observer for CxxObserverAdapter<'_, S> {
    fn on_event(
        &mut self,
        event: contract::Event,
    ) -> Result<(), contract::ObserverDeliveryFailure> {
        let dto = observe_event_to_dto(&mut self.progress, event);
        let delivery = self.observer.deliver_scan_run_event(&dto);
        if !delivery.failed {
            return Ok(());
        }
        // A C++ observer may fail without saying why; the envelope still needs a message.
        let message = if delivery.message.trim().is_empty() {
            "C++ scan-run observer reported a delivery failure".to_string()
        } else {
            delivery.message
        };
        Err(contract::ObserverDeliveryFailure::new(message))
    }
}

fn map_run_status(value: CrashLogScanRunStatus) -> ffi::ScanRunContractStatus {
    match value {
        CrashLogScanRunStatus::Completed => ffi::ScanRunContractStatus::Completed,
        CrashLogScanRunStatus::NoCrashLogsFound => ffi::ScanRunContractStatus::NoCrashLogsFound,
        CrashLogScanRunStatus::SetupFailed => ffi::ScanRunContractStatus::SetupFailed,
        CrashLogScanRunStatus::CancelledBeforeDiscovery => {
            ffi::ScanRunContractStatus::CancelledBeforeDiscovery
        }
        CrashLogScanRunStatus::Cancelled => ffi::ScanRunContractStatus::Cancelled,
        CrashLogScanRunStatus::LocalIgnoreRecoveryRequired => {
            ffi::ScanRunContractStatus::LocalIgnoreRecoveryRequired
        }
    }
}

fn map_discovery_source(value: CrashLogScanDiscoverySource) -> ffi::ScanRunContractDiscoverySource {
    match value {
        CrashLogScanDiscoverySource::Standard => ffi::ScanRunContractDiscoverySource::Standard,
        CrashLogScanDiscoverySource::Targeted => ffi::ScanRunContractDiscoverySource::Targeted,
    }
}

fn map_log_disposition(value: contract::LogDisposition) -> ffi::ScanRunContractLogDisposition {
    match value {
        contract::LogDisposition::Succeeded => ffi::ScanRunContractLogDisposition::Succeeded,
        contract::LogDisposition::Failed => ffi::ScanRunContractLogDisposition::Failed,
        contract::LogDisposition::Unsolved => ffi::ScanRunContractLogDisposition::Unsolved,
        contract::LogDisposition::CancelledBeforeStart => {
            ffi::ScanRunContractLogDisposition::CancelledBeforeStart
        }
    }
}

fn map_log_failure_stage(value: contract::LogFailureStage) -> ffi::ScanRunContractLogFailureStage {
    match value {
        contract::LogFailureStage::Analysis => ffi::ScanRunContractLogFailureStage::Analysis,
        contract::LogFailureStage::ReportWrite => ffi::ScanRunContractLogFailureStage::ReportWrite,
        contract::LogFailureStage::UnsolvedLogsFinalization => {
            ffi::ScanRunContractLogFailureStage::UnsolvedLogsFinalization
        }
    }
}

fn map_infrastructure_error_stage(
    value: contract::InfrastructureErrorStage,
) -> ffi::ScanRunContractInfrastructureErrorStage {
    match value {
        contract::InfrastructureErrorStage::RequestValidation => {
            ffi::ScanRunContractInfrastructureErrorStage::RequestValidation
        }
        contract::InfrastructureErrorStage::Discovery => {
            ffi::ScanRunContractInfrastructureErrorStage::Discovery
        }
        contract::InfrastructureErrorStage::Intake => {
            ffi::ScanRunContractInfrastructureErrorStage::Intake
        }
        contract::InfrastructureErrorStage::FormIdDatabaseAccess => {
            ffi::ScanRunContractInfrastructureErrorStage::FormIdDatabaseAccess
        }
        contract::InfrastructureErrorStage::Initialization => {
            ffi::ScanRunContractInfrastructureErrorStage::Initialization
        }
        contract::InfrastructureErrorStage::InternalInvariant => {
            ffi::ScanRunContractInfrastructureErrorStage::InternalInvariant
        }
    }
}

fn map_phase(value: ScanProgressPhase) -> ffi::ScanRunContractProgressPhase {
    match value {
        ScanProgressPhase::Setup => ffi::ScanRunContractProgressPhase::Setup,
        ScanProgressPhase::Parse => ffi::ScanRunContractProgressPhase::Parse,
        ScanProgressPhase::Analyze => ffi::ScanRunContractProgressPhase::Analyze,
        ScanProgressPhase::Finalize => ffi::ScanRunContractProgressPhase::Finalize,
    }
}

/// Maps discovery without separating rejected paths from their reasons.
fn discovery_to_dto(value: CrashLogScanDiscoveryResult) -> ffi::ScanRunContractDiscoveryResult {
    ffi::ScanRunContractDiscoveryResult {
        source: map_discovery_source(value.source),
        accepted_logs: value
            .accepted_logs
            .into_iter()
            .map(path_to_string)
            .collect(),
        rejected_inputs: value
            .rejected_inputs
            .into_iter()
            .map(|rejected| ffi::ScanRunContractRejectedInput {
                path: path_to_string(rejected.path),
                reason: rejected.reason,
            })
            .collect(),
        searched_locations: value
            .searched_locations
            .into_iter()
            .map(path_to_string)
            .collect(),
    }
}

/// Maps one terminal log result while preserving every failure and optional-field presence.
fn log_result_to_dto(value: contract::LogResult) -> ffi::ScanRunContractLogResult {
    let (has_autoscan_report, autoscan_report) = optional_path_to_dto(value.autoscan_report);
    let (has_message, message) = optional_string_to_dto(value.message);
    ffi::ScanRunContractLogResult {
        discovery_index: value.discovery_index,
        crash_log: path_to_string(value.crash_log),
        has_autoscan_report,
        autoscan_report,
        disposition: map_log_disposition(value.disposition),
        failures: value
            .failures
            .into_iter()
            .map(|failure| ffi::ScanRunContractLogFailure {
                stage: map_log_failure_stage(failure.stage),
                message: failure.message,
            })
            .collect(),
        has_message,
        message,
        moved_to_unsolved_logs: value.moved_to_unsolved_logs,
        processing_time_us: value.processing_time_us,
        processing_time_ms: value.processing_time_ms,
        formid_count: value.formid_count,
        plugin_count: value.plugin_count,
        suspect_count: value.suspect_count,
    }
}

/// Maps the complete terminal result and supplies ignored defaults beside explicit presence flags.
fn run_result_to_dto(value: contract::RunResult) -> ffi::ScanRunContractRunResult {
    let (has_discovery, discovery) = value
        .discovery
        .map(|discovery| (true, discovery_to_dto(discovery)))
        .unwrap_or_else(|| (false, empty_discovery_dto()));
    let (has_setup, setup) = value
        .setup
        .map(|setup| (true, setup_to_dto(setup)))
        .unwrap_or_else(|| (false, empty_setup_dto()));
    let (has_installed_yaml_data, installed_yaml_data) = value
        .installed_yaml_data
        .map(|installed| (true, installed_yaml_data_to_dto(installed)))
        .unwrap_or_else(|| (false, empty_installed_yaml_data_dto()));
    let (has_effective_concurrency, effective_concurrency) = value
        .effective_concurrency
        .map(|value| (true, value))
        .unwrap_or((false, 0));
    let (has_message, message) = optional_string_to_dto(value.message);

    ffi::ScanRunContractRunResult {
        status: map_run_status(value.status),
        has_discovery,
        discovery,
        has_setup,
        setup,
        has_installed_yaml_data,
        installed_yaml_data,
        has_effective_concurrency,
        effective_concurrency,
        has_message,
        message,
        total: value.total,
        succeeded: value.succeeded,
        failed: value.failed,
        unsolved: value.unsolved,
        cancelled: value.cancelled,
        logs: value.logs.into_iter().map(log_result_to_dto).collect(),
    }
}

/// Preserves the typed run-wide stage, message, and optional relevant path.
fn infrastructure_error_to_dto(
    value: contract::InfrastructureError,
) -> ffi::ScanRunContractInfrastructureError {
    let (has_path, path) = optional_path_to_dto(value.path);
    ffi::ScanRunContractInfrastructureError {
        stage: map_infrastructure_error_stage(value.stage),
        message: value.message,
        has_path,
        path,
    }
}

fn empty_discovery_dto() -> ffi::ScanRunContractDiscoveryResult {
    ffi::ScanRunContractDiscoveryResult {
        source: ffi::ScanRunContractDiscoverySource::Standard,
        accepted_logs: Vec::new(),
        rejected_inputs: Vec::new(),
        searched_locations: Vec::new(),
    }
}

/// Maps run-scoped setup data without collapsing an absent message into an empty present value.
fn setup_to_dto(value: CrashLogScanSetupResult) -> ffi::ScanRunContractSetupResult {
    let (has_message, message) = optional_string_to_dto(value.message);
    ffi::ScanRunContractSetupResult {
        status: value.status.as_str().to_string(),
        has_message,
        message,
        rendered_report: value.rendered_report,
        checks: value
            .checks
            .into_iter()
            .map(|check| ffi::ScanRunSetupCheckDto {
                kind: check.kind.as_str().to_string(),
                state: check.state.as_str().to_string(),
                message: check.message,
                details: check.details,
            })
            .collect(),
        path_updates: value
            .path_updates
            .into_iter()
            .map(|update| ffi::ScanRunSetupPathUpdateDto {
                kind: update.kind.as_str().to_string(),
                path: path_to_string(update.path),
            })
            .collect(),
        configuration_issues: value
            .configuration_issues
            .iter()
            .map(fcx_issue_to_dto)
            .collect(),
        actions: value
            .actions
            .into_iter()
            .map(|action| action.as_str().to_string())
            .collect(),
        fatal_errors: value.fatal_errors,
    }
}

fn empty_setup_dto() -> ffi::ScanRunContractSetupResult {
    ffi::ScanRunContractSetupResult {
        status: String::new(),
        has_message: false,
        message: String::new(),
        rendered_report: String::new(),
        checks: Vec::new(),
        path_updates: Vec::new(),
        configuration_issues: Vec::new(),
        actions: Vec::new(),
        fatal_errors: Vec::new(),
    }
}

fn empty_run_result_dto() -> ffi::ScanRunContractRunResult {
    ffi::ScanRunContractRunResult {
        status: ffi::ScanRunContractStatus::Completed,
        has_discovery: false,
        discovery: empty_discovery_dto(),
        has_setup: false,
        setup: empty_setup_dto(),
        has_installed_yaml_data: false,
        installed_yaml_data: empty_installed_yaml_data_dto(),
        has_effective_concurrency: false,
        effective_concurrency: 0,
        has_message: false,
        message: String::new(),
        total: 0,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
    }
}

fn empty_infrastructure_error_dto() -> ffi::ScanRunContractInfrastructureError {
    ffi::ScanRunContractInfrastructureError {
        stage: ffi::ScanRunContractInfrastructureErrorStage::RequestValidation,
        message: String::new(),
        has_path: false,
        path: String::new(),
    }
}

fn resume_error_to_dto(error: contract::ResumeError) -> ffi::ScanRunContractResumeError {
    let kind = error.kind();
    let message = error.to_string();
    let mut dto = empty_resume_error_dto();
    dto.kind = map_resume_error_kind(kind);
    dto.code = kind.as_str().to_string();
    dto.message = message;
    match error {
        contract::ResumeError::ContinuationConsumed | contract::ResumeError::Infrastructure(_) => {}
        contract::ResumeError::LocalIgnoreResetConflict(conflict) => {
            dto.has_expected_identity = true;
            dto.expected_identity = yaml_data_content_identity_to_dto(conflict.expected_identity);
            if let Some(actual) = conflict.actual_identity {
                dto.has_actual_identity = true;
                dto.actual_identity = yaml_data_content_identity_to_dto(actual);
            }
            if let Some(backup_path) = conflict.backup_path {
                dto.has_backup_path = true;
                dto.backup_path = path_to_string(backup_path);
            }
        }
        contract::ResumeError::LocalIgnoreResetBackupFailure(failure)
        | contract::ResumeError::LocalIgnoreResetReplacementFailure(failure) => {
            dto.has_path = true;
            dto.path = path_to_string(failure.path);
            if let Some(stage) = failure.stage {
                dto.has_stage = true;
                dto.stage = map_reset_failure_stage(stage);
            }
        }
        contract::ResumeError::LocalIgnoreResetDurabilityUnknown(receipt) => {
            dto.has_path = true;
            dto.path = path_to_string(receipt.path);
            dto.has_backup_path = true;
            dto.backup_path = path_to_string(receipt.backup_path);
            dto.has_durability_receipt = true;
            dto.malformed_identity = yaml_data_content_identity_to_dto(receipt.malformed_identity);
            dto.backup_identity = yaml_data_content_identity_to_dto(receipt.backup_identity);
            dto.replacement_identity =
                yaml_data_content_identity_to_dto(receipt.replacement_identity);
        }
    }
    dto
}

fn empty_resume_error_dto() -> ffi::ScanRunContractResumeError {
    ffi::ScanRunContractResumeError {
        kind: ffi::ScanRunContractResumeErrorKind::ContinuationConsumed,
        code: String::new(),
        message: String::new(),
        has_path: false,
        path: String::new(),
        has_stage: false,
        stage: ffi::ScanRunLocalIgnoreResetFailureStage::Create,
        has_expected_identity: false,
        expected_identity: empty_yaml_data_content_identity_dto(),
        has_actual_identity: false,
        actual_identity: empty_yaml_data_content_identity_dto(),
        has_backup_path: false,
        backup_path: String::new(),
        has_durability_receipt: false,
        malformed_identity: empty_yaml_data_content_identity_dto(),
        backup_identity: empty_yaml_data_content_identity_dto(),
        replacement_identity: empty_yaml_data_content_identity_dto(),
    }
}

fn empty_execution_result_dto() -> ffi::ScanRunContractExecutionResult {
    ffi::ScanRunContractExecutionResult {
        has_result: false,
        result: empty_run_result_dto(),
        has_error: false,
        error: empty_infrastructure_error_dto(),
        has_resume_error: false,
        resume_error: empty_resume_error_dto(),
        // No payload is present, so there is nothing for this envelope to say.
        display_lines: Vec::new(),
        installed_yaml_data_warning_lines: Vec::new(),
        has_recovery_prompt: false,
        recovery_prompt: empty_recovery_prompt_dto(),
        has_observer_delivery_failure: false,
        observer_delivery_failure_message: String::new(),
        observer_delivery_failure_display_lines: Vec::new(),
    }
}

fn optional_string_to_dto(value: Option<String>) -> (bool, String) {
    value.map(|value| (true, value)).unwrap_or_default()
}

fn optional_path_to_dto(value: Option<PathBuf>) -> (bool, String) {
    value
        .map(|path| (true, path_to_string(path)))
        .unwrap_or_default()
}

fn path_to_string(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

/// Projects one observed lifecycle event and stamps its inline monotonic `progress_percent`
/// from `progress`.
fn observe_event_to_dto(
    progress: &mut ScanProgressTracker,
    value: contract::Event,
) -> ffi::ScanRunContractEvent {
    let progress_percent = progress.observe(&value);
    let mut event = event_to_dto(value);
    event.progress_percent = progress_percent;
    event
}

/// Maps every tagged lifecycle event; consumers ignore defaulted fields unrelated to the tag.
///
/// Display Content is rendered here, inline on the observer path, before the event reaches
/// C++. There is no later opportunity: the C++ observer receives a projected copy and never
/// holds the Rust event.
fn event_to_dto(value: contract::Event) -> ffi::ScanRunContractEvent {
    let display_lines = display_lines_to_dto(&render_event(&value));
    let rejection_display_lines = match &value {
        contract::Event::DiscoveryCompleted(discovery) => {
            display_lines_to_dto(&render_discovery_rejections(discovery))
        }
        _ => Vec::new(),
    };
    let mut event = tagged_event_to_dto(value);
    event.display_lines = display_lines;
    event.rejection_display_lines = rejection_display_lines;
    event
}

/// Fills the tag-selected fields of one lifecycle event, leaving the rest defaulted.
fn tagged_event_to_dto(value: contract::Event) -> ffi::ScanRunContractEvent {
    match value {
        contract::Event::DiscoveryCompleted(discovery) => {
            let mut event = empty_event_dto(ffi::ScanRunContractEventKind::DiscoveryCompleted);
            event.discovery = discovery_to_dto(discovery);
            event
        }
        contract::Event::EffectiveConcurrencySelected {
            effective_concurrency,
        } => {
            let mut event =
                empty_event_dto(ffi::ScanRunContractEventKind::EffectiveConcurrencySelected);
            event.effective_concurrency = effective_concurrency;
            event
        }
        contract::Event::LogQueued(log) => {
            log_event_to_dto(ffi::ScanRunContractEventKind::LogQueued, log)
        }
        contract::Event::LogStarted(log) => {
            log_event_to_dto(ffi::ScanRunContractEventKind::LogStarted, log)
        }
        contract::Event::LogPhase { log, phase } => {
            let mut event = log_event_to_dto(ffi::ScanRunContractEventKind::LogPhase, log);
            event.phase = map_phase(phase);
            event
        }
        contract::Event::LogFinished { log, disposition } => {
            let mut event = log_event_to_dto(ffi::ScanRunContractEventKind::LogFinished, log);
            event.disposition = map_log_disposition(disposition);
            event
        }
    }
}

fn empty_event_dto(kind: ffi::ScanRunContractEventKind) -> ffi::ScanRunContractEvent {
    ffi::ScanRunContractEvent {
        kind,
        discovery: empty_discovery_dto(),
        effective_concurrency: 0,
        discovery_index: 0,
        crash_log: String::new(),
        completed: 0,
        total: 0,
        phase: ffi::ScanRunContractProgressPhase::Setup,
        disposition: ffi::ScanRunContractLogDisposition::Succeeded,
        progress_percent: 0.0,
        // Filled by `event_to_dto` once the event has been rendered; the tag-filling
        // helpers below never populate them.
        display_lines: Vec::new(),
        rejection_display_lines: Vec::new(),
    }
}

/// Maps one run-scoped FCX setup issue into the final CXX contract shape.
fn fcx_issue_to_dto(issue: &CoreFcxConfigIssue) -> ffi::FcxIssueDto {
    ffi::FcxIssueDto {
        file_path: issue.file_path.clone(),
        section_or_empty: issue.section.clone().unwrap_or_default(),
        has_section: issue.section.is_some(),
        setting: issue.setting.clone(),
        current_value: issue.current_value.clone(),
        recommended_value: issue.recommended_value.clone(),
        description: issue.description.clone(),
        severity: issue.severity.as_str().to_string(),
    }
}

/// Supplies ignored nested defaults when Installed YAML Data is absent.
fn empty_installed_yaml_data_dto() -> ffi::ScanRunInstalledYamlDataRunDataDto {
    ffi::ScanRunInstalledYamlDataRunDataDto {
        main: empty_inspected_yaml_data_file_dto(ffi::ScanRunInstalledYamlDataRole::Main),
        game_file: empty_inspected_yaml_data_file_dto(ffi::ScanRunInstalledYamlDataRole::Game),
        local_ignore_state: ffi::ScanRunLocalIgnoreYamlDataState::Existing,
        local_ignore_identity: ffi::ScanRunYamlDataContentIdentityDto {
            sha256: String::new(),
            byte_len: 0,
        },
        diagnostics: Vec::new(),
        local_ignore_reset_available: false,
        has_local_ignore_reset: false,
        local_ignore_reset: empty_local_ignore_reset_run_data_dto(),
    }
}

fn empty_yaml_data_content_identity_dto() -> ffi::ScanRunYamlDataContentIdentityDto {
    ffi::ScanRunYamlDataContentIdentityDto {
        sha256: String::new(),
        byte_len: 0,
    }
}

fn empty_local_ignore_reset_run_data_dto() -> ffi::ScanRunLocalIgnoreResetRunDataDto {
    ffi::ScanRunLocalIgnoreResetRunDataDto {
        local_ignore_path: String::new(),
        backup_path: String::new(),
        malformed_identity: empty_yaml_data_content_identity_dto(),
        backup_identity: empty_yaml_data_content_identity_dto(),
        replacement_identity: empty_yaml_data_content_identity_dto(),
    }
}

/// Supplies ignored selected-file defaults beside an absent run-level projection.
fn empty_inspected_yaml_data_file_dto(
    role: ffi::ScanRunInstalledYamlDataRole,
) -> ffi::ScanRunInspectedYamlDataFileDto {
    ffi::ScanRunInspectedYamlDataFileDto {
        role,
        provenance: ffi::ScanRunInstalledYamlDataProvenance::Bundled,
        schema_version: String::new(),
        sha256: String::new(),
        byte_len: 0,
    }
}

/// Maps exact retained content identity into its scanner-local CXX DTO.
fn yaml_data_content_identity_to_dto(
    value: YamlDataContentIdentity,
) -> ffi::ScanRunYamlDataContentIdentityDto {
    ffi::ScanRunYamlDataContentIdentityDto {
        sha256: value.sha256_hex(),
        byte_len: value.byte_len(),
    }
}

/// Maps selected file metadata into its scanner-local CXX DTO.
fn inspected_yaml_data_file_to_dto(
    value: InspectedYamlDataFile,
) -> ffi::ScanRunInspectedYamlDataFileDto {
    ffi::ScanRunInspectedYamlDataFileDto {
        role: map_installed_yaml_data_role(value.role()),
        provenance: map_installed_yaml_data_provenance(value.provenance()),
        schema_version: value.schema_version().to_string(),
        sha256: value.identity().sha256_hex(),
        byte_len: value.identity().byte_len(),
    }
}

/// Maps one structured selection or generation diagnostic without dropping optional context.
fn installed_yaml_data_diagnostic_to_dto(
    value: contract::InstalledYamlDataRunDiagnostic,
) -> ffi::ScanRunInstalledYamlDataDiagnosticDto {
    let role = value.role();
    let candidate = value.candidate();
    let path = value.path();
    ffi::ScanRunInstalledYamlDataDiagnosticDto {
        has_role: role.is_some(),
        role: role
            .map(map_installed_yaml_data_role)
            .unwrap_or(ffi::ScanRunInstalledYamlDataRole::Main),
        has_candidate: candidate.is_some(),
        candidate: candidate
            .map(map_installed_yaml_data_provenance)
            .unwrap_or(ffi::ScanRunInstalledYamlDataProvenance::Bundled),
        has_path: path.is_some(),
        path: path
            .map(|path| path_to_string(path.to_path_buf()))
            .unwrap_or_default(),
        kind: map_installed_yaml_data_diagnostic_kind(value.kind()),
        message: value.message().to_string(),
    }
}

/// Maps the complete Installed YAML Data run projection into scanner-local DTOs.
fn installed_yaml_data_to_dto(
    value: contract::InstalledYamlDataRunData,
) -> ffi::ScanRunInstalledYamlDataRunDataDto {
    let (has_local_ignore_reset, local_ignore_reset) = value
        .local_ignore_reset
        .map(|reset| (true, local_ignore_reset_run_data_to_dto(reset)))
        .unwrap_or_else(|| (false, empty_local_ignore_reset_run_data_dto()));
    ffi::ScanRunInstalledYamlDataRunDataDto {
        main: inspected_yaml_data_file_to_dto(value.main),
        game_file: inspected_yaml_data_file_to_dto(value.game_file),
        local_ignore_state: map_local_ignore_yaml_data_state(value.local_ignore_state),
        local_ignore_identity: yaml_data_content_identity_to_dto(value.local_ignore_identity),
        diagnostics: value
            .diagnostics
            .into_iter()
            .map(installed_yaml_data_diagnostic_to_dto)
            .collect(),
        local_ignore_reset_available: value.local_ignore_reset_available,
        has_local_ignore_reset,
        local_ignore_reset,
    }
}

fn local_ignore_reset_run_data_to_dto(
    value: contract::LocalIgnoreResetRunData,
) -> ffi::ScanRunLocalIgnoreResetRunDataDto {
    ffi::ScanRunLocalIgnoreResetRunDataDto {
        local_ignore_path: path_to_string(value.local_ignore_path),
        backup_path: path_to_string(value.backup_path),
        malformed_identity: yaml_data_content_identity_to_dto(value.malformed_identity),
        backup_identity: yaml_data_content_identity_to_dto(value.backup_identity),
        replacement_identity: yaml_data_content_identity_to_dto(value.replacement_identity),
    }
}

/// Maps every Installed YAML Data file role into the scanner-local CXX inventory.
fn map_installed_yaml_data_role(value: InstalledYamlDataRole) -> ffi::ScanRunInstalledYamlDataRole {
    match value {
        InstalledYamlDataRole::Main => ffi::ScanRunInstalledYamlDataRole::Main,
        InstalledYamlDataRole::Game => ffi::ScanRunInstalledYamlDataRole::Game,
    }
}

/// Maps every selected-file provenance into the scanner-local CXX inventory.
fn map_installed_yaml_data_provenance(
    value: InstalledYamlDataProvenance,
) -> ffi::ScanRunInstalledYamlDataProvenance {
    match value {
        InstalledYamlDataProvenance::Updated => ffi::ScanRunInstalledYamlDataProvenance::Updated,
        InstalledYamlDataProvenance::Previous => ffi::ScanRunInstalledYamlDataProvenance::Previous,
        InstalledYamlDataProvenance::Bundled => ffi::ScanRunInstalledYamlDataProvenance::Bundled,
    }
}

/// Maps every Local Ignore snapshot state into the scanner-local CXX inventory.
fn map_local_ignore_yaml_data_state(
    value: contract::LocalIgnoreRunState,
) -> ffi::ScanRunLocalIgnoreYamlDataState {
    match value {
        contract::LocalIgnoreRunState::Existing => ffi::ScanRunLocalIgnoreYamlDataState::Existing,
        contract::LocalIgnoreRunState::Generated => ffi::ScanRunLocalIgnoreYamlDataState::Generated,
        contract::LocalIgnoreRunState::RecoveryRequired => {
            ffi::ScanRunLocalIgnoreYamlDataState::RecoveryRequired
        }
        contract::LocalIgnoreRunState::ProceedWithoutIgnore => {
            ffi::ScanRunLocalIgnoreYamlDataState::ProceedWithoutIgnore
        }
        contract::LocalIgnoreRunState::ResetToDefault => {
            ffi::ScanRunLocalIgnoreYamlDataState::ResetToDefault
        }
    }
}

/// Maps the CXX observer failure policy onto the core policy, rejecting CXX's
/// non-exhaustive out-of-range sentinel before anything runs.
fn map_observer_failure_policy(
    value: ffi::ScanRunObserverFailurePolicy,
) -> Result<contract::ObserverFailurePolicy, String> {
    match value {
        ffi::ScanRunObserverFailurePolicy::ContinueRun => {
            Ok(contract::ObserverFailurePolicy::ContinueRun)
        }
        ffi::ScanRunObserverFailurePolicy::CancelRun => {
            Ok(contract::ObserverFailurePolicy::CancelRun)
        }
        _ => Err(format!(
            "unsupported ScanRunObserverFailurePolicy discriminant: {}",
            value.repr
        )),
    }
}

/// Maps the explicit CXX recovery choice into the Rust-owned recovery decision a settle
/// applies, rejecting CXX's non-exhaustive out-of-range sentinel.
fn map_local_ignore_recovery_decision(
    value: ffi::ScanRunLocalIgnoreRecoveryDecision,
) -> Result<contract::LocalIgnoreRecoveryDecision, String> {
    match value {
        ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore => {
            Ok(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore)
        }
        ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault => {
            Ok(contract::LocalIgnoreRecoveryDecision::ResetToDefault)
        }
        _ => Err(format!(
            "unsupported ScanRunLocalIgnoreRecoveryDecision discriminant: {}",
            value.repr
        )),
    }
}

/// Maps every Installed YAML Data diagnostic kind into the scanner-local CXX inventory.
fn map_installed_yaml_data_diagnostic_kind(
    value: contract::InstalledYamlDataRunDiagnosticKind,
) -> ffi::ScanRunInstalledYamlDataDiagnosticKind {
    use contract::InstalledYamlDataRunDiagnosticKind as Kind;
    match value {
        Kind::CacheUnavailable => ffi::ScanRunInstalledYamlDataDiagnosticKind::CacheUnavailable,
        Kind::Missing => ffi::ScanRunInstalledYamlDataDiagnosticKind::Missing,
        Kind::Read => ffi::ScanRunInstalledYamlDataDiagnosticKind::Read,
        Kind::InvalidUtf8 => ffi::ScanRunInstalledYamlDataDiagnosticKind::InvalidUtf8,
        Kind::Parse => ffi::ScanRunInstalledYamlDataDiagnosticKind::Parse,
        Kind::InvalidSchema => ffi::ScanRunInstalledYamlDataDiagnosticKind::InvalidSchema,
        Kind::IncompatibleSchema => ffi::ScanRunInstalledYamlDataDiagnosticKind::IncompatibleSchema,
        Kind::InvalidRoleData => ffi::ScanRunInstalledYamlDataDiagnosticKind::InvalidRoleData,
        Kind::LocalIgnoreGenerated => {
            ffi::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreGenerated
        }
        Kind::LocalIgnoreReset => ffi::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreReset,
    }
}

fn map_resume_error_kind(value: contract::ResumeErrorKind) -> ffi::ScanRunContractResumeErrorKind {
    match value {
        contract::ResumeErrorKind::ContinuationConsumed => {
            ffi::ScanRunContractResumeErrorKind::ContinuationConsumed
        }
        contract::ResumeErrorKind::LocalIgnoreResetConflict => {
            ffi::ScanRunContractResumeErrorKind::LocalIgnoreResetConflict
        }
        contract::ResumeErrorKind::LocalIgnoreResetBackupFailure => {
            ffi::ScanRunContractResumeErrorKind::LocalIgnoreResetBackupFailure
        }
        contract::ResumeErrorKind::LocalIgnoreResetReplacementFailure => {
            ffi::ScanRunContractResumeErrorKind::LocalIgnoreResetReplacementFailure
        }
        contract::ResumeErrorKind::LocalIgnoreResetDurabilityUnknown => {
            ffi::ScanRunContractResumeErrorKind::LocalIgnoreResetDurabilityUnknown
        }
        contract::ResumeErrorKind::Infrastructure => {
            unreachable!("infrastructure resume errors use the infrastructure envelope")
        }
    }
}

fn map_reset_failure_stage(
    value: contract::LocalIgnoreResetFailureStage,
) -> ffi::ScanRunLocalIgnoreResetFailureStage {
    match value {
        contract::LocalIgnoreResetFailureStage::Create => {
            ffi::ScanRunLocalIgnoreResetFailureStage::Create
        }
        contract::LocalIgnoreResetFailureStage::Write => {
            ffi::ScanRunLocalIgnoreResetFailureStage::Write
        }
        contract::LocalIgnoreResetFailureStage::Flush => {
            ffi::ScanRunLocalIgnoreResetFailureStage::Flush
        }
        contract::LocalIgnoreResetFailureStage::Sync => {
            ffi::ScanRunLocalIgnoreResetFailureStage::Sync
        }
        contract::LocalIgnoreResetFailureStage::Publish => {
            ffi::ScanRunLocalIgnoreResetFailureStage::Publish
        }
    }
}

fn log_event_to_dto(
    kind: ffi::ScanRunContractEventKind,
    log: contract::LogEvent,
) -> ffi::ScanRunContractEvent {
    let mut event = empty_event_dto(kind);
    event.discovery_index = log.discovery_index;
    event.crash_log = path_to_string(log.crash_log);
    event.completed = log.completed;
    event.total = log.total;
    event
}

/// Converts the scanner-local CXX game enum to the shared core identity.
pub(super) fn scan_run_game_id_to_core(value: ffi::ScanRunGameId) -> Result<GameId, String> {
    match value {
        ffi::ScanRunGameId::Fallout4 => Ok(GameId::Fallout4),
        ffi::ScanRunGameId::Fallout4VR => Ok(GameId::Fallout4VR),
        ffi::ScanRunGameId::Skyrim => Ok(GameId::Skyrim),
        ffi::ScanRunGameId::Starfield => Ok(GameId::Starfield),
        // CXX shared enums can carry an unknown discriminant. Reject it instead
        // of conflating it with a real game whose support can change over time.
        _ => Err(format!(
            "unsupported ScanRunGameId discriminant: {}",
            value.repr
        )),
    }
}

pub(super) fn required_path(raw: &str, field: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        Err(format!("{field} must not be empty"))
    } else {
        Ok(PathBuf::from(trimmed))
    }
}

// Keep the repository's required sibling-test declaration intact under rustfmt.
#[rustfmt::skip]
#[cfg(test)] #[path = "contract_tests.rs"] mod tests;
