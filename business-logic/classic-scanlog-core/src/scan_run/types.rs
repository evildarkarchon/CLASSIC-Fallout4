//! Public data types, Vocabulary enums, cancellation, observation, and error
//! shapes for the Crash Log Scan Run contract.
//!
//! This module is the private leaf of the `scan_run` DAG: it has zero
//! dependencies on `intake`, `engine`, or `contract`. Both `engine` and
//! `contract` consume these types directly without shadow structs or
//! translation glue.

use crate::ConfigIssue;
use crate::log_collection::RejectedInput;
use classic_config_core::{
    InspectedYamlDataFile, InstalledYamlDataSnapshot, LocalIgnoreRecoveryPlan,
    LocalIgnoreResetConflict, LocalIgnoreResetError, LocalIgnoreResetResult,
    LocalIgnoreYamlDataState, YamlDataContentIdentity,
};
use classic_shared_core::GameId;
use classic_vocabulary::Vocabulary;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Stable publication stages exposed by reset operational failures.
pub use classic_config_core::LocalIgnoreResetPublicationStage as LocalIgnoreResetFailureStage;

/// Stable diagnostic categories emitted by valid-or-generated scan-run intake.
pub use classic_config_core::InstalledYamlDataDiagnosticKind as InstalledYamlDataRunDiagnosticKind;

/// Structured attribution for one scan-run selection, fallback, or generation event.
pub use classic_config_core::InstalledYamlDataDiagnostic as InstalledYamlDataRunDiagnostic;

/// Typed Game Setup Intake and FCX configuration-issue Vocabulary enums owned by
/// `classic-scangame-core` and exposed directly on [`CrashLogScanSetupResult`].
pub use classic_scangame_core::{
    GameSetupCheckKind, GameSetupCheckState, GameSetupIntakeStatus, GameSetupPathUpdateKind,
    GameSetupRequiredAction, IssueSeverity,
};

/// Typed User Settings facts supplied by a Crash Log Scan adapter.
///
/// Crash Log Scan Intake consumes these values but never opens or persists User
/// Settings. Callers retain ownership of settings discovery, diagnostics, and
/// accepted updates.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CrashLogScanFacts {
    /// Additional FormID database paths configured for the selected game.
    ///
    /// Relative paths are resolved under `yaml_dir_data` before intake appends
    /// them after the main and compatibility databases and removes duplicates.
    pub formid_database_paths: Vec<PathBuf>,
    /// Configured absolute Unsolved Logs Destination, when present.
    pub unsolved_logs_destination: Option<PathBuf>,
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

/// Coarse-grained scan progress phases emitted at orchestration boundaries.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ScanProgressPhase {
    /// File read and initial setup work.
    Setup,
    /// Log parsing and shared context construction.
    Parse,
    /// Analyzer execution over prepared shared data.
    Analyze,
    /// Report composition and result finalization.
    Finalize,
}

impl Vocabulary for ScanProgressPhase {
    const VARIANTS: &'static [Self] = &[Self::Setup, Self::Parse, Self::Analyze, Self::Finalize];

    /// These tokens are frozen. This type never had a token method of its own —
    /// the Python and Node surfaces each wrote the same four strings out by hand,
    /// and the C++ bridge maps to a mirrored enum — so these are the spellings
    /// both string surfaces already published (before ADR-0010 retired them)
    /// rather than new identifiers.
    fn as_str(self) -> &'static str {
        match self {
            Self::Setup => "setup",
            Self::Parse => "parse",
            Self::Analyze => "analyze",
            Self::Finalize => "finalize",
        }
    }

    /// The present participle, because the only place a phase is ever shown is a
    /// progress line describing work in flight. This settles the widest wording
    /// divergence of the four enums adopted here: the TUI renders `Preparing`,
    /// `Parsing`, `Analyzing`, `Finalizing`, while the Qt GUI renders `setup`,
    /// `parse`, `analysis`, `finalization` — verb stems for the first two and
    /// nouns for the last two. The participle wins because it is the only form
    /// that reads grammatically in the sentence both frontends build around it:
    /// `Parsing crash.log`, not `parse crash.log` or `analysis crash.log`.
    ///
    /// Lower case, like every other label in this workspace that contains no
    /// glossary domain term. The TUI already upper-cases a sentence-initial label
    /// at the point of use, which is where that capitalization rule belongs; it
    /// does the same for a per-log disposition.
    ///
    /// `Setup` is the one label that is more than a respelling of its token: the
    /// phase covers reading the file and preparing shared context, and `preparing`
    /// also keeps it from reading as the unrelated FCX Mode setup validation that
    /// `CrashLogScanRunStatus::SetupFailed` names.
    fn label(self) -> &'static str {
        match self {
            Self::Setup => "preparing",
            Self::Parse => "parsing",
            Self::Analyze => "analyzing",
            Self::Finalize => "finalizing",
        }
    }
}

/// Stable lifecycle status used by `RunResult` and [`SettledRunResult`].
pub use CrashLogScanRunStatus as RunStatus;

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
    /// Top-level setup status.
    pub status: GameSetupIntakeStatus,
    /// Typed setup checks.
    pub checks: Vec<CrashLogScanSetupCheck>,
    /// Proposed path updates that callers may persist.
    pub path_updates: Vec<CrashLogScanSetupPathUpdate>,
    /// Read-only FCX configuration issues detected from game files.
    pub configuration_issues: Vec<ConfigIssue>,
    /// User actions required before setup can complete.
    pub actions: Vec<GameSetupRequiredAction>,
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
    /// Typed check kind.
    pub kind: GameSetupCheckKind,
    /// Typed check state.
    pub state: GameSetupCheckState,
    /// Short human-readable summary.
    pub message: String,
    /// Optional detail lines.
    pub details: Vec<String>,
}

/// Proposed setup path update.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrashLogScanSetupPathUpdate {
    /// Typed proposed path kind.
    pub kind: GameSetupPathUpdateKind,
    /// Proposed path value.
    pub path: PathBuf,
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

