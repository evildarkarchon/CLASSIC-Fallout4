//! Crash Log Scan Run execution.
//!
//! This module coordinates a strictly acyclic six-submodule DAG:
//! - `types`: public data types, Vocabulary enums, cancellation, observation, and error shapes (leaf)
//! - `intake`: snapshot-only intake, `AnalysisConfig` building, FormID database resolution, and destination validation (leaf)
//! - `discovery`: crate-private Standard and Targeted Crash Log discovery with unconditional Simplified Logs exclusion (depends on `types`)
//! - `executor`: immutable per-run `ScanRunExecutor` owning analyzer construction, per-log analysis, report persistence, Simplify Logs copies, and Unsolved Logs relocation (depends on `types` + `intake`)
//! - `engine`: setup, FormID lookup lifecycle, scheduling, and recovery execution (depends on `types`, `intake`, `discovery`, `executor`)
//! - `contract`: public execution entry points, `RunResult`, and `PendingRecovery` (depends on `types`, `engine`)

mod discovery;
mod engine;
mod executor;
mod intake;
mod types;

pub mod contract;

#[cfg(test)]
#[path = "scan_run_test_support.rs"]
mod test_support;

pub use intake::CrashLogScanOptions;
pub use types::{
    ConfigIssue, CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource, CrashLogScanFacts,
    CrashLogScanRejectedInput, CrashLogScanRunStatus, CrashLogScanSetupCheck,
    CrashLogScanSetupContext, CrashLogScanSetupPathUpdate, CrashLogScanSetupResult,
    GameSetupCheckKind, GameSetupCheckState, GameSetupIntakeStatus, GameSetupPathUpdateKind,
    GameSetupRequiredAction, IssueSeverity, ScanProgressPhase, StandardCrashLogScanSource,
    StandardUnsolvedLogsIntent, TargetedCrashLogScanSource,
};
