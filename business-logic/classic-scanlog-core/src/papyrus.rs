//! Live Papyrus Monitor for `Papyrus.0.log` tailing and script telemetry.
//!
//! This module provides stateful polling for `Papyrus.0.log` files, tracking dumps, stacks,
//! warnings, errors, and processed line counts across waiting, attachment, rotation, deletion,
//! and non-fatal read-error recovery.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MonitorState {
    /// Before any poll has observed the target file or its absence.
    Initial,
    /// Target file has been observed absent (or removed while monitoring). Attaches from byte 0
    /// once the file appears. `reported` suppresses duplicate `Waiting` events until interrupted
    /// by attachment or a non-fatal `ReadError`.
    Waiting { reported: bool },
    /// Attached to an existing `Papyrus.0.log` at `last_position`.
    Attached,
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
    state: MonitorState,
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
            state: MonitorState::Initial,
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
            Err(err) => return self.read_error(err.to_string()),
        };

        let metadata = match file.metadata() {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == ErrorKind::NotFound => return self.handle_not_found(),
            Err(err) => return self.read_error(err.to_string()),
        };

        if metadata.is_dir() {
            return self.read_error(format!(
                "Target Papyrus log path is a directory: {}",
                self.log_path.display()
            ));
        }

        if self.state != MonitorState::Attached {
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
            return self.read_error(err.to_string());
        }

        let mut buffer = Vec::new();
        if let Err(err) = file.read_to_end(&mut buffer) {
            return self.read_error(err.to_string());
        }

        if buffer.is_empty() {
            return None;
        }

        self.last_position = self.last_position.saturating_add(buffer.len() as u64);
        self.stats.last_modified = metadata.modified().ok();
        let completed_lines =
            process_complete_lines(&mut self.partial_line, &buffer, &mut self.stats);
        if completed_lines == 0 {
            return None;
        }

        Some(PapyrusPollEvent::Updated {
            stats: self.stats.clone(),
        })
    }

    fn read_error(&mut self, message: String) -> Option<PapyrusPollEvent> {
        if let MonitorState::Waiting { reported } = &mut self.state {
            *reported = false;
        }
        Some(PapyrusPollEvent::ReadError(message))
    }

    fn handle_not_found(&mut self) -> Option<PapyrusPollEvent> {
        match self.state {
            MonitorState::Attached => {
                self.state = MonitorState::Waiting { reported: true };
                self.stats = PapyrusStats::new();
                self.last_position = 0;
                self.partial_line.clear();
                Some(PapyrusPollEvent::Waiting)
            }
            MonitorState::Initial | MonitorState::Waiting { reported: false } => {
                self.state = MonitorState::Waiting { reported: true };
                Some(PapyrusPollEvent::Waiting)
            }
            MonitorState::Waiting { reported: true } => None,
        }
    }

    fn attach_open_file(
        &mut self,
        file: &mut File,
        metadata: &std::fs::Metadata,
    ) -> Option<PapyrusPollEvent> {
        if matches!(self.state, MonitorState::Waiting { .. }) {
            let (stats, last_position, partial_line) = match read_from_start(file, metadata) {
                Ok(parsed) => parsed,
                Err(err) => return self.read_error(err.to_string()),
            };

            self.stats = stats;
            self.last_position = last_position;
            self.partial_line = partial_line;
            self.state = MonitorState::Attached;
            return Some(PapyrusPollEvent::Attached {
                stats: self.stats.clone(),
            });
        }

        let mut stats = PapyrusStats::new();
        stats.last_modified = metadata.modified().ok();
        self.stats = stats;
        self.last_position = metadata.len();
        self.partial_line.clear();
        self.state = MonitorState::Attached;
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

#[cfg(test)]
#[path = "papyrus_tests.rs"]
mod tests;
