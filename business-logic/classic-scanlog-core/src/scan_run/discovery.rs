//! Crate-private Crash Log discovery for Standard and Targeted Scan Runs.
//!
//! Leaf module in the `scan_run` DAG (depends only on `super::types`, crate-internal
//! `error`, and `simplified_logs`). Returns [`CrashLogScanDiscoveryResult`] directly,
//! observes cooperative [`Cancellation`], and enforces Simplified Logs exclusion
//! unconditionally for both Standard and Targeted discovery.

use super::types::{
    Cancellation, CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource,
    CrashLogScanRejectedInput, Request, StandardRequest, TargetedRequest,
};
use crate::error::{Result, ScanLogError};
use crate::simplified_logs::{canonical_simplified_logs_directory, is_inside_simplified_logs};
use classic_scangame_core::resolve_xse_folder_for_scan_with_registry;
use classic_version_registry_core::VersionRegistry;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tokio::fs;
use tracing::debug;

/// File pattern for standard crash log files.
const CRASH_LOG_PATTERN: &str = "crash-*.log";

/// File pattern for AUTOSCAN report files generated during crash analysis.
const CRASH_AUTOSCAN_PATTERN: &str = "crash-*-AUTOSCAN.md";

/// Rejection reason for a Targeted input inside the Simplified Logs folder.
const SIMPLIFIED_LOGS_REJECTION: &str =
    "path is inside Simplified Logs, which holds Simplify Logs copies rather than Crash Logs";

fn discovery_io_error(message: impl Into<String>) -> ScanLogError {
    ScanLogError::IoError(std::io::Error::other(message.into()))
}

/// Builds a `glob` pattern that matches `components` beneath `dir`, treating
/// every character of `dir` literally.
///
/// Configured directories such as `D:\[Modding]\CLASSIC` are data, not
/// patterns: left unescaped, a balanced `[...]` becomes a character class that
/// matches nothing and a lone `[` makes the whole pattern invalid. Only the
/// `components` (for example `**` or [`CRASH_LOG_PATTERN`]) keep their glob
/// meaning. They are joined with the platform separator, skipping it where the
/// pattern already ends in one (a drive root) or is still empty (a relative
/// empty base folder), so the result matches what `Path::join` would build.
fn literal_dir_glob(dir: &Path, components: &[&str]) -> String {
    let mut pattern = glob::Pattern::escape(dir.to_string_lossy().as_ref());
    for component in components {
        if !pattern.is_empty() && !pattern.ends_with(std::path::is_separator) {
            pattern.push(std::path::MAIN_SEPARATOR);
        }
        pattern.push_str(component);
    }
    pattern
}

/// Returns the most useful path for a failure while discovering the requested source.
pub(super) fn discovery_relevant_path(request: &Request) -> Option<PathBuf> {
    match request {
        Request::Standard(standard) => Some(standard.source.base_directory.clone()),
        Request::Targeted(targeted) => targeted.source.inputs.first().cloned(),
    }
}

/// Discovers the complete accepted Crash Log set, returning `None` when
/// cancellation wins before the discovery result is committed.
pub(super) async fn discover_scan_source(
    request: &Request,
    version_registry: &VersionRegistry,
    cancellation: &Cancellation,
) -> Result<Option<CrashLogScanDiscoveryResult>> {
    match request {
        Request::Standard(standard) => {
            discover_standard(standard, version_registry, cancellation).await
        }
        Request::Targeted(targeted) => Ok(discover_targeted(targeted, cancellation).await),
    }
}

