//! Final language-neutral Crash Log Scan Run contract.
//!
//! [`execute`] starts the only public execution flow for a complete Crash Log
//! Scan Run. A run paused on Local Ignore recovery offers a [`PendingRecovery`]
//! through [`RunResult::take_pending_recovery`], and [`PendingRecovery::settle`]
//! completes the retained work once, returning a [`SettledRunResult`] that has
//! no continuation. Settling is the only way to answer a paused run: there is
//! no separate resume or abandon entry point and no public continuation
//! (ADR-0009). Discovery, setup, scheduling, durable finalization, cancellation, events,
//! results, and typed infrastructure failures cross this boundary.

#[cfg(test)]
#[path = "contract_tests.rs"]
mod tests;

use super::engine::{self, CrashLogScanRunContinuation};
use classic_file_io_core::FileHashScope;
use classic_shared_core::yaml::YamlFileCacheScope;
use classic_version_registry_core::VersionRegistryScope;
use std::fmt;

#[cfg(test)]
use super::test_support::ScanRunTestHooks;

pub use super::types::*;

/// A Crash Log Scan Run paused on a malformed Local Ignore, waiting to be settled exactly once.
///
/// Taken from a [`RunResult`] with [`RunResult::take_pending_recovery`]. It bundles the run's
/// single-use, crate-private continuation, the run's own [`Cancellation`] control, and the
/// typed recovery facts a prompt is rendered from. It exists only for a run that paused, so a
/// recovery status without a continuation to answer it cannot be represented here.
///
/// The recovery prompt itself is not here. It is Display Content, which the
/// `classic-scan-presentation` crate owns, and this crate must never depend on that one; that
/// crate bundles this value with its rendered prompt for every adapter.
///
/// [`Self::settle`] borrows rather than consumes, so an adapter can share one pending recovery
/// across threads and a replay still reports the typed [`ResumeError::ContinuationConsumed`]
/// rather than becoming impossible to express on a binding surface.
pub struct PendingRecovery {
    continuation: CrashLogScanRunContinuation,
    installed_yaml_data: InstalledYamlDataRunData,
    retained_log_count: usize,
}

impl fmt::Debug for PendingRecovery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PendingRecovery")
            .field("continuation", &self.continuation)
            .field("retained_log_count", &self.retained_log_count)
            .field("cancellation_requested", &self.cancellation_requested())
            .finish_non_exhaustive()
    }
}

impl PendingRecovery {
    /// Returns whether cancellation of the paused run was already requested.
    ///
    /// Read live from the run's own control, so a cancellation requested on the handle the
    /// caller gave [`execute`] — before or after the run paused — is visible here. When this is
    /// `true` a frontend must not prompt: every settlement now finishes cancelled after discovery
    /// with no filesystem work, so the honest move is to settle with no decision.
    #[must_use]
    pub fn cancellation_requested(&self) -> bool {
        self.continuation.cancellation().is_cancelled()
    }

    /// Returns the paused run's own cancellation control.
    ///
    /// The same control the caller passed to [`execute`]. An adapter whose observer can fail
    /// needs it to request safe cancellation of the settled run.
    #[must_use]
    pub const fn cancellation(&self) -> &Cancellation {
        self.continuation.cancellation()
    }

    /// Returns the Installed YAML Data facts the recovery prompt is rendered from.
    ///
    /// Its `local_ignore_reset_available` decides whether Reset To Default can be offered.
    #[must_use]
    pub const fn installed_yaml_data(&self) -> &InstalledYamlDataRunData {
        &self.installed_yaml_data
    }

    /// Returns the number of discovered Crash Logs retained for this paused run.
    #[must_use]
    pub const fn retained_log_count(&self) -> usize {
        self.retained_log_count
    }

    /// Settles the paused run once, with a Local Ignore Recovery Decision or with none.
    ///
    /// `Some(decision)` resumes the same discovered Crash Logs without rediscovery, with Reset To
    /// Default still one non-interruptible transaction. `None` abandons the run: it cancels the run's own control,
    /// then finishes as cancelled after discovery with no filesystem work. That is the one
    /// abandonment operation, not a third decision. If cancellation was already requested,
    /// either form finishes cancelled after discovery.
    ///
    /// The result is a [`SettledRunResult`], which has no continuation, so a settled run can
    /// never ask for a second recovery.
    ///
    /// `observer_failure_policy` decides whether a failed observer delivery cancels the settled
    /// run, exactly as it does for [`execute`]; the result reports the first failed delivery
    /// either way.
    ///
    /// # Errors
    ///
    /// Returns [`ResumeError::ContinuationConsumed`] when this pending recovery was already
    /// settled, sequentially or concurrently; a typed Local Ignore reset conflict or failure for
    /// Reset To Default; or [`ResumeError::Infrastructure`] when the resumed run cannot produce a
    /// terminal result.
    pub async fn settle(
        &self,
        decision: Option<LocalIgnoreRecoveryDecision>,
        observer: Option<&mut dyn Observer>,
        observer_failure_policy: ObserverFailurePolicy,
    ) -> Result<SettledRunResult, ResumeError> {
        match decision {
            Some(decision) => {
                self.continuation
                    .resume(decision, observer, observer_failure_policy)
                    .await
            }
            None => self.continuation.abandon(observer).await,
        }
    }
}

