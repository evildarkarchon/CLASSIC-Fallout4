//! Crash Log Scan Run execution.
//!
//! This module coordinates a strictly acyclic six-submodule DAG:
//! - `types`: public data types, Vocabulary enums, cancellation, observation, and error shapes (leaf)
//! - `intake`: eager non-YAML readiness validation, FormID database resolution, destination validation, and snapshot-backed `RunMetadata` resolution (leaf)
//! - `discovery`: crate-private Standard and Targeted Crash Log discovery with unconditional Simplified Logs exclusion (depends on `types`)
//! - `executor`: immutable per-run `ScanRunExecutor` borrowing directly from `InstalledYamlDataSnapshot` for analyzer construction, per-log analysis, report persistence, Simplify Logs copies, and Unsolved Logs relocation (depends on `types` + `intake`)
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

pub use types::{
    ConfigIssue, CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource, CrashLogScanFacts,
    CrashLogScanRejectedInput, CrashLogScanRunStatus, CrashLogScanSetupContext,
    CrashLogScanSetupResult, GameSetupCheck, GameSetupCheckKind, GameSetupCheckState,
    GameSetupIntakeStatus, GameSetupPathUpdate, GameSetupPathUpdateKind, GameSetupRequiredAction,
    IssueSeverity, ScanProgressPhase, StandardCrashLogScanSource, StandardUnsolvedLogsIntent,
    TargetedCrashLogScanSource,
};