async fn discover_standard(
    standard: &StandardRequest,
    version_registry: &VersionRegistry,
    cancellation: &Cancellation,
) -> Result<Option<CrashLogScanDiscoveryResult>> {
    let configuration = &standard.configuration;
    let source = &standard.source;
    let xse_folder = resolve_xse_folder_for_scan_with_registry(
        &configuration.installation_root,
        configuration.game.as_str(),
        &configuration.game_version,
        source.configured_documents_root.as_deref(),
        version_registry,
    );
    // Simplified Logs holds `-simple` copies whose names still match `crash-*.log`.
    // Scanning that folder would analyze each copy as a new Crash Log and
    // simplify it again, so a Custom Scan Folder there is skipped (audit S7).
    let custom_scan_directory = source.custom_scan_directory.clone().filter(|directory| {
        let inside = is_inside_simplified_logs(&configuration.installation_root, directory);
        if inside {
            tracing::warn!(
                "Skipping Custom Scan Folder {}: it is inside Simplified Logs",
                directory.display()
            );
        }
        !inside
    });

    let Some(logs) = collect_standard_logs(
        &source.base_directory,
        xse_folder.as_deref(),
        custom_scan_directory.as_deref(),
        cancellation,
    )
    .await?
    else {
        return Ok(None);
    };
    if cancellation.is_cancelled() {
        return Ok(None);
    }

    let mut searched_locations = vec![
        source.base_directory.clone(),
        source.base_directory.join("Crash Logs"),
    ];
    if let Some(custom) = custom_scan_directory {
        searched_locations.push(custom);
    }
    if let Some(docs) = &source.configured_documents_root {
        searched_locations.push(docs.clone());
    }

    Ok(Some(CrashLogScanDiscoveryResult {
        source: CrashLogScanDiscoverySource::Standard,
        accepted_logs: logs,
        rejected_inputs: Vec::new(),
        searched_locations,
    }))
}

async fn collect_standard_logs(
    base_folder: &Path,
    xse_folder: Option<&Path>,
    custom_folder: Option<&Path>,
    cancellation: &Cancellation,
) -> Result<Option<Vec<PathBuf>>> {
    debug!("Starting log collection workflow");

    let crash_logs_dir = base_folder.join("Crash Logs");
    let pastebin_dir = crash_logs_dir.join("Pastebin");

    // Step 1: Ensure directories exist
    if !ensure_directories(&crash_logs_dir, &pastebin_dir, cancellation).await? {
        return Ok(None);
    }

    // Step 2: Move logs and AUTOSCAN reports from base folder
    let Some(logs_moved) = move_files(
        base_folder,
        &crash_logs_dir,
        CRASH_LOG_PATTERN,
        cancellation,
    )
    .await?
    else {
        return Ok(None);
    };
    let Some(reports_moved) = move_files(
        base_folder,
        &crash_logs_dir,
        CRASH_AUTOSCAN_PATTERN,
        cancellation,
    )
    .await?
    else {
        return Ok(None);
    };
    let moved = logs_moved + reports_moved;
    if moved > 0 {
        debug!("Organized {} files into Crash Logs directory", moved);
    }

    // Step 3: Copy logs from XSE folder
    let Some(copied) =
        copy_files(xse_folder, &crash_logs_dir, CRASH_LOG_PATTERN, cancellation).await?
    else {
        return Ok(None);
    };
    if copied > 0 {
        debug!("Retrieved {} crash logs from game directory", copied);
    }

    // Step 4: Collect all crash log paths
    let Some(crash_files) =
        collect_crash_logs(&crash_logs_dir, custom_folder, cancellation).await?
    else {
        return Ok(None);
    };

    debug!(
        "Log collection complete: {} crash logs ready for processing",
        crash_files.len()
    );

    Ok(Some(crash_files))
}

async fn ensure_directories(
    crash_logs_dir: &Path,
    pastebin_dir: &Path,
    cancellation: &Cancellation,
) -> Result<bool> {
    if cancellation.is_cancelled() {
        return Ok(false);
    }

    fs::create_dir_all(crash_logs_dir).await.map_err(|error| {
        discovery_io_error(format!(
            "Failed to create Crash Logs directory at {}: {}",
            crash_logs_dir.display(),
            error
        ))
    })?;
    if cancellation.is_cancelled() {
        return Ok(false);
    }

    fs::create_dir_all(pastebin_dir).await.map_err(|error| {
        discovery_io_error(format!(
            "Failed to create Pastebin directory at {}: {}",
            pastebin_dir.display(),
            error
        ))
    })?;
    if cancellation.is_cancelled() {
        return Ok(false);
    }

    debug!("Ensured directory structure exists");
    Ok(true)
}