/// Analysis flags that are valid with or without FCX Mode.
///
/// FCX Mode is deliberately absent. Callers select it only through the
/// `*_with_fcx` request constructors, which require setup context.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Options {
    /// Whether FormID values should be looked up through configured databases.
    pub show_formid_values: bool,
    /// Whether simplify-log removal is enabled during preprocessing.
    pub simplify_logs: bool,
}

impl Options {
    /// Creates analysis options that cannot independently enable FCX Mode.
    #[must_use]
    pub const fn new(show_formid_values: bool, simplify_logs: bool) -> Self {
        Self {
            show_formid_values,
            simplify_logs,
        }
    }
}

/// Configuration shared by Standard and Targeted Crash Log Scan Runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Configuration {
    /// Root of the CLASSIC installation whose Installed YAML Data should be selected.
    pub installation_root: PathBuf,
    /// Supported game identifier.
    pub game: GameId,
    /// Selected game-version mode.
    pub game_version: String,
    /// Analysis flags that do not encode FCX state.
    pub options: Options,
    /// Typed User Settings facts projected by the caller.
    pub scan_facts: CrashLogScanFacts,
    /// Optional explicit concurrency limit. `None` selects adaptively.
    pub max_concurrent: Option<usize>,
}

#[derive(Clone, Debug)]
pub(super) enum SetupMode {
    Disabled,
    Fcx(CrashLogScanSetupContext),
}

impl SetupMode {
    pub(super) const fn enabled(&self) -> bool {
        matches!(self, Self::Fcx(_))
    }

    pub(super) const fn context(&self) -> Option<&CrashLogScanSetupContext> {
        match self {
            Self::Disabled => None,
            Self::Fcx(context) => Some(context),
        }
    }

    pub(super) fn into_context(self) -> Option<CrashLogScanSetupContext> {
        match self {
            Self::Disabled => None,
            Self::Fcx(context) => Some(context),
        }
    }
}

/// Standard Crash Log Scan Run request data.
#[derive(Clone, Debug)]
pub struct StandardRequest {
    pub(super) configuration: Configuration,
    pub(super) source: StandardCrashLogScanSource,
    pub(super) setup: SetupMode,
    pub(super) unsolved_logs: StandardUnsolvedLogsIntent,
}

impl StandardRequest {
    /// Returns the shared run configuration.
    #[must_use]
    pub const fn configuration(&self) -> &Configuration {
        &self.configuration
    }

    /// Returns the Standard discovery source.
    #[must_use]
    pub const fn source(&self) -> &StandardCrashLogScanSource {
        &self.source
    }

    /// Returns whether this request enables FCX Mode.
    #[must_use]
    pub const fn fcx_enabled(&self) -> bool {
        self.setup.enabled()
    }

    /// Returns the setup context required by an FCX request.
    #[must_use]
    pub const fn setup_context(&self) -> Option<&CrashLogScanSetupContext> {
        self.setup.context()
    }

    /// Returns the Standard-only Unsolved Logs intent.
    #[must_use]
    pub const fn unsolved_logs(&self) -> &StandardUnsolvedLogsIntent {
        &self.unsolved_logs
    }
}

/// Targeted Crash Log Scan Run request data.
///
/// This type has no Unsolved Logs field, so relocation cannot be expressed for
/// a Targeted run.
#[derive(Clone, Debug)]
pub struct TargetedRequest {
    pub(super) configuration: Configuration,
    pub(super) source: TargetedCrashLogScanSource,
    pub(super) setup: SetupMode,
}

impl TargetedRequest {
    /// Returns the shared run configuration.
    #[must_use]
    pub const fn configuration(&self) -> &Configuration {
        &self.configuration
    }

    /// Returns the Targeted discovery source.
    #[must_use]
    pub const fn source(&self) -> &TargetedCrashLogScanSource {
        &self.source
    }

    /// Returns whether this request enables FCX Mode.
    #[must_use]
    pub const fn fcx_enabled(&self) -> bool {
        self.setup.enabled()
    }

    /// Returns the setup context required by an FCX request.
    #[must_use]
    pub const fn setup_context(&self) -> Option<&CrashLogScanSetupContext> {
        self.setup.context()
    }
}

/// Tagged request accepted by the final Crash Log Scan Run operation.
///
/// The constructor signatures are the construction policy. A Targeted request
/// has no movement argument, and every FCX constructor requires
/// [`CrashLogScanSetupContext`].
///
/// ```compile_fail
/// # use classic_scanlog_core::scan_run::contract::{Configuration, Request};
/// # use classic_scanlog_core::{StandardUnsolvedLogsIntent, TargetedCrashLogScanSource};
/// # let configuration: Configuration = unimplemented!();
/// # let source: TargetedCrashLogScanSource = unimplemented!();
/// Request::targeted(
///     configuration,
///     source,
///     StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault,
/// );
/// ```
///
/// ```compile_fail
/// # use classic_scanlog_core::scan_run::contract::{Configuration, Request};
/// # use classic_scanlog_core::{StandardCrashLogScanSource, StandardUnsolvedLogsIntent};
/// # let configuration: Configuration = unimplemented!();
/// # let source: StandardCrashLogScanSource = unimplemented!();
/// Request::standard_with_fcx(
///     configuration,
///     source,
///     StandardUnsolvedLogsIntent::LeaveInPlace,
/// );
/// ```
///
/// ```compile_fail
/// # use classic_scanlog_core::scan_run::contract::{Configuration, Request};
/// # use classic_scanlog_core::TargetedCrashLogScanSource;
/// # let configuration: Configuration = unimplemented!();
/// # let source: TargetedCrashLogScanSource = unimplemented!();
/// Request::targeted_with_fcx(configuration, source);
/// ```
///
/// ```compile_fail
/// # use classic_scanlog_core::scan_run::contract::{Configuration, Request};
/// # use classic_scanlog_core::{CrashLogScanSetupContext, StandardUnsolvedLogsIntent, TargetedCrashLogScanSource};
/// # let configuration: Configuration = unimplemented!();
/// # let source: TargetedCrashLogScanSource = unimplemented!();
/// # let setup_context: CrashLogScanSetupContext = unimplemented!();
/// Request::targeted_with_fcx(
///     configuration,
///     source,
///     setup_context,
///     StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault,
/// );
/// ```
#[derive(Clone, Debug)]
pub enum Request {
    /// Standard discovery with Standard-only Unsolved Logs policy.
    Standard(StandardRequest),
    /// Explicit Targeted discovery without any relocation capability.
    Targeted(TargetedRequest),
}

