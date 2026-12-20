//! File operations bridge for CXX FFI.
//!
//! Bridges `classic_resource_core` for stateless game-target backups and
//! "Open CLASSIC Backups" folder preparation (ADR-0026), and
//! `classic_scanlog_core::report_discovery` for the stateful **Autoscan Report
//! Catalog** (`CxxReportCatalog`) and encoding-aware report reading (ADR-0025).
//! The bridge is strictly consumer-driven (ADR-0013).

use crate::runtime_support::{block_on, block_on_result};
use classic_resource_core::{
    BackupOperation, BackupType, create_backup, format_operation_error, format_operation_success,
    prepare_open_backups_dir as core_prepare_open_backups_dir, remove_backup, restore_backup,
};
use classic_scanlog_core::{
    AutoscanReportCatalog, CatalogDirectories, SelectedReportStatus,
    read_report_file as core_read_report_file,
};
use std::path::{Path, PathBuf};

/// Opaque stateful wrapper around [`AutoscanReportCatalog`].
pub struct CxxReportCatalog {
    inner: AutoscanReportCatalog,
}

// ── Game-Target Backups (stateless) ─────────────────────────────────

fn parse_backup_type(s: &str) -> Result<BackupType, String> {
    s.parse::<BackupType>().map_err(|err| err.to_string())
}

fn create_game_backup(game_root: &str, backup_type: &str) -> Result<String, String> {
    let bt = parse_backup_type(backup_type)?;
    match block_on(create_backup(Path::new(game_root), bt)) {
        Ok(info) => Ok(format_operation_success(
            bt,
            BackupOperation::Create,
            info.file_count,
        )),
        Err(err) => Err(format_operation_error(bt, BackupOperation::Create, &err)),
    }
}

fn restore_game_backup(game_root: &str, backup_type: &str) -> Result<String, String> {
    let bt = parse_backup_type(backup_type)?;
    match block_on(restore_backup(Path::new(game_root), bt)) {
        Ok(count) => Ok(format_operation_success(
            bt,
            BackupOperation::Restore,
            count,
        )),
        Err(err) => Err(format_operation_error(bt, BackupOperation::Restore, &err)),
    }
}

fn remove_game_backup(game_root: &str, backup_type: &str) -> Result<String, String> {
    let bt = parse_backup_type(backup_type)?;
    match block_on(remove_backup(Path::new(game_root), bt)) {
        Ok(()) => Ok(format_operation_success(bt, BackupOperation::Remove, 0)),
        Err(err) => Err(format_operation_error(bt, BackupOperation::Remove, &err)),
    }
}

fn prepare_open_backups_dir(game_root: &str, installation_root: &str) -> Result<String, String> {
    let game = (!game_root.trim().is_empty()).then_some(Path::new(game_root));
    let install = (!installation_root.trim().is_empty()).then_some(Path::new(installation_root));
    match core_prepare_open_backups_dir(game, install) {
        Ok(Some(target)) => Ok(target.into_path().to_string_lossy().into_owned()),
        Ok(None) => Ok(String::new()),
        Err(err) => Err(err.to_string()),
    }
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
        type CxxReportCatalog;

        // Stateless game-target backups
        fn create_game_backup(game_root: &str, backup_type: &str) -> Result<String>;
        fn restore_game_backup(game_root: &str, backup_type: &str) -> Result<String>;
        fn remove_game_backup(game_root: &str, backup_type: &str) -> Result<String>;
        fn prepare_open_backups_dir(game_root: &str, installation_root: &str) -> Result<String>;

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
