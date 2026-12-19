//! Papyrus log monitoring and analysis
//!
//! This module provides functionality for monitoring and analyzing Papyrus logs in real-time.
//! It tracks various statistics including dumps, stacks, warnings, and errors, with support
//! for continuous "tail -f" style monitoring.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use thiserror::Error;

/// Errors that can occur during Papyrus log analysis
#[derive(Debug, Error)]
pub enum PapyrusError {
    /// I/O error reading log file
    #[error("Failed to read Papyrus log: {0}")]
    IoError(#[from] std::io::Error),

    /// Log file not found
    #[error("Papyrus log file not found at: {0}")]
    LogNotFound(PathBuf),

    /// Encoding detection failed
    #[error("Failed to detect file encoding")]
    EncodingError,
}

/// Statistics collected from Papyrus logs
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PapyrusStats {
    /// Number of "Dumping Stacks" entries (plural)
    pub dumps: usize,

    /// Number of "Dumping Stack" entries (singular)
    pub stacks: usize,

    /// Number of warning messages
    pub warnings: usize,

    /// Number of error messages
    pub errors: usize,

    /// Last modified timestamp of the log file
    pub last_modified: Option<SystemTime>,

    /// Total lines processed
    pub lines_processed: usize,
}

impl PapyrusStats {
    /// Create a new empty statistics instance
    pub fn new() -> Self {
        Self::default()
    }

    /// Calculate the dumps to stacks ratio
    ///
    /// Returns 0.0 if there are no dumps or stacks
    pub fn dumps_to_stacks_ratio(&self) -> f64 {
        if self.dumps == 0 || self.stacks == 0 {
            0.0
        } else {
            self.dumps as f64 / self.stacks as f64
        }
    }

    /// Update statistics by processing a single new line
    ///
    /// This is used for incremental updates during "tail -f" style monitoring
    pub fn process_line(&mut self, line: &str) {
        self.lines_processed += 1;

        if line.contains("Dumping Stacks") {
            // Plural - multiple stacks dumped
            self.dumps += 1;
        } else if line.contains("Dumping Stack") {
            // Singular - single stack
            self.stacks += 1;
        }

        if line.contains(" warning: ") {
            self.warnings += 1;
        }

        if line.contains(" error: ") {
            self.errors += 1;
        }
    }
}

/// Lifecycle and telemetry events emitted by [`PapyrusMonitor::poll_once`].
#[derive(Debug, Clone, PartialEq)]
pub enum PapyrusPollEvent {
    /// Target `Papyrus.0.log` does not exist yet (emitted once until it appears) or was removed
    /// while monitoring.
    Waiting,
    /// Successfully attached to `Papyrus.0.log` (at EOF when pre-existing, or from byte 0 when
    /// created after waiting).
    Attached {
        /// Snapshot of counters right after attaching.
        stats: PapyrusStats,
    },
    /// One or more complete lines were appended to `Papyrus.0.log`.
    Updated {
        /// Cumulative counters after processing the newly completed lines.
        stats: PapyrusStats,
    },
    /// `Papyrus.0.log` shrank (rotated or truncated); counters were reset and re-read from byte 0.
    Rotated {
        /// Fresh counters after re-reading the rotated log from byte 0.
        stats: PapyrusStats,
    },
    /// Non-fatal I/O error inspecting or reading `Papyrus.0.log`; prior attached state is
    /// preserved so later polls recover automatically once readable.
    ReadError(String),
}

/// Stateful live **Papyrus Monitor** for a single `Papyrus.0.log` file.
///
/// Owns waiting, initial EOF vs. create-after-wait attachment, raw-byte cursor tracking,
/// incomplete trailing-line buffering, shrink-based rotation detection, deletion reset, and
/// non-fatal read error reporting behind [`PapyrusMonitor::poll_once`].
#[derive(Debug)]
pub struct PapyrusMonitor {
    log_path: PathBuf,
    stats: PapyrusStats,
    last_position: u64,
    partial_line: Vec<u8>,
    attached: bool,
    was_waiting: bool,
    reported_waiting: bool,
}

impl PapyrusMonitor {
    /// Creates a new `PapyrusMonitor` targeting `log_path`.
    #[must_use]
    pub fn new(log_path: PathBuf) -> Self {
        Self {
            log_path,
            stats: PapyrusStats::new(),
            last_position: 0,
            partial_line: Vec::new(),
            attached: false,
            was_waiting: false,
            reported_waiting: false,
        }
    }