impl Request {
    /// Creates a Standard request with FCX Mode disabled.
    #[must_use]
    pub fn standard(
        configuration: Configuration,
        source: StandardCrashLogScanSource,
        unsolved_logs: StandardUnsolvedLogsIntent,
    ) -> Self {
        Self::Standard(StandardRequest {
            configuration,
            source,
            setup: SetupMode::Disabled,
            unsolved_logs,
        })
    }

    /// Creates a Standard request with FCX Mode and its required setup context.
    #[must_use]
    pub fn standard_with_fcx(
        configuration: Configuration,
        source: StandardCrashLogScanSource,
        unsolved_logs: StandardUnsolvedLogsIntent,
        setup_context: CrashLogScanSetupContext,
    ) -> Self {
        Self::Standard(StandardRequest {
            configuration,
            source,
            setup: SetupMode::Fcx(setup_context),
            unsolved_logs,
        })
    }

    /// Creates a Targeted request with FCX Mode disabled.
    #[must_use]
    pub fn targeted(configuration: Configuration, source: TargetedCrashLogScanSource) -> Self {
        Self::Targeted(TargetedRequest {
            configuration,
            source,
            setup: SetupMode::Disabled,
        })
    }

    /// Creates a Targeted request with FCX Mode and its required setup context.
    #[must_use]
    pub fn targeted_with_fcx(
        configuration: Configuration,
        source: TargetedCrashLogScanSource,
        setup_context: CrashLogScanSetupContext,
    ) -> Self {
        Self::Targeted(TargetedRequest {
            configuration,
            source,
            setup: SetupMode::Fcx(setup_context),
        })
    }

    /// Returns the shared configuration regardless of the request tag.
    #[must_use]
    pub const fn configuration(&self) -> &Configuration {
        match self {
            Self::Standard(request) => request.configuration(),
            Self::Targeted(request) => request.configuration(),
        }
    }
}

/// Opaque cooperative cancellation control for one Crash Log Scan Run.
#[derive(Clone, Default)]
pub struct Cancellation {
    requested: Arc<AtomicBool>,
}

impl fmt::Debug for Cancellation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Cancellation")
            .field("is_cancelled", &self.is_cancelled())
            .finish_non_exhaustive()
    }
}

impl Cancellation {
    /// Creates an uncancelled control.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation at the next safe execution seam.
    pub fn cancel(&self) {
        self.requested.store(true, Ordering::Release);
    }

    /// Returns whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    /// Exposes the underlying atomic flag for crate-internal discovery helpers.
    pub(super) fn flag(&self) -> &AtomicBool {
        &self.requested
    }
}

/// Explicit recovery choices supported by this continuation contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalIgnoreRecoveryDecision {
    /// Resume the retained run with an empty ignore list scoped to this operation.
    ProceedWithoutIgnore,
    /// Durably reset malformed Local Ignore from retained selected-Main defaults, then resume.
    ResetToDefault,
}

impl Vocabulary for LocalIgnoreRecoveryDecision {
    const VARIANTS: &'static [Self] = &[Self::ProceedWithoutIgnore, Self::ResetToDefault];

    /// These tokens are frozen and are the exact strings the inherent `as_str`
    /// this trait method replaced already published.
    ///
    /// This is deliberately *not* a delegating twin of `LocalIgnoreYamlDataState`,
    /// which spells two of its own tokens identically. The two enums answer
    /// different questions — one is a caller's choice, the other is a stored
    /// file's condition — and a shared spelling is not a shared concept.
    fn as_str(self) -> &'static str {
        match self {
            Self::ProceedWithoutIgnore => "proceed_without_ignore",
            Self::ResetToDefault => "reset_to_default",
        }
    }

    /// Title Case here rather than the sentence case most labels in this contract
    /// use, because these two name the decisions themselves, as the glossary does
    /// where it defines a Local Ignore Reset Result in terms of *accepting Reset
    /// To Default*.
    ///
    /// All three interactive frontends already say roughly this and none of them
    /// agree: the TUI writes `Proceed Without Ignore` and `Reset To Default`, the
    /// native CLI writes `Proceed without Ignore` and `Reset to default`, and the
    /// Qt GUI writes `Continue Without Ignore` and `Back Up && Reset to Default`
    /// — which does not use the word *Proceed* at all. Following the glossary
    /// rather than any one frontend is what makes this a decision instead of a
    /// vote.
    fn label(self) -> &'static str {
        match self {
            Self::ProceedWithoutIgnore => "Proceed Without Ignore",
            Self::ResetToDefault => "Reset To Default",
        }
    }
}

/// Stable categories returned when continuation resume cannot complete normally.
///
/// Deliberately outside the Vocabulary naming contract, and the only enum in this
/// contract that is. Every neighbour here carries both a Vocabulary Token and a
/// Display Label; this one carries a token alone because a resume error kind is a
/// stable error *code* rather than a name for something a person reads. Giving it
/// a label would invite a frontend to render `scan_run_continuation_consumed`
/// where a sentence belongs. What a person should read when a resume fails is
/// Display Content composed from the whole error - its kind, its stage, and its
/// path - not a name for the kind on its own.
///
/// Keeping the inherent `as_str` rather than adopting the trait method is part of
/// the same decision: there is no `label` to pair it with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResumeErrorKind {
    /// The opaque continuation was already claimed by an earlier resume attempt.
    ContinuationConsumed,
    /// The canonical Local Ignore identity changed while the caller was deciding.
    LocalIgnoreResetConflict,
    /// Reset failed before a verified backup was ready for replacement.
    LocalIgnoreResetBackupFailure,
    /// Reset failed while publishing the retained defaults as authoritative.
    LocalIgnoreResetReplacementFailure,
    /// Replacement is visible and recoverable, but namespace durability is unconfirmed.
    LocalIgnoreResetDurabilityUnknown,
    /// The retained run encountered a run-wide infrastructure failure after resume.
    Infrastructure,
}