async fn move_files(
    source_dir: &Path,
    target_dir: &Path,
    pattern: &str,
    cancellation: &Cancellation,
) -> Result<Option<usize>> {
    let mut moved_count = 0;

    if cancellation.is_cancelled() {
        return Ok(None);
    }
    if !source_dir.exists() {
        return Ok(Some(0));
    }

    let pattern_str = literal_dir_glob(source_dir, &[pattern]);
    for entry in glob::glob(&pattern_str).map_err(|error| {
        discovery_io_error(format!("Invalid glob pattern '{}': {}", pattern, error))
    })? {
        // Yield only between glob entries so cancellation never interrupts
        // an in-flight filesystem mutation.
        tokio::task::yield_now().await;
        if cancellation.is_cancelled() {
            return Ok(None);
        }
        let source_path = entry
            .map_err(|error| discovery_io_error(format!("Failed to read glob entry: {}", error)))?;

        if let Some(filename) = source_path.file_name() {
            let target_path = target_dir.join(filename);
            if !target_path.exists() {
                fs::rename(&source_path, &target_path)
                    .await
                    .map_err(|error| {
                        discovery_io_error(format!(
                            "Failed to move {} to {}: {}",
                            source_path.display(),
                            target_path.display(),
                            error
                        ))
                    })?;
                moved_count += 1;
                debug!(
                    "Moved: {} -> {}",
                    source_path.display(),
                    target_path.display()
                );
                if cancellation.is_cancelled() {
                    return Ok(None);
                }
            }
        }
    }

    if cancellation.is_cancelled() {
        Ok(None)
    } else {
        Ok(Some(moved_count))
    }
}

async fn copy_files(
    source_dir: Option<&Path>,
    target_dir: &Path,
    pattern: &str,
    cancellation: &Cancellation,
) -> Result<Option<usize>> {
    let mut copied_count = 0;

    if cancellation.is_cancelled() {
        return Ok(None);
    }
    let source_dir = match source_dir {
        Some(dir) if dir.exists() && dir.is_dir() => dir,
        _ => return Ok(Some(0)),
    };

    let pattern_str = literal_dir_glob(source_dir, &[pattern]);
    for entry in glob::glob(&pattern_str).map_err(|error| {
        discovery_io_error(format!("Invalid glob pattern '{}': {}", pattern, error))
    })? {
        // Yield only between glob entries so cancellation never interrupts
        // an in-flight filesystem mutation.
        tokio::task::yield_now().await;
        if cancellation.is_cancelled() {
            return Ok(None);
        }
        let source_path = entry
            .map_err(|error| discovery_io_error(format!("Failed to read glob entry: {}", error)))?;

        if let Some(filename) = source_path.file_name() {
            let target_path = target_dir.join(filename);
            if !target_path.exists() {
                fs::copy(&source_path, &target_path)
                    .await
                    .map_err(|error| {
                        discovery_io_error(format!(
                            "Failed to copy {} to {}: {}",
                            source_path.display(),
                            target_path.display(),
                            error
                        ))
                    })?;
                copied_count += 1;
                debug!(
                    "Copied: {} -> {}",
                    source_path.display(),
                    target_path.display()
                );
                if cancellation.is_cancelled() {
                    return Ok(None);
                }
            }
        }
    }

    if cancellation.is_cancelled() {
        Ok(None)
    } else {
        Ok(Some(copied_count))
    }
}

async fn collect_crash_logs(
    crash_logs_dir: &Path,
    custom_folder: Option<&Path>,
    cancellation: &Cancellation,
) -> Result<Option<Vec<PathBuf>>> {
    let mut crash_files = Vec::new();

    if cancellation.is_cancelled() {
        return Ok(None);
    }

    // Collect from Crash Logs directory (recursively)
    if crash_logs_dir.exists() {
        let pattern_str = literal_dir_glob(crash_logs_dir, &["**", CRASH_LOG_PATTERN]);
        for entry in glob::glob(&pattern_str)
            .map_err(|error| discovery_io_error(format!("Invalid glob pattern: {}", error)))?
        {
            tokio::task::yield_now().await;
            if cancellation.is_cancelled() {
                return Ok(None);
            }
            let path = entry.map_err(|error| {
                discovery_io_error(format!("Failed to read glob entry: {}", error))
            })?;
            crash_files.push(path);
        }
    }

    // Collect from custom folder if configured (non-recursive)
    if let Some(custom_folder) = custom_folder
        && custom_folder.exists()
        && custom_folder.is_dir()
    {
        let pattern_str = literal_dir_glob(custom_folder, &[CRASH_LOG_PATTERN]);
        for entry in glob::glob(&pattern_str)
            .map_err(|error| discovery_io_error(format!("Invalid glob pattern: {}", error)))?
        {
            tokio::task::yield_now().await;
            if cancellation.is_cancelled() {
                return Ok(None);
            }
            let path = entry.map_err(|error| {
                discovery_io_error(format!("Failed to read glob entry: {}", error))
            })?;
            crash_files.push(path);
        }
    }

    debug!("Collected {} crash log files", crash_files.len());
    if cancellation.is_cancelled() {
        Ok(None)
    } else {
        Ok(Some(crash_files))
    }
}

