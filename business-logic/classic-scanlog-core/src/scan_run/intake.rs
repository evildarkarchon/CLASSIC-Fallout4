//! Crash Log Scan Intake readiness and snapshot-backed execution metadata.
//!
//! This private leaf module separates two distinct pre-execution responsibilities:
//! 1. [`ScanIntakeReadiness`]: non-YAML scan readiness (installation path roots, FormID database
//!    path resolution, and eager Unsolved Logs Destination validation) evaluated before any
//!    `LocalIgnoreRecoveryRequired` pause so invalid scan facts fail immediately at
//!    `InfrastructureErrorStage::Intake`.
//! 2. [`ScanReadyAnalysis`] + [`RunMetadata`]: concrete snapshot-backed execution state paired
//!    with the compact Version Registry–resolved scalars and scan flags read by
//!    [`super::executor::ScanRunExecutor`], constructed once a Ready run or settled recovery
//!    decision provides an owned `Arc<InstalledYamlDataSnapshot>`.
//!
//! Selection of Installed YAML Data is owned exclusively by
//! `classic_config_core::load_installed_yaml_data`; intake never opens or
//! parses YAML files itself.

use super::types::CrashLogScanFacts;
use crate::error::{Result, ScanLogError};
use classic_config_core::{InstalledYamlDataSnapshot, YamlDataCore};
use classic_version_registry_core::VersionRegistry;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// User-selected scan options that affect analysis readiness and execution.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct CrashLogScanOptions {
    /// Whether FormID values should be looked up through the optional database pool.
    pub(crate) show_formid_values: bool,
    /// Whether FCX mode should include extra settings diagnostics.
    pub(crate) fcx_mode: bool,
    /// Whether simplify-log removal should be enabled during line preprocessing.
    pub(crate) simplify_logs: bool,
}

impl CrashLogScanOptions {
    /// Creates scan options from caller-facing flags.
    #[must_use]
    pub(crate) const fn new(show_formid_values: bool, fcx_mode: bool, simplify_logs: bool) -> Self {
        Self {
            show_formid_values,
            fcx_mode,
            simplify_logs,
        }
    }
}

/// Path roots derived from the installation root for non-YAML sidecar paths.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct CrashLogScanIntakePaths {
    /// Root directory containing the canonical backup and Simplified Logs layout.
    pub(super) yaml_dir_root: PathBuf,
    /// `CLASSIC Data` directory containing shippable FormID databases.
    pub(super) yaml_dir_data: PathBuf,
}

impl CrashLogScanIntakePaths {
    /// Creates intake path roots from the installation root and `CLASSIC Data` directory.
    #[must_use]
    pub(super) fn new(
        yaml_dir_root: impl Into<PathBuf>,
        yaml_dir_data: impl Into<PathBuf>,
    ) -> Self {
        Self {
            yaml_dir_root: yaml_dir_root.into(),
            yaml_dir_data: yaml_dir_data.into(),
        }
    }

    pub(super) fn canonical_unsolved_logs_destination(&self) -> PathBuf {
        self.yaml_dir_root
            .join("CLASSIC Backup")
            .join("Unsolved Logs")
    }
}

/// FormID database readiness selected during intake.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FormIdReadiness {
    /// Whether callers requested DB-backed FormID values.
    pub(super) enabled: bool,
    /// Ordered candidate database paths to initialize when `enabled` is true.
    pub(super) database_paths: Vec<PathBuf>,
}

impl FormIdReadiness {
    /// Returns whether DB-backed FormID lookup was requested for this scan.
    #[must_use]
    pub(super) const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Returns the selected FormID database paths in initialization order.
    #[must_use]
    pub(super) fn database_paths(&self) -> &[PathBuf] {
        &self.database_paths
    }
}

/// Compact per-run Version Registry–resolved scalars and scan flags read by `ScanRunExecutor`.
///
/// Static metadata is sourced from the snapshot's Version Registry (single source of truth),
/// with YAML used only as a compatibility fallback when registry data is absent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct RunMetadata {
    /// Game name (e.g., "Fallout4").
    pub(super) game: String,
    /// Whether the selected Version Registry entry is a VR variant.
    pub(super) selected_version_is_vr: bool,
    /// Crashgen name (e.g., "Buffout 4").
    pub(super) crashgen_name: String,
    /// Latest crashgen version (OG/non-VR fallback).
    pub(super) crashgen_latest: String,
    /// Resolved game version fallback.
    pub(super) game_version: String,
    /// Resolved game version fallback for VR variant (if applicable).
    pub(super) game_version_vr: String,
    /// User-selected scan options.
    pub(super) options: CrashLogScanOptions,
}