impl ResumeErrorKind {
    /// Returns the stable adapter-facing error identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ContinuationConsumed => "scan_run_continuation_consumed",
            Self::LocalIgnoreResetConflict => "local_ignore_reset_conflict",
            Self::LocalIgnoreResetBackupFailure => "local_ignore_reset_backup_failure",
            Self::LocalIgnoreResetReplacementFailure => "local_ignore_reset_replacement_failure",
            Self::LocalIgnoreResetDurabilityUnknown => "local_ignore_reset_durability_unknown",
            Self::Infrastructure => "infrastructure",
        }
    }
}

/// Conflict details retained when Reset To Default refuses to overwrite newer Local Ignore state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalIgnoreResetConflictError {
    /// Malformed-file identity against which the caller approved reset.
    pub expected_identity: YamlDataContentIdentity,
    /// Current canonical identity, absent when another actor removed the file.
    pub actual_identity: Option<YamlDataContentIdentity>,
    /// Verified backup retained before a late conflict, when publication had already completed.
    pub backup_path: Option<PathBuf>,
}

/// Presentation-safe details for a Local Ignore reset operational failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalIgnoreResetFailure {
    /// Relevant backup, staging, or canonical path.
    pub path: PathBuf,
    /// Publication stage when the failure came from staged durable publication.
    pub stage: Option<LocalIgnoreResetFailureStage>,
    /// Human-readable diagnostic preserving the config-core failure context.
    pub message: String,
}

/// Recoverable receipt for a visible replacement whose durability barrier failed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalIgnoreResetDurabilityUnknownError {
    /// Canonical Local Ignore path containing the complete retained defaults.
    pub path: PathBuf,
    /// Durable byte-exact backup published before replacement.
    pub backup_path: PathBuf,
    /// Identity of the malformed bytes retained by the recovery plan.
    pub malformed_identity: YamlDataContentIdentity,
    /// Identity independently verified from the durable backup bytes.
    pub backup_identity: YamlDataContentIdentity,
    /// Identity of the complete defaults now visible at the canonical path.
    pub replacement_identity: YamlDataContentIdentity,
    /// Human-readable durability diagnostic.
    pub message: String,
}

/// Typed failure returned when settling a pending recovery cannot complete.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResumeError {
    /// The continuation was already consumed by a sequential or concurrent caller.
    ContinuationConsumed,
    /// Reset detected newer or removed canonical Local Ignore state.
    LocalIgnoreResetConflict(LocalIgnoreResetConflictError),
    /// Reset failed before replacement could safely begin.
    LocalIgnoreResetBackupFailure(LocalIgnoreResetFailure),
    /// Reset failed while publishing the retained defaults.
    LocalIgnoreResetReplacementFailure(LocalIgnoreResetFailure),
    /// Reset replacement is visible with a verified backup, but durability is unconfirmed.
    LocalIgnoreResetDurabilityUnknown(Box<LocalIgnoreResetDurabilityUnknownError>),
    /// Resume reached a run-wide infrastructure failure.
    Infrastructure(InfrastructureError),
}

impl ResumeError {
    /// Returns the stable category for exhaustive binding projection.
    #[must_use]
    pub const fn kind(&self) -> ResumeErrorKind {
        match self {
            Self::ContinuationConsumed => ResumeErrorKind::ContinuationConsumed,
            Self::LocalIgnoreResetConflict(_) => ResumeErrorKind::LocalIgnoreResetConflict,
            Self::LocalIgnoreResetBackupFailure(_) => {
                ResumeErrorKind::LocalIgnoreResetBackupFailure
            }
            Self::LocalIgnoreResetReplacementFailure(_) => {
                ResumeErrorKind::LocalIgnoreResetReplacementFailure
            }
            Self::LocalIgnoreResetDurabilityUnknown(_) => {
                ResumeErrorKind::LocalIgnoreResetDurabilityUnknown
            }
            Self::Infrastructure(_) => ResumeErrorKind::Infrastructure,
        }
    }

    /// Returns retained infrastructure failure details when that category applies.
    #[must_use]
    pub const fn infrastructure(&self) -> Option<&InfrastructureError> {
        match self {
            Self::ContinuationConsumed
            | Self::LocalIgnoreResetConflict(_)
            | Self::LocalIgnoreResetBackupFailure(_)
            | Self::LocalIgnoreResetReplacementFailure(_)
            | Self::LocalIgnoreResetDurabilityUnknown(_) => None,
            Self::Infrastructure(error) => Some(error),
        }
    }
}

impl fmt::Display for ResumeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ContinuationConsumed => {
                formatter.write_str("Crash Log Scan Run continuation was already consumed")
            }
            Self::LocalIgnoreResetConflict(_) => {
                formatter.write_str("Local Ignore reset conflicted with current canonical state")
            }
            Self::LocalIgnoreResetBackupFailure(failure)
            | Self::LocalIgnoreResetReplacementFailure(failure) => {
                formatter.write_str(&failure.message)
            }
            Self::LocalIgnoreResetDurabilityUnknown(failure) => {
                formatter.write_str(&failure.message)
            }
            Self::Infrastructure(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for ResumeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ContinuationConsumed
            | Self::LocalIgnoreResetConflict(_)
            | Self::LocalIgnoreResetBackupFailure(_)
            | Self::LocalIgnoreResetReplacementFailure(_)
            | Self::LocalIgnoreResetDurabilityUnknown(_) => None,
            Self::Infrastructure(error) => Some(error),
        }
    }
}

/// Projects config-core conflict data without exposing the consumed recovery plan.
pub(super) fn project_local_ignore_reset_conflict(
    conflict: LocalIgnoreResetConflict,
) -> LocalIgnoreResetConflictError {
    LocalIgnoreResetConflictError {
        expected_identity: conflict.expected_identity().clone(),
        actual_identity: conflict.actual_identity().cloned(),
        backup_path: conflict.backup_path().map(std::path::Path::to_path_buf),
    }
}