/// Resolves Targeted inputs while unconditionally excluding the installation's
/// Simplified Logs folder and observing cooperative cancellation.
async fn discover_targeted(
    targeted: &TargetedRequest,
    cancellation: &Cancellation,
) -> Option<CrashLogScanDiscoveryResult> {
    let excluded = canonical_simplified_logs_directory(&targeted.configuration.installation_root);
    let is_excluded = |canonical: &Path| {
        excluded
            .as_deref()
            .is_some_and(|directory| canonical.starts_with(directory))
    };

    let mut accepted_logs = Vec::new();
    let mut rejected_inputs = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    if cancellation.is_cancelled() {
        return None;
    }

    for input in &targeted.source.inputs {
        if cancellation.is_cancelled() {
            return None;
        }
        if !input.exists() {
            rejected_inputs.push(CrashLogScanRejectedInput {
                reason: "path does not exist".to_string(),
                path: input.clone(),
            });
            if cancellation.is_cancelled() {
                return None;
            }
            continue;
        }

        let metadata = match fs::metadata(input).await {
            Ok(metadata) => metadata,
            Err(error) => {
                rejected_inputs.push(CrashLogScanRejectedInput {
                    reason: format!("cannot read path: {error}"),
                    path: input.clone(),
                });
                if cancellation.is_cancelled() {
                    return None;
                }
                continue;
            }
        };
        if cancellation.is_cancelled() {
            return None;
        }

        let canonical_input = input.canonicalize().unwrap_or_else(|_| input.clone());
        if is_excluded(&canonical_input) {
            rejected_inputs.push(CrashLogScanRejectedInput {
                reason: SIMPLIFIED_LOGS_REJECTION.to_string(),
                path: input.clone(),
            });
            if cancellation.is_cancelled() {
                return None;
            }
            continue;
        }

        if metadata.is_file() {
            if seen.insert(canonical_input) {
                accepted_logs.push(input.clone());
            }
            if cancellation.is_cancelled() {
                return None;
            }
        } else if metadata.is_dir() {
            let pattern_str = literal_dir_glob(input, &["**", CRASH_LOG_PATTERN]);

            let Ok(entries) = glob::glob(&pattern_str) else {
                rejected_inputs.push(CrashLogScanRejectedInput {
                    reason: "failed to build glob pattern for directory".to_string(),
                    path: input.clone(),
                });
                continue;
            };

            let mut found_any = false;
            for entry in entries {
                // Recursive glob iteration is synchronous, so yield at the
                // entry boundary to let same-executor callers request cancel.
                tokio::task::yield_now().await;
                if cancellation.is_cancelled() {
                    return None;
                }
                let Ok(path) = entry else { continue };
                let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
                if is_excluded(&canonical) {
                    continue;
                }
                found_any = true;
                if seen.insert(canonical) {
                    accepted_logs.push(path);
                }
                if cancellation.is_cancelled() {
                    return None;
                }
            }

            if !found_any {
                rejected_inputs.push(CrashLogScanRejectedInput {
                    reason: "directory contains no crash-*.log files".to_string(),
                    path: input.clone(),
                });
            }
        } else {
            rejected_inputs.push(CrashLogScanRejectedInput {
                reason: "path is neither a file nor a directory".to_string(),
                path: input.clone(),
            });
        }
        if cancellation.is_cancelled() {
            return None;
        }
    }

    debug!(
        "Targeted input resolution: {} logs resolved, {} inputs rejected",
        accepted_logs.len(),
        rejected_inputs.len()
    );

    if cancellation.is_cancelled() {
        None
    } else {
        Some(CrashLogScanDiscoveryResult {
            source: CrashLogScanDiscoverySource::Targeted,
            accepted_logs,
            rejected_inputs,
            searched_locations: targeted.source.inputs.clone(),
        })
    }
}

#[cfg(test)]
#[path = "discovery_tests.rs"]
mod tests;
