//! Snapshot-only Crash Log Scan Intake preparation.
//!
//! This private leaf module owns the pre-analysis readiness decisions that
//! combine an already-selected [`InstalledYamlDataSnapshot`], scan options,
//! typed scan facts, FormID database path resolution, and Unsolved Logs
//! Destination validation into a [`ScanReadyAnalysis`] payload for
//! `OrchestratorCore`.
//!
//! Selection of Installed YAML Data is owned exclusively by
//! `classic_config_core::load_installed_yaml_data`; intake never opens or
//! parses YAML files itself.

use super::types::CrashLogScanFacts;
use crate::AnalysisConfig;
use crate::error::{Result, ScanLogError};
use crate::orchestrator::build_analysis_config_from_yaml;
use classic_config_core::InstalledYamlDataSnapshot;
use classic_database_core::{BATCH_CACHE_TTL_SECS, DatabasePool};
use classic_version_registry_core::VersionRegistryScope;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Cache profile used by short native CLI/GUI scan sessions.
pub const SHORT_SCAN_CACHE_PROFILE: ShortScanCacheProfile = ShortScanCacheProfile {
    cache_capacity: 30_000,
    cache_ttl_secs: BATCH_CACHE_TTL_SECS,
    cleanup_threshold: 4_096,
    cleanup_interval_secs: 300,
};

/// User-selected scan options that affect analysis readiness.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CrashLogScanOptions {
    /// Whether FormID values should be looked up through the optional database pool.
    pub show_formid_values: bool,
    /// Whether FCX mode should include extra settings diagnostics.
    pub fcx_mode: bool,
    /// Whether simplify-log removal should be enabled during line preprocessing.
    pub simplify_logs: bool,
}

impl CrashLogScanOptions {
    /// Creates scan options from caller-facing flags.
    ///
    /// These flags map directly onto `AnalysisConfig` booleans; intake only adds
    /// the readiness data those flags imply.
    #[must_use]
    pub const fn new(show_formid_values: bool, fcx_mode: bool, simplify_logs: bool) -> Self {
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

/// Cache knobs chosen by scan readiness for short native scan sessions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShortScanCacheProfile {
    /// Maximum number of cached FormID lookup entries.
    pub cache_capacity: usize,
    /// FormID lookup cache TTL in seconds.
    pub cache_ttl_secs: u64,
    /// Query count threshold that triggers proactive cache cleanup.
    pub cleanup_threshold: u64,
    /// Minimum proactive cleanup interval in seconds.
    pub cleanup_interval_secs: u64,
}

impl ShortScanCacheProfile {
    /// Applies this profile to a database pool without taking ownership of the pool.
    ///
    /// Intake chooses the profile; `classic-database-core` still owns the pool
    /// implementation, bounds, and cache mechanics behind these setters.
    pub fn apply_to_pool(&self, pool: &DatabasePool) {
        pool.set_cache_ttl(Duration::from_secs(self.cache_ttl_secs));
        pool.set_cache_capacity(self.cache_capacity);
        pool.set_cache_cleanup_threshold(self.cleanup_threshold);
        pool.set_cache_cleanup_interval(Duration::from_secs(self.cleanup_interval_secs));
    }
}

/// Result of preparing a Crash Log scan for analysis.
#[derive(Clone)]
pub(super) struct ScanReadyAnalysis {
    /// Fully populated analysis payload for `OrchestratorCore`.
    analysis_config: AnalysisConfig,
    /// FormID database readiness selected for this scan.
    formid_readiness: FormIdReadiness,
    /// Short-scan database cache profile selected for native callers.
    cache_profile: ShortScanCacheProfile,
    /// Path roots derived from the installation root.
    paths: CrashLogScanIntakePaths,
    /// Persistent Unsolved Logs Destination, when configured.
    unsolved_logs_destination: Option<PathBuf>,
    /// Retained installed bytes whose parsed data backs this run's analysis configuration.
    _installed_yaml_data_snapshot: Option<Arc<InstalledYamlDataSnapshot>>,
}

impl ScanReadyAnalysis {
    /// Returns the prepared analysis configuration.
    #[must_use]
    pub(super) fn analysis_config(&self) -> &AnalysisConfig {
        &self.analysis_config
    }

    /// Returns FormID database readiness selected during intake.
    #[must_use]
    pub(super) fn formid_readiness(&self) -> &FormIdReadiness {
        &self.formid_readiness
    }