/// Converts config-core reset failures into stable continuation outcomes for every adapter.
pub(super) fn project_local_ignore_reset_error(error: LocalIgnoreResetError) -> ResumeError {
    let message = error.to_string();
    let error = match error {
        LocalIgnoreResetError::ReplacementDurabilityUnknown { receipt, .. } => {
            let receipt = *receipt;
            return ResumeError::LocalIgnoreResetDurabilityUnknown(Box::new(
                LocalIgnoreResetDurabilityUnknownError {
                    path: receipt.path,
                    backup_path: receipt.backup_path,
                    malformed_identity: receipt.malformed_identity,
                    backup_identity: receipt.backup_identity,
                    replacement_identity: receipt.replacement_identity,
                    message,
                },
            ));
        }
        other => other,
    };
    let (replacement_failure, path, stage) = match error {
        LocalIgnoreResetError::DefaultsUnavailable { path, .. }
        | LocalIgnoreResetError::Lock { path, .. }
        | LocalIgnoreResetError::Read { path, .. }
        | LocalIgnoreResetError::BackupDirectory { path, .. }
        | LocalIgnoreResetError::BackupVerification { path, .. } => (false, path, None),
        LocalIgnoreResetError::BackupPublication { path, stage, .. } => (false, path, Some(stage)),
        LocalIgnoreResetError::ReplacementPublication { path, stage, .. } => {
            (true, path, Some(stage))
        }
        LocalIgnoreResetError::ReplacementDurabilityUnknown { .. } => {
            unreachable!("durability uncertainty returns before failure projection")
        }
    };
    let failure = LocalIgnoreResetFailure {
        path,
        stage,
        message,
    };
    if replacement_failure {
        ResumeError::LocalIgnoreResetReplacementFailure(failure)
    } else {
        ResumeError::LocalIgnoreResetBackupFailure(failure)
    }
}

/// One log-scoped lifecycle event payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogEvent {
    /// Stable index in Crash Log discovery order.
    pub discovery_index: usize,
    /// Crash Log associated with this event.
    pub crash_log: PathBuf,
    /// Number of logs finished when this event was observed.
    pub completed: usize,
    /// Total accepted Crash Logs.
    pub total: usize,
}

/// Stable lifecycle events emitted by the final operation.
#[derive(Clone, Debug)]
pub enum Event {
    /// Discovery completed with a complete, retainable result.
    DiscoveryCompleted(CrashLogScanDiscoveryResult),
    /// Rust selected the concurrency used by this run.
    EffectiveConcurrencySelected {
        /// Number of Crash Logs Rust will admit concurrently.
        effective_concurrency: usize,
    },
    /// A discovered Crash Log entered the execution queue.
    LogQueued(LogEvent),
    /// A queued Crash Log was admitted for processing.
    LogStarted(LogEvent),
    /// An admitted Crash Log entered a coarse analysis phase.
    LogPhase {
        /// Common log event facts.
        log: LogEvent,
        /// Current coarse phase.
        phase: ScanProgressPhase,
    },
    /// A Crash Log reached its terminal durable disposition.
    LogFinished {
        /// Common log event facts.
        log: LogEvent,
        /// Terminal disposition after finalization.
        disposition: LogDisposition,
    },
}

/// Observer for serialized Crash Log Scan Run events whose delivery can fail.
///
/// An observer reports that it could not take an event (its progress view went away, its
/// channel closed, its callback threw) by returning [`ObserverDeliveryFailure`]. What that
/// failure does to the run is not the observer's call: it is the [`ObserverFailurePolicy`] the
/// caller chose at execution or settling time. Once one delivery has failed, Rust delivers no
/// further events to that observer, and the run's result reports the first failure.
///
/// An observer that wants to stop the run for any other reason still requests that through
/// [`Cancellation`] rather than by failing a delivery.
pub trait Observer: Send {
    /// Observes one event.
    ///
    /// # Errors
    ///
    /// Returns [`ObserverDeliveryFailure`] when the event could not be delivered.
    fn on_event(&mut self, event: Event) -> Result<(), ObserverDeliveryFailure>;
}

/// What an observer closure may return: nothing (it always delivers) or a delivery outcome.
///
/// This lets a plain `|event| { ... }` closure stay an observer that never fails, while a closure
/// returning `Result<(), ObserverDeliveryFailure>` can report a failed delivery.
pub trait ObserverDelivery {
    /// Converts the closure's return value into a delivery outcome.
    ///
    /// # Errors
    ///
    /// Returns the [`ObserverDeliveryFailure`] the closure reported.
    fn into_delivery(self) -> Result<(), ObserverDeliveryFailure>;
}

impl ObserverDelivery for () {
    fn into_delivery(self) -> Result<(), ObserverDeliveryFailure> {
        Ok(())
    }
}

impl ObserverDelivery for Result<(), ObserverDeliveryFailure> {
    fn into_delivery(self) -> Result<(), ObserverDeliveryFailure> {
        self
    }
}

impl<F, R> Observer for F
where
    F: FnMut(Event) -> R + Send,
    R: ObserverDelivery,
{
    fn on_event(&mut self, event: Event) -> Result<(), ObserverDeliveryFailure> {
        self(event).into_delivery()
    }
}

/// An observer's report that it could not deliver one event.
///
/// Run results, settled results, and infrastructure errors carry the first one a run saw, so
/// adapters read "delivery failed" from the result instead of tracking it themselves.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObserverDeliveryFailure {
    /// Adapter-supplied diagnostic, such as the message of the exception a callback threw.
    pub message: String,
}

impl ObserverDeliveryFailure {
    /// Creates a delivery failure carrying `message`.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ObserverDeliveryFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ObserverDeliveryFailure {}

/// Whether a failed observer delivery cancels the run, chosen by the caller of `execute` and
/// `PendingRecovery::settle`.
///
/// Either way the result reports the failure and no further events reach that observer.
/// Independently of this policy, a delivery failure before a run pauses for Local Ignore
/// recovery makes Rust abandon that recovery, because the frontend that would answer it has
/// already lost its view of the run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObserverFailurePolicy {
    /// Keep running to a normal terminal result.
    ContinueRun,
    /// Request cancellation on the run's own control at the first failed delivery.
    CancelRun,
}