/// Terminal result of the final Crash Log Scan Run operation.
///
/// A run paused on Local Ignore recovery retains its continuation privately; the only way to
/// reach it is [`Self::take_pending_recovery`]. There is no public continuation field, so no
/// adapter can claim the continuation outside [`PendingRecovery::settle`] (ADR-0009).
///
/// ```compile_fail
/// # use classic_scanlog_core::scan_run::contract::RunResult;
/// # let result: RunResult = unimplemented!();
/// let _ = result.continuation;
/// ```
///
/// Values outside this crate are built from a [`SettledRunResult`], which converts losslessly
/// and never carries a continuation.
#[derive(Debug)]
pub struct RunResult {
    /// Expected lifecycle status for the run as a whole.
    pub status: RunStatus,
    /// Completed discovery data, absent only when discovery did not complete.
    pub discovery: Option<CrashLogScanDiscoveryResult>,
    /// FCX setup data when FCX Mode was enabled.
    pub setup: Option<CrashLogScanSetupResult>,
    /// Installed YAML Data selected after discovery, absent when intake was not reached.
    pub installed_yaml_data: Option<InstalledYamlDataRunData>,
    /// Rust-selected concurrency, once scheduling was reached.
    pub effective_concurrency: Option<usize>,
    /// Optional concise run-level message.
    pub message: Option<String>,
    /// Total discovered Crash Logs.
    pub total: usize,
    /// Number of successful Crash Logs.
    pub succeeded: usize,
    /// Number of failed Crash Logs.
    pub failed: usize,
    /// Number of Unsolved Crash Logs: no stack trace, so no analysis and no Autoscan Report.
    pub unsolved: usize,
    /// Number of discovered Crash Logs cancelled before start.
    pub cancelled: usize,
    /// Per-log results in discovery order.
    pub logs: Vec<LogResult>,
    /// First observer delivery failure of this run, if any; reported under every policy.
    pub observer_delivery_failure: Option<ObserverDeliveryFailure>,
    /// Opaque one-shot continuation present only for Local Ignore Recovery Required.
    ///
    /// Private on purpose; [`Self::take_pending_recovery`] is the one way out.
    continuation: Option<CrashLogScanRunContinuation>,
}

impl RunResult {
    fn from_execution(
        settled: SettledRunResult,
        continuation: Option<CrashLogScanRunContinuation>,
    ) -> Self {
        let SettledRunResult {
            status,
            discovery,
            setup,
            installed_yaml_data,
            effective_concurrency,
            message,
            total,
            succeeded,
            failed,
            unsolved,
            cancelled,
            logs,
            observer_delivery_failure,
        } = settled;
        Self {
            status,
            discovery,
            setup,
            installed_yaml_data,
            continuation,
            effective_concurrency,
            message,
            total,
            succeeded,
            failed,
            unsolved,
            cancelled,
            logs,
            observer_delivery_failure,
        }
    }

    /// Takes the pending recovery a paused run offers, leaving none behind.
    ///
    /// Returns `Some` exactly when this result retains a continuation, which only a run paused
    /// on Local Ignore recovery does. The rest of the result stays readable, so an adapter can
    /// still render the paused run after taking its pending recovery. Taking it twice returns
    /// `None` the second time.
    pub fn take_pending_recovery(&mut self) -> Option<PendingRecovery> {
        // Facts first, so a result that somehow lacks them keeps its continuation rather than
        // losing it to a half-built pending recovery.
        let installed_yaml_data = self
            .continuation
            .as_ref()
            .and(self.installed_yaml_data.clone())?;
        let retained_log_count = self
            .discovery
            .as_ref()
            .map_or(self.total, |discovery| discovery.accepted_logs.len());
        let continuation = self.continuation.take()?;
        Some(PendingRecovery {
            continuation,
            installed_yaml_data,
            retained_log_count,
        })
    }
}

/// Widens a settled result back into the run result shape, with no continuation.
///
/// For adapters whose result projection, Display Content rendering, and DTOs are written once
/// against [`RunResult`]: the settled value converts losslessly, and the continuation slot is
/// always `None`.
impl From<SettledRunResult> for RunResult {
    fn from(value: SettledRunResult) -> Self {
        Self::from_execution(value, None)
    }
}