    /// Returns the target `Papyrus.0.log` path being monitored.
    #[must_use]
    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    /// Returns the latest collected [`PapyrusStats`].
    #[must_use]
    pub fn stats(&self) -> &PapyrusStats {
        &self.stats
    }

    /// Executes one synchronous poll step against the target `Papyrus.0.log` file.
    ///
    /// Opens the target file at most once per poll and inspects metadata directly on the open
    /// handle. Returns `None` when no observable state change occurred.
    pub fn poll_once(&mut self) -> Option<PapyrusPollEvent> {
        let mut file = match File::open(&self.log_path) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::NotFound => return self.handle_not_found(),
            Err(err) => return Some(PapyrusPollEvent::ReadError(err.to_string())),
        };

        let metadata = match file.metadata() {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == ErrorKind::NotFound => return self.handle_not_found(),
            Err(err) => return Some(PapyrusPollEvent::ReadError(err.to_string())),
        };

        if metadata.is_dir() {
            return Some(PapyrusPollEvent::ReadError(format!(
                "Target Papyrus log path is a directory: {}",
                self.log_path.display()
            )));
        }

        if !self.attached {
            return self.attach_open_file(&mut file, &metadata);
        }

        let current_len = metadata.len();
        if current_len < self.last_position {
            return self.rotate_open_file(&mut file, &metadata);
        }
        if current_len == self.last_position {
            return None;
        }

        if let Err(err) = file.seek(SeekFrom::Start(self.last_position)) {
            return Some(PapyrusPollEvent::ReadError(err.to_string()));
        }

        let mut buffer = Vec::new();
        if let Err(err) = file.read_to_end(&mut buffer) {
            return Some(PapyrusPollEvent::ReadError(err.to_string()));
        }

        if buffer.is_empty() {
            return None;
        }

        self.last_position = self.last_position.saturating_add(buffer.len() as u64);
        let completed_lines =
            process_complete_lines(&mut self.partial_line, &buffer, &mut self.stats);
        if completed_lines == 0 {
            return None;
        }

        self.stats.last_modified = metadata.modified().ok();
        Some(PapyrusPollEvent::Updated {
            stats: self.stats.clone(),
        })
    }

    fn handle_not_found(&mut self) -> Option<PapyrusPollEvent> {
        if self.attached {
            self.attached = false;
            self.was_waiting = true;
            self.reported_waiting = true;
            self.stats = PapyrusStats::new();
            self.last_position = 0;
            self.partial_line.clear();
            return Some(PapyrusPollEvent::Waiting);
        }

        self.was_waiting = true;
        if !self.reported_waiting {
            self.reported_waiting = true;
            return Some(PapyrusPollEvent::Waiting);
        }
        None
    }

    fn attach_open_file(
        &mut self,
        file: &mut File,
        metadata: &std::fs::Metadata,
    ) -> Option<PapyrusPollEvent> {
        if self.was_waiting {
            let (stats, last_position, partial_line) = match read_from_start(file, metadata) {
                Ok(parsed) => parsed,
                Err(err) => return Some(PapyrusPollEvent::ReadError(err.to_string())),
            };

            self.stats = stats;
            self.last_position = last_position;
            self.partial_line = partial_line;
            self.attached = true;
            self.reported_waiting = false;
            return Some(PapyrusPollEvent::Attached {
                stats: self.stats.clone(),
            });
        }

        let mut stats = PapyrusStats::new();
        stats.last_modified = metadata.modified().ok();
        self.stats = stats;
        self.last_position = metadata.len();
        self.partial_line.clear();
        self.attached = true;
        self.reported_waiting = false;
        Some(PapyrusPollEvent::Attached {
            stats: self.stats.clone(),
        })
    }

    fn rotate_open_file(
        &mut self,
        file: &mut File,
        metadata: &std::fs::Metadata,
    ) -> Option<PapyrusPollEvent> {
        let (stats, last_position, partial_line) = match read_from_start(file, metadata) {
            Ok(parsed) => parsed,
            Err(err) => return Some(PapyrusPollEvent::ReadError(err.to_string())),
        };

        self.stats = stats;
        self.last_position = last_position;
        self.partial_line = partial_line;
        Some(PapyrusPollEvent::Rotated {
            stats: self.stats.clone(),
        })
    }
}

