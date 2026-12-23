//! Structured Display Content for **Game Setup Report** completion outcomes
//! (ADR-0035).
//!
//! Mirrors ADR-0018's `classic-update-core` pattern so every interactive
//! frontend (`classic-iced`, `classic-gui`, `classic-tui`) renders identical
//! headlines, exact 6-state **Game Setup Check** breakdowns, write-failure
//! notices, and unified `intake.rendered_report` bodies without duplicating
//! wording or touching `classic-scan-presentation`'s ADR-0033 dependencies.

use crate::game_setup_intake::{GameSetupCheckState, GameSetupIntakeStatus};
use crate::game_setup_workflow::GameSetupScanOutcome;
use classic_vocabulary::Vocabulary;
use std::path::PathBuf;

/// Severity hint for **Game Setup Report** completion Display Content.
///
/// Frontends map this onto their own Display Layout styling without naming
/// colors or widgets in core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameSetupDisplaySeverity {
    /// Neutral informational state.
    Info,
    /// Noteworthy or actionable state that is not an error.
    Notice,
    /// Attention-requiring condition (failed checks, required actions, or
    /// report write failure).
    Warning,
    /// Fatal Game Setup scan error.
    Failure,
    /// Scan completed without requiring attention and report persistence
    /// succeeded.
    Success,
}

impl Vocabulary for GameSetupDisplaySeverity {
    const VARIANTS: &'static [Self] = &[
        Self::Info,
        Self::Notice,
        Self::Warning,
        Self::Failure,
        Self::Success,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Notice => "notice",
            Self::Warning => "warning",
            Self::Failure => "failure",
            Self::Success => "success",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Notice => "Notice",
            Self::Warning => "Warning",
            Self::Failure => "Failure",
            Self::Success => "Success",
        }
    }
}

impl GameSetupDisplaySeverity {
    /// Returns the human-facing Display Label for this severity.
    #[must_use]
    pub fn display_label(self) -> &'static str {
        Vocabulary::label(self)
    }
}

/// Core-owned structured Display Content for a completed (or fatally failed)
/// **Game Setup Report** scan run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSetupScanDisplayContent {
    /// Severity hint for frontend styling.
    pub severity: GameSetupDisplaySeverity,
    /// Top-level **Game Setup Intake** status.
    pub status: GameSetupIntakeStatus,
    /// Human-facing Display Label for `status` (via [`Vocabulary::label`]).
    pub status_label: &'static str,
    /// Whether the underlying intake result requires user attention.
    pub requires_attention: bool,
    /// Total number of typed **Game Setup Checks** executed.
    pub total_checks: usize,
    /// Number of checks in [`GameSetupCheckState::Passed`].
    pub passed_checks: usize,
    /// Number of checks in [`GameSetupCheckState::Warning`].
    pub warning_checks: usize,
    /// Number of checks strictly in [`GameSetupCheckState::Failed`].
    pub failed_checks: usize,
    /// Number of checks in [`GameSetupCheckState::ActionRequired`].
    pub action_required_checks: usize,
    /// Number of checks in [`GameSetupCheckState::Skipped`].
    pub skipped_checks: usize,
    /// Number of checks in [`GameSetupCheckState::Unsupported`].
    pub unsupported_checks: usize,
    /// Single-line completion or failure headline for status bars and headers.
    pub headline: String,
    /// Ordered secondary summary lines (status label, 6-state check breakdown,
    /// and saved path or write-failure notice).
    pub detail_lines: Vec<String>,
    /// Whether **Durable Publication** persisted the Markdown report to disk.
    pub report_written: bool,
    /// Full path to the saved **Game Setup Report**, when written.
    pub report_path: Option<PathBuf>,
    /// Canonical hyphenated report filename, when written.
    pub report_filename: Option<String>,
    /// Error detail when persisting the report failed.
    pub write_error: Option<String>,
    /// Unified in-app report body (`intake.rendered_report`), preserved on both
    /// save success and write failure.
    pub report_body: String,
}

