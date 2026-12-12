//! Discovery, filename timestamp parsing, and encoding-aware reading for `*-AUTOSCAN.md` reports.
//!
//! This module is the single Rust core owner for listing generated Autoscan Reports across
//! one or more directories (such as `<Installation Root>/Crash Logs` and a configured Custom
//! Scan Folder), extracting structured timestamps from report filenames, and reading report
//! contents with encoding detection through `classic-file-io-core`.

use classic_file_io_core::{EncodingDetector, FileIOCore, FileIOError};
use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Filename suffix matched case-insensitively on discovered Autoscan Reports.
pub const AUTOSCAN_REPORT_SUFFIX: &str = "-AUTOSCAN.md";

/// Structured timestamp parsed from an Autoscan Report filename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReportFilenameTimestamp {
    /// Four-digit year (`1900..=2100`).
    pub year: u16,
    /// Calendar month (`1..=12`).
    pub month: u8,
    /// Calendar day of month (`1..=31`, bounded by the month's length).
    pub day: u8,
    /// Optional `(hour, minute, second)` time-of-day component when present in the filename.
    pub time: Option<(u8, u8, u8)>,
}

impl fmt::Display for ReportFilenameTimestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.time {
            Some((hour, minute, second)) => write!(
                f,
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                self.year, self.month, self.day, hour, minute, second
            ),
            None => write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day),
        }
    }
}

/// Metadata for one discovered `*-AUTOSCAN.md` report file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredReport {
    /// Report filename without directory components.
    pub filename: String,
    /// Full path to the discovered report file.
    pub path: PathBuf,
    /// Structured timestamp parsed from `filename`, when present.
    pub timestamp: Option<ReportFilenameTimestamp>,
    /// File size in bytes.
    pub size_bytes: u64,
    /// Last-modified timestamp from filesystem metadata, when available.
    pub modified: Option<SystemTime>,
}

/// Returns whether `filename` matches `*-AUTOSCAN.md` (ASCII case-insensitive suffix with a
/// non-empty prefix before `-AUTOSCAN.md`).
#[must_use]
pub fn is_autoscan_report_filename(filename: &str) -> bool {
    let suffix_len = AUTOSCAN_REPORT_SUFFIX.len();
    filename.len() > suffix_len
        && filename.is_char_boundary(filename.len() - suffix_len)
        && filename[filename.len() - suffix_len..].eq_ignore_ascii_case(AUTOSCAN_REPORT_SUFFIX)
}

/// Parses a structured timestamp from an Autoscan Report filename.
///
/// Recognizes `YYYY-MM-DD-HH-MM-SS`, `YYYY-MM-DD_HH-MM-SS`, underscore-separated date/time
/// tokens, and `YYYY-MM-DD` date-only fallbacks. Returns `None` when no valid calendar date
/// appears in `filename`.
#[must_use]
pub fn parse_report_filename_timestamp(filename: &str) -> Option<ReportFilenameTimestamp> {
    let parts: Vec<&str> = filename.split(['-', '_', '.']).collect();

    for i in 0..parts.len() {
        let Some(year) = parse_fixed_u16(parts[i], 4) else {
            continue;
        };
        if !(1900..=2100).contains(&year) || i + 2 >= parts.len() {
            continue;
        }

        let Some(month) = parse_fixed_u8(parts[i + 1], 2) else {
            continue;
        };
        if !(1..=12).contains(&month) {
            continue;
        }

        let Some(day) = parse_fixed_u8(parts[i + 2], 2) else {
            continue;
        };
        if day == 0 || day > days_in_month(year, month) {
            continue;
        }

        let time = if i + 5 < parts.len() {
            match (
                parse_fixed_u8(parts[i + 3], 2),
                parse_fixed_u8(parts[i + 4], 2),
                parse_fixed_u8(parts[i + 5], 2),
            ) {
                (Some(hour), Some(minute), Some(second))
                    if hour < 24 && minute < 60 && second < 60 =>
                {
                    Some((hour, minute, second))
                }
                _ => None,
            }
        } else {
            None
        };

        return Some(ReportFilenameTimestamp {
            year,
            month,
            day,
            time,
        });
    }

    None
}

/// Discovers `*-AUTOSCAN.md` report files non-recursively across one or more directories.
///
/// - Filters strictly on the case-insensitive `-AUTOSCAN.md` suffix, excluding arbitrary
///   `.md` files and directories.
/// - Deduplicates paths across directories using canonicalized path identity when available.
/// - Skips missing or unreadable directories without error.
/// - Sorts results newest-first by `modified` time, tie-broken by `filename` descending.
#[must_use]
pub fn discover_reports<I, P>(directories: I) -> Vec<DiscoveredReport>
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    let mut reports = Vec::new();
    let mut seen = HashSet::new();

    for directory in directories {
        let Ok(read_dir) = std::fs::read_dir(directory.as_ref()) else {
            continue;
        };

        for entry in read_dir.flatten() {
            let filename = entry.file_name().to_string_lossy().into_owned();
            if !is_autoscan_report_filename(&filename) {
                continue;
            }

            let path = entry.path();
            let Ok(metadata) = std::fs::metadata(&path) else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }

            if !seen.insert(dedup_key(&path)) {
                continue;
            }

            let timestamp = parse_report_filename_timestamp(&filename);
            let size_bytes = metadata.len();
            let modified = metadata.modified().ok();

            reports.push(DiscoveredReport {
                filename,
                path,
                timestamp,
                size_bytes,
                modified,
            });
        }
    }

    reports.sort_by(|left, right| {
        right
            .modified
            .cmp(&left.modified)
            .then_with(|| right.filename.cmp(&left.filename))
    });

    reports
}

/// Asynchronously reads an Autoscan Report file with encoding detection via `classic-file-io-core`.
///
/// Decodes UTF-8 (including UTF-8 BOM) and falls back to Windows-1252 for legacy files.
///
/// # Errors
///
/// Returns [`FileIOError`] when the file cannot be read.
pub async fn read_report_file(path: &Path) -> Result<String, FileIOError> {
    let io = FileIOCore::new("utf-8", "ignore", 4, 8);
    io.read_file(path).await
}

/// Synchronously reads an Autoscan Report file with encoding detection via `classic-file-io-core`.
///
/// Decodes UTF-8 (including UTF-8 BOM) and falls back to Windows-1252 for legacy files.
///
/// # Errors
///
/// Returns [`FileIOError`] when the file cannot be read.
pub fn read_report_file_sync(path: &Path) -> Result<String, FileIOError> {
    let bytes = std::fs::read(path)?;
    let encoding = EncodingDetector::new().detect(&bytes);
    let (decoded, _, _) = encoding.decode(&bytes);
    Ok(decoded.into_owned())
}

fn dedup_key(path: &Path) -> String {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        canonical.to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        canonical.to_string_lossy().into_owned()
    }
}

fn parse_fixed_u16(token: &str, width: usize) -> Option<u16> {
    if token.len() == width && token.bytes().all(|b| b.is_ascii_digit()) {
        token.parse().ok()
    } else {
        None
    }
}

fn parse_fixed_u8(token: &str, width: usize) -> Option<u8> {
    if token.len() == width && token.bytes().all(|b| b.is_ascii_digit()) {
        token.parse().ok()
    } else {
        None
    }
}

const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

#[cfg(test)]
#[path = "report_discovery_tests.rs"]
mod tests;