fn read_from_start(
    file: &mut File,
    metadata: &std::fs::Metadata,
) -> std::io::Result<(PapyrusStats, u64, Vec<u8>)> {
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;

    let mut stats = PapyrusStats::new();
    stats.last_modified = metadata.modified().ok();
    let mut partial_line = Vec::new();
    process_complete_lines(&mut partial_line, &bytes, &mut stats);

    Ok((stats, bytes.len() as u64, partial_line))
}

fn process_complete_lines(
    partial_line: &mut Vec<u8>,
    chunk: &[u8],
    stats: &mut PapyrusStats,
) -> usize {
    if chunk.is_empty() {
        return 0;
    }

    let mut completed = 0;
    let mut start = 0;

    for (idx, &byte) in chunk.iter().enumerate() {
        if byte == b'\n' {
            let segment = &chunk[start..idx];
            if partial_line.is_empty() {
                let trimmed = segment.strip_suffix(b"\r").unwrap_or(segment);
                let line = String::from_utf8_lossy(trimmed);
                stats.process_line(&line);
            } else {
                partial_line.extend_from_slice(segment);
                if partial_line.last() == Some(&b'\r') {
                    partial_line.pop();
                }
                let line = String::from_utf8_lossy(partial_line);
                stats.process_line(&line);
                partial_line.clear();
            }
            completed += 1;
            start = idx + 1;
        }
    }

    if start < chunk.len() {
        partial_line.extend_from_slice(&chunk[start..]);
    }

    completed
}

/// Papyrus log analyzer with support for both one-time analysis and continuous monitoring
pub struct PapyrusAnalyzer {
    /// Path to the Papyrus log file
    log_path: PathBuf,

    /// Current statistics
    stats: PapyrusStats,

    /// Last read position in the file (for tail -f behavior)
    last_position: u64,
}

impl PapyrusAnalyzer {
    /// Create a new Papyrus analyzer for the given log file
    ///
    /// # Arguments
    ///
    /// * `log_path` - Path to the Papyrus.0.log file
    ///
    /// # Returns
    ///
    /// A new `PapyrusAnalyzer` instance
    pub fn new(log_path: PathBuf) -> Self {
        Self {
            log_path,
            stats: PapyrusStats::new(),
            last_position: 0,
        }
    }

    /// Start monitoring from the END of the file (ignore prior history)
    ///
    /// This positions the analyzer at the end of the current file so that
    /// only NEW lines added after this point will be tracked.
    /// This implements true "tail -f" behavior for monitoring sessions.
    ///
    /// # Errors
    ///
    /// Returns error if file doesn't exist or can't be read
    pub fn start_monitoring(&mut self) -> Result<(), PapyrusError> {
        if !self.log_path.exists() {
            return Err(PapyrusError::LogNotFound(self.log_path.clone()));
        }

        // Get current file size and position at end
        let metadata = std::fs::metadata(&self.log_path)?;
        self.last_position = metadata.len();

        // Reset stats (we only care about new activity)
        self.stats = PapyrusStats::new();
        self.stats.last_modified = metadata.modified().ok();

        Ok(())
    }

    /// Check if the log file exists
    pub fn log_exists(&self) -> bool {
        self.log_path.exists()
    }

    /// Get the log file path
    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    /// Get current statistics
    pub fn stats(&self) -> &PapyrusStats {
        &self.stats
    }

    /// Reset statistics and position (start monitoring from beginning)
    pub fn reset(&mut self) {
        self.stats = PapyrusStats::new();
        self.last_position = 0;
    }