/// Terminal per-log disposition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogDisposition {
    /// Analysis and required durable finalization succeeded.
    Succeeded,
    /// One or more structured processing or finalization failures occurred.
    Failed,
    /// The Crash Log has no stack trace of any form, so it was not analyzed and has no
    /// Autoscan Report. This is not a failure: `failures` stays empty and `message`
    /// explains why. A Standard run moves it to Unsolved Logs when that is requested; if
    /// that move fails, the log is `Failed` instead.
    Unsolved,
    /// Cancellation prevented this discovered Crash Log from starting.
    CancelledBeforeStart,
}

impl Vocabulary for LogDisposition {
    const VARIANTS: &'static [Self] = &[
        Self::Succeeded,
        Self::Failed,
        Self::Unsolved,
        Self::CancelledBeforeStart,
    ];

    /// These tokens are frozen. They are the exact strings this contract has
    /// always returned from its inherent `as_str`, and which the Python scan-run
    /// binding separately wrote out a second time — so respelling one here
    /// breaks every binding consumer at once.
    fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Unsolved => "unsolved",
            Self::CancelledBeforeStart => "cancelled_before_start",
        }
    }

    /// Settles nothing, which is the point: the CLI, the GUI, and the TUI
    /// already rendered the original three phrases for a terminal disposition, so
    /// adopting them moved agreed wording to one home without changing shipped
    /// output. `Unsolved` came later and reads as its token. Only
    /// `CancelledBeforeStart` differs from its token, and only by the word separator.
    fn label(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Unsolved => "unsolved",
            Self::CancelledBeforeStart => "cancelled before start",
        }
    }
}

/// Stable stage for one structured per-log failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogFailureStage {
    /// Crash Log analysis failed.
    Analysis,
    /// Autoscan Report persistence failed.
    ReportWrite,
    /// Requested Unsolved Logs finalization failed.
    UnsolvedLogsFinalization,
}

impl Vocabulary for LogFailureStage {
    const VARIANTS: &'static [Self] = &[
        Self::Analysis,
        Self::ReportWrite,
        Self::UnsolvedLogsFinalization,
    ];

    /// These tokens are frozen. They are the exact strings this contract has
    /// always returned, and which the Python scan-run binding separately wrote
    /// out a second time.
    fn as_str(self) -> &'static str {
        match self {
            Self::Analysis => "analysis",
            Self::ReportWrite => "report_write",
            Self::UnsolvedLogsFinalization => "unsolved_logs_finalization",
        }
    }

    /// All three frontends already render exactly these phrases, so no wording
    /// is settled here. `UnsolvedLogsFinalization` is the one that could not
    /// have been derived from its token: `Unsolved Logs` is a domain term and
    /// keeps its glossary capitalization, which no mechanical transform of
    /// `unsolved_logs_finalization` could know to apply.
    fn label(self) -> &'static str {
        match self {
            Self::Analysis => "analysis",
            Self::ReportWrite => "report write",
            Self::UnsolvedLogsFinalization => "Unsolved Logs finalization",
        }
    }
}

/// One structured processing or durable-finalization failure for a Crash Log.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogFailure {
    /// Stable failure stage.
    pub stage: LogFailureStage,
    /// Human-readable diagnostic for this stage.
    pub message: String,
}

/// Final result for one discovered Crash Log.
#[derive(Clone, Debug)]
pub struct LogResult {
    /// Stable index in Crash Log discovery order.
    pub discovery_index: usize,
    /// Crash Log path.
    pub crash_log: PathBuf,
    /// Autoscan Report path when persistence succeeded.
    pub autoscan_report: Option<PathBuf>,
    /// Typed terminal disposition.
    pub disposition: LogDisposition,
    /// Structured failures preserved independently by stage.
    pub failures: Vec<LogFailure>,
    /// Human-readable failure detail when applicable.
    pub message: Option<String>,
    /// Whether any artifact moved to Unsolved Logs.
    pub moved_to_unsolved_logs: bool,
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

/// Local Ignore state retained by a Crash Log Scan Run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalIgnoreRunState {
    /// A valid user-owned Local Ignore file already existed in the installation.
    Existing,
    /// Missing Local Ignore YAML Data was generated from selected Main defaults.
    Generated,
    /// Malformed Local Ignore YAML Data requires an explicit caller decision.
    RecoveryRequired,
    /// This operation resumed with an empty, operation-scoped ignore list.
    ProceedWithoutIgnore,
    /// Malformed Local Ignore was durably reset from retained selected-Main defaults.
    ResetToDefault,
}

/// The Vocabulary Token for the one run state with no configuration counterpart.
const RECOVERY_REQUIRED_TOKEN: &str = "recovery_required";

/// The Display Label for that same state.
///
/// Both C++ frontends and the TUI already render exactly this wording, so unlike
/// the delegated variants it settles no divergence — it only moves an agreed
/// string to the place the other four now come from.
const RECOVERY_REQUIRED_LABEL: &str = "recovery required";

/// Returns the run state one configuration state maps onto.
///
/// The source-to-twin half of the near-identity mapping, named rather than
/// inlined into [`InstalledYamlDataRunData::from_snapshot`] so that the round
/// trip against [`local_ignore_run_state_to_source`] can be asserted. Adding a
/// configuration variant stops this `match` from compiling, which is where a
/// contributor is told the twin needs extending.
pub(super) const fn local_ignore_run_state_from_source(
    state: LocalIgnoreYamlDataState,
) -> LocalIgnoreRunState {
    match state {
        LocalIgnoreYamlDataState::Existing => LocalIgnoreRunState::Existing,
        LocalIgnoreYamlDataState::Generated => LocalIgnoreRunState::Generated,
        LocalIgnoreYamlDataState::ProceedWithoutIgnore => LocalIgnoreRunState::ProceedWithoutIgnore,
        LocalIgnoreYamlDataState::ResetToDefault => LocalIgnoreRunState::ResetToDefault,
    }
}