impl RunMetadata {
    /// Resolves compact per-run metadata from an owned [`InstalledYamlDataSnapshot`].
    #[must_use]
    pub(super) fn from_snapshot(
        snapshot: &InstalledYamlDataSnapshot,
        selected_game_version: &str,
        options: CrashLogScanOptions,
    ) -> Self {
        Self::resolve(
            snapshot.yaml_data(),
            snapshot.version_registry(),
            snapshot.game().as_str(),
            selected_game_version,
            options,
        )
    }

    /// Resolves compact per-run metadata from a [`YamlDataCore`] and snapshot-scoped
    /// [`VersionRegistry`].
    #[must_use]
    pub(super) fn resolve(
        yaml: &YamlDataCore,
        version_registry: &VersionRegistry,
        game: &str,
        selected_game_version: &str,
        options: CrashLogScanOptions,
    ) -> Self {
        let registry_game_id = match yaml.get_game_root_name().trim() {
            "" => game,
            root_name => root_name,
        };
        let selected_version =
            version_registry.resolve_version_info(registry_game_id, selected_game_version);
        let game_version_vr = version_registry
            .resolve_version_info(registry_game_id, "VR")
            .map(|info| info.version.to_compact_string())
            .unwrap_or_default();
        let registry_crashgen = selected_version.and_then(|info| info.crashgen_versions.first());

        let crashgen_name = registry_crashgen
            .map(|c| c.name.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| yaml.get_crashgen_name())
            .to_string();
        let crashgen_latest = registry_crashgen
            .map(|c| c.version.as_str())
            .filter(|version| !version.is_empty())
            .unwrap_or(yaml.crashgen_latest_og.as_str())
            .to_string();
        let game_version = selected_version
            .map(|info| info.version.to_compact_string())
            .unwrap_or_else(|| yaml.game_version.clone());

        Self {
            game: game.to_string(),
            selected_version_is_vr: selected_version.is_some_and(|info| info.is_vr),
            crashgen_name,
            crashgen_latest,
            game_version,
            game_version_vr,
            options,
        }
    }
}

/// Non-YAML intake readiness validated eagerly before execution or Local Ignore recovery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ScanIntakeReadiness {
    selected_game_version: String,
    options: CrashLogScanOptions,
    formid_readiness: FormIdReadiness,
    paths: CrashLogScanIntakePaths,
    unsolved_logs_destination: Option<PathBuf>,
}

impl ScanIntakeReadiness {
    /// Validates non-YAML scan facts and resolves sidecar FormID database paths.
    ///
    /// # Errors
    ///
    /// Returns [`ScanLogError::InvalidInput`] when the typed Unsolved Logs
    /// Destination is relative.
    pub(super) fn prepare(
        installation_root: impl Into<PathBuf>,
        game: &str,
        selected_game_version: impl Into<String>,
        options: CrashLogScanOptions,
        scan_facts: &CrashLogScanFacts,
    ) -> Result<Self> {
        let installation_root = installation_root.into();
        let paths = CrashLogScanIntakePaths::new(
            installation_root.clone(),
            installation_root.join("CLASSIC Data"),
        );
        let unsolved_logs_destination =
            validate_unsolved_logs_destination(scan_facts.unsolved_logs_destination.clone())?;
        let formid_database_paths = resolve_formid_database_paths(
            &paths.yaml_dir_data,
            game,
            &scan_facts.formid_database_paths,
        );

        Ok(Self {
            selected_game_version: selected_game_version.into(),
            options,
            formid_readiness: FormIdReadiness {
                enabled: options.show_formid_values,
                database_paths: formid_database_paths,
            },
            paths,
            unsolved_logs_destination,
        })
    }

    /// Attaches a concrete owned [`InstalledYamlDataSnapshot`] and resolves compact
    /// [`RunMetadata`] for execution.
    #[must_use]
    pub(super) fn into_scan_ready(
        self,
        snapshot: Arc<InstalledYamlDataSnapshot>,
    ) -> ScanReadyAnalysis {
        let metadata =
            RunMetadata::from_snapshot(&snapshot, &self.selected_game_version, self.options);
        ScanReadyAnalysis {
            snapshot,
            metadata,
            formid_readiness: self.formid_readiness,
            paths: self.paths,
            unsolved_logs_destination: self.unsolved_logs_destination,
        }
    }
}

/// Result of pairing validated non-YAML intake readiness with a concrete Installed YAML Data
/// Snapshot for execution.
#[derive(Clone)]
pub(super) struct ScanReadyAnalysis {
    /// Concrete Installed YAML Data Snapshot backing execution and analyzer construction.
    snapshot: Arc<InstalledYamlDataSnapshot>,
    /// Compact Version Registry–resolved scalars and scan flags read per log.
    metadata: RunMetadata,
    /// FormID database readiness selected for this scan.
    formid_readiness: FormIdReadiness,
    /// Path roots derived from the installation root.
    paths: CrashLogScanIntakePaths,
    /// Persistent Unsolved Logs Destination, when configured.
    unsolved_logs_destination: Option<PathBuf>,
}