impl GameSetupScanOutcome {
    /// Projects this scan outcome into canonical structured Display Content for
    /// interactive frontends without discarding `intake` diagnostics when
    /// persisting the report fails.
    #[must_use]
    pub fn display_content(&self) -> GameSetupScanDisplayContent {
        let mut passed_checks = 0usize;
        let mut warning_checks = 0usize;
        let mut failed_checks = 0usize;
        let mut action_required_checks = 0usize;
        let mut skipped_checks = 0usize;
        let mut unsupported_checks = 0usize;

        for check in &self.intake.checks {
            match check.state {
                GameSetupCheckState::Passed => passed_checks += 1,
                GameSetupCheckState::Warning => warning_checks += 1,
                GameSetupCheckState::Failed => failed_checks += 1,
                GameSetupCheckState::ActionRequired => action_required_checks += 1,
                GameSetupCheckState::Skipped => skipped_checks += 1,
                GameSetupCheckState::Unsupported => unsupported_checks += 1,
            }
        }

        let total_checks = self.intake.total_checks();
        let status = self.intake.status;
        let status_label = status.label();
        let requires_attention = self.intake.requires_attention();

        let (report_written, report_path, report_filename, write_error) = match &self.report {
            Ok(written) => (
                true,
                Some(written.path.clone()),
                Some(written.filename.clone()),
                None,
            ),
            Err(err) => (false, None, None, Some(err.to_string())),
        };

        let severity = if status == GameSetupIntakeStatus::FatalError {
            GameSetupDisplaySeverity::Failure
        } else if requires_attention || !report_written {
            GameSetupDisplaySeverity::Warning
        } else {
            GameSetupDisplaySeverity::Success
        };

        let headline = if status == GameSetupIntakeStatus::FatalError {
            let reason = self
                .intake
                .fatal_errors
                .iter()
                .map(String::as_str)
                .map(str::trim)
                .find(|msg| !msg.is_empty())
                .unwrap_or("an unexpected fatal error occurred");
            format!("Game Setup scan failed: {reason}")
        } else {
            let count_phrase = counted(total_checks, "check", "checks");
            let issues_suffix = if requires_attention {
                " (issues found)"
            } else {
                ""
            };
            let report_tail = report_filename
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or("report not saved");
            format!("Game Setup scan completed: {count_phrase}{issues_suffix} — {report_tail}")
        };

        let mut breakdown_parts = vec![
            format!("{passed_checks} passed"),
            counted(warning_checks, "warning", "warnings"),
            format!("{failed_checks} failed"),
        ];
        if action_required_checks > 0 {
            breakdown_parts.push(format!("{action_required_checks} action required"));
        }
        if skipped_checks > 0 {
            breakdown_parts.push(format!("{skipped_checks} skipped"));
        }
        if unsupported_checks > 0 {
            breakdown_parts.push(format!("{unsupported_checks} unsupported"));
        }

        let persistence_line = match (&report_path, &write_error) {
            (Some(path), _) => format!("Saved to: {}", path.display()),
            (None, Some(err)) => format!("Could not save report: {err}"),
            (None, None) => "Could not save report: unknown error".to_string(),
        };

        let detail_lines = vec![
            format!("Status: {status_label}"),
            format!(
                "Checks: {total_checks} total ({})",
                breakdown_parts.join(", ")
            ),
            persistence_line,
        ];

        GameSetupScanDisplayContent {
            severity,
            status,
            status_label,
            requires_attention,
            total_checks,
            passed_checks,
            warning_checks,
            failed_checks,
            action_required_checks,
            skipped_checks,
            unsupported_checks,
            headline,
            detail_lines,
            report_written,
            report_path,
            report_filename,
            write_error,
            report_body: self.intake.rendered_report.clone(),
        }
    }
}

fn counted(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural}")
    }
}

#[cfg(test)]
#[path = "game_setup_display_tests.rs"]
mod tests;
