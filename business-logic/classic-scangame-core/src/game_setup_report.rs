//! Game Files scan Markdown report assembly and writing.
//!
//! Kept in a separate module from `game_setup_intake.rs` so Game Setup Intake remains
//! strictly read-only (`tests/game_setup_intake_read_only.rs`).

use crate::game_setup_intake::{GameSetupIntakeResult, GameSetupIntakeStatus};
use chrono::{DateTime, Local};
use classic_file_io_core::{FileIOCore, FileIOError};
use std::path::{Path, PathBuf};

/// Written Game Files scan Markdown report metadata and content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenGameSetupReport {
    /// Full path to `<Installation Root>/Crash Logs/GameFiles-YYYY-MM-DD-HH-MM-SS-AUTOSCAN.md`.
    pub path: PathBuf,
    /// Canonical hyphenated report filename.
    pub filename: String,
    /// Assembled Markdown content written to disk.
    pub content: String,
    /// Whether the underlying intake result requires user attention.
    pub requires_attention: bool,
    /// Total number of Game Setup Checks included in the report.
    pub total_checks: usize,
}

/// Error returned when writing a Game Files scan report fails.
#[derive(Debug, thiserror::Error)]
pub enum GameSetupReportError {
    /// Creating `<Installation Root>/Crash Logs` failed.
    #[error("Failed to create Crash Logs directory {path}: {source}")]
    CreateDirectory {
        /// The `Crash Logs` directory path that could not be created.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },
    /// Writing the report via `classic-file-io-core` failed.
    #[error("Failed to write Game Files scan report {path}: {source}")]
    WriteReport {
        /// Target report file path.
        path: PathBuf,
        /// Underlying file I/O error.
        #[source]
        source: FileIOError,
    },
}

impl GameSetupIntakeResult {
    /// Returns whether this Game Setup Intake result requires user attention.
    ///
    /// Evaluates to `true` when any check failed or fatal error occurred (`has_errors()`),
    /// when `status != GameSetupIntakeStatus::Ready`, or when any required user action is
    /// present (`!actions.is_empty()`).
    #[must_use]
    pub fn requires_attention(&self) -> bool {
        requires_attention(self)
    }
}

/// Returns whether a Game Setup Intake result requires user attention.
///
/// Evaluates to `true` when `result.has_errors() || result.status != GameSetupIntakeStatus::Ready || !result.actions.is_empty()`.
#[must_use]
pub fn requires_attention(result: &GameSetupIntakeResult) -> bool {
    result.has_errors()
        || result.status != GameSetupIntakeStatus::Ready
        || !result.actions.is_empty()
}

/// Formats the canonical hyphenated Game Files scan report filename:
/// `GameFiles-YYYY-MM-DD-HH-MM-SS-AUTOSCAN.md`.
#[must_use]
pub fn game_setup_report_filename(timestamp: DateTime<Local>) -> String {
    format!(
        "GameFiles-{}-AUTOSCAN.md",
        timestamp.format("%Y-%m-%d-%H-%M-%S")
    )
}

/// Assembles the `# Game Files Scan Report` Markdown document for `result`.
#[must_use]
pub fn assemble_game_setup_report_markdown(
    result: &GameSetupIntakeResult,
    timestamp: DateTime<Local>,
) -> String {
    let status_label = if requires_attention(result) {
        "Issues Found"
    } else {
        "All Clear"
    };
    let date = timestamp.format("%Y-%m-%dT%H:%M:%S");
    let body = result.rendered_report.trim_end_matches(['\r', '\n']);

    if body.is_empty() {
        format!(
            "# Game Files Scan Report\n\n\
             **Date**: {date}\n\
             **Checks**: {}\n\
             **Status**: {status_label}\n\n\
             ---\n",
            result.total_checks(),
        )
    } else {
        format!(
            "# Game Files Scan Report\n\n\
             **Date**: {date}\n\
             **Checks**: {}\n\
             **Status**: {status_label}\n\n\
             ---\n\n\
             {body}\n",
            result.total_checks(),
        )
    }
}

/// Assembles and writes a Game Files scan report into `<installation_root>/Crash Logs` using
/// the current local time.
///
/// # Errors
///
/// Returns [`GameSetupReportError`] if the `Crash Logs` folder cannot be created or the file
/// write via `classic-file-io-core` fails.
pub async fn write_game_setup_report(
    installation_root: &Path,
    result: &GameSetupIntakeResult,
) -> Result<WrittenGameSetupReport, GameSetupReportError> {
    write_game_setup_report_at(installation_root, result, Local::now()).await
}

/// Assembles and writes a Game Files scan report into `<installation_root>/Crash Logs` using
/// an explicit `timestamp`.
///
/// # Errors
///
/// Returns [`GameSetupReportError`] if the `Crash Logs` folder cannot be created or the file
/// write via `classic-file-io-core` fails.
pub async fn write_game_setup_report_at(
    installation_root: &Path,
    result: &GameSetupIntakeResult,
    timestamp: DateTime<Local>,
) -> Result<WrittenGameSetupReport, GameSetupReportError> {
    let crash_logs_dir = installation_root.join("Crash Logs");
    tokio::fs::create_dir_all(&crash_logs_dir)
        .await
        .map_err(|source| GameSetupReportError::CreateDirectory {
            path: crash_logs_dir.clone(),
            source,
        })?;

    let filename = game_setup_report_filename(timestamp);
    let path = crash_logs_dir.join(&filename);
    let content = assemble_game_setup_report_markdown(result, timestamp);

    let io = FileIOCore::new("utf-8", "ignore", 4, 8);
    io.write_file(&path, &content)
        .await
        .map_err(|source| GameSetupReportError::WriteReport {
            path: path.clone(),
            source,
        })?;

    Ok(WrittenGameSetupReport {
        path,
        filename,
        content,
        requires_attention: requires_attention(result),
        total_checks: result.total_checks(),
    })
}

#[cfg(test)]
#[path = "game_setup_report_tests.rs"]
mod tests;