impl ScanReadyAnalysis {
    /// Returns the concrete Installed YAML Data Snapshot backing this run.
    #[must_use]
    #[cfg(test)]
    pub(super) fn snapshot(&self) -> &Arc<InstalledYamlDataSnapshot> {
        &self.snapshot
    }

    /// Returns the compact resolved run metadata.
    #[must_use]
    pub(super) fn metadata(&self) -> &RunMetadata {
        &self.metadata
    }

    /// Returns FormID database readiness selected during intake.
    #[must_use]
    pub(super) fn formid_readiness(&self) -> &FormIdReadiness {
        &self.formid_readiness
    }

    /// Returns the installation path roots for this prepared scan.
    #[must_use]
    pub(super) fn paths(&self) -> &CrashLogScanIntakePaths {
        &self.paths
    }

    /// Returns the configured Unsolved Logs Destination, when present.
    #[must_use]
    pub(super) fn unsolved_logs_destination(&self) -> Option<&Path> {
        self.unsolved_logs_destination.as_deref()
    }

    /// Returns whether this prepared scan should initialize FormID databases.
    #[must_use]
    pub(super) fn should_initialize_formid_database(&self) -> bool {
        self.formid_readiness.is_enabled() && !self.formid_readiness.database_paths().is_empty()
    }

    /// Consumes this ready payload into the concrete snapshot and metadata owned by
    /// `ScanRunExecutor`.
    #[must_use]
    pub(super) fn into_execution_parts(self) -> (Arc<InstalledYamlDataSnapshot>, RunMetadata) {
        (self.snapshot, self.metadata)
    }
}

/// Validates and normalizes an optional typed Unsolved Logs Destination.
///
/// Empty input remains absent. Absolute paths are normalized without touching the
/// filesystem; relative paths return [`ScanLogError::InvalidInput`].
fn validate_unsolved_logs_destination(destination: Option<PathBuf>) -> Result<Option<PathBuf>> {
    let Some(destination) = destination else {
        return Ok(None);
    };
    if !destination.is_absolute() {
        return Err(ScanLogError::InvalidInput(format!(
            "Unsolved Logs Destination must be an absolute path: {}",
            destination.display()
        )));
    }

    Ok(Some(normalize_path(destination)))
}

/// Resolve all FormID database paths needed for a scan.
///
/// The order preserves existing behavior: main game database, hardcoded
/// compatibility databases, then caller-provided configured databases. Relative
/// configured paths are resolved under `yaml_dir_data` before deduplication.
#[must_use]
pub(super) fn resolve_formid_database_paths(
    yaml_dir_data: impl AsRef<Path>,
    game: &str,
    configured_paths: &[PathBuf],
) -> Vec<PathBuf> {
    let data_dir = yaml_dir_data.as_ref();
    let main_database_game = main_formid_database_game(game);
    let main_db = data_dir
        .join("databases")
        .join(format!("{main_database_game} FormIDs Main.db"));

    let hardcoded = hardcoded_formid_database_relpaths(game)
        .iter()
        .map(|rel| data_dir.join(rel))
        .collect::<Vec<_>>();

    let configured_paths = configured_paths.iter().cloned().map(|path| {
        if path.is_absolute() {
            normalize_path(path)
        } else {
            normalize_path(data_dir.join(path))
        }
    });

    let mut all_paths = Vec::with_capacity(1 + hardcoded.len() + configured_paths.len());
    all_paths.push(main_db);
    all_paths.extend(hardcoded);
    all_paths.extend(configured_paths);
    dedupe_paths(all_paths)
}

/// Returns the shared game identity used by the built-in main FormID database.
///
/// Fallout 4 VR retains its own runtime identity but reads Fallout 4's shared
/// analysis data, matching the `CLASSIC Fallout4.yaml` ownership contract.
fn main_formid_database_game(game: &str) -> &str {
    match game {
        "Fallout4VR" => "Fallout4",
        _ => game,
    }
}

fn hardcoded_formid_database_relpaths(game: &str) -> &'static [&'static str] {
    match game {
        "Fallout4" | "Fallout4VR" => &["databases/FOLON FormIDs.db"],
        _ => &[],
    }
}

fn normalize_path(path: PathBuf) -> PathBuf {
    path.components().collect()
}

fn dedupe_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut deduped = Vec::with_capacity(paths.len());
    for path in paths {
        let normalized = normalize_path(path);
        if seen.insert(normalized.clone()) {
            deduped.push(normalized);
        }
    }
    deduped
}

#[cfg(test)]
#[path = "intake_tests.rs"]
mod tests;