    /// Returns the short-scan database cache profile.
    #[must_use]
    pub(super) const fn cache_profile(&self) -> ShortScanCacheProfile {
        self.cache_profile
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

    /// Applies and retains the owned Installed YAML Data snapshot selected by recovery.
    ///
    /// Recovery preparation uses the plan's operation-scoped empty Ignore snapshot. Reset To
    /// Default changes only that retained Ignore payload, so refresh the already prepared
    /// analysis configuration from the accepted snapshot without reopening any selected path.
    pub(super) fn apply_recovered_installed_yaml_data_snapshot(
        &mut self,
        snapshot: Arc<InstalledYamlDataSnapshot>,
    ) {
        self.analysis_config.ignore_list = snapshot.yaml_data().ignore_list.clone();
        self._installed_yaml_data_snapshot = Some(snapshot);
    }
}

/// Snapshot source accepted by Crash Log Scan Intake.
enum SnapshotSource<'a> {
    Owned(Arc<InstalledYamlDataSnapshot>),
    Borrowed(&'a InstalledYamlDataSnapshot),
}

impl SnapshotSource<'_> {
    fn snapshot(&self) -> &InstalledYamlDataSnapshot {
        match self {
            Self::Owned(snapshot) => snapshot.as_ref(),
            Self::Borrowed(snapshot) => snapshot,
        }
    }
}

/// Prepares an existing Crash Log scan for analysis from an Installed YAML Data Snapshot.
pub(super) struct CrashLogScanIntake<'a> {
    game: String,
    selected_game_version: String,
    options: CrashLogScanOptions,
    paths: CrashLogScanIntakePaths,
    scan_facts: CrashLogScanFacts,
    source: SnapshotSource<'a>,
    version_registry: VersionRegistryScope,
}

impl<'a> CrashLogScanIntake<'a> {
    /// Creates intake from one owned Installed YAML Data Snapshot.
    ///
    /// The snapshot remains owned by the prepared run so selected bytes cannot be replaced by
    /// concurrent installation changes. Only non-YAML sidecar paths are derived from the one
    /// installation root.
    #[must_use]
    pub(super) fn from_installed_yaml_data(
        snapshot: Arc<InstalledYamlDataSnapshot>,
        installation_root: impl Into<PathBuf>,
        selected_game_version: impl Into<String>,
        options: CrashLogScanOptions,
    ) -> Self {
        let installation_root = installation_root.into();
        let game = snapshot.game().as_str().to_string();
        Self {
            game,
            selected_game_version: selected_game_version.into(),
            options,
            paths: CrashLogScanIntakePaths::new(
                installation_root.clone(),
                installation_root.join("CLASSIC Data"),
            ),
            scan_facts: CrashLogScanFacts::default(),
            source: SnapshotSource::Owned(snapshot),
            version_registry: VersionRegistryScope::default_scope(),
        }
    }

    /// Creates intake by borrowing a recovery plan's retained snapshot.
    ///
    /// The prepared result does not outlive the borrow through parsed references. The scan-run
    /// continuation attaches the owned snapshot after its one-shot recovery decision is consumed.
    #[must_use]
    pub(super) fn from_recovery_snapshot(
        snapshot: &'a InstalledYamlDataSnapshot,
        installation_root: impl Into<PathBuf>,
        selected_game_version: impl Into<String>,
        options: CrashLogScanOptions,
    ) -> Self {
        let installation_root = installation_root.into();
        let game = snapshot.game().as_str().to_string();
        Self {
            game,
            selected_game_version: selected_game_version.into(),
            options,
            paths: CrashLogScanIntakePaths::new(
                installation_root.clone(),
                installation_root.join("CLASSIC Data"),
            ),
            scan_facts: CrashLogScanFacts::default(),
            source: SnapshotSource::Borrowed(snapshot),
            version_registry: VersionRegistryScope::default_scope(),
        }
    }

    /// Read Version Registry metadata from `version_registry` instead of the
    /// process default snapshot, both while preparing the analysis
    /// configuration and, through it, during per-log analysis.
    #[must_use]
    pub(super) fn with_version_registry_scope(
        mut self,
        version_registry: VersionRegistryScope,
    ) -> Self {
        self.version_registry = version_registry;
        self
    }

    /// Supplies typed scan facts already projected by the caller's User Settings adapter.
    ///
    /// These values replace all scan-intake interpretation of User Settings files.
    #[must_use]
    pub(super) fn with_scan_facts(mut self, scan_facts: CrashLogScanFacts) -> Self {
        self.scan_facts = scan_facts;
        self
    }

    /// Builds a scan-ready payload without starting analysis.
    ///
    /// # Errors
    ///
    /// Returns [`ScanLogError::InvalidInput`] when the typed Unsolved Logs
    /// Destination is relative.
    pub(super) fn prepare(&self) -> Result<ScanReadyAnalysis> {
        let snapshot = self.source.snapshot();
        let unsolved_logs_destination =
            validate_unsolved_logs_destination(self.scan_facts.unsolved_logs_destination.clone())?;
        let formid_database_paths = resolve_formid_database_paths(
            &self.paths.yaml_dir_data,
            &self.game,
            &self.scan_facts.formid_database_paths,
        );

        let analysis_config = build_analysis_config_from_yaml(
            snapshot.yaml_data(),
            &self.game,
            &self.selected_game_version,
            self.options.show_formid_values,
            self.options.fcx_mode,
            self.options.simplify_logs,
            snapshot.simplify_remove_list().to_vec(),
            &self.version_registry,
        );
        let show_formid_values = analysis_config.show_formid_values;

        Ok(ScanReadyAnalysis {
            analysis_config,
            formid_readiness: FormIdReadiness {
                enabled: show_formid_values,
                database_paths: formid_database_paths,
            },
            cache_profile: SHORT_SCAN_CACHE_PROFILE,
            paths: self.paths.clone(),
            unsolved_logs_destination,
            _installed_yaml_data_snapshot: match &self.source {
                SnapshotSource::Owned(snapshot) => Some(Arc::clone(snapshot)),
                SnapshotSource::Borrowed(_) => None,
            },
        })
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