/// Executes one Standard or Targeted Crash Log Scan Run.
///
/// Cancellation and observation are deliberately separate from [`Request`].
/// Passing `None` for `observer` cannot change scheduling or result semantics.
/// The operation is async and relies on its caller to enter CLASSIC's shared
/// Tokio runtime; it never creates or owns a runtime.
///
/// `observer_failure_policy` decides whether a failed observer delivery
/// cancels the run; the result (or error) reports the first failed delivery
/// either way. A delivery failure before the run pauses for Local Ignore
/// recovery abandons that recovery, so such a run finishes cancelled after
/// discovery with no pending recovery and no filesystem work.
///
/// # Errors
///
/// Returns a typed [`InfrastructureError`] when the run cannot produce a
/// meaningful terminal result. Expected lifecycle states remain in [`RunResult`].
pub async fn execute(
    request: Request,
    cancellation: &Cancellation,
    observer: Option<&mut dyn Observer>,
    observer_failure_policy: ObserverFailurePolicy,
) -> Result<RunResult, InfrastructureError> {
    execute_in_version_registry_scope(
        request,
        VersionRegistryScope::default_scope(),
        cancellation,
        observer,
        observer_failure_policy,
    )
    .await
}

/// Executes one Crash Log Scan Run like [`execute`], reading Version Registry
/// metadata only from `version_registry`.
///
/// Every registry-backed stage of the run reads that scope: Standard XSE
/// Folder discovery, FCX setup, Installed YAML Data metadata, analysis
/// configuration, and per-log analysis. A pending recovery returned for Local
/// Ignore recovery keeps the scope, so [`PendingRecovery::settle`] reads it
/// too. No other snapshot, including the process default, is read.
/// This lets a binding facade keep its own snapshot. FCX setup still hashes
/// through the process default [`FileHashScope`], and Standard discovery reads
/// the Game Local document through the process default [`YamlFileCacheScope`];
/// use [`execute_in_scopes`] to choose those scopes as well.
///
/// # Errors
///
/// Same as [`execute`].
pub async fn execute_in_version_registry_scope(
    request: Request,
    version_registry: VersionRegistryScope,
    cancellation: &Cancellation,
    observer: Option<&mut dyn Observer>,
    observer_failure_policy: ObserverFailurePolicy,
) -> Result<RunResult, InfrastructureError> {
    execute_in_scopes(
        request,
        version_registry,
        FileHashScope::default_scope(),
        YamlFileCacheScope::default_scope(),
        cancellation,
        observer,
        observer_failure_policy,
    )
    .await
}

/// Executes one Crash Log Scan Run like [`execute_in_version_registry_scope`],
/// and also hashes only through `file_hash` and reads the Game Local document
/// only through `yaml_file_cache`.
///
/// The FCX Game Setup Intake step hashes the game executable and XSE scripts
/// with [`GameSetupIntake::run_in_scopes`](classic_scangame_core::GameSetupIntake::run_in_scopes),
/// so its cache entries and hit/miss counters land only in `file_hash`. A
/// continuation returned for Local Ignore recovery keeps every scope.
/// Standard discovery reads `CLASSIC <game> Local.yaml` (to derive the XSE
/// Folder) through `yaml_file_cache`, so its path/mtime cache entries and
/// hit/miss counters land only there and no other facade's YAML cache clear
/// can evict them. All handles are opaque and chosen by the caller (a
/// binding facade selects its own at facade entry); unscoped callers use
/// [`execute`], which passes the process defaults.
///
/// # Errors
///
/// Same as [`execute`].
pub async fn execute_in_scopes(
    request: Request,
    version_registry: VersionRegistryScope,
    file_hash: FileHashScope,
    yaml_file_cache: YamlFileCacheScope,
    cancellation: &Cancellation,
    observer: Option<&mut dyn Observer>,
    observer_failure_policy: ObserverFailurePolicy,
) -> Result<RunResult, InfrastructureError> {
    let (settled, continuation) = engine::execute_inner(
        request,
        version_registry,
        file_hash,
        yaml_file_cache,
        cancellation,
        observer,
        observer_failure_policy,
        #[cfg(test)]
        ScanRunTestHooks::default(),
    )
    .await?;
    Ok(RunResult::from_execution(settled, continuation))
}

#[cfg(test)]
/// Executes through the public contract with request-scoped deterministic test controls.
pub(crate) async fn execute_with_test_hooks(
    request: Request,
    cancellation: &Cancellation,
    observer: Option<&mut dyn Observer>,
    test_hooks: ScanRunTestHooks,
    observer_failure_policy: ObserverFailurePolicy,
) -> Result<RunResult, InfrastructureError> {
    let (settled, continuation) = engine::execute_inner(
        request,
        VersionRegistryScope::default_scope(),
        FileHashScope::default_scope(),
        YamlFileCacheScope::default_scope(),
        cancellation,
        observer,
        observer_failure_policy,
        test_hooks,
    )
    .await?;
    Ok(RunResult::from_execution(settled, continuation))
}
