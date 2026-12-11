//! Monotonic per-log phase-weighted Crash Log Scan Run progress tracking.
//!
//! [`ScanProgressTracker`] owns the canonical per-log rank and weight ladder shared across every
//! frontend so the CLI, GUI, and TUI report identical monotonic percentages for the same sequence
//! of Crash Log Scan Run events.

#[cfg(test)]
#[path = "progress_tests.rs"]
mod tests;

use classic_scanlog_core::ScanProgressPhase;
use classic_scanlog_core::scan_run::contract::{Event, LogEvent, RunResult};
use std::collections::BTreeMap;

/// Monotonic lifecycle stage reached by one Crash Log, ordered from queued to finished.
///
/// The variant declaration order defines the canonical rank ladder: a late or out-of-order event
/// with a lower rank cannot regress a Crash Log's contribution.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum LogStage {
    Queued,
    Started,
    Setup,
    Parse,
    Analyze,
    Finalize,
    Finished,
}

impl LogStage {
    /// Returns the integer percentage points (out of `100`) contributed by one Crash Log at this
    /// stage, matching the canonical `0.00`..=`1.00` weight ladder without floating-point
    /// accumulation drift across concurrent logs.
    ///
    /// Coarse and deliberately unequal: analysis accounts for most of a Crash Log's wall-clock
    /// work, while terminal dispositions (`LogFinished`) always contribute `1.00` (`100` points)
    /// including failed and Unsolved Logs.
    const fn percent_points(self) -> u64 {
        match self {
            Self::Queued => 0,
            Self::Started => 8,
            Self::Setup => 15,
            Self::Parse => 40,
            Self::Analyze => 82,
            Self::Finalize => 95,
            Self::Finished => 100,
        }
    }

    /// Maps a coarse analysis phase onto its canonical progress stage.
    const fn from_phase(phase: ScanProgressPhase) -> Self {
        match phase {
            ScanProgressPhase::Setup => Self::Setup,
            ScanProgressPhase::Parse => Self::Parse,
            ScanProgressPhase::Analyze => Self::Analyze,
            ScanProgressPhase::Finalize => Self::Finalize,
        }
    }
}

/// Monotonic per-log phase-weighted progress tracker for one Crash Log Scan Run.
///
/// Tracks each Crash Log by its `discovery_index`, sums contributions across all active and
/// finished logs divided by [`Self::total_logs`], and clamps the aggregate percentage
/// monotonically. Frontend Display Layout choices — such as an indeterminate pre-discovery
/// spinner — stay in each frontend.
///
/// When a fresh tracker observes post-discovery events from a settled Local Ignore recovery run
/// without a second `DiscoveryCompleted`, it lazily seeds [`Self::total_logs`] from `log.total`.
#[derive(Clone, Debug, Default)]
pub struct ScanProgressTracker {
    total_logs: usize,
    effective_concurrency: Option<usize>,
    progress_percent: f64,
    log_stages: BTreeMap<usize, LogStage>,
}

impl ScanProgressTracker {
    /// Creates an empty tracker with zero known logs and `0.0%` progress.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies one observed Crash Log Scan Run event and returns the monotonic percentage.
    pub fn observe(&mut self, event: &Event) -> f64 {
        match event {
            Event::DiscoveryCompleted(discovery) => {
                self.total_logs = discovery.accepted_logs.len();
                self.progress_percent
            }
            Event::EffectiveConcurrencySelected {
                effective_concurrency,
            } => {
                self.effective_concurrency = Some(*effective_concurrency);
                self.progress_percent
            }
            Event::LogQueued(log) => self.observe_log(log, LogStage::Queued),
            Event::LogStarted(log) => self.observe_log(log, LogStage::Started),
            Event::LogPhase { log, phase } => self.observe_log(log, LogStage::from_phase(*phase)),
            Event::LogFinished { log, .. } => self.observe_log(log, LogStage::Finished),
        }
    }

    /// Returns the current monotonic progress percentage in `0.0..=100.0`.
    #[must_use]
    pub fn progress_percent(&self) -> f64 {
        self.progress_percent
    }

    /// Returns the total number of accepted Crash Logs known to the tracker.
    #[must_use]
    pub fn total_logs(&self) -> usize {
        self.total_logs
    }

    /// Returns the Rust-selected effective concurrency once observed.
    #[must_use]
    pub fn effective_concurrency(&self) -> Option<usize> {
        self.effective_concurrency
    }

    /// Computes the terminal completion percentage for a finished Crash Log Scan Run Result.
    ///
    /// Counts every log that reached a terminal processed outcome (`succeeded + failed +
    /// unsolved`) against `total`, returning `0.0` when `total == 0`.
    #[must_use]
    pub fn terminal_percent(result: &RunResult) -> f64 {
        if result.total == 0 {
            return 0.0;
        }
        let completed = result.succeeded + result.failed + result.unsolved;
        ((completed as f64 / result.total as f64) * 100.0).clamp(0.0, 100.0)
    }

    fn observe_log(&mut self, log: &LogEvent, stage: LogStage) -> f64 {
        if self.total_logs == 0 {
            self.total_logs = log.total;
        }
        if self.total_logs == 0 {
            return self.progress_percent;
        }

        self.log_stages
            .entry(log.discovery_index)
            .and_modify(|current| {
                if stage >= *current {
                    *current = stage;
                }
            })
            .or_insert(stage);

        let aggregate_points: u64 = self
            .log_stages
            .values()
            .map(|stage| stage.percent_points())
            .sum();
        let computed = (aggregate_points as f64 / self.total_logs as f64).clamp(0.0, 100.0);
        self.progress_percent = self.progress_percent.max(computed);
        self.progress_percent
    }
}