/// Returns the configuration state a run state mirrors, if there is one.
///
/// This is the twin-to-source half of the near-identity mapping whose
/// source-to-twin half is [`local_ignore_run_state_from_source`].
/// The two halves are written separately because Rust cannot invert a `match`,
/// and they are pinned against each other by a round-trip test rather than by
/// review.
pub(super) const fn local_ignore_run_state_to_source(
    state: LocalIgnoreRunState,
) -> Option<LocalIgnoreYamlDataState> {
    match state {
        LocalIgnoreRunState::Existing => Some(LocalIgnoreYamlDataState::Existing),
        LocalIgnoreRunState::Generated => Some(LocalIgnoreYamlDataState::Generated),
        // A run can pause for a caller decision; a stored snapshot cannot, so
        // the configuration enum has nothing to delegate to here.
        LocalIgnoreRunState::RecoveryRequired => None,
        LocalIgnoreRunState::ProceedWithoutIgnore => {
            Some(LocalIgnoreYamlDataState::ProceedWithoutIgnore)
        }
        LocalIgnoreRunState::ResetToDefault => Some(LocalIgnoreYamlDataState::ResetToDefault),
    }
}

impl Vocabulary for LocalIgnoreRunState {
    const VARIANTS: &'static [Self] = &[
        Self::Existing,
        Self::Generated,
        Self::RecoveryRequired,
        Self::ProceedWithoutIgnore,
        Self::ResetToDefault,
    ];

    /// Delegated for the four variants the configuration enum also has, so the
    /// frozen tokens keep exactly one definition site. The strings are the ones
    /// this contract already published, so nothing a consumer parses moves.
    ///
    /// Adding a variant to this enum stops `local_ignore_run_state_to_source` from
    /// compiling, which is where a contributor must decide between delegating
    /// and owning. Answering `None` without also declaring the variant as
    /// locally owned collapses it onto `recovery_required`, which the
    /// conformance assertion rejects twice over — as a duplicate token, and as
    /// an undeclared locally owned variant.
    fn as_str(self) -> &'static str {
        match local_ignore_run_state_to_source(self) {
            Some(source) => source.as_str(),
            None => RECOVERY_REQUIRED_TOKEN,
        }
    }

    /// Delegated on the same split as [`Self::as_str`]. This is where
    /// delegation earns its keep: `Generated` reads as `generated from selected
    /// Main defaults` here because the configuration crate settled that wording,
    /// and a twin that restated its labels would have had to be told.
    fn label(self) -> &'static str {
        match local_ignore_run_state_to_source(self) {
            Some(source) => source.label(),
            None => RECOVERY_REQUIRED_LABEL,
        }
    }
}

/// Installed YAML Data facts selected once and retained for a complete Crash Log Scan Run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledYamlDataRunData {
    /// Selected Main file schema, identity, and provenance.
    pub main: InspectedYamlDataFile,
    /// Selected game file schema, identity, and provenance.
    pub game_file: InspectedYamlDataFile,
    /// How Local Ignore YAML Data entered the immutable run snapshot.
    pub local_ignore_state: LocalIgnoreRunState,
    /// Identity derived from the exact Local Ignore bytes retained by the run.
    pub local_ignore_identity: YamlDataContentIdentity,
    /// Structured fallback, validation, and generation diagnostics.
    pub diagnostics: Vec<InstalledYamlDataRunDiagnostic>,
    /// Whether Reset To Default can succeed for this run's recovery decision.
    ///
    /// Meaningful only while `local_ignore_state` is
    /// [`LocalIgnoreRunState::RecoveryRequired`]; `false` in every other state, where no
    /// recovery decision is pending.
    ///
    /// Config Core deliberately builds a recovery plan even when the selected Main YAML has a
    /// missing, malformed, or unusable `CLASSIC_Info.default_ignorefile`, because Proceed Without
    /// Ignore still works without defaults. Reset To Default does not. Without this fact projected
    /// here, every frontend offered both choices unconditionally, and picking Reset consumed the
    /// one-shot continuation only to fail — leaving the user with no scan, no repair, and no
    /// second attempt.
    pub local_ignore_reset_available: bool,
    /// Durable reset metadata, present only after successful Reset To Default resume.
    pub local_ignore_reset: Option<LocalIgnoreResetRunData>,
}

/// Durable Local Ignore reset metadata retained in a successful Crash Log Scan Run Result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalIgnoreResetRunData {
    /// Canonical Local Ignore path repaired by the retained recovery plan.
    pub local_ignore_path: PathBuf,
    /// Durable byte-exact backup verified before replacement became authoritative.
    pub backup_path: PathBuf,
    /// Identity of the malformed bytes retained while the caller decided.
    pub malformed_identity: YamlDataContentIdentity,
    /// Identity independently verified from the durable backup bytes.
    pub backup_identity: YamlDataContentIdentity,
    /// Identity of the retained selected-Main defaults published as replacement.
    pub replacement_identity: YamlDataContentIdentity,
}

impl InstalledYamlDataRunData {
    /// Copies scan-run metadata from a selected Installed YAML Data snapshot.
    #[must_use]
    pub(super) fn from_snapshot(snapshot: &InstalledYamlDataSnapshot) -> Self {
        Self {
            main: snapshot.main().clone(),
            game_file: snapshot.game_file().clone(),
            local_ignore_state: local_ignore_run_state_from_source(snapshot.local_ignore_state()),
            local_ignore_identity: snapshot.local_ignore_identity().clone(),
            diagnostics: snapshot.diagnostics().to_vec(),
            // No recovery decision is pending on a selected snapshot, so there is nothing to offer.
            local_ignore_reset_available: false,
            local_ignore_reset: None,
        }
    }

    /// Copies presentation-safe metadata from a malformed Local Ignore recovery plan.
    #[must_use]
    pub(super) fn from_recovery_plan(plan: &LocalIgnoreRecoveryPlan) -> Self {
        Self {
            main: plan.main().clone(),
            game_file: plan.game_file().clone(),
            local_ignore_state: LocalIgnoreRunState::RecoveryRequired,
            local_ignore_identity: plan.malformed_local_ignore_identity().clone(),
            diagnostics: plan.diagnostics().to_vec(),
            // `None` here is Config Core's way of saying the plan has no retained defaults to
            // publish, which is exactly when Reset To Default cannot succeed.
            local_ignore_reset_available: plan.default_local_ignore_identity().is_some(),
            local_ignore_reset: None,
        }
    }