    /// Perform a full analysis of the log file from the beginning
    ///
    /// This reads the entire file and calculates statistics.
    ///
    /// # Returns
    ///
    /// `PapyrusStats` containing the collected statistics
    ///
    /// # Errors
    ///
    /// Returns error if:
    /// - Log file doesn't exist
    /// - Failed to read the file
    pub fn analyze_full(&mut self) -> Result<PapyrusStats, PapyrusError> {
        // Check if log exists
        if !self.log_path.exists() {
            return Err(PapyrusError::LogNotFound(self.log_path.clone()));
        }

        // Get file metadata for last modified time
        let metadata = std::fs::metadata(&self.log_path)?;
        self.stats.last_modified = metadata.modified().ok();

        // Read the log file with UTF-8 encoding, ignoring invalid sequences
        let content = std::fs::read_to_string(&self.log_path).or_else(
            |_| -> Result<String, std::io::Error> {
                // If UTF-8 fails, try reading as bytes and convert lossily
                let bytes = std::fs::read(&self.log_path)?;
                Ok(String::from_utf8_lossy(&bytes).to_string())
            },
        )?;

        // Update position to end of file
        self.last_position = content.len() as u64;

        // Reset stats and process all lines
        self.stats.dumps = 0;
        self.stats.stacks = 0;
        self.stats.warnings = 0;
        self.stats.errors = 0;
        self.stats.lines_processed = 0;

        for line in content.lines() {
            self.stats.process_line(line);
        }

        Ok(self.stats.clone())
    }

    /// Read and process only new lines added since last check (tail -f behavior)
    ///
    /// This implements incremental monitoring by only reading new content
    /// that has been appended to the file since the last read.
    ///
    /// # Returns
    ///
    /// Tuple of (new lines added, updated statistics), or None if no changes
    ///
    /// # Errors
    ///
    /// Returns error if:
    /// - Failed to read the file
    /// - File was truncated (size < last_position)
    pub fn check_for_updates(
        &mut self,
    ) -> Result<Option<(Vec<String>, PapyrusStats)>, PapyrusError> {
        if !self.log_path.exists() {
            return Err(PapyrusError::LogNotFound(self.log_path.clone()));
        }

        // Get current file size
        let metadata = std::fs::metadata(&self.log_path)?;
        let current_size = metadata.len();

        // Check if file was modified
        if current_size == self.last_position {
            // No changes
            return Ok(None);
        }

        if current_size < self.last_position {
            // File was truncated or rotated, re-read from beginning
            self.reset();
            return self.analyze_full().map(|stats| Some((vec![], stats)));
        }

        // Read only the new content
        // Use a scoped block to ensure File handle is dropped immediately after read
        let new_content = {
            use std::fs::File;
            use std::io::{Read, Seek, SeekFrom};

            let mut file = File::open(&self.log_path)?;
            file.seek(SeekFrom::Start(self.last_position))?;

            let mut buffer = Vec::new();
            file.read_to_end(&mut buffer)?;
            buffer
            // File handle is automatically dropped here when scope ends
        };

        // Update position
        self.last_position = current_size;

        // Update last modified time
        self.stats.last_modified = metadata.modified().ok();

        // Convert to string and process new lines
        let new_text = String::from_utf8_lossy(&new_content);
        let new_lines: Vec<String> = new_text.lines().map(|s| s.to_string()).collect();

        for line in &new_lines {
            self.stats.process_line(line);
        }

        Ok(Some((new_lines, self.stats.clone())))
    }

    /// Analyze the log file and return formatted summary text
    ///
    /// # Returns
    ///
    /// Formatted string with statistics, or error message if log not found
    pub fn analyze_to_string(&mut self) -> String {
        match self.analyze_full() {
            Ok(stats) => {
                format!(
                    "NUMBER OF DUMPS    : {}\n\
                     NUMBER OF STACKS   : {}\n\
                     DUMPS/STACKS RATIO : {:.3}\n\
                     NUMBER OF WARNINGS : {}\n\
                     NUMBER OF ERRORS   : {}\n\
                     LINES PROCESSED    : {}",
                    stats.dumps,
                    stats.stacks,
                    stats.dumps_to_stacks_ratio(),
                    stats.warnings,
                    stats.errors,
                    stats.lines_processed
                )
            }
            Err(_) => {
                "[!] ERROR : UNABLE TO FIND *Papyrus.0.log* (LOGGING IS DISABLED OR YOU DIDN'T RUN THE GAME)\n\
                 ENABLE PAPYRUS LOGGING MANUALLY OR WITH BETHINI AND START THE GAME TO GENERATE THE LOG FILE\n\
                 BethINi Link | Use Manual Download : https://www.nexusmods.com/site/mods/631?tab=files"
                    .to_string()
            }
        }
    }
}

#[cfg(test)]
#[path = "papyrus_tests.rs"]
mod tests;
