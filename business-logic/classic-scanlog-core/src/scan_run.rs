//! Crash Log Scan Run execution.
//!
//! This module coordinates an acyclic four-submodule DAG:
//! - `types`: public data types, Vocabulary enums, cancellation, observation, and error shapes (leaf)
//! - `intake`: snapshot-only intake, FormID database resolution, and destination validation (leaf)
//! - `engine`: discovery, setup, scheduling, analysis orchestration, and recovery execution
//! - `contract`: public execution entry points, `RunResult`, and `PendingRecovery`

mod engine;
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