    /// Copies reset-ready snapshot facts plus durable backup and replacement metadata.
    #[must_use]
    pub(super) fn from_reset_result(result: &LocalIgnoreResetResult) -> Self {
        let mut data = Self::from_snapshot(result.snapshot());
        data.local_ignore_reset = Some(LocalIgnoreResetRunData {
            local_ignore_path: result.local_ignore_path().to_path_buf(),
            backup_path: result.backup_path().to_path_buf(),
            malformed_identity: result.malformed_local_ignore_identity().clone(),
            backup_identity: result.backup_identity().clone(),
            replacement_identity: result.replacement_identity().clone(),
        });
        data
    }
}

/// Terminal result of settling a `PendingRecovery`.
///
/// The fields mirror `RunResult` minus its continuation. Leaving that field out is the whole
/// point: a settled run cannot carry a continuation, so a second recovery request is
/// unrepresentable rather than an invariant each adapter has to check.
///
/// ```compile_fail
/// # use classic_scanlog_core::scan_run::contract::SettledRunResult;
/// # let settled: SettledRunResult = unimplemented!();
/// let _ = settled.continuation;
/// ```
///
/// ```compile_fail
/// # use classic_scanlog_core::scan_run::contract::SettledRunResult;
/// # let mut settled: SettledRunResult = unimplemented!();
/// let _ = settled.take_pending_recovery();
/// ```
#[derive(Debug)]
pub struct SettledRunResult {
    /// Expected lifecycle status for the settled run as a whole.
    pub status: RunStatus,
    /// The discovery completed before the run paused, never rediscovered.
    pub discovery: Option<CrashLogScanDiscoveryResult>,
    /// FCX setup data when FCX Mode was enabled.
    pub setup: Option<CrashLogScanSetupResult>,
    /// Installed YAML Data the settled run used, absent when settling cancelled before intake.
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
    /// First observer delivery failure while settling, if any; reported under every policy.
    pub observer_delivery_failure: Option<ObserverDeliveryFailure>,
}

/// Stable stage for a run-wide infrastructure failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InfrastructureErrorStage {
    /// The request could not be validated.
    RequestValidation,
    /// Crash Log discovery could not complete.
    Discovery,
    /// Crash Log Scan Intake could not complete.
    Intake,
    /// A required FormID database could not be accessed.
    FormIdDatabaseAccess,
    /// Analysis infrastructure could not initialize or shut down.
    Initialization,
    /// A core invariant was violated.
    InternalInvariant,
}

impl Vocabulary for InfrastructureErrorStage {
    const VARIANTS: &'static [Self] = &[
        Self::RequestValidation,
        Self::Discovery,
        Self::Intake,
        Self::FormIdDatabaseAccess,
        Self::Initialization,
        Self::InternalInvariant,
    ];

    /// These tokens are frozen. `formid_database_access` in particular is the
    /// published spelling rather than the `form_id_database_access` a mechanical
    /// snake_case of the variant name would produce, which is why this contract
    /// writes the strings out instead of deriving them.
    ///
    /// [`fmt::Display`] renders this form, so it is also the stage that appears
    /// inside a rendered [`InfrastructureError`] message.
    fn as_str(self) -> &'static str {
        match self {
            Self::RequestValidation => "request_validation",
            Self::Discovery => "discovery",
            Self::Intake => "intake",
            Self::FormIdDatabaseAccess => "formid_database_access",
            Self::Initialization => "initialization",
            Self::InternalInvariant => "internal_invariant",
        }
    }

    /// The wording the CLI and the GUI already render. Two labels are more than
    /// a respelling of their token and could not have been derived from one:
    /// `FormIdDatabaseAccess` capitalizes `FormID` as the domain term it is, and
    /// `InternalInvariant` reads as `internal invariant validation` because the
    /// bare noun phrase names the thing rather than the failure.
    ///
    /// The TUI renders the *token* here rather than prose, so this is the one
    /// enum in this change where a frontend has something to adopt.
    fn label(self) -> &'static str {
        match self {
            Self::RequestValidation => "request validation",
            Self::Discovery => "discovery",
            Self::Intake => "intake",
            Self::FormIdDatabaseAccess => "FormID database access",
            Self::Initialization => "initialization",
            Self::InternalInvariant => "internal invariant validation",
        }
    }
}

impl fmt::Display for InfrastructureErrorStage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(Vocabulary::as_str(*self))
    }
}

/// Run-wide failure that prevents a meaningful terminal `RunResult`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InfrastructureError {
    /// Stable failure stage.
    pub stage: InfrastructureErrorStage,
    /// Human-readable diagnostic.
    pub message: String,
    /// Relevant path when one can be identified safely.
    pub path: Option<PathBuf>,
    /// First observer delivery failure the run saw before failing, if any.
    pub observer_delivery_failure: Option<ObserverDeliveryFailure>,
}

impl InfrastructureError {
    /// Captures the lifecycle stage, optional path, and diagnostic message at a failure boundary.
    pub(super) fn new(
        stage: InfrastructureErrorStage,
        path: Option<PathBuf>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            stage,
            message: message.into(),
            path,
            observer_delivery_failure: None,
        }
    }

    /// Builds a `RequestValidation` failure without an observer delivery failure.
    pub(super) fn request_validation(message: impl Into<String>, path: Option<PathBuf>) -> Self {
        Self::new(InfrastructureErrorStage::RequestValidation, path, message)
    }

    /// Attaches an observer delivery failure observed before this infrastructure failure.
    pub(super) fn with_observer_delivery_failure(
        mut self,
        observer_delivery_failure: Option<ObserverDeliveryFailure>,
    ) -> Self {
        self.observer_delivery_failure = observer_delivery_failure;
        self
    }
}

impl fmt::Display for InfrastructureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.stage, self.message)
    }
}

impl std::error::Error for InfrastructureError {}

#[cfg(test)]
#[path = "types_tests.rs"]
mod tests;
