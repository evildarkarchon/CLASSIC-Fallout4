//! File operations bridge for CXX FFI.
//!
//! Bridges `classic_resource_core` for the game-target backup (moved from file
//! I/O in #250) and `classic_scanlog_core::report_discovery` for the stateful
//! **Autoscan Report Catalog** (`CxxReportCatalog`) and encoding-aware report
//! reading (ADR-0025). The bridge is consumer-driven: single-directory report
//! listing retired once `classic-gui` moved onto `CxxReportCatalog`, and
//! standalone file writing retired once Game Setup Report persistence moved to
//! `classic::scangame` (ADR-0020).

use crate::runtime_support::block_on_result;
use classic_resource_core::backup::{BackupManager, BackupType};
use classic_scanlog_core::{
    AutoscanReportCatalog, CatalogDirectories, SelectedReportStatus,
    read_report_file as core_read_report_file,
};
use std::path::{Path, PathBuf};

/// Opaque wrapper around BackupManager.
pub struct CxxBackupManager {
    inner: BackupManager,
}

/// Opaque stateful wrapper around [`AutoscanReportCatalog`].
pub struct CxxReportCatalog {
    inner: AutoscanReportCatalog,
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

// ── Autoscan Report Catalog ─────────────────────────────────────────

fn report_catalog_new() -> Box<CxxReportCatalog> {
    Box::new(CxxReportCatalog {
        inner: AutoscanReportCatalog::new(),
    })
}

// The bridge parameter is `&Vec<String>` because cxx exposes `rust::Vec` by that type;
// Clippy's `ptr_arg` suggestion of `&[String]` cannot cross the CXX bridge cleanly.
#[allow(clippy::ptr_arg)]
fn report_catalog_set_directories(catalog: &mut CxxReportCatalog, directories: &Vec<String>) {
    catalog
        .inner
        .set_directories(CatalogDirectories::from_paths(
            directories.iter().map(PathBuf::from),
        ));
}

fn report_catalog_refresh(
    catalog: &mut CxxReportCatalog,
    selected_path: &str,
) -> ffi::ReportCatalogRefreshDto {
    let selected = (!selected_path.trim().is_empty()).then_some(Path::new(selected_path));
    let summary = catalog.inner.refresh(selected);

    let entries = catalog
        .inner
        .entries()
        .iter()
        .map(|entry| ffi::ReportCatalogEntryDto {
            path: entry.path.to_string_lossy().into_owned(),
            filename: entry.filename.clone(),
            display_timestamp: entry.display_timestamp.clone().unwrap_or_default(),
            display_size: entry.display_size.clone(),
            is_new: entry.is_new,
        })
        .collect();

    let watchable_directories = catalog
        .inner
        .watchable_directories()
        .iter()
        .map(|dir| dir.to_string_lossy().into_owned())
        .collect();

    ffi::ReportCatalogRefreshDto {
        entries,
        watchable_directories,
        selected_overwritten: summary.selected == SelectedReportStatus::Overwritten,
        selected_disappeared: summary.selected == SelectedReportStatus::Disappeared,
    }
}

fn report_catalog_mark_read(catalog: &mut CxxReportCatalog, path: &str) -> bool {
    catalog.inner.mark_read(Path::new(path))
}

fn report_catalog_remove_deleted(catalog: &mut CxxReportCatalog, path: &str) {
    let _ = catalog.inner.remove_deleted(Path::new(path));
}

/// Read an Autoscan Report file with encoding detection via [`classic_scanlog_core::read_report_file`].
fn read_report_file(path: &str) -> Result<String, String> {
    block_on_result(core_read_report_file(Path::new(path)))
}

#[cxx::bridge(namespace = "classic::files")]
mod ffi {
    struct ReportCatalogEntryDto {
        path: String,
        filename: String,
        display_timestamp: String,
        display_size: String,
        is_new: bool,
    }

    struct ReportCatalogRefreshDto {
        entries: Vec<ReportCatalogEntryDto>,
        watchable_directories: Vec<String>,
        selected_overwritten: bool,
        selected_disappeared: bool,
    }

    extern "Rust" {
        type CxxBackupManager;
        type CxxReportCatalog;

        // BackupManager
        fn backup_manager_new(game_root: &str) -> Box<CxxBackupManager>;
        fn backup_manager_exists(mgr: &CxxBackupManager, backup_type: &str) -> Result<bool>;
        fn backup_manager_create(mgr: &CxxBackupManager, backup_type: &str) -> Result<String>;
        fn backup_manager_restore(mgr: &CxxBackupManager, backup_type: &str) -> Result<u32>;
        fn backup_manager_remove(mgr: &CxxBackupManager, backup_type: &str) -> Result<()>;

        // Autoscan Report Catalog
        fn report_catalog_new() -> Box<CxxReportCatalog>;
        fn report_catalog_set_directories(
            catalog: &mut CxxReportCatalog,
            directories: &Vec<String>,
        );
        fn report_catalog_refresh(
            catalog: &mut CxxReportCatalog,
            selected_path: &str,
        ) -> ReportCatalogRefreshDto;
        fn report_catalog_mark_read(catalog: &mut CxxReportCatalog, path: &str) -> bool;
        fn report_catalog_remove_deleted(catalog: &mut CxxReportCatalog, path: &str);
        fn read_report_file(path: &str) -> Result<String>;
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
