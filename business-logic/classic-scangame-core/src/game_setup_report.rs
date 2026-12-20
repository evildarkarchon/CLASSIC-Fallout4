//! Game Setup Report Markdown assembly and Durable Publication writing.
//!
//! Kept in a separate module from `game_setup_intake.rs` so Game Setup Intake
//! remains strictly read-only (`tests/game_setup_intake_read_only.rs`).

use crate::game_setup_intake::{GameSetupIntakeResult, GameSetupIntakeStatus};
use chrono::{DateTime, Local};
use classic_durable_publication::{Durability, LockPolicy, PublicationError};
use std::path::{Path, PathBuf};

/// Folder name under an **Installation Root** where **Game Setup Reports** are written.
pub const GAME_SETUP_REPORTS_DIR_NAME: &str = "Game Setup Reports";

/// Derives `<installation_root>/Game Setup Reports` without touching the filesystem.
#[must_use]
pub fn game_setup_reports_dir(installation_root: &Path) -> PathBuf {
    installation_root.join(GAME_SETUP_REPORTS_DIR_NAME)
}

/// Written Game Setup Report metadata and content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenGameSetupReport {
    /// Full path to `<Installation Root>/Game Setup Reports/GameFiles-YYYY-MM-DD-HH-MM-SS.md`.
    pub path: PathBuf,
    /// Canonical hyphenated report filename (`GameFiles-YYYY-MM-DD-HH-MM-SS.md`).
    pub filename: String,
    /// Assembled Markdown content written to disk.
    pub content: String,
    /// Whether the underlying intake result requires user attention.
    pub requires_attention: bool,
    /// Total number of Game Setup Checks included in the report.
    pub total_checks: usize,
}

/// Error returned when writing a Game Setup Report fails.
#[derive(Debug, thiserror::Error)]
pub enum GameSetupReportError {
    /// Creating `<Installation Root>/Game Setup Reports` failed.
    #[error("Failed to create Game Setup Reports directory {path}: {source}")]
    CreateDirectory {
        /// The `Game Setup Reports` directory path that could not be created.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },
    /// Publishing the report through Durable Publication failed.
    #[error("Failed to write Game Files scan report {path}: {source}")]
    WriteReport {
        /// Target report file path.
        path: PathBuf,
        /// Underlying publication error.
        #[source]
        source: Box<PublicationError>,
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

/// Formats the canonical hyphenated Game Setup Report filename:
/// `GameFiles-YYYY-MM-DD-HH-MM-SS.md`.
#[must_use]
pub fn game_setup_report_filename(timestamp: DateTime<Local>) -> String {
    format!("GameFiles-{}.md", timestamp.format("%Y-%m-%d-%H-%M-%S"))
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

    let mut report = format!(
        "# Game Files Scan Report\n\n\
         **Date**: {date}\n\
         **Checks**: {}\n\
         **Status**: {status_label}\n\n\
         ---\n",
        result.total_checks(),
    );
    if !body.is_empty() {
        report.push('\n');
        report.push_str(body);
        report.push('\n');
    }
    report
}

/// Synchronously assembles and writes a Game Setup Report into
/// `<installation_root>/Game Setup Reports` using the current local time via
/// Durable Publication.
///
/// # Errors
///
/// Returns [`GameSetupReportError`] if `Game Setup Reports` cannot be created or
/// Durable Publication fails.
pub fn write_game_setup_report_sync(
    installation_root: &Path,
    result: &GameSetupIntakeResult,
) -> Result<WrittenGameSetupReport, GameSetupReportError> {
    write_game_setup_report_at_sync(installation_root, result, Local::now())
}

/// Synchronously assembles and writes a Game Setup Report into
/// `<installation_root>/Game Setup Reports` using an explicit `timestamp` via
/// Durable Publication.
///
/// # Errors
///
/// Returns [`GameSetupReportError`] if `Game Setup Reports` cannot be created or
/// Durable Publication fails.
pub fn write_game_setup_report_at_sync(
    installation_root: &Path,
    result: &GameSetupIntakeResult,
    timestamp: DateTime<Local>,
) -> Result<WrittenGameSetupReport, GameSetupReportError> {
    let reports_dir = game_setup_reports_dir(installation_root);
    std::fs::create_dir_all(&reports_dir).map_err(|source| {
        GameSetupReportError::CreateDirectory {
            path: reports_dir.clone(),
            source,
        }
    })?;

    let filename = game_setup_report_filename(timestamp);
    let path = reports_dir.join(&filename);
    let content = assemble_game_setup_report_markdown(result, timestamp);

    let publication =
        classic_durable_publication::publish(&path, content.as_bytes(), &LockPolicy::none())
            .map_err(|source| GameSetupReportError::WriteReport {
                path: path.clone(),
                source: Box::new(source),
            })?;

    if let Durability::Unknown(source) = publication.into_durability() {
        log::warn!(
            "Game Setup Report '{}' was published but namespace durability could not be confirmed: {source}",
            path.display()
        );
    }

    Ok(WrittenGameSetupReport {
        path,
        filename,
        content,
        requires_attention: requires_attention(result),
        total_checks: result.total_checks(),
    })
}

/// Assembles and writes a Game Setup Report into `<installation_root>/Game Setup Reports`
/// using the current local time via Durable Publication.
///
/// # Errors
///
/// Returns [`GameSetupReportError`] if the `Game Setup Reports` folder cannot be created
/// or Durable Publication fails.
pub async fn write_game_setup_report(
    installation_root: &Path,
    result: &GameSetupIntakeResult,
) -> Result<WrittenGameSetupReport, GameSetupReportError> {
    write_game_setup_report_at(installation_root, result, Local::now()).await
}

/// Assembles and writes a Game Setup Report into `<installation_root>/Game Setup Reports`
/// using an explicit `timestamp` via Durable Publication.
///
/// # Errors
///
/// Returns [`GameSetupReportError`] if the `Game Setup Reports` folder cannot be created
/// or Durable Publication fails.
pub async fn write_game_setup_report_at(
    installation_root: &Path,
    result: &GameSetupIntakeResult,
    timestamp: DateTime<Local>,
) -> Result<WrittenGameSetupReport, GameSetupReportError> {
    let root = installation_root.to_path_buf();
    let result = result.clone();
    tokio::task::spawn_blocking(move || write_game_setup_report_at_sync(&root, &result, timestamp))
        .await
        .map_err(|err| GameSetupReportError::CreateDirectory {
            path: game_setup_reports_dir(installation_root),
            source: std::io::Error::other(format!("Game Setup Report write task panicked: {err}")),
        })?
}

#[cfg(test)]
#[path = "game_setup_report_tests.rs"]
mod tests;
