//! File operations bridge for CXX FFI.
//!
//! Bridges `classic_file_io_core` for encoding-aware file I/O, and
//! `classic_resource_core` for the game-target backup (moved from file I/O in
//! #250), plus the GUI's AUTOSCAN report discovery. The bridge is
//! consumer-driven: game-file operations, Crash Log collection, file
//! similarity and hash-cache controls stay Rust-only until a frontend calls
//! them.

use crate::runtime_support::block_on_result;
use classic_file_io_core::FileIOCore;
use classic_resource_core::backup::{BackupManager, BackupType};
use classic_scanlog_core::{discover_reports, read_report_file as core_read_report_file};
use std::path::{Path, PathBuf};

/// Opaque wrapper around BackupManager.
pub struct CxxBackupManager {
    inner: BackupManager,
}

// ── BackupType mapping ──────────────────────────────────────────────

fn backup_type_from_str(s: &str) -> Result<BackupType, String> {
    match s.to_lowercase().as_str() {
        "xse" => Ok(BackupType::XSE),
        "reshade" => Ok(BackupType::ReShade),
        "vulkan" => Ok(BackupType::Vulkan),
        "enb" => Ok(BackupType::ENB),
        _ => Err(format!("Unknown backup type: {s}")),
    }
}

// ── BackupManager ───────────────────────────────────────────────────

fn backup_manager_new(game_root: &str) -> Box<CxxBackupManager> {
    Box::new(CxxBackupManager {
        inner: BackupManager::new(PathBuf::from(game_root), None),
    })
}

fn backup_manager_exists(mgr: &CxxBackupManager, backup_type: &str) -> Result<bool, String> {
    let bt = backup_type_from_str(backup_type)?;
    block_on_result(mgr.inner.backup_exists(bt))
}

fn backup_manager_create(mgr: &CxxBackupManager, backup_type: &str) -> Result<String, String> {
    let bt = backup_type_from_str(backup_type)?;
    let info = block_on_result(mgr.inner.create_backup(bt))?;
    Ok(format!("Backed up {} files", info.file_count))
}

fn backup_manager_restore(mgr: &CxxBackupManager, backup_type: &str) -> Result<u32, String> {
    let bt = backup_type_from_str(backup_type)?;
    let count = block_on_result(mgr.inner.restore_backup(bt))?;
    Ok(count as u32)
}

fn backup_manager_remove(mgr: &CxxBackupManager, backup_type: &str) -> Result<(), String> {
    let bt = backup_type_from_str(backup_type)?;
    block_on_result(mgr.inner.remove_backup(bt))
}

// ── Standalone file utilities ───────────────────────────────────────

fn write_file_string(path: &str, content: &str) -> Result<(), String> {
    let io = FileIOCore::new("utf-8", "replace", 4, 8);
    block_on_result(io.write_file(Path::new(path), content))
}

// ── Report file helpers ───────────────────────────────────────────

/// Discover AUTOSCAN report files in a directory.
///
/// Delegates to [`classic_scanlog_core::discover_reports`]: scans the given
/// directory (non-recursively) for regular files matching `*-AUTOSCAN.md`
/// (case-insensitive) and returns their full paths sorted newest-first by
/// modification time, tie-broken by filename descending.
fn discover_report_files(directory: &str) -> Vec<String> {
    discover_reports([Path::new(directory)])
        .into_iter()
        .map(|report| report.path.to_string_lossy().into_owned())
        .collect()
}

/// Read a report file with encoding detection via [`classic_scanlog_core::read_report_file`].
fn read_report_file(path: &str) -> Result<String, String> {
    block_on_result(core_read_report_file(Path::new(path)))
}

#[cxx::bridge(namespace = "classic::files")]
mod ffi {
    extern "Rust" {
        type CxxBackupManager;

        // BackupManager
        fn backup_manager_new(game_root: &str) -> Box<CxxBackupManager>;
        fn backup_manager_exists(mgr: &CxxBackupManager, backup_type: &str) -> Result<bool>;
        fn backup_manager_create(mgr: &CxxBackupManager, backup_type: &str) -> Result<String>;
        fn backup_manager_restore(mgr: &CxxBackupManager, backup_type: &str) -> Result<u32>;
        fn backup_manager_remove(mgr: &CxxBackupManager, backup_type: &str) -> Result<()>;

        // Standalone utilities
        fn write_file_string(path: &str, content: &str) -> Result<()>;

        // Report file helpers
        fn discover_report_files(directory: &str) -> Vec<String>;
        fn read_report_file(path: &str) -> Result<String>;
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
